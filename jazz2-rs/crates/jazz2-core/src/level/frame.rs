//! A level's frame as `LevelHandler` runs it headless (`OnBeginFrame()`, the scene update, `OnEndFrame()`),
//! with the test harness's scripted input (`JAZZ2_INPUT`) and its trace (`JAZZ2_TRACE`, `JAZZ2_TRACE_BITS`).

use super::{action, Level};
use crate::actors::Vec2;
use std::fmt::Write;

/// The `JAZZ2_INPUT` script: `FROM TO action[,action...]` lines (inclusive frames) and `@ FRAME X Y` warps
#[derive(Clone, Debug, Default)]
pub struct TestInput {
    pub spans: Vec<(i32, i32, u64)>,
    pub warps: Vec<(i32, f32, f32)>,
    /// `@0 FRAME X Y` (port only, for studies): a warp that also stops the player and clears hurt state
    pub still_warps: Vec<(i32, f32, f32)>,
    /// `+ FRAME WEAPON COUNT [UPGRADE]`: player 1 gets ammo (and an upgrade) at that frame
    pub gives: Vec<(i32, i32, i32, i32)>,
    /// `JAZZ2_GOD`: player 1 cannot be hurt
    pub god: bool,
    /// The windowed game's `RequiredMovement` for player 1 this frame (a gamepad's stick; none: from the actions)
    pub live_movement: Option<Vec2>,
}

impl TestInput {
    /// The harness's parser (`TestHarness::Load()`): unknown words are ignored, `#` starts a comment line
    pub fn parse(text: &str) -> Self {
        let mut input = TestInput::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("@0 ") {
                let w: Vec<f32> = rest.split_whitespace().filter_map(|t| t.parse().ok()).collect();
                if w.len() == 3 {
                    input.still_warps.push((w[0] as i32, w[1], w[2]));
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix('@') {
                let w: Vec<&str> = rest.split_whitespace().collect();
                if let (Some(f), Some(x), Some(y)) = (w.first(), w.get(1), w.get(2)) {
                    if let (Ok(f), Ok(x), Ok(y)) = (f.parse(), x.parse(), y.parse()) {
                        input.warps.push((f, x, y));
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix('+') {
                // sscanf("%d %d %d %d"): at least three numbers
                let n: Vec<i32> = rest.split_whitespace().map_while(|t| t.parse().ok()).collect();
                if n.len() >= 3 {
                    input.gives.push((n[0], n[1], n[2], n.get(3).copied().unwrap_or(0)));
                }
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            let w: Vec<&str> = line.split_whitespace().collect();
            let (Some(from), Some(to), Some(acts)) = (w.first(), w.get(1), w.get(2)) else { continue };
            let (Ok(from), Ok(to)) = (from.parse::<i32>(), to.parse::<i32>()) else { continue };
            let mut bits = 0u64;
            for t in acts.split(',') {
                // (the port's own: "pad_ACTION" presses it on a gamepad, which sets the bit 32 up as well)
                let (t, pad) = match t.strip_prefix("pad_") {
                    Some(t) => (t, true),
                    None => (t, false),
                };
                let a = match t {
                    "left" => action::LEFT,
                    "right" => action::RIGHT,
                    "up" => action::UP,
                    "down" => action::DOWN,
                    "fire" => action::FIRE,
                    "jump" => action::JUMP,
                    "run" => action::RUN,
                    "weapon" => action::CHANGE_WEAPON,
                    "buttstomp" => action::BUTTSTOMP,
                    // "switch0".."switch9": the weapon keys
                    _ => match t.strip_prefix("switch").and_then(|d| d.parse::<u32>().ok()).filter(|&d| d <= 9 && t.len() == 7) {
                        Some(d) => action::SWITCH_TO_BLASTER + d,
                        None => continue,
                    },
                };
                bits |= 1 << a;
                if pad {
                    bits |= 1 << (32 + a);
                }
            }
            input.spans.push((from, to, bits));
        }
        input
    }

    /// `TestHarness::ActionsAt(frame)`
    pub fn actions_at(&self, frame: i32) -> u64 {
        self.spans.iter().filter(|s| s.0 <= frame && frame <= s.1).fold(0, |a, s| a | s.2)
    }
}

impl Level {
    /// `OnBeginFrame()` headless: the frame counter, the input, the events around the players
    pub fn begin_frame(&mut self, input: &TestInput, time_mult: f32) {
        self.test_frame += 1;
        // Extended: whatever moved the water (an event, a script), the underwater mode floods the level again
        if self.has_mode(super::game_mode::UNDERWATER) {
            self.water_level = 0.0;
            self.water_target = None;
        }
        // UpdatePressedActions(): no keyboard or gamepad headless, only the script
        for (i, inp) in self.inputs.iter_mut().enumerate() {
            // Extended: an online server's remote players: the server keeps their keys (`PressedKeys`)
            if self.online_server && i > 0 {
                continue;
            }
            inp.pressed_last = inp.pressed;
            inp.pressed = if i == 0 { input.actions_at(self.test_frame) } else { 0 };
            inp.movement = Vec2::default();
        }
        // "@ FRAME X Y": player 1 warps (WarpToPosition(pos, WarpFlags::Fast))
        let warps: Vec<(f32, f32, bool)> = input.warps.iter().filter(|w| w.0 == self.test_frame).map(|w| (w.1, w.2, false))
            .chain(input.still_warps.iter().filter(|w| w.0 == self.test_frame).map(|w| (w.1, w.2, true))).collect();
        for (x, y, still) in warps {
            if let Some(&id) = self.players.first() {
                if let Some(mut p) = self.take_actor(id) {
                    if let Some(pl) = p.as_any().downcast_mut::<crate::actors::player::Player>() {
                        pl.warp_to_position_fast(self, Vec2::new(x, y));
                        if still {
                            pl.study_reset();
                        }
                    }
                    self.put_actor(id, p);
                }
            }
        }
        // "+ FRAME WEAPON COUNT [UPGRADE]": player 1 gets ammo
        let prefs = self.prefs;
        let gives: Vec<(i32, i32, i32)> = input.gives.iter().filter(|g| g.0 == self.test_frame).map(|g| (g.1, g.2, g.3)).collect();
        for (w, count, up) in gives {
            if let Some(p) = self.players.first().copied().and_then(|id| self.actor(id)).and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) {
                p.add_ammo(w as usize, count as i16, &prefs);
                if up != 0 {
                    p.add_weapon_upgrade(w as usize, up as u8);
                }
            }
        }
        // JAZZ2_GOD: player 1 stays invulnerable
        if input.god {
            if let Some(p) = self.players.first().copied().and_then(|id| self.actor(id)).and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) {
                p.set_invulnerability(10.0, crate::actors::player::InvulnerableType::Transient);
            }
        }
        let a = self.inputs[0].pressed;
        let m = &mut self.inputs[0].movement;
        if a & (1 << action::RIGHT) != 0 {
            m.x = 1.0;
        } else if a & (1 << action::LEFT) != 0 {
            m.x = -1.0;
        }
        if a & (1 << action::DOWN) != 0 {
            m.y = 1.0;
        } else if a & (1 << action::UP) != 0 {
            m.y = -1.0;
        }
        if let Some(live) = input.live_movement {
            *m = live;
        }
        if self.next_level_type != super::exit_type::NONE {
            self.next_level_time -= time_mult;
            self.process_queued_next_level();
        }
        // ProcessEvents()
        let positions: Vec<Vec2> = self.players.clone().into_iter().map(|id| self.actor(id).map_or(Vec2::default(), |p| p.base().pos)).collect();
        if self.online_server {
            self.process_pickup_respawns(&positions, time_mult);
        }
        self.process_events_at(&positions, time_mult);
        // ProcessWeather() makes particles only when drawing
        if let Some(b) = self.active_boss {
            if self.actor(b).map_or(0, |a| a.health()) <= 0 {
                self.set_active_boss(None);
                self.begin_level_change(None, super::exit_type::BOSS, "");
            }
        }
        self.update_script(time_mult);
        // Extended: the water moves for this frame's JJ2 ticks that no script loop has moved it for
        self.advance_water_to((self.elapsed_frames * (70.0f32 / 60.0f32)) as i32);
    }

    /// `BeginLevelChange(initiator, exitType, nextLevel)`; `me` is the player asking, out of its slot
    pub fn begin_level_change(&mut self, mut me: Option<&mut crate::actors::player::Player>, exit_type: u8, next_level: &str) {
        use super::exit_type as et;
        if self.next_level_type != et::NONE {
            return;
        }
        // a server's game mode decides what the exit means
        if self.server.is_some() && !self.with_server(|s, l| s.begin_level_change(l, me.as_deref_mut(), exit_type, next_level)).unwrap_or(true) {
            return;
        }
        self.next_level_name = next_level.to_string();
        self.next_level_type = exit_type;
        self.next_level_time = if exit_type & et::FAST_TRANSITION != 0 {
            let masked = exit_type & et::TYPE_MASK;
            if masked == et::WARP || masked == et::BONUS || masked == et::BOSS { 70.0 } else { 0.0 }
        } else {
            // (the HUD fades out and the music stops: drawing and sound only)
            360.0
        };
        self.for_each_player(me.as_deref_mut(), |level, p| {
            p.on_level_changing(level, exit_type);
        });
    }

    /// Each player in turn; `me`, a player out of its slot, stands in for its own entry
    fn for_each_player(&mut self, mut me: Option<&mut crate::actors::player::Player>, mut f: impl FnMut(&mut Level, &mut crate::actors::player::Player)) {
        use crate::actors::Actor;
        let me_id = me.as_ref().map(|m| m.base().id);
        for id in self.players.clone() {
            if Some(id) == me_id {
                f(self, me.as_deref_mut().unwrap());
            } else {
                let mut a = self.take_actor(id).expect("a player is out of its slot");
                f(self, a.as_any().downcast_mut::<crate::actors::player::Player>().expect("a player"));
                self.put_actor(id, a);
            }
        }
    }

    /// `ProcessQueuedNextLevel()`: once every player is ready and the time is up, `HandleLevelChange()`
    /// with `PrepareNextLevelInitialization()`'s level name (a test run ends there)
    fn process_queued_next_level(&mut self) {
        use super::exit_type as et;
        let mut ready = true;
        self.for_each_player(None, |level, p| {
            ready &= p.on_level_changing(level, et::NONE);
        });
        if ready && self.next_level_time <= 0.0 {
            let real = if !self.next_level_name.is_empty() {
                self.next_level_name.clone()
            } else if self.next_level_type & et::TYPE_MASK == et::BONUS {
                self.default_secret_level.clone()
            } else {
                self.default_next_level.clone()
            };
            let episode = self.level_name.split('/').next().unwrap_or("");
            let name = if real.is_empty() {
                "-".to_string()
            } else if real.contains('/') {
                real
            } else {
                format!("{episode}/{real}")
            };
            self.level_change = Some(format!("{name} {}", self.next_level_type));
        }
    }

    /// `BroadcastTriggeredEvent(initiator, AreaActivateBoss, params)`: the first boss in `_actors` takes the boss
    /// bar; with none, the level ends (the music and `OnTriggeredEvent()`, only the rolling rock's, are not ported)
    pub fn activate_boss_by_area(&mut self, me: Option<&mut crate::actors::player::Player>, params: &[u8]) {
        let initiator = me.as_ref().map(|p| (p.player_index, p.base.pos));
        self.activate_boss_from(initiator, me, params);
    }

    /// The same for an initiator that may be in its slot (`jjPLAYER::activateBoss()`: the script's player);
    /// `me` is that player only when it is out of its slot. Empty `params` stand for the C++ `nullptr` (no
    /// music)
    pub fn activate_boss_from(
        &mut self,
        initiator: Option<(usize, crate::actors::Vec2)>,
        me: Option<&mut crate::actors::player::Player>,
        params: &[u8],
    ) {
        if self.active_boss.is_some() || self.next_level_type != super::exit_type::NONE {
            return;
        }
        // (a script object is a BossBase in the C++; the players asking are not)
        let boss = self.actors.clone().into_iter().find(|&id| self.actor(id).is_some_and(|a| a.is_boss() || a.is_script_object()));
        if let Some(id) = boss {
            let mut b = self.take_actor(id).unwrap();
            // `_activeBoss` is set whatever OnActivatedBoss() says; HandleBossActivated() and the music do
            // nothing here
            self.set_active_boss(Some(id));
            // the asking player, out of its slot, is seen through a snapshot
            let lent = me.is_some();
            if let Some(p) = me {
                self.lend(p);
            }
            let activated = b.on_activated_boss(self);
            if lent {
                self.unlend();
            }
            self.put_actor(id, b);
            if activated && self.online_server {
                if let Some((index, pos)) = initiator {
                    self.handle_boss_activated(index, pos);
                }
                if params.is_empty() {
                    return;
                }
                // BeginPlayMusic(): the area's music, up to 16 bytes
                let len = params.iter().take(16).position(|&c| c == 0).unwrap_or(params.len().min(16));
                let path = String::from_utf8_lossy(&params[..len]).into_owned();
                self.server_calls.push(super::server::ServerCall::Music { path, set_default: false, force: false });
            }
            return;
        }
        // (BeginLevelChange(nullptr, ...): the initiator is no player, but the asking one is out of its slot)
        self.begin_level_change(me, super::exit_type::BOSS, "");
    }

    /// `MpLevelHandler::HandleBossActivated()`: the other players lose their sugar rush and are brought to the
    /// one who started the fight (unless already within 128 px)
    fn handle_boss_activated(&mut self, initiator: usize, pos: crate::actors::Vec2) {
        for id in self.players.clone() {
            let Some(mut a) = self.take_actor(id) else { continue };
            if let Some(p) = a.as_any().downcast_mut::<crate::actors::player::Player>() {
                if p.player_index != initiator {
                    if p.sugar_rush_left > 1.0 {
                        p.sugar_rush_left = 1.0;
                    }
                    let (dx, dy) = (p.base.pos.x - pos.x, p.base.pos.y - pos.y);
                    if (dx * dx + dy * dy).sqrt() >= 128.0 {
                        p.warp_to_position(self, pos, 0);
                    }
                }
            }
            self.put_actor(id, a);
        }
    }

    /// `HandleGameOver(player)`: the level change to `:gameover` (`PrepareNextLevelInitialization()` only
    /// reads the players), which ends a test run
    pub fn handle_game_over(&mut self) {
        self.level_change = Some(format!(":gameover {}", self.next_level_type));
    }

    /// `TraceTestFrame()` with `JAZZ2_TRACE_BITS` (no boss or enemies yet); ends with the actor count and the water level
    pub fn trace_line(&mut self) -> String {
        let mut s = format!("{} R {:08x}", self.test_frame, (self.rng.state() >> 32) as u32);
        let test_frame = self.test_frame;
        if let Some(b) = self.active_boss {
            let a = self.actor(b).expect("the active boss is gone");
            let _ = write!(s, " B {} {}", a.health(), a.base().max_health);
            if test_frame % 60 == 0 {
                let b = a.base().aabb_inner;
                let _ = write!(s, " box {:.0} {:.0} {:.0} {:.0}", b.l, b.t, b.r, b.b);
            }
        }
        let players = self.players.clone();
        for &id in &players {
            let a = self.actor(id).unwrap();
            let (pos, health) = (a.base().pos, a.health());
            let _ = write!(s, " P {:.2} {:.2} {}", pos.x, pos.y, health);
        }
        for &id in &players {
            let a = self.actor(id).unwrap().base();
            let m = a.metadata.as_ref();
            let anim = a.current_animation.and_then(|i| m.map(|m| m.animations[i].state as u32)).unwrap_or(u32::MAX);
            let trans = a.current_transition.and_then(|i| a.transition_meta().map(|m| m.animations[i].state as u32)).unwrap_or(u32::MAX);
            let _ = write!(
                s,
                " p {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:x} {:x} {:x}",
                a.pos.x.to_bits(),
                a.pos.y.to_bits(),
                a.speed.x.to_bits(),
                a.speed.y.to_bits(),
                a.external_force.x.to_bits(),
                a.external_force.y.to_bits(),
                a.internal_force_y.to_bits(),
                a.state,
                anim,
                trans
            );
            if let Some(p) = self.actor(id).and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) {
                let _ = write!(
                    s,
                    " i {} {} {} {},{},{},{} {} {:x} {:x} {:08x} c {:08x} {:08x}",
                    p.score,
                    p.lives,
                    p.food_eaten,
                    p.gems[0],
                    p.gems[1],
                    p.gems[2],
                    p.gems[3],
                    p.current_weapon,
                    p.weapon_ammo[p.current_weapon],
                    p.weapon_upgrades[0],
                    p.invulnerable_time.to_bits(),
                    p.checkpoint_pos.x.to_bits(),
                    p.checkpoint_pos.y.to_bits()
                );
                let c = self.cameras[p.player_index];
                let _ = write!(s, " v {:08x} {:08x} {} {}", c.x.to_bits(), c.y.to_bits(), self.view_size.0, self.view_size.1);
            }
        }
        let _ = write!(s, " n {} w {:08x}", self.actors.len(), self.water_level.to_bits());
        // the enemies: S a script object, E a built-in one
        for k in 0..self.actors.len() {
            let id = self.actors[k];
            let Some(a) = self.actor(id) else { continue };
            if a.is_enemy() {
                let (pos, health) = (a.base().pos, a.health());
                let _ = write!(s, " {} {:.2} {:.2} {}", if a.is_script_object() { 'S' } else { 'E' }, pos.x, pos.y, health);
                if test_frame == 1 && !a.is_script_object() {
                    let path = a.base().metadata.as_ref().map_or("-", |m| m.path.as_str());
                    let _ = write!(s, "({path})");
                }
            }
        }
        s
    }

    /// One whole frame; returns its trace line
    pub fn run_frame(&mut self, input: &TestInput, time_mult: f32) -> String {
        self.begin_frame(input, time_mult);
        self.update_scene(time_mult);
        let mut line = self.trace_line();
        if let Some(c) = &self.level_change {
            let _ = write!(line, " L {c}");
        }
        self.resolve_collisions(time_mult);
        self.elapsed_frames += time_mult;
        line
    }
}
