//! Extended: the online server's side of the simulation (the `MpLevelHandler` calls a server makes from
//! `PlayerOnServer` and `RemotePlayerOnServer`). A server sets `Level::server`; single player never does, so
//! nothing here runs there.

use super::{ActorId, Level};
use crate::actors::player::{InvulnerableType, Player};


/// What a server player tells the server (each one a packet to its client in the C++), queued in
/// [`OnlinePlayer::events`] and sent by the server after the frame
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerEvent {
    /// `HandlePlayerTakeDamage()`: the health after the hit, the attacker then (`_lastAttacker`)
    TakeDamage { amount: i32, push_force: f32, health: i32, attacker: Option<ActorId> },
    /// `HandlePlayerDied()`, in its order: `DropCtfFlag()` where the player fell, the PlayerRespawn (where, and
    /// whether it is a start point: the ack may come from another), then `CheckGameEnds()`
    CtfDrop(crate::actors::Vec2),
    Respawn { pos: crate::actors::Vec2, near: bool },
    Died,
    /// The boss fight is lost (no one alive): the other players were respawned at this checkpoint; their
    /// PlayerRespawn, the level rollback and the default music go out here
    BossRollback(crate::actors::Vec2),
    /// The actors added so far go out here (`AddActor()` sends them at once in the C++): the corpse
    FlushRemoting,
    /// `HandlePlayerBumped()`
    Bumped,
    /// `HandlePlayerLevelChanging()`: a level change began for a living player (its exit type)
    LevelChanging(u8),
    /// `HandlePlayerSetHealth()`
    Health,
    /// `HandlePlayerSetScore()`
    Score,
    /// `HandlePlayerRefreshAmmo()`
    Ammo(usize),
    /// `HandlePlayerRefreshWeaponUpgrades()`
    WeaponUpgrades(usize),
    /// `HandlePlayerSetInvulnerability()`
    Invulnerability(f32, InvulnerableType),
    /// `HandlePlayerFreeze()`
    Freeze(f32),
    /// `HandlePlayerSetShield()`
    Shield,
    /// `HandlePlayerMorphTo()`
    MorphTo,
    /// `HandlePlayerWeaponChanged()`
    WeaponChanged(u8),
    /// `HandlePlayerEmitWeaponFlare()`
    WeaponFlare,
    /// `HandlePlayerSetDizzy()`
    Dizzy(f32),
    /// `HandlePlayerWarped()`: moved by a warp (the `WarpFlags`)
    Warped(u8),
    /// `HandlePlayerBeforeWarp()`: a warp begins (the `WarpFlags`)
    BeforeWarp(u8),
    /// `HandlePlayerPush()`: pushing a solid object (pushSpeedX)
    Push(f32),
    /// `HandlePlayerSpring()`: a spring hit (pos, force, keepSpeedX, keepSpeedY)
    Spring { pos: (f32, f32), force: (f32, f32), keep_x: bool, keep_y: bool },
    /// `HandlePlayerGems()` outside treasure hunts: the gem count and the treasure, for the HUD
    Gems { gem_type: u8, count: i32, treasure: u32 },
    /// `PlayerPropertyType::TreasureCollected` changed (treasure hunts); `check` runs `CheckGameEnds()`
    Treasure { value: u32, check: bool },
    /// `HandlePlayerCoins()`: the count before and after (equal: only the HUD)
    Coins { prev: i32, new: i32 },
    /// `HandlePlayerSetModifier()`: the modifier and its decor (the lizard copter)
    Modifier(u8, Option<ActorId>),
    /// `HandlePlayerSetAmbientLight()`
    AmbientLight { value: f32, apply_now: bool, as_checkpoint: bool },
}

/// `MpLevelHandler::PickupRespawn`: a taken pickup waiting to come back
#[derive(Clone, Copy, Debug)]
pub struct PickupRespawn {
    pub x: i32,
    pub y: i32,
    pub event: crate::event_type::EventType,
    pub event_flags: u32,
    pub event_params: [u8; 16],
    pub original: u32,
    pub time_left: f32,
}

/// The `MpLevelHandler` calls whose packets go to the players (camera, weather, music, level texts), queued
/// in [`Level::server_calls`] on a server
#[derive(Clone, Debug, PartialEq)]
pub enum ServerCall {
    /// `LimitCameraView(player, playerPos, left, width)`
    Limit { pos: crate::actors::Vec2, left: i32, width: i32 },
    /// `OverrideCameraView(player, x, y, topLeft)`
    Override { player_index: usize, x: f32, y: f32, top_left: bool },
    /// `ShakeCameraViewNear(pos, duration)`
    ShakeNear { pos: crate::actors::Vec2, duration: f32 },
    /// `SetWeather(type, intensity)`, on a change
    Weather(u8, u8),
    /// `BeginPlayMusic(path, setDefault, forceReload)`
    Music { path: String, set_default: bool, force: bool },
    /// `OverrideLevelText(textId, value)`
    LevelText { id: u32, text: String },
}

/// The `MpLevelHandler` calls (server side)
pub trait ServerHooks {
    /// `HandlePlayerDied()`: `true` respawns the player at once at its checkpoint
    fn player_died(&mut self, level: &mut Level, player: &mut Player) -> bool;
    /// `HandlePlayerGems()`
    fn player_gems(&mut self, _level: &mut Level, _player: &mut Player, _gem_type: u8, _prev: i32, _new: i32) {}
    /// `HandlePlayerTakeDamage()`, the part that changes the level (treasure dropped on a hit)
    fn player_take_damage(&mut self, _level: &mut Level, _player: &mut Player) {}
    /// `MpLevelHandler::BeginLevelChange()`: what a level exit means in the mode; `true` goes on with the
    /// level change
    fn begin_level_change(&mut self, _level: &mut Level, _initiator: Option<&mut Player>, _exit_type: u8, _next_level: &str) -> bool {
        true
    }
}

/// `PlayerOnServer`'s data members
#[derive(Clone, Debug, Default)]
pub struct OnlinePlayer {
    /// `GetPeerDescriptor()->Team`
    pub team: u8,
    /// `_lastAttacker`: a player (a shot's or TNT's owner is stored, see `weapon_owner()`)
    pub last_attacker: Option<ActorId>,
    pub last_attacker_timeout: f32,
    /// `_canTakeDamage`: off until the client acknowledges a respawn
    pub can_take_damage: bool,
    pub bump_cooldown: f32,
    pub bump_initialized: bool,
    pub events: Vec<PlayerEvent>,
}

impl OnlinePlayer {
    pub fn new(team: u8) -> Self {
        OnlinePlayer { team, can_take_damage: true, ..Default::default() }
    }
}

impl Level {
    /// Runs `f` with the server hooks (taken out while it runs); `None` when no server is set
    pub fn with_server<R>(&mut self, f: impl FnOnce(&mut dyn ServerHooks, &mut Level) -> R) -> Option<R> {
        let mut s = self.server.take()?;
        let r = f(s.as_mut(), self);
        self.server = Some(s);
        Some(r)
    }
}
