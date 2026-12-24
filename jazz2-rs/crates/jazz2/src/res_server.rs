//! Extended: the Jazz² Resurrection game server in Rust, `jazz2-rs --res-server CONFIG.json` (plan and stages:
//! jj2/RES-SERVER-RUST.md). It speaks the 3.9.0 protocol of the C++ server (`MpLevelHandler`) on top of resnet
//! and runs the level headless in jazz2-core at the fixed 60 fps step.
//!
//! Each peer gets a real player actor in this level, as the C++ `RemotePlayerOnServer`: the client reports
//! where its player is (PlayerUpdate), the server checks the report with the same plausibility limits as the
//! C++ server and moves its player there; the player's animation, and everything else, is decided here and
//! sent to every client in UpdateAllActors, 30 times a second.
//!
//! Stage 1 (this file so far): config, handshake, level load, the peer level states (loaded, synchronized,
//! ready, spawned), spawning, player updates with the anti-cheat checks, UpdateAllActors for the players,
//! chat, leaving. Fair play: no cheats, no debug switches; chat lines that would be cheats are only chat.

use jazz2_core::actors::player::Player;
use jazz2_core::actors::{state, Actor};
use jazz2_core::level::{ActorId, Level};
use resnet::game_server::{self as gs, ActorUpdates, ActorView, ClientGame};
use resnet::packets::{server as sp, LoadLevel};
use resnet::server::{asset_kind, RequiredAsset, Server, ServerConfig, ServerEvent};
use jazz2_core::actors::player::InvulnerableType;
use jazz2_core::actors::Vec2;
use jazz2_core::event_type::EventType;
use jazz2_core::level::server::{OnlinePlayer, PlayerEvent, ServerHooks};
use std::cell::RefCell;
use std::rc::Rc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "../../jjadmin/src/json.rs"]
#[allow(dead_code)]
mod json;

/// `NetworkChannel`
mod channel {
    pub const MAIN: u8 = 0;
    pub const UNRELIABLE_UPDATES: u8 = 1;
}

/// `LevelPropertyType`
mod level_prop {
    pub const STATE: u8 = 1;
    pub const GAME_MODE: u8 = 2;
    pub const MUSIC: u8 = 11;
    pub const BOSS_HEALTH: u8 = 12;
    pub const WEATHER: u8 = 13;
    pub const OVERTIME: u8 = 14;
    pub const LEVEL_TEXT: u8 = 10;
}

/// `MpLevelHandler::LevelState`
#[allow(dead_code)]
mod level_state {
    pub const INITIAL_UPDATE_PENDING: u8 = 1;
    pub const PRE_GAME: u8 = 2;
    pub const WAITING_FOR_MIN_PLAYERS: u8 = 3;
    pub const COUNTDOWN3: u8 = 4;
    pub const COUNTDOWN2: u8 = 5;
    pub const COUNTDOWN1: u8 = 6;
    pub const RUNNING: u8 = 7;
    pub const ENDING: u8 = 8;
}

/// `FrameTimer::FramesPerSecond`
const FRAMES_PER_SECOND: f32 = 60.0;
/// `RecalcPositionInRoundInterval`
const RECALC_POSITION_IN_ROUND_INTERVAL: f32 = FRAMES_PER_SECOND / 4.0;
/// `UI::MessageLevel`
const MSG_ECHO: u8 = 1;
const MSG_INFO: u8 = 3;
const MSG_CHAT: u8 = 4;
const MSG_CONFIRM: u8 = 5;
const MSG_WARNING: u8 = 7;
const MSG_ERROR: u8 = 8;

/// `VoteType`
mod vote {
    pub const NONE: u8 = 0;
    pub const RESTART: u8 = 1;
    pub const RESET_POINTS: u8 = 2;
    pub const SKIP: u8 = 3;
}

/// `TeamSwitchCooldownFrames`
const TEAM_SWITCH_COOLDOWN_FRAMES: f32 = 5.0 * 60.0;

/// `stou32()`: the leading digits, 0 if none
fn stou32(s: &str) -> u32 {
    let mut v: u64 = 0;
    for c in s.bytes() {
        if !c.is_ascii_digit() {
            break;
        }
        v = (v * 10 + (c - b'0') as u64).min(u32::MAX as u64);
    }
    v as u32
}

/// `StringView::trimmed()`
fn trimmed(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
}

/// `StringView::partition(' ')`: before and after the first space
fn partition(s: &str) -> (&str, &str) {
    match s.find(' ') {
        Some(i) => (&s[..i], &s[i + 1..]),
        None => (s, ""),
    }
}

/// "false"/"off"/"0" or "true"/"on"/"1", any case
fn parse_switch(s: &str) -> Option<bool> {
    match trimmed(s).to_lowercase().as_str() {
        "false" | "off" | "0" => Some(false),
        "true" | "on" | "1" => Some(true),
        _ => None,
    }
}

/// A team by name or number (`/team`, `/setteam`)
fn parse_team(s: &str) -> Option<u8> {
    match trimmed(s).to_lowercase().as_str() {
        "blue" | "0" => Some(0),
        "red" | "1" => Some(1),
        "green" | "2" => Some(2),
        "yellow" | "3" => Some(3),
        _ => None,
    }
}

/// `LevelHandler::ApplyCheat()`'s commands
fn is_cheat(line: &str) -> bool {
    matches!(
        line,
        "jjkill" | "jjk" | "jjgod" | "jjnext" | "jjguns" | "jjammo" | "jjrush" | "jjgems" | "jjbird" | "jjlife" | "jjpower" | "jjcoins" | "jjmorph" | "jjshield" | "jjfly"
    )
}
/// `UpdatesPerSecond` of the C++ server
const UPDATES_PER_SECOND: f32 = 30.0;
/// The anti-cheat limits of `HandleClientPacketPlayerUpdate()`
const MAX_PLAUSIBLE_SPEED: f32 = 32.0;
const MAX_PLAUSIBLE_STEP: f32 = 600.0;

/// `PlayerPropertyType`
mod player_prop {
    pub const PLAYER_TYPE: u8 = 1;
    pub const TEAM: u8 = 14;
    pub const POINTS: u8 = 90;
    pub const HEALTH: u8 = 3;
    pub const CONTROLLABLE: u8 = 4;
    pub const INVULNERABLE: u8 = 5;
    pub const DIZZY: u8 = 7;
    pub const FREEZE: u8 = 8;
    pub const SHIELD: u8 = 9;
    pub const BEING_STOOD_ON: u8 = 15;
    pub const SUGAR_RUSH: u8 = 16;
    pub const WEAPON_AMMO: u8 = 30;
    pub const WEAPON_UPGRADES: u8 = 31;
    pub const SCORE: u8 = 62;
    pub const DEATHS: u8 = 92;
    pub const KILLS: u8 = 93;
    pub const LAPS: u8 = 94;
    pub const GEMS: u8 = 61;
    pub const TREASURE_COLLECTED: u8 = 95;
    pub const SPECTATE: u8 = 13;
    pub const MODIFIER: u8 = 6;
    pub const LIMIT_CAMERA_VIEW: u8 = 10;
    pub const OVERRIDE_CAMERA_VIEW: u8 = 11;
    pub const SHAKE_CAMERA_VIEW: u8 = 12;
    pub const AMBIENT_LIGHT: u8 = 17;
    pub const COINS: u8 = 60;
}

/// `SpectateMode`
mod spectate {
    pub const NONE: u8 = 0;
    pub const FORCED: u8 = 1;
    pub const REQUESTED: u8 = 2;
    pub const FREE_CAMERA: u8 = 0x10;
    pub const MASK: u8 = 0x0F;
}

/// `PeerPropertyType::Roasted`
const PEER_ROASTED: u8 = 3;

/// What the level's death hook needs from the server, and what it leaves for it
#[derive(Default)]
struct Shared {
    running: bool,
    elimination: bool,
    total_kills: u32,
    spawn_invulnerable_secs: u32,
    /// player index -> deaths this round
    deaths: HashMap<u32, u32>,
    spawn_points: Vec<(f32, f32)>,
    /// `MpLevelHandler::_multiplayerSpawnPoints[].Team`
    spawn_teams: Vec<u8>,
    /// `MpGameMode` of the round
    mode: u8,
    /// player index -> `TreasureCollected` (the hooks change it during the frame; the server copies it)
    treasure: HashMap<u32, u32>,
    /// `TotalTreasureCollected` now (auto-weighted ones change)
    total_treasure: u32,
    /// players that reached the exit with enough treasure: `EndGame()` follows
    exits: Vec<u32>,
    /// `_enableSpawning` (`/set spawning`)
    enable_spawning: bool,
    /// a co-op exit to `:end`/`:credits` (the playlist moves on), and its FadeOut delay
    end_of_episode: bool,
    fade_out: Option<i32>,
}

/// `PlayerZ`: players are drawn at `PlayerZ - index`
const PLAYER_Z: i32 = 520;

/// The health without `InitialPlayerHealth`: unlimited when `PlayerShouldHaveUnlimitedHealth()` (races and
/// treasure hunts), else 5
fn player_default_health(m: u8) -> i32 {
    if matches!(m, mode::RACE | mode::TEAM_RACE | mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) { i32::MAX } else { 5 }
}

/// The health a player starts a round with (`InitialPlayerHealth`, else the mode's)
fn initial_health(c: &ServerConfiguration) -> i32 {
    if c.initial_player_health > 0 { c.initial_player_health } else { player_default_health(c.game_mode) }
}

impl Shared {
    /// `GetSpawnPoint(playerType, team)`: a multiplayer start point drawn from `Random()` (one of the team's in
    /// team modes, if the level has any), else the level's start for the player type, else Jazz's
    fn spawn_point(&self, lvl: &mut Level, player_type: u8, team: u8) -> (f32, f32) {
        if !self.spawn_points.is_empty() {
            if is_team_game_mode(self.mode) {
                let candidates: Vec<usize> = (0..self.spawn_points.len()).filter(|&i| self.spawn_teams.get(i) == Some(&team)).collect();
                if !candidates.is_empty() {
                    return self.spawn_points[candidates[lvl.rng.next_range(0, candidates.len() as u32) as usize]];
                }
            }
            return self.spawn_points[lvl.rng.next_range(0, self.spawn_points.len() as u32) as usize];
        }
        let p = lvl.spawn_position(player_type as i32);
        if p.0 >= 0.0 && p.1 >= 0.0 {
            return p;
        }
        lvl.spawn_position(1)
    }
}

struct Hooks(Rc<RefCell<Shared>>);

/// `GetTreasureWeight()`: red 1, green 5, blue 10, purple 1
fn treasure_weight(gem_type: u8) -> u32 {
    match gem_type {
        1 => 5,
        2 => 10,
        _ => 1,
    }
}

/// Gems thrown out of a player (`SpawnEvent(Gem, {0, 0x04})` with a push to a random side)
fn drop_gems(lvl: &mut Level, pos: Vec2, count: u32, integer_force: bool) {
    let mut params = [0u8; 16];
    params[1] = 0x04;
    for _ in 0..count {
        let dir = if lvl.rng.next_bool() { -1.0 } else { 1.0 };
        // the disconnect path calls Next(10.0f, 20.0f), which is the integer Next(): a whole number
        let force = if integer_force { lvl.rng.next_range(10, 20) as f32 } else { lvl.rng.next_float_range(10.0, 20.0) };
        if let Some(mut a) = lvl.spawn_event_at(EventType::GEM, &params, 0, pos.x as i32, pos.y as i32, jazz2_core::level::MAIN_PLANE_Z) {
            let b = a.base_mut();
            b.external_force.x += dir * force;
            b.external_force.y += force;
            lvl.add_actor(a);
        }
    }
}

impl ServerHooks for Hooks {
    /// `HandlePlayerGems()`: treasure in treasure hunts, else the gems for the client's HUD
    fn player_gems(&mut self, _level: &mut Level, player: &mut Player, gem_type: u8, prev: i32, new: i32) {
        let mut sh = self.0.borrow_mut();
        let index = player.player_index as u32;
        if matches!(sh.mode, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) {
            if new > prev && sh.running {
                let t = sh.treasure.entry(index).or_insert(0);
                *t += (new - prev) as u32 * treasure_weight(gem_type);
                let value = *t;
                player.notify_server(PlayerEvent::Treasure { value, check: true });
            }
        } else {
            let treasure = sh.treasure.get(&index).copied().unwrap_or(0);
            player.notify_server(PlayerEvent::Gems { gem_type, count: new, treasure });
        }
    }

    /// `HandlePlayerTakeDamage()`: a hit in a treasure hunt drops up to 3 gems, a death half the treasure
    fn player_take_damage(&mut self, level: &mut Level, player: &mut Player) {
        let mut sh = self.0.borrow_mut();
        if !matches!(sh.mode, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) {
            return;
        }
        let index = player.player_index as u32;
        let t = sh.treasure.entry(index).or_insert(0);
        let mut lost = (*t).min(3);
        if lost == 0 {
            return;
        }
        if player.base.health <= 0 && lost < *t / 2 {
            lost = *t / 2;
        }
        *t -= lost;
        let value = *t;
        drop(sh);
        player.notify_server(PlayerEvent::Treasure { value, check: false });
        drop_gems(level, player.base.pos, lost, false);
    }

    /// `BeginLevelChange()`: Battle, TeamBattle and CTF ignore the exit, a race counts a lap, a treasure
    /// hunt ends for the player with enough treasure; co-op goes on with the level change
    fn begin_level_change(&mut self, level: &mut Level, initiator: Option<&mut Player>, exit_type: u8, next_level: &str) -> bool {
        let mut sh = self.0.borrow_mut();
        if !sh.running {
            return false;
        }
        match sh.mode {
            mode::COOPERATION => {
                let next = if next_level.is_empty() { level.default_next_level.as_str() } else { next_level };
                sh.end_of_episode = next == ":end" || next == ":credits";
                // the clients fade out 40 frames before the change (_nextLevelTime is 360 without a fast transition)
                if exit_type & jazz2_core::level::exit_type::FAST_TRANSITION == 0 {
                    sh.fade_out = Some(360 - 40);
                }
                true
            }
            mode::RACE | mode::TEAM_RACE => {
                use jazz2_core::actors::player::warp_flags;
                if let Some(p) = initiator {
                    let warping = p.is_warping();
                    if !warping {
                        let team = p.online.as_ref().map(|o| o.team).unwrap_or(0);
                        let pos = sh.spawn_point(level, p.player_type_original, team);
                        drop(sh);
                        p.warp_to_position(level, Vec2::new(pos.0, pos.1), warp_flags::INCREMENT_LAPS);
                    }
                }
                false
            }
            mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT => {
                if let Some(p) = initiator {
                    let index = p.player_index as u32;
                    let total = sh.total_treasure;
                    let t = sh.treasure.entry(index).or_insert(0);
                    if *t >= total {
                        *t += 1;
                        sh.exits.push(index);
                    }
                }
                false
            }
            _ => false,
        }
    }

    /// `HandlePlayerDied()` with the mode's `DecideRespawn()` (co-op keeps the checkpoint, the others take
    /// a spawn point with the spawn invulnerability)
    fn player_died(&mut self, level: &mut Level, player: &mut Player) -> bool {
        let sh = self.0.borrow();
        let index = player.player_index as u32;
        // a carried flag drops where its carrier fell
        if sh.mode == mode::CAPTURE_THE_FLAG {
            let pos = player.base.pos;
            player.notify_server(PlayerEvent::CtfDrop(pos));
        }
        let deaths = sh.deaths.get(&index).copied().unwrap_or(0);
        let mut can_respawn = sh.enable_spawning && level.next_level_type == jazz2_core::level::exit_type::NONE
            && (!sh.running || !sh.elimination || deaths < sh.total_kills);
        let mut should_rollback = false;
        if let (true, Some(boss)) = (can_respawn, level.active_boss) {
            // with a boss, no one comes back while anyone is still alive; when no one is, the level rolls back
            let anyone_alive = level.players.clone().into_iter()
                .any(|id| level.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).is_some_and(|p| p.base.health > 0))
                || player.base.health > 0;
            if anyone_alive {
                can_respawn = false;
            } else {
                if let Some(mut b) = level.take_actor(boss) {
                    let done = b.on_player_died(level);
                    level.put_actor(boss, b);
                    if done {
                        level.set_active_boss(None);
                    }
                }
                should_rollback = true;
            }
        }
        if can_respawn {
            level.limit_camera_view(player.base.pos, 0, 0);
            if should_rollback {
                eprintln!("res-server: rolling back to checkpoint");
                let pos = player.checkpoint_pos;
                for id in level.players.clone() {
                    let Some(mut a) = level.take_actor(id) else { continue };
                    if let Some(p) = a.as_any().downcast_mut::<Player>() {
                        p.respawn(level, pos);
                        if let Some(o) = p.online.as_mut() {
                            o.can_take_damage = false;
                        }
                    }
                    level.put_actor(id, a);
                }
                player.notify_server(PlayerEvent::BossRollback(pos));
            }
        }
        if can_respawn && sh.mode != mode::COOPERATION {
            let team = player.online.as_ref().map(|o| o.team).unwrap_or(0);
            let p = sh.spawn_point(level, player.player_type, team);
            player.checkpoint_pos = Vec2::new(p.0, p.1);
            let secs = sh.spawn_invulnerable_secs;
            if secs > 0 {
                player.set_invulnerability(secs as f32 * 60.0, InvulnerableType::Blinking);
            }
        }
        if !sh.running {
            if let Some(o) = player.online.as_mut() {
                o.can_take_damage = false;
            }
            let pos = player.checkpoint_pos;
            player.notify_server(PlayerEvent::Respawn { pos, near: true });
            return can_respawn;
        }
        if can_respawn {
            if let Some(o) = player.online.as_mut() {
                o.can_take_damage = false;
            }
            let pos = player.checkpoint_pos;
            let near = lvl_spawn_near(&sh.spawn_points, (pos.x, pos.y), 2.0);
            player.notify_server(PlayerEvent::Respawn { pos, near });
        }
        player.notify_server(PlayerEvent::Died);
        can_respawn
    }
}

#[path = "res_config.rs"]
mod res_config;
use res_config::{is_team_game_mode, mode, ServerConfiguration};

/// `PeerLevelState` (the part stage 1 uses)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PeerLevel {
    /// `ValidatingAssets`: a new level, LoadLevel not sent yet
    Validating,
    /// LoadLevel sent, the client is loading
    LevelSent,
    /// LevelReady came: synchronized at the next frame
    Loaded,
    /// The level state went out; waiting for PlayerReady
    Synchronized,
    /// PlayerReady came: spawned at the next frame
    Ready,
    Spawned,
}

struct Peer {
    level: PeerLevel,
    name: String,
    fur: u32,
    team: u8,
    /// `PreferredTeam` (from PlayerReady; 255 none)
    preferred_team: u8,
    preferred_type: Option<u8>,
    ledge_climb: bool,
    /// (player index, its actor)
    player: Option<(u32, ActorId)>,
    /// `LastUpdated`: the client time of the last accepted PlayerUpdate (0 = none yet in this level)
    last_updated: u64,
    last_lights: Vec<u8>,
    flags: u32,
    /// `UpdatedFrame`: the frame `PressedKeysLast` was last moved on
    keys_frame: u64,
    /// `AwaitingRespawnAck`: a respawn to a start point (the ack may come from another one)
    awaiting_respawn_ack: bool,
    kills: u32,
    deaths: u32,
    points: u32,
    laps: u32,
    treasure_collected: u32,
    position_in_round: u32,
    points_in_round: u32,
    /// `_justWarped` of its player: the next UpdateAllActors says so
    just_warped: bool,
    /// `_beingStoodOnLastSent`, `_sugarRushLastSent`
    stood_on_sent: bool,
    sugar_rush_sent: bool,
    /// `CarryOver`/`HasCarryOver`: the progression the next spawn restores (level change)
    carry_over: Option<jazz2_core::actors::player::PlayerCarryOver>,
    /// `IsSpectating` (`SpectateMode` bits)
    spectating: u8,
    /// `LapsElapsedFrames`: `_elapsedFrames` at the spawn or the last lap
    laps_elapsed_frames: f32,
    /// `RaceProgress`, `RaceFinishOrder`, `RaceFinishFrames`
    race_progress: f32,
    race_finish_order: u32,
    race_finish_frames: f32,
    /// `JoinCooldownFrames`: a mid-round joiner can't move until it runs out
    join_cooldown_frames: f32,
    /// `IsAdmin`, `UniquePlayerID`, the address
    admin: bool,
    uuid: [u8; 16],
    addr: Option<std::net::SocketAddr>,
    /// `TeamLocked`: set by an admin, kept by rebalancing and new rounds
    team_locked: bool,
    /// `TeamSwitchCooldown`
    team_switch_cooldown: f32,
    /// `VotedYes`
    voted_yes: bool,
    /// `IdleElapsedFrames`
    idle_frames: f32,
    /// `/kill <name>`: the deaths to put back once the kill is counted
    restore_deaths: Option<u32>,
}

struct State {
    net: Server,
    cfg: ServerConfiguration,
    /// the game folder (the next level's assets)
    dir: PathBuf,
    /// `_roundResults`
    round_results: Vec<RoundResult>,
    /// `_teamKills`
    team_kills: [u32; 4],
    /// `HandleLevelChange()`: the level `main` loads next
    level_change: Option<String>,
    /// `_levelName`
    level_name: String,
    /// `_levelState`, `_gameTimeLeft`, `_waitingForPlayerCount`
    level_state: u8,
    game_time_left: f32,
    waiting_for_player_count: i32,
    /// `_activeBossHealth` (-1: resend), `_activeBossMaxHealth`
    active_boss_health: i32,
    active_boss_max_health: i32,
    scoreboard_sync_time: f32,
    recalc_position_time: f32,
    /// `_controllableExternal`
    controllable_external: bool,
    /// `_musicDefaultPath`: the level's own music
    music_default_path: String,
    /// in join order (the C++ walks a hash map keyed by the peer)
    peers: std::collections::BTreeMap<usize, Peer>,
    /// Frames since the level started (`_elapsedFrames`)
    frames: u64,
    /// `_lastUpdated`: UpdateAllActors sent
    updates_sent: u32,
    /// `_updateTimeLeft`
    update_time: f32,
    /// nCine `FrameTimer::_timeMults`: the time multiplier, smoothed over the last frames
    time_mults: [f32; 3],
    /// The last frame ended with no players: `OnEndFrame()` slept 500 ms after it
    slept: bool,
    /// This frame's time multiplier (`frame_time_mult()`)
    time_mult: f32,
    force_resync: bool,
    removed_local: bool,
    status: Option<PathBuf>,
    status_at: Instant,
    /// `_enqueuedPlaylistChange`
    enqueued_playlist_change: bool,
    /// `_adminTraffic`: per peer (bytes in, bytes out, ms) at the last status write
    admin_traffic: HashMap<usize, (u32, u32, u64)>,
    /// lines from the server's stdin (`ReadLineFromStdin()` in Main.cpp runs them at the next frame)
    console: Option<std::sync::mpsc::Receiver<String>>,
    shared: Rc<RefCell<Shared>>,
    debug_shots: u32,
    /// `_overtimeTimeLeft`, `_overtimeStarted`, `_raceFinishedCount`, `_roundStartedFrames`
    overtime_time_left: f32,
    overtime_started: bool,
    race_finished_count: u32,
    round_started_frames: f32,
    /// `InvokeAsync()`: run at the start of the next frame, in order
    pending: Vec<Pending>,
    /// `_ctfFlags`, `_ctfCaptures`
    ctf_flags: Vec<CtfFlag>,
    ctf_captures: [u32; 4],
    /// `_autoWeightTreasure`, `_totalTreasureCount`
    auto_weight_treasure: bool,
    total_treasure_count: u32,
    /// `BuildRaceCheckpoints()`'s track
    race: crate::res_race::Track,
    /// `_enableSpawning`
    enable_spawning: bool,
    /// `_limitCameraLeft`, `_limitCameraWidth`
    limit_camera: (i32, i32),
    /// `_activePoll`, `_activePollTimeLeft`
    active_poll: u8,
    active_poll_time_left: f32,
    /// `ServerConfiguration::FilePath`, `StartUnixTimestamp`
    config_path: PathBuf,
    start_unix: u64,
    /// the last frame's length, for `/info`
    frame_started: Instant,
    last_frame_ms: f32,
}

/// `CtfFlagState`
mod ctf_state {
    pub const AT_BASE: u8 = 0;
    pub const CARRIED: u8 = 1;
    pub const DROPPED: u8 = 2;
}

/// `CtfTouchRadius`: pixels to pick up, return or capture a flag
const CTF_TOUCH_RADIUS: f32 = 40.0;

/// `CtfFlag` (the C++ also keeps a flag and a base actor for its own view: visuals without collisions,
/// not remoted, so a dedicated server has no use for them)
struct CtfFlag {
    team: u8,
    base_pos: Vec2,
    drop_pos: Vec2,
    state: u8,
    carrier: u32,
}

/// What `InvokeAsync()` leaves for the next frame
enum Pending {
    /// MarkRaceFinisher: the finisher to forced spectate
    Spectate(u32),
    /// a leaver's treasure, thrown out where they were
    TreasureDrop(u32, Vec2),
    SendLevelState,
    CheckGameEnds,
    /// a team mode lost a player: `RebalanceTeams(false)`
    Rebalance,
    /// `/kill`: the player kills itself
    Kill(usize),
    /// `HandleClientPacketPlayerChangeCharacter()`
    ChangeCharacter(usize, u32, u8),
    /// `HandleClientPacketPlayerChangeTeamRequest()`
    ChangeTeam(usize, u8),
}

/// `RoundResult`
struct RoundResult {
    name: String,
    actor_id: u32,
    position: u32,
    score: u32,
    extra: u32,
    team: u8,
    finished: bool,
    time_secs: f32,
}

/// `PointsPerPosition`: the first 15 positions are awarded with points
const POINTS_PER_POSITION: [u32; 15] = [20, 17, 15, 13, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1];
/// `EndingDuration`, `EndingDurationWithResults`
const ENDING_DURATION: f32 = 10.0 * FRAMES_PER_SECOND;
const ENDING_DURATION_WITH_RESULTS: f32 = 15.0 * FRAMES_PER_SECOND;
/// `MaxRoundResults`
const MAX_ROUND_RESULTS: u32 = 16;

/// `RemotingActorInfo`
struct Remoting {
    remote_id: u32,
    mirrored: bool,
    last: gs::SentState,
}

thread_local! {
    static SERVER: RefCell<Option<State>> = const { RefCell::new(None) };
    static REMOTER: RefCell<Remoter> = RefCell::new(Remoter::default());
}

/// `_remotingActors`, `_remoteActors` and `_pendingSfx`. Kept apart from [`State`]: the level calls in
/// from its frame (`AddActor()`, `BeforeActorDestroyed()`, `PlaySfx()`).
#[derive(Default)]
struct Remoter {
    remoting: HashMap<ActorId, Remoting>,
    /// `_remoteActors`: the ids in use
    remote_ids: std::collections::BTreeSet<u32>,
    /// the players' actors and indices (`runtime_cast<Player>()` in `PlaySfx()`)
    players: HashMap<ActorId, u8>,
    /// `_pendingSfx`: actor, identifier, gain and pitch (halves)
    pending_sfx: Vec<(ActorId, String, u16, u16)>,
    /// what the C++ sends to the synchronized peers at once, in order: type, payload, and the player index
    /// whose peer is left out. The server sends it at its next tick.
    outbox: Vec<(u8, Vec<u8>, Option<u8>, bool)>,
}

/// The server's hooks into a level it runs (after `Initialize()`, which runs with `_suppressRemoting`)
pub fn attach(lvl: &mut Level) {
    REMOTER.with_borrow_mut(|r| *r = Remoter::default());
    lvl.remoting = Some(jazz2_core::level::RemotingHooks { added: remoting_added, destroyed: remoting_destroyed, sfx: remoting_sfx, rpc: remoting_rpc });
    lvl.tile_map.remote = Some(Vec::new());
}

/// The tile map's queued `MpLevelHandler` calls, as packets in call order (before anything the hooks add)
fn drain_tile_remote(lvl: &mut Level, r: &mut Remoter) {
    use jazz2_core::tiles::TileRemote;
    let Some(q) = lvl.tile_map.remote.as_mut() else { return };
    if q.is_empty() {
        return;
    }
    for e in std::mem::take(q) {
        let mut w = resnet::codec::Writer::new();
        let ty = match e {
            TileRemote::CommonSfx { key, x, y, gain, pitch } => {
                // PlayCommonSfx() (no looping flag yet, as in the C++)
                w.var_i32(x).var_i32(y).u16(gs::pack_half(gain)).u16(gs::pack_half(pitch)).str_var(key.as_bytes());
                sp::PLAY_COMMON_SFX
            }
            TileRemote::Advance { tx, ty, amount } => {
                w.var_i32(tx).var_i32(ty).var_i32(amount);
                sp::ADVANCE_TILE_ANIMATION
            }
            TileRemote::Trigger { id, state } => {
                w.u8(id).u8(state as u8);
                sp::SET_TRIGGER
            }
            TileRemote::ParticleDebris { actor, effect, speed } => {
                // only remoted actors ("Remote actor not found" otherwise)
                let Some(x) = r.remoting.get(&actor) else { continue };
                w.u8(effect).var_u32(x.remote_id).var_i32((speed.0 * 100.0) as i32).var_i32((speed.1 * 100.0) as i32);
                sp::CREATE_DEBRIS
            }
            TileRemote::SpriteDebris { actor, state, count } => {
                let Some(x) = r.remoting.get(&actor) else { continue };
                w.u8(0xFF).var_u32(x.remote_id).var_u32(state as u32).var_i32(count);
                sp::CREATE_DEBRIS
            }
        };
        r.outbox.push((ty, w.buf, None, false));
    }
}

/// `MpLevelHandler::AddActor()`
fn remoting_added(lvl: &mut Level, a: &mut jazz2_core::actors::DynActor, id: ActorId) {
    // players are added with `_suppressRemoting`
    if a.as_any().is::<Player>() {
        return;
    }
    let mirrored = should_be_mirrored(a);
    if !mirrored && a.base().metadata.is_none() {
        // (the C++ would dereference a null `_metadata` in the packet)
        return;
    }
    let packet = create_packet(lvl, a, 0, mirrored);
    REMOTER.with_borrow_mut(|r| {
        drain_tile_remote(lvl, r);
        // FindFreeActorId(): from 256 up
        let remote_id = (256u32..u32::MAX - 1).find(|i| !r.remote_ids.contains(i)).unwrap_or(u32::MAX);
        r.remote_ids.insert(remote_id);
        r.remoting.insert(id, Remoting { remote_id, mirrored, last: gs::SentState::default() });
        // the sounds it played while activating (it had no slot yet)
        for s in r.pending_sfx.iter_mut().filter(|s| s.0 == jazz2_core::level::NO_ACTOR) {
            s.0 = id;
        }
        if let Some((ty, mut p)) = packet {
            set_remote_id(&mut p, remote_id);
            r.outbox.push((ty, p, None, false));
        }
    });
}

/// The packet is built before the id is known: its leading varint is replaced
fn set_remote_id(p: &mut Vec<u8>, id: u32) {
    let mut w = resnet::codec::Writer::new();
    w.var_u32(id);
    p.splice(0..1, w.buf);
}

/// `MpLevelHandler::BeforeActorDestroyed()`
fn remoting_destroyed(lvl: &mut Level, id: ActorId) {
    REMOTER.with_borrow_mut(|r| {
        drain_tile_remote(lvl, r);
        let Some(x) = r.remoting.remove(&id) else { return };
        r.remote_ids.remove(&x.remote_id);
        r.outbox.push((sp::DESTROY_REMOTE_ACTOR, gs::write::destroy_remote_actor(x.remote_id), None, false));
    });
}

/// `MpLevelHandler::PlaySfx()`
/// `SendPacket()`: an actor's RPC (a pole falls, a bridge sags) to its remote copies
fn remoting_rpc(lvl: &mut Level, id: ActorId, data: &[u8]) {
    REMOTER.with_borrow_mut(|r| {
        drain_tile_remote(lvl, r);
        let Some(x) = r.remoting.get(&id) else {
            eprintln!("res-server: remote actor not found");
            return;
        };
        let mut w = resnet::codec::Writer::new();
        w.var_u32(x.remote_id);
        w.buf.extend_from_slice(data);
        r.outbox.push((sp::RPC, w.buf, None, true));
    });
}

fn remoting_sfx(lvl: &mut Level, id: ActorId, key: &str, gain: f32, pitch: f32) {
    let (gain, pitch) = (gs::pack_half(gain), gs::pack_half(pitch));
    REMOTER.with_borrow_mut(|r| {
        drain_tile_remote(lvl, r);
        let (actor_id, exclude) = if let Some(&index) = r.players.get(&id) {
            let others = !key.starts_with("EndOfLevel") && !key.starts_with("Pickup") && !key.starts_with("Weapon");
            (index as u32, others.then_some(index))
        } else if let Some(x) = r.remoting.get(&id) {
            (x.remote_id, None)
        } else {
            // not fully created yet, tried again in `OnBeginFrame()`
            r.pending_sfx.push((id, key.to_string(), gain, pitch));
            return;
        };
        r.outbox.push((sp::PLAY_SFX, sfx_packet(actor_id, key, gain, pitch), exclude, false));
    });
}

/// `Player::AmmoToWire()`
fn ammo_to_wire(ammo: u32) -> u16 {
    if ammo == u32::MAX { u16::MAX } else { ammo.min(u16::MAX as u32 - 1) as u16 }
}

/// `WriteCarryOver()`
fn write_carry_over(c: &jazz2_core::actors::player::PlayerCarryOver) -> Vec<u8> {
    let mut w = resnet::codec::Writer::new();
    w.u8(c.current_weapon as u8).u8(c.lives).u8(c.food_eaten).var_i32(c.score);
    for g in c.gems {
        w.var_i32(g as i32);
    }
    for a in c.ammo {
        w.u16(ammo_to_wire(a));
    }
    for u in c.weapon_upgrades {
        w.u8(u);
    }
    w.buf
}

fn sfx_packet(actor_id: u32, key: &str, gain: u16, pitch: u16) -> Vec<u8> {
    let mut w = resnet::codec::Writer::new();
    // SfxFlags (3.9.0): none
    w.var_u32(actor_id).u8(0).u16(gain).u16(pitch).str_var(key.as_bytes());
    w.buf
}

/// `InitializeCreateRemoteActorPacket()`, or the `CreateMirroredActor` packet of `AddActor()`
fn create_packet(lvl: &Level, a: &mut jazz2_core::actors::DynActor, remote_id: u32, mirrored: bool) -> Option<(u8, Vec<u8>)> {
    if mirrored {
        let (x, y) = a.base().origin_tile;
        let t = *lvl.events.tile(x, y);
        if t.event == jazz2_core::event_type::EventType::EMPTY {
            return None;
        }
        let mut w = resnet::codec::Writer::new();
        w.var_u32(remote_id).var_u32(t.event.0 as u32);
        w.bytes(&t.event_params);
        w.var_u32(t.event_flags).var_i32(x).var_i32(y).var_i32(a.base().renderer.layer as i32);
        Some((sp::CREATE_MIRRORED_ACTOR, w.buf))
    } else {
        let remoted = a.illuminated_state_remoted();
        let mut v = actor_view(a);
        if !remoted {
            v.state &= !state::ILLUMINATED;
        }
        Some((sp::CREATE_REMOTE_ACTOR, gs::write::create_remote_actor(remote_id, &v)))
    }
}

pub fn active() -> bool {
    SERVER.with(|s| s.borrow().is_some())
}

/// The end of `MpLevelHandler::OnEndFrame()`: a server with no players sleeps 500 ms a frame, so the loop
/// runs a frame every 500 ms then (see `frame_time_mult()`). The C++ network thread keeps serving the peers
/// meanwhile; `pump()` does that here.
pub fn idle() -> bool {
    SERVER.with(|s| s.borrow().as_ref().is_some_and(|s| s.slept))
}

/// `InitializeRequiredAssets()`: the level (in the 3.9.0 layout), the tile sets it uses (main set first, then
/// the extra ones, as `TileMap::GetUsedTileSetPaths()`) and its music; a set or song not found is left out
fn required_assets(dir: &Path, level: &str) -> Result<Vec<RequiredAsset>, String> {
    let (raw, wire) = level_file(dir, level)?;
    let mut out = vec![RequiredAsset::new(asset_kind::LEVEL, level, wire)];
    let lv = jazz2_core::content::level::read_level(&raw, Default::default()).map_err(|e| format!("{level}: {e:?}"))?;
    let paths = jazz2_core::content::ContentPaths::portable(dir);
    let sets = std::iter::once(lv.default_tileset.as_str()).chain(lv.extra_tilesets.iter().map(|t| t.name.as_str()));
    for set in sets.filter(|s| !s.is_empty()) {
        let file = format!("{set}.j2t");
        let found = [dir.join("Content").join("Tilesets").join(&file), paths.cache.join("Tilesets").join(&file)].into_iter().find(|p| p.is_file());
        if let Some(data) = found.and_then(|p| std::fs::read(p).ok()) {
            out.push(RequiredAsset::new(asset_kind::TILE_SET, set, data));
        }
    }
    if !lv.music_path.is_empty() {
        if let Some(data) = music_file(dir, &lv.music_path).and_then(|p| std::fs::read(p).ok()) {
            out.push(RequiredAsset::new(asset_kind::MUSIC, &lv.music_path, data));
        }
    }
    Ok(out)
}

/// `GetAssetFullPath(AssetType::Music)`: `Content/Music/<path>`, then `Source/<path>` case-insensitively
fn music_file(dir: &Path, path: &str) -> Option<PathBuf> {
    let c = dir.join("Content").join("Music").join(path);
    if c.is_file() {
        return Some(c);
    }
    let want = path.to_lowercase();
    std::fs::read_dir(dir.join("Source")).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == want))
}

/// The level file of `level` ("unknown/battle1") in the game's Cache: as stored, and as it goes out to clients
fn level_file(dir: &Path, level: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let rel = format!("{}.j2l", level.trim_end_matches(".j2l"));
    let paths = jazz2_core::content::ContentPaths::portable(dir);
    let path = paths.cache.join("Episodes").join(&rel);
    let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !resnet::level_wire::is_level(&data) {
        return Err(format!("{}: not a level of this game", path.display()));
    }
    let wire = resnet::level_wire::to_wire(&data).ok_or_else(|| format!("{}: the level cannot be sent in the 3.9.0 layout", path.display()))?;
    Ok((data, wire))
}

/// `InitializeLoadLevelPacket()`
fn load_level_packet(cfg: &ServerConfiguration, level_name: &str, state: u8) -> LoadLevel {
    let mut flags = 0u32;
    if cfg.reforged_gameplay {
        flags |= 0x01;
    }
    if cfg.allow_ledge_climb {
        flags |= 0x02;
    }
    if cfg.elimination {
        flags |= 0x04;
    }
    if cfg.enable_spectate {
        flags |= 0x08;
    }
    if cfg.player_stacking {
        flags |= 0x10;
    }
    LoadLevel {
        flags,
        level_state: state,
        game_mode: cfg.game_mode,
        last_exit_type: 0,
        level_name: level_name.as_bytes().to_vec(),
        initial_health: cfg.initial_player_health,
        max_game_time_secs: cfg.max_game_time_secs,
        total_kills: cfg.total_kills,
        total_laps: cfg.total_laps,
        total_treasure: cfg.total_treasure_collected,
        allowed_player_types: cfg.allowed_player_types,
    }
}

/// Opens the server from its JSON config; returns the level to start ("unknown/battle1")
pub fn start(dir: &Path, config_path: &Path) -> Result<String, String> {
    let mut cfg = ServerConfiguration::load(config_path)?;
    let mut rng = initial_rng();
    let level = cfg.prepare(&mut rng)?;
    RNG.with(|r| *r.borrow_mut() = Some(rng));
    let files = jazz2_core::content::ContentFiles::new(jazz2_core::content::ContentPaths::portable(dir));
    if jazz2_core::content::metadata::Resources::new(&files).metadata("Interactive/PlayerJazz").is_none() {
        return Err(format!("player metadata not found: is the Content folder missing from {}?", dir.display()));
    }
    let assets = required_assets(dir, &level)?;
    let mut server_id = [0u8; 14];
    for (i, b) in cfg.server_name.bytes().take(14).enumerate() {
        server_id[i] = b;
    }
    let ids = |l: &[(String, String)]| l.iter().filter_map(|(k, _)| res_config::parse_uuid(k)).collect::<std::collections::HashSet<_>>();
    let net_cfg = ServerConfig {
        port: cfg.server_port,
        max_players: cfg.max_player_count as usize,
        password: cfg.server_password.as_bytes().to_vec(),
        server_id,
        admins: ids(&cfg.admin_ids),
        whitelist: ids(&cfg.whitelist_ids),
        banned: ids(&cfg.banned_ids),
        banned_ips: cfg.banned_ips.iter().filter_map(|(k, _)| k.parse::<std::net::IpAddr>().ok()).map(resnet::server::canonical_ip).collect(),
        ..Default::default()
    };
    let net = Server::bind(net_cfg, assets, load_level_packet(&cfg, &level, level_state::INITIAL_UPDATE_PENDING)).map_err(|e| format!("port {}: {e}", cfg.server_port))?;
    eprintln!("res-server: \"{}\" on UDP port {}, {} ({} in the playlist)", cfg.server_name, net.local_port(), level, cfg.playlist.len());
    SERVER.with(|s| {
        *s.borrow_mut() = Some(State {
            net,
            cfg,
            dir: dir.to_path_buf(),
            round_results: Vec::new(),
            team_kills: [0; 4],
            level_change: None,
            level_name: level.clone(),
            level_state: level_state::INITIAL_UPDATE_PENDING,
            game_time_left: 0.0,
            waiting_for_player_count: 0,
            active_boss_health: -1,
            active_boss_max_health: 0,
            scoreboard_sync_time: 0.0,
            recalc_position_time: 0.0,
            controllable_external: true,
            music_default_path: String::new(),
            peers: std::collections::BTreeMap::new(),
            frames: 0,
            updates_sent: 0,
            update_time: 1.0,
            time_mults: [1.0; 3],
            slept: false,
            time_mult: 1.0,
            force_resync: true,
            removed_local: false,
            status: std::env::var_os("JJADMIN_STATUS").filter(|s| !s.is_empty()).map(PathBuf::from),
            status_at: Instant::now(),
            enqueued_playlist_change: false,
            admin_traffic: HashMap::new(),
            console: start_console(),
            debug_shots: 0,
            overtime_time_left: 0.0,
            overtime_started: false,
            race_finished_count: 0,
            round_started_frames: 0.0,
            pending: Vec::new(),
            ctf_flags: Vec::new(),
            ctf_captures: [0; 4],
            auto_weight_treasure: false,
            total_treasure_count: 0,
            race: Default::default(),
            enable_spawning: true,
            limit_camera: (0, 0),
            active_poll: vote::NONE,
            active_poll_time_left: 0.0,
            config_path: config_path.to_path_buf(),
            start_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
            frame_started: Instant::now(),
            last_frame_ms: 0.0,
            shared: Rc::new(RefCell::new(Shared {
                enable_spawning: true,
                end_of_episode: false,
                fade_out: None,
                ..Default::default()
            })),
        })
    });
    jazz2_core::level::set_multiplayer_spawns(true);
    Ok(level)
}

/// `Random()` of a dedicated server: `JAZZ2_SEED` (tests, and the C++ server run with the same seed starts
/// the same way: its fresh config makes two UUIDs, four draws), else the clock (`Application::InitCommon()`)
pub fn server_rng() -> jazz2_core::random::RandomGenerator {
    RNG.with(|r| r.borrow_mut().take()).unwrap_or_else(initial_rng)
}

thread_local! {
    /// The server's `Random()` from `start()` (the playlist shuffle drew from it) until the level takes it
    static RNG: RefCell<Option<jazz2_core::random::RandomGenerator>> = const { RefCell::new(None) };
}

fn initial_rng() -> jazz2_core::random::RandomGenerator {
    use jazz2_core::random::RandomGenerator;
    match std::env::var("JAZZ2_SEED").ok().and_then(|v| v.parse::<u64>().ok()) {
        Some(seed) => {
            let mut r = RandomGenerator::with_seed(seed);
            for _ in 0..4 {
                r.next_u32();
            }
            r
        }
        None => {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(1);
            RandomGenerator::new(t, t.rotate_left(17))
        }
    }
}

/// The level to load next, when the server changes level (`HandleLevelChange()`); the players start
/// without one, and [`attach`] follows once it is loaded
pub fn take_level_change(lvl: &mut Level) -> Option<jazz2_core::game::LevelInit> {
    let name = SERVER.with(|s| s.borrow_mut().as_mut().and_then(|s| s.take_level_change(lvl)))?;
    let reforged = SERVER.with(|s| s.borrow().as_ref().map(|s| s.cfg.reforged_gameplay)).unwrap_or(true);
    let mut init = jazz2_core::game::LevelInit::new_game(&name, 0);
    init.players.clear();
    init.is_reforged = reforged;
    Some(init)
}

/// The time multiplier of the frame about to run (1.0 without a server)
pub fn begin_frame(lvl: &mut Level) -> f32 {
    SERVER.with(|s| {
        s.borrow_mut().as_mut().map(|s| {
            s.run_console(lvl);
            s.run_pending_callbacks(lvl);
            s.frame_time_mult()
        })
    })
    .unwrap_or(1.0)
}

/// Between the frames of an idle server: the network only
pub fn pump(lvl: &mut Level) {
    SERVER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.poll_network(lvl);
        }
    });
}

/// After each level frame
pub fn tick(lvl: &mut Level) {
    SERVER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.tick(lvl);
        }
    });
}

/// What clients see of an actor that is not a player (drawn: the headless core keeps no draw flag for them)
fn actor_view(a: &mut dyn Actor) -> ActorView {
    player_view(a)
}

/// `ActorShouldBeMirrored()`: actors without an animation (lights, ambient sounds) and the ones clients make
/// from the event themselves
fn should_be_mirrored(a: &mut dyn Actor) -> bool {
    use jazz2_core::actors::{bridge, bumper, environment, moving_platform, pole};
    let b = a.base();
    if b.current_animation.is_none() && b.current_transition.is_none() {
        return true;
    }
    let any = a.as_any();
    any.is::<environment::SteamNote>()
        || any.is::<pole::Pole>()
        || any.is::<environment::SwingingVine>()
        || any.is::<bridge::Bridge>()
        || any.is::<moving_platform::MovingPlatform>()
        || any.is::<bumper::PinballBumper>()
        || any.is::<bumper::PinballPaddle>()
        || any.is::<bumper::SpikeBall>()
}

/// What clients see of a player actor
fn player_view(a: &mut dyn Actor) -> ActorView {
    let draw = a.as_any().downcast_ref::<Player>().map(|p| p.draw_enabled).unwrap_or(a.base().renderer.draw_enabled);
    // `OnEmitRemotedLights()`
    let mut lights = Vec::new();
    a.emit_remoted_lights(&mut lights);
    let lights = lights
        .iter()
        .map(|l| gs::RemoteLight { x: l.pos.x, y: l.pos.y, intensity: l.intensity, brightness: l.brightness, radius_near: l.radius_near, radius_far: l.radius_far })
        .collect();
    let b = a.base();
    let anim = match (b.current_transition, b.current_animation) {
        (Some(t), _) => b.transition_metadata.as_ref().or(b.metadata.as_ref()).and_then(|m| m.animations.get(t)).map(|x| x.state),
        (None, Some(i)) => b.metadata.as_ref().and_then(|m| m.animations.get(i)).map(|x| x.state),
        _ => None,
    };
    ActorView {
        pos: (b.pos.x, b.pos.y),
        layer: b.renderer.layer as i32,
        state: b.state,
        metadata: b.metadata.as_ref().map(|m| m.path.replace('\\', "/")).unwrap_or_default(),
        anim: anim.unwrap_or(0) as u32,
        rotation: b.renderer.rotation,
        scale: b.renderer.scale,
        renderer: b.renderer.renderer_type,
        blend: b.renderer.blend,
        draw,
        paused: b.renderer.anim_paused,
        flip_x: b.has(state::IS_FACING_LEFT),
        flip_y: b.renderer.flip_y,
        lights,
    }
}

impl State {
    fn send(&mut self, peer: usize, ch: u8, ty: u8, data: &[u8]) {
        let delivery = if ch == channel::UNRELIABLE_UPDATES { enet::Delivery::Unreliable } else { enet::Delivery::Reliable };
        let _ = self.net.send(peer, ch, ty, data, delivery);
    }

    /// To every connected peer but `skip`, whatever its stage (`SendTo(peer != otherPeer)`)
    fn send_to_others(&mut self, skip: usize, ch: u8, ty: u8, data: &[u8]) {
        let to: Vec<usize> = self.net.peers.keys().copied().filter(|p| *p != skip).collect();
        for p in to {
            self.send(p, ch, ty, data);
        }
    }

    /// `PeerSetProperty` Connected (1) or Disconnected (2): the peer's id and name
    fn peer_property(kind: u8, peer: usize, name: &str) -> Vec<u8> {
        let mut w = resnet::codec::Writer::new();
        let n = name.len().min(255);
        w.u8(kind).var_u64(peer as u64).u8(n as u8);
        w.buf.extend_from_slice(&name.as_bytes()[..n]);
        w.buf
    }

    /// To every peer at `min` or later
    fn broadcast(&mut self, min: PeerLevel, skip: Option<usize>, ch: u8, ty: u8, data: &[u8]) {
        let to: Vec<usize> = self.peers.iter().filter(|(p, d)| d.level >= min && Some(**p) != skip).map(|(p, _)| *p).collect();
        for p in to {
            self.send(p, ch, ty, data);
        }
    }

    /// The network, until nothing is waiting
    fn poll_network(&mut self, lvl: &mut Level) {
        for _ in 0..512 {
            match self.net.poll(Duration::ZERO) {
                Ok(Some(e)) => self.on_event(lvl, e),
                Ok(None) => break,
                Err(e) => {
                    eprintln!("res-server: {e}");
                    break;
                }
            }
        }
    }

    fn tick(&mut self, lvl: &mut Level) {
        lvl.online_server = true;
        if !self.removed_local {
            // the level comes up with the single-player game's player 0; a server has none of its own
            // (`FindFreePlayerId()` keeps index 0 for it)
            for id in std::mem::take(&mut lvl.players) {
                if let Some(a) = lvl.actor(id) {
                    a.base_mut().state |= state::IS_DESTROYED;
                }
            }
            self.removed_local = true;
            // MpLevelHandler: the server's hooks and rules for the level's players
            lvl.server = Some(Box::new(Hooks(self.shared.clone())));
            lvl.friendly_fire = self.cfg.friendly_fire;
            lvl.player_stacking = self.cfg.player_stacking;
            lvl.pickup_respawn_secs = self.cfg.pickup_respawn_secs;
            lvl.fast_ammo_respawn = self.cfg.fast_ammo_respawn;
            lvl.fast_powerup_respawn = self.cfg.fast_powerup_respawn;
            self.music_default_path = lvl.music_path.clone();
            // AttachComponents(): the treasure in the level (`GetTreasureWeight()` per gem; a giant gem counts as
            // 8 red, a ring as its gem count, crates and barrels as their content) and the race track
            self.auto_weight_treasure = self.cfg.total_treasure_collected == 0;
            self.total_treasure_count = 0;
            for e in &lvl.events.layout {
                let p = &e.event_params;
                self.total_treasure_count += match e.event {
                    EventType::GEM => treasure_weight(p[0] & 0x03),
                    EventType::GEM_GIANT => 8 * treasure_weight(0),
                    EventType::GEM_RING => (if p[0] > 0 { p[0] as u32 } else { 8 }) * treasure_weight(0),
                    EventType::CRATE_GEM | EventType::BARREL_GEM => {
                        p[0] as u32 * treasure_weight(0) + p[1] as u32 * treasure_weight(1) + p[2] as u32 * treasure_weight(2) + p[3] as u32 * treasure_weight(3)
                    }
                    _ => 0,
                };
            }
            self.race = Default::default();
            if matches!(self.cfg.game_mode, mode::RACE | mode::TEAM_RACE) {
                self.race.build(lvl);
            }
            let mut sh = self.shared.borrow_mut();
            // `_levelState == Running`, set by the state machine
            sh.running = self.level_state == level_state::RUNNING;
            sh.elimination = self.cfg.elimination;
            sh.total_kills = self.cfg.total_kills;
            sh.spawn_invulnerable_secs = self.cfg.spawn_invulnerable_secs;
            sh.spawn_points = lvl.events.mp_spawn_points.clone();
            sh.spawn_teams = lvl.events.mp_spawn_point_teams.clone();
            sh.mode = self.cfg.game_mode;
        }
        lvl.online_mode = self.cfg.game_mode;
        self.frames += 1;
        self.sync_treasure();
        self.flush_remoting(lvl);
        self.poll_network(lvl);
        // `PressedKeysLast` follows `PressedKeys` once a frame, unless a PlayerKeyPress already moved it
        // the idle kick: no key held for `IdleKickTimeSecs`
        let now = Instant::now();
        self.last_frame_ms = now.duration_since(self.frame_started).as_secs_f32() * 1000.0;
        self.frame_started = now;
        let idle_kick = self.cfg.idle_kick_time_secs as i32;
        let time_mult = self.time_mult;
        let mut idle: Vec<usize> = Vec::new();
        for (peer, d) in self.peers.iter_mut() {
            if let Some((index, _)) = d.player {
                if d.keys_frame != self.frames {
                    d.keys_frame = self.frames;
                    let i = &mut lvl.inputs[index as usize];
                    i.pressed_last = i.pressed;
                }
                if lvl.inputs[index as usize].pressed == 0 {
                    d.idle_frames += time_mult;
                    if idle_kick > 0 && idle_kick <= (d.idle_frames / FRAMES_PER_SECOND) as i32 {
                        d.idle_frames = 0.0;
                        idle.push(*peer);
                    }
                } else {
                    d.idle_frames = 0.0;
                }
            }
        }
        for peer in idle {
            eprintln!("res-server: kicking [{peer}]: idle");
            self.net.kick(peer, resnet::packets::Reason::Idle);
        }
        if std::env::var_os("RES_DEBUG").is_some() {
            for i in 0..lvl.actor_count() {
                let id = lvl.actors[i];
                if lvl.actor_ref(id).is_some_and(|a| a.shot_owner().is_some()) {
                    self.debug_shots += 1;
                }
            }
        }
        if self.frames % 60 == 0 && std::env::var_os("RES_DEBUG").is_some() {
            let shots = std::mem::take(&mut self.debug_shots);
            let pl: Vec<String> = self.peers.values().filter_map(|d| d.player).map(|(i, id)| {
                let fire = lvl.inputs[i as usize].pressed & (1 << jazz2_core::level::action::FIRE) != 0;
                match lvl.actor_ref(id).and_then(|a| a.as_any_ref().downcast_ref::<Player>()) {
                    Some(p) => format!("{i}: {:.0},{:.0} hp {} fire {fire} w {} ammo {} st {:x}", p.base.pos.x, p.base.pos.y, p.base.health, p.current_weapon, p.weapon_ammo[p.current_weapon], p.base.state),
                    None => format!("{i}: gone"),
                }
            }).collect();
            eprintln!("res-debug: frame {} shots {shots} | {}", self.frames, pl.join(" | "));
        }
        self.drain_events(lvl);
        self.end_frame(lvl);
        self.flush_pending_sfx();
        // who plays a player's sounds, for `PlaySfx()` during the next frame
        let players: HashMap<ActorId, u8> = self.peers.values().filter_map(|d| d.player.map(|(i, id)| (id, i as u8))).collect();
        REMOTER.with_borrow_mut(|r| r.players = players);
        if let Some(p) = self.status.clone() {
            if self.status_at.elapsed() >= Duration::from_secs(2) {
                self.status_at = Instant::now();
                self.write_status(lvl, &p);
            }
        }
    }

    /// `OnBeginFrame()`'s pending callbacks: the race finishers MarkRaceFinisher moves to forced spectate
    /// Main.cpp's stdin reader: `/exit` and `/quit` stop the server, other lines are admin commands, and
    /// a line that is not a command goes to everyone as chat from the server
    fn run_console(&mut self, lvl: &mut Level) {
        let lines: Vec<String> = match &self.console {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for line in lines {
            if line == "/exit" || line == "/quit" {
                // `Dispose()`: every peer is told the server stopped
                let peers: Vec<usize> = self.net.peers.keys().copied().collect();
                for p in peers {
                    self.net.kick(p, resnet::packets::Reason::ServerStopped);
                }
                self.net.host.flush();
                std::process::exit(0);
            }
            if !self.process_command(lvl, CONSOLE, &line, true) && !line.starts_with('/') {
                self.send_message_to_all_as(&line, true);
            }
        }
    }

    fn run_pending_callbacks(&mut self, lvl: &mut Level) {
        for c in std::mem::take(&mut self.pending) {
            match c {
                Pending::Spectate(index) => {
                    let peer = self.peers.iter().find(|(_, d)| d.player.map(|p| p.0) == Some(index) && d.spectating == spectate::NONE).map(|(p, _)| *p);
                    if let Some(peer) = peer {
                        self.set_player_spectate_mode(lvl, peer, spectate::FORCED);
                    }
                }
                Pending::TreasureDrop(count, pos) => drop_gems(lvl, pos, count, true),
                Pending::SendLevelState => self.send_level_state_to_all_players(),
                Pending::CheckGameEnds => {
                    self.sync_treasure();
                    self.check_game_ends(lvl);
                }
                Pending::Rebalance => self.rebalance_teams(lvl, false),
                Pending::Kill(peer) => {
                    if let Some((_, id)) = self.peers.get(&peer).and_then(|d| d.player) {
                        self.kill_player(lvl, id);
                    }
                }
                Pending::ChangeCharacter(peer, index, ty) => self.change_character(lvl, peer, index, ty),
                Pending::ChangeTeam(peer, team) => {
                    if self.peers.get(&peer).is_some_and(|d| d.player.is_some()) {
                        if self.change_player_team(lvl, peer, team, false) {
                            let t = res_config::team_name(self.peers[&peer].team);
                            self.send_message(peer, MSG_INFO, &format!("You joined the {t} team"));
                        } else {
                            self.send_message(peer, MSG_WARNING, "Cannot change team right now");
                        }
                    }
                }
            }
        }
    }

    /// The hooks' treasure counts into the peers (the hooks change them during the frame)
    fn sync_treasure(&mut self) {
        let sh = self.shared.borrow();
        for d in self.peers.values_mut() {
            if let Some((index, _)) = d.player {
                d.treasure_collected = sh.treasure.get(&index).copied().unwrap_or(0);
            }
        }
    }

    /// `theApplication().GetTimeMult()`: nCine's `FrameTimer::AddFrame()` filter. A frame is 1.0, or after a
    /// 500 ms sleep `MaxTimeMult` (2.5), so an empty server's level and timers run as the C++'s do.
    fn frame_time_mult(&mut self) -> f32 {
        const MAX_TIME_MULT: f32 = 2.5;
        let x = if self.slept { MAX_TIME_MULT } else { 1.0 };
        let t = &mut self.time_mults;
        let last = t[0];
        t[0] = (t[2] + t[1] + last + x) * 0.25;
        t[2] = t[1];
        t[1] = last;
        self.time_mult = t[0];
        t[0]
    }

    /// `OnEndFrame()`, the server's part after the keys: the scoreboard, the boss health, the timers, the level
    /// state machine on update ticks, then UpdateAllActors and `SynchronizePeers()`
    fn end_frame(&mut self, lvl: &mut Level) {
        let time_mult = self.time_mult;
        if self.active_poll != vote::NONE {
            self.active_poll_time_left -= time_mult;
            if self.active_poll_time_left <= 0.0 {
                self.end_active_poll(lvl);
            }
        }
        if self.overtime_started {
            self.overtime_time_left -= time_mult;
            if self.overtime_time_left <= 0.0 {
                self.check_game_ends(lvl);
            }
        }
        self.scoreboard_sync_time -= time_mult;
        if self.scoreboard_sync_time <= 0.0 {
            self.scoreboard_sync_time = FRAMES_PER_SECOND;
            self.build_scoreboard();
            if is_team_game_mode(self.cfg.game_mode) {
                self.sync_team_scores();
            }
        }
        // GetActiveBossHealth(): bosses are not ported to the server yet, there is none
        let (boss_health, boss_max_health) = (0, 0);
        if boss_health != self.active_boss_health || boss_max_health != self.active_boss_max_health {
            self.active_boss_health = boss_health;
            self.active_boss_max_health = boss_max_health;
            let mut w = resnet::codec::Writer::new();
            w.u8(level_prop::BOSS_HEALTH).var_i32(boss_health).var_i32(boss_max_health);
            self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
        }
        self.update_time -= time_mult;
        self.game_time_left -= time_mult;
        // The C++ tests `< 0` with the real frame time, which the 60 fps limiter keeps a little over 1.0, so
        // it sends every 2nd frame (30 a second). The steps here are exactly 1.0, where `< 0` would make
        // that every 3rd frame.
        if self.update_time <= 0.0 {
            self.update_time = FRAMES_PER_SECOND / UPDATES_PER_SECOND;
            self.level_state_step(lvl);
            if !self.net.peers.is_empty() {
                self.send_updates(lvl);
                self.synchronize_peers(lvl);
            }
        }
        // `if (_isServer && _players.empty()) Thread::Sleep(500)`: the main loop waits (see `idle()`)
        self.slept = self.peers.values().all(|d| d.player.is_none());
    }

    /// The `switch (_levelState)` of `OnEndFrame()` (a dedicated server's branches)
    fn level_state_step(&mut self, lvl: &mut Level) {
        match self.level_state {
            level_state::INITIAL_UPDATE_PENDING => {
                eprintln!("res-server: level \"{}\" is ready", self.level_name);
                // ValidateAssets to the authenticated peers (on the first level resnet sent it at each one's
                // authentication, so there are none)
                for peer in self.net.authenticated_peers() {
                    let _ = self.net.send_validate_assets(peer);
                }
                if self.cfg.game_mode == mode::COOPERATION {
                    self.set_level_state(level_state::RUNNING);
                } else {
                    self.set_level_state(level_state::PRE_GAME);
                    self.game_time_left = self.cfg.pre_game_secs as f32 * FRAMES_PER_SECOND;
                    self.show_alert_to_all_players("\n\nThe game will begin shortly!");
                }
            }
            level_state::PRE_GAME => {
                if self.game_time_left <= 0.0 {
                    let count = self.non_spectate_player_count();
                    if count >= self.cfg.min_player_count as i32 {
                        self.start_countdown(lvl);
                    } else {
                        self.set_level_state(level_state::WAITING_FOR_MIN_PLAYERS);
                        self.waiting_for_player_count = self.cfg.min_player_count as i32 - count;
                    }
                    self.send_level_state_to_all_players();
                }
            }
            level_state::WAITING_FOR_MIN_PLAYERS => {
                if self.waiting_for_player_count <= 0 {
                    self.start_countdown(lvl);
                    self.send_level_state_to_all_players();
                }
            }
            level_state::COUNTDOWN3 => {
                if self.game_time_left <= 0.0 {
                    self.set_level_state(level_state::COUNTDOWN2);
                    self.game_time_left = FRAMES_PER_SECOND;
                    self.send_level_state_to_all_players();
                    self.rollback_level_state(lvl);
                }
            }
            level_state::COUNTDOWN2 => {
                if self.game_time_left <= 0.0 {
                    self.set_level_state(level_state::COUNTDOWN1);
                    self.game_time_left = FRAMES_PER_SECOND;
                    self.send_level_state_to_all_players();
                }
            }
            level_state::COUNTDOWN1 => {
                if self.game_time_left <= 0.0 {
                    self.set_level_state(level_state::RUNNING);
                    self.game_time_left = self.cfg.max_game_time_secs as f32 * FRAMES_PER_SECOND;
                    self.recalc_position_time = RECALC_POSITION_IN_ROUND_INTERVAL;
                    // race times count from here
                    self.round_started_frames = lvl.elapsed_frames;
                    self.set_controllable_to_all_players(lvl, true);
                    self.send_level_state_to_all_players();
                    self.calculate_position_in_round(lvl, true);
                    let secs = self.cfg.spawn_invulnerable_secs as f32 * FRAMES_PER_SECOND;
                    let total_laps = self.cfg.total_laps;
                    let players: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
                    for (peer, index, id) in players {
                        // the player is invulnerable for a short time after starting a round
                        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                            p.set_invulnerability(secs, InvulnerableType::Blinking);
                        }
                        self.drain_events(lvl);
                        let laps = self.peers[&peer].laps;
                        let mut w = resnet::codec::Writer::new();
                        w.u8(player_prop::LAPS).var_u32(index).var_u32(laps).var_u32(total_laps);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                    }
                    self.shared.borrow_mut().running = true;
                }
            }
            level_state::RUNNING => {
                if matches!(self.cfg.game_mode, mode::RACE | mode::TEAM_RACE) {
                    self.recalc_position_time -= 1.0;
                    if self.recalc_position_time <= 0.0 {
                        self.recalc_position_time = RECALC_POSITION_IN_ROUND_INTERVAL;
                        self.calculate_position_in_round(lvl, false);
                    }
                }
                if self.cfg.game_mode == mode::CAPTURE_THE_FLAG {
                    self.update_ctf(lvl);
                }
                if self.cfg.game_mode != mode::COOPERATION && self.cfg.max_game_time_secs > 0 && self.game_time_left <= 0.0 {
                    self.end_game_on_time_out(lvl);
                }
            }
            level_state::ENDING => {
                if self.game_time_left <= 0.0 {
                    self.ending_finished(lvl);
                }
            }
            _ => {}
        }
    }

    /// The `_levelState` change, and the LoadLevel packet resnet sends to the next joiner with it
    fn set_level_state(&mut self, s: u8) {
        self.level_state = s;
        self.net.load_level.level_state = s;
        self.shared.borrow_mut().running = s == level_state::RUNNING;
    }

    /// PreGame or WaitingForMinPlayers -> Countdown3
    fn start_countdown(&mut self, lvl: &mut Level) {
        self.set_level_state(level_state::COUNTDOWN3);
        self.game_time_left = FRAMES_PER_SECOND;
        self.set_controllable_to_all_players(lvl, false);
        self.warp_all_players_to_start(lvl);
        self.synchronize_game_mode();
        self.reset_all_player_stats(lvl);
        eprintln!("res-server: starting round...");
    }

    /// `GetNonSpectatePlayerCount()`
    fn non_spectate_player_count(&self) -> i32 {
        // `_playerType != PlayerType::Spectate`: a spectator's actor is of that type
        self.peers.values().filter(|d| d.player.is_some() && d.spectating & spectate::MASK == spectate::NONE).count() as i32
    }

    /// `SendLevelStateToAllPlayers()`
    fn send_level_state_to_all_players(&mut self) {
        let w = self.level_state_packet();
        self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w);
    }

    fn level_state_packet(&self) -> Vec<u8> {
        let mut w = resnet::codec::Writer::new();
        let v = if self.level_state == level_state::WAITING_FOR_MIN_PLAYERS { self.waiting_for_player_count } else { (self.game_time_left * 100.0) as i32 };
        w.u8(level_prop::STATE).u8(self.level_state).var_i32(v);
        w.buf
    }

    /// `ShowAlertToAllPlayers()`
    fn show_alert_to_all_players(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut w = resnet::codec::Writer::new();
        w.u8(0).str_var(text.as_bytes());
        // every peer past Unknown: only authenticated peers are in the map
        self.broadcast(PeerLevel::Validating, None, channel::MAIN, sp::SHOW_ALERT, &w.buf);
    }

    /// `SetControllableToAllPlayers()`
    fn set_controllable_to_all_players(&mut self, lvl: &mut Level, enable: bool) {
        self.controllable_external = enable;
        let players: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
        for (peer, index, id) in players {
            if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                p.controllable_external = enable;
            }
            let mut w = resnet::codec::Writer::new();
            w.u8(player_prop::CONTROLLABLE).var_u32(index).u8(enable as u8);
            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        }
    }

    /// `WarpAllPlayersToStart()`
    fn warp_all_players_to_start(&mut self, lvl: &mut Level) {
        let players: Vec<(usize, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(_, id)| (*p, id))).collect();
        for (peer, id) in players {
            let team = self.peers[&peer].team;
            let Some(ty) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).map(|p| p.player_type_original) else { continue };
            let pos = self.shared.borrow().spawn_point(lvl, ty, team);
            let Some(mut a) = lvl.take_actor(id) else { continue };
            if let Some(p) = a.as_any().downcast_mut::<Player>() {
                p.set_modifier(lvl, jazz2_core::actors::player::Modifier::None);
                p.set_shield(0, 0.0);
                p.set_dizzy(0.0);
                p.warp_to_position(lvl, Vec2::new(pos.0, pos.1), 0);
                if let Some(o) = p.online.as_mut() {
                    o.can_take_damage = true;
                }
            }
            lvl.put_actor(id, a);
            self.drain_events(lvl);
        }
    }

    /// `BuildCtfBases()`: a flag per team at its CtfBase event, else at one of its spawn points
    fn build_ctf_bases(&mut self, lvl: &mut Level) {
        self.ctf_flags.clear();
        self.ctf_captures = [0; 4];
        if self.cfg.game_mode != mode::CAPTURE_THE_FLAG {
            return;
        }
        let n = self.team_count();
        let mut base: [Option<Vec2>; 4] = [None; 4];
        let ev = &lvl.events;
        for y in 0..ev.height {
            for x in 0..ev.width {
                let e = ev.tile(x, y);
                if e.event == EventType::CTF_BASE {
                    let team = e.event_params[0];
                    if team < n && base[team as usize].is_none() {
                        base[team as usize] = Some(Vec2::new((x * 32) as f32, (y * 32) as f32 - 8.0));
                    }
                }
            }
        }
        for team in 0..n {
            let mut pos = match base[team as usize] {
                Some(p) => p,
                None => {
                    let p = self.shared.borrow().spawn_point(lvl, 1, team);
                    Vec2::new(p.0, p.1)
                }
            };
            // the sprites hang a tile above the ground
            pos.y += 32.0;
            self.ctf_flags.push(CtfFlag { team, base_pos: pos, drop_pos: pos, state: ctf_state::AT_BASE, carrier: u32::MAX });
        }
        self.sync_team_scores();
    }

    /// `UpdateCtf()`: carried flags follow (or drop), touches take or return flags, captures score
    fn update_ctf(&mut self, lvl: &mut Level) {
        if self.ctf_flags.is_empty() || self.level_state != level_state::RUNNING {
            return;
        }
        let mut changed = false;
        let order = self.players_in_order(lvl);
        // (peer, index, pos, health, spectating, team) in `_players` order
        let players: Vec<(usize, u32, Vec2, i32, u8, u8)> = order
            .iter()
            .filter_map(|p| {
                let d = &self.peers[p];
                let (index, id) = d.player?;
                let b = lvl.actor(id)?.base();
                Some((*p, index, b.pos, b.health, d.spectating, d.team))
            })
            .collect();
        for f in self.ctf_flags.iter_mut() {
            if f.state != ctf_state::CARRIED {
                continue;
            }
            match players.iter().find(|x| x.1 == f.carrier && x.4 == spectate::NONE && x.3 > 0) {
                Some(c) => f.drop_pos = c.2,
                None => {
                    f.state = ctf_state::DROPPED;
                    f.carrier = u32::MAX;
                    changed = true;
                }
            }
        }
        let mut alerts = Vec::new();
        for &(peer, index, pos, health, spectating, team) in &players {
            if spectating != spectate::NONE || health <= 0 {
                continue;
            }
            for f in self.ctf_flags.iter_mut() {
                if f.state == ctf_state::CARRIED {
                    continue;
                }
                let at = if f.state == ctf_state::AT_BASE { f.base_pos } else { f.drop_pos };
                let (dx, dy) = (pos.x - at.x, pos.y - at.y);
                if (dx * dx + dy * dy).sqrt() > CTF_TOUCH_RADIUS {
                    continue;
                }
                if f.team != team {
                    f.state = ctf_state::CARRIED;
                    f.carrier = index;
                    alerts.push(format!("\n\n{} took the {} flag!", self.peers[&peer].name, res_config::team_name(f.team)));
                    changed = true;
                } else if f.state == ctf_state::DROPPED {
                    f.state = ctf_state::AT_BASE;
                    alerts.push(format!("\n\nThe {} flag was returned", res_config::team_name(f.team)));
                    changed = true;
                }
            }
            // (the C++ shows each alert as it happens; nothing else is sent in between)
            for a in alerts.drain(..) {
                self.show_alert_to_all_players(&a);
            }
        }
        for i in 0..self.ctf_flags.len() {
            if self.ctf_flags[i].state != ctf_state::CARRIED {
                continue;
            }
            let carrier = self.ctf_flags[i].carrier;
            let Some(&(_, _, pos, _, _, team)) = players.iter().find(|x| x.1 == carrier) else { continue };
            let Some(own) = self.ctf_flags.iter().position(|f| f.team == team) else { continue };
            if self.ctf_flags[own].state != ctf_state::AT_BASE {
                continue;
            }
            let b = self.ctf_flags[own].base_pos;
            let (dx, dy) = (pos.x - b.x, pos.y - b.y);
            if (dx * dx + dy * dy).sqrt() <= CTF_TOUCH_RADIUS {
                if (team as usize) < self.ctf_captures.len() {
                    self.ctf_captures[team as usize] += 1;
                }
                let f = &mut self.ctf_flags[i];
                f.state = ctf_state::AT_BASE;
                f.carrier = u32::MAX;
                let taken = f.team;
                self.show_alert_to_all_players(&format!("\n\n{} team captured the {} flag!", res_config::team_name(team), res_config::team_name(taken)));
                changed = true;
                self.check_game_ends(lvl);
            }
        }
        if changed {
            self.sync_team_scores();
        }
    }

    /// `DropCtfFlag()`: the flag a dead player carried drops where they fell
    fn drop_ctf_flag(&mut self, index: u32, pos: Vec2) {
        for i in 0..self.ctf_flags.len() {
            let f = &mut self.ctf_flags[i];
            if f.state == ctf_state::CARRIED && f.carrier == index {
                f.state = ctf_state::DROPPED;
                f.carrier = u32::MAX;
                f.drop_pos = pos;
                let team = f.team;
                self.show_alert_to_all_players(&format!("\n\nThe {} flag was dropped", res_config::team_name(team)));
                self.sync_team_scores();
            }
        }
    }

    /// `ResetAllPlayerStats()` (the parts of the ported modes)
    fn reset_all_player_stats(&mut self, lvl: &mut Level) {
        let health = initial_health(&self.cfg);
        // the same handler runs the next round of the level: no stale overtime
        self.overtime_started = false;
        self.overtime_time_left = 0.0;
        self.race_finished_count = 0;
        self.round_results.clear();
        self.team_kills = [0; 4];
        self.shared.borrow_mut().deaths.clear();
        let peers: Vec<usize> = self.peers.keys().copied().collect();
        for peer in peers {
            let d = self.peers.get_mut(&peer).unwrap();
            d.position_in_round = 0;
            d.deaths = 0;
            d.kills = 0;
            d.laps = 0;
            d.treasure_collected = 0;
            if let Some((index, _)) = d.player {
                self.shared.borrow_mut().treasure.insert(index, 0);
            }
            let d = self.peers.get_mut(&peer).unwrap();
            d.race_finish_order = 0;
            d.race_finish_frames = 0.0;
            d.race_progress = 0.0;
            let Some((index, id)) = d.player else { continue };
            if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                p.reset_inventory_for_round();
                p.base.health = health;
            }
            let mut w = resnet::codec::Writer::new();
            w.var_u32(index);
            self.send(peer, channel::MAIN, sp::PLAYER_RESET_PROPERTIES, &w.buf);
            let mut w = resnet::codec::Writer::new();
            w.u8(player_prop::HEALTH).var_u32(index).var_i32(health);
            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        }
        // forced spectators (a race finisher, the eliminated, a mid-round joiner) play the new round; those
        // who asked to spectate keep spectating
        let revive: Vec<usize> = self.peers.iter().filter(|(_, d)| d.player.is_some() && d.spectating & spectate::MASK == spectate::FORCED).map(|(p, _)| *p).collect();
        for peer in revive {
            self.set_player_spectate_mode(lvl, peer, spectate::NONE);
        }
        if self.cfg.game_mode == mode::CAPTURE_THE_FLAG {
            self.build_ctf_bases(lvl);
        }
    }

    /// `RollbackLevelState()`
    fn rollback_level_state(&mut self, lvl: &mut Level) {
        lvl.rollback_level_state_mp();
        // the events it spawned went out from AddActor() in the C++, before the tile map
        self.flush_remoting(lvl);
        let mut w = Vec::new();
        lvl.tile_map.serialize_resumable(&mut w);
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::SYNC_TILE_MAP, &w);
    }

    /// `CalculatePositionInRound()`
    fn calculate_position_in_round(&mut self, lvl: &mut Level, force_send: bool) {
        let m = self.cfg.game_mode;
        if m == mode::UNKNOWN || m == mode::COOPERATION {
            return;
        }
        let mut sorted: Vec<(usize, u32)> = Vec::new();
        let mut dead: Vec<(usize, u32)> = Vec::new();
        for peer in self.players_in_order(lvl) {
            let finished = self.peers[&peer].race_finish_order != 0;
            // a finisher is in forced spectate, but keeps their finishing order as the position
            if self.peers[&peer].spectating != spectate::NONE && !finished {
                continue;
            }
            let points = match m {
                mode::BATTLE => self.peers[&peer].kills,
                mode::RACE | mode::TEAM_RACE => {
                    if finished {
                        self.peers[&peer].race_finish_order
                    } else {
                        // a fixed penalty per unfinished lap (capped), then the distance still to go
                        let d = &self.peers[&peer];
                        let total = self.cfg.total_laps.max(1);
                        let laps_left = if d.laps < total { total - d.laps } else { 1 };
                        let penalty = laps_left.min(90) * (u32::MAX / 100);
                        let pos = d.player.and_then(|(_, id)| lvl.actor(id)).map(|a| (a.base().pos.x, a.base().pos.y)).unwrap_or((0.0, 0.0));
                        if self.race.is_ordered && self.race.ordered.len() >= 2 {
                            let (progress, length) = self.race.progress(pos, d.race_progress);
                            self.peers.get_mut(&peer).unwrap().race_progress = progress;
                            let remaining = length - progress;
                            ((if remaining < 0.0 { 0.0 } else { remaining }) as u32).wrapping_add(penalty)
                        } else {
                            // no usable track: the nearest checkpoint
                            let mut nearest = f32::MAX;
                            for &(cx, cy) in &self.race.checkpoints {
                                let (dx, dy) = (pos.0 - (cx * 32) as f32, pos.1 - (cy * 32) as f32);
                                let length = (dx * dx + dy * dy).sqrt();
                                if nearest > length {
                                    nearest = length;
                                }
                            }
                            (if nearest < f32::MAX { nearest as u32 } else { 0 }).wrapping_add(penalty)
                        }
                    }
                }
                mode::TREASURE_HUNT => self.peers[&peer].treasure_collected,
                _ => 0,
            };
            let d = &self.peers[&peer];
            if self.cfg.elimination && d.deaths >= self.cfg.total_kills && !finished {
                dead.push((peer, points));
            } else {
                sorted.push((peer, points));
            }
        }
        // nCine::sort is pdqsort: insertion sort (stable) below 24 elements
        if matches!(m, mode::RACE | mode::TEAM_RACE) {
            sorted.sort_by(|a, b| a.1.cmp(&b.1));
            dead.sort_by(|a, b| a.1.cmp(&b.1));
        } else {
            sorted.sort_by(|a, b| b.1.cmp(&a.1));
            dead.sort_by(|a, b| b.1.cmp(&a.1));
        }
        let mut changed = false;
        let mut current = 1u32;
        let mut prev = 0u32;
        for list in [&sorted, &dead] {
            for (i, &(peer, points)) in list.iter().enumerate() {
                let pos = if points == 0 {
                    0
                } else if i > 0 && points == list[i - 1].1 {
                    prev
                } else {
                    prev = current;
                    current
                };
                current += 1;
                let d = self.peers.get_mut(&peer).unwrap();
                if d.points_in_round != points || d.position_in_round != pos {
                    d.points_in_round = points;
                    d.position_in_round = pos;
                    changed = true;
                }
            }
        }
        if changed || force_send {
            let mut w = resnet::codec::Writer::new();
            w.var_u32((sorted.len() + dead.len()) as u32);
            for &(peer, _) in sorted.iter().chain(dead.iter()) {
                let d = &self.peers[&peer];
                w.var_u32(d.player.map(|p| p.0).unwrap_or(0)).var_u32(d.position_in_round).var_u32(d.points_in_round);
            }
            self.broadcast(PeerLevel::Validating, None, channel::MAIN, sp::UPDATE_POSITIONS_IN_ROUND, &w.buf);
        }
    }

    /// `BuildScoreboard()`: the SyncScoreboard packet
    fn build_scoreboard(&mut self) {
        let m = self.cfg.game_mode;
        let mut w = resnet::codec::Writer::new();
        let list: Vec<&Peer> = self.peers.values().filter(|d| d.player.is_some()).collect();
        w.var_u32(list.len() as u32);
        let rtts: Vec<i32> = self.peers.iter().filter(|(_, d)| d.player.is_some()).map(|(p, _)| self.net.host.peer_rtt(*p) as i32).collect();
        for (d, rtt) in list.iter().zip(rtts) {
            let extra = match m {
                mode::RACE | mode::TEAM_RACE => d.laps,
                mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT => d.treasure_collected,
                _ => 0,
            };
            w.var_u32(d.player.map(|p| p.0).unwrap_or(0)).u8(d.team).var_u32(d.kills).var_u32(d.deaths).var_u32(d.points).var_u32(extra).var_i32(rtt);
            w.str_var(d.name.as_bytes());
        }
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::SYNC_SCOREBOARD, &w.buf);
    }

    /// `SyncTeamScores()`: the team scores, and in CTF each team's flag (state, base, drop point, carrier)
    fn sync_team_scores(&mut self) {
        if !is_team_game_mode(self.cfg.game_mode) {
            return;
        }
        let n = self.team_count();
        let mut w = resnet::codec::Writer::new();
        w.u8(n);
        for team in 0..n {
            w.var_u32(self.team_score(team));
        }
        let ctf = self.cfg.game_mode == mode::CAPTURE_THE_FLAG;
        w.u8(ctf as u8);
        if ctf {
            for team in 0..n {
                let f = self.ctf_flags.iter().find(|f| f.team == team);
                let (st, base, drop, carrier) = match f {
                    Some(f) => (f.state, f.base_pos, f.drop_pos, if f.state == ctf_state::CARRIED { f.carrier } else { 0 }),
                    None => (ctf_state::AT_BASE, Vec2::default(), Vec2::default(), 0),
                };
                w.u8(st).var_i32(base.x as i32).var_i32(base.y as i32).var_i32(drop.x as i32).var_i32(drop.y as i32).var_u32(carrier);
            }
        }
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::SYNC_TEAM_SCORES, &w.buf);
    }

    /// `GetTeamScore()`
    fn team_score(&self, team: u8) -> u32 {
        match self.cfg.game_mode {
            mode::CAPTURE_THE_FLAG => self.ctf_captures.get(team as usize).copied().unwrap_or(0),
            mode::TEAM_BATTLE => self.team_kills.get(team as usize).copied().unwrap_or(0),
            m => self
                .peers
                .values()
                .filter(|d| d.player.is_some() && d.team == team)
                .map(|d| match m {
                    mode::TEAM_RACE => d.laps,
                    mode::TEAM_TREASURE_HUNT => d.treasure_collected,
                    _ => d.kills,
                })
                .sum(),
        }
    }

    /// `_players` as peers, in the level's order
    fn players_in_order(&self, lvl: &Level) -> Vec<usize> {
        let mut v: Vec<(usize, usize)> = self
            .peers
            .iter()
            .filter_map(|(p, d)| d.player.map(|(_, id)| (lvl.players.iter().position(|&x| x == id).unwrap_or(usize::MAX), *p)))
            .collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect()
    }

    /// `CheckGameEnds()`: Battle and TeamBattle through their `IGameMode`, the rest by the host's checks
    fn check_game_ends(&mut self, lvl: &mut Level) {
        if self.level_state != level_state::RUNNING {
            return;
        }
        self.calculate_position_in_round(lvl, false);
        self.sync_team_scores();
        let (kills, elim) = (self.cfg.total_kills, self.cfg.elimination);
        let order = self.players_in_order(lvl);
        let spectating = |d: &Peer| d.spectating != spectate::NONE;
        match self.cfg.game_mode {
            mode::COOPERATION => {}
            mode::BATTLE => {
                if elim {
                    let alive: Vec<usize> = order.iter().copied().filter(|p| !spectating(&self.peers[p]) && self.peers[p].deaths < kills).collect();
                    if alive.len() <= 1 {
                        self.end_game(lvl, alive.last().copied());
                    }
                } else if let Some(&p) = order.iter().find(|p| !spectating(&self.peers[p]) && self.peers[p].kills >= kills) {
                    self.end_game(lvl, Some(p));
                }
            }
            mode::TEAM_BATTLE => {
                let n = self.team_count();
                if elim {
                    let mut alive = [false; 4];
                    for p in &order {
                        let d = &self.peers[p];
                        if spectating(d) || d.team >= n {
                            continue;
                        }
                        if d.deaths < kills {
                            alive[d.team as usize] = true;
                        }
                    }
                    let alive_teams: Vec<u8> = (0..n).filter(|&t| alive[t as usize]).collect();
                    if alive_teams.len() <= 1 {
                        self.end_game_with_team(lvl, alive_teams.last().copied().unwrap_or(0));
                    }
                } else if let Some(team) = (0..n).find(|&t| self.team_score(t) >= kills) {
                    self.end_game_with_team(lvl, team);
                }
            }
            m => {
                // a race finisher is in spectate mode, but not eliminated
                let out = |d: &Peer| d.spectating != spectate::NONE && d.race_finish_order == 0;
                if elim {
                    if is_team_game_mode(m) {
                        let n = self.team_count();
                        let mut alive = [false; 4];
                        for p in &order {
                            let d = &self.peers[p];
                            if out(d) || d.team >= n {
                                continue;
                            }
                            if d.deaths < kills {
                                alive[d.team as usize] = true;
                            }
                        }
                        let alive_teams: Vec<u8> = (0..n).filter(|&t| alive[t as usize]).collect();
                        if alive_teams.len() <= 1 {
                            self.end_game_with_team(lvl, alive_teams.last().copied().unwrap_or(0));
                            return;
                        }
                    } else {
                        let alive: Vec<usize> = order.iter().copied().filter(|p| !out(&self.peers[p]) && self.peers[p].deaths < kills).collect();
                        if alive.len() <= 1 {
                            self.end_game(lvl, alive.last().copied());
                            return;
                        }
                    }
                }
                match m {
                    mode::CAPTURE_THE_FLAG => {
                        if let Some(team) = (0..self.team_count()).find(|&t| self.team_score(t) >= kills) {
                            self.end_game_with_team(lvl, team);
                        }
                    }
                    mode::TEAM_RACE => {
                        let new_finishers = self.update_race_finishers(lvl);
                        // a team wins once all of its members that took part finished
                        for team in 0..self.team_count() {
                            let (mut any, mut all) = (false, true);
                            for p in &order {
                                let d = &self.peers[p];
                                if d.team != team {
                                    continue;
                                }
                                if d.race_finish_order != 0 {
                                    any = true;
                                    continue;
                                }
                                if spectating(d) {
                                    continue;
                                }
                                any = true;
                                all = false;
                                break;
                            }
                            if any && all {
                                self.end_game_with_team(lvl, team);
                                return;
                            }
                        }
                        if self.cfg.overtime_secs == 0 {
                            if new_finishers > 0 {
                                let t = self.find_best_race_team(lvl);
                                self.end_game_with_team(lvl, t);
                            }
                        } else if self.overtime_started && (!self.is_anyone_still_racing(lvl) || self.overtime_time_left <= 0.0) {
                            let t = self.find_best_race_team(lvl);
                            self.end_game_with_team(lvl, t);
                        }
                    }
                    mode::RACE => {
                        let new_finishers = self.update_race_finishers(lvl);
                        if self.cfg.overtime_secs == 0 {
                            if new_finishers > 0 {
                                let w = self.find_race_winner(lvl);
                                self.end_game(lvl, w);
                            }
                        } else if self.overtime_started && (!self.is_anyone_still_racing(lvl) || self.overtime_time_left <= 0.0) {
                            let w = self.find_race_winner(lvl);
                            self.end_game(lvl, w);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `UpdateRaceFinishers()`: the players that just completed their last lap, marked in the order they did
    fn update_race_finishers(&mut self, lvl: &mut Level) -> u32 {
        let total = self.cfg.total_laps;
        let mut finishers: Vec<usize> = self
            .players_in_order(lvl)
            .into_iter()
            .filter(|p| {
                let d = &self.peers[p];
                d.spectating == spectate::NONE && d.race_finish_order == 0 && d.laps >= total
            })
            .collect();
        // nCine::sort: insertion sort (stable) at these sizes
        finishers.sort_by(|a, b| self.peers[a].laps_elapsed_frames.partial_cmp(&self.peers[b].laps_elapsed_frames).unwrap_or(std::cmp::Ordering::Equal));
        for &p in &finishers {
            self.mark_race_finisher(p);
        }
        finishers.len() as u32
    }

    /// `MarkRaceFinisher()`
    fn mark_race_finisher(&mut self, peer: usize) {
        self.race_finished_count += 1;
        let order = self.race_finished_count;
        let d = self.peers.get_mut(&peer).unwrap();
        d.race_finish_order = order;
        // the lap counter stamped the frame of the last lap: the finishing time
        d.race_finish_frames = d.laps_elapsed_frames;
        let (name, index) = (d.name.clone(), d.player.map(|p| p.0));
        eprintln!("res-server: player {} \"{name}\" finished the race ({order}.)", index.unwrap_or(0));
        if !self.overtime_started && self.cfg.overtime_secs > 0 {
            // the first finisher starts the overtime for everyone else
            let secs = self.cfg.overtime_secs;
            self.overtime_time_left = secs as f32 * FRAMES_PER_SECOND;
            self.overtime_started = true;
            eprintln!("res-server: overtime started - {secs} seconds");
            self.show_alert_to_all_players(&format!("\n\n{name} finished the race!\n{secs} seconds remaining"));
            let mut w = resnet::codec::Writer::new();
            w.u8(level_prop::OVERTIME).var_i32((self.overtime_time_left * 100.0) as i32);
            self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
        } else {
            self.show_alert_to_all_players(&format!("\n\n{name} finished {order}."));
        }
        // the actor swap waits for the end of the frame (InvokeAsync)
        if let Some(index) = index {
            self.pending.push(Pending::Spectate(index));
        }
    }

    /// `IsAnyoneStillRacing()`
    fn is_anyone_still_racing(&self, lvl: &Level) -> bool {
        self.players_in_order(lvl).iter().any(|p| {
            let d = &self.peers[p];
            d.race_finish_order == 0 && d.spectating == spectate::NONE
        })
    }

    /// `FindRaceWinner()`: the first across the line, else the leader of the standings
    fn find_race_winner(&self, lvl: &Level) -> Option<usize> {
        let mut winner = None;
        let (mut best_order, mut best_pos) = (u32::MAX, u32::MAX);
        for p in self.players_in_order(lvl) {
            let d = &self.peers[&p];
            if d.race_finish_order != 0 {
                if d.race_finish_order < best_order {
                    best_order = d.race_finish_order;
                    winner = Some(p);
                }
            } else if best_order == u32::MAX && d.spectating == spectate::NONE && d.position_in_round > 0 && d.position_in_round < best_pos {
                best_pos = d.position_in_round;
                winner = Some(p);
            }
        }
        winner
    }

    /// `FindBestRaceTeam()`: most finishers, then the earliest; nobody finished: the most laps
    fn find_best_race_team(&self, lvl: &Level) -> u8 {
        let n = self.team_count();
        let mut finished = [0u32; 4];
        let mut best_order = [u32::MAX; 4];
        for p in self.players_in_order(lvl) {
            let d = &self.peers[&p];
            if d.race_finish_order == 0 || d.team >= n {
                continue;
            }
            finished[d.team as usize] += 1;
            best_order[d.team as usize] = best_order[d.team as usize].min(d.race_finish_order);
        }
        let (mut best_team, mut best_count) = (0u8, 0u32);
        for team in 0..n {
            let t = team as usize;
            if finished[t] > best_count || (finished[t] == best_count && best_order[t] < best_order[best_team as usize]) {
                best_count = finished[t];
                best_team = team;
            }
        }
        if best_count == 0 {
            let mut best_score = 0;
            for team in 0..n {
                let score = self.team_score(team);
                if score > best_score {
                    best_score = score;
                    best_team = team;
                }
            }
        }
        best_team
    }

    /// `BuildRoundResults()`
    fn build_round_results(&mut self, lvl: &mut Level) {
        self.round_results.clear();
        let m = self.cfg.game_mode;
        if m == mode::UNKNOWN || m == mode::COOPERATION {
            return;
        }
        let is_race = matches!(m, mode::RACE | mode::TEAM_RACE);
        // races: this also updates how far everyone still racing got
        self.calculate_position_in_round(lvl, false);
        let score = |d: &Peer| match m {
            mode::RACE | mode::TEAM_RACE => d.laps,
            mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT => d.treasure_collected,
            _ => d.kills,
        };
        let mut ranked = self.players_in_order(lvl);
        // nCine::sort: stable below 24 elements
        ranked.sort_by(|a, b| {
            use std::cmp::Ordering;
            let (da, db) = (&self.peers[a], &self.peers[b]);
            if is_race {
                let (fa, fb) = (da.race_finish_order != 0, db.race_finish_order != 0);
                if fa != fb {
                    return if fa { Ordering::Less } else { Ordering::Greater };
                }
                if fa {
                    return da.race_finish_order.cmp(&db.race_finish_order);
                }
                if da.laps != db.laps {
                    return db.laps.cmp(&da.laps);
                }
                return db.race_progress.partial_cmp(&da.race_progress).unwrap_or(Ordering::Equal);
            }
            score(db).cmp(&score(da)).then(da.deaths.cmp(&db.deaths))
        });
        let mut position = 0;
        for p in ranked {
            let d = self.peers.get_mut(&p).unwrap();
            // spectators of the round are not ranked
            if d.spectating != spectate::NONE && d.race_finish_order == 0 {
                if is_race {
                    d.position_in_round = 0;
                }
                continue;
            }
            position += 1;
            if is_race {
                d.position_in_round = position;
            }
            if position <= MAX_ROUND_RESULTS {
                let d = &self.peers[&p];
                let finished = d.race_finish_order != 0;
                self.round_results.push(RoundResult {
                    name: d.name.clone(),
                    actor_id: d.player.map(|x| x.0).unwrap_or(0),
                    position,
                    score: score(d),
                    extra: if is_race { 0 } else { d.deaths },
                    team: d.team,
                    finished,
                    time_secs: if finished { ((d.race_finish_frames - self.round_started_frames) * (1.0 / FRAMES_PER_SECOND)).max(0.0) } else { 0.0 },
                });
            }
        }
    }

    /// `SyncRoundResultsToAllPlayers()`
    fn sync_round_results_to_all_players(&mut self) {
        if self.round_results.is_empty() {
            return;
        }
        let mut w = resnet::codec::Writer::new();
        w.var_u32(self.round_results.len() as u32);
        for r in &self.round_results {
            w.var_u32(r.actor_id).var_u32(r.position).var_u32(r.score).var_u32(r.extra).var_u32((r.time_secs * 1000.0) as u32).u8(r.finished as u8).u8(r.team);
            w.var_u32(r.name.len() as u32);
            w.bytes(r.name.as_bytes());
        }
        self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::SYNC_ROUND_RESULTS, &w.buf);
    }

    /// The part `EndGame()` and `EndGameWithTeam()` share: the results, Ending, the fade-out
    fn begin_ending(&mut self, lvl: &mut Level) {
        self.build_round_results(lvl);
        let duration = if self.round_results.is_empty() { ENDING_DURATION } else { ENDING_DURATION_WITH_RESULTS };
        self.set_level_state(level_state::ENDING);
        self.game_time_left = duration;
        self.overtime_started = false;
        self.set_controllable_to_all_players(lvl, false);
        self.send_level_state_to_all_players();
        self.sync_round_results_to_all_players();
        let mut w = resnet::codec::Writer::new();
        w.var_i32((duration - 2.0 * FRAMES_PER_SECOND) as i32);
        self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::FADE_OUT, &w.buf);
    }

    /// `PlayerPropertyType::Points` to the player's peer
    fn send_points(&mut self, peer: usize) {
        let d = &self.peers[&peer];
        let Some((index, _)) = d.player else { return };
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::POINTS).var_u32(index).var_u32(d.points).var_u32(self.cfg.total_player_points);
        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
    }

    /// `EndGame(winner)`
    fn end_game(&mut self, lvl: &mut Level, winner: Option<usize>) {
        self.begin_ending(lvl);
        if let Some(w) = winner {
            let name = self.peers[&w].name.clone();
            self.show_alert_to_all_players(&format!("\n\nWinner is {name}"));
            eprintln!("res-server: winner is \"{name}\" [{w}]");
        }
        for p in self.players_in_order(lvl) {
            let pos = self.peers[&p].position_in_round;
            if pos > 0 && ((pos - 1) as usize) < POINTS_PER_POSITION.len() {
                self.peers.get_mut(&p).unwrap().points += POINTS_PER_POSITION[(pos - 1) as usize];
                self.send_points(p);
            }
        }
    }

    /// `EndGameWithTeam(team)`
    fn end_game_with_team(&mut self, lvl: &mut Level, team: u8) {
        self.begin_ending(lvl);
        self.show_alert_to_all_players(&format!("\n\n{} team wins!", res_config::team_name(team)));
        eprintln!("res-server: team {team} wins");
        for p in self.players_in_order(lvl) {
            if self.peers[&p].team != team {
                continue;
            }
            self.peers.get_mut(&p).unwrap().points += POINTS_PER_POSITION[0];
            self.send_points(p);
        }
    }

    /// `EndGameOnTimeOut()`
    fn end_game_on_time_out(&mut self, lvl: &mut Level) {
        if is_team_game_mode(self.cfg.game_mode) {
            let (mut best_team, mut best, mut tied) = (0u8, 0u32, false);
            for team in 0..self.team_count() {
                let score = self.team_score(team);
                if score > best {
                    best = score;
                    best_team = team;
                    tied = false;
                } else if score == best {
                    tied = true;
                }
            }
            if tied || best == 0 {
                self.show_alert_to_all_players("\n\nThe round ended in a draw");
                self.end_game(lvl, None);
            } else {
                self.end_game_with_team(lvl, best_team);
            }
            return;
        }
        let mut winner = None;
        let mut most = 0;
        match self.cfg.game_mode {
            mode::BATTLE | mode::TREASURE_HUNT => {
                let kills = self.cfg.game_mode == mode::BATTLE;
                for p in self.players_in_order(lvl) {
                    let d = &self.peers[&p];
                    if d.spectating != spectate::NONE {
                        continue;
                    }
                    let v = if kills { d.kills } else { d.treasure_collected };
                    if most < v {
                        most = v;
                        winner = Some(p);
                    }
                }
            }
            // the standings already know who is ahead
            mode::RACE => winner = self.find_race_winner(lvl),
            _ => {}
        }
        self.end_game(lvl, winner);
    }

    /// `LevelState::Ending` ran out: the championship, then the next playlist entry or the same level again
    fn ending_finished(&mut self, lvl: &mut Level) {
        let mut champion: Option<(usize, String, u32)> = None;
        if self.cfg.total_player_points > 0 {
            let mut best = 0;
            for (p, d) in &self.peers {
                if d.points > best {
                    best = d.points;
                    champion = Some((*p, d.name.clone(), d.points));
                }
            }
            if best < self.cfg.total_player_points {
                champion = None;
            }
        }
        if let Some((p, name, points)) = champion {
            self.show_alert_to_all_players(&format!("\n\n{name} won the championship!"));
            eprintln!("res-server: champion is \"{name}\" [{p}] ({points} points)");
            self.reset_peer_points();
            if self.cfg.playlist.len() > 1 {
                self.restart_playlist(lvl);
            } else {
                self.level_change = Some(self.level_name.clone());
            }
        } else if self.cfg.playlist.len() > 1 {
            self.cfg.playlist_index += 1;
            if self.cfg.playlist_index >= self.cfg.playlist.len() as i64 {
                self.cfg.playlist_index = 0;
                if self.cfg.randomize_playlist {
                    lvl.rng.shuffle(&mut self.cfg.playlist);
                }
            }
            self.apply_from_playlist(lvl);
        } else {
            self.level_change = Some(self.level_name.clone());
        }
    }

    /// `HandleLevelChange()` for the level's own change (a co-op exit, "name exit-type"), with
    /// `ChangeLevel()`'s episode routing
    fn handle_level_change(&mut self, lvl: &mut Level, change: &str) {
        let name = change.rsplit_once(' ').map_or(change, |(n, _)| n).to_string();
        if std::mem::take(&mut self.enqueued_playlist_change) && self.apply_from_playlist(lvl) {
            return;
        }
        let (episode, level) = name.split_once('/').unwrap_or(("", name.as_str()));
        if level == ":end" {
            // on into the next episode, when there is one
            let paths = jazz2_core::content::ContentPaths::portable(&self.dir);
            let last = self.level_name.split('/').next().unwrap_or(episode).to_string();
            if let Some(next) = crate::flow::episode(&paths, &last).map(|e| e.next_episode).filter(|n| !n.is_empty()) {
                if let Some(e) = crate::flow::episode(&paths, &next) {
                    self.level_change = Some(format!("{next}/{}", e.first_level));
                    return;
                }
            }
        }
        if name.is_empty() || name == "-" || level.starts_with(':') {
            // the C++ disposes the network manager here and is left without one; stop instead, so the
            // supervisor starts the server again
            eprintln!("res-server: the episode ends here ({name}), stopping");
            let peers: Vec<usize> = self.net.peers.keys().copied().collect();
            for p in peers {
                self.net.kick(p, resnet::packets::Reason::ServerStopped);
            }
            self.net.host.flush();
            std::process::exit(0);
        }
        self.level_change = Some(name);
    }

    /// `ResetPeerPoints()`
    fn reset_peer_points(&mut self) {
        let peers: Vec<usize> = self.peers.keys().copied().collect();
        for p in peers {
            self.peers.get_mut(&p).unwrap().points = 0;
            self.send_points(p);
        }
    }

    /// `RestartPlaylist()`
    fn restart_playlist(&mut self, lvl: &mut Level) {
        if self.cfg.playlist.len() > 1 {
            self.cfg.playlist_index = 0;
            if self.cfg.randomize_playlist {
                lvl.rng.shuffle(&mut self.cfg.playlist);
            }
            self.apply_from_playlist(lvl);
        }
    }

    /// `ApplyFromPlaylist()`
    fn apply_from_playlist(&mut self, lvl: &mut Level) -> bool {
        let Some(e) = self.cfg.playlist.get(self.cfg.playlist_index.max(0) as usize).cloned() else { return false };
        self.cfg.apply_from_playlist_entry(&e);
        let name = if e.level_name.contains('/') { e.level_name.clone() } else { format!("unknown/{}", e.level_name) };
        if self.level_name == e.level_name || self.level_name == name {
            self.set_game_mode(lvl, e.game_mode);
        } else {
            // ContentResolver::LevelExists()
            if level_file(&self.dir, &name).is_err() {
                return false;
            }
            self.cfg.game_mode = e.game_mode;
            self.level_change = Some(name);
        }
        true
    }

    /// `ApplyGameModeToAllPlayers()`
    fn apply_game_mode_to_all_players(&mut self, lvl: &mut Level) {
        let m = self.cfg.game_mode;
        let order = self.players_in_order(lvl);
        if m == mode::COOPERATION {
            for p in order {
                self.set_team(lvl, p, 0);
            }
            return;
        }
        if !is_team_game_mode(m) {
            for p in order {
                let t = self.peers[&p].player.map(|x| x.0 as u8).unwrap_or(0);
                self.set_team(lvl, p, t);
            }
            return;
        }
        let n = self.team_count();
        let mut to_assign: Vec<usize> = Vec::new();
        for p in &order {
            let d = &self.peers[p];
            if d.spectating & spectate::MASK != spectate::NONE || (d.team_locked && d.team < n) {
                continue;
            }
            to_assign.push(*p);
        }
        for p in &to_assign {
            self.peers.get_mut(p).unwrap().team = 255;
        }
        lvl.rng.shuffle(&mut to_assign);
        for p in to_assign {
            let (index, preferred) = {
                let d = &self.peers[&p];
                (d.player.map(|x| x.0).unwrap_or(0), d.preferred_team)
            };
            let t = self.resolve_team(lvl, p, index, preferred);
            self.set_team(lvl, p, t);
        }
        for p in order {
            self.broadcast_player_team(p);
        }
    }

    /// `peerDesc->Team = team` (the player reads it from there in the C++)
    fn set_team(&mut self, lvl: &mut Level, peer: usize, team: u8) {
        let Some(d) = self.peers.get_mut(&peer) else { return };
        d.team = team;
        if let Some((_, id)) = d.player {
            if let Some(o) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).and_then(|p| p.online.as_mut()) {
                o.team = team;
            }
        }
    }

    /// `BroadcastPlayerTeam()`
    fn broadcast_player_team(&mut self, peer: usize) {
        let Some(d) = self.peers.get(&peer) else { return };
        let Some((index, _)) = d.player else { return };
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::TEAM).var_u32(index).u8(d.team);
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
    }

    /// A team change while the round runs: to the new team's spawn point, a dead player respawned there
    fn move_to_team_spawn(&mut self, lvl: &mut Level, peer: usize, team: u8) {
        use jazz2_core::actors::player::warp_flags;
        if self.level_state != level_state::RUNNING {
            return;
        }
        let Some(d) = self.peers.get(&peer) else { return };
        let Some((index, id)) = d.player else { return };
        let ty = d.preferred_type.unwrap_or(1);
        let p = self.shared.borrow().spawn_point(lvl, ty, team);
        let spawn = Vec2::new(p.0, p.1);
        let invuln = self.cfg.spawn_invulnerable_secs as f32 * FRAMES_PER_SECOND;
        let Some(mut a) = lvl.take_actor(id) else { return };
        let mut respawned = false;
        if let Some(pl) = a.as_any().downcast_mut::<Player>() {
            pl.checkpoint_pos = spawn;
            if pl.base.health <= 0 {
                pl.respawn(lvl, spawn);
                if let Some(o) = pl.online.as_mut() {
                    o.can_take_damage = false;
                }
                respawned = true;
            } else {
                // Respawn() does nothing to a living player: a fast warp (PlayerMoveInstantly, the warp grace)
                pl.set_invulnerability(invuln, InvulnerableType::Blinking);
                pl.warp_to_position(lvl, spawn, warp_flags::FAST);
            }
        }
        lvl.put_actor(id, a);
        if respawned {
            self.peers.get_mut(&peer).unwrap().last_updated = u64::MAX;
            let mut w = resnet::codec::Writer::new();
            w.var_u32(index).i32((spawn.x * 512.0) as i32).i32((spawn.y * 512.0) as i32);
            self.send(peer, channel::MAIN, sp::PLAYER_RESPAWN, &w.buf);
        }
        self.drain_events(lvl);
    }

    /// `ChangePlayerTeam()`
    fn change_player_team(&mut self, lvl: &mut Level, peer: usize, requested: u8, from_admin: bool) -> bool {
        if !is_team_game_mode(self.cfg.game_mode) {
            return false;
        }
        let n = self.team_count();
        let Some(d) = self.peers.get(&peer) else { return false };
        let Some((index, _)) = d.player else { return false };
        let new_team;
        if from_admin {
            if requested >= n {
                return false;
            }
            let d = self.peers.get_mut(&peer).unwrap();
            d.preferred_team = requested;
            d.team_locked = true;
            new_team = requested;
        } else {
            if !self.cfg.allow_team_selection || d.team_locked || d.team_switch_cooldown > 0.0 {
                return false;
            }
            if requested != 255 && requested >= n {
                return false;
            }
            self.peers.get_mut(&peer).unwrap().preferred_team = requested;
            new_team = self.resolve_team(lvl, peer, index, requested);
            // a full team asked for, and balancing put the player elsewhere
            if requested != 255 && new_team != requested {
                return false;
            }
        }
        if new_team == self.peers[&peer].team {
            return true;
        }
        self.set_team(lvl, peer, new_team);
        self.peers.get_mut(&peer).unwrap().team_switch_cooldown = TEAM_SWITCH_COOLDOWN_FRAMES;
        self.broadcast_player_team(peer);
        self.move_to_team_spawn(lvl, peer, new_team);
        true
    }

    /// `RebalanceTeams()`
    fn rebalance_teams(&mut self, lvl: &mut Level, force: bool) {
        if !is_team_game_mode(self.cfg.game_mode) || (!self.cfg.auto_balance_teams && !force) {
            return;
        }
        let n = self.team_count();
        let mut any_changed = false;
        for _ in 0..64 {
            let order = self.players_in_order(lvl);
            let playing = |d: &Peer| d.spectating & spectate::MASK == spectate::NONE;
            let mut counts = [0i32; 4];
            for p in &order {
                let d = &self.peers[p];
                if playing(d) && d.team < n {
                    counts[d.team as usize] += 1;
                }
            }
            let (mut largest, mut smallest) = (0usize, 0usize);
            for t in 1..n as usize {
                if counts[t] > counts[largest] {
                    largest = t;
                }
                if counts[t] < counts[smallest] {
                    smallest = t;
                }
            }
            if counts[largest] - counts[smallest] <= self.cfg.max_team_size_diff as i32 {
                break;
            }
            // the lowest score on the largest team moves; locked players never do
            let mut victim = None;
            let mut victim_score = u32::MAX;
            for p in &order {
                let d = &self.peers[p];
                if !playing(d) || d.team as usize != largest || d.team_locked {
                    continue;
                }
                let score = d.kills + d.laps + d.treasure_collected;
                if score < victim_score {
                    victim_score = score;
                    victim = Some(*p);
                }
            }
            let Some(v) = victim else { break };
            self.set_team(lvl, v, smallest as u8);
            self.peers.get_mut(&v).unwrap().team_switch_cooldown = TEAM_SWITCH_COOLDOWN_FRAMES;
            self.broadcast_player_team(v);
            self.move_to_team_spawn(lvl, v, smallest as u8);
            any_changed = true;
        }
        if any_changed {
            self.show_alert_to_all_players("\n\nTeams have been rebalanced");
        }
    }

    /// `HandleClientPacketPlayerChangeCharacter()`'s callback
    fn change_character(&mut self, lvl: &mut Level, peer: usize, index: u32, ty: u8) {
        use jazz2_core::actors::player::player_type as pt;
        let Some(d) = self.peers.get(&peer) else { return };
        if d.player.map(|p| p.0) != Some(index) {
            return;
        }
        if ty != pt::JAZZ && ty != pt::SPAZ && ty != pt::LORI {
            return;
        }
        // forced spectators (winners, the eliminated) can't come back this way
        if d.spectating & spectate::MASK == spectate::FORCED {
            return;
        }
        let bit = 1u8 << (ty - pt::JAZZ);
        if self.cfg.allowed_player_types & bit == 0 {
            return;
        }
        eprintln!("res-server: player {index} \"{}\" [{peer}] changing character to {ty}", d.name);
        self.peers.get_mut(&peer).unwrap().preferred_type = Some(ty);
        self.set_player_spectate_mode(lvl, peer, spectate::NONE);
    }

    /// `TakeDamage(INT32_MAX, 0.0f, true)`
    fn kill_player(&mut self, lvl: &mut Level, id: ActorId) {
        let Some(mut a) = lvl.take_actor(id) else { return };
        if let Some(p) = a.as_any().downcast_mut::<Player>() {
            p.take_damage_ex(lvl, i32::MAX, 0.0, true);
        }
        lvl.put_actor(id, a);
        self.drain_events(lvl);
    }

    /// `SendMessage()`: one line to one peer
    fn send_message(&mut self, peer: usize, level: u8, msg: &str) {
        if peer == CONSOLE {
            // `SendMessage()` with no peer on a headless server: the log
            eprintln!("< | {msg}");
            return;
        }
        let mut w = resnet::codec::Writer::new();
        w.var_u32(0).u8(level).str_var(msg.as_bytes());
        self.send(peer, channel::MAIN, sp::CHAT_MESSAGE, &w.buf);
    }

    /// `SendMessageToAll()`: a chat line to every authenticated peer
    fn send_message_to_all(&mut self, msg: &str) {
        self.send_message_to_all_as(msg, false);
    }

    /// `SendMessageToAll(message, asChatFromServer)`
    fn send_message_to_all_as(&mut self, msg: &str, as_chat_from_server: bool) {
        let msg = if as_chat_from_server { format!("\x0c[c:#907060]Server:\x0c[/c] {msg}") } else { msg.to_string() };
        let msg = msg.as_str();
        let mut w = resnet::codec::Writer::new();
        w.var_u32(0).u8(MSG_CHAT).str_var(msg.as_bytes());
        let peers: Vec<usize> = self.peers.keys().copied().collect();
        for p in peers {
            self.send(p, channel::MAIN, sp::CHAT_MESSAGE, &w.buf);
        }
        eprintln!("res-server: {msg}");
    }

    /// `SetWelcomeMessage()`: the lobby text, to the synchronized peers
    fn set_welcome_message(&mut self, msg: &str) {
        self.cfg.welcome_message = msg.to_string();
        let mut w = resnet::codec::Writer::new();
        w.u8(0x04).u8(0x00).str_var(self.cfg.welcome_message.as_bytes());
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::SHOW_IN_GAME_LOBBY, &w.buf);
    }

    /// `SkipInPlaylist()`
    fn skip_in_playlist(&mut self, lvl: &mut Level) {
        if self.cfg.playlist.len() > 1 {
            self.cfg.playlist_index += 1;
            if self.cfg.playlist_index >= self.cfg.playlist.len() as i64 {
                self.cfg.playlist_index = 0;
                if self.cfg.randomize_playlist {
                    lvl.rng.shuffle(&mut self.cfg.playlist);
                }
            }
            self.apply_from_playlist(lvl);
        }
    }

    /// `EndActivePoll()`: two thirds of at least three players
    fn end_active_poll(&mut self, lvl: &mut Level) {
        let total = self.peers.len() as i32;
        let yes = self.peers.values().filter(|d| d.voted_yes).count() as i32;
        if yes >= total * 2 / 3 && total >= 3 {
            self.send_message_to_all("Poll accepted, the majority of players voted yes");
            match self.active_poll {
                vote::RESTART => self.restart_playlist(lvl),
                vote::RESET_POINTS => self.reset_peer_points(),
                vote::SKIP => self.skip_in_playlist(lvl),
                _ => {}
            }
        } else {
            self.send_message_to_all("Not enough votes to pass the poll");
        }
        self.active_poll = vote::NONE;
    }

    /// The peer a command names: "#<player index>" or the exact name
    fn find_named_peer(&self, name: &str, remote_only: bool, need_player: bool) -> Option<usize> {
        let index: i32 = if let Some(n) = name.strip_prefix('#') { stou32(n) as i32 } else { -1 };
        let _ = remote_only;
        self.peers
            .iter()
            .find(|(_, d)| {
                if need_player && d.player.is_none() {
                    return false;
                }
                if index >= 0 { d.player.is_some_and(|p| p.0 as i32 == index) } else { d.name == name }
            })
            .map(|(p, _)| *p)
    }

    /// The resnet ban sets from the config lists
    fn apply_ban_lists(&mut self) {
        self.net.config.banned = self.cfg.banned_ids.iter().filter_map(|(k, _)| res_config::parse_uuid(k)).collect();
        self.net.config.banned_ips = self.cfg.banned_ips.iter().filter_map(|(k, _)| k.parse::<std::net::IpAddr>().ok()).map(resnet::server::canonical_ip).collect();
        self.net.config.admins = self.cfg.admin_ids.iter().filter_map(|(k, _)| res_config::parse_uuid(k)).collect();
        self.net.config.whitelist = self.cfg.whitelist_ids.iter().filter_map(|(k, _)| res_config::parse_uuid(k)).collect();
    }

    /// `ProcessCommand()`: a chat line starting with '/'
    fn process_command(&mut self, lvl: &mut Level, peer: usize, line: &str, is_admin: bool) -> bool {
        if line == "/endpoints" {
            if is_admin {
                // GetServerEndpoints(): the addresses other machines reach this one by (std has no interface
                // list: the ones the default routes leave from)
                let port = self.net.local_port();
                for probe in ["8.8.8.8:53", "[2001:4860:4860::8888]:53"] {
                    let bind = if probe.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" };
                    if let Ok(s) = std::net::UdpSocket::bind(bind) {
                        if s.connect(probe).is_ok() {
                            if let Ok(a) = s.local_addr() {
                                let e = std::net::SocketAddr::new(a.ip(), port).to_string();
                                self.send_message(peer, MSG_CONFIRM, &e);
                            }
                        }
                    }
                }
                return true;
            }
        } else if line == "/info" {
            let c = &self.cfg;
            let mut out = vec![format!("Server: {}{}", c.server_name, if c.is_private { " (Private)" } else { "" })];
            out.push(format!(
                "Current level: \"{}\" ({}{}{})",
                self.level_name,
                res_config::game_mode_to_string(c.game_mode),
                if c.elimination { "/Elimination" } else { "" },
                if c.reforged_gameplay { "/Reforged" } else { "" }
            ));
            out.push(format!("Players: {}/{}", self.peers.len(), c.max_player_count));
            if self.peers.values().any(|d| d.player.is_some()) {
                let fps = 60.0 / ((self.time_mults[0] + self.time_mults[1] + self.time_mults[2]) / 3.0).max(0.001);
                out.push(format!("Server load: {:.1} ms ({:.1})", self.last_frame_ms, fps));
            } else {
                out.push("Server load: - ms".to_string());
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let up = now.saturating_sub(self.start_unix);
            out.push(format!("Uptime: {}:{:02}:{:02}", up / 3600, (up % 3600) / 60, up % 60));
            if is_admin {
                out.push(format!("Config Path: \"{}\"", self.config_path.display()));
            }
            if !c.playlist.is_empty() {
                out.push(format!("Playlist: {}/{}{}", c.playlist_index + 1, c.playlist.len(), if c.randomize_playlist { " (Random)" } else { "" }));
            }
            for l in out {
                self.send_message(peer, MSG_CONFIRM, &l);
            }
            return true;
        } else if line == "/players" {
            self.send_message(peer, MSG_CONFIRM, "List of connected players:");
            let m = self.cfg.game_mode;
            let mut out = Vec::new();
            for (p, d) in &self.peers {
                let name = match d.player {
                    Some((i, _)) => format!("{}#{}", d.name, i),
                    None => d.name.clone(),
                };
                let rtt = self.net.peer_rtt(*p);
                let idle = if d.player.is_some() { (d.idle_frames / FRAMES_PER_SECOND) as i32 } else { -1 };
                let l = if self.level_state < level_state::RUNNING {
                    format!("{}.\t{}\t │ {} ms\t │ P: {}\t │ I: {}\x0c[w:50] s\x0c[/w]", d.position_in_round, name, rtt, d.points, idle)
                } else if matches!(m, mode::RACE | mode::TEAM_RACE) {
                    format!(
                        "{}.\t{}\t │ {} ms\t │ P: {}\t │ K: {}\t │ D: {}\t │ I: {}\x0c[w:50] s\x0c[/w]\t│ Laps: {}/{}",
                        d.position_in_round, name, rtt, d.points, d.kills, d.deaths, idle, d.laps + 1, self.cfg.total_laps
                    )
                } else if matches!(m, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) {
                    format!(
                        "{}.\t{}\t │ {} ms\t │ P: {}\t │ K: {}\t │ D: {}\t │ I: {}\x0c[w:50] s\x0c[/w]\t│ Treasure: {}",
                        d.position_in_round, name, rtt, d.points, d.kills, d.deaths, idle, d.treasure_collected
                    )
                } else {
                    format!("{}.\t{}\t │ {} ms\t │ P: {}\t │ K: {}\t │ D: {}\t │ I: {}\x0c[w:50] s\x0c[/w]", d.position_in_round, name, rtt, d.points, d.kills, d.deaths, idle)
                };
                out.push(l);
            }
            for l in out {
                self.send_message(peer, MSG_CONFIRM, &l);
            }
            return true;
        } else if let Some(rest) = line.strip_prefix("/set ") {
            if is_admin {
                let (var, value) = partition(rest.trim_start_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')));
                match var {
                    "mode" => {
                        let m = match trimmed(value).to_lowercase().as_str() {
                            "battle" | "b" => mode::BATTLE,
                            "teambattle" | "tb" => mode::TEAM_BATTLE,
                            "race" | "r" => mode::RACE,
                            "teamrace" | "tr" => mode::TEAM_RACE,
                            "treasurehunt" | "th" => mode::TREASURE_HUNT,
                            "teamtreasurehunt" | "tth" => mode::TEAM_TREASURE_HUNT,
                            "capturetheflag" | "ctf" => mode::CAPTURE_THE_FLAG,
                            "cooperation" | "coop" | "c" => mode::COOPERATION,
                            _ => return false,
                        };
                        self.set_game_mode(lvl, m);
                        let l = format!("Game mode set to \x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]", res_config::game_mode_to_string(m));
                        self.send_message(peer, MSG_CONFIRM, &l);
                        return true;
                    }
                    "level" => {
                        let name = if value.contains('/') { value.to_string() } else { format!("unknown/{value}") };
                        if level_file(&self.dir, &name).is_ok() {
                            eprintln!("res-server: changing level to \"{name}\"");
                            self.cfg.playlist_index = -1;
                            self.level_change = Some(name);
                        } else {
                            self.send_message(peer, MSG_CONFIRM, "Level doesn't exist");
                        }
                        return true;
                    }
                    "welcome" => {
                        let msg = trimmed(value).replace("\\n", "\n");
                        self.set_welcome_message(&msg);
                        self.send_message(peer, MSG_CONFIRM, "Lobby message changed");
                        return true;
                    }
                    "name" => {
                        self.cfg.server_name = trimmed(value).to_string();
                        let l = if !self.cfg.server_name.is_empty() {
                            format!("Server name set to \x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]", self.cfg.server_name)
                        } else if !self.cfg.is_private {
                            "Server visibility to \x0c[w:80]\x0c[c:#707070]hidden\x0c[/c]\x0c[/w]".to_string()
                        } else {
                            String::new()
                        };
                        self.send_message(peer, MSG_CONFIRM, &l);
                        return true;
                    }
                    "spawning" => {
                        let Some(b) = parse_switch(value) else { return false };
                        self.enable_spawning = b;
                        self.shared.borrow_mut().enable_spawning = b;
                        let l = format!("Spawning set to \x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]", if b { "Enabled" } else { "Disabled" });
                        self.send_message(peer, MSG_CONFIRM, &l);
                        return true;
                    }
                    "cheats" => {
                        let Some(b) = parse_switch(value) else { return false };
                        self.cfg.allow_cheats = b;
                        let l = format!("Cheats set to \x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]", if b { "Enabled" } else { "Disabled" });
                        self.send_message(peer, MSG_CONFIRM, &l);
                        return true;
                    }
                    "kills" | "laps" | "treasure" => {
                        let v = stou32(trimmed(value));
                        let low = if var == "treasure" { 0 } else { 1 };
                        if v < low || v > i32::MAX as u32 {
                            self.send_message(peer, MSG_CONFIRM, "Value out of range");
                            return true;
                        }
                        match var {
                            "kills" => {
                                self.cfg.total_kills = v;
                                self.shared.borrow_mut().total_kills = v;
                            }
                            "laps" => self.cfg.total_laps = v,
                            _ => {
                                self.cfg.total_treasure_collected = v;
                                self.auto_weight_treasure = v == 0;
                            }
                        }
                        self.synchronize_game_mode();
                        self.send_message(peer, MSG_CONFIRM, "Value changed successfully");
                        return true;
                    }
                    "teamcount" => {
                        let v = stou32(trimmed(value));
                        if !(2..=res_config::MAX_TEAM_COUNT as u32).contains(&v) {
                            let l = format!("Value out of range (2-{})", res_config::MAX_TEAM_COUNT);
                            self.send_message(peer, MSG_CONFIRM, &l);
                            return true;
                        }
                        self.cfg.team_count = v as u8;
                        // new teams restart the round
                        let m = self.cfg.game_mode;
                        self.set_game_mode(lvl, m);
                        self.send_message(peer, MSG_CONFIRM, "Value changed successfully");
                        return true;
                    }
                    "autobalance" | "friendlyfire" | "teamselect" => {
                        let Some(b) = parse_switch(value) else { return false };
                        let what = match var {
                            "autobalance" => {
                                self.cfg.auto_balance_teams = b;
                                "Auto-balance"
                            }
                            "friendlyfire" => {
                                self.cfg.friendly_fire = b;
                                "Friendly fire"
                            }
                            _ => {
                                self.cfg.allow_team_selection = b;
                                "Team selection"
                            }
                        };
                        self.synchronize_game_mode();
                        if var == "autobalance" && b {
                            self.rebalance_teams(lvl, false);
                        }
                        let l = format!("{what} set to \x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]", if b { "Enabled" } else { "Disabled" });
                        self.send_message(peer, MSG_CONFIRM, &l);
                        return true;
                    }
                    _ => {}
                }
            }
        } else if let Some(arg) = line.strip_prefix("/team ") {
            let requested = match trimmed(arg).to_lowercase().as_str() {
                "auto" => 255,
                a => match parse_team(a) {
                    Some(t) => t,
                    None => {
                        self.send_message(peer, MSG_WARNING, "Usage: /team <blue|red|green|yellow|auto>");
                        return true;
                    }
                },
            };
            if self.peers.get(&peer).is_some_and(|d| d.player.is_some()) && self.change_player_team(lvl, peer, requested, false) {
                let t = res_config::team_name(self.peers[&peer].team);
                self.send_message(peer, MSG_INFO, &format!("You joined the {t} team"));
            } else {
                self.send_message(peer, MSG_WARNING, "Cannot change team right now");
            }
            return true;
        } else if line == "/balance" {
            if is_admin {
                if !is_team_game_mode(self.cfg.game_mode) {
                    self.send_message(peer, MSG_WARNING, "Teams are only used in team game modes");
                } else {
                    self.rebalance_teams(lvl, true);
                    self.send_message(peer, MSG_CONFIRM, "Teams rebalanced");
                }
            }
            return true;
        } else if let Some(rest) = line.strip_prefix("/setteam ") {
            if is_admin {
                let (player_arg, team_arg) = partition(rest.trim_start_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')));
                if !is_team_game_mode(self.cfg.game_mode) {
                    self.send_message(peer, MSG_WARNING, "Teams are only used in team game modes");
                    return true;
                }
                let Some(team) = parse_team(team_arg) else {
                    self.send_message(peer, MSG_WARNING, "Usage: /setteam <player#> <blue|red|green|yellow>");
                    return true;
                };
                let target_index = stou32(trimmed(player_arg));
                let target = self.peers.iter().find(|(_, d)| d.player.is_some_and(|p| p.0 == target_index)).map(|(p, _)| *p);
                if target.is_some_and(|t| self.change_player_team(lvl, t, team, true)) {
                    let l = format!("Player {target_index} moved to the {} team", res_config::team_name(team));
                    self.send_message(peer, MSG_CONFIRM, &l);
                } else {
                    self.send_message(peer, MSG_WARNING, "Player not found");
                }
            }
            return true;
        } else if line == "/refresh" {
            if is_admin {
                let prev_mode = self.cfg.game_mode;
                let path = self.config_path.clone();
                if let Err(e) = self.cfg.refresh(&path) {
                    eprintln!("res-server: {e}");
                }
                self.apply_ban_lists();
                // newly banned peers go
                let banned: Vec<usize> = self
                    .peers
                    .iter()
                    .filter(|(_, d)| {
                        self.net.config.banned.contains(&d.uuid) || d.addr.is_some_and(|a| self.net.config.banned_ips.contains(&resnet::server::canonical_ip(a.ip())))
                    })
                    .map(|(p, _)| *p)
                    .collect();
                for p in banned {
                    self.net.kick(p, resnet::packets::Reason::Banned);
                }
                let welcome = self.cfg.welcome_message.clone();
                self.set_welcome_message(&welcome);
                if self.cfg.playlist_index >= 0 && (self.cfg.playlist_index as usize) < self.cfg.playlist.len() {
                    self.apply_from_playlist(lvl);
                } else if self.cfg.game_mode != prev_mode {
                    let m = self.cfg.game_mode;
                    self.set_game_mode(lvl, m);
                }
                self.send_message(peer, MSG_INFO, "Server configuration reloaded");
            }
            return true;
        } else if line == "/reset points" {
            if is_admin {
                self.reset_peer_points();
                self.send_message(peer, MSG_CONFIRM, "All points reset");
            }
            return true;
        } else if let Some(msg) = line.strip_prefix("/alert ") {
            if is_admin {
                let m = trimmed(msg).to_string();
                self.show_alert_to_all_players(&m);
            }
            return true;
        } else if line == "/skip" {
            if is_admin && self.level_state == level_state::PRE_GAME && self.peers.values().filter(|d| d.player.is_some()).count() >= self.cfg.min_player_count as usize {
                self.game_time_left = 0.0;
            }
            return true;
        } else if line == "/next" {
            if is_admin {
                if !self.cfg.playlist.is_empty() && self.cfg.playlist_index >= 0 {
                    self.skip_in_playlist(lvl);
                } else {
                    // the level's own next level (the round is not decided)
                    let next = lvl.default_next_level.clone();
                    let name = if next.is_empty() {
                        String::new()
                    } else if next.contains('/') {
                        next
                    } else {
                        format!("{}/{next}", self.level_name.split('/').next().unwrap_or("unknown"))
                    };
                    if !name.is_empty() && level_file(&self.dir, &name).is_ok() {
                        eprintln!("res-server: skipping to next level \"{name}\"");
                        self.level_change = Some(name);
                    } else {
                        self.send_message(peer, MSG_CONFIRM, "No next level is defined for this level");
                    }
                }
            }
            return true;
        } else if line.starts_with("/playlist") {
            if is_admin {
                let value = if line.len() > 10 { trimmed(line.get(10..).unwrap_or("")) } else { "" };
                if !value.is_empty() {
                    let idx = stou32(value) as usize;
                    if idx < self.cfg.playlist.len() {
                        self.cfg.playlist_index = idx as i64;
                        self.apply_from_playlist(lvl);
                    }
                } else {
                    self.skip_in_playlist(lvl);
                }
            }
            return true;
        } else if let Some(name) = line.strip_prefix("/ip ") {
            if is_admin && !name.is_empty() {
                if let Some(p) = self.find_named_peer(name, false, false) {
                    let d = &self.peers[&p];
                    let addr = d.addr.map(|a| resnet::server::canonical_ip(a.ip()).to_string()).unwrap_or_default();
                    let l = format!("{} ({}) is connected from {}", d.name, res_config::uuid_to_string(&d.uuid), addr);
                    self.send_message(peer, MSG_CONFIRM, &l);
                }
            }
            return true;
        } else if let Some(rest) = line.strip_prefix("/ban ") {
            // bans by player ID and address for this session (the config keeps them only if added there)
            if is_admin {
                let (name, reason) = partition(rest.trim_start_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')));
                if let Some(p) = self.find_named_peer(name, true, false) {
                    let d = &self.peers[&p];
                    let note = if trimmed(reason).is_empty() { d.name.clone() } else { format!("{} - {}", d.name, trimmed(reason)) };
                    let id = res_config::uuid_to_string(&d.uuid);
                    let ip = d.addr.map(|a| resnet::server::canonical_ip(a.ip()).to_string()).unwrap_or_default();
                    eprintln!("res-server: banned \"{}\" ({id}, {ip})", d.name);
                    if !self.cfg.banned_ids.iter().any(|(k, _)| *k == id) {
                        self.cfg.banned_ids.push((id, note.clone()));
                    }
                    if !self.cfg.banned_ips.iter().any(|(k, _)| *k == ip) {
                        self.cfg.banned_ips.push((ip, note));
                    }
                    self.apply_ban_lists();
                    self.net.kick(p, resnet::packets::Reason::Banned);
                }
            }
            return true;
        } else if let Some(key) = line.strip_prefix("/unban ") {
            if is_admin {
                let key = trimmed(key);
                let before = self.cfg.banned_ids.len() + self.cfg.banned_ips.len();
                self.cfg.banned_ids.retain(|(k, _)| k != key);
                self.cfg.banned_ips.retain(|(k, _)| k != key);
                let removed = self.cfg.banned_ids.len() + self.cfg.banned_ips.len() != before;
                self.apply_ban_lists();
                self.send_message(peer, MSG_CONFIRM, if removed { "Ban removed" } else { "No such ban" });
            }
            return true;
        } else if line == "/bans" {
            if is_admin {
                let mut out: Vec<String> = self.cfg.banned_ids.iter().map(|(k, n)| format!("ID {k} ({n})")).collect();
                out.extend(self.cfg.banned_ips.iter().map(|(k, n)| format!("IP {k} ({n})")));
                for l in out {
                    self.send_message(peer, MSG_CONFIRM, &l);
                }
            }
            return true;
        } else if let Some(name) = line.strip_prefix("/kick ") {
            if is_admin && !name.is_empty() {
                if let Some(p) = self.find_named_peer(name, true, false) {
                    self.net.kick(p, resnet::packets::Reason::Kicked);
                }
            }
            return true;
        } else if line == "/kill" {
            if self.peers.contains_key(&peer) {
                self.pending.push(Pending::Kill(peer));
            }
            return true;
        } else if let Some(name) = line.strip_prefix("/kill ") {
            if is_admin && !name.is_empty() {
                if let Some(p) = self.find_named_peer(name, false, true) {
                    // not counted as a death
                    let (deaths, id) = {
                        let d = &self.peers[&p];
                        (d.deaths, d.player.unwrap().1)
                    };
                    self.peers.get_mut(&p).unwrap().restore_deaths = Some(deaths);
                    self.kill_player(lvl, id);
                    if let Some(d) = self.peers.get_mut(&p) {
                        d.restore_deaths = None;
                    }
                }
            }
            return true;
        } else if let Some(ty) = line.strip_prefix("/vote ") {
            if self.active_poll != vote::NONE {
                if is_admin && line == "/vote cancel" {
                    self.active_poll = vote::NONE;
                    self.send_message_to_all("Active poll has been cancelled");
                } else {
                    let l = format!("Another poll is already active, please wait {} seconds", (self.active_poll_time_left / FRAMES_PER_SECOND) as i32);
                    self.send_message(peer, MSG_ERROR, &l);
                }
                return true;
            }
            if ty.is_empty() {
                return false;
            }
            let t = match ty {
                "restart" => {
                    self.send_message_to_all("Poll started to \x0c[c:#777777]restart playlist\x0c[/c], type \x0c[c:#587050]/yes\x0c[/c] to vote");
                    vote::RESTART
                }
                "reset points" => {
                    self.send_message_to_all("Poll started to \x0c[c:#777777]reset points\x0c[/c], type \x0c[c:#587050]/yes\x0c[/c] to vote");
                    vote::RESET_POINTS
                }
                "skip" => {
                    self.send_message_to_all("Poll started to \x0c[c:#777777]skip current level\x0c[/c], type \x0c[c:#587050]/yes\x0c[/c] to vote");
                    vote::SKIP
                }
                // (a kick poll is a TODO in the C++ too)
                "kick" => return true,
                _ => {
                    let l = format!("Unsupported poll type \"{ty}\"");
                    self.send_message(peer, MSG_ERROR, &l);
                    return true;
                }
            };
            self.active_poll = t;
            self.active_poll_time_left = 60.0 * FRAMES_PER_SECOND;
            for (p, d) in self.peers.iter_mut() {
                d.voted_yes = *p == peer;
            }
            return true;
        } else if line == "/yes" {
            if self.active_poll != vote::NONE {
                if let Some(d) = self.peers.get_mut(&peer) {
                    let msg = if !d.voted_yes {
                        d.voted_yes = true;
                        "Successfully voted"
                    } else {
                        "Already voted"
                    };
                    self.send_message(peer, MSG_CONFIRM, msg);
                }
            } else {
                self.send_message(peer, MSG_ERROR, "No poll is active");
            }
            return true;
        }
        false
    }

    /// `SetGameMode()`
    fn set_game_mode(&mut self, lvl: &mut Level, value: u8) {
        eprintln!("res-server: game mode set to {}", res_config::game_mode_to_string(value));
        self.cfg.game_mode = value;
        self.shared.borrow_mut().mode = value;
        lvl.online_mode = value;
        self.apply_game_mode_to_all_players(lvl);
        self.synchronize_game_mode();
        // a race needs its track (re)built and sent; without the minimap an empty one clears the clients'
        if matches!(value, mode::RACE | mode::TEAM_RACE) {
            self.race.build(lvl);
            let w = self.race.packet(self.cfg.allow_minimap);
            self.broadcast(PeerLevel::Validating, None, channel::MAIN, sp::SYNC_RACE_CHECKPOINTS, &w);
        }
        // away from CTF the flags go (to CTF they are built at round start)
        if value != mode::CAPTURE_THE_FLAG {
            self.build_ctf_bases(lvl);
        }
        if value != mode::COOPERATION {
            self.set_level_state(level_state::COUNTDOWN3);
            self.game_time_left = FRAMES_PER_SECOND;
            self.set_controllable_to_all_players(lvl, false);
            self.warp_all_players_to_start(lvl);
            self.reset_all_player_stats(lvl);
            self.send_level_state_to_all_players();
        }
    }

    /// The level `main` loads next (`HandleLevelChange()`), with the server set back to a fresh
    /// `MpLevelHandler` for it
    fn take_level_change(&mut self, lvl: &mut Level) -> Option<String> {
        if let Some(c) = lvl.level_change.take() {
            self.handle_level_change(lvl, &c);
        }
        let name = self.level_change.take()?;
        // PrepareNextLevelInitialization(): every remote player's progression goes to the next level
        let players: Vec<(usize, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(_, id)| (*p, id))).collect();
        for (peer, id) in players {
            if let Some(c) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).map(|p| p.prepare_level_carry_over()) {
                self.peers.get_mut(&peer).unwrap().carry_over = Some(c);
            }
        }
        match required_assets(&self.dir, &name) {
            Ok(assets) => self.net.change_level(assets, load_level_packet(&self.cfg, &name, level_state::INITIAL_UPDATE_PENDING)),
            Err(e) => {
                eprintln!("res-server: {name}: {e}");
                return None;
            }
        }
        eprintln!("res-server: changing level to {name}");
        self.level_name = name.clone();
        self.level_state = level_state::INITIAL_UPDATE_PENDING;
        self.game_time_left = 0.0;
        self.waiting_for_player_count = 0;
        self.active_boss_health = -1;
        self.active_boss_max_health = 0;
        self.scoreboard_sync_time = 0.0;
        self.recalc_position_time = 0.0;
        self.controllable_external = true;
        self.frames = 0;
        self.updates_sent = 0;
        self.update_time = 1.0;
        self.force_resync = true;
        self.removed_local = false;
        self.round_results.clear();
        self.team_kills = [0; 4];
        self.overtime_started = false;
        self.overtime_time_left = 0.0;
        self.race_finished_count = 0;
        self.round_started_frames = 0.0;
        self.pending.clear();
        self.enable_spawning = true;
        self.limit_camera = (0, 0);
        self.active_poll = vote::NONE;
        self.active_poll_time_left = 0.0;
        self.shared.borrow_mut().enable_spawning = true;
        self.shared.borrow_mut().treasure.clear();
        self.race = Default::default();
        self.ctf_flags.clear();
        self.ctf_captures = [0; 4];
        {
            let mut sh = self.shared.borrow_mut();
            sh.running = false;
            sh.deaths.clear();
        }
        // Initialize(): every peer checks the assets again and has no player
        for d in self.peers.values_mut() {
            d.level = PeerLevel::Validating;
            d.last_updated = 0;
            d.player = None;
            d.keys_frame = 0;
        }
        Some(name)
    }


    fn on_event(&mut self, lvl: &mut Level, e: ServerEvent) {
        match e {
            ServerEvent::Joined { peer } => {
                let (name, fur) = self.net.peers.get(&peer).and_then(|p| p.auth.as_ref()).map(|a| (String::from_utf8_lossy(&a.name).into_owned(), a.fur_color)).unwrap_or_default();
                let (admin, uuid, addr) = self.net.peers.get(&peer).map(|p| (p.admin, p.auth.as_ref().map(|a| a.uuid).unwrap_or_default(), p.addr)).unwrap_or_default();
                eprintln!("res-server: \"{name}\" joined [{peer}]");
                // HandleClientPacketAuth(): the others hear of it
                let w = Self::peer_property(1, peer, &name);
                self.send_to_others(peer, channel::MAIN, sp::PEER_SET_PROPERTY, &w);
                self.peers.insert(
                    peer,
                    Peer { level: PeerLevel::LevelSent, name, fur, team: 0, preferred_team: 255, preferred_type: None, ledge_climb: true, player: None, last_updated: 0, last_lights: Vec::new(), flags: 0, keys_frame: 0, awaiting_respawn_ack: false, kills: 0, deaths: 0, points: 0, laps: 0, treasure_collected: 0, position_in_round: 0, points_in_round: 0, just_warped: false, stood_on_sent: false, sugar_rush_sent: false, carry_over: None, spectating: 0, laps_elapsed_frames: 0.0, race_progress: 0.0, race_finish_order: 0, race_finish_frames: 0.0, join_cooldown_frames: 0.0, admin, uuid, addr, team_locked: false, team_switch_cooldown: 0.0, voted_yes: false, idle_frames: 0.0, restore_deaths: None },
                );
            }
            ServerEvent::LevelSent { peer } => {
                if let Some(d) = self.peers.get_mut(&peer) {
                    if d.level == PeerLevel::Validating {
                        d.level = PeerLevel::LevelSent;
                    }
                }
            }
            ServerEvent::Left { peer, reason } => {
                if let Some(d) = self.peers.remove(&peer) {
                    eprintln!("res-server: \"{}\" left [{peer}] ({reason:?})", d.name);
                    // OnPeerDisconnected()
                    let w = Self::peer_property(2, peer, &d.name);
                    self.send_to_others(peer, channel::MAIN, sp::PEER_SET_PROPERTY, &w);
                    if let Some((index, id)) = d.player {
                        if let Some(i) = lvl.inputs.get_mut(index as usize) {
                            *i = Default::default();
                        }
                        // eraseUnordered(): the last player takes the place
                        if let Some(i) = lvl.players.iter().position(|&p| p == id) {
                            lvl.players.swap_remove(i);
                        }
                        let pos = lvl.actor(id).map(|a| a.base().pos).unwrap_or_default();
                        if let Some(a) = lvl.actor(id) {
                            // out of the bounds, so it triggers nothing on the way
                            let b = a.base_mut();
                            b.pos = Vec2::new(-1_000_000.0, -1_000_000.0);
                            b.state |= state::IS_DESTROYED;
                        }
                        let mut w = resnet::codec::Writer::new();
                        w.var_u32(index);
                        self.send_to_others(peer, channel::MAIN, sp::DESTROY_REMOTE_ACTOR, &w.buf);
                        let treasure_mode = matches!(self.cfg.game_mode, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT);
                        if self.level_state == level_state::WAITING_FOR_MIN_PLAYERS {
                            self.waiting_for_player_count = self.cfg.min_player_count as i32 - self.non_spectate_player_count();
                            self.pending.push(Pending::SendLevelState);
                        } else if self.level_state == level_state::RUNNING && treasure_mode {
                            // all of the treasure drops
                            let lost = self.shared.borrow_mut().treasure.remove(&index).unwrap_or(0);
                            if lost > 0 {
                                self.pending.push(Pending::TreasureDrop(lost, pos));
                            }
                            if self.auto_weight_treasure {
                                self.synchronize_game_mode();
                            }
                        }
                        if self.level_state == level_state::RUNNING && is_team_game_mode(self.cfg.game_mode) {
                            self.pending.push(Pending::Rebalance);
                        }
                        // leaving can decide the round (elimination, an emptied team)
                        if self.level_state == level_state::RUNNING {
                            self.pending.push(Pending::CheckGameEnds);
                        }
                        self.shared.borrow_mut().treasure.remove(&index);
                    }
                }
            }
            ServerEvent::Packet { peer, ty, data, .. } => {
                if !self.peers.contains_key(&peer) {
                    return;
                }
                let Ok(p) = gs::read_client(ty, &data) else {
                    // the C++ ignores what it cannot read
                    return;
                };
                self.on_packet(lvl, peer, p);
            }
        }
    }

    fn on_packet(&mut self, lvl: &mut Level, peer: usize, p: ClientGame) {
        match p {
            ClientGame::LevelReady { flags } => {
                let welcome = self.cfg.welcome_message.clone();
                let allowed = self.cfg.allowed_player_types;
                let Some(d) = self.peers.get_mut(&peer) else { return };
                d.ledge_climb = flags & 0x02 != 0;
                if d.level < PeerLevel::Loaded {
                    d.level = PeerLevel::Loaded;
                    // the boss health went out only on change, which this peer missed: resent next frame
                    self.active_boss_health = -1;
                }
                if d.preferred_type.is_none() {
                    // the in-game lobby, to newly connected players: set visibility | show | welcome message
                    let mut w = resnet::codec::Writer::new();
                    w.u8(0x01 | 0x02 | 0x04).u8(allowed).str_var(welcome.as_bytes());
                    self.send(peer, channel::MAIN, sp::SHOW_IN_GAME_LOBBY, &w.buf);
                }
            }
            ClientGame::PlayerReady { player_type, team } => {
                use jazz2_core::actors::player::player_type as pt;
                let Some(d) = self.peers.get_mut(&peer) else { return };
                if d.level != PeerLevel::Loaded && d.level != PeerLevel::Synchronized {
                    return;
                }
                if player_type != pt::JAZZ && player_type != pt::SPAZ && player_type != pt::LORI {
                    return;
                }
                d.preferred_type = Some(player_type);
                // a team forced by the server stays
                if !d.team_locked {
                    d.preferred_team = team;
                }
                if d.level == PeerLevel::Synchronized {
                    d.level = PeerLevel::Ready;
                }
            }
            ClientGame::PlayerUpdate { index, now, pos, speed, flags } => self.player_update(lvl, peer, index, now, pos, speed, flags),
            ClientGame::Chat { index, text } => {
                let Some(d) = self.peers.get(&peer) else { return };
                if d.player.map(|p| p.0) != Some(index) || text.is_empty() {
                    return;
                }
                if text.len() > 1024 {
                    return;
                }
                if text.starts_with('/') {
                    let admin = d.admin;
                    self.send_message(peer, MSG_ECHO, &text);
                    self.process_command(lvl, peer, &text, admin);
                    return;
                }
                if is_cheat(&text) {
                    // IsCheatingAllowed(): AllowCheats, then admins anywhere and the others in co-op only
                    let allowed = self.cfg.allow_cheats && (d.admin || self.cfg.game_mode == mode::COOPERATION);
                    self.send_message(peer, MSG_ECHO, &text);
                    if allowed {
                        // the cheats themselves are not ported yet
                        eprintln!("res-server: cheat \"{text}\" from [{peer}] not applied (not ported)");
                    } else {
                        self.send_message(peer, MSG_ERROR, "Cheats are not allowed in current context");
                    }
                    return;
                }
                let colour = if d.admin { "#907060" } else { "#709060" };
                let line = format!("\x0c[c:{colour}]{}:\x0c[/c] {}", d.name, text);
                eprintln!("res-server: {}: {}", d.name, text);
                let w = gs::write::chat(index, MSG_CHAT, &line);
                self.broadcast(PeerLevel::Validating, None, channel::MAIN, sp::CHAT_MESSAGE, &w);
            }
            ClientGame::ForceResyncActors => self.force_resync = true,
            ClientGame::Spectate { index, enable } => {
                // HandleClientPacketPlayerSpectateRequest()
                let Some(d) = self.peers.get(&peer) else { return };
                if d.player.map(|p| p.0) != Some(index) {
                    return;
                }
                if !self.cfg.enable_spectate || (d.spectating & spectate::MASK == spectate::FORCED && !enable) {
                    // disabled or forced: denied
                    return;
                }
                eprintln!("res-server: player {index} \"{}\" [{peer}] {} spectating", d.name, if enable { "started" } else { "stopped" });
                self.set_player_spectate_mode(lvl, peer, if enable { spectate::REQUESTED } else { spectate::NONE });
                if enable {
                    // fewer players can end the round (elimination)
                    self.check_game_ends(lvl);
                }
            }
            ClientGame::ChangeWeapon { index, weapon } => {
                use jazz2_core::actors::player::weapon_reason;
                let Some(d) = self.peers.get(&peer) else { return };
                let Some((own, id)) = d.player else { return };
                if own != index {
                    return;
                }
                let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { return };
                let w = weapon as usize;
                if w >= p.weapon_ammo.len() || p.weapon_ammo[w] == 0 {
                    // denied: the current weapon goes back to the client
                    p.notify_server(PlayerEvent::WeaponChanged(weapon_reason::ROLLBACK));
                    return;
                }
                p.current_weapon = w;
                p.notify_server(PlayerEvent::WeaponChanged(weapon_reason::USER));
            }
            ClientGame::AckWarped { index, seq, pos, speed } => {
                let spawns = lvl.events.mp_spawn_points.clone();
                let Some(d) = self.peers.get_mut(&peer) else { return };
                let Some((own, id)) = d.player else { return };
                // only for a warp or respawn the server started (LastUpdated parked at the maximum)
                if own != index || d.last_updated != u64::MAX {
                    return;
                }
                let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { return };
                const MAX_ACK_DEVIATION: f32 = 200.0;
                let cur = p.base.pos;
                // a respawn or a warp to a start position (round start) may be acked at another start position
                let to_start = d.awaiting_respawn_ack || lvl_spawn_near(&spawns, (cur.x, cur.y), 200.0);
                let start_to_start = to_start && lvl_spawn_near(&spawns, pos, 64.0);
                d.awaiting_respawn_ack = false;
                let (dx, dy) = (pos.0 - cur.x, pos.1 - cur.y);
                let accepted = if dx * dx + dy * dy > MAX_ACK_DEVIATION * MAX_ACK_DEVIATION && !start_to_start {
                    eprintln!("res-server: player {index} \"{}\" acknowledged a warp at an unexpected position, keeping the authoritative one", d.name);
                    (cur.x, cur.y)
                } else {
                    pos
                };
                d.last_updated = seq;
                d.just_warped = true;
                // ForceResyncWithServer()
                p.base.pos = Vec2::new(accepted.0, accepted.1);
                p.base.speed = Vec2::new(speed.0, speed.1);
                if let Some(o) = p.online.as_mut() {
                    o.can_take_damage = true;
                }
            }
            ClientGame::KeyPress { index, keys } => {
                use jazz2_core::level::action;
                let frames = self.frames;
                let Some(d) = self.peers.get_mut(&peer) else { return };
                if d.player.map(|p| p.0) != Some(index) || index as usize >= lvl.inputs.len() {
                    return;
                }
                let i = &mut lvl.inputs[index as usize];
                if d.keys_frame != frames {
                    d.keys_frame = frames;
                    i.pressed_last = i.pressed;
                }
                // weapon changes come as PlayerChangeWeaponRequest, the server ignores these keys
                let mut weapon_keys = 1u64 << action::CHANGE_WEAPON;
                for a in action::SWITCH_TO_BLASTER..=action::SWITCH_TO_THUNDERBOLT {
                    weapon_keys |= 1u64 << a;
                }
                i.pressed = keys & !(weapon_keys | weapon_keys << 32);
                let bit = |a: u32| keys & (1u64 << a) != 0;
                let x = if bit(action::LEFT) { -1.0 } else if bit(action::RIGHT) { 1.0 } else { 0.0 };
                let y = if bit(action::UP) { -1.0 } else if bit(action::DOWN) { 1.0 } else { 0.0 };
                i.movement = jazz2_core::actors::Vec2::new(x, y);
            }
            ClientGame::ChangeCharacter { index, player_type } => self.pending.push(Pending::ChangeCharacter(peer, index, player_type)),
            ClientGame::ChangeTeam { team } => {
                let Some(d) = self.peers.get(&peer) else { return };
                let Some((index, _)) = d.player else { return };
                eprintln!("res-server: player {index} \"{}\" [{peer}] requesting team change to {team}", d.name);
                self.pending.push(Pending::ChangeTeam(peer, team));
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn player_update(&mut self, lvl: &mut Level, peer: usize, index: u32, now: u64, pos: (f32, f32), speed: (f32, f32), flags: u32) {
        let Some(d) = self.peers.get_mut(&peer) else { return };
        let Some((own, id)) = d.player else { return };
        if own != index || d.last_updated >= now {
            if res_debug() && own == index {
                eprintln!("res-server debug: player {index} update {now} dropped (last {})", d.last_updated);
            }
            return;
        }
        let Some(a) = lvl.actor(id) else { return };
        // a warp or respawn not sent yet parks `LastUpdated` at UINT64_MAX at once in the C++ (no stale
        // position may come in before the client acks it)
        let pending_warp = a
            .as_any()
            .downcast_ref::<Player>()
            .and_then(|p| p.online.as_ref())
            .is_some_and(|o| o.events.iter().any(|e| matches!(e, PlayerEvent::Warped(_) | PlayerEvent::Respawn { .. })));
        if pending_warp {
            if res_debug() {
                eprintln!("res-server debug: player {index} update dropped (warp not sent yet)");
            }
            return;
        }
        let mut delta = now.saturating_sub(d.last_updated);
        if delta > 2000 {
            delta = 2000;
        }
        let max_step = MAX_PLAUSIBLE_STEP + MAX_PLAUSIBLE_SPEED * 60.0 * (delta as f32 / 1000.0);
        let first = d.last_updated == 0;
        d.last_updated = now;
        d.flags = flags;
        let (mut x, mut y) = pos;
        let (mut sx, mut sy) = speed;
        let mut corrected = false;
        if sx.abs() > MAX_PLAUSIBLE_SPEED || sy.abs() > MAX_PLAUSIBLE_SPEED {
            eprintln!("res-server: clamped implausible speed from player {index} \"{}\" ({sx:.1}, {sy:.1})", d.name);
            sx = sx.clamp(-MAX_PLAUSIBLE_SPEED, MAX_PLAUSIBLE_SPEED);
            sy = sy.clamp(-MAX_PLAUSIBLE_SPEED, MAX_PLAUSIBLE_SPEED);
            corrected = true;
        }
        let cur = a.base().pos;
        // the first update in a level may move a player from start point to start point (JJ2 clients through
        // the bridge choose their own), as the C++ server allows
        let near_start = |p: (f32, f32), r: f32| lvl_spawn_near(&lvl.events.mp_spawn_points, p, r);
        let start_to_start = first && near_start((cur.x, cur.y), 200.0) && near_start((x, y), 64.0);
        // a spectator's position is only its camera: nothing to check
        let (just_warped, spectating) = (d.just_warped, d.spectating & spectate::MASK != spectate::NONE);
        if !just_warped && !spectating && !start_to_start {
            let (dx, dy) = (x - cur.x, y - cur.y);
            if dx * dx + dy * dy > max_step * max_step {
                eprintln!("res-server: rejected implausible teleport from player {index} \"{}\" ({} px in one update, budget {} px)", d.name, (dx * dx + dy * dy).sqrt() as i32, max_step as i32);
                x = cur.x;
                y = cur.y;
                corrected = true;
            }
        }
        let Some(a) = lvl.actor(id) else { return };
        let ext = a.base().external_force;
        if a.base().health > 0 {
            let b = a.base_mut();
            b.pos.x = x;
            b.pos.y = y;
            b.speed.x = sx;
            b.speed.y = sy;
            b.set(state::IS_FACING_LEFT, flags & player_flags::IS_FACING_LEFT != 0);
        }
        if corrected {
            let mut w = resnet::codec::Writer::new();
            w.var_u32(index).i32((x * 512.0) as i32).i32((y * 512.0) as i32);
            for v in [sx, sy, ext.x, ext.y] {
                w.u16((v * 512.0) as i16 as u16);
            }
            self.send(peer, channel::MAIN, sp::PLAYER_MOVE_INSTANTLY, &w.buf);
        }
    }

    /// The packet that makes `id` on a client: CreateMirroredActor (from the event at its origin tile; `None`
    /// when the tile has no event left) or CreateRemoteActor
    /// What the level's frame left in the outbox (`AddActor()`, `BeforeActorDestroyed()`, `PlaySfx()`)
    fn flush_remoting(&mut self, lvl: &mut Level) {
        let out = REMOTER.with_borrow_mut(|r| {
            drain_tile_remote(lvl, r);
            std::mem::take(&mut r.outbox)
        });
        for (ty, p, exclude, loaded) in out {
            let skip = exclude.and_then(|i| self.peers.iter().find(|(_, d)| d.player.map(|p| p.0 as u8) == Some(i)).map(|(p, _)| *p));
            // an actor's RPC goes to every peer with the level loaded, the rest to the synchronized ones
            let min = if loaded { PeerLevel::Loaded } else { PeerLevel::Synchronized };
            self.broadcast(min, skip, channel::MAIN, ty, &p);
        }
    }

    /// `OnBeginFrame()`: the sounds of actors that had no id yet
    fn flush_pending_sfx(&mut self) {
        let out: Vec<Vec<u8>> = REMOTER.with_borrow_mut(|r| {
            let pending = std::mem::take(&mut r.pending_sfx);
            pending.into_iter().filter_map(|(id, key, gain, pitch)| r.remoting.get(&id).map(|x| sfx_packet(x.remote_id, &key, gain, pitch))).collect()
        });
        for p in out {
            self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::PLAY_SFX, &p);
        }
    }

    /// The players' queued `MpLevelHandler::HandlePlayer*()` calls, as packets
    fn drain_events(&mut self, lvl: &mut Level) {
        // BeginLevelChange() in co-op: the end of an episode moves the playlist on once the warp-out is over
        let (end_of_episode, fade_out) = {
            let mut sh = self.shared.borrow_mut();
            (std::mem::take(&mut sh.end_of_episode), sh.fade_out.take())
        };
        if end_of_episode && !self.cfg.playlist.is_empty() {
            self.cfg.playlist_index += 1;
            if self.cfg.playlist_index >= self.cfg.playlist.len() as i64 {
                self.cfg.playlist_index = 0;
                if self.cfg.randomize_playlist {
                    lvl.rng.shuffle(&mut self.cfg.playlist);
                }
            }
            self.enqueued_playlist_change = true;
        }
        // EndGameForInitiator: the player who escaped with enough treasure wins
        let exits = std::mem::take(&mut self.shared.borrow_mut().exits);
        for index in exits {
            self.sync_treasure();
            if self.level_state != level_state::RUNNING {
                continue;
            }
            if let Some(peer) = self.peers.iter().find(|(_, d)| d.player.map(|p| p.0) == Some(index)).map(|(p, _)| *p) {
                self.calculate_position_in_round(lvl, false);
                self.end_game(lvl, Some(peer));
            }
        }
        let players: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
        for (peer, index, id) in players {
            let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { continue };
            // RemotePlayerOnServer::OnUpdate(): the owning client can't see these, sent on change
            let (stood_on, sugar) = (p.being_stood_on, p.sugar_rush_left);
            if let Some(d) = self.peers.get_mut(&peer) {
                let mut out = Vec::new();
                if stood_on != d.stood_on_sent {
                    d.stood_on_sent = stood_on;
                    let mut w = resnet::codec::Writer::new();
                    w.u8(player_prop::BEING_STOOD_ON).var_u32(index).u8(stood_on as u8);
                    out.push(w.buf);
                }
                if (sugar > 0.0) != d.sugar_rush_sent {
                    d.sugar_rush_sent = sugar > 0.0;
                    let mut w = resnet::codec::Writer::new();
                    w.u8(player_prop::SUGAR_RUSH).var_u32(index).var_i32(if sugar > 0.0 { sugar as i32 } else { 0 });
                    out.push(w.buf);
                }
                for b in out {
                    self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &b);
                }
            }
            let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { continue };
            let Some(o) = p.online.as_mut() else { continue };
            if o.events.is_empty() {
                continue;
            }
            let events = std::mem::take(&mut o.events);
            for ev in events {
                let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { break };
                let mut w = resnet::codec::Writer::new();
                let prop = |w: &mut resnet::codec::Writer, ty: u8| {
                    w.u8(ty).var_u32(index);
                };
                match ev {
                    PlayerEvent::CtfDrop(pos) => {
                        self.drop_ctf_flag(index, pos);
                        continue;
                    }
                    PlayerEvent::Respawn { pos, near } => {
                        let d = self.peers.get_mut(&peer).unwrap();
                        d.last_updated = u64::MAX;
                        d.awaiting_respawn_ack = near;
                        w.var_u32(index).i32((pos.x * 512.0) as i32).i32((pos.y * 512.0) as i32);
                        self.send(peer, channel::MAIN, sp::PLAYER_RESPAWN, &w.buf);
                        continue;
                    }
                    PlayerEvent::BossRollback(pos) => {
                        let others: Vec<(usize, u32)> = self.peers.iter()
                            .filter(|(p, d)| **p != peer && d.player.is_some())
                            .map(|(p, d)| (*p, d.player.unwrap().0)).collect();
                        for (to, i) in others {
                            self.peers.get_mut(&to).unwrap().last_updated = u64::MAX;
                            let mut rw = resnet::codec::Writer::new();
                            rw.var_u32(i).i32((pos.x * 512.0) as i32).i32((pos.y * 512.0) as i32);
                            self.send(to, channel::MAIN, sp::PLAYER_RESPAWN, &rw.buf);
                        }
                        self.rollback_level_state(lvl);
                        let path = self.music_default_path.clone();
                        lvl.server_calls.push(jazz2_core::level::server::ServerCall::Music { path, set_default: false, force: false });
                        self.send_server_calls(lvl);
                        continue;
                    }
                    PlayerEvent::FlushRemoting => {
                        self.flush_remoting(lvl);
                        continue;
                    }
                    PlayerEvent::Died => {
                        self.check_game_ends(lvl);
                        continue;
                    }
                    PlayerEvent::TakeDamage { push_force, health, attacker, .. } => {
                        w.var_u32(index).var_i32(health).u16((push_force * 512.0) as i16 as u16);
                        self.send(peer, channel::MAIN, sp::PLAYER_TAKE_DAMAGE, &w.buf);
                        if health <= 0 && self.shared.borrow().running {
                            self.player_killed(peer, index, attacker);
                        }
                        continue;
                    }
                    PlayerEvent::Bumped => {
                        let b = &p.base;
                        if res_debug() {
                            eprintln!("res-server debug: player {index} bumped at {:.0},{:.0}", b.pos.x, b.pos.y);
                        }
                        w.var_u32(index).i32((b.pos.x * 512.0) as i32).i32((b.pos.y * 512.0) as i32);
                        for v in [b.speed.x, b.speed.y, b.external_force.x, b.external_force.y] {
                            w.u16((v * 512.0) as i16 as u16);
                        }
                        self.send(peer, channel::MAIN, sp::PLAYER_MOVE_INSTANTLY, &w.buf);
                        continue;
                    }
                    PlayerEvent::Health => {
                        prop(&mut w, player_prop::HEALTH);
                        w.var_i32(p.base.health);
                    }
                    PlayerEvent::Score => {
                        prop(&mut w, player_prop::SCORE);
                        w.var_i32(p.score);
                    }
                    PlayerEvent::Ammo(weapon) => {
                        prop(&mut w, player_prop::WEAPON_AMMO);
                        let ammo = p.weapon_ammo.get(weapon).copied().unwrap_or(0);
                        w.u8(weapon as u8).u16(ammo_to_wire(ammo));
                    }
                    PlayerEvent::WeaponUpgrades(weapon) => {
                        prop(&mut w, player_prop::WEAPON_UPGRADES);
                        w.u8(weapon as u8).u8(p.weapon_upgrades.get(weapon).copied().unwrap_or(0));
                    }
                    PlayerEvent::Invulnerability(time, ty) => {
                        prop(&mut w, player_prop::INVULNERABLE);
                        w.var_i32(time as i32).u8(ty as u8);
                    }
                    PlayerEvent::Freeze(time) => {
                        prop(&mut w, player_prop::FREEZE);
                        w.var_i32(time as i32);
                    }
                    PlayerEvent::Dizzy(time) => {
                        prop(&mut w, player_prop::DIZZY);
                        w.var_i32(time as i32);
                    }
                    PlayerEvent::Shield => {
                        // to every synchronized peer: they all draw the shield
                        prop(&mut w, player_prop::SHIELD);
                        w.u8(p.active_shield).var_i32(p.active_shield_time as i32);
                        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                        continue;
                    }
                    PlayerEvent::MorphTo => {
                        let path = p.base.metadata.as_ref().map(|m| m.path.replace('\\', "/")).unwrap_or_default();
                        let ty = p.player_type;
                        let mut m = resnet::codec::Writer::new();
                        m.var_u32(index).u8(0).var_u32(path.len() as u32);
                        m.buf.extend_from_slice(path.as_bytes());
                        self.broadcast(PeerLevel::Validating, Some(peer), channel::MAIN, sp::CHANGE_REMOTE_ACTOR_METADATA, &m.buf);
                        prop(&mut w, player_prop::PLAYER_TYPE);
                        w.u8(ty);
                    }
                    PlayerEvent::WeaponChanged(reason) => {
                        w.var_u32(index).u8(p.current_weapon as u8).u8(reason);
                        self.send(peer, channel::MAIN, sp::PLAYER_CHANGE_WEAPON, &w.buf);
                        continue;
                    }
                    PlayerEvent::Warped(flags) => {
                        if res_debug() {
                            eprintln!("res-server debug: player {index} warped to {:.0},{:.0} (flags {flags:#x})", p.base.pos.x, p.base.pos.y);
                        }
                        // HandlePlayerWarped()
                        let b = &p.base;
                        w.var_u32(index).i32((b.pos.x * 512.0) as i32).i32((b.pos.y * 512.0) as i32);
                        for v in [b.speed.x, b.speed.y, b.external_force.x, b.external_force.y] {
                            w.u16((v * 512.0) as i16 as u16);
                        }
                        self.peers.get_mut(&peer).unwrap().just_warped = true;
                        let lap = flags & jazz2_core::actors::player::warp_flags::INCREMENT_LAPS != 0 && self.level_state == level_state::RUNNING;
                        if lap {
                            let elapsed = lvl.elapsed_frames;
                            let d = self.peers.get_mut(&peer).unwrap();
                            // no two laps in a row
                            if elapsed - d.laps_elapsed_frames > 2.0 * FRAMES_PER_SECOND {
                                d.laps += 1;
                                d.laps_elapsed_frames = elapsed;
                                // back at the start line: the progress starts over
                                d.race_progress = 0.0;
                                eprintln!("res-server: player {index} \"{}\" finished lap ({})", d.name, d.laps);
                                self.check_game_ends(lvl);
                            } else {
                                eprintln!("res-server: player {index} \"{}\" attempted to increment laps twice in a row", d.name);
                            }
                        }
                        let d = self.peers.get_mut(&peer).unwrap();
                        // no position updates (or teleport checks) until the client acks the warp
                        d.last_updated = u64::MAX;
                        d.awaiting_respawn_ack = false;
                        if lap {
                            let laps = d.laps;
                            let mut lw = resnet::codec::Writer::new();
                            lw.u8(player_prop::LAPS).var_u32(index).var_u32(laps).var_u32(self.cfg.total_laps);
                            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &lw.buf);
                        }
                        self.send(peer, channel::MAIN, sp::PLAYER_MOVE_INSTANTLY, &w.buf);
                        continue;
                    }
                    PlayerEvent::LevelChanging(exit_type) => {
                        // HandlePlayerLevelChanging(): the client plays the warp out itself
                        w.var_u32(index).u8(exit_type);
                        self.send(peer, channel::MAIN, sp::PLAYER_WARP_IN, &w.buf);
                        continue;
                    }
                    PlayerEvent::BeforeWarp(flags) => {
                        // HandlePlayerBeforeWarp(): a fast warp needs only the PlayerMoveInstantly
                        use jazz2_core::actors::player::warp_flags;
                        if flags & (warp_flags::FAST | warp_flags::SKIP_WARP_IN) == 0 {
                            w.var_u32(index).u8(0xFF);
                            self.send(peer, channel::MAIN, sp::PLAYER_WARP_IN, &w.buf);
                        }
                        continue;
                    }
                    PlayerEvent::Push(speed_x) => {
                        // HandlePlayerPush()
                        w.var_u32(index).i32((speed_x * 512.0) as i32);
                        self.send(peer, channel::MAIN, sp::PLAYER_PUSH, &w.buf);
                        continue;
                    }
                    PlayerEvent::Spring { pos, force, keep_x, keep_y } => {
                        // HandlePlayerSpring()
                        let flags = (keep_x as u8) | (keep_y as u8) << 1;
                        w.var_u32(index).i32((pos.0 * 512.0) as i32).i32((pos.1 * 512.0) as i32);
                        w.u16((force.0 * 512.0) as i16 as u16).u16((force.1 * 512.0) as i16 as u16).u8(flags);
                        self.send(peer, channel::MAIN, sp::PLAYER_ACTIVATE_SPRING, &w.buf);
                        continue;
                    }
                    PlayerEvent::WeaponFlare => {
                        w.var_u32(index);
                        self.send(peer, channel::MAIN, sp::PLAYER_EMIT_WEAPON_FLARE, &w.buf);
                        continue;
                    }
                    PlayerEvent::Gems { gem_type, count, treasure } => {
                        prop(&mut w, player_prop::GEMS);
                        w.u8(gem_type).var_i32(count);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                        let mut tw = resnet::codec::Writer::new();
                        tw.u8(player_prop::TREASURE_COLLECTED).var_u32(index).var_u32(treasure);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &tw.buf);
                        continue;
                    }
                    PlayerEvent::Coins { prev, new } => {
                        if self.cfg.game_mode == mode::COOPERATION {
                            // coins are shared in co-op: the increment goes onto every other player, and every
                            // peer is told its count
                            if prev < new {
                                for other in lvl.players.clone().into_iter().filter(|&o| o != id) {
                                    if let Some(o) = lvl.actor(other).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                                        o.coins += new - prev;
                                    }
                                }
                            }
                            let all: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
                            for (to, i, pid) in all {
                                let Some(coins) = lvl.actor(pid).and_then(|a| a.as_any().downcast_mut::<Player>()).map(|o| o.coins) else { continue };
                                let mut cw = resnet::codec::Writer::new();
                                cw.u8(player_prop::COINS).var_u32(i).var_i32(coins);
                                self.send(to, channel::MAIN, sp::PLAYER_SET_PROPERTY, &cw.buf);
                            }
                            continue;
                        }
                        prop(&mut w, player_prop::COINS);
                        w.var_i32(new);
                    }
                    PlayerEvent::Modifier(modifier, decor) => {
                        let actor = decor.and_then(|d| REMOTER.with_borrow(|r| r.remoting.get(&d).map(|x| x.remote_id))).unwrap_or(u32::MAX);
                        prop(&mut w, player_prop::MODIFIER);
                        w.u8(modifier).var_u32(actor);
                    }
                    PlayerEvent::AmbientLight { value, apply_now, as_checkpoint } => {
                        let flags = (apply_now as u8) | (as_checkpoint as u8) << 1;
                        if flags == 0 {
                            continue;
                        }
                        prop(&mut w, player_prop::AMBIENT_LIGHT);
                        w.u8(flags);
                        w.buf.extend_from_slice(&value.to_le_bytes());
                    }
                    PlayerEvent::Treasure { value, check } => {
                        self.peers.get_mut(&peer).unwrap().treasure_collected = value;
                        prop(&mut w, player_prop::TREASURE_COLLECTED);
                        w.var_u32(value);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                        if check {
                            self.sync_treasure();
                            self.check_game_ends(lvl);
                        }
                        continue;
                    }
                }
                self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
            }
        }
        // after the players' WarpIn (OnLevelChanging() runs inside the base BeginLevelChange())
        if let Some(delay) = fade_out {
            let mut w = resnet::codec::Writer::new();
            w.var_i32(delay);
            self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::FADE_OUT, &w.buf);
        }
        self.send_server_calls(lvl);
    }

    /// `LimitCameraView()`, `OverrideCameraView()` and `ShakeCameraViewNear()` on the server: what the level
    /// queued goes to the players
    fn send_server_calls(&mut self, lvl: &mut Level) {
        use jazz2_core::level::server::ServerCall;
        let calls = std::mem::take(&mut lvl.server_calls);
        for call in calls {
            let players: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
            match call {
                ServerCall::Limit { pos, left, width } => {
                    if self.limit_camera == (left, width) {
                        continue;
                    }
                    self.limit_camera = (left, width);
                    for (peer, index, _) in players {
                        let mut w = resnet::codec::Writer::new();
                        w.u8(player_prop::LIMIT_CAMERA_VIEW).var_u32(index).var_i32(left).var_i32(width);
                        w.var_i32(pos.x as i32).var_i32(pos.y as i32);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                    }
                }
                ServerCall::Override { player_index, x, y, top_left } => {
                    let Some(&(peer, index, _)) = players.iter().find(|(_, i, _)| *i as usize == player_index) else { continue };
                    // an axis that follows the player goes as INT32_MIN, one that stays as it is as INT32_MAX
                    let fixed = |v: f32| if v.is_nan() { i32::MAX } else if v.is_infinite() { i32::MIN } else { (v * 100.0).clamp(-2.0e9, 2.0e9) as i32 };
                    let mut w = resnet::codec::Writer::new();
                    w.u8(player_prop::OVERRIDE_CAMERA_VIEW).var_u32(index).var_i32(fixed(x)).var_i32(fixed(y)).u8(top_left as u8);
                    self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                }
                ServerCall::Weather(ty, intensity) => {
                    let mut w = resnet::codec::Writer::new();
                    w.u8(level_prop::WEATHER).u8(ty).u8(intensity);
                    self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
                }
                ServerCall::Music { path, set_default, force } => {
                    lvl.music_path = path.clone();
                    if set_default {
                        self.music_default_path = path.clone();
                    }
                    let mut w = resnet::codec::Writer::new();
                    w.u8(level_prop::MUSIC).u8((set_default as u8) | (force as u8) << 1).str_var(path.as_bytes());
                    self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
                }
                ServerCall::LevelText { id, text } => {
                    let mut w = resnet::codec::Writer::new();
                    w.u8(level_prop::LEVEL_TEXT).var_u32(id).str_var(text.as_bytes());
                    self.broadcast(PeerLevel::Loaded, None, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
                }
                ServerCall::ShakeNear { pos, duration } => {
                    for (peer, index, id) in players {
                        let Some(p) = lvl.actor(id).map(|a| a.base().pos) else { continue };
                        let (dx, dy) = (p.x - pos.x, p.y - pos.y);
                        if (dx * dx + dy * dy).sqrt() <= 800.0 {
                            let mut w = resnet::codec::Writer::new();
                            w.u8(player_prop::SHAKE_CAMERA_VIEW).var_u32(index).var_i32((duration * 100.0) as i32);
                            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                        }
                    }
                }
            }
        }
    }

    /// `HandlePlayerTakeDamage()`'s kill part: deaths, kills, the roasted line
    fn player_killed(&mut self, peer: usize, index: u32, attacker: Option<ActorId>) {
        let team_mode = is_team_game_mode(self.cfg.game_mode);
        let Some(d) = self.peers.get_mut(&peer) else { return };
        d.deaths += 1;
        let (deaths, victim, team) = (d.deaths, d.name.clone(), d.team);
        self.shared.borrow_mut().deaths.insert(index, deaths);
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::DEATHS).var_u32(index).var_u32(deaths);
        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        if let Some(prev) = self.peers.get_mut(&peer).and_then(|d| d.restore_deaths.take()) {
            self.peers.get_mut(&peer).unwrap().deaths = prev;
            self.shared.borrow_mut().deaths.insert(index, prev);
        }
        let killer = attacker.and_then(|a| self.peers.iter().find(|(_, d)| d.player.map(|p| p.1) == Some(a)).map(|(p, _)| *p));
        let mut w = resnet::codec::Writer::new();
        w.u8(PEER_ROASTED).var_u64(peer as u64);
        w.u8(victim.len().min(255) as u8);
        w.buf.extend_from_slice(&victim.as_bytes()[..victim.len().min(255)]);
        match killer {
            Some(kp) => {
                let k = self.peers.get_mut(&kp).unwrap();
                // no kill for a teamkill (or a self-kill in a team mode)
                let team_kill = kp != peer && team_mode && k.team == team;
                if !team_kill {
                    k.kills += 1;
                    if team_mode && (k.team as usize) < self.team_kills.len() {
                        self.team_kills[k.team as usize] += 1;
                    }
                    let (ki, kills) = (k.player.map(|p| p.0).unwrap_or(0), k.kills);
                    let mut kw = resnet::codec::Writer::new();
                    kw.u8(player_prop::KILLS).var_u32(ki).var_u32(kills);
                    self.send(kp, channel::MAIN, sp::PLAYER_SET_PROPERTY, &kw.buf);
                }
                let k = &self.peers[&kp];
                eprintln!("res-server: {victim} was roasted by {}", k.name);
                w.var_u64(kp as u64);
                w.u8(k.name.len().min(255) as u8);
                w.buf.extend_from_slice(&k.name.as_bytes()[..k.name.len().min(255)]);
            }
            None => {
                eprintln!("res-server: {victim} was roasted by environment");
                w.var_u64(0).u8(0);
            }
        }
        self.broadcast(PeerLevel::Validating, None, channel::MAIN, sp::PEER_SET_PROPERTY, &w.buf);
    }

    /// `SynchronizePeers()`: a peer that loaded the level gets the game mode, the positions, the level state,
    /// the tile map, the weather, the players and the actors; a ready one is spawned (on the next update tick)
    fn synchronize_peers(&mut self, lvl: &mut Level) {
        let peers: Vec<usize> = self.peers.keys().copied().collect();
        for peer in peers {
            let time_mult = self.time_mult;
            if let Some(d) = self.peers.get_mut(&peer) {
                if d.team_switch_cooldown > 0.0 {
                    d.team_switch_cooldown -= time_mult;
                }
            }
            let Some(d) = self.peers.get(&peer) else { continue };
            if d.level == PeerLevel::Loaded {
                let ready = d.preferred_type.is_some();
                self.peers.get_mut(&peer).unwrap().level = if ready { PeerLevel::Ready } else { PeerLevel::Synchronized };
                eprintln!("res-server: syncing peer \"{}\" [{peer}]", self.peers[&peer].name);
                self.synchronize_game_mode();
                self.calculate_position_in_round(lvl, true);
                let w = self.level_state_packet();
                self.send(peer, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w);
                let mut tm = Vec::new();
                lvl.tile_map.serialize_resumable(&mut tm);
                self.send(peer, channel::MAIN, sp::SYNC_TILE_MAP, &tm);
                let mut w = resnet::codec::Writer::new();
                w.u8(level_prop::WEATHER).u8(lvl.weather.0).u8(lvl.weather.1);
                self.send(peer, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
                if lvl.music_path != self.music_default_path {
                    let mut w = resnet::codec::Writer::new();
                    w.u8(level_prop::MUSIC).u8(0).str_var(lvl.music_path.as_bytes());
                    self.send(peer, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
                }
                // the race track for the minimap
                if self.cfg.allow_minimap && !self.race.ordered.is_empty() {
                    let w = self.race.packet(true);
                    self.send(peer, channel::MAIN, sp::SYNC_RACE_CHECKPOINTS, &w);
                }
                // the players already in the level, in `_players` order
                let mut others: Vec<(u32, ActorId, String, u32, u8)> =
                    self.peers.values().filter_map(|d| d.player.map(|(i, id)| (i, id, d.name.clone(), d.fur, d.team))).collect();
                others.sort_by_key(|o| lvl.players.iter().position(|&p| p == o.1).unwrap_or(usize::MAX));
                for (index, id, name, fur, team) in others {
                    let Some(a) = lvl.actor(id) else { continue };
                    let v = player_view(a);
                    let shield = a.as_any().downcast_ref::<Player>().map(|p| (p.active_shield, p.active_shield_time)).unwrap_or((0, 0.0));
                    self.send(peer, channel::MAIN, sp::CREATE_REMOTE_ACTOR, &gs::write::create_remote_actor(index, &v));
                    self.send(peer, channel::MAIN, sp::MARK_REMOTE_ACTOR_AS_PLAYER, &gs::write::mark_remote_actor_as_player(index, &name, fur, team));
                    let spectating = self.peers.values().find(|d| d.player.map(|p| p.0) == Some(index)).map(|d| d.spectating).unwrap_or(0);
                    if spectating != spectate::NONE {
                        let mut w = resnet::codec::Writer::new();
                        w.u8(player_prop::SPECTATE).var_u32(index).u8(spectating);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                    }
                    if shield.0 != 0 && shield.1 > 0.0 {
                        let mut w = resnet::codec::Writer::new();
                        w.u8(player_prop::SHIELD).var_u32(index).u8(shield.0).var_i32(shield.1 as i32);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                    }
                }
                // and the other actors, in `_remotingActors` order (by remote id here)
                let mut ids: Vec<(u32, ActorId, bool)> = REMOTER.with_borrow(|r| r.remoting.iter().map(|(id, x)| (x.remote_id, *id, x.mirrored)).collect());
                ids.sort();
                for (remote_id, id, mirrored) in ids {
                    let Some(mut a) = lvl.take_actor(id) else { continue };
                    let packet = create_packet(lvl, a.as_mut(), remote_id, mirrored);
                    lvl.put_actor(id, a);
                    if let Some((ty, p)) = packet {
                        self.send(peer, channel::MAIN, ty, &p);
                    }
                }
            } else if d.level == PeerLevel::Ready {
                // (no boss fights online yet: `_activeBoss` is always null here)
                let mut can_spawn = self.enable_spawning;
                if self.level_state == level_state::RUNNING && !self.cfg.allow_join_during_round {
                    can_spawn = false;
                }
                // a reconnecting spectator resumes as one
                let resume_as_spectator = d.spectating & spectate::MASK != spectate::NONE;
                if resume_as_spectator {
                    can_spawn = false;
                }
                self.peers.get_mut(&peer).unwrap().level = PeerLevel::Spawned;
                if can_spawn {
                    self.spawn(lvl, peer);
                } else {
                    self.spawn_spectator(lvl, peer, resume_as_spectator);
                }
            } else if d.level == PeerLevel::Spawned {
                // the join cooldown runs out: the player can move (the frame's time, on update ticks only, as
                // the C++ counts it)
                if d.player.is_some() && d.join_cooldown_frames > 0.0 {
                    let time_mult = self.time_mult;
                    let d = self.peers.get_mut(&peer).unwrap();
                    d.join_cooldown_frames -= time_mult;
                    if d.join_cooldown_frames <= 0.0 {
                        let (index, id) = d.player.unwrap();
                        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                            p.controllable_external = true;
                        }
                        let mut w = resnet::codec::Writer::new();
                        w.u8(player_prop::CONTROLLABLE).var_u32(index).u8(1);
                        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
                    }
                }
            }
        }
    }

    /// `SynchronizeGameMode()`: to every synchronized peer, with its own team
    fn synchronize_game_mode(&mut self) {
        if self.auto_weight_treasure && matches!(self.cfg.game_mode, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) {
            let players = self.peers.values().filter(|d| d.player.is_some()).count() as i32;
            if players > 0 {
                // 80% of the treasure over the players (at least 3), to a multiple of 5, at least 20 (or all)
                let total = self.total_treasure_count as i32;
                let mut t = (total * 8) / (10 * players.max(3));
                t = ((t as f32 / 5.0).round() as i32) * 5;
                if t < 20 {
                    t = 20.min(total);
                }
                self.cfg.total_treasure_collected = t as u32;
            }
        }
        self.shared.borrow_mut().total_treasure = self.cfg.total_treasure_collected;
        let c = &self.cfg;
        let mut flags = 0u8;
        for (on, bit) in [
            (c.reforged_gameplay, 0x01),
            (c.allow_ledge_climb, 0x02),
            (c.elimination, 0x04),
            (c.enable_spectate, 0x08),
            (c.player_stacking, 0x10),
            (c.allow_team_selection, 0x20),
            (c.friendly_fire, 0x40),
            (c.auto_balance_teams, 0x80),
        ] {
            if on {
                flags |= bit;
            }
        }
        let peers: Vec<(usize, u8)> = self.peers.iter().filter(|(_, d)| d.level >= PeerLevel::Synchronized).map(|(p, d)| (*p, d.team)).collect();
        for (peer, team) in peers {
            let c = &self.cfg;
            let mut w = resnet::codec::Writer::new();
            w.u8(level_prop::GAME_MODE).u8(flags).u8(c.game_mode).u8(c.team_count()).u8(team).u8(c.allowed_player_types);
            w.var_i32(c.initial_player_health).var_u32(c.max_game_time_secs).var_u32(c.total_kills).var_u32(c.total_laps).var_u32(c.total_treasure_collected).u8(c.colorize_players_by_team as u8);
            self.send(peer, channel::MAIN, sp::LEVEL_SET_PROPERTY, &w.buf);
        }
        self.sync_team_scores();
    }

    /// A free player index from 1 (`FindFreePlayerId()`: 0 is the local player's)
    fn free_index(&self) -> u32 {
        (1..255).find(|i| !self.peers.values().any(|d| d.player.map(|p| p.0) == Some(*i))).unwrap_or(255)
    }

    /// `ResolveTeam()`: one team in cooperation, each player its own in free-for-all modes, else the
    /// requested team while that keeps the teams within `MaxTeamSizeDiff` (the smallest team otherwise)
    /// `GetTeamCount()`
    fn team_count(&self) -> u8 {
        self.cfg.team_count.clamp(2, 4)
    }

    /// The other players' team sizes (`_players` without `exclude` and spectators)
    fn team_sizes(&self, exclude: usize) -> [i32; 4] {
        let n = self.team_count();
        let mut counts = [0i32; 4];
        for (p, d) in &self.peers {
            if *p != exclude && d.player.is_some() && d.spectating & spectate::MASK == spectate::NONE && d.team < n {
                counts[d.team as usize] += 1;
            }
        }
        counts
    }

    /// `FindSmallestTeam()`: ties broken by `Random()`
    fn find_smallest_team(&self, lvl: &mut Level, exclude: usize) -> u8 {
        let n = self.team_count();
        let counts = self.team_sizes(exclude);
        let min = counts[..n as usize].iter().copied().min().unwrap_or(0);
        let smallest: Vec<u8> = (0..n).filter(|t| counts[*t as usize] == min).collect();
        smallest[lvl.rng.next_range(0, smallest.len() as u32) as usize]
    }

    /// `ResolveTeam()`
    fn resolve_team(&self, lvl: &mut Level, peer: usize, index: u32, requested: u8) -> u8 {
        let m = self.cfg.game_mode;
        if m == mode::COOPERATION {
            return 0;
        }
        if !is_team_game_mode(m) {
            return if index < 255 { index as u8 } else { 0 };
        }
        let n = self.team_count();
        let smallest = self.find_smallest_team(lvl, peer);
        if requested >= n {
            return smallest;
        }
        if !self.cfg.auto_balance_teams {
            return requested;
        }
        let counts = self.team_sizes(peer);
        let min = counts[..n as usize].iter().copied().min().unwrap_or(0);
        if counts[requested as usize] - min < self.cfg.max_team_size_diff as i32 {
            return requested;
        }
        smallest
    }

    /// `SynchronizePeers()`, the `PlayerReady` branch, for a player that can spawn
    fn spawn(&mut self, lvl: &mut Level, peer: usize) {
        let ty = self.peers[&peer].preferred_type.unwrap_or(1);
        if let Some(d) = self.peers.get_mut(&peer) {
            d.level = PeerLevel::Spawned;
        }
        let team_now = self.peers[&peer].team;
        // co-op joiners come in at the last checkpoint (no spawn point is drawn then)
        let at_checkpoint = self.cfg.game_mode == mode::COOPERATION && lvl.last_checkpoint_pos != Vec2::default();
        let pos = if at_checkpoint {
            (lvl.last_checkpoint_pos.x, lvl.last_checkpoint_pos.y)
        } else {
            self.shared.borrow().spawn_point(lvl, ty, team_now)
        };
        let index = self.free_index();
        if index as usize >= lvl.inputs.len() {
            return;
        }
        let preferred = self.peers.get(&peer).map(|d| d.preferred_team).unwrap_or(255);
        if self.cfg.colorize_players_by_team && is_team_game_mode(self.cfg.game_mode) {
            let t = self.resolve_team(lvl, peer, index, preferred);
            self.peers.get_mut(&peer).unwrap().team = t;
        }
        lvl.inputs[index as usize] = Default::default();
        let id = Player::spawn_online(lvl, ty, index as usize, (pos.0 as i32, pos.1 as i32, PLAYER_Z - index as i32));
        let health = initial_health(&self.cfg);
        let carry = self.peers.get_mut(&peer).and_then(|d| d.carry_over.take());
        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            // MpPlayer::OnActivatedAsync(): the carried-over progression, after the base reset
            if let Some(c) = &carry {
                p.receive_level_carry_over(jazz2_core::level::exit_type::NORMAL, c);
            }
            p.online = Some(Box::new(OnlinePlayer::new(team_now)));
            p.base.health = health;
        }
        // a mid-round joiner waits out the join cooldown
        let cooldown = self.level_state == level_state::RUNNING && self.cfg.join_cooldown_secs > 0;
        let external = !cooldown && self.controllable_external;
        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            p.controllable_external = external;
        }
        self.peers.get_mut(&peer).unwrap().join_cooldown_frames = if cooldown { self.cfg.join_cooldown_secs as f32 * FRAMES_PER_SECOND } else { 0.0 };
        {
            let d = self.peers.get_mut(&peer).unwrap();
            d.player = Some((index, id));
            d.last_updated = 0;
            // spawning as a real player clears a stale spectate state
            d.spectating = spectate::NONE;
            d.laps_elapsed_frames = lvl.elapsed_frames;
        }
        // ApplyGameModeToPlayer()
        let team = self.resolve_team(lvl, peer, index, preferred);
        self.peers.get_mut(&peer).unwrap().team = team;
        if let Some(o) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).and_then(|p| p.online.as_mut()) {
            o.team = team;
        }
        if self.auto_weight_treasure && matches!(self.cfg.game_mode, mode::TREASURE_HUNT | mode::TEAM_TREASURE_HUNT) {
            self.synchronize_game_mode();
        }
        let name = self.peers[&peer].name.clone();
        let fur = self.peers[&peer].fur;
        eprintln!("res-server: spawning player {index} \"{name}\" [{peer}]");
        let (flags, p) = lvl
            .actor(id)
            .and_then(|a| a.as_any().downcast_mut::<Player>())
            .map(|p| ((p.controllable as u8) | (p.controllable_external as u8) << 1, p.base.pos))
            .unwrap_or_default();
        let mut packet = gs::write::create_controllable_player(index, ty, health, flags, team, p.x as i32, p.y as i32);
        if let Some(c) = &carry {
            // the carry-over flag (the last byte) and WriteCarryOver()
            *packet.last_mut().unwrap() = 1;
            packet.extend_from_slice(&write_carry_over(c));
        }
        self.send(peer, channel::MAIN, sp::CREATE_CONTROLLABLE_PLAYER, &packet);
        if carry.is_some() {
            self.sync_player_inventory_to_peer(lvl, peer, index, id);
        }
        if at_checkpoint {
            // the light the checkpoint was taken in, sent once (the base SetAmbientLight() sends nothing)
            let light = lvl.last_checkpoint_light;
            if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                p.checkpoint_light = light;
                p.current_ambient_light = light;
                let pi = p.player_index;
                p.notify_server(PlayerEvent::AmbientLight { value: light, apply_now: true, as_checkpoint: true });
                lvl.set_ambient_light(pi, light);
            }
        }
        // the player is invulnerable for a short time after spawning (the PlayerSetProperty goes out now, as
        // the C++ sends it from inside SetInvulnerability())
        let invuln = self.cfg.spawn_invulnerable_secs as f32 * 60.0;
        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            p.set_invulnerability(invuln, jazz2_core::actors::player::InvulnerableType::Blinking);
        }
        self.drain_events(lvl);
        if self.limit_camera != (0, 0) {
            // the view is held where the others are: the first other player's position
            let other = lvl.players.iter().copied().find(|&o| o != id).and_then(|o| lvl.actor(o).map(|a| a.base().pos)).unwrap_or_default();
            let mut w = resnet::codec::Writer::new();
            w.u8(player_prop::LIMIT_CAMERA_VIEW).var_u32(index).var_i32(self.limit_camera.0).var_i32(self.limit_camera.1);
            w.var_i32(other.x as i32).var_i32(other.y as i32);
            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        }
        let v = match lvl.actor(id) {
            Some(a) => player_view(a),
            None => return,
        };
        self.broadcast(PeerLevel::Synchronized, Some(peer), channel::MAIN, sp::CREATE_REMOTE_ACTOR, &gs::write::create_remote_actor(index, &v));
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::MARK_REMOTE_ACTOR_AS_PLAYER, &gs::write::mark_remote_actor_as_player(index, &name, fur, team));
        if self.level_state == level_state::WAITING_FOR_MIN_PLAYERS {
            // only combatants count, as in PreGame
            self.waiting_for_player_count = self.cfg.min_player_count as i32 - self.non_spectate_player_count();
            self.send_level_state_to_all_players();
        }
    }

    /// The spectator branch of `SynchronizePeers()`: a player who cannot join the round watches it
    fn spawn_spectator(&mut self, lvl: &mut Level, peer: usize, resume: bool) {
        use jazz2_core::actors::player::player_type as pt;
        let (ty, team) = {
            let d = &self.peers[&peer];
            (d.preferred_type.unwrap_or(1), d.team)
        };
        let pos = self.shared.borrow().spawn_point(lvl, ty, team);
        let index = self.free_index();
        if index as usize >= lvl.inputs.len() {
            return;
        }
        eprintln!("res-server: spawning player {index} \"{}\" [{peer}] as spectator", self.peers[&peer].name);
        lvl.inputs[index as usize] = Default::default();
        let id = Player::spawn_online(lvl, pt::SPECTATE, index as usize, (pos.0 as i32, pos.1 as i32, PLAYER_Z - index as i32));
        let health = initial_health(&self.cfg);
        let carry = self.peers.get_mut(&peer).and_then(|d| d.carry_over.take());
        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            if let Some(c) = &carry {
                p.receive_level_carry_over(jazz2_core::level::exit_type::NORMAL, c);
            }
            p.online = Some(Box::new(OnlinePlayer::new(team)));
            p.controllable_external = true;
            p.base.health = health;
        }
        let mode = {
            let d = self.peers.get_mut(&peer).unwrap();
            // forced by the round, unless the player asked for it before (a reconnecting spectator)
            if !resume {
                d.spectating = spectate::FORCED;
            }
            if self.cfg.enable_free_camera {
                d.spectating |= spectate::FREE_CAMERA;
            }
            d.player = Some((index, id));
            d.last_updated = 0;
            d.spectating
        };
        let (controllable, p) = lvl
            .actor(id)
            .and_then(|a| a.as_any().downcast_mut::<Player>())
            .map(|p| ((p.controllable as u8) | (p.controllable_external as u8) << 1, p.base.pos))
            .unwrap_or_default();
        let mut packet = gs::write::create_controllable_player(index, pt::SPECTATE, health, controllable, team, p.x as i32, p.y as i32);
        if let Some(c) = &carry {
            *packet.last_mut().unwrap() = 1;
            packet.extend_from_slice(&write_carry_over(c));
        }
        self.send(peer, channel::MAIN, sp::CREATE_CONTROLLABLE_PLAYER, &packet);
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::SPECTATE).var_u32(index).u8(mode);
        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        self.broadcast_player_spectate_state(peer);
    }

    /// `BroadcastPlayerSpectateState()`: everyone else's player list (the owner is told on its own)
    fn broadcast_player_spectate_state(&mut self, peer: usize) {
        let Some(d) = self.peers.get(&peer) else { return };
        let Some((index, _)) = d.player else { return };
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::SPECTATE).var_u32(index).u8(d.spectating);
        self.broadcast(PeerLevel::Synchronized, Some(peer), channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
    }

    /// `SetPlayerSpectateMode()`: the player's actor is replaced by a spectator or a fresh player
    fn set_player_spectate_mode(&mut self, lvl: &mut Level, peer: usize, mode: u8) {
        use jazz2_core::actors::player::player_type as pt;
        let Some((index, old)) = self.peers.get(&peer).and_then(|d| d.player) else { return };
        // the progression survives the swap (MpPlayer::OnActivatedAsync restores it)
        let mut old_pos = Vec2::default();
        if let Some(p) = lvl.actor(old).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            let c = p.prepare_level_carry_over();
            old_pos = p.base.pos;
            p.base.state |= state::IS_DESTROYED;
            self.peers.get_mut(&peer).unwrap().carry_over = Some(c);
        }
        // eraseUnordered(): the last player takes the place
        if let Some(i) = lvl.players.iter().position(|&x| x == old) {
            lvl.players.swap_remove(i);
        }
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::DESTROY_REMOTE_ACTOR, &gs::write::destroy_remote_actor(index));
        self.peers.get_mut(&peer).unwrap().spectating = mode;
        let spectating = mode & spectate::MASK != spectate::NONE;
        if spectating && self.cfg.enable_free_camera {
            self.peers.get_mut(&peer).unwrap().spectating |= spectate::FREE_CAMERA;
        }
        let (preferred_ty, preferred_team) = {
            let d = &self.peers[&peer];
            (d.preferred_type.unwrap_or(1), d.preferred_team)
        };
        let health;
        let id;
        lvl.inputs[index as usize] = Default::default();
        if spectating {
            id = Player::spawn_online(lvl, pt::SPECTATE, index as usize, (old_pos.x as i32, old_pos.y as i32, PLAYER_Z - index as i32));
            health = lvl.actor(id).map(|a| a.base().health).unwrap_or(0);
        } else {
            let team = self.peers[&peer].team;
            let pos = self.shared.borrow().spawn_point(lvl, preferred_ty, team);
            if self.cfg.colorize_players_by_team && is_team_game_mode(self.cfg.game_mode) {
                let t = self.resolve_team(lvl, peer, index, preferred_team);
                self.peers.get_mut(&peer).unwrap().team = t;
            }
            id = Player::spawn_online(lvl, preferred_ty, index as usize, (pos.0 as i32, pos.1 as i32, PLAYER_Z - index as i32));
            health = initial_health(&self.cfg);
            // the join cooldown restarts; the C++ sets its controllable flag on the old, destroyed actor, so
            // the new one keeps its own
            let cooldown = self.level_state == level_state::RUNNING && self.cfg.join_cooldown_secs > 0;
            self.peers.get_mut(&peer).unwrap().join_cooldown_frames = if cooldown { self.cfg.join_cooldown_secs as f32 * FRAMES_PER_SECOND } else { 0.0 };
        }
        let team = self.peers[&peer].team;
        let carry = self.peers.get_mut(&peer).and_then(|d| d.carry_over.take());
        if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
            if let Some(c) = &carry {
                p.receive_level_carry_over(jazz2_core::level::exit_type::NORMAL, c);
            }
            p.online = Some(Box::new(OnlinePlayer::new(team)));
            if spectating {
                p.controllable_external = true;
            } else {
                p.base.health = health;
            }
        }
        self.peers.get_mut(&peer).unwrap().player = Some((index, id));
        let (flags, pos, ty) = lvl
            .actor(id)
            .and_then(|a| a.as_any().downcast_mut::<Player>())
            .map(|p| (0x10 | (p.controllable as u8) | (p.controllable_external as u8) << 1, p.base.pos, p.player_type))
            .unwrap_or((0x10, Vec2::default(), preferred_ty));
        let mut packet = gs::write::create_controllable_player(index, ty, health, flags, team, pos.x as i32, pos.y as i32);
        if let Some(c) = &carry {
            *packet.last_mut().unwrap() = 1;
            packet.extend_from_slice(&write_carry_over(c));
        }
        self.send(peer, channel::MAIN, sp::CREATE_CONTROLLABLE_PLAYER, &packet);
        if carry.is_some() && !spectating {
            self.sync_player_inventory_to_peer(lvl, peer, index, id);
        }
        let (name, fur) = {
            let d = &self.peers[&peer];
            (d.name.clone(), d.fur)
        };
        if let Some(a) = lvl.actor(id) {
            let v = player_view(a);
            self.broadcast(PeerLevel::Synchronized, Some(peer), channel::MAIN, sp::CREATE_REMOTE_ACTOR, &gs::write::create_remote_actor(index, &v));
        }
        self.broadcast(PeerLevel::Synchronized, None, channel::MAIN, sp::MARK_REMOTE_ACTOR_AS_PLAYER, &gs::write::mark_remote_actor_as_player(index, &name, fur, team));
        let mode_now = self.peers[&peer].spectating;
        let mut w = resnet::codec::Writer::new();
        w.u8(player_prop::SPECTATE).var_u32(index).u8(mode_now);
        self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        self.broadcast_player_spectate_state(peer);
        if !spectating {
            // ApplyGameModeToPlayer(), then the spawn invulnerability
            let t = self.resolve_team(lvl, peer, index, preferred_team);
            self.peers.get_mut(&peer).unwrap().team = t;
            if let Some(o) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).and_then(|p| p.online.as_mut()) {
                o.team = t;
            }
            let invuln = self.cfg.spawn_invulnerable_secs as f32 * 60.0;
            if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                p.set_invulnerability(invuln, jazz2_core::actors::player::InvulnerableType::Blinking);
            }
            self.drain_events(lvl);
        }
    }

    /// `SyncPlayerInventoryToPeer()`: ammo and upgrades of every weapon, after a carry-over (the current weapon
    /// is in the carry-over itself)
    fn sync_player_inventory_to_peer(&mut self, lvl: &mut Level, peer: usize, index: u32, id: ActorId) {
        let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { return };
        let (ammo, upgrades) = (p.weapon_ammo, p.weapon_upgrades);
        for i in 0..10 {
            let mut w = resnet::codec::Writer::new();
            w.u8(player_prop::WEAPON_AMMO).var_u32(index).u8(i as u8).u16(ammo_to_wire(ammo[i]));
            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
            let mut w = resnet::codec::Writer::new();
            w.u8(player_prop::WEAPON_UPGRADES).var_u32(index).u8(i as u8).u8(upgrades[i]);
            self.send(peer, channel::MAIN, sp::PLAYER_SET_PROPERTY, &w.buf);
        }
    }

    /// UpdateAllActors to every synchronized peer (players only in stage 1)
    fn send_updates(&mut self, lvl: &mut Level) {
        if !self.peers.values().any(|d| d.level >= PeerLevel::Synchronized) {
            return;
        }
        // `_lastUpdated`, `_elapsedFrames`
        let mut u = ActorUpdates::new(self.updates_sent, lvl.elapsed_frames as u64, self.force_resync);
        // the players in `_players` order
        let mut players: Vec<(usize, u32, ActorId)> = self.peers.iter().filter_map(|(p, d)| d.player.map(|(i, id)| (*p, i, id))).collect();
        players.sort_by_key(|o| lvl.players.iter().position(|&p| p == o.2).unwrap_or(usize::MAX));
        for (peer, index, id) in players {
            let Some(a) = lvl.actor(id) else { continue };
            let v = player_view(a);
            let d = self.peers.get_mut(&peer).unwrap();
            let warped = std::mem::take(&mut d.just_warped);
            u.player(index, &v, warped, &mut d.last_lights);
        }
        let mut remoting = REMOTER.with_borrow_mut(|r| std::mem::take(&mut r.remoting));
        let mut ids: Vec<(u32, ActorId)> = remoting.iter().map(|(id, r)| (r.remote_id, *id)).collect();
        ids.sort();
        for (_, id) in ids {
            let Some(a) = lvl.actor(id) else { continue };
            let v = actor_view(a);
            let r = remoting.get_mut(&id).unwrap();
            u.actor(r.remote_id, &v, r.mirrored, &mut r.last);
        }
        REMOTER.with_borrow_mut(|r| r.remoting = remoting);
        let packet = u.finish();
        let ch = if self.force_resync { channel::MAIN } else { channel::UNRELIABLE_UPDATES };
        self.broadcast(PeerLevel::Synchronized, None, ch, sp::UPDATE_ALL_ACTORS, &packet);
        self.updates_sent = self.updates_sent.wrapping_add(1);
        self.force_resync = false;
    }

    /// The jjadmin status file (stage 1: the fields jjadmin's list shows)
    /// `WriteAdminStatus()`: the jjadmin web interface's view of the server. It holds player addresses,
    /// so it is only written when the supervisor asks for it (JJADMIN_STATUS), to a path it owns.
    fn write_status(&mut self, lvl: &mut Level, path: &Path) {
        use std::fmt::Write as _;
        const LEVEL_STATES: [&str; 10] = ["unknown", "initializing", "pregame", "waiting", "countdown", "countdown", "countdown", "running", "ending", "ended"];
        let b = |v: bool| if v { "true" } else { "false" };
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        let team_mode = is_team_game_mode(self.cfg.game_mode);
        let mut players = Vec::new();
        let mut bridges = 0;
        let ids: Vec<usize> = self.peers.keys().copied().collect();
        for peer in ids {
            let d = &self.peers[&peer];
            let ip = self.net.peers.get(&peer).and_then(|p| p.addr).map(|a| a.ip());
            // the JJ2 bridge's observer (from loopback) is not a player (`IsBridgeObserver`)
            if d.name == "[JJ2 bridge]" && ip.is_some_and(|i| i.is_loopback()) {
                bridges += 1;
                continue;
            }
            let mut o = String::new();
            let _ = write!(o, "{{\"name\":{},\"index\":{},\"uuid\":{}", json::quote(&d.name), d.player.map(|p| p.0 as i64).unwrap_or(-1), json::quote(&res_config::uuid_to_string(&d.uuid)));
            let _ = write!(o, ",\"address\":{}", json::quote(&ip.map(|a| a.to_string()).unwrap_or_default()));
            let link = self.net.host.peer_link_stats(peer);
            let (prev_in, prev_out, prev_ms) = self.admin_traffic.get(&peer).copied().unwrap_or((0, 0, 0));
            // rates from the change since the last write; a counter that went down wrapped
            let dt = if prev_ms != 0 && now_ms > prev_ms { now_ms - prev_ms } else { 0 };
            let rate = |cur: u32, prev: u32| if dt == 0 { 0 } else { (if cur >= prev { cur - prev } else { cur }) as u64 * 1000 / dt };
            let _ = write!(
                o,
                ",\"pingMs\":{},\"jitterMs\":{},\"lossPermille\":{},\"bytesInPerSec\":{},\"bytesOutPerSec\":{},\"packetsInWindow\":{}",
                self.net.peer_rtt(peer),
                link.rtt_variance_ms,
                link.loss_permille,
                rate(link.bytes_in, prev_in),
                rate(link.bytes_out, prev_out),
                self.net.peer_window_packets(peer)
            );
            self.admin_traffic.insert(peer, (link.bytes_in, link.bytes_out, now_ms));
            let level_state = if d.spectating != spectate::NONE {
                "spectating"
            } else {
                match d.level {
                    PeerLevel::Validating => "validating",
                    PeerLevel::LevelSent | PeerLevel::Loaded => "loaded",
                    PeerLevel::Synchronized => "synchronized",
                    PeerLevel::Ready => "ready",
                    PeerLevel::Spawned => "spawned",
                }
            };
            let _ = write!(
                o,
                ",\"admin\":{},\"authenticated\":true,\"levelState\":\"{}\",\"team\":{},\"position\":{},\"points\":{},\"pointsInRound\":{},\"kills\":{},\"deaths\":{},\"laps\":{},\"treasure\":{},\"idleSecs\":{}",
                b(d.admin),
                level_state,
                if team_mode { d.team as i64 } else { -1 },
                d.position_in_round,
                d.points,
                d.points_in_round,
                d.kills,
                d.deaths,
                d.laps,
                d.treasure_collected,
                (d.idle_frames / 60.0) as i64
            );
            if let Some(p) = d.player.and_then(|(_, id)| lvl.actor(id)).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                let _ = write!(
                    o,
                    ",\"x\":{},\"y\":{},\"health\":{},\"lives\":{},\"weapon\":{}",
                    p.base.pos.x as i64, p.base.pos.y as i64, p.base.health, p.lives, p.current_weapon
                );
            }
            o.push('}');
            players.push(o);
        }
        // forget peers that left (ids are not reused while the server runs, but the map must not grow)
        if self.admin_traffic.len() > 4 * (self.peers.len() + 8) {
            self.admin_traffic.clear();
        }
        let playlist: Vec<String> = self
            .cfg
            .playlist
            .iter()
            .map(|e| format!("{{\"level\":{},\"mode\":{}}}", json::quote(&e.level_name), json::quote(res_config::game_mode_to_string(e.game_mode))))
            .collect();
        let bans: Vec<String> = self
            .cfg
            .banned_ids
            .iter()
            .map(|(k, n)| ("id", k, n))
            .chain(self.cfg.banned_ips.iter().map(|(k, n)| ("ip", k, n)))
            .map(|(kind, k, n)| format!("{{\"kind\":\"{kind}\",\"key\":{},\"note\":{}}}", json::quote(k), json::quote(n)))
            .collect();
        let mut text = String::with_capacity(4096);
        let _ = write!(
            text,
            "{{\"version\":1,\"time\":{},\"protocol\":\"3.9.0\",\"engine\":\"rust\",\"name\":{},\"level\":{},\"levelTitle\":{},\"mode\":{},\"state\":{},\"timeLeftSecs\":{},\"frame\":{}",
            now_ms / 1000,
            json::quote(&self.cfg.server_name),
            json::quote(&self.level_name),
            json::quote(&lvl.display_name),
            json::quote(res_config::game_mode_to_string(self.cfg.game_mode)),
            json::quote(LEVEL_STATES.get(self.level_state as usize).copied().unwrap_or("unknown")),
            (self.game_time_left / 60.0) as i64,
            self.frames
        );
        let _ = write!(
            text,
            ",\"maxPlayers\":{},\"minPlayers\":{},\"totalKills\":{},\"totalLaps\":{},\"totalTreasure\":{},\"playlistIndex\":{},\"playlistLength\":{},\"idleKickSecs\":{},\"friendlyFire\":{},\"teamSelection\":{}",
            (self.cfg.max_player_count as usize).saturating_sub(bridges),
            self.cfg.min_player_count,
            self.cfg.total_kills,
            self.cfg.total_laps,
            self.cfg.total_treasure_collected,
            self.cfg.playlist_index,
            self.cfg.playlist.len(),
            self.cfg.idle_kick_time_secs,
            b(self.cfg.friendly_fire),
            b(self.cfg.allow_team_selection)
        );
        let _ = write!(text, ",\"playlist\":[{}],\"players\":[{}],\"bans\":[{}]}}\n", playlist.join(","), players.join(","), bans.join(","));
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// The admin console's stand-in peer (`SendMessage()` with an invalid peer)
const CONSOLE: usize = usize::MAX;

/// Main.cpp's stdin thread on a headless server: one line at a time, run by the next frame (the
/// thread ends at the end of input)
fn start_console() -> Option<std::sync::mpsc::Receiver<String>> {
    use std::io::BufRead;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("console".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                if !line.is_empty() && tx.send(line.to_string()).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(rx)
}

/// `IsNearMultiplayerSpawnPoint(pos, distance)`
fn lvl_spawn_near(points: &[(f32, f32)], p: (f32, f32), r: f32) -> bool {
    points.iter().any(|&(x, y)| (x - p.0) * (x - p.0) + (y - p.1) * (y - p.1) <= r * r)
}

/// `RemotePlayerOnServer::PlayerFlags` (the bits stage 1 reads)
mod player_flags {
    pub const IS_FACING_LEFT: u32 = 0x10;
}

#[cfg(test)]
mod tests {
    use super::*;
    use resnet::packets::client as cp;

    fn load(text: &str) -> Result<ServerConfiguration, String> {
        let dir = std::env::temp_dir().join(format!("res-config-test-{}-{}", std::process::id(), text.len()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("server.json");
        std::fs::write(&p, text).unwrap();
        let c = ServerConfiguration::load(&p);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_dir(&dir);
        c
    }

    #[test]
    fn config_from_the_s390x_json() {
        let t = r#"{
            /* comment */
            "ServerName": "Carrot Cove All Modes",
            "ServerPort": 7438,
            "MaxPlayerCount": 16,
            "Playlist": [
                { "LevelName": "unknown/battle1", "GameMode": "battle", "TotalKills": 10, "SpawnInvulnerableSecs": 4 },
                { "LevelName": "unknown/race1", "GameMode": "race", "TotalLaps": 3 },
                { "LevelName": "unknown/capture1", "GameMode": "ctf" },
            ],
            "PlaylistIndex": 1
        }"#;
        let mut c = load(t).unwrap();
        assert_eq!(c.server_port, 7438);
        assert_eq!(c.max_player_count, 16);
        assert_eq!(c.playlist.len(), 3);
        assert_eq!(c.playlist[2].game_mode, mode::CAPTURE_THE_FLAG);
        assert_eq!(c.playlist[0].total_kills, 10);
        // the C++ defaults
        assert_eq!(c.initial_player_health, -1);
        assert_eq!(c.total_treasure_collected, 0);
        assert_eq!(c.pre_game_secs, 30);
        let mut rng = jazz2_core::random::RandomGenerator::with_seed(1);
        assert_eq!(c.prepare(&mut rng).unwrap(), "unknown/race1");
        assert_eq!(c.game_mode, mode::RACE);
    }

    #[test]
    fn config_needs_a_level() {
        let mut c = load("{\"ServerName\": \"x\"}").unwrap();
        let mut rng = jazz2_core::random::RandomGenerator::with_seed(1);
        assert!(c.prepare(&mut rng).is_err());
    }

    #[test]
    fn unused_channels_and_types_are_the_cpp_ones() {
        assert_eq!(cp::PLAYER_UPDATE, 31);
        assert_eq!(sp::UPDATE_ALL_ACTORS, 114);
    }
}

/// JAZZ2_RES_DEBUG=1: why players are moved (bumps, warps), on stderr
fn res_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAZZ2_RES_DEBUG").is_some_and(|v| v != "0"))
}
