//! `AnimSetMapping` (Compatibility/AnimSetMapping.cpp): which set and item of `Anims.j2a` becomes which
//! named sprite or sound, per JJ2 version. The tables below are the C++ ones, line for line.

use std::collections::HashMap;

/// `JJ2Version` bits
pub const UNKNOWN: u16 = 0x0000;
pub const BASE: u16 = 0x0001;
pub const TSF: u16 = 0x0002;
pub const HH: u16 = 0x0004;
pub const CC: u16 = 0x0008;
pub const PLUS: u16 = 0x0100;
pub const SHAREWARE: u16 = 0x0200;
pub const ALL: u16 = 0xffff;

/// `AnimSetMapping::Discard`
pub const DISCARD: &str = ":discard";

/// `JJ2DefaultPalette`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pal {
    Sprite,
    Menu,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub category: &'static str,
    pub name: &'static str,
    pub ordinal: u32,
    pub palette: Pal,
    pub skip_normal_map: bool,
    pub allow_realtime_palette: bool,
}

pub struct Mapping {
    version: u16,
    entries: HashMap<u32, Entry>,
    item: u32,
    set: u32,
    ordinal: u32,
}

impl Mapping {
    fn new(version: u16) -> Self {
        Mapping { version, entries: HashMap::new(), item: 0, set: 0, ordinal: 0 }
    }

    fn put(&mut self, e: Entry) {
        // HashMap::emplace keeps the first entry for a key
        self.entries.entry((self.set << 16) | self.item).or_insert(e);
        self.item += 1;
        self.ordinal += 1;
    }

    fn discard(&mut self, n: u32, applies: u16) {
        if self.version & applies != UNKNOWN {
            for _ in 0..n {
                // (C++ leaves the ordinal unset; none here, so GetByOrdinal() never finds it)
                let e = Entry { category: DISCARD, name: "", ordinal: u32::MAX, palette: Pal::Sprite, skip_normal_map: false, allow_realtime_palette: false };
                self.put(e);
            }
        }
    }

    fn skip(&mut self, n: u32) {
        self.item += n;
        self.ordinal += n;
    }

    fn next_set(&mut self, n: u32, applies: u16) {
        if self.version & applies != UNKNOWN {
            self.set += n;
            self.item = 0;
        }
    }

    fn add_v(&mut self, applies: u16, category: &'static str, name: &'static str, palette: Pal, skip_normal_map: bool, allow_realtime_palette: bool) {
        if self.version & applies != UNKNOWN {
            self.add(category, name, palette, skip_normal_map, allow_realtime_palette);
        }
    }

    fn add(&mut self, category: &'static str, name: &'static str, palette: Pal, skip_normal_map: bool, allow_realtime_palette: bool) {
        let ordinal = self.ordinal;
        self.put(Entry { category, name, ordinal, palette, skip_normal_map, allow_realtime_palette });
    }

    /// `Get()`
    pub fn get(&self, set: u32, item: u32) -> Option<&Entry> {
        if set > 0xffff || item > 0xffff {
            return None;
        }
        self.entries.get(&((set << 16) | item))
    }

    /// `GetByOrdinal()`
    pub fn by_ordinal(&self, ordinal: u32) -> Option<&Entry> {
        self.entries.values().find(|e| e.ordinal == ordinal)
    }
}

pub fn anim_mapping(version: u16) -> Mapping
    {
        let mut m = Mapping::new(version);

        if version == PLUS {
            m.skip(5); // Unimplemented weapon
            m.add("Pickup", "fast_fire_lori", Pal::Sprite, false, false);
            m.add("UI", "blaster_upgraded_lori", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            m.discard(4, ALL); // Beta version sprites

            m.next_set(1, ALL);
            m.add("Object", "crate_ammo_pepper", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_electro", Pal::Sprite, false, false);
            m.add("Object", "powerup_shield_laser", Pal::Sprite, false, false);
            m.add("Object", "powerup_unknown", Pal::Sprite, false, false);
            m.add("Object", "powerup_empty", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_blaster_lori", Pal::Sprite, false, false);
            m.add("Common", "SugarRushStars", Pal::Sprite, false, false);
            m.skip(1); // Carrotade

            m.next_set(1, ALL); // 3
            m.discard(3, ALL); // Lori's continue animations

            m.next_set(1, ALL); // 4

            //m.Add("UI"_s, "font_medium"_s);
            //m.Add("UI"_s, "font_small"_s);
            //m.Add("UI"_s, "font_large"_s);
            m.discard(3, ALL);

            //m.Add("UI"_s, "logo_plus"_s, skipNormalMap: true);
            m.discard(1, ALL);

            m.next_set(1, ALL); // 5
            m.add("Object", "powerup_swap_characters_lori", Pal::Sprite, false, false);

            //m.Add("UI"_s, "logo_plus_large"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            //m.Add("UI"_s, "logo_plus_small"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(2, ALL);

            m.next_set(1, ALL); // 6
            m.discard(5, ALL); // Reticles

        } else if version != UNKNOWN {
            let is_full = version & SHAREWARE != SHAREWARE;

            // set 0 (all)
            m.add("Unknown", "flame_blue", Pal::Sprite, false, false);
            m.add("Common", "bomb", Pal::Sprite, false, false);
            m.add("Common", "smoke_poof", Pal::Sprite, false, false);
            m.add("Common", "explosion_rf", Pal::Sprite, false, false);
            m.add("Common", "explosion_small", Pal::Sprite, false, false);
            m.add("Common", "explosion_large", Pal::Sprite, false, false);
            m.add("Common", "smoke_circling_gray", Pal::Sprite, false, false);
            m.add("Common", "smoke_circling_brown", Pal::Sprite, false, false);
            m.add("Weapon", "shield_water", Pal::Sprite, false, false);

            //m.Add("Unknown"_s, "brown_thing"_s);
            m.discard(1, ALL);

            m.add("Common", "explosion_pepper", Pal::Sprite, false, false);
            m.add("Weapon", "shield_lightning", Pal::Sprite, false, false);
            m.add("Weapon", "shield_lightning_trail", Pal::Sprite, false, false);
            m.add("Unknown", "flame_red", Pal::Sprite, false, false);
            m.add("Weapon", "shield_fire", Pal::Sprite, false, false);
            m.add("Weapon", "flare_diag_downleft", Pal::Sprite, false, false);
            m.add("Weapon", "flare_hor", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster", Pal::Sprite, false, false);
            m.add("UI", "blaster_upgraded_jazz", Pal::Sprite, false, false);
            m.add("UI", "blaster_upgraded_spaz", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_upgraded", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_blaster_upgraded_ver"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_blaster_ver"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_bouncer", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_bouncer_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_bouncer", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_hor", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_freezer_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_freezer", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_freezer_ver"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_freezer_upgraded_ver"_s);
            m.discard(1, ALL);

            m.add("Pickup", "ammo_seeker_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_seeker", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_seeker_ver_down"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_seeker_diag_downright"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_seeker_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_seeker_ver_up"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_seeker_diag_upright"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_seeker_upgraded_ver_down"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_seeker_upgraded_diag_downright"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_seeker_upgraded_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_seeker_upgraded_ver_up"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_seeker_upgraded_diag_upright"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_rf_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_rf_diag_downright"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_rf_upgraded_diag_downright"_s);
            m.discard(1, ALL);

            m.add("Pickup", "ammo_rf_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_rf", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_rf_upgraded_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_rf_upgraded_ver"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_rf_upgraded_diag_upright"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_rf_ver"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_rf_diag_upright"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_toaster", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_toaster_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_toaster", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_toaster_upgraded", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_tnt", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_fireball_hor", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_pepper_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_pepper", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_fireball_upgraded_hor", Pal::Sprite, false, false);

            //m.Add("Weapon"_s, "bullet_fireball_ver"_s);
            m.discard(1, ALL);
            //m.Add("Weapon"_s, "bullet_fireball_upgraded_ver"_s);
            m.discard(1, ALL);

            m.add("Weapon", "bullet_bladegun", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_electro_upgraded", Pal::Sprite, false, false);
            m.add("Pickup", "ammo_electro", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bladegun_upgraded", Pal::Sprite, false, false);
            m.add("Common", "explosion_tiny", Pal::Sprite, false, false);
            m.add("Common", "explosion_freezer_maybe", Pal::Sprite, false, false);
            m.add("Common", "explosion_tiny_black", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_fireball_upgraded_hor_2", Pal::Sprite, false, false);
            m.add("Weapon", "flare_hor_2", Pal::Sprite, false, false);
            m.add("Unknown", "green_explosion", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bladegun_alt", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_tnt_explosion", Pal::Sprite, false, false);
            m.add("Object", "container_ammo_shrapnel_1", Pal::Sprite, false, false);
            m.add("Object", "container_ammo_shrapnel_2", Pal::Sprite, false, false);
            m.add("Common", "explosion_upwards", Pal::Sprite, false, false);
            m.add("Common", "explosion_bomb", Pal::Sprite, false, false);
            m.add("Common", "smoke_circling_white", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Bat", "idle", Pal::Sprite, false, false);
                m.add("Bat", "resting", Pal::Sprite, false, false);
                m.add("Bat", "takeoff_1", Pal::Sprite, false, false);
                m.add("Bat", "takeoff_2", Pal::Sprite, false, false);
                m.add("Bat", "roost", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Bee", "swarm", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Bee", "swarm_2", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "pushbox_crate", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "pushbox_rock", Pal::Sprite, false, false);
                m.next_set(1, ALL);

                //m.Add("Unknown"_s, "diamondus_tileset_tree"_s);
                m.discard(1, ALL);

                m.next_set(1, ALL);
                m.add("Bilsy", "throw_fireball", Pal::Sprite, false, false);
                m.add("Bilsy", "appear", Pal::Sprite, false, false);
                m.add("Bilsy", "vanish", Pal::Sprite, false, false);
                m.add("Bilsy", "bullet_fireball", Pal::Sprite, false, false);
                m.add("Bilsy", "idle", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Birdy", "charge_diag_downright", Pal::Sprite, false, false);
            m.add("Birdy", "charge_ver", Pal::Sprite, false, false);
            m.add("Birdy", "charge_diag_upright", Pal::Sprite, false, false);
            m.add("Birdy", "caged", Pal::Sprite, false, false);
            m.add("Birdy", "cage_destroyed", Pal::Sprite, false, false);
            m.add("Birdy", "die", Pal::Sprite, false, false);
            m.add("Birdy", "feather_green", Pal::Sprite, false, false);
            m.add("Birdy", "feather_red", Pal::Sprite, false, false);
            m.add("Birdy", "feather_green_and_red", Pal::Sprite, false, false);
            m.add("Birdy", "fly", Pal::Sprite, false, false);
            m.add("Birdy", "hurt", Pal::Sprite, false, false);
            m.add("Birdy", "idle_worm", Pal::Sprite, false, false);
            m.add("Birdy", "idle_turn_head_left", Pal::Sprite, false, false);
            m.add("Birdy", "idle_look_left", Pal::Sprite, false, false);
            m.add("Birdy", "idle_turn_head_left_back", Pal::Sprite, false, false);
            m.add("Birdy", "idle_turn_head_right", Pal::Sprite, false, false);
            m.add("Birdy", "idle_look_right", Pal::Sprite, false, false);
            m.add("Birdy", "idle_turn_head_right_back", Pal::Sprite, false, false);
            m.add("Birdy", "idle", Pal::Sprite, false, false);
            m.add("Birdy", "corpse", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                //m.Add("Unimplemented"_s, "bonus_birdy"_s);	// Unused
                m.discard(1, ALL);
                m.next_set(1, ALL); // set 10 (all)
                m.add("Platform", "ball", Pal::Sprite, false, false);
                m.add("Platform", "ball_chain", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "bonus_active", Pal::Sprite, false, false);
                m.add("Object", "bonus_inactive", Pal::Sprite, false, false); // Unused
            }

            m.next_set(1, ALL);
            m.add("UI", "boss_health_bar", Pal::Sprite, true, false);
            m.next_set(1, ALL);
            m.add("Bridge", "rope", Pal::Sprite, false, false);
            m.add("Bridge", "stone", Pal::Sprite, false, false);
            m.add("Bridge", "vine", Pal::Sprite, false, false);
            m.add("Bridge", "stone_red", Pal::Sprite, false, false);
            m.add("Bridge", "log", Pal::Sprite, false, false);
            m.add("Bridge", "gem", Pal::Sprite, false, false);
            m.add("Bridge", "lab", Pal::Sprite, false, false);
            m.next_set(1, ALL);
            m.add("Bubba", "spew_fireball", Pal::Sprite, false, false);
            m.add("Bubba", "corpse", Pal::Sprite, false, false);
            m.add("Bubba", "jump", Pal::Sprite, false, false);
            m.add("Bubba", "jump_fall", Pal::Sprite, false, false);
            m.add("Bubba", "fireball", Pal::Sprite, false, false);
            m.add("Bubba", "hop", Pal::Sprite, false, false);
            m.add("Bubba", "tornado", Pal::Sprite, false, false);
            m.add("Bubba", "tornado_start", Pal::Sprite, false, false);
            m.add("Bubba", "tornado_end", Pal::Sprite, false, false);
            m.next_set(1, ALL);
            m.add("Bee", "bee", Pal::Sprite, false, false);
            m.add("Bee", "bee_turn", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Unimplemented", "butterfly", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Pole", "carrotus", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Cheshire", "platform_appear", Pal::Sprite, false, false);
                m.add("Cheshire", "platform_vanish", Pal::Sprite, false, false);
                m.add("Cheshire", "platform_idle", Pal::Sprite, false, false);
                m.add("Cheshire", "platform_invisible", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Cheshire", "hook_appear", Pal::Sprite, false, false);
            m.add("Cheshire", "hook_vanish", Pal::Sprite, false, false);
            m.add("Cheshire", "hook_idle", Pal::Sprite, false, false);
            m.add("Cheshire", "hook_invisible", Pal::Sprite, false, false);

            m.next_set(1, ALL); // set 20 (all)
            m.add("Caterpillar", "exhale_start", Pal::Sprite, false, false);
            m.add("Caterpillar", "exhale", Pal::Sprite, false, false);
            m.add("Caterpillar", "disoriented", Pal::Sprite, false, false);
            m.add("Caterpillar", "idle", Pal::Sprite, false, false);
            m.add("Caterpillar", "inhale_start", Pal::Sprite, false, false);
            m.add("Caterpillar", "inhale", Pal::Sprite, false, false);
            m.add("Caterpillar", "smoke", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("BirdyYellow", "charge_diag_downright_placeholder", Pal::Sprite, false, false);
                m.add("BirdyYellow", "charge_ver", Pal::Sprite, false, false);
                m.add("BirdyYellow", "charge_diag_upright", Pal::Sprite, false, false);
                m.add("BirdyYellow", "caged", Pal::Sprite, false, false);
                m.add("BirdyYellow", "cage_destroyed", Pal::Sprite, false, false);
                m.add("BirdyYellow", "die", Pal::Sprite, false, false);
                m.add("BirdyYellow", "feather_blue", Pal::Sprite, false, false);
                m.add("BirdyYellow", "feather_yellow", Pal::Sprite, false, false);
                m.add("BirdyYellow", "feather_blue_and_yellow", Pal::Sprite, false, false);
                m.add("BirdyYellow", "fly", Pal::Sprite, false, false);
                m.add("BirdyYellow", "hurt", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_worm", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_turn_head_left", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_look_left", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_turn_head_left_back", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_turn_head_right", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_look_right", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle_turn_head_right_back", Pal::Sprite, false, false);
                m.add("BirdyYellow", "idle", Pal::Sprite, false, false);
                m.add("BirdyYellow", "corpse", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Common", "water_bubble_1", Pal::Sprite, false, false);
            m.add("Common", "water_bubble_2", Pal::Sprite, false, false);
            m.add("Common", "water_bubble_3", Pal::Sprite, false, false);
            m.add("Common", "water_splash", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            m.add("Jazz", "gameover_continue", Pal::Sprite, false, false);
            m.add("Jazz", "gameover_idle", Pal::Sprite, false, false);
            m.add("Jazz", "gameover_end", Pal::Sprite, false, false);
            m.add("Spaz", "gameover_continue", Pal::Sprite, false, false);
            m.add("Spaz", "gameover_idle", Pal::Sprite, false, false);
            m.add("Spaz", "gameover_end", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Demon", "idle", Pal::Sprite, false, false);
                m.add("Demon", "attack_start", Pal::Sprite, false, false);
                m.add("Demon", "attack", Pal::Sprite, false, false);
                m.add("Demon", "attack_end", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.discard(4, ALL); // Green rectangles
            m.add("Common", "ice_block", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Devan", "bullet_small", Pal::Sprite, false, false);
                m.add("Devan", "remote_idle", Pal::Sprite, false, false);
                m.add("Devan", "remote_fall_warp_out", Pal::Sprite, false, false);
                m.add("Devan", "remote_fall", Pal::Sprite, false, false);
                m.add("Devan", "remote_fall_rotate", Pal::Sprite, false, false);
                m.add("Devan", "remote_fall_warp_in", Pal::Sprite, false, false);
                m.add("Devan", "remote_warp_out", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Devan", "demon_spew_fireball", Pal::Sprite, false, false);
                m.add("Devan", "disoriented", Pal::Sprite, false, false);
                m.add("Devan", "freefall", Pal::Sprite, false, false);
                m.add("Devan", "disoriented_start", Pal::Sprite, false, false);
                m.add("Devan", "demon_fireball", Pal::Sprite, false, false);
                m.add("Devan", "demon_fly", Pal::Sprite, false, false);
                m.add("Devan", "demon_transform_start", Pal::Sprite, false, false);
                m.add("Devan", "demon_transform_end", Pal::Sprite, false, false);
                m.add("Devan", "disarmed_idle", Pal::Sprite, false, false);
                m.add("Devan", "demon_turn", Pal::Sprite, false, false);
                m.add("Devan", "disarmed_warp_in", Pal::Sprite, false, false);
                m.add("Devan", "disoriented_warp_out", Pal::Sprite, false, false);
                m.add("Devan", "disarmed", Pal::Sprite, false, false);
                m.add("Devan", "crouch", Pal::Sprite, false, false);
                m.add("Devan", "shoot", Pal::Sprite, false, false);
                m.add("Devan", "disarmed_gun", Pal::Sprite, false, false);
                m.add("Devan", "jump", Pal::Sprite, false, false);
                m.add("Devan", "bullet", Pal::Sprite, false, false);
                m.add("Devan", "run", Pal::Sprite, false, false);
                m.add("Devan", "run_end", Pal::Sprite, false, false);
                m.add("Devan", "jump_end", Pal::Sprite, false, false);
                m.add("Devan", "idle", Pal::Sprite, false, false);
                m.add("Devan", "warp_in", Pal::Sprite, false, false);
                m.add("Devan", "warp_out", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Pole", "diamondus", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Doggy", "attack", Pal::Sprite, false, false);
                m.add("Doggy", "walk", Pal::Sprite, false, false);

                m.next_set(1, ALL); // set 30 (all)
                //m.Add("Unimplemented"_s, "door"_s);	// Unused
                //m.Add("Unimplemented"_s, "door_enter_jazz_spaz"_s);	// Unused
                m.discard(2, ALL);
            }

            m.next_set(1, ALL);
            m.add("Dragonfly", "idle", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Dragon", "attack", Pal::Sprite, false, false);
                m.add("Dragon", "idle", Pal::Sprite, false, false);
                m.add("Dragon", "turn", Pal::Sprite, false, false);

                m.next_set(1, BASE | HH);
                m.next_set(2, TSF | CC);
            }

            m.next_set(4, ALL);
            m.add("Eva", "blink", Pal::Sprite, false, false);
            m.add("Eva", "idle", Pal::Sprite, false, false);
            m.add("Eva", "kiss_start", Pal::Sprite, false, false);
            m.add("Eva", "kiss_end", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            m.add("UI", "icon_birdy", Pal::Sprite, false, false);
            m.add("UI", "icon_birdy_yellow", Pal::Sprite, false, false);
            m.add("UI", "icon_frog", Pal::Sprite, false, false);
            m.add("UI", "icon_jazz", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "UI", "icon_lori", Pal::Sprite, false, false);
            m.add("UI", "icon_spaz", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL); // set 41 (1.24) / set 40 (1.23)
                m.add("FatChick", "attack", Pal::Sprite, false, false);
                m.add("FatChick", "walk", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Fencer", "attack", Pal::Sprite, false, false);
                m.add("Fencer", "idle", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Fish", "attack", Pal::Sprite, false, false);
                m.add("Fish", "idle", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("CTF", "arrow", Pal::Sprite, false, false);
            m.add("CTF", "base", Pal::Sprite, false, false);
            m.add("CTF", "lights", Pal::Sprite, false, false);
            m.add("CTF", "flag_blue", Pal::Sprite, false, false);
            m.add("UI", "ctf_flag_blue", Pal::Sprite, false, false);
            m.add("CTF", "base_eva", Pal::Sprite, false, false);
            m.add("CTF", "base_eva_cheer", Pal::Sprite, false, false);
            m.add("CTF", "flag_red", Pal::Sprite, false, false);
            m.add("UI", "ctf_flag_red", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.discard(1, ALL); // Strange green circles
            }

            m.next_set(1, ALL);
            //m.Add("UI"_s, "font_medium"_s);
            //m.Add("UI"_s, "font_small"_s);
            //m.Add("UI"_s, "font_large"_s);
            m.discard(3, ALL);

            //m.Add("UI"_s, "logo"_s, skipNormalMap: true);
            m.discard(1, ALL);
            //m.Add(JJ2Version::CC, "UI"_s, "cc_logo"_s);
            m.discard(1, CC);

            m.next_set(1, ALL);
            m.add("Frog", "fall_land", Pal::Sprite, false, false);
            m.add("Frog", "hurt", Pal::Sprite, false, false);
            m.add("Frog", "idle", Pal::Sprite, false, false);
            m.add("Jazz", "transform_frog", Pal::Sprite, false, false);
            m.add("Frog", "fall", Pal::Sprite, false, false);
            m.add("Frog", "jump_start", Pal::Sprite, false, false);
            m.add("Frog", "crouch", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "transform_frog", Pal::Sprite, false, false);
            m.add("Frog", "tongue_diag_upright", Pal::Sprite, false, false);
            m.add("Frog", "tongue_hor", Pal::Sprite, false, false);
            m.add("Frog", "tongue_ver", Pal::Sprite, false, false);
            m.add("Spaz", "transform_frog", Pal::Sprite, false, false);
            m.add("Frog", "run", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Platform", "carrotus_fruit", Pal::Sprite, false, false);
                m.add("Platform", "carrotus_fruit_chain", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                //m.Add("Pickup"_s, "gem_gemring"_s, keepIndexed: true);
                m.discard(1, ALL);
                m.next_set(1, ALL); // set 50 (1.24) / set 49 (1.23)
                m.add("Unimplemented", "boxing_glove_stiff", Pal::Sprite, false, false);
                m.add("Unimplemented", "boxing_glove_stiff_idle", Pal::Sprite, false, false);
                m.add("Unimplemented", "boxing_glove_normal", Pal::Sprite, false, false);
                m.add("Unimplemented", "boxing_glove_normal_idle", Pal::Sprite, false, false);
                m.add("Unimplemented", "boxing_glove_relaxed", Pal::Sprite, false, false);
                m.add("Unimplemented", "boxing_glove_relaxed_idle", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Platform", "carrotus_grass", Pal::Sprite, false, false);
                m.add("Platform", "carrotus_grass_chain", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("MadderHatter", "cup", Pal::Sprite, false, false);
            m.add("MadderHatter", "hat", Pal::Sprite, false, false);
            m.add("MadderHatter", "attack", Pal::Sprite, false, false);
            m.add("MadderHatter", "bullet_spit", Pal::Sprite, false, false);
            m.add("MadderHatter", "walk", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Helmut", "idle", Pal::Sprite, false, false);
                m.add("Helmut", "walk", Pal::Sprite, false, false);
            }

            m.next_set(2, ALL);
            m.add_v(BASE | HH, "Jazz", "unused_unknown_disoriented", Pal::Sprite, false, false);
            m.add("Jazz", "airboard", Pal::Sprite, false, false);
            m.add("Jazz", "airboard_turn", Pal::Sprite, false, false);
            m.add("Jazz", "buttstomp_end", Pal::Sprite, false, false);
            m.add("Jazz", "corpse", Pal::Sprite, false, false);
            m.add("Jazz", "die", Pal::Sprite, false, false);
            m.add("Jazz", "crouch_start", Pal::Sprite, false, false);
            m.add("Jazz", "crouch", Pal::Sprite, false, false);
            m.add("Jazz", "crouch_shoot", Pal::Sprite, false, false);
            m.add("Jazz", "crouch_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_door_enter", Pal::Sprite, false, false);
            m.add("Jazz", "vine_walk", Pal::Sprite, false, false);
            m.add("Jazz", "eol", Pal::Sprite, false, false);
            m.add("Jazz", "fall", Pal::Sprite, false, false);
            m.add("Jazz", "buttstomp", Pal::Sprite, false, false);
            m.add("Jazz", "fall_end", Pal::Sprite, false, false);
            m.add("Jazz", "shoot", Pal::Sprite, false, false);
            m.add("Jazz", "shoot_ver", Pal::Sprite, false, false);
            m.add("Jazz", "shoot_end", Pal::Sprite, false, false);
            m.add("Jazz", "transform_frog_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "ledge_climb", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot_start", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot_up_end", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot_up", Pal::Sprite, false, false);
            m.add("Jazz", "vine_idle", Pal::Sprite, false, false);
            m.add("Jazz", "vine_idle_flavor", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot_end", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot", Pal::Sprite, false, false);
            m.add("Jazz", "copter", Pal::Sprite, false, false);
            m.add("Jazz", "copter_shoot_start", Pal::Sprite, false, false);
            m.add("Jazz", "copter_shoot", Pal::Sprite, false, false);
            m.add("Jazz", "pole_h", Pal::Sprite, false, false);
            m.add("Jazz", "hurt", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_1", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_2", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_3", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_4", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_5", Pal::Sprite, false, false);
            m.add("Jazz", "vine_shoot_up_start", Pal::Sprite, false, false);
            m.add("Jazz", "fall_shoot", Pal::Sprite, false, false);
            m.add("Jazz", "jump_unknown_1", Pal::Sprite, false, false);
            m.add("Jazz", "jump_unknown_2", Pal::Sprite, false, false);
            m.add("Jazz", "jump", Pal::Sprite, false, false);
            m.add("Jazz", "ledge", Pal::Sprite, false, false);
            m.add("Jazz", "lift", Pal::Sprite, false, false);
            m.add("Jazz", "lift_end", Pal::Sprite, false, false);
            m.add("Jazz", "lift_start", Pal::Sprite, false, false);
            m.add("Jazz", "lookup_start", Pal::Sprite, false, false);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_diag_upright"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_ver_up"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_diag_upleft_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_diag_downleft_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_ver_down"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Jazz"_s, "unused_run_diag_downright"_s);
            m.discard(7, BASE | HH);
            m.add("Jazz", "dizzy_walk", Pal::Sprite, false, false);
            m.add("Jazz", "push", Pal::Sprite, false, false);
            m.add("Jazz", "shoot_start", Pal::Sprite, false, false);
            m.add("Jazz", "revup_start", Pal::Sprite, false, false);
            m.add("Jazz", "revup", Pal::Sprite, false, false);
            m.add("Jazz", "revup_end", Pal::Sprite, false, false);
            m.add("Jazz", "fall_diag", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unknown_mid_frame", Pal::Sprite, false, false);
            m.add("Jazz", "jump_diag", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_jump_shoot_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_jump_shoot_ver_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_jump_shoot_ver", Pal::Sprite, false, false);
            m.add("Jazz", "ball", Pal::Sprite, false, false);
            m.add("Jazz", "run", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_run_aim_diag", Pal::Sprite, false, false);
            m.add("Jazz", "dash_start", Pal::Sprite, false, false);
            m.add("Jazz", "dash", Pal::Sprite, false, false);
            m.add("Jazz", "dash_stop", Pal::Sprite, false, false);
            m.add("Jazz", "walk_stop", Pal::Sprite, false, false);
            m.add("Jazz", "run_stop", Pal::Sprite, false, false);
            m.add("Jazz", "spring", Pal::Sprite, false, false);
            m.add("Jazz", "idle", Pal::Sprite, false, false);
            m.add("Jazz", "uppercut", Pal::Sprite, false, false);
            m.add("Jazz", "uppercut_end", Pal::Sprite, false, false);
            m.add("Jazz", "uppercut_start", Pal::Sprite, false, false);
            m.add("Jazz", "dizzy", Pal::Sprite, false, false);
            m.add("Jazz", "swim_diag_downright", Pal::Sprite, false, false);
            m.add("Jazz", "swim_right", Pal::Sprite, false, false);
            m.add("Jazz", "swim_diag_right_to_downright", Pal::Sprite, false, false);
            m.add("Jazz", "swim_diag_right_to_upright", Pal::Sprite, false, false);
            m.add("Jazz", "swim_diag_upright", Pal::Sprite, false, false);
            m.add("Jazz", "swing", Pal::Sprite, false, false);
            m.add("Jazz", "warp_in", Pal::Sprite, false, false);
            m.add("Jazz", "warp_out_freefall", Pal::Sprite, false, false);
            m.add("Jazz", "freefall", Pal::Sprite, false, false);
            m.add("Jazz", "warp_in_freefall", Pal::Sprite, false, false);
            m.add("Jazz", "warp_out", Pal::Sprite, false, false);
            m.add("Jazz", "pole_v", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_crouch_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_crouch_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_fall", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_hurt", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_idle", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_jump", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_crouch_end_2", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_lookup_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_run", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_unarmed_stare", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Jazz", "unused_lookup_start_2", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_idle_flavor_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_jump_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_dash_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_rotate_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_ball_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_run_2"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unimplemented"_s, "bonus_jazz_idle_2"_s);
            m.discard(7, BASE | HH);
            //m.Add("Unimplemented"_s, "bonus_jazz_idle_flavor"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_jump"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_ball"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_run"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_dash"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_rotate"_s);
            //m.Add("Unimplemented"_s, "bonus_jazz_idle"_s);
            m.discard(7, ALL);

            if is_full {
                m.next_set(2, ALL);
                m.add("Pole", "jungle", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("LabRat", "attack", Pal::Sprite, false, false);
            m.add("LabRat", "idle", Pal::Sprite, false, false);
            m.add("LabRat", "walk", Pal::Sprite, false, false);

            m.next_set(1, ALL); // set 60 (1.24) / set 59 (1.23)
            m.add("Lizard", "copter_attack", Pal::Sprite, false, false);
            m.add("Lizard", "bomb", Pal::Sprite, false, false);
            m.add("Lizard", "copter_idle", Pal::Sprite, false, false);
            m.add("Lizard", "copter", Pal::Sprite, false, false);
            m.add("Lizard", "walk", Pal::Sprite, false, false);

            m.next_set(1, TSF | CC);
            m.add_v(TSF | CC, "Lori", "airboard", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "airboard_turn", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "buttstomp_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "corpse", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "die", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "crouch_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "crouch", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "crouch_shoot", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "crouch_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_walk", Pal::Sprite, false, false);
            //m.Add(JJ2Version::TSF | JJ2Version::CC, "Lori"_s, "eol"_s);
            m.discard(1, TSF | CC);
            m.add_v(TSF | CC, "Lori", "fall", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "buttstomp", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "fall_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "shoot", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "shoot_ver", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "shoot_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "transform_frog_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot_up_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot_up", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_idle", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_idle_flavor", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "copter", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "copter_shoot_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "copter_shoot", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "pole_h", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle_flavor_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle_flavor_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle_flavor_3", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle_flavor_4", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle_flavor_5", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "vine_shoot_up_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "fall_shoot", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_unknown_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_unknown_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "ledge", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "lift", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "lift_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "lift_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "lookup_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "dizzy_walk", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "push", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "shoot_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "revup_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "revup", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "revup_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "fall_diag", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_diag", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "ball", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "run", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "dash_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "dash", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "dash_stop", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "walk_stop", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "run_stop", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "spring", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "idle", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "uppercut_placeholder_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "uppercut_placeholder_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "sidekick", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "dizzy", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swim_diag_downright", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swim_right", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swim_diag_right_to_downright", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swim_diag_right_to_upright", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swim_diag_upright", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "swing", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "warp_in", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "warp_out_freefall", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "freefall", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "warp_in_freefall", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "warp_out", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "pole_v", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC);
            m.add_v(TSF | CC, "Lori", "idle_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "gun", Pal::Sprite, false, false);

            m.next_set(1, TSF | CC);
            m.next_set(1, ALL);
            //m.Add("UI"_s, "multiplayer_char"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(1, ALL);

            //m.Add("UI"_s, "multiplayer_color"_s, JJ2DefaultPalette.Menu);
            m.discard(1, ALL);

            m.add("UI", "character_art_difficulty_jazz", Pal::Menu, true, false);
            //m.Add(JJ2Version::TSF | JJ2Version::CC, "UI"_s, "character_art_difficulty_lori"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, TSF | CC);
            m.add("UI", "character_art_difficulty_spaz", Pal::Menu, true, false);
            //m.Add("Unimplemented"_s, "key"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, ALL);

            //m.Add("UI"_s, "loading_bar"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(1, ALL);
            //m.Add("UI"_s, "multiplayer_mode"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, ALL);
            //m.Add("UI"_s, "character_name_jazz"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(1, ALL);
            //m.Add(JJ2Version::TSF | JJ2Version::CC, "UI"_s, "character_name_lori"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(1, TSF | CC);
            //m.Add("UI"_s, "character_name_spaz"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(1, ALL);

            //m.Add("UI"_s, "character_art_jazz"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, ALL);
            //m.Add(JJ2Version::TSF | JJ2Version::CC, "UI"_s, "character_art_lori"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, TSF | CC);
            //m.Add("UI"_s, "character_art_spaz"_s, JJ2DefaultPalette::Menu, true);
            m.discard(1, ALL);
            m.next_set(1, ALL);

            //m.Add("UI"_s, "font_medium_2"_s, JJ2DefaultPalette.Menu);
            //m.Add("UI"_s, "font_small_2"_s, JJ2DefaultPalette.Menu);
            //m.Add("UI"_s, "logo_large"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            //m.Add(JJ2Version::TSF | JJ2Version::CC, "UI"_s, "tsf_title"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            //m.Add(JJ2Version::CC, "UI"_s, "menu_snow"_s, JJ2DefaultPalette.Menu);
            //m.Add("UI"_s, "logo_small"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            //m.Add(JJ2Version::CC, "UI"_s, "cc_title"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            //m.Add(JJ2Version::CC, "UI"_s, "cc_title_small"_s, JJ2DefaultPalette.Menu, skipNormalMap: true);
            m.discard(8, ALL);

            if is_full {
                m.next_set(2, ALL);
                m.add("Monkey", "banana", Pal::Sprite, false, false);
                m.add("Monkey", "banana_splat", Pal::Sprite, false, false);
                m.add("Monkey", "jump", Pal::Sprite, false, false);
                m.add("Monkey", "walk_start", Pal::Sprite, false, false);
                m.add("Monkey", "walk_end", Pal::Sprite, false, false);
                m.add("Monkey", "attack", Pal::Sprite, false, false);
                m.add("Monkey", "walk", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Moth", "green", Pal::Sprite, false, false);
                m.add("Moth", "gray", Pal::Sprite, false, false);
                m.add("Moth", "purple", Pal::Sprite, false, false);
                m.add("Moth", "pink", Pal::Sprite, false, false);
            } else {
                m.next_set(1, ALL);
            }

            m.next_set(3, ALL); // set 71 (1.24) / set 67 (1.23)
            m.add("Pickup", "1up", Pal::Sprite, false, false);
            m.add("Pickup", "food_apple", Pal::Sprite, false, false);
            m.add("Pickup", "food_banana", Pal::Sprite, false, false);
            m.add("Object", "container_barrel", Pal::Sprite, false, false);
            m.add("Common", "poof_brown", Pal::Sprite, false, false);
            m.add("Object", "container_box_crush", Pal::Sprite, false, false);
            m.add("Object", "container_barrel_shrapnel_1", Pal::Sprite, false, false);
            m.add("Object", "container_barrel_shrapnel_2", Pal::Sprite, false, false);
            m.add("Object", "container_barrel_shrapnel_3", Pal::Sprite, false, false);
            m.add("Object", "container_barrel_shrapnel_4", Pal::Sprite, false, false);
            m.add("Object", "powerup_shield_water", Pal::Sprite, false, false);
            m.add("Pickup", "food_burger", Pal::Sprite, false, false);
            m.add("Pickup", "food_cake", Pal::Sprite, false, false);
            m.add("Pickup", "food_candy", Pal::Sprite, false, false);
            m.add("Object", "checkpoint", Pal::Sprite, false, false);
            m.add("Pickup", "food_cheese", Pal::Sprite, false, false);
            m.add("Pickup", "food_cherry", Pal::Sprite, false, false);
            m.add("Pickup", "food_chicken", Pal::Sprite, false, false);
            m.add("Pickup", "food_chips", Pal::Sprite, false, false);
            m.add("Pickup", "food_chocolate", Pal::Sprite, false, false);
            m.add("Pickup", "food_cola", Pal::Sprite, false, false);
            m.add("Pickup", "carrot", Pal::Sprite, false, false);
            m.add("Pickup", "gem", Pal::Sprite, false, true);
            m.add("Pickup", "food_cucumber", Pal::Sprite, false, false);
            m.add("Pickup", "food_cupcake", Pal::Sprite, false, false);
            m.add("Pickup", "food_donut", Pal::Sprite, false, false);
            m.add("Pickup", "food_eggplant", Pal::Sprite, false, false);
            m.add("Unknown", "green_blast_thing", Pal::Sprite, false, false);
            m.add("Object", "exit_sign", Pal::Sprite, false, false);
            m.add("Pickup", "fast_fire_jazz", Pal::Sprite, false, false);
            m.add("Pickup", "fast_fire_spaz", Pal::Sprite, false, false);
            m.add("Object", "powerup_shield_fire", Pal::Sprite, false, false);
            m.add("Pickup", "food_fries", Pal::Sprite, false, false);
            m.add("Pickup", "fast_feet", Pal::Sprite, false, false);
            m.add("Object", "gem_giant", Pal::Sprite, false, true);

            //m.Add("Pickup"_s, "gem2"_s, keepIndexed: true);
            m.discard(1, ALL);

            m.add("Pickup", "airboard", Pal::Sprite, false, false);
            m.add("Pickup", "coin_gold", Pal::Sprite, false, false);
            m.add("Pickup", "food_grapes", Pal::Sprite, false, false);
            m.add("Pickup", "food_ham", Pal::Sprite, false, false);
            m.add("Pickup", "carrot_fly", Pal::Sprite, false, false);
            m.add("UI", "heart", Pal::Sprite, true, false);
            m.add("Pickup", "freeze_enemies", Pal::Sprite, false, false);
            m.add("Pickup", "food_ice_cream", Pal::Sprite, false, false);
            m.add("Common", "ice_break_shrapnel_1", Pal::Sprite, false, false);
            m.add("Common", "ice_break_shrapnel_2", Pal::Sprite, false, false);
            m.add("Common", "ice_break_shrapnel_3", Pal::Sprite, false, false);
            m.add("Common", "ice_break_shrapnel_4", Pal::Sprite, false, false);
            m.add("Pickup", "food_lemon", Pal::Sprite, false, false);
            m.add("Pickup", "food_lettuce", Pal::Sprite, false, false);
            m.add("Pickup", "food_lime", Pal::Sprite, false, false);
            m.add("Object", "powerup_shield_lightning", Pal::Sprite, false, false);
            m.add("Object", "trigger_crate", Pal::Sprite, false, false);
            m.add("Pickup", "food_milk", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_bouncer", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_freezer", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_seeker", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_rf", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_toaster", Pal::Sprite, false, false);
            m.add("Object", "crate_ammo_tnt", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_blaster_jazz", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_bouncer", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_freezer", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_seeker", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_rf", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_toaster", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_pepper", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_electro", Pal::Sprite, false, false);
            m.add("Object", "powerup_transform_birdy", Pal::Sprite, false, false);
            m.add("Object", "powerup_transform_birdy_yellow", Pal::Sprite, false, false);
            m.add("Object", "powerup_swap_characters", Pal::Sprite, false, false);
            m.add("Pickup", "food_orange", Pal::Sprite, false, false);
            m.add("Pickup", "carrot_invincibility", Pal::Sprite, false, false);
            m.add("Pickup", "food_peach", Pal::Sprite, false, false);
            m.add("Pickup", "food_pear", Pal::Sprite, false, false);
            m.add("Pickup", "food_soda", Pal::Sprite, false, false);
            m.add("Pickup", "food_pie", Pal::Sprite, false, false);
            m.add("Pickup", "food_pizza", Pal::Sprite, false, false);
            m.add("Pickup", "potion", Pal::Sprite, false, false);
            m.add("Pickup", "food_pretzel", Pal::Sprite, false, false);
            m.add("Pickup", "food_sandwich", Pal::Sprite, false, false);
            m.add("Pickup", "food_strawberry", Pal::Sprite, false, false);
            m.add("Pickup", "carrot_full", Pal::Sprite, false, false);
            m.add("Object", "powerup_upgrade_blaster_spaz", Pal::Sprite, false, false);
            m.add("Pickup", "coin_silver", Pal::Sprite, false, false);
            m.add("Unknown", "green_blast_thing_2", Pal::Sprite, false, false);
            m.add("Common", "generator", Pal::Sprite, false, false);
            m.add("Pickup", "stopwatch", Pal::Sprite, false, false);
            m.add("Pickup", "food_taco", Pal::Sprite, false, false);
            m.add("Pickup", "food_thing", Pal::Sprite, false, false);
            m.add("Object", "tnt", Pal::Sprite, false, false);
            m.add("Pickup", "food_hotdog", Pal::Sprite, false, false);
            m.add("Pickup", "food_watermelon", Pal::Sprite, false, false);
            m.add("Object", "container_crate_shrapnel_1", Pal::Sprite, false, false);
            m.add("Object", "container_crate_shrapnel_2", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Pinball", "bumper_500", Pal::Sprite, false, false);
                m.add("Pinball", "bumper_500_hit", Pal::Sprite, false, false);
                m.add("Pinball", "bumper_carrot", Pal::Sprite, false, false);
                m.add("Pinball", "bumper_carrot_hit", Pal::Sprite, false, false);

                m.add("Pinball", "paddle_left", Pal::Sprite, false, true);
                //m.Add("Pinball"_s, "paddle_right"_s, JJ2DefaultPalette.ByIndex);
                m.discard(1, ALL);

                m.next_set(1, ALL);
                m.add("Platform", "lab", Pal::Sprite, false, false);
                m.add("Platform", "lab_chain", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Pole", "psych", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Queen", "scream", Pal::Sprite, false, false);
                m.add("Queen", "ledge", Pal::Sprite, false, false);
                m.add("Queen", "ledge_recover", Pal::Sprite, false, false);
                m.add("Queen", "idle", Pal::Sprite, false, false);
                m.add("Queen", "brick", Pal::Sprite, false, false);
                m.add("Queen", "fall", Pal::Sprite, false, false);
                m.add("Queen", "stomp", Pal::Sprite, false, false);
                m.add("Queen", "backstep", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Rapier", "attack", Pal::Sprite, false, false);
                m.add("Rapier", "attack_swing", Pal::Sprite, false, false);
                m.add("Rapier", "idle", Pal::Sprite, false, false);
                m.add("Rapier", "attack_start", Pal::Sprite, false, false);
                m.add("Rapier", "attack_end", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Raven", "attack", Pal::Sprite, false, false);
                m.add("Raven", "idle", Pal::Sprite, false, false);
                m.add("Raven", "turn", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Robot", "spike_ball", Pal::Sprite, false, false);
                m.add("Robot", "attack_start", Pal::Sprite, false, false);
                m.add("Robot", "attack", Pal::Sprite, false, false);
                m.add("Robot", "copter", Pal::Sprite, false, false);
                m.add("Robot", "idle", Pal::Sprite, false, false);
                m.add("Robot", "attack_end", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_1", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_2", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_3", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_4", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_5", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_6", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_7", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_8", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_9", Pal::Sprite, false, false);
                m.add("Robot", "run", Pal::Sprite, false, false);
                m.add("Robot", "copter_start", Pal::Sprite, false, false);
                m.add("Robot", "copter_end", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Object", "rolling_rock", Pal::Sprite, false, false);

                m.next_set(1, ALL); // set 80 (1.24) / set 76 (1.23)
                m.add("TurtleRocket", "downright", Pal::Sprite, false, false);
                m.add("TurtleRocket", "upright", Pal::Sprite, false, false);
                m.add("TurtleRocket", "smoke", Pal::Sprite, false, false);
                m.add("TurtleRocket", "upright_to_downright", Pal::Sprite, false, false);

                m.next_set(3, ALL);
                m.add("Skeleton", "bone", Pal::Sprite, false, false);
                m.add("Skeleton", "skull", Pal::Sprite, false, false);
                m.add("Skeleton", "walk", Pal::Sprite, false, false);
            } else {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Pole", "diamondus_tree", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Common", "snow", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Bolly", "rocket", Pal::Sprite, false, false);
                m.add("Bolly", "mace_chain", Pal::Sprite, false, false);
                m.add("Bolly", "bottom", Pal::Sprite, false, false);
                m.add("Bolly", "top", Pal::Sprite, false, false);
                m.add("Bolly", "puff", Pal::Sprite, false, false);
                m.add("Bolly", "mace", Pal::Sprite, false, false);
                m.add("Bolly", "turret", Pal::Sprite, false, false);
                m.add("Bolly", "crosshairs", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Platform", "sonic", Pal::Sprite, false, false);
                m.add("Platform", "sonic_chain", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Sparks", "idle", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add_v(BASE | HH, "Spaz", "unused_unknown_disoriented", Pal::Sprite, false, false);
            m.add("Spaz", "airboard", Pal::Sprite, false, false);
            m.add("Spaz", "airboard_turn", Pal::Sprite, false, false);
            m.add("Spaz", "buttstomp_end", Pal::Sprite, false, false);
            m.add("Spaz", "corpse", Pal::Sprite, false, false);
            m.add("Spaz", "die", Pal::Sprite, false, false);
            m.add("Spaz", "crouch_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "crouch_shoot_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Spaz", "crouch", Pal::Sprite, false, false);
            m.add("Spaz", "crouch_shoot", Pal::Sprite, false, false);
            m.add("Spaz", "crouch_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_door_enter", Pal::Sprite, false, false);
            m.add("Spaz", "vine_walk", Pal::Sprite, false, false);
            m.add("Spaz", "eol", Pal::Sprite, false, false);
            m.add("Spaz", "fall", Pal::Sprite, false, false);
            m.add("Spaz", "buttstomp", Pal::Sprite, false, false);
            m.add("Spaz", "fall_end", Pal::Sprite, false, false);
            m.add("Spaz", "shoot", Pal::Sprite, false, false);
            m.add("Spaz", "shoot_ver", Pal::Sprite, false, false);
            m.add("Spaz", "shoot_end", Pal::Sprite, false, false);
            m.add("Spaz", "transform_frog_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "ledge_climb", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot_start", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot_up_end", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot_up", Pal::Sprite, false, false);
            m.add("Spaz", "vine_idle", Pal::Sprite, false, false);
            m.add("Spaz", "vine_idle_flavor", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot_end", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot", Pal::Sprite, false, false);
            m.add("Spaz", "copter", Pal::Sprite, false, false);
            m.add("Spaz", "copter_shoot_start", Pal::Sprite, false, false);
            m.add("Spaz", "copter_shoot", Pal::Sprite, false, false);
            m.add("Spaz", "pole_h", Pal::Sprite, false, false);
            m.add("Spaz", "hurt", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_1", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_2", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3_placeholder", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_4", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_5", Pal::Sprite, false, false);
            m.add("Spaz", "vine_shoot_up_start", Pal::Sprite, false, false);
            m.add("Spaz", "fall_shoot", Pal::Sprite, false, false);
            m.add("Spaz", "jump_unknown_1", Pal::Sprite, false, false);
            m.add("Spaz", "jump_unknown_2", Pal::Sprite, false, false);
            m.add("Spaz", "jump", Pal::Sprite, false, false);
            m.add("Spaz", "ledge", Pal::Sprite, false, false);
            m.add("Spaz", "lift", Pal::Sprite, false, false);
            m.add("Spaz", "lift_end", Pal::Sprite, false, false);
            m.add("Spaz", "lift_start", Pal::Sprite, false, false);
            m.add("Spaz", "lookup_start", Pal::Sprite, false, false);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_diag_upright"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_ver_up"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_diag_upleft_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_diag_downleft_reverse"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_ver_down"_s);
            //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Spaz"_s, "unused_run_diag_downright"_s);
            m.discard(7, BASE | HH);
            m.add("Spaz", "dizzy_walk", Pal::Sprite, false, false);
            m.add("Spaz", "push", Pal::Sprite, false, false);
            m.add("Spaz", "shoot_start", Pal::Sprite, false, false);
            m.add("Spaz", "revup_start", Pal::Sprite, false, false);
            m.add("Spaz", "revup", Pal::Sprite, false, false);
            m.add("Spaz", "revup_end", Pal::Sprite, false, false);
            m.add("Spaz", "fall_diag", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unknown_mid_frame", Pal::Sprite, false, false);
            m.add("Spaz", "jump_diag", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_jump_shoot_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_jump_shoot_ver_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_jump_shoot_ver", Pal::Sprite, false, false);
            m.add("Spaz", "ball", Pal::Sprite, false, false);
            m.add("Spaz", "run", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_run_aim_diag", Pal::Sprite, false, false);
            m.add("Spaz", "dash_start", Pal::Sprite, false, false);
            m.add("Spaz", "dash", Pal::Sprite, false, false);
            m.add("Spaz", "dash_stop", Pal::Sprite, false, false);
            m.add("Spaz", "walk_stop", Pal::Sprite, false, false);
            m.add("Spaz", "run_stop", Pal::Sprite, false, false);
            m.add("Spaz", "spring", Pal::Sprite, false, false);
            m.add("Spaz", "idle", Pal::Sprite, false, false);
            m.add("Spaz", "sidekick", Pal::Sprite, false, false);
            m.add("Spaz", "sidekick_end", Pal::Sprite, false, false);
            m.add("Spaz", "sidekick_start", Pal::Sprite, false, false);
            m.add("Spaz", "dizzy", Pal::Sprite, false, false);
            m.add("Spaz", "swim_diag_downright", Pal::Sprite, false, false);
            m.add("Spaz", "swim_right", Pal::Sprite, false, false);
            m.add("Spaz", "swim_diag_right_to_downright", Pal::Sprite, false, false);
            m.add("Spaz", "swim_diag_right_to_upright", Pal::Sprite, false, false);
            m.add("Spaz", "swim_diag_upright", Pal::Sprite, false, false);
            m.add("Spaz", "swing", Pal::Sprite, false, false);
            m.add("Spaz", "warp_in", Pal::Sprite, false, false);
            m.add("Spaz", "warp_out_freefall", Pal::Sprite, false, false);
            m.add("Spaz", "freefall", Pal::Sprite, false, false);
            m.add("Spaz", "warp_in_freefall", Pal::Sprite, false, false);
            m.add("Spaz", "warp_out", Pal::Sprite, false, false);
            m.add("Spaz", "pole_v", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_crouch_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_crouch_end", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_fall", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_hurt", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_idle", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_jump", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_crouch_end_2", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_lookup_start", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_run", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_unarmed_stare", Pal::Sprite, false, false);
            m.add_v(BASE | HH, "Spaz", "unused_lookup_start_2", Pal::Sprite, false, false);
            m.next_set(1, ALL); // set 90 (1.24) / set 86 (1.23)
            m.add("Spaz", "idle_flavor_3_start", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3_bird", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_5_spaceship", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                //m.Add("Unimplemented"_s, "bonus_spaz_idle_flavor"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_jump"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_ball"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_run"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_dash"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_rotate"_s);
                //m.Add("Unimplemented"_s, "bonus_spaz_idle"_s);
                m.discard(7, ALL);

                m.next_set(2, ALL);
                m.add("Object", "3d_spike", Pal::Sprite, false, false);
                m.add("Object", "3d_spike_chain", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                //m.Add("Object"_s, "3d_spike_2"_s);
                //m.Add("Object"_s, "3d_spike_2_chain"_s);
                m.discard(2, ALL);

                m.next_set(1, ALL);
                m.add("Platform", "spike", Pal::Sprite, false, false);
                m.add("Platform", "spike_chain", Pal::Sprite, false, false);
            } else {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Spring", "spring_blue_ver", Pal::Sprite, false, false);
            m.add("Spring", "spring_blue_hor", Pal::Sprite, false, false);
            m.add("Spring", "spring_blue_ver_reverse", Pal::Sprite, false, false);
            m.add("Spring", "spring_green_ver_reverse", Pal::Sprite, false, false);
            m.add("Spring", "spring_red_ver_reverse", Pal::Sprite, false, false);
            m.add("Spring", "spring_green_ver", Pal::Sprite, false, false);
            m.add("Spring", "spring_green_hor", Pal::Sprite, false, false);
            m.add("Spring", "spring_red_ver", Pal::Sprite, false, false);
            m.add("Spring", "spring_red_hor", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            m.add("Common", "steam_note", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Sucker", "walk_top", Pal::Sprite, false, false);
            m.add("Sucker", "inflated_deflate", Pal::Sprite, false, false);
            m.add("Sucker", "walk_ver_down", Pal::Sprite, false, false);
            m.add("Sucker", "fall", Pal::Sprite, false, false);
            m.add("Sucker", "inflated", Pal::Sprite, false, false);
            m.add("Sucker", "poof", Pal::Sprite, false, false);
            m.add("Sucker", "walk", Pal::Sprite, false, false);
            m.add("Sucker", "walk_ver_up", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL); // set 100 (1.24) / set 96 (1.23)
                m.add("TurtleTube", "idle", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("TurtleBoss", "attack_start", Pal::Sprite, false, false);
                m.add("TurtleBoss", "attack_end", Pal::Sprite, false, false);
                m.add("TurtleBoss", "shell", Pal::Sprite, false, false);
                m.add("TurtleBoss", "mace", Pal::Sprite, false, false);
                m.add("TurtleBoss", "idle", Pal::Sprite, false, false);
                m.add("TurtleBoss", "walk", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("TurtleTough", "walk", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Turtle", "attack", Pal::Sprite, false, false);
            m.add("Turtle", "idle_flavor", Pal::Sprite, false, false);
            m.add("Turtle", "turn_start", Pal::Sprite, false, false);
            m.add("Turtle", "turn_end", Pal::Sprite, false, false);
            m.add("Turtle", "shell_reverse", Pal::Sprite, false, false);
            m.add("Turtle", "shell", Pal::Sprite, false, false);
            m.add("Turtle", "idle", Pal::Sprite, false, false);
            m.add("Turtle", "walk", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Tweedle", "magnet_start", Pal::Sprite, false, false);
                m.add("Tweedle", "spin", Pal::Sprite, false, false);
                m.add("Tweedle", "magnet_end", Pal::Sprite, false, false);
                m.add("Tweedle", "shoot_jazz", Pal::Sprite, false, false);
                m.add("Tweedle", "shoot_spaz", Pal::Sprite, false, false);
                m.add("Tweedle", "hurt", Pal::Sprite, false, false);
                m.add("Tweedle", "idle", Pal::Sprite, false, false);
                m.add("Tweedle", "magnet", Pal::Sprite, false, false);
                m.add("Tweedle", "walk", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.add("Uterus", "closed_start", Pal::Sprite, false, false);
                m.add("Crab", "fall", Pal::Sprite, false, false);
                m.add("Uterus", "closed_idle", Pal::Sprite, false, false);
                m.add("Uterus", "idle", Pal::Sprite, false, false);
                m.add("Crab", "fall_end", Pal::Sprite, false, false);
                m.add("Uterus", "closed_end", Pal::Sprite, false, false);
                m.add("Uterus", "shield", Pal::Sprite, false, false);
                m.add("Crab", "walk", Pal::Sprite, false, false);

                m.next_set(1, ALL);
                m.discard(1, ALL); // Red dot

                m.add("Object", "vine", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "bonus10", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "bonus100", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Object", "bonus20", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL); // set 110 (1.24) / set 106 (1.23)
                m.add("Object", "bonus50", Pal::Sprite, false, false);
            }

            m.next_set(2, ALL);
            m.add("Witch", "attack", Pal::Sprite, false, false);
            m.add("Witch", "die", Pal::Sprite, false, false);
            m.add("Witch", "idle", Pal::Sprite, false, false);
            m.add("Witch", "bullet_magic", Pal::Sprite, false, false);

            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_throw_fireball", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_appear", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_vanish", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_bullet_fireball", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_idle", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_copter_attack", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_bomb", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_copter_idle", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_copter", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_walk", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_attack", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_idle_flavor", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_turn_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_turn_end", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_shell_reverse", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_shell", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_idle", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_walk", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC);
            m.add_v(TSF | CC, "Doggy", "xmas_attack", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Doggy", "xmas_walk", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC);
            m.add_v(TSF | CC, "Sparks", "ghost_idle", Pal::Sprite, false, false);
        }

        m
    }

pub fn sample_mapping(version: u16) -> Mapping
    {
        let mut m = Mapping::new(version);

        if version == PLUS {
            // Nothing is here...
        } else if version != UNKNOWN {
            let is_full = version & SHAREWARE != SHAREWARE;

            // set 0 (all)
            m.add("Weapon", "shield_water_1", Pal::Sprite, false, false);
            m.add("Weapon", "shield_water_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_3", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_4", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_5", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_upgraded_6", Pal::Sprite, false, false);
            m.add("Weapon", "tnt_explosion", Pal::Sprite, false, false);
            m.add("Weapon", "ricochet_contact", Pal::Sprite, false, false);
            m.add("Weapon", "ricochet_bullet_1", Pal::Sprite, false, false);
            m.add("Weapon", "ricochet_bullet_2", Pal::Sprite, false, false);
            m.add("Weapon", "ricochet_bullet_3", Pal::Sprite, false, false);
            m.add("Weapon", "shield_fire_noise_1", Pal::Sprite, false, false);
            m.add("Weapon", "shield_fire_noise_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_jazz_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_jazz_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_jazz_3", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_3", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_4", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_5", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_6", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_bouncer_7", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_jazz_4", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_pepper", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_3", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_4", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_freezer_upgraded_5", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_electro_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_electro_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_electro_3", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_rf", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_seeker", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_spaz_1", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_spaz_2", Pal::Sprite, false, false);
            m.add("Weapon", "bullet_blaster_spaz_3", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Bat", "noise", Pal::Sprite, false, false);
                m.next_set(6, ALL);
                m.add("Bilsy", "appear_2", Pal::Sprite, false, false);
                m.add("Bilsy", "snap", Pal::Sprite, false, false);
                m.add("Bilsy", "throw_fireball", Pal::Sprite, false, false);
                m.add("Bilsy", "fire_start", Pal::Sprite, false, false);
                m.add("Bilsy", "scary", Pal::Sprite, false, false);
                m.add("Bilsy", "thunder", Pal::Sprite, false, false);
                m.add("Bilsy", "appear_1", Pal::Sprite, false, false);
                m.next_set(4, ALL); // set 11 (all)
                m.add("Unknown", "unknown_bonus1", Pal::Sprite, false, false);
                m.add("Unknown", "unknown_bonusblub", Pal::Sprite, false, false);
            } else {
                m.next_set(1, ALL);
            }

            m.next_set(3, ALL); // set 14
            m.add("Bubba", "hop_1", Pal::Sprite, false, false);
            m.add("Bubba", "hop_2", Pal::Sprite, false, false);
            m.add("Bubba", "unknown_bubbaexplo", Pal::Sprite, false, false);
            m.add("Bubba", "unknown_frog2", Pal::Sprite, false, false);
            m.add("Bubba", "unknown_frog3", Pal::Sprite, false, false);
            m.add("Bubba", "unknown_frog4", Pal::Sprite, false, false);
            m.add("Bubba", "unknown_frog5", Pal::Sprite, false, false);
            m.add("Bubba", "sneeze", Pal::Sprite, false, false);
            m.add("Bubba", "tornado", Pal::Sprite, false, false);
            m.next_set(1, ALL); // set 15
            m.add("Bee", "noise", Pal::Sprite, false, false);

            if is_full {
                m.next_set(3, ALL);
            }

            m.next_set(2, ALL); // set 20 (all)
            m.add("Caterpillar", "dizzy", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Common", "char_airboard", Pal::Sprite, false, false);
            m.add("Common", "char_airboard_turn_1", Pal::Sprite, false, false);
            m.add("Common", "char_airboard_turn_2", Pal::Sprite, false, false);
            m.add("Common", "unknown_base", Pal::Sprite, false, false);
            m.add("Common", "powerup_shield_damage_1", Pal::Sprite, false, false);
            m.add("Common", "powerup_shield_damage_2", Pal::Sprite, false, false);
            m.add("Common", "bomb", Pal::Sprite, false, false);
            m.add("Birdy", "fly_1", Pal::Sprite, false, false);
            m.add("Birdy", "fly_2", Pal::Sprite, false, false);
            m.add("Weapon", "bouncer", Pal::Sprite, false, false);
            m.add("Common", "blub1", Pal::Sprite, false, false);
            m.add("Weapon", "shield_water_bullet", Pal::Sprite, false, false);
            m.add("Weapon", "shield_fire_bullet", Pal::Sprite, false, false);
            m.add("Common", "ambient_fire", Pal::Sprite, false, false);
            m.add("Object", "container_barrel_break", Pal::Sprite, false, false);
            m.add("Common", "powerup_shield_timer", Pal::Sprite, false, false);
            m.add("Pickup", "coin", Pal::Sprite, false, false);
            m.add("Common", "scenery_collapse", Pal::Sprite, false, false);
            m.add("Common", "cup", Pal::Sprite, false, false);
            m.add("Common", "scenery_destruct", Pal::Sprite, false, false);
            m.add("Common", "down", Pal::Sprite, false, false);
            m.add("Common", "downfl2", Pal::Sprite, false, false);
            m.add("Pickup", "food_drink_1", Pal::Sprite, false, false);
            m.add("Pickup", "food_drink_2", Pal::Sprite, false, false);
            m.add("Pickup", "food_drink_3", Pal::Sprite, false, false);
            m.add("Pickup", "food_drink_4", Pal::Sprite, false, false);
            m.add("Pickup", "food_edible_1", Pal::Sprite, false, false);
            m.add("Pickup", "food_edible_2", Pal::Sprite, false, false);
            m.add("Pickup", "food_edible_3", Pal::Sprite, false, false);
            m.add("Pickup", "food_edible_4", Pal::Sprite, false, false);
            m.add("Pickup", "shield_lightning_bullet_1", Pal::Sprite, false, false);
            m.add("Pickup", "shield_lightning_bullet_2", Pal::Sprite, false, false);
            m.add("Pickup", "shield_lightning_bullet_3", Pal::Sprite, false, false);
            m.add("Weapon", "tnt", Pal::Sprite, false, false);
            m.add("Weapon", "wall_poof", Pal::Sprite, false, false);
            m.add("Weapon", "toaster", Pal::Sprite, false, false);
            m.add("Common", "flap", Pal::Sprite, false, false);
            m.add("Common", "swish_9", Pal::Sprite, false, false);
            m.add("Common", "swish_10", Pal::Sprite, false, false);
            m.add("Common", "swish_11", Pal::Sprite, false, false);
            m.add("Common", "swish_12", Pal::Sprite, false, false);
            m.add("Common", "swish_13", Pal::Sprite, false, false);
            m.add("Object", "gem_giant_break", Pal::Sprite, false, false);
            m.add("Object", "powerup_break", Pal::Sprite, false, false);
            m.add("Common", "gunsm1", Pal::Sprite, false, false);
            m.add("Pickup", "1up", Pal::Sprite, false, false);
            m.add("Unknown", "common_head", Pal::Sprite, false, false);
            m.add("Common", "copter_noise", Pal::Sprite, false, false);
            m.add("Common", "hibell", Pal::Sprite, false, false);
            m.add("Common", "holyflut", Pal::Sprite, false, false);
            m.add("UI", "weapon_change", Pal::Sprite, false, false);
            m.add("Common", "ice_break", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_1", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_2", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_3", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_4", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_5", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_6", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_7", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_8", Pal::Sprite, false, false);
            m.add("Object", "shell_noise_9", Pal::Sprite, false, false);
            m.add("Unknown", "common_itemtre", Pal::Sprite, false, false);
            m.add("Common", "char_jump", Pal::Sprite, false, false);
            m.add("Common", "char_jump_alt", Pal::Sprite, false, false);
            m.add("Common", "land1", Pal::Sprite, false, false);
            m.add("Common", "land2", Pal::Sprite, false, false);
            m.add("Common", "land3", Pal::Sprite, false, false);
            m.add("Common", "land4", Pal::Sprite, false, false);
            m.add("Common", "land5", Pal::Sprite, false, false);
            m.add("Common", "char_land", Pal::Sprite, false, false);
            m.add("Common", "loadjazz", Pal::Sprite, false, false);
            m.add("Common", "loadspaz", Pal::Sprite, false, false);
            m.add("Common", "metalhit", Pal::Sprite, false, false);
            m.add("Unimplemented", "powerup_jazz1_style", Pal::Sprite, false, false);
            m.add("Object", "bonus_not_enough_coins", Pal::Sprite, false, false);
            m.add("Pickup", "gem", Pal::Sprite, false, false);
            m.add("Pickup", "ammo", Pal::Sprite, false, false);
            m.add("Common", "pistol1", Pal::Sprite, false, false);
            m.add("Common", "plop_5", Pal::Sprite, false, false);
            m.add("Common", "plop_1", Pal::Sprite, false, false);
            m.add("Common", "plop_2", Pal::Sprite, false, false);
            m.add("Common", "plop_3", Pal::Sprite, false, false);
            m.add("Common", "plop_4", Pal::Sprite, false, false);
            m.add("Common", "plop_6", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_4_spaceship", Pal::Sprite, false, false);
            m.add("Common", "copter_pre", Pal::Sprite, false, false);
            m.add("Common", "char_revup", Pal::Sprite, false, false);
            m.add("Common", "ringgun1", Pal::Sprite, false, false);
            m.add("Common", "ringgun2", Pal::Sprite, false, false);
            m.add("Weapon", "shield_lightning_noise_1", Pal::Sprite, false, false);
            m.add("Weapon", "shield_lightning_noise_2", Pal::Sprite, false, false);
            m.add("Weapon", "shield_lightning_noise_3", Pal::Sprite, false, false);
            m.add("Common", "shldof3", Pal::Sprite, false, false);
            m.add("Common", "slip", Pal::Sprite, false, false);
            m.add("Common", "splat_1", Pal::Sprite, false, false);
            m.add("Common", "splat_2", Pal::Sprite, false, false);
            m.add("Common", "splat_3", Pal::Sprite, false, false);
            m.add("Common", "splat_4", Pal::Sprite, false, false);
            m.add("Common", "splat_5", Pal::Sprite, false, false);
            m.add("Common", "splat_6", Pal::Sprite, false, false);
            m.add("Spring", "spring_2", Pal::Sprite, false, false);
            m.add("Common", "steam_low", Pal::Sprite, false, false);
            m.add("Common", "step", Pal::Sprite, false, false);
            m.add("Common", "stretch", Pal::Sprite, false, false);
            m.add("Common", "swish_1", Pal::Sprite, false, false);
            m.add("Common", "swish_2", Pal::Sprite, false, false);
            m.add("Common", "swish_3", Pal::Sprite, false, false);
            m.add("Common", "swish_4", Pal::Sprite, false, false);
            m.add("Common", "swish_5", Pal::Sprite, false, false);
            m.add("Common", "swish_6", Pal::Sprite, false, false);
            m.add("Common", "swish_7", Pal::Sprite, false, false);
            m.add("Common", "swish_8", Pal::Sprite, false, false);
            m.add("Common", "warp_in", Pal::Sprite, false, false);
            m.add("Common", "warp_out", Pal::Sprite, false, false);
            m.add("Common", "char_double_jump", Pal::Sprite, false, false);
            m.add("Common", "water_splash", Pal::Sprite, false, false);
            m.add("Object", "container_crate_break", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL);
                m.add("Demon", "attack", Pal::Sprite, false, false);
                m.next_set(3, ALL);
                m.add("Devan", "spit_fireball", Pal::Sprite, false, false);
                m.add("Devan", "flap", Pal::Sprite, false, false);
                m.add("Devan", "unknown_frog4", Pal::Sprite, false, false);
                m.add("Devan", "jump_up", Pal::Sprite, false, false);
                m.add("Devan", "laugh", Pal::Sprite, false, false);
                m.add("Devan", "shoot", Pal::Sprite, false, false);
                m.add("Devan", "transform_demon_stretch_2", Pal::Sprite, false, false);
                m.add("Devan", "transform_demon_stretch_4", Pal::Sprite, false, false);
                m.add("Devan", "transform_demon_stretch_1", Pal::Sprite, false, false);
                m.add("Devan", "transform_demon_stretch_3", Pal::Sprite, false, false);
                m.add("Devan", "unknown_vanish", Pal::Sprite, false, false);
                m.add("Devan", "unknown_whistledescending2", Pal::Sprite, false, false);
                m.add("Devan", "transform_demon_wings", Pal::Sprite, false, false);
                m.next_set(2, ALL);
                m.add("Doggy", "attack", Pal::Sprite, false, false);
                m.add("Doggy", "noise", Pal::Sprite, false, false);
                m.add("Doggy", "woof_1", Pal::Sprite, false, false);
                m.add("Doggy", "woof_2", Pal::Sprite, false, false);
                m.add("Doggy", "woof_3", Pal::Sprite, false, false);
            } else {
                m.next_set(2, ALL);
            }

            m.next_set(2, ALL); // set 31 (all)
            m.add("Dragonfly", "noise", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL);
                m.add("Cinematics", "ending_eva_thankyou", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Jazz", "level_complete", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC);
            m.add_v(TSF | CC, "Lori", "level_complete", Pal::Sprite, false, false);
            m.next_set(1, ALL);
            m.add("Spaz", "level_complete", Pal::Sprite, false, false);

            m.next_set(1, ALL);
            //m.Add("Cinematics"_s, "logo_epic_1"_s);
            //m.Add("Cinematics"_s, "logo_epic_2"_s);
            m.discard(2, ALL);

            m.next_set(1, ALL);
            m.add("Eva", "Kiss1", Pal::Sprite, false, false);
            m.add("Eva", "Kiss2", Pal::Sprite, false, false);
            m.add("Eva", "Kiss3", Pal::Sprite, false, false);
            m.add("Eva", "Kiss4", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL); // set 40 (1.24) / set 39 (1.23)
                m.add("Unknown", "unknown_fan", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("FatChick", "attack_1", Pal::Sprite, false, false);
                m.add("FatChick", "attack_2", Pal::Sprite, false, false);
                m.add("FatChick", "attack_3", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Fencer", "attack", Pal::Sprite, false, false);
                m.next_set(1, ALL);
            }

            m.next_set(4, ALL);
            m.add("Frog", "noise_1", Pal::Sprite, false, false);
            m.add("Frog", "noise_2", Pal::Sprite, false, false);
            m.add("Frog", "noise_3", Pal::Sprite, false, false);
            m.add("Frog", "noise_4", Pal::Sprite, false, false);
            m.add("Frog", "noise_5", Pal::Sprite, false, false);
            m.add("Frog", "noise_6", Pal::Sprite, false, false);
            m.add("Frog", "transform", Pal::Sprite, false, false);
            m.add("Frog", "tongue", Pal::Sprite, false, false);

            if is_full {
                m.next_set(3, ALL); // set 50 (1.24) / set 49 (1.23)
                m.add("Unimplemented", "boxing_glove_hit", Pal::Sprite, false, false);
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("MadderHatter", "cup", Pal::Sprite, false, false);
            m.add("MadderHatter", "hat", Pal::Sprite, false, false);
            m.add("MadderHatter", "spit", Pal::Sprite, false, false);
            m.add("MadderHatter", "splash_1", Pal::Sprite, false, false);
            m.add("MadderHatter", "splash_2", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Cinematics", "opening_blow", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_boom_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_boom_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_brake", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_end_shoot", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_rope_grab", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_sweep_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_sweep_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_sweep_3", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_gun_noise_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_gun_noise_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_gun_noise_3", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_helicopter", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_hit_spaz", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_hit_turtle", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_vo_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_gun_blow", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_insect", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_trolley_push", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_land", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_turtle_growl", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_turtle_grunt", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_rock", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_rope_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_rope_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_run", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_shot", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_shot_grn", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_slide", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_end_sfx", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_swish_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_swish_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_swish_3", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_swish_4", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_turtle_ugh", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_up_1", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_up_2", Pal::Sprite, false, false);
            m.add("Cinematics", "opening_wind", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
            }

            m.next_set(2, ALL);
            m.add("Jazz", "ledge", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_1", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_2", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_3", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_4", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_3", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_5", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_6", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_7", Pal::Sprite, false, false);
            m.add("Jazz", "hurt_8", Pal::Sprite, false, false);
            m.add("Jazz", "carrot", Pal::Sprite, false, false);
            m.add("Jazz", "idle_flavor_4", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("LabRat", "attack", Pal::Sprite, false, false);
            m.add("LabRat", "noise_1", Pal::Sprite, false, false);
            m.add("LabRat", "noise_2", Pal::Sprite, false, false);
            m.add("LabRat", "noise_3", Pal::Sprite, false, false);
            m.add("LabRat", "noise_4", Pal::Sprite, false, false);
            m.add("LabRat", "noise_5", Pal::Sprite, false, false);
            m.next_set(1, ALL); // set 60 (1.24) / set 59 (1.23)
            m.add("Lizard", "noise_1", Pal::Sprite, false, false);
            m.add("Lizard", "noise_2", Pal::Sprite, false, false);
            m.add("Lizard", "noise_3", Pal::Sprite, false, false);
            m.add("Lizard", "noise_4", Pal::Sprite, false, false);

            m.next_set(3, TSF | CC);
            m.add_v(TSF | CC, "Lori", "die", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_3", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_4", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_5", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_6", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_7", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "hurt_8", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "unknown_mic1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "unknown_mic2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "sidekick", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "fall", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_3", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "jump_4", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "unused_touch", Pal::Sprite, false, false);
            m.add_v(TSF | CC, "Lori", "yahoo", Pal::Sprite, false, false);

            m.next_set(3, ALL);
            m.add("UI", "select_1", Pal::Sprite, false, false);
            m.add("UI", "select_2", Pal::Sprite, false, false);
            m.add("UI", "select_3", Pal::Sprite, false, false);
            m.add("UI", "select_4", Pal::Sprite, false, false);
            m.add("UI", "select_5", Pal::Sprite, false, false);
            m.add("UI", "select_6", Pal::Sprite, false, false);
            m.add("UI", "select_7", Pal::Sprite, false, false);
            m.add("UI", "type_char", Pal::Sprite, false, false);
            m.add("UI", "type_enter", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Monkey", "banana_splat", Pal::Sprite, false, false);
                m.add("Monkey", "banana_throw", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Moth", "flap", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            //m.Add("Cinematics"_s, "orangegames_1_boom_l"_s);
            //m.Add("Cinematics"_s, "orangegames_1_boom_r"_s);
            //m.Add("Cinematics"_s, "orangegames_7_bubble_l"_s);
            //m.Add("Cinematics"_s, "orangegames_7_bubble_r"_s);
            //m.Add("Cinematics"_s, "orangegames_2_glass_1_l"_s);
            //m.Add("Cinematics"_s, "orangegames_2_glass_1_r"_s);
            //m.Add("Cinematics"_s, "orangegames_5_glass_2_l"_s);
            //m.Add("Cinematics"_s, "orangegames_5_glass_2_r"_s);
            //m.Add("Cinematics"_s, "orangegames_6_merge"_s);
            //m.Add("Cinematics"_s, "orangegames_3_sweep_1_l"_s);
            //m.Add("Cinematics"_s, "orangegames_3_sweep_1_r"_s);
            //m.Add("Cinematics"_s, "orangegames_4_sweep_2_l"_s);
            //m.Add("Cinematics"_s, "orangegames_4_sweep_2_r"_s);
            //m.Add("Cinematics"_s, "orangegames_5_sweep_3_l"_s);
            //m.Add("Cinematics"_s, "orangegames_5_sweep_3_r"_s);
            m.discard(15, ALL);
            m.next_set(1, ALL); // set 70 (1.24) / set 66 (1.23)
            //m.Add("Cinematics"_s, "project2_unused_crunch"_s);
            //m.Add("Cinematics"_s, "project2_10_fart"_s);
            //m.Add("Cinematics"_s, "project2_unused_foew1"_s);
            //m.Add("Cinematics"_s, "project2_unused_foew4"_s);
            //m.Add("Cinematics"_s, "project2_unused_foew5"_s);
            //m.Add("Cinematics"_s, "project2_unused_frog1"_s);
            //m.Add("Cinematics"_s, "project2_unused_frog2"_s);
            //m.Add("Cinematics"_s, "project2_unused_frog3"_s);
            //m.Add("Cinematics"_s, "project2_unused_frog4"_s);
            //m.Add("Cinematics"_s, "project2_unused_frog5"_s);
            //m.Add("Cinematics"_s, "project2_unused_kiss4"_s);
            //m.Add("Cinematics"_s, "project2_unused_open"_s);
            //m.Add("Cinematics"_s, "project2_unused_pinch1"_s);
            //m.Add("Cinematics"_s, "project2_unused_pinch2"_s);
            //m.Add("Cinematics"_s, "project2_3_plop_1"_s);
            //m.Add("Cinematics"_s, "project2_4_plop_2"_s);
            //m.Add("Cinematics"_s, "project2_5_plop_3"_s);
            //m.Add("Cinematics"_s, "project2_6_plop_4"_s);
            //m.Add("Cinematics"_s, "project2_7_plop_5"_s);
            //m.Add("Cinematics"_s, "project2_9_spit"_s);
            //m.Add("Cinematics"_s, "project2_unused_splout"_s);
            //m.Add("Cinematics"_s, "project2_2_splat"_s);
            //m.Add("Cinematics"_s, "project2_1_8_throw"_s);
            //m.Add("Cinematics"_s, "project2_unused_tong"_s);
            m.discard(24, ALL);
            m.next_set(1, ALL);
            m.add("Object", "checkpoint_open", Pal::Sprite, false, false);
            m.add("Object", "copter", Pal::Sprite, false, false);
            m.add("Unknown", "unknown_pickup_stretch1a", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Pinball", "bumper_hit", Pal::Sprite, false, false);
                m.add("Pinball", "paddle_hit_1", Pal::Sprite, false, false);
                m.add("Pinball", "paddle_hit_2", Pal::Sprite, false, false);
                m.add("Pinball", "paddle_hit_3", Pal::Sprite, false, false);
                m.add("Pinball", "paddle_hit_4", Pal::Sprite, false, false);
                m.next_set(3, ALL);
                m.add("Queen", "spring", Pal::Sprite, false, false);
                m.add("Queen", "scream", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Rapier", "die", Pal::Sprite, false, false);
                m.add("Rapier", "noise_1", Pal::Sprite, false, false);
                m.add("Rapier", "noise_2", Pal::Sprite, false, false);
                m.add("Rapier", "noise_3", Pal::Sprite, false, false);
                m.add("Rapier", "clunk", Pal::Sprite, false, false);
                m.next_set(2, ALL);
                m.add("Robot", "unknown_big1", Pal::Sprite, false, false);
                m.add("Robot", "unknown_big2", Pal::Sprite, false, false);
                m.add("Robot", "unknown_can1", Pal::Sprite, false, false);
                m.add("Robot", "unknown_can2", Pal::Sprite, false, false);
                m.add("Robot", "attack_start", Pal::Sprite, false, false);
                m.add("Robot", "attack_end", Pal::Sprite, false, false);
                m.add("Robot", "attack", Pal::Sprite, false, false);
                m.add("Robot", "unknown_hydropuf", Pal::Sprite, false, false);
                m.add("Robot", "unknown_idle1", Pal::Sprite, false, false);
                m.add("Robot", "unknown_idle2", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan1", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan10", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan2", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan3", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan4", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan5", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan6", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan7", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan8", Pal::Sprite, false, false);
                m.add("Robot", "unknown_jmpcan9", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_1", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_2", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_3", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_4", Pal::Sprite, false, false);
                m.add("Robot", "shrapnel_5", Pal::Sprite, false, false);
                m.add("Robot", "attack_start_shutter", Pal::Sprite, false, false);
                m.add("Robot", "unknown_out", Pal::Sprite, false, false);
                m.add("Robot", "unknown_poep", Pal::Sprite, false, false);
                m.add("Robot", "unknown_pole", Pal::Sprite, false, false);
                m.add("Robot", "unknown_shoot", Pal::Sprite, false, false);
                m.add("Robot", "walk_1", Pal::Sprite, false, false);
                m.add("Robot", "walk_2", Pal::Sprite, false, false);
                m.add("Robot", "walk_3", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Object", "rolling_rock", Pal::Sprite, false, false);
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL); // set 81 (1.24) / set 77 (1.23)

            if is_full {
                //m.Add(JJ2Version::BaseGame | JJ2Version::HH, "Unknown"_s, "sugar_rush_heartbeat"_s);
                m.discard(1, BASE | HH);
            }

            m.add("Common", "sugar_rush", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Common", "science_noise", Pal::Sprite, false, false);
                m.next_set(1, ALL);
                m.add("Skeleton", "bone_1", Pal::Sprite, false, false);
                m.add("Skeleton", "bone_2", Pal::Sprite, false, false);
                m.add("Skeleton", "bone_3", Pal::Sprite, false, false);
                m.add("Skeleton", "bone_4", Pal::Sprite, false, false);
                m.add("Skeleton", "bone_5", Pal::Sprite, false, false);
                m.add("Skeleton", "bone_6", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Pole", "fall_start", Pal::Sprite, false, false);
            m.add("Pole", "fall_end", Pal::Sprite, false, false);
            //m.Add("Pole"_s, "fall_3"_s);
            m.discard(1, ALL);

            if is_full {
                m.next_set(2, ALL);
                m.add("Bolly", "missile_1", Pal::Sprite, false, false);
                m.add("Bolly", "missile_2", Pal::Sprite, false, false);
                m.add("Bolly", "missile_3", Pal::Sprite, false, false);
                m.add("Bolly", "noise", Pal::Sprite, false, false);
                m.add("Bolly", "lock_on", Pal::Sprite, false, false);
                m.next_set(3, ALL);
            }

            m.next_set(3, ALL); // set 92 (1.24) / set 88 (1.23)
            m.add("Spaz", "hurt_1", Pal::Sprite, false, false);
            m.add("Spaz", "hurt_2", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3_bird_land", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_4", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3_bird", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_3_eat", Pal::Sprite, false, false);
            m.add("Spaz", "jump_1", Pal::Sprite, false, false);
            m.add("Spaz", "jump_2", Pal::Sprite, false, false);
            m.add("Spaz", "idle_flavor_2", Pal::Sprite, false, false);
            m.add("Spaz", "hihi", Pal::Sprite, false, false);
            m.add("Spaz", "spring_1", Pal::Sprite, false, false);
            m.add("Spaz", "double_jump", Pal::Sprite, false, false);
            m.add("Spaz", "sidekick_1", Pal::Sprite, false, false);
            m.add("Spaz", "sidekick_2", Pal::Sprite, false, false);
            m.add("Spaz", "spring_2", Pal::Sprite, false, false);
            m.add("Spaz", "oooh", Pal::Sprite, false, false);
            m.add("Spaz", "ledge", Pal::Sprite, false, false);
            m.add("Spaz", "jump_3", Pal::Sprite, false, false);
            m.add("Spaz", "jump_4", Pal::Sprite, false, false);

            if is_full {
                m.next_set(3, ALL);
            }

            m.next_set(1, ALL);
            m.add("Spring", "spring_ver_down", Pal::Sprite, false, false);
            m.add("Spring", "spring", Pal::Sprite, false, false);
            m.next_set(1, ALL);
            m.add("Common", "steam_note", Pal::Sprite, false, false);

            if is_full {
                m.next_set(1, ALL);
                m.add("Unimplemented", "dizzy", Pal::Sprite, false, false);
            }

            m.next_set(1, ALL);
            m.add("Sucker", "deflate", Pal::Sprite, false, false);
            m.add("Sucker", "pinch_1", Pal::Sprite, false, false);
            m.add("Sucker", "pinch_2", Pal::Sprite, false, false);
            m.add("Sucker", "pinch_3", Pal::Sprite, false, false);
            m.add("Sucker", "plop_1", Pal::Sprite, false, false);
            m.add("Sucker", "plop_2", Pal::Sprite, false, false);
            m.add("Sucker", "plop_3", Pal::Sprite, false, false);
            m.add("Sucker", "plop_4", Pal::Sprite, false, false);
            m.add("Sucker", "up", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL); // set 101 (1.24) / set 97 (1.23)
                m.add("TurtleBoss", "attack_start", Pal::Sprite, false, false);
                m.add("TurtleBoss", "attack_end", Pal::Sprite, false, false);
                m.add("TurtleBoss", "mace", Pal::Sprite, false, false);
                m.next_set(1, ALL);
            }

            m.next_set(1, ALL);
            m.add("Turtle", "attack_bite", Pal::Sprite, false, false);
            m.add("Turtle", "turn_start", Pal::Sprite, false, false);
            m.add("Turtle", "shell_collide", Pal::Sprite, false, false);
            m.add("Turtle", "idle_1", Pal::Sprite, false, false);
            m.add("Turtle", "idle_2", Pal::Sprite, false, false);
            m.add("Turtle", "attack_neck", Pal::Sprite, false, false);
            m.add("Turtle", "noise_1", Pal::Sprite, false, false);
            m.add("Turtle", "noise_2", Pal::Sprite, false, false);
            m.add("Turtle", "noise_3", Pal::Sprite, false, false);
            m.add("Turtle", "noise_4", Pal::Sprite, false, false);
            m.add("Turtle", "turn_end", Pal::Sprite, false, false);

            if is_full {
                m.next_set(2, ALL);
                m.add("Uterus", "closed_start", Pal::Sprite, false, false);
                m.add("Uterus", "closed_end", Pal::Sprite, false, false);
                m.add("Crab", "noise_1", Pal::Sprite, false, false);
                m.add("Crab", "noise_2", Pal::Sprite, false, false);
                m.add("Crab", "noise_3", Pal::Sprite, false, false);
                m.add("Crab", "noise_4", Pal::Sprite, false, false);
                m.add("Crab", "noise_5", Pal::Sprite, false, false);
                m.add("Crab", "noise_6", Pal::Sprite, false, false);
                m.add("Crab", "noise_7", Pal::Sprite, false, false);
                m.add("Crab", "noise_8", Pal::Sprite, false, false);
                m.add("Uterus", "scream", Pal::Sprite, false, false);
                m.add("Crab", "step_1", Pal::Sprite, false, false);
                m.add("Crab", "step_2", Pal::Sprite, false, false);
                m.next_set(4, ALL);
            }

            m.next_set(2, ALL); // set 111 (1.24) / set 107 (1.23)
            m.add("Common", "wind", Pal::Sprite, false, false);
            m.next_set(1, ALL);
            m.add("Witch", "laugh", Pal::Sprite, false, false);
            m.add("Witch", "magic", Pal::Sprite, false, false);

            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_appear_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_snap", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_throw_fireball", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_fire_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_scary", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_thunder", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Bilsy", "xmas_appear_1", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_noise_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_noise_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_noise_3", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Lizard", "xmas_noise_4", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_attack_bite", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_turn_start", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_shell_collide", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_idle_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_idle_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_attack_neck", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_noise_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_noise_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_noise_3", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_noise_4", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Turtle", "xmas_turn_end", Pal::Sprite, false, false);
            m.next_set(1, TSF | CC | HH);
            m.add_v(TSF | CC | HH, "Doggy", "xmas_attack", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Doggy", "xmas_noise", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Doggy", "xmas_woof_1", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Doggy", "xmas_woof_2", Pal::Sprite, false, false);
            m.add_v(TSF | CC | HH, "Doggy", "xmas_woof_3", Pal::Sprite, false, false);
        }

        m
    }

    
