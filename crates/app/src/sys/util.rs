use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const APP: &str = "RustyMacOS";

pub fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}
/// Text from a buffer that ends at the first zero.
pub fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}
pub fn env(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_default().into()
}
/// Settings and notes to ourselves. `RUSTYMACOS_HOME` takes another folder, for trying things.
pub fn data_dir() -> PathBuf {
    let own = env("RUSTYMACOS_HOME");
    if own.as_os_str().is_empty() {
        env("LOCALAPPDATA").join(APP)
    } else {
        own
    }
}
/// Written next to the old file and swapped in, so a power cut leaves one or the other.
pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let new = path.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)
}
pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        f()
    });
}

/// The full path of a program of Windows given by its bare name, so that no other file of that name
/// is started. Everything else stays as it is.
fn tool(name: &str) -> String {
    let own = || [r"System32\", ""].map(|d| format!(r"{}\{d}{name}", env("WINDIR").display())).into_iter().find(|p| Path::new(p).is_file());
    if name.ends_with(".exe") && !name.contains(['\\', '/']) {
        own().unwrap_or_else(|| name.into())
    } else {
        name.into()
    }
}
/// Open a file, folder, address or `ms-settings:` page the way a double click would.
pub fn open(target: &str, args: &str) {
    let target = tool(target);
    let (target, args) = (HSTRING::from(target), HSTRING::from(args));
    // The shell may talk to whoever it starts, and the interface must not wait for that.
    spawn("open", move || unsafe {
        ShellExecuteW(None, w!("open"), &target, &args, None, SW_SHOWNORMAL);
    });
}
/// Run a Windows tool without a window.
pub fn run(exe: &str, args: &[&str]) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(tool(exe)).args(args).creation_flags(0x0800_0000).spawn();
}

pub const PERSONAL: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
pub fn reg_u32(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut n)) }.is_ok().then_some(v)
}
pub fn reg_text(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut n = 2048u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) }.is_ok().then(|| text(&buf))
}
pub fn reg_set_u32(key: &str, name: &str, v: u32) -> bool {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some(&v as *const u32 as _), 4) }.is_ok()
}
pub fn reg_set_text(key: &str, name: &str, v: &str) -> bool {
    let w = HSTRING::from(v);
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(w.as_ptr() as _), (w.len() as u32 + 1) * 2) }.is_ok()
}
pub fn reg_delete(key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
    }
}

/// Marks the keys we press ourselves, so that our own hook leaves them alone.
pub const OURS: usize = 0x5255_5354;
/// A key without a meaning. Pressing it makes this the program that had the last input, and keeps
/// Windows from taking a Win or Alt that is being released for one pressed on its own.
pub const NOTHING: u16 = 0xE8;

/// Press these keys together, in order, and let go in reverse.
pub fn press(keys: &[u16]) {
    let one = |vk: &u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(*vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: OURS } },
    };
    let all: Vec<INPUT> = keys.iter().map(|k| one(k, false)).chain(keys.iter().rev().map(|k| one(k, true))).collect();
    unsafe {
        SendInput(&all, size_of::<INPUT>() as i32);
    }
}

/// The pixels of a GDI bitmap: width, height, premultiplied BGRA from the top.
pub fn pixels(b: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || m.bmWidth <= 0 || m.bmHeight == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let dc = GetDC(None);
        let lines = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (lines != 0).then_some((w as usize, h as usize, px))
    }
}
/// An icon handle as `n`×`n` pixels.
pub fn icon_pixels(icon: HICON, n: i32) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: n, biHeight: -n, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut draw = |flags| -> Option<Vec<u8>> {
            let b = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, b.into());
            let ok = DrawIconEx(dc, 0, 0, icon, n, n, 0, None, flags).is_ok();
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts(bits as *const u8, (n * n * 4) as usize).to_vec();
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
            ok.then_some(px)
        };
        let px = draw(DI_NORMAL).map(|mut px| {
            // Old icons have no transparency of their own but a mask: black there is the picture.
            if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
                if let Some(m) = draw(DI_MASK) {
                    for (p, m) in px.as_chunks_mut::<4>().0.iter_mut().zip(m.as_chunks::<4>().0) {
                        *p = if m[0] == 0 { [p[0], p[1], p[2], 255] } else { [0; 4] };
                    }
                }
            }
            px
        });
        let _ = DeleteDC(dc);
        px
    }
}

pub fn clipboard() -> Option<String> {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    const TEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let got = GetClipboardData(TEXT).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            let s = (!p.is_null()).then(|| text(std::slice::from_raw_parts(p, GlobalSize(g) / 2)));
            let _ = GlobalUnlock(g);
            s
        });
        let _ = CloseClipboard();
        got
    }
}
