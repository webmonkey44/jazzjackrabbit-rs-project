//! Interop peer, the counterpart of a C++ program built from the tree's enet.h:
//!     interop server PORT          echo every packet back with its delivery
//!     interop client HOST PORT     send the script (50 reliable in order, 100 KB fragmented, unsequenced), check echoes
use enet::{Delivery, Event, Host};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("server") => server(a[2].parse().unwrap()),
        Some("client") => std::process::exit(client(&a[2], a[3].parse().unwrap())),
        _ => eprintln!("interop server PORT | interop client HOST PORT"),
    }
}

fn server(port: u16) {
    let mut h = Host::bind(port, 8, 4).expect("bind");
    println!("server ready {port}");
    loop {
        match h.service(Duration::from_millis(50)).unwrap() {
            Some(Event::Connect { peer, data }) => println!("connect peer {peer} data={data:08x} from {:?}", h.peer_address(peer)),
            Some(Event::Receive { peer, channel, data }) => {
                let d = match channel {
                    3 => Delivery::Unsequenced,
                    _ => Delivery::Reliable,
                };
                h.send(peer, channel, &data, d).unwrap();
            }
            Some(Event::Disconnect { data, .. }) => {
                println!("disconnect data={data}");
                // let the acknowledgement go out
                let end = Instant::now() + Duration::from_millis(200);
                while Instant::now() < end {
                    let _ = h.service(Duration::from_millis(5));
                }
                return;
            }
            Some(Event::Timeout { .. }) => {
                println!("timeout");
                return;
            }
            None => {}
        }
    }
}

fn client(host: &str, port: u16) -> i32 {
    let addr = (host, port).to_socket_addrs().unwrap().next().unwrap();
    let mut h = Host::bind(0, 1, 4).unwrap();
    let p = h.connect(addr, 4, 0x1234_5678).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    let mut connected = false;
    while !connected && Instant::now() < end {
        if let Some(Event::Connect { .. }) = h.service(Duration::from_millis(10)).unwrap() {
            connected = true;
        }
    }
    if !connected {
        println!("FAIL connect");
        return 1;
    }
    let big: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    for n in 0..50u8 {
        h.send(p, 1, &[n; 10], Delivery::Reliable).unwrap();
    }
    h.send(p, 2, &big, Delivery::Reliable).unwrap();
    h.send(p, 3, b"unseq", Delivery::Unsequenced).unwrap();
    let (mut order, mut big_ok, mut unseq) = (0u8, false, false);
    let end = Instant::now() + Duration::from_secs(5);
    while !(order == 50 && big_ok && unseq) && Instant::now() < end {
        if let Some(Event::Receive { channel, data, .. }) = h.service(Duration::from_millis(5)).unwrap() {
            match channel {
                1 if data[0] == order => order += 1,
                1 => println!("FAIL order {order} got {}", data[0]),
                2 => big_ok = data == big,
                3 => unseq = true,
                _ => {}
            }
        }
    }
    println!("echo: order {order}/50 big {} unseq {}", if big_ok { "ok" } else { "FAIL" }, if unseq { "ok" } else { "missing" });
    h.disconnect(p, 7);
    let end = Instant::now() + Duration::from_secs(3);
    let mut gone = false;
    while !gone && Instant::now() < end {
        if let Some(Event::Disconnect { .. }) = h.service(Duration::from_millis(5)).unwrap() {
            gone = true;
        }
    }
    println!("disconnect {}", if gone { "ok" } else { "FAIL" });
    if order == 50 && big_ok && gone { 0 } else { 1 }
}
