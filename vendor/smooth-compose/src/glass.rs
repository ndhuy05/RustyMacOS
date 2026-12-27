//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::Effect;
use crate::gfx::Gfx;
use crate::live::{Bell, Look, Make, Scene, Shade};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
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

/// The line around bent glass, from top to bottom. It shines where the edge faces up or down.
const LIT: [(f32, f32); 8] = [(0.0, 1.0), (0.1, 0.46), (0.2, 0.13), (0.31, 0.02), (0.69, 0.02), (0.8, 0.13), (0.9, 0.46), (1.0, 1.0)];
/// A dark one just outside, strongest at the sides, which catch no light.
const DARK: [(f32, f32); 6] = [(0.0, 0.0), (0.1, 0.07), (0.31, 0.28), (0.69, 0.28), (0.9, 0.07), (1.0, 0.0)];

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    /// What is behind the window, bent. A picture placed like the wallpaper.
    Lens(CompositionBrush, Arc<Scene>),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    pub shadow: CompositionNineGridBrush,
    pub shadow_reach: f32,
}

impl GlassStyle {
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, strength: f32) -> Result<GlassStyle> {
        let (reach, corner) = ((34.0 * scale).round(), (22.0 * scale).round());
        let inset = reach + corner;
        let n = (inset * 2.0) as u32 + 2;
        let px = shadow_pixels(n, reach, corner, strength);
        let layer = gfx.layer()?;
        layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
        layer.stretch()?;
        let nine = gfx.compositor.CreateNineGridBrush()?;
        nine.SetInsets(inset)?;
        nine.SetSource(layer.brush())?;
        Ok(GlassStyle { backdrop, shadow: nine, shadow_reach: reach })
    }
}

fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            // A wide soft fall-off plus a tight contact shadow.
            let soft = (1.0 - (d / reach + 0.12).clamp(0.0, 1.0)).powi(3) * 0.62;
            let tight = (1.0 - (d / (reach * 0.22)).clamp(0.0, 1.0)).powi(2) * 0.30;
            let a = ((soft + tight) * strength).clamp(0.0, 1.0);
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Part {
    /// Cut to its shape by the compositor.
    Lens(Look),
    Card(Look),
    Shade(Shade),
}
/// Something to be painted for a piece of glass.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Pane {
    pub shape: Shape,
    pub part: Part,
}

/// What another thread needs to know of a piece of glass.
pub(crate) struct Body {
    values: [Animated; 5],
    anchor: (f32, f32),
    visible: bool,
    fade_until: Option<Instant>,
    look: Look,
    cards: Vec<(Shape, Look)>,
    /// The shadow of the cards, once nothing but they is glass.
    apart: Option<Shade>,
    ends: Option<Ends>,
    pub(crate) bell: Option<Bell>,
}
/// Left and right end of glass whose width is a formula of its owner's.
type Ends = Box<dyn Fn(Instant) -> (f32, f32) + Send>;

impl Body {
    fn shape(&self, now: Instant) -> Shape {
        let [px, py, w, h, r] = self.values.map(|v| v.value(now));
        let (ax, ay) = self.anchor;
        let (x, w) = match &self.ends {
            Some(f) => {
                let (l, r) = f(now);
                (l, r - l)
            }
            None => (px - w * ax, w),
        };
        Shape { rect: rect(x, py - h * ay, w, h), radius: r }
    }
    pub(crate) fn seen(&self, now: Instant) -> Vec<Pane> {
        if !self.visible && self.fade_until.is_none_or(|t| now >= t) {
            return vec![];
        }
        let Some(shade) = self.apart else { return vec![Pane { shape: self.shape(now), part: Part::Lens(self.look) }] };
        let cards = self.cards(now);
        let Some(all) = around(&cards) else { return vec![] };
        std::iter::once(Pane { shape: Shape { rect: all, radius: 0.0 }, part: Part::Shade(shade) }).chain(cards.into_iter().map(|(shape, l)| Pane { shape, part: Part::Card(l) })).collect()
    }
    /// The cards that can be seen. Those that reach down to the end of the glass grow with it.
    fn cards(&self, now: Instant) -> Vec<(Shape, Look)> {
        let [_, y, _, h, _] = self.values.map(|v| v.target());
        let end = y + h * (1.0 - self.anchor.1);
        let low = self.shape(now).rect.bottom();
        let grown = |&(s, l): &(Shape, Look)| {
            let h = if (s.rect.bottom() - end).abs() < 1.5 { low - s.rect.y } else { s.rect.h };
            (Shape { rect: Rect { h, ..s.rect }, ..s }, l)
        };
        self.cards.iter().map(grown).filter(|c| c.0.rect.h >= 1.0).collect()
    }
}
/// The smallest box that holds all of them.
fn around(cards: &[(Shape, Look)]) -> Option<Rect> {
    let join = |a: Rect, b: Rect| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
    };
    cards.iter().map(|c| c.0.rect).reduce(join)
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    pub props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    rim: ShapeVisual,
    /// Shows the cards and what is around them, once they are `apart`.
    veil: RefCell<Option<Visual>>,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    body: Arc<Mutex<Body>>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, g.h / 2), Min(g.r, g.h / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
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
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax - 0.5, g.py - g.h * g.ay - 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w + 1, g.h + 1)"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Min(g.r, g.h / 2) + 0.5, Min(g.r, g.h / 2) + 0.5)"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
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
            shadow,
            rim,
            veil: RefCell::new(None),
            content,
            above,
            body: Arc::new(Mutex::new(Body {
                values: [Animated::new(0.0); 5],
                anchor: (0.0, 0.0),
                visible: false,
                fade_until: None,
                look: Make::Dock.look(false, 0.5, 1.0),
                cards: vec![],
                apart: None,
                ends: None,
                bell: None,
            })),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            frost: RefCell::new(None),
        })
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
    fn body(&self) -> std::sync::MutexGuard<'_, Body> {
        self.body.lock().unwrap()
    }
    /// For an owner who drives `px` and `w` with a formula of its own: the same one, for others.
    pub fn follow(&self, ends: impl Fn(Instant) -> (f32, f32) + Send + 'static) {
        self.body().ends = Some(Box::new(ends));
    }
    /// Have it painted in its new place at once. It would be anyway, but a frame late.
    pub fn hurry(&self) {
        if let Some(b) = self.body().bell {
            b.ring();
        }
    }
    /// Its owner slides it off the screen, or back. There it need not be painted.
    pub fn away(&self, yes: bool) {
        self.seen(!yes, yes.then(|| Instant::now() + Duration::from_millis(600)));
        self.hurry();
    }
    /// What it is made of while it is bent and in one piece.
    pub fn look(&self, l: Look) {
        self.body().look = l;
        self.hurry();
    }
    /// What it is made of once it is `apart`.
    pub fn cards(&self, all: Vec<(Shape, Look)>) -> Result<()> {
        if self.body().cards == all {
            return Ok(());
        }
        self.body().cards = all;
        self.hurry();
        self.trim()
    }
    /// Nothing but its cards is glass. They and their shadow are shown in `below`. For bent glass,
    /// after `style`.
    pub fn apart(&self, below: &ContainerVisual, shade: Shade) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.SetBrush(&self.backdrop.Brush()?)?;
        v.SetSize(self.rim.Size()?)?;
        v.SetIsVisible(false)?;
        below.Children()?.InsertAtTop(&v)?;
        self.veil.replace(Some(v.cast()?));
        self.body().apart = Some(shade);
        for v in [&self.backdrop, &self.tint, &self.shadow] {
            v.SetIsVisible(false)?;
        }
        self.rim.SetIsVisible(false)
    }
    pub fn is_apart(&self) -> bool {
        self.body().apart.is_some()
    }
    /// The picture of the screen has other glass in it as well.
    fn trim(&self) -> Result<()> {
        let b = self.body();
        let (Some(v), Some(shade)) = (&*self.veil.borrow(), b.apart) else { return Ok(()) };
        // Room for where they are going and for where they still are.
        let cards: Vec<_> = b.cards.iter().copied().chain(b.cards(Instant::now())).collect();
        let Some(a) = around(&cards).map(|r| shade.area(r)) else { return Ok(()) };
        let all = v.Size()?;
        v.SetClip(&self.gfx.compositor.CreateInsetClipWithInsets(a.x, a.y, all.X - a.right(), all.Y - a.bottom())?)
    }
    /// All that comes and goes with it.
    fn whole(&self) -> Vec<Visual> {
        self.root.cast().into_iter().chain(self.veil.borrow().clone()).collect()
    }
    /// For glass without a shadow.
    pub fn flat(&self) -> Result<()> {
        self.shadow.SetIsVisible(false)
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
            Backdrop::Lens(b, scene) => {
                scene.add(&self.body);
                self.backdrop.SetBrush(b)?;
            }
            Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live);
            if live {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, s.shadow_reach * 0.6))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if let Backdrop::Wallpaper(_) | Backdrop::Lens(..) = s.backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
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
        let bent = matches!(s.backdrop, Backdrop::Lens(..));
        let lit: &[(f32, f32)] = if bent { &LIT } else { &[(0.0, 1.0), (1.0, 0.3)] };
        for &(at, a) in lit {
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(p.rim.alpha(p.rim.a * a)))?)?;
        }
        self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&rim)?;
        if bent {
            let dark = c.CreateLinearGradientBrush()?;
            dark.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
            dark.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
            for (at, a) in DARK {
                dark.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(Color::BLACK.alpha(a)))?)?;
            }
            self.rim.Shapes()?.GetAt(1)?.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&dark)?;
        }

        self.shadow.SetBrush(&s.shadow)?;
        let r = s.shadow_reach;
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r} + {}, 0)", (r * 0.18).round())))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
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
        let (ax, ay) = self.anchor();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.body().anchor = (ax, ay);
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        for (i, a) in self.body().values.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        self.hurry();
        Ok(())
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        self.body().shape(now)
    }
    pub fn target(&self) -> Shape {
        let [px, py, w, h, r] = self.body().values.map(|v| v.target());
        let (ax, ay) = self.anchor();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.body().values.iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.body().visible
    }
    fn seen(&self, visible: bool, fade_until: Option<Instant>) {
        let mut b = self.body();
        (b.visible, b.fade_until) = (visible, fade_until);
    }
    pub fn show(&self) -> Result<()> {
        self.seen(true, None);
        self.hurry();
        self.whole().iter().try_for_each(|v| {
            v.SetIsVisible(true)?;
            fade(v, None, 1.0, Duration::ZERO, Duration::ZERO)?;
            scale(v, None, 1.0, None, Duration::ZERO)
        })
    }
    pub fn hide(&self) -> Result<()> {
        self.seen(false, None);
        self.whole().iter().try_for_each(|v| v.SetIsVisible(false))
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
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
        self.body().anchor
    }
    /// Fade in while it comes down by `drop`.
    pub fn pop_in(&self, drop: f32, time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.whole().iter().try_for_each(|v| {
            fade(v, Some(0.0), 1.0, time, Duration::ZERO)?;
            slide(v, h!("Offset.Y"), -drop, 0.0, time)
        })
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.seen(false, Some(Instant::now() + time));
        self.whole().iter().try_for_each(|v| fade(v, None, 0.0, time, Duration::ZERO))
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.body().fade_until.is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        let until = self.body().fade_until;
        match until {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        if let Some(v) = self.veil.take() {
            let _ = v.Parent().and_then(|p| p.Children()?.Remove(&v));
        }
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
            props.StartAnimation(name, &x)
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
    v.StartAnimation(h!("Opacity"), &a)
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
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

fn slide(v: &Visual, name: &HSTRING, from: f32, to: f32, time: Duration) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, from)?;
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    v.StartAnimation(name, &a)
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
    o.StartAnimation(name, &a)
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
    a.SetDelayTime(span(after))?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}
