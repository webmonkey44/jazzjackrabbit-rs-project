//! jjadmin-console: a Cisco IOS style command line for jjadmin.
//!
//!   jjadmin-console [CONFIG | SOCKET]
//!
//! It connects to the socket of a running jjadmin (from CONFIG's `control`, or JJADMIN_SOCKET, or
//! ./jjadmin.sock). Words may be shortened while they stay unique, `?` lists what may come next, Tab
//! completes, `do` runs an exec command from config mode, `no` undoes a setting. `enable` asks for the
//! admin password; until then the console can only look, and never sees player addresses.
//!
//! Over SSH: give it its own port with an sshd Match block that forces this command; see
//! `jjadmin-console --ssh-example` and NETWORK.md.

#[allow(dead_code)]
#[path = "../config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../json.rs"]
mod json;

use config::{split_args, FILE_ONLY, SETTINGS};
use json::Value;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------------
// Connection

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;

struct Client {
    r: BufReader<Stream>,
    w: Stream,
}

impl Client {
    fn connect(path: &Path) -> Result<Client, String> {
        let s = Stream::connect(path).map_err(|e| format!("cannot reach jjadmin at {}: {e}", path.display()))?;
        Ok(Client { w: s.try_clone().map_err(|e| e.to_string())?, r: BufReader::new(s) })
    }

    /// One request; Err for a reply that starts with "% "
    fn req(&mut self, line: &str) -> Result<String, String> {
        self.w.write_all(format!("{line}\n").as_bytes()).map_err(|e| format!("jjadmin went away: {e}"))?;
        let mut out = String::new();
        loop {
            let mut l = String::new();
            if self.r.read_line(&mut l).map_err(|e| e.to_string())? == 0 {
                return Err("jjadmin went away".into());
            }
            let l = l.trim_end_matches('\n');
            if l == "." {
                break;
            }
            // Server text (log lines, chat, player names) must not drive the terminal: no escape sequences
            out.extend(l.strip_prefix('.').unwrap_or(l).chars().map(|c| if c.is_control() && c != '\t' { '?' } else { c }));
            out.push('\n');
        }
        match out.strip_prefix("% ") {
            Some(e) => Err(e.trim_end().to_string()),
            None => Ok(out),
        }
    }
}

fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '"', '\\', '\t']) {
        return s.into();
    }
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

// ---------------------------------------------------------------------------------------------------
// Terminal: no termios in std, so stty switches the line discipline and a thread feeds key bytes

struct Term {
    saved: Option<String>,
}

impl Term {
    fn raw() -> Term {
        let stty = |args: &[&str]| std::process::Command::new("stty").args(args).stdin(std::process::Stdio::inherit()).output().ok();
        let saved = stty(&["-g"]).filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        if saved.is_some() {
            stty(&["-icanon", "-echo", "-isig", "-ixon", "min", "1", "time", "0"]);
        }
        Term { saved }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        if let Some(s) = &self.saved {
            let _ = std::process::Command::new("stty").arg(s).stdin(std::process::Stdio::inherit()).status();
        }
    }
}

fn key_reader() -> Receiver<u8> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = [0u8; 64];
        let mut stdin = std::io::stdin();
        while let Ok(n) = stdin.read(&mut b) {
            if n == 0 {
                break;
            }
            for &c in &b[..n] {
                if tx.send(c).is_err() {
                    return;
                }
            }
        }
    });
    rx
}

fn out(s: &str) {
    // Output processing stays on (stty leaves opost), so the terminal still turns \n into \r\n
    let mut o = std::io::stdout();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

// ---------------------------------------------------------------------------------------------------
// Command table. Lowercase words are keywords, UPPER is one value, UPPER+ one or more, UPPER* any.

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Exec,
    Config,
    Server,
}

struct Cmd {
    pat: &'static str,
    mode: Mode,
    privileged: bool,
    help: &'static str,
}

const fn c(pat: &'static str, mode: Mode, privileged: bool, help: &'static str) -> Cmd {
    Cmd { pat, mode, privileged, help }
}

use Mode::*;
const CMDS: &[Cmd] = &[
    c("enable", Exec, false, "Turn on privileged commands"),
    c("disable", Exec, true, "Turn off privileged commands"),
    c("exit", Exec, false, "Leave the console"),
    c("quit", Exec, false, "Leave the console"),
    c("logout", Exec, false, "Leave the console"),
    c("help", Exec, false, "How the console works"),
    c("show servers", Exec, false, "All servers: state, players, level"),
    c("show server SERVER", Exec, false, "One server's settings and process"),
    c("show status SERVER", Exec, false, "One server's live game state"),
    c("show players SERVER", Exec, false, "Players with scores and connection"),
    c("show players SERVER detail", Exec, false, "Players with every field the server reports"),
    c("show playlist SERVER", Exec, false, "The server's playlist"),
    c("show running-config", Exec, false, "The jjadmin configuration"),
    c("show settings", Exec, false, "Settings that config mode can change"),
    c("show version", Exec, false, "Console and protocol versions"),
    c("show history", Exec, false, "Commands typed in this session"),
    c("show bans SERVER", Exec, true, "Bans of this server session"),
    c("show log SERVER", Exec, true, "Last lines of the server log"),
    c("show log SERVER LINES", Exec, true, "Last LINES lines of the server log"),
    c("show config-file SERVER", Exec, true, "The server's own config file"),
    c("show json SERVER", Exec, true, "Keys of the server's JSON config"),
    c("monitor SERVER", Exec, true, "Follow the server log; any key stops"),
    c("start SERVER", Exec, true, "Start a server (and what it needs)"),
    c("stop SERVER", Exec, true, "Stop a server (and what needs it)"),
    c("restart SERVER", Exec, true, "Stop and start a server"),
    c("kick SERVER PLAYER", Exec, true, "Disconnect a player"),
    c("ban SERVER PLAYER REASON*", Exec, true, "Ban a player's ID and address, and kick"),
    c("unban SERVER KEY", Exec, true, "Lift a ban (player ID or address)"),
    c("kill SERVER PLAYER", Exec, true, "Kill a player's character (respawns)"),
    c("team SERVER PLAYER TEAM", Exec, true, "Move a player to a team"),
    c("next SERVER", Exec, true, "Load the next level now"),
    c("skip SERVER", Exec, true, "End the pre-game wait, start the round"),
    c("level SERVER LEVEL", Exec, true, "Load a level now"),
    c("gamemode SERVER MODE", Exec, true, "Change the game mode now"),
    c("playlist SERVER INDEX", Exec, true, "Jump to a playlist entry"),
    c("say SERVER TEXT+", Exec, true, "Message to every player"),
    c("set SERVER VAR VALUE+", Exec, true, "Change a game setting now (not saved)"),
    c("balance SERVER", Exec, true, "Balance the teams"),
    c("reset-points SERVER", Exec, true, "Set everyone's points to zero"),
    c("vote-cancel SERVER", Exec, true, "Cancel the running vote"),
    c("reload SERVER", Exec, true, "Re-read the server's config file, live"),
    c("send SERVER LINE+", Exec, true, "Any console command, as typed"),
    c("configure terminal", Exec, true, "Change the configuration"),
    c("write memory", Exec, true, "Save the configuration"),
    c("server SERVER", Config, true, "Configure a server"),
    c("server SERVER kind KIND program PROGRAM", Config, true, "Add a server"),
    c("no server SERVER", Config, true, "Remove a stopped server from the config"),
    c("do LINE+", Config, true, "Run an exec command"),
    c("exit", Config, true, "Back to exec mode"),
    c("end", Config, true, "Back to exec mode"),
    c("json KEY VALUE+", Server, true, "Set a key in the server's JSON config"),
    c("no json KEY", Server, true, "Remove a key from the server's JSON config"),
    c("do LINE+", Server, true, "Run an exec command"),
    c("exit", Server, true, "Back to config mode"),
    c("end", Server, true, "Back to exec mode"),
];

const KW_HELP: &[(&str, &str)] = &[
    ("show", "Show running system information"),
    ("configure", "Enter configuration mode"),
    ("terminal", "Configure from this terminal"),
    ("write", "Save the configuration"),
    ("memory", "To the config file"),
    ("no", "Undo a setting"),
    ("detail", "Every field"),
    ("kind", "Server kind"),
    ("program", "Program to run"),
];

const MODES: &[&str] = &["battle", "teambattle", "race", "teamrace", "treasurehunt", "teamtreasurehunt", "capturetheflag", "cooperation"];
const VARS: &[&str] = &["kills", "laps", "treasure", "name", "welcome", "spawning", "teamselect", "autobalance", "friendlyfire", "teamcount"];
const KINDS: &[&str] = &["jj2", "resurrection", "bridge", "custom"];

fn param_help(p: &str) -> &'static str {
    match p.trim_end_matches(['+', '*']) {
        "SERVER" => "Server name",
        "PLAYER" => "Player: #index or name",
        "REASON" => "Reason, shown in the ban list",
        "KEY" => "Player ID, address or JSON key",
        "TEAM" => "Team number (0, 1, ...)",
        "LEVEL" => "Level: episode/level or level",
        "MODE" => "battle, ctf, race, treasurehunt, ...",
        "INDEX" => "Playlist entry, from 0",
        "TEXT" => "Text",
        "VAR" => "kills, laps, treasure, name, welcome, ...",
        "VALUE" => "Value",
        "LINE" => "Command line",
        "LINES" => "Number of lines",
        "KIND" => "jj2, resurrection, bridge or custom",
        "PROGRAM" => "./NAME: a program in the new server's dir",
        _ => "Value",
    }
}

/// Server settings are config-server commands of their own, spelled with dashes
fn setting_word(key: &str) -> String {
    key.replace('_', "-")
}

// ---------------------------------------------------------------------------------------------------
// Matching

struct Pat {
    words: Vec<String>,
    help: String,
    id: String,
}

enum Parse {
    Run { id: String, args: Vec<String> },
    Error(String),
}

struct Console {
    cl: Client,
    privileged: bool,
    mode: Mode,
    server: String,
    history: Vec<String>,
    keys: Option<Receiver<u8>>,
    servers_cache: Vec<(String, String)>,
    /// Piped input (no terminal): commands and the enable password come from here
    lines: Option<std::io::Lines<std::io::StdinLock<'static>>>,
}

fn is_param(w: &str) -> bool {
    w.chars().next().map_or(false, |c| c.is_ascii_uppercase())
}

impl Console {
    fn pats(&self) -> Vec<Pat> {
        let mut v: Vec<Pat> = CMDS
            .iter()
            .filter(|c| c.mode == self.mode && (!c.privileged || self.privileged || c.mode != Exec))
            .map(|c| Pat { words: c.pat.split(' ').map(String::from).collect(), help: c.help.into(), id: c.pat.into() })
            .collect();
        if self.mode == Server {
            let kind = self.servers_cache.iter().find(|(n, _)| *n == self.server).map(|(_, k)| k.clone()).unwrap_or_default();
            for (k, only, help) in SETTINGS {
                if only.map_or(false, |o| o.as_str() != kind) || FILE_ONLY.contains(k) || (*k == "args" && kind == "jj2") {
                    continue;
                }
                let w = setting_word(k);
                let yes_no = matches!(*k, "autostart" | "list" | "upnp");
                v.push(Pat { words: vec![w.clone(), "VALUE+".into()], help: help.to_string(), id: format!("setting {k}") });
                if yes_no {
                    v.push(Pat { words: vec![w.clone()], help: help.to_string(), id: format!("setting {k}") });
                }
                v.push(Pat { words: vec!["no".into(), w], help: format!("Clear: {help}"), id: format!("unset {k}") });
            }
        }
        v
    }

    /// Resolves typed words against the patterns: (patterns still possible, resolved words) or an error
    /// with the index of the bad word
    fn resolve(&self, toks: &[String]) -> Result<(Vec<Pat>, Vec<String>), (usize, String)> {
        let mut alive = self.pats();
        let mut resolved = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            let mut kws: Vec<String> = alive.iter().filter_map(|p| p.words.get(i).or_else(|| p.words.last().filter(|w| w.ends_with(['+', '*'])))).filter(|w| !is_param(w)).cloned().collect();
            kws.sort();
            kws.dedup();
            let lower = t.to_ascii_lowercase();
            let exact = kws.iter().find(|k| **k == lower).cloned();
            let pref: Vec<&String> = kws.iter().filter(|k| k.starts_with(&lower)).collect();
            let kw = exact.or_else(|| if pref.len() == 1 { Some(pref[0].clone()) } else { None });
            let has_param = alive.iter().any(|p| param_at(&p.words, i).is_some());
            if kw.is_none() && pref.len() > 1 && !has_param {
                return Err((i, format!("Ambiguous command: \"{t}\"")));
            }
            alive.retain(|p| match (p.words.get(i), param_at(&p.words, i)) {
                (Some(w), None) => Some(w) == kw.as_ref(),
                (_, Some(_)) => kw.is_none() || p.words.get(i).map_or(true, |w| is_param(w)),
                _ => false,
            });
            if alive.is_empty() {
                return Err((i, "Invalid input detected at '^' marker.".into()));
            }
            resolved.push(kw.unwrap_or_else(|| t.clone()));
        }
        Ok((alive, resolved))
    }

    fn parse(&self, line: &str) -> Parse {
        let toks = split_args(line);
        match self.resolve(&toks) {
            Err((i, m)) => Parse::Error(caret(line, &toks, i, &m)),
            Ok((alive, resolved)) => {
                let done: Vec<&Pat> = alive.iter().filter(|p| complete(&p.words, toks.len())).collect();
                let Some(p) = done.first() else { return Parse::Error("% Incomplete command.".into()) };
                let mut args = Vec::new();
                let mut rest = Vec::new();
                for (i, t) in resolved.iter().enumerate() {
                    match param_at(&p.words, i) {
                        Some(w) if w.ends_with(['+', '*']) => rest.push(t.clone()),
                        Some(_) => args.push(t.clone()),
                        None => {}
                    }
                }
                if !rest.is_empty() || p.words.last().map_or(false, |w| w.ends_with(['+', '*'])) {
                    args.push(rest.join(" "));
                }
                Parse::Run { id: p.id.clone(), args }
            }
        }
    }

    /// What may come next, for `?` and Tab: (word, help)
    fn candidates(&mut self, line: &str) -> Vec<(String, String)> {
        let ends_space = line.is_empty() || line.ends_with(' ');
        let mut toks = split_args(line);
        let partial = if ends_space { String::new() } else { toks.pop().unwrap_or_default() };
        let Ok((alive, resolved)) = self.resolve(&toks) else { return vec![] };
        let i = toks.len();
        let mut out: Vec<(String, String)> = Vec::new();
        let mut push = |w: String, h: String| {
            if !out.iter().any(|(x, _)| *x == w) {
                out.push((w, h));
            }
        };
        let mut cr = false;
        let lp = partial.to_ascii_lowercase();
        for p in &alive {
            if partial.is_empty() && complete(&p.words, i) {
                cr = true;
            }
            let Some(w) = p.words.get(i).or_else(|| p.words.last().filter(|w| w.ends_with(['+', '*']) && i >= p.words.len())) else { continue };
            if is_param(w) {
                let base = w.trim_end_matches(['+', '*']).to_string();
                for v in self_values(&base, &resolved, &p.words, &self.servers_cache) {
                    if v.to_ascii_lowercase().starts_with(&lp) {
                        push(v, String::new());
                    }
                }
                if partial.is_empty() {
                    push(base.clone(), param_help(w).into());
                }
            } else if w.starts_with(&lp) {
                let h = if p.words.len() == i + 1 || is_param(p.words.get(i + 1).map_or("", |s| s)) && p.words.len() <= i + 2 { p.help.clone() } else { KW_HELP.iter().find(|(k, _)| k == w).map_or(p.help.clone(), |(_, h)| h.to_string()) };
                push(w.clone(), h);
            }
        }
        // Players come from the live state of the server named earlier on the line
        if alive.iter().any(|p| p.words.get(i).map_or(false, |w| w == "PLAYER")) {
            if let Some(srv) = alive.iter().find_map(|p| p.words.iter().position(|w| w == "SERVER").and_then(|k| resolved.get(k))) {
                for (w, h) in self.player_values(srv) {
                    if w.to_ascii_lowercase().starts_with(&lp) {
                        out.insert(0, (w, h));
                    }
                }
            }
        }
        if alive.iter().any(|p| p.words.get(i).map_or(false, |w| w == "KEY")) && self.mode == Server {
            if let Ok(t) = self.cl.req(&format!("json {}", quote_arg(&self.server))) {
                for l in t.lines() {
                    if let Some((k, v)) = l.split_once('\t') {
                        if k.to_ascii_lowercase().starts_with(&lp) {
                            out.push((k.into(), v.chars().take(40).collect()));
                        }
                    }
                }
            }
        }
        if cr {
            out.push(("<cr>".into(), String::new()));
        }
        out
    }

    fn player_values(&mut self, server: &str) -> Vec<(String, String)> {
        let Ok(t) = self.cl.req(&format!("live {}", quote_arg(server))) else { return vec![] };
        let Ok(v) = json::parse(t.trim()) else { return vec![] };
        v.arr("players").iter().filter(|p| p.num("index") >= 0).map(|p| (format!("#{}", p.num("index")), p.str("name").to_string())).collect()
    }
}

/// Static values a parameter may take, for completion
fn self_values(base: &str, _resolved: &[String], _words: &[String], servers: &[(String, String)]) -> Vec<String> {
    let list: Vec<String> = match base {
        "SERVER" => servers.iter().map(|(n, _)| n.clone()).collect(),
        "MODE" => MODES.iter().map(|s| s.to_string()).collect(),
        "VAR" => VARS.iter().map(|s| s.to_string()).collect(),
        "KIND" => KINDS.iter().map(|s| s.to_string()).collect(),
        _ => vec![],
    };
    list
}

/// The pattern word that takes a value at position i (the rest word repeats)
fn param_at(words: &[String], i: usize) -> Option<&String> {
    match words.get(i) {
        Some(w) if is_param(w) => Some(w),
        Some(_) => None,
        None => words.last().filter(|w| w.ends_with(['+', '*'])),
    }
}

/// Whether n typed words make a whole command of this pattern
fn complete(words: &[String], n: usize) -> bool {
    match words.last() {
        Some(w) if w.ends_with('+') => n >= words.len(),
        Some(w) if w.ends_with('*') => n + 1 >= words.len(),
        _ => n == words.len(),
    }
}

fn caret(line: &str, toks: &[String], i: usize, msg: &str) -> String {
    // Find where the bad word starts in the typed line
    let mut pos = 0;
    let mut from = 0;
    for (k, t) in toks.iter().enumerate() {
        let probe = t.split_whitespace().next().unwrap_or(t);
        if let Some(p) = line[from..].find(probe) {
            if k == i {
                pos = from + p;
                break;
            }
            from += p + probe.len();
        }
    }
    format!("{}^\n% {msg}", " ".repeat(pos + 2))
}

// ---------------------------------------------------------------------------------------------------
// Output helpers

fn table(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..n).map(|c| rows.iter().map(|r| r.get(c).map_or(0, |s| s.chars().count())).max().unwrap_or(0)).collect();
    let mut s = String::new();
    for r in rows {
        let line: Vec<String> = r.iter().enumerate().map(|(c, v)| format!("{v:<w$}", w = widths[c])).collect();
        s += line.join("  ").trim_end();
        s.push('\n');
    }
    s
}

fn uptime(secs: u64) -> String {
    if secs == 0 {
        return "-".into();
    }
    if secs >= 86400 {
        format!("{}d{:02}h", secs / 86400, secs % 86400 / 3600)
    } else {
        format!("{:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
    }
}

fn kb(k: &str) -> String {
    match k.parse::<u64>() {
        Ok(0) | Err(_) => "-".into(),
        Ok(k) => format!("{:.1}M", k as f64 / 1024.0),
    }
}

fn loss(p: &Value) -> String {
    if p.get("lossPermille").is_none() {
        return "-".into();
    }
    format!("{:.1}%", p.num("lossPermille") as f64 / 10.0)
}

fn opt(p: &Value, k: &str, suffix: &str) -> String {
    if p.get(k).is_none() {
        "-".into()
    } else {
        format!("{}{suffix}", p.num(k))
    }
}

// ---------------------------------------------------------------------------------------------------
// Commands

impl Console {
    fn refresh_servers(&mut self) {
        if let Ok(t) = self.cl.req("list") {
            self.servers_cache = t.lines().filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                Some((f.first()?.to_string(), f.get(1)?.to_string()))
            }).collect();
        }
    }

    fn prompt(&self) -> String {
        let end = if self.privileged { "#" } else { ">" };
        match self.mode {
            Exec => format!("jjadmin{end}"),
            Config => "jjadmin(config)#".into(),
            Server => format!("jjadmin(config-server-{})#", self.server),
        }
    }

    fn game(&mut self, server: &str, line: &str) -> Result<String, String> {
        self.cl.req(&format!("cmd {} {line}", quote_arg(server)))
    }

    fn live(&mut self, server: &str) -> Result<Value, String> {
        let t = self.cl.req(&format!("live {}", quote_arg(server)))?;
        json::parse(t.trim()).map_err(|e| format!("bad live state: {e}"))
    }

    /// `#2` stays, a name of a spawned player becomes its #index (names may hold spaces)
    fn who(&mut self, server: &str, p: &str) -> String {
        if p.starts_with('#') {
            return p.into();
        }
        if p.bytes().all(|b| b.is_ascii_digit()) && !p.is_empty() {
            return format!("#{p}");
        }
        if let Ok(v) = self.live(server) {
            if let Some(x) = v.arr("players").iter().find(|x| x.str("name").eq_ignore_ascii_case(p) && x.num("index") >= 0) {
                return format!("#{}", x.num("index"));
            }
        }
        p.into()
    }

    fn run(&mut self, line: &str) -> Result<String, String> {
        let line = line.trim();
        if line.is_empty() || line.starts_with('!') {
            return Ok(String::new());
        }
        let (id, a) = match self.parse(line) {
            Parse::Run { id, args } => (id, args),
            Parse::Error(e) => {
                // A privileged command typed before enable: say so rather than "invalid input"
                if !self.privileged && self.mode == Exec {
                    self.privileged = true;
                    let known = self.resolve(&split_args(line)).is_ok();
                    self.privileged = false;
                    if known {
                        return Ok("% Privileged command: type enable first\n".into());
                    }
                }
                return Ok(e);
            }
        };
        let arg = |i: usize| a.get(i).cloned().unwrap_or_default();
        let q = |i: usize| quote_arg(&a.get(i).cloned().unwrap_or_default());
        Ok(match id.as_str() {
            "enable" => {
                let pw = self.read_secret("Password: ")?;
                match self.cl.req(&format!("auth {}", quote_arg(&pw))) {
                    Ok(_) => {
                        self.privileged = true;
                        String::new()
                    }
                    Err(e) => format!("% Access denied ({e})"),
                }
            }
            "disable" => {
                // The socket keeps the login: reconnect to drop it
                let path = socket_path_from_args();
                self.cl = Client::connect(&path)?;
                self.privileged = false;
                String::new()
            }
            "exit" | "quit" | "logout" if self.mode == Exec => return Err("exit".into()),
            "exit" => {
                self.mode = if self.mode == Server { Config } else { Exec };
                String::new()
            }
            "end" => {
                self.mode = Exec;
                String::new()
            }
            "help" => HELP.into(),
            "show servers" => self.show_servers()?,
            "show server SERVER" => {
                let t = self.cl.req(&format!("show {}", q(0)))?;
                table(&t.lines().map(|l| l.splitn(2, '\t').map(String::from).collect()).collect::<Vec<_>>())
            }
            "show status SERVER" => self.show_status(&arg(0))?,
            "show players SERVER" => self.show_players(&arg(0), false)?,
            "show players SERVER detail" => self.show_players(&arg(0), true)?,
            "show playlist SERVER" => {
                let v = self.live(&arg(0))?;
                let cur = v.num("playlistIndex");
                let mut rows = vec![vec!["".into(), "Index".into(), "Level".into(), "Mode".into()]];
                for (i, e) in v.arr("playlist").iter().enumerate() {
                    rows.push(vec![if i as i64 == cur { "*".into() } else { "".into() }, i.to_string(), e.str("level").into(), e.str("mode").into()]);
                }
                if rows.len() == 1 {
                    "No playlist: the level's own next level is used.\n".into()
                } else {
                    table(&rows)
                }
            }
            "show running-config" => self.running_config()?,
            "show settings" => {
                let mut rows = vec![vec!["Setting".into(), "For".into(), "Meaning".into()]];
                for (k, kind, h) in SETTINGS {
                    let note = if FILE_ONLY.contains(k) { " (jjadmin.conf only)" } else { "" };
                    rows.push(vec![setting_word(k), kind.map_or("all".into(), |k| k.as_str().to_string()), format!("{h}{note}")]);
                }
                rows.push(vec!["json KEY VALUE".into(), "resurrection".into(), "A key of server.json; reload applies it live".into()]);
                table(&rows)
            }
            "show version" => format!("jjadmin-console {}\nResurrection protocol in this build: 3.9.0 (accepts 3.9.0)\n", env!("CARGO_PKG_VERSION")),
            "show history" => self.history.iter().enumerate().map(|(i, h)| format!("{:>4}  {h}\n", i + 1)).collect(),
            "show bans SERVER" => {
                let v = self.live(&arg(0))?;
                let mut rows = vec![vec!["Kind".into(), "Key".into(), "Note".into()]];
                for b in v.arr("bans") {
                    rows.push(vec![b.str("kind").into(), b.str("key").into(), b.str("note").into()]);
                }
                if rows.len() == 1 {
                    "No bans.\n".into()
                } else {
                    table(&rows)
                }
            }
            "show log SERVER" => self.cl.req(&format!("log {} 30", q(0)))?,
            "show log SERVER LINES" => self.cl.req(&format!("log {} {}", q(0), q(1)))?,
            "show config-file SERVER" => self.cl.req(&format!("file {}", q(0)))?,
            "show json SERVER" => {
                let t = self.cl.req(&format!("json {}", q(0)))?;
                table(&t.lines().map(|l| l.splitn(2, '\t').map(String::from).collect()).collect::<Vec<_>>())
            }
            "monitor SERVER" => self.monitor(&arg(0))?,
            "start SERVER" => self.cl.req(&format!("start {}", q(0)))?,
            "stop SERVER" => self.cl.req(&format!("stop {}", q(0)))?,
            "restart SERVER" => self.cl.req(&format!("restart {}", q(0)))?,
            "kick SERVER PLAYER" => {
                let w = self.who(&arg(0), &arg(1));
                self.game(&arg(0), &format!("/kick {w}"))?
            }
            "ban SERVER PLAYER REASON*" => {
                let w = self.who(&arg(0), &arg(1));
                self.game(&arg(0), format!("/ban {w} {}", arg(2)).trim_end())?
            }
            "unban SERVER KEY" => self.game(&arg(0), &format!("/unban {}", arg(1)))?,
            "kill SERVER PLAYER" => {
                let w = self.who(&arg(0), &arg(1));
                self.game(&arg(0), &format!("/kill {w}"))?
            }
            "team SERVER PLAYER TEAM" => {
                let w = self.who(&arg(0), &arg(1));
                self.game(&arg(0), &format!("/setteam {} {}", w.trim_start_matches('#'), arg(2)))?
            }
            "next SERVER" => self.game(&arg(0), "/next")?,
            "skip SERVER" => self.game(&arg(0), "/skip")?,
            "level SERVER LEVEL" => self.game(&arg(0), &format!("/set level {}", arg(1)))?,
            "gamemode SERVER MODE" => self.game(&arg(0), &format!("/set mode {}", arg(1)))?,
            "playlist SERVER INDEX" => self.game(&arg(0), &format!("/playlist {}", arg(1)))?,
            "say SERVER TEXT+" => self.game(&arg(0), &format!("/alert {}", arg(1)))?,
            "set SERVER VAR VALUE+" => self.game(&arg(0), &format!("/set {} {}", arg(1), arg(2)))?,
            "balance SERVER" => self.game(&arg(0), "/balance")?,
            "reset-points SERVER" => self.game(&arg(0), "/reset points")?,
            "vote-cancel SERVER" => self.game(&arg(0), "/vote cancel")?,
            "reload SERVER" => self.game(&arg(0), "/refresh")?,
            "send SERVER LINE+" => {
                // As typed: the words after the server name, quotes and all
                let raw = line.splitn(3, char::is_whitespace).nth(2).unwrap_or("").trim();
                self.game(&arg(0), raw)?
            }
            "configure terminal" => {
                self.mode = Config;
                "Enter configuration commands, one per line. End with end or Ctrl+Z.\n".into()
            }
            "write memory" => "Building configuration...\n[OK] (jjadmin saves each change as it is made)\n".into(),
            "server SERVER" => {
                self.refresh_servers();
                if !self.servers_cache.iter().any(|(n, _)| *n == arg(0)) {
                    return Ok(format!("% No server {}. Add one with: server {} kind KIND program PROGRAM\n", arg(0), arg(0)));
                }
                self.server = arg(0);
                self.mode = Server;
                String::new()
            }
            "server SERVER kind KIND program PROGRAM" => {
                let r = self.cl.req(&format!("create {} {} {}", q(0), q(1), q(2)))?;
                self.refresh_servers();
                self.server = arg(0);
                self.mode = Server;
                r
            }
            "no server SERVER" => {
                let r = self.cl.req(&format!("delete {}", q(0)))?;
                self.refresh_servers();
                r
            }
            "do LINE+" => {
                let saved = self.mode;
                self.mode = Exec;
                let raw = line.split_once(char::is_whitespace).map_or("", |x| x.1);
                let r = self.run(raw);
                if self.mode == Exec {
                    self.mode = saved;
                }
                r?
            }
            "json KEY VALUE+" => {
                let raw = line.splitn(3, char::is_whitespace).nth(2).unwrap_or("").trim();
                self.cl.req(&format!("jset {} {} {raw}", quote_arg(&self.server), q(0)))?
            }
            "no json KEY" => self.cl.req(&format!("junset {} {}", quote_arg(&self.server), q(0)))?,
            s if s.starts_with("setting ") => {
                let key = &s[8..];
                // The value as typed after the setting word: quotes inside args must survive
                let raw = line.split_once(char::is_whitespace).map_or("", |x| x.1).trim();
                let v = if a.is_empty() || raw.is_empty() { "yes".to_string() } else { raw.to_string() };
                self.cl.req(&format!("set {} {key} {}", quote_arg(&self.server), quote_arg(&v)))?
            }
            s if s.starts_with("unset ") => self.cl.req(&format!("unset {} {}", quote_arg(&self.server), &s[6..]))?,
            other => format!("% Not handled: {other}\n"),
        })
    }

    fn show_servers(&mut self) -> Result<String, String> {
        let t = self.cl.req("list")?;
        let mut rows = vec![["Name", "Kind", "State", "PID", "Uptime", "Memory", "Restarts", "Auto", "Players", "Level"].iter().map(|s| s.to_string()).collect::<Vec<_>>()];
        for l in t.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 10 {
                continue;
            }
            rows.push(vec![f[0].into(), f[1].into(), f[2].into(), f[3].into(), uptime(f[4].parse().unwrap_or(0)), kb(f[5]), f[6].into(), f[7].into(), f[8].into(), f[9].into()]);
        }
        Ok(table(&rows))
    }

    fn show_status(&mut self, s: &str) -> Result<String, String> {
        let v = self.live(s)?;
        let mut o = String::new();
        o += &format!("{} is {} (protocol {})\n", s, v.str("state"), v.str("protocol"));
        o += &format!("  Name {}\n", v.str("name"));
        o += &format!("  Level {} \"{}\", mode {}\n", v.str("level"), v.str("levelTitle"), v.str("mode"));
        if v.num("timeLeftSecs") > 0 {
            o += &format!("  Time left {}\n", uptime(v.num("timeLeftSecs") as u64));
        }
        o += &format!("  Players {} of {}, round starts with {}\n", v.arr("players").len(), v.num("maxPlayers"), v.num("minPlayers"));
        o += &format!("  Limits: kills {}, laps {}, treasure {}, idle kick {}\n", v.num("totalKills"), v.num("totalLaps"), v.num("totalTreasure"), if v.num("idleKickSecs") > 0 { format!("{} s", v.num("idleKickSecs")) } else { "off".into() });
        o += &format!("  Friendly fire {}, team selection {}\n", if v.flag("friendlyFire") { "on" } else { "off" }, if v.flag("teamSelection") { "on" } else { "off" });
        if v.num("playlistLength") > 0 {
            o += &format!("  Playlist entry {} of {}\n", v.num("playlistIndex"), v.num("playlistLength"));
        }
        if let Some(Value::Arr(b)) = v.get("bans") {
            o += &format!("  Bans {}\n", b.len());
        }
        o += &format!("  Frame {}, state written at unix time {}\n", v.num("frame"), v.num("time"));
        Ok(o)
    }

    fn show_players(&mut self, s: &str, detail: bool) -> Result<String, String> {
        let v = self.live(s)?;
        let ps = v.arr("players");
        if ps.is_empty() {
            return Ok("Nobody connected.\n".into());
        }
        let mut head = vec!["#", "Name", "Team", "Pos", "Points", "K/D", "Ping", "Loss", "Idle", "State"];
        if self.privileged {
            head.push("Address");
        }
        if detail {
            head.extend(["Jitter", "In B/s", "Out B/s", "Pkts", "HP", "Lives", "X,Y", "Laps", "Treasure", "Admin"]);
            if self.privileged {
                head.push("Player ID");
            }
        }
        let mut rows = vec![head.iter().map(|s| s.to_string()).collect::<Vec<_>>()];
        for p in ps {
            let mut r = vec![
                if p.num("index") >= 0 { p.num("index").to_string() } else { "-".into() },
                p.str("name").into(),
                if p.num("team") >= 0 { p.num("team").to_string() } else { "-".into() },
                p.num("position").to_string(),
                p.num("points").to_string(),
                format!("{}/{}", p.num("kills"), p.num("deaths")),
                // JJ2 servers have no ping measurement: how long ago the client was last heard instead
                if p.get("pingMs").is_none() && p.get("lastHeardMs").is_some() { format!("heard {}ms", p.num("lastHeardMs")) } else { opt(p, "pingMs", "ms") },
                loss(p),
                format!("{}s", p.num("idleSecs")),
                p.str("levelState").into(),
            ];
            if self.privileged {
                r.push(p.str("address").into());
            }
            if detail {
                r.extend([
                    opt(p, "jitterMs", "ms"),
                    opt(p, "bytesInPerSec", ""),
                    opt(p, "bytesOutPerSec", ""),
                    opt(p, "packetsInWindow", ""),
                    opt(p, "health", ""),
                    opt(p, "lives", ""),
                    if p.get("x").is_some() { format!("{},{}", p.num("x"), p.num("y")) } else { "-".into() },
                    p.num("laps").to_string(),
                    p.num("treasure").to_string(),
                    if p.flag("admin") { "yes".into() } else { "".into() },
                ]);
                if self.privileged {
                    r.push(p.str("uuid").into());
                }
            }
            rows.push(r);
        }
        Ok(table(&rows))
    }

    fn running_config(&mut self) -> Result<String, String> {
        let t = self.cl.req("list")?;
        let mut o = String::from("Building configuration...\n\nCurrent configuration:\n!\n");
        for l in t.lines() {
            let name = l.split('\t').next().unwrap_or("");
            let s = self.cl.req(&format!("show {}", quote_arg(name)))?;
            o += &format!("server {name}\n");
            for kv in s.lines() {
                let Some((k, v)) = kv.split_once('\t') else { continue };
                if matches!(k, "state" | "last_exit" | "restarts" | "dir_abs" | "argv") {
                    continue;
                }
                match (k, v) {
                    (_, "") => {}
                    ("autostart" | "list" | "upnp", "no") => o += &format!(" no {}\n", setting_word(k)),
                    ("autostart" | "list" | "upnp", "yes") => o += &format!(" {}\n", setting_word(k)),
                    _ => o += &format!(" {} {v}\n", setting_word(k)),
                }
            }
            o += "!\n";
        }
        o += "end\n";
        Ok(o)
    }

    fn monitor(&mut self, s: &str) -> Result<String, String> {
        let Some(keys) = self.keys.take() else { return Ok("% monitor needs a terminal\n".into()) };
        out(&format!("Following the log of {s}; press any key to stop.\n"));
        let mut last = self.cl.req(&format!("log {} 15", quote_arg(s))).unwrap_or_default();
        out(&last);
        let res = loop {
            match keys.recv_timeout(Duration::from_secs(1)) {
                Ok(_) => break Ok(String::new()),
                Err(RecvTimeoutError::Disconnected) => break Err("input closed".to_string()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = match self.cl.req(&format!("log {} 200", quote_arg(s))) {
                Ok(t) => t,
                Err(e) => break Err(e),
            };
            // Print the lines after the overlap with what was shown last time
            let old: Vec<&str> = last.lines().collect();
            let new: Vec<&str> = now.lines().collect();
            let mut start = 0;
            if let Some(tail) = old.last() {
                if let Some(p) = new.iter().rposition(|l| l == tail) {
                    start = p + 1;
                }
            }
            for l in &new[start..] {
                out(&format!("{l}\n"));
            }
            last = now;
        };
        self.keys = Some(keys);
        res
    }

    fn read_secret(&mut self, prompt: &str) -> Result<String, String> {
        out(prompt);
        let mut s = String::new();
        match &self.keys {
            Some(k) => loop {
                match k.recv().map_err(|_| "input closed")? {
                    b'\r' | b'\n' => break,
                    3 => {
                        s.clear();
                        break;
                    }
                    8 | 127 => {
                        s.pop();
                    }
                    c => s.push(c as char),
                }
                if s.len() > 200 {
                    break;
                }
            },
            None => {
                s = self.lines.as_mut().and_then(|l| l.next()).and_then(Result::ok).ok_or("input closed")?;
            }
        }
        out("\n");
        Ok(s)
    }

    /// Line editor: ? lists, Tab completes, arrows walk the history, Ctrl+U clears, Ctrl+W drops a word,
    /// Ctrl+C drops the line, Ctrl+Z goes back to exec mode, Ctrl+D on an empty line leaves.
    fn read_line(&mut self) -> Option<String> {
        let keys = self.keys.take()?;
        let mut buf = String::new();
        let mut hist = self.history.len();
        let mut utf8: Vec<u8> = Vec::new();
        out(&self.prompt());
        let result = loop {
            let Ok(c) = keys.recv() else { break None };
            match c {
                b'\r' | b'\n' => {
                    out("\n");
                    break Some(buf);
                }
                3 => {
                    out("^C\n");
                    buf.clear();
                    out(&self.prompt());
                }
                4 if buf.is_empty() => {
                    out("\n");
                    break Some("exit".into());
                }
                26 => {
                    out("^Z\n");
                    break Some("end".into());
                }
                8 | 127 => {
                    if buf.pop().is_some() {
                        out("\x08 \x08");
                    }
                }
                21 => {
                    for _ in 0..buf.chars().count() {
                        out("\x08 \x08");
                    }
                    buf.clear();
                }
                23 => {
                    while buf.ends_with(' ') {
                        buf.pop();
                        out("\x08 \x08");
                    }
                    while !buf.is_empty() && !buf.ends_with(' ') {
                        buf.pop();
                        out("\x08 \x08");
                    }
                }
                27 => {
                    // ESC [ A / B: history; the rest of an escape sequence is ignored
                    let a = keys.recv_timeout(Duration::from_millis(50)).ok();
                    let b = keys.recv_timeout(Duration::from_millis(50)).ok();
                    if a == Some(b'[') && (b == Some(b'A') || b == Some(b'B')) {
                        if b == Some(b'A') && hist > 0 {
                            hist -= 1;
                        } else if b == Some(b'B') && hist < self.history.len() {
                            hist += 1;
                        }
                        for _ in 0..buf.chars().count() {
                            out("\x08 \x08");
                        }
                        buf = self.history.get(hist).cloned().unwrap_or_default();
                        out(&buf);
                    }
                }
                b'?' => {
                    out("?\n");
                    let help = self.help_text(&buf);
                    out(&help);
                    out(&format!("{}{buf}", self.prompt()));
                }
                b'\t' => {
                    let add = self.complete_word(&buf);
                    buf += &add;
                    out(&add);
                }
                c if c >= 0x80 => {
                    utf8.push(c);
                    if let Ok(s) = std::str::from_utf8(&utf8) {
                        buf += s;
                        out(s);
                        utf8.clear();
                    } else if utf8.len() >= 4 {
                        utf8.clear();
                    }
                }
                c if c >= 0x20 => {
                    if buf.len() < 1000 {
                        buf.push(c as char);
                        out(&(c as char).to_string());
                    }
                }
                _ => {}
            }
        };
        self.keys = Some(keys);
        result
    }

    fn help_text(&mut self, buf: &str) -> String {
        let cands = self.candidates(buf);
        if cands.is_empty() {
            // Say why: an ambiguous word reads better than "unrecognized"
            let mut toks = split_args(buf);
            if !(buf.is_empty() || buf.ends_with(' ')) {
                toks.pop();
            }
            if let Err((_, m)) = self.resolve(&toks) {
                if m.starts_with("Ambiguous") {
                    return format!("% {m}\n");
                }
            }
            return "% Unrecognized command\n".into();
        }
        let w = cands.iter().map(|(c, _)| c.len()).max().unwrap_or(0).max(12);
        cands.iter().map(|(c, h)| format!("  {c:<w$}  {h}\n")).collect()
    }

    fn complete_word(&mut self, buf: &str) -> String {
        if buf.is_empty() || buf.ends_with(' ') {
            return String::new();
        }
        let partial = split_args(buf).pop().unwrap_or_default();
        let words: Vec<String> = self.candidates(buf).into_iter().map(|(c, _)| c).filter(|c| c != "<cr>" && !is_param(c)).collect();
        match words.as_slice() {
            [one] => format!("{} ", one.get(partial.len()..).unwrap_or("")),
            [] => String::new(),
            many => {
                // Longest common prefix
                let mut p = many[0].clone();
                for m in many {
                    while !m.starts_with(&p) {
                        p.pop();
                    }
                }
                p.get(partial.len()..).unwrap_or("").to_string()
            }
        }
    }
}

const HELP: &str = "Help may be requested at any point in a command by entering a question mark '?'.
If nothing matches, the help list will be empty and you must back up until entering a '?' shows the
available options.
Two styles of help are provided:
1. Full help is available when you are ready to enter a command argument (e.g. 'show ?') and describes
   each possible argument.
2. Partial help is provided when an abbreviated argument is entered and you want to know what arguments
   match the input (e.g. 'show pr?').
Words may be shortened while they stay unique: 'sh pl jj2' is 'show players jj2'.
Live changes (kick, ban, level, gamemode, set) apply now and are not saved. Config mode changes are
saved at once and apply when the server restarts; for a Resurrection server, 'json' edits server.json
and 'reload SERVER' applies it without a restart.
";

fn socket_path_from_args() -> PathBuf {
    let arg = std::env::args().nth(1).filter(|a| !a.starts_with("--"));
    if let Some(a) = arg {
        let p = PathBuf::from(&a);
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if std::fs::metadata(&p).map_or(false, |m| m.file_type().is_socket()) {
                return p;
            }
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            let base = p.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            let mut in_admin = false;
            let mut control = "jjadmin.sock".to_string();
            for l in text.lines() {
                let l = l.trim();
                if l.starts_with('[') {
                    in_admin = l == "[admin]";
                } else if in_admin {
                    if let Some((k, v)) = l.split_once('=') {
                        if k.trim() == "control" {
                            control = v.trim().to_string();
                        }
                    }
                }
            }
            return base.join(control);
        }
        return p;
    }
    std::env::var_os("JJADMIN_SOCKET").map_or_else(|| PathBuf::from("jjadmin.sock"), PathBuf::from)
}

const SSH_EXAMPLE: &str = "# /etc/ssh/sshd_config.d/jjadmin.conf: the console on its own SSH port.
# Make a user for it (or use the one that runs jjadmin), allow that user's group on the socket with
# control_group in jjadmin.conf, add the port to the firewall, then: systemctl reload ssh
# If sshd is socket-activated (ssh.socket), Port lines are ignored: put the same settings with Port 2222,
# AllowUsers, ForceCommand and DisableForwarding yes in a file of their own, and run a second
# \"sshd -D -f FILE\" from its own service. CONFIG may also be the socket path itself.
Port 22
Port 2222
Match LocalPort 2222
    AllowUsers jjadmin
    ForceCommand /opt/jjadmin/jjadmin-console /opt/jjadmin/jjadmin.conf
    PermitTTY yes
    AllowTcpForwarding no
    AllowAgentForwarding no
    X11Forwarding no
    PermitTunnel no
";

#[cfg(unix)]
fn main() {
    if std::env::args().any(|a| a == "--ssh-example") {
        print!("{SSH_EXAMPLE}");
        return;
    }
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        eprintln!("usage: jjadmin-console [CONFIG | SOCKET] [--ssh-example]");
        return;
    }
    let path = socket_path_from_args();
    let cl = match Client::connect(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("jjadmin-console: {e}");
            std::process::exit(1);
        }
    };
    let tty = std::io::stdin().is_terminal();
    let _term = if tty { Some(Term::raw()) } else { None };
    let mut con = Console { cl, privileged: false, mode: Exec, server: String::new(), history: Vec::new(), keys: if tty { Some(key_reader()) } else { None }, servers_cache: Vec::new(), lines: None };
    con.refresh_servers();
    if tty {
        out("\njjadmin console. Type ? for help; enable for admin commands.\n\n");
    }
    if !tty {
        con.lines = Some(std::io::stdin().lock().lines());
    }
    loop {
        let line = if tty {
            match con.read_line() {
                Some(l) => l,
                None => break,
            }
        } else {
            // Piped (scripts, ssh without a terminal): a trailing ? asks for help
            let Some(Ok(l)) = con.lines.as_mut().and_then(|l| l.next()) else { break };
            if let Some(b) = l.strip_suffix('?') {
                out(&con.help_text(b));
                continue;
            }
            l
        };
        if !line.trim().is_empty() && con.history.last() != Some(&line) {
            con.history.push(line.clone());
            if con.history.len() > 200 {
                con.history.remove(0);
            }
        }
        match con.run(&line) {
            Ok(t) => {
                out(&t);
                if !t.is_empty() && !t.ends_with('\n') {
                    out("\n");
                }
            }
            Err(e) if e == "exit" => break,
            Err(e) => out(&format!("% {e}\n")),
        }
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("jjadmin-console needs a Unix socket; use the web page on this system");
    std::process::exit(1);
}
