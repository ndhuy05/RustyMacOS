//! Everything that opens over the desktop: menus, Spotlight, Launchpad, Mission Control and the rest.
use crate::act::{Act, Power, Setting, Which};
use crate::menus::{Row, PAGES};
use crate::shell::{Shell, DOWNLOADS, FRAME, LAUNCHPAD, P_CUT, P_PEEK, P_POP};
use crate::signs::{self, Sign};
use crate::sys::util::{clipboard, reg_u32};
use crate::sys::{status, wins};
use crate::ui::{Panel, Screen, BAR, MEDIUM, REGULAR};
use crate::win;
use rusty_core::{calc, icon, layout, search};
use smooth_compose::glass::{fade, go};
use smooth_compose::live::UNDER;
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

/// All apps, below a field to search them.
pub struct Launchpad {
    pub field: Field,
    ids: Vec<(String, String)>,
    cols: usize,
    /// Moves behind a hole as large as the list.
    sheet: ContainerVisual,
    /// Each with the apps that are on it, and which of their icons.
    rows: Vec<(Layer, Drawn)>,
    down: f32,
}
type Drawn = Vec<(String, bool)>;
const COLS: usize = 7;
/// From one app to the next, across and down.
const CELL: (f32, f32) = (114.75, 102.0);
/// Above the first row, and below the last.
const HEM: f32 = 4.75;
/// Left and right of the rows together.
const SIDES: f32 = 40.25;

/// How wide the list is with so many columns.
fn apps_wide(cols: usize) -> f32 {
    (cols as f32 * CELL.0 + SIDES).max(FIELD.0)
}
/// Place of the `n`th app in it.
fn cell(n: usize, cols: usize) -> Rect {
    rect((apps_wide(cols) - cols as f32 * CELL.0) / 2.0 + (n % cols) as f32 * CELL.0, HEM + (n / cols) as f32 * CELL.1, CELL.0, CELL.1)
}
fn rows_high(apps: usize, cols: usize) -> f32 {
    apps.div_ceil(cols) as f32 * CELL.1 + 2.0 * HEM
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
    /// `taken` is the line that blinks because it was chosen.
    Menu {
        which: Which,
        rows: Vec<Row>,
        pick: Option<usize>,
        bar: bool,
        taken: Option<usize>,
    },
    Spotlight {
        field: Field,
        hits: Vec<Hit>,
        pick: usize,
        down: f32,
    },
    Launchpad(Box<Launchpad>),
    Overview(Box<Overview>),
    Switcher {
        apps: Vec<(String, String)>,
        pick: usize,
    },
    Control,
    Notes,
    About(Vec<(&'static str, String)>),
    Confirm(Power),
}
impl Kind {
    /// How long it takes to go. Menus, panels and Spotlight are measured on recordings of macOS.
    pub fn farewell(&self) -> Duration {
        Duration::from_millis(match self {
            Kind::Menu { .. } | Kind::Control | Kind::Notes => 225,
            Kind::Spotlight { .. } | Kind::Launchpad(_) => 300,
            _ => 110,
        })
    }
    pub fn fade_out(&self) {
        if let Kind::Overview(o) = self {
            let _ = fade(&o.cover, None, 0.0, Duration::from_millis(90), Duration::ZERO);
            let _ = o.outline.hide(Duration::ZERO);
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

// All of these are measured on pictures of macOS 27.
const ROW: f32 = 24.0;
const GAP: f32 = 11.0;
const EDGE: f32 = 5.0;
/// How far the light behind an open title reaches beyond its place in the menu bar.
const PILL: f32 = 4.0;
/// The field of Spotlight, and how round what is found with it.
const FIELD: (f32, f32) = (520.0, 86.5);
const ROUND: f32 = 35.3;
/// From one line of the results to the next, and above the first.
const LINE: f32 = 63.5;
const INSET: f32 = 12.0;
/// How high the list of all apps gets.
const APPS: f32 = 519.5;
/// The column of notifications, the air around it for what sticks out, and the side of a widget.
const NOTES: f32 = 344.0;
const AIR: f32 = 8.0;
const WIDGET: f32 = 164.0;
const BETWEEN: f32 = 16.0;
/// Where the text on a notification starts, and what it leaves free at its end.
const NOTE: (f32, f32) = (57.5, 16.0);
/// From one tile of Control Center to the next, across and down.
const STEP: f32 = 76.0;
/// Width of a question.
const ASK: f32 = 260.0;
const SAVE: &str = "Save your work first. Programs with unsaved changes may lose them.";
const NEARBY: &str = r"Software\Microsoft\Windows\CurrentVersion\CDP";
const GROW: Spring = Spring::new(17.0, 1.0);

/// Where Spotlight opens, or something as high up as it.
fn field_at(s: &Screen, wide: f32, high: f32) -> Rect {
    rect(((s.w - wide) / 2.0).round(), (s.h * 0.157).round(), wide, high)
}
/// How high the list for so many results is.
fn list_high(hits: usize, s: &Screen) -> f32 {
    let room = ((s.h * 0.843 - FIELD.1 - 60.0) / LINE).floor();
    if hits == 0 {
        0.0
    } else {
        (hits as f32).min(6.0).min(room) * LINE + 2.0 * INSET - 2.0
    }
}

fn row_height(r: &Row) -> f32 {
    if r.is_line() {
        GAP
    } else {
        ROW
    }
}

impl Shell {
    pub fn open_menu(&mut self, which: Which, on: usize, from: Rect) {
        // From one menu to the next there is nothing to see of the way.
        if let Some(Pop { kind: Kind::Menu { .. }, panels, .. }) = &self.pop {
            let _ = panels[0].glass.hide();
        }
        self.close(false);
        let rows = self.rows(&which);
        let bar = !matches!(which, Which::Dock(_));
        let sh = &self.gfx.shared;
        let start = |r: &Row| text_x(r, &rows);
        let wide =
            rows.iter().map(|r| start(r) + sh.measure(&r.label, 12.5, REGULAR, None).0 + if r.key.is_empty() { 0.0 } else { sh.measure(r.key, 12.5, REGULAR, None).0 + 28.0 }).fold(150.0, f32::max);
        let w = (wide + 18.0).ceil();
        let h = rows.iter().map(row_height).sum::<f32>() + EDGE * 2.0;
        let s = &self.screens[on];
        let (x, y) = if bar { (from.x - PILL - 1.0, BAR + 1.0) } else { (from.cx() - w / 2.0, from.y - h - 12.0) };
        let r = rect(x.min(s.w - w - 5.0).max(5.0), y.max(BAR), w, h);
        let Ok(p) = Panel::new(s, &self.th, r, 12.0, Make::Menu) else { return };
        let _ = p.open(0.0, 0);
        self.opened(Pop { on, kind: Kind::Menu { which, rows, pick: None, bar, taken: None }, panels: vec![p], typed: false });
    }

    pub fn open(&mut self, a: Act) {
        if self.screens.is_empty() {
            return;
        }
        let on = if matches!(a, Act::Control | Act::Notes | Act::About | Act::Ask(_)) { self.mouse.map_or(0, |m| m.0) } else { self.here() };
        let s = &self.screens[on];
        let made = (|| -> Result<Pop> {
            let plain = |kind, r: Rect, radius: f32, make: Make, ms: u64| -> Result<Pop> {
                let p = Panel::new(s, &self.th, r, radius, make)?;
                // Panels at the menu bar come down a little.
                p.open(if matches!(make, Make::Tile | Make::Note) { 8.0 } else { 0.0 }, ms)?;
                Ok(Pop { on, kind, panels: vec![p], typed: false })
            };
            match &a {
                Act::Spotlight => {
                    let r = field_at(s, FIELD.0, FIELD.1);
                    let mut p = Panel::new(s, &self.th.night(), r, ROUND, Make::Field)?;
                    p.place(Rect { h: FIELD.1 + p.gap(), ..r }, None)?;
                    p.open(0.0, 0)?;
                    Ok(Pop { on, kind: Kind::Spotlight { field: Field::default(), hits: vec![], pick: 0, down: 0.0 }, panels: vec![p], typed: true })
                }
                Act::Launchpad => self.launchpad(on),
                Act::Overview => self.overview(on),
                Act::Control => {
                    let high = |rows: f32| rows * STEP + 12.0;
                    let foot = self.docks.get(on).filter(|d| !d.away).map_or(s.h, |d| d.rest.y / s.k);
                    // On a very low screen the last slider would be in front of the Dock.
                    let rows = if self.th.live && BAR + 6.0 + high(7.0) <= foot { 7.0 } else { 6.0 };
                    let (w, h) = (4.0 * STEP + 12.0, high(rows));
                    // Without a panel around them the tiles themselves keep their distance.
                    let (x, y) = if s.filmed() { (s.w - 2.0 - w, BAR - 2.0) } else { (s.w - 8.0 - w, BAR + 6.0) };
                    plain(Kind::Control, rect(x, y, w, h), 24.0, Make::Tile, 200)
                }
                Act::Notes => {
                    let w = NOTES + 2.0 * AIR;
                    plain(Kind::Notes, rect(s.w - BETWEEN + AIR - w, BAR + BETWEEN - AIR, w, self.column(s).1), 28.0, Make::Note, 200)
                }
                Act::About => plain(Kind::About(status::about()), rect((s.w - 300.0) / 2.0, (s.h - 380.0) / 2.6, 300.0, 380.0), 26.0, Make::Dialog, 120),
                Act::Ask(p) => {
                    let high = |text: &str, weight: u16| self.gfx.shared.measure(text, 12.5, weight, Some(ASK - 45.0)).1;
                    let r = rect((s.w - ASK) / 2.0, s.h * 0.187, ASK, high(words(*p).0, 700) + high(SAVE, REGULAR) + 169.8);
                    plain(Kind::Confirm(*p), r, 26.5, Make::Dialog, 120)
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
                let Ok(q) = Panel::new(s, &self.th, r, 18.0, Make::Menu) else { return };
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
        let cols = layout::columns(s.w - 2.0 * INSET - SIDES, CELL.0, COLS);
        let r = field_at(s, apps_wide(cols), FIELD.1);
        let mut p = Panel::new(s, &self.th.night(), r, ROUND, Make::Field)?;
        let top = FIELD.1 + p.gap();
        // It grows out of the field.
        p.place(Rect { h: top, ..r }, None)?;
        p.open(0.0, 0)?;
        let foot = self.docks.get(on).filter(|d| !d.away).map_or(s.h, |d| d.rest.y / s.k) - INSET;
        let high = APPS.min(rows_high(self.apps.len(), cols)).min(foot - r.y - top);
        p.place(Rect { h: top + high, ..r }, Some(GROW))?;
        let c = &self.gfx.compositor;
        let (hole, sheet) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        hole.SetOffset(Vector3 { X: (r.x * s.k).round(), Y: ((r.y + top) * s.k).round(), Z: 0.0 })?;
        hole.SetSize(Vector2 { X: r.w * s.k, Y: high * s.k })?;
        hole.SetClip(&c.CreateInsetClip()?)?;
        hole.Children()?.InsertAtTop(&sheet)?;
        p.glass.content.Children()?.InsertAtTop(&hole)?;
        let ids = self.apps.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        let l = Launchpad { field: Field::default(), ids, cols, sheet, rows: vec![], down: 0.0 };
        Ok(Pop { on, kind: Kind::Launchpad(Box::new(l)), panels: vec![p], typed: true })
    }
    fn paint_apps(&self, s: &Screen, l: &mut Launchpad) -> Result<()> {
        let n = l.ids.len().div_ceil(l.cols);
        while l.rows.len() > n {
            if let Some((r, _)) = l.rows.pop() {
                l.sheet.Children()?.Remove(&r.visual)?;
            }
        }
        while l.rows.len() < n {
            let r = self.gfx.layer()?;
            r.visual.SetOffset(Vector3 { X: 0.0, Y: ((HEM + l.rows.len() as f32 * CELL.1) * s.k).round(), Z: 0.0 })?;
            l.sheet.Children()?.InsertAtTop(&r.visual)?;
            l.rows.push((r, vec![]));
        }
        for ((row, drawn), apps) in l.rows.iter_mut().zip(l.ids.chunks(l.cols)) {
            let now: Drawn = apps.iter().map(|a| (a.0.clone(), self.icon(&a.0).is_some())).collect();
            if now == *drawn {
                continue;
            }
            *drawn = now;
            row.paint(apps_wide(l.cols), CELL.1, s.k, |p| {
                for (i, (id, name)) in apps.iter().enumerate() {
                    let c = cell(i, l.cols);
                    let f = rect(c.cx() - 38.0, 7.0, 76.0, 76.0);
                    match self.icon(id) {
                        Some(b) => p.image_fit(&b, f, 1.0),
                        None => {
                            let air = f.w * (1.0 - icon::TILE) / 2.0;
                            p.fill(f.inset(air, air), f.w * 0.2, Color::WHITE.alpha(0.12));
                        }
                    }
                    p.text(name, rect(c.x + 4.0, f.cy() + 38.0, c.w - 8.0, 18.0), TextStyle { size: 12.5, weight: MEDIUM, align: Align::Center, color: Color::WHITE, wrap: false });
                }
            })?;
        }
        Ok(())
    }
    /// Move the list that is open by this much, but not beyond its ends.
    pub fn scroll(&mut self, by: f32) {
        let Some(Pop { on, kind, panels, .. }) = &mut self.pop else { return };
        let room = panels[0].r.h - FIELD.1 - panels[0].gap();
        match kind {
            Kind::Launchpad(l) => {
                l.down = (l.down + by).clamp(0.0, (rows_high(l.ids.len(), l.cols) - room).max(0.0));
                let to = -(l.down * self.screens[*on].k).round();
                let _ = go(&l.sheet, h!("Offset.Y"), None, to, Some(Spring::new(28.0, 1.0)), Duration::ZERO);
            }
            Kind::Spotlight { hits, down, .. } => *down = (*down + by).clamp(0.0, (hits.len() as f32 * LINE + 2.0 * INSET - 2.0 - room).max(0.0)),
            _ => return,
        }
        self.todo(P_POP);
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
        // Room for a title under each. A Mac writes it on the window, where we cannot paint.
        let title = 38.0 * k;
        let (top, foot) = ((BAR + 18.0) * k, self.docks.get(on).filter(|d| !d.away).map_or(h, |d| d.rest.y));
        let area = rect(18.0 * k, top, w - 36.0 * k, foot - title - top);
        let to = layout::arrange(&sizes, area, (13.0 * k, title));
        let from: Vec<Rect> = list.iter().map(|l| l.1).collect();
        let cover = s.cover()?;
        let outline = Frame::new(&self.gfx, (w, h), 4.0 * k, self.th.accent)?;
        s.back.Children()?.InsertAtTop(&outline.visual)?;
        let mut thumbs = Thumbs::new(s.view);
        let show: Vec<(isize, Rect)> = list.iter().map(|l| l.0.hwnd).zip(from.iter().copied()).collect();
        thumbs.show(&show, 9.0 * k);
        let title = Panel::new(s, &self.th, rect(0.0, 0.0, 80.0, 28.0), 14.0, Make::Menu)?;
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
                // The thumbnails go with the rest, once the wallpaper has faded behind them.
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
        // Smaller than on a Mac only when there would not be room for all of them.
        let z = ((s.w - 40.0) / (n as f32 * 134.0 + 42.0)).min(1.0);
        let (w, h) = ((n as f32 * 134.0 + 42.0) * z, 176.0 * z);
        let r = rect((s.w - w) / 2.0, (s.h - h) / 2.0, w, h);
        let Ok(p) = Panel::new(s, &self.th, r, 56.0 * z, Make::Switcher) else { return };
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
            Kind::Spotlight { field, hits, pick, down } => {
                *hits = self.hits(&field.text);
                (*pick, *down) = (0, 0.0);
                let r = p.panels[0].r;
                let h = FIELD.1 + p.panels[0].gap() + list_high(hits.len(), &self.screens[p.on]);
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
                l.down = 0.0;
                let _ = go(&l.sheet, h!("Offset.Y"), None, 0.0, None, Duration::ZERO);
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
            (Kind::Spotlight { hits, pick, down, .. }, 0x26 | 0x28) if !hits.is_empty() => {
                *pick = (*pick + if k == 0x28 { 1 } else { hits.len() - 1 }) % hits.len();
                // Keep it in view.
                let (at, room) = (*pick as f32 * LINE, list_high(hits.len(), &self.screens[p.on]) - 2.0 * INSET + 2.0);
                *down = down.clamp(at + LINE - room, at);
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
            (Kind::Launchpad(_), 0x21 | 0x22 | 0x26 | 0x28) => {
                let rows = match k {
                    0x21 => -4.0,
                    0x22 => 4.0,
                    0x26 => -1.0,
                    _ => 1.0,
                };
                self.scroll(rows * CELL.1);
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

    /// Places for as many notifications as there is room for, and how high the column gets with the
    /// widgets below them.
    fn column(&self, s: &Screen) -> (Vec<Rect>, f32) {
        let (mut y, mut cards) = (AIR, vec![]);
        if !self.notes.is_empty() {
            y += 28.0;
        }
        for n in &self.notes {
            let long = self.gfx.shared.measure(&n.body, 12.5, REGULAR, None).0 > NOTES - NOTE.0 - NOTE.1;
            let h = if long { 74.5 } else { 58.0 };
            if BAR + BETWEEN + y + h + BETWEEN + WIDGET > s.h - BETWEEN {
                break;
            }
            cards.push(rect(AIR, y, NOTES, h));
            y += h + BETWEEN;
        }
        (cards, y + WIDGET + AIR)
    }
    pub fn fit_notes(&mut self) {
        let Some(on) = self.pop.as_ref().filter(|p| matches!(p.kind, Kind::Notes)).map(|p| p.on) else { return };
        let h = self.column(&self.screens[on]).1;
        if let Some(p) = &mut self.pop {
            let r = p.panels[0].r;
            let _ = p.panels[0].place(Rect { h, ..r }, None);
        }
        self.todo(P_POP | P_CUT);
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
            Kind::Spotlight { field, hits, pick, down } => panels[0].paint(&t.night(), mouse, |ui| self.draw_spotlight(ui, field, hits, *pick, *down)),
            Kind::Launchpad(l) => {
                self.paint_apps(&self.screens[*on], l)?;
                panels[0].paint(&t.night(), mouse, |ui| {
                    let list = draw_head(ui, &l.field, "Applications", Some('\u{E71D}'));
                    for (i, (id, _)) in l.ids.iter().enumerate() {
                        let r = cell(i, l.cols).inset(8.0, 4.0).offset(0.0, list.y - l.down);
                        let (y, end) = (r.y.max(list.y), r.bottom().min(list.bottom()));
                        if y < end {
                            ui.spot(Rect { y, h: end - y, ..r }, Act::Launch(id.clone()));
                        }
                    }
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
                let z = a.h / 176.0;
                for (i, (id, name)) in apps.iter().enumerate() {
                    let r = rect((24.0 + i as f32 * 134.0) * z, 24.0 * z, 128.0 * z, 128.0 * z);
                    if i == *pick {
                        ui.p.fill(r.inset(4.0 * z, 4.0 * z), 33.0 * z, if ui.t.dark { Color::WHITE.alpha(0.16) } else { Color::BLACK.alpha(0.25) });
                        // A long name may reach under its neighbours, but not over the edge.
                        let w = (ui.p.measure(name, 12.5, 600) + 8.0).min(a.w - 48.0 * z);
                        let x = (r.cx() - w / 2.0).clamp(24.0 * z, a.w - 24.0 * z - w);
                        if ui.apart {
                            // Seen only where the glass has nearly the colour of the writing.
                            let under = if ui.t.dark { Color::BLACK } else { Color::WHITE };
                            ui.p.fill(rect(x, r.bottom() - 0.5 * z, w, 18.0 * z), 9.0 * z, under.alpha(UNDER));
                        }
                        ui.text(name, rect(x, r.bottom() - 2.5 * z, w, 22.0 * z), 12.5, 600, ui.t.text, Align::Center);
                    }
                    if let Some(b) = self.icon(id) {
                        ui.p.image_fit(&b, r, 1.0);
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
            Kind::Control => {
                let t = if panels[0].glass.is_apart() { &t.control() } else { t };
                panels[0].paint(t, mouse, |ui| self.draw_control(ui))
            }
            Kind::Notes => {
                let cards = self.column(&self.screens[*on]).0;
                panels[0].paint(t, mouse, |ui| self.draw_notes(ui, &cards))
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
                ui.p.fill(r.inset(-PILL, 3.0), 12.0, ink.alpha(0.12));
            }
            ui.spot(r, act);
        };
        place(ui, rect(10.0, 0.0, 34.0, BAR), Act::Menu(Which::Logo));
        crate::art::logo(ui.p, rect(20.0, 8.0, 14.0, 14.0), ink);
        let mut x = 43.5;
        for (i, (which, title)) in crate::menus::titles(&self.front_app.0, &self.front_app.1).into_iter().enumerate() {
            let weight = if i == 0 { 700 } else { MEDIUM };
            let wide = ui.p.measure(&title, 12.5, weight) + 21.0;
            let r = rect(x, 0.0, wide, BAR);
            place(ui, r, Act::Menu(which));
            ui.text(&title, r.inset(-2.0, 0.0), 12.5, weight, ink, Align::Center);
            x += wide;
        }
        // The right side, from the edge inwards.
        let mut right = w - 10.0;
        let mut take = |wide: f32| {
            right -= wide;
            rect(right, 0.0, wide, BAR)
        };
        let r = take(ui.p.measure(&self.clock, 12.5, MEDIUM) + 21.0);
        place(ui, r, Act::Notes);
        ui.text(&self.clock, r.inset(-2.0, 0.0), 12.5, MEDIUM, ink, Align::Center);

        let r = take(38.6);
        place(ui, r, Act::Control);
        signs::switches(ui.p, r.cx(), r.cy(), ink);
        let r = take(40.0);
        place(ui, r, Act::Spotlight);
        ui.icon('\u{E721}', r, 14.0, ink);

        let r = take(40.0);
        place(ui, r, Act::Menu(Which::Wifi));
        match &self.net {
            Some(n) if n.wifi => signs::waves(ui.p, r.cx(), r.cy(), n.bars, ink),
            Some(_) => ui.icon('\u{E839}', r, 15.0, ink),
            None => ui.icon('\u{EB5E}', r, 15.0, ink.alpha(0.6)),
        }
        if let Some(b) = self.battery {
            let r = take(40.0);
            place(ui, r, Act::Menu(Which::Battery));
            let full = if b.percent <= 20 && !b.plugged { rgb(0xff3b30) } else { ink };
            signs::battery(ui.p, r.cx(), r.cy(), b.percent as f32 / 100.0, b.charging, full, ink);
        }
        for (i, (_, b)) in self.extras.iter().enumerate().rev() {
            let r = take(32.0);
            // Never over the menus.
            if r.x < x + 40.0 {
                break;
            }
            ui.p.image_fit(b, r.center(16.0, 16.0), 1.0);
            ui.spot(r, Act::Extra(i));
        }
    }

    fn draw_spotlight(&self, ui: &mut crate::ui::Ui, f: &Field, hits: &[Hit], pick: usize, down: f32) {
        let list = draw_head(ui, f, "Search", None);
        ui.p.clip(list);
        for (i, h) in hits.iter().enumerate() {
            let r = rect(INSET, list.y + INSET + i as f32 * LINE - down, list.w - 2.0 * INSET, LINE - 2.0);
            let (y, end) = (r.y.max(list.y), r.bottom().min(list.bottom()));
            if y >= end {
                continue;
            }
            ui.spot(Rect { y, h: end - y, ..r }, Act::Pick(i));
            if i == pick {
                ui.p.fill(r, 25.0, Color::WHITE.alpha(0.10));
            }
            let q = rect(25.5, r.cy() - 18.0, 36.0, 36.0);
            match &h.pic {
                Pic::App(id) => {
                    if let Some(b) = self.icon(id) {
                        let air = q.w * (1.0 / icon::TILE - 1.0) / 2.0;
                        ui.p.image_fit(&b, q.inset(-air, -air), 1.0);
                    }
                }
                Pic::Glyph(g, c) => {
                    ui.p.fill_gradient(q, 8.5, &[(0.0, c.mix(Color::WHITE, 0.22)), (1.0, *c)], false);
                    ui.icon(*g, q, 18.0, Color::WHITE);
                }
            }
            let line = |y: f32| rect(79.5, r.cy() + y - 11.0, r.right() - 79.5 - 16.0, 22.0);
            ui.text(&h.title, line(-10.5), 16.3, MEDIUM, ui.t.text, Align::Left);
            ui.text(&h.sub, line(10.5), 14.4, REGULAR, ui.t.dim, Align::Left);
        }
        ui.p.unclip();
    }

    fn draw_control(&self, ui: &mut crate::ui::Ui) {
        let a = ui.area().inset(12.0, 12.0);
        // Where a tile is on the grid, and how many columns and rows it takes.
        let tile = |x: f32, y: f32, w: f32, h: f32| rect(a.x + x * STEP, a.y + y * STEP, w * STEP - 12.0, h * STEP - 12.0);
        let (ink, dim, faint) = (ui.t.text, ui.t.dim, ui.t.faint);
        let page = |p: &str| Act::Open(format!("ms-settings:{p}"));
        let on = |v: Option<bool>| v == Some(true);
        let state = |v: Option<bool>| match v {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Not available",
        };
        let net = self.net.as_ref().filter(|n| n.wifi && on(self.radios.0)).map_or(state(self.radios.0), |n| n.name.as_str());
        let near = Some(reg_u32(NEARBY, "NearShareChannelUserAuthzPolicy").is_some_and(|v| v > 0));
        for (r, sign, name, sub, lit, set, to) in [
            (tile(0.0, 0.0, 2.0, 1.0), Sign::Wifi, "Wi-Fi", net, on(self.radios.0), Some(Act::Wifi), "network-wifi"),
            (tile(0.0, 1.0, 2.0, 1.0), Sign::Bluetooth, "Bluetooth", state(self.radios.1), on(self.radios.1), Some(Act::Bluetooth), "bluetooth"),
            (tile(0.0, 2.0, 2.0, 1.0), Sign::Nearby, "Nearby\nsharing", state(near), on(near), None, "crossdevice"),
            (tile(2.0, 3.0, 2.0, 1.0), Sign::Moon, "Focus", "", false, None, "quiethours"),
        ] {
            ui.tile(r, r.h / 2.0, page(to));
            let b = rect(r.x + 14.0, r.cy() - 18.0, 36.0, 36.0);
            ui.badge(b, sign, lit);
            if let Some(act) = set {
                if ui.spot(b, act) {
                    ui.p.fill(b, b.h, ui.t.hover);
                }
            }
            let lines: Vec<_> = name.lines().map(|l| (l, 12.5, 600)).chain((!sub.is_empty()).then_some((sub, 11.0, MEDIUM))).collect();
            let step = if lines.len() > 2 { 14.0 } else { 16.5 };
            let top = r.cy() - lines.len() as f32 * step / 2.0;
            for (i, (l, size, weight)) in lines.into_iter().enumerate() {
                ui.text(l, rect(b.right() + 6.0, top + i as f32 * step, r.right() - b.right() - 14.0, step), size, weight, ink, Align::Left);
            }
        }
        for (x, y, sign, act) in [
            (2.0, 2.0, Sign::Windows, Act::Overview),
            (3.0, 2.0, Sign::Cast, Act::Open("ms-settings-connectabledevices:devicediscovery".into())),
            (0.0, 3.0, Sign::Half, Act::Dark),
            (1.0, 3.0, Sign::Dock, Act::Set(Setting::Autohide)),
        ] {
            let r = tile(x, y, 1.0, 1.0);
            ui.tile(r, r.h / 2.0, act);
            sign.draw(ui.p, r.cx(), r.cy(), ink, faint);
        }

        for (y, name, v, low, high, act) in [
            (4.0, "Display", self.bright, Sign::Dim, Sign::Bright, Act::Brightness),
            (5.0, "Sound", self.volume, Sign::Quiet, Sign::Loud, Act::Volume),
            (6.0, "Liquid Glass", Some(self.cfg.glass), Sign::Clear, Sign::Solid, Act::Glass),
        ] {
            let r = tile(0.0, y, 4.0, 1.0);
            if r.bottom() > a.bottom() + 1.0 {
                break;
            }
            ui.card(r, 25.0, Make::Tile);
            ui.text(name, rect(r.x + 16.0, r.y + 9.5, 160.0, 18.0), 12.5, 600, ink, Align::Left);
            let mid = r.y + 42.0;
            // What the sound comes out of has a button of its own. Then: where the signs are, and the line.
            let (small, large, from, to) = if act == Act::Volume { (21.0, 231.0, 34.0, 214.0) } else { (23.4, 267.5, 37.0, 254.0) };
            if act == Act::Volume {
                let b = rect(r.right() - 40.0, mid - 13.0, 26.0, 26.0);
                ui.badge(b, Sign::Output, false);
                if ui.spot(b, page("sound")) {
                    ui.p.fill(b, b.h, ui.t.hover);
                }
            }
            match v {
                Some(v) => {
                    low.draw(ui.p, r.x + small, mid, ink, ink);
                    high.draw(ui.p, r.x + large, mid, ink, ink);
                    if act == Act::Glass {
                        ui.p.circle(r.x + (from + to) / 2.0, mid + 9.0, 1.3, dim);
                    }
                    ui.slider(rect(r.x + from, mid - 2.0, to - from, 4.0), v, act);
                }
                None => ui.text("Not available for this device", rect(r.x + 17.0, mid - 9.0, 220.0, 18.0), 11.0, REGULAR, dim, Align::Left),
            }
        }

        let r = tile(2.0, 0.0, 2.0, 2.0);
        ui.card(r, 32.9, Make::Tile);
        let pic = rect(r.x + 14.0, r.y + 14.0, 40.0, 40.0);
        match &self.cover {
            Some(b) => ui.p.image(b, pic, 9.0, 1.0),
            None => ui.p.fill(pic, 9.0, ui.t.hover),
        }
        let (title, artist, playing) = self.playing.as_ref().map_or(("Not Playing", "", false), |p| (p.title.as_str(), p.artist.as_str(), p.on));
        let y = r.y + if artist.is_empty() { 71.5 } else { 62.0 };
        ui.text(title, rect(pic.x, y, r.w - 28.0, 16.0), 12.5, 600, ink, Align::Left);
        ui.text(artist, rect(pic.x, y + 16.5, r.w - 28.0, 16.0), 11.0, MEDIUM, ink, Align::Left);
        let (main, side) = if self.playing.is_some() { (ink, ink) } else { (dim, faint) };
        use status::Media::*;
        for (i, (m, sign, col)) in [(Back, Sign::Back, side), (Toggle, if playing { Sign::Pause } else { Sign::Play }, main), (Next, Sign::Next, side)].into_iter().enumerate() {
            let b = rect(r.cx() - 56.8 + i as f32 * 40.8, r.y + 95.0, 32.0, 32.0);
            if ui.spot(b, Act::Media(m)) {
                ui.p.fill(b, b.h, ui.t.hover);
            }
            sign.draw(ui.p, b.cx(), b.cy(), col, col);
        }
    }
    fn draw_notes(&self, ui: &mut crate::ui::Ui, cards: &[Rect]) {
        let solid = match (ui.apart, ui.t.dark) {
            (true, true) => rgb(0x505052).alpha(0.6),
            (true, false) => Color::WHITE.alpha(0.6),
            (false, true) => rgb(0x48484a),
            (false, false) => Color::WHITE,
        };
        let cross = |ui: &mut crate::ui::Ui, x: f32, y: f32, act: Act| {
            let r = rect(x - 10.0, y - 10.0, 20.0, 20.0);
            let over = ui.spot(r, act);
            ui.p.circle(x, y, 10.0, if over { solid.mix(ui.t.text, 0.15) } else { solid });
            ui.icon('\u{E711}', r, 9.5, ui.t.text);
        };
        if !cards.is_empty() {
            let r = rect(AIR + 2.0, AIR, 240.0, 20.0);
            // It stands on the wallpaper itself.
            let ink = if ui.apart { Color::WHITE } else { ui.t.text };
            if ui.apart {
                // There may be a white window behind it.
                for n in 0..24 {
                    let (y, x) = (n as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let far = 0.8 * (n / 8 + 1) as f32;
                    ui.text("Notification Center", r.offset(x * far, y * far + 0.4), 16.3, 700, Color::BLACK.alpha(0.09), Align::Left);
                }
            }
            ui.text("Notification Center", r, 16.3, 700, ink, Align::Left);
            cross(ui, AIR + NOTES - 10.0, r.cy(), Act::Dismiss(None));
        }
        for (n, &r) in self.notes.iter().zip(cards) {
            let over = ui.spot(r, Act::Nothing);
            ui.card(r, 19.5, Make::Note);
            let q = rect(r.x + 12.5, r.cy() - 16.0, 32.0, 32.0);
            // Windows only tells the name of the app.
            match self.apps.iter().find(|a| a.name == n.app).and_then(|a| self.icon(&a.id)) {
                Some(b) => ui.p.image_fit(&b, q.inset(-4.0, -4.0), 1.0),
                None => {
                    ui.p.fill(q, 7.5, rgb(0x8e8e93));
                    ui.icon('\u{EA8F}', q, 16.0, Color::WHITE);
                }
            }
            let (x, w) = (r.x + NOTE.0, r.w - NOTE.0 - NOTE.1);
            let wide = ui.p.measure(&n.app, 11.0, REGULAR).min(w * 0.4) + 1.0;
            ui.text(&n.app, rect(x + w - wide, r.y + 12.5, wide, 16.5), 11.0, REGULAR, ui.t.dim, Align::Right);
            ui.text(&n.title, rect(x, r.y + 12.5, w - wide - 8.0, 16.5), 12.5, 600, ui.t.text, Align::Left);
            let body = rect(x, r.y + 29.0, w, r.h - 40.0);
            ui.p.clip(body);
            ui.para(&n.body, body, 12.5, REGULAR, ui.t.text, Align::Left);
            ui.p.unclip();
            if over {
                cross(ui, r.x + 3.0, r.y + 3.0, Act::Dismiss(Some(n.id)));
            }
        }
        let y = ui.area().h - AIR - WIDGET;
        let now = status::clock().1;
        let [day, month] = [0.0, WIDGET + BETWEEN].map(|x| rect(AIR + x, y, WIDGET, WIDGET));
        for r in [day, month] {
            ui.card(r, 27.8, Make::Note);
        }
        const DAYS: [&str; 7] = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
        ui.text(DAYS[now.wDayOfWeek as usize % 7], rect(day.x + 18.0, y + 14.0, 130.0, 16.0), 10.5, 700, rgb(0xff383c), Align::Left);
        ui.text(&now.wDay.to_string(), rect(day.x + 16.0, y + 30.0, 130.0, 44.0), 38.0, REGULAR, ui.t.text, Align::Left);
        ui.text(&format!("{} {}", MONTHS[(now.wMonth as usize - 1) % 12], now.wYear), rect(day.x + 18.0, y + WIDGET - 32.0, 130.0, 16.0), 12.5, REGULAR, ui.t.dim, Align::Left);
        draw_month(ui, now, month);
    }
}
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Where the text of a line starts: next to its picture, or where the ticks of others leave room.
fn text_x(row: &Row, all: &[Row]) -> f32 {
    if row.icon.is_some() {
        41.5
    } else if all.iter().any(|r| r.check) {
        28.0
    } else {
        16.0
    }
}

fn draw_menu(ui: &mut crate::ui::Ui, rows: &[Row], pick: Option<usize>) {
    let a = ui.area();
    let mut y = EDGE;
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
            ui.p.fill(r, 7.5, ui.t.accent);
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
        if let Some(g) = row.icon {
            ui.icon(g, rect(16.0, r.y, 18.0, r.h), 14.0, ink);
        }
        let x = text_x(row, rows);
        ui.text(&row.label, rect(x, r.y, a.w - x - 12.0, r.h), 12.5, REGULAR, ink, Align::Left);
        ui.text(row.key, rect(0.0, r.y, a.w - 18.0, r.h), 12.5, REGULAR, if on { Color::WHITE } else { ui.t.faint }, Align::Right);
    }
}

/// The field of Spotlight and the pane below it. Returns where that is.
fn draw_head(ui: &mut crate::ui::Ui, f: &Field, hint: &str, sign: Option<char>) -> Rect {
    let a = ui.area();
    let head = rect((a.w - FIELD.0) / 2.0, 0.0, FIELD.0, FIELD.1);
    let top = FIELD.1 + ui.gap();
    let list = rect(0.0, top, a.w, a.h - top);
    ui.card(head, head.h / 2.0, Make::Field);
    ui.card(list, ROUND, Make::Night);
    if !ui.apart && list.h > 0.0 {
        ui.p.fill(rect(INSET, top - 0.5, a.w - 2.0 * INSET, 1.0), 0.0, ui.t.line);
    }
    if let Some(g) = sign {
        ui.icon(g, rect(head.x + 32.0, 0.0, 27.0, head.h), 24.0, ui.t.text);
    }
    let x = if sign.is_some() { 74.0 } else { 38.0 };
    draw_field(ui, f, hint, rect(head.x + x, 0.0, head.w - x - 38.0, head.h), 22.0);
    list
}

fn draw_field(ui: &mut crate::ui::Ui, f: &Field, hint: &str, r: Rect, size: f32) {
    let head = ui.p.measure(&f.text[..f.at(f.caret)], size, REGULAR);
    let room = r.w - 4.0;
    // Keep the caret in view when the text gets too long.
    let shift = (head - room).max(0.0);
    ui.p.clip(rect(r.x - 12.0, r.y, r.w + 24.0, r.h));
    if f.text.is_empty() {
        ui.text(hint, r, size, REGULAR, Color::WHITE.alpha(0.6), Align::Left);
    }
    ui.text(&f.text, rect(r.x - shift, r.y, 4000.0, r.h), size, REGULAR, ui.t.text, Align::Left);
    let high = size * 1.16;
    let caret = rect(r.x + head - shift, r.cy() - high / 2.0, 2.0, high);
    // It glows, blue before it and orange behind.
    for (x, far, near) in [(caret.x - 10.0, rgb(0x40c8ff).alpha(0.0), rgb(0x40c8ff).alpha(0.30)), (caret.right(), rgb(0xff9f0a).alpha(0.30), rgb(0xff9f0a).alpha(0.0))] {
        ui.p.fill_gradient(rect(x, caret.y, 10.0, high), 5.0, &[(0.0, far), (1.0, near)], true);
    }
    ui.p.fill(caret, 1.0, Color::WHITE);
    ui.p.unclip();
}

fn draw_month(ui: &mut crate::ui::Ui, now: SYSTEMTIME, a: Rect) {
    ui.text(&MONTHS[(now.wMonth as usize - 1) % 12].to_uppercase(), rect(a.x + 18.0, a.y + 14.0, 130.0, 16.0), 10.5, 700, rgb(0xff383c), Align::Left);
    let (first, days) = layout::month(now.wYear as i32, now.wMonth as u32);
    const PITCH: (f32, f32) = (19.7, 19.0);
    let place = |n: u32, row: f32| rect(a.cx() + ((n % 7) as f32 - 3.5) * PITCH.0, a.y + 31.0 + row * PITCH.1, PITCH.0, PITCH.1);
    for (i, d) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
        ui.text(d, place(i as u32, 0.0), 10.0, 600, if matches!(i, 0 | 6) { ui.t.dim } else { ui.t.text }, Align::Center);
    }
    for d in 1..=days {
        let n = first + d - 1;
        let r = place(n, 1.0 + (n / 7) as f32);
        let today = d == now.wDay as u32;
        if today {
            ui.p.circle(r.cx(), r.cy(), 9.0, rgb(0xff383c));
        }
        let ink = if today {
            Color::WHITE
        } else if matches!(n % 7, 0 | 6) {
            ui.t.dim
        } else {
            ui.t.text
        };
        ui.text(&d.to_string(), r, 10.5, if today { 700 } else { MEDIUM }, ink, Align::Center);
    }
}

fn draw_about(ui: &mut crate::ui::Ui, lines: &[(&str, String)]) {
    let a = ui.area();
    // Like a window's. There is nothing for the other two to do.
    for (i, col) in [rgb(0xff5f57), ui.t.faint, ui.t.faint].into_iter().enumerate() {
        ui.p.circle(21.0 + i as f32 * 23.0, 21.0, 7.0, col);
    }
    if ui.spot(rect(12.0, 12.0, 18.0, 18.0), Act::Cancel) {
        ui.icon('\u{E711}', rect(14.0, 14.0, 14.0, 14.0), 7.0, Color::BLACK.alpha(0.6));
    }
    crate::art::logo(ui.p, rect(a.cx() - 42.0, 34.0, 84.0, 84.0), ui.t.text);
    ui.text(&lines[0].1, rect(16.0, 138.0, a.w - 32.0, 30.0), 21.0, 700, ui.t.text, Align::Center);
    for (i, (name, value)) in lines[1..].iter().enumerate() {
        let y = 184.0 + i as f32 * 26.0;
        ui.text(name, rect(14.0, y, 72.0, 22.0), 12.0, 600, ui.t.text, Align::Right);
        ui.text(value, rect(94.0, y, a.w - 108.0, 22.0), 12.0, REGULAR, ui.t.dim, Align::Left);
    }
    ui.button(rect(a.cx() - 55.0, a.h - 56.0, 110.0, 28.0), "More info", false, Act::Open("ms-settings:about".into()));
}

/// What is asked, and the button that does it.
fn words(what: Power) -> (&'static str, &'static str) {
    match what {
        Power::Restart => ("Do you want to restart your PC now?", "Restart"),
        Power::ShutDown => ("Do you want to shut down your PC now?", "Shut down"),
        Power::LogOut => ("Do you want to close all apps and sign out now?", "Sign out"),
    }
}
fn draw_confirm(ui: &mut crate::ui::Ui, what: Power) {
    let a = ui.area();
    let (title, yes) = words(what);
    crate::art::logo(ui.p, rect(27.0, 26.0, 50.0, 50.0), ui.t.text);
    let line = |y: f32| rect(22.5, y, a.w - 45.0, 80.0);
    ui.para(title, line(100.8), 12.5, 700, ui.t.text, Align::Left);
    ui.para(SAVE, line(110.8 + ui.p.height(title, 12.5, 700, a.w - 45.0)), 12.5, REGULAR, ui.t.text, Align::Left);
    let b = rect(16.0, a.h - 44.0, a.w - 32.0, 28.0).columns(2, 8.0);
    ui.button(b[0], "Cancel", false, Act::Cancel);
    ui.button(b[1], yes, true, Act::Power(what));
}
