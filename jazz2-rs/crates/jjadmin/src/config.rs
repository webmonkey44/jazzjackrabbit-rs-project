//! jjadmin.conf: the admin settings and the server instances.
//!
//!   [admin]
//!   listen = 127.0.0.1:8080
//!   password = SALT:HASH            (set with `jjadmin --set-password`)
//!   control = jjadmin.sock          console socket for jjadmin-console, relative to the config file
//!   control_group = jjadmin         optional: group that may use the socket (else only this user)
//!
//!   [server jj2]
//!   kind = jj2                      jj2 | resurrection | bridge | custom
//!   dir = servers/jj2               relative to the config file
//!   program = ./jazz2-rs
//!   depends = res                   started first, and stopping it stops this one
//!   autostart = yes                 started with jjadmin and restarted if it exits
//!   config_file = resurrection.json one file the web page may edit (not for jj2)
//!   args = ...                      program arguments, {dir} = the server's dir (not for jj2: built from the settings)
//!   name, port, levels, mode, max_score, password, list, ipv6   (jj2 only)
//!
//! Comments in the file are not kept when the web page saves it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jj2,
    Resurrection,
    Bridge,
    Custom,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "jj2" => Kind::Jj2,
            "resurrection" => Kind::Resurrection,
            "bridge" => Kind::Bridge,
            "custom" => Kind::Custom,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Jj2 => "jj2",
            Kind::Resurrection => "resurrection",
            Kind::Bridge => "bridge",
            Kind::Custom => "custom",
        }
    }
}

/// Game modes a JJ2 host may run. Only modes, no cheats or debug switches (fair play).
pub const JJ2_MODES: [&str; 5] = ["battle", "ctf", "treasure", "race", "coop"];

#[derive(Clone, Debug)]
pub struct Instance {
    pub name: String,
    pub kind: Kind,
    pub dir: String,
    pub program: String,
    pub args: String,
    pub depends: Vec<String>,
    pub autostart: bool,
    pub config_file: String,
    /// jj2 settings, in file order
    pub settings: BTreeMap<String, String>,
}

impl Instance {
    pub fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", |s| s.as_str())
    }

    /// The program's arguments: built from the settings for jj2, else `args` split like a shell would
    pub fn argv(&self) -> Vec<String> {
        if self.kind != Kind::Jj2 {
            return split_args(&self.args);
        }
        let mut a: Vec<String> = ["--dir", ".", "--headless", "--mute"].iter().map(|s| s.to_string()).collect();
        let mut opt = |k: &str, v: &str| {
            if !v.is_empty() {
                a.push(k.into());
                a.push(v.into());
            }
        };
        opt("--host", self.setting("levels"));
        opt("--mode", self.setting("mode"));
        opt("--max-score", self.setting("max_score"));
        opt("--port", self.setting("port"));
        opt("--server-name", self.setting("name"));
        opt("--password", self.setting("password"));
        if self.setting("list") == "yes" {
            a.push("--list".into());
        }
        if self.setting("upnp") != "yes" {
            a.push("--no-upnp".into());
        }
        a
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub path: PathBuf,
    pub listen: String,
    pub password: String,
    pub control: String,
    pub control_group: String,
    pub instances: Vec<Instance>,
}

/// Splits an argument line: whitespace separates, double quotes group, backslash escapes inside quotes
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Names of instances and settings: letters, digits, '-' and '_' (they appear in URLs and file sections)
/// Settings the console may change, with a one-line help each. `kind` = None for all servers.
pub const SETTINGS: &[(&str, Option<Kind>, &str)] = &[
    ("program", None, "Program to run; ./x is in the server's dir"),
    ("args", None, "Program arguments, {dir} = the server's dir (not jj2)"),
    ("dir", None, "Working dir, relative to the config file"),
    ("depends", None, "Servers started first, comma-separated"),
    ("autostart", None, "yes/no: start with jjadmin, restart after a crash"),
    ("config_file", None, "One file inside the dir the admin may edit"),
    ("name", Some(Kind::Jj2), "Server name on the lists (1-30 characters)"),
    ("port", Some(Kind::Jj2), "UDP/TCP port (1-65535)"),
    ("levels", Some(Kind::Jj2), "Level cycle, comma-separated"),
    ("mode", Some(Kind::Jj2), "battle, ctf, treasure, race or coop"),
    ("max_score", Some(Kind::Jj2), "Score that ends a round (1-100)"),
    ("password", Some(Kind::Jj2), "Join password, up to 14 characters, empty for none"),
    ("list", Some(Kind::Jj2), "yes/no: on the public server lists"),
    ("upnp", Some(Kind::Jj2), "yes/no: open the port on the router"),
];

fn yes_no(v: &str) -> Result<String, String> {
    match v {
        "yes" | "on" | "true" | "1" => Ok("yes".into()),
        "no" | "off" | "false" | "0" => Ok("no".into()),
        _ => Err("expected yes or no".into()),
    }
}

/// Settings only the config file may change: which program runs, and where. Changing them from the web page
/// or the console would let an admin login run any program as this user.
pub const FILE_ONLY: &[&str] = &["program", "dir"];

/// A program for a new server from the console: a file in the server's own new dir, nothing else
pub fn check_new_program(v: &str) -> Result<String, String> {
    let name = v.strip_prefix("./").unwrap_or("");
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return Err("program must be ./NAME, a file in the new server's dir (other programs: edit jjadmin.conf)".into());
    }
    Ok(v.to_string())
}

/// Arguments set from the web page or console: no cheat switches (fair play) and no paths outside the
/// server's dir, so a stolen admin password cannot make a server write files elsewhere. jjadmin.conf
/// itself may still use any path.
pub fn check_admin_args(value: &str) -> Result<(), String> {
    for a in split_args(value) {
        let l = a.to_ascii_lowercase();
        if l.starts_with("/cheats") || l.starts_with("--cheats") {
            return Err("cheat switches cannot be set from here (fair play)".into());
        }
        // "/headless" is an option, "/etc/x" and "/log:file:/etc/x" are paths
        let outside = (a.starts_with('/') && a[1..].contains('/')) || a.starts_with('~') || a.split(['/', '\\', ':', '=']).any(|p| p == "..");
        if outside {
            return Err(format!("{a}: paths must stay inside the server's dir (other paths: edit jjadmin.conf)"));
        }
    }
    Ok(())
}

/// Checks one setting from the web page or console; Ok(value as stored). Dependencies are checked against
/// the config by the caller.
pub fn check_admin_setting(kind: Kind, key: &str, value: &str) -> Result<String, String> {
    if FILE_ONLY.contains(&key) {
        return Err(format!("{key} can only be changed in jjadmin.conf"));
    }
    if key == "args" {
        check_admin_args(value)?;
    }
    check_setting(kind, key, value)
}

/// Checks one setting; Ok(value as stored).
pub fn check_setting(kind: Kind, key: &str, value: &str) -> Result<String, String> {
    let v = value.trim();
    let one_line = |max: usize| if v.len() > max || v.chars().any(char::is_control) { Err(format!("one line, up to {max} characters")) } else { Ok(v.to_string()) };
    let Some((_, k, _)) = SETTINGS.iter().find(|(n, _, _)| *n == key) else { return Err(format!("unknown setting {key}")) };
    if k.map_or(false, |k| k != kind) {
        return Err(format!("{key} is only for {} servers", k.unwrap().as_str()));
    }
    match key {
        "program" => {
            if v.is_empty() {
                return Err("program cannot be empty".into());
            }
            one_line(300)
        }
        "args" if kind == Kind::Jj2 => Err("jj2 arguments are built from its settings".into()),
        "args" => one_line(2000),
        "dir" => one_line(300),
        "depends" => {
            let list: Vec<String> = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            if list.iter().any(|d| !valid_name(d)) {
                return Err("server names: letters, digits, - and _".into());
            }
            Ok(list.join(", "))
        }
        "autostart" | "list" | "upnp" => yes_no(v),
        "config_file" => {
            if v.contains("..") || v.starts_with('/') || v.contains('\\') {
                return Err("must stay inside the server's dir".into());
            }
            // A config file, not the program or jjadmin's own files
            let ext_ok = [".json", ".config", ".cfg", ".ini", ".conf", ".txt"].iter().any(|e| v.ends_with(e));
            if !v.is_empty() && (!ext_ok || v.starts_with("jjadmin")) {
                return Err("a .json, .config, .cfg, .ini, .conf or .txt file (not jjadmin's own)".into());
            }
            one_line(200)
        }
        "name" => {
            if v.is_empty() || v.len() > 30 || v.chars().any(char::is_control) {
                return Err("1 to 30 characters".into());
            }
            Ok(v.into())
        }
        "port" => v.parse::<u16>().ok().filter(|p| *p != 0).map(|p| p.to_string()).ok_or_else(|| "1 to 65535".into()),
        "levels" => {
            let l = v.replace(' ', "");
            if l.is_empty() || l.split(',').any(|x| !valid_name(x)) {
                return Err("comma-separated level names (letters, digits, - and _)".into());
            }
            Ok(l)
        }
        "mode" => JJ2_MODES.contains(&v).then(|| v.to_string()).ok_or_else(|| format!("one of {}", JJ2_MODES.join(", "))),
        "max_score" => v.parse::<u8>().ok().filter(|s| (1..=100).contains(s)).map(|s| s.to_string()).ok_or_else(|| "1 to 100".into()),
        "password" => {
            if v.len() > 14 || v.chars().any(|c| c.is_control() || c == ' ') {
                return Err("up to 14 characters, no spaces".into());
            }
            Ok(v.into())
        }
        _ => Err(format!("unknown setting {key}")),
    }
}

impl Instance {
    /// Applies a checked setting
    pub fn apply(&mut self, key: &str, v: String) {
        match key {
            "program" => self.program = v,
            "args" => self.args = v,
            "dir" => self.dir = v,
            "depends" => self.depends = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            "autostart" => self.autostart = v == "yes",
            "config_file" => self.config_file = v,
            _ => {
                self.settings.insert(key.into(), v);
            }
        }
    }

    /// Current value of a setting, as stored
    pub fn get(&self, key: &str) -> String {
        match key {
            "kind" => self.kind.as_str().into(),
            "program" => self.program.clone(),
            "args" => self.args.clone(),
            "dir" => self.dir.clone(),
            "depends" => self.depends.join(", "),
            "autostart" => (if self.autostart { "yes" } else { "no" }).into(),
            "config_file" => self.config_file.clone(),
            _ => self.setting(key).into(),
        }
    }
}

pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // Absolute, so server dirs do not depend on where jjadmin was started (the child's cwd changes)
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        Config::parse(&path, &text)
    }

    pub fn parse(path: &Path, text: &str) -> Result<Config, String> {
        let mut c = Config { path: path.to_path_buf(), listen: "127.0.0.1:8080".into(), password: String::new(), control: "jjadmin.sock".into(), control_group: String::new(), instances: Vec::new() };
        let mut section: Option<String> = None;
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let err = |m: &str| format!("{} line {}: {m}", path.display(), n + 1);
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                let s = s.trim();
                if s == "admin" {
                    section = Some(String::new());
                } else if let Some(name) = s.strip_prefix("server ") {
                    let name = name.trim();
                    if !valid_name(name) || c.instance(name).is_some() {
                        return Err(err("bad or repeated server name"));
                    }
                    c.instances.push(Instance {
                        name: name.into(),
                        kind: Kind::Custom,
                        dir: ".".into(),
                        program: String::new(),
                        args: String::new(),
                        depends: Vec::new(),
                        autostart: false,
                        config_file: String::new(),
                        settings: BTreeMap::new(),
                    });
                    section = Some(name.into());
                } else {
                    return Err(err("unknown section"));
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { return Err(err("expected key = value")) };
            let (k, v) = (k.trim(), v.trim().to_string());
            match section.as_deref() {
                None => return Err(err("setting before any section")),
                Some("") => match k {
                    "listen" => c.listen = v,
                    "password" => c.password = v,
                    "control" => c.control = v,
                    "control_group" => c.control_group = v,
                    _ => return Err(err("unknown admin setting")),
                },
                Some(_) => {
                    let i = c.instances.last_mut().unwrap();
                    match k {
                        "kind" => i.kind = Kind::parse(&v).ok_or_else(|| err("unknown kind"))?,
                        "dir" => i.dir = v,
                        "program" => i.program = v,
                        "args" => i.args = v,
                        "depends" => i.depends = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                        "autostart" => i.autostart = v == "yes",
                        "config_file" => i.config_file = v,
                        _ if valid_name(k) => {
                            i.settings.insert(k.into(), v);
                        }
                        _ => return Err(err("bad setting name")),
                    }
                }
            }
        }
        for i in &c.instances {
            if i.program.is_empty() {
                return Err(format!("server {}: no program", i.name));
            }
            for d in &i.depends {
                if c.instance(d).is_none() {
                    return Err(format!("server {}: unknown dependency {d}", i.name));
                }
            }
            if i.config_file.contains("..") || i.config_file.starts_with('/') || i.config_file.contains('\\') {
                return Err(format!("server {}: config_file must stay inside its dir", i.name));
            }
        }
        c.start_order().map_err(|n| format!("dependency cycle through {n}"))?;
        Ok(c)
    }

    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances.iter().find(|i| i.name == name)
    }

    pub fn control_path(&self) -> PathBuf {
        self.base_dir().join(&self.control)
    }

    pub fn base_dir(&self) -> PathBuf {
        self.path.parent().map_or_else(|| PathBuf::from("."), |p| p.to_path_buf())
    }

    pub fn dir_of(&self, i: &Instance) -> PathBuf {
        self.base_dir().join(&i.dir)
    }

    /// Instances ordered so dependencies come first; Err(name) on a cycle
    pub fn start_order(&self) -> Result<Vec<String>, String> {
        let mut done: Vec<String> = Vec::new();
        fn visit(c: &Config, n: &str, stack: &mut Vec<String>, done: &mut Vec<String>) -> Result<(), String> {
            if done.iter().any(|d| d == n) {
                return Ok(());
            }
            if stack.iter().any(|s| s == n) {
                return Err(n.into());
            }
            stack.push(n.into());
            for d in &c.instance(n).unwrap().depends {
                visit(c, d, stack, done)?;
            }
            stack.pop();
            done.push(n.into());
            Ok(())
        }
        for i in &self.instances {
            visit(self, &i.name, &mut Vec::new(), &mut done)?;
        }
        Ok(done)
    }

    /// Instances that depend on `name`, directly or not
    pub fn dependents(&self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut todo = vec![name.to_string()];
        while let Some(n) = todo.pop() {
            for i in &self.instances {
                if i.depends.contains(&n) && !out.contains(&i.name) {
                    out.push(i.name.clone());
                    todo.push(i.name.clone());
                }
            }
        }
        out
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("# jjadmin configuration (written by jjadmin; comments are not kept)\n\n[admin]\n");
        s += &format!("listen = {}\npassword = {}\ncontrol = {}\n", self.listen, self.password, self.control);
        if !self.control_group.is_empty() {
            s += &format!("control_group = {}\n", self.control_group);
        }
        for i in &self.instances {
            s += &format!("\n[server {}]\nkind = {}\ndir = {}\nprogram = {}\n", i.name, i.kind.as_str(), i.dir, i.program);
            if !i.args.is_empty() {
                s += &format!("args = {}\n", i.args);
            }
            if !i.depends.is_empty() {
                s += &format!("depends = {}\n", i.depends.join(", "));
            }
            s += &format!("autostart = {}\n", if i.autostart { "yes" } else { "no" });
            if !i.config_file.is_empty() {
                s += &format!("config_file = {}\n", i.config_file);
            }
            for (k, v) in &i.settings {
                s += &format!("{k} = {v}\n");
            }
        }
        s
    }

    /// Writes the file through a temporary one, so a crash never leaves half a config
    pub fn save(&self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_args_stay_fair_and_inside() {
        assert!(check_admin_args("/headless /server server.json /log:file:server.log").is_ok());
        assert!(check_admin_args("--res-server {dir}/server.json").is_ok());
        assert!(check_admin_args("/headless /cheats").is_err());
        assert!(check_admin_args("/CHEATS-unlock").is_err());
        assert!(check_admin_args("/log:file:~/.bashrc").is_err());
        assert!(check_admin_args("--wav ../../x.wav").is_err());
        assert!(check_admin_args("--wav \"~/x.wav\"").is_err());
        assert!(check_admin_args("/config /etc/x").is_err());
        assert!(check_admin_setting(Kind::Resurrection, "args", "/server /cheats").is_err());
    }

    const SAMPLE: &str = "[admin]\nlisten = 127.0.0.1:9\n\n[server res]\nkind = resurrection\nprogram = ./jazz2\nargs = /headless /server \"a b.json\"\n\n[server bridge]\nkind = bridge\nprogram = ./resbridge\ndepends = res\n\n[server jj2]\nkind = jj2\nprogram = ./jazz2-rs\nlevels = battle1,battle2\nmode = battle\nname = Test server\nlist = yes\n";

    #[test]
    fn parse_and_order() {
        let c = Config::parse(Path::new("x.conf"), SAMPLE).unwrap();
        assert_eq!(c.listen, "127.0.0.1:9");
        assert_eq!(c.instance("res").unwrap().argv(), vec!["/headless", "/server", "a b.json"]);
        let o = c.start_order().unwrap();
        assert!(o.iter().position(|n| n == "res") < o.iter().position(|n| n == "bridge"));
        assert_eq!(c.dependents("res"), vec!["bridge"]);
        let a = c.instance("jj2").unwrap().argv();
        assert!(a.windows(2).any(|w| w == ["--server-name", "Test server"]));
        assert!(a.contains(&"--list".to_string()) && a.contains(&"--no-upnp".to_string()));
        // round trip
        let c2 = Config::parse(Path::new("x.conf"), &c.to_text()).unwrap();
        assert_eq!(c2.to_text(), c.to_text());
    }

    #[test]
    fn refuses_bad_files() {
        assert!(Config::parse(Path::new("x"), "[server a]\nprogram = x\ndepends = a\n").is_err()); // cycle
        assert!(Config::parse(Path::new("x"), "[server a]\nprogram = x\ndepends = b\n").is_err());
        assert!(Config::parse(Path::new("x"), "[server a/b]\nprogram = x\n").is_err());
        assert!(Config::parse(Path::new("x"), "[server a]\nprogram = x\nconfig_file = ../etc/passwd\n").is_err());
        assert!(Config::parse(Path::new("x"), "listen = 1\n").is_err());
    }
}
