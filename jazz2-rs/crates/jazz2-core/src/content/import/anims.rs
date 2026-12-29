//! `JJ2Anims::Convert()` + `JJ2Data::Convert()` + `PakWriter` (Compatibility/JJ2Anims.cpp, JJ2Data.cpp,
//! Shared/IO/PakFile.cpp): the sprites and sounds of `Anims.j2a` and the menu images and cinematic sound
//! lists of `Data.j2d` become `Cache/Source.pak`, and `Cache/Source.idx` is written as the C++ game
//! writes it (`WriteCacheDescriptor()`).
//!
//! Differences from C++: the pak index is a plain tree (C++: hashed), which both readers take; frames of
//! equal size are packed in a stable order (C++ `std::sort` leaves ties unordered), so a sheet can have
//! its frames in other places than the C++ one, with the same pixels.

use super::anim_map::{self, Entry, Pal, DISCARD};
use super::{write_image, Block, Writer, MENU_PALETTE};
use std::path::Path;

const MAX_TEXTURE_SIZE: i32 = 1024;
const ADD_BORDER: i32 = 2;

/// `JJ2Anims::CacheVersion`
pub const CACHE_VERSION: u16 = 37;
/// `ContentFileType::CacheIndex`, `ContentFileType::SfxList`
const CACHE_INDEX: u8 = 3;
const SFX_LIST: u8 = 6;

fn next_pow2(v: i32) -> i32 {
    let mut r = 1;
    while r < v {
        r <<= 1;
    }
    r
}

#[derive(Default)]
struct Frame {
    size_x: i16,
    size_y: i16,
    coldspot_x: i16,
    coldspot_y: i16,
    hotspot_x: i16,
    hotspot_y: i16,
    gunspot_x: i16,
    gunspot_y: i16,
    image: Vec<u8>,
    draw_transparent: bool,
}

#[derive(Default)]
struct Anim {
    frame_count: u16,
    frame_rate: u16,
    frames: Vec<Frame>,
    set: i32,
    anim: u16,
    adjusted_x: i16,
    adjusted_y: i16,
    largest_x: i16,
    largest_y: i16,
    hotspot_x: i16,
    hotspot_y: i16,
    config_x: u8,
    config_y: u8,
}

struct Sample {
    set: i32,
    id: u16,
    rate: u32,
    data: Vec<u8>,
    multiplier: u16,
}

#[derive(Clone, Copy, Default)]
struct Packed {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    ox: i32,
    oy: i32,
}

/// `ToasterPowerUpFix` (JJ2Anims.Palettes.h)
fn toaster_fix(c: u8) -> u8 {
    match c {
        24..=30 => c + 64,
        32..=37 => c + 8,
        73..=76 => c - 32,
        _ => c,
    }
}

/// `PakWriter`: files in memory, written out at once by [`Pak::write`]
#[derive(Default)]
pub struct Pak {
    files: Vec<(String, Vec<u8>)>,
}

#[derive(Default)]
struct Node {
    name: Vec<u8>,
    dir: bool,
    children: Vec<Node>,
    offset: u64,
    size: u32,
    packed: u32,
}

fn var(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

impl Pak {
    /// `AddFile(..., PakPreferredCompression::Deflate)`; a path already there is kept
    pub fn add(&mut self, path: &str, data: Vec<u8>) {
        if !self.files.iter().any(|(p, _)| p == path) {
            self.files.push((path.to_string(), data));
        }
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// `Finalize()` with a tree index (not hashed, not deflated, absolute offsets)
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let mut out: Vec<u8> = vec![0xEF, 0xBB, 0xBF, 0xF0, 0x9F, 0x8C, 0xAA, 0x3A];
        let mut root = Node { dir: true, ..Default::default() };
        for (name, data) in &self.files {
            let offset = out.len() as u64;
            let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
            out.extend_from_slice(&packed);
            let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
            let mut node = &mut root;
            for d in &parts[..parts.len() - 1] {
                let i = match node.children.iter().position(|c| c.dir && c.name == d.as_bytes()) {
                    Some(i) => i,
                    None => {
                        node.children.push(Node { name: d.as_bytes().to_vec(), dir: true, ..Default::default() });
                        node.children.len() - 1
                    }
                };
                node = &mut node.children[i];
            }
            let leaf = parts[parts.len() - 1].as_bytes().to_vec();
            node.children.push(Node { name: leaf, offset, size: data.len() as u32, packed: packed.len() as u32, ..Default::default() });
        }

        fn sort(n: &mut Node) {
            n.children.sort_by(|a, b| a.name.cmp(&b.name));
            for c in &mut n.children {
                sort(c);
            }
        }
        sort(&mut root);

        // directories first, deepest last in the queue written first (as C++), each index then points at them
        fn write_dirs(n: &mut Node, out: &mut Vec<u8>) {
            for c in n.children.iter_mut().filter(|c| c.dir) {
                write_dirs(c, out);
                c.offset = out.len() as u64;
                var(out, c.children.len() as u64);
                for k in &c.children {
                    describe(out, k);
                }
            }
        }
        fn describe(out: &mut Vec<u8>, k: &Node) {
            let flags: u64 = if k.dir { 0x01 } else { 0x100 };
            var(out, flags);
            var(out, k.name.len() as u64);
            out.extend_from_slice(&k.name);
            var(out, k.offset);
            if !k.dir {
                var(out, k.size as u64);
                var(out, k.packed as u64);
            }
        }
        write_dirs(&mut root, &mut out);
        let root_offset = out.len() as u64;
        var(&mut out, 0); // mount point
        var(&mut out, root.children.len() as u64);
        for k in &root.children {
            describe(&mut out, k);
        }
        out.extend_from_slice(&[0xF0, 0x9F, 0x8C, 0xAA]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&root_offset.to_le_bytes());

        let tmp = path.with_extension("pak.new");
        std::fs::write(&tmp, &out).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// `JJ2Anims::Convert()`: reads `Anims.j2a` into `pak`; the `JJ2Version` bits, `None` when unsupported
pub fn convert_anims(bytes: &[u8], pak: &mut Pak, is_plus: bool, log: &mut dyn FnMut(&str)) -> Option<u16> {
    let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u32_at(0)? != 0x4249_4C41 || u32_at(4)? != 0x00BE_BA00 {
        log("Anims.j2a: bad signature");
        return None;
    }
    let header_len = u32_at(8)? as usize;
    if u32_at(12)? != 0x1808_0200 {
        log("Anims.j2a: bad version");
        return None;
    }
    let set_count = u32_at(24)? as i32;
    if header_len != 28 + 4 * set_count.max(0) as usize {
        log("Anims.j2a: bad header size");
        return None;
    }
    let mut pos = header_len;

    let mut anims: Vec<Anim> = Vec::new();
    let mut samples: Vec<Sample> = Vec::new();
    let mut complete = true;
    let mut seems_cc = false;

    for i in 0..set_count {
        if pos >= bytes.len() {
            complete = false;
            log(&format!("Stream should contain {set_count} sets, but found {i} sets instead!"));
            break;
        }
        let h = |o: usize| u32_at(pos + o).unwrap_or(0);
        let magic = h(0);
        let anim_count = bytes.get(pos + 4).copied().unwrap_or(0);
        let snd_count = bytes.get(pos + 5).copied().unwrap_or(0);
        let lens: Vec<(usize, usize)> = (0..4).map(|k| (h(12 + k * 8) as i32 as usize, h(16 + k * 8) as i32 as usize)).collect();
        pos += 44;
        let mut blocks = Vec::new();
        for &(c, u) in &lens {
            let end = (pos + c).min(bytes.len());
            blocks.push(Block::new(&bytes[pos.min(end)..end], u));
            pos += c;
        }
        let [mut info, mut frames, mut image, mut sound]: [Block; 4] = blocks.try_into().ok()?;
        if magic != 0x4D49_4E41 {
            continue;
        }

        for j in 0..anim_count as u16 {
            let mut a = Anim { set: i, anim: j, ..Default::default() };
            a.frame_count = info.u16();
            a.frame_rate = info.u16();
            info.skip(4);
            for _ in 0..a.frame_count {
                let mut f = Frame {
                    size_x: frames.i16(),
                    size_y: frames.i16(),
                    coldspot_x: frames.i16(),
                    coldspot_y: frames.i16(),
                    hotspot_x: frames.i16(),
                    hotspot_y: frames.i16(),
                    gunspot_x: frames.i16(),
                    gunspot_y: frames.i16(),
                    ..Default::default()
                };
                let image_addr = frames.i32();
                let _mask_addr = frames.i32();

                a.hotspot_x = a.hotspot_x.max(f.hotspot_x.wrapping_neg());
                a.hotspot_y = a.hotspot_y.max(f.hotspot_y.wrapping_neg());
                a.largest_x = a.largest_x.max(f.size_x.wrapping_add(f.hotspot_x));
                a.largest_y = a.largest_y.max(f.size_y.wrapping_add(f.hotspot_y));
                a.adjusted_x = a.adjusted_x.max(a.hotspot_x.wrapping_add(a.largest_x));
                a.adjusted_y = a.adjusted_y.max(a.hotspot_y.wrapping_add(a.largest_y));

                let dpos = image_addr.wrapping_add(4) as usize;
                image.seek(dpos.wrapping_sub(4));
                let width2 = image.u16();
                image.seek(dpos.wrapping_sub(2));
                let _height2 = image.u16();
                f.draw_transparent = width2 & 0x8000 != 0;

                let sx = f.size_x as i32;
                let total = (sx * f.size_y as i32).max(0) as usize;
                f.image = vec![0; total];
                image.seek(dpos);
                let mut read = 0usize;
                let mut last_empty = true;
                while read < total {
                    if !image.is_valid() {
                        break;
                    }
                    let op = image.u8();
                    if op < 0x80 {
                        read += op as usize;
                    } else if op == 0x80 {
                        let col = (read as i32 % sx) as u16;
                        let mut left = (sx as u16).wrapping_sub(col);
                        if col == 0 && !last_empty {
                            left = 0;
                        }
                        read += left as usize;
                    } else {
                        let n = (op & 0x7F) as usize;
                        let src = image.raw(n);
                        let k = n.min(total.saturating_sub(read));
                        f.image[read..read + k].copy_from_slice(&src[..k]);
                        read += n;
                    }
                    last_empty = op == 0x80;
                }
                a.frames.push(f);
            }
            anims.push(a);
        }

        if i == 65 && anim_count > 5 {
            seems_cc = true;
        }

        for j in 0..snd_count as u16 {
            let total = sound.i32();
            let riff = sound.u32();
            let chunk = sound.i32();
            let format = sound.u32();
            if format != 0x4646_5341 && format != 0x2020_5341 {
                log("Anims.j2a: bad sound format");
                return None;
            }
            let asff = format == 0x4646_5341;
            let samp = sound.u32();
            let _ = sound.u32();
            if riff != 0x4646_4952 || samp != 0x504D_4153 {
                log("Anims.j2a: bad sound format");
                return None;
            }
            sound.skip(40 - if asff { 12 } else { 0 });
            let multiplier = if asff {
                sound.skip(2);
                0
            } else {
                sound.u16()
            };
            sound.skip(2);
            let _ = sound.u32();
            sound.skip(8);
            let rate = sound.u32();
            let size = (chunk - 76 + if asff { 12 } else { 0 }).max(0) as usize;
            let data = sound.raw(size);
            sound.skip(4);
            if total > chunk + 12 {
                sound.skip((total - chunk - 12) as usize);
            }
            samples.push(Sample { set: i, id: j, rate, data, multiplier });
        }
    }

    let version = match header_len {
        464 => anim_map::BASE | if complete { 0 } else { anim_map::SHAREWARE },
        500 if !complete => {
            log("Detected Jazz Jackrabbit 2: The Secret Files Demo - This version is not supported!");
            return None;
        }
        500 if seems_cc => anim_map::CC,
        500 => anim_map::TSF,
        476 => anim_map::HH,
        64 if is_plus => anim_map::PLUS,
        64 => {
            log("Detected Jazz Jackrabbit 2 Plus extension - This version is not supported!");
            return None;
        }
        _ => {
            log(&format!("Could not determine the version, header size: {header_len} bytes"));
            anim_map::UNKNOWN
        }
    };

    import_animations(pak, version, &mut anims);
    import_samples(pak, version, &samples);
    Some(version)
}

/// `PackFramesTightly()`
fn pack_tightly(a: &Anim, border: i32) -> Option<(Vec<Packed>, i32, i32)> {
    if a.frames.is_empty() {
        return None;
    }
    let mut packed: Vec<Packed> = a
        .frames
        .iter()
        .map(|f| Packed {
            w: f.size_x as i32,
            h: f.size_y as i32,
            x: 0,
            y: 0,
            ox: a.hotspot_x as i32 + f.hotspot_x as i32 + border,
            oy: a.hotspot_y as i32 + f.hotspot_y as i32 + border,
        })
        .collect();
    let widest = packed.iter().map(|p| p.w).max().unwrap_or(0).max(0);
    let mut order: Vec<usize> = (0..packed.len()).collect();
    order.sort_by(|&x, &y| packed[y].h.cmp(&packed[x].h).then(packed[y].w.cmp(&packed[x].w)));

    let (mut best_w, mut best_h, mut best) = (0, 0, i64::MAX);
    let mut width = next_pow2(widest);
    while width <= MAX_TEXTURE_SIZE {
        let (mut x, mut row_y, mut row_h) = (0, 0, 0);
        for &i in &order {
            let p = packed[i];
            if x > 0 && x + p.w > width {
                row_y += row_h + border;
                x = 0;
                row_h = 0;
            }
            x += p.w + border;
            row_h = row_h.max(p.h);
        }
        let height = next_pow2(row_y + row_h);
        if height <= MAX_TEXTURE_SIZE {
            let cost = width as i64 * height as i64 * 4096 + (width - height).abs() as i64;
            if cost < best {
                best = cost;
                best_w = width;
                best_h = height;
            }
        }
        width <<= 1;
    }
    if best_w <= 0 {
        return None;
    }
    let (mut x, mut row_y, mut row_h) = (0, 0, 0);
    for &i in &order {
        let p = &mut packed[i];
        if x > 0 && x + p.w > best_w {
            row_y += row_h + border;
            x = 0;
            row_h = 0;
        }
        p.x = x;
        p.y = row_y;
        x += p.w + border;
        row_h = row_h.max(p.h);
    }
    Some((packed, best_w, best_h))
}

/// `ImportAnimations()`
fn import_animations(pak: &mut Pak, version: u16, anims: &mut [Anim]) {
    let map = anim_map::anim_mapping(version);
    for a in anims.iter_mut() {
        if a.frame_count == 0 {
            continue;
        }
        let Some(entry) = map.get(a.set as u32, a.anim as u32) else { continue };
        if entry.category == DISCARD || entry.name.is_empty() {
            continue;
        }
        let size_x = a.adjusted_x as i32 + ADD_BORDER * 2;
        let size_y = a.adjusted_y as i32 + ADD_BORDER * 2;
        let n = a.frame_count as i32;
        if n > 1 {
            let (mut bc, mut br, mut best) = (0, 0, i64::MAX);
            let (mut fc, mut fr, mut fcost) = (0, 0, i64::MAX);
            let max_cols = n.min(255);
            for cols in 1..=max_cols {
                let rows = (n + cols - 1) / cols;
                if rows > 255 {
                    continue;
                }
                let w = cols * size_x;
                let h = rows * size_y;
                let padded = next_pow2(w) as i64 * next_pow2(h) as i64;
                if w > MAX_TEXTURE_SIZE || h > MAX_TEXTURE_SIZE {
                    if padded < fcost {
                        fcost = padded;
                        fc = cols;
                        fr = rows;
                    }
                    continue;
                }
                let empty = cols as i64 * rows as i64 - n as i64;
                let cost = (padded * 1024 + empty * 16) * 1024 + (w - h).abs() as i64;
                if cost < best {
                    best = cost;
                    bc = cols;
                    br = rows;
                }
            }
            if bc == 0 {
                bc = if fc > 0 { fc } else { max_cols };
                br = if fr > 0 { fr } else { 255 };
            }
            a.config_x = bc as u8;
            a.config_y = br as u8;
        } else {
            a.config_x = a.frame_count as u8;
            a.config_y = 1;
        }

        let toaster = entry.category == "Object" && entry.name == "powerup_upgrade_toaster";
        let vine = entry.category == "Object" && entry.name == "vine";
        let fly_carrot = entry.category == "Pickup" && entry.name == "carrot_fly";
        let flare = (entry.category == "Jazz" || entry.category == "Spaz") && (entry.name == "shoot_ver" || entry.name == "vine_shoot_up");

        let tight = pack_tightly(a, ADD_BORDER);
        let (sheet_w, sheet_h) = match &tight {
            Some((_, w, h)) => (*w, *h),
            None => (size_x * a.config_x as i32, size_y * a.config_y as i32),
        };
        let stride = sheet_w;
        let mut px = vec![0u8; (sheet_w * sheet_h).max(0) as usize * 4];
        for (j, f) in a.frames.iter().enumerate() {
            let off_x = a.hotspot_x as i32 + f.hotspot_x as i32;
            let off_y = a.hotspot_y as i32 + f.hotspot_y as i32;
            let (bx, by) = match &tight {
                Some((p, _, _)) => (p[j].x, p[j].y),
                None => ((j as i32 % a.config_x as i32) * size_x + off_x, (j as i32 / a.config_x as i32) * size_y + off_y),
            };
            let border = if tight.is_some() { 0 } else { ADD_BORDER };
            for y in 0..f.size_y as i32 {
                for x in 0..f.size_x as i32 {
                    let tx = bx + x + border;
                    let ty = by + y + border;
                    let mut c = f.image[(f.size_x as i32 * y + x) as usize];
                    if toaster {
                        if (x >= 3 && y >= 4 && x <= 15 && y <= 20) || (x >= 2 && y >= 7 && x <= 15 && y <= 19) {
                            c = toaster_fix(c);
                        }
                    } else if vine {
                        if c == 128 {
                            c = 0;
                        }
                    } else if fly_carrot {
                        if (68..=70).contains(&c) {
                            c = 0;
                        }
                    } else if flare && j == 0 && y < 14 && (c == 15 || (40..=42).contains(&c)) {
                        c = 0;
                    }
                    if tx < 0 || ty < 0 || tx >= sheet_w || ty >= sheet_h {
                        continue;
                    }
                    let o = ((stride * ty + tx) * 4) as usize;
                    if entry.palette == Pal::Menu {
                        let s = MENU_PALETTE[c as usize];
                        let al = if c == 0 {
                            0
                        } else if f.draw_transparent {
                            (140 * s[3] as u32 / 255) as u8
                        } else {
                            s[3]
                        };
                        px[o..o + 4].copy_from_slice(&[s[0], s[1], s[2], al]);
                    } else {
                        let al = if c == 0 {
                            0
                        } else if f.draw_transparent {
                            140
                        } else {
                            255
                        };
                        px[o..o + 4].copy_from_slice(&[c, c, c, al]);
                    }
                }
            }
        }

        if entry.category == "Lori" && matches!(entry.name, "lift" | "lift_start" | "lift_end") {
            a.hotspot_x = 20;
            a.hotspot_y = 4;
        }

        let total = (sheet_w * sheet_h).max(0) as usize;
        let (channels, data) = if entry.palette == Pal::Sprite {
            let partial = (0..total).any(|i| px[i * 4 + 3] != 0 && px[i * 4 + 3] != 255);
            if partial {
                (2, (0..total).flat_map(|i| [px[i * 4], px[i * 4 + 3]]).collect::<Vec<u8>>())
            } else {
                (1, (0..total).map(|i| px[i * 4]).collect::<Vec<u8>>())
            }
        } else {
            (4, px)
        };
        let mut w = Writer::default();
        write_sprite(&mut w, &data, size_x, size_y, channels, a, entry, tight.as_ref());
        pak.add(&format!("Animations/{}/{}.aura", entry.category, entry.name), w.data);
    }
}

/// `WriteImageToStream()`
#[allow(clippy::too_many_arguments)]
fn write_sprite(w: &mut Writer, data: &[u8], mut width: i32, mut height: i32, channels: usize, a: &Anim, entry: &Entry, tight: Option<&(Vec<Packed>, i32, i32)>) {
    let mut flags = 0x80u8;
    if entry.palette != Pal::Sprite {
        flags |= 0x01;
    }
    if entry.skip_normal_map {
        flags |= 0x02;
    }
    if tight.is_some() {
        flags |= 0x04;
    }
    w.u64(0xB8EF_8498_E2BF_BBEF);
    w.u16(0x208F);
    w.u8(0x02);
    w.u8(flags);
    w.u8(channels as u8);
    w.u32(width as u32);
    w.u32(height as u32);
    w.u8(a.config_x);
    w.u8(a.config_y);
    w.u16(a.frame_count);
    w.u16(if a.frame_rate == 0 { 0 } else { (256 * 5 / a.frame_rate as u32) as u16 });
    let b = ADD_BORDER as i16;
    if a.hotspot_x != 0 || a.hotspot_y != 0 {
        w.u16(a.hotspot_x.wrapping_add(b) as u16);
        w.u16(a.hotspot_y.wrapping_add(b) as u16);
    } else {
        w.u16(0xFFFF);
        w.u16(0xFFFF);
    }
    let f0 = &a.frames[0];
    for (sx, sy) in [(f0.coldspot_x, f0.coldspot_y), (f0.gunspot_x, f0.gunspot_y)] {
        if sx != 0 || sy != 0 {
            w.u16((a.hotspot_x as i32 + f0.hotspot_x as i32 - sx as i32 + ADD_BORDER) as u16);
            w.u16((a.hotspot_y as i32 + f0.hotspot_y as i32 - sy as i32 + ADD_BORDER) as u16);
        } else {
            w.u16(0xFFFF);
            w.u16(0xFFFF);
        }
    }
    if let Some((frames, sw, sh)) = tight {
        w.u16(*sw as u16);
        w.u16(*sh as u16);
        for p in frames {
            w.u16(p.x as u16);
            w.u16(p.y as u16);
            w.u16(p.w as u16);
            w.u16(p.h as u16);
            w.i16(p.ox as i16);
            w.i16(p.oy as i16);
        }
        width = *sw;
        height = *sh;
    } else {
        width *= a.config_x as i32;
        height *= a.config_y as i32;
    }
    write_image(w, data, width.max(0) as usize, height.max(0) as usize, channels);
}

/// `ImportAudioSamples()`
fn import_samples(pak: &mut Pak, version: u16, samples: &[Sample]) {
    let map = anim_map::sample_mapping(version);
    for s in samples {
        let Some(entry) = map.get(s.set as u32, s.id as u32) else { continue };
        if entry.category == DISCARD || entry.name.is_empty() {
            continue;
        }
        let bps = (s.multiplier as u32 / 4) % 2 + 1;
        let d = &s.data;
        let at = |i: usize| d.get(i).copied().unwrap_or(0);
        let offset = if at(0) == 0 && at(1) == 0 && at(2) == 0 && at(3) == 0 && (at(4) != 0 || at(5) != 0 || at(6) != 0 || at(7) != 0) && (at(7) == 0 || at(8) == 0) {
            8
        } else {
            0
        };
        let size = d.len().saturating_sub(offset) as u32;
        let mut w = Writer::default();
        w.bytes(b"RIFF");
        w.u32(36 + size);
        w.bytes(b"WAVE");
        w.bytes(b"fmt ");
        w.u32(16);
        w.u16(1);
        w.u16(1);
        w.u32(s.rate);
        w.u32(s.rate * bps);
        w.u32(bps * 0x0008_0001);
        w.bytes(b"data");
        w.u32(size);
        for &b in d.iter().skip(offset) {
            w.u8(((bps << 7) as u8) ^ b);
        }
        pak.add(&format!("Animations/{}/{}.wav", entry.category, entry.name), w.data);
    }
}

/// `JJ2Data::Convert()`: the cinematic sound lists and menu images of `Data.j2d`
pub fn convert_data(items: &[(String, Vec<u8>)], pak: &mut Pak, version: u16) {
    let map = anim_map::sample_mapping(version);
    for (name, blob) in items {
        match name.as_str() {
            "SoundFXList.Intro" => sfx_list(blob, pak, "Cinematics/intro.j2sfx", &map),
            "SoundFXList.Ending" => sfx_list(blob, pak, "Cinematics/ending.j2sfx", &map),
            "Menu.Texture.16x16" => menu_image(blob, pak, "Animations/UI/menu16.aura", 16),
            "Menu.Texture.32x32" => menu_image(blob, pak, "Animations/UI/menu32.aura", 32),
            "Menu.Texture.128x128" => menu_image(blob, pak, "Animations/UI/menu128.aura", 128),
            _ => {}
        }
    }
}

fn sfx_list(blob: &[u8], pak: &mut Pak, target: &str, map: &anim_map::Mapping) {
    let rec = |i: usize| {
        let u = |o: usize| u32::from_le_bytes(blob[i * 16 + o..i * 16 + o + 4].try_into().unwrap());
        (u(0), u(4), u(8), u(12))
    };
    let count = blob.len() / 16;
    let mut index_of: Vec<(u32, u16)> = Vec::new();
    let mut real = 0;
    for i in 0..count {
        let (frame, sample, _, _) = rec(i);
        if frame == u32::MAX {
            break;
        }
        if !index_of.iter().any(|&(s, _)| s == sample) {
            let n = index_of.len() as u16;
            index_of.push((sample, n));
        }
        real += 1;
    }
    let mut w = Writer::default();
    w.u64(super::SIGNATURE);
    w.u8(SFX_LIST);
    w.u16(1);
    w.u16(index_of.len() as u16);
    for &(sample, _) in &index_of {
        match map.by_ordinal(sample) {
            Some(e) => {
                let p = format!("{}/{}.wav", e.category, e.name);
                w.u8(p.len() as u8);
                w.bytes(p.as_bytes());
            }
            None => w.u8(0),
        }
    }
    w.u16(real as u16);
    for i in 0..real {
        let (frame, sample, volume, panning) = rec(i);
        let mut v = Vec::new();
        var(&mut v, frame as u64);
        w.bytes(&v);
        w.u16(index_of.iter().find(|&&(s, _)| s == sample).map_or(0, |&(_, n)| n));
        w.u8((volume.wrapping_mul(255) / 0x40).min(255) as u8);
        w.u8(((panning as i32 - 0x20) * 127 / 0x40).clamp(-127, 127) as i8 as u8);
    }
    pak.add(target, w.data);
}

fn menu_image(blob: &[u8], pak: &mut Pak, target: &str, size: usize) {
    if blob.len() != size * size {
        return;
    }
    let mut px = Vec::with_capacity(size * size * 4);
    for &c in blob {
        let s = MENU_PALETTE[c as usize];
        px.extend_from_slice(&[s[0], s[1], s[2], if c == 0 { 0 } else { s[3] }]);
    }
    let mut w = Writer::default();
    w.u64(0xB8EF_8498_E2BF_BBEF);
    w.u16(0x208F);
    w.u8(0x02);
    w.u8(0x80 | 0x01 | 0x02);
    w.u8(4);
    w.u32(size as u32);
    w.u32(size as u32);
    w.u8(1);
    w.u8(1);
    w.u16(1);
    w.u16(0);
    for _ in 0..6 {
        w.u16(0xFFFF);
    }
    write_image(&mut w, &px, size, size, 4);
    pak.add(target, w.data);
}

/// `ConvertSourceAssets()` + `WriteCacheDescriptor()`: `source/Anims.j2a` (or `AnimsSw.j2a`) and
/// `source/Data.j2d` into `cache/Source.pak` and `cache/Source.idx`; the number of files written
pub fn convert_source_assets(source: &Path, cache: &Path, log: &mut dyn FnMut(&str)) -> Result<usize, String> {
    let anims = super::find_ci(source, "Anims.j2a")
        .filter(|p| p.is_file())
        .or_else(|| super::find_ci(source, "AnimsSw.j2a").filter(|p| p.is_file()))
        .ok_or_else(|| format!("{}: no Anims.j2a (the Jazz Jackrabbit 2 files go there)", source.display()))?;
    let bytes = std::fs::read(&anims).map_err(|e| format!("{}: {e}", anims.display()))?;
    let mut pak = Pak::default();
    let version = convert_anims(&bytes, &mut pak, false, log).ok_or_else(|| format!("{}: unsupported version", anims.display()))?;
    if let Some(items) = super::find_ci(source, "Data.j2d").and_then(|p| std::fs::read(p).ok()).and_then(|b| super::data::items(&b)) {
        convert_data(&items, &mut pak, version);
    }
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    pak.write(&cache.join("Source.pak"))?;

    let modified = std::fs::metadata(&anims)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    let mut w = Writer::default();
    w.u64(super::SIGNATURE);
    w.u8(CACHE_INDEX);
    w.u16(CACHE_VERSION);
    w.u8(0);
    w.data.extend_from_slice(&modified.to_le_bytes());
    w.u16(crate::event_type::EventType::COUNT.0 as u16);
    // the C++ build's version is not known here: C++ rewrites this field (keeping the cache) when it differs
    w.u64(0);
    std::fs::write(cache.join("Source.idx"), &w.data).map_err(|e| format!("Source.idx: {e}"))?;
    log(&format!("Source.pak: {} files", pak.len()));
    Ok(pak.len())
}

/// Makes `cache/Source.pak` when it is missing, cannot be read, or `Anims.j2a`/`Data.j2d` changed since it
/// was made (their size and time, kept in `cache/Source.sig`); `Ok(true)` when it was made
pub fn ensure_source_pak(source: &Path, cache: &Path, log: &mut dyn FnMut(&str)) -> Result<bool, String> {
    let anims = super::find_ci(source, "Anims.j2a").filter(|p| p.is_file()).or_else(|| super::find_ci(source, "AnimsSw.j2a").filter(|p| p.is_file()));
    let Some(anims) = anims else { return Ok(false) };
    let data = super::find_ci(source, "Data.j2d").filter(|p| p.is_file());
    let sig = |p: Option<&Path>| -> String {
        p.and_then(|p| std::fs::metadata(p).ok())
            .map(|m| {
                let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                format!("{}:{t}", m.len())
            })
            .unwrap_or_else(|| "-".into())
    };
    let want = format!("{} {} {CACHE_VERSION}", sig(Some(&anims)), sig(data.as_deref()));
    let pak = cache.join("Source.pak");
    let have = std::fs::read_to_string(cache.join("Source.sig")).unwrap_or_default();
    if have.trim() == want && crate::content::pak::Pak::open(&pak).is_ok_and(|p| p.file_count() > 0) {
        return Ok(false);
    }
    let t = std::time::Instant::now();
    convert_source_assets(source, cache, log)?;
    std::fs::write(cache.join("Source.sig"), &want).map_err(|e| format!("Source.sig: {e}"))?;
    log(&format!("made Source.pak in {:.1?}", t.elapsed()));
    Ok(true)
}
