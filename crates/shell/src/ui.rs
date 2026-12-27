//! The controls. A view is a function that draws itself and says what can be clicked;
//! anything that has to move is declared here and carried out by the compositor.
use crate::state::*;
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub mod g {
    //! Glyphs of Segoe Fluent Icons.
    pub const SETTINGS: char = '\u{E713}';
    pub const SEARCH: char = '\u{E721}';
    pub const WIFI: [char; 5] = ['\u{EB5E}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    pub const ETHERNET: char = '\u{E839}';
    pub const OFFLINE: char = '\u{F384}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const POWER: char = '\u{E7E8}';
    pub const LOCK: char = '\u{E72E}';
    pub const MOON: char = '\u{E708}';
    pub const RESTART: char = '\u{E777}';
    pub const SIGN_OUT: char = '\u{F3B1}';
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const NEXT: char = '\u{F8AD}';
    pub const PREV: char = '\u{F8AC}';
    pub const BELL: char = '\u{EA8F}';
    pub const CALENDAR: char = '\u{E787}';
    pub const ADD: char = '\u{E710}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const DELETE: char = '\u{E74D}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const CLOSE: char = '\u{E711}';
    pub const CHECK: char = '\u{E73E}';
    pub const RIGHT: char = '\u{E76C}';
    pub const LEFT: char = '\u{E76B}';
    pub const DOWN: char = '\u{E70D}';
    pub const BACK: char = '\u{E72B}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const FILE: char = '\u{E8A5}';
    pub const GLOBE: char = '\u{E774}';
    pub const CALC: char = '\u{E8EF}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const CAMERA: char = '\u{E722}';
    pub const MIC: char = '\u{E720}';
    pub const SUN: char = '\u{E706}';
    pub const NIGHT: char = '\u{F08C}';
    pub const TIMER: char = '\u{E916}';
    pub const CLOCK: char = '\u{E823}';
    pub const CPU: char = '\u{E950}';
    pub const MEMORY: char = '\u{EEA0}';
    pub const DISK: char = '\u{EDA2}';
    pub const NETWORK: char = '\u{E968}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const SPEAKER: char = '\u{E7F5}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const MOUSE: char = '\u{E962}';
    pub const PHONE: char = '\u{E8EA}';
    pub const GAMEPAD: char = '\u{E7FC}';
    pub const PERSON: char = '\u{E77B}';
    pub const BRUSH: char = '\u{E771}';
    pub const APPS: char = '\u{E71D}';
    pub const INFO: char = '\u{E946}';
    pub const LINK: char = '\u{E71B}';
    pub const SHIELD: char = '\u{EA18}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const TEXT: char = '\u{E8D2}';
    pub const MORE: char = '\u{E712}';
    pub const LEAF: char = '\u{EC0A}';
    pub const SPEED: char = '\u{EC4A}';
    pub const CODE: char = '\u{E943}';
    pub const HOME: char = '\u{E80F}';
    pub const HIDE: char = '\u{ED1A}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const FOCUS: char = '\u{F272}';
    pub const TODO: char = '\u{E9D5}';
    pub const STASH: char = '\u{F0E3}';
    pub const BOLT: char = '\u{E945}';
    pub const HEART: char = '\u{EB52}';
    pub const SCREEN: char = '\u{E7F4}';
    pub const PLACE: char = '\u{E707}';
    pub const CAST: char = '\u{EC15}';
    pub const PICKER: char = '\u{EF3C}';
    pub const ACCESS: char = '\u{E776}';
    pub const EDIT: char = '\u{E70F}';
    pub const KEY: char = '\u{E8D7}';
    pub const STOP: char = '\u{E71A}';
    pub const BATTERY: [char; 11] = ['\u{E850}', '\u{E851}', '\u{E852}', '\u{E853}', '\u{E854}', '\u{E855}', '\u{E856}', '\u{E857}', '\u{E858}', '\u{E859}', '\u{E83F}'];
    pub const CHARGING: [char; 11] = ['\u{E85A}', '\u{E85B}', '\u{E85C}', '\u{E85D}', '\u{E85E}', '\u{E85F}', '\u{E860}', '\u{E861}', '\u{E862}', '\u{E83E}', '\u{EA93}'];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Toggle(bool),
    Radio(bool),
    Slider,
    Field,
}

#[derive(Clone)]
pub struct Spot {
    pub r: Rect,
    pub act: Act,
    /// Right click.
    pub alt: Act,
    /// For screen readers.
    pub label: String,
    /// What it shows at the moment, also for them; may change while the button is held.
    pub detail: String,
    pub role: Role,
    /// Corner radius of the hover highlight; `None`: no highlight.
    pub glow: Option<f32>,
    /// A slider's value.
    pub value: f32,
    /// Shown in a bubble while hovering.
    pub tip: Option<String>,
    /// Can be dragged along the bar.
    pub drag: Option<String>,
    /// Something of the stash that can be dragged into other programs.
    pub take: Option<u64>,
    /// The sprite that gives way when this is pressed.
    pub pic: Option<String>,
}

/// A picture that keeps its identity between redraws, so it can glide to its new place.
#[derive(Clone)]
pub struct Sprite {
    pub key: String,
    pub r: Rect,
    pub draw: Drawn,
    /// Grows when the pointer comes near.
    pub magnify: bool,
}
#[derive(Clone)]
pub enum Drawn {
    /// An app on its tile, and whether the theme is dark.
    Icon(Rc<Bitmap>, bool),
    /// Name to take a letter from while there is no icon.
    Letter(String, bool),
    Dot(Color),
    /// The mark of Start.
    Mark,
}
impl PartialEq for Drawn {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Drawn::Icon(a, x), Drawn::Icon(b, y)) => Rc::ptr_eq(a, b) && x == y,
            (Drawn::Letter(a, x), Drawn::Letter(b, y)) => a == b && x == y,
            (Drawn::Dot(a), Drawn::Dot(b)) => a == b,
            (Drawn::Mark, Drawn::Mark) => true,
            _ => false,
        }
    }
}

/// Everything a view declares besides what it paints.
#[derive(Default, Clone)]
pub struct Out {
    pub spots: Vec<Spot>,
    /// Where the scrolled part goes and how tall it is.
    pub body: Option<(Rect, f32)>,
    pub caret: Option<Rect>,
    /// The selection frame; it glides between places.
    pub ring: Option<(Rect, f32)>,
    pub sprites: Vec<Sprite>,
    pub wave: Option<(Rect, Color)>,
    pub thumbs: Vec<(isize, Rect)>,
    /// Text too long for its place: it scrolls by.
    pub marquee: Option<(Rect, String, TextStyle)>,
    /// Text fields: where the text starts, how wide it is, its size.
    pub edits: Vec<(Field, Rect, f32)>,
}

pub struct Ui<'a, 'p> {
    pub p: &'a mut Painter<'p>,
    pub st: &'a State,
    pub c: Palette,
    pub out: Out,
    pub ctx: Ctx,
}

/// What depends on the screen the view is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    /// How many app buttons fit in the bar.
    pub apps: usize,
    /// How much longer the volume slider makes its island; 0 while it is not out.
    pub slider: f32,
    pub monitor: isize,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Normal,
    Quiet,
}

impl<'a, 'p> Ui<'a, 'p> {
    pub fn new(p: &'a mut Painter<'p>, st: &'a State, ctx: Ctx) -> Self {
        Ui { p, st, c: st.pal, out: Out::default(), ctx }
    }
    pub fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
        TextStyle { size, weight, align, color, wrap: false }
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Left));
    }
    pub fn center(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Center));
    }
    pub fn right(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Right));
    }
    /// Wrapped text. Returns its height.
    pub fn para(&self, s: &str, r: Rect, size: f32, color: Color) -> f32 {
        let h = self.p.shared().measure(s, size, 400, Some(r.w)).1;
        self.p.text(s, rect(r.x, r.y, r.w, h.min(r.h) + 1.0), TextStyle { size, weight: 400, align: Align::Left, color, wrap: true });
        h
    }
    pub fn card(&self, r: Rect) {
        self.p.fill(r, 16.0, self.c.card);
    }
    /// Make an area clickable.
    pub fn spot(&mut self, r: Rect, label: &str, glow: f32, act: Act) -> &mut Spot {
        self.out.spots.push(Spot {
            r,
            act,
            alt: Act::None,
            label: label.into(),
            detail: String::new(),
            role: Role::Button,
            glow: Some(glow),
            value: 0.0,
            tip: None,
            drag: None,
            take: None,
            pic: None,
        });
        self.out.spots.last_mut().unwrap()
    }
    pub fn icon_button(&mut self, r: Rect, glyph: char, label: &str, act: Act) -> &mut Spot {
        self.p.icon(glyph, r, 15.0, self.c.dim);
        self.spot(r, label, r.h / 2.0, act)
    }
    pub fn button(&mut self, r: Rect, glyph: Option<char>, label: &str, kind: Kind, act: Act) -> &mut Spot {
        let (bg, fg) = match kind {
            Kind::Primary => (self.c.accent, self.c.on_accent),
            Kind::Normal => (self.c.track, self.c.text),
            Kind::Quiet => (Color::BLACK.alpha(0.0), self.c.dim),
        };
        let q = (r.h / 2.0).min(14.0);
        self.p.fill(r, q, bg);
        match glyph {
            Some(gl) if label.is_empty() => self.p.icon(gl, r, 14.0, fg),
            Some(gl) => {
                let w = self.p.measure(label, 13.0, 600) + 22.0;
                let mut row = r.center(w.min(r.w - 12.0), r.h);
                self.p.icon(gl, row.cut_left(16.0), 14.0, fg);
                row.cut_left(6.0);
                self.text(label, row, 13.0, 600, fg);
            }
            None => self.center(label, r.inset(8.0, 0.0), 13.0, 600, fg),
        }
        self.spot(r, label, q, act)
    }
    /// The whole row is interactive. Padding positions only the switch itself.
    pub fn toggle(&mut self, r: Rect, pad: f32, radius: f32, on: bool, label: &str, act: Act) {
        self.draw_toggle(r, pad, on);
        self.spot(r, label, radius, act).role = Role::Toggle(on);
    }
    fn draw_toggle(&self, r: Rect, pad: f32, on: bool) {
        let t = rect(r.right() - pad - 42.0, r.cy() - 12.0, 42.0, 24.0);
        self.p.fill(t, 12.0, if on { self.c.accent } else { self.c.track });
        let x = if on { t.right() - 12.0 } else { t.x + 12.0 };
        self.p.circle(x, t.cy(), 8.5, if on { self.c.on_accent } else { self.c.dim });
    }
    /// A thick slider with an icon inside.
    pub fn slider(&mut self, r: Rect, value: f32, glyph: Option<char>, label: &str, slide: Slide) {
        let v = value.clamp(0.0, 1.0);
        let q = r.h / 2.0;
        self.p.fill(r, q, self.c.track);
        let fill = rect(r.x, r.y, (r.h + (r.w - r.h) * v).max(r.h), r.h);
        self.p.fill(fill, q, self.c.accent);
        if let Some(gl) = glyph {
            self.p.icon(gl, rect(r.x, r.y, r.h, r.h), (r.h * 0.44).min(17.0), self.c.on_accent);
        }
        let s = self.spot(r, label, q, Act::Slide(slide));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
    pub fn segments(&mut self, r: Rect, items: &[(String, bool, Act)]) {
        self.p.fill(r, 12.0, self.c.well);
        let cells = r.inset(3.0, 3.0).columns(items.len(), 3.0);
        for ((label, on, act), cell) in items.iter().zip(cells) {
            if *on {
                self.p.fill(cell, 9.5, self.c.raised);
            }
            self.center(label, cell.inset(4.0, 0.0), 12.5, if *on { 600 } else { 400 }, if *on { self.c.text } else { self.c.dim });
            let s = self.spot(cell, label, 9.5, act.clone());
            s.role = Role::Radio(*on);
        }
    }
    pub fn field(&mut self, r: Rect, f: Field, placeholder: &str, glyph: Option<char>, size: f32) {
        let on = self.st.field == Some(f);
        self.p.fill(r, (r.h / 2.0).min(14.0), if on { self.c.raised } else { self.c.well });
        let mut a = r.inset(14.0, 0.0);
        if let Some(gl) = glyph {
            self.p.icon(gl, a.cut_left(18.0), 15.0, self.c.dim);
            a.cut_left(8.0);
        }
        let s = self.spot(r, placeholder, 14.0, Act::Field(f));
        s.role = Role::Field;
        s.glow = None;
        self.edit(a, f, placeholder, size);
    }
    /// The text of a field, its selection and caret.
    pub fn edit(&mut self, a: Rect, f: Field, placeholder: &str, size: f32) {
        let empty = Default::default();
        let t = self.st.drafts.get(&f).unwrap_or(&empty);
        let on = self.st.field == Some(f);
        let secret = f == Field::WifiPassword;
        let mask = |s: String| if secret { "•".repeat(s.chars().count()) } else { s };
        let shown = mask(t.text.clone());
        if shown.is_empty() {
            self.text(placeholder, a, size, 400, self.c.faint);
        }
        let x = |at: usize| self.p.measure(&mask(t.before(at)), size, 400);
        let caret = x(t.caret);
        let marked = t.selection();
        let marked = (marked.0 != marked.1).then(|| (x(marked.0), x(marked.1)));
        // Keep the caret in view.
        let shift = (caret - a.w + 4.0).max(0.0);
        self.out.edits.push((f, rect(a.x - shift, a.y, a.w + shift, a.h), size));
        self.p.clip(a.inset(-1.0, 0.0));
        if let Some((l, r)) = marked.filter(|_| on) {
            self.p.fill(rect(a.x + l - shift, a.cy() - size * 0.75, r - l, size * 1.5), 4.0, self.c.accent.alpha(0.35));
        }
        if !shown.is_empty() {
            self.text(&shown, rect(a.x - shift, a.y, a.w + shift + 1000.0, a.h), size, 400, self.c.text);
        }
        self.p.unclip();
        if on {
            self.out.caret = Some(rect(a.x + caret - shift, a.cy() - size * 0.7, 1.6, size * 1.4));
        }
    }
    /// Draw an app or file picture, or its first letter until it arrives.
    pub fn picture(&self, i: &IconRef, r: Rect) {
        // Out of sight there is no need to load anything either.
        if !self.p.sees(r) {
            return;
        }
        match i {
            IconRef::Glyph(gl) => self.p.icon(*gl, r, r.h * 0.56, self.c.text),
            IconRef::App(k) | IconRef::File(k) => match self.st.icon(k) {
                Some(b) => self.p.image_fit(&b, r, 1.0),
                None => letter(self.p, &self.c, &self.st.app_name(k), r),
            },
        }
    }
    /// Who a notification is from: their picture with the app in the corner, or just the app.
    pub fn sender(&self, n: &smooth_platform::notify::Note, r: Rect) {
        let app = if n.aumid.is_empty() { IconRef::Glyph(g::BELL) } else { IconRef::App(self.st.sender(n)) };
        match n.face.as_ref().filter(|_| self.p.sees(r)).and_then(|f| Some((self.st.icon(&format!("{}{}", crate::icons::FACE, f.path))?, f.round))) {
            Some((b, round)) => {
                self.p.image(&b, r, if round { r.h / 2.0 } else { r.h * 0.26 }, 1.0);
                if !n.aumid.is_empty() {
                    let s = (r.h * 0.5).round();
                    self.picture(&app, rect(r.right() - s + 3.0, r.bottom() - s + 3.0, s, s));
                }
            }
            None => self.picture(&app, r),
        }
    }
    pub fn empty(&self, r: Rect, glyph: char, title: &str, sub: &str) {
        let a = r.center(r.w - 40.0, 78.0);
        self.p.icon(glyph, rect(a.x, a.y, a.w, 26.0), 22.0, self.c.faint);
        self.center(title, rect(a.x, a.y + 32.0, a.w, 20.0), 13.0, 600, self.c.dim);
        self.center(sub, rect(a.x, a.y + 52.0, a.w, 18.0), 12.0, 400, self.c.faint);
    }
}

pub fn letter(p: &Painter, c: &Palette, name: &str, r: Rect) {
    p.fill(r, r.h * 0.26, c.track);
    let l: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
    p.text(&l, r, Ui::style(r.h * 0.5, 600, c.dim, Align::Center));
}

/// Around the tile of an app, for its shadow.
pub const TILE_ROOM: f32 = 2.0;
/// How round its corners are, as a part of its side.
const TILE_ROUND: f32 = 0.235;
/// The part of a tile that a logo without one of its own takes up.
const LOGO: f32 = 0.76;
/// Of a tile, from top to bottom.
const DARK_TILE: [u32; 2] = [0x4a4a50, 0x26262a];
const LIGHT_TILE: [u32; 2] = [0xffffff, 0xe4e5ea];

/// How an icon goes with a tile.
#[derive(Debug, PartialEq)]
enum Face {
    /// It is one already, that wide as a part of the picture.
    Own(f32),
    /// The same, of one colour, with a logo that would touch the edge: the colour, and the size the whole picture gets, as a part of the tile.
    Tight(Color, f32),
    /// It lies on one, a dark one if so.
    Loose(bool),
}

fn face(b: &Bitmap, dark: bool) -> Face {
    let (w, h) = (b.w as usize, b.h as usize);
    let px = b.bgra.as_chunks::<4>().0;
    let (mut x0, mut y0, mut x1, mut y1, mut sum) = (w, h, 0, 0, 0u64);
    // How much there is to see of it, and how much of that stands out from the tile.
    let (mut all, mut clear) = (0u32, 0u32);
    let ground = if dark { 0x38 } else { 0xf2 };
    for (i, q) in px.iter().enumerate() {
        sum += q[3] as u64;
        if q[3] > 24 {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if q[3] > 128 {
            all += 1;
            clear += q[..3].iter().any(|v| (*v as i32 * 255 / q[3] as i32 - ground).abs() > 46) as u32;
        }
    }
    if all == 0 {
        return Face::Loose(dark);
    }
    let (cw, ch) = (x1 - x0, y1 - y0);
    // A square with round corners fills 95 % of its outline, a circle 79 %.
    if cw.abs_diff(ch) * 16 <= cw.max(ch) && sum as f32 / 255.0 > 0.88 * (cw * ch) as f32 {
        let side = cw.min(ch);
        return match tight(px, w, (x0, y0), side) {
            Some((col, wide)) => Face::Tight(col, LOGO / wide * w.max(h) as f32),
            None => Face::Own(side as f32 / w.max(h) as f32),
        };
    }
    // A black logo would be lost on a dark tile, and a white one on a light tile.
    Face::Loose(dark == (clear * 8 >= all))
}

/// The colour of a tile and the width of what is on it, in pixels, if that nearly reaches the edge.
fn tight(px: &[[u8; 4]], w: usize, at: (usize, usize), side: usize) -> Option<(Color, f32)> {
    let get = |x: usize, y: usize| px[(at.1 + y) * w + at.0 + x];
    let near = |a: [u8; 4], b: [u8; 4]| a[3] > 200 && a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 24);
    let (e, last) = (side / 10, side - 1);
    let col = get(e, e);
    if side < 16 || col[3] < 250 || ![(last - e, e), (e, last - e), (last - e, last - e)].iter().all(|(x, y)| near(get(*x, *y), col)) {
        return None;
    }
    // The colour has to go on along the edges, or this is a picture in a frame.
    let edge = side / 24 + 1;
    let along = side / 4..side - side / 4;
    let plain = along.clone().flat_map(|i| [(i, edge), (i, last - edge), (edge, i), (last - edge, i)]).filter(|(x, y)| near(get(*x, *y), col)).count();
    if plain < along.len() {
        return None;
    }
    // From the middle to the farthest thing on it. The soft pixels of round corners do not count.
    let far = (0..side * side).map(|i| (i % side, i / side)).filter(|(x, y)| get(*x, *y)[3] == 255 && !near(get(*x, *y), col)).map(|(x, y)| x.max(last - x).max(y).max(last - y) + 1).max()?;
    let wide = (2 * far - side) as f32;
    (wide > side as f32 * 0.9).then(|| (smooth_core::color::rgb(u32::from_be_bytes([0, col[2], col[1], col[0]])), wide))
}

fn tile(p: &Painter, a: Rect, dark: bool) {
    let q = a.h * TILE_ROUND;
    for (grow, down, alpha) in [(1.4, 0.6, 0.06), (0.8, 0.7, 0.09), (0.2, 0.8, 0.13)] {
        p.fill(a.inset(-grow, -grow).offset(0.0, down), q + grow, Color::BLACK.alpha(if dark { alpha * 1.5 } else { alpha }));
    }
    let [top, bottom] = if dark { DARK_TILE } else { LIGHT_TILE }.map(smooth_core::color::rgb);
    p.fill_gradient(a, q, &[(0.0, top), (1.0, bottom)], false);
}
/// A fine line of light along the edge.
fn tile_rim(p: &Painter, a: Rect, dark: bool) {
    p.stroke(a, a.h * TILE_ROUND, 0.7, if dark { Color::WHITE.alpha(0.18) } else { Color::BLACK.alpha(0.08) });
}

pub fn draw_sprite(p: &Painter, c: &Palette, d: &Drawn, r: Rect) {
    match d {
        Drawn::Icon(b, dark) => {
            let a = r.inset(TILE_ROOM, TILE_ROOM);
            match face(b, *dark) {
                Face::Own(part) => {
                    tile(p, a, *dark);
                    // A little too large, so that its soft edge is cut off as well.
                    p.image_zoomed(b, a, a.h * TILE_ROUND, 1.0, 1.03 / part);
                    tile_rim(p, a, *dark);
                }
                Face::Tight(col, part) => {
                    tile(p, a, *dark);
                    p.fill(a, a.h * TILE_ROUND, col);
                    p.image_fit(b, a.center(a.w * part, a.h * part), 1.0);
                    tile_rim(p, a, *dark);
                }
                Face::Loose(dark) => {
                    tile(p, a, dark);
                    p.image_fit(b, a.center(a.w * LOGO, a.h * LOGO), 1.0);
                    tile_rim(p, a, dark);
                }
            }
        }
        Drawn::Letter(n, dark) => {
            let a = r.inset(TILE_ROOM, TILE_ROOM);
            tile(p, a, *dark);
            tile_rim(p, a, *dark);
            let l: String = n.chars().next().unwrap_or('?').to_uppercase().collect();
            p.text(&l, a, Ui::style(a.h * 0.5, 600, c.dim, Align::Center));
        }
        Drawn::Dot(col) => p.fill(r, r.h / 2.0, *col),
        // Four drops around a point.
        Drawn::Mark => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let s = r.h * 0.285;
                let q = rect(r.cx() + if dx < 0.0 { -s - 1.0 } else { 1.0 }, r.cy() + if dy < 0.0 { -s - 1.0 } else { 1.0 }, s, s);
                p.fill(q, s * 0.38, if dx * dy > 0.0 { c.accent } else { c.accent.mix(c.text, 0.55) });
            }
        }
    }
}

/// `1,5 GB` style, short.
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    let (v, u) = match n {
        n if n >= 1e12 => (n / 1099511627776.0, "TB"),
        n if n >= 1e9 => (n / 1073741824.0, "GB"),
        n if n >= 1e6 => (n / 1048576.0, "MB"),
        _ => (n / 1024.0, "KB"),
    };
    let s = if v >= 100.0 || u == "KB" { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {u}", if smooth_core::i18n::polish() { s.replace('.', ",") } else { s })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// An icon the way the bar gets it, of one colour wherever `f` says so.
    fn icon(col: [u8; 3], f: impl Fn(f32, f32) -> bool) -> Rc<Bitmap> {
        let n = 64;
        let bgra = (0..n * n).flat_map(|i| if f((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) { [col[0], col[1], col[2], 255] } else { [0; 4] }).collect();
        let p = smooth_platform::image::neat(smooth_platform::image::Pixels { w: n as u32, h: n as u32, bgra });
        Bitmap::new(p.w, p.h, p.bgra)
    }
    fn disc(x: f32, y: f32) -> bool {
        (x - 32.0).hypot(y - 32.0) < 30.0
    }
    const BLUE: [u8; 3] = [220, 120, 20];

    #[test]
    fn a_tile_of_its_own_is_used_and_a_logo_gets_one() {
        let Face::Own(part) = face(&icon(BLUE, |_, _| true), true) else { panic!("a tile") };
        assert!((0.86..0.92).contains(&part), "{part}");
        // Round corners of its own and wide margins.
        let round = icon(BLUE, |x, y| ((x - 32.0).abs() - 10.0).max(0.0).hypot(((y - 32.0).abs() - 10.0).max(0.0)) < 10.0);
        assert!(matches!(face(&round, false), Face::Own(_)));
        assert_eq!(face(&icon(BLUE, disc), true), Face::Loose(true));
        assert_eq!(face(&icon(BLUE, disc), false), Face::Loose(false));
        // A folder is solid, but not square.
        assert_eq!(face(&icon(BLUE, |_, y| (10.0..54.0).contains(&y)), true), Face::Loose(true));
        assert_eq!(face(&icon(BLUE, |_, _| false), true), Face::Loose(true));
    }
    #[test]
    fn a_logo_keeps_off_the_edge_of_its_tile() {
        let on_blue = |f: &dyn Fn(f32, f32) -> bool| {
            let n = 64;
            let bgra = (0..n * n).flat_map(|i| if f((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) { [255; 4] } else { [220, 120, 20, 255] }).collect();
            Bitmap::new(n as u32, n as u32, bgra)
        };
        let Face::Tight(col, part) = face(&on_blue(&|x, y| (x - 32.0).hypot(y - 32.0) < 31.0), true) else { panic!("it touches the edge") };
        assert_eq!(col, smooth_core::color::rgb(0x1478dc));
        assert!((0.75..0.82).contains(&part), "{part}");
        assert_eq!(face(&on_blue(&|x, y| (x - 32.0).hypot(y - 32.0) < 20.0), true), Face::Own(1.0));
        // A frame belongs to the picture.
        assert_eq!(face(&on_blue(&|x, y| x.min(y).min(64.0 - x).min(64.0 - y) < 5.0), true), Face::Own(1.0));
    }
    #[test]
    fn a_logo_never_gets_lost_on_its_tile() {
        assert_eq!(face(&icon([10; 3], disc), true), Face::Loose(false));
        assert_eq!(face(&icon([10; 3], disc), false), Face::Loose(false));
        assert_eq!(face(&icon([250; 3], disc), false), Face::Loose(true));
        assert_eq!(face(&icon([250; 3], disc), true), Face::Loose(true));
    }
    #[test]
    fn icons_are_painted_anew_when_the_theme_changes() {
        let b = icon(BLUE, disc);
        assert!(Drawn::Icon(b.clone(), true) == Drawn::Icon(b.clone(), true));
        assert!(Drawn::Icon(b.clone(), true) != Drawn::Icon(b, false));
        assert!(Drawn::Letter("a".into(), true) != Drawn::Letter("a".into(), false));
    }
}
