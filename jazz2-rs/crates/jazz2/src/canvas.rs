//! A software stand-in for the C++ UI's `Canvas` and its render queue: draw commands collected with a layer
//! (`z`), sorted by layer (stable, so equal layers keep the order they were drawn in) and rasterised into an RGBA
//! frame. Quads carry an affine transform (rotation, scale), a colour and one of the two shaders the menus use
//! (`Sprite`: texture times colour; `Colorized`: the font shader that tints a grey version of the texture), with
//! alpha or additive blending, nearest or bilinear sampling and optional wrapping (the tiled backgrounds).

use std::rc::Rc;

/// An RGBA image, `r | g << 8 | b << 16 | a << 24` (straight alpha), as the textures are uploaded
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: usize, h: usize, px: Vec<u32>) -> Rc<Image> {
        Rc::new(Image { w, h, px })
    }

    #[inline]
    fn texel(&self, x: i32, y: i32, wrap: bool) -> [f32; 4] {
        let (x, y) = if wrap {
            (x.rem_euclid(self.w as i32), y.rem_euclid(self.h as i32))
        } else {
            (x.clamp(0, self.w as i32 - 1), y.clamp(0, self.h as i32 - 1))
        };
        let p = self.px[y as usize * self.w + x as usize];
        [
            (p & 0xff) as f32 / 255.0,
            ((p >> 8) & 0xff) as f32 / 255.0,
            ((p >> 16) & 0xff) as f32 / 255.0,
            (p >> 24) as f32 / 255.0,
        ]
    }

    /// GL's sampling at texel coordinates (u, v): nearest, or bilinear between the four texel centres around it
    #[inline]
    fn sample(&self, u: f32, v: f32, linear: bool, wrap: bool) -> [f32; 4] {
        if !linear {
            return self.texel(u.floor() as i32, v.floor() as i32, wrap);
        }
        let (x, y) = (u - 0.5, v - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let a = self.texel(x0, y0, wrap);
        let b = self.texel(x0 + 1, y0, wrap);
        let c = self.texel(x0, y0 + 1, wrap);
        let d = self.texel(x0 + 1, y0 + 1, wrap);
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            o[i] = top + (bot - top) * fy;
        }
        o
    }
}

/// `Colorf`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    /// `Color(0xRRGGBB)` as `Colorf`
    pub fn from_rgb_hex(v: u32) -> Color {
        Color::rgba(
            ((v >> 16) & 0xff) as f32 / 255.0,
            ((v >> 8) & 0xff) as f32 / 255.0,
            (v & 0xff) as f32 / 255.0,
            1.0,
        )
    }

    pub fn mul(self, o: Color) -> Color {
        Color::rgba(self.r * o.r, self.g * o.g, self.b * o.b, self.a * o.a)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shader {
    /// texture times colour
    Sprite,
    /// `Colorized.shader`: the texture in grey (the sum of its channels halved) times `1 + (colour - 0.5) * 4`
    Colorize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    /// `SrcAlpha, OneMinusSrcAlpha`
    Alpha,
    /// `SrcAlpha, One`
    Add,
}

/// A 2D affine transform: screen = (a * x + b * y + tx, c * x + d * y + ty)
#[derive(Clone, Copy, Debug)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Affine {
    pub fn translation(x: f32, y: f32) -> Affine {
        Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: x, ty: y }
    }

    /// `Matrix4x4f` order: `m.Translate()` / `RotateZ()` / `Scale()` apply to the local side
    pub fn then_translate(self, x: f32, y: f32) -> Affine {
        Affine {
            tx: self.a * x + self.b * y + self.tx,
            ty: self.c * x + self.d * y + self.ty,
            ..self
        }
    }

    pub fn then_rotate(self, angle: f32) -> Affine {
        let (s, c) = angle.sin_cos();
        Affine {
            a: self.a * c + self.b * s,
            b: -self.a * s + self.b * c,
            c: self.c * c + self.d * s,
            d: -self.c * s + self.d * c,
            ..self
        }
    }

    pub fn then_scale(self, sx: f32, sy: f32) -> Affine {
        Affine { a: self.a * sx, b: self.b * sy, c: self.c * sx, d: self.d * sy, ..self }
    }

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.b * y + self.tx, self.c * x + self.d * y + self.ty)
    }

    fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine { a, b, c, d, tx: -(a * self.tx + b * self.ty), ty: -(c * self.tx + d * self.ty) })
    }
}

/// A textured quad: `size` local units, mapped by `xf`, showing `src` (x, y, w, h in texels) of `img`
pub struct Quad {
    pub img: Rc<Image>,
    pub src: [f32; 4],
    pub size: (f32, f32),
    pub xf: Affine,
    pub color: Color,
    pub shader: Shader,
    pub blend: Blend,
    pub linear: bool,
    pub wrap: bool,
}

enum Kind {
    Quad(Quad),
    Solid { x: f32, y: f32, w: f32, h: f32, color: Color, blend: Blend },
    /// `Transition.shader` over the whole view at this progress (1: clear, 0: black)
    Transition(f32),
}

/// One canvas: its commands for this frame, the `AnimTime` its owner advances, and the section transitions'
/// draw transform (`LayerOffset`, `LayerScale`, `LayerColor`)
#[allow(dead_code)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub anim_time: f32,
    pub layer_offset: (f32, f32),
    pub layer_scale: f32,
    pub layer_color: Color,
    cmds: Vec<(u16, u32, Kind)>,
}

/// `Canvas::AnimTimeMultiplier`
pub const ANIM_TIME_MULTIPLIER: f32 = 0.014;

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas {
            w,
            h,
            anim_time: 0.0,
            layer_offset: (0.0, 0.0),
            layer_scale: 1.0,
            layer_color: Color::WHITE,
            cmds: Vec::new(),
        }
    }

    /// `Canvas::OnUpdate()`
    pub fn update(&mut self, time_mult: f32) {
        self.anim_time += time_mult * ANIM_TIME_MULTIPLIER;
    }

    pub fn reset_transform(&mut self) {
        self.layer_offset = (0.0, 0.0);
        self.layer_scale = 1.0;
        self.layer_color = Color::WHITE;
    }

    fn push(&mut self, z: u16, k: Kind) {
        let seq = self.cmds.len() as u32;
        self.cmds.push((z, seq, k));
    }

    /// A quad as given (no layer transform)
    pub fn quad(&mut self, z: u16, q: Quad) {
        self.push(z, Kind::Quad(q));
    }

    /// `Canvas::DrawTexture()`: `src` of `img` into the `size` box at `pos`, turned by `angle` about its middle
    #[allow(clippy::too_many_arguments)]
    pub fn draw_texture(
        &mut self,
        img: &Rc<Image>,
        pos: (f32, f32),
        z: u16,
        size: (f32, f32),
        src: [f32; 4],
        color: Color,
        additive: bool,
        angle: f32,
        linear: bool,
    ) {
        let s = self.layer_scale;
        let pos = (pos.0 * s + self.layer_offset.0, pos.1 * s + self.layer_offset.1);
        let size = (size.0 * s, size.1 * s);
        let mut xf = Affine::translation(pos.0, pos.1);
        if angle.abs() > 0.01 {
            xf = xf
                .then_translate(size.0 * 0.5, size.1 * 0.5)
                .then_rotate(angle)
                .then_translate(-size.0 * 0.5, -size.1 * 0.5);
        }
        self.quad(
            z,
            Quad {
                img: img.clone(),
                src,
                size,
                xf,
                color: color.mul(self.layer_color),
                shader: Shader::Sprite,
                blend: if additive { Blend::Add } else { Blend::Alpha },
                linear,
                wrap: false,
            },
        );
    }

    /// `Canvas::DrawSolid()`
    pub fn draw_solid(&mut self, pos: (f32, f32), z: u16, size: (f32, f32), color: Color, additive: bool) {
        let s = self.layer_scale;
        self.push(
            z,
            Kind::Solid {
                x: pos.0 * s + self.layer_offset.0,
                y: pos.1 * s + self.layer_offset.1,
                w: size.0 * s,
                h: size.1 * s,
                color: color.mul(self.layer_color),
                blend: if additive { Blend::Add } else { Blend::Alpha },
            },
        );
    }

    /// The closing-circle fade the sections draw while a level starts (`PrecompiledShader::Transition`)
    pub fn draw_transition(&mut self, z: u16, progress: f32) {
        self.push(z, Kind::Transition(progress));
    }

    /// Draws this frame's commands in layer order into `frame` (`w` wide), inside `clip` (x, y, w, h) when given,
    /// and clears them
    pub fn flush(&mut self, frame: &mut [u32], fw: usize, fh: usize, clip: Option<(i32, i32, i32, i32)>) {
        let mut cmds = std::mem::take(&mut self.cmds);
        cmds.sort_by_key(|c| (c.0, c.1));
        let (cx0, cy0, cx1, cy1) = match clip {
            Some((x, y, w, h)) => (x.max(0), y.max(0), (x + w).min(fw as i32), (y + h).min(fh as i32)),
            None => (0, 0, fw as i32, fh as i32),
        };
        for (_, _, k) in &cmds {
            match k {
                Kind::Solid { x, y, w, h, color, blend } => {
                    // pixel centres inside the rectangle
                    let x0 = ((x - 0.5).ceil() as i32).max(cx0);
                    let y0 = ((y - 0.5).ceil() as i32).max(cy0);
                    let x1 = ((x + w - 0.5).ceil() as i32).min(cx1);
                    let y1 = ((y + h - 0.5).ceil() as i32).min(cy1);
                    let src = [color.r, color.g, color.b, color.a];
                    for py in y0..y1 {
                        for px in x0..x1 {
                            put(&mut frame[py as usize * fw + px as usize], src, *blend);
                        }
                    }
                }
                Kind::Quad(q) => draw_quad(q, frame, fw, (cx0, cy0, cx1, cy1)),
                Kind::Transition(t) => draw_transition(*t, frame, fw, fh),
            }
        }
        cmds.clear();
        self.cmds = cmds;
    }
}

fn draw_quad(q: &Quad, frame: &mut [u32], fw: usize, clip: (i32, i32, i32, i32)) {
    let (sw, sh) = q.size;
    if sw == 0.0 || sh == 0.0 || q.color.a <= 0.0 && q.blend == Blend::Alpha && q.shader == Shader::Sprite {
        return;
    }
    let Some(inv) = q.xf.inverse() else { return };
    let corners = [q.xf.apply(0.0, 0.0), q.xf.apply(sw, 0.0), q.xf.apply(0.0, sh), q.xf.apply(sw, sh)];
    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in corners {
        minx = minx.min(x);
        miny = miny.min(y);
        maxx = maxx.max(x);
        maxy = maxy.max(y);
    }
    let x0 = ((minx - 0.5).ceil() as i32).max(clip.0);
    let y0 = ((miny - 0.5).ceil() as i32).max(clip.1);
    let x1 = ((maxx - 0.5).ceil() as i32).min(clip.2);
    let y1 = ((maxy - 0.5).ceil() as i32).min(clip.3);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (ku, kv) = (q.src[2] / sw, q.src[3] / sh);
    let c = q.color;
    let dye = [
        1.0 + (c.r - 0.5) * 4.0,
        1.0 + (c.g - 0.5) * 4.0,
        1.0 + (c.b - 0.5) * 4.0,
        1.0 + (c.a - 0.5) * 4.0,
    ];
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        for px in x0..x1 {
            let fx = px as f32 + 0.5;
            let (lx, ly) = inv.apply(fx, fy);
            if lx < 0.0 || ly < 0.0 || lx >= sw || ly >= sh {
                continue;
            }
            let t = q.img.sample(q.src[0] + lx * ku, q.src[1] + ly * kv, q.linear, q.wrap);
            let s = match q.shader {
                Shader::Sprite => [t[0] * c.r, t[1] * c.g, t[2] * c.b, t[3] * c.a],
                Shader::Colorize => {
                    let avg = (t[0] + t[1] + t[2]) * 0.5;
                    [avg * dye[0], avg * dye[1], avg * dye[2], t[3] * dye[3]]
                }
            };
            put(&mut frame[py as usize * fw + px as usize], s, q.blend);
        }
    }
}

/// `Transition.shader`: black outside a circle of radius `t` (in units of the longer side) around the middle,
/// with a 0.22 eased edge and a little noise
fn draw_transition(t: f32, frame: &mut [u32], fw: usize, fh: usize) {
    let (w, h) = (fw as f32, fh as f32);
    let m = w.max(h);
    let inner = t - 0.22;
    let ease = |mut x: f32| {
        x *= 2.0;
        if x < 1.0 {
            0.5 * x * x
        } else {
            x -= 1.0;
            -0.5 * (x * (x - 2.0) - 1.0)
        }
    };
    for py in 0..fh {
        let v = ((py as f32 + 0.5) / h - 0.5) * (h / m);
        for px in 0..fw {
            let u = ((px as f32 + 0.5) / w - 0.5) * (w / m);
            let d = (u * u + v * v).sqrt();
            let d = (d.clamp(inner, t) - inner) / (t - inner);
            let noise = 1.0 + ((u * 12.9898 + v * 78.233).sin() * 43758.547).rem_euclid(1.0) * 0.1;
            put(&mut frame[py * fw + px], [0.0, 0.0, 0.0, ease(d) * noise], Blend::Alpha);
        }
    }
}

/// One fragment onto the frame (the colour clamped as the framebuffer would)
#[inline]
fn put(dst: &mut u32, s: [f32; 4], blend: Blend) {
    let a = s[3].clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let d = *dst;
    let dc = [(d & 0xff) as f32, ((d >> 8) & 0xff) as f32, ((d >> 16) & 0xff) as f32];
    let mut o = [0u32; 3];
    for i in 0..3 {
        let sc = s[i].clamp(0.0, 1.0) * 255.0;
        let v = match blend {
            Blend::Alpha => sc * a + dc[i] * (1.0 - a),
            Blend::Add => sc * a + dc[i],
        };
        o[i] = (v + 0.5).clamp(0.0, 255.0) as u32;
    }
    *dst = o[0] | o[1] << 8 | o[2] << 16 | 0xff00_0000;
}

/// `Alignment`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Align {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Align {
    /// -1 left, 0 centre, 1 right
    pub fn horizontal(self) -> i32 {
        match self {
            Align::TopLeft | Align::Left | Align::BottomLeft => -1,
            Align::Top | Align::Center | Align::Bottom => 0,
            _ => 1,
        }
    }

    /// -1 top, 0 centre, 1 bottom
    pub fn vertical(self) -> i32 {
        match self {
            Align::TopLeft | Align::Top | Align::TopRight => -1,
            Align::Left | Align::Center | Align::Right => 0,
            _ => 1,
        }
    }

    /// `Canvas::ApplyAlignment()`
    pub fn apply(self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
        let x = match self.horizontal() {
            0 => x - w * 0.5,
            1 => x - w,
            _ => x,
        };
        let y = match self.vertical() {
            0 => y - h * 0.5,
            1 => y - h,
            _ => y,
        };
        (x, y)
    }
}
