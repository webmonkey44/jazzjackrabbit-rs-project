//! A scripted Resurrection player for local tests (the JJ2 bridge, hybrid games):
//!   resplayer HOST:PORT [NAME] [SECONDS]
//! Joins, spawns as Jazz, walks (at a plausible speed, the server's anti-cheat applies) towards the nearest
//! other player and fires at it from 48 px away. Logs what it sees: players, damage, kills.
//! RESPLAYER_GOTO="x,y;x,y" walks those points instead (from RESPLAYER_GOTO_AFTER seconds on).
//! RESPLAYER_LEAVE_ON_SPAWN=1 disconnects as soon as it is spawned (how a list probe joins).
//! RESPLAYER_NETLOG=FILE writes what it sees as JSON lines (tools/netmatrix.sh).

use enet::Delivery;
use resnet::client::{Client, ClientEvent};
use resnet::game::{keys, player_flags, read_server, write, ServerGame};
use std::collections::HashMap;
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

/// RESPLAYER_NETLOG=FILE: one JSON object per line for tools/netmatrix-check.py: every second the player's own
/// position and health and where it sees the others, and the events (hit, roast, respawn, left). `t` is wall
/// clock milliseconds, so the logs of several clients line up.
struct NetLog(Option<std::io::BufWriter<std::fs::File>>, String);

impl NetLog {
    fn line(&mut self, kind: &str, rest: &str) {
        use std::io::Write;
        let Some(f) = self.0.as_mut() else { return };
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let _ = writeln!(f, "{{\"t\":{t},\"src\":{},\"proto\":\"res\",\"kind\":\"{kind}\"{rest}}}", quote(&self.1));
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

fn send(c: &mut Client, ch: u8, p: &[u8], d: Delivery) {
    let _ = c.send(ch, p[0], &p[1..], d);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let addr = a.get(1).and_then(|s| s.to_socket_addrs().ok()).and_then(|mut i| i.next()).expect("usage: resplayer HOST:PORT [NAME] [SECONDS]");
    let name = a.get(2).cloned().unwrap_or_else(|| "ResBot".into());
    let secs: u64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
    let mut uuid = [0u8; 16];
    // from the name: the same player in every run (comparing servers)
    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    uuid[..8].copy_from_slice(&h.to_le_bytes());
    let mut c = Client::connect(addr, &name, "", uuid).expect("connect");
    // RESPLAYER_ASSETS=FILE: lines "KIND SIZE CRC32 PATH" (what RESPLAYER_ASSETS_SAVE wrote); assets listed
    // there count as present, so the join skips the download (load tests of the game itself)
    if let Some(t) = std::env::var_os("RESPLAYER_ASSETS").and_then(|p| std::fs::read_to_string(p).ok()) {
        let table: HashMap<(u8, Vec<u8>), (i64, u32)> = t
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(4, ' ');
                let kind = f.next()?.parse().ok()?;
                let size = f.next()?.parse().ok()?;
                let crc = u32::from_str_radix(f.next()?, 16).ok()?;
                Some(((kind, f.next()?.as_bytes().to_vec()), (size, crc)))
            })
            .collect();
        c.asset_check = Box::new(move |a| table.get(&(a.kind, a.path.clone())).copied().unwrap_or((0, 0)));
    }
    // RESPLAYER_ASSETS_SAVE=FILE: appends a "KIND SIZE CRC32 PATH" line for each asset the server streams
    let mut asset_save = std::env::var_os("RESPLAYER_ASSETS_SAVE");
    let mut streaming: Option<(u8, Vec<u8>, Vec<u8>)> = None;
    let start = Instant::now();
    let log = |s: String| println!("{:8.3} {s}", start.elapsed().as_secs_f32());
    let mut index: Option<u32> = None;
    let mut pos = (0.0f32, 0.0f32);
    let mut others: HashMap<u32, ((f32, f32), String, bool)> = HashMap::new();
    let mut last_update = Instant::now();
    let mut last_fire = Instant::now();
    let mut keys_down = 0u64;
    let mut facing_left = false;
    let mut pending_ack: Option<(f32, f32)> = None;
    let mut last_seen_log = Instant::now();
    let mut netlog = NetLog(std::env::var_os("RESPLAYER_NETLOG").and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new), name.to_string());
    let mut last_netlog = Instant::now();
    let mut health = 0i32;
    // RESPLAYER_DUMP=FILE: every packet received, normalised (resnet::dump), for comparing two servers
    let mut dump = std::env::var_os("RESPLAYER_DUMP").and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new);
    let mut norm = resnet::dump::Normaliser::default();
    // RESPLAYER_CHAT="line|line": chat lines (commands too) sent one every 500 ms once spawned
    let mut chat_queue: std::collections::VecDeque<String> =
        std::env::var("RESPLAYER_CHAT").map(|v| v.split('|').filter(|l| !l.is_empty()).map(String::from).collect()).unwrap_or_default();
    let mut last_chat = Instant::now();
    // RESPLAYER_GOTO="x,y;x,y": walk these points in turn (and stay at the last) instead of chasing a player
    let mut waypoints: std::collections::VecDeque<(f32, f32)> = std::env::var("RESPLAYER_GOTO")
        .map(|v| v.split(';').filter_map(|w| w.split_once(',')).filter_map(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))).collect())
        .unwrap_or_default();
    let use_waypoints = !waypoints.is_empty();
    // RESPLAYER_GOTO_AFTER=SECONDS: stand still until then
    let goto_after = std::env::var("RESPLAYER_GOTO_AFTER").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    // other remote actors (ids from 256): created, destroyed, updates seen
    let mut actors: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let (mut created, mut destroyed, mut updated) = (0u32, 0u32, 0u32);
    while start.elapsed() < Duration::from_secs(secs) {
        while let Ok(Some(e)) = c.poll(Duration::from_millis(2)) {
            match e {
                ClientEvent::LoadLevel(l) => {
                    if let Some(f) = dump.as_mut() {
                        use std::io::Write;
                        let _ = writeln!(f, "LoadLevel {:?}", l);
                    }
                    log(format!("level {}", String::from_utf8_lossy(&l.level_name)));
                    index = None;
                    others.clear();
                    send(&mut c, resnet::CHANNEL_MAIN, &write::level_ready(0), Delivery::Reliable);
                    send(&mut c, resnet::CHANNEL_MAIN, &write::player_ready(1, 0), Delivery::Reliable);
                }
                ClientEvent::Packet(ch, kind, payload) => match {
                    if let (Some(f), Some(line)) = (dump.as_mut(), norm.line(ch, kind, &payload)) {
                        use std::io::Write;
                        let _ = writeln!(f, "{line}");
                    }
                    if kind == resnet::packets::server::STREAM_ASSET && asset_save.is_some() {
                        save_stream(&payload, &mut streaming, &mut asset_save);
                    }
                    read_server(kind, &payload)
                } {
                    Ok(ServerGame::CreateControllablePlayer { index: i, x, y, health: h, .. }) => {
                        health = h;
                        index = Some(i);
                        pos = (x as f32, y as f32);
                        log(format!("spawned as player {i} at {x},{y}, health {health}"));
                        netlog.line("spawn", &format!(",\"at\":[{x},{y}],\"hp\":{health}"));
                        if std::env::var_os("RESPLAYER_LEAVE_ON_SPAWN").is_some() {
                            // a list probe's join: in and straight out again
                            c.disconnect();
                            return;
                        }
                        send(&mut c, resnet::CHANNEL_MAIN, &write::chat(i, &format!("hello from {name}")), Delivery::Reliable);
                    }
                    Ok(ServerGame::CreateRemoteActor { id, x, y, metadata, .. }) if metadata.starts_with("Interactive/Player") => {
                        others.insert(id, ((x as f32, y as f32), String::new(), true));
                    }
                    Ok(ServerGame::CreateRemoteActor { id, .. }) => {
                        actors.insert(id);
                        created += 1;
                    }
                    Ok(ServerGame::Other(k, p)) if k == resnet::packets::server::CREATE_MIRRORED_ACTOR => {
                        if let Ok(id) = resnet::codec::Reader::new(&p).var_u32() {
                            actors.insert(id);
                            created += 1;
                        }
                    }
                    Ok(ServerGame::MarkRemoteActorAsPlayer { id, name, .. }) if !name.is_empty() => {
                        if let Some(o) = others.get_mut(&id) {
                            if o.1 != name {
                                log(format!("sees player {name} (actor {id})"));
                            }
                            o.1 = name;
                        }
                    }
                    Ok(ServerGame::DestroyRemoteActor { id }) => {
                        others.remove(&id);
                        if actors.remove(&id) {
                            destroyed += 1;
                        }
                    }
                    Ok(ServerGame::UpdateAllActors { actors: actors_upd, .. }) => {
                        for u in actors_upd {
                            if actors.contains(&u.id) {
                                updated += 1;
                            }
                            if let (Some(o), Some(p)) = (others.get_mut(&u.id), u.pos) {
                                o.0 = p;
                            }
                        }
                    }
                    Ok(ServerGame::PlayerTakeDamage { index: i, health: h }) if Some(i) == index => {
                        health = h;
                        log(format!("hit, health {h}"));
                        netlog.line("hit", &format!(",\"hp\":{h}"));
                    }
                    Ok(ServerGame::PlayerRespawn { index: i, x, y }) if Some(i) == index => {
                        log(format!("respawn at {x:.0},{y:.0}"));
                        netlog.line("respawn", &format!(",\"at\":[{x:.0},{y:.0}]"));
                        pos = (x, y);
                        pending_ack = Some((x, y));
                    }
                    Ok(ServerGame::PlayerMoveInstantly { index: i, x, y }) if Some(i) == index => {
                        pos = (x, y);
                        pending_ack = Some((x, y));
                    }
                    Ok(ServerGame::Roasted { victim, attacker }) => {
                        log(format!("{attacker} roasted {victim}"));
                        netlog.line("roast", &format!(",\"victim\":{},\"attacker\":{}", quote(&victim.to_string()), quote(&attacker.to_string())));
                    }
                    Ok(ServerGame::Chat { text, .. }) => log(format!("chat: {text}")),
                    _ => {}
                },
                ClientEvent::Disconnected(r) => {
                    log(format!("disconnected: {r:?}"));
                    netlog.line("left", &format!(",\"why\":{}", quote(&format!("{r:?}"))));
                    return;
                }
                _ => {}
            }
        }
        let Some(i) = index else { continue };
        if !chat_queue.is_empty() && last_chat.elapsed() > Duration::from_millis(500) {
            last_chat = Instant::now();
            let l = chat_queue.pop_front().unwrap();
            send(&mut c, resnet::CHANNEL_MAIN, &write::chat(i, &l), Delivery::Reliable);
        }
        if last_update.elapsed() < Duration::from_millis(33) {
            continue;
        }
        last_update = Instant::now();
        if last_seen_log.elapsed() > Duration::from_secs(2) {
            last_seen_log = Instant::now();
            log(format!("actors: {} live, {created} created, {destroyed} destroyed, {updated} updates", actors.len()));
            for o in others.values().filter(|o| !o.1.is_empty()) {
                log(format!("{} at {:.0},{:.0} (me {:.0},{:.0})", o.1, o.0 .0, o.0 .1, pos.0, pos.1));
            }
        }
        if last_netlog.elapsed() >= Duration::from_secs(1) {
            last_netlog = Instant::now();
            let seen: Vec<String> = others.values().filter(|o| !o.1.is_empty()).map(|o| format!("[{},{:.0},{:.0}]", quote(&o.1), o.0 .0, o.0 .1)).collect();
            netlog.line("state", &format!(",\"me\":[{:.0},{:.0}],\"hp\":{health},\"seen\":[{}]", pos.0, pos.1, seen.join(",")));
        }
        let ms = start.elapsed().as_millis() as u64 + 1;
        if let Some(p) = pending_ack.take() {
            send(&mut c, resnet::CHANNEL_MAIN, &write::ack_warped(i, ms, p, (0.0, 0.0)), Delivery::Reliable);
            continue;
        }
        // towards the nearest other player, 6 px per update (well inside the anti-cheat budget)
        let target = others.values().filter(|o| !o.1.is_empty()).map(|o| o.0).min_by(|a, b| {
            let da = (a.0 - pos.0).hypot(a.1 - pos.1);
            let db = (b.0 - pos.0).hypot(b.1 - pos.1);
            da.total_cmp(&db)
        });
        let mut speed = (0.0, 0.0);
        if use_waypoints {
            if start.elapsed().as_secs_f32() < goto_after {
                // standing still
            } else if let Some(&t) = waypoints.front() {
                let (dx, dy) = (t.0 - pos.0, t.1 - pos.1);
                let d = dx.hypot(dy);
                if d > 4.0 {
                    let k = 6.0f32.min(d) / d;
                    speed = (dx * k, dy * k);
                    pos = (pos.0 + speed.0, pos.1 + speed.1);
                } else if waypoints.len() > 1 {
                    log(format!("reached {:.0},{:.0}", t.0, t.1));
                    waypoints.pop_front();
                }
            }
        } else if let Some(t) = target {
            let (dx, dy) = (t.0 - 48.0 * (t.0 - pos.0).signum() - pos.0, t.1 - pos.1);
            let d = dx.hypot(dy);
            if d > 4.0 {
                let k = 6.0f32.min(d) / d;
                speed = (dx * k, dy * k);
                pos = (pos.0 + speed.0, pos.1 + speed.1);
            }
            facing_left = t.0 < pos.0;
            // fire twice a second once level with the target
            if (t.1 - pos.1).abs() < 24.0 && (t.0 - pos.0).abs() < 200.0 && last_fire.elapsed() > Duration::from_millis(500) {
                last_fire = Instant::now();
                keys_down |= keys::FIRE;
                send(&mut c, resnet::CHANNEL_MAIN, &write::key_press(i, keys_down), Delivery::Reliable);
            } else if keys_down & keys::FIRE != 0 && last_fire.elapsed() > Duration::from_millis(60) {
                keys_down &= !keys::FIRE;
                send(&mut c, resnet::CHANNEL_MAIN, &write::key_press(i, keys_down), Delivery::Reliable);
            }
        }
        let flags = player_flags::VISIBLE | if facing_left { player_flags::FACING_LEFT } else { 0 };
        send(&mut c, resnet::CHANNEL_UPDATES, &write::player_update(i, ms, pos, speed, flags), Delivery::Unreliable);
    }
    netlog.line("left", ",\"why\":\"end\"");
    c.disconnect();
    let _ = c.poll(Duration::from_millis(200));
}

/// One StreamAsset packet: 1 = begin (kind, path, size), 2 = chunk (length, bytes), 3 = end.
fn save_stream(p: &[u8], cur: &mut Option<(u8, Vec<u8>, Vec<u8>)>, out: &mut Option<std::ffi::OsString>) {
    let mut r = resnet::codec::Reader::new(p);
    match r.u8() {
        Ok(1) => {
            let (Ok(kind), Ok(n)) = (r.u8(), r.var_u32()) else { return };
            if let Ok(path) = r.bytes(n as usize) {
                *cur = Some((kind, path.to_vec(), Vec::new()));
            }
        }
        Ok(2) => {
            if let (Some((_, _, data)), Ok(n)) = (cur.as_mut(), r.var_i64()) {
                if let Ok(b) = r.bytes(n as usize) {
                    data.extend_from_slice(b);
                }
            }
        }
        Ok(3) => {
            if let (Some((kind, path, data)), Some(f)) = (cur.take(), out.as_ref()) {
                use std::io::Write;
                let line = format!("{kind} {} {:08x} {}\n", data.len(), resnet::codec::crc32(&data), String::from_utf8_lossy(&path));
                let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut w| w.write_all(line.as_bytes()));
            }
        }
        _ => {}
    }
}
