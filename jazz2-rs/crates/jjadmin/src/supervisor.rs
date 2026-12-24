//! Runs the server instances: dependencies first, restarts after a crash (with backoff), logs to
//! DIR/server.log (rotated at 5 MB). A server that exits while it should run is restarted after 2 s, doubling
//! up to a minute; ten minutes of running resets that.

use crate::config::{Config, Instance};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

const LOG_ROTATE: u64 = 5 * 1024 * 1024;
const STOP_GRACE: Duration = Duration::from_secs(5);
/// Written in the server's dir while jjadmin runs it, so a jjadmin started again can stop a leftover copy
const PID_FILE: &str = "jjadmin.pid";
/// The server writes its live state here every 2 s (JJADMIN_STATUS); it holds player addresses
pub const STATUS_FILE: &str = "jjadmin-status.json";
/// A status file older than this is from a server that hangs or has stopped
const STATUS_STALE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Proc {
    child: Option<Child>,
    /// The server's console: one command per line
    stdin: Option<ChildStdin>,
    /// A server an earlier jjadmin started and left running: watched by pid, no console
    adopted: Option<u32>,
    started: Option<Instant>,
    /// The user (or autostart) wants it running
    pub wanted: bool,
    pub restarts: u32,
    pub last_exit: String,
    retry_at: Option<Instant>,
    backoff: u64,
}

pub struct Status {
    pub state: &'static str,
    pub pid: Option<u32>,
    pub uptime: Option<Duration>,
    pub rss_kb: Option<u64>,
    pub restarts: u32,
    pub last_exit: String,
}

#[derive(Default)]
pub struct Supervisor {
    procs: HashMap<String, Proc>,
}

/// "YYYY-MM-DD HH:MM:SS" in UTC (std has no calendar; days to civil date after H. Hinnant)
pub fn utc_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// One line in events.log next to the config: starts, stops and exits (the format servers.sh used)
fn event(cfg: &Config, text: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(cfg.base_dir().join("events.log")) {
        let _ = writeln!(f, "{} {text}", utc_now());
    }
}

fn rss_kb(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    s.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse().ok()
}

fn pid_alive(pid: u32) -> bool {
    // Not a zombie: an adopted server's parent is gone, so init reaps it
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(false, |s| s.rsplit(')').next().map_or(false, |r| !r.trim_start().starts_with('Z')))
}

/// How long a process has run, from /proc (clock ticks assumed 100 per second, as on Linux)
fn pid_uptime(pid: u32) -> Option<Duration> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let start: u64 = stat.rsplit(')').next()?.split_whitespace().nth(19)?.parse().ok()?;
    let up: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    Some(Duration::from_secs_f64((up - start as f64 / 100.0).max(0.0)))
}

impl Proc {
    fn alive(&self) -> bool {
        self.child.is_some() || self.adopted.map_or(false, pid_alive)
    }
    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id()).or(self.adopted)
    }
}

impl Supervisor {
    pub fn status(&mut self, name: &str) -> Status {
        let p = self.procs.entry(name.into()).or_default();
        let pid = p.pid();
        Status {
            state: if p.alive() {
                "running"
            } else if p.wanted {
                "restarting"
            } else {
                "stopped"
            },
            pid,
            uptime: if p.adopted.is_some() { p.adopted.and_then(pid_uptime) } else { p.started.filter(|_| p.child.is_some()).map(|s| s.elapsed()) },
            rss_kb: pid.and_then(rss_kb),
            restarts: p.restarts,
            last_exit: p.last_exit.clone(),
        }
    }

    pub fn is_running(&self, name: &str) -> bool {
        self.procs.get(name).map_or(false, Proc::alive)
    }

    /// Whether `name` was adopted from an earlier jjadmin (no console until restarted)
    pub fn is_adopted(&self, name: &str) -> bool {
        self.procs.get(name).map_or(false, |p| p.adopted.is_some())
    }

    /// Takes over servers an earlier jjadmin started and left running (it was stopped or upgraded): their pid
    /// file names a live process whose command line is the server's program. They keep running and are
    /// watched; their console needs a restart. Returns what was adopted.
    pub fn adopt_leftovers(&mut self, cfg: &Config) -> Vec<String> {
        let mut adopted = Vec::new();
        for inst in &cfg.instances {
            let pid_path = cfg.dir_of(inst).join(PID_FILE);
            let Some(pid) = std::fs::read_to_string(&pid_path).ok().and_then(|s| s.trim().parse::<u32>().ok()) else { continue };
            let program = inst.program.trim_start_matches("./").trim_start_matches(".\\");
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let first = cmdline.split(|&b| b == 0).next().unwrap_or(&[]);
            if !program.is_empty() && String::from_utf8_lossy(first).ends_with(program) && pid_alive(pid) {
                let p = self.procs.entry(inst.name.clone()).or_default();
                p.adopted = Some(pid);
                p.wanted = true;
                adopted.push(format!("{} (pid {pid})", inst.name));
            } else {
                let _ = std::fs::remove_file(&pid_path);
            }
        }
        adopted
    }

    /// Starts `name` and, before it, everything it depends on
    pub fn start(&mut self, cfg: &Config, name: &str) -> Result<(), String> {
        let order = cfg.start_order().map_err(|n| format!("dependency cycle through {n}"))?;
        let mut needed = vec![name.to_string()];
        let mut i = 0;
        while i < needed.len() {
            for d in &cfg.instance(&needed[i]).ok_or("no such server")?.depends {
                if !needed.contains(d) {
                    needed.push(d.clone());
                }
            }
            i += 1;
        }
        for n in order.iter().filter(|n| needed.contains(n)) {
            if !self.is_running(n) {
                self.spawn(cfg, cfg.instance(n).unwrap())?;
            }
            self.procs.get_mut(n.as_str()).unwrap().wanted = true;
        }
        Ok(())
    }

    /// Stops and starts `name`; what depends on it is stopped first and started again if it was running
    pub fn restart(&mut self, cfg: &Config, name: &str) -> Result<(), String> {
        let again: Vec<String> = cfg.dependents(name).into_iter().filter(|d| self.is_running(d)).collect();
        self.stop(cfg, name);
        self.start(cfg, name)?;
        for d in again {
            self.start(cfg, &d)?;
        }
        Ok(())
    }

    /// Stops `name` and, before it, everything that depends on it
    pub fn stop(&mut self, cfg: &Config, name: &str) {
        let mut order = cfg.dependents(name);
        order.reverse();
        order.push(name.to_string());
        for n in order {
            let p = self.procs.entry(n.clone()).or_default();
            p.wanted = false;
            p.retry_at = None;
            p.stdin = None;
            if let Some(pid) = p.adopted.take() {
                stop_pid(pid);
                p.last_exit = "stopped".into();
                event(cfg, &format!("{n} stopped"));
            }
            if let Some(mut c) = p.child.take() {
                stop_child(&mut c);
                p.last_exit = "stopped".into();
                event(cfg, &format!("{n} stopped"));
            }
            if let Some(inst) = cfg.instance(&n) {
                let _ = std::fs::remove_file(cfg.dir_of(inst).join(PID_FILE));
            }
        }
    }

    fn spawn(&mut self, cfg: &Config, inst: &Instance) -> Result<(), String> {
        let dir = cfg.dir_of(inst);
        let log = dir.join("server.log");
        if std::fs::metadata(&log).map_or(false, |m| m.len() > LOG_ROTATE) {
            let _ = std::fs::rename(&log, dir.join("server.log.1"));
        }
        let out = OpenOptions::new().create(true).append(true).open(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        // "./x" is relative to the server's dir; anything else is looked up as usual
        let program = if inst.program.starts_with("./") || inst.program.starts_with(".\\") { dir.join(&inst.program[2..]) } else { inst.program.clone().into() };
        let status = dir.join(STATUS_FILE);
        let _ = std::fs::remove_file(&status);
        let mut child = Command::new(&program)
            .args(inst.argv().iter().map(|a| a.replace("{dir}", &dir.display().to_string())))
            .current_dir(&dir)
            .env("JJADMIN_STATUS", &status)
            .stdin(Stdio::piped())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let _ = std::fs::write(dir.join(PID_FILE), child.id().to_string());
        let p = self.procs.entry(inst.name.clone()).or_default();
        p.stdin = child.stdin.take();
        p.child = Some(child);
        p.started = Some(Instant::now());
        p.retry_at = None;
        event(cfg, &format!("{} started", inst.name));
        Ok(())
    }

    /// Writes one line to the server's console. The reply, if any, goes to its log.
    pub fn send(&mut self, name: &str, line: &str) -> Result<(), String> {
        if line.contains(['\n', '\r']) || line.len() > 1000 {
            return Err("one line of up to 1000 characters".into());
        }
        let p = self.procs.get_mut(name).filter(|p| p.alive()).ok_or("not running")?;
        if p.adopted.is_some() {
            return Err("started by an earlier jjadmin: restart it to use its console".into());
        }
        let w = p.stdin.as_mut().ok_or("no console")?;
        w.write_all(format!("{line}\n").as_bytes()).and_then(|_| w.flush()).map_err(|e| format!("console: {e}"))
    }

    /// The server's live state (JSON text) if it is running and wrote it recently
    pub fn live(&self, cfg: &Config, name: &str) -> Option<String> {
        if !self.is_running(name) {
            return None;
        }
        let path = cfg.dir_of(cfg.instance(name)?).join(STATUS_FILE);
        let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
        if age > STATUS_STALE {
            return None;
        }
        std::fs::read_to_string(path).ok()
    }

    /// Notices exits and restarts what should run. Called about once a second.
    pub fn tick(&mut self, cfg: &Config) {
        let now = Instant::now();
        let mut restart = Vec::new();
        for (name, p) in self.procs.iter_mut() {
            if p.adopted.is_some_and(|pid| !pid_alive(pid)) {
                p.adopted = None;
                p.last_exit = "exited (adopted: status unknown)".into();
                event(cfg, &format!("{name} ended: adopted process gone"));
                p.backoff = 2;
                if p.wanted {
                    p.retry_at = Some(now + Duration::from_secs(p.backoff));
                }
                continue;
            }
            if let Some(c) = p.child.as_mut() {
                if let Ok(Some(st)) = c.try_wait() {
                    p.child = None;
                    p.stdin = None;
                    p.last_exit = format!("exited ({st})");
                    event(cfg, &format!("{name} ended: {st}"));
                    let ran = p.started.map_or(Duration::ZERO, |s| s.elapsed());
                    p.backoff = if ran > Duration::from_secs(600) { 2 } else { (p.backoff * 2).clamp(2, 60) };
                    if p.wanted {
                        p.retry_at = Some(now + Duration::from_secs(p.backoff));
                    }
                }
            } else if p.wanted && p.retry_at.map_or(false, |t| now >= t) {
                restart.push(name.clone());
            }
        }
        for name in restart {
            if let Some(inst) = cfg.instance(&name) {
                let r = self.spawn(cfg, inst);
                let p = self.procs.get_mut(&name).unwrap();
                p.restarts += 1;
                if let Err(e) = r {
                    p.last_exit = format!("restart failed: {e}");
                    p.retry_at = Some(now + Duration::from_secs(60));
                }
            }
        }
    }
}

/// Stops a process that is not our child: SIGTERM, then SIGKILL after the grace time
fn stop_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let until = Instant::now() + STOP_GRACE;
        while Instant::now() < until && pid_alive(pid) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if pid_alive(pid) {
            let _ = Command::new("kill").args(["-KILL", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
}

/// SIGTERM first where there is one, so the server can say goodbye to its clients and lists
fn stop_child(c: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-TERM", &c.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let until = Instant::now() + STOP_GRACE;
        while Instant::now() < until {
            if let Ok(Some(_)) = c.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = c.kill();
    let _ = c.wait();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn utc_dates() {
        let s = utc_now();
        assert_eq!(s.len(), 19);
        assert!(s.starts_with("20"));
    }

    #[test]
    fn dependencies_start_and_stop_together() {
        let dir = std::env::temp_dir().join(format!("jjadmin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = "[server a]\nprogram = sleep\nargs = 30\n\n[server b]\nprogram = sleep\nargs = 30\ndepends = a\n";
        let cfg = Config::parse(&dir.join("x.conf"), text).unwrap();
        let mut s = Supervisor::default();
        s.start(&cfg, "b").unwrap();
        assert!(s.is_running("a") && s.is_running("b"));
        s.restart(&cfg, "a").unwrap();
        assert!(s.is_running("a") && s.is_running("b"));
        s.stop(&cfg, "a");
        assert!(!s.is_running("a") && !s.is_running("b"));
        let _ = std::fs::remove_dir_all(Path::new(&dir));
    }
}
