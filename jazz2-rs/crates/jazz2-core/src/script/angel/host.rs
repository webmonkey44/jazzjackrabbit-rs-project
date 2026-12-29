//! A level's `.j2as` run by the AngelScript engine: [`AngelLevelScript`] is the [`LevelScript`] the C++
//! `LevelScriptLoader` is, and its host functions are the JJ2+ API (`JJ2PlusDefinitions.cpp`) against the
//! [`Level`]. What only draws (sprites, rectangles, the palette, particles) is accepted and does nothing: the
//! game logic is what has to match.
//!
//! Handles to host objects are `Value::Native((type, id))`: a `jjOBJ` by its object number (a preset by
//! `-1 - event`), a `jjPLAYER` by its index, an animation set / animation / frame by its number.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::compile::Compiler;
use super::jj2plus_api::{FUNCS, PROPS, STUBS, TYPES};
use super::types::*;
use super::vm::{new_obj, Host, Module, Vm};
use crate::actors::player::Player;
use crate::actors::state;
use crate::event_type::EventType;
use crate::level::Level;
use crate::script::anims::AnimTable;
use crate::script::object::{Behavior, JjObj, ScriptObject, OBJECT_MAX};
use crate::script::draw::{Appearance, Draw, Hook};
use crate::script::samples::SAMPLES;
use crate::script::{LevelScript, ScriptEvent};
use crate::sound::{SoundCmd, SoundId, SoundSet};

/// The type indices of the registered types the host hands out
#[derive(Clone, Copy)]
pub(super) struct Types {
    pub(super) obj: usize,
    pub(super) player: usize,
    pub(super) palcolor: usize,
    pub(super) pal: usize,
    pub(super) animset: usize,
    pub(super) animation: usize,
    pub(super) animframe: usize,
}

pub(super) fn type_index(name: &str) -> usize {
    TYPES.iter().position(|(n, _)| *n == name).unwrap_or(usize::MAX)
}

/// The function's name as the host knows it: `Type::name` (`name` for a global one, `Ns::name` in a namespace)
fn func_key(ty: &str, ns: &str, decl: &str) -> String {
    let head = decl.split('(').next().unwrap_or("");
    let name = head.split(|c: char| c.is_whitespace() || c == '@' || c == '&').filter(|s| !s.is_empty()).last().unwrap_or("");
    if !ty.is_empty() {
        format!("{ty}::{name}")
    } else if !ns.is_empty() {
        format!("{ns}::{name}")
    } else {
        name.to_string()
    }
}

fn prop_key(ty: &str, ns: &str, decl: &str) -> String {
    let name = decl.split_whitespace().last().unwrap_or("");
    if !ty.is_empty() {
        format!("{ty}.{name}")
    } else if !ns.is_empty() {
        format!("{ns}::{name}")
    } else {
        name.to_string()
    }
}

/// The script's state the host functions see
pub struct State {
    pub(super) t: Types,
    func_keys: Vec<Rc<str>>,
    prop_keys: Vec<Rc<str>>,
    /// `jjObjectPresets[]` (the C++ makes them when first asked for)
    pub(super) presets: Vec<Option<JjObj>>,
    /// `jjObjects[n]` for a number with no object: the C++ hands out a new inactive jjOBJ each time
    pub(super) fresh: JjObj,
    /// `jjDifficultyOrig`: the difficulty when the script first ran (the level's start)
    pub(super) difficulty_orig: Option<i64>,
    /// the script functions objects behave with (`Behavior::Script(i)`)
    pub(super) behaviors: Vec<Value>,
    /// `jjAnimSets[]`, `jjAnimations[]`, `jjAnimFrames[]`, once a script asks for them
    anims: Option<Rc<RefCell<AnimTable>>>,
    /// the animation libraries read so far
    libraries: RefCell<HashMap<String, Option<Rc<Vec<u8>>>>>,
    /// the files the script names (`#pragma require`), read when it was opened
    pub(super) files: HashMap<String, Vec<u8>>,
    /// `jjSampleLoad()`: the sample a script loaded into a `SOUND::Sample` slot
    samples: HashMap<i64, std::path::PathBuf>,
    /// which of the stock samples (`SAMPLES`) the converted content has
    stock: Vec<bool>,
    /// the sound looping on each `jjSampleLooped()` channel
    looped: HashMap<i64, SoundId>,
    /// what the drawing hook that runs drew
    pub(super) canvas: Vec<Draw>,
    /// `jjPalette` (drawing only: kept so the script reads back what it wrote)
    pub(super) palette: Value,
    /// `jjBackupPalette`
    pub(super) backup: Value,
    /// `jjWeapons[]`, `jjCharacters[]`
    pub(super) persistent: HashMap<(&'static str, i64), Value>,
    /// `jjLayers[]` by layer index, and the offsets last seen in the level
    pub(super) layers: HashMap<usize, (Value, super::api::LayerSync)>,
    /// the layers scripts made
    pub(super) script_layers: Vec<usize>,
    pub(super) timers: HashMap<i64, Timer>,
    pub(super) fur: HashMap<i64, u32>,
    /// the objects `jjAddObject()` spawned with a native behavior
    pub(super) natives: HashMap<i64, super::api::NativeObj>,
    /// `jjEnabledASFunctions[]`: the ones switched off
    pub(super) disabled: std::collections::HashSet<u8>,
    /// the plain global properties a script wrote (`jjIsSnowing`...)
    globals: HashMap<usize, Value>,
    /// the script's functions by name (`timerFunction("name")`)
    named: HashMap<String, usize>,
    /// `jjP.boss`
    boss: i32,
    pub(super) particles: crate::script::particles::Particles,
    /// `jjTilesFromTileset()`: how many sets, and how many tiles they have
    pub(super) added_tile_sets: usize,
    pub(super) added_tiles: u32,
    /// script code the last call wants run at once (see [`Pending`])
    pub(super) pending: std::collections::VecDeque<Pending>,
    /// names given by `setName()`
    pub(super) names: HashMap<i64, Rc<str>>,
    /// host functions not ported yet that a script called (reported once each)
    pub missing: Vec<String>,
    /// the `jjPLAYER` wrappers' plain fields (by player index, field), as `GetPlayerBackingStore()` keeps them
    pub(super) pwrap: HashMap<(i64, &'static str), Value>,
    /// Extended: each player's `jjPLAYERDRAW` (its properties, and its shields as bits) for `onPlayerDraw()`
    pub(super) pdraw: HashMap<i64, (HashMap<&'static str, Value>, u32)>,
    /// Extended: ticks left of each player's speed trail (JJ2+ measured: on from a speed of 4, about 45 ticks after)
    pub(super) trail_left: HashMap<i64, i32>,
    /// Extended: `jjMusicFileName` once a script loaded music (lower case, the last one not temporary)
    pub(super) music_name: Option<String>,
    /// `jjVerticalSplitscreen` as the script set it (the layout is the game's own)
    pub(super) vertical_split: bool,
    /// `jjSpriteModeSetMapping()`: palette indices and colors
    pub(super) sprite_maps: std::collections::BTreeMap<u8, (Vec<u8>, super::hostobj::HostObj)>,
    /// `grantPickup()`: how many pickups each player was given
    pub(super) granted: [u32; 4],
    /// `jjTexturedBG*` and the fade colour, read from JJ2 layer 8 when first asked for (`GetTexturedBG()`)
    pub(super) textured_bg: Option<super::api::TexturedBg>,
    /// what each function the C++ leaves as a `noop()` stub returns (C++ source, see [`STUBS`])
    stubs: Vec<Option<&'static str>>,
}

/// One host call's view of the game: the level, the object behaving (if any) and the tick
pub(super) struct Ctx<'a> {
    pub(super) s: &'a mut State,
    pub(super) level: &'a mut Level,
    pub(super) cur: Option<&'a mut JjObj>,
    pub(super) ticks: i32,
    boss: Option<&'a mut bool>,
    /// the player whose callback this is (out of its slot)
    pub(super) me: Option<&'a mut Player>,
    /// the function being called is not ported
    unported: bool,
}

/// What a call runs for: the object behaving, `jjGameTicks`, whether the object became the boss, the player
/// out of its slot
#[derive(Default)]
struct Call<'a> {
    cur: Option<&'a mut JjObj>,
    ticks: i32,
    boss: Option<&'a mut bool>,
    me: Option<&'a mut Player>,
}

/// A player's script timer (`jjPLAYER::timerStart()`...): 0 stopped, 1 started, 2 paused
#[derive(Default)]
pub(super) struct Timer {
    pub state: u32,
    pub left: f32,
    pub persists: bool,
    pub callback: Option<Value>,
}

pub(super) fn exc<T>(m: impl Into<String>) -> Result<T, Exception> {
    Err(Exception(m.into()))
}

pub(super) fn int(v: Option<&Value>) -> i64 {
    v.map_or(0, Value::as_i64)
}

pub(super) fn flt(v: Option<&Value>) -> f32 {
    v.map_or(0.0, |v| v.as_f64() as f32)
}

pub(super) fn boolean(v: Option<&Value>) -> bool {
    v.is_some_and(Value::as_bool)
}

pub(super) fn string(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    }
}

/// The fields of a `jjTEXTAPPEARANCE`, in its order
pub(super) fn text_fields(a: &Appearance) -> Vec<Value> {
    a.fields().iter().enumerate().map(|(i, &v)| if i == 3 || i == 4 { Value::Bool(v != 0) } else { Value::Int(v) }).collect()
}

pub(super) fn handle_id(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Native(Some((_, id)))) => Some(*id),
        _ => None,
    }
}

/// `CHAR::Char` of an engine player type and back: Jazz, Spaz, Lori, the frog
const CHARS: [i64; 4] = [55, 89, 61, 47];

pub(super) fn char_of(player_type: u8) -> i64 {
    CHARS.get((player_type as usize).wrapping_sub(1)).copied().unwrap_or(0)
}

pub(super) fn type_of_char(c: i64) -> Option<u8> {
    CHARS.iter().position(|&x| x == c).map(|i| i as u8 + 1)
}

/// Player `index`: the one out of its slot for its own callback, or the level's
pub(super) fn player_in<'b>(me: &'b mut Option<&mut Player>, level: &'b mut Level, index: i64) -> Option<&'b mut Player> {
    if me.as_ref().is_some_and(|p| p.player_index as i64 == index) {
        return me.as_deref_mut();
    }
    player(level, index)
}

/// JJ2's weapon number (1-9, anything else is the current one) as the engine's
fn weapon(p: &Player, i: i64) -> usize {
    let i = i as u8 as usize;
    if (1..=9).contains(&i) { i - 1 } else { p.current_weapon }
}

fn player(level: &mut Level, index: i64) -> Option<&mut Player> {
    let id = *level.players.get(usize::try_from(index).ok()?)?;
    level.actor(id)?.as_any().downcast_mut::<Player>()
}

impl Ctx<'_> {
    fn native(&self, ty: usize, id: i64) -> Value {
        Value::Native(Some((ty, id)))
    }

    /// The `jjOBJ` with number `id` (a preset when negative): the one behaving, a script object, or none
    pub(super) fn obj(&mut self, id: i64) -> Option<&mut JjObj> {
        if id < 0 {
            let e = (-1 - id) as usize;
            if self.s.presets.get(e)?.is_none() {
                self.s.presets[e] = Some(self.preset(e as u8));
            }
            return self.s.presets[e].as_mut();
        }
        if self.cur.as_ref().is_some_and(|o| o.object_id as i64 == id) {
            return self.cur.as_deref_mut();
        }
        let a = self.level.script_object(id as i32)?;
        if self.s.natives.get(&id).is_some_and(|n| n.actor == a) {
            return self.s.natives.get_mut(&id).map(|n| &mut n.obj);
        }
        self.level.actor(a)?.as_any().downcast_mut::<ScriptObject>().map(|o| &mut o.obj)
    }

    /// An object of that number that is there: not deleted (`GetObjectByID()` and the wrapper's IsDestroyed)
    pub(super) fn obj_live(&mut self, id: i64) -> bool {
        if id <= 0 {
            return false;
        }
        if let Some(o) = self.cur.as_ref().filter(|o| o.object_id as i64 == id) {
            return !o.remove;
        }
        let Some(a) = self.level.script_object(id as i32) else { return false };
        if self.s.natives.get(&id).is_some_and(|n| n.actor == a) {
            return true;
        }
        self.level.actor(a).is_some_and(|x| !x.base().has(crate::actors::state::IS_DESTROYED) && x.as_any().downcast_ref::<ScriptObject>().is_some_and(|o| !o.obj.remove))
    }

    fn obj_active(&mut self, id: i64) -> bool {
        if id < 0 {
            return false;
        }
        // (a deleted one is gone at once; a script object of BEHAVIOR::INACTIVE isn't active either until it's given a
        // behavior, as in JJ2+, st59)
        let inactive = |b: &Behavior| matches!(b, Behavior::None | Behavior::Native(0));
        if let Some(o) = self.cur.as_ref().filter(|o| o.object_id as i64 == id) {
            return !o.remove && !inactive(&o.behavior);
        }
        let Some(a) = self.level.script_object(id as i32) else { return false };
        if let Some(n) = self.s.natives.get(&id).filter(|n| n.actor == a) {
            return !n.obj.remove;
        }
        self.level.actor(a).map_or(false, |x| {
            !x.base().has(state::IS_DESTROYED) && x.as_any().downcast_mut::<ScriptObject>().map_or(true, |o| !o.obj.remove && !inactive(&o.obj.behavior))
        })
    }

    /// A behavior value (`jjBEHAVIOR` assigned a function or a `BEHAVIOR::Behavior`) as the object keeps it
    fn behavior_of(&mut self, v: &Value) -> Behavior {
        match v {
            Value::Func(Some(f)) => {
                let i = self.s.behaviors.iter().position(|b| matches!(b, Value::Func(Some(g)) if g.func == f.func && g.this.is_none() && f.this.is_none()));
                let i = i.unwrap_or_else(|| {
                    self.s.behaviors.push(v.clone());
                    self.s.behaviors.len() - 1
                });
                Behavior::Script(i as u32)
            }
            // an object implementing `jjBEHAVIORINTERFACE`
            Value::Ref(Some(_)) if !matches!(v, Value::Ref(Some(o)) if matches!(&*o.borrow(), Object::NativeValue { .. })) => {
                let i = self.s.behaviors.iter().position(|b| b.same_object(v)).unwrap_or_else(|| {
                    self.s.behaviors.push(v.clone());
                    self.s.behaviors.len() - 1
                });
                Behavior::Script(i as u32)
            }
            // a native behavior (`BEHAVIOR::DEFAULT`...): a script object does not run one
            Value::Int(b) if *b != 0 => Behavior::Native(*b as u32),
            _ => Behavior::None,
        }
    }

    fn behavior_value(&self, b: Behavior) -> Value {
        match b {
            Behavior::Script(i) => self.s.behaviors.get(i as usize).cloned().unwrap_or(Value::Int(0)),
            Behavior::Native(b) => Value::Int(b as i64),
            _ => Value::Int(0),
        }
    }

    /// `CaptureLevelPalette()`: what the level's sprites are drawn with, as `jjPalette` and `jjBackupPalette`
    fn capture_palette(&mut self) {
        let c: Vec<Value> = (0..256).map(|i| self.palcolor(self.level.palette.get(i).copied().unwrap_or_default())).collect();
        self.s.palette = self.new_pal(Some(&c));
        self.s.backup = self.new_pal(Some(&c));
    }

    pub(super) fn func_named(&self, name: &str) -> Option<Value> {
        self.s.named.get(name).map(|&f| Value::Func(Some(Rc::new(FuncRef { func: f, this: None }))))
    }

    fn camera(&self) -> (f32, f32) {
        let c = self.level.cameras[0];
        // no camera yet (onLevelLoad(), which already sees the view's size): 0, 0 as JJ2+ (st181) and the C++
        if c.x == 0.0 && c.y == 0.0 {
            return (0.0, 0.0);
        }
        (c.x - (self.level.view_size.0 / 2) as f32, c.y - (self.level.view_size.1 / 2) as f32)
    }

    pub(super) fn palcolor(&self, c: [u8; 3]) -> Value {
        new_obj(Object::NativeValue { ty: self.s.t.palcolor, fields: c.iter().map(|&x| Value::Int(x as i64)).collect() })
    }

    /// The value a C++ `noop()` stub returns: `r` is its `return` expression
    /// What `jjPlayers[id]` with no player there reads, as JJ2+ 6.6d (`st50`): all zero but its number, weapon 1
    /// and, in slot 1, Spaz as the original character (JJ2's second local player); nothing else happens
    fn absent_player(&self, func: usize, name: &str, id: i64) -> Value {
        match name {
            "get_playerID" => Value::Int(id),
            "get_currWeapon" => Value::Int(1),
            "get_charOrig" => Value::Int(if id == 1 { 89 } else { 0 }),
            _ => {
                let head = FUNCS[func].3.split('(').next().unwrap_or("");
                let ty = head.split_whitespace().rev().nth(1).unwrap_or("").trim_start_matches("::");
                match ty {
                    "void" | "" => Value::Void,
                    "bool" => Value::Bool(false),
                    "float" => Value::F32(0.0),
                    "double" => Value::F64(0.0),
                    "string" => Value::Str(Rc::from("")),
                    t if t.ends_with('@') || t.starts_with("jj") => Value::Native(None),
                    _ => Value::Int(0),
                }
            }
        }
    }

    fn stub_value(&self, func: usize, r: &str) -> Value {
        match r {
            "" => Value::Void,
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "0.0f" => Value::F32(0.0),
            "0" => Value::Int(0),
            _ => {
                // `{}`: a default-constructed value of the declared return type
                let head = FUNCS[func].3.split('(').next().unwrap_or("");
                let ty = head.split_whitespace().rev().nth(1).unwrap_or("").trim_start_matches("::");
                match ty {
                    "string" => Value::Str(Rc::from("")),
                    "jjPALCOLOR" => self.palcolor([0, 0, 0]),
                    _ => Value::Void,
                }
            }
        }
    }

    /// `jjEventGet()`, `jjParameterGet()` and the calls that change them. A parameter is some bits (signed if the
    /// length is negative) from bit `offset` on, counted from bit 12 of the event; out of the 32 bits it is 0.
    fn event_call(&mut self, name: &str, a: &[Value]) -> Value {
        let (x, y) = (int(a.first()) as u16 as i32, int(a.get(1)) as u16 as i32);
        let old = self.level.events.original(x, y);
        let get = name.ends_with("Get");
        if name.starts_with("jjEvent") {
            if get {
                return Value::Int((old & 0xff) as i64);
            }
            self.change_event(x, y, old & !0xff | int(a.get(2)) as u8 as u32);
            return Value::Void;
        }
        let narrow = |v: i64| if get { v as i32 as i64 } else { v as i8 as i64 };
        let (first, len) = (narrow(int(a.get(2))) + 12, narrow(int(a.get(3))));
        let bits = len.abs();
        if first < 0 || bits == 0 || first + bits > 32 {
            return if get { Value::Int(0) } else { Value::Void };
        }
        let mask = (u32::MAX as u64 >> (32 - bits)) as u32;
        if get {
            let v = old >> first & mask;
            let signed = len < 0 && v >> (bits - 1) & 1 != 0;
            return Value::Int(if signed { v | !mask } else { v } as i32 as i64);
        }
        self.change_event(x, y, old & !(mask << first) | (int(a.get(4)) as u32 & mask) << first);
        Value::Void
    }

    /// `ChangeOriginalEvent()`: does the event of a tile over, as the import would have converted it
    fn change_event(&mut self, x: i32, y: i32, value: u32) {
        use crate::content::import::{events, jj2_event};
        use crate::event_type::EventType as E;
        let l = &mut *self.level;
        let Some(o) = &l.original else { return };
        if x >= l.events.width || y >= l.events.height || l.events.original.is_empty() || l.events.original(x, y) == value {
            return;
        }
        let params = value >> 12;
        let generator = value as u8 == jj2_event::MODIFIER_GENERATOR;
        let id = if generator { params as u8 } else { value as u8 };
        let mut ctx = events::Ctx { tileset: &o.tileset, level_name: &o.level_name, lighting_start: o.lighting_start, tsf: o.tsf, token_text_ids: &mut Vec::new() };
        let (ty, p) = events::convert(&mut ctx, id, params);
        // (illuminated)
        let flags = value >> 8 & 4;
        l.events.remove_targets(x, y);
        l.tile_map.change_tile_event(x, y, if generator { E::EMPTY } else { ty }, &p);
        match ty {
            _ if generator && ty != E::EMPTY => l.events.add_generator(x, y, ty, &p, (params >> 8) as u8, params >> 16 & 1 != 0, flags),
            E::LEVEL_START => l.events.store_tile_event(x, y, E::EMPTY, 0, None),
            E::WARP_TARGET => {
                l.events.store_tile_event(x, y, E::EMPTY, 0, None);
                l.events.warp_targets.push(crate::content::level::WarpTarget { id: p[0] as u16, pos: ((x * 32 + 16) as f32, (y * 32 + 16) as f32) });
            }
            _ => l.events.store_tile_event(x, y, ty, flags, Some(&p)),
        }
        l.events.original[(x + y * l.events.width) as usize] = value;
    }

    /// `jjPLAYER::SyncPropertiesToBackingStore()` (from `GetPlayerBackingStore()`)
    fn sync_player(&mut self, id: i64) {
        sync_player(self.s, player_in(&mut self.me, self.level, id), id);
    }

    /// A neutral value of the function's return type
    fn nothing(&self, func: usize) -> Value {
        let decl = FUNCS[func].3;
        let head = decl.split('(').next().unwrap_or("");
        let words: Vec<&str> = head.split(|c: char| c.is_whitespace() || c == '&').filter(|w| !w.is_empty() && *w != "const").collect();
        if head.contains('@') {
            return Value::Native(None);
        }
        match words.first().copied().unwrap_or("") {
            "void" => Value::Void,
            "bool" => Value::Bool(false),
            "float" => Value::F32(0.0),
            "double" => Value::F64(0.0),
            "string" => Value::Str(Rc::from("")),
            "jjPALCOLOR" => self.palcolor([0, 0, 0]),
            _ => Value::Int(0),
        }
    }

    pub(super) fn missing(&mut self, what: &str) -> Result<Value, Exception> {
        self.unported = true;
        if !self.s.missing.iter().any(|m| m == what) {
            if log_enabled() {
                eprintln!("level script: not ported: {what}");
            }
            self.s.missing.push(what.to_string());
        }
        exc(format!("{what} is not supported"))
    }

    /// Extended: a player's `jjPLAYERDRAW` as JJ2+ hands it to `onPlayerDraw()` (measured, st166/st167), read
    /// through the same properties a script sees so the C++ (`jjPLAYERDRAW::Reset()`) gets the same; and the
    /// defaults of what would make it drawn as a script sprite
    fn player_draw_defaults(&mut self, id: i64) -> ((HashMap<&'static str, Value>, u32), HashMap<&'static str, Value>) {
        let mut get = |n: &str| self.player_call(n, id, &mut []).unwrap_or(Value::Int(0));
        let (inv, blink) = (get("get_invincibility").as_i64(), get("get_blink").as_i64());
        let (shield, shield_time) = (get("get_shieldType").as_i64(), get("get_shieldTime").as_i64());
        let anti_grav = get("get_antiGrav").as_bool();
        let airboard = get("get_fly").as_i64() as i32 == -1;
        let (light_type, light) = (get("get_lightType").as_i64(), get("get_light").as_i64());
        let cur_frame = get("get_curFrame").as_i64();
        let (own_mode, own_param) = (get("get_spriteMode").as_i64(), get("get_spriteParam").as_i64());
        let fast = get("get_xSpeed").as_f64().abs() >= 4.0;
        let frozen = self.s.pwrap.get(&(id, "frozen")).is_some_and(|v| v.as_i64() as i8 != 0);
        let (frozen, left, sugar, flare) = match player(self.level, id) {
            Some(p) => (frozen || p.base.frozen_time_left > 0.0, p.base.has(state::IS_FACING_LEFT), p.sugar_rush_left > 0.0, p.weapon_flare_time > 0.0),
            None => (frozen, false, false, false),
        };
        let trail = {
            let t = self.s.trail_left.entry(id).or_insert(0);
            *t = if fast { 45 } else { (*t - 1).max(0) };
            *t > 0
        };
        // blinking: hidden 5 ticks of each 9 (JJ2+ measured: blink % 9 in 0, 5..8); a negative invincibility
        // counts the same way here (JJ2+ times that part by the screen frames)
        let b = if blink > 0 { blink } else if inv < 0 { -inv } else { 0 };
        let sprite = b <= 0 || matches!(b % 9, 1..=4);
        // the player's own (JJ2+ measured), frozen drawn as SPRITE::FROZEN
        let mode = if frozen { 16 } else { own_mode };
        let x_scale = if left { -1.0 } else { 1.0 };
        let y_scale = if anti_grav { -1.0 } else { 1.0 };
        let mut d = HashMap::new();
        for (k, v) in [
            ("name", Value::Bool(false)),
            ("sprite", Value::Bool(sprite)),
            ("sugarRush", Value::Bool(sugar)),
            ("gunFlash", Value::Bool(flare)),
            ("invincibility", Value::Bool(inv > 0)),
            ("trail", Value::Bool(trail)),
            ("morphingExplosions", Value::Bool(self.s.pwrap.get(&(id, "morphLeft")).is_some_and(|v| v.as_i64() > 0))),
            ("airboardBouncingMotion", Value::Bool(airboard)),
            ("airboardPuff", Value::Bool(airboard)),
            ("spriteMode", Value::Int(mode)),
            ("spriteParam", Value::Int(own_param as u8 as i64)),
            ("lightType", Value::Int(light_type)),
            ("light", Value::Int(light)),
            ("layer", Value::Int(4)),
            ("curFrame", Value::Int(cur_frame)),
            ("angle", Value::Int(0)),
            ("xOffset", Value::F32(0.0)),
            ("yOffset", Value::F32(0.0)),
            ("xScale", Value::F32(x_scale)),
            ("yScale", Value::F32(y_scale)),
            ("flag", Value::Int(-1)),
        ] {
            d.insert(k, v);
        }
        let shields = if shield > 0 && shield_time > -128 { 1u32.checked_shl(shield as u32).unwrap_or(0) } else { 0 };
        let defaults = d.clone();
        ((d, shields), defaults)
    }

    /// Extended: a morph with `morphEffect` into anything but the frog (which has its own transformation) gives 36
    /// ticks of morphing explosions (JJ2+ 6.6d, st172/st173)
    pub(super) fn morph_effect(&mut self, id: i64, before: u8, now: u8, effect: bool) {
        if effect && now != before && char_of(now) != 47 {
            self.s.pwrap.insert((id, "morphLeft"), Value::Int(36));
        }
    }

    /// Extended: the morphing explosions, at the start of each tick after the objects ran: one EXPLOSION a tick for 34
    /// ticks near the player, in AMMO animations 71, 82, 6, 7 and round (JJ2+ 6.6d, st172/st173; where exactly is
    /// JJ2's randomness, here the same small hash in both ports)
    pub(super) fn morph_explosions(&mut self) {
        const ANIMS: [u32; 4] = [71, 82, 6, 7];
        for id in 0..self.level.players.len() as i64 {
            let left = self.s.pwrap.get(&(id, "morphLeft")).map_or(0, Value::as_i64);
            if left <= 0 {
                continue;
            }
            let left = left - 1;
            self.s.pwrap.insert((id, "morphLeft"), Value::Int(left));
            let k = 36 - left;
            if !(1..=34).contains(&k) {
                continue;
            }
            let Some(pos) = player(self.level, id).map(|p| p.base.pos) else { continue };
            let h = (self.ticks as u32).wrapping_mul(1103515245).wrapping_add(12345).wrapping_add((id as u32).wrapping_mul(7919)) >> 8;
            let (dx, dy) = ((h % 31) as f32 - 15.0, ((h >> 5) % 31) as f32 - 15.0);
            let first = self.first_anim(0);
            let anims = Some(crate::script::anims::Source::Table(self.table()));
            let preset = self.preset(23);
            let oid = self.level.add_script_controlled_object(preset, pos.x + dx, pos.y + dy, Behavior::Native(crate::script::object::EXPLOSION_BEHAVIOR), anims) as i64;
            if let Some(o) = self.obj(oid) {
                o.cur_anim = first.wrapping_add(ANIMS[(k as usize - 1) % 4]) as i32;
            }
        }
    }

    fn player_call(&mut self, name: &str, id: i64, a: &mut [Value]) -> Result<Value, Exception> {
        if name == "doesCollide" {
            let Some(Value::Native(Some((_, o)))) = a.first().cloned() else { return Ok(Value::Bool(false)) };
            return Ok(Value::Bool(self.obj_touches_player(o, id, boolean(a.get(1)))));
        }
        if name == "getObjectHitForce" {
            let t = match a.first() {
                Some(Value::Native(Some((_, t)))) => Some(*t),
                _ => None,
            };
            return Ok(Value::Int(self.object_hit_force(id, t) as i64));
        }
        if name == "fireBullet" {
            let gun = int(a.first()) as u8;
            let flag = |i: usize| a.get(i).map_or(true, |v| boolean(Some(v)));
            let (deplete, require) = (flag(1), flag(2));
            let (dir, angle) = match a.get(3) {
                Some(Value::F32(f)) => (4, Some(*f)),
                Some(Value::F64(f)) => (4, Some(*f as f32)),
                Some(v) => (int(Some(v)) as u32, None),
                None => (4, None),
            };
            return Ok(Value::Int(self.player_fire_bullet(id, gun, deplete, require, dir, angle)));
        }
        if name == "objectHit" {
            let Some(Value::Native(Some((_, t)))) = a.first().cloned() else { return Ok(Value::Bool(false)) };
            return Ok(Value::Bool(self.object_hit_by_player(t, id, int(a.get(1)) as i32, int(a.get(2)) as u32)));
        }
        if let Some(v) = self.player_more(name, id, a) {
            return Ok(v);
        }
        let level = &mut *self.level;
        let me = &mut self.me;
        macro_rules! p {
            () => {
                match player_in(me, level, id) {
                    Some(p) => p,
                    None => return Ok(Value::Void),
                }
            };
        }
        Ok(match name {
            "get_xPos" => Value::F32(p!().base.pos.x),
            "get_yPos" => Value::F32(p!().base.pos.y),
            "set_xPos" | "set_yPos" => {
                let v = flt(a.first());
                let p = p!();
                // the hitbox goes along, as with move_instantly() (a platform tests it before the next update)
                let d = if name == "set_xPos" { crate::actors::Vec2::new(v - p.base.pos.x, 0.0) } else { crate::actors::Vec2::new(0.0, v - p.base.pos.y) };
                p.base.aabb_inner = p.base.aabb_inner.offset(d);
                if name == "set_xPos" {
                    p.base.pos.x = v;
                } else {
                    p.base.pos.y = v;
                }
                p.base.reset_path_tracking();
                Value::F32(v)
            }
            "get_jumpStrength" => Value::F32(p!().jump_strength),
            "set_jumpStrength" => {
                let v = flt(a.first());
                p!().jump_strength = v;
                Value::F32(v)
            }
            "get_xSpeed" => Value::F32(p!().base.speed.x),
            "get_ySpeed" => Value::F32(p!().base.speed.y),
            "set_xSpeed" => {
                let v = flt(a.first());
                p!().base.speed.x = v;
                Value::F32(v)
            }
            "set_ySpeed" => {
                let v = flt(a.first());
                p!().base.speed.y = v;
                Value::F32(v)
            }
            "get_health" => Value::Int(p!().base.health as i8 as i64),
            "get_cameraX" => Value::F32(self.camera().0),
            "get_cameraY" => Value::F32(self.camera().1),
            "hurt" => {
                // forceHurt gets past the invulnerability (the blinking after a hit included); the attacker only
                // matters online (who gets the roast)
                let amount = a.first().map_or(1, Value::as_i64) as i32;
                let force = a.get(1).is_some_and(Value::as_bool);
                Value::Bool(self.with_player(id, |p, level| p.take_damage_ex(level, amount, 0.0, force)).unwrap_or(false))
            }
            "activateBoss" => {
                let on = a.first().is_none_or(Value::as_bool);
                if !on {
                    level.set_active_boss(None);
                    return Ok(Value::Bool(true));
                }
                let boss = self.s.boss;
                if self.cur.as_ref().is_some_and(|o| o.object_id as i32 == boss) {
                    if let Some(b) = self.boss.as_deref_mut() {
                        *b = true;
                    }
                    return Ok(Value::Bool(true));
                }
                let r = level.script_object(boss).and_then(|a| level.take_actor(a).map(|x| (a, x)));
                match r {
                    Some((aid, mut actor)) => {
                        let ok = actor.as_any().downcast_mut::<ScriptObject>().is_some_and(|o| o.activate_as_boss(level));
                        level.put_actor(aid, actor);
                        Value::Bool(ok)
                    }
                    None => {
                        // BroadcastTriggeredEvent(player, AreaActivateBoss, nullptr): the first boss in the
                        // level (a script object is one) or, with none, the level ends
                        let initiator = {
                            let p = p!();
                            (p.player_index, p.base.pos)
                        };
                        let out = me.as_deref_mut().filter(|p| p.player_index as i64 == id);
                        level.activate_boss_from(Some(initiator), out, &[]);
                        level.broadcast_triggered_event(crate::event_type::EventType::AREA_ACTIVATE_BOSS, &[]);
                        Value::Bool(true)
                    }
                }
            }
            // field accessors, as JJ2PlusDefinitions.cpp (FramesPerSecond = 60, JJ2 ticks at 70)
            "get_score" | "get_scoreDisplayed" => Value::Int(p!().score as i64),
            "set_score" | "set_scoreDisplayed" | "setScore" => {
                let p = p!();
                p.score = int(a.first()) as i32;
                Value::Int(p.score as i64)
            }
            "get_xAcc" => Value::F32(p!().base.external_force.x),
            "get_yAcc" => Value::F32(p!().base.external_force.y),
            "set_xAcc" => Value::F32({
                let p = p!();
                p.base.external_force.x = flt(a.first());
                p.base.external_force.x
            }),
            "set_yAcc" => Value::F32({
                let p = p!();
                p.base.external_force.y = flt(a.first());
                p.base.external_force.y
            }),
            "get_xOrg" => Value::F32(p!().checkpoint_pos.x),
            // the position the player respawns at
            "set_xOrg" => {
                let v = flt(a.first());
                p!().checkpoint_pos.x = v;
                Value::F32(v)
            }
            "set_yOrg" => {
                let v = flt(a.first());
                p!().checkpoint_pos.y = v;
                Value::F32(v)
            }
            "get_yOrg" => Value::F32(p!().checkpoint_pos.y),
            "get_currTile" => {
                let p = p!();
                Value::Int(((p.base.pos.x as i32) / 32 + (p.base.pos.y as i32) / 32 * 65536) as i64)
            }
            "set_health" => {
                let v = int(a.first()) as i8;
                p!().base.health = v as i32;
                Value::Int(v as i64)
            }
            "get_fastfire" => Value::Int((p!().weapon_upgrades[0] >> 1) as i64),
            "set_fastfire" => {
                let v = int(a.first()) as i32;
                let p = p!();
                p.weapon_upgrades[0] = ((p.weapon_upgrades[0] as i32 & 1) | (v << 1)) as u8;
                Value::Int(v as i64)
            }
            "get_currWeapon" => Value::Int(p!().current_weapon as i64 + 1),
            "set_currWeapon" => {
                let v = int(a.first()) as i8;
                let p = p!();
                if !(1..=9).contains(&v) {
                    return Ok(Value::Int(p.current_weapon as i64 + 1));
                }
                p.current_weapon = v as usize - 1;
                Value::Int(v as i64)
            }
            // as JJ2+ 6.6d (st187): negative while blinking (spawn, hurt) and counting up to 0, positive with the
            // shield/sparkles and counting down; a script writing it chooses which (and clears the blink counter)
            "get_invincibility" => {
                let p = p!();
                let ticks = (p.invulnerable_time * 70.0 / 60.0) as i32 as i64;
                Value::Int(if p.invulnerable_type() == crate::actors::player::InvulnerableType::Blinking { -ticks } else { ticks })
            }
            "set_invincibility" => {
                let v = int(a.first()) as i32;
                let p = p!();
                let ty = if v < 0 { crate::actors::player::InvulnerableType::Blinking } else { crate::actors::player::InvulnerableType::Shielded };
                p.set_invulnerability(v.unsigned_abs() as f32 * 60.0 / 70.0, ty);
                p.script_blink = 0.0;
                Value::Int(v as i64)
            }
            // as JJ2+ 6.6d (st187): from what is left (a blinking one counted as positive), and positive after it
            // (-50 extended by 30 is 80); never below zero
            "extendInvincibility" => {
                let v = int(a.first()) as i32;
                let p = p!();
                let left = (p.invulnerable_time + v as f32 * 60.0 / 70.0).max(0.0);
                p.set_invulnerability(left, crate::actors::player::InvulnerableType::Shielded);
                Value::Int((left * 70.0 / 60.0) as i32 as i64)
            }
            // as JJ2+ 6.6d (st187): its own counter, set with invincibility by spawn/hurt blinking, towards 0 either way
            "get_blink" => Value::Int((p!().script_blink * 70.0 / 60.0) as i32 as i64),
            "set_blink" => {
                let v = int(a.first()) as i32;
                p!().script_blink = v as f32 * 60.0 / 70.0;
                Value::Int(v as i64)
            }
            "get_food" => Value::Int(p!().food_eaten as i64),
            "set_food" => {
                let p = p!();
                p.food_eaten = int(a.first()) as i32;
                Value::Int(p.food_eaten as i64)
            }
            "get_coins" => Value::Int(p!().coins as i64),
            "set_coins" => {
                let p = p!();
                p.coins = int(a.first()) as i32;
                Value::Int(p.coins as i64)
            }
            "testForCoins" => {
                let n = int(a.first()) as i32;
                let p = p!();
                if n > p.coins {
                    return Ok(Value::Bool(false));
                }
                p.add_coins(-n);
                Value::Bool(true)
            }
            "get_gems" => Value::Int(p!().gems.get(int(a.first()) as u32 as usize).copied().unwrap_or(0) as i64),
            "set_gems" => {
                let ty = int(a.first()) as u32 as usize;
                let p = p!();
                if let Some(g) = p.gems.get_mut(ty) {
                    *g = int(a.get(1)) as i32;
                }
                Value::Int(p.gems.get(ty).copied().unwrap_or(0) as i64)
            }
            "testForGems" => {
                let n = int(a.first()) as i32;
                let ty = int(a.get(1)) as u32 as usize;
                let p = p!();
                // the C++ keeps the count in a uint8
                let current = p.gems.get(ty).copied().unwrap_or(0) as u8 as i32;
                if n <= current {
                    if n > 0 {
                        p.gems[ty] -= n;
                    }
                    Value::Bool(true)
                } else {
                    Value::Bool(false)
                }
            }
            "get_shieldType" => Value::Int(p!().active_shield as i64),
            "set_shieldType" => {
                let v = int(a.first()) as i32;
                if (0..5).contains(&v) {
                    p!().active_shield = v as u8;
                }
                Value::Int(v as i64)
            }
            "get_shieldTime" => Value::Int((p!().active_shield_time * 70.0 / 60.0) as i32 as i64),
            "set_shieldTime" => {
                let v = int(a.first()) as i32;
                p!().active_shield_time = v as f32 * 60.0 / 70.0;
                Value::Int(v as i64)
            }
            "get_ballTime" => Value::Int((p!().in_tube_time * 70.0 / 60.0) as i32 as i64),
            "get_playerID" => Value::Int(p!().player_index as i8 as i64),
            "get_localPlayerID" => Value::Int(p!().player_index as i32 as i64),
            "get_running" => Value::Bool(p!().is_run_pressed),
            "set_running" => {
                let p = p!();
                p.is_run_pressed = a.first().is_some_and(Value::as_bool);
                Value::Bool(p.is_run_pressed)
            }
            "get_stoned" => Value::Int((p!().dizzy_time * 70.0 / 60.0) as i32 as i64),
            "set_stoned" => {
                let v = int(a.first()) as i32;
                p!().set_dizzy(v as f32 * 60.0 / 70.0);
                Value::Int(v as i64)
            }
            "get_noFire" => Value::Bool(!p!().weapon_allowed),
            "set_noFire" => {
                let v = a.first().is_some_and(Value::as_bool);
                p!().weapon_allowed = !v;
                Value::Bool(v)
            }
            // what the script set (an airboard or copter turns the player's gravity off too, which JJ2+ doesn't count)
            "get_antiGrav" => {
                let _ = p!();
                Value::Bool(self.s.pwrap.get(&(id, "antiGrav")).is_some_and(|v| v.as_i64() != 0))
            }
            "set_antiGrav" => {
                let v = a.first().is_some_and(Value::as_bool);
                p!().base.set(state::APPLY_GRAVITATION, !v);
                self.s.pwrap.insert((id, "antiGrav"), Value::Int(v as i64));
                Value::Bool(v)
            }
            // Extended: the animation of the player's set its current converted animation came from
            // (`content::rabbit_anims`); one only Resurrection has leaves the number at the last one that matched
            // the way the player faces, and setting it turns the player (as JJ2+ does)
            "get_direction" => Value::Int(if p!().base.has(state::IS_FACING_LEFT) { -1 } else { 1 }),
            "set_direction" => {
                let v = int(a.first()) as i8;
                p!().base.set(state::IS_FACING_LEFT, v < 0);
                self.s.pwrap.insert((id, "direction"), Value::Int(v as i64));
                Value::Int(v as i64)
            }
            // the character's animation set: JJ2+'s CHAR values are the set numbers
            "get_setID" => Value::Int(char_of(p!().player_type)),
            "get_curAnim" | "get_curFrame" | "get_frameID" => {
                let shown = {
                    let p = p!();
                    p.base.active_animation().and_then(|a| a.jj2).map(|j| (j, p.base.renderer.current_frame.max(0) as u8))
                };
                let key = (id, "shown");
                if let Some(((set, anim), frame)) = shown {
                    let t = self.table();
                    let first = t.borrow_mut().first_anim(set as u32, &|n| self.library(n));
                    self.s.pwrap.insert(key, Value::Int((first as u16).wrapping_add(anim as u16) as i64 | (frame as i64) << 16));
                }
                let v = self.s.pwrap.get(&key).map_or(0, Value::as_i64);
                let (anim, frame) = (v as u16, (v >> 16) as u8);
                match name {
                    "get_curAnim" => Value::Int(anim as i64),
                    "get_frameID" => Value::Int(frame as i64),
                    _ => Value::Int(if anim == 0 { 0 } else { self.table().borrow().cur_frame(anim as u32, frame as u32) as i64 }),
                }
            }
            // not drawn (JJ2+: "Invisible players don't have their sprites or names drawn")
            "get_invisibility" => Value::Bool(p!().script_invisible),
            "set_invisibility" => {
                let v = boolean(a.first());
                p!().script_invisible = v;
                Value::Bool(v)
            }
            "get_noclipMode" => Value::Bool(!p!().base.has(state::COLLIDE_WITH_TILESET)),
            "set_noclipMode" => {
                let v = a.first().is_some_and(Value::as_bool);
                p!().base.set(state::COLLIDE_WITH_TILESET, !v);
                Value::Bool(v)
            }
            "get_powerup" => {
                let p = p!();
                Value::Bool(p.weapon_upgrades[weapon(p, int(a.first()))] & 1 == 1)
            }
            "set_powerup" => {
                let v = a.get(1).is_some_and(Value::as_bool);
                let p = p!();
                let w = weapon(p, int(a.first()));
                // (the bits above the powerup are the fast fire)
                p.weapon_upgrades[w] = p.weapon_upgrades[w] & !1 | v as u8;
                Value::Bool(v)
            }
            // whole shots (the engine counts 256 to one; the blaster has no end)
            "get_ammo" => {
                let p = p!();
                let n = p.weapon_ammo[weapon(p, int(a.first()))];
                Value::Int(if n == u32::MAX { 99 } else { (n / 256) as i64 })
            }
            "get_max_ammunition" => {
                let prefs = level.prefs;
                Value::Int(p!().ammo_limit(&prefs) as i64)
            }
            "set_ammo" => {
                let v = int(a.get(1)) as i32;
                let prefs = level.prefs;
                let p = p!();
                let w = weapon(p, int(a.first()));
                p.set_script_ammo(w, v, &prefs);
                Value::Int(v as i64)
            }
            "get_charCurr" => Value::Int(char_of(p!().player_type)),
            "startSugarRush" => {
                // not while the player's bossActivated is set
                if self.s.pwrap.get(&(id, "bossActive")).is_some_and(Value::as_bool) {
                    return Ok(Value::Bool(false));
                }
                let t = int(a.first()) as i32;
                p!().activate_sugar_rush(t as f32 * 60.0 / 70.0);
                Value::Bool(true)
            }
            "kill" => {
                self.with_player(id, |p, level| crate::actors::decrease_health(p, level, i32::MAX, None));
                Value::Void
            }
            _ => return self.missing(&format!("jjPLAYER::{name}")),
        })
    }

    fn obj_call(&mut self, name: &str, id: i64, a: &mut [Value]) -> Result<Value, Exception> {
        match name {
            "objectHit" => {
                if let Some(Value::Native(Some((_, t)))) = a.first().cloned() {
                    self.object_hit_by_bullet(id, t, int(a.get(1)) as u32);
                }
                return Ok(Value::Native(None));
            }
            "get_isActive" => return Ok(Value::Bool(self.obj_active(id))),
            // drawing only
            "particlePixelExplosion" => {
                if let Some(o) = self.obj(id) {
                    let (at, frame, direction) = ((o.x_pos, o.y_pos), o.cur_frame, o.direction as i32);
                    self.pixel_explosion(at, frame, direction, int(a.first()) as i32);
                }
                return Ok(Value::Void);
            }
            "draw" => {
                self.paint_object(id);
                return Ok(Value::Int(0));
            }
            _ => {}
        }
        let t = self.s.t;
        let behavior = match name {
            "set_behavior" | "behave" => Some(self.behavior_of(a.first().unwrap_or(&Value::Void))),
            _ => None,
        };
        // A built-in behavior runs once and the object keeps its own (JJ2+ 6.6d); of them only the bullets are emulated
        if name == "behave" && !matches!(behavior, Some(Behavior::Script(_) | Behavior::Jj1)) {
            if let Some(Behavior::Native(b)) = behavior {
                if crate::script::object::is_bullet_behavior(b) {
                    self.native_behave(id, b);
                }
            }
            return Ok(Value::Void);
        }
        if name == "fireBullet" {
            return Ok(Value::Int(self.fire_object_bullet(id, int(a.first()) as u8)));
        }
        if name == "pathMovement" {
            let Some(o) = self.obj(id) else { return Ok(Value::Void) };
            let mut c = o.clone();
            crate::script::object::path_movement(&mut c, &mut self.level);
            if let Some(o) = self.obj(id) {
                *o = c;
            }
            return Ok(Value::Void);
        }
        // as JJ2+ 6.6d (measured: once every 8 ticks; x speed, x acceleration and direction turn round, the y speed is
        // random, the bullet flies on); JJ2's own random numbers and its sparks aren't emulated
        // measured (st39-st42): maxDistance is compared with the square of the distance, and the throw is half the horizontal distance, up to 8, away from the object (real JJ2+ stopped throwing a
        // player after it had thrown them to the right once; not copied); hurting players and blastObjects wait
        if name == "blast" {
            let max = int(a.first()) as f32;
            let Some(o) = self.obj(id) else { return Ok(Value::Void) };
            let (x, y) = (o.x_pos, o.y_pos);
            self.blast_players(x, y, max, Some(id));
            if boolean(a.get(1)) {
                self.blast_objects(id, int(a.first()) as i32);
            }
            return Ok(Value::Void);
        }
        if name == "ricochet" {
            let now = self.ticks;
            let o = if id >= 0 { self.obj_any(id, false) } else if let Some(o) = self.obj(id) { o } else { return Ok(Value::Bool(false)) };
            if now - o.last_ricochet < 8 {
                return Ok(Value::Bool(false));
            }
            o.last_ricochet = now;
            o.x_speed = -o.x_speed + 0.0;
            o.x_acc = -o.x_acc + 0.0;
            o.direction = o.direction.wrapping_neg();
            let at = (o.x_pos, o.y_pos);
            let y_speed = self.level.rng.next_float_range(-5.0, 5.0);
            if let Some(o) = self.obj(id) {
                o.y_speed = y_speed;
            }
            let sample = 9 + self.level.rng.next_range(0, 3) as i64; // SOUND::AMMO_BUL1..
            self.play_sample(sample, Some(at), 63, 0);
            return Ok(Value::Bool(true));
        }
        if name == "grantPickup" {
            let player = native_id(a.first());
            if let Some(o) = self.obj(id).map(|o| o.clone()) {
                if a.first().is_some_and(|v| !matches!(v, Value::Native(None))) {
                    self.grant_pickup(&o, player as i32, int(a.get(1)) as i32);
                }
            }
            return Ok(Value::Void);
        }
        if name == "bePlatform" || name == "clearPlatform" {
            let actor = self.level.script_object(id as i32);
            let is_cur = self.cur.as_ref().is_some_and(|o| o.object_id as i64 == id);
            let Some(o) = self.obj(id) else { return Ok(Value::Void) };
            if name == "bePlatform" {
                o.platform_request = Some((flt(a.first()), flt(a.get(1)), int(a.get(2)) as i32, int(a.get(3)) as i32));
                o.clear_platform = false;
                return Ok(Value::Void);
            }
            // ClearPlatform(): only a platform lets the players standing on it go
            o.platform_request = None;
            if !o.is_platform {
                return Ok(Value::Void);
            }
            o.clear_platform = true;
            if let Some(act) = actor {
                if !is_cur {
                    if let Some(x) = self.level.actor(act).and_then(|x| x.as_any().downcast_mut::<crate::script::object::ScriptObject>()) {
                        x.obj.clear_platform = false;
                        x.clear_platform();
                    }
                }
                self.level.release_script_platform(act);
                if let Some(me) = self.me.as_deref_mut() {
                    if me.carrying_object == Some(act) {
                        me.cancel_carrying_object(Some(act));
                    }
                }
            }
            return Ok(Value::Void);
        }
        if matches!(name, "findNearestPlayer" | "putOnGround") {
            let Some((x, y)) = self.obj(id).map(|o| (o.x_pos, o.y_pos)) else { return Ok(Value::Int(-1)) };
            if name == "putOnGround" {
                let y = self.ground(x, y, boolean(a.first()));
                if let Some(o) = self.obj(id) {
                    o.y_pos = y;
                    o.y_speed = 0.0;
                }
                return Ok(Value::Void);
            }
            let (p, d) = self.nearest_player((x, y), int(a.first()) as i32);
            if let Some(out) = a.get_mut(1) {
                *out = Value::Int(d as i64);
            }
            return Ok(Value::Int(p));
        }
        if name == "doesCollide" && matches!(a.first(), Some(Value::Native(Some((t, _)))) if *t == self.s.t.player) {
            let player = native_id(a.first());
            return Ok(Value::Bool(self.obj_touches_player(id, player as i64, boolean(a.get(1)))));
        }
        if name == "doesCollide" && matches!(a.first(), Some(Value::Native(Some((t, _)))) if *t == self.s.t.obj) {
            let place = |o: &JjObj| (o.cur_frame, o.x_pos as i32, o.y_pos as i32, o.direction as i32);
            let one = self.obj(id).map(|o| place(o));
            let two = self.obj(native_id(a.first()) as i32 as i64).map(|o| place(o));
            let (Some(one), Some(two)) = (one, two) else { return Ok(Value::Bool(false)) };
            return Ok(Value::Bool(self.table().borrow_mut().collide(one, two, boolean(a.get(1)))));
        }
        // (the set a sprite is asked from is loaded if need be)
        let wanted_set = if name == "determineCurAnim" { self.first_anim(int(a.first()) as u8 as u32) } else { 0 };
        let table = self.table();
        let r = {
            // (the properties of a deleted object are what it was left as, JJ2+ st177)
            let accessor = name.starts_with("get_") || name.starts_with("set_");
            let o = if id >= 0 { self.obj_any(id, accessor) } else if let Some(o) = self.obj(id) { o } else { return Ok(Value::Void) };
            match name {
                "delete" | "deactivate" => {
                    o.remove = true;
                    // (the one behaving goes once its behavior is done)
                    if id >= 0 && !self.cur.as_ref().is_some_and(|o| o.object_id as i64 == id) {
                        if let Some(a) = self.level.script_object(id as i32).and_then(|a| self.level.actor(a)) {
                            a.base_mut().state |= state::IS_DESTROYED;
                        }
                    }
                    Value::Void
                }
                "get_bulletHandling" => Value::Int(o.bullet_handling as i64),
                "set_bulletHandling" => {
                    o.bullet_handling = int(a.first()) as u32;
                    Value::Int(o.bullet_handling as i64)
                }
                "get_playerHandling" => Value::Int(o.player_handling as i64),
                "set_playerHandling" => {
                    o.player_handling = int(a.first()) as u32;
                    Value::Int(o.player_handling as i64)
                }
                "get_isTarget" => Value::Bool(o.is_target),
                "set_isTarget" => {
                    o.is_target = boolean(a.first());
                    Value::Bool(o.is_target)
                }
                "get_creatorID" => Value::Int(o.creator_id as i64),
                "set_creatorID" => {
                    o.creator_id = int(a.first()) as u16;
                    Value::Int(o.creator_id as i64)
                }
                "get_creatorType" => Value::Int(o.creator_type as i64),
                "set_creatorType" => {
                    o.creator_type = int(a.first()) as u32;
                    Value::Int(o.creator_type as i64)
                }
                "get_causesRicochet" | "get_isFreezable" | "get_isBlastable" | "get_triggersTNT" | "set_causesRicochet" | "set_isFreezable" | "set_isBlastable" | "set_triggersTNT" => {
                    let f = match &name[4..] {
                        "causesRicochet" => &mut o.causes_ricochet,
                        "isFreezable" => &mut o.freezable,
                        "isBlastable" => &mut o.blastable,
                        _ => &mut o.triggers_tnt,
                    };
                    if name.starts_with("set") {
                        *f = boolean(a.first());
                    }
                    Value::Bool(*f)
                }
                "get_var" => Value::Int(o.vars.get(int(a.first()) as u8 as usize).copied().unwrap_or(0) as i64),
                "set_var" => {
                    if let Some(v) = o.vars.get_mut(int(a.first()) as u8 as usize) {
                        *v = int(a.get(1)) as i32;
                    }
                    Value::Int(int(a.get(1)) as i32 as i64)
                }
                "unfreeze" => Value::Int(std::mem::take(&mut o.freeze) as i64),
                "beSolid" => {
                    o.solid = true;
                    Value::Int(0)
                }
                "determineCurFrame" => {
                    let n = table.borrow().cur_frame(o.cur_anim as u16 as u32, o.frame_id as u32);
                    if a.first().map_or(true, |v| v.as_i64() != 0) {
                        o.cur_frame = n;
                    }
                    Value::Int(n as i64)
                }
                "determineCurAnim" => {
                    let n = (wanted_set as i64 + int(a.get(1)) as u8 as i64) as i16;
                    if a.get(2).map_or(true, |v| v.as_i64() != 0) {
                        o.cur_anim = n as i32;
                    }
                    Value::Int(n as i64)
                }
                "get_deactivates" => Value::Bool(o.deactivates),
                "set_deactivates" => {
                    o.deactivates = boolean(a.first());
                    Value::Bool(o.deactivates)
                }
                "get_scriptedCollisions" => Value::Bool(o.scripted_collisions),
                "set_scriptedCollisions" => {
                    o.scripted_collisions = boolean(a.first());
                    Value::Bool(o.scripted_collisions)
                }
                "set_behavior" | "behave" => {
                    o.behavior = behavior.unwrap_or_default();
                    Value::Void
                }
                _ => {
                    let _ = t;
                    return self.missing(&format!("jjOBJ::{name}"));
                }
            }
        };
        Ok(r)
    }

    /// What a script reaches through `jjObjects[id]`: the object, or what a deleted one was left as until its number
    /// is reused (JJ2+, st177); the engine's own lookups (`obj()`) find nothing there, as the C++'s `GetObjectByID()`
    fn obj_seen(&mut self, id: i64) -> Option<&mut JjObj> {
        if id > 0 && self.obj(id).is_none() {
            return self.level.objects.left.get_mut(&(id as i32));
        }
        self.obj(id)
    }

    /// `get_jjObjects(n)`: the object, what a deleted one was left as, or else (an unknown number, 0
    /// included) a new inactive jjOBJ: defaults, writes to it go nowhere
    fn obj_any(&mut self, id: i64, seen: bool) -> &mut JjObj {
        let known = if seen { self.obj_seen(id).is_some() } else { self.obj(id).is_some() };
        if known {
            return if seen { self.obj_seen(id).unwrap() } else { self.obj(id).unwrap() };
        }
        self.s.fresh = JjObj { object_id: id as i16 as _, ..JjObj::default() };
        &mut self.s.fresh
    }

    fn obj_get(&mut self, name: &str, id: i64) -> Result<Value, Exception> {
        let b = self.obj_seen(id).map(|o| o.behavior);
        if name == "behavior" {
            return Ok(self.behavior_value(b.unwrap_or_default()));
        }
        let o = if id >= 0 {
            self.obj_any(id, true)
        } else {
            let Some(o) = self.obj_seen(id) else { return Ok(Value::Int(0)) };
            o
        };
        Ok(match name {
            "xOrg" => Value::F32(o.x_org),
            "yOrg" => Value::F32(o.y_org),
            "xPos" => Value::F32(o.x_pos),
            "yPos" => Value::F32(o.y_pos),
            "xSpeed" => Value::F32(o.x_speed),
            "ySpeed" => Value::F32(o.y_speed),
            "xAcc" => Value::F32(o.x_acc),
            "yAcc" => Value::F32(o.y_acc),
            "curFrame" => Value::Int(o.cur_frame as i64),
            "curAnim" => Value::Int(o.cur_anim as i16 as i64),
            "age" => Value::Int(o.age as i64),
            "energy" => Value::Int(o.energy as i64),
            "state" => Value::Int(o.state as i64),
            "points" => Value::Int(o.points as i64),
            "eventID" => Value::Int(o.event_id as i64),
            "direction" => Value::Int(o.direction as i64),
            "objectID" => Value::Int(o.object_id as i64),
            "counter" => Value::Int(o.counter as i64),
            "creator" => Value::Int(o.creator as i64),
            "killAnim" => Value::Int(o.kill_anim as i64),
            "freeze" => Value::Int(o.freeze as i64),
            "lightType" => Value::Int(o.light_type as i64),
            "frameID" => Value::Int(o.frame_id as i64),
            "noHit" => Value::Int(o.no_hit as i64),
            "light" => Value::Int(o.light as i64),
            "objType" => Value::Int(o.obj_type as i64),
            "justHit" => Value::Int(o.just_hit as i64),
            "oldState" => Value::Int(o.old_state as i64),
            "animSpeed" => Value::Int(o.anim_speed as i64),
            "special" => Value::Int(o.special as i64),
            "doesHurt" => Value::Int(o.does_hurt as i64),
            "counterEnd" => Value::Int(o.counter_end as i64),
            _ => return self.missing(&format!("jjOBJ.{name}")),
        })
    }

    fn obj_set(&mut self, name: &str, id: i64, v: Value) -> Result<(), Exception> {
        if name == "behavior" {
            let b = self.behavior_of(&v);
            if let Some(o) = self.obj_seen(id) {
                o.behavior = b;
            }
            return Ok(());
        }
        let Some(o) = self.obj_seen(id) else { return Ok(()) };
        let f = v.as_f64() as f32;
        let i = v.as_i64();
        match name {
            "xOrg" => o.x_org = f,
            "yOrg" => o.y_org = f,
            "xPos" => o.x_pos = f,
            "yPos" => o.y_pos = f,
            "xSpeed" => o.x_speed = f,
            "ySpeed" => o.y_speed = f,
            "xAcc" => o.x_acc = f,
            "yAcc" => o.y_acc = f,
            "curFrame" => o.cur_frame = i as u32,
            "curAnim" => o.cur_anim = i as i16 as i32,
            "age" => o.age = i as i32,
            "energy" => o.energy = i as i8,
            "state" => o.state = i as i8,
            "points" => o.points = i as u16,
            "eventID" => o.event_id = i as u8,
            "direction" => o.direction = i as i8,
            "counter" => o.counter = i as i32,
            "creator" => o.creator = i as i32,
            "killAnim" => o.kill_anim = i as i16,
            "freeze" => o.freeze = i as u8,
            "lightType" => o.light_type = i as u8,
            "frameID" => o.frame_id = i as i8,
            "noHit" => o.no_hit = i as i8,
            "light" => o.light = i as i8,
            "objType" => o.obj_type = i as u8,
            "justHit" => o.just_hit = i as u8,
            "oldState" => o.old_state = i as i8,
            "animSpeed" => o.anim_speed = i as i32,
            "special" => o.special = i as i32,
            "doesHurt" => o.does_hurt = i as u8,
            "counterEnd" => o.counter_end = i as u8,
            _ => {
                self.missing(&format!("jjOBJ.{name} ="))?;
            }
        }
        Ok(())
    }

    /// The animations and frames scripts see
    pub(super) fn table(&mut self) -> Rc<RefCell<AnimTable>> {
        if let Some(t) = &self.s.anims {
            return t.clone();
        }
        let t = Rc::new(RefCell::new(AnimTable::new(&|n| self.library(n))));
        self.s.anims = Some(t.clone());
        t
    }

    /// An animation library a script names
    pub(super) fn library(&self, name: &str) -> Option<Rc<Vec<u8>>> {
        let key = name.to_ascii_lowercase();
        if let Some(d) = self.s.libraries.borrow().get(&key) {
            return d.clone();
        }
        let d = match self.s.files.get(&key) {
            Some(d) => Some(d.clone()),
            None => self.level.sound.script_file(name).and_then(|p| std::fs::read(p).ok()),
        };
        let d = d.map(Rc::new);
        self.s.libraries.borrow_mut().insert(key, d.clone());
        d
    }

    /// `ResolveSampleBuffer()`: the script's own file for a sample number, or the converted stock sample
    fn sample(&self, n: i64) -> Option<SoundSet> {
        if let Some(p) = self.s.samples.get(&n) {
            return Some(SoundSet::File(p.clone()));
        }
        let i = SAMPLES.binary_search_by_key(&n, |s| s.0 as i64).ok()?;
        self.s.stock.get(i).is_some_and(|&b| b).then(|| SoundSet::Content(format!("{}.wav", SAMPLES[i].1)))
    }

    /// `LevelScriptLoader::PlaySample()`: at a place, or on the listener; the volume of 64, `rate` 0 is the sample's own
    pub(super) fn play_sample(&mut self, n: i64, at: Option<(f32, f32)>, volume: i64, rate: i64) -> Option<SoundId> {
        let set = self.sample(n)?;
        let water = self.level.water_level;
        let (x, y) = at.unwrap_or_default();
        let gain = volume.clamp(0, 64) as f32 / 64.0;
        let id = self.level.sound.play(set, true, "", crate::actors::Vec2 { x, y }, at.is_none(), gain, 1.0, water);
        if rate > 0 {
            self.level.sound.send(|id| SoundCmd::Rate(id, rate as i32), id);
        }
        id
    }

    /// `jjAnimSets[set].firstAnim`
    pub(super) fn first_anim(&mut self, set: u32) -> u32 {
        let t = self.table();
        let n = t.borrow_mut().first_anim(set, &|n| self.library(n));
        n
    }

    fn global_call(&mut self, func: usize, name: &str, a: &mut [Value]) -> Result<Value, Exception> {
        let t = self.s.t;
        if let Some(v) = self.global_more(func, name, a) {
            return Ok(v);
        }
        Ok(match name {
            "get_jjP" | "get_p" => {
                self.sync_player(0);
                self.native(t.player, 0)
            }
            "get_jjPlayers" | "get_jjLocalPlayers" => {
                let i = int(a.first()) as u8 as i64;
                self.sync_player(i);
                self.native(t.player, i)
            }
            // Roast Tag's bottom feeder and the token owner: none outside those modes (as the C++)
            "get_jjBottomFeeder" | "get_jjTokenOwner" => Value::Native(None),
            "get_jjPlayerCount" | "get_jjLocalPlayerCount" => Value::Int(self.level.players.len() as i64),
            // no black borders: the view is scaled to the window (as the C++'s getBorderWidth())
            "get_jjBorderWidth" | "get_jjBorderHeight" => Value::Int(0),
            "get_jjVerticalSplitscreen" => Value::Bool(self.s.vertical_split),
            "set_jjVerticalSplitscreen" => {
                self.s.vertical_split = boolean(a.first());
                Value::Bool(self.s.vertical_split)
            }
            "get_jjObjects" => self.native(t.obj, int(a.first())),
            "get_jjObjectPresets" => self.native(t.obj, -1 - (int(a.first()) as u8 as i64)),
            "get_jjAnimSets" => self.native(t.animset, int(a.first()) as u32 as i64),
            "get_jjAnimations" => self.native(t.animation, int(a.first()) as u32 as i64),
            "get_jjAnimFrames" => self.native(t.animframe, int(a.first()) as u32 as i64),
            "get_jjTiles" => self.tile_handle(int(a.first()) as u16),
            "get_jjAnimatedTiles" => self.tile_handle(int(a.first()) as u16 | 0x8000),
            "ANIM::get_CUSTOM" => Value::Int(crate::script::anims::FIRST_CUSTOM_SET as i64 + int(a.first())),
            "jjRandom" => Value::Int(self.level.rng.next_u32() as i64),
            "get_jjDifficulty" => Value::Int(self.level.difficulty as i64),
            "get_jjWaterLevel" => Value::F32(self.level.water_level),
            "jjSetWaterLevel" => {
                // without instant the water moves there jjWaterChangeSpeed a frame (Level::begin_frame())
                let y = flt(a.first());
                if a.get(1).map(|v| v.as_bool()).unwrap_or(true) {
                    self.level.water_level = y;
                    self.level.water_target = None;
                } else {
                    self.level.water_target = if y != self.level.water_level { Some(y) } else { None };
                }
                Value::F32(y)
            }
            "get_jjWaterChangeSpeed" => Value::F32(self.level.water_change_speed),
            "set_jjWaterChangeSpeed" => {
                self.level.water_change_speed = flt(a.first());
                Value::F32(self.level.water_change_speed)
            }
            "get_jjWaterLayer" => Value::Int(self.level.water_layer as i64),
            "set_jjWaterLayer" => {
                // as JJ2+ 6.6d: a number that is no layer (MLLE writes 99 or 999) draws no water; for layers 1-8 the
                // water is still drawn in front of all of them (Resurrection's water is one pass over the whole scene)
                self.level.water_layer = int(a.first()) as i32;
                Value::Int(self.level.water_layer as i64)
            }
            "jjMaskedPixel" => Value::Bool(self.masked(int(a.first()) as i32, int(a.get(1)) as i32, 1, 1)),
            "jjGetStaticTile" => Value::Int(self.level.tile_map.static_tile(int(a.first()) as u16) as i64),
            "jjTilesFromTileset" => Value::Bool(self.add_tiles(a)),
            "jjGenerateSettableTileArea" => Value::Void,
            "jjTileGet" => {
                let layer = self.map_layer(int(a.first()) as i32);
                Value::Int(self.level.tile_map.get_tile(layer, int(a.get(1)) as i32, int(a.get(2)) as i32) as i64)
            }
            "jjTileSet" => {
                let tile = int(a.get(3)) as u16;
                let layer = self.map_layer(int(a.first()) as i32);
                self.level.tile_map.set_tile(layer, int(a.get(1)) as i32, int(a.get(2)) as i32, tile);
                Value::Int(tile as i64)
            }
            "jjEventGet" | "jjParameterGet" | "jjEventSet" | "jjParameterSet" => self.event_call(name, a),
            // 1 is translucent, 3 invisible, 4 the caption; the flipped tile is the same one
            "get_jjTileType" | "set_jjTileType" => {
                let tile = int(a.first()) as u16;
                let id = (tile & 0xfff) as usize;
                let Some(types) = self.level.original.as_mut().filter(|_| tile < 0x4000).map(|o| &mut o.tile_types) else {
                    return Ok(Value::Int(a.get(1).map_or(0, |v| v.as_i64() as u8 as i64)));
                };
                let old = types.get(id).copied().unwrap_or(0);
                let Some(v) = a.get(1).map(|v| v.as_i64() as u8) else { return Ok(Value::Int(old as i64)) };
                if v != old {
                    if types.len() <= id {
                        types.resize(id + 1, 0);
                    }
                    types[id] = v;
                    self.level.tile_map.set_tile_alpha(id as u16, match v {
                        1 => 192,
                        3 => 0,
                        _ => 255,
                    });
                }
                Value::Int(v as i64)
            }
            "jjNxt" => {
                use crate::level::exit_type as et;
                let named = matches!(a.first(), Some(Value::Str(_)));
                let mut next = if named { string(a.first()).to_ascii_lowercase() } else { String::new() };
                if let Some(n) = next.strip_suffix(".j2l").filter(|n| !n.is_empty()) {
                    next = n.to_string();
                }
                // a level next to this one, or `episode/level`
                if named && (next.is_empty() || next.starts_with(['/', '\\']) || next.contains(':') || next.split(['/', '\\']).any(|s| s == "..")) {
                    return Ok(Value::Void);
                }
                let flag = |n: usize| a.get(n + named as usize).is_some_and(|v| v.as_i64() != 0);
                let exit = if flag(0) { et::WARP } else { et::NORMAL } | if flag(1) { et::FAST_TRANSITION } else { 0 };
                self.level.begin_level_change(None, exit, &next);
                Value::Void
            }
            "jjAddObject" => {
                let (ev, x, y) = (int(a.first()) as u8, flt(a.get(1)), flt(a.get(2)));
                let creator = (int(a.get(3)) as u16, int(a.get(4)) as u32);
                let behavior = match a.get(5) {
                    Some(v @ Value::Func(Some(_))) => self.behavior_of(&v.clone()),
                    // BEHAVIOR::DEFAULT: a copy of the preset, so a script behavior given to it drives the object
                    v if v.map_or(true, |v| v.as_i64() as i32 == -1) => {
                        if let Some(id) = self.add_from_preset(ev, x, y, creator) {
                            return Ok(Value::Int(id));
                        }
                        // a bullet: a script object flying by the emulated behavior, which runs right away (measured,
                        // st45: a bouncer made at 300 is at 305 with xSpeed 5.25 when jjAddObject() returns)
                        if matches!(self.preset(ev).behavior, Behavior::Native(b) if crate::script::object::is_bullet_behavior(b)) {
                            return Ok(Value::Int(self.add_bullet_object(ev, x, y, creator)));
                        }
                        return Ok(Value::Int(self.add_native(ev, x, y, creator)));
                    }
                    Some(v) => {
                        let id = self.add_native(ev, x, y, creator);
                        if id > 0 {
                            return Ok(Value::Int(id));
                        }
                        // an event without an actor (bullets, ...) with a behavior of its own: JJ2+ makes the
                        // preset's object with that behavior and runs it right away (st58, st59)
                        let b = v.as_i64() as u32;
                        let anims = Some(crate::script::anims::Source::Table(self.table()));
                        let preset = self.preset(ev);
                        let id = self.level.add_script_controlled_object(preset, x, y, Behavior::Native(b), anims) as i64;
                        if let Some(o) = self.obj(id) {
                            (o.creator_id, o.creator_type) = creator;
                        }
                        if crate::script::object::is_bullet_behavior(b) {
                            self.native_behave(id, b);
                        }
                        return Ok(Value::Int(id));
                    }
                    None => return Ok(Value::Int(0)), // (DEFAULT above)
                };
                let anims = Some(crate::script::anims::Source::Table(self.table()));
                let preset = self.preset(ev);
                let id = self.level.add_script_controlled_object(preset, x, y, behavior, anims) as i64;
                if let Some(o) = self.obj(id) {
                    (o.creator_id, o.creator_type) = creator;
                }
                // JJ2 runs the behavior right away
                if let Some(Value::Func(Some(f))) = a.get(5) {
                    self.s.pending.push_back(Pending::Behave(f.func, f.this.clone(), id));
                }
                Value::Int(id)
            }
            "jjSampleLoad" => {
                let path = self.level.sound.script_file(&string(a.get(1)));
                let ok = path.is_some();
                if let Some(p) = path {
                    self.s.samples.insert(int(a.first()), p);
                }
                Value::Bool(ok)
            }
            "jjSample" => {
                let (volume, rate) = (a.get(3).map_or(63, Value::as_i64), a.get(4).map_or(0, Value::as_i64));
                self.play_sample(int(a.get(2)), Some((flt(a.first()), flt(a.get(1)))), volume, rate);
                Value::Void
            }
            "jjSampleLooped" => {
                let channel = int(a.get(3));
                let (volume, rate) = (a.get(4).map_or(63, Value::as_i64), a.get(5).map_or(0, Value::as_i64));
                let id = self.play_sample(int(a.get(2)), Some((flt(a.first()), flt(a.get(1)))), volume, rate);
                if let (Some(id), true) = (id, channel >= 0) {
                    self.level.sound.send(|id| SoundCmd::Looping(id, true), Some(id));
                    let before = self.s.looped.insert(channel, id);
                    self.level.sound.send(SoundCmd::Stop, before);
                }
                Value::Int(channel)
            }
            "jjSamplePriority" => {
                self.play_sample(int(a.first()), None, 63, 0);
                Value::Void
            }
            "get_jjUseLayer8Speeds" => Value::Bool(self.level.layer8_speeds),
            "set_jjUseLayer8Speeds" => {
                self.level.layer8_speeds = boolean(a.first());
                Value::Bool(self.level.layer8_speeds)
            }
            "jjSampleIsLoaded" => Value::Bool(self.sample(int(a.first())).is_some()),
            // drawing only
            "jjConsole" => Value::Void,
            "jjAddParticlePixelExplosion" => {
                let num = |i: usize| int(a.get(i)) as i32;
                let (at, frame, direction, mode) = ((flt(a.first()), flt(a.get(1))), num(2) as u32, num(3), num(4));
                self.pixel_explosion(at, frame, direction, mode);
                Value::Void
            }
            "jjAddParticleTileExplosion" => {
                let num = |i: usize| int(a.get(i)) as u16;
                self.s.particles.tile_explosion(num(0), num(1), num(2), boolean(a.get(3)));
                Value::Void
            }
            _ if name.starts_with("jjDraw") => {
                self.paint(&name[2..], a, false);
                Value::Void
            }
            // the C++ logs them (LOGW / LOGD)
            "jjPrint" | "jjDebug" => {
                if log_enabled() {
                    eprintln!("{name}: {}", unicode(&string(a.first())));
                }
                Value::Void
            }
            _ => return self.missing(name),
        })
    }
}

impl Ctx<'_> {
    fn dispatch(&mut self, func: usize, this: Option<&Value>, args: &mut [Value]) -> Result<Value, Exception> {
        if let Some(Some(r)) = self.s.stubs.get(func) {
            return Ok(self.stub_value(func, r));
        }
        let key = self.s.func_keys.get(func).cloned().unwrap_or_else(|| Rc::from(""));
        let t = self.s.t;
        let (ty, name) = match key.split_once("::") {
            Some((ty, name)) if TYPES.iter().any(|(n, _)| *n == ty) => (ty, name),
            _ => return self.global_call(func, &key, args),
        };
        let id = handle_id(this);
        match ty {
            // a slot without a player (JJ2+ has 32): zeros, its number and weapon 1, and it changes nothing
            "jjPLAYER" if id.unwrap_or(0) as usize >= self.level.players.len() => Ok(self.absent_player(func, name, id.unwrap_or(0))),
            "jjPLAYER" => self.player_call(name, id.unwrap_or(0), args),
            "jjPLAYERDRAW" => {
                let id = id.unwrap_or(0);
                let bit = 1u32.checked_shl(int(args.first()) as u32).unwrap_or(0);
                Ok(match name {
                    "get_player" => Value::Native(Some((t.player, id))),
                    "get_shield" => Value::Bool(self.s.pdraw.get(&id).is_some_and(|d| d.1 & bit != 0)),
                    _ => {
                        let on = boolean(args.get(1));
                        if let Some(d) = self.s.pdraw.get_mut(&id) {
                            d.1 = if on { d.1 | bit } else { d.1 & !bit };
                        }
                        Value::Bool(on)
                    }
                })
            }
            "jjOBJ" => self.obj_call(name, id.unwrap_or(0), args),
            "jjPALCOLOR" => self.color_call(name, this, args),
            "jjPAL" => self.pal_call(func, name, this, args),
            "jjSTREAM" => self.stream_call(func, name, this, args),
            "dictionary" => self.dict_call(name, this, args),
            "jjRNG" => self.rng_call(name, this, args),
            // help pages (the Esc menu's "Help", filled in by onHelp): little more than constructors
            // (a paragraph keeps its text 0, image 1, position 2, size 3 and alignment 4 for the menu)
            "jjHELPPARAGRAPH" => {
                let v = super::hostobj::HostObj::new(type_index(ty), super::hostobj::HostData::Plain);
                super::hostobj::with(Some(&v), |o| {
                    for (k, a) in args.iter().enumerate().take(5) {
                        o.fields.insert(k, a.clone());
                    }
                });
                Ok(v)
            }
            "jjHELPPAGE" => match name {
                "f" => {
                    let v = super::hostobj::HostObj::new(type_index(ty), super::hostobj::HostData::Plain);
                    super::hostobj::with(Some(&v), |o| {
                        o.fields.insert(0, args.get(1).cloned().unwrap_or(Value::Str("".into())));
                        o.fields.insert(1, args.get(2).cloned().unwrap_or(Value::Str("".into())));
                        // (the paragraphs, a copy of the array as it was passed)
                        let paragraphs = match args.first() {
                            Some(Value::Ref(Some(a))) => match &*a.borrow() {
                                super::types::Object::Array { elem, items } => {
                                    new_obj(super::types::Object::Array { elem: elem.clone(), items: items.clone() })
                                }
                                _ => Value::Ref(None),
                            },
                            _ => Value::Ref(None),
                        };
                        o.fields.insert(2, paragraphs);
                    });
                    Ok(v)
                }
                "get_tags" => Ok(super::hostobj::with(this, |o| o.fields.get(&0).cloned()).flatten().unwrap_or(Value::Str("".into()))),
                _ => self.missing(&key),
            },
            "jjLAYER" => self.layer_call(name, this, args),
            // (the members of a particle: pixel, string and tile have functions)
            "jjPARTICLEPIXEL" | "jjPARTICLESTRING" | "jjPARTICLETILE" => {
                let Some(p) = self.s.particles.get(id.unwrap_or(-1)) else { return Ok(Value::Void) };
                Ok(match name {
                    "get_color" | "set_color" => {
                        let Some(c) = usize::try_from(int(args.first())).ok().and_then(|i| p.d[1..].get_mut(i)) else { return Ok(Value::Int(0)) };
                        if name == "set_color" {
                            *c = int(args.get(1)) as u8;
                        }
                        Value::Int(*c as i64)
                    }
                    "get_text" => {
                        let end = p.d.iter().position(|&c| c == 0).unwrap_or(8).min(8);
                        Value::Str(Rc::from(super::types::text(&p.d[..end])))
                    }
                    "set_text" => {
                        let text = raw(&string(args.first())).into_owned();
                        p.d = [0; 9];
                        p.d.iter_mut().take(8).zip(text.iter()).for_each(|(d, &c)| *d = c);
                        Value::Void
                    }
                    "get_tileID" => Value::Int(u16::from_le_bytes([p.d[1], p.d[2]]) as i64),
                    "set_tileID" => {
                        p.d[1..3].copy_from_slice(&(int(args.first()) as u16).to_le_bytes());
                        Value::Int(int(args.first()) as u16 as i64)
                    }
                    _ => return self.missing(&key),
                })
            }
            // a texture setting's color: its last three fields
            "jjLAYERWARPHORIZON" | "jjLAYERTUNNEL" | "jjLAYERCYLINDER" => {
                let Some(Value::Ref(Some(o))) = this else { return self.missing(&key) };
                let Object::NativeValue { fields, .. } = &mut *o.borrow_mut() else { return self.missing(&key) };
                // (the shared texture settings block: the color is slots 2 to 4)
                let at = 2;
                match name {
                    "getFadeColor" => {
                        let ty = type_index("jjPALCOLOR");
                        let fields = fields[at..at + 3].to_vec();
                        Ok(super::vm::new_obj(Object::NativeValue { ty, fields }))
                    }
                    "setFadeColor" => {
                        let c = super::hostobj::color_of(args.first());
                        fields[at..at + 3].iter_mut().zip(c).for_each(|(f, c)| *f = Value::Int(c as i64));
                        Ok(Value::Void)
                    }
                    _ => self.missing(&key),
                }
            }
            "jjTEXTAPPEARANCE" => {
                let of = args.first().map_or(Appearance::default(), |m| Appearance::of(int(Some(m)) as i32));
                let fields = text_fields(&of);
                Ok(match this {
                    Some(t) => {
                        if let Value::Ref(Some(o)) = t {
                            if let Object::NativeValue { fields: f, .. } = &mut *o.borrow_mut() {
                                *f = fields;
                            }
                        }
                        t.clone()
                    }
                    None => new_obj(Object::NativeValue { ty: type_index(ty), fields }),
                })
            }
            // a behavior value is kept as what it holds: a number, a function or an object
            "jjBEHAVIOR" => {
                let held = this.map(|t| self.behavior_of(t));
                Ok(match name {
                    "f" => args.first().cloned().unwrap_or(Value::Int(0)),
                    "opEquals" => {
                        let other = self.behavior_of(args.first().unwrap_or(&Value::Void));
                        Value::Bool(held == Some(other))
                    }
                    "opConv" => Value::Int(if let Some(Value::Int(b)) = this { *b } else { 0 }),
                    "opCast" => {
                        let func = FUNCS[func].3.starts_with("jjVOIDFUNCOBJ");
                        match this {
                            Some(v @ Value::Func(_)) if func => v.clone(),
                            Some(v @ Value::Ref(_)) if !func => v.clone(),
                            _ if func => Value::Func(None),
                            _ => Value::Ref(None),
                        }
                    }
                    _ => args.first().cloned().unwrap_or_default(),
                })
            }
            "jjCANVAS" => {
                self.paint(name, args, true);
                Ok(Value::Void)
            }
            "jjPIXELMAP" => self.pixel_call(func, name, this, args),
            "jjMASKMAP" => self.mask_call(func, name, this, args),
            "jjTILE" => match self.tile_call(name, id.unwrap_or(0) as u16, args) {
                Some(v) => Ok(v),
                None => self.missing(&key),
            },
            "jjANIMSET" => match name {
                "load" => {
                    let (set, table) = (id.unwrap_or(0) as u32, self.table());
                    let num = |i: usize| int(args.get(i)) as i32;
                    if super::api::first_param(func) == "jjPIXELMAP" {
                        let sheet = super::hostobj::with(args.first(), |o| match &o.data {
                            super::hostobj::HostData::Pixels(w, h, px) => Some((*w as i32, *h as i32, px.clone())),
                            _ => None,
                        });
                        if let Some(Some((w, h, px))) = sheet {
                            table.borrow_mut().load_sheet(set, (w, h, &px), (num(1), num(2)), (num(3), num(4)), (num(5), num(6)), &numbers(args.get(7)), num(8), num(9));
                        }
                    } else {
                        table.borrow_mut().load(set, num(0) as u32, &string(args.get(1)), num(2), num(3), &|n| self.library(n));
                    }
                    Ok(this.cloned().unwrap_or_default())
                }
                "opImplConv" | "get_firstAnim" => Ok(Value::Int(self.first_anim(id.unwrap_or(0) as u32) as i64)),
                "set_firstAnim" => {
                    self.table().borrow_mut().set_first_anim(id.unwrap_or(0) as u32, int(args.first()) as u32);
                    Ok(args.first().cloned().unwrap_or_default())
                }
                "allocate" => {
                    let counts: Vec<u32> = numbers(args.first()).into_iter().map(|n| n as u32).collect();
                    self.table().borrow_mut().allocate(id.unwrap_or(0) as u32, &counts);
                    Ok(this.cloned().unwrap_or_default())
                }
                _ => self.missing(&key),
            },
            "jjANIMATION" => {
                let (i, table) = (id.unwrap_or(0) as u32, self.table());
                let mut t = table.borrow_mut();
                match name {
                    "opAssign" => {
                        let from = t.anim(native_id(args.first()));
                        if let Some(a) = t.anims.get_mut(i as usize) {
                            *a = from;
                        }
                        Ok(this.cloned().unwrap_or_default())
                    }
                    "get_firstFrame" | "opImplConv" => Ok(Value::Int(t.anim(i).first_frame as i64)),
                    // the frames side by side by their hot spots, as JJ2+ (a GIF; Extended: any IMAGE::Format)
                    "save" => {
                        let Some((w, h, frames, fps)) = t.frames_for_save(i) else { return Ok(Value::Bool(false)) };
                        drop(t);
                        let format = FUNCS[func].3.contains("IMAGE::Format").then(|| int(args.get(1)) as i32);
                        let pal = self.palette_arg(args.get(if format.is_some() { 2 } else { 1 }));
                        let f = crate::script::images::Frames { w, h, frames: &frames, palette: &pal, fps: fps as i32 };
                        Ok(Value::Bool(self.save_picture(&string(args.first()), Some(format.unwrap_or(0)), &f)))
                    }
                    // JJ2+: a GIF's frames (Extended: any picture file's; colours to the nearest of the palette)
                    "load" => {
                        drop(t);
                        let Some(an) = self.picture_file(&string(args.first())) else { return Ok(Value::Bool(false)) };
                        let pal = self.palette_arg(None);
                        let frames: Vec<(u32, u32, Vec<u8>)> = an
                            .frames
                            .iter()
                            .map(|f| (f.w, f.h, crate::script::images::to_indices(f, 1, &mut |r, g, b| super::api::nearest(&pal, r, g, b))))
                            .collect();
                        let n = |k: usize, d: i64| args.get(k).map_or(d, |v| int(Some(v)));
                        let ok = table.borrow_mut().load_frames(i, &frames, (n(1, 0) as i32, n(2, 0) as i32), n(3, 0) as i32, n(4, -1) as i32, an.fps());
                        Ok(Value::Bool(ok))
                    }
                    "set_firstFrame" => {
                        if let Some(a) = t.anims.get_mut(i as usize) {
                            a.first_frame = int(args.first()) as u32;
                        }
                        Ok(args.first().cloned().unwrap_or_default())
                    }
                    _ => self.missing(&key),
                }
            }
            "jjANIMFRAME" => {
                let (i, table) = (id.unwrap_or(0) as u32, self.table());
                let mut t = table.borrow_mut();
                match name {
                    "opAssign" => {
                        t.copy_frame(i, native_id(args.first()));
                        Ok(this.cloned().unwrap_or_default())
                    }
                    "get_transparent" => Ok(Value::Bool(t.frames.get(i as usize).is_some_and(|f| f.transparent))),
                    "set_transparent" => {
                        if let Some(f) = t.frames.get_mut(i as usize) {
                            f.transparent = boolean(args.first());
                        }
                        Ok(args.first().cloned().unwrap_or_default())
                    }
                    "doesCollide" => {
                        let num = |i: usize| int(args.get(i)) as i32;
                        let other = args.get(3).filter(|v| !v.is_null()).map(|v| native_id(Some(v)));
                        Ok(Value::Bool(other.is_some_and(|o| t.collide((i, num(0), num(1), num(2)), (o, num(4), num(5), num(6)), boolean(args.get(7))))))
                    }
                    _ => self.missing(&key),
                }
            }
            _ => {
                let _ = t;
                self.missing(&key)
            }
        }
    }
}

/// Script code a call wants run right after it (JJ2 runs it inside the call; nothing the call does comes after)
pub(super) enum Pending {
    /// The behavior of an object just added: function, its object, the object's number
    Behave(usize, Option<Value>, i64),
    /// `onObjectHit` for object `obj`: the method of its behavior class, then the global hook
    Hit { obj: i64, args: Vec<Value> },
    /// The behavior of an object just added that is an object of a class: its `onBehave()`
    BehaveObject(Value, i64),
}

impl Host for Ctx<'_> {
    fn pending(&mut self, module: &Module) -> Vec<(usize, Option<Value>, Vec<Value>, bool)> {
        let class_method = |v: &Value, name: &str| -> Option<usize> {
            let Value::Ref(Some(o)) = v else { return None };
            let class = match &*o.borrow() {
                Object::Script { class, .. } => *class,
                _ => return None,
            };
            module.classes[class].vtable.values().copied().find(|&f| module.funcs[f].name.rsplit("::").next() == Some(name))
        };
        let ty = type_index("jjOBJ");
        let mut calls = Vec::new();
        for p in std::mem::take(&mut self.s.pending) {
            match p {
                Pending::Behave(f, this, id) => {
                    // (the one of the JJ1 conversions doesn't know the object yet)
                    if module.funcs[f].name != "jj1Behavior" {
                        calls.push((f, this, vec![self.native(ty, id)], false));
                    }
                }
                Pending::BehaveObject(v, id) => {
                    if let Some(f) = class_method(&v, "onBehave") {
                        calls.push((f, Some(v), vec![self.native(ty, id)], false));
                    }
                }
                Pending::Hit { obj, args } => {
                    // The method of the object's behavior class, then the global hook unless the method said true
                    let mut method = false;
                    if let Some(Behavior::Script(i)) = self.obj(obj).map(|o| o.behavior) {
                        if let Some(v) = self.s.behaviors.get(i as usize).cloned() {
                            if let Some(f) = class_method(&v, "onObjectHit") {
                                calls.push((f, Some(v), args.clone(), false));
                                method = true;
                            }
                        }
                    }
                    if let Some(f) = module.funcs.iter().position(|f| f.name == "onObjectHit") {
                        calls.push((f, None, args, method));
                    }
                }
            }
        }
        calls
    }

    fn note(&mut self, e: Exception) {
        self.s.missing.push(format!("behavior: {}", e.0));
    }

    fn call(&mut self, func: usize, this: Option<&Value>, args: &mut [Value]) -> Result<Value, Exception> {
        self.unported = false;
        let r = self.dispatch(func, this, args);
        // what is not ported (drawing, mostly) does nothing: the rest of the script still runs, as with the
        // C++'s own stubs
        if self.unported && r.is_err() {
            return Ok(self.nothing(func));
        }
        r
    }

    fn get(&mut self, prop: usize, this: Option<&Value>) -> Result<Value, Exception> {
        let key = self.s.prop_keys.get(prop).cloned().unwrap_or_else(|| Rc::from(""));
        if let Some(t @ Value::Ref(Some(_))) = this {
            return Ok(self.field(prop, t));
        }
        if let Some((ty, name)) = key.split_once('.') {
            let id = handle_id(this).unwrap_or(0);
            return match ty {
                "jjOBJ" => self.obj_get(name, id),
                p if p.starts_with("jjPARTICLE") => Ok(self.particle_get(p, name, id)),
                "jjPLAYER" if id as usize >= self.level.players.len() => Ok(match name {
                    "charOrig" => Value::Int(if id == 1 { 89 } else { 0 }),
                    _ => match player_field(name) {
                        Some((field, kind)) => field_view(self.s.pwrap.get(&(id, field)).cloned().unwrap_or(Value::Int(0)), kind),
                        None => super::api::zero_of(prop),
                    },
                }),
                "jjPLAYER" => match name {
                    "boss" => Ok(Value::Int(self.s.boss as i64)),
                    // the character the player started as, until a script sets it (the C++ wrapper's field)
                    "charOrig" if !self.s.pwrap.contains_key(&(id, "charOrig")) => {
                        let level = &mut *self.level;
                        Ok(Value::Int(player(level, id).map_or(0, |p| char_of(p.player_type_original))))
                    }
                    _ => match player_field(name) {
                        Some((field, kind)) => Ok(field_view(self.s.pwrap.get(&(id, field)).cloned().unwrap_or_else(|| player_field_default(field)), kind)),
                        None => self.missing(&key),
                    },
                },
                "jjPLAYERDRAW" => {
                    let zero = super::api::zero_of(prop);
                    Ok(self.s.pdraw.get(&id).and_then(|d| d.0.get(name)).map_or(zero.clone(), |v| draw_view(&zero, v)))
                }
                "jjTILE" => match name {
                    "tileID" => Ok(Value::Int(id as u16 as i64)),
                    _ => self.missing(&key),
                },
                "jjANIMATION" => match name {
                    "fps" => Ok(Value::Int(self.table().borrow().anim(id as u32).fps as i64)),
                    "frameCount" => Ok(Value::Int(self.table().borrow().anim(id as u32).frame_count as i64)),
                    _ => self.missing(&key),
                },
                "jjANIMFRAME" => {
                    let f = self.table().borrow().frames.get(id as u32 as usize).map(|f| f.m).unwrap_or_default();
                    match name {
                        "width" => Ok(Value::Int(f.width as u16 as i64)),
                        "height" => Ok(Value::Int(f.height as u16 as i64)),
                        "hotSpotX" => Ok(Value::Int(f.hotspot.0 as i64)),
                        "hotSpotY" => Ok(Value::Int(f.hotspot.1 as i64)),
                        "coldSpotX" => Ok(Value::Int(f.coldspot.0 as i64)),
                        "coldSpotY" => Ok(Value::Int(f.coldspot.1 as i64)),
                        "gunSpotX" => Ok(Value::Int(f.gunspot.0 as i64)),
                        "gunSpotY" => Ok(Value::Int(f.gunspot.1 as i64)),
                        _ => self.missing(&key),
                    }
                }
                _ => self.missing(&key),
            };
        }
        Ok(match &*key {
            "jjGameTicks" => Value::Int(self.ticks as i64),
            "jjTileCount" => Value::Int(self.level.tile_map.tile_sets.first().map_or(0, |p| p.count as i64) + self.s.added_tiles as i64),
            "jjObjectCount" => Value::Int(self.level.objects.count as i64),
            "jjObjectMax" => Value::Int(OBJECT_MAX as i64),
            "jjSubscreenWidth" => Value::Int(self.level.view_size.0 as i64),
            "jjSubscreenHeight" => Value::Int(self.level.view_size.1 as i64),
            "jjResolutionWidth" => Value::Int(self.level.view_size.0 as i64),
            "jjResolutionHeight" => Value::Int(self.level.view_size.1 as i64),
            "jjPalette" => self.s.palette.clone(),
            "jjBackupPalette" | "MLLE::Palette" => self.s.backup.clone(),
            "jjStrongPowerups" => Value::Bool(true),
            "jjAutoWeaponChange" | "jjSoundEnabled" | "jjSoundFXActive" | "jjMusicActive" => Value::Bool(true),
            "jjDifficultyOrig" => Value::Int(self.s.difficulty_orig.unwrap_or(self.level.difficulty as i64)),
            "jjColorDepth" => Value::Int(16),
            "jjActiveGameTicks" => Value::Int(self.ticks.max(0) as i64),
            "jjRenderFrame" => Value::Int(self.ticks.max(0) as i64),
            "jjResolutionMaxWidth" => Value::Int(self.level.view_size.0 as i64),
            "jjResolutionMaxHeight" => Value::Int(self.level.view_size.1 as i64),
            "jjIsTSF" => Value::Bool(true),
            "jjIsServer" => Value::Bool(false),
            "jjGameMode" => Value::Int(0),
            "jjGameCustom" => Value::Int(0),
            "jjGameConnection" => Value::Int(0),
            // a plain variable of the game's: what the script wrote, or its zero
            _ => self.s.globals.get(&prop).cloned().unwrap_or_else(|| match &*key {
                "jjPlayersStickToSlopes" | "jjSugarRushAllowed" | "jjSugarRushesAllowed" | "jjWarpsTransmuteCoins" => Value::Bool(true),
                _ => super::api::zero_of(prop),
            }),
        })
    }

    fn set_index(&mut self, _func: usize, this: &Value, index: &[Value], v: Value) -> Result<(), Exception> {
        super::hostobj::with(Some(this), |o| {
            if let super::hostobj::HostData::Dict(d) = &mut o.data {
                d.insert(string(index.first()), v);
                return;
            }
            if let super::hostobj::HostData::Pixels(w, h, px) = &mut o.data {
                let (x, y) = (int(index.first()) as u32, int(index.get(1)) as u32);
                if x < *w && y < *h {
                    px[y as usize * *w as usize + x as usize] = match v {
                        Value::Bool(b) => b as u8,
                        v => v.as_i64() as u8,
                    };
                }
            }
        });
        Ok(())
    }

    fn set(&mut self, prop: usize, this: Option<&Value>, v: Value) -> Result<(), Exception> {
        let key = self.s.prop_keys.get(prop).cloned().unwrap_or_else(|| Rc::from(""));
        if let Some(t @ Value::Ref(Some(_))) = this {
            self.set_field(prop, t, v);
            return Ok(());
        }
        // a null handle (`MLLE::GetLayer()` of a missing layer, say): the script engine's own error
        if let Some(Value::Ref(None)) = this {
            return exc("Null pointer access");
        }
        if let Some((ty, name)) = key.split_once('.') {
            let id = handle_id(this).unwrap_or(0);
            return match ty {
                "jjOBJ" => self.obj_set(name, id, v),
                p if p.starts_with("jjPARTICLE") => {
                    self.particle_set(p, name, id, &v);
                    Ok(())
                }
                "jjPLAYER" if name == "boss" => {
                    self.s.boss = v.as_i64() as i32;
                    Ok(())
                }
                "jjPLAYERDRAW" => {
                    let zero = super::api::zero_of(prop);
                    if let Some((d, _)) = self.s.pdraw.get_mut(&id) {
                        if let Some(k) = DRAW_PROPS.iter().find(|k| **k == name) {
                            d.insert(k, draw_view(&zero, &v));
                        }
                    }
                    Ok(())
                }
                "jjPLAYER" if player_field(name).is_some() => {
                    // only the wrapper changes: the C++ never writes these back to the player
                    let (field, _) = player_field(name).expect("field");
                    let v = match v {
                        Value::Bool(b) => Value::Int(b as i64),
                        v => v,
                    };
                    self.s.pwrap.insert((id, field), v);
                    Ok(())
                }
                "jjANIMATION" => {
                    let table = self.table();
                    if let Some(a) = table.borrow_mut().anims.get_mut(id as u32 as usize) {
                        match name {
                            "fps" => a.fps = v.as_i64() as i16,
                            _ => a.frame_count = v.as_i64() as u16,
                        }
                    }
                    Ok(())
                }
                "jjANIMFRAME" => {
                    let table = self.table();
                    if let Some(f) = table.borrow_mut().frames.get_mut(id as u32 as usize) {
                        let n = v.as_i64() as i16;
                        match name {
                            "hotSpotX" => f.m.hotspot.0 = n,
                            "hotSpotY" => f.m.hotspot.1 = n,
                            "coldSpotX" => f.m.coldspot.0 = n,
                            "coldSpotY" => f.m.coldspot.1 = n,
                            "gunSpotX" => f.m.gunspot.0 = n,
                            _ => f.m.gunspot.1 = n,
                        }
                    }
                    Ok(())
                }
                _ => self.missing(&format!("{key} =")).map(|_| ()),
            };
        }
        if &*key == "jjWaterLighting" {
            // (the renderer's: `LevelHandler::GetCombineAmbient()`)
            self.level.water_light_mode = v.as_i64() as i32;
        }
        self.s.globals.insert(prop, v);
        Ok(())
    }
}

/// The number behind a handle to a host object
pub(super) fn native_id(v: Option<&Value>) -> u32 {
    handle_id(v).unwrap_or(0) as u32
}

/// An array argument's numbers
pub(super) fn numbers(v: Option<&Value>) -> Vec<i32> {
    match v {
        Some(Value::Ref(Some(o))) => match &*o.borrow() {
            Object::Array { items, .. } => items.iter().map(|i| i.as_i64() as i32).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The field a plain `jjPLAYER` property reads (properties may share one), and how: 0 int, 1 bool, 2 float
fn player_field(name: &str) -> Option<(&'static str, u8)> {
    Some(match name {
        "frozen" => ("frozen", 0),
        "warpID" => ("warpID", 0),
        "lives" => ("lives", 0),
        "bossActivated" => ("bossActive", 1),
        "direction" => ("direction", 0),
        "flag" => ("flag", 0),
        "clientID" => ("clientID", 0),
        "teamRed" => ("team", 1),
        "team" => ("team", 0),
        "alreadyDoubleJumped" => ("specialJump", 1),
        "doubleJumpCount" => ("specialJump", 0),
        "buttstomp" => ("buttstomp", 0),
        "helicopter" => ("helicopter", 0),
        "helicopterElapsed" => ("helicopterElapsed", 0),
        "specialMove" => ("specialMove", 0),
        "idle" => ("idle", 0),
        "isLocal" => ("isLocal", 1),
        "isActive" => ("isActive", 1),
        "charOrig" => ("charOrig", 0),
        "subscreenX" => ("subscreenX", 0),
        "subscreenY" => ("subscreenY", 0),
        _ => return None,
    })
}

/// The C++ initializers of the `jjPLAYER` fields
fn player_field_default(field: &str) -> Value {
    match field {
        "isLocal" | "isActive" => Value::Int(1),
        _ => Value::Int(0),
    }
}

/// A field read as a property: a bool property reads the field's first byte
fn field_view(v: Value, kind: u8) -> Value {
    match kind {
        1 => Value::Bool(v.as_i64() & 0xFF != 0),
        2 => v,
        _ => v,
    }
}

/// `jjPLAYERDRAW`'s properties
const DRAW_PROPS: [&str; 21] = [
    "name", "sprite", "sugarRush", "gunFlash", "invincibility", "trail", "morphingExplosions", "airboardBouncingMotion",
    "airboardPuff", "spriteMode", "spriteParam", "lightType", "light", "layer", "curFrame", "angle", "xOffset", "yOffset",
    "xScale", "yScale", "flag",
];

/// A value as the property's type (`zero`) holds it
fn draw_view(zero: &Value, v: &Value) -> Value {
    match zero {
        Value::Bool(_) => Value::Bool(v.as_bool()),
        Value::F32(_) => Value::F32(v.as_f64() as f32),
        Value::F64(_) => Value::F64(v.as_f64()),
        Value::Int(_) => Value::Int(v.as_i64()),
        _ => v.clone(),
    }
}

fn sync_player(s: &mut State, p: Option<&mut Player>, id: i64) {
    if let Some(p) = p {
        let lives = p.lives as i64;
        let dir = if p.base.has(state::IS_FACING_LEFT) { -1 } else { 1 };
        s.pwrap.insert((id, "lives"), Value::Int(lives));
        s.pwrap.insert((id, "direction"), Value::Int(dir));
    }
}

/// A level's script, compiled
pub struct AngelLevelScript {
    module: Rc<Module>,
    globals: Vec<Value>,
    pub state: State,
    on_level_load: Option<usize>,
    on_player: Option<usize>,
    on_main: Option<usize>,
    on_player_input: Option<usize>,
    on_player_draw: Option<usize>,
    initialized: bool,
    /// a global could not be initialized: JJ2+ takes that as a script that does not compile
    rejected: bool,
    /// the exceptions that ended calls (the first few of each kind, as the C++ logs them)
    pub errors: Vec<String>,
}

pub(super) fn log_enabled() -> bool {
    std::env::var("JAZZ2_ANGEL_LOG").is_ok_and(|v| v == "1")
}

fn note(errors: &mut Vec<String>, e: String) {
    if errors.len() < 64 && !errors.contains(&e) {
        if log_enabled() {
            eprintln!("level script: {e}");
        }
        errors.push(e);
    }
}

impl AngelLevelScript {
    /// Compiles `source` (includes resolved); `files` are the files it requires, by lowercase name
    pub fn compile(source: &str, files: HashMap<String, Vec<u8>>) -> Result<Self, String> {
        let reg = super::jj2plus::registry();
        let decls = super::parser::parse(source).map_err(|e| e.to_string())?;
        let module = Compiler::new(&reg).compile(&decls).map_err(|e| e.to_string())?;
        let find = |name: &str, params: usize| module.funcs.iter().position(|f| f.name == name && f.class.is_none() && f.params.len() == params);
        let t = Types {
            obj: type_index("jjOBJ"),
            player: type_index("jjPLAYER"),
            palcolor: type_index("jjPALCOLOR"),
            pal: type_index("jjPAL"),
            animset: type_index("jjANIMSET"),
            animation: type_index("jjANIMATION"),
            animframe: type_index("jjANIMFRAME"),
        };
        let state = State {
            t,
            func_keys: FUNCS.iter().map(|(_, ns, ty, d)| Rc::from(func_key(ty, ns, d))).collect(),
            prop_keys: PROPS.iter().map(|(ns, ty, d)| Rc::from(prop_key(ty, ns, d))).collect(),
            presets: vec![None; 256],
            fresh: JjObj::default(),
            difficulty_orig: None,
            behaviors: Vec::new(),
            anims: None,
            libraries: Default::default(),
            files,
            samples: HashMap::new(),
            stock: Vec::new(),
            looped: HashMap::new(),
            canvas: Vec::new(),
            palette: Value::Ref(None),
            backup: Value::Ref(None),
            persistent: HashMap::new(),
            layers: HashMap::new(),
            script_layers: Vec::new(),
            timers: HashMap::new(),
            fur: HashMap::new(),
            natives: HashMap::new(),
            disabled: Default::default(),
            globals: HashMap::new(),
            named: module.funcs.iter().enumerate().filter(|(_, f)| f.class.is_none()).map(|(i, f)| (f.name.clone(), i)).collect(),
            boss: 0,
            particles: Default::default(),
            added_tile_sets: 0,
            added_tiles: 0,
            pending: std::collections::VecDeque::new(),
            names: HashMap::new(),
            missing: Vec::new(),
            pwrap: HashMap::new(),
            pdraw: HashMap::new(),
            trail_left: HashMap::new(),
            music_name: None,
            vertical_split: false,
            sprite_maps: Default::default(),
            textured_bg: None,
            granted: [0; 4],
            stubs: {
                let mut v = vec![None; FUNCS.len()];
                for &(i, r) in STUBS {
                    // (what is drawn is ours: it changes nothing the C++ knows of)
                    let f = FUNCS[i as usize].3;
                    if f.contains("PixelExplosion(") || f.starts_with("void draw") || f.starts_with("void jjDraw") {
                        continue;
                    }
                    v[i as usize] = Some(r);
                }
                v
            },
        };
        Ok(AngelLevelScript {
            on_level_load: find("onLevelLoad", 0),
            on_player: find("onPlayer", 1),
            on_main: find("onMain", 0),
            on_player_input: find("onPlayerInput", 1),
            on_player_draw: find("onPlayerDraw", 1),
            errors: Vec::new(),
            globals: module.globals.iter().map(|(_, dt)| Value::default_for(dt)).collect(),
            module: Rc::new(module),
            state,
            initialized: false,
            rejected: false,
        })
    }

    /// Runs `f` with the arguments; an exception ends the call (as `asEXECUTION_EXCEPTION` does)
    fn run(&mut self, level: &mut Level, f: Option<usize>, this: Option<Value>, args: Vec<Value>, mut call: Call) -> Value {
        let module = self.module.clone();
        super::api::pull_natives(&mut self.state.natives, level);
        self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
        let mut ctx = Ctx { s: &mut self.state, level, cur: call.cur, ticks: call.ticks, boss: call.boss, me: call.me.as_deref_mut(), unported: false };
        if matches!(ctx.s.palette, Value::Ref(None)) {
            ctx.capture_palette();
        }
        let mut vm = Vm::new(&module, &mut self.globals, &mut ctx);
        if !self.initialized {
            self.initialized = true;
            if let Some(init) = module.init {
                // the globals' initializers (vm.default_value() makes the objects held by value)
                for (i, (_, dt)) in module.globals.iter().enumerate() {
                    if let Ok(v) = vm.default_value(dt) {
                        vm.globals[i] = v;
                    }
                }
                if let Err(e) = vm.call(init, None, Vec::new()) {
                    note(&mut self.errors, format!("global initialization: {}", e.0));
                    self.rejected = true;
                }
            }
        }
        let f = f.filter(|_| !self.rejected);
        let r = f.map(|f| (f, vm.call(f, this, args)));
        drop(vm);
        let result = match r {
            Some((_, Ok(v))) => v,
            Some((f, Err(e))) => {
                note(&mut self.errors, format!("{}: {}", module.funcs[f].name, e.0));
                Value::Void
            }
            None => Value::Void,
        };
        ctx.hand_over();
        super::api::push_natives(&mut self.state.natives, level);
        // OnAfterScriptCall(): every wrapper made so far gets `lives` back from its player
        let made: Vec<i64> = self.state.pwrap.keys().filter(|k| k.1 == "lives").map(|k| k.0).collect();
        for id in made {
            if let Some(p) = player_in(&mut call.me, level, id) {
                let lives = p.lives as i64;
                self.state.pwrap.insert((id, "lives"), Value::Int(lives));
            }
        }
        result
    }

    /// Runs a hook that gets the player (when it asks for one) and a byte (when it asks for that)
    fn run_for_player(&mut self, level: &mut Level, f: usize, index: Option<usize>, byte: u8, mut call: Call) -> Value {
        let mut args = Vec::new();
        let params: Vec<DT> = self.module.funcs[f].params.iter().map(|p| p.0.clone()).collect();
        for dt in &params {
            args.push(match &dt.ty {
                Ty::Native(t) if *t == self.state.t.player => {
                    // a player is required but none did it
                    let Some(i) = index else { return Value::Void };
                    sync_player(&mut self.state, player_in(&mut call.me, level, i as i64), i as i64);
                    Value::Native(Some((*t, i as i64)))
                }
                Ty::Native(t) if TYPES[*t].0 == "jjCANVAS" => Value::Native(Some((*t, 0))),
                Ty::Native(t) if TYPES[*t].0 == "jjPLAYERDRAW" => match index {
                    Some(i) => Value::Native(Some((*t, i as i64))),
                    None => return Value::Void,
                },
                Ty::Bool => Value::Bool(byte != 0),
                Ty::Int(t) => Value::Int(t.wrap(byte as i64)),
                _ => Value::default_for(dt),
            });
        }
        self.run(level, Some(f), None, args, call)
    }

    /// `TouchScriptObjects()`: every tick, in object order, each player touching a SPECIAL or PICKUP script object
    /// hits it (`ObjectHitByPlayer()`)
    fn touch_objects(&mut self, level: &mut Level, ticks: i32) {
        const PICKUP: u32 = 5;
        const SPECIAL: u32 = 8;
        let ids: Vec<(i64, crate::level::ActorId)> = (0..level.objects.count)
            .filter_map(|id| level.script_object(id).map(|a| (id as i64, a)))
            .collect();
        if ids.is_empty() {
            return;
        }
        let module = self.module.clone();
        super::api::pull_natives(&mut self.state.natives, level);
        for (id, a) in ids {
            // (one the script made this tick has no hitbox before its first update yet; JJ2 touches it at once)
            level.update_script_aabb(id as i32);
            for i in 0..level.players.len() {
                // (a hook may change the handling, or a pickup be collected, while it is touched)
                let Some(mut o) = level.take_actor(a) else { break };
                let Some(handling) = o.as_any().downcast_mut::<ScriptObject>().map(|o| o.obj.player_handling) else {
                    level.put_actor(a, o);
                    break;
                };
                let pid = level.players[i];
                let touching = level.actor(pid).is_some_and(|p| crate::actors::anim::is_colliding_with(p.base(), o.base()));
                level.put_actor(a, o);
                if (handling != SPECIAL && handling != PICKUP) || !touching {
                    continue;
                }
                sync_player(&mut self.state, player(level, i as i64), i as i64);
                self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
                let mut ctx = Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false };
                let force = ctx.object_hit_force(i as i64, Some(id));
                let scripted = ctx.obj(id).is_some_and(|o| o.scripted_collisions);
                if ctx.object_hit_by_player(id, i as i64, force, handling) && handling == PICKUP && !scripted {
                    // A pickup touched is collected once (jjPLAYER::objectHit() itself leaves the handling as it is)
                    if let Some(o) = ctx.obj(id) {
                        o.player_handling = 4; // HANDLING::EXPLOSION
                    }
                }
                Vm::new(&module, &mut self.globals, &mut ctx).run_pending();
                ctx.hand_over();
            }
        }
        super::api::push_natives(&mut self.state.natives, level);
    }

    fn named(&self, name: &str) -> Option<usize> {
        self.state.named.get(name).copied()
    }

    /// Extended: `onPlayerDraw()` for each player once a tick (after the objects are touched, without a screen
    /// too, so what a script does there is the same everywhere); what it leaves is drawn (`Player::script_draw`)
    fn player_draws(&mut self, level: &mut Level, f: usize, ticks: i32) {
        for i in 0..level.players.len() {
            let (draw, defaults) = {
                self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
                let mut ctx = Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false };
                ctx.player_draw_defaults(i as i64)
            };
            self.state.pdraw.insert(i as i64, draw);
            self.run_for_player(level, f, Some(i), 0, Call { ticks, ..Call::default() });
            let Some((d, shields)) = self.state.pdraw.get(&(i as i64)) else { continue };
            let g = |k: &str| d.get(k).cloned().unwrap_or(Value::Int(0));
            let sd = crate::actors::player::ScriptDraw {
                sprite: g("sprite").as_bool(),
                gun_flash: g("gunFlash").as_bool(),
                trail: g("trail").as_bool(),
                shields: *shields,
                light_type: g("lightType").as_i64() as u8,
                light: g("light").as_i64() as i8,
                offset: (g("xOffset").as_f64() as f32, g("yOffset").as_f64() as f32),
                sprite_mode: g("spriteMode").as_i64() as u32,
                sprite_param: g("spriteParam").as_i64() as u8,
                cur_frame: g("curFrame").as_i64() as u32,
                angle: g("angle").as_i64() as i32,
                scale: (g("xScale").as_f64() as f32, g("yScale").as_f64() as f32),
                custom: None,
            };
            let custom = ["spriteMode", "spriteParam", "curFrame", "angle", "xScale", "yScale"].iter().any(|k| g(k).as_f64() != defaults[*k].as_f64())
                || sd.offset != (0.0, 0.0);
            let mut sd = sd;
            if custom && sd.sprite && level.script_drawing {
                // as jjDrawRotatedSpriteFromCurFrame() at the player, on layer 4
                self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
                let mut ctx = Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false };
                let table = ctx.table();
                let pic = table.borrow_mut().picture(sd.cur_frame).filter(|_| sd.cur_frame != 0);
                let (mode, param) = (sd.sprite_mode as u8, sd.sprite_param);
                let map = ctx.mapping(mode, param);
                sd.custom = pic.map(|pic| crate::script::draw::Draw {
                    x: sd.offset.0,
                    y: sd.offset.1,
                    shape: crate::script::draw::Shape::Sprite { pic, scale: sd.scale, angle: sd.angle & 1023 },
                    mode,
                    param,
                    layer: 4,
                    layer_xy: 4,
                    map,
                });
            }
            if let Some(p) = player(level, i as i64) {
                p.script_draw = Some(sd);
            }
        }
    }
}

impl AngelLevelScript {
    /// A help page's paragraphs and title as the menu shows them (`LevelScriptLoader::GetHelpPages()`)
    fn help_page(&self, page: &Value) -> Option<crate::script::HelpPage> {
        use crate::content::import::recode_string_ex;
        let s = |v: Option<&Value>| match v {
            Some(Value::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let n = |v: Option<&Value>, d: i64| match v {
            Some(Value::Int(i)) => *i,
            _ => d,
        };
        let (title, paragraphs) = super::hostobj::with(Some(page), |o| (s(o.fields.get(&1)), o.fields.get(&2).cloned()))?;
        let items = match &paragraphs {
            Some(Value::Ref(Some(a))) => match &*a.borrow() {
                Object::Array { items, .. } => items.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let table = self.state.anims.clone();
        let mut out = crate::script::HelpPage::default();
        let mut first_text = None;
        for item in &items {
            let Some((text, image, position, size, align)) = super::hostobj::with(Some(item), |o| {
                (s(o.fields.get(&0)), o.fields.get(&1).cloned(), n(o.fields.get(&2), 0), n(o.fields.get(&3), 1), n(o.fields.get(&4), 1))
            }) else {
                continue;
            };
            first_text.get_or_insert_with(|| text.clone());
            let mut para = crate::script::HelpParagraph {
                text: recode_string_ex(&raw(&text), false, false, true),
                position: position as u8,
                size: size as u8,
                align: align as u8,
                ..Default::default()
            };
            if let (Some(Value::Native(Some((t, id)))), Some(table)) = (image, &table) {
                let mut table = table.borrow_mut();
                if TYPES[t].0 == "jjANIMFRAME" {
                    para.frames.extend(table.picture(id as u32));
                } else if TYPES[t].0 == "jjANIMATION" {
                    let a = table.anim(id as u32);
                    para.fps = a.fps as f32;
                    let frames: Vec<_> = (0..a.frame_count as u32).filter_map(|k| table.picture(a.first_frame + k)).collect();
                    // (only a whole animation: a frame missing leaves no picture, as the C++ does)
                    if frames.len() == a.frame_count as usize {
                        para.frames = frames;
                    }
                }
            }
            out.paragraphs.push(para);
        }
        // (an empty title stands for the first paragraph's text)
        let title = if title.is_empty() { first_text.unwrap_or_default() } else { title };
        out.title = recode_string_ex(&raw(&title), true, false, true);
        Some(out)
    }
}

impl LevelScript for AngelLevelScript {
    fn help_pages(&mut self, level: &mut Level) -> Vec<crate::script::HelpPage> {
        let (tag, title, text) = crate::script::default_help(0, 0);
        let para_ty = type_index("jjHELPPARAGRAPH");
        let para = |text: &str, size: i64, align: i64| {
            let v = super::hostobj::HostObj::new(para_ty, super::hostobj::HostData::Plain);
            super::hostobj::with(Some(&v), |o| {
                o.fields.insert(0, Value::Str(Rc::from(text)));
                o.fields.insert(2, Value::Int(0));
                o.fields.insert(3, Value::Int(size));
                o.fields.insert(4, Value::Int(align));
            });
            v
        };
        let page_ty = type_index("jjHELPPAGE");
        let page = super::hostobj::HostObj::new(page_ty, super::hostobj::HostData::Plain);
        let paras = vec![para(title, 2, 2), para(text, 1, 1)];
        super::hostobj::with(Some(&page), |o| {
            o.fields.insert(0, Value::Str(Rc::from(format!("gamemode {tag}").as_str())));
            o.fields.insert(1, Value::Str(Rc::from(title)));
            o.fields.insert(2, new_obj(Object::Array { elem: DT { ty: Ty::Native(para_ty), handle: true, cnst: false }, items: paras }));
        });

        let on_help = self.module.funcs.iter().position(|f| f.name == "onHelp" && f.class.is_none() && f.params.len() == 1);
        let elem = on_help
            .and_then(|f| match &self.module.funcs[f].params[0].0.ty {
                Ty::Array(e) => Some((**e).clone()),
                _ => None,
            })
            .unwrap_or(DT { ty: Ty::Native(page_ty), handle: true, cnst: false });
        let list = new_obj(Object::Array { elem, items: vec![page] });
        if on_help.is_some() {
            self.run(level, on_help, None, vec![list.clone()], Call::default());
        }
        let items = match &list {
            Value::Ref(Some(a)) => match &*a.borrow() {
                Object::Array { items, .. } => items.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        items.iter().filter_map(|p| self.help_page(p)).collect()
    }

    fn on_level_load(&mut self, level: &mut Level) {
        let f = self.on_level_load;
        self.run(level, f, None, Vec::new(), Call { ticks: 0, ..Call::default() });
    }

    fn on_player_input(&mut self, level: &mut Level, index: usize, ticks: i32) {
        if let Some(f) = self.on_player_input {
            self.run_for_player(level, f, Some(index), 0, Call { ticks, ..Call::default() });
        }
    }

    fn before_tick(&mut self, level: &mut Level, ticks: i32) {
        if self.state.pwrap.iter().any(|(k, v)| k.1 == "morphLeft" && v.as_i64() > 0) {
            self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
            Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false }.morph_explosions();
        }
        if self.state.particles.all.is_empty() {
            return;
        }
        let v = level.view_size;
        let view = if v.0 > 0 && v.1 > 0 {
            let c = level.cameras.first().copied().unwrap_or_default();
            (c.x - (v.0 / 2) as f32, c.y - (v.1 / 2) as f32, v.0 as f32, v.1 as f32)
        } else {
            // without a screen: JJ2's own, around the player
            let p = player(level, 0).map(|p| p.base.pos).unwrap_or_default();
            ((p.x - 320.0).max(0.0), (p.y - 240.0).max(0.0), 640.0, 480.0)
        };
        let solid = |x: i32, y: i32| super::api::solid(level, x, y, 1, 1);
        self.state.particles.step(&solid, view);
    }

    fn native_direction(&self, id: i32) -> Option<(i8, f32)> {
        self.state.natives.get(&(id as i64)).map(|n| (n.obj.direction, n.obj.x_speed))
    }

    fn after_tick(&mut self, level: &mut Level, ticks: i32) {
        // JJ2 lets the players touch the objects once a tick, after onMain() and onPlayer()
        self.touch_objects(level, ticks);
        if let Some(f) = self.on_player_draw {
            self.player_draws(level, f, ticks);
        }
        if level.script_drawing && !self.state.particles.all.is_empty() {
            self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
            Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false }.paint_particles();
        }
    }

    fn on_main(&mut self, level: &mut Level, ticks: i32) {
        if self.on_main.is_some() {
            self.run(level, self.on_main, None, Vec::new(), Call { ticks, ..Call::default() });
        }
    }

    fn on_player(&mut self, level: &mut Level, index: usize, ticks: i32) {
        if let Some(f) = self.on_player {
            self.run_for_player(level, f, Some(index), 0, Call { ticks, ..Call::default() });
        }
    }

    fn on_frame_end(&mut self, level: &mut Level, ticks: i32, time_mult: f32) {
        for i in 0..level.players.len() {
            let Some(t) = self.state.timers.get_mut(&(i as i64)) else { continue };
            if t.state != 1 {
                continue;
            }
            t.left -= time_mult;
            if t.left > 0.0 {
                continue;
            }
            t.state = 0;
            let f = match &t.callback {
                Some(Value::Func(Some(f))) => Some(f.func),
                _ => self.named("onPlayerTimerEnd"),
            };
            if let Some(f) = f {
                self.run_for_player(level, f, Some(i), 0, Call { ticks, ..Call::default() });
            }
        }
        self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
        let mut ctx = Ctx { s: &mut self.state, level, cur: None, ticks, boss: None, me: None, unported: false };
        ctx.sync_layers();
    }

    fn on_event(&mut self, level: &mut Level, event: &ScriptEvent, ticks: i32, me: Option<&mut Player>) {
        let call = Call { ticks, me, ..Call::default() };
        match *event {
            ScriptEvent::Begin | ScriptEvent::Reload => {
                let f = self.named(if *event == ScriptEvent::Begin { "onLevelBegin" } else { "onLevelReload" });
                if f.is_some() {
                    self.run(level, f, None, Vec::new(), call);
                }
            }
            ScriptEvent::Callback { id, param, vanish, player } => {
                if self.state.disabled.contains(&id) {
                    return;
                }
                if vanish {
                    self.state.disabled.insert(id);
                }
                if let Some(f) = self.named(&format!("onFunction{id}")) {
                    self.run_for_player(level, f, player, param, call);
                }
            }
            ScriptEvent::Died(index) => {
                if let Some(t) = self.state.timers.get_mut(&(index as i64)) {
                    if !t.persists {
                        t.state = 0;
                    }
                }
                // (killed by nobody: `victim is killer`)
                if let Some(f) = self.named("onRoast") {
                    self.run_for_player(level, f, Some(index), 0, call);
                }
            }
        }
    }

    fn shot_hit(&mut self, level: &mut Level, obj: &mut JjObj, shot: &mut crate::actors::DynActor, ticks: i32) -> Option<bool> {
        const SPECIAL: u32 = 8;
        let module = self.module.clone();
        super::api::pull_natives(&mut self.state.natives, level);
        let target = obj.object_id as i64;
        self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
        let mut ctx = Ctx { s: &mut self.state, level, cur: Some(obj), ticks, boss: None, me: None, unported: false };
        let bullet = ctx.native_shot(shot)?;
        ctx.object_hit_by_bullet(bullet, target, SPECIAL);
        Vm::new(&module, &mut self.globals, &mut ctx).run_pending();
        // The hit or the hook leaving the shot exploding ends it (a shot the hook deleted is removed already)
        let ends = ctx.obj(bullet).is_some_and(|b| b.state == crate::script::object::st::EXPLODE);
        // (a delete() reaches the actor through its slot, which the shot is out of: it is marked here)
        if ctx.obj(bullet).is_some_and(|b| b.remove) {
            shot.base_mut().state |= crate::actors::state::IS_DESTROYED;
        }
        ctx.hand_over();
        super::api::push_natives(&mut self.state.natives, level);
        // (the shot is out of its slot: what the script changed goes to it here)
        if let Some(n) = self.state.natives.get_mut(&bullet) {
            n.push_into(shot, level);
            n.pull_from(shot.base());
        }
        Some(ends)
    }

    fn behave(&mut self, level: &mut Level, obj: &mut JjObj, ticks: i32, boss: &mut bool) {
        let Behavior::Script(i) = obj.behavior else { return };
        let handle = Value::Native(Some((self.state.t.obj, obj.object_id as i64)));
        let (f, this) = match self.state.behaviors.get(i as usize) {
            Some(Value::Func(Some(f))) => (f.func, f.this.clone()),
            // an object of a class implementing jjBEHAVIORINTERFACE: its onBehave()
            Some(v @ Value::Ref(Some(o))) => {
                let class = match &*o.borrow() {
                    Object::Script { class, .. } => *class,
                    _ => return,
                };
                let vt = self.module.classes[class].vtable.values();
                let Some(&f) = vt.into_iter().find(|&&f| self.module.funcs[f].name.rsplit("::").next() == Some("onBehave")) else { return };
                (f, Some(v.clone()))
            }
            _ => return,
        };
        self.run(level, Some(f), this, vec![handle], Call { cur: Some(obj), ticks, boss: Some(boss), me: None });
    }

    fn bullet_hits(&mut self, level: &mut Level, obj: &mut JjObj, ticks: i32) -> u8 {
        let module = self.module.clone();
        super::api::pull_natives(&mut self.state.natives, level);
        let id = obj.object_id as i64;
        self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
        let mut ctx = Ctx { s: &mut self.state, level, cur: Some(obj), ticks, boss: None, me: None, unported: false };
        let r = ctx.bullet_hits_objects(id);
        Vm::new(&module, &mut self.globals, &mut ctx).run_pending();
        ctx.hand_over();
        super::api::push_natives(&mut self.state.natives, level);
        r
    }

    fn holds_native(&self, actor: crate::level::ActorId) -> bool {
        self.state.natives.values().any(|n| n.actor == actor)
    }

    fn tnt(&mut self, level: &mut Level, obj: &mut JjObj, ticks: i32, blast: bool) {
        let module = self.module.clone();
        super::api::pull_natives(&mut self.state.natives, level);
        let id = obj.object_id as i64;
        self.state.difficulty_orig.get_or_insert(level.difficulty as i64);
        let mut ctx = Ctx { s: &mut self.state, level, cur: Some(obj), ticks, boss: None, me: None, unported: false };
        ctx.tnt_step(id, blast);
        Vm::new(&module, &mut self.globals, &mut ctx).run_pending();
        ctx.hand_over();
        super::api::push_natives(&mut self.state.natives, level);
    }

    fn step_native(&mut self, level: &mut Level, id: i32, ticks: i32) {
        let table = self.state.anims.clone();
        if let Some(n) = self.state.natives.get_mut(&(id as i64)).filter(|n| level.is_alive(n.actor)) {
            n.step_floating(level, table.as_ref(), ticks);
        }
    }

    fn on_draw(&mut self, level: &mut Level, hook: Hook, ticks: i32) -> Option<(bool, Vec<Draw>)> {
        let f = match hook {
            Hook::Ammo => self.named("onDrawAmmo"),
            Hook::Health => self.named("onDrawHealth"),
            Hook::Lives => self.named("onDrawLives"),
            Hook::PlayerTimer => self.named("onDrawPlayerTimer"),
            Hook::Score => self.named("onDrawScore"),
            Hook::GameModeHud => self.named("onDrawGameModeHUD"),
            Hook::Layer(n) => self.named(&format!("onDrawLayer{n}")),
        }?;
        self.state.canvas.clear();
        let r = self.run_for_player(level, f, Some(0), 0, Call { ticks, ..Call::default() });
        Some((matches!(r, Value::Bool(true)), std::mem::take(&mut self.state.canvas)))
    }

    /// `RebuildPresetOverrides()`: the events whose presets got a script behavior (the last one for a type)
    fn preset_override(&self, ty: EventType) -> Option<(u8, JjObj)> {
        use crate::content::import::events;
        let mut found = None;
        for id in 1..256usize {
            let Some(p) = self.state.presets[id].as_ref() else { continue };
            if !matches!(p.behavior, Behavior::Script(_)) {
                continue;
            }
            if events::needs_level(id as u8) {
                continue;
            }
            let mut ids = Vec::new();
            let mut ctx = events::Ctx { tileset: &[], level_name: "", lighting_start: 0, tsf: true, token_text_ids: &mut ids };
            if events::convert(&mut ctx, id as u8, 0).0 == ty {
                found = Some((id as u8, p.clone()));
            }
        }
        found
    }

    fn anims(&self) -> Option<crate::script::anims::Source> {
        self.state.anims.clone().map(crate::script::anims::Source::Table)
    }
}

/// The script of a level, if it has one: `<level>.j2as` next to the `.j2l`, its includes and the files it
/// requires found in `source` (`OnProcessInclude()`, `OpenScriptFile()`: the content files first)
pub fn open(level_file: &std::path::Path, source: &std::path::Path, files: &crate::content::ContentFiles) -> Result<Option<AngelLevelScript>, String> {
    let main = level_file.with_extension("j2as");
    if !main.is_file() {
        return Ok(None);
    }
    let dir = level_file.parent().unwrap_or(std::path::Path::new("."));
    let name = main.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut read = |n: &str| {
        // (the names are written for Windows: any case will do)
        let find = crate::content::import::find_ci;
        // (test hook: `JAZZ2_INCLUDE_DIR=DIR` is searched first), then next to the level's script, then "Source"
        let test = std::env::var_os("JAZZ2_INCLUDE_DIR").map(std::path::PathBuf::from);
        let p = if n == name { main.clone() } else { test.and_then(|t| find(&t, n)).or_else(|| find(dir, n)).or_else(|| find(source, n))? };
        std::fs::read(p).ok().map(|b| text(&b))
    };
    let src = super::jj2plus::preprocess(&name, &mut read).ok_or_else(|| format!("{}: an included file is missing", main.display()))?;
    let mut required = HashMap::new();
    for line in src.lines() {
        let Some(rest) = line.trim_start().strip_prefix("#pragma require") else { continue };
        let f = rest.trim().trim_matches('"');
        if f.to_ascii_lowercase().ends_with(".j2a") {
            if let Some(d) = files.read(f).or_else(|| crate::content::import::find_ci(dir, f).and_then(|p| std::fs::read(p).ok())).or_else(|| std::fs::read(source.join(f)).ok()) {
                required.insert(f.to_ascii_lowercase(), d);
            }
        }
    }
    let mut script = AngelLevelScript::compile(&src, required).map_err(|e| {
        // (the line counts the included files too, so it is quoted)
        let n = e.split("line ").nth(1).and_then(|t| t.split(':').next()).and_then(|t| t.parse::<usize>().ok());
        let quote = n.and_then(|n| src.lines().nth(n.wrapping_sub(1))).map(|l| format!(" [{}]", l.trim())).unwrap_or_default();
        format!("{}: {e}{quote}", main.display())
    })?;
    script.state.stock = SAMPLES.iter().map(|(_, f)| files.has(&format!("Animations/{f}.wav"))).collect();
    Ok(Some(script))
}
