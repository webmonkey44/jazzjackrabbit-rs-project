//! resserver LEVEL.j2l NAME [PORT] [--evil] — a Resurrection (3.9.0 protocol) server for the handshake (give it
//! a converted level from Cache/Episodes and real clients load it): it
//! checks and streams the level, sends LoadLevel and logs what clients send next. A test tool for the Rust
//! port until the game itself runs on it. `--evil` instead sends hostile asset streams (path traversal, a
//! chunk without a Begin, an oversized announcement) to test that clients refuse them.
use resnet::codec::Writer;
use resnet::packets::{server as sp, LoadLevel};
use resnet::server::{asset_kind, RequiredAsset, Server, ServerConfig, ServerEvent};
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: resserver LEVEL.j2l NAME(e.g. unknown/battle1) [PORT] [--evil]");
        std::process::exit(2);
    }
    let evil = a.iter().any(|x| x == "--evil");
    let data = std::fs::read(&a[1]).expect("level file");
    // A converted (cache) level goes out in the 3.9.0 wire layout, which real clients load; anything else is
    // streamed as is (enough for handshake tests)
    let data = if resnet::level_wire::is_level(&data) { resnet::level_wire::to_wire(&data).expect("convertible level") } else { data };
    let port = a.get(3).and_then(|p| p.parse().ok()).unwrap_or(resnet::DEFAULT_PORT);
    let config = ServerConfig { port, server_id: *b"rust-test-srv!", ..Default::default() };
    let level = LoadLevel { flags: 0x08, level_state: 2, game_mode: 1, last_exit_type: 0, level_name: a[2].as_bytes().to_vec(), initial_health: -1, max_game_time_secs: 0, total_kills: 10, total_laps: 0, total_treasure: 0, allowed_player_types: 7 };
    let mut s = Server::bind(config, vec![RequiredAsset::new(asset_kind::LEVEL, &a[2], data)], level).expect("bind");
    println!("listening on {}", s.local_port());
    loop {
        match s.poll(Duration::from_millis(20)) {
            Ok(Some(ServerEvent::Joined { peer })) => {
                println!("joined: peer {peer} \"{}\" from {:?}", s.peers[&peer].name(), s.peers[&peer].addr);
                if evil {
                    let mut send = |w: Writer| { let _ = s.send(peer, 0, sp::STREAM_ASSET, &w.buf, enet::Delivery::Reliable); };
                    let mut w = Writer::new(); w.u8(2).var_i64(5).bytes(b"chunk"); send(w); // chunk with no Begin
                    for p in ["../../../evil_resnet_music", "/tmp/evil_resnet_abs", "a/../../../../evil_resnet_mid"] {
                        let mut w = Writer::new(); w.u8(1).u8(asset_kind::MUSIC).str_var(p.as_bytes()).var_i64(4); send(w);
                        let mut w = Writer::new(); w.u8(2).var_i64(4).bytes(b"EVIL"); send(w);
                        let mut w = Writer::new(); w.u8(3); send(w);
                    }
                    let mut w = Writer::new(); w.u8(1).u8(asset_kind::MUSIC).str_var(b"big_resnet").var_i64(1 << 40); send(w);
                    let mut w = Writer::new(); w.u8(1).u8(asset_kind::MUSIC).str_var(b"long_resnet").var_i64(4); send(w);
                    let mut w = Writer::new(); w.u8(2).var_i64(8).bytes(b"TOOLONG!"); send(w);
                    let mut w = Writer::new(); w.u8(2).var_i64(-100); send(w);
                    let mut w = Writer::new(); w.u8(3); send(w);
                    println!("evil streams sent");
                }
            }
            Ok(Some(ServerEvent::LevelSent { peer })) => println!("level sent to {peer}"),
            Ok(Some(ServerEvent::Left { peer, reason })) => println!("left: {peer} {reason:?}"),
            Ok(Some(ServerEvent::Packet { peer, channel, ty, data })) => println!("packet from {peer}: channel {channel} type {ty} ({} bytes)", data.len()),
            Ok(None) => {}
            Err(e) => { eprintln!("error {e}"); break; }
        }
    }
}
