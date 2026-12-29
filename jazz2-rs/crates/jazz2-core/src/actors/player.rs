//! `Player` (Jazz2/Actors/Player.cpp): the player's movement, animation and the area events it reads.
//!
//! Ported so far: the update order of `OnUpdate()`, the physics (`OnUpdatePhysics()`), walking, running,
//! jumping, crouching, looking up, the buttstomp, the special jumps (copter, double jump, uppercut,
//! sidekick), hooks and vines, water, the timers, the floor/ceiling/wall callbacks with the ledge climb,
//! the animation choice with its transitions, and the area events that need nothing else. Both the
//! Reforged and the original ("Legacy") movement are here where the C++ has them; the headless runs are
//! Reforged unless `JAZZ2_REFORGED=0`.
//!
//! Not yet (each one panics, so a run that needs it says so): weapons, taking damage and dying, solid
//! objects to push and carry, springs, poles, tubes, warps, morphing, modifiers (airboard, copter),
//! more than one player, and the area events that talk to other systems (texts, triggers, the boss).

use super::explosion::{Explosion, ExplosionType};
use super::movement::{self, MoveType};
use super::{anim, clamp, cmax, cmin, on_activated, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2, World};
use crate::content::level::{destruct_type, SuspendType};
use crate::event_type::EventType;
use crate::level::{action, GamePrefs, Level};
use crate::tiles::{Aabb, TileCollisionParams};
use crate::sound::{SoundCmd, SoundId};

/// `AnimState`
pub mod anim_state {
    pub const IDLE: i32 = 0x0000_0000;
    pub const WALK: i32 = 0x0000_0001;
    pub const RUN: i32 = 0x0000_0002;
    pub const DASH: i32 = 0x0000_0003;
    pub const DASH_JUMP: i32 = DASH | JUMP;
    pub const JUMP: i32 = 0x0000_0004;
    pub const FALL: i32 = 0x0000_0008;
    pub const HOOK: i32 = 0x0000_000c;
    pub const SHOOT: i32 = 0x0000_0010;
    pub const CROUCH: i32 = 0x0000_0020;
    pub const LOOKUP: i32 = 0x0000_0040;
    pub const DIZZY: i32 = 0x0000_0080;
    pub const BUTTSTOMP: i32 = 0x0000_0100;
    pub const UPPERCUT: i32 = 0x0000_0200;
    pub const AIRBOARD: i32 = 0x0000_0400;
    pub const HURT: i32 = 0x0000_0800;
    pub const SWIM: i32 = 0x0000_1000;
    pub const COPTER: i32 = 0x0000_2000;
    pub const PUSH: i32 = 0x0000_4000;
    pub const SWING: i32 = 0x0000_8000;
    pub const FREEFALL: i32 = 0x0001_0000;
    pub const LIFT: i32 = 0x0002_0000;
    pub const SPRING: i32 = 0x0004_0000;
    pub const TRANSITION_RUN_TO_IDLE: i32 = 0x4000_0000;
    pub const TRANSITION_RUN_TO_DASH: i32 = 0x4000_0001;
    pub const TRANSITION_FALL_TO_IDLE: i32 = 0x4000_0002;
    pub const TRANSITION_IDLE_TO_JUMP: i32 = 0x4000_0003;
    pub const TRANSITION_SHOOT_TO_IDLE: i32 = 0x4000_0004;
    pub const TRANSITION_HOOK_SHOOT_TO_HOOK: i32 = 0x4000_0005;
    pub const TRANSITION_COPTER_SHOOT_TO_COPTER: i32 = 0x4000_0006;
    pub const TRANSITION_UPPERCUT_A: i32 = 0x4000_0007;
    pub const TRANSITION_UPPERCUT_B: i32 = 0x4000_0008;
    pub const TRANSITION_UPPERCUT_END: i32 = 0x4000_0009;
    pub const TRANSITION_FROM_FROG: i32 = 0x4000_0040;
    pub const TRANSITION_BUTTSTOMP_START: i32 = 0x4000_000a;
    pub const TRANSITION_WARP_IN: i32 = 0x4000_0013;
    pub const TRANSITION_WARP_OUT: i32 = 0x4000_0014;
    pub const TRANSITION_POLE_H: i32 = 0x4000_000B;
    pub const TRANSITION_POLE_V: i32 = 0x4000_000C;
    pub const TRANSITION_POLE_H_SLOW: i32 = 0x4000_000D;
    pub const TRANSITION_POLE_V_SLOW: i32 = 0x4000_000E;
    pub const TRANSITION_END_OF_LEVEL: i32 = 0x4000_0016;
    pub const TRANSITION_WARP_IN_FREEFALL: i32 = 0x4000_0017;
    pub const TRANSITION_WARP_OUT_FREEFALL: i32 = 0x4000_0018;
    pub const TRANSITION_DASH_TO_IDLE: i32 = 0x4000_0020;
    pub const TRANSITION_BUTTSTOMP_END: i32 = 0x4000_0022;
    pub const TRANSITION_LIFT_START: i32 = 0x4000_0023;
    pub const TRANSITION_LIFT_END: i32 = 0x4000_0024;
    pub const TRANSITION_LEDGE: i32 = 0x4000_0025;
    pub const TRANSITION_LEDGE_CLIMB: i32 = 0x4000_0026;
    pub const TRANSITION_DEATH: i32 = 0x4000_000F;
    pub const TRANSITION_FALL_SHOOT_TO_FALL: i32 = 0x4000_0030;
    /// `CompositeAnimMask` (Player.cpp)
    pub const COMPOSITE_MASK: i32 = 0xFFF8_3F60u32 as i32;
    /// The first `IdleBoredN` transition
    pub const IDLE_BORED_1: i32 = 536_870_944;
}
use anim_state as st;

/// `PlayerType`
pub mod player_type {
    pub const JAZZ: u8 = 1;
    pub const SPAZ: u8 = 2;
    pub const LORI: u8 = 3;
    pub const FROG: u8 = 4;
    pub const SPECTATE: u8 = 255;
}
use player_type as pt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialMove {
    None,
    Buttstomp,
    Uppercut,
    Sidekick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    None,
    Airboard,
    Copter,
    LizardCopter,
}

// Movement constants (Player.h)
const MAX_DASHING_SPEED: f32 = 9.0;
const MAX_RUNNING_SPEED: f32 = 4.0;
const MAX_VINE_SPEED: f32 = 2.0;
const MAX_DIZZY_SPEED: f32 = 2.4;
const MAX_SHALLOW_WATER_SPEED: f32 = 3.6;
const ACCELERATION: f32 = 0.2;
const DECELERATION: f32 = 0.22;
const MAX_PUSHING_SPEED: f32 = 1.0;

pub(crate) const LEGACY_FRAME_RATE_SCALE: f32 = 70.0 / 60.0;
const LEGACY_FRAME_RATE_SCALE_SQR: f32 = LEGACY_FRAME_RATE_SCALE * LEGACY_FRAME_RATE_SCALE;
const LEGACY_PUSH_SPEED: f32 = 0.375 * LEGACY_FRAME_RATE_SCALE;
/// `LegacyEnemyStompBounce`
const LEGACY_ENEMY_STOMP_BOUNCE: f32 = 13.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_WALK_SPEED: f32 = 4.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_DASH_SPEED: f32 = 16.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_WALK_ACCEL: f32 = (12000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_DASH_ACCEL: f32 = (24000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_WALK_DECEL: f32 = (8000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_DASH_DECEL: f32 = (28000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_SLIDE_WALK_DECEL: f32 = (4000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_SLIDE_DASH_DECEL: f32 = (12000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_SLIDE_WALK_DECEL_STEP: f32 = (800.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_SLIDE_DASH_DECEL_STEP: f32 = (2500.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_DASH_GRACE_TICKS: f32 = 16.0 / LEGACY_FRAME_RATE_SCALE;
const LEGACY_SPEED_JUMP_SCALE: f32 = 0.25;
const LEGACY_RISE_GRAVITY: f32 = 0.375 * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_RISE_GRAVITY_RELEASED: f32 = 0.875 * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_RISE_GRAVITY_RELEASED_NEAR_APEX: f32 = 0.625 * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_RISE_BRAKE_EASE_SPEED: f32 = 1.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_FALL_GRAVITY: f32 = 0.125 * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_WATER_GRAVITY: f32 = (1024.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_APPLIED_SPEED_CAP: f32 = 8.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_RISE_SPEED_CAP: f32 = LEGACY_APPLIED_SPEED_CAP;
const LEGACY_VERTICAL_SPEED_LIMIT: f32 = 32.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_LANDING_TOLERANCE: f32 = 20.0;
const LEGACY_FALL_SPEED_CAP: f32 = 12.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_BUTTSTOMP_SPEED: f32 = 10.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_BUTTSTOMP_DRIFT_SPEED: f32 = (12000.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE;
const LEGACY_VINE_SPEED: f32 = 2.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_COPTER_DESCENT_SPEED: f32 = 1.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_DOUBLE_JUMP_SPEED: f32 = 8.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_DOUBLE_JUMP_WINDOW_TIME: f32 = 30.0 / LEGACY_FRAME_RATE_SCALE;
const LEGACY_UPPERCUT_SPEED: f32 = 6.59375 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_UPPERCUT_GRAVITY: f32 = (2048.0 / 65536.0) * LEGACY_FRAME_RATE_SCALE_SQR;
const LEGACY_UPPERCUT_TICKS: f32 = 30.0 / LEGACY_FRAME_RATE_SCALE;
const LEGACY_SPAZ_SIDEKICK_SPEED: f32 = 16.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_SPAZ_SIDEKICK_DISTANCE: f32 = 440.0;
const LEGACY_LORI_SIDEKICK_DISTANCE: f32 = 204.75;
const LEGACY_LORI_KICK_RAMP: f32 = 0.25 * LEGACY_FRAME_RATE_SCALE * LEGACY_FRAME_RATE_SCALE * LEGACY_FRAME_RATE_SCALE;
const LEGACY_LORI_SIDEKICK_SPEED: f32 = 42.25 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_FLOAT_UP_SPEED: f32 = 8.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_WIND_FACTOR: f32 = 0.5 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_BELT_FACTOR: f32 = 1.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_ACC_BELT_SPEED: f32 = 1.5 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_ACC_BELT_STEP: f32 = 0.5 * LEGACY_FRAME_RATE_SCALE_SQR;
const SHIELD_DISABLED: f32 = -1_000_000_000_000.0;

/// `GetCharacterTraits(type)`: the metadata and the number of bored idle animations
fn character_traits(ty: u8) -> (&'static str, i32) {
    match ty {
        pt::JAZZ => ("Interactive/PlayerJazz", 5),
        pt::SPAZ => ("Interactive/PlayerSpaz", 4),
        pt::LORI => ("Interactive/PlayerLori", 3),
        pt::FROG => ("Interactive/PlayerFrog", 0),
        _ => ("Interactive/PlayerJazz", 0),
    }
}

// The transition callbacks (`SetTransition(..., [this]() { ... })`) by id
const CB_BUTTSTOMP_START: u32 = 1;
const CB_LIFT_END: u32 = 2;
const CB_IDLE_TRANSITION_END: u32 = 3;
const CB_DASH_TO_IDLE_END: u32 = 4;
const CB_LEDGE_END: u32 = 5;
const CB_BUTTSTOMP_END: u32 = 6;
const CB_LEDGE_CLIMB_END: u32 = 7;
const CB_JAZZ_UPPERCUT: u32 = 8;
const CB_SPAZ_SIDEKICK: u32 = 9;
const CB_LORI_SIDEKICK: u32 = 10;
const CB_FROG_TONGUE: u32 = 11;
const CB_WARP_IN_END: u32 = 12;
const CB_WARP_OUT_END: u32 = 13;
const CB_HURT_END: u32 = 14;
const CB_DEATH_END: u32 = 15;
/// the level-exit transition's end: `_levelExiting = Ready` (and the sprite hidden)
const CB_LEVEL_EXIT_END: u32 = 16;
/// a pole transition's end: `NextPoleStage(horizontal, positive, stagesLeft, lastSpeed)` with the arguments in `pole`
const CB_POLE_STAGE: u32 = 17;
/// the end of a morph's transition: control comes back
const CB_MORPH_END: u32 = 18;
const CB_DELAYED_SPAWN_END: u32 = 19;
const CB_DELAYED_SPAWN_FROZEN_END: u32 = 20;
/// A frog's death: back in the original character, then `OnPerishInner()`
const CB_FROG_PERISH: u32 = 21;
const TRANSFORM_FROG_FROM_JAZZ: i32 = 0x6000_0000;
const TRANSFORM_FROG_FROM_SPAZ: i32 = 0x6000_0001;
const TRANSFORM_FROG_FROM_LORI: i32 = 0x6000_0002;

/// The arguments of the next `NextPoleStage()` (the C++ callbacks capture them)
#[derive(Clone, Copy, Debug, Default)]
pub struct PoleStage {
    pub horizontal: bool,
    pub positive: bool,
    pub stages_left: i32,
    pub last_speed: f32,
}

const LEGACY_POLE_LAUNCH_BONUS: f32 = 15.625 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_H_POLE_LAUNCH_SCALE: f32 = 3.0;
const LEGACY_H_POLE_MAX_LAUNCH: f32 = 20.0 * LEGACY_FRAME_RATE_SCALE;
const LEGACY_H_POLE_MIN_LAUNCH: f32 = 8.0 * LEGACY_FRAME_RATE_SCALE;

/// `LevelExitingState`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LevelExiting {
    #[default]
    None,
    Waiting,
    WaitingForWarp,
    Transition,
    Ready,
}

/// `WarpFlags`
pub mod warp_flags {
    pub const FAST: u8 = 0x01;
    pub const SKIP_WARP_IN: u8 = 0x02;
    pub const FREEZE: u8 = 0x04;
    pub const INCREMENT_LAPS: u8 = 0x08;
}

/// Extended: JJ2+'s `jjPLAYERDRAW` as `onPlayerDraw()` left it this tick
#[derive(Clone, Debug)]
pub struct ScriptDraw {
    pub sprite: bool,
    pub gun_flash: bool,
    pub trail: bool,
    /// a bit per `SHIELD::Shield`
    pub shields: u32,
    pub light_type: u8,
    pub light: i8,
    pub offset: (f32, f32),
    pub sprite_mode: u32,
    pub sprite_param: u8,
    pub cur_frame: u32,
    pub angle: i32,
    pub scale: (f32, f32),
    /// the frame, mode, angle, scale or place is not what the player is drawn with anyway: drawn as this script
    /// sprite instead (placed from the player's position)
    pub custom: Option<crate::script::draw::Draw>,
}

/// `Player::WeaponWheelState`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponWheelState {
    Hidden,
    Opening,
    Visible,
    Closing,
}

pub struct Player {
    pub base: ActorBase,
    /// Extended: `PlayerOnServer` (a player on an online server)
    pub online: Option<Box<crate::level::server::OnlinePlayer>>,
    pub player_index: usize,
    pub player_type: u8,
    pub player_type_original: u8,
    pub is_actively_pushing: bool,
    pub was_actively_pushing: bool,
    pub was_on_acc_belt: bool,
    /// the level's `IsReforged()`, kept for `OnUpdateHitbox()`, which has no level to ask
    pub level_reforged: bool,
    pub frame_start_speed_y: f32,
    pub double_jump_window_left: f32,
    pub on_pinball_paddle_time: f32,
    pub push_contact_this_frame: bool,
    pub controllable: bool,
    pub controllable_external: bool,
    pub controllable_timeout: f32,
    /// `_lastExitType` (`ExitType::None` = 0)
    pub last_exit_type: u32,
    pub was_up_pressed: bool,
    pub was_down_pressed: bool,
    pub was_jump_pressed: bool,
    pub was_fire_pressed: bool,
    pub is_run_pressed: bool,
    pub current_special_move: SpecialMove,
    pub is_attached_to_pole: bool,
    pub can_push_further: bool,
    pub copter_frames_left: f32,
    pub fire_frames_left: f32,
    pub push_frames_left: f32,
    pub water_cooldown_left: f32,
    pub is_freefall: bool,
    pub in_water: bool,
    pub is_lifting: bool,
    pub is_spring: bool,
    pub fly_cheat_active: bool,
    pub in_shallow_water: i32,
    pub active_modifier: Modifier,
    pub in_idle_transition: bool,
    pub in_ledge_transition: bool,
    pub can_double_jump: bool,
    /// `_checkpointLight`, `_currentAmbientLight` (the light the player is in, for the checkpoints)
    pub checkpoint_light: f32,
    pub current_ambient_light: f32,
    /// Extended: `_flyModeActive`: the current flight was started by the fly-everywhere mode (it ends on landing)
    pub fly_mode_active: bool,
    /// `_carryingObject`
    pub carrying_object: Option<crate::level::ActorId>,
    /// Where a warp in progress goes and how (the C++ captures them in the warp-in transition's callback)
    pub warp_pos: Vec2,
    pub warp_flags: u8,
    /// `_spawnedBird` (a reference)
    pub spawned_bird: Option<crate::level::ActorId>,
    /// `_activeModifierDecor` (held: a `shared_ptr`): the lizard copter. It is destroyed at once, but the
    /// reference keeps it in the scene, where it still takes its turn in the update order
    pub modifier_decor: Option<crate::level::ActorId>,
    pub being_stood_on: bool,
    /// `_stackCarrying`: standing on another player (`carrying_object` is that player)
    pub stack_carrying: bool,
    pub external_force_cooldown: f32,
    pub spring_cooldown: f32,
    pub score: i32,
    pub coins: i32,
    /// `_inventory.WeaponAmmo`
    pub weapon_ammo: [u32; 10],
    pub current_weapon: usize,
    pub checkpoint_pos: Vec2,
    pub sugar_rush_left: f32,
    /// `_weaponWheelState` (the HUD opens it; drawing only: the renderer's outline isn't drawn by the port)
    pub weapon_wheel_state: WeaponWheelState,
    pub sugar_rush_stars_time: f32,
    pub shield_spawn_time: f32,
    pub gems_pitch: i32,
    pub gems_timer: f32,
    pub bonus_warp_timer: f32,
    pub suspend_type: SuspendType,
    pub suspend_time: f32,
    pub invulnerable_time: f32,
    pub invulnerable_blink_time: f32,
    /// JJ2's blink counter as scripts see it (`jjPLAYER::blink`, frames, towards 0)
    pub script_blink: f32,
    pub jump_time: f32,
    /// `jjPLAYER::jumpStrength`, in original frames
    pub jump_strength: f32,
    pub idle_time: f32,
    pub hit_floor_time: f32,
    pub keep_running_time: f32,
    /// `_trail`: the fading lights a fast player leaves (`ShowPlayerTrails`; drawing only)
    pub trail: Vec<super::LightEmitter>,
    /// `lightType` and `light` as a script set them (`LIGHT::PLAYER` of 13 is the usual light)
    pub script_light: (u8, i8),
    /// `_trailLastPos`
    trail_last_pos: Vec2,
    pub dash_grace_left: f32,
    pub sidekick_distance_left: f32,
    pub sidekick_time: f32,
    pub rf_blast_left: f32,
    pub uppercut_time_left: f32,
    pub jump_released: bool,
    /// Extended: the rise is a float-up area's, so its gravity follows the live jump key
    pub float_up_rise: bool,
    pub last_pole_time: f32,
    pub last_pole_pos: (i32, i32),
    pub pole_entered_on_spring: bool,
    /// a script's `jjPLAYER::poleSpin()`: the time left and the speed it launches at then (`_scriptPoleLeft`, `_scriptPoleSpeed`)
    pub script_pole_left: f32,
    pub script_pole_speed: Vec2,
    pub pole: PoleStage,
    pub level_exiting: LevelExiting,
    pub in_tube_time: f32,
    pub dizzy_time: f32,
    pub active_shield_time: f32,
    /// `_activeShield` (`ShieldType`)
    pub active_shield: u8,
    pub weapon_flare_time: f32,
    pub weapon_cooldown: f32,
    /// Extended: the weapon whose JJ1 version is picked (`is_jj1()`); picking another weapon leaves it
    pub jj1_slot: Option<usize>,
    pub weapon_allowed: bool,
    /// `_renderer.isDrawEnabled()` (blinking)
    pub draw_enabled: bool,
    /// a script's `jjPLAYER::invisibility`: not drawn at all
    pub script_invisible: bool,
    /// Extended: what a level script's `onPlayerDraw()` left for the drawing (JJ2+'s `jjPLAYERDRAW`)
    pub script_draw: Option<ScriptDraw>,
    pub lives: i32,
    /// `_inventory.FoodEaten`
    pub food_eaten: i32,
    /// `_inventory.Gems`
    pub gems: [i32; 4],
    /// `_inventory.WeaponUpgrades` (bit 0: upgraded, bits 1..: the blaster's fast fire)
    pub weapon_upgrades: [u8; 10],
    /// `_inventoryCheckpoint`
    pub inventory_checkpoint: Inventory,
    /// `_gemsTotal`: the gems of the levels before
    pub gems_total: [i32; 4],
    /// `_copterSound`, `_airboardSound`, `_airboardTurnSound`, `_weaponSound` (audio only; see [`crate::sound`])
    pub copter_sound: Option<SoundId>,
    pub airboard_sound: Option<SoundId>,
    pub airboard_turn_sound: Option<SoundId>,
    pub weapon_sound: Option<SoundId>,
    /// `PlayPlayerSfx()` calls from where the level is out of reach (the inventory): played at the next update
    pub pending_sfx: Vec<(&'static str, f32, f32)>,
    /// What `HandlePlayerCoins()` / `HandlePlayerGems()` show of the inventory's changes (flushed with `pending_sfx`)
    pub pending_hud: Vec<crate::level::HudEvent>,
}

/// `PlayerCarryOver`: what a player takes to the next level
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerCarryOver {
    pub ty: u8,
    pub current_weapon: usize,
    pub lives: u8,
    pub food_eaten: u8,
    pub score: i32,
    pub gems: [i32; 4],
    pub ammo: [u32; 10],
    pub weapon_upgrades: [u8; 10],
}

impl PlayerCarryOver {
    /// A new game's player (`LevelInitialization`): 3 lives, the rest zero
    pub fn new_game(ty: u8) -> Self {
        PlayerCarryOver { ty, current_weapon: 0, lives: 3, food_eaten: 0, score: 0, gems: [0; 4], ammo: [0; 10], weapon_upgrades: [0; 10] }
    }
}

/// `Player::InventoryState`: what a death rolls back to (`_inventoryCheckpoint`)
#[derive(Clone, Copy, Debug, Default)]
pub struct Inventory {
    pub coins: i32,
    pub food_eaten: i32,
    pub gems: [i32; 4],
    pub weapon_ammo: [u32; 10],
    pub weapon_upgrades: [u8; 10],
}

/// `Player::SetCurrentWeaponReason`
pub mod weapon_reason {
    pub const USER: u8 = 1;
    pub const ROLLBACK: u8 = 2;
    pub const ADD_AMMO: u8 = 3;
    pub const ADD_UPGRADE: u8 = 4;
    pub const SHIELD: u8 = 5;
}

/// `Player::InvulnerableType`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvulnerableType {
    Transient,
    Blinking,
    Shielded,
}

impl InvulnerableType {
    /// `GetInvulnerableStrength()`
    fn strength(self) -> i32 {
        match self {
            InvulnerableType::Shielded => 2,
            InvulnerableType::Blinking => 1,
            InvulnerableType::Transient => 0,
        }
    }
}

impl Default for Player {
    /// `Player::Player()`
    fn default() -> Self {
        Player {
            online: None,
            base: ActorBase::default(),
            player_index: 0,
            player_type: pt::JAZZ,
            player_type_original: pt::JAZZ,
            is_actively_pushing: false,
            was_actively_pushing: false,
            was_on_acc_belt: false,
            level_reforged: true,
            frame_start_speed_y: 0.0,
            double_jump_window_left: 0.0,
            on_pinball_paddle_time: 0.0,
            push_contact_this_frame: false,
            controllable: true,
            controllable_external: true,
            controllable_timeout: 0.0,
            last_exit_type: 0,
            was_up_pressed: false,
            was_down_pressed: false,
            was_jump_pressed: false,
            was_fire_pressed: false,
            is_run_pressed: false,
            current_special_move: SpecialMove::None,
            is_attached_to_pole: false,
            can_push_further: false,
            copter_frames_left: 0.0,
            fire_frames_left: 0.0,
            push_frames_left: 0.0,
            water_cooldown_left: 0.0,
            is_freefall: false,
            in_water: false,
            is_lifting: false,
            is_spring: false,
            fly_cheat_active: false,
            in_shallow_water: -1,
            active_modifier: Modifier::None,
            in_idle_transition: false,
            in_ledge_transition: false,
            can_double_jump: true,
            fly_mode_active: false,
            checkpoint_light: 1.0,
            current_ambient_light: 1.0,
            carrying_object: None,
            spawned_bird: None,
            modifier_decor: None,
            warp_pos: Vec2::default(),
            warp_flags: 0,
            being_stood_on: false,
            stack_carrying: false,
            external_force_cooldown: 0.0,
            spring_cooldown: 0.0,
            score: 0,
            coins: 0,
            weapon_ammo: [0; 10],
            current_weapon: 0,
            checkpoint_pos: Vec2::default(),
            sugar_rush_left: 0.0,
            weapon_wheel_state: WeaponWheelState::Hidden,
            sugar_rush_stars_time: 0.0,
            shield_spawn_time: SHIELD_DISABLED,
            gems_pitch: 0,
            gems_timer: 0.0,
            bonus_warp_timer: 0.0,
            suspend_type: SuspendType::None,
            suspend_time: 0.0,
            invulnerable_time: 0.0,
            invulnerable_blink_time: 0.0,
            script_blink: 0.0,
            jump_time: 0.0,
            jump_strength: -10.0,
            idle_time: 0.0,
            hit_floor_time: 5.0,
            keep_running_time: 0.0,
            trail: Vec::new(),
            script_light: (10, 13),
            trail_last_pos: Vec2::default(),
            dash_grace_left: 0.0,
            sidekick_distance_left: 0.0,
            sidekick_time: 0.0,
            rf_blast_left: 0.0,
            uppercut_time_left: 0.0,
            jump_released: false,
            float_up_rise: false,
            last_pole_time: 0.0,
            last_pole_pos: (0, 0),
            pole_entered_on_spring: false,
            script_pole_left: 0.0,
            script_pole_speed: Vec2::default(),
            pole: PoleStage::default(),
            level_exiting: LevelExiting::None,
            in_tube_time: 0.0,
            dizzy_time: 0.0,
            active_shield_time: 0.0,
            active_shield: 0,
            weapon_flare_time: 0.0,
            weapon_cooldown: 0.0,
            jj1_slot: None,
            weapon_allowed: true,
            draw_enabled: true,
            script_invisible: false,
            script_draw: None,
            lives: 0,
            food_eaten: 0,
            gems: [0; 4],
            weapon_upgrades: [0; 10],
            inventory_checkpoint: Inventory::default(),
            gems_total: [0; 4],
            copter_sound: None,
            airboard_sound: None,
            airboard_turn_sound: None,
            weapon_sound: None,
            pending_sfx: Vec::new(),
            pending_hud: Vec::new(),
        }
    }
}

/// `EventMap::GetEventByPosition(x, y)` with tile coordinates: the event and its parameters
fn event_at_tile(level: &Level, tx: i32, ty: i32) -> (EventType, [u8; 16]) {
    let e = &level.events;
    if ty > e.height {
        // (sic: `>`, as the C++ has it)
        let t = if e.pit_type == crate::content::level::PitType::InstantDeathPit { EventType::MODIFIER_DEATH } else { EventType::EMPTY };
        return (t, [0; 16]);
    }
    if tx >= 0 && ty >= 0 && ty < e.height && tx < e.width {
        let t = e.tile(tx, ty);
        return (t.event, t.event_params);
    }
    (EventType::EMPTY, [0; 16])
}

/// `EventMap::GetEventByPosition(x, y)` with pixel coordinates (`(int)x / 32`, truncating toward zero)
fn event_at(level: &Level, x: f32, y: f32) -> (EventType, [u8; 16]) {
    event_at_tile(level, (x as i32) / 32, (y as i32) / 32)
}

/// `EventMap::IsHurting(x, y, dir)`
fn is_hurting(level: &Level, x: f32, y: f32, dir: u8) -> bool {
    let (tx, ty) = ((x as i32) / 32, (y as i32) / 32);
    let e = &level.events;
    if tx >= 0 && ty >= 0 && ty < e.height && tx < e.width {
        let t = e.tile(tx, ty);
        return t.event == EventType::MODIFIER_HURT && t.event_params[0] & dir != 0;
    }
    false
}

/// `Direction`
mod direction {
    pub const UP: u8 = 1 << 0;
    pub const DOWN: u8 = 1 << 1;
    pub const LEFT: u8 = 1 << 2;
    pub const RIGHT: u8 = 1 << 3;
}

/// `AreaEventPass`
const PASS_STATES: u8 = 1;
const PASS_EFFECTS: u8 = 2;

impl Player {
    /// `PlayPlayerSfx(key, gain, pitch)`: on the listener
    fn player_sfx(&self, level: &mut Level, key: &str, gain: f32, pitch: f32) -> Option<SoundId> {
        level.play_player_sfx(&self.base, key, gain, pitch)
    }

    /// `PlaySfx(key, gain, pitch)`: at the player
    fn sfx(&self, level: &mut Level, key: &str, gain: f32, pitch: f32) -> Option<SoundId> {
        level.play_sfx(&self.base, key, gain, pitch)
    }

    /// `PlayPlayerSfx()` from the inventory (see `pending_sfx`)
    fn queue_sfx(&mut self, key: &'static str, gain: f32, pitch: f32) {
        self.pending_sfx.push((key, gain, pitch));
    }

    fn flush_pending_sfx(&mut self, level: &mut Level) {
        for (k, g, p) in std::mem::take(&mut self.pending_sfx) {
            self.player_sfx(level, k, g, p);
        }
        for e in std::mem::take(&mut self.pending_hud) {
            level.hud_event(e);
        }
    }

    /// `StopAllActiveSounds()`
    fn stop_all_active_sounds(&mut self, level: &mut Level) {
        for h in [&mut self.copter_sound, &mut self.airboard_sound, &mut self.airboard_turn_sound, &mut self.weapon_sound] {
            level.sound.stop(h);
        }
    }

    /// `SpawnPlayers()` for one player: activated at the level's spawn point and added
    pub fn spawn(level: &mut Level, ty: u8, index: usize, pos: (i32, i32, i32)) -> crate::level::ActorId {
        let mut p = Player::default();
        let mut params = [0u8; 16];
        params[0] = ty;
        params[1] = index as u8;
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
        on_activated(&mut p, level, &details);
        let id = level.add_actor(Box::new(p));
        level.players.push(id);
        // ReceiveLevelCarryOver(ExitType::None, carryOver) of a new game
        if let Some(p) = level.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            p.receive_level_carry_over(0, &PlayerCarryOver::new_game(ty));
        }
        id
    }

    /// An online server's player (`RemotePlayerOnServer` + `OnActivated()`): no new-game carry-over, so it
    /// starts from the actor's defaults (no lives) as in the C++
    pub fn spawn_online(level: &mut Level, ty: u8, index: usize, pos: (i32, i32, i32)) -> crate::level::ActorId {
        let mut p = Player::default();
        let mut params = [0u8; 16];
        params[0] = ty;
        params[1] = index as u8;
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
        on_activated(&mut p, level, &details);
        let id = level.add_actor(Box::new(p));
        level.players.push(id);
        id
    }

    /// `ReceiveLevelCarryOver()`: the inventory from the level before; a warp, bonus or boss exit spawns the
    /// player late, warping in (preloading the weapons only reads files)
    pub fn receive_level_carry_over(&mut self, exit_type: u8, c: &PlayerCarryOver) {
        use crate::level::exit_type as et;
        self.lives = c.lives as i32;
        self.score = c.score;
        self.food_eaten = c.food_eaten as i32;
        self.inventory_checkpoint.food_eaten = self.food_eaten;
        self.current_weapon = c.current_weapon;
        self.gems_total = c.gems;
        self.weapon_ammo = c.ammo;
        self.inventory_checkpoint.weapon_ammo = c.ammo;
        self.weapon_upgrades = c.weapon_upgrades;
        self.inventory_checkpoint.weapon_upgrades = c.weapon_upgrades;
        self.weapon_ammo[0] = u32::MAX;
        self.inventory_checkpoint.weapon_ammo[0] = u32::MAX;
        let masked = exit_type & et::TYPE_MASK;
        if masked == et::WARP || masked == et::BONUS || masked == et::BOSS {
            self.base.set(state::APPLY_GRAVITATION, false);
            self.draw_enabled = false;
            self.last_exit_type = exit_type as u32;
            self.controllable = false;
            self.controllable_timeout = if exit_type & et::FAST_TRANSITION != 0 { 5.0 } else { 55.0 };
        } else if exit_type & et::FROZEN != 0 {
            self.freeze(100.0);
        }
    }

    /// `PrepareLevelCarryOver()`
    pub fn prepare_level_carry_over(&self) -> PlayerCarryOver {
        let mut gems = [0; 4];
        for (i, g) in gems.iter_mut().enumerate() {
            *g = self.gems_total[i] + self.gems[i];
        }
        PlayerCarryOver {
            ty: self.player_type,
            current_weapon: self.current_weapon,
            lives: self.lives.clamp(0, 255) as u8,
            food_eaten: self.food_eaten.clamp(0, 255) as u8,
            score: self.score,
            gems,
            ammo: self.weapon_ammo,
            weapon_upgrades: self.weapon_upgrades,
        }
    }

    /// `WarpToPosition(pos, WarpFlags::Fast)`: moved at once (the trail and the camera are drawing only)
    /// `Respawn()`: only a player waiting for its respawn (invulnerable, out of the world) comes back
    pub fn respawn(&mut self, level: &mut Level, pos: Vec2) -> bool {
        let mask = state::IS_INVULNERABLE | state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS;
        if self.base.state & mask != state::IS_INVULNERABLE {
            return false;
        }
        self.base.health = self.base.max_health;
        let mut params = TileCollisionParams::default();
        movement::move_instantly(self, level, pos, MoveType::AbsoluteForce, &mut params);
        self.controllable = true;
        self.draw_enabled = true;
        self.base.set(state::IS_INVULNERABLE, false);
        self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS, true);
        self.reset_legacy_movement_state();
        self.apply_spawn_protection(level, 350);
        true
    }

    pub fn warp_to_position_fast(&mut self, level: &mut Level, pos: Vec2) {
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        let prev = self.base.pos;
        let hide_trail = ((prev.x - pos.x).powi(2) + (prev.y - pos.y).powi(2)).sqrt() > 250.0;
        movement::move_instantly(self, level, pos, MoveType::AbsoluteForce, &mut params);
        if hide_trail {
            self.trail_last_pos = self.base.pos;
        }
        // HandlePlayerWarped(): a fast warp moves the camera with it
        level.warp_camera_to_target(self.player_index, self.base.pos, true);
        self.notify_server(crate::level::server::PlayerEvent::Warped(warp_flags::FAST));
    }

    /// Test harness `@0` warps only (studies): stop, full health, no hurt protection
    pub fn study_reset(&mut self) {
        self.base.speed = Vec2::default();
        self.base.external_force = Vec2::default();
        self.base.health = self.base.max_health;
        self.set_invulnerability_player(0.0, InvulnerableType::Transient);
        self.script_blink = 0.0;
    }

    /// `WarpToPosition(pos, flags)`
    pub fn warp_to_position(&mut self, level: &mut Level, pos: Vec2, flags: u8) {
        if flags & warp_flags::FAST != 0 {
            // (the trail and the camera are drawing only)
            self.warp_to_position_fast(level, pos);
            return;
        }
        self.end_damaging_move(level);
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        let s = self.anim() & !(st::UPPERCUT | st::BUTTSTOMP);
        self.set_anim(level, s);
        let a = &mut self.base;
        a.speed = Vec2::default();
        a.external_force = Vec2::default();
        a.internal_force_y = 0.0;
        self.fire_frames_left = 0.0;
        self.copter_frames_left = 0.0;
        self.push_frames_left = 0.0;
        self.reset_legacy_movement_state();
        // for a warp from the water
        self.base.renderer.rotation = 0.0;
        self.warp_pos = pos;
        self.warp_flags = flags;
        if flags & warp_flags::SKIP_WARP_IN != 0 {
            self.do_warp_out(level);
        } else {
            self.player_sfx(level, "WarpIn", 1.0, 1.0);
            let t = if self.is_freefall { st::TRANSITION_WARP_IN_FREEFALL } else { st::TRANSITION_WARP_IN };
            self.set_player_transition(level, t, false, true, SpecialMove::None, Some(CB_WARP_IN_END));
        }
        // RemotePlayerOnServer::WarpToPosition(): after the base
        self.notify_server(crate::level::server::PlayerEvent::BeforeWarp(flags));
    }

    /// `DoWarpOut(pos, flags)` (the position and flags are `warp_pos`/`warp_flags`)
    fn do_warp_out(&mut self, world: &mut dyn World) {
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        let pos = self.warp_pos;
        let prev = self.base.pos;
        movement::move_instantly(self, world, pos, MoveType::AbsoluteForce, &mut params);
        self.trail_last_pos = self.base.pos;
        if let Some(level) = world.as_level() {
            self.player_sfx(level, "WarpOut", 1.0, 1.0);
        }
        // HandlePlayerWarped(): a warp further than 250 px moves the camera
        let p = self.base.pos;
        let (dx, dy) = (prev.x - p.x, prev.y - p.y);
        if self.warp_flags & warp_flags::FAST != 0 || (dx * dx + dy * dy).sqrt() > 250.0 {
            if let Some(level) = world.as_level() {
                level.warp_camera_to_target(self.player_index, p, self.warp_flags & warp_flags::FAST != 0);
            }
        }
        self.notify_server(crate::level::server::PlayerEvent::Warped(self.warp_flags));
        self.is_freefall |= self.can_freefall(world);
        let t = if self.is_freefall { st::TRANSITION_WARP_OUT_FREEFALL } else { st::TRANSITION_WARP_OUT };
        self.set_player_transition(world, t, false, true, SpecialMove::None, Some(CB_WARP_OUT_END));
    }

    /// `CanFreefall()`: nothing solid from the player down to 100 px below
    fn can_freefall(&mut self, world: &mut dyn World) -> bool {
        let p = self.base.pos;
        let aabb = Aabb { l: p.x - 14.0, t: p.y + 8.0 - 12.0, r: p.x + 14.0, b: p.y + 8.0 + 12.0 + 100.0 };
        let mut params = TileCollisionParams { downwards: true, ..Default::default() };
        world.is_position_empty(self, &aabb, &mut params)
    }

    /// `ResetLegacyMovementState()`
    fn reset_legacy_movement_state(&mut self) {
        self.dash_grace_left = 0.0;
        self.rf_blast_left = 0.0;
        self.sidekick_distance_left = 0.0;
        self.sidekick_time = 0.0;
        self.jump_released = false;
        self.float_up_rise = false;
        self.is_spring = false;
        self.pole_entered_on_spring = false;
    }

    /// Off a pole: up to 5 px up out of the way ("to prevent stucking")
    fn unstick_from_pole(&mut self, level: &mut dyn World) {
        for i in (-5..=-1).rev() {
            let mut params = self.move_params();
            let sx = self.base.speed.x;
            if self.move_rel(level, sx, i as f32, false, &mut params) {
                break;
            }
        }
    }
    /// `jjPLAYER.spring(xSpeed, ySpeed, keepZeroSpeeds, sample)` without the sample: as a spring of these speeds
    /// (JJ2's units). Each axis is a spring of its own, the other axis kept; one left at 0 is stopped unless
    /// `keep`. Also the JJ1 conversions' springs (jj1SpringTouch).
    pub(crate) fn script_spring(&mut self, level: &mut Level, xs: f32, ys: f32, keep: bool) {
        use self::LEGACY_FRAME_RATE_SCALE as S;
        let p = self;
        let mut force = crate::actors::Vec2::new(xs * S, ys * S);
        if level.is_reforged {
            // Reforged springs have strengths of their own (see Spring::OnActivatedAsync()): sideways 9.5
            // for every colour, upwards 1.25, 1.50 and 1.68 for JJ2's 16, 24 and 32 (in between and
            // beyond, along those lines)
            let (ax, ay) = (xs.abs(), ys.abs());
            let h = 9.5 * (ax / 16.0).min(1.0);
            let v = if ay <= 16.0 {
                1.25 * ay / 16.0
            } else if ay <= 24.0 {
                1.25 + (ay - 16.0) * (0.25 / 8.0)
            } else {
                1.50 + (ay - 24.0) * (0.18 / 8.0)
            };
            force = crate::actors::Vec2::new(if xs < 0.0 { -h } else { h }, if ys < 0.0 { -v } else { v });
        }
        let mut remove = false;
        let at = p.base.pos;
        if force.x != 0.0 {
            p.on_hit_spring(level, at, crate::actors::Vec2::new(force.x, 0.0), keep, keep || force.y != 0.0, &mut remove);
        }
        if force.y != 0.0 {
            let at = p.base.pos;
            p.on_hit_spring(level, at, crate::actors::Vec2::new(0.0, force.y), keep || force.x != 0.0, keep, &mut remove);
        }
        if force.x == 0.0 && force.y == 0.0 && !keep {
            p.base.speed = crate::actors::Vec2::default();
            p.base.external_force = crate::actors::Vec2::default();
        }
        if remove {
            p.controllable = true;
            p.end_damaging_move(level);
        }
    }

    /// `OnHitSpring(pos, force, keepSpeedX, keepSpeedY, removeSpecialMove)` (the rumble does nothing here)
    pub(crate) fn on_hit_spring(&mut self, level: &mut Level, pos: Vec2, force: Vec2, keep_speed_x: bool, keep_speed_y: bool, remove_special_move: &mut bool) {
        // RemotePlayerOnServer::OnHitSpring(): the client is told first
        self.notify_server(crate::level::server::PlayerEvent::Spring { pos: (pos.x, pos.y), force: (force.x, force.y), keep_x: keep_speed_x, keep_y: keep_speed_y });
        let sign = if force.x + force.y > f32::EPSILON { 1.0 } else { -1.0 };
        if force.x.abs() > 0.0 {
            if level.is_reforged {
                let mut params = self.move_params();
                let y = (self.base.pos.y + pos.y) * 0.5;
                let target = Vec2::new(self.base.pos.x, y);
                movement::move_instantly(self, level, target, MoveType::Absolute, &mut params);
            }
            self.copter_frames_left = 0.0;
            if !level.is_reforged {
                self.base.speed.x = force.x;
                self.base.external_force.x = 0.0;
            } else {
                self.base.speed.x = (1.0 + force.x.abs()) * sign;
                self.base.external_force.x = force.x * 0.6;
            }
            self.spring_cooldown = 10.0;
            self.base.set(state::CAN_JUMP, false);
            if !level.is_reforged {
                self.can_double_jump = true;
            }
            self.was_actively_pushing = false;
            self.keep_running_time = if level.is_reforged { 100.0 } else { 80.0 };
            if !keep_speed_y {
                self.base.speed.y = 0.0;
                self.base.external_force.y = 0.0;
            }
            if self.current_special_move != SpecialMove::Sidekick {
                if self.in_idle_transition {
                    self.in_idle_transition = false;
                    self.cancel_trans(level);
                }
                *remove_special_move = true;
                self.controllable_timeout = 2.0;
                if self.active_modifier == Modifier::None {
                    let a = self.anim() & !(st::CROUCH | st::LOOKUP | st::BUTTSTOMP);
                    self.set_anim(level, a);
                    self.set_player_transition(level, st::DASH | st::JUMP, true, false, SpecialMove::None, None);
                }
            }
        } else if force.y.abs() > 0.0 {
            let mut params = self.move_params();
            let x = self.base.pos.x + 0.3 * (pos.x - self.base.pos.x);
            let target = Vec2::new(x, self.base.pos.y);
            movement::move_instantly(self, level, target, MoveType::Absolute, &mut params);
            if self.active_modifier == Modifier::None && self.copter_frames_left > 0.0 {
                self.copter_frames_left = 0.0;
                let a = self.anim() & !st::COPTER;
                self.set_anim(level, a);
                self.base.set(state::APPLY_GRAVITATION, true);
            }
            if !level.is_reforged {
                // the spring's speed verbatim; the rise decays at the held rate whatever the jump key does
                self.base.speed.y = force.y;
                self.base.external_force.y = 0.0;
                self.jump_released = false;
                self.float_up_rise = false;
            } else {
                self.base.speed.y = (4.0 + force.y.abs()) * sign;
                self.base.external_force.y = if !self.base.has(state::APPLY_GRAVITATION) { force.y * 0.14 } else { force.y };
            }
            self.spring_cooldown = 10.0;
            self.base.set(state::CAN_JUMP, false);
            if !keep_speed_x {
                self.base.speed.x = 0.0;
                self.base.external_force.x = 0.0;
                self.keep_running_time = 0.0;
            }
            if self.in_idle_transition {
                self.in_idle_transition = false;
                self.cancel_trans(level);
            }
            if sign > 0.0 {
                *remove_special_move = false;
                if self.active_modifier == Modifier::None {
                    self.current_special_move = SpecialMove::Buttstomp;
                    self.set_anim(level, st::BUTTSTOMP);
                }
            } else {
                *remove_special_move = true;
                self.is_spring = true;
                if !level.is_reforged {
                    self.can_double_jump = true;
                }
                if self.active_modifier == Modifier::None {
                    let a = self.anim() & !(st::CROUCH | st::LOOKUP);
                    self.set_anim(level, a);
                }
            }
            self.player_sfx(level, "Spring", 1.0, 1.0);
        }
    }

    /// `InitialPoleStage(horizontal, eventPos)`: whether the player took the pole
    fn initial_pole_stage(&mut self, level: &mut Level, horizontal: bool, event_pos: Vec2) -> bool {
        if self.is_attached_to_pole || self.player_type == pt::FROG || matches!(self.active_modifier, Modifier::Copter | Modifier::Airboard) {
            return false;
        }
        // the tile the event was found in
        let x = event_pos.x as i32 / 32;
        let y = event_pos.y as i32 / 32;
        // only the tile just left is excluded, while `_lastPoleTime` runs
        if self.last_pole_time > 0.0 && (x, y) == self.last_pole_pos {
            return false;
        }
        self.last_pole_time = 80.0;
        self.last_pole_pos = (x, y);
        let (active_force, last_speed) = if horizontal {
            (if self.base.external_force.x.abs() > 1.0 { self.base.external_force.x } else { self.base.speed.x }, self.base.speed.x)
        } else {
            (self.base.speed.y, self.base.speed.y)
        };
        let positive = if horizontal && !level.is_reforged { active_force > 0.0 } else { active_force >= 0.0 };
        let mut tx = (x * 32 + 16) as f32;
        let mut ty = (y * 32 + 16) as f32;
        if level.is_reforged {
            if horizontal {
                if event_at_tile(level, x, if event_pos.y < ty { y - 1 } else { y + 1 }).0 == EventType::MODIFIER_H_POLE {
                    ty = event_pos.y;
                }
            } else if event_at_tile(level, if event_pos.x < tx { x - 1 } else { x + 1 }, y).0 == EventType::MODIFIER_V_POLE {
                tx = event_pos.x;
            }
        }
        let mut params = TileCollisionParams::default();
        movement::move_instantly(self, level, Vec2::new(tx, ty), MoveType::AbsoluteForce, &mut params);
        self.on_update_hitbox();
        self.base.speed = Vec2::default();
        self.base.external_force = Vec2::default();
        self.base.internal_force_y = 0.0;
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.renderer.rotation = 0.0;
        self.is_attached_to_pole = true;
        self.pole_entered_on_spring = self.is_spring;
        if self.in_idle_transition {
            self.in_idle_transition = false;
            self.cancel_trans(level);
        }
        self.keep_running_time = 0.0;
        self.push_frames_left = 0.0;
        self.fire_frames_left = 0.0;
        self.copter_frames_left = 0.0;
        let a = self.anim() & !(st::UPPERCUT | st::BUTTSTOMP);
        self.set_anim(level, a);
        self.pole = PoleStage { horizontal, positive, stages_left: 2, last_speed };
        let t = if horizontal { st::TRANSITION_POLE_H_SLOW } else { st::TRANSITION_POLE_V_SLOW };
        self.set_player_transition(level, t, false, true, SpecialMove::None, Some(CB_POLE_STAGE));
        self.controllable_timeout = 80.0;
        self.player_sfx(level, "Pole", 0.8, 0.6);
        true
    }

    /// `EnterTube(pos, xSpeed, ySpeed, becomeNoclip, center, centerDiagonal)`: what a sucker tube does (the event,
    /// and JJ2+'s `jjPLAYER::suckerTube()`), the speeds in JJ2's units. With `center` the player goes to the middle of
    /// `pos`'s tile on the axis it doesn't move along (on both when it moves diagonally and `centerDiagonal`).
    pub(crate) fn enter_tube(&mut self, level: &mut Level, at: Vec2, xs: f32, ys: f32, become_noclip: bool, center: bool, center_diagonal: bool) {
        self.end_damaging_move(level);
        self.set_anim(level, st::DASH | st::JUMP);
        self.controllable = false;
        self.base.set(state::CAN_JUMP, false);
        // the original keeps gravity on through a tube
        if level.is_reforged {
            self.base.set(state::APPLY_GRAVITATION, false);
        }
        let scale = if level.is_reforged { 1.0 } else { LEGACY_FRAME_RATE_SCALE };
        self.base.speed.x = xs * scale;
        self.base.speed.y = ys * scale;
        // snapped onto the tube's tile (the one the event was found in)
        let mut pos = at;
        let snap = if !center {
            false
        } else if self.base.speed.x == 0.0 {
            pos.x = (pos.x / 32.0).floor() * 32.0 + 16.0;
            true
        } else if self.base.speed.y == 0.0 {
            pos.y = (pos.y / 32.0).floor() * 32.0 + 8.0;
            true
        } else if center_diagonal {
            pos.x = (pos.x / 32.0).floor() * 32.0 + 16.0;
            pos.y = (pos.y / 32.0).floor() * 32.0 + 8.0;
            true
        } else {
            false
        };
        if snap {
            let mut params = TileCollisionParams::default();
            movement::move_instantly(self, level, pos, MoveType::AbsoluteForce, &mut params);
            self.on_update_hitbox();
        }
        self.base.set(state::COLLIDE_WITH_TILESET, !become_noclip);
        self.in_tube_time = if become_noclip { 600.0 } else if level.is_reforged { 10.0 } else { 16.0 / LEGACY_FRAME_RATE_SCALE };
    }

    /// `ScriptPoleSpin(speed, delay)` (Extended: JJ2+'s `jjPLAYER::poleSpin()`, measured in st32/st34): at the centre of
    /// its tile, held for `delay` JJ2 ticks, then launched at `speed`
    pub(crate) fn script_pole_spin(&mut self, level: &mut Level, speed: Vec2, delay: i32) {
        let tx = ((self.base.pos.x as i32 / 32) * 32 + 16) as f32;
        let ty = ((self.base.pos.y as i32 / 32) * 32 + 16) as f32;
        let mut params = TileCollisionParams::default();
        movement::move_instantly(self, level, Vec2::new(tx, ty), MoveType::AbsoluteForce, &mut params);
        self.on_update_hitbox();
        self.base.speed = Vec2::default();
        self.base.external_force = Vec2::default();
        self.base.internal_force_y = 0.0;
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.renderer.rotation = 0.0;
        self.is_attached_to_pole = true;
        if self.in_idle_transition {
            self.in_idle_transition = false;
            self.cancel_trans(level);
        }
        self.keep_running_time = 0.0;
        self.push_frames_left = 0.0;
        self.fire_frames_left = 0.0;
        self.copter_frames_left = 0.0;
        let horizontal = speed.x.abs() >= speed.y.abs();
        let t = if horizontal { st::TRANSITION_POLE_H } else { st::TRANSITION_POLE_V };
        self.set_player_transition(level, t, false, true, SpecialMove::None, None);
        self.controllable = false;
        self.controllable_timeout = 0.0;
        // JJ2's ticks (70 a second); JJ2 launches within the last one
        self.script_pole_left = (delay - 1).max(1) as f32 / LEGACY_FRAME_RATE_SCALE;
        self.script_pole_speed = speed;
        self.player_sfx(level, "Pole", 1.0, 0.6);
    }

    /// `NextPoleStage(horizontal, positive, stagesLeft, lastSpeed)` with the arguments in `self.pole`
    fn next_pole_stage(&mut self, level: &mut dyn World) {
        let PoleStage { horizontal, positive, stages_left, last_speed } = self.pole;
        if self.in_idle_transition {
            self.in_idle_transition = false;
            self.cancel_trans(level);
        }
        if stages_left > 0 {
            self.pole.stages_left = stages_left - 1;
            let t = if horizontal { st::TRANSITION_POLE_H } else { st::TRANSITION_POLE_V };
            self.set_player_transition(level, t, false, true, SpecialMove::None, Some(CB_POLE_STAGE));
            self.controllable_timeout = 80.0;
            if let Some(level) = level.as_level() {
                self.player_sfx(level, "Pole", 1.0, 0.6);
            }
            return;
        }
        let reforged = Self::reforged(level);
        let sign = if positive { 1.0 } else { -1.0 };
        if horizontal {
            self.unstick_from_pole(level);
            if reforged {
                self.base.speed.x = 10.0 * sign + last_speed * 0.2;
                self.base.external_force.x = 10.0 * sign;
            } else {
                self.base.speed.x = clamp(last_speed.abs() * LEGACY_H_POLE_LAUNCH_SCALE, LEGACY_H_POLE_MIN_LAUNCH, LEGACY_H_POLE_MAX_LAUNCH) * sign;
                self.base.external_force.x = 0.0;
            }
            self.set_facing_left(!positive);
            self.keep_running_time = 60.0;
            self.set_player_transition(level, st::DASH | st::JUMP, true, true, SpecialMove::None, None);
        } else {
            let mut params = TileCollisionParams::default();
            self.move_rel(level, 0.0, sign * 16.0, true, &mut params);
            if reforged {
                self.base.speed.y = 4.0 * sign + last_speed * 1.4;
                self.base.external_force.y = 1.3 * sign;
            } else {
                self.base.speed.y = (LEGACY_POLE_LAUNCH_BONUS + last_speed.abs()) * sign;
                self.base.external_force.y = 0.0;
                self.jump_released = !self.pole_entered_on_spring;
                self.float_up_rise = false;
            }
        }
        self.base.set(state::APPLY_GRAVITATION, true);
        self.is_attached_to_pole = false;
        self.was_actively_pushing = false;
        self.controllable_timeout = 4.0;
        self.last_pole_time = 10.0;
        if let Some(level) = level.as_level() {
            self.player_sfx(level, "HookAttach", 0.8, 1.2);
        }
    }

    // --- the inventory (what the collectibles call) ---

    /// `AddCoins(count)` (HandlePlayerCoins() shows them: HUD only)
    pub fn add_coins(&mut self, count: i32) {
        let prev = self.coins;
        self.coins += count;
        self.notify_server(crate::level::server::PlayerEvent::Coins { prev, new: self.coins });
        self.pending_hud.push(crate::level::HudEvent::Coins(self.coins));
        self.queue_sfx("PickupCoin", 1.0, 1.0);
    }

    /// `AddScore()`
    /// `RemotePlayerOnServer::AddScore()`
    pub fn add_score(&mut self, amount: i32) {
        self.add_score_player(amount);
        self.notify_server(crate::level::server::PlayerEvent::Score);
    }

    fn add_score_player(&mut self, amount: i32) {
        self.score = (self.score.saturating_add(amount)).max(0).min(999_999_999);
    }

    /// `ConsumeFood()`
    pub fn consume_food(&mut self, is_drinkable: bool, can_sugar_rush: bool) {
        self.queue_sfx(if is_drinkable { "PickupDrink" } else { "PickupFood" }, 1.0, 1.0);
        self.food_eaten += 1;
        // CanActivateSugarRush() (online: co-op only)
        if self.food_eaten >= 100 && can_sugar_rush {
            self.food_eaten %= 100;
            self.activate_sugar_rush(1300.0);
        }
    }

    /// `Freeze()`: false during the death transition
    /// `RemotePlayerOnServer::Freeze()`
    pub fn freeze(&mut self, time_left: f32) -> bool {
        if !self.freeze_player(time_left) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::Freeze(time_left));
        true
    }

    fn freeze_player(&mut self, time_left: f32) -> bool {
        if self.transition() == Some(st::TRANSITION_DEATH) {
            return false;
        }
        if time_left > 0.0 {
            self.base.renderer.anim_paused = true;
            self.controllable = false;
            self.controllable_timeout = time_left;
        } else if self.base.frozen_time_left > 0.0 {
            self.controllable = true;
            self.controllable_timeout = 0.0;
        }
        self.base.frozen_time_left = time_left;
        true
    }

    /// `ActivateSugarRush()` (the white mask, the weapon wheel and the music are presentation only)
    pub fn activate_sugar_rush(&mut self, duration: f32) {
        if self.sugar_rush_left > 0.0 {
            self.sugar_rush_left = duration.max(1.0);
            return;
        }
        if duration <= 0.0 {
            return;
        }
        self.sugar_rush_left = duration;
        self.base.renderer.renderer_type = super::anim::RENDERER_PARTIAL_WHITE_MASK;
        self.weapon_wheel_state = WeaponWheelState::Hidden;
    }

    /// `AddAmmo()`: false when the weapon is full (or unlimited)
    /// `RemotePlayerOnServer::AddAmmo()`
    pub fn add_ammo(&mut self, weapon: usize, count: i16, prefs: &GamePrefs) -> bool {
        if !self.add_ammo_player(weapon, count, prefs) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::Ammo(weapon));
        true
    }

    /// `GetAmmoLimit()`: 999 with PreferencesCache::ExtendedAmmoLimit in a local session, else 99
    pub fn ammo_limit(&self, prefs: &GamePrefs) -> u32 {
        if prefs.extended_ammo_limit && self.online.is_none() { 999 } else { 99 }
    }

    /// `jjPLAYER::set_ammo()`: whole shots, 0..9999, but never raised past the ammo limit (a count already
    /// above it is kept; lowering always works); unlimited ammo stays unlimited
    pub fn set_script_ammo(&mut self, weapon: usize, v: i32, prefs: &GamePrefs) {
        if self.weapon_ammo[weapon] == u32::MAX {
            return;
        }
        let (old, limit) = ((self.weapon_ammo[weapon] / 256) as i32, self.ammo_limit(prefs) as i32);
        let mut v = v.clamp(0, 9999);
        if v > limit && v > old {
            v = old.max(limit);
        }
        self.weapon_ammo[weapon] = (v * 256) as u32;
    }

    fn add_ammo_player(&mut self, weapon: usize, count: i16, prefs: &GamePrefs) -> bool {
        const MULTIPLIER: u32 = 256;
        let limit = self.ammo_limit(prefs) * MULTIPLIER;
        if weapon >= 10 || self.weapon_ammo[weapon] == u32::MAX || self.weapon_ammo[weapon] >= limit {
            return false;
        }
        let switch_to = self.weapon_ammo[weapon] == 0;
        self.weapon_ammo[weapon] = (self.weapon_ammo[weapon].wrapping_add((count as i32 * MULTIPLIER as i32) as u32)).min(limit);
        // SetCurrentWeapon(AddAmmo): only with PreferencesCache::SwitchToNewWeapon (the preload draws nothing);
        // always online (`IsLocalSession()` false)
        if switch_to && (prefs.switch_to_new_weapon || self.online.is_some()) {
            self.current_weapon = weapon;
            self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::ADD_AMMO));
        }
        self.queue_sfx("PickupAmmo", 1.0, 1.0);
        true
    }

    /// `AddWeaponUpgrade(weaponType, upgrade)`: the first upgrade of a weapon switches to it
    /// `RemotePlayerOnServer::AddWeaponUpgrade()`
    pub fn add_weapon_upgrade(&mut self, weapon: usize, upgrade: u8) {
        self.add_weapon_upgrade_player(weapon, upgrade);
        self.notify_server(crate::level::server::PlayerEvent::WeaponUpgrades(weapon));
    }

    fn add_weapon_upgrade_player(&mut self, weapon: usize, upgrade: u8) {
        let switch_to = self.weapon_upgrades[weapon] == 0;
        self.weapon_upgrades[weapon] |= upgrade;
        if switch_to {
            // SetCurrentWeapon(AddUpgrade)
            self.current_weapon = weapon;
            self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::ADD_UPGRADE));
        }
    }

    /// `SpawnBird(type, pos)`: `false` when the player has one already. The player keeps a reference to it
    /// (`_spawnedBird`)
    pub fn spawn_bird(&mut self, level: &mut Level, ty: u8, pos: Vec2) -> bool {
        if self.spawned_bird.is_some() {
            return false;
        }
        let mut bird = super::environment::Bird::new(self.base.id);
        let mut params = [0u8; 16];
        params[0] = ty;
        params[1] = self.player_index as u8;
        let details = super::ActivationDetails { pos: (pos.x as i32, pos.y as i32, self.base.renderer.layer as i32 + 80), state: 0, ty: EventType::EMPTY, params };
        super::on_activated(&mut bird, level, &details);
        let id = level.add_actor(Box::new(bird));
        level.hold(id);
        self.spawned_bird = Some(id);
        true
    }

    /// `AddGems()` (`HandlePlayerGems()` is the HUD, and a server's treasure)
    pub fn add_gems(&mut self, level: &mut Level, gem_type: usize, count: i32) {
        if gem_type >= self.gems.len() {
            return;
        }
        let prev = self.gems[gem_type];
        self.gems[gem_type] += count;
        let new = self.gems[gem_type];
        level.with_server(|s, l| s.player_gems(l, self, gem_type as u8, prev, new));
        self.pending_hud.push(crate::level::HudEvent::Gems(gem_type as u8, self.gems[gem_type]));
        let pitch = 1.0 - (2.0 * ((self.gems_pitch as f32 * 0.05) % 1.0) - 1.0).abs();
        self.queue_sfx("PickupGem", 1.0, (0.7 + pitch * 0.6).min(1.3));
        self.gems_timer = 120.0;
        self.gems_pitch += 1;
    }

    /// `AddHealth()`: a negative amount fills it (the full carrot)
    /// `RemotePlayerOnServer::AddHealth()`
    pub fn add_health(&mut self, amount: i32) -> bool {
        if !self.add_health_player(amount) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::Health);
        true
    }

    fn add_health_player(&mut self, amount: i32) -> bool {
        const HEALTH_LIMIT: i32 = 5;
        let a = &mut self.base;
        if a.health >= HEALTH_LIMIT {
            return false;
        }
        if amount < 0 {
            a.health = a.max_health.max(HEALTH_LIMIT);
            self.queue_sfx("PickupMaxCarrot", 1.0, 1.0);
        } else {
            a.health = (a.health + amount).min(HEALTH_LIMIT);
            if a.max_health < a.health {
                a.max_health = a.health;
            }
            self.queue_sfx("PickupFood", 1.0, 1.0);
        }
        true
    }

    /// `AddLives()`
    pub fn add_lives(&mut self, count: i32) -> bool {
        // PlayerOnServer::AddLives(): 1-ups are blocked in multiplayer
        if self.online.is_some() {
            return false;
        }
        if self.lives >= 99 {
            return false;
        }
        self.lives = (self.lives + count).min(99);
        self.queue_sfx("PickupOneUp", 1.0, 1.0);
        true
    }

    /// `AddFastFire()`
    pub fn add_fast_fire(&mut self, count: i32) -> bool {
        const FAST_FIRE_LIMIT: i32 = 9;
        let mut current = (self.weapon_upgrades[0] >> 1) as i32;
        if current >= FAST_FIRE_LIMIT {
            return false;
        }
        current = (current + count).min(FAST_FIRE_LIMIT);
        self.weapon_upgrades[0] = (self.weapon_upgrades[0] & 1) | (current << 1) as u8;
        self.queue_sfx("PickupAmmo", 1.0, 1.0);
        true
    }

    /// `MorphTo(type)`: `false` when the player already is that type, or when no animation could be set
    /// `PlayerOnServer::MorphTo()`
    pub fn morph_to(&mut self, level: &mut Level, ty: u8) -> bool {
        if !self.morph_to_player(level, ty) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::MorphTo);
        true
    }

    fn morph_to_player(&mut self, level: &mut Level, ty: u8) -> bool {
        if self.player_type == ty {
            return false;
        }
        let previous = self.player_type;
        self.player_type = ty;
        // the fur colour is 0 with the default settings: no indexed sprites to ask for
        let old_trans_state = self.transition();
        let old_meta = self.base.metadata.clone().expect("a character's metadata");
        let old_anims = &old_meta.animations;
        self.base.metadata = level.request_metadata(character_traits(ty).0);
        // the C++ keeps playing a running transition out of the old metadata (the renderer already holds its
        // frames); its index is remapped here so it names the same state in the new metadata
        if let Some(s) = old_trans_state {
            let m = self.base.metadata.as_ref().expect("a character's metadata");
            match anim::find_animation(m, s) {
                Some(i) => {
                    self.base.current_transition = Some(i);
                    self.base.transition_metadata = None;
                }
                // one the new character does not have plays on out of the old character's animations
                None if self.base.transition_metadata.is_none() => self.base.transition_metadata = Some(old_meta.clone()),
                None => {}
            }
        }
        if self.current_special_move == SpecialMove::None
            || (self.current_special_move == SpecialMove::Buttstomp && matches!(ty, pt::JAZZ | pt::SPAZ | pt::LORI))
        {
            // the old metadata's state (its index means nothing in the new one)
            let prev = self.base.current_animation.map(|i| old_anims[i].state).expect("an animation");
            self.base.current_animation = None;
            if !self.set_anim(level, prev) && !self.set_anim(level, st::IDLE) {
                return false;
            }
        } else {
            self.base.current_animation = None;
            if !self.set_anim(level, st::FALL) {
                return false;
            }
            self.base.set(state::APPLY_GRAVITATION, true);
            self.controllable = true;
            if self.current_special_move == SpecialMove::Uppercut && self.base.external_force.y < 0.0 {
                self.base.external_force.y = 0.0;
            }
            self.current_special_move = SpecialMove::None;
        }
        if ty == pt::FROG {
            self.player_sfx(level, "Transform", 1.0, 1.0);
            self.controllable = false;
            self.controllable_timeout = 120.0;
            let t = match previous {
                pt::JAZZ => Some(TRANSFORM_FROG_FROM_JAZZ),
                pt::SPAZ => Some(TRANSFORM_FROG_FROM_SPAZ),
                pt::LORI => Some(TRANSFORM_FROG_FROM_LORI),
                _ => None,
            };
            if let Some(t) = t {
                self.set_trans(level, t, false, Some(CB_MORPH_END));
            }
        } else if previous == pt::FROG {
            self.controllable = false;
            self.controllable_timeout = 120.0;
            self.set_trans(level, st::TRANSITION_FROM_FROG, false, Some(CB_MORPH_END));
        } else {
            let p = self.base.pos;
            let l = self.base.renderer.layer as i32;
            for (dx, dy, dz) in [(-12.0, -6.0, 4), (-8.0, 28.0, 4), (12.0, 10.0, 4), (0.0, 12.0, 6)] {
                Explosion::create(level, ((p.x + dx) as i32, (p.y + dy) as i32, l + dz), ExplosionType::SmokeBrown, 1.0);
            }
        }
        true
    }

    /// `DisableControllable(timeout)`: `false` when control was already off (and the timeout positive) or the
    /// timeout is not positive
    pub fn disable_controllable(&mut self, level: &mut Level, timeout: f32) -> bool {
        if !self.controllable {
            if timeout <= 0.0 {
                self.controllable = true;
                self.controllable_timeout = 0.0;
                return true;
            }
            return false;
        }
        if timeout <= 0.0 {
            return false;
        }
        self.controllable = false;
        self.controllable_timeout = if timeout == f32::INFINITY { 0.0 } else { timeout };
        self.set_anim(level, st::IDLE);
        true
    }

    /// The inventory part of `MpLevelHandler::ResetAllPlayerStats()`: no coins, gems, ammo or upgrades (now or at
    /// the checkpoint), the blaster unlimited and selected
    pub fn reset_inventory_for_round(&mut self) {
        self.coins = 0;
        self.gems = [0; 4];
        self.weapon_ammo = [0; 10];
        self.inventory_checkpoint.weapon_ammo = [0; 10];
        self.inventory_checkpoint.coins = 0;
        self.inventory_checkpoint.gems = [0; 4];
        self.weapon_upgrades = [0; 10];
        self.inventory_checkpoint.weapon_upgrades = [0; 10];
        self.weapon_ammo[0] = u32::MAX;
        self.inventory_checkpoint.weapon_ammo[0] = u32::MAX;
        self.current_weapon = 0;
    }

    /// `SetDizzy(timeLeft)` (with `RemotePlayerOnServer::SetDizzy()`): true if the player was not dizzy
    pub fn set_dizzy(&mut self, time_left: f32) -> bool {
        let was_not_dizzy = self.dizzy_time <= 0.0;
        self.dizzy_time = time_left;
        self.notify_server(crate::level::server::PlayerEvent::Dizzy(time_left));
        was_not_dizzy
    }

    /// `IncreaseShieldTime()`
    /// `SetShield(shieldType, time)`: a new shield switches to the blaster (it fires the shield's shots)
    /// `PlayerOnServer::SetShield()`
    pub fn set_shield(&mut self, shield: u8, time: f32) -> bool {
        if !self.set_shield_player(shield, time) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::Shield);
        true
    }

    fn set_shield_player(&mut self, shield: u8, time: f32) -> bool {
        let switch_to_blaster = shield != 0 && self.active_shield == 0;
        self.active_shield = shield;
        self.active_shield_time = if shield != 0 { time } else { 0.0 };
        if switch_to_blaster {
            // SetCurrentWeapon(Blaster, Shield)
            self.current_weapon = 0;
            self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::SHIELD));
        }
        true
    }

    /// `DecreaseShieldTime(time)`: only while more than that is left
    fn decrease_shield_time(&mut self, time: f32) {
        if self.active_shield_time > time {
            self.active_shield_time -= time;
        }
    }

    /// Extended: tells the online server (nothing in single player)
    pub fn notify_server(&mut self, event: crate::level::server::PlayerEvent) {
        if let Some(o) = self.online.as_mut() {
            o.events.push(event);
        }
    }

    /// `PlayerOnServer::IsAttacking()`: a damaging move (a buttstomp only once it is falling) or sugar rush
    pub fn is_attacking(&self) -> bool {
        if self.current_special_move == SpecialMove::Buttstomp && self.base.current_transition.is_some() && self.sugar_rush_left <= 0.0 {
            return false;
        }
        self.current_special_move != SpecialMove::None || self.sugar_rush_left > 0.0
    }

    /// `ApplyPlayerBump(other, stackingEnabled)`: two overlapping players pushed apart along the axis of least
    /// overlap, with an elastic bump while they approach; `false` if nothing was done
    pub fn apply_player_bump(&mut self, level: &mut Level, other: &mut Player, stacking_enabled: bool) -> bool {
        const MAX_SEPARATION_PER_FRAME: f32 = 4.0;
        const RESTITUTION: f32 = 0.5;
        const MIN_SEPARATION_SPEED: f32 = 5.0;
        let (a, b) = (self.base.aabb_inner, other.base.aabb_inner);
        let overlap_x = a.r.min(b.r) - a.l.max(b.l);
        let overlap_y = a.b.min(b.b) - a.t.max(b.t);
        if overlap_x <= 0.0 || overlap_y <= 0.0 {
            return false;
        }
        if overlap_y <= overlap_x && stacking_enabled {
            // one stands on the other: the stacking resolver's
            return false;
        }
        let (normal, penetration) = if overlap_x < overlap_y {
            (Vec2::new(if self.base.pos.x < other.base.pos.x { -1.0 } else { 1.0 }, 0.0), overlap_x)
        } else {
            (Vec2::new(0.0, if self.base.pos.y < other.base.pos.y { -1.0 } else { 1.0 }), overlap_y)
        };
        let push = (penetration * 0.5).min(MAX_SEPARATION_PER_FRAME);
        let mut params = TileCollisionParams::default();
        movement::move_instantly(self, level, Vec2::new(normal.x * push, normal.y * push), MoveType::Relative, &mut params);
        let mut params = TileCollisionParams::default();
        movement::move_instantly(other, level, Vec2::new(-normal.x * push, -normal.y * push), MoveType::Relative, &mut params);
        let rel = Vec2::new(self.base.speed.x - other.base.speed.x, self.base.speed.y - other.base.speed.y);
        let approach = rel.x * normal.x + rel.y * normal.y;
        if approach < 0.0 {
            let impulse = (-(1.0 + RESTITUTION) * approach * 0.5).max(MIN_SEPARATION_SPEED);
            self.base.speed.x += normal.x * impulse;
            self.base.speed.y += normal.y * impulse;
            other.base.speed.x -= normal.x * impulse;
            other.base.speed.y -= normal.y * impulse;
        }
        true
    }

    /// `PlayerOnServer::OnHandleCollision()`'s own part: bumps and hits by other players' weapons. `Some` when
    /// it decided the collision
    fn on_server_collision(&mut self, other: &mut DynActor, level: &mut Level) -> Option<bool> {
        let my_team = self.online.as_ref()?.team;
        if let Some(op) = other.as_any().downcast_mut::<Player>() {
            if self.base.health > 0 && op.base.health > 0 && !self.is_attacking() && !op.is_attacking() {
                let stacking = level.player_stacking;
                if self.apply_player_bump(level, op, stacking) {
                    let ready = self.online.as_ref().is_some_and(|o| o.bump_cooldown <= 0.0);
                    if ready {
                        // BumpSyncIntervalFrames
                        if let Some(o) = self.online.as_mut() {
                            o.bump_cooldown = 6.0;
                        }
                        if let Some(o) = op.online.as_mut() {
                            o.bump_cooldown = 6.0;
                        }
                        self.notify_server(crate::level::server::PlayerEvent::Bumped);
                        op.notify_server(crate::level::server::PlayerEvent::Bumped);
                    }
                }
            }
        }
        // GetWeaponOwner(other): the player itself, a shot's or TNT's owner
        let other_player_team = other.as_any().downcast_ref::<Player>().map(|p| (p.base.id, p.online.as_ref().map(|o| o.team)));
        let (owner, owner_team) = match other_player_team {
            Some((id, team)) => (id, team?),
            None => {
                let id = other.shot_owner()?;
                let team = level.actor(id).and_then(|a| a.as_any().downcast_ref::<Player>()).and_then(|p| p.online.as_ref()).map(|o| o.team)?;
                (id, team)
            }
        };
        let can_hit = owner != self.base.id && (level.friendly_fire || owner_team != my_team);
        if self.base.health <= 0 || !can_hit {
            return None;
        }
        let mut other_is_player = false;
        if let Some(op) = other.as_any().downcast_ref::<Player>() {
            let attacking = self.is_attacking();
            if !attacking && !op.is_attacking() {
                return Some(true);
            }
            if attacking {
                return Some(false);
            }
            other_is_player = true;
        }
        if let Some(o) = self.online.as_mut() {
            o.last_attacker = Some(owner);
            o.last_attacker_timeout = 300.0;
        }
        if self.active_shield_time > 5.0 * 60.0 {
            let prev = self.active_shield_time;
            self.decrease_shield_time(5.0 * 60.0);
            if self.active_shield_time != prev {
                self.notify_server(crate::level::server::PlayerEvent::Shield);
            }
        } else if other.as_any().is::<super::weapons::FreezerShot>() {
            self.freeze(3.0 * 60.0);
        } else {
            let push = 4.0 * if self.base.pos.x > other.base().pos.x { 1.0 } else { -1.0 };
            self.take_damage(level, 1, push);
        }
        if !other_is_player {
            super::decrease_health(other, level, i32::MAX, None);
        }
        Some(true)
    }

    /// `MpLevelHandler::FindPlayerToStandOn()` on a server: the player whose head this one is on (or about
    /// to land on this frame), with `PlayerStacking` on
    fn find_player_to_stand_on(&self, level: &Level, time_mult: f32) -> Option<crate::level::ActorId> {
        const MIN_HORIZONTAL_OVERLAP: f32 = 4.0;
        const STAND_THRESHOLD: f32 = 6.0;
        if !level.player_stacking || self.base.speed.y < -0.1 {
            return None;
        }
        let me = self.base.aabb_inner;
        let feet = me.b;
        let next_feet = feet + self.base.speed.y * time_mult;
        // the other player's head from its position and this player's head offset (the same size)
        let head_offset = me.t - self.base.pos.y;
        for &id in &level.players {
            if id == self.base.id {
                continue;
            }
            let Some(o) = level.actor_ref(id).and_then(|a| a.as_any_ref().downcast_ref::<Player>()) else { continue };
            if o.player_type == pt::SPECTATE {
                continue;
            }
            let b = o.base.aabb_inner;
            if me.r - b.l < MIN_HORIZONTAL_OVERLAP || b.r - me.l < MIN_HORIZONTAL_OVERLAP {
                continue;
            }
            let top = o.base.pos.y + head_offset;
            if feet <= top + STAND_THRESHOLD && next_feet >= top - STAND_THRESHOLD {
                return Some(id);
            }
        }
        None
    }

    /// `UpdatePlayerStacking(timeMult, snap)`: standing on another player as on a one-way platform
    fn update_player_stacking(&mut self, level: &mut Level, time_mult: f32, snap: bool) {
        const STACK_SINK_DEPTH: f32 = 4.0;
        if let Some(ground) = self.find_player_to_stand_on(level, time_mult) {
            if snap {
                let gy = level.actor_ref(ground).map(|a| a.base().pos.y).unwrap_or(self.base.pos.y);
                let head = gy + (self.base.aabb_inner.t - self.base.pos.y);
                let delta = head - self.base.aabb_inner.b + STACK_SINK_DEPTH;
                if delta != 0.0 {
                    let mut params = TileCollisionParams::default();
                    movement::move_instantly(self, level, Vec2::new(0.0, delta), MoveType::Relative, &mut params);
                }
            }
            self.update_carrying_object(ground);
            self.stack_carrying = true;
        } else if self.stack_carrying {
            self.cancel_carrying_object(None);
            self.stack_carrying = false;
        }
    }

    /// `IsBeingStoodOnByPlayer()`
    fn is_being_stood_on_by_player(&self, level: &Level) -> bool {
        level.players.iter().any(|&id| {
            id != self.base.id
                && level.actor_ref(id).and_then(|a| a.as_any_ref().downcast_ref::<Player>()).is_some_and(|o| o.stack_carrying && o.carrying_object == Some(self.base.id))
        })
    }

    /// `PlayerOnServer::OnUpdate()`'s own part
    fn on_server_update(&mut self, time_mult: f32) {
        let Some(o) = self.online.as_mut() else { return };
        if !o.bump_initialized {
            o.bump_initialized = true;
            if self.player_type != pt::SPECTATE {
                self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, true);
            }
        }
        if o.bump_cooldown > 0.0 {
            o.bump_cooldown -= time_mult;
        }
        if o.last_attacker_timeout > 0.0 {
            o.last_attacker_timeout -= time_mult;
            if o.last_attacker_timeout <= 0.0 {
                o.last_attacker = None;
            }
        }
    }

    /// A hit the shield takes: five seconds off it and a blinking invulnerability
    fn shield_soft_hit(&mut self, hurt_time: f32) {
        self.decrease_shield_time(5.0 * 60.0);
        // GetHurtInvulnerableTime()
        self.grant_invulnerability(hurt_time, InvulnerableType::Blinking);
        self.queue_sfx("HurtSoft", 1.0, 1.0);
    }

    /// `PlayerOnServer::IncreaseShieldTime()`
    pub fn increase_shield_time(&mut self, time: f32) -> bool {
        if !self.increase_shield_time_player(time) {
            return false;
        }
        self.notify_server(crate::level::server::PlayerEvent::Shield);
        true
    }

    fn increase_shield_time_player(&mut self, time: f32) -> bool {
        if self.active_shield_time <= 0.0 {
            return false;
        }
        self.active_shield_time += time;
        self.queue_sfx("PickupGem", 1.0, 1.0);
        true
    }

    /// `GetInvulnerableType()`
    pub fn invulnerable_type(&self) -> InvulnerableType {
        if self.shield_spawn_time > SHIELD_DISABLED {
            InvulnerableType::Shielded
        } else if self.invulnerable_blink_time >= 0.0 {
            InvulnerableType::Blinking
        } else {
            InvulnerableType::Transient
        }
    }

    /// `SetInvulnerability()`
    /// `RemotePlayerOnServer::SetInvulnerability()`
    pub fn set_invulnerability(&mut self, time_left: f32, ty: InvulnerableType) {
        self.set_invulnerability_player(time_left, ty);
        self.notify_server(crate::level::server::PlayerEvent::Invulnerability(time_left, ty));
    }

    fn set_invulnerability_player(&mut self, time_left: f32, ty: InvulnerableType) {
        if time_left <= 0.0 {
            if self.invulnerable_time > 0.0 {
                self.base.set(state::IS_INVULNERABLE, false);
                self.invulnerable_time = 0.0;
                self.shield_spawn_time = SHIELD_DISABLED;
                self.draw_enabled = true;
            }
            return;
        }
        if ty == InvulnerableType::Shielded {
            if self.invulnerable_time > 0.0 {
                self.draw_enabled = true;
            }
            if self.shield_spawn_time <= SHIELD_DISABLED {
                self.shield_spawn_time = 1.0;
            }
        } else {
            self.invulnerable_blink_time = if ty == InvulnerableType::Transient { -1.0 } else { 0.0 };
            self.shield_spawn_time = SHIELD_DISABLED;
            if ty == InvulnerableType::Blinking {
                // as JJ2 (st187): blinking protection sets the blink counter too, to the same negative time
                self.script_blink = -time_left;
            }
        }
        self.base.set(state::IS_INVULNERABLE, true);
        self.invulnerable_time = time_left;
    }

    /// `GrantInvulnerability()`: never shortens a running one nor weakens its effect
    pub fn grant_invulnerability(&mut self, mut time_left: f32, mut ty: InvulnerableType) {
        if time_left <= 0.0 {
            return;
        }
        if self.invulnerable_time > 0.0 {
            if self.invulnerable_type().strength() > ty.strength() {
                ty = self.invulnerable_type();
            }
            if time_left < self.invulnerable_time {
                time_left = self.invulnerable_time;
            }
        }
        self.set_invulnerability(time_left, ty);
    }

    pub(crate) fn anim(&self) -> i32 {
        let a = &self.base;
        a.metadata.as_ref().unwrap().animations[a.current_animation.expect("an animation")].state
    }

    fn transition(&self) -> Option<i32> {
        let a = &self.base;
        a.current_transition.map(|i| a.transition_meta().unwrap().animations[i].state)
    }

    /// In a warp-in or warp-out transition (the server's race exit check)
    pub fn is_warping(&self) -> bool {
        matches!(self.transition(), Some(st::TRANSITION_WARP_IN | st::TRANSITION_WARP_OUT | st::TRANSITION_WARP_IN_FREEFALL | st::TRANSITION_WARP_OUT_FREEFALL))
    }

    fn can_jump(&self) -> bool {
        self.base.has(state::CAN_JUMP) || self.carrying_object.is_some()
    }

    fn facing_left(&self) -> bool {
        self.base.has(state::IS_FACING_LEFT)
    }

    /// `SetFacingLeft()` (the flip and the anchor are drawing only)
    fn set_facing_left(&mut self, v: bool) {
        self.base.set(state::IS_FACING_LEFT, v);
    }

    pub(crate) fn set_anim(&mut self, level: &mut dyn World, s: i32) -> bool {
        anim::set_animation(self, level, s, false)
    }

    fn set_trans(&mut self, level: &mut dyn World, s: i32, cancellable: bool, cb: Option<u32>) -> bool {
        anim::set_transition(self, level, s, cancellable, cb)
    }

    fn cancel_trans(&mut self, level: &mut dyn World) {
        anim::cancel_transition(self, level);
    }

    /// `SetPlayerTransition(state, cancellable, removeControl, specialMove, callback)`
    fn set_player_transition(&mut self, level: &mut dyn World, s: i32, cancellable: bool, remove_control: bool, special: SpecialMove, cb: Option<u32>) -> bool {
        if remove_control {
            self.controllable = false;
            self.controllable_timeout = 0.0;
        }
        self.current_special_move = special;
        self.set_trans(level, s, cancellable, cb)
    }

    /// The parameters of the two-argument `MoveInstantly(pos, type)`: nothing destroyed, downwards while not rising
    pub(crate) fn move_params(&self) -> TileCollisionParams {
        TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() }
    }

    fn move_rel(&mut self, level: &mut dyn World, x: f32, y: f32, force: bool, params: &mut TileCollisionParams) -> bool {
        let ty = if force { MoveType::RelativeForce } else { MoveType::Relative };
        movement::move_instantly(self, level, Vec2::new(x, y), ty, params)
    }

    fn reforged(level: &mut dyn World) -> bool {
        level.as_level().unwrap().is_reforged
    }

    /// `SetCopterFlight(timeLeft, type)`
    fn set_copter_flight(&mut self, time_left: f32, cheat: bool) {
        if time_left <= 0.0 {
            self.copter_frames_left = 0.0;
            self.fly_cheat_active = false;
            return;
        }
        self.copter_frames_left = time_left;
        self.fly_cheat_active = cheat;
    }

    /// `SetModifier(modifier)`; `false` when it is already the active one
    pub fn set_modifier(&mut self, level: &mut Level, modifier: Modifier) -> bool {
        self.set_modifier_with_decor(level, modifier, None)
    }

    /// `SetModifier(modifier, decor)`. The lizard copter's decor is the copter, whose `OnDetach()` destroys
    /// it: that copter is the one calling, so it destroys itself once this returns `true`.
    pub fn set_modifier_with_decor(&mut self, level: &mut Level, modifier: Modifier, decor: Option<crate::level::ActorId>) -> bool {
        if self.active_modifier == modifier {
            return false;
        }
        if let Some(id) = self.modifier_decor.take() {
            // OnDetach(): destroys the (already destroyed) copter again
            if let Some(mut c) = level.take_actor(id) {
                super::decrease_health(c.as_mut(), level, i32::MAX, None);
                level.put_actor(id, c);
            }
            level.release(id);
        }
        match modifier {
            Modifier::Airboard | Modifier::Copter => {
                self.controllable = true;
                self.end_damaging_move(level);
                self.base.set(state::APPLY_GRAVITATION, false);
                self.base.speed.y = 0.0;
                self.base.external_force.y = 0.0;
                self.base.internal_force_y = 0.0;
                self.active_modifier = modifier;
                if modifier == Modifier::Airboard {
                    if self.airboard_sound.is_none() {
                        self.airboard_sound = self.sfx(level, "Airboard", 0.6, 1.0);
                        level.sound.send(|id| SoundCmd::Looping(id, true), self.airboard_sound);
                    }
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    self.move_rel(level, 0.0, -16.0, false, &mut params);
                } else {
                    let cheat = self.fly_cheat_active;
                    self.set_copter_flight(if cheat { 1e6 } else { 10.0 * 60.0 }, cheat);
                    if self.copter_sound.is_none() {
                        self.copter_sound = self.sfx(level, "Copter", 0.6, 1.5);
                        level.sound.send(|id| SoundCmd::Looping(id, true), self.copter_sound);
                    }
                }
            }
            Modifier::LizardCopter => {
                self.controllable = true;
                self.end_damaging_move(level);
                self.base.set(state::APPLY_GRAVITATION, false);
                self.base.speed.y = 0.0;
                self.base.external_force.y = 0.0;
                self.base.internal_force_y = 0.0;
                self.active_modifier = modifier;
                let id = decor.expect("the lizard copter's decor");
                level.hold(id);
                self.modifier_decor = Some(id);
                self.set_copter_flight(3.0 * 60.0, false);
            }
            Modifier::None => {
                self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_TILESET_REDUCED, true);
                self.set_copter_flight(0.0, false);
                self.fly_mode_active = false;
                self.active_modifier = Modifier::None;
                level.sound.stop(&mut self.copter_sound);
                level.sound.stop(&mut self.airboard_sound);
                self.base.set(state::CAN_JUMP | state::APPLY_GRAVITATION, true);
                self.set_anim(level, st::FALL);
            }
        }
        // RemotePlayerOnServer::SetModifier()
        self.notify_server(crate::level::server::PlayerEvent::Modifier(modifier as u8, decor));
        true
    }

    /// `EndDamagingMove()`
    pub(crate) fn end_damaging_move(&mut self, level: &mut Level) {
        if self.current_special_move == SpecialMove::None {
            return;
        }
        self.base.set(state::APPLY_GRAVITATION, true);
        let s = self.anim() & !(st::UPPERCUT | st::BUTTSTOMP);
        self.set_anim(level, s);
        match self.current_special_move {
            SpecialMove::Uppercut => {
                if self.suspend_type == SuspendType::None {
                    self.set_trans(level, st::TRANSITION_UPPERCUT_END, false, None);
                }
                self.controllable = true;
                self.uppercut_time_left = 0.0;
                if self.base.external_force.y < 0.0 {
                    self.base.external_force.y = 0.0;
                }
            }
            SpecialMove::Sidekick => {
                self.cancel_trans(level);
                self.controllable = true;
                self.controllable_timeout = 10.0;
                self.sidekick_distance_left = 0.0;
                self.sidekick_time = 0.0;
            }
            _ => {}
        }
        self.current_special_move = SpecialMove::None;
    }

    /// `IsDashActive()`
    fn is_dash_active(&self) -> bool {
        self.is_run_pressed || self.dash_grace_left > 0.0
    }

    /// `GetSlideStrength()`
    fn slide_strength(&self, level: &Level) -> i32 {
        if !self.base.has(state::CAN_JUMP) {
            return -1;
        }
        let (e, p) = event_at(level, self.base.pos.x, self.base.pos.y + 32.0);
        if e != EventType::MODIFIER_SLIDE {
            return -1;
        }
        (p[0] as i32).min(3)
    }

    /// `GetAccBeltStrength()`
    fn acc_belt_strength(&self, level: &Level) -> i32 {
        if !self.base.has(state::CAN_JUMP) {
            return 0;
        }
        let (e, p) = event_at(level, self.base.pos.x, self.base.pos.y + 32.0);
        if e != EventType::AREA_H_FORCE {
            return 0;
        }
        p[3] as i32 - p[2] as i32
    }

    /// `UpdateDashState()`
    fn update_dash_state(&mut self, level: &Level, time_mult: f32) {
        if level.is_reforged {
            return;
        }
        if self.is_run_pressed {
            self.dash_grace_left = LEGACY_DASH_GRACE_TICKS;
            return;
        }
        if self.dash_grace_left <= 0.0 {
            return;
        }
        self.dash_grace_left -= time_mult;
        if self.dash_grace_left <= 0.0 {
            self.dash_grace_left = 0.0;
            if self.keep_running_time <= 0.0 && self.rf_blast_left <= 0.0 && self.current_special_move != SpecialMove::Sidekick {
                self.base.speed.x = clamp(self.base.speed.x, -LEGACY_WALK_SPEED, LEGACY_WALK_SPEED);
            }
        }
    }

    /// `_inventory`
    pub fn inventory(&self) -> Inventory {
        Inventory { coins: self.coins, food_eaten: self.food_eaten, gems: self.gems, weapon_ammo: self.weapon_ammo, weapon_upgrades: self.weapon_upgrades }
    }

    fn set_inventory(&mut self, i: Inventory) {
        self.coins = i.coins;
        self.food_eaten = i.food_eaten;
        self.gems = i.gems;
        self.weapon_ammo = i.weapon_ammo;
        self.weapon_upgrades = i.weapon_upgrades;
    }

    /// `SetCheckpoint(pos, ambientLight)`
    pub fn set_checkpoint(&mut self, pos: Vec2, ambient_light: f32) {
        self.checkpoint_pos = Vec2::new(pos.x, pos.y - 20.0);
        self.checkpoint_light = ambient_light;
        self.inventory_checkpoint = self.inventory();
    }

    /// `OnPerishInner()`
    fn on_perish_inner(&mut self, level: &mut Level) {
        self.trail_last_pos = self.base.pos;
        self.stop_all_active_sounds(level);
        self.base.set(state::CAN_JUMP, false);
        self.base.speed = Vec2::new(0.0, 0.0);
        self.base.external_force = Vec2::new(0.0, 0.0);
        self.base.internal_force_y = 0.0;
        self.fire_frames_left = 0.0;
        self.copter_frames_left = 0.0;
        self.push_frames_left = 0.0;
        self.weapon_cooldown = 0.0;
        self.controllable_timeout = 0.0;
        self.in_shallow_water = -1;
        self.keep_running_time = 0.0;
        self.invulnerable_time = 0.0;
        self.last_pole_time = 0.0;
        self.is_attached_to_pole = false;
        self.set_dizzy(0.0);
        self.set_modifier(level, Modifier::None);
        // SetShield(None, 0)
        self.set_shield(0, 0.0);
        self.set_player_transition(level, st::TRANSITION_DEATH, false, true, SpecialMove::None, Some(CB_DEATH_END));
        self.player_sfx(level, "Die", 1.3, 1.0);
    }

    /// The end of the death transition: the respawn at the checkpoint
    fn death_end(&mut self, level: &mut Level) {
        self.base.speed = Vec2::new(0.0, 0.0);
        self.base.external_force = Vec2::new(0.0, 0.0);
        self.base.internal_force_y = 0.0;
        self.in_shallow_water = -1;
        self.keep_running_time = 0.0;
        self.carrying_object = None;
        // an online player (`!IsLocalSession()`) has no last life: lives 0 is no game over there
        let local = !(self.online.is_some() && level.server.is_some());
        // Extended: the unlimited lives mode (never online: the modes are off there) takes no life
        let unlimited = level.has_mode(crate::level::game_mode::UNLIMITED_LIVES);
        if self.lives <= 1 && local && !unlimited {
            // the last life: game over (the sprite hidden: drawing only)
            self.lives = 0;
            level.handle_game_over();
            return;
        }
        if self.lives > 1 && self.lives < u8::MAX as i32 && !unlimited {
            self.lives -= 1;
        }
        // coins, gems, ammo and upgrades go back; food eaten only when Reforged
        let food_eaten = self.food_eaten;
        // Extended: the ammo retention mode keeps the ammo and weapon upgrades collected since the checkpoint
        let (ammo, upgrades) = (self.weapon_ammo, self.weapon_upgrades);
        self.set_inventory(self.inventory_checkpoint);
        if level.has_mode(crate::level::game_mode::AMMO_RETENTION) {
            self.weapon_ammo = ammo;
            self.weapon_upgrades = upgrades;
        }
        if !level.is_reforged {
            self.food_eaten = food_eaten;
        }
        self.weapon_upgrades[0] = 0;
        if self.weapon_ammo[self.current_weapon] == 0 {
            // SetCurrentWeapon(Blaster, Rollback)
            self.current_weapon = 0;
            self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::ROLLBACK));
        }
        if self.sugar_rush_left > 0.0 {
            self.sugar_rush_left = 0.0;
            self.base.renderer.renderer_type = super::anim::RENDERER_DEFAULT;
        }
        let pos = (self.base.pos.x as i32, self.base.pos.y as i32, self.base.renderer.layer as i32 - 40);
        super::corpse::PlayerCorpse::create(level, pos, self.player_type, self.player_index, self.base.has(state::IS_FACING_LEFT));
        self.notify_server(crate::level::server::PlayerEvent::FlushRemoting);
        self.set_anim(level, st::IDLE);
        let (id, index, pos) = (self.base.id, self.player_index, self.base.pos);
        // (the rollback respawns events that may look at this player: a snapshot stands in for it)
        level.script_event(crate::script::ScriptEvent::Died(index), Some(self));
        let respawn = if self.online.is_some() && level.server.is_some() {
            // MpLevelHandler::HandlePlayerDied()
            level.with_server(|s, l| s.player_died(l, self)).unwrap_or(true)
        } else {
            level.lend(self);
            let r = level.handle_player_died(id, index, pos);
            level.unlend();
            r
        };
        level.script_event(crate::script::ScriptEvent::Reload, Some(self));
        if respawn {
            self.base.health = self.base.max_health;
            if self.invulnerable_time <= 0.0 {
                self.base.set(state::IS_INVULNERABLE, false);
            }
            self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS, true);
            self.controllable = true;
            let mut params = TileCollisionParams::default();
            let cp = self.checkpoint_pos;
            movement::move_instantly(self, level, cp, MoveType::AbsoluteForce, &mut params);
            let light = self.checkpoint_light;
            self.set_ambient_light(level, light);
            self.apply_spawn_protection(level, 350);
        } else {
            // the respawn is delayed (online: the server respawns the player later)
            self.controllable = false;
            self.draw_enabled = false;
            self.invulnerable_time = 0.0;
            self.base.set(state::IS_INVULNERABLE, true);
            self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS, false);
        }
    }

    /// `jjPLAYER::set_rolling()`: rolling as in a tube for `time` frames
    pub fn set_tube_time(&mut self, level: &mut Level, time: f32) {
        if time > 0.0 {
            if self.in_tube_time <= 0.0 {
                self.end_damaging_move(level);
                self.set_anim(level, st::DASH | st::JUMP);
                self.controllable = false;
                self.base.set(state::CAN_JUMP | state::APPLY_GRAVITATION, false);
            }
            self.in_tube_time = time;
        } else if self.in_tube_time > 0.0 {
            self.controllable = true;
            self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET, true);
            self.in_tube_time = 0.0;
        }
    }

    /// `OnLevelChanging(initiator, exitType)`: called by `BeginLevelChange()` with its exit type, then each
    /// frame with `ExitType::None` until it says the player is ready. (The sounds and the rumble do nothing
    /// headless.)
    pub fn on_level_changing(&mut self, level: &mut Level, exit_type: u8) -> bool {
        let last = self.level_exiting;
        let success = self.on_level_changing_base(level, exit_type);
        // RemotePlayerOnServer::OnLevelChanging(): the client is told as a WarpIn when it starts
        if last == LevelExiting::None && self.base.health > 0 {
            self.notify_server(crate::level::server::PlayerEvent::LevelChanging(exit_type));
        }
        success
    }

    /// `PlayerOnServer::HitByBlast(attacker)`: a player-made script blast where players hurt each other
    pub fn hit_by_blast(&mut self, level: &mut Level, attacker: crate::level::ActorId, attacker_team: u8, attacker_x: f32) -> bool {
        if attacker == self.base.id || self.base.health <= 0 {
            return false;
        }
        let Some(o) = self.online.as_mut() else { return false };
        if !level.friendly_fire && o.team == attacker_team {
            return false;
        }
        o.last_attacker = Some(attacker);
        o.last_attacker_timeout = 300.0;
        if self.active_shield_time > 5.0 * 60.0 {
            let prev = self.active_shield_time;
            self.decrease_shield_time(5.0 * 60.0);
            if self.active_shield_time != prev {
                self.notify_server(crate::level::server::PlayerEvent::Shield);
            }
            return true;
        }
        self.take_damage(level, 1, 4.0 * if self.base.pos.x > attacker_x { 1.0 } else { -1.0 })
    }

    fn on_level_changing_base(&mut self, level: &mut Level, exit_type: u8) -> bool {
        use crate::level::exit_type as et;
        // deactivate any shield
        if self.active_shield_time > 70.0 {
            self.active_shield_time = 70.0;
        }
        if let Some(id) = self.spawned_bird.take() {
            if let Some(mut b) = level.take_actor(id) {
                b.as_any().downcast_mut::<super::environment::Bird>().expect("the spawned bird").fly_away(level);
                level.put_actor(id, b);
            }
            level.release(id);
        }
        match self.level_exiting {
            LevelExiting::Waiting | LevelExiting::WaitingForWarp => {
                let waiting = self.level_exiting == LevelExiting::Waiting;
                let ready_to_exit = waiting && self.can_jump() && self.base.speed.x.abs() < 1.0 && self.base.speed.y.abs() < 1.0;
                if ready_to_exit || self.last_pole_time <= 0.0 {
                    self.level_exiting = LevelExiting::Transition;
                    anim::force_cancel_transition(self, level);
                    let t = if ready_to_exit {
                        st::TRANSITION_END_OF_LEVEL
                    } else if self.is_freefall || (!waiting && self.in_water) {
                        st::TRANSITION_WARP_IN_FREEFALL
                    } else {
                        st::TRANSITION_WARP_IN
                    };
                    self.set_player_transition(level, t, false, true, SpecialMove::None, Some(CB_LEVEL_EXIT_END));
                    let gain = 1.0 / level.players.len().max(1) as f32;
                    self.player_sfx(level, if ready_to_exit { "EndOfLevel1" } else { "WarpIn" }, gain, 1.0);
                    self.base.set(state::APPLY_GRAVITATION, false);
                    self.base.speed = Vec2::default();
                    self.base.external_force = Vec2::default();
                    self.base.internal_force_y = 0.0;
                } else {
                    // refresh the animation, UpdateAnimation() is not called while not controllable
                    let old = self.anim();
                    let mut new = old & st::COMPOSITE_MASK;
                    if self.base.speed.x.abs() > f32::EPSILON {
                        new |= st::WALK;
                    }
                    if !self.can_jump() {
                        new |= if self.base.speed.y < 0.0 { st::JUMP } else { st::FALL };
                    }
                    self.set_anim(level, new);
                    if (old == st::FALL || old == st::FREEFALL) && new == st::IDLE {
                        self.set_trans(level, st::TRANSITION_FALL_TO_IDLE, true, None);
                    }
                }
                return false;
            }
            LevelExiting::Transition => return false,
            LevelExiting::Ready => return true,
            LevelExiting::None => {}
        }
        if self.base.health <= 0 {
            // dead: no transition
            self.level_exiting = LevelExiting::Ready;
            return true;
        }
        if self.suspend_type != SuspendType::None {
            let mut params = TileCollisionParams::default();
            self.move_rel(level, 0.0, 4.0, true, &mut params);
            self.suspend_type = SuspendType::None;
            self.suspend_time = 60.0;
        }
        self.controllable = false;
        self.base.set(state::IS_INVULNERABLE | state::APPLY_GRAVITATION, true);
        self.fire_frames_left = 0.0;
        self.copter_frames_left = 0.0;
        self.push_frames_left = 0.0;
        self.invulnerable_time = 0.0;
        if self.sugar_rush_left > 1.0 {
            self.sugar_rush_left = 1.0;
        }
        let masked = exit_type & et::TYPE_MASK;
        let warp_like = masked == et::WARP || masked == et::BONUS || masked == et::BOSS;
        if exit_type & et::FAST_TRANSITION != 0 {
            if warp_like {
                self.level_exiting = LevelExiting::WaitingForWarp;
                self.last_pole_time = 0.0;
                false
            } else {
                self.level_exiting = LevelExiting::Ready;
                true
            }
        } else {
            // (the initiator, or player 1 when the level ends it: one player here)
            if self.player_index == 0 {
                self.player_sfx(level, "EndOfLevel", 1.0, 1.0);
            }
            if warp_like || self.in_water {
                self.level_exiting = LevelExiting::WaitingForWarp;
                self.last_pole_time = 100.0;
            } else {
                self.level_exiting = LevelExiting::Waiting;
                self.set_facing_left(false);
                self.last_pole_time = 300.0;
            }
            false
        }
    }

    /// `TakeDamage(amount, pushForce)`: whether the player was hurt
    pub fn take_damage(&mut self, level: &mut Level, amount: i32, push_force: f32) -> bool {
        self.take_damage_ex(level, amount, push_force, false)
    }

    /// `TakeDamage(amount, pushForce, ignoreInvulnerable)`
    pub fn take_damage_ex(&mut self, level: &mut Level, amount: i32, push_force: f32, ignore_invulnerable: bool) -> bool {
        // PlayerOnServer::TakeDamage()
        if self.online.as_ref().is_some_and(|o| !o.can_take_damage) {
            return false;
        }
        if !self.take_damage_player(level, amount, push_force, ignore_invulnerable) {
            return false;
        }
        if let Some(o) = self.online.as_mut() {
            let (health, attacker) = (self.base.health, o.last_attacker);
            o.events.push(crate::level::server::PlayerEvent::TakeDamage { amount, push_force, health, attacker });
            level.with_server(|s, l| s.player_take_damage(l, self));
        }
        true
    }

    /// `Player::TakeDamage()`
    fn take_damage_player(&mut self, level: &mut Level, amount: i32, push_force: f32, ignore_invulnerable: bool) -> bool {
        if amount <= 0 || self.base.health <= 0 || (!ignore_invulnerable && self.base.has(state::IS_INVULNERABLE)) || self.level_exiting != LevelExiting::None {
            return false;
        }
        // cancel climbing and the copter
        if self.transition() == Some(st::TRANSITION_LEDGE_CLIMB) {
            anim::force_cancel_transition(self, level);
            let x = if self.base.has(state::IS_FACING_LEFT) { 6.0 } else { -6.0 };
            let mut params = TileCollisionParams::default();
            self.move_rel(level, x, 0.0, true, &mut params);
        } else if matches!(self.active_modifier, Modifier::Copter | Modifier::LizardCopter) && !self.fly_cheat_active {
            self.set_modifier(level, Modifier::None);
        }
        // the bird is an extra life
        if let Some(id) = self.spawned_bird.take() {
            if let Some(mut b) = level.take_actor(id) {
                b.as_any().downcast_mut::<super::environment::Bird>().expect("the spawned bird").fly_away(level);
                level.put_actor(id, b);
            }
            level.release(id);
            self.base.health += 1;
        }
        super::decrease_health(self, level, amount, None);

        self.base.speed.x = 0.0;
        self.base.internal_force_y = 0.0;
        self.fire_frames_left = 0.0;
        if !self.fly_cheat_active {
            self.copter_frames_left = 0.0;
        }
        self.push_frames_left = 0.0;
        self.base.set(state::CAN_JUMP, false);
        self.is_attached_to_pole = false;

        if self.base.health > 0 {
            self.base.external_force.x = push_force;
            if !self.in_water && self.active_modifier == Modifier::None {
                self.base.speed.y = -6.5;
                self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS, true);
                self.set_anim(level, st::IDLE);
            }
            self.set_player_transition(level, st::HURT, false, true, SpecialMove::None, Some(CB_HURT_END));
            // GetHurtInvulnerableTime() (the rumble does nothing here)
            let t = level.hurt_invulnerable_time();
            self.grant_invulnerability(t, InvulnerableType::Blinking);
            self.player_sfx(level, "Hurt", 1.0, 1.0);
        } else {
            self.base.external_force.x = 0.0;
            self.base.speed.y = 0.0;
            self.player_sfx(level, "Die", 1.3, 1.0);
        }
        true
    }

    /// `TakeDamage()` and the shield's soft hit, for a hurting tile
    fn hurt_by_tile(&mut self, level: &mut Level) {
        if self.base.has(state::IS_INVULNERABLE) || self.sugar_rush_left > 0.0 {
            return;
        }
        if self.active_shield_time > 0.0 {
            self.shield_soft_hit(level.hurt_invulnerable_time());
            return;
        }
        let push = self.base.speed.x * 0.25;
        self.take_damage(level, 1, push);
    }

    // --- OnUpdatePhysics() ---

    fn on_update_physics(&mut self, level: &mut Level, time_mult: f32) {
        self.base.set(state::IS_DIRTY, true);
        self.level_reforged = level.is_reforged;
        if !level.is_reforged {
            if self.base.speed.y >= 0.0 {
                self.float_up_rise = false;
            }
            let a = &mut self.base;
            a.max_rise_speed = if self.current_special_move == SpecialMove::None { LEGACY_RISE_SPEED_CAP } else { 0.0 };
            a.vertical_speed_limit = if self.in_tube_time > 0.0 || a.speed.y < -16.0 { LEGACY_VERTICAL_SPEED_LIMIT } else { 16.0 };
            a.horizontal_speed_limit = if self.current_special_move == SpecialMove::Sidekick {
                cmax(LEGACY_LORI_SIDEKICK_SPEED, LEGACY_SPAZ_SIDEKICK_SPEED)
            } else {
                LEGACY_VERTICAL_SPEED_LIMIT
            };
            if self.current_special_move == SpecialMove::Sidekick && self.sidekick_distance_left > 0.0 {
                let remaining_per_tick = self.sidekick_distance_left / cmax(time_mult, 0.01);
                self.base.max_applied_speed_x =
                    if self.player_type == pt::LORI { remaining_per_tick } else { cmin(LEGACY_APPLIED_SPEED_CAP, remaining_per_tick) };
                if self.player_type == pt::LORI {
                    self.sidekick_time += time_mult;
                    self.base.speed.x = (LEGACY_LORI_KICK_RAMP * self.sidekick_time * self.sidekick_time).copysign(self.base.speed.x);
                }
            } else if self.in_tube_time > 0.0 || self.acc_belt_strength(level) != 0 {
                self.base.max_applied_speed_x = cmax(LEGACY_APPLIED_SPEED_CAP, self.base.speed.x.abs());
            } else {
                self.base.max_applied_speed_x = LEGACY_APPLIED_SPEED_CAP;
            }
            self.base.landing_tolerance = LEGACY_LANDING_TOLERANCE;
        }

        let warping = matches!(
            self.transition(),
            Some(st::TRANSITION_WARP_IN | st::TRANSITION_WARP_IN_FREEFALL | st::TRANSITION_WARP_OUT | st::TRANSITION_WARP_OUT_FREEFALL)
        );
        if !warping {
            let (bx, _, bw, _) = level.level_bounds;
            let a = &mut self.base;
            if a.pos.x < bx as f32 {
                a.pos.x = bx as f32;
            } else if a.pos.x > (bx + bw) as f32 {
                a.pos.x = (bx + bw) as f32;
            }
        }

        if self.carrying_object.is_some() {
            let a = &mut self.base;
            a.speed.y = 0.0;
            a.external_force.y = 0.0;
            a.internal_force_y = 0.0;
        }

        self.push_solid_objects(level, time_mult);

        let a = &self.base;
        let mut params = TileCollisionParams { destruct_type: destruct_type::COLLAPSE, downwards: a.speed.y >= 0.0, ..Default::default() };
        if self.current_special_move == SpecialMove::Sidekick || self.sugar_rush_left > 0.0 {
            params.destruct_type |= destruct_type::SPECIAL;
        } else if self.current_special_move == SpecialMove::Buttstomp || self.current_special_move == SpecialMove::Uppercut {
            params.destruct_type |= destruct_type::SPECIAL | crate::tiles::VERTICAL_MOVE;
        }
        if a.speed.x.abs() > f32::EPSILON || a.speed.y.abs() > f32::EPSILON || self.sugar_rush_left > 0.0 {
            params.destruct_type |= destruct_type::SPEED;
            params.speed = if self.sugar_rush_left > 0.0 { 64.0 } else { cmax(a.speed.x.abs(), a.speed.y.abs()) };
        }
        movement::try_standard_movement(self, level, time_mult, &mut params);

        if !level.is_reforged && self.frame_start_speed_y < 0.0 && self.base.has(state::APPLY_GRAVITATION) {
            let one_step = LEGACY_FALL_GRAVITY * time_mult;
            if self.base.speed.y > one_step && self.base.speed.y <= LEGACY_RISE_GRAVITY_RELEASED * time_mult {
                self.base.speed.y = one_step;
            }
        }
        if !self.base.has(state::APPLY_GRAVITATION) {
            self.base.external_force.y = cmin(self.base.external_force.y + 0.002 * time_mult, 0.0);
        }
        if !level.is_reforged {
            let fall_cap = if self.current_special_move == SpecialMove::Buttstomp { LEGACY_BUTTSTOMP_SPEED } else { LEGACY_FALL_SPEED_CAP };
            if self.base.speed.y > fall_cap {
                self.base.speed.y = fall_cap;
            }
        }
        if params.tiles_destroyed > 0 {
            self.score += params.tiles_destroyed * 50;
        }
        self.on_update_hitbox();
        // (the C++ skips UpdateFrozenState() for its own)
        if self.base.renderer.anim_paused {
            if self.base.frozen_time_left <= 0.0 {
                self.base.renderer.anim_paused = false;
                self.base.renderer.renderer_type = super::anim::RENDERER_DEFAULT;
                // the ice breaks (the rumble is presentation only)
                let (x, y, l) = (self.base.pos.x as i32, self.base.pos.y as i32, self.base.renderer.layer as i32);
                for _ in 0..10 {
                    super::explosion::Explosion::create(level, (x, y, l + 10), super::explosion::ExplosionType::IceShrapnel, 1.0);
                }
                super::explosion::Explosion::create(level, (x, y, l + 90), super::explosion::ExplosionType::SmokeWhite, 1.0);
                level.play_common_sfx("IceBreak", self.base.pos, 1.0, 1.0);
            } else {
                self.base.renderer.renderer_type = super::anim::RENDERER_FROZEN_MASK;
                self.base.frozen_time_left -= time_mult;
            }
        }
    }

    /// `OnPushSolidObject(timeMult, pushSpeedX)`
    fn on_push_solid_object(&mut self, level: &Level, time_mult: f32, push_speed_x: f32) {
        // RemotePlayerOnServer::OnPushSolidObject(): the client is told first
        self.notify_server(crate::level::server::PlayerEvent::Push(push_speed_x));
        if push_speed_x.abs() > 0.0 {
            if level.is_reforged {
                self.base.speed.x = push_speed_x * 1.2 * time_mult;
            } else {
                self.base.speed.x = LEGACY_PUSH_SPEED.copysign(push_speed_x);
            }
            self.push_frames_left = 12.0;
            self.push_contact_this_frame = true;
            self.fire_frames_left = 0.0;
            self.can_push_further = true;
        } else {
            self.can_push_further = false;
        }
    }

    /// `CanBreakSolidObjects()`
    pub fn can_break_solid_objects(&self) -> bool {
        if self.sugar_rush_left > 0.0 {
            return true;
        }
        if self.current_special_move == SpecialMove::Buttstomp && self.base.current_transition.is_some() {
            // "Buttstomp is probably in starting transition, do nothing yet"
            return false;
        }
        self.current_special_move != SpecialMove::None
    }

    /// `CanMoveVertically()`
    pub fn can_move_vertically(&self) -> bool {
        self.in_water || self.active_modifier != Modifier::None
    }

    /// `CancelCarryingObject(expectedActor)`
    pub fn cancel_carrying_object(&mut self, expected: Option<crate::level::ActorId>) {
        if expected.is_some() && self.carrying_object != expected {
            return;
        }
        self.carrying_object = None;
        if self.suspend_type == SuspendType::SwingingVine {
            self.suspend_type = SuspendType::None;
            self.base.set(state::APPLY_GRAVITATION, true);
            self.base.renderer.rotation = 0.0;
        }
    }

    /// `UpdateCarryingObject(actor)` (not hanging from a swinging vine)
    pub fn update_carrying_object(&mut self, id: crate::level::ActorId) {
        if self.carrying_object.is_some() && self.carrying_object != Some(id) {
            return;
        }
        self.carrying_object = Some(id);
        self.can_double_jump = true;
        if self.suspend_type == SuspendType::SwingingVine {
            self.suspend_type = SuspendType::None;
            self.base.set(state::APPLY_GRAVITATION, true);
            self.base.renderer.rotation = 0.0;
        }
    }

    /// `UpdateCarryingObject(actor, SuspendType::SwingingVine)`: hanging from a swinging vine
    pub fn update_carrying_object_vine(&mut self, id: crate::level::ActorId) {
        if self.carrying_object.is_some() && self.carrying_object != Some(id) {
            return;
        }
        self.carrying_object = Some(id);
        self.can_double_jump = true;
        self.suspend_type = SuspendType::SwingingVine;
        self.base.set(state::APPLY_GRAVITATION, false);
    }

    /// `PushSolidObjects()`
    fn push_solid_objects(&mut self, level: &mut Level, _time_mult: f32) {
        self.push_contact_this_frame = false;
        if self.push_frames_left > 0.0 {
            self.push_frames_left -= _time_mult;
        } else {
            self.can_push_further = false;
        }
        if self.can_jump() && self.controllable && self.controllable_external && self.is_actively_pushing {
            let offset = if self.facing_left() { -4.0 } else { 4.0 };
            let i = self.base.aabb_inner;
            let hitbox = Aabb { l: i.l + offset, t: i.t + 8.0, r: i.r + offset, b: i.b - 14.0 };
            let mut params = TileCollisionParams::default();
            let (empty, collider) = level.is_position_empty_collider(self, &hitbox, &mut params);
            if !empty {
                if let Some(id) = collider {
                    if let Some(mut o) = level.take_actor(id) {
                        if o.solid_one_way().is_some() {
                            self.base.set(state::IS_SOLID_OBJECT, false);
                            let left = self.base.speed.x < 0.0;
                            level.lend(self);
                            let push_speed_x = o.solid_push(level, left, _time_mult).expect("a solid object");
                            level.unlend();
                            self.on_push_solid_object(level, _time_mult, push_speed_x);
                            self.base.set(state::IS_SOLID_OBJECT, true);
                        }
                        level.put_actor(id, o);
                    }
                }
            }
        } else {
            let mut lifted_by_solid = false;
            if self.base.has(state::IS_SOLID_OBJECT) {
                let i = self.base.aabb_inner;
                let aabb = Aabb { l: i.l, t: i.t - 20.0, r: i.r, b: i.t + 6.0 };
                let mut params = TileCollisionParams::default();
                let prev = self.base.state;
                self.base.set(state::COLLIDE_WITH_TILESET, false);
                let (empty, collider) = level.is_position_empty_collider(self, &aabb, &mut params);
                if !empty {
                    if let Some(id) = collider {
                        if let Some(o) = level.actor(id) {
                            if o.solid_one_way().is_some() {
                                lifted_by_solid = self.base.aabb_inner.t >= o.base().aabb_inner.t;
                            }
                        }
                    }
                }
                self.base.state = prev;
            }
            // IsServer() (Extended: an online server's player): another player standing on this one is shown
            // (`_beingStoodOn`, sent to its client) but does not hold it; local co-op is not ported
            let authoritative = self.online.is_some();
            let stood_on_by_player = authoritative && self.is_being_stood_on_by_player(level);
            if lifted_by_solid {
                if !self.is_lifting && self.base.speed.y.abs() < 1.0 {
                    self.is_lifting = true;
                    self.set_trans(level, st::TRANSITION_LIFT_START, true, None);
                }
            } else {
                self.is_lifting = false;
            }
            if authoritative {
                self.being_stood_on = stood_on_by_player;
            }
        }
    }

    // --- UpdateAnimation() ---

    fn update_animation(&mut self, level: &mut Level, time_mult: f32) {
        if !self.controllable {
            return;
        }
        let old_state = self.anim();
        let new_state;
        if self.in_water {
            new_state = st::SWIM;
        } else if self.active_modifier == Modifier::Airboard {
            new_state = st::AIRBOARD;
        } else if self.active_modifier == Modifier::Copter {
            new_state = st::COPTER;
        } else if self.active_modifier == Modifier::LizardCopter {
            new_state = st::HOOK;
        } else if self.suspend_type == SuspendType::SwingingVine {
            new_state = st::SWING;
        } else if self.on_pinball_paddle_time > 0.0 {
            new_state = st::DASH | st::JUMP;
        } else if self.is_lifting || (self.being_stood_on && self.can_jump() && self.base.speed.x.abs() < 1.0 && self.base.speed.y.abs() < 1.0) {
            new_state = st::LIFT;
        } else if self.can_jump()
            && self.is_actively_pushing
            && self.push_frames_left > 0.0
            && self.keep_running_time <= 0.0
            && self.fire_frames_left <= 0.0
            && (self.push_contact_this_frame || self.base.speed.x.abs() <= MAX_PUSHING_SPEED)
        {
            new_state = st::PUSH;
            if self.in_idle_transition {
                self.in_idle_transition = false;
                self.cancel_trans(level);
            }
        } else {
            let mut composite = self.anim() & st::COMPOSITE_MASK;
            if self.is_actively_pushing == self.was_actively_pushing || !level.is_reforged {
                let abs_speed_x = self.base.speed.x.abs();
                let dash_threshold = if level.is_reforged { MAX_RUNNING_SPEED } else { LEGACY_WALK_SPEED };
                if abs_speed_x > dash_threshold {
                    composite |= st::DASH;
                } else if self.keep_running_time > 0.0 {
                    composite |= st::RUN;
                } else if abs_speed_x > (if self.fire_frames_left > 0.0 { 1.0 } else { 0.0 }) {
                    composite |= st::WALK;
                }
                if self.in_idle_transition {
                    self.in_idle_transition = false;
                    self.cancel_trans(level);
                }
            }
            if self.fire_frames_left > 0.0 {
                composite |= st::SHOOT;
            }
            if self.suspend_type != SuspendType::None {
                composite |= st::HOOK;
            } else if self.can_jump() {
                if self.dizzy_time > 0.0 {
                    composite |= st::DIZZY;
                }
            } else if self.base.speed.y < 0.0 {
                composite |= if self.is_spring { st::SPRING } else { st::JUMP };
            } else if self.is_freefall {
                composite |= st::FREEFALL;
                self.is_spring = false;
            } else {
                composite |= st::FALL;
                self.is_spring = false;
            }
            new_state = composite;
        }

        if new_state == st::IDLE {
            if self.idle_time > 600.0 {
                self.idle_time = 0.0;
                if self.base.current_transition.is_none() {
                    let max_idx = character_traits(self.player_type).1;
                    if max_idx > 0 {
                        let selected = level.rng.fast(0, max_idx as u32) as i32;
                        if self.set_trans(level, st::IDLE_BORED_1 + selected, true, None) {
                            const IDLE_BORED: [&str; 5] = ["IdleBored1", "IdleBored2", "IdleBored3", "IdleBored4", "IdleBored5"];
                            self.player_sfx(level, IDLE_BORED[selected as usize], 1.0, 1.0);
                        }
                    }
                }
            } else {
                self.idle_time += time_mult;
            }
        } else {
            self.idle_time = 0.0;
        }

        self.set_anim(level, new_state);

        if !self.is_attached_to_pole {
            match old_state {
                st::WALK => {
                    if new_state == st::DASH {
                        self.set_trans(level, st::TRANSITION_RUN_TO_DASH, true, None);
                    } else if new_state == st::IDLE && level.is_reforged {
                        self.in_idle_transition = true;
                        self.set_trans(level, st::TRANSITION_RUN_TO_IDLE, true, Some(CB_IDLE_TRANSITION_END));
                    }
                }
                st::DASH => {
                    if new_state == st::IDLE && level.is_reforged {
                        self.in_idle_transition = true;
                        self.set_trans(level, st::TRANSITION_DASH_TO_IDLE, true, Some(CB_DASH_TO_IDLE_END));
                    }
                }
                st::FALL | st::FREEFALL => {
                    if new_state == st::IDLE {
                        self.set_trans(level, st::TRANSITION_FALL_TO_IDLE, true, None);
                    }
                }
                st::IDLE => {
                    if new_state == st::JUMP {
                        self.set_trans(level, st::TRANSITION_IDLE_TO_JUMP, true, None);
                    } else if new_state != st::IDLE {
                        self.in_ledge_transition = false;
                        if self.transition() == Some(st::TRANSITION_LEDGE) {
                            self.cancel_trans(level);
                        }
                    } else if !self.in_ledge_transition
                        && self.carrying_object.is_none()
                        && self.base.speed.x.abs() < 1.0
                        && self.base.speed.y.abs() < 1.0
                    {
                        let i = self.base.aabb_inner;
                        let aabb_l = Aabb { l: i.l + 2.0, t: i.b - 10.0, r: i.l + 4.0, b: i.b + 28.0 };
                        let aabb_r = Aabb { l: i.r - 4.0, t: i.b - 10.0, r: i.r - 2.0, b: i.b + 28.0 };
                        let mut params = TileCollisionParams { downwards: true, ..Default::default() };
                        let ledge = if self.facing_left() {
                            level.is_position_empty(self, &aabb_l, &mut params) && !level.is_position_empty(self, &aabb_r, &mut params)
                        } else {
                            !level.is_position_empty(self, &aabb_l, &mut params) && level.is_position_empty(self, &aabb_r, &mut params)
                        };
                        if ledge {
                            self.in_ledge_transition = true;
                            let cb = if self.player_type == pt::SPAZ { Some(CB_LEDGE_END) } else { None };
                            self.set_trans(level, st::TRANSITION_LEDGE, true, cb);
                            self.player_sfx(level, "Ledge", 1.0, 1.0);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // --- CheckSuspendState() ---

    fn check_suspend_state(&mut self, level: &mut Level, time_mult: f32) {
        if self.suspend_time > 0.0 {
            self.suspend_time -= time_mult;
            return;
        }
        if self.suspend_type == SuspendType::SwingingVine || self.active_modifier != Modifier::None {
            return;
        }
        let current_state = self.anim();
        let (px, py) = (self.base.pos.x, self.base.pos.y);
        let mut new_suspend = level.tile_map.tile_suspend_state(px, py - 1.0);
        let mut snap = (0.0f32, 0.0f32);
        if self.suspend_type != SuspendType::None {
            if new_suspend == self.suspend_type {
                return;
            }
        } else {
            const CONTACT_OFFSET: f32 = 4.0;
            const CONTACT_DELAY: f32 = 4.0;
            const TOLERANCE_X: f32 = 14.0;
            const TOLERANCE_UP: f32 = 2.0;
            const TOLERANCE_UP_RISING: f32 = 8.0;
            let sy = self.base.speed.y;
            let sweep = sy.abs() * time_mult;
            let grab_line = CONTACT_OFFSET + if sy > 0.0 { CONTACT_DELAY } else { 0.0 };
            let reach_up = if !self.can_jump() && sy < 0.0 { TOLERANCE_UP_RISING } else { TOLERANCE_UP };
            let tol_up = grab_line + reach_up + if sy > 0.0 { sweep } else { 0.0 };
            let tol_down = -grab_line + if sy < 0.0 { sweep } else { 0.0 };
            let (s, o) = level.tile_map.tile_suspend_state_snap(px, py - 1.0, TOLERANCE_X, tol_up, tol_down);
            new_suspend = s;
            snap = o;
            if new_suspend == SuspendType::None {
                return;
            }
        }

        if new_suspend != SuspendType::None && self.player_type != pt::FROG && self.base.frozen_time_left <= 0.0 {
            if !level.is_reforged && self.current_special_move == SpecialMove::Buttstomp && new_suspend == SuspendType::Vine {
                self.end_damaging_move(level);
            }
            if self.current_special_move == SpecialMove::None {
                if snap != (0.0, 0.0) {
                    let mut params = self.move_params();
                    if !self.move_rel(level, snap.0, snap.1, false, &mut params) {
                        return;
                    }
                }
                self.suspend_type = new_suspend;
                self.base.set(state::APPLY_GRAVITATION, false);
                if self.base.speed.y > 0.0 && new_suspend == SuspendType::Vine {
                    self.player_sfx(level, "HookAttach", 0.8, 1.2);
                }
                self.base.speed.y = 0.0;
                self.base.external_force.y = 0.0;
                self.is_freefall = false;
                self.is_spring = false;
                self.copter_frames_left = 0.0;
                if new_suspend == SuspendType::Hook || self.was_fire_pressed {
                    self.base.speed.x = 0.0;
                    self.base.external_force.x = 0.0;
                }
                let mut params = TileCollisionParams::default();
                while level.tile_map.tile_suspend_state(self.base.pos.x, self.base.pos.y - 1.0) != SuspendType::None {
                    self.move_rel(level, 0.0, 1.0, true, &mut params);
                }
                self.move_rel(level, 0.0, -1.0, true, &mut params);
                self.set_anim(level, st::HOOK);
            }
        } else {
            self.suspend_type = SuspendType::None;
            self.suspend_time = 8.0;
            if current_state & (st::BUTTSTOMP | st::COPTER) == st::IDLE && !self.is_attached_to_pole {
                self.base.set(state::APPLY_GRAVITATION, true);
            }
        }
    }

    // --- CheckEndOfSpecialMoves() ---

    fn check_end_of_special_moves(&mut self, level: &mut Level, time_mult: f32) {
        if self.current_special_move == SpecialMove::Buttstomp && (self.can_jump() || self.suspend_type != SuspendType::None) {
            self.end_damaging_move(level);
            if self.suspend_type == SuspendType::None && !self.is_spring {
                let tx = (self.base.pos.x as i32) / 32;
                let ty = (self.base.pos.y as i32 + 24) / 32;
                if event_at_tile(level, tx, ty).0 == EventType::GEM_STOMP {
                    level.events.store_tile_event(tx, ty, EventType::EMPTY, 0, None);
                    for _ in 0..8 {
                        let fx = level.rng.next_float_range(-12.0, 12.0);
                        let fy = level.rng.next_float_range(-2.0, 0.2);
                        let mut params = [0u8; 16];
                        params[1] = 0x01 | 0x04;
                        let (x, y) = ((self.base.pos.x + fx * 2.0) as i32, (self.base.pos.y + fy * 4.0) as i32);
                        if let Some(mut actor) = level.spawn_event_at(EventType::GEM, &params, 0, x, y, 0) {
                            let f = &mut actor.base_mut().external_force;
                            f.x += fx;
                            f.y += fy;
                            level.add_actor(actor);
                        }
                    }
                }
                if level.is_reforged {
                    self.controllable = false;
                    self.set_trans(level, st::TRANSITION_BUTTSTOMP_END, false, Some(CB_BUTTSTOMP_END));
                } else {
                    self.set_trans(level, st::TRANSITION_BUTTSTOMP_END, true, None);
                }
            } else {
                self.controllable = true;
            }
        }

        if self.current_special_move == SpecialMove::Uppercut
            && self.base.current_transition.is_none()
            && self.anim() & st::UPPERCUT == st::UPPERCUT
            && (if level.is_reforged { self.base.speed.y > -2.0 } else { self.uppercut_time_left <= 0.0 })
        {
            self.end_damaging_move(level);
        }

        let mut sidekick_spent = false;
        if self.current_special_move == SpecialMove::Sidekick && self.sidekick_distance_left > 0.0 {
            self.sidekick_distance_left -= (self.base.pos.x - self.base.frame_start_pos.x).abs();
            if self.sidekick_distance_left <= 0.0 {
                self.sidekick_distance_left = 0.0;
                self.base.external_force.x = 0.0;
                sidekick_spent = true;
                if self.player_type == pt::LORI {
                    self.base.speed.x = 0.0;
                } else {
                    self.base.speed.x = clamp(self.base.speed.x, -LEGACY_WALK_SPEED, LEGACY_WALK_SPEED);
                }
            }
        }
        if self.current_special_move == SpecialMove::Sidekick
            && self.base.current_transition.is_none()
            && (sidekick_spent || self.controllable || self.base.speed.x.abs() < 0.01)
        {
            self.end_damaging_move(level);
            self.controllable = true;
            self.controllable_timeout = 0.0;
            if self.suspend_type == SuspendType::None {
                self.set_trans(level, st::TRANSITION_UPPERCUT_END, false, None);
            }
        }

        if self.active_modifier != Modifier::Copter && self.active_modifier != Modifier::LizardCopter {
            let cancel_copter;
            if self.anim() & st::COPTER == st::COPTER {
                cancel_copter = self.can_jump() || self.suspend_type != SuspendType::None || self.copter_frames_left <= 0.0;
                self.set_copter_flight(self.copter_frames_left - time_mult, false);
                let cap = if level.is_reforged { 1.5 } else { LEGACY_COPTER_DESCENT_SPEED };
                self.base.speed.y = cmin(self.base.speed.y + level.gravity * time_mult, cap);
            } else {
                cancel_copter = self.anim() & st::FALL == st::FALL && self.copter_frames_left > 0.0;
            }
            if cancel_copter {
                self.copter_frames_left = 0.0;
                let s = self.anim() & !st::COPTER;
                self.set_anim(level, s);
                if !self.is_attached_to_pole {
                    self.base.set(state::APPLY_GRAVITATION, true);
                }
            }
        }
    }

    // --- OnHandleWater() ---

    fn on_handle_water(&mut self, level: &mut Level) {
        if self.in_water {
            if self.base.pos.y >= level.water_level {
                self.base.set(state::APPLY_GRAVITATION, false);
                // the sprite turns with the swimming direction (the per-pixel collisions use it)
                let (sx, sy) = (self.base.speed.x, self.base.speed.y);
                if sx.abs() > 1.0 || sy.abs() > 1.0 {
                    const PI: f32 = std::f32::consts::PI;
                    let mut angle = if sx == 0.0 {
                        if self.base.has(state::IS_FACING_LEFT) {
                            (-sy).atan2(-f32::EPSILON)
                        } else {
                            sy.atan2(f32::EPSILON)
                        }
                    } else if sx < 0.0 {
                        (-sy).atan2(-sx)
                    } else {
                        sy.atan2(sx)
                    };
                    if angle > PI {
                        angle -= PI * 2.0;
                    }
                    self.base.renderer.rotation = super::clamp(angle, -(PI / 3.0), PI / 3.0);
                } else {
                    // Extended: still, the sprite levels out (3 degrees a frame), so the shots go straight
                    // again; Resurrection kept the last swim's tilt and aimed by it
                    let r = self.base.renderer.rotation;
                    self.base.renderer.rotation = if r > 0.05 { r - 0.05 } else if r < -0.05 { r + 0.05 } else { 0.0 };
                }
                if self.base.current_transition.is_none() {
                    let cur = self.base.current_animation.unwrap();
                    let d = self.base.metadata.as_ref().unwrap().animations[cur].anim_duration;
                    let (sx, sy) = (self.base.speed.x, self.base.speed.y);
                    self.base.renderer.anim_duration = cmax(d + 1.0 - (sx * sx + sy * sy).sqrt() * 0.26, 0.4);
                }
            } else if self.water_cooldown_left <= 0.0 {
                self.in_water = false;
                self.water_cooldown_left = 20.0;
                self.base.set(state::APPLY_GRAVITATION | state::CAN_JUMP, true);
                self.base.external_force.y = -0.6;
                self.base.renderer.rotation = 0.0;
                self.set_anim(level, st::JUMP);
                let (x, y) = (self.base.pos.x, level.water_level);
                self.on_water_splash(level, x, y, false);
            }
        } else {
            if self.base.pos.y >= level.water_level && self.water_cooldown_left <= 0.0 {
                self.in_water = true;
                self.water_cooldown_left = 20.0;
                self.fly_cheat_active = false;
                if self.active_modifier == Modifier::Copter || self.active_modifier == Modifier::Airboard {
                    self.set_modifier(level, Modifier::None);
                }
                self.controllable = true;
                self.end_damaging_move(level);
                let (x, y) = (self.base.pos.x, level.water_level);
                self.on_water_splash(level, x, y, true);
            }
            if self.anim() == st::WALK && self.base.current_transition.is_none() {
                let cur = self.base.current_animation.unwrap();
                let d = self.base.metadata.as_ref().unwrap().animations[cur].anim_duration;
                self.base.renderer.anim_duration = d * (1.4 - 0.4 * cmin(self.base.speed.x.abs(), MAX_RUNNING_SPEED) / MAX_RUNNING_SPEED);
            }
        }
    }

    /// `OnWaterSplash()`: a splash (and a sound)
    fn on_water_splash(&mut self, level: &mut Level, x: f32, y: f32, inwards: bool) {
        Explosion::create(level, (x as i32, y as i32, self.base.renderer.layer as i32 + 2), ExplosionType::WaterSplash, 1.0);
        level.play_common_sfx("WaterSplash", Vec2::new(x, y), if inwards { 0.7 } else { 1.0 }, 0.5);
    }

    // --- OnHandleAreaEvents() ---

    fn on_handle_area_events(&mut self, level: &mut Level, time_mult: f32) -> (bool, i32) {
        let mut weapon_allowed = true;
        let mut water_block = -1;
        const SWEEP_STEP: f32 = 16.0;
        const MAX_SWEEP_SAMPLES: i32 = 16;
        let start = self.base.frame_start_pos;
        let delta = Vec2::new(self.base.pos.x - start.x, self.base.pos.y - start.y);
        let distance = cmax(delta.x.abs(), delta.y.abs());
        let sample_count = if distance > SWEEP_STEP { ((distance / SWEEP_STEP) as i32 + 1).min(MAX_SWEEP_SAMPLES) } else { 1 };
        let mut last_tile = (i32::MIN, i32::MIN);
        let mut states_handled = false;
        for i in 1..=sample_count {
            let is_last = i == sample_count;
            let sample = if is_last {
                self.base.pos
            } else {
                let f = i as f32 / sample_count as f32;
                Vec2::new(start.x + delta.x * f, start.y + delta.y * f)
            };
            let tile = ((sample.x as i32) / 32, (sample.y as i32) / 32);
            let mut pass = if is_last { PASS_STATES } else { 0 };
            if tile != last_tile {
                pass |= PASS_EFFECTS;
                last_tile = tile;
            }
            if pass == 0 {
                continue;
            }
            states_handled |= is_last;
            if self.handle_area_event_at(level, sample.x, sample.y, time_mult, pass, &mut weapon_allowed, &mut water_block) {
                break;
            }
        }
        if !states_handled {
            let p = self.base.pos;
            self.handle_area_event_at(level, p.x, p.y, time_mult, PASS_STATES, &mut weapon_allowed, &mut water_block);
        }

        const EXT: f32 = 2.0;
        if !self.is_attached_to_pole && self.transition() != Some(st::TRANSITION_LEDGE_CLIMB) {
            let corners = |p: &Player| {
                let i = p.base.aabb_inner;
                [(p.base.pos.x, p.base.pos.y), (i.l - EXT, i.t - EXT), (i.r + EXT, i.t - EXT), (i.r + EXT, i.b + EXT), (i.l - EXT, i.b + EXT)]
            };
            if self.current_special_move != SpecialMove::Buttstomp {
                let float_up = corners(self).iter().any(|&(x, y)| event_at(level, x, y).0 == EventType::AREA_FLOAT_UP);
                if float_up && (self.external_force_cooldown <= 0.0 || self.base.speed.y < 0.0) {
                    let g = level.gravity;
                    if self.anim() & st::COPTER == st::COPTER {
                        self.base.speed.y = cmax(self.base.speed.y - g * time_mult * 8.0, -6.0);
                    } else if !level.is_reforged && self.base.has(state::APPLY_GRAVITATION) {
                        self.base.speed.y = -LEGACY_FLOAT_UP_SPEED;
                        self.base.external_force.y = 0.0;
                        self.float_up_rise = true;
                    } else if self.base.has(state::APPLY_GRAVITATION) {
                        self.base.external_force.y = -2.0 * g * time_mult;
                        self.base.speed.y = cmin(g * time_mult, self.base.speed.y);
                    } else {
                        self.base.speed.y = cmax(self.base.speed.y - g * time_mult, -6.0);
                    }
                }
            }
            // The first corner with the event gives the parameters (the C++ `||` chain stops there)
            let hforce = corners(self).iter().map(|&(x, y)| event_at(level, x, y)).find(|(e, _)| *e == EventType::AREA_H_FORCE);
            if let Some((_, p)) = hforce {
                let (p1, p2) = (p[4], p[5]);
                if p2 != 0 || p1 != 0 {
                    let factor = if level.is_reforged { 0.7 } else { LEGACY_WIND_FACTOR };
                    let mut params = self.move_params();
                    self.move_rel(level, (p2 as i32 - p1 as i32) as f32 * factor * time_mult, 0.0, false, &mut params);
                }
            }
            if self.base.has(state::CAN_JUMP) {
                let (e, p) = event_at(level, self.base.pos.x, self.base.pos.y + 32.0);
                if e == EventType::AREA_H_FORCE {
                    let (p1, p2, p3, p4) = (p[0], p[1], p[2], p[3]);
                    if p2 != 0 || p1 != 0 {
                        let factor = if level.is_reforged { 0.7 } else { LEGACY_BELT_FACTOR };
                        let mut params = self.move_params();
                        self.move_rel(level, (p2 as i32 - p1 as i32) as f32 * factor * time_mult, 0.0, false, &mut params);
                    }
                    if (p4 != 0 || p3 != 0) && level.is_reforged {
                        self.base.speed.x += (p4 as i32 - p3 as i32) as f32 * 0.1;
                    }
                }
            }
        }
        (weapon_allowed, water_block)
    }

    /// `HandleAreaEventAt()`: `true` when the event took over (the sweep stops)
    #[allow(clippy::too_many_arguments)]
    fn handle_area_event_at(
        &mut self,
        level: &mut Level,
        x: f32,
        y: f32,
        _time_mult: f32,
        pass: u8,
        weapon_allowed: &mut bool,
        water_block: &mut i32,
    ) -> bool {
        let (e, p) = event_at(level, x, y);
        if pass & PASS_STATES != 0 {
            match e {
                EventType::LIGHT_AMBIENT => {
                    // Intensity, Red, Green, Blue, Flicker (only the intensity is used)
                    self.set_ambient_light(level, p[0] as f32 / 255.0);
                }
                EventType::AREA_NO_FIRE => {
                    if p[0] == 0 {
                        *weapon_allowed = false;
                    }
                }
                EventType::AREA_WATER_BLOCK => {
                    *water_block = ((y as i32) / 32) * 32 + p[0] as i32;
                }
                _ => {}
            }
        }
        if pass & PASS_EFFECTS == 0 {
            return false;
        }
        match e {
            EventType::WARP_ORIGIN => {
                // only outside a transition that cannot be cancelled, except some cosmetic ones
                let t = self.transition();
                let ok = t.is_none()
                    || self.base.current_transition_cancellable
                    || matches!(
                        t,
                        Some(
                            st::DASH_JUMP
                                | st::SPRING
                                | st::TRANSITION_COPTER_SHOOT_TO_COPTER
                                | st::TRANSITION_FALL_SHOOT_TO_FALL
                                | st::TRANSITION_HOOK_SHOOT_TO_HOOK
                                | st::TRANSITION_SHOOT_TO_IDLE
                                | st::TRANSITION_UPPERCUT_END
                        )
                    );
                if ok {
                    let c = level.warp_target(p[0] as u32);
                    if c.0 >= 0.0 && c.1 >= 0.0 {
                        let mut flags = 0;
                        if p[1] != 0 {
                            flags |= warp_flags::FAST;
                        }
                        if p[2] != 0 {
                            flags |= warp_flags::INCREMENT_LAPS;
                        }
                        self.warp_to_position(level, Vec2::new(c.0, c.1), flags);
                        return true;
                    }
                }
            }
            EventType::MODIFIER_DEATH => {
                self.take_damage_ex(level, i32::MAX, 0.0, true);
                return true;
            }
            EventType::MODIFIER_SET_WATER => {
                // BroadcastTriggeredEvent(): the water level, at once with "Instant", or moving there a bit a frame
                // (begin_frame()); no lighting. OnTriggeredEvent() is only the rolling rock's, which is not ported.
                let to = u16::from_le_bytes([p[0], p[1]]) as f32;
                if p[2] != 0 {
                    level.water_level = to;
                    level.water_target = None;
                } else {
                    level.water_target = if to != level.water_level { Some(to) } else { None };
                }
            }
            EventType::MODIFIER_LIMIT_CAMERA_VIEW => {
                let left = u16::from_le_bytes([p[0], p[1]]) as i32;
                let width = u16::from_le_bytes([p[2], p[3]]) as i32;
                let left = (if left == 0 { (x / 32.0) as i32 } else { left }) * 32;
                let width = width * 32;
                level.limit_camera_view(self.base.pos, left, width);
            }
            // a declined pole leaves the rest of the path to be examined
            EventType::MODIFIER_H_POLE => return self.initial_pole_stage(level, true, Vec2::new(x, y)),
            EventType::MODIFIER_V_POLE => return self.initial_pole_stage(level, false, Vec2::new(x, y)),
            EventType::MODIFIER_TUBE => {
                let no_clip_only = p[5] != 0;
                if no_clip_only == self.base.has(state::COLLIDE_WITH_TILESET) {
                    return false;
                }
                // XSpeed, YSpeed, (Wait Time, Trig Sample: not implemented in the C++ either), Become No-clip
                let centre_diagonal = self.in_tube_time <= 0.0;
                self.enter_tube(level, Vec2::new(x, y), p[0] as i8 as f32, p[1] as i8 as f32, p[4] != 0, true, centre_diagonal);
                return true;
            }
            EventType::AREA_END_OF_LEVEL => {
                // ExitType, Fast, TextID, TextOffset, Coins
                if self.level_exiting == LevelExiting::None {
                    let coins_required = u16::from_le_bytes([p[4], p[5]]) as i32;
                    if coins_required <= self.coins {
                        self.coins -= coins_required;
                        let mut exit_type = p[0];
                        if p[1] != 0 {
                            exit_type |= crate::level::exit_type::FAST_TRANSITION;
                        }
                        let next_level = if p[2] != 0 { level.get_level_text(p[2] as u32, p[3] as i32, '|').0 } else { String::new() };
                        level.begin_level_change(Some(self), exit_type, &next_level);
                        return true;
                    } else if self.bonus_warp_timer <= 0.0 {
                        self.notify_server(crate::level::server::PlayerEvent::Coins { prev: self.coins, new: self.coins });
                        level.hud_event(crate::level::HudEvent::Coins(self.coins));
                        self.sfx(level, "BonusWarpNotEnoughCoins", 1.0, 1.0);
                        self.bonus_warp_timer = 400.0;
                    }
                }
            }
            EventType::AREA_TEXT => {
                // Text, TextOffset, Vanish
                level.show_level_text(p[0] as u32, if p[1] != 0 { p[1] as i32 } else { -1 }, '|');
                if p[2] != 0 {
                    level.events.store_tile_event((x / 32.0) as i32, (y / 32.0) as i32, EventType::EMPTY, 0, None);
                }
            }
            EventType::AREA_CALLBACK => {
                // skipped while warping: the script's onFunctionN(), then the actors
                if !matches!(
                    self.transition(),
                    Some(st::TRANSITION_WARP_IN | st::TRANSITION_WARP_OUT | st::TRANSITION_WARP_IN_FREEFALL | st::TRANSITION_WARP_OUT_FREEFALL)
                ) {
                    let ev = crate::script::ScriptEvent::Callback { id: p[0], param: p[1], vanish: p[2] != 0, player: Some(self.player_index) };
                    level.script_event(ev, Some(self));
                    level.broadcast_triggered_event(EventType::AREA_CALLBACK, &p[..]);
                }
            }
            EventType::AREA_ACTIVATE_BOSS => {
                // Music: BroadcastTriggeredEvent()
                level.activate_boss_by_area(Some(self), &p);
                if self.sugar_rush_left > 1.0 {
                    self.sugar_rush_left = 1.0;
                }
            }
            EventType::AREA_FLY_OFF => {
                if self.active_modifier == Modifier::Airboard && !self.fly_cheat_active {
                    self.set_modifier(level, Modifier::None);
                }
            }
            EventType::AREA_REVERT_MORPH => {
                if self.player_type != self.player_type_original {
                    self.morph_to(level, self.player_type_original);
                    return true;
                }
            }
            EventType::AREA_MORPH_TO_FROG => {
                if self.player_type != pt::FROG {
                    self.morph_to(level, pt::FROG);
                    return true;
                }
            }
            EventType::AREA_NO_FIRE => match p[0] {
                1 => self.weapon_allowed = true,
                2 => self.weapon_allowed = false,
                _ => {}
            },
            // Trigger ID, Turn On, (Switch: not implemented in the C++ either)
            EventType::TRIGGER_ZONE => level.tile_map.set_trigger(p[0], p[1] != 0),
            // Rock ID
            EventType::ROLLING_ROCK_TRIGGER => level.broadcast_triggered_event(EventType::ROLLING_ROCK_TRIGGER, &p[..]),
            _ => {}
        }
        false
    }

    // --- OnUpdateTimers() ---

    fn on_update_timers(&mut self, level: &mut Level, time_mult: f32) {
        // JJ2's blink counter, as scripts see it (jjPLAYER::blink): runs towards 0 from either side
        if self.script_blink > 0.0 {
            self.script_blink = (self.script_blink - time_mult).max(0.0);
        } else if self.script_blink < 0.0 {
            self.script_blink = (self.script_blink + time_mult).min(0.0);
        }
        if self.invulnerable_time > 0.0 {
            self.invulnerable_time -= time_mult;
            if self.invulnerable_time <= 0.0 {
                self.base.set(state::IS_INVULNERABLE, false);
                self.draw_enabled = true;
                self.shield_spawn_time = SHIELD_DISABLED;
            } else if self.shield_spawn_time > SHIELD_DISABLED {
                self.shield_spawn_time -= time_mult;
                if self.shield_spawn_time <= 0.0 {
                    self.shield_spawn_time += 1.0;
                    level.tile_map.create_player_debris(&self.base, false);
                }
            } else if self.invulnerable_blink_time >= 0.0 && self.transition() != Some(st::HURT) {
                self.invulnerable_blink_time -= time_mult;
                if self.invulnerable_blink_time <= 0.0 {
                    self.draw_enabled = !self.draw_enabled;
                    self.invulnerable_blink_time = 3.0;
                }
            } else {
                self.draw_enabled = true;
            }
        }

        if self.controllable_timeout > 0.0 {
            self.controllable_timeout -= time_mult;
            if self.controllable_timeout <= 0.0 {
                self.controllable = true;
                if self.is_attached_to_pole {
                    // something went wrong: off the pole
                    self.unstick_from_pole(level);
                    self.base.set(state::APPLY_GRAVITATION, true);
                    self.is_attached_to_pole = false;
                    self.was_actively_pushing = false;
                    self.controllable_timeout = 4.0;
                    self.last_pole_time = 10.0;
                }
            } else {
                self.controllable = false;
            }
        }

        if self.jump_time > 0.0 {
            self.jump_time -= time_mult;
        }
        if self.external_force_cooldown > 0.0 {
            self.external_force_cooldown -= time_mult;
        }
        if self.spring_cooldown > 0.0 {
            self.spring_cooldown -= time_mult;
        }
        if self.uppercut_time_left > 0.0 {
            self.uppercut_time_left -= time_mult;
            if self.uppercut_time_left < 0.0 {
                self.uppercut_time_left = 0.0;
            }
        }
        if self.double_jump_window_left > 0.0 {
            self.double_jump_window_left -= time_mult;
        }
        if self.on_pinball_paddle_time > 0.0 {
            self.on_pinball_paddle_time -= time_mult;
        }
        if self.rf_blast_left > 0.0 {
            self.rf_blast_left -= time_mult;
            if self.rf_blast_left <= 0.0 {
                self.rf_blast_left = 0.0;
                self.base.speed.x = clamp(self.base.speed.x, -LEGACY_WALK_SPEED, LEGACY_WALK_SPEED);
            }
        }
        if self.weapon_cooldown > 0.0 {
            self.weapon_cooldown -= time_mult;
        }
        if self.bonus_warp_timer > 0.0 {
            self.bonus_warp_timer -= time_mult;
        }
        if self.last_pole_time > 0.0 {
            self.last_pole_time -= time_mult;
        }
        if self.script_pole_left > 0.0 {
            // a script's pole spin holds the player still until it launches
            self.script_pole_left -= time_mult;
            self.base.speed = Vec2::default();
            self.base.external_force = Vec2::default();
            self.base.internal_force_y = 0.0;
            if self.script_pole_left <= 0.0 {
                self.script_pole_left = 0.0;
                self.base.speed = self.script_pole_speed;
                // measured: a horizontal launch also hops (poleSpin(8, 0, 20) leaves at ySpeed -1)
                if self.script_pole_speed.x.abs() >= self.script_pole_speed.y.abs() {
                    self.base.speed.y -= LEGACY_FRAME_RATE_SCALE;
                }
                if self.script_pole_speed.x != 0.0 {
                    self.set_facing_left(self.script_pole_speed.x < 0.0);
                }
                self.base.set(state::APPLY_GRAVITATION, true);
                self.is_attached_to_pole = false;
                self.was_actively_pushing = false;
                self.controllable_timeout = 4.0;
                self.last_pole_time = 10.0;
                self.player_sfx(level, "HookAttach", 0.8, 1.2);
            }
        }
        if self.gems_timer > 0.0 {
            self.gems_timer -= time_mult;
            if self.gems_timer <= 0.0 {
                self.gems_pitch = 0;
            }
        }
        if self.water_cooldown_left > 0.0 {
            self.water_cooldown_left -= time_mult;
        }
        if self.fire_frames_left > 0.0 {
            self.fire_frames_left -= time_mult;
            if self.fire_frames_left <= 0.0 {
                let a = self.anim();
                let moving = st::WALK | st::RUN | st::DASH | st::BUTTSTOMP | st::SWIM | st::AIRBOARD | st::LIFT | st::SPRING;
                let t = self.transition();
                if a & moving == st::IDLE
                    && (t.is_none() || (t != Some(st::TRANSITION_RUN_TO_IDLE) && t != Some(st::TRANSITION_DASH_TO_IDLE)))
                    && !self.is_attached_to_pole
                {
                    if a & st::HOOK == st::HOOK {
                        self.set_trans(level, st::TRANSITION_HOOK_SHOOT_TO_HOOK, false, None);
                    } else if a & st::COPTER == st::COPTER {
                        self.set_anim(level, st::COPTER);
                        self.set_trans(level, st::TRANSITION_COPTER_SHOOT_TO_COPTER, false, None);
                    } else if a & st::FALL == st::FALL {
                        self.set_trans(level, st::TRANSITION_FALL_SHOOT_TO_FALL, false, None);
                    } else if a & st::CROUCH == st::CROUCH {
                        anim::set_animation(self, level, st::CROUCH, true);
                    } else {
                        self.set_trans(level, st::TRANSITION_SHOOT_TO_IDLE, false, None);
                    }
                }
            }
        }
        if self.weapon_flare_time > 0.0 {
            self.weapon_flare_time -= time_mult;
        }
        if self.dizzy_time > 0.0 {
            self.dizzy_time -= time_mult;
        }
        if self.active_shield_time > 0.0 {
            self.active_shield_time -= time_mult;
            if self.active_shield_time <= 0.0 {
                self.active_shield = 0;
            }
        }
        if self.sugar_rush_left > 0.0 {
            self.sugar_rush_left -= time_mult;
            if self.sugar_rush_left > 0.0 {
                self.sugar_rush_stars_time -= time_mult;
                if self.sugar_rush_stars_time <= 0.0 {
                    self.sugar_rush_stars_time = level.rng.fast_float_range(2.0, 8.0);
                    level.tile_map.create_player_debris(&self.base, true);
                }
            } else {
                self.base.renderer.renderer_type = super::anim::RENDERER_DEFAULT;
            }
        }
        // Weapon Wheel Transitions (the renderer's outline is drawing only)
        match self.weapon_wheel_state {
            WeaponWheelState::Opening => self.weapon_wheel_state = WeaponWheelState::Visible,
            WeaponWheelState::Closing => self.weapon_wheel_state = WeaponWheelState::Hidden,
            _ => {}
        }
        if self.active_modifier == Modifier::Copter || self.active_modifier == Modifier::LizardCopter {
            let cheat = self.fly_cheat_active;
            self.set_copter_flight(self.copter_frames_left - time_mult, cheat);
            if self.copter_frames_left <= 0.0 {
                self.set_modifier(level, Modifier::None);
            } else if let Some(id) = self.modifier_decor {
                if let Some(mut c) = level.take_actor(id) {
                    let mut params = TileCollisionParams { downwards: c.base().speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(c.as_mut(), level, self.base.pos, MoveType::AbsoluteForce, &mut params);
                    level.put_actor(id, c);
                }
            }
        }
        if self.copter_sound.is_some() {
            if self.anim() & st::COPTER == st::COPTER {
                level.sound.send(|id| SoundCmd::Position(id, self.base.pos), self.copter_sound);
            } else {
                level.sound.stop(&mut self.copter_sound);
            }
        }
        if self.airboard_sound.is_some() {
            if self.anim() & st::AIRBOARD == st::AIRBOARD {
                level.sound.send(|id| SoundCmd::Position(id, self.base.pos), self.airboard_sound);
            } else {
                level.sound.stop(&mut self.airboard_sound);
            }
        }
        // Trail (`PreferencesCache::ShowPlayerTrails`: lights only)
        if level.prefs.show_player_trails {
            let mut i = 0;
            while i < self.trail.len() {
                let part = &mut self.trail[i];
                part.intensity -= time_mult * 0.04;
                part.brightness -= time_mult * 0.04;
                part.radius_far -= time_mult * 0.4;
                if part.radius_far <= 0.0 {
                    self.trail.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            let sp = self.base.speed;
            let fast = sp.x * sp.x + sp.y * sp.y > if self.is_run_pressed { 36.0 } else { 100.0 };
            if (self.keep_running_time > 0.0 || fast) && self.in_tube_time <= 0.0 {
                const TRAIL_DIVISION: f32 = 10.0;
                let (mut dx, mut dy) = (self.base.pos.x - self.trail_last_pos.x, self.base.pos.y - self.trail_last_pos.y);
                let len = (dx * dx + dy * dy).sqrt();
                let mut distance = (len / TRAIL_DIVISION) as i32;
                if distance > 0 {
                    dx /= len;
                    dy /= len;
                    while distance > 0 {
                        distance -= 1;
                        self.trail_last_pos.x += dx * TRAIL_DIVISION;
                        self.trail_last_pos.y += dy * TRAIL_DIVISION;
                        self.trail.push(super::LightEmitter::new(self.trail_last_pos, 0.5, 0.8, 0.0, 28.0));
                    }
                }
            } else {
                self.trail_last_pos = self.base.pos;
            }
        }
        if self.in_tube_time > 0.0 {
            self.in_tube_time -= time_mult;
            if self.in_tube_time <= 0.0 {
                self.controllable = true;
                self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET, true);
                if !level.is_reforged {
                    self.base.speed.x = clamp(self.base.speed.x, -LEGACY_WALK_SPEED, LEGACY_WALK_SPEED);
                }
            } else {
                // the weapons stop while the player is not controllable
                level.sound.stop(&mut self.weapon_sound);
            }
        }
    }

    // --- OnHandleMovement() ---

    fn on_handle_movement(&mut self, level: &mut Level, time_mult: f32, area_weapon_allowed: bool, can_jump_prev: bool) {
        let idx = self.player_index;
        if level.prefs.toggle_run {
            if level.action_hit(idx, action::RUN) {
                self.is_run_pressed = !self.is_run_pressed;
            }
        } else {
            self.is_run_pressed = level.action_pressed(idx, action::RUN);
        }
        if self.base.health <= 0 {
            return;
        }
        self.handle_horizontal_movement(level, time_mult);
        if self.hit_floor_time > 0.0 {
            self.hit_floor_time -= time_mult;
        }
        if !self.controllable || !self.controllable_external || self.current_special_move == SpecialMove::Buttstomp {
            // the weapons stop while the player is not controllable
            if self.current_weapon != 9 || self.fire_frames_left <= 0.0 {
                level.sound.stop(&mut self.weapon_sound);
            }
            return;
        }
        if self.in_water || self.active_modifier != Modifier::None {
            self.handle_water_and_modifier_movement(level, time_mult);
        } else {
            self.handle_lookup_and_crouch(level, time_mult, can_jump_prev);
            self.handle_jump(level, time_mult);
        }
        self.handle_weapon_fire(level, area_weapon_allowed);
    }

    fn handle_horizontal_movement(&mut self, level: &mut Level, time_mult: f32) {
        self.update_dash_state(level, time_mult);
        let reforged = level.is_reforged;
        if self.keep_running_time <= 0.0 {
            if self.rf_blast_left > 0.0 {
                return;
            }
            let can_walk = self.controllable
                && self.controllable_external
                && !self.is_lifting
                && self.suspend_type != SuspendType::SwingingVine
                && (self.player_type != pt::FROG || !level.action_pressed(self.player_index, action::FIRE));
            let movement = level.movement(self.player_index).x;
            let velocity = movement.abs();
            if self.current_special_move == SpecialMove::Buttstomp {
                if reforged {
                    self.base.speed.x = 0.2 * movement;
                    if self.is_run_pressed {
                        self.base.speed.x *= 2.6;
                    }
                } else if velocity > 0.4 {
                    self.base.speed.x = LEGACY_BUTTSTOMP_DRIFT_SPEED * if movement < 0.0 { -1.0 } else { 1.0 };
                    if self.is_run_pressed {
                        self.base.speed.x *= 2.0;
                    }
                } else {
                    self.base.speed.x = 0.0;
                }
            } else if can_walk && velocity > 0.4 {
                let s = self.anim() & !(st::LOOKUP | st::CROUCH);
                self.set_anim(level, s);
                let was_facing_left = self.facing_left();
                let is_facing_left = if self.dizzy_time > 0.0 { movement > 0.0 } else { movement < 0.0 };
                if is_facing_left != was_facing_left {
                    self.set_facing_left(is_facing_left);
                    self.push_frames_left = 0.0;
                    if self.active_modifier == Modifier::Airboard {
                        self.airboard_turn_sound = self.player_sfx(level, "AirboardTurnStart", 2.0, 0.8);
                    }
                }
                self.is_actively_pushing = true;
                self.was_actively_pushing = true;
                let acceleration = if reforged {
                    ACCELERATION
                } else if self.is_dash_active() {
                    LEGACY_DASH_ACCEL
                } else {
                    LEGACY_WALK_ACCEL
                };
                let dir = if is_facing_left { -1.0 } else { 1.0 };
                let sx = self.base.speed.x;
                if self.dizzy_time > 0.0 || self.player_type == pt::FROG {
                    self.base.speed.x = clamp(sx + acceleration * time_mult * dir, -MAX_DIZZY_SPEED * velocity, MAX_DIZZY_SPEED * velocity);
                } else if self.in_shallow_water != -1 && reforged && self.player_type != pt::LORI {
                    self.base.speed.x =
                        clamp(sx + acceleration * time_mult * dir, -MAX_SHALLOW_WATER_SPEED * velocity, MAX_SHALLOW_WATER_SPEED * velocity);
                } else if self.suspend_type == SuspendType::None && !self.in_water && (if reforged { self.is_run_pressed } else { self.is_dash_active() }) {
                    let max = if reforged { MAX_DASHING_SPEED } else { LEGACY_DASH_SPEED };
                    self.base.speed.x = clamp(sx + acceleration * time_mult * dir, -max * velocity, max * velocity);
                } else if self.suspend_type == SuspendType::Vine {
                    if self.was_fire_pressed {
                        self.base.speed.x = 0.0;
                    } else {
                        let mut max = if reforged { MAX_VINE_SPEED } else { LEGACY_VINE_SPEED };
                        if self.is_run_pressed {
                            max *= if reforged { 1.6 } else { 2.0 };
                        }
                        self.base.speed.x = clamp(sx + acceleration * time_mult * dir, -max * velocity, max * velocity);
                    }
                } else if self.suspend_type != SuspendType::Hook {
                    let max = if reforged { MAX_RUNNING_SPEED } else { LEGACY_WALK_SPEED };
                    self.base.speed.x = clamp(sx + acceleration * time_mult * dir, -max * velocity, max * velocity);
                }
                if self.can_jump() {
                    self.was_up_pressed = false;
                    self.was_down_pressed = false;
                }
            } else if self.in_tube_time <= 0.0 && self.current_special_move != SpecialMove::Sidekick {
                let abs_speed_x = self.base.speed.x.abs();
                let deceleration = if reforged {
                    DECELERATION
                } else {
                    let slide = self.slide_strength(level);
                    if slide >= 0 {
                        if self.is_dash_active() {
                            LEGACY_SLIDE_DASH_DECEL - slide as f32 * LEGACY_SLIDE_DASH_DECEL_STEP
                        } else {
                            LEGACY_SLIDE_WALK_DECEL - slide as f32 * LEGACY_SLIDE_WALK_DECEL_STEP
                        }
                    } else if self.is_dash_active() {
                        LEGACY_DASH_DECEL
                    } else {
                        LEGACY_WALK_DECEL
                    }
                };
                self.base.speed.x = cmax(abs_speed_x - deceleration * time_mult, 0.0) * if self.base.speed.x < 0.0 { -1.0 } else { 1.0 };
                if !reforged {
                    let acc_belt = self.acc_belt_strength(level);
                    if acc_belt != 0 {
                        let target = acc_belt as f32 * LEGACY_ACC_BELT_SPEED;
                        self.base.speed.x = clamp(self.base.speed.x + acc_belt as f32 * LEGACY_ACC_BELT_STEP * time_mult, cmin(target, 0.0), cmax(target, 0.0));
                    } else if self.was_on_acc_belt {
                        self.base.speed.x = clamp(self.base.speed.x, -LEGACY_WALK_SPEED, LEGACY_WALK_SPEED);
                    }
                    self.was_on_acc_belt = acc_belt != 0;
                }
                self.is_actively_pushing = false;
                let abs_speed_x = self.base.speed.x.abs();
                if abs_speed_x > 4.0 {
                    self.set_facing_left(self.base.speed.x < 0.0);
                } else if abs_speed_x < 0.001 {
                    self.was_actively_pushing = false;
                }
            }
        } else {
            self.keep_running_time -= time_mult;
            self.is_actively_pushing = true;
            self.was_actively_pushing = true;
            let abs_speed_x = self.base.speed.x.abs();
            if abs_speed_x > 1.0 {
                self.set_facing_left(self.base.speed.x < 0.0);
            } else if abs_speed_x < 1.0 {
                self.keep_running_time = 0.0;
            }
        }
    }

    fn handle_water_and_modifier_movement(&mut self, level: &mut Level, time_mult: f32) {
        let movement = level.movement(self.player_index).y;
        let velocity = movement.abs();
        if velocity > 0.3 {
            let (mult, max) = match self.active_modifier {
                Modifier::Airboard => (if movement > 0.0 { 1.0 } else { -0.2 }, MAX_RUNNING_SPEED),
                Modifier::LizardCopter => {
                    (if movement > 0.0 { 2.0 } else { -4.0 }, if movement > 0.0 { MAX_RUNNING_SPEED } else { 2.0 * MAX_RUNNING_SPEED })
                }
                _ => (if movement > 0.0 { 1.0 } else { -1.0 }, MAX_RUNNING_SPEED),
            };
            self.base.speed.y = clamp(self.base.speed.y + ACCELERATION * time_mult * mult, -max * velocity, max * velocity);
        } else {
            self.base.speed.y = cmax(self.base.speed.y.abs() - DECELERATION * time_mult, 0.0) * if self.base.speed.y < 0.0 { -1.0 } else { 1.0 };
        }
        if self.active_modifier == Modifier::LizardCopter && level.action_hit(self.player_index, action::JUMP) {
            // jumping off the copter; "Don't trigger buttstomp or copter ears when pressing down"
            self.set_modifier(level, Modifier::None);
            self.was_down_pressed = true;
            self.was_jump_pressed = true;
        }
    }

    fn handle_lookup_and_crouch(&mut self, level: &mut Level, _time_mult: f32, can_jump_prev: bool) {
        let idx = self.player_index;
        if level.action_pressed(idx, action::UP) {
            if !self.was_up_pressed
                && self.dizzy_time <= 0.0
                && ((can_jump_prev && self.can_jump()) || (self.suspend_type != SuspendType::None && self.suspend_type != SuspendType::SwingingVine))
                && !self.is_lifting
                && self.base.speed.x.abs() < f32::EPSILON
            {
                self.was_up_pressed = true;
                let s = st::LOOKUP | (self.anim() & st::HOOK);
                self.set_anim(level, s);
            }
        } else if self.was_up_pressed {
            self.was_up_pressed = false;
            let s = self.anim() & !st::LOOKUP;
            self.set_anim(level, s);
        }

        let down_action = if self.can_jump() { action::DOWN } else { action::BUTTSTOMP };
        if level.action_pressed(idx, down_action) {
            if self.suspend_type == SuspendType::SwingingVine {
                // the vine's own handling
            } else if self.suspend_type != SuspendType::None {
                let down_action = if self.can_jump() { action::DOWN } else { action::BUTTSTOMP };
                if level.prefs.continuous_jump || level.action_hit(idx, down_action) {
                    self.was_down_pressed = true;
                    let mut params = TileCollisionParams::default();
                    self.move_rel(level, 0.0, 4.0, true, &mut params);
                    self.suspend_type = SuspendType::None;
                    self.suspend_time = 12.0;
                    self.base.set(state::APPLY_GRAVITATION, true);
                }
            } else if self.dizzy_time <= 0.0 {
                if can_jump_prev && self.can_jump() {
                    if !self.is_lifting && self.base.speed.x.abs() < f32::EPSILON {
                        self.was_down_pressed = true;
                        let s = if self.fire_frames_left > 0.0 { st::CROUCH | st::SHOOT } else { st::CROUCH };
                        self.set_anim(level, s);
                    }
                } else if !self.can_jump() && !self.was_down_pressed && self.player_type != pt::FROG {
                    self.was_down_pressed = true;
                    let a = &mut self.base;
                    a.speed.x = 0.0;
                    a.speed.y = 0.0;
                    a.internal_force_y = 0.0;
                    a.external_force.y = 0.0;
                    a.set(state::APPLY_GRAVITATION, false);
                    self.set_anim(level, st::BUTTSTOMP);
                    self.set_player_transition(level, st::TRANSITION_BUTTSTOMP_START, true, false, SpecialMove::Buttstomp, Some(CB_BUTTSTOMP_START));
                }
            }
        } else if self.was_down_pressed {
            self.was_down_pressed = false;
            let s = self.anim() & !st::CROUCH;
            self.set_anim(level, s);
        }
    }

    fn handle_jump(&mut self, level: &mut Level, time_mult: f32) {
        let idx = self.player_index;
        if level.action_pressed(idx, action::JUMP) {
            if !self.was_jump_pressed {
                self.was_jump_pressed = true;
                if self.suspend_type == SuspendType::None && self.jump_time <= 0.0 {
                    if self.is_lifting && self.can_jump() && self.current_special_move == SpecialMove::None {
                        self.base.set(state::CAN_JUMP, false);
                        let s = self.anim() & !(st::LOOKUP | st::CROUCH);
                        self.set_anim(level, s);
                        self.player_sfx(level, "Jump", 1.0, 1.0);
                        self.carrying_object = None;
                        self.base.set(state::IS_SOLID_OBJECT | state::COLLIDE_WITH_SOLID_OBJECTS, false);
                        self.is_lifting = false;
                        self.controllable = false;
                        self.jump_time = 12.0;
                        self.base.speed.y = -3.0;
                        self.base.internal_force_y = -0.88;
                        // (stacked players: only with more than one)
                        self.set_trans(level, st::TRANSITION_LIFT_END, false, Some(CB_LIFT_END));
                    } else {
                        // Extended: in the fly-everywhere mode, a mid-air press starts unlimited flight - Spaz's
                        // double jump still goes first when it is taken, so the press after that one flies
                        let can_fly = self.can_start_fly_mode(level);
                        if can_fly && self.player_type != pt::SPAZ {
                            self.start_fly_mode(level);
                            return;
                        }
                        let could_double_jump = self.can_double_jump;
                        self.handle_special_jump(level, time_mult);
                        if can_fly && !(could_double_jump && !self.can_double_jump) {
                            self.start_fly_mode(level);
                            return;
                        }
                    }
                }
            }
            if self.suspend_type != SuspendType::None && (level.prefs.continuous_jump || level.action_hit(idx, action::JUMP)) {
                if self.suspend_type == SuspendType::SwingingVine {
                    self.cancel_carrying_object(None);
                    self.spring_cooldown = 30.0;
                } else {
                    let mut params = TileCollisionParams::default();
                    self.move_rel(level, 0.0, -4.0, true, &mut params);
                }
                self.base.set(state::CAN_JUMP, true);
                self.can_double_jump = true;
            }
            if !self.can_jump() {
                if self.copter_frames_left > 0.0 {
                    self.set_copter_flight(70.0, self.fly_cheat_active);
                }
            } else if self.current_special_move == SpecialMove::None
                && self.jump_time <= 0.0
                && !level.action_pressed(idx, action::DOWN)
                && (level.prefs.continuous_jump || level.action_hit(idx, action::JUMP))
            {
                self.base.set(state::CAN_JUMP, false);
                self.is_freefall = false;
                let s = self.anim() & (!st::LOOKUP & !st::CROUCH);
                self.set_anim(level, s);
                self.player_sfx(level, "Jump", 1.0, 1.0);
                self.jump_time = 10.0;
                self.carrying_object = None;
                self.base.set(state::APPLY_GRAVITATION, true);
                self.base.set(state::IS_SOLID_OBJECT, false);
                if level.is_reforged {
                    self.base.speed.y = -3.6 - cmax(0.0, (self.base.speed.x.abs() - 4.0) * 0.3);
                    self.base.internal_force_y = -1.02 - 0.07 * (1.0 - time_mult);
                    if self.player_type == pt::LORI {
                        self.base.speed.y *= 1.3;
                    }
                    if self.jump_strength != -10.0 {
                        self.base.speed.y *= self.jump_strength / -10.0;
                    }
                } else {
                    self.base.speed.y = self.jump_strength * LEGACY_FRAME_RATE_SCALE - self.base.speed.x.abs() * LEGACY_SPEED_JUMP_SCALE;
                    self.jump_released = false;
                    self.float_up_rise = false;
                }
            }
        } else if self.was_jump_pressed {
            self.was_jump_pressed = false;
            if self.base.internal_force_y < 0.0 {
                self.base.internal_force_y = 0.0;
            }
            if !self.is_spring {
                self.jump_released = true;
            }
            self.double_jump_window_left = LEGACY_DOUBLE_JUMP_WINDOW_TIME;
        }
    }

    /// `LevelHandler::SetAmbientLight(this, value)` with the player's own record of it
    /// `MpLevelHandler::SetAmbientLight()` on a server: a change goes to the owning client
    pub fn set_ambient_light(&mut self, level: &mut Level, value: f32) {
        let changed = self.current_ambient_light != value;
        self.current_ambient_light = value;
        level.set_ambient_light(self.player_index, value);
        if changed {
            self.notify_server(crate::level::server::PlayerEvent::AmbientLight { value, apply_now: true, as_checkpoint: false });
        }
    }

    /// Extended: `ApplySpawnProtection()`: JJ2's spawn protection (the spawn-protection game mode, always in JJ2+
    /// mode), blinking for this many of JJ2's ticks: 210 at the level's start, 350 after a respawn
    pub fn apply_spawn_protection(&mut self, level: &Level, ticks: i32) {
        if level.has_mode(crate::level::game_mode::SPAWN_PROTECTION) {
            self.set_invulnerability(ticks as f32 * 60.0 / 70.0, InvulnerableType::Blinking);
        }
    }

    /// Extended: `CanDeflect()`: whether a projectile touched now is knocked back (the deflect-projectiles mode)
    pub fn can_deflect(&self) -> bool {
        self.current_special_move != SpecialMove::None || self.sugar_rush_left > 0.0
    }

    /// Extended: `CanStartFlyMode()`
    fn can_start_fly_mode(&self, level: &Level) -> bool {
        level.has_mode(crate::level::game_mode::FLY_EVERYWHERE)
            && !self.can_jump()
            && !self.in_water
            && self.active_modifier == Modifier::None
            && self.player_type != pt::FROG
            && self.controllable
            && self.current_special_move == SpecialMove::None
            && self.suspend_type == SuspendType::None
            && !self.is_attached_to_pole
            && !self.is_lifting
    }

    /// Extended: `StartFlyMode()`: the fly cheat's copter - unlimited, and not knocked out by damage
    fn start_fly_mode(&mut self, level: &mut Level) {
        self.fly_cheat_active = true;
        self.set_modifier(level, Modifier::Copter);
        self.fly_mode_active = true;
    }

    fn handle_special_jump(&mut self, level: &mut Level, time_mult: f32) {
        let reforged = level.is_reforged;
        match self.player_type {
            pt::JAZZ | pt::LORI => {
                if self.anim() & st::CROUCH == st::CROUCH {
                    self.controllable = false;
                    if self.player_type == pt::JAZZ {
                        self.set_anim(level, st::UPPERCUT);
                        self.set_player_transition(level, st::TRANSITION_UPPERCUT_A, true, true, SpecialMove::Uppercut, Some(CB_JAZZ_UPPERCUT));
                    } else {
                        self.controllable_timeout = 40.0;
                        self.set_anim(level, st::UPPERCUT);
                        self.set_player_transition(level, st::TRANSITION_UPPERCUT_A, true, false, SpecialMove::Sidekick, Some(CB_LORI_SIDEKICK));
                    }
                } else if self.base.speed.y > 0.01 && !self.can_jump() && self.anim() & (st::FALL | st::COPTER) != st::IDLE {
                    self.base.set(state::APPLY_GRAVITATION, false);
                    self.base.speed.y = if reforged { 1.5 } else { LEGACY_COPTER_DESCENT_SPEED };
                    self.base.external_force.y = 0.0;
                    if self.anim() & st::COPTER != st::COPTER {
                        self.set_anim(level, st::COPTER);
                    }
                    self.set_copter_flight(70.0, false);
                    if self.copter_sound.is_none() {
                        self.copter_sound = self.sfx(level, "Copter", 0.6, 1.5);
                        level.sound.send(|id| SoundCmd::Looping(id, true), self.copter_sound);
                    }
                }
            }
            pt::SPAZ => {
                if self.anim() & st::CROUCH == st::CROUCH {
                    self.controllable = false;
                    self.controllable_timeout = if reforged { 60.0 } else { 120.0 };
                    self.set_anim(level, st::UPPERCUT);
                    self.set_player_transition(level, st::TRANSITION_UPPERCUT_A, true, false, SpecialMove::Sidekick, Some(CB_SPAZ_SIDEKICK));
                    self.player_sfx(level, "Sidekick", 1.0, 1.0);
                } else {
                    let in_window = reforged || (!self.is_spring && self.frame_start_speed_y > 0.0 && self.double_jump_window_left > 0.0);
                    if !self.can_jump() && self.can_double_jump && in_window {
                        self.can_double_jump = false;
                        self.is_freefall = false;
                        if reforged {
                            self.base.internal_force_y = -1.15 - 0.1 * (1.0 - time_mult);
                            self.base.speed.y = -0.6 - cmax(0.0, (self.base.speed.x.abs() - 4.0) * 0.3);
                            self.base.speed.x = clamp(self.base.speed.x * 0.4, -1.0, 1.0);
                        } else {
                            self.base.speed.y = -LEGACY_DOUBLE_JUMP_SPEED;
                            self.base.speed.x = 0.0;
                            self.base.internal_force_y = 0.0;
                            self.jump_released = false;
                            self.float_up_rise = false;
                        }
                        self.player_sfx(level, "DoubleJump", 1.0, 1.0);
                        self.set_trans(level, st::SPRING, false, None);
                    }
                }
            }
            _ => {}
        }
    }

    /// `_currentAnimation->LoopMode == AnimationLoopMode::Once`
    fn current_anim_once(&self) -> bool {
        let a = &self.base;
        a.metadata.as_ref().unwrap().animations[a.current_animation.expect("an animation")].once
    }

    /// `GetFirePointAndAngle()`: the shot's position, the gunspot and the angle
    pub(crate) fn fire_point_and_angle(&mut self, level: &mut Level) -> ((i32, i32, i32), Vec2, f32) {
        if matches!(self.transition(), Some(st::SPRING | st::TRANSITION_SHOOT_TO_IDLE)) {
            anim::force_cancel_transition(self, level);
        }
        let s = self.anim() | st::SHOOT;
        self.set_anim(level, s);
        let p = self.base.pos;
        let mut initial = (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2);
        let mut gun = p;
        let a = &self.base;
        let res = &a.metadata.as_ref().unwrap().animations[a.current_animation.expect("an animation")];
        let g = res.base.as_ref().expect("a sprite");
        let left = a.has(state::IS_FACING_LEFT);
        let angle;
        if self.in_water {
            angle = a.renderer.rotation;
            let size = g.frame_dimensions.0 / 2;
            let sign = if left { -1.0 } else { 1.0 };
            gun.x += (angle.cos() * size as f32) * sign;
            gun.y += (angle.sin() * size as f32) * sign - g.hotspot.1.wrapping_sub(g.gunspot.1) as f32;
        } else {
            // a sprite without a gunspot holds i32::MAX there (Spaz's buttstomp): the shot starts ~2^31 away,
            // and the C++ integer arithmetic wraps
            gun.x += g.hotspot.0.wrapping_sub(g.gunspot.0).wrapping_mul(if left { 1 } else { -1 }) as f32;
            gun.y -= g.hotspot.1.wrapping_sub(g.gunspot.1) as f32;
            if res.state & st::LOOKUP == st::LOOKUP {
                initial.0 = super::x86_i32(gun.x);
                const PI: f32 = std::f32::consts::PI;
                angle = if left { PI / 2.0 } else { PI + PI / 2.0 };
            } else {
                initial.1 = super::x86_i32(gun.y);
                angle = 0.0;
            }
        }
        (initial, gun, angle)
    }

    /// `LevelScriptLoader::FirePlayerBullet()`, JJ2+'s `jjPLAYER::fireBullet()`: one bullet of the gun (0 = the
    /// current one), measured in JJ2+ 6.6d: the blaster costs nothing, other guns one shot, and with none left
    /// nothing is fired unless `require_ammo` is false. `direction` is DIRECTION::RIGHT 0 / LEFT 1 / UP 2 /
    /// CURRENT 4; an angle is in radians from straight up, clockwise. Resurrection's own shot of the gun flies
    /// (no TNT: it isn't a bullet here)
    pub fn script_fire_bullet(&mut self, level: &mut Level, gun: u8, deplete_ammo: bool, require_ammo: bool, direction: u32, angle: Option<f32>) -> Option<(crate::level::ActorId, bool)> {
        const PI: f32 = std::f32::consts::PI;
        if gun > 9 {
            return None;
        }
        let w = if gun == 0 { self.current_weapon } else { gun as usize - 1 };
        if w == 6 || w >= 9 {
            return None;
        }
        let free = w == 0 || self.weapon_ammo[w] == u32::MAX;
        if require_ammo && !free && self.weapon_ammo[w] < 256 {
            return None;
        }
        let mut left = self.base.has(state::IS_FACING_LEFT);
        let mut shot_angle = 0.0f32;
        let mut up = false;
        if let Some(a) = angle {
            // JJ2's (sin a, -cos a) as Resurrection's facing and angle (down is positive)
            left = a.sin() < 0.0;
            shot_angle = if left { a + PI / 2.0 } else { a - PI / 2.0 };
        } else if direction == 0 {
            left = false;
        } else if direction == 1 {
            left = true;
        } else if direction == 2 {
            shot_angle = if left { PI / 2.0 } else { PI + PI / 2.0 };
            up = true;
        }
        // the gun spot of the sprite, as fire_point_and_angle() takes it (without changing the animation)
        let p = self.base.pos;
        let mut initial = (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2);
        let mut gun_pos = p;
        let a = &self.base;
        if let Some(g) = a.current_animation.and_then(|c| a.metadata.as_ref()?.animations.get(c)?.base.as_ref()) {
            gun_pos.x += g.hotspot.0.wrapping_sub(g.gunspot.0).wrapping_mul(if left { 1 } else { -1 }) as f32;
            gun_pos.y -= g.hotspot.1.wrapping_sub(g.gunspot.1) as f32;
        }
        if up {
            initial.0 = super::x86_i32(gun_pos.x);
        } else {
            initial.1 = super::x86_i32(gun_pos.y);
        }
        let id = super::weapons::fire_shot(level, w as u8, self.base.id, initial, self.weapon_upgrades[w], gun_pos, self.base.speed, shot_angle, left);
        if deplete_ammo && !free {
            let ammo = &mut self.weapon_ammo[w];
            *ammo -= 256.min(*ammo);
        }
        Some((id, left))
    }

    /// `FireCurrentWeapon(weaponType)`: whether the weapon is in use
    /// `RemotePlayerOnServer::FireCurrentWeapon()`
    fn fire_current_weapon(&mut self, level: &mut Level, weapon: usize) -> bool {
        let prev = self.weapon_ammo.get(weapon).copied();
        let r = self.fire_current_weapon_player(level, weapon);
        if self.online.is_some() && prev != self.weapon_ammo.get(weapon).copied() {
            self.notify_server(crate::level::server::PlayerEvent::Ammo(weapon));
        }
        r
    }

    fn fire_current_weapon_player(&mut self, level: &mut Level, weapon: usize) -> bool {
        const TNT: usize = 6;
        if self.weapon_cooldown > 0.0 {
            return weapon != TNT;
        }
        if self.is_jj1() && weapon == self.current_weapon {
            return self.fire_jj1(level, weapon);
        }
        let ammo_decrease: u32;
        match weapon {
            0 => {
                // the blaster fires the shield's own shot (by `_activeShield`; the laser shield has none)
                use super::weapons::{SHIELD_FIRE, SHIELD_LIGHTNING, SHIELD_SHOTS, SHIELD_WATER};
                match self.active_shield {
                    SHIELD_FIRE => {
                        if self.in_water {
                            return false;
                        }
                        self.fire_weapon_as(level, SHIELD_SHOTS + SHIELD_FIRE, 0, 10.0, 0.0, true);
                    }
                    SHIELD_WATER => self.fire_weapon_as(level, SHIELD_SHOTS + SHIELD_WATER, 0, 8.0, 0.0, false),
                    SHIELD_LIGHTNING => self.fire_weapon_as(level, SHIELD_SHOTS + SHIELD_LIGHTNING, 0, 10.0, 0.0, false),
                    _ => {
                        self.fire_weapon(level, 0, 30.0, 2.76, true);
                        self.player_sfx(level, "WeaponBlaster", 1.0, 1.0);
                    }
                }
                ammo_decrease = 0;
            }
            1 => {
                self.fire_weapon(level, 1, 30.0, 2.76, true);
                ammo_decrease = 256;
            }
            2 => {
                self.fire_weapon(level, 2, 30.0, 2.76, false);
                ammo_decrease = 256;
            }
            3 => {
                self.fire_weapon(level, 3, 120.0, 0.0, true);
                ammo_decrease = 256;
            }
            4 => {
                self.fire_weapon_rf(level);
                ammo_decrease = 256;
            }
            5 => {
                if self.in_water {
                    return false;
                }
                self.fire_weapon(level, 5, 6.0, 0.0, false);
                if self.weapon_sound.is_none() {
                    self.weapon_sound = self.sfx(level, "WeaponToaster", 0.6, 1.0);
                    level.sound.send(|id| SoundCmd::Looping(id, true), self.weapon_sound);
                }
                ammo_decrease = 50;
            }
            TNT => {
                // FireWeaponTNT() (the rumble is input feedback only)
                let (id, p) = (self.base.id, self.base.pos);
                super::weapons::place_tnt(level, id, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2));
                self.weapon_cooldown = 60.0;
                ammo_decrease = 256;
            }
            7 => {
                // FireWeaponPepper()
                let (initial, gun, angle) = self.fire_point_and_angle(level);
                let (id, speed, left) = (self.base.id, self.base.speed, self.base.has(state::IS_FACING_LEFT));
                super::weapons::fire_pepper(level, id, initial, self.weapon_upgrades[7], gun, speed, angle, left);
                let fast_fire = (self.weapon_upgrades[0] >> 1) as i32;
                self.weapon_cooldown = 30.0 - fast_fire as f32 * 2.76;
                self.emit_weapon_flare(level);
                ammo_decrease = 256;
            }
            8 => {
                self.fire_weapon(level, 8, 30.0, 2.76, true);
                ammo_decrease = 256;
            }
            9 => {
                // FireWeaponThunderbolt()
                if self.is_actively_pushing || self.in_water || self.is_attached_to_pole {
                    return false;
                }
                let (initial, gun, angle) = self.fire_point_and_angle(level);
                let (id, left) = (self.base.id, self.base.has(state::IS_FACING_LEFT));
                super::weapons::fire_thunderbolt(level, id, initial, self.weapon_upgrades[9], gun, angle, left, self.was_up_pressed, self.fire_frames_left);
                // the blaster's whole upgrade byte, as written
                self.weapon_cooldown = 12.0 - self.weapon_upgrades[0] as f32 * 0.1;
                if !self.in_water && self.anim() & st::LOOKUP != st::LOOKUP {
                    self.base.external_force.x += if left { 2.0 } else { -2.0 };
                }
                if self.weapon_sound.is_none() {
                    self.sfx(level, "WeaponThunderboltStart", 0.5, 1.0);
                    self.weapon_sound = self.sfx(level, "WeaponThunderbolt", 1.0, 1.0);
                    if self.weapon_sound.is_some() {
                        level.sound.send(|id| SoundCmd::Looping(id, true), self.weapon_sound);
                        // (setLowPass(): the SDL mixer has none)
                        let pitch = level.sound.random_float(1.05, 1.2);
                        level.sound.send(|id| SoundCmd::Pitch(id, pitch), self.weapon_sound);
                    }
                }
                ammo_decrease = if self.weapon_upgrades[9] & 0x1 != 0 { 40 } else { 80 };
            }
            _ => unimplemented!("firing weapon {weapon}"),
        }
        // Extended: online, the shot goes to the others (`crate::level::NetShot`)
        if crate::level::multiplayer_spawns() {
            let (p, left) = (self.base.pos, self.base.has(state::IS_FACING_LEFT));
            level.net_shots.push(crate::level::NetShot { weapon: weapon as u8, upgraded: self.weapon_upgrades[weapon] & 1 != 0, x: p.x as i32, y: p.y as i32, facing_left: left });
        }
        let ammo = &mut self.weapon_ammo[weapon];
        *ammo -= ammo_decrease.min(*ammo);
        if *ammo == 0 {
            // no ammo: the upgrade goes, and the next weapon with ammo comes
            self.weapon_upgrades[weapon] &= !0x01;
            self.switch_to_next_weapon(level);
            self.player_sfx(level, "ChangeWeapon", 1.0, 1.0);
            self.weapon_cooldown = 20.0;
        }
        weapon != TNT
    }

    /// Extended: the current weapon is its JJ1 version (JJ1's bullets and ammo rules)
    pub fn is_jj1(&self) -> bool {
        crate::level::jj1_weapons() && self.jj1_slot == Some(self.current_weapon) && JJ1_ORDER.contains(&self.current_weapon)
    }

    /// Extended: the switcher's slots in order: each weapon, then its JJ1 version when there is one
    fn weapon_slots() -> Vec<(usize, bool)> {
        let jj1 = crate::level::jj1_weapons();
        (0..10).flat_map(|w| std::iter::once((w, false)).chain((jj1 && JJ1_ORDER.contains(&w)).then_some((w, true)))).collect()
    }

    /// Extended: picks weapon `w`, its JJ1 version when `jj1`
    fn set_weapon_slot(&mut self, w: usize, jj1: bool) {
        self.current_weapon = w;
        self.jj1_slot = jj1.then_some(w);
        self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::USER));
    }

    /// Extended: JJ1 fires once a press (seg5:79A1, 3652h), again while held only with rapid fire, every
    /// 15 frames (E416h)
    fn jj1_fire_waits(&self, level: &Level) -> bool {
        if !self.is_jj1() {
            return false;
        }
        let rapid = self.weapon_upgrades[0] >> 1 > 0;
        !rapid && !level.action_hit(self.player_index, action::FIRE)
    }

    /// Extended: a shot under JJ1's ammo rules (`crate::actors::jj1shot`): a round a shot (the blaster none);
    /// an empty weapon goes to the best one with ammo, else the blaster (seg5:79A1)
    fn fire_jj1(&mut self, level: &mut Level, weapon: usize) -> bool {
        if weapon == 6 {
            return self.fire_jj1_tnt(level);
        }
        let Some(kind) = JJ1_ORDER.iter().position(|&k| k == weapon).filter(|&k| k < 4) else { return false };
        let (initial, _gun, _angle) = self.fire_point_and_angle(level);
        let (id, left) = (self.base.id, self.base.has(state::IS_FACING_LEFT));
        // the launcher drifts with the player (record mode 4), the others go their own speed
        let drift = if kind == 3 { self.base.speed.x } else { 0.0 };
        super::jj1shot::fire(level, id, initial, kind as u8, left, drift);
        self.player_sfx(level, "WeaponBlaster", 1.0, 1.0);
        self.emit_weapon_flare(level);
        self.weapon_cooldown = 15.0;
        if weapon != 0 {
            let ammo = &mut self.weapon_ammo[weapon];
            if *ammo != u32::MAX {
                *ammo -= 256u32.min(*ammo);
            }
            if *ammo == 0 {
                // JJ1 version to JJ1 version, as JJ1 falls back
                let best = [1usize, 4, 5].into_iter().find(|&k| self.weapon_ammo[k] > 0).unwrap_or(0);
                self.set_weapon_slot(best, true);
                self.player_sfx(level, "ChangeWeapon", 1.0, 1.0);
            }
        }
        true
    }

    /// Extended: JJ1's TNT: every enemy in view goes up at once (a boss takes 10), a TNT a press
    fn fire_jj1_tnt(&mut self, level: &mut Level) -> bool {
        let (pos, me) = (self.base.pos, self.base.id);
        let (hw, hh) = (level.view_size.0 as f32 * 0.5 + 16.0, level.view_size.1 as f32 * 0.5 + 16.0);
        for id in level.actors.clone() {
            if id == me {
                continue;
            }
            let Some(mut a) = level.take_actor(id) else { continue };
            let p = a.base().pos;
            if a.is_enemy() && a.base().health > 0 && (p.x - pos.x).abs() < hw && (p.y - pos.y).abs() < hh {
                let boss = level.active_boss == Some(id);
                Explosion::create(level, (p.x as i32, p.y as i32, a.base().renderer.layer as i32 + 2), ExplosionType::Large, 1.0);
                super::decrease_health(a.as_mut(), level, if boss { 10 } else { i32::MAX }, Some(self as &mut DynActor));
            }
            level.put_actor(id, a);
        }
        // TNT's own explosion, on the listener
        if level.sound.enabled {
            if let Some(m) = level.request_metadata("Weapon/TNT") {
                let known = m.sound_paths.contains_key("Explosion");
                let (set, water) = (crate::sound::SoundSet::Metadata(m.path.clone()), level.water_level);
                level.sound.play(set, known, "Explosion", Vec2::default(), true, 1.0, 1.0, water);
            }
        }
        self.weapon_cooldown = 30.0;
        let ammo = &mut self.weapon_ammo[6];
        if *ammo != u32::MAX {
            *ammo -= 256u32.min(*ammo);
        }
        if *ammo == 0 {
            let best = [1usize, 4, 5].into_iter().find(|&k| self.weapon_ammo[k] > 0).unwrap_or(0);
            self.set_weapon_slot(best, true);
        }
        true
    }

    /// `FireWeapon<T, weaponType>(cooldownBase, cooldownUpgrade, emitFlare)`
    fn fire_weapon(&mut self, level: &mut Level, weapon: usize, cooldown_base: f32, cooldown_upgrade: f32, emit_flare: bool) {
        self.fire_weapon_as(level, weapon as u8, weapon, cooldown_base, cooldown_upgrade, emit_flare);
    }

    /// `FireWeapon<T, weaponType>()` with the shot type apart from the weapon (whose upgrades it takes)
    fn fire_weapon_as(&mut self, level: &mut Level, shot_ty: u8, weapon: usize, cooldown_base: f32, cooldown_upgrade: f32, emit_flare: bool) {
        let (initial, gun, angle) = self.fire_point_and_angle(level);
        let (id, speed, left) = (self.base.id, self.base.speed, self.base.has(state::IS_FACING_LEFT));
        super::weapons::fire_shot(level, shot_ty, id, initial, self.weapon_upgrades[weapon], gun, speed, angle, left);
        let fast_fire = (self.weapon_upgrades[0] >> 1) as i32;
        self.weapon_cooldown = cooldown_base - fast_fire as f32 * cooldown_upgrade;
        if emit_flare {
            self.emit_weapon_flare(level);
        }
    }

    /// `FireWeaponRF()`: two shots, three when upgraded
    fn fire_weapon_rf(&mut self, level: &mut Level) {
        let (initial, gun, angle) = self.fire_point_and_angle(level);
        let (id, speed, left) = (self.base.id, self.base.speed, self.base.has(state::IS_FACING_LEFT));
        let up = self.weapon_upgrades[4];
        let angles: &[f32] = if up & 0x1 != 0 { &[angle - 0.3, angle, angle + 0.3] } else { &[angle - 0.26, angle + 0.26] };
        for &a in angles {
            super::weapons::fire_shot(level, 4, id, initial, up, gun, speed, a, left);
        }
        self.weapon_cooldown = 120.0;
        self.emit_weapon_flare(level);
    }

    /// `OnHandleSpectate(timeMult)`: a free camera moved by the controls, in the level bounds
    fn on_handle_spectate(&mut self, level: &mut Level, time_mult: f32) {
        use crate::level::action;
        const SPECTATE_SPEED: f32 = 8.0;
        let m = level.movement(self.player_index);
        let mut speed = Vec2::new(
            if m.x.abs() > 0.3 { m.x * SPECTATE_SPEED } else { 0.0 },
            if m.y.abs() > 0.3 { m.y * SPECTATE_SPEED } else { 0.0 },
        );
        if level.action_pressed(self.player_index, action::RUN) {
            speed = Vec2::new(speed.x * 2.0, speed.y * 2.0);
        } else if level.action_pressed(self.player_index, action::JUMP) {
            speed = Vec2::new(speed.x * 0.5, speed.y * 0.5);
        }
        // (max/min: f32::clamp would panic on inverted bounds)
        let (bx, by, bw, bh) = level.level_bounds;
        self.base.pos.x = (self.base.pos.x + speed.x * time_mult).max(bx as f32).min((bx + bw) as f32);
        self.base.pos.y = (self.base.pos.y + speed.y * time_mult).max(by as f32).min((by + bh) as f32);
    }

    /// `SwitchToNextWeapon()`: the next weapon with ammo
    pub fn switch_to_next_weapon(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.weapon_sound);
        let mut w = (self.current_weapon + 1) % 10;
        let mut i = 0;
        while i < 10 && self.weapon_ammo[w] == 0 {
            w = (w + 1) % 10;
            i += 1;
        }
        // Extended: with the JJ1 versions, each weapon's comes right after it
        if crate::level::jj1_weapons() {
            let slots = Self::weapon_slots();
            let cur = (self.current_weapon, self.is_jj1());
            let at = slots.iter().position(|&s| s == cur).unwrap_or(0);
            let next = (1..=slots.len()).map(|i| slots[(at + i) % slots.len()]).find(|s| self.weapon_ammo[s.0] > 0).unwrap_or((0, false));
            level.sound.stop(&mut self.weapon_sound);
            self.set_weapon_slot(next.0, next.1);
            self.weapon_cooldown = 1.0;
            return;
        }
        // SetCurrentWeapon(w, User)
        self.current_weapon = w;
        self.notify_server(crate::level::server::PlayerEvent::WeaponChanged(weapon_reason::USER));
        self.weapon_cooldown = 1.0;
    }

    /// `SwitchToWeaponByIndex()`: a weapon with no ammo only plays the sound
    /// (Extended: index + 10 is the weapon's JJ1 version, `is_jj1()`)
    pub fn switch_to_weapon_by_index(&mut self, level: &mut Level, index: usize) {
        let (index, jj1) = match index.checked_sub(10) {
            Some(w) if crate::level::jj1_weapons() && JJ1_ORDER.contains(&w) => (w, true),
            _ => (index, false),
        };
        if index >= 10 || self.weapon_ammo[index] == 0 {
            self.player_sfx(level, "ChangeWeapon", 1.0, 1.0);
            return;
        }
        level.sound.stop(&mut self.weapon_sound);
        // SetCurrentWeapon(index, User)
        self.set_weapon_slot(index, jj1);
        self.weapon_cooldown = 1.0;
    }

    /// `ApplyBlastKnockback(pushLeft, distanceSqr)`: an RF blast throws the player; false when too far
    pub fn apply_blast_knockback(&mut self, reforged: bool, push_left: bool, distance_sqr: f32) -> bool {
        let sign = if push_left { -1.0 } else { 1.0 };
        if reforged {
            self.base.external_force.x += 4.0 * sign;
            self.base.external_force.y += 0.0;
        } else {
            const REACH: f32 = 40.0;
            if distance_sqr > REACH * REACH {
                return false;
            }
            self.base.speed.x = 8.0 * LEGACY_FRAME_RATE_SCALE * sign;
            self.rf_blast_left = 30.0 / LEGACY_FRAME_RATE_SCALE;
            if !self.base.has(state::CAN_JUMP) {
                self.base.speed.y = -(12.0 * LEGACY_FRAME_RATE_SCALE);
                self.base.internal_force_y = 0.0;
                self.jump_released = true;
                self.float_up_rise = false;
            }
        }
        true
    }

    /// `ApplyScriptBlast(speedX)` (Extended: `jjOBJ::blast()`): the RF blast's throw at the given strength (JJ2's units)
    /// without its reach
    pub fn apply_script_blast(&mut self, reforged: bool, speed_x: f32) {
        if reforged {
            // (as the RF blast's 8 is 4 there)
            self.base.external_force.x += speed_x * 0.5;
            self.base.external_force.y += 0.0;
        } else {
            self.base.speed.x = speed_x * LEGACY_FRAME_RATE_SCALE;
            self.rf_blast_left = 30.0 / LEGACY_FRAME_RATE_SCALE;
            if !self.base.has(state::CAN_JUMP) {
                self.base.speed.y = -(12.0 * LEGACY_FRAME_RATE_SCALE);
                self.base.internal_force_y = 0.0;
                self.jump_released = true;
                self.float_up_rise = false;
            }
        }
    }

    /// `EmitWeaponFlare()`: the flare's frame is a random number
    /// `RemotePlayerOnServer::EmitWeaponFlare()`
    fn emit_weapon_flare(&mut self, level: &mut Level) {
        self.emit_weapon_flare_player(level);
        self.notify_server(crate::level::server::PlayerEvent::WeaponFlare);
    }

    fn emit_weapon_flare_player(&mut self, level: &mut Level) {
        let _frame = level.rng.next_u32() & 0xFFFF;
        self.weapon_flare_time = 6.0;
    }

    fn handle_weapon_fire(&mut self, level: &mut Level, area_weapon_allowed: bool) {
        let mut weapon_in_use = false;
        if self.weapon_allowed && area_weapon_allowed && level.action_pressed(self.player_index, action::FIRE) {
            if !self.is_lifting && self.suspend_type != SuspendType::SwingingVine && !self.can_push_further {
                if self.player_type == pt::FROG {
                    let a = &self.base;
                    if a.current_transition.is_none()
                        && a.speed.x.abs() < 0.1
                        && a.speed.y.abs() < 0.1
                        && a.external_force.x.abs() < 0.1
                        && a.external_force.y.abs() < 0.1
                    {
                        self.player_sfx(level, "Tongue", 0.8, 1.0);
                        self.controllable = false;
                        self.controllable_timeout = 120.0;
                        let s = self.anim() | st::SHOOT;
                        self.set_trans(level, s, false, Some(CB_FROG_TONGUE));
                    }
                } else if self.weapon_ammo[self.current_weapon] != 0 && !self.jj1_fire_waits(level) {
                    self.was_fire_pressed = true;
                    // shooting comes before pushing when the object cannot move further
                    self.push_frames_left = 0.0;
                    let cooled_down = self.weapon_cooldown <= 0.0;
                    weapon_in_use = self.fire_current_weapon(level, self.current_weapon);
                    if weapon_in_use {
                        if matches!(self.transition(), Some(st::SPRING | st::TRANSITION_SHOOT_TO_IDLE)) {
                            anim::force_cancel_transition(self, level);
                        }
                        let s = self.anim() | st::SHOOT;
                        self.set_anim(level, s);
                        // rewind an animation played only once (the rumble is input feedback only)
                        if cooled_down && self.current_anim_once() {
                            self.base.renderer.anim_time = 0.0;
                        }
                        self.fire_frames_left = 20.0;
                    }
                }
            }
        } else if self.was_fire_pressed {
            self.was_fire_pressed = false;
            self.weapon_cooldown = 0.0;
        }
        if self.weapon_sound.is_some() {
            if weapon_in_use {
                level.sound.send(|id| SoundCmd::Position(id, self.base.pos), self.weapon_sound);
            } else {
                level.sound.stop(&mut self.weapon_sound);
                if self.current_weapon == 9 {
                    self.player_sfx(level, "WeaponThunderboltEnd", 0.8, 1.0);
                }
            }
        }
    }

    /// The transition callbacks; `world` is the level
    fn run_callback(&mut self, id: u32, world: &mut dyn World) {
        let reforged = Self::reforged(world);
        match id {
            CB_POLE_STAGE => self.next_pole_stage(world),
            CB_MORPH_END => {
                self.controllable = true;
                self.controllable_timeout = 0.0;
            }
            CB_FROG_PERISH => {
                let level = world.as_level().expect("a frog dying outside the level");
                self.on_perish_inner(level);
            }
            CB_DELAYED_SPAWN_END => {
                self.base.set(state::APPLY_GRAVITATION, true);
                self.controllable = true;
                // UpdateAnimation() was probably skipped this step (not controllable)
                let level = world.as_level().expect("a warp-in outside the level");
                self.update_animation(level, 0.0);
            }
            CB_DELAYED_SPAWN_FROZEN_END => {
                self.base.set(state::APPLY_GRAVITATION, true);
                self.set_anim(world, st::FREEFALL);
                self.freeze(100.0);
            }
            CB_LEVEL_EXIT_END => {
                // (_renderer.setDrawEnabled(false): drawing only)
                self.level_exiting = LevelExiting::Ready;
            }
            CB_BUTTSTOMP_START => {
                self.base.speed.y = if reforged { 9.0 } else { LEGACY_BUTTSTOMP_SPEED };
                self.base.set(state::APPLY_GRAVITATION, true);
                self.set_anim(world, st::BUTTSTOMP);
                if let Some(level) = world.as_level() {
                    self.sfx(level, "Buttstomp", 1.0, 0.8);
                    self.sfx(level, "Buttstomp2", 1.0, 1.0);
                }
            }
            CB_LIFT_END => {
                self.controllable = true;
                self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS, true);
            }
            CB_IDLE_TRANSITION_END | CB_LEDGE_END => {
                if id == CB_IDLE_TRANSITION_END {
                    self.in_idle_transition = false;
                } else {
                    self.in_ledge_transition = false;
                }
            }
            CB_DASH_TO_IDLE_END => {
                if self.in_idle_transition {
                    self.set_trans(world, st::TRANSITION_RUN_TO_IDLE, true, Some(CB_IDLE_TRANSITION_END));
                }
            }
            CB_BUTTSTOMP_END | CB_HURT_END => self.controllable = true,
            CB_DEATH_END => self.death_end(world.as_level().expect("a death outside the level")),
            CB_WARP_IN_END => self.do_warp_out(world),
            CB_WARP_OUT_END => {
                self.base.set(state::IS_INVULNERABLE, false);
                // gravity stays off under a modifier
                if self.active_modifier == Modifier::None {
                    self.base.set(state::APPLY_GRAVITATION, true);
                }
                if self.warp_flags & warp_flags::FREEZE != 0 {
                    // (single player never sets the flag)
                    self.freeze(100.0);
                } else {
                    self.controllable = true;
                    // UpdateAnimation() was probably skipped this step (not controllable)
                    let level = world.as_level().expect("a warp outside the level");
                    self.update_animation(level, 0.0);
                }
            }
            CB_LEDGE_CLIMB_END => {
                self.controllable = true;
                self.base.set(state::CAN_JUMP | state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS, true);
                self.push_frames_left = 0.0;
                self.fire_frames_left = 0.0;
                self.copter_frames_left = 0.0;
                self.hit_floor_time = 60.0;
                self.base.speed.y = 0.0;
                let mut params = TileCollisionParams::default();
                let dx = if self.facing_left() { -4.0 } else { 4.0 };
                self.move_rel(world, dx, 0.0, false, &mut params);
                let mut y = -1.0f32;
                while y > -24.0 {
                    if self.move_rel(world, 0.0, y, false, &mut params) {
                        break;
                    }
                    y -= 1.0;
                }
            }
            CB_JAZZ_UPPERCUT => {
                if reforged {
                    self.base.external_force.y = -1.4;
                    self.base.speed.y = -2.0;
                } else {
                    self.base.speed.y = -LEGACY_UPPERCUT_SPEED;
                    self.base.external_force.y = 0.0;
                    self.uppercut_time_left = LEGACY_UPPERCUT_TICKS;
                }
                self.base.set(state::CAN_JUMP, false);
                self.set_player_transition(world, st::TRANSITION_UPPERCUT_B, true, true, SpecialMove::Uppercut, None);
            }
            CB_SPAZ_SIDEKICK | CB_LORI_SIDEKICK => {
                let dir = if self.facing_left() { -1.0 } else { 1.0 };
                let spaz = id == CB_SPAZ_SIDEKICK;
                self.base.external_force.x = if spaz { 8.0 } else { 4.0 } * dir;
                self.base.speed.x = if spaz {
                    if reforged { 14.4 } else { LEGACY_SPAZ_SIDEKICK_SPEED }
                } else if reforged {
                    9.3
                } else {
                    LEGACY_LORI_SIDEKICK_SPEED
                } * dir;
                if !reforged {
                    self.sidekick_distance_left = if spaz { LEGACY_SPAZ_SIDEKICK_DISTANCE } else { LEGACY_LORI_SIDEKICK_DISTANCE };
                    self.sidekick_time = 0.0;
                }
                self.base.set(state::CAN_JUMP, false);
                self.base.set(state::APPLY_GRAVITATION, false);
                if spaz {
                    self.set_player_transition(world, st::TRANSITION_UPPERCUT_B, true, false, SpecialMove::Sidekick, None);
                }
            }
            CB_FROG_TONGUE => {
                self.controllable = true;
                self.controllable_timeout = 0.0;
            }
            _ => unreachable!("transition callback {id}"),
        }
    }
}

impl Actor for Player {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    /// `OnEmitRemotedLights()`: without the trail (a client-side preference)
    fn emit_remoted_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        let light = match &self.script_draw {
            Some(d) => (d.light_type, d.light),
            None => self.script_light,
        };
        let pos = self.base.pos;
        if light != (10, 13) {
            crate::script::object::emit_light(lights, light, pos, pos.x as u32 ^ (pos.y as u32) << 8);
            return;
        }
        lights.push(if self.sugar_rush_left > 0.0 {
            super::LightEmitter::new(pos, 1.0, 0.4, 60.0, 180.0)
        } else {
            super::LightEmitter::new(pos, 1.0, 0.0, 40.0, 110.0)
        });
    }
    /// `OnEmitLights()`: `OnEmitRemotedLights()`, then the trail
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        let pos = self.base.pos;
        // Extended: scripts can change the light (and onPlayerDraw() for this tick only), and leave the trail out
        let (light, trail) = match &self.script_draw {
            Some(d) => ((d.light_type, d.light), d.trail),
            None => (self.script_light, true),
        };
        let trail: &[super::LightEmitter] = if trail { &self.trail } else { &[] };
        if light != (10, 13) {
            crate::script::object::emit_light(lights, light, pos, pos.x as u32 ^ (pos.y as u32) << 8);
            lights.extend(trail.iter().copied());
            return;
        }
        lights.push(if self.sugar_rush_left > 0.0 {
            super::LightEmitter::new(pos, 1.0, 0.4, 60.0, 180.0)
        } else {
            super::LightEmitter::new(pos, 1.0, 0.0, 40.0, 110.0)
        });
        lights.extend(trail.iter().copied());
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    /// `OnActivatedAsync()`
    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.player_type_original = details.params[0];
        self.player_type = self.player_type_original;
        self.player_index = details.params[1] as usize;
        // the fur colour is 0 with the default settings: no indexed sprites to ask for
        self.base.metadata = level.request_metadata(character_traits(self.player_type).0);
        self.set_anim(level, st::FALL);
        self.weapon_ammo = [0; 10];
        self.weapon_ammo[0] = u32::MAX;
        self.inventory_checkpoint.weapon_ammo = [0; 10];
        self.inventory_checkpoint.weapon_upgrades = [0; 10];
        self.inventory_checkpoint.weapon_ammo[0] = u32::MAX;
        let a = &mut self.base;
        if self.player_type == pt::SPECTATE {
            // spectate mode: no collisions, no gravity, invisible, an empty hitbox
            a.set(state::PRESERVE_ON_ROLLBACK | state::EXCLUDE_SIMILAR, true);
            a.set(state::COLLIDE_WITH_TILESET_REDUCED | state::COLLIDE_WITH_SOLID_OBJECTS | state::IS_SOLID_OBJECT, false);
            a.health = 0;
            a.max_health = 0;
            a.aabb = Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
            a.aabb_inner = Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
            self.draw_enabled = false;
        } else {
            a.set(
                state::PRESERVE_ON_ROLLBACK
                    | state::COLLIDE_WITH_TILESET_REDUCED
                    | state::COLLIDE_WITH_SOLID_OBJECTS
                    | state::IS_SOLID_OBJECT
                    | state::EXCLUDE_SIMILAR,
                true,
            );
            a.health = 5;
            a.max_health = 5;
        }
        self.current_weapon = 0;
        self.checkpoint_pos = Vec2::new(details.pos.0 as f32, details.pos.1 as f32);
        self.trail_last_pos = self.checkpoint_pos;
        self.checkpoint_light = level.default_ambient_light;
        self.current_ambient_light = self.checkpoint_light;
        self.apply_spawn_protection(level, 210);
        true
    }

    fn on_tile_deactivated(&mut self, _level: &mut crate::level::Level) -> bool {
        false
    }

    /// `OnUpdateHitbox()`
    fn on_update_hitbox(&mut self) {
        if self.player_type == pt::SPECTATE {
            self.base.aabb_inner = Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
            return;
        }
        let p = self.base.pos;
        self.base.aabb_inner = if self.level_reforged {
            Aabb { l: p.x - 11.0, t: p.y + 8.0 - 18.0, r: p.x + 11.0, b: p.y + 8.0 + 12.0 }
        } else {
            Aabb { l: p.x - 10.0, t: p.y + 8.0 - 16.0, r: p.x + 10.0, b: p.y + 8.0 + 12.0 }
        };
    }

    /// `GetGravityModifier()`: Reforged keeps the level's gravity; the original's own rates otherwise (in water,
    /// an uppercut, the fall, the held rise, and the released rise, which eases off for its last pixel a tick)
    fn gravity_modifier(&self, world: &dyn World, base_gravity: f32, is_rising: bool) -> f32 {
        if world.is_reforged() {
            return base_gravity;
        }
        if self.base.pos.y >= world.water_level() {
            return LEGACY_WATER_GRAVITY;
        }
        if self.uppercut_time_left > 0.0 {
            return LEGACY_UPPERCUT_GRAVITY;
        }
        if !is_rising {
            return LEGACY_FALL_GRAVITY;
        }
        // Extended: leaving a float-up area, the rate follows the jump key as it is now (see the C++)
        if if self.float_up_rise { self.was_jump_pressed } else { !self.jump_released } {
            return LEGACY_RISE_GRAVITY;
        }
        if self.base.speed.y.abs() > LEGACY_RISE_BRAKE_EASE_SPEED {
            LEGACY_RISE_GRAVITY_RELEASED
        } else {
            LEGACY_RISE_GRAVITY_RELEASED_NEAR_APEX
        }
    }

    /// `OnUpdate()`
    /// `PlayerOnServer::CanCauseDamage()`: another player's TNT or seeker may go for this player
    fn can_cause_damage(&self, level: &Level, collider: &DynActor) -> bool {
        let Some(o) = self.online.as_ref() else { return false };
        if !o.can_take_damage || self.base.health <= 0 {
            return false;
        }
        let owner = match collider.as_any_ref().downcast_ref::<Player>() {
            Some(p) => Some(p),
            None => collider.shot_owner().and_then(|id| level.actor_ref(id)).and_then(|a| a.as_any_ref().downcast_ref::<Player>()),
        };
        match owner.and_then(|p| p.online.as_ref().map(|po| (p.base.id, po.team))) {
            Some((id, team)) => id != self.base.id && (level.friendly_fire || team != o.team),
            None => false,
        }
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.online.is_some() {
            // RemotePlayerOnServer::OnUpdate(): grounded on the player it stands on; the position is the client's
            self.update_player_stacking(level, time_mult, false);
        }
        self.on_server_update(time_mult);
        self.flush_pending_sfx(level);
        if self.player_type == pt::SPECTATE {
            self.on_handle_spectate(level, time_mult);
            return;
        }
        // delayed spawning
        if self.last_exit_type != 0 {
            self.controllable_timeout -= time_mult;
            if self.controllable_timeout > 0.0 {
                return;
            }
            let is_frozen = self.last_exit_type as u8 & crate::level::exit_type::FROZEN != 0;
            self.is_freefall = is_frozen || self.can_freefall(level);
            let t = if self.is_freefall { st::TRANSITION_WARP_OUT_FREEFALL } else { st::TRANSITION_WARP_OUT };
            let cb = if is_frozen { CB_DELAYED_SPAWN_FROZEN_END } else { CB_DELAYED_SPAWN_END };
            self.set_player_transition(level, t, false, true, SpecialMove::None, Some(cb));
            self.draw_enabled = true;
            let gain = 1.0 / level.players.len().max(1) as f32;
            self.player_sfx(level, "WarpOut", gain, 1.0);
            self.last_exit_type = 0;
        }
        if level.can_players_collide() {
            unimplemented!("player stacking (CanPlayersCollide)");
        }
        let can_jump_prev = self.can_jump();
        self.frame_start_speed_y = self.base.speed.y;
        self.on_update_physics(level, time_mult);
        self.update_animation(level, time_mult);
        self.check_suspend_state(level, time_mult);
        self.check_end_of_special_moves(level, time_mult);
        self.on_handle_water(level);
        let (area_weapon_allowed, area_water_block) = self.on_handle_area_events(level, time_mult);
        if area_water_block != -1 {
            if self.in_shallow_water == -1 {
                self.on_water_splash(level, self.base.pos.x, area_water_block as f32, true);
            }
            self.in_shallow_water = area_water_block;
        } else if self.in_shallow_water != -1 {
            self.on_water_splash(level, self.base.pos.x, self.in_shallow_water as f32, false);
            self.in_shallow_water = -1;
        }
        self.on_update_timers(level, time_mult);
        self.on_handle_movement(level, time_mult, area_weapon_allowed, can_jump_prev);
        if self.airboard_turn_sound.is_some() && !level.sound.is_playing(self.airboard_turn_sound) {
            if self.active_modifier == Modifier::Airboard {
                self.player_sfx(level, "AirboardTurnEnd", 2.0, 0.8);
            }
            self.airboard_turn_sound = None;
        }

        if ((self.controllable && self.controllable_external) || !level.is_reforged) && self.player_type != pt::FROG {
            // (a gamepad's press opens the weapon wheel instead, which the HUD handles)
            if level.action_hit(self.player_index, action::CHANGE_WEAPON) {
                if !level.action_is_gamepad(self.player_index, action::CHANGE_WEAPON) || level.prefs.weapon_wheel == 0 {
                    self.switch_to_next_weapon(level);
                }
            } else {
                for i in 0..=(action::SWITCH_TO_THUNDERBOLT - action::SWITCH_TO_BLASTER) {
                    if level.action_hit(self.player_index, action::SWITCH_TO_BLASTER + i) {
                        // Extended: the weapon's key again picks its other version
                        let i = i as usize;
                        let other = crate::level::jj1_weapons() && i == self.current_weapon && JJ1_ORDER.contains(&i) && !self.is_jj1();
                        self.switch_to_weapon_by_index(level, if other { i + 10 } else { i });
                    }
                }
            }
        }
    }

    /// `OnHitFloor()`
    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("the player is in a level");
        self.jump_released = false;
        self.float_up_rise = false;
        // Extended: the fly-everywhere mode's flight ends on landing
        if self.fly_mode_active {
            self.fly_mode_active = false;
            if self.active_modifier == Modifier::Copter {
                self.set_modifier(level, Modifier::None);
            }
        }
        if self.active_modifier == Modifier::None && self.anim() & st::COPTER == st::COPTER {
            self.copter_frames_left = 0.0;
            let s = self.anim() & !st::COPTER;
            self.set_anim(level, s);
            if !self.is_attached_to_pole {
                self.base.set(state::APPLY_GRAVITATION, true);
            }
        }
        if is_hurting(level, self.base.pos.x, self.base.pos.y + 24.0, direction::UP) {
            self.hurt_by_tile(level);
        } else if !self.in_water && self.active_modifier == Modifier::None {
            if self.hit_floor_time <= 0.0 && !self.can_jump() {
                self.hit_floor_time = 30.0;
                self.sfx(level, "Land", 0.8, 1.0);
                if level.rng.next_float() < 0.6 {
                    let p = self.base.pos;
                    Explosion::create(level, (p.x as i32, p.y as i32 + 20, self.base.renderer.layer as i32 - 2), ExplosionType::TinyDark, 1.0);
                }
            }
        } else {
            self.base.set(state::CAN_JUMP, false);
            if self.base.speed.y > 0.0 {
                self.base.speed.y = 0.0;
            }
        }
        self.can_double_jump = true;
        self.is_freefall = false;
        self.base.set(state::IS_SOLID_OBJECT, true);
    }

    /// `OnHitCeiling()`
    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("the player is in a level");
        if !level.is_reforged && self.base.external_force.y < 0.0 {
            self.base.external_force.y = 0.0;
        }
        if is_hurting(level, self.base.pos.x, self.base.pos.y - 4.0, direction::DOWN) {
            self.hurt_by_tile(level);
        }
    }

    /// `OnHitWall()`, with the ledge climb
    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("the player is in a level");
        self.base.speed.x = 0.0;
        self.push_frames_left = 12.0;
        self.push_contact_this_frame = true;
        self.keep_running_time = 0.0;
        // (speed.x is 0 here, so the C++ looks to the left of the player whichever way it moved)
        let (sx, dir) = (if self.base.speed.x > 0.0 { 16.0 } else { -16.0 }, if self.base.speed.x > 0.0 { direction::LEFT } else { direction::RIGHT });
        if is_hurting(level, self.base.pos.x + sx, self.base.pos.y, dir) {
            self.hurt_by_tile(level);
            return;
        }
        if !(level.prefs.ledge_climb
            && self.is_actively_pushing
            && self.suspend_type == SuspendType::None
            && self.active_modifier == Modifier::None
            && !self.can_jump()
            && !self.in_water
            && self.current_special_move == SpecialMove::None
            && self.transition() != Some(st::TRANSITION_UPPERCUT_END)
            && self.base.speed.y >= -1.0
            && self.base.external_force.y >= 0.0
            && self.copter_frames_left <= 0.0
            && self.keep_running_time <= 0.0
            && self.fire_frames_left <= 0.0
            && self.dizzy_time <= 0.0)
        {
            return;
        }
        if anim::find_animation(self.base.metadata.as_ref().unwrap(), st::TRANSITION_LEDGE_CLIMB).is_none() {
            return;
        }
        const MAX_TOLERANCE_PIXELS: i32 = 6;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, false);
        let x = if self.facing_left() { -8.0 } else { 8.0 };
        let i = self.base.aabb_inner;
        let hitbox1 = i.offset(Vec2::new(x, -42.0 - MAX_TOLERANCE_PIXELS as f32));
        let hitbox2 = i.offset(Vec2::new(x, -42.0 + 2.0));
        let hitbox3 = i.offset(Vec2::new(x, -42.0 + 2.0 + 24.0));
        let hitbox4 = i.offset(Vec2::new(x, 20.0));
        let hitbox5 = Aabb { l: i.l + 2.0, t: hitbox1.t, r: i.r - 2.0, b: i.b };
        let mut params = TileCollisionParams::default();
        if level.is_position_empty(self, &hitbox1, &mut params)
            && !level.is_position_empty(self, &hitbox2, &mut params)
            && !level.is_position_empty(self, &hitbox3, &mut params)
            && !level.is_position_empty(self, &hitbox4, &mut params)
            && level.is_position_empty(self, &hitbox5, &mut params)
        {
            let wx = if self.facing_left() { hitbox2.l } else { hitbox2.r };
            if event_at(level, wx, hitbox2.b).0 != EventType::MODIFIER_NO_CLIMB {
                let mut aabb = i.offset(Vec2::new(x, -42.0));
                let mut y = 0;
                while y >= -MAX_TOLERANCE_PIXELS {
                    if level.is_position_empty(self, &aabb, &mut params) {
                        self.move_rel(level, 0.0, y as f32, true, &mut params);
                        break;
                    }
                    aabb.t -= 1.0;
                    aabb.b -= 1.0;
                    y -= 1;
                }
                self.controllable = false;
                self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS, false);
                self.base.speed.x = 0.0;
                self.base.speed.y = cmin(-1.4 + level.gravity, -0.5);
                self.base.external_force = Vec2::default();
                self.base.internal_force_y = 0.0;
                self.push_frames_left = 0.0;
                self.fire_frames_left = 0.0;
                self.copter_frames_left = 0.0;
                let dx = if self.facing_left() { -6.0 } else { 6.0 };
                self.move_rel(level, dx, 0.0, true, &mut params);
                self.set_anim(level, st::IDLE);
                self.set_trans(level, st::TRANSITION_LEDGE_CLIMB, false, Some(CB_LEDGE_CLIMB_END));
            }
        }
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        self.run_callback(id, world);
    }

    /// `OnHandleCollision()`
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        // Extended: PlayerOnServer first
        if self.online.is_some() {
            if let Some(r) = self.on_server_collision(other, level) {
                return r;
            }
        }
        // The types it reacts to (turtle shells, enemies, springs, bonus warps, other players) are checked in
        // that order; everything else is left to the other side's handler
        // Extended: a script object with SPECIAL or PICKUP handling is the script's (onObjectHit, pickups: the
        // script touches them once a tick)
        if let Some(o) = other.as_any().downcast_mut::<crate::script::object::ScriptObject>() {
            if matches!(o.obj.player_handling, 5 | 8) {
                return true;
            }
        }
        if other.as_any().downcast_mut::<super::enemies::TurtleShell>().is_some() {
            let mut remove_special_move = false;
            let mut handled = false;
            if self.current_special_move == SpecialMove::Buttstomp && self.base.current_transition.is_some() && self.sugar_rush_left <= 0.0 {
                // the buttstomp is probably still starting
            } else if self.current_special_move != SpecialMove::None || self.sugar_rush_left > 0.0 {
                crate::actors::decrease_health(other, level, i32::MAX, Some(self));
                handled = true;
                if self.anim() & st::BUTTSTOMP == st::BUTTSTOMP {
                    remove_special_move = true;
                    self.base.speed.y *= -0.6;
                    self.base.set(state::CAN_JUMP, false);
                }
            }
            if remove_special_move {
                self.controllable = true;
                self.end_damaging_move(level);
            }
            return handled;
        }
        if other.is_enemy() {
            let (mut remove_special_move, mut handled) = (false, false);
            let frozen = other.base().frozen_time_left > 0.0;
            let speed = self.base.speed;
            if self.current_special_move == SpecialMove::Buttstomp && self.base.current_transition.is_some() && self.sugar_rush_left <= 0.0 {
                // the buttstomp is probably still starting
            } else if self.current_special_move != SpecialMove::None || self.sugar_rush_left > 0.0 || (frozen && (speed.x * speed.x + speed.y * speed.y).sqrt() >= 9.0) {
                if !other.base().has(state::IS_INVULNERABLE) {
                    crate::actors::decrease_health(other, level, 4, Some(self));
                    handled = true;
                    let p = self.base.pos;
                    crate::actors::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), crate::actors::explosion::ExplosionType::Small, 1.0);
                    if self.sugar_rush_left > 0.0 {
                        if !self.in_water && self.can_jump() {
                            self.base.speed.y = 3.0;
                            self.base.set(state::CAN_JUMP, false);
                            self.base.external_force.y = -0.6;
                        }
                        self.base.speed.y *= -0.5;
                    }
                    if self.anim() & st::BUTTSTOMP == st::BUTTSTOMP {
                        remove_special_move = true;
                        if level.is_reforged {
                            self.base.speed.y *= -0.6;
                        } else {
                            // a flat bounce, then the released rise rate (see the C++)
                            self.base.speed.y = -LEGACY_ENEMY_STOMP_BOUNCE;
                            self.jump_released = true;
                            self.float_up_rise = false;
                        }
                        self.base.set(state::CAN_JUMP, false);
                        self.grant_invulnerability(60.0, InvulnerableType::Transient);
                    } else if self.current_special_move != SpecialMove::None && other.health() > 0 {
                        remove_special_move = true;
                        self.base.external_force = Vec2::default();
                        if self.current_special_move == SpecialMove::Sidekick {
                            self.base.speed.x *= 0.5;
                        }
                    }
                    if self.current_special_move == SpecialMove::None && self.sugar_rush_left <= 0.0 && other.base().frozen_time_left > 0.0 {
                        self.base.speed = Vec2::new(-self.base.speed.x, -self.base.speed.y);
                        if self.base.speed.y > -4.0 {
                            self.base.speed.y = -4.0;
                        }
                        self.base.set(state::CAN_JUMP, false);
                    }
                }
            } else if other.can_hurt_player() && !self.base.has(state::IS_INVULNERABLE) {
                if self.active_shield_time > 0.0 {
                    self.shield_soft_hit(level.hurt_invulnerable_time());
                } else {
                    let dir = if self.base.pos.x > other.base().pos.x { 1.0 } else { -1.0 };
                    self.take_damage(level, 1, 4.0 * dir);
                }
            }
            if remove_special_move {
                self.controllable = true;
                self.end_damaging_move(level);
            }
            return handled;
        }
        if let Some(spring) = other.as_any().downcast_mut::<super::spring::Spring>() {
            // the hitbox only, or the path taken (a small spring can be jumped clean over in one step)
            let mut remove_special_move = false;
            if self.controllable_external
                && self.transition() != Some(st::TRANSITION_LEDGE_CLIMB)
                && self.spring_cooldown <= 0.0
                && (anim::overlaps(&spring.base.aabb_inner, &self.base.aabb_inner) || super::has_crossed_over(&self.base, &spring.base))
            {
                let force = spring.activate(level);
                let (pos, kx, ky) = (spring.base.pos, spring.keep_speed_x, spring.keep_speed_y);
                self.on_hit_spring(level, pos, force, kx, ky, &mut remove_special_move);
            }
            if remove_special_move {
                self.controllable = true;
                self.end_damaging_move(level);
            }
            return true;
        }
        if let Some(warp) = other.as_any().downcast_mut::<super::environment::BonusWarp>() {
            if self.base.current_transition.is_none() || self.base.current_transition_cancellable {
                let cost = warp.cost();
                if cost <= self.coins {
                    self.coins -= cost;
                    warp.activate(level, self);
                    // the coins left become gems and score
                    self.gems[0] += self.coins;
                    self.add_score(self.coins * 100);
                    self.coins = 0;
                } else if self.bonus_warp_timer <= 0.0 {
                    self.notify_server(crate::level::server::PlayerEvent::Coins { prev: self.coins, new: self.coins });
                    level.hud_event(crate::level::HudEvent::Coins(self.coins));
                    self.sfx(level, "BonusWarpNotEnoughCoins", 1.0, 1.0);
                    self.bonus_warp_timer = 400.0;
                }
            }
            return true;
        }
        if other.as_any().is::<Player>() && level.can_players_collide() && self.online.is_none() {
            // TODO(player): ApplyPlayerBump() (local co-op)
            unimplemented!("Player::OnHandleCollision with another player");
        }
        false
    }

    /// `OnPerish()`
    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        if self.transition() == Some(st::TRANSITION_DEATH) {
            return false;
        }
        self.base.set(state::IS_INVULNERABLE, true);
        anim::force_cancel_transition(self, level);
        if self.player_type == pt::FROG {
            // the old metadata's state (its index means nothing in the new one)
            let prev = super::enemies::current_anim_state(&self.base).expect("an animation");
            self.player_type = self.player_type_original;
            // the fur colour is 0 with the default settings: no indexed sprites to ask for (as in morph_to)
            self.base.metadata = level.request_metadata(character_traits(self.player_type).0);
            self.current_special_move = SpecialMove::None;
            self.base.current_animation = None;
            self.set_anim(level, prev);
            self.set_player_transition(level, st::TRANSITION_FROM_FROG, false, true, SpecialMove::None, Some(CB_FROG_PERISH));
            return false;
        }
        self.on_perish_inner(level);
        false
    }
}

/// Extended: JJ1's weapons as JJ2's (blaster, toaster, RF, launcher as the bouncer, then TNT), in JJ1's order
const JJ1_ORDER: [usize; 5] = [0, 5, 4, 1, 6];
