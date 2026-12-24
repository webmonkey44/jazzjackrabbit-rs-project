//! seg6 scroll drawers: when the camera moves by a 4-pixel column or a row,
//! ScrollCamera (seg5:60D9) calls one of four far routines through the
//! table at DS:E49Eh (left column, right column, top row, bottom row).
//! Level setup (seg5:6850) picks a set per level type. They are reached only
//! through that table, so the function analysis did not list them.
//!
//! Each drawer writes the new column or row of the level view into all
//! three video pages (A000:di, +3ABCh, +7578h), one VGA plane at a time
//! (map mask from the plane table at seg6:09B0h), from the tile map (far
//! DS:8DF0h, column-major, 80h bytes per map column, a word per cell: low
//! byte tile, bit 15 flag) and the tile images (far pointers DS:89E6h +
//! tile*4, 32x32 bytes). Tile byte FFh is transparent; 7Fh is the "sky"
//! colour, which depends on the set. The screen offset wraps from above
//! 4590h back by 3ABCh (the circular page). Work words (DS): 369Eh pixel
//! column in the tile, 36A0h map column, 36A2h byte offset of the row in
//! the tile, 36A4h map row * 2, 36A6h plane counter (4..1), 36A8h start
//! offset, 36AAh row index for the colour table 78E6h, 36B0h pixels left.

use super::{g16, g8, ret, s16, s8, Hook, Out, Ret};
use crate::cpu::Bus;
use crate::machine::Machine;

pub fn register(v: &mut Vec<Hook>) {
    let mut f = |seg: u8, off: u16, name: &'static str, r: Ret, out: Out, f: fn(&mut Machine) -> Result<(), String>| {
        v.push(Hook { seg, off, name, ret: r, out, f })
    };
    // (seg6 offset, name, drawer): left column, right column, top row,
    // bottom row per set
    let all: [(u16, &'static str, fn(&mut Machine) -> Result<(), String>); 16] = [
        (0x11B0, "plain_col_left", plain_col_left),
        (0x1168, "plain_col_right", plain_col_right),
        (0x135D, "plain_row_top", plain_row_top),
        (0x1395, "plain_row_bottom", plain_row_bottom),
        (0x0CA1, "flag_col_left", flag_col_left),
        (0x0C59, "flag_col_right", flag_col_right),
        (0x0F68, "flag_row_top", flag_row_top),
        (0x0FA0, "flag_row_bottom", flag_row_bottom),
        (0x1761, "sky_col_left", sky_col_left),
        (0x1719, "sky_col_right", sky_col_right),
        (0x1A51, "sky_row_top", sky_row_top),
        (0x1A91, "sky_row_bottom", sky_row_bottom),
        (0x1E82, "water_col_left", water_col_left),
        (0x1E30, "water_col_right", water_col_right),
        (0x2184, "water_row_top", water_row_top),
        (0x21C9, "water_row_bottom", water_row_bottom),
    ];
    for (off, name, d) in all {
        f(6, off, name, Ret::Far(0), Out::None, d);
    }
}

fn outb(m: &mut Machine, port: u16, v: u8) {
    let ic = m.cpu.icount;
    m.hw.port_out(port, v as u32, 8, ic);
}

/// the plane mask byte cs:[09AFh + k] of seg6
fn plane_mask(m: &mut Machine, k: u16) -> u8 {
    let b = m.hle.seg_bases[5];
    Bus::rd8(&mut m.hw, b + 0x09AF + k as u32)
}

struct View {
    /// linear base of the video selector (DS:164Ah)
    vram: u32,
    /// linear base of the map's selector and its offset (far DS:8DF0h)
    map: u32,
    map_off: u16,
}

impl View {
    fn new(m: &mut Machine) -> View {
        let vs = g16(m, 0x164A);
        let vram = m.hw.sel_base(vs);
        let (mo, ms) = (g16(m, 0x8DF0), g16(m, 0x8DF2));
        View { vram, map: m.hw.sel_base(ms), map_off: mo }
    }
    fn cell(&self, m: &mut Machine, si: u16) -> u16 {
        Bus::rd16(&mut m.hw, self.map + si as u32)
    }
    /// one pixel byte into the three pages, after the circular wrap
    fn put(&self, m: &mut Machine, di: &mut u16, v: u8) {
        Bus::wr8(&mut m.hw, self.vram + *di as u32, v);
        Bus::wr8(&mut m.hw, self.vram + di.wrapping_add(0x3ABC) as u32, v);
        Bus::wr8(&mut m.hw, self.vram + di.wrapping_add(0x7578) as u32, v);
    }
}

/// the tile image of a map cell: linear base and offset (DS:89E6h + t*4)
fn tile(m: &mut Machine, cell: u16) -> (u32, u16) {
    let p = 0x89E6u16.wrapping_add(((cell & 0xFF) as u16) << 2);
    let (o, s) = (g16(m, p), g16(m, p.wrapping_add(2)));
    (m.hw.sel_base(s), o)
}

fn wrap(di: &mut u16) {
    if *di > 0x4590 {
        *di = di.wrapping_sub(0x3ABC);
    }
}

/// which drawer set: what tile byte 7Fh and the flag bit mean
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// level types 0, 8, 9, 10: raw tile bytes (seg6:0FE9 / 11E8)
    Plain,
    /// type 1: 7Fh becomes 1Fh in a flagged cell (seg6:09B4 / 0CD9)
    Flag,
    /// type 2: unflagged 7Fh is the row colour (seg6:13DE / 1799)
    Sky,
    /// types 6, 11: like Flag, and pixels below the water line get +80h
    /// (seg6:1AE6 / 1EC4)
    Water,
}

/// a column (near helper seg6:09B4 / 0FE9 / 13DE / 1AE6): DI = start
/// offset. Per plane, 167 rows down from the camera row. In Sky mode tile
/// 7Fh is the row colour CH (from 78E6h, then advanced every second row by
/// the `rol ah / adc ch` pair, 0 -> 9Ch); in a flagged cell it is 1Fh, and
/// the colour is reloaded after it. In Water mode the word 36ACh (from
/// 36AEh = water line - camera row) counts down per row; once negative the
/// pixel gets +80h (the water palette half).
fn column(m: &mut Machine, di0: u16, mode: Mode) {
    let v = View::new(m);
    let sky = mode == Mode::Sky;
    s16(m, 0x36A8, di0);
    s16(m, 0x36A6, 4);
    // one tile section of `cl` rows; returns the updated (ch, ah)
    let section = |m: &mut Machine, di: &mut u16, tb: u32, bx: &mut u16, cl: u8, flag: bool, mut ch: u8, mut ah: u8| -> (u8, u8) {
        for _ in 0..cl {
            wrap(di);
            let mut px = Bus::rd8(&mut m.hw, tb + *bx as u32);
            let under = if mode == Mode::Water {
                let w = g16(m, 0x36AC).wrapping_sub(1);
                s16(m, 0x36AC, w);
                (w as i16) < 0
            } else {
                false
            };
            if px != 0xFF {
                if px == 0x7F && mode != Mode::Plain {
                    if flag {
                        px = 0x1F;
                    } else if sky {
                        px = ch;
                    }
                }
                if under {
                    px = px.wrapping_add(0x80);
                }
                v.put(m, di, px);
            }
            *bx = bx.wrapping_add(0x20);
            *di = di.wrapping_add(0x54);
            if sky && !flag {
                let carry = ah >> 7;
                ah = ah.rotate_left(1);
                ch = ch.wrapping_add(carry);
                if ch == 0 {
                    ch = 0x9C;
                }
            }
        }
        (ch, ah)
    };
    loop {
        let mut ch = 0;
        if sky {
            let y = g16(m, 0xC548);
            s16(m, 0x36AA, y);
            ch = g8(m, 0x78E6u16.wrapping_add(y));
        }
        if mode == Mode::Water {
            let w = g16(m, 0x36AE);
            s16(m, 0x36AC, w);
        }
        let mut di = g16(m, 0x36A8);
        let k = g16(m, 0x36A6);
        let mask = plane_mask(m, k);
        outb(m, 0x3C5, mask);
        let mut si = v.map_off.wrapping_add(g16(m, 0x36A0) << 7).wrapping_add(g16(m, 0x36A4));
        s8(m, 0x36B0, 0xA7);
        // the first tile: from the camera row's offset in it
        let cell = v.cell(m, si);
        si = si.wrapping_add(2);
        let (tb, to) = tile(m, cell);
        let mut bx = to.wrapping_add(g16(m, 0x369E)).wrapping_add(g16(m, 0x36A2));
        let cx = 0x400u16.wrapping_sub(g16(m, 0x36A2)) >> 5;
        if sky {
            let a = g16(m, 0x36AA).wrapping_add(cx);
            s16(m, 0x36AA, a);
        }
        let r = g8(m, 0x36B0).wrapping_sub(cx as u8);
        s8(m, 0x36B0, r);
        let flag = cell & 0x8000 != 0 && mode != Mode::Plain;
        if !flag {
            let ah = if g16(m, 0xC548) & 1 != 0 { 0xAA } else { 0x55 };
            ch = section(m, &mut di, tb, &mut bx, cx as u8, false, ch, ah).0;
        } else {
            section(m, &mut di, tb, &mut bx, cx as u8, true, ch, 0);
            if sky {
                let a = g16(m, 0x36AA);
                ch = g8(m, 0x78E6u16.wrapping_add(a));
            }
        }
        // whole tiles, then the rest
        loop {
            let cell = v.cell(m, si);
            si = si.wrapping_add(2);
            let (tb, to) = tile(m, cell);
            let mut bx = to.wrapping_add(g16(m, 0x369E));
            let flag = cell & 0x8000 != 0 && mode != Mode::Plain;
            let cl = g8(m, 0x36B0);
            if cl <= 0x20 {
                section(m, &mut di, tb, &mut bx, cl, flag, ch, 0x55);
                break;
            }
            if sky {
                let a = g16(m, 0x36AA).wrapping_add(0x20);
                s16(m, 0x36AA, a);
            }
            s8(m, 0x36B0, cl - 0x20);
            if !flag {
                ch = section(m, &mut di, tb, &mut bx, 0x20, false, ch, 0x55).0;
            } else {
                section(m, &mut di, tb, &mut bx, 0x20, true, ch, 0);
                if sky {
                    let a = g16(m, 0x36AA);
                    ch = g8(m, 0x78E6u16.wrapping_add(a));
                }
            }
        }
        let c = g16(m, 0x369E).wrapping_add(1);
        s16(m, 0x369E, c);
        let n = g16(m, 0x36A6).wrapping_sub(1);
        s16(m, 0x36A6, n);
        if n == 0 {
            break;
        }
    }
}

/// a row (near helper seg6:0CD9 / 11E8 / 1799 / 1EC4): DI = start offset,
/// CH = the row's colour (Sky). Per plane, 81 four-pixel columns from the
/// camera column; tile 7Fh is CH (1Fh in a flagged cell). In Water mode
/// every pixel is ORed with the byte 36ADh (80h below the water line).
fn row(m: &mut Machine, di0: u16, ch: u8, mode: Mode) {
    let v = View::new(m);
    s16(m, 0x36A8, di0);
    s16(m, 0x36A6, 4);
    let section = |m: &mut Machine, di: &mut u16, tb: u32, bx: &mut u16, cl: u8, flag: bool| {
        for _ in 0..cl {
            wrap(di);
            let mut px = Bus::rd8(&mut m.hw, tb + *bx as u32);
            if px != 0xFF {
                if px == 0x7F && mode != Mode::Plain {
                    if flag {
                        px = 0x1F;
                    } else if mode == Mode::Sky {
                        px = ch;
                    }
                }
                if mode == Mode::Water {
                    px |= g8(m, 0x36AD);
                }
                v.put(m, di, px);
            }
            *bx = bx.wrapping_add(4);
            *di = di.wrapping_add(1);
        }
    };
    loop {
        let mut di = g16(m, 0x36A8);
        let k = g16(m, 0x36A6);
        let mask = plane_mask(m, k);
        outb(m, 0x3C5, mask);
        let mut si = v.map_off.wrapping_add(g16(m, 0x36A0) << 7).wrapping_add(g16(m, 0x36A4));
        s8(m, 0x36B0, 0x51);
        let cell = v.cell(m, si);
        si = si.wrapping_add(0x80);
        let (tb, to) = tile(m, cell);
        let mut bx = to.wrapping_add(g16(m, 0x369E)).wrapping_add(g16(m, 0x36A2));
        let cl = (0x20u16.wrapping_sub(g16(m, 0x369E)) >> 2) as u8;
        let r = g8(m, 0x36B0).wrapping_sub(cl);
        s8(m, 0x36B0, r);
        section(m, &mut di, tb, &mut bx, cl, cell & 0x8000 != 0);
        loop {
            let cell = v.cell(m, si);
            si = si.wrapping_add(0x80);
            let (tb, to) = tile(m, cell);
            let mut bx = to.wrapping_add(g16(m, 0x36A2));
            let cl = g8(m, 0x36B0);
            if (cl as i8) <= 8 {
                section(m, &mut di, tb, &mut bx, cl, cell & 0x8000 != 0);
                break;
            }
            s8(m, 0x36B0, cl - 8);
            section(m, &mut di, tb, &mut bx, 8, cell & 0x8000 != 0);
        }
        let c = g16(m, 0x36A2).wrapping_add(1);
        s16(m, 0x36A2, c);
        let n = g16(m, 0x36A6).wrapping_sub(1);
        s16(m, 0x36A6, n);
        if n == 0 {
            break;
        }
    }
}

/// the wrappers' common set-up: map column/pixel from camera column `col`,
/// map row and tile row offset from row `row`
fn setup(m: &mut Machine, col: u16, row: u16) {
    s16(m, 0x369E, (col & 7) << 2);
    s16(m, 0x36A0, col >> 3);
    s16(m, 0x36A4, (row >> 5) << 1);
    s16(m, 0x36A2, (row & 0x1F) << 5);
}

fn screen(m: &mut Machine, add: u16) -> u16 {
    let mut di = g16(m, 0x8E50).wrapping_add(add);
    if add != 0 && di > 0x4590 {
        di = di.wrapping_sub(0x3ABC);
    }
    di
}

fn col_left(m: &mut Machine, mode: Mode) -> Result<(), String> {
    let (c, r) = (g16(m, 0xC546), g16(m, 0xC548));
    setup(m, c, r);
    if mode == Mode::Water {
        let w = g16(m, 0xE180).wrapping_sub(r);
        s16(m, 0x36AE, w);
    }
    let di = screen(m, 0);
    column(m, di, mode);
    ret(m, Ret::Far(0))
}

fn col_right(m: &mut Machine, mode: Mode) -> Result<(), String> {
    let (c, r) = (g16(m, 0xC546).wrapping_add(0x51), g16(m, 0xC548));
    setup(m, c, r);
    if mode == Mode::Water {
        let w = g16(m, 0xE180).wrapping_sub(r);
        s16(m, 0x36AE, w);
    }
    let di = screen(m, 0x50);
    column(m, di, mode);
    ret(m, Ret::Far(0))
}

/// the top row is the camera row; the bottom row is camera row + A6h,
/// drawn at screen offset 3678h (166 lines down)
fn row_at(m: &mut Machine, add: u16, di_add: u16, mode: Mode) -> Result<(), String> {
    let (c, r) = (g16(m, 0xC546), g16(m, 0xC548).wrapping_add(add));
    setup(m, c, r);
    let ch = if mode == Mode::Sky { g8(m, 0x78E6u16.wrapping_add(r)) } else { 0 };
    if mode == Mode::Water {
        let w = g16(m, 0xE180).wrapping_sub(r) & 0x80FF;
        s16(m, 0x36AC, w);
    }
    let di = screen(m, di_add);
    row(m, di, ch, mode);
    ret(m, Ret::Far(0))
}

macro_rules! drawers {
    ($($name:ident = $mode:ident $kind:ident $($a:expr),*;)*) => {
        $(fn $name(m: &mut Machine) -> Result<(), String> { drawers!(@ m $mode $kind $($a),*) })*
    };
    (@ $m:ident $mode:ident left) => { col_left($m, Mode::$mode) };
    (@ $m:ident $mode:ident right) => { col_right($m, Mode::$mode) };
    (@ $m:ident $mode:ident top) => { row_at($m, 0, 0, Mode::$mode) };
    (@ $m:ident $mode:ident bottom) => { row_at($m, 0xA6, 0x3678, Mode::$mode) };
}

drawers! {
    plain_col_left = Plain left; plain_col_right = Plain right;
    plain_row_top = Plain top; plain_row_bottom = Plain bottom;
    flag_col_left = Flag left; flag_col_right = Flag right;
    flag_row_top = Flag top; flag_row_bottom = Flag bottom;
    sky_col_left = Sky left; sky_col_right = Sky right;
    sky_row_top = Sky top; sky_row_bottom = Sky bottom;
    water_col_left = Water left; water_col_right = Water right;
    water_row_top = Water top; water_row_bottom = Water bottom;
}
