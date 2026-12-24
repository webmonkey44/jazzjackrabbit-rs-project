//! The animation sets, animations and frames scripts see (`Scripting::AnimTable` in the C++). JJ2 keeps every
//! animation in one array and every frame in another: a set is the number of its first animation, an animation
//! the number of its first frame. As in JJ2+, a set takes its place at the end of both arrays when it is loaded
//! and is 0 until then; the ones of the game's own files are loaded once a script asks for them.

use std::collections::HashMap;
use std::rc::Rc;

use super::j2a;

pub const MAX_SETS: u32 = 512;
/// First set kept in `plus.j2a`
pub const FIRST_PLUS_SET: u32 = 128;
/// `ANIM::CUSTOM[0]`
pub const FIRST_CUSTOM_SET: u32 = 142;
/// The `fileSetID` that stands for the set itself
pub const OWN_SET: u32 = 2048;
const FONT_SET: u32 = 46;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anim {
    pub frame_count: u16,
    pub fps: i16,
    pub first_frame: u32,
}

#[derive(Clone, Debug, Default)]
enum Picture {
    #[default]
    Empty,
    /// the set's image block and where in it
    Packed(Rc<Vec<u8>>, i32),
    Pixels(Rc<Vec<u8>>),
}

/// A frame: its size and spots, and the picture
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub m: j2a::Frame,
    pub transparent: bool,
    picture: Picture,
    /// changes with the picture (a number no other picture has)
    pub version: u32,
}

/// Reads a file a script names
pub type Reader<'a> = &'a dyn Fn(&str) -> Option<Rc<Vec<u8>>>;

#[derive(Debug)]
pub struct AnimTable {
    sets: HashMap<u32, u32>,
    pub anims: Vec<Anim>,
    pub frames: Vec<Frame>,
    versions: u32,
}

pub fn flipped_x(direction: i32) -> bool {
    direction < 0
}

pub fn flipped_y(direction: i32) -> bool {
    (64..=127).contains(&direction) || direction < -64
}

impl AnimTable {
    /// With the font first, as JJ2 has it
    pub fn new(read: Reader) -> AnimTable {
        // number 0 is nothing: an animation of one empty frame
        let mut t = AnimTable { sets: HashMap::new(), anims: vec![Anim { frame_count: 1, ..Anim::default() }], frames: vec![Frame::default()], versions: 0 };
        t.load(FONT_SET, OWN_SET, "", -1, -1, read);
        // Extended: and the players' sets always (JJ2 has every set, in this order), so jjPLAYER::curAnim never
        // depends on when a set was first asked for
        for set in [47, 55, 61, 89] {
            t.load(set, OWN_SET, "", -1, -1, read);
        }
        t
    }

    /// The first animation of a set (a set of the game is loaded first), 0 if it is not loaded
    pub fn first_anim(&mut self, set: u32, read: Reader) -> u32 {
        if set >= MAX_SETS {
            return 0;
        }
        if set < FIRST_CUSTOM_SET && !self.sets.contains_key(&set) {
            self.load(set, OWN_SET, "", -1, -1, read);
        }
        self.sets.get(&set).copied().unwrap_or(0)
    }

    pub fn set_first_anim(&mut self, set: u32, first: u32) {
        if set < MAX_SETS {
            self.sets.insert(set, first);
        }
    }

    pub fn anim(&self, i: u32) -> Anim {
        self.anims.get(i as usize).copied().unwrap_or_default()
    }

    /// The frame number (`curFrame`) of a frame of an animation
    pub fn cur_frame(&self, anim: u32, frame: u32) -> u32 {
        let a = self.anim(anim);
        if a.frame_count == 0 { 0 } else { a.first_frame.wrapping_add(frame % a.frame_count as u32) }
    }

    fn put_anim(&mut self, i: u32, a: Anim) {
        if i as usize >= self.anims.len() {
            self.anims.resize(i as usize + 1, Anim::default());
        }
        self.anims[i as usize] = a;
    }

    fn put_frame(&mut self, i: u32, mut f: Frame) {
        if i as usize >= self.frames.len() {
            self.frames.resize(i as usize + 1, Frame::default());
        }
        self.versions += 1;
        f.version = self.versions;
        self.frames[i as usize] = f;
    }

    /// Where a new set goes; `None` if that leaves a gap
    fn place(&self, anim: i32, frame: i32) -> Option<(u32, u32)> {
        let a = if anim >= 0 { anim as usize } else { self.anims.len() };
        let f = if frame >= 0 { frame as usize } else { self.frames.len() };
        (a <= self.anims.len() && f <= self.frames.len()).then_some((a as u32, f as u32))
    }

    /// `jjANIMSET::load(fileSetID, filename, firstAnimToOverwrite, firstFrameToOverwrite)`
    pub fn load(&mut self, set: u32, file_set: u32, name: &str, at_anim: i32, at_frame: i32, read: Reader) -> bool {
        if set >= MAX_SETS {
            return false;
        }
        self.sets.entry(set).or_insert(0);
        let mut file_set = if file_set == OWN_SET { set } else { file_set };
        let name = match name {
            "" if file_set >= FIRST_PLUS_SET => {
                file_set -= FIRST_PLUS_SET;
                "plus.j2a"
            }
            "" => "Anims.j2a",
            n => n,
        };
        let Some(data) = read(name) else { return false };
        let Some(j2a::SetBlocks { anim_count, frame_count, mut info, mut frames, images }) = j2a::open_set(&data, file_set) else { return false };
        let Some((mut anim, mut frame)) = self.place(at_anim, at_frame) else { return false };
        self.sets.insert(set, anim);
        let images = Rc::new(images);
        let mut left = frame_count;
        for _ in 0..anim_count {
            let a = Anim { frame_count: info.u16(), fps: info.i16(), first_frame: frame };
            info.discard(4);
            self.put_anim(anim, a);
            anim += 1;
            for _ in 0..(a.frame_count as i32).min(left) {
                left -= 1;
                let mut m = j2a::Frame { width: frames.i16(), height: frames.i16(), ..j2a::Frame::default() };
                m.coldspot = (frames.i16(), frames.i16());
                m.hotspot = (frames.i16(), frames.i16());
                m.gunspot = (frames.i16(), frames.i16());
                let addr = frames.i32();
                frames.i32();
                if m.width < 0 || m.height < 0 || m.width > 1024 || m.height > 1024 {
                    m.width = 0;
                    m.height = 0;
                }
                // the header's first number has the translucency in its top bit
                let head = usize::try_from(addr).ok().and_then(|p| images.get(p..p + 2)).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                let transparent = m.width > 0 && m.height > 0 && head & 0x8000 != 0;
                self.put_frame(frame, Frame { m, transparent, picture: Picture::Packed(images.clone(), addr), version: 0 });
                frame += 1;
            }
        }
        true
    }

    /// `jjANIMSET::allocate(frameCounts)`
    pub fn allocate(&mut self, set: u32, counts: &[u32]) {
        let total = counts.iter().fold(self.frames.len() as u64, |t, n| t + *n as u64);
        if set >= MAX_SETS || total > 1_000_000 {
            return;
        }
        self.sets.insert(set, self.anims.len() as u32);
        for n in counts {
            self.anims.push(Anim { frame_count: *n as u16, fps: 10, first_frame: self.frames.len() as u32 });
            self.frames.resize(self.frames.len() + *n as usize, Frame::default());
        }
    }

    /// `jjANIMSET::load(spriteSheet, ...)`: a grid of cells, each row an animation. `cell`, `gap`, `start`: x, y
    #[allow(clippy::too_many_arguments)]
    pub fn load_sheet(&mut self, set: u32, sheet: (i32, i32, &[u8]), cell: (i32, i32), gap: (i32, i32), start: (i32, i32), cold: &[i32], at_anim: i32, at_frame: i32) {
        let (width, height, px) = sheet;
        if set >= MAX_SETS || cell.0 <= 0 || cell.1 <= 0 || cell.0 > 1024 || cell.1 > 1024 || gap.0 < 0 || gap.1 < 0 || start.0 < 0 || start.1 < 0 {
            return;
        }
        let Some((mut anim, mut frame)) = self.place(at_anim, at_frame) else { return };
        self.sets.insert(set, anim);
        let at = |x: i32, y: i32| px[(y * width + x) as usize];
        let (mut y, mut row) = (start.1 as i64, 0);
        while y + cell.1 as i64 <= height as i64 {
            let mut a = Anim { frame_count: 0, fps: 10, first_frame: frame };
            let mut ground = 0;
            let mut x = start.0 as i64;
            while x + cell.0 as i64 <= width as i64 {
                let (cx, cy) = (x as i32, y as i32);
                // trimmed to its opaque pixels; an empty cell ends the animation
                let (mut l, mut t, mut r, mut b) = (cell.0, cell.1, -1, -1);
                for v in 0..cell.1 {
                    for u in 0..cell.0 {
                        if at(cx + u, cy + v) != 0 {
                            (l, r, t, b) = (l.min(u), r.max(u), t.min(v), b.max(v));
                        }
                    }
                }
                if r < 0 {
                    break;
                }
                let data = (t..=b).flat_map(|v| (l..=r).map(move |u| (u, v))).map(|(u, v)| at(cx + u, cy + v)).collect();
                if a.frame_count == 0 {
                    ground = b + 1 - cell.1 / 2 - cold.get(row).copied().unwrap_or(0);
                }
                let hot = ((l - cell.0 / 2) as i16, (t - cell.1 / 2) as i16);
                let m = j2a::Frame { width: (r - l + 1) as i16, height: (b - t + 1) as i16, coldspot: (hot.0, (hot.1 as i32 - ground) as i16), hotspot: hot, gunspot: hot };
                self.put_frame(frame, Frame { m, transparent: false, picture: Picture::Pixels(Rc::new(data)), version: 0 });
                frame += 1;
                a.frame_count += 1;
                x += cell.0 as i64 + gap.0 as i64;
            }
            self.put_anim(anim, a);
            anim += 1;
            row += 1;
            y += cell.1 as i64 + gap.1 as i64;
        }
    }

    /// `jjANIMATION::load()` from a file's frames (palette indices, 0: nothing), as JJ2+ 6.6d (st158, st159): each
    /// frame trimmed to its opaque pixels, its hot spot the given one plus where the trimmed picture starts, the gun
    /// spot the same, the cold spot under the hot spot (the first frame's at -height + offset, the others as far
    /// from their own hot spot); new frames at the end unless told where (an empty frame: one pixel of nothing)
    pub fn load_frames(&mut self, anim: u32, frames: &[(u32, u32, Vec<u8>)], hot: (i32, i32), cold_offset: i32, at_frame: i32, fps: i16) -> bool {
        let Some((_, mut frame)) = self.place(-1, at_frame) else { return false };
        if anim as usize >= self.anims.len() || frames.is_empty() || frames.len() > u16::MAX as usize {
            return false;
        }
        let first = frame;
        let mut dist = 0;
        for (k, (w, h, px)) in frames.iter().enumerate() {
            let (w, h) = (*w as i32, *h as i32);
            let (mut l, mut t, mut r, mut b) = (w, h, -1, -1);
            for y in 0..h {
                for x in 0..w {
                    if px[(y * w + x) as usize] != 0 {
                        (l, r, t, b) = (l.min(x), r.max(x), t.min(y), b.max(y));
                    }
                }
            }
            let (data, fw, fh) = if r < 0 {
                (l, t) = (0, 0);
                (vec![0], 1, 1)
            } else {
                ((t..=b).flat_map(|y| (l..=r).map(move |x| (x, y))).map(|(x, y)| px[(y * w + x) as usize]).collect(), r - l + 1, b - t + 1)
            };
            let hs = ((hot.0 + l) as i16, (hot.1 + t) as i16);
            if k == 0 {
                dist = -fh + cold_offset - hs.1 as i32;
            }
            let m = j2a::Frame { width: fw as i16, height: fh as i16, coldspot: (hs.0, (hs.1 as i32 + dist) as i16), hotspot: hs, gunspot: hs };
            self.put_frame(frame, Frame { m, transparent: false, picture: Picture::Pixels(Rc::new(data)), version: 0 });
            frame += 1;
        }
        self.put_anim(anim, Anim { frame_count: frames.len() as u16, fps, first_frame: first });
        true
    }

    /// An animation's frames as pictures of one size, each placed by its hot spot (JJ2+'s `jjANIMATION::save()`):
    /// the size, the pictures, the fps
    pub fn frames_for_save(&mut self, anim: u32) -> Option<(u32, u32, Vec<Vec<u8>>, i16)> {
        let a = self.anim(anim);
        if a.frame_count == 0 {
            return None;
        }
        let ids: Vec<u32> = (0..a.frame_count as u32).map(|k| a.first_frame.wrapping_add(k)).collect();
        let ms: Vec<j2a::Frame> = ids.iter().map(|&i| self.frames.get(i as usize).map(|f| f.m.clone()).unwrap_or_default()).collect();
        let minx = ms.iter().map(|m| m.hotspot.0 as i32).min()?;
        let miny = ms.iter().map(|m| m.hotspot.1 as i32).min()?;
        let w = ms.iter().map(|m| m.hotspot.0 as i32 - minx + m.width as i32).max()?;
        let h = ms.iter().map(|m| m.hotspot.1 as i32 - miny + m.height as i32).max()?;
        if w <= 0 || h <= 0 || !super::images::size_ok(w as u32, h as u32) {
            return None;
        }
        let mut out = Vec::new();
        for (k, &i) in ids.iter().enumerate() {
            let m = &ms[k];
            let px = self.pixels(i);
            let mut pic = vec![0u8; (w * h) as usize];
            let (ox, oy) = (m.hotspot.0 as i32 - minx, m.hotspot.1 as i32 - miny);
            for y in 0..m.height as i32 {
                for x in 0..m.width as i32 {
                    pic[((oy + y) * w + ox + x) as usize] = px.get((y * m.width as i32 + x) as usize).copied().unwrap_or(0);
                }
            }
            out.push(pic);
        }
        Some((w as u32, h as u32, out, a.fps))
    }

    /// `jjAnimFrames[to] = jjAnimFrames[from]`
    pub fn copy_frame(&mut self, to: u32, from: u32) {
        let f = self.frames.get(from as usize).cloned().unwrap_or_default();
        if (to as usize) < self.frames.len() {
            self.put_frame(to, f);
        }
    }

    /// `jjPIXELMAP::save(jjANIMFRAME@)`
    pub fn set_pixels(&mut self, frame: u32, width: u32, height: u32, px: Vec<u8>) -> bool {
        if width > 4096 || height > 4096 {
            return false;
        }
        let Some(mut f) = self.frames.get(frame as usize).cloned() else { return false };
        f.m.width = width as i16;
        f.m.height = height as i16;
        f.picture = Picture::Pixels(Rc::new(px));
        self.put_frame(frame, f);
        true
    }

    /// A frame's palette indices, row by row (0: nothing there)
    pub fn pixels(&mut self, frame: u32) -> Rc<Vec<u8>> {
        let Some(f) = self.frames.get_mut(frame as usize) else { return Rc::default() };
        let total = f.m.width as usize * f.m.height as usize;
        if let Picture::Packed(images, addr) = &f.picture {
            f.picture = Picture::Pixels(Rc::new(unpack(images, *addr, f.m.width as i32, total)));
        }
        match &f.picture {
            Picture::Pixels(p) if p.len() == total => p.clone(),
            _ => Rc::new(vec![0; total]),
        }
    }

    /// The width of frame `f` of the font starting at frame `font`
    pub fn width(&self, font: u32, f: u32) -> i32 {
        self.frames.get((font + f) as usize).map_or(1, |f| f.m.width as i32)
    }

    /// A frame to draw (nothing for one without a picture)
    pub fn picture(&mut self, frame: u32) -> Option<super::draw::Picture> {
        let m = self.frames.get(frame as usize)?.m;
        let (w, h) = (m.width as i32, m.height as i32);
        (w > 0 && h > 0).then(|| super::draw::Picture { w, h, hot: (m.hotspot.0 as i32, m.hotspot.1 as i32), px: self.pixels(frame) })
    }

    /// `jjANIMFRAME::doesCollide()`: each frame, where it is and which way it faces
    /// The frame `a` (frame, x, y, direction) against a box taken as solid throughout (`l, t, r, b`): the player's
    /// hitbox, as Resurrection draws the player from its own animations, not JJ2's frames
    pub fn collide_box(&mut self, a: (u32, i32, i32, i32), bx: (i32, i32, i32, i32), always: bool) -> bool {
        let pa = self.pixels(a.0);
        let m = self.frames.get(a.0 as usize).map(|f| f.m).unwrap_or_default();
        let (w, h, hx, hy) = (m.width as i32, m.height as i32, m.hotspot.0 as i32, m.hotspot.1 as i32);
        let (fx, fy) = (flipped_x(a.3), flipped_y(a.3));
        let l1 = if fx { a.1.wrapping_sub(hx + w) } else { a.1.wrapping_add(hx) };
        let t1 = if fy { a.2.wrapping_sub(hy + h) } else { a.2.wrapping_add(hy) };
        if w <= 0 || h <= 0 {
            return false;
        }
        let mut needed = if always { 1 } else { 8 };
        for y in t1.max(bx.1)..(t1.saturating_add(h)).min(bx.3) {
            for x in l1.max(bx.0)..(l1.saturating_add(w)).min(bx.2) {
                let (px, py) = (if fx { w - 1 - (x - l1) } else { x - l1 }, if fy { h - 1 - (y - t1) } else { y - t1 });
                if pa[(py * w + px) as usize] != 0 {
                    needed -= 1;
                    if needed == 0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn collide(&mut self, a: (u32, i32, i32, i32), b: (u32, i32, i32, i32), always: bool) -> bool {
        let (pa, pb) = (self.pixels(a.0), self.pixels(b.0));
        let side = |s: &(u32, i32, i32, i32)| {
            let m = self.frames.get(s.0 as usize).map(|f| f.m).unwrap_or_default();
            let (w, h, hx, hy) = (m.width as i32, m.height as i32, m.hotspot.0 as i32, m.hotspot.1 as i32);
            let (fx, fy) = (flipped_x(s.3), flipped_y(s.3));
            (if fx { s.1.wrapping_sub(hx + w) } else { s.1.wrapping_add(hx) }, if fy { s.2.wrapping_sub(hy + h) } else { s.2.wrapping_add(hy) }, w, h, fx, fy)
        };
        let ((l1, t1, w1, h1, fx1, fy1), (l2, t2, w2, h2, fx2, fy2)) = (side(&a), side(&b));
        if w1 <= 0 || h1 <= 0 || w2 <= 0 || h2 <= 0 {
            return false;
        }
        let solid = |p: &[u8], x: i32, y: i32, w: i32, h: i32, fx: bool, fy: bool| {
            let (x, y) = (if fx { w - 1 - x } else { x }, if fy { h - 1 - y } else { y });
            p[(y * w + x) as usize] != 0
        };
        // one common pixel for bullets, about eight for everything else
        let mut needed = if always { 1 } else { 8 };
        for y in t1.max(t2)..(t1.saturating_add(h1)).min(t2.saturating_add(h2)) {
            for x in l1.max(l2)..(l1.saturating_add(w1)).min(l2.saturating_add(w2)) {
                if solid(&pa, x - l1, y - t1, w1, h1, fx1, fy1) && solid(&pb, x - l2, y - t2, w2, h2, fx2, fy2) {
                    needed -= 1;
                    if needed == 0 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// The RLE of `JJ2Anims::Convert`
fn unpack(images: &Rc<Vec<u8>>, addr: i32, width: i32, total: usize) -> Vec<u8> {
    let mut out = vec![0u8; total];
    let Ok(mut at) = usize::try_from(addr as i64 + 4) else { return out };
    let width = width.max(1) as usize;
    let (mut done, mut last_empty) = (0usize, true);
    while done < total {
        let Some(&op) = images.get(at) else { break };
        at += 1;
        if op < 0x80 {
            done += op as usize;
        } else if op == 0x80 {
            if done % width != 0 || last_empty {
                done += width - done % width;
            }
        } else {
            let n = (op & 0x7f) as usize;
            for i in 0..n.min(total - done) {
                out[done + i] = images.get(at + i).copied().unwrap_or(0);
            }
            at += n;
            done += n;
        }
        last_empty = op == 0x80;
    }
    out
}

/// What a script object's `curFrame` refers to
#[derive(Clone, Debug)]
pub enum Source {
    /// the JJ1 conversions' translated script: its one set, numbered by [`super::object::custom_frame`]
    Set(Rc<Vec<j2a::Anim>>),
    Table(Rc<std::cell::RefCell<AnimTable>>),
}

impl Source {
    pub fn frame(&self, sprite: u32) -> Option<j2a::Frame> {
        match self {
            Source::Set(s) => super::object::frame_metrics(Some(s), sprite),
            Source::Table(t) => t.borrow().frames.get(sprite as usize).filter(|_| sprite != 0).map(|f| f.m),
        }
    }
}
