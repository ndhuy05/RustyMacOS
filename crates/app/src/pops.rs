//! Everything that opens over the desktop: menus, Spotlight, Launchpad, Mission Control and the rest.
use crate::act::{Act, Power, Which};
use crate::menus::{Row, PAGES};
use crate::shell::{Shell, DOWNLOADS, FRAME, LAUNCHPAD, P_CUT, P_PEEK, P_POP};
use crate::sys::util::clipboard;
use crate::sys::{status, wins};
use crate::ui::{Panel, Screen, BAR, MEDIUM, REGULAR};
use crate::win;
use rusty_core::{calc, icon, layout, search};
use smooth_compose::glass::{fade, go, zoom};
use smooth_compose::parts::Frame;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// A line of text being typed.
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,
    /// In characters.
    pub caret: usize,
}
impl Field {
    fn at(&self, n: usize) -> usize {
        self.text.char_indices().nth(n).map_or(self.text.len(), |c| c.0)
    }
    fn insert(&mut self, s: &str) {
        self.text.insert_str(self.at(self.caret), s);
        self.caret += s.chars().count();
    }
    /// Returns whether the text has changed.
    fn key(&mut self, k: u16, ctrl: bool) -> bool {
        let n = self.text.chars().count();
        match (k, ctrl) {
            (0x08, true) => {
                let cut = self.at(self.caret);
                let start = self.text[..cut].trim_end().rfind(' ').map_or(0, |i| i + 1);
                self.caret = self.text[..start].chars().count();
                self.text.replace_range(start..cut, "");
            }
            (0x08, _) if self.caret > 0 => {
                self.caret -= 1;
                self.text.remove(self.at(self.caret));
            }
            (0x2E, _) if self.caret < n => drop(self.text.remove(self.at(self.caret))),
            (0x25, _) => self.caret = self.caret.saturating_sub(1),
            (0x27, _) => self.caret = (self.caret + 1).min(n),
            (0x24, _) => self.caret = 0,
            (0x23, _) => self.caret = n,
            (0x56, true) => {
                let s: String = clipboard().unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect();
                self.insert(&s);
            }
            _ => return false,
        }
        !matches!(k, 0x23..=0x27)
    }
}

pub enum Pic {
    App(String),
    Glyph(char, Color),
}
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub pic: Pic,
    pub act: Act,
}

pub struct Launchpad {
    pub field: Field,
    pub page: usize,
    ids: Vec<(String, String)>,
    cover: ContainerVisual,
    sheet: ContainerVisual,
    /// Each with the apps that are on it, and which of their icons.
    pages: Vec<(Layer, Drawn)>,
    dots: Layer,
}
type Drawn = Vec<(String, bool)>;
const COLS: usize = 7;
const ROWS: usize = 5;

/// Place of the `n`th app on its page.
fn cell(s: &Screen, n: usize) -> Rect {
    let a = rect(s.w * 0.11, 108.0, s.w * 0.78, s.h - 108.0 - 140.0);
    let (w, h) = (a.w / COLS as f32, a.h / ROWS as f32);
    rect(a.x + (n % COLS) as f32 * w, a.y + (n / COLS) as f32 * h, w, h)
}
fn face(c: Rect) -> Rect {
    let n = (c.h - 34.0).min(c.w - 24.0).min(104.0);
    rect(c.cx() - n / 2.0, c.y + (c.h - n - 24.0) / 2.0, n, n)
}

impl Launchpad {
    pub fn at(&self, s: &Screen, x: f32, y: f32) -> Option<String> {
        let n = (0..COLS * ROWS).find(|n| {
            let f = face(cell(s, *n));
            rect(f.x - 8.0, f.y - 4.0, f.w + 16.0, f.h + 28.0).contains(x, y)
        })?;
        self.ids.get(self.page * COLS * ROWS + n).map(|i| i.0.clone())
    }
    /// The page whose dot lies there.
    pub fn dot(&self, s: &Screen, x: f32, y: f32) -> Option<usize> {
        let n = self.pages.len() as f32;
        let i = ((x - s.w / 2.0) / 18.0 + n / 2.0).floor();
        (n > 1.0 && (0.0..n).contains(&i) && (s.h - 124.0..s.h - 104.0).contains(&y)).then_some(i as usize)
    }
}
impl Drop for Launchpad {
    fn drop(&mut self) {
        [&self.cover, &self.sheet].into_iter().for_each(remove);
        self.dots.visual.cast().iter().for_each(remove);
    }
}
fn remove(v: &ContainerVisual) {
    let _ = v.Parent().and_then(|p| p.Children()).and_then(|c| c.Remove(v));
}

pub struct Overview {
    k: f32,
    wins: Vec<(isize, String, String)>,
    /// Where the windows are and where they go, in pixels of the screen.
    from: Vec<Rect>,
    to: Vec<Rect>,
    thumbs: Thumbs,
    start: Instant,
    back: bool,
    cover: ContainerVisual,
    outline: Frame,
    over: Option<usize>,
}
impl Overview {
    pub fn at(&self, x: f32, y: f32) -> Option<isize> {
        self.to.iter().position(|r| r.contains(x * self.k, y * self.k)).map(|i| self.wins[i].0)
    }
    /// Returns whether another window is under the pointer now.
    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        let was = self.over;
        self.over = self.to.iter().position(|r| r.contains(x * self.k, y * self.k)).filter(|_| !self.back);
        if was != self.over {
            let _ = self.outline.hide(Duration::ZERO);
            if let Some(i) = self.over {
                let g = 5.0 * self.k;
                let _ = self.outline.go(self.to[i].inset(-g, -g), 13.0 * self.k, None, Duration::from_millis(80));
            }
        }
        was != self.over
    }
}
impl Drop for Overview {
    fn drop(&mut self) {
        remove(&self.cover);
        self.outline.visual.cast().iter().for_each(remove);
    }
}

/// Live pictures of an app's windows, above its icon in the Dock.
pub struct Peek {
    pub id: String,
    /// Middle of the icon.
    pub x: f32,
    pub wins: Vec<(isize, String)>,
    cells: Vec<Rect>,
    pub thumbs: Thumbs,
}
const SHOT: (f32, f32) = (228.0, 136.0);
const HEAD: f32 = 30.0;

pub enum Kind {
    Peek(Box<Peek>),
    Menu { which: Which, rows: Vec<Row>, pick: Option<usize>, bar: bool },
    Spotlight { field: Field, hits: Vec<Hit>, pick: usize },
    Launchpad(Box<Launchpad>),
    Overview(Box<Overview>),
    Switcher { apps: Vec<(String, String)>, pick: usize },
    Control,
    Notes,
    About(Vec<(&'static str, String)>),
    Confirm(Power),
}
impl Kind {
    pub fn fade_out(&self) {
        let t = Duration::from_millis(180);
        match self {
            Kind::Launchpad(l) => {
                let _ = fade(&l.cover, None, 0.0, t, Duration::ZERO);
                let _ = fade(&l.sheet, None, 0.0, Duration::from_millis(120), Duration::ZERO);
                let _ = fade(&l.dots.visual, None, 0.0, Duration::from_millis(80), Duration::ZERO);
                let _ = zoom(&l.sheet, None, 1.12, t);
            }
            Kind::Overview(o) => {
                let _ = fade(&o.cover, None, 0.0, Duration::from_millis(90), Duration::ZERO);
                let _ = o.outline.hide(Duration::ZERO);
            }
            _ => {}
        }
    }
}

pub struct Pop {
    /// The screen it is on.
    pub on: usize,
    pub kind: Kind,
    pub panels: Vec<Panel>,
    /// It has the keyboard.
    pub typed: bool,
}
impl Pop {
    /// What opened it.
    pub fn act(&self) -> Option<Act> {
        Some(match &self.kind {
            Kind::Menu { which, .. } => Act::Menu(which.clone()),
            Kind::Spotlight { .. } => Act::Spotlight,
            Kind::Launchpad(_) => Act::Launchpad,
            Kind::Overview(_) => Act::Overview,
            Kind::Control => Act::Control,
            Kind::Notes => Act::Notes,
            Kind::About(_) => Act::About,
            Kind::Confirm(p) => Act::Ask(*p),
            Kind::Switcher { .. } | Kind::Peek(_) => return None,
        })
    }
}

const ROW: f32 = 24.0;
const GAP: f32 = 11.0;
const EDGE: f32 = 6.0;
const FIELD: f32 = 58.0;
const LINE: f32 = 46.0;
const NOTE: f32 = 70.0;
const GROW: Spring = Spring::new(26.0, 0.9);

fn row_height(r: &Row) -> f32 {
    if r.is_line() {
        GAP
    } else {
        ROW
    }
}

impl Shell {
    pub fn open_menu(&mut self, which: Which, on: usize, from: Rect) {
        self.close(false);
        let rows = self.rows(&which);
        let bar = !matches!(which, Which::Dock(_));
        let sh = &self.gfx.shared;
        let wide = rows.iter().map(|r| sh.measure(&r.label, 13.0, REGULAR, None).0 + if r.key.is_empty() { 0.0 } else { sh.measure(r.key, 13.0, REGULAR, None).0 + 28.0 }).fold(150.0, f32::max);
        let w = (wide + 48.0).ceil();
        let h = rows.iter().map(row_height).sum::<f32>() + EDGE * 2.0;
        let s = &self.screens[on];
        let (x, y) = if bar { (from.x, BAR + 2.0) } else { (from.cx() - w / 2.0, from.y - h - 12.0) };
        let r = rect(x.min(s.w - w - 8.0).max(8.0), y.max(BAR), w, h);
        let Ok(p) = Panel::new(s, &self.th.pal, r, 12.0) else { return };
        let _ = p.open((from.cx().clamp(r.x, r.right()), if bar { r.y } else { r.bottom() }), if bar { 0 } else { 110 });
        self.opened(Pop { on, kind: Kind::Menu { which, rows, pick: None, bar }, panels: vec![p], typed: false });
    }

    pub fn open(&mut self, a: Act) {
        if self.screens.is_empty() {
            return;
        }
        let on = if matches!(a, Act::Control | Act::Notes | Act::About | Act::Ask(_)) { self.mouse.map_or(0, |m| m.0) } else { self.here() };
        let s = &self.screens[on];
        let glass = |r: Rect, radius: f32| Panel::new(s, &self.th.pal, r, radius);
        let made = (|| -> Result<Pop> {
            let plain = |kind, p: Panel, from: (f32, f32)| -> Result<Pop> {
                p.open(from, 140)?;
                Ok(Pop { on, kind, panels: vec![p], typed: false })
            };
            match &a {
                Act::Spotlight => {
                    let r = rect((s.w - 640.0) / 2.0, s.h * 0.22, 640.0, FIELD);
                    let pop = plain(Kind::Spotlight { field: Field::default(), hits: vec![], pick: 0 }, glass(r, 26.0)?, (r.cx(), r.cy()))?;
                    Ok(Pop { typed: true, ..pop })
                }
                Act::Launchpad => self.launchpad(on),
                Act::Overview => self.overview(on),
                Act::Control => {
                    let mut r = rect(s.w - 332.0 - 8.0, BAR + 6.0, 332.0, 372.0);
                    if self.th.live {
                        // Without a panel around them the tiles themselves keep their distance.
                        (r.x, r.y) = (r.x + 6.0, r.y - 4.0);
                    }
                    let p = glass(r, 24.0)?;
                    if self.th.live {
                        p.glass.apart()?;
                    }
                    plain(Kind::Control, p, (r.right() - 60.0, r.y))
                }
                Act::Notes => {
                    let r = rect(s.w - 320.0 - 8.0, BAR + 6.0, 320.0, 262.0);
                    let list = glass(rect(r.x, r.bottom() + 10.0, r.w, 54.0), 20.0)?;
                    list.open((s.w, r.y), 140)?;
                    let mut p = plain(Kind::Notes, glass(r, 20.0)?, (s.w, r.y))?;
                    p.panels.push(list);
                    Ok(p)
                }
                Act::About => {
                    let r = rect((s.w - 300.0) / 2.0, (s.h - 380.0) / 2.6, 300.0, 380.0);
                    plain(Kind::About(status::about()), glass(r, 22.0)?, (r.cx(), r.cy()))
                }
                Act::Ask(p) => {
                    let r = rect((s.w - 270.0) / 2.0, (s.h - 236.0) / 2.8, 270.0, 236.0);
                    plain(Kind::Confirm(*p), glass(r, 24.0)?, (r.cx(), r.cy()))
                }
                _ => Err(Error::empty()),
            }
        })();
        if let Ok(p) = made {
            self.opened(p);
            self.fetch(&a);
            if a == Act::Overview {
                win::timer(self.main(), FRAME, 10);
            }
            self.fit_notes();
        }
    }

    // ---- Previews

    /// Show the windows of an app above `x`, the middle of its icon.
    pub fn open_peek(&mut self, on: usize, id: &str, x: f32) {
        let (Some(s), Some(d)) = (self.screens.get(on), self.docks.get(on)) else { return };
        // Not in the order they lie in, which changes with every click.
        let mut own = self.windows_of(id);
        own.sort_by_key(|w| w.hwnd);
        // shortcut: what does not fit on the screen is left out; make it a list if that ever happens.
        own.truncate(((s.w - 40.0) / 106.0) as usize);
        let wide = |w: &&wins::Win| 16.0 + Thumbs::size(s.view, w.hwnd).map_or(SHOT.0, |(w, h)| (SHOT.1 * w / h).clamp(120.0, SHOT.0));
        let widths: Vec<f32> = own.iter().map(wide).collect();
        let shrink = ((s.w - 40.0) / widths.iter().sum::<f32>()).min(1.0);
        let mut left = 8.0;
        let cells: Vec<Rect> = widths
            .iter()
            .map(|w| {
                let r = rect(left, 8.0, w * shrink, HEAD + SHOT.1 + 8.0);
                left = r.right();
                r
            })
            .collect();
        let wins: Vec<(isize, String)> = own.iter().map(|w| (w.hwnd, w.title.clone())).collect();
        let (w, h) = (left + 8.0, HEAD + SHOT.1 + 24.0);
        let r = rect((x - w / 2.0).min(s.w - w - 8.0).max(8.0), d.reach() / s.k - 10.0 - h, w, h);
        let (view, k) = (s.view, s.k);
        // From one icon to the next it only changes places.
        let mut p = match self.peek.take().filter(|p| p.on == on) {
            Some(mut p) => {
                let _ = p.panels[0].place(r, None);
                p
            }
            None => {
                let Ok(q) = Panel::new(s, &self.th.pal, r, 18.0) else { return };
                let _ = q.glass.show();
                let peek = Peek { id: String::new(), x, wins: vec![], cells: vec![], thumbs: Thumbs::new(view) };
                Pop { on, kind: Kind::Peek(Box::new(peek)), panels: vec![q], typed: false }
            }
        };
        if let Kind::Peek(q) = &mut p.kind {
            let shots: Vec<(isize, Rect)> = wins.iter().zip(&cells).map(|(w, c)| (w.0, rect(r.x + c.x + 8.0, r.y + c.y + HEAD, c.w - 16.0, SHOT.1).scale(k))).collect();
            q.thumbs.show(&shots, 7.0 * k);
            (q.id, q.x, q.wins, q.cells) = (id.into(), x, wins, cells);
        }
        self.peek = Some(p);
        self.hide_label();
        self.todo(P_PEEK | P_CUT);
    }

    // ---- Launchpad

    fn launchpad(&self, on: usize) -> Result<Pop> {
        let s = &self.screens[on];
        let c = &self.gfx.compositor;
        let (w, h) = s.px();
        let cover = s.cover(true, 0.22)?;
        let sheet = c.CreateContainerVisual()?;
        sheet.SetSize(Vector2 { X: w, Y: h })?;
        sheet.SetCenterPoint(Vector3 { X: w / 2.0, Y: h / 2.0, Z: 0.0 })?;
        let dots = self.gfx.layer()?;
        s.back.Children()?.InsertAtTop(&sheet)?;
        s.back.Children()?.InsertAtTop(&dots.visual)?;
        let time = Duration::from_millis(240);
        fade(&cover, Some(0.0), 1.0, time, Duration::ZERO)?;
        fade(&sheet, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&sheet, Some(1.15), 1.0, time)?;
        let r = rect((s.w - 260.0) / 2.0, 46.0, 260.0, 32.0);
        let p = Panel::new(s, &self.th.pal, r, 16.0)?;
        p.open((r.cx(), r.cy()), 200)?;
        let ids = self.apps.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        let l = Launchpad { field: Field::default(), page: 0, ids, cover, sheet, pages: vec![], dots };
        Ok(Pop { on, kind: Kind::Launchpad(Box::new(l)), panels: vec![p], typed: true })
    }
    fn paint_pages(&self, s: &Screen, l: &mut Launchpad) -> Result<()> {
        let per = COLS * ROWS;
        let n = l.ids.len().div_ceil(per).max(1);
        l.page = l.page.min(n - 1);
        while l.pages.len() > n {
            if let Some((p, _)) = l.pages.pop() {
                l.sheet.Children()?.Remove(&p.visual)?;
            }
        }
        while l.pages.len() < n {
            let p = self.gfx.layer()?;
            p.visual.SetOffset(Vector3 { X: l.pages.len() as f32 * s.px().0, Y: 0.0, Z: 0.0 })?;
            l.sheet.Children()?.InsertAtTop(&p.visual)?;
            l.pages.push((p, vec![(String::new(), false)]));
        }
        for ((page, drawn), apps) in l.pages.iter_mut().zip(l.ids.chunks(per).chain(std::iter::repeat(&[][..]))) {
            let now: Drawn = apps.iter().map(|a| (a.0.clone(), self.icon(&a.0).is_some())).collect();
            if now == *drawn {
                continue;
            }
            *drawn = now;
            page.paint(s.w, s.h, s.k, |p| {
                for (i, (id, name)) in apps.iter().enumerate() {
                    let (c, f) = (cell(s, i), face(cell(s, i)));
                    match self.icon(id) {
                        Some(b) => p.image_fit(&b, f, 1.0),
                        None => {
                            let air = f.w * (1.0 - icon::TILE) / 2.0;
                            p.fill(f.inset(air, air), f.w * 0.2, Color::WHITE.alpha(0.12));
                        }
                    }
                    p.text(name, rect(c.x + 6.0, f.bottom() + 2.0, c.w - 12.0, 20.0), TextStyle { size: 13.0, weight: MEDIUM, align: Align::Center, color: Color::WHITE, wrap: false });
                }
            })?;
        }
        let (n, on) = (l.pages.len(), l.page);
        l.dots.paint(s.w, 20.0, s.k, |p| {
            for i in 0..n * (n > 1) as usize {
                p.circle(s.w / 2.0 + (i as f32 - (n - 1) as f32 / 2.0) * 18.0, 10.0, 3.6, Color::WHITE.alpha(if i == on { 0.95 } else { 0.35 }));
            }
        })?;
        l.dots.visual.SetOffset(Vector3 { X: 0.0, Y: ((s.h - 124.0) * s.k).round(), Z: 0.0 })
    }
    pub fn turn(&mut self, to: usize) {
        let Some(Kind::Launchpad(l)) = self.pop.as_mut().map(|p| &mut p.kind) else { return };
        let to = to.min(l.pages.len().saturating_sub(1));
        if to != l.page {
            l.page = to;
            self.settle();
            self.todo(P_POP);
        }
    }
    /// Bring the page that is on to its place.
    fn settle(&self) {
        let Some(Pop { on, kind: Kind::Launchpad(l), .. }) = &self.pop else { return };
        let _ = go(&l.sheet, h!("Offset.X"), None, -(l.page as f32) * self.screens[*on].px().0, Some(Spring::new(14.0, 0.95)), Duration::ZERO);
    }
    /// Pull the pages along with the pointer, which has gone `by` since it was pressed.
    pub fn swipe(&self, by: f32) {
        let Some(Pop { on, kind: Kind::Launchpad(l), .. }) = &self.pop else { return };
        let s = &self.screens[*on];
        let end = if by > 0.0 { l.page == 0 } else { l.page + 1 >= l.pages.len() };
        let by = if end { by / 4.0 } else { by };
        let _ = go(&l.sheet, h!("Offset.X"), None, by * s.k - l.page as f32 * s.px().0, None, Duration::ZERO);
    }
    /// Let go of the pages: on to the next one, or back.
    pub fn swiped(&mut self, by: f32) {
        let Some(Kind::Launchpad(l)) = self.pop.as_ref().map(|p| &p.kind) else { return };
        let to = match by {
            b if b < -60.0 => l.page + 1,
            b if b > 60.0 => l.page.saturating_sub(1),
            _ => l.page,
        };
        self.turn(to);
        self.settle();
    }

    // ---- Mission Control

    fn overview(&self, on: usize) -> Result<Pop> {
        let s = &self.screens[on];
        let k = s.k;
        let (w, h) = s.px();
        let mut list: Vec<(&wins::Win, Rect)> = self
            .wins
            .iter()
            .filter(|w| !w.min && status::monitor_of(w.hwnd) == s.mon.id)
            .map(|w| (w, wins::frame(w.hwnd).offset(-s.mon.r.left as f32, -s.mon.r.top as f32)))
            .filter(|w| w.1.w > 1.0 && w.1.h > 1.0)
            .collect();
        // From left to right, so that windows travel as little as possible.
        list.sort_by(|a, b| a.1.cx().total_cmp(&b.1.cx()));
        let sizes: Vec<(f32, f32)> = list.iter().map(|l| (l.1.w, l.1.h)).collect();
        let area = rect(w * 0.05, 64.0 * k, w * 0.90, h - (64.0 + 172.0) * k);
        let to = layout::arrange(&sizes, area, 38.0 * k);
        let from: Vec<Rect> = list.iter().map(|l| l.1).collect();
        let cover = s.cover(false, 0.12)?;
        let outline = Frame::new(&self.gfx, (w, h), 4.0 * k, self.th.accent)?;
        s.back.Children()?.InsertAtTop(&outline.visual)?;
        let mut thumbs = Thumbs::new(s.view);
        let show: Vec<(isize, Rect)> = list.iter().map(|l| l.0.hwnd).zip(from.iter().copied()).collect();
        thumbs.show(&show, 9.0 * k);
        let title = Panel::new(s, &self.th.pal, rect(0.0, 0.0, 80.0, 28.0), 14.0)?;
        let wins = list.iter().map(|l| (l.0.hwnd, l.0.title.clone(), self.app_of(l.0).0)).collect();
        let o = Overview { k, wins, from, to, thumbs, start: Instant::now(), back: false, cover, outline, over: None };
        Ok(Pop { on, kind: Kind::Overview(Box::new(o)), panels: vec![title], typed: false })
    }
    /// One step of the windows' flight.
    pub fn frame(&mut self) {
        let Some(Kind::Overview(o)) = self.pop.as_mut().map(|p| &mut p.kind) else { return win::timer(self.main(), FRAME, 0) };
        let t = (o.start.elapsed().as_secs_f32() / if o.back { 0.20 } else { 0.28 }).min(1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        let e = if o.back { 1.0 - e } else { e };
        let mix = |a: f32, b: f32| a + (b - a) * e;
        let now: Vec<(isize, Rect)> = o.wins.iter().zip(o.from.iter().zip(&o.to)).map(|(w, (a, b))| (w.0, rect(mix(a.x, b.x), mix(a.y, b.y), mix(a.w, b.w), mix(a.h, b.h)))).collect();
        o.thumbs.morph(&now);
        if t >= 1.0 {
            let back = o.back;
            win::timer(self.main(), FRAME, 0);
            if back {
                if let Some(Kind::Overview(o)) = self.pop.as_mut().map(|p| &mut p.kind) {
                    o.thumbs.clear();
                }
                self.close(false);
            }
        }
    }
    pub fn leave_overview(&mut self, to: Option<isize>) {
        if let Some(p) = &mut self.pop {
            if let Kind::Overview(o) = &mut p.kind {
                if o.back {
                    return;
                }
                (o.back, o.start, o.over) = (true, Instant::now(), None);
                let _ = o.outline.hide(Duration::ZERO);
                let _ = p.panels[0].glass.hide();
            }
        }
        if let Some(h) = to {
            wins::focus(h);
        }
        win::timer(self.main(), FRAME, 10);
    }

    // ---- Switcher

    pub fn switch(&mut self, by: i32) {
        if let Some(Kind::Switcher { apps, pick }) = self.pop.as_mut().map(|p| &mut p.kind) {
            let n = apps.len() as i32;
            *pick = (*pick as i32 + by).rem_euclid(n.max(1)) as usize;
            return self.todo(P_POP);
        }
        self.close(false);
        self.wins = wins::list();
        let mut apps: Vec<(String, String)> = vec![];
        for w in &self.wins {
            let a = self.app_of(w);
            if !apps.contains(&a) {
                apps.push(a);
            }
        }
        if apps.is_empty() || self.screens.is_empty() {
            return;
        }
        let on = self.here();
        let s = &self.screens[on];
        let n = apps.len();
        let side = ((s.w - 80.0) / n as f32).min(112.0);
        let (w, h) = (side * n as f32 + 28.0, side + 44.0);
        let r = rect((s.w - w) / 2.0, (s.h - h) / 2.0, w, h);
        let Ok(p) = Panel::new(s, &self.th.pal, r, 28.0) else { return };
        let _ = p.glass.show();
        let pick = if by > 0 { 1 % n } else { n - 1 };
        self.opened(Pop { on, kind: Kind::Switcher { apps, pick }, panels: vec![p], typed: false });
    }
    pub fn commit(&mut self) {
        let to = match self.pop.as_ref().map(|p| &p.kind) {
            Some(Kind::Switcher { apps, pick }) => apps.get(*pick).map(|a| a.0.clone()),
            _ => return,
        };
        self.close(false);
        if let Some(id) = to {
            self.raise(&id);
        }
    }

    // ---- Spotlight

    fn hits(&self, q: &str) -> Vec<Hit> {
        let mut out = vec![];
        let q = q.trim();
        if q.is_empty() {
            return out;
        }
        let glyph = |g, c| Pic::Glyph(g, rgb(c));
        if let Some(v) = calc::eval(q) {
            out.push(Hit { title: format!("{q} = {v}"), sub: "Calculator".into(), pic: glyph('\u{E8EF}', 0xff9f0a), act: Act::Nothing });
        }
        let mut found: Vec<(i32, Hit)> = vec![];
        for (n, a) in search::best(q, &self.apps, |a| &a.name, 6) {
            found.push((n + 40, Hit { title: a.name.clone(), sub: "App".into(), pic: Pic::App(a.id.clone()), act: Act::Launch(a.id.clone()) }));
        }
        for (n, p) in search::best(q, &PAGES, |p| p.0, 3) {
            found.push((n, Hit { title: p.0.into(), sub: "Settings".into(), pic: glyph('\u{E713}', 0x8e8e93), act: Act::Open(format!("ms-settings:{}", p.1)) }));
        }
        let own = [
            ("All apps", Act::Launchpad),
            ("Task view", Act::Overview),
            ("Downloads", Act::Dock(DOWNLOADS.into())),
            ("Lock", Act::Lock),
            ("Sleep", Act::Sleep),
            ("Restart", Act::Ask(Power::Restart)),
            ("Shut down", Act::Ask(Power::ShutDown)),
            ("Empty Recycle Bin", Act::EmptyTrash),
            ("Dark mode", Act::Dark),
        ];
        for (n, o) in search::best(q, &own, |o| o.0, 2) {
            if o.1 == Act::Sleep && !status::can_sleep() {
                continue;
            }
            let pic = match o.0 {
                "Downloads" => Pic::App(DOWNLOADS.into()),
                "All apps" => Pic::App(LAUNCHPAD.into()),
                _ => glyph('\u{E945}', 0x5e5ce6),
            };
            found.push((n + 20, Hit { title: o.0.into(), sub: "Command".into(), pic, act: o.1.clone() }));
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        out.extend(found.into_iter().map(|f| f.1).take(6));
        let room = 8usize.saturating_sub(out.len()).max(2);
        for (_, (name, path)) in search::best(q, &self.files, |f| &f.0, room) {
            let folder = std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
            let pic = if std::path::Path::new(name).extension().is_some() { glyph('\u{E8A5}', 0x64a8ff) } else { glyph('\u{E8B7}', 0x46aef0) };
            out.push(Hit { title: name.clone(), sub: folder, pic, act: Act::Open(path.clone()) });
        }
        let web: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        out.push(Hit { title: format!("Search the web for “{q}”"), sub: "Web".into(), pic: glyph('\u{E774}', 0x30b0c7), act: Act::Open(format!("https://www.google.com/search?q={web}")) });
        out
    }
    /// The text has changed: look again.
    pub fn search(&mut self) {
        let Some(mut p) = self.pop.take() else { return };
        match &mut p.kind {
            Kind::Spotlight { field, hits, pick } => {
                *hits = self.hits(&field.text);
                *pick = 0;
                let r = p.panels[0].r;
                let h = FIELD + if hits.is_empty() { 0.0 } else { hits.len() as f32 * LINE + 16.0 };
                if r.h != h {
                    let _ = p.panels[0].place(Rect { h, ..r }, Some(GROW));
                }
            }
            Kind::Launchpad(l) => {
                let all = &self.apps;
                l.ids = if l.field.text.trim().is_empty() {
                    all.iter().map(|a| (a.id.clone(), a.name.clone())).collect()
                } else {
                    search::best(&l.field.text, all, |a| &a.name, 35).into_iter().map(|a| (a.1.id.clone(), a.1.name.clone())).collect()
                };
                l.page = 0;
                let _ = go(&l.sheet, h!("Offset.X"), None, 0.0, None, Duration::ZERO);
            }
            _ => {}
        }
        self.pop = Some(p);
        self.todo(P_POP);
    }
    pub fn typed(&mut self, c: char) {
        if let Some(f) = self.field() {
            f.insert(&c.to_string());
            self.search();
        }
    }
    pub fn key(&mut self, k: u16, ctrl: bool) {
        const ENTER: u16 = 0x0D;
        const ESC: u16 = 0x1B;
        let Some(p) = &mut self.pop else { return };
        let empty = match &p.kind {
            Kind::Spotlight { field, .. } => field.text.is_empty(),
            Kind::Launchpad(l) => l.field.text.is_empty(),
            _ => return,
        };
        match (&mut p.kind, k) {
            (_, ESC) if empty => self.close(true),
            (_, ESC) => {
                if let Some(f) = self.field() {
                    *f = Field::default();
                }
                self.search();
            }
            (Kind::Spotlight { hits, pick, .. }, 0x26 | 0x28) if !hits.is_empty() => {
                *pick = (*pick + if k == 0x28 { 1 } else { hits.len() - 1 }) % hits.len();
                self.todo(P_POP);
            }
            (Kind::Spotlight { pick, .. }, ENTER) => {
                let n = *pick;
                self.pick(n);
            }
            (Kind::Launchpad(l), ENTER) if !empty => {
                if let Some((id, _)) = l.ids.first().cloned() {
                    self.act(Act::Launch(id));
                }
            }
            (Kind::Launchpad(l), 0x25 | 0x27) if empty => {
                let to = if k == 0x27 { l.page + 1 } else { l.page.saturating_sub(1) };
                self.turn(to);
            }
            _ => {
                let changed = self.field().is_some_and(|f| f.key(k, ctrl));
                if changed {
                    self.search();
                } else {
                    self.todo(P_POP);
                }
            }
        }
    }
    /// Take line `n` of whatever is open.
    pub fn pick(&mut self, n: usize) {
        if let Some(Kind::Switcher { pick, .. }) = self.pop.as_mut().map(|p| &mut p.kind) {
            *pick = n;
            return self.commit();
        }
        if let Some(a) = self.hit(n).map(|h| h.act.clone()).filter(|a| *a != Act::Nothing) {
            self.close(false);
            self.act(a);
        }
    }

    /// The list of notifications is as long as there are some.
    pub fn fit_notes(&mut self) {
        let n = self.notes.len().min(5) as f32;
        if let Some(p) = self.pop.as_mut().filter(|p| matches!(p.kind, Kind::Notes)) {
            let r = p.panels[1].r;
            let h = if n > 0.0 { 40.0 + n * (NOTE + 6.0) + 6.0 } else { 54.0 };
            let _ = p.panels[1].place(Rect { h, ..r }, Some(GROW));
            self.todo(P_POP | P_CUT);
        }
    }

    // ---- Painting

    pub fn paint_pop(&mut self) {
        let Some(mut p) = self.pop.take() else { return };
        let _ = self.paint(&mut p);
        self.pop = Some(p);
    }
    pub fn paint_peek(&mut self) {
        let Some(mut p) = self.peek.take() else { return };
        let _ = self.paint(&mut p);
        self.peek = Some(p);
    }
    fn paint(&self, p: &mut Pop) -> Result<()> {
        let mouse = self.mouse.filter(|m| m.0 == p.on).map(|m| (m.1, m.2));
        let t = &self.th;
        let Pop { kind, panels, on, .. } = p;
        match kind {
            Kind::Menu { rows, pick, .. } => panels[0].paint(t, mouse, |ui| draw_menu(ui, rows, *pick)),
            Kind::Spotlight { field, hits, pick } => panels[0].paint(t, mouse, |ui| self.draw_spotlight(ui, field, hits, *pick)),
            Kind::Launchpad(l) => {
                self.paint_pages(&self.screens[*on], l)?;
                panels[0].paint(t, mouse, |ui| {
                    let a = ui.area();
                    ui.icon('\u{E721}', rect(8.0, 0.0, 22.0, a.h), 13.0, ui.t.dim);
                    draw_field(ui, &l.field, "Search", rect(34.0, 0.0, a.w - 44.0, a.h), 13.5);
                })
            }
            Kind::Overview(o) => {
                let Some((i, w)) = o.over.and_then(|i| Some((i, o.wins.get(i)?))) else { return panels[0].glass.hide() };
                let at = o.to[i].scale(1.0 / o.k);
                let wide = (self.gfx.shared.measure(&w.1, 13.0, MEDIUM, None).0.ceil() + 54.0).min(at.w.max(200.0));
                panels[0].place(rect(at.cx() - wide / 2.0, at.bottom() + 10.0, wide, 28.0), None)?;
                panels[0].paint(t, None, |ui| {
                    if let Some(b) = self.icon(&w.2) {
                        ui.p.image_fit(&b, rect(9.0, 3.0, 22.0, 22.0), 1.0);
                    }
                    ui.text(&w.1, rect(36.0, 0.0, wide - 46.0, 28.0), 13.0, MEDIUM, ui.t.text, Align::Left);
                })?;
                panels[0].glass.show()
            }
            Kind::Switcher { apps, pick } => panels[0].paint(t, None, |ui| {
                let a = ui.area();
                let side = (a.w - 28.0) / apps.len() as f32;
                for (i, (id, name)) in apps.iter().enumerate() {
                    let r = rect(14.0 + i as f32 * side, 14.0, side, side);
                    if i == *pick {
                        ui.p.fill(r.inset(2.0, 2.0), 20.0, ui.t.hover.alpha(0.18));
                        // A long name may reach under its neighbours, but not over the edge.
                        let w = (ui.p.measure(name, 13.0, MEDIUM) + 8.0).min(a.w - 24.0);
                        let x = (r.cx() - w / 2.0).clamp(12.0, a.w - 12.0 - w);
                        ui.text(name, rect(x, r.bottom() + 2.0, w, 22.0), 13.0, MEDIUM, ui.t.text, Align::Center);
                    }
                    if let Some(b) = self.icon(id) {
                        ui.p.image_fit(&b, r.inset(side * 0.07, side * 0.07), 1.0);
                    }
                    ui.spot(r, Act::Pick(i));
                }
            }),
            Kind::Peek(q) => panels[0].paint(t, mouse, |ui| {
                let icon = self.icon(&q.id);
                for ((h, title), r) in q.wins.iter().zip(&q.cells) {
                    let over = ui.spot(*r, Act::Focus(*h));
                    if over {
                        ui.p.fill(*r, 12.0, ui.t.hover);
                    }
                    if let Some(b) = &icon {
                        ui.p.image_fit(b, rect(r.x + 7.0, r.y + 5.0, 20.0, 20.0), 1.0);
                        // Seen only where there is no picture of the window.
                        ui.p.image_fit(b, rect(r.cx() - 28.0, r.y + HEAD + SHOT.1 / 2.0 - 28.0, 56.0, 56.0), 1.0);
                    }
                    ui.text(title, rect(r.x + 32.0, r.y, r.w - if over { 64.0 } else { 40.0 }, HEAD), 12.5, MEDIUM, ui.t.text, Align::Left);
                    if over {
                        let x = rect(r.right() - 28.0, r.y + 4.0, 22.0, 22.0);
                        if ui.spot(x, Act::Close(*h)) {
                            ui.p.fill(x, 7.0, rgb(0xe81123));
                            ui.icon('\u{E711}', x, 10.0, Color::WHITE);
                        } else {
                            ui.icon('\u{E711}', x, 10.0, ui.t.text);
                        }
                    }
                }
            }),
            Kind::Control => panels[0].paint(t, mouse, |ui| self.draw_control(ui)),
            Kind::Notes => {
                let now = status::clock().1;
                panels[0].paint(t, mouse, |ui| draw_month(ui, now))?;
                panels[1].paint(t, mouse, |ui| self.draw_notes(ui))
            }
            Kind::About(lines) => panels[0].paint(t, mouse, |ui| draw_about(ui, lines)),
            Kind::Confirm(what) => {
                let what = *what;
                panels[0].paint(t, mouse, |ui| draw_confirm(ui, what))
            }
        }
    }

    pub fn draw_bar(&self, ui: &mut crate::ui::Ui, on: usize, w: f32, light: bool) {
        let ink = if light { Color::WHITE } else { Color::BLACK.alpha(0.88) };
        let open = self.pop.as_ref().filter(|p| p.on == on).and_then(|p| p.act());
        let place = |ui: &mut crate::ui::Ui, r: Rect, act: Act| {
            if open.as_ref() == Some(&act) {
                ui.p.fill(r.inset(0.0, 2.0), 12.0, ink.alpha(0.22));
            }
            ui.spot(r, act);
        };
        place(ui, rect(8.0, 0.0, 36.0, BAR), Act::Menu(Which::Logo));
        crate::art::logo(ui.p, rect(18.0, 6.0, 15.0, 15.0), ink);
        let mut x = 46.0;
        for (i, (which, title)) in crate::menus::titles(&self.front_app.0, &self.front_app.1).into_iter().enumerate() {
            let weight = if i == 0 { 720 } else { MEDIUM };
            let wide = ui.p.measure(&title, 13.0, weight).ceil() + 20.0;
            let r = rect(x, 0.0, wide, BAR);
            place(ui, r, Act::Menu(which));
            ui.text(&title, r, 13.0, weight, ink, Align::Center);
            x += wide;
        }
        // The right side, from the edge inwards.
        let mut right = w - 8.0;
        let mut take = |wide: f32| {
            right -= wide;
            rect(right, 0.0, wide, BAR)
        };
        let r = take(ui.p.measure(&self.clock, 13.0, MEDIUM).ceil() + 18.0);
        place(ui, r, Act::Notes);
        ui.text(&self.clock, r, 13.0, MEDIUM, ink, Align::Center);

        let r = take(34.0);
        place(ui, r, Act::Control);
        for (i, y) in [8.0, 15.0].into_iter().enumerate() {
            let b = rect(r.cx() - 8.0, y, 16.0, 5.6);
            ui.p.stroke(b, 2.8, 1.2, ink);
            ui.p.circle(if i == 0 { b.x + 2.8 } else { b.right() - 2.8 }, b.cy(), 2.8, ink);
        }
        let r = take(30.0);
        place(ui, r, Act::Spotlight);
        ui.icon('\u{E721}', r, 14.0, ink);

        let r = take(32.0);
        place(ui, r, Act::Menu(Which::Wifi));
        match &self.net {
            Some(n) if n.wifi => {
                ui.icon('\u{E701}', r, 15.0, ink.alpha(0.35));
                ui.icon(['\u{E872}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}', '\u{E701}'][n.bars.min(5) as usize], r, 15.0, ink);
            }
            Some(_) => ui.icon('\u{E839}', r, 15.0, ink),
            None => ui.icon('\u{EB5E}', r, 15.0, ink.alpha(0.6)),
        }
        if let Some(b) = self.battery {
            let label = format!("{}%", b.percent);
            let wide = ui.p.measure(&label, 12.0, MEDIUM).ceil();
            let r = take(wide + 46.0);
            place(ui, r, Act::Menu(Which::Battery));
            ui.text(&label, rect(r.x + 8.0, 0.0, wide + 2.0, BAR), 12.0, MEDIUM, ink, Align::Left);
            let c = rect(r.x + wide + 13.0, 8.5, 22.0, 11.0);
            ui.p.stroke(c, 3.4, 1.0, ink.alpha(0.5));
            ui.p.fill(rect(c.right() + 1.2, c.cy() - 2.0, 1.6, 4.0), 0.8, ink.alpha(0.5));
            let fill = if b.charging || b.plugged {
                rgb(0x34c759)
            } else if b.percent <= 20 {
                rgb(0xff3b30)
            } else {
                ink
            };
            ui.p.fill(rect(c.x + 2.0, c.y + 2.0, 18.0 * b.percent as f32 / 100.0, 7.0), 1.8, fill);
            if b.charging {
                ui.p.svg("M13 1 L5 13 L11 13 L9 23 L19 9 L12.5 9 Z", rect(c.cx() - 5.5, c.cy() - 5.5, 11.0, 11.0), 24.0, Color::WHITE);
            }
        }
        for (i, (_, b)) in self.extras.iter().enumerate().rev() {
            let r = take(26.0);
            // Never over the menus.
            if r.x < x + 40.0 {
                break;
            }
            ui.p.image_fit(b, r.center(16.0, 16.0), 1.0);
            ui.spot(r, Act::Extra(i));
        }
    }

    fn draw_spotlight(&self, ui: &mut crate::ui::Ui, f: &Field, hits: &[Hit], pick: usize) {
        let a = ui.area();
        ui.icon('\u{E721}', rect(16.0, 0.0, 32.0, FIELD), 20.0, ui.t.dim);
        draw_field(ui, f, "Search", rect(58.0, 0.0, a.w - 80.0, FIELD), 22.0);
        if hits.is_empty() {
            return;
        }
        ui.p.fill(rect(16.0, FIELD - 0.5, a.w - 32.0, 1.0), 0.0, ui.t.line);
        for (i, h) in hits.iter().enumerate() {
            let r = rect(8.0, FIELD + 8.0 + i as f32 * LINE, a.w - 16.0, LINE);
            ui.spot(r, Act::Pick(i));
            let on = i == pick;
            if on {
                ui.p.fill(r.inset(0.0, 1.0), 14.0, ui.t.accent);
            }
            let q = rect(r.x + 10.0, r.y + 6.0, 34.0, 34.0);
            match &h.pic {
                Pic::App(id) => {
                    if let Some(b) = self.icon(id) {
                        ui.p.image_fit(&b, q.inset(-1.0, -1.0), 1.0);
                    }
                }
                Pic::Glyph(g, c) => {
                    ui.p.fill_gradient(q.inset(2.0, 2.0), 7.5, &[(0.0, c.mix(Color::WHITE, 0.22)), (1.0, *c)], false);
                    ui.icon(*g, q, 16.0, Color::WHITE);
                }
            }
            let (ink, soft) = if on { (Color::WHITE, Color::WHITE.alpha(0.75)) } else { (ui.t.text, ui.t.dim) };
            let x = q.right() + 12.0;
            ui.text(&h.title, rect(x, r.y + 5.0, r.right() - x - 12.0, 20.0), 14.0, MEDIUM, ink, Align::Left);
            ui.text(&h.sub, rect(x, r.y + 23.0, r.right() - x - 12.0, 16.0), 11.5, REGULAR, soft, Align::Left);
        }
    }

    fn draw_control(&self, ui: &mut crate::ui::Ui) {
        let mut a = ui.area().inset(12.0, 12.0);
        let top = a.cut_top(124.0);
        let half = top.columns(2, 10.0);
        ui.card(half[0], 18.0);
        let on = |v: Option<bool>| v == Some(true);
        let state = |v: Option<bool>| match v {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Not available",
        };
        let net = self.net.as_ref().filter(|n| n.wifi && on(self.radios.0)).map_or(state(self.radios.0), |n| n.name.as_str());
        let rows = [('\u{E701}', "Wi-Fi", net, on(self.radios.0), Act::Wifi), ('\u{E702}', "Bluetooth", state(self.radios.1), on(self.radios.1), Act::Bluetooth)];
        for (i, (g, name, sub, on, act)) in rows.into_iter().enumerate() {
            let r = rect(half[0].x + 12.0, half[0].y + 16.0 + i as f32 * 52.0, 36.0, 36.0);
            ui.round(r, g, on, act);
            let w = half[0].right() - r.right() - 16.0;
            ui.text(name, rect(r.right() + 9.0, r.y + 1.0, w, 18.0), 13.0, 600, ui.t.text, Align::Left);
            ui.text(sub, rect(r.right() + 9.0, r.y + 18.0, w, 16.0), 11.0, REGULAR, ui.t.dim, Align::Left);
        }
        let mut side = half[1];
        let focus = side.cut_top(57.0);
        let over = ui.spot(focus, Act::Open("ms-settings:quiethours".into()));
        ui.card(focus, 18.0);
        if over {
            ui.p.fill(focus, 18.0, ui.t.hover);
        }
        let moon = rect(focus.x + 12.0, focus.y + 10.5, 36.0, 36.0);
        ui.p.fill(moon, moon.h, ui.t.hover);
        ui.icon('\u{E708}', moon, moon.h * 0.46, ui.t.text);
        ui.text("Focus", rect(focus.x + 57.0, focus.y, 80.0, focus.h), 13.0, 600, ui.t.text, Align::Left);
        side.cut_top(10.0);
        let small = side.columns(2, 10.0);
        for (r, g, name, act) in [(small[0], '\u{E793}', "Dark mode", Act::Dark), (small[1], '\u{EC15}', "Cast", Act::Open("ms-settings-connectabledevices:devicediscovery".into()))] {
            let lit = act == Act::Dark && ui.t.dark;
            let over = ui.spot(r, act);
            ui.card(r, 18.0);
            if over {
                ui.p.fill(r, 18.0, ui.t.hover);
            }
            ui.icon(g, rect(r.x, r.y + 7.0, r.w, 26.0), 18.0, if lit { rgb(0x7cc4ff) } else { ui.t.text });
            ui.text(name, rect(r.x, r.y + 34.0, r.w, 16.0), 10.0, MEDIUM, ui.t.text, Align::Center);
        }
        for (name, v, g, act) in [("Brightness", self.bright, '\u{E706}', Act::Brightness), ("Volume", self.volume, '\u{E767}', Act::Volume)] {
            a.cut_top(10.0);
            let r = a.cut_top(60.0);
            ui.card(r, 18.0);
            ui.text(name, rect(r.x + 14.0, r.y + 7.0, 160.0, 18.0), 12.5, 600, ui.t.text, Align::Left);
            let bar = rect(r.x + 12.0, r.y + 29.0, r.w - 24.0, 22.0);
            match v {
                Some(v) => ui.slider(bar, v, g, act),
                None => ui.text("Not available for this device", bar, 11.5, REGULAR, ui.t.dim, Align::Left),
            }
        }
        a.cut_top(10.0);
        let r = a;
        ui.card(r, 18.0);
        let pic = rect(r.x + 10.0, r.y + (r.h - 50.0) / 2.0, 50.0, 50.0);
        match &self.cover {
            Some(b) => ui.p.image(b, pic, 9.0, 1.0),
            None => {
                ui.p.fill(pic, 9.0, ui.t.hover);
                ui.icon('\u{E8D6}', pic, 20.0, ui.t.dim);
            }
        }
        let (title, artist, playing) = self.playing.as_ref().map_or(("Nothing playing", "", false), |p| (p.title.as_str(), p.artist.as_str(), p.on));
        let x = pic.right() + 11.0;
        let wide = r.right() - x - 106.0;
        ui.text(title, rect(x, r.cy() - 18.0, wide, 18.0), 13.0, 600, ui.t.text, Align::Left);
        ui.text(artist, rect(x, r.cy() + 1.0, wide, 16.0), 11.5, REGULAR, ui.t.dim, Align::Left);
        use status::Media::*;
        for (i, (g, m)) in [('\u{F8AC}', Back), (if playing { '\u{F8AE}' } else { '\u{F5B0}' }, Toggle), ('\u{F8AD}', Next)].into_iter().enumerate() {
            let b = rect(r.right() - 102.0 + i as f32 * 32.0, r.cy() - 15.0, 30.0, 30.0);
            if ui.spot(b, Act::Media(m)) {
                ui.p.fill(b, 15.0, ui.t.hover);
            }
            ui.icon(g, b, if i == 1 { 18.0 } else { 14.0 }, if self.playing.is_some() { ui.t.text } else { ui.t.faint });
        }
    }

    fn draw_notes(&self, ui: &mut crate::ui::Ui) {
        let a = ui.area();
        if self.notes.is_empty() {
            return ui.text("No new notifications", a, 13.0, MEDIUM, ui.t.dim, Align::Center);
        }
        ui.text("Notifications", rect(16.0, 8.0, 200.0, 26.0), 14.0, 650, ui.t.text, Align::Left);
        ui.button(rect(a.w - 90.0, 9.0, 78.0, 24.0), "Clear all", false, Act::Dismiss(None));
        for (i, n) in self.notes.iter().take(5).enumerate() {
            let r = rect(8.0, 40.0 + i as f32 * (NOTE + 6.0), a.w - 16.0, NOTE);
            ui.card(r, 15.0);
            ui.text(&n.app, rect(r.x + 14.0, r.y + 7.0, r.w - 50.0, 14.0), 11.0, MEDIUM, ui.t.dim, Align::Left);
            ui.text(&n.title, rect(r.x + 14.0, r.y + 23.0, r.w - 28.0, 18.0), 13.0, 620, ui.t.text, Align::Left);
            ui.text(&n.body, rect(r.x + 14.0, r.y + 43.0, r.w - 28.0, 18.0), 12.5, REGULAR, ui.t.text, Align::Left);
            let x = rect(r.right() - 27.0, r.y + 6.0, 18.0, 18.0);
            let over = ui.spot(x, Act::Dismiss(Some(n.id)));
            ui.icon('\u{E711}', x, 9.0, if over { ui.t.text } else { ui.t.faint });
        }
    }
}

fn draw_menu(ui: &mut crate::ui::Ui, rows: &[Row], pick: Option<usize>) {
    let a = ui.area();
    let mut y = EDGE;
    let marks = rows.iter().any(|r| r.check);
    let x = if marks { 28.0 } else { 16.0 };
    for (i, row) in rows.iter().enumerate() {
        let h = row_height(row);
        let r = rect(5.0, y, a.w - 10.0, h);
        y += h;
        if row.is_line() {
            ui.p.fill(rect(16.0, r.cy() - 0.5, a.w - 32.0, 1.0), 0.0, ui.t.line);
            continue;
        }
        ui.spot(r, Act::Pick(i));
        let on = pick == Some(i);
        if on {
            ui.p.fill(r, 8.0, ui.t.accent);
        }
        let ink = if on {
            Color::WHITE
        } else if row.live {
            ui.t.text
        } else {
            ui.t.faint
        };
        if row.check {
            ui.icon('\u{E73E}', rect(10.0, r.y, 14.0, r.h), 10.0, ink);
        }
        ui.text(&row.label, rect(x, r.y, a.w - x - 12.0, r.h), 13.0, REGULAR, ink, Align::Left);
        ui.text(row.key, rect(0.0, r.y, a.w - 16.0, r.h), 13.0, REGULAR, if on { Color::WHITE } else { ui.t.faint }, Align::Right);
    }
}

fn draw_field(ui: &mut crate::ui::Ui, f: &Field, hint: &str, r: Rect, size: f32) {
    let head = ui.p.measure(&f.text[..f.at(f.caret)], size, REGULAR);
    let room = r.w - 4.0;
    // Keep the caret in view when the text gets too long.
    let shift = (head - room).max(0.0);
    ui.p.clip(rect(r.x - 1.0, r.y, r.w + 2.0, r.h));
    if f.text.is_empty() {
        ui.text(hint, r, size, REGULAR, ui.t.faint, Align::Left);
    }
    ui.text(&f.text, rect(r.x - shift, r.y, 4000.0, r.h), size, REGULAR, ui.t.text, Align::Left);
    let high = size * 1.22;
    ui.p.fill(rect(r.x + head - shift, r.cy() - high / 2.0, 1.8, high), 0.9, ui.t.accent);
    ui.p.unclip();
}

fn draw_month(ui: &mut crate::ui::Ui, now: SYSTEMTIME) {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let a = ui.area();
    ui.text(MONTHS[(now.wMonth as usize - 1) % 12], rect(20.0, 12.0, 180.0, 24.0), 16.0, 700, rgb(0xff453a), Align::Left);
    ui.text(&now.wYear.to_string(), rect(0.0, 12.0, a.w - 20.0, 24.0), 13.0, MEDIUM, ui.t.dim, Align::Right);
    let (first, days) = layout::month(now.wYear as i32, now.wMonth as u32);
    let w = (a.w - 28.0) / 7.0;
    let place = |n: u32, row: f32| rect(14.0 + (n % 7) as f32 * w, 44.0 + row * 30.0, w, 28.0);
    for (i, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        ui.text(d, place(i as u32, 0.0), 11.0, 600, ui.t.dim, Align::Center);
    }
    for d in 1..=days {
        let n = first + d - 1;
        let r = place(n, 1.0 + (n / 7) as f32);
        let today = d == now.wDay as u32;
        if today {
            ui.p.circle(r.cx(), r.cy(), 13.5, rgb(0xff453a));
        }
        let ink = if today {
            Color::WHITE
        } else if matches!(n % 7, 0 | 6) {
            ui.t.dim
        } else {
            ui.t.text
        };
        ui.text(&d.to_string(), r, 13.0, if today { 700 } else { MEDIUM }, ink, Align::Center);
    }
}

fn draw_about(ui: &mut crate::ui::Ui, lines: &[(&str, String)]) {
    let a = ui.area();
    crate::art::logo(ui.p, rect(a.cx() - 42.0, 34.0, 84.0, 84.0), ui.t.text);
    ui.text(&lines[0].1, rect(16.0, 138.0, a.w - 32.0, 30.0), 21.0, 700, ui.t.text, Align::Center);
    for (i, (name, value)) in lines[1..].iter().enumerate() {
        let y = 184.0 + i as f32 * 26.0;
        ui.text(name, rect(14.0, y, 72.0, 22.0), 12.0, 600, ui.t.text, Align::Right);
        ui.text(value, rect(94.0, y, a.w - 108.0, 22.0), 12.0, REGULAR, ui.t.dim, Align::Left);
    }
    ui.button(rect(a.cx() - 55.0, a.h - 56.0, 110.0, 28.0), "More info", false, Act::Open("ms-settings:about".into()));
}

fn draw_confirm(ui: &mut crate::ui::Ui, what: Power) {
    let a = ui.area();
    let (title, yes) = match what {
        Power::Restart => ("Do you want to restart your PC now?", "Restart"),
        Power::ShutDown => ("Do you want to shut down your PC now?", "Shut down"),
        Power::LogOut => ("Do you want to close all apps and sign out now?", "Sign out"),
    };
    crate::art::logo(ui.p, rect(a.cx() - 20.0, 24.0, 40.0, 40.0), ui.t.text);
    ui.para(title, rect(20.0, 80.0, a.w - 40.0, 40.0), 14.0, 650, ui.t.text, Align::Center);
    ui.para("Save your work first. Programs with unsaved changes may lose them.", rect(20.0, 126.0, a.w - 40.0, 34.0), 11.5, REGULAR, ui.t.dim, Align::Center);
    let b = rect(16.0, a.h - 50.0, a.w - 32.0, 32.0).columns(2, 8.0);
    ui.button(b[0], "Cancel", false, Act::Cancel);
    ui.button(b[1], yes, true, Act::Power(what));
}
