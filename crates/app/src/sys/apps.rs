//! Installed programs: what they are called, what they look like and how to start them.
use super::util::{env, open, pixels};
use super::wins::key_text;
use rusty_core::icon;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The Windows app id, or `exe:` and a path for programs Windows has no entry for.
    pub id: String,
    pub name: String,
    /// Path of the program in lower case, where that is known.
    pub exe: String,
}

const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

fn take(p: Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
/// Everything in the list of apps, by name.
pub fn installed() -> Vec<App> {
    let all = || -> Result<Vec<App>> {
        unsafe {
            let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
            let each: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = vec![];
            loop {
                let mut one = [None];
                let mut n = 0;
                if each.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(i) = one[0].take() else { break };
                let (Some(name), Some(id)) = (take(i.GetDisplayName(SIGDN_NORMALDISPLAY)), take(i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))) else { continue };
                let target = i.cast::<IShellItem2>().and_then(|i| i.GetPropertyStore::<IPropertyStore>(GPS_DEFAULT)).ok().and_then(|s| key_text(&s, &TARGET));
                out.push(App { id, name, exe: target.unwrap_or_default().to_lowercase() });
            }
            Ok(out)
        }
    };
    let mut all = all().unwrap_or_default();
    // Web links and leaflets come with many programs, and nobody looks for them here.
    all.retain(|a| !a.id.starts_with("http") && !a.exe.starts_with("http") && ![".url", ".chm", ".txt", ".html", ".htm", ".pdf", ".rtf"].iter().any(|e| a.exe.ends_with(e)));
    all.retain(|a| !a.name.to_lowercase().starts_with("uninstall"));
    all.sort_by_key(|a| a.name.to_lowercase());
    all
}

fn parsing_name(id: &str) -> String {
    id.strip_prefix("exe:").map_or_else(|| format!("shell:AppsFolder\\{id}"), str::to_string)
}
pub fn launch(id: &str) {
    open(&parsing_name(id), "");
}

/// The id Windows gives to File Explorer.
pub const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// Pixels of our icons, along each side.
pub const SIZE: usize = 160;

/// The icon of an app or file on a tile, `SIZE` pixels square.
pub fn picture(id: &str) -> Option<Vec<u8>> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(parsing_name(id)), None).ok()?;
        let b = f.GetImage(SIZE { cx: 128, cy: 128 }, SIIGBF_ICONONLY).ok()?;
        let got = pixels(b);
        let _ = DeleteObject(b.into());
        let (w, h, px) = got?;
        (w == h).then(|| icon::tile(&px, w, SIZE, pale(&px)))
    }
}
/// A white picture would not be seen on a white tile.
fn pale(px: &[u8]) -> bool {
    let (mut light, mut all) = (0f32, 0f32);
    for p in px.as_chunks::<4>().0 {
        let a = p[3] as f32 / 255.0;
        all += a;
        light += a.min(p[0].min(p[1]).min(p[2]) as f32 / 255.0);
    }
    light > all * 0.8
}

/// What is pinned to the Windows taskbar, by the programs behind the shortcuts.
pub fn taskbar_pins(apps: &[App]) -> Vec<String> {
    let dir = env("APPDATA").join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let mut links: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "lnk")).collect();
    links.sort();
    let target = |p: &PathBuf| unsafe {
        let i: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None).ok()?;
        key_text(&i.GetPropertyStore::<IPropertyStore>(GPS_DEFAULT).ok()?, &TARGET).map(|t| t.to_lowercase())
    };
    links.iter().filter_map(target).filter_map(|t| apps.iter().find(|a| a.exe == t)).map(|a| a.id.clone()).collect()
}

/// Names and paths of the user's own files, for Spotlight.
pub fn files() -> Vec<(String, String)> {
    let mut out = vec![];
    let folders = [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos];
    let mut todo: Vec<(PathBuf, u32)> = folders.iter().filter_map(|f| take(unsafe { SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None) })).map(|p| (p.into(), 0)).collect();
    while let Some((dir, depth)) = todo.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (name, path) = (e.file_name().to_string_lossy().into_owned(), e.path());
            // shortcut: 40000 names, four folders deep; use the Windows search index if that is too little.
            if out.len() >= 40000 {
                return out;
            }
            if name.starts_with(['.', '~', '$']) || name == "desktop.ini" {
                continue;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) && depth < 4 && !matches!(name.as_str(), "node_modules" | "target" | "venv" | "__pycache__") {
                todo.push((path.clone(), depth + 1));
            }
            out.push((name, path.to_string_lossy().into_owned()));
        }
    }
    out
}

/// How many things are in the recycle bin.
pub fn trash() -> i64 {
    let mut i = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut i) }.map_or(0, |_| i.i64NumItems)
}
/// Windows asks before it does this.
pub fn empty_trash() {
    super::util::spawn("trash", || unsafe {
        let _ = SHEmptyRecycleBinW(None, None, 0);
    });
}
