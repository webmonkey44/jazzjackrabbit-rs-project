//! More of the JJ2+ API against the level: palettes, streams, random numbers, layers, timers, triggers, text,
//! the plain global properties... (`JJ2PlusDefinitions.cpp`; what moves the game itself is in [`super::host`])

use std::rc::Rc;

use super::host::{boolean, exc, flt, handle_id, int, player_in, string, Ctx, Pending, Timer};
use super::hostobj::{self as ho, blend_range, color_of, copy_value, rgb_to_hsl, set_color, with, HostData, HostObj, Mt64};
use super::jj2plus_api::{FUNCS, PROPS};
use super::paint::numbers_of;
use super::pixels;
use super::regex::Regex;
use super::types::*;
use super::vm::new_obj;
use crate::actors::player::Player;
use crate::actors::{state, Vec2};
use crate::level::{action, Level};
use crate::script::draw::{text_width, Appearance};
use crate::actors::DynActor;
use crate::script::object::{handling, st, Behavior, JjObj};
use crate::tiles::{Aabb, TileCollisionParams};

/// `ticks * 60 / 70` and back (JJ2 runs at 70 ticks a second)
const FPS: f32 = 60.0;

/// The declaration's zero value of property `prop`
pub(super) fn zero_of(prop: usize) -> Value {
    let mut words = PROPS[prop].2.split_whitespace().filter(|w| *w != "const");
    match words.next().unwrap_or("") {
        "bool" => Value::Bool(false),
        "float" => Value::F32(0.0),
        "double" => Value::F64(0.0),
        "string" => Value::Str(Rc::from("")),
        _ => Value::Int(0),
    }
}

/// The type of a function's first parameter (`push(uint16 value)`: `uint16`)
pub(super) fn first_param(func: usize) -> &'static str {
    let inner = FUNCS[func].3.split_once('(').map_or("", |x| x.1);
    let mut words = inner.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty() && *w != "const");
    words.next().unwrap_or("")
}

fn param_count(func: usize) -> usize {
    let inner = FUNCS[func].3.split_once('(').map_or("", |x| x.1);
    if inner.trim_start().starts_with(')') { 0 } else { inner.split(',').count() }
}

impl Ctx<'_> {
    // --- plain properties ---------------------------------------------------------------------------------------

    /// A plain property of a host object
    pub(super) fn field(&mut self, prop: usize, this: &Value) -> Value {
        if let Some(Some(v)) = with(Some(this), |o| o.fields.get(&prop).cloned()) {
            return v;
        }
        let (_, _, decl) = PROPS[prop];
        // a value member (`particle.pixel`) is made when first asked for and lives in the object
        let ty = decl.split_whitespace().next().unwrap_or("");
        if super::jj2plus::TEXTURE_TYPES.contains(&ty) {
            // one block behind all the layer's texture style settings: made once, under every one of them
            let t = super::jj2plus_api::TYPES.iter().position(|(n, _)| *n == ty).unwrap_or(0);
            let fields = vec![Value::F32(0.5), Value::F32(0.5), Value::Int(0), Value::Int(0), Value::Int(0), Value::Bool(false), Value::Int(192)];
            let v = new_obj(Object::NativeValue { ty: t, fields });
            let props: Vec<usize> = PROPS.iter().enumerate().filter(|(_, p)| p.1 == PROPS[prop].1 && super::jj2plus::TEXTURE_TYPES.contains(&p.2.split_whitespace().next().unwrap_or(""))).map(|(i, _)| i).collect();
            with(Some(this), |o| props.iter().for_each(|&i| { o.fields.insert(i, v.clone()); }));
            return v;
        }
        if let Some(t) = super::jj2plus_api::TYPES.iter().position(|(n, v)| *n == ty && *v) {
            let fields = PROPS.iter().enumerate().filter(|(_, p)| p.1 == ty).map(|(i, p)| layer_default(p.1, p.2).unwrap_or_else(|| zero_of(i))).collect();
            let v = new_obj(Object::NativeValue { ty: t, fields });
            with(Some(this), |o| o.fields.insert(prop, v.clone()));
            return v;
        }
        if let Some(Some(v)) = with(Some(this), |o| match &o.data {
            HostData::Pixels(w, _, _) if decl.ends_with("width") => Some(Value::Int(*w as i64)),
            HostData::Pixels(_, h, _) if decl.ends_with("height") => Some(Value::Int(*h as i64)),
            _ => None,
        }) {
            return v;
        }
        zero_of(prop)
    }

    /// `dictionary`: the values are kept as they came (numbers, strings, handles)
    pub(super) fn dict_call(&mut self, name: &str, this: Option<&Value>, a: &mut [Value]) -> Result<Value, Exception> {
        if name == "f" {
            let pairs = a.chunks_exact(2).map(|p| (string(p.first()), p[1].clone())).collect();
            return Ok(HostObj::new(super::host::type_index("dictionary"), HostData::Dict(pairs)));
        }
        let other = if name == "opAssign" { with(a.first(), |o| o.data.copy()) } else { None };
        let key = string(a.first());
        let r = with(this, |o| {
            if let Some(d) = other {
                o.data = d;
            }
            let HostData::Dict(d) = &mut o.data else { return None };
            Some(match name {
                "opAssign" => Value::Void,
                "set" => {
                    d.insert(key, a.get(1).cloned().unwrap_or_default());
                    Value::Void
                }
                "get" => {
                    let found = d.get(&key).cloned();
                    if let (Some(v), Some(slot)) = (&found, a.get_mut(1)) {
                        // a number goes out in the kind the variable has
                        *slot = match (&*slot, v) {
                            (Value::Int(_), Value::Bool(b)) => Value::Int(*b as i64),
                            (Value::Int(_), Value::F32(_) | Value::F64(_)) => Value::Int(v.as_f64() as i64),
                            (Value::F64(_), Value::Int(_) | Value::F32(_)) => Value::F64(v.as_f64()),
                            _ => v.clone(),
                        };
                    }
                    Value::Bool(found.is_some())
                }
                "opIndex" => d.get(&key).cloned().unwrap_or(Value::Ref(None)),
                "exists" => Value::Bool(d.contains_key(&key)),
                "isEmpty" | "empty" => Value::Bool(d.is_empty()),
                "getSize" | "size" => Value::Int(d.len() as i64),
                "delete" | "erase" => Value::Bool(d.remove(&key).is_some()),
                "deleteAll" | "clear" => {
                    d.clear();
                    Value::Void
                }
                "getKeys" => {
                    let items = d.keys().map(|k| Value::Str(Rc::from(k.as_str()))).collect();
                    new_obj(Object::Array { elem: DT::new(Ty::Str), items })
                }
                _ => return None,
            })
        });
        match r.flatten() {
            Some(Value::Void) if name == "opAssign" => Ok(this.cloned().unwrap_or_default()),
            Some(v) => Ok(v),
            None => self.missing(&format!("dictionary::{name}")),
        }
    }

    /// A tile's picture by the number scripts have for it
    fn tile_picture(&mut self, id: u16) -> Vec<u8> {
        let tm = &mut self.level.tile_map;
        let mut px = tm.tile_picture((tm.static_tile(id) & 0xfff) as i32);
        pixels::flip_tile(&mut px, id);
        px
    }

    /// Pastes the tiles of a layer into an image whose corner is at `left`, `top` of it
    fn paste_layer(&mut self, m: &mut pixels::Map, left: u32, top: u32, layer: i32) {
        if m.0 == 0 || m.1 == 0 || layer < 0 {
            return;
        }
        for ty in top / 32..=top.wrapping_add(m.1 - 1) / 32 {
            for tx in left / 32..=left.wrapping_add(m.0 - 1) / 32 {
                let id = self.level.tile_map.get_tile(layer, tx as i32, ty as i32);
                if id == 0 {
                    continue;
                }
                for (i, c) in self.tile_picture(id).into_iter().enumerate() {
                    let (x, y) = ((tx * 32 + i as u32 % 32).wrapping_sub(left), (ty * 32 + i as u32 / 32).wrapping_sub(top));
                    if x < m.0 && y < m.1 {
                        m.2[y as usize * m.0 as usize + x as usize] = c;
                    }
                }
            }
        }
    }

    /// `jjMASKMAP`: kept as an image of zeros and ones
    pub(super) fn mask_call(&mut self, func: usize, name: &str, this: Option<&Value>, a: &mut [Value]) -> Result<Value, Exception> {
        let id = a.first().map_or(0, |v| v.as_i64() as u16);
        Ok(match name {
            "f" => {
                let px = if first_param(func) == "uint16" {
                    let tm = &mut self.level.tile_map;
                    let mask = tm.tile_mask((tm.static_tile(id) & 0xfff) as i32);
                    let mut px: Vec<u8> = (0..1024).map(|i| mask[i >> 3] >> (i & 7) & 1).collect();
                    pixels::flip_tile(&mut px, id);
                    px
                } else {
                    vec![boolean(a.first()) as u8; 1024]
                };
                HostObj::new(super::host::type_index("jjMASKMAP"), HostData::Pixels(32, 32, px))
            }
            "opIndex" => {
                let (x, y) = (int(a.first()) as u32 as usize, int(a.get(1)) as u32 as usize);
                let on = with(this, |o| match &o.data {
                    HostData::Pixels(_, _, px) if x < 32 && y < 32 => px[y * 32 + x] != 0,
                    _ => false,
                });
                Value::Bool(on.unwrap_or(false))
            }
            "opAssign" => {
                if let Some(d) = with(a.first(), |o| o.data.copy()) {
                    with(this, |o| o.data = d);
                }
                this.cloned().unwrap_or_default()
            }
            "save" => {
                let px = with(this, |o| match &o.data {
                    HostData::Pixels(_, _, px) => Some(px.clone()),
                    _ => None,
                });
                let Some(Some(mut px)) = px.filter(|_| id & 0xfff != 0) else { return Ok(Value::Bool(false)) };
                if id & 0x1000 == 0 || boolean(a.get(1)) {
                    pixels::flip_tile(&mut px, id & 0x2000);
                    let mut mask = [0u8; 128];
                    px.iter().enumerate().filter(|(_, &c)| c != 0).for_each(|(i, _)| mask[i >> 3] |= 1 << (i & 7));
                    self.level.tile_map.set_tile_mask((id & 0xfff) as i32, &mask);
                }
                Value::Bool(true)
            }
            _ => return self.missing(&format!("jjMASKMAP::{name}")),
        })
    }

    /// `jjTilesFromTileset()`
    pub(super) fn add_tiles(&mut self, a: &[Value]) -> bool {
        let name = string(a.first()).to_ascii_lowercase();
        let (first, count) = (int(a.get(1)) as u32, int(a.get(2)) as u32);
        let Some(name) = name.strip_suffix(".j2t") else { return false };
        let tm = &mut self.level.tile_map;
        // the conversion adds the tile sets of an MLLE level already, its script asks for the same ones again
        let known = tm.tile_sets.get(self.s.added_tile_sets + 1).is_some_and(|p| p.offset as u32 == first && p.count as u32 == count && p.data.as_ref().is_some_and(|d| d.name.eq_ignore_ascii_case(name)));
        if known {
            self.s.added_tile_sets += 1;
            self.s.added_tiles += count;
            return true;
        }
        let Some(file) = tm.tile_sets.first().and_then(|p| p.data.as_ref()).map(|d| d.file.with_file_name(format!("{name}.j2t"))) else { return false };
        let Some(mut set) = std::fs::read(&file).ok().and_then(|f| crate::content::tileset::read_tileset(name, &f).ok()) else { return false };
        if first >= set.tile_count as u32 {
            return false;
        }
        let count = count.min(set.tile_count as u32 - first);
        if tm.tile_total() as u32 + count > 0x1000 {
            return false;
        }
        set.file = file;
        set.remap = a.get(3).and_then(|v| match v {
            Value::Ref(Some(o)) => match &*o.borrow() {
                Object::Array { items, .. } if items.len() >= 256 => Some(items[..256].iter().map(|i| i.as_i64() as u8).collect()),
                _ => None,
            },
            _ => None,
        });
        tm.add_tile_set(set, first as u16, count as u16);
        self.s.added_tile_sets += 1;
        self.s.added_tiles += count;
        true
    }

    /// `jjPIXELMAP`
    pub(super) fn pixel_call(&mut self, func: usize, name: &str, this: Option<&Value>, a: &mut [Value]) -> Result<Value, Exception> {
        let n = |i: usize| int(a.get(i));
        if name == "f" {
            // (what a texture shows is not read yet, in either engine)
            let map = match first_param(func) {
                "jjANIMFRAME" => {
                    let (i, table) = (super::host::native_id(a.first()), self.table());
                    let px = table.borrow_mut().pixels(i);
                    let m = table.borrow().frames.get(i as usize).map(|f| f.m).unwrap_or_default();
                    if px.is_empty() { pixels::new(0, 0) } else { (m.width as u32, m.height as u32, px.to_vec()) }
                }
                "uint16" => {
                    let id = a.first().map_or(0, |v| v.as_i64() as u16);
                    (32, 32, self.tile_picture(id))
                }
                "uint" if param_count(func) == 2 => pixels::new(n(0) as u32, n(1) as u32),
                "uint" => {
                    let layer = match a.get(4) {
                        Some(v @ Value::Ref(Some(_))) => with(Some(v), |o| match o.data {
                            HostData::Layer(i) => i.map_or(-1, |i| i as i32),
                            _ => -1,
                        })
                        .unwrap_or(-1),
                        Some(Value::Ref(None) | Value::Native(_)) => -1,
                        v => self.map_layer(v.map_or(4, |v| v.as_i64() as i32)),
                    };
                    let mut m = pixels::new(n(2) as u32, n(3) as u32);
                    self.paste_layer(&mut m, n(0) as u32, n(1) as u32, layer);
                    m
                }
                "TEXTURE" => pixels::new(256, 256),
                // JJ2+: a PNG (Extended: any picture file, its first frame); 1x1 when it can't be read
                "string" => {
                    let pal = self.palette_arg(a.get(1));
                    let threshold = a.get(2).map_or(1, |v| int(Some(v)) as u8);
                    match self.picture_file(&string(a.first())) {
                        Some(an) => {
                            let f = &an.frames[0];
                            (f.w, f.h, crate::script::images::to_indices(f, threshold, &mut |r, g, b| nearest(&pal, r, g, b)))
                        }
                        None => pixels::new(1, 1),
                    }
                }
                _ => pixels::new(0, 0),
            };
            return Ok(HostObj::new(super::host::type_index("jjPIXELMAP"), HostData::Pixels(map.0, map.1, map.2)));
        }
        if name == "save" && first_param(func) == "jjANIMFRAME" {
            let map = with(this, |o| match &o.data {
                HostData::Pixels(w, h, px) => Some((*w, *h, px.clone())),
                _ => None,
            });
            let Some(Some((w, h, px))) = map else { return Ok(Value::Bool(false)) };
            let to = a.first().filter(|v| !v.is_null()).map(|v| super::host::native_id(Some(v)));
            return Ok(Value::Bool(to.is_some_and(|t| self.table().borrow_mut().set_pixels(t, w, h, px))));
        }
        if name == "save" && first_param(func) == "string" {
            let map = with(this, |o| match &o.data {
                HostData::Pixels(w, h, px) => Some((*w, *h, px.clone())),
                _ => None,
            });
            let Some(Some((w, h, px))) = map else { return Ok(Value::Bool(false)) };
            let format = FUNCS[func].3.contains("IMAGE::Format").then(|| int(a.get(1)) as i32);
            let pal = self.palette_arg(a.get(if format.is_some() { 2 } else { 1 }));
            if w == 0 || h == 0 {
                return Ok(Value::Bool(false));
            }
            let frames = vec![px];
            let f = crate::script::images::Frames { w, h, frames: &frames, palette: &pal, fps: 10 };
            return Ok(Value::Bool(self.save_picture(&string(a.first()), format, &f)));
        }
        if name == "makeTexture" {
            // As JJ2+ 6.6d: any layer takes it (only a textured one shows it), and its texture reads TEXTURE::CUSTOM
            let map = with(this, |o| match &o.data {
                HostData::Pixels(256, 256, px) => Some(px.clone()),
                _ => None,
            });
            let Some(Some(px)) = map else { return Ok(Value::Bool(false)) };
            let layer = match a.first().filter(|v| !v.is_null()) {
                Some(v) => v.clone(),
                None => self.background_layer(),
            };
            with(Some(&layer), |o| o.fields.insert(LAYER_TEXTURE, Value::Int(CUSTOM_TEXTURE)));
            if let Some(i) = layer_index(&layer) {
                self.level.tile_map.set_custom_texture(i, Some(px));
            }
            return Ok(Value::Bool(true));
        }
        if name == "save" && first_param(func) == "uint16" {
            let map = with(this, |o| match &o.data {
                HostData::Pixels(32, 32, px) => Some(px.clone()),
                _ => None,
            });
            let id = n(0) as u16;
            let Some(Some(mut px)) = map.filter(|_| id & 0xfff != 0) else { return Ok(Value::Bool(false)) };
            // (JJ2 keeps the flipped picture of a tile apart, here they always look the same)
            if id & 0x1000 == 0 || boolean(a.get(1)) {
                pixels::flip_tile(&mut px, id & 0x2000);
                self.level.tile_map.paint_tile((id & 0xfff) as i32, &px);
            }
            return Ok(Value::Bool(true));
        }
        let other = match name {
            "opAssign" => with(a.first(), |o| o.data.copy()),
            "recolor" => a.first().and_then(|v| match v {
                Value::Ref(Some(o)) => match &*o.borrow() {
                    Object::Array { items, .. } => Some(HostData::Stream(items.iter().map(|i| i.as_i64() as u8).collect(), 0)),
                    _ => None,
                },
                _ => None,
            }),
            _ => None,
        };
        let r = with(this, |o| {
            if let ("opAssign", Some(d @ HostData::Pixels(..))) = (name, &other) {
                o.data = d.copy();
                return Some(None);
            }
            let HostData::Pixels(w, h, px) = &mut o.data else { return None };
            let mut m = (*w, *h, std::mem::take(px));
            let mut out = None;
            let known = match name {
                "opIndex" => {
                    out = Some(vec![pixels::index(&m, n(0), n(1)).map_or(0, |i| m.2[i]) as u32]);
                    true
                }
                "crop" => {
                    pixels::crop(&mut m, n(0) as u32, n(1) as u32, n(2) as u32, n(3) as u32);
                    true
                }
                "addBorders" => {
                    pixels::add_borders(&mut m, n(0) as i32, n(1) as i32, n(2) as i32, n(3) as i32, n(4) as u8);
                    true
                }
                "flip" => {
                    pixels::flip(&mut m, n(0) as i32);
                    true
                }
                "rotate" => {
                    pixels::rotate(&mut m);
                    true
                }
                "resize" => {
                    pixels::resize(&mut m, n(0) as u32, n(1) as u32);
                    true
                }
                "trim" => {
                    let four = param_count(func) > 1;
                    let cut = pixels::trim(&mut m, n(if four { 4 } else { 0 }) as u8);
                    out = four.then(|| cut.to_vec());
                    true
                }
                "recolor" => {
                    if let Some(HostData::Stream(map, _)) = &other {
                        m.2.iter_mut().for_each(|p| *p = map.get(*p as usize).copied().unwrap_or(*p));
                    }
                    true
                }
                _ => false,
            };
            (*w, *h, *px) = m;
            known.then_some(out)
        });
        match (r.flatten(), name) {
            (None, _) => self.missing(&format!("jjPIXELMAP::{name}")),
            (Some(Some(v)), "opIndex") => Ok(Value::Int(v[0] as i64)),
            (Some(out), _) => {
                for (slot, v) in a.iter_mut().zip(out.unwrap_or_default()) {
                    *slot = Value::Int(v as i64);
                }
                Ok(this.cloned().unwrap_or_default())
            }
        }
    }

    pub(super) fn set_field(&mut self, prop: usize, this: &Value, v: Value) {
        with(Some(this), |o| o.fields.insert(prop, v));
    }

    fn put(&self, o: &Value, name: &str, v: Value) {
        with(Some(o), |h| {
            let ty = super::jj2plus_api::TYPES[h.ty].0;
            if let Some(p) = PROPS.iter().position(|p| p.1 == ty && p.2.split_whitespace().last() == Some(name)) {
                h.fields.insert(p, v);
            }
        });
    }

    fn take(&self, o: &Value, name: &str) -> Value {
        with(Some(o), |h| {
            let ty = super::jj2plus_api::TYPES[h.ty].0;
            let p = PROPS.iter().position(|p| p.1 == ty && p.2.split_whitespace().last() == Some(name));
            p.map_or(Value::Void, |p| h.fields.get(&p).cloned().unwrap_or_else(|| zero_of(p)))
        })
        .unwrap_or(Value::Void)
    }

    /// The host's own persistent object number `id` of type `ty` (`jjWeapons[id]`, `jjCharacters[id]`)
    fn persistent(&mut self, ty: &'static str, id: i64) -> Value {
        if let Some(v) = self.s.persistent.get(&(ty, id)) {
            return v.clone();
        }
        let v = HostObj::new(super::host::type_index(ty), HostData::Plain);
        let yes = Value::Bool(true);
        if ty == "jjWEAPON" {
            // the values JJ2+ 6.6d has in a local game
            let pick = |ids: &[i64], x: i64, or: i64| Value::Int(if ids.contains(&id) { x } else { or });
            self.put(&v, "maximum", Value::Int(-1));
            self.put(&v, "multiplier", pick(&[6], 32, 1));
            self.put(&v, "defaultSample", yes);
            self.put(&v, "gemsLost", pick(&[4, 5, 7, 8, 9], 10, 3));
            self.put(&v, "gemsLostPowerup", pick(&[4, 5, 7, 8, 9], 10, 3));
            // MISSILE, POPCORN
            self.put(&v, "style", if id == 6 { Value::Int(2) } else { pick(&[4, 5, 7], 1, 0) });
            // ICE, RF, TOASTER, GUN8
            self.put(&v, "spread", Value::Int([0, 0, 0, 5, 0, 3, 8, 0, 7, 0][id as usize]));
            for (n, on) in [
                ("infinite", id == 1),
                ("replenishes", id == 1),
                ("replacedByShield", id == 1),
                ("replacedByBubbles", id == 6),
                ("comesFromGunCrates", (1..=6).contains(&id)),
                ("gradualAim", id == 8),
                ("allowed", id == 1),
                ("comesFromBirds", id == 1),
            ] {
                self.put(&v, n, Value::Bool(on));
            }
        } else if ty == "jjCHARACTER" && (0..3).contains(&id) {
            // Jazz, Spaz and Lori; birds and the frog have nothing of these
            for n in ["canHurt", "canRun", "morphBoxCycle"] {
                self.put(&v, n, Value::Bool(true));
            }
            let spaz = id == 1;
            self.put(&v, "airJump", Value::Int(if spaz { 2 } else { 1 }));
            self.put(&v, "groundJump", Value::Int([2, 3, 4][id as usize]));
            self.put(&v, "doubleJumpCountMax", Value::Int(spaz as i64));
            self.put(&v, "doubleJumpYSpeed", Value::F32(if spaz { -8.0 } else { 0.0 }));
            self.put(&v, "helicopterDurationMax", Value::Int(9_999_999));
            self.put(&v, "helicopterYSpeed", Value::F32(1.0));
        }
        self.s.persistent.insert((ty, id), v.clone());
        v
    }

    // --- palettes -------------------------------------------------------------------------------------------------

    pub(super) fn new_pal(&self, colors: Option<&[Value]>) -> Value {
        let c = match colors {
            Some(c) => c.iter().map(copy_value).collect(),
            None => (0..256).map(|_| self.palcolor([0; 3])).collect(),
        };
        HostObj::new(self.s.t.pal, HostData::Pal(c))
    }

    fn colors(&self, v: Option<&Value>) -> Vec<Value> {
        with(v, |o| match &o.data {
            HostData::Pal(c) => c.clone(),
            _ => Vec::new(),
        })
        .unwrap_or_default()
    }

    /// A palette argument's colours (the live palette's without one)
    pub(super) fn palette_arg(&self, v: Option<&Value>) -> [[u8; 3]; 256] {
        let mut c = self.colors(v);
        if c.len() != 256 {
            c = self.colors(Some(&self.s.palette.clone()));
        }
        let mut out = [[0u8; 3]; 256];
        for (o, v) in out.iter_mut().zip(c.iter()) {
            *o = color_of(Some(v));
        }
        out
    }

    /// The frames of a picture file a script names (any format: `script::images`)
    pub(super) fn picture_file(&self, name: &str) -> Option<crate::script::images::Animation> {
        crate::script::images::decode(&self.read_file(name)?)
    }

    fn copy_pal(&self, to: Option<&Value>, from: Option<&Value>) {
        for (d, s) in self.colors(to).iter().zip(self.colors(from)) {
            set_color(d, color_of(Some(&s)));
        }
    }

    pub(super) fn pal_call(&mut self, func: usize, name: &str, this: Option<&Value>, a: &[Value]) -> Result<Value, Exception> {
        if name == "f" {
            return Ok(self.new_pal(None));
        }
        let c = self.colors(this);
        if c.len() < 256 {
            return exc("not a palette");
        }
        let u = |i: usize| int(a.get(i)) as u8 as usize;
        let rgb = |i: usize| [int(a.get(i)) as u8, int(a.get(i + 1)) as u8, int(a.get(i + 2)) as u8];
        let from_color = first_param(func) == "jjPALCOLOR";
        Ok(match name {
            "get_color" => c[u(0)].clone(),
            "set_color" => {
                set_color(&c[u(0)], color_of(a.get(1)));
                c[u(0)].clone()
            }
            "opAssign" => {
                self.copy_pal(this, a.first());
                this.cloned().unwrap_or_default()
            }
            "opEquals" => Value::Bool(c.iter().zip(self.colors(a.first())).all(|(x, y)| color_of(Some(x)) == color_of(Some(&y)))),
            "reset" => {
                let backup = self.s.backup.clone();
                self.copy_pal(this, Some(&backup));
                Value::Void
            }
            "apply" => {
                let live = self.s.palette.clone();
                self.copy_pal(Some(&live), this);
                self.level.palette_applied = Some(c.iter().map(|c| color_of(Some(c))).collect());
                Value::Void
            }
            // JJ2+'s rules (st162-st164): `script::images::script_palette()`; a file it can't read changes nothing
            "load" => {
                let name = string(a.first());
                let Some(p) = self.read_file(&name).and_then(|d| crate::script::images::script_palette(&d, &name)) else { return Ok(Value::Bool(false)) };
                for (c, t) in c.iter().zip(p.iter()) {
                    set_color(c, *t);
                }
                Value::Bool(true)
            }
            // fill(r, g, b, opacity), fill(r, g, b, start, length, opacity) and the same with a colour
            // fill(r, g, b, opacity), fill(r, g, b, start, length, opacity) and the same with a colour; the whole
            // palette is the range 0, 255 in JJ2+ (indices 1..254)
            "fill" => {
                let (color, at) = if from_color { (color_of(a.first()), 1) } else { (rgb(0), 3) };
                let (start, length, opacity) = if a.len() > at + 1 { (u(at), u(at + 1), flt(a.get(at + 2))) } else { (0, 255, flt(a.get(at))) };
                blend_range(&c, start as u8, length as u8, opacity, |_| color);
                Value::Void
            }
            // JJ2+'s integer steps: c1 * (n - k) + c2 * k, over n (the length, or one less when inclusive); the index is
            // 8-bit, so a gradient past 255 goes on at 0
            "gradient" => {
                let (c1, c2, at) = if from_color { (color_of(a.first()), color_of(a.get(1)), 2) } else { (rgb(0), rgb(3), 6) };
                let (start, length, opacity, inclusive) = (u(at), u(at + 1), flt(a.get(at + 2)), boolean(a.get(at + 3)));
                if length > 0 {
                    let (start, length) = ho::palette_range(start as u8, length as u8);
                    let n = if inclusive { length as i32 - 1 } else { length as i32 };
                    for k in 0..length as i32 {
                        let step = |x: usize| if n <= 0 { c1[x] } else { ((c1[x] as i32 * (n - k) + c2[x] as i32 * k) / n) as u8 };
                        ho::blend_at(&c, start.wrapping_add(k as u8) as usize, opacity, [step(0), step(1), step(2)]);
                    }
                }
                Value::Void
            }
            "copyFrom" => {
                let (start, length, start2) = (u(0), u(1), u(2));
                // (one colour after the other, so a palette copied within itself is read as it changes; the source
                // index wraps around)
                let s = self.colors(a.get(3));
                if s.len() == 256 {
                    blend_range(&c, start as u8, length as u8, flt(a.get(4)), |k| color_of(Some(&s[(start2 + k) & 0xFF])));
                }
                Value::Void
            }
            // JJ2+ only looks at 16..255; the first of equally near colours wins
            "findNearestColor" => {
                let t = color_of(a.first());
                Value::Int(nearest(&self.palette_arg(this), t[0], t[1], t[2]) as i64)
            }
            _ => return self.missing(&format!("jjPAL::{name}")),
        })
    }

    pub(super) fn color_call(&mut self, name: &str, this: Option<&Value>, a: &[Value]) -> Result<Value, Exception> {
        let Some(this) = this else {
            return Ok(self.palcolor([int(a.first()) as u8, int(a.get(1)) as u8, int(a.get(2)) as u8]));
        };
        let c = color_of(Some(this));
        let (h, s, l) = rgb_to_hsl(c);
        let ch = |v: f32| Value::Int(ho::clamp_channel(v * 255.0) as i64);
        Ok(match name {
            "getHue" => ch(h),
            "getSat" => ch(s),
            "getLight" => ch(l),
            "setHSL" => {
                let f = |i: usize| (int(a.get(i)) & 0xFF) as f32 / 255.0;
                set_color(this, ho::hsl_to_rgb(f(0), f(1), f(2)));
                Value::Void
            }
            "swizzle" => {
                let pick = |i: usize| c.get(int(a.get(i)) as usize).copied().unwrap_or(c[i]);
                set_color(this, [pick(0), pick(1), pick(2)]);
                Value::Void
            }
            "opAssign" => {
                set_color(this, color_of(a.first()));
                this.clone()
            }
            "opEquals" => Value::Bool(c == color_of(a.first())),
            _ => return self.missing(&format!("jjPALCOLOR::{name}")),
        })
    }

    // --- streams, random numbers ------------------------------------------------------------------------------------

    /// `OpenScriptFile()`: a file beside the level or in the content or source folder, by a bare name
    pub(super) fn read_file(&self, name: &str) -> Option<Vec<u8>> {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
            return None;
        }
        if let Some(d) = self.s.files.get(&name.to_ascii_lowercase()) {
            return Some(d.clone());
        }
        std::fs::read(self.level.sound.script_file(name)?).ok()
    }

    pub(super) fn stream_call(&mut self, func: usize, name: &str, this: Option<&Value>, a: &mut [Value]) -> Result<Value, Exception> {
        let ty = super::host::type_index("jjSTREAM");
        let bytes = |v: Option<&Value>| {
            with(v, |o| match &o.data {
                HostData::Stream(b, at) => b[*at..].to_vec(),
                _ => Vec::new(),
            })
            .unwrap_or_default()
        };
        if name == "f" {
            let data = a.first().and_then(|f| self.read_file(&string(Some(f)))).unwrap_or_default();
            return Ok(HostObj::new(ty, HostData::Stream(data, 0)));
        }
        let kind = first_param(func);
        // appended bytes
        let add = match name {
            "write" if kind == "string" => Some(raw(&string(a.first())).into_owned()),
            "write" => Some(bytes(a.first())),
            "push" => Some(match kind {
                "string" | "jjSTREAM" => {
                    let b = if kind == "string" { raw(&string(a.first())).into_owned() } else { bytes(a.first()) };
                    [&(b.len() as u32).to_le_bytes()[..], &b].concat()
                }
                "float" => flt(a.first()).to_le_bytes().to_vec(),
                "double" => a.first().map_or(0.0, Value::as_f64).to_le_bytes().to_vec(),
                k => a.first().map_or(0, |v| if let Value::Bool(b) = v { *b as i64 } else { v.as_i64() }).to_le_bytes()[..size_of(k)].to_vec(),
            }),
            _ => None,
        };
        let r = with(this, |o| {
            let HostData::Stream(b, at) = &mut o.data else { return Err(Exception("not a stream".into())) };
            if let Some(add) = add {
                b.extend_from_slice(&add);
                return Ok(Value::Bool(true));
            }
            let left = b.len() - *at;
            // `count` bytes taken off the front
            let mut front = |count: usize| {
                (count <= b.len() - *at).then(|| {
                    let v = b[*at..*at + count].to_vec();
                    *at += count;
                    v
                })
            };
            let text = |b: &[u8]| Value::Str(Rc::from(text(b)));
            Ok(match name {
                "getSize" => Value::Int(left as i64),
                "isEmpty" => Value::Bool(left == 0),
                "clear" => {
                    b.clear();
                    *at = 0;
                    Value::Void
                }
                "discard" => Value::Bool(front(int(a.first()) as u32 as usize).is_some()),
                "get" => match front(int(a.get(1)) as u32 as usize) {
                    Some(v) => {
                        a[0] = if kind == "string" { text(&v) } else { HostObj::new(ty, HostData::Stream(v, 0)) };
                        Value::Bool(true)
                    }
                    None => Value::Bool(false),
                },
                "getLine" => {
                    let delim = raw(&string(a.get(1))).into_owned();
                    if left == 0 || delim.is_empty() {
                        return Ok(Value::Bool(false));
                    }
                    let rest = &b[*at..];
                    match rest.windows(delim.len()).position(|w| w == delim) {
                        Some(p) => {
                            a[0] = text(&rest[..p]);
                            *at += p + delim.len();
                            Value::Bool(true)
                        }
                        None => {
                            a[0] = text(rest);
                            *at = b.len();
                            Value::Bool(false)
                        }
                    }
                }
                "pop" => {
                    let v = match kind {
                        "string" | "jjSTREAM" => {
                            let len = b[*at..].get(..4).map_or(usize::MAX, |l| u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize);
                            if left < 4 || len > left - 4 {
                                return Ok(Value::Bool(false));
                            }
                            *at += 4;
                            let v = b[*at..*at + len].to_vec();
                            *at += len;
                            if kind == "string" { text(&v) } else { HostObj::new(ty, HostData::Stream(v, 0)) }
                        }
                        k => {
                            let Some(v) = front(size_of(k)) else { return Ok(Value::Bool(false)) };
                            let mut w = [0u8; 8];
                            w[..v.len()].copy_from_slice(&v);
                            let raw = u64::from_le_bytes(w);
                            match k {
                                "bool" => Value::Bool(raw != 0),
                                "float" => Value::F32(f32::from_bits(raw as u32)),
                                "double" => Value::F64(f64::from_bits(raw)),
                                "int8" => Value::Int(raw as i8 as i64),
                                "int16" => Value::Int(raw as i16 as i64),
                                "int" | "int32" => Value::Int(raw as i32 as i64),
                                _ => Value::Int(raw as i64),
                            }
                        }
                    };
                    a[0] = v;
                    Value::Bool(true)
                }
                _ => Value::Void,
            })
        });
        match name {
            "opAssign" => {
                let b = bytes(a.first());
                with(this, |o| o.data = HostData::Stream(b, 0));
                Ok(this.cloned().unwrap_or_default())
            }
            "save" => Ok(Value::Bool(self.save_file(&string(a.first()), &bytes(this)))),
            _ => r.unwrap_or_else(|| exc("not a stream")),
        }
    }

    /// `jjSTREAM::save()`: a `.asdat` file in the source folder, never anywhere else
    fn save_file(&self, name: &str, data: &[u8]) -> bool {
        self.save_as(name, "asdat", data)
    }

    /// A picture saved as a script asks (`jjPIXELMAP::save()`, `jjANIMATION::save()`): JJ2+'s own way without a
    /// format (a PNG of the first frame as JJ2+ writes it for one frame, else a GIF), else Extended's `IMAGE::Format`
    pub(super) fn save_picture(&self, name: &str, format: Option<i32>, f: &crate::script::images::Frames) -> bool {
        use crate::script::images::{gif, png, webp};
        let (data, ext) = match format {
            None if f.frames.len() == 1 => (png::encode(f, true), "png"),
            None | Some(0) => (gif::encode(f), "gif"),
            Some(1) => (png::encode(f, false), "png"),
            Some(2) => (webp::encode(f), "webp"),
            _ => return false,
        };
        self.save_as(name, ext, &data)
    }

    /// A file in the source folder, never anywhere else, its extension made `ext`
    fn save_as(&self, name: &str, ext: &str, data: &[u8]) -> bool {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
            return false;
        }
        let name = match name.rsplit_once('.') {
            Some((_, e)) if e.eq_ignore_ascii_case(ext) => name.to_string(),
            Some((stem, _)) => format!("{stem}.{ext}"),
            None => format!("{name}.{ext}"),
        };
        self.level.sound.script_dirs.last().is_some_and(|d| std::fs::write(d.join(name), data).is_ok())
    }

    pub(super) fn rng_call(&mut self, name: &str, this: Option<&Value>, a: &[Value]) -> Result<Value, Exception> {
        let seed = a.first().map_or(5489, Value::as_i64) as u64;
        let state = |v: Option<&Value>| {
            with(v, |o| match &o.data {
                HostData::Rng(r) => Some(r.clone()),
                _ => None,
            })
            .flatten()
        };
        if name == "f" {
            return Ok(HostObj::new(super::host::type_index("jjRNG"), HostData::Rng(Box::new(Mt64::new(seed)))));
        }
        let Some(mut r) = state(this) else { return exc("not a generator") };
        let out = match name {
            "opCall" => Value::Int(r.next() as i64),
            "opAssign" => {
                r = state(a.first()).unwrap_or(r);
                this.cloned().unwrap_or_default()
            }
            "opEquals" => Value::Bool(Some(&r) == state(a.first()).as_ref()),
            "seed" => {
                *r = Mt64::new(seed);
                Value::Void
            }
            "discard" => {
                for _ in 0..a.first().map_or(1, Value::as_i64) {
                    r.next();
                }
                Value::Void
            }
            _ => return self.missing(&format!("jjRNG::{name}")),
        };
        with(this, |o| o.data = HostData::Rng(r));
        Ok(out)
    }

    // --- layers -------------------------------------------------------------------------------------------------------

    /// `MapScriptLayer()`: the engine's index of JJ2 layer 1 to 8, or -1
    pub(super) fn map_layer(&mut self, jj2_layer: i32) -> i32 {
        self.level.tile_map.prepare_script_layers(self.level.original.as_mut());
        self.level.tile_map.map_jj2_layer(jj2_layer)
    }

    /// `CreateLayer()`: an empty layer that is not in the drawing order
    fn new_layer(&mut self, width: i32, height: i32) -> Value {
        self.map_layer(4);
        // scripts can make new layers all the time, so one that nothing refers to anymore is used again
        let unused = self.s.script_layers.iter().copied().find(|i| {
            self.level.tile_map.layers[*i].excluded && self.s.layers.get(i).is_some_and(|(v, _)| matches!(v, Value::Ref(Some(o)) if std::rc::Rc::strong_count(o) == 1))
        });
        let index = match unused {
            Some(i) => {
                self.s.layers.remove(&i);
                self.level.tile_map.layers[i] = crate::tiles::script_layer(width, height);
                i
            }
            None => {
                let i = self.level.tile_map.add_script_layer(width, height);
                self.s.script_layers.push(i);
                i
            }
        };
        self.layer(index as i32)
    }

    fn put_layer_speeds(&self, v: &Value, speeds: [f32; 6]) {
        for (n, x) in ["xSpeed", "ySpeed", "xAutoSpeed", "yAutoSpeed", "xOffset", "yOffset"].into_iter().zip(speeds) {
            self.put(v, n, Value::F32(x));
        }
    }

    /// `GetLayerProxy()`: the object bound to the level's layer `index`
    pub(super) fn layer(&mut self, index: i32) -> Value {
        let ty = super::host::type_index("jjLAYER");
        let Some(l) = usize::try_from(index).ok().and_then(|i| self.level.tile_map.layers.get(i)) else { return HostObj::new(ty, HostData::Layer(None)) };
        let i = index as usize;
        if let Some((v, _)) = self.s.layers.get(&i) {
            return v.clone();
        }
        let d = l.description.clone();
        let (w, h, tiles, map, real) = (l.width as i64, l.height as i64, l.visible, l.has_tile_map, real_width(l.width, d.repeat_x && l.has_tile_map));
        let model = |m: u8| match m {
            1 => 1,
            2 => 4,
            3 => 5,
            _ => 0,
        };
        let (mut mx, mut my) = (model(d.speed_model_x), model(d.speed_model_y));
        let mut speeds = [d.speed_x, d.speed_y, d.auto_speed_x, d.auto_speed_y, d.offset_x, d.offset_y];
        let mut sync = LayerSync::default();
        // the conversion changes some of it to get the same picture
        let number = (1..=8).find(|n| self.level.tile_map.map_jj2_layer(*n) == index).map(|n| n as usize - 1);
        let mut rotation = number.map_or((0, 0), |n| crate::content::level::LAYER_ROTATION[n]);
        let (mut mode, mut param, mut stars) = (0, 0, false);
        let layers = self.level.original.as_ref().map_or(&[][..], |o| &o.layers);
        let original = match number {
            Some(n) => layers.get(n),
            None => layers.iter().rev().find(|o| o.index == Some(i)),
        };
        if let Some(o) = original.filter(|o| (o.width as i64, o.height as i64) == (w, h)) {
            if mx <= 1 {
                speeds[0] = o.speeds[0];
            }
            if my <= 1 {
                speeds[1] = o.speeds[1];
            }
            (speeds[4], speeds[5]) = (o.speeds[4], o.speeds[5]);
            sync.base = (d.offset_x - o.speeds[4], d.offset_y - o.speeds[5]);
            (mode, param) = (o.sprite_mode as i64, o.sprite_param as i64);
            rotation = (o.rotation_angle, o.rotation_radius);
            stars = o.flags & 0x10 != 0;
        }
        if number == Some(7) && mx == 0 && my == 0 {
            (mx, my) = (1, 1);
        }
        let v = HostObj::new(ty, HostData::Layer(Some(i)));
        for (n, x) in [("width", w), ("widthReal", real), ("widthRounded", (real + 3) / 4), ("height", h), ("xSpeedModel", mx), ("ySpeedModel", my), ("textureSurface", (d.renderer_type >= SKY) as i64), ("rotationAngle", rotation.0 as i64), ("rotationRadiusMultiplier", rotation.1 as i64)] {
            self.put(&v, n, Value::Int(x));
        }
        self.put_layer_speeds(&v, speeds);
        for (n, x) in [("tileWidth", d.repeat_x), ("tileHeight", d.repeat_y), ("limitVisibleRegion", d.use_inherent_offset), ("hasTileMap", map), ("hasTiles", tiles)] {
            self.put(&v, n, Value::Bool(x));
        }
        // a sky has the level's texture settings: its color and stars (the alpha), as the converter keeps them
        if d.renderer_type >= SKY {
            stars |= d.color[3] > 0;
            self.set_fade_color(&v, d.color);
        }
        if stars {
            self.set_stars(&v);
        }
        with(Some(&v), |o| {
            o.fields.insert(LAYER_MODE, Value::Int(mode));
            o.fields.insert(LAYER_PARAM, Value::Int(param));
        });
        sync.last = self.layer_state(&v);
        self.s.layers.insert(i, (v.clone(), sync));
        v
    }

    fn set_fade_color(&mut self, v: &Value, color: [u8; 4]) {
        if let Some(p) = PROPS.iter().position(|p| p.1 == "jjLAYER" && p.2.ends_with(" warpHorizon")) {
            if let Value::Ref(Some(o)) = self.field(p, v) {
                if let Object::NativeValue { fields, .. } = &mut *o.borrow_mut() {
                    (0..3).for_each(|i| fields[2 + i] = Value::Int(color[i] as i64));
                }
            }
        }
    }

    fn set_stars(&mut self, v: &Value) {
        if let Some(p) = PROPS.iter().position(|p| p.1 == "jjLAYER" && p.2.ends_with(" warpHorizon")) {
            // (the shared texture settings block: `stars` is its flag)
            if let Value::Ref(Some(o)) = self.field(p, v) {
                if let Object::NativeValue { fields, .. } = &mut *o.borrow_mut() {
                    fields[5] = Value::Bool(true);
                }
            }
        }
    }

    /// `RememberSynced()`: what tells a change by the script from one by the engine
    fn layer_state(&self, v: &Value) -> LayerState {
        let f = |n: &str| self.take(v, n).as_f64() as f32;
        let i = |n: &str| self.take(v, n).as_i64();
        LayerState {
            x: (i("xSpeedModel"), f("xSpeed"), f("xAutoSpeed"), f("xOffset")),
            y: (i("ySpeedModel"), f("ySpeed"), f("yAutoSpeed"), f("yOffset")),
            mode: hidden(v, LAYER_MODE),
            param: hidden(v, LAYER_PARAM),
        }
    }

    /// `PushLayerProperties()`: what the script changed goes to the level's layer, the rest stays: the converted
    /// layer has values of its own for some of it
    fn push_layer(&mut self, index: usize, all: bool) {
        let Some((v, mut sync)) = self.s.layers.get(&index).cloned() else { return };
        let now = self.layer_state(&v);
        let b = |n: &str| self.take(&v, n).as_bool();
        let (rx, ry, lim, map, tiles) = (b("tileWidth"), b("tileHeight"), b("limitVisibleRegion"), b("hasTileMap"), b("hasTiles"));
        let untextured = self.take(&v, "textureSurface").as_i64() == 0;
        // how the script has it drawn as a texture effect
        let block = PROPS.iter().position(|p| p.1 == "jjLAYER" && p.2.split_whitespace().last() == Some("wave")).map_or(Value::Void, |p| self.field(p, &v));
        let slot = |i: usize| value_slot(&block, i);
        let texture = crate::content::level::LayerTexture {
            surface: self.take(&v, "textureSurface").as_i64() as u8,
            style: hidden(&v, LAYER_STYLE) as u8,
            param: (slot(0).as_f64() as f32, slot(1).as_f64() as f32),
            rgb: [slot(2).as_i64() as u8, slot(3).as_i64() as u8, slot(4).as_i64() as u8],
            option: slot(5).as_bool(),
            fade: slot(6).as_i64() as u8,
            ticks: self.ticks,
            inner_speed: (self.take(&v, "xInnerSpeed").as_f64() as f32, self.take(&v, "yInnerSpeed").as_f64() as f32),
            inner_auto_speed: (self.take(&v, "xInnerAutoSpeed").as_f64() as f32, self.take(&v, "yInnerAutoSpeed").as_f64() as f32),
        };
        if texture.surface != 0 && matches!(texture.style, crate::content::level::LayerTexture::TILE_MENU | crate::content::level::LayerTexture::WARP_HORIZON | crate::content::level::LayerTexture::TUNNEL | crate::content::level::LayerTexture::CYLINDER | crate::content::level::LayerTexture::REFLECTION) {
            let px = self.level.tile_map.layer_picture(index);
            self.level.tile_map.layer_indices.insert(index, px);
        }
        if texture.surface != 0 && texture.style == crate::content::level::LayerTexture::MENU && self.level.tile_map.menu_textures.is_empty() {
            // JJ2's menu pictures, from the original Data.j2d (as JJ2+ reads them)
            let items = self.level.sound.script_file("Data.j2d").and_then(|p| std::fs::read(p).ok()).and_then(|b| crate::content::import::data::items(&b));
            if let Some(items) = items {
                let find = |name: &str, size: usize| items.iter().find(|(n, d)| n == name && d.len() == size).map(|(_, d)| d.clone());
                if let (Some(a), Some(b), Some(c)) = (find("Menu.Texture.16x16", 256), find("Menu.Texture.32x32", 1024), find("Menu.Texture.128x128", 16384)) {
                    self.level.tile_map.menu_textures = [a, b, c].concat();
                }
            }
        }
        let Some(l) = self.level.tile_map.layers.get_mut(index) else { return };
        l.texture = texture;
        let d = &mut l.description;
        let auto_scrolled = &mut l.auto_scrolled;
        let axis = |(model, speed, auto, offset): Axis, last: Axis, out_model: &mut u8, out_speed: &mut f32, out_auto: &mut f32, out_offset: &mut f32, base: &mut f32, scrolled: &mut f32| {
            if all || (model, speed, auto) != (last.0, last.1, last.2) {
                if all || model != last.0 {
                    *out_model = match model {
                        1 => 1,
                        4 => 2,
                        5 => 3,
                        _ => 0,
                    };
                    *out_offset -= *base;
                    *base = 0.0;
                }
                let no_speed = model == 4 || model <= 1 && untextured && auto != 0.0;
                *out_speed = if no_speed { 0.0 } else { speed };
                *out_auto = if model == 4 { 0.0 } else { auto };
            }
            if all || offset != last.3 {
                // (the offset the script gives starts the auto scrolling over)
                *out_offset = offset + *base;
                *scrolled = 0.0;
            }
        };
        axis(now.x, sync.last.x, &mut d.speed_model_x, &mut d.speed_x, &mut d.auto_speed_x, &mut d.offset_x, &mut sync.base.0, &mut auto_scrolled.0);
        axis(now.y, sync.last.y, &mut d.speed_model_y, &mut d.speed_y, &mut d.auto_speed_y, &mut d.offset_y, &mut sync.base.1, &mut auto_scrolled.1);
        (d.repeat_x, d.repeat_y, d.use_inherent_offset) = (rx, ry, lim);
        use crate::script::draw::mode;
        if (all || (now.mode, now.param) != (sync.last.mode, sync.last.param)) && d.renderer_type < SKY {
            (d.renderer_type, d.color) = match now.mode as u32 {
                m if m == mode::TINTED as u32 => (TINTED, [now.param as u8, 0, 0, 255]),
                m if m == mode::BLEND_NORMAL as u32 => (0, [255, 255, 255, now.param as u8]),
                m if m == mode::TRANSLUCENT as u32 => (0, [255, 255, 255, 128]),
                _ => (0, [255; 4]),
            };
        }
        l.has_tile_map = map;
        l.visible = tiles && now.mode as u32 != mode::INVISIBLE as u32;
        sync.last = now;
        self.s.layers.insert(index, (v, sync));
    }

    /// `SyncLayerProperties()`, once a frame: what the script set goes to the level's layers
    pub(super) fn sync_layers(&mut self) {
        let indices: Vec<usize> = self.s.layers.keys().copied().collect();
        for i in indices {
            self.push_layer(i, false);
            // the engine moves the layers with an automatic speed itself, so reads have to stay live
            let (Some(l), Some((v, sync))) = (self.level.tile_map.layers.get(i), self.s.layers.get(&i)) else { continue };
            let (x, y) = (l.description.offset_x - sync.base.0, l.description.offset_y - sync.base.1);
            if (x, y) != (sync.last.x.3, sync.last.y.3) {
                let v = v.clone();
                self.put(&v, "xOffset", Value::F32(x));
                self.put(&v, "yOffset", Value::F32(y));
                if let Some((_, sync)) = self.s.layers.get_mut(&i) {
                    (sync.last.x.3, sync.last.y.3) = (x, y);
                }
            }
        }
    }

    fn layer_array(items: Vec<Value>) -> Value {
        new_obj(Object::Array { elem: DT::handle_of(Ty::Native(super::host::type_index("jjLAYER"))), items })
    }

    /// `jjLayerOrderSet()`
    fn set_layer_order(&mut self, order: Option<&Value>) -> bool {
        let items = match order {
            Some(Value::Ref(Some(o))) => match &*o.borrow() {
                Object::Array { items, .. } => items.clone(),
                _ => return false,
            },
            _ => return false,
        };
        let sprite = self.map_layer(4);
        let order: Option<Vec<usize>> = items.iter().map(layer_index).collect();
        let Some(order) = order.filter(|o| o.iter().any(|&i| i as i32 == sprite)) else { return false };
        self.level.tile_map.set_layer_order(order);
        true
    }

    /// `jjLayersFromLevel()`
    fn layers_from_level(&mut self, a: &[Value]) -> Vec<Value> {
        let name = string(a.first());
        let ids: Vec<i64> = match a.get(1) {
            Some(Value::Ref(Some(o))) => match &*o.borrow() {
                Object::Array { items, .. } => items.iter().map(Value::as_i64).collect(),
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let adjust = int(a.get(2)) as u16;
        let path = self.level.sound.script_file(&name).filter(|_| name.to_ascii_lowercase().ends_with(".j2l"));
        let Some(source) = path.and_then(|p| crate::content::import::level::Level::open(&p)) else { return Vec::new() };
        let mut layers = Vec::new();
        for id in ids {
            let number = (id - 1 & 7) as usize;
            let (info, tiles) = source.script_layer(number, self.level.tile_map.animated_tiles.len()).unwrap_or_else(|| (crate::content::level::OriginalLayer { width: 1, height: 1, ..Default::default() }, vec![0]));
            let v = self.new_layer(info.width, info.height);
            self.put_layer_speeds(&v, info.speeds);
            let on = |bit: u32| info.flags & bit != 0;
            for (n, x) in [("tileWidth", on(1)), ("tileHeight", on(2)), ("limitVisibleRegion", on(4)), ("hasTileMap", info.used), ("hasTiles", info.used)] {
                self.put(&v, n, Value::Bool(x));
            }
            let real = real_width(info.width, on(1) && info.used);
            for (n, x) in [("textureSurface", on(8) as i64), ("rotationAngle", info.rotation_angle as i64), ("rotationRadiusMultiplier", info.rotation_radius as i64), ("widthReal", real), ("widthRounded", (real + 3) / 4)] {
                self.put(&v, n, Value::Int(x));
            }
            if on(0x10) {
                self.set_stars(&v);
            }
            if let Some(i) = layer_index(&v) {
                for (n, t) in tiles.into_iter().enumerate() {
                    let t = if t != 0 && t & 0x8000 == 0 { t.wrapping_add(adjust) } else { t };
                    self.level.tile_map.set_tile(i as i32, n as i32 % info.width, n as i32 / info.width, t);
                }
                self.push_layer(i, true);
            }
            layers.push(v);
        }
        layers
    }

    /// `MLLE::GetLayer(name)`
    fn mlle_layer(&mut self, name: &str) -> Value {
        self.map_layer(4);
        let layers = self.level.original.as_ref().map_or(&[][..], |o| &o.layers);
        // (two layers of one name: MLLE keeps the last one)
        let found = layers.iter().filter(|l| !name.is_empty() && l.name == name.as_bytes()).max_by_key(|l| l.order).and_then(|l| l.index);
        found.map_or(Value::Native(None), |i| self.layer(i as i32))
    }

    pub(super) fn layer_call(&mut self, name: &str, this: Option<&Value>, a: &[Value]) -> Result<Value, Exception> {
        let Some(this) = this else {
            if a.len() != 1 {
                // as in JJ2+ 6.6d: 8x8 if one of them makes no sense
                let (w, h) = (int(a.first()) as u32, int(a.get(1)) as u32);
                let ok = (1..=1023).contains(&w) && (1..=1023).contains(&h);
                return Ok(if ok { self.new_layer(w as i32, h as i32) } else { self.new_layer(8, 8) });
            }
            let from = a[0].clone();
            let (w, h) = (self.take(&from, "width").as_i64().max(1) as i32, self.take(&from, "height").as_i64().max(1) as i32);
            let v = self.new_layer(w, h);
            self.copy_layer(&v, Some(&from));
            if self.take(&v, "xSpeedModel").as_i64() == 1 && self.take(&v, "ySpeedModel").as_i64() == 1 {
                self.put(&v, "xSpeedModel", Value::Int(0));
                self.put(&v, "ySpeedModel", Value::Int(0));
            }
            if let (Some(old), Some(new)) = (layer_index(&from), layer_index(&v)) {
                self.level.tile_map.copy_layer_tiles(old, new);
                self.push_layer(new, true);
            }
            return Ok(v);
        };
        let index = with(Some(this), |o| match o.data {
            HostData::Layer(i) => i,
            _ => None,
        })
        .flatten();
        Ok(match name {
            "opAssign" => {
                self.copy_layer(this, a.first());
                this.clone()
            }
            "get_spriteMode" => Value::Int(hidden(this, LAYER_MODE)),
            "get_spriteParam" => Value::Int(hidden(this, LAYER_PARAM)),
            "get_textureStyle" => Value::Int(hidden(this, LAYER_STYLE)),
            "get_texture" => Value::Int(hidden(this, LAYER_TEXTURE)),
            "set_spriteMode" | "set_spriteParam" | "set_textureStyle" | "set_texture" => {
                let key = match name {
                    "set_spriteMode" => LAYER_MODE,
                    "set_spriteParam" => LAYER_PARAM,
                    "set_textureStyle" => LAYER_STYLE,
                    _ => LAYER_TEXTURE,
                };
                let v = Value::Int(int(a.first()));
                if key == LAYER_TEXTURE {
                    self.set_layer_texture(this, int(a.first()));
                } else {
                    with(Some(this), |o| o.fields.insert(key, v.clone()));
                }
                if name.starts_with("set_sprite") { v } else { Value::Void }
            }
            // only the sprite layer has masks, as with the global functions
            "maskedPixel" => Value::Bool(self.masked(int(a.first()) as i32, int(a.get(1)) as i32, 1, 1)),
            "maskedHLine" => {
                let n = int(a.get(1)) as i32;
                Value::Bool(n > 0 && self.masked(int(a.first()) as i32, int(a.get(2)) as i32, n, 1))
            }
            "maskedVLine" => {
                let n = int(a.get(2)) as i32;
                Value::Bool(n > 0 && self.masked(int(a.first()) as i32, int(a.get(1)) as i32, 1, n))
            }
            "maskedTopVLine" => {
                let (x, y, n) = (int(a.first()) as i32, int(a.get(1)) as i32, int(a.get(2)) as i32);
                Value::Int((0..n).find(|i| self.masked(x, y + i, 1, 1)).unwrap_or(n.saturating_add(1)) as i64)
            }
            "setXSpeed" | "setYSpeed" => {
                let axis = if name == "setXSpeed" { "x" } else { "y" };
                self.put(this, &format!("{axis}{}", if boolean(a.get(1)) { "AutoSpeed" } else { "Speed" }), Value::F32(flt(a.first())));
                Value::Void
            }
            "getXPosition" | "getYPosition" => {
                // where the layer is drawn in that player's view (JJ2+: -160, -140 for a layer of speed 0 at 640x480)
                let c = self.level.cameras[handle_id(a.first()).unwrap_or(0).clamp(0, 3) as usize];
                let (vw, vh) = (self.level.view_size.0 as f32, self.level.view_size.1 as f32);
                // as JJ2+ 6.6d (st181-st183): 0, 0 until the first frame is drawn (it gives where the layer was last
                // drawn, and nothing is drawn before the first onMain() has run), and always for layer 8 (the
                // background, drawn apart from the other seven, textured or not)
                let layer8 = index.is_some_and(|i| i as i32 == self.level.tile_map.map_jj2_layer(8));
                match index {
                    _ if self.ticks < 2 || layer8 => Value::F32(0.0),
                    Some(i) if vw > 0.0 && vh > 0.0 => {
                        self.push_layer(i, false);
                        let (x, y) = self.level.tile_map.layer_position(i, c.x - vw / 2.0, c.y - vh / 2.0, (vw, vh));
                        Value::F32(if name == "getXPosition" { x } else { y } + 70.0)
                    }
                    _ => {
                        let (at, axis) = if name == "getXPosition" { (c.x, "x") } else { (c.y, "y") };
                        let speed = self.take(this, &format!("{axis}Speed")).as_f64() as f32;
                        let offset = self.take(this, &format!("{axis}Offset")).as_f64() as f32;
                        Value::F32(at * speed + offset)
                    }
                }
            }
            // a layer repeated sideways is there more than once
            "tileGet" => Value::Int(index.map_or(0, |i| self.level.tile_map.get_tile(i as i32, self.layer_column(this, int(a.first())), int(a.get(1)) as i32)) as i64),
            "tileSet" => {
                let Some(i) = index else { return Ok(Value::Int(0)) };
                let tile = int(a.get(2)) as u16;
                let x = self.layer_column(this, int(a.first()));
                self.level.tile_map.set_tile(i as i32, x, int(a.get(1)) as i32, tile);
                Value::Int(tile as i64)
            }
            "generateSettableTileArea" => Value::Void,
            _ => return self.missing(&format!("jjLAYER::{name}")),
        })
    }

    fn layer_column(&self, layer: &Value, x: i64) -> i32 {
        let (w, real) = (self.take(layer, "width").as_i64(), self.take(layer, "widthReal").as_i64());
        (if x >= w && x < real && w > 0 { x % w } else { x }) as i32
    }

    /// All but the sprite mode, which stays as it is
    fn copy_layer(&self, to: &Value, from: Option<&Value>) {
        let (mode, param) = (hidden(to, LAYER_MODE), hidden(to, LAYER_PARAM));
        self.copy_fields(to, from);
        with(Some(to), |o| {
            o.fields.insert(LAYER_MODE, Value::Int(mode));
            o.fields.insert(LAYER_PARAM, Value::Int(param));
        });
    }

    /// The plain properties of another object of the type
    fn copy_fields(&self, to: &Value, from: Option<&Value>) {
        if from.is_some_and(|f| f.same_object(to)) {
            return;
        }
        if let Some(f) = with(from, |o| o.copy().fields) {
            with(Some(to), |o| o.fields = f);
        }
    }

    /// `jjLayerXSpeed[]` and its like: the property of the JJ2 layer number `id`
    fn layer_prop(&mut self, name: &str, set: bool, a: &[Value]) -> Option<Value> {
        let prop = match name {
            "Width" => "width",
            "WidthReal" => "widthReal",
            "WidthRounded" => "widthRounded",
            "Height" => "height",
            "XOffset" => "xOffset",
            "YOffset" => "yOffset",
            "XSpeed" => "xSpeed",
            "YSpeed" => "ySpeed",
            "XAutoSpeed" => "xAutoSpeed",
            "YAutoSpeed" => "yAutoSpeed",
            "HasTiles" => "hasTiles",
            "TileHeight" => "tileHeight",
            "TileWidth" => "tileWidth",
            "LimitVisibleRegion" => "limitVisibleRegion",
            _ => return None,
        };
        let index = self.map_layer(int(a.first()) as u8 as i32);
        let Ok(i) = usize::try_from(index) else {
            return Some(match prop {
                "hasTiles" | "tileHeight" | "tileWidth" | "limitVisibleRegion" => Value::Bool(set && boolean(a.get(1))),
                "width" | "widthReal" | "widthRounded" | "height" => Value::Int(0),
                _ => Value::F32(if set { flt(a.get(1)) } else { 0.0 }),
            });
        };
        let o = self.layer(index);
        if let (true, Some(v)) = (set, a.get(1)) {
            self.put(&o, prop, v.clone());
            self.push_layer(i, false);
            return Some(v.clone());
        }
        Some(self.take(&o, prop))
    }

    // --- masks ----------------------------------------------------------------------------------------------------------

    /// `IsRegionMasked()`
    pub(super) fn masked(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        solid(self.level, x, y, w, h)
    }

    // --- particles ---------------------------------------------------------------------------------------------------------

    pub(super) fn particle_get(&mut self, ty: &str, name: &str, id: i64) -> Value {
        // the members kept inside: the same particle, seen as one kind
        if ty == "jjPARTICLE" {
            let kind = match name {
                "pixel" | "fire" | "smoke" | "icetrail" | "spark" | "string" | "snow" | "rain" | "flower" | "star" | "leaf" | "tile" => format!("jjPARTICLE{}", name.to_ascii_uppercase()),
                _ => String::new(),
            };
            if !kind.is_empty() {
                return Value::Native(Some((super::host::type_index(&kind), id)));
            }
        }
        let Some(p) = self.s.particles.get(id) else { return Value::Int(0) };
        match name {
            "xPos" => Value::F32(p.x),
            "yPos" => Value::F32(p.y),
            "xSpeed" => Value::F32(p.xs),
            "ySpeed" => Value::F32(p.ys),
            "type" => Value::Int(p.ty as i64),
            "isActive" => Value::Bool(p.active),
            _ => {
                let (at, kind) = particle_field(ty, name);
                let d = &p.d;
                match kind {
                    1 => Value::Int(d[at] as i8 as i64),
                    2 => Value::Int(u16::from_le_bytes([d[at], d[at + 1]]) as i64),
                    3 => Value::Bool(d[at] != 0),
                    _ => Value::Int(d[at] as i64),
                }
            }
        }
    }

    pub(super) fn particle_set(&mut self, ty: &str, name: &str, id: i64, v: &Value) {
        let Some(p) = self.s.particles.get(id) else { return };
        let (f, i) = (v.as_f64() as f32, v.as_i64());
        match name {
            "xPos" => p.x = f,
            "yPos" => p.y = f,
            "xSpeed" => p.xs = f,
            "ySpeed" => p.ys = f,
            "type" => p.ty = i as u8,
            "isActive" => p.active = v.as_bool(),
            _ => match particle_field(ty, name) {
                (at, 2) => p.d[at..at + 2].copy_from_slice(&(i as u16).to_le_bytes()),
                (at, 3) => p.d[at] = v.as_bool() as u8,
                (at, _) => p.d[at] = i as u8,
            },
        }
    }

    pub(super) fn pixel_explosion(&mut self, at: (f32, f32), frame: u32, direction: i32, mode: i32) {
        let table = self.table();
        let mut table = table.borrow_mut();
        let Some(m) = table.frames.get(frame as usize).map(|f| f.m) else { return };
        let px = table.pixels(frame);
        self.s.particles.pixel_explosion(at, (m.width as i32, m.height as i32), &px, (m.hotspot.0 as i32, m.hotspot.1 as i32), direction, mode);
    }

    // --- the player ------------------------------------------------------------------------------------------------------

    /// Runs `f` with player `id` out of its slot (or the one whose callback this is) and the level
    pub(super) fn with_player<R>(&mut self, id: i64, f: impl FnOnce(&mut Player, &mut Level) -> R) -> Option<R> {
        if let Some(p) = self.me.as_deref_mut() {
            if p.player_index as i64 == id {
                return Some(f(p, self.level));
            }
        }
        let pid = *self.level.players.get(usize::try_from(id).ok()?)?;
        let mut actor = self.level.take_actor(pid)?;
        let r = actor.as_any().downcast_mut::<Player>().map(|p| f(p, self.level));
        self.level.put_actor(pid, actor);
        r
    }

    /// The `jjPLAYER` members that need more than the player's own fields
    pub(super) fn player_more(&mut self, name: &str, id: i64, a: &mut [Value]) -> Option<Value> {
        match name {
            // (a slot without a player never gets here: `Ctx::absent_player()`)
            "get_isInGame" => return Some(Value::Bool(true)),
            "get_teamRed" => return Some(Value::Bool(self.s.pwrap.get(&(id, "team")).map_or(0, Value::as_i64) == 1)),
            _ => {}
        }
        let k = |n: &str| {
            Some(match n {
                "Left" => action::LEFT,
                "Right" => action::RIGHT,
                "Up" => action::UP,
                "Down" => action::DOWN,
                "Fire" => action::FIRE,
                "Select" => action::CHANGE_WEAPON,
                "Jump" => action::JUMP,
                "Run" => action::RUN,
                _ => return None,
            })
        };
        let slot = id.clamp(0, 3) as usize;
        // kept for the script, not drawn yet
        match name {
            "get_spriteMode" => return Some(self.s.pwrap.get(&(id, "spriteMode")).cloned().unwrap_or(Value::Int(17))),
            "get_spriteParam" => return Some(self.s.pwrap.get(&(id, "spriteParam")).cloned().unwrap_or(Value::Int(0))),
            "set_spriteMode" | "set_spriteParam" => {
                let v = a.first().cloned().unwrap_or_default();
                self.s.pwrap.insert((id, if name == "set_spriteMode" { "spriteMode" } else { "spriteParam" }), v.clone());
                return Some(v);
            }
            _ => {}
        }
        if let Some(key) = name.strip_prefix("get_key").and_then(k) {
            return Some(Value::Bool(self.level.inputs[slot].pressed & (1 << key) != 0));
        }
        if let Some(key) = name.strip_prefix("set_key").and_then(k) {
            // OverridePlayerInput()
            let i = &mut self.level.inputs[slot];
            if boolean(a.first()) {
                i.pressed |= 1 << key;
            } else {
                i.pressed &= !(1 << key);
            }
            let held = |k: u32| i.pressed & (1 << k) != 0;
            let axis = |plus, minus| {
                if held(plus) {
                    1.0
                } else if held(minus) {
                    -1.0
                } else {
                    0.0
                }
            };
            match key {
                action::LEFT | action::RIGHT => i.movement.x = axis(action::RIGHT, action::LEFT),
                action::UP | action::DOWN => i.movement.y = axis(action::DOWN, action::UP),
                _ => {}
            }
            return a.first().cloned();
        }
        let warp = |fast: bool| if fast { crate::actors::player::warp_flags::FAST } else { 0 };
        Some(match name {
            // not in a Last Rabbit Standing game, no lap finished; outside of a race the first lap runs from the start
            "get_lrsLives" | "get_lapTimes" => Value::Int(-1),
            "get_lapTimeCurrent" => Value::Int(self.ticks as i64),
            // a local game's players have all privileges
            "hasPrivilege" => Value::Bool(true),
            // the speeds are JJ2's units, as a spring's
            "poleSpin" => {
                use crate::actors::player::LEGACY_FRAME_RATE_SCALE as S;
                let (xs, ys) = (flt(a.first()), flt(a.get(1)));
                let delay = int(a.get(2)).clamp(0, 0x7FFF_FFFF) as i32;
                self.with_player(id, |p, level| p.script_pole_spin(level, crate::actors::Vec2::new(xs * S, ys * S), delay));
                Value::Void
            }
            // as a spring of these speeds (JJ2's units; the converted springs carry them the same way). Each axis is a
            // spring of its own, the other axis kept; one left at 0 is stopped unless keepZeroSpeeds.
            "spring" => {
                let (xs, ys, keep, sample) = (flt(a.first()), flt(a.get(1)), boolean(a.get(2)), boolean(a.get(3)));
                let pos = self.with_player(id, |p, level| {
                    p.script_spring(level, xs, ys, keep);
                    p.base.pos
                })?;
                if sample && (xs != 0.0 || ys != 0.0) {
                    // SOUND::SPRING_SPRING1 sideways, COMMON_SPRING1 up, SPRING_BOING_DOWN down
                    let sound = if xs != 0.0 { 444 } else if ys < 0.0 { 163 } else { 443 };
                    self.play_sample(sound, Some((pos.x, pos.y)), 63, 0);
                }
                Value::Void
            }
            // read from what the player stands on, so it ends when the player leaves the platform
            "get_platform" => {
                let carrying = self.with_player(id, |p, _| p.carrying_object)?;
                Value::Int(self.level.script_platform_of(carrying) as i64)
            }
            "set_platform" => {
                if int(a.first()) == 0 {
                    self.with_player(id, |p, _| p.cancel_carrying_object(None));
                }
                Value::Int(int(a.first()))
            }
            // FLIGHT::NONE 0, FLYCARROT 1, AIRBOARD -1 are the player's modifier
            "get_fly" => {
                use crate::actors::player::Modifier;
                let m = self.with_player(id, |p, _| p.active_modifier)?;
                Value::Int(match m {
                    Modifier::Airboard => -1,
                    Modifier::Copter | Modifier::LizardCopter => 1,
                    Modifier::None => 0,
                })
            }
            "set_fly" => {
                use crate::actors::player::Modifier;
                let v = int(a.first()) as i32;
                let m = match v {
                    0 => Modifier::None,
                    -1 => Modifier::Airboard,
                    _ => Modifier::Copter,
                };
                self.with_player(id, |p, level| p.set_modifier(level, m));
                Value::Int(v as i64)
            }
            "freeze" => {
                let on = a.first().is_none_or(Value::as_bool);
                let p = player_in(&mut self.me, self.level, id)?;
                if on {
                    p.base.frozen_time_left = 180.0;
                    p.base.renderer.anim_paused = true;
                } else if p.base.frozen_time_left > 0.01 {
                    p.base.frozen_time_left = 0.01;
                }
                Value::Void
            }
            "set_ballTime" => {
                let v = int(a.first()) as i32;
                self.with_player(id, |p, level| p.set_tube_time(level, v as f32 * FPS / 70.0));
                Value::Int(v as i64)
            }
            "set_xOrg" | "set_yOrg" => {
                let v = flt(a.first());
                let p = player_in(&mut self.me, self.level, id)?;
                *(if name == "set_xOrg" { &mut p.checkpoint_pos.x } else { &mut p.checkpoint_pos.y }) = v;
                Value::F32(v)
            }
            // the fur colours are drawing only: what the script set is what it reads
            "get_fur" => Value::Int(self.s.fur.get(&id).copied().unwrap_or(0) as i64),
            "set_fur" => {
                self.s.fur.insert(id, int(a.first()) as u32);
                Value::Int(int(a.first()) as u32 as i64)
            }
            "furGet" => {
                let f = self.s.fur.get(&id).copied().unwrap_or(0).to_le_bytes();
                for (a, f) in a.iter_mut().zip(f) {
                    *a = Value::Int(f as i64);
                }
                Value::Void
            }
            "furSet" => {
                let f = [int(a.first()) as u8, int(a.get(1)) as u8, int(a.get(2)) as u8, int(a.get(3)) as u8];
                self.s.fur.insert(id, u32::from_le_bytes(f));
                Value::Void
            }
            "get_lighting" => Value::Int((self.level.ambient_light_target * 100.0 + 0.5) as u8 as i64),
            "set_lighting" => {
                let v = int(a.first()) as u8;
                self.with_player(id, |p, level| p.set_ambient_light(level, v as f32 / 100.0));
                Value::Int(v as i64)
            }
            "resetLight" => {
                let v = self.level.default_ambient_light;
                self.with_player(id, |p, level| p.set_ambient_light(level, v));
                Value::Int((v * 100.0 + 0.5) as u8 as i64)
            }
            "get_light" | "get_lightType" | "set_light" | "set_lightType" => {
                let v = a.first().map(Value::as_i64);
                let mut out = 0;
                self.with_player(id, |p, _| {
                    let l = &mut p.script_light;
                    match v {
                        Some(v) if name.ends_with("Type") => l.0 = v as u8,
                        Some(v) => l.1 = v as i8,
                        None => {}
                    }
                    out = if name.ends_with("Type") { l.0 as i64 } else { l.1 as i64 };
                });
                Value::Int(out)
            }
            "get_name" | "get_nameUnformatted" => Value::Str(self.s.names.get(&id).cloned().unwrap_or_else(|| Rc::from(format!("Player{id}")))),
            "setName" => {
                self.s.names.insert(id, Rc::from(string(a.first())));
                Value::Bool(true)
            }
            "offsetPosition" => {
                let (x, y) = (int(a.first()) as i32 as f32, int(a.get(1)) as i32 as f32);
                self.with_player(id, |p, level| p.warp_to_position(level, Vec2::new(p.base.pos.x + x, p.base.pos.y + y), warp(true)));
                Value::Bool(true)
            }
            "warpToTile" => {
                let (x, y) = (int(a.first()) as i32 * 32 + 16, int(a.get(1)) as i32 * 32 + 16);
                let fast = boolean(a.get(2));
                self.with_player(id, |p, level| p.warp_to_position(level, Vec2::new(x as f32, y as f32), warp(fast)));
                Value::Bool(true)
            }
            "warpToID" => {
                let (x, y) = self.level.warp_target(int(a.first()) as u8 as u32);
                if x < 0.0 || y < 0.0 {
                    return Some(Value::Bool(false));
                }
                let fast = boolean(a.get(1));
                self.with_player(id, |p, level| p.warp_to_position(level, Vec2::new(x, y), warp(fast)));
                Value::Bool(true)
            }
            "morphTo" => {
                // (birds cannot be played here)
                let ty = super::host::type_of_char(int(a.first()));
                let before = self.with_player(id, |p, _| p.player_type)?;
                let now = self.with_player(id, |p, level| {
                    if let Some(ty) = ty {
                        p.morph_to(level, ty);
                    }
                    p.player_type
                })?;
                self.morph_effect(id, before, now, a.get(1).map_or(true, |v| boolean(Some(v))));
                Value::Int(super::host::char_of(now))
            }
            // the next character (measured in JJ2+ 6.6d, st32): JAZZ, SPAZ, LORI, BIRD, FROG, BIRD2 and round again, or
            // JAZZ, SPAZ, LORI among the rabbits. The birds cannot be played here, so they are passed over.
            // JJ2+'s rules (not the same player, not in Single Player or Cooperative, not a team-mate without friendly
            // fire); scripts run in Single Player here (jjGameMode 0), so it is false
            // as the event with these parameters (noclip is "Become No-clip"); trigSample isn't done, nor by the event
            "suckerTube" => {
                let (xs, ys, center, noclip) = (int(a.first()) as i8 as f32, int(a.get(1)) as i8 as f32, boolean(a.get(2)), boolean(a.get(3)));
                self.with_player(id, |p, level| {
                    let at = p.base.pos;
                    p.enter_tube(level, at, xs, ys, noclip, center, center)
                });
                Value::Void
            }
            "isEnemy" => {
                let victim = match a.first() {
                    Some(Value::Native(Some((_, v)))) => *v,
                    _ => return Some(Value::Bool(false)),
                };
                // (jjGameMode: SINGLE 0, COOP 1; there are no teams to ask about in those)
                let game_mode = 0;
                Value::Bool(victim != id && game_mode >= 2)
            }
            "morph" => {
                let rabbits = boolean(a.first());
                let before = self.with_player(id, |p, _| p.player_type)?;
                let now = self.with_player(id, |p, level| {
                    let now = super::host::char_of(p.player_type);
                    let order: &[i64] = if rabbits { &[55, 89, 61] } else { &[55, 89, 61, 47] };
                    let next = order.iter().position(|&c| c == now).map_or(order[0], |i| order[(i + 1) % order.len()]);
                    if let Some(ty) = super::host::type_of_char(next) {
                        p.morph_to(level, ty);
                    }
                    p.player_type
                })?;
                self.morph_effect(id, before, now, a.get(1).map_or(true, |v| boolean(Some(v))));
                Value::Int(super::host::char_of(now))
            }
            "revertMorph" => {
                let before = self.with_player(id, |p, _| p.player_type)?;
                let now = self.with_player(id, |p, level| {
                    p.morph_to(level, p.player_type_original);
                    p.player_type
                })?;
                self.morph_effect(id, before, now, a.first().map_or(true, |v| boolean(Some(v))));
                Value::Int(super::host::char_of(now))
            }
            "limitXScroll" => {
                let (left, width) = (int(a.first()) as u16 as i32 * 32, int(a.get(1)) as u16 as i32 * 32);
                self.with_player(id, |p, level| level.limit_camera_view(p.base.pos, left, width));
                Value::Bool(true)
            }
            // the headless camera only moves in a warp; a game's follows these
            // (JJ2+: a bool axis is freed when true, else left as it is)
            "cameraFreeze" | "cameraUnfreeze" => {
                let at = |v: Option<&Value>| match v {
                    Some(Value::F32(f)) => *f,
                    v => if boolean(v) { f32::INFINITY } else { f32::NAN },
                };
                let ev = if name == "cameraFreeze" {
                    (at(a.first()), at(a.get(1)), !boolean(a.get(2)), boolean(a.get(3)))
                } else {
                    (f32::INFINITY, f32::INFINITY, false, a.first().map_or(true, |v| boolean(Some(v))))
                };
                if self.level.camera_fx.enabled {
                    self.level.camera_fx.overrides.push((slot, ev.0, ev.1, ev.2, ev.3));
                }
                if self.level.online_server {
                    self.with_player(id, |p, level| {
                        level.server_calls.push(crate::level::server::ServerCall::Override { player_index: p.player_index, x: ev.0, y: ev.1, top_left: ev.2 });
                    });
                }
                Value::Void
            }
            // (STRING::Size as a scale, by JJ2's fonts' widths: "Hello World" is 105 pixels SMALL (1), 151 MEDIUM (0),
            // 283 LARGE (2), measured)
            "showText" => {
                let size = |v: Option<&Value>| match v.map(|v| int(Some(v))) {
                    Some(0) => 1.44,
                    Some(2) => 2.7,
                    _ => 1.0,
                };
                if let Some(Value::Str(_)) = a.first() {
                    let text = crate::content::import::recode_string(&raw(&string(a.first())), false, false);
                    self.level.hud_event(crate::level::HudEvent::LevelText { text, whole: false, scale: size(a.get(1)) });
                } else {
                    self.level.show_level_text_scaled(int(a.first()) as u32, int(a.get(1)) as i32, '|', size(a.get(2)));
                }
                Value::Void
            }
            _ => return self.timer_call(name, id, a),
        })
    }

    fn timer_call(&mut self, name: &str, id: i64, a: &[Value]) -> Option<Value> {
        if name == "timerFunction" {
            let f = match a.first() {
                Some(Value::Str(s)) => self.func_named(s),
                Some(v @ Value::Func(Some(_))) => Some(v.clone()),
                _ => None,
            };
            self.s.timers.entry(id).or_default().callback = f;
            return Some(Value::Void);
        }
        let t: &mut Timer = self.s.timers.entry(id).or_default();
        let ticks = int(a.first()) as i32 as f32;
        Some(match name {
            "get_timerState" => Value::Int(t.state as i64),
            "get_timerPersists" => Value::Bool(t.persists),
            "set_timerPersists" => {
                t.persists = boolean(a.first());
                Value::Bool(t.persists)
            }
            "timerStart" => {
                t.left = ticks * FPS / 70.0;
                t.state = if boolean(a.get(1)) { 2 } else { 1 };
                Value::Int(t.state as i64)
            }
            "timerPause" => {
                t.state = 2;
                Value::Int(2)
            }
            "timerResume" => {
                t.state = 1;
                Value::Int(1)
            }
            "timerStop" => {
                t.left = 0.0;
                t.state = 0;
                Value::Int(0)
            }
            "get_timerTime" => Value::Int((t.left * 70.0 / FPS) as i32 as i64),
            "set_timerTime" => {
                t.left = ticks * FPS / 70.0;
                Value::Int(int(a.first()))
            }
            _ => return None,
        })
    }

    // --- objects ----------------------------------------------------------------------------------------------------------

    /// `findNearestPlayerEx()`: the player and the distance
    pub(super) fn nearest_player(&mut self, at: (f32, f32), max: i32) -> (i64, i32) {
        let mut best = max as f32 * max as f32;
        let mut nearest = -1;
        for i in 0..self.level.players.len() {
            let Some(p) = player_in(&mut self.me, self.level, i as i64) else { continue };
            let (dx, dy) = (p.base.pos.x - at.0, p.base.pos.y - at.1);
            let d = dx * dx + dy * dy;
            if d <= best {
                best = d;
                nearest = i as i64;
            }
        }
        (nearest, if nearest >= 0 { best.sqrt() as i32 } else { max })
    }

    /// `putOnGround()`: where the object's reference point lands
    pub(super) fn ground(&self, x: f32, mut y: f32, precise: bool) -> f32 {
        let step = if precise { 1.0 } else { 4.0 };
        let masked = |y: f32| !self.level.tile_map.is_box_empty(&Aabb { l: x, t: y, r: x + 1.0, b: y + 1.0 }, &mut TileCollisionParams::default());
        let up = masked(y);
        let mut searched = 0.0;
        while searched < 256.0 && if up { masked(y) } else { !masked(y + 1.0) } {
            y += if up { -step } else { step };
            searched += step;
        }
        y
    }

    /// `AddObjectFromEvent()`: the object JJ2's event `ev` makes, running the engine's own behavior
    pub(super) fn add_native(&mut self, ev: u8, x: f32, y: f32, creator: (u16, u32)) -> i64 {
        use crate::content::import::events;
        if events::needs_level(ev) {
            return 0;
        }
        let mut ids = Vec::new();
        let mut ctx = events::Ctx { tileset: &[], level_name: "", lighting_start: 0, tsf: true, token_text_ids: &mut ids };
        let (ty, params) = events::convert(&mut ctx, ev, 0);
        if ty == crate::event_type::EventType::EMPTY {
            return 0;
        }
        let Some(actor) = self.level.spawn_event_at(ty, &params, 0, x as i32, y as i32, crate::level::MAIN_PLANE_Z) else { return 0 };
        let slot = self.level.add_actor(actor);
        let id = self.level.register_script_object(slot) as i64;
        let Some(pos) = self.level.actor(slot).map(|a| a.base().pos) else { return id };
        let obj = JjObj { object_id: id as i16, x_org: pos.x, y_org: pos.y, creator_id: creator.0, creator_type: creator.1, ..self.preset(ev) };
        // a pickup a script adds stays where it is until something moves it, as JJ2's (st139)
        if let Some(c) = self.level.actor(slot).and_then(|a| a.as_any().downcast_mut::<crate::actors::collectible::Collectible>()) {
            c.make_untouched();
        }
        let mut n = NativeObj::new(obj, slot, pos);
        n.pull(self.level);
        self.s.natives.insert(id, n);
        id
    }

    /// `NativeShotObject()`: the jjOBJ of a player's shot (made the first time a script needs it), JJ2's bullet object
    /// for its weapon; the shot is out of its slot
    /// `jjOBJ::behave(BEHAVIOR::BULLET)` and the like: `LevelScriptLoader::RunNativeBehavior()` once
    pub(super) fn native_behave(&mut self, id: i64, behavior: u32) {
        let Some(o) = self.obj(id) else { return };
        let (ct, cid) = (o.creator_type, o.creator_id);
        let creator = if ct == 0 { self.obj(cid as i64).filter(|_| cid != 0).map(|c| (c.direction, c.x_speed)) } else { None };
        let table = self.table();
        let ticks = self.ticks;
        let Some(mut o) = self.obj(id).cloned() else { return };
        if behavior == crate::script::object::TNT_BEHAVIOR {
            use crate::script::object::TntStep;
            let step = crate::script::object::tnt_behavior(&mut o, &|i| Some(table.borrow().anim(i)));
            if let Some(x) = self.obj(id) {
                *x = o;
            }
            if step != TntStep::Nothing {
                self.tnt_step(id, step == TntStep::Blast);
            }
            return;
        }
        use crate::script::object::{EXPLOSION2_BEHAVIOR, EXPLOSION_BEHAVIOR};
        if behavior == EXPLOSION_BEHAVIOR || behavior == EXPLOSION2_BEHAVIOR {
            crate::script::object::explosion_behavior(&mut o, behavior == EXPLOSION2_BEHAVIOR, ticks, &|i| Some(table.borrow().anim(i)));
        } else {
            crate::script::object::bullet_behavior(&mut o, behavior, self.level, &|i| Some(table.borrow().anim(i)), ticks, creator);
        }
        if let Some(x) = self.obj(id) {
            *x = o;
        }
    }

    /// `BlastPlayers()`, measured in JJ2+ 6.6d (st39-st42): maxDistance is compared with the square of the distance, and
    /// the throw is half the horizontal distance, up to 8, away from the object (real JJ2+ stopped throwing a player after
    /// it had thrown them to the right once; not copied)
    pub(super) fn blast_players(&mut self, x: f32, y: f32, max: f32, src: Option<i64>) {
        // 1.24's Obj_fn_42e0b0: a blast of a player's (positive maxDistance) hurts the other players less than
        // 48 px away (whole pixels, 0x900) where players hurt each other; only the server decides it
        let creator = src.and_then(|id| self.obj(id)).filter(|o| o.creator_type == 32768 && max > 0.0).map(|o| o.creator_id as usize);
        let level = &mut *self.level;
        if let Some(creator) = creator.filter(|&c| level.players_harmful() && c < level.players.len()) {
            let attacker = player_in(&mut self.me, level, creator as i64).filter(|a| a.online.is_some()).map(|a| (a.base.id, a.online.as_ref().map_or(0, |o| o.team), a.base.pos.x));
            if let Some((aid, team, ax)) = attacker {
                let fx = |v: f32| ((v as f64) * 65536.0).round() as i32;
                for i in 0..level.players.len() {
                    if i == creator {
                        continue;
                    }
                    let hit = |t: &mut Player, level: &mut crate::level::Level| {
                        if t.online.is_some() {
                            let dx = (fx(x).wrapping_sub(fx(t.base.pos.x)) / 65536) as i64;
                            let dy = (fx(y).wrapping_sub(fx(t.base.pos.y)) / 65536) as i64;
                            if dx * dx + dy * dy < 0x900 {
                                t.hit_by_blast(level, aid, team, ax);
                            }
                        }
                    };
                    // (the player of a running callback is out of its slot)
                    if self.me.as_ref().is_some_and(|p| p.player_index as usize == i) {
                        if let Some(t) = self.me.as_deref_mut() {
                            hit(t, level);
                        }
                    } else {
                        let id = level.players[i];
                        if let Some(mut a) = level.take_actor(id) {
                            if let Some(t) = a.as_any().downcast_mut::<Player>() {
                                hit(t, level);
                            }
                            level.put_actor(id, a);
                        }
                    }
                }
            }
        }
        let reforged = level.is_reforged;
        let online = level.online_server;
        for i in 0..level.players.len() {
            if let Some(p) = player_in(&mut self.me, level, i as i64) {
                let (dx, dy) = (x - p.base.pos.x, y - p.base.pos.y);
                if dx * dx + dy * dy <= max {
                    p.apply_script_blast(reforged, -(dx * 0.5).clamp(-8.0, 8.0));
                    // MpLevelHandler::HandlePlayerPushed(): the client gets the new position and speed
                    if online {
                        p.notify_server(crate::level::server::PlayerEvent::Bumped);
                    }
                }
            }
        }
    }

    /// TNT's part that needs the engine (`RunTnt()`): the blast, or whether an object that triggersTNT (a jjOBJ, or one
    /// of the engine's enemies) less than 64 px away each way sets it off
    pub(super) fn tnt_step(&mut self, id: i64, blast: bool) {
        let Some((x, y)) = self.obj(id).map(|o| (o.x_pos, o.y_pos)) else { return };
        if blast {
            self.blast_players(x, y, 0x2400 as f32, Some(id));
            self.blast_objects(id, 0x2400);
            return;
        }
        let near = |ox: f32, oy: f32| {
            let (dx, dy) = ((x - ox) as i32, (y - oy) as i32);
            dx > -64 && dx < 64 && dy > -64 && dy < 64
        };
        let mut triggered = false;
        for other in 1..self.level.objects.count as i64 {
            if other == id || !self.obj_live(other) {
                continue;
            }
            if let Some(o) = self.obj(other).filter(|o| o.triggers_tnt) {
                if near(o.x_pos, o.y_pos) {
                    triggered = true;
                    break;
                }
            }
        }
        if !triggered {
            // (the engine's own: not script objects, nor those a script holds a jjOBJ of, tested above)
            for a in self.level.actors.clone() {
                if self.s.natives.values().any(|n| n.actor == a) {
                    continue;
                }
                let hit = self.level.actor(a).is_some_and(|o| {
                    let b = o.base();
                    !o.is_script_object() && o.is_enemy() && !b.has(crate::actors::state::IS_DESTROYED) && o.health() > 0 && near(b.pos.x, b.pos.y)
                });
                if hit {
                    triggered = true;
                    break;
                }
            }
        }
        if triggered {
            if let Some(o) = self.obj(id) {
                o.counter = 0;
                o.state = st::EXPLODE;
            }
        }
    }

    /// `LevelScriptLoader::AddBulletObject()`: `jjAddObject()` of a bullet with its own behavior, a script object flying
    /// by the emulated one, run once at once
    pub(super) fn add_bullet_object(&mut self, ev: u8, x: f32, y: f32, creator: (u16, u32)) -> i64 {
        let mut obj = self.preset(ev);
        if let Some(p) = self.s.presets.get(ev as usize).and_then(|p| p.clone()) {
            obj.copy_preset_from(&p);
        }
        let behavior = obj.behavior;
        let anims = Some(crate::script::anims::Source::Table(self.table()));
        let id = self.level.add_script_controlled_object(obj, x, y, behavior, anims) as i64;
        let Some(b) = self.obj(id) else { return 0 };
        (b.creator_id, b.creator_type) = creator;
        // (an explosion keeps the preset's state, st175)
        if !matches!(behavior, Behavior::Native(crate::script::object::EXPLOSION_BEHAVIOR | crate::script::object::EXPLOSION2_BEHAVIOR)) {
            b.state = st::START;
        }
        if let Behavior::Native(n) = behavior {
            self.native_behave(id, n);
        }
        id
    }

    /// `jjOBJ::fireBullet()` (`LevelScriptLoader::FireObjectBullet()`), measured in JJ2+ 6.6d: the object of the event at
    /// the gun spot of the shooter's frame (mirrored the other way round than drawn), made by the shooter
    /// (CREATOR::OBJECT) and facing its way, with the preset's speed and acceleration turned to that; it starts in
    /// STATE::START on the next behavior run
    pub(super) fn fire_object_bullet(&mut self, id: i64, ev: u8) -> i64 {
        let Some((frame, mut x, mut y, dir, me)) = self.obj(id).map(|o| (o.cur_frame, o.x_pos, o.y_pos, o.direction, o.object_id)) else { return 0 };
        if frame != 0 {
            if let Some(f) = crate::script::anims::Source::Table(self.table()).frame(frame) {
                let dx = f.gunspot.0 as i32 - f.hotspot.0 as i32;
                x += (if dir < 0 { dx } else { -dx }) as f32;
                y -= (f.gunspot.1 as i32 - f.hotspot.1 as i32) as f32;
            }
        }
        let scripted = self.s.presets.get(ev as usize).and_then(|p| p.as_ref()).is_some_and(|p| matches!(p.behavior, Behavior::Script(_)));
        let preset = self.preset(ev);
        let bid = if scripted || !matches!(preset.behavior, Behavior::Native(b) if crate::script::object::is_bullet_behavior(b)) {
            // as jjAddObject(eventID, x, y, id, CREATOR::OBJECT)
            let creator = (me as u16, 0);
            match self.add_from_preset(ev, x, y, creator) {
                Some(n) => n,
                None => self.add_native(ev, x, y, creator),
            }
        } else {
            // a bullet: a script object that flies by the emulated behavior
            let mut obj = preset;
            if let Some(p) = self.s.presets.get(ev as usize).and_then(|p| p.clone()) {
                obj.copy_preset_from(&p);
            }
            let behavior = obj.behavior;
            let anims = Some(crate::script::anims::Source::Table(self.table()));
            self.level.add_script_controlled_object(obj, x, y, behavior, anims) as i64
        };
        let Some(b) = self.obj(bid) else { return 0 };
        b.creator_id = me as u16;
        b.creator_type = 0; // CREATOR::OBJECT
        b.direction = dir;
        if matches!(b.behavior, Behavior::Native(n) if crate::script::object::is_bullet_behavior(n)) {
            b.x_speed = b.x_speed * dir as f32 + 0.0;
            b.x_acc = b.x_acc * dir as f32 + 0.0;
            b.state = st::START;
        }
        bid
    }

    /// `jjPLAYER::fireBullet()` (`LevelScriptLoader::FirePlayerBullet()`): the shot's jjOBJ id, 0 for none
    pub(super) fn player_fire_bullet(&mut self, player: i64, gun: u8, deplete: bool, require: bool, dir: u32, angle: Option<f32>) -> i64 {
        let Some(Some((slot, left))) = self.with_player(player, |p, level| p.script_fire_bullet(level, gun, deplete, require, dir, angle)) else {
            return 0;
        };
        let Some(mut shot) = self.level.take_actor(slot) else { return 0 };
        let id = self.native_shot(shot.as_mut());
        self.level.put_actor(slot, shot);
        let Some(id) = id else { return 0 };
        if let Some(n) = self.s.natives.get_mut(&id) {
            let o = &mut n.obj;
            o.state = st::START;
            o.direction = if left { -1 } else { 1 };
            // the preset's acceleration points the bullet's way; an upward bullet lives two thirds as long
            let acc = o.x_acc;
            if let Some(a) = angle {
                o.x_acc = acc * a.sin();
                o.y_acc = -acc * a.cos();
            } else if dir == 2 {
                o.x_acc = 0.0;
                o.y_acc = -acc;
                o.counter_end = (o.counter_end as i32 * 2 / 3) as u8;
            } else if left {
                o.x_acc = -acc;
            }
        }
        id
    }

    pub(super) fn native_shot(&mut self, shot: &mut DynActor) -> Option<i64> {
        let slot = shot.base().id;
        if let Some((&id, _)) = self.s.natives.iter().find(|(_, n)| n.actor == slot) {
            return Some(id);
        }
        let id = self.level.register_script_object(slot) as i64;
        if id <= 0 {
            return None;
        }
        // OBJECT::BLASTERBULLET..TOASTERBULLET are 1..6, FIREBALLBULLET 7, ELECTROBULLET 8; powered up 8 more
        let mut ev = match shot.shot_weapon() {
            Some(w @ 0..=5) => w + 1,
            Some(7) => 7,
            Some(8) => 8,
            _ => 0,
        };
        let (owner, strength, upgrades) = match shot.shot_data() {
            Some(s) => (s.owner, s.strength, s.upgrades),
            None => (None, 0, 0),
        };
        if ev != 0 && upgrades & 1 != 0 {
            ev += 8;
        }
        let pos = shot.base().pos;
        let owner = owner.and_then(|a| self.level.players.iter().position(|&p| p == a)).unwrap_or(0);
        let obj = JjObj {
            object_id: id as i16,
            x_org: pos.x,
            y_org: pos.y,
            creator_id: owner as u16,
            creator_type: 32768, // CREATOR::PLAYER
            state: st::FLY,
            anim_speed: strength,
            ..self.preset(ev)
        };
        let mut n = NativeObj::new(obj, slot, pos);
        n.pull_from(shot.base());
        self.s.natives.insert(id, n);
        Some(id)
    }

    /// `AddObjectFromPreset()`: a copy of the preset of the event when the script gave it a behavior, run at once
    /// `jjMusicFileName`: the level's own music until a script loads one (lower case)
    fn music_file_name(&self) -> String {
        match &self.s.music_name {
            Some(n) => n.clone(),
            None => {
                let p = &self.level.music_path;
                p.rsplit(['/', '\\']).next().unwrap_or(p).to_ascii_lowercase()
            }
        }
    }

    /// Whether there is music of that name to play (`ContentResolver::FindMusicPath()`: the content's Music folder or
    /// the game's own, case ignored)
    fn music_exists(&self, name: &str) -> bool {
        let dirs = &self.level.sound.script_dirs;
        let p = std::path::Path::new(name);
        if p.is_absolute() || name.split(['/', '\\']).any(|s| s == "..") {
            return false;
        }
        let music = dirs.first().map(|d| d.join("Music"));
        music.iter().chain(dirs.get(1)).any(|d| crate::content::import::find_ci(d, name).is_some_and(|f| f.is_file()))
    }

    pub(super) fn add_from_preset(&mut self, ev: u8, x: f32, y: f32, creator: (u16, u32)) -> Option<i64> {
        let preset = self.s.presets.get(ev as usize)?.as_ref()?;
        let Behavior::Script(i) = preset.behavior else { return None };
        let mut obj = JjObj::default();
        obj.copy_preset_from(preset);
        obj.event_id = ev;
        (obj.x_pos, obj.x_org, obj.y_pos, obj.y_org) = (x, x, y, y);
        (obj.creator_id, obj.creator_type) = creator;
        let anims = Some(crate::script::anims::Source::Table(self.table()));
        let id = self.level.host_script_object(obj, 0, anims) as i64;
        // JJ2 runs the behavior right away (the one of the JJ1 conversions doesn't know the object yet)
        match self.s.behaviors.get(i as usize).cloned() {
            Some(Value::Func(Some(f))) => self.s.pending.push_back(Pending::Behave(f.func, f.this.clone(), id)),
            Some(v @ Value::Ref(Some(_))) => self.s.pending.push_back(Pending::BehaveObject(v, id)),
            _ => {}
        }
        Some(id)
    }

    /// The engine's actor of a natively spawned object
    fn native_actor(&mut self, id: i64) -> Option<crate::level::ActorId> {
        let a = self.level.script_object(id as i32)?;
        self.s.natives.get(&id).filter(|n| n.actor == a).map(|_| a)
    }

    /// Runs `f` on the actor and the player `player` (as the one who hit it), then takes the objects' state back
    fn hit_native(&mut self, actor: crate::level::ActorId, player: Option<i64>, f: impl FnOnce(&mut DynActor, Option<&mut DynActor>, &mut Level)) {
        let Some(mut target) = self.level.take_actor(actor) else { return };
        match player {
            Some(idx) if self.me.as_ref().is_some_and(|p| p.player_index as i64 == idx) => {
                let me: &mut DynActor = &mut **self.me.as_mut().unwrap();
                f(&mut *target, Some(me), self.level);
            }
            Some(idx) => match self.level.players.get(idx as usize).copied().and_then(|pid| self.level.take_actor(pid).map(|a| (pid, a))) {
                Some((pid, mut p)) => {
                    f(&mut *target, Some(&mut *p), self.level);
                    self.level.put_actor(pid, p);
                }
                None => f(&mut *target, None, self.level),
            },
            None => f(&mut *target, None, self.level),
        }
        self.level.put_actor(actor, target);
        pull_natives(&mut self.s.natives, self.level);
    }

    /// `jjPLAYER::doesCollide()` and `jjOBJ::doesCollide(jjPLAYER@)`: the object's frame against the player's hitbox
    /// (about eight common pixels, one when `always`; the handling plays no part, as in JJ2+)
    pub(super) fn obj_touches_player(&mut self, obj: i64, player: i64, always: bool) -> bool {
        let Some(at) = self.obj(obj).map(|o| (o.cur_frame, o.x_pos as i32, o.y_pos as i32, o.direction as i32)) else { return false };
        let Some(b) = self.with_player(player, |p, _| p.base.aabb_inner) else { return false };
        let bx = (b.l as i32, b.t as i32, b.r as i32, b.b as i32);
        self.table().borrow_mut().collide_box(at, bx, always)
    }

    /// `GrantPickupEffect()`: what a pickup does besides its points (so far: food; drinks are 0xA3-0xA5, Pepsi, Coke
    /// and milk)
    fn grant_pickup_effect(&mut self, event_id: u8, player: i64) {
        if matches!(event_id, 0x8D..=0x93 | 0x9A..=0xB6) {
            self.with_player(player, |p, l| p.consume_food((0xA3..=0xA5).contains(&event_id), l.can_activate_sugar_rush()));
        }
    }

    /// `GetObjectHitForce()`: 1 buttstomping or in a sugar rush, -1 in a special move of a character that canHurt,
    /// -101 running fast into a frozen object, else 0
    pub(super) fn object_hit_force(&mut self, player: i64, target: Option<i64>) -> i32 {
        use crate::actors::player::SpecialMove;
        let frozen = target.and_then(|t| self.obj(t).map(|o| o.freeze > 0)).unwrap_or(false);
        let Some((rush, special, ty, speed)) = self.with_player(player, |p, _| {
            let v = p.base.speed;
            (p.sugar_rush_left > 0.0, p.current_special_move, p.player_type, (v.x * v.x + v.y * v.y).sqrt())
        }) else {
            return 0;
        };
        if rush || special == SpecialMove::Buttstomp {
            return 1;
        }
        let slot = ty as i64 - crate::actors::player::player_type::JAZZ as i64;
        if special != SpecialMove::None && (0..3).contains(&slot) {
            let c = self.persistent("jjCHARACTER", slot);
            if matches!(self.take(&c, "canHurt"), Value::Bool(true)) {
                return -1;
            }
        }
        if frozen && speed >= 9.0 {
            return -101;
        }
        0
    }

    fn add_score(&mut self, player: i64, points: u16) {
        self.with_player(player, |p, _| p.score += points as i32);
    }

    /// `ObjectHitByPlayer()`: `jjPLAYER::objectHit()` as JJ2+ handles it (measured in the real game)
    pub(super) fn object_hit_by_player(&mut self, target: i64, player: i64, force: i32, handling: u32) -> bool {
        const ENEMY: u32 = 0;
        const PICKUP: u32 = 5;
        const SPECIAL: u32 = 8;
        if handling != ENEMY && handling != SPECIAL && handling != PICKUP {
            return false;
        }
        let Some((scripted, event_id, points)) = self.obj(target).map(|o| (o.scripted_collisions, o.event_id, o.points)) else { return false };
        // The hooks take over SPECIAL and PICKUP objects of scripted collisions; the call itself then says false
        if scripted && handling != ENEMY {
            self.queue_hit(target, None, Some(player), force);
            return false;
        }
        let actor = self.native_actor(target);
        if handling == PICKUP {
            // Only what is a pickup by its event is collected
            if JjObj::from_preset(event_id, None).player_handling != PICKUP {
                return false;
            }
            if let Some(a) = actor {
                self.hit_native(a, Some(player), |t, p, level| {
                    if let Some(p) = p {
                        t.on_handle_collision(p, level);
                    }
                });
                return true;
            }
            self.add_score(player, points);
            self.grant_pickup_effect(event_id, player);
            if let Some(o) = self.obj(target) {
                o.behavior = Behavior::Native(4199984); // BEHAVIOR::EXPLOSION2
            }
            return true;
        }
        if force == 0 {
            return false;
        }
        if handling == SPECIAL {
            // What a SPECIAL object does is its own (crates break); the engine's actors take the attack as damage
            let Some(a) = actor else { return false };
            self.hit_native(a, Some(player), |t, p, level| crate::actors::decrease_health(t, level, 4, p));
            return true;
        }
        if let Some(a) = actor {
            self.hit_native(a, Some(player), |t, p, level| crate::actors::decrease_health(t, level, 4, p));
        } else {
            let Some(o) = self.obj(target) else { return false };
            if o.state == st::KILL || o.energy <= 0 {
                return false;
            }
            let energy = o.energy as i32 - 4;
            if energy <= 0 {
                o.energy = 0;
                o.state = st::KILL;
                self.add_score(player, points);
            } else {
                o.energy = energy as i8;
                o.just_hit = 5;
            }
        }
        // The player bounces off what they attacked (a buttstomp or sugar rush, or a frozen object run into)
        let bounce = match force {
            1 => Some((-70, -8.0)),
            -101 => Some((-10, -6.0)),
            _ => None,
        };
        if let Some((inv, ys)) = bounce {
            self.with_player(player, |p, _| {
                p.invulnerable_time = inv as f32 * 60.0 / 70.0;
                p.base.set(state::IS_INVULNERABLE, false);
                p.base.speed.y = ys;
            });
        }
        true
    }

    /// `ObjectHitByBullet()`: `jjOBJ::objectHit()`, `bullet` hitting `target`, as JJ2+ handles it
    /// `LevelScriptLoader::BlastObjects()`: `jjOBJ::blast(maxDistance, true)`'s objects, measured in JJ2+ 6.6d (st77, st78;
    /// 1.24's TNT, 0x42E0B0): every object (the blaster too) less than sqrt(|maxDistance|) whole pixels away that
    /// isBlastable. One of HANDLING::PICKUP is thrown away at half the distance a tick, up to 6 each way; one of
    /// HURTBYBULLET with energy loses ((|maxDistance| - d*d) * 8) / |maxDistance| + 1 of it. The engine's own enemies,
    /// which have no jjOBJ, take the same damage by where they are
    pub(super) fn blast_objects(&mut self, src: i64, max: i32) {
        const PICKUP: u32 = 5;
        const CREATOR_PLAYER: u32 = 32768;
        let r = (max as i64).abs();
        if r == 0 {
            return;
        }
        let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
        let Some((bx, by, creator)) = self.obj(src).map(|o| (fx(o.x_pos), fx(o.y_pos), (o.creator_id, o.creator_type))) else { return };
        let in_range = |x: i32, y: i32| {
            let (dx, dy) = (((bx - x) / 65536) as i64, ((by - y) / 65536) as i64);
            let d2 = dx * dx + dy * dy;
            (d2 < r).then_some(d2)
        };
        let player = (creator.1 == CREATOR_PLAYER).then_some(creator.0 as i64);
        let owner = player.filter(|&p| (p as usize) < self.level.players.len());
        // TNT's own (1.24's Obj_fn_42e0b0, st146, st149): of other TNT only the nearest is set off (4 damage, its counter
        // from 0), and the barrels break
        let tnt = self.obj(src).is_some_and(|o| o.event_id == 58);
        let mut nearest_tnt: Option<(i64, i64)> = None;
        for id in 1..self.level.objects.count as i64 {
            if !self.obj_live(id) {
                continue;
            }
            let Some(o) = self.obj(id) else { continue };
            let (x, y) = (fx(o.x_pos), fx(o.y_pos));
            let Some(d2) = in_range(x, y).filter(|_| o.blastable) else { continue };
            if tnt && o.event_id == 58 {
                if d2 < nearest_tnt.map_or(r, |n| n.1) {
                    nearest_tnt = Some((id, d2));
                }
                continue;
            }
            if tnt && is_barrel_event(o.event_id) {
                if o.state != st::KILL {
                    self.break_barrel(Some(src), id);
                }
                continue;
            }
            if o.player_handling == PICKUP {
                o.x_speed = -((bx - x) / 2).clamp(-0x60000, 0x60000) as f32 / 65536.0 + 0.0;
                o.y_speed = -((by - y) / 2).clamp(-0x60000, 0x60000) as f32 / 65536.0 + 0.0;
            }
            if o.bullet_handling != handling::HURT_BY_BULLET || o.state == st::KILL || o.energy <= 0 {
                continue;
            }
            let damage = (((r - d2) * 8) / r + 1) as i32;
            if let Some(a) = self.native_actor(id) {
                self.hit_native(a, owner, |t, p, level| crate::actors::decrease_health(t, level, damage, p));
                // (killed, it reads KILL at once as in JJ2, st149)
                if let Some(o) = self.obj(id) {
                    if o.energy <= 0 {
                        o.state = st::KILL;
                    }
                    crate_takes_hit(o);
                }
                continue;
            }
            let mut score = None;
            if let Some(o) = self.obj(id) {
                o.freeze = 0;
                o.just_hit = 5;
                let energy = o.energy as i32 - damage;
                if energy <= 0 {
                    o.energy = 0;
                    o.state = st::KILL;
                    score = Some(o.points);
                } else {
                    o.energy = energy as i8;
                }
                crate_takes_hit(o);
            }
            if let (Some(points), Some(p)) = (score, player) {
                self.add_score(p, points);
            }
        }
        if let Some(o) = nearest_tnt.and_then(|(id, _)| self.obj(id)) {
            o.energy = (o.energy as i32 - 4).max(0) as i8;
            o.state = st::EXPLODE;
            o.counter = 0;
        }
        // (in the level's own order; a hit may add actors)
        for a in self.level.actors.clone() {
            if self.s.natives.values().any(|n| n.actor == a) {
                continue;
            }
            let Some(d2) = self.level.actor(a).and_then(|o| {
                let b = o.base();
                let ok = !o.is_script_object() && !b.has(crate::actors::state::IS_DESTROYED) && o.is_enemy() && o.can_collide_with_shots()
                    && !b.has(crate::actors::state::IS_INVULNERABLE) && o.health() > 0;
                if ok { in_range(fx(b.pos.x), fx(b.pos.y)) } else { None }
            }) else { continue };
            let damage = (((r - d2) * 8) / r + 1) as i32;
            self.hit_native(a, owner, |t, p, level| crate::actors::decrease_health(t, level, damage, p));
        }
    }

    /// `LevelScriptLoader::BulletHitsObjects()` (Jazz2.exe 1.24: ObjectsUpdatePass(), 0x4282E0 and ObjectTakeDamage()):
    /// a flying object of HANDLING::PLAYERBULLET, before its behavior moves it, hits the first ENEMY or SPECIAL object
    /// in number order its frame touches (one common pixel in JJ2+ 6.6d, st75/st76; a laser, var[6] & 4, everything
    /// less than 16 px above or below ahead of it, and it goes on). One that causesRicochet throws it back first (unless
    /// var[6] & 6: then one without var[6] & 4 is gone); var[9] counts the throws, and once thrown it is only thrown
    /// again when var[10] > 7. A dying target stops it unharmed. 0 nothing hit, 1 done, 2 the bullet is gone
    pub(super) fn bullet_hits_objects(&mut self, bullet: i64) -> u8 {
        const PLAYER_BULLET: u32 = 1;
        const ENEMY: u32 = 0;
        const PICKUP: u32 = 5;
        const SPECIAL: u32 = 8;
        let Some((ph, state, var6)) = self.obj(bullet).map(|b| (b.player_handling, b.state, b.vars[6])) else { return 1 };
        if ph != PLAYER_BULLET || state == st::START || state == st::EXPLODE {
            return 1;
        }
        let laser = var6 & 4 != 0;
        let mut hit_any = false;
        let mut laser_ends = false;
        for id in 1..self.level.objects.count as i64 {
            if id == bullet || !self.obj_live(id) {
                continue;
            }
            let Some((h, ox, oy, ost, ric, ofr, odir, oev)) = self.obj(id).map(|o| (o.player_handling, o.x_pos, o.y_pos, o.state, o.causes_ricochet, o.cur_frame, o.direction, o.event_id)) else { continue };
            if h != ENEMY && h != SPECIAL && h != PICKUP {
                continue;
            }
            let Some((bx, by, bdir, bfr)) = self.obj(bullet).map(|b| (b.x_pos, b.y_pos, b.direction, b.cur_frame)) else { return 2 };
            let touches = if laser {
                (if bdir < 0 { ox <= bx } else { bx <= ox }) && (((by - oy) as f64 * 65536.0).round() as i64).abs() < 0x100000
            } else {
                bfr != 0 && ofr != 0 && self.table().borrow_mut().collide((bfr, bx as i32, by as i32, bdir as i32), (ofr, ox as i32, oy as i32, odir as i32), true)
            };
            if !touches {
                continue;
            }
            if h == PICKUP {
                // 1.24 (Obj_fn_4282e0): a still pickup gets half the bullet's speed (16.16, rounded to zero) and its
                // direction; the bullet goes on (st139)
                let Some((bxs, bys)) = self.obj(bullet).map(|b| (b.x_speed, b.y_speed)) else { return 2 };
                let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
                if let Some(o) = self.obj(id) {
                    if o.x_speed == 0.0 && o.y_speed == 0.0 {
                        o.x_speed = (fx(bxs) / 2) as f32 / 65536.0;
                        o.y_speed = (fx(bys) / 2) as f32 / 65536.0;
                        o.direction = bdir;
                    }
                }
                continue;
            }
            hit_any = true;
            if ost != st::KILL && is_barrel_event(oev) {
                // 1.24's ObjectTakeDamage() for the barrels (st147, st148): a laser breaks them (all in its line, then it
                // ends), a fire bullet ends on them, others are thrown back (one thrown lately ends instead)
                if laser {
                    self.break_barrel(Some(bullet), id);
                    laser_ends = true;
                    continue;
                }
                let (v9, v10) = self.obj(bullet).map_or((0, 0), |b| (b.vars[9], b.vars[10]));
                if var6 & 2 != 0 || (v9 != 0 && v10 < 8) {
                    if let Some(b) = self.obj(bullet) {
                        b.state = st::EXPLODE;
                    }
                } else {
                    self.ricochet(bullet);
                }
                return 1;
            }
            if ost != st::KILL {
                if ric {
                    if var6 & 6 == 0 {
                        let (v9, v10) = self.obj(bullet).map_or((0, 0), |b| (b.vars[9], b.vars[10]));
                        if v9 == 0 || v10 > 7 {
                            self.ricochet(bullet);
                        }
                    } else if var6 & 4 == 0 {
                        if let Some(b) = self.obj(bullet) {
                            b.remove = true;
                        }
                        return 2;
                    }
                }
                self.object_hit_by_bullet(bullet, id, h);
                if self.obj(bullet).map_or(true, |b| b.remove) {
                    return 2;
                }
            }
            if !laser {
                return 1;
            }
        }
        if laser_ends {
            if let Some(b) = self.obj(bullet) {
                b.state = st::EXPLODE;
            }
        }
        let exploding = self.obj(bullet).is_some_and(|b| b.state == st::EXPLODE);
        if hit_any || exploding {
            1
        } else {
            0
        }
    }

    /// 16.16 as JJ2: back by its speed, turned round, a new vertical speed from the random
    fn ricochet(&mut self, bullet: i64) {
        let r = self.level.rng.next_u32();
        let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
        if let Some(b) = self.obj(bullet) {
            let xs = fx(b.x_speed);
            b.x_pos = (fx(b.x_pos) - xs) as f32 / 65536.0;
            b.x_speed = -xs as f32 / 65536.0;
            b.x_acc = -b.x_acc + 0.0;
            b.direction = b.direction.wrapping_neg();
            let ys = ((r & 0x7FFF) as i32 - 0x3FFF) * 0x10 - fx(b.y_speed);
            b.y_speed = ys.clamp(-0x80000, 0x80000) as f32 / 65536.0;
            b.vars[10] = 0;
            b.vars[9] += 1;
        }
    }

    /// `BreakBarrel()`: a barrel broken by a laser or TNT: the engine's own breaks (its contents come out); one a script
    /// runs turns ACTION. The points go to the player who fired
    pub(super) fn break_barrel(&mut self, by: Option<i64>, barrel: i64) {
        const CREATOR_PLAYER: u32 = 32768;
        let creator = by.and_then(|b| self.obj(b)).map(|o| (o.creator_id, o.creator_type));
        let player = creator.filter(|c| c.1 == CREATOR_PLAYER).map(|c| c.0 as i64);
        if let Some(p) = player {
            if let Some(points) = self.obj(barrel).map(|o| o.points) {
                self.add_score(p, points);
            }
        }
        let owner = player.filter(|&p| (p as usize) < self.level.players.len());
        if let Some(a) = self.native_actor(barrel) {
            self.hit_native(a, owner, |t, p, level| crate::actors::decrease_health(t, level, i32::MAX, p));
            if let Some(o) = self.obj(barrel) {
                o.state = st::KILL;
            }
            return;
        }
        if let Some(o) = self.obj(barrel) {
            o.state = st::ACTION;
        }
    }

    pub(super) fn object_hit_by_bullet(&mut self, bullet: i64, target: i64, handling: u32) {
        const ENEMY: u32 = 0;
        const SPECIAL: u32 = 8;
        const CREATOR_PLAYER: u32 = 32768;
        if handling != ENEMY && handling != SPECIAL {
            return;
        }
        let Some((freeze, creator, damage, pierces)) = self.obj(bullet).map(|b| (b.freeze, (b.creator_id, b.creator_type), b.anim_speed, b.vars[6] & 16 != 0)) else { return };
        let player = (creator.1 == CREATOR_PLAYER).then_some(creator.0 as i64);
        let owner = player.filter(|&p| (p as usize) < self.level.players.len());
        // a bullet with a freeze (ICEBULLET 200, ICEBULLETPU 254, or any a script gave one) freezes for that many ticks
        // and does no damage, as 1.24 tests it (st137)
        let ice = freeze > 0;
        let Some(scripted) = self.obj(target).map(|o| o.scripted_collisions) else { return };
        let scripted = scripted && handling == SPECIAL && !ice;
        let mut hurt = false;
        if let Some(a) = self.native_actor(target) {
            if ice {
                self.hit_native(a, None, |t, _, _| {
                    let b = t.base_mut();
                    if b.has(state::CAN_BE_FROZEN) {
                        b.frozen_time_left = freeze as f32 * 60.0 / 70.0;
                    }
                });
            } else {
                self.hit_native(a, owner, |t, p, level| crate::actors::decrease_health(t, level, damage, p));
                hurt = true;
                // (killed, it reads KILL at once as in JJ2)
                if let Some(o) = self.obj(target).filter(|o| o.energy <= 0) {
                    o.state = st::KILL;
                }
            }
        } else {
            let mut score = None;
            if let Some(o) = self.obj(target) {
                if o.state != st::KILL && o.bullet_handling != handling::IGNORE_BULLET && o.bullet_handling == handling::HURT_BY_BULLET && o.energy > 0 {
                    if ice {
                        if o.freezable {
                            if o.state != st::FREEZE {
                                o.old_state = o.state;
                            }
                            o.state = st::FREEZE;
                            o.freeze = freeze;
                        }
                    } else {
                        o.freeze = 0;
                        let energy = o.energy as i32 - damage;
                        o.just_hit = 5;
                        hurt = true;
                        if energy <= 0 {
                            o.energy = 0;
                            o.state = st::KILL;
                            score = Some(o.points);
                        } else {
                            o.energy = energy as i8;
                        }
                    }
                }
            }
            if let (Some(points), Some(p)) = (score, player) {
                self.add_score(p, points);
            }
        }
        if scripted {
            // The hook decides what becomes of the bullet
            if hurt {
                if let Some(o) = self.obj(target) {
                    crate_takes_hit(o);
                }
            }
            self.queue_hit(target, Some(bullet), player, damage);
            return;
        }
        let Some((bh, ricochet)) = self.obj(target).map(|o| (o.bullet_handling, o.causes_ricochet)) else { return };
        if bh != handling::IGNORE_BULLET && (!pierces || bh == handling::DESTROY_BULLET) && !ricochet {
            if let Some(b) = self.obj(bullet) {
                b.state = st::EXPLODE;
            }
        }
        if hurt {
            if let Some(o) = self.obj(target) {
                crate_takes_hit(o);
            }
        }
    }

    /// `CallObjectHitHook()`, once the call is done: the method of the object's behavior class, else the global hook
    fn queue_hit(&mut self, obj: i64, bullet: Option<i64>, player: Option<i64>, force: i32) {
        let (o, p) = (self.s.t.obj, self.s.t.player);
        let args = vec![
            Value::Native(Some((o, obj))),
            Value::Native(bullet.map(|b| (o, b))),
            Value::Native(player.map(|i| (p, i))),
            Value::Int(force as i64),
        ];
        self.s.pending.push_back(Pending::Hit { obj, args });
    }

    /// What JJ2 has for an event
    pub(super) fn preset(&mut self, ev: u8) -> JjObj {
        let t = self.table();
        let mut t = t.borrow_mut();
        JjObj::from_preset(ev, Some((&mut *t, &|n| self.library(n))))
    }

    /// `HandOverNativeObjects()`: the script controls the objects it gave a behavior of its own
    pub(super) fn hand_over(&mut self) {
        let scripted = |n: &NativeObj| matches!(n.obj.behavior, Behavior::Script(_));
        let mut ids: Vec<i64> = self.s.natives.iter().filter(|(_, n)| scripted(n) && self.level.is_alive(n.actor)).map(|(&id, _)| id).collect();
        ids.sort_unstable();
        for id in ids {
            let n = self.s.natives.remove(&id).unwrap();
            if let Some(a) = self.level.actor(n.actor) {
                a.base_mut().state |= state::IS_DESTROYED;
            }
            let anims = Some(crate::script::anims::Source::Table(self.table()));
            self.level.host_script_object(n.obj, id as i32, anims);
        }
    }

    // --- global functions ---------------------------------------------------------------------------------------------------

    pub(super) fn global_more(&mut self, func: usize, name: &str, a: &mut [Value]) -> Option<Value> {
        for (p, set) in [("get_jjLayer", false), ("set_jjLayer", true)] {
            if let Some(n) = name.strip_prefix(p).filter(|n| !n.starts_with('s')) {
                return self.layer_prop(n, set, a);
            }
        }
        if let Some(v) = self.textured_bg_call(name, a) {
            return Some(v);
        }
        let vals = |v: &[&str]| v.iter().map(|s| Value::Str(Rc::from(*s))).collect::<Vec<_>>();
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let ticks = |v: Option<&Value>| int(v) as i32;
        Some(match name {
            "jjSin" => Value::F32(fixed((angle(a.first())).sin())),
            "jjCos" => Value::F32(fixed((angle(a.first())).cos())),
            "jjUnixTimeSec" => Value::Int(now() / 1000),
            "jjUnixTimeMs" => Value::Int(now()),
            "get_jjFPS" => Value::Int(60),
            "jjRegexIsValid" => Value::Bool(Regex::new(&string(a.first()), false).is_some()),
            "jjRegexMatch" | "jjRegexSearch" => {
                let results = param_count(func) == 4;
                let text = string(a.first());
                let Some(r) = Regex::new(&string(a.get(1)), boolean(a.get(if results { 3 } else { 2 }))) else { return Some(Value::Bool(false)) };
                let m = if name == "jjRegexMatch" { r.full(&text) } else { r.search(&text, 0) };
                if results {
                    let found: Vec<&str> = m.iter().flatten().map(|g| g.map_or("", |(x, y)| text.get(x..y).unwrap_or(""))).collect();
                    let items = vals(&found);
                    a[2] = new_obj(Object::Array { elem: DT::new(Ty::Str), items });
                }
                Value::Bool(m.is_some())
            }
            "jjRegexReplace" => {
                let text = string(a.first());
                let out = Regex::new(&string(a.get(1)), boolean(a.get(3))).map_or(text.clone(), |r| r.replace(&text, &string(a.get(2))));
                Value::Str(Rc::from(out))
            }
            "set_jjDifficulty" => {
                let v = ticks(a.first());
                if (0..=2).contains(&v) {
                    self.level.difficulty = v;
                }
                Value::Int(v as i64)
            }
            "get_jjLevelFileName" => Value::Str(Rc::from(format!("{}.j2l", self.level.level_name.rsplit('/').next().unwrap_or("").to_ascii_lowercase()))),
            "get_jjLevelName" => Value::Str(Rc::from(text(self.level.display_name.as_bytes()))),
            "set_jjLevelName" => {
                self.level.display_name = unicode(&string(a.first()));
                Value::Void
            }
            "get_jjMusicFileName" => Value::Str(Rc::from(self.music_file_name())),
            "get_jjTilesetFileName" => Value::Str(Rc::from(format!("{}.j2t", self.level.tileset_name.rsplit('/').next().unwrap_or("").to_ascii_lowercase()))),
            "get_jjHelpStrings" => Value::Str(Rc::from(text(self.level.get_level_text(int(a.first()) as u32, -1, '|').0.as_bytes()))),
            "set_jjHelpStrings" => {
                let (i, text) = (int(a.first()) as u32 as usize, unicode(&string(a.get(1))));
                // (the C++ grows the list; a script's stray index is not let fill the memory)
                if i < 4096 && (i < self.level.level_texts.len() || !text.is_empty()) {
                    if i >= self.level.level_texts.len() {
                        self.level.level_texts.resize(i + 1, String::new());
                    }
                    self.level.level_texts[i] = text.clone();
                }
                if self.level.online_server {
                    self.level.server_calls.push(crate::level::server::ServerCall::LevelText { id: i as u32, text });
                }
                Value::Void
            }
            "jjAlert" => {
                let text = string(a.first());
                self.level.hud_event(crate::level::HudEvent::LevelText { text, whole: false, scale: 1.0 });
                Value::Void
            }
            "jjChat" | "jjSpy" => {
                if super::host::log_enabled() {
                    eprintln!("{name}: {}", unicode(&string(a.first())));
                }
                Value::Void
            }
            "get_jjMaxHealth" | "get_jjStartHealth" => Value::Int(player_in(&mut self.me, self.level, 0).map_or(5, |p| p.base.max_health) as i64),
            "jjSetLayerXSpeed" | "jjSetLayerYSpeed" => {
                let axis = if name == "jjSetLayerXSpeed" { 'X' } else { 'Y' };
                let auto = if boolean(a.get(2)) { "AutoSpeed" } else { "Speed" };
                self.layer_prop(&format!("{axis}{auto}"), true, a);
                Value::Void
            }
            // a script can't take screenshots here; JJ2+ answers false too when the request is dismissed
            "jjTakeScreenshot" => Value::Bool(false),
            "get_jjTriggers" => {
                let i = int(a.first()) as u8;
                Value::Bool(i < 32 && self.level.tile_map.trigger_state & (1 << i) != 0)
            }
            "set_jjTriggers" | "jjSwitchTrigger" => {
                let i = int(a.first()) as u8;
                if i >= 32 {
                    return Some(Value::Bool(false));
                }
                let on = if name == "set_jjTriggers" { boolean(a.get(1)) } else { self.level.tile_map.trigger_state & (1 << i) == 0 };
                self.level.tile_map.set_trigger(i, on);
                Value::Bool(on)
            }
            "get_jjEnabledASFunctions" => Value::Bool(!self.s.disabled.contains(&(int(a.first()) as u8))),
            "set_jjEnabledASFunctions" => {
                let (i, on) = (int(a.first()) as u8, boolean(a.get(1)));
                if on {
                    self.s.disabled.remove(&i);
                } else {
                    self.s.disabled.insert(i);
                }
                Value::Bool(on)
            }
            "jjEnableEachASFunction" => {
                self.s.disabled.clear();
                Value::Void
            }
            "get_jjWaterTarget" => Value::F32(self.level.water_target.unwrap_or(self.level.water_level)),
            "jjTriggerRock" => {
                self.level.broadcast_triggered_event(crate::event_type::EventType::ROLLING_ROCK_TRIGGER, &[int(a.first()) as u8]);
                Value::Void
            }
            // a headless level has no keyboard or mouse; a game fills them in
            "get_jjKey" => Value::Bool(self.level.keys.contains(&(int(a.first()) as u8))),
            "get_jjMouseX" => Value::Int(self.level.mouse.0 as i64),
            "get_jjMouseY" => Value::Int(self.level.mouse.1 as i64),
            // as JJ2+ 6.6d (st178): true when the file is there and isn't the music already (by name, case ignored)
            // unless forceReload, whatever is in it; jjMusicFileName is the last one loaded not temporary, in lower
            // case. Nothing changes when it is false.
            "jjMusicLoad" => {
                let file = string(a.first());
                let (force, temporary) = (boolean(a.get(1)), boolean(a.get(2)));
                let name = file.to_ascii_lowercase();
                if file.is_empty() || (!force && name == self.music_file_name()) || !self.music_exists(&file) {
                    return Some(Value::Bool(false));
                }
                self.level.music_path = file.clone();
                self.level.sound.music(&file);
                if self.level.online_server {
                    self.level.server_calls.push(crate::level::server::ServerCall::Music { path: file.clone(), set_default: !temporary, force: true });
                }
                if !temporary {
                    self.s.music_name = Some(name);
                }
                Value::Bool(true)
            }
            "jjMusicStop" | "jjMusicPlay" | "jjMusicPause" | "jjMusicResume" => {
                let c = match name {
                    "jjMusicStop" => 0,
                    "jjMusicPlay" => 1,
                    "jjMusicPause" => 2,
                    _ => 3,
                };
                self.level.sound.music_control(c);
                Value::Void
            }
            "jjCRC32" => Value::Int(crc32(&stream_bytes(a.first()), int(a.get(1)) as u32) as i64),
            "jjZlibCompress" | "jjZlibUncompress" => {
                let data = stream_bytes(a.first());
                let r = if name == "jjZlibCompress" {
                    Some(miniz_oxide::deflate::compress_to_vec_zlib(&data, 6))
                } else {
                    // less room than the data needs is no error, the rest is left out
                    let size = int(a.get(2)) as u32 as usize;
                    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, size.min(64 << 20)) {
                        _ if size > 64 << 20 => None,
                        Ok(v) => Some(v),
                        Err(e) if e.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => Some(e.output),
                        Err(_) => None,
                    }
                };
                let ok = r.is_some();
                if let (Some(d), Some(out)) = (r, a.get_mut(1)) {
                    *out = HostObj::new(super::host::type_index("jjSTREAM"), HostData::Stream(d, 0));
                }
                Value::Bool(ok)
            }
            "closeTo" if first_param(func) == "float" => {
                let (x, y, e) = (flt(a.first()), flt(a.get(1)), flt(a.get(2)));
                let d = (x - y).abs();
                Value::Bool(x == y || (x == 0.0 || y == 0.0) && d < e || d / (x.abs() + y.abs()) < e)
            }
            "closeTo" => {
                let v = |i: usize| a.get(i).map_or(0.0, Value::as_f64);
                let (x, y, e) = (v(0), v(1), v(2));
                let d = (x - y).abs();
                Value::Bool(x == y || (x == 0.0 || y == 0.0) && d < e || d / (x.abs() + y.abs()) < e)
            }
            "jjSpriteModeSetMapping" => {
                let map: Vec<Value> = match a.get(1) {
                    Some(Value::Ref(Some(o))) => match &*o.borrow() {
                        Object::Array { items, .. } => items.clone(),
                        _ => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                if map.len() >= 256 {
                    let from = if a.len() > 2 { a[2].clone() } else { self.s.palette.clone() };
                    let Some(mut colors) = with(Some(&from), |o| o.copy()) else { return Some(Value::Void) };
                    if a.len() < 3 {
                        if let HostData::Pal(c) = &mut colors.data {
                            let old = c.clone();
                            c.iter_mut().zip(&map).for_each(|(c, i)| *c = copy_value(&old[i.as_i64() as u8 as usize]));
                        }
                    }
                    self.s.sprite_maps.insert(int(a.first()) as u8, (map[..256].iter().map(|v| v.as_i64() as u8).collect(), colors));
                }
                Value::Void
            }
            "jjSpriteModeGetIndexMapping" => {
                let map = self.s.sprite_maps.get(&(int(a.first()) as u8)).map_or(vec![0; 256], |m| m.0.clone());
                new_obj(Object::Array { elem: DT::new(Ty::Int(IntTy::U8)), items: map.into_iter().map(|b| Value::Int(b as i64)).collect() })
            }
            "jjSpriteModeGetColorMapping" => {
                let ty = super::host::type_index("jjPAL");
                match self.s.sprite_maps.get(&(int(a.first()) as u8)) {
                    Some((_, c)) => HostObj::new(ty, c.data.copy()),
                    None => {
                        let c = super::host::type_index("jjPALCOLOR");
                        let black = (0..256).map(|_| new_obj(Object::NativeValue { ty: c, fields: vec![Value::Int(0); 3] })).collect();
                        HostObj::new(ty, HostData::Pal(black))
                    }
                }
            }
            "jjSpriteModeIsMappingUsed" => Value::Bool(self.s.sprite_maps.contains_key(&(int(a.first()) as u8))),
            "jjSpriteModeFirstFreeMapping" => Value::Int((0..=255u8).find(|i| !self.s.sprite_maps.contains_key(i)).map_or(-1, |i| i as i64)),
            "MLLE::_WeaponData" | "_WeaponData" => HostObj::new(super::host::type_index("jjSTREAM"), HostData::Stream(self.level.mlle_weapons.clone(), 0)),
            "get_jjWeapons" => {
                let i = int(a.first());
                self.persistent("jjWEAPON", if (1..=9).contains(&i) { i } else { 0 })
            }
            "get_jjCharacters" => {
                // CHAR::Char: the characters' animation sets
                let slot = [55, 89, 61, 8, 47, 21].iter().position(|&c| c == int(a.first())).unwrap_or(0);
                self.persistent("jjCHARACTER", slot as i64)
            }
            "jjDeleteObject" | "jjKillObject" => {
                let id = int(a.first()) as i32;
                if let Some(o) = self.cur.as_deref_mut().filter(|o| o.object_id as i32 == id) {
                    if name == "jjDeleteObject" {
                        o.remove = true;
                    } else {
                        o.energy = 0;
                        o.state = crate::script::object::st::KILL;
                    }
                    return Some(Value::Void);
                }
                if let Some(aid) = self.level.script_object(id) {
                    if let Some(mut actor) = self.level.take_actor(aid) {
                        if name == "jjDeleteObject" {
                            actor.base_mut().state |= state::IS_DESTROYED;
                        } else {
                            crate::actors::decrease_health(&mut *actor, self.level, i32::MAX, None);
                        }
                        self.level.put_actor(aid, actor);
                    }
                }
                Value::Void
            }
            "get_jjParticles" => {
                let i = int(a.first());
                Value::Native(self.s.particles.get(i).is_some().then(|| (super::host::type_index("jjPARTICLE"), i)))
            }
            "jjAddParticle" => {
                // (the drops of rain are an animation of ANIM::COMMON)
                let kind = int(a.first()) as u8;
                let rain = if kind == 8 {
                    let anim = self.first_anim(22) + 2;
                    self.table().borrow().cur_frame(anim, 0)
                } else {
                    0
                };
                Value::Native(self.s.particles.add(kind, rain).map(|i| (super::host::type_index("jjPARTICLE"), i as i64)))
            }
            "jjSendPacket" => Value::Bool(true),
            "get_jjLayers" => {
                let i = self.map_layer(((int(a.first()) as i32).wrapping_sub(1) & 7) + 1);
                self.layer(i)
            }
            "jjLayerOrderGet" => {
                self.map_layer(4);
                let order = self.level.tile_map.layer_order.clone();
                Self::layer_array(order.into_iter().map(|i| self.layer(i as i32)).collect())
            }
            "jjLayerOrderSet" => Value::Bool(self.set_layer_order(a.first())),
            "jjLayersFromLevel" => Self::layer_array(self.layers_from_level(a)),
            "MLLE::GetLayer" | "GetLayer" => self.mlle_layer(&string(a.first())),
            // MLLE::Palette is the level's palette, captured at load (`jjBackupPalette`)
            "MLLE::ReapplyPalette" | "ReapplyPalette" => {
                let backup = self.s.backup.clone();
                return self.pal_call(func, "apply", Some(&backup), &[]).ok();
            }
            // the level's off-grid objects are spawned by the event map already
            "MLLE::SpawnOffgrids" | "SpawnOffgrids" | "MLLE::SpawnOffgridsLocal" | "SpawnOffgridsLocal" => Value::Void,
            // drawing only; the text measure needs the font, which a game has
            "jjGetStringWidth" => {
                let width = self.font(a.get(1)).map_or(0, |font| {
                    let table = self.table();
                    let table = table.borrow();
                    let looks = Appearance::from_fields(&numbers_of(a.get(2)));
                    text_width(&raw(&string(a.first())), &looks, &|f| font.width(&table, f))
                });
                Value::Int(width as i64)
            }
            "jjMaskedHLine" => {
                let n = ticks(a.get(1));
                Value::Bool(n > 0 && self.masked(ticks(a.first()), ticks(a.get(2)), n, 1))
            }
            "jjMaskedVLine" => {
                let n = ticks(a.get(2));
                Value::Bool(n > 0 && self.masked(ticks(a.first()), ticks(a.get(1)), 1, n))
            }
            // the first masked pixel's distance, or the length + 1
            "jjMaskedTopVLine" => {
                let (x, y, n) = (ticks(a.first()), ticks(a.get(1)), ticks(a.get(2)));
                if n <= 0 || !self.masked(x, y, 1, n) {
                    return Some(Value::Int(n as i64 + 1));
                }
                Value::Int((0..n).find(|&d| self.masked(x, y + d, 1, 1)).unwrap_or(n + 1) as i64)
            }
            _ => return None,
        })
    }
}

/// A natively spawned object as scripts see it, and its actor's values last seen there
pub(super) struct NativeObj {
    pub obj: JjObj,
    pub actor: crate::level::ActorId,
    pos: Vec2,
    speed: Vec2,
    energy: i8,
    /// A pickup a script added, once knocked loose: 1 the tick it is (still STILL), 2 falling as JJ2's (FLOAT), moved
    /// by [`NativeObj::step_floating`]
    pub float: u8,
}

impl NativeObj {
    pub(super) fn new(obj: JjObj, actor: crate::level::ActorId, pos: Vec2) -> Self {
        NativeObj { obj, actor, pos, speed: pos, energy: 0, float: 0 }
    }

    /// `PullNativeObject()`
    fn pull(&mut self, level: &mut Level) {
        use crate::actors::collectible::Collectible;
        let Some(a) = level.actor(self.actor) else { return };
        // a pickup a script added reads as JJ2's: STILL (13) where it rests (it bobs only as it is drawn), FLOAT (20)
        // once loose, when the jjOBJ is what moves it
        if self.float != 0 {
            self.pos = a.base().pos;
            let o = &mut self.obj;
            o.state = if self.float == 1 { 13 } else { 20 };
            self.speed = Vec2::new(o.x_speed, o.y_speed);
            self.energy = o.energy;
            return;
        }
        let collectible = a.as_any().downcast_mut::<Collectible>();
        let pickup = collectible.is_some();
        let still = collectible.filter(|c| c.untouched).map(|c| (c.starting_y, c.take_knock()));
        self.pull_from(a.base());
        if pickup {
            // (a pickup has no energy in JJ2, st151: nothing hurts it)
            self.energy = 0;
            self.obj.energy = 0;
        }
        if let Some((rest, knock)) = still {
            self.pos.y = rest;
            self.speed = knock;
            let o = &mut self.obj;
            o.y_pos = rest;
            (o.x_speed, o.y_speed) = (knock.x, knock.y);
            o.state = 13;
        }
    }

    /// `StepFloatingPickup()`: 1.24's Obj_Pickup: the tick after it is knocked loose it turns FLOAT; from then on
    /// Obj_fn_4018c0 (16.16): the floor below its bottom ahead stops it, otherwise it slows by 1/8 a tick; it moves, and
    /// falls by the gravity (a quarter of it under the water); landing it bounces back up at half the speed, until that
    /// is below 1/4. The frame turns every 4 ticks
    pub(super) fn step_floating(&mut self, level: &mut Level, table: Option<&std::rc::Rc<std::cell::RefCell<super::super::anims::AnimTable>>>, ticks: i32) {
        if self.float == 0 {
            // (still: one given a speed earlier in this tick, by an object before it, turns FLOAT now)
            if self.obj.x_speed != 0.0 || self.obj.y_speed != 0.0 {
                if let Some(mut a) = level.take_actor(self.actor) {
                    if let Some(c) = a.as_any().downcast_mut::<crate::actors::collectible::Collectible>().filter(|c| c.untouched) {
                        c.let_script_move(level);
                        self.float = 2;
                        self.obj.state = 20;
                    }
                    level.put_actor(self.actor, a);
                }
            }
            return;
        }
        if self.float == 1 {
            self.float = 2;
            self.obj.state = 20;
            return;
        }
        let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
        let o = &mut self.obj;
        let frame = table.and_then(|t| super::super::anims::Source::Table(t.clone()).frame(o.cur_frame)).filter(|_| o.cur_frame != 0);
        let hot_x = frame.map_or(0, |f| f.hotspot.0 as i32);
        let bottom = (frame.map_or(0, |f| f.height as i32 + f.hotspot.1 as i32) + 2) * 0x10000;
        let (mut x, mut y, mut xs, mut ys, mut ya) = (fx(o.x_pos), fx(o.y_pos), fx(o.x_speed), fx(o.y_speed), fx(o.y_acc));
        let masked = |level: &Level, px: i32, py: i32| {
            let (px, py) = ((px >> 16) as f32, (py >> 16) as f32);
            !level.tile_map.is_box_empty(&Aabb { l: px, t: py, r: px, b: py }, &mut TileCollisionParams::default())
        };
        xs = if masked(level, x + xs, bottom + y) { 0 } else if xs < -0x2000 { xs + 0x2000 } else if xs > 0x2000 { xs - 0x2000 } else { 0 };
        x += xs;
        y += ys;
        ys += ya;
        if !masked(level, x + hot_x * 0x10000, bottom + y) {
            const GRAVITY: i32 = 0x2000;
            ya = if (y >> 16) as f32 > level.water_level { GRAVITY / 4 } else { GRAVITY };
        } else {
            let half = ys / 2;
            ys = -half;
            if half.abs() < 0x4000 {
                ys = 0;
            } else {
                y += ys;
            }
        }
        if ticks & 3 == 0 {
            if let Some(t) = table {
                let t = t.borrow();
                let a = t.anim(o.cur_anim as u32);
                o.frame_id = o.frame_id.wrapping_add(1);
                if o.frame_id as i32 >= a.frame_count as i32 {
                    o.frame_id = 0;
                }
                o.cur_frame = t.cur_frame(o.cur_anim as u32, o.frame_id as u32);
            }
        }
        (o.x_pos, o.y_pos, o.x_speed, o.y_speed, o.y_acc) = (x as f32 / 65536.0, y as f32 / 65536.0, xs as f32 / 65536.0, ys as f32 / 65536.0, ya as f32 / 65536.0);
        let to = Vec2::new(o.x_pos, o.y_pos);
        if let Some(mut a) = level.take_actor(self.actor) {
            crate::actors::movement::move_instantly(&mut *a, level, to, crate::actors::movement::MoveType::AbsoluteForce, &mut TileCollisionParams::default());
            self.pos = a.base().pos;
            level.put_actor(self.actor, a);
        }
        self.speed = Vec2::new(self.obj.x_speed, self.obj.y_speed);
    }

    /// [`NativeObj::pull`] from the actor itself (one out of its slot)
    pub(super) fn pull_from(&mut self, b: &crate::actors::ActorBase) {
        self.pos = b.pos;
        self.speed = b.speed;
        self.energy = b.health.clamp(-128, 127) as i8;
        let o = &mut self.obj;
        (o.x_pos, o.y_pos) = (self.pos.x, self.pos.y);
        (o.x_speed, o.y_speed) = (self.speed.x, self.speed.y);
        o.energy = self.energy;
    }

    /// `PushNativeObjects()`: what the script changed goes to the actor
    fn push(&mut self, level: &mut Level) {
        let o = &self.obj;
        let moved = (o.x_pos, o.y_pos) != (self.pos.x, self.pos.y);
        let knock = self.float == 0 && (o.x_speed != 0.0 || o.y_speed != 0.0);
        if moved || knock || (o.x_speed, o.y_speed) != (self.speed.x, self.speed.y) || o.energy != self.energy {
            let Some(mut a) = level.take_actor(self.actor) else { return };
            self.push_into(&mut *a, level);
            level.put_actor(self.actor, a);
        }
        self.pull(level);
    }

    /// [`NativeObj::push`] into the actor itself (one out of its slot)
    pub(super) fn push_into(&mut self, a: &mut DynActor, level: &mut Level) {
        let o = &self.obj;
        let moved = (o.x_pos, o.y_pos) != (self.pos.x, self.pos.y);
        {
            if moved {
                let pos = Vec2::new(o.x_pos, o.y_pos);
                crate::actors::movement::move_instantly(&mut *a, level, pos, crate::actors::movement::MoveType::AbsoluteForce, &mut TileCollisionParams::default());
            }
            let still = a.as_any().downcast_mut::<crate::actors::collectible::Collectible>().filter(|c| c.untouched).is_some();
            if self.float != 0 {
                // (the jjOBJ moves it)
            } else if still && (o.x_speed != 0.0 || o.y_speed != 0.0) {
                // a still pickup given a speed (by the script or a bullet) is knocked loose, as in JJ2
                if let Some(c) = a.as_any().downcast_mut::<crate::actors::collectible::Collectible>() {
                    c.let_script_move(level);
                }
                self.float = 1;
            } else {
                if o.x_speed != self.speed.x {
                    a.base_mut().speed.x = o.x_speed;
                }
                if o.y_speed != self.speed.y {
                    a.base_mut().speed.y = o.y_speed;
                }
            }
            if o.energy != self.energy {
                if o.energy > 0 {
                    a.base_mut().health = o.energy as i32;
                } else {
                    crate::actors::decrease_health(&mut *a, level, i32::MAX, None);
                }
            }
        }
    }
}

/// Before a script call: the natively spawned objects' state, without the ones gone
pub(super) fn pull_natives(natives: &mut std::collections::HashMap<i64, NativeObj>, level: &mut Level) {
    // the ones gone leave what they were for their number (JJ2+, st177)
    let gone: Vec<i64> = natives.iter().filter(|(_, n)| !level.is_alive(n.actor)).map(|(&id, _)| id).collect();
    for id in gone {
        if let Some(n) = natives.remove(&id) {
            if level.objects.ids.get(id as usize).copied().flatten() == Some(n.actor) {
                level.objects.left.insert(id as i32, n.obj);
            }
        }
    }
    for n in natives.values_mut() {
        n.pull(level);
    }
}

/// After it: what it changed (in the objects' order, so the outcome never hangs on a hash map's)
pub(super) fn push_natives(natives: &mut std::collections::HashMap<i64, NativeObj>, level: &mut Level) {
    let mut ids: Vec<i64> = natives.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        natives.get_mut(&id).unwrap().push(level);
    }
    level.objects.lights.clear();
    level.objects.lights.extend(natives.values().filter(|n| n.obj.light_type != 0).map(|n| (n.actor, (n.obj.light_type, n.obj.light))));
}

/// JJ2's sine table: 1024 steps, 16.16 fixed point
fn angle(v: Option<&Value>) -> f64 {
    (int(v) as u32 & 1023) as f64 * std::f64::consts::TAU / 1024.0
}

fn fixed(v: f64) -> f32 {
    ((v * 65536.0) as i32 as f64 / 65536.0) as f32
}

/// `RealLayerWidth()`: a layer repeated sideways is stored often enough to fill whole words of four tiles
fn real_width(width: i32, repeated: bool) -> i64 {
    let w = width as i64;
    match w % 4 {
        0 => w,
        _ if !repeated => w,
        2 => w * 2,
        _ => w * 4,
    }
}

// what a `jjLAYER` has besides its plain properties, by keys no property has
const LAYER_MODE: usize = usize::MAX;
const LAYER_PARAM: usize = usize::MAX - 1;
const LAYER_STYLE: usize = usize::MAX - 2;
const LAYER_TEXTURE: usize = usize::MAX - 3;
/// What `texture` reads after `jjPIXELMAP::makeTexture()`: `TEXTURE::CUSTOM` (-1) as JJ2+ stores it, in a byte
const CUSTOM_TEXTURE: i64 = 255;
/// The last texture a script can choose (`TEXTURE::DESOLATION`)
const LAST_TEXTURE: i64 = 15;

fn hidden(v: &Value, key: usize) -> i64 {
    with(Some(v), |o| o.fields.get(&key).map_or(0, Value::as_i64)).unwrap_or(0)
}

/// `LayerRendererType`
const TINTED: u8 = 2;
const SKY: u8 = 10;

fn layer_index(v: &Value) -> Option<usize> {
    with(Some(v), |o| match o.data {
        HostData::Layer(i) => i,
        _ => None,
    })
    .flatten()
}

/// speed model, speed, automatic speed, offset
type Axis = (i64, f32, f32, f32);

/// What the engine's layer was last given
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LayerState {
    x: Axis,
    y: Axis,
    mode: i64,
    param: i64,
}

/// `TexturedBGState`: the textured background is JJ2 layer 8's renderer (sky + style) and its colour (the fade
/// colour, stars in alpha)
#[derive(Clone, Copy, Debug)]
pub(super) struct TexturedBg {
    used: bool,
    stars: bool,
    style: i64,
    fade: [u8; 3],
    fade_pos: (f32, f32),
}

impl Ctx<'_> {
    /// `GrantPickup()`: only for the level's objects. Every call counts, and every 8th of a player gives a fast fire;
    /// the others give a gem or a carrot with a chance of 1 in frequency (JJ2's random numbers aren't emulated)
    pub(super) fn grant_pickup(&mut self, o: &JjObj, player: i32, frequency: i32) {
        if o.creator_type != 16384 {
            return;
        }
        let granted = &mut self.s.granted[(player & 3) as usize];
        *granted += 1;
        let ev = if *granted % 8 == 0 {
            61 // OBJECT::FASTFIRE
        } else {
            if frequency <= 0 || self.level.rng.next_range(0, frequency as u32) != 0 {
                return;
            }
            let kind = self.level.rng.next_range(0, 4);
            if kind < 3 {
                63 + kind as u8 // OBJECT::REDGEM, GREENGEM, BLUEGEM
            } else {
                72 // OBJECT::CARROT
            }
        };
        let x = o.x_pos + if o.direction < 0 { -16.0 } else { 16.0 };
        self.add_native(ev, x, o.y_pos, (o.object_id as u16, 0));
    }

    /// `GetTexturedBG()`
    fn textured_bg(&mut self) -> &mut TexturedBg {
        if self.s.textured_bg.is_none() {
            let mut bg = TexturedBg { used: false, stars: false, style: 0, fade: [0; 3], fade_pos: (0.5, 0.5) };
            let tm = &self.level.tile_map;
            if let Some(l) = usize::try_from(tm.map_jj2_layer(8)).ok().and_then(|i| tm.layers.get(i)) {
                let d = &l.description;
                if d.renderer_type >= SKY {
                    bg.used = true;
                    bg.style = (d.renderer_type - SKY) as i64;
                    bg.fade = [d.color[0], d.color[1], d.color[2]];
                    bg.stars = d.color[3] >= 128;
                }
            }
            self.s.textured_bg = Some(bg);
        }
        self.s.textured_bg.as_mut().unwrap()
    }

    /// `jjLAYER::SetTexture()`: as JJ2+ 6.6d only the named textures can be written, anything else (`TEXTURE::CUSTOM`
    /// too) changes nothing; and only the level's own tiles are drawn for one, so the picture of `makeTexture()` goes
    fn set_layer_texture(&mut self, layer: &Value, texture: i64) {
        if !(0..=LAST_TEXTURE).contains(&texture) {
            return;
        }
        with(Some(layer), |o| o.fields.insert(LAYER_TEXTURE, Value::Int(texture)));
        if let Some(i) = layer_index(layer) {
            self.level.tile_map.set_custom_texture(i, None);
        }
    }

    /// `jjLayers[8]`
    fn background_layer(&mut self) -> Value {
        let i = self.map_layer(8);
        self.layer(i)
    }

    /// `ApplyTexturedBG()`
    fn apply_textured_bg(&mut self) {
        let bg = *self.textured_bg();
        let tm = &mut self.level.tile_map;
        let Some(l) = usize::try_from(tm.map_jj2_layer(8)).ok().and_then(|i| tm.layers.get_mut(i)) else { return };
        let d = &mut l.description;
        if bg.used {
            d.renderer_type = SKY + (bg.style == 1) as u8;
            d.color = [bg.fade[0], bg.fade[1], bg.fade[2], if bg.stars { 255 } else { 0 }];
        } else if d.renderer_type >= SKY {
            d.renderer_type = 0;
            d.color = [255; 4];
        }
    }

    /// The textured background and fade colour globals
    pub(super) fn textured_bg_call(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        let v = a.first();
        Some(match name {
            "jjSetFadeColors" => {
                let c = match (a.len(), v) {
                    (3, _) => [int(a.first()) as u8, int(a.get(1)) as u8, int(a.get(2)) as u8],
                    (1, Some(Value::Ref(Some(_)))) => color_of(v),
                    _ => {
                        let i = if a.is_empty() { 207 } else { int(v) as u8 as usize };
                        color_of(self.colors(Some(&self.s.palette.clone())).get(i))
                    }
                };
                self.textured_bg().fade = c;
                self.apply_textured_bg();
                Value::Void
            }
            // as JJ2+ 6.6d: the water's colour, from the first one at its surface to the second at the bottom of the view
            // (in JJ2+ only in 16-bit colour); Resurrection tints its own water with it in place of its blue
            "jjSetWaterGradient" => {
                let (c1, c2) = match a.len() {
                    6 => ([int(a.first()) as u8, int(a.get(1)) as u8, int(a.get(2)) as u8], [int(a.get(3)) as u8, int(a.get(4)) as u8, int(a.get(5)) as u8]),
                    2 => (color_of(a.first()), color_of(a.get(1))),
                    _ => {
                        // from palette entries 176 and 207, the usual textured background colours
                        let colors = self.colors(Some(&self.s.palette.clone()));
                        (color_of(colors.get(176)), color_of(colors.get(207)))
                    }
                };
                self.level.water_color_top = c1.map(|x| x as f32 / 255.0);
                self.level.water_color_bottom = c2.map(|x| x as f32 / 255.0);
                Value::Void
            }
            "jjResetWaterGradient" => {
                self.level.water_color_top = crate::level::DEFAULT_WATER_COLOR;
                self.level.water_color_bottom = crate::level::DEFAULT_WATER_COLOR;
                Value::Void
            }
            // as JJ2+ 6.6d: the textured background takes layer 8's tiles again (JJ2+ makes its picture only then)
            "jjUpdateTexturedBG" => {
                self.level.tile_map.refresh_textured_background();
                Value::Void
            }
            "jjGetFadeColors" => {
                let c = self.textured_bg().fade;
                self.palcolor(c)
            }
            // as JJ2+ 6.6d: the texture of jjLayers[8]
            "get_jjTexturedBGTexture" => {
                let l = self.background_layer();
                Value::Int(hidden(&l, LAYER_TEXTURE))
            }
            "set_jjTexturedBGTexture" => {
                let l = self.background_layer();
                self.set_layer_texture(&l, int(v));
                Value::Int(hidden(&l, LAYER_TEXTURE))
            }
            "get_jjTexturedBGStyle" => Value::Int(self.textured_bg().style),
            "get_jjTexturedBGUsed" => Value::Bool(self.textured_bg().used),
            "get_jjTexturedBGStars" => Value::Bool(self.textured_bg().stars),
            "set_jjTexturedBGStyle" | "set_jjTexturedBGUsed" | "set_jjTexturedBGStars" => {
                let bg = self.textured_bg();
                match name {
                    "set_jjTexturedBGStyle" => bg.style = int(v),
                    "set_jjTexturedBGUsed" => bg.used = boolean(v),
                    _ => bg.stars = boolean(v),
                }
                self.apply_textured_bg();
                v.cloned().unwrap_or_default()
            }
            "get_jjTexturedBGFadePositionX" => Value::F32(self.textured_bg().fade_pos.0),
            "get_jjTexturedBGFadePositionY" => Value::F32(self.textured_bg().fade_pos.1),
            "set_jjTexturedBGFadePositionX" | "set_jjTexturedBGFadePositionY" => {
                let f = flt(v);
                let bg = self.textured_bg();
                if name.ends_with('X') {
                    bg.fade_pos.0 = f;
                } else {
                    bg.fade_pos.1 = f;
                }
                Value::F32(f)
            }
            // the conversion keeps MLLE's darkness colour as the level's ambient colour; the lighting darkens to it
            "jjSetDarknessColor" => {
                let c = color_of(a.first());
                self.level.ambient_color = c.map(|x| x as f32 / 255.0);
                Value::Void
            }
            // the module's position isn't read from the player yet; JJ2+ gives -1 when it has none
            // the module music, as the platform last saw it (-1 without one, and in headless runs)
            "jjGetModOrder" => Value::Int(self.level.sound.module_pos.0 as i64),
            "jjGetModRow" => Value::Int(self.level.sound.module_pos.1 as i64),
            "jjGetModSpeed" => Value::Int(self.level.sound.module_pos.2 as i64),
            "jjGetModTempo" => Value::Int(self.level.sound.module_pos.3 as i64),
            "jjSetModPosition" => {
                let (order, row) = (int(a.first()) as i32, int(a.get(1)) as i32);
                if order >= 0 && row >= 0 {
                    self.level.sound.module(crate::sound::SoundCmd::ModPosition(order, row, boolean(a.get(2))));
                }
                Value::Void
            }
            "jjSetModSpeed" | "jjSetModTempo" => {
                let v = int(a.first()) as u8 as i32;
                if v > 0 {
                    let cmd = if name == "jjSetModSpeed" { crate::sound::SoundCmd::ModSpeed(v) } else { crate::sound::SoundCmd::ModTempo(v) };
                    self.level.sound.module(cmd);
                }
                Value::Void
            }
            "jjSlideModChannelVolume" => {
                let volume = flt(a.get(1));
                if volume.is_finite() {
                    self.level.sound.module(crate::sound::SoundCmd::ModChannelVolume(int(a.first()) as i32, volume, int(a.get(2)) as i32));
                }
                Value::Void
            }
            // JJ2+ has blue and red on by default
            "get_jjEnabledTeams" => Value::Bool(int(v) < 2),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LayerSync {
    last: LayerState,
    /// what the conversion added to the offsets
    base: (f32, f32),
}


/// The bytes of a `jjSTREAM` that were not read yet
fn stream_bytes(v: Option<&Value>) -> Vec<u8> {
    with(v, |o| match &o.data {
        HostData::Stream(b, at) => b[*at..].to_vec(),
        _ => Vec::new(),
    })
    .unwrap_or_default()
}

/// A field of a value property by its place (the layer's texture settings: a slot of the shared block)
fn value_slot(v: &Value, i: usize) -> Value {
    let Value::Ref(Some(o)) = v else { return Value::Void };
    let o = o.borrow();
    let Object::NativeValue { fields, .. } = &*o else { return Value::Void };
    fields.get(i).cloned().unwrap_or(Value::Void)
}

/// What JJ2+ 6.6d starts a layer's texture settings with, if not zero
fn layer_default(ty: &str, decl: &str) -> Option<Value> {
    let name = decl.split_whitespace().last()?;
    Some(match (ty, name) {
        ("jjLAYERREFLECTION", "tintColor") => Value::Int(192),
        _ if !ty.starts_with("jjLAYER") => return None,
        (_, "fade") => Value::Bool(true),
        (_, "fadePositionX" | "fadePositionY" | "pivotX" | "pivotY" | "amplitudeX" | "amplitudeY" | "top") => Value::F32(0.5),
        _ => return None,
    })
}

fn crc32(data: &[u8], crc: u32) -> u32 {
    !data.iter().fold(!crc, |c, b| (0..8).fold(c ^ *b as u32, |c, _| (c >> 1) ^ if c & 1 != 0 { 0xEDB8_8320 } else { 0 }))
}

/// The bytes a stream takes for a primitive
fn size_of(ty: &str) -> usize {
    match ty {
        "bool" | "int8" | "uint8" => 1,
        "int16" | "uint16" => 2,
        "int64" | "uint64" | "double" => 8,
        _ => 4,
    }
}

/// Whether anything solid is in a rectangle of the level
pub(super) fn solid(level: &Level, x: i32, y: i32, w: i32, h: i32) -> bool {
    let (l, t) = (x as f32, y as f32);
    // (the right and bottom edge belong to the box)
    !level.tile_map.is_box_empty(&Aabb { l, t, r: (x + w - 1) as f32, b: (y + h - 1) as f32 }, &mut TileCollisionParams::default())
}

/// Where a kind of particle keeps a field, and as what (1 signed, 2 two bytes, 3 yes or no)
fn particle_field(ty: &str, name: &str) -> (usize, u8) {
    match (ty, name) {
        ("jjPARTICLESNOW" | "jjPARTICLERAIN" | "jjPARTICLELEAF", "frame") | (_, "size" | "countdown" | "quadrant") if ty != "jjPARTICLESNOW" || name == "frame" => (0, 0),
        ("jjPARTICLESNOW", "countdown") => (2, 0),
        (_, "countup") => (1, 0),
        ("jjPARTICLESNOW", "frameBase") => (3, 2),
        ("jjPARTICLERAIN", "frameBase") => (1, 2),
        ("jjPARTICLELEAF", "frameBase") => (4, 2),
        (_, "noclip") => (2, 3),
        (_, "height") => (3, 0),
        (_, "color") => (1, 0),
        (_, "colorStop" | "angle") => (2, 0),
        (_, "colorDelta" | "angularSpeed") => (3, 1),
        (_, "petals" | "frame") => (4, 0),
        (_, "colorChangeCounter") => (5, 0),
        (_, "colorChangeInterval") => (6, 0),
        _ => (7, 0),
    }
}

/// `jjTILE` (`jjTiles[]`, `jjAnimatedTiles[]`): a tile by its JJ2 number, animated ones with 0x8000
impl Ctx<'_> {
    fn tile_valid(&self, id: u16) -> bool {
        if id & 0x8000 != 0 {
            ((id & 0x7FFF) as usize) < self.level.tile_map.animated_tiles.len()
        } else {
            id < 0x1000
        }
    }

    pub(super) fn tile_handle(&self, id: u16) -> Value {
        if self.tile_valid(id) {
            Value::Native(Some((super::host::type_index("jjTILE"), id as i64)))
        } else {
            Value::Native(None)
        }
    }

    pub(super) fn tile_call(&mut self, name: &str, id: u16, args: &[Value]) -> Option<Value> {
        let animated = id & 0x8000 != 0 && self.tile_valid(id);
        let tm = &mut self.level.tile_map;
        let offset = tm.animated_tiles_offset;
        Some(match name {
            "get_fps" => {
                let d = if animated { tm.animated_tiles[(id & 0x7FFF) as usize].desc.frame_duration } else { 0.0 };
                Value::Int(if d > 0.0 { (50.0 / d).round().min(255.0) as i64 } else { 0 })
            }
            "set_fps" => {
                let fps = int(args.first()) as u8;
                if animated {
                    // (as the converter makes it: in sixteenths)
                    tm.animated_tiles[(id & 0x7FFF) as usize].desc.frame_duration = if fps == 0 { 0.0 } else { (16 * 50 / fps as i32) as f32 / 16.0 };
                }
                Value::Int(fps as i64)
            }
            "getFrames" => {
                let mut frames: Vec<u16> = Vec::new();
                if animated {
                    let a = &tm.animated_tiles[(id & 0x7FFF) as usize].desc;
                    // (a frame that is itself an animated tile is named as JJ2 names it)
                    let name = |t: u16| if t as i32 >= offset { 0x8000 | (t as i32 - offset) as u16 } else { t };
                    let n = a.tiles.len();
                    if n > 0 {
                        frames.extend(a.tiles.iter().map(|f| name(f.tile_id)));
                        if a.is_ping_pong {
                            frames.extend(std::iter::repeat(name(a.tiles[n - 1].tile_id)).take(a.ping_pong_delay as usize));
                            frames.extend(a.tiles.iter().rev().map(|f| name(f.tile_id)));
                            frames.extend(std::iter::repeat(name(a.tiles[0].tile_id)).take(a.delay as usize));
                        } else {
                            frames.extend(std::iter::repeat(name(a.tiles[n - 1].tile_id)).take(a.delay as usize));
                        }
                    }
                } else if self.tile_valid(id) {
                    frames.push(id);
                }
                let items = frames.into_iter().map(|f| Value::Int(f as i64)).collect();
                new_obj(Object::Array { elem: DT::new(Ty::Int(IntTy::U16)), items })
            }
            "setFrames" => {
                let list = super::host::numbers(args.first());
                if list.is_empty() || !animated {
                    return Some(Value::Bool(false));
                }
                let s = &mut tm.animated_tiles[(id & 0x7FFF) as usize];
                s.desc.tiles = list
                    .iter()
                    .map(|&f| {
                        let f = f as u16;
                        crate::content::level::AnimatedTileFrame { tile_id: if f & 0x8000 != 0 { (offset + (f & 0x7FFF) as i32) as u16 } else { f & 0x0FFF } }
                    })
                    .collect();
                s.desc.is_ping_pong = boolean(args.get(1));
                s.desc.delay = int(args.get(2)) as u16;
                s.desc.delay_jitter = int(args.get(3)) as u16;
                s.desc.ping_pong_delay = int(args.get(4)) as u16;
                s.current_tile_idx = 0;
                s.forwards = true;
                s.frames_left = s.desc.frame_duration;
                Value::Bool(true)
            }
            _ => return None,
        })
    }
}

/// `CrateTakesHit()`: 1.24's ObjectTakeDamage() turns a crate it hurts into one that breaks (state ACTION, IGNOREBULLET),
/// whatever behavior it has (st78, st79: a script's carrot crate); one the hit killed stays killed (unmeasured)
/// The barrels: GEMBARREL, CARROTBARREL, ONEUPBARREL, BOMBCRATE... as 1.24's ObjectTakeDamage() lists them
fn is_barrel_event(ev: u8) -> bool {
    matches!(ev, 49 | 50 | 51 | 69 | 95)
}

fn crate_takes_hit(o: &mut JjObj) {
    if matches!(o.event_id, 46 | 47 | 48 | 52 | 62 | 70) {
        if o.state != st::KILL {
            o.state = st::ACTION;
        }
        o.bullet_handling = handling::IGNORE_BULLET;
    }
}

/// JJ2+'s `jjPAL::findNearestColor()`: of 16..255 the nearest (squared distance), the first of equals
pub(super) fn nearest(pal: &[[u8; 3]; 256], r: u8, g: u8, b: u8) -> u8 {
    let dist = |c: &[u8; 3]| (c[0] as i32 - r as i32).pow(2) + (c[1] as i32 - g as i32).pow(2) + (c[2] as i32 - b as i32).pow(2);
    (16..256).min_by_key(|&i| dist(&pal[i])).unwrap_or(16) as u8
}
