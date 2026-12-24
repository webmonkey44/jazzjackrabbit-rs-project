//! `ActorBase`'s animation state (`SetAnimation()`, `SetTransition()`, `RefreshAnimation()`, the clock in
//! `ActorRenderer::OnUpdate()` and `UpdateVisibleFrames()`), its hitboxes (`UpdateHitbox()`,
//! `UpdateAABB()`) and the per-pixel collision tests (`IsCollidingWith()`).
//!
//! Only what the game logic sees is here: the current frame decides the collision mask, the clock fires
//! `OnAnimationFinished()`. The texture, anchor and colours of the sprite belong to the renderer.

use super::{cmax, cmin, state, Actor, ActorBase, World};
use crate::content::metadata::{Animation, GenericGraphic, Metadata, INVALID_VALUE};
use std::rc::Rc;
use crate::tiles::Aabb;

/// `FrameTimer::SecondsPerFrame`
pub const SECONDS_PER_FRAME: f32 = 1.0 / 60.0;
/// `PerPixelCollisionStep`
pub const PER_PIXEL_COLLISION_STEP: i32 = 3;

/// `AnimationLoopMode`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    Once = 0,
    #[default]
    Loop = 1,
    FixedSingle = 2,
}

/// The animation half of `ActorBase::ActorRenderer`
#[derive(Clone, Debug)]
pub struct AnimRenderer {
    pub anim_paused: bool,
    pub loop_mode: LoopMode,
    pub first_frame: i32,
    pub frame_count: i32,
    pub anim_duration: f32,
    pub anim_time: f32,
    pub current_frame: i32,
    pub frame_dimensions: (i32, i32),
    pub frame_configuration: (i32, i32),
    pub hotspot: (f32, f32),
    /// `rotation()` of the sprite (radians)
    pub rotation: f32,
    /// `layer()`: the activation depth, which some actors move (a server sends it to its clients)
    pub layer: u16,
    /// `scale()`
    pub scale: (f32, f32),
    /// `blendingPreset()`: 1 `Alpha`, 3 `Additive`
    pub blend: u8,
    /// `GetRendererType()`
    pub renderer_type: u8,
    /// `isDrawEnabled()` (a player keeps its own, [`crate::actors::player::Player::draw_enabled`])
    pub draw_enabled: bool,
    /// `isFlippedY()`
    pub flip_y: bool,
}

/// `ActorRendererType`
pub const RENDERER_DEFAULT: u8 = 0;
pub const RENDERER_WHITE_MASK: u8 = 2;
pub const RENDERER_PARTIAL_WHITE_MASK: u8 = 3;
pub const RENDERER_FROZEN_MASK: u8 = 4;

/// `BlendingPreset::Additive`
pub const BLEND_ADDITIVE: u8 = 3;

impl Default for AnimRenderer {
    fn default() -> Self {
        AnimRenderer {
            anim_paused: false,
            loop_mode: LoopMode::default(),
            first_frame: 0,
            frame_count: 0,
            anim_duration: 0.0,
            anim_time: 0.0,
            current_frame: 0,
            frame_dimensions: (0, 0),
            frame_configuration: (0, 0),
            hotspot: (0.0, 0.0),
            rotation: 0.0,
            layer: 0,
            scale: (1.0, 1.0),
            blend: 1,
            renderer_type: RENDERER_DEFAULT,
            draw_enabled: true,
            flip_y: false,
        }
    }
}

/// `std::clamp<int>(v, lo, hi)` (also when `hi < lo`)
fn iclamp(v: i32, lo: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

impl AnimRenderer {
    /// `SceneNode::setRotation()`: kept within a turn (`fmodf(rotation, fRadAngle360)`)
    pub fn set_rotation(&mut self, rotation: f32) {
        self.rotation = rotation % std::f32::consts::TAU;
    }

    /// `IsAnimationRunning()`
    pub fn is_animation_running(&self) -> bool {
        if self.frame_count <= 0 {
            return false;
        }
        match self.loop_mode {
            LoopMode::FixedSingle => false,
            LoopMode::Loop => !self.anim_paused,
            LoopMode::Once => !self.anim_paused && self.anim_time < self.anim_duration,
        }
    }

    /// `UpdateVisibleFrames()`: the current frame (the sprite rectangle is the renderer's)
    pub fn update_visible_frames(&mut self) {
        let mut cf = 0;
        if self.frame_count > 0 && self.anim_duration > 0.0 {
            let t = (self.frame_count as f32 * self.anim_time) / self.anim_duration;
            cf = t as i32;
            if matches!(self.loop_mode, LoopMode::Once | LoopMode::FixedSingle) {
                cf = iclamp(cf, 0, self.frame_count - 1);
            } else {
                cf = normalize_frame(cf, 0, self.frame_count);
            }
        }
        self.current_frame = self.first_frame + iclamp(cf, 0, self.frame_count - 1);
    }
}

/// `NormalizeFrame()`
fn normalize_frame(frame: i32, min: i32, max: i32) -> i32 {
    if frame >= min && frame < max {
        frame
    } else if frame < min {
        max + ((frame - min) % max)
    } else {
        min + (frame % (max - min))
    }
}

/// `Metadata::FindAnimation()`: the animation of a state (binary search, the list is sorted)
pub fn find_animation(m: &Metadata, state: i32) -> Option<usize> {
    let i = m.animations.partition_point(|a| a.state < state);
    // (a deferred sheet would be loaded here; actors use none)
    m.animations.get(i).filter(|a| a.state == state && a.base.is_some()).map(|_| i)
}

impl ActorBase {
    /// The animation in effect: the transition if one runs, else the current animation
    pub fn active_animation(&self) -> Option<&Animation> {
        match self.current_transition {
            Some(i) => Some(&self.transition_meta()?.animations[i]),
            None => self.current_animation.map(|i| &self.metadata.as_ref().expect("metadata").animations[i]),
        }
    }

    /// The metadata the running transition's index is into (see `transition_metadata`)
    pub fn transition_meta(&self) -> Option<&Rc<Metadata>> {
        self.transition_metadata.as_ref().or(self.metadata.as_ref())
    }

    /// `_currentAnimation->Base->FrameDimensions` (not the transition's)
    pub fn current_frame_dimensions(&self) -> Option<(i32, i32)> {
        self.animation(self.current_animation).and_then(|a| a.base.as_ref()).map(|b| b.frame_dimensions)
    }

    fn animation(&self, i: Option<usize>) -> Option<&Animation> {
        Some(&self.metadata.as_ref()?.animations[i?])
    }

    /// `UpdateHitbox(w, h)`: `AABBInner` from the current animation's cold spot (or its frame bottom)
    pub fn update_hitbox(&mut self, w: i32, h: i32) {
        let Some(base) = self.animation(self.current_animation).and_then(|a| a.base.clone()) else { return };
        let (hx, hy) = (base.hotspot.0 as f32, base.hotspot.1 as f32);
        let (hw, h) = ((w / 2) as f32, h as f32);
        let p = self.pos;
        self.aabb_inner = if base.coldspot != (INVALID_VALUE, INVALID_VALUE) {
            let (cx, cy) = (base.coldspot.0 as f32, base.coldspot.1 as f32);
            Aabb { l: p.x - hx + cx - hw, t: p.y - hy + cy - h, r: p.x - hx + cx + hw, b: p.y - hy + cy }
        } else {
            let fy = base.frame_dimensions.1 as f32;
            Aabb { l: p.x - hw, t: p.y - hy + fy - h, r: p.x + hw, b: p.y - hy + fy }
        };
    }
}

/// `RefreshAnimation(skipAnimation)`: the renderer takes over the active animation
pub fn refresh_animation<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World, skip_animation: bool) {
    let a = actor.base_mut();
    let Some(res) = a.active_animation().cloned() else { return };
    let base = res.base.as_ref().expect("a loaded animation");
    let r = &mut a.renderer;
    r.frame_configuration = base.frame_configuration;
    r.frame_dimensions = base.frame_dimensions;
    if res.anim_duration < 0.0 {
        r.first_frame = if res.frame_count > 1 { res.frame_offset + world.rng().next_range(0, res.frame_count as u32) as i32 } else { res.frame_offset };
        r.loop_mode = LoopMode::FixedSingle;
    } else {
        r.first_frame = res.frame_offset;
        r.loop_mode = if res.once { LoopMode::Once } else { LoopMode::Loop };
    }
    r.frame_count = res.frame_count;
    r.anim_duration = res.anim_duration;
    r.anim_time = if skip_animation && res.anim_duration >= 0.0 && r.loop_mode != LoopMode::FixedSingle { r.anim_duration } else { 0.0 };
    r.hotspot = (base.hotspot.0 as f32, base.hotspot.1 as f32);
    r.update_visible_frames();
    actor.on_animation_started();
    let a = actor.base_mut();
    if !a.has(state::FORCE_DISABLE_COLLISIONS) {
        a.state |= state::IS_DIRTY;
    }
}

fn take_callback<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World) {
    if let Some(id) = actor.base_mut().current_transition_callback.take() {
        actor.on_transition_callback(id, world);
    }
}

/// `SetAnimation(state, skipAnimation)`
pub fn set_animation<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World, anim_state: i32, skip_animation: bool) -> bool {
    let a = actor.base_mut();
    let Some(m) = a.metadata.as_ref() else { return false };
    if a.current_animation.is_some_and(|i| m.animations[i].state == anim_state) {
        return true;
    }
    let Some(anim) = find_animation(m, anim_state) else { return false };
    if a.current_transition.is_none() || a.current_transition_cancellable {
        if a.current_transition.is_some() {
            a.current_transition = None;
            take_callback(actor, world);
        }
        actor.base_mut().current_animation = Some(anim);
        refresh_animation(actor, world, skip_animation);
    } else {
        // set after the transition
        a.current_animation = Some(anim);
    }
    true
}

/// `SetTransition(state, cancellable, callback)`
pub fn set_transition<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World, anim_state: i32, cancellable: bool, callback: Option<u32>) -> bool {
    let a = actor.base_mut();
    let Some(anim) = a.metadata.as_ref().and_then(|m| find_animation(m, anim_state)) else {
        if let Some(id) = callback {
            actor.on_transition_callback(id, world);
        }
        return false;
    };
    take_callback(actor, world);
    let a = actor.base_mut();
    a.current_transition = Some(anim);
    a.transition_metadata = None;
    a.current_transition_cancellable = cancellable;
    a.current_transition_callback = callback;
    refresh_animation(actor, world, false);
    true
}

/// `CancelTransition()`
pub fn cancel_transition<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World) {
    let a = actor.base();
    if a.current_transition.is_some() && a.current_transition_cancellable {
        take_callback(actor, world);
        actor.base_mut().current_transition = None;
        refresh_animation(actor, world, false);
    }
}

/// `ForceCancelTransition()`
pub fn force_cancel_transition<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World) {
    let a = actor.base_mut();
    if a.current_transition.is_some() {
        a.current_transition = None;
        a.current_transition_cancellable = true;
        a.current_transition_callback = None;
        refresh_animation(actor, world, false);
    }
}

/// `ActorBase::OnAnimationFinished()`: a finished transition hands back to the animation
pub fn base_on_animation_finished<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World) {
    if actor.base().current_transition.is_some() {
        actor.base_mut().current_transition = None;
        refresh_animation(actor, world, false);
        take_callback(actor, world);
    }
}

/// The animation clock of `ActorRenderer::OnUpdate()` (after the actor's own update)
pub fn advance<A: Actor + ?Sized>(actor: &mut A, world: &mut dyn World, time_mult: f32) {
    let r = &mut actor.base_mut().renderer;
    if !r.is_animation_running() {
        return;
    }
    match r.loop_mode {
        LoopMode::Loop => {
            r.anim_time += time_mult * SECONDS_PER_FRAME;
            if r.anim_time > r.anim_duration {
                if r.anim_duration > 0.0 {
                    let n = (r.anim_time / r.anim_duration) as i32;
                    r.anim_time -= r.anim_duration * n as f32;
                } else {
                    r.anim_time = 0.0;
                }
                actor.on_animation_finished(world);
            }
        }
        LoopMode::Once => {
            let new_time = r.anim_time + time_mult * SECONDS_PER_FRAME;
            if r.anim_time > r.anim_duration {
                actor.on_animation_finished(world);
            }
            actor.base_mut().renderer.anim_time = new_time;
        }
        LoopMode::FixedSingle => {}
    }
    actor.base_mut().renderer.update_visible_frames();
}

/// `UpdateAABB()`: the bounds for the collision tree
pub fn update_aabb<A: Actor + ?Sized>(actor: &mut A) {
    let a = actor.base_mut();
    if a.state & (state::COLLIDE_WITH_OTHER_ACTORS | state::COLLIDE_WITH_SOLID_OBJECTS | state::IS_SOLID_OBJECT) == 0 {
        return;
    }
    if !a.has(state::SKIP_PER_PIXEL_COLLISIONS) {
        let Some(base) = a.active_animation().and_then(|r| r.base.clone()) else { return };
        let (hx, hy) = (base.hotspot.0 as f32, base.hotspot.1 as f32);
        let (sx, sy) = (base.frame_dimensions.0 as f32, base.frame_dimensions.1 as f32);
        if a.renderer.rotation.abs() > 0.1 {
            let t = Mat4::placement(a, -hx, -hy);
            let (l, t_, r, b) = t.bounds(sx, sy);
            a.aabb = Aabb { l, t: t_, r, b };
            return;
        }
        let l = if a.has(state::IS_FACING_LEFT) { a.pos.x + hx - sx } else { a.pos.x - hx };
        let t = a.pos.y - hy;
        a.aabb = Aabb { l, t, r: l + sx, b: t + sy };
    } else {
        actor.on_update_hitbox();
        let a = actor.base_mut();
        a.aabb = a.aabb_inner;
    }
}

/// `AABBf::Overlaps()`
pub fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    a.l <= b.r && a.t <= b.b && a.r >= b.l && a.b >= b.t
}

/// `AABBf::Intersect()`: zeros when apart
fn intersect(a: &Aabb, b: &Aabb) -> Aabb {
    if !overlaps(a, b) {
        return Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
    }
    Aabb { l: cmax(a.l, b.l), t: cmax(a.t, b.t), r: cmin(a.r, b.r), b: cmin(a.b, b.b) }
}

/// `Recti GetFrameRect(frame)`: x, y, w, h
fn frame_rect(g: &GenericGraphic, frame: i32) -> (i32, i32, i32, i32) {
    if !g.frame_rects.is_empty() {
        let r = &g.frame_rects[if (frame as usize) < g.frame_rects.len() && frame >= 0 { frame as usize } else { 0 }];
        return (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
    }
    let columns = if g.frame_configuration.0 > 0 { g.frame_configuration.0 } else { 1 };
    ((frame % columns) * g.frame_dimensions.0, (frame / columns) * g.frame_dimensions.1, g.frame_dimensions.0, g.frame_dimensions.1)
}

/// `GetFrameAnchor(frame, flippedX)`
fn frame_anchor(g: &GenericGraphic, frame: i32, flipped_x: bool) -> (i32, i32) {
    let (_, _, w, _) = frame_rect(g, frame);
    let (ox, oy) = if !g.frame_rects.is_empty() {
        let r = &g.frame_rects[if (frame as usize) < g.frame_rects.len() && frame >= 0 { frame as usize } else { 0 }];
        (r.offset_x as i32, r.offset_y as i32)
    } else {
        (0, 0)
    };
    (if flipped_x { ox + w - g.hotspot.0 } else { g.hotspot.0 - ox }, g.hotspot.1 - oy)
}

/// `GetMaskStride()`
fn mask_stride(g: &GenericGraphic) -> i32 {
    if g.mask_stride > 0 { g.mask_stride } else { g.frame_configuration.0 * g.frame_dimensions.0 }
}

/// `IsMaskPixelSolid()`
fn mask_pixel(mask: &[u8], index: i32) -> bool {
    index >= 0 && mask.get((index >> 3) as usize).is_some_and(|b| b & (1 << (index & 7)) != 0)
}

/// The per-pixel box of an actor's current frame
fn frame_box(a: &ActorBase, res: &Animation) -> (Aabb, (i32, i32, i32, i32)) {
    let g = res.base.as_ref().unwrap();
    let frame = a.renderer.current_frame.min(res.frame_count - 1);
    let rect = frame_rect(g, frame);
    let anchor = frame_anchor(g, frame, a.has(state::IS_FACING_LEFT));
    let mut b = Aabb { l: a.pos.x - anchor.0 as f32, t: a.pos.y - anchor.1 as f32, r: rect.2 as f32, b: rect.3 as f32 };
    b.b += b.t;
    b.r += b.l;
    (b, rect)
}

/// `IsCollidingWith(other)`
pub fn is_colliding_with(a: &ActorBase, other: &ActorBase) -> bool {
    let per_pixel1 = !a.has(state::SKIP_PER_PIXEL_COLLISIONS);
    let per_pixel2 = !other.has(state::SKIP_PER_PIXEL_COLLISIONS);
    let (rot1, rot2) = (a.renderer.rotation.abs() > 0.1, other.renderer.rotation.abs() > 0.1);
    if (per_pixel1 && rot1) || (per_pixel2 && rot2) {
        if !per_pixel1 && rot2 {
            return is_colliding_with_angled_aabb(other, &a.aabb_inner);
        } else if !per_pixel2 && rot1 {
            return is_colliding_with_angled_aabb(a, &other.aabb_inner);
        }
        return is_colliding_with_angled(a, other);
    }
    let (res1, res2) = match (a.active_animation(), other.active_animation()) {
        (Some(r1), Some(r2)) => (r1, r2),
        (Some(_), None) => return is_colliding_with_aabb(a, &other.aabb_inner),
        (None, Some(_)) => return is_colliding_with_aabb(other, &a.aabb_inner),
        (None, None) => return false,
    };
    let (pix1, rect1) = frame_box(a, res1);
    let (pix2, rect2) = frame_box(other, res2);
    let aabb1 = if per_pixel1 { pix1 } else { a.aabb_inner };
    let aabb2 = if per_pixel2 { pix2 } else { other.aabb_inner };
    let inter = intersect(&aabb1, &aabb2);
    if inter.r <= 0.0 || inter.b <= 0.0 {
        return false;
    }

    if !per_pixel1 || !per_pixel2 {
        if per_pixel1 == per_pixel2 {
            return true;
        }
        // one per pixel against the other's hitbox
        let (res, facing_left, hit, aabb, rect) = if per_pixel1 {
            (res1, a.has(state::IS_FACING_LEFT), &other.aabb_inner, aabb1, rect1)
        } else {
            (res2, other.has(state::IS_FACING_LEFT), &a.aabb_inner, aabb2, rect2)
        };
        let g = res.base.as_ref().unwrap();
        let x1 = cmax(inter.l, hit.l) as i32;
        let y1 = cmax(inter.t, hit.t) as i32;
        let x2 = cmin(inter.r, hit.r) as i32;
        let y2 = cmin(inter.b, hit.b) as i32;
        let xs = aabb.l as i32;
        let (dx, dy) = (rect.0, rect.1 - aabb.t as i32);
        let stride = mask_stride(g);
        let Some(p) = g.mask.as_deref() else { return overlaps(&a.aabb_inner, &other.aabb_inner) };
        let mut i = x1;
        while i < x2 {
            let mut j = y1;
            while j < y2 {
                let mut i1 = i - xs;
                if facing_left {
                    i1 = rect.2 - i1 - 1;
                }
                if mask_pixel(p, (j + dy) * stride + i1 + dx) {
                    return true;
                }
                j += PER_PIXEL_COLLISION_STEP;
            }
            i += PER_PIXEL_COLLISION_STEP;
        }
    } else {
        let (x1, y1, x2, y2) = (inter.l as i32, inter.t as i32, inter.r as i32, inter.b as i32);
        let (x1s, x2s) = (aabb1.l as i32, aabb2.l as i32);
        let (g1, g2) = (res1.base.as_ref().unwrap(), res2.base.as_ref().unwrap());
        let (dx1, dy1, stride1) = (rect1.0, rect1.1 - aabb1.t as i32, mask_stride(g1));
        let (dx2, dy2, stride2) = (rect2.0, rect2.1 - aabb2.t as i32, mask_stride(g2));
        let (Some(p1), Some(p2)) = (g1.mask.as_deref(), g2.mask.as_deref()) else {
            return overlaps(&a.aabb_inner, &other.aabb_inner);
        };
        let (left1, left2) = (a.has(state::IS_FACING_LEFT), other.has(state::IS_FACING_LEFT));
        let mut i = x1;
        while i < x2 {
            let mut j = y1;
            while j < y2 {
                let mut i1 = i - x1s;
                if left1 {
                    i1 = rect1.2 - i1 - 1;
                }
                let mut i2 = i - x2s;
                if left2 {
                    i2 = rect2.2 - i2 - 1;
                }
                if mask_pixel(p1, (j + dy1) * stride1 + i1 + dx1) && mask_pixel(p2, (j + dy2) * stride2 + i2 + dx2) {
                    return true;
                }
                j += PER_PIXEL_COLLISION_STEP;
            }
            i += PER_PIXEL_COLLISION_STEP;
        }
    }
    false
}

/// `IsCollidingWith(aabb)`
pub fn is_colliding_with_aabb(a: &ActorBase, aabb: &Aabb) -> bool {
    if a.has(state::SKIP_PER_PIXEL_COLLISIONS) {
        return overlaps(aabb, &a.aabb_inner);
    }
    if a.renderer.rotation.abs() > 0.1 {
        return is_colliding_with_angled_aabb(a, aabb);
    }
    let Some(res) = a.active_animation() else { return false };
    let (own, rect) = frame_box(a, res);
    let inter = intersect(aabb, &own);
    if inter.r <= 0.0 || inter.b <= 0.0 {
        return false;
    }
    let x1 = cmax(inter.l, aabb.l) as i32;
    let y1 = cmax(inter.t, aabb.t) as i32;
    let x2 = cmin(inter.r, aabb.r) as i32;
    let y2 = cmin(inter.b, aabb.b) as i32;
    let xs = own.l as i32;
    let (dx, dy) = (rect.0, rect.1 - own.t as i32);
    let g = res.base.as_ref().unwrap();
    let stride = mask_stride(g);
    let Some(p) = g.mask.as_deref() else { return overlaps(aabb, &a.aabb_inner) };
    let left = a.has(state::IS_FACING_LEFT);
    let mut i = x1;
    while i < x2 {
        let mut j = y1;
        while j < y2 {
            let mut i1 = i - xs;
            if left {
                i1 = rect.2 - i1 - 1;
            }
            if mask_pixel(p, (j + dy) * stride + i1 + dx) {
                return true;
            }
            j += PER_PIXEL_COLLISION_STEP;
        }
        i += PER_PIXEL_COLLISION_STEP;
    }
    false
}

/// nCine's `Matrix4x4f` (columns: `m[col][row]`), with its operations in the same float order
#[derive(Clone, Copy)]
struct Mat4([[f32; 4]; 4]);

impl Mat4 {
    fn translation(x: f32, y: f32) -> Self {
        Mat4([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, y, 0.0, 1.0]])
    }

    fn scaling(x: f32, y: f32) -> Self {
        Mat4([[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    fn rotation_z(r: f32) -> Self {
        let (c, s) = (r.cos(), r.sin());
        Mat4([[c, s, 0.0, 0.0], [-s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    fn mul(&self, b: &Mat4) -> Mat4 {
        let a = &self.0;
        let mut out = [[0.0f32; 4]; 4];
        for (col, o) in out.iter_mut().enumerate() {
            for (row, v) in o.iter_mut().enumerate() {
                *v = a[0][row] * b.0[col][0] + a[1][row] * b.0[col][1] + a[2][row] * b.0[col][2] + a[3][row] * b.0[col][3];
            }
        }
        Mat4(out)
    }

    /// `Vector3f(x, y, 0) * m`
    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.0;
        let z = 0.0f32;
        (m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0], m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1])
    }

    /// `Inverse()` (GLM's cofactor expansion, in its float order)
    fn inverse(&self) -> Mat4 {
        let m = &self.0;
        let c00 = m[2][2] * m[3][3] - m[3][2] * m[2][3];
        let c02 = m[1][2] * m[3][3] - m[3][2] * m[1][3];
        let c03 = m[1][2] * m[2][3] - m[2][2] * m[1][3];
        let c04 = m[2][1] * m[3][3] - m[3][1] * m[2][3];
        let c06 = m[1][1] * m[3][3] - m[3][1] * m[1][3];
        let c07 = m[1][1] * m[2][3] - m[2][1] * m[1][3];
        let c08 = m[2][1] * m[3][2] - m[3][1] * m[2][2];
        let c10 = m[1][1] * m[3][2] - m[3][1] * m[1][2];
        let c11 = m[1][1] * m[2][2] - m[2][1] * m[1][2];
        let c12 = m[2][0] * m[3][3] - m[3][0] * m[2][3];
        let c14 = m[1][0] * m[3][3] - m[3][0] * m[1][3];
        let c15 = m[1][0] * m[2][3] - m[2][0] * m[1][3];
        let c16 = m[2][0] * m[3][2] - m[3][0] * m[2][2];
        let c18 = m[1][0] * m[3][2] - m[3][0] * m[1][2];
        let c19 = m[1][0] * m[2][2] - m[2][0] * m[1][2];
        let c20 = m[2][0] * m[3][1] - m[3][0] * m[2][1];
        let c22 = m[1][0] * m[3][1] - m[3][0] * m[1][1];
        let c23 = m[1][0] * m[2][1] - m[2][0] * m[1][1];
        let fac0 = [c00, c00, c02, c03];
        let fac1 = [c04, c04, c06, c07];
        let fac2 = [c08, c08, c10, c11];
        let fac3 = [c12, c12, c14, c15];
        let fac4 = [c16, c16, c18, c19];
        let fac5 = [c20, c20, c22, c23];
        let vec0 = [m[1][0], m[0][0], m[0][0], m[0][0]];
        let vec1 = [m[1][1], m[0][1], m[0][1], m[0][1]];
        let vec2 = [m[1][2], m[0][2], m[0][2], m[0][2]];
        let vec3 = [m[1][3], m[0][3], m[0][3], m[0][3]];
        // a * b - c * d + e * f, per component
        let f = |a: [f32; 4], b: [f32; 4], c: [f32; 4], d: [f32; 4], e: [f32; 4], g: [f32; 4]| {
            let mut r = [0.0f32; 4];
            for i in 0..4 {
                r[i] = a[i] * b[i] - c[i] * d[i] + e[i] * g[i];
            }
            r
        };
        let inv0 = f(vec1, fac0, vec2, fac1, vec3, fac2);
        let inv1 = f(vec0, fac0, vec2, fac3, vec3, fac4);
        let inv2 = f(vec0, fac1, vec1, fac3, vec3, fac5);
        let inv3 = f(vec0, fac2, vec1, fac4, vec2, fac5);
        let sign_a = [1.0f32, -1.0, 1.0, -1.0];
        let sign_b = [-1.0f32, 1.0, -1.0, 1.0];
        let mut inv = [[0.0f32; 4]; 4];
        for i in 0..4 {
            inv[0][i] = inv0[i] * sign_a[i];
            inv[1][i] = inv1[i] * sign_b[i];
            inv[2][i] = inv2[i] * sign_a[i];
            inv[3][i] = inv3[i] * sign_b[i];
        }
        let row0 = [inv[0][0], inv[1][0], inv[2][0], inv[3][0]];
        let dot0 = [m[0][0] * row0[0], m[0][1] * row0[1], m[0][2] * row0[2], m[0][3] * row0[3]];
        let dot1 = (dot0[0] + dot0[1]) + (dot0[2] + dot0[3]);
        let one_over_det = 1.0 / dot1;
        for c in inv.iter_mut() {
            for v in c.iter_mut() {
                *v *= one_over_det;
            }
        }
        Mat4(inv)
    }

    /// `Translation(pos) * RotationZ(rotation) * [Scaling(-1, 1, 1) when facing left *] Translation(ax, ay)`
    fn placement(a: &ActorBase, ax: f32, ay: f32) -> Mat4 {
        let mut t = Mat4::translation(ax, ay);
        if a.has(state::IS_FACING_LEFT) {
            t = Mat4::scaling(-1.0, 1.0).mul(&t);
        }
        Mat4::translation(a.pos.x, a.pos.y).mul(&Mat4::rotation_z(a.renderer.rotation)).mul(&t)
    }

    /// The bounds of the transformed `w` x `h` rectangle at the origin (left, top, right, bottom)
    fn bounds(&self, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let tl = self.apply(0.0, 0.0);
        let tr = self.apply(w, 0.0);
        let bl = self.apply(0.0, h);
        let br = self.apply(w, h);
        let min_x = cmin(cmin(tl.0, tr.0), cmin(bl.0, br.0));
        let min_y = cmin(cmin(tl.1, tr.1), cmin(bl.1, br.1));
        let max_x = cmax(cmax(tl.0, tr.0), cmax(bl.0, br.0));
        let max_y = cmax(cmax(tl.1, tr.1), cmax(bl.1, br.1));
        (min_x, min_y, max_x, max_y)
    }
}

/// `IsCollidingWithAngled(aabb)`: a rotated actor's current frame, pixel by pixel, against a box
pub fn is_colliding_with_angled_aabb(a: &ActorBase, aabb: &Aabb) -> bool {
    let Some(res) = a.active_animation() else { return false };
    let g = res.base.as_ref().unwrap();
    let frame = a.renderer.current_frame.min(res.frame_count - 1);
    let rect = frame_rect(g, frame);
    let anchor = frame_anchor(g, frame, false);
    let t = Mat4::placement(a, -anchor.0 as f32, -anchor.1 as f32);
    let (width, height) = (rect.2, rect.3);
    let (l, tp, r, b) = t.bounds(width as f32, height as f32);
    let own = Aabb { l: l.floor(), t: tp.floor(), r: r.ceil(), b: b.ceil() };
    if !overlaps(aabb, &own) {
        return false;
    }
    let step = PER_PIXEL_COLLISION_STEP as f32;
    let step_x = (t.0[0][0] * step, t.0[0][1] * step);
    let step_y = (t.0[1][0] * step, t.0[1][1] * step);
    let mut y_pos = t.apply(0.0, 0.0);
    let (dx, dy) = (rect.0, rect.1);
    let stride = mask_stride(g);
    let Some(p) = g.mask.as_deref() else { return overlaps(aabb, &a.aabb_inner) };
    let mut y1 = 0;
    while y1 < height {
        let mut pos = y_pos;
        let mut x1 = 0;
        while x1 < width {
            let (x2, y2) = (pos.0.round() as i32, pos.1.round() as i32);
            if mask_pixel(p, (y1 + dy) * stride + x1 + dx) && (x2 as f32) >= aabb.l && (x2 as f32) < aabb.r && (y2 as f32) >= aabb.t && (y2 as f32) < aabb.b {
                return true;
            }
            pos = (pos.0 + step_x.0, pos.1 + step_x.1);
            x1 += PER_PIXEL_COLLISION_STEP;
        }
        y_pos = (y_pos.0 + step_y.0, y_pos.1 + step_y.1);
        y1 += PER_PIXEL_COLLISION_STEP;
    }
    false
}

/// `IsCollidingWithAngled(other)`: two per-pixel actors, one or both rotated, pixel by pixel
fn is_colliding_with_angled(a: &ActorBase, other: &ActorBase) -> bool {
    let (Some(res1), Some(res2)) = (a.active_animation(), other.active_animation()) else { return false };
    let (g1, g2) = (res1.base.as_ref().unwrap(), res2.base.as_ref().unwrap());
    let f1 = a.renderer.current_frame.min(res1.frame_count - 1);
    let f2 = other.renderer.current_frame.min(res2.frame_count - 1);
    let (rect1, rect2) = (frame_rect(g1, f1), frame_rect(g2, f2));
    let (an1, an2) = (frame_anchor(g1, f1, false), frame_anchor(g2, f2, false));
    let t1 = Mat4::placement(a, -an1.0 as f32, -an1.1 as f32);
    let t2 = Mat4::placement(other, -an2.0 as f32, -an2.1 as f32);
    let (w1, h1, w2, h2) = (rect1.2, rect1.3, rect2.2, rect2.3);
    let b = |t: &Mat4, w: i32, h: i32| {
        let (l, tp, r, bt) = t.bounds(w as f32, h as f32);
        Aabb { l: l.floor(), t: tp.floor(), r: r.ceil(), b: bt.ceil() }
    };
    if !overlaps(&b(&t1, w1, h1), &b(&t2, w2, h2)) {
        return false;
    }
    let a_to_b = t2.inverse().mul(&t1);
    let step = PER_PIXEL_COLLISION_STEP as f32;
    let step_x = (a_to_b.0[0][0] * step, a_to_b.0[0][1] * step);
    let step_y = (a_to_b.0[1][0] * step, a_to_b.0[1][1] * step);
    let mut y_pos = a_to_b.apply(0.0, 0.0);
    let (stride1, stride2) = (mask_stride(g1), mask_stride(g2));
    let (Some(p1), Some(p2)) = (g1.mask.as_deref(), g2.mask.as_deref()) else { return overlaps(&a.aabb_inner, &other.aabb_inner) };
    let mut y1 = 0;
    while y1 < h1 {
        let mut pos = y_pos;
        let mut x1 = 0;
        while x1 < w1 {
            let (x2, y2) = (pos.0.round() as i32, pos.1.round() as i32);
            if x2 >= 0 && x2 < w2 && y2 >= 0 && y2 < h2
                && mask_pixel(p1, (y1 + rect1.1) * stride1 + x1 + rect1.0)
                && mask_pixel(p2, (y2 + rect2.1) * stride2 + x2 + rect2.0)
            {
                return true;
            }
            pos = (pos.0 + step_x.0, pos.1 + step_x.1);
            x1 += PER_PIXEL_COLLISION_STEP;
        }
        y_pos = (y_pos.0 + step_y.0, y_pos.1 + step_y.1);
        y1 += PER_PIXEL_COLLISION_STEP;
    }
    false
}
