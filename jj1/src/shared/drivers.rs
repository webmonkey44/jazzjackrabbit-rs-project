//! The sound driver images the Rust game loads in place of the MASI
//! drivers (MDRV*.MUS). All driver code is Rust (src/final/port: masi,
//! sbinit, mlpr, gusdrv, spkdrv); an image only has to look like a
//! driver to the game and give the Rust routines their data:
//! - the PMOD16 header: name, the two far entries (+28h dispatch, +2Ch the
//!   line processor's entry), the card set-up offset (+30h), two words the
//!   init copies (+34h, +38h), the image size (+18h); for the line
//!   processor also its voice and channel areas (+50h, +54h, +58h);
//! - the card set-up (port, IRQ, DMA, rate) as SETUP.EXE leaves it;
//! - the function tables (offsets of the Rust routines, same layout as
//!   the original drivers, which the hooks are placed at);
//! - constant tables: tracker periods, finetunes, effect argument sizes,
//!   DMA ports, GF1 latch codes, volume curves, tempo timer values;
//! - variables with an initial value other than zero.
//! Everything else is zero. Routines that are a lone `ret` get C3h (the
//! dispatch calls them through the table).

/// The four drivers by file name.
pub const MLPR: &str = "MDRV000D.MUS";
pub const SPEAKER: &str = "MDRV002D.MUS";
pub const GUS: &str = "MDRV003D.MUS";
pub const SB: &str = "MDRV004D.MUS";

/// The card driver file a setup card choice loads.
pub fn card_file(card: &str) -> &'static str {
    match card {
        "none" | "speaker" => SPEAKER,
        "gus" => GUS,
        _ => SB,
    }
}

fn put(d: &mut [u8], o: usize, b: &[u8]) {
    d[o..o + b.len()].copy_from_slice(b);
}
fn put16(d: &mut [u8], o: usize, v: u16) {
    put(d, o, &v.to_le_bytes());
}
fn put32(d: &mut [u8], o: usize, v: u32) {
    put(d, o, &v.to_le_bytes());
}
fn table(d: &mut [u8], o: usize, w: &[u16]) {
    for (k, &v) in w.iter().enumerate() {
        put16(d, o + 2 * k, v);
    }
}

/// PMOD16 header. `ver` = bytes 14h..17h (driver type and version).
fn header(d: &mut [u8], name: &[u8; 12], ver: [u8; 4], entry: u16, entry2: u16, setup: u16, w38: u32) {
    put(d, 0, b"\xfePMOD16\xfe");
    put(d, 8, name);
    put(d, 0x14, &ver);
    let n = d.len() as u32;
    put32(d, 0x18, n);
    put32(d, 0x28, entry as u32);
    put32(d, 0x2C, entry2 as u32);
    put32(d, 0x30, setup as u32);
    put32(d, 0x34, 0x114A);
    put32(d, 0x38, w38);
}

/// The image of driver `file` for the card setup `card` (none, speaker,
/// sb, sbclone, sbpro, sb16, gus), or None for an unknown file.
pub fn image(file: &str, card: &str) -> Option<Vec<u8>> {
    match file.to_ascii_uppercase().as_str() {
        MLPR => Some(mlpr()),
        SPEAKER => Some(speaker()),
        GUS => Some(gus()),
        SB => Some(sb(card)),
        _ => None,
    }
}

/// SOUNDCRD.INF for a card: the driver's first 18h bytes, the file name
/// (length byte first) and a NUL, as SETUP.EXE writes it
pub fn soundcrd_inf(card: &str) -> Vec<u8> {
    let f = card_file(card);
    let d = image(f, card).unwrap();
    let mut v = d[..0x18].to_vec();
    v.push(f.len() as u8);
    v.extend_from_slice(f.as_bytes());
    v.push(0);
    v
}

// ---------------------------------------------------------------- MLPR

/// Amiga periods of octave 0, C..B (the tracker's note table)
const PERIODS: [u16; 12] = [1712, 1616, 1524, 1440, 1356, 1280, 1208, 1140, 1076, 1016, 960, 906];
/// effects (row command byte) that take a parameter byte: 29h (sample
/// offset) takes 3
const EFFECT_ARGS: [u8; 30] = [1, 2, 3, 4, 11, 12, 13, 14, 15, 16, 17, 21, 22, 23, 24, 31, 32, 41, 42, 43, 44, 51, 52, 53, 54, 61, 62, 71, 72, 73];
/// instrument record sizes by type byte (FFh: none of that type)
const INSTRUMENT_SIZES: [u8; 15] = [1, 5, 7, 4, 3, 3, 2, 2, 2, 2, 255, 4, 7, 4, 3];

/// The line processor ("MLPR", v1.00): the module sequencer.
fn mlpr() -> Vec<u8> {
    let mut d = vec![0u8; 0x1256];
    header(&mut d, b"MLPR        ", [0x1A, 1, 0, 0x20], 0x075E, 0x07DA, 0, 0x350A);
    put32(&mut d, 0x1C, 0x5C);
    put32(&mut d, 0x50, 0x160); // the voice record area
    put32(&mut d, 0x54, 0x24); // channel record size
    put32(&mut d, 0x58, 0x1C0); // the channel records
    // vibrato / tremolo sine: 255 * sin(i * pi / 32), rounded down
    for i in 0..32 {
        d[0x640 + i] = (255.0 * (std::f64::consts::PI * i as f64 / 32.0).sin()) as u8;
    }
    table(&mut d, 0x660, &PERIODS);
    // C4 speed by finetune (0..7, then -8..-1): 8448 * 2^(f / 96)
    for k in 0..16 {
        let f = if k < 8 { k } else { k - 16 } as f64;
        put16(&mut d, 0x678 + 2 * k as usize, (8448.0 * (f / 96.0).exp2()).round() as u16);
    }
    d[0x700] = 0xFF; // the last row's volume: none
    for &e in &EFFECT_ARGS {
        d[0x703 + e as usize] = 1;
    }
    d[0x703 + 41] = 3;
    table(&mut d, 0x754, &[0x0774, 0x07F8, 0x09AC, 0x09E9, 0x07AE]);
    put(&mut d, 0x7E9, &INSTRUMENT_SIZES);
    d
}

// ---------------------------------------------------------------- SB

/// The SB series driver ("MASISBSERIES" v2.90). `card`: sb / sbclone ->
/// type 40h (SB, SB 2.0), else 42h (SB Pro, SB16); port 220h, IRQ 5,
/// DMA 1, mixing at 20100 Hz.
fn sb(card: &str) -> Vec<u8> {
    let mut d = vec![0u8; 0x26F1];
    header(&mut d, b"MASISBSERIES", [0x1A, 1, 0, 0x20], 0x02CB, 0x02E4, 0x0237, 0x290A);
    put32(&mut d, 0x1C, 0x50);
    put32(&mut d, 0x20, 4);
    put32(&mut d, 0x24, 0xDB);
    put32(&mut d, 0x3C, 0xBC);
    // card set-up
    d[0x237] = 1;
    d[0x248] = if matches!(card, "sb" | "sbclone") { 0x40 } else { 0x42 };
    put32(&mut d, 0x250, 0x220); // port
    put32(&mut d, 0x254, 5); // IRQ
    put32(&mut d, 0x260, 1);
    put32(&mut d, 0x264, 1); // DMA channel
    put32(&mut d, 0x268, 20100); // mixing rate
    put32(&mut d, 0x274, 0x7000);
    // functions 00h..1Dh (15h..19h: no-op)
    table(
        &mut d,
        0x27E,
        &[
            0x0335, 0x03F4, 0x2506, 0x250C, 0x0C7C, 0x0476, 0x058A, 0x0413, 0x042B, 0x043B, 0x044D, 0x094A, 0x0ADB, 0x0A9D, 0x096F,
            0x0AED, 0x0B06, 0x0B17, 0x0B23, 0x0BA1, 0x0BAF, 0x02F3, 0x02F3, 0x02F3, 0x02F3, 0x02F3, 0x0BF6, 0x0C17, 0x045E, 0x0B58,
        ],
    );
    d[0x02F3] = 0xC3;
    d[0x2667] = 0xC3;
    // SB16 DSP play command by sample size: 8-bit, 16-bit (auto-init, FIFO)
    put(&mut d, 0x25C0, &[0xC6, 0xB6]);
    // buffer offsets: the sums at 5000h, the clip table at 4000h
    put16(&mut d, 0x48E, 0x5000);
    put16(&mut d, 0x490, 0x4000);
    d[0x49D] = 0x90;
    // per voice: volume and class volume full
    d[0x8E8..0x908].fill(0xFF);
    d[0x928..0x948].fill(0xFF);
    // the 16-bit converter's unrolled loop entries (12 bytes a step): only
    // their high byte is visible (AH after a conversion)
    for k in 0..32usize {
        put16(&mut d, 0xDE4 + 2 * k, if k == 0 { 0x0E24 } else { 0x0E24 + (32 - k as u16) * 12 });
    }
    // DMA channels 0..7: page, address, count register ports; mask,
    // mode, clear-flip-flop ports and the rest of the controller (11
    // bytes each; 16-bit channels on the second controller)
    let dma: [[u8; 3]; 8] = [[0, 1, 0x87], [2, 3, 0x83], [4, 5, 0x81], [6, 7, 0x82], [0, 0, 0], [0xC4, 0xC6, 0x8B], [0xC8, 0xCA, 0x89], [0xCC, 0xCE, 0x8A]];
    for (ch, p) in dma.iter().enumerate() {
        if ch == 4 {
            continue;
        }
        let o = 0x2111 + 11 * ch;
        put(&mut d, o, p);
        let rest: [u8; 8] = if ch < 4 { [8, 9, 10, 11, 12, 13, 14, 15] } else { [0xD0, 0xD2, 0xD4, 0xD6, 0xD8, 0xDA, 0xDC, 0xDE] };
        put(&mut d, o + 3, &rest);
    }
    // mixer by output mode (SB, SB Pro, SB16, -): mono 0D5Ch, stereo
    // 0FB0h; converter 0DB3h; channel bits mono / stereo
    table(&mut d, 0x22C9, &[0x0D5C; 4]);
    table(&mut d, 0x22D1, &[0x0D5C, 0x0FB0, 0x0FB0, 0x0FB0]);
    table(&mut d, 0x22D9, &[0x0DB3; 4]);
    put(&mut d, 0x22E1, &[1, 1, 1, 2, 1, 2, 2, 4]);
    d
}

// ---------------------------------------------------------------- GUS

/// timer 2 value (320 us units, counting up to 256) for tempo 20h..FFh
const GUS_TEMPO: [u8; 224] = [
    16, 20, 33, 33, 39, 48, 51, 61, 61, 66, 73, 75, 83, 83, 87, 92, 94, 100, 100, 103, 108, 109, 114, 114, 117, 121, 122, 126, 126, 128, 131, 132,
    136, 136, 138, 141, 142, 145, 145, 146, 149, 149, 152, 152, 154, 156, 156, 159, 159, 160, 162, 162, 165, 165, 166, 167, 168, 170, 170, 171,
    172, 172, 174, 174, 175, 176, 177, 178, 178, 179, 180, 181, 182, 182, 183, 184, 184, 185, 185, 186, 187, 187, 189, 189, 189, 190, 190, 191,
    191, 192, 193, 193, 194, 194, 194, 195, 195, 196, 196, 197, 198, 198, 199, 199, 199, 200, 200, 201, 201, 201, 202, 202, 203, 203, 203, 204,
    204, 204, 204, 205, 205, 205, 206, 206, 206, 207, 207, 208, 208, 208, 208, 209, 209, 209, 209, 210, 210, 211, 211, 211, 211, 211, 212, 212,
    212, 212, 213, 213, 213, 213, 214, 214, 214, 214, 214, 215, 215, 215, 215, 216, 216, 216, 216, 216, 217, 217, 217, 217, 217, 218, 218, 218,
    218, 218, 219, 219, 219, 219, 219, 219, 220, 220, 220, 220, 220, 221, 221, 221, 221, 221, 221, 221, 222, 222, 222, 222, 222, 223, 223, 223,
    223, 223, 223, 223, 223, 224, 224, 224, 224, 224, 224, 224, 225, 225, 225, 225, 225, 225, 225, 225, 226, 226, 226, 226,
];

/// GF1 log volume (4-bit exponent, 8-bit mantissa, << 4) of linear level
/// i / 64: amplitude 1024 i + 128; 0 and 64 are the end points
fn gus_volume(i: u32) -> u16 {
    match i {
        0 => 0x0400,
        64 => 0xFFF0,
        _ => {
            let a = 1024 * i + 128;
            let e = 31 - a.leading_zeros();
            let m = ((a - (1 << e)) << 8) >> e;
            (e << 12 | m << 4) as u16
        }
    }
}

/// The Gravis Ultrasound driver ("MASIULTRASND" v2.70): base 240h, GF1
/// IRQ 11, MIDI IRQ 7, DMA 1 (ULTRASND=240,1,1,11,7).
fn gus() -> Vec<u8> {
    let mut d = vec![0u8; 0x128B];
    header(&mut d, b"MASIULTRASND", [0x1A, 1, 1, 0x20], 0x01CF, 0x01E8, 0x013D, 0x270A);
    put32(&mut d, 0x1C, 0x50);
    put32(&mut d, 0x20, 1);
    put32(&mut d, 0x24, 0xD3);
    put32(&mut d, 0x3C, 0xB4);
    // card set-up
    d[0x13D] = 1;
    d[0x14E] = 2;
    put32(&mut d, 0x156, 0x240); // base port
    put32(&mut d, 0x15A, 11); // GF1 IRQ
    put32(&mut d, 0x15E, 7); // MIDI IRQ
    put32(&mut d, 0x166, 1); // play DMA
    put32(&mut d, 0x16A, 1); // record DMA
    table(
        &mut d,
        0x182,
        &[
            0x0239, 0x02F8, 0x03BD, 0x03C6, 0x03CF, 0x0384, 0x08E6, 0x0317, 0x032F, 0x0344, 0x0356, 0x04F0, 0x068F, 0x0528, 0x0567,
            0x06A3, 0x06D0, 0x071E, 0x074A, 0x07C9, 0x07E1, 0x0FBD, 0x1059, 0x10A6, 0x112B, 0x1082, 0x08F4, 0x091C, 0x0367, 0x07A8,
        ],
    );
    d[0x01F7] = 0xC3;
    d[0x03CF] = 0xC3; // fn 04 (the poll): the card mixes by itself
    d[0x3D0..0x3F0].fill(0xFF); // voices idle for good
    put(&mut d, 0x806, &GUS_TEMPO);
    // GF1 latch codes by IRQ (0..15) and DMA channel (0..7)
    put(&mut d, 0xA83, &[0, 0, 1, 3, 0, 2, 0, 4, 0, 0, 0, 5, 6, 0, 0, 7]);
    put(&mut d, 0xA93, &[0, 1, 0, 2, 0, 3, 4, 5]);
    for i in 0..65 {
        put16(&mut d, 0xE5E + 2 * i as usize, gus_volume(i));
    }
    // output rate by active voices 14..32
    for n in 14..=32u32 {
        put16(&mut d, 0xF48 + 2 * (n - 14) as usize, (617_400 / n) as u16);
    }
    put32(&mut d, 0xFB5, 0x20); // DRAM free list start
    d
}

// ---------------------------------------------------------------- speaker

/// The "PC speaker" stub ("MASIPCSPEAKR" v1.01).
fn speaker() -> Vec<u8> {
    let mut d = vec![0u8; 0x1FD];
    header(&mut d, b"MASIPCSPEAKR", [0x1A, 1, 0xFF, 0], 0x01D5, 0x01EE, 0x00F7, 0x101A);
    put32(&mut d, 0x1C, 0x50);
    put32(&mut d, 0x20, 1);
    put32(&mut d, 0x24, 0xC3);
    put32(&mut d, 0x3C, 0xA4);
    d[0xF7] = 1;
    put32(&mut d, 0x108, 0xFFFF_FFFF);
    let mut t = [0x01C2u16; 30];
    t[0] = 0x0178;
    table(&mut d, 0x13C, &t);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    /// compare with the original files where present (not shipped):
    /// JAZZ_DRIVER_DIR=jazz/GOG cargo test -p shared drivers
    #[test]
    fn same_bytes_where_used() {
        if let Ok(out) = std::env::var("JAZZ_DRIVER_DUMP") {
            for f in [MLPR, SPEAKER, GUS, SB] {
                std::fs::write(std::path::Path::new(&out).join(f), image(f, "sb16").unwrap()).unwrap();
            }
        }
        let Ok(dir) = std::env::var("JAZZ_DRIVER_DIR") else { return };
        let mut bad = Vec::new();
        // the card set-up is what SETUP.EXE wrote, not compared
        for (f, setup) in [(MLPR, 0..0), (SPEAKER, 0xF7..0x13C), (GUS, 0x13D..0x182), (SB, 0x237..0x27E)] {
            let Ok(o) = std::fs::read(std::path::Path::new(&dir).join(f)) else { continue };
            let n = image(f, "sb16").unwrap();
            assert_eq!(o.len(), n.len(), "{f} size");
            let diff: Vec<usize> = (0..o.len()).filter(|&k| n[k] != 0 && n[k] != o[k] && !setup.contains(&k)).collect();
            if !diff.is_empty() {
                bad.push(format!("{f}: differs at {:x?}", &diff[..diff.len().min(16)]));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("; "));
    }
}
