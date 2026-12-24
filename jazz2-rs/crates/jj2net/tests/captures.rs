//! Real packets from the original games (fixtures/set1.txt) must decode and encode back byte for byte, and
//! every plain 1.24 packet must decode to a known layout (not `Raw`).

use jj2net::{tcp, udp, Dialect};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

struct Line {
    pair: String,
    dir: String,
    proto: String,
    bytes: Vec<u8>,
}

fn lines() -> Vec<Line> {
    include_str!("fixtures/set1.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            Line { pair: w[0].into(), dir: w[1].into(), proto: w[2].into(), bytes: unhex(w[3]) }
        })
        .collect()
}

fn dialect(pair: &str) -> Dialect {
    if pair == "plus-plus" {
        Dialect::Plus
    } else {
        Dialect::Plain
    }
}

/// Ids only JJ2+ sends (ignored by 1.24): they stay raw on purpose.
fn plus_only(proto: &str, id: u8) -> bool {
    match proto {
        "tcp" => id == tcp::id::PLUS_HELLO || id >= 0x40,
        _ => id == udp::id::PLUS_PING,
    }
}

#[test]
fn round_trip_every_captured_packet() {
    let mut n = 0;
    for l in lines() {
        if l.proto == "tcp" {
            let mut f = tcp::Framer::new();
            f.push(&l.bytes);
            let frame = f.next().unwrap().expect("one whole frame");
            assert_eq!(f.pending(), 0, "{} {}", l.pair, l.dir);
            let p = tcp::Packet::decode(&frame);
            assert_eq!(p.to_frame(frame.long).encode(), l.bytes, "{} {} {:?}", l.pair, l.dir, p);
        } else {
            let (id, body) = udp::open(&l.bytes).expect("checksum");
            let p = udp::Packet::decode(id, body, dialect(&l.pair));
            assert_eq!(p.encode(), l.bytes, "{} {} {:?}", l.pair, l.dir, p);
        }
        n += 1;
    }
    assert!(n > 100, "fixture has {n} packets");
}

#[test]
fn plain_packets_all_have_known_layouts() {
    for l in lines() {
        // plain both ways, and the plain side of the mixed pairs
        let plain = l.pair == "v124-v124"
            || (l.pair == "plus-v124" && l.dir == "c2s")
            || (l.pair == "v124-plus" && l.dir == "s2c");
        if !plain {
            continue;
        }
        if l.proto == "tcp" {
            let mut f = tcp::Framer::new();
            f.push(&l.bytes);
            let frame = f.next().unwrap().unwrap();
            let p = tcp::Packet::decode(&frame);
            assert!(!matches!(p, tcp::Packet::Raw { .. }), "{} {} raw tcp {:02x}", l.pair, l.dir, frame.id);
        } else {
            let (id, body) = udp::open(&l.bytes).unwrap();
            let p = udp::Packet::decode(id, body, Dialect::Plain);
            assert!(!matches!(p, udp::Packet::Raw { .. }), "{} {} raw udp {:02x} {:02x?}", l.pair, l.dir, id, body);
        }
    }
}

#[test]
fn plus_packets_decode_except_plus_only_ids() {
    // JJ2+ packets in a JJ2+ <-> JJ2+ game, and what a JJ2+ server sends a plain client, decode with the
    // known layouts too; only the JJ2+-only ids (and the JJ2+ player records in 0x0E/0x12) stay raw.
    let mut raw = Vec::new();
    for l in lines() {
        let d = dialect(&l.pair);
        if l.proto == "tcp" {
            let mut f = tcp::Framer::new();
            f.push(&l.bytes);
            let frame = f.next().unwrap().unwrap();
            if let tcp::Packet::Raw { id, .. } = tcp::Packet::decode(&frame) {
                if !plus_only("tcp", id) {
                    raw.push(format!("{} {} tcp {:02x}", l.pair, l.dir, id));
                }
            }
        } else {
            let (id, body) = udp::open(&l.bytes).unwrap();
            if let udp::Packet::Raw { .. } = udp::Packet::decode(id, body, d) {
                if !plus_only("udp", id) {
                    raw.push(format!("{} {} udp {:02x}", l.pair, l.dir, id));
                }
            }
        }
    }
    raw.sort();
    raw.dedup();
    // known JJ2+ variants (PROTOCOL.md "JJ2+ <-> JJ2+"): 0x0E joining details and 0x12 player list records,
    // and client events with JJ2+ event types above 0x20 (sizes not known yet)
    let expected = ["plus-plus c2s tcp 0e", "plus-plus c2s udp 08", "plus-plus s2c tcp 12"];
    assert_eq!(raw, expected);
}

#[test]
fn shot_event_from_capture() {
    // v124-plus: the JJ2+ client's shot on the plain server: player 1 bullet 1, blaster right, at (1354, 2714)
    let shots: Vec<udp::Event> = lines()
        .into_iter()
        .filter(|l| l.pair == "v124-plus" && l.proto == "udp" && l.bytes[2] == 8)
        .flat_map(|l| {
            let (id, body) = udp::open(&l.bytes).unwrap();
            let udp::Packet::Events { events, .. } = udp::Packet::decode(id, body, Dialect::Plain) else { panic!() };
            events
        })
        .filter(|e| e.kind == 7)
        .collect();
    let e = &shots[0];
    assert_eq!(e.kind, 7);
    let netid = u16::from_le_bytes([e.data[0], e.data[1]]);
    assert_eq!(netid >> 10, 1);
    assert_eq!(e.data[2] & 0x20, 0x20);
}
