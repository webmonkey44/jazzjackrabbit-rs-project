//! `GenerateRaceRouteFromGeometry()` (RaceRouteGenerator.cpp): race checkpoints for levels without authored
//! waypoints. It traces the route a player walks (spawn, out to the farthest reachable point, back to the
//! "Set Lap" warp) with a coarse movement model and keeps the route's corners as checkpoints.

use crate::res_race::{Checkpoint, Track};
use jazz2_core::event_type::EventType;
use jazz2_core::level::Level;
use std::collections::{HashMap, VecDeque};

const TS: i32 = 32;
/// the jump and boost envelope, in tiles
const JUMP_HEIGHT: i32 = 7;
const JUMP_REACH_X: i32 = 10;
const JUMP_DROP_Y: i32 = 6;
const BOOST_HEIGHT: i32 = 64;
const BOOST_REACH_X: i32 = 3;
const H_SPRING_REACH_X: i32 = 16;
const POLE_REACH_Y: i32 = 8;
const MAX_CHECKPOINTS: i32 = 100;

struct Grid<'a> {
    lvl: &'a Level,
    w: i32,
    h: i32,
    spring: Vec<u8>,
    boost: Vec<u8>,
    lift: Vec<u8>,
    surface: Vec<u8>,
    tube: Vec<u8>,
    warp_jump: HashMap<(i32, i32), (i32, i32)>,
}

impl Grid<'_> {
    fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.w && y < self.h
    }
    fn at(&self, v: &[u8], x: i32, y: i32) -> u8 {
        if self.inside(x, y) {
            v[(x + y * self.w) as usize]
        } else {
            0
        }
    }
    /// empty, destructible or one-way; trigger tiles count as open
    fn is_free(&self, x: i32, y: i32) -> bool {
        let t = &self.lvl.tile_map;
        if t.is_tile_trigger(x, y) {
            return true;
        }
        t.is_tile_empty(x, y) || t.is_tile_destructible(x, y) || t.is_tile_one_way(x, y)
    }
    fn is_one_way(&self, x: i32, y: i32) -> bool {
        self.inside(x, y) && self.lvl.tile_map.is_tile_one_way(x, y)
    }
    fn spring_at(&self, x: i32, y: i32) -> u8 {
        self.at(&self.spring, x, y)
    }
    fn boost_at(&self, x: i32, y: i32) -> i32 {
        self.at(&self.boost, x, y) as i32
    }
    fn is_lift(&self, x: i32, y: i32) -> bool {
        self.at(&self.lift, x, y) != 0
    }
    fn is_pole(&self, x: i32, y: i32) -> bool {
        self.at(&self.lift, x, y) == 2
    }
    fn on_surface(&self, x: i32, y: i32) -> bool {
        self.at(&self.surface, x, y) != 0
    }
    fn is_tube(&self, x: i32, y: i32) -> bool {
        self.at(&self.tube, x, y) != 0
    }
    fn occupiable(&self, x: i32, y: i32) -> bool {
        self.inside(x, y) && (self.is_free(x, y) || self.is_tube(x, y) || self.is_lift(x, y))
    }
    fn has_ground(&self, x: i32, y: i32) -> bool {
        y + 1 >= self.h
            || !self.is_free(x, y + 1)
            || self.is_one_way(x, y + 1)
            || self.on_surface(x, y)
            || self.on_surface(x, y + 1)
            || self.spring_at(x, y) != 0
            || self.spring_at(x, y + 1) != 0
    }
    fn find_seed(&self, t: (i32, i32)) -> (i32, i32) {
        if self.occupiable(t.0, t.1) {
            return t;
        }
        for r in 1..=6 {
            for dy in -r..=r {
                for dx in -r..=r {
                    if self.occupiable(t.0 + dx, t.1 + dy) {
                        return (t.0 + dx, t.1 + dy);
                    }
                }
            }
        }
        (-1, -1)
    }
    /// a clear arc from (sx,sy) to (sx+dx,sy+dy): the apex row, or `i32::MAX`
    fn jump_apex(&self, sx: i32, sy: i32, dx: i32, dy: i32, max_up: i32) -> i32 {
        let (ex, ey) = (sx + dx, sy + dy);
        let (x0, x1) = (sx.min(ex), sx.max(ex));
        let apex_start = sy.min(ey);
        let mut apex_y = apex_start;
        while apex_y >= sy - max_up {
            // a ceiling above the start: no higher apex either
            if (apex_y..sy).rev().any(|yy| !self.is_free(sx, yy)) {
                break;
            }
            if (x0..=x1).any(|xx| !self.is_free(xx, apex_y)) {
                apex_y -= 1;
                continue;
            }
            // descending: a one-way platform is solid from above
            if !((apex_y + 1)..=ey).any(|yy| !self.is_free(ex, yy) || self.is_one_way(ex, yy)) {
                return apex_y;
            }
            apex_y -= 1;
        }
        i32::MAX
    }
    fn jump_clear(&self, sx: i32, sy: i32, dx: i32, dy: i32, max_up: i32) -> bool {
        self.jump_apex(sx, sy, dx, dy, max_up) != i32::MAX
    }

    /// The gravity-aware BFS: `dist`/`parent` per tile, the farthest grounded tile and the visited count
    fn bfs(&self, start: (i32, i32), blocked: Option<&[u8]>, parent: &mut [i32], dist: &mut [i32], use_warps: bool) -> ((i32, i32), i32) {
        let w = self.w;
        let mut q = VecDeque::new();
        dist[(start.0 + start.1 * w) as usize] = 0;
        let mut far = start;
        let mut far_dist = 0;
        let mut visited = 0;
        q.push_back(start);
        let blocked_at = |i: usize| blocked.is_some_and(|b| b[i] != 0);
        macro_rules! try_add {
            ($tx:expr, $ty:expr, $cd:expr, $ci:expr) => {{
                let (tx, ty) = ($tx, $ty);
                if self.occupiable(tx, ty) {
                    let ni = (tx + ty * w) as usize;
                    if dist[ni] < 0 && !blocked_at(ni) {
                        dist[ni] = $cd + 1;
                        parent[ni] = $ci;
                        q.push_back((tx, ty));
                    }
                }
            }};
        }
        macro_rules! try_add_raw {
            ($tx:expr, $ty:expr, $cd:expr, $ci:expr) => {{
                let (tx, ty) = ($tx, $ty);
                if self.inside(tx, ty) {
                    let ni = (tx + ty * w) as usize;
                    if dist[ni] < 0 && !blocked_at(ni) {
                        dist[ni] = $cd + 1;
                        parent[ni] = $ci;
                        q.push_back((tx, ty));
                    }
                }
            }};
        }
        while let Some(c) = q.pop_front() {
            visited += 1;
            let ci = c.0 + c.1 * w;
            let cd = dist[ci as usize];
            let (cx, cy) = c;
            // inside a slope or a thin band: it rests on the solid part (breakables excluded)
            let grounded = self.has_ground(cx, cy) || (self.lvl.tile_map.is_tile_partially_solid(cx, cy) && !self.is_free(cx, cy));
            let lift = self.is_lift(cx, cy);
            let tube = self.is_tube(cx, cy);
            // a pole flings up only when the player rose into it
            let pole_here = self.is_pole(cx, cy);
            let pole_up = pole_here && parent[ci as usize] >= 0 && parent[ci as usize] / w > cy;
            let pole_down = pole_here && !pole_up;

            if cd > far_dist && (grounded || lift || tube) {
                far_dist = cd;
                far = c;
            }
            if tube {
                try_add!(cx - 1, cy, cd, ci);
                try_add!(cx + 1, cy, cd, ci);
                try_add!(cx, cy - 1, cd, ci);
                try_add!(cx, cy + 1, cd, ci);
            }
            if use_warps {
                if let Some(&d) = self.warp_jump.get(&c) {
                    try_add_raw!(d.0, d.1, cd, ci);
                }
            }
            let spring_here = if self.spring_at(cx, cy) != 0 { self.spring_at(cx, cy) } else { self.spring_at(cx, cy + 1) };
            let boost_up = spring_here == 1 || (lift && !pole_here) || pole_up;
            if boost_up {
                let mut cap = if pole_here {
                    POLE_REACH_Y
                } else if lift {
                    BOOST_HEIGHT
                } else {
                    self.boost_at(cx, cy)
                };
                if cap == 0 {
                    cap = self.boost_at(cx, cy + 1);
                }
                if cap <= 0 || cap > BOOST_HEIGHT {
                    cap = BOOST_HEIGHT;
                }
                for k in 1..=cap {
                    let ty = cy - k;
                    if !self.occupiable(cx, ty) {
                        break;
                    }
                    try_add!(cx, ty, cd, ci);
                    for dir in [-1, 1] {
                        for s in 1..=BOOST_REACH_X {
                            let sx = cx + dir * s;
                            if !self.occupiable(sx, ty) {
                                break;
                            }
                            if self.has_ground(sx, ty) || self.is_lift(sx, ty) {
                                try_add!(sx, ty, cd, ci);
                            }
                        }
                    }
                }
            }
            if pole_down && !self.is_one_way(cx, cy + 1) {
                try_add!(cx, cy + 1, cd, ci);
            }
            if lift {
                try_add!(cx - 1, cy, cd, ci);
                try_add!(cx + 1, cy, cd, ci);
            }
            if (grounded && (spring_here == 1 || spring_here == 2)) || (lift && !pole_down) {
                let (s_max_up, max_dx) = if spring_here == 1 {
                    let mut sc = self.boost_at(cx, cy);
                    if sc == 0 {
                        sc = self.boost_at(cx, cy + 1);
                    }
                    (if sc > 0 { sc } else { JUMP_HEIGHT }, H_SPRING_REACH_X)
                } else if spring_here == 2 {
                    (JUMP_HEIGHT, H_SPRING_REACH_X)
                } else if pole_here {
                    (POLE_REACH_Y, JUMP_REACH_X)
                } else {
                    (JUMP_HEIGHT, JUMP_REACH_X)
                };
                for dx in -max_dx..=max_dx {
                    if dx == 0 {
                        continue;
                    }
                    for dy in -s_max_up..=JUMP_DROP_Y {
                        let (tx, ty) = (cx + dx, cy + dy);
                        if (self.has_ground(tx, ty) || self.is_lift(tx, ty)) && self.occupiable(tx, ty) && self.jump_clear(cx, cy, dx, dy, s_max_up) {
                            try_add!(tx, ty, cd, ci);
                        }
                    }
                }
            }
            if !grounded && !lift && !tube {
                // falling, drifting sideways, never into a one-way platform
                if !self.is_one_way(cx, cy + 1) {
                    try_add!(cx, cy + 1, cd, ci);
                }
                if !self.is_one_way(cx - 1, cy + 1) {
                    try_add!(cx - 1, cy + 1, cd, ci);
                }
                if !self.is_one_way(cx + 1, cy + 1) {
                    try_add!(cx + 1, cy + 1, cd, ci);
                }
                if self.is_free(cx - 1, cy + 1) && !self.is_one_way(cx - 2, cy + 1) {
                    try_add!(cx - 2, cy + 1, cd, ci);
                }
                if self.is_free(cx + 1, cy + 1) && !self.is_one_way(cx + 2, cy + 1) {
                    try_add!(cx + 2, cy + 1, cd, ci);
                }
            } else if grounded {
                let on_bridge = self.on_surface(cx, cy) || self.on_surface(cx, cy + 1);
                try_add!(cx - 1, cy, cd, ci);
                try_add!(cx + 1, cy, cd, ci);
                let tm = &self.lvl.tile_map;
                for dir in [-1, 1] {
                    if self.occupiable(cx + dir, cy) {
                        continue;
                    }
                    let corner_x = if dir < 0 { 1 } else { -1 };
                    let (ux, uy) = (cx + dir, cy - 1);
                    let up_slope = !self.occupiable(ux, uy) && tm.is_tile_corner_empty(ux, uy, corner_x, 1) && !tm.is_tile_corner_empty(ux, uy, -corner_x, -1);
                    if (self.occupiable(ux, uy) && (self.has_ground(ux, uy) || self.is_lift(ux, uy))) || up_slope {
                        try_add_raw!(ux, uy, cd, ci);
                    }
                    let (dxt, dyt) = (cx + dir, cy + 1);
                    let down_slope = !self.occupiable(dxt, dyt) && tm.is_tile_corner_empty(dxt, dyt, corner_x, -1) && !tm.is_tile_corner_empty(dxt, dyt, -corner_x, 1);
                    if down_slope && !self.is_one_way(dxt, dyt) && !on_bridge {
                        try_add_raw!(dxt, dyt, cd, ci);
                    }
                }
                // no downward jump off a bridge: it would drop through it
                let max_drop = if on_bridge { 0 } else { JUMP_DROP_Y };
                for dx in -JUMP_REACH_X..=JUMP_REACH_X {
                    let up = (JUMP_HEIGHT - dx.abs()).max(0);
                    for dy in -up..=max_drop {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let (tx, ty) = (cx + dx, cy + dy);
                        if (self.has_ground(tx, ty) || self.is_lift(tx, ty)) && self.occupiable(tx, ty) && self.jump_clear(cx, cy, dx, dy, JUMP_HEIGHT) {
                            try_add!(tx, ty, cd, ci);
                        }
                    }
                }
            }
        }
        (far, visited)
    }

    fn reconstruct(&self, parent: &[i32], from: i32, to: i32, out: &mut Vec<(i32, i32)>) {
        let mut rev = Vec::new();
        let mut cur = to;
        while cur >= 0 {
            rev.push((cur % self.w, cur / self.w));
            if cur == from {
                break;
            }
            cur = parent[cur as usize];
        }
        out.extend(rev.into_iter().rev());
    }
}

/// Spring lift by type: red 9, green 15, blue 19 tiles, +1 for the landing
fn spring_boost(ty: u8) -> u8 {
    (if ty == 0 { 9 } else if ty == 2 { 19 } else { 15 }) + 1
}

/// `GenerateRaceRouteFromGeometry()`: fills the track's ordered checkpoints and bounds on success
pub fn generate(lvl: &mut Level, track: &mut Track) {
    let (w, h) = lvl.tile_map.size();
    if w <= 0 || h <= 0 {
        return;
    }
    let spawn = if !lvl.events.mp_spawn_points.is_empty() {
        // the spawn points near the first (~20 tiles) make one start point
        let range = 20.0 * TS as f32;
        let base = lvl.events.mp_spawn_points[0];
        let (mut sx, mut sy, mut n) = (0.0f32, 0.0f32, 0);
        for &p in &lvl.events.mp_spawn_points {
            let (dx, dy) = (p.0 - base.0, p.1 - base.1);
            if (dx * dx + dy * dy).sqrt() <= range {
                sx += p.0;
                sy += p.1;
                n += 1;
            }
        }
        eprintln!("res-server: auto-placing race checkpoints: aggregated {n} of {} spawn point(s)", lvl.events.mp_spawn_points.len());
        if n > 0 {
            (sx / n as f32, sy / n as f32)
        } else {
            base
        }
    } else {
        lvl.spawn_position(jazz2_core::actors::player::player_type::JAZZ as i32)
    };
    if spawn.0 < 0.0 || spawn.1 < 0.0 {
        eprintln!("res-server: cannot auto-place race checkpoints: no valid spawn position");
        return;
    }
    let total = (w * h) as usize;
    let mut g = Grid {
        lvl: &*lvl,
        w,
        h,
        spring: vec![0; total],
        boost: vec![0; total],
        lift: vec![0; total],
        surface: vec![0; total],
        tube: vec![0; total],
        warp_jump: HashMap::new(),
    };
    let mut warp_origins: Vec<((i32, i32), u32)> = Vec::new();
    let mut exit_markers: Vec<(i32, i32)> = Vec::new();
    let ev = &g.lvl.events;
    for y in 0..ev.height {
        for x in 0..ev.width {
            let e = *ev.tile(x, y);
            if e.event == EventType::EMPTY || x >= w || y >= h {
                continue;
            }
            let i = (x + y * w) as usize;
            let p = e.event_params;
            match e.event {
                EventType::SPRING => {
                    // 0 up, 2 down (no help), 4/5 sideways
                    if p[1] == 4 || p[1] == 5 {
                        g.spring[i] = 2;
                    } else if p[1] == 0 {
                        g.spring[i] = 1;
                        g.boost[i] = spring_boost(p[0]);
                    }
                }
                EventType::AREA_FLOAT_UP | EventType::MODIFIER_VINE | EventType::SWINGING_VINE | EventType::MODIFIER_HOOK => g.lift[i] = 1,
                EventType::PINBALL_BUMPER | EventType::PINBALL_PADDLE => {
                    g.spring[i] = 1;
                    g.boost[i] = 12;
                }
                EventType::CRATE | EventType::BARREL => {
                    // a crate holding a spring: its own params follow at [3..]
                    let contained = p[0] as u16 | (p[1] as u16) << 8;
                    if contained == EventType::SPRING.0 as u16 {
                        if p[4] == 4 || p[4] == 5 {
                            g.spring[i] = 2;
                        } else if p[4] == 0 {
                            g.spring[i] = 1;
                            g.boost[i] = spring_boost(p[3]);
                        }
                    }
                }
                EventType::MODIFIER_V_POLE | EventType::POLE => g.lift[i] = 2,
                EventType::MODIFIER_TUBE => g.tube[i] = 1,
                EventType::WARP_ORIGIN => {
                    if p[2] == 0 {
                        warp_origins.push(((x, y), p[0] as u32));
                    }
                }
                EventType::AREA_END_OF_LEVEL | EventType::SIGN_EOL => {
                    // a secret exit leads elsewhere, not to the finish
                    if p[0] != jazz2_core::level::exit_type::SPECIAL {
                        exit_markers.push((x, y));
                    }
                }
                EventType::BRIDGE => {
                    // its empty tiles only: solid anchors ground the player on their own
                    let width = ((p[0] as i32 | (p[1] as i32) << 8) * 16) / TS;
                    for k in -1..=width + 1 {
                        if x + k >= 0 && x + k < w && g.lvl.tile_map.is_tile_empty(x + k, y) {
                            g.surface[((x + k) + y * w) as usize] = 1;
                        }
                    }
                }
                EventType::MOVING_PLATFORM => {
                    let radius = ((p[3] as i32 * 12 + TS - 1) / TS).max(1);
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            if dx * dx + dy * dy > radius * radius {
                                continue;
                            }
                            let (nx, ny) = (x + dx, y + dy);
                            if nx >= 0 && ny >= 0 && nx < w && ny < h && g.is_free(nx, ny) {
                                g.lift[(nx + ny * w) as usize] = 1;
                                g.surface[(nx + ny * w) as usize] = 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let spawn_tile = g.find_seed(((spawn.0 / TS as f32) as i32, (spawn.1 / TS as f32) as i32));
    if spawn_tile.0 < 0 {
        eprintln!("res-server: cannot auto-place race checkpoints: spawn area is not walkable");
        return;
    }
    // GetWarpTarget() draws from the level's random generator, as in the C++: the grid lets go of the level
    // for it and takes its maps back after
    let Grid { spring, boost, lift, surface, tube, .. } = g;
    let targets: Vec<(f32, f32)> = warp_origins.iter().map(|o| lvl.warp_target(o.1)).collect();
    let mut g = Grid { lvl: &*lvl, w, h, spring, boost, lift, surface, tube, warp_jump: HashMap::new() };
    for (o, t) in warp_origins.iter().zip(targets) {
        if t.0 >= 0.0 && t.1 >= 0.0 {
            let d = g.find_seed(((t.0 / TS as f32) as i32, (t.1 / TS as f32) as i32));
            if d.0 >= 0 {
                g.warp_jump.insert(o.0, d);
            }
        }
    }

    let mut parent = vec![-1i32; total];
    let mut dist = vec![-1i32; total];
    let (mut far, region) = g.bfs(spawn_tile, None, &mut parent, &mut dist, true);
    if region < 32 {
        eprintln!("res-server: cannot auto-place race checkpoints: walkable region is too small ({region} tiles)");
        return;
    }
    if region > (w * h * 3) / 5 {
        eprintln!("res-server: cannot auto-place race checkpoints: level looks like an open arena, not a track");
        return;
    }
    let spawn_idx = spawn_tile.0 + spawn_tile.1 * w;
    let mut far_idx = far.0 + far.1 * w;

    let pick = |markers: &[(i32, i32)]| {
        let mut best = (-1, -1);
        let mut best_d = -1;
        for &m in markers {
            let t = g.find_seed(m);
            if t.0 >= 0 {
                let d = dist[(t.0 + t.1 * w) as usize];
                if d > best_d {
                    best_d = d;
                    best = t;
                }
            }
        }
        best
    };
    let mut finish = pick(&track.start_markers);
    let mut source = "warp";
    if finish.0 < 0 {
        finish = pick(&exit_markers);
        source = if finish.0 >= 0 { "exit" } else { "far" };
    }
    let mut target = far;
    if finish.0 >= 0 && dist[(finish.0 + finish.1 * w) as usize] >= 0 {
        target = finish;
        // a point-to-point race: the finish is the turnaround too
        let fin_d = dist[(finish.0 + finish.1 * w) as usize];
        if dist[far_idx as usize] > 0 && fin_d * 2 >= dist[far_idx as usize] {
            far = finish;
            far_idx = finish.0 + finish.1 * w;
        }
    }
    let target_idx = target.0 + target.1 * w;
    eprintln!(
        "res-server: race geometry: {} warp(s), {} exit(s); finish [{}, {}] via {source}",
        g.warp_jump.len(),
        exit_markers.len(),
        finish.0,
        finish.1
    );

    // first arm, spawn -> far: without warps if it can be done
    let mut parent_nw = vec![-1i32; total];
    let mut dist_nw = vec![-1i32; total];
    g.bfs(spawn_tile, None, &mut parent_nw, &mut dist_nw, false);
    let no_warp = dist_nw[far_idx as usize] >= 0;
    let mut path_out = Vec::new();
    g.reconstruct(if no_warp { &parent_nw } else { &parent }, spawn_idx, far_idx, &mut path_out);

    // second arm, far -> finish, around the other side (the first arm blocked)
    let mut blocked = vec![0u8; total];
    for i in 1..path_out.len().saturating_sub(1) {
        blocked[(path_out[i].0 + path_out[i].1 * w) as usize] = 1;
    }
    let mut parent2 = vec![-1i32; total];
    let mut dist2 = vec![-1i32; total];
    g.bfs(far, Some(&blocked), &mut parent2, &mut dist2, !no_warp);
    if dist2[target_idx as usize] < 0 {
        parent2.fill(-1);
        dist2.fill(-1);
        g.bfs(far, None, &mut parent2, &mut dist2, !no_warp);
    }
    if dist2[target_idx as usize] < 0 && no_warp {
        parent2.fill(-1);
        dist2.fill(-1);
        g.bfs(far, None, &mut parent2, &mut dist2, true);
    }
    let mut path_back = Vec::new();
    if dist2[target_idx as usize] >= 0 {
        g.reconstruct(&parent2, far_idx, target_idx, &mut path_back);
    }

    // spawn -> far -> finish, or cut at the finish when far only overshoots it
    let mut route = Vec::new();
    let mut trim_at: i32 = -1;
    if target == finish {
        for i in (path_out.len() / 2)..path_out.len() {
            let (ddx, ddy) = (path_out[i].0 - finish.0, path_out[i].1 - finish.1);
            if ddx.abs().max(ddy.abs()) <= 2 {
                trim_at = i as i32;
                break;
            }
        }
    }
    if trim_at >= 0 {
        route.extend_from_slice(&path_out[..=trim_at as usize]);
        if *route.last().unwrap() != finish {
            route.push(finish);
        }
    } else {
        route.extend_from_slice(&path_out);
        if path_back.len() > 1 {
            route.extend_from_slice(&path_back[1..]);
        }
    }
    if route.len() < 2 {
        eprintln!("res-server: cannot auto-place race checkpoints: could not trace a route through the level");
        return;
    }

    // jumps become up-over-down arcs; a warp edge starts a new group
    let mut arc = vec![route[0]];
    let mut arc_group = vec![0u8];
    let mut group = 0u8;
    for i in 1..route.len() {
        let (a, b) = (route[i - 1], route[i]);
        if g.warp_jump.get(&a) == Some(&b) {
            if group < 255 {
                group += 1;
            }
        } else {
            let (ddx, ddy) = (b.0 - a.0, b.1 - a.1);
            if ddx.abs() > 1 || ddy.abs() > 1 {
                let apex = g.jump_apex(a.0, a.1, ddx, ddy, BOOST_HEIGHT);
                let top = a.1.min(b.1);
                if apex != i32::MAX && apex < top {
                    arc.push((a.0, apex));
                    arc_group.push(group);
                    arc.push((b.0, apex));
                    arc_group.push(group);
                }
            }
        }
        arc.push(b);
        arc_group.push(group);
    }

    let (mut lo, mut hi) = ((w, h), (-1, -1));
    for t in arc.iter().chain(track.start_markers.iter()) {
        lo = (lo.0.min(t.0), lo.1.min(t.1));
        hi = (hi.0.max(t.0), hi.1.max(t.1));
    }
    let bounds_min = ((lo.0 - 2).max(0), (lo.1 - 2).max(0));
    let bounds_max = ((hi.0 + 2).min(w - 1), (hi.1 + 2).min(h - 1));
    track.bounds_min = bounds_min;
    track.bounds_max = bounds_max;

    // the corners (direction or group changes) are the checkpoints
    let sign = |v: i32| (v > 0) as i32 - (v < 0) as i32;
    let mut corners = Vec::new();
    let mut corner_group = Vec::new();
    for i in 0..arc.len() {
        if i == 0 || i == arc.len() - 1 {
            corners.push(arc[i]);
            corner_group.push(arc_group[i]);
            continue;
        }
        let (p, c, n) = (arc[i - 1], arc[i], arc[i + 1]);
        let (d1, d2) = ((sign(c.0 - p.0), sign(c.1 - p.1)), (sign(n.0 - c.0), sign(n.1 - c.1)));
        if d1 != d2 || arc_group[i] != arc_group[i - 1] || arc_group[i] != arc_group[i + 1] {
            corners.push(arc[i]);
            corner_group.push(arc_group[i]);
        }
    }
    eprintln!(
        "res-server: auto-placing race checkpoints: spawn [{}, {}], far [{}, {}], target [{}, {}], region {region} tiles, warpFreeRoute={}, route {}, arc {}, corners {}, bounds [{}, {}]-[{}, {}]",
        spawn_tile.0, spawn_tile.1, far.0, far.1, target.0, target.1, no_warp as i32, route.len(), arc.len(), corners.len(),
        bounds_min.0, bounds_min.1, bounds_max.0, bounds_max.1
    );
    let count = corners.len() as i32;
    track.ordered.clear();
    if count <= MAX_CHECKPOINTS {
        for i in 0..count as usize {
            track.ordered.push(Checkpoint { x: corners[i].0, y: corners[i].1, order: i as u16, group: corner_group[i] });
        }
    } else {
        for k in 0..MAX_CHECKPOINTS {
            let idx = (k as i64 * (count - 1) as i64 / (MAX_CHECKPOINTS - 1) as i64) as usize;
            track.ordered.push(Checkpoint { x: corners[idx].0, y: corners[idx].1, order: k as u16, group: corner_group[idx] });
        }
    }
    if track.ordered.len() < 2 {
        track.ordered.clear();
        eprintln!("res-server: cannot auto-place race checkpoints: could not derive a track from level geometry");
        return;
    }
    track.is_ordered = true;
    eprintln!("res-server: auto-placed {} race checkpoints (finish tile [{}, {}])", track.ordered.len(), finish.0, finish.1);
}
