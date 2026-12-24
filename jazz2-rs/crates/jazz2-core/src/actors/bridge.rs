//! `Solid::Bridge`: a span that sags under the players walking on it and carries them. (Its pieces are drawing
//! only: a headless run makes none.)

use super::movement::{self, MoveType};
use super::player::Player;
use super::{anim, state, ActivationDetails, Actor, ActorBase, Vec2};
use crate::level::Level;
use crate::tiles::{Aabb, TileCollisionParams};

/// `Bridge::BaseY`
const BASE_Y: f32 = -6.0;

/// `lerpByTime(a, b, ratio, timeMult)`
fn lerp_by_time(a: f32, b: f32, ratio: f32, time_mult: f32) -> f32 {
    let normalized = 1.0 - (1.0 - ratio).powf(time_mult);
    a + normalized * (b - a)
}

pub struct Bridge {
    pub base: ActorBase,
    bridge_width: i32,
    height_factor: f32,
    left_x: f32,
    left_height: f32,
    right_x: f32,
    right_height: f32,
    /// `_sagSyncTimer`, `_sagWasActive`: the server's sag sync
    sag_sync_timer: f32,
    sag_was_active: bool,
}

impl Bridge {
    pub fn new() -> Self {
        Bridge {
            base: ActorBase::default(),
            bridge_width: 0,
            height_factor: 0.0,
            left_x: 0.0,
            left_height: 0.0,
            right_x: 0.0,
            right_height: 0.0,
            sag_sync_timer: 0.0,
            sag_was_active: false,
        }
    }

    /// Carries a player at `height` over the bridge
    fn carry(&self, level: &mut Level, pid: crate::level::ActorId, height: f32) {
        let me = self.base.id;
        let pos = self.base.pos;
        let mut a = level.take_actor(pid).expect("a player out of its slot under a bridge");
        let p = a.as_any().downcast_mut::<Player>().unwrap();
        p.update_carrying_object(me);
        let pp = p.base.pos;
        let y = pos.y + pp.y - p.base.aabb_inner.b + BASE_Y + height;
        let mut params = TileCollisionParams::default();
        movement::move_instantly(p, level, Vec2::new(pp.x, y), MoveType::AbsoluteForce, &mut params);
        level.put_actor(pid, a);
    }

    /// `GetSectionHeight(x)`
    fn section_height(&self, x: f32) -> f32 {
        if self.bridge_width <= 0 {
            return 0.0;
        }
        let fase = std::f32::consts::PI * (x / self.bridge_width as f32).clamp(0.0, 1.0);
        // sinApprox() is sinf() on x86-64
        self.height_factor * fase.sin()
    }
}

impl Default for Bridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bridge {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    /// `~Bridge()`: no player carries it any more
    fn carries_players(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        self.bridge_width = u16::from_le_bytes([p[0], p[1]]) as i32 * 16;
        let ty = p[2];
        let divisor = p[3];
        // limited: a larger factor (04_haunted1) is inaccurate; a zero divisor would trap on some FPUs
        self.height_factor = if divisor != 0 { (self.bridge_width as f32 / divisor as f32).min(38.0).round() } else { 0.0 };
        self.base.pos.y -= 6.0;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        let path = match ty {
            1 => "Bridge/Stone",
            2 => "Bridge/Vine",
            3 => "Bridge/StoneRed",
            4 => "Bridge/Log",
            5 => "Bridge/Gem",
            6 => "Bridge/Lab",
            _ => "Bridge/Rope",
        };
        self.base.metadata = level.request_metadata(path);
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        // (no ActorBase::OnUpdate(): the bridge does not move)
        let me = self.base.id;
        let pos = self.base.pos;
        let mut found: Vec<(crate::level::ActorId, f32)> = Vec::new();
        for pid in level.players.clone() {
            let p = level.actor(pid).and_then(|a| a.as_any().downcast_mut::<Player>()).expect("a player out of its slot under a bridge");
            let (dx, dy) = (p.base.pos.x - pos.x, p.base.pos.y - pos.y);
            if found.len() < 8 && dx >= -20.0 && dx <= self.bridge_width as f32 + 20.0 && dy > -27.0 && dy < self.height_factor && p.base.speed.y >= 0.0 {
                found.push((pid, dx));
            } else {
                p.cancel_carrying_object(Some(me));
            }
        }
        if found.len() >= 2 {
            // the outermost two shape the sag; `numeric_limits<float>::min()` is the smallest positive float
            let mut left = f32::MAX;
            let mut right = f32::MIN_POSITIVE;
            for &(_, x) in &found {
                if left > x {
                    left = x;
                }
                if right < x {
                    right = x;
                }
            }
            self.left_height = if (self.left_x - left).abs() < 64.0 { lerp_by_time(self.left_height, self.section_height(left), 0.1, time_mult) } else { 0.0 };
            self.right_height = if (self.right_x - right).abs() < 64.0 { lerp_by_time(self.right_height, self.section_height(right), 0.1, time_mult) } else { 0.0 };
            self.left_x = left;
            self.right_x = right;
            for &(pid, x) in &found {
                let height = if x <= left {
                    self.left_height
                } else if right <= x {
                    self.right_height
                } else {
                    self.left_height + (self.right_height - self.left_height) * ((x - left) / (right - left))
                };
                self.carry(level, pid, height);
            }
        } else if let Some(&(pid, x)) = found.first() {
            let h = lerp_by_time(self.left_height.max(self.right_height), self.section_height(x), 0.1, time_mult);
            self.left_height = h;
            self.right_height = h;
            self.left_x = x;
            self.right_x = x;
            self.carry(level, pid, h);
        } else {
            self.left_height = lerp_by_time(self.left_height, 0.0, 0.1, time_mult);
            self.right_height = lerp_by_time(self.right_height, 0.0, 0.1, time_mult);
        }
        // a server sends the sag it sees (every player's) so clients bend the bridge for all of them
        if level.online_server {
            let active = self.left_height > 0.001 || self.right_height > 0.001;
            if active || self.sag_was_active {
                self.sag_sync_timer -= time_mult;
                if self.sag_sync_timer <= 0.0 {
                    self.sag_sync_timer = 3.0;
                    self.sag_was_active = active;
                    let mut p = Vec::with_capacity(12);
                    p.extend_from_slice(&((self.left_x * 512.0) as i32).to_le_bytes());
                    p.extend_from_slice(&((self.left_height * 256.0) as i16).to_le_bytes());
                    p.extend_from_slice(&((self.right_x * 512.0) as i32).to_le_bytes());
                    p.extend_from_slice(&((self.right_height * 256.0) as i16).to_le_bytes());
                    level.send_packet(me, &p);
                }
            }
        }
        // (the pieces: drawing only)
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 16.0, t: p.y + BASE_Y, r: p.x + self.bridge_width as f32 + 16.0, b: p.y - BASE_Y };
    }
}
