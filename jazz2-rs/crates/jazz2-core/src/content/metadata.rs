//! Actor metadata (`ContentResolver::RequestMetadata()`, `Content/Metadata/<path>.res`, JSON) and the
//! sprite sheets it names (`RequestGraphics()` / `RequestGraphicsAura()`, `Animations/<path>.aura`):
//! what the game logic takes from them — frame size and grid, frame count and duration, hot/cold/gun
//! spots, the per-pixel collision mask — not the pixels themselves.

use super::stream::{ReadError, Result};
use super::ContentFiles;
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

/// `ContentResolver::InvalidValue`
pub const INVALID_VALUE: i32 = i32::MAX;
/// `MaskAlphaThreshold`
pub const MASK_ALPHA_THRESHOLD: u8 = 40;

/// `Resources::FrameRect`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub offset_x: i16,
    pub offset_y: i16,
}

/// `GenericGraphicResource` (a loaded sheet)
#[derive(Clone, Debug, PartialEq)]
pub struct GenericGraphic {
    pub anim_duration: f32,
    pub frame_count: i32,
    pub frame_dimensions: (i32, i32),
    pub frame_configuration: (i32, i32),
    pub hotspot: (i32, i32),
    pub coldspot: (i32, i32),
    pub gunspot: (i32, i32),
    /// 1 bit per sheet pixel (LSB first), `mask_stride` pixels per row
    pub mask: Option<Vec<u8>>,
    pub mask_stride: i32,
    pub frame_rects: Vec<FrameRect>,
    /// The sheet's pixels as stored (`channels` bytes each; palette indices unless `true_color`), kept only
    /// when `Resources::keep_pixels` asks (drawing; the game logic needs the mask alone)
    pub pixels: Option<Rc<Vec<u8>>>,
    pub channels: u8,
    /// flag 0x01: RGBA, no palette
    pub true_color: bool,
    pub sheet_size: (u32, u32),
}

/// `DeferredGraphicResource`: an animation whose sheet is read the first time it is used
#[derive(Clone, Debug, PartialEq)]
pub struct DeferredGraphic {
    pub path: String,
    pub anim_duration: f32,
    pub frame_count: i32,
    pub has_anim_duration: bool,
    pub has_frame_count: bool,
}

/// `GraphicResource`: one animation state of a metadata
#[derive(Clone, Debug)]
pub struct Animation {
    /// `AnimState`
    pub state: i32,
    /// `AnimationLoopMode::Once`
    pub once: bool,
    pub palette_offset: u16,
    pub frame_offset: i32,
    pub frame_count: i32,
    pub anim_duration: f32,
    pub base: Option<Rc<GenericGraphic>>,
    /// index into `Metadata::deferred`
    pub deferred: Option<usize>,
    /// Extended: the JJ2 set and animation it was converted from (the players' only, `rabbit_anims`)
    pub jj2: Option<(u8, u8)>,
}

#[derive(Clone, Debug)]
pub struct Metadata {
    pub path: String,
    pub bounding_box: (i32, i32),
    /// sorted by state (the game binary-searches them)
    pub animations: Vec<Animation>,
    pub deferred: Vec<DeferredGraphic>,
    /// sound names (the samples are not loaded headless)
    pub sounds: Vec<String>,
    /// each sound's sample paths (under `Animations/`), for the game's audio
    pub sound_paths: std::collections::HashMap<String, Vec<String>>,
}

// jsoncpp's `Value::get()` conversions
fn get_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_u64().filter(|&u| u <= i64::MAX as u64).map(|u| u as i64)).or_else(|| {
            let f = n.as_f64()?;
            (f > i64::MIN as f64 && f <= i64::MAX as f64).then_some(f as i64)
        }),
        Value::Bool(b) => Some(*b as i64),
        _ => None,
    }
}
fn get_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}
fn get_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|i| i != 0).or_else(|| n.as_u64().map(|u| u != 0)),
        _ => None,
    }
}
/// `GetVector2iFromJson()`
fn vec2(v: &Value, default: (i32, i32)) -> (i32, i32) {
    if let Value::Array(a) = v {
        if let (Some(x), Some(y)) = (a.first().and_then(get_i64), a.get(1).and_then(get_i64)) {
            return (x as i32, y as i32);
        }
    }
    default
}

/// `JJ2Anims::ReadImageContent()`: the QOI-like image stream, `channels` bytes per pixel
pub fn read_image(src: &[u8], pos: &mut usize, width: usize, height: usize, channels: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; width * height * channels];
    let mut index = [[0u8; 4]; 64];
    let mut px = [0u8, 0, 0, 255];
    let mut run = 0;
    let byte = |pos: &mut usize| -> Result<u8> {
        let b = *src.get(*pos).ok_or_else(|| ReadError("image: unexpected end".into()))?;
        *pos += 1;
        Ok(b)
    };
    let mut p = 0;
    while p < out.len() {
        if run > 0 {
            run -= 1;
        } else {
            let b1 = byte(pos)?;
            if b1 == 0xFE {
                px[0] = byte(pos)?;
                px[1] = if channels >= 2 { byte(pos)? } else { 0 };
                px[2] = if channels >= 3 { byte(pos)? } else { 0 };
            } else if b1 == 0xFF {
                for c in &mut px {
                    *c = byte(pos)?;
                }
            } else {
                match b1 & 0xC0 {
                    0x00 => px = index[b1 as usize],
                    0x40 => {
                        px[0] = px[0].wrapping_add(((b1 >> 4) & 3).wrapping_sub(2));
                        px[1] = px[1].wrapping_add(((b1 >> 2) & 3).wrapping_sub(2));
                        px[2] = px[2].wrapping_add((b1 & 3).wrapping_sub(2));
                    }
                    0x80 => {
                        let b2 = byte(pos)? as i32;
                        let vg = (b1 & 0x3F) as i32 - 32;
                        px[0] = (px[0] as i32 + vg - 8 + ((b2 >> 4) & 0x0F)) as u8;
                        px[1] = (px[1] as i32 + vg) as u8;
                        px[2] = (px[2] as i32 + vg - 8 + (b2 & 0x0F)) as u8;
                    }
                    _ => run = b1 & 0x3F,
                }
            }
            let h = (px[0] as usize * 3 + px[1] as usize * 5 + px[2] as usize * 7 + px[3] as usize * 11) & 63;
            index[h] = px;
        }
        out[p..p + channels].copy_from_slice(&px[..channels]);
        p += channels;
    }
    Ok(out)
}

/// `RequestGraphicsAura()` (headless: no texture)
pub fn read_aura(d: &[u8], keep_pixels: bool) -> Result<GenericGraphic> {
    let bad = |s: &str| ReadError(format!("aura: {s}"));
    let u16_at = |p: usize| -> Result<u16> { d.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| bad("short")) };
    let u32_at = |p: usize| -> Result<u32> { d.get(p..p + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| bad("short")) };
    if d.len() < 16 {
        return Err(bad("short"));
    }
    let sig1 = u64::from_le_bytes(d[0..8].try_into().unwrap());
    let (sig2, version, flags) = (u16_at(8)?, d[10], d[11]);
    if sig1 != 0xB8EF_8498_E2BF_BBEF || sig2 != 0x208F || version != 2 || flags & 0x80 == 0 {
        return Err(bad("signature"));
    }
    let channels = d[12] as usize;
    let (fdx, fdy) = (u32_at(13)?, u32_at(17)?);
    let (fcx, fcy) = (d[21] as u32, d[22] as u32);
    let frame_count = u16_at(23)?;
    let anim_duration = u16_at(25)?;
    let spot = |p: usize, invalid: (i32, i32)| -> Result<(i32, i32)> {
        let (x, y) = (u16_at(p)?, u16_at(p + 2)?);
        Ok(if x != u16::MAX || y != u16::MAX { (x as i32, y as i32) } else { invalid })
    };
    let hotspot = spot(27, (0, 0))?;
    let coldspot = spot(31, (INVALID_VALUE, INVALID_VALUE))?;
    let gunspot = spot(35, (INVALID_VALUE, INVALID_VALUE))?;
    let mut pos = 39;
    let mut frame_rects = Vec::new();
    let (width, height) = if flags & 0x04 != 0 {
        let (w, h) = (u16_at(pos)? as u32, u16_at(pos + 2)? as u32);
        pos += 4;
        for _ in 0..frame_count {
            frame_rects.push(FrameRect {
                x: u16_at(pos)?,
                y: u16_at(pos + 2)?,
                w: u16_at(pos + 4)?,
                h: u16_at(pos + 6)?,
                offset_x: u16_at(pos + 8)? as i16,
                offset_y: u16_at(pos + 10)? as i16,
            });
            pos += 12;
        }
        (w, h)
    } else {
        (fdx * fcx, fdy * fcy)
    };
    let pixels = read_image(d, &mut pos, width as usize, height as usize, channels)?;
    let mask = (flags & 0x02 == 0).then(|| {
        let n = (width * height) as usize;
        let mut m = vec![0u8; n.div_ceil(8)];
        for i in 0..n {
            // (as the C++: a 3-channel image would read its alpha at i * 3 + 3)
            let alpha = match channels {
                1 => if pixels[i] != 0 { 255 } else { 0 },
                2 => pixels[i * 2 + 1],
                c => pixels.get(i * c + 3).copied().unwrap_or(0),
            };
            if alpha > MASK_ALPHA_THRESHOLD {
                m[i >> 3] |= 1 << (i & 7);
            }
        }
        m
    });
    Ok(GenericGraphic {
        anim_duration: anim_duration as f32 / 256.0,
        frame_count: frame_count as i32,
        frame_dimensions: (fdx as i32, fdy as i32),
        frame_configuration: (fcx as i32, fcy as i32),
        hotspot,
        coldspot,
        gunspot,
        mask,
        mask_stride: width as i32,
        frame_rects,
        pixels: keep_pixels.then(|| Rc::new(pixels)),
        channels: channels as u8,
        true_color: flags & 0x01 != 0,
        sheet_size: (width, height),
    })
}

/// Loaded metadata and sheets, shared as the C++ caches them
pub struct Resources<'a> {
    pub files: &'a ContentFiles,
    graphics: HashMap<String, Option<Rc<GenericGraphic>>>,
    metadata: HashMap<String, Rc<Metadata>>,
    /// keep the sheets' pixels (a windowed game)
    pub keep_pixels: bool,
}

impl<'a> Resources<'a> {
    pub fn new(files: &'a ContentFiles) -> Self {
        Resources { files, graphics: HashMap::new(), metadata: HashMap::new(), keep_pixels: false }
    }

    /// `RequestGraphics()` with `keepIndexed` (what metadata asks for)
    pub fn graphics(&mut self, path: &str) -> Option<Rc<GenericGraphic>> {
        let path = path.replace('\\', "/");
        if let Some(g) = self.graphics.get(&path) {
            return g.clone();
        }
        let g = if path.ends_with(".aura") {
            self.files.read(&format!("Animations/{path}")).and_then(|d| read_aura(&d, self.keep_pixels).ok()).map(Rc::new)
        } else {
            // the PNG + .res sheets: none of the shipped content uses them
            None
        };
        self.graphics.insert(path, g.clone());
        g
    }

    /// `RequestMetadata(path, false)`
    pub fn metadata(&mut self, path: &str) -> Option<Rc<Metadata>> {
        let path = path.replace('\\', "/");
        if let Some(m) = self.metadata.get(&path) {
            return Some(m.clone());
        }
        let data = self.files.read(&format!("Metadata/{path}.res"))?;
        if data.len() < 4 {
            return None;
        }
        let mut m = Metadata { path: path.clone(), bounding_box: (INVALID_VALUE, INVALID_VALUE), animations: Vec::new(), deferred: Vec::new(), sounds: Vec::new(), sound_paths: Default::default() };
        if let Ok(doc) = serde_json::from_slice::<Value>(&data) {
            m.bounding_box = vec2(&doc["BoundingBox"], (INVALID_VALUE, INVALID_VALUE));
            let deferred_default = get_bool(&doc["Deferred"]).unwrap_or(false);
            if let Value::Object(anims) = &doc["Animations"] {
                let count = anims.len();
                for (_, it) in anims {
                    let Some(asset) = it["Path"].as_str().filter(|s| !s.is_empty()) else { continue };
                    let once = get_i64(&it["Flags"]).is_some_and(|f| f & 1 != 0);
                    let palette_offset = get_i64(&it["PaletteOffset"]).filter(|&p| p >= 0).unwrap_or(0) as u16;
                    let frame_offset = get_i64(&it["FrameOffset"]).unwrap_or(0) as i32;
                    let frame_count = get_i64(&it["FrameCount"]);
                    let frame_rate = get_f64(&it["FrameRate"]);
                    let anim_duration = match frame_rate {
                        Some(r) if r > 0.0 => (1.0f32 / r as f32) * 5.0,
                        _ => -1.0,
                    };
                    let deferred = get_bool(&it["Deferred"]).unwrap_or(deferred_default) && m.deferred.len() < u16::MAX as usize;
                    let mut a = Animation {
                        state: 0,
                        once,
                        palette_offset,
                        frame_offset,
                        frame_count: 0,
                        anim_duration: 0.0,
                        base: None,
                        deferred: None,
                        jj2: super::rabbit_anims::rabbit_anim(asset),
                    };
                    if deferred {
                        a.deferred = Some(m.deferred.len());
                        m.deferred.push(DeferredGraphic {
                            path: asset.replace('\\', "/"),
                            anim_duration,
                            frame_count: frame_count.unwrap_or(0) as i32,
                            has_anim_duration: frame_rate.is_some(),
                            has_frame_count: frame_count.is_some(),
                        });
                    } else {
                        let Some(base) = self.graphics(asset) else { continue };
                        a.anim_duration = if frame_rate.is_some() { anim_duration } else { base.anim_duration };
                        a.frame_count = match frame_count {
                            Some(c) => c as i32,
                            None => base.frame_count - frame_offset,
                        };
                        if m.bounding_box == (INVALID_VALUE, INVALID_VALUE) {
                            m.bounding_box = (base.frame_dimensions.0 - 2, base.frame_dimensions.1 - 2);
                        }
                        a.base = Some(base);
                    }
                    match &it["States"] {
                        Value::Array(states) => {
                            for s in states {
                                if let Some(s) = get_i64(s) {
                                    let mut b = a.clone();
                                    b.state = s as i32;
                                    m.animations.push(b);
                                }
                            }
                        }
                        _ if count > 1 => {}
                        _ => m.animations.push(a),
                    }
                }
                m.animations.sort_by_key(|a| a.state);
            }
            if let Value::Object(sounds) = &doc["Sounds"] {
                for (k, v) in sounds {
                    if let Value::Array(p) = &v["Paths"] {
                        if !k.is_empty() && !p.is_empty() {
                            m.sounds.push(k.clone());
                            let paths = p.iter().filter_map(|x| if let Value::String(s) = x { Some(s.clone()) } else { None }).filter(|s| !s.is_empty()).collect();
                            m.sound_paths.insert(k.clone(), paths);
                        }
                    }
                }
            }
        }
        let m = Rc::new(m);
        self.metadata.insert(path, m.clone());
        Some(m)
    }
}
