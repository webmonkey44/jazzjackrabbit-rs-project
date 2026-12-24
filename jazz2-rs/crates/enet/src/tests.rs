use super::*;
use std::net::{IpAddr, Ipv6Addr};

fn pump(a: &mut Host, b: &mut Host, want: impl Fn(&Event) -> bool, ms: u64) -> (Vec<Event>, Vec<Event>) {
    let (mut ea, mut eb) = (Vec::new(), Vec::new());
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if let Some(e) = a.service(Duration::ZERO).unwrap() {
            ea.push(e);
        }
        if let Some(e) = b.service(Duration::ZERO).unwrap() {
            eb.push(e);
        }
        if ea.iter().chain(eb.iter()).any(&want) {
            // drain a little more so acknowledgements go out
            for _ in 0..20 {
                if let Some(e) = a.service(Duration::from_millis(1)).unwrap() {
                    ea.push(e);
                }
                if let Some(e) = b.service(Duration::from_millis(1)).unwrap() {
                    eb.push(e);
                }
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    (ea, eb)
}

fn pair(ip: IpAddr) -> (Host, Host, usize, usize) {
    let mut server = Host::bind(0, 8, 4).unwrap();
    let port = server.local_port();
    let mut client = Host::bind(0, 1, 4).unwrap();
    let c = client.connect(SocketAddr::new(ip, port), 4, 0x1234_5678).unwrap();
    let (mut es, mut ec) = pump(&mut server, &mut client, |e| matches!(e, Event::Connect { .. }), 2000);
    let (es2, ec2) = pump(&mut server, &mut client, |e| matches!(e, Event::Connect { .. }), 500);
    es.extend(es2);
    ec.extend(ec2.iter().cloned());
    let s = es.iter().find_map(|e| if let Event::Connect { peer, data } = e { assert_eq!(*data, 0x1234_5678); Some(*peer) } else { None }).expect("server connect");
    assert!(ec.iter().chain(ec2.iter()).any(|e| matches!(e, Event::Connect { .. })), "client connect");
    (server, client, s, c)
}

fn run_all(ip: IpAddr) {
    let (mut server, mut client, s, c) = pair(ip);
    assert_eq!(client.peer_state(c), PeerState::Connected);
    assert_eq!(server.peer_state(s), PeerState::Connected);

    // reliable in order, both ways
    for n in 0..50u8 {
        client.send(c, 1, &[n; 10], Delivery::Reliable).unwrap();
    }
    server.send(s, 0, b"hello client", Delivery::Reliable).unwrap();
    let mut got = Vec::new();
    let mut client_got = false;
    let end = Instant::now() + Duration::from_secs(3);
    while (got.len() < 50 || !client_got) && Instant::now() < end {
        while let Some(e) = server.service(Duration::ZERO).unwrap() {
            if let Event::Receive { channel: 1, data, .. } = e {
                got.push(data[0]);
            }
        }
        while let Some(e) = client.service(Duration::ZERO).unwrap() {
            if let Event::Receive { channel: 0, data, .. } = e {
                assert_eq!(data, b"hello client");
                client_got = true;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(got, (0..50).collect::<Vec<u8>>());
    assert!(client_got);

    // a big reliable packet goes in fragments
    let big: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    client.send(c, 2, &big, Delivery::Reliable).unwrap();
    // and a big unreliable-fragmented one
    let big2: Vec<u8> = (0..5000u32).map(|i| (i % 13) as u8).collect();
    client.send(c, 3, &big2, Delivery::UnreliableFragmented).unwrap();
    client.send(c, 3, b"unrel", Delivery::Unreliable).unwrap();
    client.send(c, 3, b"unseq", Delivery::Unsequenced).unwrap();
    let mut seen = (false, false, false, false);
    let end = Instant::now() + Duration::from_secs(5);
    while !(seen.0 && seen.1 && seen.2 && seen.3) && Instant::now() < end {
        while let Some(e) = server.service(Duration::ZERO).unwrap() {
            if let Event::Receive { channel, data, .. } = e {
                match (channel, data.len()) {
                    (2, _) => {
                        assert_eq!(data, big);
                        seen.0 = true
                    }
                    (3, 5000) => {
                        assert_eq!(data, big2);
                        seen.1 = true
                    }
                    (3, _) if data == b"unrel" => seen.2 = true,
                    (3, _) if data == b"unseq" => seen.3 = true,
                    _ => panic!("unexpected {channel} {}", data.len()),
                }
            }
        }
        let _ = client.service(Duration::ZERO).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(seen, (true, true, true, true));

    // graceful disconnect reaches both sides
    client.disconnect(c, 7);
    let (es, ec) = pump(&mut server, &mut client, |e| matches!(e, Event::Disconnect { .. }), 3000);
    let (es2, ec2) = pump(&mut server, &mut client, |e| matches!(e, Event::Disconnect { .. }), 300);
    assert!(es.iter().chain(es2.iter()).any(|e| *e == Event::Disconnect { peer: s, data: 7 }), "{es:?} {es2:?}");
    assert!(ec.iter().chain(ec2.iter()).any(|e| matches!(e, Event::Disconnect { .. })));
    assert_eq!(server.peer_state(s), PeerState::Disconnected);
}

#[test]
fn ipv4_loopback() {
    run_all(IpAddr::V4(Ipv4Addr::LOCALHOST));
}

#[test]
fn ipv6_loopback() {
    if UdpSocket::bind("[::1]:0").is_err() {
        eprintln!("no IPv6 here, skipped");
        return;
    }
    run_all(IpAddr::V6(Ipv6Addr::LOCALHOST));
}

#[test]
fn timeout_when_peer_vanishes() {
    let (mut server, mut client, s, c) = pair(IpAddr::V4(Ipv4Addr::LOCALHOST));
    server.set_peer_timeout(s, 4, 300, 600);
    drop(client.send(c, 0, b"x", Delivery::Reliable));
    drop(client);
    server.send(s, 0, b"anyone?", Delivery::Reliable).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    let mut timed_out = false;
    while Instant::now() < end && !timed_out {
        if let Some(Event::Timeout { peer }) = server.service(Duration::from_millis(5)).unwrap() {
            assert_eq!(peer, s);
            timed_out = true;
        }
    }
    assert!(timed_out);
}

#[test]
fn garbage_is_ignored() {
    let mut server = Host::bind(0, 4, 2).unwrap();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, server.local_port()));
    let junk = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut x: u32 = 0x9E37_79B9;
    for len in 0..600usize {
        let mut b = vec![0u8; len % 300];
        for v in b.iter_mut() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *v = x as u8;
        }
        // half of them look like a connect to peer 0xFFF
        if len % 2 == 0 && b.len() >= 2 {
            b[0] = 0x0F;
            b[1] = 0xFF;
        }
        junk.send_to(&b, addr).unwrap();
    }
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        let _ = server.service(Duration::from_millis(5)).unwrap();
    }
}

/// A raw client that does the handshake by hand, proves the connection works, then sends thousands of
/// well-framed but hostile commands from the connected address (fragments with huge counts and offsets,
/// sequence jumps, bogus channels, lengths past the datagram). The server must neither panic nor hold on to
/// more than `max_waiting_data`, and must still serve a normal client afterwards.
#[test]
fn hostile_connected_peer() {
    let mut server = Host::bind(0, 4, 2).unwrap();
    server.max_waiting_data = 256 * 1024;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, server.local_port()));
    let pump = |server: &mut Host, ms: u64| -> Vec<Event> {
        let mut v = Vec::new();
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if let Some(e) = server.service(Duration::from_millis(2)).unwrap() {
                v.push(e);
            }
        }
        v
    };
    let mut events = Vec::new();
    let mut raw = crate::rawpeer::RawPeer::connect(addr, 7, 2, || {
        if let Some(e) = server.service(Duration::from_millis(1)).unwrap() {
            events.push(e);
        }
    })
    .unwrap();
    events.extend(pump(&mut server, 100));
    assert!(events.iter().any(|e| matches!(e, Event::Connect { data: 7, .. })));
    raw.send_reliable(1, b"abc").unwrap();
    assert!(pump(&mut server, 100).iter().any(|e| matches!(e, Event::Receive { data, .. } if data == b"abc")));
    for i in 0..6000u32 {
        let d = raw.hostile(i);
        raw.sock.send_to(&d, addr).unwrap();
        if i % 200 == 0 {
            pump(&mut server, 5);
            raw.drain();
        }
    }
    pump(&mut server, 200);
    // a normal client still gets in and talks
    let mut client = Host::bind_addrs(Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))), None, 1, 2).unwrap();
    let cp = client.connect(addr, 2, 99).unwrap();
    let mut joined = false;
    let mut got = false;
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end && !got {
        if let Some(Event::Connect { .. }) = client.service(Duration::from_millis(2)).unwrap() {
            client.send(cp, 0, b"still alive", Delivery::Reliable).unwrap();
        }
        match server.service(Duration::from_millis(2)).unwrap() {
            Some(Event::Connect { data: 99, .. }) => joined = true,
            Some(Event::Receive { data, .. }) if data == b"still alive" => got = true,
            _ => {}
        }
    }
    assert!(joined && got, "server stopped serving after hostile input");
}
