//! `MenuWidgets`: the rows of the widget-based sections (`ListItem`, `ChoiceItem`, `Slider`, `CanvasWidget`)
//! and the lists that lay them out (`StackLayout`, `ScrollView`). The C++ widgets call back into their section;
//! here a list reports what happened ([`Event`]) and the section acts on it, and the section draws its own
//! custom rows through a callback.

use super::{Ctx, Rect, FONT_LAYER, FONT_SHADOW_LAYER};
use crate::font::{DEFAULT_COLOR, RANDOM_COLOR};
use crate::canvas::{Align, Color};
use crate::font::Style;

/// `Widget::LabelOffset`
pub const LABEL_OFFSET: f32 = 20.0;
const SLIDER_STEP: f32 = 0.03;
const SLIDER_BLOCKS: usize = 33;

pub enum Kind {
    /// `ListItem`: a line of text that activates
    Item,
    /// `ChoiceItem`: a label, its value below, changed with left / right / fire
    Choice { value: String, read_only: bool, can_change: bool, arrow_spacing: f32 },
    /// `Slider`: a 0..1 value as a bar of blocks
    Slider { value: f32, cooldown: f32, count: i32 },
    /// `CanvasWidget`: drawn by the section
    Custom,
    /// `TextInput`: a label and a value that is edited in place (`TextInputBuffer` while active)
    Text(TextField),
    /// `CustomValueItem`: a label, and a value the section draws; changed with left / right / fire (`can_change`),
    /// or activated with fire (`can_activate`)
    Value { read_only: bool, can_change: bool, can_activate: bool },
}

/// `TextInput` and its `TextInputBuffer`
pub struct TextField {
    /// `Value()`: what shows while not editing
    pub value: String,
    pub read_only: bool,
    /// `CanEdit()`
    pub can_edit: bool,
    max_length: usize,
    active: bool,
    text: String,
    /// a byte index into `text`
    cursor: usize,
    caret_anim: f32,
}

impl TextField {
    /// `TextInputBuffer::OnKeyPressed()`
    fn key(&mut self, k: u32) {
        use crate::controls::{K_BACKSPACE, K_DELETE, K_END, K_HOME, K_LEFT, K_RIGHT};
        let prev = |s: &str, i: usize| s[..i].char_indices().next_back().map_or(0, |(p, _)| p);
        let next = |s: &str, i: usize| s[i..].chars().next().map_or(i, |c| i + c.len_utf8());
        match k {
            K_BACKSPACE if self.cursor > 0 => {
                let p = prev(&self.text, self.cursor);
                self.text.replace_range(p..self.cursor, "");
                self.cursor = p;
            }
            K_DELETE if self.cursor < self.text.len() => {
                let n = next(&self.text, self.cursor);
                self.text.replace_range(self.cursor..n, "");
            }
            K_LEFT if self.cursor > 0 => self.cursor = prev(&self.text, self.cursor),
            K_RIGHT if self.cursor < self.text.len() => self.cursor = next(&self.text, self.cursor),
            K_HOME => self.cursor = 0,
            K_END => self.cursor = self.text.len(),
            _ => return,
        }
        self.caret_anim = 0.0;
    }

    /// `TextInputBuffer::OnTextInput()` (the length limit in bytes)
    fn insert(&mut self, t: &str) {
        if !t.is_empty() && self.text.len() + t.len() <= self.max_length {
            self.text.insert_str(self.cursor, t);
            self.cursor += t.len();
            self.caret_anim = 0.0;
        }
    }
}

pub struct Widget {
    pub kind: Kind,
    pub label: String,
    pub height: f32,
    pub focusable: bool,
    pub visible: bool,
    pub margin_top: f32,
    pub selected: bool,
    /// `AnimatedValue` (0 to 1 at 0.016 a frame)
    pub anim: f32,
    pub bounds: Rect,
    /// what the section knows this row as
    pub id: u32,
}

impl Widget {
    pub fn item(id: u32, label: &str) -> Widget {
        Widget::new(id, label, Kind::Item, 40.0)
    }

    pub fn choice(id: u32, label: &str, value: &str) -> Widget {
        Widget::new(
            id,
            label,
            Kind::Choice { value: value.to_string(), read_only: false, can_change: true, arrow_spacing: 0.0 },
            52.0,
        )
    }

    pub fn slider(id: u32, label: &str, value: f32) -> Widget {
        Widget::new(id, label, Kind::Slider { value, cooldown: 0.0, count: 0 }, 70.0)
    }

    pub fn custom(id: u32, height: f32) -> Widget {
        Widget::new(id, "", Kind::Custom, height)
    }

    /// `TextInput(label, maxLength)`
    pub fn text(id: u32, label: &str, value: &str, max_length: usize) -> Widget {
        let f = TextField {
            value: value.to_string(),
            read_only: false,
            can_edit: true,
            max_length,
            active: false,
            text: String::new(),
            cursor: 0,
            caret_anim: 0.0,
        };
        Widget::new(id, label, Kind::Text(f), 56.0)
    }

    /// `CustomValueItem(label, height)`
    pub fn value(id: u32, label: &str, height: f32, can_change: bool, can_activate: bool) -> Widget {
        Widget::new(id, label, Kind::Value { read_only: false, can_change, can_activate }, height)
    }

    fn new(id: u32, label: &str, kind: Kind, height: f32) -> Widget {
        Widget {
            kind,
            label: label.to_string(),
            height,
            focusable: true,
            visible: true,
            margin_top: 0.0,
            selected: false,
            anim: 0.0,
            bounds: Rect::default(),
            id,
        }
    }

    pub fn set_value(&mut self, v: &str) {
        if let Kind::Choice { value, .. } = &mut self.kind {
            *value = v.to_string();
        }
    }

    pub fn set_slider(&mut self, v: f32) {
        if let Kind::Slider { value, .. } = &mut self.kind {
            *value = v;
        }
    }

    pub fn read_only(mut self, ro: bool) -> Widget {
        match &mut self.kind {
            Kind::Choice { read_only, .. } | Kind::Value { read_only, .. } => *read_only = ro,
            Kind::Text(f) => f.read_only = ro,
            _ => {}
        }
        self
    }

    /// A `ChoiceItem` without `OnChange` (a value shown, no arrows)
    pub fn fixed(mut self) -> Widget {
        if let Kind::Choice { can_change, .. } = &mut self.kind {
            *can_change = false;
        }
        self
    }

    /// `ChoiceItem::ArrowSpacing`
    pub fn arrow_spacing(mut self, v: f32) -> Widget {
        if let Kind::Choice { arrow_spacing, .. } = &mut self.kind {
            *arrow_spacing = v;
        }
        self
    }

    fn update(&mut self, time_mult: f32) {
        if self.selected {
            self.anim = (self.anim + 0.016 * time_mult).min(1.0);
        }
        if let Kind::Slider { cooldown, .. } = &mut self.kind {
            if *cooldown < 1.0 {
                *cooldown = (*cooldown + time_mult * 0.008).min(1.0);
            }
        }
        if let Kind::Text(f) = &mut self.kind {
            if f.active {
                f.caret_anim += time_mult;
            }
        }
    }
}

/// `WidgetInput`
#[derive(Default, Clone, Copy)]
pub struct Input {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub fire: bool,
    pub left_held: bool,
    pub right_held: bool,
    pub nav_sound: bool,
}

/// What a list did with its input
pub enum Event {
    /// `Activate()` (fire on a row without its own handling)
    Activate(u32),
    /// `ChoiceItem::OnChange`: -1 or 1
    Change(u32, i32),
    /// `Slider::OnAdjust`
    Adjust(u32, f32),
    /// `TextInput::OnCommit`: the edited text
    Commit(u32, String),
}

/// `StackLayout` (centred, or spread) or `ScrollView`
pub struct List {
    pub children: Vec<Widget>,
    pub selected: i32,
    scroll: bool,
    pub spread: bool,
    pub content_padding: f32,
    scroll_y: f32,
    content_height: f32,
    available_height: f32,
    band_top: f32,
    scrollable: bool,
    ensure_visible: bool,
}

impl List {
    #[allow(dead_code)]
    pub fn stack() -> List {
        List::new(false)
    }

    pub fn scroll_view() -> List {
        List::new(true)
    }

    fn new(scroll: bool) -> List {
        List {
            children: Vec::new(),
            selected: -1,
            scroll,
            spread: false,
            content_padding: 8.0,
            scroll_y: 0.0,
            content_height: 0.0,
            available_height: 0.0,
            band_top: 0.0,
            scrollable: false,
            ensure_visible: false,
        }
    }

    /// `Add<T>()`: the first focusable row is selected
    pub fn add(&mut self, w: Widget) -> &mut Widget {
        if self.selected < 0 && w.focusable {
            self.selected = self.children.len() as i32;
        }
        self.children.push(w);
        self.children.last_mut().unwrap()
    }

    /// `IsCapturingInput()`: the selected row is a text being edited
    pub fn is_capturing(&self) -> bool {
        self.selected_text().is_some_and(|f| f.active)
    }

    fn selected_text(&self) -> Option<&TextField> {
        match &self.children.get(usize::try_from(self.selected).ok()?)?.kind {
            Kind::Text(f) => Some(f),
            _ => None,
        }
    }

    fn selected_text_mut(&mut self) -> Option<(u32, &mut TextField)> {
        let w = self.children.get_mut(usize::try_from(self.selected).ok()?)?;
        match &mut w.kind {
            Kind::Text(f) => Some((w.id, f)),
            _ => None,
        }
    }

    /// `TextInput::Cancel()`
    pub fn cancel_edit(&mut self, ctx: &mut Ctx) {
        if let Some((_, f)) = self.selected_text_mut().filter(|(_, f)| f.active) {
            ctx.sfx("MenuSelect", 0.5);
            f.active = false;
        }
    }

    /// `TextInput::Commit()`: the text, unless it is empty
    fn commit_edit(&mut self, ctx: &mut Ctx) -> Option<Event> {
        let (id, f) = self.selected_text_mut().filter(|(_, f)| f.active)?;
        if f.text.is_empty() {
            return None;
        }
        ctx.sfx("MenuSelect", 0.5);
        f.active = false;
        f.value = f.text.clone();
        Some(Event::Commit(id, f.text.clone()))
    }

    /// `OnKeyPressed()` / `OnTextInput()` for the row being edited: Escape cancels, Return commits
    pub fn text_input(&mut self, keys: &[u32], text: &str, ctx: &mut Ctx) -> Option<Event> {
        use crate::controls::{K_ESCAPE, K_RETURN};
        let mut out = None;
        for &k in keys {
            if !self.is_capturing() {
                return out;
            }
            match k {
                K_ESCAPE => self.cancel_edit(ctx),
                K_RETURN => out = self.commit_edit(ctx).or(out),
                _ => {
                    if let Some((_, f)) = self.selected_text_mut() {
                        f.key(k);
                    }
                }
            }
        }
        if let Some((_, f)) = self.selected_text_mut().filter(|(_, f)| f.active) {
            f.insert(text);
        }
        out
    }

    pub fn by_id(&mut self, id: u32) -> Option<&mut Widget> {
        self.children.iter_mut().find(|w| w.id == id)
    }

    #[allow(dead_code)]
    pub fn selected_id(&self) -> Option<u32> {
        self.children.get(self.selected.max(0) as usize).filter(|_| self.selected >= 0).map(|w| w.id)
    }

    pub fn update(&mut self, time_mult: f32) {
        for (i, c) in self.children.iter_mut().enumerate() {
            c.selected = i as i32 == self.selected;
            c.update(time_mult);
        }
    }

    /// `SetSelectedIndex()`
    pub fn set_selected(&mut self, index: i32, center: bool) {
        if index >= 0 && (index as usize) < self.children.len() && self.children[index as usize].focusable {
            self.selected = index;
            if center {
                self.ensure_visible = true;
            } else {
                self.ensure_visible_selected();
            }
        }
    }

    fn move_selection(&mut self, dir: i32, ctx: &mut Ctx, sound: bool) {
        if self.selected < 0 {
            return;
        }
        let count = self.children.len() as i32;
        let mut idx = self.selected;
        for _ in 0..count {
            idx += dir;
            if idx < 0 {
                idx = count - 1;
            } else if idx >= count {
                idx = 0;
            }
            if self.children[idx as usize].focusable && self.children[idx as usize].visible {
                break;
            }
        }
        if idx != self.selected && self.children[idx as usize].focusable {
            self.selected = idx;
            self.children[idx as usize].anim = 0.0;
            if sound {
                ctx.sfx("MenuSelect", 0.5);
            }
            self.ensure_visible_selected();
        }
    }

    /// `ListContainer::OnNavigate()` and the selected row's own handling
    pub fn navigate(&mut self, input: &Input, ctx: &mut Ctx) -> Option<Event> {
        if self.children.is_empty() {
            return None;
        }
        // while the selected row is edited, everything goes to it
        if self.is_capturing() {
            return if input.fire { self.commit_edit(ctx) } else { None };
        }
        if input.up {
            self.move_selection(-1, ctx, input.nav_sound);
            return None;
        }
        if input.down {
            self.move_selection(1, ctx, input.nav_sound);
            return None;
        }
        let sel = self.selected;
        if sel < 0 || sel as usize >= self.children.len() {
            return None;
        }
        let w = &mut self.children[sel as usize];
        let id = w.id;
        match &mut w.kind {
            Kind::Choice { read_only, can_change, .. } => {
                if input.left || input.right || input.fire {
                    if !*read_only && *can_change {
                        ctx.sfx("MenuSelect", 0.6);
                        w.anim = 0.0;
                        return Some(Event::Change(id, if input.left { -1 } else { 1 }));
                    }
                    return None;
                }
            }
            Kind::Value { read_only, can_change, can_activate } => {
                if input.left || input.right || input.fire {
                    if !*read_only {
                        if *can_change {
                            ctx.sfx("MenuSelect", 0.6);
                            w.anim = 0.0;
                            return Some(Event::Change(id, if input.left { -1 } else { 1 }));
                        }
                        if input.fire && *can_activate {
                            return Some(Event::Activate(id));
                        }
                    }
                    return None;
                }
            }
            Kind::Text(f) => {
                if input.fire {
                    // `Activate()` (the container's sound first)
                    ctx.sfx("MenuSelect", 0.6);
                    if !f.read_only && f.can_edit {
                        f.text = f.value.clone();
                        f.cursor = f.text.len();
                        f.caret_anim = 0.0;
                        f.active = true;
                    }
                    return None;
                }
            }
            Kind::Slider { cooldown, count, .. } => {
                if input.left_held || input.right_held {
                    if *cooldown >= 1.0 - (*count as f32 * 0.096) || input.left || input.right {
                        *cooldown = 0.0;
                        *count = (*count + 6).min(10);
                        ctx.sfx("MenuSelect", 0.6);
                        return Some(Event::Adjust(id, if input.left_held { -SLIDER_STEP } else { SLIDER_STEP }));
                    }
                    return None;
                }
                *count = 0;
            }
            _ => {}
        }
        if input.fire {
            ctx.sfx("MenuSelect", 0.6);
            return Some(Event::Activate(id));
        }
        None
    }

    fn layout_height(&self) -> f32 {
        self.children.iter().filter(|c| c.visible).map(|c| c.margin_top + c.height).sum()
    }

    /// Draws the rows in `bounds`; `custom` draws the section's own rows (`ctx`, the row, its bounds, selected,
    /// animation, char offset)
    pub fn draw(
        &mut self,
        ctx: &mut Ctx,
        bounds: Rect,
        char_offset: &mut i32,
        custom: &mut dyn FnMut(&mut Ctx, &Widget, Rect, &mut i32),
    ) {
        if self.scroll {
            self.draw_scroll(ctx, bounds, char_offset, custom);
            return;
        }
        let sel = self.selected;
        if self.spread {
            let count = self.children.iter().filter(|c| c.visible).count();
            if count > 0 {
                let initial = bounds.h * 0.35 / count as f32;
                let step = bounds.h * 0.9 / count as f32;
                let mut vi = 0;
                for i in 0..self.children.len() {
                    if !self.children[i].visible {
                        continue;
                    }
                    let h = self.children[i].height;
                    self.children[i].selected = i as i32 == sel;
                    let cy = bounds.y + initial + vi as f32 * step + self.children[i].margin_top;
                    let r = Rect { x: bounds.x, y: cy - LABEL_OFFSET, w: bounds.w, h };
                    draw_widget(ctx, &mut self.children[i], r, char_offset, custom);
                    vi += 1;
                }
            }
            return;
        }
        let total = self.layout_height();
        let mut y = bounds.y + (bounds.h - total) * 0.5;
        for i in 0..self.children.len() {
            if !self.children[i].visible {
                continue;
            }
            let h = self.children[i].height;
            self.children[i].selected = i as i32 == sel;
            y += self.children[i].margin_top;
            let r = Rect { x: bounds.x, y, w: bounds.w, h };
            draw_widget(ctx, &mut self.children[i], r, char_offset, custom);
            y += h;
        }
    }

    fn draw_scroll(
        &mut self,
        ctx: &mut Ctx,
        bounds: Rect,
        char_offset: &mut i32,
        custom: &mut dyn FnMut(&mut Ctx, &Widget, Rect, &mut i32),
    ) {
        self.band_top = bounds.y;
        self.available_height = bounds.h;
        let mut first_height = 0.0;
        let mut content = 0.0;
        for c in self.children.iter().filter(|c| c.visible) {
            if first_height <= 0.0 {
                first_height = c.height;
            }
            content += c.margin_top + c.height;
        }
        let padding = ctx.blend(self.content_padding * 0.25, self.content_padding);
        content += padding * 2.0;
        self.content_height = content;
        if self.available_height - self.content_height < 0.0 {
            self.scrollable = true;
            self.scroll_y = self.scroll_y.clamp(self.available_height - self.content_height, 0.0);
        } else {
            self.scrollable = false;
            self.scroll_y = (self.available_height - self.content_height) * 0.5;
        }
        if self.ensure_visible {
            self.ensure_visible = false;
            if self.scrollable && self.selected >= 0 && (self.selected as usize) < self.children.len() {
                let before: f32 = self.children[..self.selected as usize]
                    .iter()
                    .filter(|c| c.visible)
                    .map(|c| c.margin_top + c.height)
                    .sum();
                let desired = self.available_height * 0.5 - first_height * 0.5 - padding - before;
                self.scroll_y = desired.clamp(self.available_height - self.content_height, 0.0);
            }
        }
        let center_x = bounds.x + bounds.w * 0.5;
        let (top, bottom) = (bounds.y, bounds.y + bounds.h);
        let mut cy = top + padding + first_height * 0.5 + self.scroll_y;
        let sel = self.selected;
        for i in 0..self.children.len() {
            if !self.children[i].visible {
                continue;
            }
            let h = self.children[i].height;
            self.children[i].selected = i as i32 == sel;
            cy += self.children[i].margin_top;
            let r = Rect { x: bounds.x, y: cy - h * 0.5, w: bounds.w, h };
            if cy > top - 40.0 && cy < bottom + 40.0 {
                draw_widget(ctx, &mut self.children[i], r, char_offset, custom);
            } else {
                self.children[i].bounds = r;
            }
            cy += h;
        }
        if self.scrollable {
            if self.scroll_y < -0.5 {
                ctx.draw_menu_edge_glow(center_x, top);
            }
            if self.scroll_y > (self.available_height - self.content_height) + 0.5 {
                ctx.draw_menu_edge_glow(center_x, bottom);
            }
        }
    }

    /// `ScrollView::EnsureVisibleSelected()`
    fn ensure_visible_selected(&mut self) {
        if !self.scroll || !self.scrollable || self.selected < 0 || self.selected as usize >= self.children.len() {
            return;
        }
        let b = self.children[self.selected as usize].bounds;
        let pad = b.h * 0.5;
        let (top, bottom) = (self.band_top, self.band_top + self.available_height);
        if b.y - pad < top {
            self.scroll_y += top - (b.y - pad);
        } else if b.y + b.h + pad > bottom {
            self.scroll_y += bottom - (b.y + b.h + pad);
        }
    }
}

fn draw_widget(
    ctx: &mut Ctx,
    w: &mut Widget,
    bounds: Rect,
    char_offset: &mut i32,
    custom: &mut dyn FnMut(&mut Ctx, &Widget, Rect, &mut i32),
) {
    w.bounds = bounds;
    let cx = bounds.x + bounds.w * 0.5;
    match &w.kind {
        Kind::Item => {
            let y = bounds.y + bounds.h * 0.5;
            ctx.draw_menu_list_item(char_offset, &w.label, cx, y, w.selected, w.anim, false);
        }
        Kind::Choice { value, read_only, can_change, arrow_spacing } => {
            let y = bounds.y + LABEL_OFFSET - (w.height - bounds.h) * 0.5;
            ctx.draw_menu_list_item(char_offset, &w.label, cx, y, w.selected, w.anim, *read_only);
            let arrows = w.selected && !*read_only && *can_change;
            ctx.draw_menu_value(char_offset, value, cx, y + 22.0, w.selected, *read_only, arrows, w.anim, *arrow_spacing);
        }
        Kind::Slider { value, .. } => {
            let cy = bounds.y + LABEL_OFFSET - (70.0 - bounds.h) * 0.2;
            ctx.draw_menu_list_item(char_offset, &w.label, cx, cy, w.selected, w.anim, false);
            if w.selected {
                ctx.draw_menu_arrows(char_offset, cx, cy + 22.0, w.anim, 0.0);
            }
            let n = ((value * SLIDER_BLOCKS as f32).round() as i32).clamp(0, SLIDER_BLOCKS as i32) as usize;
            let st = Style::full(1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0);
            ctx.draw_string_shadow(
                &"|".repeat(SLIDER_BLOCKS),
                char_offset,
                cx - 66.0,
                cy + 24.0,
                FONT_SHADOW_LAYER + 2,
                Align::Left,
                Color::rgba(0.38, 0.37, 0.34, 0.34),
                st,
            );
            ctx.draw_string_shadow(
                &"|".repeat(n),
                char_offset,
                cx - 66.0,
                cy + 24.0,
                FONT_LAYER - 10,
                Align::Left,
                if w.selected { RANDOM_COLOR } else { DEFAULT_COLOR },
                st,
            );
        }
        Kind::Custom => custom(ctx, w, bounds, char_offset),
        Kind::Value { read_only, can_change, .. } => {
            let y = bounds.y + bounds.h * 0.5;
            ctx.draw_menu_list_item(char_offset, &w.label, cx, y, w.selected, w.anim, *read_only);
            if w.selected && !*read_only && *can_change {
                ctx.draw_menu_arrows(char_offset, cx, y + 22.0, w.anim, 0.0);
            }
            custom(ctx, w, bounds, char_offset);
        }
        Kind::Text(f) => {
            let y = bounds.y + LABEL_OFFSET;
            ctx.draw_menu_list_item(char_offset, &w.label, cx, y, w.selected, w.anim, f.read_only);
            let shown = if f.active { &f.text } else { &f.value };
            let (tw, _) = ctx.measure(shown, 0.8, 1.0);
            let c = if w.selected && f.active {
                Color::rgba(0.62, 0.44, 0.34, 0.5)
            } else if w.selected {
                Color::rgba(0.46, 0.46, 0.46, if f.read_only { 0.36 } else { 0.5 })
            } else if f.read_only {
                crate::font::TRANSPARENT_DEFAULT_COLOR
            } else {
                DEFAULT_COLOR
            };
            ctx.draw_string_shadow(shown, char_offset, cx, y + 22.0, FONT_LAYER - 10, Align::Center, c, Style::new(0.8));
            if w.selected && f.active {
                let (cw, _) = ctx.measure(&f.text[..f.cursor], 0.8, 1.0);
                let a = ((f.caret_anim * 0.1).sin() * 1.4).clamp(0.0, 0.8);
                ctx.draw_solid(cx - tw * 0.5 + cw + 1.0, y + 22.0 - 1.0, FONT_LAYER + 10, Align::Center, (1.0, 12.0), Color::rgba(1.0, 1.0, 1.0, a), true);
            }
        }
    }
}
