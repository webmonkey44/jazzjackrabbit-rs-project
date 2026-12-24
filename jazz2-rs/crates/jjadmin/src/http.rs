//! A small HTTP/1.1 server: one request per connection, size and time limits, form decoding.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub const MAX_HEADER: usize = 16 * 1024;
pub const MAX_BODY: usize = 256 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request limit: a client that trickles bytes would otherwise hold a slot for hours
pub const DEADLINE: Duration = Duration::from_secs(20);

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub peer: SocketAddr,
}

impl Request {
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.headers.get("cookie")?.split(';').find_map(|c| {
            let (k, v) = c.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
    }
    pub fn form(&self) -> HashMap<String, String> {
        parse_query(&String::from_utf8_lossy(&self.body))
    }
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Set for a console command: the caller waits (without the app lock) and replies with the log since
    pub wait_log: Option<(std::path::PathBuf, u64)>,
}

impl Response {
    pub fn html(body: String) -> Response {
        Response { status: 200, content_type: "text/html; charset=utf-8", headers: Vec::new(), body: body.into_bytes(), wait_log: None }
    }
    pub fn json(body: String) -> Response {
        Response { status: 200, content_type: "application/json", headers: Vec::new(), body: body.into_bytes(), wait_log: None }
    }
    pub fn redirect(to: &str) -> Response {
        Response { status: 303, content_type: "text/plain", headers: vec![("Location".into(), to.into())], body: Vec::new(), wait_log: None }
    }
    pub fn error(status: u16, text: &str) -> Response {
        Response { status, content_type: "text/plain; charset=utf-8", headers: Vec::new(), body: text.as_bytes().to_vec(), wait_log: None }
    }
    pub fn text(body: String) -> Response {
        Response { status: 200, content_type: "text/plain; charset=utf-8", headers: Vec::new(), body: body.into_bytes(), wait_log: None }
    }
    pub fn js(body: &str) -> Response {
        Response { status: 200, content_type: "text/javascript; charset=utf-8", headers: Vec::new(), body: body.as_bytes().to_vec(), wait_log: None }
    }
    pub fn with_header(mut self, k: &str, v: String) -> Response {
        self.headers.push((k.into(), v));
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_query(s: &str) -> HashMap<String, String> {
    s.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// Reads one request; Err(response) for anything malformed or too big
pub fn read_request(stream: &mut TcpStream, peer: SocketAddr) -> Result<Request, Response> {
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    let end = std::time::Instant::now() + DEADLINE;
    // Each read waits at most until the deadline
    let read = |stream: &mut TcpStream, chunk: &mut [u8]| -> std::io::Result<usize> {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left.min(TIMEOUT)))?;
        stream.read(chunk)
    };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > MAX_HEADER {
            return Err(Response::error(413, "headers too large"));
        }
        match read(stream, &mut chunk) {
            Ok(0) | Err(_) => return Err(Response::error(400, "incomplete request")),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
    if method.is_empty() || !target.starts_with('/') {
        return Err(Response::error(400, "bad request line"));
    }
    let mut headers = HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > MAX_BODY {
        return Err(Response::error(413, "body too large"));
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < len {
        match read(stream, &mut chunk) {
            Ok(0) | Err(_) => return Err(Response::error(400, "incomplete body")),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(len);
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target, HashMap::new()),
    };
    Ok(Request { method, path, query, headers, body, peer })
}

pub fn write_response(stream: &mut TcpStream, r: &Response) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\n",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len()
    );
    for (k, v) in &r.headers {
        head += &format!("{k}: {v}\r\n");
    }
    head += "\r\n";
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&r.body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding() {
        assert_eq!(percent_decode("a+b%20c%3D"), "a b c=");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
        let q = parse_query("x=1&name=Jazz+2&empty=&flag");
        assert_eq!(q["name"], "Jazz 2");
        assert_eq!(q["flag"], "");
        assert_eq!(escape("<a href=\"x\">'&'</a>"), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;");
    }
}
