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
use crate::sys::util::{hwnd, reg_u32, PERSONAL};
use crate::sys::wallpaper;
use rusty_core::icon;

pub const BAR: f32 = 28.0;
pub const REGULAR: u16 = 440;
pub const MEDIUM: u16 = 520;

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    /// The glass is bent, and clearer than one that only blurs.
    pub live: bool,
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
    pub fn read(live: bool) -> Theme {
        let dark = reg_u32(PERSONAL, "AppsUseLightTheme") == Some(0);
        let accent = rgb(if dark { 0x0a84ff } else { 0x007aff });
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let mut pal = Palette::new(dark, accent, 0.6);
        let glass = rgb(if dark { 0x1e1e20 } else { 0xf6f6f8 });
        pal.tint = match (live, dark) {
            (true, true) => (glass.alpha(0.12), glass.alpha(0.20)),
            (true, false) => (glass.alpha(0.16), glass.alpha(0.24)),
            (false, true) => (glass.alpha(0.58), glass.alpha(0.66)),
            (false, false) => (glass.alpha(0.62), glass.alpha(0.70)),
        };
        pal.solid = glass;
        pal.rim = Color::WHITE.alpha(match (live, dark) {
            (true, true) => 0.16,
            (true, false) => 0.40,
            (false, true) => 0.26,
            (false, false) => 0.75,
        });
        Theme {
            dark,
            live,
            pal,
            text: ink.alpha(0.9),
            dim: ink.alpha(if live { 0.82 } else { 0.58 }),
            faint: ink.alpha(if live { 0.5 } else { 0.34 }),
            accent,
            card: Color::WHITE.alpha(match (live, dark) {
                (true, true) => 0.06,
                (true, false) => 0.25,
                (false, true) => 0.10,
                (false, false) => 0.50,
            }),
            hover: ink.alpha(0.10),
            line: ink.alpha(0.12),
        }
    }
    /// The Dock and the names above it let more of the wallpaper through than menus do.
    pub fn clear(&self) -> Palette {
        let mut p = self.pal;
        if self.live {
            let c = Color::WHITE.alpha(if self.dark { 0.03 } else { 0.08 });
            p.tint = (c, c);
            return p;
        }
        let k = if self.dark { 0.55 } else { 0.5 };
        p.tint = (p.tint.0.alpha(p.tint.0.a * k), p.tint.1.alpha(p.tint.1.a * k));
        p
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
    spots: &'a mut Vec<Spot>,
    cards: &'a mut Vec<(Rect, f32)>,
    mouse: Option<(f32, f32)>,
}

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
    pub fn card(&mut self, r: Rect, radius: f32) {
        self.p.fill(r, radius, self.t.card);
        if self.t.live {
            self.cards.push((r, radius));
            self.p.rim(r, radius, 1.0, &glass::LIT.map(|(at, a)| (at, Color::WHITE.alpha(a * self.t.pal.rim.a))));
            self.p.rim(r.inset(-1.0, -1.0), radius + 1.0, 1.0, &glass::DARK.map(|(at, a)| (at, Color::BLACK.alpha(a))));
        }
    }
    /// A round button that is blue while its thing is on.
    pub fn round(&mut self, r: Rect, glyph: char, on: bool, act: Act) {
        let over = self.spot(r, act);
        self.p.fill(r, r.h, if on { self.t.accent } else { self.t.hover });
        if over {
            self.p.fill(r, r.h, Color::WHITE.alpha(0.08));
        }
        self.icon(glyph, r, r.h * 0.46, if on { Color::WHITE } else { self.t.text });
    }
    pub fn slider(&mut self, r: Rect, v: f32, glyph: char, act: Act) {
        self.spots.push(Spot { r: r.inset(-6.0, -8.0), act, slide: true });
        let ink = self.t.text;
        self.p.fill(r, r.h, ink.alpha(0.14));
        let full = rect(r.x, r.y, r.h + (r.w - r.h) * v.clamp(0.0, 1.0), r.h);
        self.p.fill(full, r.h, Color::WHITE.alpha(if self.t.dark { 0.92 } else { 1.0 }));
        self.p.stroke(r, r.h / 2.0, 0.5, ink.alpha(0.15));
        self.icon(glyph, rect(r.x, r.y, r.h, r.h), r.h * 0.6, rgb(0x55555a));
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

/// The live picture behind the glass, if there is to be one.
struct Bent {
    scene: Arc<Scene>,
    brush: CompositionSurfaceBrush,
    picture: Option<ICompositionSurface>,
    /// The blurred wallpaper for want of it, as dim as the live picture would be.
    still: Layer,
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
    /// Behind everything of ours: wallpaper for Launchpad and Mission Control.
    pub back: ContainerVisual,
    pub mid: ContainerVisual,
    pub pops: ContainerVisual,
    pub bar: Layer,
    pub bar_spots: Vec<Spot>,
    /// White text on the menu bar, because the wallpaper is dark there.
    pub light_text: bool,
    pub blurred: CompositionSurfaceBrush,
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
        let [back, mid, pops] = [c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?];
        let bar = gfx.layer()?;
        let kids = root.Children()?;
        kids.InsertAtTop(&back)?;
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
        let blurred = soft.brush().clone();
        let live = match live {
            Some(l) => {
                let mut px = small.bgra.clone();
                icon::tone(&mut px, glass::tone(t.dark));
                let px = Bitmap::new(sw as u32, sh as u32, px);
                let still = gfx.layer()?;
                still.paint(sw as f32, sh as f32, 1.0, |p| p.image(&px, p.area(), 0.0, 1.0))?;
                let brush = c.CreateSurfaceBrushWithSurface(&still.brush().Surface()?)?;
                brush.SetStretch(CompositionStretch::Fill)?;
                Some(Bent { scene: l.scene(mon.id, view), brush, picture: None, still, covered: Cell::new(false) })
            }
            None => None,
        };
        // With transparency switched off in Windows there is no live blur, but the wallpaper still works.
        let backdrop = match &live {
            Some(l) => Backdrop::Lens(l.brush.cast()?, l.scene.clone()),
            None if reg_u32(PERSONAL, "EnableTransparency") == Some(0) => Backdrop::Wallpaper(blurred.cast()?),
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
            mid,
            pops,
            bar,
            bar_spots: vec![],
            light_text,
            blurred,
            live,
            wall,
            shown: false,
            _keep: (target, soft, root),
        })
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
    /// While the wallpaper covers the screen, it is what is behind the glass.
    pub fn covered(&self, on: bool) -> Result<()> {
        let Some(l) = &self.live else { return Ok(()) };
        l.covered.set(on);
        match l.picture.as_ref().filter(|_| !on) {
            Some(p) => l.brush.SetSurface(p),
            None => l.brush.SetSurface(&l.still.brush().Surface()?),
        }
    }
    /// Cover the screen with the wallpaper, blurred or as it is, `dim` darker than usual.
    pub fn cover(&self, blurred: bool, dim: f32) -> Result<ContainerVisual> {
        let c = &self.gfx.compositor;
        let (w, h) = self.px();
        let size = Vector2 { X: w, Y: h };
        let all = c.CreateContainerVisual()?;
        let pic = if blurred {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&self.blurred)?;
            v
        } else {
            let l = self.gfx.layer()?;
            l.paint(w, h, 1.0, |p| p.image(&self.wall, p.area(), 0.0, 1.0))?;
            l.visual.clone()
        };
        let shade = c.CreateSpriteVisual()?;
        shade.SetBrush(&c.CreateColorBrushWithColor(glass::ui_color(Color::BLACK.alpha(dim)))?)?;
        for v in [&pic, &shade] {
            v.SetSize(size)?;
            all.Children()?.InsertAtTop(v)?;
        }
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
        self.bar.paint(self.w, BAR, self.k, |p| draw(&mut Ui { p, t, spots, cards: &mut vec![], mouse }))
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
    pub spots: Vec<Spot>,
    cards: Vec<(Rect, f32)>,
}

impl Panel {
    pub fn new(s: &Screen, pal: &Palette, r: Rect, radius: f32) -> Result<Panel> {
        let glass = Glass::new(&s.gfx, s.px())?;
        glass.style(&s.style, pal)?;
        let layer = s.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&layer.visual)?;
        s.pops.Children()?.InsertAtTop(&glass.root)?;
        let mut p = Panel { glass, layer, r, radius, k: s.k, spots: vec![], cards: vec![] };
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
        let on = |&(r, q): &(Rect, f32)| Shape { rect: rect(x + r.x * self.k, y + r.y * self.k, r.w * self.k, r.h * self.k), radius: q * self.k };
        self.glass.cards(self.cards.iter().map(on).collect())
    }
    /// Unfold from the point it belongs to, given in units of the screen.
    pub fn open(&self, from: (f32, f32), ms: u64) -> Result<()> {
        self.glass.pop_in((from.0 * self.k, from.1 * self.k), Duration::from_millis(ms))
    }
    pub fn paint(&mut self, t: &Theme, mouse: Option<(f32, f32)>, draw: impl FnOnce(&mut Ui)) -> Result<()> {
        self.spots.clear();
        self.cards.clear();
        let (spots, cards, r) = (&mut self.spots, &mut self.cards, self.r);
        let mouse = mouse.map(|(x, y)| (x - r.x, y - r.y));
        self.layer.paint(r.w, r.h, self.k, |p| draw(&mut Ui { p, t, spots, cards, mouse }))?;
        self.lay()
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
