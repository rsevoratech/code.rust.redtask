//! What Care has found: a number on the bar, a word in the pill, and the panel where it is dealt with.
use super::bar::utc;
use crate::state::*;
use crate::ui::*;
use smooth_core::care::{Big, Deed, Kind as Left, Need, Server};
use smooth_core::config::Island;
use smooth_core::date::{minutes, span};
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};

const PAD: f32 = 18.0;
const HEAD: f32 = 34.0;
const WELL: f32 = 84.0;
const NEED: f32 = 118.0;
/// One of the names under what is to be deleted.
const NAME: f32 = 18.0;
const LINE: f32 = 46.0;
const SECTION: f32 = 30.0;
/// As many of its deeds as are of interest.
const DEEDS: usize = 6;

/// A need in two short lines.
pub fn words(n: &Need) -> (String, String) {
    let list = |v: Vec<&str>| v.join(", ");
    match n {
        Need::Memory { free, total, top, .. } => {
            let sub = format!("{} / {} {}", bytes(*free), bytes(*total), tr("free"));
            (tr("Memory is nearly full").into(), if top.is_empty() { sub } else { format!("{sub} · {}", list(top.iter().map(|t| t.0.as_str()).collect())) })
        }
        Need::Drive { letter, free } => (tr("{} is nearly full").replace("{}", &format!("{letter}:")), format!("{} {}", bytes(*free), tr("free"))),
        Need::Server { server, quiet } => (tr("{} is not being used").replace("{}", server.name()), format!("{} · {}", about(server), tr("nobody for {}").replace("{}", &span(*quiet)))),
        Need::Pile(p) => (tr("{} of old temporary files").replace("{}", &bytes(p.bytes)), format!("{} · {}", p.name, tr("yours to decide"))),
        Need::Big { files, bytes: b, .. } => {
            (format!("{} · {}", plural(files.len() as u64, "large file", "large files", ["duży plik", "duże pliki", "dużych plików"]), bytes(*b)), tr("Films, archives and installers").into())
        }
        Need::Leftovers { count, bytes: b, .. } => (
            tr("{} left behind by programs").replace("{}", &bytes(*b)),
            plural(*count as u64, "old test browser or temporary file", "old test browsers and temporary files", ["stary plik tymczasowy", "stare pliki tymczasowe", "starych plików tymczasowych"]),
        ),
    }
}
fn about(s: &Server) -> String {
    format!("{} · {}", s.tool, bytes(s.memory))
}
/// What was done, and how much that was.
pub fn done(d: &Deed) -> (String, String) {
    match d {
        Deed::Cleaned { kind: Left::Browser, count, bytes: b } => (
            plural(*count as u64, "old test browser deleted", "old test browsers deleted", ["usunięta przeglądarka testowa", "usunięte przeglądarki testowe", "usuniętych przeglądarek testowych"]),
            bytes(*b),
        ),
        Deed::Cleaned { kind: Left::Loose, count, bytes: b } => {
            (plural(*count as u64, "temporary file deleted", "temporary files deleted", ["usunięty plik tymczasowy", "usunięte pliki tymczasowe", "usuniętych plików tymczasowych"]), bytes(*b))
        }
        Deed::Stopped { name, memory } => (tr("{} stopped").replace("{}", name), bytes(*memory)),
        Deed::Moved { count: 0, .. } => (tr("Nothing was moved").into(), String::new()),
        Deed::Moved { count, bytes: b, to, .. } => {
            (format!("{} {to}:", plural(*count as u64, "file moved to", "files moved to", ["plik przeniesiony na", "pliki przeniesione na", "plików przeniesionych na"])), bytes(*b))
        }
    }
}
/// What there is to add to that.
pub fn remark(d: &Deed) -> String {
    match d {
        Deed::Moved { left, .. } if *left > 0 => {
            plural(*left as u64, "stayed where it was", "stayed where they were", ["został na swoim miejscu", "zostały na swoim miejscu", "zostało na swoim miejscu"])
        }
        _ => String::new(),
    }
}
/// How things are, in a few words.
pub fn summary(st: &State) -> String {
    match st.care.needs.len() {
        _ if st.care.looked.is_none() => tr("Not checked yet").into(),
        0 => tr("All is well").into(),
        n => plural(n as u64, "thing needs you", "things need you", ["sprawa czeka na ciebie", "sprawy czekają na ciebie", "spraw czeka na ciebie"]),
    }
}
/// The colour of the heart.
pub fn colour(st: &State) -> smooth_core::color::Color {
    match &st.care {
        k if k.looked.is_none() => st.pal.dim,
        k if k.needs.is_empty() => st.pal.good,
        k if k.needs.iter().any(|n| n.urgent()) => st.pal.bad,
        _ => st.pal.warn,
    }
}

fn soon(st: &State) -> impl Iterator<Item = &(Server, i64)> {
    st.care.soon.iter().filter(|_| st.cfg.care.by_itself)
}
fn deeds(st: &State) -> impl Iterator<Item = &(i64, Deed)> {
    st.care.diary.deeds.iter().rev().take(DEEDS)
}
/// What would be deleted or moved, line by line. Nobody should have to say yes to a mere number.
fn names(n: &Need) -> Vec<(String, String)> {
    let (count, mut v, last): (usize, Vec<_>, _) = match n {
        Need::Leftovers { count, top, .. } => (*count, top.iter().map(|(name, b)| (name.clone(), bytes(*b))).collect(), tr("Deleted for good, not into the recycle bin")),
        Need::Big { files, .. } => {
            let name = |f: &Big| format!("{}\\{}", f.place, f.path.file_name().unwrap_or_default().to_string_lossy());
            (files.len(), files.iter().take(5).map(|f| (name(f), bytes(f.bytes))).collect(), "")
        }
        _ => return vec![],
    };
    let more = count.saturating_sub(v.len());
    let more = if more > 0 { tr("and {} more").replace("{}", &more.to_string()) } else { String::new() };
    let last = [more.as_str(), last].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    if !last.is_empty() {
        v.push((last, String::new()));
    }
    v
}
fn need_height(n: &Need) -> f32 {
    let lines = names(n).len();
    NEED + if lines > 0 { lines as f32 * NAME + 4.0 } else { 0.0 }
}
fn height(st: &State) -> f32 {
    let lines = soon(st).count() + deeds(st).count();
    let needs = &st.care.needs;
    (if needs.is_empty() { WELL } else { needs.iter().map(need_height).sum() }) + if lines > 0 { SECTION + lines as f32 * LINE } else { 0.0 }
}
pub fn size(st: &State, max: f32) -> (f32, f32) {
    (404.0, (PAD * 2.0 + HEAD + height(st)).min(max).min(640.0))
}

pub fn draw(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut h = a.cut_top(HEAD);
    h.h = 24.0;
    for (glyph, label, act) in [(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Care))), (g::RESTART, tr("Check again"), Act::Care(Chore::Look))] {
        ui.icon_button(h.cut_right(30.0).center(30.0, 30.0), glyph, label, act);
    }
    let w = ui.p.measure(tr("Care"), 15.0, 600) + 9.0;
    ui.text(tr("Care"), h.cut_left(w), 15.0, 600, c.text);
    let state = match (st.care.busy, st.care.looked) {
        (Some(Busy::Looking), _) => tr("looking…").into(),
        (Some(Busy::Cleaning), _) => tr("deleting…").into(),
        (Some(Busy::Moving(v)), _) => format!("{} {}", tr("moving…"), super::bar::percent(v)),
        (None, Some(t)) => format!("{} {}", tr("looked at"), st.clock(minutes(t + st.now - utc(st)))),
        (None, None) => String::new(),
    };
    ui.text(&state, rect(h.x, h.y + 1.0, h.w, h.h), 12.5, 400, c.faint);
    ui.out.body = Some((a, height(st)));
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if st.care.needs.is_empty() {
        let r = a.cut_top(WELL);
        let r = rect(r.x, r.y, r.w, r.h - 10.0);
        ui.card(r);
        let mut q = r.inset(18.0, 0.0);
        ui.p.icon(g::HEART, q.cut_left(28.0), 26.0, colour(st));
        q.cut_left(16.0);
        ui.text(&summary(st), rect(q.x, q.cy() - 20.0, q.w, 20.0), 14.0, 600, c.text);
        let sub = if st.care.looked.is_none() { tr("This takes a moment") } else { tr("Nothing needs you") };
        ui.text(sub, rect(q.x, q.cy() + 1.0, q.w, 18.0), 12.5, 400, c.dim);
    }
    for n in &st.care.needs {
        let r = a.cut_top(need_height(n));
        need(ui, rect(r.x, r.y, r.w, r.h - 10.0), n);
    }
    if soon(st).next().is_none() && deeds(st).next().is_none() {
        return;
    }
    let mut h = a.cut_top(SECTION);
    h.h -= 4.0;
    let freed = st.care.diary.freed();
    if freed > 0 {
        let t = format!("{} {}", bytes(freed), tr("freed in 30 days"));
        let w = ui.p.measure(&t, 12.0, 400) + 4.0;
        ui.right(&t, h.cut_right(w), 12.0, 400, c.faint);
    }
    ui.text(tr("Taken care of"), h, 12.5, 600, c.dim);
    for (s, left) in soon(st) {
        let mut r = a.cut_top(LINE);
        ui.p.icon(g::CLOCK, r.cut_left(24.0), 15.0, c.dim);
        r.cut_left(8.0);
        let label = tr("Keep");
        let w = ui.p.measure(label, 13.0, 600) + 28.0;
        ui.button(r.cut_right(w).center(w, 30.0), None, label, Kind::Normal, Act::Care(Chore::Keep(s.id))).detail = s.name().into();
        r.cut_right(10.0);
        two(ui, r, &tr("{} is not being used").replace("{}", s.name()), &format!("{} · {}", about(s), tr("stops in {}").replace("{}", &span(*left))));
    }
    for (at, d) in deeds(st) {
        let mut r = a.cut_top(LINE);
        ui.p.icon(g::CHECK, r.cut_left(24.0), 14.0, c.good);
        r.cut_left(8.0);
        let (what, much) = done(d);
        ui.right(&much, r.cut_right(74.0), 12.5, 600, c.dim);
        let mut sub = super::home::ago(st, *at);
        let more = remark(d);
        if !more.is_empty() {
            sub = format!("{more} · {sub}");
        }
        two(ui, r, &what, &sub);
    }
}
fn two(ui: &Ui, r: Rect, title: &str, sub: &str) {
    ui.text(title, rect(r.x, r.cy() - 19.0, r.w, 19.0), 13.0, 400, ui.c.text);
    ui.text(sub, rect(r.x, r.cy(), r.w, 17.0), 12.0, 400, ui.c.faint);
}

/// What it is, and what can be done about it.
fn need(ui: &mut Ui, r: Rect, n: &Need) {
    let c = ui.c;
    ui.card(r);
    let mut q = r.inset(16.0, 13.0);
    let (title, sub) = words(n);
    let mut t = q.cut_top(20.0);
    ui.p.circle(t.x + 4.0, t.cy(), 4.0, if n.urgent() { c.bad } else { c.warn });
    t.cut_left(17.0);
    ui.text(&title, t, 13.5, 600, c.text);
    let mut s = q.cut_top(20.0);
    s.cut_left(17.0);
    ui.text(&sub, s, 12.5, 400, c.dim);
    let list = names(n);
    if !list.is_empty() {
        q.cut_top(4.0);
    }
    for (name, much) in &list {
        let mut l = q.cut_top(NAME);
        l.cut_left(17.0);
        if !much.is_empty() {
            ui.right(much, l.cut_right(70.0), 12.0, 400, c.dim);
        }
        ui.text(name, l, 12.0, 400, if much.is_empty() { c.faint } else { c.text });
    }
    q.cut_top(10.0);
    q.cut_left(17.0);
    if let (Need::Big { .. }, Some(Busy::Moving(v))) = (n, ui.st.care.busy) {
        let b = rect(q.x, q.y + 12.0, q.w, 7.0);
        ui.p.fill(b, 3.5, c.track);
        ui.p.fill(rect(b.x, b.y, (b.w * v).max(7.0), b.h), 3.5, c.accent);
        return;
    }
    let later = (tr("Not now").to_string(), Act::Care(Chore::Later(n.key())));
    let (first, second) = match n {
        Need::Memory { .. } => ((tr("Show").into(), Act::Open(What::Widget(Island::Memory))), later),
        Need::Drive { .. } => ((tr("Free up space").into(), Act::Url("ms-settings:storagesense".into())), later),
        Need::Server { server, .. } => ((tr("Stop").into(), Act::Care(Chore::Stop(server.id))), (tr("Keep").into(), Act::Care(Chore::Keep(server.id)))),
        // Never opened: it could be a program.
        Need::Pile(p) => ((tr("Show in folder").into(), Act::Reveal(p.path.to_string_lossy().into_owned())), later),
        Need::Big { files, bytes, to } => ((format!("{} {to}:", tr("Move to")), Act::Care(Chore::Move(files.len(), *bytes, *to))), later),
        Need::Leftovers { count, bytes, .. } if ui.st.care.sure.is_some() => ((tr("Delete for good?").into(), Act::Care(Chore::Clean(*count, *bytes))), later),
        Need::Leftovers { .. } => ((tr("Delete").into(), Act::Care(Chore::Ask)), later),
    };
    // It does one thing after the other, so these have to wait.
    let waits = ui.st.care.busy.is_some() && matches!(n, Need::Big { .. } | Need::Leftovers { .. });
    for ((label, act), kind) in [(first, Kind::Primary), (second, Kind::Normal)] {
        let w = ui.p.measure(&label, 13.0, 600) + 32.0;
        let r = q.cut_left(w).center(w, 32.0);
        if waits && kind == Kind::Primary {
            ui.p.fill(r, 14.0, c.track);
            ui.center(&label, r, 13.0, 600, c.faint);
        } else {
            ui.button(r, None, &label, kind, act).detail = title.clone();
        }
        q.cut_left(8.0);
    }
}
