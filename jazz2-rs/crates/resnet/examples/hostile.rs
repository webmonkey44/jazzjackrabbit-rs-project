//! hostile HOST:PORT — sends malformed handshakes to a Resurrection server and prints how each ends.
//! The server must kick each one with the expected reason and keep running.
use enet::{Delivery, Event, Host};
use resnet::codec::Writer;
use resnet::packets::Reason;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

fn attempt(addr: SocketAddr, label: &str, connect_data: u32, auth: Option<Vec<u8>>) -> String {
    let mut h = Host::bind_addrs(Some(SocketAddr::from(([0, 0, 0, 0], 0))), None, 1, 2).unwrap();
    let p = h.connect(addr, 2, connect_data).unwrap();
    let end = Instant::now() + Duration::from_secs(4);
    let mut out = format!("{label}: no answer");
    while Instant::now() < end {
        match h.service(Duration::from_millis(50)).unwrap() {
            Some(Event::Connect { .. }) => {
                out = format!("{label}: connected, then nothing");
                if let Some(a) = &auth {
                    let mut v = vec![resnet::packets::client::AUTH];
                    v.extend_from_slice(a);
                    h.send(p, 0, &v, Delivery::Reliable).unwrap();
                }
            }
            Some(Event::Disconnect { data, .. }) => return format!("{label}: kicked {:?}", Reason::from_u32(data)),
            Some(Event::Receive { data, .. }) => {
                out = format!("{label}: got packet type {}", data.first().copied().unwrap_or(0));
                if data.first() == Some(&resnet::packets::server::AUTH_RESPONSE) {
                    h.disconnect(p, 1);
                    h.flush();
                    return format!("{label}: authenticated");
                }
            }
            Some(Event::Timeout { .. }) => return format!("{label}: timeout"),
            None => {}
        }
    }
    out
}

fn auth(f: impl Fn(&mut Writer)) -> Option<Vec<u8>> {
    let mut w = Writer::new();
    f(&mut w);
    Some(w.buf)
}

fn main() {
    let addr: SocketAddr = std::env::args().nth(1).expect("HOST:PORT").parse().expect("address");
    let v = resnet::parse_version(resnet::PROTOCOL_VERSION);
    let head = move |w: &mut Writer| { w.bytes(resnet::GAME_ID).var_u64(v).bytes(&[1; 16]); };
    let ok = 0xDEA0_0000 | resnet::MULTIPLAYER_PROTOCOL;
    for r in [
        attempt(addr, "wrong connect magic", 0x1234_5678, None),
        attempt(addr, "newer protocol", 0xDEA0_0000 | 0xFFFFF, None),
        attempt(addr, "wrong version", ok, auth(|w| { w.bytes(resnet::GAME_ID).var_u64(1).bytes(&[1; 16]).var_u32(0).str_u8(b"x").str_u8(b"").var_u64(0).u32(0); })),
        attempt(addr, "3.8.1 client (below the range)", ok, auth(|w| { w.bytes(resnet::GAME_ID).var_u64(resnet::parse_version("3.8.1")).bytes(&[1; 16]).var_u32(0).str_u8(b"x").str_u8(b"").var_u64(0).u32(0); })),
        attempt(addr, "3.9.1 client (above the range)", ok, auth(|w| { w.bytes(resnet::GAME_ID).var_u64(resnet::parse_version("3.9.1")).bytes(&[1; 16]).var_u32(0).str_u8(b"x").str_u8(b"").var_u64(0).u32(0); })),
        attempt(addr, "4 GB password", ok, auth(|w| { head(w); w.var_u32(u32::MAX); })),
        attempt(addr, "password longer than packet", ok, auth(|w| { head(w); w.var_u32(200).bytes(b"ab"); })),
        attempt(addr, "endless varint", ok, auth(|w| { head(w); w.bytes(&[0xFF; 40]); })),
        attempt(addr, "name cut short", ok, auth(|w| { head(w); w.var_u32(0).u8(20).bytes(b"abc"); })),
        attempt(addr, "name with newline", ok, auth(|w| { head(w); w.var_u32(0).str_u8(b"a\nb").str_u8(b"").var_u64(0).u32(0); })),
        attempt(addr, "name with \\f", ok, auth(|w| { head(w); w.var_u32(0).str_u8(b"\x0c[c:red]adm").str_u8(b"").var_u64(0).u32(0); })),
        attempt(addr, "empty name", ok, auth(|w| { head(w); w.var_u32(0).u8(0); })),
        attempt(addr, "device id cut short", ok, auth(|w| { head(w); w.var_u32(0).str_u8(b"ok").u8(50).bytes(b"d"); })),
        attempt(addr, "valid", ok, auth(|w| { head(w); w.var_u32(0).str_u8(b"valid").str_u8(b"").var_u64(0).u32(0); })),
    ] {
        println!("{r}");
    }
}
