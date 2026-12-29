//! The level script layer (`LevelScriptLoader`, the JJ2+ "legacy" context).
//!
//! The C++ runs AngelScript; the port does not embed it. The only scripts the JJ1 conversions run are the
//! per-level `.j2as` (data tables and two hooks) and `jj1engine.asc` (all the logic), so the logic is
//! translated by hand ([`jj1`]) and the tables are read from the same `.j2as` / `.asc` files the C++
//! compiles ([`tables`]). The headless trace checks it against the C++ running the real script.
//!
//! Calls (as in `LevelScriptLoader`):
//! - `onLevelLoad()` at the end of `LevelHandler::OnInitialized()`, before the players are spawned;
//! - `onPlayer(p)` for every player, from `OnBeginFrame()` after `ProcessEvents()`/`ProcessWeather()`, at
//!   70 ticks a second: `jjGameTicks` starts at -1 and runs up to `(int)(_elapsedFrames * (70f / 60f))`, so
//!   a frame has one or two ticks.
//!
//! An AngelScript exception (an array index out of range, a null handle) ends the hook it happens in;
//! the translated functions return `Option` and `None` stands for that.

pub mod angel;
pub mod anims;
pub mod j2a;
pub mod draw;
pub mod images;
pub mod jj1;
pub mod object;
pub mod particles;
pub mod presets;
pub mod samples;
pub mod tables;

use crate::level::Level;

/// The hooks called when something happens
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptEvent {
    /// `onLevelBegin()`
    Begin,
    /// `onLevelReload()`
    Reload,
    /// `onFunctionN()`: a Text event with its AngelScript parameter set
    Callback { id: u8, param: u8, vanish: bool, player: Option<usize> },
    /// `onRoast()`
    Died(usize),
}

/// A level's script
pub trait LevelScript {
    /// which engine runs it, for the log
    fn engine(&self) -> &'static str {
        "AngelScript"
    }
    /// `onLevelLoad()`
    fn on_level_load(&mut self, level: &mut Level);
    /// `onPlayer(p)` for player `index`; `ticks` is `jjGameTicks`
    fn on_player(&mut self, level: &mut Level, index: usize, ticks: i32);
    /// `onPlayerInput(p)`, for every player before `onMain()`
    fn on_player_input(&mut self, _level: &mut Level, _index: usize, _ticks: i32) {}
    /// `onMain()`, once a tick
    fn on_main(&mut self, _level: &mut Level, _ticks: i32) {}
    /// Around each of the script's ticks: what moves without it, and what is drawn after it
    fn before_tick(&mut self, _level: &mut Level, _ticks: i32) {}
    fn after_tick(&mut self, _level: &mut Level, _ticks: i32) {}
    /// The direction of a natively spawned object the script sees (`GetObjectByID()` for those)
    fn native_direction(&self, _id: i32) -> Option<(i8, f32)> {
        None
    }
    /// Once a frame after the ticks: the players' script timers, the layers' properties
    fn on_frame_end(&mut self, _level: &mut Level, _ticks: i32, _time_mult: f32) {}
    /// Something the level tells the script; `me` is the player whose own callback this comes from
    fn on_event(&mut self, _level: &mut Level, _event: &ScriptEvent, _ticks: i32, _me: Option<&mut crate::actors::player::Player>) {}
    /// A script object's behavior function (`obj.behavior`); `ticks` is `jjGameTicks`, `boss` is set when it
    /// called `jjP.activateBoss()` naming the object itself
    fn behave(&mut self, _level: &mut Level, _obj: &mut object::JjObj, _ticks: i32, _boss: &mut bool) {}
    /// `LevelScriptLoader::BulletHitsObjects()`, the script objects' half: what `obj`, a bullet about to move, hits.
    /// 0 nothing (the engine's enemies are next), 1 done, 2 the bullet is gone
    fn bullet_hits(&mut self, _level: &mut Level, _obj: &mut object::JjObj, _ticks: i32) -> u8 {
        1
    }
    /// TNT's part that needs the script engine (`RunTnt()`): with `blast` its blast, otherwise whether an object near
    /// sets it off (then it turns EXPLODE, its counter from 0)
    fn tnt(&mut self, _level: &mut Level, _obj: &mut object::JjObj, _ticks: i32, _blast: bool) {}
    /// Whether the script holds a jjOBJ of the engine's actor `actor`
    fn holds_native(&self, _actor: crate::level::ActorId) -> bool {
        false
    }
    /// `TickScriptObjects()` reaching object `id`, one of the engine's: a pickup the script added and knocked loose
    /// falls as JJ2's (`StepFloatingPickup()`)
    fn step_native(&mut self, _level: &mut Level, _id: i32, _ticks: i32) {}
    /// A player's shot hitting `obj`, a SPECIAL object of scripted collisions, as `jjOBJ::objectHit()` does
    /// (`ShotHitsObject()`): `Some(true)` when the shot ends, `None` when the script could not take it
    fn shot_hit(&mut self, _level: &mut Level, _obj: &mut object::JjObj, _shot: &mut crate::actors::DynActor, _ticks: i32) -> Option<bool> {
        None
    }
    /// The in-game menu's Help (JJ2+): this game mode's default page, then what `onHelp()` made of them
    fn help_pages(&mut self, _level: &mut Level) -> Vec<HelpPage> {
        Vec::new()
    }
    /// The JJ2 event and object preset (`jjObjectPresets[]`) that takes over event type `ty`, when the script
    /// gave one a behavior (`LevelScriptLoader::RebuildPresetOverrides()`)
    fn preset_override(&self, _ty: crate::event_type::EventType) -> Option<(u8, object::JjObj)> {
        None
    }
    /// A hook that draws (`onDrawHealth()`...) for the first local player, on a canvas; whether it replaces what
    /// the game draws there, and what it drew. `None` when the script has no such hook.
    fn on_draw(&mut self, _level: &mut Level, _hook: draw::Hook, _ticks: i32) -> Option<(bool, Vec<draw::Draw>)> {
        None
    }

    /// The script's custom animation set (`ANIM::CUSTOM[0]`), for script objects' hitboxes
    fn anims(&self) -> Option<anims::Source> {
        None
    }
}

/// The script of a level, if it has one: the JJ1 conversions run the translated engine ([`jj1`]), other
/// scripts the AngelScript engine ([`angel`]); `JAZZ2_ANGEL=1` runs every script on the AngelScript engine
/// (to check it against the translation and the C++)
/// Extended: whether the level is played in JJ2+ mode: it has a script that is not one of the JJ1 conversions'
/// (jj1to2's, which include `<prefix>engine.asc`: [`jj1_engine_include`]); with whether its script compiled
/// (`open()`), as the C++ decides it
pub fn is_jj1_conversion(level_file: &std::path::Path) -> bool {
    std::fs::read(level_file.with_extension("j2as")).is_ok_and(|b| jj1_engine_include(&b).is_some())
}

/// The engine a JJ1 conversion's script includes: `#include "jj1<letters, digits, _>engine.asc"` (the converter's
/// prefix names it: jj1engine.asc, jj1xengine.asc, ...); as the C++ `JJ1EngineInclude()`
pub fn jj1_engine_include(text: &[u8]) -> Option<String> {
    const HEAD: &[u8] = b"#include \"";
    let mut i = 0;
    while i + HEAD.len() <= text.len() {
        if text[i..].starts_with(HEAD) {
            let start = i + HEAD.len();
            let mut j = start;
            while j < text.len() && (text[j].is_ascii_alphanumeric() || text[j] == b'_') {
                j += 1;
            }
            let name = &text[start..j];
            if name.starts_with(b"jj1") && name.ends_with(b"engine") && text[j..].starts_with(b".asc\"") {
                return Some(format!("{}.asc", String::from_utf8_lossy(name)));
            }
        }
        i += 1;
    }
    None
}

/// Extended: the palette entries the darkness leaves lit in a JJ1
/// conversion's dark copy (`const bool JJ1_DARK = true;`, Lagunicus): the
/// cycled colours' own entries (`JJ1_SLOT`'s values), JJ1's colours that
/// glow in the dark. Other levels: none.
pub fn glow_entries(level_file: &std::path::Path) -> Vec<u8> {
    let Ok(bytes) = std::fs::read(level_file.with_extension("j2as")) else { return Vec::new() };
    let text = String::from_utf8_lossy(&bytes);
    if !text.contains("const bool JJ1_DARK = true;") {
        return Vec::new();
    }
    let Some(rest) = text.split("const array<int> JJ1_SLOT = {").nth(1) else { return Vec::new() };
    let list = rest.split('}').next().unwrap_or("");
    let mut v: Vec<u8> = list.split(',').filter_map(|t| t.trim().parse::<i32>().ok()).filter(|&e| (0..256).contains(&e)).map(|e| e as u8).collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn open(level_file: &std::path::Path, source: &std::path::Path, files: &crate::content::ContentFiles, draws: bool) -> Result<Option<Box<dyn LevelScript>>, String> {
    let r = open_inner(level_file, source, files, draws);
    // the log says which script runs, on which engine, or why none does
    let script = level_file.with_extension("j2as");
    match &r {
        Ok(Some(s)) => eprintln!("level script: {} on the {} engine", script.display(), s.engine()),
        Ok(None) if script.is_file() => eprintln!("level script: {} not run", script.display()),
        Ok(None) => eprintln!("level script: none ({} not found)", script.display()),
        Err(e) => eprintln!("level script: {}: {e}", script.display()),
    }
    r
}

fn open_inner(level_file: &std::path::Path, source: &std::path::Path, files: &crate::content::ContentFiles, draws: bool) -> Result<Option<Box<dyn LevelScript>>, String> {
    let forced = std::env::var("JAZZ2_ANGEL").is_ok_and(|v| v == "1");
    if draws && !forced {
        // the translation leaves the drawing out: a game that is seen runs the script itself (they play the same)
        match angel::host::open(level_file, source, files) {
            Ok(s) => return Ok(s.map(|s| Box::new(s) as Box<dyn LevelScript>)),
            Err(e) => eprintln!("level script: {e}"),
        }
    }
    if !forced {
        match jj1::open(level_file, source, files) {
            Ok(Some(s)) => return Ok(Some(Box::new(s))),
            Ok(None) => return Ok(None),
            Err(e) if !e.contains("only the JJ1") => return Err(e),
            Err(_) => {}
        }
    }
    // like `LevelScriptLoader`, a script that does not compile is logged and the level runs without it
    match angel::host::open(level_file, source, files) {
        Ok(s) => Ok(s.map(|s| Box::new(s) as Box<dyn LevelScript>)),
        Err(e) => {
            eprintln!("level script: {e}\nlevel script: Cannot compile the script. Please correct the code and try again.");
            Ok(None)
        }
    }
}

/// A paragraph of a JJ2+ help page (`jjHELPPARAGRAPH`), as the menu shows it
#[derive(Clone, Debug, Default)]
pub struct HelpParagraph {
    /// the text, recoded from JJ2's formatting
    pub text: String,
    /// the image: one frame, or an animation's frames
    pub frames: Vec<draw::Picture>,
    pub fps: f32,
    /// `HELP::Image`: FLOATLEFT 0, FLOATRIGHT 1, TOPLEFT 2, TOPCENTER 3, TOPRIGHT 4, LEFT 5, RIGHT 6
    pub position: u8,
    /// `STRING::Size`: MEDIUM 0, SMALL 1, LARGE 2
    pub size: u8,
    /// `STRING::Alignment`: DEFAULT 0, LEFT 1, CENTER 2, RIGHT 3
    pub align: u8,
}

/// A JJ2+ help page (`jjHELPPAGE`)
#[derive(Clone, Debug, Default)]
pub struct HelpPage {
    pub title: String,
    pub paragraphs: Vec<HelpParagraph>,
}

/// Extended's own default help page of a game mode (JJ2+'s defaults are its own text): its tag (as JJ2+ tags its
/// game mode pages), title and text. The same table as the C++'s `MakeDefaultHelpPage()`
pub fn default_help(game_mode: i32, custom_mode: i32) -> (&'static str, &'static str, &'static str) {
    const CUSTOMS: [(i32, &str, &str, &str); 11] = [
        (1, "rt", "Roast Tag", "Roast the player who is \"it\" to become it yourself; only roasts as it score."),
        (2, "lrs", "Last Rabbit Standing", "Everyone starts with a few lives. Lose them all and you are out; the last one left wins."),
        (3, "xlrs", "Extended Last Rabbit Standing", "Last Rabbit Standing, but roasting other players wins back lives."),
        (4, "pest", "Pestilence", "Roasted players turn into frogs that spread the plague; stay a rabbit the longest."),
        (11, "tb", "Team Battle", "Two teams roast each other; every roast counts for the team."),
        (12, "jb", "Jailbreak", "Roasted players go to the other team's jail; free them by touching the jail, and jail the whole other team to win."),
        (13, "dctf", "Domination Capture the Flag", "Capture the flag, but holding the flag base counts as well."),
        (14, "fr", "Flag Run", "Carry the flag to the goal for your team."),
        (15, "tlrs", "Team Last Rabbit Standing", "Last Rabbit Standing with teams: the last team with a rabbit left wins."),
        (16, "dom", "Domination", "Hold the control points for your team; the longer you hold them, the more you score."),
        (17, "head", "Head Hunters", "Roasted players drop heads; pick them up and bring them in to score."),
    ];
    if let Some(&(_, tag, title, text)) = CUSTOMS.iter().find(|c| c.0 == custom_mode) {
        return (tag, title, text);
    }
    // (GAME::Mode: SP 0, COOP 1, BATTLE 2, RACE 3, TREASURE 4, CTF 5)
    match game_mode {
        1 => ("sp", "Cooperative", "Play the level together: find the exit at the end of it. Players roasted come back at the last checkpoint."),
        2 => ("battle", "Battle", "Roast the other players. Each roast scores a point; the first to the score limit wins."),
        5 => ("ctf", "Capture the Flag", "Take the other team's flag to your own base while your flag is at home to score for your team."),
        4 => ("treasure", "Treasure Hunt", "Collect the gems, then reach the exit with enough of them. Roasted players drop the gems they carry."),
        3 => ("race", "Race", "Run the course: pass every checkpoint and cross the line; the most laps wins."),
        _ => ("sp", "Single Player", "Find the exit at the end of the level. Gems and coins score points, carrots heal, and the weapons' ammo makes your blaster stronger."),
    }
}

impl Level {
    /// The in-game menu's Help: `None` without a script (no Help then)
    pub fn help_pages(&mut self) -> Option<Vec<HelpPage>> {
        let mut host = self.script.take()?;
        let pages = host.script.help_pages(self);
        self.script = Some(host);
        Some(pages)
    }

    /// Whether the level has a script, and so JJ2+'s Help
    pub fn has_help(&self) -> bool {
        self.script.is_some()
    }
}

/// `LevelScriptLoader`'s state around the script: `_onLevelUpdateLastFrame` and `_gameTicks` (`jjGameTicks`, the
/// ticks run so far: 0 at the level's load, 1 in the first `onMain()`, as in JJ2+)
pub struct ScriptHost {
    pub script: Box<dyn LevelScript>,
    pub last_frame: i32,
    pub game_ticks: i32,
}

impl ScriptHost {
    pub fn new(script: Box<dyn LevelScript>) -> Self {
        ScriptHost { script, last_frame: -1, game_ticks: 0 }
    }
}

impl Level {
    /// Installs a script and runs its `onLevelLoad()`
    pub fn load_script(&mut self, script: Box<dyn LevelScript>) {
        let mut host = ScriptHost::new(script);
        host.script.on_level_load(self);
        self.script = Some(host);
        self.has_script = true;
        self.flush_script_events();
    }

    /// Runs one of the script's drawing hooks ([`LevelScript::on_draw`])
    pub fn script_canvas(&mut self, hook: draw::Hook) -> Option<(bool, Vec<draw::Draw>)> {
        let mut host = self.script.take()?;
        let r = host.script.on_draw(self, hook, host.game_ticks);
        self.script = Some(host);
        self.flush_script_events();
        r
    }

    /// The script takes a player's shot hitting a script object ([`LevelScript::shot_hit`]); false leaves it to the
    /// engine
    pub fn script_shot_hit(&mut self, obj: &mut object::JjObj, shot: &mut crate::actors::DynActor) -> bool {
        let Some(mut host) = self.script.take() else { return false };
        let r = host.script.shot_hit(self, obj, shot, host.game_ticks);
        self.script = Some(host);
        self.flush_script_events();
        match r {
            Some(ends) => {
                if ends && shot.health() > 0 {
                    crate::actors::decrease_health(shot, self, i32::MAX, None);
                }
                true
            }
            None => false,
        }
    }

    /// `LevelScriptLoader::OnLevelUpdate()`, the legacy context
    pub fn update_script(&mut self, time_mult: f32) {
        let Some(mut host) = self.script.take() else { return };
        // Extended: what scripts drew last frame goes, they draw it again if it is still there
        // (`ClearScriptSprites()` before `OnLevelUpdate()`)
        self.script_draws.clear();
        let current = (self.elapsed_frames * (70.0f32 / 60.0f32)) as i32;
        while host.last_frame <= current {
            host.game_ticks += 1;
            // Extended: the water moves at the start of the tick
            self.advance_water_to(host.last_frame);
            // JJ2 runs the objects first in a tick (they see its jjGameTicks before onMain() does), so one made in
            // onMain() starts in the next tick
            self.script = Some(host);
            self.tick_script_objects();
            host = self.script.take().expect("the script host");
            host.script.before_tick(self, host.game_ticks);
            let ticks = host.game_ticks;
            for i in 0..self.players.len() {
                host.script.on_player_input(self, i, ticks);
            }
            // as JJ2+ 6.6d (st181): onPlayer() for each player, then onMain()
            for i in 0..self.players.len() {
                host.script.on_player(self, i, ticks);
            }
            host.script.on_main(self, ticks);
            host.script.after_tick(self, ticks);
            host.last_frame += 1;
        }
        host.script.on_frame_end(self, host.game_ticks, time_mult);
        self.script = Some(host);
        self.flush_script_events();
    }

    /// Tells the script; while it runs (its own call made this happen) the event waits until the call is over
    pub fn script_event(&mut self, event: ScriptEvent, me: Option<&mut crate::actors::player::Player>) {
        match self.script.take() {
            Some(mut host) => {
                if event == ScriptEvent::Reload {
                    // as JJ2+ (st136): the hooks go on running through a death, jjGameTicks counting on. The level's
                    // frames went back to the checkpoint, which the ticks are worked out from: the next tick (and the
                    // water's) is moved back with them, else no onMain()/onPlayer() would run until they caught up
                    let next = (self.elapsed_frames * (70.0f32 / 60.0f32)) as i32 + 1;
                    if host.last_frame > next {
                        self.water_tick -= host.last_frame - next;
                        host.last_frame = next;
                    }
                }
                host.script.on_event(self, &event, host.game_ticks, me);
                self.script = Some(host);
                self.flush_script_events();
            }
            None if self.has_script => self.script_events.push(event),
            None => {}
        }
    }

    fn flush_script_events(&mut self) {
        // (an event may cause another: a script that kills the player in onRoast() does not go on forever)
        for _ in 0..16 {
            if self.script_events.is_empty() {
                return;
            }
            for e in std::mem::take(&mut self.script_events) {
                self.script_event(e, None);
            }
        }
        self.script_events.clear();
    }
}
