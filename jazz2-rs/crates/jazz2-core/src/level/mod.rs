//! The run-time level (`LevelHandler`): the actors, the scene they update in, the collision tree and
//! the end-of-frame collision pass.
//!
//! The C++ keeps actors as `shared_ptr`s in `_actors` and as raw pointers in the scene (the root node's
//! children); an actor leaves the scene when its last `shared_ptr` goes (its destructor detaches it), so a
//! destroyed actor something else still holds keeps updating. Here an actor lives in a slot with a
//! reference count: `_actors` holds one reference, [`Level::hold`] adds the others (a generator's
//! `SpawnedActor`, for one). Slots are never reused, so an [`ActorId`] never names a different actor.
//!
//! While an actor runs one of its callbacks it is out of its slot (it is borrowed mutably), so the
//! queries take the asking actor as `me` and hand it back to the callback rather than finding it in its
//! slot.
//!
//! The order of everything follows the C++, since it decides the order the random generator is drawn
//! from: the scene is the tile map, then the actors in the order they were added, with removals
//! swapping the last one into the gap (`eraseUnordered()`); actors added during the update are updated
//! in the same frame.

pub mod frame;
pub mod server;

/// The calls an online server makes from inside the level (see [`Level::remoting`])
#[derive(Clone, Copy)]
pub struct RemotingHooks {
    /// an actor is added (activated, not yet in its slot)
    pub added: fn(&mut Level, &mut DynActor, ActorId),
    /// a destroyed actor leaves the level (it is out of its slot)
    pub destroyed: fn(&mut Level, ActorId),
    /// an actor plays a sound its metadata has
    pub sfx: fn(&mut Level, ActorId, &str, f32, f32),
    /// `SendPacket()`: an actor's RPC to its remote copies
    pub rpc: fn(&mut Level, ActorId, &[u8]),
}

use crate::actors::{anim, has_crossed_over, is_position_empty_tiles_mut, state, ActivationDetails, DynActor, World};
use crate::content::level::{EventMap, EventRollback};
use crate::event_type::EventType;
use crate::collisions::{BroadPhase, NULL_NODE};
use crate::random::RandomGenerator;
use crate::tiles::{Aabb, TileCollisionParams, TileMap};
use crate::content::metadata::Metadata;
use std::collections::HashMap;
use std::rc::Rc;

pub type ActorId = u32;
pub const NO_ACTOR: ActorId = u32::MAX;

/// A snapshot of an actor whose callback is running, for the queries made inside the callback
#[derive(Clone)]
pub struct Lent {
    base: crate::actors::ActorBase,
    /// a player's `CanBreakSolidObjects()`
    can_break: Option<bool>,
    /// a player's `PlayerType`
    player_type: Option<u8>,
}

impl Lent {
    /// The actor's state when it was lent
    pub fn base(&self) -> &crate::actors::ActorBase {
        &self.base
    }

    /// whether the lent actor is a player
    pub fn is_player(&self) -> bool {
        self.can_break.is_some()
    }

    fn of(a: &mut DynActor) -> Self {
        let base = a.base().clone();
        let p = a.as_any().downcast_ref::<crate::actors::player::Player>();
        Lent { base, can_break: p.map(|p| p.can_break_solid_objects()), player_type: p.map(|p| p.player_type) }
    }
}

struct Slot {
    actor: Option<Box<DynActor>>,
    refs: u32,
}

/// Extended: the optional gameplay modes (`PreferencesCache::GameMode*`), as bits of [`Level::game_modes`]; all
/// of them are off unless the player turns them on (Options > Gameplay > Game Modes)
pub mod game_mode {
    /// The whole level is under water
    pub const UNDERWATER: u64 = 0x8000_0000_0000_0000;
    /// Jump again in mid-air to fly (unlimited copter flight until landing)
    pub const FLY_EVERYWHERE: u64 = 0x4000_0000_0000_0000;
    /// Ammo and weapon upgrades are kept on death instead of going back to the last checkpoint
    pub const AMMO_RETENTION: u64 = 0x2000_0000_0000_0000;
    /// Enemy and boss projectiles can be knocked back
    pub const DEFLECT_PROJECTILES: u64 = 0x1000_0000_0000_0000;
    /// JJ2's spawn protection: blinking invulnerability for 210 ticks (3 s) at the level's start and 350 (5 s) after
    /// a respawn; always on in JJ2+ mode (a level with a JJ2+ script)
    pub const SPAWN_PROTECTION: u64 = 0x0800_0000_0000_0000;
    /// A death never takes a life and never ends the game (single player only, never online)
    pub const UNLIMITED_LIVES: u64 = 0x0400_0000_0000_0000;
    pub const ALL: u64 = UNDERWATER | FLY_EVERYWHERE | AMMO_RETENTION | DEFLECT_PROJECTILES | SPAWN_PROTECTION | UNLIMITED_LIVES;
}

/// Extended: a shot the local player fired, for online play to send (recorded only online)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetShot {
    /// The weapon (0 blaster .. 9 thunderbolt, the game's order; JJ2's for 0..8)
    pub weapon: u8,
    pub upgraded: bool,
    pub x: i32,
    pub y: i32,
    pub facing_left: bool,
}

static MULTIPLAYER_SPAWNS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Extended: online games start players on a multiplayer start point when the level has no single-player one
/// (off by default, so single-player and lockstep runs are the oracle's)
/// Player indices the level has input for
pub const MAX_PLAYER_INDEX: usize = 64;

pub fn set_multiplayer_spawns(on: bool) {
    MULTIPLAYER_SPAWNS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn multiplayer_spawns() -> bool {
    MULTIPLAYER_SPAWNS.load(std::sync::atomic::Ordering::Relaxed)
}

static DEFAULT_GAME_MODES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The modes the next level starts with (`PreferencesCache::GetGameModes()`): the front end sets them from its
/// config
pub fn set_default_game_modes(modes: u64) {
    DEFAULT_GAME_MODES.store(modes & game_mode::ALL, std::sync::atomic::Ordering::Relaxed);
}

static ONLINE_SESSION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static JJ1_AMMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Extended: the weapon switcher also offers the JJ1 versions of the blaster, toaster, RF and bouncer
/// (`crate::actors::jj1shot`, JJ1's ammo rules): set by the front end in single player when it has the JJ1
/// files, never online
pub fn jj1_weapons() -> bool {
    JJ1_AMMO.load(std::sync::atomic::Ordering::Relaxed) && !ONLINE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_jj1_weapons(on: bool) {
    JJ1_AMMO.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A local session (`IsLocalSession()`)
pub fn local_session() -> bool {
    !ONLINE_SESSION.load(std::sync::atomic::Ordering::Relaxed)
}

/// The next level is an online one (`!IsLocalSession()`): it gets none of the optional modes
pub fn set_online_session(online: bool) {
    ONLINE_SESSION.store(online, std::sync::atomic::Ordering::Relaxed);
}

/// `GameModesForLevel()`: never online, not even through the test switch; `JAZZ2_MODES=BITS` (decimal, `0x` hex or `0` octal, as `strtoull(.., 0)`) overrides
/// the config for a test run, as it does in the oracle
pub fn game_modes_for_level() -> u64 {
    if ONLINE_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
        return 0;
    }
    if let Ok(s) = std::env::var("JAZZ2_MODES") {
        return parse_strtoull(&s);
    }
    DEFAULT_GAME_MODES.load(std::sync::atomic::Ordering::Relaxed)
}

/// `strtoull(s, nullptr, 0)`: the leading digits in the base the prefix gives, 0 if there are none
fn parse_strtoull(s: &str) -> u64 {
    let s = s.trim_start();
    let (s, base) = if s.starts_with("0x") || s.starts_with("0X") {
        (&s[2..], 16)
    } else if s.starts_with('0') {
        (s, 8)
    } else {
        (s, 10)
    };
    let end = s.find(|c: char| !c.is_digit(base)).unwrap_or(s.len());
    u64::from_str_radix(&s[..end], base).unwrap_or(if end == 0 { 0 } else { u64::MAX })
}

/// The `PreferencesCache` values the game reads while it runs; the defaults are a fresh config's (the oracle's)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GamePrefs {
    pub continuous_jump: bool,
    pub ledge_climb: bool,
    pub toggle_run: bool,
    pub switch_to_new_weapon: bool,
    pub extended_ammo_limit: bool,
    /// `PreferencesCache::WeaponWheel`: 0 disabled, 1 enabled, 2 with the ammo counts
    pub weapon_wheel: u8,
    /// `PreferencesCache::ShowPlayerTrails` (lights only)
    pub show_player_trails: bool,
}

impl Default for GamePrefs {
    fn default() -> Self {
        GamePrefs { continuous_jump: true, ledge_climb: true, toggle_run: false, switch_to_new_weapon: true, extended_ammo_limit: false, weapon_wheel: 1, show_player_trails: true }
    }
}

/// Resurrection's own water colour (`CombineWithWater.shader`)
pub const DEFAULT_WATER_COLOR: [f32; 3] = [0.4, 0.6, 0.8];

pub struct Level {
    pub tile_map: TileMap,
    pub collisions: BroadPhase,
    /// The game's `Random()`
    pub rng: RandomGenerator,
    pub gravity: f32,
    pub water_level: f32,
    /// Where the water is moving to, set without "Instant" (Extended: JJ2's gradual water level; the C++
    /// `_waterTarget` with `_waterMoving`)
    pub water_target: Option<f32>,
    /// How far the water moves a frame (`jjWaterChangeSpeed`)
    pub water_change_speed: f32,
    /// Which layer the water is drawn in front of (`jjWaterLayer`; not drawn by it yet)
    pub water_layer: i32,
    /// The water colour at its surface and at the bottom of the view (`jjSetWaterGradient`; Resurrection's blue by default)
    pub water_color_top: [f32; 3],
    pub water_color_bottom: [f32; 3],
    /// `jjWaterLighting` (0 NONE, 1 GLOBAL, 3 LAGUNICUS); only a level with a script uses it
    pub water_light_mode: i32,
    /// The last of JJ2's ticks (70 a second) the water has moved for
    pub water_tick: i32,
    slots: Vec<Slot>,
    /// `_actors`
    pub actors: Vec<ActorId>,
    /// The actors among the root node's children (the tile map, always first, is not listed)
    pub scene: Vec<ActorId>,
    /// `_eventMap`
    pub events: EventMap,
    /// `GeneratorInfo::SpawnedActor` of each generator (each one a reference)
    pub generator_actors: Vec<Option<ActorId>>,
    /// `_elapsedFrames`
    pub elapsed_frames: f32,
    /// what the last death's rollback put back: event tiles, of them spawned at once (for the debug log)
    pub rollback_counts: (usize, usize),
    /// `_checkpointCreated`
    pub checkpoint_created: bool,
    /// `_checkpointFrames`
    pub checkpoint_frames: f32,
    /// `_weatherType`, `_weatherIntensity`
    pub weather: (u8, u8),
    /// `EventSpawner::SpawnEvent()`'s choice of actor (`None`: nothing spawns); it gets the activation details
    /// and creates the actor (calling [`crate::actors::on_activated`]); the level adds it
    pub spawner: Option<Box<Spawner>>,
    /// `ContentResolver::RequestMetadata()`: loads a metadata by path (cached by [`Level::request_metadata`])
    pub metadata_loader: Option<Box<dyn FnMut(&str) -> Option<Rc<Metadata>>>>,
    metadata_cache: HashMap<String, Option<Rc<Metadata>>>,
    /// `_isReforged` (set it with [`Level::set_reforged`], which also sets the gravity)
    pub is_reforged: bool,
    /// `_cheatsUsed`
    pub cheats_used: bool,
    /// `_defaultAmbientLight.W` (drawing only; the resumable state saves it)
    pub default_ambient_light: f32,
    /// `_elapsedMillisecondsBegin`
    pub elapsed_ms_begin: u64,
    /// the `PreferencesCache` values the game reads
    pub prefs: GamePrefs,
    /// Extended: `_gameModes`, the optional gameplay modes ([`game_mode`] bits), fixed when the level starts
    pub game_modes: u64,
    /// `_defaultAmbientLight.XYZ`: the colour the dark parts of the view go to (drawing only)
    pub ambient_color: [f32; 3],
    /// The player viewport's `_ambientLightTarget` (drawing only: the front end eases its light towards it)
    pub ambient_light_target: f32,
    /// Set when `SetAmbientLight()` skipped the transition (the level's first quarter second): the front end
    /// takes the target at once and clears it
    pub ambient_light_snap: bool,
    /// `_levelBounds`: x, y, width, height in pixels (the sprite layer, until a camera limit narrows it)
    pub level_bounds: (i32, i32, i32, i32),
    /// `_players`
    /// Extended: shots the local player fired this frame, for online play (empty offline)
    pub net_shots: Vec<NetShot>,
    pub players: Vec<ActorId>,
    /// `_playerInputs`
    /// By player index: 4 local players, or an online server's players (indices from 1, `FindFreePlayerId()`)
    pub inputs: [PlayerInput; MAX_PLAYER_INDEX],
    /// Extended: an online game server runs this level (`MpLevelHandler` on the server): players never collide
    /// with each other here (`CanPlayersCollide()`), the server resolves them
    pub online_server: bool,
    /// `MpGameMode` of an online server's round (co-op is 8): what `MpLevelHandler`'s mode checks look at
    pub online_mode: u8,
    /// `_lastCheckpointPos`, `_lastCheckpointLight` (an online server; zero: no checkpoint yet)
    pub last_checkpoint_pos: crate::actors::Vec2,
    pub last_checkpoint_light: f32,
    /// The calls an online server sends on (drained by the server)
    pub server_calls: Vec<server::ServerCall>,
    /// Extended: the server's `PickupRespawnSecs`, `FastAmmoRespawn` and `FastPowerupRespawn`
    pub pickup_respawn_secs: u32,
    pub fast_ammo_respawn: bool,
    pub fast_powerup_respawn: bool,
    /// `_pickupRespawns`: taken pickups waiting to come back
    pub pickup_respawns: Vec<server::PickupRespawn>,
    /// Extended: the server's `FriendlyFire`
    pub friendly_fire: bool,
    /// Extended: the server's `PlayerStacking`
    pub player_stacking: bool,
    /// Extended: the online server's hooks (`MpLevelHandler`), see `server.rs`
    pub server: Option<Box<dyn server::ServerHooks>>,
    /// `_testFrame`
    pub test_frame: i32,
    /// `_levelName` ("episode/level"), `_defaultNextLevel`, `_defaultSecretLevel`
    pub level_name: String,
    pub default_next_level: String,
    pub default_secret_level: String,
    /// the level's music file (`LevelDescriptor::MusicPath`): presentation only
    pub music_path: String,
    /// `_nextLevelType` ([`exit_type`], `NONE` while no level change runs), `_nextLevelName`, `_nextLevelTime`
    pub next_level_type: u8,
    pub next_level_name: String,
    pub next_level_time: f32,
    /// The level change the run ended with (`HandleLevelChange()`): "NEXT_LEVEL EXIT_TYPE", as the trace gives it
    pub level_change: Option<String>,
    /// `_scripts` (see [`crate::script`])
    pub script: Option<crate::script::ScriptHost>,
    pub has_script: bool,
    /// what happened while the script was running
    pub script_events: Vec<crate::script::ScriptEvent>,
    /// `_levelDisplayName`, `_defaultTileset`
    pub display_name: String,
    pub tileset_name: String,
    /// The palette sprites are drawn with (`jjPalette`)
    pub palette: Vec<[u8; 3]>,
    /// `jjPAL::apply()`: a palette the drawing has to take over
    pub palette_applied: Option<Vec<[u8; 3]>>,
    /// Extended: palette entries the darkness leaves lit (a JJ1 conversion's
    /// dark copy, `script::glow_entries`): JJ1's glow in the dark
    pub glow_entries: Vec<u8>,
    /// The keys held (Windows virtual key codes) and the mouse, for scripts (none headless)
    pub keys: std::collections::HashSet<u8>,
    pub mouse: (i32, i32),
    /// The script objects' numbers (`LevelScriptLoader::_scriptObjects`, `jjObjectCount`)
    pub objects: crate::script::object::Registry,
    /// `_activeBoss`
    pub active_boss: Option<ActorId>,
    /// Snapshots of the collision pair whose callbacks are running (both are out of their slots)
    lent: Vec<Lent>,
    /// Lent actors a rollback destroyed while their callback ran (a collision partner of a player who died at
    /// once): they get `IsDestroyed` when they are put back
    destroy_on_put: Vec<ActorId>,
    /// Extended: what happens to an actor when it is put back (a blast that met it while its callback ran: on
    /// an online server, the player hit by the shot that blasts)
    on_put: Vec<(ActorId, Box<dyn FnOnce(&mut DynActor)>)>,
    /// Extended: an online server's `MpLevelHandler::AddActor()`, `BeforeActorDestroyed()` and `PlaySfx()`
    /// (`None`: not a server, or the level still loading, `_suppressRemoting`)
    pub remoting: Option<RemotingHooks>,
    /// Each player's camera (`PlayerViewport::_cameraPos`; headless it only moves in `WarpCameraToTarget()`)
    pub cameras: [crate::actors::Vec2; 4],
    /// `_viewSize` (no view headless)
    pub view_size: (i32, i32),
    /// `_difficulty` as `jjDifficulty` has it: 0 easy, 1 normal, 2 hard
    pub difficulty: i32,
    /// What the game asks of its audio (off unless the game turns it on; see [`crate::sound`])
    pub sound: crate::sound::SoundQueue,
    /// Whether what scripts draw is kept (off for headless runs), and what they drew into the level last tick
    pub script_drawing: bool,
    /// `jjUseLayer8Speeds`: the sky scrolls for what the scripts draw on it (it stands still otherwise)
    pub layer8_speeds: bool,
    pub script_draws: Vec<crate::script::draw::Draw>,
    /// What the game's cameras need from the logic (off unless the game turns it on)
    pub camera_fx: CameraFx,
    /// `_levelTexts`
    pub level_texts: Vec<String>,
    /// The weapon section of the MLLE data, for the script
    pub mlle_weapons: Vec<u8>,
    /// What the conversion of the level left out, for its script
    pub original: Option<crate::content::level::OriginalData>,
    /// What the HUD shows of the logic (off unless the game turns it on)
    pub hud: HudQueue,
}

/// What `LevelHandler` hands its HUD (`ShowLevelText()`, `ShowCoins()`, `ShowGems()`)
#[derive(Clone, Debug, PartialEq)]
pub enum HudEvent {
    /// the text, whether it is a whole level text (which `GetLevelText()` translates, `_x(levelName, text)`), and
    /// its size (JJ2+ scripts' `STRING::Size`; 1 normally)
    LevelText { text: String, whole: bool, scale: f32 },
    Coins(i32),
    Gems(u8, i32),
}

/// The HUD's events, recorded for a game that draws a HUD (headless nothing is recorded)
#[derive(Default)]
pub struct HudQueue {
    pub enabled: bool,
    pub events: Vec<HudEvent>,
}

/// `PlayerViewport`'s `WarpCameraToTarget(fast)` and `ShakeCameraView(duration)`, by player index, recorded for
/// a game that moves its cameras (headless the camera only moves in a warp, so nothing is recorded)
#[derive(Default)]
pub struct CameraFx {
    pub enabled: bool,
    pub warps: Vec<(usize, bool)>,
    pub shakes: Vec<(usize, f32)>,
    /// `OverrideCameraView()` (`jjPLAYER::cameraFreeze()`): player, x, y (infinite: follows the player again, NaN:
    /// stays as it is), whether they are the view's top left corner, whether it jumps there (or eases)
    pub overrides: Vec<(usize, f32, f32, bool, bool)>,
}

/// `PlayerInput`: what the player's controls do this frame
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerInput {
    /// `PlayerAction` bits (the gamepad bits, 32 up, are never set headless)
    pub pressed: u64,
    pub pressed_last: u64,
    /// `RequiredMovement`
    pub movement: crate::actors::Vec2,
    /// `Frozen`, `FrozenMovement`: the weapon wheel holds the movement the player had when it opened
    pub frozen: bool,
    pub frozen_movement: crate::actors::Vec2,
}

/// `PlayerAction`
/// `ExitType`
pub mod exit_type {
    pub const NONE: u8 = 0;
    pub const NORMAL: u8 = 1;
    pub const WARP: u8 = 2;
    pub const BONUS: u8 = 3;
    pub const SPECIAL: u8 = 4;
    pub const BOSS: u8 = 5;
    pub const TYPE_MASK: u8 = 0x0f;
    pub const FROZEN: u8 = 0x40;
    pub const FAST_TRANSITION: u8 = 0x80;
}

pub mod action {
    pub const LEFT: u32 = 0;
    pub const RIGHT: u32 = 1;
    pub const UP: u32 = 2;
    pub const DOWN: u32 = 3;
    pub const BUTTSTOMP: u32 = 4;
    pub const FIRE: u32 = 5;
    pub const JUMP: u32 = 6;
    pub const RUN: u32 = 7;
    pub const CHANGE_WEAPON: u32 = 8;
    pub const MENU: u32 = 9;
    pub const CONSOLE: u32 = 10;
    pub const SWITCH_TO_BLASTER: u32 = 11;
    pub const SWITCH_TO_THUNDERBOLT: u32 = 20;
}

pub type Spawner = dyn FnMut(&mut Level, &ActivationDetails) -> Option<Box<DynActor>>;

/// `ILevelHandler::MainPlaneZ`
pub const MAIN_PLANE_Z: i32 = 500;
/// `ILevelHandler::SpritePlaneZ`
pub const SPRITE_PLANE_Z: i32 = 510;
/// `LevelHandler::ActivateTileRange`
pub const ACTIVATE_TILE_RANGE: i32 = 26;

impl Level {
    /// The ambient light the lighting pass uses (`LevelHandler::GetCombineAmbient()`): the viewport's, or as
    /// `jjWaterLighting` says in a level with a JJ2+ script; and whether it applies above the water too
    pub fn combine_ambient(&self, ambient: [f32; 4]) -> ([f32; 4], bool) {
        let (_, by, _, bh) = self.level_bounds;
        if self.script.is_none() || self.water_level >= (by + bh) as f32 {
            return (ambient, true);
        }
        match self.water_light_mode {
            // NONE: with water in the level it is shown at lighting 100
            0 => ([ambient[0], ambient[1], ambient[2], 1.0], false),
            // LAGUNICUS: lighting 100 above the water; below it darker the deeper the player is. Measured on JJ2+ 6.6d
            // (st201-st212): no change down to 16 tiles, about half as bright at 50 tiles
            3 => {
                let y = self.players.first().and_then(|&id| self.slots.get(id as usize)).and_then(|s| s.actor.as_deref()).map_or(0.0, |a| a.base().pos.y);
                let depth = y - self.water_level;
                ([ambient[0], ambient[1], ambient[2], (1.0 - (depth - 512.0) / 2048.0).clamp(0.0, 1.0)], false)
            }
            _ => (ambient, true),
        }
    }

    /// `GetLevelText(textId, index, delimiter)`: with an index, the `index`-th part between delimiters (not
    /// translated); without one (-1), the whole text. The bool tells which.
    pub fn get_level_text(&self, text_id: u32, index: i32, delimiter: char) -> (String, bool) {
        let Some(text) = self.level_texts.get(text_id as usize) else { return (String::new(), false) };
        if !text.is_empty() && index >= 0 {
            let (mut count, mut start) = (0, 0usize);
            for (i, c) in text.char_indices() {
                if c == delimiter {
                    // (`start = idx + 1`: the delimiters are one byte)
                    if count == index - 1 {
                        start = i + 1;
                    } else if count == index {
                        return (text.get(start..i).unwrap_or("").to_string(), false);
                    }
                    count += 1;
                }
            }
            return if count == index { (text.get(start..).unwrap_or("").to_string(), false) } else { (String::new(), false) };
        }
        (text.clone(), true)
    }

    /// `ShowLevelText(GetLevelText(textId, index, delimiter))`
    pub fn show_level_text(&mut self, text_id: u32, index: i32, delimiter: char) {
        self.show_level_text_scaled(text_id, index, delimiter, 1.0);
    }

    /// [`Self::show_level_text`] in a size (JJ2+ scripts' `STRING::Size`)
    pub fn show_level_text_scaled(&mut self, text_id: u32, index: i32, delimiter: char, scale: f32) {
        if self.hud.enabled {
            let (text, whole) = self.get_level_text(text_id, index, delimiter);
            self.hud.events.push(HudEvent::LevelText { text, whole, scale });
        }
    }

    /// `HandlePlayerCoins()` / `HandlePlayerGems()`: what the HUD shows of them
    pub fn hud_event(&mut self, e: HudEvent) {
        if self.hud.enabled {
            self.hud.events.push(e);
        }
    }

    /// Extended: `HandleDeflectPair(a, b)`: the deflect-projectiles game mode, ahead of both actors' own
    /// handlers - some projectiles destroy themselves on touching a player in theirs. `true` when the pair is
    /// dealt with.
    fn handle_deflect_pair(&mut self, a_id: ActorId, a: &mut DynActor, b: &mut DynActor) -> bool {
        if !b.is_enemy() {
            return false;
        }
        let b_deflected = b.enemy_data().is_some_and(|e| e.deflected_by.is_some());
        if let Some(player) = a.as_any().downcast_mut::<crate::actors::player::Player>() {
            if b_deflected {
                // a knocked-back projectile passes players by
                return true;
            }
            if b.is_deflectable() && player.can_deflect() {
                let x = player.base.pos.x;
                b.deflect(self, a_id, x);
                return true;
            }
            return false;
        }
        let by = if a.is_enemy() { a.enemy_data().and_then(|e| e.deflected_by) } else { None };
        if let (Some(by), false) = (by, b_deflected) {
            // it hits the first enemy it meets (an invulnerable one, another projectile included, is passed)
            if !b.base().has(state::IS_INVULNERABLE) {
                let mut p = self.take(by);
                crate::actors::decrease_health(b, self, crate::actors::enemies::DEFLECT_DAMAGE, p.as_deref_mut());
                if let Some(p) = p {
                    self.put(by, p);
                }
                crate::actors::decrease_health(a, self, i32::MAX, None);
            }
            return true;
        }
        false
    }

    /// `SetAmbientLight(player, value)` for the viewport's player (the first one; the port has one viewport).
    /// The player's own record (`SetCurrentAmbientLight()`) is the caller's.
    pub fn set_ambient_light(&mut self, player_index: usize, value: f32) {
        if player_index != 0 {
            return;
        }
        self.ambient_light_target = value;
        // the transition is skipped when it was changed at the beginning of the level
        if self.elapsed_frames < 60.0 * 0.25 {
            self.ambient_light_snap = true;
        }
    }

    /// `OnEmitLights()` of every actor, in the actor list's order (drawing only)
    pub fn collect_lights(&mut self, out: &mut Vec<crate::actors::LightEmitter>) {
        out.clear();
        for id in self.actors.clone() {
            if let Some(a) = self.actor(id) {
                a.emit_lights(out);
            }
        }
        for i in 0..self.objects.lights.len() {
            let (id, light) = self.objects.lights[i];
            if let Some(pos) = self.actor(id).map(|a| a.base().pos) {
                crate::script::object::emit_light(out, light, pos, self.elapsed_frames as u32 ^ (i as u32) << 8);
            }
        }
    }

    /// Extended: whether one of the optional gameplay modes ([`game_mode`]) is on
    pub fn has_mode(&self, mode: u64) -> bool {
        self.game_modes & mode != 0
    }

    pub fn new(tile_map: TileMap, events: EventMap, rng: RandomGenerator, gravity: f32, water_level: f32) -> Self {
        let generator_actors = vec![None; events.generators.len()];
        let mut level = Level {
            tile_map,
            collisions: BroadPhase::new(),
            rng,
            gravity,
            water_level,
            water_target: None,
            water_change_speed: 1.0,
            water_layer: 1,
            water_color_top: DEFAULT_WATER_COLOR,
            water_color_bottom: DEFAULT_WATER_COLOR,
            water_light_mode: 0,
            water_tick: 0,
            slots: Vec::new(),
            actors: Vec::new(),
            scene: Vec::new(),
            events,
            generator_actors,
            cheats_used: false,
            default_ambient_light: 1.0,
            elapsed_ms_begin: 0,
            elapsed_frames: 0.0,
            rollback_counts: (0, 0),
            checkpoint_created: false,
            checkpoint_frames: 0.0,
            weather: (0, 0),
            spawner: None,
            metadata_loader: None,
            metadata_cache: HashMap::new(),
            is_reforged: true,
            prefs: GamePrefs::default(),
            game_modes: 0,
            ambient_color: [1.0, 1.0, 1.0],
            ambient_light_target: 1.0,
            ambient_light_snap: true,
            level_bounds: (0, 0, 0, 0),
            players: Vec::new(),
            net_shots: Vec::new(),
            inputs: [PlayerInput::default(); MAX_PLAYER_INDEX],
            online_server: false,
            online_mode: 0,
            last_checkpoint_pos: Default::default(),
            last_checkpoint_light: 0.0,
            server_calls: Vec::new(),
            pickup_respawn_secs: 0,
            fast_ammo_respawn: false,
            fast_powerup_respawn: false,
            pickup_respawns: Vec::new(),
            friendly_fire: false,
            player_stacking: false,
            server: None,
            test_frame: 0,
            level_name: String::new(),
            default_next_level: String::new(),
            default_secret_level: String::new(),
            music_path: String::new(),
            next_level_type: exit_type::NONE,
            next_level_name: String::new(),
            next_level_time: 0.0,
            level_change: None,
            script: None,
            has_script: false,
            script_events: Vec::new(),
            display_name: String::new(),
            tileset_name: String::new(),
            palette: Vec::new(),
            palette_applied: None,
            glow_entries: Vec::new(),
            keys: Default::default(),
            mouse: (0, 0),
            objects: Default::default(),
            active_boss: None,
            lent: Vec::new(),
            destroy_on_put: Vec::new(),
            on_put: Vec::new(),
            remoting: None,
            cameras: [crate::actors::Vec2::default(); 4],
            view_size: (0, 0),
            script_drawing: false,
            layer8_speeds: false,
            script_draws: Vec::new(),
            difficulty: 1,
            sound: Default::default(),
            camera_fx: Default::default(),
            level_texts: Vec::new(),
            mlle_weapons: Vec::new(),
            original: None,
            hud: Default::default(),
        };
        // TileMap::GetLevelBounds(): the sprite layer's size
        if level.tile_map.sprite_layer >= 0 {
            let l = &level.tile_map.layers[level.tile_map.sprite_layer as usize];
            level.level_bounds = (0, 0, l.width * 32, l.height * 32);
        }
        level
    }

    /// `TileMap::GetLevelBounds().X`: the sprite layer's width in pixels
    pub fn tile_map_width(&self) -> i32 {
        if self.tile_map.sprite_layer < 0 {
            return 0;
        }
        self.tile_map.layers[self.tile_map.sprite_layer as usize].width * 32
    }

    /// `RequestMetadata(path)`
    pub fn request_metadata(&mut self, path: &str) -> Option<Rc<Metadata>> {
        if let Some(m) = self.metadata_cache.get(path) {
            return m.clone();
        }
        let m = self.metadata_loader.as_mut().and_then(|l| l(path));
        self.metadata_cache.insert(path.to_string(), m.clone());
        m
    }

    /// `ActorBase::PlaySfx()`: at the actor
    pub fn play_sfx(&mut self, base: &crate::actors::ActorBase, key: &str, gain: f32, pitch: f32) -> Option<crate::sound::SoundId> {
        self.play_actor_sfx(base, key, base.pos, false, gain, pitch)
    }

    /// `Player::PlayPlayerSfx()`: on the listener
    pub fn play_player_sfx(&mut self, base: &crate::actors::ActorBase, key: &str, gain: f32, pitch: f32) -> Option<crate::sound::SoundId> {
        self.play_actor_sfx(base, key, crate::actors::Vec2::default(), true, gain, pitch)
    }

    fn play_actor_sfx(&mut self, base: &crate::actors::ActorBase, key: &str, pos: crate::actors::Vec2, relative: bool, gain: f32, pitch: f32) -> Option<crate::sound::SoundId> {
        if let Some(h) = self.remoting {
            if base.metadata.as_ref().is_some_and(|m| m.sound_paths.contains_key(key)) {
                (h.sfx)(self, base.id, key, gain, pitch);
            }
        }
        if !self.sound.enabled {
            return None;
        }
        let m = base.metadata.as_ref()?;
        let known = m.sound_paths.contains_key(key);
        let set = crate::sound::SoundSet::Metadata(m.path.clone());
        self.sound.play(set, known, key, pos, relative, gain, pitch, self.water_level)
    }

    /// `LevelHandler::PlayCommonSfx()`
    pub fn play_common_sfx(&mut self, key: &str, pos: crate::actors::Vec2, gain: f32, pitch: f32) -> Option<crate::sound::SoundId> {
        if self.tile_map.remote.is_some() {
            self.tile_map.remote_push(crate::tiles::TileRemote::CommonSfx { key: key.to_string(), x: pos.x as i32, y: pos.y as i32, gain, pitch });
        }
        if !self.sound.enabled {
            return None;
        }
        let known = self.request_metadata("Common/Scenery").is_some_and(|m| m.sound_paths.contains_key(key));
        self.sound.play(crate::sound::SoundSet::Common, known, key, pos, false, gain, pitch, self.water_level)
    }

    /// `PlayerActionPressed(player, action)`
    /// `ActorBase::SendPacket()`: nothing outside an online server
    pub fn send_packet(&mut self, id: ActorId, data: &[u8]) {
        if let Some(h) = self.remoting {
            (h.rpc)(self, id, data);
        }
    }

    /// `CanPlayersCollide()`: players bump and stand on each other in a local game of more than one; an online
    /// server resolves them itself
    pub fn can_players_collide(&self) -> bool {
        !self.online_server && self.players.len() > 1
    }

    /// `GetHurtInvulnerableTime()`: online, 80 frames outside co-op
    pub fn hurt_invulnerable_time(&self) -> f32 {
        if self.online_server && self.online_mode != 8 { 80.0 } else { 180.0 }
    }

    /// `CanActivateSugarRush()`: online, only in co-op
    pub fn can_activate_sugar_rush(&self) -> bool {
        !self.online_server || self.online_mode == 8
    }

    /// `CanEventDisappear()`: dropped gems stay in an online treasure hunt (5, 6)
    pub fn can_event_disappear(&self, ty: crate::event_type::EventType) -> bool {
        !(self.online_server && ty == crate::event_type::EventType::GEM && matches!(self.online_mode, 5 | 6))
    }

    pub fn action_pressed(&self, index: usize, action: u32) -> bool {
        self.inputs[index].pressed & (1u64 << action) != 0
    }

    /// `PlayerActionHit(player, action)`: pressed this frame and not the last
    pub fn action_hit(&self, index: usize, action: u32) -> bool {
        let i = &self.inputs[index];
        i.pressed & (1u64 << action) != 0 && i.pressed_last & (1u64 << action) == 0
    }

    /// `PlayerHorizontalMovement()` / `PlayerVerticalMovement()`
    pub fn movement(&self, index: usize) -> crate::actors::Vec2 {
        let i = &self.inputs[index];
        if i.frozen {
            i.frozen_movement
        } else {
            i.movement
        }
    }

    /// `PlayerActionHit()`'s `isGamepad`: the action is pressed on a gamepad (bit 32 up)
    pub fn action_is_gamepad(&self, index: usize, action: u32) -> bool {
        self.inputs[index].pressed & (1u64 << (32 + action)) != 0
    }

    /// `IsPositionEmpty(self, aabb, params, &collider)`: also which solid object is in the way
    pub fn is_position_empty_collider(&mut self, actor: &mut DynActor, aabb: &Aabb, params: &mut TileCollisionParams) -> (bool, Option<ActorId>) {
        if !is_position_empty_tiles_mut(&mut self.tile_map, actor.base(), aabb, params, &mut self.rng) {
            return (false, None);
        }
        if !actor.base().has(state::COLLIDE_WITH_SOLID_OBJECTS) {
            return (true, None);
        }
        let downwards = params.downwards;
        let collider = std::cell::Cell::new(None);
        let lent = |level: &mut Level, me: Option<&mut DynActor>, l: &Lent| {
            let me = me.unwrap();
            let o = &l.base;
            if o.state & (state::IS_SOLID_OBJECT | state::IS_DESTROYED) != state::IS_SOLID_OBJECT {
                return true;
            }
            let m = me.base();
            if m.has(state::EXCLUDE_SIMILAR) && o.has(state::EXCLUDE_SIMILAR) {
                return true;
            }
            if m.has(state::COLLIDE_WITH_SOLID_OBJECTS_BELOW) && m.aabb_inner.b > (o.aabb_inner.t + o.aabb_inner.b) * 0.5 {
                return true;
            }
            // a player (not one-way) met by a solid object: the solid objects' handlers act on a player only
            // when it can break them and they are alive (else `ActorBase::OnHandleCollision()`, whose frozen-state
            // changes come only from shots), and the player's returns false for a non-enemy without doing
            // anything, so the player is the collider
            let can_break = l.can_break.unwrap_or_else(|| unimplemented!("IsPositionEmpty() meets actor {} while it runs a callback", o.id));
            assert!(!me.is_enemy() && (me.health() <= 0 || !can_break), "IsPositionEmpty() meets a player that can break the asking object");
            let _ = level;
            collider.set(Some(o.id));
            false
        };
        self.find_collision_actors_by_aabb_lent(Some(actor), aabb, lent, |level, me, other| {
            let me = me.unwrap();
            let o = other.base();
            if o.state & (state::IS_SOLID_OBJECT | state::IS_DESTROYED) != state::IS_SOLID_OBJECT {
                return true;
            }
            let m = me.base();
            if m.has(state::EXCLUDE_SIMILAR) && o.has(state::EXCLUDE_SIMILAR) {
                return true;
            }
            if m.has(state::COLLIDE_WITH_SOLID_OBJECTS_BELOW) && m.aabb_inner.b > (o.aabb_inner.t + o.aabb_inner.b) * 0.5 {
                return true;
            }
            if (other.solid_one_way() != Some(true) || downwards) && !me.on_handle_collision(other, level) && !other.on_handle_collision(me, level) {
                collider.set(Some(other.base().id));
                return false;
            }
            true
        });
        let collider = collider.get();
        (collider.is_none(), collider)
    }

    /// `EventSpawner::SpawnEvent(type, params, flags, x, y, z)`: an actor at the tile's centre, not added yet
    pub fn spawn_event(&mut self, ty: EventType, params: &[u8; 16], flags: u32, tx: i32, ty_: i32, z: i32) -> Option<Box<DynActor>> {
        let details = ActivationDetails { pos: (tx * 32 + 16, ty_ * 32 + 16, z), state: flags, ty, params: *params };
        let mut spawner = self.spawner.take()?;
        let actor = spawner(self, &details);
        self.spawner = Some(spawner);
        actor
    }

    /// `EventSpawner::SpawnEvent(type, params, flags, pos)` at a position in pixels, not added yet
    pub fn spawn_event_at(&mut self, ty: EventType, params: &[u8; 16], flags: u32, x: i32, y: i32, z: i32) -> Option<Box<DynActor>> {
        let details = ActivationDetails { pos: (x, y, z), state: flags, ty, params: *params };
        let mut spawner = self.spawner.take()?;
        let actor = spawner(self, &details);
        self.spawner = Some(spawner);
        actor
    }

    /// `ProcessEvents()` with the players at `positions`: actors far from every player go (unless they say
    /// otherwise), events around each player activate, then the generators run
    pub fn process_events_at(&mut self, positions: &[crate::actors::Vec2], time_mult: f32) {
        if !positions.is_empty() {
            // (activation zone, deactivation zone) per player, in tiles
            let zones: Vec<[(i32, i32, i32, i32); 2]> = positions
                .iter()
                .map(|p| {
                    let tx = p.x as i32 / 32;
                    let ty = p.y as i32 / 32;
                    let a = (tx - ACTIVATE_TILE_RANGE, ty - ACTIVATE_TILE_RANGE, tx + ACTIVATE_TILE_RANGE, ty + ACTIVATE_TILE_RANGE);
                    [a, (a.0 - 4, a.1 - 4, a.2 + 4, a.3 + 4)]
                })
                .collect();
            for k in 0..self.actors.len() {
                let id = self.actors[k];
                let mut a = self.take(id).expect("an actor is out of its slot at the frame's start");
                if a.base().state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
                    let (ox, oy) = a.base().origin_tile;
                    // `AABBi::Contains()`: edges included (`AABB<int>` has its own, unlike the float one)
                    let inside = zones.iter().any(|z| {
                        let d = z[1];
                        ox >= d.0 && ox <= d.2 && oy >= d.1 && oy <= d.3
                    });
                    if !inside && a.on_tile_deactivated(self) {
                        if a.base().has(state::IS_FROM_GENERATOR) {
                            self.reset_generator(ox, oy);
                        }
                        self.deactivate(ox, oy);
                        a.base_mut().state |= state::IS_DESTROYED;
                    }
                }
                self.put(id, a);
            }
            for z in &zones {
                let a = z[0];
                self.activate_events(a.0, a.1, a.2, a.3, true);
            }
            if !self.checkpoint_created {
                self.checkpoint_created = true;
                self.events.create_checkpoint_for_rollback();
                self.tile_map.create_checkpoint_for_rollback();
                self.script_event(crate::script::ScriptEvent::Begin, None);
            }
        }
        self.process_generators(time_mult);
    }

    /// `EventMap::ActivateEvents()`
    pub fn activate_events(&mut self, tx1: i32, ty1: i32, tx2: i32, ty2: i32, allow_async: bool) {
        let (w, h) = (self.events.width, self.events.height);
        let x1 = tx1.max(0);
        let x2 = tx2.min(w - 1);
        let y1 = ty1.max(0);
        let y2 = ty2.min(h - 1);
        for y in y1..=y2 {
            for x in x1..=x2 {
                let i = (x + y * w) as usize;
                let tile = self.events.layout[i];
                if !tile.is_event_active && tile.event != EventType::EMPTY {
                    self.events.layout[i].is_event_active = true;
                    if tile.event == EventType::AREA_WEATHER {
                        self.set_weather(tile.event_params[0], tile.event_params[1]);
                    } else if tile.event != EventType::GENERATOR {
                        let mut flags = state::IS_CREATED_FROM_EVENT_MAP | tile.event_flags;
                        if allow_async {
                            flags |= state::ASYNC;
                        }
                        if let Some(actor) = self.spawn_event(tile.event, &tile.event_params, flags, x, y, SPRITE_PLANE_Z) {
                            self.add_actor(actor);
                        }
                    }
                }
            }
        }
    }

    /// `LevelHandler::HandlePlayerDied(player)` for the player `id` (out of its slot: its callback is running),
    /// at `pos`: always true (a single player respawns at once)
    pub fn handle_player_died(&mut self, id: ActorId, index: usize, pos: crate::actors::Vec2) -> bool {
        if let Some(b) = self.active_boss {
            let mut boss = self.take(b).expect("the active boss is out of its slot");
            let gone = boss.on_player_died(self);
            self.put(b, boss);
            if gone {
                self.set_active_boss(None);
            }
            if self.players.iter().any(|&p| p != id) {
                unimplemented!("WarpToCheckpoint() for the other players");
            }
        }
        let (frames, actors) = (self.elapsed_frames, self.actors.len());
        self.rollback_to_checkpoint(id, index, pos);
        let ids = self.actors.clone();
        let gone = ids.into_iter().filter(|&a| self.actor(a).is_some_and(|a| a.base().has(state::IS_DESTROYED))).count();
        eprintln!(
            "player died at ({:.0}, {:.0}): frame {:.0} back to the checkpoint's {:.0}, {gone} of {actors} actors despawned, {} event tiles put back, {} respawned at once",
            pos.x, pos.y, frames, self.checkpoint_frames, self.rollback_counts.0, self.rollback_counts.1
        );
        true
    }

    /// `RollbackToCheckpoint(player)` (a local session)
    fn rollback_to_checkpoint(&mut self, id: ActorId, index: usize, pos: crate::actors::Vec2) {
        self.limit_camera_view(pos, 0, 0);
        self.warp_camera_to_target(index, pos, false);
        // despawn the actors made after the checkpoint
        for k in 0..self.actors.len() {
            let a_id = self.actors[k];
            let Some(mut a) = self.take(a_id) else {
                if a_id == id {
                    continue;
                }
                // the partner of the collision that killed the player at once (its death transition was
                // missing): decided from its snapshot, destroyed when it is put back
                let l = self.lent.iter().rev().find(|l| l.base.id == a_id).expect("an actor out of its slot that is not lent");
                let b = &l.base;
                if b.spawn_frames > self.checkpoint_frames && !b.has(state::PRESERVE_ON_ROLLBACK) {
                    if b.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
                        let (x, y) = b.origin_tile;
                        if b.has(state::IS_FROM_GENERATOR) {
                            self.reset_generator(x, y);
                        }
                        self.deactivate(x, y);
                    }
                    self.destroy_on_put.push(a_id);
                }
                continue;
            };
            let b = a.base_mut();
            if b.spawn_frames > self.checkpoint_frames && !b.has(state::PRESERVE_ON_ROLLBACK) {
                if b.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
                    let (x, y) = b.origin_tile;
                    let from_generator = b.has(state::IS_FROM_GENERATOR);
                    self.put(a_id, a);
                    if from_generator {
                        self.reset_generator(x, y);
                    }
                    self.deactivate(x, y);
                    a = self.take(a_id).unwrap();
                }
                a.base_mut().state |= state::IS_DESTROYED;
            }
            self.put(a_id, a);
        }
        self.rollback_counts = self.rollback_events();
        // Extended: the destructible tiles and triggers go back too (Resurrection leaves them as they are in
        // a local session), so a death resets the level as the enemies do
        self.tile_map.rollback_to_checkpoint();
        self.elapsed_frames = self.checkpoint_frames;
        // (the music; the caller tells the script)
    }

    /// `MpLevelHandler::RollbackLevelState()` without its packet: the events and the tile map back to the
    /// checkpoint, then the actors made after it despawned (called between frames, nothing is lent)
    pub fn rollback_level_state_mp(&mut self) {
        // the rollback brings every taken pickup back at once
        self.pickup_respawns.clear();
        let _ = self.rollback_events();
        self.tile_map.rollback_to_checkpoint();
        for k in 0..self.actors.len() {
            let a_id = self.actors[k];
            let Some(mut a) = self.take(a_id) else { continue };
            let b = a.base_mut();
            if b.spawn_frames > self.checkpoint_frames && !b.has(state::PRESERVE_ON_ROLLBACK) {
                if b.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
                    let (x, y) = b.origin_tile;
                    let from_generator = b.has(state::IS_FROM_GENERATOR);
                    self.put(a_id, a);
                    if from_generator {
                        self.reset_generator(x, y);
                    }
                    self.deactivate(x, y);
                    a = self.take(a_id).unwrap();
                }
                a.base_mut().state |= state::IS_DESTROYED;
            }
            self.put(a_id, a);
        }
    }

    /// `EventMap::RollbackToCheckpoint()`
    /// (the port's: how many tiles were put back and how many of those spawned at once, for the debug log)
    fn rollback_events(&mut self) -> (usize, usize) {
        let Some(mut r) = self.events.rollback.take() else { return (0, 0) };
        // the walk spawns actors, whose StoreTileEvent() calls go to a fresh list
        let saved = std::mem::take(&mut r.saved);
        let (restored, mut respawned) = (saved.len(), 0);
        self.events.rollback = Some(EventRollback { active: r.active.clone(), saved: Vec::new(), original: Vec::new() });
        let mut next = 0;
        let (w, h) = (self.events.width, self.events.height);
        for y in 0..h {
            for x in 0..w {
                let i = (x + y * w) as usize;
                let was_active = r.active[i];
                let respawn = was_active && !self.events.layout[i].is_event_active;
                if next < saved.len() && saved[next].0 == i as u32 {
                    let prev = saved[next].1;
                    let t = &mut self.events.layout[i];
                    t.event = prev.event;
                    t.event_flags = prev.event_flags;
                    t.event_params = prev.event_params;
                    next += 1;
                }
                self.events.layout[i].is_event_active = was_active;
                let tile = self.events.layout[i];
                if respawn && tile.event != EventType::EMPTY {
                    respawned += 1;
                    self.events.layout[i].is_event_active = true;
                    if tile.event == EventType::AREA_WEATHER {
                        self.set_weather(tile.event_params[0], tile.event_params[1]);
                    } else if tile.event != EventType::GENERATOR {
                        let flags = state::IS_CREATED_FROM_EVENT_MAP | tile.event_flags;
                        if let Some(actor) = self.spawn_event(tile.event, &tile.event_params, flags, x, y, MAIN_PLANE_Z) {
                            self.add_actor(actor);
                        }
                    }
                }
            }
        }
        // the checkpoint stays; its own values win over what the walk consumed
        let consumed = std::mem::take(&mut self.events.rollback.as_mut().unwrap().saved);
        let mut kept = EventRollback { active: r.active, saved, original: r.original };
        for (i, t) in consumed {
            kept.save(i, t);
        }
        self.events.original.clone_from(&kept.original);
        self.events.rollback = Some(kept);
        for g in &mut self.events.generators {
            g.time_left = 0.0;
        }
        (restored, respawned)
    }

    /// `EventMap::Deactivate()`
    pub fn deactivate(&mut self, x: i32, y: i32) {
        let e = &mut self.events;
        if x >= 0 && y >= 0 && y < e.height && x < e.width && e.layout[(x + y * e.width) as usize].event != EventType::EMPTY {
            e.layout[(x + y * e.width) as usize].is_event_active = false;
        }
    }

    /// Drops generator `g`'s reference to its actor
    pub fn reset_generator_actor(&mut self, g: usize) {
        self.set_generator_actor(g, None);
    }

    fn set_generator_actor(&mut self, g: usize, actor: Option<ActorId>) {
        if g >= self.generator_actors.len() {
            self.generator_actors.resize(g + 1, None);
        }
        if let Some(old) = std::mem::replace(&mut self.generator_actors[g], actor) {
            self.release(old);
        }
    }

    /// `EventMap::ResetGenerator()`: the generator's actor was deactivated, so it may spawn again at once
    pub fn reset_generator(&mut self, tx: i32, ty: i32) {
        let p = self.events.layout[(tx + ty * self.events.width) as usize].event_params;
        let idx = u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize;
        if idx >= self.events.generators.len() {
            return;
        }
        self.events.generators[idx].time_left = 0.0;
        self.set_generator_actor(idx, None);
    }

    /// `EventMap::ProcessGenerators()`
    pub fn process_generators(&mut self, time_mult: f32) {
        // (a script can make a tile a generator while the level runs: `jjEventSet()`)
        self.generator_actors.resize(self.events.generators.len(), None);
        for g in 0..self.events.generators.len() {
            let gen = &self.events.generators[g];
            if !self.events.layout[gen.event_pos as usize].is_event_active {
                self.events.generators[g].time_left -= time_mult;
                continue;
            }
            let alive = self.generator_actors[g].is_some_and(|id| self.slots[id as usize].actor.as_ref().expect("a generator's actor is gone").health() > 0);
            if alive {
                continue;
            }
            if gen.time_left <= 0.0 {
                let gen = &mut self.events.generators[g];
                let (event, delay) = (gen.event, gen.delay);
                let time_left = self.generator_delay(event, delay);
                let gen = &mut self.events.generators[g];
                gen.time_left = time_left;
                let (event, params, pos) = (gen.event, gen.event_params, gen.event_pos);
                let (x, y) = (pos % self.events.width, pos / self.events.width);
                let actor = self.spawn_event(event, &params, state::IS_FROM_GENERATOR, x, y, SPRITE_PLANE_Z);
                // (the assignment drops the previous actor after the new one is created, before it is added)
                self.set_generator_actor(g, None);
                if let Some(actor) = actor {
                    let id = self.add_actor(actor);
                    self.hold(id);
                    self.generator_actors[g] = Some(id);
                }
            } else {
                self.events.generators[g].time_left -= time_mult;
                self.set_generator_actor(g, None);
            }
        }
    }

    /// `EventMap::GetSpawnPosition(type)`: one of the player type's spawn points at random, (-1, -1) if none
    pub fn spawn_position(&mut self, player_type: i32) -> (f32, f32) {
        let bit = 1u8 << (player_type - 1);
        let count = self.events.spawn_points.iter().filter(|s| s.player_type_mask & bit != 0).count() as u32;
        if count > 0 {
            let selected = self.rng.next_range(0, count) as usize;
            if let Some(s) = self.events.spawn_points.iter().filter(|s| s.player_type_mask & bit != 0).nth(selected) {
                return s.pos;
            }
        }
        (-1.0, -1.0)
    }

    /// `EventMap::GetWarpTarget(id)`: one of the targets with the id at random, (-1, -1) if none
    pub fn warp_target(&mut self, id: u32) -> (f32, f32) {
        let count = self.events.warp_targets.iter().filter(|t| t.id as u32 == id).count() as u32;
        let selected = self.rng.next_range(0, count) as usize;
        self.events.warp_targets.iter().filter(|t| t.id as u32 == id).nth(selected).map_or((-1.0, -1.0), |t| t.pos)
    }

    /// `AddActor()`
    pub fn add_actor(&mut self, mut actor: Box<DynActor>) -> ActorId {
        let id = self.slots.len() as ActorId;
        actor.base_mut().id = id;
        if let Some(h) = self.remoting {
            (h.added)(self, actor.as_mut(), id);
        }
        self.scene.push(id);
        if !actor.base().has(state::FORCE_DISABLE_COLLISIONS) {
            anim::update_aabb(actor.as_mut());
            let aabb = actor.base().aabb;
            actor.base_mut().collision_proxy_id = self.collisions.create_proxy(&aabb, id);
        }
        self.slots.push(Slot { actor: Some(actor), refs: 1 });
        self.actors.push(id);
        id
    }

    /// Whether an actor still exists (a `weak_ptr` to it has not expired)
    pub fn is_alive(&self, id: ActorId) -> bool {
        self.slots.get(id as usize).is_some_and(|s| s.refs > 0)
    }

    /// The slot the next [`Level::add_actor`] gives
    pub fn next_actor_id(&self) -> ActorId {
        self.slots.len() as ActorId
    }

    /// `WarpCameraToTarget(player)`: the camera on the player
    pub fn warp_camera_to_target(&mut self, index: usize, pos: crate::actors::Vec2, fast: bool) {
        self.cameras[index] = pos;
        if self.camera_fx.enabled {
            self.camera_fx.warps.push((index, fast));
        }
    }

    /// `GetGeneratorDelay()`: frames a generator waits before its next item; on a server JJ2+'s FastAmmoRespawn
    /// and FastPowerupRespawn bring ammo and weapon power-ups back within 5 seconds
    /// `MpLevelHandler::ArePlayersHarmful()`: battle, team battle and CTF on a server
    pub fn players_harmful(&self) -> bool {
        self.online_server && matches!(self.online_mode, 1 | 2 | 7)
    }

    pub fn generator_delay(&self, event: crate::event_type::EventType, delay: u8) -> f32 {
        use crate::event_type::EventType as E;
        let mut t = delay as f32 * 60.0;
        if self.online_server && ((event == E::AMMO && self.fast_ammo_respawn) || (event == E::POWER_UP_WEAPON && self.fast_powerup_respawn)) {
            t = t.min(5.0 * 60.0);
        }
        t
    }

    /// `HandleEventConsumed()`: with PickupRespawnSecs, a pickup taken in a competitive mode comes back after a
    /// while (JJ2+ only regenerates Generator events, the default 0); gems stay taken in treasure hunts
    pub fn handle_event_consumed(&mut self, tx: i32, ty: i32) {
        use crate::event_type::EventType as E;
        if !self.online_server || self.pickup_respawn_secs == 0 || self.online_mode == 8 {
            return;
        }
        let tile = *self.events.tile(tx, ty);
        match tile.event {
            E::AMMO | E::FOOD | E::COIN | E::CARROT | E::CARROT_FLY | E::CARROT_INVINCIBLE | E::FAST_FIRE | E::STOPWATCH => {}
            E::GEM | E::GEM_RING => {
                if matches!(self.online_mode, 5 | 6) {
                    return;
                }
            }
            _ => return,
        }
        let original = self.events.original(tx, ty);
        self.pickup_respawns.push(server::PickupRespawn {
            x: tx,
            y: ty,
            event: tile.event,
            event_flags: tile.event_flags,
            event_params: tile.event_params,
            original,
            time_left: self.pickup_respawn_secs as f32 * 60.0,
        });
    }

    /// `ProcessPickupRespawns()`: like JJ2+'s regenerating blocks, nothing comes back while a player is close
    pub fn process_pickup_respawns(&mut self, positions: &[crate::actors::Vec2], time_mult: f32) {
        const MIN_DISTANCE: f32 = 128.0;
        let mut i = 0;
        while i < self.pickup_respawns.len() {
            let r = &mut self.pickup_respawns[i];
            r.time_left -= time_mult;
            if r.time_left > 0.0 {
                i += 1;
                continue;
            }
            let (cx, cy) = ((r.x as f32 + 0.5) * 32.0, (r.y as f32 + 0.5) * 32.0);
            if positions.iter().any(|p| ((p.x - cx) * (p.x - cx) + (p.y - cy) * (p.y - cy)).sqrt() < MIN_DISTANCE) {
                i += 1;
                continue;
            }
            // the tile goes back as it was, the next ProcessEvents() spawns it in range; one a script changed
            // meanwhile is left alone
            let r = self.pickup_respawns.remove(i);
            if self.events.tile(r.x, r.y).event == crate::event_type::EventType::EMPTY {
                self.events.store_tile_event(r.x, r.y, r.event, r.event_flags, Some(&r.event_params));
                self.events.set_original(r.x, r.y, r.original);
            }
        }
    }

    /// `SetWeather(type, intensity)`: a server sends a change on
    pub fn set_weather(&mut self, ty: u8, intensity: u8) {
        let changed = self.weather != (ty, intensity);
        self.weather = (ty, intensity);
        if changed && self.online_server {
            self.server_calls.push(server::ServerCall::Weather(ty, intensity));
        }
    }

    /// `LimitCameraView(player, playerPos, left, width)`: the bounds the players are held in (the views
    /// follow, drawing only)
    pub fn limit_camera_view(&mut self, pos: crate::actors::Vec2, left: i32, width: i32) {
        self.level_bounds.0 = left;
        self.level_bounds.2 = if width > 0 { width } else { self.tile_map_width() - left };
        if self.online_server {
            self.server_calls.push(server::ServerCall::Limit { pos, left, width });
        }
    }

    /// `ShakeCameraViewNear(pos, duration)`: the views of the players within 800 px shake
    pub fn shake_camera_view_near(&mut self, pos: crate::actors::Vec2, duration: f32) {
        if self.online_server {
            self.server_calls.push(server::ServerCall::ShakeNear { pos, duration });
        }
        if !self.camera_fx.enabled {
            return;
        }
        for k in 0..self.players.len() {
            let id = self.players[k];
            let Some(p) = self.actor(id).and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) else { continue };
            let (dx, dy) = (p.base.pos.x - pos.x, p.base.pos.y - pos.y);
            if (dx * dx + dy * dy).sqrt() <= 800.0 {
                let index = p.player_index;
                self.camera_fx.shakes.push((index, duration));
            }
        }
    }

    /// `_activeBoss = boss`: a `shared_ptr`, so the boss is held (a destroyed one stays in the scene until
    /// it is let go)
    pub fn set_active_boss(&mut self, boss: Option<ActorId>) {
        if let Some(b) = boss {
            self.hold(b);
        }
        if let Some(old) = std::mem::replace(&mut self.active_boss, boss) {
            self.release(old);
        }
    }

    /// Another reference to an actor (a `shared_ptr` copy)
    pub fn hold(&mut self, id: ActorId) {
        self.slots[id as usize].refs += 1;
    }

    /// A reference dropped; the last one destroys the actor, which leaves the scene
    pub fn release(&mut self, id: ActorId) {
        let slot = &mut self.slots[id as usize];
        slot.refs -= 1;
        if slot.refs == 0 {
            debug_assert!(slot.actor.is_some(), "the last reference to an actor dropped while it runs");
            let solid = slot.actor.as_ref().is_some_and(|a| a.carries_players());
            // the destructor (the actor is gone from its slot while it runs)
            if let Some(mut a) = slot.actor.take() {
                a.on_destroyed(self);
            }
            if solid {
                // ~SolidObjectBase(), ~Bridge(): no player carries it any more
                for pid in self.players.clone() {
                    match self.slots[pid as usize].actor.as_mut().and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) {
                        Some(p) => p.cancel_carrying_object(Some(id)),
                        None => unimplemented!("a solid object destroyed while a player is out of its slot"),
                    }
                }
            }
            if let Some(i) = self.scene.iter().position(|&s| s == id) {
                self.scene.swap_remove(i);
            }
        }
    }

    /// The actor in a slot; `None` when it is gone or running a callback (out of its slot)
    pub fn actor(&mut self, id: ActorId) -> Option<&mut DynActor> {
        self.slots.get_mut(id as usize).and_then(|s| s.actor.as_deref_mut())
    }

    /// Read-only [`Level::actor`]
    pub fn actor_ref(&self, id: ActorId) -> Option<&DynActor> {
        self.slots.get(id as usize).and_then(|s| s.actor.as_deref())
    }

    pub fn actor_count(&self) -> usize {
        self.actors.len()
    }

    /// Takes an actor out of its slot to run something on it with the level (put it back with [`Level::put_actor`])
    pub fn take_actor(&mut self, id: ActorId) -> Option<Box<DynActor>> {
        self.take(id)
    }

    pub fn put_actor(&mut self, id: ActorId, actor: Box<DynActor>) {
        self.put(id, actor)
    }

    fn take(&mut self, id: ActorId) -> Option<Box<DynActor>> {
        self.slots[id as usize].actor.take()
    }

    fn put(&mut self, id: ActorId, mut actor: Box<DynActor>) {
        if !self.destroy_on_put.is_empty() {
            if let Some(i) = self.destroy_on_put.iter().position(|&d| d == id) {
                self.destroy_on_put.swap_remove(i);
                actor.base_mut().state |= state::IS_DESTROYED;
            }
        }
        while let Some(i) = self.on_put.iter().position(|(d, _)| *d == id) {
            let (_, f) = self.on_put.remove(i);
            f(actor.as_mut());
        }
        self.slots[id as usize].actor = Some(actor);
    }

    /// Runs `f` on `id`: now when it is in its slot, else when it is put back
    pub fn with_actor_on_put(&mut self, id: ActorId, f: impl FnOnce(&mut DynActor) + 'static) {
        match self.actor(id) {
            Some(a) => f(a),
            None => self.on_put.push((id, Box::new(f))),
        }
    }

    /// `LevelHandler::AdvanceWaterTo()` (Extended): water set without "Instant" (the event or jjSetWaterLevel())
    /// moves towards its target as in JJ2, jjWaterChangeSpeed a tick, for JJ2's ticks up to `tick` (the script loop
    /// does it before each tick's objects and onMain(), as JJ2 does)
    pub fn advance_water_to(&mut self, tick: i32) {
        while self.water_tick < tick {
            let Some(target) = self.water_target else {
                self.water_tick = tick;
                break;
            };
            self.water_level = if self.water_level < target { (self.water_level + self.water_change_speed).min(target) } else { (self.water_level - self.water_change_speed).max(target) };
            if self.water_level == target {
                self.water_target = None;
            }
            self.water_tick += 1;
        }
    }

    /// The scene's update: the tile map, then each actor's `ActorRenderer::OnUpdate()` (the actor's
    /// `OnUpdate()` and its animation clock)
    pub fn update_scene(&mut self, time_mult: f32) {
        self.tile_map.update(time_mult, &mut self.rng);
        let mut i = 0;
        while i < self.scene.len() {
            let id = self.scene[i];
            let mut a = self.take(id).expect("an actor in the scene is out of its slot");
            let b = a.base_mut();
            b.frame_start_pos = b.pos;
            a.on_update(self, time_mult);
            if let Some(carry) = a.take_carry_update() {
                // a solid object moves the players it carries from its slot (they collide with it)
                self.put(id, a);
                crate::actors::solid::update_carried_players(self, id, carry);
                a = self.take(id).expect("a solid object left its slot");
            }
            anim::advance(a.as_mut(), self, time_mult);
            self.put(id, a);
            i += 1;
        }
    }

    /// `ResolveCollisions()`: destroyed actors leave `_actors`, moved ones update their proxy (swept over
    /// the frame's path), then the candidate pairs get their collision handlers
    pub fn resolve_collisions(&mut self, time_mult: f32) {
        let mut i = 0;
        while i < self.actors.len() {
            let id = self.actors[i];
            let mut a = self.take(id).expect("an actor is out of its slot at the end of the frame");
            if a.base().has(state::IS_DESTROYED) {
                if let Some(h) = self.remoting {
                    (h.destroyed)(self, id);
                }
                // a script object leaves what it was for its number (JJ2+, st177)
                if let Some(o) = a.as_any().downcast_ref::<crate::script::object::ScriptObject>() {
                    let n = o.obj.object_id as i32;
                    if n > 0 && self.objects.ids.get(n as usize).copied().flatten() == Some(id) {
                        self.objects.left.insert(n, o.obj.clone());
                    }
                }
                let proxy = a.base().collision_proxy_id;
                if proxy != NULL_NODE {
                    self.collisions.destroy_proxy(proxy);
                    a.base_mut().collision_proxy_id = NULL_NODE;
                }
                self.put(id, a);
                self.actors.swap_remove(i);
                self.release(id);
                continue;
            }
            if a.base().has(state::IS_DIRTY) && a.base().collision_proxy_id != NULL_NODE {
                anim::update_aabb(a.as_mut());
                let b = a.base_mut();
                let mut swept = b.aabb;
                let (dx, dy) = (b.pos.x - b.frame_start_pos.x, b.pos.y - b.frame_start_pos.y);
                if dx > 0.0 {
                    swept.l -= dx;
                } else {
                    swept.r -= dx;
                }
                if dy > 0.0 {
                    swept.t -= dy;
                } else {
                    swept.b -= dy;
                }
                let disp = crate::actors::Vec2::new(b.speed.x * time_mult, b.speed.y * time_mult);
                self.collisions.move_proxy(b.collision_proxy_id, &swept, disp);
                b.set(state::IS_DIRTY, false);
            }
            self.put(id, a);
            i += 1;
        }

        let deflect = self.has_mode(game_mode::DEFLECT_PROJECTILES);
        for (ia, ib) in self.collisions.collect_pairs() {
            let mut a = self.take(ia).expect("a paired actor is out of its slot");
            let mut b = self.take(ib).expect("a paired actor is out of its slot");
            debug_assert!(self.lent.is_empty());
            self.lent.push(Lent::of(a.as_mut()));
            self.lent.push(Lent::of(b.as_mut()));
            let both = a.base().state | b.base().state;
            if both & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) == state::COLLIDE_WITH_OTHER_ACTORS {
                // Extended: the deflect-projectiles mode goes by the hitboxes alone - a projectile's flame is
                // mostly see-through, so the per-pixel test can let one pass right through the enemy it hits
                let deflected = deflect
                    && anim::overlaps(&a.base().aabb_inner, &b.base().aabb_inner)
                    && (self.handle_deflect_pair(ia, a.as_mut(), b.as_mut()) || self.handle_deflect_pair(ib, b.as_mut(), a.as_mut()));
                if !deflected
                    && (anim::is_colliding_with(a.base(), b.base()) || has_crossed_over(a.base(), b.base()) || has_crossed_over(b.base(), a.base()))
                    && !a.on_handle_collision(b.as_mut(), self)
                {
                    b.on_handle_collision(a.as_mut(), self);
                }
            }
            self.lent.clear();
            self.put(ia, a);
            self.put(ib, b);
        }
        self.collisions.finish_pairs();
    }

    /// The proxies whose fat box overlaps `aabb`, in the tree's query order. The C++ runs its callbacks
    /// during the traversal; collecting first is the same as long as they do not change the tree, which
    /// no callback does (spawned actors are added after the queries that spawn them return).
    fn candidates(&self, aabb: &Aabb) -> Vec<ActorId> {
        let mut out = Vec::new();
        self.collisions.query(aabb, |p| {
            out.push(self.collisions.user_data(p));
            true
        });
        out
    }

    /// `BroadcastTriggeredEvent(initiator, eventType, eventParams)`, past the level-wide cases: each actor's
    /// `OnTriggeredEvent()`, in `_actors` order (the initiator, out of its slot, has none to run)
    pub fn broadcast_triggered_event(&mut self, ty: crate::event_type::EventType, params: &[u8]) {
        let mut i = 0;
        while i < self.actors.len() {
            let id = self.actors[i];
            if let Some(mut a) = self.take(id) {
                a.on_triggered_event(self, ty, params);
                self.put(id, a);
            }
            i += 1;
        }
    }

    /// Lets the queries made until `unlend()` see `a`, whose callback (out of its slot) calls another actor
    pub fn lend(&mut self, a: &mut DynActor) {
        self.lent.push(Lent::of(a));
    }

    /// The type of the player `id`, from its slot or, while it runs a callback, its snapshot
    pub fn player_type_of(&mut self, id: ActorId) -> Option<u8> {
        if let Some(a) = self.actor(id) {
            return a.as_any().downcast_mut::<crate::actors::player::Player>().map(|p| p.player_type);
        }
        self.lent.iter().rev().find(|l| l.base.id == id).and_then(|l| l.player_type)
    }

    /// The snapshot of the lent actor `id`, the newest if lent more than once
    pub fn lent_base(&self, id: ActorId) -> Option<&crate::actors::ActorBase> {
        self.lent.iter().rev().find(|l| l.base.id == id).map(|l| &l.base)
    }

    pub fn unlend(&mut self) {
        self.lent.pop().expect("nothing is lent");
    }

    /// `FindCollisionActorsByAABB(self, aabb, callback)`: the callback gets `me` and the actor found; it
    /// returns `false` to stop
    pub fn find_collision_actors_by_aabb(
        &mut self,
        me: Option<&mut DynActor>,
        aabb: &Aabb,
        callback: impl FnMut(&mut Level, Option<&mut DynActor>, &mut DynActor) -> bool,
    ) {
        self.find_collision_actors_by_aabb_lent(me, aabb, |_, _, l| unimplemented!("a query that meets actor {} while it runs a callback", l.base.id), callback)
    }

    /// `find_collision_actors_by_aabb()`, where `lent(level, me, snapshot)` stands in for the callback for an
    /// actor out of reach (a collision pair's partner) that the query finds
    pub fn find_collision_actors_by_aabb_lent(
        &mut self,
        mut me: Option<&mut DynActor>,
        aabb: &Aabb,
        mut lent: impl FnMut(&mut Level, Option<&mut DynActor>, &Lent) -> bool,
        mut callback: impl FnMut(&mut Level, Option<&mut DynActor>, &mut DynActor) -> bool,
    ) {
        let me_id = me.as_ref().map_or(NO_ACTOR, |m| m.base().id);
        for id in self.candidates(aabb) {
            if id == me_id {
                continue;
            }
            let Some(mut other) = self.take(id) else {
                // an actor whose callback is running (a collision pair's partner, or the asking actor of an
                // outer query): the query sees the snapshot of it from the callback's start
                let l = self.lent.iter().rev().find(|l| l.base.id == id).expect("a query found an actor that is running a callback").clone();
                let o = &l.base;
                if o.state & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) == state::COLLIDE_WITH_OTHER_ACTORS
                    && anim::is_colliding_with_aabb(o, aabb)
                    && !lent(self, me.as_deref_mut(), &l)
                {
                    break;
                }
                continue;
            };
            let o = other.base();
            let go = if o.state & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) == state::COLLIDE_WITH_OTHER_ACTORS
                && anim::is_colliding_with_aabb(o, aabb)
            {
                // both are out of their slots while the callback runs: a nested query sees them as lent
                let n = self.lent.len();
                if let Some(m) = me.as_deref_mut() {
                    self.lent.push(Lent::of(m));
                }
                self.lent.push(Lent::of(other.as_mut()));
                let go = callback(self, me.as_deref_mut(), other.as_mut());
                self.lent.truncate(n);
                go
            } else {
                true
            };
            self.put(id, other);
            if !go {
                break;
            }
        }
    }

    /// `FindCollisionActorsByRadius(x, y, radius, callback)`: the callback gets `me` and the actor found,
    /// `None` when the actor found is `me` itself (the C++ query does not leave the asking actor out)
    pub fn find_collision_actors_by_radius(
        &mut self,
        me: Option<&mut DynActor>,
        x: f32,
        y: f32,
        radius: f32,
        callback: impl FnMut(&mut Level, Option<&mut DynActor>, Option<&mut DynActor>) -> bool,
    ) {
        self.find_collision_actors_by_radius_lent(me, x, y, radius, |_| false, callback)
    }

    /// `FindCollisionActorsByRadius()` for a callback that adds actors (the C++ walks the tree while the
    /// callback runs, so what it adds changes the rest of the walk): `me` (out of its slot) asks, and the
    /// callback gets each other actor hit, by id, with the level. Actors out of their slots are skipped:
    /// the callers act on enemies only, which are never lent while `me` runs.
    pub fn find_collision_actors_by_radius_live(&mut self, me: ActorId, x: f32, y: f32, radius: f32, mut callback: impl FnMut(&mut Level, ActorId) -> bool) {
        let aabb = Aabb { l: x - radius, t: y - radius, r: x + radius, b: y + radius };
        let radius_squared = radius * radius;
        let mut stack = vec![self.collisions.query_root()];
        while let Some(p) = self.collisions.query_next(&aabb, &mut stack) {
            let id = self.collisions.user_data(p);
            if id == me {
                continue;
            }
            let Some(a) = self.actor(id) else { continue };
            let a = a.base();
            if a.state & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) != state::COLLIDE_WITH_OTHER_ACTORS {
                continue;
            }
            let cx = crate::actors::clamp(x, a.aabb.l, a.aabb.r);
            let cy = crate::actors::clamp(y, a.aabb.t, a.aabb.b);
            let (dx, dy) = (x - cx, y - cy);
            if dx * dx + dy * dy >= radius_squared {
                continue;
            }
            if !callback(self, id) {
                break;
            }
        }
    }

    /// The radius query, where `passes_over` says of an actor whose callback is running (out of its slot)
    /// that the callback would do nothing with it, so the query may skip it; any other lent actor hit panics
    pub fn find_collision_actors_by_radius_lent(
        &mut self,
        mut me: Option<&mut DynActor>,
        x: f32,
        y: f32,
        radius: f32,
        passes_over: impl Fn(&Lent) -> bool,
        mut callback: impl FnMut(&mut Level, Option<&mut DynActor>, Option<&mut DynActor>) -> bool,
    ) {
        let aabb = Aabb { l: x - radius, t: y - radius, r: x + radius, b: y + radius };
        let radius_squared = radius * radius;
        let me_id = me.as_ref().map_or(NO_ACTOR, |m| m.base().id);
        let hit = |a: &crate::actors::ActorBase| {
            if a.state & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) != state::COLLIDE_WITH_OTHER_ACTORS {
                return false;
            }
            let cx = crate::actors::clamp(x, a.aabb.l, a.aabb.r);
            let cy = crate::actors::clamp(y, a.aabb.t, a.aabb.b);
            let (dx, dy) = (x - cx, y - cy);
            dx * dx + dy * dy < radius_squared
        };
        for id in self.candidates(&aabb) {
            let go = if id == me_id {
                let m = me.as_deref_mut().unwrap();
                if hit(m.base()) { callback(self, Some(m), None) } else { true }
            } else {
                let Some(mut other) = self.take(id) else {
                    // an actor whose callback is running: only one the query would pass over can be skipped
                    let l = self.lent.iter().rev().find(|l| l.base.id == id).expect("a query found an actor that is running a callback");
                    assert!(passes_over(l) || !hit(&l.base), "a radius query meets actor {id} while it runs a callback");
                    continue;
                };
                let go = if hit(other.base()) {
                    // both are out of their slots while the callback runs: a nested query sees them as lent
                    let n = self.lent.len();
                    if let Some(m) = me.as_deref_mut() {
                        self.lent.push(Lent::of(m));
                    }
                    self.lent.push(Lent::of(other.as_mut()));
                    let go = callback(self, me.as_deref_mut(), Some(other.as_mut()));
                    self.lent.truncate(n);
                    go
                } else {
                    true
                };
                self.put(id, other);
                go
            };
            if !go {
                break;
            }
        }
    }
}

impl Level {
    /// `_isReforged` and `GetGravity()`: the engine's 0.3, or 0.8 of it without Reforged
    pub fn set_reforged(&mut self, reforged: bool) {
        self.is_reforged = reforged;
        self.gravity = if reforged { 0.3 } else { 0.3 * 0.8 };
    }
}

impl World for Level {
    fn gravity(&self) -> f32 {
        self.gravity
    }
    fn water_level(&self) -> f32 {
        self.water_level
    }
    fn is_reforged(&self) -> bool {
        self.is_reforged
    }
    fn rng(&mut self) -> &mut RandomGenerator {
        &mut self.rng
    }
    fn as_level(&mut self) -> Option<&mut Level> {
        Some(self)
    }

    /// `IsPositionEmpty()`: the tiles (destructive: a weapon's query breaks them), then the solid objects
    fn is_position_empty(&mut self, actor: &mut DynActor, aabb: &Aabb, params: &mut TileCollisionParams) -> bool {
        self.is_position_empty_collider(actor, aabb, params).0
    }
}

#[cfg(test)]
mod hud_tests {
    use super::{HudEvent, Level};

    fn trainer() -> Option<(crate::game::LevelLoader, crate::game::LevelInit)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        if !dir.join("Cache/Episodes/prince/trainer.j2l").is_file() {
            return None;
        }
        Some((crate::game::LevelLoader::new(&dir, false), crate::game::LevelInit::new_game("prince/trainer", 1)))
    }

    #[test]
    fn level_text_parts() {
        let Some((loader, init)) = trainer() else { return };
        let mut lvl: Level = loader.start(&init, crate::game::seeded_rng(), 0).unwrap();
        lvl.level_texts = vec!["whole".into(), "a|bb|ccc".into(), String::new()];
        assert_eq!(lvl.get_level_text(0, -1, '\0'), ("whole".to_string(), true));
        assert_eq!(lvl.get_level_text(1, 0, '|').0, "a");
        assert_eq!(lvl.get_level_text(1, 1, '|').0, "bb");
        assert_eq!(lvl.get_level_text(1, 2, '|').0, "ccc");
        assert_eq!(lvl.get_level_text(1, 3, '|').0, "");
        assert_eq!(lvl.get_level_text(2, 0, '|'), (String::new(), true));
        assert_eq!(lvl.get_level_text(9, -1, '|'), (String::new(), false));
    }

    /// The tutorial's signs and pickups reach the HUD when it listens, and nothing is recorded when it doesn't
    #[test]
    fn tutorial_hud_events() {
        let Some((loader, init)) = trainer() else { return };
        let input = crate::level::frame::TestInput { spans: vec![(30, 1500, (1 << 1) | (1 << 5))], ..Default::default() };
        let mut seen = Vec::new();
        for enabled in [false, true] {
            let mut lvl = loader.start(&init, crate::game::seeded_rng(), 0).unwrap();
            lvl.hud.enabled = enabled;
            let mut events = Vec::new();
            for _ in 0..1500 {
                lvl.run_frame(&input, 1.0);
                events.append(&mut lvl.hud.events);
            }
            seen.push(events);
        }
        assert!(seen[0].is_empty());
        let texts: Vec<_> = seen[1].iter().filter_map(|e| if let HudEvent::LevelText { text, .. } = e { Some(text.as_str()) } else { None }).collect();
        assert!(texts.iter().any(|t| t.contains("Welcome to Jazz Jackrabbit 2")), "{texts:?}");
        // the first castle's gems as they are picked up
        let init = crate::game::LevelInit::new_game("prince/01_castle1", 1);
        let Ok(mut lvl) = loader.start(&init, crate::game::seeded_rng(), 0) else { return };
        lvl.hud.enabled = true;
        let input = crate::level::frame::TestInput { spans: vec![(1, 900, (1 << 1) | (1 << 5))], ..Default::default() };
        let mut gems = Vec::new();
        for _ in 0..900 {
            lvl.run_frame(&input, 1.0);
            gems.extend(lvl.hud.events.drain(..).filter(|e| matches!(e, HudEvent::Gems(..) | HudEvent::Coins(_))));
        }
        let p = lvl.actor(lvl.players[0]).and_then(|a| a.as_any().downcast_ref::<crate::actors::player::Player>()).map(|p| (p.gems, p.coins));
        eprintln!("{gems:?} {p:?}");
        if let Some((g, c)) = p {
            // each pickup told the HUD the new count
            let last_gems = gems.iter().rev().find_map(|e| if let HudEvent::Gems(0, n) = e { Some(*n) } else { None });
            assert_eq!(last_gems.unwrap_or(0), g[0]);
            let last_coins = gems.iter().rev().find_map(|e| if let HudEvent::Coins(n) = e { Some(*n) } else { None });
            assert_eq!(last_coins.unwrap_or(0), c);
        }
    }
}
