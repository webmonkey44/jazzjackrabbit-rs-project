//! Jazz Jackrabbit 2 v1.23 file writers (.j2t tileset 0x200, .j2l level
//! 0x202, .j2e episode). Layouts as JJ2.EXE's loaders read them
//! (TilesetLoadStreams / LevelLoadStreams; see ~/reverse/jazz2).

use flate2::{write::ZlibEncoder, Compression};
use std::io::Write;

pub const COPYRIGHT: &[u8; 180] = b"                      Jazz Jackrabbit 2 Data File\r\n\r\n         Retail distribution of this data is prohibited without\r\n             written permission from Epic MegaGames, Inc.\r\n\r\n\x1a";
pub const MAX_TILES: usize = 1024;
/// JJ2 v1.24 (TSF) files: 4096 tiles, 256 animated tiles
pub const TSF_MAX_TILES: usize = 4096;
pub const TSF_MAX_ANIMS: usize = 256;
/// a layer cell naming animated tile k: ANIM_TILE | k
pub const ANIM_TILE: u16 = 0x8000;
pub const MAX_ANIMS: usize = 128;

fn z(d: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::best());
    e.write_all(d).unwrap();
    e.finish().unwrap()
}

trait Put {
    fn u8(&mut self, v: u8);
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn str(&mut self, s: &str, n: usize);
}
impl Put for Vec<u8> {
    fn u8(&mut self, v: u8) {
        self.push(v)
    }
    fn u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_le_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_le_bytes())
    }
    fn str(&mut self, s: &str, n: usize) {
        let b = s.as_bytes();
        for i in 0..n {
            self.push(if i < b.len() && i < n - 1 { b[i] } else { 0 });
        }
    }
}

/// header (after the copyright) + the four compressed streams
fn pack(head: Vec<u8>, streams: [Vec<u8>; 4], size_at: usize, crc_at: usize) -> Vec<u8> {
    let packed: Vec<Vec<u8>> = streams.iter().map(|s| z(s)).collect();
    let mut h = head;
    for (p, s) in packed.iter().zip(streams.iter()) {
        h.u32(p.len() as u32);
        h.u32(s.len() as u32);
    }
    let mut out = COPYRIGHT.to_vec();
    out.extend_from_slice(&h);
    let body: Vec<u8> = packed.concat();
    let crc = crc32fast::hash(&body);
    out.extend_from_slice(&body);
    let total = out.len() as u32;
    out[180 + size_at..180 + size_at + 4].copy_from_slice(&total.to_le_bytes());
    out[180 + crc_at..180 + crc_at + 4].copy_from_slice(&crc.to_le_bytes());
    out
}

/// One 32x32 tile: palette indices and per-pixel opacity / solidity
#[derive(Clone)]
pub struct Tile {
    pub px: [u8; 1024],
    pub opaque: [bool; 1024],
    pub solid: [bool; 1024],
}

impl Tile {
    pub fn empty() -> Tile {
        Tile {
            px: [0; 1024],
            opaque: [false; 1024],
            solid: [false; 1024],
        }
    }
}

fn bits(v: &[bool; 1024]) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    for (i, &s) in v.iter().enumerate() {
        if s {
            b[i / 8] |= 1 << (i % 8);
        }
    }
    b
}

/// transparency stream entry: the 128-byte bitmask, then per row the
/// number of opaque runs and (skip, length) pairs
fn trans_entry(t: &Tile) -> Vec<u8> {
    let mut e = bits(&t.opaque);
    for y in 0..32 {
        let mut runs = Vec::new();
        let (mut x, mut last) = (0usize, 0usize);
        while x < 32 {
            if t.opaque[y * 32 + x] {
                let s = x;
                while x < 32 && t.opaque[y * 32 + x] {
                    x += 1;
                }
                runs.push(((s - last) as u8, (x - s) as u8));
                last = x;
            } else {
                x += 1;
            }
        }
        e.push(runs.len() as u8);
        for (s, l) in runs {
            e.push(s);
            e.push(l);
        }
    }
    e
}

/// shared entries in a stream (offset by content)
struct Pool {
    data: Vec<u8>,
    seen: std::collections::HashMap<Vec<u8>, u32>,
}
impl Pool {
    fn new() -> Pool {
        Pool {
            data: Vec::new(),
            seen: Default::default(),
        }
    }
    fn add(&mut self, e: Vec<u8>) -> u32 {
        if let Some(&o) = self.seen.get(&e) {
            return o;
        }
        let o = self.data.len() as u32;
        self.data.extend_from_slice(&e);
        self.seen.insert(e, o);
        o
    }
}

/// .j2t, version 0x200 (1024 tiles). `palette`: 256 RGB triples.
pub fn tileset(title: &str, palette: &[[u8; 3]; 256], tiles: &[Tile]) -> Vec<u8> {
    tileset_v(title, palette, tiles, false)
}

/// .j2t, version 0x200 (1024 tiles) or with `tsf` 0x201 (4096 tiles)
pub fn tileset_v(title: &str, palette: &[[u8; 3]; 256], tiles: &[Tile], tsf: bool) -> Vec<u8> {
    let max_tiles = if tsf { TSF_MAX_TILES } else { MAX_TILES };
    assert!(tiles.len() <= max_tiles);
    let mut info = Vec::new();
    for c in palette.iter() {
        info.extend_from_slice(&[c[0], c[1], c[2], 0]);
    }
    info.u32(tiles.len() as u32);
    let (mut img, mut tr, mut mk) = (Pool::new(), Pool::new(), Pool::new());
    let mut o = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let blank = Tile::empty();
    for i in 0..max_tiles {
        let t = tiles.get(i).unwrap_or(&blank);
        o.0.push(t.opaque.iter().all(|&b| b));
        o.1.push(img.add(t.px.to_vec()));
        o.2.push(tr.add(trans_entry(t)));
        let m = bits(&t.solid);
        o.3.push(mk.add(m));
    }
    // horizontally flipped masks follow the masks
    let mut fl = Vec::new();
    for i in 0..max_tiles {
        let t = tiles.get(i).unwrap_or(&blank);
        let mut f = [false; 1024];
        for y in 0..32 {
            for x in 0..32 {
                f[y * 32 + x] = t.solid[y * 32 + 31 - x];
            }
        }
        fl.push(mk.add(bits(&f)));
    }
    for &b in &o.0 {
        info.u8(b as u8);
    }
    info.extend(std::iter::repeat(0).take(max_tiles));
    for &v in &o.1 {
        info.u32(v);
    }
    info.extend(std::iter::repeat(0).take(4 * max_tiles));
    for &v in &o.2 {
        info.u32(v);
    }
    info.extend(std::iter::repeat(0).take(4 * max_tiles));
    for &v in &o.3 {
        info.u32(v);
    }
    for &v in &fl {
        info.u32(v);
    }
    let mut h = Vec::new();
    h.extend_from_slice(b"TILE");
    h.u32(0xAFBE_ADDE);
    h.str(title, 32);
    h.u16(if tsf { 0x201 } else { 0x200 });
    h.u32(0); // file size
    h.u32(0); // crc
    pack(
        h,
        [info, img.data, tr.data, mk.data],
        4 + 4 + 32 + 2,
        4 + 4 + 32 + 2 + 4,
    )
}

#[derive(Clone)]
pub struct Layer {
    pub used: bool,
    pub width: usize,
    pub height: usize,
    /// tile numbers, row-major
    pub tiles: Vec<u16>,
    pub speed: f64,
    pub speed_y: f64,
    pub tile_x: bool,
    pub tile_y: bool,
}

impl Layer {
    pub fn unused() -> Layer {
        Layer {
            used: false,
            width: 1,
            height: 1,
            tiles: vec![0],
            speed: 1.0,
            speed_y: 1.0,
            tile_x: false,
            tile_y: false,
        }
    }
}

#[derive(Clone)]
pub struct Level {
    pub title: String,
    pub tileset: String,
    pub next: String,
    pub bonus: String,
    pub secret: String,
    pub music: String,
    /// layers 1..8 (index 3 is the sprite layer)
    pub layers: Vec<Layer>,
    /// events of the sprite layer, row-major
    pub events: Vec<u32>,
    pub tile_count: usize,
    pub help: Vec<String>,
    /// animated tiles (speed 0: they move only when destroyed), referred
    /// to by the layers as `ANIM_TILE | k` (resolved when written)
    pub anims: Vec<Vec<u16>>,
    /// write JJ2 v1.24 (TSF, 4096 tiles) instead of v1.23
    pub tsf: bool,
}

/// .j2l, version 0x202 (JJ2 v1.23)
pub fn level(l: &Level) -> Vec<u8> {
    let (max_tiles, max_anims) = if l.tsf { (TSF_MAX_TILES, TSF_MAX_ANIMS) } else { (MAX_TILES, MAX_ANIMS) };
    assert_eq!(l.layers.len(), 8);
    let mut info = Vec::new();
    info.u16(0); // JCS camera x
    info.u16(0); // security envelope
    info.u16(0); // JCS camera y
    info.u16(0);
    info.u8(3); // JCS layer
    info.u8(64); // minimum light
    info.u8(64); // starting light
    info.u16(l.anims.len() as u16); // animations
    info.u8(0); // vertical split screen
    info.u8(0); // multiplayer level
    let size_at = info.len();
    info.u32(0); // the stream's own size
    info.str(&l.title, 32);
    info.str(&l.tileset, 32);
    info.str(&l.bonus, 32);
    info.str(&l.next, 32);
    info.str(&l.secret, 32);
    info.str(&l.music, 32);
    for i in 0..16 {
        info.str(l.help.get(i).map(|s| s.as_str()).unwrap_or(""), 512);
    }
    let fx = |v: f64| (v * 65536.0).round() as i32 as u32;
    for ly in &l.layers {
        info.u32((ly.tile_x as u32) | (ly.tile_y as u32) << 1);
    }
    for _ in &l.layers {
        info.u8(0); // type
    }
    for ly in &l.layers {
        info.u8(ly.used as u8);
    }
    for ly in &l.layers {
        info.u32(ly.width as u32);
    }
    for ly in &l.layers {
        info.u32(((ly.width + 3) & !3) as u32);
    }
    for ly in &l.layers {
        info.u32(ly.height as u32);
    }
    for (i, _) in l.layers.iter().enumerate() {
        info.u32([-300i32, -200, -100, 0, 100, 200, 300, 400][i] as u32); // z
    }
    for _ in &l.layers {
        info.u8(0); // detail level
    }
    for _ in 0..2 {
        for _ in &l.layers {
            info.u32(0); // x / y offset
        }
    }
    for ly in &l.layers {
        info.u32(fx(ly.speed));
    }
    for ly in &l.layers {
        info.u32(fx(ly.speed_y));
    }
    for _ in 0..2 {
        for _ in &l.layers {
            info.u32(0); // auto speed
        }
    }
    for _ in &l.layers {
        info.u8(0); // texture mode
    }
    for _ in &l.layers {
        info.extend_from_slice(&[0, 0, 0]); // texture params
    }
    let statics = max_tiles - l.anims.len();
    info.u16(statics as u16); // static tiles
    for _ in 0..max_tiles {
        info.u32(0); // tile events
    }
    info.extend(std::iter::repeat(0).take(max_tiles)); // flipped
    info.extend(std::iter::repeat(0).take(max_tiles)); // types
    info.extend(std::iter::repeat(0).take(max_tiles)); // x mask (unused)
    assert!(l.anims.len() <= max_anims);
    for k in 0..max_anims {
        let fr = l.anims.get(k).map(|v| v.as_slice()).unwrap_or(&[]);
        info.u16(0); // delay
        info.u16(0); // delay jitter
        info.u16(0); // reverse delay
        info.u8(0); // ping-pong
        info.u8(0); // speed
        info.u8(fr.len() as u8);
        for j in 0..64 {
            info.u16(fr.get(j).copied().unwrap_or(0));
        }
    }
    if !l.tsf {
        info.extend(std::iter::repeat(0).take(512)); // trailing field (present in v1.23 files)
    }
    let n = info.len() as u32;
    info[size_at..size_at + 4].copy_from_slice(&n.to_le_bytes());

    let s = &l.layers[3];
    let mut ev = Vec::new();
    for &e in &l.events {
        ev.u32(e);
    }
    assert_eq!(l.events.len(), s.width * s.height);

    // dictionary of 4-tile words; word 0 = four empty tiles
    let mut dict: Vec<[u16; 4]> = vec![[0; 4]];
    let mut index = std::collections::HashMap::new();
    index.insert([0u16; 4], 0u16);
    let mut map = Vec::new();
    for ly in l.layers.iter().filter(|l| l.used) {
        let rw = (ly.width + 3) & !3;
        for y in 0..ly.height {
            for x in (0..rw).step_by(4) {
                let mut w = [0u16; 4];
                for k in 0..4 {
                    if x + k < ly.width {
                        let t = ly.tiles[y * ly.width + x + k];
                        w[k] = if t & ANIM_TILE != 0 {
                            (statics + (t & !ANIM_TILE) as usize) as u16
                        } else {
                            t
                        };
                    }
                }
                let id = *index.entry(w).or_insert_with(|| {
                    dict.push(w);
                    (dict.len() - 1) as u16
                });
                map.u16(id);
            }
        }
    }
    assert!(dict.len() <= 65535, "too many tile words");
    let mut dw = Vec::new();
    for w in &dict {
        for &t in w {
            dw.u16(t);
        }
    }
    let mut h = Vec::new();
    h.extend_from_slice(b"LEVL");
    h.extend_from_slice(&[0x00, 0xBA, 0xBE]); // no password
    h.u8(0); // not hidden
    h.str(&l.title, 32);
    h.u16(if l.tsf { 0x203 } else { 0x202 });
    h.u32(0);
    h.u32(0);
    pack(
        h,
        [info, ev, dw, map],
        4 + 3 + 1 + 32 + 2,
        4 + 3 + 1 + 32 + 2 + 4,
    )
}

/// JJ2 event word: type in the low byte, difficulty (bits 8-9), params
/// from bit 12
pub fn event(kind: u8, params: u32) -> u32 {
    kind as u32 | params << 12
}

/// One animation frame in JJ2 palette indices (0 = transparent); hot =
/// offset of the image's top-left from the object's position
#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub hot: (i16, i16),
    pub px: Vec<u8>,
}

#[derive(Clone)]
pub struct Anim {
    pub fps: u16,
    pub frames: Vec<Frame>,
}

/// A frame image: u16 width, u16 height, then per row codes 0..7Fh skip
/// n pixels, 81h..FFh copy n-80h bytes, 80h end of row
fn frame_image(f: &Frame) -> Vec<u8> {
    let mut o = Vec::new();
    o.extend((f.w as u16).to_le_bytes());
    o.extend((f.h as u16).to_le_bytes());
    for y in 0..f.h {
        let row = &f.px[y * f.w..(y + 1) * f.w];
        let end = row.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
        let mut x = 0;
        while x < end {
            let mut n = 0;
            while x + n < end && row[x + n] == 0 && n < 0x7F {
                n += 1;
            }
            if n > 0 {
                o.push(n as u8);
                x += n;
                continue;
            }
            while x + n < end && row[x + n] != 0 && n < 0x7F {
                n += 1;
            }
            o.push(0x80 | n as u8);
            o.extend(&row[x..x + n]);
            x += n;
        }
        o.push(0x80);
    }
    o
}

/// A .j2a animation library (Anims.j2a's format): "ALIB", 00BABE00h,
/// header size, version 0200h / 1808h, file size, CRC32 of the sets, set
/// count and offsets; each set "ANIM", animation count, sample count, frame
/// count, prior sample count and four zlib blocks (animation info 8 bytes
/// each, frame info 24 bytes each, images with 1-bit masks, samples)
pub fn anim_lib(sets: &[Vec<Anim>]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut offsets = Vec::new();
    let head = 28 + 4 * sets.len();
    for set in sets {
        offsets.push((head + body.len()) as u32);
        let (mut info, mut frames, mut images) = (Vec::new(), Vec::new(), Vec::new());
        let mut nframes = 0u16;
        for a in set {
            info.extend((a.frames.len() as u16).to_le_bytes());
            info.extend(a.fps.to_le_bytes());
            info.extend(0u32.to_le_bytes());
            for f in &a.frames {
                nframes += 1;
                while images.len() % 8 != 0 {
                    images.push(0);
                }
                let at = images.len() as u32;
                images.extend(frame_image(f));
                let mask_at = images.len() as u32;
                let mut bit = 0;
                for &c in &f.px {
                    if bit % 8 == 0 {
                        images.push(0);
                    }
                    if c != 0 {
                        *images.last_mut().unwrap() |= 0x80 >> (bit % 8);
                    }
                    bit += 1;
                }
                for v in [f.w as i16, f.h as i16, 0, 0, f.hot.0, f.hot.1, 0, 0] {
                    frames.extend(v.to_le_bytes());
                }
                frames.extend(at.to_le_bytes());
                frames.extend(mask_at.to_le_bytes());
            }
        }
        let blocks = [info, frames, images, Vec::new()];
        body.extend(b"ANIM");
        body.push(set.len() as u8);
        body.push(0);
        body.extend(nframes.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        let zs: Vec<Vec<u8>> = blocks.iter().map(|b| z(b)).collect();
        for (zb, b) in zs.iter().zip(&blocks) {
            body.extend((zb.len() as u32).to_le_bytes());
            body.extend((b.len() as u32).to_le_bytes());
        }
        for zb in zs {
            body.extend(zb);
        }
    }
    let mut o = Vec::new();
    o.extend(b"ALIB");
    o.extend(0x00BE_BA00u32.to_le_bytes());
    o.extend((head as u32).to_le_bytes());
    o.extend(0x1808_0200u32.to_le_bytes());
    o.extend(((head + body.len()) as u32).to_le_bytes());
    o.extend(crc32fast::hash(&body).to_le_bytes());
    o.extend((sets.len() as u32).to_le_bytes());
    for x in offsets {
        o.extend(x.to_le_bytes());
    }
    o.extend(body);
    o
}

/// An episode picture: palette indices into JJ2's menu palette (what JJ2 and every Resurrection read)
/// and the same picture in true colour (RGB, for Extended's trailer)
pub struct EpisodePicture {
    pub width: u32,
    pub height: u32,
    pub menu_indices: Vec<u8>,
    pub rgb: Vec<u8>,
}

/// The trailer after a .j2e's last block that Extended reads (stock JJ2 and Resurrection stop before
/// it): magic, u16 width, u16 height, i32 size, zlib(RGB)
pub const EPISODE_RGB_MAGIC: &[u8; 8] = b"J2XRGB01";

/// A .j2e (JJ2.EXE's episode file): 204-byte header after its own size word (position, flags 1 =
/// registered, name 64, previous 32, next 32, first level 32, picture and title sizes), the background
/// picture, the title in light and dark (none here: Resurrection then writes the name in its own font)
pub fn episode(
    name: &str,
    position: u32,
    first: &str,
    picture: Option<&EpisodePicture>,
) -> Vec<u8> {
    let mut d = Vec::new();
    let put = |d: &mut Vec<u8>, s: &str, n: usize| {
        for i in 0..n {
            d.push(if i < s.len() && i < n - 1 {
                s.as_bytes()[i]
            } else {
                0
            });
        }
    };
    d.extend(204i32.to_le_bytes());
    d.extend(position.to_le_bytes());
    d.extend(1u32.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    put(&mut d, name, 64);
    put(&mut d, "", 32);
    put(&mut d, "", 32);
    put(&mut d, first, 32);
    let (w, h) = picture.map_or((0, 0), |p| (p.width, p.height));
    for v in [w, h, 0, 0, 0, 0, 0, 0] {
        d.extend(v.to_le_bytes());
    }
    let block = |d: &mut Vec<u8>, data: &[u8]| {
        let c = z(data);
        d.extend((c.len() as i32).to_le_bytes());
        d.extend(c);
    };
    block(&mut d, picture.map_or(&[][..], |p| &p.menu_indices));
    block(&mut d, &[]);
    block(&mut d, &[]);
    if let Some(p) = picture {
        d.extend(EPISODE_RGB_MAGIC);
        d.extend((p.width as u16).to_le_bytes());
        d.extend((p.height as u16).to_le_bytes());
        block(&mut d, &p.rgb);
    }
    d
}
