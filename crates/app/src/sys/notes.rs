//! The notifications Windows keeps. They are read by a second copy of this program that ends right
//! after: on some builds of Windows the call takes the whole process down with it.
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

pub const FLAG: &str = "--notes";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub app: String,
    pub title: String,
    pub body: String,
    pub id: u32,
}

/// In the second copy: one line for each, its parts separated by tabs.
pub fn print() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let _ = (|| -> Result<()> {
        let l = UserNotificationListener::Current()?;
        if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed && l.RequestAccessAsync()?.join()? != UserNotificationListenerAccessStatus::Allowed {
            return Ok(());
        }
        for n in l.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
            let one = || -> Result<String> {
                let app = n.AppInfo()?.DisplayInfo()?.DisplayName()?;
                let texts = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?;
                let mut lines = texts.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string().replace(['\t', '\n', '\r'], " "));
                let (title, body) = (lines.next().unwrap_or_default(), lines.collect::<Vec<_>>().join(" "));
                Ok(format!("{}\t{app}\t{title}\t{body}", n.Id()?))
            };
            if let Ok(s) = one() {
                println!("{s}");
            }
        }
        Ok(())
    })();
}
/// In the first copy: the newest first.
pub fn read() -> Vec<Note> {
    let Some(out) = std::env::current_exe().ok().and_then(|e| Command::new(e).arg(FLAG).stdin(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).output().ok()) else { return vec![] };
    let mut all: Vec<Note> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(4, '\t').map(str::to_string);
            Some(Note { id: p.next()?.parse().ok()?, app: p.next()?, title: p.next()?, body: p.next()? })
        })
        .collect();
    all.sort_by_key(|n| std::cmp::Reverse(n.id));
    all
}
/// One at a time: `ClearNotifications` fails with "Element not found" for programs that are not packaged.
pub fn dismiss(gone: &[Note]) {
    if let Ok(l) = UserNotificationListener::Current() {
        for n in gone {
            let _ = l.RemoveNotification(n.id);
        }
    }
}
