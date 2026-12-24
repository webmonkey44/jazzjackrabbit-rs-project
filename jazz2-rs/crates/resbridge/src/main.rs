//! resbridge: the hybrid server. JJ2 / JJ2+ clients join a Jazz2 Resurrection game.
//!
//!   resbridge --res HOST:PORT --dir GAME_DIR [--port 10053] [--name NAME] [--password RES_PASSWORD] [--list]
//!             [--no-upnp] [--v4-only]
//!
//! The Resurrection server stays the one authority (its simulation, anti-cheat, hit rules and scores). The
//! bridge accepts JJ2 clients with `jj2net::server` and opens one ordinary Resurrection connection per JJ2
//! player, so the server plays them like any other player:
//! - a JJ2 player's state becomes PlayerUpdate (position, facing); its shots (event 07) become the fire key, with
//!   a weapon change first when needed; its chat goes to the game.
//! - damage the server deals to a JJ2 player is told to the JJ2 clients (0C with the new health), kills as 0E
//!   with the attacker's roasts; a JJ2 player the server drops is dropped from JJ2 too.
//! - Resurrection players appear to JJ2 clients as players of their own ("virtual players" of `jj2net`): an
//!   observer connection (in the lobby, never spawned) watches the game, and their position, facing and
//!   animation (mapped back to the JJ2 animation through the players' metadata) go out as JJ2 states.
//! - the level: the JJ2 server opens on the level the game runs, and a new level of the game is a JJ2 level
//!   cycle. The Resurrection playlist of a hybrid must hold JJ2 multiplayer levels in battle mode only (one
//!   JJ2 game mode for all levels).
//! Fair play: nothing a JJ2 client claims is taken without the Resurrection server's checks; hits and kills are
//! only ever the server's.

use enet::Delivery;
use jazz2_core::content::metadata::Resources;
use jazz2_core::content::{ContentFiles, ContentPaths};
use jj2net::server::{Server, ServerConfig, ServerEvent};
use jj2net::udp::{Event, PlayerState};
use jj2net::GameMode;
use resnet::client::{Client, ClientEvent};
use resnet::game::{keys, player_flags, read_server, write, ServerGame};
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// JJ2 battle health
const MAX_HEALTH: i32 = 5;
/// PlayerUpdate rate of a bridged player (the C++ client sends one each frame; 30 a second is plenty)
const UPDATE_EVERY: Duration = Duration::from_millis(33);
/// How long the fire key stays down for one JJ2 shot
const FIRE_HOLD: Duration = Duration::from_millis(50);
/// A server warp is acknowledged once the JJ2 player is this close to its target (the server's own limit is 200)
const ACK_NEAR: f32 = 160.0;
/// A JJ2 player that moves further than this between two of its states respawned or was warped (it picks its
/// own start position)
const JUMP: f32 = 150.0;
/// Right after a spawn the server's copy starts at the JJ2 player's start position and follows it in steps no
/// larger than this (the server takes up to 600 px plus speed per update), for at most CATCH_UP_TIME
const CATCH_UP_STEP: f32 = 500.0;
const CATCH_UP_TIME: Duration = Duration::from_secs(1);
/// How long a server move (not a respawn) waits for the JJ2 player to get there before the ack
const MOVE_ACK_WAIT: Duration = Duration::from_millis(100);
/// The speed sent to the server, per axis (px per frame; the server corrects anything above 32)
const MAX_SPEED: f32 = 31.0;

/// A warp or respawn of the server waiting for the bridged player's acknowledgement
struct PendingAck {
    target: (f32, f32),
    /// Where the JJ2 player was when the respawn came (it respawns itself at a start position of its choice)
    from: Option<(f32, f32)>,
    deadline: Instant,
}

fn send(c: &mut Client, channel: u8, packet: &[u8], d: Delivery) {
    let _ = c.send(channel, packet[0], &packet[1..], d);
}

fn uuid() -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher};
    let mut out = [0u8; 16];
    for half in out.chunks_mut(8) {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(Instant::now().elapsed().as_nanos() ^ std::process::id() as u128);
        half.copy_from_slice(&h.finish().to_le_bytes());
    }
    out
}

/// `name.ext` in `dir`, any letter case
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_ascii_lowercase();
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().map_or(false, |f| f.to_string_lossy().to_ascii_lowercase() == want))
}

fn header_crc(path: &Path) -> Option<u32> {
    let d = std::fs::read(path).ok()?;
    Some(u32::from_le_bytes(d.get(0xE2..0xE6)?.try_into().ok()?))
}

/// The JJ2 file and CRCs of a game level ("unknown/battle1" -> Battle1.j2l)
fn jj2_level(dir: &Path, level: &str) -> Option<(String, u32, u32)> {
    let stem = level.rsplit('/').next()?.trim_end_matches(".j2l");
    let src = dir.join("Source");
    let j2l = find_file(&src, &format!("{stem}.j2l"))?;
    let lv = jazz2_core::content::import::level::Level::open(&j2l)?;
    let ts = String::from_utf8_lossy(&lv.tileset).trim_end_matches('\0').to_string();
    let ts = if ts.to_ascii_lowercase().ends_with(".j2t") { ts } else { format!("{ts}.j2t") };
    let j2t = find_file(&src, &ts)?;
    Some((j2l.file_name()?.to_string_lossy().into_owned(), header_crc(&j2l)?, header_crc(&j2t)?))
}

/// JJ2 character (team_char low bits) <-> `PlayerType`
fn res_type(jj2_char: u8) -> u8 {
    match jj2_char & 3 {
        1 => 2, // Spaz
        3 => 3, // Lori
        _ => 1, // Jazz
    }
}
fn jj2_char_of_metadata(m: &str) -> u8 {
    if m.ends_with("Spaz") {
        1
    } else if m.ends_with("Lori") {
        3
    } else {
        0
    }
}

/// AnimState -> (JJ2 animation offset in the character's set, frames, seconds per frame), per character
struct AnimMap {
    by_char: HashMap<u8, HashMap<i32, (u8, i32, f32)>>,
}

impl AnimMap {
    fn load(dir: &Path) -> AnimMap {
        let files = ContentFiles::new(ContentPaths::portable(dir));
        let mut res = Resources::new(&files);
        let mut by_char = HashMap::new();
        for (ch, path) in [(0u8, "Interactive/PlayerJazz"), (1, "Interactive/PlayerSpaz"), (3, "Interactive/PlayerLori")] {
            let mut m = HashMap::new();
            if let Some(md) = res.metadata(path) {
                for a in &md.animations {
                    if let Some((_, anim)) = a.jj2 {
                        let per = if a.frame_count > 0 && a.anim_duration > 0.0 { a.anim_duration / a.frame_count as f32 } else { 1.0 / 15.0 };
                        m.entry(a.state).or_insert((anim, a.frame_count.max(1), per));
                    }
                }
            }
            by_char.insert(ch, m);
        }
        AnimMap { by_char }
    }
    /// The JJ2 animation and frame of `state` at `t` seconds into it (idle, JJ2 61, when unknown)
    fn jj2(&self, ch: u8, state: u32, t: f32) -> (u8, u8) {
        let m = self.by_char.get(&ch);
        let e = m.and_then(|m| m.get(&(state as i32)).or_else(|| m.get(&0)));
        match e {
            Some(&(anim, frames, per)) => (anim, ((t / per) as i32).rem_euclid(frames) as u8 & 0x3f),
            None => (61, 0),
        }
    }
}

/// A JJ2 player in the game
struct Bridged {
    socket: u8,
    g: u8,
    name: String,
    jj2_char: u8,
    res: Client,
    /// Its player index in the game, once spawned
    index: Option<u32>,
    health: i32,
    keys: u64,
    weapon: u8,
    release_fire: Option<Instant>,
    last_update: Instant,
    last_pos: Option<(f32, f32, Instant)>,
    started: Instant,
    ack: Option<PendingAck>,
    /// The JJ2 player's last seen position, and where it last appeared (joined, respawned): a start position
    seen: Option<(f32, f32)>,
    start: Option<(f32, f32)>,
    start_at: Instant,
    /// When the server said its health reached 0 (it respawns itself, maybe before the server says so)
    died_at: Option<Instant>,
    /// Until when the server's copy may still be catching up after a spawn; None before the first update
    catch_up: Option<Instant>,
}

/// Another actor the observer sees
struct Seen {
    metadata: String,
    pos: (f32, f32),
    anim: u32,
    anim_since: Instant,
    flags: u8,
    name: Option<String>,
    /// As a JJ2 virtual player: (socket, player)
    virt: Option<(u8, u8)>,
}

struct Bridge {
    dir: PathBuf,
    res_addr: SocketAddr,
    password: String,
    srv: Option<Server>,
    cfg: ServerConfig,
    list: bool,
    upnp: bool,
    observer: Client,
    level: Option<String>,
    players: Vec<Bridged>,
    seen: HashMap<u32, Seen>,
    roasts: HashMap<u8, u8>,
    anims: AnimMap,
    shot_counter: u16,
    last_virtual_states: Instant,
}

impl Bridge {
    fn jj2_id_by_name(&self, name: &str) -> Option<u8> {
        self.players
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.g)
            .or_else(|| self.seen.values().find(|s| s.name.as_deref() == Some(name)).and_then(|s| s.virt.map(|v| v.1)))
    }

    fn bridged_index(&self, id: u32) -> bool {
        self.players.iter().any(|p| p.index == Some(id))
    }

    /// A bridged player's own actor, seen by the observer, is not another player for JJ2
    fn forget_virtual(&mut self, id: u32) {
        if let Some(s) = self.seen.get_mut(&id) {
            if let (Some((sock, g)), Some(srv)) = (s.virt.take(), &mut self.srv) {
                srv.remove_virtual(sock);
                self.roasts.remove(&g);
            }
        }
    }

    /// The game moved to `level`: the JJ2 server opens there, or its clients cycle there
    fn on_level(&mut self, level: &str) {
        let Some((file, lcrc, tcrc)) = jj2_level(&self.dir, level) else {
            eprintln!("bridge: the game's level {level} is not a JJ2 level here: JJ2 clients can't follow");
            return;
        };
        self.level = Some(level.to_string());
        self.cfg.level = file.clone();
        self.cfg.level_crc = lcrc;
        self.cfg.tileset_crc = tcrc;
        // virtual players and world are rebuilt from the new level's actors
        if let Some(srv) = &mut self.srv {
            for s in self.seen.values() {
                if let Some((sock, _)) = s.virt {
                    srv.remove_virtual(sock);
                }
            }
        }
        self.seen.clear();
        match &mut self.srv {
            None => {
                let srv = match Server::bind(self.cfg.clone()) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("bridge: JJ2 port {}: {e}", self.cfg.port);
                        std::process::exit(1);
                    }
                };
                eprintln!("bridge: JJ2 server on port {} with {file} ({level})", srv.local_port());
                self.srv = Some(srv);
                let srv = self.srv.as_mut().unwrap();
                if self.upnp {
                    srv.forward_ports();
                }
                if self.list {
                    srv.list_publicly(jj2net::listserver::DEFAULT_LISTS.iter().map(|h| h.to_string()).collect());
                }
            }
            Some(srv) => {
                eprintln!("bridge: level cycle to {file} ({level})");
                srv.config.level = file.clone();
                srv.config.level_crc = lcrc;
                srv.config.tileset_crc = tcrc;
                let p = jj2net::tcp::Packet::LevelCycle { level_crc: lcrc, tileset_crc: tcrc, level: file.into_bytes() };
                let sockets: Vec<u8> = srv.clients.keys().copied().collect();
                for s in sockets {
                    srv.send_packet(s, &p);
                }
                let resets: Vec<Event> = self.roasts.keys().map(|&g| Event::new(0x0E, vec![g, 0, 0xFF, 0])).collect();
                srv.broadcast_events(&resets, None);
            }
        }
        for r in self.roasts.values_mut() {
            *r = 0;
        }
    }

    fn observer_packet(&mut self, kind: u8, payload: &[u8]) {
        // LevelSetProperty GameMode (2, flags, mode, ...): JJ2 clients get the same mode
        if kind == resnet::packets::server::LEVEL_SET_PROPERTY && payload.len() >= 3 && payload[0] == 2 {
            let mode = jj2_mode(payload[2]);
            if self.cfg.mode != mode {
                eprintln!("bridge: the game mode is {mode:?} now");
                self.cfg.mode = mode;
                if let Some(srv) = &mut self.srv {
                    srv.config.mode = mode;
                }
            }
        }
        let Ok(p) = read_server(kind, payload) else { return };
        match p {
            ServerGame::CreateRemoteActor { id, flags, x, y, metadata, anim, .. } => {
                self.seen.insert(id, Seen { metadata, pos: (x as f32, y as f32), anim, anim_since: Instant::now(), flags, name: None, virt: None });
            }
            ServerGame::MarkRemoteActorAsPlayer { id, name, .. } if !name.is_empty() => {
                if self.bridged_index(id) || self.players.iter().any(|p| p.name == name && p.index.is_none()) {
                    // a bridged player (its index may not be known yet: then by its name)
                    if let Some(s) = self.seen.get_mut(&id) {
                        s.name = Some(name);
                    }
                    return;
                }
                let Some(srv) = &mut self.srv else { return };
                let Some(s) = self.seen.get_mut(&id) else { return };
                if s.virt.is_none() {
                    let ch = jj2_char_of_metadata(&s.metadata);
                    s.virt = srv.add_virtual(name.as_bytes(), ch, [0x10, 0x18, 0x20, 0x28]);
                    eprintln!("bridge: Resurrection player {name} is JJ2 player {:?}", s.virt.map(|v| v.1));
                    if let Some((_, g)) = s.virt {
                        self.roasts.insert(g, 0);
                    }
                }
                s.name = Some(name);
            }
            ServerGame::DestroyRemoteActor { id } => {
                if let Some(s) = self.seen.remove(&id) {
                    if let (Some((sock, g)), Some(srv)) = (s.virt, &mut self.srv) {
                        srv.remove_virtual(sock);
                        self.roasts.remove(&g);
                    }
                }
            }
            ServerGame::UpdateAllActors { actors, .. } => {
                for a in actors {
                    if let Some(s) = self.seen.get_mut(&a.id) {
                        if let Some(p) = a.pos {
                            s.pos = p;
                        }
                        if let Some(an) = a.anim {
                            if an != s.anim {
                                s.anim = an;
                                s.anim_since = Instant::now();
                            }
                        }
                        s.flags = a.flags;
                    }
                }
            }
            ServerGame::Roasted { victim, attacker } => {
                let (Some(v), Some(a)) = (self.jj2_id_by_name(&victim), self.jj2_id_by_name(&attacker)) else { return };
                let r = self.roasts.entry(a).or_insert(0);
                *r = r.saturating_add(1);
                let ev = Event::new(0x0E, vec![v, 0, a, *r]);
                if let Some(srv) = &mut self.srv {
                    srv.broadcast_events(&[ev], None);
                }
            }
            ServerGame::Chat { index, text, .. } => {
                // a Resurrection player's line goes to the JJ2 clients (the bridged players' own come from JJ2)
                if self.bridged_index(index) {
                    return;
                }
                if let (Some(srv), Some((sock, _))) = (&mut self.srv, self.seen.get(&index).and_then(|s| s.virt)) {
                    srv.virtual_chat(sock, &text);
                } else if let Some(srv) = &mut self.srv {
                    srv.say(&text);
                }
            }
            _ => {}
        }
    }

    /// The virtual players' states to the JJ2 clients
    fn send_virtual_states(&mut self) {
        // about as often as a JJ2 client sends its own
        if self.last_virtual_states.elapsed() < UPDATE_EVERY {
            return;
        }
        self.last_virtual_states = Instant::now();
        let Some(srv) = &mut self.srv else { return };
        let mut states = Vec::new();
        for s in self.seen.values() {
            let Some((_, g)) = s.virt else { continue };
            let ch = jj2_char_of_metadata(&s.metadata);
            let (anim, frame) = self.anims.jj2(ch, s.anim, s.anim_since.elapsed().as_secs_f32());
            let st = PlayerState { x: s.pos.0.max(0.0) as u16, y: s.pos.1.max(0.0) as u16, facing_right: s.flags & 0x10 == 0, anim, frame, ..Default::default() };
            states.push((g, st));
        }
        srv.send_virtual_states(states);
    }

    fn tick(&mut self) {
        // the observer: the level and the world
        while let Ok(Some(e)) = self.observer.poll(Duration::ZERO) {
            match e {
                ClientEvent::LoadLevel(l) => {
                    let name = String::from_utf8_lossy(&l.level_name).into_owned();
                    send(&mut self.observer, resnet::CHANNEL_MAIN, &write::level_ready(0), Delivery::Reliable);
                    self.on_level(&name);
                }
                ClientEvent::Packet(_, kind, payload) => self.observer_packet(kind, &payload),
                ClientEvent::Disconnected(r) => {
                    eprintln!("bridge: the game server closed the observer ({r:?}); stopping");
                    std::process::exit(3);
                }
                _ => {}
            }
        }
        let Some(srv) = &mut self.srv else { return };
        // JJ2 side
        let mut joined = Vec::new();
        let mut left = Vec::new();
        let mut shots = Vec::new();
        let mut chats = Vec::new();
        while let Some(e) = srv.poll() {
            match e {
                ServerEvent::Joined { socket, players } => {
                    let from = srv.clients.get(&socket).map(|c| c.addr.ip().to_string()).unwrap_or_else(|| "?".into());
                    joined.push((socket, players, from));
                }
                ServerEvent::Left { socket, .. } => left.push(socket),
                ServerEvent::Chat { socket, text } => chats.push((socket, jj2net::client::latin1(&text))),
                ServerEvent::Events { socket, events } => {
                    for e in events {
                        if e.kind == 0x07 && e.data.len() == 7 {
                            shots.push((socket, e.clone()));
                        }
                        // shots, morphs, CTF, counts: shown to the other JJ2 clients as the JJ2 host does
                        if matches!(e.kind, 0x07 | 0x09 | 0x1D | 0x1F) {
                            srv.broadcast_events(&[e], Some(socket));
                        }
                    }
                }
                ServerEvent::Tcp { .. } => {}
            }
        }
        for (socket, players, from) in joined {
            for (g, info) in players {
                let name = jj2net::client::latin1(&info.name);
                match Client::connect(self.res_addr, &name, &self.password, uuid()) {
                    Ok(res) => {
                        eprintln!("{} bridge: JJ2 player {name} from {from} (socket {socket}, player {g}) joins the game", jj2net::utc_now());
                        let now = Instant::now();
                        self.players.push(Bridged { socket, g, name, jj2_char: info.character(), res, index: None, health: MAX_HEALTH, keys: 0, weapon: 0, release_fire: None, last_update: now, last_pos: None, started: now, ack: None, seen: None, start: None, start_at: now, died_at: None, catch_up: None });
                        self.roasts.insert(g, 0);
                    }
                    Err(e) => eprintln!("bridge: can't connect {name} to the game: {e}"),
                }
            }
        }
        for socket in left {
            self.players.retain_mut(|p| {
                if p.socket == socket {
                    eprintln!("{} bridge: JJ2 player {} (socket {socket}, player {}) left", jj2net::utc_now(), p.name, p.g);
                    p.res.disconnect();
                    self.roasts.remove(&p.g);
                    false
                } else {
                    true
                }
            });
        }
        for (socket, text) in chats {
            // (a chat before the player has spawned has no index to go with, and the server would drop it)
            if let Some(p) = self.players.iter_mut().find(|p| p.socket == socket) {
                if let Some(index) = p.index {
                    send(&mut p.res, resnet::CHANNEL_MAIN, &write::chat(index, &text), Delivery::Reliable);
                }
            }
        }
        for (socket, e) in shots {
            let shooter = ((u16::from_le_bytes([e.data[0], e.data[1]]) >> 10) & 0x1f) as u8;
            let weapon = e.data[2] & 0x1f;
            let Some(p) = self.players.iter_mut().find(|p| p.socket == socket && p.g == shooter) else { continue };
            let Some(index) = p.index else { continue };
            if weapon > 8 {
                continue;
            }
            if weapon != p.weapon {
                p.weapon = weapon;
                send(&mut p.res, resnet::CHANNEL_MAIN, &write::change_weapon(index, weapon), Delivery::Reliable);
            }
            p.keys |= keys::FIRE;
            p.release_fire = Some(Instant::now() + FIRE_HOLD);
            send(&mut p.res, resnet::CHANNEL_MAIN, &write::key_press(index, p.keys), Delivery::Reliable);
        }
        // each bridged player: its connection, its position, its fire key
        let mut drop_jj2 = Vec::new();
        let mut damage = Vec::new();
        let mut spawned = Vec::new();
        for p in self.players.iter_mut() {
            while let Ok(Some(e)) = p.res.poll(Duration::ZERO) {
                match e {
                    ClientEvent::LoadLevel(_) => {
                        p.index = None;
                        send(&mut p.res, resnet::CHANNEL_MAIN, &write::level_ready(0), Delivery::Reliable);
                        send(&mut p.res, resnet::CHANNEL_MAIN, &write::player_ready(res_type(p.jj2_char), 0), Delivery::Reliable);
                    }
                    ClientEvent::Packet(_, kind, payload) => match read_server(kind, &payload) {
                        Ok(ServerGame::CreateControllablePlayer { index, health, .. }) => {
                            p.index = Some(index);
                            p.ack = None;
                            spawned.push(index);
                            p.health = health.clamp(0, 7);
                            p.keys = 0;
                            // a new level: the server takes the first update from start to start
                            p.catch_up = None;
                        }
                        Ok(ServerGame::PlayerTakeDamage { index, health }) if Some(index) == p.index => {
                            eprintln!("bridge: {} hit, health {health}", p.name);
                            p.health = health.clamp(0, 7);
                            if p.health == 0 {
                                p.died_at = Some(Instant::now());
                            }
                            damage.push((p.g, p.health));
                        }
                        Ok(ServerGame::PlayerRespawn { index, x, y }) if Some(index) == p.index => {
                            p.health = MAX_HEALTH;
                            let from = p.last_pos.map(|(x, y, _)| (x, y));
                            eprintln!("bridge: {} respawns at {x:.0},{y:.0} (was at {from:?})", p.name);
                            p.ack = Some(PendingAck { target: (x, y), from, deadline: Instant::now() + Duration::from_secs(8) });
                        }
                        Ok(ServerGame::PlayerMoveInstantly { index, x, y }) if Some(index) == p.index => {
                            eprintln!("bridge: {} moved by the server to {x:.0},{y:.0} (was at {:?})", p.name, p.last_pos.map(|(x, y, _)| (x as i32, y as i32)));
                            // JJ2 can't move a client: unless it gets there itself within a few updates (a warp tile both
                            // games have), the ack goes at the target and the server's copy catches up after
                            // (a correction of every update keeps coming while the player is out of step: the first
                            // deadline stays, or the ack and the catch-up would never come)
                            let deadline = match &p.ack {
                                Some(old) => old.deadline,
                                _ => Instant::now() + MOVE_ACK_WAIT,
                            };
                            let from = p.ack.as_ref().and_then(|a| a.from);
                            p.ack = Some(PendingAck { target: (x, y), from, deadline });
                        }
                        _ => {}
                    },
                    ClientEvent::Disconnected(r) => {
                        eprintln!("bridge: the game dropped JJ2 player {} ({r:?})", p.name);
                        drop_jj2.push(p.socket);
                    }
                    _ => {}
                }
            }
            let state = srv.clients.get(&p.socket).and_then(|c| {
                let i = c.players.iter().position(|(g, _)| *g == p.g)?;
                c.states.get(i).copied().flatten()
            });
            if let Some(st) = state {
                let pos = (st.x as f32, st.y as f32);
                if p.seen.is_none_or(|s| (pos.0 - s.0).hypot(pos.1 - s.1) > JUMP) {
                    p.start = Some(pos);
                    p.start_at = Instant::now();
                }
                p.seen = Some(pos);
            }
            let Some(index) = p.index else { continue };
            if p.release_fire.is_some_and(|t| Instant::now() >= t) {
                p.release_fire = None;
                p.keys &= !keys::FIRE;
                send(&mut p.res, resnet::CHANNEL_MAIN, &write::key_press(index, p.keys), Delivery::Reliable);
            }
            if p.last_update.elapsed() >= UPDATE_EVERY {
                p.last_update = Instant::now();
                if let (Some(st), Some(a)) = (state, &p.ack) {
                    // the server waits for the warp/respawn to be acknowledged (it drops updates until then): the JJ2
                    // player got there (a warp lands at the same place in both games), respawned at a start position
                    // of its own (the server accepts another start position), or the time is up
                    let pos = (st.x as f32, st.y as f32);
                    let near = (pos.0 - a.target.0).hypot(pos.1 - a.target.1) < ACK_NEAR;
                    // (it may have respawned already before the server's respawn came: appeared at a start after dying)
                    let respawned = a.from.is_some_and(|f| (pos.0 - f.0).hypot(pos.1 - f.1) > 150.0)
                        || (a.from.is_some() && p.died_at.is_some_and(|d| p.start_at >= d));
                    if near || respawned || Instant::now() >= a.deadline {
                        // a JJ2 player that respawned itself acks where it appeared (a start position, which the
                        // server accepts) - it may have moved on since; the server lets the next update through
                        // one that didn't follow at all (JJ2 can't move a client: a round start) acks at the target,
                        // and the server's copy then catches up with it as after a spawn
                        let fresh_start = p.died_at.is_some_and(|d| p.start_at >= d);
                        let pos = match (respawned, p.start) {
                            (true, Some(s)) if fresh_start || a.from.is_some_and(|f| (s.0 - f.0).hypot(s.1 - f.1) > JUMP) => s,
                            _ if near || respawned => pos,
                            _ => {
                                p.catch_up = Some(Instant::now() + CATCH_UP_TIME);
                                a.target
                            }
                        };
                        eprintln!("bridge: {} acknowledges at {:.0},{:.0} (target {:.0},{:.0})", p.name, pos.0, pos.1, a.target.0, a.target.1);
                        let ms = p.started.elapsed().as_millis() as u64 + 1;
                        send(&mut p.res, resnet::CHANNEL_MAIN, &write::ack_warped(index, ms, pos, (0.0, 0.0)), Delivery::Reliable);
                        if a.from.is_some() {
                            p.died_at = None;
                        }
                        p.ack = None;
                        p.last_pos = Some((pos.0, pos.1, Instant::now()));
                        continue;
                    }
                    // not yet: the updates go on. A warp parks the server's updates until the ack (they are
                    // dropped); a bump or correction doesn't, and stopping them there kept the server's copy where
                    // it was (bumped again and again at a race start)
                }
                if let Some(st) = state {
                    let mut pos = (st.x as f32, st.y as f32);
                    let now = Instant::now();
                    // the first update in a level goes from the server's start position to the JJ2 player's own
                    // (the server allows start to start only), then follows it to where it ran meanwhile
                    match p.catch_up {
                        None => {
                            pos = p.start.unwrap_or(pos);
                            p.catch_up = Some(now + CATCH_UP_TIME);
                        }
                        Some(until) if now < until => {
                            if let Some((x, y, _)) = p.last_pos {
                                let d = (pos.0 - x).hypot(pos.1 - y);
                                if d > CATCH_UP_STEP {
                                    pos = (x + (pos.0 - x) / d * CATCH_UP_STEP, y + (pos.1 - y) / d * CATCH_UP_STEP);
                                }
                            }
                        }
                        _ => {}
                    }
                    let speed = match p.last_pos {
                        Some((x, y, t)) => {
                            let dt = now.duration_since(t).as_secs_f32().max(0.001) * 60.0;
                            // worked out from positions, so a respawn or catch-up step would look like an impossible speed:
                            // kept inside the server's limit (32 per axis), as no JJ2 client claimed it
                            (((pos.0 - x) / dt).clamp(-MAX_SPEED, MAX_SPEED), ((pos.1 - y) / dt).clamp(-MAX_SPEED, MAX_SPEED))
                        }
                        None => (0.0, 0.0),
                    };
                    p.last_pos = Some((pos.0, pos.1, now));
                    let flags = player_flags::VISIBLE | if st.facing_right { 0 } else { player_flags::FACING_LEFT };
                    let ms = p.started.elapsed().as_millis() as u64 + 1;
                    send(&mut p.res, resnet::CHANNEL_UPDATES, &write::player_update(index, ms, pos, speed, flags), Delivery::Unreliable);
                }
            }
        }
        if !damage.is_empty() {
            let mut evs = Vec::new();
            for (g, health) in damage {
                self.shot_counter = (self.shot_counter + 1) & 0x3ff;
                // the bullet id is the server's own (shooter 31), as no JJ2 client fired it
                let id = (31u16 << 10) | self.shot_counter;
                let mut d = id.to_le_bytes().to_vec();
                d.push(g | (health as u8) << 5);
                d.push(3);
                evs.push(Event::new(0x0C, d));
            }
            srv.broadcast_events(&evs, None);
        }
        for id in spawned {
            self.forget_virtual(id);
        }
        let Some(srv) = &mut self.srv else { return };
        for s in drop_jj2 {
            srv.drop_client(s, jj2net::tcp::reason::KICKED);
        }
        self.send_virtual_states();
    }
}

/// A Resurrection `MpGameMode` as the JJ2 mode (team variants as the plain one; JJ2 has no team race or
/// team treasure hunt)
fn jj2_mode(m: u8) -> GameMode {
    match m {
        3 | 4 => GameMode::Race,
        5 | 6 => GameMode::Treasure,
        7 => GameMode::Ctf,
        8 => GameMode::Coop,
        _ => GameMode::Battle,
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let opt = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let flag = |k: &str| a.iter().any(|x| x == k);
    let (Some(res), Some(dir)) = (opt("--res"), opt("--dir")) else {
        eprintln!("usage: resbridge --res HOST:PORT --dir GAME_DIR [--port 10053] [--name NAME] [--password RES_PASSWORD] [--list] [--no-upnp] [--v4-only]");
        std::process::exit(2);
    };
    let res_addr: SocketAddr = match res.to_socket_addrs().ok().and_then(|mut i| i.next()) {
        Some(a) => a,
        None => {
            eprintln!("bridge: can't resolve {res}");
            std::process::exit(2);
        }
    };
    let dir = PathBuf::from(dir);
    let password = opt("--password").unwrap_or_default();
    let cfg = ServerConfig {
        name: opt("--name").unwrap_or_else(|| "Jazz2 Extended hybrid".into()),
        mode: GameMode::Battle,
        max_score: opt("--max-score").and_then(|s| s.parse().ok()).unwrap_or(10),
        port: opt("--port").and_then(|s| s.parse().ok()).unwrap_or(10053),
        listen_v6: !flag("--v4-only"),
        ..Default::default()
    };
    let observer = match Client::connect(res_addr, "[JJ2 bridge]", &password, uuid()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("bridge: {res}: {e}");
            std::process::exit(1);
        }
    };
    let mut b = Bridge {
        anims: AnimMap::load(&dir),
        dir,
        res_addr,
        password,
        srv: None,
        cfg,
        list: flag("--list"),
        upnp: !flag("--no-upnp"),
        observer,
        level: None,
        players: Vec::new(),
        seen: HashMap::new(),
        roasts: HashMap::new(),
        shot_counter: 0,
        last_virtual_states: Instant::now(),
    };
    eprintln!("bridge: joining the game at {res_addr}");
    loop {
        b.tick();
        std::thread::sleep(Duration::from_millis(5));
    }
}
