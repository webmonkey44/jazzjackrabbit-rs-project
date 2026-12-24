//! The pages: login, the server list, one server's settings and log. Every change is a POST that carries the
//! session's CSRF token.

use crate::config::{valid_name, Config, Kind, JJ2_MODES};
use crate::http::{escape, Request, Response};
use crate::sha256;
use crate::supervisor::Supervisor;
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);
const MAX_FAILS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(300);
const MAX_FILE: usize = 256 * 1024;
const LOG_LINES: usize = 200;
const LIVE_JS: &str = include_str!("live.js");

pub struct App {
    pub cfg: Config,
    pub sup: Supervisor,
    sessions: HashMap<String, (String, Instant)>,
    fails: HashMap<IpAddr, (u32, Instant)>,
}

/// 128 random bits as hex: /dev/urandom where there is one, else std's per-process random hasher keys
pub fn random_token() -> String {
    let mut b = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).is_ok();
    if !ok {
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in b.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_usize(i);
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
        let d = sha256::digest(&b);
        b.copy_from_slice(&d[..16]);
    }
    sha256::hex(&b)
}

fn page(title: &str, csrf: &str, body: &str) -> Response {
    Response::html(format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{t} - jjadmin</title><style>
body{{font:15px system-ui,sans-serif;margin:0;background:#f4f4f6;color:#222}}header{{background:#2a2f45;color:#fff;padding:10px 18px}}
header a{{color:#fff;text-decoration:none;margin-right:16px}}main{{padding:16px 18px;max-width:1100px}}
table{{border-collapse:collapse;background:#fff;width:100%}}td,th{{border-bottom:1px solid #ddd;padding:6px 8px;text-align:left}}
.running{{color:#17803d;font-weight:600}}.stopped{{color:#777}}.restarting{{color:#b45309;font-weight:600}}
form.inline{{display:inline}}button{{margin:1px}}fieldset{{background:#fff;border:1px solid #ccc;margin:12px 0}}
label{{display:block;margin:6px 0}}input[type=text],input[type=number],select{{width:320px}}textarea{{width:100%;height:320px;font:13px monospace}}
pre{{background:#111;color:#ddd;padding:10px;overflow:auto;max-height:420px;font-size:12px}}.note{{color:#666}}.err{{color:#b91c1c}}
</style></head><body><header><a href=\"/\"><b>jjadmin</b></a><a href=\"/\">Servers</a><form class=\"inline\" method=\"post\" action=\"/logout\" style=\"float:right\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><button>Log out</button></form></header><main>{body}</main></body></html>",
        t = escape(title)
    ))
}

fn fmt_uptime(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 86400 {
        format!("{}d {}h", s / 86400, s % 86400 / 3600)
    } else if s >= 3600 {
        format!("{}h {}m", s / 3600, s % 3600 / 60)
    } else {
        format!("{}m {}s", s / 60, s % 60)
    }
}

fn button(csrf: &str, action: &str, label: &str) -> String {
    format!("<form class=\"inline\" method=\"post\" action=\"{}\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><button>{}</button></form>", escape(action), escape(label))
}

/// Percent-encodes everything but letters and digits (redirect messages)
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn tail(path: &std::path::Path, lines: usize) -> String {
    let Ok(data) = std::fs::read(path) else { return "(no log yet)".into() };
    let start = data.len().saturating_sub(256 * 1024);
    let text = String::from_utf8_lossy(&data[start..]);
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Settings of a jj2 server a form may set, each checked; Err(message) on the first bad one
fn check_jj2(form: &HashMap<String, String>) -> Result<Vec<(&'static str, String)>, String> {
    let get = |k: &str| form.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let name = get("name");
    if name.is_empty() || name.len() > 30 || name.chars().any(char::is_control) {
        return Err("Server name: 1 to 30 characters".into());
    }
    let port = get("port");
    if port.parse::<u16>().map_or(true, |p| p == 0) {
        return Err("Port: 1 to 65535".into());
    }
    let levels = get("levels").replace(' ', "");
    if levels.is_empty() || levels.split(',').any(|l| !valid_name(l)) {
        return Err("Levels: comma-separated level names (letters, digits, - and _)".into());
    }
    let mode = get("mode");
    if !JJ2_MODES.contains(&mode.as_str()) {
        return Err("Unknown game mode".into());
    }
    let score = get("max_score");
    if score.parse::<u8>().map_or(true, |s| s == 0 || s > 100) {
        return Err("Max score: 1 to 100".into());
    }
    let password = get("password");
    if password.len() > 14 || password.chars().any(|c| c.is_control() || c == ' ') {
        return Err("Password: up to 14 characters, no spaces".into());
    }
    let yes = |k: &str| if form.contains_key(k) { "yes".to_string() } else { "no".to_string() };
    Ok(vec![("name", name), ("port", port), ("levels", levels), ("mode", mode), ("max_score", score), ("password", password), ("list", yes("list")), ("upnp", yes("upnp"))])
}

impl App {
    pub fn new(cfg: Config) -> App {
        App { cfg, sup: Supervisor::default(), sessions: HashMap::new(), fails: HashMap::new() }
    }

    /// The session's CSRF token, if the request has a live session
    fn session(&mut self, r: &Request) -> Option<String> {
        let now = Instant::now();
        self.sessions.retain(|_, (_, t)| now.duration_since(*t) < SESSION_TTL);
        let id = r.cookie("jjadmin")?;
        self.sessions.get(&id).map(|(csrf, _)| csrf.clone())
    }

    pub fn handle(&mut self, r: &Request) -> Response {
        if r.path == "/login" {
            return self.login(r);
        }
        let Some(csrf) = self.session(r) else {
            return if r.path.starts_with("/api/") { Response::error(403, "log in first") } else { Response::redirect("/login") };
        };
        if r.method == "POST" && r.form().get("csrf") != Some(&csrf) {
            return Response::error(403, "stale form, reload the page");
        }
        let parts: Vec<&str> = r.path.trim_matches('/').split('/').collect();
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", [""]) => self.list_page(&csrf),
            ("GET", ["api", "status"]) => self.api_status(),
            ("GET", ["live.js"]) => Response::js(LIVE_JS),
            ("GET", ["api", "live", name]) => match self.sup.live(&self.cfg, name) {
                Some(t) => Response::json(t),
                None => Response::json("{\"error\":\"no live state: not running, loading, or this server does not report it\"}".into()),
            },
            ("POST", ["logout"]) => {
                if let Some(id) = r.cookie("jjadmin") {
                    self.sessions.remove(&id);
                }
                Response::redirect("/login").with_header("Set-Cookie", "jjadmin=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict".into())
            }
            ("GET", ["s", name]) => self.server_page(name, &csrf, r.query.get("msg").map(String::as_str)),
            ("POST", ["s", name, action]) => self.server_action(name, action, r),
            _ => Response::error(404, "not found"),
        }
    }

    fn login(&mut self, r: &Request) -> Response {
        let form_html = |msg: &str| {
            Response::html(format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>jjadmin</title></head><body style=\"font:15px system-ui;margin:40px\"><h2>jjadmin</h2><p class=\"err\" style=\"color:#b91c1c\">{}</p><form method=\"post\" action=\"/login\"><label>Password <input type=\"password\" name=\"password\" autofocus></label> <button>Log in</button></form></body></html>", escape(msg)))
        };
        if r.method != "POST" {
            return form_html("");
        }
        let pw = r.form().get("password").cloned().unwrap_or_default();
        if let Err(e) = self.try_login(r.peer.ip(), &pw) {
            return form_html(&e);
        }
        let now = Instant::now();
        let id = random_token();
        self.sessions.insert(id.clone(), (random_token(), now));
        Response::redirect("/").with_header("Set-Cookie", format!("jjadmin={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}", SESSION_TTL.as_secs()))
    }

    fn list_page(&mut self, csrf: &str) -> Response {
        let mut rows = String::new();
        let names: Vec<String> = self.cfg.instances.iter().map(|i| i.name.clone()).collect();
        for n in names {
            let i = self.cfg.instance(&n).unwrap().clone();
            let st = self.sup.status(&n);
            rows += &format!(
                "<tr><td><a href=\"/s/{n}\">{n}</a></td><td>{}</td><td class=\"{s}\">{s}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}{}{}</td></tr>",
                i.kind.as_str(),
                st.pid.map_or(String::new(), |p| p.to_string()),
                st.uptime.map_or(String::new(), fmt_uptime),
                st.rss_kb.map_or(String::new(), |k| format!("{:.1} MB", k as f64 / 1024.0)),
                st.restarts,
                escape(&i.depends.join(", ")),
                button(csrf, &format!("/s/{n}/start"), "Start"),
                button(csrf, &format!("/s/{n}/stop"), "Stop"),
                button(csrf, &format!("/s/{n}/restart"), "Restart"),
                s = st.state,
                n = escape(&n),
            );
        }
        let mut p = page(
            "Servers",
            csrf,
            &format!("<h2>Servers</h2><table><tr><th>Name</th><th>Kind</th><th>State</th><th>PID</th><th>Up</th><th>Memory</th><th>Restarts</th><th>Needs</th><th></th></tr>{rows}</table><p class=\"note\">Starting a server starts what it needs first; stopping one stops what needs it. The page refreshes every 15 s.</p>"),
        );
        p.headers.push(("Refresh".into(), "15".into()));
        p
    }

    fn api_status(&mut self) -> Response {
        let names: Vec<String> = self.cfg.instances.iter().map(|i| i.name.clone()).collect();
        let items: Vec<String> = names
            .iter()
            .map(|n| {
                let st = self.sup.status(n);
                format!(
                    "{{\"name\":\"{}\",\"state\":\"{}\",\"pid\":{},\"uptime_secs\":{},\"rss_kb\":{},\"restarts\":{}}}",
                    n,
                    st.state,
                    st.pid.map_or("null".into(), |p| p.to_string()),
                    st.uptime.map_or("null".into(), |u| u.as_secs().to_string()),
                    st.rss_kb.map_or("null".into(), |k| k.to_string()),
                    st.restarts
                )
            })
            .collect();
        Response::json(format!("[{}]", items.join(",")))
    }

    fn server_page(&mut self, name: &str, csrf: &str, msg: Option<&str>) -> Response {
        let Some(i) = self.cfg.instance(name).cloned() else { return Response::error(404, "no such server") };
        let st = self.sup.status(name);
        let dir = self.cfg.dir_of(&i);
        let n = escape(name);
        let mut b = format!("<h2>{n} <small class=\"{s}\">{s}</small></h2>", s = st.state);
        if let Some(m) = msg {
            b += &format!("<p class=\"err\">{}</p>", escape(m));
        }
        b += &format!(
            "<p>{}{}{} <span class=\"note\">Kind {}, program <code>{}</code> in <code>{}</code>. Last exit: {}</span></p>",
            button(csrf, &format!("/s/{name}/start"), "Start"),
            button(csrf, &format!("/s/{name}/stop"), "Stop"),
            button(csrf, &format!("/s/{name}/restart"), "Restart"),
            i.kind.as_str(),
            escape(&i.program),
            escape(&dir.display().to_string()),
            escape(if st.last_exit.is_empty() { "-" } else { &st.last_exit })
        );
        b += &format!(
            "<div id=\"live\" data-name=\"{n}\" data-csrf=\"{csrf}\" data-kind=\"{}\"><p class=\"note\">Loading live state...</p></div><script src=\"/live.js\"></script>",
            i.kind.as_str()
        );
        b += &format!(
            "<fieldset><legend>Running</legend><form method=\"post\" action=\"/s/{n}/autostart\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><label><input type=\"checkbox\" name=\"autostart\"{}> Start with jjadmin and restart after a crash</label><button>Save</button></form></fieldset>",
            if i.autostart { " checked" } else { "" }
        );
        if i.kind == Kind::Jj2 {
            let v = |k: &str| escape(i.setting(k));
            let modes: String = JJ2_MODES.iter().map(|m| format!("<option{}>{m}</option>", if i.setting("mode") == *m { " selected" } else { "" })).collect();
            b += &format!(
                "<fieldset><legend>JJ2 server</legend><form method=\"post\" action=\"/s/{n}/settings\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">
<label>Server name <input type=\"text\" name=\"name\" maxlength=\"30\" value=\"{}\"></label>
<label>Port <input type=\"number\" name=\"port\" min=\"1\" max=\"65535\" value=\"{}\"></label>
<label>Levels (cycle) <input type=\"text\" name=\"levels\" value=\"{}\"></label>
<label>Game mode <select name=\"mode\">{modes}</select></label>
<label>Max score <input type=\"number\" name=\"max_score\" min=\"1\" max=\"100\" value=\"{}\"></label>
<label>Join password <input type=\"text\" name=\"password\" maxlength=\"14\" value=\"{}\"></label>
<label><input type=\"checkbox\" name=\"list\"{}> On the public server lists</label>
<label><input type=\"checkbox\" name=\"upnp\"{}> Open the port on the router (UPnP)</label>
<button>Save</button> <span class=\"note\">Applied at the next restart. Pick levels made for the mode (no CTF on battle-only maps).</span></form></fieldset>",
                v("name"),
                v("port"),
                v("levels"),
                v("max_score"),
                v("password"),
                if i.setting("list") == "yes" { " checked" } else { "" },
                if i.setting("upnp") == "yes" { " checked" } else { "" }
            );
        } else {
            b += &format!(
                "<fieldset><legend>Arguments</legend><form method=\"post\" action=\"/s/{n}/args\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><input type=\"text\" name=\"args\" style=\"width:100%\" value=\"{}\"><button>Save</button> <span class=\"note\">Applied at the next restart.</span></form></fieldset>",
                escape(&i.args)
            );
        }
        if !i.config_file.is_empty() {
            let text = std::fs::read_to_string(dir.join(&i.config_file)).unwrap_or_default();
            b += &format!(
                "<fieldset><legend>{}</legend><form method=\"post\" action=\"/s/{n}/file\"><input type=\"hidden\" name=\"csrf\" value=\"{csrf}\"><textarea name=\"text\" spellcheck=\"false\">{}</textarea><button>Save</button> <span class=\"note\">The old file is kept as .bak. Applied at the next restart.</span></form></fieldset>",
                escape(&i.config_file),
                escape(&text)
            );
        }
        b += &format!("<h3>Log</h3><pre>{}</pre>", escape(&tail(&dir.join("server.log"), LOG_LINES)));
        page(name, csrf, &b)
    }

    fn server_action(&mut self, name: &str, action: &str, r: &Request) -> Response {
        if self.cfg.instance(name).is_none() {
            return Response::error(404, "no such server");
        }
        let back = |m: &str| Response::redirect(&format!("/s/{name}?msg={}", url_encode(m)));
        let form = r.form();
        match action {
            "start" => match self.sup.start(&self.cfg, name) {
                Ok(()) => Response::redirect("/"),
                Err(e) => back(&format!("Start failed: {e}")),
            },
            "stop" => {
                self.sup.stop(&self.cfg, name);
                Response::redirect("/")
            }
            "restart" => {
                match self.sup.restart(&self.cfg, name) {
                    Ok(()) => Response::redirect("/"),
                    Err(e) => back(&format!("Restart failed: {e}")),
                }
            }
            "cmd" => {
                let line = form.get("line").map(|l| l.trim().to_string()).unwrap_or_default();
                if line.is_empty() {
                    return Response::text("% empty command".into());
                }
                if let Err(e) = crate::control::check_game_command(&line) {
                    return Response::text(format!("% {e}"));
                }
                let log = self.cfg.dir_of(self.cfg.instance(name).unwrap()).join("server.log");
                let from = std::fs::metadata(&log).map_or(0, |m| m.len());
                match self.sup.send(name, &line) {
                    Ok(()) => {
                        let mut r = Response::text(String::new());
                        r.wait_log = Some((log, from));
                        r
                    }
                    Err(e) => Response::text(format!("% {e}")),
                }
            }
            "autostart" => {
                let on = form.contains_key("autostart");
                self.edit(name, |i| i.autostart = on).map_or_else(|e| back(&e), |_| back("Saved"))
            }
            "settings" => match check_jj2(&form) {
                Ok(vals) => self.edit(name, |i| {
                    for (k, v) in vals {
                        i.settings.insert(k.into(), v);
                    }
                })
                .map_or_else(|e| back(&e), |_| back("Saved, restart to apply")),
                Err(e) => back(&e),
            },
            "args" => {
                let kind = self.cfg.instance(name).unwrap().kind;
                let a = match crate::config::check_admin_setting(kind, "args", form.get("args").map_or("", String::as_str)) {
                    Ok(a) => a,
                    Err(e) => return back(&format!("Arguments: {e}")),
                };
                self.edit(name, |i| i.args = a).map_or_else(|e| back(&e), |_| back("Saved, restart to apply"))
            }
            "file" => {
                let i = self.cfg.instance(name).unwrap();
                if i.config_file.is_empty() {
                    return back("This server has no editable file");
                }
                let text = form.get("text").cloned().unwrap_or_default().replace("\r\n", "\n");
                if text.len() > MAX_FILE {
                    return back("File too large");
                }
                if let Err(e) = crate::control::check_file_fair_play(&text) {
                    return back(&e);
                }
                let path = self.cfg.dir_of(i).join(&i.config_file);
                let _ = std::fs::copy(&path, path.with_extension("bak"));
                let tmp = path.with_extension("tmp");
                match std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)) {
                    Ok(()) => back("Saved, restart to apply"),
                    Err(e) => back(&format!("Save failed: {e}")),
                }
            }
            _ => Response::error(404, "unknown action"),
        }
    }

    pub fn exec_console(&mut self, conn: &mut crate::control::Conn, line: &str) -> Result<crate::control::Out, String> {
        crate::control::exec(self, conn, line)
    }

    /// Checks the admin password; five failures from one address lock it out for 5 minutes
    pub fn try_login(&mut self, ip: IpAddr, pw: &str) -> Result<(), String> {
        let now = Instant::now();
        if self.fails.len() > 1024 {
            self.fails.retain(|_, (_, t)| now.duration_since(*t) < LOCKOUT);
        }
        if let Some((n, t)) = self.fails.get(&ip) {
            if *n >= MAX_FAILS && now.duration_since(*t) < LOCKOUT {
                return Err("too many failed logins, wait 5 minutes".into());
            }
        }
        if self.cfg.password.is_empty() || !sha256::check_password(&self.cfg.password, pw) {
            let e = self.fails.entry(ip).or_insert((0, now));
            if now.duration_since(e.1) >= LOCKOUT {
                *e = (0, now);
            }
            e.0 += 1;
            e.1 = now;
            return Err("wrong password".into());
        }
        self.fails.remove(&ip);
        Ok(())
    }

    /// Like edit, but the result must still be a valid config (no dependency cycle)
    pub fn edit_checked(&mut self, name: &str, f: impl FnOnce(&mut crate::config::Instance)) -> Result<(), String> {
        let mut c = self.cfg.clone();
        f(c.instances.iter_mut().find(|i| i.name == name).ok_or("no such server")?);
        Config::parse(&c.path, &c.to_text())?;
        c.save().map_err(|e| format!("save failed: {e}"))?;
        self.cfg = c;
        Ok(())
    }

    fn edit(&mut self, name: &str, f: impl FnOnce(&mut crate::config::Instance)) -> Result<(), String> {
        let mut c = self.cfg.clone();
        f(c.instances.iter_mut().find(|i| i.name == name).unwrap());
        c.save().map_err(|e| format!("Save failed: {e}"))?;
        self.cfg = c;
        Ok(())
    }
}
