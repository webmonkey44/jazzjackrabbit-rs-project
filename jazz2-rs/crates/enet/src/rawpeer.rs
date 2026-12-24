//! A raw ENet client for robustness tests: it does the handshake by hand and then sends well-framed but
//! hostile commands from the connected address. Used by the tests and by `examples/rawfuzz.rs` (which aims
//! it at other ENet servers, such as the C++ tree's).

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const SIZES: [usize; 13] = [0, 8, 48, 44, 8, 4, 6, 8, 24, 8, 12, 16, 24];

pub struct RawPeer {
    pub sock: UdpSocket,
    pub server: SocketAddr,
    /// Protocol header (server's peer id + session) for everything after the handshake.
    pub header: [u8; 2],
    rng: u32,
}

impl RawPeer {
    /// Connects with `data`; `between` is called while waiting (to run an in-process server).
    pub fn connect(server: SocketAddr, data: u32, channels: u32, mut between: impl FnMut()) -> io::Result<RawPeer> {
        let sock = UdpSocket::bind(if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        sock.set_nonblocking(true)?;
        let mut c = vec![0x0F, 0xFF, 0x82, 0xFF, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xFF];
        for v in [1400u32, 32768, channels, 0, 0, 5000, 2, 2, 0x1234_5678, data] {
            c.extend_from_slice(&v.to_be_bytes());
        }
        sock.send_to(&c, server)?;
        let mut buf = [0u8; 2048];
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            between();
            let Ok((n, _)) = sock.recv_from(&mut buf) else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            let mut off = if buf[0] & 0x80 != 0 { 4 } else { 2 };
            while off + 4 <= n {
                let cmd = (buf[off] & 0x0F) as usize;
                if cmd == 3 && off + 8 <= n {
                    let peer = u16::from_be_bytes([buf[off + 4], buf[off + 5]]) & 0x0FFF;
                    let session = (buf[off + 6] as u16) & 3;
                    let header = (peer | (session << 12)).to_be_bytes();
                    let sent = if buf[0] & 0x80 != 0 { [buf[2], buf[3]] } else { [0, 0] };
                    let mut a = header.to_vec();
                    a.extend_from_slice(&[0x01, 0xFF, 0, 0, buf[off + 2], buf[off + 3], sent[0], sent[1]]);
                    sock.send_to(&a, server)?;
                    return Ok(RawPeer { sock, server, header, rng: 0x1357_9BDF });
                }
                off += SIZES.get(cmd).copied().unwrap_or(4).max(4);
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "no VERIFY_CONNECT"))
    }

    /// A reliable send on channel 0 with sequence number `seq`.
    pub fn send_reliable(&self, seq: u16, payload: &[u8]) -> io::Result<()> {
        let mut s = self.header.to_vec();
        s.extend_from_slice(&[0x86, 0x00]);
        s.extend_from_slice(&seq.to_be_bytes());
        s.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        s.extend_from_slice(payload);
        self.sock.send_to(&s, self.server).map(|_| ())
    }

    fn rnd(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    /// One hostile datagram (never a DISCONNECT, which would just end the session).
    pub fn hostile(&mut self, i: u32) -> Vec<u8> {
        let mut d = self.header.to_vec();
        let mut cmd = (self.rnd() % 13) as u8;
        if cmd == 4 {
            cmd = 8;
        }
        let flags = [0x80u8, 0x40, 0x00][(self.rnd() % 3) as usize];
        let channel = if self.rnd() % 4 == 0 { (self.rnd() % 256) as u8 } else { (self.rnd() % 2) as u8 };
        let seq = if self.rnd() % 3 == 0 { self.rnd() as u16 } else { (i % 300) as u16 + 2 };
        d.extend_from_slice(&[cmd | flags, channel]);
        d.extend_from_slice(&seq.to_be_bytes());
        if cmd == 8 || cmd == 12 {
            let start = (self.rnd() % 4) as u16;
            d.extend_from_slice(&start.to_be_bytes());
            let len = (self.rnd() % 1200) as u16;
            d.extend_from_slice(&len.to_be_bytes());
            let count = if self.rnd() % 2 == 0 { self.rnd() } else { self.rnd() % 64 + 1 };
            d.extend_from_slice(&count.to_be_bytes());
            let number = self.rnd() % count.max(1);
            d.extend_from_slice(&number.to_be_bytes());
            let total = if self.rnd() % 2 == 0 { self.rnd() } else { self.rnd() % 200_000 };
            d.extend_from_slice(&total.to_be_bytes());
            let offset = self.rnd() % total.max(1).saturating_add(5000);
            d.extend_from_slice(&offset.to_be_bytes());
            let cap = if self.rnd() % 2 == 0 { 1200 } else { self.rnd() as usize % 1200 };
            let real = (len as usize).min(cap);
            for _ in 0..real {
                let b = self.rnd() as u8;
                d.push(b);
            }
        } else {
            let n = (self.rnd() % 40) as usize;
            for _ in 0..n {
                let b = self.rnd() as u8;
                d.push(b);
            }
        }
        d
    }

    pub fn drain(&self) {
        let mut buf = [0u8; 2048];
        while self.sock.recv_from(&mut buf).is_ok() {}
    }
}
