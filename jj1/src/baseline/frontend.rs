//! SDL2 front end: window/scaling (software renderer capable), keyboard and
//! gamepad input as PC scancodes, audio output, input recording.

use crate::machine::Machine;
use sdl2::controller::{Axis, Button, GameController};
use sdl2::event::Event;
use sdl2::keyboard::Scancode;
use sdl2::pixels::PixelFormatEnum;
use sdl2::rect::Rect;
use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

pub struct FrontOpts {
    pub cfg: crate::config::Config,
    pub record: Option<std::path::PathBuf>,
    pub mute: bool,
}

/// PC/XT scancode set 1 for an SDL scancode: (code, extended E0 prefix).
fn pc_scancode(sc: Scancode) -> Option<(u8, bool)> {
    use Scancode::*;
    Some(match sc {
        Escape => (0x01, false),
        Num1 => (0x02, false),
        Num2 => (0x03, false),
        Num3 => (0x04, false),
        Num4 => (0x05, false),
        Num5 => (0x06, false),
        Num6 => (0x07, false),
        Num7 => (0x08, false),
        Num8 => (0x09, false),
        Num9 => (0x0A, false),
        Num0 => (0x0B, false),
        Minus => (0x0C, false),
        Equals => (0x0D, false),
        Backspace => (0x0E, false),
        Tab => (0x0F, false),
        Q => (0x10, false),
        W => (0x11, false),
        E => (0x12, false),
        R => (0x13, false),
        T => (0x14, false),
        Y => (0x15, false),
        U => (0x16, false),
        I => (0x17, false),
        O => (0x18, false),
        P => (0x19, false),
        LeftBracket => (0x1A, false),
        RightBracket => (0x1B, false),
        Return => (0x1C, false),
        LCtrl => (0x1D, false),
        A => (0x1E, false),
        S => (0x1F, false),
        D => (0x20, false),
        F => (0x21, false),
        G => (0x22, false),
        H => (0x23, false),
        J => (0x24, false),
        K => (0x25, false),
        L => (0x26, false),
        Semicolon => (0x27, false),
        Apostrophe => (0x28, false),
        Grave => (0x29, false),
        LShift => (0x2A, false),
        Backslash => (0x2B, false),
        Z => (0x2C, false),
        X => (0x2D, false),
        C => (0x2E, false),
        V => (0x2F, false),
        B => (0x30, false),
        N => (0x31, false),
        M => (0x32, false),
        Comma => (0x33, false),
        Period => (0x34, false),
        Slash => (0x35, false),
        RShift => (0x36, false),
        KpMultiply => (0x37, false),
        LAlt => (0x38, false),
        Space => (0x39, false),
        CapsLock => (0x3A, false),
        F1 => (0x3B, false),
        F2 => (0x3C, false),
        F3 => (0x3D, false),
        F4 => (0x3E, false),
        F5 => (0x3F, false),
        F6 => (0x40, false),
        F7 => (0x41, false),
        F8 => (0x42, false),
        F9 => (0x43, false),
        F10 => (0x44, false),
        NumLockClear => (0x45, false),
        ScrollLock => (0x46, false),
        Kp7 => (0x47, false),
        Kp8 => (0x48, false),
        Kp9 => (0x49, false),
        KpMinus => (0x4A, false),
        Kp4 => (0x4B, false),
        Kp5 => (0x4C, false),
        Kp6 => (0x4D, false),
        KpPlus => (0x4E, false),
        Kp1 => (0x4F, false),
        Kp2 => (0x50, false),
        Kp3 => (0x51, false),
        Kp0 => (0x52, false),
        KpPeriod => (0x53, false),
        F11 => (0x57, false),
        F12 => (0x58, false),
        KpEnter => (0x1C, true),
        RCtrl => (0x1D, true),
        KpDivide => (0x35, true),
        RAlt => (0x38, true),
        Home => (0x47, true),
        Up => (0x48, true),
        PageUp => (0x49, true),
        Left => (0x4B, true),
        Right => (0x4D, true),
        End => (0x4F, true),
        Down => (0x50, true),
        PageDown => (0x51, true),
        Insert => (0x52, true),
        Delete => (0x53, true),
        _ => return None,
    })
}

/// Input event stream (also what gets recorded): raw scancode bytes at virtual time.
pub struct InputSink {
    pub rec: Option<std::io::BufWriter<std::fs::File>>,
}

impl InputSink {
    pub fn send(&mut self, m: &mut Machine, bytes: &[u8]) {
        for &b in bytes {
            m.hw.kbd.push(b);
            if let Some(r) = self.rec.as_mut() {
                let _ = writeln!(r, "{} {:02x}", m.hw.now, b);
            }
        }
    }
    pub fn key(&mut self, m: &mut Machine, code: u8, ext: bool, down: bool) {
        let c = if down { code } else { code | 0x80 };
        if ext {
            self.send(m, &[0xE0, c]);
        } else {
            self.send(m, &[c]);
        }
    }
}

/// Virtual gamepad state mapped onto the game's configured keys.
struct Pad {
    held: HashMap<u8, bool>, // scancode -> down
}

fn game_keys(m: &Machine, key4: u8) -> [u8; 8] {
    // CONFIG.000 bytes 2..10: left,right,up,down,(4 action keys)
    let mut k = [0x4B, 0x4D, 0x48, 0x50, 0x38, 0x39, 0x1D, 0x36];
    for dir in [&m.hle.save_dir, &m.hle.game_dir] {
        if let Ok(d) = std::fs::read(dir.join("CONFIG.000")) {
            if d.len() >= 10 {
                k.copy_from_slice(&d[2..10]);
                break;
            }
        }
    }
    // game key 4 set in setup (the game's Change Keys menu has no entry for it)
    if key4 != 0 {
        k[7] = key4;
    }
    k
}

/// Scancodes in the game's key table that need the E0 prefix when generated.
fn is_ext(code: u8) -> bool {
    // the game's key table stores the base code; arrows are sent with E0 by
    // modern keyboards but the game treats both identically via base code.
    matches!(code, 0x48 | 0x4B | 0x4D | 0x50) && false
}

pub fn run(m: &mut Machine, o: FrontOpts) -> Result<(), String> {
    let cfg = o.cfg.clone();
    struct Legacy {
        software: bool,
        integer: bool,
        ratio: f64,
        linear: bool,
        scale: u32,
    }
    let o2 = Legacy {
        software: cfg.renderer == "software",
        integer: cfg.scale_type == "integer",
        ratio: cfg.display_ratio(320, 200),
        linear: cfg.scale_type == "linear",
        scale: if cfg.scale == 0 { 3 } else { cfg.scale },
    };
    if !matches!(cfg.renderer.as_str(), "auto" | "software") {
        sdl2::hint::set("SDL_RENDER_DRIVER", &cfg.renderer);
    }
    // Windows sleeps in 15.6 ms steps unless asked for 1 ms timer
    // resolution (the real-time pacing below sleeps for a few ms)
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(ms: u32) -> u32;
        }
        unsafe { timeBeginPeriod(1) };
    }
    crate::dlog::step("SDL init");
    // controllers: SDL's Windows joystick work (device changes, polling)
    // on its own thread, and not the Windows.Gaming.Input backend, whose
    // polling can block the event pump for up to a second (seen as rare
    // freezes); XInput, raw input and HID controllers still work
    sdl2::hint::set("SDL_JOYSTICK_THREAD", "1");
    sdl2::hint::set("SDL_JOYSTICK_WGI", "0");
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    crate::dlog::log(&format!("video driver {:?}", video.current_video_driver()));
    let audio = sdl.audio().ok();
    crate::dlog::log(&format!("audio {:?}", audio.as_ref().map(|a| a.current_audio_driver())));
    // (keyboard only: no controller subsystem at all)
    let gc_sub = if cfg.input_device == "keyboard" { None } else { sdl.game_controller().ok() };
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", if o2.linear { "1" } else { "0" });
    if o2.software {
        sdl2::hint::set("SDL_FRAMEBUFFER_ACCELERATION", "0");
    }
    let (ww, wh) = (320 * o2.scale, (320.0 * o2.scale as f64 / o2.ratio).round() as u32);
    let zoom = cfg.zoom.clone();
    let wide_w = cfg.wide_width();
    // Smooth frame rate (setup: Frame Rate), not with the expanded
    // widescreen view: None = the game's own frames
    let smooth_rate = if wide_w.is_none() { cfg.smooth_rate() } else { None };
    let mut smooth = smooth_rate.map(|_| crate::smooth::Smooth::new());
    let present_period = match smooth_rate {
        // monitor refresh (vsync waits for it): present about once per refresh
        Some(None) => {
            let hz = video.current_display_mode(0).map(|d| d.refresh_rate).unwrap_or(60).clamp(30, 500);
            Duration::from_nanos(1_000_000_000 / hz as u64 * 3 / 4)
        }
        Some(Some(hz)) => Duration::from_nanos(1_000_000_000 / hz as u64),
        None => Duration::ZERO,
    };
    if smooth.is_some() {
        m.pump_ns = 1_000_000; // pictures between the game's frames
    }
    let mut next_present = Instant::now();
    let mut wb = video.window("Jazz Jackrabbit", ww, wh);
    wb.position_centered().resizable();
    match cfg.output.as_str() {
        "fullscreen" => {
            wb.fullscreen();
        }
        "desktop" | "framebuffer" => {
            wb.fullscreen_desktop();
        }
        _ => {
            if cfg.scale == 0 {
                wb.maximized();
            }
        }
    }
    let window = wb.build().map_err(|e| e.to_string())?;
    let mut cb = window.into_canvas();
    if o2.software {
        cb = cb.software();
    } else {
        cb = cb.accelerated();
    }
    if cfg.vsync || smooth_rate == Some(None) {
        cb = cb.present_vsync();
    }
    let mut canvas = match cb.build() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("accelerated renderer failed ({e}); falling back to software");
            let w = video.window("Jazz Jackrabbit", ww, wh).position_centered().resizable().build().map_err(|e| e.to_string())?;
            w.into_canvas().software().build().map_err(|e| e.to_string())?
        }
    };
    eprintln!("renderer: {}", canvas.info().name);
    crate::dlog::log(&format!("renderer {} {:?}, window {:?}", canvas.info().name, canvas.info().flags, canvas.output_size()));
    // leaked so the streaming texture can live in the pump closure ('static)
    let tc: &'static sdl2::render::TextureCreator<sdl2::video::WindowContext> = Box::leak(Box::new(canvas.texture_creator()));
    let mut tex_size = (320u32, 200u32);
    let mut tex = tc.create_texture_streaming(PixelFormatEnum::ARGB8888, 320, 200).map_err(|e| e.to_string())?;

    let queue: Option<sdl2::audio::AudioQueue<i16>> = if o.mute || cfg.card == "none" {
        None
    } else {
        audio.as_ref().and_then(|a| {
            let spec = sdl2::audio::AudioSpecDesired { freq: Some(cfg.out_rate as i32), channels: Some(2), samples: Some(512) };
            a.open_queue::<i16, _>(None, &spec).ok()
        })
    };
    if let Some(q) = &queue {
        q.resume();
    }
    let out_rate = queue.as_ref().map(|q| q.spec().freq as u32).unwrap_or(44100);
    let mut resample_pos: f64 = 0.0;
    let mut last_sample = (0i16, 0i16);

    let mut controllers: Vec<GameController> = Vec::new();
    let mut pad = Pad { held: HashMap::new() };
    let mut keys = game_keys(m, cfg.game_key4);
    let mut keys_refresh = Instant::now();

    let sink_rc = std::rc::Rc::new(std::cell::RefCell::new(InputSink { rec: o.record.as_ref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("record file"))) }));
    if let Some(r) = sink_rc.borrow_mut().rec.as_mut() {
        let _ = writeln!(r, "# jazz input log v1 start_unix={}", m.hle.start_unix);
    }

    let mut events = sdl.event_pump()?;
    let wall0 = Instant::now();
    let mut virt0 = m.hw.now;
    let mut last_frame = m.hw.vga.frame_count;
    let mut wide_seen = (m.hw.vga.frame_count, Instant::now());
    let mut last_present = Instant::now();
    let mut fullscreen = matches!(cfg.output.as_str(), "fullscreen" | "desktop" | "framebuffer");
    let mut fx = AudioFx::new(&cfg, out_rate);
    let scan = match cfg.scanlines.as_str() {
        "light" => 0.75,
        "heavy" => 0.45,
        _ => 1.0,
    };
    let sink_pump = sink_rc.clone();
    let quit_after: Option<f64> = std::env::var("JAZZ_QUIT_AFTER").ok().and_then(|v| v.parse().ok());
    // One front-end step: input, real-time pacing, audio, video. Runs as the
    // machine's pump, i.e. also while Rust routines execute nested original
    // code (fades, waits for a key, ...).
    let dlog_on = crate::dlog::enabled();
    let (mut dl_next, mut dl_ticks, mut dl_presents, mut dl_events, mut dl_sleep) = (1u64, 0u64, 0u64, 0u64, 0f64);
    // presentation: longest gap between shown frames, longest present call,
    // frames made but never shown (skipped), last shown frame's time
    let (mut dl_gap, mut dl_pres_max, mut dl_skipped, mut dl_last_shown) = (0f64, 0f64, 0u64, Instant::now());
    // slow spots (debug log): emulation between two pumps, or one pump,
    // taking over 40 ms is logged with where the time went
    let mut dl_end = Instant::now();
    let mut dl_v_end = 0u64;
    let mut dl_counts = (0u64, 0u64);
    let mut dl_phase: [(&str, f64); 6] = [("events", 0.0), ("pacing", 0.0), ("audio", 0.0), ("video", 0.0), ("present", 0.0), ("other", 0.0)];
    let mut dl_mark = Instant::now();
    // time inside SDL's event poll (part of "events")
    let mut dl_poll = 0f64;
    let mut tick = move |m: &mut Machine| -> Result<bool, String> {
        if dlog_on {
            use std::sync::atomic::Ordering::Relaxed;
            let between = dl_end.elapsed().as_secs_f64();
            let (r, sv) = (crate::dlog::ROUTINES.load(Relaxed), crate::dlog::SERVICES.load(Relaxed));
            if between > 0.040 {
                let c = crate::dlog::CSIP.load(Relaxed);
                crate::dlog::log(&format!(
                    "slow: {:.1} ms of emulation between pumps (game time +{:.1} ms, {} routines, {} services, cs:ip {:04x}:{:04x})",
                    between * 1e3,
                    m.hw.now.saturating_sub(dl_v_end) as f64 / 1e6,
                    r - dl_counts.0,
                    sv - dl_counts.1,
                    c >> 16,
                    c & 0xFFFF
                ));
            }
            dl_counts = (r, sv);
            dl_mark = Instant::now();
            for p in dl_phase.iter_mut() {
                p.1 = 0.0;
            }
            dl_poll = 0.0;
        }
        // time since the last mark goes to phase k
        let mut lap = |k: usize| {
            if dlog_on {
                let n = Instant::now();
                dl_phase[k].1 += (n - dl_mark).as_secs_f64();
                dl_mark = n;
            }
        };
        if dlog_on {
            crate::dlog::step("game running");
            dl_ticks += 1;
            let w = wall0.elapsed().as_secs();
            if w >= dl_next {
                dl_next = w + 1;
                crate::dlog::log(&format!(
                    "t {w}s: game time {:.2}s (lead {:+.1} ms), frames {}, ticks {dl_ticks}, shown {dl_presents}, skipped {dl_skipped}, longest gap {:.1} ms, longest present {:.1} ms, events {dl_events}, slept {:.0} ms, text mode {}",
                    m.hw.now as f64 / 1e9,
                    (m.hw.now as f64 - (virt0 + wall0.elapsed().as_nanos() as u64) as f64) / 1e6,
                    m.hw.vga.frame_count,
                    dl_gap * 1e3,
                    dl_pres_max * 1e3,
                    dl_sleep * 1e3,
                    m.hw.vga.front.text_mode
                ));
                (dl_ticks, dl_presents, dl_events, dl_sleep, dl_gap, dl_pres_max, dl_skipped) = (0, 0, 0, 0.0, 0.0, 0.0, 0);
            }
        }
        if dlog_on {
            crate::dlog::here("events");
        }
        let mut sink = sink_pump.borrow_mut();
        if quit_after.map_or(false, |q| wall0.elapsed().as_secs_f64() >= q) {
            return Ok(true); // JAZZ_QUIT_AFTER (testing aid)
        }
        while let Some(ev) = {
            let tp = Instant::now();
            let e = events.poll_event();
            if dlog_on {
                dl_poll += tp.elapsed().as_secs_f64();
            }
            e
        } {
            if dlog_on {
                dl_events += 1;
                if matches!(ev, Event::Quit { .. } | Event::Window { .. } | Event::KeyDown { repeat: false, .. }) {
                    crate::dlog::log(&format!("event {ev:?}"));
                }
            }
            match ev {
                Event::Quit { .. } => return Ok(true),
                Event::KeyDown { scancode: Some(Scancode::Return), keymod, repeat: false, .. }
                    if keymod.intersects(sdl2::keyboard::Mod::LALTMOD | sdl2::keyboard::Mod::RALTMOD) =>
                {
                    fullscreen = !fullscreen;
                    let _ = canvas.window_mut().set_fullscreen(if fullscreen { sdl2::video::FullscreenType::Desktop } else { sdl2::video::FullscreenType::Off });
                }
                Event::KeyDown { scancode: Some(Scancode::F11), repeat: false, keymod, .. } if keymod.intersects(sdl2::keyboard::Mod::LCTRLMOD) => {
                    fullscreen = !fullscreen;
                    let _ = canvas.window_mut().set_fullscreen(if fullscreen { sdl2::video::FullscreenType::Desktop } else { sdl2::video::FullscreenType::Off });
                }
                Event::KeyDown { scancode: Some(sc), repeat, .. } => {
                    if let Some((c, ext)) = pc_scancode(sc) {
                        // typematic repeat is forwarded like a real keyboard
                        let _ = repeat;
                        sink.key(m, c, ext, true);
                    }
                }
                Event::KeyUp { scancode: Some(sc), .. } => {
                    if let Some((c, ext)) = pc_scancode(sc) {
                        sink.key(m, c, ext, false);
                    }
                }
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(g) = &gc_sub {
                        if let Ok(c) = g.open(which) {
                            let wanted = match cfg.input_device.as_str() {
                                "auto" => true,
                                "keyboard" => false,
                                name => c.name() == name,
                            };
                            eprintln!("controller: {}{}", c.name(), if wanted { "" } else { " (ignored by settings)" });
                            if wanted {
                                if cfg.pad_mode == "joystick" && !m.hw.joy_present {
                                    // a centred stick until it moves
                                    m.hw.joy_present = true;
                                    m.hw.joy_axes = [24_000 + 550_000; 4];
                                }
                                controllers.push(c);
                            }
                        }
                    }
                }
                Event::ControllerButtonDown { button, which, .. } | Event::ControllerButtonUp { button, which, .. } if controllers.iter().any(|c| c.instance_id() == which) => {
                    let down = matches!(ev, Event::ControllerButtonDown { .. });
                    if cfg.pad_mode == "joystick" {
                        let bit = match button {
                            Button::A => Some(0x10),
                            Button::B => Some(0x20),
                            Button::X => Some(0x40),
                            Button::Y => Some(0x80),
                            _ => None,
                        };
                        if let Some(b) = bit {
                            if down { m.hw.joy_buttons &= !b } else { m.hw.joy_buttons |= b }
                            continue;
                        }
                    }
                    if keys_refresh.elapsed() > Duration::from_secs(1) {
                        keys = game_keys(m, cfg.game_key4);
                        keys_refresh = Instant::now();
                    }
                    let code = match button {
                        Button::DPadLeft => Some(keys[0]),
                        Button::DPadRight => Some(keys[1]),
                        Button::DPadUp => Some(keys[2]),
                        Button::DPadDown => Some(keys[3]),
                        Button::A => Some(keys[cfg.pad_map[0] as usize & 7]),
                        Button::B => Some(keys[cfg.pad_map[1] as usize & 7]),
                        Button::X => Some(keys[cfg.pad_map[2] as usize & 7]),
                        Button::Y => Some(keys[cfg.pad_map[3] as usize & 7]),
                        Button::Start => Some(0x1C),
                        Button::Back => Some(0x01),
                        Button::LeftShoulder => Some(keys[cfg.pad_map[4] as usize & 7]),
                        Button::RightShoulder => Some(keys[cfg.pad_map[5] as usize & 7]),
                        _ => None,
                    };
                    if let Some(c) = code {
                        set_pad(&mut pad, &mut sink, m, c, down);
                    }
                }
                Event::ControllerAxisMotion { axis, value, which, .. } if controllers.iter().any(|c| c.instance_id() == which) => {
                    let th = cfg.deadzone.min(32000) as i16;
                    if cfg.pad_mode == "joystick" {
                        // PC gameport: RC timing ~ 24us..1.1ms across the stick range
                        let t = 24_000 + ((value as i32 + 32768) as u64 * 1_100_000 / 65536);
                        match axis {
                            Axis::LeftX => m.hw.joy_axes[0] = t,
                            Axis::LeftY => m.hw.joy_axes[1] = t,
                            Axis::RightX => m.hw.joy_axes[2] = t,
                            Axis::RightY => m.hw.joy_axes[3] = t,
                            _ => {}
                        }
                        continue;
                    }
                    match axis {
                        Axis::LeftX => {
                            set_pad(&mut pad, &mut sink, m, keys[0], value < -th);
                            set_pad(&mut pad, &mut sink, m, keys[1], value > th);
                        }
                        Axis::LeftY => {
                            set_pad(&mut pad, &mut sink, m, keys[2], value < -th);
                            set_pad(&mut pad, &mut sink, m, keys[3], value > th);
                        }
                        Axis::TriggerRight => set_pad(&mut pad, &mut sink, m, keys[cfg.pad_map[7] as usize & 7], value > 8000),
                        Axis::TriggerLeft => set_pad(&mut pad, &mut sink, m, keys[cfg.pad_map[6] as usize & 7], value > 8000),
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        lap(0);
        if dlog_on {
            crate::dlog::here("pacing");
        }
        // real-time pacing: virtual time may not run ahead of the wall clock;
        // when far behind, slip rather than spiral
        let wall = wall0.elapsed().as_nanos() as u64;
        if m.hw.now > virt0 + wall {
            let ahead = m.hw.now - (virt0 + wall);
            let ts = Instant::now();
            std::thread::sleep(Duration::from_nanos(ahead.min(20_000_000)));
            if dlog_on {
                dl_sleep += ts.elapsed().as_secs_f64();
            }
        } else if virt0 + wall > m.hw.now + 100_000_000 {
            if dlog_on {
                crate::dlog::log(&format!("slip: {:.1} ms behind, the game continues 100 ms behind", (virt0 + wall - m.hw.now) as f64 / 1e6));
            }
            virt0 = (m.hw.now + 100_000_000).saturating_sub(wall);
        }

        lap(1);
        if dlog_on {
            crate::dlog::here("audio");
        }
        // audio: resample SB output to the device rate
        let mut sb_out = std::mem::take(&mut m.hw.sb.out);
        let mut in_rate = m.hw.sb.out_rate.max(4000) as f64;
        let spk = std::mem::take(&mut m.hw.speaker.out);
        if let Some(g) = m.hw.gus.as_mut() {
            if !g.out.is_empty() {
                sb_out = std::mem::take(&mut g.out);
                in_rate = g.out_rate as f64;
            }
        }
        if sb_out.is_empty() && !spk.is_empty() {
            sb_out = spk.iter().flat_map(|&v| [v, v]).collect();
            in_rate = crate::pc::SPEAKER_RATE as f64;
        }
        if let Some(q) = &queue {
            let step = in_rate / out_rate as f64;
            let mut buf = Vec::with_capacity(sb_out.len() * 3);
            let frames = sb_out.len() / 2;
            while (resample_pos as usize) < frames {
                let i = resample_pos as usize;
                let f = resample_pos - i as f64;
                let (l0, r0) = if i == 0 { last_sample } else { (sb_out[2 * i - 2], sb_out[2 * i - 1]) };
                let (l1, r1) = (sb_out[2 * i], sb_out[2 * i + 1]);
                let (l, r) = if fx.nearest { (l1 as f64, r1 as f64) } else { (l0 as f64 + (l1 as f64 - l0 as f64) * f, r0 as f64 + (r1 as f64 - r0 as f64) * f) };
                let (l, r) = fx.process(l, r);
                buf.push(l);
                buf.push(r);
                resample_pos += step;
            }
            resample_pos -= frames as f64;
            if frames > 0 {
                last_sample = (sb_out[2 * frames - 2], sb_out[2 * frames - 1]);
            }
            // keep latency bounded (~120 ms)
            let queued = q.size() as usize / 4;
            if queued < out_rate as usize / 8 {
                let _ = q.queue_audio(&buf);
            }
        }

        // present new frames, but never while behind real time: with vsync
        // `present` blocks until the display refreshes, which would throttle
        // the 70 Hz game to a 60 Hz display (frames are skipped instead)
        lap(2);
        if dlog_on {
            crate::dlog::here("video");
        }
        let behind = (virt0 + wall0.elapsed().as_nanos() as u64).saturating_sub(m.hw.now);
        // (and at least every 50 ms when it never quite catches up, e.g. a
        // coarse system timer: never a stale screen)
        // Without vsync (default) every new frame is shown when the pump
        // sees it - at its emulated retrace, the pacing above having slept
        // until then - unless far behind (catching up after a stall).
        let show_now = if cfg.vsync { behind < 8_000_000 } else { behind < 40_000_000 };
        // smooth: a picture on its own schedule (monitor refresh / chosen Hz)
        let smooth_due = match smooth.as_mut() {
            Some(sm) => {
                sm.observe(m);
                let now = Instant::now();
                if now >= next_present {
                    next_present = if now > next_present + present_period { now + present_period } else { next_present + present_period };
                    true
                } else {
                    false
                }
            }
            None => false,
        };
        // wide view: the game takes its level picture (pel panning write)
        // just after the retrace the frame is shown at; wait for it (a few
        // ms at most) so the frame is not shown without its side views
        if m.hw.vga.frame_count != wide_seen.0 {
            wide_seen = (m.hw.vga.frame_count, Instant::now());
        }
        let capture_pending = wide_w.is_some()
            && m.hw.wide.as_ref().is_some_and(|t| t.fresh(m.hw.vga.frame_count) && t.start != m.hw.vga.shown_start)
            && wide_seen.1.elapsed() < Duration::from_millis(12);
        if smooth_due || (smooth.is_none() && !capture_pending && m.hw.vga.frame_count != last_frame && (show_now || last_present.elapsed() >= Duration::from_millis(50))) {
            if dlog_on {
                dl_skipped += (m.hw.vga.frame_count - last_frame).saturating_sub(1);
                dl_gap = dl_gap.max(dl_last_shown.elapsed().as_secs_f64());
                dl_last_shown = Instant::now();
            }
            last_frame = m.hw.vga.frame_count;
            last_present = Instant::now();
            dl_presents += 1;
            let wf;
            let sp = smooth.as_ref().and_then(|sm| sm.picture(m, virt0 + wall0.elapsed().as_nanos() as u64));
            let f = if let Some(p) = sp {
                wf = p;
                &wf
            } else if wide_w.is_some() || cfg.see_through == "always" {
                // aspect "window": the expanded view as wide as the window
                let ww = match (wide_w, cfg.aspect.as_str()) {
                    (Some(_), "window") => {
                        let (ow, oh) = canvas.output_size()?;
                        Some(crate::wide::window_width(ow, oh))
                    }
                    _ => wide_w,
                };
                wf = crate::app::shown(m, ww);
                &wf
            } else {
                &m.hw.vga.front
            };
            if f.text_mode {
                canvas.set_draw_color(sdl2::pixels::Color::RGB(0, 0, 0));
                canvas.clear();
            } else {
                let rows_per = if scan < 1.0 { 2 } else { 1 };
                if (f.width as u32, f.height as u32 * rows_per) != tex_size {
                    tex_size = (f.width as u32, f.height as u32 * rows_per);
                    tex = tc.create_texture_streaming(PixelFormatEnum::ARGB8888, tex_size.0, tex_size.1).map_err(|e| e.to_string())?;
                }
                let pal = crate::filter::apply(&f.palette, &cfg.color_filter);
                // setup Show Coordinates: a faint position label for screenshots
                let label = if cfg.show_coords { m.hw.wide.as_ref().and_then(|t| crate::wide::coords_label(&m.hw.ram[..], t, f, m.hw.vga.frame_count)) } else { None };
                let dim = |c: u32| -> u32 {
                    let k = |v: u32| ((v as f64) * scan) as u32;
                    k(c >> 16 & 255) << 16 | k(c >> 8 & 255) << 8 | k(c & 255)
                };
                tex.with_lock(None, |buf: &mut [u8], pitch: usize| {
                    for y in 0..f.height {
                        for r in 0..rows_per as usize {
                            let oy = y * rows_per as usize + r;
                            let row = &mut buf[oy * pitch..oy * pitch + f.width * 4];
                            for x in 0..f.width {
                                let mut c = pal[f.pixels[y * f.width + x] as usize];
                                if r == 1 {
                                    c = dim(c);
                                }
                                row[x * 4..x * 4 + 4].copy_from_slice(&(c | 0xFF00_0000).to_le_bytes());
                            }
                        }
                    }
                    if let Some(text) = &label {
                        // a box darkened by half behind it, then the text
                        // 80% towards white: faint but readable on any
                        // background
                        let mut blend = |x: i32, y: i32, to: u8, k: u32| {
                            if x < 0 || y < 0 || x as usize >= f.width || y as usize >= f.height {
                                return;
                            }
                            for r in 0..rows_per as usize {
                                let o = (y as usize * rows_per as usize + r) * pitch + x as usize * 4;
                                for v in &mut buf[o..o + 3] {
                                    *v = ((*v as u32 * (100 - k) + to as u32 * k) / 100) as u8;
                                }
                            }
                        };
                        for y in 1..9 {
                            for x in 1..text.chars().count() as i32 * 4 + 2 {
                                blend(x, y, 0, 50);
                            }
                        }
                        crate::wide::label_pixels(text, &mut |x, y| blend(x + 2, y + 2, 255, 80));
                    }
                })?;
                let (ow, oh) = canvas.output_size()?;
                // aspect "window" with the stretched view: fill the window
                let r = if cfg.aspect == "window" && wide_w.is_none() && !f.text_mode { ow as f64 / oh as f64 } else { cfg.display_ratio(tex_size.0, tex_size.1 / rows_per) };
                let dst = fit_rect(ow, oh, tex_size.0, tex_size.1 / rows_per, r, o2.integer, &zoom);
                canvas.set_draw_color(sdl2::pixels::Color::RGB(0, 0, 0));
                canvas.clear();
                canvas.copy(&tex, None, Some(dst))?;
            }
            lap(3);
            if dlog_on {
                crate::dlog::here("present");
            }
            let tp = Instant::now();
            canvas.present();
            lap(4);
            if dlog_on {
                dl_pres_max = dl_pres_max.max(tp.elapsed().as_secs_f64());
            }
        }
        lap(5);
        if dlog_on {
            crate::dlog::here("emulation");
            let total: f64 = dl_phase.iter().map(|p| p.1).sum();
            if total > 0.040 {
                let parts: Vec<String> = dl_phase.iter().filter(|p| p.1 >= 0.001).map(|p| format!("{} {:.1}", p.0, p.1 * 1e3)).collect();
                crate::dlog::log(&format!("slow: pump took {:.1} ms ({} ms; inside SDL's event poll {:.1} ms)", total * 1e3, parts.join(", "), dl_poll * 1e3));
            }
            dl_end = Instant::now();
            dl_v_end = m.hw.now;
        }
        Ok(false)
    };
    let pump_time = std::rc::Rc::new(std::cell::Cell::new((0f64, 0u64)));
    let pt = pump_time.clone();
    m.pump = Some(Box::new(move |m: &mut Machine| match { let t0 = Instant::now(); let r = tick(m); let (a, n) = pt.get(); pt.set((a + t0.elapsed().as_secs_f64(), n + 1)); r } {
        Ok(q) => q,
        Err(e) => {
            eprintln!("front end: {e}");
            true
        }
    }));
    crate::dlog::step("first game slice");
    let r = loop {
        if m.quit || m.exited.is_some() {
            break Ok(());
        }
        let t = m.hw.now + 2_000_000;
        if let Err(e) = m.run_until(t) {
            break if m.quit { Ok(()) } else { Err(e) };
        }
    };
    m.pump = None;
    if std::env::var("JAZZ_QUIT_AFTER").is_ok() {
        let (a, n) = pump_time.get();
        eprintln!("front end: {n} pump calls, {a:.2}s inside (incl. pacing sleeps), virtual {:.2}s", m.hw.now as f64 / 1e9);
    }
    if let Some(r) = sink_rc.borrow_mut().rec.as_mut() {
        let _ = writeln!(r, "end {}", m.hw.now);
        let _ = r.flush();
    }
    r
}

fn set_pad(p: &mut Pad, sink: &mut InputSink, m: &mut Machine, code: u8, down: bool) {
    let was = p.held.get(&code).copied().unwrap_or(false);
    if was != down {
        p.held.insert(code, down);
        sink.key(m, code, is_ext(code), down);
    }
}

/// Destination rectangle for a w x h picture shown at display aspect `ratio`
/// (width / height: 4:3 like a CRT, w/h for square pixels, or a widescreen
/// stretch), centred in the ow x oh output. `integer` keeps whole vertical
/// multiples of the source lines. `zoom` (off | fill | 1.25 | 1.5 | 2) can
/// make the rectangle larger than the output (cropped, centred): x/y may be
/// negative then.
pub fn fit_rect(ow: u32, oh: u32, w: u32, h: u32, ratio: f64, integer: bool, zoom: &str) -> Rect {
    // display size of the image at scale 1
    let (dw, dh) = (w as f64, w as f64 / ratio);
    let mut s = (ow as f64 / dw).min(oh as f64 / dh);
    match zoom {
        "fill" => s = (ow as f64 / dw).max(oh as f64 / dh),
        "1.25" => s *= 1.25,
        "1.5" => s *= 1.5,
        "2" => s *= 2.0,
        _ => {
            if integer {
                // integer vertical scale for the source lines
                let sv = ((s * dh) / h as f64).floor().max(1.0);
                s = sv * h as f64 / dh;
                if s * dw > ow as f64 {
                    s = (ow as f64 / dw).min(oh as f64 / dh);
                }
            }
        }
    }
    let rw = (dw * s).round() as u32;
    let rh = (dh * s).round() as u32;
    Rect::new((ow as i32 - rw as i32) / 2, (oh as i32 - rh as i32) / 2, rw, rh)
}

/// SDL window for the setup utility (720x400 text mode, 4:3 like a CRT).
pub struct SdlSetup {
    _sdl: sdl2::Sdl,
    canvas: sdl2::render::Canvas<sdl2::video::Window>,
    events: sdl2::EventPump,
    gc: Option<sdl2::GameControllerSubsystem>,
    vga: crate::vga::Vga,
}

impl SdlSetup {
    pub fn new(software: bool) -> Result<Self, String> {
        let sdl = sdl2::init()?;
        let video = sdl.video()?;
        let gc = sdl.game_controller().ok();
        let w = video.window("Jazz Jackrabbit Setup", 960, 720).position_centered().resizable().build().map_err(|e| e.to_string())?;
        let canvas = if software { w.into_canvas().software().build() } else { w.into_canvas().build() }.map_err(|e| e.to_string())?;
        let events = sdl.event_pump()?;
        Ok(SdlSetup { _sdl: sdl, canvas, events, gc, vga: crate::vga::Vga::new() })
    }
}

impl crate::setup::Display for SdlSetup {
    fn show(&mut self, s: &crate::setup::Screen) {
        crate::setup::render(s, &mut self.vga);
        let f = &self.vga.front;
        let tc = self.canvas.texture_creator();
        let Ok(mut tex) = tc.create_texture_streaming(PixelFormatEnum::ARGB8888, f.width as u32, f.height as u32) else { return };
        let _ = tex.with_lock(None, |buf: &mut [u8], pitch: usize| {
            for y in 0..f.height {
                for x in 0..f.width {
                    let c = f.palette[f.pixels[y * f.width + x] as usize] | 0xFF00_0000;
                    buf[y * pitch + x * 4..y * pitch + x * 4 + 4].copy_from_slice(&c.to_le_bytes());
                }
            }
        });
        let (ow, oh) = self.canvas.output_size().unwrap_or((960, 720));
        // text mode is 720x400 shown on a 4:3 screen
        let s = (ow as f64 / 4.0).min(oh as f64 / 3.0);
        let (rw, rh) = ((4.0 * s) as u32, (3.0 * s) as u32);
        self.canvas.set_draw_color(sdl2::pixels::Color::RGB(0, 0, 0));
        self.canvas.clear();
        let _ = self.canvas.copy(&tex, None, Some(Rect::new(((ow - rw) / 2) as i32, ((oh - rh) / 2) as i32, rw, rh)));
        self.canvas.present();
    }
    fn key(&mut self) -> Option<crate::setup::Key> {
        use crate::setup::Key;
        for ev in self.events.poll_iter() {
            match ev {
                Event::Quit { .. } => return Some(Key::Esc),
                Event::KeyDown { scancode: Some(sc), .. } => {
                    if let Some((c, e)) = pc_scancode(sc) {
                        if let Some(k) = crate::term::to_setup_key(c, e) {
                            return Some(k);
                        }
                    }
                }
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(g) = &self.gc {
                        let _ = g.open(which).map(|c| std::mem::forget(c));
                    }
                }
                Event::ControllerButtonDown { button, .. } => {
                    return Some(match button {
                        Button::DPadUp => Key::Up,
                        Button::DPadDown => Key::Down,
                        Button::DPadLeft => Key::Left,
                        Button::DPadRight => Key::Right,
                        Button::A | Button::Start => Key::Enter,
                        Button::B | Button::Back => Key::Esc,
                        _ => continue,
                    });
                }
                _ => {}
            }
        }
        None
    }
    fn controllers(&mut self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(g) = &self.gc {
            for i in 0..g.num_joysticks().unwrap_or(0) {
                if g.is_game_controller(i) {
                    if let Ok(n) = g.name_for_index(i) {
                        v.push(n);
                    }
                }
            }
        }
        v
    }
}


/// Optional "period hardware" audio colouring, applied after resampling.
pub struct AudioFx {
    pub nearest: bool,
    vol: f64,
    crush: bool,
    lp: Option<(f64, [f64; 4])>,      // two cascaded one-pole low-pass (coef, state L1,R1,L2,R2)
    hp: Option<(f64, [f64; 4])>,      // speaker high-pass (coef, x1L,y1L,x1R,y1R)
    spk_lp: Option<(f64, [f64; 2])>,  // speaker treble roll-off
    soft_clip: bool,
    hiss: f64,
    hum: f64,
    hum_hz: f64,
    phase: f64,
    rate: f64,
    rng: u32,
}

fn one_pole(fc: f64, rate: f64) -> f64 {
    1.0 - (-2.0 * std::f64::consts::PI * fc / rate).exp()
}

impl AudioFx {
    pub fn new(c: &crate::config::Config, rate: u32) -> Self {
        let r = rate as f64;
        let lp = match c.fx_lowpass.as_str() {
            "card" => Some((one_pole(9_000.0, r), [0.0; 4])),
            "muffled" => Some((one_pole(3_200.0, r), [0.0; 4])),
            _ => None,
        };
        let (hp, spk_lp, soft_clip) = match c.fx_speaker.as_str() {
            "desktop" => (Some((one_pole(140.0, r), [0.0; 4])), Some((one_pole(8_500.0, r), [0.0; 2])), false),
            "tiny" => (Some((one_pole(450.0, r), [0.0; 4])), Some((one_pole(4_500.0, r), [0.0; 2])), true),
            _ => (None, None, false),
        };
        AudioFx {
            nearest: c.fx_resample == "nearest",
            vol: c.volume as f64 / 100.0,
            crush: c.fx_crush,
            lp,
            hp,
            spk_lp,
            soft_clip,
            hiss: c.fx_hiss as f64 * 8.0,
            hum: if c.fx_hum > 0 { 220.0 } else { 0.0 },
            hum_hz: c.fx_hum as f64,
            phase: 0.0,
            rate: r,
            rng: 0x1234_5678,
        }
    }

    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f64 / u32::MAX as f64) * 2.0 - 1.0
    }

    pub fn process(&mut self, mut l: f64, mut r: f64) -> (i16, i16) {
        if self.crush {
            l = ((l as i32) >> 8 << 8) as f64;
            r = ((r as i32) >> 8 << 8) as f64;
        }
        if let Some((a, st)) = self.lp.as_mut() {
            st[0] += *a * (l - st[0]);
            st[1] += *a * (r - st[1]);
            st[2] += *a * (st[0] - st[2]);
            st[3] += *a * (st[1] - st[3]);
            l = st[2];
            r = st[3];
        }
        if self.hiss > 0.0 {
            l += self.noise() * self.hiss;
            r += self.noise() * self.hiss;
        }
        if self.hum > 0.0 {
            self.phase += self.hum_hz / self.rate;
            let p = self.phase * 2.0 * std::f64::consts::PI;
            let h = self.hum * (p.sin() + 0.5 * (2.0 * p).sin() + 0.25 * (3.0 * p).sin());
            l += h;
            r += h;
        }
        if let Some((a, st)) = self.hp.as_mut() {
            // one-pole high-pass: y = x - lowpass(x)
            st[0] += *a * (l - st[0]);
            st[2] += *a * (r - st[2]);
            l -= st[0];
            r -= st[2];
        }
        if let Some((a, st)) = self.spk_lp.as_mut() {
            st[0] += *a * (l - st[0]);
            st[1] += *a * (r - st[1]);
            l = st[0];
            r = st[1];
        }
        if self.soft_clip {
            let k = 22000.0;
            l = k * (l / k).tanh();
            r = k * (r / k).tanh();
        }
        let v = self.vol;
        ((l * v).clamp(-32768.0, 32767.0) as i16, (r * v).clamp(-32768.0, 32767.0) as i16)
    }
}

#[cfg(test)]
mod fit_tests {
    use super::fit_rect;

    fn r(ow: u32, oh: u32, ratio: f64, integer: bool, zoom: &str) -> (i32, i32, u32, u32) {
        let x = fit_rect(ow, oh, 320, 200, ratio, integer, zoom);
        (x.x(), x.y(), x.width(), x.height())
    }

    /// the fit as it was before the widescreen/zoom options (4:3 or square)
    fn old(ow: u32, oh: u32, w: u32, h: u32, aspect: bool, integer: bool) -> (i32, i32, u32, u32) {
        let (aw, ah) = if aspect { (4.0 * h as f64 / 3.0 * (w as f64 / h as f64) / (w as f64 / h as f64), h as f64) } else { (w as f64, h as f64) };
        let (dw, dh) = if aspect { (w as f64, w as f64 * 3.0 / 4.0) } else { (aw, ah) };
        let mut s = (ow as f64 / dw).min(oh as f64 / dh);
        if integer {
            let sv = ((s * dh) / h as f64).floor().max(1.0);
            s = sv * h as f64 / dh;
            if s * dw > ow as f64 {
                s = (ow as f64 / dw).min(oh as f64 / dh);
            }
        }
        let rw = (dw * s).round() as u32;
        let rh = (dh * s).round() as u32;
        (((ow - rw.min(ow)) / 2) as i32, ((oh - rh.min(oh)) / 2) as i32, rw, rh)
    }

    #[test]
    fn defaults_unchanged() {
        // 4:3 CRT and square pixels exactly as before the new modes
        for ow in (320..=3840).step_by(37) {
            for oh in (200..=2160).step_by(29) {
                for integer in [false, true] {
                    assert_eq!(r(ow, oh, 4.0 / 3.0, integer, "off"), old(ow, oh, 320, 200, true, integer), "4:3 {ow}x{oh} {integer}");
                    assert_eq!(r(ow, oh, 1.6, integer, "off"), old(ow, oh, 320, 200, false, integer), "square {ow}x{oh} {integer}");
                }
            }
        }
        assert_eq!(r(1920, 1080, 4.0 / 3.0, false, "off"), (240, 0, 1440, 1080));
    }

    #[test]
    fn widescreen_and_zoom() {
        assert_eq!(r(1920, 1080, 16.0 / 9.0, false, "off"), (0, 0, 1920, 1080));
        assert_eq!(r(1920, 1200, 16.0 / 10.0, false, "off"), (0, 0, 1920, 1200));
        assert_eq!(r(2560, 1080, 64.0 / 27.0, false, "off"), (0, 0, 2560, 1080));
        // fill: covers the window, centred crop
        assert_eq!(r(1920, 1080, 4.0 / 3.0, false, "fill"), (0, -180, 1920, 1440));
        // fixed zoom around the centre
        assert_eq!(r(1920, 1080, 4.0 / 3.0, false, "2"), (-480, -540, 2880, 2160));
    }
}
