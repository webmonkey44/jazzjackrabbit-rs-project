//! Reading the constant tables out of AngelScript source (`const int NAME = 5;`,
//! `const array<uint8> NAME = {1,2,...};`, `array<string> NAME = {"a",""};`): decimal numbers, as the
//! converter writes them.

/// The text after `NAME =` (the first declaration of `name`)
fn value_of<'a>(src: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = src[from..].find(name) {
        let at = from + i;
        let before_ok = at == 0 || !is_ident(src.as_bytes()[at - 1]);
        let rest = &src[at + name.len()..];
        let after = rest.trim_start();
        if before_ok && rest.as_bytes().first().is_some_and(|&c| !is_ident(c)) && after.starts_with('=') && !after.starts_with("==") {
            return Some(after[1..].trim_start());
        }
        from = at + name.len();
    }
    None
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// `NAME = -12;`
pub fn int_const(src: &str, name: &str) -> Option<i32> {
    let v = value_of(src, name)?;
    let end = v.find(';')?;
    v[..end].trim().parse().ok()
}

/// `NAME = {1, -2, 3};` (comments inside the braces are skipped)
pub fn int_array(src: &str, name: &str) -> Option<Vec<i32>> {
    let v = value_of(src, name)?.strip_prefix('{')?;
    let end = v.find('}')?;
    let mut out = Vec::new();
    for line in v[..end].lines() {
        let line = line.split("//").next().unwrap_or("");
        for t in line.split(',') {
            let t = t.trim();
            if !t.is_empty() {
                out.push(t.parse().ok()?);
            }
        }
    }
    Some(out)
}

/// `NAME = {"a", "", "b"};` (no escapes: the converter writes file names)
pub fn string_array(src: &str, name: &str) -> Option<Vec<String>> {
    let v = value_of(src, name)?.strip_prefix('{')?;
    let inner = v[..v.find('}')?].trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    Some(inner.split(',').map(|t| t.trim().trim_matches('"').to_string()).collect())
}

/// The first string literal of the call `func("...")`
pub fn call_string_arg(src: &str, func: &str) -> Option<String> {
    let i = src.find(&format!("{func}(\""))?;
    let rest = &src[i + func.len() + 2..];
    Some(rest[..rest.find('"')?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads() {
        let s = "const int JJ1_TYPE = 6;\nconst int JJ1_TYPE2 = 7;\nconst array<int> A = {1,-2,\n 3}; // x\nconst array<string> S = {\"\",\"a.wav\"};\n jj1Load(\"x.j2a\", T);";
        assert_eq!(int_const(s, "JJ1_TYPE"), Some(6));
        assert_eq!(int_const(s, "JJ1_TYPE2"), Some(7));
        assert_eq!(int_array(s, "A"), Some(vec![1, -2, 3]));
        assert_eq!(string_array(s, "S"), Some(vec![String::new(), "a.wav".into()]));
        assert_eq!(call_string_arg(s, "jj1Load"), Some("x.j2a".into()));
        assert_eq!(int_array("const array<int> E = {};", "E"), Some(vec![]));
    }
}
