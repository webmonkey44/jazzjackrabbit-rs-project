//! `SpritePalette` (Compatibility/JJ2Anims.Palettes.h): the colours of 8-bit sprite pixels, as RGBA bytes
//! packed little-endian (`r | g << 8 | b << 16 | a << 24`). Generated from the C++ header.

pub const SPRITE_PALETTE: [u32; 256] = [
    0x00000000, 0xff010000, 0xff000100, 0xff000001, 0xff010100, 0xff010001, 0xff000101, 0xff010101,
    0xff020000, 0xff020100, 0xffc343ff, 0xffbcb0ae, 0xffe0ed3f, 0xffda99a0, 0xff322624, 0xfffeffff,
    0xff00ffc7, 0xff00df93, 0xff00bf6b, 0xff00a347, 0xff00832b, 0xff006713, 0xff003707, 0xff000c00,
    0xff0000ff, 0xff0000e3, 0xff0000c7, 0xff0000ab, 0xff00008f, 0xff000073, 0xff00003f, 0xff00000c,
    0xffffe3bb, 0xffffc77b, 0xffffab3b, 0xffff8b00, 0xffcb6b00, 0xff974f00, 0xff4f2f00, 0xff0b0700,
    0xff00ffff, 0xff00c7ff, 0xff0093ff, 0xff005fff, 0xff0037cb, 0xff001b9b, 0xff000753, 0xff00000b,
    0xffb78bfb, 0xff975bf7, 0xff7b2bf3, 0xff6300ef, 0xff4b00bf, 0xff370093, 0xff230063, 0xff130037,
    0xffb5b038, 0xffc9db4e, 0xfff5c6ca, 0xff00c3db, 0xff0093bb, 0xff006b9b, 0xff003753, 0xff00070b,
    0xffd3f3ff, 0xffafcfdb, 0xff93afbb, 0xff738b9b, 0xff576b77, 0xff3f4b57, 0xff1f232f, 0xff07070b,
    0xffffe7d3, 0xffdbc3ab, 0xffbb9f8b, 0xff9b7f6b, 0xff775f4b, 0xff573f33, 0xff2f1f1b, 0xff0b0707,
    0xffa3ff00, 0xff7fe300, 0xff5fc707, 0xff43ab07, 0xff2f8f0b, 0xff1f770b, 0xff073f00, 0xff000b00,
    0xffff63db, 0xffff2fcf, 0xffff00c7, 0xffcf009f, 0xff9f0077, 0xff6f0053, 0xff3f002f, 0xff0f000b,
    0xff8f00cf, 0xff8300bf, 0xff7b00af, 0xff6f07a3, 0xff670793, 0xff5b0787, 0xff530777, 0xff470767,
    0xff3f075b, 0xff37074f, 0xff330043, 0xff2b0037, 0xff23002b, 0xff1b001f, 0xff0f0013, 0xff070007,
    0xffff3bd3, 0xffef2bb7, 0xffdf1f9f, 0xffcf1787, 0xffbf0b6f, 0xffaf075b, 0xff9f0047, 0xff8f0037,
    0xff7f0027, 0xff6f001f, 0xff5f0013, 0xff4f000b, 0xff3f0007, 0xff2f0000, 0xff1f0000, 0xff0f0000,
    0xfff7ff00, 0xffdfe700, 0xffcbcf00, 0xffb3b700, 0xff9b9f00, 0xff838700, 0xff6f6f00, 0xff636300,
    0xff575700, 0xff4f4f00, 0xff434300, 0xff383700, 0xff2f2f00, 0xff232300, 0xff171700, 0xff0f0f00,
    0xffc71b77, 0xffbb1767, 0xffaf1357, 0xffa70f47, 0xff9b0f3b, 0xff930b2f, 0xff870b23, 0xff7b071b,
    0xff73070f, 0xff670707, 0xff5f0000, 0xff530700, 0xff470700, 0xff3f0b00, 0xff330b00, 0xff2b0c00,
    0xffaf8b00, 0xffa38300, 0xff977f00, 0xff8f7700, 0xff836f00, 0xff776700, 0xff6f5f00, 0xff635700,
    0xff574f00, 0xff4f4700, 0xff433f00, 0xff373700, 0xffb7b75f, 0xffd6838d, 0xff1cb1cf, 0xffb3a841,
    0xfffb476b, 0xfff34363, 0xffef435f, 0xffe73f5b, 0xffe33b53, 0xffdb374f, 0xffd33747, 0xffcf3343,
    0xffc7333f, 0xffc32f3b, 0xffbb2b37, 0xffb72b33, 0xffaf272b, 0xffab272b, 0xffa32327, 0xff9f2323,
    0xff971f1f, 0xff931f1f, 0xff8b1f1b, 0xff871f1b, 0xff7f1f17, 0xff7b1f17, 0xff6f1f13, 0xff671b0f,
    0xff5b170b, 0xff4f1307, 0xff471307, 0xff3f0f00, 0xff370b00, 0xff2b0b00, 0xff230700, 0xff1b0700,
    0xffdce278, 0xffc1cd52, 0xff706462, 0xffe8fb3c, 0xffa9bb60, 0xffffffbf, 0xffffffd1, 0xff989840,
    0xffffffcb, 0xffda9379, 0xff219ed1, 0xffab6a71, 0xffa69a98, 0xffc59073, 0xffffffd6, 0xff0bbeb6,
    0xfffcd3c5, 0xff97921a, 0xffffffcf, 0xff76474b, 0xfffa7d9e, 0xffbe9b7b, 0xffd6d67e, 0xffd3c7c5,
    0xffb9a821, 0xff9e4b55, 0xff788a2f, 0xffa2ae65, 0xffa45d43, 0xffbcc91b, 0xffe0817c, 0xffa33856,
    0xff90851e, 0xfffcc1b6, 0xffbdc359, 0xffffffad, 0xff8d6456, 0xff1974de, 0xff010200, 0xff020200,
    0xff020001, 0xff010002, 0xff020002, 0xff000201, 0xff000102, 0xff000202, 0xff020101, 0xfffffffe,
];

/// `ContentResolver::RecreateGemPalettes()`: `base` (256 colours) followed by the four gem gradients (red, green,
/// blue, purple; 128 entries each, from 4 stops of the base palette stretched 32 times), which the sprites with a
/// `PaletteOffset` index (`palette[offset + index]`)
pub fn with_gem_palettes(base: &[u32]) -> Vec<u32> {
    const EXPANSION: i32 = 32;
    const STOPS: [usize; 20] = [55, 52, 48, 15, 15, 87, 84, 80, 15, 15, 39, 36, 32, 15, 15, 95, 92, 88, 15, 15];
    let mut out: Vec<u32> = base.iter().copied().take(256).collect();
    out.resize(256, 0);
    let mut src = 0;
    for _ in 0..4 {
        for _ in 0..4 {
            let from = out[STOPS[src]];
            src += 1;
            let to = out[STOPS[src]];
            let mut r = (from & 0xff) as i32 * 8;
            let dr = (to & 0xff) as i32 * 8 - r;
            let mut g = ((from >> 8) & 0xff) as i32 * 8;
            let dg = ((to >> 8) & 0xff) as i32 * 8 - g;
            let mut b = ((from >> 16) & 0xff) as i32 * 8;
            let db = ((to >> 16) & 0xff) as i32 * 8 - b;
            let a = from & 0xff00_0000;
            r *= EXPANSION;
            g *= EXPANSION;
            b *= EXPANSION;
            for _ in 0..EXPANSION {
                out.push(
                    ((r / (8 * EXPANSION)) as u32 & 0xff)
                        | (((g / (8 * EXPANSION)) as u32 & 0xff) << 8)
                        | (((b / (8 * EXPANSION)) as u32 & 0xff) << 16)
                        | a,
                );
                r += dr;
                g += dg;
                b += db;
            }
        }
        src += 1;
    }
    out
}

/// `ContentResolver::FurSectionCount`, `FurSectionSize`, `FurHueShiftFlag`: a player's fur colour is 4 bytes, one per
/// section (Primary Fur, Secondary Fur, Weapon, Misc); the low 7 bits of a byte start an 8-colour gradient of the
/// sprite palette (0: the original colours), the high bit asks for it hue-shifted
pub const FUR_SECTION_COUNT: usize = 4;
pub const FUR_SECTION_SIZE: usize = 8;
pub const FUR_HUE_SHIFT_FLAG: u8 = 0x80;

/// `ContentResolver::ShiftHue()`: rotates a colour's hue in YIQ space (keeping its luma and chroma)
pub fn shift_hue(color: u32, degrees: f32) -> u32 {
    let r = (color & 0xFF) as f32 / 255.0;
    let g = ((color >> 8) & 0xFF) as f32 / 255.0;
    let b = ((color >> 16) & 0xFF) as f32 / 255.0;
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let i = 0.596 * r - 0.274 * g - 0.322 * b;
    let q = 0.211 * r - 0.523 * g + 0.312 * b;
    let rad = -degrees * 0.017_453_292_52;
    let (sn, cs) = (rad.sin(), rad.cos());
    let i2 = i * cs - q * sn;
    let q2 = i * sn + q * cs;
    let r2 = y + 0.956 * i2 + 0.621 * q2;
    let g2 = y - 0.272 * i2 - 0.647 * q2;
    let b2 = y - 1.106 * i2 + 1.703 * q2;
    let to = |v: f32| ((v * 255.0 + 0.5) as i32).clamp(0, 255) as u32;
    (color & 0xFF00_0000) | (to(b2) << 16) | (to(g2) << 8) | to(r2)
}

/// `ContentResolver::HueShiftDegreesForGradient()`
pub fn hue_shift_degrees_for_gradient(gradient_start: i32) -> f32 {
    match gradient_start {
        0x10 => 42.0,
        0x18 => 195.0,
        0x20 => 104.0,
        0x28 => 145.0,
        0x30 => 65.0,
        0x50 => 218.0,
        0x58 => 168.0,
        _ => 190.0,
    }
}

/// A destination block of a fur section: `size` colours from `src_offset` into the chosen gradient go to `start`
#[derive(Clone, Copy)]
struct FurBlock {
    start: usize,
    size: usize,
    src_offset: usize,
}

const NO_BLOCK: FurBlock = FurBlock { start: 0, size: 0, src_offset: 0 };
const fn blk(start: usize, size: usize, src_offset: usize) -> FurBlock {
    FurBlock { start, size, src_offset }
}

/// `FurSchemes`: the destination blocks of each section, for Jazz (and the frog), Spaz and Lori
const FUR_SCHEMES: [[[FurBlock; 2]; FUR_SECTION_COUNT]; 3] = [
    [[blk(0x10, 8, 0), NO_BLOCK], [blk(0x18, 8, 0), NO_BLOCK], [blk(0x20, 8, 0), NO_BLOCK], [blk(0x28, 8, 0), NO_BLOCK]],
    [[blk(0x18, 8, 0), NO_BLOCK], [blk(0x28, 8, 0), NO_BLOCK], [blk(0x10, 8, 0), NO_BLOCK], [blk(0x20, 8, 0), NO_BLOCK]],
    [[blk(0x28, 7, 1), blk(0x3B, 5, 2)], [blk(0x58, 8, 0), NO_BLOCK], [blk(0x20, 8, 0), blk(0x48, 8, 0)], [blk(0x30, 8, 0), NO_BLOCK]],
];

/// `GetFurSchemeIndex()`: `player_type` as `PlayerType` (1 Jazz, 2 Spaz, 3 Frog, 4 Lori)
pub fn fur_scheme_index(player_type: u8) -> usize {
    match player_type {
        2 => 1,
        4 => 2,
        _ => 0,
    }
}

/// `BuildPlayerColorPaletteForScheme()`: `base` (the first 256 colours: the sprite palette) with the fur sections
/// recoloured
pub fn build_player_color_palette(base: &[u32], fur_color: u32, scheme: usize) -> [u32; 256] {
    let mut out = [0u32; 256];
    for (o, b) in out.iter_mut().zip(base) {
        *o = *b;
    }
    let scheme = &FUR_SCHEMES[scheme.min(FUR_SCHEMES.len() - 1)];
    for (section, blocks) in scheme.iter().enumerate() {
        let packed = (fur_color >> (section * 8)) & 0xFF;
        let gradient = (packed & !(FUR_HUE_SHIFT_FLAG as u32)) as usize;
        if gradient == 0 {
            continue;
        }
        let hue_shift = packed & FUR_HUE_SHIFT_FLAG as u32 != 0;
        let degrees = hue_shift_degrees_for_gradient(gradient as i32);
        for b in blocks.iter().filter(|b| b.size > 0 && b.start > 0) {
            for i in 0..b.size {
                let (src, dst) = (gradient + b.src_offset + i, b.start + i);
                if src > 0 && src < 256 && dst > 0 && dst < 256 {
                    let mut c = base.get(src).copied().unwrap_or(0);
                    if hue_shift && degrees != 0.0 {
                        c = shift_hue(c, degrees);
                    }
                    out[dst] = c;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod fur_tests {
    use super::*;

    #[test]
    fn hue_and_schemes() {
        // red -> +60 degrees: yellowish, the alpha kept
        let c = shift_hue(0x80_0000FF, 60.0);
        assert_eq!(c >> 24, 0x80);
        // (the luma is kept, so a dark orange-yellow)
        assert_eq!(c & 0xFF_FFFF, 0x00_6F80, "{c:08x}");
        // no colour: the base as it is
        assert_eq!(build_player_color_palette(&SPRITE_PALETTE, 0, 0), SPRITE_PALETTE);
        // Jazz's primary fur from the 0x58 gradient
        let p = build_player_color_palette(&SPRITE_PALETTE, 0x58, 0);
        assert_eq!(&p[0x10..0x18], &SPRITE_PALETTE[0x58..0x60]);
        assert_eq!(&p[0x18..], &SPRITE_PALETTE[0x18..]);
        // Lori's primary: the highlight from one step in, the gold ramp from two
        let p = build_player_color_palette(&SPRITE_PALETTE, 0x40, 2);
        assert_eq!(&p[0x28..0x2F], &SPRITE_PALETTE[0x41..0x48]);
        assert_eq!(&p[0x3B..0x40], &SPRITE_PALETTE[0x42..0x47]);
    }
}
