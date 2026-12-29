//! Jazz Jackrabbit 1 (v1.3 / Holiday Hare) data files, as the game's own
//! loaders read them (see the jazz14Sdl decompile: seg1:1370 LoadLevel,
//! seg1:19C9 LoadTileset, seg6:225B the RLE block reader).

use std::path::Path;

/// A file being read front to back.
pub struct Reader<'a> {
    pub d: &'a [u8],
    pub p: usize,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Reader { d, p: 0 }
    }
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self
            .d
            .get(self.p..self.p + n)
            .ok_or_else(|| format!("unexpected end of file at {:#x} (+{n})", self.p))?;
        self.p += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, String> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    /// seg6:225B: a word length, that many packed bytes; codes 0 = end,
    /// 80h+n = n copies of the next byte (80h: end), 1..7Fh = n literals;
    /// the end still copies one more byte
    pub fn rle(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u16()? as usize;
        let src = self.bytes(n)?;
        let mut out = Vec::new();
        let mut i = 0;
        let get = |i: &mut usize| {
            let v = src.get(*i).copied().unwrap_or(0);
            *i += 1;
            v
        };
        loop {
            let c = get(&mut i);
            if c == 0 {
                break;
            }
            if c & 0x80 != 0 {
                let v = get(&mut i);
                if c == 0x80 {
                    break;
                }
                out.extend(std::iter::repeat(v).take((c & 0x7F) as usize));
            } else {
                for _ in 0..c {
                    out.push(get(&mut i));
                }
            }
        }
        out.push(get(&mut i));
        Ok(out)
    }
    /// seg6:2222: skip a length-prefixed block
    pub fn skip_block(&mut self) -> Result<(), String> {
        let n = self.u16()? as usize;
        self.bytes(n).map(|_| ())
    }
}

fn fit(mut v: Vec<u8>, n: usize) -> Vec<u8> {
    v.resize(n, 0);
    v
}

pub const MAP_W: usize = 256;
pub const MAP_H: usize = 64;

/// Event template (32 bytes at C54Ch + 32e): +0 difficulty rule, +4
/// behaviour kind, +9 hit points, +0Ah class (what touching does: the
/// ApplyPickup jump table), +0Bh score, +16h/+17h parameters
#[derive(Clone, Copy, Default, Debug)]
pub struct Template {
    pub raw: [u8; 32],
}

impl Template {
    pub fn rule(&self) -> u8 {
        self.raw[0]
    }
    pub fn kind(&self) -> u8 {
        self.raw[4]
    }
    pub fn hp(&self) -> i8 {
        self.raw[9] as i8
    }
    pub fn class(&self) -> u8 {
        self.raw[0x0A]
    }
    pub fn p16(&self) -> u8 {
        self.raw[0x16]
    }
    pub fn p17(&self) -> u8 {
        self.raw[0x17]
    }
}

pub struct Level {
    pub world: u16,
    pub level: u16,
    /// column-major cells: low byte tile, bits 8..14 event, bit 15 flag
    pub map: Vec<u16>,
    pub tile_flags: Vec<u8>,
    /// 8 bytes per tile: byte (y >> 2), bit (x >> 2) set = solid 4x4 block
    pub masks: Vec<u8>,
    pub templates: Vec<Template>,
    /// 32 weapon records, 14h bytes each (DE4Ch): per projectile k = 0..3
    /// sprite +k, x speed +4+k, y speed +8+k, class bits +0Ch+k (fixed up
    /// at load); mode +12h, sound +13h (seg9:0D72); effect animation +10h
    /// and sound slot +11h (seg9:1442)
    pub weapons: Vec<u8>,
    /// the player's animations (E2ACh, 4 sets of 58h bytes: the plain one, then the ones level kinds 22..25
    /// copy to E254h): logical pose n (seg5's PlayLevel) shows animation set[2n]
    pub players: Vec<u8>,
    /// 128 animations, 64 bytes each (far 78DCh): +2 linked part (next
    /// animation, 0 none), +3/+4 its signed x/y offset, +5 base height,
    /// +6 frame count (at most 13h), +7.. sprite per frame, +1Ah.. and
    /// +2Dh.. signed x/y offset of each frame's top-left from the origin
    /// (the sprite file's per-sprite offsets are added at load, seg1:1F7F)
    pub anims: Vec<u8>,
    /// 16 movement paths, 200h bytes each (A536h): word length, then
    /// (dy, dx) signed byte pairs (as a word: dx high, dy low), used from
    /// index 2 (behaviour 6 and the other path followers)
    pub paths: Vec<u8>,
    /// cut scene / text names (E5D2, E5E0, E5FC)
    pub texts: [String; 3],
    pub start_x: u16,
    pub start_y: u16,
    pub next_world: u8,
    pub next_level: u8,
    /// E428: level type (0 plain, 2 sky gradient, 3..7/0Bh water)
    pub level_type: u8,
    pub water_level: u16,
    /// the header's 19h bytes from E428h (DS:E428 .. E20Eh, seg1 level init)
    pub misc: Vec<u8>,
    /// the 32 sound slots (DS:E4B2 names, DS:DD6C playback rates in Hz):
    /// PlaySound(n) plays slot n
    pub sounds: Vec<(String, u16)>,
    /// the block set extension (E646)
    pub blocks: String,
    pub music: String,
    pub time: [u16; 3],
}

fn pstr(b: &[u8]) -> String {
    let n = (b.first().copied().unwrap_or(0) as usize).min(b.len().saturating_sub(1));
    b[1..1 + n].iter().map(|&c| c as char).collect()
}

impl Level {
    pub fn cell(&self, x: usize, y: usize) -> u16 {
        self.map[x * MAP_H + y]
    }

    pub fn load(path: &Path) -> Result<Level, String> {
        let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap().to_string_lossy().to_uppercase();
        let (level, world) =
            parse_name(&name, "LEVEL").ok_or_else(|| format!("{name}: not LEVELn.www"))?;
        let mut r = Reader::new(&d);
        r.p = 0x13;
        let _sig = r.bytes(0x14)?;
        let map = fit(r.rle()?, 0x8000);
        let tile_flags = fit(r.rle()?, 0x100);
        let masks = fit(r.rle()?, 0x800);
        let paths = fit(r.rle()?, 0x2000);
        let tdata = fit(r.rle()?, 0xFE0);
        r.skip_block()?;
        let anims = fit(r.rle()?, 0x2000);
        r.skip_block()?;
        r.p += 0x24 + 0x6C + 9;
        let dd6c = r.bytes(0x40)?.to_vec();
        let e4b2 = r.bytes(0x120)?.to_vec();
        let mut texts: [String; 3] = Default::default();
        for t in texts.iter_mut() {
            *t = pstr(r.bytes(0x0D)?);
        }
        r.p += 0x27;
        let p = r.bytes(0x0F)?.to_vec();
        let w16 = |o: usize| u16::from_le_bytes([p[o], p[o + 1]]);
        let players = fit(r.rle()?, 0x160);
        let _sky = r.bytes(4)?;
        let mut weapons = fit(r.rle()?, 0x280);
        // seg1:1370: the sprite-flag bytes +0Ch..+0Fh of each record become
        // class bits ((v & 3) << 6), except 4 (spawn an actor)
        for w in weapons.chunks_mut(0x14) {
            for v in &mut w[0x0C..0x10] {
                if *v != 4 {
                    *v = (*v & 3) << 6;
                }
            }
        }
        r.skip_block()?;
        let misc = r.bytes(0x19)?.to_vec();
        let _e47e = r.rle()?;
        let tail = r.bytes(0x13)?.to_vec();
        let t16 = |o: usize| u16::from_le_bytes([tail[o], tail[o + 1]]);
        let stamp = t16(3) ^ 0x4D2;
        if stamp & 0xFF != level || stamp >> 8 != world {
            return Err(format!("{name}: level stamp {stamp:#x} does not match"));
        }
        let mut templates = vec![Template::default(); 128];
        for (i, c) in tdata.chunks(32).enumerate() {
            templates[i].raw.copy_from_slice(c);
        }
        // level init (seg1 sprite setup): the empty frames (FFh) of both
        // animations of a class 1Dh, behaviour 1Ah template become sprite
        // FEh, the invisible 8 x 20h box (A19Ch / A2C2h)
        let mut anims = anims;
        for t in &templates[1..0x7F] {
            if t.kind() == 0x1A && t.class() == 0x1D {
                for f in [5, 6] {
                    let q = (t.raw[f] as usize) << 6;
                    for j in 0..=0x12 {
                        if anims.get(q + 7 + j) == Some(&0xFF) {
                            anims[q + 7 + j] = 0xFE;
                        }
                    }
                }
            }
        }
        // level init (seg5, the animation table as loaded): a base height
        // (+5) of 0 becomes 1Fh, frame counts (+6) above 13h are cut to
        // 13h, a +2 above 7Fh becomes 0. Spawn heights depend on +5 (a
        // bridge with 0 hung 31 pixels below its posts).
        for q in (0..anims.len().min(0x2000)).step_by(64) {
            if anims[q + 5] == 0 {
                anims[q + 5] = 0x1F;
            }
            if anims[q + 6] > 0x13 {
                anims[q + 6] = 0x13;
            }
            if anims[q + 2] > 0x7F {
                anims[q + 2] = 0;
            }
        }
        let tm = |o: usize| {
            let v = t16(o);
            if (v as i16) < 0 {
                100
            } else {
                v
            }
        };
        Ok(Level {
            world,
            level,
            map: map
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect(),
            tile_flags,
            masks,
            templates,
            weapons,
            players,
            anims,
            paths,
            texts,
            start_x: w16(0),
            start_y: w16(2),
            next_world: p[4],
            next_level: p[5],
            level_type: misc[0],
            misc: misc.clone(),
            water_level: w16(10),
            sounds: (0..32)
                .map(|i| {
                    (
                        pstr(&e4b2[i * 9..i * 9 + 9]),
                        u16::from_le_bytes([dd6c[i * 2], dd6c[i * 2 + 1]]),
                    )
                })
                .collect(),
            blocks: pstr(&tail[13..19]),
            music: String::new(),
            time: [tm(5), tm(7), tm(9)],
        })
    }
}

/// "LEVEL3.012" -> (3, 12)
pub fn parse_name(name: &str, stem: &str) -> Option<(u16, u16)> {
    let rest = name.strip_prefix(stem)?;
    let (a, b) = rest.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// BLOCKS.nnn: three palettes, then up to four groups of 60 tiles
pub struct Blocks {
    /// 6-bit VGA palette (the level's main one)
    pub palette: Vec<u8>,
    /// the sky gradient: palette 1 then palette 3, 512 entries, as level
    /// setup leaves them (seg1:2F79): each one's last entry (a marker
    /// colour in the files) becomes the other's first. The sky reads on
    /// past palette 1 into palette 3 and then a copy of palette 1.
    pub palette1: Vec<u8>,
    /// 1024 bytes each, 32x32 row-major, as stored (FFh transparent, 7Fh
    /// the row's sky shade)
    pub tiles: Vec<Vec<u8>>,
}

impl Blocks {
    pub fn load(path: &Path) -> Result<Blocks, String> {
        let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut r = Reader::new(&d);
        let palette = fit(r.rle()?, 0x300);
        let mut palette1 = fit(r.rle()?, 0x300);
        let mut p3 = fit(r.rle()?, 0x300);
        let (first1, first3) = (palette1[0..3].to_vec(), p3[0..3].to_vec());
        palette1[0x2FD..0x300].copy_from_slice(&first3);
        p3[0x2FD..0x300].copy_from_slice(&first1);
        palette1.extend_from_slice(&p3);
        let mut tiles = Vec::new();
        for _ in 0..4 {
            if r.p + 2 > d.len() {
                break;
            }
            let marker = r.bytes(2)?;
            if marker != b"ok" && marker != b"OK" {
                // the game compares with a 2-character literal; anything
                // else ends the set here
                if tiles.is_empty() {
                    return Err(format!(
                        "{}: unknown group marker {:?}",
                        path.display(),
                        marker
                    ));
                }
                break;
            }
            for _ in 0..60 {
                tiles.push(fit(r.rle()?, 0x400));
            }
        }
        Ok(Blocks {
            palette,
            palette1,
            tiles,
        })
    }
}

/// One sprite in JJ1 palette indices: None = transparent
pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Option<u8>>,
}

/// The level's sprite table (seg1:01BA LoadSprites): MAINCHAR.000 (the
/// common sprites) then SPRITES.<world> over it. Per file: u16 count;
/// SPRITES files then hold count x-offsets and count y-offsets (bytes;
/// both FFh = the slot is not used by the level). Per sprite: u16 width in
/// 4-pixel columns (FFFFh: none), height, n6, n12, n10, then
/// n10 = FFFFh: 4 mode-X planes of n6 = w*h bytes (FEh transparent);
/// else: n12 bytes (the VRAM mask, unused here), n6 = w*(h+1) plane-mask
/// bytes (bit p: pixel 4x+p present), and 4 planes of n10 bytes holding
/// one byte per non-zero mask byte in raster order (the latch copy).
pub struct Sprites {
    pub sprites: Vec<Option<Sprite>>,
    pub dx: Vec<u8>,
    pub dy: Vec<u8>,
}

fn read_sprites(
    d: &[u8],
    header: bool,
    into: &mut Vec<Option<Sprite>>,
    keep: &dyn Fn(usize) -> bool,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut r = Reader::new(d);
    let n = r.u16()? as usize;
    let (mut dx, mut dy) = (Vec::new(), Vec::new());
    if header {
        dx = r.bytes(n)?.to_vec();
        dy = r.bytes(n)?.to_vec();
    }
    if into.len() < n {
        into.resize_with(n, || None);
    }
    for i in 0..n {
        if r.p >= d.len() {
            break;
        }
        let w = r.u16()?;
        if w == 0xFFFF {
            continue;
        }
        let (w, h) = (w as usize, r.u16()? as usize);
        let (n6, n12, n10) = (r.u16()? as usize, r.u16()? as usize, r.u16()?);
        let mut px = vec![None; 4 * w * h];
        if n10 == 0xFFFF {
            let planes = r.bytes(4 * n6)?;
            for p in 0..4 {
                for y in 0..h {
                    for x in 0..w {
                        let v = planes[p * n6 + y * w + x];
                        if v != 0xFE {
                            px[y * 4 * w + 4 * x + p] = Some(v);
                        }
                    }
                }
            }
        } else if n10 == 0 {
            return Err(format!("sprite {i}: unknown stored kind (n10 = 0)"));
        } else {
            r.bytes(n12)?;
            let mask = r.bytes(n6)?;
            let planes = r.bytes(4 * n10 as usize)?;
            let mut k = 0;
            for y in 0..h {
                for x in 0..w {
                    let v = mask[y * w + x];
                    if v == 0 {
                        continue;
                    }
                    for p in 0..4 {
                        if v >> p & 1 != 0 {
                            px[y * 4 * w + 4 * x + p] = Some(planes[p * n10 as usize + k]);
                        }
                    }
                    k += 1;
                }
            }
        }
        if keep(i) {
            into[i] = Some(Sprite { w: 4 * w, h, px });
        }
    }
    Ok((dx, dy))
}

impl Sprites {
    pub fn load(level_file: &Path, common: Option<&Path>) -> Result<Sprites, String> {
        let d = std::fs::read(level_file).map_err(|e| format!("{}: {e}", level_file.display()))?;
        let mut sprites = Vec::new();
        // the level header decides which common slots are used
        let mut r = Reader::new(&d);
        let n = r.u16()? as usize;
        let dx = r.bytes(n)?.to_vec();
        let dy = r.bytes(n)?.to_vec();
        if let Some(c) = common {
            let cd = std::fs::read(c).map_err(|e| format!("{}: {e}", c.display()))?;
            read_sprites(&cd, false, &mut sprites, &|i| {
                !(dx.get(i) == Some(&0xFF) && dy.get(i) == Some(&0xFF))
            })?;
        }
        read_sprites(&d, true, &mut sprites, &|_| true)?;
        Ok(Sprites { sprites, dx, dy })
    }
}

/// Sample `name` of episode `e`'s sound file (seg6:2F30 OpenSample):
/// "SOUNDS.00" + the episode digit (E1D8h), its directory at the offset in
/// the last 4 bytes, 18-byte entries (name[12], offset i32, size u16) found
/// by the upper-cased name (seg6:2D5F); a negative offset is in SOUNDS.000.
/// The data is signed 8-bit PCM, played whole by the game; the 80-byte
/// header some samples carry (01h, name, size dword at +10h) is dropped.
pub fn sound(
    dir: &Path,
    e: u16,
    name: &str,
    find: impl Fn(&Path, &str) -> Option<std::path::PathBuf>,
) -> Option<Vec<i8>> {
    let d = std::fs::read(find(dir, &format!("SOUNDS.00{e}"))?).ok()?;
    if d.len() < 4 {
        return None;
    }
    let up = name.to_ascii_uppercase();
    let key = &up.as_bytes()[..up.len().min(12)];
    let dir_at = u32::from_le_bytes(d[d.len() - 4..].try_into().ok()?) as usize;
    let mut p = dir_at;
    while p + 18 <= d.len() - 4 {
        let nm = &d[p..p + 12];
        let n = nm.iter().position(|&c| c == 0).unwrap_or(12);
        if &nm[..n] == key {
            let off = i32::from_le_bytes(d[p + 12..p + 16].try_into().ok()?);
            let size = u16::from_le_bytes([d[p + 16], d[p + 17]]) as usize;
            let (src, off) = if off < 0 {
                (
                    std::fs::read(find(dir, "SOUNDS.000")?).ok()?,
                    (-off) as usize,
                )
            } else {
                (d.clone(), off as usize)
            };
            if off == 0 || off + size > src.len() {
                return None;
            }
            let mut s = &src[off..off + size];
            if s.len() > 80
                && s[0] == 1
                && u32::from_le_bytes(s[0x10..0x14].try_into().ok()?) as usize == s.len() - 80
            {
                s = &s[80..];
            }
            return Some(s.iter().map(|&b| b as i8).collect());
        }
        p += 18;
    }
    None
}

/// 8-bit mono WAV of signed PCM at `rate` Hz
pub fn wav(pcm: &[i8], rate: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(44 + pcm.len());
    let n = pcm.len() as u32;
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + n + (n & 1)).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&8u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&n.to_le_bytes());
    v.extend(pcm.iter().map(|&s| (s as u8) ^ 0x80));
    if n & 1 == 1 {
        v.push(0);
    }
    v
}

/// The episode names in JAZZ.EXE (the menu's table at DS:0070, Pascal strings 15h apart: TURTLE TERROR ..
/// HOLIDAY HARE, BONUS LEVELS), found by its first entry
pub fn episode_names(
    dir: &Path,
    find: impl Fn(&Path, &str) -> Option<std::path::PathBuf>,
) -> Option<Vec<String>> {
    let d = std::fs::read(find(dir, "JAZZ.EXE")?).ok()?;
    let first = b"\x0dTURTLE TERROR";
    let at = d.windows(first.len()).position(|w| w == first)?;
    (0..11)
        .map(|i| {
            let p = at + i * 0x15;
            let n = *d.get(p)? as usize;
            if n > 0x14 {
                return None;
            }
            Some(String::from_utf8_lossy(d.get(p + 1..p + 1 + n)?).into_owned())
        })
        .collect()
}

/// The episode pictures of MENU.000 as the episode menu (seg2:6B36) reads them: past three title screens
/// (8 blocks), the menu palette (300h bytes, 6-bit) and 11 pictures of 134x108 (3888h bytes), one per
/// entry of the episode list
pub struct EpisodePictures {
    pub palette: [[u8; 3]; 256],
    pub pictures: Vec<Vec<u8>>,
}
pub const EPISODE_PIC_W: usize = 134;
pub const EPISODE_PIC_H: usize = 108;

impl EpisodePictures {
    pub fn load(
        dir: &Path,
        find: impl Fn(&Path, &str) -> Option<std::path::PathBuf>,
    ) -> Result<Self, String> {
        let path = find(dir, "MENU.000").ok_or("no MENU.000")?;
        let d = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut r = Reader::new(&d);
        for _ in 0..8 {
            r.skip_block()?;
        }
        let p = fit(r.rle()?, 0x300);
        let mut palette = [[0u8; 3]; 256];
        for (i, c) in palette.iter_mut().enumerate() {
            for k in 0..3 {
                let v = p[i * 3 + k] & 0x3F;
                c[k] = (v << 2) | (v >> 4);
            }
        }
        let pictures = (0..11)
            .map(|_| r.rle().map(|v| fit(v, EPISODE_PIC_W * EPISODE_PIC_H)))
            .collect::<Result<_, _>>()?;
        Ok(EpisodePictures { palette, pictures })
    }
}

/// PLANET.<world>: a word, then the planet's name as a Pascal string (what "now approaching" and the
/// loading title show)
pub fn planet_name(
    dir: &Path,
    world: u16,
    find: impl Fn(&Path, &str) -> Option<std::path::PathBuf>,
) -> Option<String> {
    let d = std::fs::read(find(dir, &format!("PLANET.{world:03}"))?).ok()?;
    let n = *d.get(2)? as usize;
    let s = String::from_utf8_lossy(d.get(3..3 + n)?).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// "TURTLE TERROR" -> "Turtle Terror"
pub fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| {
                    f.to_uppercase()
                        .chain(c.flat_map(|x| x.to_lowercase()))
                        .collect::<String>()
                })
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
