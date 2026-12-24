//! `nCine::I18n`: the gettext `.mo` catalogue of the chosen language and the `_()` family (`tr`, `trx`, `trn`,
//! `trf`), the plural rule of the catalogue's header (`Plural-Forms: ... plural=EXPR;`, the C++ evaluator), the
//! names of the supported languages and the system's preferred languages.
//!
//! A loaded catalogue lives for the rest of the run (the menus keep `&'static str`s); each file is read once, so
//! switching languages back and forth doesn't grow the memory.

// `_x` / `_n` have no caller in the ported menus yet (the level texts and the multiplayer pages use them)
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// `I18n::ContextSeparator`
pub const CONTEXT_SEPARATOR: char = '\u{4}';

/// `SupportedLanguages`
pub const LANGUAGES: [(&str, &str); 36] = [
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("be", "БЕЛАРУСКАЯ"),
    ("bg", "БЪЛГАРСКИ"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνική"),
    ("en", "English"),
    ("es", "Español"),
    ("et", "Eesti"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("gl", "Galego"),
    ("gr", "Greek"),
    ("he", "Hebrew"),
    ("hr", "Hrvatski"),
    ("hu", "Magyar"),
    ("it", "Italiano"),
    ("lt", "Lietuvių"),
    ("lv", "Latviešu"),
    ("mo", "ЛИМБА МОЛДОВЕНЯСКЭ"),
    ("nb", "Norsk (Bokmål)"),
    ("nl", "Nederlands"),
    ("nn", "Norsk (Nynorsk)"),
    ("no", "Norsk"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "РУССКИЙ"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sr", "Srpski"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("ua", "УКРАЇНСЬКА"),
];

/// `TryRemoveLanguageSpecifiers()`
pub fn remove_specifiers(id: &str) -> &str {
    id.split(['-', '_', '.', '@']).next().unwrap_or("")
}

/// `GetLanguageName()`: a binary search comparing `strncmp(base, id, base.len())`, as the C++ does (so a one-letter
/// or empty id finds whichever name the search meets first)
pub fn language_name(id: &str) -> Option<&'static str> {
    let base = remove_specifiers(id).to_lowercase();
    let b = base.as_bytes();
    let (mut bottom, mut top) = (0usize, LANGUAGES.len());
    while bottom < top {
        let i = (bottom + top) / 2;
        let ident = LANGUAGES[i].0.as_bytes();
        // `strncmp`: up to `b.len()` bytes, the shorter string ending in a NUL
        let mut ord = std::cmp::Ordering::Equal;
        for k in 0..b.len() {
            let (x, y) = (b[k], ident.get(k).copied().unwrap_or(0));
            if x != y || x == 0 {
                ord = x.cmp(&y);
                break;
            }
        }
        match ord {
            std::cmp::Ordering::Less => top = i,
            std::cmp::Ordering::Greater => bottom = i + 1,
            std::cmp::Ordering::Equal => return Some(LANGUAGES[i].1),
        }
    }
    None
}

/// The parsed `plural=` expression (`ExpressionToken`)
#[derive(Debug)]
enum Expr {
    Unknown,
    Value(i32),
    Variable,
    Bin(u8, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
}

impl Expr {
    fn eval(&self, n: i32) -> i32 {
        match self {
            Expr::Unknown => i32::MIN,
            Expr::Value(v) => *v,
            Expr::Variable => n,
            Expr::Ternary(c, l, r) => {
                if c.eval(n) != 0 {
                    l.eval(n)
                } else {
                    r.eval(n)
                }
            }
            Expr::Bin(op, l, r) => {
                let (a, b) = (l.eval(n), r.eval(n));
                match op {
                    b'+' => a.wrapping_add(b),
                    b'-' => a.wrapping_sub(b),
                    b'*' => a.wrapping_mul(b),
                    b'/' => a.checked_div(b).unwrap_or(0),
                    b'%' => a.checked_rem(b).unwrap_or(0),
                    b'&' => (a != 0 && b != 0) as i32,
                    b'|' => (a != 0 || b != 0) as i32,
                    b'=' => (a == b) as i32,
                    b'!' => (a != b) as i32,
                    b'<' => (a < b) as i32,
                    b'l' => (a <= b) as i32,
                    b'g' => (a >= b) as i32,
                    b'>' => (a > b) as i32,
                    _ => i32::MIN,
                }
            }
        }
    }

    fn has_unknown(&self) -> bool {
        match self {
            Expr::Unknown => true,
            Expr::Value(_) | Expr::Variable => false,
            Expr::Bin(_, l, r) => l.has_unknown() || r.has_unknown(),
            Expr::Ternary(c, l, r) => c.has_unknown() || l.has_unknown() || r.has_unknown(),
        }
    }

    /// `(n != 1)`
    fn default_rule() -> Expr {
        Expr::Bin(b'!', Box::new(Expr::Variable), Box::new(Expr::Value(1)))
    }
}

/// `I18n::Evaluator` over the bytes after `plural=` (NUL-terminated as the C++ reads them)
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn at(&self, k: usize) -> u8 {
        self.s.get(self.i + k).copied().unwrap_or(0)
    }

    fn spaces(&mut self) {
        while self.at(0) == b' ' {
            self.i += 1;
        }
    }

    /// `strtol(s, &end, 10)`: leading whitespace and a sign too
    fn number(&mut self, negative: bool) -> Expr {
        while matches!(self.at(0), b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            self.i += 1;
        }
        let mut neg = false;
        if matches!(self.at(0), b'+' | b'-') && self.at(1).is_ascii_digit() {
            neg = self.at(0) == b'-';
            self.i += 1;
        }
        let mut v: i64 = 0;
        while self.at(0).is_ascii_digit() {
            v = (v * 10 + (self.at(0) - b'0') as i64).min(i64::from(i32::MAX) + 1);
            self.i += 1;
        }
        let v = if neg { -v } else { v };
        let v = v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        Expr::Value(if negative { v.wrapping_neg() } else { v })
    }

    fn atom(&mut self) -> Expr {
        self.spaces();
        let c = self.at(0);
        if c == b'(' {
            self.i += 1;
            let e = self.ternary();
            self.spaces();
            if self.at(0) == b')' {
                self.i += 1;
                return e;
            }
            Expr::Unknown
        } else if c == b'n' {
            self.i += 1;
            Expr::Variable
        } else if c.is_ascii_digit() {
            self.number(false)
        } else if c == b'-' && self.at(1).is_ascii_digit() {
            self.i += 1;
            self.number(true)
        } else {
            Expr::Unknown
        }
    }

    fn factors(&mut self) -> Expr {
        let mut left = self.atom();
        while self.at(0) != 0 {
            match self.at(0) {
                op @ (b'*' | b'/' | b'%') => {
                    self.i += 1;
                    left = Expr::Bin(op, Box::new(left), Box::new(self.atom()));
                }
                b' ' => self.i += 1,
                _ => break,
            }
        }
        left
    }

    fn summands(&mut self) -> Expr {
        let mut left = self.factors();
        while self.at(0) != 0 {
            match self.at(0) {
                op @ (b'+' | b'-') => {
                    self.i += 1;
                    left = Expr::Bin(op, Box::new(left), Box::new(self.factors()));
                }
                b' ' => self.i += 1,
                _ => break,
            }
        }
        left
    }

    fn comparison(&mut self) -> Expr {
        let mut left = self.summands();
        while self.at(0) != 0 {
            let (op, len) = match (self.at(0), self.at(1)) {
                (b'=', b'=') => (b'=', 2),
                (b'!', b'=') => (b'!', 2),
                (b'<', b'=') => (b'l', 2),
                (b'>', b'=') => (b'g', 2),
                (b'<', _) => (b'<', 1),
                (b'>', _) => (b'>', 1),
                (b' ', _) => {
                    self.i += 1;
                    continue;
                }
                _ => break,
            };
            self.i += len;
            left = Expr::Bin(op, Box::new(left), Box::new(self.summands()));
        }
        left
    }

    fn condition(&mut self) -> Expr {
        let mut left = self.comparison();
        while self.at(0) != 0 {
            let op = match (self.at(0), self.at(1)) {
                (b'&', b'&') => b'&',
                (b'|', b'|') => b'|',
                (b' ', _) => {
                    self.i += 1;
                    continue;
                }
                _ => break,
            };
            self.i += 2;
            left = Expr::Bin(op, Box::new(left), Box::new(self.comparison()));
        }
        left
    }

    fn ternary(&mut self) -> Expr {
        let cond = self.condition();
        self.spaces();
        if self.at(0) != b'?' {
            return cond;
        }
        self.i += 1;
        let left = self.ternary();
        self.spaces();
        if self.at(0) != b':' {
            // an incomplete ternary marks the condition unknown
            return Expr::Unknown;
        }
        self.i += 1;
        let right = self.ternary();
        Expr::Ternary(Box::new(cond), Box::new(left), Box::new(right))
    }
}

/// `Evaluator::Parse()`
fn parse_plural(s: &[u8]) -> Option<Expr> {
    let mut p = Parser { s, i: 0 };
    let e = p.ternary();
    p.spaces();
    if !matches!(p.at(0), 0 | b';' | b'\r' | b'\n') || e.has_unknown() {
        return None;
    }
    Some(e)
}

/// `ExtractPluralExpression()`
fn plural_expression(header: Option<&str>) -> Expr {
    header
        .and_then(|h| h.find("plural=").map(|i| &h[i + "plural=".len()..]))
        .and_then(|s| parse_plural(s.as_bytes()))
        .unwrap_or_else(Expr::default_rule)
}

/// A loaded `.mo` file
pub struct Catalog {
    /// msgid (up to its first NUL, as `strcmp` compares a plural entry) -> msgstr (the plural forms NUL-separated)
    map: HashMap<String, String>,
    plural: Expr,
}

impl Catalog {
    /// `LoadFromFile()`
    pub fn parse(data: &[u8]) -> Option<Catalog> {
        if data.len() < 32 || data.len() > 16 * 1024 * 1024 {
            return None;
        }
        let be = match u32::from_le_bytes(data[0..4].try_into().ok()?) {
            0x9504_12de => false,
            0xde12_0495 => true,
            _ => return None,
        };
        let rd = |o: usize| -> Option<u32> {
            let b: [u8; 4] = data.get(o..o + 4)?.try_into().ok()?;
            Some(if be { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
        };
        let count = rd(8)? as usize;
        let (orig, trans) = (rd(12)? as usize, rd(16)? as usize);
        if count == 0 || orig + count > data.len() || trans + count > data.len() {
            return None;
        }
        let mut map = HashMap::with_capacity(count);
        for i in 0..count {
            let (Some(ol), Some(oo), Some(tl), Some(to)) = (rd(orig + i * 8), rd(orig + i * 8 + 4), rd(trans + i * 8), rd(trans + i * 8 + 4)) else {
                continue;
            };
            let (Some(o), Some(t)) = (data.get(oo as usize..(oo + ol) as usize), data.get(to as usize..(to + tl) as usize)) else {
                continue;
            };
            let o = o.split(|&b| b == 0).next().unwrap_or(&[]);
            map.insert(String::from_utf8_lossy(o).into_owned(), String::from_utf8_lossy(t).into_owned());
        }
        let plural = plural_expression(map.get("").map(|s| s.as_str()));
        Some(Catalog { map, plural })
    }

    /// `LookupTranslation()`
    pub fn lookup(&self, msgid: &str) -> Option<&str> {
        self.map.get(msgid).map(|s| s.as_str())
    }

    /// `LookupPlural()`: the form the rule picks (empty past the last one, as the C++ returns an empty view)
    pub fn plural<'a>(&self, n: i32, translation: &'a str) -> &'a str {
        let idx = self.plural.eval(n);
        if idx < 0 {
            return "";
        }
        translation.split('\0').nth(idx as usize).unwrap_or("")
    }

    /// `GetTranslationDescription()`
    pub fn description(&self) -> Option<&str> {
        let h = self.lookup("")?;
        let i = h.find("Language-Team:")?;
        let rest = &h[i + "Language-Team:".len()..];
        Some(rest.split('\n').next().unwrap_or("").trim())
    }
}

thread_local! {
    static CURRENT: Cell<Option<&'static Catalog>> = Cell::new(None);
    static LOADED: RefCell<HashMap<PathBuf, &'static Catalog>> = RefCell::new(HashMap::new());
}

/// `I18n::Get().LoadFromFile()`: false (and the language unchanged) when the file can't be read or isn't a catalogue
pub fn load(path: &Path) -> bool {
    let cached = LOADED.with(|l| l.borrow().get(path).copied());
    let cat = match cached {
        Some(c) => c,
        None => {
            let Some(c) = std::fs::read(path).ok().and_then(|d| Catalog::parse(&d)) else {
                if path.exists() {
                    eprintln!("Translation \"{}\" is corrupted", path.display());
                }
                return false;
            };
            let c: &'static Catalog = Box::leak(Box::new(c));
            LOADED.with(|l| l.borrow_mut().insert(path.to_path_buf(), c));
            c
        }
    };
    CURRENT.with(|c| c.set(Some(cat)));
    true
}

/// `I18n::Get().Unload()`: back to the built-in English
pub fn unload() {
    CURRENT.with(|c| c.set(None));
}

fn current() -> Option<&'static Catalog> {
    CURRENT.with(|c| c.get())
}

/// `_()`
pub fn tr(text: &'static str) -> &'static str {
    current().and_then(|c| c.lookup(text)).unwrap_or(text)
}

/// `_()` of a text that isn't static (a looked-up name), owned
pub fn tr_owned(text: &str) -> String {
    current().and_then(|c| c.lookup(text)).unwrap_or(text).to_string()
}

/// `_x()`: a text with a disambiguating context
pub fn trx(context: &str, text: &'static str) -> &'static str {
    current().and_then(|c| c.lookup(&format!("{context}{CONTEXT_SEPARATOR}{text}"))).unwrap_or(text)
}

/// `_x()` of a text that isn't static (a level's text), owned
pub fn trx_owned(context: &str, text: &str) -> String {
    current().and_then(|c| c.lookup(&format!("{context}{CONTEXT_SEPARATOR}{text}"))).unwrap_or(text).to_string()
}

/// `_n()`
pub fn trn(singular: &'static str, plural: &'static str, n: i32) -> &'static str {
    match current() {
        Some(c) => match c.lookup(singular) {
            Some(t) => c.plural(n, t),
            None => {
                if n == 1 {
                    singular
                } else {
                    plural
                }
            }
        },
        None => {
            if n == 1 {
                singular
            } else {
                plural
            }
        }
    }
}

/// `format()` of `_f()`: `{}` takes the next argument, `{N}` the N-th, `{{` / `}}` are braces
pub fn format(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0;
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '{' {
            if chars.peek().map(|&(_, c)| c) == Some('{') {
                chars.next();
                out.push('{');
                continue;
            }
            if let Some(end) = template[i..].find('}') {
                let spec = &template[i + 1..i + end];
                let idx = spec.split(':').next().unwrap_or("");
                let k = if idx.is_empty() {
                    next += 1;
                    next - 1
                } else if let Ok(k) = idx.parse::<usize>() {
                    k
                } else {
                    out.push(c);
                    continue;
                };
                out.push_str(args.get(k).copied().unwrap_or(""));
                while let Some(&(j, _)) = chars.peek() {
                    if j > i + end {
                        break;
                    }
                    chars.next();
                }
                continue;
            }
        } else if c == '}' && chars.peek().map(|&(_, c)| c) == Some('}') {
            chars.next();
        }
        out.push(c);
    }
    out
}

/// `_f()`
pub fn trf(text: &'static str, args: &[&str]) -> String {
    format(tr(text), args)
}

/// `GetPreferredLanguages()`: `LANG`, `LC_ALL` or `LC_MESSAGES` (Unix), the user's UI language (Windows)
pub fn preferred_languages() -> Vec<String> {
    #[cfg(not(windows))]
    {
        let var = ["LANG", "LC_ALL", "LC_MESSAGES"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("C"));
        let Some(raw) = var else { return Vec::new() };
        let id = raw.split(['.', '@']).next().unwrap_or("");
        if id.eq_ignore_ascii_case("C") {
            return Vec::new();
        }
        vec![id.replace('_', "-").to_lowercase()]
    }
    #[cfg(windows)]
    {
        // `GetUserPreferredUILanguages()` is Vista+; the UI language's ISO 639 name works back to XP
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
            fn GetLocaleInfoW(locale: u32, lctype: u32, data: *mut u16, len: i32) -> i32;
        }
        const LOCALE_SISO639LANGNAME: u32 = 0x59;
        const LOCALE_SISO3166CTRYNAME: u32 = 0x5a;
        let get = |lc: u32, t: u32| -> Option<String> {
            let mut buf = [0u16; 16];
            // SAFETY: the buffer and its length match
            let n = unsafe { GetLocaleInfoW(lc, t, buf.as_mut_ptr(), buf.len() as i32) };
            (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
        };
        // SAFETY: no arguments
        let lang_id = unsafe { GetUserDefaultUILanguage() } as u32;
        let Some(lang) = get(lang_id, LOCALE_SISO639LANGNAME) else { return Vec::new() };
        let id = match get(lang_id, LOCALE_SISO3166CTRYNAME) {
            Some(c) => format!("{lang}-{c}"),
            None => lang,
        };
        vec![id.to_lowercase()]
    }
}

/// `{Cache,Content}/Translations/{id}.mo`
fn load_language(content: &Path, cache: &Path, id: &str) -> bool {
    load(&cache.join("Translations").join(format!("{id}.mo"))) || load(&content.join("Translations").join(format!("{id}.mo")))
}

/// The language of the config (Main.cpp, at start)
pub fn load_saved(content: &Path, cache: &Path, id: &str) {
    if !id.is_empty() {
        load_language(content, cache, id);
    }
}

/// `TryLoadPreferredLanguage()` (a fresh config): the id loaded, if any
pub fn load_preferred(content: &Path, cache: &Path) -> Option<String> {
    for lang in preferred_languages() {
        if !lang.is_empty() && lang.len() < 6 {
            if lang == "en" {
                break;
            }
            if load_language(content, cache, &lang) {
                return Some(lang);
            }
        }
        let base = remove_specifiers(&lang);
        if base != lang && !base.is_empty() && base.len() < 6 {
            if base == "en" {
                break;
            }
            if load_language(content, cache, base) {
                return Some(base.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(rule: &str, n: i32) -> Option<i32> {
        parse_plural(rule.as_bytes()).map(|e| e.eval(n))
    }

    #[test]
    fn plural_rules() {
        // Czech, Polish, Russian, French
        let cs = "(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2;";
        assert_eq!([1, 3, 5].map(|n| eval(cs, n)), [Some(0), Some(1), Some(2)]);
        let pl = "(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);";
        assert_eq!([1, 22, 12, 25].map(|n| eval(pl, n)), [Some(0), Some(1), Some(2), Some(2)]);
        let ru = "(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2)";
        assert_eq!([21, 11, 3, 7].map(|n| eval(ru, n)), [Some(0), Some(2), Some(1), Some(2)]);
        assert_eq!([0, 1, 2].map(|n| eval("n > 1;", n)), [Some(0), Some(0), Some(1)]);
        assert_eq!(eval("n ? 1", 1), None);
        assert_eq!(eval("(n", 1), None);
        assert_eq!(eval("n x", 1), None);
    }

    #[test]
    fn names_and_format() {
        assert_eq!(language_name("pt_BR"), Some("Português"));
        assert_eq!(language_name("CS"), Some("Čeština"));
        assert_eq!(language_name("xx"), None);
        assert_eq!(language_name("fil"), None);
        assert_eq!(format("Remap Controls for Player {}", &["1"]), "Remap Controls for Player 1");
        assert_eq!(format("{1} {0} {{x}}", &["a", "b"]), "b a {x}");
    }

    /// The shipped catalogues parse, with their plural rules
    #[test]
    fn shipped_catalogues() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev/Content/Translations");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut n = 0;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|e| e.to_str()) != Some("mo") {
                continue;
            }
            let c = Catalog::parse(&std::fs::read(&p).unwrap()).unwrap_or_else(|| panic!("{}", p.display()));
            let h = c.lookup("").unwrap();
            if let Some(i) = h.find("plural=") {
                assert!(parse_plural(h[i + 7..].as_bytes()).is_some(), "{}: {}", p.display(), &h[i..]);
            }
            assert!(c.lookup("Options").is_some(), "{}", p.display());
            n += 1;
        }
        assert!(n > 10);
    }
}
