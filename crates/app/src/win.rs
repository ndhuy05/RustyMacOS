//! Our own windows and the messages they get. A window procedure only writes down what happened;
//! the shell reads that between two messages, so nothing ever changes halfway through a change.
use crate::sys::taskbar;
use crate::sys::util::hwnd;
use crate::sys::wins;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug)]
pub enum Ev {
    /// The window, and the place in it in pixels.
    Move(isize, f32, f32),
    Leave(isize),
    /// The last one tells whether it was the right button.
    Down(isize, f32, f32, bool),
    Up(isize, f32, f32, bool),
    Wheel(f32),
    /// A button went down on a window of another program. Only heard after `clicks`.
    Outside,
    /// A key, and whether Ctrl is held.
    Key(u16, bool),
    Char(char),
    /// The keyboard went to another program.
    Blur,
    /// The pointer is no longer ours, although a button is held.
    Lost,
    Timer(usize),
    /// A thread has sent something.
    Wake,
    Screens,
    Settings,
    /// Explorer has started again.
    Taskbar,
    /// Windows came, went or changed places.
    Windows,
    /// This window is no more. It may have been a mere button.
    Gone(isize),
    Quit,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default();
    static HIGH: RefCell<u16> = const { RefCell::new(0) };
    static AGAIN: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}
pub fn next() -> Option<Ev> {
    EVENTS.with_borrow_mut(|e| e.pop_front())
}
fn push(h: HWND, e: Ev) {
    EVENTS.with_borrow_mut(|q| {
        // Only the last place of the pointer counts.
        if let (Some(Ev::Move(a, ..)), Ev::Move(b, ..)) = (q.back(), &e) {
            if a == b {
                q.pop_back();
            }
        }
        q.push_back(e)
    });
    // Sent messages are handled inside GetMessage, which then goes on waiting.
    unsafe {
        if InSendMessage().as_bool() {
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

pub const MAIN: PCWSTR = w!("RustyMacOS.Main");
const VIEW: PCWSTR = w!("RustyMacOS.View");
const INPUT: PCWSTR = w!("RustyMacOS.Input");
pub const WM_WAKE: u32 = WM_APP + 1;

fn make(class: PCWSTR, ex: WINDOW_EX_STYLE, r: RECT) -> Result<isize> {
    unsafe {
        let me: HINSTANCE = GetModuleHandleW(None)?.into();
        // Registering it a second time fails, and that is fine.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(each), hInstance: me, lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        let h = CreateWindowExW(ex | WS_EX_TOOLWINDOW, class, w!("RustyMacOS"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(me), None)?;
        Ok(h.0 as isize)
    }
}
/// Never seen, but hears what Windows tells everybody.
pub fn main_window() -> Result<isize> {
    make(MAIN, WINDOW_EX_STYLE(0), RECT::default())
}
/// Two windows for each screen. One shows everything and lets every click through; the other cannot be
/// seen and is cut to the places that can be clicked.
pub fn pair(r: RECT) -> Result<(isize, isize)> {
    let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    Ok((make(VIEW, base | WS_EX_LAYERED | WS_EX_TRANSPARENT, r)?, make(INPUT, base, r)?))
}
pub fn destroy(h: isize) {
    unsafe {
        let _ = DestroyWindow(hwnd(h));
    }
}
pub fn show(h: isize, on: bool) {
    unsafe {
        let _ = ShowWindow(hwnd(h), if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
/// Which parts of an input window take clicks.
pub fn cut(h: isize, parts: &[RECT]) {
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for p in parts {
            let one = CreateRectRgnIndirect(p);
            CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
            let _ = DeleteObject(one.into());
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd(h), Some(all), false);
    }
}
/// Hear of clicks on other programs too, which still get them.
// shortcut: a touch screen tells of no clicks here, listen for its touches as well once one is in use.
pub fn clicks(h: isize, on: bool) {
    let (flags, to) = if on { (RIDEV_INPUTSINK, hwnd(h)) } else { (RIDEV_REMOVE, HWND::default()) };
    let mouse = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: to };
    let _ = unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) };
}
fn clicked_outside(l: LPARAM) -> bool {
    let (mut r, mut n) = (RAWINPUT::default(), size_of::<RAWINPUT>() as u32);
    unsafe {
        let got = GetRawInputData(HRAWINPUT(l.0 as _), RID_INPUT, Some(&mut r as *mut _ as _), &mut n, size_of::<RAWINPUTHEADER>() as u32);
        let down = RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN;
        if got == u32::MAX || r.header.dwType != RIM_TYPEMOUSE.0 || r.data.mouse.Anonymous.Anonymous.usButtonFlags as u32 & down == 0 {
            return false;
        }
        // Where it was then. By now the pointer may be elsewhere.
        let at = GetMessagePos();
        wins::pid(WindowFromPoint(POINT { x: at as i16 as i32, y: (at >> 16) as i16 as i32 }).0 as isize) != std::process::id()
    }
}
pub fn timer(h: isize, id: usize, ms: u32) {
    unsafe {
        if ms == 0 {
            let _ = KillTimer(Some(hwnd(h)), id);
        } else {
            SetTimer(Some(hwnd(h)), id, ms, None);
        }
    }
}
/// Whether a mouse button is down right now.
pub fn pressed() -> bool {
    [VK_LBUTTON, VK_RBUTTON].iter().any(|b| unsafe { GetAsyncKeyState(b.0 as i32) } < 0)
}
pub fn capture(h: Option<isize>) {
    unsafe {
        match h {
            Some(h) => drop(SetCapture(hwnd(h))),
            None => drop(ReleaseCapture()),
        }
    }
}
pub fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn watch_leave(h: HWND) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
    let _ = unsafe { TrackMouseEvent(&mut t) };
}

unsafe extern "system" fn each(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let id = h.0 as isize;
    let at = || ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32);
    let ctrl = || unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
    // AltGr counts as both.
    let alt = || unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };
    match m {
        WM_MOUSEMOVE => {
            watch_leave(h);
            push(h, Ev::Move(id, at().0, at().1));
        }
        WM_MOUSELEAVE => push(h, Ev::Leave(id)),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => push(h, Ev::Down(id, at().0, at().1, matches!(m, WM_RBUTTONDOWN | WM_RBUTTONDBLCLK))),
        WM_LBUTTONUP | WM_RBUTTONUP => push(h, Ev::Up(id, at().0, at().1, m == WM_RBUTTONUP)),
        WM_MOUSEWHEEL => push(h, Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0)),
        WM_INPUT => {
            if clicked_outside(l) {
                push(h, Ev::Outside);
            }
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        // Clicking us does not take the keyboard away from the program in front.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN | WM_SYSKEYDOWN => push(h, Ev::Key(w.0 as u16, ctrl())),
        WM_CHAR => {
            let unit = w.0 as u16;
            match char::decode_utf16([HIGH.take(), unit]).last() {
                _ if (0xd800..0xdc00).contains(&unit) => HIGH.set(unit),
                Some(Ok(c)) if !c.is_control() && !(ctrl() && !alt() && c.is_ascii()) => push(h, Ev::Char(c)),
                _ => {}
            }
        }
        WM_KILLFOCUS => push(h, Ev::Blur),
        WM_TIMER => push(h, Ev::Timer(w.0)),
        WM_WAKE => push(h, Ev::Wake),
        WM_DISPLAYCHANGE | WM_DPICHANGED => push(h, Ev::Screens),
        WM_SETTINGCHANGE => push(h, Ev::Settings),
        WM_CLOSE => push(h, Ev::Quit),
        WM_CAPTURECHANGED => push(h, Ev::Lost),
        // Zero means that somebody has called it off. Otherwise this may be the last we get to do.
        WM_ENDSESSION if w.0 != 0 => {
            taskbar::give_back(Duration::from_secs(3));
            push(h, Ev::Quit);
        }
        _ if m == AGAIN.with(|a| *a) => push(h, Ev::Taskbar),
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(0)
}

/// Report windows that come, go or change places.
pub fn listen() {
    unsafe extern "system" fn heard(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
        if object == 0 && child == 0 && !h.is_invalid() {
            let e = match unsafe { GetAncestor(h, GA_ROOT) } {
                root if root == h => Ev::Windows,
                // By the time we hear of its end, a window may not be there to be asked.
                root if root.is_invalid() => Ev::Gone(h.0 as isize),
                _ => return,
            };
            let new = EVENTS.with_borrow_mut(|q| {
                let new = !matches!((&e, q.back()), (Ev::Windows, Some(Ev::Windows)));
                if new {
                    q.push_back(e);
                }
                new
            });
            // This, too, runs inside GetMessage, which then goes on waiting.
            if new {
                let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
            }
        }
    }
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    for (a, b) in [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ] {
        unsafe { SetWinEventHook(a, b, None, Some(heard), 0, 0, flags) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub id: isize,
    pub r: RECT,
    pub work: RECT,
    pub scale: f32,
    pub main: bool,
}
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn one(h: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut Vec<Monitor>) };
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (96, 96);
        unsafe {
            if GetMonitorInfoW(h, &mut i).as_bool() {
                let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                out.push(Monitor { id: h.0 as isize, r: i.rcMonitor, work: i.rcWork, scale: x as f32 / 96.0, main: i.dwFlags & 1 != 0 });
            }
        }
        TRUE
    }
    let mut out: Vec<Monitor> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|m| !m.main);
    out
}
