//! Small JSON reader and writer: the servers' status files and the Resurrection server.json. Objects keep
//! their key order, so a file edited here only changes where it was edited.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

const MAX_DEPTH: usize = 64;

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Value::Str(s)) => s,
            _ => "",
        }
    }
    pub fn num(&self, key: &str) -> i64 {
        match self.get(key) {
            Some(Value::Num(n)) => *n as i64,
            _ => 0,
        }
    }
    #[allow(dead_code)]
    pub fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Bool(true)))
    }
    pub fn arr(&self, key: &str) -> &[Value] {
        match self.get(key) {
            Some(Value::Arr(a)) => a,
            _ => &[],
        }
    }
    /// Sets (or adds at the end) a key of an object
    pub fn set(&mut self, key: &str, v: Value) {
        if let Value::Obj(o) = self {
            match o.iter_mut().find(|(k, _)| k == key) {
                Some(slot) => slot.1 = v,
                None => o.push((key.into(), v)),
            }
        }
    }
    pub fn remove(&mut self, key: &str) -> bool {
        if let Value::Obj(o) = self {
            let n = o.len();
            o.retain(|(k, _)| k != key);
            return o.len() != n;
        }
        false
    }
}

pub fn parse(s: &str) -> Result<Value, String> {
    let mut p = Parser { b: s.as_bytes(), i: 0 };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("unexpected text at byte {}", p.i));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\r' | b'\n' => self.i += 1,
                // Comments: server.json files written by hand have them, and the C++ reader accepts them
                b'/' if self.b.get(self.i + 1) == Some(&b'/') => {
                    while self.i < self.b.len() && self.b[self.i] != b'\n' {
                        self.i += 1;
                    }
                }
                b'/' if self.b.get(self.i + 1) == Some(&b'*') => {
                    self.i += 2;
                    while self.i + 1 < self.b.len() && !(self.b[self.i] == b'*' && self.b[self.i + 1] == b'/') {
                        self.i += 1;
                    }
                    self.i = (self.i + 2).min(self.b.len());
                }
                _ => break,
            }
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return self.err("nested too deep");
        }
        match self.b.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut o = Vec::new();
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        return Ok(Value::Obj(o));
                    }
                    if !o.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return self.err("expected ,");
                        }
                        self.i += 1;
                        self.ws();
                        if self.b.get(self.i) == Some(&b'}') {
                            self.i += 1;
                            return Ok(Value::Obj(o));
                        }
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("expected :");
                    }
                    self.i += 1;
                    self.ws();
                    let v = self.value(depth + 1)?;
                    o.push((k, v));
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        return Ok(Value::Arr(a));
                    }
                    if !a.is_empty() {
                        if self.b.get(self.i) != Some(&b',') {
                            return self.err("expected ,");
                        }
                        self.i += 1;
                        self.ws();
                        if self.b.get(self.i) == Some(&b']') {
                            self.i += 1;
                            return Ok(Value::Arr(a));
                        }
                    }
                    a.push(self.value(depth + 1)?);
                }
            }
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Value::Bool(true))
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Value::Bool(false))
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Value::Null)
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let st = self.i;
                self.i += 1;
                while self.i < self.b.len() && matches!(self.b[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[st..self.i]).ok().and_then(|t| t.parse().ok()).map(Value::Num).ok_or_else(|| format!("bad number at byte {st}"))
            }
            _ => self.err("unexpected character"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return self.err("expected string");
        }
        self.i += 1;
        let mut out = Vec::new();
        while let Some(&c) = self.b.get(self.i) {
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|_| "bad UTF-8 in string".into()),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or("unterminated string")?;
                    self.i += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(e),
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        _ => return self.err("bad escape"),
                    }
                }
                _ => out.push(c),
            }
        }
        self.err("unterminated string")
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.b.get(self.i..self.i + 4).ok_or("short \\u escape")?;
        self.i += 4;
        u32::from_str_radix(std::str::from_utf8(h).map_err(|_| "bad \\u escape")?, 16).map_err(|_| "bad \\u escape".into())
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// One line, for values shown in the console
pub fn compact(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => num(*n),
        Value::Str(s) => quote(s),
        Value::Arr(a) => format!("[{}]", a.iter().map(compact).collect::<Vec<_>>().join(", ")),
        Value::Obj(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", quote(k), compact(v))).collect::<Vec<_>>().join(", ")),
    }
}

fn num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// Indented with tabs, like the server.json files the C++ server ships with
pub fn pretty(v: &Value) -> String {
    let mut o = String::new();
    write(v, 0, &mut o);
    o.push('\n');
    o
}

fn write(v: &Value, ind: usize, o: &mut String) {
    let tabs = |n: usize| "\t".repeat(n);
    match v {
        Value::Arr(a) if !a.is_empty() => {
            o.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                o.push_str(&tabs(ind + 1));
                write(x, ind + 1, o);
                o.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            o.push_str(&tabs(ind));
            o.push(']');
        }
        Value::Obj(m) if !m.is_empty() => {
            o.push_str("{\n");
            for (i, (k, x)) in m.iter().enumerate() {
                o.push_str(&tabs(ind + 1));
                o.push_str(&quote(k));
                o.push_str(": ");
                write(x, ind + 1, o);
                o.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
            }
            o.push_str(&tabs(ind));
            o.push('}');
        }
        _ => o.push_str(&compact(v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_order() {
        let t = "{\n\t// comment\n\t\"ServerName\": \"a \\\"b\\\"\",\n\t\"MaxPlayerCount\": 32,\n\t\"Playlist\": [{\"LevelName\": \"x\"}],\n\t\"A\": true,\n}";
        let mut v = parse(t).unwrap();
        assert_eq!(v.str("ServerName"), "a \"b\"");
        assert_eq!(v.num("MaxPlayerCount"), 32);
        v.set("MaxPlayerCount", Value::Num(16.0));
        let back = parse(&pretty(&v)).unwrap();
        assert_eq!(back, v);
        assert!(pretty(&v).find("ServerName").unwrap() < pretty(&v).find("MaxPlayerCount").unwrap());
        assert!(parse("[1,").is_err() && parse("{\"a\":1} x").is_err());
        assert!(parse(&"[".repeat(100)).is_err());
    }
}
