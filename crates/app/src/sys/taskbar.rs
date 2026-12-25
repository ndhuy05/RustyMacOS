//! Putting the Windows taskbar away, and always being able to bring it back.
//!
//! How it was is written down before anything is hidden. While that note exists there is something
//! to put back: when we end, by the guard process, or at the next start.
use super::util::{data_dir, hwnd, save};
use super::wins::{pid, process};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn note() -> PathBuf {
    data_dir().join("taskbar.txt")
}
pub fn hidden() -> bool {
    note().exists()
}

/// Our own window that takes in the notification icons. It has the same class as the taskbar, so
/// that programs find it first.
pub static HOST: AtomicIsize = AtomicIsize::new(0);

/// Explorer's bars, the main one first.
pub fn bars() -> Vec<isize> {
    let mut out = vec![];
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(h) = unsafe { FindWindowExW(None, last, class, None) } {
            let id = h.0 as isize;
            if id != HOST.load(SeqCst) && process(pid(id)).0.ends_with(r"\explorer.exe") {
                out.push(id);
            }
            last = Some(h);
        }
    }
    out
}

/// Explorer may take its time to answer, so one thread does all the asking and nobody waits for it.
fn ask(what: impl FnOnce() + Send + 'static) {
    static LINE: OnceLock<Sender<Box<dyn FnOnce() + Send>>> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
        super::util::spawn("explorer", move || rx.into_iter().for_each(|f| f()));
        tx
    });
    let _ = line.send(Box::new(what));
}

/// `SHAppBarMessage` goes to the first window of the taskbar's class. Ours is in front, so step
/// back for that moment.
fn appbar(what: u32, d: &mut APPBARDATA) -> usize {
    let host = HOST.load(SeqCst);
    let order = |to| unsafe {
        if host != 0 {
            let _ = SetWindowPos(hwnd(host), Some(to), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    };
    order(HWND_BOTTOM);
    let r = unsafe { SHAppBarMessage(what, d) };
    order(HWND_TOPMOST);
    r
}
fn data(h: isize) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd(h), ..Default::default() }
}
fn set_state(state: u32) {
    if let Some(h) = bars().first() {
        let mut d = data(*h);
        d.lParam = LPARAM(state as isize);
        appbar(ABM_SETSTATE, &mut d);
    }
}
fn show(how: SHOW_WINDOW_CMD) {
    for h in bars() {
        unsafe {
            if IsWindowVisible(hwnd(h)).as_bool() != (how != SW_HIDE) {
                let _ = ShowWindowAsync(hwnd(h), how);
            }
        }
    }
}

/// Set while it is being given back, so that nothing hides it again.
static ENDING: AtomicBool = AtomicBool::new(false);

pub fn hide() {
    ask(|| {
        if ENDING.load(SeqCst) {
            return;
        }
        if !hidden() {
            let state = appbar(ABM_GETSTATE, &mut data(0)) as u32;
            // Without a note there would be no way back.
            if save(&note(), &state.to_string()).is_err() {
                return;
            }
        }
        set_state(ABS_AUTOHIDE);
        show(SW_HIDE);
    });
}
/// Explorer shows its bar again now and then. Cheap enough to call every second.
pub fn keep_hidden() {
    if !ENDING.load(SeqCst) && hidden() {
        show(SW_HIDE);
    }
}
/// Give it back, from any process and at any time. `false` when Explorer is not there to take it.
pub fn restore() -> bool {
    ENDING.store(true, SeqCst);
    let Ok(t) = std::fs::read_to_string(note()) else { return true };
    if bars().is_empty() {
        return false;
    }
    show(SW_SHOWNA);
    set_state(t.trim().parse().unwrap_or(ABS_ALWAYSONTOP));
    show(SW_SHOWNA);
    let _ = std::fs::remove_file(note());
    true
}
/// Give it back on the way out. What is not done after `time` the guard will do.
pub fn give_back(time: Duration) {
    let (tx, rx) = channel();
    ask(move || {
        restore();
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(time);
}

/// Keep maximised windows off a strip of the screen. An empty strip gives the room back.
pub fn reserve(h: isize, top: bool, strip: RECT) {
    ask(move || {
        let mut d = data(h);
        appbar(ABM_REMOVE, &mut d);
        if strip.bottom > strip.top {
            d.uCallbackMessage = WM_NULL;
            appbar(ABM_NEW, &mut d);
            d.uEdge = if top { ABE_TOP } else { ABE_BOTTOM };
            d.rc = strip;
            appbar(ABM_SETPOS, &mut d);
        }
    });
}
