//! A second process that does nothing but wait for the first one to end, however that happens, and
//! then gives the Windows taskbar back.
use super::{taskbar, util};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

fn start(args: &[&str]) -> std::io::Result<()> {
    Command::new(std::env::current_exe()?).args(args).creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0).spawn().map(drop)
}
pub fn post() -> std::io::Result<()> {
    start(&["--guard", &std::process::id().to_string()])
}
/// One process in between that ends at once: the guard is then nobody's child, and ending the whole
/// process tree does not reach it.
pub fn hand_on(pid: &str) {
    let _ = start(&["--watch", pid]);
}

pub fn watch(pid: u32) {
    let since = Instant::now();
    let mut code = 0;
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            WaitForSingleObject(p, INFINITE);
            let _ = GetExitCodeProcess(p, &mut code);
            let _ = CloseHandle(p);
        }
    }
    // Explorer may be down as well. Ten minutes are enough for it to come back.
    for _ in 0..600 {
        if running() || taskbar::restore() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    // 101 is a panic, 0xC… an exception. Start again after a crash, but not in circles.
    if (code == 101 || code >= 0xC000_0000) && since.elapsed() > Duration::from_secs(60) && !running() {
        let _ = start(&[]);
    }
}

fn name() -> HSTRING {
    // Copies with a data folder of their own do not get in each other's way.
    let id = util::data_dir().to_string_lossy().to_lowercase().replace(['\\', ':', '/'], "-");
    HSTRING::from(format!("Local\\{}{id}", util::APP))
}
pub fn running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name()).map(|m| CloseHandle(m)).is_ok() }
}
/// `true` when no other copy is running. Holds the place until the process ends.
pub fn alone() -> bool {
    unsafe { CreateMutexW(None, false, &name()).is_ok() && GetLastError() != ERROR_ALREADY_EXISTS }
}
