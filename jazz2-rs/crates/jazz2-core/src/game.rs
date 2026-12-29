//! Starting a level as `GameEventHandler::SetLevelHandler()` and `LevelHandler::Initialize()` do: the level and
//! its tile sets, the players with what they carry over, the level's script; and the step to the next level
//! (`PrepareNextLevelInitialization()`). Shared by the lockstep runs and the windowed game.

use crate::actors::player::{Player, PlayerCarryOver};
use crate::content::level::GameDifficulty;
use crate::content::metadata::Resources;
use crate::content::ContentFiles;
use crate::level::Level;
use crate::random::{RandomGenerator, DEFAULT_INIT_SEQUENCE, DEFAULT_INIT_STATE};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// What one level hands the next (`LevelInitialization`)
#[derive(Clone, Debug)]
pub struct LevelInit {
    pub level_name: String,
    /// `LastExitType` (`ExitType`)
    pub last_exit_type: u8,
    pub players: Vec<PlayerCarryOver>,
    /// `Difficulty`: which events the level spawns (`jjDifficulty`)
    pub difficulty: GameDifficulty,
    /// `IsReforged` (`PreferencesCache::EnableReforgedGameplay` when the game started; kept from level to level)
    pub is_reforged: bool,
    /// `CheatsUsed` (the port has no cheats; set when the episode before wasn't completed)
    pub cheats_used: bool,
    /// `ElapsedMilliseconds`: the play time of the run so far
    pub elapsed_ms: u64,
}

impl LevelInit {
    /// A new game in `level_name` with one player of type `ty`. Extended: JAZZ2_REFORGED=0 starts it with the
    /// non-Reforged movement (tests, as C++ `/level` does)
    pub fn new_game(level_name: &str, ty: u8) -> Self {
        LevelInit {
            level_name: level_name.to_string(),
            last_exit_type: 0,
            players: vec![PlayerCarryOver::new_game(ty)],
            difficulty: GameDifficulty::Normal,
            is_reforged: std::env::var("JAZZ2_REFORGED").map_or(true, |v| !v.starts_with('0')),
            cheats_used: false,
            elapsed_ms: 0,
        }
    }
}

/// The generator of a headless run with `JAZZ2_SEED=1` and a fresh config: `PreferencesCache::Initialize()` makes
/// the player's and the server's UUIDs, two draws each
pub fn seeded_rng() -> RandomGenerator {
    let mut r = RandomGenerator::new(DEFAULT_INIT_STATE ^ 1, DEFAULT_INIT_SEQUENCE);
    for _ in 0..4 {
        r.next_u32();
    }
    r
}

/// Loads levels from a game folder (a clone shares the files and the resource cache)
#[derive(Clone)]
pub struct LevelLoader {
    pub files: &'static ContentFiles,
    /// a game that is drawn: the scripts' drawing is kept (not for headless runs)
    pub draws: bool,
    pub resources: Rc<RefCell<Resources<'static>>>,
    /// where the levels' scripts look for their includes (`Source/`)
    pub source_dir: PathBuf,
    /// only these event types spawn (`JAZZ2_EVENTS`); `None`: all ported ones; empty: none
    pub only_events: Option<Vec<u16>>,
    /// the view the levels are played in, which their scripts see from `onLevelLoad()` on (JJ2+ has its screen
    /// before the level loads); (0, 0) for none
    pub view_size: (i32, i32),
}

impl LevelLoader {
    /// `files` lives as long as the program (it is leaked)
    pub fn new(dir: &std::path::Path, keep_pixels: bool) -> Self {
        let files: &'static ContentFiles = Box::leak(Box::new(ContentFiles::new(crate::content::ContentPaths::portable(dir))));
        let mut res = Resources::new(files);
        res.keep_pixels = keep_pixels;
        LevelLoader { files, draws: keep_pixels, resources: Rc::new(RefCell::new(res)), source_dir: dir.join("Source"), only_events: None, view_size: (0, 0) }
    }

    /// The level with its tile map, events and bounds, before anything runs (`seed_xor` changes the generator's
    /// start for the dumps)
    pub fn runtime_level(&self, name: &str, seed_xor: u64) -> Result<Level, String> {
        self.runtime_level_at(name, seed_xor, GameDifficulty::Normal)
    }

    /// [`LevelLoader::runtime_level`] at a difficulty
    pub fn runtime_level_at(&self, name: &str, seed_xor: u64, difficulty: GameDifficulty) -> Result<Level, String> {
        let paths = &self.files.paths;
        let l = paths.load_level(name, difficulty).map_err(|e| e.to_string())?;
        let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
        let extra = l
            .extra_tilesets
            .iter()
            .map(|e| {
                let mut t = paths.load_tileset(&e.name).ok()?;
                t.remap = e.palette_remapping.clone().filter(|m| m.len() == 256);
                Some(t)
            })
            .collect();
        let mut tm = crate::tiles::TileMap::new(&l, t, extra);
        crate::content::dump::apply_mask_overrides(&l, &mut tm);
        for (id, px) in &l.overridden_diffuse {
            tm.paint_tile(*id as i32, px);
        }
        let rng = RandomGenerator::new(DEFAULT_INIT_STATE ^ seed_xor, DEFAULT_INIT_SEQUENCE);
        let mut lvl = Level::new(tm, l.events.clone(), rng, 0.3, l.water_level as f32);
        lvl.level_name = name.to_string();
        lvl.palette = lvl.tile_map.tile_sets.first().and_then(|p| p.data.as_ref()).map_or(Vec::new(), |t| t.palette.iter().map(|c| [*c as u8, (c >> 8) as u8, (c >> 16) as u8]).collect());
        lvl.display_name = l.display_name.clone();
        lvl.tileset_name = l.default_tileset.clone();
        lvl.level_texts = l.level_texts.clone();
        lvl.mlle_weapons = l.mlle_weapons.clone();
        lvl.original = l.original.clone();
        lvl.default_next_level = l.next_level.clone();
        lvl.default_secret_level = l.secret_level.clone();
        lvl.music_path = l.music_path.clone();
        lvl.default_ambient_light = ((l.ambient_color >> 24) & 0xff) as f32 / 255.0;
        lvl.ambient_color = [(l.ambient_color & 0xff) as f32 / 255.0, ((l.ambient_color >> 8) & 0xff) as f32 / 255.0, ((l.ambient_color >> 16) & 0xff) as f32 / 255.0];
        lvl.ambient_light_target = lvl.default_ambient_light;
        lvl.difficulty = match difficulty {
            GameDifficulty::Easy => 0,
            GameDifficulty::Normal => 1,
            GameDifficulty::Hard => 2,
        };
        Ok(lvl)
    }

    /// `LevelHandler::Initialize()` and `SpawnPlayers()`: the generator and the frame count go on from the level
    /// before (`frame`), the players get what they carry over, then the level's script loads
    pub fn start(&self, init: &LevelInit, rng: RandomGenerator, frame: i32) -> Result<Level, String> {
        let name = init.level_name.as_str();
        let mut lvl = self.runtime_level_at(name, 0, init.difficulty)?;
        lvl.rng = rng;
        lvl.test_frame = frame;
        lvl.set_reforged(init.is_reforged);
        lvl.cheats_used = init.cheats_used;
        lvl.game_modes = crate::level::game_modes_for_level();
        if lvl.has_mode(crate::level::game_mode::UNDERWATER) {
            // the underwater mode floods the whole level (and keeps it flooded, see `begin_frame()`)
            lvl.water_level = 0.0;
        }
        lvl.elapsed_ms_begin = init.elapsed_ms;
        self.attach(&mut lvl);
        let script = crate::script::open(&self.files.paths.level_file(name), &self.source_dir, self.files, self.draws)?;
        lvl.glow_entries = crate::script::glow_entries(&self.files.paths.level_file(name));
        // Extended: the script's files may also lie next to it (`SetScriptDir()`)
        lvl.sound.level_dir = script.as_ref().and_then(|_| self.files.paths.level_file(name).parent().map(|d| d.to_path_buf()));
        // Extended: JJ2+ mode (a JJ2+ script, not a JJ1 conversion's) plays with JJ2's spawn protection, whatever the
        // options say
        if script.is_some() && !crate::script::is_jj1_conversion(&self.files.paths.level_file(name)) {
            lvl.game_modes |= crate::level::game_mode::SPAWN_PROTECTION;
        }
        let count = init.players.len() as i32;
        for (i, c) in init.players.iter().enumerate() {
            let i = i as i32;
            let mut pos = lvl.spawn_position(c.ty as i32);
            if pos.0 < 0.0 && pos.1 < 0.0 {
                pos = lvl.spawn_position(1);
                // Extended: online, a multiplayer start point
                if pos.0 < 0.0 && pos.1 < 0.0 && crate::level::multiplayer_spawns() && !lvl.events.mp_spawn_points.is_empty() {
                    let n = lvl.events.mp_spawn_points.len() as u32;
                    pos = lvl.events.mp_spawn_points[lvl.rng.next_range(0, n) as usize];
                }
                // no start position: the level runs without that player (as the C++ does)
                if pos.0 < 0.0 && pos.1 < 0.0 {
                    continue;
                }
            }
            let at = (pos.0 as i32 + i * 10 - (count - 1) * 5, pos.1 as i32 - i * 20 + (count - 1) * 5, 0);
            let id = Player::spawn(&mut lvl, c.ty, i as usize, at);
            if let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                p.receive_level_carry_over(init.last_exit_type, c);
            }
        }
        // OnInitialized() after SpawnPlayers(): the level's script, onLevelLoad()
        lvl.view_size = self.view_size;
        if let Some(s) = script {
            lvl.load_script(s);
        }
        Ok(lvl)
    }

    /// `LevelHandler::Initialize(Stream&)`: a level resumed from its saved checkpoint (`crate::resume`); the
    /// generator and the frame count go on as in `start()`
    pub fn resume(&self, st: &crate::resume::ResumeState, rng: RandomGenerator, frame: i32) -> Result<Level, String> {
        let name = st.level_name.as_str();
        let mut lvl = self.runtime_level_at(name, 0, st.difficulty())?;
        lvl.rng = rng;
        lvl.test_frame = frame;
        lvl.set_reforged(st.is_reforged);
        lvl.cheats_used = st.cheats_used;
        lvl.game_modes = crate::level::game_modes_for_level();
        lvl.elapsed_ms_begin = st.elapsed_ms_begin;
        lvl.checkpoint_frames = st.checkpoint_frames;
        self.attach(&mut lvl);
        let script = crate::script::open(&self.files.paths.level_file(name), &self.source_dir, self.files, self.draws)?;
        lvl.glow_entries = crate::script::glow_entries(&self.files.paths.level_file(name));
        // Extended: the script's files may also lie next to it (`SetScriptDir()`)
        lvl.sound.level_dir = script.as_ref().and_then(|_| self.files.paths.level_file(name).parent().map(|d| d.to_path_buf()));
        // Extended: JJ2+ mode (a JJ2+ script, not a JJ1 conversion's) plays with JJ2's spawn protection, whatever the
        // options say
        if script.is_some() && !crate::script::is_jj1_conversion(&self.files.paths.level_file(name)) {
            lvl.game_modes |= crate::level::game_mode::SPAWN_PROTECTION;
        }
        st.apply(&mut lvl);
        lvl.view_size = self.view_size;
        if let Some(s) = script {
            lvl.load_script(s);
        }
        // last, so the ambient light's transition is skipped
        lvl.elapsed_frames = lvl.checkpoint_frames;
        Ok(lvl)
    }

    /// The metadata loader and the event spawner of a level being started
    fn attach(&self, lvl: &mut Level) {
        // `OpenScriptFile()`: `Content/`, then `Source/`
        lvl.script_drawing = self.draws;
        lvl.sound.script_dirs = vec![self.files.paths.content.clone(), self.source_dir.clone()];
        let res = self.resources.clone();
        lvl.metadata_loader = Some(Box::new(move |p| res.borrow_mut().metadata(p)));
        let only = self.only_events.clone();
        lvl.spawner = Some(Box::new(move |level, d| {
            if let Some(only) = &only {
                if only.is_empty() || !only.contains(&d.ty.0) {
                    return None;
                }
            }
            crate::actors::create_event_actor(level, d)
        }));
    }
}

/// `PrepareNextLevelInitialization()` once `level_change` is set: `None` when the game goes to the menu, the end
/// of an episode or the credits (`-` or a `:` target)
pub fn next_level_init(lvl: &mut Level) -> Option<LevelInit> {
    pending_level_change(lvl).filter(|i| i.level_name != "-" && !i.level_name.contains(':'))
}

/// The level change as `GameEventHandler::ChangeLevel()` gets it, whatever the target: `episode/level`,
/// `episode/:end`, `episode/:credits`, `:gameover` or `-` (none), with the players' carry-overs
pub fn pending_level_change(lvl: &mut Level) -> Option<LevelInit> {
    let change = lvl.level_change.clone()?;
    let next = change.rsplit_once(' ').map(|(n, _)| n.to_string()).unwrap_or_default();
    let players = lvl
        .players
        .clone()
        .into_iter()
        .filter_map(|id| lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()).map(|p| p.prepare_level_carry_over()))
        .collect();
    let difficulty = match lvl.difficulty {
        0 => GameDifficulty::Easy,
        2 => GameDifficulty::Hard,
        _ => GameDifficulty::Normal,
    };
    // `_elapsedMillisecondsBegin + _elapsedFrames * FrameTimer::SecondsPerFrame * 1000`
    let elapsed_ms = lvl.elapsed_ms_begin + (lvl.elapsed_frames * (1.0f32 / 60.0) * 1000.0) as u64;
    Some(LevelInit {
        level_name: next,
        last_exit_type: lvl.next_level_type,
        players,
        difficulty,
        is_reforged: lvl.is_reforged,
        cheats_used: lvl.cheats_used,
        elapsed_ms,
    })
}
