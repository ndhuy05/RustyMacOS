//! Starting with Windows, and the installed copy. All of it belongs to the current user and can be undone.
use super::util::*;
use super::{guard, taskbar};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustyMacOS";

pub fn at_login() -> bool {
    reg_text(RUN, APP).is_some()
}
fn start_with(exe: &Path) {
    reg_set_text(RUN, APP, &format!("\"{}\"", exe.display()));
}
pub fn set_at_login(on: bool) {
    match std::env::current_exe() {
        Ok(e) if on => start_with(&e),
        _ => reg_delete(RUN, APP),
    }
}

/// Ask the running copy to end, and wait until it has.
pub fn quit() -> bool {
    unsafe {
        if let Ok(h) = FindWindowW(crate::win::MAIN, None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    (0..80).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !guard::running()
    })
}
fn home() -> PathBuf {
    env("LOCALAPPDATA").join("Programs").join(APP)
}
fn link() -> PathBuf {
    env("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\RustyMacOS.lnk")
}

pub fn install() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let (from, to) = (std::env::current_exe()?, home().join("rustymacos.exe"));
    if from != to {
        if !quit() {
            return Err("RustyMacOS is still running".into());
        }
        std::fs::create_dir_all(home())?;
        // The guard runs from the same file and may need a moment longer.
        let mut left = 20;
        while let Err(e) = std::fs::copy(&from, &to) {
            left -= 1;
            if left == 0 {
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let path = to.to_string_lossy().into_owned();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(&path))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link().as_os_str()), true)?;
    }
    for (k, v) in
        [("DisplayName", APP), ("DisplayVersion", env!("CARGO_PKG_VERSION")), ("Publisher", env!("CARGO_PKG_AUTHORS")), ("DisplayIcon", &path), ("UninstallString", &format!("\"{path}\" --uninstall"))]
    {
        reg_set_text(ENTRY, k, v);
    }
    if at_login() {
        start_with(&to);
    }
    reg_set_u32(ENTRY, "NoModify", 1);
    reg_set_u32(ENTRY, "NoRepair", 1);
    if from != to {
        Command::new(to).spawn()?;
    }
    Ok(())
}
/// Undo all of it. The settings stay.
pub fn uninstall() {
    quit();
    taskbar::restore();
    set_at_login(false);
    let _ = std::fs::remove_file(link());
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(ENTRY));
    }
    // A running program cannot delete itself, so it is only renamed out of the way and goes with the
    // temporary files.
    let exe = home().join("rustymacos.exe");
    if std::fs::remove_file(&exe).is_err() {
        let _ = std::fs::rename(&exe, std::env::temp_dir().join(format!("rustymacos-{}.old", std::process::id())));
    }
    let _ = std::fs::remove_dir(home());
}
