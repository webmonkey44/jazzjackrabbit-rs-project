//! `EventConverter`: an original event (`JJ2Event` and its packed parameter integer) as the game's own
//! [`EventType`] and 16 parameter bytes.

use super::jj2_event as j;
use crate::event_type::EventType as E;

/// `ConversionResult`
pub type Converted = (E, [u8; 16]);

/// `JJ2ParamBool` / `JJ2ParamUInt` / `JJ2ParamInt`
pub const BOOL: u8 = 1;
pub const UINT: u8 = 2;
pub const INT: u8 = 3;

/// What a conversion may read from and record in the level
pub struct Ctx<'a> {
    /// `Tileset` as read (not lowercased yet)
    pub tileset: &'a [u8],
    /// `LevelName`: the file name, lowercase
    pub level_name: &'a str,
    pub lighting_start: u8,
    /// `JJ2Version::TSF` (or later), not `BaseGame`
    pub tsf: bool,
    /// `AddLevelTokenTextID()`
    pub token_text_ids: &'a mut Vec<u8>,
}

/// `ConvertParamInt()`
pub fn param_int(mut v: u32, defs: &[(u8, u8)]) -> [u8; 16] {
    let mut p = [0u8; 16];
    let mut i = 0usize;
    let put16 = |p: &mut [u8; 16], i: &mut usize, x: u16| {
        if *i + 1 < 16 {
            p[*i..*i + 2].copy_from_slice(&x.to_le_bytes());
        }
        *i += 2;
    };
    for &(kind, bits) in defs {
        if bits == 0 {
            continue;
        }
        match kind {
            BOOL => {
                if i < 16 {
                    p[i] = (v & 1) as u8;
                }
                i += 1;
                v >>= 1;
            }
            UINT | INT => {
                let mut value = v & ((1u32 << bits) - 1);
                if kind == INT {
                    let hb = 1u32 << (bits - 1);
                    if value >= hb {
                        value = (-(hb as i32) + (value as i32 - hb as i32)) as u32;
                    }
                }
                if bits > 8 {
                    put16(&mut p, &mut i, value as u16);
                } else {
                    if i < 16 {
                        p[i] = value as u8;
                    }
                    i += 1;
                }
                v >>= bits;
            }
            _ => {}
        }
    }
    p
}

fn r(ev: E, params: &[u8]) -> Converted {
    let mut p = [0u8; 16];
    p[..params.len()].copy_from_slice(params);
    (ev, p)
}

fn lo(v: u16) -> u8 {
    (v & 0xFF) as u8
}
fn hi(v: u16) -> u8 {
    (v >> 8) as u8
}

const FOOD: [u8; 36] = [
    j::FOOD_APPLE,
    j::FOOD_BANANA,
    j::FOOD_CHERRY,
    j::FOOD_ORANGE,
    j::FOOD_PEAR,
    j::FOOD_PRETZEL,
    j::FOOD_STRAWBERRY,
    j::FOOD_LEMON,
    j::FOOD_LIME,
    j::FOOD_THING,
    j::FOOD_WATERMELON,
    j::FOOD_PEACH,
    j::FOOD_GRAPES,
    j::FOOD_LETTUCE,
    j::FOOD_EGGPLANT,
    j::FOOD_CUCUMBER,
    j::FOOD_PEPSI,
    j::FOOD_COKE,
    j::FOOD_MILK,
    j::FOOD_PIE,
    j::FOOD_CAKE,
    j::FOOD_DONUT,
    j::FOOD_CUPCAKE,
    j::FOOD_CHIPS,
    j::FOOD_CANDY,
    j::FOOD_CHOCOLATE,
    j::FOOD_ICE_CREAM,
    j::FOOD_BURGER,
    j::FOOD_PIZZA,
    j::FOOD_FRIES,
    j::FOOD_CHICKEN_LEG,
    j::FOOD_SANDWICH,
    j::FOOD_TACO,
    j::FOOD_HOT_DOG,
    j::FOOD_HAM,
    j::FOOD_CHEESE,
];

// `WeaponType`
const BLASTER: u8 = 0;
const BOUNCER: u8 = 1;
const FREEZER: u8 = 2;
const SEEKER: u8 = 3;
const RF: u8 = 4;
const TOASTER: u8 = 5;
const TNT: u8 = 6;
const PEPPER: u8 = 7;
const ELECTRO: u8 = 8;

fn spring(ty: u8, horizontal: bool, frozen: bool, v: u32) -> Converted {
    let p = param_int(v, &[(BOOL, 1), (BOOL, 1), (BOOL, 1), (UINT, 4), (BOOL, 1)]);
    let orientation = if horizontal {
        if p[4] != 0 {
            5
        } else {
            4
        }
    } else if p[0] != 0 {
        2
    } else {
        0
    };
    let mut flags = 0u8;
    if orientation == 0 {
        flags |= 0x01;
    }
    if frozen {
        flags |= 0x02;
    }
    if p[1] != 0 {
        flags |= 0x04;
    }
    if p[2] != 0 {
        flags |= 0x08;
    }
    r(E::SPRING, &[ty, orientation, flags, p[3]])
}

fn platform(ty: u8, v: u32) -> Converted {
    let p = param_int(v, &[(UINT, 2), (INT, 6), (UINT, 4), (BOOL, 1)]);
    r(E::MOVING_PLATFORM, &[ty, p[0], p[1], p[2], p[3]])
}

fn pole(theme: u8, v: u32) -> Converted {
    let p = param_int(v, &[(UINT, 5), (INT, 6)]);
    let x = (p[1] as i8 as i32 + 16 - 2) as u16;
    let y = ((if p[0] == 0 { 24 } else { p[0] as i32 }) - 2) as u16;
    r(E::POLE, &[theme, lo(x), hi(x), lo(y), hi(y)])
}

fn boss(ev: E, custom: u8, v: u32) -> Converted {
    let p = param_int(v, &[(UINT, 4)]);
    r(ev, &[custom, p[0]])
}

fn light_radii(size: u8, def: u16, mul: u16, far: f32) -> (u16, u16) {
    let near = if size == 0 { def } else { size as u16 * mul };
    (near, (near as f32 * far) as u16)
}

/// The events `RebuildPresetOverrides()` skips: their conversion needs the level being imported
pub fn needs_level(ev: u8) -> bool {
    matches!(ev, j::SAVE_POINT | j::SCENERY_DESTRUCT | j::AREA_EOL | j::AREA_EOL_WARP | j::AREA_SECRET_WARP | j::LIGHT_RESET | j::POWERUP_SWAP)
}

/// `TryConvert()`
pub fn convert(ctx: &mut Ctx, ev: u8, v: u32) -> Converted {
    let none = (E::EMPTY, [0u8; 16]);
    if let Some(i) = FOOD.iter().position(|&f| f == ev) {
        return r(E::FOOD, &[i as u8 + 1]);
    }
    match ev {
        j::EMPTY => none,

        j::JAZZ_LEVEL_START => r(E::LEVEL_START, &[0x01]),
        j::SPAZ_LEVEL_START => r(E::LEVEL_START, &[0x02]),
        j::LORI_LEVEL_START => r(E::LEVEL_START, &[0x04]),
        j::MP_LEVEL_START => (E::LEVEL_START_MULTIPLAYER, param_int(v, &[(UINT, 2)])),
        j::SAVE_POINT => {
            let xmas = ctx.tileset.windows(4).any(|w| w == b"xmas");
            r(E::CHECKPOINT, &[xmas as u8])
        }

        j::SCENERY_DESTRUCT => {
            let p = param_int(v, &[(UINT, 10), (UINT, 5), (UINT, 4)]);
            if p[2] > 0 {
                r(E::SCENERY_DESTRUCT_SPEED, &[p[2].wrapping_add(4)])
            } else {
                let mask: u16 = if p[3] == 0 {
                    u16::MAX & !(1 << FREEZER)
                } else {
                    let mut m = 1u16 << (p[3] - 1);
                    if p[3] == 9 && ctx.level_name == "xmas3" {
                        m |= 1 << TNT;
                    }
                    m
                };
                r(E::SCENERY_DESTRUCT, &[lo(mask), hi(mask)])
            }
        }
        j::SCENERY_DESTR_BOMB => r(E::SCENERY_DESTRUCT, &[1 << TNT, 0]),
        j::SCENERY_BUTTSTOMP => r(E::SCENERY_DESTRUCT_BUTTSTOMP, &[]),
        j::SCENERY_COLLAPSE => {
            let p = param_int(v, &[(UINT, 10), (UINT, 5)]);
            let wait = u16::from_le_bytes([p[0], p[1]]).wrapping_mul(25);
            r(E::SCENERY_COLLAPSE, &[lo(wait), hi(wait), p[1]])
        }

        j::MODIFIER_HOOK => r(E::MODIFIER_HOOK, &[]),
        j::MODIFIER_ONE_WAY => r(E::MODIFIER_ONE_WAY, &[]),
        j::MODIFIER_VINE => r(E::MODIFIER_VINE, &[]),
        j::MODIFIER_HURT => {
            let p = param_int(v, &[(BOOL, 1), (BOOL, 1), (BOOL, 1), (BOOL, 1)]);
            let mut dir = 0u8;
            for (k, bit) in [0x01, 0x02, 0x04, 0x08].into_iter().enumerate() {
                if p[k] != 0 {
                    dir |= bit;
                }
            }
            if dir == 0 {
                dir = 0x01;
            }
            r(E::MODIFIER_HURT, &[dir])
        }
        j::MODIFIER_RICOCHET => r(E::MODIFIER_RICOCHET, &[]),
        j::MODIFIER_H_POLE => r(E::MODIFIER_H_POLE, &[]),
        j::MODIFIER_V_POLE => r(E::MODIFIER_V_POLE, &[]),
        j::MODIFIER_TUBE => {
            let p = param_int(v, &[(INT, 7), (INT, 7), (UINT, 1), (BOOL, 1), (BOOL, 1), (UINT, 3)]);
            r(E::MODIFIER_TUBE, &[p[0], p[1], p[5], p[2], p[3], p[4]])
        }
        j::MODIFIER_SLIDE => {
            let p = param_int(v, &[(UINT, 2)]);
            r(E::MODIFIER_SLIDE, &[p[0]])
        }
        j::MODIFIER_BELT_LEFT => {
            let (l, rr) = if v == 0 {
                (2, 0)
            } else if v > 127 {
                (0, 256u32.wrapping_sub(v) as u8)
            } else {
                (v as u8, 0)
            };
            r(E::AREA_H_FORCE, &[l, rr])
        }
        j::MODIFIER_BELT_RIGHT => {
            let (l, rr) = if v == 0 {
                (0, 2)
            } else if v > 127 {
                (256u32.wrapping_sub(v) as u8, 0)
            } else {
                (0, v as u8)
            };
            r(E::AREA_H_FORCE, &[l, rr])
        }
        j::MODIFIER_ACC_BELT_LEFT => r(E::AREA_H_FORCE, &[0, 0, if v == 0 { 4 } else { v as u8 }]),
        j::MODIFIER_ACC_BELT_RIGHT => r(E::AREA_H_FORCE, &[0, 0, 0, if v == 0 { 4 } else { v as u8 }]),
        j::MODIFIER_WIND_LEFT => {
            let (l, rr) = if v > 127 { (256u32.wrapping_sub(v) as u8, 0) } else { (0, v as u8) };
            r(E::AREA_H_FORCE, &[0, 0, 0, 0, l, rr])
        }
        j::MODIFIER_WIND_RIGHT => r(E::AREA_H_FORCE, &[0, 0, 0, 0, 0, v as u8]),
        j::MODIFIER_SET_WATER => {
            let p = param_int(v, &[(UINT, 8), (BOOL, 1), (UINT, 2)]);
            let level = p[0] as u16 * 32;
            r(E::MODIFIER_SET_WATER, &[lo(level), hi(level), p[1], p[2]])
        }
        j::AREA_LIMIT_X_SCROLL => {
            let p = param_int(v, &[(UINT, 10), (UINT, 10)]);
            r(E::MODIFIER_LIMIT_CAMERA_VIEW, &[p[0], p[1], p[2], p[3]])
        }

        j::AREA_STOP_ENEMY => r(E::AREA_STOP_ENEMY, &[]),
        j::AREA_FLOAT_UP => r(E::AREA_FLOAT_UP, &[]),
        j::AREA_ACTIVATE_BOSS => {
            let p = param_int(v, &[(UINT, 1)]);
            r(E::AREA_ACTIVATE_BOSS, &[b'b', b'o', b's', b's', b'1'.wrapping_add(p[0]), b'.', b'j', b'2', b'b', 0])
        }
        j::AREA_EOL => {
            let p = param_int(v, &[(BOOL, 1), (BOOL, 1), (UINT, 4), (UINT, 4)]);
            if p[2] != 0 {
                ctx.token_text_ids.push(p[2]);
            }
            r(E::AREA_END_OF_LEVEL, &[if p[0] == 1 { 4 } else { 1 }, p[1], p[2], p[3]])
        }
        j::AREA_EOL_WARP => {
            let p = param_int(v, &[(BOOL, 1), (BOOL, 1), (UINT, 4), (UINT, 4)]);
            if p[2] != 0 {
                ctx.token_text_ids.push(p[2]);
            }
            r(E::AREA_END_OF_LEVEL, &[2, p[1], p[2], p[3]])
        }
        j::AREA_SECRET_WARP => {
            let p = param_int(v, &[(UINT, 10), (UINT, 4), (UINT, 4)]);
            // As in the original: tested on the coins' high byte, recorded from the text ID's place
            if p[1] != 0 {
                ctx.token_text_ids.push(p[2]);
            }
            r(E::AREA_END_OF_LEVEL, &[3, 0, p[2], p[3], p[0], p[1]])
        }
        j::EOL_SIGN => {
            let p = param_int(v, &[(BOOL, 1)]);
            r(E::SIGN_EOL, &[if p[0] == 1 { 4 } else { 1 }])
        }
        j::BONUS_SIGN => r(E::AREA_END_OF_LEVEL, &[3, 0, 0, 0, 0]),
        j::AREA_TEXT => {
            let p = param_int(v, &[(UINT, 8), (BOOL, 1), (BOOL, 1), (UINT, 8)]);
            if p[0] >= 100 && p[2] == 0 {
                r(E::RACE_CHECKPOINT, &[p[0], p[3]])
            } else if p[2] != 0 {
                r(E::AREA_CALLBACK, &[p[0], p[3], p[1]])
            } else {
                r(E::AREA_TEXT, &[p[0], p[3], p[1]])
            }
        }
        j::AREA_FLY_OFF => r(E::AREA_FLY_OFF, &[]),
        j::AREA_REVERT_MORPH => r(E::AREA_REVERT_MORPH, &[]),
        j::AREA_MORPH_FROG => r(E::AREA_MORPH_TO_FROG, &[]),
        j::AREA_NO_FIRE => {
            let p = param_int(v, &[(UINT, 2), (UINT, 2)]);
            if p[1] != 0 || p[0] == 3 {
                none
            } else {
                r(E::AREA_NO_FIRE, &[p[0]])
            }
        }
        j::WATER_BLOCK => (E::AREA_WATER_BLOCK, param_int(v, &[(INT, 8)])),
        j::SNOW => {
            let p = param_int(v, &[(UINT, 2), (BOOL, 1), (BOOL, 1), (UINT, 2)]);
            let mut weather = if p[2] == 0 { p[3] + 1 } else { 0 };
            if weather != 0 && p[1] != 0 {
                weather |= 0x80;
            }
            let intensity = if weather != 0 { ((p[0] as i32 + 1) * 5 / 3) as u8 } else { 0 };
            r(E::AREA_WEATHER, &[weather, intensity])
        }
        j::AMBIENT_SOUND => (E::AREA_AMBIENT_SOUND, param_int(v, &[(UINT, 8), (UINT, 8), (BOOL, 1), (BOOL, 1)])),
        j::SCENERY_BUBBLER => {
            let p = param_int(v, &[(UINT, 4)]);
            r(E::AREA_AMBIENT_BUBBLES, &[((p[0] as i32 + 1) * 5 / 3) as u8])
        }

        j::TRIGGER_CRATE => {
            let p = param_int(v, &[(UINT, 5), (BOOL, 1), (BOOL, 1)]);
            r(E::TRIGGER_CRATE, &[p[0], (p[1] == 0) as u8, p[2]])
        }
        j::TRIGGER_AREA => (E::TRIGGER_AREA, param_int(v, &[(UINT, 5)])),
        j::TRIGGER_ZONE => (E::TRIGGER_ZONE, param_int(v, &[(UINT, 5), (BOOL, 1), (BOOL, 1)])),

        j::WARP_ORIGIN => {
            let p = param_int(v, &[(UINT, 8), (UINT, 8), (BOOL, 1), (BOOL, 1), (BOOL, 1)]);
            if p[1] > 0 || p[3] != 0 {
                r(E::WARP_COIN_BONUS, &[p[0], p[4], p[2], p[1], p[3]])
            } else {
                r(E::WARP_ORIGIN, &[p[0], p[4], p[2]])
            }
        }
        j::WARP_TARGET => (E::WARP_TARGET, param_int(v, &[(UINT, 8)])),

        j::LIGHT_SET => {
            let p = param_int(v, &[(UINT, 7), (UINT, 4), (UINT, 4), (UINT, 4), (BOOL, 1)]);
            r(E::LIGHT_AMBIENT, &[(p[0] as i32 * 255 / 100).min(255) as u8, p[1], p[2], p[3], p[4]])
        }
        j::LIGHT_RESET => r(E::LIGHT_AMBIENT, &[(ctx.lighting_start as i32 * 255 / 64).min(255) as u8, 255, 255, 255, 0]),
        j::LIGHT_DIM => r(E::LIGHT_STEADY, &[127, 60, 100, 0, 0, 0, 0, 0]),
        j::LIGHT_STEADY => {
            let p = param_int(v, &[(UINT, 3), (UINT, 7)]);
            match p[0] {
                1 => r(E::LIGHT_STEADY, &[127, 10, 0, 0, 16, 0]),
                2 => r(E::LIGHT_STEADY, &[255, 200, 0, 0, 16, 0]),
                3 => {
                    let (n, f) = light_radii(p[1], 60, 6, 1.666);
                    r(E::LIGHT_FLICKER, &[110u8.wrapping_add(p[1].wrapping_mul(2)), 40, lo(n), hi(n), lo(f), hi(f)])
                }
                4 => {
                    let (n, f) = light_radii(p[1], 80, 7, 1.25);
                    r(E::LIGHT_STEADY, &[255, 200, lo(n), hi(n), lo(f), hi(f)])
                }
                5 => r(E::LIGHT_ILLUMINATE, &[p[1].max(1)]),
                6 | 7 => none,
                _ => {
                    let (n, f) = light_radii(p[1], 60, 6, 1.666);
                    r(E::LIGHT_STEADY, &[255, 10, lo(n), hi(n), lo(f), hi(f)])
                }
            }
        }
        j::LIGHT_PULSE => {
            let p = param_int(v, &[(UINT, 8), (UINT, 4), (UINT, 3), (UINT, 5)]);
            let near1 = if p[3] == 0 { 20.0f32 } else { p[3] as f32 * 4.8 } as u16;
            let near2 = near1.wrapping_mul(2);
            let far = (near1 as f32 * 2.4) as u16;
            let speed = if p[0] == 0 { 6 } else { p[0] };
            let sync = p[1];
            match p[2] {
                4 => r(E::LIGHT_PULSE, &[255, 200, lo(near1), hi(near1), lo(near2), hi(near2), lo(far), hi(far), speed, sync]),
                5 => r(E::LIGHT_ILLUMINATE, &[p[1].max(1)]),
                _ => r(E::LIGHT_PULSE, &[255, 10, lo(near1), hi(near1), lo(near2), hi(near2), lo(far), hi(far), speed, sync]),
            }
        }
        j::LIGHT_FLICKER => r(E::LIGHT_FLICKER, &[110, 40, 60, 0, 110, 0]),

        j::PUSHABLE_ROCK => r(E::PUSHABLE_BOX, &[0]),
        j::PUSHABLE_BOX => r(E::PUSHABLE_BOX, &[1]),
        j::PLATFORM_FRUIT => platform(1, v),
        j::PLATFORM_BOLL => platform(2, v),
        j::PLATFORM_GRASS => platform(3, v),
        j::PLATFORM_PINK => platform(4, v),
        j::PLATFORM_SONIC => platform(5, v),
        j::PLATFORM_SPIKE => platform(6, v),
        j::BOLL_SPIKE => platform(7, v),
        j::BOLL_SPIKE_3D => {
            let p = param_int(v, &[(UINT, 2), (INT, 6), (UINT, 4), (BOOL, 1), (BOOL, 1)]);
            r(E::SPIKE_BALL, &[p[0], p[1], p[2], p[3], p[4]])
        }
        j::SPRING_RED => spring(0, false, false, v),
        j::SPRING_GREEN => spring(1, false, false, v),
        j::SPRING_BLUE => spring(2, false, false, v),
        j::SPRING_RED_HOR => spring(0, true, false, v),
        j::SPRING_GREEN_HOR => spring(1, true, false, v),
        j::SPRING_BLUE_HOR => spring(2, true, false, v),
        j::SPRING_GREEN_FROZEN => spring(1, false, true, v),
        j::BRIDGE => {
            let p = param_int(v, &[(UINT, 4), (UINT, 3), (UINT, 4)]);
            let w = p[0] as u16 * 2;
            r(E::BRIDGE, &[lo(w), hi(w), p[1], p[2]])
        }
        j::POLE_CARROTUS => pole(0, v),
        j::POLE_DIAMONDUS => pole(1, v),
        j::SMALL_TREE => pole(2, v),
        j::POLE_JUNGLE => pole(3, v),
        j::POLE_PSYCH => pole(4, v),
        j::ROTATING_ROCK => (E::ROLLING_ROCK, param_int(v, &[(UINT, 8), (INT, 4), (INT, 4)])),
        j::TRIGGER_ROCK => (E::ROLLING_ROCK_TRIGGER, param_int(v, &[(UINT, 8)])),
        j::SWINGING_VINE => r(E::SWINGING_VINE, &[]),

        j::ENEMY_TURTLE_NORMAL => r(E::ENEMY_TURTLE, &[0]),
        j::ENEMY_NORMAL_TURTLE_XMAS => r(E::ENEMY_TURTLE, &[1]),
        j::ENEMY_LIZARD => r(E::ENEMY_LIZARD, &[0]),
        j::ENEMY_LIZARD_XMAS => r(E::ENEMY_LIZARD, &[1]),
        j::ENEMY_LIZARD_FLOAT | j::ENEMY_LIZARD_FLOAT_XMAS => {
            let p = param_int(v, &[(UINT, 8), (BOOL, 1)]);
            r(E::ENEMY_LIZARD_FLOAT, &[(ev == j::ENEMY_LIZARD_FLOAT_XMAS) as u8, p[0], p[1]])
        }
        j::ENEMY_DRAGON => r(E::ENEMY_DRAGON, &[]),
        j::ENEMY_LAB_RAT => r(E::ENEMY_LAB_RAT, &[]),
        j::ENEMY_SUCKER_FLOAT => r(E::ENEMY_SUCKER_FLOAT, &[]),
        j::ENEMY_SUCKER => r(E::ENEMY_SUCKER, &[]),
        j::ENEMY_HELMUT => r(E::ENEMY_HELMUT, &[]),
        j::ENEMY_BAT => r(E::ENEMY_BAT, &[]),
        j::ENEMY_FAT_CHICK => r(E::ENEMY_FAT_CHICK, &[]),
        j::ENEMY_FENCER => r(E::ENEMY_FENCER, &[]),
        j::ENEMY_RAPIER => r(E::ENEMY_RAPIER, &[]),
        j::ENEMY_SPARKS => r(E::ENEMY_SPARKS, &[]),
        j::ENEMY_MONKEY => r(E::ENEMY_MONKEY, &[1]),
        j::ENEMY_MONKEY_STAND => r(E::ENEMY_MONKEY, &[0]),
        j::ENEMY_DEMON => r(E::ENEMY_DEMON, &[]),
        j::ENEMY_BEE => r(E::ENEMY_BEE, &[]),
        j::ENEMY_BEE_SWARM => r(E::ENEMY_BEE_SWARM, &[]),
        j::ENEMY_CATERPILLAR => r(E::ENEMY_CATERPILLAR, &[]),
        j::ENEMY_CRAB => r(E::ENEMY_CRAB, &[]),
        j::ENEMY_DOGGY_DOGG => r(E::ENEMY_DOGGY, &[0]),
        j::EMPTY_TSF_DOG => r(E::ENEMY_DOGGY, &[1]),
        j::ENEMY_DRAGONFLY => r(E::ENEMY_DRAGONFLY, &[]),
        j::ENEMY_FISH => r(E::ENEMY_FISH, &[]),
        j::ENEMY_MADDER_HATTER => r(E::ENEMY_MADDER_HATTER, &[]),
        j::ENEMY_RAVEN => r(E::ENEMY_RAVEN, &[]),
        j::ENEMY_SKELETON => r(E::ENEMY_SKELETON, &[]),
        j::ENEMY_TUF_TURT => r(E::ENEMY_TURTLE_TOUGH, &[]),
        j::ENEMY_TURTLE_TUBE => r(E::ENEMY_TURTLE_TUBE, &[]),
        j::ENEMY_WITCH => r(E::ENEMY_WITCH, &[]),
        j::TURTLE_SHELL => r(E::TURTLE_SHELL, &[]),

        j::BOSS_TWEEDLE => boss(E::BOSS_TWEEDLE, 0, v),
        j::BOSS_BILSY => boss(E::BOSS_BILSY, 0, v),
        j::EMPTY_BOSS_BILSY_XMAS => boss(E::BOSS_BILSY, 1, v),
        j::BOSS_DEVAN_DEVIL => boss(E::BOSS_DEVAN, 0, v),
        j::BOSS_ROBOT => r(E::BOSS_ROBOT, &[]),
        j::BOSS_QUEEN => boss(E::BOSS_QUEEN, 0, v),
        j::BOSS_UTERUS => boss(E::BOSS_UTERUS, 0, v),
        j::BOSS_BUBBA => boss(E::BOSS_BUBBA, 0, v),
        j::BOSS_TUF_TURT => boss(E::BOSS_TURTLE_TOUGH, 0, v),
        j::BOSS_DEVAN_ROBOT => {
            let p = param_int(v, &[(UINT, 4), (UINT, 4)]);
            r(E::BOSS_DEVAN_REMOTE, &[0, p[0], p[1]])
        }
        j::BOSS_BOLLY => boss(E::BOSS_BOLLY, 0, v),

        j::COIN_SILVER => r(E::COIN, &[0]),
        j::COIN_GOLD => r(E::COIN, &[1]),
        j::GEM_RED => r(E::GEM, &[0]),
        j::GEM_GREEN => r(E::GEM, &[1]),
        j::GEM_BLUE => r(E::GEM, &[2]),
        j::GEM_PURPLE => r(E::GEM, &[3]),
        j::GEM_RED_RECT => r(E::GEM, &[0, 2]),
        j::GEM_GREEN_RECT => r(E::GEM, &[1, 2]),
        j::GEM_BLUE_RECT => r(E::GEM, &[2, 2]),
        j::GEM_SUPER => r(E::GEM_GIANT, &[]),
        j::GEM_RING => {
            let p = param_int(v, &[(UINT, 5), (UINT, 5), (BOOL, 8)]);
            r(E::GEM_RING, &[p[0], p[1]])
        }
        j::SCENERY_GEMSTOMP => r(E::GEM_STOMP, &[]),
        j::CARROT => r(E::CARROT, &[0]),
        j::CARROT_FULL => r(E::CARROT, &[1]),
        j::CARROT_FLY => r(E::CARROT_FLY, &[]),
        j::CARROT_INVINCIBLE => r(E::CARROT_INVINCIBLE, &[]),
        j::ONEUP => r(E::ONE_UP, &[]),

        j::AMMO_BOUNCER => r(E::AMMO, &[BOUNCER]),
        j::AMMO_FREEZER => r(E::AMMO, &[FREEZER]),
        j::AMMO_SEEKER => r(E::AMMO, &[SEEKER]),
        j::AMMO_RF => r(E::AMMO, &[RF]),
        j::AMMO_TOASTER => r(E::AMMO, &[TOASTER]),
        j::AMMO_TNT => r(E::AMMO, &[TNT]),
        j::AMMO_PEPPER => r(E::AMMO, &[PEPPER]),
        j::AMMO_ELECTRO => r(E::AMMO, &[ELECTRO]),
        j::FAST_FIRE => r(E::FAST_FIRE, &[]),
        j::POWERUP_BLASTER => r(E::POWER_UP_WEAPON, &[BLASTER]),
        j::POWERUP_BOUNCER => r(E::POWER_UP_WEAPON, &[BOUNCER]),
        j::POWERUP_FREEZER => r(E::POWER_UP_WEAPON, &[FREEZER]),
        j::POWERUP_SEEKER => r(E::POWER_UP_WEAPON, &[SEEKER]),
        j::POWERUP_RF => r(E::POWER_UP_WEAPON, &[RF]),
        j::POWERUP_TOASTER => r(E::POWER_UP_WEAPON, &[TOASTER]),
        j::POWERUP_TNT => r(E::POWER_UP_WEAPON, &[TNT]),
        j::POWERUP_PEPPER => r(E::POWER_UP_WEAPON, &[PEPPER]),
        j::POWERUP_ELECTRO => r(E::POWER_UP_WEAPON, &[ELECTRO]),

        j::CRATE_AMMO => r(E::CRATE_AMMO, &[0]),
        j::CRATE_AMMO_BOUNCER => {
            let p = param_int(v, &[(UINT, 3)]);
            let mut ty = p[0] + 1;
            if !(1..=8).contains(&ty) {
                ty = 1;
            }
            r(E::CRATE_AMMO, &[ty])
        }
        j::CRATE_AMMO_FREEZER => r(E::CRATE_AMMO, &[2]),
        j::CRATE_AMMO_SEEKER => r(E::CRATE_AMMO, &[3]),
        j::CRATE_AMMO_RF => r(E::CRATE_AMMO, &[4]),
        j::CRATE_AMMO_TOASTER => r(E::CRATE_AMMO, &[5]),
        j::CRATE_CARROT => r(E::CRATE, &[lo(E::CARROT.0), hi(E::CARROT.0), 1]),
        j::CRATE_SPRING => r(E::CRATE, &[lo(E::SPRING.0), hi(E::SPRING.0), 1, 1, 0, 0x01]),
        j::CRATE_ONEUP => r(E::CRATE, &[lo(E::ONE_UP.0), hi(E::ONE_UP.0), 1]),
        j::CRATE_BOMB => {
            let p = param_int(v, &[(UINT, 8), (UINT, 4), (BOOL, 1), (BOOL, 1)]);
            if (p[0] > 0 && p[1] > 0) || p[3] != 0 {
                r(E::CRATE, &[])
            } else {
                r(E::CRATE, &[lo(E::BOMB.0), hi(E::BOMB.0), 1])
            }
        }
        j::BARREL_AMMO => r(E::BARREL_AMMO, &[]),
        j::BARREL_CARROT => r(E::BARREL, &[lo(E::CARROT.0), hi(E::CARROT.0), 1]),
        j::BARREL_ONEUP => r(E::BARREL, &[lo(E::ONE_UP.0), hi(E::ONE_UP.0), 1]),
        j::CRATE_GEM => (E::CRATE_GEM, param_int(v, &[(UINT, 4), (UINT, 4), (UINT, 4), (UINT, 4)])),
        j::BARREL_GEM => (E::BARREL_GEM, param_int(v, &[(UINT, 4), (UINT, 4), (UINT, 4), (UINT, 4)])),
        j::POWERUP_SWAP => r(E::POWER_UP_MORPH, &[ctx.tsf as u8]),
        j::POWERUP_BIRD => r(E::POWER_UP_MORPH, &[2]),
        j::BIRDY => {
            // Extended: the second bit, not solid (JJ1's cage, which shots only open)
            let p = param_int(v, &[(BOOL, 1), (BOOL, 1)]);
            r(E::BIRD_CAGE, &[p[0], 0, p[1]])
        }

        j::EVA => r(E::EVA, &[]),
        j::MOTH => (E::MOTH, param_int(v, &[(UINT, 3)])),
        j::STEAM => r(E::STEAM_NOTE, &[]),
        j::SCENERY_BOMB => r(E::BOMB, &[]),
        j::PINBALL_BUMP_500 => r(E::PINBALL_BUMPER, &[0]),
        j::PINBALL_BUMP_CARROT => r(E::PINBALL_BUMPER, &[1]),
        j::PINBALL_PADDLE_L => r(E::PINBALL_PADDLE, &[0]),
        j::PINBALL_PADDLE_R => r(E::PINBALL_PADDLE, &[1]),
        j::AIRBOARD => {
            let p = param_int(v, &[(UINT, 5)]);
            r(E::AIRBOARD_GENERATOR, &[if p[0] == 0 { 30 } else { p[0] }])
        }
        j::COPTER => r(E::COPTER, &[]),
        j::CTF_BASE => (E::CTF_BASE, param_int(v, &[(UINT, 1), (UINT, 1)])),
        j::SHIELD_FIRE => r(E::POWER_UP_SHIELD, &[1]),
        j::SHIELD_WATER => r(E::POWER_UP_SHIELD, &[2]),
        j::SHIELD_LIGHTNING => r(E::POWER_UP_SHIELD, &[3]),
        j::SHIELD_LASER => r(E::POWER_UP_SHIELD, &[4]),
        j::STOPWATCH => r(E::STOPWATCH, &[]),
        _ => none,
    }
}
