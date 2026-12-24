//! The per-frame trace of the headless test mode (C++: `LevelHandler::TraceTestFrame()`):
//!
//! `N R rngstate [B health max [box L T R B]] P x y health ... {S|E x y health}...`
//!
//! `R` is the global generator's `state >> 32` in hex; `B` the active boss (the hitbox every 60th
//! frame); `P` each player; `S` a script object (JJ2+ jjOBJ), `E` a built-in enemy.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub number: u32,
    /// `(field name, value)` in order, e.g. `("R", "7133ca4a")`, `("P.x", "218.50")`
    pub fields: Vec<(String, String)>,
}

/// Splits one trace line into its fields, naming each value by its group (`P.x`, `S3.health`, ...)
pub fn parse_line(line: &str) -> Option<Frame> {
    let mut words = line.split_ascii_whitespace();
    let number = words.next()?.parse().ok()?;
    let mut fields = Vec::new();
    let names: &[(&str, &[&str])] = &[
        ("R", &["state"]),
        ("B", &["health", "max"]),
        ("box", &["l", "t", "r", "b"]),
        ("P", &["x", "y", "health"]),
        ("S", &["x", "y", "health"]),
        ("E", &["x", "y", "health"]),
    ];
    let mut counts = std::collections::HashMap::new();
    while let Some(tag) = words.next() {
        let Some((_, parts)) = names.iter().find(|(t, _)| *t == tag) else {
            // an unknown word (e.g. an E's "(Metadata/Path)" note) is kept as it is
            fields.push(("?".to_string(), tag.to_string()));
            continue;
        };
        let n = counts.entry(tag).or_insert(0u32);
        let group = if matches!(tag, "S" | "E" | "P") { format!("{tag}{n}") } else { tag.to_string() };
        *n += 1;
        for part in parts.iter() {
            let v = words.next()?;
            fields.push((format!("{group}.{part}"), v.to_string()));
        }
    }
    Some(Frame { number, fields })
}

/// Where two traces first part
#[derive(Debug, PartialEq)]
pub struct Divergence {
    pub frame: u32,
    pub field: String,
    pub expected: String,
    pub got: String,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "frame {}: {} is {} (oracle {})", self.frame, self.field, self.got, self.expected)
    }
}

/// Compares two traces line by line; `None` when they are the same
pub fn first_divergence(expected: &str, got: &str) -> Option<Divergence> {
    let mut a = expected.lines();
    let mut b = got.lines();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return None,
            (Some(x), None) => {
                let f = parse_line(x).map_or(0, |f| f.number);
                return Some(Divergence { frame: f, field: "(end)".into(), expected: "more frames".into(), got: "end of trace".into() });
            }
            (None, Some(y)) => {
                let f = parse_line(y).map_or(0, |f| f.number);
                return Some(Divergence { frame: f, field: "(end)".into(), expected: "end of trace".into(), got: "more frames".into() });
            }
            (Some(x), Some(y)) if x == y => continue,
            (Some(x), Some(y)) => {
                let (fx, fy) = (parse_line(x)?, parse_line(y)?);
                let n = fx.fields.len().max(fy.fields.len());
                for i in 0..n {
                    let ex = fx.fields.get(i);
                    let gy = fy.fields.get(i);
                    if ex != gy {
                        let field = ex.or(gy).map_or(String::new(), |e| e.0.clone());
                        return Some(Divergence {
                            frame: fx.number,
                            field,
                            expected: ex.map_or("(none)".into(), |e| e.1.clone()),
                            got: gy.map_or("(none)".into(), |e| e.1.clone()),
                        });
                    }
                }
                return Some(Divergence { frame: fx.number, field: "(frame number)".into(), expected: fx.number.to_string(), got: fy.number.to_string() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares() {
        let a = "1 R 7133ca4a P 12.00 1195.00 5 S 224.00 386.00 1\n2 R 7133ca4a P 12.50 1195.00 5 S 224.00 386.00 1\n";
        let b = "1 R 7133ca4a P 12.00 1195.00 5 S 224.00 386.00 1\n2 R 7133ca4a P 12.50 1195.00 5 S 220.00 386.00 1\n";
        let f = parse_line(a.lines().next().unwrap()).unwrap();
        assert_eq!(f.fields[1], ("P0.x".to_string(), "12.00".to_string()));
        assert_eq!(first_divergence(a, a), None);
        let d = first_divergence(a, b).unwrap();
        assert_eq!((d.frame, d.field.as_str(), d.got.as_str()), (2, "S0.x", "220.00"));
    }
}
