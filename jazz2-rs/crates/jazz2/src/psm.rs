//! JJ1 music played natively: the original `.PSM` files, through a port of the code that played them in
//! Jazz Jackrabbit 1 (v1.3, JazzHH). Nothing is converted. The file is loaded as the game loads it.
//! Two pieces of the original are ported:
//! - the MASI line processor `MDRV000D.MUS` (the sequencer, `Mlpr` below);
//! - the Sound Blaster 16 driver's software mixer `MDRV004D.MUS` (`Sb` below), giving 8-bit stereo at the
//!   card's 10050 Hz, as the DMA buffer received it.
//!
//! They are ported from the verified JJ1 port (`src/final/port/mlpr.rs`, `masi.rs` in jazz14Sdl). Its
//! sequencer was checked tick by tick against the original code (36393 ticks, 0 mismatches). The data
//! layout of the line processor is kept: its state lives in a byte image at the original offsets
//! (`ds`), so the code reads as the original does. Far pointers become addresses in the flat module
//! memory `mem`.
//!
//! On top, [`MusicFx`] is the JJ1 port's "Sound Options" colouring (card filter, hiss, mains hum,
//! speakers, 8-bit DAC, resampling). It is applied after resampling to the output rate, as there.

/// the card's mixing rate (SB16: [492h])
pub const CARD_RATE: u32 = 10050;
/// voices the game asks for (fn 05 AX)
const VOICES: usize = 12;
/// the output table's amplification (fn 05 CX)
const AMPLIFY: u32 = 0xC0;
/// the music class volume the game sets (fn 1Ah AL)
const MUSIC_VOLUME: u8 = 0x84;
/// the effect class volume (fn 1Bh AL)
const SFX_VOLUME: u8 = 0x64;

/// MLPR 640h: the vibrato / tremolo sine
const SINE: [u8; 32] = [
    0x00, 0x18, 0x31, 0x4a, 0x61, 0x78, 0x8d, 0xa1, 0xb4, 0xc5, 0xd4, 0xe0, 0xeb, 0xf4, 0xfa, 0xfd,
    0xff, 0xfd, 0xfa, 0xf4, 0xeb, 0xe0, 0xd4, 0xc5, 0xb4, 0xa1, 0x8d, 0x78, 0x61, 0x4a, 0x31, 0x18,
];
/// MLPR 660h: the note periods of octave 0
const PERIODS: [u16; 12] = [
    0x06b0, 0x0650, 0x05f4, 0x05a0, 0x054c, 0x0500, 0x04b8, 0x0474, 0x0434, 0x03f8, 0x03c0, 0x038a,
];
/// MLPR 678h: the C4 speeds of the finetunes
const C4_SPEEDS: [u16; 16] = [
    0x2100, 0x213d, 0x217b, 0x21b9, 0x21f8, 0x2237, 0x2276, 0x22b6, 0x1f26, 0x1f60, 0x1f9a, 0x1fd4,
    0x2010, 0x204b, 0x2087, 0x20c3,
];
/// MLPR 703h: the parameter bytes after each row effect (effects 00h..4Fh; the original table runs into
/// code beyond, which no song reaches)
const PARAM_SIZES: [u8; 0x50] = [
    0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1,
    1, 0, 0, 0, 0, 0, 0, 0, 0, 3, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 1, 1, 0,
    0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0,
];

/// the first channel record (24h bytes each, 32 of them)
const CH0: usize = 0x1C0;
/// the current instrument (a copy of its 60h-byte record)
const INST: usize = 0x69C;

/// A card voice (the SB driver's per-voice tables, flattened)
#[derive(Clone, Copy, Default)]
struct Voice {
    /// the sample's data (5E8h): an address in the module memory
    base: u32,
    /// play position (668h), end (768h) and loop start (6E8h), relative to `base`
    pos: u32,
    end: u32,
    loop_start: u32,
    /// step: integer (82Ah) and fraction (828h)
    step_int: u16,
    step_frac: u16,
    /// the fraction accumulator (7E8h)
    acc: u16,
    /// 8A8h: bit 0 playing, 1 looped, 2 inverted (surround), 3 both channels
    flags: u8,
    pan: u8,
    vol: u8,
    /// 908h: 0 free, 1 effect, 2 music
    class: u8,
    /// 928h: the class volume
    class_vol: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum MixLoop {
    One,
    Both,
    Inverted,
    Panned,
}

/// A JJ1 song being played: the line processor's state, the module, and the card's mixer
pub struct Psm {
    /// the line processor's data segment (state at the original offsets)
    ds: Vec<u8>,
    /// the loaded module: OPLH blob, pattern nodes, instrument records with their data
    mem: Vec<u8>,
    /// 178h: the order commands (the OPLH chunk with its size dword)
    ord: u32,
    /// 1B4h: each order command's offset in `ord`
    order: Vec<u16>,
    /// 1B0h: the current pattern's row addresses
    rows: Vec<u32>,
    /// 174h: the instrument map
    map: [u16; 256],
    /// 170h: the instrument records (DSMP chunks, file order)
    recs: Vec<u32>,
    /// 16Ch: the first pattern node
    head: u32,
    channels: u16,
    voices: [Voice; 32],
    /// 49Eh: samples per sequencer tick; 4A0h: the countdown
    spt: u16,
    countdown: u16,
    /// the output table (sum -> 8-bit sample), 1000h entries centred on 0
    clip: Vec<u8>,
    sums: Vec<i16>,
    /// restart when the song ends (the order list's end; the JJ1 songs loop by jumping instead)
    pub looping: bool,
    /// `JAZZ2_PSM_TRACE`: the line processor's card calls, as the JJ1 port's `JAZZ_CARD_TRACE` prints them
    trace: bool,
    /// the most frames mixed in one piece (the original mixes the DMA buffer's free space at each poll)
    chunk: usize,
}

/// the size of an order command (opcode included); `None`: unknown
fn command_size(op: u8) -> Option<usize> {
    Some(match op {
        0 => 1,
        1 => 5,
        2 => 7,
        3 => 4,
        4 | 5 | 14 => 3,
        6 | 7 | 8 => 2,
        12 => 7,
        13 => 4,
        _ => return None,
    })
}

fn rd32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Psm {
    /// Loads a JJ1 `.PSM` file as the game does (patterns, order commands, instruments made unsigned)
    pub fn load(d: &[u8]) -> Result<Psm, String> {
        if d.len() < 12 || &d[0..4] != b"PSM " || &d[8..12] != b"FILE" {
            return Err("not a PSM file".into());
        }
        let mut mem = vec![0u8; 16];
        let (mut ord, mut order_blob, mut channels) = (0u32, None, 0u16);
        let (mut head, mut last_node) = (0u32, 0usize);
        let mut recs = Vec::new();
        let mut p = 12;
        while p + 8 <= d.len() {
            let id = &d[p..p + 4];
            let n = rd32(d, p + 4).unwrap() as usize;
            let body = &d[p + 8..(p + 8 + n).min(d.len())];
            match id {
                b"PBOD" => {
                    // a node: the next node's address, then the chunk's body (its length dword, id, rows, rows)
                    let at = mem.len() as u32;
                    if head == 0 {
                        head = at;
                    } else {
                        mem[last_node..last_node + 4].copy_from_slice(&at.to_le_bytes());
                    }
                    last_node = mem.len();
                    mem.extend_from_slice(&[0; 4]);
                    mem.extend_from_slice(body);
                }
                b"SONG" => {
                    channels = *body.get(10).ok_or("short SONG chunk")? as u16;
                    let mut q = 11;
                    while q + 8 <= body.len() {
                        let m = rd32(body, q + 4).unwrap() as usize;
                        if &body[q..q + 4] == b"OPLH" {
                            order_blob = Some(body[q + 4..(q + 8 + m).min(body.len())].to_vec());
                        }
                        q += 8 + m;
                    }
                }
                b"DSMP" => {
                    if body.len() < 0x60 {
                        return Err("short DSMP chunk".into());
                    }
                    let at = mem.len();
                    recs.push(at as u32);
                    mem.extend_from_slice(&body[..0x60]);
                    let len = (rd32(body, 0x36).unwrap() as usize).min(body.len() - 0x60);
                    let data = at + 0x60;
                    // the loader undoes the delta coding; the driver's fn 12h then flips bit 7 (unsigned)
                    let mut acc = 0u8;
                    for &b in &body[0x60..0x60 + len] {
                        acc = acc.wrapping_add(b);
                        mem.push(acc ^ 0x80);
                    }
                    let ptr = if rd32(body, 0x36).unwrap() == 0 {
                        u32::MAX
                    } else {
                        data as u32
                    };
                    mem[at + 0x2D..at + 0x31].copy_from_slice(&ptr.to_le_bytes());
                    if ptr != u32::MAX {
                        mem[at] |= 8;
                    }
                }
                _ => {}
            }
            p += 8 + n;
        }
        let blob = order_blob.ok_or("no order list (OPLH)")?;
        if head == 0 {
            return Err("no patterns".into());
        }
        // 1B4h: the offsets of the order commands, 6 = after the size dword and the count
        let count = u16::from_le_bytes([blob[4], blob[5]]) as usize;
        let mut order = Vec::with_capacity(count);
        let mut o = 6usize;
        for _ in 0..count {
            let Some(&op) = blob.get(o) else { break };
            order.push(o as u16);
            o += command_size(op).ok_or_else(|| format!("order command {op} unknown"))?;
        }
        ord = ord.max(mem.len() as u32);
        mem.extend_from_slice(&blob);
        mem.extend_from_slice(&[0; 16]);

        let mut clip = vec![0u8; 0x1000];
        build_clip(&mut clip, AMPLIFY);
        let mut s = Psm {
            ds: vec![0; 0x800],
            mem,
            ord,
            order,
            rows: vec![0; 257],
            map: [0; 256],
            recs,
            head,
            channels: channels.max(1),
            voices: [Voice::default(); 32],
            spt: 0,
            countdown: 0,
            clip,
            sums: Vec::new(),
            looping: true,
            trace: std::env::var_os("JAZZ2_PSM_TRACE").is_some(),
            chunk: std::env::var("JAZZ2_PSM_CHUNK")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0x800),
        };
        s.restart();
        Ok(s)
    }

    /// The state the game leaves before the first tick (MLPR init, the module set-up, fn 07 start)
    pub fn restart(&mut self) {
        self.ds.fill(0);
        self.reset_channels();
        self.sd8(0x161, MUSIC_VOLUME);
        self.sd8(0x162, SFX_VOLUME);
        self.sd16(0x164, self.channels);
        self.sd16(0x166, VOICES as u16);
        self.sd32(0x180, 0xFFFF_FFFF);
        self.sd8(0x18A, 1);
        self.sd32(0x1AC, self.order.len() as u32);
        self.sd8(0x700, 0xFF);
        self.map = [0; 256];
        for v in self.voices.iter_mut() {
            *v = Voice::default();
        }
        // fn 07: tempo 125, playing
        self.sd8(0x18B, 0x7D);
        self.set_tempo(0x7D);
        self.sd8(0x160, 0);
    }

    pub fn ended(&self) -> bool {
        self.ds[0x160] != 0
    }

    // ---- the line processor's data ----
    fn d8(&self, o: usize) -> u8 {
        self.ds[o]
    }
    fn d16(&self, o: usize) -> u16 {
        u16::from_le_bytes([self.ds[o], self.ds[o + 1]])
    }
    fn d32(&self, o: usize) -> u32 {
        u32::from_le_bytes([self.ds[o], self.ds[o + 1], self.ds[o + 2], self.ds[o + 3]])
    }
    fn sd8(&mut self, o: usize, v: u8) {
        self.ds[o] = v;
    }
    fn sd16(&mut self, o: usize, v: u16) {
        self.ds[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn sd32(&mut self, o: usize, v: u32) {
        self.ds[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    // ---- the module memory ----
    fn m8(&self, a: u32) -> u8 {
        self.mem.get(a as usize).copied().unwrap_or(0)
    }
    fn m16(&self, a: u32) -> u16 {
        self.m8(a) as u16 | (self.m8(a.wrapping_add(1)) as u16) << 8
    }
    fn m32(&self, a: u32) -> u32 {
        self.m16(a) as u32 | (self.m16(a.wrapping_add(2)) as u32) << 16
    }

    // ================= the line processor (MLPR) =================

    /// 07DA / 0A52: one sequencer tick; true once the song has ended
    fn tick(&mut self) -> bool {
        self.tr(|| "tick".into());
        self.tick_body();
        self.d8(0x160) != 0
    }

    fn tick_body(&mut self) {
        let t = self.d8(0x189).wrapping_add(1);
        self.sd8(0x189, t);
        if t < self.d8(0x18A) {
            self.effects_tick();
            if self.d8(0x196) > 2 {
                return self.next_order();
            }
            return;
        }
        self.sd8(0x189, 0);
        let r = self.d32(0x180).wrapping_add(1);
        self.sd32(0x180, r);
        let nd = self.d8(0x195);
        if nd != 0 {
            self.sd8(0x194, nd);
            self.sd8(0x195, 0);
        }
        let dl = self.d8(0x194);
        if dl != 0 {
            let dl = dl.wrapping_sub(1);
            self.sd8(0x194, dl);
            if dl != 0 {
                let r = self.d32(0x180).wrapping_sub(1);
                self.sd32(0x180, r);
            }
        }
        let j = self.d8(0x196);
        if j != 0 {
            self.sd8(0x196, 0);
            if j == 1 {
                let bx = self.d16(0x1A0);
                self.goto_row(bx);
                return self.row_or_effects();
            }
            if j == 2 {
                return self.order_end();
            }
        }
        let bx = self.d16(0x180);
        if bx >= self.d16(0x1A4) {
            return self.order_end();
        }
        self.goto_row(bx);
        if self.d8(0x196) > 2 {
            return self.next_order();
        }
        self.row_or_effects()
    }

    /// 0ACE
    fn order_end(&mut self) {
        self.sd32(0x19C, 0);
        self.sd8(0x196, 0);
        self.next_order()
    }

    /// 0ADC
    fn next_order(&mut self) {
        self.commands();
        self.sd8(0x194, 0);
        if self.d8(0x160) == 1 {
            return;
        }
        self.row_or_effects()
    }

    /// 0AEC
    fn row_or_effects(&mut self) {
        if self.d8(0x194) == 0 {
            self.new_row()
        } else {
            self.effects_tick()
        }
    }

    /// 0B06
    fn effects_tick(&mut self) {
        let mut n = self.d16(0x164);
        let mut si = CH0;
        loop {
            self.sd8(0x700, 0xFF);
            self.sd16(0x701, 0);
            self.vol_reset(si);
            self.tick_effect(si);
            self.apply(si);
            si += 0x24;
            n = n.wrapping_sub(1);
            if n == 0 || si + 0x24 > INST {
                return;
            }
        }
    }

    /// 0B21 / 0BE4: a new period -> the voice frequency 0DCB000h / period; a new volume (unless muted)
    /// scaled by the channel volume
    fn apply(&mut self, si: usize) {
        let p = self.d16(0x701);
        if p != 0 {
            let hz = 0xDC_B000u32 / p as u32;
            self.c_freq(self.d8(si + 8), hz);
        }
        let mut cl = 0xFF;
        let nv = self.d8(0x700);
        if nv != 0xFF && self.d8(si + 4) & 1 == 0 {
            let ax = (nv.wrapping_shl(1)) as u16 * self.d8(si + 0x0A) as u16;
            let mut ah = (ax >> 8) as u8;
            if ah != 0 {
                ah = ah.wrapping_add(1);
            }
            cl = ah >> 1;
        }
        self.c_vol(self.d8(si + 8), cl);
    }

    /// 0A3B
    fn vol_reset(&mut self, si: usize) {
        if !(self.d8(0x161) != 0 && self.d8(si + 7) > 1) {
            self.sd8(si + 7, 2);
        }
        let v = self.d8(si + 7).wrapping_sub(2);
        self.sd8(si + 7, v);
    }

    /// 0B7A: a new row
    fn new_row(&mut self) {
        let mut n = self.d16(0x164);
        let mut s = CH0;
        loop {
            self.sd8(s, 0);
            self.sd8(s + 2, 0);
            s += 0x24;
            n = n.wrapping_sub(1);
            if n == 0 || s + 0x24 > INST {
                break;
            }
        }
        let start = self.d32(0x18C);
        let len = self.m16(start);
        self.sd16(0x69A, len);
        let mut di = start.wrapping_add(2);
        let mut guard = 0;
        while self.d16(0x69A) != di.wrapping_sub(start) as u16 {
            guard += 1;
            if guard > 256 {
                break;
            }
            let f = self.m8(di);
            di = di.wrapping_add(1);
            self.sd8(0x698, f);
            let ch = self.m8(di) as usize;
            di = di.wrapping_add(1);
            let si = CH0 + (ch & 0x1F) * 0x24;
            self.sd8(0x700, 0xFF);
            self.sd16(0x701, 0);
            self.vol_reset(si);
            if self.d8(si + 8) == 0xFF {
                let bl = self.c_alloc(0xFF, 2);
                self.sd8(si + 8, bl);
            }
            self.row_note(si, &mut di);
            self.apply(si);
        }
    }

    /// 0C3B: one row entry for channel SI
    fn row_note(&mut self, si: usize, di: &mut u32) {
        self.sd8(0x699, 0);
        let f = self.d8(0x698);
        if f & 0x80 != 0 {
            let a = self.m8(*di);
            self.sd8(si, a);
            self.sd8(si + 0x1C, a);
            *di = di.wrapping_add(1);
        }
        if f & 0x40 != 0 {
            let a = self.m8(*di);
            self.sd8(si + 1, a);
            *di = di.wrapping_add(1);
            self.load_instrument(si, 0);
        }
        if f & 0x20 != 0 {
            let a = self.m8(*di).min(0x7F);
            self.sd8(si + 5, a);
            self.sd8(0x700, a);
            self.sd8(si + 7, a);
            *di = di.wrapping_add(1);
        }
        if f & 0x10 != 0 {
            let b = self.m8(*di);
            self.sd8(si + 2, b);
            let sz = PARAM_SIZES.get(b as usize).copied().unwrap_or(0);
            if sz != 0 {
                let p = self.m8(di.wrapping_add(1));
                self.sd8(si + 3, p);
            }
            *di = di.wrapping_add(sz as u32 + 1);
        }
        self.sd32(0x18C, *di);
        let note = self.d8(si);
        if note == 0xFF {
            self.sd8(si, 0);
            self.sd8(si + 0x1C, 0);
            self.sd8(si + 5, 0);
            return self.row_effect(si);
        }
        if note == 0 {
            return self.row_effect(si);
        }
        match self.d8(si + 2) {
            0x48 => {
                let a = self.d8(si + 3);
                self.set_c4spd(si, a);
            }
            0x0F | 0x10 | 0x11 => {
                let n = self.d8(si);
                if let Some(p) = self.note_period(si, n) {
                    self.sd16(si + 0x1A, p);
                }
                return self.row_effect(si);
            }
            _ => {}
        }
        if self.d8(0x699) != 1 {
            self.load_instrument(si, 1);
        }
        match self.d8(si + 2) {
            0x2D => self.restore_offset(si),
            0x29 => self.sample_offset(si),
            _ => {}
        }
        let n = self.d8(si);
        let Some(p) = self.note_period(si, n) else {
            return;
        };
        self.sd16(si + 0x18, p);
        self.sd16(0x701, p);
        if self.d8(si + 2) == 0x2C {
            let a = self.d8(si + 3);
            return self.note_delay(si, a);
        }
        let w = self.d8(si + 0x23);
        self.sd8(si + 0x20, (w & 4 == 0) as u8);
        self.sd8(si + 0x22, (w & 0x40 == 0) as u8);
        if self.d8(0x699) == 1 {
            self.c_stop(self.d8(si + 8));
            let v = self.d8(si + 8);
            self.sd8(INST + 0x33, v);
            let off = self.d32(si + 0x10);
            let al = self.c_play(off, 2);
            self.sd8(si + 8, al);
        }
        self.row_effect(si)
    }

    /// 0D59: the channel's instrument record (through the map) to 69Ch
    fn load_instrument(&mut self, si: usize, dl: u8) {
        self.sd8(0x699, 1);
        let i = self.d8(si + 1) as usize;
        let k = (self.map[i] & 0xFF) as usize;
        match self.recs.get(k) {
            Some(&r) => {
                for j in 0..0x60 {
                    self.ds[INST + j] = self.m8(r + j as u32);
                }
            }
            None => {
                self.ds[INST..INST + 0x60].fill(0);
                self.sd32(INST + 0x2D, u32::MAX);
            }
        }
        self.sd32(INST + 0x45, 0);
        let p = self.d8(si + 9);
        self.sd8(INST + 0x43, p);
        let c = self.d32(INST + 0x49);
        self.sd32(si + 0x0C, c);
        let mut al = self.d8(si + 5);
        if dl == 0 {
            self.sd8(si + 0x1D, 0);
            al = self.d8(INST + 0x44);
        }
        self.sd8(si + 5, al);
        self.sd8(0x700, al);
        self.sd8(si + 7, al);
        self.sd8(INST + 0x44, 0xFF);
        self.sd32(si + 0x10, 0);
        if self.d8(si + 4) & 2 != 0 {
            let v = self.d8(INST + 0x42) | 1;
            self.sd8(INST + 0x42, v);
        }
        if self.d8(si + 4) & 4 != 0 {
            let v = self.d8(INST + 0x42) | 2;
            self.sd8(INST + 0x42, v);
        }
    }

    /// 0A14: the period of note CL (octave << 4 | note); `None` where the original divides by zero
    fn note_period(&self, si: usize, cl: u8) -> Option<u16> {
        let b = *PERIODS.get((cl & 0xF) as usize).unwrap_or(&0) as u32;
        let b = b.wrapping_mul(0x21000) >> (cl >> 4);
        let dv = self.d32(si + 0x0C) as i32;
        if dv == 0 {
            return None;
        }
        Some(((b as i32 as i64) / dv as i64) as u16)
    }

    /// 0E08: the row effects (tick 0)
    fn row_effect(&mut self, si: usize) {
        let ax = self.d8(si + 3) as u16;
        let al = ax as u8;
        match self.d8(si + 2) {
            0x0B => self.porta_up(si, ax),
            0x0D => self.porta_down(si, ax),
            0x01 => self.vol_up(si),
            0x03 => self.vol_down(si),
            0x16 => {
                let v = (self.d8(si + 0x23) & 0xF0) | al;
                self.sd8(si + 0x23, v);
            }
            0x48 => self.set_c4spd(si, al),
            0x20 => {
                let v = (self.d8(si + 0x23) & 0x0F) | al.wrapping_shl(4);
                self.sd8(si + 0x23, v);
            }
            0x2D => self.restore_offset(si),
            0x29 => self.sample_offset(si),
            0x34 => {
                self.sd16(0x19C, ax);
                self.sd8(0x196, 2);
            }
            0x3D => {
                if al != 0 {
                    self.sd8(0x189, 0);
                    self.sd8(0x18A, al);
                }
            }
            0x3E => {
                self.sd8(0x18B, al);
                self.c_tempo(ax);
            }
            0x35 => self.pattern_loop(al),
            0x49 => self.sd8(si + 9, al),
            0x36 => {
                if self.d8(0x194) == 0 {
                    self.sd8(0x195, al);
                }
            }
            0x2A => self.retrigger(si, al),
            0x2B => self.note_cut(si, al),
            0x2C => self.note_delay(si, al),
            _ => {
                let p = self.d16(si + 0x18);
                self.sd16(0x701, p);
            }
        }
    }

    /// 0E94: the effects on the ticks between rows
    fn tick_effect(&mut self, si: usize) {
        let ax = self.d8(si + 3) as u16;
        let al = ax as u8;
        match self.d8(si + 2) {
            0x47 => self.arpeggio(si, al),
            0x0C => self.porta_up(si, ax),
            0x0E => self.porta_down(si, ax),
            0x0F => self.tone_porta(si, al),
            0x15 => {
                self.set_speed_depth(si + 0x1F, al);
                self.vibrato(si);
            }
            0x10 => {
                self.tone_porta(si, 0);
                self.vol_up(si);
            }
            0x11 => {
                self.tone_porta(si, 0);
                self.vol_down(si);
            }
            0x17 => {
                self.vibrato(si);
                self.vol_up(si);
            }
            0x18 => {
                self.vibrato(si);
                self.vol_down(si);
            }
            0x2A => self.retrigger(si, al),
            0x2B => self.note_cut(si, al),
            0x2C => self.note_delay(si, al),
            0x1F => {
                self.set_speed_depth(si + 0x21, al);
                self.tremolo(si);
            }
            0x02 | 0x05 => self.vol_up(si),
            0x04 => self.vol_down(si),
            _ => {}
        }
    }

    /// 0F06
    fn vol_up(&mut self, si: usize) {
        let mut al = self.d8(si + 3);
        if al == 0 {
            let mem = self.d8(si + 0x1D);
            al = mem & 0x7F;
            if mem & 0x80 == 0 {
                return self.slide_down(si, al);
            }
        }
        self.slide_up(si, al)
    }
    /// 0F38
    fn vol_down(&mut self, si: usize) {
        let mut al = self.d8(si + 3);
        if al == 0 {
            let mem = self.d8(si + 0x1D);
            al = mem & 0x7F;
            if mem & 0x80 != 0 {
                return self.slide_up(si, al);
            }
        }
        self.slide_down(si, al)
    }
    fn slide_up(&mut self, si: usize, al: u8) {
        self.sd8(si + 0x1D, al | 0x80);
        let v = self.d8(si + 5).wrapping_add(al);
        self.sd8(si + 5, if v >= 0x7F { 0x7F } else { v });
        self.set_vol(si);
    }
    fn slide_down(&mut self, si: usize, al: u8) {
        self.sd8(si + 0x1D, al);
        let v = self.d8(si + 5).wrapping_sub(al);
        self.sd8(si + 5, if v & 0x80 != 0 { 0 } else { v });
        self.set_vol(si);
    }
    fn set_vol(&mut self, si: usize) {
        let v = self.d8(si + 5);
        self.sd8(0x700, v);
        self.sd8(si + 7, v);
    }

    /// 0F62
    fn porta_up(&mut self, si: usize, ax: u16) {
        let p = self.d16(si + 0x18).wrapping_sub(ax).max(0x1C4);
        self.sd16(si + 0x18, p);
        self.sd16(0x701, p);
    }
    /// 0F7C
    fn porta_down(&mut self, si: usize, ax: u16) {
        let p = self.d16(si + 0x18).wrapping_add(ax).min(0xD60);
        self.sd16(si + 0x18, p);
        self.sd16(0x701, p);
    }

    /// 0F96
    fn tone_porta(&mut self, si: usize, al: u8) {
        let mut cx = self.d8(si + 0x1E);
        if al != 0 {
            cx = al;
        }
        self.sd8(si + 0x1E, cx);
        let cx = cx as i16;
        let ax = self.d16(si + 0x18) as i16;
        let bx = self.d16(si + 0x1A) as i16;
        if ax == bx {
            return;
        }
        let r = if ax > bx {
            let r = ax.wrapping_sub(cx);
            if r < bx {
                bx
            } else {
                r
            }
        } else {
            let r = ax.wrapping_add(cx);
            if r > bx {
                bx
            } else {
                r
            }
        };
        self.sd16(si + 0x18, r as u16);
        self.sd16(0x701, r as u16);
    }

    /// 0FE4 / 107A
    fn set_speed_depth(&mut self, at: usize, al: u8) {
        if al == 0 {
            return;
        }
        let mut cl = self.d8(at);
        if al & 0x0F != 0 {
            cl = (cl & 0xF0) | (al & 0x0F);
        }
        if al & 0xF0 != 0 {
            cl = (cl & 0x0F) | (al & 0xF0);
        }
        self.sd8(at, cl);
    }

    fn wave(kind: u8, idx: u8, ramp_down: bool) -> u8 {
        if kind == 0 {
            return SINE[idx as usize & 31];
        }
        let a = idx.wrapping_shl(3);
        if kind != 1 {
            0xFF
        } else if ramp_down {
            0xFF - a
        } else {
            a
        }
    }

    /// 1003
    fn vibrato(&mut self, si: usize) {
        let pos = self.d8(si + 0x20);
        let kind = self.d8(si + 0x23) & 3;
        let cl = Self::wave(kind, (pos >> 2) & 0x1F, (pos as i8) < 0);
        let sd = self.d8(si + 0x1F);
        let cx = (((sd & 0xF) << 2) as u16 * cl as u16) >> 7;
        let p = self.d16(si + 0x18);
        let ax = if (pos as i8) >= 0 {
            p.wrapping_add(cx)
        } else {
            p.wrapping_sub(cx)
        };
        self.sd16(0x701, ax);
        self.sd8(si + 0x20, pos.wrapping_add((sd >> 2) & 0x3C));
    }

    /// 1099 (the ramp's direction test is always "up", as in the original)
    fn tremolo(&mut self, si: usize) {
        let pos = self.d8(si + 0x22);
        let kind = (self.d8(si + 0x23) >> 4) & 3;
        let cl = Self::wave(kind, (pos >> 2) & 0x1F, false);
        let sd = self.d8(si + 0x21);
        let c = (((sd & 0xF) as u16 * cl as u16) >> 6) as u8;
        let v = self.d8(si + 5);
        let (mut al, carry) = if (pos as i8) >= 0 {
            v.overflowing_add(c)
        } else {
            v.overflowing_sub(c)
        };
        if carry {
            al = 0;
        }
        if (al as i8) >= 0x7F {
            al = 0x7F;
        }
        self.sd8(0x700, al);
        self.sd8(si + 0x22, pos.wrapping_add((sd >> 2) & 0x3C));
    }

    /// 1114: the 3 bytes before the row pointer
    fn sample_offset(&mut self, si: usize) {
        let o = self.d32(0x18C);
        let v = (self.m8(o.wrapping_sub(1)) as u32) << 16
            | (self.m8(o.wrapping_sub(2)) as u32) << 8
            | self.m8(o.wrapping_sub(3)) as u32;
        self.sd32(si + 0x14, v);
        self.sd32(si + 0x10, v);
    }
    /// 119A
    fn restore_offset(&mut self, si: usize) {
        let v = self.d32(si + 0x14);
        self.sd32(si + 0x10, v);
    }

    /// 1138
    fn retrigger(&mut self, si: usize, al: u8) {
        if al == 0 {
            return;
        }
        let t = self.d8(0x189);
        if t == 0 && self.d8(si) != 0 {
            return;
        }
        if t % al != 0 {
            return;
        }
        self.c_start(self.d8(si + 8), 0);
    }

    /// 1168
    fn note_cut(&mut self, si: usize, al: u8) {
        if al == self.d8(0x189) {
            self.sd8(si + 5, 0);
            self.sd8(0x700, 0);
        }
    }

    /// 1178
    fn note_delay(&mut self, si: usize, al: u8) {
        let mut cl = 0xFF;
        if al == self.d8(0x189) && self.d8(si) != 0 {
            self.c_start(self.d8(si + 8), 0);
            cl = self.d8(si + 5);
        }
        self.sd8(0x700, cl);
    }

    /// 11AC
    fn pattern_loop(&mut self, al: u8) {
        if al == 0 {
            let r = self.d16(0x180);
            self.sd16(0x1A0, r);
            return;
        }
        let c = self.d8(0x197);
        if c == 0 {
            self.sd8(0x197, al);
        } else {
            let c = c.wrapping_sub(1);
            self.sd8(0x197, c);
            if c == 0 {
                return;
            }
        }
        let r = self.d16(0x1A0);
        self.sd16(0x180, r);
        self.sd8(0x196, 1);
    }

    /// 1242
    fn set_c4spd(&mut self, si: usize, al: u8) {
        let v = C4_SPEEDS.get(al as usize).copied().unwrap_or(0x2100) as u32;
        self.sd32(si + 0x0C, v);
    }

    /// 11FC
    fn arpeggio(&mut self, si: usize, al: u8) {
        let cl = match self.d8(0x189) % 3 {
            1 => al >> 4,
            2 => al & 0xF,
            _ => 0,
        };
        let n = self.d8(si + 0x1C);
        let mut a = (n & 0xF).wrapping_add(cl);
        let mut bl = 0u8;
        while a >= 0xC {
            bl = bl.wrapping_add(0x10);
            a -= 0xC;
        }
        let c = (n & 0xF0).wrapping_add(a) | bl;
        if let Some(p) = self.note_period(si, c) {
            self.sd16(0x701, p);
        }
    }

    /// 0DDD
    fn goto_row(&mut self, bx: u16) {
        let bx = bx.min(self.d16(0x184));
        self.sd16(0x180, bx);
        let a = self.rows.get(bx as usize).copied().unwrap_or(0);
        self.sd32(0x18C, a);
    }

    /// 09AC: pattern `id` (else the first): its node + 4 and its row count
    fn find_pattern(&self, id: u32) -> (u32, u16) {
        let mut o = self.head;
        for _ in 0..0x10000 {
            if self.m32(o.wrapping_add(8)) == id || self.m32(o) == 0 {
                break;
            }
            o = self.m32(o);
        }
        if self.m32(o.wrapping_add(8)) != id {
            o = self.head;
        }
        (o.wrapping_add(4), self.m8(o.wrapping_add(0xC)) as u16)
    }

    /// 09E9: the row table of the pattern at `src`
    fn row_table(&mut self, src: u32) {
        let n = match self.m8(src.wrapping_add(8)) {
            0 => 256,
            n => n as usize,
        };
        let mut si = src.wrapping_add(0xA);
        for k in 0..n {
            self.rows[k] = si;
            si = si.wrapping_add(self.m16(si) as u32);
        }
    }

    /// 0830: the order commands up to the next pattern (or the end)
    fn commands(&mut self) {
        for _ in 0..0x1_0000 {
            let k = self.d32(0x1A8);
            let Some(&off) = self.order.get(k as usize) else {
                self.sd8(0x160, 1);
                return;
            };
            let s = self.ord;
            let mut di = s + off as u32;
            self.sd32(0x1A8, k.wrapping_add(1));
            let op = self.m8(di);
            di += 1;
            let chan = |p: &Psm| CH0 + (p.m8(di) as usize & 0x1F) * 0x24;
            match op {
                0 => {
                    self.sd8(0x160, 1);
                    return;
                }
                1 | 2 => {
                    let id = self.m32(di);
                    let (p, n) = self.find_pattern(id);
                    self.sd32(0x190, p);
                    self.sd16(0x184, n);
                    // (the original fills the row table in both cases only for 1; 2 keeps the last one)
                    if op == 1 {
                        self.row_table(p);
                        self.goto_row(0);
                        let v = self.d32(0x184);
                        self.sd32(0x1A4, v);
                    } else {
                        let r = self.m8(di + 4) as u16;
                        self.goto_row(r);
                        let last = (self.m8(di + 5) as u16).min(self.d16(0x184));
                        self.sd16(0x1A4, last);
                    }
                    return;
                }
                3 => {
                    let ax = self.m16(di);
                    let bl = self.m8(di + 2);
                    self.sd16(0x1A8, ax);
                    let c = self.d8(0x198);
                    self.sd8(0x198, if c == 0 { bl } else { c - 1 });
                }
                4 => {
                    let ax = self.m16(di);
                    self.sd16(0x1A8, ax);
                }
                5 => {
                    let bx = chan(self);
                    let al = self.m8(di + 1);
                    let v = (self.d8(bx + 4) & 0xFE) | al;
                    self.sd8(bx + 4, v);
                }
                7 => {
                    let v = self.m8(di);
                    self.sd8(0x18A, v);
                }
                8 => {
                    let v = self.m8(di);
                    self.sd8(0x18B, v);
                    self.c_tempo(v as u16);
                }
                12 => {
                    let b = self.m8(di) as usize;
                    let mut cx = (self.m8(di + 1) as u16).wrapping_sub(b as u16);
                    let mut bx = b;
                    let mut dx = self.m16(di + 2);
                    let bp = self.m16(di + 4);
                    loop {
                        if let Some(e) = self.map.get_mut(bx) {
                            *e = dx;
                        }
                        dx = dx.wrapping_add(bp);
                        bx += 1;
                        cx = cx.wrapping_sub(1);
                        if cx == 0 || bx >= 256 {
                            break;
                        }
                    }
                }
                13 => {
                    let bx = chan(self);
                    let p = self.m8(di + 1);
                    self.sd8(bx + 9, p);
                    let f = self.m8(di + 2);
                    let v = (self.d8(bx + 4) & 0xF9) | f;
                    self.sd8(bx + 4, v);
                }
                14 => {
                    let bx = chan(self);
                    let v = self.m8(di + 1);
                    self.sd8(bx + 0x0A, v);
                }
                _ => {}
            }
        }
        self.sd8(0x160, 1);
    }

    /// 07AE: 32 channel records cleared, C4 speed 2100h, no voice, full channel volume
    fn reset_channels(&mut self) {
        self.ds[CH0..CH0 + 0x480].fill(0);
        for c in 0..0x20 {
            let di = CH0 + c * 0x24;
            self.sd32(di + 0x0C, 0x2100);
            self.sd8(di + 8, 0xFF);
            self.sd8(di + 0x0A, 0xFF);
        }
    }

    fn tr(&self, f: impl FnOnce() -> String) {
        if self.trace {
            eprintln!("[card] {}", f());
        }
    }
    // the line processor's calls into the card (far [1BCh])
    fn c_freq(&mut self, v: u8, hz: u32) {
        self.tr(|| format!("freq {v} {hz}"));
        self.voice_freq(v, hz)
    }
    fn c_vol(&mut self, v: u8, c: u8) {
        self.tr(|| format!("vol {v} {c}"));
        self.voice_volume(v, c)
    }
    fn c_alloc(&mut self, ch: u8, dl: u8) -> u8 {
        let r = self.voice_alloc(ch, dl);
        self.tr(|| format!("alloc {ch} {dl} -> {r}"));
        r
    }
    fn c_stop(&mut self, v: u8) {
        self.tr(|| format!("stop {v}"));
        self.voice_stop(v)
    }
    fn c_play(&mut self, off: u32, dl: u8) -> u8 {
        let r = self.sample_play_at(off, dl);
        self.tr(|| format!("play {off} {dl} -> {r}"));
        r
    }
    fn c_start(&mut self, v: u8, off: u32) {
        self.tr(|| format!("start {v} {off}"));
        self.voice_start(v, off)
    }
    fn c_tempo(&mut self, bpm: u16) {
        self.tr(|| format!("tempo {bpm}"));
        self.set_tempo(bpm)
    }

    // ================= the card driver's voice calls (SB) =================

    /// fn 06 (058A): samples per tick = rate / (2 * BPM / 5)
    fn set_tempo(&mut self, bpm: u16) {
        let q = bpm.wrapping_shl(1) / 5;
        if q == 0 || q > 0xFF {
            return; // the original faults (#DE)
        }
        self.spt = (CARD_RATE / q as u32) as u16;
        self.countdown = 0;
    }

    /// fn 0Bh (094A): the first free voice for class `dl`, else `ch`
    fn voice_alloc(&mut self, ch: u8, dl: u8) -> u8 {
        let mut c = ch;
        for v in 0..VOICES {
            if self.voices[v].class == 0 {
                c = v as u8;
                break;
            }
        }
        if c != 0xFF {
            if let Some(v) = self.voices.get_mut(c as usize) {
                v.class = dl;
            }
        }
        c
    }

    /// fn 0Dh (0A9D): start voice `v` at `offset` into its sample
    fn voice_start(&mut self, v: u8, offset: u32) {
        if let Some(v) = self.voices.get_mut(v as usize) {
            v.pos = offset;
            v.flags |= 1;
        }
    }

    /// fn 0Fh (0AED)
    fn voice_stop(&mut self, v: u8) {
        if let Some(v) = self.voices.get_mut(v as usize) {
            v.class = 0;
            v.flags &= 0xFE;
            v.vol = 0;
        }
    }

    /// fn 10h (0B06)
    fn voice_volume(&mut self, v: u8, c: u8) {
        if c != 0xFF {
            if let Some(v) = self.voices.get_mut(v as usize) {
                v.vol = c;
            }
        }
    }

    /// fn 14h (0BAF): step = Hz / rate as 16.16, the accumulator restarts
    fn voice_freq(&mut self, v: u8, hz: u32) {
        if hz == 0 {
            return;
        }
        if let Some(v) = self.voices.get_mut(v as usize) {
            let (q, r) = (hz / CARD_RATE, hz % CARD_RATE);
            v.step_int = q as u16;
            v.step_frac = (((r as u64) << 16) / CARD_RATE as u64) as u16;
            v.acc = 0;
        }
    }

    /// fn 0Ch (0ADB) with fn 0Eh (096F): play the current instrument (69Ch) as class `dl`, from `offset`
    fn sample_play_at(&mut self, offset: u32, dl: u8) -> u8 {
        let r8 = |p: &Psm, o: usize| p.ds[INST + o];
        let r32 = |p: &Psm, o: usize| p.d32(INST + o);
        if r32(self, 0x2D) == u32::MAX || r32(self, 0x36) == 0 {
            return 0xFF;
        }
        let v = self.voice_alloc(r8(self, 0x33), dl);
        self.ds[INST + 0x33] = v;
        if v == 0xFF || v as usize >= self.voices.len() {
            return 0xFF;
        }
        let (start, len, ls, le) = (
            r32(self, 0x2D),
            r32(self, 0x36),
            r32(self, 0x3A),
            r32(self, 0x3E),
        );
        let looped = r8(self, 0) & 0x80 != 0;
        let mut vol = r8(self, 0x44);
        if vol == 0xFF {
            vol = 0;
        }
        let rate = r32(self, 0x45);
        let (fl, pan, vol2) = (r8(self, 0x42), r8(self, 0x43), r8(self, 0x44));
        {
            let x = &mut self.voices[v as usize];
            x.vol = vol;
            x.class_vol = if dl == 2 { MUSIC_VOLUME } else { SFX_VOLUME };
            x.base = start;
            x.pos = 0;
            if !looped {
                x.flags &= 0xFD;
                x.end = len.wrapping_sub(1);
            } else {
                x.flags |= 2;
                x.loop_start = if ls != 0 { ls - 1 } else { 0 };
                x.end = le.wrapping_sub(1);
            }
        }
        self.voice_freq(v, rate);
        let x = &mut self.voices[v as usize];
        x.flags = if fl & 1 != 0 {
            x.flags | 4
        } else {
            x.flags & 0xFB
        };
        x.flags = if fl & 2 != 0 {
            x.flags | 8
        } else {
            x.flags & 0xF7
        };
        x.pan = pan;
        self.voice_volume(v, vol2);
        self.voice_start(v, offset);
        v
    }

    // ================= the card's mixer =================

    /// Renders `frames` stereo frames of the card's 8-bit output (unsigned, as the DMA buffer held them),
    /// running the sequencer at its ticks (the poll, 0C7C)
    pub fn render(&mut self, out: &mut Vec<[u8; 2]>, frames: usize) {
        let mut left = frames;
        while left > 0 {
            let mut cx = usize::MAX;
            if !self.ended() {
                if self.countdown == 0 {
                    if self.tick() {
                        // the song ended: its voices are silenced (0C38)
                        for v in self.voices.iter_mut() {
                            if v.class == 2 {
                                v.flags = 0;
                                v.class = 0;
                            }
                        }
                        for c in 0..0x20 {
                            self.ds[CH0 + c * 0x24 + 8] = 0xFF;
                        }
                        if self.looping {
                            self.restart();
                            continue;
                        }
                    } else {
                        self.countdown = self.spt;
                    }
                }
                if !self.ended() {
                    cx = self.countdown as usize;
                }
            }
            let n = cx.min(left).min(self.chunk);
            left -= n;
            if !self.ended() {
                self.countdown -= n as u16;
            }
            self.mix(out, n);
        }
    }

    /// 0FB0 + 0DB3: mix `n` frames of every playing voice, then the output table
    fn mix(&mut self, out: &mut Vec<[u8; 2]>, n: usize) {
        let mut sums = std::mem::take(&mut self.sums);
        sums.clear();
        sums.resize(2 * n, 0);
        for v in 0..VOICES {
            let x = self.voices[v];
            if x.flags & 1 == 0 {
                continue;
            }
            let vol = ((x.vol as u16 * x.class_vol as u16) >> 8) as u8 & 0x7F;
            let (kind, chan) = if x.flags & 4 != 0 {
                (MixLoop::Inverted, 0)
            } else if x.flags & 8 != 0 {
                (MixLoop::Both, 0)
            } else if x.pan == 0x81 {
                (MixLoop::One, 0)
            } else if x.pan == 0x7F {
                (MixLoop::One, 1)
            } else {
                (MixLoop::Panned, 0)
            };
            let (l, r) = if kind == MixLoop::Panned {
                let al = x.pan.wrapping_add(0x7F);
                if al < 0x80 {
                    (vol, ((al as u16 * vol as u16) >> 7) as u8)
                } else {
                    (((al.wrapping_neg() as u16 * vol as u16) >> 7) as u8, vol)
                }
            } else {
                (vol, 0)
            };
            self.mix_voice(v, &mut sums, chan, n, kind, l, r);
        }
        for f in 0..n {
            let conv = |s: i16| self.clip[((s as i32 + 0x800).clamp(0, 0xFFF)) as usize];
            out.push([conv(sums[2 * f]), conv(sums[2 * f + 1])]);
        }
        self.sums = sums;
    }

    /// 1124 / 1200 and the inner loops: one voice's frames, in runs ending at the sample's end
    #[allow(clippy::too_many_arguments)]
    fn mix_voice(
        &mut self,
        v: usize,
        sums: &mut [i16],
        chan: usize,
        n: usize,
        kind: MixLoop,
        lvol: u8,
        rvol: u8,
    ) {
        let mut x = self.voices[v];
        let mut o = 0usize; // output frame
        let mut left = n as u32;
        let step = (x.step_int as u32) << 16 | x.step_frac as u32;
        let row = (lvol as i32) >> 2;
        let row_r = (rvol as i32) >> 2;
        'outer: while left != 0 {
            let room = x.end.wrapping_sub(x.pos);
            let mut run = if (left.wrapping_mul(step) >> 16) < room {
                left
            } else {
                if step == 0 {
                    break;
                }
                let num = room << 16;
                let (a, r) = (num / step, num % step);
                if r != 0 {
                    a + 1
                } else {
                    a
                }
            };
            loop {
                if run == 0 {
                    break 'outer;
                }
                run = run.min(left);
                left -= run;
                if x.flags & 1 == 0 {
                    o += run as usize;
                    break;
                }
                if lvol == 0 {
                    // silent: the position moves arithmetically (the fraction's carry is lost, as in the original)
                    let e = (x.step_frac as u32).wrapping_mul(run);
                    x.acc = x.acc.wrapping_add(e as u16);
                    x.pos = x
                        .pos
                        .wrapping_add((x.step_int as u32).wrapping_mul(run).wrapping_add(e >> 16));
                    o += run as usize;
                    break;
                }
                for _ in 0..run {
                    let b = self
                        .mem
                        .get(x.base.wrapping_add(x.pos) as usize)
                        .copied()
                        .unwrap_or(0x80) as i32
                        - 128;
                    let w = ((b * row) >> 5) as i16;
                    let k = 2 * o;
                    match kind {
                        MixLoop::One => sums[k + chan] = sums[k + chan].wrapping_add(w),
                        MixLoop::Both => {
                            sums[k] = sums[k].wrapping_add(w);
                            sums[k + 1] = sums[k + 1].wrapping_add(w);
                        }
                        MixLoop::Inverted => {
                            sums[k] = sums[k].wrapping_add(w);
                            sums[k + 1] = sums[k + 1].wrapping_sub(w);
                        }
                        MixLoop::Panned => {
                            sums[k] = sums[k].wrapping_add(w);
                            sums[k + 1] = sums[k + 1].wrapping_add(((b * row_r) >> 5) as i16);
                        }
                    }
                    o += 1;
                    let (na, c) = x.acc.overflowing_add(x.step_frac);
                    x.acc = na;
                    x.pos = x.pos.wrapping_add(x.step_int as u32).wrapping_add(c as u32);
                }
                if x.pos < x.end {
                    break;
                }
                if x.flags & 2 != 0 {
                    x.pos = x.loop_start;
                    break;
                }
                x.flags &= 0xFE;
                run = left;
            }
        }
        self.voices[v] = x;
    }
}

/// SB 20CD: the output table for amplification `bx`: a ramp of 10000h / bx steps centred in 1000h
/// entries, zeros below, FFh above
fn build_clip(t: &mut [u8], bx: u32) {
    let q = (0x10000 / bx) as usize;
    let si = (0x10000 / q as u32) as u16;
    let zeros = (0x1000 - q) >> 1;
    let mut ax = 0u16;
    for (i, e) in t.iter_mut().enumerate() {
        *e = if i < zeros {
            0
        } else if i < zeros + q {
            let v = (ax >> 8) as u8;
            ax = ax.wrapping_add(si);
            v
        } else {
            0xFF
        };
    }
}

/// The JJ1 port's sound options ("period hardware" colouring), for the JJ1 music
#[derive(Clone, Debug, PartialEq)]
pub struct MusicFx {
    /// off | card | muffled
    pub lowpass: String,
    /// 0..100
    pub hiss: u32,
    /// 0 | 50 | 60 (Hz)
    pub hum: u32,
    /// off | desktop | tiny
    pub speaker: String,
    /// 8-bit DAC truncation
    pub crush: bool,
    /// nearest resampling (aliasing, like cheap DACs); else linear
    pub nearest: bool,
}

impl Default for MusicFx {
    fn default() -> Self {
        MusicFx {
            lowpass: "off".into(),
            hiss: 0,
            hum: 0,
            speaker: "off".into(),
            crush: false,
            nearest: false,
        }
    }
}

impl MusicFx {
    /// `key=value` (one of lowpass, hiss, hum, speaker, crush, resample)
    pub fn set(&mut self, kv: &str) -> Result<(), String> {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| format!("{kv}: expected key=value"))?;
        let num = |v: &str| {
            v.parse::<u32>()
                .map_err(|_| format!("{k}: {v} is not a number"))
        };
        match k {
            "lowpass" | "filter" if ["off", "card", "muffled"].contains(&v) => {
                self.lowpass = v.into()
            }
            "hiss" => self.hiss = num(v)?.min(100),
            "hum" if ["0", "50", "60"].contains(&v) => self.hum = num(v)?,
            "speaker" | "speakers" if ["off", "desktop", "tiny"].contains(&v) => {
                self.speaker = v.into()
            }
            "crush" | "dac8" => self.crush = matches!(v, "on" | "1" | "true" | "yes"),
            "resample" if ["linear", "nearest"].contains(&v) => self.nearest = v == "nearest",
            _ => return Err(format!("{kv}: unknown option or value")),
        }
        Ok(())
    }
}

fn one_pole(fc: f64, rate: f64) -> f64 {
    1.0 - (-2.0 * std::f64::consts::PI * fc / rate).exp()
}

/// `AudioFx` of the JJ1 port (src/baseline/frontend.rs), the volume left to the caller
struct AudioFx {
    crush: bool,
    lp: Option<(f64, [f64; 4])>,
    hp: Option<(f64, [f64; 4])>,
    spk_lp: Option<(f64, [f64; 2])>,
    soft_clip: bool,
    hiss: f64,
    hum: f64,
    hum_hz: f64,
    phase: f64,
    rate: f64,
    rng: u32,
}

impl AudioFx {
    fn new(c: &MusicFx, rate: u32) -> Self {
        let r = rate as f64;
        let lp = match c.lowpass.as_str() {
            "card" => Some((one_pole(9_000.0, r), [0.0; 4])),
            "muffled" => Some((one_pole(3_200.0, r), [0.0; 4])),
            _ => None,
        };
        let (hp, spk_lp, soft_clip) = match c.speaker.as_str() {
            "desktop" => (
                Some((one_pole(140.0, r), [0.0; 4])),
                Some((one_pole(8_500.0, r), [0.0; 2])),
                false,
            ),
            "tiny" => (
                Some((one_pole(450.0, r), [0.0; 4])),
                Some((one_pole(4_500.0, r), [0.0; 2])),
                true,
            ),
            _ => (None, None, false),
        };
        AudioFx {
            crush: c.crush,
            lp,
            hp,
            spk_lp,
            soft_clip,
            hiss: c.hiss as f64 * 8.0,
            hum: if c.hum > 0 { 220.0 } else { 0.0 },
            hum_hz: c.hum as f64,
            phase: 0.0,
            rate: r,
            rng: 0x1234_5678,
        }
    }

    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f64 / u32::MAX as f64) * 2.0 - 1.0
    }

    fn process(&mut self, mut l: f64, mut r: f64) -> (f64, f64) {
        if self.crush {
            l = ((l as i32) >> 8 << 8) as f64;
            r = ((r as i32) >> 8 << 8) as f64;
        }
        if let Some((a, st)) = self.lp.as_mut() {
            st[0] += *a * (l - st[0]);
            st[1] += *a * (r - st[1]);
            st[2] += *a * (st[0] - st[2]);
            st[3] += *a * (st[1] - st[3]);
            l = st[2];
            r = st[3];
        }
        if self.hiss > 0.0 {
            l += self.noise() * self.hiss;
            r += self.noise() * self.hiss;
        }
        if self.hum > 0.0 {
            self.phase += self.hum_hz / self.rate;
            let p = self.phase * 2.0 * std::f64::consts::PI;
            let h = self.hum * (p.sin() + 0.5 * (2.0 * p).sin() + 0.25 * (3.0 * p).sin());
            l += h;
            r += h;
        }
        if let Some((a, st)) = self.hp.as_mut() {
            st[0] += *a * (l - st[0]);
            st[2] += *a * (r - st[2]);
            l -= st[0];
            r -= st[2];
        }
        if let Some((a, st)) = self.spk_lp.as_mut() {
            st[0] += *a * (l - st[0]);
            st[1] += *a * (r - st[1]);
            l = st[0];
            r = st[1];
        }
        if self.soft_clip {
            let k = 22000.0;
            l = k * (l / k).tanh();
            r = k * (r / k).tanh();
        }
        (l, r)
    }
}

/// A JJ1 song as a stream at the output rate: the card's output resampled (linear or nearest, as the JJ1
/// port does) and coloured by [`MusicFx`]
pub struct PsmStream {
    psm: Psm,
    fx: AudioFx,
    nearest: bool,
    /// card frames per output frame
    step: f64,
    /// position between `prev` and `cur` (0..1)
    t: f64,
    prev: (f64, f64),
    cur: (f64, f64),
    card: Vec<[u8; 2]>,
    next: usize,
    /// 0..1
    pub gain: f32,
}

impl PsmStream {
    pub fn new(psm: Psm, fx: &MusicFx, out_rate: u32) -> PsmStream {
        PsmStream {
            psm,
            fx: AudioFx::new(fx, out_rate),
            nearest: fx.nearest,
            step: CARD_RATE as f64 / out_rate as f64,
            t: 1.0,
            prev: (0.0, 0.0),
            cur: (0.0, 0.0),
            card: Vec::new(),
            next: 0,
            gain: 1.0,
        }
    }

    fn card_frame(&mut self) -> (f64, f64) {
        if self.next >= self.card.len() {
            self.card.clear();
            self.next = 0;
            self.psm.render(&mut self.card, 256);
        }
        let [l, r] = self.card[self.next];
        self.next += 1;
        // the card's 8-bit unsigned samples, as 16-bit
        (
            ((l as i32 - 128) << 8) as f64,
            ((r as i32 - 128) << 8) as f64,
        )
    }

    /// Adds `acc.len() / 2` stereo frames into `acc`
    pub fn mix_into(&mut self, acc: &mut [i32]) {
        for f in acc.chunks_mut(2) {
            while self.t >= 1.0 {
                self.prev = self.cur;
                self.cur = self.card_frame();
                self.t -= 1.0;
            }
            let (l, r) = if self.nearest {
                self.cur
            } else {
                (
                    self.prev.0 + (self.cur.0 - self.prev.0) * self.t,
                    self.prev.1 + (self.cur.1 - self.prev.1) * self.t,
                )
            };
            self.t += self.step;
            let (l, r) = self.fx.process(l, r);
            let g = self.gain as f64;
            f[0] += (l * g).clamp(-32768.0, 32767.0) as i32;
            f[1] += (r * g).clamp(-32768.0, 32767.0) as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_table_amplification_c0() {
        let mut t = vec![0u8; 0x1000];
        build_clip(&mut t, 0xC0);
        // 341 steps from 1877: sum 0 (entry 800h) is the middle
        assert_eq!(t[1876], 0);
        assert_eq!(t[1877], 0);
        assert_eq!(t[1878], 0);
        assert_eq!(t[0x800], ((0x800 - 1877) as u32 * 192 >> 8) as u8);
        assert_eq!(t[2218], 0xFF);
    }
}
