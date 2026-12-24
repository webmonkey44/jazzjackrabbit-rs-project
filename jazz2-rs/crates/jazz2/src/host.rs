//! Extended: hosting a JJ2 / JJ2+ server (`--host LEVEL`), through `jj2net::server`.
//!
//! The server decides hits, as the JJ2 host does (PROTOCOL.md, "Hits and kills are decided by the server"):
//! every client's players are puppets in this game, each shot a client announces (event 07) is fired here by
//! its puppet and flies through this level, and a shot that reaches another player's puppet is a hit: 0C to
//! everyone with the victim's new health, 0E before the killing hit with the attacker's roasts. The local player
//! of this game is not on the network (a dedicated server). Fair play: a client can only fire for its own
//! players (checked by `jj2net::server`), hits are the server's, and nothing here changes how a level plays.

use jazz2_core::actors::puppet::RemotePlayer;
use jazz2_core::actors::state;
use jazz2_core::tiles::Aabb;
use jazz2_core::level::{ActorId, Level};
use jj2net::server::{Server, ServerConfig, ServerEvent};
use jj2net::udp::Event;
use jj2net::GameMode;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

/// Battle health in JJ2 multiplayer
const MAX_HEALTH: i32 = 5;
/// Invulnerable after a hit (the captures: one hit per 4 s)
const HURT_FRAMES: u64 = 4 * 60;
/// After a kill, until the respawned player can be hit again (the captures: the next hit 7 s later)
const RESPAWN_FRAMES: u64 = 7 * 60;
/// From the winning roast to the next level (the JJ2+ capture: the level cycle 4.3 s after "wins the game")
const CYCLE_FRAMES: u64 = 260;

struct NetShot {
    actor: ActorId,
    net_id: u16,
    shooter: u8,
}

struct HostState {
    srv: Server,
    puppets: HashMap<u8, ActorId>,
    names: HashMap<u8, (String, u8)>,
    /// socket -> address, for the join and leave lines
    addrs: HashMap<u8, std::net::SocketAddr>,
    health: HashMap<u8, i32>,
    safe_until: HashMap<u8, u64>,
    roasts: HashMap<u8, u8>,
    shots: Vec<NetShot>,
    frame: u64,
    max_score: u8,
    dir: PathBuf,
    /// The levels played in turn (stems as in Source; the first is the level the server opened with)
    cycle: Vec<String>,
    cycle_at: usize,
    /// The frame the next level starts at, once someone has won
    next_level_at: Option<u64>,
    /// Set from the level cycle until the game has entered the new level
    entering: bool,
    /// Console commands, one per line from stdin (jjadmin, or someone at a terminal)
    commands: Receiver<String>,
    /// JJADMIN_STATUS: the live state is written here every 2 s
    status: Option<PathBuf>,
}

/// The files and CRCs of an original level, and the converted level the game runs
struct Resolved {
    file: String,
    level_crc: u32,
    tileset_crc: u32,
    game_level: String,
}

fn resolve(dir: &Path, level: &str) -> Result<Resolved, String> {
    let stem = level.rsplit('/').next().unwrap_or(level).trim_end_matches(".j2l");
    let src = dir.join("Source");
    let j2l = find_file(&src, &format!("{stem}.j2l")).ok_or(format!("{stem}.j2l is not in {}", src.display()))?;
    let lv = jazz2_core::content::import::level::Level::open(&j2l).ok_or(format!("{}: not a JJ2 level", j2l.display()))?;
    let tileset = String::from_utf8_lossy(&lv.tileset).trim_end_matches('\0').to_string();
    let tileset = if tileset.to_ascii_lowercase().ends_with(".j2t") { tileset } else { format!("{tileset}.j2t") };
    let j2t = find_file(&src, &tileset).ok_or(format!("the tile set {tileset} is not in {}", src.display()))?;
    let file = j2l.file_name().unwrap().to_string_lossy().into_owned();
    let game_level = crate::online::level_name(dir, &file).ok_or(format!("{file} has not been converted (Cache/Episodes)"))?;
    Ok(Resolved { level_crc: header_crc(&j2l).unwrap_or(0), tileset_crc: header_crc(&j2t).unwrap_or(0), file, game_level })
}

thread_local! {
    static HOST: RefCell<Option<HostState>> = const { RefCell::new(None) };
}

/// `name.ext` in `dir`, any letter case
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_ascii_lowercase();
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().map_or(false, |f| f.to_string_lossy().to_ascii_lowercase() == want))
}

/// The CRC JJ2 compares (header field 0xE2 of .j2l / .j2t)
fn header_crc(path: &Path) -> Option<u32> {
    let d = std::fs::read(path).ok()?;
    Some(u32::from_le_bytes(d.get(0xE2..0xE6)?.try_into().ok()?))
}

pub struct HostOptions {
    pub port: u16,
    pub name: String,
    pub mode: GameMode,
    pub max_score: u8,
    pub password: Option<String>,
    pub upnp: bool,
    /// Register on the public JJ2 lists (these hosts; empty = not listed).
    pub lists: Vec<String>,
}

/// Opens the server on the original level `level` ("battle1" or "unknown/battle1"; the .j2l and its tile set
/// must be in `Source`), or on the first of a comma-separated cycle ("battle1,battle2,battle3", played in turn,
/// each until someone reaches the max score); returns the level to start.
pub fn start(dir: &Path, level: &str, o: HostOptions) -> Result<String, String> {
    let cycle: Vec<String> = level.split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    // every level of the cycle must be there before the server opens
    for l in &cycle {
        resolve(dir, l)?;
    }
    let first = resolve(dir, cycle.first().ok_or("no level given")?)?;
    // The players need their metadata; without the Content folder the game would stop at the first player
    let files = jazz2_core::content::ContentFiles::new(jazz2_core::content::ContentPaths::portable(dir));
    if jazz2_core::content::metadata::Resources::new(&files).metadata("Interactive/PlayerJazz").is_none() {
        return Err(format!("player metadata not found: is the Content folder missing from {}?", dir.display()));
    }
    let (file, game_level) = (first.file.clone(), first.game_level.clone());
    let config = ServerConfig {
        name: o.name,
        level: first.file,
        level_crc: first.level_crc,
        tileset_crc: first.tileset_crc,
        mode: o.mode,
        max_score: o.max_score,
        password: o.password,
        port: o.port,
        ..Default::default()
    };
    let mut srv = Server::bind(config).map_err(|e| format!("port {}: {e}", o.port))?;
    if o.upnp {
        srv.forward_ports();
    }
    if !o.lists.is_empty() {
        srv.list_publicly(o.lists);
    }
    eprintln!("host: {file} ({game_level}) on port {}, {:?}, first to {}", srv.local_port(), o.mode, o.max_score);
    HOST.with(|h| {
        *h.borrow_mut() = Some(HostState {
            srv,
            puppets: HashMap::new(),
            names: HashMap::new(),
            addrs: HashMap::new(),
            health: HashMap::new(),
            safe_until: HashMap::new(),
            roasts: HashMap::new(),
            shots: Vec::new(),
            frame: 0,
            max_score: o.max_score,
            dir: dir.to_path_buf(),
            cycle,
            cycle_at: 0,
            next_level_at: None,
            entering: false,
            commands: console_lines(),
            status: std::env::var_os("JJADMIN_STATUS").filter(|s| !s.is_empty()).map(PathBuf::from),
        })
    });
    jazz2_core::level::set_multiplayer_spawns(true);
    Ok(game_level)
}

/// Lines from stdin, read on their own thread so the game loop never waits for them
fn console_lines() -> Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("console".into()).spawn(move || {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if line.len() <= 1000 && tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

pub fn active() -> bool {
    HOST.with(|h| h.borrow().is_some())
}

/// After each level frame
pub fn tick(lvl: &mut Level) {
    HOST.with(|h| {
        if let Some(s) = h.borrow_mut().as_mut() {
            s.tick(lvl);
        }
    });
}

fn player_type(c: u8) -> u8 {
    use jazz2_core::actors::player::player_type as pt;
    match c & 3 {
        1 => pt::SPAZ,
        3 => pt::LORI,
        _ => pt::JAZZ,
    }
}

fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b
}

impl HostState {
    fn tick(&mut self, lvl: &mut Level) {
        self.frame += 1;
        if self.entering && lvl.level_change.is_none() {
            // the new level runs: the puppets and shots were the old level's actors
            self.entering = false;
            self.puppets.clear();
            self.shots.clear();
        }
        if self.next_level_at.is_some_and(|f| self.frame >= f) {
            self.next_level_at = None;
            self.cycle_level(lvl);
        }
        while let Some(e) = self.srv.poll() {
            match e {
                ServerEvent::Joined { socket, players } => {
                    let mut resets = Vec::new();
                    let addr = self.srv.clients.get(&socket).map(|c| c.addr);
                    if let Some(a) = addr {
                        self.addrs.insert(socket, a);
                    }
                    let from = addr.map(|a| a.ip().to_string()).unwrap_or_else(|| "?".into());
                    for (g, p) in players {
                        let name = jj2net::client::latin1(&p.name);
                        eprintln!("{} host: {name} joined from {from} (socket {socket}, player {g})", jj2net::utc_now());
                        self.names.insert(g, (name, p.character()));
                        self.health.insert(g, MAX_HEALTH);
                        self.roasts.insert(g, 0);
                        self.safe_until.insert(g, self.frame + HURT_FRAMES);
                        // as the JJ2+ host sends on a join: the player's roasts, no attacker
                        resets.push(Event::new(0x0E, vec![g, 0, 0xFF, 0]));
                    }
                    self.srv.broadcast_events(&resets, None);
                }
                ServerEvent::Left { socket, players, reason } => {
                    let from = self.addrs.remove(&socket).map(|a| a.ip().to_string()).unwrap_or_else(|| "?".into());
                    for g in players {
                        if let Some((name, _)) = self.names.remove(&g) {
                            eprintln!("{} host: {name} left from {from} (socket {socket}, reason {reason})", jj2net::utc_now());
                        }
                        if let Some(id) = self.puppets.remove(&g) {
                            if let Some(a) = lvl.actor(id) {
                                a.base_mut().state |= state::IS_DESTROYED;
                            }
                        }
                        self.health.remove(&g);
                        self.roasts.remove(&g);
                    }
                }
                ServerEvent::Chat { socket, text } => eprintln!("host chat {socket}: {}", jj2net::client::latin1(&text)),
                ServerEvent::Events { socket, events } => {
                    let mut relay = Vec::new();
                    for e in events {
                        match e.kind {
                            0x07 if e.data.len() == 7 => {
                                self.fire(lvl, &e.data);
                                relay.push(e);
                            }
                            // morph, CTF flag, the player's count field: passed on as the JJ2 host does
                            0x09 | 0x1D | 0x1F => relay.push(e),
                            _ => {}
                        }
                    }
                    if !relay.is_empty() {
                        self.srv.broadcast_events(&relay, Some(socket));
                    }
                }
                ServerEvent::Tcp { .. } => {}
            }
        }
        if !self.entering {
            self.move_puppets(lvl);
            self.hits(lvl);
        }
        while let Ok(line) = self.commands.try_recv() {
            self.command(lvl, line.trim());
        }
        if self.frame % 120 == 1 {
            self.write_status(lvl);
        }
    }

    /// The client socket a console argument names: `#3` (socket) or a player name
    fn find_socket(&self, who: &str) -> Option<u8> {
        if let Some(n) = who.strip_prefix('#') {
            return n.parse().ok().filter(|s| self.srv.clients.contains_key(s));
        }
        self.srv.clients.values().find(|c| c.players.iter().any(|(_, p)| jj2net::client::latin1(&p.name).eq_ignore_ascii_case(who))).map(|c| c.socket)
    }

    /// Console commands, in the spelling the Resurrection server uses where there is one. Replies go to the
    /// log. Nothing here changes how the game plays for anyone (fair play): no cheats.
    fn command(&mut self, lvl: &mut Level, line: &str) {
        let (cmd, arg) = line.split_once(' ').map_or((line, ""), |(c, a)| (c, a.trim()));
        let reply = |t: String| eprintln!("< | {t}");
        match cmd {
            "" => {}
            "/info" => {
                reply(format!("Server: {} on port {}", self.srv.config.name, self.srv.local_port()));
                reply(format!("Level: {} ({:?}), first to {}", self.srv.config.level, self.srv.config.mode, self.max_score));
                reply(format!("Players: {} ({} clients)", self.srv.player_count(), self.srv.clients.len()));
                reply(format!("Cycle: {} (now {})", self.cycle.join(", "), self.cycle_at));
                if let Some(l) = self.srv.list_status() {
                    reply(format!("Lists: {l}"));
                }
            }
            "/players" => {
                for c in self.srv.clients.values() {
                    for (g, p) in &c.players {
                        reply(format!("#{} player {g} {} from {} roasts {} heard {} ms ago", c.socket, jj2net::client::latin1(&p.name), c.addr.ip(), self.roasts.get(g).unwrap_or(&0), c.last_heard_ms()));
                    }
                }
            }
            "/next" => {
                reply("Next level".into());
                self.cycle_level(lvl);
            }
            "/level" | "/set" if cmd == "/level" || arg.starts_with("level ") => {
                let name = if cmd == "/set" { arg[6..].trim() } else { arg };
                let stem = name.rsplit('/').next().unwrap_or(name).trim_end_matches(".j2l").to_string();
                match resolve(&self.dir, &stem) {
                    Ok(_) => {
                        // Played next; the cycle carries on after it
                        let at = self.cycle.iter().position(|l| l.eq_ignore_ascii_case(&stem)).unwrap_or_else(|| {
                            self.cycle.insert(self.cycle_at + 1, stem.clone());
                            self.cycle_at + 1
                        });
                        self.cycle_at = (at + self.cycle.len() - 1) % self.cycle.len();
                        reply(format!("Changing level to {stem}"));
                        self.cycle_level(lvl);
                    }
                    Err(e) => reply(e),
                }
            }
            "/set" => {
                let (var, val) = arg.split_once(' ').map_or((arg, ""), |(a, b)| (a, b.trim()));
                match var {
                    "kills" | "maxscore" | "max_score" => match val.parse::<u8>() {
                        Ok(n) if n > 0 && n <= 100 => {
                            self.max_score = n;
                            self.srv.config.max_score = n;
                            reply(format!("Max score is now {n} (clients see it from the next level)"));
                        }
                        _ => reply("Value out of range (1-100)".into()),
                    },
                    "name" if !val.is_empty() && val.len() <= 30 => {
                        self.srv.config.name = val.to_string();
                        reply(format!("Server name is now {val}"));
                    }
                    _ => reply(format!("Cannot set {var} on a JJ2 server (kills, name, level)")),
                }
            }
            "/kick" | "/ban" => {
                let (who, why) = arg.split_once(' ').map_or((arg, ""), |(a, b)| (a, b.trim()));
                match self.find_socket(who) {
                    Some(s) => {
                        let addr = self.srv.clients[&s].addr.ip();
                        if cmd == "/ban" {
                            self.srv.banned.insert(addr, why.to_string());
                            eprintln!("host: banned {addr} ({who}) {why}");
                        }
                        self.srv.drop_client(s, if cmd == "/ban" { jj2net::tcp::reason::BANNED } else { jj2net::tcp::reason::KICKED });
                        reply(format!("{} #{s} ({addr})", if cmd == "/ban" { "Banned" } else { "Kicked" }));
                    }
                    None => reply(format!("No player {who}")),
                }
            }
            "/unban" => match arg.parse::<std::net::IpAddr>() {
                Ok(a) if self.srv.banned.remove(&a).is_some() => reply("Ban removed".into()),
                _ => reply("No such ban".into()),
            },
            "/bans" => {
                for (a, why) in &self.srv.banned {
                    reply(format!("IP {a} ({why})"));
                }
            }
            "/alert" => self.srv.say(arg),
            "/skip" | "/balance" | "/refresh" => reply("Not used on a JJ2 server".into()),
            c if c.starts_with('/') => reply(format!("Unknown command {c}")),
            _ => self.srv.say(line),
        }
    }

    /// The live state for jjadmin (JJADMIN_STATUS): written to a side file, then renamed
    fn write_status(&self, lvl: &mut Level) {
        let Some(path) = &self.status else { return };
        let q = |s: &str| {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut players = Vec::new();
        for c in self.srv.clients.values() {
            for (g, p) in &c.players {
                let mut pos = String::new();
                if let Some(a) = self.puppets.get(g).and_then(|&id| lvl.actor(id)) {
                    let b = a.base();
                    pos = format!(",\"x\":{},\"y\":{}", b.pos.x as i64, b.pos.y as i64);
                }
                players.push(format!(
                    "{{\"name\":{},\"index\":{},\"socket\":{},\"address\":{},\"uuid\":\"\",\"admin\":false,\"authenticated\":true,\"levelState\":{},\"team\":{},\"position\":0,\"points\":{},\"pointsInRound\":{},\"kills\":{},\"deaths\":0,\"laps\":0,\"treasure\":0,\"idleSecs\":0,\"health\":{},\"lastHeardMs\":{},\"connectedSecs\":{},\"jj2plus\":{}{pos}}}",
                    q(&jj2net::client::latin1(&p.name)),
                    c.socket,
                    c.socket,
                    q(&c.addr.ip().to_string()),
                    q(if self.puppets.contains_key(g) { "spawned" } else { "joining" }),
                    if self.srv.config.mode == GameMode::Ctf { p.team() as i64 } else { -1 },
                    self.roasts.get(g).unwrap_or(&0),
                    self.roasts.get(g).unwrap_or(&0),
                    self.roasts.get(g).unwrap_or(&0),
                    self.health.get(g).unwrap_or(&0),
                    c.last_heard_ms(),
                    c.connected_secs(),
                    c.plus,
                ));
            }
        }
        let bans: Vec<String> = self.srv.banned.iter().map(|(a, why)| format!("{{\"kind\":\"ip\",\"key\":{},\"note\":{}}}", q(&a.to_string()), q(why))).collect();
        let playlist: Vec<String> = self.cycle.iter().map(|l| format!("{{\"level\":{},\"mode\":{}}}", q(l), q(&format!("{:?}", self.srv.config.mode)))).collect();
        let text = format!(
            "{{\"version\":1,\"time\":{now},\"protocol\":\"JJ2 1.24 / JJ2+\",\"name\":{},\"level\":{},\"levelTitle\":\"\",\"mode\":{},\"state\":{},\"timeLeftSecs\":0,\"frame\":{},\"maxPlayers\":{},\"minPlayers\":0,\"totalKills\":{},\"totalLaps\":0,\"totalTreasure\":0,\"playlistIndex\":{},\"playlistLength\":{},\"idleKickSecs\":0,\"friendlyFire\":false,\"teamSelection\":false,\"playlist\":[{}],\"players\":[{}],\"bans\":[{}],\"lists\":{}}}\n",
            q(&self.srv.config.name),
            q(&self.srv.config.level),
            q(&format!("{:?}", self.srv.config.mode)),
            q(if self.entering || self.next_level_at.is_some() { "ending" } else { "running" }),
            self.frame,
            self.srv.config.max_players,
            self.max_score,
            self.cycle_at,
            self.cycle.len(),
            playlist.join(","),
            players.join(","),
            bans.join(","),
            q(&self.srv.list_status().unwrap_or_default()),
        );
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    /// The next level of the cycle (the same one again with a cycle of one): LevelCycle to every client,
    /// the scores back to 0, and this game moves there
    fn cycle_level(&mut self, lvl: &mut Level) {
        self.cycle_at = (self.cycle_at + 1) % self.cycle.len().max(1);
        let r = match resolve(&self.dir, &self.cycle[self.cycle_at]) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("host: {e}");
                return;
            }
        };
        eprintln!("host: next level {} ({})", r.file, r.game_level);
        self.srv.config.level = r.file.clone();
        self.srv.config.level_crc = r.level_crc;
        self.srv.config.tileset_crc = r.tileset_crc;
        let p = jj2net::tcp::Packet::LevelCycle { level_crc: r.level_crc, tileset_crc: r.tileset_crc, level: r.file.into_bytes() };
        let sockets: Vec<u8> = self.srv.clients.keys().copied().collect();
        for s in sockets {
            self.srv.send_packet(s, &p);
        }
        let mut resets = Vec::new();
        for (&g, r) in self.roasts.iter_mut() {
            *r = 0;
            self.health.insert(g, MAX_HEALTH);
            self.safe_until.insert(g, self.frame + RESPAWN_FRAMES);
            resets.push(Event::new(0x0E, vec![g, 0, 0xFF, 0]));
        }
        self.srv.broadcast_events(&resets, None);
        for shot in self.shots.drain(..) {
            if let Some(a) = lvl.actor(shot.actor) {
                a.base_mut().state |= state::IS_DESTROYED;
            }
        }
        lvl.level_change = Some(format!("{} 0", r.game_level));
        self.entering = true;
    }

    fn move_puppets(&mut self, lvl: &mut Level) {
        if host_debug() && self.frame % 60 == 0 {
            for (sock, c) in &self.srv.clients {
                eprintln!("host debug: client {sock}: {} players, {} states, udp {:?} announced {}", c.players.len(), c.states.len(), c.udp_addr, c.udp_port);
                for ((g, _), st) in c.players.iter().zip(c.states.iter()) {
                    if let Some(st) = st {
                        eprintln!("host debug: state {g} {},{} anim {} frame {} right {}", st.x, st.y, st.anim, st.frame, st.facing_right);
                    }
                }
            }
        }
        let states: Vec<(u8, jj2net::udp::PlayerState)> = self
            .srv
            .clients
            .values()
            .flat_map(|c| c.players.iter().zip(c.states.iter()).filter_map(|((g, _), st)| st.map(|st| (*g, st))))
            .collect();
        for (g, st) in states {
            let (name, ch) = self.names.get(&g).cloned().unwrap_or_else(|| (format!("player {g}"), 0));
            let id = *self.puppets.entry(g).or_insert_with(|| RemotePlayer::create(lvl, player_type(ch), g, &name, (st.x as f32, st.y as f32)));
            let Some(mut a) = lvl.take_actor(id) else { continue };
            if let Some(p) = a.as_any().downcast_mut::<RemotePlayer>() {
                p.apply(lvl, st.x as f32, st.y as f32, st.facing_right, st.anim & 0x7f, st.frame & 0x3f);
            }
            lvl.put_actor(id, a);
        }
    }

    /// A client's shot: fired here by the shooter's puppet (event 07: net id, weapon | 0x20 right | 0x80
    /// powered, x, y)
    fn fire(&mut self, lvl: &mut Level, d: &[u8]) {
        if self.entering {
            return; // the old level is on its way out
        }
        let net_id = u16::from_le_bytes([d[0], d[1]]);
        let shooter = (net_id >> 10) as u8 & 0x1f;
        let Some(&owner) = self.puppets.get(&shooter) else { return };
        let weapon = d[2] & 0x1f;
        if weapon > 8 || weapon == 6 {
            return; // no JJ2 number / TNT is placed, not fired
        }
        let left = d[2] & 0x20 == 0;
        let (x, y) = (u16::from_le_bytes([d[3], d[4]]) as i32, u16::from_le_bytes([d[5], d[6]]) as i32);
        let gun = jazz2_core::actors::Vec2 { x: x as f32, y: y as f32 };
        let speed = jazz2_core::actors::Vec2 { x: 0.0, y: 0.0 };
        let up = (d[2] >> 7) & 1;
        let actor = jazz2_core::actors::weapons::fire_shot(lvl, weapon, owner, (x, y - 8, 0), up, gun, speed, 0.0, left);
        if host_debug() {
            eprintln!("host debug: shot {net_id:#06x} from player {shooter} weapon {weapon} at {x},{y} {}", if left { "left" } else { "right" });
        }
        self.shots.push(NetShot { actor, net_id, shooter });
    }

    fn hits(&mut self, lvl: &mut Level) {
        let mut boxes: Vec<(u8, Aabb)> = Vec::new();
        for (&g, &id) in &self.puppets {
            if self.health.get(&g).copied().unwrap_or(0) <= 0 || self.frame < self.safe_until.get(&g).copied().unwrap_or(0) {
                continue;
            }
            let Some(mut a) = lvl.take_actor(id) else { continue };
            a.on_update_hitbox();
            if host_debug() && self.frame % 60 == 0 {
                let b = a.base();
                eprintln!("host debug: puppet {g} at {:.0},{:.0} box {:.0},{:.0}-{:.0},{:.0}", b.pos.x, b.pos.y, b.aabb_inner.l, b.aabb_inner.t, b.aabb_inner.r, b.aabb_inner.b);
            }
            boxes.push((g, a.base().aabb_inner));
            lvl.put_actor(id, a);
        }
        if host_debug() {
            for shot in &self.shots {
                if let Some(a) = lvl.actor(shot.actor) {
                    let b = a.base();
                    eprintln!("host debug: frame {} shot {:#06x} at {:.0},{:.0} box {:.0},{:.0}-{:.0},{:.0} destroyed {}", self.frame, shot.net_id, b.pos.x, b.pos.y, b.aabb_inner.l, b.aabb_inner.t, b.aabb_inner.r, b.aabb_inner.b, b.state & state::IS_DESTROYED != 0);
                    let bx: Vec<String> = boxes.iter().map(|(g, b)| format!("{g}:{:.0},{:.0}-{:.0},{:.0}", b.l, b.t, b.r, b.b)).collect();
                    eprintln!("host debug:   against {}", bx.join(" "));
                } else {
                    eprintln!("host debug: frame {} shot {:#06x} gone", self.frame, shot.net_id);
                }
            }
        }
        let mut events = Vec::new();
        let mut keep = Vec::new();
        for shot in std::mem::take(&mut self.shots) {
            let Some(a) = lvl.actor(shot.actor) else { continue };
            if a.base().state & state::IS_DESTROYED != 0 {
                continue;
            }
            let aabb = a.base().aabb_inner;
            let strength = a.shot_strength().unwrap_or(1).max(1);
            let victim = boxes.iter().position(|(g, b)| *g != shot.shooter && overlaps(&aabb, b));
            let Some(i) = victim else {
                keep.push(shot);
                continue;
            };
            let (g, _) = boxes.remove(i);
            a.base_mut().state |= state::IS_DESTROYED;
            let h = self.health.entry(g).or_insert(MAX_HEALTH);
            *h = (*h - strength).max(0);
            let left = *h;
            if left == 0 {
                let r = self.roasts.entry(shot.shooter).or_insert(0);
                *r = r.saturating_add(1);
                let roasts = *r;
                events.push(Event::new(0x0E, vec![g, 0, shot.shooter, roasts]));
                let (vn, an) = (self.names.get(&g).map(|n| n.0.clone()).unwrap_or_default(), self.names.get(&shot.shooter).map(|n| n.0.clone()).unwrap_or_default());
                eprintln!("host: {an} roasted {vn} ({roasts}/{})", self.max_score);
                if self.max_score > 0 && roasts >= self.max_score && self.next_level_at.is_none() {
                    eprintln!("host: {an} wins the game");
                    self.srv.say(&format!("{an} wins the game"));
                    self.next_level_at = Some(self.frame + CYCLE_FRAMES);
                }
                self.health.insert(g, MAX_HEALTH);
                self.safe_until.insert(g, self.frame + RESPAWN_FRAMES);
            } else {
                self.safe_until.insert(g, self.frame + HURT_FRAMES);
            }
            let mut d = shot.net_id.to_le_bytes().to_vec();
            d.push(g | (left as u8) << 5);
            d.push(3);
            events.push(Event::new(0x0C, d));
        }
        self.shots = keep;
        if !events.is_empty() {
            self.srv.broadcast_events(&events, None);
        }
    }
}

/// JAZZ2_HOST_DEBUG=1: puppets, their boxes and the clients' states once a second, and every shot (stderr)
fn host_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAZZ2_HOST_DEBUG").is_some_and(|v| v != "0"))
}
