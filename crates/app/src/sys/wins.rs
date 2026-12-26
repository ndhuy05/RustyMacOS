//! The windows of other programs.
use super::util::{hwnd, press, text, NOTHING};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// Path of the program, in lower case.
    pub exe: String,
    /// What Windows groups windows by, if the program says so.
    pub aumid: String,
    pub min: bool,
}

const AUMID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

pub fn key_text(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let v = store.GetValue(key).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty())
    }
}

pub fn pid(h: isize) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
    pid
}
/// Path of a program in lower case, and its app id if it came as a package.
pub fn process(pid: u32) -> (String, String) {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Default::default() };
        let (mut buf, mut n) = ([0u16; 1024], 1024u32);
        let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).map(|_| String::from_utf16_lossy(&buf[..n as usize]).to_lowercase());
        let (mut buf, mut n) = ([0u16; 256], 256u32);
        let id = GetApplicationUserModelId(p, &mut n, Some(PWSTR(buf.as_mut_ptr()))).is_ok().then(|| text(&buf));
        let _ = CloseHandle(p);
        (exe.unwrap_or_default(), id.unwrap_or_default())
    }
}
/// Program and app id of a window. Neither changes, so each window is asked once.
pub fn owner(h: isize) -> (String, String) {
    thread_local!(static SEEN: RefCell<HashMap<(isize, u32), (String, String)>> = RefCell::default());
    let pid = pid(h);
    if let Some(o) = SEEN.with_borrow(|s| s.get(&(h, pid)).cloned()) {
        return o;
    }
    let (exe, id) = process(pid);
    let own = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd(h)) }.ok().and_then(|s| key_text(&s, &AUMID));
    let out = (exe, own.unwrap_or(id));
    SEEN.with_borrow_mut(|s| {
        if s.len() > 500 {
            s.clear();
        }
        s.insert((h, pid), out.clone());
    });
    out
}
pub fn title(h: isize) -> String {
    let mut buf = [0u16; 256];
    unsafe { GetWindowTextW(hwnd(h), &mut buf) };
    text(&buf)
}
pub fn class(h: isize) -> String {
    let mut buf = [0u16; 128];
    unsafe { GetClassNameW(hwnd(h), &mut buf) };
    text(&buf)
}
fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut u32 as _, 4) }.is_ok() && c != 0
}
/// Whether it is one a person would call a window.
fn counts(h: HWND) -> bool {
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        IsWindowVisible(h).as_bool()
            && !ex.contains(WS_EX_TOOLWINDOW)
            && (!owned || ex.contains(WS_EX_APPWINDOW))
            && (!ex.contains(WS_EX_NOACTIVATE) || ex.contains(WS_EX_APPWINDOW))
            && !cloaked(h)
            && GetWindowTextLengthW(h) > 0
    }
}
/// All of them, the front one first.
pub fn list() -> Vec<Win> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut Vec<isize>) };
        if counts(h) {
            out.push(h.0 as isize);
        }
        TRUE
    }
    let mut all: Vec<isize> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
    }
    let me = std::process::id();
    all.into_iter()
        .filter(|h| pid(*h) != me && class(*h) != "Progman")
        .map(|h| {
            let (exe, aumid) = owner(h);
            Win { hwnd: h, title: title(h), exe, aumid, min: unsafe { IsIconic(hwnd(h)) }.as_bool() }
        })
        .collect()
}
pub fn front() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}
/// What can be seen of it, without the invisible edges Windows puts around.
pub fn frame(h: isize) -> Rect {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(hwnd(h), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as _, size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(hwnd(h), &mut r);
        }
    }
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
fn work(h: isize) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST), &mut m);
    }
    m.rcWork
}

/// Bring a minimized window back.
pub fn restore(h: isize, how: SHOW_WINDOW_CMD) {
    unsafe {
        // Programs run as administrator, such as Task Manager, refuse the first but take the second.
        if !ShowWindowAsync(hwnd(h), how).as_bool() {
            let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0));
        }
    }
}
pub fn focus(h: isize) {
    if unsafe { IsIconic(hwnd(h)) }.as_bool() {
        restore(h, SW_RESTORE);
    }
    let h = hwnd(h);
    unsafe {
        // Only the program that had the last input may do this.
        press(&[NOTHING]);
        if !SetForegroundWindow(h).as_bool() {
            SwitchToThisWindow(h, true);
        }
    }
}
/// Put a window right below another one without giving it the keyboard.
pub fn lift(h: isize) {
    unsafe {
        let _ = SetWindowPos(hwnd(h), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}
pub fn minimize(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}
fn task(pid: u32) -> Option<Owned<HANDLE>> {
    unsafe { OpenProcess(PROCESS_TERMINATE, false, pid).ok().map(|p| Owned::new(p)) }
}
/// Whether it is run as administrator. Windows keeps what happens there from us.
pub fn above(h: isize) -> bool {
    task(pid(h)).is_none()
}
/// The processes of the Store apps whose own window lies in this one, or loose on the desktop.
fn store_apps(parent: Option<HWND>) -> Vec<u32> {
    let next = |after: Option<HWND>| unsafe { FindWindowExW(parent, after, w!("Windows.UI.Core.CoreWindow"), None) }.ok();
    std::iter::successors(next(None), |h| next(Some(*h))).map(|h| pid(h.0 as isize)).collect()
}
/// The processes behind a window that Windows lets us end.
pub fn tasks(h: isize) -> Vec<u32> {
    let mut pids = vec![pid(h)];
    // The process of this frame belongs to all Store apps together.
    if class(h) == "ApplicationFrameWindow" {
        pids = store_apps(Some(hwnd(h)));
        // Minimized, the app's own window leaves the frame.
        if pids.is_empty() {
            let app = owner(h).1;
            pids = store_apps(None);
            pids.retain(|p| !app.is_empty() && process(*p).1 == app);
        }
    }
    pids.retain(|p| task(*p).is_some());
    pids
}
pub fn end(pid: u32) {
    if let Some(p) = task(pid) {
        let _ = unsafe { TerminateProcess(*p, 1) };
    }
}
pub fn exists(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))) }.as_bool()
}
pub fn zoom(h: isize) {
    unsafe {
        let cmd = if IsZoomed(hwnd(h)).as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
    }
}

/// Parts of the screen the Window menu can send a window to: x, y, width and height as shares.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Part(f32, f32, f32, f32),
    Center,
}
pub fn place(h: isize, to: Place) {
    unsafe {
        let w = hwnd(h);
        if IsZoomed(w).as_bool() || IsIconic(w).as_bool() {
            let _ = ShowWindowAsync(w, SW_RESTORE);
        }
        let (mut real, mut outer) = (RECT::default(), RECT::default());
        if GetWindowRect(w, &mut real).is_err() {
            return;
        }
        let f = frame(h);
        // In the window's own units: programs that do not scale themselves land elsewhere when an edge reaches a screen with another scale.
        let ours = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(w));
        let a = work(h);
        let _ = GetWindowRect(w, &mut outer);
        let k = (outer.right - outer.left) as f32 / (real.right - real.left).max(1) as f32;
        let (aw, ah) = ((a.right - a.left) as f32, (a.bottom - a.top) as f32);
        // The invisible edges, which have to lie outside.
        let (l, t) = ((f.x - real.left as f32) * k, (f.y - real.top as f32) * k);
        let (r, b) = ((real.right as f32 - f.right()) * k, (real.bottom as f32 - f.bottom()) * k);
        let (x, y, fw, fh) = match to {
            Place::Part(x, y, pw, ph) => (a.left as f32 + aw * x, a.top as f32 + ah * y, aw * pw, ah * ph),
            Place::Center => (a.left as f32 + (aw - f.w * k) / 2.0, a.top as f32 + (ah - f.h * k) / 2.0, f.w * k, f.h * k),
        };
        let _ = SetWindowPos(w, None, (x - l) as i32, (y - t) as i32, (fw + l + r) as i32, (fh + t + b) as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        SetThreadDpiAwarenessContext(ours);
    }
}
/// The screen a window covers completely, if it does.
pub fn covers(h: isize) -> Option<isize> {
    if h == 0 || pid(h) == std::process::id() || matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow" | "ForegroundStaging" | "MultitaskingViewFrame") {
        return None;
    }
    unsafe {
        let m = MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONULL);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if m.is_invalid() || !GetMonitorInfoW(m, &mut i).as_bool() || !IsWindowVisible(hwnd(h)).as_bool() || IsIconic(hwnd(h)).as_bool() || cloaked(hwnd(h)) {
            return None;
        }
        let (f, s) = (frame(h), i.rcMonitor);
        let all = f.x <= s.left as f32 && f.y <= s.top as f32 && f.right() >= s.right as f32 && f.bottom() >= s.bottom as f32;
        all.then_some(m.0 as isize)
    }
}
