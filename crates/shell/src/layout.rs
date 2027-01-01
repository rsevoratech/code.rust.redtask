//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Edge, Island};
use smooth_core::layout::{fit_apps, grow, row, stretch, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`, and makes `ctx.slider` as
/// long as there is room for.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let order = &st.cfg.bar.order;
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    // It comes out over the finished row: nothing leaves the bar for it.
    let slider = std::mem::take(&mut ctx.slider);
    let there = |i: &&Island| match i {
        Island::Spotify => st.spotify_shows(),
        Island::Top => false,
        _ => true,
    };
    let mut items: Vec<_> = order.iter().filter(there).map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // The apps take what the others leave.
    let n = st.tasks.len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, room) = (10.0 + bar::SLOT, ctx.w - MARGIN * 2.0 - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    let mut placed = row(&items, ctx.w, GAP);
    let (hung, grown) = (grown.filter(|g| g.0 == Island::Top), grown.filter(|g| g.0 != Island::Top));
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
    } else if slider > 0.0 {
        ctx.slider = stretch(&mut placed, Island::Volume, slider, bar::SLIDER_MIN, ctx.w, MARGIN);
    }
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::size(st, sh, *ctx, Island::Pill).1,
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    let mut all: Vec<_> = placed.into_iter().map(place).collect();
    if st.notch() {
        // At the top, in the middle, and the others know nothing of it.
        let (w, h) = hung.map_or_else(|| bar::size(st, sh, *ctx, Island::Top), |g| g.1);
        all.push((Island::Top, rect(((ctx.w - w) / 2.0).round(), 0.0, w, h)));
    }
    all
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    // Whatever belongs to the island at the top goes below it.
    let y = if st.cfg.bar.edge == Edge::Bottom && !(st.notch() && from.cy() < ctx.h / 2.0) { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false };
        let mut st = State::new(Default::default(), look);
        st.cfg.bar.notch = false;
        (Ctx { apps: 0, slider: 0.0, monitor: 0, w, h }, st)
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn an_island_hangs_at_the_top_and_the_bar_stays_as_it_is() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            let (mut ctx, mut st) = screen(w, h);
            let without = islands(&st, &sh, &mut ctx, None);
            st.cfg.bar.notch = true;
            let rest = |v: &[(Island, Rect)]| v.iter().filter(|i| i.0 != Island::Top).copied().collect::<Vec<_>>();
            let closed = islands(&st, &sh, &mut ctx, None);
            let open = islands(&st, &sh, &mut ctx, Some((Island::Top, (470.0, 220.0))));
            for v in [&closed, &open] {
                let r = v.iter().find(|i| i.0 == Island::Top).unwrap().1;
                assert!(r.y == 0.0 && (r.cx() - w / 2.0).abs() <= 1.0 && r.bottom() < h, "{r:?}");
            }
            // The bar does not move for it, and the pill is where it always was.
            let bar = rest(&closed);
            assert_eq!((&bar, &bar), (&rest(&open), &without));
            assert!(bar.iter().any(|i| i.0 == Island::Pill));
            // What belongs to it opens below, what belongs to the bar above.
            let top = closed.iter().find(|i| i.0 == Island::Top).unwrap().1;
            assert!(above(&st, ctx, top, (300.0, 200.0), 10.0).y > top.bottom());
            assert!(above(&st, ctx, bar[0].1, (300.0, 200.0), 10.0).bottom() < bar[0].1.y);
            // With the bar at the top there is no room for it.
            st.cfg.bar.edge = Edge::Top;
            assert!(!islands(&st, &sh, &mut ctx, None).iter().any(|i| i.0 == Island::Top));
        }
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        st.cfg.bar.order = Island::ALL.to_vec();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn the_slider_comes_out_beside_the_speaker() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        for (order, w) in [(vec![Island::Volume, Island::Pill, Island::Apps], 2560.0), (vec![Island::Status, Island::Pill, Island::Apps, Island::Volume], 1536.0)] {
            st.cfg.bar.order = order;
            let mut ctx = screen(w, 900.0).0;
            let place = |v: &[(Island, Rect)]| v.iter().find(|x| x.0 == Island::Volume).unwrap().1;
            let closed = place(&islands(&st, &sh, &mut ctx, None));
            ctx.slider = bar::SLIDER;
            let open = place(&islands(&st, &sh, &mut ctx, None));
            assert_eq!((open.x, open.w, ctx.slider), (closed.x, closed.w + bar::SLIDER, bar::SLIDER));
            // Drawn as wide as it was given room for.
            assert_eq!(bar::size(&st, &sh, ctx, Island::Volume).0, open.w);
            // An open panel needs the room itself.
            islands(&st, &sh, &mut ctx, Some((Island::Pill, (456.0, 700.0))));
            assert_eq!(ctx.slider, 0.0);
        }
    }
    #[test]
    fn spotify_has_an_island_while_it_has_a_song_or_always() {
        let sh = shared();
        let (mut ctx, mut st) = screen(2560.0, 1440.0);
        st.cfg.bar.order = vec![Island::Pill, Island::Apps, Island::Spotify];
        let has = |st: &State, ctx: &mut Ctx| islands(st, &sh, ctx, None).iter().any(|i| i.0 == Island::Spotify);
        assert!(!has(&st, &mut ctx));
        st.cfg.bar.spotify_always = true;
        assert!(!has(&st, &mut ctx), "there is no Spotify to open");
        let task = |id: &str| smooth_core::tasks::Task { id: id.into(), ..Default::default() };
        st.tasks.push(task("Spotify.exe"));
        assert!(has(&st, &mut ctx));
        st.cfg.bar.spotify_always = false;
        assert!(!has(&st, &mut ctx));
        st.spotify = Some(smooth_platform::media::Track {
            app: "Spotify.exe".into(),
            title: "A".into(),
            artist: String::new(),
            cover: None,
            playing: false,
            position: 0.0,
            duration: 0.0,
            at: std::time::Instant::now(),
            can_next: true,
            can_prev: false,
            can_seek: false,
            sources: 1,
        });
        assert!(has(&st, &mut ctx));
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
