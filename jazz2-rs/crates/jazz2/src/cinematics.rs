//! `Cinematics`: the intro and ending videos (`.j2v`), with their music (`<name>.j2b`, played once) and their
//! sound list (`Cinematics/<name>.j2sfx`).
//!
//! Both file formats the C++ plays are read: the original one ("CineFeed": four interleaved zlib streams of
//! delta-coded 8-bit frames) and the game's own one (`VideoFormat`: one run-length payload a frame). The video
//! is read whole (the largest is 8 MB) instead of through the C++'s read-ahead window; each stream is inflated
//! on demand, as the C++'s `ChunkedStream` + `DeflateStream` + `StreamBuffer` do.

use miniz_oxide::inflate::stream::InflateState;
use miniz_oxide::{DataFormat, MZFlush};
use std::path::Path;

/// `FrameTimer::SecondsPerFrame * 1000`
const MS_PER_FRAME: f32 = 1000.0 / 60.0;
/// `MaxDecodesPerFrame` (the desktop's catch-up)
const MAX_DECODES_PER_FRAME: i32 = 3;
/// `VideoFormat::Signature` (every file the game writes starts with it)
const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ContentFileType::Video`, `ContentFileType::SfxList`
const FILE_TYPE_VIDEO: u8 = 8;
const FILE_TYPE_SFX_LIST: u8 = 6;
/// `SfxListVersion`, `VideoFormat::CurrentVersion`
const SFX_LIST_VERSION: u16 = 1;
const VIDEO_VERSION: u16 = 1;

/// The navigation bits (`PlayerAction`) the skipping looks at
const FIRE: u32 = 1 << crate::controls::pa::FIRE;
const MENU: u32 = 1 << crate::controls::pa::MENU;

/// One of the four compressed streams: its chunks joined (after the two zlib header bytes), inflated a block at
/// a time (`StreamBuffer::Capacity`)
struct InflateReader {
    packed: Vec<u8>,
    pos: usize,
    state: Box<InflateState>,
    out: Vec<u8>,
    out_pos: usize,
    out_len: usize,
}

impl InflateReader {
    const CAPACITY: usize = 8 * 1024;

    fn new(packed: Vec<u8>) -> InflateReader {
        InflateReader {
            packed,
            pos: 0,
            state: InflateState::new_boxed(DataFormat::Raw),
            out: vec![0; Self::CAPACITY],
            out_pos: 0,
            out_len: 0,
        }
    }

    /// `StreamBuffer::Refill()`: the bytes now available (0 at the end: the streams were flushed per chunk and
    /// never finished, so running out of input is their regular end)
    fn refill(&mut self) -> usize {
        self.out_pos = 0;
        self.out_len = 0;
        loop {
            let r = miniz_oxide::inflate::stream::inflate(&mut self.state, &self.packed[self.pos..], &mut self.out, MZFlush::None);
            self.pos += r.bytes_consumed;
            self.out_len = r.bytes_written;
            if r.bytes_written > 0 || r.bytes_consumed == 0 || r.status.is_err() {
                return self.out_len;
            }
        }
    }
}

/// The video's frames
enum Source {
    /// The original format: the four streams (0: commands, 1: copy offsets, 2: copy rows, 3: pixels and palettes)
    Legacy(Box<[InflateReader; 4]>),
    /// The game's own format: the payloads, from this offset in the file
    Native { data: Vec<u8>, pos: usize },
}

/// `SfxPlaylistItem`
struct SfxItem {
    frame: u32,
    sample: u16,
    gain: f32,
    panning: f32,
}

/// A sound the playlist starts: (sample path under `Animations/`, gain, panning)
pub type FrameSound = (String, f32, f32);

pub struct Cinematics {
    width: usize,
    height: usize,
    /// in 60 Hz frames; 0: nothing loaded
    frame_delay: f32,
    frame_progress: f32,
    frame_index: i32,
    frames_left: i32,
    buffer: Vec<u8>,
    last_buffer: Vec<u8>,
    palette: [u32; 256],
    source: Option<Source>,
    decoding_failed: bool,
    pressed_actions: u32,
    sfx_samples: Vec<Option<String>>,
    sfx_playlist: Vec<SfxItem>,
    /// The music to start (`<name>.j2b`, taken by the caller)
    pub music: Option<String>,
    /// The sounds this step started (taken by the caller)
    pub sounds: Vec<FrameSound>,
    /// Set once the playback finished or was skipped: whether it played to its end (`endOfStream`)
    pub finished: Option<bool>,
}

impl Cinematics {
    /// Starts playing `Cinematics/<name>.j2v` from the content, or `<name>.j2v` from `Source/`; with neither the
    /// playback ends at the first step (`endOfStream` false)
    pub fn new(files: &jazz2_core::content::ContentFiles, source_dir: &Path, name: &str) -> Cinematics {
        let mut c = Cinematics {
            width: 0,
            height: 0,
            frame_delay: 0.0,
            frame_progress: 0.0,
            frame_index: 0,
            frames_left: 0,
            buffer: Vec::new(),
            last_buffer: Vec::new(),
            palette: [0; 256],
            source: None,
            decoding_failed: false,
            // Fire counts as already pressed (`Initialize()`), so a held key doesn't skip at once
            pressed_actions: FIRE | (FIRE << 16),
            sfx_samples: Vec::new(),
            sfx_playlist: Vec::new(),
            music: None,
            sounds: Vec::new(),
            finished: None,
        };
        let data = files
            .read(&format!("Cinematics/{name}.j2v"))
            .or_else(|| find_case_insensitive(source_dir, &format!("{name}.j2v")).and_then(|p| std::fs::read(p).ok()));
        let Some(data) = data else {
            eprintln!("Cannot load \"{name}.j2v\" - Cinematics skipped");
            return c;
        };
        let ok = if data.len() <= 32 || data.len() >= 64 * 1024 * 1024 {
            eprintln!("Cannot load \"{name}.j2v\" - Unexpected file size");
            false
        } else if data.starts_with(b"CineFeed") {
            c.load_legacy(&data)
        } else if u64::from_le_bytes(data[..8].try_into().unwrap()) == SIGNATURE && data[8] == FILE_TYPE_VIDEO {
            c.load_native(data, name)
        } else {
            eprintln!("Cannot load \"{name}.j2v\" - Invalid signature");
            false
        };
        if !ok {
            c.frame_delay = 0.0;
            c.frames_left = 0;
            return c;
        }
        c.load_sfx_list(files, name);
        c.music = Some(format!("{name}.j2b"));
        c
    }

    fn load_legacy(&mut self, d: &[u8]) -> bool {
        let u16_at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
        // (0: "CineFeed" and 8 more bytes)
        self.width = u32_at(16) as usize;
        self.height = u32_at(20) as usize;
        // (24: bits per pixel)
        self.frame_delay = u16_at(26) as f32 / MS_PER_FRAME;
        self.frames_left = u32_at(28) as i32;
        if self.width == 0 || self.height == 0 || self.width * self.height > 16 * 1024 * 1024 {
            eprintln!("Cannot load cinematics - Unexpected dimensions");
            return false;
        }
        self.buffer = vec![0; self.width * self.height];
        self.last_buffer = vec![0; self.width * self.height];
        // the four interleaved streams' chunks (after 20 more header bytes), each stream's joined
        let mut packed: [Vec<u8>; 4] = Default::default();
        let mut offset = 52usize;
        'chunks: while offset < d.len() {
            for p in packed.iter_mut() {
                if offset + 4 > d.len() {
                    break 'chunks;
                }
                let n = u32_at(offset) as usize;
                offset += 4;
                let end = offset.saturating_add(n).min(d.len());
                p.extend_from_slice(&d[offset..end]);
                offset = end;
            }
        }
        // the two zlib header bytes (0x78 0xDA) are skipped: the rest is raw deflate
        let readers = packed.map(|p| InflateReader::new(p.get(2..).map(|s| s.to_vec()).unwrap_or_default()));
        self.source = Some(Source::Legacy(Box::new(readers)));
        true
    }

    fn load_native(&mut self, d: Vec<u8>, name: &str) -> bool {
        if d.len() < 26 {
            return false;
        }
        let u16_at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
        let version = u16_at(9);
        if version > VIDEO_VERSION {
            eprintln!("Cannot load \"{name}.j2v\" - Version {version} is newer than supported");
            return false;
        }
        self.width = u16_at(11) as usize;
        self.height = u16_at(13) as usize;
        self.frame_delay = u16_at(15) as f32 / MS_PER_FRAME;
        self.frames_left = u32::from_le_bytes([d[17], d[18], d[19], d[20]]) as i32;
        let (pixel_format, codec) = (d[21], d[22]);
        let pos = 25 + u16_at(23) as usize;
        if pixel_format != 0 || codec != 0 {
            eprintln!("Cannot load \"{name}.j2v\" - Unsupported pixel format {pixel_format} or codec {codec}");
            return false;
        }
        if self.width == 0 || self.height == 0 || self.frames_left <= 0 {
            eprintln!("Cannot load \"{name}.j2v\" - Unexpected dimensions");
            return false;
        }
        self.buffer = vec![0; self.width * self.height];
        self.source = Some(Source::Native { data: d, pos });
        true
    }

    /// `LoadSfxList()`
    fn load_sfx_list(&mut self, files: &jazz2_core::content::ContentFiles, name: &str) {
        let Some(d) = files.read(&format!("Cinematics/{name}.j2sfx")) else { return };
        if d.len() <= 16 || d.len() >= 64 * 1024 * 1024 {
            eprintln!("Cannot load SFX playlist for \"{name}.j2v\" - Unexpected file size");
            return;
        }
        let mut r = jazz2_core::content::stream::Reader::new(&d);
        let parse = |r: &mut jazz2_core::content::stream::Reader| -> jazz2_core::content::stream::Result<Option<(Vec<Option<String>>, Vec<SfxItem>)>> {
            let signature = r.u64()?;
            let file_type = r.u8()?;
            let version = r.u16()?;
            if signature != SIGNATURE || file_type != FILE_TYPE_SFX_LIST || version > SFX_LIST_VERSION {
                return Ok(None);
            }
            let mut samples = Vec::new();
            for _ in 0..r.u16()? {
                let path = r.string8()?.replace('\\', "/");
                samples.push(files.read(&format!("Animations/{path}")).map(|_| path));
            }
            let mut items = Vec::new();
            for _ in 0..r.u16()? {
                let frame = r.var_u32()?;
                let sample = r.u16()?;
                let gain = r.u8()? as f32 / 255.0;
                let panning = r.u8()? as i8 as f32 / 127.0;
                items.push(SfxItem { frame, sample, gain, panning });
            }
            Ok(Some((samples, items)))
        };
        match parse(&mut r) {
            Ok(Some((s, i))) => {
                self.sfx_samples = s;
                self.sfx_playlist = i;
            }
            Ok(None) => eprintln!("Cannot load SFX playlist for \"{name}.j2v\" - Invalid signature"),
            Err(e) => eprintln!("Cannot load SFX playlist for \"{name}.j2v\" - {e}"),
        }
    }

    /// `OnBeginFrame()`: one 60 Hz step; `nav` is the navigation (`FetchNavigation()`)
    pub fn update(&mut self, nav: u32) {
        if self.finished.is_some() {
            return;
        }
        let mut time_mult = 1.0f32;
        if self.frames_left <= 0 {
            self.finished = Some(self.frame_delay != 0.0);
            return;
        }
        if self.frame_index == 0 {
            time_mult = time_mult.min(self.frame_delay);
        }
        self.frame_progress += time_mult;
        if self.frame_progress > self.frame_delay * MAX_DECODES_PER_FRAME as f32 {
            self.frame_progress = self.frame_delay * MAX_DECODES_PER_FRAME as f32;
        }
        let mut i = 0;
        while i < MAX_DECODES_PER_FRAME && self.frames_left > 0 && self.frame_progress >= self.frame_delay {
            self.frame_progress -= self.frame_delay;
            self.frames_left -= 1;
            self.prepare_next_frame();
            if self.decoding_failed {
                // the streams ended early (a truncated or corrupted file)
                self.frames_left = 0;
            }
            i += 1;
        }
        // `UpdatePressedActions()`
        self.pressed_actions = ((self.pressed_actions & 0xFFFF) << 16) | nav;
        if self.pressed_actions & MENU != 0 {
            self.pressed_actions |= FIRE;
        }
        if self.pressed_actions & (FIRE | (FIRE << 16)) == FIRE {
            self.finished = Some(false);
            self.frames_left = 0;
        }
    }

    fn prepare_next_frame(&mut self) {
        match self.source {
            Some(Source::Legacy(_)) => self.decode_frame_legacy(),
            Some(Source::Native { .. }) => self.decode_frame_native(),
            None => self.decoding_failed = true,
        }
        self.play_frame_sounds();
    }

    /// `PlayFrameSounds()`
    fn play_frame_sounds(&mut self) {
        for item in &self.sfx_playlist {
            if item.frame as i32 == self.frame_index {
                if let Some(Some(path)) = self.sfx_samples.get(item.sample as usize) {
                    self.sounds.push((path.clone(), item.gain, item.panning));
                }
            }
        }
        self.frame_index += 1;
    }

    /// `Read()`: short reads fail the decoding and read as zeros
    fn read(&mut self, stream: usize, dst: &mut [u8]) {
        let Some(Source::Legacy(readers)) = &mut self.source else { return };
        let src = &mut readers[stream];
        let mut done = 0;
        while done < dst.len() {
            if src.out_pos >= src.out_len && src.refill() == 0 {
                break;
            }
            let n = (dst.len() - done).min(src.out_len - src.out_pos);
            dst[done..done + n].copy_from_slice(&src.out[src.out_pos..src.out_pos + n]);
            src.out_pos += n;
            done += n;
        }
        if done < dst.len() {
            if !self.decoding_failed {
                self.decoding_failed = true;
                eprintln!("Failed to read {} bytes from stream {stream} at frame {}", dst.len(), self.frame_index);
            }
            dst[done..].fill(0);
        }
    }

    /// `Skip()`
    fn skip_bytes(&mut self, stream: usize, mut n: usize) {
        let Some(Source::Legacy(readers)) = &mut self.source else { return };
        let src = &mut readers[stream];
        while n > 0 {
            if src.out_pos >= src.out_len && src.refill() == 0 {
                return;
            }
            let k = n.min(src.out_len - src.out_pos);
            src.out_pos += k;
            n -= k;
        }
    }

    fn read_u8(&mut self, stream: usize) -> u8 {
        if let Some(Source::Legacy(readers)) = &mut self.source {
            let b = &mut readers[stream];
            if b.out_pos < b.out_len {
                b.out_pos += 1;
                return b.out[b.out_pos - 1];
            }
        }
        let mut v = [0u8; 1];
        self.read(stream, &mut v);
        v[0]
    }

    fn read_u16(&mut self, stream: usize) -> u16 {
        let mut v = [0u8; 2];
        self.read(stream, &mut v);
        u16::from_le_bytes(v)
    }

    /// `DecodeFrameLegacy()`
    fn decode_frame_legacy(&mut self) {
        if self.read_u8(0) == 0x01 {
            let mut pal = [0u8; 1024];
            self.read(3, &mut pal);
            for (i, c) in pal.chunks_exact(4).enumerate() {
                self.palette[i] = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            }
        }
        // the previous frame stays readable while this one is written over the one before it
        std::mem::swap(&mut self.buffer, &mut self.last_buffer);
        let row_width = self.width as i32;
        let total = row_width * self.height as i32;
        let mut buffer = std::mem::take(&mut self.buffer);
        for y in 0..self.height as i32 {
            if self.decoding_failed {
                break;
            }
            let row_start = (y * row_width) as usize;
            let mut x = 0i32;
            loop {
                let c = self.read_u8(0);
                if c == 0x80 {
                    break;
                }
                if self.decoding_failed {
                    self.buffer = buffer;
                    return;
                }
                if c < 0x80 {
                    // a run of new pixels
                    let u = if c == 0x00 { self.read_u16(0) as i32 } else { c as i32 };
                    let fits = u.min(row_width - x);
                    if fits > 0 {
                        let s = row_start + x as usize;
                        self.read(3, &mut buffer[s..s + fits as usize]);
                    }
                    if u > fits {
                        self.skip_bytes(3, (u - fits.max(0)) as usize);
                    }
                    x += u;
                } else {
                    // a run copied from the previous frame
                    let u = if c == 0x81 { self.read_u16(0) as i32 } else { c as i32 - 0x6A };
                    let n = self.read_u16(1) as i32 + (self.read_u8(2) as i32 + y - 127) * row_width;
                    let fits = u.min(row_width - x);
                    if fits > 0 && n >= 0 && n + fits <= total {
                        let s = row_start + x as usize;
                        buffer[s..s + fits as usize].copy_from_slice(&self.last_buffer[n as usize..(n + fits) as usize]);
                    }
                    x += u;
                }
            }
            if x < row_width {
                let s = row_start + x.max(0) as usize;
                let e = row_start + row_width as usize;
                buffer[s..e].copy_from_slice(&self.last_buffer[s..e]);
            }
        }
        self.buffer = buffer;
    }

    /// `DecodeFrameNative()`
    fn decode_frame_native(&mut self) {
        let Some(Source::Native { data, pos }) = &mut self.source else { return };
        let d = &data[..];
        if *pos + 4 > d.len() {
            self.decoding_failed = true;
            return;
        }
        let size = u32::from_le_bytes([d[*pos], d[*pos + 1], d[*pos + 2], d[*pos + 3]]) as usize;
        *pos += 4;
        if size == 0 || size > 8 * 1024 * 1024 || *pos + size > d.len() {
            self.decoding_failed = true;
            return;
        }
        let p = &d[*pos..*pos + size];
        *pos += size;
        let mut s = 0usize;
        let flags = p[s];
        s += 1;
        if flags & 0x01 != 0 {
            if s + 1024 > p.len() {
                self.decoding_failed = true;
                return;
            }
            for (i, c) in p[s..s + 1024].chunks_exact(4).enumerate() {
                self.palette[i] = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            }
            s += 1024;
        }
        let dst = &mut self.buffer;
        let end = dst.len();
        let mut o = 0usize;
        while s < p.len() {
            let cmd = p[s];
            s += 1;
            match cmd {
                0xFF => break,
                0x00..=0x7F => {
                    let n = cmd as usize + 1;
                    if s + n > p.len() || o + n > end {
                        break;
                    }
                    dst[o..o + n].copy_from_slice(&p[s..s + n]);
                    s += n;
                    o += n;
                }
                0x80..=0xBF => {
                    let n = (cmd - 0x80) as usize + 3;
                    if s >= p.len() || o + n > end {
                        break;
                    }
                    dst[o..o + n].fill(p[s]);
                    s += 1;
                    o += n;
                }
                0xC0..=0xDF => o += (cmd - 0xC0) as usize + 1,
                0xE0 => {
                    if s + 2 > p.len() {
                        break;
                    }
                    o += p[s] as usize | (p[s + 1] as usize) << 8;
                    s += 2;
                }
                0xE1 => {
                    if s + 2 > p.len() {
                        break;
                    }
                    let n = p[s] as usize | (p[s + 1] as usize) << 8;
                    s += 2;
                    if s + n > p.len() || o + n > end {
                        break;
                    }
                    dst[o..o + n].copy_from_slice(&p[s..s + n]);
                    s += n;
                    o += n;
                }
                0xE2 => {
                    if s + 3 > p.len() {
                        break;
                    }
                    let n = p[s] as usize | (p[s + 1] as usize) << 8;
                    s += 2;
                    if o + n > end {
                        break;
                    }
                    dst[o..o + n].fill(p[s]);
                    s += 1;
                    o += n;
                }
                _ => break,
            }
            if o > end {
                break;
            }
        }
    }

    /// `CinematicsCanvas::OnDraw()` into a `w`x`h` view (RGBA, red in the low byte); black around the frame
    pub fn render(&self, frame: &mut [u32], w: usize, h: usize, keep_aspect: bool) {
        frame.fill(0xFF00_0000);
        if self.frame_delay == 0.0 || self.width == 0 {
            return;
        }
        let (vw, vh) = (w as f32, h as f32);
        let ratio_target = vh / vw;
        let ratio_source = self.height as f32 / self.width as f32;
        let (fw, fh) = if keep_aspect {
            if ratio_target < ratio_source {
                (vh / ratio_source, vh)
            } else {
                (vw, vw * ratio_source)
            }
        } else {
            let ratio = ratio_target.clamp(ratio_source - 0.16, ratio_source);
            (vw, vw * ratio)
        };
        let ox = ((vw - fw) * 0.5).round();
        let oy = ((vh - fh) * 0.5).round();
        // nearest sampling of each view pixel's centre. A centre exactly on a texel edge (every ninth column of a
        // 640 -> 720 stretch) rounds as the C++'s GL rasterization does there: the quad is two triangles split
        // along its top-left to bottom-right diagonal, and such a centre takes the texel after the edge in the
        // upper-right one and the texel before it in the lower-left one
        let texel = |p: usize, o: f32, size: f32, n: usize, after: bool| -> Option<usize> {
            let (o, size) = (o as f64, size as f64);
            let t = (p as f64 + 0.5 - o) * n as f64 / size;
            let t = if after || t.fract() != 0.0 { t.floor() } else { t - 1.0 };
            (t >= 0.0 && t < n as f64).then_some(t as usize)
        };
        let cols_before: Vec<Option<usize>> = (0..w).map(|x| texel(x, ox, fw, self.width, false)).collect();
        let cols_after: Vec<Option<usize>> = (0..w).map(|x| texel(x, ox, fw, self.width, true)).collect();
        for y in 0..h {
            // where this row crosses the diagonal
            let split = ox as f64 + fw as f64 * ((y as f64 + 0.5 - oy as f64) / fh as f64);
            let (Some(ty_before), Some(ty_after)) = (texel(y, oy, fh, self.height, false), texel(y, oy, fh, self.height, true)) else {
                continue;
            };
            let dst = &mut frame[y * w..(y + 1) * w];
            for (x, d) in dst.iter_mut().enumerate() {
                let upper_right = x as f64 + 0.5 > split;
                let (tx, ty) = if upper_right { (cols_after[x], ty_after) } else { (cols_before[x], ty_before) };
                if let Some(tx) = tx {
                    *d = self.palette[self.buffer[ty * self.width + tx] as usize] | 0xFF00_0000;
                }
            }
        }
    }

    /// The frames decoded so far
    pub fn frame_index(&self) -> i32 {
        self.frame_index
    }

    /// Whether every frame decoded (nothing failed)
    #[cfg(test)]
    fn failed(&self) -> bool {
        self.decoding_failed
    }
}

/// A file in `dir` by its name, ignoring case (`FindPathCaseInsensitive()`)
fn find_case_insensitive(dir: &Path, name: &str) -> Option<std::path::PathBuf> {
    let want = name.to_lowercase();
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == want))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays every video in the test folder's `Source/` to its end (skipped when there is none)
    #[test]
    fn videos_decode_to_the_end() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        if !dir.join("Source").is_dir() {
            return;
        }
        let files = jazz2_core::content::ContentFiles::new(jazz2_core::content::ContentPaths::portable(&dir));
        for name in ["intro", "ending", "logo"] {
            let mut c = Cinematics::new(&files, &dir.join("Source"), name);
            if c.frame_delay == 0.0 {
                eprintln!("{name}: not found");
                continue;
            }
            let total = c.frames_left;
            let mut steps = 0;
            let mut colourful = false;
            while c.finished.is_none() && steps < 100_000 {
                c.update(0);
                steps += 1;
                if c.frame_index() == total / 2 && !colourful {
                    // the middle of the video shows something (not one colour)
                    let mut view = vec![0u32; 720 * 405];
                    c.render(&mut view, 720, 405, false);
                    colourful = view.iter().any(|&p| p != view[0]);
                }
            }
            eprintln!("{name}: {}x{}, {total} frames, delay {:.2}, {steps} steps", c.width, c.height, c.frame_delay);
            assert_eq!(c.finished, Some(true), "{name}");
            assert!(!c.failed(), "{name}");
            assert_eq!(c.frame_index(), total, "{name}");
            assert!(colourful, "{name}");
        }
    }
}
