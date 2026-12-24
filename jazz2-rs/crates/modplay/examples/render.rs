//! Renders a module to raw interleaved stereo float32 (the format of tools/openmpt-render.py, for comparison)
//!
//!     cargo run --release -p modplay --example render -- MODULE OUT.f32 SECONDS [RATE] [repeat=N] [interpolation=N] [ramping=N]
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("usage: render MODULE OUT.f32 SECONDS [RATE] [repeat=N] [interpolation=N] [ramping=N]");
        std::process::exit(2);
    }
    let data = std::fs::read(&a[1]).expect("read module");
    let secs: f64 = a[3].parse().unwrap();
    let mut rate = 44100u32;
    let mut repeat = 0i32;
    let (mut interp, mut ramping) = (0, -1);
    for x in &a[4..] {
        if let Some(v) = x.strip_prefix("repeat=") {
            repeat = v.parse().unwrap();
        } else if let Some(v) = x.strip_prefix("interpolation=") {
            interp = v.parse().unwrap();
        } else if let Some(v) = x.strip_prefix("ramping=") {
            ramping = v.parse().unwrap();
        } else {
            rate = x.parse().unwrap();
        }
    }
    let mut m = modplay::Module::load(&data, rate).unwrap_or_else(|| {
        eprintln!("{}: not loaded", a[1]);
        std::process::exit(1)
    });
    m.set_trace(std::env::var_os("MPT_TRACE").is_some());
    m.set_repeat_count(repeat);
    m.set_interpolation_filter_length(interp);
    m.set_volume_ramping(ramping);
    let total = (secs * rate as f64) as usize;
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[2]).unwrap());
    let mut buf = vec![0f32; 2 * 4096];
    let mut done = 0;
    while done < total {
        let want = (total - done).min(4096);
        let n = m.read_f32(&mut buf[..want * 2]);
        if n == 0 {
            break;
        }
        for v in &buf[..n * 2] {
            f.write_all(&v.to_le_bytes()).unwrap();
        }
        done += n;
    }
    println!("{done} frames");
}
