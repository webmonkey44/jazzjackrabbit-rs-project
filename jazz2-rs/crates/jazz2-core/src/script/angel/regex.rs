//! The regular expressions of `jjRegexMatch()` and friends (the C++ has `std::regex`, ECMAScript grammar): a
//! backtracking matcher over bytes.

#[derive(Debug, Clone)]
enum Node {
    Byte(u8),
    Any,
    Set(Box<[bool; 256]>),
    Start,
    End,
    WordBoundary(bool),
    Group(Box<Node>, Option<usize>),
    Look(Box<Node>, bool),
    BackRef(usize),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    /// the node, minimum, maximum, greedy, the capture groups inside (cleared on each pass)
    Repeat(Box<Node>, u32, u32, bool, (usize, usize)),
}

pub struct Regex {
    root: Node,
    groups: usize,
    icase: bool,
}

/// The groups' ranges (0 = the whole match)
pub type Captures = Vec<Option<(usize, usize)>>;

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    groups: usize,
    max_ref: usize,
}

const MAX_STEPS: u32 = 2_000_000;

fn class(c: u8) -> Option<[bool; 256]> {
    let mut set = [false; 256];
    for (b, s) in set.iter_mut().enumerate() {
        let b = b as u8;
        *s = match c.to_ascii_lowercase() {
            b'd' => b.is_ascii_digit(),
            b'w' => b.is_ascii_alphanumeric() || b == b'_',
            b's' => matches!(b, b' ' | 9..=13),
            _ => return None,
        } != c.is_ascii_uppercase();
    }
    Some(set)
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn alt(&mut self) -> Option<Node> {
        let mut alts = vec![self.cat()?];
        while self.peek() == Some(b'|') {
            self.i += 1;
            alts.push(self.cat()?);
        }
        Some(if alts.len() == 1 { alts.pop()? } else { Node::Alt(alts) })
    }

    fn cat(&mut self) -> Option<Node> {
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            let first = self.groups;
            let n = self.atom()?;
            let repeatable = !matches!(n, Node::Start | Node::End | Node::WordBoundary(_) | Node::Look(..));
            let (min, max) = match self.peek() {
                Some(b'*') => (0, u32::MAX),
                Some(b'+') => (1, u32::MAX),
                Some(b'?') => (0, 1),
                Some(b'{') => {
                    self.i += 1;
                    let min = self.number()?;
                    let max = if self.peek() == Some(b',') {
                        self.i += 1;
                        if self.peek() == Some(b'}') { u32::MAX } else { self.number()? }
                    } else {
                        min
                    };
                    if self.peek() != Some(b'}') || max < min {
                        return None;
                    }
                    (min, max)
                }
                _ => {
                    out.push(n);
                    continue;
                }
            };
            self.i += 1;
            if !repeatable {
                return None;
            }
            let greedy = self.peek() != Some(b'?');
            if !greedy {
                self.i += 1;
            }
            out.push(Node::Repeat(Box::new(n), min, max, greedy, (first, self.groups)));
        }
        Some(Node::Cat(out))
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }

    fn atom(&mut self) -> Option<Node> {
        let c = self.peek()?;
        self.i += 1;
        Some(match c {
            b'.' => Node::Any,
            b'^' => Node::Start,
            b'$' => Node::End,
            b'(' => {
                let mut look = None;
                let mut capture = true;
                if self.s[self.i..].starts_with(b"?:") {
                    capture = false;
                    self.i += 2;
                } else if self.s[self.i..].starts_with(b"?=") || self.s[self.i..].starts_with(b"?!") {
                    look = Some(self.s[self.i + 1] == b'=');
                    self.i += 2;
                }
                let id = (capture && look.is_none()).then(|| {
                    self.groups += 1;
                    self.groups
                });
                let inner = self.alt()?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.i += 1;
                match look {
                    Some(positive) => Node::Look(Box::new(inner), positive),
                    None => Node::Group(Box::new(inner), id),
                }
            }
            b'[' => self.set()?,
            b'\\' => {
                let e = self.peek()?;
                self.i += 1;
                match e {
                    b'b' => Node::WordBoundary(true),
                    b'B' => Node::WordBoundary(false),
                    b'1'..=b'9' => {
                        self.i -= 1;
                        let n = self.number()? as usize;
                        self.max_ref = self.max_ref.max(n);
                        Node::BackRef(n)
                    }
                    _ => match class(e) {
                        Some(s) => Node::Set(Box::new(s)),
                        None => Node::Byte(self.escape(e)?),
                    },
                }
            }
            b'*' | b'+' | b'?' | b'{' => return None,
            _ => Node::Byte(c),
        })
    }

    fn escape(&mut self, e: u8) -> Option<u8> {
        Some(match e {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 11,
            b'f' => 12,
            b'0' => 0,
            b'x' => {
                let h = std::str::from_utf8(self.s.get(self.i..self.i + 2)?).ok()?;
                self.i += 2;
                u8::from_str_radix(h, 16).ok()?
            }
            c if c.is_ascii_alphanumeric() => return None,
            c => c,
        })
    }

    fn set(&mut self) -> Option<Node> {
        let mut set = [false; 256];
        let negate = self.peek() == Some(b'^');
        if negate {
            self.i += 1;
        }
        loop {
            let c = self.peek()?;
            self.i += 1;
            if c == b']' {
                break;
            }
            let lo = if c == b'[' && self.peek() == Some(b':') {
                let end = self.s[self.i..].windows(2).position(|w| w == b":]")? + self.i;
                let name = &self.s[self.i + 1..end];
                self.i = end + 2;
                for (b, s) in set.iter_mut().enumerate() {
                    let b = b as u8;
                    *s |= match name {
                        b"alpha" => b.is_ascii_alphabetic(),
                        b"digit" | b"d" => b.is_ascii_digit(),
                        b"alnum" => b.is_ascii_alphanumeric(),
                        b"space" | b"s" => matches!(b, b' ' | 9..=13),
                        b"upper" => b.is_ascii_uppercase(),
                        b"lower" => b.is_ascii_lowercase(),
                        b"punct" => b.is_ascii_punctuation(),
                        b"xdigit" => b.is_ascii_hexdigit(),
                        b"w" => b.is_ascii_alphanumeric() || b == b'_',
                        _ => return None,
                    };
                }
                continue;
            } else if c == b'\\' {
                let e = self.peek()?;
                self.i += 1;
                if let Some(k) = class(e) {
                    set.iter_mut().zip(k).for_each(|(s, k)| *s |= k);
                    continue;
                }
                if e == b'b' { 8 } else { self.escape(e)? }
            } else {
                c
            };
            let mut hi = lo;
            if self.peek() == Some(b'-') && self.s.get(self.i + 1).is_some_and(|&c| c != b']') {
                self.i += 1;
                hi = self.peek()?;
                self.i += 1;
                if hi == b'\\' {
                    let e = self.peek()?;
                    self.i += 1;
                    hi = self.escape(e)?;
                }
                if hi < lo {
                    return None;
                }
            }
            for b in lo..=hi {
                set[b as usize] = true;
            }
        }
        if negate {
            set.iter_mut().for_each(|s| *s = !*s);
        }
        Some(Node::Set(Box::new(set)))
    }
}

struct Run<'a> {
    t: &'a [u8],
    icase: bool,
    caps: Captures,
    steps: u32,
}

type Next<'a, 'b> = &'b mut dyn FnMut(&mut Run<'a>, usize) -> bool;

impl<'a> Run<'a> {
    fn node(&mut self, n: &Node, i: usize, k: Next<'a, '_>) -> bool {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return false;
        }
        let word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
        match n {
            Node::Byte(b) => match self.t.get(i) {
                Some(c) if c == b || (self.icase && c.eq_ignore_ascii_case(b)) => k(self, i + 1),
                _ => false,
            },
            Node::Any => match self.t.get(i) {
                Some(c) if !matches!(c, b'\n' | b'\r') => k(self, i + 1),
                _ => false,
            },
            Node::Set(s) => match self.t.get(i) {
                Some(c) if s[*c as usize] || (self.icase && (s[c.to_ascii_lowercase() as usize] || s[c.to_ascii_uppercase() as usize])) => k(self, i + 1),
                _ => false,
            },
            Node::Start => i == 0 && k(self, i),
            Node::End => i == self.t.len() && k(self, i),
            Node::WordBoundary(want) => {
                let at = word(i.checked_sub(1).and_then(|p| self.t.get(p))) != word(self.t.get(i));
                at == *want && k(self, i)
            }
            Node::Group(inner, None) => self.node(inner, i, k),
            Node::Group(inner, Some(id)) => {
                let old = self.caps[*id];
                let ok = self.node(inner, i, &mut |r, e| {
                    let was = r.caps[*id];
                    r.caps[*id] = Some((i, e));
                    k(r, e) || {
                        r.caps[*id] = was;
                        false
                    }
                });
                if !ok {
                    self.caps[*id] = old;
                }
                ok
            }
            Node::Look(inner, positive) => {
                let saved = self.caps.clone();
                let hit = self.node(inner, i, &mut |_, _| true);
                if hit != *positive {
                    self.caps = saved;
                    return false;
                }
                if !positive {
                    self.caps = saved;
                }
                k(self, i)
            }
            Node::BackRef(g) => {
                let Some((a, b)) = self.caps[*g] else { return k(self, i) };
                let len = b - a;
                match self.t.get(i..i + len) {
                    Some(s) if s == &self.t[a..b] || (self.icase && s.eq_ignore_ascii_case(&self.t[a..b])) => k(self, i + len),
                    _ => false,
                }
            }
            Node::Cat(ns) => self.cat(ns, i, k),
            Node::Alt(ns) => ns.iter().any(|n| self.node(n, i, k)),
            Node::Repeat(inner, min, max, greedy, groups) => self.repeat(inner, *min, *max, *greedy, *groups, 0, i, k),
        }
    }

    fn cat(&mut self, ns: &[Node], i: usize, k: Next<'a, '_>) -> bool {
        match ns.split_first() {
            None => k(self, i),
            Some((n, rest)) => self.node(n, i, &mut |r, e| r.cat(rest, e, k)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(&mut self, n: &Node, min: u32, max: u32, greedy: bool, groups: (usize, usize), done: u32, i: usize, k: Next<'a, '_>) -> bool {
        // a single character repeated: counted instead of nested
        if let (Node::Byte(_) | Node::Any | Node::Set(_), 0) = (n, done) {
            let mut fits = 0;
            while fits < max && self.node(n, i + fits as usize, &mut |_, _| true) {
                fits += 1;
            }
            if fits < min {
                return false;
            }
            return if greedy { (min..=fits).rev().any(|c| k(self, i + c as usize)) } else { (min..=fits).any(|c| k(self, i + c as usize)) };
        }
        if done >= min && !greedy && k(self, i) {
            return true;
        }
        if done < max {
            let saved = self.caps.clone();
            for c in &mut self.caps[groups.0 + 1..=groups.1] {
                *c = None;
            }
            let ok = self.node(n, i, &mut |r, e| (e != i || done < min) && r.repeat(n, min, max, greedy, groups, done + 1, e, k));
            if ok {
                return true;
            }
            self.caps = saved;
        }
        done >= min && greedy && k(self, i)
    }
}

impl Regex {
    /// None: not a valid expression
    pub fn new(expr: &str, icase: bool) -> Option<Regex> {
        let mut p = Parser { s: &super::types::raw(expr), i: 0, groups: 0, max_ref: 0 };
        let root = p.alt()?;
        (p.i == p.s.len() && p.max_ref <= p.groups).then_some(Regex { root, groups: p.groups, icase })
    }

    fn at(&self, t: &[u8], i: usize, whole: bool) -> Option<Captures> {
        let mut r = Run { t, icase: self.icase, caps: vec![None; self.groups + 1], steps: 0 };
        let mut end = 0;
        r.node(&self.root, i, &mut |r, e| {
            end = e;
            !whole || e == r.t.len()
        })
        .then(|| {
            r.caps[0] = Some((i, end));
            r.caps
        })
    }

    /// `std::regex_match()`: the whole text
    pub fn full(&self, t: &str) -> Option<Captures> {
        self.at(&super::types::raw(t), 0, true)
    }

    /// `std::regex_search()`: the first match from `from` on
    pub fn search(&self, t: &str, from: usize) -> Option<Captures> {
        let t = super::types::raw(t);
        (from..=t.len()).find_map(|i| self.at(&t, i, false))
    }

    /// `std::regex_replace()` (`$n`, `$&`, `` $` ``, `$'`, `$$`)
    pub fn replace(&self, t: &str, with: &str) -> String {
        let (tb, w) = (super::types::raw(t), super::types::raw(with));
        let mut out = Vec::new();
        let (mut last, mut from) = (0, 0);
        while let Some(c) = self.search(t, from) {
            let (a, b) = c[0].unwrap_or((from, from));
            out.extend_from_slice(&tb[last..a]);
            let group = |out: &mut Vec<u8>, g: usize| {
                if let Some(Some((x, y))) = c.get(g) {
                    out.extend_from_slice(&tb[*x..*y]);
                }
            };
            let mut i = 0;
            while i < w.len() {
                if w[i] != b'$' || i + 1 >= w.len() {
                    out.push(w[i]);
                    i += 1;
                    continue;
                }
                i += 2;
                match w[i - 1] {
                    b'$' => out.push(b'$'),
                    b'&' => group(&mut out, 0),
                    b'`' => out.extend_from_slice(&tb[last..a]),
                    b'\'' => out.extend_from_slice(&tb[b..]),
                    d if d.is_ascii_digit() => {
                        let mut n = (d - b'0') as usize;
                        if let Some(d2) = w.get(i).filter(|d| d.is_ascii_digit()) {
                            n = n * 10 + (d2 - b'0') as usize;
                            i += 1;
                        }
                        group(&mut out, n);
                    }
                    c => out.extend_from_slice(&[b'$', c]),
                }
            }
            last = b;
            if a == b {
                if b >= tb.len() {
                    break;
                }
                from = b + 1;
            } else {
                from = b;
            }
        }
        out.extend_from_slice(&tb[last.min(tb.len())..]);
        super::types::text(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::Regex;

    fn groups(e: &str, t: &str) -> Vec<String> {
        let c = Regex::new(e, false).expect("valid").search(t, 0).expect("a match");
        c.iter().map(|g| g.map_or(String::new(), |(a, b)| t[a..b].to_string())).collect()
    }

    #[test]
    fn matching() {
        let full = |e: &str, t: &str| Regex::new(e, false).expect("valid").full(t).is_some();
        assert!(full("a*b+", "aaabb"));
        assert!(!full("a*b", "aaabb"));
        assert!(full("(ab|cd){2}", "abcd"));
        assert!(full("[^0-9]+\\d{1,3}", "x12"));
        assert!(full("(.)\\1", "zz") && !full("(.)\\1", "zy"));
        assert!(Regex::new("HELLO", true).expect("valid").full("hello").is_some());
        assert_eq!(groups("(\\w+) (\\w+?)", "one two"), ["one t", "one", "t"]);
        assert_eq!(groups("!(\\d+)(,(\\d+))?", "!12"), ["!12", "12", "", ""]);
        assert_eq!(groups("\\bfoo(?=bar)", "a foobar"), ["foo"]);
        for bad in ["(", "[a", "*a", "a{2", "\\2(a)"] {
            assert!(Regex::new(bad, false).is_none(), "{bad}");
        }
    }

    #[test]
    fn replacing() {
        let r = Regex::new("(\\d+)-(\\d+)", false).expect("valid");
        assert_eq!(r.replace("1-2 and 30-40", "$2/$1"), "2/1 and 40/30");
        assert_eq!(Regex::new("x*", false).expect("valid").replace("ab", "."), ".a.b.");
    }
}
