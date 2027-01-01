//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::Effect;
use crate::gfx::{Gfx, Layer};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan, TypedEventHandler};
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    near: CompositionNineGridBrush,
    far: CompositionNineGridBrush,
    scale: f32,
    strength: f32,
}

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32) -> Result<GlassStyle> {
        let nine = |s: Shade| -> Result<CompositionNineGridBrush> {
            let inset = ((s.reach + CORNER) * scale).round();
            let n = inset as u32 * 2 + 2;
            let px = shadow_pixels(n, scale, s, strength);
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            let nine = gfx.compositor.CreateNineGridBrush()?;
            nine.SetInsets(inset)?;
            nine.SetSource(layer.brush())?;
            Ok(nine)
        };
        Ok(GlassStyle { backdrop, near: nine(NEAR)?, far: nine(FAR)?, scale, strength })
    }
}

/// One of the two shadows, in units of the interface.
#[derive(Clone, Copy)]
struct Shade {
    /// From the edge of the glass to where nothing is left of it.
    reach: f32,
    /// How far down it falls.
    drop: f32,
    /// How dark it is at the edge.
    dark: f32,
}
/// Under everything. The islands lie a few pixels above the edge of the screen and as far from each other, so it is
/// over before it gets there: nothing is cut off, and between two islands it does not add up to a black gap.
const NEAR: Shade = Shade { reach: 9.0, drop: 2.0, dark: 0.26 };
/// Only under what is large: a panel floats higher than an island. It comes as the glass grows.
const FAR: Shade = Shade { reach: 44.0, drop: 12.0, dark: 0.34 };
/// From this height on `FAR` begins to show, and over so many more it comes out fully.
const RISES: (f32, f32) = (64.0, 180.0);
const CORNER: f32 = 20.0;
/// How dark the line around the glass is. It keeps light glass apart from a light wallpaper.
const HAIRLINE: f32 = 0.20;

impl Shade {
    /// How dark it is this far outside of its own shape.
    fn at(self, d: f32) -> f32 {
        // Falls off like a blurred edge, without the visible end of a straight line.
        let t = (d / self.reach).clamp(0.0, 1.0);
        self.dark * (1.0 - t).powi(2) * (1.0 - t * t)
    }
}

fn shadow_pixels(n: u32, scale: f32, s: Shade, strength: f32) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let (edge, corner) = (half - s.reach * scale, CORNER * scale);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let a = (s.at(d / scale) * strength).clamp(0.0, 1.0);
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    near: SpriteVisual,
    far: SpriteVisual,
    /// The light line inside the edge, and the dark one around it.
    rim: ShapeVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    fade_until: Cell<Option<Instant>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
    /// It hangs at the top of the screen, with a curve on either side.
    docked: Cell<bool>,
    flares: RefCell<Vec<Layer>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];
/// How far glass that hangs at the top of the screen goes on above it, so that nobody sees round corners there, and how
/// wide the curve is that leads from the edge of the screen into its sides.
const CAP: f32 = 64.0;
pub const FLARE: f32 = 12.0;

const POS: &HSTRING = h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay - g.c, 0)");
const SIZE: &HSTRING = h!("Vector2(g.w, g.h + g.c)");

/// The colour of glass at the top of the screen.
pub fn hanging(p: &Palette) -> Color {
    if p.dark {
        Color { r: 0.03, g: 0.03, b: 0.04, a: 1.0 }
    } else {
        Color { a: 1.0, ..p.solid }
    }
}

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay"), h!("c")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        // `c` is what goes on above the screen; 0 for glass that floats.
        let pos2 = expr(h!("Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay - g.c)"))?;
        let pos3 = expr(POS)?;
        let size = expr(SIZE)?;
        let radius = expr(h!("Vector2(Min(g.r, g.h / 2), Min(g.r, g.h / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let (near, far) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let (backdrop, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&backdrop, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Min(g.r, g.h / 2) - 0.5, Min(g.r, g.h / 2) - 0.5)"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;
        let around = c.CreateRoundedRectangleGeometry()?;
        around.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax - 0.5, g.py - g.h * g.ay - 0.5)"))?)?;
        around.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w + 1, g.h + 1)"))?)?;
        around.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Min(g.r, g.h / 2) + 0.5, Min(g.r, g.h / 2) + 0.5)"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&around)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&far)?;
        kids.InsertAtTop(&near)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            near,
            far,
            rim,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            fade_until: Cell::new(None),
            frost: RefCell::new(None),
            docked: Cell::new(false),
            flares: RefCell::new(vec![]),
        })
    }

    /// Hang it at the top of the screen. Call it before `style`.
    pub fn dock(&self) -> Result<()> {
        self.docked.set(true);
        self.rim.SetIsVisible(false)
    }
    /// What glass at the top of the screen is made of: one plain colour, as if it were a part of the frame.
    fn hang(&self, col: Color, scale: f32) -> Result<()> {
        self.props.InsertScalar(h!("c"), (CAP * scale).round())?;
        self.backdrop.SetBrush(&self.gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        self.tint.SetIsVisible(false)?;
        let q = (FLARE * scale).round();
        let kids = self.root.Children()?;
        for f in self.flares.borrow_mut().drain(..) {
            kids.Remove(&f.visual)?;
        }
        for left in [true, false] {
            let l = self.gfx.layer()?;
            // One pixel lies on the glass itself, so that no light comes through between them.
            l.paint(q + 1.0, q, 1.0, |p| {
                let (centre, seam) = if left { (0.0, q) } else { (q + 1.0, 0.0) };
                p.arc(centre, q, q * 1.5, q, 0.0, 1.0, col);
                p.fill(rect(seam, 0.0, 1.0, q), 0.0, col);
            })?;
            let x = if left { format!("g.px - g.w * g.ax - {q}") } else { "g.px + g.w * (1 - g.ax) - 1".into() };
            l.visual.StartAnimation(h!("Offset"), &self.expr(&HSTRING::from(format!("Vector3({x}, g.py - g.h * g.ay, 0)")))?)?;
            kids.InsertAbove(&l.visual, &self.near)?;
            self.flares.borrow_mut().push(l);
        }
        Ok(())
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    pub fn style(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        let c = &self.gfx.compositor;
        match &s.backdrop {
            Backdrop::Live => {
                // Raw blur washes colours out; put some life back.
                let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 });
                let brush = c.CreateEffectFactory(&fx)?.CreateBrush()?;
                brush.SetSourceParameter(h!("behind"), &c.CreateHostBackdropBrush()?)?;
                self.backdrop.SetBrush(&brush)?;
            }
            Backdrop::Wallpaper(b) => self.backdrop.SetBrush(b)?,
            Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live);
            if live {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, (20.0 * s.scale).round()))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if matches!(s.backdrop, Backdrop::Wallpaper(_)) && !self.docked.get() {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(POS)?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(SIZE)?)?;
        }
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.tint.0))?)?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.tint.1))?)?;
        self.tint.SetBrush(&tint)?;

        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.rim))?)?;
        rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.rim.alpha(p.rim.a * 0.3)))?)?;
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&rim)?;

        let line = c.CreateColorBrushWithColor(ui_color(Color { a: HAIRLINE * s.strength, ..Color::BLACK }))?;
        self.rim.Shapes()?.GetAt(1)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&line)?;

        for (v, brush, shade) in [(&self.near, &s.near, NEAR), (&self.far, &s.far, FAR)] {
            v.SetBrush(brush)?;
            let (r, down) = ((shade.reach * s.scale).round(), (shade.drop * s.scale).round());
            v.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - g.c - {r} + {down}, 0)")))?)?;
            v.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + g.c + {})", r * 2.0, r * 2.0)))?)?;
        }
        if self.docked.get() {
            self.hang(hanging(p), s.scale)?;
        }
        let (from, over) = (RISES.0 * s.scale, RISES.1 * s.scale);
        self.far.StartAnimation(h!("Opacity"), &expr(&HSTRING::from(format!("Clamp((g.h - {from}) / {over}, 0, 1)")))?)
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        Ok(())
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        let y = if self.docked.get() { r.y } else { r.cy() };
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: y, Z: 0.0 })?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        zoom(&self.root, None, 0.96, time)
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Windows 10 goes on drawing frame after frame, and wakes this thread for each, as long as an animation is attached
/// to anything, even when it ended long ago. With this on, `run` takes them off when they are over.
pub static TIDY: AtomicBool = AtomicBool::new(false);
thread_local! {
    /// What is attached to what, each with a number of its own.
    static RUNNING: RefCell<Vec<(u64, CompositionObject, HSTRING)>> = const { RefCell::new(vec![]) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

/// Start an animation that ends by itself.
pub fn run(o: &impl Interface, name: &HSTRING, a: &impl Interface) -> Result<()> {
    let (o, a): (CompositionObject, CompositionAnimation) = (o.cast()?, a.cast()?);
    if !TIDY.load(Relaxed) {
        return o.StartAnimation(name, &a);
    }
    // Only the compositor knows when it is over. It may begin long after this, on a computer that is busy, and what is
    // taken off before that stays where it was: an island would never come out.
    let me = COUNT.get() + 1;
    COUNT.set(me);
    let batch = o.Compositor()?.CreateScopedBatch(CompositionBatchTypes::Animation)?;
    batch.Completed(&TypedEventHandler::new(move |_, _| {
        over(me);
        Ok(())
    }))?;
    let started = o.StartAnimation(name, &a);
    batch.End()?;
    started?;
    RUNNING.with_borrow_mut(|r| {
        // It takes the place of the one before, whose end is no longer of interest.
        r.retain(|x| x.1 != o || x.2 != *name);
        r.push((me, o, name.clone()));
    });
    Ok(())
}
/// Take it off, unless another one has taken its place. What it moved stays where it is.
fn over(it: u64) {
    let done = RUNNING.with_borrow_mut(|r| r.iter().position(|x| x.0 == it).map(|i| r.swap_remove(i)));
    if let Some((_, o, name)) = done {
        let _ = o.StopAnimation(&name);
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(&single(from)?)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            run(props, name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    run(&v, h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| run(&v, n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    run(&o, name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    // A spring without a way to go would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to)) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    run(&o, name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_of_an_island_ends_before_the_screen_does() {
        // What the shell leaves free below and between islands.
        const FREE: f32 = 8.0;
        assert!(NEAR.at(FREE - NEAR.drop) < 0.02, "cut off at the edge: {}", NEAR.at(FREE - NEAR.drop));
        assert!(NEAR.at(FREE / 2.0) * 2.0 < NEAR.dark / 2.0, "two neighbours make a dark gap");
        assert!(RISES.0 > 46.0, "an island has the small one only");
        for s in [NEAR, FAR] {
            assert_eq!((s.at(-5.0), s.at(s.reach), s.at(s.reach + 9.0)), (s.dark, 0.0, 0.0));
            assert!((0..100).all(|i| s.at(i as f32 / 100.0 * s.reach) >= s.at((i + 1) as f32 / 100.0 * s.reach)));
        }
    }
}
