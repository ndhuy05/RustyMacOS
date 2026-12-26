//! The keyboard hook. It has a thread to itself and does next to nothing, because Windows drops a
//! hook without a word if it is slow.
use super::util::{press, spawn, NOTHING, OURS};
use rusty_core::keys::{Do, Key, Keys};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A menu is open and takes the arrow keys, although another program has the keyboard.
pub static MENU: AtomicBool = AtomicBool::new(false);

type Tell = Box<dyn Fn(Do)>;
thread_local!(static STATE: RefCell<Option<(Keys, Tell)>> = const { RefCell::new(None) });

pub fn start(tell: impl Fn(Do) + Send + 'static) {
    spawn("keys", move || unsafe {
        STATE.set(Some((Keys::default(), Box::new(tell))));
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(each), None, 0) else { return };
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
}

fn held(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

unsafe extern "system" fn each(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
    if code == HC_ACTION as i32 && k.dwExtraInfo != OURS {
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let key = match VIRTUAL_KEY(k.vkCode as u16) {
            VK_LWIN | VK_RWIN => Key::Win,
            VK_LMENU | VK_RMENU | VK_MENU => Key::Alt,
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => Key::Shift,
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => Key::Ctrl,
            VK_TAB => Key::Tab,
            VK_OEM_3 => Key::Grave,
            VK_ESCAPE => Key::Esc,
            VK_RETURN => Key::Enter,
            VK_LEFT => Key::Left,
            VK_RIGHT => Key::Right,
            VK_UP => Key::Up,
            VK_DOWN => Key::Down,
            VK_S => Key::S,
            VK_SNAPSHOT => Key::Print,
            _ => Key::Other,
        };
        let out = STATE.with_borrow_mut(|s| {
            let (keys, tell) = s.as_mut()?;
            // The key in question has not reached Windows' own list yet.
            let lost = keys.sync(key == Key::Win || held(VK_LWIN) || held(VK_RWIN), key == Key::Alt || held(VK_MENU), key == Key::Shift || held(VK_SHIFT));
            if lost {
                tell(Do::Cancel);
            }
            let out = keys.feed(k.vkCode, key, down, MENU.load(Relaxed));
            if let Some(a) = out.act {
                tell(a);
            }
            Some(out)
        });
        if let Some(out) = out {
            if out.mask {
                press(&[NOTHING]);
            }
            if out.swallow {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}
