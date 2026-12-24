//! A set of a `.j2a` animation library as `jjANIMSET::load()` loads it (`LevelScriptLoader::LoadCustomAnimSet()`):
//! only what the game logic sees, the frames' sizes and spots and whether an animation got graphics.
//! The pixels are drawing only and are not decoded.

/// `CustomAnimFrame`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub width: i16,
    pub height: i16,
    pub coldspot: (i16, i16),
    pub hotspot: (i16, i16),
    pub gunspot: (i16, i16),
}

/// `CustomAnim`; `graphics` is `Graphics` (`None` when the animation has no frames or its sheet is too tall):
/// the frame count and the cell size (`FrameDimensions`)
#[derive(Clone, Debug, Default)]
pub struct Anim {
    pub frame_rate: u16,
    pub frames: Vec<Frame>,
    pub graphics: Option<(i32, i32, i32)>,
}

/// `Compatibility::JJ2Block`: a zlib block read with sticky end-of-data (reads past the end give 0)
pub struct Block {
    buf: Vec<u8>,
    off: usize,
}

impl Block {
    fn new(data: &[u8], pos: &mut usize, length: i32, unpacked: i32) -> Block {
        let length = length.max(0) as usize;
        let raw = data.get(*pos..(*pos + length).min(data.len())).unwrap_or(&[]);
        *pos += length;
        let buf = if unpacked > 0 {
            // two bytes of zlib header skipped, then raw deflate
            match miniz_oxide::inflate::decompress_to_vec(raw.get(2..).unwrap_or(&[])) {
                Ok(mut v) if v.len() >= unpacked as usize => {
                    v.truncate(unpacked as usize);
                    v
                }
                _ => Vec::new(),
            }
        } else {
            raw.to_vec()
        };
        Block { buf, off: 0 }
    }

    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        match self.buf.get(self.off..self.off.saturating_add(N)) {
            Some(b) => {
                self.off += N;
                b.try_into().unwrap()
            }
            None => {
                self.off = usize::MAX;
                [0; N]
            }
        }
    }
    pub fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.bytes())
    }
    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }
    pub fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.bytes())
    }
    pub fn discard(&mut self, n: usize) {
        self.off = self.off.saturating_add(n);
    }
}

/// A set of the library, unpacked: the animations, the frames and the images
pub struct SetBlocks {
    pub anim_count: u8,
    pub frame_count: i32,
    pub info: Block,
    pub frames: Block,
    pub images: Vec<u8>,
}

/// Set `set` of the library; `None` if there is no such set
pub fn open_set(data: &[u8], set: u32) -> Option<SetBlocks> {
    let u32_at = |p: usize| data.get(p..p + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    if data.len() < 28 || u32_at(0)? != 0x42494C41 || u32_at(4)? != 0x00BEBA00 {
        return None;
    }
    let set_count = u32_at(24)? as i32;
    if set as i64 >= set_count as i64 || set_count > 4096 {
        return None;
    }
    let mut pos = u32_at(28 + 4 * set as usize)? as usize;
    if u32_at(pos)? != 0x4D494E41 {
        return None;
    }
    let anim_count = *data.get(pos + 4)?;
    let frame_count = u16::from_le_bytes(data.get(pos + 6..pos + 8)?.try_into().unwrap()) as i32;
    let i32_at = |p: usize| u32_at(p).map(|v| v as i32);
    let (info_c, info_u) = (i32_at(pos + 12)?, i32_at(pos + 16)?);
    let (frame_c, frame_u) = (i32_at(pos + 20)?, i32_at(pos + 24)?);
    let (image_c, image_u) = (i32_at(pos + 28)?, i32_at(pos + 32)?);
    pos += 44;
    let info = Block::new(data, &mut pos, info_c, info_u);
    let frames = Block::new(data, &mut pos, frame_c, frame_u);
    let images = Block::new(data, &mut pos, image_c, image_u).buf;
    Some(SetBlocks { anim_count, frame_count, info, frames, images })
}

/// `LoadCustomAnimSet()`: set `set` of the library; `None` where the C++ returns false
pub fn load_set(data: &[u8], set: i32) -> Option<Vec<Anim>> {
    let SetBlocks { anim_count, mut info, mut frames, .. } = open_set(data, u32::try_from(set).ok()?)?;

    let mut anims = Vec::with_capacity(anim_count as usize);
    for _ in 0..anim_count {
        let frame_count = info.u16() as i32;
        let frame_rate = info.u16();
        info.discard(4);
        let mut a = Anim { frame_rate, frames: Vec::new(), graphics: None };
        let (mut hot_x, mut hot_y, mut cell_w, mut cell_h) = (0i32, 0i32, 1i32, 1i32);
        for _ in 0..frame_count {
            let mut f = Frame { width: frames.i16(), height: frames.i16(), ..Frame::default() };
            f.coldspot = (frames.i16(), frames.i16());
            f.hotspot = (frames.i16(), frames.i16());
            f.gunspot = (frames.i16(), frames.i16());
            frames.i32();
            frames.i32();
            if f.width < 0 || f.height < 0 || f.width > 1024 || f.height > 1024 {
                f.width = 0;
                f.height = 0;
            }
            hot_x = hot_x.max(-f.hotspot.0 as i32);
            hot_y = hot_y.max(-f.hotspot.1 as i32);
            a.frames.push(f);
        }
        for f in &a.frames {
            cell_w = cell_w.max(hot_x + f.hotspot.0 as i32 + f.width as i32);
            cell_h = cell_h.max(hot_y + f.hotspot.1 as i32 + f.height as i32);
        }
        if frame_count > 0 {
            // the sheet: rows at most 1024 wide, frames 1 pixel apart
            let (mut x, mut y, mut row_h) = (0i32, 0i32, 0i32);
            for f in &a.frames {
                let w = f.width as i32;
                if x > 0 && x + w > 1024 {
                    x = 0;
                    y += row_h + 1;
                    row_h = 0;
                }
                x += w + 1;
                row_h = row_h.max(f.height as i32);
            }
            if (y + row_h).max(1) <= 4096 {
                a.graphics = Some((frame_count, cell_w, cell_h));
            }
        }
        anims.push(a);
    }
    Some(anims)
}
