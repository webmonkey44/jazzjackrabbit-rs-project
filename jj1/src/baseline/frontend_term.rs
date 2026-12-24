//! Display back ends that need neither a window system nor SDL video:
//! * `terminal`: the game drawn with half-block characters (or plain ASCII),
//!   text-mode screens drawn as real characters;
//! * `framebuffer` fallback: writes straight into /dev/fb0 (run from a VT).
//! Both take keyboard input from the terminal and use SDL audio if available.

use crate::config::Config;
use crate::machine::Machine;
use crate::term::Term;
use std::collections::HashMap;
use std::time::{Duration, Instant};

struct Audio {
    q: Option<sdl2::audio::AudioQueue<i16>>,
    _sdl: Option<sdl2::Sdl>,
    fx: crate::frontend::AudioFx,
    pos: f64,
    rate: u32,
}

impl Audio {
    fn new(cfg: &Config) -> Audio {
        let sdl = sdl2::init().ok();
        let q = if cfg.card == "none" {
            None
        } else {
            sdl.as_ref().and_then(|s| s.audio().ok()).and_then(|a| {
                let spec = sdl2::audio::AudioSpecDesired { freq: Some(cfg.out_rate as i32), channels: Some(2), samples: Some(512) };
                a.open_queue::<i16, _>(None, &spec).ok()
            })
        };
        if let Some(q) = &q {
            q.resume();
        }
        let rate = q.as_ref().map(|q| q.spec().freq as u32).unwrap_or(cfg.out_rate);
        Audio { q, _sdl: sdl, fx: crate::frontend::AudioFx::new(cfg, rate), pos: 0.0, rate }
    }
    fn push(&mut self, m: &mut Machine) {
        let mut src = std::mem::take(&mut m.hw.sb.out);
        let mut in_rate = m.hw.sb.out_rate.max(4000) as f64;
        let spk = std::mem::take(&mut m.hw.speaker.out);
        if let Some(g) = m.hw.gus.as_mut() {
            if !g.out.is_empty() {
                src = std::mem::take(&mut g.out);
                in_rate = g.out_rate as f64;
            }
        }
        if src.is_empty() && !spk.is_empty() {
            src = spk.iter().flat_map(|&v| [v, v]).collect();
            in_rate = crate::pc::SPEAKER_RATE as f64;
        }
        let Some(q) = &self.q else { return };
        let step = in_rate / self.rate as f64;
        let frames = src.len() / 2;
        let mut buf = Vec::with_capacity(frames * 3);
        while (self.pos as usize) < frames {
            let i = self.pos as usize;
            let (l, r) = self.fx.process(src[2 * i] as f64, src[2 * i + 1] as f64);
            buf.push(l);
            buf.push(r);
            self.pos += step;
        }
        self.pos -= frames as f64;
        if (q.size() as usize / 4) < self.rate as usize / 8 {
            let _ = q.queue_audio(&buf);
        }
    }
}

/// Shared loop: pace emulation to the wall clock, feed terminal keys,
/// call `draw` for each new video frame (rate limited).
fn run_loop(m: &mut Machine, cfg: &Config, mut draw: impl FnMut(&mut Machine, &mut Term) + 'static, max_fps: u32) -> Result<(), String> {
    let mut t = Term::new(&cfg.term_colors);
    let mut audio = Audio::new(cfg);
    let wall0 = Instant::now();
    let mut virt0 = m.hw.now;
    let mut last_frame = 0;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    let quit_after: Option<f64> = std::env::var("JAZZ_QUIT_AFTER").ok().and_then(|v| v.parse().ok());
    // legacy terminals: key held while auto-repeat keeps arriving
    let mut held: HashMap<(u8, bool), Instant> = HashMap::new();
    // one front-end step (input, pacing, audio, drawing); runs as the
    // machine's pump, so also during nested original code under Rust routines
    m.pump = Some(Box::new(move |m: &mut Machine| -> bool {
        if quit_after.map_or(false, |q| wall0.elapsed().as_secs_f64() >= q) {
            return true;
        }
        for (sc, ext, down, legacy) in t.poll_ex() {
            if sc == 0xFF {
                return true; // Ctrl+C
            }
            let send = |m: &mut Machine, sc: u8, ext: bool, down: bool| {
                if ext {
                    m.hw.kbd.push(0xE0);
                }
                m.hw.kbd.push(if down { sc } else { sc | 0x80 });
            };
            if legacy {
                if down {
                    if !held.contains_key(&(sc, ext)) {
                        send(m, sc, ext, true);
                    }
                    held.insert((sc, ext), Instant::now());
                }
            } else {
                send(m, sc, ext, down);
            }
        }
        held.retain(|&(sc, ext), at| {
            if at.elapsed() > Duration::from_millis(140) {
                if ext {
                    m.hw.kbd.push(0xE0);
                }
                m.hw.kbd.push(sc | 0x80);
                false
            } else {
                true
            }
        });
        // real-time pacing (slip when far behind)
        let wall = wall0.elapsed().as_nanos() as u64;
        if m.hw.now > virt0 + wall {
            std::thread::sleep(Duration::from_nanos((m.hw.now - (virt0 + wall)).min(20_000_000)));
        } else if virt0 + wall > m.hw.now + 100_000_000 {
            virt0 = (m.hw.now + 100_000_000).saturating_sub(wall);
        }
        audio.push(m);
        if m.hw.vga.frame_count != last_frame && last_draw.elapsed() >= Duration::from_millis(1000 / max_fps as u64) {
            last_frame = m.hw.vga.frame_count;
            last_draw = Instant::now();
            draw(m, &mut t);
        }
        false
    }));
    let r = loop {
        if m.quit || m.exited.is_some() {
            break Ok(());
        }
        let tt = m.hw.now + 2_000_000;
        if let Err(e) = m.run_until(tt) {
            break if m.quit { Ok(()) } else { Err(e) };
        }
    };
    m.pump = None; // drops the terminal state (restores the tty)
    r
}

/// Play in the terminal.
pub fn run(m: &mut Machine, cfg: &Config) -> Result<(), String> {
    let cfg2 = cfg.clone();
    let fps = if cfg.term_colors == "truecolor" { 30 } else { 35 };
    run_loop(
        m,
        cfg,
        move |m, t| {
            let v = &m.hw.vga;
            if !v.graphics() {
                // text mode: real characters with VGA attribute colours
                let cells: Vec<(u8, u8)> = (0..80 * 25).map(|i| (v.text[i * 2], v.text[i * 2 + 1])).collect();
                let pal = v.front.palette;
                let attr = v.attr;
                t.cells(&cells, 80, 25, &|i| pal[(attr[i as usize & 15] & 0x3F) as usize]);
            } else {
                let mut f = if cfg2.wide_width().is_some() { crate::app::shown(m, cfg2.wide_width()) } else { v.front.clone() };
                f.palette = crate::filter::apply(&f.palette, &cfg2.color_filter);
                t.frame(&f, cfg2.display_ratio(f.width as u32, f.height as u32));
            }
        },
        fps,
    )
}

/// Write frames directly to the Linux framebuffer device (no X/Wayland).
pub fn run_fbdev(m: &mut Machine, cfg: &Config) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    let rd = |p: &str| std::fs::read_to_string(format!("/sys/class/graphics/fb0/{p}")).unwrap_or_default();
    let vs: Vec<usize> = rd("virtual_size").trim().split(',').filter_map(|x| x.parse().ok()).collect();
    let bpp: usize = rd("bits_per_pixel").trim().parse().unwrap_or(32);
    let stride: usize = rd("stride").trim().parse().unwrap_or(vs.first().copied().unwrap_or(640) * bpp / 8);
    let (fw, fh) = (vs.first().copied().unwrap_or(640), vs.get(1).copied().unwrap_or(480));
    let fb = std::fs::OpenOptions::new().write(true).open("/dev/fb0").map_err(|e| format!("/dev/fb0: {e} (needs the 'video' group and a text console)"))?;
    let cfg2 = cfg.clone();
    let integer = cfg.scale_type == "integer";
    run_loop(
        m,
        cfg,
        move |m, _t| {
            let wf;
            let f = if cfg2.wide_width().is_some() {
                wf = crate::app::shown(m, cfg2.wide_width());
                &wf
            } else {
                &m.hw.vga.front
            };
            let ff;
            let f = if cfg2.color_filter != "off" {
                ff = crate::vga::Frame { palette: crate::filter::apply(&f.palette, &cfg2.color_filter), ..f.clone() };
                &ff
            } else {
                f
            };
            let ratio = cfg2.display_ratio(f.width as u32, f.height as u32);
            let r = crate::frontend::fit_rect(fw as u32, fh as u32, f.width as u32, f.height as u32, ratio, integer, &cfg2.zoom);
            // the rectangle may extend past the screen (zoom): clip it
            let (rx, ry, rw, rh) = (r.x() as i64, r.y() as i64, r.width() as i64, r.height() as i64);
            let mut row = vec![0u8; fw * bpp / 8];
            for y in 0..fh {
                row.fill(0);
                let yy = y as i64;
                if yy >= ry && yy < ry + rh {
                    let sy = ((yy - ry) * f.height as i64 / rh) as usize;
                    let (x0, x1) = (rx.max(0), (rx + rw).min(fw as i64));
                    for sxp in x0..x1 {
                        let sx = ((sxp - rx) * f.width as i64 / rw) as usize;
                        let c = f.palette[f.pixels[sy * f.width + sx] as usize];
                        let o = sxp as usize * bpp / 8;
                        match bpp {
                            32 => row[o..o + 4].copy_from_slice(&c.to_le_bytes()),
                            16 => {
                                let v = ((c >> 8) & 0xF800) | ((c >> 5) & 0x07E0) | ((c >> 3) & 0x1F);
                                row[o..o + 2].copy_from_slice(&(v as u16).to_le_bytes());
                            }
                            _ => {
                                row[o] = c as u8;
                                row[o + 1] = (c >> 8) as u8;
                                row[o + 2] = (c >> 16) as u8;
                            }
                        }
                    }
                }
                let _ = (&fb).seek(SeekFrom::Start((y * stride) as u64)).and_then(|_| (&fb).write_all(&row));
            }
        },
        60,
    )
}
