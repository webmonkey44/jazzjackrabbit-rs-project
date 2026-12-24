//! The level dump of the C++ test mode (`JAZZ2_DUMP_LEVEL`: `ContentResolver::TryLoadLevel()`,
//! `TileMap::DumpForTest()`, `EventMap::DumpForTest()`), written from the Rust side's own reading so
//! the two can be compared line for line.

use super::level::{Level, SuspendType};
use super::tileset::TileSet;
use std::fmt::Write;

struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Fnv64(0xcbf2_9ce4_8422_2325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= x as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }
    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
}

/// `TileMap::OverrideTileMask()` for the level's overridden masks (at load, like `ContentResolver`:
/// once every tile set is in place, so a tile of an extra tile set gets its mask too)
pub fn apply_mask_overrides(level: &Level, tile_map: &mut crate::tiles::TileMap) {
    for (id, mask) in &level.overridden_masks {
        let mut packed = [0u8; 128];
        for (j, &m) in mask.iter().enumerate().take(32 * 32) {
            if m > 0 {
                packed[j >> 3] |= 1 << (j & 7);
            }
        }
        tile_map.set_tile_mask(*id as i32, &packed);
    }
}

fn suspend_byte(s: SuspendType) -> u8 {
    match s {
        SuspendType::None => 0,
        SuspendType::Vine => 1,
        SuspendType::Hook => 2,
        SuspendType::SwingingVine => 3,
    }
}

/// The dump text; `tileset` is the level's default tile set with the overrides applied
pub fn dump(level: &Level, tileset: &TileSet) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "name {}", level.display_name);
    let _ = writeln!(o, "next {}|{}|{}", level.next_level, level.secret_level, level.bonus_level);
    let _ = writeln!(o, "tileset {}", level.default_tileset);
    let _ = writeln!(o, "music {}", level.music_path);
    let _ = writeln!(
        o,
        "flags {} weather {} {} water {} caption {} texts {}",
        level.flags, level.weather, level.weather_intensity, level.water_level, level.caption_tile_id, level.level_texts.len()
    );
    // (only the default tile set is loaded so far: extra tile sets come later in the port)
    let mut h = Fnv64::new();
    h.bytes(&tileset.mask[..(tileset.tile_count as usize * 128).min(tileset.mask.len())]);
    let _ = writeln!(o, "tileset 0 offset 0 count {} tiles {} mask {:016x}", tileset.tile_count, tileset.tile_count, h.0);
    let mut ha = Fnv64::new();
    for a in &level.animated_tiles {
        ha.u32(a.frame_duration.to_bits());
        ha.u16(a.delay);
        ha.u16(a.delay_jitter);
        ha.u8(a.is_ping_pong as u8);
        ha.u16(a.ping_pong_delay);
        ha.u32(a.tiles.len() as u32);
        for t in &a.tiles {
            ha.u16(t.tile_id);
        }
    }
    let _ = writeln!(o, "animated {} {} {:016x}", level.animated_tiles_offset, level.animated_tiles.len(), ha.0);
    let _ = writeln!(o, "sprite {}", level.sprite_layer);
    for (i, l) in level.layers.iter().enumerate() {
        let mut h = Fnv64::new();
        for t in &l.layout {
            h.u16(t.tile_id);
            h.u16(t.tile_params);
            h.u16(t.destruct_animation as u16);
            h.u16(t.destruct_frame_index as u16);
            h.u8(t.flags);
            h.u8(t.alpha);
            h.u8(suspend_byte(t.suspend));
            h.u8(t.destruct_type);
        }
        let d = &l.description;
        let _ = writeln!(
            o,
            "layer {i} {}x{} visible {} depth {} speed {:08x} {:08x} repeat {} {} tiles {:016x}",
            l.width,
            l.height,
            l.visible as u8,
            d.depth,
            d.speed_x.to_bits(),
            d.speed_y.to_bits(),
            d.repeat_x as u8,
            d.repeat_y as u8,
            h.0
        );
    }
    let e = &level.events;
    let mut h = Fnv64::new();
    for t in &e.layout {
        h.u32(t.event_flags);
        h.u16(t.event.0);
        h.u8(t.is_event_active as u8);
        h.bytes(&t.event_params);
    }
    let _ = writeln!(o, "events {}x{} {:016x}", e.width, e.height, h.0);
    for g in &e.generators {
        let _ = writeln!(o, "generator {} {} {} {:.2}", g.event_pos, g.event.0, g.delay, g.time_left);
    }
    for s in &e.spawn_points {
        let _ = writeln!(o, "spawn {} {:.2} {:.2}", s.player_type_mask, s.pos.0, s.pos.1);
    }
    for w in &e.warp_targets {
        let _ = writeln!(o, "warp {} {:.2} {:.2}", w.id, w.pos.0, w.pos.1);
    }
    o
}

/// The collision dump of the C++ test mode (`JAZZ2_DUMP_COLLISION`: `TileMap::DumpCollisionForTest()`):
/// the same queries in the same order, hashed the same way
pub fn collision(tm: &mut crate::tiles::TileMap) -> String {
    use crate::tiles::{Aabb, TileCollisionParams, TILE_SIZE};
    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
    }
    let mut rng = Lcg(12345);
    let (sw, sh) = match tm.layers.get(tm.sprite_layer.max(0) as usize) {
        Some(l) if tm.sprite_layer >= 0 => (l.width, l.height),
        _ => (0, 0),
    };
    let (w, h) = (sw * TILE_SIZE, sh * TILE_SIZE);
    let mut o = String::new();

    let mut ht = Fnv64::new();
    for ty in -2..sh + 2 {
        for tx in -2..sw + 2 {
            let b = tm.is_tile_empty(tx, ty) as u16
                | (tm.is_tile_destructible(tx, ty) as u16) << 1
                | (tm.is_tile_one_way(tx, ty) as u16) << 2
                | (tm.is_tile_partially_solid(tx, ty) as u16) << 3
                | (tm.is_tile_trigger(tx, ty) as u16) << 4
                | (tm.is_tile_corner_empty(tx, ty, -1, -1) as u16) << 5
                | (tm.is_tile_corner_empty(tx, ty, 1, -1) as u16) << 6
                | (tm.is_tile_corner_empty(tx, ty, -1, 1) as u16) << 7
                | (tm.is_tile_corner_empty(tx, ty, 1, 1) as u16) << 8;
            ht.u16(b);
        }
    }
    let _ = writeln!(o, "ctiles {:016x}", ht.0);

    let mut hp = Fnv64::new();
    let mut y = -9;
    while y < h + 9 {
        let mut x = -9;
        while x < w + 9 {
            let b = tm.is_tile_point_empty(x, y, false) as u8
                | (tm.is_tile_point_empty(x, y, true) as u8) << 1
                | suspend_byte(tm.tile_suspend_state(x as f32 + 0.5, y as f32 + 0.25)) << 2;
            hp.u8(b);
            x += 7;
        }
        y += 7;
    }
    let _ = writeln!(o, "cpoints {:016x}", hp.0);

    let mut ha = Fnv64::new();
    for _ in 0..200_000 {
        let (r1, r2, r3, r4, r5) = (rng.next(), rng.next(), rng.next(), rng.next(), rng.next());
        let l = ((r1 % (w + 64) as u32) as i32 - 32) as f32 + (r2 & 3) as f32 * 0.25;
        let t = ((r3 % (h + 64) as u32) as i32 - 32) as f32 + ((r2 >> 2) & 3) as f32 * 0.25;
        let r = l + (1 + r4 % 64) as f32 + ((r2 >> 4) & 3) as f32 * 0.25;
        let b = t + (1 + r5 % 64) as f32 + ((r2 >> 6) & 3) as f32 * 0.25;
        let mut params = TileCollisionParams { downwards: (r2 >> 8) & 1 != 0, ..Default::default() };
        let bx = Aabb { l, t, r, b };
        let empty = tm.is_box_empty(&bx, &mut params);
        let destroy = tm.can_be_destroyed(&bx, &params);
        ha.u8(empty as u8 | (destroy as u8) << 1);
    }
    let _ = writeln!(o, "caabb {:016x}", ha.0);

    let mut hs = Fnv64::new();
    for _ in 0..50_000 {
        let (r1, r2, r3, r4, r5) = (rng.next(), rng.next(), rng.next(), rng.next(), rng.next());
        let x = (r1 % (w + 1) as u32) as f32 + (r2 & 1) as f32 * 0.5;
        let y = (r3 % (h + 1) as u32) as f32 + ((r2 >> 1) & 1) as f32 * 0.5;
        let (kind, (sx, sy)) = tm.tile_suspend_state_snap(x, y, (r4 % 16) as f32, (r5 % 16) as f32, ((r2 >> 2) % 24) as f32);
        hs.u8(suspend_byte(kind));
        hs.u32(sx.to_bits());
        hs.u32(sy.to_bits());
    }
    let _ = writeln!(o, "csuspend {:016x}", hs.0);

    let near_pass = |tm: &crate::tiles::TileMap, rng: &mut Lcg, label: &str, o: &mut String| {
    let mut hn = Fnv64::new();
    let mut near = 0;
    for ty in 0..sh {
        for tx in 0..sw {
            let tile = &tm.layers[tm.sprite_layer as usize].layout[(ty * sw + tx) as usize];
            if tile.suspend == SuspendType::None && tile.flags == 0 && tile.destruct_type == 0 && !tm.is_tile_partially_solid(tx, ty) {
                continue;
            }
            near += 1;
            for _ in 0..6 {
                let (r1, r2, r3, r4, r5) = (rng.next(), rng.next(), rng.next(), rng.next(), rng.next());
                let x = (tx * 32 + (r1 % 48) as i32 - 8) as f32 + (r2 & 1) as f32 * 0.5;
                let y = (ty * 32 + (r3 % 48) as i32 - 8) as f32 + ((r2 >> 1) & 1) as f32 * 0.5;
                let (kind, (sx, sy)) = tm.tile_suspend_state_snap(x, y, (r4 % 24) as f32, (r5 % 16) as f32, ((r2 >> 2) % 24) as f32);
                hn.u8(suspend_byte(kind) | suspend_byte(tm.tile_suspend_state(x, y)) << 4);
                hn.u32(sx.to_bits());
                hn.u32(sy.to_bits());
                let bw = (1 + (r4 >> 5) % 40) as f32 + ((r2 >> 7) & 3) as f32 * 0.25;
                let bh = (1 + (r5 >> 5) % 40) as f32 + ((r2 >> 9) & 3) as f32 * 0.25;
                let mut params = TileCollisionParams { downwards: (r2 >> 11) & 1 != 0, ..Default::default() };
                let bx = Aabb { l: x - bw * 0.5, t: y - bh * 0.5, r: x + bw * 0.5, b: y + bh * 0.5 };
                let empty = tm.is_box_empty(&bx, &mut params);
                hn.u8(empty as u8 | (tm.is_tile_point_empty(x as i32, y as i32, (r2 >> 12) & 1 != 0) as u8) << 1);
            }
        }
    }
    let _ = writeln!(o, "{label} {near} {:016x}", hn.0);
    };
    near_pass(tm, &mut rng, "cnear", &mut o);

    // the flipped paths on the level's own tiles flipped in place (no shipped level flips vertically)
    if tm.sprite_layer >= 0 {
        let flip_of = |i: usize| (if i & 1 != 0 { 1u8 } else { 0 }) | (if i & 2 != 0 { 2 } else { 0 });
        let spr = tm.sprite_layer as usize;
        for (i, t) in tm.layers[spr].layout.iter_mut().enumerate() {
            t.flags ^= flip_of(i);
        }
        near_pass(tm, &mut rng, "cflip", &mut o);
        for (i, t) in tm.layers[spr].layout.iter_mut().enumerate() {
            t.flags ^= flip_of(i);
        }
    }

    // animated tiles and auto-scrolling over 2000 updates from a fixed seed (on a copy: the C++ puts
    // everything back)
    {
        let mut anim = tm.animated_tiles.clone();
        std::mem::swap(&mut anim, &mut tm.animated_tiles);
        let offsets: Vec<(f32, f32)> = tm.layers.iter().map(|l| (l.description.offset_x, l.description.offset_y)).collect();
        let mut game_rng = crate::random::RandomGenerator::with_seed(7);
        let mut hu = Fnv64::new();
        for _ in 0..2000 {
            let time_mult = 0.5 + (rng.next() % 8) as f32 * 0.25;
            tm.update(time_mult, &mut game_rng);
            for a in &tm.animated_tiles {
                hu.u32(a.current_tile_idx as u32);
                hu.u32(a.frames_left.to_bits());
                hu.u8(a.forwards as u8);
            }
            for l in &tm.layers {
                hu.u32(l.description.offset_x.to_bits());
                hu.u32(l.description.offset_y.to_bits());
            }
            let st = game_rng.state();
            hu.u32(st as u32);
            hu.u32((st >> 32) as u32);
        }
        let _ = writeln!(o, "cupdate {} {:016x}", tm.animated_tiles.len(), hu.0);
        tm.animated_tiles = anim;
        for (l, (x, y)) in tm.layers.iter_mut().zip(offsets) {
            l.description.offset_x = x;
            l.description.offset_y = y;
        }
    }
    o
}

/// The metadata dump of the C++ test mode (`JAZZ2_DUMP_METADATA`: `ContentResolver::DumpMetadataForTest()`)
pub fn metadata(res: &mut super::metadata::Resources, paths: &[String]) -> String {
    let mut o = String::new();
    for path in paths {
        let Some(m) = res.metadata(path) else {
            let _ = writeln!(o, "meta {path} none");
            continue;
        };
        let mut sounds = m.sounds.clone();
        sounds.sort();
        let _ = write!(o, "meta {path} bbox {} {} anims {} sounds", m.bounding_box.0, m.bounding_box.1, m.animations.len());
        for k in &sounds {
            let _ = write!(o, " {k}");
        }
        let _ = writeln!(o);
        for a in &m.animations {
            let _ = write!(o, " a {} once {} pal {} off {}", a.state, a.once as u8, a.palette_offset, a.frame_offset);
            if let Some(d) = a.deferred {
                let d = &m.deferred[d];
                let _ = writeln!(o, " deferred {} {:08x} {} {} {}", d.path, d.anim_duration.to_bits(), d.frame_count, d.has_anim_duration as u8, d.has_frame_count as u8);
                continue;
            }
            let _ = write!(o, " count {} dur {:08x}", a.frame_count, a.anim_duration.to_bits());
            let b = a.base.as_ref().unwrap();
            let (mut hm, mut hr) = (Fnv64::new(), Fnv64::new());
            let mut mask_bytes = 0;
            if let Some(mask) = &b.mask {
                let mut h = if b.frame_rects.is_empty() { b.frame_dimensions.1 * b.frame_configuration.1 } else { 0 };
                for r in &b.frame_rects {
                    h = h.max(r.y as i32 + r.h as i32);
                }
                mask_bytes = ((b.mask_stride * h + 7) / 8) as usize;
                hm.bytes(&mask[..mask_bytes.min(mask.len())]);
            }
            for r in &b.frame_rects {
                hr.u16(r.x);
                hr.u16(r.y);
                hr.u16(r.w);
                hr.u16(r.h);
                hr.u16(r.offset_x as u16);
                hr.u16(r.offset_y as u16);
            }
            let _ = writeln!(
                o,
                " base {} {} cfg {} {} n {} dur {:08x} hot {} {} cold {} {} gun {} {} stride {} mask {} {:016x} rects {} {:016x}",
                b.frame_dimensions.0, b.frame_dimensions.1, b.frame_configuration.0, b.frame_configuration.1, b.frame_count,
                b.anim_duration.to_bits(), b.hotspot.0, b.hotspot.1, b.coldspot.0, b.coldspot.1, b.gunspot.0, b.gunspot.1,
                b.mask_stride, mask_bytes, hm.0, b.frame_rects.len(), hr.0
            );
        }
    }
    o
}

/// The metadata paths the C++ dump goes through: every `.res` under `Content/Metadata`, sorted
pub fn metadata_paths(content: &std::path::Path) -> Vec<String> {
    fn walk(dir: &std::path::Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(r) = std::fs::read_dir(dir) else { return };
        for e in r.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            if p.is_dir() {
                walk(&p, &format!("{prefix}{name}/"), out);
            } else if let Some(stem) = name.strip_suffix(".res") {
                out.push(format!("{prefix}{stem}"));
            }
        }
    }
    let mut v = Vec::new();
    walk(&content.join("Metadata"), "", &mut v);
    v.sort();
    v
}

/// The movement dump (`JAZZ2_DUMP_MOVEMENT`, `LevelHandler::DumpMovementForTest()`): 128 probe actors (the
/// second half with water up to the middle of the level) with
/// random hitboxes, flags, speeds and forces, each moved 150 frames by `TryStandardMovement()` at random
/// time steps, every frame hashed
pub fn movement(tm: &crate::tiles::TileMap, gravity: f32, water_level: f32) -> String {
    use crate::actors::{movement::try_standard_movement, state, Actor, ActorBase, TileWorld};
    use crate::tiles::{Aabb, TileCollisionParams};
    use std::fmt::Write;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
        fn half(&mut self, range: i32) -> f32 {
            ((self.next() % (2 * range as u32 + 1)) as i32 - range) as f32 * 0.5
        }
    }
    struct Fnv(u64);
    impl Fnv {
        fn u32(&mut self, v: u32) {
            for b in v.to_le_bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x100000001b3);
            }
        }
        fn f(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
    }
    #[derive(Default)]
    struct Probe {
        base: ActorBase,
        floors: i32,
        ceilings: i32,
        walls: i32,
    }
    impl Actor for Probe {
        fn base(&self) -> &ActorBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ActorBase {
            &mut self.base
        }
        fn on_hit_floor(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.floors += 1;
        }
        fn on_hit_ceiling(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.ceilings += 1;
        }
        fn on_hit_wall(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.walls += 1;
        }
    }

    let mut world = TileWorld { tile_map: tm, gravity, water_level };
    let mut out = String::new();
    let _ = writeln!(out, "gravity {:08x} water {:08x}", gravity.to_bits(), water_level.to_bits());
    let (lw, lh) = match tm.layers.get(tm.sprite_layer.max(0) as usize) {
        Some(l) if tm.sprite_layer >= 0 => ((l.width * 32) as f32, (l.height * 32) as f32),
        _ => (0.0, 0.0),
    };
    let mut rng = Lcg(12345);
    const ELASTICITIES: [f32; 4] = [0.0, 0.0, 0.3, 0.8];
    const FRICTIONS: [f32; 3] = [1.5, 0.5, 0.1];
    for i in 0..128 {
        // the second half with water up to the middle of the level
        world.water_level = if i < 64 { water_level } else { lh * 0.5 };
        let mut p = Probe::default();
        let w = (8 + rng.next() % 17) as f32;
        let h = (8 + rng.next() % 25) as f32;
        let a = &mut p.base;
        let mut st = state::COLLIDE_WITH_TILESET;
        if rng.next() % 4 != 0 {
            st |= state::APPLY_GRAVITATION;
        }
        if rng.next() % 3 == 0 {
            st |= state::COLLIDE_WITH_TILESET_REDUCED;
        }
        if rng.next() % 2 == 0 {
            st |= state::CAN_JUMP;
        }
        a.state = st;
        let want_free = rng.next() % 2 == 0;
        for _ in 0..24 {
            a.pos.x = (rng.next() % lw as u32) as f32;
            a.pos.y = (rng.next() % lh as u32) as f32;
            a.aabb_inner = Aabb { l: a.pos.x - w * 0.5, t: a.pos.y - h, r: a.pos.x + w * 0.5, b: a.pos.y };
            let mut probe = TileCollisionParams { downwards: true, ..Default::default() };
            let inner = a.aabb_inner;
            if !want_free || crate::actors::is_position_empty_tiles(world.tile_map, a, &inner, &mut probe) {
                break;
            }
        }
        a.elasticity = ELASTICITIES[(rng.next() % 4) as usize];
        a.friction = FRICTIONS[(rng.next() % 3) as usize];
        a.speed.x = rng.half(16);
        a.speed.y = rng.half(16);
        a.external_force.x = rng.half(16);
        a.external_force.y = rng.half(4) * 0.5;
        a.internal_force_y = -((rng.next() % 5) as f32) * 0.5;
        a.max_rise_speed = if rng.next() % 4 == 0 { 8.0 } else { 0.0 };
        a.max_applied_speed_x = if rng.next() % 4 == 0 { 6.0 } else { 0.0 };
        a.landing_tolerance = if rng.next() % 3 == 0 { 12.0 } else { 0.0 };
        a.frozen_time_left = if rng.next() % 4 == 0 { 100.0 } else { 0.0 };

        let mut hash = Fnv(0xcbf29ce484222325);
        for frame in 0..150 {
            let time_mult = 0.5 + (rng.next() % 8) as f32 * 0.25;
            if frame % 20 == 19 {
                p.base.speed.x = rng.half(16);
            }
            if frame % 20 == 9 && rng.next() % 2 == 0 {
                p.base.speed.y = -((rng.next() % 13) as f32);
            }
            let mut params = TileCollisionParams { downwards: p.base.speed.y >= 0.0, ..Default::default() };
            try_standard_movement(&mut p, &mut world, time_mult, &mut params);
            let a = &p.base;
            for v in [a.pos.x, a.pos.y, a.speed.x, a.speed.y, a.external_force.x, a.external_force.y, a.internal_force_y] {
                hash.f(v);
            }
            for v in [a.aabb_inner.l, a.aabb_inner.t, a.aabb_inner.r, a.aabb_inner.b, a.unstuck_cooldown] {
                hash.f(v);
            }
            hash.u32(a.state);
            hash.u32(p.floors as u32);
            hash.u32(p.ceilings as u32);
            hash.u32(p.walls as u32);
        }
        let _ = writeln!(out, "move {i} {:.6} {:.6} {} {} {} {:016x}", p.base.pos.x, p.base.pos.y, p.floors, p.ceilings, p.walls, hash.0);
    }
    out
}

/// The animation dump (`JAZZ2_DUMP_ANIMATION`, `LevelHandler::DumpAnimationForTest()`): for every
/// animation of every metadata, an actor playing it (with random switches, transitions and cancels)
/// for 40 frames, its hitbox and bounds hashed each frame, then 24 per-pixel and hitbox collision tests
/// against a second actor and a box around it
pub fn animation(res: &mut super::metadata::Resources, paths: &[String]) -> String {
    use crate::actors::{anim, state, Actor, ActorBase};
    use crate::random::RandomGenerator;
    use crate::tiles::Aabb;
    use std::fmt::Write;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
        fn time_mult(&mut self) -> f32 {
            0.5 + (self.next() % 8) as f32 * 0.25
        }
    }
    struct Fnv(u64);
    impl Fnv {
        fn u32(&mut self, v: u32) {
            for b in v.to_le_bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x100000001b3);
            }
        }
        fn f(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
    }
    #[derive(Default)]
    struct T {
        base: ActorBase,
        finished: i32,
        callbacks: i32,
    }
    impl Actor for T {
        fn base(&self) -> &ActorBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ActorBase {
            &mut self.base
        }
        fn on_animation_finished(&mut self, world: &mut dyn crate::actors::World) {
            self.finished += 1;
            anim::base_on_animation_finished(self, world);
        }
        fn on_transition_callback(&mut self, _id: u32, _: &mut dyn crate::actors::World) {
            self.callbacks += 1;
        }
    }
    impl T {
        fn hash(&self, h: &mut Fnv) {
            let a = &self.base;
            let r = &a.renderer;
            h.u32(r.current_frame as u32);
            h.f(r.anim_time);
            h.u32(r.first_frame as u32);
            h.u32(r.frame_count as u32);
            h.f(r.anim_duration);
            h.u32(r.loop_mode as u32);
            let m = a.metadata.as_ref().unwrap();
            h.u32(a.current_animation.map_or(u32::MAX, |i| m.animations[i].state as u32));
            h.u32(a.current_transition.map_or(u32::MAX, |i| a.transition_meta().unwrap().animations[i].state as u32));
            h.u32(a.current_transition_cancellable as u32);
            h.u32(self.finished as u32);
            h.u32(self.callbacks as u32);
            h.u32(a.state);
            for b in [a.aabb_inner, a.aabb] {
                h.f(b.l);
                h.f(b.t);
                h.f(b.r);
                h.f(b.b);
            }
        }
    }
    fn anim_random(t: &mut T, g: &mut RandomGenerator, states: &[i32], rng: &mut Lcg) -> bool {
        let s = states[(rng.next() as usize) % states.len()];
        let skip = rng.next() % 2 == 0;
        anim::set_animation(t, &mut crate::actors::RngWorld(g), s, skip)
    }
    fn transition_random(t: &mut T, g: &mut RandomGenerator, states: &[i32], rng: &mut Lcg) -> bool {
        let s = states[(rng.next() as usize) % states.len()];
        let cancellable = rng.next() % 2 == 0;
        anim::set_transition(t, &mut crate::actors::RngWorld(g), s, cancellable, Some(0))
    }

    let mut g = RandomGenerator::new(0x853c49e6748fea9b ^ 11, 0xda3e39cb94b95bdb);
    let mut rng = Lcg(777);
    let mut out = String::new();
    for path in paths {
        let Some(m) = res.metadata(path) else { continue };
        let states: Vec<i32> = m.animations.iter().filter(|a| a.base.is_some()).map(|a| a.state).collect();
        if states.is_empty() {
            continue;
        }
        let mut h = Fnv(0xcbf29ce484222325);
        let mut hits = 0;
        for &k_state in &states {
            let (mut a, mut b) = (T::default(), T::default());
            a.base.metadata = Some(m.clone());
            b.base.metadata = Some(m.clone());
            a.base.state |= state::COLLIDE_WITH_OTHER_ACTORS;
            b.base.state |= state::COLLIDE_WITH_OTHER_ACTORS;
            a.base.pos.x = 100.0 + (rng.next() % 200) as f32;
            a.base.pos.y = 100.0 + (rng.next() % 200) as f32;
            let skip = rng.next() % 2 == 0;
            h.u32(anim::set_animation(&mut a, &mut crate::actors::RngWorld(&mut g), k_state, skip) as u32);
            h.u32(anim_random(&mut b, &mut g, &states, &mut rng) as u32);
            if rng.next() % 3 == 0 {
                h.u32(transition_random(&mut a, &mut g, &states, &mut rng) as u32);
            }
            for _ in 0..40 {
                match rng.next() % 40 {
                    0 => h.u32(anim_random(&mut a, &mut g, &states, &mut rng) as u32),
                    1 => h.u32(transition_random(&mut a, &mut g, &states, &mut rng) as u32),
                    2 => anim::cancel_transition(&mut a, &mut crate::actors::RngWorld(&mut g)),
                    3 => anim::force_cancel_transition(&mut a, &mut crate::actors::RngWorld(&mut g)),
                    4..=7 => {
                        let left = a.base.has(state::IS_FACING_LEFT);
                        a.base.set(state::IS_FACING_LEFT, !left);
                    }
                    _ => {}
                }
                let (t1, t2) = (rng.time_mult(), rng.time_mult());
                anim::advance(&mut a, &mut crate::actors::RngWorld(&mut g), t1);
                anim::advance(&mut b, &mut crate::actors::RngWorld(&mut g), t2);
                a.on_update_hitbox();
                anim::update_aabb(&mut a);
                a.hash(&mut h);
            }
            for _ in 0..24 {
                b.base.pos.x = a.base.pos.x + ((rng.next() % 161) as i32 - 80) as f32 * 0.5;
                b.base.pos.y = a.base.pos.y + ((rng.next() % 161) as i32 - 80) as f32 * 0.5;
                let v = rng.next() % 2 == 0;
                a.base.set(state::IS_FACING_LEFT, v);
                let v = rng.next() % 2 == 0;
                b.base.set(state::IS_FACING_LEFT, v);
                let v = rng.next() % 4 == 0;
                a.base.set(state::SKIP_PER_PIXEL_COLLISIONS, v);
                let v = rng.next() % 4 == 0;
                b.base.set(state::SKIP_PER_PIXEL_COLLISIONS, v);
                a.on_update_hitbox();
                b.on_update_hitbox();
                let x = b.base.pos.x + ((rng.next() % 41) as i32 - 20) as f32;
                let y = b.base.pos.y + ((rng.next() % 41) as i32 - 20) as f32;
                let bw = (1 + rng.next() % 40) as f32;
                let bh = (1 + rng.next() % 40) as f32;
                let bx = Aabb { l: x, t: y, r: x + bw, b: y + bh };
                let c1 = anim::is_colliding_with(&a.base, &b.base);
                let c2 = anim::is_colliding_with_aabb(&a.base, &bx);
                hits += c1 as i32 + c2 as i32;
                h.u32(c1 as u32 | (c2 as u32) << 1);
                let t = rng.time_mult();
                anim::advance(&mut b, &mut crate::actors::RngWorld(&mut g), t);
            }
        }
        let _ = writeln!(out, "anim {path} {} {hits} {:016x}", states.len(), h.0);
    }
    out
}

/// The collision tree dump (`JAZZ2_DUMP_TREE`, `LevelHandler::DumpCollisionTreeForTest()`): 20000 random
/// creates, destroys, moves, touches, queries (some stopped early) and `UpdatePairs()` on a broad-phase,
/// every reported proxy and pair hashed, a summary every 1000 operations
pub fn collision_tree() -> String {
    use crate::actors::Vec2;
    use crate::collisions::BroadPhase;
    use crate::tiles::Aabb;
    use std::fmt::Write;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
        fn coord(&mut self, range: u32) -> f32 {
            (self.next() % (range * 4)) as f32 * 0.25
        }
        fn random_box(&mut self) -> Aabb {
            let x = self.coord(1000);
            let y = self.coord(500);
            let w = 1.0 + self.coord(64);
            let h = 1.0 + self.coord(64);
            Aabb { l: x, t: y, r: x + w, b: y + h }
        }
    }
    struct Fnv(u64);
    impl Fnv {
        fn u32(&mut self, v: u32) {
            for b in v.to_le_bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x100000001b3);
            }
        }
        fn f(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
    }
    struct Proxy {
        id: i32,
        bx: Aabb,
    }

    let mut rng = Lcg(4242);
    let mut tree = BroadPhase::new();
    let mut live: Vec<Proxy> = Vec::new();
    let mut next_tag = 1u32;
    let mut h = Fnv(0xcbf29ce484222325);
    let (mut queries, mut pairs) = (0, 0);
    let mut out = String::new();
    for op in 1..=20000 {
        let r = rng.next() % 100;
        if r < 20 || live.is_empty() {
            let bx = rng.random_box();
            let tag = next_tag;
            next_tag += 1;
            let id = tree.create_proxy(&bx, tag);
            live.push(Proxy { id, bx });
            h.u32(id as u32);
        } else if r < 30 {
            let i = rng.next() as usize % live.len();
            tree.destroy_proxy(live[i].id);
            live.swap_remove(i);
        } else if r < 75 {
            // half of the moves small, as an actor's per-frame moves are (the tree keeps its fat box then)
            let i = rng.next() as usize % live.len();
            let small = rng.next() % 2 == 0;
            let mut d = |big: u32, step: f32| {
                if small { ((rng.next() % 9) as i32 - 4) as f32 * 0.05 } else { ((rng.next() % (2 * big + 1)) as i32 - big as i32) as f32 * step }
            };
            let dx = d(32, 0.5);
            let dy = d(32, 0.5);
            let vx = d(16, 0.25);
            let vy = d(16, 0.25);
            let p = &mut live[i];
            p.bx = Aabb { l: p.bx.l + dx, t: p.bx.t + dy, r: p.bx.r + dx, b: p.bx.b + dy };
            tree.move_proxy(p.id, &p.bx, Vec2::new(vx, vy));
        } else if r < 77 {
            let i = rng.next() as usize % live.len();
            tree.touch_proxy(live[i].id);
        } else if r < 92 {
            let mut bx = rng.random_box();
            bx.r += rng.coord(200);
            bx.b += rng.coord(200);
            let stop_after = (rng.next() % 8) as i32;
            let mut count = 0;
            tree.query(&bx, |id| {
                h.u32(id as u32);
                h.u32(tree.user_data(id));
                count += 1;
                stop_after == 0 || count < stop_after
            });
            queries += count;
        } else {
            let mut count = 0;
            tree.update_pairs(|a, b| {
                h.u32(a);
                h.u32(b);
                count += 1;
            });
            pairs += count;
        }
        if op % 1000 == 0 {
            let mut fat = Fnv(0xcbf29ce484222325);
            for p in &live {
                let a = tree.fat_aabb(p.id);
                fat.f(a.l);
                fat.f(a.t);
                fat.f(a.r);
                fat.f(a.b);
            }
            let _ = writeln!(
                out,
                "tree {op} live {} height {} balance {} quality {:08x} queries {queries} pairs {pairs} fat {:016x} ops {:016x}",
                live.len(),
                tree.tree.height(),
                tree.tree.max_balance(),
                tree.tree.area_ratio().to_bits(),
                fat.0,
                h.0
            );
        }
    }
    out
}

/// The destruction dump (`JAZZ2_DUMP_DESTRUCTION`, `TileMap::DumpDestructionForTest()`): 40000 random box
/// queries with random destruction flags, weapons (no freezer), strengths and speeds, the tile map
/// updated every 50; the answers, destroyed counts and strengths hashed, with the game generator and
/// the whole sprite layer every 5000
pub fn destruction(tm: &mut crate::tiles::TileMap) -> String {
    use crate::content::level::destruct_type;
    use crate::random::RandomGenerator;
    use crate::tiles::{Aabb, TileCollisionParams, TILE_SIZE, VERTICAL_MOVE};
    use std::fmt::Write;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
    }
    let mut out = String::new();
    if tm.sprite_layer < 0 {
        return out;
    }
    let mut g = RandomGenerator::new(0x853c49e6748fea9b ^ 13, 0xda3e39cb94b95bdb);
    let mut rng = Lcg(31337);
    let (lw, lh) = {
        let l = &tm.layers[tm.sprite_layer as usize];
        (l.width, l.height)
    };
    let (w, h) = (lw * TILE_SIZE, lh * TILE_SIZE);
    let mut hq = Fnv64::new();
    let (mut empty, mut destroyed) = (0, 0);
    for i in 0..40000 {
        let x = (rng.next() % (w as u32 * 4)) as f32 * 0.25 - 8.0;
        let y = (rng.next() % (h as u32 * 4)) as f32 * 0.25 - 8.0;
        let bw = 1.0 + (rng.next() % 160) as f32 * 0.25;
        let bh = 1.0 + (rng.next() % 160) as f32 * 0.25;
        let mut p = TileCollisionParams::default();
        let r = rng.next();
        if r & 1 != 0 { p.destruct_type |= destruct_type::WEAPON }
        if r & 2 != 0 { p.destruct_type |= destruct_type::SPEED }
        if r & 4 != 0 { p.destruct_type |= destruct_type::COLLAPSE }
        if r & 8 != 0 { p.destruct_type |= destruct_type::SPECIAL }
        if r & 16 != 0 { p.destruct_type |= VERTICAL_MOVE }
        if r & 0xE0 == 0 { p.destruct_type |= destruct_type::IGNORE_SOLID_TILES }
        p.downwards = r & 0x100 != 0;
        let weapon = rng.next() % 9;
        p.used_weapon_type = if weapon == 2 { 0 } else { weapon as u8 };
        p.weapon_strength = (rng.next() % 4) as i32;
        p.speed = (rng.next() % 20) as f32;
        let e = tm.is_box_empty_mut(&Aabb { l: x, t: y, r: x + bw, b: y + bh }, &mut p, &mut g);
        empty += e as i32;
        destroyed += p.tiles_destroyed;
        hq.u8(e as u8);
        hq.u32(p.tiles_destroyed as u32);
        hq.u32(p.weapon_strength as u32);
        if i % 50 == 49 {
            let t = 1.0 + (rng.next() % 4) as f32 * 0.5;
            tm.update(t, &mut g);
        }
        if i % 5000 == 4999 {
            let mut hl = Fnv64::new();
            for t in &tm.layers[tm.sprite_layer as usize].layout {
                hl.u16(t.tile_id);
                hl.u16(t.tile_params);
                hl.u16(t.destruct_frame_index as u16);
                hl.u8(t.flags);
                hl.u8(t.destruct_type);
            }
            let _ = writeln!(
                out,
                "destroy {} empty {empty} destroyed {destroyed} collapsing {} rng {:016x} q {:016x} layout {:016x}",
                i + 1,
                tm.active_collapsing_tiles.len(),
                g.state(),
                hq.0,
                hl.0
            );
        }
    }
    out
}

/// The scene dump (`JAZZ2_DUMP_SCENE`): 6 rounds of 40 test actors (random metadata, animation and
/// collision flags) around a random spot, 120 frames each through the level's scene update and
/// `ResolveCollisions()`; the actors draw their actions (spawning, dying, queries, speed changes) from
/// one generator in update order, so any difference in the order of the scene, the queries or the pairs
/// shows. `level` is fresh (no actors) with the game's generator seeded as the C++ hook seeds it.
pub fn scene(level: &mut crate::level::Level, res: &mut super::metadata::Resources, paths: &[String]) -> String {
    use crate::actors::{anim, base_on_update, state, Actor, ActorBase, AsDyn, DynActor};
    use crate::level::{ActorId, Level};
    use crate::tiles::Aabb;
    use std::cell::RefCell;
    use std::fmt::Write;
    use std::rc::Rc;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
        fn half(&mut self, range: i32) -> f32 {
            ((self.next() % (2 * range as u32 + 1)) as i32 - range) as f32 * 0.5
        }
    }
    struct Fnv(u64);
    impl Fnv {
        fn u32(&mut self, v: u32) {
            for b in v.to_le_bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x100000001b3);
            }
        }
        fn f(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
    }
    struct Ctx {
        rng: Lcg,
        h: Fnv,
        metas: Vec<Rc<super::metadata::Metadata>>,
        states: Vec<Vec<i32>>,
        held: Vec<ActorId>,
        next_id: u32,
        spawned: i32,
        spawn_cap: i32,
        handled: i32,
        found: i32,
        floors: i32,
        walls: i32,
        ceilings: i32,
        verbose: Option<String>,
    }
    type Shared = Rc<RefCell<Ctx>>;
    // the test's id of an actor is its slot + 1 (slots are handed out in spawn order and never reused)
    fn id_of(a: &ActorBase) -> u32 {
        a.id + 1
    }
    struct T {
        base: ActorBase,
        ctx: Shared,
        id: u32,
        meta: usize,
    }
    fn spawn(ctx: &Shared, level: &mut Level, x: f32, y: f32) {
        let mut c = ctx.borrow_mut();
        let id = c.next_id;
        c.next_id += 1;
        let r = c.rng.next();
        let mut s = state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION;
        if r % 4 == 0 {
            s |= state::IS_SOLID_OBJECT;
        }
        if (r >> 2) % 3 == 0 {
            s |= state::COLLIDE_WITH_SOLID_OBJECTS;
        }
        if (r >> 4) % 5 == 0 {
            s |= state::COLLIDE_WITH_SOLID_OBJECTS_BELOW;
        }
        if (r >> 7) % 6 == 0 {
            s |= state::EXCLUDE_SIMILAR;
        }
        if (r >> 10) % 2 == 0 {
            s |= state::SKIP_PER_PIXEL_COLLISIONS;
        }
        if (r >> 11) % 9 == 0 {
            s |= state::FORCE_DISABLE_COLLISIONS;
        }
        if (r >> 15) % 3 == 0 {
            s |= state::COLLIDE_WITH_TILESET_REDUCED;
        }
        let meta = c.rng.next() as usize % c.metas.len();
        let mut a = T { base: ActorBase::default(), ctx: ctx.clone(), id, meta };
        a.base.state = s;
        a.base.metadata = Some(c.metas[meta].clone());
        a.base.pos = crate::actors::Vec2::new(x, y);
        a.base.frame_start_pos = a.base.pos;
        let k = c.rng.next() as usize % c.states[meta].len();
        let st = c.states[meta][k];
        anim::set_animation(&mut a, level, st, false);
        const FRICTIONS: [f32; 3] = [1.5, 0.5, 0.1];
        a.base.friction = FRICTIONS[(c.rng.next() % 3) as usize];
        a.base.speed.x = c.rng.half(8);
        a.on_update_hitbox();
        let hold = c.rng.next() % 4 == 0;
        c.spawned += 1;
        c.h.u32(id);
        drop(c);
        let slot = level.add_actor(Box::new(a));
        assert_eq!(slot + 1, id);
        if hold {
            level.hold(slot);
            ctx.borrow_mut().held.push(slot);
        }
    }
    impl Actor for T {
        fn base(&self) -> &ActorBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ActorBase {
            &mut self.base
        }
        fn on_hit_floor(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.ctx.borrow_mut().floors += 1;
        }
        fn on_hit_ceiling(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.ctx.borrow_mut().ceilings += 1;
        }
        fn on_hit_wall(&mut self, _: &mut dyn crate::actors::World, _: f32) {
            self.ctx.borrow_mut().walls += 1;
        }
        fn on_update(&mut self, level: &mut Level, time_mult: f32) {
            let ctx = self.ctx.clone();
            {
            let mut c = ctx.borrow_mut();
            c.h.u32(self.id);
            let r = c.rng.next() % 100;
            let (x, y) = (self.base.pos.x, self.base.pos.y);
            if r < 3 {
                if c.spawned < c.spawn_cap {
                    let dx = c.rng.half(32);
                    drop(c);
                    spawn(&ctx, level, x + dx, y - 8.0);
                }
            } else if r < 5 {
                self.base.set(state::IS_DESTROYED, true);
            } else if r < 15 {
                self.base.speed.x = c.rng.half(8);
            } else if r < 18 {
                self.base.speed.y = -((c.rng.next() % 10) as f32);
            } else if r < 22 {
                let radius = (10 + c.rng.next() % 60) as f32;
                let stop = (c.rng.next() % 4) as i32;
                let me = self.id;
                if let Some(v) = &mut c.verbose {
                    let _ = writeln!(v, "  radius {me} {} {} {}", hexf(x), hexf(y), hexf(radius));
                }
                drop(c);
                let mut n = 0;
                level.find_collision_actors_by_radius(Some(self.as_dyn()), x, y, radius, |_, me, other| {
                    let id = match other {
                        Some(o) => id_of(o.base()),
                        None => id_of(me.unwrap().base()),
                    };
                    let mut c = ctx.borrow_mut();
                    if let Some(v) = &mut c.verbose {
                        let _ = writeln!(v, "   found {id}");
                    }
                    c.h.u32(id);
                    c.found += 1;
                    stop == 0 || {
                        n += 1;
                        n < stop
                    }
                });
            } else if r < 26 {
                let grow = (c.rng.next() % 40) as f32;
                let i = self.base.aabb_inner;
                let b = Aabb { l: i.l - grow, t: i.t - grow, r: i.r + grow, b: i.b + grow };
                let stop = (c.rng.next() % 4) as i32;
                let me = self.id;
                if let Some(v) = &mut c.verbose {
                    let _ = writeln!(v, "  box {me} {} {} {} {}", hexf(b.l), hexf(b.t), hexf(b.r), hexf(b.b));
                }
                drop(c);
                let mut n = 0;
                level.find_collision_actors_by_aabb(Some(self.as_dyn()), &b, |_, _, o| {
                    let mut c = ctx.borrow_mut();
                    if let Some(v) = &mut c.verbose {
                        let _ = writeln!(v, "   found {}", id_of(o.base()));
                    }
                    c.h.u32(id_of(o.base()) | 0x10000);
                    c.found += 1;
                    stop == 0 || {
                        n += 1;
                        n < stop
                    }
                });
            } else if r < 28 {
                let k = c.rng.next() as usize % c.states[self.meta].len();
                let st = c.states[self.meta][k];
                drop(c);
                anim::set_animation(self, level, st, false);
            }
            }
            base_on_update(self.as_dyn(), level, time_mult);
        }
        fn on_handle_collision(&mut self, other: &mut DynActor, _: &mut Level) -> bool {
            let mut c = self.ctx.borrow_mut();
            c.h.u32(self.id);
            c.h.u32(id_of(other.base()) | 0x20000);
            c.handled += 1;
            let r = c.rng.next() % 16;
            if r == 0 {
                other.base_mut().set(state::IS_DESTROYED, true);
            }
            r < 6
        }
    }

    let mut c = Ctx {
        rng: Lcg(2024),
        h: Fnv(0xcbf29ce484222325),
        metas: Vec::new(),
        states: Vec::new(),
        held: Vec::new(),
        next_id: 1,
        spawned: 0,
        spawn_cap: 0,
        handled: 0,
        found: 0,
        floors: 0,
        walls: 0,
        ceilings: 0,
        verbose: None,
    };
    for path in paths {
        let Some(m) = res.metadata(path) else { continue };
        let states: Vec<i32> = m.animations.iter().filter(|a| a.base.is_some()).map(|a| a.state).collect();
        if !states.is_empty() {
            c.metas.push(m);
            c.states.push(states);
        }
    }
    let (w, h) = match level.tile_map.layers.get(level.tile_map.sprite_layer.max(0) as usize) {
        Some(l) if level.tile_map.sprite_layer >= 0 => ((l.width * 32) as u32, (l.height * 32) as u32),
        _ => (0, 0),
    };
    let verbose = std::env::var_os("JAZZ2_SCENE_VERBOSE").is_some();
    let mut out = String::new();
    let _ = writeln!(out, "scene children {} metadata {}", 1 + level.scene.len(), c.metas.len());
    if verbose {
        c.verbose = Some(String::new());
    }
    let ctx: Shared = Rc::new(RefCell::new(c));
    for round in 0..6 {
        let (cx, cy) = {
            let mut c = ctx.borrow_mut();
            c.spawn_cap = c.spawned + 40 + 60;
            let cx = (c.rng.next() % w) as f32;
            let cy = (c.rng.next() % h) as f32;
            (cx, cy)
        };
        for _ in 0..40 {
            let (x, y) = {
                let mut c = ctx.borrow_mut();
                let x = cx + c.rng.half(160);
                let y = cy + c.rng.half(160);
                (x, y)
            };
            spawn(&ctx, level, x, y);
        }
        for frame in 0..120 {
            let time_mult = 0.5 + (ctx.borrow_mut().rng.next() % 8) as f32 * 0.25;
            level.update_scene(time_mult);
            level.resolve_collisions(time_mult);
            if frame % 25 == 24 {
                let mut i = 0;
                loop {
                    let mut c = ctx.borrow_mut();
                    if i >= c.held.len() {
                        break;
                    }
                    if c.rng.next() % 2 == 0 {
                        let id = c.held.swap_remove(i);
                        drop(c);
                        level.release(id);
                    } else {
                        i += 1;
                    }
                }
            }
            let mut c = ctx.borrow_mut();
            if let Some(v) = &mut c.verbose {
                out.push_str(v);
                v.clear();
            }
            for k in 0..level.actors.len() {
                let id = level.actors[k];
                let a = level.actor(id).unwrap().base();
                c.h.u32(id_of(a));
                for v in [a.pos.x, a.pos.y, a.speed.x, a.speed.y] {
                    c.h.f(v);
                }
                c.h.u32(a.state);
                for v in [a.aabb_inner.l, a.aabb_inner.t, a.aabb_inner.r, a.aabb_inner.b] {
                    c.h.f(v);
                }
                c.h.u32(a.renderer.current_frame as u32);
            }
            if verbose {
                for k in 0..level.actors.len() {
                    let id = level.actors[k];
                    let a = level.actor(id).unwrap().base();
                    let _ = writeln!(
                        out,
                        "  {round} {frame} id {} pos {} {} speed {} {} state {:08x} inner {} {} {} {} frame {}",
                        id_of(a),
                        hexf(a.pos.x),
                        hexf(a.pos.y),
                        hexf(a.speed.x),
                        hexf(a.speed.y),
                        a.state,
                        hexf(a.aabb_inner.l),
                        hexf(a.aabb_inner.t),
                        hexf(a.aabb_inner.r),
                        hexf(a.aabb_inner.b),
                        a.renderer.current_frame
                    );
                }
            }
            // the scene: the tile map, then the actors
            c.h.u32(u32::MAX);
            for &id in &level.scene {
                c.h.u32(id + 1);
            }
            if frame % 20 == 19 {
                let _ = writeln!(
                    out,
                    "scene {round} {frame} actors {} nodes {} spawned {} handled {} found {} floors {} walls {} ceilings {} hash {:016x}",
                    level.actors.len(),
                    1 + level.scene.len(),
                    c.spawned,
                    c.handled,
                    c.found,
                    c.floors,
                    c.walls,
                    c.ceilings,
                    c.h.0
                );
            }
        }
        loop {
            let id = ctx.borrow_mut().held.pop();
            let Some(id) = id else { break };
            level.release(id);
        }
        for k in 0..level.actors.len() {
            let id = level.actors[k];
            level.actor(id).unwrap().base_mut().set(state::IS_DESTROYED, true);
        }
        level.resolve_collisions(1.0);
    }
    out
}

/// glibc's `%a` of a float promoted to double (`0x1.8p+3`), for dumps compared as text with the C++ ones
pub fn hexf(v: f32) -> String {
    let d = v as f64;
    let bits = d.to_bits();
    let sign = if bits >> 63 != 0 { "-" } else { "" };
    if d == 0.0 {
        return format!("{sign}0x0p+0");
    }
    if d.is_nan() {
        return format!("{sign}nan");
    }
    if d.is_infinite() {
        return format!("{sign}inf");
    }
    let exp = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mant = bits & ((1u64 << 52) - 1);
    let mut digits = format!("{mant:013x}");
    while digits.ends_with('0') {
        digits.pop();
    }
    let dot = if digits.is_empty() { String::new() } else { format!(".{digits}") };
    format!("{sign}0x1{dot}p{}{exp}", if exp >= 0 { "+" } else { "" })
}

/// The event dump (`JAZZ2_DUMP_EVENTS`): two points walk the level (one of them half the time) for 600
/// frames, as players would, through `ProcessEvents()`; every event spawns a test actor that moves, and
/// sometimes dies (perishing uses its event up) or stays when deactivated. The activations, the actors,
/// the event map's flags and generators, and the random spawn and warp choices are hashed.
pub fn events(level: &mut crate::level::Level) -> String {
    use crate::actors::{base_on_update, decrease_health, on_activated, state, ActivationDetails, Actor, ActorBase, AsDyn, Vec2};
    use crate::level::Level;
    use std::cell::RefCell;
    use std::fmt::Write;
    use std::rc::Rc;

    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.0 >> 8
        }
        fn half(&mut self, range: i32) -> f32 {
            ((self.next() % (2 * range as u32 + 1)) as i32 - range) as f32 * 0.5
        }
    }
    struct Fnv(u64);
    impl Fnv {
        fn u32(&mut self, v: u32) {
            for b in v.to_le_bytes() {
                self.0 ^= b as u64;
                self.0 = self.0.wrapping_mul(0x100000001b3);
            }
        }
        fn f(&mut self, v: f32) {
            self.u32(v.to_bits());
        }
    }
    struct Ctx {
        rng: Lcg,
        h: Fnv,
        next_id: u32,
        created: i32,
        perished: i32,
        kept: i32,
    }
    type Shared = Rc<RefCell<Ctx>>;
    struct T {
        base: ActorBase,
        ctx: Shared,
        keep: bool,
    }
    impl Actor for T {
        fn base(&self) -> &ActorBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ActorBase {
            &mut self.base
        }
        fn on_activated_async(&mut self, level: &mut Level, d: &ActivationDetails) -> bool {
            let mut c = self.ctx.borrow_mut();
            let id = c.next_id;
            c.next_id += 1;
            c.created += 1;
            c.h.u32(id);
            c.h.u32(d.ty.0 as u32);
            c.h.u32(d.state);
            c.h.u32(d.pos.0 as u32);
            c.h.u32(d.pos.1 as u32);
            for b in d.params {
                c.h.u32(b as u32);
            }
            c.h.f(level.elapsed_frames);
            self.base.set(state::COLLIDE_WITH_OTHER_ACTORS | state::CAN_BE_FROZEN, false);
            self.keep = c.rng.next() % 4 == 0;
            true
        }
        fn on_update(&mut self, level: &mut Level, time_mult: f32) {
            let r = self.ctx.borrow_mut().rng.next() % 200;
            if r < 3 {
                self.ctx.borrow_mut().perished += 1;
                decrease_health(self.as_dyn(), level, 1, None);
            } else if r < 5 {
                self.base.set(state::IS_DESTROYED, true);
            }
            base_on_update(self.as_dyn(), level, time_mult);
        }
        fn on_tile_deactivated(&mut self, _level: &mut crate::level::Level) -> bool {
            if self.keep {
                self.ctx.borrow_mut().kept += 1;
            }
            !self.keep
        }
    }

    let ctx: Shared = Rc::new(RefCell::new(Ctx { rng: Lcg(9001), h: Fnv(0xcbf29ce484222325), next_id: 1, created: 0, perished: 0, kept: 0 }));
    let spawner_ctx = ctx.clone();
    level.spawner = Some(Box::new(move |lvl: &mut Level, d: &ActivationDetails| {
        let mut a: Box<crate::actors::DynActor> = Box::new(T { base: ActorBase::default(), ctx: spawner_ctx.clone(), keep: false });
        on_activated(a.as_mut(), lvl, d);
        Some(a)
    }));
    level.checkpoint_created = true;

    let (w, h) = match level.tile_map.layers.get(level.tile_map.sprite_layer.max(0) as usize) {
        Some(l) if level.tile_map.sprite_layer >= 0 => ((l.width * 32) as u32, (l.height * 32) as u32),
        _ => (0, 0),
    };
    let mut players = Vec::new();
    for _ in 0..2 {
        let mut c = ctx.borrow_mut();
        let x = (c.rng.next() % w) as f32;
        let y = (c.rng.next() % h) as f32;
        players.push(Vec2::new(x, y));
    }
    let verbose = std::env::var_os("JAZZ2_SCENE_VERBOSE").is_some();
    let mut out = String::new();
    for frame in 0..600 {
        {
            let mut c = ctx.borrow_mut();
            let time_mult = 0.5 + (c.rng.next() % 8) as f32 * 0.25;
            for p in players.iter_mut() {
                if c.rng.next() % 100 < 3 {
                    p.x = (c.rng.next() % w) as f32;
                    p.y = (c.rng.next() % h) as f32;
                } else {
                    p.x = crate::actors::clamp(p.x + c.rng.half(40), 0.0, (w - 1) as f32);
                    p.y = crate::actors::clamp(p.y + c.rng.half(40), 0.0, (h - 1) as f32);
                }
            }
            if frame % 50 == 25 {
                for ty in 1..=3 {
                    let (x, y) = level.spawn_position(ty);
                    c.h.f(x);
                    c.h.f(y);
                }
                let id = c.rng.next() % 8;
                let (x, y) = level.warp_target(id);
                c.h.f(x);
                c.h.f(y);
            }
            drop(c);
            let mut active = vec![players[0]];
            if (frame / 150) % 2 == 1 {
                active.push(players[1]);
            }
            level.process_events_at(&active, time_mult);
            level.update_scene(time_mult);
            level.resolve_collisions(time_mult);
            level.elapsed_frames += time_mult;
        }
        let mut c = ctx.borrow_mut();
        for k in 0..level.actors.len() {
            let id = level.actors[k];
            let a = level.actor(id).unwrap().base();
            c.h.u32(id + 1);
            c.h.f(a.pos.x);
            c.h.f(a.pos.y);
            c.h.u32(a.state);
            c.h.u32(a.health as u32);
        }
        if verbose {
            let _ = writeln!(
                out,
                "  {frame} p {} {} {} {} actors {} created {} kept {} perished {} hash {:016x}",
                hexf(players[0].x),
                hexf(players[0].y),
                hexf(players[1].x),
                hexf(players[1].y),
                level.actors.len(),
                c.created,
                c.kept,
                c.perished,
                c.h.0
            );
        }
        if frame % 50 == 49 {
            let mut em = Fnv(0xcbf29ce484222325);
            for t in &level.events.layout {
                em.u32(t.event.0 as u32 | if t.is_event_active { 0x10000 } else { 0 });
            }
            for (g, gen) in level.events.generators.iter().enumerate() {
                em.f(gen.time_left);
                em.u32(level.generator_actors[g].is_some() as u32);
            }
            let r = level.rng.next_u32();
            let _ = writeln!(
                out,
                "events {frame} actors {} nodes {} created {} perished {} kept {} weather {} {} map {:016x} hash {:016x} rng {r:08x}",
                level.actors.len(),
                1 + level.scene.len(),
                c.created,
                c.perished,
                c.kept,
                level.weather.0,
                level.weather.1,
                em.0,
                c.h.0
            );
        }
    }
    for t in level.events.layout.iter_mut() {
        t.is_event_active = false;
    }
    for g in 0..level.events.generators.len() {
        level.events.generators[g].time_left = 0.0;
        level.reset_generator_actor(g);
    }
    for k in 0..level.actors.len() {
        let id = level.actors[k];
        level.actor(id).unwrap().base_mut().set(state::IS_DESTROYED, true);
    }
    level.resolve_collisions(1.0);
    level.spawner = None;
    out
}
