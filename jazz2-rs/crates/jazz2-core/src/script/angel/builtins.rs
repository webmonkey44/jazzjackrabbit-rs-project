//! The engine's own functions: the string type's methods (`scriptstdstring`), number formatting and parsing,
//! and the math functions (`scriptmath`).

use std::rc::Rc;

use super::ir::{Builtin, StrOp};
use super::types::{Exception, Object, Value, DT, Ty};

fn s_of(v: &Value) -> Rc<str> {
    match v {
        Value::Str(s) => s.clone(),
        _ => Rc::from(""),
    }
}

fn st(s: String) -> Value {
    Value::Str(Rc::from(s))
}

/// A byte position argument (`uint`): -1 (or past the end) means the end
fn pos(v: &Value, len: usize) -> usize {
    let p = v.as_i64() as u32 as usize;
    p.min(len)
}

pub fn string_op(op: StrOp, s: &Value, a: &[Value]) -> Result<Value, Exception> {
    let s = s_of(s);
    let b = &*super::types::raw(&s);
    let from_bytes = super::types::text;
    Ok(match op {
        StrOp::Len => Value::Int(b.len() as u32 as i64),
        StrOp::IsEmpty => Value::Bool(b.is_empty()),
        StrOp::Substr => {
            let start = a.first().map(|v| v.as_i64() as u32 as usize).unwrap_or(0);
            let count = a.get(1).map(|v| v.as_i64() as i32).unwrap_or(-1);
            if start >= b.len() || count == 0 {
                st(String::new())
            } else {
                let end = if count < 0 { b.len() } else { (start + count as usize).min(b.len()) };
                st(from_bytes(&b[start..end]))
            }
        }
        StrOp::FindFirst | StrOp::FindLast => {
            let needle = s_of(&a[0]);
            let n = &*super::types::raw(&needle);
            let r = if op == StrOp::FindFirst {
                let start = a.get(1).map(|v| v.as_i64() as u32 as usize).unwrap_or(0);
                if start > b.len() {
                    None
                } else {
                    b[start..].windows(n.len().max(1)).position(|w| w == n).map(|p| p + start).filter(|_| !n.is_empty() || start <= b.len())
                }
            } else {
                let start = a.get(1).map(|v| v.as_i64() as i32).unwrap_or(-1);
                let limit = if start < 0 { b.len() } else { (start as usize + n.len()).min(b.len()) };
                b[..limit].windows(n.len().max(1)).rposition(|w| w == n)
            };
            Value::Int(r.map(|p| p as i64).unwrap_or(-1))
        }
        StrOp::FindFirstOf | StrOp::FindLastOf | StrOp::FindFirstNotOf | StrOp::FindLastNotOf => {
            let set = s_of(&a[0]);
            let set = &*super::types::raw(&set);
            let first = matches!(op, StrOp::FindFirstOf | StrOp::FindFirstNotOf);
            let want = matches!(op, StrOp::FindFirstOf | StrOp::FindLastOf);
            let r = if first {
                let start = a.get(1).map(|v| v.as_i64() as u32 as usize).unwrap_or(0);
                (start..b.len()).find(|&i| set.contains(&b[i]) == want)
            } else {
                let start = a.get(1).map(|v| v.as_i64() as i32).unwrap_or(-1);
                let end = if start < 0 || start as usize >= b.len() { b.len() } else { start as usize + 1 };
                (0..end).rev().find(|&i| set.contains(&b[i]) == want)
            };
            Value::Int(r.map(|p| p as i64).unwrap_or(-1))
        }
        StrOp::Insert => {
            let p = pos(&a[0], b.len());
            let ins = s_of(&a[1]);
            let mut v = b.to_vec();
            v.splice(p..p, super::types::raw(&ins).iter().copied());
            st(from_bytes(&v))
        }
        StrOp::Erase => {
            let p = pos(&a[0], b.len());
            let count = a.get(1).map(|v| v.as_i64() as i32).unwrap_or(-1);
            let end = if count < 0 { b.len() } else { (p + count as usize).min(b.len()) };
            let mut v = b.to_vec();
            v.drain(p..end);
            st(from_bytes(&v))
        }
        StrOp::Resize => {
            let n = a[0].as_i64() as u32 as usize;
            let mut v = b.to_vec();
            v.resize(n, 0);
            st(from_bytes(&v))
        }
        StrOp::At => {
            let i = a[0].as_i64() as u32 as usize;
            Value::Int(*b.get(i).ok_or_else(|| Exception("Out of range".into()))? as i64)
        }
        StrOp::ToUpper => st(s.to_ascii_uppercase()),
        StrOp::ToLower => st(s.to_ascii_lowercase()),
        StrOp::Split => {
            let d = s_of(&a[0]);
            let items: Vec<Value> = if d.is_empty() { vec![Value::Str(s.clone())] } else { s.split(&*d).map(|p| st(p.to_string())).collect() };
            super::vm::new_obj(Object::Array { elem: DT::new(Ty::Str), items })
        }
    })
}

/// `formatInt(int64 val, const string &in options = "", uint width = 0)` and the float variant
fn format_number(v: &Value, opts: &str, width: usize, kind: Builtin, precision: usize) -> String {
    let left = opts.contains('l');
    let zero = opts.contains('0') && !left;
    // (printf's sign flags only change signed conversions: %d and the float ones)
    let signed = kind == Builtin::FormatFloat || (kind == Builtin::FormatInt && !opts.contains('h') && !opts.contains('H'));
    let plus = opts.contains('+') && signed;
    let space = opts.contains(' ') && signed;
    let hex_lower = opts.contains('h');
    let hex_upper = opts.contains('H');
    let mut body = match kind {
        Builtin::FormatFloat => {
            let f = v.as_f64();
            if opts.contains('e') || opts.contains('E') {
                let s = format!("{:.*e}", precision, f);
                let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
                let e: i32 = e.parse().unwrap_or(0);
                let s = format!("{}e{}{:02}", m, if e < 0 { '-' } else { '+' }, e.abs());
                if opts.contains('E') {
                    s.to_uppercase()
                } else {
                    s
                }
            } else if f.is_nan() {
                if f.is_sign_negative() { "-nan".into() } else { "nan".into() }
            } else if f.is_infinite() {
                if f < 0.0 { "-inf".into() } else { "inf".into() }
            } else {
                // JJ2+ (built with an old MSVC) rounds a value exactly halfway away from zero ("86.13" for 86.125
                // to 2 places); Rust rounds it to even, so such a value goes a hair further out first
                let mut f = f;
                if f != 0.0 {
                    let probe = format!("{:.*}", precision + 40, f);
                    if let Some(at) = probe.find('.') {
                        let rest = &probe.as_bytes()[at + 1 + precision..];
                        if rest.first() == Some(&b'5') && rest[1..].iter().all(|&c| c == b'0') {
                            f = f64::from_bits(f.to_bits() + 1);
                        }
                    }
                }
                format!("{:.*}", precision, f)
            }
        }
        _ if hex_lower || hex_upper => {
            let u = if kind == Builtin::FormatUInt { v.as_i64() as u64 } else { v.as_i64() as u64 };
            if hex_upper {
                format!("{:X}", u)
            } else {
                format!("{:x}", u)
            }
        }
        Builtin::FormatUInt => (v.as_i64() as u64).to_string(),
        _ => v.as_i64().to_string(),
    };
    if !body.starts_with('-') {
        if plus {
            body.insert(0, '+');
        } else if space {
            body.insert(0, ' ');
        }
    }
    if body.len() < width {
        let pad = width - body.len();
        if left {
            body.push_str(&" ".repeat(pad));
        } else if zero {
            let sign = body.starts_with(['-', '+', ' ']);
            let at = if sign { 1 } else { 0 };
            body.insert_str(at, &"0".repeat(pad));
        } else {
            body.insert_str(0, &" ".repeat(pad));
        }
    }
    body
}

/// `parseInt()` / `parseUInt()` (RegisterString.cpp): base 10 or 16 only, no leading blanks, a sign only for
/// the signed one; the value and the bytes read
fn parse_int(s: &str, base: u32, signed: bool) -> (i64, u32) {
    if base != 10 && base != 16 {
        return (0, 0);
    }
    let b = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if signed && i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut v: u64 = 0;
    while i < b.len() {
        let Some(d) = (b[i] as char).to_digit(base) else { break };
        v = v.wrapping_mul(base as u64).wrapping_add(d as u64);
        i += 1;
    }
    let v = if neg { (v as i64).wrapping_neg() } else { v as i64 };
    (v, i as u32)
}

pub fn builtin(b: Builtin, a: &[Value]) -> Result<Value, Exception> {
    Ok(match b {
        Builtin::Math1(name, dbl) => {
            let x = a[0].as_f64();
            let x = if dbl { x } else { x as f32 as f64 };
            let r = match name {
                "cos" => x.cos(),
                "sin" => x.sin(),
                "tan" => x.tan(),
                "acos" => x.acos(),
                "asin" => x.asin(),
                "atan" => x.atan(),
                "cosh" => x.cosh(),
                "sinh" => x.sinh(),
                "tanh" => x.tanh(),
                "log" => x.ln(),
                "log10" => x.log10(),
                "sqrt" => x.sqrt(),
                "ceil" => x.ceil(),
                "floor" => x.floor(),
                "fraction" => x.fract(),
                "exp" => x.exp(),
                "round" => x.round(),
                _ => return Err(Exception(format!("unknown math function {name}"))),
            };
            if dbl {
                Value::F64(r)
            } else {
                // the float versions compute in single precision
                let xf = x as f32;
                Value::F32(match name {
                    "cos" => xf.cos(),
                    "sin" => xf.sin(),
                    "tan" => xf.tan(),
                    "acos" => xf.acos(),
                    "asin" => xf.asin(),
                    "atan" => xf.atan(),
                    "cosh" => xf.cosh(),
                    "sinh" => xf.sinh(),
                    "tanh" => xf.tanh(),
                    "log" => xf.ln(),
                    "log10" => xf.log10(),
                    "sqrt" => xf.sqrt(),
                    "ceil" => xf.ceil(),
                    "floor" => xf.floor(),
                    "fraction" => xf.fract(),
                    "exp" => xf.exp(),
                    "round" => xf.round(),
                    _ => r as f32,
                })
            }
        }
        Builtin::Math2(name, dbl) => {
            let (x, y) = (a[0].as_f64(), a[1].as_f64());
            if dbl {
                Value::F64(match name {
                    "atan2" => x.atan2(y),
                    "pow" => x.powf(y),
                    "fmod" => x % y,
                    "min" => x.min(y),
                    "max" => x.max(y),
                    _ => return Err(Exception(format!("unknown math function {name}"))),
                })
            } else {
                let (x, y) = (x as f32, y as f32);
                Value::F32(match name {
                    "atan2" => x.atan2(y),
                    "pow" => x.powf(y),
                    "fmod" => x % y,
                    "min" => x.min(y),
                    "max" => x.max(y),
                    _ => return Err(Exception(format!("unknown math function {name}"))),
                })
            }
        }
        Builtin::Abs(p) => match p {
            super::ir::Prim::F32 => Value::F32((a[0].as_f64() as f32).abs()),
            super::ir::Prim::F64 => Value::F64(a[0].as_f64().abs()),
            super::ir::Prim::I(t) => Value::Int(t.wrap(a[0].as_i64().wrapping_abs())),
            super::ir::Prim::Bool => a[0].clone(),
        },
        Builtin::FormatInt | Builtin::FormatUInt => {
            let opts = a.get(1).map(s_of).unwrap_or_else(|| Rc::from(""));
            let width = a.get(2).map(|v| v.as_i64() as usize).unwrap_or(0);
            st(format_number(&a[0], &opts, width, b, 0))
        }
        Builtin::FormatFloat => {
            let opts = a.get(1).map(s_of).unwrap_or_else(|| Rc::from(""));
            let width = a.get(2).map(|v| v.as_i64() as usize).unwrap_or(0);
            let precision = a.get(3).map(|v| v.as_i64() as usize).unwrap_or(0);
            st(format_number(&a[0], &opts, width, b, precision))
        }
        Builtin::ParseInt | Builtin::ParseUInt => {
            let s = s_of(&a[0]);
            let base = a.get(1).map(|v| v.as_i64() as u32).unwrap_or(10);
            Value::Int(parse_int(&s, base, b == Builtin::ParseInt).0)
        }
        Builtin::ParseFloat => {
            Value::F64(strtod(&s_of(&a[0])).0)
        }
        Builtin::Join => {
            let delim = s_of(&a[1]);
            let parts: Vec<String> = match &a[0] {
                Value::Ref(Some(o)) => match &*o.borrow() {
                    Object::Array { items, .. } => items.iter().map(|v| s_of(v).to_string()).collect(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            };
            st(parts.join(&delim))
        }
        Builtin::CloseTo => {
            let eps = a.get(2).map(|v| v.as_f64()).unwrap_or(0.00001);
            Value::Bool((a[0].as_f64() - a[1].as_f64()).abs() <= eps)
        }
    })
}

/// C's `strtod()` in the "C" locale: leading blanks, a sign, decimal digits with a fraction and exponent, `inf`,
/// `nan` or a hexadecimal number; the value and the bytes read (0 when there is no number)
pub fn strtod(s: &str) -> (f64, u32) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let start = i;
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let rest = &s[i..];
    let lower = rest.to_ascii_lowercase();
    let sign = |v: f64| if neg { -v } else { v };
    if lower.starts_with("infinity") {
        return (sign(f64::INFINITY), (i + 8) as u32);
    }
    if lower.starts_with("inf") {
        return (sign(f64::INFINITY), (i + 3) as u32);
    }
    if lower.starts_with("nan") {
        return (sign(f64::NAN), (i + 3) as u32);
    }
    if lower.starts_with("0x") && lower[2..].starts_with(|c: char| c.is_ascii_hexdigit() || c == '.') {
        let mut j = 2;
        let mut v = 0f64;
        let mut digits = 0;
        let mut scale = 0i32;
        let mut frac = false;
        let lb = lower.as_bytes();
        while j < lb.len() {
            let c = lb[j];
            if c == b'.' && !frac {
                frac = true;
            } else if let Some(d) = (c as char).to_digit(16) {
                v = v * 16.0 + d as f64;
                digits += 1;
                if frac {
                    scale -= 4;
                }
            } else {
                break;
            }
            j += 1;
        }
        if digits == 0 {
            return (sign(0.0), (i + 1) as u32);
        }
        if j < lb.len() && lb[j] == b'p' {
            let (e, n) = exp_part(&lb[j + 1..]);
            if n > 0 {
                scale += e;
                j += 1 + n;
            }
        }
        return (sign(v * 2f64.powi(scale)), (i + j) as u32);
    }
    // decimal: the digits, then Rust's correctly rounded parse (as glibc's is)
    let rb = rest.as_bytes();
    let mut j = 0;
    let mut digits = 0;
    while j < rb.len() && rb[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if j < rb.len() && rb[j] == b'.' {
        j += 1;
        while j < rb.len() && rb[j].is_ascii_digit() {
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        let _ = start;
        return (0.0, 0);
    }
    let mut end = j;
    if j < rb.len() && (rb[j] == b'e' || rb[j] == b'E') {
        let (_, n) = exp_part(&rb[j + 1..]);
        if n > 0 {
            end = j + 1 + n;
        }
    }
    let text = &rest[..end];
    let text = if text.ends_with('.') { &text[..text.len() - 1] } else { text };
    let text = if let Some(t) = text.strip_prefix('.') { format!("0.{t}") } else { text.to_string() };
    let v: f64 = text.replace(".e", "e").replace(".E", "E").parse().unwrap_or(0.0);
    (sign(v), (i + end) as u32)
}

/// An exponent's optional sign and digits: its value and length (0: none)
fn exp_part(b: &[u8]) -> (i32, usize) {
    let mut j = 0;
    let mut neg = false;
    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
        neg = b[j] == b'-';
        j += 1;
    }
    let d0 = j;
    let mut e: i32 = 0;
    while j < b.len() && b[j].is_ascii_digit() {
        e = e.saturating_mul(10).saturating_add((b[j] - b'0') as i32);
        j += 1;
    }
    if j == d0 {
        return (0, 0);
    }
    (if neg { -e } else { e }, j)
}
