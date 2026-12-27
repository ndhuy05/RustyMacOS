//! Colours, the pieces panels are drawn from, and the panels themselves.
use crate::win::Monitor;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

use crate::act::Act;
use crate::signs::Sign;
use crate::sys::util::{hwnd, reg_u32, PERSONAL};
use crate::sys::wallpaper;
use rusty_core::icon;

pub const BAR: f32 = 30.0;
pub const REGULAR: u16 = 440;
pub const MEDIUM: u16 = 520;
/// How far beyond its ends a slider can be grabbed.
pub const SLACK: f32 = 6.0;

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    /// The glass is bent, and clearer than one that only blurs.
    pub live: bool,
    /// How solid it is then, from 0 to 1.
    pub solid: f32,
    pub pal: Palette,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub accent: Color,
    /// Cards and buttons on glass.
    pub card: Color,
    pub hover: Color,
    pub line: Color,
}

impl Theme {
    pub fn read(live: bool, solid: f32) -> Theme {
        let dark = reg_u32(PERSONAL, "AppsUseLightTheme") == Some(0);
        Theme::new(dark, live, solid)
    }
    fn new(dark: bool, live: bool, solid: f32) -> Theme {
        let accent = rgb(if dark { 0x0a84ff } else { 0x007aff });
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let mut pal = Palette::new(dark, accent, 0.6);
        let glass = rgb(if dark { 0x1e1e20 } else { 0xf6f6f8 });
        pal.tint = if dark { (glass.alpha(0.58), glass.alpha(0.66)) } else { (glass.alpha(0.62), glass.alpha(0.70)) };
        pal.solid = glass;
        pal.rim = Color::WHITE.alpha(match (live, dark) {
            (true, true) => 0.30,
            (true, false) => 0.55,
            (false, true) => 0.26,
            (false, false) => 0.75,
        });
        Theme {
            dark,
            live,
            solid,
            pal,
            text: ink.alpha(0.9),
            // Clear glass needs stronger writing.
            dim: ink.alpha(if live { 0.72 } else { 0.58 }),
            faint: ink.alpha(if live { 0.45 } else { 0.34 }),
            accent,
            card: Color::WHITE.alpha(if dark { 0.10 } else { 0.50 }),
            hover: ink.alpha(0.10),
            line: ink.alpha(0.12),
        }
    }
    /// For Control Center once its tiles are glass of their own: like on a Mac, the writing on it is
    /// white in both modes, and what matters less only adds light to what is behind it.
    pub fn control(&self) -> Theme {
        Theme { text: Color::WHITE, dim: light(0.55), faint: light(0.26), hover: light(0.08), accent: rgb(0x007aff), ..Theme::new(true, true, self.solid) }
    }
    /// For Spotlight, which is dark in both modes.
    pub fn night(&self) -> Theme {
        Theme { text: Color::WHITE, ..Theme::new(true, self.live, self.solid) }
    }
    /// The Dock lets more of the wallpaper through than menus do. Live, all of that is in the picture.
    pub fn clear(&self) -> Palette {
        let mut p = self.pal;
        if self.live {
            p.tint = (Color::WHITE.alpha(0.0), Color::WHITE.alpha(0.0));
            return p;
        }
        let k = if self.dark { 0.55 } else { 0.5 };
        p.tint = (p.tint.0.alpha(p.tint.0.a * k), p.tint.1.alpha(p.tint.1.a * k));
        p
    }
}

/// Paint that covers nothing and makes everything under it brighter by `v`.
fn light(v: f32) -> Color {
    const A: f32 = 0.01;
    Color { r: v / A, g: v / A, b: v / A, a: A }
}

fn gap(apart: bool) -> f32 {
    if apart {
        11.0
    } else {
        0.0
    }
}

/// A place that can be clicked.
#[derive(Clone, Debug)]
pub struct Spot {
    pub r: Rect,
    pub act: Act,
    /// Where on it the pointer is matters, and it can be dragged.
    pub slide: bool,
}

pub struct Ui<'a, 'b> {
    pub p: &'a mut Painter<'b>,
    pub t: &'a Theme,
    /// The cards are glass of their own, so nothing needs to be painted for them.
    pub apart: bool,
    spots: &'a mut Vec<Spot>,
    cards: &'a mut Vec<Card>,
    mouse: Option<(f32, f32)>,
}
type Card = (Rect, f32, Make);

impl Ui<'_, '_> {
    pub fn area(&self) -> Rect {
        self.p.area()
    }
    /// Make a place clickable. Tells whether the pointer is on it.
    pub fn spot(&mut self, r: Rect, act: Act) -> bool {
        self.spots.push(Spot { r, act, slide: false });
        self.mouse.is_some_and(|(x, y)| r.contains(x, y))
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color, align: Align) {
        self.p.text(s, r, TextStyle { size, weight, align, color, wrap: false });
    }
    pub fn para(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color, align: Align) {
        self.p.text(s, r, TextStyle { size, weight, align, color, wrap: true });
    }
    pub fn icon(&self, g: char, r: Rect, size: f32, color: Color) {
        self.p.icon(g, r, size, color);
    }
    pub fn card(&mut self, r: Rect, radius: f32, make: Make) {
        match make {
            _ if self.apart => self.cards.push((r, radius, make)),
            Make::Field | Make::Night => {}
            _ => self.p.fill(r, radius, self.t.card),
        }
    }
    /// Between the field of Spotlight and the pane below it. As one piece of glass they touch.
    pub fn gap(&self) -> f32 {
        gap(self.apart)
    }
    /// A card that opens something.
    pub fn tile(&mut self, r: Rect, radius: f32, act: Act) {
        let over = self.spot(r, act);
        self.card(r, radius, Make::Tile);
        if over {
            self.p.fill(r, radius, self.t.hover);
        }
    }
    /// A round picture that stands out while its thing is on.
    pub fn badge(&self, r: Rect, sign: Sign, on: bool) {
        let (disc, ink) = match (on, self.t.dark) {
            (true, true) => (Color::WHITE, self.t.accent),
            (true, false) => (self.t.accent, Color::WHITE),
            (false, _) => (self.t.text.alpha(0.24), self.t.text),
        };
        self.p.fill(r, r.h, disc);
        sign.draw(self.p, r.cx(), r.cy(), ink, ink);
    }
    /// A thin line that can be grabbed a little beside it too.
    pub fn slider(&mut self, r: Rect, v: f32, act: Act) {
        self.spots.push(Spot { r: r.inset(-SLACK, -12.0), act, slide: true });
        self.p.fill(r, r.h, if self.apart { light(0.11) } else { self.t.text.alpha(0.22) });
        self.p.fill(rect(r.x, r.y, r.w * v.clamp(0.0, 1.0), r.h), r.h, self.t.text);
    }
    pub fn button(&mut self, r: Rect, label: &str, main: bool, act: Act) {
        let over = self.spot(r, act);
        self.p.fill(r, r.h / 2.0, if main { self.t.accent } else { self.t.hover });
        if over {
            self.p.fill(r, r.h / 2.0, Color::WHITE.alpha(0.10));
        }
        self.text(label, r, 13.0, MEDIUM, if main { Color::WHITE } else { self.t.text }, Align::Center);
    }
}

/// Paint the soft wallpaper as it looks through the Dock.
fn through(on: &Layer, soft: &Bitmap, t: &Theme) -> Result<()> {
    let mut px = soft.bgra.clone();
    let look = Make::Dock.look(t.dark, t.solid, 1.0);
    icon::through(&mut px, look.light[0], look.colour, look.own[0]);
    let px = Bitmap::new(soft.w, soft.h, px);
    on.paint(soft.w as f32, soft.h as f32, 1.0, |p| p.image(&px, p.area(), 0.0, 1.0))
}

/// The live picture behind the glass, if there is to be one.
struct Bent {
    scene: Arc<Scene>,
    brush: CompositionSurfaceBrush,
    picture: Option<ICompositionSurface>,
    /// The blurred wallpaper for want of it, as it would look through the Dock.
    still: Layer,
    /// The same before that, for when the glass becomes clearer or more solid.
    small: Rc<Bitmap>,
    covered: Cell<bool>,
}

/// One monitor: its two windows and what is on it.
pub struct Screen {
    pub mon: Monitor,
    pub gfx: Rc<Gfx>,
    pub view: isize,
    pub input: isize,
    pub k: f32,
    /// Size in units that do not depend on the scale.
    pub w: f32,
    pub h: f32,
    pub style: GlassStyle,
    /// Behind everything of ours: wallpaper for Mission Control.
    pub back: ContainerVisual,
    /// Glass that only the live picture has, under the menu bar.
    pub bent: ContainerVisual,
    pub mid: ContainerVisual,
    pub pops: ContainerVisual,
    pub bar: Layer,
    pub bar_spots: Vec<Spot>,
    /// White text on the menu bar, because the wallpaper is dark there.
    pub light_text: bool,
    live: Option<Bent>,
    wall: Rc<Bitmap>,
    pub shown: bool,
    _keep: (DesktopWindowTarget, Layer, ContainerVisual),
}

impl Screen {
    pub fn new(gfx: &Rc<Gfx>, mon: Monitor, t: &Theme, live: Option<&Live>) -> Result<Screen> {
        let (view, input) = crate::win::pair(mon.r)?;
        let c = &gfx.compositor;
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd(view), false)? };
        let (pw, ph) = ((mon.r.right - mon.r.left) as f32, (mon.r.bottom - mon.r.top) as f32);
        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: pw, Y: ph })?;
        target.SetRoot(&root)?;
        let [back, bent, mid, pops] = [c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?];
        let bar = gfx.layer()?;
        let kids = root.Children()?;
        kids.InsertAtTop(&back)?;
        kids.InsertAtTop(&bent)?;
        kids.InsertAtTop(&bar.visual)?;
        kids.InsertAtTop(&mid)?;
        kids.InsertAtTop(&pops)?;

        let px = wallpaper::load(pw as u32, ph as u32);
        // An eighth of the size is plenty for something this blurred.
        let (sw, sh) = ((pw / 8.0).ceil() as usize, (ph / 8.0).ceil() as usize);
        let mut small = Vec::with_capacity(sw * sh * 4);
        for y in 0..sh {
            for x in 0..sw {
                let at = ((y * 8).min(ph as usize - 1) * pw as usize + (x * 8).min(pw as usize - 1)) * 4;
                small.extend_from_slice(&px[at..at + 4]);
            }
        }
        let strip = sw * 4 * (BAR * mon.scale / 8.0).ceil() as usize;
        let light_text = icon::brightness(&small[..strip.min(small.len())]) < 0.62;
        icon::blur(&mut small, sw, sh, 5);
        icon::enrich(&mut small, 1.6);
        let soft = gfx.layer()?;
        let small = Bitmap::new(sw as u32, sh as u32, small);
        soft.paint(sw as f32, sh as f32, 1.0, |p| p.image(&small, p.area(), 0.0, 1.0))?;
        soft.stretch()?;
        let live = match live {
            Some(l) => {
                let still = gfx.layer()?;
                through(&still, &small, t)?;
                let brush = c.CreateSurfaceBrushWithSurface(&still.brush().Surface()?)?;
                brush.SetStretch(CompositionStretch::Fill)?;
                Some(Bent { scene: l.scene(mon.id, view), brush, picture: None, still, small, covered: Cell::new(false) })
            }
            None => None,
        };
        // With transparency switched off in Windows there is no live blur, but the wallpaper still works.
        let backdrop = match &live {
            Some(l) => Backdrop::Lens(l.brush.cast()?, l.scene.clone()),
            None if reg_u32(PERSONAL, "EnableTransparency") == Some(0) => Backdrop::Wallpaper(soft.brush().cast()?),
            None => Backdrop::Live,
        };
        let style = GlassStyle::new(gfx, backdrop, mon.scale, 0.55)?;
        let wall = Bitmap::new(pw as u32, ph as u32, px);
        Ok(Screen {
            mon,
            gfx: gfx.clone(),
            view,
            input,
            k: mon.scale,
            w: pw / mon.scale,
            h: ph / mon.scale,
            style,
            back,
            bent,
            mid,
            pops,
            bar,
            bar_spots: vec![],
            light_text,
            live,
            wall,
            shown: false,
            _keep: (target, soft, root),
        })
    }
    /// The glass has become clearer or more solid. What it shows of a film follows on its own.
    pub fn tune(&self, t: &Theme) -> Result<()> {
        self.live.as_ref().map_or(Ok(()), |l| through(&l.still, &l.small, t))
    }
    pub fn px(&self) -> (f32, f32) {
        (self.w * self.k, self.h * self.k)
    }
    /// The live picture has come or gone. Without one the glass shows the wallpaper.
    pub fn bend(&mut self, p: Option<Picture>) -> Result<()> {
        let Some(l) = &mut self.live else { return Ok(()) };
        l.picture = match p {
            Some(p) => Some(unsafe { self.gfx.compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&p.0)? }),
            None => None,
        };
        let still = l.covered.get();
        self.covered(still)
    }
    /// The glass shows what is really behind it.
    pub fn filmed(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.picture.is_some() && !l.covered.get())
    }
    /// While the wallpaper covers the screen, it is what is behind the glass.
    pub fn covered(&self, on: bool) -> Result<()> {
        let Some(l) = &self.live else { return Ok(()) };
        l.covered.set(on);
        self.bent.SetIsVisible(self.filmed())?;
        match l.picture.as_ref().filter(|_| !on) {
            Some(p) => l.brush.SetSurface(p),
            None => l.brush.SetSurface(&l.still.brush().Surface()?),
        }
    }
    /// Cover the screen with the wallpaper.
    pub fn cover(&self) -> Result<ContainerVisual> {
        let (w, h) = self.px();
        let all = self.gfx.compositor.CreateContainerVisual()?;
        let pic = self.gfx.layer()?;
        pic.paint(w, h, 1.0, |p| p.image(&self.wall, p.area(), 0.0, 1.0))?;
        all.Children()?.InsertAtTop(&pic.visual)?;
        self.back.Children()?.InsertAtTop(&all)?;
        self.covered(true)?;
        Ok(all)
    }
    pub fn show(&mut self, on: bool) {
        if self.shown != on {
            self.shown = on;
            crate::win::show(self.view, on);
            crate::win::show(self.input, on);
            if let Some(l) = &self.live {
                l.scene.show(on);
            }
        }
    }
    pub fn paint_bar(&mut self, t: &Theme, mouse: Option<(f32, f32)>, draw: impl FnOnce(&mut Ui)) -> Result<()> {
        self.bar_spots.clear();
        let spots = &mut self.bar_spots;
        self.bar.paint(self.w, BAR, self.k, |p| draw(&mut Ui { p, t, apart: false, spots, cards: &mut vec![], mouse }))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        crate::win::destroy(self.view);
        crate::win::destroy(self.input);
    }
}

/// A piece of glass with something painted on it.
pub struct Panel {
    pub glass: Glass,
    layer: Layer,
    pub r: Rect,
    radius: f32,
    k: f32,
    make: Make,
    dark: bool,
    solid: f32,
    pub spots: Vec<Spot>,
    cards: Vec<Card>,
}

impl Panel {
    /// A panel of tiles, notes or a field is made of the cards painted on it; any other is a single
    /// piece. Without a live picture each of them is one pane.
    pub fn new(s: &Screen, t: &Theme, r: Rect, radius: f32, make: Make) -> Result<Panel> {
        let glass = Glass::new(&s.gfx, s.px())?;
        glass.style(&s.style, &t.pal)?;
        if s.filmed() {
            glass.apart(&s.bent, make.shade(s.k))?;
        }
        let layer = s.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&layer.visual)?;
        s.pops.Children()?.InsertAtTop(&glass.root)?;
        let mut p = Panel { glass, layer, r, radius, k: s.k, make, dark: t.dark, solid: t.solid, spots: vec![], cards: vec![] };
        p.place(r, None)?;
        Ok(p)
    }
    pub fn place(&mut self, r: Rect, spring: Option<Spring>) -> Result<()> {
        self.r = r;
        let q = r.scale(self.k);
        let q = rect(q.x.round(), q.y.round(), q.w.round(), q.h.round());
        self.layer.visual.SetOffset(Vector3 { X: q.x, Y: q.y, Z: 0.0 })?;
        self.lay()?;
        self.glass.move_to(Shape { rect: q, radius: self.radius * self.k }, spring)
    }
    /// Tell the glass where the cards on it are.
    fn lay(&self) -> Result<()> {
        let (x, y) = ((self.r.x * self.k).round(), (self.r.y * self.k).round());
        let on = |&(r, q, make): &Card| {
            let shape = Shape { rect: rect(x + r.x * self.k, y + r.y * self.k, r.w * self.k, r.h * self.k), radius: q * self.k };
            (shape, make.look(self.dark, self.solid, self.k))
        };
        self.glass.look(Make::Dock.look(self.dark, self.solid, self.k));
        let whole = [(rect(0.0, 0.0, self.r.w, self.r.h), self.radius, self.make)];
        let cards = if matches!(self.make, Make::Tile | Make::Note | Make::Field) { &self.cards[..] } else { &whole };
        self.glass.cards(cards.iter().map(on).collect())
    }
    pub fn gap(&self) -> f32 {
        gap(self.glass.is_apart())
    }
    /// Fade in while it comes down a little.
    pub fn open(&self, drop: f32, ms: u64) -> Result<()> {
        self.glass.pop_in(drop * self.k, Duration::from_millis(ms))
    }
    pub fn paint(&mut self, t: &Theme, mouse: Option<(f32, f32)>, draw: impl FnOnce(&mut Ui)) -> Result<()> {
        self.spots.clear();
        self.cards.clear();
        self.solid = t.solid;
        let (spots, cards, r) = (&mut self.spots, &mut self.cards, self.r);
        let mouse = mouse.map(|(x, y)| (x - r.x, y - r.y));
        let apart = self.glass.is_apart();
        self.layer.paint(r.w, r.h, self.k, |p| draw(&mut Ui { p, t, apart, spots, cards, mouse }))?;
        self.lay()
    }
    /// Whether a point of the screen is on it. Beside the field of Apps there is nothing.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        let on = |c: &Card| c.0.contains(x - self.r.x, y - self.r.y);
        self.r.contains(x, y) && (self.make != Make::Field || self.cards.is_empty() || self.cards.iter().any(on))
    }
    /// What is at a point of the screen: the last one drawn wins.
    pub fn at(&self, x: f32, y: f32) -> Option<&Spot> {
        self.spots.iter().rev().find(|s| s.r.contains(x - self.r.x, y - self.r.y))
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let _ = self.glass.root.Parent().and_then(|p| p.Children()).and_then(|c| c.Remove(&self.glass.root));
    }
}
