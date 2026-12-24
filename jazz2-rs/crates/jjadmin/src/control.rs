//! The commands behind jjadmin-console. One request per line, words split like a shell would; the
//! reply is any number of lines and then a line with a single dot. Lines starting with a dot get another
//! one in front (as in SMTP). Errors start with "% ", as on a Cisco console.
//!
//! Without `auth PASSWORD` a connection may only look: the server list, settings without passwords, and
//! live state without player addresses or IDs. After it, everything.
//!
//!   auth PW | list | show NAME | live NAME | log NAME [LINES] | config | file NAME | json NAME
//!   start|stop|restart NAME | cmd NAME LINE... | set NAME KEY VALUE... | unset NAME KEY
//!   create NAME KIND PROGRAM | delete NAME | jset NAME KEY VALUE... | junset NAME KEY

use crate::config::{check_admin_setting, check_new_program, split_args, valid_name, Instance, Kind, SETTINGS};
use crate::json::{self, Value};
use crate::web::App;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::Duration;

/// Login failures through the socket are counted under this address
pub const CONSOLE_ADDR: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

#[derive(Default)]
pub struct Conn {
    pub privileged: bool,
}

pub enum Out {
    Text(String),
    /// A console command was sent: wait a moment, then reply with what the server logged since `from`
    Wait { log: PathBuf, from: u64 },
}

/// Console commands that are never passed on: cheats break fair play online, and quitting the server
/// that way would look like a crash to the supervisor (use stop).
pub fn check_game_command(line: &str) -> Result<(), String> {
    let l = line.trim().to_ascii_lowercase();
    let words: Vec<&str> = l.split_whitespace().collect();
    match words.as_slice() {
        ["/set", "cheats", ..] => Err("cheats cannot be turned on from here (fair play)".into()),
        ["/exit", ..] | ["/quit", ..] => Err("use stop to end a server".into()),
        _ => Ok(()),
    }
}

/// Cheats stay off on the servers (fair play): a server.json may not turn AllowCheats on
pub fn check_json_fair_play(key: &str, v: &Value) -> Result<(), String> {
    if key.eq_ignore_ascii_case("allowcheats") && !matches!(v, Value::Bool(false) | Value::Null) {
        return Err("cheats cannot be turned on from here (fair play)".into());
    }
    Ok(())
}

/// The same for a whole file saved from the web page; text that is not JSON is left to the server
pub fn check_file_fair_play(text: &str) -> Result<(), String> {
    if let Ok(Value::Obj(o)) = json::parse(text) {
        for (k, v) in &o {
            check_json_fair_play(k, v)?;
        }
    }
    Ok(())
}

/// Removes what only a logged-in admin may see from a status file
pub fn redact(v: &mut Value) {
    if let Value::Obj(o) = v {
        for (k, x) in o.iter_mut() {
            if k == "players" {
                if let Value::Arr(ps) = x {
                    for p in ps {
                        p.remove("address");
                        p.remove("uuid");
                    }
                }
            }
        }
        o.retain(|(k, _)| k != "bans");
    }
}

fn hide_secret(key: &str, v: &str, privileged: bool) -> String {
    if !privileged && key == "password" && !v.is_empty() {
        "<hidden>".into()
    } else {
        v.into()
    }
}

fn need(conn: &Conn) -> Result<(), String> {
    if conn.privileged {
        Ok(())
    } else {
        Err("enable first (auth)".into())
    }
}

fn file_path(app: &App, i: &Instance) -> Result<PathBuf, String> {
    if i.config_file.is_empty() {
        return Err(format!("{} has no config_file", i.name));
    }
    Ok(app.cfg.dir_of(i).join(&i.config_file))
}

pub fn exec(app: &mut App, conn: &mut Conn, line: &str) -> Result<Out, String> {
    let words = split_args(line);
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    let text = |s: String| Ok(Out::Text(s));
    let inst = |app: &App, n: &str| app.cfg.instance(n).cloned().ok_or_else(|| format!("no server {n}"));
    match w.as_slice() {
        [] => text(String::new()),
        ["auth", pw] => {
            app.try_login(CONSOLE_ADDR, pw)?;
            conn.privileged = true;
            text("ok".into())
        }
        ["list"] => {
            let mut out = String::new();
            for i in app.cfg.instances.clone() {
                let st = app.sup.status(&i.name);
                let live = app.sup.live(&app.cfg, &i.name).and_then(|t| json::parse(&t).ok());
                out += &format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    i.name,
                    i.kind.as_str(),
                    st.state,
                    st.pid.map_or("-".into(), |p| p.to_string()),
                    st.uptime.map_or(0, |u| u.as_secs()),
                    st.rss_kb.unwrap_or(0),
                    st.restarts,
                    if i.autostart { "yes" } else { "no" },
                    live.as_ref().map_or("-".into(), |l| format!("{}/{}", l.arr("players").len(), l.num("maxPlayers"))),
                    live.as_ref().map_or("-".into(), |l| format!("{} {}", l.str("level"), l.str("mode"))),
                );
            }
            text(out)
        }
        ["show", n] => {
            let i = inst(app, n)?;
            let st = app.sup.status(n);
            let mut out = format!("kind\t{}\nstate\t{}\nlast_exit\t{}\nrestarts\t{}\n", i.kind.as_str(), st.state, st.last_exit, st.restarts);
            if app.sup.is_adopted(n) {
                out += "console\tnone until restarted (started by an earlier jjadmin)\n";
            }
            for (k, kind, _) in SETTINGS {
                if kind.map_or(true, |k| k == i.kind) {
                    out += &format!("{k}\t{}\n", hide_secret(k, &i.get(k), conn.privileged));
                }
            }
            out += &format!("dir_abs\t{}\nargv\t{}\n", app.cfg.dir_of(&i).display(), i.argv().join(" "));
            text(out)
        }
        ["live", n] => {
            inst(app, n)?;
            let t = app.sup.live(&app.cfg, n).ok_or("no live state (not running, still loading, or this server does not report it)")?;
            let mut v = json::parse(&t).map_err(|e| format!("bad status file: {e}"))?;
            if !conn.privileged {
                redact(&mut v);
            }
            text(json::compact(&v))
        }
        ["log", n, rest @ ..] => {
            need(conn)?;
            let i = inst(app, n)?;
            let lines = rest.first().and_then(|s| s.parse().ok()).unwrap_or(30usize).min(2000);
            text(crate::web::tail(&app.cfg.dir_of(&i).join("server.log"), lines))
        }
        ["config"] => {
            let mut c = app.cfg.clone();
            c.password = "<hidden>".into();
            if !conn.privileged {
                for i in &mut c.instances {
                    if let Some(p) = i.settings.get_mut("password").filter(|p| !p.is_empty()) {
                        *p = "<hidden>".into();
                    }
                }
            }
            text(c.to_text())
        }
        ["file", n] => {
            need(conn)?;
            let i = inst(app, n)?;
            std::fs::read_to_string(file_path(app, &i)?).map(Out::Text).map_err(|e| e.to_string())
        }
        ["json", n] => {
            need(conn)?;
            let i = inst(app, n)?;
            let t = std::fs::read_to_string(file_path(app, &i)?).map_err(|e| e.to_string())?;
            let v = json::parse(&t).map_err(|e| format!("{}: {e}", i.config_file))?;
            let Value::Obj(o) = v else { return Err("not a JSON object".into()) };
            text(o.iter().map(|(k, v)| format!("{k}\t{}\n", json::compact(v))).collect())
        }
        ["start", n] => {
            need(conn)?;
            inst(app, n)?;
            let cfg = app.cfg.clone();
            app.sup.start(&cfg, n).map(|_| Out::Text(format!("{n} started")))
        }
        ["stop", n] => {
            need(conn)?;
            inst(app, n)?;
            let cfg = app.cfg.clone();
            app.sup.stop(&cfg, n);
            text(format!("{n} stopped"))
        }
        ["restart", n] => {
            need(conn)?;
            inst(app, n)?;
            let cfg = app.cfg.clone();
            app.sup.restart(&cfg, n).map(|_| Out::Text(format!("{n} restarted")))
        }
        ["cmd", n, ..] => {
            need(conn)?;
            let i = inst(app, n)?;
            // The rest of the line as typed, not re-joined words: quotes may matter to the server
            let raw = line.trim_start().strip_prefix("cmd").unwrap_or("").trim_start();
            let raw = raw.strip_prefix(*n).unwrap_or(raw).trim();
            if raw.is_empty() {
                return Err("empty command".into());
            }
            check_game_command(raw)?;
            let log = app.cfg.dir_of(&i).join("server.log");
            let from = std::fs::metadata(&log).map_or(0, |m| m.len());
            app.sup.send(n, raw)?;
            Ok(Out::Wait { log, from })
        }
        ["set", n, key, value @ ..] => {
            need(conn)?;
            let i = inst(app, n)?;
            let v = check_admin_setting(i.kind, key, &value.join(" "))?;
            if *key == "depends" {
                for d in v.split(',').map(str::trim).filter(|d| !d.is_empty()) {
                    if app.cfg.instance(d).is_none() || d == *n {
                        return Err(format!("no other server {d}"));
                    }
                }
            }
            let key = key.to_string();
            app.edit_checked(n, |i| i.apply(&key, v))?;
            text(format!("{n}: {key} saved{}", if app.sup.is_running(n) { ", applied at the next restart" } else { "" }))
        }
        ["unset", n, key] => {
            need(conn)?;
            let i = inst(app, n)?;
            let v = match *key {
                "autostart" | "list" | "upnp" => "no".to_string(),
                "program" | "dir" => return Err(format!("{key} can only be changed in jjadmin.conf")),
                "mode" | "name" | "port" | "levels" | "max_score" => return Err(format!("{key} cannot be empty")),
                _ => String::new(),
            };
            if !SETTINGS.iter().any(|(k, kind, _)| k == key && kind.map_or(true, |k| k == i.kind)) {
                return Err(format!("unknown setting {key}"));
            }
            let key = key.to_string();
            app.edit_checked(n, |i| i.apply(&key, v))?;
            text(format!("{n}: {key} cleared"))
        }
        ["create", n, kind, program] => {
            need(conn)?;
            if !valid_name(n) || app.cfg.instance(n).is_some() {
                return Err("bad or used server name".into());
            }
            let kind = Kind::parse(kind).ok_or("kind: jj2, resurrection, bridge or custom")?;
            let program = check_new_program(program)?;
            let mut i = Instance {
                name: n.to_string(),
                kind,
                dir: format!("servers/{n}"),
                program,
                args: String::new(),
                depends: Vec::new(),
                autostart: false,
                config_file: String::new(),
                settings: BTreeMap::new(),
            };
            if kind == Kind::Jj2 {
                for (k, v) in [("name", n.to_string()), ("port", "10052".into()), ("levels", "battle1".into()), ("mode", "battle".into()), ("max_score", "10".into()), ("list", "no".into()), ("upnp", "no".into())] {
                    i.settings.insert(k.into(), v);
                }
            }
            let mut c = app.cfg.clone();
            c.instances.push(i);
            c.save().map_err(|e| format!("save failed: {e}"))?;
            app.cfg = c;
            text(format!("{n} created in servers/{n}"))
        }
        ["delete", n] => {
            need(conn)?;
            inst(app, n)?;
            let deps = app.cfg.dependents(n);
            if !deps.is_empty() {
                return Err(format!("needed by {}", deps.join(", ")));
            }
            if app.sup.is_running(n) {
                return Err("stop it first".into());
            }
            let mut c = app.cfg.clone();
            c.instances.retain(|i| i.name != *n);
            c.save().map_err(|e| format!("save failed: {e}"))?;
            app.cfg = c;
            text(format!("{n} removed from the config (its files are kept)"))
        }
        ["jset", n, key, value @ ..] | ["junset", n, key, value @ ..] => {
            need(conn)?;
            let i = inst(app, n)?;
            let path = file_path(app, &i)?;
            let t = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let mut v = json::parse(&t).map_err(|e| format!("{}: {e}", i.config_file))?;
            if !matches!(v, Value::Obj(_)) {
                return Err("not a JSON object".into());
            }
            if key.is_empty() || key.len() > 64 || key.chars().any(|c| c.is_control()) {
                return Err("bad key".into());
            }
            let msg = if w[0] == "junset" {
                if !v.remove(key) {
                    return Err(format!("no key {key}"));
                }
                format!("{key} removed")
            } else {
                let raw = value.join(" ");
                // JSON if it parses (numbers, true, [..], {..}), else taken as a string
                let nv = json::parse(&raw).unwrap_or(Value::Str(raw));
                check_json_fair_play(key, &nv)?;
                let shown = json::compact(&nv);
                v.set(key, nv);
                format!("{key} = {shown}")
            };
            let _ = std::fs::copy(&path, path.with_extension("bak"));
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, json::pretty(&v)).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| format!("save failed: {e}"))?;
            text(format!("{}: {msg} (reload to apply live)", i.config_file))
        }
        _ => Err("unknown command".into()),
    }
}

/// What the server logged after a console command, given a moment to answer
pub fn log_since(log: &PathBuf, from: u64) -> String {
    std::thread::sleep(Duration::from_millis(600));
    let Ok(data) = std::fs::read(log) else { return String::new() };
    let start = (from as usize).min(data.len());
    let tail = &data[start..];
    let tail = &tail[tail.len().saturating_sub(64 * 1024)..];
    String::from_utf8_lossy(tail).into_owned()
}

/// Frames a reply for the socket
pub fn frame(reply: Result<String, String>) -> String {
    let body = match reply {
        Ok(t) => t,
        Err(e) => format!("% {e}"),
    };
    let mut out = String::new();
    for l in body.lines() {
        if l.starts_with('.') {
            out.push('.');
        }
        out += l;
        out.push('\n');
    }
    out += ".\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_commands_keep_fair_play() {
        assert!(check_game_command("/set cheats true").is_err());
        assert!(check_game_command("  /SET   Cheats on").is_err());
        assert!(check_game_command("/quit").is_err());
        assert!(check_game_command("/set kills 10").is_ok());
        assert!(check_game_command("/kick #2").is_ok());
        assert!(check_json_fair_play("AllowCheats", &Value::Bool(true)).is_err());
        assert!(check_json_fair_play("allowcheats", &Value::Num(1.0)).is_err());
        assert!(check_json_fair_play("AllowCheats", &Value::Bool(false)).is_ok());
        assert!(check_file_fair_play("{\"ServerName\": \"x\", \"AllowCheats\": true}").is_err());
        assert!(check_file_fair_play("{\"ServerName\": \"x\"}").is_ok());
        assert_eq!(frame(Ok(".x\ny".into())), "..x\ny\n.\n");
        assert_eq!(frame(Err("no".into())), "% no\n.\n");
    }

    #[test]
    fn redact_hides_addresses() {
        let mut v = json::parse("{\"players\":[{\"name\":\"a\",\"address\":\"1.2.3.4\",\"uuid\":\"x\"}],\"bans\":[]}").unwrap();
        redact(&mut v);
        assert_eq!(json::compact(&v), "{\"players\": [{\"name\": \"a\"}]}");
    }
}
