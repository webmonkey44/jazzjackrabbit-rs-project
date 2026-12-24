//! Extended: online play on the original JJ2 protocol (`--connect HOST[:PORT]`), through `jj2net`.
//!
//! Plain 1.24 on the wire, which 1.24 and JJ2+ servers both accept. The level is the one the server names; the
//! local player is sent as JJ2 does (position, facing, JJ2 animation and frame); the other players are
//! `RemotePlayer` puppets moved by the server's state packets. Fair play: nothing here changes how the local game
//! plays, and only what the original client sends goes out.

use jazz2_core::actors::player::{player_type as pt, Player};
use jazz2_core::actors::puppet::RemotePlayer;
use jazz2_core::actors::state;
use jazz2_core::level::{ActorId, Level};
use jj2net::client::{Incoming, Phase, Session};
use jj2net::udp::PlayerState;
use std::cell::RefCell;
use std::collections::HashMap;
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

pub struct Online {
    s: Session,
    /// net player → (name, JJ2 character)
    names: HashMap<u8, (String, u8)>,
    remotes: HashMap<u8, ActorId>,
    first: u8,
    count: u8,
    /// the 10-bit counter of our bullets' net ids
    shots: u16,
    /// JAZZ2_NETLOG=FILE: JSON lines for tools/netmatrix-check.py (own name, last state line)
    netlog: Option<std::io::BufWriter<std::fs::File>>,
    my_name: String,
    last_netlog: Instant,
    /// JJ2+ race pregame: the server sends junk x/y until "GO!" (shown as sent, as the
    /// real client does; only kept out of the netlog)
    pregame: bool,
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

thread_local! {
    static NET: RefCell<Option<Online>> = const { RefCell::new(None) };
}

/// JJ2 character (0 Jazz, 1 Spaz, 2 Bird, 3 Lori) of a `PlayerType`, and back
fn jj2_char(t: u8) -> u8 {
    match t {
        pt::SPAZ => 1,
        pt::LORI => 3,
        _ => 0,
    }
}

fn player_type(c: u8) -> u8 {
    match c & 3 {
        1 => pt::SPAZ,
        3 => pt::LORI,
        _ => pt::JAZZ,
    }
}

/// The game's name for a level file the server names ("BATTLE1.j2l" → "unknown/battle1"), if it is there
pub fn level_name(dir: &std::path::Path, file: &str) -> Option<String> {
    let stem = file.rsplit(['/', '\\']).next()?.to_lowercase();
    let stem = stem.strip_suffix(".j2l").unwrap_or(&stem).to_string();
    let episodes = dir.join("Cache").join("Episodes");
    for ep in ["unknown"].into_iter().map(String::from).chain(
        std::fs::read_dir(&episodes).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()),
    ) {
        if episodes.join(&ep).join(format!("{stem}.j2l")).is_file() {
            return Some(format!("{ep}/{stem}"));
        }
    }
    None
}

/// Connects and waits for the server details; returns the level to start. The session is kept for [`tick`].
pub fn connect(dir: &std::path::Path, server: &str, name: &str, ty: u8, upnp: bool) -> Result<String, String> {
    let with_port = if server.contains(':') { server.to_string() } else { format!("{server}:{}", jj2net::GAME_PORT) };
    let addr = with_port.to_socket_addrs().map_err(|e| format!("{server}: {e}"))?.next().ok_or(format!("{server}: no address"))?;
    let fur = [0x10, 0x18, 0x20, 0x28];
    let mut s = Session::connect(addr, &[(name.to_string(), jj2_char(ty), 0, fur)]).map_err(|e| format!("{with_port}: {e}"))?;
    if upnp && jj2net::upnp::worth_forwarding(&addr) {
        s.forward_udp();
    }
    let t0 = Instant::now();
    let mut names = HashMap::new();
    while s.info.is_none() {
        if s.phase == Phase::Closed {
            return Err(s.closed.clone().unwrap_or_default());
        }
        if t0.elapsed() > Duration::from_secs(10) {
            return Err(format!("{with_port}: no answer"));
        }
        for m in s.poll() {
            if let Incoming::PlayerList(l) = m {
                for (_, p) in l {
                    names.insert(p.player_id, (jj2net::client::latin1(&p.name), p.character()));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let info = s.info.clone().unwrap();
    eprintln!(
        "online: {} on {with_port}, {:?}, socket {}{}",
        info.level,
        info.mode,
        info.socket,
        if info.plus_server { " (JJ2+ server)" } else { "" }
    );
    let level = level_name(dir, &info.level).ok_or(format!("the server's level {} is not here (downloads come later)", info.level))?;
    let netlog = std::env::var_os("JAZZ2_NETLOG").and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new);
    let o = Online { s, names, remotes: HashMap::new(), first: info.first_player, count: 1, shots: 0, netlog, my_name: name.to_string(), last_netlog: Instant::now(), pregame: false };
    NET.with(|n| *n.borrow_mut() = Some(o));
    jazz2_core::level::set_multiplayer_spawns(true);
    Ok(level)
}

/// Whether a server is joined (headless runs then keep real time)
pub fn active() -> bool {
    NET.with(|n| n.borrow().is_some())
}

/// After each level frame: what arrived goes into the level, the local player's state goes out
pub fn tick(lvl: &mut Level) {
    NET.with(|n| {
        let mut g = n.borrow_mut();
        let Some(o) = g.as_mut() else { return };
        o.tick(lvl);
    });
}

impl Online {
    fn netlog(&mut self, kind: &str, rest: &str) {
        use std::io::Write;
        let Some(f) = self.netlog.as_mut() else { return };
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = writeln!(f, "{{\"t\":{t},\"src\":{},\"proto\":\"jj2\",\"kind\":\"{kind}\"{rest}}}", quote(&self.my_name));
        let _ = f.flush();
    }

    /// The netlog's state line: the local player and the remote puppets as this game has them
    fn netlog_state(&mut self, lvl: &mut Level) {
        if self.netlog.is_none() || self.last_netlog.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_netlog = Instant::now();
        let me = lvl.players.first().copied().and_then(|id| lvl.actor(id)).map(|a| (a.base().pos, a.base().health));
        let Some((pos, hp)) = me else { return };
        let mut seen = Vec::new();
        for (who, &id) in self.remotes.iter().filter(|_| !self.pregame) {
            if let Some(a) = lvl.actor(id) {
                let name = self.names.get(who).map(|n| n.0.clone()).unwrap_or_else(|| format!("#{who}"));
                seen.push(format!("[{},{:.0},{:.0}]", quote(&name), a.base().pos.x, a.base().pos.y));
            }
        }
        self.netlog("state", &format!(",\"me\":[{:.0},{:.0}],\"hp\":{hp},\"seen\":[{}]", pos.x, pos.y, seen.join(",")));
    }

    fn tick(&mut self, lvl: &mut Level) {
        self.netlog_state(lvl);
        // the local player, as the original client sends it
        if let Some(st) = local_state(lvl) {
            self.s.set_state(st);
        }
        // our shots (JJ2 event 07: net id = player << 10 | counter, weapon | 0x20 right | 0x80 powered, x, y)
        for sh in std::mem::take(&mut lvl.net_shots) {
            if sh.weapon > 8 {
                continue; // Resurrection-only weapon: JJ2 has no number for it
            }
            self.shots = (self.shots + 1) & 0x3ff;
            let netid = (self.first as u16) << 10 | self.shots;
            let mut d = netid.to_le_bytes().to_vec();
            d.push(sh.weapon | if sh.facing_left { 0 } else { 0x20 } | if sh.upgraded { 0x80 } else { 0 });
            d.extend_from_slice(&(sh.x.clamp(0, 0x7fff) as u16).to_le_bytes());
            d.extend_from_slice(&(sh.y.clamp(0, 0x7fff) as u16).to_le_bytes());
            self.s.send_event(jj2net::udp::Event::new(7, d));
        }
        for m in self.s.poll() {
            match m {
                Incoming::PlayerList(l) => {
                    for (_, p) in l {
                        self.names.insert(p.player_id, (jj2net::client::latin1(&p.name), p.character()));
                    }
                }
                Incoming::Joined { players, .. } => {
                    for p in players {
                        let name = jj2net::client::latin1(&p.name);
                        eprintln!("online: {name} joined");
                        self.names.insert(p.player_id, (name, p.character()));
                    }
                }
                Incoming::Chat { text, .. } => {
                    if text.contains("Pregame") {
                        self.pregame = true;
                    } else if text.ends_with("GO!") {
                        self.pregame = false;
                    }
                    eprintln!("online chat: {text}");
                }
                Incoming::States { reset, states } => {
                    if reset {
                        for (_, id) in self.remotes.drain() {
                            if let Some(a) = lvl.actor(id) {
                                a.base_mut().state |= state::IS_DESTROYED;
                            }
                        }
                    }
                    for (who, st) in states {
                        self.remote(lvl, who & 0x1f, &st);
                    }
                }
                Incoming::Events(evs) => {
                    for e in evs {
                        if e.kind == 7 && e.data.len() == 7 {
                            self.remote_shot(lvl, &e.data);
                        }
                        // 0C: player (low 5 bits) was hit by object/bullet; the top 3 bits are its health now
                        if e.kind == 0x0C && e.data.len() == 4 {
                            self.hit(lvl, e.data[2] & 0x1f, (e.data[2] >> 5) as i32);
                        }
                        // 0E: victim, 0, attacker, roasts (attacker 0xFF: a reset); only logged
                        if e.kind == 0x0E && e.data.len() == 4 && e.data[2] != 0xFF && self.netlog.is_some() {
                            let name = |p: u8, o: &Online| {
                                if p >= o.first && p < o.first + o.count {
                                    o.my_name.clone()
                                } else {
                                    o.names.get(&p).map(|n| n.0.clone()).unwrap_or_else(|| format!("#{p}"))
                                }
                            };
                            let (v, a) = (name(e.data[0] & 0x1f, self), name(e.data[2] & 0x1f, self));
                            self.netlog("roast", &format!(",\"victim\":{},\"attacker\":{}", quote(&v), quote(&a)));
                        }
                    }
                }
                Incoming::Disconnected { reason } => {
                    eprintln!("online: disconnected (reason {reason})");
                    self.netlog("left", &format!(",\"why\":\"reason {reason}\""));
                }
                _ => {}
            }
        }
        if self.s.phase == Phase::Closed {
            if let Some(why) = self.s.closed.take() {
                eprintln!("online: {why}");
            }
        }
    }

    /// Another player's shot: spawned at their gun, owned by their puppet (it doesn't hurt this player: hits
    /// come from the server's events)
    fn remote_shot(&mut self, lvl: &mut Level, d: &[u8]) {
        let netid = u16::from_le_bytes([d[0], d[1]]);
        let who = (netid >> 10) as u8 & 0x1f;
        let Some(&owner) = self.remotes.get(&who) else { return };
        let weapon = d[2] & 0x1f;
        if weapon > 8 || weapon == 6 {
            return; // (TNT is placed, not fired)
        }
        let left = d[2] & 0x20 == 0;
        let (x, y) = (u16::from_le_bytes([d[3], d[4]]) as i32, u16::from_le_bytes([d[5], d[6]]) as i32);
        let gun = jazz2_core::actors::Vec2 { x: x as f32, y: y as f32 };
        let speed = jazz2_core::actors::Vec2 { x: 0.0, y: 0.0 };
        let up = (d[2] >> 7) & 1;
        jazz2_core::actors::weapons::fire_shot(lvl, weapon, owner, (x, y - 8, 0), up, gun, speed, 0.0, left);
    }

    /// The server says one of our players was hit: it takes the hit, and its health follows the server's
    fn hit(&mut self, lvl: &mut Level, who: u8, health: i32) {
        if who < self.first || who >= self.first + self.count {
            if self.netlog.is_some() {
                let name = self.names.get(&who).map(|n| n.0.clone()).unwrap_or_else(|| format!("#{who}"));
                self.netlog("saw_hit", &format!(",\"who\":{},\"hp\":{health}", quote(&name)));
            }
            return;
        }
        self.netlog("hit", &format!(",\"hp\":{health}"));
        let Some(&id) = lvl.players.get((who - self.first) as usize) else { return };
        let Some(mut a) = lvl.take_actor(id) else { return };
        if let Some(p) = a.as_any().downcast_mut::<Player>() {
            let lost = (p.base.health - health).max(1);
            p.take_damage_ex(lvl, lost, 0.0, true);
            p.base.health = health;
        }
        lvl.put_actor(id, a);
    }

    fn remote(&mut self, lvl: &mut Level, who: u8, st: &PlayerState) {
        if who >= self.first && who < self.first + self.count {
            return;
        }
        let (name, ch) = self.names.get(&who).cloned().unwrap_or_else(|| (format!("player {who}"), 0));
        let id = *self
            .remotes
            .entry(who)
            .or_insert_with(|| RemotePlayer::create(lvl, player_type(ch), who, &name, (st.x as f32, st.y as f32)));
        let Some(mut a) = lvl.take_actor(id) else { return };
        if let Some(p) = a.as_any().downcast_mut::<RemotePlayer>() {
            p.apply(lvl, st.x as f32, st.y as f32, st.facing_right, st.anim & 0x7f, st.frame & 0x3f);
        }
        lvl.put_actor(id, a);
    }
}

fn local_state(lvl: &mut Level) -> Option<PlayerState> {
    let id = *lvl.players.first()?;
    let a = lvl.actor(id)?;
    let b = a.base();
    let (x, y) = (b.pos.x.max(0.0) as u16, b.pos.y.max(0.0) as u16);
    let facing_right = !b.has(state::IS_FACING_LEFT);
    let (anim, frame) = match b.active_animation() {
        Some(an) => {
            let anim = an.jj2.map(|j| j.1).unwrap_or(61);
            let frame = (b.renderer.current_frame - an.frame_offset).clamp(0, 63) as u8;
            (anim, frame)
        }
        None => (61, 0),
    };
    let (vx, vy) = a
        .as_any()
        .downcast_mut::<Player>()
        .map(|p| (p.base.speed.x, p.base.speed.y))
        .unwrap_or((0.0, 0.0));
    Some(PlayerState {
        x,
        y,
        facing_right,
        anim,
        frame,
        vx: (vx * 4.0).clamp(-128.0, 127.0) as i8,
        vy: (vy * 4.0).clamp(-128.0, 127.0) as i8,
        ..Default::default()
    })
}
