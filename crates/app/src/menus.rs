//! What the menus say.
use crate::act::{Act, Power, Setting, Which};
use crate::shell::{Shell, FINDER};
use crate::sys::util::APP;
use crate::sys::wins::Place;
use crate::sys::{install, status, util};

#[derive(Clone, Debug)]
pub struct Row {
    pub label: String,
    pub key: &'static str,
    pub act: Act,
    pub live: bool,
    pub check: bool,
    pub icon: Option<char>,
}
impl Row {
    fn new(label: impl Into<String>, key: &'static str, act: Act) -> Row {
        Row { label: label.into(), key, act, live: true, check: false, icon: None }
    }
    fn icon(self, g: char) -> Row {
        Row { icon: Some(g), ..self }
    }
    fn line() -> Row {
        Row { live: false, ..Row::new("", "", Act::Nothing) }
    }
    fn when(self, live: bool) -> Row {
        Row { live, ..self }
    }
    fn check(self, check: bool) -> Row {
        Row { check, ..self }
    }
    pub fn is_line(&self) -> bool {
        self.label.is_empty()
    }
}

fn r(label: impl Into<String>, key: &'static str, act: Act) -> Row {
    Row::new(label, key, act)
}

const CTRL: u16 = 0x11;
const SHIFT: u16 = 0x10;
macro_rules! ctrl {
    ($k:expr) => {
        Act::Press(&[CTRL, $k as u16])
    };
    (shift $k:expr) => {
        Act::Press(&[CTRL, SHIFT, $k as u16])
    };
}
const LEFT: Place = Place::Part(0.0, 0.0, 0.5, 1.0);
const RIGHT: Place = Place::Part(0.5, 0.0, 0.5, 1.0);
const TOP: Place = Place::Part(0.0, 0.0, 1.0, 0.5);
const BOTTOM: Place = Place::Part(0.0, 0.5, 1.0, 0.5);

/// Programs in which Ctrl and a letter mean something else than elsewhere.
fn terminal(id: &str) -> bool {
    let id = id.to_lowercase();
    ["terminal", "cmd.exe", "powershell", "pwsh", "conhost", "mintty", "alacritty", "wezterm", "putty"].iter().any(|t| id.contains(t))
}

/// Titles between the logo and the right side, for the program in front.
pub fn titles(id: &str, name: &str) -> Vec<(Which, String)> {
    let mut t = vec![(Which::App, name.to_string()), (Which::File, "File".into()), (Which::Edit, "Edit".into()), (Which::View, "View".into())];
    if id == FINDER {
        t.push((Which::Go, "Go".into()));
    }
    t.extend([(Which::Window, "Window".into()), (Which::Help, "Help".into())]);
    t
}

impl Shell {
    pub fn rows(&self, which: &Which) -> Vec<Row> {
        let (id, name) = self.front_app.clone();
        let h = self.front;
        let own = self.wins.iter().filter(|w| self.app_of(w).0 == id).collect::<Vec<_>>();
        let some = own.iter().any(|w| w.hwnd == h);
        let (term, files) = (terminal(&id), id == FINDER);
        let page = |p: &str| Act::Open(format!("ms-settings:{p}"));
        match which {
            Which::Logo => vec![
                r("About this PC", "", Act::About).icon('\u{E7F8}'),
                Row::line(),
                r("Settings", "", page("")).icon('\u{E713}'),
                r("Microsoft Store", "", Act::Open("ms-windows-store:".into())).icon('\u{E719}'),
                Row::line(),
                r("Magnify Dock icons", "", Act::Set(Setting::Magnify)).check(self.cfg.magnify),
                r("Automatically hide the Dock", "", Act::Set(Setting::Autohide)).check(self.cfg.autohide),
                r("Larger Dock", "", Act::Set(Setting::Bigger)).when(self.cfg.dock_size < 96.0),
                r("Smaller Dock", "", Act::Set(Setting::Smaller)).when(self.cfg.dock_size > 32.0),
                r("Start with Windows", "", Act::Set(Setting::Login)).check(install::at_login()),
                Row::line(),
                r("Task Manager", "", Act::Open("taskmgr.exe".into())),
                Row::line(),
                r("Sleep", "", Act::Sleep).when(status::can_sleep()),
                r("Restart", "", Act::Ask(Power::Restart)),
                r("Shut down", "", Act::Ask(Power::ShutDown)),
                Row::line(),
                r("Lock", "", Act::Lock),
                r(format!("Sign out {}", util::env("USERNAME").display()), "", Act::Ask(Power::LogOut)),
                Row::line(),
                r(format!("Exit {APP}"), "", Act::Quit),
            ],
            Which::App => vec![
                r("Open file location", "", Act::Reveal(id.clone())).when(!files),
                Row::line(),
                r("Minimize", "", Act::Hide(id.clone())).when(!own.is_empty()),
                r("Minimize other apps", "", Act::HideOthers(id.clone())),
                r("Restore all windows", "", Act::ShowAll),
                Row::line(),
                r(close_all(own.len()), "", Act::QuitApp(id.clone())).when(!own.is_empty()),
            ],
            Which::File => {
                let mut v = vec![r("New window", "", Act::Launch(id.clone()))];
                if files {
                    v.push(r("New folder", "Ctrl+Shift+N", ctrl!(shift 'N')).when(some));
                }
                if !term {
                    v.push(r("New", "Ctrl+N", ctrl!('N')).when(some && !files));
                    v.push(r("Open…", "Ctrl+O", ctrl!('O')).when(some && !files));
                }
                v.push(Row::line());
                v.push(r("Close window", "", Act::Close(h)).when(some));
                if !term && !files {
                    v.push(r("Save", "Ctrl+S", ctrl!('S')).when(some));
                    v.push(Row::line());
                    v.push(r("Print…", "Ctrl+P", ctrl!('P')).when(some));
                }
                v
            }
            // In a terminal Ctrl+C would stop what is running.
            Which::Edit if term => vec![
                r("Copy", "Ctrl+Shift+C", ctrl!(shift 'C')).when(some),
                r("Paste", "Ctrl+Shift+V", ctrl!(shift 'V')).when(some),
                r("Select all", "Ctrl+Shift+A", ctrl!(shift 'A')).when(some),
                Row::line(),
                r("Find…", "Ctrl+Shift+F", ctrl!(shift 'F')).when(some),
            ],
            Which::Edit => vec![
                r("Undo", "Ctrl+Z", ctrl!('Z')).when(some),
                r("Redo", "Ctrl+Y", ctrl!('Y')).when(some),
                Row::line(),
                r("Cut", "Ctrl+X", ctrl!('X')).when(some),
                r("Copy", "Ctrl+C", ctrl!('C')).when(some),
                r("Paste", "Ctrl+V", ctrl!('V')).when(some),
                r("Select all", "Ctrl+A", ctrl!('A')).when(some),
                Row::line(),
                r("Find…", "Ctrl+F", ctrl!('F')).when(some),
            ],
            Which::View => vec![
                r("Actual size", "Ctrl+0", ctrl!('0')).when(some),
                r("Zoom in", "Ctrl++", ctrl!(0xBBu8)).when(some),
                r("Zoom out", "Ctrl+−", ctrl!(0xBDu8)).when(some),
                Row::line(),
                r("Full screen", "F11", Act::Press(&[0x7A])).when(some),
            ],
            Which::Go => {
                let go = |n: &str, p: &str| r(n, "", Act::Open(p.into()));
                vec![
                    go("Home", "shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}"),
                    go("Documents", "shell:Personal"),
                    go("Desktop", "shell:Desktop"),
                    go("Downloads", "shell:Downloads"),
                    go("Pictures", "shell:My Pictures"),
                    go("Your folder", "shell:Profile"),
                    go("This PC", "shell:MyComputerFolder"),
                    go("Network", "shell:NetworkPlacesFolder"),
                    Row::line(),
                    r("All apps", "", Act::Launchpad),
                ]
            }
            Which::Window => {
                let to = |n: &str, p| r(n, "", Act::Place(h, p)).when(some);
                let mut v = vec![
                    r("Minimize", "", Act::Minimize(h)).when(some),
                    r("Maximize or restore", "", Act::Zoom(h)).when(some),
                    to("Center", Place::Center),
                    Row::line(),
                    to("Snap left", LEFT),
                    to("Snap right", RIGHT),
                    to("Snap top", TOP),
                    to("Snap bottom", BOTTOM),
                    Row::line(),
                    r("Task view", "", Act::Overview),
                ];
                if !own.is_empty() {
                    v.push(Row::line());
                    v.extend(own.iter().take(12).map(|w| r(short(&w.title), "", Act::Focus(w.hwnd)).check(w.hwnd == h)));
                }
                v
            }
            Which::Help => vec![r(format!("{name} help"), "F1", Act::Press(&[0x70])).when(some), Row::line(), r("Get help", "", Act::Open("ms-contact-support:".into()))],
            Which::Battery => {
                let (state, source) = self.battery.map_or(("No battery".into(), ""), |b| {
                    (
                        format!("Battery: {}%", b.percent),
                        if b.charging {
                            "Plugged in, charging"
                        } else if b.plugged {
                            "Plugged in"
                        } else {
                            "On battery"
                        },
                    )
                });
                vec![r(state, "", Act::Nothing).when(false), r(source, "", Act::Nothing).when(false), Row::line(), r("Power & battery settings", "", page("powersleep"))]
            }
            Which::Wifi => vec![
                r(self.net.as_ref().map_or("Not connected".to_string(), |n| n.name.clone()), "", Act::Nothing).when(false).check(self.net.is_some()),
                Row::line(),
                r("Available networks", "", Act::Open("ms-availablenetworks:".into())),
                r("Network & internet settings", "", page("network")),
            ],
            Which::Dock(id) => self.dock_rows(id),
        }
    }

    fn dock_rows(&self, id: &str) -> Vec<Row> {
        match id {
            crate::shell::LAUNCHPAD => return vec![r("Open", "", Act::Launchpad)],
            crate::shell::DOWNLOADS => return vec![r("Open", "", Act::Dock(id.into()))],
            crate::shell::TRASH => return vec![r("Open", "", Act::Dock(id.into())), Row::line(), r("Empty Recycle Bin", "", Act::EmptyTrash).when(self.trash_full).icon('\u{E74D}')],
            _ => {}
        }
        let own: Vec<_> = self.wins.iter().filter(|w| self.app_of(w).0 == id).collect();
        let mut v: Vec<Row> = own.iter().take(12).map(|w| r(short(&w.title), "", Act::Focus(w.hwnd)).check(w.hwnd == self.front)).collect();
        if !v.is_empty() {
            v.push(Row::line());
        }
        v.push(r("New window", "", Act::Launch(id.into())));
        if id != FINDER {
            v.push(Row::line());
            let kept = self.cfg.pins.iter().any(|p| p == id);
            v.push(r(if kept { "Unpin from Dock" } else { "Pin to Dock" }, "", Act::Pin(id.into(), !kept)));
            v.push(r("Open file location", "", Act::Reveal(id.into())));
        }
        if !own.is_empty() {
            v.push(Row::line());
            v.push(r("Minimize", "", Act::Hide(id.into())));
            v.push(r(close_all(own.len()), "", Act::QuitApp(id.into())));
            // Explorer also draws the desktop.
            if id != FINDER {
                v.push(r("End task", "", Act::End(id.into())).when(!self.tasks(id).is_empty()));
            }
        }
        v
    }
}

fn close_all(windows: usize) -> &'static str {
    if windows > 1 {
        "Close all windows"
    } else {
        "Close window"
    }
}

/// Window titles can be endless.
fn short(s: &str) -> String {
    let mut c = s.chars();
    let cut: String = c.by_ref().take(48).collect();
    if c.next().is_some() {
        cut + "…"
    } else {
        cut
    }
}

/// Pages of the Windows settings, for Spotlight.
pub const PAGES: [(&str, &str); 25] = [
    ("Settings", ""),
    ("Display settings", "display"),
    ("Sound settings", "sound"),
    ("Notification settings", "notifications"),
    ("Do not disturb", "notifications"),
    ("Focus", "quiethours"),
    ("Power & battery", "powersleep"),
    ("Storage settings", "storagesense"),
    ("Bluetooth & devices", "bluetooth"),
    ("Printers & scanners", "printers"),
    ("Mouse settings", "mousetouchpad"),
    ("Touchpad settings", "devices-touchpad"),
    ("Typing settings", "typing"),
    ("Wi-Fi settings", "network-wifi"),
    ("VPN settings", "network-vpn"),
    ("Network & internet", "network"),
    ("Background settings", "personalization-background"),
    ("Colors", "colors"),
    ("Lock screen settings", "lockscreen"),
    ("Installed apps", "appsfeatures"),
    ("Default apps", "defaultapps"),
    ("Date & time", "dateandtime"),
    ("Language & region", "regionlanguage"),
    ("Accessibility", "easeofaccess"),
    ("Windows Update", "windowsupdate"),
];
