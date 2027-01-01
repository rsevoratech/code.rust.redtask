//! The island at the top of the screen, pointed at: the day, the song, the light and the volume.
use super::bar::{battery_glyph, music_color, net_glyph, percent, volume_glyph};
use super::quick::brightness;
use crate::state::*;
use crate::ui::*;
use smooth_core::date::{countdown, minutes, Date};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};
use smooth_platform::media::Cmd;

const W: f32 = 470.0;
const PAD: f32 = 20.0;
const HEAD: f32 = 26.0;
const SONG: f32 = 64.0;
const LINE: f32 = 16.0;
const SLIDER: f32 = 32.0;
const GAP: f32 = 10.0;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let song = st.track.as_ref().map_or(0.0, |t| SONG + GAP + 4.0 + if t.duration > 0.0 { LINE + GAP } else { 0.0 });
    let light = if brightness(st, ctx).is_some() { SLIDER + GAP } else { 0.0 };
    (W.min(ctx.w - 2.0 * PAD), 10.0 + HEAD + GAP + song + light + SLIDER + 18.0)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, 0.0);
    a.cut_top(10.0);
    let mut h = a.cut_top(HEAD);
    let clock = st.clock(minutes(st.now));
    let w = ui.p.measure(&clock, 13.5, 600).ceil() + 12.0;
    ui.text(&clock, h.cut_left(w), 13.5, 600, c.text);
    if let Some(b) = &st.battery {
        let s = format!("{}%", b.percent);
        let w = ui.p.measure(&s, 12.5, 400).ceil() + 8.0;
        ui.right(&s, h.cut_right(w), 12.5, 400, c.dim);
        ui.p.icon(battery_glyph(b), h.cut_right(22.0), 17.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
        h.cut_right(6.0);
    }
    if st.net.bluetooth == Some(true) {
        ui.p.icon(g::BLUETOOTH, h.cut_right(20.0), 14.0, c.text);
        h.cut_right(4.0);
    }
    ui.p.icon(net_glyph(st), h.cut_right(20.0), 15.0, c.text);
    ui.text(&smooth_core::i18n::long_date(Date::of(st.now)), h, 12.5, 400, c.dim);
    a.cut_top(GAP);

    if st.track.is_some() {
        song(ui, &mut a);
    }
    if let Some(s) = brightness(st, ui.ctx) {
        slider(ui, a.cut_top(SLIDER), s.level, g::SUN, tr("Brightness"), Slide::Brightness(s.monitor));
        a.cut_top(GAP);
    }
    let r = a.cut_top(SLIDER);
    slider(ui, r, if st.sound.muted { 0.0 } else { st.sound.volume }, volume_glyph(st), tr("Volume"), Slide::Volume);
    ui.spot(rect(r.x, r.y, r.h, r.h), if st.sound.muted { tr("Unmute") } else { tr("Mute") }, r.h / 2.0, Act::Mute);
}

/// Plain, with the number on it; on a frame without glass the colour of the wallpaper would be loud.
fn slider(ui: &mut Ui, r: Rect, v: f32, glyph: char, label: &str, s: Slide) {
    let c = ui.c;
    let (v, q) = (v.clamp(0.0, 1.0), r.h / 2.0);
    let edge = r.x + r.h + (r.w - r.h) * v;
    ui.p.fill(r, q, c.track);
    ui.p.fill(rect(r.x, r.y, edge - r.x, r.h), q, c.text);
    let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
    ui.p.icon(glyph, rect(r.x, r.y, r.h, r.h), 15.0, ink);
    let number = rect(r.right() - 58.0, r.y, 44.0, r.h);
    ui.right(&percent(v), number, 12.5, 400, if edge > number.cx() + 8.0 { ink } else { c.text });
    let s = ui.spot(r, label, q, Act::Slide(s));
    s.role = Role::Slider;
    s.glow = None;
    s.value = v;
}

fn song(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let mut row = a.cut_top(SONG);
    let cover = row.cut_left(SONG);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 14.0, 1.0),
        None => {
            ui.p.fill(cover, 14.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), cover.center(34.0, 34.0));
        }
    }
    row.cut_left(14.0);
    let keys = row.cut_right(134.0);
    row.cut_right(10.0);
    ui.text(&t.title, rect(row.x, row.cy() - 21.0, row.w, 22.0), 15.0, 600, c.text);
    ui.text(if t.artist.is_empty() { tr("Unknown artist") } else { &t.artist }, rect(row.x, row.cy() + 2.0, row.w, 18.0), 12.5, 400, c.dim);
    let key = |x: f32, d: f32| rect(keys.x + x - d / 2.0, keys.cy() - d / 2.0, d, d);
    let (prev, play, next) = (key(17.0, 34.0), key(67.0, 42.0), key(117.0, 34.0));
    if t.can_prev {
        ui.p.fill(prev, 17.0, c.card);
        ui.icon_button(prev, g::PREV, tr("Previous"), Act::Media(Cmd::Prev));
    }
    ui.p.circle(play.cx(), play.cy(), 21.0, c.text);
    let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
    ui.p.icon(if t.playing { g::PAUSE } else { g::PLAY }, play, 16.0, ink);
    ui.spot(play, if t.playing { tr("Pause") } else { tr("Play") }, 21.0, Act::Media(Cmd::Toggle));
    if t.can_next {
        ui.p.fill(next, 17.0, c.card);
        ui.icon_button(next, g::NEXT, tr("Next"), Act::Media(Cmd::Next));
    }
    a.cut_top(GAP);
    if t.duration > 0.0 {
        let mut line = a.cut_top(LINE);
        let now = t.now();
        ui.text(&countdown(now as i64), line.cut_left(42.0), 11.5, 400, c.dim);
        ui.right(&countdown(t.duration as i64), line.cut_right(42.0), 11.5, 400, c.dim);
        let (tint, v) = (music_color(st), ((now / t.duration) as f32).clamp(0.0, 1.0));
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, tint);
        if t.can_seek {
            ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
        }
        a.cut_top(GAP);
    }
    a.cut_top(4.0);
}
