//! UPnP port forwarding (IGD: WANIPConnection / WANPPPConnection) on std sockets, for servers and clients behind
//! a home router. Discovery is SSDP (an M-SEARCH to 239.255.255.250:1900), the router's description is fetched
//! over HTTP, and mappings are added and removed with SOAP calls. Nothing here is needed to play: when no router
//! answers, or it has UPnP turned off, the game goes on without a mapping.
//!
//! `Forward::start` does all of it on a background thread so a slow or silent router never stalls the game, and
//! removes its mappings again when dropped.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SSDP_ADDR: &str = "239.255.255.250:1900";
const SEARCH_TARGETS: [&str; 4] = [
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
    "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];
const SERVICES: [&str; 3] = [
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];
const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether a mapping helps when talking to `peer`: only for internet addresses (not loopback, LAN or link-local).
pub fn worth_forwarding(peer: &SocketAddr) -> bool {
    match peer {
        SocketAddr::V4(a) => {
            let ip = a.ip();
            !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
                || ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64)
        }
        SocketAddr::V6(_) => false, // IPv6 has no NAT to open
    }
}

/// Transport of a mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Tcp,
    Udp,
}

impl Proto {
    fn name(self) -> &'static str {
        match self {
            Proto::Tcp => "TCP",
            Proto::Udp => "UDP",
        }
    }
}

fn err(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg.into())
}

/// A router found by discovery: where to send SOAP calls, and our address as the router sees it.
#[derive(Clone, Debug)]
pub struct Gateway {
    pub host: SocketAddr,
    pub control_path: String,
    pub service: String,
    pub local_ip: Ipv4Addr,
}

/// Finds a router by SSDP multicast.
pub fn discover(timeout: Duration) -> io::Result<Gateway> {
    discover_via(SSDP_ADDR, timeout)
}

/// SSDP search sent to `ssdp` (multicast normally; tests use a unicast responder).
pub fn discover_via(ssdp: &str, timeout: Duration) -> io::Result<Gateway> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_multicast_ttl_v4(2).ok();
    let target = ssdp.to_socket_addrs()?.next().ok_or_else(|| err("bad ssdp address"))?;
    for st in SEARCH_TARGETS {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nST: {st}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\n\r\n"
        );
        sock.send_to(msg.as_bytes(), target)?;
    }
    let end = Instant::now() + timeout;
    let mut buf = [0u8; 2048];
    let mut tried = Vec::new();
    let mut last_err = err("no UPnP router answered");
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if left.is_zero() {
            break;
        }
        sock.set_read_timeout(Some(left))?;
        let n = match sock.recv_from(&mut buf) {
            Ok((n, _)) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => break,
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&buf[..n]);
        let Some(location) = header(&text, "location") else { continue };
        if tried.contains(&location) {
            continue;
        }
        tried.push(location.clone());
        match from_location(&location) {
            Ok(g) => return Ok(g),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Reads a router description and picks its WAN connection service.
pub fn from_location(location: &str) -> io::Result<Gateway> {
    let (host, path) = parse_url(location)?;
    let (body, local_ip) = http(host, "GET", &path, &[], "")?;
    let base = tag(&body, "URLBase").map(|s| s.trim().to_string());
    for want in SERVICES {
        let mut rest = body.as_str();
        while let Some(i) = rest.find("<service>") {
            let block_end = rest[i..].find("</service>").map(|e| i + e).unwrap_or(rest.len());
            let block = &rest[i..block_end];
            rest = &rest[block_end..];
            if tag(block, "serviceType").map(str::trim) != Some(want) {
                continue;
            }
            let Some(control) = tag(block, "controlURL") else { continue };
            let control = control.trim();
            let (chost, cpath) = if control.starts_with("http://") {
                parse_url(control)?
            } else if let Some(b) = &base {
                let (bh, bp) = parse_url(b)?;
                (bh, join_path(&bp, control))
            } else {
                (host, join_path(&path, control))
            };
            return Ok(Gateway { host: chost, control_path: cpath, service: want.to_string(), local_ip });
        }
    }
    Err(err("router has no WAN connection service"))
}

impl Gateway {
    fn soap(&self, action: &str, args: &[(&str, String)]) -> io::Result<String> {
        let mut inner = String::new();
        for (k, v) in args {
            inner.push_str(&format!("<{k}>{}</{k}>", xml_escape(v)));
        }
        let body = format!(
            "<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{svc}\">\
             {inner}</u:{action}></s:Body></s:Envelope>\r\n",
            svc = self.service
        );
        let soap_action = format!("\"{}#{action}\"", self.service);
        let (resp, _) = http(
            self.host,
            "POST",
            &self.control_path,
            &[("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPAction", &soap_action)],
            &body,
        )?;
        if resp.contains("Fault>") {
            let code = tag(&resp, "errorCode").unwrap_or("?").trim().to_string();
            let desc = tag(&resp, "errorDescription").unwrap_or("").trim().to_string();
            return Err(err(format!("UPnP error {code} {desc}")));
        }
        Ok(resp)
    }

    /// The router's public address.
    pub fn external_ip(&self) -> io::Result<String> {
        let r = self.soap("GetExternalIPAddress", &[])?;
        tag(&r, "NewExternalIPAddress").map(|s| s.trim().to_string()).ok_or_else(|| err("no external address"))
    }

    /// Forwards `external` on the router to `internal` on this machine. Routers that only allow permanent
    /// mappings (error 725) get lease 0.
    pub fn add(&self, proto: Proto, external: u16, internal: u16, desc: &str, lease_secs: u32) -> io::Result<()> {
        let args = |lease: u32| {
            vec![
                ("NewRemoteHost", String::new()),
                ("NewExternalPort", external.to_string()),
                ("NewProtocol", proto.name().to_string()),
                ("NewInternalPort", internal.to_string()),
                ("NewInternalClient", self.local_ip.to_string()),
                ("NewEnabled", "1".to_string()),
                ("NewPortMappingDescription", desc.to_string()),
                ("NewLeaseDuration", lease.to_string()),
            ]
        };
        match self.soap("AddPortMapping", &args(lease_secs)) {
            Err(e) if lease_secs != 0 && e.to_string().contains("error 725") => {
                self.soap("AddPortMapping", &args(0)).map(|_| ())
            }
            r => r.map(|_| ()),
        }
    }

    /// Removes a mapping added by `add`.
    pub fn remove(&self, proto: Proto, external: u16) -> io::Result<()> {
        self.soap(
            "DeletePortMapping",
            &[
                ("NewRemoteHost", String::new()),
                ("NewExternalPort", external.to_string()),
                ("NewProtocol", proto.name().to_string()),
            ],
        )
        .map(|_| ())
    }
}

/// What a background forward has done so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForwardState {
    Searching,
    /// Mapped; the router's public address if it told us.
    Open(Option<String>),
    /// No router, UPnP off, or the router refused; the text says why.
    Failed(String),
}

/// Port mappings kept for as long as this value lives (renewed before the lease runs out, removed on drop).
pub struct Forward {
    state: Arc<Mutex<ForwardState>>,
    stop: Arc<Mutex<bool>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

const LEASE_SECS: u32 = 3600;

impl Forward {
    /// Starts discovery and mapping of `ports` (same external and internal port) on a background thread.
    pub fn start(ports: Vec<(Proto, u16)>, desc: &str) -> Forward {
        Self::start_with(ports, desc, None)
    }

    /// Same, against a known router description URL (tests, or a user setting) instead of SSDP.
    pub fn start_with(ports: Vec<(Proto, u16)>, desc: &str, location: Option<String>) -> Forward {
        let state = Arc::new(Mutex::new(ForwardState::Searching));
        let stop = Arc::new(Mutex::new(false));
        let (st, sp, desc) = (state.clone(), stop.clone(), desc.to_string());
        let worker = std::thread::spawn(move || {
            let found = match &location {
                Some(l) => from_location(l),
                None => discover(Duration::from_secs(3)),
            };
            let gw = match found {
                Ok(g) => g,
                Err(e) => {
                    *st.lock().unwrap() = ForwardState::Failed(e.to_string());
                    return;
                }
            };
            let map_all = || -> io::Result<()> {
                for &(p, port) in &ports {
                    gw.add(p, port, port, &desc, LEASE_SECS)?;
                }
                Ok(())
            };
            if let Err(e) = map_all() {
                *st.lock().unwrap() = ForwardState::Failed(e.to_string());
                return;
            }
            *st.lock().unwrap() = ForwardState::Open(gw.external_ip().ok());
            // renew at half the lease; stop checks every 200 ms
            let mut renew = Instant::now() + Duration::from_secs(LEASE_SECS as u64 / 2);
            while !*sp.lock().unwrap() {
                std::thread::sleep(Duration::from_millis(200));
                if Instant::now() >= renew {
                    let _ = map_all();
                    renew = Instant::now() + Duration::from_secs(LEASE_SECS as u64 / 2);
                }
            }
            for &(p, port) in &ports {
                let _ = gw.remove(p, port);
            }
        });
        Forward { state, stop, worker: Some(worker) }
    }

    pub fn state(&self) -> ForwardState {
        self.state.lock().unwrap().clone()
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        *self.stop.lock().unwrap() = true;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

// ---- small HTTP/URL/XML helpers ----

fn header(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

/// Text between `<name>`/`<x:name>` and its closing tag.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = xml[from..].find('<').map(|i| i + from) {
        let close = xml[i..].find('>')? + i;
        let t = &xml[i + 1..close];
        let local = t.rsplit(':').next().unwrap_or(t);
        if !t.starts_with('/') && local.split_whitespace().next() == Some(name) {
            let start = close + 1;
            let end = xml[start..].find("</").map(|e| start + e)?;
            return Some(&xml[start..end]);
        }
        from = close + 1;
    }
    None
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn parse_url(url: &str) -> io::Result<(SocketAddr, String)> {
    let rest = url.strip_prefix("http://").ok_or_else(|| err(format!("not an http url: {url}")))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let hp = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
    let addr = hp.to_socket_addrs()?.find(|a| a.is_ipv4()).ok_or_else(|| err("bad host"))?;
    Ok((addr, path))
}

fn join_path(base: &str, rel: &str) -> String {
    if rel.starts_with('/') {
        return rel.to_string();
    }
    match base.rfind('/') {
        Some(i) => format!("{}{}", &base[..=i], rel),
        None => format!("/{rel}"),
    }
}

/// One HTTP/1.1 request; returns the body and our local IPv4 address on that connection.
fn http(host: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> io::Result<(String, Ipv4Addr)> {
    let mut s = TcpStream::connect_timeout(&host, IO_TIMEOUT)?;
    s.set_read_timeout(Some(IO_TIMEOUT))?;
    s.set_write_timeout(Some(IO_TIMEOUT))?;
    let local_ip = match s.local_addr()? {
        SocketAddr::V4(a) => *a.ip(),
        _ => return Err(err("router is not IPv4")),
    };
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes())?;
    let mut raw = Vec::new();
    s.take(1 << 20).read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, rest) = text.split_once("\r\n\r\n").ok_or_else(|| err("bad HTTP reply"))?;
    let status = head.lines().next().unwrap_or("");
    let body = if header(head, "transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        unchunk(rest)
    } else {
        rest.to_string()
    };
    // SOAP faults come with status 500 and are read by the caller
    if !status.contains(" 200") && !status.contains(" 500") {
        return Err(err(format!("HTTP {status}")));
    }
    Ok((body, local_ip))
}

fn unchunk(mut s: &str) -> String {
    let mut out = String::new();
    while let Some((size, rest)) = s.split_once("\r\n") {
        let n = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if n == 0 || rest.len() < n {
            break;
        }
        out.push_str(&rest[..n]);
        s = rest[n..].trim_start_matches("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A fake router: an HTTP server with a description and a SOAP control URL that records calls.
    fn fake_router(calls: Arc<Mutex<Vec<String>>>, refuse_leases: bool) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut buf = vec![0u8; 8192];
                let mut got = Vec::new();
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let t = String::from_utf8_lossy(&got).to_string();
                    if let Some((h, b)) = t.split_once("\r\n\r\n") {
                        let len = header(h, "content-length").and_then(|v| v.parse().ok()).unwrap_or(0usize);
                        if b.len() >= len {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&got).to_string();
                let (code, body) = if req.starts_with("GET /desc.xml") {
                    ("200 OK", "<root><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/l3</controlURL></service>\
                      <service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>ctl/IPConn</controlURL></service></serviceList></device></root>".to_string())
                } else if req.contains("#AddPortMapping") && refuse_leases && !req.contains("<NewLeaseDuration>0<") {
                    calls.lock().unwrap().push("refused".into());
                    ("500 Internal Server Error", "<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>725</errorCode><errorDescription>OnlyPermanentLeasesSupported</errorDescription></UPnPError></detail></s:Fault></s:Body></s:Envelope>".to_string())
                } else if let Some(a) = ["AddPortMapping", "DeletePortMapping", "GetExternalIPAddress"].iter().find(|a| req.contains(&format!("#{a}"))) {
                    assert!(req.starts_with("POST /ctl/IPConn "), "{req}");
                    let port = tag(&req, "NewExternalPort").unwrap_or("").to_string();
                    let proto = tag(&req, "NewProtocol").unwrap_or("").to_string();
                    calls.lock().unwrap().push(format!("{a} {proto} {port}"));
                    ("200 OK", format!("<s:Envelope><s:Body><u:{a}Response><NewExternalIPAddress>203.0.113.7</NewExternalIPAddress></u:{a}Response></s:Body></s:Envelope>"))
                } else {
                    ("404 Not Found", String::new())
                };
                // chunked, to test the decoder
                let reply = format!("HTTP/1.1 {code}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
                let _ = s.write_all(reply.as_bytes());
            }
        });
        port
    }

    #[test]
    fn discovery_and_mapping() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let http_port = fake_router(calls.clone(), false);
        // SSDP responder on loopback
        let ssdp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let ssdp_addr = ssdp.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut b = [0u8; 1024];
            let (_, from) = ssdp.recv_from(&mut b).unwrap();
            let r = format!("HTTP/1.1 200 OK\r\nST: x\r\nLOCATION: http://127.0.0.1:{http_port}/desc.xml\r\n\r\n");
            ssdp.send_to(r.as_bytes(), from).unwrap();
        });
        let gw = discover_via(&ssdp_addr.to_string(), Duration::from_secs(2)).unwrap();
        assert_eq!(gw.service, "urn:schemas-upnp-org:service:WANIPConnection:1");
        assert_eq!(gw.control_path, "/ctl/IPConn");
        assert_eq!(gw.local_ip, Ipv4Addr::LOCALHOST);
        assert_eq!(gw.external_ip().unwrap(), "203.0.113.7");
        gw.add(Proto::Udp, 10052, 10052, "test", 60).unwrap();
        gw.remove(Proto::Udp, 10052).unwrap();
        assert_eq!(*calls.lock().unwrap(), ["GetExternalIPAddress  ", "AddPortMapping UDP 10052", "DeletePortMapping UDP 10052"]);
    }

    #[test]
    fn forward_renews_permanent_and_cleans_up() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let http_port = fake_router(calls.clone(), true);
        let f = Forward::start_with(
            vec![(Proto::Tcp, 10052), (Proto::Udp, 10052)],
            "JJ2 server",
            Some(format!("http://127.0.0.1:{http_port}/desc.xml")),
        );
        let t = Instant::now();
        while f.state() == ForwardState::Searching && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(f.state(), ForwardState::Open(Some("203.0.113.7".into())));
        drop(f);
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "refused",
                "AddPortMapping TCP 10052",
                "refused",
                "AddPortMapping UDP 10052",
                "GetExternalIPAddress  ",
                "DeletePortMapping TCP 10052",
                "DeletePortMapping UDP 10052"
            ]
        );
    }

    #[test]
    fn no_router_fails_quietly() {
        // nothing listens on this port
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = s.local_addr().unwrap();
        drop(s);
        assert!(discover_via(&addr.to_string(), Duration::from_millis(300)).is_err());
    }

    #[test]
    fn worth() {
        assert!(!worth_forwarding(&"10.0.0.1:10052".parse().unwrap()));
        assert!(!worth_forwarding(&"192.168.1.5:10052".parse().unwrap()));
        assert!(!worth_forwarding(&"127.0.0.1:10052".parse().unwrap()));
        assert!(!worth_forwarding(&"100.64.3.1:10052".parse().unwrap()));
        assert!(worth_forwarding(&"203.0.113.9:10052".parse().unwrap()));
    }

    #[test]
    fn helpers() {
        assert_eq!(tag("<a><s:Body x=\"1\">hi</s:Body></a>", "Body"), Some("hi"));
        assert_eq!(join_path("/dev/desc.xml", "ctl"), "/dev/ctl");
        assert_eq!(unchunk("3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), "abcde");
        assert_eq!(header("HTTP/1.1 200\r\nLocation: http://x/\r\n", "LOCATION").as_deref(), Some("http://x/"));
    }
}
