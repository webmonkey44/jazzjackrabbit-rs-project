//! Persistent settings (`jazz.cfg` in the save directory), written by the
//! setup utility and read at start-up. Plain `key = value` lines so it can
//! also be edited by hand. Command-line options override it.

use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    // --- video ---
    /// window | fullscreen (exclusive mode change) | desktop (borderless fullscreen)
    /// | terminal (ANSI text art) | framebuffer (no X/Wayland: SDL kmsdrm or /dev/fb0)
    pub output: String,
    /// auto | software | opengl | opengles2 | vulkan | direct3d | direct3d11 | direct3d12 | metal
    pub renderer: String,
    /// window size multiplier of the 320x200 image (1..8); 0 = fit screen
    pub scale: u32,
    /// nearest | linear | integer (nearest, whole multiples only)
    pub scale_type: String,
    /// display aspect of the 320x200 picture: 4:3 (a CRT, the default and
    /// the game's intended look) | square (raw pixels) | 16:9 | 16:10 | 21:9
    /// (optional widescreen stretch)
    pub aspect: String,
    /// optional viewport zoom on top of the fitted picture: off (default) |
    /// fill (cover the whole window, cropping the overflow) | 1.25 | 1.5 | 2
    /// (crops around the centre). The game itself still draws its 320x200
    /// view; this only changes how it is presented.
    pub zoom: String,
    /// widescreen view: stretch (default: the stock 320x200 picture,
    /// stretched) | expanded (with a widescreen aspect, a separate
    /// presentation-only renderer shows more of the level at the sides;
    /// the game's own renderer and logic are untouched) | active (expanded,
    /// and the game also spawns and keeps objects alive in the extra
    /// columns: a change of game logic, see port::game::ACTIVE_MARGIN)
    pub wide_view: String,
    /// optional see-through walk-behind walls: off (default) | behind
    /// (the player shows through) | always (every sprite does)
    pub see_through: String,
    pub vsync: bool,
    /// original (70 Hz VGA frames, default) | smooth (in-between pictures
    /// at the monitor's refresh, vsync) | a rate in Hz (in-between pictures
    /// at that rate). Presentation only: the game runs as always.
    pub frame_rate: String,
    /// off (default) | protanopia | deuteranopia | tritanopia (colour-blind
    /// assists) | grayscale | bw (hard black and white): src/filter.rs
    pub color_filter: String,
    /// read the game folder's files into memory at start-up, in the
    /// background (on, default): level starts read no files
    pub preload: bool,
    /// show_coords: a faint level / player position label in the level
    /// view's corner (off, default), to tell where a screenshot is from
    pub show_coords: bool,
    /// off | light | heavy (darkened alternate lines, a CRT nod)
    pub scanlines: String,
    /// terminal mode: truecolor | 256 | 16 | ascii
    pub term_colors: String,
    // --- sound ---
    /// none | speaker | sb | sbpro | sb16 | sbclone | gus | pas
    pub card: String,
    pub out_rate: u32,
    pub volume: u32, // 0..100
    // period "flaws"
    pub fx_lowpass: String,  // off | card | muffled
    pub fx_hiss: u32,        // 0..100
    pub fx_hum: u32,         // 0 | 50 | 60
    pub fx_speaker: String,  // off | desktop | tiny
    pub fx_crush: bool,      // 8-bit DAC truncation
    pub fx_resample: String, // linear | nearest (aliasing like cheap DACs)
    // --- input ---
    /// auto (first controller, hot-plug) | keyboard | <controller name>
    pub input_device: String,
    /// keys (map to the game's configured keys) | joystick (emulated PC gameport)
    pub pad_mode: String,
    pub deadzone: u32, // 0..32767
    /// game key slot (0-7: left,right,up,down,act1..act4) for A,B,X,Y,LB,RB,LT,RT
    pub pad_map: [u8; 8],
    /// keyboard scan code for game key 4 (the dodge with Projectile Combat);
    /// 0: the game's own (CONFIG.000, Right Shift by default). The game's
    /// Change Keys menu has no entry for it.
    pub game_key4: u8,
    /// optional Jazz 2 special moves: off (default, the original game) |
    /// jazz | spaz | lori
    pub special_moves: String,
    /// optional: keep the guns' ammunition when a life is lost (the
    /// original empties it: off, the default)
    pub keep_ammo: bool,
    /// optional: fixes for bugs of the original game (off, the default,
    /// plays it exactly; see port::game::FIX_BUGS for the list)
    pub fix_bugs: bool,
    /// optional: a lost life is not taken off (off, the default)
    pub unlimited_lives: bool,
    /// optional: the guns never run out (off, the default)
    pub unlimited_ammo: bool,
    /// optional: jump height in percent (100, the default: the original)
    pub jump_height: u32,
    /// optional: normal (default: as each level says) | flying (the
    /// airboard everywhere) | underwater (the player swims everywhere)
    pub level_mode: String,
    /// optional: player bullets shoot enemy bullets down, and game key 4
    /// dodges (off, the default)
    pub projectile_combat: bool,
    /// optional: "off" (default: the title menu's own new game) or "W L",
    /// the world and level New Game starts at (the game's LAMEPLAY start)
    pub start_at: String,
    /// the in-level cheat prompt (P): menu (default: pick a code from a
    /// list) | box (type into a visible box) | original (typed blind,
    /// after Backspace)
    pub cheat_entry: String,
    /// health regeneration: off (default) | slow | fast
    pub health_regen: String,
    /// kills and shot-down bullets may give energy back (off by default)
    pub kill_heal: bool,
    /// Lagunicus without its fade to dark below the water (off by default)
    pub lagunicus_light: bool,
    // --- mods ---
    pub mods_enabled: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            output: "window".into(),
            renderer: "auto".into(),
            scale: 3,
            scale_type: "nearest".into(),
            aspect: "4:3".into(),
            zoom: "off".into(),
            wide_view: "stretch".into(),
            see_through: "off".into(),
            vsync: false, // as DOSBox: each 70 Hz frame shown at its own time
            frame_rate: "original".into(),
            color_filter: "off".into(),
            preload: true,
            show_coords: false,
            scanlines: "off".into(),
            term_colors: "truecolor".into(),
            card: "sb16".into(),
            out_rate: 44100,
            volume: 100,
            fx_lowpass: "off".into(),
            fx_hiss: 0,
            fx_hum: 0,
            fx_speaker: "off".into(),
            fx_crush: false,
            fx_resample: "linear".into(),
            input_device: "auto".into(),
            pad_mode: "keys".into(),
            deadzone: 12000,
            game_key4: 0,
            pad_map: [4, 5, 6, 7, 6, 7, 4, 5],
            special_moves: "off".into(),
            keep_ammo: false,
            fix_bugs: false,
            unlimited_lives: false,
            unlimited_ammo: false,
            jump_height: 100,
            level_mode: "normal".into(),
            projectile_combat: false,
            start_at: "off".into(),
            cheat_entry: "menu".into(),
            health_regen: "off".into(),
            kill_heal: false,
            lagunicus_light: false,
            mods_enabled: Vec::new(),
        }
    }
}

fn b(v: &str) -> bool {
    matches!(v, "1" | "on" | "yes" | "true")
}

impl Config {
    /// Accepted aspect names (anything else is the default 4:3)
    pub fn norm_aspect(v: &str) -> String {
        match v {
            "square" | "16:9" | "16:10" | "21:9" | "window" => v.into(),
            _ => "4:3".into(),
        }
    }

    pub fn norm_see(v: &str) -> String {
        match v {
            "behind" | "always" => v.into(),
            _ => "off".into(),
        }
    }

    pub fn norm_moves(v: &str) -> String {
        match v {
            "jazz" | "spaz" | "lori" => v.into(),
            _ => "off".into(),
        }
    }

    pub fn norm_rate(v: &str) -> String {
        match v {
            "smooth" => v.into(),
            n if n.parse::<u32>().is_ok_and(|n| (30..=500).contains(&n)) => n.into(),
            _ => "original".into(),
        }
    }

    /// Smooth presentation: None (original frames), Some(None) at the
    /// monitor's refresh, Some(Some(hz)) at a fixed rate
    pub fn smooth_rate(&self) -> Option<Option<u32>> {
        match self.frame_rate.as_str() {
            "smooth" => Some(None),
            n => n.parse::<u32>().ok().map(Some),
        }
    }

    pub fn norm_wide(v: &str) -> String {
        match v {
            "expanded" | "active" => v.into(),
            _ => "stretch".into(),
        }
    }

    /// Width of the expanded widescreen picture, if that view is on
    pub fn wide_width(&self) -> Option<usize> {
        if self.wide_view != "stretch" { crate::wide::width_for(&self.aspect) } else { None }
    }

    /// Tiles added on each side of the game's active area (objects spawned
    /// and kept alive): with the "active" widescreen view, enough to cover
    /// the extra columns; otherwise 0 (the original)
    pub fn active_margin(&self) -> u16 {
        match (self.wide_view.as_str(), self.wide_width()) {
            ("active", Some(w)) => ((w - 320) / 2).div_ceil(32) as u16,
            _ => 0,
        }
    }

    pub fn norm_zoom(v: &str) -> String {
        match v {
            "fill" | "1.25" | "1.5" | "2" => v.into(),
            _ => "off".into(),
        }
    }

    /// Display width / height of a w x h picture
    pub fn display_ratio(&self, w: u32, h: u32) -> f64 {
        match self.aspect.as_str() {
            "square" => w as f64 / h as f64,
            "16:9" => 16.0 / 9.0,
            "16:10" => 16.0 / 10.0,
            "21:9" => 64.0 / 27.0,
            // the window's own shape: the picture keeps the 4:3-CRT pixel
            // shape (5:6) and the expanded view is as wide as the window
            // (frontend.rs window_width)
            "window" => w as f64 * 5.0 / 6.0 / h as f64,
            _ => 4.0 / 3.0,
        }
    }

    /// jump height percent, 25..300 (100 when unreadable)
    pub fn norm_jump(v: &str) -> u32 {
        v.trim().trim_end_matches('%').parse::<u32>().map(|p| p.clamp(25, 300)).unwrap_or(100)
    }

    /// health_regen: off | slow | fast (anything else: off)
    pub fn norm_regen(v: &str) -> String {
        match v.trim().to_ascii_lowercase().as_str() {
            "slow" => "slow".into(),
            "fast" => "fast".into(),
            _ => "off".into(),
        }
    }

    pub fn norm_cheat(v: &str) -> String {
        match v {
            "box" | "type" | "typed" => "box",
            "original" | "off" => "original",
            _ => "menu",
        }
        .into()
    }

    pub fn norm_level_mode(v: &str) -> String {
        match v {
            "flying" | "fly" | "airboard" => "flying",
            "underwater" | "water" => "underwater",
            _ => "normal",
        }
        .into()
    }

    /// "W L" (world 0..63, level 0..9; "W-L" and "W,L" accepted) or "off"
    pub fn norm_start(v: &str) -> String {
        let n: Vec<u32> = v.split(|c: char| c == ' ' || c == '-' || c == ',' || c == ':').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
        match n[..] {
            [w, l] if w < 64 && l < 10 => format!("{w} {l}"),
            _ => "off".into(),
        }
    }

    /// The game's command-line start for `start_at` ("LAMEPLAY W L"; odd
    /// worlds as "/LAMEPLAY", as tools/levels.sh runs them), or None
    pub fn start_args(&self) -> Option<String> {
        let (w, l) = self.start_at.split_once(' ')?;
        let w: u32 = w.parse().ok()?;
        Some(format!("{}LAMEPLAY {w} {l}", if w % 2 == 1 { "/" } else { "" }))
    }

    pub fn load(dir: &Path) -> Config {
        let mut c = Config::default();
        let Ok(txt) = std::fs::read_to_string(dir.join("jazz.cfg")) else { return c };
        for line in txt.lines() {
            let line = line.split('#').next().unwrap().trim();
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "output" => c.output = v.into(),
                "renderer" => c.renderer = v.into(),
                "scale" => c.scale = v.parse().unwrap_or(3),
                "scale_type" => c.scale_type = v.into(),
                "aspect" => c.aspect = Config::norm_aspect(v),
                "zoom" => c.zoom = Config::norm_zoom(v),
                "wide_view" => c.wide_view = Config::norm_wide(v),
                "see_through" => c.see_through = Config::norm_see(v),
                "vsync" => c.vsync = b(v),
                "frame_rate" => c.frame_rate = Config::norm_rate(v),
                "color_filter" => c.color_filter = crate::filter::norm(v),
                "preload" => c.preload = b(v),
                "show_coords" => c.show_coords = b(v),
                "scanlines" => c.scanlines = v.into(),
                "term_colors" => c.term_colors = v.into(),
                "card" => c.card = v.into(),
                "out_rate" => c.out_rate = v.parse().unwrap_or(44100),
                "volume" => c.volume = v.parse().unwrap_or(100),
                "fx_lowpass" => c.fx_lowpass = v.into(),
                "fx_hiss" => c.fx_hiss = v.parse().unwrap_or(0),
                "fx_hum" => c.fx_hum = v.parse().unwrap_or(0),
                "fx_speaker" => c.fx_speaker = v.into(),
                "fx_crush" => c.fx_crush = b(v),
                "fx_resample" => c.fx_resample = v.into(),
                "input_device" => c.input_device = v.into(),
                "pad_mode" => c.pad_mode = v.into(),
                "deadzone" => c.deadzone = v.parse().unwrap_or(12000),
                "game_key4" => c.game_key4 = v.parse().unwrap_or(0),
                "pad_map" => {
                    for (i, x) in v.split(',').enumerate().take(8) {
                        c.pad_map[i] = x.trim().parse().unwrap_or(c.pad_map[i]);
                    }
                }
                "special_moves" => c.special_moves = Config::norm_moves(v),
                "keep_ammo" => c.keep_ammo = b(v),
                "fix_bugs" => c.fix_bugs = b(v),
                "unlimited_lives" => c.unlimited_lives = b(v),
                "unlimited_ammo" => c.unlimited_ammo = b(v),
                "jump_height" => c.jump_height = Config::norm_jump(v),
                "level_mode" => c.level_mode = Config::norm_level_mode(v),
                "projectile_combat" => c.projectile_combat = b(v),
                "start_at" => c.start_at = Config::norm_start(v),
                "cheat_entry" => c.cheat_entry = Config::norm_cheat(v),
                "health_regen" => c.health_regen = Config::norm_regen(v),
                "kill_heal" => c.kill_heal = b(v),
                "lagunicus_light" => c.lagunicus_light = b(v),
                "mods" => c.mods_enabled = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                _ => {}
            }
        }
        c
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let s = format!(
            "# Jazz Jackrabbit (SDL/Rust) settings - written by `jazz --setup`\n\
             [video]\noutput = {}\nrenderer = {}\nscale = {}\nscale_type = {}\naspect = {}\nwide_view = {}\nzoom = {}\nsee_through = {}\nvsync = {}\nscanlines = {}\nterm_colors = {}\nframe_rate = {}\ncolor_filter = {}\npreload = {}\nshow_coords = {}\n\n\
             [sound]\ncard = {}\nout_rate = {}\nvolume = {}\nfx_lowpass = {}\nfx_hiss = {}\nfx_hum = {}\nfx_speaker = {}\nfx_crush = {}\nfx_resample = {}\n\n\
             [input]\ninput_device = {}\npad_mode = {}\ndeadzone = {}\npad_map = {}\ngame_key4 = {}\n\n\
             [gameplay]\nspecial_moves = {}\nkeep_ammo = {}\nfix_bugs = {}\nunlimited_lives = {}\nunlimited_ammo = {}\njump_height = {}\nlevel_mode = {}\nprojectile_combat = {}\nstart_at = {}\ncheat_entry = {}\nhealth_regen = {}\nkill_heal = {}\nlagunicus_light = {}\n\n\
             [mods]\nmods = {}\n",
            self.output,
            self.renderer,
            self.scale,
            self.scale_type,
            self.aspect,
            self.wide_view,
            self.zoom,
            self.see_through,
            if self.vsync { "on" } else { "off" },
            self.scanlines,
            self.term_colors,
            self.frame_rate,
            self.color_filter,
            if self.preload { "on" } else { "off" },
            if self.show_coords { "on" } else { "off" },
            self.card,
            self.out_rate,
            self.volume,
            self.fx_lowpass,
            self.fx_hiss,
            self.fx_hum,
            self.fx_speaker,
            if self.fx_crush { "on" } else { "off" },
            self.fx_resample,
            self.input_device,
            self.pad_mode,
            self.deadzone,
            self.pad_map.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
            self.game_key4,
            self.special_moves,
            if self.keep_ammo { "on" } else { "off" },
            if self.fix_bugs { "on" } else { "off" },
            if self.unlimited_lives { "on" } else { "off" },
            if self.unlimited_ammo { "on" } else { "off" },
            self.jump_height,
            self.level_mode,
            if self.projectile_combat { "on" } else { "off" },
            self.start_at,
            self.cheat_entry,
            self.health_regen,
            if self.kill_heal { "on" } else { "off" },
            if self.lagunicus_light { "on" } else { "off" },
            self.mods_enabled.join(","),
        );
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("jazz.cfg"), s)
    }

    /// Write SOUNDCRD.INF and the configured MASI driver into the save
    /// overlay as the original SETUP.EXE does (driver header + filename;
    /// port/IRQ/DMA and card type patched into the driver file). The
    /// driver copy is for the emulator oracle and only made when the game
    /// folder has the file; the Rust game brings its own (crate::drivers).
    pub fn write_sound_setup(&self, game: &Path, save: &Path) -> std::io::Result<()> {
        let drv = crate::drivers::card_file(&self.card);
        std::fs::create_dir_all(save)?;
        if let Ok(mut d) = std::fs::read(game.join(drv)) {
            if drv == crate::drivers::GUS && d.len() > 0x16B {
                // as SETUP.EXE writes it for ULTRASND=240,1,1,11,7
                d[0x15A] = 11; // GF1 IRQ
                d[0x15E] = 7; // MIDI IRQ
                d[0x166] = 1; // play DMA
                d[0x16A] = 1; // record DMA
            }
            if drv == crate::drivers::SB && d.len() > 0x256 {
                d[0x248] = if matches!(self.card.as_str(), "sb" | "sbclone") { 0x40 } else { 0x42 };
                d[0x250] = 0x20; // port 220h
                d[0x251] = 0x02;
                d[0x254] = 5; // IRQ 5
            }
            std::fs::write(save.join(drv), &d)?;
        }
        std::fs::write(save.join("SOUNDCRD.INF"), crate::drivers::soundcrd_inf(&self.card))
    }
}
