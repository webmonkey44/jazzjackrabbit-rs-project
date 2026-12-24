//! Levels as 3.9.0 peers exchange them, the same conversion as the C++ `Multiplayer/LevelWire.cpp`.
//!
//! Protocol 3.9.0 streams levels in upstream's versioned format (`Formats::LevelFile` version 1). It differs
//! from the cache layout in two places: a `u16` version after the file type, and an author string after the
//! display name. Coming in, the X-ray (3) and blur-behind (4) layer renderers become default layers and
//! embedded tile sets are refused. Bytes after the compressed body (MLLE weapons, original JJ2 data) are kept.

/// Signature of every file the game writes
pub const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ContentFileType::Level`
pub const FILE_TYPE_LEVEL: u8 = 1;
/// The level format version 3.9.0 peers exchange
pub const WIRE_VERSION: u16 = 1;
/// An inflated body larger than this is refused
pub const MAX_BODY: usize = 128 * 1024 * 1024;

/// `LevelFlags::UseLevelPalette`
const USE_LEVEL_PALETTE: u16 = 0x04;

struct Parts {
    flags: u16,
    body: Vec<u8>,
    trailer: Vec<u8>,
}

fn read_parts(data: &[u8], has_version: bool) -> Option<Parts> {
    let mut p = 0usize;
    let take = |p: &mut usize, n: usize| -> Option<&[u8]> {
        let s = data.get(*p..p.checked_add(n)?)?;
        *p += n;
        Some(s)
    };
    if u64::from_le_bytes(take(&mut p, 8)?.try_into().ok()?) != SIGNATURE || take(&mut p, 1)?[0] != FILE_TYPE_LEVEL {
        return None;
    }
    if has_version && u16::from_le_bytes(take(&mut p, 2)?.try_into().ok()?) != WIRE_VERSION {
        return None;
    }
    let flags = u16::from_le_bytes(take(&mut p, 2)?.try_into().ok()?);
    let size = i32::from_le_bytes(take(&mut p, 4)?.try_into().ok()?);
    if size <= 0 {
        return None;
    }
    let compressed = take(&mut p, size as usize)?;
    let body = miniz_oxide::inflate::decompress_to_vec_with_limit(compressed, MAX_BODY).ok()?;
    if body.is_empty() {
        return None;
    }
    Some(Parts { flags, body, trailer: data[p..].to_vec() })
}

fn write_parts(parts: &Parts, with_version: bool) -> Vec<u8> {
    let compressed = miniz_oxide::deflate::compress_to_vec(&parts.body, 9);
    let mut out = Vec::with_capacity(compressed.len() + parts.trailer.len() + 17);
    out.extend_from_slice(&SIGNATURE.to_le_bytes());
    out.push(FILE_TYPE_LEVEL);
    if with_version {
        out.extend_from_slice(&WIRE_VERSION.to_le_bytes());
    }
    out.extend_from_slice(&parts.flags.to_le_bytes());
    out.extend_from_slice(&(compressed.len() as i32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out.extend_from_slice(&parts.trailer);
    out
}

/// Bounds-checked walk over an inflated body
struct Cursor<'a> {
    d: &'a [u8],
    p: usize,
}

impl Cursor<'_> {
    fn skip(&mut self, n: usize) -> Option<()> {
        self.p = self.p.checked_add(n).filter(|&e| e <= self.d.len())?;
        Some(())
    }
    fn u8(&mut self) -> Option<u8> {
        let v = *self.d.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(self.u8()? as u16 | (self.u8()? as u16) << 8)
    }
    fn i32(&mut self) -> Option<i32> {
        Some((self.u16()? as u32 | (self.u16()? as u32) << 16) as i32)
    }
    fn var_u32(&mut self) -> Option<u32> {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 0x7F) as u32) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn skip_str8(&mut self) -> Option<()> {
        let n = self.u8()? as usize;
        self.skip(n)
    }
}

/// Layer renderers this tree lacks become default layers; embedded tile sets are refused. `body` is a
/// version 1 body without the author string.
fn adapt_wire_body(body: &mut [u8], flags: u16) -> Option<()> {
    let mut fixes = Vec::new();
    {
        let mut c = Cursor { d: body, p: 0 };
        for _ in 0..6 {
            c.skip_str8()?; // display name, next, secret, bonus level, tile set, music
        }
        c.skip(4 + 1 + 1 + 2 + 2)?;
        if flags & USE_LEVEL_PALETTE != 0 {
            c.skip(256 * 4)?;
        }
        for _ in 0..c.u8()? {
            c.skip_str8()?;
            c.skip(256 * 4)?;
        }
        for _ in 0..c.u8()? {
            let tf = c.u8()?;
            c.skip_str8()?;
            c.skip(4)?;
            if tf & 0x01 != 0 {
                c.skip(if tf & 0x02 != 0 { 1 } else { 256 })?;
            }
            if tf & 0x04 != 0 {
                return None; // embedded tile set
            }
        }
        for _ in 0..2 {
            let n = c.var_u32()? as usize;
            c.skip(n.checked_mul(2 + 32 * 32)?)?; // diffuse, then mask overrides
        }
        for _ in 0..c.u8()? {
            let n = c.u16()? as usize;
            c.skip(n)?;
        }
        c.skip(2)?;
        for _ in 0..c.u16()? {
            let frames = c.u8()? as usize;
            c.skip(9 + frames * 3)?;
        }
        for _ in 0..c.u8()? {
            let kind = c.u8()?;
            c.skip(2)?;
            let (w, h) = (c.i32()?, c.i32()?);
            if w < 0 || h < 0 {
                return None;
            }
            if kind != 2 {
                c.skip(1 + 6 * 4 + 2)?;
                let pos = c.p;
                let renderer = c.u8()?;
                c.skip(4)?;
                if renderer == 3 || renderer == 4 {
                    fixes.push(pos);
                }
            }
            c.skip((w as usize).checked_mul(h as usize)?.checked_mul(3)?)?;
        }
    }
    for pos in fixes {
        body[pos] = 0; // LayerRendererType::Default
        body[pos + 1..pos + 5].fill(255);
    }
    Some(())
}

/// The wire layout's flags, inflated body and trailer (comparing levels from two compressors)
pub fn wire_contents(data: &[u8]) -> Option<(u16, Vec<u8>, Vec<u8>)> {
    let p = read_parts(data, true)?;
    Some((p.flags, p.body, p.trailer))
}

/// Cache layout -> 3.9.0 wire layout; `None` if `data` isn't a level
pub fn to_wire(data: &[u8]) -> Option<Vec<u8>> {
    let mut parts = read_parts(data, false)?;
    let after_name = 1 + parts.body[0] as usize;
    if after_name > parts.body.len() {
        return None;
    }
    parts.body.insert(after_name, 0); // empty author
    Some(write_parts(&parts, true))
}

/// 3.9.0 wire layout -> cache layout; `None` if `data` isn't a level this tree can read
pub fn from_wire(data: &[u8]) -> Option<Vec<u8>> {
    let mut parts = read_parts(data, true)?;
    let at = 1 + parts.body[0] as usize;
    let len = 1 + *parts.body.get(at)? as usize;
    if at + len > parts.body.len() {
        return None;
    }
    parts.body.drain(at..at + len);
    adapt_wire_body(&mut parts.body, parts.flags)?;
    Some(write_parts(&parts, false))
}

/// True if `data` starts like a level in the cache layout (or the wire layout: the signature is the same)
pub fn is_level(data: &[u8]) -> bool {
    data.len() > 9 && data[..8] == SIGNATURE.to_le_bytes() && data[8] == FILE_TYPE_LEVEL
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny cache-layout level: one 2x1 layer with the given renderer, the 1x1 sprite layer, one event
    fn sample(renderer: u8) -> Vec<u8> {
        let mut b = Vec::new();
        for s in ["Test", "next", "", "", "castle1", "music.j2b"] {
            b.push(s.len() as u8);
            b.extend_from_slice(s.as_bytes());
        }
        b.extend_from_slice(&[0; 10]); // ambient, weather, intensity, water, caption
        b.push(0); // palettes
        b.push(0); // extra tile sets
        b.extend_from_slice(&[0, 0]); // overrides
        b.push(1);
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(b"txt");
        b.extend_from_slice(&[0, 0, 0, 0]); // animated tiles
        b.push(2);
        b.push(0); // other layer
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&2i32.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&[0; 1 + 24 + 2]);
        b.push(renderer);
        b.extend_from_slice(&[1, 2, 3, 4]);
        b.extend_from_slice(&[0; 6]);
        b.push(2); // sprite layer
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&[0; 3]);
        b.extend_from_slice(&[0, 0, 1]); // empty event
        b.push(0); // off-grid events
        write_parts(&Parts { flags: 0, body: b, trailer: b"MLWP-trailer".to_vec() }, false)
    }

    #[test]
    fn round_trip() {
        let ours = sample(0);
        let wire = to_wire(&ours).unwrap();
        assert_eq!(u16::from_le_bytes([wire[9], wire[10]]), WIRE_VERSION);
        assert!(wire.ends_with(b"MLWP-trailer"));
        let back = from_wire(&wire).unwrap();
        let (a, b) = (read_parts(&ours, false).unwrap(), read_parts(&back, false).unwrap());
        assert_eq!(a.body, b.body);
        assert_eq!(a.trailer, b.trailer);
    }

    #[test]
    fn unknown_renderers_become_default() {
        let wire = to_wire(&sample(3)).unwrap();
        let back = read_parts(&from_wire(&wire).unwrap(), false).unwrap();
        let ours = read_parts(&sample(0), false).unwrap();
        // The only difference: renderer 3 -> 0 with a white colour
        let diff: Vec<usize> = (0..ours.body.len()).filter(|&i| ours.body[i] != back.body[i]).collect();
        assert_eq!(diff.len(), 4); // colour bytes 1..4 -> 255; the renderer byte was 0 in `ours` too
    }

    #[test]
    fn refuses_garbage() {
        assert!(from_wire(&sample(0)).is_none()); // no version field: flags read as version
        assert!(to_wire(b"not a level").is_none());
        let wire = to_wire(&sample(0)).unwrap();
        for n in 0..wire.len() - 12 {
            let _ = from_wire(&wire[..n]); // must not panic
        }
    }
}
