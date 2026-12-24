//! jj2server LEVEL.j2l TILESET.j2t [--port P] [--name NAME] [--mode battle|ctf|treasure|race|coop]
//!           [--password PW] [--max-score N] [--v4-only] [--no-upnp] [--list [HOST,...]]
//! A plain-protocol JJ2 server (1.24 and JJ2+ clients) without a game on top: lobby, join, chat, positions and
//! event relay. A test tool for jj2net::server until the game hosts on it.
use jj2net::server::{Server, ServerConfig, ServerEvent};
use jj2net::GameMode;
use std::time::Duration;

/// The CRC JJ2 compares: the header field at 0xE2 of .j2l and .j2t files.
fn header_crc(path: &str) -> u32 {
    let d = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    if d.len() < 0xE6 {
        panic!("{path}: too short");
    }
    u32::from_le_bytes([d[0xE2], d[0xE3], d[0xE4], d[0xE5]])
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: jj2server LEVEL.j2l TILESET.j2t [--port P] [--name NAME] [--mode M] [--password PW] [--max-score N] [--v4-only] [--no-upnp] [--list [HOST,...]]");
        std::process::exit(2);
    }
    let opt = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let mode = match opt("--mode").as_deref().unwrap_or("battle") {
        "coop" => GameMode::Coop,
        "race" => GameMode::Race,
        "treasure" => GameMode::Treasure,
        "ctf" => GameMode::Ctf,
        _ => GameMode::Battle,
    };
    let level = std::path::Path::new(&a[1]).file_name().unwrap().to_string_lossy().into_owned();
    let config = ServerConfig {
        name: opt("--name").unwrap_or_else(|| "Jazz2 Extended test".into()),
        level,
        level_crc: header_crc(&a[1]),
        tileset_crc: header_crc(&a[2]),
        mode,
        max_score: opt("--max-score").and_then(|s| s.parse().ok()).unwrap_or(10),
        password: opt("--password"),
        port: opt("--port").and_then(|s| s.parse().ok()).unwrap_or(jj2net::GAME_PORT),
        listen_v6: !a.iter().any(|x| x == "--v4-only"),
        ..Default::default()
    };
    println!("level {} crc {:08x} tileset crc {:08x}", config.level, config.level_crc, config.tileset_crc);
    let mut s = Server::bind(config).expect("bind");
    println!("listening on {}", s.local_port());
    if !a.iter().any(|x| x == "--no-upnp") {
        s.forward_ports();
    }
    // --list: register on the public JJ2 lists (the default mirrors, or the given comma-separated hosts)
    if let Some(i) = a.iter().position(|x| x == "--list") {
        let hosts = match a.get(i + 1).filter(|h| !h.starts_with("--")) {
            Some(h) => h.split(',').map(String::from).collect(),
            None => jj2net::listserver::DEFAULT_LISTS.iter().map(|h| h.to_string()).collect(),
        };
        s.list_publicly(hosts);
    }
    loop {
        match s.poll() {
            Some(ServerEvent::Joined { socket, players }) => {
                let names: Vec<String> = players.iter().map(|(i, p)| format!("{}#{i}", jj2net::client::latin1(&p.name))).collect();
                println!("joined: socket {socket} {names:?} udp {:?}", s.clients.get(&socket).and_then(|c| c.udp_addr));
            }
            Some(ServerEvent::Left { socket, reason, .. }) => println!("left: socket {socket} reason {reason}"),
            Some(ServerEvent::Chat { socket, text }) => println!("chat {socket}: {}", jj2net::client::latin1(&text)),
            Some(ServerEvent::Events { socket, events }) => {
                let kinds: Vec<String> = events.iter().map(|e| format!("{:02x}", e.kind)).collect();
                println!("events from {socket}: {}", kinds.join(" "));
            }
            Some(ServerEvent::Tcp { socket, packet }) => println!("tcp from {socket}: {packet:?}"),
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}
