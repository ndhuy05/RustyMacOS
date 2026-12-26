//! The icons of apps. They are loaded by a second copy of this program that ends soon after: what
//! Windows brings in for the job, some 30 MB, would stay in the first one for good.
use super::{apps, util};
use std::io::{BufRead, Read, Result, Write};
use std::os::windows::process::CommandExt;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::Win32::UI::HiDpi::*;

pub const FLAG: &str = "--icons";

/// In the second copy: for each id on a line, a byte that says whether there is an icon, then its pixels.
pub fn print() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let ((ask, ids), (tell, got)) = (channel::<String>(), channel());
    util::spawn("icons", move || ids.into_iter().for_each(|id| drop(tell.send(apps::picture(&id)))));
    let mut out = std::io::stdout().lock();
    for id in std::io::stdin().lock().lines().map_while(Result::ok) {
        let _ = ask.send(id);
        // An icon on a computer that does not answer can take minutes. Ending here ends the wait for it.
        let Ok(px) = got.recv_timeout(Duration::from_secs(10)) else { break };
        let mut answer = vec![px.is_some() as u8];
        answer.extend(px.unwrap_or_default());
        if out.write_all(&answer).and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}

type Helper = (ChildStdin, ChildStdout);
fn start() -> Result<Helper> {
    let mut c = Command::new(std::env::current_exe()?).arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()?;
    c.stdin.take().zip(c.stdout.take()).ok_or_else(|| std::io::ErrorKind::BrokenPipe.into())
}
fn ask((to, from): &mut Helper, id: &str) -> Result<Option<Vec<u8>>> {
    // A line break within an id would bring two answers.
    to.write_all(format!("{}\n", id.replace('\n', " ")).as_bytes())?;
    let mut there = [0];
    from.read_exact(&mut there)?;
    match there {
        [0] => return Ok(None),
        [1] => {}
        // Something else has written here.
        _ => return Err(std::io::ErrorKind::InvalidData.into()),
    }
    let mut px = vec![0; apps::SIZE * apps::SIZE * 4];
    from.read_exact(&mut px)?;
    Ok(Some(px))
}

/// In the first copy: takes the name an icon goes by and the app it is of, and tells what came.
pub fn loader(tell: impl Fn(String, Option<Vec<u8>>) + Send + 'static) -> Sender<(String, String)> {
    let (tx, rx) = channel::<(String, String)>();
    util::spawn("icons", move || {
        while let Ok(first) = rx.recv() {
            let (mut helper, mut next) = (start(), Some(first));
            while let Some((name, app)) = next {
                // The helper may have ended because of the icon before: ask a new one as well.
                let px = (0..2).find_map(|_| {
                    let got = helper.as_mut().ok().and_then(|h| ask(h, &app).ok());
                    if got.is_none() {
                        helper = start();
                    }
                    got
                });
                tell(name, px.flatten());
                next = rx.recv_timeout(Duration::from_secs(2)).ok();
            }
            // Without anybody to ask, the helper ends.
        }
    });
    tx
}
