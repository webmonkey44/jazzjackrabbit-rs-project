//! The server configuration of the Resurrection server: `ServerConfiguration`, `PlaylistEntry` and their
//! loading (`NetworkManager::LoadServerConfigurationFromFile()`, `FillServerConfigurationFromFile()`,
//! `VerifyServerConfiguration()`, the playlist part of `GameEventHandler::RunDedicatedServer()` and
//! `CreateServer()`), ported literally: same keys, same checks, same defaults.

use super::json;
use std::path::Path;

/// `MaxLapCount` in `FillServerConfigurationFromFile()`
const MAX_LAP_COUNT: u32 = 80;
/// `MaxTeamCount`
pub const MAX_TEAM_COUNT: u8 = 4;
/// `NetworkManager::MaxPeerCount`
const MAX_PEER_COUNT: u32 = 64;

/// `MpGameMode`
pub mod mode {
    pub const UNKNOWN: u8 = 0;
    pub const BATTLE: u8 = 1;
    pub const TEAM_BATTLE: u8 = 2;
    pub const RACE: u8 = 3;
    pub const TEAM_RACE: u8 = 4;
    pub const TREASURE_HUNT: u8 = 5;
    pub const TEAM_TREASURE_HUNT: u8 = 6;
    pub const CAPTURE_THE_FLAG: u8 = 7;
    pub const COOPERATION: u8 = 8;
}

/// `PlaylistEntry`
#[derive(Clone, Debug, Default)]
pub struct PlaylistEntry {
    pub level_name: String,
    pub game_mode: u8,
    pub reforged_gameplay: bool,
    pub allow_ledge_climb: bool,
    pub team_count: u8,
    pub auto_balance_teams: bool,
    pub allow_team_selection: bool,
    pub friendly_fire: bool,
    pub elimination: bool,
    pub initial_player_health: i32,
    pub max_game_time_secs: u32,
    pub pre_game_secs: u32,
    /// parsed but, as in the C++, never inherited from the top level nor applied (`CreateServer()`)
    pub spawn_invulnerable_secs: u32,
    pub total_kills: u32,
    pub total_laps: u32,
    pub total_treasure_collected: u32,
    pub overtime_secs: u32,
    pub player_stacking: bool,
    pub allow_minimap: bool,
    pub colorize_players_by_team: bool,
}

/// `ServerConfiguration` (the fields the server uses)
#[derive(Clone, Debug, Default)]
pub struct ServerConfiguration {
    pub server_name: String,
    pub server_password: String,
    pub welcome_message: String,
    pub max_player_count: u32,
    pub min_player_count: u32,
    pub game_mode: u8,
    pub server_port: u16,
    pub is_private: bool,
    pub enable_upnp: bool,
    pub allow_asset_streaming: bool,
    pub allowed_player_types: u8,
    pub idle_kick_time_secs: i16,
    pub reconnect_window_secs: i32,
    pub allow_cheats: bool,
    pub reforged_gameplay: bool,
    pub allow_ledge_climb: bool,
    /// Extended: `PickupRespawnSecs`, `FastAmmoRespawn`, `FastPowerupRespawn`
    pub pickup_respawn_secs: u32,
    pub fast_ammo_respawn: bool,
    pub fast_powerup_respawn: bool,
    pub randomize_playlist: bool,
    pub allow_minimap: bool,
    pub colorize_players_by_team: bool,
    pub elimination: bool,
    pub player_stacking: bool,
    pub team_count: u8,
    pub auto_balance_teams: bool,
    pub max_team_size_diff: u8,
    pub allow_team_selection: bool,
    pub friendly_fire: bool,
    pub total_player_points: u32,
    pub initial_player_health: i32,
    pub max_game_time_secs: u32,
    pub pre_game_secs: u32,
    pub spawn_invulnerable_secs: u32,
    pub total_kills: u32,
    pub total_laps: u32,
    pub total_treasure_collected: u32,
    pub overtime_secs: u32,
    pub enable_spectate: bool,
    pub enable_free_camera: bool,
    pub allow_join_during_round: bool,
    pub join_cooldown_secs: u32,
    pub playlist: Vec<PlaylistEntry>,
    /// -1: none
    pub playlist_index: i64,
    /// `AdminUniquePlayerIDs`, `WhitelistedUniquePlayerIDs`, `BannedUniquePlayerIDs`, `BannedIPAddresses`:
    /// (key, note), in file order
    pub admin_ids: Vec<(String, String)>,
    pub whitelist_ids: Vec<(String, String)>,
    pub banned_ids: Vec<(String, String)>,
    pub banned_ips: Vec<(String, String)>,
}

/// `UuidToString()`: 16 bytes as hex pairs, two to a group, groups joined by ':'
pub fn uuid_to_string(u: &[u8; 16]) -> String {
    let mut s = String::with_capacity(39);
    for (i, b) in u.iter().enumerate() {
        if i > 0 && i % 2 == 0 {
            s.push(':');
        }
        s.push_str(&format!("{b:02X}"));
    }
    s
}

/// The id a config key names (`UuidToString()`'s format, any case)
pub fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let hex: String = s.chars().filter(|&c| c != ':').collect();
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut u = [0u8; 16];
    for (i, b) in u.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(u)
}

/// A `{ "key": "note" }` object: the non-empty keys, the first of a repeated one kept
fn get_map(v: &json::Value, key: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some(json::Value::Obj(items)) = v.get(key) {
        for (k, val) in items {
            if k.is_empty() || out.iter().any(|(x, _)| x == k) {
                continue;
            }
            let note = if let json::Value::Str(s) = val { s.clone() } else { String::new() };
            out.push((k.clone(), note));
        }
    }
    out
}

/// `NetworkManager::StringToGameMode()`
pub fn string_to_game_mode(value: &str) -> u8 {
    match value.to_lowercase().as_str() {
        "battle" | "b" => mode::BATTLE,
        "teambattle" | "tb" => mode::TEAM_BATTLE,
        "race" | "r" => mode::RACE,
        "teamrace" | "tr" => mode::TEAM_RACE,
        "treasurehunt" | "th" => mode::TREASURE_HUNT,
        "teamtreasurehunt" | "tth" => mode::TEAM_TREASURE_HUNT,
        "capturetheflag" | "ctf" => mode::CAPTURE_THE_FLAG,
        "cooperation" | "coop" | "c" => mode::COOPERATION,
        _ => mode::UNKNOWN,
    }
}

/// `NetworkManager::GameModeToString()`
pub fn game_mode_to_string(m: u8) -> &'static str {
    match m {
        mode::BATTLE => "Battle",
        mode::TEAM_BATTLE => "Team Battle",
        mode::RACE => "Race",
        mode::TEAM_RACE => "Team Race",
        mode::TREASURE_HUNT => "Treasure Hunt",
        mode::TEAM_TREASURE_HUNT => "Team Treasure Hunt",
        mode::CAPTURE_THE_FLAG => "Capture The Flag",
        mode::COOPERATION => "Cooperation",
        _ => "Unknown",
    }
}

/// `IsTeamGameMode()`
pub fn is_team_game_mode(m: u8) -> bool {
    matches!(m, mode::TEAM_BATTLE | mode::TEAM_RACE | mode::TEAM_TREASURE_HUNT | mode::CAPTURE_THE_FLAG)
}

/// `doc[key].get(bool)`: only a JSON boolean
fn get_bool(v: &json::Value, key: &str) -> Option<bool> {
    match v.get(key) {
        Some(json::Value::Bool(b)) => Some(*b),
        _ => None,
    }
}

/// `doc[key].get(std::int64_t)`: only a whole number
fn get_i64(v: &json::Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(json::Value::Num(n)) if n.fract() == 0.0 && n.abs() < 9.2e18 => Some(*n as i64),
        _ => None,
    }
}

/// `doc[key].get(std::string_view)`
fn get_str<'a>(v: &'a json::Value, key: &str) -> Option<&'a str> {
    match v.get(key) {
        Some(json::Value::Str(s)) => Some(s),
        _ => None,
    }
}

impl ServerConfiguration {
    /// `LoadServerConfigurationFromFile()`: the defaults, the file (with its `$include`s), then
    /// `VerifyServerConfiguration()`
    pub fn load(path: &Path) -> Result<ServerConfiguration, String> {
        let mut c = ServerConfiguration {
            allow_asset_streaming: true,
            enable_upnp: true,
            allow_minimap: true,
            colorize_players_by_team: true,
            game_mode: mode::COOPERATION,
            allowed_player_types: 0x01 | 0x02 | 0x04,
            idle_kick_time_secs: -1,
            reconnect_window_secs: 300,
            min_player_count: 1,
            // `PreferencesCache::EnableReforgedGameplay` of a fresh config
            reforged_gameplay: true,
            allow_ledge_climb: true,
            pickup_respawn_secs: 0,
            fast_ammo_respawn: false,
            fast_powerup_respawn: false,
            pre_game_secs: 30,
            spawn_invulnerable_secs: 4,
            playlist_index: -1,
            total_player_points: 50,
            initial_player_health: -1,
            total_kills: 10,
            total_laps: 3,
            total_treasure_collected: 0,
            overtime_secs: 60,
            enable_spectate: true,
            player_stacking: true,
            enable_free_camera: true,
            allow_join_during_round: true,
            join_cooldown_secs: 0,
            team_count: 2,
            auto_balance_teams: true,
            max_team_size_diff: 1,
            allow_team_selection: true,
            friendly_fire: false,
            ..Default::default()
        };
        let mut included = Vec::new();
        c.fill_from_file(path, &mut included, 0)?;
        c.verify();
        Ok(c)
    }

    /// `RefreshServerConfiguration()`: the file again over what is set now, then verified
    pub fn refresh(&mut self, path: &Path) -> Result<(), String> {
        let mut included = Vec::new();
        self.fill_from_file(path, &mut included, 0)?;
        self.verify();
        Ok(())
    }

    /// `FillServerConfigurationFromFile()`; a missing or broken top-level file is an error here (the C++ logs
    /// it and starts with the defaults, which then fails for want of a level)
    fn fill_from_file(&mut self, path: &Path, included: &mut Vec<std::path::PathBuf>, level: i32) -> Result<(), String> {
        let full = path.to_path_buf();
        if included.contains(&full) {
            eprintln!("res-server: skipping already included configuration file \"{}\"", full.display());
            return Ok(());
        }
        included.push(full.clone());
        let text = match std::fs::read(&full) {
            Ok(t) if t.len() >= 4 && t.len() < 64 * 1024 * 1024 => String::from_utf8_lossy(&t).into_owned(),
            Ok(_) | Err(_) => {
                eprintln!("res-server: configuration file \"{}\" cannot be opened", full.display());
                return if level == 0 { Err(format!("{}: cannot be opened", full.display())) } else { Ok(()) };
            }
        };
        let doc = match json::parse(&text) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("res-server: configuration from \"{}\" cannot be parsed: {e}", full.display());
                return if level == 0 { Err(format!("{}: {e}", full.display())) } else { Ok(()) };
            }
        };
        if let Some(inc) = get_str(&doc, "$include").filter(|s| !s.is_empty()) {
            // `CombinePath(PreferencesCache::GetDirectory(), path)`: relative to the first file's folder here
            let base = included[0].parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let p = base.join(inc);
            let _ = self.fill_from_file(&p, included, level + 1);
        }
        let c = self;
        if let Some(s) = get_str(&doc, "ServerName") {
            c.server_name = s.to_string();
        }
        if let Some(s) = get_str(&doc, "ServerPassword") {
            c.server_password = s.to_string();
        }
        if let Some(s) = get_str(&doc, "WelcomeMessage") {
            c.welcome_message = s.to_string();
        }
        if let Some(n) = get_i64(&doc, "MaxPlayerCount").filter(|&n| n > 0 && n <= u32::MAX as i64) {
            c.max_player_count = n as u32;
        }
        if let Some(n) = get_i64(&doc, "MinPlayerCount").filter(|&n| n >= 1 && n <= u32::MAX as i64) {
            c.min_player_count = n as u32;
        }
        if let Some(s) = get_str(&doc, "GameMode") {
            c.game_mode = string_to_game_mode(s);
        }
        if let Some(n) = get_i64(&doc, "ServerPort").filter(|&n| n > 0 && n <= u16::MAX as i64) {
            c.server_port = n as u16;
        }
        if let Some(b) = get_bool(&doc, "IsPrivate") {
            c.is_private = b;
        }
        if let Some(b) = get_bool(&doc, "UPnP") {
            c.enable_upnp = b;
        }
        if let Some(b) = get_bool(&doc, "AllowAssetStreaming") {
            c.allow_asset_streaming = b;
        }
        if let Some(n) = get_i64(&doc, "AllowedPlayerTypes").filter(|&n| n > 0 && n <= u8::MAX as i64) {
            c.allowed_player_types = n as u8;
        }
        if let Some(n) = get_i64(&doc, "IdleKickTimeSecs").filter(|&n| n >= i32::MIN as i64 && n <= i32::MAX as i64) {
            // (std::int16_t) as in the C++
            c.idle_kick_time_secs = n as i16;
        }
        if let Some(n) = get_i64(&doc, "ReconnectWindowSecs").filter(|&n| n >= i32::MIN as i64 && n <= i32::MAX as i64) {
            c.reconnect_window_secs = n as i32;
        }
        if let Some(b) = get_bool(&doc, "AllowCheats") {
            c.allow_cheats = b;
        }
        for (key, list) in [
            ("AdminUniquePlayerIDs", &mut c.admin_ids),
            ("WhitelistedUniquePlayerIDs", &mut c.whitelist_ids),
            ("BannedUniquePlayerIDs", &mut c.banned_ids),
            ("BannedIPAddresses", &mut c.banned_ips),
        ] {
            for e in get_map(&doc, key) {
                if !list.iter().any(|(k, _)| *k == e.0) {
                    list.push(e);
                }
            }
        }
        if let Some(b) = get_bool(&doc, "ReforgedGameplay") {
            c.reforged_gameplay = b;
            // ledge climbing is a part of reforged gameplay, so it follows it unless it's specified explicitly
            c.allow_ledge_climb = b;
        }
        if let Some(b) = get_bool(&doc, "AllowLedgeClimb") {
            c.allow_ledge_climb = b;
        }
        if let Some(n) = get_i64(&doc, "PickupRespawnSecs").filter(|&n| (0..=3600).contains(&n)) {
            c.pickup_respawn_secs = n as u32;
        }
        if let Some(b) = get_bool(&doc, "FastAmmoRespawn") {
            c.fast_ammo_respawn = b;
        }
        if let Some(b) = get_bool(&doc, "FastPowerupRespawn") {
            c.fast_powerup_respawn = b;
        }
        if let Some(b) = get_bool(&doc, "RandomizePlaylist") {
            c.randomize_playlist = b;
        }
        if let Some(b) = get_bool(&doc, "AllowMinimap") {
            c.allow_minimap = b;
        }
        if let Some(b) = get_bool(&doc, "ColorizePlayersByTeam") {
            c.colorize_players_by_team = b;
        }
        if let Some(b) = get_bool(&doc, "Elimination") {
            c.elimination = b;
        }
        if let Some(b) = get_bool(&doc, "PlayerStacking") {
            c.player_stacking = b;
        }
        if let Some(n) = get_i64(&doc, "TeamCount").filter(|&n| n >= 2 && n <= MAX_TEAM_COUNT as i64) {
            c.team_count = n as u8;
        }
        if let Some(b) = get_bool(&doc, "AutoBalanceTeams") {
            c.auto_balance_teams = b;
        }
        if let Some(n) = get_i64(&doc, "MaxTeamSizeDiff").filter(|&n| n >= 1 && n <= i8::MAX as i64) {
            c.max_team_size_diff = n as u8;
        }
        if let Some(b) = get_bool(&doc, "AllowTeamSelection") {
            c.allow_team_selection = b;
        }
        if let Some(b) = get_bool(&doc, "FriendlyFire") {
            c.friendly_fire = b;
        }
        if let Some(n) = get_i64(&doc, "TotalPlayerPoints").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.total_player_points = n as u32;
        }
        if let Some(n) = get_i64(&doc, "InitialPlayerHealth").filter(|&n| n >= i32::MIN as i64 && n <= i32::MAX as i64) {
            c.initial_player_health = n as i32;
        }
        if let Some(n) = get_i64(&doc, "MaxGameTimeSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.max_game_time_secs = n as u32;
        }
        if let Some(n) = get_i64(&doc, "PreGameSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.pre_game_secs = n as u32;
        }
        if let Some(n) = get_i64(&doc, "SpawnInvulnerableSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.spawn_invulnerable_secs = n as u32;
        }
        if let Some(n) = get_i64(&doc, "TotalKills").filter(|&n| n > 0 && n <= i32::MAX as i64) {
            c.total_kills = n as u32;
        }
        if let Some(n) = get_i64(&doc, "TotalLaps").filter(|&n| n > 0 && n <= i32::MAX as i64) {
            c.total_laps = (n as u32).min(MAX_LAP_COUNT);
        }
        if let Some(n) = get_i64(&doc, "TotalTreasureCollected").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.total_treasure_collected = n as u32;
        }
        if let Some(n) = get_i64(&doc, "OvertimeSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.overtime_secs = n as u32;
        }
        if let Some(b) = get_bool(&doc, "EnableSpectate") {
            c.enable_spectate = b;
        }
        if let Some(b) = get_bool(&doc, "EnableFreeCamera") {
            c.enable_free_camera = b;
        }
        if let Some(b) = get_bool(&doc, "AllowJoinDuringRound") {
            c.allow_join_during_round = b;
        }
        if let Some(n) = get_i64(&doc, "JoinCooldownSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
            c.join_cooldown_secs = n as u32;
        }
        if let Some(json::Value::Arr(list)) = doc.get("Playlist") {
            c.playlist.clear();
            for entry in list {
                // a playlist entry inherits all properties from the main server configuration
                let mut e = PlaylistEntry {
                    game_mode: c.game_mode,
                    reforged_gameplay: c.reforged_gameplay,
                    allow_ledge_climb: c.allow_ledge_climb,
                    team_count: c.team_count,
                    auto_balance_teams: c.auto_balance_teams,
                    allow_team_selection: c.allow_team_selection,
                    friendly_fire: c.friendly_fire,
                    elimination: c.elimination,
                    initial_player_health: c.initial_player_health,
                    max_game_time_secs: c.max_game_time_secs,
                    pre_game_secs: c.pre_game_secs,
                    total_kills: c.total_kills,
                    total_laps: c.total_laps,
                    total_treasure_collected: c.total_treasure_collected,
                    overtime_secs: c.overtime_secs,
                    player_stacking: c.player_stacking,
                    allow_minimap: c.allow_minimap,
                    colorize_players_by_team: c.colorize_players_by_team,
                    ..Default::default()
                };
                if let Some(s) = get_str(entry, "LevelName") {
                    e.level_name = s.to_string();
                }
                if let Some(s) = get_str(entry, "GameMode") {
                    e.game_mode = string_to_game_mode(s);
                }
                if let Some(b) = get_bool(entry, "ReforgedGameplay") {
                    e.reforged_gameplay = b;
                    e.allow_ledge_climb = b;
                }
                if let Some(b) = get_bool(entry, "AllowLedgeClimb") {
                    e.allow_ledge_climb = b;
                }
                if let Some(b) = get_bool(entry, "Elimination") {
                    e.elimination = b;
                }
                if let Some(b) = get_bool(entry, "PlayerStacking") {
                    e.player_stacking = b;
                }
                if let Some(n) = get_i64(entry, "TeamCount").filter(|&n| n >= 2 && n <= MAX_TEAM_COUNT as i64) {
                    e.team_count = n as u8;
                }
                if let Some(b) = get_bool(entry, "AutoBalanceTeams") {
                    e.auto_balance_teams = b;
                }
                if let Some(b) = get_bool(entry, "AllowTeamSelection") {
                    e.allow_team_selection = b;
                }
                if let Some(b) = get_bool(entry, "FriendlyFire") {
                    e.friendly_fire = b;
                }
                if let Some(b) = get_bool(entry, "AllowMinimap") {
                    e.allow_minimap = b;
                }
                if let Some(b) = get_bool(entry, "ColorizePlayersByTeam") {
                    e.colorize_players_by_team = b;
                }
                if let Some(n) = get_i64(entry, "InitialPlayerHealth").filter(|&n| n >= i32::MIN as i64 && n <= i32::MAX as i64) {
                    e.initial_player_health = n as i32;
                }
                if let Some(n) = get_i64(entry, "MaxGameTimeSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
                    e.max_game_time_secs = n as u32;
                }
                if let Some(n) = get_i64(entry, "PreGameSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
                    e.pre_game_secs = n as u32;
                }
                if let Some(n) = get_i64(entry, "SpawnInvulnerableSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
                    e.spawn_invulnerable_secs = n as u32;
                }
                if let Some(n) = get_i64(entry, "TotalKills").filter(|&n| n > 0 && n <= i32::MAX as i64) {
                    e.total_kills = n as u32;
                }
                if let Some(n) = get_i64(entry, "TotalLaps").filter(|&n| n > 0 && n <= i32::MAX as i64) {
                    e.total_laps = (n as u32).min(MAX_LAP_COUNT);
                }
                if let Some(n) = get_i64(entry, "TotalTreasureCollected").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
                    e.total_treasure_collected = n as u32;
                }
                if let Some(n) = get_i64(entry, "OvertimeSecs").filter(|&n| n >= 0 && n <= i32::MAX as i64) {
                    e.overtime_secs = n as u32;
                }
                // (the C++ checks the top level's game mode here, not the entry's)
                if !e.level_name.is_empty() && c.game_mode != mode::UNKNOWN {
                    c.playlist.push(e);
                }
            }
        }
        if let Some(n) = get_i64(&doc, "PlaylistIndex").filter(|&n| n >= -1 && n < c.playlist.len() as i64) {
            c.playlist_index = n;
        }
        Ok(())
    }

    /// `VerifyServerConfiguration()` (without a player name: `{PlayerName}` becomes "Unknown", as on a fresh
    /// config)
    fn verify(&mut self) {
        if self.server_name.is_empty() {
            self.server_name = "{PlayerName}'s Server".into();
        }
        if self.welcome_message.is_empty() {
            self.welcome_message = "Welcome to the {ServerName}!".into();
        }
        if self.server_port == 0 {
            self.server_port = resnet::DEFAULT_PORT;
        }
        if self.max_player_count == 0 {
            self.max_player_count = MAX_PEER_COUNT;
        }
        self.team_count = self.team_count.clamp(2, MAX_TEAM_COUNT);
        if self.max_team_size_diff < 1 {
            self.max_team_size_diff = 1;
        }
        let player_name = "Unknown";
        self.server_name = self.server_name.replace("{PlayerName}", player_name);
        self.welcome_message = self.welcome_message.replace("{PlayerName}", player_name);
        self.welcome_message = self.welcome_message.replace("{ServerName}", &self.server_name);
    }

    /// `RunDedicatedServer()` and `CreateServer()`: the game mode reset to co-op, the playlist index made valid,
    /// the playlist shuffled (`RandomizePlaylist`, with the server's `Random()`), then the current entry applied;
    /// returns the initial level, "unknown/" added when it has no folder
    pub fn prepare(&mut self, rng: &mut jazz2_core::random::RandomGenerator) -> Result<String, String> {
        self.game_mode = mode::COOPERATION;
        if !self.playlist.is_empty() {
            if self.playlist_index < 0 || self.playlist_index >= self.playlist.len() as i64 {
                self.playlist_index = 0;
            }
            if self.randomize_playlist {
                rng.shuffle(&mut self.playlist);
            }
        }
        let mut level = String::new();
        if self.playlist_index >= 0 && (self.playlist_index as usize) < self.playlist.len() {
            let e = self.playlist[self.playlist_index as usize].clone();
            level = if e.level_name.contains('/') { e.level_name.clone() } else { format!("unknown/{}", e.level_name) };
            self.apply_entry(&e);
        }
        if level.is_empty() {
            return Err("initial level is not specified".into());
        }
        Ok(level)
    }

    /// The properties `CreateServer()` overrides from a playlist entry
    fn apply_entry(&mut self, e: &PlaylistEntry) {
        self.reforged_gameplay = e.reforged_gameplay;
        self.allow_ledge_climb = e.allow_ledge_climb;
        self.elimination = e.elimination;
        self.initial_player_health = e.initial_player_health;
        self.max_game_time_secs = e.max_game_time_secs;
        self.pre_game_secs = e.pre_game_secs;
        self.total_kills = e.total_kills;
        self.total_laps = e.total_laps;
        self.total_treasure_collected = e.total_treasure_collected;
        self.allow_minimap = e.allow_minimap;
        self.colorize_players_by_team = e.colorize_players_by_team;
        self.game_mode = e.game_mode;
    }

    /// The properties `ApplyFromPlaylist()` overrides (the game mode goes through `SetGameMode()` or the
    /// level change)
    pub fn apply_from_playlist_entry(&mut self, e: &PlaylistEntry) {
        self.reforged_gameplay = e.reforged_gameplay;
        self.allow_ledge_climb = e.allow_ledge_climb;
        self.team_count = e.team_count;
        self.auto_balance_teams = e.auto_balance_teams;
        self.allow_team_selection = e.allow_team_selection;
        self.friendly_fire = e.friendly_fire;
        self.elimination = e.elimination;
        self.initial_player_health = e.initial_player_health;
        self.max_game_time_secs = e.max_game_time_secs;
        self.pre_game_secs = e.pre_game_secs;
        self.total_kills = e.total_kills;
        self.total_laps = e.total_laps;
        self.total_treasure_collected = e.total_treasure_collected;
        self.player_stacking = e.player_stacking;
        self.allow_minimap = e.allow_minimap;
        self.colorize_players_by_team = e.colorize_players_by_team;
    }

    /// `GetTeamCount()`
    pub fn team_count(&self) -> u8 {
        self.team_count.clamp(2, MAX_TEAM_COUNT)
    }
}

/// `GetTeamName()`
pub fn team_name(team: u8) -> &'static str {
    match team {
        0 => "Blue",
        1 => "Red",
        2 => "Green",
        3 => "Yellow",
        _ => "Neutral",
    }
}
