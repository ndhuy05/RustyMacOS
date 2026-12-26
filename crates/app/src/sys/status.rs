//! Battery, network, sound, brightness, radios and what is playing.
use super::util::hwnd;
use windows::core::*;
use windows::Devices::Radios::*;
use windows::Media::Control::*;
use windows::Networking::Connectivity::*;
use windows::Storage::Streams::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub plugged: bool,
}
pub fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128: there is no battery, 255: nobody knows.
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some(Battery { percent: s.BatteryLifePercent, charging: s.BatteryFlag & 8 != 0, plugged: s.ACLineStatus == 1 })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    pub name: String,
    pub wifi: bool,
    /// 0 to 5.
    pub bars: u8,
}
pub fn network() -> Option<Net> {
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let wifi = p.IsWlanConnectionProfile().unwrap_or(false);
    let bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(5);
    Some(Net { name: p.ProfileName().ok()?.to_string(), wifi, bars })
}

fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        all.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}
/// 0 to 1; muted is 0.
pub fn volume() -> Option<f32> {
    let e = endpoint().ok()?;
    unsafe { Some(if e.GetMute().ok()?.as_bool() { 0.0 } else { e.GetMasterVolumeLevelScalar().ok()? }) }
}
pub fn set_volume(v: f32) {
    if let Ok(e) = endpoint() {
        unsafe {
            let _ = e.SetMute(v <= 0.0, std::ptr::null());
            let _ = e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
        }
    }
}

/// What Windows calls the brightness of a built-in screen: which of the two follow, on mains, on battery.
type Lcd = [u8; 3];
const LCD_GET: u32 = 0x230498;
const LCD_SET: u32 = 0x23049C;

fn lcd(what: u32, b: &mut Lcd) -> bool {
    unsafe {
        let Ok(f) = CreateFileW(w!(r"\\.\LCD"), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return false };
        let p = b.as_mut_ptr() as *mut _;
        let (input, output) = if what == LCD_GET { ((None, 0), (Some(p), 3)) } else { ((Some(p as *const _), 3), (None, 0)) };
        let mut n = 0;
        let ok = DeviceIoControl(f, what, input.0, input.1, output.0, output.1, Some(&mut n), None).is_ok();
        let _ = CloseHandle(f);
        ok
    }
}
/// External screens answer over the video cable, which takes a while.
fn external<T>(monitor: isize, f: impl Fn(HANDLE) -> Option<T>) -> Option<T> {
    unsafe {
        let m = HMONITOR(monitor as _);
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).ok()?;
        let mut all = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(m, &mut all).ok()?;
        let out = all.iter().find_map(|p| f(p.hPhysicalMonitor));
        let _ = DestroyPhysicalMonitors(&all);
        out
    }
}
fn range(h: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut lo, mut now, mut hi) = (0, 0, 0);
    (unsafe { GetMonitorBrightness(h, &mut lo, &mut now, &mut hi) } != 0 && hi > lo).then_some((lo, now, hi))
}
/// Also whether it is that of the computer's own screen, which stands in for any that does not answer.
pub fn brightness(monitor: isize) -> (Option<f32>, bool) {
    if let Some((lo, now, hi)) = external(monitor, range) {
        return (Some(now.saturating_sub(lo) as f32 / (hi - lo) as f32), false);
    }
    let own = own_brightness();
    (own, own.is_some())
}
pub fn own_brightness() -> Option<f32> {
    let mut b = Lcd::default();
    lcd(LCD_GET, &mut b).then(|| if battery().is_some_and(|b| !b.plugged) { b[2] } else { b[1] } as f32 / 100.0)
}
pub fn set_brightness(monitor: isize, v: f32) {
    let v = v.clamp(0.0, 1.0);
    let done = external(monitor, |h| range(h).map(|(lo, _, hi)| unsafe { SetMonitorBrightness(h, lo + ((hi - lo) as f32 * v).round() as u32) }));
    if done.is_none() {
        let p = (v * 100.0).round() as u8;
        lcd(LCD_SET, &mut [3, p, p]);
    }
}

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind() == Ok(kind))
}
/// Whether Wi-Fi and Bluetooth are on; `None` where the computer has none.
pub fn radios() -> (Option<bool>, Option<bool>) {
    let on = |k| radio(k)?.State().ok().map(|s| s == RadioState::On);
    (on(RadioKind::WiFi), on(RadioKind::Bluetooth))
}
pub fn set_radio(wifi: bool, on: bool) {
    let set = || -> Option<()> {
        Radio::RequestAccessAsync().ok()?.join().ok()?;
        let r = radio(if wifi { RadioKind::WiFi } else { RadioKind::Bluetooth })?;
        r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).ok()?.join().ok()?;
        Some(())
    };
    set();
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub on: bool,
    /// Side and pixels of the cover.
    pub cover: Option<(u32, u32, Vec<u8>)>,
}
fn session() -> Option<GlobalSystemMediaTransportControlsSession> {
    GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok()?.GetCurrentSession().ok()
}
pub fn playing() -> Option<Playing> {
    let s = session()?;
    let p = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = p.Title().ok()?.to_string();
    let on = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let bytes = || -> Result<Vec<u8>> {
        let f = p.Thumbnail()?.OpenReadAsync()?.join()?;
        let n = f.Size()?.min(8 << 20) as u32;
        let r = DataReader::CreateDataReader(&f.GetInputStreamAt(0)?)?;
        let got = r.LoadAsync(n)?.join()?;
        let mut b = vec![0; got as usize];
        r.ReadBytes(&mut b)?;
        Ok(b)
    };
    let cover = bytes().ok().and_then(|b| super::wallpaper::decode(&b, 120, 120));
    (!title.is_empty()).then(|| Playing { title, artist: p.Artist().map(|a| a.to_string()).unwrap_or_default(), on, cover })
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Media {
    Back,
    Toggle,
    Next,
}
pub fn media(what: Media) {
    if let Some(s) = session() {
        let done = match what {
            Media::Back => s.TrySkipPreviousAsync(),
            Media::Toggle => s.TryTogglePlayPauseAsync(),
            Media::Next => s.TrySkipNextAsync(),
        };
        let _ = done.and_then(|d| d.join());
    }
}

/// Lines for the "About" window: what and how much.
pub fn about() -> Vec<(&'static str, String)> {
    use super::util::text;
    use windows::Win32::System::Registry::*;
    let read = |key: PCWSTR, name: PCWSTR| {
        let (mut buf, mut n) = ([0u16; 256], 512u32);
        let _ = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) };
        text(&buf).trim().to_string()
    };
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut m) };
    let bios = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    let nt = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    vec![
        ("", read(bios, w!("SystemProductName"))),
        ("Processor", read(w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!("ProcessorNameString"))),
        ("RAM", format!("{} GB", (m.ullTotalPhys as f64 / (1u64 << 30) as f64).ceil())),
        ("Windows", format!("{} ({})", read(nt, w!("DisplayVersion")), read(nt, w!("CurrentBuild")))),
        ("Shell", format!("{} {}", super::util::APP, env!("CARGO_PKG_VERSION"))),
    ]
}

/// The clock of the menu bar, in the format of the system: "Fri Dec 25  3:06 PM".
pub fn clock() -> (String, SYSTEMTIME) {
    use super::util::text;
    use windows::Win32::Globalization::*;
    let (mut a, mut b) = ([0u16; 64], [0u16; 64]);
    unsafe {
        let now = GetLocalTime();
        GetDateFormatEx(w!("en-US"), ENUM_DATE_FORMATS_FLAGS(0), Some(&now), w!("ddd MMM d"), Some(&mut a), None);
        GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&now), None, Some(&mut b));
        (format!("{}  {}", text(&a), text(&b)), now)
    }
}

/// Some computers and power plans have no sleep at all.
pub fn can_sleep() -> bool {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    // Modern Standby does not count as suspending.
    unsafe { IsPwrSuspendAllowed() || GetPwrCapabilities(&mut c) && c.AoAc }
}
pub fn sleep() {
    super::util::spawn("sleep", || unsafe {
        let _ = SetSuspendState(false, false, false);
    });
}
pub fn monitor_of(h: isize) -> isize {
    unsafe { MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTOPRIMARY).0 as isize }
}
