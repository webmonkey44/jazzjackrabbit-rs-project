//! `jazz --setup`: replacement for the original SETUP.EXE.
//!
//! The look is a cell-for-cell copy of the original Epic MegaGames setup
//! (attributes taken from its text memory): a ▒ backdrop in 0x17, grey title
//! and status bars (0x70), menu boxes framed in 0x1B with a 0x1E title, items
//! in 0x1F, the selection bar in 0x70, and the grey help panel with
//! half-block edges (0x7F / 0x78). It runs in an SDL window (through the
//! emulated VGA text mode, same 9x16 font) or in a terminal.

use crate::config::Config;
use std::path::PathBuf;

pub const W: usize = 80;
pub const H: usize = 25;

#[derive(Clone)]
pub struct Screen {
    pub cells: Vec<(u8, u8)>, // (cp437 char, attribute)
}

impl Screen {
    pub fn new() -> Self {
        Screen { cells: vec![(b' ', 0x07); W * H] }
    }
    pub fn put(&mut self, x: usize, y: usize, ch: u8, at: u8) {
        if x < W && y < H {
            self.cells[y * W + x] = (ch, at);
        }
    }
    pub fn text(&mut self, x: usize, y: usize, s: &str, at: u8) {
        for (i, c) in s.chars().enumerate() {
            self.put(x + i, y, to_cp437(c), at);
        }
    }
    fn backdrop(&mut self, version: &str) {
        for y in 1..H - 1 {
            for x in 0..W {
                self.put(x, y, 0xB1, 0x17);
            }
        }
        for x in 0..W {
            self.put(x, 0, b' ', 0x70);
            self.put(x, H - 1, b' ', 0x70);
        }
        self.text(1, 0, "Jazz Jackrabbit", 0x70);
        self.text(W - 1 - version.len(), 0, version, 0x70);
        let c = "Copyright 1994 Epic MegaGames";
        self.text((W - c.len()) / 2, H - 1, c, 0x70);
    }
    /// Menu box (single-line frame, title in the top border).
    fn menu(&mut self, x: usize, y: usize, w: usize, title: &str, items: &[String], sel: usize, sep_before: Option<usize>) -> usize {
        let rows = items.len() + sep_before.is_some() as usize;
        self.put(x, y, 0xDA, 0x1B);
        for i in 1..w - 1 {
            self.put(x + i, y, 0xC4, 0x1B);
        }
        self.put(x + w - 1, y, 0xBF, 0x1B);
        let t = format!(" {} ", title);
        self.text(x + (w - t.len()) / 2, y, &t, 0x1E);
        let mut r = y + 1;
        for (i, it) in items.iter().enumerate() {
            if Some(i) == sep_before {
                self.put(x, r, 0xC3, 0x1B);
                for k in 1..w - 1 {
                    self.put(x + k, r, 0xC4, 0x1B);
                }
                self.put(x + w - 1, r, 0xB4, 0x1B);
                r += 1;
            }
            self.put(x, r, 0xB3, 0x1B);
            self.put(x + w - 1, r, 0xB3, 0x1B);
            let at = if i == sel { 0x70 } else { 0x1F };
            let mut s = format!(" {}", it);
            s.truncate(w - 2);
            while s.chars().count() < w - 2 {
                s.push(' ');
            }
            self.text(x + 1, r, &s, at);
            r += 1;
        }
        self.put(x, r, 0xC0, 0x1B);
        for i in 1..w - 1 {
            self.put(x + i, r, 0xC4, 0x1B);
        }
        self.put(x + w - 1, r, 0xD9, 0x1B);
        let _ = rows;
        r
    }
    /// Grey help panel on the right (cols 36..77, rows 2..22).
    fn panel(&mut self, title: &str, body: &str) {
        let (x0, x1, y0, y1) = (36, 77, 2, 22);
        self.put(x0, y0, 0xDB, 0x7F);
        for x in x0 + 1..x1 {
            self.put(x, y0, 0xDF, 0x7F);
        }
        self.put(x1, y0, 0xDB, 0x78);
        for y in y0 + 1..y1 {
            self.put(x0, y, 0xDB, 0x7F);
            for x in x0 + 1..x1 {
                self.put(x, y, b' ', 0x70);
            }
            self.put(x1, y, 0xDB, 0x78);
        }
        self.put(x0, y1, 0xDB, 0x7F);
        for x in x0 + 1..=x1 {
            self.put(x, y1, 0xDC, 0x78);
        }
        self.text(x0 + 2, y0 + 1, title, 0x70);
        self.text(x0 + 2, y0 + 2, &"-".repeat(title.chars().count()), 0x70);
        let mut y = y0 + 4;
        for para in body.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                if line.chars().count() + word.chars().count() + 1 > (x1 - x0 - 4) {
                    self.text(x0 + 2, y, &line, 0x70);
                    y += 1;
                    line.clear();
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            if y < y1 {
                self.text(x0 + 2, y, &line, 0x70);
            }
            y += 1;
        }
    }
}

pub fn to_cp437(c: char) -> u8 {
    if (c as u32) < 0x80 {
        return c as u8;
    }
    (0..=255u8).find(|&b| crate::font::cp437_to_unicode(b) == c).unwrap_or(b'?')
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Home,
    End,
    PgUp,
    PgDn,
    Char(char),
}

/// Something that can show a screen and deliver keys.
pub trait Display {
    fn show(&mut self, s: &Screen);
    fn key(&mut self) -> Option<Key>;
    fn controllers(&mut self) -> Vec<String> {
        Vec::new()
    }
}

struct Opt {
    name: &'static str,
    help: &'static str,
    choices: Vec<(String, String)>, // (value, label)
}

fn opt(name: &'static str, help: &'static str, ch: &[(&str, &str)]) -> Opt {
    Opt { name, help, choices: ch.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() }
}

pub const CARDS: &[(&str, &str, &str)] = &[
    ("none", "No Sound Card", "Silence. Music and sound effects are off."),
    ("speaker", "PC Speaker", "Sound effects through the tiny little speaker built into the PC, as with the original 'No Sound Card' choice (MASI PC speaker driver, emulated 8254 + port 61h)."),
    ("gus", "Gravis Ultrasound  (Stereo)", "Advanced Gravis Ultrasound with its GF1 wavetable chip: hardware mixing of up to 32 voices with interpolation. The cleanest sound Jazz ever had: samples live in the card's own memory and play at 38.6 kHz with interpolation."),
    ("pas", "Pro Audio Spectrum (Stereo)", "Media Vision PAS / PAS16. (Emulation: planned - falls back to SB16.)"),
    ("sb", "Sound Blaster      (Mono)", "Creative Labs Sound Blaster 1.x/2.0 (DSP 2.01): 8-bit mono, software mixed by the MASI driver."),
    ("sb16", "Sound Blaster 16   (Stereo)", "Creative Labs Sound Blaster 16 / AWE (DSP 4.05): high-quality stereo music and sound effects."),
    ("sbclone", "Sound Blaster Clone(Stereo)", "A Sound Blaster compatible card treated as a basic 8-bit Sound Blaster."),
    ("sbpro", "Sound Blaster Pro  (Stereo)", "Creative Labs Sound Blaster Pro (DSP 3.02): 8-bit stereo."),
];

fn video_opts() -> Vec<Opt> {
    vec![
        opt("Output", "Where the picture goes. Window and fullscreen use SDL. Desktop fullscreen keeps the desktop resolution (no mode switch). Terminal draws with text characters. Framebuffer runs without X or Wayland (SDL KMS/DRM, or raw /dev/fb0).", &[("window", "Window"), ("fullscreen", "Fullscreen (exclusive)"), ("desktop", "Fullscreen (desktop/borderless)"), ("terminal", "Terminal (ANSI text art)"), ("framebuffer", "Framebuffer (no X/Wayland)")]),
        opt("Renderer", "SDL render backend. Software needs no GPU or OpenGL at all. Auto picks the best available.", &[("auto", "Automatic"), ("software", "Software (no GPU)"), ("opengl", "OpenGL"), ("opengles2", "OpenGL ES 2"), ("vulkan", "Vulkan"), ("direct3d11", "Direct3D 11"), ("direct3d12", "Direct3D 12"), ("metal", "Metal")]),
        opt("Window Scale", "Initial window width as a multiple of 320 (the height follows the aspect).", &[("1", "1x"), ("2", "2x"), ("3", "3x"), ("4", "4x"), ("5", "5x"), ("6", "6x"), ("8", "8x"), ("0", "Fit screen")]),
        opt("Scale Type", "Nearest keeps pixels crisp, Linear smooths them, Integer only uses whole multiples (no uneven pixels, may letterbox).", &[("nearest", "Nearest neighbour"), ("linear", "Linear filtered"), ("integer", "Integer multiples only")]),
        opt("Aspect", "The game was drawn for 4:3 CRTs, where 320x200 pixels are taller than wide: 4:3 is the correct look. Square pixels show the raw image. The widescreen choices stretch the picture to fill a wide monitor (optional; the game still draws its own 320x200 view). Fit window follows the window's own shape as you resize it: with the Expanded widescreen view the extra level columns grow to fill the whole window (up to 21:9; menus keep 4:3), with Stretch the picture is stretched to fill it.", &[("4:3", "4:3 CRT (correct)"), ("square", "Square pixels"), ("16:9", "16:9 wide"), ("16:10", "16:10 wide"), ("21:9", "21:9 ultrawide"), ("window", "Fit window (dynamic)")]),
        opt("Widescreen View", "With a widescreen aspect: Stretch widens the game's own 320x200 picture. Expanded shows more of the level instead: a separate renderer draws extra level columns (scenery and the sprites the game lists) at both sides of the untouched original picture, in the original pixel shape. With Expanded alone the game logic is the original: enemies only wake near its own 320-pixel view, so some in the extra columns appear late or stand still. Menus and bonus stages keep side bars. Expanded + active also makes the game wake and keep enemies in the extra columns, so everything you see there moves (this changes gameplay a little: more enemies are active at once).", &[("stretch", "Stretch (original view)"), ("expanded", "Expanded (see more)"), ("active", "Expanded + active area")]),
        opt("Viewport Zoom", "Zoom into the picture. Fill covers the whole window and crops what doesn't fit (no black bars). The fixed zooms crop around the centre; the status bar may be cut off. Off shows the whole, accurate picture.", &[("off", "Off"), ("fill", "Fill (crop)"), ("1.25", "1.25x"), ("1.5", "1.5x"), ("2", "2x")]),
        opt("See-through", "Optional exploration aid: the walls and foreground you can walk behind (often fake walls hiding secrets) are drawn half see-through over what is behind them. When Behind: only while Jazz is behind them. Always: the walls themselves are always half see-through (passages behind fake walls show), and every sprite behind them shows, so hidden items and enemies too. Off draws them solid, as the original.", &[("off", "Off (original)"), ("behind", "When behind"), ("always", "Always")]),
        opt("Vertical Sync", "Off (default): every 70 Hz frame is shown at its own time, as in DOSBox - smoothest scrolling, may tear. On: no tearing, but scrolling judders on 60 Hz monitors.", &[("on", "On"), ("off", "Off")]),
        opt("Scanlines", "Darken every other line for a CRT feel.", &[("off", "Off"), ("light", "Light"), ("heavy", "Heavy")]),
        opt("Terminal Colours", "Colour depth used in Terminal output.", &[("truecolor", "24-bit truecolour"), ("256", "256 colours"), ("16", "16 colours"), ("ascii", "Plain ASCII")]),
        opt("Frame Rate", "Original shows the game's own 70 Hz VGA frames. Smooth draws in-between pictures during levels: the scrolling and the sprites move at your monitor's refresh rate (vsync), or at a fixed rate you pick. The game itself runs exactly as always (same speed, same timing); the picture is one game frame (about 1/35 s) behind, and menus, cut scenes and bonus stages show the original frames.", &[("original", "Original (70 Hz)"), ("smooth", "Smooth (monitor refresh)"), ("60", "Smooth 60 Hz"), ("75", "Smooth 75 Hz"), ("120", "Smooth 120 Hz"), ("144", "Smooth 144 Hz"), ("165", "Smooth 165 Hz"), ("240", "Smooth 240 Hz")]),
        opt("Color Filter", "Changes the colours on the way to the screen (the game is unchanged). Protanopia, deuteranopia and tritanopia are colour-blind assists: colours that look alike with that kind of colour blindness are shifted apart. Grayscale shows shades of grey; Black & White shows only pure black and white.", &[("off", "Off"), ("protanopia", "Protanopia assist (red-blind)"), ("deuteranopia", "Deuteranopia assist (green-blind)"), ("tritanopia", "Tritanopia assist (blue-blind)"), ("grayscale", "Grayscale"), ("bw", "Black & White")]),
        opt("Preload Game Files", "On reads all of the game's files into memory when the program starts (in the background, about 20 MB), so starting a level reads nothing from disk: no hitch from slow disks, virus scanners or synced folders. Off reads each file when the game asks for it.", &[("on", "On (recommended)"), ("off", "Off")]),
        opt("Show Coordinates", "Shows a faint label in the corner of the level view: the level file (L1.004 = LEVEL1.004) and the player's X and Y in level pixels. Handy for screenshots of bugs, so the spot can be found again. Drawn on the way to the screen only.", &[("off", "Off"), ("on", "On")]),
    ]
}

fn sound_opts() -> Vec<Opt> {
    vec![
        opt("Output Rate", "Sample rate of your real sound device.", &[("44100", "44100 Hz"), ("48000", "48000 Hz"), ("22050", "22050 Hz")]),
        opt("Volume", "Master volume.", &[("100", "100%"), ("75", "75%"), ("50", "50%"), ("25", "25%")]),
        opt("Card Filter", "Analogue output filter. Off is the ideal digital sound. Card adds the low-pass the real card's output stage had. Muffled is a cheap clone with a heavy filter.", &[("off", "Off (ideal)"), ("card", "Card output filter"), ("muffled", "Muffled clone")]),
        opt("Hiss", "Analogue noise floor of 1990s sound cards.", &[("0", "None"), ("15", "Faint"), ("35", "Noticeable"), ("70", "Noisy ISA card")]),
        opt("Mains Hum", "Ground-loop hum leaking into the audio.", &[("0", "None"), ("50", "50 Hz"), ("60", "60 Hz")]),
        opt("Speakers", "Speaker colouration.", &[("off", "Ideal (headphones)"), ("desktop", "Beige desktop speakers"), ("tiny", "Tiny monitor speakers")]),
        opt("8-bit DAC", "Truncate output to 8 bits like early cards.", &[("off", "Off"), ("on", "On")]),
        opt("Resampling", "Linear is clean. Nearest adds the aliasing of cheap DACs.", &[("linear", "Linear"), ("nearest", "Nearest (aliased)")]),
    ]
}

fn input_opts(pads: &[String]) -> Vec<Opt> {
    let mut dev = vec![("auto".to_string(), "Automatic (any controller, hot-plug)".to_string()), ("keyboard".to_string(), "Keyboard only".to_string())];
    for p in pads {
        dev.push((p.clone(), format!("Controller: {}", p)));
    }
    let slots: &[(&str, &str)] = &[("4", "Game key 1 (jump)"), ("5", "Game key 2 (fire)"), ("6", "Game key 3"), ("7", "Game key 4"), ("0", "Left"), ("1", "Right"), ("2", "Up"), ("3", "Down")];
    let mut v = vec![Opt { name: "Input Device", help: "Automatic uses whichever controller is connected (dynamic). Pick one to use only that controller.", choices: dev }];
    v.push(opt("Controller Mode", "Keys: buttons press the keys set in the game's own Change Keys menu. Joystick: the pad acts as a PC gameport joystick.", &[("keys", "Map to game keys"), ("joystick", "Emulated PC joystick")]));
    v.push(opt("Stick Deadzone", "How far the stick must move before it counts.", &[("6000", "Small"), ("12000", "Medium"), ("20000", "Large")]));
    for (i, b) in ["Button A", "Button B", "Button X", "Button Y", "Left Bumper", "Right Bumper", "Left Trigger", "Right Trigger"].iter().enumerate() {
        let name: &'static str = Box::leak(b.to_string().into_boxed_str());
        let _ = i;
        v.push(Opt { name, help: "Which game key this button presses.", choices: slots.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() });
    }
    v.push(opt(
        "Keyboard Key 4",
        "The keyboard key for game key 4 (the dodge with Projectile Combat). The game's own Change Keys menu only sets the other keys, so it is set here. Game's own: what CONFIG.000 holds (Right Shift unless changed). Avoid a key already used for another game key.",
        &[
            ("0", "Game's own (Right Shift)"),
            ("54", "Right Shift"),
            ("42", "Left Shift"),
            ("29", "Ctrl"),
            ("56", "Alt"),
            ("57", "Space"),
            ("15", "Tab"),
            ("28", "Enter"),
            ("44", "Z"),
            ("45", "X"),
            ("46", "C"),
            ("47", "V"),
            ("30", "A"),
            ("31", "S"),
            ("32", "D"),
            ("16", "Q"),
            ("17", "W"),
            ("18", "E"),
        ],
    ));
    v
}

/// The worlds and levels "Start At" offers: every LEVELl.0ww in the game
/// folder (not the guardian worlds, which the episodes lead to), named
/// from PLANET.0ww (a length byte at 2, the name from 3)
fn start_choices(game: &PathBuf) -> Vec<(String, String)> {
    let mut v = vec![("off".to_string(), "Off (title menu)".to_string())];
    let mut found: Vec<(u32, u32)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(game) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_uppercase();
            if let Some(rest) = n.strip_prefix("LEVEL") {
                if let Some((l, w)) = rest.split_once(".0") {
                    if let (Ok(l), Ok(w)) = (l.parse::<u32>(), w.parse::<u32>()) {
                        if l < 10 && w < 64 {
                            found.push((w, l));
                        }
                    }
                }
            }
        }
    }
    found.sort();
    for (w, l) in found {
        let name = std::fs::read(game.join(format!("PLANET.{w:03}")))
            .ok()
            .and_then(|b| {
                let n = *b.get(2)? as usize;
                b.get(3..3 + n).map(|s| String::from_utf8_lossy(s).trim().to_string())
            })
            .unwrap_or_else(|| format!("World {w}"));
        if name.eq_ignore_ascii_case("GUARDIAN") {
            continue;
        }
        let ep = match w {
            0..=17 => format!("Ep {}", w / 3 + 1),
            30..=38 => format!("Ep {}", ["A", "B", "C"][(w as usize - 30) / 3]),
            50..=52 => "Holiday".to_string(),
            _ => "Extra".to_string(),
        };
        let mut name = name.to_lowercase();
        if let Some(c) = name.get(0..1) {
            name = c.to_uppercase() + &name[1..];
        }
        v.push((format!("{w} {l}"), format!("{ep}: {name} {}", l + 1)));
    }
    v
}

fn gameplay_opts(game: &PathBuf) -> Vec<Opt> {
    let mut v = Vec::new();
    v.push(Opt { name: "Start At", help: "Optional: New Game (after you pick the difficulty) starts straight at this world and level, and carries on from there as normal. It uses the game's own developer start (LAMEPLAY), which also skips the intro. Off: the title menu's New Game starts at the episode you choose, as the original.", choices: start_choices(game) });
    v.push(opt("Unlimited Lives", "Optional: losing a life does not take one off. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Unlimited Ammo", "Optional: the guns never run out: the toaster, RF missiles, bouncers and TNT stay full (as the gunhed cheat fills them, kept full), and a level's extra gun once you have it. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Jump Height", "Optional: how high Jazz jumps, as a percentage of the original. Very high jumps can carry Jazz past places the levels expect you to stop at.", &[("100", "100% (original)"), ("25", "25%"), ("50", "50%"), ("75", "75%"), ("90", "90%"), ("110", "110%"), ("125", "125%"), ("150", "150%"), ("175", "175%"), ("200", "200%"), ("250", "250%"), ("300", "300%")]));
    v.push(opt("Level Mode", "Optional: Flying gives Jazz the airboard in every level (it comes back whenever it is lost). Underwater makes Jazz swim everywhere, with the water's slow movement and swimming jumps; in levels that have water, the water also rises over the whole level. Normal plays every level as the original.", &[("normal", "Normal (original)"), ("flying", "Everything flying"), ("underwater", "Everything underwater")]));
    v.push(opt("Projectile Combat", "Optional alternate gameplay: your shots knock enemy shots out of the air (both are destroyed), and game key 4 (Right Shift unless you changed it: Input Options sets the keyboard key, or a controller button) is a dodge: a quick dash the way Jazz faces, briefly safe from hits. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Special Moves", "Optional, for fun: the Jazz Jackrabbit 2 special moves, with Jazz 2's measured speeds. Jazz: helicopter ears (Jump while falling) and the uppercut (Down + Jump). Spaz: double jump (Jump again in the air) and the sidekick (Down + Jump). Lori: helicopter ears and her flying kick (Down + Jump). Uppercut and kicks destroy enemies they touch. Off plays the original game exactly.", &[("off", "Off (original)"), ("jazz", "Jazz"), ("spaz", "Spaz"), ("lori", "Lori")]));
    v.push(opt("Keep Ammo On Death", "Optional: when you lose a life, keep your guns' ammunition and the gun you had. Off plays the original game exactly (a lost life empties every gun but the blaster).", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Cheat Entry", "How the in-level cheat prompt (press P during a level) works. Menu: a list of the cheat codes to pick with the arrow keys and Enter (Esc cancels). Box: type the code into a box you can see (Backspace deletes, Enter uses it). Original: as the 1994 game, nothing shown: press Backspace, then type the code blind.", &[("menu", "Menu of the cheats"), ("box", "Type into a visible box"), ("original", "Original (typed blind)")]));
    v.push(opt("Fix Original Bugs", "Optional: fixes for bugs in the original game. TNT killing a boss no longer leaves it dying for half an hour (the level now ends as with a gun). Dreempipes 2: the drain in the hidden bottom pipe can no longer be entered from below, which left the level impossible to finish. Orbitus: the springs over the pit get a solid floor, as in the Orbitus 2 patch. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Health Regeneration", "Optional: lost energy slowly comes back while you avoid being hit. Slow: after 6 seconds without a hit, a point a second (one hit's worth in 8 seconds). Fast: after 3 seconds, three points a second. Off plays the original game exactly.", &[("off", "Off (original)"), ("slow", "Slow"), ("fast", "Fast")]));
    v.push(opt("Kill Heal", "Optional: every enemy you defeat, and every enemy shot you knock out of the air (with Projectile Combat on), has a 1 in 4 chance to give back one hit's worth of energy. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v.push(opt("Lagunicus Light", "Optional: Lagunicus keeps its colours below the water instead of fading to black the deeper you go. Off plays the original game exactly.", &[("off", "Off (original)"), ("on", "On")]));
    v
}

fn get(c: &Config, sect: &str, i: usize) -> String {
    match (sect, i) {
        ("video", 0) => c.output.clone(),
        ("video", 1) => c.renderer.clone(),
        ("video", 2) => c.scale.to_string(),
        ("video", 3) => c.scale_type.clone(),
        ("video", 4) => c.aspect.clone(),
        ("video", 5) => c.wide_view.clone(),
        ("video", 6) => c.zoom.clone(),
        ("video", 7) => c.see_through.clone(),
        ("video", 8) => if c.vsync { "on".into() } else { "off".into() },
        ("video", 9) => c.scanlines.clone(),
        ("video", 10) => c.term_colors.clone(),
        ("video", 11) => c.frame_rate.clone(),
        ("video", 12) => c.color_filter.clone(),
        ("video", 13) => if c.preload { "on".into() } else { "off".into() },
        ("video", 14) => if c.show_coords { "on".into() } else { "off".into() },
        ("sound", 0) => c.out_rate.to_string(),
        ("sound", 1) => c.volume.to_string(),
        ("sound", 2) => c.fx_lowpass.clone(),
        ("sound", 3) => c.fx_hiss.to_string(),
        ("sound", 4) => c.fx_hum.to_string(),
        ("sound", 5) => c.fx_speaker.clone(),
        ("sound", 6) => if c.fx_crush { "on".into() } else { "off".into() },
        ("sound", 7) => c.fx_resample.clone(),
        ("input", 0) => c.input_device.clone(),
        ("input", 1) => c.pad_mode.clone(),
        ("input", 2) => c.deadzone.to_string(),
        ("input", 11) => c.game_key4.to_string(),
        ("gameplay", 0) => c.start_at.clone(),
        ("gameplay", 1) => if c.unlimited_lives { "on".into() } else { "off".into() },
        ("gameplay", 2) => if c.unlimited_ammo { "on".into() } else { "off".into() },
        ("gameplay", 3) => c.jump_height.to_string(),
        ("gameplay", 4) => c.level_mode.clone(),
        ("gameplay", 5) => if c.projectile_combat { "on".into() } else { "off".into() },
        ("gameplay", 6) => c.special_moves.clone(),
        ("gameplay", 7) => if c.keep_ammo { "on".into() } else { "off".into() },
        ("gameplay", 8) => c.cheat_entry.clone(),
        ("gameplay", 9) => if c.fix_bugs { "on".into() } else { "off".into() },
        ("gameplay", 10) => c.health_regen.clone(),
        ("gameplay", 11) => if c.kill_heal { "on".into() } else { "off".into() },
        ("gameplay", 12) => if c.lagunicus_light { "on".into() } else { "off".into() },
        ("input", n) => c.pad_map[n - 3].to_string(),
        _ => String::new(),
    }
}

fn set(c: &mut Config, sect: &str, i: usize, v: &str) {
    match (sect, i) {
        ("video", 0) => c.output = v.into(),
        ("video", 1) => c.renderer = v.into(),
        ("video", 2) => c.scale = v.parse().unwrap_or(3),
        ("video", 3) => c.scale_type = v.into(),
        ("video", 4) => c.aspect = Config::norm_aspect(v),
        ("video", 5) => c.wide_view = Config::norm_wide(v),
        ("video", 6) => c.zoom = Config::norm_zoom(v),
        ("video", 7) => c.see_through = Config::norm_see(v),
        ("video", 8) => c.vsync = v == "on",
        ("video", 9) => c.scanlines = v.into(),
        ("video", 10) => c.term_colors = v.into(),
        ("video", 11) => c.frame_rate = Config::norm_rate(v),
        ("video", 12) => c.color_filter = crate::filter::norm(v),
        ("video", 13) => c.preload = v == "on",
        ("video", 14) => c.show_coords = v == "on",
        ("sound", 0) => c.out_rate = v.parse().unwrap_or(44100),
        ("sound", 1) => c.volume = v.parse().unwrap_or(100),
        ("sound", 2) => c.fx_lowpass = v.into(),
        ("sound", 3) => c.fx_hiss = v.parse().unwrap_or(0),
        ("sound", 4) => c.fx_hum = v.parse().unwrap_or(0),
        ("sound", 5) => c.fx_speaker = v.into(),
        ("sound", 6) => c.fx_crush = v == "on",
        ("sound", 7) => c.fx_resample = v.into(),
        ("input", 0) => c.input_device = v.into(),
        ("input", 1) => c.pad_mode = v.into(),
        ("input", 2) => c.deadzone = v.parse().unwrap_or(12000),
        ("input", 11) => c.game_key4 = v.parse().unwrap_or(0),
        ("gameplay", 0) => c.start_at = Config::norm_start(v),
        ("gameplay", 1) => c.unlimited_lives = v == "on",
        ("gameplay", 2) => c.unlimited_ammo = v == "on",
        ("gameplay", 3) => c.jump_height = Config::norm_jump(v),
        ("gameplay", 4) => c.level_mode = Config::norm_level_mode(v),
        ("gameplay", 5) => c.projectile_combat = v == "on",
        ("gameplay", 6) => c.special_moves = Config::norm_moves(v),
        ("gameplay", 7) => c.keep_ammo = v == "on",
        ("gameplay", 8) => c.cheat_entry = Config::norm_cheat(v),
        ("gameplay", 9) => c.fix_bugs = v == "on",
        ("gameplay", 10) => c.health_regen = Config::norm_regen(v),
        ("gameplay", 11) => c.kill_heal = v == "on",
        ("gameplay", 12) => c.lagunicus_light = v == "on",
        ("input", n) => c.pad_map[n - 3] = v.parse().unwrap_or(4),
        _ => {}
    }
}

pub struct Mod {
    pub id: String,
    pub name: String,
    pub desc: String,
}

pub fn scan_mods(dir: &std::path::Path) -> Vec<Mod> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut ents: Vec<_> = rd.flatten().filter(|e| e.path().is_dir()).collect();
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let id = e.file_name().to_string_lossy().to_string();
            let (mut name, mut desc) = (id.clone(), String::from("(no mod.cfg)"));
            if let Ok(t) = std::fs::read_to_string(e.path().join("mod.cfg")) {
                for l in t.lines() {
                    if let Some((k, val)) = l.split_once('=') {
                        match k.trim() {
                            "name" => name = val.trim().into(),
                            "description" => desc = val.trim().into(),
                            _ => {}
                        }
                    }
                }
            }
            v.push(Mod { id, name, desc });
        }
    }
    v
}

pub enum Outcome {
    Saved,
    SavedLaunch,
    Quit,
}

/// Run the setup UI. Returns what the user chose.
pub fn run(d: &mut dyn Display, cfg: &mut Config, game: &PathBuf, save: &PathBuf, mods_dir: &PathBuf) -> Outcome {
    let version = "SDL Edition";
    let main_items: Vec<String> = ["Select Sound Card", "Sound Options", "Video Options", "Input Options", "Gameplay Options", "Mods", "Instructions", "Save and Play", "Exit and Save", "Exit without Saving"].iter().map(|s| s.to_string()).collect();
    let main_help = [
        ("Select Sound Card", "Choose which sound card to emulate. The game's own MASI drivers run against the emulated hardware exactly as in 1994."),
        ("Sound Options", "Output rate and volume, plus optional 'period' effects: card filters, hiss, mains hum, speaker colouring and 8-bit DACs."),
        ("Video Options", "Window or fullscreen, renderer (software to Vulkan), scaling, aspect ratio (4:3, square, widescreen), viewport zoom, scanlines, and the terminal / framebuffer modes."),
        ("Input Options", "Keyboard and controller selection (automatic or a specific one), stick deadzone, which game key each button presses, and the keyboard key for game key 4."),
        ("Gameplay Options", "Optional changes to the game, all off by default (the original): start at any world and level, unlimited lives or ammo, jump height, everything flying or underwater, projectile combat with a dodge, the Jazz 2 special moves, keeping ammo on death, and fixes for original bugs."),
        ("Mods", "Turn installed mods on or off. Mods live in the 'mods' folder; each may replace game files and/or add scripts."),
        ("Instructions", "How this setup works."),
        ("Save and Play", "Save the settings and start Jazz Jackrabbit."),
        ("Exit and Save", "Save the settings and quit."),
        ("Exit without Saving", "Quit and keep the previous settings."),
    ];
    let mut sel = 0usize;
    let mut sc;
    loop {
        sc = Screen::new();
        sc.backdrop(version);
        sc.menu(2, 6, 26, "Jazz Jackrabbit Setup", &main_items, sel, Some(7));
        sc.panel(main_help[sel].0, main_help[sel].1);
        d.show(&sc);
        match wait(d) {
            Key::Up => sel = (sel + main_items.len() - 1) % main_items.len(),
            Key::Down => sel = (sel + 1) % main_items.len(),
            Key::Home => sel = 0,
            Key::End => sel = main_items.len() - 1,
            Key::Esc => {
                if yes_no(d, version, "Exit without saving?") {
                    return Outcome::Quit;
                }
            }
            Key::Enter => match sel {
                0 => card_menu(d, cfg, version),
                1 => options(d, cfg, version, "Sound Options", "sound", &sound_opts()),
                2 => options(d, cfg, version, "Video Options", "video", &video_opts()),
                3 => {
                    let pads = d.controllers();
                    options(d, cfg, version, "Input Options", "input", &input_opts(&pads))
                }
                4 => options(d, cfg, version, "Gameplay Options", "gameplay", &gameplay_opts(game)),
                5 => mods_menu(d, cfg, version, mods_dir),
                6 => instructions(d, version),
                7 | 8 => {
                    let ok = cfg.save(save).is_ok() && cfg.write_sound_setup(game, save).is_ok();
                    if !ok {
                        message(d, version, "Could not write the settings files!");
                        continue;
                    }
                    return if sel == 7 { Outcome::SavedLaunch } else { Outcome::Saved };
                }
                _ => return Outcome::Quit,
            },
            _ => {}
        }
    }
}

fn wait(d: &mut dyn Display) -> Key {
    loop {
        if let Some(k) = d.key() {
            return k;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn card_menu(d: &mut dyn Display, cfg: &mut Config, version: &str) {
    let mut items: Vec<String> = CARDS.iter().map(|c| c.1.to_string()).collect();
    items.push("Exit".into());
    let mut sel = CARDS.iter().position(|c| c.0 == cfg.card).unwrap_or(0);
    loop {
        let mut sc = Screen::new();
        sc.backdrop(version);
        sc.menu(2, 6, 32, "Select Your Sound Card", &items, sel, None);
        if sel < CARDS.len() {
            let mark = if CARDS[sel].0 == cfg.card { "  [current]" } else { "" };
            sc.panel(&format!("{}{}", CARDS[sel].1.split("  ").next().unwrap().trim(), mark), CARDS[sel].2);
        } else {
            sc.panel("Exit", "Go back to the main menu");
        }
        d.show(&sc);
        match wait(d) {
            Key::Up => sel = (sel + items.len() - 1) % items.len(),
            Key::Down => sel = (sel + 1) % items.len(),
            Key::Esc => return,
            Key::Enter => {
                if sel < CARDS.len() {
                    cfg.card = CARDS[sel].0.into();
                }
                return;
            }
            _ => {}
        }
    }
}

fn options(d: &mut dyn Display, cfg: &mut Config, version: &str, title: &str, sect: &str, opts: &[Opt]) {
    let mut sel = 0usize;
    loop {
        let mut items: Vec<String> = opts
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let v = get(cfg, sect, i);
                let label = o.choices.iter().find(|c| c.0 == v).map(|c| c.1.clone()).unwrap_or(v);
                format!("{:<15}{}", o.name, label)
            })
            .collect();
        items.push("Exit".into());
        let mut sc = Screen::new();
        sc.backdrop(version);
        let w = 34;
        sc.menu(1, 4, w, title, &items, sel, Some(opts.len()));
        if sel < opts.len() {
            let v = get(cfg, sect, sel);
            let label = opts[sel].choices.iter().find(|c| c.0 == v).map(|c| c.1.clone()).unwrap_or(v);
            sc.panel(opts[sel].name, &format!("{}\n\nCurrent: {}\n\nEnter: choose from a list.  Left/Right: cycle.", opts[sel].help, label));
        } else {
            sc.panel("Exit", "Go back to the main menu");
        }
        d.show(&sc);
        match wait(d) {
            Key::Up => sel = (sel + items.len() - 1) % items.len(),
            Key::Down => sel = (sel + 1) % items.len(),
            Key::Esc => return,
            k @ (Key::Left | Key::Right) if sel < opts.len() => {
                // quick cycle through the choices without opening the list
                let cur = get(cfg, sect, sel);
                let ch = &opts[sel].choices;
                let i = ch.iter().position(|c| c.0 == cur).unwrap_or(0);
                let j = if k == Key::Right { (i + 1) % ch.len() } else { (i + ch.len() - 1) % ch.len() };
                set(cfg, sect, sel, &ch[j].0);
            }
            Key::Enter => {
                if sel >= opts.len() {
                    return;
                }
                let o = &opts[sel];
                let cur = get(cfg, sect, sel);
                let labels: Vec<String> = o.choices.iter().map(|c| c.1.clone()).collect();
                let mut s2 = o.choices.iter().position(|c| c.0 == cur).unwrap_or(0);
                // long lists scroll: a window of ROWS around the choice
                const ROWS: usize = 16;
                let mut top = 0usize;
                loop {
                    let mut sc = Screen::new();
                    sc.backdrop(version);
                    let w = (labels.iter().map(|l| l.len()).max().unwrap_or(10).max(o.name.len() + 4) + 4).min(33);
                    if s2 < top {
                        top = s2;
                    } else if s2 >= top + ROWS {
                        top = s2 + 1 - ROWS;
                    }
                    let end = labels.len().min(top + ROWS);
                    let shown: Vec<String> = labels[top..end].to_vec();
                    sc.menu(2, 6, w, o.name, &shown, s2 - top, None);
                    if labels.len() > ROWS {
                        sc.text(3, 7 + shown.len(), &format!(" {}-{} of {} ", top + 1, end, labels.len()), 0x1E);
                    }
                    sc.panel(o.name, o.help);
                    d.show(&sc);
                    match wait(d) {
                        Key::Up => s2 = (s2 + labels.len() - 1) % labels.len(),
                        Key::Down => s2 = (s2 + 1) % labels.len(),
                        Key::PgUp => s2 = s2.saturating_sub(ROWS),
                        Key::PgDn => s2 = (s2 + ROWS).min(labels.len() - 1),
                        Key::Home => s2 = 0,
                        Key::End => s2 = labels.len() - 1,
                        Key::Esc => break,
                        Key::Enter => {
                            set(cfg, sect, sel, &o.choices[s2].0);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn mods_menu(d: &mut dyn Display, cfg: &mut Config, version: &str, dir: &PathBuf) {
    let mods = scan_mods(dir);
    let mut sel = 0usize;
    loop {
        let mut items: Vec<String> = mods.iter().map(|m| format!("[{}] {}", if cfg.mods_enabled.contains(&m.id) { 'X' } else { ' ' }, m.name)).collect();
        items.push("Exit".into());
        let mut sc = Screen::new();
        sc.backdrop(version);
        sc.menu(2, 6, 32, "Mods", &items, sel, Some(mods.len()));
        if sel < mods.len() {
            sc.panel(&mods[sel].name, &format!("{}\n\nPress Enter to turn this mod on or off.\nFolder: mods/{}", mods[sel].desc, mods[sel].id));
        } else if mods.is_empty() {
            sc.panel("No mods installed", &format!("Put mods in folders inside:\n{}\n\nEach mod folder may contain mod.cfg (name, description), a files/ folder that overrides game files, and script.rhai with game hooks.", dir.display()));
        } else {
            sc.panel("Exit", "Go back to the main menu");
        }
        d.show(&sc);
        match wait(d) {
            Key::Up => sel = (sel + items.len() - 1) % items.len(),
            Key::Down => sel = (sel + 1) % items.len(),
            Key::Esc => return,
            Key::Enter => {
                if sel >= mods.len() {
                    return;
                }
                let id = mods[sel].id.clone();
                if let Some(p) = cfg.mods_enabled.iter().position(|m| *m == id) {
                    cfg.mods_enabled.remove(p);
                } else {
                    cfg.mods_enabled.push(id);
                }
            }
            _ => {}
        }
    }
}

fn instructions(d: &mut dyn Display, version: &str) {
    let mut sc = Screen::new();
    sc.backdrop(version);
    sc.menu(2, 6, 26, "Instructions", &["Exit".to_string()], 0, None);
    sc.panel("How to use Setup", "Use the arrow keys to move the highlight bar and Enter to choose. Esc goes back.\n\nSettings are saved to jazz.cfg in your save folder. The original game folder is never modified.\n\nCommand-line options of `jazz` override these settings.");
    d.show(&sc);
    loop {
        match wait(d) {
            Key::Enter | Key::Esc => return,
            _ => {}
        }
    }
}

fn dialog(sc: &mut Screen, title: &str, items: &[String], sel: usize) {
    let w = title.len().max(items.iter().map(|i| i.len()).max().unwrap_or(0)) + 6;
    let x = (W - w) / 2;
    sc.menu(x, 4, w, title, items, sel, None);
}

fn yes_no(d: &mut dyn Display, version: &str, q: &str) -> bool {
    let items = vec!["Yes".to_string(), "No".to_string()];
    let mut sel = 0;
    loop {
        let mut sc = Screen::new();
        sc.backdrop(version);
        dialog(&mut sc, q, &items, sel);
        d.show(&sc);
        match wait(d) {
            Key::Up | Key::Down => sel ^= 1,
            Key::Esc => return false,
            Key::Enter => return sel == 0,
            _ => {}
        }
    }
}

fn message(d: &mut dyn Display, version: &str, m: &str) {
    let mut sc = Screen::new();
    sc.backdrop(version);
    dialog(&mut sc, m, &["Ok".to_string()], 0);
    d.show(&sc);
    let _ = wait(d);
}

/// Render a screen to a VGA-style frame (720x400, 9x16 font).
pub fn render(sc: &Screen, vga: &mut crate::vga::Vga) {
    for (i, (c, a)) in sc.cells.iter().enumerate() {
        vga.text[i * 2] = *c;
        vga.text[i * 2 + 1] = *a;
    }
    vga.crtc[0x0A] = 0x20; // cursor off
    vga.render();
}

/// Scripted display for tests/screenshots: feeds keys, writes the final
/// screen to a PNG, then exits.
pub struct Scripted {
    keys: Vec<Key>,
    pub out: PathBuf,
    vga: crate::vga::Vga,
    last: Option<Screen>,
}

impl Scripted {
    pub fn new(spec: &str, out: PathBuf) -> Self {
        let keys = spec
            .split(',')
            .filter_map(|k| match k.trim() {
                "up" => Some(Key::Up),
                "down" => Some(Key::Down),
                "left" => Some(Key::Left),
                "right" => Some(Key::Right),
                "enter" => Some(Key::Enter),
                "esc" => Some(Key::Esc),
                _ => None,
            })
            .rev()
            .collect();
        Scripted { keys, out, vga: crate::vga::Vga::new(), last: None }
    }
}

impl Display for Scripted {
    fn show(&mut self, s: &Screen) {
        self.last = Some(s.clone());
    }
    fn key(&mut self) -> Option<Key> {
        if let Some(k) = self.keys.pop() {
            return Some(k);
        }
        if let Some(s) = &self.last {
            render(s, &mut self.vga);
            let _ = std::fs::write(&self.out, crate::png::frame_png(&self.vga.front));
        }
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every choice of every option reads back as itself: the rows and the get/set indices line up
    /// (Cheat Entry and Fix Original Bugs once had each other's settings)
    #[test]
    fn options_round_trip() {
        let pads = vec!["pad".to_string()];
        let sections: Vec<(&str, Vec<Opt>)> = vec![
            ("video", video_opts()),
            ("sound", sound_opts()),
            ("input", input_opts(&pads)),
            ("gameplay", gameplay_opts(&PathBuf::from("/nonexistent"))),
        ];
        for (sect, opts) in sections {
            for (i, o) in opts.iter().enumerate() {
                for (v, _) in &o.choices {
                    let mut c = Config::default();
                    set(&mut c, sect, i, v);
                    assert_eq!(&get(&c, sect, i), v, "{sect} option {i} ({}) choice {v}", o.name);
                }
            }
        }
    }
}
