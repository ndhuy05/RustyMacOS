#![windows_subsystem = "windows"]
//! A macOS-style shell for Windows.
mod act;
mod art;
mod dock;
mod menus;
mod pops;
mod shell;
mod sys;
mod ui;
mod win;

use sys::{guard, icons, install, notes, taskbar, util};
use windows::core::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn say(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("RustyMacOS"), MB_OK | MB_SETFOREGROUND);
    }
}

const HELP: &str = "rustymacos              take the place of the taskbar\n--try                   run beside it: no keys taken, nothing hidden\n--quit                  end the running copy\n--restore               bring the Windows taskbar back\n--install, --uninstall  for the current user";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map_or("", String::as_str);
    match first {
        "" | "--try" => {
            let done = run(first == "--try");
            if let Err(e) = done {
                taskbar::restore();
                say(&format!("RustyMacOS could not start: {e}"));
            }
        }
        "--guard" => guard::hand_on(args.get(1).map_or("0", String::as_str)),
        "--watch" => guard::watch(args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0)),
        "--restore" => drop(taskbar::restore()),
        "--quit" => drop(install::quit()),
        "--install" => {
            if let Err(e) = install::install() {
                say(&format!("Could not install: {e}"));
            }
        }
        "--uninstall" => install::uninstall(),
        notes::FLAG => notes::print(),
        icons::FLAG => icons::print(),
        _ => say(HELP),
    }
}

fn run(trial: bool) -> Result<()> {
    if !guard::alone() {
        return Ok(());
    }
    // A panic ends the program; the guard gives the taskbar back and this says why.
    std::panic::set_hook(Box::new(|p| {
        let _ = util::save(&util::data_dir().join("crash.txt"), &format!("{p}\n{}", std::backtrace::Backtrace::force_capture()));
        std::process::exit(101);
    }));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let options = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        // Has to live as long as the thread does.
        let _queue = CreateDispatcherQueueController(options)?;
        let main = win::main_window()?;
        if !trial {
            // Without the guard nothing gets hidden.
            guard::post().map_err(|e| Error::new(windows::Win32::Foundation::E_FAIL, e.to_string()))?;
        }
        let mut shell = shell::Shell::new(trial, main)?;
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            if !shell.handle() {
                break;
            }
        }
        shell.end();
    }
    Ok(())
}
