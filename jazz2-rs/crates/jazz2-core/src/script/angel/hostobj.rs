//! The host's own objects a script holds handles to and that live as long as it does (`jjPAL`, `jjSTREAM`,
//! `jjRNG`, `jjLAYER`, `jjPARTICLE`, `jjWEAPON`...): their plain properties, and the data behind their methods.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::types::{Object, Value};

/// A script-visible host object
#[derive(Debug)]
pub struct HostObj {
    /// its registered type
    pub ty: usize,
    /// what its plain properties hold, by property id (absent: the declaration's zero)
    pub fields: HashMap<usize, Value>,
    pub data: HostData,
}

#[derive(Debug, Clone, Default)]
pub enum HostData {
    #[default]
    Plain,
    /// 256 `jjPALCOLOR` values (`pal.color[i].red = x` writes into the one in place)
    Pal(Vec<Value>),
    /// the bytes, and how many of them were read
    Stream(Vec<u8>, usize),
    Rng(Box<Mt64>),
    /// a layer of the level (its index), or one a script made
    Layer(Option<usize>),
    /// `dictionary`
    Dict(std::collections::BTreeMap<String, Value>),
    /// `jjPIXELMAP`: width, height, palette indices
    Pixels(u32, u32, Vec<u8>),
    /// a HUD drawing call's canvas
    Canvas,
}

impl HostObj {
    pub fn new(ty: usize, data: HostData) -> Value {
        Value::Ref(Some(Rc::new(RefCell::new(Object::Host(Box::new(HostObj { ty, fields: HashMap::new(), data }))))))
    }

    /// An independent copy (value members included)
    pub fn copy(&self) -> HostObj {
        // a value member shared under several properties (a layer's texture settings) stays shared in the copy
        let mut made: Vec<(*const RefCell<Object>, Value)> = Vec::new();
        let fields = self
            .fields
            .iter()
            .map(|(k, v)| {
                let Value::Ref(Some(o)) = v else { return (*k, copy_value(v)) };
                if let Some((_, c)) = made.iter().find(|(p, _)| *p == Rc::as_ptr(o)) {
                    return (*k, c.clone());
                }
                let c = copy_value(v);
                made.push((Rc::as_ptr(o), c.clone()));
                (*k, c)
            })
            .collect();
        HostObj { ty: self.ty, fields, data: self.data.copy() }
    }
}

impl HostData {
    pub fn copy(&self) -> HostData {
        match self {
            HostData::Pal(c) => HostData::Pal(c.iter().map(copy_value).collect()),
            other => other.clone(),
        }
    }
}

/// A host value type's value, copied
pub fn copy_value(v: &Value) -> Value {
    if let Value::Ref(Some(o)) = v {
        if let Object::NativeValue { ty, fields } = &*o.borrow() {
            return Value::Ref(Some(Rc::new(RefCell::new(Object::NativeValue { ty: *ty, fields: fields.clone() }))));
        }
    }
    v.clone()
}

/// Runs `f` on the host object behind a value
pub fn with<R>(v: Option<&Value>, f: impl FnOnce(&mut HostObj) -> R) -> Option<R> {
    let Some(Value::Ref(Some(o))) = v else { return None };
    match &mut *o.borrow_mut() {
        Object::Host(h) => Some(f(h)),
        _ => None,
    }
}

// --- jjRNG --------------------------------------------------------------------------------------------------------

/// `std::mt19937_64`
#[derive(Clone, PartialEq)]
pub struct Mt64 {
    x: [u64; 312],
    i: usize,
}

impl std::fmt::Debug for Mt64 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mt64({})", self.i)
    }
}

impl Mt64 {
    pub fn new(seed: u64) -> Self {
        let mut x = [0u64; 312];
        x[0] = seed;
        for i in 1..312 {
            x[i] = 6_364_136_223_846_793_005u64.wrapping_mul(x[i - 1] ^ (x[i - 1] >> 62)).wrapping_add(i as u64);
        }
        Mt64 { x, i: 312 }
    }

    pub fn next(&mut self) -> u64 {
        if self.i >= 312 {
            for k in 0..312 {
                let y = (self.x[k] & 0xFFFF_FFFF_8000_0000) | (self.x[(k + 1) % 312] & 0x7FFF_FFFF);
                self.x[k] = self.x[(k + 156) % 312] ^ (y >> 1) ^ if y & 1 != 0 { 0xB502_6F5A_A966_19E9 } else { 0 };
            }
            self.i = 0;
        }
        let mut z = self.x[self.i];
        self.i += 1;
        z ^= (z >> 29) & 0x5555_5555_5555_5555;
        z ^= (z << 17) & 0x71D6_7FFF_EDA6_0000;
        z ^= (z << 37) & 0xFFF7_EEE0_0000_0000;
        z ^ (z >> 43)
    }
}

// --- jjPALCOLOR, jjPAL ------------------------------------------------------------------------------------------------

/// `ClampChannel()`
pub fn clamp_channel(v: f32) -> u8 {
    if v <= 0.0 {
        0
    } else if v >= 255.0 {
        255
    } else {
        (v + 0.5) as u8
    }
}

/// `BlendChannel()`: as JJ2+ 6.6d, the change is cut toward zero and not clamped (an opacity outside 0..1 wraps)
pub fn blend_channel(original: u8, target: u8, opacity: f32) -> u8 {
    (original as i32 + ((target as i32 - original as i32) as f32 * opacity) as i32) as u8
}

/// `RgbToHsl()`
pub fn rgb_to_hsl(c: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
    let mx = r.max(g.max(b));
    let mn = r.min(g.min(b));
    let l = (mx + mn) * 0.5;
    if mx == mn {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        p + (q - p) * 6.0 * t
    } else if t < 1.0 / 2.0 {
        q
    } else if t < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
        p
    }
}

/// `HslToRgb()`
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let (r, g, b) = if s <= 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        (hue_to_rgb(p, q, h + 1.0 / 3.0), hue_to_rgb(p, q, h), hue_to_rgb(p, q, h - 1.0 / 3.0))
    };
    [clamp_channel(r * 255.0), clamp_channel(g * 255.0), clamp_channel(b * 255.0)]
}

/// A `jjPALCOLOR` value's channels
pub fn color_of(v: Option<&Value>) -> [u8; 3] {
    if let Some(Value::Ref(Some(o))) = v {
        if let Object::NativeValue { fields, .. } = &*o.borrow() {
            if fields.len() >= 3 {
                return [fields[0].as_i64() as u8, fields[1].as_i64() as u8, fields[2].as_i64() as u8];
            }
        }
    }
    [0; 3]
}

/// Writes a `jjPALCOLOR` value in place
pub fn set_color(v: &Value, c: [u8; 3]) {
    if let Value::Ref(Some(o)) = v {
        if let Object::NativeValue { fields, .. } = &mut *o.borrow_mut() {
            for (f, x) in fields.iter_mut().zip(c) {
                *f = Value::Int(x as i64);
            }
        }
    }
}

/// `PaletteRange()`: JJ2+'s jjPAL ranges never write index 0 from a range that starts there (it starts at 1,
/// one entry shorter)
pub fn palette_range(start: u8, length: u8) -> (u8, u8) {
    if start == 0 {
        (1, length.wrapping_sub(1))
    } else {
        (start, length)
    }
}

/// `jjPAL::fill()` / `copyFrom()`: the range's colours (`(entry, index)`) blended towards `target(entry)`. The end
/// is 8-bit, as in JJ2+: a range reaching 256 or past is empty
pub fn blend_range(pal: &[Value], start: u8, length: u8, opacity: f32, target: impl Fn(usize) -> [u8; 3]) {
    let (start, length) = palette_range(start, length);
    let end = start.wrapping_add(length);
    for i in start..end {
        blend_at(pal, i as usize, opacity, target((i - start) as usize));
    }
}

/// Colour `i` blended towards `t`
pub fn blend_at(pal: &[Value], i: usize, opacity: f32, t: [u8; 3]) {
    let old = color_of(Some(&pal[i]));
    set_color(&pal[i], [blend_channel(old[0], t[0], opacity), blend_channel(old[1], t[1], opacity), blend_channel(old[2], t[2], opacity)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mersenne_twister() {
        // the C++ standard's check value: the 10000th number of a default-seeded std::mt19937_64
        let mut r = Mt64::new(5489);
        let mut last = 0;
        for _ in 0..10000 {
            last = r.next();
        }
        assert_eq!(last, 9_981_545_732_273_789_042);
    }

    #[test]
    fn colours() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), [255, 0, 0]);
        let (h, s, l) = rgb_to_hsl([0, 255, 0]);
        assert_eq!(hsl_to_rgb(h, s, l), [0, 255, 0]);
        assert_eq!(blend_channel(0, 255, 0.5), 127);
        assert_eq!(blend_channel(2, 9, 1.5), 12);
        assert_eq!(blend_channel(200, 9, 1.5), 170);
    }
}
