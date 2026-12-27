//! The Dock. Where icons rest is decided here; how they swell and part around the pointer is a
//! formula the compositor works out on its own for every frame.
use crate::ui::{Screen, Theme};
use rusty_core::icon;
use rusty_core::lens::Lens;
use smooth_compose::glass::{fade, go, put, scale};
use smooth_compose::play::hop;
use smooth_compose::*;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub const LINE: &str = "|";
const GLIDE: Spring = Spring::new(18.0, 0.86);
const SWELL: Spring = Spring::new(26.0, 1.0);
const NOW: Duration = Duration::ZERO;
// These are measured on pictures of macOS 27.
/// Between two icons, on top of the air each icon has around it.
const GAP: f32 = 3.7;
/// Above and below the icons, and beside the first and the last.
const PAD: f32 = 9.75;
const SIDE: f32 = 7.5;
/// Between the Dock and the edge of the screen.
const FLOOR: f32 = 5.2;
/// Share of the Dock's height.
const CORNER: f32 = 0.31;
/// How large the dot of a running app is, and how far its middle is above the end of the Dock.
const DOT: (f32, f32) = (4.3, 5.8);
/// What a Mac takes to slide the Dock in or out.
const SLIDE: Spring = Spring::new(12.0, 1.0);
/// One jump of an app that starts.
pub const JUMP: Duration = Duration::from_millis(650);

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub running: bool,
}

/// The numbers in `Dock::props` again, for those who cannot ask the compositor.
struct Stretch {
    p: f32,
    k: Animated,
    l: Animated,
    r: Animated,
}

struct Icon {
    item: Item,
    /// Moves along the Dock and swells.
    outer: ContainerVisual,
    /// Hops.
    inner: ContainerVisual,
    layer: Layer,
    dot: Layer,
    /// Middle of its resting place, in pixels.
    rest: f32,
    painted: Option<Rc<Bitmap>>,
}

pub struct Dock {
    gfx: Rc<Gfx>,
    /// Of the dots and the line.
    ink: Color,
    k: f32,
    /// Side of an icon in pixels.
    size: f32,
    lens: Lens,
    root: ContainerVisual,
    row: ContainerVisual,
    glass: Glass,
    /// `p`: the pointer, `k`: how much the icons swell, `l` and `r`: the resting ends.
    props: CompositionPropertySet,
    stretch: Arc<Mutex<Stretch>>,
    icons: Vec<Icon>,
    leaving: Vec<(ContainerVisual, ContainerVisual, Instant)>,
    middle: f32,
    /// The glass at rest, in pixels.
    pub rest: Rect,
    /// Lower edge of the icons, in pixels.
    foot: f32,
    screen_h: f32,
    pub hover: Option<usize>,
    inside: bool,
    pub away: bool,
    /// The pointer has touched the edge of the screen, so it is about to come.
    pub called: bool,
    dragged: Option<(usize, usize)>,
}

fn at(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

impl Dock {
    /// `floor`: how far down the Dock may go, in units of the screen.
    pub fn new(s: &Screen, t: &Theme, size: f32, magnify: bool, floor: f32) -> Result<Dock> {
        let (c, k) = (&s.gfx.compositor, s.k);
        let size = (size * k).round();
        let lens = Lens { reach: size * 3.0, grow: if magnify { 0.7 } else { 0.0 } };
        let root = c.CreateContainerVisual()?;
        let glass = Glass::new(&s.gfx, s.px())?;
        glass.style(&s.style, &t.clear())?;
        let row = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&glass.root)?;
        root.Children()?.InsertAtTop(&row)?;
        s.mid.Children()?.InsertAtTop(&root)?;
        let props = c.CreatePropertySet()?;
        for n in [h!("p"), h!("k"), h!("l"), h!("r")] {
            props.InsertScalar(n, 0.0)?;
        }
        let stretch = Arc::new(Mutex::new(Stretch { p: 0.0, k: Animated::new(0.0), l: Animated::new(0.0), r: Animated::new(0.0) }));
        let same = stretch.clone();
        glass.follow(move |now| {
            let s = same.lock().unwrap();
            let k = s.k.value(now);
            (lens.shown(s.l.value(now), s.p, k), lens.shown(s.r.value(now), s.p, k))
        });
        if t.live {
            glass.flat()?;
        }
        let (w, h) = s.px();
        let pad = (PAD * k).round();
        let high = size + 2.0 * pad;
        let rest = rect(w / 2.0, (floor * k - high - FLOOR * k).round(), 0.0, high);
        glass.move_to(Shape { rect: rest, radius: (high * CORNER).round() }, None)?;
        let d = Dock {
            gfx: s.gfx.clone(),
            ink: if t.dark { Color::WHITE } else { Color::BLACK },
            k,
            size,
            lens,
            root,
            row,
            glass,
            props,
            stretch,
            icons: vec![],
            leaving: vec![],
            middle: w / 2.0,
            rest,
            foot: rest.bottom() - pad,
            screen_h: h,
            hover: None,
            inside: false,
            away: false,
            called: false,
            dragged: None,
        };
        let ends = |e: String| -> Result<ExpressionAnimation> { d.formula(&e) };
        let (l, r) = (lens.place_expr("l.l"), lens.place_expr("l.r"));
        d.glass.props.StartAnimation(h!("px"), &ends(l.clone())?)?;
        d.glass.props.StartAnimation(h!("w"), &ends(format!("{r} - {l}"))?)?;
        d.tune(t);
        d.glass.show()?;
        Ok(d)
    }
    fn formula(&self, e: &str) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        x.SetReferenceParameter(h!("l"), &self.props)?;
        Ok(x)
    }

    /// Middles of the resting places of these items, and the two ends of the Dock.
    fn places<'a>(&self, ids: impl Iterator<Item = &'a str>) -> (Vec<f32>, f32, f32) {
        let wide = |id: &str| if id == LINE { self.size / 2.0 } else { self.size + GAP * self.k };
        let widths: Vec<f32> = ids.map(wide).collect();
        let pad = SIDE * self.k;
        let all: f32 = widths.iter().sum();
        let mut x = self.middle - all / 2.0;
        let (l, r) = (x - pad, x + all + pad);
        let mids = widths.iter().map(|w| {
            x += w;
            x - w / 2.0
        });
        (mids.collect(), l, r)
    }

    fn add(&self, item: &Item, rest: f32) -> Result<Icon> {
        let c = &self.gfx.compositor;
        let (outer, inner) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let (layer, dot) = (self.gfx.layer()?, self.gfx.layer()?);
        let (n, k) = (self.size, self.k);
        let line = item.id == LINE;
        for v in [&outer, &inner] {
            v.SetSize(Vector2 { X: n, Y: n })?;
            v.SetCenterPoint(at(n / 2.0, n))?;
        }
        outer.SetOffset(at(0.0, self.foot - n))?;
        inner.Children()?.InsertAtTop(&layer.visual)?;
        outer.Children()?.InsertAtTop(&inner)?;
        let kids = self.row.Children()?;
        kids.InsertAtTop(&outer)?;
        kids.InsertAtBottom(&dot.visual)?;
        let own = outer.Properties()?;
        own.InsertScalar(h!("c"), rest)?;
        put(&own, h!("c"), rest)?;
        let d = DOT.0 * k;
        if line {
            let w = k.round();
            layer.paint(w, n, 1.0, |p| p.fill(p.area(), 0.0, self.ink.alpha(0.42)))?;
            layer.visual.SetOffset(at(((n - w) / 2.0).round(), 0.0))?;
        } else {
            dot.paint(d, d, 1.0, |p| p.circle(d / 2.0, d / 2.0, d / 2.0, self.ink.alpha(0.85)))?;
        }
        dot.visual.SetOffset(at(0.0, self.rest.bottom() - DOT.1 * k - d / 2.0))?;
        dot.visual.SetOpacity(0.0)?;
        let icon = Icon { item: Item { running: false, ..item.clone() }, outer, inner, layer, dot, rest, painted: None };
        self.tie(&icon)?;
        Ok(icon)
    }
    /// Let the formulas place an icon.
    fn tie(&self, i: &Icon) -> Result<()> {
        let own = i.outer.Properties()?;
        let run = |v: &Visual, name: &HSTRING, e: String| -> Result<()> {
            let x = self.formula(&e)?;
            x.SetReferenceParameter(h!("i"), &own)?;
            v.StartAnimation(name, &x)
        };
        let (place, size) = (self.lens.place_expr("i.c"), self.lens.size_expr("i.c"));
        run(&i.outer.cast()?, h!("Offset.X"), format!("{place} - {}", self.size / 2.0))?;
        run(&i.dot.visual.cast()?, h!("Offset.X"), format!("{place} - {}", DOT.0 / 2.0 * self.k))?;
        if i.item.id != LINE {
            run(&i.outer.cast()?, h!("Scale.X"), size.clone())?;
            run(&i.outer.cast()?, h!("Scale.Y"), size)?;
        }
        Ok(())
    }

    /// Show these items in this order. What stays glides to its new place.
    pub fn sync(&mut self, items: &[Item], picture: impl Fn(&str) -> Option<Rc<Bitmap>>) -> Result<()> {
        let first = self.icons.is_empty();
        let on = (!first).then_some(GLIDE);
        let mut old = std::mem::take(&mut self.icons);
        let (mids, l, r) = self.places(items.iter().map(|i| i.id.as_str()));
        for (item, mid) in items.iter().zip(mids) {
            let mut icon = match old.iter().position(|o| o.item.id == item.id) {
                Some(i) => old.remove(i),
                None => {
                    let i = self.add(item, mid)?;
                    if !first {
                        scale(&i.inner, Some(0.2), 1.0, Some(GLIDE), NOW)?;
                        fade(&i.inner, Some(0.0), 1.0, Duration::from_millis(160), NOW)?;
                    }
                    i
                }
            };
            if icon.rest != mid {
                icon.rest = mid;
                go(&icon.outer.Properties()?, h!("c"), None, mid, on, NOW)?;
            }
            if icon.item.running != item.running {
                fade(&icon.dot.visual, None, item.running as u8 as f32, Duration::from_millis(200), NOW)?;
            }
            icon.item = item.clone();
            let pic = picture(&item.id).filter(|_| item.id != LINE);
            if let Some(b) = pic.filter(|b| !icon.painted.as_ref().is_some_and(|p| Rc::ptr_eq(p, b)) || icon.layer.stale()) {
                // Painted at the size it swells to.
                let n = (self.size * (1.0 + self.lens.grow)).ceil();
                icon.layer.paint(n, n, 1.0, |p| p.image_fit(&b, p.area(), 1.0))?;
                icon.layer.stretch()?;
                icon.layer.visual.SetSize(Vector2 { X: self.size, Y: self.size })?;
                icon.painted = Some(b);
            }
            self.icons.push(icon);
        }
        for o in old {
            fade(&o.outer, None, 0.0, Duration::from_millis(160), NOW)?;
            fade(&o.dot.visual, None, 0.0, Duration::from_millis(100), NOW)?;
            self.leaving.push((o.outer, o.dot.visual.cast()?, Instant::now() + Duration::from_millis(200)));
        }
        self.ends(l, r, on)
    }
    fn ends(&mut self, l: f32, r: f32, on: Option<Spring>) -> Result<()> {
        self.rest = rect(l, self.rest.y, r - l, self.rest.h);
        let mut s = self.stretch.lock().unwrap();
        s.l.go(Instant::now(), l, on);
        s.r.go(Instant::now(), r, on);
        if on.is_none() {
            // An animation alone does nothing on what was only just made.
            self.props.InsertScalar(h!("l"), l)?;
            self.props.InsertScalar(h!("r"), r)?;
        }
        go(&self.props, h!("l"), None, l, on, NOW)?;
        go(&self.props, h!("r"), None, r, on, NOW)
    }
    /// Take away what has faded. Returns whether something still has to.
    pub fn sweep(&mut self) -> bool {
        let now = Instant::now();
        let row = self.row.clone();
        self.leaving.retain(|(a, b, t)| {
            if now < *t {
                return true;
            }
            if let Ok(c) = row.Children() {
                let _ = c.Remove(a);
                let _ = c.Remove(b);
            }
            false
        });
        !self.leaving.is_empty()
    }

    /// Whether this point, in pixels, belongs to the Dock. While icons are swollen that reaches higher.
    pub fn owns(&self, x: f32, y: f32) -> bool {
        let r = self.area();
        x >= r.x && x < r.right() && y >= r.y
    }
    /// Whether a pointer at this point, in pixels, asks for the hidden Dock.
    pub fn calls(&self, x: f32, y: f32) -> bool {
        self.away && x >= self.rest.x && x < self.rest.right() && y >= self.screen_h - 2.0
    }
    /// The place that takes clicks, down to the edge of the screen.
    pub fn area(&self) -> Rect {
        let r = self.rest;
        let up = if self.inside { self.size * self.lens.grow } else { 0.0 };
        rect(r.x, r.y - up, r.w, self.screen_h - r.y + up)
    }
    /// The pointer never moves what is under it, so the resting places tell what that is.
    fn under(&self, x: f32) -> Option<usize> {
        self.icons.iter().position(|i| i.item.id != LINE && (x - i.rest).abs() <= (self.size + GAP * self.k) / 2.0)
    }
    pub fn id(&self, i: usize) -> &str {
        self.icons.get(i).map_or("", |i| i.item.id.as_str())
    }
    /// Follow the pointer; `None` when it has left. Returns whether another icon is under it now.
    pub fn pointer(&mut self, x: Option<f32>) -> Result<bool> {
        if let Some(x) = x {
            self.props.InsertScalar(h!("p"), x)?;
            self.stretch.lock().unwrap().p = x;
        }
        if x.is_some() != self.inside {
            self.inside = x.is_some();
            let k = self.inside as u8 as f32;
            self.stretch.lock().unwrap().k.go(Instant::now(), k, Some(SWELL));
            go(&self.props, h!("k"), None, k, Some(SWELL), NOW)?;
        }
        self.glass.hurry();
        let was = self.hover;
        self.hover = x.and_then(|x| self.under(x));
        Ok(was != self.hover)
    }
    /// Where the icon stands out to, given in pixels: the middle and the upper edge, without its air.
    pub fn tip(&self, i: usize, pointer: f32) -> (f32, f32) {
        let Some(icon) = self.icons.get(i) else { return (self.middle, self.rest.y) };
        let d = icon.rest - pointer;
        if !self.inside {
            return (icon.rest, self.rest.y);
        }
        (pointer + self.lens.place(d), (self.foot - self.size * self.lens.size(d) * (1.0 + icon::TILE) / 2.0).min(self.rest.y))
    }
    /// Make its glass as clear or solid as it is set.
    pub fn tune(&self, t: &Theme) {
        self.glass.look(Make::Dock.look(t.dark, t.solid, self.k));
    }
    /// How high the Dock gets, icons under the pointer included.
    pub fn reach(&self) -> f32 {
        (self.foot - self.size * (1.0 + self.lens.grow)).min(self.rest.y)
    }
    pub fn bounce(&self, id: &str) {
        if let Some(i) = self.icons.iter().find(|i| i.item.id == id) {
            let _ = i.inner.cast().and_then(|v| hop(&v, self.size * 0.5, JUMP));
        }
    }
    /// A pressed icon goes a little darker, as on a Mac.
    pub fn press(&self, i: Option<usize>) {
        for (n, icon) in self.icons.iter().enumerate() {
            let _ = icon.layer.visual.SetOpacity(if Some(n) == i { 0.6 } else { 1.0 });
        }
    }
    /// Slide out below the edge of the screen, or back. `now` is for when nobody has seen it yet.
    pub fn hide(&mut self, away: bool, now: bool) -> Result<()> {
        if self.away == away {
            return Ok(());
        }
        self.away = away;
        self.glass.away(away);
        let dy = if away { self.screen_h - self.rest.y + 40.0 * self.k } else { 0.0 };
        if now {
            return self.root.SetOffset(at(0.0, dy));
        }
        go(&self.root, h!("Offset.Y"), None, dy, Some(SLIDE), NOW)
    }

    /// Carry icon `i` with the pointer. The others make room among the first `free` places.
    pub fn drag(&mut self, i: usize, x: f32, y: f32, free: std::ops::Range<usize>) -> Result<()> {
        let n = self.size;
        let Some(icon) = self.icons.get(i) else { return Ok(()) };
        if self.dragged.is_none() {
            self.row.Children()?.Remove(&icon.outer)?;
            self.row.Children()?.InsertAtTop(&icon.outer)?;
            icon.dot.visual.SetOpacity(0.0)?;
        }
        put(&icon.outer, h!("Offset.X"), x - n / 2.0)?;
        put(&icon.outer, h!("Offset.Y"), y - n / 2.0)?;
        let near = y > self.rest.y - n;
        let to = if near { free.clone().min_by(|a, b| (self.icons[*a].rest - x).abs().total_cmp(&(self.icons[*b].rest - x).abs())).unwrap_or(i) } else { usize::MAX };
        if self.dragged != Some((i, to)) {
            self.dragged = Some((i, to));
            let mut order: Vec<usize> = (0..self.icons.len()).filter(|n| *n != i).collect();
            if to != usize::MAX {
                order.insert(to.min(order.len()), i);
            }
            let (mids, l, r) = self.places(order.iter().map(|n| self.icons[*n].item.id.as_str()));
            for (n, mid) in order.into_iter().zip(mids) {
                if n != i {
                    go(&self.icons[n].outer.Properties()?, h!("c"), None, mid, Some(GLIDE), NOW)?;
                }
            }
            self.ends(l, r, Some(GLIDE))?;
        }
        Ok(())
    }
    /// Let go. Returns where the icon was put, or `None` if it was pulled out of the Dock.
    pub fn drop_icon(&mut self) -> Result<Option<usize>> {
        let Some((i, to)) = self.dragged.take() else { return Ok(None) };
        let mut icon = self.icons.remove(i);
        put(&icon.outer, h!("Offset.Y"), self.foot - self.size)?;
        self.tie(&icon)?;
        icon.dot.visual.SetOpacity(icon.item.running as u8 as f32)?;
        // Every resting place may have changed, so the next `sync` has to send all of them home.
        icon.rest = f32::NAN;
        self.icons.insert(if to == usize::MAX { i } else { to.min(self.icons.len()) }, icon);
        self.icons.iter_mut().for_each(|i| i.rest = f32::NAN);
        Ok((to != usize::MAX).then_some(to))
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        let _ = self.root.Parent().and_then(|p| p.Children()).and_then(|c| c.Remove(&self.root));
    }
}
