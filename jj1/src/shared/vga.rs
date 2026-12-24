//! VGA emulation: planar memory, sequencer, graphics controller, CRTC,
//! attribute controller, DAC, and register-derived display timing.

#[derive(Clone, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,      // palette indices
    pub palette: [u32; 256],  // 0x00RRGGBB
    pub text_mode: bool,
}

#[derive(Clone, PartialEq)]
pub struct Vga {
    pub planes: Vec<[u8; 4]>, // 64K addresses x 4 planes
    latch: [u8; 4],
    pub seq: [u8; 8],
    seq_idx: u8,
    pub gc: [u8; 16],
    gc_idx: u8,
    pub crtc: [u8; 32],
    crtc_idx: u8,
    pub attr: [u8; 32],
    attr_idx: u8,
    attr_flip: bool,
    pub misc: u8,
    pub dac: [[u8; 3]; 256],
    dac_widx: u8,
    dac_wsub: u8,
    dac_ridx: u8,
    dac_rsub: u8,
    pub pel_mask: u8,
    // timing
    epoch: u64,
    frame_ns: u64,
    line_ns: u64,
    vtotal: u32,
    vrs: u32,
    vre_len: u32,
    hde_ns: u64,
    vde: u32,
    timing_dirty: bool,
    last_frame_no: u64,
    pub frame_count: u64,
    pub frame_ready: bool,
    pub front: Frame,
    /// the display start `front` was scanned from
    pub shown_start: u16,
    pub retrace_polls: u64,
    /// 256 CP437 glyphs, 16 rows each (bit 7 = leftmost pixel)
    pub font: Vec<[u8; 16]>,
    /// copy of text memory (B8000) taken at render time
    pub text: Vec<u8>,
    /// optional per-frame hash log (frame number, hash) recorded at render time
    pub frame_log: Option<Vec<(u64, u64)>>,
}

const MODE3_CRTC: [u8; 25] = [
    0x5F, 0x4F, 0x50, 0x82, 0x55, 0x81, 0xBF, 0x1F, 0x00, 0x4F, 0x0D, 0x0E, 0x00, 0x00, 0x00, 0x00, 0x9C, 0x8E,
    0x8F, 0x28, 0x1F, 0x96, 0xB9, 0xA3, 0xFF,
];
const MODE13_CRTC: [u8; 25] = [
    0x5F, 0x4F, 0x50, 0x82, 0x54, 0x80, 0xBF, 0x1F, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x9C, 0x8E,
    0x8F, 0x28, 0x40, 0x96, 0xB9, 0xA3, 0xFF,
];

impl Vga {
    /// Zero the purely time-derived bookkeeping before a verification compare:
    /// Rust routines take no emulated time, so the instant at which a lazily
    /// recomputed timing epoch starts may legitimately differ.
    pub fn normalize_for_compare(&mut self) {
        self.retrace_polls = 0;
        self.epoch = 0;
    }

    /// Human-readable first difference between two VGA states (verification aid).
    pub fn diff(&self, o: &Vga) -> String {
        if let Some(i) = (0..self.planes.len()).find(|&i| self.planes[i] != o.planes[i]) {
            return format!("plane mem @{:04x}: {:02x?} vs {:02x?}", i, self.planes[i], o.planes[i]);
        }
        if self.latch != o.latch {
            return format!("latch {:02x?} vs {:02x?}", self.latch, o.latch);
        }
        if self.seq != o.seq || self.gc != o.gc || self.crtc != o.crtc || self.attr != o.attr {
            return "registers".into();
        }
        if self.dac != o.dac {
            return "dac".into();
        }
        let mut f = Vec::new();
        macro_rules! chk {
            ($($n:ident),*) => { $( if self.$n != o.$n { f.push(format!("{} {:?} vs {:?}", stringify!($n), self.$n, o.$n)); } )* };
        }
        chk!(seq_idx, gc_idx, crtc_idx, attr_idx, attr_flip, misc, dac_widx, dac_wsub, dac_ridx, dac_rsub, pel_mask, epoch, frame_ns, line_ns, vtotal, vrs, vre_len, hde_ns, vde, timing_dirty, last_frame_no, frame_count, frame_ready);
        if self.front != o.front {
            f.push("front buffer".into());
        }
        if self.text != o.text {
            f.push("text copy".into());
        }
        if f.is_empty() {
            "other state".into()
        } else {
            f.join(", ")
        }
    }
    pub fn snapshot(&self) -> Vga {
        self.clone()
    }
    pub fn restore(&mut self, s: &Vga) {
        *self = s.clone();
    }
    pub fn new() -> Self {
        let mut v = Vga {
            planes: vec![[0; 4]; 65536],
            latch: [0; 4],
            seq: [0x03, 0x00, 0x03, 0x00, 0x02, 0, 0, 0],
            seq_idx: 0,
            gc: [0, 0, 0, 0, 0, 0x10, 0x0E, 0x00, 0xFF, 0, 0, 0, 0, 0, 0, 0],
            gc_idx: 0,
            crtc: [0; 32],
            crtc_idx: 0,
            attr: [0; 32],
            attr_idx: 0,
            attr_flip: false,
            misc: 0x67,
            dac: [[0; 3]; 256],
            dac_widx: 0,
            dac_wsub: 0,
            dac_ridx: 0,
            dac_rsub: 0,
            pel_mask: 0xFF,
            epoch: 0,
            frame_ns: 14_268_000,
            line_ns: 31_778,
            vtotal: 449,
            vrs: 412,
            vre_len: 2,
            hde_ns: 25_422,
            vde: 400,
            timing_dirty: true,
            last_frame_no: 0,
            frame_count: 0,
            frame_ready: false,
            front: Frame { width: 320, height: 200, pixels: vec![0; 320 * 200], palette: [0; 256], text_mode: true },
            shown_start: 0,
            retrace_polls: 0,
            font: crate::font::load_cp437(),
            text: vec![0; 0x8000],
            frame_log: None,
        };
        v.crtc[..25].copy_from_slice(&MODE3_CRTC);
        v.text_palette();
        v.attr[0x10] = 0x0C;
        v.attr[0x12] = 0x0F;
        v.attr[0x13] = 0x08;
        v.recompute_timing(0);
        v
    }

    /// BIOS mode set (INT 10h AH=00).
    pub fn set_mode(&mut self, mode: u8, now: u64) {
        match mode & 0x7F {
            0x13 => {
                self.crtc[..25].copy_from_slice(&MODE13_CRTC);
                self.seq = [0x03, 0x01, 0x0F, 0x00, 0x0E, 0, 0, 0];
                self.gc = [0, 0, 0, 0, 0, 0x40, 0x05, 0x0F, 0xFF, 0, 0, 0, 0, 0, 0, 0];
                for i in 0..16 {
                    self.attr[i] = i as u8;
                }
                self.attr[0x10] = 0x41;
                self.attr[0x11] = 0;
                self.attr[0x12] = 0x0F;
                self.attr[0x13] = 0;
                self.attr[0x14] = 0;
                self.misc = 0x63;
                self.default_palette();
                if mode & 0x80 == 0 {
                    for p in self.planes.iter_mut() {
                        *p = [0; 4];
                    }
                }
            }
            _ => {
                self.text_palette();
                self.crtc[..25].copy_from_slice(&MODE3_CRTC);
                self.seq = [0x03, 0x00, 0x03, 0x00, 0x02, 0, 0, 0];
                self.gc = [0, 0, 0, 0, 0, 0x10, 0x0E, 0x00, 0xFF, 0, 0, 0, 0, 0, 0, 0];
                self.attr[0x10] = 0x0C;
                self.attr[0x13] = 0x08;
                self.misc = 0x67;
            }
        }
        self.pel_mask = 0xFF;
        self.timing_dirty = true;
        self.recompute_timing(now);
    }

    /// Mode 3: attribute palette -> EGA 64-colour DAC entries.
    fn text_palette(&mut self) {
        const MAP: [u8; 16] = [0, 1, 2, 3, 4, 5, 20, 7, 56, 57, 58, 59, 60, 61, 62, 63];
        for i in 0..16 {
            self.attr[i] = MAP[i];
        }
        self.attr[0x10] = 0x0C;
        for i in 0..64u8 {
            let c = |hi: u8, lo: u8| 42 * ((i >> hi) & 1) + 21 * ((i >> lo) & 1);
            self.dac[i as usize] = [c(2, 5), c(1, 4), c(0, 3)];
        }
    }

    fn default_palette(&mut self) {
        // Standard VGA mode 13h default palette (first 16 EGA colors, gray ramp, then hue table)
        const EGA: [[u8; 3]; 16] = [
            [0, 0, 0], [0, 0, 42], [0, 42, 0], [0, 42, 42], [42, 0, 0], [42, 0, 42], [42, 21, 0], [42, 42, 42],
            [21, 21, 21], [21, 21, 63], [21, 63, 21], [21, 63, 63], [63, 21, 21], [63, 21, 63], [63, 63, 21], [63, 63, 63],
        ];
        for i in 0..16 {
            self.dac[i] = EGA[i];
        }
        const GRAY: [u8; 16] = [0, 5, 8, 11, 14, 17, 20, 24, 28, 32, 36, 40, 45, 50, 56, 63];
        for i in 0..16 {
            self.dac[16 + i] = [GRAY[i]; 3];
        }
        for i in 32..256 {
            self.dac[i] = [0, 0, 0];
        }
    }

    pub fn graphics(&self) -> bool {
        self.gc[6] & 1 != 0
    }

    // ---------------- memory ----------------
    fn map(&self, a: u32) -> Option<u32> {
        if !self.graphics() {
            return None;
        }
        let (lo, size) = match (self.gc[6] >> 2) & 3 {
            0 => (0xA0000, 0x20000),
            1 => (0xA0000, 0x10000),
            2 => (0xB0000, 0x8000),
            _ => (0xB8000, 0x8000),
        };
        if a >= lo && a < lo + size { Some((a - lo) & 0xFFFF) } else { None }
    }

    pub fn mem_read(&mut self, a: u32) -> Option<u8> {
        let off = self.map(a)?;
        if self.seq[4] & 8 != 0 {
            // chain-4
            let o = (off & !3) as usize;
            self.latch = self.planes[o];
            return Some(self.planes[o][(off & 3) as usize]);
        }
        let o = off as usize;
        self.latch = self.planes[o];
        if self.gc[5] & 8 != 0 {
            // read mode 1: color compare
            let mut r = 0u8;
            for bit in 0..8 {
                let mut eq = true;
                for p in 0..4 {
                    if self.gc[7] & (1 << p) != 0 {
                        let pix = (self.latch[p] >> bit) & 1;
                        if pix != (self.gc[2] >> p) & 1 {
                            eq = false;
                        }
                    }
                }
                if eq {
                    r |= 1 << bit;
                }
            }
            Some(r)
        } else {
            Some(self.latch[(self.gc[4] & 3) as usize])
        }
    }

    pub fn mem_write(&mut self, a: u32, v: u8) -> bool {
        let Some(off) = self.map(a) else { return false };
        if self.seq[4] & 8 != 0 {
            let o = (off & !3) as usize;
            let p = (off & 3) as usize;
            if self.seq[2] & (1 << p) != 0 {
                self.planes[o][p] = v;
            }
            return true;
        }
        let o = off as usize;
        let mm = self.seq[2];
        let mode = self.gc[5] & 3;
        let func = (self.gc[3] >> 3) & 3;
        let rot = self.gc[3] & 7;
        let bitmask = self.gc[8];
        let mut data = [0u8; 4];
        match mode {
            1 => {
                data = self.latch;
                for p in 0..4 {
                    if mm & (1 << p) != 0 {
                        self.planes[o][p] = data[p];
                    }
                }
                return true;
            }
            0 => {
                let v = v.rotate_right(rot as u32);
                for p in 0..4 {
                    data[p] = if self.gc[1] & (1 << p) != 0 {
                        if self.gc[0] & (1 << p) != 0 { 0xFF } else { 0 }
                    } else {
                        v
                    };
                }
                self.apply(o, mm, func, bitmask, data);
            }
            2 => {
                for p in 0..4 {
                    data[p] = if v & (1 << p) != 0 { 0xFF } else { 0 };
                }
                self.apply(o, mm, func, bitmask, data);
            }
            _ => {
                let v = v.rotate_right(rot as u32);
                let bm = v & bitmask;
                for p in 0..4 {
                    data[p] = if self.gc[0] & (1 << p) != 0 { 0xFF } else { 0 };
                }
                self.apply(o, mm, func, bm, data);
            }
        }
        true
    }

    fn apply(&mut self, o: usize, mm: u8, func: u8, bitmask: u8, data: [u8; 4]) {
        for p in 0..4 {
            if mm & (1 << p) == 0 {
                continue;
            }
            let l = self.latch[p];
            let d = match func {
                0 => data[p],
                1 => data[p] & l,
                2 => data[p] | l,
                _ => data[p] ^ l,
            };
            self.planes[o][p] = (d & bitmask) | (l & !bitmask);
        }
    }

    // ---------------- ports ----------------
    pub fn port_in(&mut self, port: u16, now: u64) -> u8 {
        match port {
            0x3C0 => self.attr_idx,
            0x3C1 => self.attr[(self.attr_idx & 0x1F) as usize],
            0x3C2 => 0x10,
            0x3C4 => self.seq_idx,
            0x3C5 => self.seq[(self.seq_idx & 7) as usize],
            0x3C6 => self.pel_mask,
            0x3C7 => 0x03,
            0x3C8 => self.dac_widx,
            0x3C9 => {
                let v = self.dac[self.dac_ridx as usize][self.dac_rsub as usize];
                self.dac_rsub += 1;
                if self.dac_rsub == 3 {
                    self.dac_rsub = 0;
                    self.dac_ridx = self.dac_ridx.wrapping_add(1);
                }
                v
            }
            0x3CC => self.misc,
            0x3CE => self.gc_idx,
            0x3CF => self.gc[(self.gc_idx & 15) as usize],
            0x3D4 | 0x3B4 => self.crtc_idx,
            0x3D5 | 0x3B5 => self.crtc[(self.crtc_idx & 31) as usize],
            0x3DA | 0x3BA => {
                self.attr_flip = false;
                self.retrace_polls += 1;
                self.status(now)
            }
            _ => 0xFF,
        }
    }

    /// The attribute register the next write to 3C0h goes to, if that write
    /// is a data write (not an index write)
    pub fn attr_data_reg(&self) -> Option<u8> {
        self.attr_flip.then_some(self.attr_idx & 0x1F)
    }

    /// CRTC display start (registers 0Ch/0Dh)
    pub fn crtc_start(&self) -> u16 {
        (self.crtc[0x0C] as u16) << 8 | self.crtc[0x0D] as u16
    }

    pub fn port_out(&mut self, port: u16, v: u8, now: u64) {
        match port {
            0x3C0 => {
                if !self.attr_flip {
                    self.attr_idx = v;
                } else {
                    let i = (self.attr_idx & 0x1F) as usize;
                    let changed = self.attr[i] != v;
                    self.attr[i] = v;
                    // Pel panning written in the vertical blank after the
                    // frame was rendered (at retrace start) applies to that
                    // frame on real hardware: the picture is scanned only
                    // after the blank. Games set the display start, wait for
                    // the retrace, then set the panning; rendering without
                    // it showed every scrolled frame 1-3 pixels off.
                    if i == 0x13 && changed && self.in_blank_after_render(now) {
                        self.rerender();
                    }
                }
                self.attr_flip = !self.attr_flip;
            }
            0x3C2 => {
                self.misc = v;
                self.timing_dirty = true;
            }
            0x3C4 => self.seq_idx = v,
            0x3C5 => {
                self.seq[(self.seq_idx & 7) as usize] = v;
                if self.seq_idx & 7 == 1 {
                    self.timing_dirty = true;
                }
            }
            0x3C6 => self.pel_mask = v,
            0x3C7 => {
                self.dac_ridx = v;
                self.dac_rsub = 0;
            }
            0x3C8 => {
                self.dac_widx = v;
                self.dac_wsub = 0;
            }
            0x3C9 => {
                self.dac[self.dac_widx as usize][self.dac_wsub as usize] = v & 0x3F;
                self.dac_wsub += 1;
                if self.dac_wsub == 3 {
                    self.dac_wsub = 0;
                    self.dac_widx = self.dac_widx.wrapping_add(1);
                }
            }
            0x3CE => self.gc_idx = v,
            0x3CF => self.gc[(self.gc_idx & 15) as usize] = v,
            0x3D4 | 0x3B4 => self.crtc_idx = v,
            0x3D5 | 0x3B5 => {
                let i = (self.crtc_idx & 31) as usize;
                // write protect for 0-7 when CRTC11 bit7 set (except overflow bit4)
                if i < 8 && self.crtc[0x11] & 0x80 != 0 {
                    if i == 7 {
                        self.crtc[7] = (self.crtc[7] & !0x10) | (v & 0x10);
                    }
                    return;
                }
                self.crtc[i] = v;
                if matches!(i, 0 | 1 | 6 | 7 | 0x10 | 0x11 | 0x12 | 9) {
                    self.timing_dirty = true;
                }
            }
            _ => {}
        }
        if self.timing_dirty {
            self.recompute_timing(now);
        }
    }

    // ---------------- timing ----------------
    fn recompute_timing(&mut self, now: u64) {
        let c = &self.crtc;
        let ov = c[7] as u32;
        let vtotal = (c[6] as u32 | (ov & 1) << 8 | ((ov >> 5) & 1) << 9) + 2;
        let vrs = c[0x10] as u32 | ((ov >> 2) & 1) << 8 | ((ov >> 7) & 1) << 9;
        let vre = (c[0x11] & 0x0F) as u32;
        let vre_len = ((vre.wrapping_sub(vrs)) & 0x0F).max(1);
        let vde = (c[0x12] as u32 | ((ov >> 1) & 1) << 8 | ((ov >> 6) & 1) << 9) + 1;
        let htotal = c[0] as u64 + 5;
        let hde = c[1] as u64 + 1;
        let dots = if self.seq[1] & 1 != 0 { 8 } else { 9 };
        let clock_hz: u64 = if (self.misc >> 2) & 3 == 1 { 28_322_000 } else { 25_175_000 };
        let line_ns = htotal * dots * 1_000_000_000 / clock_hz;
        let hde_ns = hde * dots * 1_000_000_000 / clock_hz;
        let frame_ns = line_ns * vtotal as u64;
        if frame_ns != self.frame_ns || line_ns != self.line_ns || vrs != self.vrs {
            // keep frame numbering monotonic: start new epoch at current frame boundary
            let fno = self.frame_no(now);
            self.epoch = now;
            self.last_frame_no = 0;
            let _ = fno;
        }
        self.vtotal = vtotal;
        self.vrs = vrs;
        self.vre_len = vre_len;
        self.vde = vde;
        self.line_ns = line_ns.max(1000);
        self.hde_ns = hde_ns;
        self.frame_ns = frame_ns.max(1_000_000);
        self.timing_dirty = false;
    }

    #[inline]
    /// `now` lies between this frame's retrace start (where it was
    /// rendered) and the end of the frame (the next one's display start)
    fn in_blank_after_render(&self, now: u64) -> bool {
        if self.timing_dirty || self.frame_count == 0 {
            return false;
        }
        let rs = self.vrs as u64 * self.line_ns;
        if now < self.epoch + rs {
            return false;
        }
        let fno = (now - self.epoch - rs) / self.frame_ns + 1;
        let pos = now.saturating_sub(self.epoch) % self.frame_ns;
        fno == self.last_frame_no && pos >= rs
    }

    /// Render the current frame again (same frame number), replacing its
    /// logged hash
    fn rerender(&mut self) {
        self.render();
        if let Some(log) = self.frame_log.as_mut() {
            let f = &self.front;
            let mut h: u64 = 0xcbf29ce484222325;
            for &p in &f.pixels[..f.width * f.height] {
                h = (h ^ p as u64).wrapping_mul(0x100000001b3);
            }
            for c in f.palette {
                h = (h ^ c as u64).wrapping_mul(0x100000001b3);
            }
            if let Some(last) = log.last_mut().filter(|l| l.0 == self.frame_count) {
                last.1 = h;
            } else {
                log.push((self.frame_count, h));
            }
        }
    }

    fn frame_no(&self, now: u64) -> u64 {
        now.saturating_sub(self.epoch) / self.frame_ns
    }

    /// Time of the next vertical retrace start.
    pub fn next_event(&self, now: u64) -> u64 {
        let rs = self.vrs as u64 * self.line_ns;
        let base = self.epoch + self.frame_no(now) * self.frame_ns;
        let t = base + rs;
        if t > now { t } else { t + self.frame_ns }
    }

    pub fn in_retrace(&self, now: u64) -> bool {
        let pos = now.saturating_sub(self.epoch) % self.frame_ns;
        let line = (pos / self.line_ns) as u32;
        line >= self.vrs && line < self.vrs + self.vre_len
    }

    /// Status register value without side effects.
    pub fn peek_status(&self, now: u64) -> u8 {
        let pos = now.saturating_sub(self.epoch) % self.frame_ns;
        let line = (pos / self.line_ns) as u32;
        let inl = pos % self.line_ns;
        let vr = line >= self.vrs && line < self.vrs + self.vre_len;
        let blank = line >= self.vde || inl >= self.hde_ns;
        (if vr { 8 } else { 0 }) | (if blank { 1 } else { 0 })
    }

    /// Earliest time > now at which (status & mask) differs from its value at now.
    pub fn next_status_change(&self, now: u64, mask: u8) -> u64 {
        let cur = self.peek_status(now) & mask;
        let fstart = self.epoch + now.saturating_sub(self.epoch) / self.frame_ns * self.frame_ns;
        let mut cands = Vec::with_capacity(8);
        for f in 0..2u64 {
            let b = fstart + f * self.frame_ns;
            cands.push(b + self.vrs as u64 * self.line_ns);
            cands.push(b + (self.vrs + self.vre_len) as u64 * self.line_ns);
            cands.push(b + self.vde as u64 * self.line_ns);
            cands.push(b + self.frame_ns);
        }
        if mask & 1 != 0 {
            let lstart = now - (now.saturating_sub(self.epoch) % self.frame_ns) % self.line_ns;
            cands.push(lstart + self.hde_ns);
            cands.push(lstart + self.line_ns);
        }
        cands.sort();
        for t in cands {
            if t > now && self.peek_status(t) & mask != cur {
                return t;
            }
        }
        now + self.line_ns
    }

    fn status(&mut self, now: u64) -> u8 {
        if self.timing_dirty {
            self.recompute_timing(now);
        }
        let pos = now.saturating_sub(self.epoch) % self.frame_ns;
        let line = (pos / self.line_ns) as u32;
        let inl = pos % self.line_ns;
        let vr = line >= self.vrs && line < self.vrs + self.vre_len;
        let blank = line >= self.vde || inl >= self.hde_ns;
        (if vr { 8 } else { 0 }) | (if blank { 1 } else { 0 })
    }

    /// True if `update(now)` would render a new frame.
    pub fn frame_due(&self, now: u64) -> bool {
        let rs = self.vrs as u64 * self.line_ns;
        now >= self.epoch + rs && (now - self.epoch - rs) / self.frame_ns + 1 != self.last_frame_no
    }

    /// Called by the scheduler; renders a frame at each vertical retrace start.
    pub fn update(&mut self, now: u64) {
        if self.timing_dirty {
            self.recompute_timing(now);
        }
        let rs = self.vrs as u64 * self.line_ns;
        if now < self.epoch + rs {
            return;
        }
        let fno = (now - self.epoch - rs) / self.frame_ns + 1;
        if fno != self.last_frame_no {
            self.last_frame_no = fno;
            self.render();
            self.frame_count += 1;
            self.frame_ready = true;
            if let Some(log) = self.frame_log.as_mut() {
                let f = &self.front;
                let mut h: u64 = 0xcbf29ce484222325;
                for &p in &f.pixels[..f.width * f.height] {
                    h = (h ^ p as u64).wrapping_mul(0x100000001b3);
                }
                for c in f.palette {
                    h = (h ^ c as u64).wrapping_mul(0x100000001b3);
                }
                log.push((self.frame_count, h));
            }
        }
    }

    // ---------------- rendering ----------------
    pub fn render(&mut self) {
        self.shown_start = self.crtc_start();
        let pal = self.palette_rgb();
        if !self.graphics() {
            self.render_text(pal);
            return;
        }
        let c = &self.crtc;
        let mode256 = self.attr[0x10] & 0x40 != 0;
        let hde = c[1] as usize + 1;
        let width = if mode256 { hde * 4 } else { hde * 8 };
        let maxscan = (c[9] & 0x1F) as u32 + 1;
        let dbl = if c[9] & 0x80 != 0 { 2 } else { 1 };
        let rep = maxscan * dbl;
        let height = (self.vde / rep).max(1) as usize;
        let start = ((c[0x0C] as u32) << 8 | c[0x0D] as u32) + ((c[8] as u32 >> 5) & 3);
        let dword = c[0x14] & 0x40 != 0;
        let byte_mode = c[0x17] & 0x40 != 0;
        let (step, amul) = if dword {
            (c[0x13] as u32 * 8, 4)
        } else if byte_mode {
            (c[0x13] as u32 * 2, 1)
        } else {
            (c[0x13] as u32 * 4, 2)
        };
        let ov = c[7] as u32;
        let lc = c[0x18] as u32 | ((ov >> 4) & 1) << 8 | ((c[9] as u32 >> 6) & 1) << 9;
        let pan_all = (self.attr[0x13] & 7) as u32;
        let pan_compat = self.attr[0x10] & 0x20 != 0;
        let f = &mut self.front;
        f.text_mode = false;
        f.width = width;
        f.height = height;
        f.pixels.resize(width * height, 0);
        f.palette = pal;
        let mut addr = start;
        let mut split = false;
        for y in 0..height {
            let raw = y as u32 * rep;
            if !split && lc < self.vde && raw >= lc {
                split = true;
                addr = 0;
                // line where split occurs within row granularity
            }
            let pan = if split && pan_compat { 0 } else { pan_all };
            let row = &mut f.pixels[y * width..(y + 1) * width];
            if mode256 {
                let px_shift = pan / 2;
                for x in 0..width {
                    let px = x as u32 + px_shift;
                    let o = (addr + (px >> 2) * amul) & 0xFFFF;
                    row[x] = self.planes[o as usize][(px & 3) as usize];
                }
            } else {
                // 16-color planar
                for x in 0..width {
                    let px = x as u32 + pan;
                    let o = ((addr + px / 8 * amul) & 0xFFFF) as usize;
                    let bit = 7 - (px & 7);
                    let mut ci = 0u8;
                    for p in 0..4 {
                        ci |= ((self.planes[o][p] >> bit) & 1) << p;
                    }
                    row[x] = self.attr[(ci & 15) as usize] & 0x3F;
                }
            }
            addr = addr.wrapping_add(step);
            let _ = maxscan;
        }
    }

    fn render_text(&mut self, pal: [u32; 256]) {
        let c = &self.crtc;
        let cols = c[1] as usize + 1;
        let ch_h = ((c[9] & 0x1F) as usize + 1).min(16);
        let rows = (self.vde as usize / ch_h).max(1).min(60);
        let dots = if self.seq[1] & 1 != 0 { 8 } else { 9 };
        let width = cols * dots;
        let height = rows * ch_h;
        let start = ((c[0x0C] as usize) << 8 | c[0x0D] as usize) * 2;
        let pitch = c[0x13] as usize * 4;
        let cursor = ((c[0x0E] as usize) << 8 | c[0x0F] as usize) * 2;
        let (cs, ce) = ((c[0x0A] & 0x1F) as usize, (c[0x0B] & 0x1F) as usize);
        let cursor_on = c[0x0A] & 0x20 == 0 && (self.frame_count / 8) % 2 == 0;
        let blink_attr = self.attr[0x10] & 0x08 != 0;
        let blink_phase = (self.frame_count / 16) % 2 == 1;
        let line9 = self.attr[0x10] & 0x04 != 0;
        let f = &mut self.front;
        f.text_mode = false;
        f.width = width;
        f.height = height;
        f.pixels.resize(width * height, 0);
        f.palette = pal;
        for r in 0..rows {
            for col in 0..cols {
                let a = (start + r * pitch + col * 2) & 0x7FFF;
                let ch = self.text[a] as usize;
                let at = self.text[(a + 1) & 0x7FFF];
                let mut fg = at & 0x0F;
                let bg = if blink_attr { (at >> 4) & 7 } else { at >> 4 };
                if blink_attr && at & 0x80 != 0 && blink_phase {
                    fg = bg;
                }
                let fgc = self.attr[fg as usize] & 0x3F;
                let bgc = self.attr[bg as usize] & 0x3F;
                let glyph = &self.font[ch];
                for y in 0..ch_h {
                    let mut bits = glyph[y] as u16;
                    if a == cursor && cursor_on && y >= cs && y <= ce {
                        bits = 0xFF;
                    }
                    let row = &mut f.pixels[(r * ch_h + y) * width + col * dots..];
                    for x in 0..8 {
                        row[x] = if bits & (0x80 >> x) != 0 { fgc } else { bgc };
                    }
                    if dots == 9 {
                        let ninth = line9 && (0xC0..=0xDF).contains(&ch) && bits & 1 != 0;
                        row[8] = if ninth { fgc } else { bgc };
                    }
                }
            }
        }
    }

    /// Where pixel (x, y) of the picture now shown lives in 256-colour
    /// modes (Mode X / chain-4), by the same addressing as `render`: the
    /// address and plane, or None (text / 16-colour modes, past the
    /// line-compare split, off the picture). For overlays drawn into the
    /// shown page.
    pub fn px_slot(&self, x: u32, y: u32) -> Option<(usize, usize)> {
        let c = &self.crtc;
        if !self.graphics() || self.attr[0x10] & 0x40 == 0 {
            return None;
        }
        let width = (c[1] as u32 + 1) * 4;
        let rep = ((c[9] & 0x1F) as u32 + 1) * if c[9] & 0x80 != 0 { 2 } else { 1 };
        let lc = c[0x18] as u32 | ((c[7] as u32 >> 4) & 1) << 8 | ((c[9] as u32 >> 6) & 1) << 9;
        if x >= width || (y * rep >= lc && lc < self.vde) || y * rep >= self.vde {
            return None;
        }
        let start = ((c[0x0C] as u32) << 8 | c[0x0D] as u32) + ((c[8] as u32 >> 5) & 3);
        let (step, amul) = if c[0x14] & 0x40 != 0 {
            (c[0x13] as u32 * 8, 4)
        } else if c[0x17] & 0x40 != 0 {
            (c[0x13] as u32 * 2, 1)
        } else {
            (c[0x13] as u32 * 4, 2)
        };
        let px = x + (self.attr[0x13] & 7) as u32 / 2;
        let o = (start + y * step + (px >> 2) * amul) & 0xFFFF;
        Some((o as usize, (px & 3) as usize))
    }

    /// The palette entry nearest an RGB colour (0..63 each)
    pub fn nearest(&self, r: i32, g: i32, b: i32) -> u8 {
        (0..256usize)
            .min_by_key(|&i| {
                let e = self.dac[(i as u8 & self.pel_mask) as usize];
                let d = |a: u8, t: i32| (a as i32 - t).pow(2);
                d(e[0], r) + d(e[1], g) + d(e[2], b)
            })
            .unwrap() as u8
    }

    fn palette_rgb(&self) -> [u32; 256] {
        let mut p = [0u32; 256];
        for i in 0..256 {
            let e = self.dac[(i as u8 & self.pel_mask) as usize];
            let c = |v: u8| ((v << 2) | (v >> 4)) as u32;
            p[i] = c(e[0]) << 16 | c(e[1]) << 8 | c(e[2]);
        }
        p
    }
}
