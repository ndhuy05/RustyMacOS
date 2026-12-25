//! The picture behind everything, which the glass is made of.
use super::util::{env, text};
use windows::core::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn path() -> Option<String> {
    let mut buf = [0u16; 520];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, Some(buf.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
    let p = text(&buf);
    if std::fs::metadata(&p).is_ok_and(|m| m.is_file()) {
        return Some(p);
    }
    let copy = env("APPDATA").join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    copy.is_file().then(|| copy.to_string_lossy().into_owned())
}

/// A picture file scaled to cover `w`×`h`, as premultiplied BGRA.
pub fn decode(bytes: &[u8], w: u32, h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let make = || -> Result<Vec<u8>> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = f.CreateStream()?;
            s.InitializeFromMemory(bytes)?;
            let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let page = d.GetFrame(0)?;
            let (mut pw, mut ph) = (0, 0);
            page.GetSize(&mut pw, &mut ph)?;
            let k = (w as f64 / pw as f64).max(h as f64 / ph as f64);
            let (sw, sh) = (((pw as f64 * k).round() as u32).max(w), ((ph as f64 * k).round() as u32).max(h));
            let scaled = f.CreateBitmapScaler()?;
            scaled.Initialize(&page, sw, sh, WICBitmapInterpolationModeFant)?;
            let c = f.CreateFormatConverter()?;
            c.Initialize(&scaled, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut px = vec![0u8; (w * h * 4) as usize];
            let part = WICRect { X: ((sw - w) / 2) as i32, Y: ((sh - h) / 2) as i32, Width: w as i32, Height: h as i32 };
            c.CopyPixels(&part, w * 4, &mut px)?;
            Ok(px)
        }
    };
    make().ok().map(|px| (w, h, px))
}

/// The wallpaper as a screen of this size shows it; a quiet blue-grey if there is none.
pub fn load(w: u32, h: u32) -> Vec<u8> {
    let read = || decode(&std::fs::read(path()?).ok()?, w, h);
    read().map_or_else(|| [92, 62, 48, 255].repeat((w * h) as usize), |p| p.2)
}
