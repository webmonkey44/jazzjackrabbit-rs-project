//! Test client for the original protocol: joins a JJ2 / JJ2+ server, stands (or walks) at a position, chats,
//! and prints what the server sends.
//!
//!     jj2client --server 10.0.0.1:10052 [--name Bot] [--seconds 20] [--pos 1056,2578] [--walk] [--chat TEXT]
//!               [--shoot] [--hunt] [--shots N] [--gap PX] [--speed PX_PER_S] [--netlog FILE]
//!     --hunt: run (--speed, default 300 px/s) to PX (default 64) left of the first other client player (not the host, player 0) (as the server shows it) and shoot right at it,
//!             N times (default 30) every 0.4 s: a probe for how a server handles hits between clients
//!     jj2client --upnp-probe     look for a UPnP router and print its public address (changes nothing on it)

use jj2net::client::{Incoming, Phase, Session};
use jj2net::udp::{Event, PlayerState};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// `--netlog FILE`: JSON lines for tools/netmatrix-check.py (as resplayer's RESPLAYER_NETLOG): every second
/// the own position and where the others are seen, and hits (0C) and kills (0E) as the server tells them.
struct NetLog(Option<std::io::BufWriter<std::fs::File>>, String);

impl NetLog {
    fn line(&mut self, kind: &str, rest: &str) {
        use std::io::Write;
        let Some(f) = self.0.as_mut() else { return };
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = writeln!(f, "{{\"t\":{t},\"src\":{},\"proto\":\"jj2\",\"kind\":\"{kind}\"{rest}}}", quote(&self.1));
        let _ = f.flush();
    }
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

fn main() {
    let mut server = "127.0.0.1:10052".to_string();
    let mut name = "Bot".to_string();
    let mut seconds = 20u64;
    // a start position in battle1 (a JJ2 client starts and respawns at one of its own choice)
    let mut pos = (1056u16, 2424u16);
    let mut walk = false;
    let mut chat: Option<String> = None;
    let mut shoot = false;
    let mut hunt = false;
    let mut gap: u16 = 64;
    let mut max_shots: u16 = 30;
    let mut target: Option<(u16, u16)> = None;
    let mut netlog_path: Option<String> = None;
    let mut speed: f32 = 300.0;
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        match k.as_str() {
            "--server" => server = a.next().unwrap(),
            "--name" => name = a.next().unwrap(),
            "--seconds" => seconds = a.next().unwrap().parse().unwrap(),
            "--pos" => {
                let v = a.next().unwrap();
                let (x, y) = v.split_once(',').unwrap();
                pos = (x.parse().unwrap(), y.parse().unwrap());
            }
            "--walk" => walk = true,
            "--chat" => chat = Some(a.next().unwrap()),
            "--shoot" => shoot = true,
            "--hunt" => hunt = true,
            "--netlog" => netlog_path = a.next(),
            "--speed" => speed = a.next().unwrap().parse().unwrap(),
            "--shots" => max_shots = a.next().unwrap().parse().unwrap(),
            "--gap" => gap = a.next().unwrap().parse().unwrap(),
            "--upnp-probe" => {
                match jj2net::upnp::discover(Duration::from_secs(3)) {
                    Ok(g) => {
                        println!("router {} {} {} (we are {})", g.host, g.control_path, g.service, g.local_ip);
                        match g.external_ip() {
                            Ok(ip) => println!("public address {ip}"),
                            Err(e) => println!("public address unknown: {e}"),
                        }
                    }
                    Err(e) => println!("no UPnP router: {e}"),
                }
                return;
            }
            _ => {
                eprintln!("unknown option {k}");
                std::process::exit(2);
            }
        }
    }
    if !server.contains(':') {
        server.push_str(":10052");
    }
    let addr = server.parse().expect("server address");
    let t0 = Instant::now();
    let log = |s: String| println!("{:8.3} {s}", t0.elapsed().as_secs_f32());
    let mut s = match Session::connect(addr, &[(name.clone(), 0, 0, [0x10, 0x18, 0x20, 0x28])]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("connect: {e}");
            std::process::exit(1);
        }
    };
    log(format!("connected to {server}"));
    let mut played: Option<Instant> = None;
    let mut netlog = NetLog(netlog_path.and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new), name.clone());
    let mut last_netlog = Instant::now();
    // player id -> name, and where each other player was last seen
    let mut names: HashMap<u8, String> = HashMap::new();
    let mut seen: HashMap<u8, (u16, u16)> = HashMap::new();
    let mut me_now = pos;
    let mut health: i32 = 5;
    // --hunt: where the player is now (it starts where the server put it), and its speed
    let mut hunt_pos: Option<(f32, f32)> = None;
    let me_start = pos;
    let mut last_step = Instant::now();
    // a dead player respawns at its start a moment later, as JJ2 does
    let mut dead_at: Option<Instant> = None;
    let mut chatted = false;
    let mut shots = 0u16;
    // JJ2+ race pregame (30 s track preview): the server sends junk x/y for every player until
    // it says "GO!"; it only tells plain clients in chat ("... STARTED during |||Pregame")
    let mut pregame = false;
    while t0.elapsed() < Duration::from_secs(seconds) && s.phase != Phase::Closed {
        for m in s.poll() {
            match m {
                Incoming::States { states, .. } => {
                    let me = s.info.as_ref().map(|i| i.first_player).unwrap_or(255);
                    for (w, st) in &states {
                        if w & 31 != me && !pregame {
                            seen.insert(w & 31, (st.x, st.y));
                        }
                    }
                    if let Some((_, st)) = states.iter().find(|(w, _)| w & 31 != me && w & 31 != 0 && !pregame) {
                        target = Some((st.x, st.y));
                    }
                }
                Incoming::Events(e) => {
                    log(format!("events {:?}", e.iter().map(|e| (e.kind, &e.data)).collect::<Vec<_>>()));
                    let me = s.info.as_ref().map(|i| i.first_player).unwrap_or(255);
                    let name_of = |p: u8, names: &HashMap<u8, String>| names.get(&p).cloned().unwrap_or_else(|| format!("#{p}"));
                    for ev in &e {
                        // 0C: the player in the low 5 bits was hit, its health now in the top 3
                        if ev.kind == 0x0C && ev.data.len() == 4 {
                            let (p, hp) = (ev.data[2] & 0x1f, (ev.data[2] >> 5) as i32);
                            if p == me {
                                health = hp;
                                netlog.line("hit", &format!(",\"hp\":{hp}"));
                                if hp == 0 && dead_at.is_none() {
                                    dead_at = Some(Instant::now());
                                }
                            } else {
                                netlog.line("saw_hit", &format!(",\"who\":{},\"hp\":{hp}", quote(&name_of(p, &names))));
                            }
                        }
                        // 0E: victim, 0, attacker, roasts (attacker 0xFF: a reset)
                        if ev.kind == 0x0E && ev.data.len() == 4 && ev.data[2] != 0xFF {
                            let (v, a) = (name_of(ev.data[0] & 0x1f, &names), name_of(ev.data[2] & 0x1f, &names));
                            netlog.line("roast", &format!(",\"victim\":{},\"attacker\":{}", quote(&v), quote(&a)));
                        }
                    }
                }
                Incoming::PlayerList(l) => {
                    for (_, p) in &l {
                        names.insert(p.player_id & 31, jj2net::client::latin1(&p.name));
                    }
                    log(format!("{:?}", Incoming::PlayerList(l)));
                }
                Incoming::Joined { socket, players } => {
                    for p in &players {
                        names.insert(p.player_id & 31, jj2net::client::latin1(&p.name));
                    }
                    log(format!("{:?}", Incoming::Joined { socket, players }));
                }
                Incoming::Chat { ref text, .. } => {
                    if text.contains("Pregame") {
                        // states that came before this line were junk too
                        pregame = true;
                        seen.clear();
                        target = None;
                        hunt_pos = None;
                    } else if text.ends_with("GO!") {
                        pregame = false;
                    }
                    log(format!("{m:?}"));
                }
                other => log(format!("{other:?}")),
            }
        }
        if s.phase == Phase::Playing {
            let since = played.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
            if dead_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(1500)) {
                dead_at = None;
                health = 5;
                hunt_pos = Some((me_start.0 as f32, me_start.1 as f32));
                netlog.line("respawn", &format!(",\"at\":[{},{}]", me_start.0, me_start.1));
            }
            let (x, y) = match (hunt, target) {
                _ if dead_at.is_some() => me_now,
                (true, Some((tx, ty))) => {
                    // towards the spot next to the target at a running speed (a server with anti-cheat
                    // refuses teleports, so an instant jump there would only test that)
                    let want = (tx.saturating_sub(gap) as f32, ty as f32);
                    let cur = hunt_pos.unwrap_or((me_start.0 as f32, me_start.1 as f32));
                    let (dx, dy) = (want.0 - cur.0, want.1 - cur.1);
                    let d = dx.hypot(dy);
                    let step = speed * last_step.elapsed().as_secs_f32();
                    let next = if d <= step { want } else { (cur.0 + dx / d * step, cur.1 + dy / d * step) };
                    hunt_pos = Some(next);
                    (next.0.max(0.0) as u16, next.1.max(0.0) as u16)
                }
                _ if walk => (pos.0.wrapping_add((since * 60.0) as u16 % 200), pos.1),
                _ => pos,
            };
            last_step = Instant::now();
            s.set_state(PlayerState { x, y, facing_right: true, anim: 61, ..Default::default() });
            me_now = (x, y);
            if last_netlog.elapsed() >= Duration::from_secs(1) {
                last_netlog = Instant::now();
                let me = s.info.as_ref().map(|i| i.first_player).unwrap_or(255);
                let others: Vec<String> = seen
                    .iter()
                    .filter(|(&p, _)| p != me)
                    .map(|(p, (sx, sy))| format!("[{},{sx},{sy}]", quote(&names.get(p).cloned().unwrap_or_else(|| format!("#{p}")))))
                    .collect();
                netlog.line("state", &format!(",\"me\":[{},{}],\"hp\":{health},\"seen\":[{}]", me_now.0, me_now.1, others.join(",")));
            }
            if !chatted && since > 1.0 {
                if let Some(c) = &chat {
                    let _ = s.chat(c);
                    log(format!("said {c:?}"));
                }
                chatted = true;
            }
            let (limit, every) = if hunt { (max_shots, 0.4) } else { (3, 0.5) };
            if (shoot || (hunt && target.is_some())) && since > 2.0 && shots < limit && since > 2.0 + shots as f32 * every {
                let info = s.info.as_ref().unwrap();
                shots += 1;
                let netid = ((info.first_player as u16) << 10) | shots;
                let mut d = netid.to_le_bytes().to_vec();
                d.push(0x20);
                d.extend_from_slice(&x.to_le_bytes());
                d.extend_from_slice(&y.to_le_bytes());
                s.send_event(Event::new(7, d));
                log(format!("shot {shots}"));
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    log(format!("end: phase {:?} {}", s.phase, s.closed.clone().unwrap_or_default()));
    netlog.line("left", &format!(",\"why\":{}", quote(&s.closed.clone().unwrap_or_else(|| "end".into()))));
}
