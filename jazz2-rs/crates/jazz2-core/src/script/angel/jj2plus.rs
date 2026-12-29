//! The JJ2+ API for the compiler: the generated tables of [`super::jj2plus_api`] made into a [`Registry`], and
//! the script source loader (`#include` resolved, each file once, as the C++ `ScriptLoader` does).

use super::jj2plus_api::{FuncKind, ENUMS, FUNCDEFS, FUNCS, PROPS, TYPES};
use super::types::{NativeFunc, NativeProp, NativeType, Registry};

/// The registry of the "Legacy" (`.j2as`) context: function ids index [`FUNCS`], property ids [`PROPS`]
pub fn registry() -> Registry {
    let mut r = Registry::default();
    for (name, value) in TYPES {
        r.types.push(NativeType { name: name.to_string(), value_type: *value, props: Vec::new(), methods: Vec::new(), ctors: Vec::new() });
    }
    let type_of = |r: &Registry, name: &str| r.types.iter().position(|t| t.name == name);
    for (id, (kind, ns, ty, decl)) in FUNCS.iter().enumerate() {
        // (an auto handle, `@+`, is a handle to this VM: the C++ registers some so AngelScript keeps the reference
        // counts right through its generic calls)
        let f = NativeFunc { ns: ns.to_string(), decl: decl.replace("@+", "@"), id };
        match kind {
            FuncKind::Global => r.funcs.push(f),
            FuncKind::Method | FuncKind::Ctor => {
                let Some(t) = type_of(&r, ty) else { continue };
                if *kind == FuncKind::Method {
                    r.types[t].methods.push(f);
                } else {
                    r.types[t].ctors.push(f);
                }
            }
        }
    }
    for (id, (ns, ty, decl)) in PROPS.iter().enumerate() {
        let p = NativeProp { ns: ns.to_string(), decl: decl.to_string(), id };
        if ty.is_empty() {
            r.props.push(p);
        } else if let Some(t) = type_of(&r, ty) {
            r.types[t].props.push(p);
        }
    }
    for (ns, name, values) in ENUMS {
        r.enums.push((ns.to_string(), name.to_string(), values.iter().map(|(n, v)| (n.to_string(), *v)).collect()));
    }
    for (ns, decl) in FUNCDEFS {
        r.funcdefs.push((ns.to_string(), decl.to_string()));
    }
    r.prelude = super::jj2plus_api::PRELUDE.to_string();
    r
}

const MLLE_HEAD: &str = "shared interface MLLEWeaponApply { bool Apply(uint, se::WeaponHook@ = null, jjSTREAM@ = null, uint8 = 0); }";
const MLLE_APPLY: &str = "if (WeaponHook is null)
					@WeaponHook = hookPrefix < 0 ? se::DefaultWeaponHook() : se::DefaultWeaponHook(hookPrefix);
				if (i <= weapons.length && weapons[i - 1] !is null)
					weapons[i - 1].Apply(i, WeaponHook, param, crateEvent);";

/// A script and the files it includes, joined as `ScriptLoader::AddScriptFromFile()` adds its sections: each
/// file once, an included file after the one that names it. `read` finds a file by the name written; like in
/// the C++, an include that is not found is ignored (the script may still compile), and an empty one fails.
pub fn preprocess(name: &str, read: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut seen = vec![name.to_ascii_lowercase()];
    let mut out = String::new();
    let main = read(name)?;
    section(main, read, &mut seen, &mut out)?;
    Some(out)
}

fn section(src: String, read: &mut dyn FnMut(&str) -> Option<String>, seen: &mut Vec<String>, out: &mut String) -> Option<()> {
    if src.is_empty() {
        return None;
    }
    let mut b = src.into_bytes();
    exclude_ifs(&mut b);
    let includes = take_includes(&mut b);
    out.push_str(&String::from_utf8_lossy(&b));
    out.push('\n');
    // (a comment left open ends with its file)
    let mut i = 0;
    while i < b.len() {
        let n = token_len(&b, i);
        if b[i..].starts_with(b"/*") && (n < 4 || !b[i..i + n].ends_with(b"*/")) {
            out.push_str("*/\n");
        }
        i += n;
    }
    for mut inc in includes {
        // MLLE's own include is handled natively (`LevelScriptLoader::OnProcessInclude()`)
        if inc.starts_with("MLLE-Include-") && inc.ends_with(".asc") {
            // (except for the weapons, which are script objects)
            let weapons = inc.ends_with("w.asc");
            if !seen.iter().any(|s| s == "mlle") {
                seen.push("mlle".into());
                let fill = |on: &'static str| if weapons { on } else { "" };
                let code = include_str!("mlle_setup.as");
                let code = code.replacen("/*HEAD*/", fill(MLLE_HEAD), 1).replacen("/*HOOK*/", fill("se::WeaponHook@ WeaponHook;"), 1);
                out.push_str(&code.replacen("/*ARGS*/", fill("array<MLLEWeaponApply@> weapons"), 1).replacen("/*APPLY*/", fill(MLLE_APPLY), 1));
                out.push('\n');
            }
            if !weapons {
                continue;
            }
            inc = "SEweapon.asc".to_string();
        }
        let key = inc.to_ascii_lowercase();
        if seen.contains(&key) {
            continue;
        }
        if let Some(text) = read(&inc) {
            seen.push(key);
            section(text, read, seen, out)?;
        }
    }
    Some(())
}

/// The length of the comment, string or word at `i` (1 for any other character), so that directives inside
/// comments and strings are not seen
fn token_len(b: &[u8], i: usize) -> usize {
    let rest = &b[i..];
    let find = |pat: &[u8], from: usize| rest[from.min(rest.len())..].windows(pat.len()).position(|w| w == pat).map(|p| p + from);
    if rest.starts_with(b"//") {
        return find(b"\n", 2).unwrap_or(rest.len());
    }
    if rest.starts_with(b"/*") {
        return find(b"*/", 2).map_or(rest.len(), |p| p + 2);
    }
    if rest.starts_with(b"\"\"\"") {
        return find(b"\"\"\"", 3).map_or(rest.len(), |p| p + 3);
    }
    if rest[0] == b'"' || rest[0] == b'\'' {
        let mut n = 1;
        while n < rest.len() && rest[n] != rest[0] && rest[n] != b'\n' {
            n += if rest[n] == b'\\' { 2 } else { 1 };
        }
        return (n + 1).min(rest.len());
    }
    rest.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count().max(1)
}

fn blank(b: &mut [u8]) {
    b.iter_mut().filter(|c| **c != b'\n').for_each(|c| *c = b' ');
}

/// The directive word after the `#` at `i`: its start and end
fn directive(b: &[u8], i: usize) -> (usize, usize) {
    (i + 1, if i + 1 < b.len() { i + 1 + token_len(b, i + 1) } else { i + 1 })
}

fn skip_spaces(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The symbols `LevelScriptLoader` defines for `#if`
fn defined(word: &[u8]) -> bool {
    match word {
        b"Resurrection" | b"MAX_AMMUNITION" | b"WITH_AUDIO" | b"WITH_VORBIS" | b"WITH_OPENMPT" | b"WITH_THREADS" => true,
        b"TARGET_WINDOWS" => cfg!(windows),
        b"TARGET_APPLE" => cfg!(target_vendor = "apple"),
        b"TARGET_UNIX" => cfg!(all(unix, not(target_vendor = "apple"))),
        _ => false,
    }
}

/// `#if SYMBOL` ... `#endif`: the code of an undefined symbol is blanked (line breaks stay)
fn exclude_ifs(b: &mut [u8]) {
    let mut i = 0;
    let mut nested = 0;
    while i < b.len() {
        if b[i] != b'#' {
            i += token_len(b, i);
            continue;
        }
        let start = i;
        let (w, end) = directive(b, i);
        i = end;
        if &b[w..end] == b"if" {
            let s = skip_spaces(b, end);
            if s >= b.len() || !(b[s].is_ascii_alphabetic() || b[s] == b'_') {
                continue;
            }
            i = s + token_len(b, s);
            let on = defined(&b[s..i]);
            blank(&mut b[start..i]);
            if on {
                nested += 1;
                continue;
            }
            let mut depth = 0;
            while i < b.len() {
                let mut n = token_len(b, i);
                let mut last = false;
                if b[i] == b'#' {
                    let (w, end) = directive(b, i);
                    n = end - i;
                    match &b[w..end] {
                        b"if" => depth += 1,
                        b"endif" if depth == 0 => last = true,
                        b"endif" => depth -= 1,
                        _ => {}
                    }
                }
                blank(&mut b[i..i + n]);
                i += n;
                if last {
                    break;
                }
            }
        } else if &b[w..end] == b"endif" && nested > 0 {
            blank(&mut b[start..end]);
            nested -= 1;
        }
    }
}

/// Blanks the `#include` directives (and `#!` lines) and returns the names, in order; `#pragma` stays for the lexer
fn take_includes(b: &mut [u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'#' {
            i += token_len(b, i);
            continue;
        }
        let start = i;
        let (w, end) = directive(b, i);
        i = end;
        if &b[w..end] == b"include" {
            let s = skip_spaces(b, end);
            if s < b.len() && (b[s] == b'"' || b[s] == b'\'') {
                i = s + token_len(b, s);
                if i > s + 2 {
                    found.push(String::from_utf8_lossy(&b[s + 1..i - 1]).into_owned());
                }
                blank(&mut b[start..i]);
            }
        } else if &b[w..end] == b"pragma" || &b[w..end] == b"!" {
            let shebang = b[w] == b'!';
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            if shebang {
                blank(&mut b[start..i]);
            }
        }
    }
    found
}

/// The texture style settings of a `jjLAYER` (`wave`, `cylinder`, ...): as JJ2+ 6.6d, all views of one block
pub const TEXTURE_TYPES: [&str; 7] =
    ["jjLAYERWARPHORIZON", "jjLAYERTUNNEL", "jjLAYERCYLINDER", "jjLAYERMENU", "jjLAYERTILEMENU", "jjLAYERWAVE", "jjLAYERREFLECTION"];

/// The declarations of the block's slots: two floats, three bytes, a flag and a byte that is also `fade`
pub const TEXTURE_SLOTS: [&str; 7] = ["float x", "float y", "uint8 red", "uint8 green", "uint8 blue", "bool option", "uint8 fade"];

/// Which slot of the shared block a texture style member is (`wave.amplitudeX` and `cylinder.fadePositionX`: 0)
pub fn texture_slot(ty: &str, name: &str) -> Option<usize> {
    if !TEXTURE_TYPES.contains(&ty) {
        return None;
    }
    Some(match name {
        "fadePositionX" | "pivotX" | "amplitudeX" => 0,
        "fadePositionY" | "pivotY" | "top" | "amplitudeY" => 1,
        "_red" | "palrow16" | "tintOpacity" | "wavelengthX" => 2,
        "_green" | "palrow32" | "distance" | "wavelengthY" => 3,
        "_blue" | "palrow256" | "distortion" | "waveSpeed" => 4,
        "stars" | "spiral" | "halfSize" | "lightToDark" | "fullSize" | "blur" | "distortionAngle" => 5,
        "fade" | "tintColor" => 6,
        _ => return None,
    })
}
