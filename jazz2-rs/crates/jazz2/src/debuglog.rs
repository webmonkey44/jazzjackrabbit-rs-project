//! Debug builds for testers: a copy of the program whose file name ends in
//! `-debug` (jazz2-rs-debug, jazz2-rs-debug.exe) writes
//! `jazz2-rs-debug-log.txt` next to itself, as the JJ1 port's -debug builds
//! do. The program starts itself again as a child; every line the child
//! writes to stderr goes to the log with the time since start, and the log
//! ends with how the child exited (a crash or signal included). Panics get
//! a backtrace (RUST_BACKTRACE=1). The previous log is kept as .old.txt.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

const CHILD: &str = "JAZZ2_DEBUG_CHILD";

/// This is the logged child of a -debug copy (the debugging switches are on)
pub fn is_debug() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Runs the logged child when this is a -debug copy and returns its exit
/// code; None: carry on normally (not a -debug copy, or already the child)
pub fn run() -> Option<i32> {
    if std::env::var_os(CHILD).is_some() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy().into_owned();
    if !stem.ends_with("-debug") {
        return None;
    }
    let dir = exe.parent()?.to_path_buf();
    let log_path = dir.join(format!("{stem}-log.txt"));
    let _ = std::fs::rename(&log_path, dir.join(format!("{stem}-log.old.txt")));
    let mut log = std::fs::File::create(&log_path).ok()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let _ = writeln!(log, "{} {} (debug log)", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    let _ = writeln!(log, "program: {}", exe.display());
    let _ = writeln!(log, "arguments: {args:?}");
    let _ = writeln!(log, "working folder: {}", std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default());
    let _ = writeln!(log, "system: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    let t0 = Instant::now();
    let mut child = match Command::new(&exe).args(&args).env(CHILD, "1").env("RUST_BACKTRACE", "1").stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(log, "could not start the game: {e}");
            return None;
        }
    };
    if let Some(err) = child.stderr.take() {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            eprintln!("{line}");
            let _ = writeln!(log, "{:9.3} {line}", t0.elapsed().as_secs_f64());
            let _ = log.flush();
        }
    }
    let status = child.wait();
    let code = match &status {
        Ok(s) => {
            let _ = writeln!(log, "{:9.3} exit: {s}", t0.elapsed().as_secs_f64());
            s.code().unwrap_or(101)
        }
        Err(e) => {
            let _ = writeln!(log, "{:9.3} lost the game process: {e}", t0.elapsed().as_secs_f64());
            101
        }
    };
    Some(code)
}
