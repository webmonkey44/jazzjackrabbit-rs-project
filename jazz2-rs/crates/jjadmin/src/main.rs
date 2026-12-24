//! jjadmin: web management for the game servers.
//!
//!   jjadmin CONFIG                 runs the servers marked autostart and the web page
//!   jjadmin CONFIG --set-password  asks for a new admin password and stores its hash in CONFIG
//!   jjadmin CONFIG --check         checks CONFIG and prints each server's command line
//!
//! jjadmin-console talks to it over a Unix socket (`control` in [admin], next to the config by default);
//! see control.rs for the commands.
//!
//! The servers do not need jjadmin: each is an ordinary program, and jjadmin only starts, stops and
//! configures them. It listens on 127.0.0.1 by default. It has no TLS, so to reach it from elsewhere use an
//! SSH tunnel (ssh -L 8080:127.0.0.1:8080 host) rather than listening on a public address.

mod config;
mod control;
mod http;
mod json;
mod sha256;
mod supervisor;
mod web;

use std::io::BufRead;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_CONNECTIONS: usize = 16;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1).filter(|a| !a.starts_with("--")).map(PathBuf::from) else {
        eprintln!("usage: jjadmin CONFIG [--set-password | --check]");
        std::process::exit(2);
    };
    let mut cfg = match config::Config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("jjadmin: {e}");
            std::process::exit(1);
        }
    };

    if args.iter().any(|a| a == "--set-password") {
        eprint!("New admin password (shown while typing): ");
        let mut pw = String::new();
        std::io::stdin().lock().read_line(&mut pw).expect("stdin");
        let pw = pw.trim_end_matches(['\r', '\n']);
        if pw.len() < 8 {
            eprintln!("jjadmin: use at least 8 characters");
            std::process::exit(1);
        }
        cfg.password = sha256::hash_password(&web::random_token()[..16], pw);
        cfg.save().expect("save config");
        eprintln!("jjadmin: password stored in {}", path.display());
        return;
    }
    if args.iter().any(|a| a == "--check") {
        for name in cfg.start_order().unwrap() {
            let i = cfg.instance(&name).unwrap();
            println!("{name} ({}) in {}: {} {:?}", i.kind.as_str(), cfg.dir_of(i).display(), i.program, i.argv());
        }
        return;
    }
    if cfg.password.is_empty() {
        eprintln!("jjadmin: no admin password yet, run: jjadmin {} --set-password", path.display());
        std::process::exit(1);
    }

    let listener = match TcpListener::bind(&cfg.listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("jjadmin: cannot listen on {}: {e}", cfg.listen);
            std::process::exit(1);
        }
    };
    if !listener.local_addr().map_or(false, |a| a.ip().is_loopback()) {
        eprintln!("jjadmin: warning: listening on {} without TLS; an SSH tunnel to 127.0.0.1 is safer", cfg.listen);
    }

    let app = Arc::new(Mutex::new(web::App::new(cfg)));
    {
        let mut a = app.lock().unwrap();
        let a = &mut *a;
        for s in a.sup.adopt_leftovers(&a.cfg) {
            eprintln!("jjadmin: took over {s}, left running by an earlier jjadmin (console after its next restart)");
        }
        for name in a.cfg.start_order().unwrap() {
            if a.cfg.instance(&name).unwrap().autostart {
                if let Err(e) = a.sup.start(&a.cfg, &name) {
                    eprintln!("jjadmin: {name}: {e}");
                }
            }
        }
    }

    // Supervision: exits and restarts, once a second
    let sup_app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut a = sup_app.lock().unwrap();
        let a = &mut *a;
        a.sup.tick(&a.cfg);
    });

    #[cfg(unix)]
    control_socket(app.clone());

    // Ctrl+C / SIGTERM handling needs platform code std doesn't have: a signal ends jjadmin, the servers keep
    // running, and the next jjadmin takes them over (their pid files).
    eprintln!("jjadmin: web page on http://{}/", listener.local_addr().unwrap());
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            continue; // dropped: too many at once
        }
        let Ok(peer) = stream.peer_addr() else { continue };
        active.fetch_add(1, Ordering::SeqCst);
        let (app, active) = (app.clone(), active.clone());
        std::thread::spawn(move || {
            let mut resp = match http::read_request(&mut stream, peer) {
                Ok(req) => app.lock().unwrap().handle(&req),
                Err(resp) => resp,
            };
            // A console command: let the server answer, without holding the lock meanwhile
            if let Some((log, from)) = resp.wait_log.take() {
                resp.body = control::log_since(&log, from).into_bytes();
            }
            http::write_response(&mut stream, &resp);
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// The socket jjadmin-console connects to. Only this user (or `control_group`) may open it.
#[cfg(unix)]
fn control_socket(app: Arc<Mutex<web::App>>) {
    use std::io::{BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let (path, group) = {
        let a = app.lock().unwrap();
        (a.cfg.control_path(), a.cfg.control_group.clone())
    };
    // A socket file left by a jjadmin that was killed; refuse to remove anything else
    if let Ok(m) = std::fs::symlink_metadata(&path) {
        use std::os::unix::fs::FileTypeExt;
        if !m.file_type().is_socket() {
            eprintln!("jjadmin: {} exists and is not a socket, console disabled", path.display());
            return;
        }
        let _ = std::fs::remove_file(&path);
    }
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("jjadmin: console socket {}: {e}", path.display());
            return;
        }
    };
    let mut mode = 0o600;
    if !group.is_empty() {
        match group_id(&group) {
            Some(gid) => match std::os::unix::fs::chown(&path, None, Some(gid)) {
                Ok(()) => mode = 0o660,
                Err(e) => eprintln!("jjadmin: cannot give the socket to group {group}: {e}"),
            },
            None => eprintln!("jjadmin: no group {group}"),
        }
    }
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
    eprintln!("jjadmin: console socket {}", path.display());

    let active = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let (app, active) = (app.clone(), active.clone());
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3600)));
                let mut w = match stream.try_clone() {
                    Ok(w) => w,
                    Err(_) => {
                        active.fetch_sub(1, Ordering::SeqCst);
                        return;
                    }
                };
                let mut conn = control::Conn::default();
                // Lines are capped: take() bounds what one request may make us buffer
                let mut r = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    match (&mut r).take(4096).read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if !line.ends_with('\n') {
                        let _ = w.write_all(control::frame(Err("line too long".into())).as_bytes());
                        break;
                    }
                    let res = app.lock().unwrap().exec_console(&mut conn, line.trim_end());
                    let reply = match res {
                        Ok(control::Out::Text(t)) => Ok(t),
                        Ok(control::Out::Wait { log, from }) => Ok(control::log_since(&log, from)),
                        Err(e) => Err(e),
                    };
                    if w.write_all(control::frame(reply).as_bytes()).is_err() {
                        break;
                    }
                }
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
}

#[cfg(unix)]
fn group_id(name: &str) -> Option<u32> {
    std::fs::read_to_string("/etc/group").ok()?.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == name).then(|| f.nth(1)?.parse().ok()).flatten()
    })
}
