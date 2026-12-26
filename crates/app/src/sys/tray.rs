//! Menu bar extras: the icons programs put into the notification area. Programs look for the first
//! window of the taskbar's class, so ours has that class and stands in front. Whatever arrives is
//! read and passed on unchanged, and Explorer can take over at any time.
use super::taskbar::{bars, HOST};
use super::util::{hwnd, icon_pixels, spawn};
use super::wins::pid;
use rusty_core::tray::{apply, Change, Icon};
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Pixels of an icon along each side.
pub const SIZE: usize = 32;

#[derive(Clone)]
pub struct Extra {
    pub icon: Icon,
    pub px: Vec<u8>,
}

struct Host {
    icons: Vec<Icon>,
    px: Vec<(u32, u32, [u8; 16], Vec<u8>)>,
    tell: Box<dyn Fn(Vec<Extra>)>,
}
thread_local!(static STATE: RefCell<Option<Host>> = const { RefCell::new(None) });

pub fn start(tell: impl Fn(Vec<Extra>) + Send + 'static) {
    spawn("tray", move || unsafe {
        STATE.set(Some(Host { icons: vec![], px: vec![], tell: Box::new(tell) }));
        let me: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = w!("Shell_TrayWnd");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(each), hInstance: me, lpszClassName: class, ..Default::default() });
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(me), None) else { return };
        HOST.store(h.0 as isize, SeqCst);
        // Programs take this for a new taskbar and send their icons again.
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}
/// Step aside before the end, so that icons that come now go to Explorer.
pub fn stop() {
    let h = HOST.swap(0, SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn each(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                let mut told = 0;
                if let Some(b) = bars().first() {
                    SendMessageTimeoutW(hwnd(*b), m, w, l, SMTO_ABORTIFHUNG | SMTO_BLOCK, 1000, Some(&mut told));
                }
                if c.dwData == 1 && !c.lpData.is_null() {
                    let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                    if take(bytes) {
                        // Explorer refuses an icon it has already, but we did not have it.
                        return LRESULT(1);
                    }
                }
                LRESULT(told as isize)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

fn take(bytes: &[u8]) -> bool {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s else { return false };
        // Programs that crash do not clean up after themselves.
        s.icons.retain(|i| unsafe { IsWindow(Some(hwnd(i.window as i32 as isize))) }.as_bool());
        let change = apply(&mut s.icons, bytes);
        s.px.retain(|p| s.icons.iter().any(|i| (p.0, p.1, p.2) == (i.window, i.id, i.guid)));
        if change == Change::Nothing {
            return false;
        }
        if let Change::Picture(at) = change {
            if let Some(i) = s.icons.get(at) {
                let same = |p: &(u32, u32, [u8; 16], Vec<u8>)| (p.0, p.1, p.2) == (i.window, i.id, i.guid);
                s.px.retain(|p| !same(p));
                // Handles of icons are the same number in every process.
                if let Some(px) = icon_pixels(HICON(i.icon as usize as _), SIZE as i32) {
                    s.px.push((i.window, i.id, i.guid, px));
                }
            }
        }
        let extras = s.icons.iter().filter(|i| !i.hidden).filter_map(|i| {
            let px = s.px.iter().find(|p| (p.0, p.1, p.2) == (i.window, i.id, i.guid))?.3.clone();
            Some(Extra { icon: i.clone(), px })
        });
        (s.tell)(extras.collect());
        true
    })
}

/// Tell the program that its icon was clicked, the way Explorer does.
pub fn click(i: &Icon, right: bool, x: i32, y: i32) {
    thread_local!(static LAST: Cell<Option<(u32, u32, Instant)>> = const { Cell::new(None) });
    let h = i.window as i32 as isize;
    unsafe {
        let soon = Duration::from_millis(GetDoubleClickTime() as u64);
        let twice = LAST.take().is_some_and(|l| !right && (l.0, l.1) == (i.window, i.id) && l.2.elapsed() < soon);
        if !right && !twice {
            LAST.set(Some((i.window, i.id, Instant::now())));
        }
        let down = if twice { WM_LBUTTONDBLCLK } else { WM_LBUTTONDOWN };
        // It is about to open a menu or a window of its own.
        let _ = AllowSetForegroundWindow(pid(h));
        let send = |event: u32| {
            let (w, l) = if i.version >= 4 { (((y as u32 & 0xffff) << 16 | (x as u32 & 0xffff)) as usize, (i.id << 16 | event & 0xffff) as isize) } else { (i.id as usize, event as isize) };
            let _ = PostMessageW(Some(hwnd(h)), i.callback, WPARAM(w), LPARAM(l));
        };
        const SELECT: u32 = WM_USER;
        let events: &[u32] = match (right, i.version >= 3) {
            (false, false) => &[down, WM_LBUTTONUP],
            (false, true) => &[down, WM_LBUTTONUP, SELECT],
            (true, false) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
            (true, true) => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        };
        events.iter().for_each(|e| send(*e));
    }
}
