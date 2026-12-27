//! `GameEventHandler::ChangeLevel()`'s routing and the episode progress it saves (`SaveEpisodeEnd()`,
//! `SaveEpisodeContinue()`)

use crate::prefs::{opt, EpisodeContinue, EpisodeState, Prefs, EPISODE_CHEATS_USED, EPISODE_COMPLETED};
use jazz2_core::content::episode::read_episode_file;
use jazz2_core::content::level::GameDifficulty;
use jazz2_core::content::ContentPaths;
use jazz2_core::game::LevelInit;

/// Where a level change goes
pub enum Target {
    /// the main menu (no next level, the game over, the end of the last episode)
    Menu,
    Level(LevelInit),
    /// `HandleEndOfGame()`: the main menu, with the run in the highscores when it has a table there
    EndOfGame { init: LevelInit, last_episode: String, player_died: bool },
    /// `:credits`: the ending cinematic, then `HandleEndOfGame()`
    Ending { init: LevelInit, last_episode: String },
}

/// `ContentResolver::GetEpisode()` (without the images)
pub(crate) fn episode(paths: &ContentPaths, name: &str) -> Option<jazz2_core::content::episode::Episode> {
    [&paths.content, &paths.cache]
        .iter()
        .find_map(|d| read_episode_file(&d.join("Episodes").join(format!("{name}.j2e")), false))
}

fn difficulty_bits(d: GameDifficulty) -> u8 {
    match d {
        GameDifficulty::Easy => 1,
        GameDifficulty::Normal => 2,
        GameDifficulty::Hard => 3,
    }
}

fn save(prefs: &mut Prefs) {
    if let Err(e) = prefs.save() {
        eprintln!("saving the config: {e}");
    }
}

/// `ChangeLevel()`: `init.level_name` is the target as the level gave it; `last_episode` is the episode of the
/// level that ended
pub fn route(prefs: &mut Prefs, paths: &ContentPaths, mut init: LevelInit, last_episode: &str) -> Target {
    let (episode_name, level) = match init.level_name.split_once('/') {
        Some((e, l)) => (e.to_string(), l.to_string()),
        None => (String::new(), init.level_name.clone()),
    };
    eprintln!("level change: to \"{}\" (last episode \"{last_episode}\")", init.level_name);
    if level == ":gameover" {
        return Target::EndOfGame { init, last_episode: last_episode.to_string(), player_died: true };
    }
    if init.level_name.is_empty() || init.level_name == "-" {
        return Target::Menu;
    }
    if level == ":end" || level == ":credits" {
        save_episode_end(prefs, &init, last_episode);
        if level == ":end" {
            // on into the next episode, when there is one
            if let Some(next) = episode(paths, last_episode).map(|e| e.next_episode).filter(|n| !n.is_empty()) {
                if let Some(e) = episode(paths, &next) {
                    init.level_name = format!("{next}/{}", e.first_level);
                    return Target::Level(init);
                }
            }
        }
        if level == ":credits" {
            return Target::Ending { init, last_episode: last_episode.to_string() };
        }
        return Target::EndOfGame { init, last_episode: last_episode.to_string(), player_died: false };
    }
    save_episode_continue(prefs, paths, &init, &episode_name, &level);
    Target::Level(init)
}

/// `SaveEpisodeEnd()`
fn save_episode_end(prefs: &mut Prefs, init: &LevelInit, last_episode: &str) {
    if last_episode.is_empty() || last_episode == "unknown" {
        return;
    }
    prefs.episode_continue.remove(last_episode);
    let players = init.players.len();
    if let Some(first) = init.players.first() {
        let prev = prefs.episode_end(last_episode);
        let overwrite = match prev {
            None => true,
            Some(p) => match prefs.overwrite_episode_end {
                1 => players == 1 && !init.cheats_used,
                2 => players == 1 && !init.cheats_used && first.score >= p.score,
                _ => players == 1,
            },
        };
        if overwrite {
            let st = EpisodeState {
                flags: EPISODE_COMPLETED | if init.cheats_used { EPISODE_CHEATS_USED } else { 0 },
                lives: first.lives,
                elapsed_ms: init.elapsed_ms,
                score: first.score,
                gems: first.gems,
                ammo: first.ammo,
                weapon_upgrades: first.weapon_upgrades,
                ..Default::default()
            };
            prefs.episode_end.insert(last_episode.to_string(), st);
        }
    }
    save(prefs);
}

/// `SaveEpisodeContinue()`
fn save_episode_continue(prefs: &mut Prefs, paths: &ContentPaths, init: &LevelInit, episode_name: &str, level: &str) {
    if episode_name == "unknown" || init.level_name == "prince/trainer" {
        return;
    }
    let Some(e) = episode(paths, episode_name) else { return };
    if e.first_level == level {
        return;
    }
    if init.players.len() == 1 {
        let first = &init.players[0];
        let state = EpisodeState {
            flags: if init.cheats_used { EPISODE_CHEATS_USED } else { 0 },
            elapsed_ms: init.elapsed_ms,
            difficulty_and_player_type: (difficulty_bits(init.difficulty) & 0x0f) | ((first.ty & 0x0f) << 4),
            lives: first.lives,
            score: first.score,
            gems: first.gems,
            ammo: first.ammo,
            weapon_upgrades: first.weapon_upgrades,
            ..Default::default()
        };
        prefs.episode_continue.insert(episode_name.to_string(), EpisodeContinue { level_name: level.to_string(), state });
        prefs.set(opt::TUTORIAL_COMPLETED, true);
        save(prefs);
    } else if !prefs.has(opt::TUTORIAL_COMPLETED) {
        prefs.set(opt::TUTORIAL_COMPLETED, true);
        save(prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jazz2_core::actors::player::PlayerCarryOver;

    fn init(name: &str) -> LevelInit {
        let mut p = PlayerCarryOver::new_game(2);
        p.score = 1234;
        LevelInit { level_name: name.into(), last_exit_type: 1, players: vec![p], difficulty: GameDifficulty::Hard, is_reforged: true, cheats_used: false, elapsed_ms: 0 }
    }

    #[test]
    fn routing() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        if !dir.join("Cache/Episodes/prince.j2e").is_file() {
            return;
        }
        let paths = ContentPaths::portable(&dir);
        let tmp = std::env::temp_dir().join(format!("jazz2-flow-test-{}", std::process::id()));
        let mut prefs = Prefs::defaults(tmp.join("Jazz2.config"));
        assert!(matches!(route(&mut prefs, &paths, init(":gameover"), "prince"), Target::EndOfGame { player_died: true, .. }));
        assert!(matches!(route(&mut prefs, &paths, init("-"), "prince"), Target::Menu));
        // a level inside the episode: on, and the episode can be continued from it
        let Target::Level(i) = route(&mut prefs, &paths, init("prince/02_castle1n"), "prince") else { panic!() };
        assert_eq!(i.level_name, "prince/02_castle1n");
        let c = prefs.episode_continue("prince").expect("continue saved");
        assert_eq!(c.level_name, "02_castle1n");
        assert_eq!(c.state.difficulty_and_player_type, 3 | (2 << 4));
        assert_eq!(c.state.score, 1234);
        assert!(prefs.has(opt::TUTORIAL_COMPLETED));
        // the first level is not a continue point
        prefs.episode_continue.clear();
        let _ = route(&mut prefs, &paths, init("prince/01_castle1"), "");
        assert!(prefs.episode_continue("prince").is_none());
        // the end: completed, the continue gone, on into the next episode
        let _ = route(&mut prefs, &paths, init("prince/02_castle1n"), "prince");
        let Target::Level(i) = route(&mut prefs, &paths, init("prince/:end"), "prince") else { panic!() };
        assert_eq!(i.level_name, "rescue/01_colon1");
        assert!(prefs.episode_continue("prince").is_none());
        let e = prefs.episode_end("prince").expect("end saved");
        assert_eq!((e.flags, e.score), (EPISODE_COMPLETED, 1234));
        // the end of an episode with no next one: the menu
        assert!(matches!(route(&mut prefs, &paths, init("secretf/:end"), "secretf"), Target::EndOfGame { player_died: false, .. }));
        assert!(prefs.episode_end("secretf").is_some());
        // the credits: the ending cinematic (and the episode saved as completed)
        assert!(matches!(route(&mut prefs, &paths, init("monk/:credits"), "monk"), Target::Ending { .. }));
        assert!(prefs.episode_end("monk").is_some());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
