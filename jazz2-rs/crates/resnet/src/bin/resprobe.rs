//! resprobe HOST[:PORT] [NAME] [PASSWORD] — joins a Jazz² Resurrection (3.9.0 protocol) server, prints the
//! handshake and the first packets, then leaves. A test tool for the Rust protocol port.
use resnet::client::{Client, ClientEvent};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 2 {
        eprintln!("usage: resprobe HOST[:PORT] [NAME] [PASSWORD] [SECONDS]");
        std::process::exit(2);
    }
    let addr = resolve(&a[1]).unwrap_or_else(|| { eprintln!("cannot resolve {}", a[1]); std::process::exit(2) });
    let name = a.get(2).map(String::as_str).unwrap_or("rsprobe");
    let pw = a.get(3).map(String::as_str).unwrap_or("");
    let secs: u64 = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut uuid = [0u8; 16];
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1);
    for (i, b) in uuid.iter_mut().enumerate() { *b = (seed >> ((i % 8) * 8)) as u8 ^ (i as u8 * 37); }
    let mut c = Client::connect(addr, name, pw, uuid).expect("bind");
    println!("connecting to {addr}");
    let end = Instant::now() + Duration::from_secs(secs);
    let mut counts = std::collections::BTreeMap::new();
    let mut left = false;
    while Instant::now() < end {
        match c.poll(Duration::from_millis(50)) {
            Ok(Some(ClientEvent::Connected)) => println!("connected, auth sent"),
            Ok(Some(ClientEvent::Authenticated(r))) => println!("authenticated: flags {} server id {:02x?} accepts {:?}", r.flags, r.server_id, r.version_range),
            Ok(Some(ClientEvent::LoadLevel(l))) => println!("load level \"{}\" mode {} state {} flags 0x{:x} health {} kills {} time {}s players 0x{:x}", String::from_utf8_lossy(&l.level_name), l.game_mode, l.level_state, l.flags, l.initial_health, l.total_kills, l.max_game_time_secs, l.allowed_player_types),
            Ok(Some(ClientEvent::Packet(ch, ty, p))) => { if ty == resnet::packets::server::VALIDATE_ASSETS { println!("validate assets ({} bytes), answered", p.len()); } *counts.entry(ty).or_insert(0u32) += 1; let _ = ch; }
            Ok(Some(ClientEvent::Disconnected(r))) => { println!("disconnected: {r:?}"); left = true; break; }
            Ok(Some(ClientEvent::Malformed(t))) => println!("malformed packet type {t}"),
            Ok(None) => {}
            Err(e) => { println!("error {e}"); break; }
        }
    }
    println!("other packets by type: {counts:?}");
    if !left {
        c.disconnect();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(2) {
            if let Ok(Some(ClientEvent::Disconnected(_))) = c.poll(Duration::from_millis(50)) { println!("left cleanly"); break; }
        }
    }
}

/// "1.2.3.4", "1.2.3.4:7438", "::1", "[::1]:7438", "host", "host:7438".
fn resolve(s: &str) -> Option<std::net::SocketAddr> {
    if let Ok(a) = s.parse() { return Some(a); }
    if let Ok(ip) = s.parse::<std::net::IpAddr>() { return Some((ip, resnet::DEFAULT_PORT).into()); }
    let t = if s.contains(':') { s.to_string() } else { format!("{s}:{}", resnet::DEFAULT_PORT) };
    t.to_socket_addrs().ok()?.next()
}
