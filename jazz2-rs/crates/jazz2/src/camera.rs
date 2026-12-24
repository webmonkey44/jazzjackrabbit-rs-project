//! `Rendering::PlayerViewport`'s camera (`InitializeCamera()`, `UpdateCamera()`, `WarpCameraToTarget()`,
//! `ShakeCameraView()`): the look-ahead in the direction of travel, the vertical deadzone, the shake, and the
//! view bounds easing towards `LimitCameraView()`'s target. It runs after each step, as `OnEndFrame()` does,
//! and writes the result back to the level, where the scripts read it (`jjP.cameraX`), as in the windowed C++
//! game. Headless and in lockstep the level's camera only moves in a warp.
//!
//! One difference: the C++ shake draws from the game's generator (`nCine::Random()`), which a headless run
//! never does; here it has its own, so the game's random numbers stay the same with or without a window.

use jazz2_core::actors::Vec2;
use jazz2_core::level::Level;

const CAMERA_STICK_SPEED: f32 = 1.0;
const LOOK_AHEAD_FACTOR_X: f32 = 22.0;
const LOOK_AHEAD_FACTOR_Y: f32 = 14.0;
const MAX_LOOK_AHEAD_FRACTION: f32 = 0.4;
const LOOK_AHEAD_SMOOTHING: f32 = 0.04;
/// how long a frozen camera takes to its spot or back to the player: a straight line in 32 ticks of JJ2's 70 a
/// second (JJ2+, measured), in frames (`FrameTimer::FramesPerSecond` 60)
const CAMERA_FREEZE_TIME: f32 = 32.0 * 60.0 / 70.0;
const LOOK_AHEAD_FREEZE_THRESHOLD: f32 = 4.0;
const VERTICAL_DEADZONE: f32 = 24.0;
const VERTICAL_RECENTER: f32 = 0.05;
const VERTICAL_RECENTER_THRESHOLD: f32 = 4.0;

fn lerp(a: f32, b: f32, ratio: f32) -> f32 {
    a + ratio * (b - a)
}

/// `std::clamp()`: `lo` when below it, else `hi` when above it (no panic when the range is empty)
fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

fn lerp_by_time(a: f32, b: f32, ratio: f32, time_mult: f32) -> f32 {
    a + (1.0 - (1.0 - ratio).powf(time_mult)) * (b - a)
}

/// x, y, w, h
type Rect = [f32; 4];

pub struct Camera {
    /// `_cameraPos`: the view's middle
    pub pos: Vec2,
    last_pos: Vec2,
    view_center_y: f32,
    distance_factor: Vec2,
    /// `OverrideCamera()`: where a script holds the view's middle (infinite: follows the player), where the move
    /// there (or back) started (infinite: not frozen) and how far along it is (1: arrived)
    freeze_target: Vec2,
    freeze_from: Vec2,
    freeze_progress: Vec2,
    shake_duration: f32,
    shake_offset: Vec2,
    view_bounds: Rect,
    /// the level's bounds as last seen (a change is a `LimitCameraView()`)
    bounds_seen: (i32, i32, i32, i32),
    half: (i32, i32),
    view_w: f32,
    rng: u32,
    /// `_ambientLight.W`: eased toward the level's `ambient_light_target`
    pub ambient: f32,
}

fn player1(lvl: &mut Level) -> Option<(Vec2, Vec2)> {
    let id = *lvl.players.first()?;
    lvl.actor(id).map(|a| (a.base().pos, a.base().speed))
}

fn rect_of(b: (i32, i32, i32, i32)) -> Rect {
    [b.0 as f32, b.1 as f32, b.2 as f32, b.3 as f32]
}

impl Camera {
    /// `InitializeCamera()`
    pub fn new(lvl: &mut Level, w: usize, h: usize) -> Self {
        let half = (w as i32 / 2, h as i32 / 2);
        let vb = rect_of(lvl.level_bounds);
        let mut c = Camera {
            pos: Vec2::default(),
            last_pos: Vec2::default(),
            view_center_y: 0.0,
            distance_factor: Vec2::default(),
            freeze_target: Vec2 { x: f32::INFINITY, y: f32::INFINITY },
            freeze_from: Vec2 { x: f32::INFINITY, y: f32::INFINITY },
            freeze_progress: Vec2 { x: 1.0, y: 1.0 },
            shake_duration: 0.0,
            shake_offset: Vec2::default(),
            view_bounds: vb,
            bounds_seen: lvl.level_bounds,
            half,
            view_w: w as f32,
            rng: 0x2545_f491,
            ambient: lvl.ambient_light_target,
        };
        if let Some((focus, _)) = player1(lvl) {
            let (hx, hy) = (half.0 as f32, half.1 as f32);
            c.pos.x = if vb[2] > hx * 2.0 {
                clamp(focus.x, vb[0] + hx, vb[0] + vb[2] - hx).round()
            } else {
                (vb[0] + vb[2] * 0.5).round()
            };
            c.pos.y = if vb[3] > hy * 2.0 {
                clamp(focus.y, vb[1] + hy, vb[1] + vb[3] - hy).round()
            } else {
                (vb[1] + vb[3] * 0.5).round()
            };
            c.last_pos = c.pos;
        }
        lvl.cameras[0] = c.pos;
        c
    }

    fn next_float(&mut self, lo: f32, hi: f32) -> f32 {
        // xorshift32
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        lo + (x >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
    }

    /// `LimitCameraView()` as the level's bounds show it: the whole level snaps the view; a narrower part is
    /// widened to the view and eased towards, the view first pulled in to 60% of its width left of the camera
    fn target_bounds(&mut self, lvl: &Level) -> Rect {
        let b = lvl.level_bounds;
        let mut t = rect_of(b);
        let whole = b.0 == 0 && b.2 == lvl.tile_map_width();
        if !whole && t[2] < self.view_w {
            t[0] -= self.view_w - t[2];
            t[2] = self.view_w;
        }
        if b != self.bounds_seen {
            self.bounds_seen = b;
            if whole {
                self.view_bounds = t;
            } else {
                let limit = self.pos.x - self.view_w * 0.6;
                if self.view_bounds[0] < limit {
                    self.view_bounds[2] += self.view_bounds[0] - limit;
                    self.view_bounds[0] = limit;
                }
            }
        }
        t
    }

    /// `WarpCameraToTarget()`s and `ShakeCameraView()`s of the step, then `UpdateCamera()`
    pub fn update(&mut self, lvl: &mut Level, time_mult: f32) {
        // Ambient light transition
        let target = lvl.ambient_light_target;
        if std::mem::take(&mut lvl.ambient_light_snap) {
            self.ambient = target;
        } else if self.ambient != target {
            let step = time_mult * 0.012;
            if (self.ambient - target).abs() < step {
                self.ambient = target;
            } else {
                self.ambient += step * if target < self.ambient { -1.0 } else { 1.0 };
            }
        }
        let warps = std::mem::take(&mut lvl.camera_fx.warps);
        for (index, fast) in warps {
            if index != 0 {
                continue;
            }
            let focus = lvl.cameras[0];
            self.pos = focus;
            self.last_pos = focus;
            self.view_center_y = focus.y;
            if !fast {
                self.distance_factor = Vec2::default();
            }
        }
        for (index, x, y, corner, instant) in std::mem::take(&mut lvl.camera_fx.overrides) {
            if index == 0 {
                self.override_camera(x, y, corner, instant);
            }
        }
        let shakes = std::mem::take(&mut lvl.camera_fx.shakes);
        for (index, duration) in shakes {
            if index == 0 && self.shake_duration < duration {
                self.shake_duration = duration;
            }
        }
        let Some((focus, speed)) = player1(lvl) else {
            return;
        };

        // the view bounds animation
        let target = self.target_bounds(lvl);
        if self.view_bounds != target {
            if (self.view_bounds[0] - target[0]).abs() < 2.0 {
                self.view_bounds = target;
            } else {
                const TRANSITION_SPEED: f32 = 0.02;
                let dx = (target[0] - self.view_bounds[0]) * TRANSITION_SPEED * time_mult;
                self.view_bounds[0] += dx;
                self.view_bounds[2] -= dx;
            }
        }

        let (hx, hy) = (self.half.0 as f32, self.half.1 as f32);
        // the look-ahead: none for a player pushing into a wall
        let mut focus_speed = speed;
        let moved = Vec2 {
            x: focus.x - self.last_pos.x,
            y: focus.y - self.last_pos.y,
        };
        self.last_pos = focus;
        // (a frozen axis has no look-ahead)
        if self.freeze_from.x.is_finite() || moved.x.abs() < 0.01 {
            focus_speed.x = 0.0;
        }
        if self.freeze_from.y.is_finite() || moved.y.abs() < 0.01 {
            focus_speed.y = 0.0;
        }
        let (vx, vy) = (focus_speed.x.abs(), focus_speed.y.abs());
        let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
        let target_x = if vx > CAMERA_STICK_SPEED {
            sign(focus_speed.x)
                * ((vx - CAMERA_STICK_SPEED) * LOOK_AHEAD_FACTOR_X)
                    .min(hx * MAX_LOOK_AHEAD_FRACTION)
        } else {
            0.0
        };
        let target_y = if vy > CAMERA_STICK_SPEED {
            sign(focus_speed.y)
                * ((vy - CAMERA_STICK_SPEED) * LOOK_AHEAD_FACTOR_Y)
                    .min(hy * MAX_LOOK_AHEAD_FRACTION)
        } else {
            0.0
        };
        if target_x != 0.0 || self.distance_factor.x.abs() >= LOOK_AHEAD_FREEZE_THRESHOLD {
            self.distance_factor.x = lerp_by_time(
                self.distance_factor.x,
                target_x,
                LOOK_AHEAD_SMOOTHING,
                time_mult,
            );
        }
        if target_y != 0.0 || self.distance_factor.y.abs() >= LOOK_AHEAD_FREEZE_THRESHOLD {
            self.distance_factor.y = lerp_by_time(
                self.distance_factor.y,
                target_y,
                LOOK_AHEAD_SMOOTHING,
                time_mult,
            );
        }

        // the vertical deadzone
        let offset = focus.y - self.view_center_y;
        if offset > VERTICAL_DEADZONE {
            self.view_center_y = focus.y - VERTICAL_DEADZONE;
        } else if offset < -VERTICAL_DEADZONE {
            self.view_center_y = focus.y + VERTICAL_DEADZONE;
        } else if offset.abs() >= VERTICAL_RECENTER_THRESHOLD {
            self.view_center_y =
                lerp_by_time(self.view_center_y, focus.y, VERTICAL_RECENTER, time_mult);
        }

        if self.shake_duration > 0.0 {
            self.shake_duration -= time_mult;
            if self.shake_duration <= 0.0 {
                self.shake_offset = Vec2::default();
            } else {
                let factor = 0.1 * time_mult;
                let fade = (self.shake_duration * 0.1).min(1.0);
                let rx = self.next_float(-0.2, 0.2);
                self.shake_offset.x = lerp(self.shake_offset.x, rx * hx, factor) * fade;
                let ry = self.next_float(-0.2, 0.2);
                self.shake_offset.y = lerp(self.shake_offset.y, ry * hy, factor) * fade;
            }
        }

        // the base locked to the player plus the whole-pixel lead, inside the bounds (`UnalignedViewport` off)
        let vb = self.view_bounds;
        self.pos.x = if vb[2] > hx * 2.0 {
            (clamp(
                focus.x + self.distance_factor.x.round(),
                vb[0] + hx,
                vb[0] + vb[2] - hx,
            ) + self.shake_offset.x)
                .floor()
        } else {
            (vb[0] + vb[2] * 0.5 + self.shake_offset.x).floor()
        };
        self.pos.y = if vb[3] > hy * 2.0 {
            (clamp(
                self.view_center_y + self.distance_factor.y.round(),
                vb[1] + hy - 1.0,
                vb[1] + vb[3] - hy - 2.0,
            ) + self.shake_offset.y)
                .floor()
        } else {
            (vb[1] + vb[3] * 0.5 + self.shake_offset.y).floor()
        };
        // a frozen axis is held where the script said; unless told to jump it gets there, or back to where the player
        // would be (not limited to the level), in a straight line in 32 ticks; then it is kept within the level
        let hold = |from: &mut f32, target: f32, progress: &mut f32, follow: f32, pos: &mut f32, shake: f32, lo: f32, hi: f32, fits: bool| {
            if from.is_infinite() {
                return;
            }
            *progress = (*progress + time_mult / CAMERA_FREEZE_TIME).min(1.0);
            if target.is_infinite() && *progress >= 1.0 {
                *from = f32::INFINITY;
                return;
            }
            if !fits {
                return;
            }
            let goal = if target.is_infinite() { follow } else { target };
            let v = clamp(*from + (goal - *from) * *progress, lo, hi);
            *pos = (v + shake).floor();
        };
        let (shx, shy) = (self.shake_offset.x, self.shake_offset.y);
        let (fx, fy) = (focus.x + self.distance_factor.x.round(), self.view_center_y + self.distance_factor.y.round());
        hold(&mut self.freeze_from.x, self.freeze_target.x, &mut self.freeze_progress.x, fx, &mut self.pos.x, shx, vb[0] + hx, vb[0] + vb[2] - hx, vb[2] > hx * 2.0);
        hold(&mut self.freeze_from.y, self.freeze_target.y, &mut self.freeze_progress.y, fy, &mut self.pos.y, shy, vb[1] + hy - 1.0, vb[1] + vb[3] - hy - 2.0, vb[3] > hy * 2.0);
        lvl.cameras[0] = self.pos;
    }

    /// `OverrideCamera()`: x, y as in [`CameraFx::overrides`](jazz2_core::level::CameraFx)
    fn override_camera(&mut self, x: f32, y: f32, corner: bool, instant: bool) {
        let set = |v: f32, half: f32, target: &mut f32, from: &mut f32, progress: &mut f32, now: f32| {
            if v.is_nan() || (v.is_infinite() && from.is_infinite()) {
                return;
            }
            *target = if v.is_infinite() { f32::INFINITY } else if corner { v + half } else { v };
            if instant {
                *from = *target;
                *progress = 1.0;
            } else {
                *from = now;
                *progress = 0.0;
            }
        };
        let (hx, hy) = (self.half.0 as f32, self.half.1 as f32);
        let (nx, ny) = (self.pos.x - self.shake_offset.x, self.pos.y - self.shake_offset.y);
        set(x, hx, &mut self.freeze_target.x, &mut self.freeze_from.x, &mut self.freeze_progress.x, nx);
        set(y, hy, &mut self.freeze_target.y, &mut self.freeze_from.y, &mut self.freeze_progress.y, ny);
    }
}
