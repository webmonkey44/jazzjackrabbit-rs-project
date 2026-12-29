//! The windowed game: the ported logic (`jazz2-core`) run at 60 frames a second, drawn in software into a
//! 720x405 view (`LevelHandler::DefaultWidth/Height`) and shown through SDL2.
//!
//! Without a level it plays the intro and opens the main menu (episodes, start options, options); with one it plays it and the levels
//! after it: the tile layers with their parallax, the actors' sprites, the C++ camera on player 1, the HUD, the
//! sound effects and the music. Escape opens the pause menu.
//!
//! Usage: `jazz2-rs [--dir GAME_DIR] [--scale N] [--character 1..3] [--input FILE] [--shot FRAME FILE.ppm]...
//! [--frames N] [--headless [--wav FILE.wav]] [--mute] [--jj1-hud JJ1_DIR] [--cinematic NAME] [EPISODE/LEVEL]`. `--input` is a `JAZZ2_INPUT` script played
//! along with the keyboard;
//! `--shot` saves the view at a frame; `--headless` runs without a window (for the shots); `--wav` (headless)
//! records the sound effects to a file.

mod audio;
mod camera;
mod canvas;
mod cinematics;
mod controls;
mod converter;
mod debuglog;
mod flow;
mod font;
mod hud;
mod i18n;
mod jj1files;
mod jj1look;
mod jj1hud;
mod lighting;
mod menu;
mod host;
mod res_race;
mod res_race_route;
mod res_server;
mod online;
mod prefs;
mod psm;
mod render;
mod sky;
mod text_block;

use jazz2_core::game::{self, LevelInit, LevelLoader};
use jazz2_core::level::{frame::TestInput, Level};
use sdl2::event::Event;
use sdl2::keyboard::Scancode;
use sdl2::pixels::PixelFormatEnum;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The average frames per second (f32 bits), for the performance metrics
pub static FPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The window's drawable size (width << 16 | height), for the graphics options
pub static DRAWABLE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

const VIEW_W: usize = 720;
const VIEW_H: usize = 405;

struct Args {
    dir: PathBuf,
    level: String,
    scale: u32,
    character: u8,
    input: TestInput,
    shots: Vec<(i32, PathBuf)>,
    frames: Option<i32>,
    headless: bool,
    mute: bool,
    wav: Option<PathBuf>,
    /// `--jj1-hud DIR`: the classic JJ1 panel, from the JJ1 game in DIR
    jj1_hud: Option<PathBuf>,
    /// `--jj1-music FILE.PSM`: play this JJ1 song (natively) instead of the level's music
    jj1_music: Option<PathBuf>,
    /// `--jj1-music-fx KEY=VALUE`: the JJ1 sound options for the JJ1 music
    music_fx: psm::MusicFx,
    /// `--render-psm FILE.PSM OUT.wav SECONDS`: render a JJ1 song to a WAV file and exit
    render_psm: Option<(PathBuf, PathBuf, f64)>,
    /// `--convert-jj1 JJ1_DIR`: convert a JJ1 game's levels into `Source/` and exit
    convert_jj1: Option<PathBuf>,
    /// `--prefix P` for `--convert-jj1` (default: jj1, or jj1x for the 1995 Holiday Hare)
    prefix: Option<String>,
    /// `--overwrite` for `--convert-jj1`
    overwrite: bool,
    /// `--converter`: the converter window
    converter: bool,
    /// `--music-volume 0..100`: the music volume (times the master volume 0.7) instead of the config's
    music_volume: Option<f32>,
    /// `--cinematic NAME`: play this cinematic (intro, ending, ...) instead of the intro, then the main menu
    cinematic: Option<String>,
    /// Extended: `--connect HOST[:PORT]` joins a JJ2 / JJ2+ server (original protocol); `--name` is the player's name
    connect: Option<String>,
    /// `--no-upnp`: don't ask the router to forward our UDP port when joining an internet server
    no_upnp: bool,
    name: String,
    /// Extended: `--host LEVEL` opens a JJ2 / JJ2+ server on that original level (`--port`, `--mode`,
    /// `--max-score`, `--password`, `--server-name`)
    host: Option<String>,
    /// Extended: `--res-server CONFIG.json`, the Resurrection game server (res_server.rs)
    res_server: Option<PathBuf>,
    port: u16,
    mode: String,
    max_score: u8,
    password: Option<String>,
    server_name: String,
    /// `--list [HOST,...]` (with --host): register on the public JJ2 lists
    lists: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        dir: PathBuf::from("."),
        level: String::new(),
        scale: 2,
        character: 1,
        input: TestInput::default(),
        shots: Vec::new(),
        frames: None,
        headless: false,
        connect: None,
        no_upnp: false,
        name: "Player".to_string(),
        host: None,
        res_server: None,
        port: jj2net::GAME_PORT,
        mode: "battle".to_string(),
        max_score: 10,
        password: None,
        server_name: "Jazz2 Extended".to_string(),
        lists: Vec::new(),
        mute: false,
        wav: None,
        jj1_hud: None,
        jj1_music: None,
        music_fx: psm::MusicFx::default(),
        render_psm: None,
        music_volume: None,
        convert_jj1: None,
        prefix: None,
        overwrite: false,
        converter: false,
        cinematic: None,
    };
    let mut it = std::env::args().skip(1).peekable();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--dir" => a.dir = PathBuf::from(it.next().ok_or("--dir needs a folder")?),
            "--scale" => {
                a.scale = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--scale needs a number")?
            }
            "--character" => {
                a.character = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--character needs 1, 2 or 3")?
            }
            "--input" => {
                let f = it.next().ok_or("--input needs a file")?;
                a.input = TestInput::parse(
                    &std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
                );
            }
            "--shot" => {
                let frame = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--shot needs a frame")?;
                a.shots.push((
                    frame,
                    PathBuf::from(it.next().ok_or("--shot needs a file")?),
                ));
            }
            "--frames" => {
                a.frames = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--frames needs a number")?,
                )
            }
            "--headless" => a.headless = true,
            "--connect" => a.connect = Some(it.next().ok_or("--connect needs a server (HOST[:PORT])")?),
            "--no-upnp" => a.no_upnp = true,
            "--host" => a.host = Some(it.next().ok_or("--host needs a level")?),
            "--res-server" => a.res_server = Some(PathBuf::from(it.next().ok_or("--res-server needs the server's JSON config")?)),
            "--port" => a.port = it.next().and_then(|v| v.parse().ok()).ok_or("--port needs a number")?,
            "--mode" => a.mode = it.next().ok_or("--mode needs battle, ctf, race, treasure or coop")?.to_lowercase(),
            "--max-score" => a.max_score = it.next().and_then(|v| v.parse().ok()).ok_or("--max-score needs a number")?,
            "--password" => a.password = Some(it.next().ok_or("--password needs a password")?),
            "--list" => {
                a.lists = match it.peek().filter(|h| !h.starts_with("--") && h.contains('.')) {
                    Some(_) => it.next().unwrap().split(',').map(String::from).collect(),
                    None => jj2net::listserver::DEFAULT_LISTS.iter().map(|h| h.to_string()).collect(),
                }
            }
            "--server-name" => a.server_name = it.next().ok_or("--server-name needs a name")?,
            "--name" => a.name = it.next().ok_or("--name needs a name")?,
            "--cinematic" => a.cinematic = Some(it.next().ok_or("--cinematic needs a name")?.to_lowercase()),
            "--mute" => a.mute = true,
            "--wav" => a.wav = Some(PathBuf::from(it.next().ok_or("--wav needs a file")?)),
            "--jj1-hud" => {
                a.jj1_hud = Some(PathBuf::from(
                    it.next().ok_or("--jj1-hud needs the JJ1 game's folder")?,
                ))
            }
            "--convert-jj1" => {
                a.convert_jj1 = Some(PathBuf::from(
                    it.next()
                        .ok_or("--convert-jj1 needs the JJ1 game's folder")?,
                ))
            }
            "--prefix" => a.prefix = Some(it.next().ok_or("--prefix needs a name prefix")?),
            "--overwrite" => a.overwrite = true,
            "--converter" => a.converter = true,
            "--music-volume" => {
                let v: f32 = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--music-volume needs 0..100")?;
                a.music_volume = Some(0.7 * v.clamp(0.0, 100.0) / 100.0);
            }
            "--jj1-music" => {
                a.jj1_music = Some(PathBuf::from(
                    it.next().ok_or("--jj1-music needs a .PSM file")?,
                ))
            }
            "--jj1-music-fx" => a
                .music_fx
                .set(&it.next().ok_or("--jj1-music-fx needs KEY=VALUE")?)?,
            "--render-psm" => {
                let f = PathBuf::from(it.next().ok_or("--render-psm needs a .PSM file")?);
                let o = PathBuf::from(it.next().ok_or("--render-psm needs an output .wav")?);
                let t = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--render-psm needs seconds")?;
                a.render_psm = Some((f, o, t));
            }
            "-h" | "--help" => return Err(String::new()),
            _ if a.level.is_empty() => a.level = s,
            _ => return Err(format!("unexpected argument \"{s}\"")),
        }
    }
    if a.level.is_empty() && a.connect.is_none() && a.host.is_none() && a.res_server.is_none() && a.render_psm.is_none() && a.convert_jj1.is_none() && a.cinematic.is_none() && a.headless {
        return Err("no level given".into());
    }
    Ok(a)
}

/// The default keyboard scheme (`ControlScheme`): arrows, Space fire, V jump, C run, X change weapon
fn main() {
    // a -debug copy: run the game as a child and log it
    if let Some(code) = debuglog::run() {
        std::process::exit(code);
    }
    let mut args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("usage: jazz2-rs [--dir GAME_DIR] [--scale N] [--character 1..3] [--input FILE] [--shot FRAME FILE.ppm]... [--frames N] [--headless [--wav FILE.wav]] [--mute] [--jj1-hud JJ1_DIR] [--music-volume 0..100] [--jj1-music FILE.PSM] [--jj1-music-fx KEY=VALUE]... [--cinematic NAME] [--connect HOST[:PORT] [--name NAME] [--no-upnp]] [--host LEVEL [--port P] [--mode M] [--max-score N] [--password PW] [--server-name NAME] [--list [HOST,...]]] [--res-server CONFIG.json] [EPISODE/LEVEL]   (no level: the intro, then the main menu)");
            eprintln!("       jazz2-rs [--jj1-music-fx KEY=VALUE]... --render-psm FILE.PSM OUT.wav SECONDS");
            eprintln!("       jazz2-rs [--dir GAME_DIR] --convert-jj1 JJ1_DIR [--prefix jj1|jj1x] [--overwrite]   (JJ1 levels -> GAME_DIR/Source)");
            eprintln!("       jazz2-rs [--dir GAME_DIR] [--converter]   (the converter window)");
            eprintln!("  --jj1-music-fx keys (the JJ1 sound options): lowpass=off|card|muffled hiss=0..100 hum=0|50|60");
            eprintln!(
                "                 speaker=off|desktop|tiny crush=on|off resample=linear|nearest"
            );
            std::process::exit(2);
        }
    };
    // Extended: online, the server's level
    if let Some(server) = args.connect.clone() {
        match online::connect(&args.dir, &server, &args.name, args.character, !args.no_upnp) {
            Ok(level) => args.level = level,
            Err(e) => {
                eprintln!("cannot join {server}: {e}");
                std::process::exit(1);
            }
        }
    }
    if let Some(level) = args.host.clone() {
        let mode = match args.mode.as_str() {
            "ctf" => jj2net::GameMode::Ctf,
            "race" => jj2net::GameMode::Race,
            "treasure" => jj2net::GameMode::Treasure,
            "coop" => jj2net::GameMode::Coop,
            _ => jj2net::GameMode::Battle,
        };
        let o = host::HostOptions { port: args.port, name: args.server_name.clone(), mode, max_score: args.max_score, password: args.password.clone(), upnp: !args.no_upnp, lists: args.lists.clone() };
        match host::start(&args.dir, &level, o) {
            Ok(l) => args.level = l,
            Err(e) => {
                eprintln!("cannot host {level}: {e}");
                std::process::exit(1);
            }
        }
    }
    if let Some(cfg) = args.res_server.clone() {
        match res_server::start(&args.dir, &cfg) {
            Ok(l) => args.level = l,
            Err(e) => {
                eprintln!("cannot start the Resurrection server: {e}");
                std::process::exit(1);
            }
        }
    }
    if let Some(dir) = &args.convert_jj1 {
        if let Err(e) = converter::convert_cli(
            &args.dir,
            dir,
            args.prefix
                .as_deref()
                .unwrap_or(jj1to2::suggested_prefix(dir)),
            args.overwrite,
        ) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Ok(p) = std::env::var("JAZZ2_CONVERTER_SHOT") {
        if let Err(e) = converter::shot(&args.dir, Path::new(&p)) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if args.converter {
        if let Err(e) = converter::run_window(&args.dir, args.scale.min(2)) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some((f, o, t)) = &args.render_psm {
        if let Err(e) = render_psm(f, o, *t, &args.music_fx) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    // `RefreshCacheLevels(false)`: what is new in Source/ is converted into Cache/
    let t = std::time::Instant::now();
    match converter::import(&args.dir, None, &mut |_| {}) {
        Ok(Some(s)) if s.levels + s.episodes + s.tilesets > 0 => eprintln!(
            "imported {} levels, {} episodes, {} tile sets from Source/ in {:.1?}",
            s.levels,
            s.episodes,
            s.tilesets,
            t.elapsed()
        ),
        Err(e) => eprintln!("importing Source/: {e}"),
        _ => {}
    }
    if let Err(e) = run(args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// `--render-psm`: a JJ1 song to a 44.1 kHz 16-bit stereo WAV file
fn render_psm(
    f: &std::path::Path,
    o: &std::path::Path,
    seconds: f64,
    fx: &psm::MusicFx,
) -> Result<(), String> {
    let d = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
    let mut song = psm::Psm::load(&d).map_err(|e| format!("{}: {e}", f.display()))?;
    if o.extension().is_some_and(|e| e == "raw") {
        // the card's own output: 8-bit unsigned stereo at 10050 Hz
        let mut card = Vec::new();
        song.render(&mut card, (seconds * psm::CARD_RATE as f64) as usize);
        return std::fs::write(o, card.concat()).map_err(|e| format!("{}: {e}", o.display()));
    }
    let mut st = psm::PsmStream::new(song, fx, 44100);
    let frames = (seconds * 44100.0) as usize;
    let mut acc = vec![0i32; frames * 2];
    st.mix_into(&mut acc);
    std::fs::write(
        o,
        audio::wav_bytes(
            &acc.iter()
                .map(|&x| x.clamp(-32768, 32767) as i16)
                .collect::<Vec<_>>(),
        ),
    )
    .map_err(|e| format!("{}: {e}", o.display()))
}

/// The level being played, its view, and what stopped it
struct Session {
    loader: LevelLoader,
    lvl: Level,
    view: render::View,
    camera: camera::Camera,
    hud: hud::Hud,
    halted: Option<String>,
    /// set when the game moves to another level (the window title follows)
    title: Option<String>,
    /// the level's name in the window title, followed by player 1's position
    place: String,
    /// the level asked to change (`ChangeLevel()`): the target as given, with the players' carry-overs
    change: Option<LevelInit>,
    /// the sound effects play (windowed and not muted, or recorded)
    sound: bool,
    /// Extended: the JJ1 sprites (None: not looked for yet)
    jj1_look: Option<Option<std::rc::Rc<jj1look::Jj1Look>>>,
}

/// The music settings and what plays now
struct Music {
    /// `--jj1-music`: this song instead of the levels'
    forced: Option<PathBuf>,
    fx: psm::MusicFx,
    /// `MasterVolume * MusicVolume`
    gain: f32,
    content: PathBuf,
    source: PathBuf,
    /// the path playing (`_musicCurrentPath`)
    current: Option<String>,
    warned: bool,
}

impl Music {
    fn new(args: &Args) -> Music {
        Music {
            forced: args.jj1_music.clone(),
            fx: args.music_fx.clone(),
            gain: args.music_volume.unwrap_or(0.7 * 0.4),
            content: args.dir.join("Content"),
            source: args.dir.join("Source"),
            current: None,
            warned: false,
        }
    }

    /// `ContentResolver::GetMusic()`'s search: `Content/Music/<path>`, then `Source/<path>` case-insensitively
    fn find(&self, path: &str) -> Option<PathBuf> {
        let c = self.content.join("Music").join(path);
        if c.is_file() {
            return Some(c);
        }
        let want = path.to_lowercase();
        std::fs::read_dir(&self.source)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().to_lowercase() == want)
            })
    }

    /// A cinematic's music (`GetMusic()` without `setLooping()`): played once
    fn once(&mut self, audio: &mut audio::Audio, path: &str) {
        // (not a path the levels or the menu use, so theirs starts again after it)
        self.current = Some(format!(":once:{path}"));
        let module = self
            .find(path)
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|d| modplay::Module::load(&d, audio.out_rate()));
        audio.set_music(module.map(|m| audio::MusicStream::Module(audio::ModuleStream::once(m, self.gain))));
    }

    /// Silence
    fn stop(&mut self, audio: &mut audio::Audio) {
        self.current = None;
        audio.set_music(None);
    }

    /// Starts the level's music (or the forced song), unless the same path plays already
    fn level(&mut self, audio: &mut audio::Audio, level_path: &str) {
        let (key, file) = match &self.forced {
            Some(f) => (f.display().to_string(), Some(f.clone())),
            None if level_path.is_empty() => (String::new(), None),
            None => (level_path.to_string(), self.find(level_path)),
        };
        if self.current.as_deref() == Some(key.as_str()) {
            return;
        }
        self.current = Some(key.clone());
        let Some(file) = file else {
            if !key.is_empty() {
                eprintln!("music {key}: not found");
            }
            return audio.set_music(None);
        };
        let data = match std::fs::read(&file) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("music {}: {e}", file.display());
                return audio.set_music(None);
            }
        };
        let is_psm = file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("psm"));
        if is_psm {
            match psm::Psm::load(&data) {
                Ok(song) => {
                    let mut st = psm::PsmStream::new(song, &self.fx, audio.out_rate());
                    st.gain = self.gain;
                    audio.set_music(Some(audio::MusicStream::Psm(st)));
                }
                Err(e) => {
                    eprintln!("music {}: {e}", file.display());
                    audio.set_music(None);
                }
            }
        } else {
            // J2B, IT, XM, S3M, MOD (also 15-sample SoundTracker files, which have no magic to probe for)
            match modplay::Module::load(&data, audio.out_rate()) {
                Some(m) => audio.set_music(Some(audio::MusicStream::Module(
                    audio::ModuleStream::new(m, self.gain),
                ))),
                None if modplay::Module::probe(&data) => {
                    eprintln!("music {}: could not be loaded", file.display());
                    audio.set_music(None);
                }
                None => {
                    if !self.warned {
                        eprintln!(
                            "music {key}: unsupported format (JJ1 .psm, J2B, IT, XM, S3M and MOD files play)"
                        );
                        self.warned = true;
                    }
                    audio.set_music(None);
                }
            }
        }
    }
}

impl Session {
    fn new(loader: LevelLoader, init: &LevelInit, jj1_hud: Option<&Path>) -> Result<Self, String> {
        if res_server::active() {
            // MpLevelHandler: the server's level has no player of its own, players come with the peers
            let mut init = init.clone();
            init.players.clear();
            let mut lvl = start_or_report(&loader, &init, res_server::server_rng(), 0)?;
            res_server::attach(&mut lvl);
            return Session::with_level(loader, lvl, jj1_hud);
        }
        let lvl = start_or_report(&loader, init, game::seeded_rng(), 0)?;
        Session::with_level(loader, lvl, jj1_hud)
    }

    /// `ResumeStateFromStream()`: the level of a saved state
    fn resume(loader: LevelLoader, st: &jazz2_core::resume::ResumeState, jj1_hud: Option<&Path>) -> Result<Self, String> {
        let lvl = loader.resume(st, game::seeded_rng(), 0).map_err(|e| format!("cannot resume \"{}\": {e}", st.level_name))?;
        Session::with_level(loader, lvl, jj1_hud)
    }

    fn with_level(loader: LevelLoader, mut lvl: Level, jj1_hud: Option<&Path>) -> Result<Self, String> {
        let name = lvl.level_name.clone();
        let mut view = render::View::new(&lvl, VIEW_W, VIEW_H)?;
        let camera = start_camera(&mut lvl, &mut view);
        let mut hud = hud::Hud::new(&loader);
        if let Some(dir) = jj1_hud {
            let mut panel = jj1hud::Jj1Panel::load(dir)?;
            panel.start_level(&name);
            hud.jj1 = Some(panel);
        }
        Ok(Session { loader, lvl, view, camera, hud, halted: None, title: Some(name.clone()), place: name, change: None, sound: false, jj1_look: None })
    }

    /// Extended: the JJ1 sprites to the view (read from the JJ1 folder the first time), Jazz with them when
    /// `character`
    fn set_jj1_look(&mut self, character: bool) {
        if self.jj1_look.is_none() {
            let d = self.loader.source_dir.parent().and_then(jj1files::dir);
            self.jj1_look = Some(d.and_then(|d| match jj1look::Jj1Look::load(&d) {
                Ok(l) => Some(std::rc::Rc::new(l)),
                Err(e) => {
                    eprintln!("JJ1 sprites: {e}");
                    None
                }
            }));
        }
        let look = self.jj1_look.clone().flatten();
        // the JJ1 weapon versions in the switcher, single player with the JJ1 files
        let solo = self.lvl.players.len() == 1 && jazz2_core::level::local_session();
        jazz2_core::level::set_jj1_weapons(solo && look.is_some());
        self.view.jj1_character = character && look.is_some();
        self.view.jj1 = look;
    }

    /// Extended: the JJ1 panel on or off (from the JJ1 folder; without it the JJ2 HUD stays)
    fn set_jj1_hud(&mut self, on: bool) {
        if on == self.hud.jj1.is_some() || (on && self.hud.jj1_missing) {
            return;
        }
        if !on {
            self.hud.jj1 = None;
            return;
        }
        let panel = self.loader.source_dir.parent().and_then(jj1files::dir).map(|d| jj1hud::Jj1Panel::load(&d));
        match panel {
            Some(Ok(mut p)) => {
                p.start_level(&self.lvl.level_name);
                self.hud.jj1 = Some(p);
            }
            Some(Err(e)) => {
                eprintln!("JJ1 panel: {e}");
                self.hud.jj1_missing = true;
            }
            None => self.hud.jj1_missing = true,
        }
    }

    /// The episode of the level playing
    fn episode(&self) -> String {
        self.lvl.level_name.split_once('/').map(|(e, _)| e.to_string()).unwrap_or_default()
    }

    /// Turns the sound on with the device (or the recording) and starts the level's music
    fn attach(&mut self, audio: &mut audio::Audio, music: &mut Music) {
        self.sound = true;
        self.lvl.sound.enabled = true;
        music.level(audio, &self.lvl.music_path);
    }

    /// The music a script loaded (`jjMusicLoad()`)
    fn follow_music(&self, audio: Option<&mut audio::Audio>, music: &mut Music) {
        if let Some(a) = audio.filter(|_| self.sound) {
            if a.take_music_change() {
                music.level(a, &self.lvl.music_path);
            }
        }
    }

    /// One 60 Hz step with these actions (and the script's); a level change waits in `change`
    fn step(&mut self, script: &TestInput, keys: u64, movement: Option<(f32, f32)>, audio: Option<&mut audio::Audio>) {
        if self.halted.is_some() || self.change.is_some() {
            return;
        }
        let f = self.lvl.test_frame + 1;
        let mut input = script.clone();
        input.spans.push((f, f, keys));
        // as the C++ harness: the script's directions override the controls' movement
        let script_dirs = script.actions_at(f) & 0xf != 0;
        input.live_movement = movement.filter(|_| !script_dirs).map(|(x, y)| jazz2_core::actors::Vec2::new(x, y));
        // `ProcessWeather()` around the view (the debris' own generator; nothing with the particles off)
        let c = self.view.camera();
        let (vw, vh) = (self.view.w as f32, self.view.h as f32);
        self.lvl.process_weather((c.x - vw * 0.5, c.y - vh * 0.5, vw, vh), 1.0);
        let lvl = &mut self.lvl;
        // 1.0, but on a Resurrection server nCine's frame time (res_server::frame_time_mult())
        let time_mult = res_server::begin_frame(lvl);
        // an unported path panics: keep the window and say so
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lvl.run_frame(&input, time_mult);
        }));
        if let Err(e) = r {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            eprintln!("the game stopped: {msg}");
            if res_server::active() {
                // a server can't go on without its level: exit, the service manager (jjadmin) restarts it
                std::process::exit(70);
            }
            self.title = Some(format!("stopped: {msg}"));
            self.halted = Some(msg);
            return;
        }
        // Extended: online play (nothing when not connected)
        online::tick(&mut self.lvl);
        host::tick(&mut self.lvl);
        res_server::tick(&mut self.lvl);
        // OnEndFrame(): the camera, then the audio listener on it
        self.camera.update(&mut self.lvl, 1.0);
        self.view.set_camera(self.camera.pos);
        self.view.ambient = self.camera.ambient;
        self.hud.update(&mut self.lvl, 1.0);
        if let Some(a) = audio.filter(|_| self.sound) {
            a.apply(&mut self.lvl, self.view.camera());
        }
        // (a Resurrection server takes the level's change itself: res_server::take_level_change())
        if self.lvl.level_change.is_some() && !res_server::active() {
            self.change = game::pending_level_change(&mut self.lvl);
        }
    }

    /// Moves on to the level `init` names (keeping the generator and the frame count going)
    fn enter(&mut self, init: &LevelInit, audio: Option<&mut audio::Audio>, music: &mut Music) -> Result<(), String> {
        let (rng, frame) = (self.lvl.rng.clone(), self.lvl.test_frame);
        self.lvl = start_or_report(&self.loader, init, rng, frame)?;
        if res_server::active() {
            res_server::attach(&mut self.lvl);
        }
        self.change = None;
        if let Some(a) = audio.filter(|_| self.sound) {
            a.stop_all();
            self.attach(a, music);
        }
        self.view = render::View::new(&self.lvl, VIEW_W, VIEW_H)?;
        self.camera = start_camera(&mut self.lvl, &mut self.view);
        if let Some(j) = &mut self.hud.jj1 {
            j.start_level(&init.level_name);
        }
        self.title = Some(init.level_name.clone());
        self.place = init.level_name.clone();
        Ok(())
    }

    /// Draws the view; saves it when a shot is due at this frame
    fn draw(&mut self, shots: &[(i32, PathBuf)]) -> Result<(), String> {
        self.view.draw(&mut self.lvl);
        self.hud.draw_hud(&mut self.view, &mut self.lvl);
        self.hud.draw_level_text(&mut self.view);
        for (f, path) in shots {
            if *f == self.lvl.test_frame {
                write_ppm(path, &self.view.frame, VIEW_W, VIEW_H)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(())
    }
}

/// A level's camera (`InitializeCamera()`): the level records its warps and shakes for it, and its scripts
/// see the view's size, as in the windowed C++ game
fn start_camera(lvl: &mut Level, view: &mut render::View) -> camera::Camera {
    lvl.camera_fx.enabled = true;
    lvl.hud.enabled = true;
    lvl.view_size = (VIEW_W as i32, VIEW_H as i32);
    let c = camera::Camera::new(lvl, VIEW_W, VIEW_H);
    view.set_camera(c.pos);
    view.ambient = c.ambient;
    c
}

/// The view as a binary PPM
fn write_ppm(path: &std::path::Path, rgba: &[u32], w: usize, h: usize) -> std::io::Result<()> {
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in rgba {
        out.extend_from_slice(&p.to_le_bytes()[..3]);
    }
    std::fs::write(path, out)
}

/// The level given on the command line. Extended: online on the JJ2 protocol (`--connect`, `--host`) plays
/// with the original movement, the one JJ2 and JJ2+ players have; Reforged's would be an edge over them.
fn level_init(args: &Args) -> LevelInit {
    let mut init = LevelInit::new_game(&args.level, args.character);
    if args.connect.is_some() || args.host.is_some() {
        init.is_reforged = false;
    }
    init
}

fn run_headless(args: Args) -> Result<(), String> {
    let mut loader = LevelLoader::new(&args.dir, true);
    loader.view_size = (VIEW_W as i32, VIEW_H as i32);
    if let Some(name) = &args.cinematic {
        return run_cinematic_headless(&args, &loader, name);
    }
    let mut s = Session::new(loader, &level_init(&args), args.jj1_hud.as_deref())?;
    let mut music = Music::new(&args);
    let mut audio = None;
    if args.wav.is_some() {
        let mut a = audio::Audio::offline(s.loader.files);
        s.attach(&mut a, &mut music);
        audio = Some(a);
    }
    let trace = std::env::var_os("JAZZ2_TRACE").is_some();
    // JAZZ2_TRACE=FILE (not "1"): every frame's TraceTestFrame() line to that file, as the C++ writes it
    let mut trace_file = std::env::var_os("JAZZ2_TRACE")
        .filter(|v| v != "1")
        .and_then(|v| std::fs::File::create(v).ok())
        .map(std::io::BufWriter::new);
    let last = args
        .frames
        .or_else(|| args.shots.iter().map(|x| x.0).max())
        // a headless server runs until it is stopped
        .unwrap_or(if args.host.is_some() || args.res_server.is_some() { i32::MAX } else { 600 });
    // the debris is drawing only, off headless unless asked for (`JAZZ2_PARTICLES=1..3`, for the shots)
    let particles = std::env::var("JAZZ2_PARTICLES").ok().and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(3);
    // test hook: JAZZ2_EXTENDED_AMMO=1 plays with the 999 ammo limit (the menu option)
    if std::env::var_os("JAZZ2_EXTENDED_AMMO").is_some_and(|v| v == "1") {
        s.lvl.prefs.extended_ammo_limit = true;
    }
    // test hook: JAZZ2_JJ1_LOOK=1 draws with the JJ1 folder's sprites, =2 Jazz too (the menu option)
    let jj1_look = std::env::var("JAZZ2_JJ1_LOOK").ok();
    // test hook: JAZZ2_HIDE_PLAYER=FRAME hides the players' sprites from that frame on (offline)
    let hide_from: Option<i32> = std::env::var("JAZZ2_HIDE_PLAYER").ok().and_then(|v| v.parse().ok());
    // test hook: JAZZ2_NO_FRONT=1 leaves out the layers in front of the sprites (offline)
    let no_front = std::env::var_os("JAZZ2_NO_FRONT").is_some_and(|v| v == "1");
    // online, the frames keep real time (60 Hz), as the others' games do
    let mut next = Instant::now();
    // res_server::idle(): one frame in 30 (500 ms), the network served in between
    let mut idle_wait = 0;
    while s.lvl.test_frame < last && s.halted.is_none() {
        if let Some(v) = &jj1_look {
            s.set_jj1_look(v == "2");
        }
        if no_front {
            let offline = !(online::active() || host::active() || res_server::active());
            render::HIDE_FRONT.store(offline, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(f) = hide_from {
            let offline = !(online::active() || host::active() || res_server::active());
            render::HIDE_PLAYERS.store(offline && s.lvl.test_frame >= f, std::sync::atomic::Ordering::Relaxed);
        }
        if online::active() || host::active() || res_server::active() {
            next += Duration::from_micros(16_667);
            if let Some(d) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
        }
        if res_server::active() && res_server::idle() && idle_wait < 29 {
            idle_wait += 1;
            res_server::pump(&mut s.lvl);
            continue;
        }
        idle_wait = 0;
        s.lvl.tile_map.particles = particles;
        s.step(&args.input, 0, None, audio.as_mut());
        s.follow_music(audio.as_mut(), &mut music);
        if res_server::active() {
            // the server changes level itself (MpLevelHandler::HandleLevelChange()), not the level's exits
            s.change = res_server::take_level_change(&mut s.lvl);
        }
        if let Some(init) = s.change.take() {
            if init.level_name == "-" || init.level_name.contains(':') {
                eprintln!("the episode ends here ({})", init.level_name);
                break;
            }
            s.enter(&init, audio.as_mut(), &mut music)?;
        }
        if let Some(a) = &mut audio {
            a.render();
        }
        if let Some(f) = trace_file.as_mut() {
            use std::io::Write;
            let _ = writeln!(f, "{}", s.lvl.trace_line());
        }
        if trace && s.lvl.test_frame % 50 == 0 {
            let pos = s
                .lvl
                .players
                .first()
                .copied()
                .and_then(|id| s.lvl.actor(id))
                .map(|a| a.base().pos);
            eprintln!(
                "frame {} player {:?} bounds {:?} boss {:?} debris {}",
                s.lvl.test_frame, pos, s.lvl.level_bounds, s.lvl.active_boss, s.lvl.tile_map.debris.len()
            );
        }
        if args.shots.iter().any(|x| x.0 == s.lvl.test_frame) {
            s.draw(&args.shots)?;
        }
    }
    // Extended test hook, off unless set: JAZZ2_MENU_INPUT="FRAME:action ..." (up down left right fire menu) with
    // JAZZ2_MENU_SHOT=FILE.ppm opens the in-game menu over the last frame, presses those actions on those frames of
    // the menu (counted from 1, as the C++'s JAZZ2_MENU_INPUT), and saves the view 30 frames after the last one
    if let (Ok(seq), Some(shot)) = (std::env::var("JAZZ2_MENU_INPUT"), std::env::var_os("JAZZ2_MENU_SHOT")) {
        let keys: Vec<(i32, u32)> = seq
            .split_whitespace()
            .filter_map(|t| {
                let (f, a) = t.split_once(':')?;
                let bit = match a {
                    "up" => menu::act::UP,
                    "down" => menu::act::DOWN,
                    "left" => menu::act::LEFT,
                    "right" => menu::act::RIGHT,
                    "fire" => menu::act::FIRE,
                    "menu" => menu::act::MENU,
                    _ => return None,
                };
                Some((f.parse().ok()?, bit))
            })
            .collect();
        let mut prefs = prefs::Prefs::defaults(PathBuf::new());
        let mut im = menu::in_game::InGameMenu::new(&s.loader, &mut prefs, (VIEW_W as i32, VIEW_H as i32), s.lvl.has_help());
        let end = keys.iter().map(|k| k.0).max().unwrap_or(0) + 30;
        for f in 1..=end {
            let nav = keys.iter().filter(|k| k.0 == f).fold(0u32, |n, k| n | 1 << k.1);
            for r in im.update(nav, &mut prefs, &s.loader, 1.0) {
                if let menu::Req::Help = r {
                    let pages = help_pages(&mut s.lvl, &s.view.palette);
                    im.show_help(pages, &mut prefs, &s.loader);
                }
            }
        }
        s.view.draw(&mut s.lvl);
        s.hud.draw_hud(&mut s.view, &mut s.lvl);
        let mut frame = s.view.frame.clone();
        im.render(&mut frame, &mut prefs, &s.loader);
        let path = PathBuf::from(shot);
        write_ppm(&path, &frame, VIEW_W, VIEW_H).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if let (Some(path), Some(a)) = (&args.wav, &audio) {
        std::fs::write(path, a.wav()).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// `--headless --cinematic NAME`: plays the cinematic without a window, saving the view at the `--shot` steps
/// (60 a second, as the window steps it) or at `--frames N` (the last step); prints how it ended
fn run_cinematic_headless(args: &Args, loader: &LevelLoader, name: &str) -> Result<(), String> {
    let mut c = cinematics::Cinematics::new(loader.files, &loader.source_dir, name);
    let mut frame = vec![0u32; VIEW_W * VIEW_H];
    let keep_aspect = prefs::Prefs::load(prefs::Prefs::locate(None, &args.dir)).has(prefs::opt::KEEP_ASPECT_RATIO_IN_CINEMATICS);
    let mut step = 0;
    while c.finished.is_none() && args.frames.is_none_or(|f| step < f) {
        c.update(0);
        c.sounds.clear();
        step += 1;
        for (f, path) in args.shots.iter().filter(|x| x.0 == step) {
            c.render(&mut frame, VIEW_W, VIEW_H, keep_aspect);
            write_ppm(path, &frame, VIEW_W, VIEW_H).map_err(|e| format!("{}: {e}", path.display()))?;
            eprintln!("step {f}: video frame {}", c.frame_index());
        }
    }
    eprintln!("{name}: {} frames in {step} steps, finished {:?}", c.frame_index(), c.finished);
    Ok(())
}

/// What the window shows: the main menu, or a level (with the pause menu over it while it's open)
enum Mode {
    Menu(Box<menu::MainMenu>),
    Game(Box<Session>, Option<Box<menu::in_game::InGameMenu>>),
    /// A cinematic, and what follows it
    Cinematic(Box<cinematics::Cinematics>, AfterCinematic),
}

/// What a cinematic's callback does
enum AfterCinematic {
    /// The intro: `GoToMainMenu(endOfStream)`
    MainMenu,
    /// The ending: `HandleEndOfGame()`
    EndOfGame { init: LevelInit, last_episode: String },
}

/// The volumes from the config (`--music-volume` wins for the music)
fn apply_volumes(prefs: &prefs::Prefs, args: &Args, music: &mut Music, audio: Option<&mut audio::Audio>) {
    music.gain = args.music_volume.unwrap_or(prefs.master_volume * prefs.music_volume);
    if let Some(a) = audio {
        a.set_volumes(prefs.master_volume * prefs.sfx_volume, music.gain);
    }
}

/// The windowed game's state besides the mode
struct App {
    args: Args,
    loader: LevelLoader,
    prefs: prefs::Prefs,
    music: Music,
    audio: Option<audio::Audio>,
    quit: bool,
    /// the last step's actions in a level (the Menu action opens the pause menu on its press)
    prev_actions: u64,
    /// text a menu wants on the clipboard (set by the window loop)
    clipboard: Option<String>,
}

impl App {
    fn main_menu(&mut self) -> Mode {
        self.main_menu_after(false)
    }

    /// `GoToMainMenu(afterIntro)`: after an intro that played to its end the menu fades in from white
    fn main_menu_after(&mut self, after_intro: bool) -> Mode {
        let mut m = menu::MainMenu::new(&self.loader, &mut self.prefs, after_intro, (VIEW_W as i32, VIEW_H as i32));
        if let (Some(path), Some(a)) = (m.music.take(), &mut self.audio) {
            self.music.level(a, &path);
        }
        Mode::Menu(Box::new(m))
    }

    fn start_game(&mut self, init: &LevelInit) -> Result<Mode, String> {
        let mut s = Session::new(self.loader.clone(), init, self.args.jj1_hud.as_deref())?;
        if let Some(a) = &mut self.audio {
            a.stop_all();
            s.attach(a, &mut self.music);
        }
        Ok(Mode::Game(Box::new(s), None))
    }

    /// `ResumeSavedState()`; back to the main menu when it can't
    fn resume_saved(&mut self, mode: Mode) -> Mode {
        let path = self.prefs.sibling(jazz2_core::resume::STATE_FILE_NAME);
        let st = std::fs::read(&path).ok().and_then(|d| jazz2_core::resume::ResumeState::read(&d));
        let Some(st) = st else {
            eprintln!("Cannot resume saved state! ({})", path.display());
            return self.main_menu();
        };
        drop(mode);
        match Session::resume(self.loader.clone(), &st, self.args.jj1_hud.as_deref()) {
            Ok(mut s) => {
                if let Some(a) = &mut self.audio {
                    a.stop_all();
                    s.attach(a, &mut self.music);
                }
                Mode::Game(Box::new(s), None)
            }
            Err(e) => {
                eprintln!("{e}");
                self.main_menu()
            }
        }
    }

    /// Starts a cinematic (`Cinematics`) with its music
    fn cinematic(&mut self, name: &str, after: AfterCinematic) -> Mode {
        let mut c = cinematics::Cinematics::new(self.loader.files, &self.loader.source_dir, name);
        if let Some(a) = &mut self.audio {
            a.stop_all();
            match c.music.take() {
                Some(path) => self.music.once(a, &path),
                None => self.music.stop(a),
            }
        }
        Mode::Cinematic(Box::new(c), after)
    }

    /// `HandleEndOfGame()`: the main menu, with the run in the highscores when it has a table there
    fn end_of_game(&mut self, init: LevelInit, last_episode: String, player_died: bool) -> Mode {
        let mut mode = self.main_menu();
                // one player: the run goes into its table
                if let (Mode::Menu(m), [player]) = (&mut mode, init.players.as_slice()) {
                    if let Some(series) = menu::highscores::series_index(&last_episode, player_died) {
                        let difficulty = match init.difficulty {
                            jazz2_core::content::level::GameDifficulty::Easy => 1,
                            jazz2_core::content::level::GameDifficulty::Normal => 2,
                            jazz2_core::content::level::GameDifficulty::Hard => 3,
                        };
                        let e = menu::highscores::NewEntry {
                            series,
                            difficulty,
                            is_reforged: init.is_reforged,
                            cheats_used: init.cheats_used,
                            elapsed_ms: init.elapsed_ms,
                            player: player.clone(),
                        };
                        m.open(&mut self.prefs, &self.loader, |ctx| Box::new(menu::highscores::HighscoresSection::with_entry(ctx, e)));
                    }
                }
                mode
    }

    /// `ChangeLevel()` from a level or a menu
    fn change_level(&mut self, mode: Mode, init: LevelInit, last_episode: &str) -> Mode {
        match flow::route(&mut self.prefs, &self.loader.files.paths, init, last_episode) {
            flow::Target::Menu => self.main_menu(),
            flow::Target::EndOfGame { init, last_episode, player_died } => self.end_of_game(init, last_episode, player_died),
            flow::Target::Ending { init, last_episode } => {
                drop(mode);
                self.cinematic("ending", AfterCinematic::EndOfGame { init, last_episode })
            }
            flow::Target::Level(init) => {
                // `SetLevelHandler()`: a new level drops the resumable state
                let _ = std::fs::remove_file(self.prefs.sibling(jazz2_core::resume::STATE_FILE_NAME));
                let r = match mode {
                    Mode::Game(mut s, _) => s.enter(&init, self.audio.as_mut(), &mut self.music).map(|_| Mode::Game(s, None)),
                    Mode::Menu(_) | Mode::Cinematic(..) => self.start_game(&init),
                };
                r.unwrap_or_else(|e| {
                    eprintln!("{e}");
                    self.main_menu()
                })
            }
        }
    }

    /// Carries out what a menu asked for
    fn handle(&mut self, mut mode: Mode, reqs: Vec<menu::Req>) -> Mode {
        for r in reqs {
            match r {
                menu::Req::Sfx(name, gain) => {
                    let res = match &mode {
                        Mode::Menu(m) => Some(&m.res),
                        Mode::Game(_, Some(im)) => Some(&im.res),
                        Mode::Game(_, None) | Mode::Cinematic(..) => None,
                    };
                    let paths = res.and_then(|r| r.metadata.as_ref()).and_then(|m| m.sound_paths.get(name).cloned());
                    if let (Some(p), Some(a)) = (paths, &mut self.audio) {
                        a.play_ui(&p, gain);
                    }
                }
                menu::Req::ChangeLevel(init) => mode = self.change_level(mode, init, ""),
                menu::Req::Resume => {
                    if let Mode::Game(_, im) = &mut mode {
                        *im = None;
                    }
                }
                menu::Req::Help => {
                    if let Mode::Game(s, Some(im)) = &mut mode {
                        let pages = help_pages(&mut s.lvl, &s.view.palette);
                        im.show_help(pages, &mut self.prefs, &self.loader);
                    }
                }
                menu::Req::GoToMainMenu => {
                    // `SaveCurrentStateIfAny()`
                    if let Mode::Game(s, _) = &mut mode {
                        let st = jazz2_core::resume::ResumeState::from_level(&mut s.lvl);
                        let path = self.prefs.sibling(jazz2_core::resume::STATE_FILE_NAME);
                        if let Err(e) = std::fs::write(&path, st.write()) {
                            eprintln!("{}: {e}", path.display());
                        }
                    }
                    mode = self.main_menu();
                }
                menu::Req::ResumeSaved => mode = self.resume_saved(mode),
                menu::Req::PrefsChanged => {
                    apply_volumes(&self.prefs, &self.args, &mut self.music, self.audio.as_mut());
                    jazz2_core::level::set_default_game_modes(self.prefs.game_modes());
                    lighting::set_blur_effects(self.prefs.has(prefs::opt::BLUR_EFFECTS));
                    sky::set_dithering(self.prefs.has(prefs::opt::BACKGROUND_DITHERING));
                    if let Err(e) = self.prefs.save() {
                        eprintln!("saving the config: {e}");
                    }
                }
                menu::Req::Quit => self.quit = true,
                menu::Req::Clipboard(text) => self.clipboard = Some(text),
                menu::Req::Switch(_) | menu::Req::Leave | menu::Req::Apply | menu::Req::Recreate => {}
            }
        }
        mode
    }

    /// One 60 Hz step of whatever is showing
    fn step(&mut self, mode: Mode, paused: bool) -> Mode {
        let flags = match &mode {
            Mode::Menu(m) => m.nav_flags(),
            Mode::Game(_, Some(im)) => im.nav_flags(),
            Mode::Game(_, None) | Mode::Cinematic(..) => controls::NAV_ALL,
        };
        let nav = controls::with_input(|i| i.navigation(&self.prefs.controls, flags));
        let mode = match mode {
            Mode::Menu(mut m) => {
                let reqs = m.update(nav, &mut self.prefs, &self.loader, 1.0);
                if let (Some(path), Some(a)) = (m.music.take(), &mut self.audio) {
                    self.music.level(a, &path);
                }
                self.handle(Mode::Menu(m), reqs)
            }
            Mode::Game(s, Some(mut im)) => {
                let reqs = im.update(nav, &mut self.prefs, &self.loader, 1.0);
                self.handle(Mode::Game(s, Some(im)), reqs)
            }
            Mode::Cinematic(mut c, after) => {
                c.update(nav);
                if let Some(a) = &mut self.audio {
                    for (path, gain, panning) in c.sounds.drain(..) {
                        a.play_ui_at(&[path], gain, panning);
                    }
                }
                match c.finished {
                    None => Mode::Cinematic(c, after),
                    Some(end_of_stream) => {
                        drop(c);
                        match after {
                            AfterCinematic::MainMenu => self.main_menu_after(end_of_stream),
                            AfterCinematic::EndOfGame { init, last_episode } => self.end_of_game(init, last_episode, false),
                        }
                    }
                }
            }
            Mode::Game(mut s, None) => {
                s.lvl.prefs = self.prefs.game_prefs();
                s.hud.reforged = self.prefs.has(prefs::opt::ENABLE_REFORGED_HUD);
                // Extended: the JJ1 panel, switched in the options (`--jj1-hud` keeps its own)
                if self.args.jj1_hud.is_none() {
                    s.set_jj1_hud(self.prefs.has(prefs::opt::JJ1_HUD));
                }
                // single player only, as the JJ1 ammo rules
                let solo = s.lvl.players.len() == 1 && jazz2_core::level::local_session();
                s.set_jj1_look(solo && self.prefs.has(prefs::opt::JJ1_CHARACTER));
                s.view.player_colors = (self.prefs.player_fur_color, self.prefs.player_colors);
                s.lvl.tile_map.particles = self.prefs.particles;
                // `UpdatePressedActions()`: the sticks don't press actions while the weapon wheel is open
                let wheel_open = s.hud.is_weapon_wheel_visible(0);
                let (all_actions, movement) = controls::with_input(|i| i.player_input(&self.prefs.controls, 0, !wheel_open));
                let actions = all_actions & 0xffff_ffff;
                let menu_bit = 1u64 << controls::pa::MENU;
                let menu_hit = actions & menu_bit != 0 && self.prev_actions & menu_bit == 0;
                self.prev_actions = actions;
                if menu_hit {
                    // the Menu action in a level opens the pause menu
                    let m = menu::in_game::InGameMenu::new(&self.loader, &mut self.prefs, (VIEW_W as i32, VIEW_H as i32), s.lvl.has_help());
                    return self.handle(Mode::Game(s, Some(Box::new(m))), vec![menu::Req::Sfx("MenuSelect", 0.5)]);
                }
                if !paused {
                    s.lvl.keys = controls::with_input(|i| i.virtual_keys());
                    s.step(&self.args.input, all_actions, Some(movement), self.audio.as_mut());
                    s.follow_music(self.audio.as_mut(), &mut self.music);
                }
                match s.change.take() {
                    Some(init) => {
                        let ep = s.episode();
                        self.change_level(Mode::Game(s, None), init, &ep)
                    }
                    None => Mode::Game(s, None),
                }
            }
        };
        controls::with_input(|i| {
            i.fresh.clear();
            i.key_events.clear();
            i.text.clear();
        });
        mode
    }
}

fn run(args: Args) -> Result<(), String> {
    if args.headless {
        return run_headless(args);
    }
    let mut loader = LevelLoader::new(&args.dir, true);
    loader.view_size = (VIEW_W as i32, VIEW_H as i32);
    let mut prefs = prefs::Prefs::load(prefs::Prefs::locate(None, &args.dir));
    jazz2_core::level::set_default_game_modes(prefs.game_modes());
    lighting::set_blur_effects(prefs.has(prefs::opt::BLUR_EFFECTS));
    sky::set_dithering(prefs.has(prefs::opt::BACKGROUND_DITHERING));
    // the language (`TryLoadPreferredLanguage()` for a fresh config)
    {
        let paths = &loader.files.paths;
        if prefs.first_run {
            if let Some(id) = i18n::load_preferred(&paths.content, &paths.cache) {
                prefs.set_language(&id);
            }
        } else {
            i18n::load_saved(&paths.content, &paths.cache, &prefs.language_id());
        }
    }
    let sdl = sdl2::init()?;
    let audio = if args.mute {
        None
    } else {
        audio::Audio::open(&sdl, loader.files).map_err(|e| eprintln!("no sound: {e}")).ok()
    };
    let music = Music::new(&args);
    let scale = args.scale;
    let mut app = App { args, loader, prefs, music, audio, quit: false, prev_actions: 0, clipboard: None };
    apply_volumes(&app.prefs, &app.args, &mut app.music, app.audio.as_mut());
    let mut mode = if app.args.level.is_empty() {
        // the intro first (`OnInitializeViewport()`), or the cinematic asked for
        let name = app.args.cinematic.clone().unwrap_or_else(|| "intro".to_string());
        app.cinematic(&name, AfterCinematic::MainMenu)
    } else {
        let init = level_init(&app.args);
        app.start_game(&init)?
    };

    let video = sdl.video()?;
    let window = video
        .window("Jazz2 (Rust)", VIEW_W as u32 * scale, VIEW_H as u32 * scale)
        .position_centered()
        .resizable()
        .build()
        .map_err(|e| e.to_string())?;
    let mut canvas = window
        .into_canvas()
        .present_vsync()
        .build()
        .map_err(|e| e.to_string())?;
    canvas
        .set_logical_size(VIEW_W as u32, VIEW_H as u32)
        .map_err(|e| e.to_string())?;
    let creator = canvas.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::ABGR8888, VIEW_W as u32, VIEW_H as u32)
        .map_err(|e| e.to_string())?;
    let mut events = sdl.event_pump()?;
    // the gamepads (SDL's game controllers: `ButtonName` / `AxisName` number their buttons and axes alike)
    let game_controller = sdl.game_controller().map_err(|e| eprintln!("no gamepads: {e}")).ok();
    let mut pads: Vec<sdl2::controller::GameController> = Vec::new();
    // each gamepad's own device too, for the input diagnostics (the same instance ids)
    let joystick = sdl.joystick().ok();
    let mut joys: Vec<sdl2::joystick::Joystick> = Vec::new();
    let mut frame = vec![0u32; VIEW_W * VIEW_H];

    let step = Duration::from_micros(16_667);
    let mut next = Instant::now();
    let mut paused = false;
    let mut in_menu = None;
    // `JAZZ2_FRAME_TIME`: each frame's drawing time
    let frame_time = std::env::var_os("JAZZ2_FRAME_TIME").is_some();
    // `JAZZ2_SHOT_DIR`: F12 saves the frame there (shot-N.ppm)
    let shot_dir = std::env::var_os("JAZZ2_SHOT_DIR").map(PathBuf::from);
    let mut shot_due = false;
    let mut shot_count = 0;
    let mut fullscreen = false;
    let (mut fps_frames, mut fps_since) = (0u32, Instant::now());
    'main: loop {
        // `EnableFullscreen` (the desktop's resolution; the view keeps its size and is scaled)
        let want_fullscreen = app.prefs.has(prefs::opt::ENABLE_FULLSCREEN);
        if want_fullscreen != fullscreen {
            fullscreen = want_fullscreen;
            let ty = if fullscreen { sdl2::video::FullscreenType::Desktop } else { sdl2::video::FullscreenType::Off };
            if let Err(e) = canvas.window_mut().set_fullscreen(ty) {
                eprintln!("fullscreen: {e}");
            }
        }
        let (dw, dh) = canvas.output_size().unwrap_or((0, 0));
        DRAWABLE.store((dw.min(0xffff) << 16) | dh.min(0xffff), std::sync::atomic::Ordering::Relaxed);
        for e in events.poll_iter() {
            match e {
                Event::Quit { .. } => break 'main,
                // the keys and gamepads go to `ControlScheme` (by keycode, as the C++ SDL backend does)
                Event::KeyDown { keycode: Some(k), .. } | Event::KeyUp { keycode: Some(k), .. } => {
                    let down = matches!(e, Event::KeyDown { .. });
                    // (F12 is the screenshot key when JAZZ2_SHOT_DIR is set, not a key of the game's)
                    let shot_key = shot_dir.is_some() && k == sdl2::keyboard::Keycode::F12;
                    if let (Some(key), false) = (controls::key_from_sdl(k.into_i32()), shot_key) {
                        controls::with_input(|i| {
                            i.key(key, down);
                            if down {
                                i.key_events.push(key);
                            }
                        });
                    }
                    if let Event::KeyDown { scancode: Some(Scancode::P), repeat: false, .. } = e {
                        paused = !paused;
                    }
                    // a -debug copy, offline: F9 hides / shows the players' sprites
                    if let Event::KeyDown { scancode: Some(Scancode::F9), repeat: false, .. } = e {
                        if debuglog::is_debug() && !(online::active() || host::active() || res_server::active()) {
                            let h = !render::HIDE_PLAYERS.load(std::sync::atomic::Ordering::Relaxed);
                            render::HIDE_PLAYERS.store(h, std::sync::atomic::Ordering::Relaxed);
                            eprintln!("debug: player sprites {}", if h { "hidden" } else { "shown" });
                        }
                    }
                    // a -debug copy, offline: F10 hides / shows the layers in front of the sprites
                    if let Event::KeyDown { scancode: Some(Scancode::F10), repeat: false, .. } = e {
                        if debuglog::is_debug() && !(online::active() || host::active() || res_server::active()) {
                            let h = !render::HIDE_FRONT.load(std::sync::atomic::Ordering::Relaxed);
                            render::HIDE_FRONT.store(h, std::sync::atomic::Ordering::Relaxed);
                            eprintln!("debug: front layers {}", if h { "hidden" } else { "shown" });
                        }
                    }
                    if let Event::KeyDown { scancode: Some(Scancode::F12), repeat: false, .. } = e {
                        shot_due = shot_dir.is_some();
                    }
                }
                Event::TextInput { text, .. } => controls::with_input(|i| i.text.push_str(&text)),
                Event::Window { win_event: sdl2::event::WindowEvent::FocusLost, .. } => controls::with_input(|i| i.release_all()),
                Event::ControllerDeviceAdded { which, .. } => {
                    if let Some(gc) = &game_controller {
                        match gc.open(which) {
                            Ok(c) => {
                                pads.push(c);
                                if let Some(j) = joystick.as_ref().and_then(|js| js.open(which).ok()) {
                                    joys.push(j);
                                }
                            }
                            Err(e) => eprintln!("gamepad {which}: {e}"),
                        }
                    }
                }
                Event::ControllerDeviceRemoved { which, .. } => {
                    pads.retain(|c| c.instance_id() != which);
                    joys.retain(|j| j.instance_id() != which);
                    controls::with_input(|i| i.pads.truncate(pads.len()));
                }
                _ => {}
            }
        }
        // the gamepads' states (`JoyMappedState`), in the order they were connected
        for (idx, c) in pads.iter().enumerate() {
            use sdl2::controller::{Axis, Button};
            let mut st = controls::PadState::default();
            let buttons = [
                Button::A, Button::B, Button::X, Button::Y, Button::Back, Button::Guide, Button::Start,
                Button::LeftStick, Button::RightStick, Button::LeftShoulder, Button::RightShoulder,
                Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight, Button::Misc1,
                Button::Paddle1, Button::Paddle2, Button::Paddle3, Button::Paddle4, Button::Touchpad,
            ];
            for (b, s) in buttons.iter().zip(st.buttons.iter_mut()) {
                *s = c.button(*b);
            }
            let axes = [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY, Axis::TriggerLeft, Axis::TriggerRight];
            for (a, s) in axes.iter().zip(st.axes.iter_mut()) {
                *s = (c.axis(*a) as f32 / 32767.0).clamp(-1.0, 1.0);
            }
            controls::with_input(|i| i.set_pad(idx, st));
        }
        let raw: Vec<controls::RawPad> = pads
            .iter()
            .map(|c| {
                let Some(j) = joys.iter().find(|j| j.instance_id() == c.instance_id()) else {
                    return controls::RawPad { name: c.name(), ..Default::default() };
                };
                controls::RawPad {
                    name: j.name(),
                    // (SDL keeps a name CRC in bytes 2-3; the C++ shows them zeroed, as `gamecontrollerdb.txt` does)
                    guid: {
                        let g = j.guid().string();
                        if g.len() == 32 { format!("{}0000{}", &g[..4], &g[8..]) } else { g }
                    },
                    axes: (0..j.num_axes()).map(|a| (j.axis(a).unwrap_or(0) as f32 / 32767.0).clamp(-1.0, 1.0)).collect(),
                    buttons: (0..j.num_buttons()).map(|b| j.button(b).unwrap_or(false)).collect(),
                    hats: (0..j.num_hats()).map(|h| j.hat(h).map(|s| s.to_raw()).unwrap_or(0)).collect(),
                }
            })
            .collect();
        controls::with_input(|i| i.raw = raw);
        // the fixed 60 Hz step (at most a few frames to catch up)
        let mut steps = 0;
        while Instant::now() >= next && steps < 4 {
            next += step;
            steps += 1;
            mode = app.step(mode, paused);
            if app.quit {
                break 'main;
            }
            if let Some(text) = app.clipboard.take() {
                match video.clipboard().set_clipboard_text(&text) {
                    Ok(()) => mode = app.handle(mode, vec![menu::Req::Sfx("MenuSelect", 0.6)]),
                    Err(e) => eprintln!("clipboard: {e}"),
                }
            }
        }
        let title = match &mut mode {
            Mode::Menu(_) | Mode::Cinematic(..) => (in_menu != Some(true)).then(|| "Jazz2 (Rust)".to_string()),
            Mode::Game(s, _) => match s.title.take() {
                Some(t) if t.starts_with("stopped") => Some(format!("Jazz2 (Rust) - {t}")),
                // the level and player 1's position (pixels and tiles), four times a second
                t if s.halted.is_none() && (t.is_some() || s.lvl.test_frame % 15 == 0) => {
                    let pos = s.lvl.players.first().copied().and_then(|id| s.lvl.actor(id).map(|a| a.base().pos));
                    Some(match pos {
                        Some(p) => format!(
                            "Jazz2 (Rust) - {} - x {:.0} y {:.0} (tile {}, {})",
                            s.place,
                            p.x,
                            p.y,
                            (p.x / 32.0).floor() as i32,
                            (p.y / 32.0).floor() as i32
                        ),
                        None => format!("Jazz2 (Rust) - {}", s.place),
                    })
                }
                _ => None,
            },
        };
        in_menu = Some(matches!(mode, Mode::Menu(_) | Mode::Cinematic(..)));
        if let Some(t) = title {
            let _ = canvas.window_mut().set_title(&t);
        }
        if let Mode::Game(s, _) = &mode {
            if app.args.frames.is_some_and(|f| s.lvl.test_frame >= f) {
                break;
            }
        }
        if Instant::now() > next + step * 8 {
            // far behind (a stall): drop the backlog
            next = Instant::now();
        }
        let t_render = Instant::now();
        match &mut mode {
            Mode::Menu(m) => m.render(&mut frame, &mut app.prefs, &app.loader),
            Mode::Cinematic(c, _) => c.render(&mut frame, VIEW_W, VIEW_H, app.prefs.has(prefs::opt::KEEP_ASPECT_RATIO_IN_CINEMATICS)),
            Mode::Game(s, im) => {
                s.draw(&app.args.shots)?;
                frame.copy_from_slice(&s.view.frame);
                if let Some(im) = im {
                    im.render(&mut frame, &mut app.prefs, &app.loader);
                }
            }
        }
        if frame_time {
            eprintln!("render {:.1?}", t_render.elapsed());
        }
        if let (true, Some(dir)) = (shot_due, &shot_dir) {
            shot_due = false;
            shot_count += 1;
            let path = dir.join(format!("shot-{shot_count}.ppm"));
            if let Err(e) = write_ppm(&path, &frame, VIEW_W, VIEW_H) {
                eprintln!("{}: {e}", path.display());
            }
        }
        texture
            .with_lock(None, |buf, pitch| {
                for (y, row) in frame.chunks(VIEW_W).enumerate() {
                    let dst = &mut buf[y * pitch..y * pitch + VIEW_W * 4];
                    for (d, &p) in dst.chunks_exact_mut(4).zip(row) {
                        d.copy_from_slice(&p.to_le_bytes());
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        canvas.clear();
        canvas.copy(&texture, None, None)?;
        canvas.present();
        fps_frames += 1;
        let el = fps_since.elapsed().as_secs_f32();
        if el >= 0.5 {
            FPS.store((fps_frames as f32 / el).to_bits(), std::sync::atomic::Ordering::Relaxed);
            fps_frames = 0;
            fps_since = Instant::now();
        }
        let now = Instant::now();
        if next > now {
            std::thread::sleep((next - now).min(step));
        }
    }
    Ok(())
}

fn start_or_report(
    loader: &LevelLoader,
    init: &LevelInit,
    rng: jazz2_core::random::RandomGenerator,
    frame: i32,
) -> Result<Level, String> {
    // the optional modes never online (`GameModesForLevel(IsLocalSession())`)
    jazz2_core::level::set_online_session(online::active() || host::active() || res_server::active());
    // Extended: what changed in Source/ since the start is imported first (levels copied in while the game runs)
    let game = loader.source_dir.parent();
    let import = |prefix: Option<&str>| {
        let Some(game) = game else { return };
        match converter::import(game, prefix, &mut |_| {}) {
            Ok(Some(s)) if s.levels + s.episodes + s.tilesets > 0 => {
                eprintln!("imported {} levels, {} episodes, {} tile sets from Source/ (changed since the start)", s.levels, s.episodes, s.tilesets)
            }
            Err(e) => eprintln!("importing Source/ failed: {e}"),
            _ => {}
        }
    };
    import(None);
    match loader.start(init, rng.clone(), frame) {
        Ok(l) => Ok(l),
        Err(e) => {
            // a part of it went from Cache/ (its tile set): the level is converted again, once
            let stem = init.level_name.rsplit('/').next().unwrap_or(&init.level_name);
            eprintln!("cannot load \"{}\": {e}; converting it again from Source/", init.level_name);
            import(Some(stem));
            loader.start(init, rng, frame).map_err(|e| format!("cannot load \"{}\": {e}", init.level_name))
        }
    }
}

/// The level's help pages (`LevelScriptLoader::GetHelpPages()`), their images in the level's palette (the C++ gives
/// the script's frames the sprites' palette)
fn help_pages(lvl: &mut jazz2_core::level::Level, palette: &[u32]) -> Vec<menu::help::HelpPage> {
    let image = |p: &jazz2_core::script::draw::Picture| {
        let px = p.px.iter().map(|&i| if i == 0 { 0 } else { palette.get(i as usize).copied().unwrap_or(0) }).collect();
        canvas::Image::new(p.w as usize, p.h as usize, px)
    };
    lvl.help_pages()
        .unwrap_or_default()
        .into_iter()
        .map(|page| menu::help::HelpPage {
            title: page.title,
            paragraphs: page
                .paragraphs
                .into_iter()
                .map(|p| menu::help::HelpParagraph {
                    text: p.text,
                    frames: p.frames.iter().map(image).collect(),
                    fps: p.fps,
                    position: p.position,
                    size: p.size,
                    align: p.align,
                })
                .collect(),
        })
        .collect()
}
