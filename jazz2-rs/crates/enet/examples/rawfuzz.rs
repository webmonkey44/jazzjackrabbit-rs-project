//! rawfuzz HOST:PORT [CONNECT_DATA] [COUNT] — connects with a hand-made ENet handshake and sends COUNT hostile
//! but well-framed commands, then checks that a normal client can still connect. For testing other ENet
//! servers (e.g. the C++ tree's) against the same input as the Rust tests.
use enet::{rawpeer::RawPeer, Event, Host};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let addr: SocketAddr = a.get(1).expect("HOST:PORT").parse().expect("address");
    let data: u32 = a.get(2).and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()).unwrap_or(0xDEA0_0001);
    let count: u32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(20000);
    let mut raw = RawPeer::connect(addr, data, 2, || {}).expect("handshake");
    println!("raw handshake done, header {:02x?}", raw.header);
    // Optional hex payload sent reliably first, to prove the framing is accepted (e.g. a game login)
    if let Some(hex) = a.get(4) {
        let p: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
        raw.send_reliable(1, &p).unwrap();
        let mut buf = [0u8; 2048];
        let end = Instant::now() + Duration::from_secs(2);
        let mut answers = 0;
        while Instant::now() < end {
            if let Ok((n, _)) = raw.sock.recv_from(&mut buf) { if n > 8 { answers += 1; } } else { std::thread::sleep(Duration::from_millis(5)); }
        }
        println!("payload sent, {answers} answers with data");
    }
    let t = Instant::now();
    for i in 0..count {
        let d = raw.hostile(i);
        let _ = raw.sock.send_to(&d, addr);
        if i % 100 == 0 {
            raw.drain();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    println!("{count} hostile datagrams in {:?}", t.elapsed());
    std::thread::sleep(Duration::from_millis(500));
    let mut h = Host::bind_addrs(Some(SocketAddr::from(([0, 0, 0, 0], 0))), None, 1, 2).unwrap();
    h.connect(addr, 2, data).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        match h.service(Duration::from_millis(20)).unwrap() {
            Some(Event::Connect { .. }) => { println!("server still accepts clients"); return; }
            Some(e) => println!("{e:?}"),
            None => {}
        }
    }
    println!("server did NOT answer a normal client");
    std::process::exit(1);
}
