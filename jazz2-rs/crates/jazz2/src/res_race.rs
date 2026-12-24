//! The race track of a Resurrection server (`MpLevelHandler::BuildRaceCheckpoints()` and its helpers):
//! the checkpoints the standings use, and the ordered waypoints for the minimap and race progress.

use jazz2_core::content::level::EventMap;
use jazz2_core::event_type::EventType;
use std::collections::{BTreeSet, HashSet, VecDeque};

/// `Tiles::TileSet::DefaultTileSize`
const TS: f32 = 32.0;

/// `RaceCheckpoint`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checkpoint {
    pub x: i32,
    pub y: i32,
    pub order: u16,
    pub group: u8,
}

/// `_raceCheckpoints`, `_orderedRaceCheckpoints`, `_raceStartMarkers`, `_raceCheckpointsOrdered`, `_raceBounds*`
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub checkpoints: Vec<(i32, i32)>,
    pub ordered: Vec<Checkpoint>,
    pub start_markers: Vec<(i32, i32)>,
    pub is_ordered: bool,
    pub bounds_min: (i32, i32),
    pub bounds_max: (i32, i32),
}

impl Track {
    /// `BuildRaceCheckpoints()`
    pub fn build(&mut self, lvl: &mut jazz2_core::level::Level) {
        *self = Track::default();
        let ev: &EventMap = &lvl.events;
        // ForEachEvent(): row by row
        for y in 0..ev.height {
            for x in 0..ev.width {
                let e = ev.tile(x, y);
                if e.event == EventType::WARP_ORIGIN {
                    if e.event_params[2] != 0 {
                        self.checkpoints.push((x, y));
                        self.start_markers.push((x, y));
                    }
                } else if e.event == EventType::AREA_END_OF_LEVEL {
                    self.checkpoints.push((x, y));
                } else if e.event == EventType::RACE_CHECKPOINT {
                    self.ordered.push(Checkpoint { x, y, order: e.event_params[0] as u16, group: e.event_params[1] });
                    self.checkpoints.push((x, y));
                }
            }
        }
        self.consolidate();
        if !self.ordered.is_empty() {
            self.consolidate_ordered();
        } else {
            crate::res_race_route::generate(lvl, self);
        }
    }

    /// `ConsolidateRaceCheckpoints()`: touching checkpoint tiles become one at their centre. The C++ walks a
    /// hash map, so its order is its own; only the nearest checkpoint is ever looked for, so any order does.
    fn consolidate(&mut self) {
        const DIRS: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
        let tiles: BTreeSet<(i32, i32)> = self.checkpoints.drain(..).collect();
        let mut visited: HashSet<(i32, i32)> = HashSet::new();
        for &tile in &tiles {
            if !visited.insert(tile) {
                continue;
            }
            let mut q = VecDeque::from([tile]);
            let mut group = Vec::new();
            while let Some(c) = q.pop_front() {
                group.push(c);
                for d in DIRS {
                    let n = (c.0 + d.0, c.1 + d.1);
                    if tiles.contains(&n) && visited.insert(n) {
                        q.push_back(n);
                    }
                }
            }
            if group.len() == 1 {
                self.checkpoints.push(group[0]);
            } else {
                // int32 sums divided by size_t: unsigned, as the C++ (the tiles are never negative)
                let n = group.len() as u64;
                let sx: i32 = group.iter().map(|g| g.0).sum();
                let sy: i32 = group.iter().map(|g| g.1).sum();
                self.checkpoints.push(((sx as u32 as u64 / n) as i32, (sy as u32 as u64 / n) as i32));
            }
        }
    }

    /// `ConsolidateOrderedRaceCheckpoints()`: sorted by (group, order), the ones that share both merged
    fn consolidate_ordered(&mut self) {
        if self.ordered.is_empty() {
            return;
        }
        // the merge averages equal keys, so their order among themselves does not matter
        self.ordered.sort_by(|a, b| a.group.cmp(&b.group).then(a.order.cmp(&b.order)));
        let mut merged = Vec::new();
        let mut i = 0;
        while i < self.ordered.len() {
            let (o, g) = (self.ordered[i].order, self.ordered[i].group);
            let (mut sx, mut sy, mut j) = (0i64, 0i64, i);
            while j < self.ordered.len() && self.ordered[j].order == o && self.ordered[j].group == g {
                sx += self.ordered[j].x as i64;
                sy += self.ordered[j].y as i64;
                j += 1;
            }
            let n = (j - i) as i64;
            merged.push(Checkpoint { x: (sx / n) as i32, y: (sy / n) as i32, order: o, group: g });
            i = j;
        }
        self.ordered = merged;
        self.is_ordered = true;
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for t in self.ordered.iter().map(|c| (c.x, c.y)).chain(self.start_markers.iter().copied()) {
            lo = (lo.0.min(t.0), lo.1.min(t.1));
            hi = (hi.0.max(t.0), hi.1.max(t.1));
        }
        self.bounds_min = lo;
        self.bounds_max = hi;
        eprintln!("res-server: race minimap: {} authored waypoints, bounds [{}, {}]-[{}, {}]", self.ordered.len(), lo.0, lo.1, hi.0, hi.1);
    }

    /// `CalculateRaceProgress()`: how far along the ordered track `pos` is, and the track length
    pub fn progress(&self, pos: (f32, f32), last: f32) -> (f32, f32) {
        // no one travels further than this between two recalculations ...
        const MAX_PROGRESS_STEP: f32 = 1600.0;
        // ... unless they are nowhere near that window (a respawn or a warp)
        const MAX_SNAP_DIST_SQ: f32 = 400.0 * 400.0;
        let n = self.ordered.len();
        let (mut best_d, mut best_p) = (f32::MAX, 0.0f32);
        let (mut coh_d, mut coh_p) = (f32::MAX, 0.0f32);
        let mut cumulative = 0.0f32;
        let mut k = 0;
        while k + 1 < n {
            let (c0, c1) = (self.ordered[k], self.ordered[k + 1]);
            k += 1;
            // a group change is a teleport: a little progress, no projection onto the warp
            if c0.group != c1.group {
                cumulative += 1.0;
                continue;
            }
            let (ax, ay) = (c0.x as f32 * TS, c0.y as f32 * TS);
            let (bx, by) = (c1.x as f32 * TS, c1.y as f32 * TS);
            let (abx, aby) = (bx - ax, by - ay);
            let seg_len_sq = abx * abx + aby * aby;
            let seg_len = seg_len_sq.sqrt();
            let mut t = 0.0f32;
            if seg_len_sq > 0.0001 {
                t = ((pos.0 - ax) * abx + (pos.1 - ay) * aby) / seg_len_sq;
                t = if t < 0.0 { 0.0 } else if t > 1.0 { 1.0 } else { t };
            }
            let (dx, dy) = (pos.0 - (ax + abx * t), pos.1 - (ay + aby * t));
            let dist_sq = dx * dx + dy * dy;
            let progress = cumulative + t * seg_len;
            if dist_sq < best_d {
                best_d = dist_sq;
                best_p = progress;
            }
            if dist_sq < coh_d && progress > last - MAX_PROGRESS_STEP && progress < last + MAX_PROGRESS_STEP {
                coh_d = dist_sq;
                coh_p = progress;
            }
            cumulative += seg_len;
        }
        (if coh_d < MAX_SNAP_DIST_SQ { coh_p } else { best_p }, cumulative)
    }

    /// The SyncRaceCheckpoints packet (the waypoints and start markers only when `allow_minimap`)
    pub fn packet(&self, allow_minimap: bool) -> Vec<u8> {
        let mut w = resnet::codec::Writer::new();
        w.var_i32(self.bounds_min.0).var_i32(self.bounds_min.1).var_i32(self.bounds_max.0).var_i32(self.bounds_max.1);
        w.var_u32(if allow_minimap { self.ordered.len() as u32 } else { 0 });
        if allow_minimap {
            for c in &self.ordered {
                w.var_i32(c.x).var_i32(c.y).var_u32(c.order as u32).u8(c.group);
            }
        }
        w.var_u32(if allow_minimap { self.start_markers.len() as u32 } else { 0 });
        if allow_minimap {
            for m in &self.start_markers {
                w.var_i32(m.0).var_i32(m.1);
            }
        }
        w.buf
    }
}
