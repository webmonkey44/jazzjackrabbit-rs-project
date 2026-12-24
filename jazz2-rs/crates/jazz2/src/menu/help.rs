//! `HelpSection` (Extended): JJ2+'s Help in the in-game menu, the pages the level's script left after `onHelp()`.
//! With more than one page it starts at their table of contents; on a page, Left/Right turn pages and Up/Down
//! scroll a page longer than the frame

use std::rc::Rc;

use super::{act, Ctx, Layer, NavRepeat, Rect, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color, Image};
use crate::font::{Style, DEFAULT_COLOR};
use crate::i18n::tr;

const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;
const PARAGRAPH_GAP: f32 = 5.0;
const IMAGE_GAP: f32 = 6.0;

/// A paragraph as the menu draws it: the text recoded, the image's frames in the level's palette
pub struct HelpParagraph {
    pub text: String,
    pub frames: Vec<Rc<Image>>,
    pub fps: f32,
    pub position: u8,
    pub size: u8,
    pub align: u8,
}

pub struct HelpPage {
    pub title: String,
    pub paragraphs: Vec<HelpParagraph>,
}

/// A line of text (`para` None) or a paragraph's image
struct Piece {
    text: String,
    para: Option<usize>,
    x: f32,
    y: f32,
    scale: f32,
    align: Align,
}

pub struct HelpSection {
    pages: Vec<HelpPage>,
    titles: Vec<String>,
    layout: Vec<Piece>,
    /// None: the table of contents
    page: Option<usize>,
    selected: usize,
    animation: f32,
    time: f32,
    scroll: f32,
    height: f32,
    layout_width: f32,
    nav: NavRepeat,
}

/// `STRING::Size` as the menu's font draws it: MEDIUM 0, SMALL 1, LARGE 2
fn size_scale(size: u8) -> f32 {
    match size {
        0 => 0.8,
        2 => 1.0,
        _ => 0.68,
    }
}

impl HelpSection {
    pub fn new(pages: Vec<HelpPage>) -> HelpSection {
        // (the table of contents names a page by its first line)
        let titles = pages.iter().map(|p| p.title.split('\n').next().unwrap_or("").to_string()).collect();
        let page = (pages.len() == 1).then_some(0);
        HelpSection {
            pages,
            titles,
            layout: Vec::new(),
            page,
            selected: 0,
            animation: 0.0,
            time: 0.0,
            scroll: 0.0,
            height: 0.0,
            layout_width: -1.0,
            nav: NavRepeat::default(),
        }
    }

    fn open_page(&mut self, page: Option<usize>) {
        self.page = page;
        self.scroll = 0.0;
        self.layout_width = -1.0;
        self.animation = 0.0;
    }

    fn back(&mut self, ctx: &mut Ctx) {
        ctx.sfx("MenuSelect", 0.5);
        match self.page {
            Some(p) if self.pages.len() > 1 => {
                self.selected = p;
                self.open_page(None);
            }
            _ => ctx.leave(),
        }
    }

    fn do_layout(&mut self, ctx: &Ctx, page: usize, width: f32) {
        self.layout.clear();
        self.layout_width = width;
        let mut y = 0.0f32;
        for (i, p) in self.pages[page].paragraphs.iter().enumerate() {
            let scale = size_scale(p.size);
            let line_height = ctx.measure("Wg", scale, 1.0).1.max(8.0);
            let align = match p.align {
                2 => Align::Top,
                3 => Align::TopRight,
                _ => Align::TopLeft,
            };

            // the image, and where it leaves room for the text
            let (img_w, img_h) = p.frames.first().map_or((0.0, 0.0), |f| (f.w as f32, f.h as f32));
            let (mut text_top, mut side_left, mut side_right, mut side_until) = (y, 0.0f32, 0.0f32, y);
            if img_w > 0.0 {
                let x = match p.position {
                    2 => {
                        text_top = y + img_h + IMAGE_GAP;
                        0.0
                    }
                    3 => {
                        text_top = y + img_h + IMAGE_GAP;
                        (width - img_w) * 0.5
                    }
                    4 => {
                        text_top = y + img_h + IMAGE_GAP;
                        width - img_w
                    }
                    5 => {
                        side_left = img_w + IMAGE_GAP;
                        side_until = 1e9;
                        0.0
                    }
                    6 => {
                        side_right = img_w + IMAGE_GAP;
                        side_until = 1e9;
                        width - img_w
                    }
                    1 => {
                        side_right = img_w + IMAGE_GAP;
                        side_until = y + img_h;
                        width - img_w
                    }
                    _ => {
                        side_left = img_w + IMAGE_GAP;
                        side_until = y + img_h;
                        0.0
                    }
                };
                self.layout.push(Piece { text: String::new(), para: Some(i), x, y, scale: 1.0, align: Align::TopLeft });
            }

            // the text, word by word into lines (each line as wide as the image leaves it)
            let mut line_y = text_top;
            let mut rest: &str = &p.text;
            while !rest.is_empty() {
                let beside = line_y < side_until;
                let left = if beside { side_left } else { 0.0 };
                let avail = width - left - if beside { side_right } else { 0.0 };
                // the longest run of words that fits (at least one word)
                let bytes = rest.as_bytes();
                let mut line_end = 0;
                let mut cursor = 0;
                while cursor < bytes.len() {
                    let mut word_end = cursor;
                    while word_end < bytes.len() && bytes[word_end] == b' ' {
                        word_end += 1;
                    }
                    while word_end < bytes.len() && bytes[word_end] != b' ' {
                        word_end += 1;
                    }
                    if line_end != 0 && ctx.measure(&rest[..word_end], scale, 1.0).0 > avail {
                        break;
                    }
                    line_end = word_end;
                    cursor = word_end;
                }
                let x = match p.align {
                    2 => left + avail * 0.5,
                    3 => left + avail,
                    _ => left,
                };
                self.layout.push(Piece { text: rest[..line_end].to_string(), para: None, x, y: line_y, scale, align });
                line_y += line_height;
                rest = rest[line_end..].trim_start_matches(' ');
            }

            let mut bottom = line_y;
            if img_w > 0.0 {
                bottom = bottom.max(y + img_h);
            }
            y = bottom + PARAGRAPH_GAP;
        }
        self.height = y;
    }
}

impl Section for HelpSection {
    fn on_show(&mut self, _ctx: &mut Ctx) {
        self.animation = 0.0;
        self.layout_width = -1.0;
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 })
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        self.time += time_mult / 60.0;

        if ctx.hit(act::MENU) {
            self.back(ctx);
            return;
        }
        let n = self.pages.len();
        let Some(page) = self.page else {
            if n == 0 {
                if ctx.hit(act::FIRE) {
                    self.back(ctx);
                }
                return;
            }
            let (up, down, sound) = self.nav.update(ctx, time_mult);
            if ctx.hit(act::FIRE) {
                ctx.sfx("MenuSelect", 0.6);
                self.open_page(Some(self.selected));
            } else if up || down {
                if sound {
                    ctx.sfx("MenuSelect", 0.5);
                }
                self.animation = 0.0;
                self.selected = if up { (self.selected + n - 1) % n } else { (self.selected + 1) % n };
            }
            return;
        };

        if ctx.hit(act::FIRE) {
            self.back(ctx);
        } else if n > 1 && (ctx.hit(act::LEFT) || ctx.hit(act::RIGHT)) {
            ctx.sfx("MenuSelect", 0.5);
            let next = if ctx.hit(act::LEFT) { (page + n - 1) % n } else { (page + 1) % n };
            self.open_page(Some(next));
        } else if ctx.pressed(act::UP) {
            self.scroll -= 4.0 * time_mult;
        } else if ctx.pressed(act::DOWN) {
            self.scroll += 4.0 * time_mult;
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let top = c.y + TOP_LINE;
        let bottom = c.y + c.h - BOTTOM_LINE;
        let mut co = 0;
        match layer {
            Layer::Background => {
                ctx.draw_menu_frame(cx, top, bottom);
                match self.page {
                    None => ctx.draw_menu_title(&mut co, tr("Help"), cx, top),
                    Some(p) => {
                        let title = self.titles[p].clone();
                        ctx.draw_menu_title(&mut co, &title, cx, top);
                        if self.pages.len() > 1 {
                            let num = format!("<  {} / {}  >", p + 1, self.pages.len());
                            let st = Style::new(0.8).wobble(0.0, 0.0, 0.0, 0.0).spacing(0.9);
                            ctx.draw_string_shadow(&num, &mut co, cx, bottom + 20.0, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
                        }
                    }
                }
            }
            Layer::Clipped => {
                if self.pages.is_empty() {
                    let st = Style::new(0.9).wobble(0.4, 0.6, 0.6, 0.8).spacing(0.88);
                    ctx.draw_string_shadow(tr("This level has no help pages"), &mut co, cx, c.y + c.h * 0.33, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
                    return;
                }
                let Some(page) = self.page else {
                    let n = self.pages.len() as f32;
                    let room = bottom - top - 30.0;
                    let mut spacing = (room / n.max(1.0)).min(30.0);
                    let mut y = top + 20.0;
                    // (a long list follows the selected title)
                    let list_height = spacing * n;
                    if list_height > room {
                        y -= (self.selected as f32 * spacing - (bottom - top) * 0.4).clamp(0.0, list_height - room);
                    }
                    spacing = spacing.max(22.0);
                    for i in 0..self.pages.len() {
                        if y > top - 20.0 && y < bottom + 20.0 {
                            let title = self.titles[i].clone();
                            ctx.draw_menu_list_item(&mut co, &title, cx, y, i == self.selected, self.animation, false);
                        }
                        y += spacing;
                    }
                    return;
                };

                let width = (c.w - 40.0).min(420.0);
                if self.layout_width != width {
                    self.do_layout(ctx, page, width);
                }
                let view_height = bottom - top - 16.0;
                self.scroll = self.scroll.clamp(0.0, (self.height - view_height).max(0.0));
                let left = cx - width * 0.5;
                let y0 = top + 8.0 - self.scroll.round();
                let paragraphs = &self.pages[page].paragraphs;
                for piece in &self.layout {
                    let y = y0 + piece.y;
                    if y > bottom + 4.0 {
                        continue;
                    }
                    match piece.para {
                        Some(i) => {
                            let p = &paragraphs[i];
                            let frame = if p.frames.len() > 1 {
                                (self.time * if p.fps > 0.0 { p.fps } else { 10.0 }) as usize % p.frames.len()
                            } else {
                                0
                            };
                            let img = &p.frames[frame];
                            ctx.draw_image(img, left + piece.x, y, MAIN_LAYER, Align::TopLeft, (img.w as f32, img.h as f32), Color::WHITE, false, false);
                        }
                        None => {
                            // (the help's text is drawn plain, as JJ2+ draws it with SPRITE::INVERSE)
                            let st = Style::new(piece.scale).wobble(0.0, 0.0, 0.0, 0.0).spacing(0.88);
                            ctx.draw_string_shadow(&piece.text, &mut co, left + piece.x, y, FONT_LAYER, piece.align, DEFAULT_COLOR, st);
                        }
                    }
                }
                if self.scroll > 0.0 {
                    ctx.draw_menu_edge_glow(cx, top);
                }
                if self.scroll < self.height - view_height {
                    ctx.draw_menu_edge_glow(cx, bottom);
                }
            }
            Layer::Overlay => {}
        }
    }
}
