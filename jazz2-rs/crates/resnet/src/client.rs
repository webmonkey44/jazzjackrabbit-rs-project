//! Client side of the handshake: connect (data `0xDEA00000 | protocol`), send Auth, answer ValidateAssets,
//! report AuthResponse / LoadLevel and pass every other packet through.

use crate::codec::{Reader, Writer};
use crate::packets::{self, client as cp, server as sp, AssetState, Auth, AuthResponse, LoadLevel, Reason};
use enet::{Delivery, Event, Host};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

#[derive(Debug)]
pub enum ClientEvent {
    Connected,
    Authenticated(AuthResponse),
    LoadLevel(LoadLevel),
    /// Any other packet: (channel, type, payload).
    Packet(u8, u8, Vec<u8>),
    Disconnected(Reason),
    /// The server sent something that does not parse; the client disconnects.
    Malformed(u8),
}

pub struct Client {
    pub host: Host,
    peer: usize,
    pub auth: Auth,
    /// Answers the server's asset list; the default reports every asset as missing.
    pub asset_check: Box<dyn FnMut(&packets::AssetRef) -> (i64, u32)>,
}

impl Client {
    pub fn connect(server: SocketAddr, name: &str, password: &str, uuid: [u8; 16]) -> io::Result<Client> {
        let mut host = Host::bind_addrs(
            if server.is_ipv4() { Some(SocketAddr::from(([0, 0, 0, 0], 0))) } else { None },
            if server.is_ipv6() { Some(SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0))) } else { None },
            1,
            crate::CHANNEL_COUNT,
        )?;
        let peer = host.connect(server, crate::CHANNEL_COUNT, 0xDEA0_0000 | (crate::MULTIPLAYER_PROTOCOL & 0xFFFFF))?;
        let auth = Auth {
            protocol_version: crate::parse_version(crate::PROTOCOL_VERSION),
            uuid,
            password: password.as_bytes().to_vec(),
            name: name.as_bytes()[..name.len().min(crate::MAX_PLAYER_NAME)].to_vec(),
            device_id: Vec::new(),
            user_id: 0,
            fur_color: 0,
        };
        Ok(Client { host, peer, auth, asset_check: Box::new(|_| (0, 0)) })
    }

    pub fn send(&mut self, channel: u8, ty: u8, payload: &[u8], delivery: Delivery) -> io::Result<()> {
        let mut v = Vec::with_capacity(payload.len() + 1);
        v.push(ty);
        v.extend_from_slice(payload);
        self.host.send(self.peer, channel, &v, delivery)
    }

    pub fn disconnect(&mut self) {
        self.host.disconnect(self.peer, Reason::Disconnected as u32);
    }
}

impl Drop for Client {
    /// A client dropped while still connected tells the server at once (enet_peer_disconnect_now), so the server
    /// doesn't keep its player until the connection times out (the JJ2 bridge drops one when a JJ2 player leaves)
    fn drop(&mut self) {
        // a disconnect() just before is still queued: send it; disconnect_now() covers a client never told to go
        self.host.flush();
        self.host.disconnect_now(self.peer, Reason::Disconnected as u32);
    }
}

impl Client {

    pub fn poll(&mut self, timeout: Duration) -> io::Result<Option<ClientEvent>> {
        let ev = match self.host.service(timeout)? {
            Some(e) => e,
            None => return Ok(None),
        };
        Ok(Some(match ev {
            Event::Connect { .. } => {
                let mut w = Writer::new();
                self.auth.write(&mut w);
                self.send(crate::CHANNEL_MAIN, cp::AUTH, &w.buf, Delivery::Reliable)?;
                ClientEvent::Connected
            }
            Event::Disconnect { data, .. } => ClientEvent::Disconnected(Reason::from_u32(data)),
            Event::Timeout { .. } => ClientEvent::Disconnected(Reason::ConnectionTimedOut),
            Event::Receive { channel, data, .. } => {
                if data.is_empty() {
                    return Ok(None);
                }
                let ty = data[0];
                let mut r = Reader::new(&data[1..]);
                let bad = |c: &mut Client| {
                    c.host.disconnect(c.peer, Reason::ProtocolViolation as u32);
                    ClientEvent::Malformed(ty)
                };
                match ty {
                    sp::AUTH_RESPONSE => match AuthResponse::read(&mut r) {
                        // 3.9.0: the client, too, refuses a server whose range leaves it out (or that has none)
                        Ok(a) if !crate::accepted_by(a.version_range) => {
                            self.host.disconnect(self.peer, Reason::IncompatibleVersion as u32);
                            ClientEvent::Disconnected(Reason::IncompatibleVersion)
                        }
                        Ok(a) => ClientEvent::Authenticated(a),
                        Err(_) => bad(self),
                    },
                    sp::LOAD_LEVEL => match LoadLevel::read(&mut r) {
                        Ok(l) => ClientEvent::LoadLevel(l),
                        Err(_) => bad(self),
                    },
                    sp::VALIDATE_ASSETS => match packets::read_validate_assets(&mut r) {
                        Ok(list) => {
                            let states: Vec<AssetState> = list
                                .into_iter()
                                .map(|a| {
                                    let (size, crc32) = (self.asset_check)(&a);
                                    AssetState { asset: a, size, crc32 }
                                })
                                .collect();
                            let mut w = Writer::new();
                            packets::write_validate_assets_response(&mut w, &states);
                            self.send(crate::CHANNEL_MAIN, cp::VALIDATE_ASSETS_RESPONSE, &w.buf, Delivery::Reliable)?;
                            ClientEvent::Packet(channel, ty, data[1..].to_vec())
                        }
                        Err(_) => bad(self),
                    },
                    _ => ClientEvent::Packet(channel, ty, data[1..].to_vec()),
                }
            }
        }))
    }
}
