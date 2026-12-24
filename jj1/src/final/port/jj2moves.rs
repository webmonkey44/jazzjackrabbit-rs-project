//! Optional Jazz Jackrabbit 2 special moves (setup: Input Options ->
//! Special Moves; config `special_moves = off | jazz | spaz | lori`).
//!
//! Off (the default) creates nothing: the game runs exactly as the
//! original. On, `tick` runs once per logic frame at the HUD probe
//! (seg4:329D, inside the frame update after the player has moved) and
//! steers the player through the original's own variables, so the game's
//! collision, landing and enemy code does the rest:
//!
//! - Jazz: helicopter ears (Jump while falling: 1 px/tick descent for 70
//!   ticks after each press) and the uppercut (Jump while crouching: a
//!   14-tick wind-up, then 30 ticks rising at 6.59375 px/tick decaying by
//!   1/32 per tick, gravity off).
//! - Spaz: double jump (Jump again while falling, within 30 ticks of
//!   letting the first jump go, once per jump: 8 px/tick, horizontal speed
//!   dropped) and the sidekick (Jump while crouching: a 14-tick wind-up,
//!   then 8 px/tick for 440 px, no gravity, then the walk cap and the
//!   game's own friction).
//! - Lori: helicopter ears and her kick (Jump while crouching: a 4-tick
//!   wind-up, then 13 ticks at (n/2)^2 px/tick, 204.75 px in all;
//!   repeatable every 45 ticks).
//!
//! The numbers are the original Jazz 2's, as measured for Jazz2
//! Resurrection's non-Reforged mode (both games run ~70 ticks/s on 32 px
//! tiles, so they carry over). Uppercut and kicks destroy the enemies they
//! touch: Jazz 1's own one-hit shield (E20Ch = 457h, the state
//! ObjectCollisions shoots touched enemies with) is held for the length
//! of the move, the real shields (E20Ch, E456h) put back after.
//!
//! Player variables (DGROUP): E184h x (pixels), E186h x / 4 (the 4-pixel
//! columns the map probes use), E188h y, E46Ch speed x (px; walk cap 6),
//! E46Eh speed y (a speed of n moves n + 1 px), E1FCh jump impulse, E1F0h jumping, E1F1h
//! facing right, 3643h one-shot jump, 3646h jump frame, E18Ah frame count;
//! keys: scan codes at 3DDCh (jump) / 3DD7h (down), key states at 3DDEh +
//! scan code, E231h the joystick's one-shot jump.

use super::{g16, g8, s16, s8};
use crate::machine::Machine;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Who {
    Jazz,
    Spaz,
    Lori,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    None,
    /// wind-up before the move: frames left, then the move
    Windup(u32, Move),
    /// uppercut: ticks driven so far
    Uppercut(u32),
    /// kick: ticks so far, pixels left (Spaz)
    Kick(u32, f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Move {
    Uppercut,
    Kick,
}

pub struct Moves {
    who: Who,
    prev_jump: bool,
    copter: u32,
    /// double-jump window (ticks since the jump key was let go)
    window: u32,
    can_double: bool,
    act: Act,
    /// the player's own shield state while a move borrows it
    saved: Option<(u16, u16)>,
    y0: u16,
    acc: f64,
    dir: i16,
    /// Lori: ticks until the next kick
    cooldown: u32,
    /// last frame's ground state and height (the game has already acted
    /// on this frame's key press by the time the probe runs)
    prev_ground: bool,
    prev_y: u16,
    /// JAZZ_JJ2_TRACE: print the player each tick (debugging)
    trace: bool,
}

impl Moves {
    pub fn new(who: &str) -> Option<Moves> {
        let who = match who {
            "jazz" => Who::Jazz,
            "spaz" => Who::Spaz,
            "lori" => Who::Lori,
            _ => return None,
        };
        Some(Moves { who, prev_jump: false, copter: 0, window: 0, can_double: true, act: Act::None, saved: None, y0: 0, acc: 0.0, dir: 1, cooldown: 0, prev_ground: false, prev_y: 0, trace: std::env::var_os("JAZZ_JJ2_TRACE").is_some() })
    }

    fn key(m: &mut Machine, slot: u16) -> bool {
        let sc = g8(m, slot) as u16;
        g8(m, 0x3DDE + sc) != 0
    }

    /// both foot probes on solid ground (as level_move_y lands)
    fn grounded(m: &mut Machine) -> bool {
        if (g16(m, 0xE46E) as i16) < 0 {
            return false;
        }
        let (x, y) = (g16(m, 0xE184) >> 2, g16(m, 0xE188).wrapping_add(0x20));
        !super::game::jj2_map_free(m, x.wrapping_add(3), y) && !super::game::jj2_map_free(m, x.wrapping_add(6), y)
    }

    /// the +1 that next frame's gravity adds (phase of E18Ah against 3646h)
    fn gravity_step(m: &mut Machine) -> u16 {
        ((g16(m, 0xE18A) & 1) == (g16(m, 0x3646) & 1)) as u16
    }

    /// hold the one-hit shield for an attacking move
    fn arm(&mut self, m: &mut Machine) {
        if self.saved.is_none() {
            self.saved = Some((g16(m, 0xE20C), g16(m, 0xE456)));
        }
        s16(m, 0xE20C, 0x457);
        s16(m, 0xE456, 0);
    }

    fn end(&mut self, m: &mut Machine) {
        if let Some((a, b)) = self.saved.take() {
            s16(m, 0xE20C, a);
            s16(m, 0xE456, b);
        }
        self.act = Act::None;
    }

    /// move the player one pixel sideways unless a wall is there (the
    /// probes level_move_x uses, at the new position; the map probes take
    /// x in 4-pixel columns)
    fn step_x(m: &mut Machine, dir: i16) -> bool {
        let px = g16(m, 0xE184) as i16;
        let nx = px.wrapping_add(dir);
        if !(0..=0x1FE0).contains(&nx) {
            return false;
        }
        let edge: u16 = if dir < 0 { 0 } else { 8 };
        let x = ((nx as u16) >> 2).wrapping_add(edge);
        let y = g16(m, 0xE188);
        let open = super::game::jj2_map_free(m, x, y.wrapping_add(6)) || super::game::jj2_map_free(m, x, y.wrapping_add(0x12));
        if open {
            s16(m, 0xE184, nx as u16);
            s16(m, 0xE186, (nx as u16) >> 2);
        }
        open
    }

    /// Keep the game itself from moving the player this frame: no
    /// horizontal speed, a vertical speed that next frame's gravity turns
    /// into exactly 0 (rising branch: E1FCh -1 + 1; else 0 + 0), and the
    /// jump / left / right keys read as released (so the game neither
    /// jumps nor walks; the key handler sets them again on a new press)
    fn hold(&self, m: &mut Machine, inc: u16) {
        s16(m, 0xE46C, 0);
        s16(m, 0xE46E, 0);
        s16(m, 0xE1FC, if inc != 0 { 0xFFFF } else { 0 });
        s8(m, 0xE231, 0);
        for slot in [0x3DDCu16, 0x3DD8, 0x3DD9] {
            let sc = g8(m, slot) as u16;
            s8(m, 0x3DDE + sc, 0);
        }
    }

    pub fn tick(&mut self, m: &mut Machine) {
        self.step(m);
        if self.trace {
            let f = m.probe_hits;
            let (x, y, vy, vx) = (g16(m, 0xE184), g16(m, 0xE188) as i16, g16(m, 0xE46E) as i16, g16(m, 0xE46C) as i16);
            let (face, kills, sh, en) = (g8(m, 0xE1F1), g16(m, 0xE178), g16(m, 0xE20C), g16(m, 0xE1C8));
            eprintln!("[jj2] f {f} x {x} y {y} vy {vy} vx {vx} face {face} kills {kills} shield {sh:x} energy {en} {:?} copter {}", self.act, self.copter);
        }
    }

    fn step(&mut self, m: &mut Machine) {
        let jump = Self::key(m, 0x3DDC) || g8(m, 0xE231) != 0;
        let down = Self::key(m, 0x3DD7);
        let pressed = jump && !self.prev_jump;
        let released = !jump && self.prev_jump;
        self.prev_jump = jump;
        self.cooldown = self.cooldown.saturating_sub(1);
        // dead, hurt, leaving, under water, or on Jazz 1's own copter
        let off = g8(m, 0xE202) > 0
            || g8(m, 0xE666) != 0
            || g8(m, 0xE426) != 0
            || (g16(m, 0xE188) as i16) > g16(m, 0xE180) as i16
            || g16(m, 0xE20A) != 0;
        if off {
            self.end(m);
            self.copter = 0;
            self.prev_ground = false;
            return;
        }
        let ground = Self::grounded(m);
        let (was_ground, was_y) = (self.prev_ground, self.prev_y);
        self.prev_ground = ground;
        self.prev_y = g16(m, 0xE188);
        if ground {
            self.can_double = true;
            self.copter = 0;
            self.window = 0;
        }
        self.window = self.window.saturating_sub(1);
        if released && !ground {
            self.window = 30;
        }
        let inc = Self::gravity_step(m);
        // the game started a jump of its own (a landing with the key held):
        // the helicopter ends as it does on touching the ground
        if self.act == Act::None && g8(m, 0xE1F0) != 0 && (g16(m, 0xE46E) as i16) < 0 {
            self.copter = 0;
        }
        match self.act {
            Act::None => {
                let crouch_jump = was_ground && down && pressed && self.cooldown == 0;
                if crouch_jump {
                    self.y0 = was_y;
                    self.dir = if g8(m, 0xE1F1) != 0 { 1 } else { -1 };
                    let (w, mv) = match self.who {
                        Who::Jazz => (14, Move::Uppercut),
                        Who::Spaz => (14, Move::Kick),
                        Who::Lori => (4, Move::Kick),
                    };
                    if self.who == Who::Lori {
                        self.cooldown = 45;
                    }
                    self.act = Act::Windup(w, mv);
                    s16(m, 0xE188, self.y0);
                    self.hold(m, inc);
                    return;
                }
                if !ground {
                    let falling = (g16(m, 0xE46E) as i16) > 0;
                    match self.who {
                        Who::Jazz | Who::Lori => {
                            if pressed && falling {
                                self.copter = 70;
                            }
                        }
                        Who::Spaz => {
                            if pressed && falling && self.window > 0 && self.can_double {
                                self.can_double = false;
                                // 8 px/tick: a speed of -7 (moves 8; the jump cap may limit it)
                                s16(m, 0xE1FC, 0xFFF9u16.wrapping_sub(inc));
                                s16(m, 0xE46E, 0xFFF9);
                                s16(m, 0xE46C, 0);
                                s8(m, 0xE1F0, 1);
                                s8(m, 0x3643, 0);
                                let s = g8(m, 0xE43C) as u16;
                                super::game::jj2_sound(m, s);
                            }
                        }
                    }
                }
                if self.copter > 0 && !ground {
                    self.copter -= 1;
                    if (g16(m, 0xE46E) as i16) >= 0 {
                        // A speed of n moves n + 1 pixels (level_move_y), and
                        // gravity adds 1 every other frame: holding 0 gives 2 px
                        // every other frame, the 1 px/tick of Jazz 2's copter
                        s16(m, 0xE1FC, 0);
                        s16(m, 0xE46E, 0);
                    }
                }
            }
            Act::Windup(left, mv) => {
                self.hold(m, inc);
                if left > 1 {
                    self.act = Act::Windup(left - 1, mv);
                    return;
                }
                self.arm(m);
                self.acc = 0.0;
                let s = g8(m, 0xE43C) as u16;
                super::game::jj2_sound(m, s);
                self.act = match mv {
                    Move::Uppercut => Act::Uppercut(0),
                    Move::Kick => Act::Kick(0, if self.who == Who::Spaz { 440.0 } else { 204.75 }),
                };
            }
            Act::Uppercut(t) => {
                self.arm(m);
                let y = g16(m, 0xE188);
                if t > 0 && y >= self.y0 {
                    // hit a ceiling: the game stopped the rise
                    self.end(m);
                    return;
                }
                self.y0 = y;
                let v = 6.59375 - 0.03125 * t as f64;
                self.acc += v;
                let n = self.acc.floor();
                self.acc -= n;
                // a speed of -k moves k + 1 pixels up
                let k = (n as u16).saturating_sub(1).max(1);
                // E1F0h = 0: the rise cap is 12, not a jump's 5
                s8(m, 0xE1F0, 0);
                s16(m, 0xE1FC, 0u16.wrapping_sub(k).wrapping_sub(inc));
                s16(m, 0xE46E, 0u16.wrapping_sub(k));
                if t + 1 >= 30 {
                    // ordinary gravity from here (the impulse decays as a jump's)
                    self.end(m);
                } else {
                    self.act = Act::Uppercut(t + 1);
                }
            }
            Act::Kick(t, left) => {
                self.arm(m);
                self.hold(m, inc);
                let v = match self.who {
                    Who::Spaz => 8.0f64.min(left),
                    _ => {
                        let n = (t + 1) as f64;
                        (n / 2.0) * (n / 2.0)
                    }
                };
                self.acc += v;
                let px = self.acc.floor();
                self.acc -= px;
                let mut wall = false;
                for _ in 0..px as u32 {
                    if !Self::step_x(m, self.dir) {
                        wall = true;
                        break;
                    }
                }
                let left = left - v;
                let done = wall || match self.who {
                    Who::Spaz => left <= 0.0,
                    _ => t + 1 >= 13,
                };
                if done {
                    // back to the walk cap; the game's friction coasts it out
                    s16(m, 0xE46C, (self.dir * 6) as u16);
                    s16(m, 0xE46E, 0);
                    self.end(m);
                } else {
                    self.act = Act::Kick(t + 1, left);
                }
            }
        }
    }
}
