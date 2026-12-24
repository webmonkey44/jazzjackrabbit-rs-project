//! Server side of the handshake, wire-compatible with the C++ server: connect check, Auth, AuthResponse,
//! asset validation and streaming, LoadLevel. The game itself sits on top (packets after LoadLevel come out
//! as `ServerEvent::Packet`).
//!
//! Hardening beyond the C++ (none of it changes what a well-behaved client sees): peers per IP address are
//! limited, a peer must authenticate within `auth_timeout`, packets are capped in size and rate, every
//! length read is capped, and a peer that sends anything malformed is kicked with `ProtocolViolation`.

use crate::codec::{crc32, Reader, Writer};
use crate::packets::{self, client as cp, server as sp, AssetRef, Auth, AuthResponse, LoadLevel, Reason};
use enet::{Delivery, Event, Host};
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct RequiredAsset {
    pub kind: u8,
    /// Path as clients name it (forward slashes, no extension for levels and tile sets).
    pub path: Vec<u8>,
    pub data: Arc<Vec<u8>>,
    pub crc32: u32,
}

impl RequiredAsset {
    pub fn new(kind: u8, path: &str, data: Vec<u8>) -> RequiredAsset {
        RequiredAsset { kind, path: path.as_bytes().to_vec(), crc32: crc32(&data), data: Arc::new(data) }
    }
}

pub mod asset_kind {
    pub const LEVEL: u8 = 1;
    pub const TILE_SET: u8 = 2;
    pub const MUSIC: u8 = 3;
    pub const SCRIPT: u8 = 4;
}

/// An IPv4 address mapped into IPv6 as the plain IPv4 one (ban lists name those)
pub fn canonical_ip(a: std::net::IpAddr) -> std::net::IpAddr {
    match a {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map(std::net::IpAddr::V4).unwrap_or(a),
        v4 => v4,
    }
}

#[derive(Clone)]
pub struct ServerConfig {
    pub max_players: usize,
    pub password: Vec<u8>,
    pub banned: HashSet<[u8; 16]>,
    /// `BannedIPAddresses`: refused as they connect
    pub banned_ips: HashSet<std::net::IpAddr>,
    pub whitelist: HashSet<[u8; 16]>,
    pub admins: HashSet<[u8; 16]>,
    pub allow_asset_streaming: bool,
    /// The 14 bytes before the port in AuthResponse.
    pub server_id: [u8; 14],
    pub port: u16,
    pub peers_per_ip: usize,
    pub auth_timeout: Duration,
    /// Largest packet a client may send.
    pub max_client_packet: usize,
    /// Packets per second a client may send (averaged over one second) before it is kicked.
    pub max_packets_per_sec: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            max_players: 32,
            password: Vec::new(),
            banned: HashSet::new(),
            banned_ips: HashSet::new(),
            whitelist: HashSet::new(),
            admins: HashSet::new(),
            allow_asset_streaming: true,
            server_id: [0; 14],
            port: crate::DEFAULT_PORT,
            peers_per_ip: 4,
            auth_timeout: Duration::from_secs(15),
            max_client_packet: 64 * 1024,
            max_packets_per_sec: 600,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerStage {
    Connected,
    Authenticated,
    Streaming,
    LevelSent,
}

pub struct PeerInfo {
    pub addr: Option<SocketAddr>,
    pub stage: PeerStage,
    pub auth: Option<Auth>,
    pub admin: bool,
    since: Instant,
    window_start: Instant,
    window_packets: u32,
    stream: Vec<(usize, usize)>, // (asset index, offset); offset usize::MAX = begin not sent
}

impl PeerInfo {
    pub fn name(&self) -> String {
        self.auth.as_ref().map(|a| String::from_utf8_lossy(&a.name).into_owned()).unwrap_or_default()
    }
}

#[derive(Debug)]
pub enum ServerEvent {
    /// Authenticated; the asset check has been sent.
    Joined { peer: usize },
    /// LoadLevel was sent; the client loads the level next and sends LevelReady.
    LevelSent { peer: usize },
    Left { peer: usize, reason: Reason },
    /// Any packet after the handshake: (channel, type, payload).
    Packet { peer: usize, channel: u8, ty: u8, data: Vec<u8> },
}

pub struct Server {
    pub host: Host,
    pub config: ServerConfig,
    pub assets: Vec<RequiredAsset>,
    pub load_level: LoadLevel,
    pub peers: HashMap<usize, PeerInfo>,
    pending: std::collections::VecDeque<ServerEvent>,
}

const CHUNK: usize = 8192;
const CHUNKS_PER_POLL: usize = 32;

impl Server {
    pub fn bind(config: ServerConfig, assets: Vec<RequiredAsset>, load_level: LoadLevel) -> io::Result<Server> {
        // Room for peers that are refused (full, wrong version) to get their disconnect
        let mut host = Host::bind(config.port, config.max_players + 8, crate::CHANNEL_COUNT)?;
        host.duplicate_peers = config.peers_per_ip;
        host.max_packet_size = config.max_client_packet;
        host.max_waiting_data = config.max_client_packet * 4;
        Ok(Server { host, config, assets, load_level, peers: HashMap::new(), pending: Default::default() })
    }

    pub fn local_port(&self) -> u16 {
        self.host.local_port()
    }

    pub fn send(&mut self, peer: usize, channel: u8, ty: u8, payload: &[u8], delivery: Delivery) -> io::Result<()> {
        let mut v = Vec::with_capacity(payload.len() + 1);
        v.push(ty);
        v.extend_from_slice(payload);
        self.host.send(peer, channel, &v, delivery)
    }

    pub fn kick(&mut self, peer: usize, reason: Reason) {
        self.host.disconnect(peer, reason as u32);
        if self.peers.remove(&peer).is_some() {
            self.pending.push_back(ServerEvent::Left { peer, reason });
        }
    }

    /// `GetRoundTripTimeMs()`
    pub fn peer_rtt(&self, peer: usize) -> u32 {
        self.host.peer_rtt(peer)
    }

    /// `PacketRateCount`: packets in the peer's current one-second window
    pub fn peer_window_packets(&self, peer: usize) -> u32 {
        self.peers.get(&peer).map_or(0, |p| p.window_packets)
    }

    pub fn authenticated_count(&self) -> usize {
        self.peers.values().filter(|p| p.stage != PeerStage::Connected).count()
    }

    pub fn poll(&mut self, timeout: Duration) -> io::Result<Option<ServerEvent>> {
        self.housekeeping()?;
        if let Some(e) = self.pending.pop_front() {
            return Ok(Some(e));
        }
        let ev = match self.host.service(timeout)? {
            Some(e) => e,
            None => return Ok(self.pending.pop_front()),
        };
        match ev {
            Event::Connect { peer, data } => {
                let banned_ip = self.host.peer_address(peer).is_some_and(|a| self.config.banned_ips.contains(&canonical_ip(a.ip())));
                if banned_ip {
                    self.host.disconnect(peer, Reason::Banned as u32);
                } else if (data & 0xFFF0_0000) != 0xDEA0_0000 || (data & 0x000F_FFFF) > crate::MULTIPLAYER_PROTOCOL {
                    self.host.disconnect(peer, Reason::IncompatibleVersion as u32);
                } else if self.peers.len() >= self.config.max_players {
                    self.host.disconnect(peer, Reason::ServerIsFull as u32);
                } else {
                    let now = Instant::now();
                    let addr = self.host.peer_address(peer);
                    self.peers.insert(peer, PeerInfo { addr, stage: PeerStage::Connected, auth: None, admin: false, since: now, window_start: now, window_packets: 0, stream: Vec::new() });
                }
            }
            Event::Disconnect { peer, data } => {
                if self.peers.remove(&peer).is_some() {
                    self.pending.push_back(ServerEvent::Left { peer, reason: Reason::from_u32(data) });
                }
            }
            Event::Timeout { peer } => {
                if self.peers.remove(&peer).is_some() {
                    self.pending.push_back(ServerEvent::Left { peer, reason: Reason::ConnectionTimedOut });
                }
            }
            Event::Receive { peer, channel, data } => self.receive(peer, channel, data)?,
        }
        Ok(self.pending.pop_front())
    }

    fn receive(&mut self, peer: usize, channel: u8, data: Vec<u8>) -> io::Result<()> {
        let max_rate = self.config.max_packets_per_sec;
        let Some(info) = self.peers.get_mut(&peer) else { return Ok(()) };
        let now = Instant::now();
        if now.duration_since(info.window_start) >= Duration::from_secs(1) {
            info.window_start = now;
            info.window_packets = 0;
        }
        info.window_packets += 1;
        if info.window_packets > max_rate {
            self.kick(peer, Reason::ProtocolViolation);
            return Ok(());
        }
        if data.is_empty() {
            return Ok(());
        }
        let ty = data[0];
        let stage = info.stage;
        let mut r = Reader::new(&data[1..]);
        match (stage, ty) {
            (PeerStage::Connected, cp::AUTH) => self.on_auth(peer, &mut r)?,
            (PeerStage::Connected, _) => self.kick(peer, Reason::ProtocolViolation),
            (PeerStage::Authenticated, cp::VALIDATE_ASSETS_RESPONSE) => self.on_assets(peer, &mut r)?,
            (_, cp::AUTH) | (PeerStage::Streaming, cp::VALIDATE_ASSETS_RESPONSE) | (PeerStage::LevelSent, cp::VALIDATE_ASSETS_RESPONSE) => {
                self.kick(peer, Reason::ProtocolViolation)
            }
            (PeerStage::Authenticated | PeerStage::Streaming, cp::PING) => {
                self.pending.push_back(ServerEvent::Packet { peer, channel, ty, data: data[1..].to_vec() })
            }
            (PeerStage::Authenticated | PeerStage::Streaming, _) => {} // ignored until the level is sent, as in C++
            (PeerStage::LevelSent, _) => self.pending.push_back(ServerEvent::Packet { peer, channel, ty, data: data[1..].to_vec() }),
        }
        Ok(())
    }

    fn on_auth(&mut self, peer: usize, r: &mut Reader) -> io::Result<()> {
        let auth = match Auth::read(r) {
            Ok(a) => a,
            Err(_) => {
                self.kick(peer, Reason::ProtocolViolation);
                return Ok(());
            }
        };
        let (min, max) = (crate::parse_version(crate::PROTOCOL_VERSION_MIN), crate::parse_version(crate::PROTOCOL_VERSION_MAX));
        let reason = if auth.protocol_version < min || auth.protocol_version > max {
            Some(Reason::IncompatibleVersion)
        } else if !packets::valid_player_name(&auth.name) {
            Some(Reason::InvalidPlayerName)
        } else if self.config.banned.contains(&auth.uuid) {
            Some(Reason::Banned)
        } else if !self.config.whitelist.is_empty() && !self.config.whitelist.contains(&auth.uuid) {
            Some(Reason::NotInWhitelist)
        } else if !self.config.password.is_empty() && auth.password != self.config.password {
            Some(Reason::InvalidPassword)
        } else if self.peers.values().any(|p| p.auth.as_ref().map_or(false, |a| a.uuid == auth.uuid)) {
            // The same player id twice would mix up their state (and reconnects)
            Some(Reason::AuthFailed)
        } else {
            None
        };
        if let Some(reason) = reason {
            self.kick(peer, reason);
            return Ok(());
        }
        let admin = self.config.admins.contains(&auth.uuid);
        if let Some(info) = self.peers.get_mut(&peer) {
            info.auth = Some(auth);
            info.admin = admin;
            info.stage = PeerStage::Authenticated;
        }
        let mut id = [0u8; 16];
        id[..14].copy_from_slice(&self.config.server_id);
        id[14..].copy_from_slice(&self.config.port.to_le_bytes());
        let mut w = Writer::new();
        AuthResponse { flags: 0, server_id: id, version_range: Some((min, max)) }.write(&mut w);
        self.send(peer, crate::CHANNEL_MAIN, sp::AUTH_RESPONSE, &w.buf, Delivery::Reliable)?;
        let list: Vec<AssetRef> = self.assets.iter().map(|a| AssetRef { kind: a.kind, path: a.path.clone() }).collect();
        let mut w = Writer::new();
        packets::write_validate_assets(&mut w, &list);
        self.send(peer, crate::CHANNEL_MAIN, sp::VALIDATE_ASSETS, &w.buf, Delivery::Reliable)?;
        self.pending.push_back(ServerEvent::Joined { peer });
        Ok(())
    }

    fn on_assets(&mut self, peer: usize, r: &mut Reader) -> io::Result<()> {
        let states = match packets::read_validate_assets_response(r) {
            Ok(s) if s.len() == self.assets.len() => s,
            _ => {
                self.kick(peer, Reason::InvalidParameter);
                return Ok(());
            }
        };
        let mut missing = Vec::new();
        for s in &states {
            match self.assets.iter().position(|a| a.kind == s.asset.kind && a.path == s.asset.path) {
                Some(i) => {
                    let a = &self.assets[i];
                    if s.size != a.data.len() as i64 || s.crc32 != a.crc32 {
                        missing.push(i);
                    }
                }
                None => {
                    self.kick(peer, Reason::InvalidParameter);
                    return Ok(());
                }
            }
        }
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return self.send_level(peer);
        }
        if !self.config.allow_asset_streaming {
            self.kick(peer, Reason::AssetStreamingNotAllowed);
            return Ok(());
        }
        if let Some(info) = self.peers.get_mut(&peer) {
            info.stage = PeerStage::Streaming;
            info.stream = missing.into_iter().map(|i| (i, usize::MAX)).collect();
        }
        Ok(())
    }

    /// A new level (`MpLevelHandler::Initialize()`): its assets and LoadLevel; every peer past
    /// authentication goes back to the asset check, which [`Server::send_validate_assets`] starts
    pub fn change_level(&mut self, assets: Vec<RequiredAsset>, load_level: LoadLevel) {
        self.assets = assets;
        self.load_level = load_level;
        for info in self.peers.values_mut() {
            if info.stage != PeerStage::Connected {
                info.stage = PeerStage::Authenticated;
                info.stream.clear();
            }
        }
    }

    /// The peers that passed authentication and wait for the asset check
    pub fn authenticated_peers(&self) -> Vec<usize> {
        self.peers.iter().filter(|(_, p)| p.stage == PeerStage::Authenticated).map(|(&k, _)| k).collect()
    }

    /// ValidateAssets for the current level
    pub fn send_validate_assets(&mut self, peer: usize) -> io::Result<()> {
        let list: Vec<AssetRef> = self.assets.iter().map(|a| AssetRef { kind: a.kind, path: a.path.clone() }).collect();
        let mut w = Writer::new();
        packets::write_validate_assets(&mut w, &list);
        self.send(peer, crate::CHANNEL_MAIN, sp::VALIDATE_ASSETS, &w.buf, Delivery::Reliable)
    }

    fn send_level(&mut self, peer: usize) -> io::Result<()> {
        let mut w = Writer::new();
        self.load_level.write(&mut w);
        self.send(peer, crate::CHANNEL_MAIN, sp::LOAD_LEVEL, &w.buf, Delivery::Reliable)?;
        if let Some(info) = self.peers.get_mut(&peer) {
            info.stage = PeerStage::LevelSent;
        }
        self.pending.push_back(ServerEvent::LevelSent { peer });
        Ok(())
    }

    fn housekeeping(&mut self) -> io::Result<()> {
        let now = Instant::now();
        let late: Vec<usize> = self.peers.iter().filter(|(_, p)| p.stage == PeerStage::Connected && now.duration_since(p.since) > self.config.auth_timeout).map(|(&k, _)| k).collect();
        for p in late {
            self.kick(p, Reason::AuthFailed);
        }
        let streaming: Vec<usize> = self.peers.iter().filter(|(_, p)| p.stage == PeerStage::Streaming).map(|(&k, _)| k).collect();
        for peer in streaming {
            let mut budget = CHUNKS_PER_POLL;
            while budget > 0 {
                let Some(&(i, off)) = self.peers.get(&peer).and_then(|p| p.stream.first()) else { break };
                let asset = self.assets[i].clone();
                let mut w = Writer::new();
                let next = if off == usize::MAX {
                    w.u8(1).u8(asset.kind).str_var(&asset.path).var_i64(asset.data.len() as i64);
                    0
                } else if off < asset.data.len() {
                    let end = (off + CHUNK).min(asset.data.len());
                    w.u8(2).var_i64((end - off) as i64).bytes(&asset.data[off..end]);
                    end
                } else {
                    w.u8(3);
                    usize::MAX - 1
                };
                self.send(peer, crate::CHANNEL_MAIN, sp::STREAM_ASSET, &w.buf, Delivery::Reliable)?;
                budget -= 1;
                let info = self.peers.get_mut(&peer).unwrap();
                if next == usize::MAX - 1 {
                    info.stream.remove(0);
                    if info.stream.is_empty() {
                        self.send_level(peer)?;
                        break;
                    }
                } else {
                    info.stream[0].1 = next;
                }
            }
        }
        Ok(())
    }
}
