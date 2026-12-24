//! The scripts' drawing calls (`jjDrawSprite()`... and the methods of `jjCANVAS`), as [`Draw`]s.

use std::rc::Rc;

use super::host::{flt, int, string, Ctx};
use super::hostobj::{color_of, HostData};
use super::types::*;
use crate::script::anims::AnimTable;
use crate::script::draw::{align, layout, mode, Appearance, Draw, Shape};

/// The numbers of a value object's fields
pub(super) fn numbers_of(v: Option<&Value>) -> Vec<i64> {
    match v {
        Some(Value::Ref(Some(o))) => match &*o.borrow() {
            Object::NativeValue { fields, .. } => fields.iter().map(Value::as_i64).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// A font: its first frame, the height of a line, and how wide a space gets in text that moves
pub(super) struct Font {
    pub first: u32,
    line: i32,
    space: i32,
}

impl Font {
    pub fn width(&self, table: &AnimTable, frame: u32) -> i32 {
        if frame == 0 { self.space } else { table.width(self.first, frame) }
    }
}

impl Ctx<'_> {
    /// The font a text is drawn with: its first frame and its line height (a `STRING::Size` or a `jjANIMATION`)
    pub(super) fn font(&mut self, v: Option<&Value>) -> Option<Font> {
        let own = self.first_anim(46);
        let anim = match v {
            Some(Value::Native(Some((_, id)))) => *id as u32,
            // (medium, small, large)
            v => own + int(v) as u32 % 3,
        };
        let table = self.table();
        let table = table.borrow();
        let first = table.anim(anim).first_frame;
        // the height of a capital letter and a third more
        let h = table.frames.get(first as usize + 33).map_or(12, |f| f.m.height as i32);
        // (a space of the medium font does not grow when the text moves)
        let medium = table.anim(own).first_frame;
        Some(Font { first, line: h + h / 3, space: if first == medium { 7 } else { 15 } })
    }

    /// Records a draw call; `name` is the method's (`drawSprite`), the global functions' arguments go on with the
    /// layers and the player
    pub(super) fn paint(&mut self, name: &str, a: &[Value], canvas: bool) {
        let name = name.strip_prefix('d').or(name.strip_prefix('D')).and_then(|n| n.strip_prefix("raw")).unwrap_or("");
        let num = |i: usize| int(a.get(i)) as i32;
        let real = |i: usize, or: f32| a.get(i).map_or(or, |_| flt(a.get(i)));
        let from_frame = name.ends_with("SpriteFromCurFrame");
        let sprite = name.contains("Sprite");
        // the frame, and where the arguments go on (a set is loaded even if nothing is drawn, as in the C++)
        let (frame, at) = match (sprite, from_frame) {
            (false, _) => (0, 2),
            (true, true) => (num(2) as u32, 3),
            (true, false) => {
                let first = self.first_anim(num(2) as u32);
                let table = self.table();
                let frame = if first == 0 { 0 } else { table.borrow().cur_frame(first + num(3) as u8 as u32, num(4) as u8 as u32) };
                (frame, 5)
            }
        };
        if !self.level.script_drawing {
            return;
        }
        let table = self.table();
        let pic = || table.borrow_mut().picture(frame).filter(|_| frame != 0);
        let (shape, at) = match name {
            "Sprite" | "SpriteFromCurFrame" => {
                let d = num(at) as i8 as i32;
                let flip = |f: bool| if f { -1.0 } else { 1.0 };
                let scale = (flip(crate::script::anims::flipped_x(d)), flip(crate::script::anims::flipped_y(d)));
                (pic().map(|pic| Shape::Sprite { pic, scale, angle: 0 }), at + 1)
            }
            "ResizedSprite" | "ResizedSpriteFromCurFrame" => {
                let scale = (real(at, 1.0), real(at + 1, 1.0));
                (pic().map(|pic| Shape::Sprite { pic, scale, angle: 0 }), at + 2)
            }
            "RotatedSprite" | "RotatedSpriteFromCurFrame" => {
                let scale = (real(at + 1, 1.0), real(at + 2, 1.0));
                (pic().map(|pic| Shape::Sprite { pic, scale, angle: num(at) & 1023 }), at + 3)
            }
            "SwingingVineSpriteFromCurFrame" => (pic().map(|pic| Shape::Vine { pic, length: num(at), curvature: num(at + 1) }), at + 2),
            "Pixel" => (Some(Shape::Rect { w: 1, h: 1, color: num(2) as u8 }), 3),
            "Rectangle" => (Some(Shape::Rect { w: num(2), h: num(3), color: num(4) as u8 }), 5),
            // (no sprite mode)
            "Tile" => {
                let quadrant = a.get(3).map_or(4, |_| num(3) as u8);
                let shape = Shape::Tile { tile: num(2) as u16, quadrant };
                return self.keep(canvas, Draw { x: real(0, 0.0), y: real(1, 0.0), shape, mode: 0, param: 0, layer: 4, layer_xy: 4, map: None }, a, 4);
            }
            "String" => return self.paint_text(a, canvas),
            _ => return,
        };
        let Some(shape) = shape else { return };
        let (mode, param) = (num(at) as u8, num(at + 1) as u8);
        let map = self.mapping(mode, param);
        self.keep(canvas, Draw { x: real(0, 0.0), y: real(1, 0.0), shape, mode, param, layer: 4, layer_xy: 4, map }, a, at + 2);
    }

    /// The colours of a `jjSpriteModeSetMapping()` mapping
    pub(super) fn mapping(&self, m: u8, param: u8) -> Option<Rc<Vec<[u8; 3]>>> {
        if m != mode::MAPPING && m != mode::TRANSLUCENTMAPPING {
            return None;
        }
        match &self.s.sprite_maps.get(&param)?.1.data {
            HostData::Pal(c) => Some(Rc::new(c.iter().map(|c| color_of(Some(c))).collect())),
            _ => None,
        }
    }

    /// Keeps a draw; the global functions' layers and player are the arguments from `at` on
    fn keep(&mut self, canvas: bool, mut d: Draw, a: &[Value], at: usize) {
        if canvas {
            // (a canvas is only good for the length of its hook)
            if self.s.canvas.len() < 65536 {
                self.s.canvas.push(d);
            }
            return;
        }
        let num = |i: usize, or: i32| a.get(i).map_or(or, |v| v.as_i64() as i32);
        // for one player only: the first one is whose view is drawn
        if num(at + 2, -1) > 0 {
            return;
        }
        d.layer = num(at, 4) as i8;
        d.layer_xy = num(at + 1, 4) as u8;
        if self.level.script_draws.len() < 65536 {
            self.level.script_draws.push(d);
        }
    }

    /// `drawString()`: by a `STRING::Mode`, or by an appearance, a multiplier and a sprite mode
    fn paint_text(&mut self, a: &[Value], canvas: bool) {
        let num = |i: usize| int(a.get(i)) as i32;
        let Some(f) = self.font(a.get(3)) else { return };
        let font = f.first;
        let by_look = matches!(a.get(4), Some(Value::Ref(_)));
        let (look, amp, sprite_mode, param, at) = if by_look {
            (Appearance::from_fields(&numbers_of(a.get(4))), num(5), a.get(6).map_or(mode::PALSHIFT, |_| num(6) as u8), num(7) as u8, 8)
        } else {
            let m = num(4);
            let param = num(5);
            let look = Appearance::of(m);
            match m {
                1 => (look, 0, mode::BRIGHTNESS, 80, 6),
                3 | 4 => (look, param, mode::PALSHIFT, 0, 6),
                5 => (look, 0, mode::PALSHIFT, param as u8, 6),
                _ => (look, 0, mode::PALSHIFT, 0, 6),
            }
        };
        // (the letters' frames hang from a line 10 pixels above the position, in every size)
        let (x, y) = (flt(a.first()), flt(a.get(1)) - 10.0);
        let text = raw(&string(a.get(2))).into_owned();
        let table = self.table();
        let lines = layout(&text, &look, f.line, &|n| f.width(&table.borrow(), n));
        let view = self.level.view_size.0;
        for (width, letters) in lines {
            let left = if canvas { align(look.align, x as i32, width, view) as f32 } else { x + align(look.align.max(1), 0, width, view) as f32 };
            for l in letters {
                let Some(pic) = table.borrow_mut().picture(font + l.frame) else { continue };
                let param = if matches!(sprite_mode, mode::NORMAL | mode::BRIGHTNESS) { param } else { param.wrapping_add(l.shift) };
                // the letters that move go round, each a little behind the one before
                let turn = (self.ticks as f32 * 8.0 + l.at as f32 * (32.0 + amp as f32)) * std::f32::consts::TAU / 1024.0 * 2.0;
                let (dx, dy) = (turn.cos() * (look.x_amp * 4) as f32, turn.sin() * (look.y_amp * 4) as f32);
                let map = self.mapping(sprite_mode, param);
                let shape = Shape::Sprite { pic, scale: (1.0, 1.0), angle: 0 };
                let d = Draw { x: left + (l.x as f32) + dx.round(), y: y + (l.y as f32) + dy.round(), shape, mode: sprite_mode, param, layer: 4, layer_xy: 4, map };
                self.keep(canvas, d, a, at);
            }
        }
    }

    /// The particles where the tick left them
    pub(super) fn paint_particles(&mut self) {
        use crate::script::particles::ty;
        let mut out = Vec::new();
        self.s.particles.draw(&mut |d| out.push(d));
        self.level.script_draws.append(&mut out);
        for i in 0..self.s.particles.all.len() {
            let p = self.s.particles.all[i];
            match p.ty {
                ty::STRING => {
                    let end = p.d.iter().position(|&c| c == 0).unwrap_or(8).min(8);
                    let text = Value::Str(Rc::from(super::types::text(&p.d[..end])));
                    self.paint_text(&[Value::F32(p.x.floor()), Value::F32(p.y.floor()), text, Value::Int(1)], false);
                }
                ty::RAIN => {
                    let frame = u16::from_le_bytes([p.d[1], p.d[2]]) as u32 + p.d[0] as u32;
                    let table = self.table();
                    let pic = table.borrow_mut().picture(frame);
                    if let Some(pic) = pic.filter(|_| frame > 7) {
                        self.level.script_draws.push(Draw { x: p.x.floor(), y: p.y.floor(), shape: Shape::Sprite { pic, scale: (1.0, 1.0), angle: 0 }, mode: mode::NORMAL, param: 0, layer: 4, layer_xy: 4, map: None });
                    }
                }
                _ => {}
            }
        }
    }

    /// `jjOBJ::draw()`: the object's frame where it is, frozen, flashing when hit, or see-through
    pub(super) fn paint_object(&mut self, id: i64) {
        if !self.level.script_drawing {
            return;
        }
        let Some(o) = self.obj(id) else { return };
        let (x, y, frame, dir, freeze, hit) = (o.x_pos, o.y_pos, o.cur_frame, o.direction as i32, o.freeze > 0, o.just_hit > 0);
        let table = self.table();
        let (pic, transparent) = {
            let mut t = table.borrow_mut();
            (t.picture(frame), t.frames.get(frame as usize).is_some_and(|f| f.transparent))
        };
        let Some(pic) = pic.filter(|_| frame != 0) else { return };
        let mode = match (freeze, hit, transparent) {
            (true, ..) => mode::FROZEN,
            (_, true, _) => mode::SINGLECOLOR,
            (.., true) => mode::TRANSLUCENT,
            _ => mode::NORMAL,
        };
        let flip = |f: bool| if f { -1.0 } else { 1.0 };
        let scale = (flip(crate::script::anims::flipped_x(dir)), flip(crate::script::anims::flipped_y(dir)));
        self.level.script_draws.push(Draw { x, y, shape: Shape::Sprite { pic, scale, angle: 0 }, mode, param: 15, layer: 4, layer_xy: 4, map: None });
    }
}
