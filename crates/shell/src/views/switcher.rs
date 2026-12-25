//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::rect;

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;

/// Columns and tile size for `n` windows on this screen.
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD);
    let tile = |cols: usize| (room.0 / cols as f32).min(330.0).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // As big as possible while everything fits. Several ways to do that: rather wide than tall, and full rows.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let wide = cols as f32 * most / (rows as f32 * (most / 1.6 + HEAD));
        (wide / 2.2).ln().abs() + 0.3 * (cols * rows - n) as f32
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) > most - 0.5).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    (cols, most, most / 1.6 + HEAD)
}

/// What fits the words typed so far. Without any only the first few tabs that are awake: the rest would make everything tiny.
pub fn fitting(st: &State, all: &[Goal]) -> Vec<Goal> {
    const TABS: usize = 8;
    let q = st.draft(Field::Filter).trim();
    let fits = |g: &Goal| {
        let Some(title) = st.goal_title(*g) else { return false };
        if q.is_empty() {
            return !st.asleep(*g);
        }
        let app = st.owner.get(&g.win).map(|o| st.app_name(o)).unwrap_or_default();
        smooth_core::search::score(q, &app).max(smooth_core::search::score(q, title)).is_some()
    };
    let (tabs, mut all): (Vec<Goal>, Vec<Goal>) = all.iter().copied().filter(fits).partition(|g| g.tab.is_some());
    all.extend(tabs.into_iter().take(if q.is_empty() { TABS } else { usize::MAX }));
    all
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.len();
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    if n == 0 {
        return (380.0, 130.0 + filter);
    }
    let (cols, w, h) = grid(n, ctx);
    ((cols as f32 * w + 2.0 * PAD).max(260.0), n.div_ceil(cols) as f32 * h + 2.0 * PAD + filter)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if !st.draft(Field::Filter).is_empty() {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    if st.switch.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    let (cols, w, h) = grid(st.switch.len(), ui.ctx);
    let left = a.cx() - cols as f32 * w / 2.0;
    for (i, goal) in st.switch.iter().enumerate() {
        let Some(win) = st.wins.iter().find(|x| x.hwnd == goal.win) else { continue };
        let Some(title) = st.goal_title(*goal) else { continue };
        let id = st.owner.get(&goal.win).cloned().unwrap_or_default();
        let r = rect(left + (i % cols) as f32 * w, a.y + (i / cols) as f32 * h, w, h).inset(4.0, 4.0);
        let on = i == st.selected;
        if on {
            ui.out.ring = Some((r, 16.0));
        }
        let s = ui.spot(r, title, 16.0, goal.tab.map_or(Act::Window(goal.win), |t| Act::Page(goal.win, t)));
        s.role = Role::Radio(on);
        s.glow = None;
        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
        t.cut_left(7.0);
        if i < 9 {
            ui.center(&(i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
        }
        ui.text(title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        ui.p.fill(shot, 11.0, c.card);
        // Of a tab that is not showing there is no picture.
        if win.minimized || goal.tab.is_some() {
            ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
        } else {
            ui.out.thumbs.push((goal.win, shot));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { apps: 0, slider: 0.0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn a_tab_that_shows_is_its_window() {
        use smooth_platform::{tabs::Tab, wins::Win};
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false };
        let mut st = State::new(Default::default(), look);
        let tab = |title: &str, on| Tab { title: title.into(), on, asleep: title == "Maps" };
        for (hwnd, title) in [(1, "Notes"), (2, "News - Edge")] {
            st.wins.push(Win { hwnd, title: title.into(), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: 1 });
        }
        st.tabs.insert(2, vec![tab("Mail", false), tab("News", true), tab("Maps", false)]);
        // Of a window that has been closed since.
        st.tabs.insert(3, vec![tab("Gone", false)]);
        let other = st.other_tabs();
        assert_eq!(other, [Goal { win: 2, tab: Some(0) }, Goal { win: 2, tab: Some(2) }]);
        assert_eq!((st.goal_title(other[1]), st.goal_title(Goal::window(1))), (Some("Maps"), Some("Notes")));
        assert_eq!((st.goal_title(Goal { win: 2, tab: Some(9) }), st.goal_title(Goal::window(3))), (None, None));
        // One that sleeps is not in the way, but it is found.
        let all = [Goal::window(1), other[0], other[1], Goal::window(2)];
        assert_eq!(fitting(&st, &all), [Goal::window(1), Goal::window(2), other[0]]);
        st.drafts.entry(Field::Filter).or_default().insert("maps");
        assert_eq!(fitting(&st, &all), [other[1]]);
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { apps: 10, slider: 0.0, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 3));
    }
}
