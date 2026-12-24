//! `--debug-log FILE`: a timestamped diagnostic log for reports from other
//! machines. Every line is flushed at once (it survives a forced quit); a
//! watchdog thread notes when the main loop stops coming back, with the
//! last step it reached.

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// lines go to a writer thread (a slow disk or a synced / scanned folder
/// never holds up the game); the time base for every line
static LOG: Mutex<Option<std::sync::mpsc::Sender<String>>> = Mutex::new(None);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static SENT: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// Before exiting: give the writer up to a second to put the queued lines
/// in the file
pub fn flush() {
    let t = Instant::now();
    while WRITTEN.load(Ordering::Relaxed) < SENT.load(Ordering::Relaxed) && t.elapsed().as_millis() < 1000 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
static STEP: Mutex<&'static str> = Mutex::new("start");
/// ms since the log opened at the last beat of the main loop
static BEAT: AtomicU64 = AtomicU64::new(0);
/// set when the log is open (cheap check in the emulation loop)
pub static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// emulation progress: slices run, virtual time (ns), last cs:ip
pub static SLICES: AtomicU64 = AtomicU64::new(0);
pub static VNOW: AtomicU64 = AtomicU64::new(0);
pub static CSIP: AtomicU64 = AtomicU64::new(0);
static HERE: Mutex<&'static str> = Mutex::new("");
/// Rust routines entered (direct mode) and the last one; DOS/BIOS services
/// called and the last one (id << 16 | AX)
pub static ROUTINES: AtomicU64 = AtomicU64::new(0);
static ROUTINE: Mutex<&'static str> = Mutex::new("");
pub static SERVICES: AtomicU64 = AtomicU64::new(0);
pub static SERVICE: AtomicU64 = AtomicU64::new(0);

pub fn open(path: &std::path::Path) {
    // runs are appended (a setup run does not wipe the game run before
    // it); a long log is moved aside to *.old.txt first
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 4 << 20) {
        let _ = std::fs::rename(path, path.with_extension("old.txt"));
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(path) {
        Ok(mut f) => {
            let _ = writeln!(f, "\n===== new run =====");
            START.get_or_init(Instant::now);
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            std::thread::spawn(move || {
                // every line flushed at once (it survives a forced quit)
                for l in rx {
                    let _ = f.write_all(l.as_bytes());
                    let _ = f.flush();
                    WRITTEN.fetch_add(1, Ordering::Relaxed);
                }
            });
            *LOG.lock().unwrap() = Some(tx);
            ON.store(true, Ordering::Relaxed);
            log(&format!("jazzsdl {} {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::args().collect::<Vec<_>>().join(" ")));
            std::thread::spawn(|| {
                let mut warned = 0u64;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(1000));
                    let now = elapsed_ms();
                    let b = BEAT.load(Ordering::Relaxed);
                    // (not before the game starts: the setup screen)
                    if *STEP.lock().unwrap() != "start" && now > b + 3000 && now > warned + 5000 {
                        warned = now;
                        let step = *STEP.lock().unwrap();
                        let here = *HERE.lock().unwrap();
                        let c = CSIP.load(Ordering::Relaxed);
                        log(&format!(
                            "main loop stalled for {:.1}s (last step: {step}, at: {here}); emulation: {} slices, virtual {:.4}s, cs:ip {:04x}:{:04x}; {} routines (last {}), {} services (last {:04x} AX={:04x})",
                            (now - b) as f64 / 1e3,
                            SLICES.load(Ordering::Relaxed),
                            VNOW.load(Ordering::Relaxed) as f64 / 1e9,
                            c >> 16,
                            c & 0xFFFF,
                            ROUTINES.load(Ordering::Relaxed),
                            *ROUTINE.lock().unwrap(),
                            SERVICES.load(Ordering::Relaxed),
                            SERVICE.load(Ordering::Relaxed) >> 16,
                            SERVICE.load(Ordering::Relaxed) & 0xFFFF
                        ));
                    }
                }
            });
        }
        Err(e) => eprintln!("debug log {}: {e}", path.display()),
    }
}

pub fn enabled() -> bool {
    LOG.lock().map(|l| l.is_some()).unwrap_or(false)
}

fn elapsed_ms() -> u64 {
    START.get().map_or(0, |t| t.elapsed().as_millis() as u64)
}

pub fn log(s: &str) {
    let Some(t) = START.get() else { return };
    let line = format!("{:9.3} {s}\n", t.elapsed().as_secs_f64());
    if let Ok(l) = LOG.lock() {
        if let Some(tx) = l.as_ref() {
            if tx.send(line).is_ok() {
                SENT.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// a step of the startup / main loop (logged once per change of step)
pub fn step(s: &'static str) {
    beat();
    let mut g = STEP.lock().unwrap();
    if *g != s {
        *g = s;
        drop(g);
        log(s);
    }
}

pub fn beat() {
    BEAT.store(elapsed_ms(), Ordering::Relaxed);
}

/// where the main loop is (not logged; the watchdog reports it)
pub fn here(s: &'static str) {
    if let Ok(mut g) = HERE.lock() {
        *g = s;
    }
}

/// one emulation slice (from Machine::run_until when the log is on)
#[inline]
pub fn slice(now: u64, cs: u16, ip: u32) {
    SLICES.fetch_add(1, Ordering::Relaxed);
    VNOW.store(now, Ordering::Relaxed);
    CSIP.store((cs as u64) << 16 | (ip as u64 & 0xFFFF), Ordering::Relaxed);
}

/// a Rust routine is entered (direct mode)
#[inline]
pub fn routine(name: &'static str) {
    if ON.load(Ordering::Relaxed) {
        ROUTINES.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut g) = ROUTINE.lock() {
            *g = name;
        }
    }
}

/// a DOS/BIOS service is called
#[inline]
pub fn service(id: u16, ax: u16) {
    if ON.load(Ordering::Relaxed) {
        SERVICES.fetch_add(1, Ordering::Relaxed);
        SERVICE.store((id as u64) << 16 | ax as u64, Ordering::Relaxed);
    }
}
