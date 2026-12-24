//! `Environment::Spring`: launches the player that steps on or runs into it. The player's side is
//! `Player::OnHitSpring()`.

use super::movement::{self, MoveType};
use super::{anim, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::level::Level;
use crate::tiles::{Aabb, TileCollisionParams};

/// `Spring::State`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpringState {
    Default,
    Frozen,
    Heated,
}

/// `Spring::Orientation`
mod orientation {
    pub const BOTTOM: u8 = 0;
    pub const RIGHT: u8 = 1;
    pub const TOP: u8 = 2;
    pub const LEFT: u8 = 3;
}

/// `Player::LegacyFrameRateScale`
const LEGACY_FRAME_RATE_SCALE: f32 = 70.0 / 60.0;

pub struct Spring {
    pub base: ActorBase,
    /// `KeepSpeedX`, `KeepSpeedY`
    pub keep_speed_x: bool,
    pub keep_speed_y: bool,
    ty: u8,
    orientation: u8,
    strength: f32,
    delay: u8,
    state: SpringState,
    cooldown: f32,
}

impl Spring {
    pub fn new() -> Self {
        Spring {
            base: ActorBase::default(),
            keep_speed_x: false,
            keep_speed_y: false,
            ty: 0,
            orientation: 0,
            strength: 0.0,
            delay: 0,
            state: SpringState::Default,
            cooldown: 0.0,
        }
    }

    fn move_down(&mut self, level: &mut Level, dy: f32) -> bool {
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, Vec2::new(0.0, dy), MoveType::Relative, &mut params)
    }

    /// `Activate()`: the force it gives (zero while frozen or cooling down)
    pub fn activate(&mut self, level: &mut Level) -> Vec2 {
        if self.state == SpringState::Frozen || self.cooldown > 0.0 || self.base.frozen_time_left > 0.0 {
            return Vec2::default();
        }
        self.cooldown = if self.delay > 0 { self.delay as f32 } else { 6.0 };
        let a = &self.base;
        let current = a.metadata.as_ref().unwrap().animations[a.current_animation.expect("an animation")].state;
        anim::set_transition(self, level, current | 0x200, false, None);
        let key = match self.orientation {
            orientation::BOTTOM => "Vertical",
            orientation::TOP => "VerticalReversed",
            orientation::RIGHT | orientation::LEFT => "Horizontal",
            _ => "",
        };
        if !key.is_empty() {
            level.play_sfx(&self.base, key, 1.0, 1.0);
        }
        match self.orientation {
            orientation::BOTTOM => Vec2::new(0.0, -self.strength),
            orientation::TOP => Vec2::new(0.0, self.strength),
            orientation::RIGHT => Vec2::new(self.strength, 0.0),
            orientation::LEFT => Vec2::new(-self.strength, 0.0),
            _ => Vec2::default(),
        }
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Spring {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(8);
        let p = &details.params;
        self.ty = p[0];
        self.orientation = p[1];
        self.keep_speed_x = p[2] & 0x04 != 0;
        self.keep_speed_y = p[2] & 0x08 != 0;
        let apply_gravitation = p[2] & 0x01 != 0;
        self.state = if p[2] & 0x02 != 0 { SpringState::Frozen } else { SpringState::Default };
        self.delay = p[3];
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.metadata = level.request_metadata("Object/Spring");

        let pos = self.base.pos;
        let corner = (((pos.x / 32.0) as i32 * 32) as f32, ((pos.y / 32.0) as i32 * 32) as f32);
        if self.orientation > orientation::LEFT {
            // JJ2's horizontal springs do not say which way they face: decided by the tiles
            let aabb = Aabb { l: pos.x + 6.0, t: pos.y - 2.0, r: pos.x + 26.0, b: pos.y };
            let mut params = TileCollisionParams { downwards: true, ..Default::default() };
            let empty = level.tile_map.is_box_empty(&aabb, &mut params);
            self.orientation = if empty != (self.orientation == 5) { orientation::RIGHT } else { orientation::LEFT };
        }
        let (target, bit) = match self.orientation {
            orientation::BOTTOM => (Some(Vec2::new(corner.0 + 16.0, corner.1 + 8.0)), 0),
            orientation::RIGHT => (Some(Vec2::new(corner.0 + 16.0, corner.1 + 16.0)), 1),
            orientation::TOP => (Some(Vec2::new(corner.0 + 16.0, corner.1 + 8.0)), 2),
            orientation::LEFT => (Some(Vec2::new(corner.0 + 16.0, corner.1 + 16.0)), 1),
            _ => (None, 0),
        };
        if let Some(t) = target {
            let mut params = TileCollisionParams::default();
            movement::move_instantly(self, level, t, MoveType::AbsoluteForce, &mut params);
        }
        if self.orientation == orientation::LEFT {
            self.base.set(state::IS_FACING_LEFT, true);
        }
        self.base.set(state::APPLY_GRAVITATION, apply_gravitation);
        // red is 1 in "Object/Spring"
        anim::set_animation(self, level, ((self.ty as i32 + 1) << 10) | (bit << 12), false);
        // (the renderer's layer: drawing only)
        self.strength = if !level.is_reforged {
            // 16, 24 and 32 px per 70 Hz tick
            match self.ty {
                1 => 24.0 * LEGACY_FRAME_RATE_SCALE,
                2 => 32.0 * LEGACY_FRAME_RATE_SCALE,
                _ => 16.0 * LEGACY_FRAME_RATE_SCALE,
            }
        } else if self.orientation == orientation::RIGHT || self.orientation == orientation::LEFT {
            9.5
        } else {
            match self.ty {
                1 => 1.50,
                2 => 1.68,
                _ => 1.25,
            }
        };
        if self.base.has(state::APPLY_GRAVITATION) {
            self.on_update_hitbox();
            // instant gravitation: the counter is shared by both loops (`while (i-- > 0 && MoveInstantly(...))`)
            let mut i = 10;
            loop {
                let more = i > 0;
                i -= 1;
                if !more || !self.move_down(level, 4.0) {
                    break;
                }
            }
            loop {
                let more = i > 0;
                i -= 1;
                if !more || !self.move_down(level, 1.0) {
                    break;
                }
            }
        }
        if self.state == SpringState::Frozen {
            self.base.renderer.renderer_type = super::anim::RENDERER_FROZEN_MASK;
            self.base.set(state::CAN_BE_FROZEN, false);
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        if self.cooldown > 0.0 {
            self.cooldown -= time_mult;
        }
        if self.state == SpringState::Heated {
            self.base.renderer.renderer_type = super::anim::RENDERER_DEFAULT;
            self.state = SpringState::Default;
        }
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = match self.orientation {
            orientation::RIGHT => Aabb { l: p.x - 8.0, t: p.y - 10.0, r: p.x, b: p.y + 10.0 },
            orientation::LEFT => Aabb { l: p.x, t: p.y - 10.0, r: p.x + 8.0, b: p.y + 10.0 },
            _ => Aabb { l: p.x - 10.0, t: p.y, r: p.x + 10.0, b: p.y + 8.0 },
        };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.state == SpringState::Frozen && super::weapons::is_hot_shot(other) {
            self.state = SpringState::Heated;
            self.base.set(state::CAN_BE_FROZEN, true);
        }
        super::base_on_handle_collision(self, other, level)
    }
}
