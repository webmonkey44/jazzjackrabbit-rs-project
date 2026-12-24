//! ENet 1.3 on std sockets, wire-compatible with the zpl ENet the C++ tree uses (`Dependencies/enet/enet.h`).
//!
//! A faithful port of the protocol state machine: connect / verify-connect handshake with session ids, reliable
//! ordered delivery per channel with acknowledgements, round-trip estimates and retransmission, reliable
//! windows, unreliable sequenced and unsequenced delivery, fragments (reliable and unreliable), pings,
//! graceful and timed-out disconnects. No checksum and no compression (the C++ tree uses neither).
//! Simplifications that don't touch the wire: no bandwidth limiting (both sides run unlimited), and the
//! unreliable packet throttle stays at its maximum, so we never drop our own unreliable packets.
//!
//! IPv6 is native: a host binds an IPv4 and an IPv6 socket on the same port and talks to each peer on the
//! socket of its address family (the C++ host uses one dual-stack socket; both meet on the wire).

use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::rc::Rc;
use std::time::{Duration, Instant};

// ---- protocol constants (enet.h) ----
const MIN_MTU: u32 = 576;
const MAX_MTU: u32 = 4096;
const MAX_PACKET_COMMANDS: usize = 32;
const MIN_WINDOW: u32 = 4096;
const MAX_WINDOW: u32 = 65536;
const MAX_CHANNELS: usize = 255;
const MAX_PEER_ID: u16 = 0xFFF;
const MAX_FRAGMENTS: u32 = 1024 * 1024;

const CMD_ACK: u8 = 1;
const CMD_CONNECT: u8 = 2;
const CMD_VERIFY_CONNECT: u8 = 3;
const CMD_DISCONNECT: u8 = 4;
const CMD_PING: u8 = 5;
const CMD_SEND_RELIABLE: u8 = 6;
const CMD_SEND_UNRELIABLE: u8 = 7;
const CMD_SEND_FRAGMENT: u8 = 8;
const CMD_SEND_UNSEQUENCED: u8 = 9;
const CMD_BANDWIDTH_LIMIT: u8 = 10;
const CMD_THROTTLE_CONFIGURE: u8 = 11;
const CMD_SEND_UNRELIABLE_FRAGMENT: u8 = 12;
const CMD_MASK: u8 = 0x0F;
const FLAG_ACK: u8 = 0x80;
const FLAG_UNSEQUENCED: u8 = 0x40;

const HEADER_FLAG_COMPRESSED: u16 = 1 << 14;
const HEADER_FLAG_SENT_TIME: u16 = 1 << 15;
const HEADER_SESSION_MASK: u16 = 3 << 12;
const HEADER_SESSION_SHIFT: u16 = 12;

/// Command sizes by number, header included (the packed structs of enet.h).
const PACKET_LOSS_SCALE: u32 = 1 << 16;
const PACKET_LOSS_INTERVAL: u32 = 10000;
const COMMAND_SIZES: [usize; 13] = [0, 8, 48, 44, 8, 4, 6, 8, 24, 8, 12, 16, 24];
const HEADER_SIZE: usize = 4;

const HOST_DEFAULT_MTU: u32 = 1400;
const HOST_MAX_PACKET: usize = 32 * 1024 * 1024;
const DEFAULT_RTT: u32 = 500;
const THROTTLE_SCALE: u32 = 32;
const THROTTLE_INTERVAL: u32 = 5000;
const THROTTLE_ACCEL: u32 = 2;
const THROTTLE_DECEL: u32 = 2;
const TIMEOUT_LIMIT: u32 = 32;
const TIMEOUT_MIN: u32 = 5000;
const TIMEOUT_MAX: u32 = 30000;
const PING_INTERVAL: u32 = 500;
const UNSEQ_WINDOW_SIZE: u32 = 1024;
const FREE_UNSEQ_WINDOWS: u32 = 32;
const RELIABLE_WINDOWS: u16 = 16;
const RELIABLE_WINDOW_SIZE: u16 = 0x1000;
const FREE_RELIABLE_WINDOWS: u16 = 8;
const TIME_OVERFLOW: u32 = 86_400_000;

fn time_less(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) >= TIME_OVERFLOW
}
fn time_ge(a: u32, b: u32) -> bool {
    !time_less(a, b)
}
fn time_diff(a: u32, b: u32) -> u32 {
    if a.wrapping_sub(b) >= TIME_OVERFLOW {
        b.wrapping_sub(a)
    } else {
        a.wrapping_sub(b)
    }
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_be_bytes());
}

/// How a packet is delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Arrives, in order on its channel.
    Reliable,
    /// May be lost; never arrives older than one already delivered on the channel.
    Unreliable,
    /// May be lost or arrive in any order.
    Unsequenced,
    /// Unreliable, and when it needs fragments they are sent unreliably too (`ENET_PACKET_FLAG_UNRELIABLE_FRAGMENT`).
    UnreliableFragmented,
}

/// What `Host::service` reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Connect { peer: usize, data: u32 },
    Disconnect { peer: usize, data: u32 },
    /// The peer stopped answering.
    Timeout { peer: usize },
    Receive { peer: usize, channel: u8, data: Vec<u8> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PeerState {
    Disconnected = 0,
    Connecting = 1,
    AcknowledgingConnect = 2,
    ConnectionPending = 3,
    ConnectionSucceeded = 4,
    Connected = 5,
    DisconnectLater = 6,
    Disconnecting = 7,
    AcknowledgingDisconnect = 8,
    Zombie = 9,
}

struct OutCmd {
    /// The command bytes (header + fields, network order) without the payload.
    wire: Vec<u8>,
    reliable_seq: u16,
    unreliable_seq: u16,
    packet: Option<Rc<Vec<u8>>>,
    frag_offset: u32,
    frag_len: u16,
    send_attempts: u16,
    sent_time: u32,
    rtt_timeout: u32,
    rtt_timeout_limit: u32,
}

impl OutCmd {
    fn command(&self) -> u8 {
        self.wire[0]
    }
    fn channel(&self) -> u8 {
        self.wire[1]
    }
}

struct InCmd {
    command: u8,
    reliable_seq: u16,
    unreliable_seq: u16,
    fragment_count: u32,
    fragments_remaining: u32,
    fragments: Vec<u32>,
    data: Vec<u8>,
    /// Marked for dispatch in `dispatch_unreliable` (stands in for the C list moves).
    flagged: bool,
}

#[derive(Default)]
struct Channel {
    out_reliable_seq: u16,
    out_unreliable_seq: u16,
    in_reliable_seq: u16,
    in_unreliable_seq: u16,
    in_reliable: Vec<InCmd>,
    in_unreliable: Vec<InCmd>,
    used_reliable_windows: u16,
    reliable_windows: [u16; RELIABLE_WINDOWS as usize],
}

struct Ack {
    command: u8,
    channel: u8,
    reliable_seq: u16,
    sent_time: u16,
}

/// What `peer_link_stats()` returns
#[derive(Clone, Copy, Debug, Default)]
pub struct LinkStats {
    pub rtt_variance_ms: u32,
    pub loss_permille: u32,
    pub bytes_in: u32,
    pub bytes_out: u32,
}

struct Peer {
    state: PeerState,
    address: Option<SocketAddr>,
    incoming_peer_id: u16,
    outgoing_peer_id: u16,
    connect_id: [u8; 4],
    incoming_session: u8,
    outgoing_session: u8,
    channels: Vec<Channel>,
    mtu: u32,
    window_size: u32,
    incoming_bandwidth: u32,
    outgoing_bandwidth: u32,
    throttle_interval: u32,
    throttle_accel: u32,
    throttle_decel: u32,
    packet_throttle: u32,
    packet_throttle_epoch: u32,
    last_send_time: u32,
    last_receive_time: u32,
    next_timeout: u32,
    earliest_timeout: u32,
    rtt: u32,
    rtt_variance: u32,
    lowest_rtt: u32,
    highest_rtt_variance: u32,
    last_rtt: u32,
    last_rtt_variance: u32,
    ping_interval: u32,
    timeout_limit: u32,
    timeout_min: u32,
    timeout_max: u32,
    reliable_in_transit: u32,
    /// enet's link counters: data totals (not reset: no bandwidth limit) and reliable packet loss
    incoming_data_total: u32,
    outgoing_data_total: u32,
    packet_loss_epoch: u32,
    packets_sent: u32,
    packets_lost: u32,
    packet_loss: u32,
    packet_loss_variance: u32,
    outgoing_reliable_seq: u16,
    incoming_unseq_group: u16,
    outgoing_unseq_group: u16,
    unseq_window: [u32; (UNSEQ_WINDOW_SIZE / 32) as usize],
    event_data: u32,
    acks: VecDeque<Ack>,
    out_reliable: VecDeque<OutCmd>,
    out_unreliable: VecDeque<OutCmd>,
    sent_reliable: VecDeque<OutCmd>,
    dispatched: VecDeque<(u8, Vec<u8>)>,
    needs_dispatch: bool,
}

impl Peer {
    /// Bytes held in reassembly and dispatch queues (C keeps a running `totalWaitingData`)
    fn waiting_data(&self) -> usize {
        let queued: usize = self.channels.iter().map(|c| c.in_reliable.iter().chain(c.in_unreliable.iter()).map(|x| x.data.len()).sum::<usize>()).sum();
        queued + self.dispatched.iter().map(|d| d.1.len()).sum::<usize>()
    }

    fn new(id: u16, mtu: u32) -> Peer {
        let mut p = Peer {
            state: PeerState::Disconnected,
            address: None,
            incoming_peer_id: id,
            outgoing_peer_id: MAX_PEER_ID,
            connect_id: [0; 4],
            incoming_session: 0xFF,
            outgoing_session: 0xFF,
            channels: Vec::new(),
            mtu,
            window_size: MAX_WINDOW,
            incoming_bandwidth: 0,
            outgoing_bandwidth: 0,
            throttle_interval: THROTTLE_INTERVAL,
            throttle_accel: THROTTLE_ACCEL,
            throttle_decel: THROTTLE_DECEL,
            packet_throttle: THROTTLE_SCALE,
            packet_throttle_epoch: 0,
            last_send_time: 0,
            last_receive_time: 0,
            next_timeout: 0,
            earliest_timeout: 0,
            rtt: DEFAULT_RTT,
            rtt_variance: 0,
            lowest_rtt: DEFAULT_RTT,
            highest_rtt_variance: 0,
            last_rtt: DEFAULT_RTT,
            last_rtt_variance: 0,
            ping_interval: PING_INTERVAL,
            timeout_limit: TIMEOUT_LIMIT,
            timeout_min: TIMEOUT_MIN,
            timeout_max: TIMEOUT_MAX,
            reliable_in_transit: 0,
            incoming_data_total: 0,
            outgoing_data_total: 0,
            packet_loss_epoch: 0,
            packets_sent: 0,
            packets_lost: 0,
            packet_loss: 0,
            packet_loss_variance: 0,
            outgoing_reliable_seq: 0,
            incoming_unseq_group: 0,
            outgoing_unseq_group: 0,
            unseq_window: [0; (UNSEQ_WINDOW_SIZE / 32) as usize],
            event_data: 0,
            acks: VecDeque::new(),
            out_reliable: VecDeque::new(),
            out_unreliable: VecDeque::new(),
            sent_reliable: VecDeque::new(),
            dispatched: VecDeque::new(),
            needs_dispatch: false,
        };
        p.reset(mtu);
        p
    }

    /// enet_peer_reset (session ids and connect id survive, as in C)
    fn reset(&mut self, mtu: u32) {
        self.outgoing_peer_id = MAX_PEER_ID;
        self.state = PeerState::Disconnected;
        self.incoming_bandwidth = 0;
        self.outgoing_bandwidth = 0;
        self.last_send_time = 0;
        self.last_receive_time = 0;
        self.next_timeout = 0;
        self.earliest_timeout = 0;
        self.packet_throttle = THROTTLE_SCALE;
        self.packet_throttle_epoch = 0;
        self.throttle_accel = THROTTLE_ACCEL;
        self.throttle_decel = THROTTLE_DECEL;
        self.throttle_interval = THROTTLE_INTERVAL;
        self.ping_interval = PING_INTERVAL;
        self.timeout_limit = TIMEOUT_LIMIT;
        self.timeout_min = TIMEOUT_MIN;
        self.timeout_max = TIMEOUT_MAX;
        self.last_rtt = DEFAULT_RTT;
        self.lowest_rtt = DEFAULT_RTT;
        self.last_rtt_variance = 0;
        self.highest_rtt_variance = 0;
        self.rtt = DEFAULT_RTT;
        self.rtt_variance = 0;
        self.mtu = mtu;
        self.reliable_in_transit = 0;
        self.incoming_data_total = 0;
        self.outgoing_data_total = 0;
        self.packet_loss_epoch = 0;
        self.packets_sent = 0;
        self.packets_lost = 0;
        self.packet_loss = 0;
        self.packet_loss_variance = 0;
        self.outgoing_reliable_seq = 0;
        self.window_size = MAX_WINDOW;
        self.incoming_unseq_group = 0;
        self.outgoing_unseq_group = 0;
        self.event_data = 0;
        self.unseq_window = [0; (UNSEQ_WINDOW_SIZE / 32) as usize];
        self.reset_queues();
    }

    fn reset_queues(&mut self) {
        self.needs_dispatch = false;
        self.acks.clear();
        self.sent_reliable.clear();
        self.out_reliable.clear();
        self.out_unreliable.clear();
        self.dispatched.clear();
        self.channels.clear();
    }

    fn init_channels(&mut self, count: usize) {
        self.channels = (0..count).map(|_| Channel::default()).collect();
    }

    /// enet_peer_setup_outgoing_command
    fn setup_outgoing(&mut self, mut c: OutCmd) {
        let ch = c.channel();
        let cmd = c.command();
        let size = COMMAND_SIZES.get((cmd & 0x0F) as usize).copied().unwrap_or(0) as u32;
        self.outgoing_data_total = self.outgoing_data_total.wrapping_add(size + c.frag_len as u32);
        if ch == 0xFF {
            self.outgoing_reliable_seq = self.outgoing_reliable_seq.wrapping_add(1);
            c.reliable_seq = self.outgoing_reliable_seq;
            c.unreliable_seq = 0;
        } else if cmd & FLAG_ACK != 0 {
            let chan = &mut self.channels[ch as usize];
            chan.out_reliable_seq = chan.out_reliable_seq.wrapping_add(1);
            chan.out_unreliable_seq = 0;
            c.reliable_seq = chan.out_reliable_seq;
            c.unreliable_seq = 0;
        } else if cmd & FLAG_UNSEQUENCED != 0 {
            self.outgoing_unseq_group = self.outgoing_unseq_group.wrapping_add(1);
            c.reliable_seq = 0;
            c.unreliable_seq = 0;
        } else {
            let chan = &mut self.channels[ch as usize];
            if c.frag_offset == 0 {
                chan.out_unreliable_seq = chan.out_unreliable_seq.wrapping_add(1);
            }
            c.reliable_seq = chan.out_reliable_seq;
            c.unreliable_seq = chan.out_unreliable_seq;
        }
        c.send_attempts = 0;
        c.sent_time = 0;
        c.rtt_timeout = 0;
        c.rtt_timeout_limit = 0;
        let rs = c.reliable_seq;
        put16(&mut c.wire, 2, rs);
        match cmd & CMD_MASK {
            CMD_SEND_UNRELIABLE => {
                let us = c.unreliable_seq;
                put16(&mut c.wire, 4, us);
            }
            CMD_SEND_UNSEQUENCED => {
                let g = self.outgoing_unseq_group;
                put16(&mut c.wire, 4, g);
            }
            _ => {}
        }
        if cmd & FLAG_ACK != 0 {
            self.out_reliable.push_back(c);
        } else {
            self.out_unreliable.push_back(c);
        }
    }

    fn queue_outgoing(&mut self, wire: Vec<u8>, packet: Option<Rc<Vec<u8>>>, offset: u32, len: u16) {
        self.setup_outgoing(OutCmd {
            wire,
            reliable_seq: 0,
            unreliable_seq: 0,
            packet,
            frag_offset: offset,
            frag_len: len,
            send_attempts: 0,
            sent_time: 0,
            rtt_timeout: 0,
            rtt_timeout_limit: 0,
        });
    }

    /// enet_protocol_remove_sent_reliable_command; returns the command number removed (0 = none)
    fn remove_sent_reliable(&mut self, seq: u16, channel: u8) -> u8 {
        let mut was_sent = true;
        let found = match self.sent_reliable.iter().position(|c| c.reliable_seq == seq && c.channel() == channel) {
            Some(i) => self.sent_reliable.remove(i),
            None => {
                let mut idx = None;
                for (i, c) in self.out_reliable.iter().enumerate() {
                    if c.send_attempts < 1 {
                        return 0;
                    }
                    if c.reliable_seq == seq && c.channel() == channel {
                        idx = Some(i);
                        break;
                    }
                }
                let Some(i) = idx else { return 0 };
                was_sent = false;
                self.out_reliable.remove(i)
            }
        };
        let Some(c) = found else { return 0 };
        if (channel as usize) < self.channels.len() {
            let chan = &mut self.channels[channel as usize];
            let w = (seq / RELIABLE_WINDOW_SIZE) as usize;
            if chan.reliable_windows[w] > 0 {
                chan.reliable_windows[w] -= 1;
                if chan.reliable_windows[w] == 0 {
                    chan.used_reliable_windows &= !(1 << w);
                }
            }
        }
        if c.packet.is_some() && was_sent {
            self.reliable_in_transit = self.reliable_in_transit.saturating_sub(c.frag_len as u32);
        }
        if let Some(front) = self.sent_reliable.front() {
            self.next_timeout = front.sent_time.wrapping_add(front.rtt_timeout);
        }
        c.command() & CMD_MASK
    }

    /// enet_peer_queue_acknowledgement
    fn queue_ack(&mut self, command: u8, channel: u8, reliable_seq: u16, sent_time: u16) {
        if (channel as usize) < self.channels.len() {
            let chan = &self.channels[channel as usize];
            let mut rw = reliable_seq / RELIABLE_WINDOW_SIZE;
            let cw = chan.in_reliable_seq / RELIABLE_WINDOW_SIZE;
            if reliable_seq < chan.in_reliable_seq {
                rw += RELIABLE_WINDOWS;
            }
            if rw >= cw + FREE_RELIABLE_WINDOWS - 1 && rw <= cw + FREE_RELIABLE_WINDOWS {
                return;
            }
        }
        self.outgoing_data_total = self.outgoing_data_total.wrapping_add(8);
        self.acks.push_back(Ack { command, channel, reliable_seq, sent_time });
    }

    /// enet_peer_dispatch_incoming_reliable_commands; returns whether anything was dispatched
    fn dispatch_reliable(&mut self, ch: usize) -> bool {
        let chan = &mut self.channels[ch];
        let mut n = 0;
        for c in &chan.in_reliable {
            if c.fragments_remaining > 0 || c.reliable_seq != chan.in_reliable_seq.wrapping_add(1) {
                break;
            }
            chan.in_reliable_seq = c.reliable_seq;
            if c.fragment_count > 0 {
                chan.in_reliable_seq = chan.in_reliable_seq.wrapping_add((c.fragment_count - 1) as u16);
            }
            n += 1;
        }
        if n == 0 {
            return false;
        }
        chan.in_unreliable_seq = 0;
        for c in chan.in_reliable.drain(..n) {
            self.dispatched.push_back((ch as u8, c.data));
        }
        if !self.channels[ch].in_unreliable.is_empty() {
            self.dispatch_unreliable(ch);
        }
        true
    }

    /// enet_peer_dispatch_incoming_unreliable_commands (list moves replaced by marks on the original order)
    fn dispatch_unreliable(&mut self, ch: usize) {
        let chan = &mut self.channels[ch];
        let len = chan.in_unreliable.len();
        let (mut dropped, mut start, mut cur) = (0usize, 0usize, 0usize);
        let flag = |list: &mut Vec<InCmd>, a: usize, b: usize| {
            for c in &mut list[a..b] {
                c.flagged = true;
            }
        };
        while cur < len {
            let (cmd, rseq, useq, remaining) = {
                let c = &chan.in_unreliable[cur];
                (c.command, c.reliable_seq, c.unreliable_seq, c.fragments_remaining)
            };
            if cmd & CMD_MASK == CMD_SEND_UNSEQUENCED {
                cur += 1;
                continue;
            }
            if rseq == chan.in_reliable_seq {
                if remaining == 0 {
                    chan.in_unreliable_seq = useq;
                    cur += 1;
                    continue;
                }
                if start != cur {
                    flag(&mut chan.in_unreliable, start, cur);
                    dropped = cur;
                } else if dropped != cur {
                    dropped = cur - 1;
                }
            } else {
                let mut rw = rseq / RELIABLE_WINDOW_SIZE;
                let cw = chan.in_reliable_seq / RELIABLE_WINDOW_SIZE;
                if rseq < chan.in_reliable_seq {
                    rw += RELIABLE_WINDOWS;
                }
                if rw >= cw && rw < cw + FREE_RELIABLE_WINDOWS - 1 {
                    break;
                }
                dropped = cur + 1;
                if start != cur {
                    flag(&mut chan.in_unreliable, start, cur);
                }
            }
            start = cur + 1;
            cur += 1;
        }
        if start != cur {
            flag(&mut chan.in_unreliable, start, cur);
            dropped = cur;
        }
        let old = std::mem::take(&mut chan.in_unreliable);
        for (i, c) in old.into_iter().enumerate() {
            if c.flagged {
                self.dispatched.push_back((ch as u8, c.data));
            } else if i >= dropped {
                self.channels[ch].in_unreliable.push(c);
            }
        }
    }
}

/// Result of queueing an incoming command.
enum Queued {
    Stored,
    Discarded,
    Error,
}

/// One ENet host: a server (bound port, many peers) or a client (ephemeral port, usually one peer).
pub struct Host {
    sock4: Option<UdpSocket>,
    sock6: Option<UdpSocket>,
    /// IPv4 peers go through the (dual-stack) IPv6 socket
    v4_via_v6: bool,
    peers: Vec<Peer>,
    channel_limit: usize,
    mtu: u32,
    start: Instant,
    service_time: u32,
    random: u32,
    events: VecDeque<Event>,
    dispatch_queue: VecDeque<usize>,
    pub max_packet_size: usize,
    /// Bytes a peer may have waiting in reassembly and dispatch queues (ENet `maximumWaitingData`).
    pub max_waiting_data: usize,
    /// Peers from one IP address (ENet `duplicatePeers`).
    pub duplicate_peers: usize,
}

impl Host {
    /// A host on `port` (0 = any free port) of every address family available, with room for `peer_count`
    /// peers and up to `channel_limit` channels each.
    pub fn bind(port: u16, peer_count: usize, channel_limit: usize) -> io::Result<Host> {
        Self::bind_addrs(Some(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))), Some(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port))), peer_count, channel_limit)
    }

    /// A host on the given addresses (either may be None; at least one must bind). With an IPv6 socket the
    /// IPv4 socket keeps the same port when `v4` asked for port 0.
    pub fn bind_addrs(v4: Option<SocketAddr>, v6: Option<SocketAddr>, peer_count: usize, channel_limit: usize) -> io::Result<Host> {
        // IPv6 first: where `[::]` is dual-stack (Linux) the IPv4 bind on the same port then fails, and IPv4
        // peers are served on the IPv6 socket as mapped addresses; where it is v6-only (Windows) both bind
        let mut err = None;
        let sock6 = match v6.map(UdpSocket::bind) {
            Some(Ok(s)) => Some(s),
            Some(Err(e)) => {
                err = Some(e);
                None
            }
            None => None,
        };
        let v4 = match (v4, &sock6) {
            (Some(SocketAddr::V4(mut a)), Some(s)) if a.port() == 0 => {
                a.set_port(s.local_addr()?.port());
                Some(SocketAddr::V4(a))
            }
            (x, _) => x,
        };
        let sock4 = match v4.map(UdpSocket::bind) {
            Some(Ok(s)) => Some(s),
            Some(Err(e)) => {
                if sock6.is_none() {
                    err = Some(e);
                }
                None
            }
            None => None,
        };
        let v4_via_v6 = sock4.is_none() && sock6.is_some() && v4.is_some();
        if sock4.is_none() && sock6.is_none() {
            return Err(err.unwrap_or_else(|| io::Error::new(io::ErrorKind::Other, "no address to bind")));
        }
        for s in sock4.iter().chain(sock6.iter()) {
            s.set_nonblocking(true)?;
        }
        let start = Instant::now();
        let seed = {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            (t.as_nanos() as u32) ^ (t.as_secs() as u32).rotate_left(16) ^ (&start as *const _ as usize as u32)
        };
        let peer_count = peer_count.clamp(1, MAX_PEER_ID as usize);
        Ok(Host {
            sock4,
            sock6,
            v4_via_v6,
            peers: (0..peer_count).map(|i| Peer::new(i as u16, HOST_DEFAULT_MTU)).collect(),
            channel_limit: channel_limit.clamp(1, MAX_CHANNELS),
            mtu: HOST_DEFAULT_MTU,
            start,
            service_time: 0,
            random: seed,
            events: VecDeque::new(),
            dispatch_queue: VecDeque::new(),
            max_packet_size: HOST_MAX_PACKET,
            max_waiting_data: HOST_MAX_PACKET,
            duplicate_peers: MAX_PEER_ID as usize,
        })
    }

    /// The local port (both families share it when both are bound).
    pub fn local_port(&self) -> u16 {
        self.sock4.as_ref().or(self.sock6.as_ref()).and_then(|s| s.local_addr().ok()).map_or(0, |a| a.port())
    }

    /// Whether the host has a socket for this address family.
    pub fn supports(&self, addr: &SocketAddr) -> bool {
        if addr.is_ipv4() { self.sock4.is_some() || self.v4_via_v6 } else { self.sock6.is_some() }
    }

    pub fn peer_state(&self, peer: usize) -> PeerState {
        self.peers.get(peer).map_or(PeerState::Disconnected, |p| p.state)
    }
    pub fn peer_address(&self, peer: usize) -> Option<SocketAddr> {
        self.peers.get(peer).and_then(|p| p.address)
    }
    /// Smoothed round-trip time in milliseconds.
    pub fn peer_rtt(&self, peer: usize) -> u32 {
        self.peers.get(peer).map_or(0, |p| p.rtt)
    }
    /// `GetPeerLinkStats()`: rtt variance (ms), packet loss (per mille), data in and out (wrapping totals)
    pub fn peer_link_stats(&self, peer: usize) -> LinkStats {
        self.peers.get(peer).map_or(LinkStats::default(), |p| LinkStats {
            rtt_variance_ms: p.rtt_variance,
            loss_permille: (p.packet_loss as u64 * 1000 / PACKET_LOSS_SCALE as u64) as u32,
            bytes_in: p.incoming_data_total,
            bytes_out: p.outgoing_data_total,
        })
    }
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }
    /// Sets a peer's timeouts (0 = default), as enet_peer_timeout.
    pub fn set_peer_timeout(&mut self, peer: usize, limit: u32, min: u32, max: u32) {
        if let Some(p) = self.peers.get_mut(peer) {
            p.timeout_limit = if limit == 0 { TIMEOUT_LIMIT } else { limit };
            p.timeout_min = if min == 0 { TIMEOUT_MIN } else { min };
            p.timeout_max = if max == 0 { TIMEOUT_MAX } else { max };
        }
    }

    fn now(&self) -> u32 {
        // never 0: 0 means "unset" in the timeout bookkeeping
        (self.start.elapsed().as_millis() as u32).wrapping_add(1000)
    }

    /// Starts connecting to `addr` (enet_host_connect); the Connect event follows.
    pub fn connect(&mut self, addr: SocketAddr, channel_count: usize, data: u32) -> io::Result<usize> {
        if !self.supports(&addr) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "no socket for this address family"));
        }
        let channel_count = channel_count.clamp(1, MAX_CHANNELS);
        let Some(i) = self.peers.iter().position(|p| p.state == PeerState::Disconnected) else {
            return Err(io::Error::new(io::ErrorKind::Other, "no free peer"));
        };
        self.random = self.random.wrapping_add(1);
        let p = &mut self.peers[i];
        p.init_channels(channel_count);
        p.state = PeerState::Connecting;
        p.address = Some(addr);
        p.connect_id = self.random.to_ne_bytes();
        p.window_size = MAX_WINDOW;
        let mut w = vec![CMD_CONNECT | FLAG_ACK, 0xFF, 0, 0];
        w.extend_from_slice(&p.incoming_peer_id.to_be_bytes());
        w.push(p.incoming_session);
        w.push(p.outgoing_session);
        for v in [p.mtu, p.window_size, channel_count as u32, 0, 0, p.throttle_interval, p.throttle_accel, p.throttle_decel] {
            w.extend_from_slice(&v.to_be_bytes());
        }
        w.extend_from_slice(&p.connect_id);
        w.extend_from_slice(&data.to_be_bytes());
        p.queue_outgoing(w, None, 0, 0);
        Ok(i)
    }

    /// Queues a packet (enet_peer_send). Fails when the peer isn't connected or the channel doesn't exist.
    pub fn send(&mut self, peer: usize, channel: u8, data: &[u8], delivery: Delivery) -> io::Result<()> {
        let bad = |m: &str| Err(io::Error::new(io::ErrorKind::Other, m.to_string()));
        let max = self.max_packet_size;
        let Some(p) = self.peers.get_mut(peer) else { return bad("no such peer") };
        if p.state != PeerState::Connected || channel as usize >= p.channels.len() || data.len() > max {
            return bad("peer not connected, bad channel or packet too large");
        }
        let packet = Rc::new(data.to_vec());
        let mut frag_len = p.mtu as usize - HEADER_SIZE - COMMAND_SIZES[CMD_SEND_FRAGMENT as usize];
        if data.len() > frag_len {
            let count = ((data.len() + frag_len - 1) / frag_len) as u32;
            if count > MAX_FRAGMENTS {
                return bad("too many fragments");
            }
            let chan = &p.channels[channel as usize];
            let (command, start_seq) = if delivery == Delivery::UnreliableFragmented && chan.out_unreliable_seq < 0xFFFF {
                (CMD_SEND_UNRELIABLE_FRAGMENT, chan.out_unreliable_seq.wrapping_add(1))
            } else {
                (CMD_SEND_FRAGMENT | FLAG_ACK, chan.out_reliable_seq.wrapping_add(1))
            };
            let mut offset = 0usize;
            let mut number = 0u32;
            while offset < data.len() {
                if data.len() - offset < frag_len {
                    frag_len = data.len() - offset;
                }
                let mut w = vec![command, channel, 0, 0];
                w.extend_from_slice(&start_seq.to_be_bytes());
                w.extend_from_slice(&(frag_len as u16).to_be_bytes());
                for v in [count, number, data.len() as u32, offset as u32] {
                    w.extend_from_slice(&v.to_be_bytes());
                }
                p.queue_outgoing(w, Some(packet.clone()), offset as u32, frag_len as u16);
                offset += frag_len;
                number += 1;
            }
            return Ok(());
        }
        let len = (data.len() as u16).to_be_bytes();
        let chan_useq = p.channels[channel as usize].out_unreliable_seq;
        let w = if delivery == Delivery::Unsequenced {
            vec![CMD_SEND_UNSEQUENCED | FLAG_UNSEQUENCED, channel, 0, 0, 0, 0, len[0], len[1]]
        } else if delivery == Delivery::Reliable || chan_useq >= 0xFFFF {
            vec![CMD_SEND_RELIABLE | FLAG_ACK, channel, 0, 0, len[0], len[1]]
        } else {
            vec![CMD_SEND_UNRELIABLE, channel, 0, 0, 0, 0, len[0], len[1]]
        };
        p.queue_outgoing(w, Some(packet), 0, data.len() as u16);
        Ok(())
    }

    /// Graceful disconnect (enet_peer_disconnect); the Disconnect event follows when the peer confirms.
    pub fn disconnect(&mut self, peer: usize, data: u32) {
        let mtu = self.mtu;
        let Some(p) = self.peers.get_mut(peer) else { return };
        if matches!(p.state, PeerState::Disconnecting | PeerState::Disconnected | PeerState::AcknowledgingDisconnect | PeerState::Zombie) {
            return;
        }
        let keep_channels = std::mem::take(&mut p.channels);
        p.reset_queues();
        p.channels = keep_channels;
        let connected = matches!(p.state, PeerState::Connected | PeerState::DisconnectLater);
        let mut w = vec![CMD_DISCONNECT | if connected { FLAG_ACK } else { FLAG_UNSEQUENCED }, 0xFF, 0, 0];
        w.extend_from_slice(&data.to_be_bytes());
        p.queue_outgoing(w, None, 0, 0);
        if connected {
            p.state = PeerState::Disconnecting;
        } else {
            self.flush();
            self.peers[peer].reset(mtu);
        }
    }

    /// Disconnect once everything queued has been delivered (enet_peer_disconnect_later).
    pub fn disconnect_later(&mut self, peer: usize, data: u32) {
        let Some(p) = self.peers.get_mut(peer) else { return };
        if matches!(p.state, PeerState::Connected | PeerState::DisconnectLater)
            && !(p.out_reliable.is_empty() && p.out_unreliable.is_empty() && p.sent_reliable.is_empty())
        {
            p.state = PeerState::DisconnectLater;
            p.event_data = data;
        } else {
            self.disconnect(peer, data);
        }
    }

    /// Drops a peer at once, telling it once without waiting (enet_peer_disconnect_now). No event follows.
    pub fn disconnect_now(&mut self, peer: usize, data: u32) {
        let mtu = self.mtu;
        let Some(p) = self.peers.get_mut(peer) else { return };
        if p.state == PeerState::Disconnected {
            return;
        }
        if p.state != PeerState::Zombie && p.state != PeerState::Disconnecting {
            let keep_channels = std::mem::take(&mut p.channels);
            p.reset_queues();
            p.channels = keep_channels;
            let mut w = vec![CMD_DISCONNECT | FLAG_UNSEQUENCED, 0xFF, 0, 0];
            w.extend_from_slice(&data.to_be_bytes());
            p.queue_outgoing(w, None, 0, 0);
            self.flush();
        }
        self.peers[peer].reset(mtu);
    }

    /// Sends what is queued now (enet_host_flush).
    pub fn flush(&mut self) {
        self.service_time = self.now();
        let _ = self.send_outgoing(false);
    }

    /// Sends, receives and returns the next event, waiting up to `timeout` for one.
    pub fn service(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(e) = self.events.pop_front() {
                return Ok(Some(e));
            }
            self.dispatch();
            if let Some(e) = self.events.pop_front() {
                return Ok(Some(e));
            }
            self.service_time = self.now();
            self.send_outgoing(true)?;
            self.receive()?;
            self.send_outgoing(true)?;
            self.dispatch();
            if let Some(e) = self.events.pop_front() {
                return Ok(Some(e));
            }
            let now = Instant::now();
            if now >= end {
                return Ok(None);
            }
            // wait a little for traffic (non-blocking sockets on two families: short sleeps)
            std::thread::sleep((end - now).min(Duration::from_millis(1)));
        }
    }

    fn reset_peer(&mut self, i: usize) {
        let mtu = self.mtu;
        self.peers[i].reset(mtu);
        self.dispatch_queue.retain(|&q| q != i);
    }

    fn dispatch_state(&mut self, i: usize, state: PeerState) {
        self.peers[i].state = state;
        if !self.peers[i].needs_dispatch {
            self.peers[i].needs_dispatch = true;
            self.dispatch_queue.push_back(i);
        }
    }

    fn mark_dispatch(&mut self, i: usize) {
        if !self.peers[i].needs_dispatch {
            self.peers[i].needs_dispatch = true;
            self.dispatch_queue.push_back(i);
        }
    }

    /// enet_protocol_dispatch_incoming_commands, all at once into the event queue
    fn dispatch(&mut self) {
        while let Some(i) = self.dispatch_queue.pop_front() {
            self.peers[i].needs_dispatch = false;
            match self.peers[i].state {
                PeerState::ConnectionPending | PeerState::ConnectionSucceeded => {
                    self.peers[i].state = PeerState::Connected;
                    self.events.push_back(Event::Connect { peer: i, data: self.peers[i].event_data });
                }
                PeerState::Zombie => {
                    self.events.push_back(Event::Disconnect { peer: i, data: self.peers[i].event_data });
                    self.reset_peer(i);
                }
                PeerState::Connected => {
                    while let Some((channel, data)) = self.peers[i].dispatched.pop_front() {
                        self.events.push_back(Event::Receive { peer: i, channel, data });
                    }
                }
                _ => {}
            }
        }
    }

    fn notify_connect(&mut self, i: usize) {
        self.peers[i].state = PeerState::Connected;
        self.events.push_back(Event::Connect { peer: i, data: self.peers[i].event_data });
    }

    fn notify_disconnect(&mut self, i: usize, timeout: bool) {
        let st = self.peers[i].state;
        if st != PeerState::Connecting && st < PeerState::ConnectionSucceeded {
            self.reset_peer(i);
        } else {
            self.events.push_back(if timeout { Event::Timeout { peer: i } } else { Event::Disconnect { peer: i, data: 0 } });
            self.reset_peer(i);
        }
    }

    // ---- receiving ----

    fn receive(&mut self) -> io::Result<()> {
        let mut buf = vec![0u8; MAX_MTU as usize];
        for _ in 0..256 {
            let mut got = None;
            for s in self.sock4.iter().chain(self.sock6.iter()) {
                match s.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        got = Some((n, from));
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    // ICMP port unreachable surfaces as an error on some systems; ignore it like ENet does
                    Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused) => {}
                    Err(e) => return Err(e),
                }
            }
            let Some((n, from)) = got else { return Ok(()) };
            // the C++ host reads at most its MTU; mirror that limit
            let n = n.min(self.mtu as usize);
            let data = buf[..n].to_vec();
            self.handle_incoming(&data, normalize(from));
        }
        Ok(())
    }

    fn handle_incoming(&mut self, data: &[u8], from: SocketAddr) {
        if data.len() < 2 {
            return;
        }
        let raw = be16(data, 0);
        let session = ((raw & HEADER_SESSION_MASK) >> HEADER_SESSION_SHIFT) as u8;
        let flags = raw & (HEADER_FLAG_COMPRESSED | HEADER_FLAG_SENT_TIME);
        let peer_id = raw & !(HEADER_FLAG_COMPRESSED | HEADER_FLAG_SENT_TIME | HEADER_SESSION_MASK);
        let header_size = if flags & HEADER_FLAG_SENT_TIME != 0 { 4 } else { 2 };
        if data.len() < header_size || flags & HEADER_FLAG_COMPRESSED != 0 {
            return; // no compressor on either side
        }
        let sent_time = if header_size == 4 { be16(data, 2) } else { 0 };
        let mut peer = if peer_id == MAX_PEER_ID {
            None
        } else if peer_id as usize >= self.peers.len() {
            return;
        } else {
            let p = &self.peers[peer_id as usize];
            if p.state == PeerState::Disconnected
                || p.state == PeerState::Zombie
                || p.address != Some(from)
                || (p.outgoing_peer_id < MAX_PEER_ID && session != p.incoming_session)
            {
                return;
            }
            Some(peer_id as usize)
        };
        if let Some(i) = peer {
            self.peers[i].address = Some(from);
            self.peers[i].incoming_data_total = self.peers[i].incoming_data_total.wrapping_add(data.len() as u32);
        }
        let mut pos = header_size;
        while pos < data.len() {
            if pos + 4 > data.len() {
                break;
            }
            let cmd_byte = data[pos];
            let number = cmd_byte & CMD_MASK;
            if number as usize >= COMMAND_SIZES.len() {
                break;
            }
            let size = COMMAND_SIZES[number as usize];
            if size == 0 || pos + size > data.len() {
                break;
            }
            let cmd = &data[pos..pos + size];
            pos += size;
            if peer.is_none() && (number != CMD_CONNECT || pos < data.len()) {
                break;
            }
            let channel = cmd[1];
            let rseq = be16(cmd, 2);
            let ok = match number {
                CMD_ACK => self.handle_ack(peer.unwrap(), cmd),
                CMD_CONNECT => {
                    if peer.is_some() {
                        false
                    } else {
                        peer = self.handle_connect(cmd, from);
                        peer.is_some()
                    }
                }
                CMD_VERIFY_CONNECT => self.handle_verify_connect(peer.unwrap(), cmd),
                CMD_DISCONNECT => self.handle_disconnect(peer.unwrap(), cmd),
                CMD_PING => matches!(self.peers[peer.unwrap()].state, PeerState::Connected | PeerState::DisconnectLater),
                CMD_SEND_RELIABLE | CMD_SEND_UNRELIABLE | CMD_SEND_UNSEQUENCED | CMD_SEND_FRAGMENT | CMD_SEND_UNRELIABLE_FRAGMENT => {
                    let i = peer.unwrap();
                    let dlen = be16(cmd, if number == CMD_SEND_RELIABLE { 4 } else { 6 }) as usize;
                    if dlen > self.max_packet_size || pos + dlen > data.len() {
                        false
                    } else {
                        let payload = &data[pos..pos + dlen];
                        pos += dlen;
                        self.handle_send(i, number, cmd, payload)
                    }
                }
                CMD_BANDWIDTH_LIMIT => {
                    let p = &mut self.peers[peer.unwrap()];
                    if !matches!(p.state, PeerState::Connected | PeerState::DisconnectLater) {
                        false
                    } else {
                        p.incoming_bandwidth = be32(cmd, 4);
                        p.outgoing_bandwidth = be32(cmd, 8);
                        // our outgoing bandwidth is unlimited (0)
                        p.window_size = if p.incoming_bandwidth == 0 {
                            MAX_WINDOW
                        } else {
                            ((p.incoming_bandwidth / 65536) * MIN_WINDOW).clamp(MIN_WINDOW, MAX_WINDOW)
                        };
                        true
                    }
                }
                CMD_THROTTLE_CONFIGURE => {
                    let p = &mut self.peers[peer.unwrap()];
                    if !matches!(p.state, PeerState::Connected | PeerState::DisconnectLater) {
                        false
                    } else {
                        p.throttle_interval = be32(cmd, 4);
                        p.throttle_accel = be32(cmd, 8);
                        p.throttle_decel = be32(cmd, 12);
                        true
                    }
                }
                _ => false,
            };
            if !ok {
                break;
            }
            let Some(i) = peer else { break };
            if cmd_byte & FLAG_ACK != 0 {
                if flags & HEADER_FLAG_SENT_TIME == 0 {
                    break;
                }
                match self.peers[i].state {
                    PeerState::Disconnecting | PeerState::AcknowledgingConnect | PeerState::Disconnected | PeerState::Zombie => {}
                    PeerState::AcknowledgingDisconnect => {
                        if number == CMD_DISCONNECT {
                            self.peers[i].queue_ack(cmd_byte, channel, rseq, sent_time);
                        }
                    }
                    _ => self.peers[i].queue_ack(cmd_byte, channel, rseq, sent_time),
                }
            }
        }
    }

    fn handle_connect(&mut self, cmd: &[u8], from: SocketAddr) -> Option<usize> {
        let channel_count = be32(cmd, 16) as usize;
        if !(1..=MAX_CHANNELS).contains(&channel_count) {
            return None;
        }
        let connect_id = [cmd[40], cmd[41], cmd[42], cmd[43]];
        let mut free = None;
        let mut duplicates = 0;
        for (i, p) in self.peers.iter().enumerate() {
            if p.state == PeerState::Disconnected {
                if free.is_none() {
                    free = Some(i);
                }
            } else if p.state != PeerState::Connecting && p.address.map(|a| a.ip()) == Some(from.ip()) {
                if p.address.map(|a| a.port()) == Some(from.port()) && p.connect_id == connect_id {
                    return None;
                }
                duplicates += 1;
            }
        }
        let i = free?;
        if duplicates >= self.duplicate_peers {
            return None;
        }
        let channel_count = channel_count.min(self.channel_limit);
        let p = &mut self.peers[i];
        p.init_channels(channel_count);
        p.state = PeerState::AcknowledgingConnect;
        p.connect_id = connect_id;
        p.address = Some(from);
        p.outgoing_peer_id = be16(cmd, 4);
        p.incoming_bandwidth = be32(cmd, 20);
        p.outgoing_bandwidth = be32(cmd, 24);
        p.throttle_interval = be32(cmd, 28);
        p.throttle_accel = be32(cmd, 32);
        p.throttle_decel = be32(cmd, 36);
        p.event_data = be32(cmd, 44);

        let mut incoming = if cmd[6] == 0xFF { p.outgoing_session } else { cmd[6] };
        incoming = incoming.wrapping_add(1) & 3;
        if incoming == p.outgoing_session {
            incoming = incoming.wrapping_add(1) & 3;
        }
        p.outgoing_session = incoming;
        let mut outgoing = if cmd[7] == 0xFF { p.incoming_session } else { cmd[7] };
        outgoing = outgoing.wrapping_add(1) & 3;
        if outgoing == p.incoming_session {
            outgoing = outgoing.wrapping_add(1) & 3;
        }
        p.incoming_session = outgoing;

        p.mtu = be32(cmd, 8).clamp(MIN_MTU, MAX_MTU);
        // our bandwidth is unlimited (0)
        p.window_size = if p.incoming_bandwidth == 0 {
            MAX_WINDOW
        } else {
            ((p.incoming_bandwidth / 65536) * MIN_WINDOW).clamp(MIN_WINDOW, MAX_WINDOW)
        };
        let window = MAX_WINDOW.min(be32(cmd, 12)).clamp(MIN_WINDOW, MAX_WINDOW);

        let mut w = vec![CMD_VERIFY_CONNECT | FLAG_ACK, 0xFF, 0, 0];
        w.extend_from_slice(&p.incoming_peer_id.to_be_bytes());
        w.push(incoming);
        w.push(outgoing);
        for v in [p.mtu, window, channel_count as u32, 0, 0, p.throttle_interval, p.throttle_accel, p.throttle_decel] {
            w.extend_from_slice(&v.to_be_bytes());
        }
        w.extend_from_slice(&connect_id);
        p.queue_outgoing(w, None, 0, 0);
        Some(i)
    }

    fn handle_verify_connect(&mut self, i: usize, cmd: &[u8]) -> bool {
        if self.peers[i].state != PeerState::Connecting {
            return true;
        }
        let p = &self.peers[i];
        let channel_count = be32(cmd, 16) as usize;
        if !(1..=MAX_CHANNELS).contains(&channel_count)
            || be32(cmd, 28) != p.throttle_interval
            || be32(cmd, 32) != p.throttle_accel
            || be32(cmd, 36) != p.throttle_decel
            || cmd[40..44] != p.connect_id
        {
            self.peers[i].event_data = 0;
            self.dispatch_state(i, PeerState::Zombie);
            return false;
        }
        let p = &mut self.peers[i];
        p.remove_sent_reliable(1, 0xFF);
        if channel_count < p.channels.len() {
            p.channels.truncate(channel_count);
        }
        p.outgoing_peer_id = be16(cmd, 4);
        p.incoming_session = cmd[6];
        p.outgoing_session = cmd[7];
        let mtu = be32(cmd, 8).clamp(MIN_MTU, MAX_MTU);
        if mtu < p.mtu {
            p.mtu = mtu;
        }
        let window = be32(cmd, 12).clamp(MIN_WINDOW, MAX_WINDOW);
        if window < p.window_size {
            p.window_size = window;
        }
        p.incoming_bandwidth = be32(cmd, 20);
        p.outgoing_bandwidth = be32(cmd, 24);
        self.notify_connect(i);
        true
    }

    fn handle_disconnect(&mut self, i: usize, cmd: &[u8]) -> bool {
        let st = self.peers[i].state;
        if matches!(st, PeerState::Disconnected | PeerState::Zombie | PeerState::AcknowledgingDisconnect) {
            return true;
        }
        {
            let p = &mut self.peers[i];
            let keep_channels = std::mem::take(&mut p.channels);
            p.reset_queues();
            p.channels = keep_channels;
        }
        self.dispatch_queue.retain(|&q| q != i);
        if matches!(st, PeerState::ConnectionSucceeded | PeerState::Disconnecting | PeerState::Connecting) {
            self.dispatch_state(i, PeerState::Zombie);
        } else if !matches!(st, PeerState::Connected | PeerState::DisconnectLater) {
            self.reset_peer(i);
        } else if cmd[0] & FLAG_ACK != 0 {
            self.peers[i].state = PeerState::AcknowledgingDisconnect;
        } else {
            self.dispatch_state(i, PeerState::Zombie);
        }
        if self.peers[i].state != PeerState::Disconnected {
            self.peers[i].event_data = be32(cmd, 4);
        }
        true
    }

    fn handle_ack(&mut self, i: usize, cmd: &[u8]) -> bool {
        let st = self.peers[i].state;
        if st == PeerState::Disconnected || st == PeerState::Zombie {
            return true;
        }
        let now = self.service_time;
        let mut received = be16(cmd, 6) as u32 | (now & 0xFFFF_0000);
        if (received & 0x8000) > (now & 0x8000) {
            received = received.wrapping_sub(0x10000);
        }
        if time_less(now, received) {
            return true;
        }
        let p = &mut self.peers[i];
        p.last_receive_time = now;
        p.earliest_timeout = 0;
        let rtt = time_diff(now, received);
        p.rtt_variance -= p.rtt_variance / 4;
        if rtt >= p.rtt {
            p.rtt += (rtt - p.rtt) / 8;
            p.rtt_variance += (rtt - p.rtt) / 4;
        } else {
            p.rtt -= (p.rtt - rtt) / 8;
            p.rtt_variance += (p.rtt - rtt) / 4;
        }
        if p.rtt < p.lowest_rtt {
            p.lowest_rtt = p.rtt;
        }
        if p.rtt_variance > p.highest_rtt_variance {
            p.highest_rtt_variance = p.rtt_variance;
        }
        if p.packet_throttle_epoch == 0 || time_diff(now, p.packet_throttle_epoch) >= p.throttle_interval {
            p.last_rtt = p.lowest_rtt;
            p.last_rtt_variance = p.highest_rtt_variance;
            p.lowest_rtt = p.rtt;
            p.highest_rtt_variance = p.rtt_variance;
            p.packet_throttle_epoch = now;
        }
        let number = p.remove_sent_reliable(be16(cmd, 4), cmd[1]);
        match p.state {
            PeerState::AcknowledgingConnect => {
                if number != CMD_VERIFY_CONNECT {
                    return false;
                }
                self.notify_connect(i);
            }
            PeerState::Disconnecting => {
                if number != CMD_DISCONNECT {
                    return false;
                }
                self.notify_disconnect(i, false);
            }
            PeerState::DisconnectLater => {
                if p.out_reliable.is_empty() && p.out_unreliable.is_empty() && p.sent_reliable.is_empty() {
                    let d = p.event_data;
                    self.disconnect(i, d);
                }
            }
            _ => {}
        }
        true
    }

    /// The five send commands: window checks, unsequenced window, fragment assembly, then queueing.
    fn handle_send(&mut self, i: usize, number: u8, cmd: &[u8], payload: &[u8]) -> bool {
        let ok = self.handle_send_inner(i, number, cmd, payload);
        if !self.peers[i].dispatched.is_empty() {
            self.mark_dispatch(i);
        }
        ok
    }

    fn handle_send_inner(&mut self, i: usize, number: u8, cmd: &[u8], payload: &[u8]) -> bool {
        let max_packet = self.max_packet_size;
        let max_waiting = self.max_waiting_data;
        let p = &mut self.peers[i];
        let channel = cmd[1] as usize;
        if channel >= p.channels.len() || !matches!(p.state, PeerState::Connected | PeerState::DisconnectLater) {
            return false;
        }
        let rseq = be16(cmd, 2);
        match number {
            CMD_SEND_RELIABLE => !matches!(queue_incoming(p, cmd[0], channel, rseq, 0, payload.to_vec(), 0, max_waiting), Queued::Error),
            CMD_SEND_UNRELIABLE => {
                let useq = be16(cmd, 4);
                !matches!(queue_incoming(p, cmd[0], channel, rseq, useq, payload.to_vec(), 0, max_waiting), Queued::Error)
            }
            CMD_SEND_UNSEQUENCED => {
                let mut group = be16(cmd, 4) as u32;
                let index = group % UNSEQ_WINDOW_SIZE;
                if group < p.incoming_unseq_group as u32 {
                    group += 0x10000;
                }
                if group >= p.incoming_unseq_group as u32 + FREE_UNSEQ_WINDOWS * UNSEQ_WINDOW_SIZE {
                    return true;
                }
                group &= 0xFFFF;
                if group - index != p.incoming_unseq_group as u32 {
                    p.incoming_unseq_group = (group - index) as u16;
                    p.unseq_window = [0; (UNSEQ_WINDOW_SIZE / 32) as usize];
                } else if p.unseq_window[(index / 32) as usize] & (1 << (index % 32)) != 0 {
                    return true;
                }
                if matches!(queue_incoming(p, cmd[0], channel, 0, 0, payload.to_vec(), 0, max_waiting), Queued::Error) {
                    return false;
                }
                p.unseq_window[(index / 32) as usize] |= 1 << (index % 32);
                true
            }
            _ => {
                // fragments
                let reliable = number == CMD_SEND_FRAGMENT;
                let start_seq = be16(cmd, 4);
                let count = be32(cmd, 8);
                let fnum = be32(cmd, 12);
                let total = be32(cmd, 16);
                let foff = be32(cmd, 20);
                let mut flen = payload.len() as u32;
                let chan = &p.channels[channel];
                let seq_for_window = if reliable { start_seq } else { rseq };
                let mut w = seq_for_window / RELIABLE_WINDOW_SIZE;
                let cw = chan.in_reliable_seq / RELIABLE_WINDOW_SIZE;
                if seq_for_window < chan.in_reliable_seq {
                    w += RELIABLE_WINDOWS;
                }
                if w < cw || w >= cw + FREE_RELIABLE_WINDOWS - 1 {
                    return true;
                }
                if !reliable && rseq == chan.in_reliable_seq && start_seq <= chan.in_unreliable_seq {
                    return true;
                }
                if (!reliable && flen == 0)
                    || count > MAX_FRAGMENTS
                    || fnum >= count
                    || total as usize > max_packet
                    || (!reliable && total < count)
                    || foff >= total
                    || flen > total - foff
                {
                    return false;
                }
                // find the fragment's start command, scanning back from the end
                let in_rseq = chan.in_reliable_seq;
                let list = if reliable { &chan.in_reliable } else { &chan.in_unreliable };
                let mut found = None;
                for (idx, c) in list.iter().enumerate().rev() {
                    let key = if reliable { start_seq } else { rseq };
                    if key >= in_rseq {
                        if c.reliable_seq < in_rseq {
                            continue;
                        }
                    } else if c.reliable_seq >= in_rseq {
                        break;
                    }
                    if reliable {
                        if c.reliable_seq <= start_seq {
                            if c.reliable_seq < start_seq {
                                break;
                            }
                            if c.command & CMD_MASK != CMD_SEND_FRAGMENT || total as usize != c.data.len() || count != c.fragment_count {
                                return false;
                            }
                            found = Some(idx);
                            break;
                        }
                    } else {
                        if c.reliable_seq < rseq {
                            break;
                        }
                        if c.reliable_seq > rseq {
                            continue;
                        }
                        if c.unreliable_seq <= start_seq {
                            if c.unreliable_seq < start_seq {
                                break;
                            }
                            if c.command & CMD_MASK != CMD_SEND_UNRELIABLE_FRAGMENT || total as usize != c.data.len() || count != c.fragment_count {
                                return false;
                            }
                            found = Some(idx);
                            break;
                        }
                    }
                }
                let idx = match found {
                    Some(x) => x,
                    None => {
                        let (qr, qu) = if reliable { (start_seq, 0) } else { (rseq, start_seq) };
                        // check the cap before allocating the reassembly buffer
                        if p.waiting_data() + total as usize > max_waiting {
                            return false;
                        }
                        if !matches!(queue_incoming(p, cmd[0], channel, qr, qu, vec![0; total as usize], count, max_waiting), Queued::Stored) {
                            return false;
                        }
                        // find it again: dispatching may have moved the list
                        let chan = &p.channels[channel];
                        let list = if reliable { &chan.in_reliable } else { &chan.in_unreliable };
                        match list.iter().position(|c| {
                            c.command & CMD_MASK == number && c.reliable_seq == qr && c.unreliable_seq == qu && c.fragment_count == count && c.fragments_remaining > 0
                        }) {
                            Some(x) => x,
                            None => return true,
                        }
                    }
                };
                let chan = &mut p.channels[channel];
                let list = if reliable { &mut chan.in_reliable } else { &mut chan.in_unreliable };
                let c = &mut list[idx];
                if c.fragments[(fnum / 32) as usize] & (1 << (fnum % 32)) == 0 {
                    c.fragments_remaining -= 1;
                    c.fragments[(fnum / 32) as usize] |= 1 << (fnum % 32);
                    if foff + flen > c.data.len() as u32 {
                        flen = c.data.len() as u32 - foff;
                    }
                    c.data[foff as usize..(foff + flen) as usize].copy_from_slice(&payload[..flen as usize]);
                    if c.fragments_remaining == 0 {
                        if reliable {
                            p.dispatch_reliable(channel);
                        } else {
                            p.dispatch_unreliable(channel);
                        }
                    }
                }
                true
            }
        }
    }

    // ---- sending ----

    fn send_outgoing(&mut self, check_timeouts: bool) -> io::Result<()> {
        let mut continue_sending = true;
        while continue_sending {
            continue_sending = false;
            for i in 0..self.peers.len() {
                let st = self.peers[i].state;
                if st == PeerState::Disconnected || st == PeerState::Zombie {
                    continue;
                }
                let mut out = PacketBuilder { bytes: vec![0; HEADER_SIZE], commands: 0, buffers: 1, sent_time: false };
                if !self.peers[i].acks.is_empty() {
                    continue_sending |= self.send_acks(i, &mut out);
                }
                if check_timeouts
                    && !self.peers[i].sent_reliable.is_empty()
                    && time_ge(self.service_time, self.peers[i].next_timeout)
                    && self.check_timeouts(i)
                {
                    continue;
                }
                let now = self.service_time;
                let can_ping = self.peers[i].out_reliable.is_empty() || {
                    let (cp, more) = self.send_reliable(i, &mut out);
                    continue_sending |= more;
                    cp
                };
                {
                    let p = &self.peers[i];
                    if can_ping
                        && p.sent_reliable.is_empty()
                        && time_diff(now, p.last_receive_time) >= p.ping_interval
                        && p.mtu as usize >= out.bytes.len().max(HEADER_SIZE) + COMMAND_SIZES[CMD_PING as usize]
                        && p.state == PeerState::Connected
                    {
                        self.peers[i].queue_outgoing(vec![CMD_PING | FLAG_ACK, 0xFF, 0, 0], None, 0, 0);
                        let (_, more) = self.send_reliable(i, &mut out);
                        continue_sending |= more;
                    }
                }
                if !self.peers[i].out_unreliable.is_empty() {
                    continue_sending |= self.send_unreliable(i, &mut out);
                }
                if out.commands == 0 {
                    continue;
                }
                let p = &mut self.peers[i];
                if p.packet_loss_epoch == 0 {
                    p.packet_loss_epoch = now;
                } else if time_diff(now, p.packet_loss_epoch) >= PACKET_LOSS_INTERVAL && p.packets_sent > 0 {
                    let loss = (p.packets_lost as u64 * PACKET_LOSS_SCALE as u64 / p.packets_sent as u64) as u32;
                    p.packet_loss_variance -= p.packet_loss_variance / 4;
                    if loss >= p.packet_loss {
                        p.packet_loss += (loss - p.packet_loss) / 8;
                        p.packet_loss_variance += (loss - p.packet_loss) / 4;
                    } else {
                        p.packet_loss -= (p.packet_loss - loss) / 8;
                        p.packet_loss_variance += (p.packet_loss - loss) / 4;
                    }
                    p.packet_loss_epoch = now;
                    p.packets_sent = 0;
                    p.packets_lost = 0;
                }
                let mut flags = 0u16;
                let packet: Vec<u8> = if out.sent_time {
                    flags |= HEADER_FLAG_SENT_TIME;
                    put16(&mut out.bytes, 2, (now & 0xFFFF) as u16);
                    out.bytes
                } else {
                    let mut b = out.bytes;
                    b.remove(2);
                    b.remove(2);
                    b
                };
                let mut packet = packet;
                if p.outgoing_peer_id < MAX_PEER_ID {
                    flags |= (p.outgoing_session as u16) << HEADER_SESSION_SHIFT;
                }
                put16(&mut packet, 0, p.outgoing_peer_id | flags);
                p.last_send_time = now;
                let Some(addr) = p.address else { continue };
                let (sock, addr) = match addr {
                    SocketAddr::V4(a) if self.sock4.is_none() => (self.sock6.as_ref(), SocketAddr::from((a.ip().to_ipv6_mapped(), a.port()))),
                    SocketAddr::V4(_) => (self.sock4.as_ref(), addr),
                    SocketAddr::V6(_) => (self.sock6.as_ref(), addr),
                };
                if let Some(s) = sock {
                    match s.send_to(&packet, addr) {
                        Ok(_) => {}
                        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns true when more acknowledgements are waiting (continueSending).
    fn send_acks(&mut self, i: usize, out: &mut PacketBuilder) -> bool {
        let mut zombie = false;
        let p = &mut self.peers[i];
        let mut more = false;
        while let Some(a) = p.acks.front() {
            if out.commands >= MAX_PACKET_COMMANDS || out.buffers >= 1 + 2 * MAX_PACKET_COMMANDS || (p.mtu as usize) < out.bytes.len() + 8 {
                more = true;
                break;
            }
            let mut c = [CMD_ACK, a.channel, 0, 0, 0, 0, 0, 0];
            put16(&mut c, 2, a.reliable_seq);
            put16(&mut c, 4, a.reliable_seq);
            put16(&mut c, 6, a.sent_time);
            out.bytes.extend_from_slice(&c);
            out.commands += 1;
            out.buffers += 1;
            if a.command & CMD_MASK == CMD_DISCONNECT {
                zombie = true;
            }
            p.acks.pop_front();
        }
        if zombie {
            self.dispatch_state(i, PeerState::Zombie);
        }
        more
    }

    /// Returns (can ping, more to send).
    fn send_reliable(&mut self, i: usize, out: &mut PacketBuilder) -> (bool, bool) {
        let now = self.service_time;
        let p = &mut self.peers[i];
        let (mut window_exceeded, mut window_wrap, mut can_ping, mut more) = (false, false, true, false);
        let mut idx = 0;
        while idx < p.out_reliable.len() {
            let c = &p.out_reliable[idx];
            let ch = c.channel() as usize;
            let rw = c.reliable_seq / RELIABLE_WINDOW_SIZE;
            if ch < p.channels.len() {
                let chan = &p.channels[ch];
                let free_mask: u32 = (1 << FREE_RELIABLE_WINDOWS) - 1;
                let used = chan.used_reliable_windows as u32;
                if !window_wrap
                    && c.send_attempts < 1
                    && c.reliable_seq % RELIABLE_WINDOW_SIZE == 0
                    && (chan.reliable_windows[((rw + RELIABLE_WINDOWS - 1) % RELIABLE_WINDOWS) as usize] >= RELIABLE_WINDOW_SIZE
                        || used & (((free_mask << rw) | (free_mask >> (RELIABLE_WINDOWS - rw))) & 0xFFFF) != 0)
                {
                    window_wrap = true;
                }
                if window_wrap {
                    idx += 1;
                    continue;
                }
            }
            if c.packet.is_some() {
                if !window_exceeded {
                    let window = (p.packet_throttle * p.window_size) / THROTTLE_SCALE;
                    if p.reliable_in_transit + c.frag_len as u32 > window.max(p.mtu) {
                        window_exceeded = true;
                    }
                }
                if window_exceeded {
                    idx += 1;
                    continue;
                }
            }
            can_ping = false;
            let size = COMMAND_SIZES[(c.command() & CMD_MASK) as usize];
            let room = (p.mtu as usize).saturating_sub(out.bytes.len());
            if out.commands >= MAX_PACKET_COMMANDS
                || out.buffers + 1 >= 1 + 2 * MAX_PACKET_COMMANDS
                || room < size
                || (c.packet.is_some() && (room as u16) < (size as u16).wrapping_add(c.frag_len))
            {
                more = true;
                break;
            }
            let mut c = p.out_reliable.remove(idx).unwrap();
            if ch < p.channels.len() && c.send_attempts < 1 {
                let chan = &mut p.channels[ch];
                chan.used_reliable_windows |= 1 << rw;
                chan.reliable_windows[rw as usize] += 1;
            }
            c.send_attempts += 1;
            if c.rtt_timeout == 0 {
                c.rtt_timeout = p.rtt + 4 * p.rtt_variance;
                c.rtt_timeout_limit = p.timeout_limit * c.rtt_timeout;
            }
            if p.sent_reliable.is_empty() {
                p.next_timeout = now.wrapping_add(c.rtt_timeout);
            }
            c.sent_time = now;
            out.bytes.extend_from_slice(&c.wire);
            out.sent_time = true;
            out.commands += 1;
            out.buffers += 1;
            if let Some(pk) = &c.packet {
                let o = c.frag_offset as usize;
                out.bytes.extend_from_slice(&pk[o..o + c.frag_len as usize]);
                out.buffers += 1;
                p.reliable_in_transit += c.frag_len as u32;
            }
            p.packets_sent += 1;
            p.sent_reliable.push_back(c);
        }
        (can_ping, more)
    }

    /// Returns true when more is waiting.
    fn send_unreliable(&mut self, i: usize, out: &mut PacketBuilder) -> bool {
        let p = &mut self.peers[i];
        let mut more = false;
        while let Some(c) = p.out_unreliable.front() {
            let size = COMMAND_SIZES[(c.command() & CMD_MASK) as usize];
            let room = (p.mtu as usize).saturating_sub(out.bytes.len());
            if out.commands >= MAX_PACKET_COMMANDS
                || out.buffers + 1 >= 1 + 2 * MAX_PACKET_COMMANDS
                || room < size
                || (c.packet.is_some() && room < size + c.frag_len as usize)
            {
                more = true;
                break;
            }
            let c = p.out_unreliable.pop_front().unwrap();
            out.bytes.extend_from_slice(&c.wire);
            out.commands += 1;
            out.buffers += 1;
            if let Some(pk) = &c.packet {
                let o = c.frag_offset as usize;
                out.bytes.extend_from_slice(&pk[o..o + c.frag_len as usize]);
                out.buffers += 1;
            }
        }
        if p.state == PeerState::DisconnectLater && p.out_reliable.is_empty() && p.out_unreliable.is_empty() && p.sent_reliable.is_empty() {
            let d = p.event_data;
            self.disconnect(i, d);
        }
        more
    }

    /// enet_protocol_check_timeouts; true when the peer timed out.
    fn check_timeouts(&mut self, i: usize) -> bool {
        let now = self.service_time;
        let p = &mut self.peers[i];
        let mut requeue = Vec::new();
        let mut idx = 0;
        while idx < p.sent_reliable.len() {
            let c = &p.sent_reliable[idx];
            if time_diff(now, c.sent_time) < c.rtt_timeout {
                idx += 1;
                continue;
            }
            if p.earliest_timeout == 0 || time_less(c.sent_time, p.earliest_timeout) {
                p.earliest_timeout = c.sent_time;
            }
            if p.earliest_timeout != 0
                && (time_diff(now, p.earliest_timeout) >= p.timeout_max
                    || (c.rtt_timeout >= c.rtt_timeout_limit && time_diff(now, p.earliest_timeout) >= p.timeout_min))
            {
                self.notify_disconnect(i, true);
                return true;
            }
            let mut c = p.sent_reliable.remove(idx).unwrap();
            if c.packet.is_some() {
                p.reliable_in_transit = p.reliable_in_transit.saturating_sub(c.frag_len as u32);
            }
            p.packets_lost += 1;
            c.rtt_timeout = p.rtt + 4 * p.rtt_variance;
            c.rtt_timeout_limit = p.timeout_limit * c.rtt_timeout;
            requeue.push(c);
            if idx == 0 {
                if let Some(front) = p.sent_reliable.front() {
                    p.next_timeout = front.sent_time.wrapping_add(front.rtt_timeout);
                }
            }
        }
        // back to the head of the outgoing queue, in their original order
        for c in requeue.into_iter().rev() {
            p.out_reliable.push_front(c);
        }
        false
    }
}

struct PacketBuilder {
    bytes: Vec<u8>,
    commands: usize,
    buffers: usize,
    sent_time: bool,
}

/// IPv4-mapped IPv6 addresses (from a dual-stack peer) are the IPv4 address they carry.
fn normalize(a: SocketAddr) -> SocketAddr {
    if let SocketAddr::V6(v6) = a {
        if let Some(v4) = v6.ip().to_ipv4_mapped() {
            return SocketAddr::from((v4, v6.port()));
        }
    }
    a
}

/// enet_peer_queue_incoming_command
fn queue_incoming(p: &mut Peer, command: u8, ch: usize, rseq: u16, useq: u16, data: Vec<u8>, fragment_count: u32, max_waiting: usize) -> Queued {
    let number = command & CMD_MASK;
    let discard = |fc: u32| if fc > 0 { Queued::Error } else { Queued::Discarded };
    if p.state == PeerState::DisconnectLater {
        return discard(fragment_count);
    }
    let chan = &p.channels[ch];
    if number != CMD_SEND_UNSEQUENCED {
        let mut rw = rseq / RELIABLE_WINDOW_SIZE;
        let cw = chan.in_reliable_seq / RELIABLE_WINDOW_SIZE;
        if rseq < chan.in_reliable_seq {
            rw += RELIABLE_WINDOWS;
        }
        if rw < cw || rw >= cw + FREE_RELIABLE_WINDOWS - 1 {
            return discard(fragment_count);
        }
    }
    let in_rseq = chan.in_reliable_seq;
    let reliable_list = matches!(number, CMD_SEND_FRAGMENT | CMD_SEND_RELIABLE);
    let insert_at = match number {
        CMD_SEND_FRAGMENT | CMD_SEND_RELIABLE => {
            if rseq == in_rseq {
                return discard(fragment_count);
            }
            let mut at = 0;
            for (i, c) in chan.in_reliable.iter().enumerate().rev() {
                if rseq >= in_rseq {
                    if c.reliable_seq < in_rseq {
                        continue;
                    }
                } else if c.reliable_seq >= in_rseq {
                    at = i + 1;
                    break;
                }
                if c.reliable_seq <= rseq {
                    if c.reliable_seq < rseq {
                        at = i + 1;
                        break;
                    }
                    return discard(fragment_count);
                }
            }
            at
        }
        CMD_SEND_UNRELIABLE | CMD_SEND_UNRELIABLE_FRAGMENT => {
            if rseq == in_rseq && useq <= chan.in_unreliable_seq {
                return discard(fragment_count);
            }
            let mut at = 0;
            for (i, c) in chan.in_unreliable.iter().enumerate().rev() {
                if rseq >= in_rseq {
                    if c.reliable_seq < in_rseq {
                        continue;
                    }
                } else if c.reliable_seq >= in_rseq {
                    at = i + 1;
                    break;
                }
                if c.reliable_seq < rseq {
                    at = i + 1;
                    break;
                }
                if c.reliable_seq > rseq {
                    continue;
                }
                if c.unreliable_seq <= useq {
                    if c.unreliable_seq < useq {
                        at = i + 1;
                        break;
                    }
                    return discard(fragment_count);
                }
            }
            at
        }
        // enet_list_insert(enet_list_next(end)) = the front
        CMD_SEND_UNSEQUENCED => 0,
        _ => return discard(fragment_count),
    };
    if p.waiting_data() + data.len() > max_waiting {
        return Queued::Error;
    }
    let cmd = InCmd {
        command,
        reliable_seq: rseq,
        unreliable_seq: useq,
        fragment_count,
        fragments_remaining: fragment_count,
        fragments: vec![0; ((fragment_count + 31) / 32) as usize],
        data,
        flagged: false,
    };
    let chan = &mut p.channels[ch];
    if reliable_list {
        chan.in_reliable.insert(insert_at, cmd);
        p.dispatch_reliable(ch);
    } else {
        chan.in_unreliable.insert(insert_at, cmd);
        p.dispatch_unreliable(ch);
    }
    Queued::Stored
}

pub mod rawpeer;

#[cfg(test)]
mod tests;
