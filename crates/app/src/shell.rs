//! The state of the shell and what changes it.
use crate::act::{Act, Power, Setting, Which};
use crate::dock::{self, Dock, Item, LINE};
use crate::pops::{Field, Hit, Kind, Pop};
use crate::sys::status::{self, Battery, Net, Playing};
use crate::sys::tray::{self, Extra};
use crate::sys::util::{self, hwnd, reg_set_u32, PERSONAL};
use crate::sys::wins::{self, Win};
use crate::sys::{apps, install, keys, notes, taskbar};
use crate::ui::{Panel, Screen, Spot, Theme, BAR, REGULAR, SLACK};
use crate::win::{self, Ev};
use crate::{art, menus};
use rusty_core::config::Config;
use rusty_core::keys::{Do, Key};
use smooth_compose::*;
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const FINDER: &str = "finder";
pub const LAUNCHPAD: &str = "launchpad";
pub const DOWNLOADS: &str = "downloads";
pub const TRASH: &str = "trash";

/// Timers of the main window.
const TICK: usize = 1;
const LOOK: usize = 2;
const SWEEP: usize = 3;
const HOP: usize = 4;
const SCREENS: usize = 5;
const ICONS: usize = 6;
pub const FRAME: usize = 7;
const RESERVE: usize = 8;
const PEEK: usize = 9;
const LEVELS: usize = 10;
const BLINK: usize = 11;
const RISE: usize = 12;
const KEEP: usize = 13;
const NEXT: usize = 14;

/// What has to be painted again.
const P_BAR: u8 = 1;
const P_DOCK: u8 = 2;
pub const P_POP: u8 = 4;
/// Which places take clicks.
pub const P_CUT: u8 = 8;
pub const P_PEEK: u8 = 16;

pub enum Msg {
    Do(Do),
    Extras(Vec<Extra>),
    Apps(Vec<apps::App>, Vec<String>),
    Icon(String, Option<Vec<u8>>),
    Status(Option<Battery>, Option<Net>, bool),
    /// The numbers are `Shell::moves` from when the reading was asked for.
    Sound(Option<f32>, u32),
    /// With the monitor, if it is the computer's own.
    Bright(Option<f32>, Option<isize>, u32),
    Radios(Option<bool>, Option<bool>),
    Playing(Option<Playing>),
    Files(Vec<(String, String)>),
    Notes(Vec<notes::Note>),
    /// What is behind the glass of a monitor.
    Behind(isize, Option<Picture>),
}

/// Sends to the shell from any thread, and wakes it.
#[derive(Clone)]
pub struct Tell {
    tx: Sender<Msg>,
    main: isize,
}
impl Tell {
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        unsafe {
            let _ = PostMessageW(Some(hwnd(self.main)), win::WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

type Job = Box<dyn FnOnce(&Tell) + Send>;
fn worker(name: &str, tell: Tell) -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    util::spawn(name, move || rx.into_iter().for_each(|j| j(&tell)));
    tx
}

/// What the pointer has hold of.
enum Hold {
    Nothing,
    /// A slider of a panel.
    Slide(usize, Spot),
    /// An icon in the Dock, where it was pressed, and whether it has moved.
    Icon(usize, (f32, f32), bool),
    Extra(usize, bool),
}

pub struct Shell {
    pub gfx: Rc<Gfx>,
    pub cfg: Config,
    /// Beside the Windows taskbar, without taking any keys.
    trial: bool,
    main: isize,
    pub th: Theme,
    live: Option<Live>,
    pub screens: Vec<Screen>,
    /// One for each screen.
    pub docks: Vec<Dock>,
    /// The name above an icon, and the screen it is on.
    label: Option<(usize, Panel)>,
    pub pop: Option<Pop>,
    /// Previews of windows. Unlike a `pop`, they leave the rest of the screen alone.
    pub peek: Option<Pop>,
    leaving: Vec<(Pop, Instant)>,
    /// Waits until what was open is gone from the screen.
    next: Option<Act>,
    pub apps: Vec<apps::App>,
    icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    /// New ones wait to be painted.
    icons_due: bool,
    pub wins: Vec<Win>,
    pub front: isize,
    pub front_app: (String, String),
    pub extras: Vec<(Extra, Rc<Bitmap>)>,
    pub clock: String,
    pub battery: Option<Battery>,
    pub net: Option<Net>,
    pub trash_full: bool,
    pub volume: Option<f32>,
    pub bright: Option<f32>,
    /// The computer's own screen. Any other takes too long to ask again and again.
    own: Option<isize>,
    /// How often brightness and volume were changed here. A reading asked for before the last change is out of date.
    moves: [u32; 2],
    pub radios: (Option<bool>, Option<bool>),
    pub playing: Option<Playing>,
    pub cover: Option<Rc<Bitmap>>,
    pub notes: Vec<notes::Note>,
    pub files: Vec<(String, String)>,
    files_at: Option<Instant>,
    /// Apps that were started and have no window yet.
    hopping: Vec<(String, Instant)>,
    pub mouse: Option<(usize, f32, f32)>,
    hold: Hold,
    todo: u8,
    ticks: u32,
    signature: String,
    pub tell: Tell,
    rx: Receiver<Msg>,
    jobs: Sender<Job>,
    pictures: Sender<Job>,
    /// The latest value of a slider, for the thread that sets it.
    wanted: Arc<Mutex<[Option<f32>; 2]>>,
}

impl Shell {
    pub fn new(trial: bool, main: isize) -> Result<Shell> {
        let gfx = Gfx::new()?;
        // The typeface of macOS if somebody has it, or one much like it.
        if gfx.shared.has_family("SF Pro Text") {
            gfx.shared.set_family("SF Pro Text");
        } else {
            gfx.shared.embed(include_bytes!("../res/InterVariable.ttf"))?;
        }
        let (tx, rx) = channel();
        let tell = Tell { tx, main };
        let file = util::data_dir().join("config.toml");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.is_empty() || rusty_core::config::broken(&text) {
            // About to be written anew, and somebody may have put work into it. Without a file this does nothing.
            let _ = std::fs::copy(&file, file.with_file_name("config.bad.toml"));
        }
        let cfg = Config::read(&text);
        let th = Theme::read(cfg.live_glass, cfg.glass);
        let mut s = Shell {
            gfx,
            cfg,
            trial,
            main,
            th,
            live: None,
            screens: vec![],
            docks: vec![],
            label: None,
            pop: None,
            peek: None,
            leaving: vec![],
            next: None,
            apps: vec![],
            icons: RefCell::default(),
            icons_due: false,
            wins: vec![],
            front: 0,
            front_app: (FINDER.into(), "File Explorer".into()),
            extras: vec![],
            clock: String::new(),
            battery: None,
            net: None,
            trash_full: false,
            volume: None,
            bright: None,
            own: None,
            moves: [0; 2],
            radios: (None, None),
            playing: None,
            cover: None,
            notes: vec![],
            files: vec![],
            files_at: None,
            hopping: vec![],
            mouse: None,
            hold: Hold::Nothing,
            todo: 0,
            ticks: 0,
            signature: String::new(),
            jobs: worker("jobs", tell.clone()),
            pictures: worker("icons", tell.clone()),
            tell,
            rx,
            wanted: Arc::default(),
        };
        if s.cfg.live_glass {
            let t = s.tell.clone();
            s.live = Live::start(move |on, p| t.send(Msg::Behind(on, p))).ok();
        }
        s.own_icons();
        s.clock = status::clock().0;
        s.job(|t| {
            let all = apps::installed();
            let pins = apps::taskbar_pins(&all);
            t.send(Msg::Apps(all, pins));
        });
        s.poll();
        s.build()?;
        if !trial {
            taskbar::hide();
            let t = s.tell.clone();
            tray::start(move |e| t.send(Msg::Extras(e)));
            if s.cfg.keys {
                let t = s.tell.clone();
                keys::start(move |d| t.send(Msg::Do(d)));
            }
        }
        win::listen();
        win::timer(main, TICK, 1000);
        s.look();
        s.flush();
        Ok(s)
    }
    pub fn job(&self, f: impl FnOnce(&Tell) + Send + 'static) {
        let _ = self.jobs.send(Box::new(f));
    }
    fn own_icons(&mut self) {
        let mut i = self.icons.borrow_mut();
        i.insert(LAUNCHPAD.into(), art::launchpad(&self.gfx));
        i.insert(DOWNLOADS.into(), art::downloads(&self.gfx));
        i.insert(TRASH.into(), art::trash(&self.gfx, self.trash_full));
    }
    /// The icon of an app or file. If it is not there yet it is sent for, and everything is painted
    /// again when it comes.
    pub fn icon(&self, id: &str) -> Option<Rc<Bitmap>> {
        if id == LINE {
            return None;
        }
        if let Some(b) = self.icons.borrow().get(id) {
            return b.clone();
        }
        self.icons.borrow_mut().insert(id.into(), None);
        let id = id.to_string();
        let _ = self.pictures.send(Box::new(move |t| {
            let px = apps::picture(if id == FINDER { apps::EXPLORER } else { &id });
            t.send(Msg::Icon(id, px));
        }));
        None
    }
    fn save(&self) {
        let _ = util::save(&util::data_dir().join("config.toml"), &self.cfg.write());
    }

    // ---- Screens

    fn sign() -> String {
        let mut wall = [0u16; 520];
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, 520, Some(wall.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        let wall = util::text(&wall);
        let at = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let copy = util::env("APPDATA").join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
        format!("{wall} {:?} {:?} {:?} {:?}", at(wall.as_ref()), at(&copy), util::reg_u32(PERSONAL, "AppsUseLightTheme"), util::reg_u32(PERSONAL, "EnableTransparency"))
    }
    /// Make everything anew: at the start, and when screens or colours have changed.
    fn build(&mut self) -> Result<()> {
        self.signature = Self::sign();
        self.th = Theme::read(self.cfg.live_glass, self.cfg.glass);
        self.close(false);
        // These tell of screens that may be gone.
        (self.mouse, self.own) = (None, None);
        if !matches!(std::mem::replace(&mut self.hold, Hold::Nothing), Hold::Nothing) {
            win::capture(None);
        }
        (self.leaving, self.label, self.peek, self.docks) = (vec![], None, None, vec![]);
        if !self.trial {
            for s in &self.screens {
                taskbar::reserve(s.input, true, RECT::default());
                taskbar::reserve(s.view, false, RECT::default());
            }
        }
        self.screens.clear();
        for m in win::monitors() {
            self.screens.push(Screen::new(&self.gfx, m, &self.th, self.live.as_ref())?);
        }
        self.make_docks()?;
        for s in &mut self.screens {
            s.show(true);
        }
        self.reserve();
        self.todo = 0xff;
        Ok(())
    }
    fn make_docks(&mut self) -> Result<()> {
        (self.label, self.peek) = (None, None);
        self.docks.clear();
        for s in &self.screens {
            let floor = if self.trial { (s.mon.work.bottom - s.mon.r.top) as f32 / s.k } else { s.h };
            let mut d = Dock::new(s, &self.th, self.cfg.dock_size, self.cfg.magnify, floor)?;
            if self.cfg.autohide {
                d.hide(true, true)?;
            }
            self.docks.push(d);
        }
        self.todo |= P_DOCK | P_CUT;
        Ok(())
    }
    fn reserve(&self) {
        if self.trial {
            return;
        }
        for (i, s) in self.screens.iter().enumerate() {
            let r = s.mon.r;
            taskbar::reserve(s.input, true, RECT { bottom: r.top + (BAR * s.k) as i32, ..r });
            let up = self.docks.get(i).filter(|_| !self.cfg.autohide).map_or(0, |d| (d.rest.h + 8.0 * s.k) as i32);
            taskbar::reserve(s.view, false, RECT { top: r.bottom - up, ..r });
        }
    }
    /// Tell Windows which places take clicks.
    fn cut(&self) {
        // Next to Control Center, the windows of other programs still scroll.
        let aside = matches!((&self.hold, self.pop.as_ref().map(|p| &p.kind)), (Hold::Nothing, Some(Kind::Control))) && !wins::above(self.front);
        win::clicks(self.main, aside);
        for (i, s) in self.screens.iter().enumerate() {
            let (w, h) = (s.px().0 as i32, s.px().1 as i32);
            if !aside && (self.pop.is_some() || self.next.is_some() || !matches!(self.hold, Hold::Nothing)) {
                // A click anywhere else closes what is open, or about to be.
                win::cut(s.input, &[RECT { left: 0, top: 0, right: w, bottom: h }]);
                continue;
            }
            let mut parts = vec![RECT { left: 0, top: 0, right: w, bottom: (BAR * s.k) as i32 }];
            for r in self.pop.iter().filter(|p| p.on == i).flat_map(|p| &p.panels).map(|q| q.r.scale(s.k)) {
                parts.push(RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 });
            }
            if let Some(d) = self.docks.get(i) {
                let a = d.area();
                let top = if d.away { h - 2 } else { a.y as i32 };
                parts.push(RECT { left: a.x as i32, top, right: a.right() as i32, bottom: h });
            }
            if let Some(z) = self.zone().filter(|z| z.0 == i).map(|z| z.1.scale(s.k)) {
                parts.push(RECT { left: z.x as i32, top: z.y as i32, right: z.right() as i32, bottom: z.bottom() as i32 });
            }
            win::cut(s.input, &parts);
        }
    }

    // ---- Windows of other programs

    /// Which app a window belongs to: its id and its name.
    pub fn app_of(&self, w: &Win) -> (String, String) {
        if w.exe.ends_with(r"\explorer.exe") {
            return (FINDER.into(), "File Explorer".into());
        }
        let by_id = self.apps.iter().find(|a| !w.aumid.is_empty() && a.id == w.aumid);
        match by_id.or_else(|| self.apps.iter().find(|a| !a.exe.is_empty() && a.exe == w.exe)) {
            Some(a) => (a.id.clone(), a.name.clone()),
            None => {
                let stem = w.exe.rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe");
                let mut c = stem.chars();
                (format!("exe:{}", w.exe), c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default())
            }
        }
    }
    pub fn windows_of(&self, id: &str) -> Vec<&Win> {
        self.wins.iter().filter(|w| self.app_of(w).0 == id).collect()
    }
    fn look(&mut self) {
        self.wins = wins::list();
        let f = wins::front();
        // While something of ours has the keyboard, the program before still counts.
        if f != 0 && wins::pid(f) != std::process::id() {
            self.front = f;
            self.todo |= P_CUT;
            let (exe, aumid) = wins::owner(f);
            let app = self.app_of(&Win { hwnd: f, title: String::new(), exe, aumid, min: false });
            // Helpers without a window of their own do not count as apps.
            let real = if app.0 == FINDER { ["Progman", "WorkerW", "CabinetWClass"].contains(&wins::class(f).as_str()) } else { !self.windows_of(&app.0).is_empty() };
            if real && app != self.front_app {
                self.front_app = app;
                self.todo |= P_BAR;
            }
        }
        let open: Vec<String> = self.wins.iter().map(|w| self.app_of(w).0).collect();
        // The jump that is under way still ends on the ground.
        for (_, until) in self.hopping.iter_mut().filter(|h| open.contains(&h.0)) {
            *until = Instant::now().min(*until);
        }
        self.full_screens();
        self.todo |= P_DOCK;
        // Programs that were stopped leave their icon in the menu bar.
        let had = self.extras.len();
        self.extras.retain(|(e, _)| wins::exists(e.icon.window as i32 as isize));
        if self.extras.len() != had {
            self.todo |= P_BAR;
        }
        if let Some(Kind::Peek(p)) = self.peek.as_ref().map(|p| &p.kind) {
            let mut now: Vec<(isize, String)> = self.windows_of(&p.id).iter().map(|w| (w.hwnd, w.title.clone())).collect();
            now.sort();
            let (on, id, x) = (self.peek.as_ref().map_or(0, |p| p.on), p.id.clone(), p.x);
            if now.is_empty() {
                self.close_peek();
            } else if now != p.wins {
                self.open_peek(on, &id, x);
            }
        }
    }
    /// Get out of the way of videos and games.
    fn full_screens(&mut self) {
        // The front window, and on the other screens the topmost one there.
        let mut seen = vec![];
        let mut full = vec![];
        for h in std::iter::once(self.front).chain(self.wins.iter().filter(|w| !w.min).map(|w| w.hwnd)) {
            let m = status::monitor_of(h);
            if !seen.contains(&m) {
                seen.push(m);
                full.extend(wins::covers(h));
            }
        }
        for s in &mut self.screens {
            s.show(self.pop.is_some() || !full.contains(&s.mon.id));
        }
    }
    fn items(&self) -> Vec<Item> {
        let mut open: Vec<String> = vec![];
        for w in self.wins.iter().rev() {
            let id = self.app_of(w).0;
            if !open.contains(&id) {
                open.push(id);
            }
        }
        let mut ids: Vec<String> = vec![FINDER.into(), LAUNCHPAD.into()];
        // A pin whose app is gone stays in the settings but not in the Dock.
        ids.extend(self.cfg.pins.iter().filter(|p| self.apps.is_empty() || p.starts_with("exe:") || self.apps.iter().any(|a| a.id == **p)).cloned());
        // Those already there keep their places, and new ones come last.
        if let Some(d) = self.docks.first() {
            let now: Vec<String> = (0..).map(|i| d.id(i).to_string()).take_while(|i| !i.is_empty()).collect();
            open.sort_by_key(|o| now.iter().position(|n| n == o).unwrap_or(usize::MAX));
        }
        for o in &open {
            if !ids.contains(o) {
                ids.push(o.clone());
            }
        }
        let mut items: Vec<Item> = ids.into_iter().map(|id| Item { running: open.contains(&id), id }).collect();
        items.extend([LINE, DOWNLOADS, TRASH].map(|id| Item { id: id.into(), running: false }));
        items
    }

    // ---- Painting

    pub fn todo(&mut self, bits: u8) {
        self.todo |= bits;
    }
    fn flush(&mut self) {
        let todo = std::mem::take(&mut self.todo);
        if todo & P_DOCK != 0 && !matches!(self.hold, Hold::Icon(_, _, true)) {
            let items = self.items();
            let mut all = std::mem::take(&mut self.docks);
            for d in &mut all {
                let was = d.rest;
                let _ = d.sync(&items, |id| self.icon(id));
                if d.rest != was {
                    self.todo |= P_CUT;
                }
            }
            self.docks = all;
            win::timer(self.main, SWEEP, 250);
        }
        if todo & P_BAR != 0 {
            let mut all = std::mem::take(&mut self.screens);
            for (i, s) in all.iter_mut().enumerate() {
                let light = s.light_text;
                let wide = s.w;
                let _ = s.paint_bar(&self.th, None, |ui| self.draw_bar(ui, i, wide, light));
            }
            self.screens = all;
        }
        if todo & P_POP != 0 {
            self.paint_pop();
        }
        if todo & P_PEEK != 0 {
            self.paint_peek();
        }
        if (todo | self.todo) & P_CUT != 0 {
            self.todo &= !P_CUT;
            self.cut();
        }
    }
    pub fn hide_label(&self) {
        if let Some((_, l)) = &self.label {
            let _ = l.glass.hide();
        }
    }
    /// The app under the pointer, if it has windows to show: screen, place in the Dock and id.
    fn hovered(&self) -> Option<(usize, usize, String)> {
        let on = self.mouse?.0;
        let d = self.docks.get(on)?;
        let n = d.hover.filter(|_| self.pop.is_none() && matches!(self.hold, Hold::Nothing))?;
        (!self.windows_of(d.id(n)).is_empty()).then(|| (on, n, d.id(n).to_string()))
    }
    /// Where the pointer may be without the previews going away: on them, and on the way there.
    fn zone(&self) -> Option<(usize, Rect)> {
        let p = self.peek.as_ref()?;
        let foot = self.docks.get(p.on)?.rest.y / self.screens.get(p.on)?.k;
        let r = p.panels[0].r;
        Some((p.on, Rect { h: foot - r.y, ..r }))
    }
    fn in_zone(&self) -> bool {
        matches!((self.zone(), self.mouse), (Some((on, r)), Some((i, x, y))) if on == i && r.contains(x, y))
    }
    fn look_closer(&mut self) {
        if let Some((on, n, id)) = self.hovered() {
            if !matches!(self.peek.as_ref().map(|p| (p.on, &p.kind)), Some((o, Kind::Peek(p))) if o == on && p.id == id) {
                let k = self.screens[on].k;
                let x = self.docks[on].tip(n, self.mouse.map_or(0.0, |m| m.1) * k).0 / k;
                self.open_peek(on, &id, x);
            }
        } else if !self.in_zone() {
            self.close_peek();
        }
    }
    fn close_peek(&mut self) {
        let Some(mut p) = self.peek.take() else { return };
        if let Kind::Peek(q) = &mut p.kind {
            q.thumbs.clear();
        }
        let _ = p.panels[0].glass.pop_out(Duration::from_millis(90));
        self.leaving.push((p, Instant::now() + Duration::from_millis(200)));
        win::timer(self.main, SWEEP, 220);
        self.todo |= P_CUT;
    }
    /// The name above the icon under the pointer.
    fn name_icon(&mut self, changed: bool) {
        let on = self.mouse.map_or(0, |m| m.0);
        let hover = self.docks.get(on).and_then(|d| d.hover).filter(|_| self.pop.is_none() && self.peek.is_none() && !matches!(self.hold, Hold::Icon(_, _, true)));
        // A bouncing icon would jump through its name.
        let hover = hover.filter(|i| !self.hopping.iter().any(|h| h.0 == self.docks[on].id(*i)));
        let (Some(i), Some((_, x, _)), Some(s)) = (hover, self.mouse, self.screens.get(on)) else {
            self.hide_label();
            return;
        };
        let d = &self.docks[on];
        let id = d.id(i);
        let name = match id {
            FINDER => "File Explorer".into(),
            LAUNCHPAD => "Apps".into(),
            DOWNLOADS => "Downloads".into(),
            TRASH => "Recycle Bin".into(),
            _ => self.app_name(id),
        };
        let (cx, top) = d.tip(i, x * s.k);
        // Measured on macOS 27: the tip below it ends 7.5 above the Dock.
        let w = self.gfx.shared.measure(&name, 12.5, REGULAR, None).0.ceil() + 27.0;
        let r = rect(cx / s.k - w / 2.0, top / s.k - 40.0, w, 26.3);
        // It may have come before there was a picture of what is behind it.
        if self.label.as_ref().is_none_or(|l| l.0 != on || l.1.glass.is_apart() != s.filmed()) {
            self.label = Panel::new(s, &self.th, r, 13.15, Make::Label).ok().map(|l| (on, l));
        }
        if let Some((_, l)) = &mut self.label {
            let _ = l.place(r, None);
            if changed || !l.glass.visible() {
                let _ = l.paint(&self.th, None, |ui| ui.text(&name, ui.area(), 12.5, REGULAR, ui.t.text, Align::Center));
                let _ = l.glass.show();
            }
        }
    }
    pub fn app_name(&self, id: &str) -> String {
        self.apps
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.clone())
            .or_else(|| self.wins.iter().map(|w| self.app_of(w)).find(|a| a.0 == id).map(|a| a.1))
            .unwrap_or_else(|| id.rsplit(['\\', '!']).next().unwrap_or(id).trim_end_matches(".exe").to_string())
    }

    // ---- Events

    /// Returns `false` when it is time to end.
    pub fn handle(&mut self) -> bool {
        while let Some(e) = win::next() {
            match e {
                Ev::Quit => return false,
                Ev::Move(h, x, y) => self.moved(h, x, y),
                Ev::Leave(h) => {
                    if let Some(i) = self.screens.iter().position(|s| s.input == h).filter(|_| matches!(self.hold, Hold::Nothing)) {
                        self.pointer_left(i);
                    }
                }
                Ev::Down(h, x, y, right) => {
                    self.moved(h, x, y);
                    self.down(right);
                }
                Ev::Up(h, x, y, right) => {
                    self.moved(h, x, y);
                    self.up(right);
                }
                Ev::Wheel(d) => self.wheel(d),
                Ev::Outside => {
                    if matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Control)) {
                        self.close(false);
                    }
                }
                Ev::Key(k, ctrl) => self.key(k, ctrl),
                Ev::Char(c) => self.typed(c),
                Ev::Blur => {
                    if self.pop.as_ref().is_some_and(|p| p.typed) {
                        self.close(false);
                    }
                }
                // Nobody will tell us where a drag ends now. A mere press may still become a click.
                Ev::Lost => match self.hold {
                    Hold::Icon(_, _, true) => {
                        self.hold = Hold::Nothing;
                        self.docks.iter_mut().for_each(|d| drop(d.drop_icon()));
                        self.todo |= P_DOCK | P_CUT;
                    }
                    Hold::Slide(..) => {
                        self.hold = Hold::Nothing;
                        self.todo |= P_CUT;
                    }
                    _ => {}
                },
                Ev::Timer(t) => self.timer(t),
                Ev::Wake => {
                    while let Ok(m) = self.rx.try_recv() {
                        self.message(m);
                    }
                }
                Ev::Screens => win::timer(self.main, SCREENS, 400),
                Ev::Settings => {
                    if Self::sign() != self.signature {
                        win::timer(self.main, SCREENS, 600);
                    }
                }
                Ev::Taskbar => {
                    if !self.trial {
                        taskbar::hide();
                        // The new Explorer knows nothing of the room we keep, and needs a moment first.
                        win::timer(self.main, RESERVE, 1500);
                    }
                }
                Ev::Windows => win::timer(self.main, LOOK, 60),
                Ev::Gone(h) => {
                    if self.wins.iter().any(|w| w.hwnd == h) || self.extras.iter().any(|(e, _)| e.icon.window as i32 as isize == h) {
                        win::timer(self.main, LOOK, 60);
                    }
                }
            }
        }
        self.flush();
        true
    }
    fn timer(&mut self, t: usize) {
        if t != TICK && t != FRAME {
            win::timer(self.main, t, 0);
        }
        match t {
            TICK => {
                self.ticks += 1;
                if self.gfx.recover() {
                    win::timer(self.main, SCREENS, 100);
                }
                let clock = status::clock().0;
                if clock != self.clock {
                    self.clock = clock;
                    self.todo |= P_BAR;
                }
                self.full_screens();
                if !self.trial {
                    taskbar::keep_hidden();
                }
                if self.ticks % 15 == 0 {
                    self.poll();
                }
                if matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Control)) {
                    self.job(|t| t.send(Msg::Playing(status::playing())));
                }
            }
            LOOK => {
                // One of the windows that came may be the taskbar.
                if !self.trial {
                    taskbar::keep_hidden();
                }
                self.look();
            }
            SWEEP => {
                let now = Instant::now();
                let had = !self.leaving.is_empty();
                self.leaving.retain(|l| now < l.1);
                if had && self.leaving.is_empty() && self.pop.is_none() && self.peek.is_none() {
                    self.gfx.trim();
                }
                if self.docks.iter_mut().any(Dock::sweep) || !self.leaving.is_empty() {
                    win::timer(self.main, SWEEP, 100);
                }
            }
            HOP => {
                self.hopping.retain(|h| Instant::now() < h.1);
                for d in &self.docks {
                    self.hopping.iter().for_each(|h| d.bounce(&h.0));
                }
                if !self.hopping.is_empty() {
                    win::timer(self.main, HOP, dock::JUMP.as_millis() as u32);
                }
            }
            NEXT => {
                if let Some(a) = self.next.take() {
                    self.open(a);
                    self.todo |= P_CUT;
                }
            }
            BLINK => {
                let Some(Kind::Menu { rows, pick, taken: Some(n), .. }) = self.pop.as_mut().map(|p| &mut p.kind) else { return };
                if pick.is_none() {
                    *pick = Some(*n);
                    self.todo |= P_POP;
                    win::timer(self.main, BLINK, 45);
                } else {
                    let a = rows[*n].act.clone();
                    self.close(true);
                    self.act(a);
                }
            }
            SCREENS => {
                self.gfx.recover();
                if let Err(e) = self.build() {
                    // A screen may be on its way out just now.
                    eprintln!("screens: {e}");
                    win::timer(self.main, SCREENS, 1000);
                }
            }
            LEVELS => {
                let Some(Pop { on, kind: Kind::Control, .. }) = &self.pop else { return };
                let m = self.screens.get(*on).map(|s| s.mon.id);
                if m.is_some() && m == self.own {
                    let n = self.moves[0];
                    self.job(move |t| t.send(Msg::Bright(status::own_brightness(), m, n)));
                }
                // Its answer starts the next round.
                self.ask_volume();
            }
            PEEK => self.look_closer(),
            KEEP => {
                self.save();
                for s in &self.screens {
                    let _ = s.tune(&self.th);
                }
            }
            RISE => {
                let at = self.mouse.map(|(i, x, y)| (i, x * self.screens[i].k, y * self.screens[i].k));
                for (i, d) in self.docks.iter_mut().enumerate() {
                    if std::mem::take(&mut d.called) && at.is_some_and(|a| a.0 == i && d.calls(a.1, a.2)) {
                        let _ = d.hide(false, false);
                        self.todo |= P_CUT;
                    }
                }
                if let Some((i, x, y)) = at {
                    self.over_dock(i, x, y);
                }
            }
            ICONS => {
                self.icons_due = false;
                self.todo |= P_DOCK | P_POP | P_PEEK;
            }
            RESERVE => self.reserve(),
            FRAME => self.frame(),
            _ => {}
        }
    }
    fn poll(&self) {
        self.job(|t| t.send(Msg::Status(status::battery(), status::network(), apps::trash() > 0)));
    }
    fn message(&mut self, m: Msg) {
        match m {
            Msg::Do(d) => self.hotkey(d),
            Msg::Behind(on, p) => {
                if p.is_none() {
                    // Without it there is nothing behind what is open.
                    self.close(false);
                    self.close_peek();
                    self.label = None;
                }
                if let Some(s) = self.screens.iter_mut().find(|s| s.mon.id == on) {
                    let _ = s.bend(p);
                }
            }
            Msg::Extras(e) => {
                self.extras = e.into_iter().map(|e| (e.clone(), Bitmap::new(tray::SIZE as u32, tray::SIZE as u32, e.px))).collect();
                self.todo |= P_BAR;
            }
            Msg::Apps(mut a, pins) => {
                if let Some(e) = a.iter_mut().find(|a| a.id.eq_ignore_ascii_case(apps::EXPLORER)) {
                    e.id = FINDER.into();
                }
                let first = std::mem::replace(&mut self.apps, a).is_empty() && !self.apps.is_empty();
                if !self.cfg.imported {
                    self.cfg.imported = true;
                    self.cfg.pins.extend(pins.into_iter().filter(|p| !p.eq_ignore_ascii_case(apps::EXPLORER)));
                    let settings = self.apps.iter().find(|a| a.id.starts_with("windows.immersivecontrolpanel")).map(|a| a.id.clone());
                    self.cfg.pins.extend(settings);
                    self.save();
                }
                // Now that names are known.
                self.look();
                // It was opened before there was anything to show.
                if let Some(Kind::Launchpad(l)) = self.pop.as_mut().map(|p| &mut p.kind).filter(|_| first) {
                    let typed = std::mem::take(&mut l.field);
                    self.close(false);
                    self.open(Act::Launchpad);
                    if let Some(f) = self.field() {
                        *f = typed;
                    }
                    self.search();
                }
            }
            Msg::Icon(id, px) => {
                let n = apps::SIZE as u32;
                self.icons.borrow_mut().insert(id, px.map(|px| Bitmap::new(n, n, px)));
                // Launchpad asks for all of them at once, and that is a lot to paint.
                let many = matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Launchpad(_)));
                if !self.icons_due {
                    self.icons_due = true;
                    win::timer(self.main, ICONS, if many { 250 } else { 40 });
                }
                return;
            }
            Msg::Status(b, n, full) => {
                if (b, &n) != (self.battery, &self.net) {
                    (self.battery, self.net) = (b, n);
                    self.todo |= P_BAR;
                }
                if full != self.trash_full {
                    self.trash_full = full;
                    self.icons.borrow_mut().insert(TRASH.into(), art::trash(&self.gfx, full));
                    self.todo |= P_DOCK;
                }
            }
            Msg::Sound(v, n) => {
                if matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Control)) {
                    win::timer(self.main, LEVELS, 100);
                }
                if v == self.volume || n != self.moves[1] {
                    return;
                }
                self.volume = v;
            }
            Msg::Bright(v, own, n) => {
                self.own = own;
                if v == self.bright || n != self.moves[0] {
                    return;
                }
                self.bright = v;
            }
            Msg::Radios(w, b) => {
                self.radios = (w, b);
                self.poll();
            }
            Msg::Playing(p) => {
                if p != self.playing {
                    self.cover = p.as_ref().and_then(|p| p.cover.clone()).map(|(w, h, px)| Bitmap::new(w, h, px));
                    self.playing = p;
                } else {
                    return;
                }
            }
            Msg::Files(f) => {
                self.files = f;
                // They come last in the list, so what is picked stays where it is.
                let was = if let Some(Kind::Spotlight { pick, .. }) = self.pop.as_ref().map(|p| &p.kind) { *pick } else { 0 };
                self.search();
                if let Some(Kind::Spotlight { pick, hits, .. }) = self.pop.as_mut().map(|p| &mut p.kind) {
                    *pick = was.min(hits.len().saturating_sub(1));
                }
            }
            Msg::Notes(n) => {
                if n == self.notes {
                    return;
                }
                self.notes = n;
                self.fit_notes();
            }
        }
        self.todo |= P_POP;
    }

    // ---- Pointer

    fn moved(&mut self, h: isize, x: f32, y: f32) {
        let Some(i) = self.screens.iter().position(|s| s.input == h) else { return };
        let k = self.screens[i].k;
        let (px, py, x, y) = (x, y, x / k, y / k);
        let before = self.hot();
        // Windows also says so when something opens under a pointer that rests. The keys may be in use then.
        let rests = self.mouse.map_or(self.pop.is_some(), |m| m == (i, x, y));
        self.mouse = Some((i, x, y));
        match &self.hold {
            Hold::Slide(p, spot) => {
                let (p, spot) = (*p, spot.clone());
                self.slide(p, &spot);
                return;
            }
            Hold::Icon(n, from, moving) => {
                let (n, from, moving) = (*n, *from, *moving);
                if moving || (x - from.0).hypot(y - from.1) > 6.0 {
                    if !moving && !win::pressed() {
                        // It was let go where we could not see it.
                        self.hold = Hold::Nothing;
                        win::capture(None);
                        self.docks.iter().for_each(|d| d.press(None));
                        self.todo |= P_CUT;
                        return;
                    }
                    if let Some(d) = self.docks.get_mut(i) {
                        // Finder and Launchpad come first, then the pins, then the other open apps.
                        let last = (2..).find(|i| !self.cfg.pins.iter().any(|p| p == d.id(*i))).unwrap_or(2);
                        let id = d.id(n).to_string();
                        // Finder, Launchpad and what is right of the line stay where they are.
                        if !matches!(id.as_str(), FINDER | LAUNCHPAD | DOWNLOADS | TRASH) {
                            d.press(None);
                            let _ = d.drag(n, px, py, 2..last.max(n.min(last) + 1));
                            self.hold = Hold::Icon(n, from, true);
                            self.name_icon(false);
                        }
                    }
                }
                return;
            }
            _ => {}
        }
        if let Some(p) = self.pop.as_mut().filter(|_| !rests) {
            let mut again = false;
            let on = p.on == i;
            let spot = p.panels.first().filter(|_| on).and_then(|q| q.at(x, y).map(|s| s.act.clone()));
            match (&mut p.kind, spot) {
                (Kind::Menu { rows, pick, taken: None, .. }, spot) => {
                    let new = match spot {
                        Some(Act::Pick(n)) if rows[n].live => Some(n),
                        _ => None,
                    };
                    again = *pick != new;
                    *pick = new;
                }
                (Kind::Spotlight { pick, .. } | Kind::Switcher { pick, .. }, Some(Act::Pick(n))) => {
                    again = *pick != n;
                    *pick = n;
                }
                (Kind::Overview(o), _) if on => again = o.hover(x, y),
                _ => {}
            }
            if again {
                self.todo |= P_POP;
            }
        }
        if self.hot() != before {
            self.todo |= P_POP | P_PEEK;
        }
        // With one menu open, the others open under the pointer.
        if !rests && matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Menu { bar: true, taken: None, .. })) && y < BAR {
            if let Some(Spot { act: Act::Menu(w), r, .. }) = self.screens[i].bar_spots.iter().find(|s| s.r.contains(x, y)).cloned() {
                if !matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Menu { which, .. }) if *which == w) {
                    self.open_menu(w, i, r);
                }
            }
        }
        self.over_dock(i, px, py);
    }
    /// Which place of the open panels the pointer is on.
    fn hot(&self) -> Option<(usize, usize)> {
        let (p, (i, x, y)) = (self.pop.as_ref().or(self.peek.as_ref())?, self.mouse?);
        let n = p.panels.iter().position(|q| p.on == i && q.r.contains(x, y))?;
        let q = &p.panels[n];
        Some((n, q.spots.iter().rposition(|s| s.r.contains(x - q.r.x, y - q.r.y)).unwrap_or(usize::MAX)))
    }
    fn over_dock(&mut self, i: usize, px: f32, py: f32) {
        let menu = self.pop.as_ref().is_some_and(|p| !matches!(p.kind, Kind::Launchpad(_)));
        let Some(d) = self.docks.get_mut(i) else { return };
        if d.calls(px, py) && !std::mem::replace(&mut d.called, true) {
            // As long as a Mac waits.
            win::timer(self.main, RISE, 200);
        }
        let inside = !d.away && d.owns(px, py) && !menu;
        let had = d.hover.is_some() || inside;
        let was = d.area();
        let changed = d.pointer(inside.then_some(px)).unwrap_or(false);
        if d.area() != was {
            self.todo |= P_CUT;
        }
        if had {
            self.name_icon(changed);
        }
        let open = self.peek.is_some();
        if changed {
            // The first takes a moment, so that they do not pop up when the pointer only passes by.
            let wait = match (self.hovered().is_some(), open) {
                (true, true) => 30,
                (true, false) => 400,
                (false, true) => 250,
                (false, false) => 0,
            };
            win::timer(self.main, PEEK, wait);
        } else if open && self.hovered().is_none() && !self.in_zone() {
            win::timer(self.main, PEEK, 250);
        }
    }
    fn pointer_left(&mut self, i: usize) {
        self.todo |= P_CUT;
        if let Some(d) = self.docks.get_mut(i) {
            let _ = d.pointer(None);
            if self.cfg.autohide && self.pop.is_none() {
                let _ = d.hide(true, false);
            }
        }
        if self.peek.as_ref().is_some_and(|p| p.on == i) {
            win::timer(self.main, PEEK, 250);
        }
        // It may be on the next screen already.
        if self.mouse.is_some_and(|m| m.0 != i) {
            return;
        }
        if self.hot().is_some() {
            self.todo |= P_POP;
        }
        self.mouse = None;
        self.name_icon(false);
        if let Some(Kind::Menu { pick, .. }) = self.pop.as_mut().map(|p| &mut p.kind) {
            *pick = None;
            self.todo |= P_POP;
        }
    }
    fn down(&mut self, right: bool) {
        let Some((i, x, y)) = self.mouse else { return };
        // What was chosen in a menu still blinks, and is done first.
        if matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Menu { taken: Some(_), .. })) {
            return;
        }
        if self.peek.as_ref().is_some_and(|p| p.on == i && p.panels[0].r.contains(x, y)) {
            return;
        }
        win::timer(self.main, PEEK, 0);
        self.close_peek();
        if let Some(p) = self.pop.as_ref() {
            let hit = p.panels.iter().enumerate().rev().find(|(_, q)| p.on == i && q.holds(x, y)).map(|(n, q)| (n, q.at(x, y).cloned()));
            if let Some((n, spot)) = hit {
                if let Some(s) = spot.filter(|s| s.slide) {
                    self.slide(n, &s);
                    // It may have been let go already, where we could not see it.
                    if win::pressed() {
                        self.hold = Hold::Slide(n, s);
                        win::capture(Some(self.screens[i].input));
                    }
                }
                return;
            }
        }
        let k = self.screens[i].k;
        let on_dock = self.docks.get(i).is_some_and(|d| !d.away && d.owns(x * k, y * k));
        let big = self.pop.as_ref().is_some_and(|p| matches!(p.kind, Kind::Overview(_)));
        if y < BAR && !big {
            let spot = self.screens[i].bar_spots.iter().find(|s| s.r.contains(x, y)).cloned();
            if let Some(Spot { act: Act::Extra(n), .. }) = spot {
                self.close(false);
                self.hold = Hold::Extra(n, right);
                return;
            }
            // A second click on the same title closes its menu.
            let open = self.pop.as_ref().and_then(|p| p.act());
            self.close(false);
            if let Some(s) = spot.filter(|s| Some(&s.act) != open.as_ref()) {
                match s.act {
                    Act::Menu(w) => self.open_menu(w, i, s.r),
                    a => self.act(a),
                }
            }
            return;
        }
        if big && !on_dock {
            // It decides when the button is let go.
            return;
        }
        let had = self.pop.is_some();
        // A second click on Apps closes them again.
        let apps = matches!(self.pop.as_ref().map(|p| &p.kind), Some(Kind::Launchpad(_)));
        let again = apps && !right && on_dock && self.docks[i].hover.is_some_and(|n| self.docks[i].id(n) == LAUNCHPAD);
        self.close(again);
        if !on_dock || again {
            return;
        }
        let d = &mut self.docks[i];
        let hover = d.hover.or_else(|| had.then(|| d.pointer(Some(x * k)).ok().and(d.hover)).flatten());
        let Some(n) = hover else { return };
        if right {
            let id = d.id(n).to_string();
            let (cx, top) = d.tip(n, x * k);
            self.open_menu(Which::Dock(id), i, rect(cx / k, top / k, 0.0, 0.0));
        } else {
            d.press(Some(n));
            self.hold = Hold::Icon(n, (x, y), false);
            win::capture(Some(self.screens[i].input));
            self.todo |= P_CUT;
        }
    }
    fn up(&mut self, right: bool) {
        let Some((i, x, y)) = self.mouse else { return };
        let hold = std::mem::replace(&mut self.hold, Hold::Nothing);
        self.todo |= P_CUT;
        match hold {
            Hold::Slide(_, s) => {
                if s.act == Act::Glass {
                    win::timer(self.main, KEEP, 1);
                }
                return win::capture(None);
            }
            Hold::Extra(n, right) => {
                if let Some((e, _)) = self.extras.get(n) {
                    let m = &self.screens[i];
                    tray::click(&e.icon, right, m.mon.r.left + (x * m.k) as i32, m.mon.r.top + (y * m.k) as i32);
                }
                return;
            }
            Hold::Icon(n, _, moved) => {
                win::capture(None);
                let Some(d) = self.docks.get_mut(i) else { return };
                d.press(None);
                let id = d.id(n).to_string();
                if !moved {
                    self.act(Act::Dock(id));
                    return;
                }
                match d.drop_icon().unwrap_or(None) {
                    Some(to) => self.cfg.pin(&id, d.id(to.wrapping_sub(1)), d.id(to + 1)),
                    None => self.cfg.pins.retain(|p| *p != id),
                }
                self.save();
                self.todo |= P_DOCK;
                return;
            }
            Hold::Nothing => {}
        }
        if right {
            return;
        }
        if let Some(a) = self.peek.as_ref().filter(|p| p.on == i).and_then(|p| p.panels[0].at(x, y)).map(|s| s.act.clone()) {
            if !matches!(a, Act::Close(_)) {
                self.close_peek();
            }
            return self.act(a);
        }
        let Some(p) = self.pop.as_ref() else { return };
        let spot = p.panels.iter().rev().find(|q| p.on == i && q.r.contains(x, y)).map(|q| q.at(x, y).map(|s| s.act.clone()));
        match (spot, &p.kind) {
            (Some(Some(a)), _) => self.act(a),
            (Some(None), _) => {}
            (None, Kind::Overview(o)) => match o.at(x, y).filter(|_| p.on == i) {
                Some(h) => self.leave_overview(Some(h)),
                None => self.leave_overview(None),
            },
            _ => {}
        }
    }
    fn wheel(&mut self, d: f32) {
        self.scroll(-d * 90.0);
    }
    fn slide(&mut self, panel: usize, s: &Spot) {
        // Alt+Tab may have put something else in its place since the button went down.
        let open = self.pop.as_ref().filter(|p| matches!(p.kind, Kind::Control));
        let (Some(p), Some((_, x, _))) = (open.and_then(|p| p.panels.get(panel)), self.mouse) else { return };
        let v = (x - p.r.x - s.r.x - SLACK) / (s.r.w - 2.0 * SLACK).max(1.0);
        match s.act {
            Act::Glass => self.set_glass(v),
            _ => self.set_level(s.act == Act::Volume, v),
        }
    }
    fn set_glass(&mut self, v: f32) {
        // The middle is how it was made, so it is easy to find again.
        let v = if (v - 0.5).abs() < 0.03 { 0.5 } else { v.clamp(0.0, 1.0) };
        (self.cfg.glass, self.th.solid) = (v, v);
        for d in &self.docks {
            d.tune(&self.th);
        }
        self.todo |= P_POP;
        // Once it rests.
        win::timer(self.main, KEEP, 400);
    }
    fn ask_volume(&self) {
        let n = self.moves[1];
        self.job(move |t| t.send(Msg::Sound(status::volume(), n)));
    }
    fn set_level(&mut self, sound: bool, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.moves[sound as usize] += 1;
        *(if sound { &mut self.volume } else { &mut self.bright }) = Some(v);
        self.todo |= P_POP;
        // A screen takes a while to change, so only the latest value is sent.
        let (want, monitor) = (self.wanted.clone(), self.pop.as_ref().and_then(|p| self.screens.get(p.on)).map_or(0, |s| s.mon.id));
        want.lock().unwrap()[sound as usize] = Some(v);
        self.job(move |_| {
            let v = want.lock().unwrap()[sound as usize].take();
            match v {
                Some(v) if sound => status::set_volume(v),
                Some(v) => status::set_brightness(monitor, v),
                None => {}
            }
        });
    }

    // ---- Keys

    fn hotkey(&mut self, d: Do) {
        match d {
            Do::Spotlight => self.act(Act::Spotlight),
            Do::Overview => self.act(Act::Overview),
            Do::Switch(by) => self.switch(by),
            Do::Commit => self.commit(),
            Do::Cancel => self.close(false),
            Do::Sibling => {
                let own = self.windows_of(&self.front_app.0);
                // The one that has waited longest, so that pressing it again goes through all of them.
                if let Some(w) = own.iter().rev().find(|w| !w.min && w.hwnd != self.front) {
                    wins::focus(w.hwnd);
                }
            }
            Do::Menu(k) => self.menu_key(k),
            Do::Snap => {
                if let Some(l) = &self.live {
                    l.show_us(Duration::from_secs(3));
                }
            }
        }
    }
    fn menu_key(&mut self, k: Key) {
        let Some(p) = &mut self.pop else { return };
        match (&mut p.kind, k) {
            (_, Key::Esc) => {
                if matches!(p.kind, Kind::Overview(_)) {
                    self.leave_overview(None);
                } else {
                    self.close(true);
                }
            }
            (Kind::Confirm(what), Key::Enter) => {
                let what = *what;
                self.act(Act::Power(what));
            }
            (Kind::Menu { rows, pick, taken: None, .. }, Key::Up | Key::Down) => {
                let n = rows.len();
                let step = if k == Key::Down { 1 } else { n - 1 };
                let mut at = pick.unwrap_or(if k == Key::Down { n - 1 } else { 0 });
                for _ in 0..n {
                    at = (at + step) % n;
                    if rows[at].live {
                        break;
                    }
                }
                *pick = Some(at).filter(|a| rows[*a].live);
                self.todo |= P_POP;
            }
            (Kind::Menu { pick: Some(n), .. }, Key::Enter) => {
                let n = *n;
                self.act(Act::Pick(n));
            }
            (Kind::Menu { which, bar: true, taken: None, .. }, Key::Left | Key::Right) => {
                let titles: Vec<Which> = std::iter::once(Which::Logo).chain(menus::titles(&self.front_app.0, &self.front_app.1).into_iter().map(|t| t.0)).collect();
                let (n, on) = (titles.len(), p.on);
                let at = titles.iter().position(|t| t == which).unwrap_or(0);
                let to = &titles[(at + if k == Key::Right { 1 } else { n - 1 }) % n];
                let spot = self.screens[on].bar_spots.iter().find(|s| s.act == Act::Menu(to.clone())).cloned();
                if let Some(s) = spot {
                    self.open_menu(to.clone(), on, s.r);
                    self.menu_key(Key::Down);
                }
            }
            _ => {}
        }
    }

    // ---- Doing things

    fn bounce(&mut self, id: &str) {
        if self.windows_of(id).is_empty() && !self.hopping.iter().any(|h| h.0 == id) {
            self.hopping.push((id.into(), Instant::now() + Duration::from_secs(9)));
            self.hide_label();
            self.timer(HOP);
        }
    }
    /// The processes that End task stops. None if another app lives in one of them, as web apps do in their browser.
    pub fn tasks(&self, id: &str) -> Vec<u32> {
        // Until their names are known, all Store apps count as one.
        if id.ends_with(r"\applicationframehost.exe") {
            return vec![];
        }
        let (own, rest): (Vec<&Win>, Vec<&Win>) = self.wins.iter().partition(|w| self.app_of(w).0 == id);
        let mine: Vec<u32> = own.iter().flat_map(|w| wins::tasks(w.hwnd)).collect();
        if rest.iter().any(|w| wins::tasks(w.hwnd).iter().any(|p| mine.contains(p))) {
            return vec![];
        }
        mine
    }
    pub fn raise(&mut self, id: &str) -> bool {
        let own = self.windows_of(id);
        let Some(first) = own.iter().find(|w| !w.min).or(own.first()) else { return false };
        let top = first.hwnd;
        // All windows of the app come forward, in the order they lie in.
        own.iter().rev().filter(|w| !w.min && w.hwnd != top).for_each(|w| wins::lift(w.hwnd));
        wins::focus(top);
        true
    }
    pub fn act(&mut self, a: Act) {
        match a {
            Act::Nothing => {}
            Act::Pick(n) => match self.pop.as_mut().map(|p| &mut p.kind) {
                Some(Kind::Menu { rows, pick, taken, .. }) => {
                    // The line blinks before it does its thing.
                    if taken.is_none() && rows.get(n).is_some_and(|r| r.live && !r.is_line()) {
                        (*pick, *taken) = (None, Some(n));
                        self.todo |= P_POP;
                        win::timer(self.main, BLINK, 70);
                    }
                }
                _ => self.pick(n),
            },
            Act::Cancel => self.close(true),
            Act::Menu(_) | Act::Extra(_) => {}
            Act::Spotlight | Act::Launchpad | Act::Control | Act::Notes | Act::Overview | Act::About | Act::Ask(_) => {
                let same = self.pop.as_ref().and_then(|p| p.act()).as_ref() == Some(&a);
                if same && a == Act::Overview {
                    return self.leave_overview(None);
                }
                self.close(same);
                if same {
                    return;
                }
                self.close_peek();
                if self.leaving.is_empty() {
                    self.open(a);
                } else {
                    // Its glass goes at once, but its icons only when this thread is idle. So draw nothing before.
                    self.leaving.clear();
                    self.next = Some(a);
                    win::timer(self.main, NEXT, 10);
                }
            }
            Act::Open(what) => {
                self.close(false);
                if what.starts_with("shell:") {
                    util::open("explorer.exe", &what);
                } else {
                    util::open(&what, "");
                }
            }
            Act::Reveal(id) => {
                let exe = id.strip_prefix("exe:").map(str::to_string).or_else(|| self.apps.iter().find(|a| a.id == id).map(|a| a.exe.clone())).filter(|e| !e.is_empty());
                match exe {
                    Some(e) => util::open("explorer.exe", &format!("/select,\"{e}\"")),
                    None => util::open("explorer.exe", "shell:AppsFolder"),
                }
            }
            Act::Launch(id) => {
                self.close(false);
                if id == FINDER {
                    util::open("explorer.exe", "");
                } else {
                    apps::launch(&id);
                    self.bounce(&id);
                }
            }
            Act::Dock(id) => match id.as_str() {
                LAUNCHPAD => self.act(Act::Launchpad),
                DOWNLOADS => util::open("explorer.exe", "shell:Downloads"),
                TRASH => util::open("explorer.exe", "shell:RecycleBinFolder"),
                _ => {
                    self.close(false);
                    // A Mac does nothing here, but another click puts the app away again.
                    if self.windows_of(&id).iter().any(|w| w.hwnd == self.front && !w.min) {
                        self.act(Act::Hide(id));
                    } else if !self.raise(&id) {
                        self.act(Act::Launch(id));
                    }
                }
            },
            Act::Focus(h) => wins::focus(h),
            Act::Close(h) => wins::close(h),
            Act::Minimize(h) => wins::minimize(h),
            Act::Zoom(h) => wins::zoom(h),
            Act::Place(h, p) => wins::place(h, p),
            Act::Hide(id) => self.windows_of(&id).iter().for_each(|w| wins::minimize(w.hwnd)),
            Act::HideOthers(id) => self.wins.iter().filter(|w| !w.min && self.app_of(w).0 != id).for_each(|w| wins::minimize(w.hwnd)),
            Act::ShowAll => self.wins.iter().rev().filter(|w| w.min).for_each(|w| wins::restore(w.hwnd, SW_SHOWNOACTIVATE)),
            Act::End(id) => self.tasks(&id).into_iter().for_each(wins::end),
            Act::QuitApp(id) => self.windows_of(&id).iter().for_each(|w| wins::close(w.hwnd)),
            Act::Press(k) => util::press(k),
            Act::Pin(id, on) => {
                self.cfg.pins.retain(|p| *p != id);
                if on {
                    self.cfg.pins.push(id);
                }
                self.save();
                self.todo |= P_DOCK;
            }
            Act::Set(s) => {
                match s {
                    Setting::Magnify => self.cfg.magnify = !self.cfg.magnify,
                    Setting::Autohide => self.cfg.autohide = !self.cfg.autohide,
                    Setting::Bigger => self.cfg.dock_size = (self.cfg.dock_size + 8.0).min(96.0),
                    Setting::Smaller => self.cfg.dock_size = (self.cfg.dock_size - 8.0).max(32.0),
                    Setting::Login => return install::set_at_login(!install::at_login()),
                }
                self.save();
                let _ = self.make_docks();
                self.reserve();
            }
            Act::Lock => unsafe {
                let _ = LockWorkStation();
            },
            Act::Sleep => status::sleep(),
            Act::Power(p) => {
                self.close(true);
                let how: &[&str] = match p {
                    Power::Restart => &["/r", "/t", "0"],
                    Power::ShutDown => &["/s", "/t", "0"],
                    Power::LogOut => &["/l"],
                };
                util::run("shutdown.exe", how);
            }
            Act::EmptyTrash => apps::empty_trash(),
            // Sliders are set while they are dragged.
            Act::Volume | Act::Brightness | Act::Glass => {}
            Act::Wifi | Act::Bluetooth => {
                let wifi = a == Act::Wifi;
                let on = if wifi { &mut self.radios.0 } else { &mut self.radios.1 };
                let Some(v) = on else { return util::open(if wifi { "ms-settings:network" } else { "ms-settings:bluetooth" }, "") };
                *v = !*v;
                let v = *v;
                self.todo |= P_POP;
                self.job(move |t| {
                    status::set_radio(wifi, v);
                    let r = status::radios();
                    t.send(Msg::Radios(r.0, r.1));
                });
            }
            Act::Dark => {
                let light = self.th.dark as u32;
                reg_set_u32(PERSONAL, "AppsUseLightTheme", light);
                reg_set_u32(PERSONAL, "SystemUsesLightTheme", light);
                // A message with text in it has to be waited for, and programs may take their time.
                self.job(|_| unsafe {
                    SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None);
                });
            }
            Act::Media(m) => self.job(move |t| {
                status::media(m);
                std::thread::sleep(Duration::from_millis(250));
                t.send(Msg::Playing(status::playing()));
            }),
            Act::Dismiss(id) => {
                let (gone, kept): (Vec<_>, _) = std::mem::take(&mut self.notes).into_iter().partition(|n| id.is_none_or(|id| n.id == id));
                self.notes = kept;
                self.job(move |_| notes::dismiss(&gone));
                self.fit_notes();
            }
            Act::Quit => unsafe {
                let _ = PostMessageW(Some(hwnd(self.main)), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
        }
    }

    /// Everything a panel that is about to open needs to know.
    pub fn fetch(&mut self, a: &Act) {
        match a {
            Act::Control => {
                let m = self.pop.as_ref().and_then(|p| self.screens.get(p.on)).map_or(0, |s| s.mon.id);
                self.ask_volume();
                self.job(|t| t.send(Msg::Playing(status::playing())));
                self.job(|t| {
                    let r = status::radios();
                    t.send(Msg::Radios(r.0, r.1));
                });
                let n = self.moves[0];
                self.job(move |t| {
                    let (v, own) = status::brightness(m);
                    t.send(Msg::Bright(v, own.then_some(m), n));
                });
            }
            Act::Notes => self.job(|t| t.send(Msg::Notes(notes::read()))),
            Act::Spotlight if self.files_at.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) => {
                self.files_at = Some(Instant::now());
                self.job(|t| t.send(Msg::Files(apps::files())));
            }
            _ => {}
        }
    }
    /// The screen the pointer is on.
    pub fn here(&self) -> usize {
        let (x, y) = win::pointer();
        self.screens.iter().position(|s| x >= s.mon.r.left && x < s.mon.r.right && y >= s.mon.r.top && y < s.mon.r.bottom).unwrap_or(0)
    }
    pub fn close(&mut self, back: bool) {
        if self.next.take().is_some() {
            self.todo |= P_CUT;
        }
        let Some(p) = self.pop.take() else { return };
        keys::MENU.store(false, Relaxed);
        let time = p.kind.farewell();
        for q in &p.panels {
            let _ = q.glass.pop_out(time);
        }
        p.kind.fade_out();
        let _ = self.screens[p.on].covered(false);
        // Give the keyboard back to where it was.
        if back && p.typed && self.front != 0 {
            wins::focus(self.front);
        }
        self.leaving.push((p, Instant::now() + time + Duration::from_millis(40)));
        win::timer(self.main, SWEEP, time.as_millis() as u32 + 60);
        self.todo |= P_BAR | P_CUT;
        if self.cfg.autohide {
            let on = self.mouse.map(|m| m.0);
            for (_, d) in self.docks.iter_mut().enumerate().filter(|d| Some(d.0) != on) {
                let _ = d.hide(true, false);
            }
        }
    }
    pub fn opened(&mut self, p: Pop) {
        self.hide_label();
        self.close_peek();
        // Two panels are never seen at once.
        self.leaving.clear();
        for d in &mut self.docks {
            let _ = d.pointer(None);
        }
        let s = &mut self.screens[p.on];
        s.show(true);
        if p.typed {
            unsafe {
                util::press(&[util::NOTHING]);
                let _ = SetForegroundWindow(hwnd(s.input));
            }
        } else {
            keys::MENU.store(true, Relaxed);
        }
        self.pop = Some(p);
        self.todo |= P_BAR | P_POP | P_CUT;
    }
    pub fn main(&self) -> isize {
        self.main
    }
    pub fn end(mut self) {
        if !self.trial {
            for s in &self.screens {
                taskbar::reserve(s.input, true, RECT::default());
                taskbar::reserve(s.view, false, RECT::default());
            }
            tray::stop();
        }
        for s in &mut self.screens {
            s.show(false);
        }
        if !self.trial {
            taskbar::give_back(Duration::from_secs(3));
        }
    }
    pub fn field(&mut self) -> Option<&mut Field> {
        match self.pop.as_mut().map(|p| &mut p.kind) {
            Some(Kind::Spotlight { field, .. }) => Some(field),
            Some(Kind::Launchpad(l)) => Some(&mut l.field),
            _ => None,
        }
    }
    pub fn hit(&self, n: usize) -> Option<&Hit> {
        match self.pop.as_ref().map(|p| &p.kind) {
            Some(Kind::Spotlight { hits, .. }) => hits.get(n),
            _ => None,
        }
    }
}
