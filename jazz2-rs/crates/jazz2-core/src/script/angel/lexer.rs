//! AngelScript's tokenizer (`as_tokenizer.cpp`): identifiers and keywords, numbers, strings (`"..."`, `'...'`
//! and the `"""` heredoc), the operators (longest first) and the comments. The preprocessor lines a JJ2+ script
//! has (`#pragma`, `#include`) are kept as one token each for the loader.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    /// An integer literal (its bits; the compiler types it), and whether it was written in hex, binary or octal
    /// (a "bits constant": `uint`, where a decimal one is an `int`)
    Int(u64, bool),
    /// A floating-point literal and whether it had the `f` suffix (a float, else a double)
    Float(f64, bool),
    Str(String),
    /// A `#` line, without the `#`
    Directive(String),
    /// An operator or punctuation
    Op(&'static str),
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    /// Byte offset and line (1-based) where it starts
    pub pos: usize,
    pub line: u32,
}

/// The operators, longest first (`as_tokendef.h`)
const OPS: &[&str] = &[
    ">>>=", "<<=", ">>=", "**=", "!is", ">>>", "...", "&&", "||", "^^", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "%=", "&=", "|=",
    "^=", "<<", ">>", "++", "--", "**", "::", "=", "+", "-", "*", "/", "%", "<", ">", "!", "~", "&", "|", "^", "?", ":", ";", ",", ".", "(",
    ")", "[", "]", "{", "}", "@",
];

#[derive(Debug)]
pub struct LexError {
    pub line: u32,
    pub msg: String,
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, LexError> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    // a UTF-8 byte order mark
    // (a byte order mark, also as [`super::types::text`] reads it)
    let bom = ["\u{feff}", "\u{ef}\u{bb}\u{bf}"].iter().find(|m| src.starts_with(**m)).map_or(0, |m| m.len());
    let (mut i, mut line) = (bom, 1u32);
    let err = |line: u32, msg: &str| LexError { line, msg: msg.to_string() };
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // comments
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        let start = i;
        let tl = line;
        // a preprocessor line
        if c == b'#' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            out.push(Token { tok: Tok::Directive(src[start + 1..i].trim().to_string()), pos: start, line: tl });
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Token { tok: Tok::Ident(src[start..i].to_string()), pos: start, line: tl });
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let tok = number(src, &mut i).ok_or_else(|| err(tl, "bad number"))?;
            out.push(Token { tok, pos: start, line: tl });
            continue;
        }
        if c == b'"' || c == b'\'' {
            let s = if c == b'"' && src[i..].starts_with("\"\"\"") {
                // heredoc: as is, up to the next """
                let end = src[i + 3..].find("\"\"\"").ok_or_else(|| err(tl, "unterminated heredoc"))?;
                let s = src[i + 3..i + 3 + end].to_string();
                line += s.matches('\n').count() as u32;
                i += 3 + end + 3;
                s
            } else {
                let q = c;
                i += 1;
                let mut s = Vec::new();
                loop {
                    let Some(&ch) = b.get(i) else { return Err(err(tl, "unterminated string")) };
                    i += 1;
                    if ch == q {
                        break;
                    }
                    if ch == b'\n' {
                        line += 1;
                    }
                    // (a byte over 0x7f, as `text()` puts it in the source)
                    if ch >= 0xc2 {
                        s.push((ch & 3) << 6 | b.get(i).copied().unwrap_or(0) & 0x3f);
                        i += 1;
                        continue;
                    }
                    if ch != b'\\' {
                        s.push(ch);
                        continue;
                    }
                    let Some(&e) = b.get(i) else { return Err(err(tl, "unterminated string")) };
                    i += 1;
                    match e {
                        b'n' => s.push(b'\n'),
                        b'r' => s.push(b'\r'),
                        b't' => s.push(b'\t'),
                        b'0' => s.push(0),
                        b'x' | b'X' => {
                            let mut v = 0u32;
                            let mut n = 0;
                            while n < 2 && b.get(i).is_some_and(|d| d.is_ascii_hexdigit()) {
                                v = v * 16 + (b[i] as char).to_digit(16).unwrap_or(0);
                                i += 1;
                                n += 1;
                            }
                            s.push(v as u8);
                        }
                        b'u' | b'U' => {
                            let len = if e == b'u' { 4 } else { 8 };
                            let mut v = 0u32;
                            for _ in 0..len {
                                if let Some(d) = b.get(i).and_then(|d| (*d as char).to_digit(16)) {
                                    v = v * 16 + d;
                                    i += 1;
                                }
                            }
                            let mut buf = [0u8; 4];
                            s.extend_from_slice(char::from_u32(v).unwrap_or('?').encode_utf8(&mut buf).as_bytes());
                        }
                        other => s.push(other),
                    }
                }
                super::types::text(&s)
            };
            out.push(Token { tok: Tok::Str(s), pos: start, line: tl });
            continue;
        }
        let Some(op) = OPS.iter().find(|op| src[i..].starts_with(**op)) else {
            return Err(err(tl, &format!("unexpected character {:?}", c as char)));
        };
        // `!is` is an operator only as a word
        if *op == "!is" && b.get(i + 3).is_some_and(|d| d.is_ascii_alphanumeric() || *d == b'_') {
            i += 1;
            out.push(Token { tok: Tok::Op("!"), pos: start, line: tl });
            continue;
        }
        i += op.len();
        out.push(Token { tok: Tok::Op(op), pos: start, line: tl });
    }
    out.push(Token { tok: Tok::Eof, pos: b.len(), line });
    Ok(out)
}

/// A number literal at `*i`: `0x`/`0b`/`0o`/`0d` integers, decimal integers, and floats (`1.5`, `.5`, `1e3`,
/// with `f` or `F` for a float, else a double)
fn number(src: &str, i: &mut usize) -> Option<Tok> {
    let b = src.as_bytes();
    let start = *i;
    if b[*i] == b'0' && b.get(*i + 1).is_some_and(|c| matches!(c, b'x' | b'X' | b'b' | b'B' | b'o' | b'O' | b'd' | b'D')) {
        let radix = match b[*i + 1] {
            b'x' | b'X' => 16,
            b'b' | b'B' => 2,
            b'o' | b'O' => 8,
            _ => 10,
        };
        *i += 2;
        let s = *i;
        while *i < b.len() && (b[*i] as char).is_digit(radix) {
            *i += 1;
        }
        let v = u64::from_str_radix(&src[s..*i], radix).ok()?;
        return Some(Tok::Int(v, radix != 10));
    }
    while *i < b.len() && b[*i].is_ascii_digit() {
        *i += 1;
    }
    let mut float = false;
    if b.get(*i) == Some(&b'.') && !b.get(*i + 1).is_some_and(|c| c.is_ascii_alphabetic() && *c != b'e' && *c != b'E' && *c != b'f' && *c != b'F') {
        float = true;
        *i += 1;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    if matches!(b.get(*i), Some(b'e') | Some(b'E')) {
        let mut j = *i + 1;
        if matches!(b.get(j), Some(b'+') | Some(b'-')) {
            j += 1;
        }
        if b.get(j).is_some_and(|c| c.is_ascii_digit()) {
            float = true;
            *i = j;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
        }
    }
    let text = &src[start..*i];
    if matches!(b.get(*i), Some(b'f') | Some(b'F')) {
        *i += 1;
        return Some(Tok::Float(text.parse().ok()?, true));
    }
    if float {
        Some(Tok::Float(text.parse().ok()?, false))
    } else {
        Some(Tok::Int(text.parse().ok()?, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let t: Vec<Tok> = tokenize("a >>>= 0x1F; b !is null; 1.5f .5 2e3 'x' \"\"\"h\"\"\" // c\n#pragma x").unwrap().into_iter().map(|t| t.tok).collect();
        assert_eq!(
            t,
            vec![
                Tok::Ident("a".into()),
                Tok::Op(">>>="),
                Tok::Int(31, true),
                Tok::Op(";"),
                Tok::Ident("b".into()),
                Tok::Op("!is"),
                Tok::Ident("null".into()),
                Tok::Op(";"),
                Tok::Float(1.5, true),
                Tok::Float(0.5, false),
                Tok::Float(2000.0, false),
                Tok::Str("x".into()),
                Tok::Str("h".into()),
                Tok::Directive("pragma x".into()),
                Tok::Eof
            ]
        );
    }
}
