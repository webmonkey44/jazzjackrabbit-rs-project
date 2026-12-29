//! `jj1engine.asc` (= `jj1to2/src/engine.asc`), translated: the script every converted JJ1 level runs.
//!
//! `onLevelLoad()` as the converter writes it (water, the `.j2a` set and the stand-in presets, the
//! water-level pickups, the ripple overlays, the sounds, the palette), `onPlayer()` (`jj1Player()`: the
//! water line, enemy bullets, pickups, the platform ride) and the stand-in enemies' behavior
//! (`jj1Behavior()` and everything it calls, bosses included).
//!
//! Drawing only, so not here: the palette cycles (`jj1PaletteStep()`), the ripples' rectangles, the
//! sprites, the effects and debris (their random numbers are drawn where the script draws them). Sounds
//! draw no random numbers.
//!
//! An AngelScript exception (an array index out of range) ends the call it happens in, leaving what was
//! already changed: here every routine that can raise one returns `Option`, `None` standing for it.

use super::object::{custom_frame, handling, st, Behavior, JjObj};
use super::{j2a, tables, LevelScript};
use crate::actors::player::Player;
use crate::actors::state;
use crate::event_type::EventType;
use crate::level::Level;
use crate::tiles::{Aabb, TileCollisionParams};
use std::cell::RefCell;
use std::rc::Rc;

/// One JJ1 actor (`JJ1Actor`): the original 42-byte record and the script's own fields (those that only
/// draw are left out)
#[derive(Clone)]
pub struct Actor {
    pub r: [u8; 0x2A],
    /// the sprite of the current frame, the animation's base height
    f: i32,
    h: i32,
    front: bool,
    gone: bool,
    listed: bool,
    hidden: bool,
    br: Vec<i32>,
    dphase: i32,
    id: i32,
    shooting: i32,
    /// seg4:3892 calls of the behaviour this frame (5 ints each: animation, x, phase, y, frame)
    draws: Vec<i32>,
    self_drawn: bool,
    parent: Option<ARef>,
    spawned: bool,
    /// its object went through STATE::START
    started: bool,
    flash: i32,
    dying: bool,
    die_timer: i32,
    kill: bool,
    tmpl7: i32,
    t16: i32,
    t17: i32,
    bub: Vec<i32>,
    bub_y: i32,
    /// `platX`, `platY`: behaviour 28's platform, its last place (-1: none yet)
    plat: (f32, f32),
}

type ARef = Rc<RefCell<Actor>>;

impl Actor {
    fn new() -> Self {
        Actor {
            r: [0; 0x2A],
            f: 0,
            h: 0,
            front: false,
            gone: false,
            listed: false,
            hidden: false,
            br: Vec::new(),
            plat: (-1.0, -1.0),
            dphase: 0,
            id: -1,
            shooting: -1,
            draws: Vec::new(),
            self_drawn: false,
            parent: None,
            spawned: false,
            started: false,
            flash: 0,
            dying: false,
            die_timer: 0,
            kill: false,
            tmpl7: -1,
            t16: -1,
            t17: -1,
            bub: Vec::new(),
            bub_y: 0,
        }
    }
}

fn s8v(v: i32) -> i32 {
    let v = v & 0xFF;
    if v >= 0x80 { v - 0x100 } else { v }
}
fn s16v(v: i32) -> i32 {
    let v = v & 0xFFFF;
    if v >= 0x8000 { v - 0x10000 } else { v }
}

impl Actor {
    fn g8(&self, o: usize) -> i32 {
        self.r[o] as i32
    }
    fn s8(&mut self, o: usize, v: i32) {
        self.r[o] = v as u8;
    }
    fn g16(&self, o: usize) -> i32 {
        self.r[o] as i32 | (self.r[o + 1] as i32) << 8
    }
    fn s16(&mut self, o: usize, v: i32) {
        self.r[o] = v as u8;
        self.r[o + 1] = (v >> 8) as u8;
    }
    fn gs16(&self, o: usize) -> i32 {
        s16v(self.g16(o))
    }
    /// `selfDraw(a, n, x, phase, y, f)`
    fn self_draw(&mut self, n: i32, x: i32, phase: i32, y: i32, f: i32) {
        self.draws.extend_from_slice(&[n, x, phase, y, f]);
        self.self_drawn = true;
    }
}

/// The level's tables (the `.j2as` constants) and `jj1engine.asc`'s own
pub struct Tables {
    pub t: Vec<u8>,
    pub a: Vec<u8>,
    pub w: Vec<u8>,
    pub p: Vec<u8>,
    pub cells: Vec<i32>,
    pub kind: i32,
    pub water: i32,
    pub wpick: Vec<i32>,
    /// `JJ1_RULES`: (x << 6 | y) << 3 | rule
    pub rules: Vec<i32>,
    /// `JJ1_SECRET`: the level-warp sign's level
    pub secret: Vec<String>,
    pub ripple: Vec<i32>,
    /// `JJ1_HURT`: the hazard cells (7Eh), x << 6 | y in key order (none in a level converted before them)
    pub hurt: Vec<i32>,
    /// `JJ1_START`: the start cell (none in a level converted before it)
    pub start: Vec<i32>,
    /// `JJ1_MASKS`: cells whose JJ2 mask is not JJ1's: key, JJ2 tile, 8 mask rows (none before them)
    pub masks: Vec<i32>,
    /// `JJ1_SCALE`, `JJ1_SCALE_TILES` (`jj1ScaleInit()`): a scaled level's N/D and the bosses'
    /// cells' tiles (none in an unscaled level)
    pub scale: Vec<i32>,
    pub scale_tiles: Vec<i32>,
    pub scale_edits: Vec<i32>,
    /// `JJ1_SCALE_SHOT` (`jj1ShotInit()`): a scaled level's destructible cells, key and tile once shot
    pub scale_shot: Vec<i32>,
    pub snd: Vec<String>,
    pub stand_ins: Vec<i32>,
    pub j2a: String,
    pub sin: Vec<i32>,
}

fn bytes(v: Vec<i32>) -> Vec<u8> {
    v.into_iter().map(|x| x as u8).collect()
}

impl Tables {
    /// From the level's `.j2as` and `jj1engine.asc`
    pub fn parse(level: &str, engine: &str) -> Result<Tables, String> {
        let need = |n: &str| tables::int_array(level, n).ok_or_else(|| format!("no {n} in the level script"));
        Ok(Tables {
            t: bytes(need("JJ1_T")?),
            a: bytes(need("JJ1_A")?),
            w: bytes(need("JJ1_W")?),
            p: bytes(need("JJ1_P")?),
            cells: need("JJ1_CELLS")?,
            kind: tables::int_const(level, "JJ1_TYPE").ok_or("no JJ1_TYPE")?,
            water: tables::int_const(level, "JJ1_WATER").ok_or("no JJ1_WATER")?,
            wpick: need("JJ1_WPICK")?,
            ripple: need("JJ1_RIPPLE")?,
            hurt: tables::int_array(level, "JJ1_HURT").unwrap_or_default(),
            rules: tables::int_array(level, "JJ1_RULES").unwrap_or_default(),
            secret: tables::string_array(level, "JJ1_SECRET").unwrap_or_default(),
            start: tables::int_array(level, "JJ1_START").unwrap_or_default(),
            masks: tables::int_array(level, "JJ1_MASKS").unwrap_or_default(),
            scale: tables::int_array(level, "JJ1_SCALE").unwrap_or_default(),
            scale_tiles: tables::int_array(level, "JJ1_SCALE_TILES").unwrap_or_default(),
            scale_edits: tables::int_array(level, "JJ1_SCALE_EDITS").unwrap_or_default(),
            scale_shot: tables::int_array(level, "JJ1_SCALE_SHOT").unwrap_or_default(),
            snd: tables::string_array(level, "JJ1_SND").ok_or("no JJ1_SND")?,
            stand_ins: need("JJ1_STANDINS")?,
            j2a: tables::call_string_arg(level, "jj1Load").ok_or("no jj1Load call")?,
            sin: tables::int_array(engine, "JJ1_SIN").ok_or("no JJ1_SIN in jj1engine.asc")?,
        })
    }
}

/// `JJ1Bullet`
#[derive(Clone, Copy)]
struct Bullet {
    x: i32,
    y: i32,
    vx: i32,
    vy: i32,
    spr: i32,
    flags: i32,
}

/// The event type a stand-in's JJ2 event converts to (`EventConverter::TryConvert()`)
fn stand_in_event(jj2: i32) -> EventType {
    match jj2 {
        0x66 => EventType::ENEMY_LAB_RAT,
        0x6B => EventType::ENEMY_SPARKS,
        0x6C => EventType::ENEMY_BAT,
        0x75 => EventType::ENEMY_TURTLE,
        0x7F => EventType::ENEMY_FISH,
        // the JJ1 springs (red, green, blue: one type)
        0x55..=0x57 => EventType::SPRING,
        0x2C => EventType::COIN,
        0x80 => EventType::MOTH,
        _ => unimplemented!("a JJ1 stand-in for JJ2 event {jj2:#x}"),
    }
}

/// The script's globals
pub struct Jj1Script {
    pub tables: Tables,
    /// `jj1SndOk` / the samples `jj1SoundsInit()` loaded into slots 1 to 32 (audio only)
    pub snd: Vec<Option<std::path::PathBuf>>,
    /// The `.j2a` set as `jjANIMSET::load()` left it (`None`: it failed to load)
    pub anims: Option<Rc<Vec<j2a::Anim>>>,
    pub ready: bool,
    pub dead: bool,
    pub water: bool,
    pub water_base: i32,
    pub water_target: i32,
    pub water_start: i32,
    pub water_line: i32,
    pub pickups: Vec<Option<Actor>>,
    /// `jj1PickupUsed`
    pickup_used: Vec<bool>,
    /// x (columns), y, colour of each ripple overlay
    pub ripples: Vec<i32>,
    /// `jj1SpringHold` / `jj1SpringDir`: ticks the strongest spring push is given again, and its way
    pub spring_hold: i32,
    pub spring_dir: f32,
    /// `jj1JumpBase` / `jj1JumpSet`
    pub jump_base: f32,
    pub jump_set: bool,
    /// `jj1Shield2` / `jj1Shield4`: the two- and four-ball shields (E20Ch, E456h)
    pub shield2: bool,
    pub shield4: i32,
    /// `jj1BlinkSnd` / `jj1BlinkPrev`: class 1's warning sound (E206h), the blink seen last tick
    pub blink_snd: i32,
    pub blink_prev: i32,
    /// `jj1InvPrev`: the invincibility seen last tick (a fresh carrot is cut to `JJ1_INV_TIME`)
    pub inv_prev: i32,
    /// `jj1WallPen` / `jj1WallSpeed`: overlap taken at a wall (-1 off it), the last speed off it
    pub wall_pen: i32,
    pub wall_speed: f32,
    /// `jj1Placed`: the player was put at JJ1's start
    pub placed: bool,
    /// `jj1Actors`, by object number
    actors: Vec<Option<ARef>>,
    bullets: [Option<Bullet>; 16],
    on: bool,
    ride: i32,
    ride_dx: i32,
    ride_dy: i32,
    hit_guard: bool,
    left48: i32,
    target48: i32,
    x48: i32,
    y48: i32,
    dir48: i32,
    ticks: i32,
    /// `jj1JumpTick`, `jj1JumpKey`, `jj1JumpNew` (`jumpPressed()`)
    jump_edge: std::cell::Cell<(i32, bool, bool)>,
}

/// `JJ2_SPRING_RISE`: JJ2's rise in pixels for a spring of speed 0, 8, 12, .. 32
const SPRING_RISE: [i32; 8] = [0, 77, 151, 288, 368, 467, 550, 630];

/// `jj1SpringRise(k)`: how high a JJ1 spring of impulse -k throws
fn spring_rise(k: i32) -> i32 {
    let mut h = 0;
    for i in 1..=k {
        h += 2 * (i.min(12) + 1);
    }
    h
}

/// `jj1SpringSpeed(h)`: the JJ2 spring speed that rises as high (at most 32)
fn spring_speed(h: i32) -> f32 {
    for j in 1..SPRING_RISE.len() {
        if h <= SPRING_RISE[j] {
            let (r0, r1) = (SPRING_RISE[j - 1], SPRING_RISE[j]);
            let v0 = if j == 1 { 0.0 } else { (j * 4) as f32 };
            let v1 = (j * 4 + 4) as f32;
            return v0 + (v1 - v0) * (h - r0) as f32 / (r1 - r0) as f32;
        }
    }
    32.0
}

/// `jjP.spring(0, ys, true, false)`
fn jjp_spring(level: &mut Level, ys: f32) {
    let Some(id) = level.players.first().copied() else { return };
    let Some(mut p) = level.take_actor(id) else { return };
    if let Some(pl) = p.as_any().downcast_mut::<Player>() {
        pl.script_spring(level, 0.0, ys, true);
    }
    level.put_actor(id, p);
}

/// `jjP`: the first player
fn jjp(level: &mut Level) -> Option<&mut Player> {
    let id = *level.players.first()?;
    level.actor(id)?.as_any().downcast_mut::<Player>()
}

/// `jjP.xPos = v` / `jjP.yPos = v` (each `ResetPathTracking()`)
fn set_player_pos(level: &mut Level, x: Option<f32>, y: Option<f32>) {
    if let Some(p) = jjp(level) {
        // the hitbox goes along (`jjPLAYER::set_xPos()` / `set_yPos()`)
        if let Some(x) = x {
            p.base.aabb_inner = p.base.aabb_inner.offset(crate::actors::Vec2::new(x - p.base.pos.x, 0.0));
            p.base.pos.x = x;
        }
        if let Some(y) = y {
            p.base.aabb_inner = p.base.aabb_inner.offset(crate::actors::Vec2::new(0.0, y - p.base.pos.y));
            p.base.pos.y = y;
        }
        p.base.reset_path_tracking();
    }
}

fn player_pos(level: &mut Level) -> (f32, f32) {
    jjp(level).map_or((0.0, 0.0), |p| (p.base.pos.x, p.base.pos.y))
}

/// `JJ1_DY`: JJ2's yPos less JJ1's E188h (measured with the player at rest in both games)
const JJ1_DY: i32 = 10;

/// Scaled levels (`jj1SN`, `jj1SD`, `jj1ScaleTiles`, `jj1CellTile`, `jj1CellEdited`): the map is
/// N/D times JJ1's, actors and the player keep JJ1's rules in JJ1 pixels; these convert at the
/// boundary (at 1/1 the plain old expressions)
struct Scale {
    sn: i32,
    sd: i32,
    tiles: Vec<i32>,
    edits: Vec<i32>,
    cell_tile: Vec<i32>,
    edited: Vec<bool>,
    /// `jj1Shot`, `jj1ShotCells` (empty: not built yet, `[-1]`: none)
    shot: Vec<i32>,
    shot_cells: Vec<i32>,
}

thread_local! {
    static SCALE: std::cell::RefCell<Scale> =
        const { std::cell::RefCell::new(Scale { sn: 1, sd: 1, tiles: Vec::new(), edits: Vec::new(), cell_tile: Vec::new(), edited: Vec::new(), shot: Vec::new(), shot_cells: Vec::new() }) };
}

/// `jj1ScaleInit(s, tiles, edits)`
fn scale_init(s: &[i32], tiles: &[i32], edits: &[i32]) {
    SCALE.with(|c| {
        let mut c = c.borrow_mut();
        (c.sn, c.sd) = (1, 1);
        if s.len() >= 2 && s[0] > 0 && s[1] > 0 {
            (c.sn, c.sd) = (s[0], s[1]);
        }
        c.tiles = tiles.to_vec();
        c.edits = edits.to_vec();
        c.cell_tile.clear();
        c.edited.clear();
        c.shot.clear();
        c.shot_cells.clear();
    });
}

/// `jj1Breakable(cls)`: the classes a buttstomp or sugar rush breaks
fn breakable(cls: i32) -> bool {
    matches!(cls, 10 | 26 | 27 | 41 | 15..=17 | 33 | 36)
}

/// `jjP.getObjectHitForce()` as the conversions see it: 1 buttstomping or in a sugar rush, -1 in another
/// special move (every character canHurt, the default), nothing frozen, else 0
fn hit_force(level: &mut Level) -> i32 {
    use crate::actors::player::SpecialMove;
    match jjp(level) {
        Some(p) if p.sugar_rush_left > 0.0 || p.current_special_move == SpecialMove::Buttstomp => 1,
        Some(p) if p.current_special_move != SpecialMove::None => -1,
        _ => 0,
    }
}

/// `jj1Melee(p)`
fn melee(level: &mut Level) -> bool {
    matches!(hit_force(level), 1 | -1)
}

/// `jj1ShotInit(shot)`
fn shot_init(shot: &[i32]) {
    SCALE.with(|c| {
        let mut c = c.borrow_mut();
        c.shot = shot.to_vec();
        c.shot_cells.clear();
    });
}

/// `jj1ShotTile(key)`
fn shot_tile(shot: &[i32], key: i32) -> i32 {
    let mut i = 0;
    while i + 1 < shot.len() {
        if shot[i] == key {
            return shot[i + 1];
        }
        i += 2;
    }
    -1
}

fn sc() -> (i32, i32) {
    SCALE.with(|c| {
        let c = c.borrow();
        (c.sn, c.sd)
    })
}

/// `jj1Scaled()`
fn scaled() -> bool {
    let (n, d) = sc();
    n != d
}

/// `jj1Len(v)`: a JJ1 length in JJ2 pixels
fn s_len(v: f32) -> f32 {
    let (n, d) = sc();
    if n != d { v * n as f32 / d as f32 } else { v }
}

/// `jj1Pt(v)`: the JJ2 pixel (or cell) the scaled map took JJ1's v to
fn s_pt(v: i32) -> i32 {
    let (n, d) = sc();
    if n != d { (2 * v * n + n) / (2 * d) } else { v }
}

/// `jj1Cell(c)`: the JJ1 cell of a JJ2 cell
fn s_cell(c: i32) -> i32 {
    let (n, d) = sc();
    if n != d { c * d / n } else { c }
}

/// `jj1ToPX(x)`, `jj1ToPY(y)`: JJ1's E184h / E188h as JJ2's xPos / yPos
fn to_px(x: f32) -> f32 {
    let (n, d) = sc();
    if n != d { (x + 12.0) * n as f32 / d as f32 } else { x + 12.0 }
}
fn to_py(y: f32) -> f32 {
    let (n, d) = sc();
    if n != d { (y + 31.0) * n as f32 / d as f32 - 21.0 } else { y + JJ1_DY as f32 }
}

/// `jj1Place(fr, x, y)`: where to put an actor whose frame is fr (the middle and bottom of the first frame
/// of fr's animation go where JJ1's are on the scaled map; `f` is that first frame, see `place_frame`)
fn s_place(f: Option<j2a::Frame>, x: i32, y: i32) -> (f32, f32) {
    let (n, d) = sc();
    if n == d {
        return (x as f32, y as f32);
    }
    // a frame not of the set (a stand-in's own, before the first draw): the point
    let Some(f) = f else { return (x as f32 * n as f32 / d as f32, y as f32 * n as f32 / d as f32) };
    let (hx, hy) = (f.hotspot.0 as i32, f.hotspot.1 as i32);
    let (l, t, w, h) = ((x + hx) as f32, (y + hy) as f32, f.width as f32, f.height as f32);
    ((l + w / 2.0) * n as f32 / d as f32 - w / 2.0 - hx as f32, (t + h) * n as f32 / d as f32 - h - hy as f32)
}

/// A player's shot inside x0..x1, y0..y1 (JJ1 pixels): the script's button objects (`jj1ButtonObj`,
/// onObjectHit) found here directly
fn shot_in(level: &mut Level, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
    let (n, d) = sc();
    let ids = level.actors.clone();
    ids.into_iter().any(|id| {
        let Some(a) = level.actor(id) else { return false };
        if a.shot_strength().is_none() || a.health() <= 0 {
            return false;
        }
        let p = a.base().pos;
        let (x, y) = if n != d {
            ((p.x * d as f32 / n as f32).floor() as i32, (p.y * d as f32 / n as f32).floor() as i32)
        } else {
            (p.x as i32, p.y as i32)
        };
        x0 <= x && x < x1 && y0 <= y && y < y1
    })
}

/// `jj1AnyShot(a)`: the signs, boxes and ammo crates take every bullet, as JJ1's do (seg9:1442)
fn any_shot(class: i32) -> bool {
    matches!(class, 10 | 26 | 27 | 41 | 33 | 36 | 15..=17)
}

/// `jj1PlayerX()` (columns), `jj1PlayerY()`: of `jjP`, the first local player
fn player_xy(level: &mut Level) -> (i32, i32) {
    let (x, y) = player_pos(level);
    let (n, d) = sc();
    if n != d {
        let px = (x * d as f32 / n as f32).floor() as i32;
        return (px / 4 - 3, ((y + 21.0) * d as f32 / n as f32).floor() as i32 - 0x1F);
    }
    ((x as i32) / 4 - 3, y as i32 - JJ1_DY)
}

/// `jj1PlayerXpx()`
fn player_xpx(level: &mut Level) -> i32 {
    let x = player_pos(level).0;
    let (n, d) = sc();
    if n != d {
        return (x * d as f32 / n as f32).floor() as i32 - 12;
    }
    x as i32 - 12
}

/// `jj1CamX(jjP)`, `jj1CamY(jjP)`, `jj1ViewW()`, `jj1ViewH()`: the view in JJ1 pixels
fn cam_j1(level: &Level) -> (i32, i32) {
    let (cx, cy) = camera(level);
    let (n, d) = sc();
    if n != d {
        return ((cx * d as f32 / n as f32).floor() as i32, (cy * d as f32 / n as f32).floor() as i32);
    }
    (cx as i32, cy as i32)
}
fn view_j1(level: &Level) -> (i32, i32) {
    let (w, h) = (level.view_size.0 as i32, level.view_size.1 as i32);
    let (n, d) = sc();
    if n != d { (w * d / n, h * d / n) } else { (w, h) }
}

/// `jj1PlayerFacesRight()`: `jjP.direction >= 0`
fn player_faces_right(level: &mut Level) -> bool {
    jjp(level).is_none_or(|p| !p.base.has(state::IS_FACING_LEFT))
}

fn player_speed(level: &mut Level) -> (f32, f32) {
    jjp(level).map_or((0.0, 0.0), |p| (p.base.speed.x, p.base.speed.y))
}

/// `jjP.cameraX`, `jjP.cameraY`: the view's top-left corner
fn camera(level: &Level) -> (f32, f32) {
    let c = level.cameras[0];
    (c.x - (level.view_size.0 / 2) as f32, c.y - (level.view_size.1 / 2) as f32)
}

/// `jjP.invincibility`: negative while blinking, in 70ths
fn invincibility(level: &mut Level) -> i32 {
    jjp(level).map_or(0, |p| {
        let ticks = (p.invulnerable_time * 70.0 / 60.0) as i32;
        if p.invulnerable_type() == crate::actors::player::InvulnerableType::Blinking { -ticks } else { ticks }
    })
}

/// `jjP.invincibility = v`
fn set_invincibility(level: &mut Level, v: i32) {
    if let Some(p) = jjp(level) {
        use crate::actors::player::InvulnerableType;
        let ty = if v < 0 { InvulnerableType::Blinking } else { InvulnerableType::Shielded };
        p.set_invulnerability(v.unsigned_abs() as f32 * 60.0 / 70.0, ty);
        p.script_blink = 0.0;
    }
}

/// `jjP.fly == FLIGHT::AIRBOARD` then `jjP.fly = FLIGHT::NONE`
fn airboard_off(level: &mut Level) {
    use crate::actors::player::Modifier;
    let Some(id) = level.players.first().copied() else { return };
    let Some(mut p) = level.take_actor(id) else { return };
    if let Some(pl) = p.as_any().downcast_mut::<Player>() {
        if pl.active_modifier == Modifier::Airboard {
            pl.set_modifier(level, Modifier::None);
        }
    }
    level.put_actor(id, p);
}

/// `jj1AmmoFull(w)`: weapon `w` (1-based) at `jj1AmmoMax(w)` (here the engine's limit, `jjP.max_ammunition[w]`)
fn ammo_full(level: &mut Level, w: usize) -> bool {
    let prefs = level.prefs;
    jjp(level).is_some_and(|p| {
        let n = match p.weapon_ammo[w - 1] {
            u32::MAX => 99, // jjPLAYER::get_ammo(): unlimited reads 99
            n => n / 256,
        };
        n >= p.ammo_limit(&prefs)
    })
}

/// `jjP.hurt()`
fn hurt(level: &mut Level) {
    let Some(id) = level.players.first().copied() else { return };
    let Some(mut p) = level.take_actor(id) else { return };
    if let Some(pl) = p.as_any().downcast_mut::<Player>() {
        pl.take_damage(level, 1, 0.0);
    }
    level.put_actor(id, p);
}

thread_local! {
    /// `jj1MaskAt` / `jj1Masks` (`jj1MasksInit`): set by `Jj1Script::new`, one level script at a time
    static MASKS: std::cell::RefCell<(Vec<i32>, Vec<i32>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

fn masks_init(m: &[i32]) {
    MASKS.with(|c| {
        let mut c = c.borrow_mut();
        c.0 = vec![-1; 256 * 64];
        c.1 = m.to_vec();
        let mut i = 0;
        while i + 9 < m.len() {
            c.0[m[i] as usize] = i as i32;
            i += 10;
        }
    });
}

/// seg9:0002 `mapFree(x columns, y pixels)`: no mask in that pixel (`jjMaskedPixel()`), JJ1's mask
/// where `JJ1_MASKS` has the cell and it still holds that tile
fn map_free(level: &Level, x: i32, y: i32) -> bool {
    let (ix, iy) = ((x & 0x7FF) * 4, y & 0x7FF);
    let jj1 = MASKS.with(|c| {
        let c = c.borrow();
        let k = *c.0.get(((ix >> 5) << 6 | iy >> 5) as usize)?;
        if k < 0 {
            return None;
        }
        let k = k as usize;
        let key = ((ix >> 5) << 6 | iy >> 5) as usize;
        if scaled() {
            // scaled: JJ1's mask while the cell is not edited (jj1SetCell)
            if SCALE.with(|s| s.borrow().edited.get(key).copied().unwrap_or(false)) {
                return None;
            }
        } else {
            let tm = &level.tile_map;
            if tm.get_tile(tm.map_jj2_layer(4), ix >> 5, iy >> 5) as i32 != c.1[k + 1] {
                return None;
            }
        }
        Some(c.1[k + 2 + ((iy & 31) >> 2) as usize] >> ((ix & 31) >> 2) & 1 == 0)
    });
    if let Some(free) = jj1 {
        return free;
    }
    let (px, py) = (s_pt(ix) as f32, s_pt(iy) as f32);
    let mut params = TileCollisionParams::default();
    level.tile_map.is_box_empty(&Aabb { l: px, t: py, r: px, b: py }, &mut params)
}

/// `jj1WaterY()`: E180h as JJ2 has it (no water: below the map)
fn water_y(level: &Level) -> i32 {
    if level.water_level >= 32767.0 {
        return 0x7FFF;
    }
    let (n, d) = sc();
    if n != d { (level.water_level * d as f32 / n as f32).floor() as i32 } else { level.water_level as i32 }
}

impl Jj1Script {
    /// `anims`: the result of loading set 0 of `tables.j2a` (the caller opens the file the way
    /// `OpenScriptFile()` does)
    fn set_frame(&self, fr: u32) -> Option<j2a::Frame> {
        set_frame_of(self.anims.as_ref(), fr)
    }

    /// `jj1Place()`'s frame for fr: the first of its animation (animations 0 .. 127; the raw sprites, 128,
    /// each their own)
    fn place_frame(&self, fr: u32) -> Option<j2a::Frame> {
        let anim = (fr >> super::object::FRAME_BITS) & ((1 << super::object::ANIM_BITS) - 1);
        let fr = if anim < 128 { fr & !((1 << super::object::FRAME_BITS) - 1) } else { fr };
        self.set_frame(fr)
    }

    pub fn new(tables: Tables, anims: Option<Vec<j2a::Anim>>) -> Self {
        masks_init(&tables.masks);
        scale_init(&tables.scale, &tables.scale_tiles, &tables.scale_edits);
        shot_init(&tables.scale_shot);
        Jj1Script {
            jump_edge: std::cell::Cell::new((-1, false, false)),
            tables,
            snd: Vec::new(),
            anims: anims.map(Rc::new),
            ready: false,
            dead: false,
            water: false,
            water_base: 0,
            water_target: 0,
            water_start: 0,
            water_line: 0x7FFF,
            pickups: Vec::new(),
            pickup_used: Vec::new(),
            ripples: Vec::new(),
            spring_hold: 0,
            spring_dir: 0.0,
            jump_base: 0.0,
            jump_set: false,
            shield2: false,
            shield4: 0,
            blink_snd: 0,
            blink_prev: 0,
            inv_prev: 0,
            wall_pen: -1,
            wall_speed: 0.0,
            placed: false,
            actors: Vec::new(),
            bullets: [None; 16],
            on: false,
            ride: -1,
            ride_dx: 0,
            ride_dy: 0,
            hit_guard: false,
            left48: 0,
            target48: 0,
            x48: 0,
            y48: 0,
            dir48: 0,
            ticks: 0,
        }
    }

    fn anim(&self, n: i32, k: i32) -> Option<i32> {
        self.tables.a.get(((n & 0x7F) * 64 + k) as usize).map(|&b| b as i32)
    }
    /// `JJ1_A[i]`
    fn ab(&self, i: i32) -> Option<i32> {
        self.tables.a.get(usize::try_from(i).ok()?).map(|&b| b as i32)
    }
    /// `JJ1_T[i]`
    fn tb(&self, i: i32) -> Option<i32> {
        self.tables.t.get(usize::try_from(i).ok()?).map(|&b| b as i32)
    }
    /// `wB(w, k)`: `JJ1_W[(w & 0xFF) * 0x14 + k]`
    fn wb(&self, w: i32, k: i32) -> Option<i32> {
        self.tables.w.get(((w & 0xFF) * 0x14 + k) as usize).map(|&b| b as i32)
    }

    fn random(level: &mut Level, n: i32) -> i32 {
        if n <= 0 { 0 } else { (level.rng.next_u32() % n as u32) as i32 }
    }

    /// `jjAnimations[jj1First + n].frameCount`
    fn anim_frame_count(&self, n: i32) -> i32 {
        let a = self.anims.as_ref().and_then(|s| s.get(n as usize));
        a.and_then(|a| a.graphics).map_or(0, |g| g.0)
    }

    /// `jjAnimFrames[jjAnimations[jj1First + n].firstFrame + f]`'s width and height
    fn frame_size(&self, n: i32, f: i32) -> (i32, i32) {
        let a = self.anims.as_ref().and_then(|s| s.get(n as usize));
        match a {
            Some(a) => match a.frames.get(f as usize) {
                Some(fr) => (fr.width as i32, fr.height as i32),
                // the animation's graphic: its cell
                None => a.graphics.map_or((0, 0), |g| (g.1, g.2)),
            },
            None => (0, 0),
        }
    }

    /// `jjAnimFrames[jjAnimations[jj1First + n].firstFrame + f]`'s hot spot
    fn frame_hot(&self, n: i32, f: i32) -> (i32, i32) {
        let a = self.anims.as_ref().and_then(|s| s.get(n as usize));
        a.and_then(|a| a.frames.get(f as usize)).map_or((0, 0), |fr| (fr.hotspot.0 as i32, fr.hotspot.1 as i32))
    }

    /// `sprWidth(spr)`: a raw sprite's width in columns
    fn spr_width(&self, spr: i32) -> i32 {
        if spr < 0 || spr >= self.anim_frame_count(128) {
            return 0;
        }
        (self.frame_size(128, spr).0 + 3) / 4
    }

    /// `sprHeight(spr)`
    fn spr_height(&self, spr: i32) -> i32 {
        if spr < 0 || spr >= self.anim_frame_count(128) {
            return 0;
        }
        self.frame_size(128, spr).1
    }

    /// `spriteW(a)`: the sprite's width in columns
    fn sprite_w(&self, a: &Actor) -> i32 {
        self.frame_size(Self::facing_anim(a), a.g8(7)).0 / 4
    }

    /// `templateAt(x, y)`
    fn template_at(&self, x: i32, y: i32) -> Option<i32> {
        let key = x << 6 | y;
        let c = &self.tables.cells;
        let (mut lo, mut hi) = (0i32, (c.len() / 2) as i32 - 1);
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let k = *c.get((mid * 2) as usize)?;
            if k == key {
                return c.get((mid * 2 + 1) as usize).copied();
            }
            if k < key {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        Some(0)
    }

    /// `jj1Spawn(x, y, t)`
    fn spawn(&self, level: &mut Level, x: i32, y: i32, t: i32) -> Option<Actor> {
        let mut a = Actor::new();
        for i in 0..0x20 {
            a.r[i] = *self.tables.t.get(usize::try_from(t * 32).ok()? + i)?;
        }
        let rnd = Self::random(level, 0x1F);
        a.s8(7, rnd);
        a.s16(0x22, x << 3);
        a.s16(0x24, y << 5);
        a.s16(0x26, x << 3);
        let base = s8v(self.anim(a.g8(5), 5)?);
        a.s16(0x28, (y << 5) + 0x20 - base);
        a.s8(0x20, x);
        a.s8(0x21, y);
        Some(a)
    }

    fn facing_anim(a: &Actor) -> i32 {
        if s8v(a.g8(8)) < 0 { a.g8(5) } else { a.g8(6) }
    }

    /// `selectFrame(a)`
    fn select_frame(&self, a: &mut Actor) -> Option<()> {
        let fr = Self::facing_anim(a);
        let mut n = self.anim(fr, 6)?;
        if n == 0 {
            n = 1;
        }
        a.s8(7, a.g8(7) % n);
        a.f = self.anim(fr, 7 + a.g8(7))?;
        a.h = s8v(self.anim(fr, 5)?);
        Some(())
    }

    fn sine_mul(&self, v: i32, a: i32) -> Option<i32> {
        Some((s16v(2 * v).wrapping_mul(*self.tables.sin.get((a & 0x3FF) as usize)?)) >> 16)
    }
    fn cos_mul(&self, v: i32, a: i32) -> Option<i32> {
        self.sine_mul(v, a.wrapping_add(0xFF))
    }

    /// `jj1Tick()`
    fn tick(&self) -> i32 {
        self.ticks & 0xFFFF
    }
    /// `jj1Page()`
    /// `bridgePlatform(a, obj)`: the bridge as a platform at the plank the player is on (`bePlatform()`)
    /// Solid only from above: no platform while the player (`py`, `vy`) moves up or has the feet
    /// (y + 21, JJ1's E188h + 1Fh) below the box's middle, so a spring or a jump goes up through it
    fn bridge_platform(a: &mut Actor, obj: &mut JjObj, py: f32, vy: f32) {
        let (sp, x0, n, k) = (a.br[1], a.br[3], a.br[6], a.br[5]);
        let (l, r) = ((x0 + sp) * 4 - 5, (x0 + n * sp) * 4 + 1);
        let top = if k > 0 { a.br[(7 + 2 * k) as usize] } else { a.br[4] };
        obj.x_pos = s_len((l + r) as f32 / 2.0);
        // top + 1: JJ2 rests the player a fraction above the box; JJ1's feet must be below the plank
        obj.y_pos = s_len((top + 1) as f32) + 4.0;
        if a.plat.0 < 0.0 {
            a.plat = (obj.x_pos, obj.y_pos);
        }
        if vy < 0.0 || py + 21.0 > obj.y_pos + 2.0 {
            // jjOBJ::clearPlatform()
            obj.platform_request = None;
            obj.clear_platform = true;
        } else {
            // jjOBJ::bePlatform(xOld, yOld, width, height)
            obj.platform_request = Some((a.plat.0, a.plat.1, s_len((r - l) as f32) as i32, 8));
            obj.clear_platform = false;
        }
        a.plat = (obj.x_pos, obj.y_pos);
    }

    /// `platRect(a, ax, by, c, first)`: a platform's frame as JJ1's test takes it: left column ax, top by, width c
    /// (columns, less 2). Scaled, the sprite keeps its size and is drawn lower than the scaled top: the frame as
    /// drawn, in JJ1's units, there
    fn plat_rect(&self, a: &Actor, first: bool) -> Option<(i32, i32, i32)> {
        let (n, f) = (a.g8(5), if first { 0 } else { a.g8(7) });
        let mut ax = s8v(self.anim(n, 0x1A + f)?) + a.gs16(0x26);
        let mut by = s8v(self.anim(n, 0x2D + f)?) + a.gs16(0x28);
        let mut c = self.spr_width(self.anim(n, 7 + f)?) - 2;
        if !scaled() {
            return Some((ax, by, c));
        }
        let d = Self::facing_anim(a);
        let len = self.anim(d, 6)?;
        if len <= 0 {
            return Some((ax, by, c));
        }
        let t = if a.listed || first { 0 } else { a.g8(7) % len };
        let phase = if a.listed { a.g8(7) } else { 0 };
        let fr = custom_frame(d, t);
        let (ox, oy) = s_place(self.place_frame(fr), a.gs16(0x26) * 4 + phase, a.gs16(0x28));
        let Some(q) = self.set_frame(fr) else { return Some((ax, by, c)) };
        let (sn, sd) = sc();
        let k = sd as f32 / sn as f32;
        by = ((oy + q.hotspot.1 as f32) * k).floor() as i32;
        ax = ((ox + q.hotspot.0 as f32) * k / 4.0).floor() as i32;
        c = (q.width as i32 * sd / sn + 3) / 4 - 2;
        Some((ax, by, c))
    }

    /// `platformBox(a, obj)`: a platform (class 6) as a JJ2 platform too, as the bridge: as wide as JJ1's test
    /// reaches, its top at JJ2's feet where JJ1 holds the player (`py`, `vy`). JJ2 carries the rider up and down
    /// with it; JJ1's riding moves it along
    fn platform_box(&self, a: &mut Actor, obj: &mut JjObj, py: f32, vy: f32) -> Option<()> {
        let (ax, by, c) = self.plat_rect(a, false)?;
        // JJ1 holds a player in column px (ax - 6 < px < ax + c): JJ2's xPos from (px + 3) * 4, so l to r
        let (l, r) = (((ax - 2) * 4) as f32, ((ax + c + 3) * 4) as f32);
        let y = to_py((by - 0x1D) as f32) + 20.0 + 4.0;
        if a.plat.1 < 0.0 {
            a.plat.1 = y;
        }
        obj.x_pos = s_len((l + r) / 2.0);
        obj.y_pos = y;
        if vy < 0.0 || py + 20.0 > y + 2.0 {
            obj.platform_request = None;
            obj.clear_platform = true;
        } else {
            // (JJ2 carries a player whose hitbox, xPos -11 to +11, meets it: the box less that)
            obj.platform_request = Some((obj.x_pos, a.plat.1, (s_len(r - l) as i32 - 22).max(2), 8));
            obj.clear_platform = false;
        }
        a.plat.1 = y;
        Some(())
    }

    /// `jumpPressed(p)`: a jump press new this tick (keyJump: player 1's input)
    fn jump_pressed(&self, level: &Level) -> bool {
        let (tick, key, new) = self.jump_edge.get();
        if tick == self.ticks {
            return new;
        }
        let down = level.inputs[0].pressed & (1 << crate::level::action::JUMP) != 0;
        let new = down && !key;
        self.jump_edge.set((self.ticks, down, new));
        new
    }

    fn page(&self) -> i32 {
        self.ticks & 1
    }

    fn template_speed(&self, a: &Actor) -> Option<i32> {
        Some(s8v(self.tb(a.g8(0x14) * 32 + 8)?))
    }

    /// `pathB(p, o)`, `pathW(p, o)`
    fn path_b(&self, p: i32, o: i32) -> i32 {
        let i = (((p & 0xFF) << 9) as u32).wrapping_add((o & 0x1FF) as u32) as usize;
        self.tables.p.get(i).map_or(0, |&b| b as i32)
    }
    fn path_w(&self, p: i32, o: i32) -> i32 {
        self.path_b(p, o) | self.path_b(p, o + 1) << 8
    }

    // ---- the water line, pickups, ripples

    /// `jj1WaterInit()`
    fn water_init(&mut self, level: &mut Level) {
        let (kind, mut l) = (self.tables.kind, self.tables.water);
        if l > 0x7FF {
            l = 0x8A6;
        }
        self.water_base = l;
        self.water_target = l;
        self.water_start = l;
        self.water_line = l;
        self.water = (3..=7).contains(&kind) || kind == 0x0B;
        if self.water {
            level.water_level = s_len(l as f32);
        }
    }

    /// `jj1WaterStep()`
    fn water_step(&mut self, level: &mut Level) -> Option<()> {
        if !self.water {
            return Some(());
        }
        let (t, mut w) = (self.water_target, self.water_base);
        if t > w {
            w += 1;
            if t > w {
                w += 1;
            }
        } else if t < w {
            w -= 1;
            if t < w {
                w -= 1;
            }
        }
        self.water_base = w;
        self.water_line = w + 0x10 + self.sine_mul(0x0F, self.tick() * 8)?;
        level.water_level = s_len(self.water_line as f32);
        Some(())
    }

    /// `jj1Load()`: the set, and the stand-in presets when it loaded (see [`LevelScript::preset_override`])
    fn load(&mut self) {
        self.ready = self.anims.is_some() && self.anim_frame_count(0) > 0;
        if self.ready {
            self.actors = vec![None; super::object::OBJECT_MAX as usize];
        }
    }

    /// `jj1PickupsInit()`
    fn pickups_init(&mut self, level: &mut Level) -> Option<()> {
        self.pickups.clear();
        self.pickup_used.clear();
        if !self.ready {
            return Some(());
        }
        let cells = self.tables.wpick.clone();
        let mut i = 0;
        while i + 1 < cells.len() {
            let a = self.spawn(level, cells[i] >> 6, cells[i] & 0x3F, cells[i + 1])?;
            self.pickups.push(Some(a));
            i += 2;
        }
        Some(())
    }

    /// `jj1RippleInit()`
    fn ripple_init(&mut self, level: &mut Level) -> Option<()> {
        self.ripples.clear();
        let cells = self.tables.ripple.clone();
        let mut i = 0;
        while i + 1 < cells.len() {
            let a = self.spawn(level, cells[i] >> 6, cells[i] & 0x3F, cells[i + 1])?;
            self.ripples.push(a.gs16(0x26));
            self.ripples.push(a.gs16(0x28) - 2);
            self.ripples.push(if a.g8(4) == 42 { 0x28 } else { 0x38 });
            i += 2;
        }
        Some(())
    }

    /// `jj1PickupsStep()`
    fn pickups_step(&mut self, level: &mut Level) -> Option<()> {
        for i in 0..self.pickups.len() {
            let Some(mut a) = self.pickups[i].clone() else { continue };
            a.s8(0x12, a.g8(0x12) + 1);
            if a.g8(0x12) > a.g8(0x11) {
                a.s8(0x12, 0);
                a.s8(7, a.g8(7) + 1);
            }
            let r = self.select_frame(&mut a);
            self.pickups[i] = Some(a.clone());
            r?;
            let n = Self::facing_anim(&a);
            let len = self.anim(n, 6)?;
            let (x, y) = (a.gs16(0x26), a.gs16(0x28));
            let (mut w, mut h) = (8, 0x20);
            if len > 0 {
                let (fw, fh) = self.frame_size(n, a.g8(7) % len);
                w = (fw + 3) / 4;
                h = fh;
            }
            // used up, as in JJ1; Extended: a death brings them back (see jj1PickupsStep())
            if self.pickup_used.len() <= i {
                self.pickup_used.resize(i + 1, false);
            }
            if self.pickup_used[i] {
                continue;
            }
            let (px, py) = player_xy(level);
            // Not JJ1 (user request): a shot at the button presses it too
            let shot = shot_in(level, x * 4 - 8, y - 20, x * 4 + w * 4 + 24, y + h + 4);
            if self.water && self.water_base < 0x7FF && (shot || (x < px + 8 && px < x + w && y < py + 0x20 && py < y + h)) {
                self.water_target = y;
                self.pickup_used[i] = true;
                if !self.sound(level, a.g8(0x15), s_len((x * 4) as f32), s_len(y as f32)) {
                    let water = level.water_level;
                    let pos = crate::actors::Vec2 { x: s_len((x * 4) as f32), y: s_len(y as f32) };
                    level.sound.play(crate::sound::SoundSet::Content("Pickup/ammo.wav".into()), true, "", pos, false, 63.0 / 64.0, 1.0, water);
                }
                continue;
            }
        }
        Some(())
    }

    // ---- enemy weapons

    fn free_bullet(&self) -> i32 {
        self.bullets.iter().position(|b| b.is_none()).map_or(-1, |i| i as i32)
    }

    #[allow(clippy::too_many_arguments)]
    fn new_bullet(&mut self, s: i32, x: i32, y: i32, spr: i32, vx: i32, vy: i32, flags: i32) {
        self.bullets[s as usize] = Some(Bullet { x, y, spr, vx: s8v(vx), vy: s8v(vy), flags: flags & 0xFF });
    }

    /// `jj1WeaponsReset()` (the effects and debris are drawing only)
    fn weapons_reset(&mut self) {
        self.bullets = [None; 16];
    }

    /// `jj1Fire(x, y, dir, w)`
    fn fire(&mut self, level: &mut Level, x: i32, y: i32, dir: i32, w: i32) -> Option<()> {
        let mode = self.wb(w, 0x12)?;
        let mut face = if mode != 0 || dir == 0 { 0 } else { 0x80 };
        let id = w & 0xFF;
        if mode == 2 || mode == 3 {
            let s = self.free_bullet();
            if s < 0 {
                return Some(());
            }
            let r = Self::random(level, 4);
            let spr = self.wb(w, if r == 3 { 0 } else { r + 1 })?;
            let sp = s8v(self.wb(w, 8)?);
            let vy = -1 - Self::random(level, sp.abs());
            let xs = x - (self.spr_width(spr) >> 1);
            self.new_bullet(s, xs, y, spr, if mode == 3 { 0 } else { dir }, vy, id + 0x40);
            return Some(());
        }
        let drift = mode == 4;
        if drift {
            face = 0x80;
        }
        let dm = dir & 0xFFFF & face;
        for k in 0..4 {
            let spr = self.wb(w, k)?;
            if spr == 0 {
                continue;
            }
            let vx = self.wb(w, 4 + k)?;
            if vx != 0 && (s8v(vx) & 0xFFFF & face) != dm {
                continue;
            }
            if self.wb(w, 0x0C + k)? == 4 {
                self.spawn_actor(level, spr, x, y, dm, 0, 0, None, false)?;
                continue;
            }
            let s = self.free_bullet();
            if s < 0 {
                continue;
            }
            let (by, vy, fl) = (y - (self.spr_height(spr) >> 1), self.wb(w, 8 + k)?, id + self.wb(w, 0x0C + k)?);
            self.new_bullet(s, x, by, spr, vx, vy, fl);
            let sw = self.spr_width(spr);
            let b = self.bullets[s as usize].as_mut().unwrap();
            if b.vx < 0 {
                b.x -= sw;
            }
            if drift {
                let xs = player_speed(level).0 as i32 / 4;
                let b = self.bullets[s as usize].as_mut().unwrap();
                b.vx = s8v(b.vx + xs);
            }
        }
        let s = self.wb(w, 0x13)?;
        self.sound(level, s, s_len((x * 4) as f32), s_len(y as f32));
        Some(())
    }

    /// `fireFrom(a, fr)`
    fn fire_from(&mut self, level: &mut Level, a: &Actor, fr: i32) -> Option<()> {
        let x = s8v(self.anim(fr, 0)?) + a.gs16(0x26);
        let y = s8v(self.anim(fr, 1)?) + a.gs16(0x28);
        self.fire(level, x, y, s8v(a.g8(8)), a.g8(0x0C))
    }

    /// `shootAnim(a)`
    fn shoot_anim(&mut self, level: &mut Level, a: &mut Actor) -> Option<bool> {
        if a.g8(0x0D) == 0 || a.g8(4) == 8 {
            return Some(false);
        }
        a.s8(0x0E, a.g8(0x0E) + 1);
        let lim = self.tb(a.g8(0x14) * 32 + 1)?;
        if a.g8(0x0E) < a.g8(0x0D) || (lim != 0 && a.g8(1) == 0) {
            return Some(false);
        }
        a.s8(1, a.g8(1) - 1);
        if a.g8(0x0E) == a.g8(0x0D) {
            a.s8(7, 0);
        }
        let left = s8v(a.g8(8)) < 0;
        let (cur, shoot) = if left { (5, 0x1E) } else { (6, 0x1F) };
        if a.g8(cur) == a.g8(shoot) {
            let fr = a.g8(cur);
            self.fire_from(level, a, fr)?;
            a.s8(0x0E, 0);
            return Some(false);
        }
        if a.g8(4) == 0x15 || a.g8(4) == 0x1C {
            return Some(false);
        }
        a.s8(0x12, a.g8(0x12) + 1);
        if a.g8(0x12) > a.g8(0x11) {
            a.s8(7, a.g8(7) + 1);
            a.s8(0x12, 0);
        }
        let sf = a.g8(shoot);
        let n = self.anim(sf, 6)?;
        if n <= a.g8(7) {
            a.s8(7, 0);
            a.s8(0x0E, 0);
            return Some(false);
        }
        let l = if n - 2 < 0 { 0 } else { n - 2 };
        if a.g8(7) == l {
            self.fire_from(level, a, sf)?;
            a.s8(7, a.g8(7) + 1);
        }
        a.shooting = sf;
        Some(true)
    }

    /// `jj1Aim(x, y, dir, w, busy)`
    fn aim(&mut self, level: &mut Level, x: i32, y: i32, mut dir: i32, w: i32, busy: i32) -> Option<i32> {
        let (px, py) = player_xy(level);
        if y > py {
            let d = x - px;
            if d < -0x28 {
                dir = 1;
            } else if d > 0x28 {
                dir = -1;
            }
            return Some(dir);
        }
        let a = py - y;
        let b1b = if self.wb(w, 0x12)? != 0 || dir == 0 { 0 } else { 0x80 };
        let dm = dir & 0xFFFF & b1b;
        let mut miss = [0i32; 2];
        for k in 0..2 {
            let (vx, vy) = (s8v(self.wb(w, 4 + k)?), s8v(self.wb(w, 8 + k)?));
            if vy == 0 {
                return Some(dir);
            }
            let r = s16v(s16v(a.wrapping_mul(vx)) / vy);
            miss[k as usize] = r;
            if busy == 0 && self.wb(w, k)? != 0 && (vx & 0xFFFF & b1b) == dm {
                let s = self.free_bullet();
                let hx = x + r;
                if s >= 0 && hx > px && hx < px + 10 {
                    let (spr, fl) = (self.wb(w, k)?, self.wb(w, 0x0C + k)? + w);
                    self.new_bullet(s, x, y, spr, vx, vy, fl);
                }
            }
        }
        let m0 = s16v(x + miss[0] - (px + 4)) / 2;
        let m1 = s16v(x + miss[1] - (px + 4)) / 2;
        let r = if m0.abs() > m1.abs() { -m1 } else { -m0 };
        Some(r.clamp(-1, 1))
    }

    /// `hitsPlayer(spr, x, y)`
    fn hits_player(&self, level: &mut Level, spr: i32, x: i32, y: i32) -> bool {
        let (px, py) = player_xy(level);
        x < px + 8 && px < x + self.spr_width(spr) && y < py + 0x20 && py < y + self.spr_height(spr)
    }

    /// `jj1BulletsStep()`
    fn bullets_step(&mut self, level: &mut Level) -> Option<()> {
        let (cx, cy) = cam_j1(level);
        let (cam_x, cam_y) = (cx / 4, cy);
        let (vw, vh) = view_j1(level);
        let (vw, vh) = (vw / 4, vh);
        for i in 0..16 {
            let Some(b) = self.bullets[i] else { continue };
            let (w, h) = (self.spr_width(b.spr), self.spr_height(b.spr));
            if (b.flags & 0xC0) > 0x40 {
                let an = self.wb(b.flags & 0x1F, 0x10)?;
                let boom = self.anim(an, 7)?;
                if boom != 0 && self.hits_player(level, boom, b.x, b.y) {
                    self.jj1_hurt(level);
                }
                let s = self.wb(b.flags & 0x1F, 0x11)?;
                self.sound(level, s, s_len((b.x * 4) as f32), s_len(b.y as f32));
            }
            if b.y < 0 || b.y + 0x3C < cam_y || cam_y + vh + 0x3C < b.y || b.x + 0x14 < cam_x || b.x > cam_x + vw + 0x13 {
                self.bullets[i] = None;
                continue;
            }
            if self.hits_player(level, b.spr, b.x, b.y) {
                self.jj1_hurt(level);
                self.wb(b.flags & 0x1F, 0x10)?;
                let s = self.wb(b.flags & 0x1F, 0x11)?;
                self.sound(level, s, s_len((b.x * 4) as f32), s_len(b.y as f32));
                self.bullets[i] = None;
                continue;
            }
            // seg9:1442 tests one in from the leading edge
            let ex = if b.vx > 0 { w + b.x - 1 } else { b.x + 1 };
            let ey = if b.vy > 0 { h + b.y - 1 } else { b.y + 1 };
            if !map_free(level, ex, ey) {
                self.wb(b.flags & 0x1F, 0x10)?;
                let s = self.wb(b.flags & 0x1F, 0x11)?;
                self.sound(level, s, s_len((ex * 4) as f32), s_len(ey as f32));
                self.bullets[i] = None;
                continue;
            }
            let page = self.page();
            let b = self.bullets[i].as_mut().unwrap();
            b.x += b.vx;
            b.y += b.vy;
            if page != 0 && (b.flags & 0x40) != 0 {
                b.vy = s8v(b.vy + 1);
            }
        }
        Some(())
    }

    // ---- actors made by the script

    /// `jj1SpawnActor(t, x, y, b8, b16, b17, parent, dir)`
    #[allow(clippy::too_many_arguments)]
    fn spawn_actor(&mut self, level: &mut Level, t: i32, x: i32, y: i32, b8: i32, b16: i32, b17: i32, parent: Option<ARef>, dir: bool) -> Option<()> {
        if t <= 0 || t >= 0x7A || !self.ready {
            return Some(());
        }
        let mut a = Actor::new();
        for i in 0..0x20 {
            a.r[i] = *self.tables.t.get((t * 32) as usize + i)?;
        }
        a.s8(0x14, t);
        a.s8(7, 0);
        if dir {
            a.s8(0x16, b16);
            a.s8(0x17, b17);
            a.s8(8, 0);
        } else {
            a.s8(8, b8);
        }
        a.s16(0x22, x);
        a.s16(0x24, y);
        a.s16(0x26, x);
        a.s16(0x28, y + 0x20 - s8v(self.anim(a.g8(5), 5)?));
        a.s8(0x20, x >> 3);
        a.s8(0x21, y >> 5);
        a.parent = parent;
        a.spawned = true;
        let id = level.add_script_controlled_object(JjObj::from_preset(0x75, None), s_len((x * 4) as f32), s_len(y as f32), Behavior::Jj1, self.anims.clone().map(super::anims::Source::Set));
        if id <= 0 {
            return Some(());
        }
        a.id = id;
        *self.actors.get_mut(id as usize)? = Some(Rc::new(RefCell::new(a)));
        Some(())
    }

    // ---- behaviours (seg8 jump table at 488Ah)

    fn b_face_player(&self, level: &mut Level, a: &mut Actor) {
        let (x, px) = (a.gs16(0x26), player_xy(level).0);
        a.s8(8, if x < px { 1 } else if x > px { 0xFF } else { 0 });
    }

    fn b_sink(a: &mut Actor) {
        if a.g8(0x10) > a.g8(0x0F) {
            a.s16(0x28, a.g16(0x28) + 1);
            a.s8(0x10, 0);
        }
    }

    fn b_patrol(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let y = a.gs16(0x28) + 2;
        if a.g8(8) == 0xFF {
            let x = a.gs16(0x26) - 1;
            if map_free(level, x, y + (a.h >> 1)) && !map_free(level, x, y + a.h) && a.gs16(0x26) > 1 {
                a.s16(0x26, a.g16(0x26) - 1);
            } else {
                a.s8(8, 1);
            }
        } else {
            let x = self.sprite_w(a) + a.gs16(0x26);
            if map_free(level, x, y + (a.h >> 1)) && !map_free(level, x, y + a.h) && a.gs16(0x26) < 0xFA6 {
                a.s16(0x26, a.g16(0x26) + 1);
            } else {
                a.s8(8, 0xFF);
            }
        }
    }

    fn b_chase(&self, level: &mut Level, a: &mut Actor, sneaky: bool) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let (px, x) = (player_xy(level).0, a.gs16(0x26));
        let ymid = (a.h >> 1) + a.gs16(0x28);
        let yfeet = a.gs16(0x28) + a.h + 2;
        let facing = player_faces_right(level);
        if px + 10 < x && !(sneaky && facing) {
            if map_free(level, x - 1, ymid) && !map_free(level, x - 1, yfeet) && x > 1 {
                a.s16(0x26, x - 1);
                a.s8(8, 0xFF);
            }
        } else if x + 10 < px && (!sneaky || facing) {
            let w = self.sprite_w(a);
            if map_free(level, w + x, ymid) && !map_free(level, w + x, yfeet) && x < 0xFA6 {
                a.s16(0x26, x + 1);
                a.s8(8, 1);
            }
        }
    }

    fn b_walker(&self, level: &mut Level, a: &mut Actor, turn: bool) {
        let w = self.sprite_w(a);
        if a.g8(0x16) > 0 {
            if a.g8(0x16) == 1 {
                a.s16(0x26, a.g16(0x26) + s8v(a.g8(8)));
            }
            let mut v = a.g8(0x16) + self.page();
            if v > 3 {
                v = 3;
            }
            a.s8(0x16, v);
            a.s16(0x28, a.g16(0x28) + v);
            if !map_free(level, (w >> 1) + a.gs16(0x26), a.gs16(0x28) + 2 + a.h) {
                a.s8(0x16, 0);
            }
        }
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let left = a.g8(8) == 0xFF;
        if map_free(level, (w >> 1) + a.gs16(0x26), a.gs16(0x28) + 2 + a.h) {
            if a.g8(0x16) == 0 {
                a.s8(0x16, 1);
            }
            return;
        }
        if turn {
            let (px, x) = (player_xy(level).0, a.gs16(0x26));
            if left && px - 0x1E > x {
                a.s8(8, 1);
            } else if !left && px + 0x1E < x {
                a.s8(8, 0xFF);
            }
        }
        a.s8(0x16, 0);
        let y = (a.h >> 1) + a.gs16(0x28);
        if left {
            if map_free(level, a.gs16(0x26), y) && a.gs16(0x26) > 1 {
                a.s16(0x26, a.g16(0x26) - 1);
            } else {
                a.s8(8, 1);
            }
        } else if map_free(level, w + a.gs16(0x26), y) && a.gs16(0x26) < 0xFA6 {
            a.s16(0x26, a.g16(0x26) + 1);
        } else {
            a.s8(8, 0xFF);
        }
    }

    fn b_counter(a: &mut Actor) {
        if a.g8(0x10) > a.g8(0x0F) {
            a.s8(0x10, 0);
        }
    }

    fn b_switch_frame(a: &mut Actor) {
        let v = if a.g8(0x17) == 1 { a.g8(0x16) } else { a.g8(6) };
        a.s8(5, v);
    }

    /// `pathStep(a, pf, under)`
    fn path_step(&self, level: &mut Level, a: &mut Actor, pf: usize, under: bool) {
        let p = a.g8(pf);
        let len = self.path_w(p, 0);
        let k = a.g8(0x1B);
        if !(a.g8(0x10) > a.g8(0x0F) || k < 2 || k > len) {
            return;
        }
        a.s8(0x10, 0);
        let x0 = a.gs16(0x26);
        if k >= len || k < 2 {
            a.s8(0x1B, 2);
        } else {
            a.s8(0x1B, k + 1);
        }
        let e = self.path_w(p, a.g8(0x1B) << 1);
        let x = s16v(a.g16(0x22) + s8v(e >> 8));
        a.s16(0x26, x);
        let y = s16v(a.g16(0x24) + s8v(e));
        a.s16(0x28, y);
        if under && y < water_y(level) {
            a.s16(0x28, water_y(level));
        }
        if x > x0 {
            a.s8(8, 1);
        } else if x < x0 {
            a.s8(8, 0xFF);
        }
    }

    fn b_walk(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let y = (a.h >> 1) + a.gs16(0x28);
        if a.g8(8) == 0xFF {
            if map_free(level, a.gs16(0x26) - 1, y) {
                if a.gs16(0x26) > 1 {
                    a.s16(0x26, a.g16(0x26) - 1);
                }
            } else {
                a.s8(8, 1);
            }
        } else {
            let w = self.sprite_w(a);
            if map_free(level, w + a.gs16(0x26) + 1, y) {
                if s16v(w + a.g16(0x26)) < 0x7AF {
                    a.s16(0x26, a.g16(0x26) + 1);
                }
            } else {
                a.s8(8, 0xFF);
            }
        }
    }

    fn b_fly_off(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        let x = s16v(a.g16(0x26) + s8v(a.g8(8)));
        a.s16(0x26, x);
        // jj1CameraX(), jj1Margin() (jjSubscreenWidth is the view's width)
        let c = cam_j1(level).0 / 4;
        let mg = ((view_j1(level).0 - 320) / 4).max(0);
        if x > c + 0x9F + mg || s16v(x + 0x50) < c - mg {
            a.gone = true;
        }
        a.s8(0x10, 0);
    }

    fn b_sneaker(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let (px, py) = player_xy(level);
        let x = a.gs16(0x26);
        let facing = player_faces_right(level);
        let (dx, dir) = if px - 0x0B > x && facing {
            (1, 1)
        } else if px + 0x0A < x && !facing {
            (-1, 0xFF)
        } else {
            return;
        };
        a.s16(0x26, x + dx);
        a.s8(8, dir);
        let y = a.gs16(0x28);
        if py - 0x20 > y {
            a.s16(0x28, y + 1);
        } else if py + 0x20 < y {
            a.s16(0x28, y - 1);
        }
    }

    fn b_jumper(&self, a: &mut Actor) -> Option<()> {
        if a.g8(0x10) > a.g8(0x0F) {
            a.s8(0x10, 0);
            if a.g8(0x1A) == 1 {
                a.s8(0x1A, 0);
                a.s8(8, -a.g8(0x16));
                a.s8(0x19, 0);
            }
        }
        a.s8(0x19, a.g8(0x19) + 1);
        if (a.g8(0x19) & 3) == 0 {
            a.s8(8, a.g8(8) + 1);
        }
        if s8v(a.g8(8)) > 5 {
            a.s8(8, 5);
        }
        let y = s16v(a.g16(0x28) + s8v(a.g8(8)));
        a.s16(0x28, y);
        let home = a.g16(0x24);
        if y >= home {
            a.s16(0x28, home);
            let r = a.g8(0x17);
            if r > 0 {
                a.s8(0x17, r - 1);
            } else {
                a.s8(0x17, self.tb(a.g8(0x14) * 32 + 0x17)?);
                a.s8(0x1A, 1);
            }
        }
        Some(())
    }

    fn b_fall(&self, level: &mut Level, a: &mut Actor) {
        let mx = (self.sprite_w(a) >> 1) + a.gs16(0x26);
        let free = map_free(level, mx, a.gs16(0x28) + 2 + a.h);
        a.s8(0x16, free as i32);
        if free {
            let mut v = 1 + self.page();
            if v > 3 {
                v = 3;
            }
            a.s8(0x16, v);
            let y = s16v(a.g16(0x28) + v);
            a.s16(0x28, y);
            if !map_free(level, (self.sprite_w(a) >> 1) + a.gs16(0x26), y + 2 + a.h) {
                a.s8(0x16, 0);
            }
        } else {
            let (x, px) = (a.gs16(0x26), player_xy(level).0);
            a.s8(8, if x < px { 1 } else if x > px { 0xFF } else { 0 });
        }
    }

    fn b_climb(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) <= a.g8(0x0F) {
            return;
        }
        a.s8(0x10, 0);
        let x = a.gs16(0x26) + 4;
        if a.g8(8) == 0xFF {
            if map_free(level, x, a.gs16(0x28) - 1) && a.gs16(0x28) > 1 {
                a.s16(0x28, a.g16(0x28) - 1);
            } else {
                a.s8(8, 1);
            }
        } else if map_free(level, x, a.gs16(0x28) + a.h + 1) && s16v(a.g16(0x28) + a.h) < 0x7FF {
            a.s16(0x28, a.g16(0x28) + 1);
        } else {
            a.s8(8, 0xFF);
        }
    }

    fn b_vchaser(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x10) > a.g8(0x0F) {
            a.s8(0x10, 0);
            let (y, py, x3) = (a.gs16(0x28), player_xy(level).1, a.gs16(0x26) + 3);
            if y > py {
                if map_free(level, x3, y - 1) && a.gs16(0x28) > 1 {
                    a.s16(0x28, a.g16(0x28) - 1);
                }
            } else if y < py && map_free(level, x3, y + a.h + 1) && s16v(a.g16(0x28) + a.h) < 0x7FF {
                a.s16(0x28, a.g16(0x28) + 1);
            }
        }
        let v = if a.gs16(0x26) > player_xy(level).0 { 0xFF } else { 1 };
        a.s8(8, v);
    }

    fn b_floater(&self, level: &mut Level, a: &mut Actor) {
        let (x, px) = (a.gs16(0x26), player_xy(level).0);
        a.s8(8, if x < px { 1 } else if x > px { 0xFF } else { 0 });
        let y0 = a.gs16(0x28);
        let (wl, cy) = (water_y(level), cam_j1(level).1);
        if wl > cy && cy + 0xA7 > wl {
            let mut y = wl - a.h;
            if y > y0 {
                y = y0 + 1;
            } else if y < y0 {
                y = y0 - 1;
            }
            a.s16(0x28, y);
            if !map_free(level, a.gs16(0x26), y + a.h) {
                a.s16(0x28, y0);
            }
        } else {
            a.s16(0x28, a.g16(0x24) + 0x20 - a.h);
        }
    }

    fn b_chain(&self, a: &mut Actor) {
        let p = a.g8(0x16);
        if a.g8(0x10) > a.g8(0x0F) {
            a.s8(0x10, 0);
            a.s8(0x1B, a.g8(0x1B) + 1);
            if a.g8(0x1B) >= self.path_w(p, 0) {
                a.s8(0x1B, 2);
            }
        }
        // (the tail and body parts are drawing only)
        let (bx, by) = (a.gs16(0x22), a.gs16(0x24));
        let w = self.path_w(p, a.g8(0x1B) * 2);
        let ox = a.gs16(0x26);
        a.s16(0x26, s8v(w >> 8) + bx);
        a.s16(0x28, s8v(w) + by);
        if a.gs16(0x26) > ox {
            a.s8(8, 1);
        } else if a.gs16(0x26) < ox {
            a.s8(8, 0xFF);
        }
    }

    /// `platformAt(a, dx, ox, y)`
    fn platform_at(a: &mut Actor, mut dx: i32, ox: i32, y: i32) {
        if dx < 0 {
            a.s8(7, 3 - ((-dx) & 3));
            dx -= 4;
        } else {
            a.s8(7, dx & 3);
        }
        a.dphase = a.g8(7) - a.g8(0x1C);
        a.s8(0x1C, a.g8(7));
        let old = a.gs16(0x26);
        a.s16(0x26, ox + dx / 4);
        a.s16(0x28, y);
        a.s8(8, if a.gs16(0x26) > old { 1 } else { 0xFF });
        a.listed = true;
    }

    fn b_spin_chain(&self, a: &mut Actor, swing: bool) -> Option<()> {
        let mut ang = (self.template_speed(a)? + 1) * self.tick() + a.g8(0x1A) * 4;
        if swing {
            ang = self.sine_mul(0x100, ang)?;
        }
        let (ox, oy, mut r) = (a.gs16(0x22), a.gs16(0x24), a.g8(0x19));
        for _ in 1..=a.g8(0x18) {
            // (the links are drawing only)
            self.sine_mul(r, ang)?;
            self.cos_mul(r, ang)?;
            r += a.g8(0x19);
        }
        let (dx, dy) = (self.sine_mul(r, ang)?, self.cos_mul(r, ang)?);
        Self::platform_at(a, dx, ox, oy + dy);
        Some(())
    }

    fn b_orbit(&self, a: &mut Actor) -> Option<()> {
        let t = if self.template_speed(a)? < 0 { -self.tick() } else { self.tick() };
        let dx = self.sine_mul(a.g8(0x16), a.g8(0x18) * t + a.g8(0x1A) * 4)?;
        let dy = self.cos_mul(a.g8(0x17), a.g8(0x19) * t + a.g8(0x1B) * 4)?;
        let (ox, oy) = (a.gs16(0x22), a.gs16(0x24));
        Self::platform_at(a, dx, ox, oy + dy);
        Some(())
    }

    fn b_pendulum(&self, a: &mut Actor) -> Option<()> {
        let sw = self.sine_mul(0x100, (self.template_speed(a)? + 1) * self.tick() + a.g8(0x1A) * 4)?;
        let dx = self.sine_mul(a.g8(0x16), sw)?;
        let dy = self.cos_mul(a.g8(0x17), sw)?;
        let (ox, oy) = (a.gs16(0x22), a.gs16(0x24));
        Self::platform_at(a, dx, ox, oy + dy);
        Some(())
    }

    /// `bridgeSetup(a)`
    fn bridge_setup(&self, a: &mut Actor) -> Option<()> {
        let spr = self.anim(a.g8(5), 7)?;
        let h = if spr < self.anim_frame_count(128) { self.frame_size(128, spr).1 } else { 8 };
        let mut n = a.g8(0x16) - 1;
        if !(0..=0x1F).contains(&n) {
            n = 0x1F;
        }
        a.br.clear();
        a.br.extend_from_slice(&[spr, a.g8(0x18), h, a.gs16(0x26), a.gs16(0x28), 0, n]);
        let step = if n > 0 { 0x200 / n } else { 0 };
        let mut ang = 0;
        for _ in 0..=n {
            a.br.push(a.gs16(0x28));
            let v = a.gs16(0x28) + self.sine_mul(a.g8(0x17), ang)?;
            a.br.push(v);
            ang += step;
        }
        a.hidden = true;
        Some(())
    }

    fn b_bridge(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.br.is_empty() {
            self.bridge_setup(a)?;
        }
        let (sp, depth, x0, base, n) = (a.br[1], a.br[2], a.br[3], a.br[4], a.br[6]);
        let (px, py) = player_xy(level);
        let mut found = false;
        let mut x = x0;
        for k in 1..=n {
            let mut y = a.br[(7 + 2 * k) as usize];
            let feet = py + 0x1F;
            if px <= x && px + 8 > x && feet > y && feet <= depth + y && player_speed(level).1 >= 0.0 {
                a.br[5] = k;
                found = true;
                y += 1;
                if y > a.br[(8 + 2 * k) as usize] {
                    y = a.br[(8 + 2 * k) as usize];
                }
                a.br[(7 + 2 * k) as usize] = y;
                // JJ1 holds the player at plank y - 1Eh; here the bridge is also a platform (bridge_platform(),
                // top y + 1) and a player below its top is put on it (never down: the platform carries it,
                // and a step up onto the ledge must stay)
                if jjp(level).is_some_and(|p| p.base.pos.y > to_py((y + 1 - 0x1E) as f32)) {
                    set_player_pos(level, None, Some(to_py((y + 1 - 0x1E) as f32)));
                }
                break;
            }
            x += sp;
        }
        if self.page() != 0 && !found {
            let q = (7 + 2 * a.br[5]) as usize;
            if a.br[q] > base {
                a.br[q] -= 1;
            } else {
                a.br[5] = 0;
            }
        }
        let sag = a.br[5];
        if sag > 0 {
            let d = a.br[(7 + 2 * sag) as usize] - base;
            let mut step = 0x100 / sag;
            let mut ang = 0;
            for k in 0..sag {
                a.br[(7 + 2 * k) as usize] = base + self.sine_mul(d, ang)?;
                ang += step;
            }
            let span = n - sag + 1;
            step = 0x100 / span;
            for k in sag + 1..=n {
                a.br[(7 + 2 * k) as usize] = base - self.sine_mul(d, (k - n) * step)?;
            }
        }
        Some(())
    }

    fn b_falling_block(&self, level: &mut Level, a: &mut Actor) {
        let riding = a.g8(0x0A) == 6 && self.on && self.ride == a.id;
        let (px, x) = (player_xy(level).0, a.gs16(0x26));
        let under = px - 4 < x && px + 8 > x;
        if riding || under {
            let (t, d) = (a.g8(0x17), a.g8(0x16));
            if t < d {
                a.s8(0x17, t + 1);
            } else {
                if self.page() != 0 {
                    let v = (a.g8(0x18) + 1) & 0xFF;
                    a.s8(0x18, if v > 6 { 6 } else { v });
                }
                a.s16(0x28, a.gs16(0x28) + a.g8(0x18));
            }
        } else {
            a.s8(0x17, 0);
        }
    }

    fn b_swimmer(&self, level: &mut Level, a: &mut Actor) {
        if a.gs16(0x28) + a.h - 3 > self.water_line {
            a.hidden = false;
            self.b_patrol(level, a);
        } else {
            a.hidden = true;
        }
    }

    fn b_lurker(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.gs16(0x28) + a.h < self.water_line {
            a.s8(0x0E, 0);
            a.hidden = true;
            return Some(());
        }
        a.hidden = false;
        let (x, px) = (a.gs16(0x26), player_xy(level).0);
        a.s8(8, if x < px { 1 } else if x > px { 0xFF } else { 0 });
        a.s8(0x1B, a.g8(0x1B) + 1);
        let wait = self.tb(a.g8(0x14) * 32 + 0x0D)?;
        if wait < a.g8(0x1B) {
            a.s8(0x0E, if self.page() != 0 { a.g8(0x0D) + 2 } else { 0 });
            if a.g8(0x1B) > a.g8(0x16) + wait {
                a.s8(0x1B, 0);
            }
        } else {
            a.s8(0x0E, 0);
        }
        Some(())
    }

    /// `bSteer(a)` (behaviour 8)
    fn b_steer(&mut self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let t = (a.g8(0x0E) + 1) & 0xFF;
        a.s8(0x0E, if t > a.g8(0x0D) { 0 } else { t });
        let dir = s8v(a.g8(8));
        let fr = if dir < 0 { a.g8(5) } else { a.g8(6) };
        let (x, y) = (s8v(self.anim(fr, 0)?) + a.gs16(0x26), s8v(self.anim(fr, 1)?) + a.gs16(0x28));
        let d = self.aim(level, x, y, dir, a.g8(0x0C), a.g8(0x0E))?;
        a.s8(8, d);
        if a.g8(0x10) > a.g8(0x0F) {
            a.s8(0x10, 0);
            a.s16(0x26, a.g16(0x26) + s8v(a.g8(8)));
        }
        Some(())
    }

    // ---- bosses (class 8) and what they make

    /// `bossDies(a, obj)`
    fn boss_dies(a: &mut Actor, obj: &mut JjObj) {
        if a.dying {
            return;
        }
        a.dying = true;
        if a.die_timer <= 0 {
            a.die_timer = 0x7E;
        }
        obj.player_handling = handling::PARTICLE;
        obj.bullet_handling = handling::IGNORE_BULLET;
        obj.is_target = false;
    }

    /// `bossDying(a, obj)`
    fn boss_dying(&self, level: &mut Level, a: &mut Actor, obj: &mut JjObj) -> Option<()> {
        self.select_frame(a)?;
        if self.page() != 0 && a.die_timer > 0 {
            a.die_timer -= 1;
            if a.die_timer == 0 {
                self.sound(level, a.g8(0x15), obj.x_pos, obj.y_pos);
                // jjNxt(): the level ends (warp and fast default to false)
                level.begin_level_change(None, crate::level::exit_type::NORMAL, "");
            }
        }
        let w = self.sprite_w(a);
        if map_free(level, (w >> 1) + a.gs16(0x26), a.gs16(0x28) + a.h) {
            a.s16(0x28, a.g16(0x28) + self.page());
        }
        if scaled() {
            let f = self.place_frame(obj.cur_frame);
            (obj.x_pos, obj.y_pos) = s_place(f, a.gs16(0x26) * 4, a.gs16(0x28));
        } else {
            obj.x_pos = (a.gs16(0x26) * 4) as f32;
            obj.y_pos = a.gs16(0x28) as f32;
        }
        if ((self.tick() >> 2) & 1) == 0 {
            return Some(());
        }
        // jj1Shake(random(8) - 4), jj1Effect(..., random(w + 1), random(sh)): only the random numbers count
        Self::random(level, 8);
        let sh = if a.h < 8 { 8 } else { a.h };
        Self::random(level, w + 1);
        Self::random(level, sh);
        Some(())
    }

    fn b_blink_walker(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.g8(0x0E) == 0 {
            let t = a.g8(0x14) * 32;
            let four = a.g8(0x0C) == 4;
            a.s8(0x0C, if four { 9 } else { 4 });
            let k = if four { 0x1E } else { 0x18 };
            a.s8(0x1E, self.tb(t + k)?);
            a.s8(0x1F, self.tb(t + k + 1)?);
        }
        if a.g8(0x10) <= a.g8(0x0F) {
            return Some(());
        }
        a.s8(0x10, 0);
        let y = a.gs16(0x28) + 2 + (a.h >> 1);
        if a.g8(8) == 0xFF {
            if map_free(level, a.gs16(0x26) - 1, y) && a.gs16(0x26) > 1 {
                a.s16(0x26, a.g16(0x26) - 1);
            } else {
                a.s8(8, 1);
            }
        } else if map_free(level, self.sprite_w(a) + a.gs16(0x26), y) {
            a.s16(0x26, a.g16(0x26) + 1);
        } else {
            a.s8(8, 0xFF);
        }
        Some(())
    }

    fn b_roller(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let y = a.gs16(0x28);
        if s8v(a.g8(8)) < 0 {
            let fo = s8v(self.anim(a.g8(5), 0x1A + a.f)?);
            if map_free(level, a.gs16(0x26) - fo - 1, y) {
                a.s16(0x26, a.g16(0x26) - 1);
            } else {
                a.gone = true;
            }
        } else if map_free(level, self.spr_width(a.f) + a.gs16(0x26) + 1, y) {
            a.s16(0x26, a.g16(0x26) + 1);
        } else {
            a.gone = true;
        }
        if map_free(level, a.gs16(0x26), y + a.h + 4) {
            a.s16(0x28, y + 4);
            let fr = (if s8v(a.g8(8)) < 0 { a.g8(0x1E) } else { a.g8(0x1F) }) & 0x7F;
            let (x, f) = (a.gs16(0x26), a.g8(7));
            a.self_draw(fr, x, 0, y + 4, f);
        }
        Some(())
    }

    fn b_bouncer(&self, level: &mut Level, a: &mut Actor) {
        if a.g8(0x1B) == 0 {
            a.s8(0x1B, 1);
            a.s8(0x1A, 0xF8);
            a.s8(0x16, 0xF8);
        }
        if self.page() != 0 && s8v(a.g8(0x16)) < 8 {
            a.s8(0x16, a.g8(0x16) + 1);
        }
        let y = a.gs16(0x28) + s8v(a.g8(0x16));
        a.s16(0x28, y);
        if !map_free(level, a.gs16(0x26) + 4, y) {
            let v = (a.g8(0x1A) + 1) & 0xFF;
            a.s8(0x1A, v);
            a.s8(0x16, v);
            a.s8(0x19, 2);
        }
        let step = self.page() + 1;
        let (x, px) = if s8v(a.g8(8)) < 0 {
            let x = a.gs16(0x26) - step;
            (x, x)
        } else {
            let x = a.gs16(0x26) + step;
            (x, x + 6)
        };
        a.s16(0x26, x);
        if !map_free(level, px, a.gs16(0x28) - 0x14) {
            a.s8(0x18, 2);
            a.gone = true;
        }
        for k in 0x18..=0x19 {
            if a.g8(k) > 0 {
                a.s8(k, a.g8(k) - 1);
                Self::random(level, 0x11);
            }
        }
    }

    fn b_carried(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        match a.g8(0x1B) {
            0 => {
                a.s8(0x0A, 0);
                if (self.tick() & 3) == 0 {
                    a.s8(0x17, a.g8(0x17) + 1);
                }
                a.s16(0x28, a.g16(0x28) + a.g8(0x17));
                a.s8(7, 0);
                if !map_free(level, a.gs16(0x26) + 3, a.gs16(0x28) + a.h) {
                    a.s8(0x1B, 1);
                    a.s8(0x1A, 0);
                    a.s8(0x18, 4);
                }
            }
            1 => {
                a.s8(0x0A, 7);
                let t = (a.g8(0x1A) + 1) & 0xFF;
                a.s8(0x1A, t);
                if t < 0x3C {
                    a.s8(7, 0);
                } else if t < 0x78 {
                    a.s8(7, 1);
                } else if t < 0xB4 {
                    a.s8(7, 2);
                } else {
                    a.s8(0x1B, 2);
                    a.s8(0x1A, 0);
                }
            }
            2 => {
                a.s8(0x0A, 7);
                a.s8(0x1A, 1);
                for k in 0..=5 {
                    Self::random(level, 5);
                    Self::random(level, 0x14);
                    Self::random(level, 4);
                    Self::random(level, 0x10);
                    self.anim(a.g8(0x16), 7 + k)?;
                }
                a.s8(0x1B, 3);
            }
            3 => {
                a.s8(0x0A, 0);
                let y = a.gs16(0x28);
                if y < self.y48 {
                    a.s16(0x28, y + 1);
                } else if y > self.y48 {
                    a.s16(0x28, y - 1);
                }
                let x = a.gs16(0x26);
                a.s8(8, if x < self.x48 { 1 } else if x > self.x48 { 0xFF } else { 0 });
                if self.y48 + 0x40 > a.gs16(0x28) {
                    a.s16(0x26, x + s8v(a.g8(8)));
                }
                let n = if s8v(a.g8(8)) < 0 { 0x2A } else { 0x2B };
                let (x, y) = (a.gs16(0x26), a.gs16(0x28));
                a.self_draw(n, x, 0, y, self.tick() >> 2);
                let t = (a.g8(0x1A) + 1) & 0xFF;
                a.s8(0x1A, t);
                if t > 0x80 {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 4);
                }
            }
            4 => {
                let ang = (self.tick() * -8 + (a.id % 5) * 0xCD) & 0xFFFF;
                a.s16(0x26, self.x48 + 4 + self.sine_mul(0x10, ang)?);
                a.s16(0x28, self.y48 + 0x18 + self.cos_mul(0x2D, ang)?);
                let n = if self.dir48 == 0 {
                    if self.y48 + 0x18 > a.gs16(0x28) { 0x2B } else { 0x2A }
                } else if self.dir48 < 0 {
                    0x2A
                } else {
                    0x2B
                };
                let (x, y) = (a.gs16(0x26), a.gs16(0x28));
                a.self_draw(n, x, 0, y, self.tick() >> 2);
            }
            _ => {}
        }
        if a.g8(0x18) > 0 {
            a.s8(0x18, a.g8(0x18) - 1);
            Self::random(level, 0x0A);
        }
        Some(())
    }

    fn b_bubble(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.g8(0x16) == 0 {
            a.s16(0x22, a.g16(0x26) << 2);
            a.s8(0x16, 1);
        }
        let (q, y1) = (a.g16(0x22), a.gs16(0x28) - 1);
        if a.gs16(0x28) > 0 && map_free(level, q >> 2, y1) {
            a.s16(0x28, y1);
        } else if map_free(level, ((q - 1) & 0xFFFF) >> 2, y1) {
            a.s8(8, 0xFF);
            a.s16(0x22, q - 1);
            a.s16(0x28, y1);
        } else if map_free(level, ((q + 1) & 0xFFFF) >> 2, y1) {
            a.s8(8, 1);
            a.s16(0x22, q + 1);
            a.s16(0x28, y1);
        } else {
            a.gone = true;
        }
        let v = (a.g16(0x22) + self.sine_mul(8, ((a.id << 7) + (self.tick() << 4) + a.g16(0x28)) & 0xFFFF)?) & 0xFFFF;
        a.s16(0x26, v >> 2);
        if a.gs16(0x28) < self.water_line {
            a.gone = true;
        }
        let (n, y, f) = (Self::facing_anim(a), a.gs16(0x28), a.g8(7));
        a.self_draw(n, v >> 2, v & 3, y, f);
        Some(())
    }

    fn b_swoop_boss(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.g8(0x19) < 3 {
            a.s8(0x0E, 0);
            let mut t = a.g8(0x18);
            a.s8(8, if self.cos_mul(0x80, t * 4 + 0x100)? > 0 { 1 } else { 0xFF });
            let dx = self.sine_mul(0x50, t * 4 + 0x100)?;
            let dy = 0x14 - self.sine_mul(0x28, t * 8 + 0x300)?;
            t = (t + 1) & 0xFF;
            a.s8(0x18, t);
            if (t & 0x7F) == 0 {
                a.s8(0x19, a.g8(0x19) + 1);
            }
            a.s16(0x26, a.g16(0x22) + dx);
            a.s16(0x28, a.g16(0x24) + dy);
            return Some(());
        }
        if a.g8(0x19) == 3 {
            a.s8(0x18, 0);
            a.s8(0x19, 4);
        }
        let ph = a.g8(0x19);
        if a.g8(0x18) == 0 && (ph == 4 || ph == 5) {
            a.s8(0x1A, (player_xpx(level) + 0x10) >> 5);
        }
        if a.g8(0x18) == 0 && ph == 0x0A {
            a.s8(0x1A, (a.g16(0x22) + 0x50) >> 3);
        }
        if ph == 4 || ph == 5 || ph == 0x0A {
            a.s8(0x0E, 1);
            let old = a.gs16(0x26);
            if a.g8(0x18) < 0x80 {
                let t = a.g8(0x18);
                let mut x = a.g16(0x26);
                let d = s16v((x - (a.g8(0x1A) << 3)) * t) / 0x80;
                x = s16v(x - d);
                a.s16(0x26, x);
                let mut ahead = 0;
                if x < old {
                    a.s8(8, 0xFF);
                } else {
                    if x > old {
                        a.s8(8, 1);
                    }
                    ahead = 0x0E;
                }
                let px = a.gs16(0x26) + ahead;
                if map_free(level, px, a.gs16(0x28) + 0x14) || map_free(level, px, a.gs16(0x28) + 0x28) {
                    a.s8(0x18, a.g8(0x18) + 1);
                } else {
                    a.s8(0x18, 0x80);
                }
            }
            if a.g8(0x18) > 0x7F {
                a.s8(0x18, 0);
                let mut p = a.g8(0x19) + 1;
                if p > 0x0A {
                    p = 0;
                }
                a.s8(0x19, p);
                if p == 6 {
                    a.s8(0x0E, a.g8(0x0D) - 1);
                }
            }
        } else {
            a.s8(8, if player_xy(level).0 < a.gs16(0x26) { 0xFF } else { 1 });
            if a.g8(0x0E) == 0 {
                a.s8(0x19, a.g8(0x19) + 1);
            }
        }
        Some(())
    }

    /// `jj1TileIs(x, y, t)`
    fn tile_is(level: &Level, x: i32, y: i32, t: i32) -> bool {
        if scaled() {
            // scaled: the cell's JJ1 tile as kept here (edited) or as the level started
            let key = (x & 0xFF) << 6 | (y & 0x3F);
            return SCALE.with(|c| {
                let c = c.borrow();
                if let Some(&v) = c.cell_tile.get(key as usize).filter(|&&v| v >= 0) {
                    return v == t;
                }
                c.tiles.chunks_exact(2).find(|p| p[0] == key).is_some_and(|p| p[1] == t)
            });
        }
        let tm = &level.tile_map;
        tm.get_tile(tm.map_jj2_layer(4), x, y) as i32 == t + 1
    }

    /// `jj1SetCell(x, y, t)`: `jjTileSet(4, x, y, t + 1)`
    fn set_cell(level: &mut Level, x: i32, y: i32, t: i32) {
        if scaled() {
            let key = ((x & 0xFF) << 6 | (y & 0x3F)) as usize;
            SCALE.with(|c| {
                let mut c = c.borrow_mut();
                if c.cell_tile.is_empty() {
                    c.cell_tile = vec![-1; 256 * 64];
                }
                if c.edited.is_empty() {
                    c.edited = vec![false; 256 * 64];
                }
                c.cell_tile[key] = t;
                c.edited[key] = true;
            });
            // redraw the scaled cells that show it (JJ1_SCALE_EDITS)
            let sets: Vec<(i32, i32, i32)> = SCALE.with(|c| {
                let c = c.borrow();
                let (e, mut out, mut i) = (&c.edits, Vec::new(), 0usize);
                while i + 2 < e.len() {
                    let k = e[i + 2] as usize;
                    let (mut mask, mut hit) = (0usize, false);
                    for j in 0..k {
                        let cell = e[i + 3 + j];
                        hit |= cell as usize == key;
                        if c.edited.get(cell as usize).copied().unwrap_or(false) {
                            mask |= 1 << j;
                        }
                    }
                    if hit {
                        out.push((e[i], e[i + 1], e[i + 3 + k + mask]));
                    }
                    i += 3 + k + (1 << k);
                }
                out
            });
            let tm = &mut level.tile_map;
            let layer = tm.map_jj2_layer(4);
            for (x, y, v) in sets {
                tm.set_tile(layer, x, y, v as u16);
            }
            return;
        }
        let tm = &mut level.tile_map;
        let layer = tm.map_jj2_layer(4);
        tm.set_tile(layer, x, y, (t + 1) as u16);
    }

    /// `jj1ShotStep()`: a destructible JJ1 cell broken in one scaled cell breaks in all
    fn shot_step(level: &mut Level) {
        if !scaled() || SCALE.with(|c| c.borrow().shot.is_empty()) {
            return;
        }
        let layer = level.tile_map.map_jj2_layer(4);
        let built = SCALE.with(|c| !c.borrow().shot_cells.is_empty());
        if !built {
            let cells: Vec<i32> = SCALE.with(|c| {
                let c = c.borrow();
                let (e, mut out, mut i) = (&c.edits, Vec::new(), 0usize);
                while i + 2 < e.len() {
                    let k = e[i + 2] as usize;
                    if (0..k).any(|j| shot_tile(&c.shot, e[i + 3 + j]) >= 0) {
                        out.push(i as i32);
                        out.push(level.tile_map.get_tile(layer, e[i], e[i + 1]) as i32);
                    }
                    i += 3 + k + (1 << k);
                }
                if out.is_empty() {
                    out.push(-1);
                }
                out
            });
            SCALE.with(|c| c.borrow_mut().shot_cells = cells);
        }
        SCALE.with(|c| {
            let mut c = c.borrow_mut();
            if c.edited.is_empty() {
                c.edited = vec![false; 256 * 64];
            }
        });
        let n = SCALE.with(|c| c.borrow().shot_cells.len());
        let mut ci = 0;
        while ci + 1 < n {
            // the keys to break (true) or take back (false), in the script's order
            let ops: Vec<(i32, bool)> = SCALE.with(|c| {
                let c = c.borrow();
                let e = &c.edits;
                let i = c.shot_cells[ci] as usize;
                let k = e[i + 2] as usize;
                let t = level.tile_map.get_tile(layer, e[i], e[i + 1]) as i32;
                let (mut cur, mut shot) = (0usize, 0usize);
                for j in 0..k {
                    let key = e[i + 3 + j];
                    if c.edited[key as usize] {
                        cur |= 1 << j;
                    }
                    if shot_tile(&c.shot, key) >= 0 {
                        shot |= 1 << j;
                    }
                }
                let mut ops = Vec::new();
                if t == e[i + 3 + k + cur] {
                    return ops;
                }
                let mut m: i64 = -1;
                if t == c.shot_cells[ci + 1] {
                    m = (cur & !shot) as i64;
                }
                let mut j = 0;
                while m < 0 && j < 1 << k {
                    if e[i + 3 + k + j] == t {
                        m = j as i64;
                    }
                    j += 1;
                }
                if m < 0 {
                    m = (cur | shot) as i64;
                }
                let m = m as usize;
                for j in 0..k {
                    if shot >> j & 1 == 0 {
                        continue;
                    }
                    let key = e[i + 3 + j];
                    if m >> j & 1 != 0 && cur >> j & 1 == 0 {
                        ops.push((key, true));
                    } else if m >> j & 1 == 0 && cur >> j & 1 != 0 {
                        ops.push((key, false));
                    }
                }
                ops
            });
            for (key, brk) in ops {
                if brk {
                    let t = SCALE.with(|c| shot_tile(&c.borrow().shot, key));
                    Self::set_cell(level, key >> 6, key & 0x3F, t);
                } else {
                    SCALE.with(|c| {
                        let mut c = c.borrow_mut();
                        c.edited[key as usize] = false;
                        if !c.cell_tile.is_empty() {
                            c.cell_tile[key as usize] = -1;
                        }
                    });
                }
            }
            ci += 2;
        }
    }

    /// `jj1MeleeStep(p)`: a buttstomp, sugar rush or special move breaks the destructible cells the player touches
    fn melee_step(level: &mut Level) {
        if SCALE.with(|c| c.borrow().shot.is_empty()) || !melee(level) {
            return;
        }
        let (px, py) = player_pos(level);
        let sy = jjp(level).map_or(0.0, |p| p.base.speed.y);
        let (mut x0, x1, mut y0) = (px as i32 - 12, px as i32 + 12, py as i32 - 20);
        let y1 = py as i32 + if sy > 0.0 { 22 + sy as i32 } else { 19 };
        x0 = x0.max(0);
        y0 = y0.max(0);
        if x1 < 0 || y1 < 0 {
            return;
        }
        let layer = level.tile_map.map_jj2_layer(4);
        for ty in y0 >> 5..=y1 >> 5 {
            for tx in x0 >> 5..=x1 >> 5 {
                let (cx, cy) = (s_cell(tx), s_cell(ty));
                let key = (cx & 0xFF) << 6 | (cy & 0x3F);
                let t = SCALE.with(|c| shot_tile(&c.borrow().shot, key));
                if t < 0 {
                    continue;
                }
                let done = if scaled() {
                    SCALE.with(|c| c.borrow().edited.get(key as usize).copied().unwrap_or(false))
                } else {
                    level.tile_map.get_tile(layer, cx, cy) as i32 == t + 1
                };
                if done {
                    continue;
                }
                Self::set_cell(level, cx, cy, t);
            }
        }
    }

    fn b_stomp_boss(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let half = s8v(self.tb(a.g8(0x14) * 32 + 9)?) / 2;
        if s8v(a.g8(9)) > half {
            let dx = self.cos_mul(a.g8(0x16), a.g8(0x18) * 4)?;
            let dy = self.sine_mul(a.g8(0x17), a.g8(0x18) * 8)?;
            let k = (a.g8(0x18) + 1) & 0xFF;
            a.s8(0x18, k);
            a.s16(0x26, a.g16(0x22) + dx);
            a.s16(0x28, a.g16(0x24) + dy);
            a.s8(8, if k < 0x80 { 0xFF } else { 1 });
            return Some(());
        }
        if (a.g8(0x1C) & 0x7F) != a.g8(5) {
            let left = s8v(a.g8(8)) < 0;
            let k = if left { a.g8(5) } else { a.g8(6) };
            self.anim(k, 3)?;
            self.anim(k, 4)?;
            self.anim(k, 2)?;
            let (l, r) = (a.g8(0x1C) & 0x7F, a.g8(0x1D) & 0x7F);
            a.s8(5, l);
            a.s8(0x1E, l);
            a.s8(6, r);
            a.s8(0x1F, r);
        }
        let mut off = if s8v(a.g8(8)) < 0 { 7 } else { 0x0D };
        if a.g8(0x1B) == 0 {
            if a.g8(8) == 0xFF {
                let x = a.gs16(0x26) - 1;
                a.s16(0x26, x);
                if !map_free(level, x, a.gs16(0x28) + 0x0A) {
                    a.s8(8, 1);
                }
            } else {
                let x = a.gs16(0x26) + 1;
                a.s16(0x26, x);
                if !map_free(level, self.sprite_w(a) + x, a.gs16(0x28) + 0x0A) {
                    a.s8(8, 0xFF);
                }
            }
            a.s8(0x0E, 0);
            a.s16(0x28, a.g16(0x28) + s8v(a.g8(0x1A)));
            if (self.tick() & 3) == 0 && s8v(a.g8(0x1A)) < 7 {
                a.s8(0x1A, a.g8(0x1A) + 1);
            }
            if a.gs16(0x28) >= 0x1A2 {
                off = if s8v(a.g8(8)) < 0 { 7 } else { 0x0D };
                if !Self::tile_is(level, (a.gs16(0x26) + off) >> 3, 0x0E, 5) {
                    a.s8(0x1B, 1);
                }
                a.s8(0x1A, 0xF9);
            }
            return Some(());
        }
        let n = (a.g8(0x1B) + 1) & 0xFF;
        a.s8(0x1B, n);
        a.s8(0x0E, 0);
        if n > 0x14 {
            let col = a.gs16(0x26) + off;
            Self::set_cell(level, ((col as u32) >> 3) as i32, 0x0E, 5);
            // the debris (drawing only) still draws its random numbers
            for _ in 0..8 {
                Self::random(level, 5);
                Self::random(level, 0x14);
                Self::random(level, 4);
                Self::random(level, 0x10);
            }
            a.s8(0x1B, 0);
            a.s16(0x28, a.g16(0x28) - 8);
        } else {
            let v = if ((self.tick() & 3) >> 1) == 0 { a.g16(0x28) - 1 } else { a.g16(0x28) + 1 };
            a.s16(0x28, v);
        }
        Some(())
    }

    /// `bossFloor(a)`
    fn boss_floor(&self, a: &Actor) -> Option<i32> {
        Some(a.g16(0x24) + 0x20 - s8v(self.ab(0x45)?))
    }

    fn b_leap_boss(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let mut an = 0;
        a.s8(0x12, 0);
        match a.g8(0x1B) {
            0 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x1A, 1);
                    a.s16(0x26, a.g16(0x22));
                    a.s16(0x28, self.boss_floor(a)?);
                    a.s8(8, if player_xy(level).0 < a.gs16(0x26) { 0xFF } else { 1 });
                }
                if s8v(a.g8(8)) < 0 {
                    let x = a.gs16(0x26) - 1;
                    a.s16(0x26, x);
                    an = a.g8(5);
                    if x < 0x18 {
                        a.s8(0x1A, 0);
                        a.s8(0x1B, 1);
                    }
                } else {
                    let x = a.gs16(0x26) + 1;
                    a.s16(0x26, x);
                    an = a.g8(6);
                    if !map_free(level, x + 0x14, a.gs16(0x24)) {
                        a.s8(0x1A, 0);
                        a.s8(0x1B, 1);
                    }
                }
                if (self.tick() & 3) == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
            }
            1 => {
                let c = (player_xy(level).0 >> 3) & 0xFF;
                a.s8(0x19, c);
                a.s8(8, if c < (a.g16(0x26) >> 3) { 0xFF } else { 1 });
                a.s8(0x1B, 3);
            }
            2 => {
                let h = a.g16(0x22);
                if a.g8(0x1A) == 0 {
                    a.s8(0x1A, 1);
                    a.s16(0x28, self.boss_floor(a)?);
                    a.s8(8, if h < a.gs16(0x26) { 0xFF } else { 1 });
                }
                if h < a.gs16(0x26) {
                    a.s8(8, 0xFF);
                    a.s16(0x26, a.g16(0x26) - 1);
                    an = a.g8(5);
                } else if h > a.gs16(0x26) {
                    a.s8(8, 1);
                    a.s16(0x26, a.g16(0x26) + 1);
                    an = a.g8(6);
                } else {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 0);
                }
                if (self.tick() & 3) == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
            }
            3 => {
                a.s8(0x0E, 0);
                let (f, x) = (s8v(a.g8(8)), a.gs16(0x26));
                if f < 0 {
                    if x > 0x18 {
                        a.s16(0x26, x - 1);
                    }
                    an = a.g8(5);
                } else if f > 0 {
                    if x < 0x80 {
                        a.s16(0x26, x + 1);
                    }
                    an = a.g8(6);
                }
                let k = (a.g8(0x1A) + 1) & 0xFF;
                a.s8(0x1A, k);
                a.s16(0x28, self.boss_floor(a)? - self.sine_mul(0x78, k << 3)?);
                if k == 0x3E {
                    a.s8(0x18, 5);
                }
                if k > 0x3F {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 2);
                }
                if (self.tick() & 0x0F) == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
            }
            _ => {}
        }
        if a.g8(0x18) > 0 {
            a.s8(0x18, a.g8(0x18) - 1);
            Self::random(level, 0x14);
        }
        let (x, y, f) = (a.gs16(0x26), a.gs16(0x28), a.g8(7));
        a.self_draw(an, x, 0, y, f);
        Some(())
    }

    /// `stateAfter200(a, st)`
    fn state_after_200(a: &mut Actor, st: i32) {
        let v = (a.g8(0x1A) + 1) & 0xFF;
        a.s8(0x1A, v);
        if v > 0xC8 {
            a.s8(0x1A, 0);
            a.s8(0x1B, st);
        }
    }

    /// `jj1Pull(to)`
    fn pull(level: &mut Level, to: i32) {
        let x = player_pos(level).0;
        if to < 0 {
            set_player_pos(level, Some(x - s_len(1.0)), None);
        } else if to > 0 {
            set_player_pos(level, Some(x + s_len(1.0)), None);
        }
    }

    fn b_pull_boss(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let mut an = 0;
        a.s8(0x12, 0);
        match a.g8(0x1B) {
            0 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x1A, 1);
                    a.s16(0x26, a.g16(0x22));
                    a.s16(0x28, self.boss_floor(a)?);
                    a.s8(8, 0xFF);
                }
                a.s16(0x26, a.g16(0x26) - 1);
                if self.tick() % 5 == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
                an = 1;
                if a.gs16(0x26) < 0x28 {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 1);
                }
            }
            1 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x19, 0xF7);
                    a.s8(8, 0xFF);
                }
                if a.g8(8) == 0xFF {
                    a.s16(0x28, a.g16(0x28) + s8v(a.g8(0x19)));
                    if a.gs16(0x26) > 0 {
                        a.s16(0x26, a.g16(0x26) - 1);
                    }
                    if (a.g8(0x1A) & 3) == 0 {
                        a.s8(0x19, a.g8(0x19) + 1);
                    }
                    an = 0x0C;
                    a.s8(7, if s8v(a.g8(0x19)) < 0 { 0 } else { 1 });
                }
                let landed = a.g16(0x26) == 0 && !map_free(level, 0, s8v(self.ab(0x305)?) + a.gs16(0x28));
                if landed {
                    if a.g8(8) == 0xFF {
                        a.s8(0x18, 5);
                    }
                    a.s8(8, 1);
                    an = 4;
                    a.s8(7, 0);
                } else {
                    a.s8(0x0E, 0);
                }
                Self::state_after_200(a, 2);
            }
            2 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x19, 0xFD);
                }
                a.s8(0x0E, 0);
                a.s16(0x28, a.g16(0x28) + s8v(a.g8(0x19)));
                if a.gs16(0x26) < 0x50 {
                    a.s16(0x26, a.g16(0x26) + 1);
                }
                if (a.g8(0x1A) & 3) == 0 {
                    a.s8(0x19, a.g8(0x19) + 1);
                }
                if s8v(a.g8(0x19)) < 0 {
                    an = 0x0C;
                    a.s8(7, 0);
                } else {
                    an = 0x0D;
                    a.s8(7, 1);
                }
                if a.gs16(0x28) > ((a.g16(0x24) - 0x64) & 0xFFFF) && !map_free(level, a.gs16(0x26), s8v(self.ab(0x345)?) + a.gs16(0x28)) {
                    a.s8(0x1A, 0xC8);
                    a.s8(0x18, 4);
                }
                Self::state_after_200(a, 3);
            }
            3 => {
                if a.g8(0x1A) < 4 {
                    Self::random(level, 0x14);
                }
                a.s16(0x28, self.boss_floor(a)?);
                let (px, py) = player_xy(level);
                let deep = py > ((a.g16(0x24) - 0x20) & 0xFFFF);
                if a.gs16(0x26) + 8 < px {
                    a.s8(8, 1);
                    an = 0x11;
                    a.s8(7, 0);
                    if deep {
                        Self::pull(level, -2);
                    }
                } else {
                    a.s8(8, 0xFF);
                    an = 0x10;
                    a.s8(7, 0);
                    if deep && px < a.gs16(0x26) {
                        Self::pull(level, 2);
                    }
                }
                Self::state_after_200(a, 4);
            }
            4 => {
                if a.g8(0x1A) == 0 {
                    a.s8(8, 1);
                }
                a.s16(0x26, a.g16(0x26) + 1);
                if self.tick() % 5 == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
                an = 2;
                if a.gs16(0x26) >= a.g16(0x22) {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 0);
                }
            }
            _ => {}
        }
        if a.g8(0x18) > 0 {
            a.s8(0x18, a.g8(0x18) - 1);
            Self::random(level, 0x14);
        }
        let (x, y, f) = (a.gs16(0x26), a.gs16(0x28), a.g8(7));
        a.self_draw(an, x, 0, y, f);
        Some(())
    }

    fn b_carry_boss(&mut self, level: &mut Level, a: &mut Actor) -> Option<()> {
        let (mut an, mut carry) = (0, 0);
        a.s8(0x0E, 0);
        a.s8(0x12, 0);
        let h = a.g16(0x22);
        match a.g8(0x1B) {
            0 => {
                self.left48 = 5;
                a.s8(0x1B, 1);
            }
            1 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x1A, 1);
                    let mut t = player_xy(level).0;
                    let (lo, hi) = ((h - 0x10) & 0xFFFF, (h + 0x20) & 0xFFFF);
                    if t > lo && t < h {
                        t = lo;
                    } else if t < hi && t >= h {
                        t = hi;
                    }
                    self.target48 = t & 0xFFFF;
                    a.s16(0x26, h);
                    a.s16(0x28, a.g16(0x24) + 0x20 - s8v(self.anim(1, 5)?));
                    a.s8(8, 0xFF);
                }
                let (x, tt) = (a.gs16(0x26), s16v(self.target48));
                if x > tt {
                    a.s16(0x26, x - 1);
                    a.s8(8, 0xFF);
                    an = a.g8(5);
                    carry = a.g8(0x1E);
                } else if x < tt {
                    a.s16(0x26, x + 1);
                    a.s8(8, 1);
                    an = a.g8(6);
                    carry = a.g8(0x1F);
                }
                if carry != 0 && a.g8(0x16) < 5 {
                    let x = s8v(self.anim(an, 0)?) + a.gs16(0x26);
                    let y = s8v(self.anim(an, 1)?) + a.gs16(0x28);
                    let f = a.g8(0x19);
                    a.self_draw(carry, x, 0, y, f);
                }
                if a.g16(0x26) == self.target48 {
                    a.s8(0x1B, 2);
                    a.s8(0x1A, 0);
                }
                if self.tick() % 5 == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
            }
            2 => {
                if a.g8(0x16) < 5 {
                    self.left48 -= 1;
                    a.s8(0x16, a.g8(0x16) + 1);
                    let x = s8v(self.anim(0, 0)?) + a.gs16(0x26);
                    let y = a.gs16(0x28) + 0x14 + s8v(self.anim(0, 1)?);
                    let b8 = a.g8(2);
                    self.spawn_actor(level, 4, x, y, b8, 0, 0, None, false)?;
                    a.s8(0x1B, 3);
                    a.s8(8, 0);
                } else {
                    a.s8(0x1B, 5);
                }
            }
            3 => {
                let x = a.gs16(0x26);
                if x > h {
                    a.s8(8, 0xFF);
                    a.s16(0x26, x - 1);
                    an = a.g8(5);
                } else if x < h {
                    a.s8(8, 1);
                    a.s16(0x26, x + 1);
                    an = a.g8(6);
                }
                if self.tick() % 5 == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
                if a.gs16(0x26) == h {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 4);
                }
            }
            4 => {
                a.s8(7, 1);
                an = a.g8(5);
                let v = (a.g8(0x1A) + 1) & 0xFF;
                a.s8(0x1A, v);
                if v > 0xC8 {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 1);
                }
            }
            5 => {
                if s8v(a.g8(8)) < 0 {
                    a.s8(8, 0xFF);
                    a.s16(0x26, a.g16(0x26) - 1);
                    an = a.g8(5);
                    if a.gs16(0x26) < 0x18 {
                        a.s8(8, 1);
                    }
                } else if a.g8(8) == 1 {
                    a.s16(0x26, a.g16(0x26) + 1);
                    an = a.g8(6);
                    if a.gs16(0x26) > ((h + 0x10) & 0xFFFF) {
                        a.s8(8, 0xFF);
                    }
                }
                if self.tick() % 5 == 0 {
                    a.s8(7, a.g8(7) + 1);
                }
            }
            _ => {}
        }
        if self.left48 > 0 {
            self.hit_guard = true;
        }
        if a.g8(0x18) > 0 {
            a.s8(0x18, a.g8(0x18) - 1);
            Self::random(level, 0x14);
        }
        self.x48 = a.gs16(0x26);
        self.y48 = a.gs16(0x28);
        self.dir48 = s8v(a.g8(8));
        // the body first: it is the collision frame
        let carried = std::mem::take(&mut a.draws);
        let (x, y, f) = (a.gs16(0x26), a.gs16(0x28), a.g8(7));
        a.self_draw(an, x, 0, y, f);
        a.draws.extend_from_slice(&carried);
        Some(())
    }

    /// `gunShoot(a, right)`
    fn gun_shoot(&mut self, level: &mut Level, a: &mut Actor, right: bool) -> Option<i32> {
        let n = (a.g8(0x19) - 1) & 0xFF;
        a.s8(0x19, n);
        a.tmpl7 = if n == 0 { 4 } else { self.tick() & 1 };
        if (self.tick() & 7) == 0 {
            let (x, y) = (a.gs16(0x26), a.gs16(0x28));
            let w = a.g8(0x0C);
            if right {
                self.fire(level, x + 6, y + 0x16, 1, w)?;
            } else {
                self.fire(level, x, y + 0x16, -1, w)?;
            }
        }
        Some(if right { 0x7F } else { 0x7E })
    }

    /// `gunStand(a, idle, burst, f16, v, sa, sb)`
    #[allow(clippy::too_many_arguments)]
    fn gun_stand(&self, a: &mut Actor, idle: i32, burst: i32, f16: bool, v: i32, sa: i32, sb: i32) -> i32 {
        let mut an = idle;
        if (self.tick() & 3) == 0 {
            a.tmpl7 += 1;
        }
        if a.g8(0x19) == 0 && a.tmpl7 == 3 {
            a.s8(0x19, 0x20);
            an = burst;
            a.tmpl7 = 0;
        }
        if a.tmpl7 == 6 {
            let flag = if f16 { a.t16 } else { a.t17 };
            let mut nf = v;
            if flag == v {
                a.s8(0x1B, sa);
                nf = v ^ 1;
            } else {
                a.s8(0x1B, sb);
            }
            if f16 {
                a.t16 = nf;
            } else {
                a.t17 = nf;
            }
            a.s8(0x1A, 0);
            a.tmpl7 = 5;
        }
        an
    }

    /// `gunOnce(a, k, nx)`
    fn gun_once(&self, a: &mut Actor, k: i32, nx: i32) -> Option<i32> {
        if (self.tick() & 3) == 0 {
            a.tmpl7 += 1;
        }
        if self.anim(k, 6)? == a.tmpl7 {
            a.s8(0x1A, 0);
            a.s8(0x1B, nx);
            a.tmpl7 -= 1;
        }
        Some(k)
    }

    fn first_step(a: &mut Actor) -> bool {
        if a.g8(0x1A) != 0 {
            return false;
        }
        a.s8(0x1A, 1);
        true
    }

    fn b_gun_boss(&mut self, level: &mut Level, a: &mut Actor) -> Option<()> {
        a.s8(0x0E, 0);
        a.s8(0x12, 0);
        let t = a.g8(0x14) * 32;
        if a.t16 < 0 {
            a.tmpl7 = self.tb(t + 7)?;
            a.t16 = self.tb(t + 0x16)?;
            a.t17 = self.tb(t + 0x17)?;
        }
        let mut an = 0;
        let hard = level.difficulty > 1;
        match a.g8(0x1B) {
            0 => {
                if Self::first_step(a) {
                    a.s16(0x26, a.g16(0x22));
                    a.s16(0x28, a.g16(0x24) + 0x20 - 0x2C);
                    a.tmpl7 = 0;
                    a.s8(8, 0xFF);
                }
                if a.g8(0x19) > 0 {
                    let right = hard && player_xy(level).0 > a.gs16(0x26);
                    an = self.gun_shoot(level, a, right)?;
                } else {
                    an = self.gun_stand(a, 5, 0x7E, false, 1, 1, 3);
                }
            }
            1 | 5 => {
                if Self::first_step(a) {
                    a.tmpl7 = 0;
                }
                let nx = if a.g8(0x1B) == 1 { 2 } else { 6 };
                an = self.gun_once(a, 3, nx)?;
            }
            2 => {
                if Self::first_step(a) {
                    a.tmpl7 = 0;
                    a.s16(0x26, 0x10);
                }
                an = self.gun_once(a, 4, 4)?;
            }
            3 => {
                an = 1;
                a.s16(0x26, a.g16(0x26) - 1);
                if (self.tick() & 3) == 0 {
                    a.tmpl7 += 1;
                }
                if a.g16(0x26) == 0x10 {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 4);
                }
            }
            4 => {
                if Self::first_step(a) {
                    a.tmpl7 = 0;
                    a.s8(8, 1);
                }
                if a.g8(0x19) > 0 {
                    let right = !(hard && player_xy(level).0 < a.gs16(0x26));
                    an = self.gun_shoot(level, a, right)?;
                } else {
                    an = self.gun_stand(a, 6, 0x7F, true, 0, 5, 7);
                }
            }
            6 => {
                if Self::first_step(a) {
                    a.tmpl7 = 0;
                    a.s16(0x26, a.g16(0x22));
                }
                an = self.gun_once(a, 4, 0)?;
            }
            7 => {
                an = 2;
                a.s16(0x26, a.g16(0x26) + 1);
                if (self.tick() & 3) == 0 {
                    a.tmpl7 += 1;
                }
                if a.gs16(0x26) == a.g16(0x22) {
                    a.s8(0x1A, 0);
                    a.s8(0x1B, 0);
                }
            }
            _ => {}
        }
        a.tmpl7 &= 0xFF;
        let (x, y, f) = (a.gs16(0x26), a.gs16(0x28), a.tmpl7);
        a.self_draw(an, x, 0, y, f);
        Some(())
    }

    fn b_homing(&self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.g8(0x1B) == 0 {
            if s8v(a.g8(9)) > 1 {
                a.s8(9, 1);
            }
            let x4 = (a.g16(0x26) << 2) & 0xFFFF;
            a.s16(0x22, x4);
            let dx = s16v(player_xpx(level) - x4);
            let dy = s16v(player_xy(level).1 - a.g16(0x28));
            let (adx, ady) = (dx.abs(), dy.abs());
            let r = if dx > dy { adx + ady / 2 } else { ady + adx / 2 };
            let r = r + Self::random(level, 0x64);
            a.s16(0x24, r);
            let v = Self::random(level, 0x40) + 0xC0;
            a.s8(0x19, v);
            a.s8(0x1B, 1);
        }
        if a.parent.as_ref().is_none_or(|p| s8v(p.borrow().g8(9)) <= 0) {
            a.kill = true;
            return Some(());
        }
        let tx = player_xpx(level) - self.sine_mul(a.g16(0x24) >> 2, a.g8(0x19) << 3)?;
        let ty = player_xy(level).1 + 0x0A - self.cos_mul(a.g16(0x24) / 3, a.g8(0x19) << 2)?;
        let mut d = s16v(tx - a.g16(0x22));
        if d != 0 {
            let sg = if d < 0 { -1 } else { 1 };
            a.s8(8, sg);
            let x4 = a.g16(0x22);
            if level.difficulty <= 1 {
                a.s16(0x22, x4 + sg);
            } else {
                d = d.clamp(-2, 2);
                let free = map_free(level, ((x4 + 2 * sg) & 0xFFFF) >> 2, a.gs16(0x28));
                a.s16(0x22, x4 + if free { d } else { sg });
            }
        }
        let y = a.gs16(0x28);
        let dy = s16v(ty - y);
        if dy < 0 {
            a.s16(0x28, y - 1);
        } else if dy > 0 {
            a.s16(0x28, y + 1);
        }
        a.s8(0x19, a.g8(0x19) + 1);
        if a.g16(0x24) > 0xA0 {
            a.s16(0x24, a.g16(0x24) - 1);
        }
        let xq = a.g16(0x22);
        a.s16(0x26, xq >> 2);
        let (n, y, f) = (Self::facing_anim(a), a.gs16(0x28), a.g8(7));
        a.self_draw(n, xq >> 2, xq & 3, y, f);
        Some(())
    }

    /// `seaWobble(a)`
    fn sea_wobble(&self, a: &mut Actor) -> Option<()> {
        a.s8(0x18, self.sine_mul(0x14, self.tick())? + 0x3C);
        let y = a.gs16(0x28);
        if y + 0x22 > self.water_line {
            a.s16(0x28, y - 1);
        } else if y + 0x24 < self.water_line {
            a.s16(0x28, y + 1);
        }
        Some(())
    }

    /// `seaBody(a, fr)`
    fn sea_body(a: &mut Actor, fr: i32) {
        let q = a.g16(0x22) + 0x0B;
        let y = a.gs16(0x28) + 0x2E;
        a.self_draw(4, q >> 2, q & 3, y, fr);
    }

    fn b_sea_boss(&mut self, level: &mut Level, a: &mut Actor, me: &ARef) -> Option<()> {
        if a.g8(0x19) == 0 {
            let n = level.difficulty + 2;
            for k in 0..=n {
                let (x, y) = (a.gs16(0x26), a.gs16(0x28));
                self.spawn_actor(level, 0x74, x, y, 0, (k << 8) / (level.difficulty + 3), 0, Some(me.clone()), true)?;
            }
            a.bub = vec![0; 32 * 3];
            a.s16(0x22, a.g16(0x26) << 2);
            a.s16(0x24, 0);
            a.s8(0x19, 1);
        }
        let mut streams = Vec::new();
        match a.g8(0x1B) {
            0 => {
                a.s16(0x22, (a.g8(0x20) << 5) + self.sine_mul(0xA0, self.tick())?);
                self.sea_wobble(a)?;
                Self::sea_body(a, self.tick() / 12);
                let c = a.g16(0x24) + 1;
                a.s16(0x24, c);
                if c >= 0x100 {
                    a.s8(0x1B, 1);
                    a.s8(0x1A, 0);
                    a.s16(0x24, 0);
                }
            }
            1 => {
                if a.g8(0x1A) == 0 {
                    a.s8(0x1A, 1);
                    a.s8(0x17, 0xC0);
                    for k in 0..32 {
                        a.bub[k * 3] = (Self::random(level, 0x50) + ((k as i32) << 7)) & 0xFFFF;
                        a.bub[k * 3 + 1] = Self::random(level, 0x0C) + 0x0E;
                    }
                    for k in 0..32 {
                        a.bub[k * 3 + 2] = ((k as i32) << 1) - 100;
                    }
                }
                let rising = a.g16(0x24) < 0x384;
                let s17 = a.g8(0x17);
                if rising {
                    if s17 > 0x10 {
                        a.s8(0x17, s17 - 1);
                    }
                } else if s17 < 0xC0 {
                    a.s8(0x17, s17 + 1);
                }
                self.sea_wobble(a)?;
                let mut sp = a.g8(0x17) >> 4;
                Self::sea_body(a, if sp > 0 { self.tick() / sp } else { 0 });
                sp = 0x0E - sp;
                if rising && sp > 8 {
                    let (px, c) = (player_xpx(level), a.g16(0x22));
                    if px > c - 0x78 && px < c + 0x78 && player_xy(level).1 > self.water_line {
                        let x = player_pos(level).0;
                        if px < c {
                            set_player_pos(level, Some(x + s_len(1.0)), None);
                        } else if px > c {
                            set_player_pos(level, Some(x - s_len(1.0)), None);
                        }
                    }
                }
                a.bub_y = a.gs16(0x28) + 0x74;
                for k in 0..32 {
                    let mut h = a.bub[k * 3 + 2];
                    if rising {
                        a.bub[k * 3] = (a.bub[k * 3] - sp) & 0xFFFF;
                        h += 1;
                        if h > 0x3F {
                            h = 0;
                        }
                    } else if h < 0x3F {
                        a.bub[k * 3] = (a.bub[k * 3] - sp) & 0xFFFF;
                        h = (h + 1) & 0x3F;
                    } else {
                        continue;
                    }
                    a.bub[k * 3 + 2] = h;
                    streams.push((k, h));
                }
                let c = a.g16(0x24) + 1;
                a.s16(0x24, c);
                if c >= 0x400 {
                    a.s8(0x1B, 0);
                    a.s8(0x1A, 0);
                    a.s8(0x17, 8);
                    a.s16(0x24, 0);
                }
            }
            _ => {}
        }
        let x = a.g16(0x22) >> 2;
        a.s16(0x26, x);
        let (n, ph, y) = (a.g8(5), a.g16(0x22) & 3, a.gs16(0x28));
        a.self_draw(n, x, ph, y, self.tick() >> 3);
        for (k, h) in streams {
            // seaStream(a, k, h)
            let d = self.sine_mul(s16v(a.bub[k * 3 + 1] - (h >> 3)), a.bub[k * 3] << 1)?;
            let x = a.g16(0x22) + 0x13 + d;
            let y = a.bub_y - h;
            a.self_draw(2, x >> 2, x & 3, y, 0);
        }
        Some(())
    }

    fn b_sea_part(&mut self, level: &mut Level, a: &mut Actor) -> Option<()> {
        if a.g8(0x19) == 1 {
            let v = (a.g8(0x18) + self.page()) & 0xFF;
            a.s8(0x18, v);
            for _ in 0..v {
                if !map_free(level, a.gs16(0x26), a.gs16(0x28) + 0x0A) {
                    break;
                }
                a.s16(0x28, a.g16(0x28) + 1);
            }
            if Self::random(level, 0x0A) < 3 {
                let (x, y) = (a.gs16(0x26) + 2, a.gs16(0x28) - 0x14);
                self.spawn_actor(level, 0x12, x, y, 0, 0, 0, None, false)?;
            }
            let (n, x, ph, y) = (a.g8(5), a.gs16(0x26), a.g16(0x22) & 3, a.gs16(0x28));
            a.self_draw(n, x, ph, y, 0);
            return Some(());
        }
        let p = a.parent.clone();
        let beaten = p.as_ref().is_none_or(|p| {
            let p = p.borrow();
            p.dying || s8v(p.g8(9)) <= 0
        });
        if beaten {
            if s8v(a.g8(9)) > 0 {
                a.s8(9, 0);
                a.s8(0x0A, 7);
                a.s8(0x18, 0);
                a.s8(0x19, 1);
            }
            if p.is_none() {
                return Some(());
            }
        }
        let p = p.unwrap();
        let p = p.borrow();
        let f = p.g8(8);
        a.s8(8, f);
        let ang = (self.tick() * s8v(f) * (level.difficulty + 2) + (a.g8(0x16) << 2)) & 0xFFFF;
        let r = p.g8(0x18);
        let x4 = (p.g16(0x22) + 0x0E + self.sine_mul(r, ang)?) & 0xFFFF;
        let y = p.g16(0x28) + 0x0E + self.cos_mul(r, ang)?;
        a.s16(0x28, y);
        a.s16(0x26, x4 >> 2);
        let (n, y) = (a.g8(5), a.gs16(0x28));
        a.self_draw(n, x4 >> 2, x4 & 3, y, 0);
        a.s16(0x22, x4);
        Some(())
    }

    fn b_machine_boss(&mut self, level: &mut Level, a: &mut Actor, me: &ARef) -> Option<()> {
        if s8v(a.g8(9)) <= 0 {
            return Some(());
        }
        a.s8(0x0E, 0);
        a.s8(0x12, 0);
        let hp = s8v(a.g8(9));
        if a.g8(0x19) < hp {
            a.s8(0x19, a.g8(9));
        }
        let mx = a.g8(0x19);
        let (x, pose);
        if hp > (mx * 2) / 3 {
            (x, pose) = (0x80, 0x1D);
        } else if hp > mx / 3 {
            if Self::tile_is(level, 0x10, 7, 0xA3) {
                // (jj1AddDebris(): drawing only)
                Self::set_cell(level, 0x10, 7, 0xA0);
            }
            (x, pose) = (0x95, 0x1E);
        } else {
            if Self::tile_is(level, 0x12, 7, 0xA5) {
                Self::set_cell(level, 0x12, 7, 0xA2);
            }
            (x, pose) = (0x82, 0x1F);
        }
        a.s16(0x26, x);
        a.s16(0x28, 0xE0);
        a.s8(8, 0xFF);
        a.s8(5, pose);
        a.s8(7, 0);
        a.self_draw(pose, x, 0, 0xE0, 0);
        let f8 = (self.tick() & 0x3F) >> 3;
        a.self_draw(3, 0xA4, 0, 0xB0, f8);
        if f8 == 4 {
            // (this actor itself is borrowed: it is `a`)
            let found = self.actors.iter().flatten().any(|o| if Rc::ptr_eq(o, me) { a.g8(4) == 0x3D } else { o.borrow().g8(4) == 0x3D });
            if !found {
                for _ in 0..3 {
                    self.spawn_actor(level, 0x74, 0xA8, 0xBE, 0, 0, 0, Some(me.clone()), true)?;
                }
            }
        }
        if a.g8(0x18) == 0 {
            if (self.tick() & 0x3F) == 0 && Self::random(level, 4) == 0 {
                a.s8(0x18, 1);
            }
            a.self_draw(1, 0x88, 0, 0x83, 0);
        } else {
            let f = (a.g8(0x18) - 1) >> 3;
            a.self_draw(2, 0x88, 0, 0x83, f);
            let v = a.g8(0x18) + 1;
            a.s8(0x18, if v > 0x60 { 0 } else { v });
        }
        if a.g8(0x17) == 0 {
            if a.flash > 0 {
                a.s8(0x17, 1);
            }
            a.self_draw(4, 0x98, 0, 0x8C, self.tick() >> 3);
        } else {
            self.ab(0x11A)?;
            self.ab(0x12D)?;
            let v = a.g8(0x17) + 1;
            a.s8(0x17, if v > 0x0F { 0 } else { v });
        }
        Some(())
    }

    /// `behave(a)`
    fn behave_actor(&mut self, level: &mut Level, a: &mut Actor, me: &ARef) -> Option<()> {
        match a.g8(4) {
            0 => self.b_face_player(level, a),
            1 => Self::b_sink(a),
            2 => self.b_patrol(level, a),
            3 => self.b_chase(level, a, false),
            4 => self.b_walker(level, a, false),
            6 => self.path_step(level, a, 0x16, false),
            7 => self.b_chain(a),
            8 => self.b_steer(level, a)?,
            11 => self.b_fall(level, a),
            12 => self.b_walk(level, a),
            13 => self.b_climb(level, a),
            15 => self.b_vchaser(level, a),
            16 => self.b_fly_off(level, a),
            21 | 25 => a.front = true,
            20 => Self::b_counter(a),
            26 => Self::b_switch_frame(a),
            27 => self.b_floater(level, a),
            28 => self.b_bridge(level, a)?,
            29 => self.b_spin_chain(a, false)?,
            30 => self.b_spin_chain(a, true)?,
            31 => self.b_orbit(a)?,
            32 => self.b_pendulum(a)?,
            33 => self.b_sneaker(level, a),
            34 => self.b_jumper(a)?,
            35 => self.b_chase(level, a, true),
            36 => self.b_walker(level, a, true),
            39 => self.b_falling_block(level, a),
            41 => self.b_stomp_boss(level, a)?,
            44 => self.b_swoop_boss(level, a)?,
            46 => self.b_pull_boss(level, a)?,
            48 => self.b_carry_boss(level, a)?,
            49 => self.b_blink_walker(level, a)?,
            47 => self.b_roller(level, a)?,
            50 => self.b_bouncer(level, a),
            51 => self.b_carried(level, a)?,
            58 => self.b_bubble(level, a)?,
            52 => self.b_leap_boss(level, a)?,
            59 => self.b_gun_boss(level, a)?,
            61 => self.b_homing(level, a)?,
            62 => self.b_sea_boss(level, a, me)?,
            63 => self.b_sea_part(level, a)?,
            53 => self.b_swimmer(level, a),
            57 => self.b_lurker(level, a)?,
            _ => {}
        }
        Some(())
    }

    /// `step(a)`
    fn step(&mut self, level: &mut Level, a: &mut Actor, me: &ARef) -> Option<()> {
        a.draws.clear();
        a.self_drawn = false;
        if a.g8(4) == 0x3C {
            return self.b_machine_boss(level, a, me);
        }
        a.s8(0x10, a.g8(0x10) + 1);
        a.shooting = -1;
        if self.shoot_anim(level, a)? {
            return Some(());
        }
        a.s8(0x12, a.g8(0x12) + 1);
        if a.g8(0x12) > a.g8(0x11) {
            a.s8(0x12, 0);
            a.s8(7, a.g8(7) + 1);
        }
        if a.g8(4) == 0x1A {
            let n = self.anim(a.g8(0x16), 6)?;
            if n <= a.g8(7) {
                a.s8(5, a.g8(6));
                a.s8(7, 1);
                a.s8(0x17, 0);
            }
        }
        self.select_frame(a)?;
        self.behave_actor(level, a, me)
    }

    /// `draw(a, obj)`: only the frame it puts in `obj.curFrame` (the object's hitbox) counts
    fn draw(&self, a: &Actor, obj: &mut JjObj) -> Option<()> {
        let mut n = Self::facing_anim(a);
        let mut len = self.anim(n, 6)?;
        if a.shooting >= 0 {
            n = a.shooting;
            len = self.anim(n, 6)?;
        }
        if len > 0 {
            obj.cur_frame = custom_frame(n, if a.listed { 0 } else { a.g8(7) % len });
        }
        if a.self_drawn && a.draws.len() >= 5 {
            let dn = a.draws[0];
            let dl = self.anim(dn, 6)?;
            if dl > 0 {
                obj.cur_frame = custom_frame(dn, a.draws[4] % dl);
            }
        }
        Some(())
    }

    /// `jj1IceHit(obj)`: JJ2's ice froze a sign or crate (no damage): one hit, as JJ1 takes every bullet
    fn ice_hit(level: &mut Level, obj: &mut JjObj) {
        obj.freeze = 0;
        obj.state = obj.old_state;
        obj.just_hit = 5;
        if obj.energy <= 1 {
            obj.energy = 0;
            obj.state = st::KILL;
            let points = obj.points as i32;
            if let Some(p) = jjp(level) {
                p.add_score(points);
            }
        } else {
            obj.energy -= 1;
        }
    }

    /// `jj1Behavior(obj)`
    fn jj1_behavior(&mut self, level: &mut Level, obj: &mut JjObj, boss: &mut bool) -> Option<()> {
        let oid = obj.object_id as usize;
        if obj.state == st::DEACTIVATE {
            *self.actors.get_mut(oid)? = None;
            obj.remove = true;
            return Some(());
        }
        let cur = self.actors.get(oid)?.clone();
        if obj.state == st::KILL {
            if let Some(a) = cur.as_ref().filter(|a| a.borrow().g8(0x0A) == 8) {
                // class 8 (a boss): no hit points left starts its dying
                Self::boss_dies(&mut a.borrow_mut(), obj);
                obj.state = st::FLY;
            }
        }
        if obj.state == st::KILL {
            if let Some(c) = cur.as_ref().filter(|a| a.borrow().g8(4) == 7 && a.borrow().g8(0x17) > 0) {
                // seg9:1442: a chain (behaviour 7) with body parts left loses one instead (the falling part
                // is drawing only) and gets the template's hit points back
                let mut c = c.borrow_mut();
                let hp = self.tb(c.g8(0x14) * 32 + 9).unwrap_or(0);
                let n = c.g8(0x17) - 1;
                c.s8(0x17, n);
                c.s8(9, hp);
                obj.energy = s8v(c.g8(9)) as i8;
                obj.state = st::FLY;
            }
        }
        if obj.state == st::FREEZE && cur.as_ref().is_some_and(|a| any_shot(a.borrow().g8(0x0A))) {
            Self::ice_hit(level, obj);
        }
        if obj.state == st::KILL {
            // the template's sound (obj[15h])
            if let Some(k) = cur.as_ref() {
                let n = k.borrow().g8(0x15);
                self.sound(level, n, obj.x_pos, obj.y_pos);
                // a shot box gives its pickup at once (obj[9] = 9Dh counts as touching)
                // (a shot checkpoint or exit sign too)
                if matches!(k.borrow().g8(0x0A), 33 | 36 | 10 | 26 | 27 | 41 | 15..=17) {
                    self.apply_pickup(level, &k.borrow());
                }
            }
            if let Some(k) = cur.as_ref() {
                consumed(level, obj, &k.borrow());
            }
            *self.actors.get_mut(oid)? = None;
            obj.remove = true;
            return Some(());
        }
        // a death's rollback destroys objects without telling the script: an actor whose object already
        // started belongs to a destroyed one
        let cur = cur.filter(|a| obj.state != st::START || !a.borrow().started);
        let me = match cur {
            Some(a) if obj.state != st::START => a,
            cur => {
                let a = match cur {
                    Some(a) if a.borrow().spawned => a,
                    _ => {
                        let (tx, ty) = (s_cell(obj.x_org as i32 / 32), s_cell(obj.y_org as i32 / 32));
                        let t = self.template_at(tx, ty)?;
                        if t == 0 {
                            obj.behavior = Behavior::None;
                            return Some(());
                        }
                        Rc::new(RefCell::new(self.spawn(level, tx, ty, t)?))
                    }
                };
                {
                    let mut b = a.borrow_mut();
                    b.id = obj.object_id as i32;
                    b.started = true;
                    obj.energy = s8v(b.g8(9)) as i8;
                    obj.points = (b.g8(0x0B) * 10) as u16;
                }
                *self.actors.get_mut(oid)? = Some(a.clone());
                let alive = obj.energy > 0;
                obj.player_handling = if alive { handling::ENEMY } else { handling::PARTICLE };
                obj.bullet_handling = if alive { handling::HURT_BY_BULLET } else { handling::IGNORE_BULLET };
                obj.is_target = alive;
                if !matches!(a.borrow().g8(0x0A), 0 | 8) && obj.energy > 0 {
                    // only classes 0 and 8 hurt (seg5:369D); the others with hit points wait to be shot (seg9:1442)
                    obj.player_handling = handling::SPECIAL;
                }
                if a.borrow().g8(0x0A) == 7 {
                    // class 7 never hurts (seg5:369D) and gives no score; with hit points shots still take them
                    // (seg9:1442)
                    obj.player_handling = if obj.energy > 0 { handling::SPECIAL } else { handling::PARTICLE };
                    obj.points = 0;
                }
                if matches!(a.borrow().g8(0x0A), 6 | 33 | 36) {
                    // platforms and boxes never hurt; with hit points they can be shot (SPECIAL)
                    obj.player_handling = if obj.energy > 0 { handling::SPECIAL } else { handling::PARTICLE };
                }
                if matches!(a.borrow().g8(0x0A), 10 | 26 | 27 | 41 | 15..=17) {
                    // the checkpoint and exit signs and the ammo crates never hurt; with hit points
                    // they wait to be shot
                    obj.player_handling = if obj.energy > 0 { handling::SPECIAL } else { handling::PARTICLE };
                }
                // Extended: the signs and crates take every bullet: ice freezes them, a freeze is a hit (ice_hit())
                obj.freezable = any_shot(a.borrow().g8(0x0A));
                obj.cur_anim = Self::facing_anim(&a.borrow());
                obj.state = st::WALK;
                if a.borrow().g8(0x0A) == 8 {
                    // jjP.boss = obj.objectID; jjP.activateBoss(true)
                    *boss = true;
                }
                a
            }
        };
        let mut a = me.borrow_mut();
        if a.dying {
            return self.boss_dying(level, &mut a, obj);
        }
        if (obj.energy as i32) < s8v(a.g8(9)) {
            a.s8(9, obj.energy as i32);
            a.flash = 4;
            if a.g8(0x0A) == 8 {
                if self.hit_guard {
                    self.hit_guard = false;
                } else {
                    a.die_timer = 0x7E;
                }
            }
        }
        let (ox, oy) = (a.gs16(0x26), a.gs16(0x28));
        a.dphase = 0;
        self.step(level, &mut a, &me)?;
        if a.g8(0x0A) == 6 && self.ride == oid as i32 {
            self.ride_dx = (a.gs16(0x26) - ox) * 4 + a.dphase;
            self.ride_dy = a.gs16(0x28) - oy;
        }
        if a.gone {
            // (the record stays in jj1Actors)
            consumed(level, obj, &a);
            obj.remove = true;
            return Some(());
        }
        if a.kill {
            consumed(level, obj, &a);
            drop(a);
            *self.actors.get_mut(oid)? = None;
            obj.remove = true;
            return Some(());
        }
        if s8v(a.g8(9)) != obj.energy as i32 {
            obj.energy = s8v(a.g8(9)) as i8;
            if obj.energy <= 0 {
                obj.player_handling = handling::PARTICLE;
                obj.bullet_handling = handling::IGNORE_BULLET;
                obj.is_target = false;
                if a.g8(0x0A) == 8 {
                    Self::boss_dies(&mut a, obj);
                }
            }
        }
        // Extended: an ammo crate whose weapon is at the ammo limit lets shots through and stays
        if (15..=17).contains(&a.g8(0x0A)) && obj.energy > 0 {
            let full = ammo_full(level, [6usize, 5, 2][(a.g8(0x0A) as usize - 15) % 3]);
            obj.bullet_handling = if full { handling::IGNORE_BULLET } else { handling::HURT_BY_BULLET };
            obj.is_target = !full;
        }
        if scaled() {
            let f = self.place_frame(obj.cur_frame);
            (obj.x_pos, obj.y_pos) = s_place(f, a.gs16(0x26) * 4, a.gs16(0x28));
        } else {
            obj.x_pos = (a.gs16(0x26) * 4) as f32;
            obj.y_pos = a.gs16(0x28) as f32;
        }
        obj.direction = 1;
        if a.g8(4) == 28 && !a.br.is_empty() {
            let (py, vy) = (player_pos(level).1, player_speed(level).1);
            Self::bridge_platform(&mut a, obj, py, vy);
            // ClearPlatform() of a platform also lets the players on it go (as jjOBJ::clearPlatform())
            if obj.clear_platform && obj.is_platform {
                if let Some(act) = level.script_object(obj.object_id as i32) {
                    level.release_script_platform(act);
                }
            }
        } else if a.g8(0x0A) == 6 {
            let (py, vy) = (player_pos(level).1, player_speed(level).1);
            self.platform_box(&mut a, obj, py, vy)?;
            if obj.clear_platform && obj.is_platform {
                if let Some(act) = level.script_object(obj.object_id as i32) {
                    level.release_script_platform(act);
                }
            }
        }
        if (a.g8(0x0A) == 0x1D || a.g8(0x0A) == 0x2B) && self.spring_touch(level, &mut a)? {
            consumed(level, obj, &a);
            drop(a);
            *self.actors.get_mut(oid)? = None;
            obj.remove = true;
            return Some(());
        }
        let cls = a.g8(0x0A);
        if (matches!(cls, 1 | 5 | 38) || (matches!(cls, 10 | 26 | 27 | 41) && obj.energy <= 0)) && self.pickup_touch(level, &a)? {
            consumed(level, obj, &a);
            drop(a);
            *self.actors.get_mut(oid)? = None;
            obj.remove = true;
            return Some(());
        }
        // a buttstomp or sugar rush breaks the signs, crates and boxes it touches (jj1Breakable)
        if breakable(cls) && obj.energy > 0 && obj.bullet_handling == handling::HURT_BY_BULLET && melee(level) && self.touches(level, &a)? {
            if let Some(p) = jjp(level) {
                p.score += obj.points as i32;
            }
            obj.energy = 0;
            obj.state = st::KILL;
            return Some(());
        }
        if cls == 0 && a.g8(4) != 0x15 && obj.energy > 0 && self.shield_touch(level, &mut a, obj)? {
            obj.state = st::KILL;
            return Some(());
        }
        if a.flash > 0 {
            a.flash -= 1;
        }
        self.draw(&a, obj)
    }

    /// `jj1SpringTouch(a)`: whether the spring is gone
    fn spring_touch(&mut self, level: &mut Level, a: &mut Actor) -> Option<bool> {
        let (x, y) = (a.gs16(0x26), a.gs16(0x28));
        if !self.touches(level, a)? {
            return Some(false);
        }
        let imp = s8v(*self.tables.t.get((a.g8(0x14) * 32 + 8) as usize)? as i32);
        if imp == 0 {
            return Some(false);
        }
        // in JJ1 pixels, so 1.5x as high on a scaled level
        let rise = s_len(spring_rise(imp.abs()) as f32) as i32;
        let v = spring_speed(rise);
        self.spring_dir = if imp < 0 { -1.0 } else { 1.0 };
        let top = SPRING_RISE[SPRING_RISE.len() - 1];
        self.spring_hold = if rise > top { (rise - top) / 8 } else { 0 };
        let (_, pyf) = player_pos(level);
        set_player_pos(level, None, Some(pyf - s_len(4.0)));
        jjp_spring(level, v * self.spring_dir);
        if a.g8(0x0A) == 0x1D {
            a.s8(0x17, 1);
        }
        if !self.sound(level, a.g8(0x15), s_len((x * 4) as f32), s_len(y as f32)) {
            // jjSample(x, y, SOUND::SPRING_SPRING1)
            let water = level.water_level;
            let pos = crate::actors::Vec2 { x: s_len((x * 4) as f32), y: s_len(y as f32) };
            level.sound.play(crate::sound::SoundSet::Content("Spring/spring.wav".into()), true, "", pos, false, 63.0 / 64.0, 1.0, water);
        }
        Some(a.g8(0x0A) == 0x1D && a.g8(0x1B) == 1)
    }

    /// `jj1Touches(a)`: the sprite's box against the player's
    fn touches(&self, level: &mut Level, a: &Actor) -> Option<bool> {
        self.sprite_touch(level, Self::facing_anim(a), a.g8(7), a.gs16(0x26), a.gs16(0x28))
    }

    /// `jj1SpriteTouch(n, f, x, y)`: seg4:3beb, the sprite and its linked parts against the player's box
    fn sprite_touch(&self, level: &mut Level, mut n: i32, f: i32, mut x: i32, mut y: i32) -> Option<bool> {
        let (px, py) = player_xy(level);
        let (bx0, bx1, by0, by1) = (px + 1, px + 7, py, py + 34);
        let mut k = 0;
        loop {
            let len = self.anim(n, 6)?;
            if len > 0 && self.anim(n, 7 + f % len)? != 0xFF {
                let (fw, h) = self.frame_size(n, f % len);
                let (hx, hy) = self.frame_hot(n, f % len);
                let (x0, y0, w) = (x + hx / 4, y + hy, (fw + 3) / 4);
                if bx1 > x0 && x0 + w > bx0 && by1 > y0 && y0 + h > by0 {
                    return Some(true);
                }
            }
            let link = self.anim(n, 2)?;
            if link == 0 || link >= 0x81 || k >= 9 {
                return Some(false);
            }
            x += s8v(self.anim(n, 3)?);
            y += s8v(self.anim(n, 4)?);
            n = link;
            k += 1;
        }
    }

    /// `jj1ApplyPickup(a)`: by class, 5 the jump, 1 the blink, 33 / 36 the shields, 38 the airboard off,
    /// 10 the checkpoint, 27 the exit
    fn apply_pickup(&mut self, level: &mut Level, a: &Actor) {
        match a.g8(0x0A) {
            5 => {
                if let Some(p) = jjp(level) {
                    p.jump_strength -= 1.0;
                }
            }
            1 => {
                set_invincibility(level, -a.g8(0x16) * 60);
                self.blink_snd = a.g8(0x15);
            }
            // the spinning carrot: jjP.startSugarRush(obj[16h] * 70)
            26 => {
                if let Some(p) = jjp(level) {
                    p.activate_sugar_rush((a.g8(0x16) * 70) as f32 * 60.0 / 70.0);
                }
            }
            // Extended: on a worn four-ball shield, two balls back (engine.asc)
            33 if self.shield4 > 0 => self.shield4 = (self.shield4 + 2).min(4),
            33 => self.shield2 = true,
            36 => self.shield4 = 4,
            38 => airboard_off(level),
            10 => {
                // the restart point: the sign's x, 28h above its y
                let (x, y) = (to_px((a.gs16(0x26) * 4) as f32), to_py((a.gs16(0x28) - 0x28) as f32));
                if let Some(p) = jjp(level) {
                    p.checkpoint_pos = crate::actors::Vec2::new(x, y);
                }
            }
            // jjNxt(): the exit
            27 => level.begin_level_change(None, crate::level::exit_type::NORMAL, ""),
            // the level-warp sign: into JJ1_SECRET
            41 => {
                let n = self.tables.secret.first().cloned().unwrap_or_default();
                level.begin_level_change(None, crate::level::exit_type::NORMAL, &n.to_ascii_lowercase());
            }
            // ammo: 15 from a crate, else 2; the first ammo selects its weapon
            c @ 15..=20 => {
                let prefs = level.prefs;
                if let Some(p) = jjp(level) {
                    let w = [6usize, 5, 2][(c as usize - 15) % 3];
                    let ammo = |p: &Player, i: usize| match p.weapon_ammo[i - 1] {
                        u32::MAX => 99, // jjPLAYER::get_ammo(): unlimited reads 99
                        n => (n / 256) as i32,
                    };
                    let first = p.current_weapon == 0 && ammo(p, 2) == 0 && ammo(p, 6) == 0 && ammo(p, 5) == 0;
                    // jj1AmmoMax(w): jjWeapons[w].maximum is never set here, so the engine's limit (a count
                    // already above it is kept); set_script_ammo() is only the backstop
                    let (old, m) = (ammo(p, w), p.ammo_limit(&prefs) as i32);
                    let mut v = old + if c <= 17 { 15 } else { 2 };
                    if v > m {
                        v = old.max(m);
                    }
                    p.set_script_ammo(w - 1, v, &prefs);
                    if first {
                        p.current_weapon = w - 1;
                    }
                }
            }
            _ => {}
        }
    }

    /// `jj1PickupTouch(a)`: score, the pickup and its sound
    fn pickup_touch(&mut self, level: &mut Level, a: &Actor) -> Option<bool> {
        if !self.touches(level, a)? {
            return Some(false);
        }
        let (x, y) = (a.gs16(0x26), a.gs16(0x28));
        if let Some(p) = jjp(level) {
            // jjP.score = jjP.score + 10 * obj[0Bh] (the C++ setter writes the field)
            p.score += 10 * a.g8(0x0B) as i32;
        }
        self.apply_pickup(level, a);
        if !self.sound(level, a.g8(0x15), s_len((x * 4) as f32), s_len(y as f32)) {
            let water = level.water_level;
            let pos = crate::actors::Vec2 { x: s_len((x * 4) as f32), y: s_len(y as f32) };
            level.sound.play(crate::sound::SoundSet::Content("Pickup/ammo.wav".into()), true, "", pos, false, 63.0 / 64.0, 1.0, water);
        }
        Some(true)
    }

    /// `jj1Hurt()`: unless blinking, a shield takes the hit (the two-ball one first) and the player blinks
    fn jj1_hurt(&mut self, level: &mut Level) {
        if invincibility(level) == 0 && (self.shield2 || self.shield4 > 0) {
            if self.shield2 {
                self.shield2 = false;
            } else {
                self.shield4 -= 1;
            }
            set_invincibility(level, -0x78);
            return;
        }
        hurt(level);
    }

    /// `jj1ShieldTouch(a, obj)`: shielded and not blinking, a touched enemy loses a hit point a frame and does
    /// not hurt; its last one kills it and takes a ball. Whether it died.
    fn shield_touch(&mut self, level: &mut Level, a: &mut Actor, obj: &mut JjObj) -> Option<bool> {
        let on = invincibility(level) >= 0 && (self.shield2 || self.shield4 > 0);
        obj.player_handling = if on { handling::SPECIAL } else { handling::ENEMY };
        if !on || !self.touches(level, a)? {
            return Some(false);
        }
        let hp = s8v(a.g8(9)) - 1;
        a.s8(9, hp);
        obj.energy = hp as i8;
        if hp > 0 {
            return Some(false);
        }
        if self.shield4 > 0 {
            self.shield4 -= 1;
        } else {
            self.shield2 = false;
        }
        let pts = obj.points as i32;
        if let Some(p) = jjp(level) {
            p.score += pts;
        }
        Some(true)
    }

    /// `jj1PlaceStart(p)`: the player at JJ1's start, x * 32 + 12, y * 32 + 2 + `JJ1_DY`, once
    fn place_start(&mut self, level: &mut Level) {
        if self.placed {
            return;
        }
        self.placed = true;
        if let [sx, sy] = self.tables.start[..] {
            set_player_pos(level, Some(to_px((sx * 32) as f32)), Some(to_py((sy * 32 + 2) as f32)));
        }
    }

    /// `jj1RulesInit(JJ1_RULES)`: take out the events JJ1 would not spawn at this difficulty (seg5:4682)
    fn rules_init(&mut self, level: &mut Level) {
        let d = level.difficulty;
        for &c in &self.tables.rules.clone() {
            let (r, k) = (c & 7, c >> 3);
            let ok = (r == 3 && d == 0) || (r == 4 && d == 1) || (d < 2 && r == 5) || r <= d;
            if !ok {
                clear_event(level, s_pt(k >> 6), s_pt(k & 0x3F));
            }
        }
    }

    /// `jj1HurtAt(x, y)`: a hazard cell at pixel (x, y)
    fn hurt_at(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && self.tables.hurt.binary_search(&((x >> 5) << 6 | (y >> 5))).is_ok()
    }

    /// `jj1HazardStep(p)`: not blinking and below the top, a hazard cell under one of four points hurts
    /// `jj1WallX(p, x, y)`: at a wall, JJ1's stop (seg5:7D09) instead of JJ2's
    fn wall_x(&mut self, level: &mut Level, x: i32, y: i32) -> i32 {
        let col = |c: i32| !map_free(level, c, y + 6) && !map_free(level, c, y + 0x12);
        let (c, left) = if col(x >> 2) {
            (x >> 2, true)
        } else if col((x - 2) >> 2) {
            ((x - 2) >> 2, true)
        } else if col((x + 24) >> 2) {
            ((x + 24) >> 2, false)
        } else if col((x + 26) >> 2) {
            ((x + 26) >> 2, false)
        } else {
            self.wall_pen = -1;
            let v = player_speed(level).0;
            if v != 0.0 {
                self.wall_speed = if v < 0.0 { -v } else { v };
            }
            return x;
        };
        if self.wall_pen < 0 {
            let s = ((self.wall_speed + 0.5) as i32).min(6);
            self.wall_pen = if s > 1 { (s - 1) / 2 } else { 0 };
        }
        if left { c * 4 + 3 - self.wall_pen } else { (c - 8) * 4 + self.wall_pen }
    }

    fn hazard_step(&mut self, level: &mut Level, health: i32) {
        if self.tables.hurt.is_empty() {
            return;
        }
        let y = player_xy(level).1;
        let x = player_xpx(level);
        let x = self.wall_x(level, x, y);
        let y = rest_y(level, x, y);
        if health <= 0 || invincibility(level) < 0 {
            return;
        }
        if y <= 0 {
            return;
        }
        if self.hurt_at(x + 0x0A, y) || self.hurt_at(x + 0x14, y) || self.hurt_at(x + 0x14, y + 0x1B) || self.hurt_at(x + 0x0A, y + 0x1B) {
            self.jj1_hurt(level);
        }
    }

    /// `jj1BlinkStep(p)`: the spinning carrot's time, the warning sound as the blink passes 78h and 3Ch frames left
    fn blink_step(&mut self, level: &mut Level) {
        // the spinning carrot (seg5:31B8 class 26): JJ2's 30 s cut to JJ1's obj[16h] * 3Ch frames
        const JJ1_INV_TIME: i32 = 20 * 0x3C;
        let mut got = invincibility(level);
        if got > self.inv_prev + 1 && got > JJ1_INV_TIME {
            set_invincibility(level, JJ1_INV_TIME);
            got = invincibility(level);
        }
        self.inv_prev = got;
        let inv = -invincibility(level);
        let prev = self.blink_prev;
        if self.blink_snd > 0 && inv > 0 && ((prev > 0x78 && inv <= 0x78) || (prev > 0x3C && inv <= 0x3C)) {
            let (x, y) = player_pos(level);
            let n = self.blink_snd;
            self.sound(level, n, x, y);
        }
        self.blink_prev = inv;
    }

    /// `jj1ShieldsStep(p)` without the drawing: the four-ball shield clears the two-ball one
    fn shields_step(&mut self) {
        if self.shield4 > 0 {
            self.shield2 = false;
            self.shield4 = self.shield4.min(4);
        }
    }

    /// `jj1SpringsStep(p)` (for `jjP`)
    fn springs_step(&mut self, level: &mut Level) {
        if self.spring_hold <= 0 {
            return;
        }
        let vy = jjp(level).map_or(0.0, |p| p.base.speed.y);
        if if self.spring_dir < 0.0 { vy >= 0.0 } else { vy <= 0.0 } {
            self.spring_hold = 0;
            return;
        }
        self.spring_hold -= 1;
        jjp_spring(level, 32.0 * self.spring_dir);
    }

    /// `jj1Player(p)`
    fn player(&mut self, level: &mut Level, index: usize) -> Option<()> {
        let health = level.players.get(index).copied().and_then(|id| level.actor(id)).map_or(0, |p| p.health());
        if !self.jump_set {
            self.jump_base = jjp(level).map_or(-10.0, |p| p.jump_strength);
            self.jump_set = true;
        }
        if (health as i8) <= 0 {
            if !self.dead {
                self.water_base = self.water_start;
                self.water_target = self.water_start;
                // (Extended: the water pickups are back)
                self.pickup_used.fill(false);
            }
            let base = self.jump_base;
            if let Some(p) = jjp(level) {
                p.jump_strength = base;
            }
            self.shield2 = false;
            self.shield4 = 0;
            self.blink_snd = 0;
            self.dead = true;
        } else {
            self.dead = false;
        }
        self.jump_pressed(level);
        self.place_start(level);
        self.water_step(level)?;
        self.hazard_step(level, health as i8 as i32);
        if !self.ready {
            return Some(());
        }
        if self.dead {
            self.weapons_reset();
        }
        self.bullets_step(level)?;
        self.pickups_step(level)?;
        self.springs_step(level);
        Self::shot_step(level);
        Self::melee_step(level);
        self.blink_step(level);
        self.shields_step();
        let Some(pid) = level.players.get(index).copied() else { return Some(()) };
        let pos_of = |level: &mut Level| level.actor(pid).map_or((0.0, 0.0), |p| (p.base().pos.x, p.base().pos.y));
        let set_p = |level: &mut Level, x: Option<f32>, y: Option<f32>| {
            if let Some(p) = level.actor(pid) {
                let b = p.base_mut();
                // the hitbox goes along (`jjPLAYER::set_xPos()` / `set_yPos()`)
                if let Some(x) = x {
                    b.aabb_inner = b.aabb_inner.offset(crate::actors::Vec2::new(x - b.pos.x, 0.0));
                    b.pos.x = x;
                }
                if let Some(y) = y {
                    b.aabb_inner = b.aabb_inner.offset(crate::actors::Vec2::new(0.0, y - b.pos.y));
                    b.pos.y = y;
                }
                b.reset_path_tracking();
            }
        };
        // seg5:876F: riding moves the player by the platform's motion
        if self.on {
            for _ in 0..self.ride_dx.max(0) {
                let (px, py) = player_xy(level);
                if map_free(level, px + 8, py + 8) && map_free(level, px + 8, py + 0x12) {
                    let x = pos_of(level).0;
                    set_p(level, Some(x + s_len(1.0)), None);
                }
            }
            for _ in 0..(-self.ride_dx).max(0) {
                let (px, py) = player_xy(level);
                if map_free(level, px + 1, py + 8) && map_free(level, px + 1, py + 0x12) {
                    let x = pos_of(level).0;
                    set_p(level, Some(x - s_len(1.0)), None);
                }
            }
            // (up and down: JJ2 carries it, platform_box())
            if self.ride_dy < 0 && player_xy(level).1 > 0 {
                let (px, py) = player_xy(level);
                if !(map_free(level, px + 2, py + 3) && map_free(level, px + 6, py + 3)) {
                    let left = level.actor(pid).is_some_and(|p| p.base().has(state::IS_FACING_LEFT));
                    if let Some(p) = level.actor(pid) {
                        p.base_mut().speed.x = if !left { -4.0 } else { 4.0 };
                    }
                    let y = pos_of(level).1;
                    set_p(level, None, Some(y + s_len(13.0)));
                    if let Some(p) = level.actor(pid) {
                        p.base_mut().speed.y = 0.0;
                    }
                }
            }
        }
        self.ride_dx = 0;
        self.ride_dy = 0;
        // seg5:369D: standing on a platform (class 6)
        // (Extended: a rider stays on while the frame dips up to 4 pixels, and one JJ2 stands on the platform
        // (platform_box()) a rounding pixel high is on it: else JJ1's test drops it for that frame and its motion)
        let stick = if self.on { 5 } else { 2 };
        self.on = false;
        for i in 1..level.objects.count {
            let Some(a) = self.actors.get(i as usize).cloned().flatten() else { continue };
            if level.script_object(i).is_none() || a.borrow().g8(0x0A) != 6 {
                continue;
            }
            self.ride = i;
            let (ax, by, c) = self.plat_rect(&a.borrow(), false)?;
            let (px, py) = player_xy(level);
            let ys = level.actor(pid).map_or(0.0, |p| p.base().speed.y);
            if ax < px + 6 && px < ax + c && py < by + 5 && by < py + 0x1E + stick && ys >= 0.0 {
                self.on = true;
                // (Extended: JJ2 stands the player on platform_box(), landing on it as on ground; a player below
                // its top is put on it and stopped, never pulled down, as on the bridge)
                let top = to_py((by - 0x1D) as f32);
                if pos_of(level).1 > top {
                    set_p(level, None, Some(top));
                    if let Some(p) = level.actor(pid) {
                        if p.base().speed.y > 0.0 {
                            p.base_mut().speed.y = 0.0;
                        }
                    }
                }
                break;
            }
        }
        Some(())
    }
}

impl Jj1Script {
    /// `jj1SoundsInit(JJ1_SND)`
    fn sounds_init(&mut self, level: &Level) {
        // (the files are only looked up; nothing of them reaches the logic)
        self.snd = vec![None; 33];
        for n in 1..self.tables.snd.len().min(33) {
            let f = &self.tables.snd[n];
            if !f.is_empty() {
                self.snd[n] = level.sound.script_file(f);
            }
        }
    }

    /// `jj1Sound(n, x, y)`: slot n's sample at (x, y); false when the slot has none
    fn sound(&self, level: &mut Level, n: i32, x: f32, y: f32) -> bool {
        let Some(Some(path)) = (if (1..=32).contains(&n) { self.snd.get(n as usize) } else { None }) else { return false };
        let water = level.water_level;
        // `jjSample(x, y, sample)`: volume 63 of 64, the sample's own rate
        level.sound.play(crate::sound::SoundSet::File(path.clone()), true, "", crate::actors::Vec2 { x, y }, false, 63.0 / 64.0, 1.0, water);
        true
    }
}

impl LevelScript for Jj1Script {
    fn engine(&self) -> &'static str {
        "translated JJ1"
    }
    /// `TouchScriptObjects()`: no JJ1 object is a SPECIAL or PICKUP one, so only each object's hitbox, in object order
    fn after_tick(&mut self, level: &mut Level, _ticks: i32) {
        for id in 0..level.objects.count {
            level.update_script_aabb(id);
        }
    }

    fn on_level_load(&mut self, level: &mut Level) {
        let _ = (|| {
            self.water_init(level);
            self.load();
            self.rules_init(level);
            self.pickups_init(level)?;
            self.ripple_init(level)?;
            self.sounds_init(level);
            // jj1PaletteInit(): drawing
            Some(())
        })();
    }

    fn on_player(&mut self, level: &mut Level, index: usize, ticks: i32) {
        self.ticks = ticks;
        let _ = self.player(level, index);
    }

    fn behave(&mut self, level: &mut Level, obj: &mut JjObj, ticks: i32, boss: &mut bool) {
        self.ticks = ticks;
        if obj.behavior == Behavior::Jj1 {
            let _ = self.jj1_behavior(level, obj, boss);
        }
    }

    /// `jj1Load()` gives the stand-ins' presets `jj1Behavior` (`scriptedCollisions` false, `deactivates`)
    fn preset_override(&self, ty: EventType) -> Option<(u8, JjObj)> {
        if !self.ready {
            return None;
        }
        // (RebuildPresetOverrides() goes through the events in order: the last one for a type wins)
        let mut ids: Vec<i32> = self.tables.stand_ins.clone();
        ids.sort();
        let id = ids.into_iter().filter(|&id| stand_in_event(id) == ty).last()?;
        let preset = JjObj { behavior: Behavior::Jj1, scripted_collisions: false, deactivates: true, ..JjObj::from_preset(id as u8, None) };
        Some((id as u8, preset))
    }

    fn anims(&self) -> Option<super::anims::Source> {
        self.anims.clone().map(super::anims::Source::Set)
    }
}

/// The script of a level, if it has one: `<level>.j2as` next to the `.j2l`, which must be a JJ1 conversion
/// (it includes `jj1engine.asc` or its copy `jj1xengine.asc`, found in `source`, as `OnProcessInclude()` finds it). The `.j2a` comes from
/// the content files, else from `source` (`OpenScriptFile()`).
pub fn open(level_file: &std::path::Path, source: &std::path::Path, files: &crate::content::ContentFiles) -> Result<Option<Jj1Script>, String> {
    // (no script is no script; one that is not UTF-8, as many JJ2+ scripts are not, is still one: not the JJ1's)
    let Ok(bytes) = std::fs::read(level_file.with_extension("j2as")) else { return Ok(None) };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // the converter's prefix names the engine copy (jj1engine.asc, jj1xengine.asc, ...: the same file)
    let Some(name) = super::jj1_engine_include(&bytes) else {
        return Err(format!("{}: only the JJ1 conversions' scripts are ported", level_file.display()));
    };
    let engine = std::fs::read_to_string(source.join(&name)).map_err(|e| format!("{name}: {e}"))?;
    let tables = Tables::parse(&text, &engine)?;
    let data = files.read(&tables.j2a).or_else(|| std::fs::read(source.join(&tables.j2a)).ok());
    let anims = data.and_then(|d| j2a::load_set(&d, 0));
    Ok(Some(Jj1Script::new(tables, anims)))
}

/// `jj1Place()`'s frame test: only the set's animations 0..128 (jj1FrLo ..
/// jj1FrHi) anchor by the frame; any other frame scales as a point
fn set_frame_of(anims: Option<&Rc<Vec<j2a::Anim>>>, fr: u32) -> Option<j2a::Frame> {
    let anim = (fr >> super::object::FRAME_BITS) & ((1 << super::object::ANIM_BITS) - 1);
    if anim > 128 {
        return None;
    }
    super::object::frame_metrics(anims, fr)
}

/// `jj1RestY(p, x, y)`: near the ground and not rising, where JJ1 comes to rest (seg5:8144, seg5:5D30)
fn rest_y(level: &mut Level, x: i32, y: i32) -> i32 {
    if player_speed(level).1 < 0.0 {
        return y;
    }
    let (c3, c5) = ((x >> 2) + 3, (x >> 2) + 5);
    let (mut r, mut n) = (y - 6, 0);
    loop {
        r += 1;
        n += 1;
        if !(n < 24 && map_free(level, c3, r + 0x1F) && map_free(level, c5, r + 0x1F)) {
            break;
        }
    }
    // no ground: JJ1 falls on through a ledge JJ2 stands on
    if n >= 24 {
        return if player_speed(level).1 == 0.0 { y + 12 } else { y };
    }
    if r < y - 3 || r > y + 12 { y } else { r }
}

/// `jj1Consumed()`: a map cell's actor that is killed, taken or gone clears its event, `jjEventSet(x, y, 0)`
/// (`ChangeOriginalEvent()` to no event). Extended, as `ActorBase::OnPerish()`: a death rolls it back.
fn consumed(level: &mut Level, obj: &JjObj, a: &Actor) {
    if a.spawned {
        return;
    }
    clear_event(level, (obj.x_org / 32.0) as u16 as i32, (obj.y_org / 32.0) as u16 as i32);
}

/// `jjEventSet(x, y, 0)`
fn clear_event(level: &mut Level, x: i32, y: i32) {
    let e = &level.events;
    if level.original.is_none() || x >= e.width || y >= e.height || e.original.is_empty() {
        return;
    }
    let old = e.original(x, y);
    if old & 0xff == 0 {
        return;
    }
    let p = [0u8; 16];
    level.events.remove_targets(x, y);
    level.tile_map.change_tile_event(x, y, EventType::EMPTY, &p);
    level.events.store_tile_event(x, y, EventType::EMPTY, old >> 8 & 4, Some(&p));
    let w = level.events.width;
    level.events.original[(x + y * w) as usize] = old & !0xff;
}
