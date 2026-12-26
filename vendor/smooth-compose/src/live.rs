//! Glass that bends what is really behind it. Windows films each screen without our own windows; a
//! thread of its own softens and bends that picture where there is glass, on the graphics card, and
//! puts it into a picture as large as the screen. The glass shows its part of that.
//!
//! Our windows are left out of the film, but it still delivers a new frame whenever they change. To
//! paint on every frame would therefore never end: we only do it when the glass has moved or the
//! pixels behind it are others than before.
use crate::glass::{Body, Pane};
use smooth_shapes::{rect, Rect};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
/// Painted around the glass as well, because the compositor is a frame ahead of us while it grows.
const SPARE: f32 = 32.0;

/// The finished picture of a screen, for `CreateCompositionSurfaceForSwapChain`.
pub struct Picture(pub IDXGISwapChain1);
// Swap chains may be used on any thread.
unsafe impl Send for Picture {}

type Tell = Box<dyn Fn(isize, Option<Picture>) + Send>;

/// How a piece of glass treats what is behind it, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub blur: f32,
    /// Width of the round rim.
    pub bezel: f32,
    /// How far the rim looks inwards.
    pub pull: f32,
    /// Keeps white writing readable: the most light that may come through, 0 to 1. Below zero it is
    /// the most darkness, for black writing.
    pub tone: f32,
}

/// Wakes the thread that paints.
#[derive(Clone, Copy)]
pub(crate) struct Bell(isize);
impl Bell {
    pub(crate) fn ring(self) {
        let _ = unsafe { SetEvent(HANDLE(self.0 as _)) };
    }
}

/// The glass on one screen.
pub struct Scene {
    monitor: isize,
    window: isize,
    glasses: Mutex<Vec<Weak<Mutex<Body>>>>,
    on: AtomicBool,
    bell: Bell,
}

impl Scene {
    pub(crate) fn add(&self, b: &Arc<Mutex<Body>>) {
        let mut all = self.glasses.lock().unwrap();
        all.retain(|g| g.strong_count() > 0);
        all.push(Arc::downgrade(b));
        b.lock().unwrap().bell = Some(self.bell);
    }
    /// Without this the screen is not filmed, and the graphics card is left alone.
    pub fn show(&self, on: bool) {
        self.on.store(on, Relaxed);
        self.bell.ring();
    }
    /// All glass that can be seen, the lowest first.
    fn panes(&self, now: Instant) -> Vec<Pane> {
        let all = self.glasses.lock().unwrap();
        all.iter().filter_map(Weak::upgrade).flat_map(|b| b.lock().unwrap().seen(now)).filter(|p| p.shape.rect.w >= 1.0 && p.shape.rect.h >= 1.0).collect()
    }
}
impl Drop for Scene {
    fn drop(&mut self) {
        self.bell.ring();
    }
}

/// How long our windows may still be in a frame after they were taken out.
const SETTLE: Duration = Duration::from_millis(100);

pub struct Live {
    scenes: Arc<Mutex<Vec<Weak<Scene>>>>,
    /// Until when our windows are in what others film.
    shown: Arc<Mutex<Instant>>,
    bell: Bell,
}

impl Live {
    /// `tell` hears, on another thread, when a monitor has a picture and when it has none any more.
    pub fn start(tell: impl Fn(isize, Option<Picture>) + Send + 'static) -> Result<Live> {
        let bell = Bell(unsafe { CreateEventW(None, false, false, None)? }.0 as isize);
        let scenes: Arc<Mutex<Vec<Weak<Scene>>>> = Arc::default();
        let shown = Arc::new(Mutex::new(Instant::now()));
        let live = Live { scenes: scenes.clone(), shown: shown.clone(), bell };
        std::thread::spawn(move || work(&scenes, &shown, bell, &(Box::new(tell) as Tell)));
        Ok(live)
    }
    /// Let screenshots have our windows for a while. The glass stands still meanwhile, or it would
    /// see itself.
    pub fn show_us(&self, time: Duration) {
        *self.shown.lock().unwrap() = Instant::now() + time;
        self.bell.ring();
    }
    /// Film `monitor`, except for `window`, which covers all of it.
    pub fn scene(&self, monitor: isize, window: isize) -> Arc<Scene> {
        let s = Arc::new(Scene { monitor, window, glasses: Mutex::default(), on: AtomicBool::new(false), bell: self.bell });
        let mut all = self.scenes.lock().unwrap();
        all.retain(|s| s.strong_count() > 0);
        all.push(Arc::downgrade(&s));
        s
    }
}

fn work(scenes: &Mutex<Vec<Weak<Scene>>>, shown: &Mutex<Instant>, bell: Bell, tell: &Tell) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut card: Option<Card> = None;
    let mut stages: Vec<Stage> = vec![];
    let (mut fails, mut again) = (0, Instant::now());
    let stay = || shown.lock().unwrap().saturating_duration_since(Instant::now());
    let (mut bare, mut settling) = (false, false);
    loop {
        // Frames wake us, but a lost graphics card sends none.
        let wait = match (stages.is_empty(), fails) {
            (false, _) => 2000,
            (true, 0) => INFINITE,
            _ => again.saturating_duration_since(Instant::now()).as_millis() as u32 + 1,
        };
        let wait = match stay() {
            Duration::ZERO => wait,
            s => wait.min(s.checked_sub(SETTLE).unwrap_or(s).as_millis() as u32 + 1),
        };
        unsafe {
            WaitForSingleObject(HANDLE(bell.0 as _), wait);
        }
        if fails > 0 && Instant::now() < again {
            continue;
        }
        let want: Vec<Arc<Scene>> = scenes.lock().unwrap().iter().filter_map(Weak::upgrade).filter(|s| s.on.load(Relaxed)).collect();
        stages.retain(|g| {
            let stays = want.iter().any(|w| g.scene.ptr_eq(&Arc::downgrade(w)));
            if !stays {
                tell(g.monitor, None);
            }
            stays
        });
        if want.is_empty() {
            card = None;
            fails = 0;
            continue;
        }
        let stay = stay();
        if bare != (stay > SETTLE) {
            bare = !bare;
            stages.retain_mut(|g| {
                // Room for the first frame without our windows.
                let _ = g.take(&[]);
                // Our windows may still be in this one.
                if let Some(f) = g.next.take_if(|_| settling) {
                    let _ = f.Close();
                }
                let done = seen(g.window, bare).is_ok();
                if !done {
                    tell(g.monitor, None);
                }
                done
            });
        }
        settling = !bare && !stay.is_zero();
        if settling {
            for g in &mut stages {
                let _ = g.take(&[]);
                g.drawn.clear();
            }
            continue;
        }
        let done = (|| -> Result<bool> {
            let card = match &mut card {
                Some(c) => c,
                none => none.insert(Card::new()?),
            };
            unsafe { card.device.GetDeviceRemovedReason()? };
            let mut painted = false;
            for w in &want {
                let i = match stages.iter().position(|g| g.scene.ptr_eq(&Arc::downgrade(w))) {
                    Some(i) => i,
                    None => {
                        stages.push(Stage::new(card, w, bare)?);
                        stages.len() - 1
                    }
                };
                if stages[i].step(card, w, bare)? {
                    painted = true;
                    if !std::mem::replace(&mut stages[i].told, true) {
                        tell(w.monitor, Some(Picture(stages[i].swap.clone())));
                    }
                }
            }
            Ok(painted)
        })();
        match done {
            Ok(true) => fails = 0,
            Ok(false) => {}
            // The graphics card may be gone for a moment, or this Windows may not let us film at all.
            Err(_) => {
                stages.drain(..).for_each(|g| tell(g.monitor, None));
                card = None;
                again = Instant::now() + Duration::from_secs(1 << fails.min(9));
                fails += 1;
            }
        }
    }
}

/// As `Numbers` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Numbers {
    area: [f32; 4],
    glass: [f32; 4],
    size: [f32; 2],
    radius: f32,
    bezel: f32,
    pull: f32,
    blur: f32,
    tone: f32,
    unused: f32,
}

struct Card {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// Windows copies frames with the same context, on a thread of its own.
    turns: ID3D11Multithread,
    film: IDirect3DDevice,
    factory: IDXGIFactory2,
    numbers: ID3D11Buffer,
    corner: ID3D11VertexShader,
    differ: ID3D11PixelShader,
    lens: ID3D11PixelShader,
    smooth: ID3D11SamplerState,
    count: ID3D11Query,
}

fn compile(name: PCSTR, kind: PCSTR) -> Result<Vec<u8>> {
    const TEXT: &str = include_str!("lens.hlsl");
    unsafe {
        let mut code = None;
        D3DCompile(TEXT.as_ptr() as _, TEXT.len(), None, None, None, name, kind, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, None)?;
        let code = code.ok_or(Error::empty())?;
        Ok(std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize()).to_vec())
    }
}
/// What a call was to fill in.
fn made<T>(f: impl FnOnce(*mut Option<T>) -> Result<()>) -> Result<T> {
    let mut slot = None;
    f(&mut slot)?;
    slot.ok_or(Error::empty())
}

impl Card {
    fn new() -> Result<Card> {
        unsafe {
            let mut context = None;
            let device: ID3D11Device =
                made(|d| D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(d), None, Some(&mut context)))?;
            let dxgi: IDXGIDevice1 = device.cast()?;
            let adapter: IDXGIAdapter1 = dxgi.GetAdapter()?.cast()?;
            if adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return Err(DXGI_ERROR_UNSUPPORTED.into());
            }
            let turns: ID3D11Multithread = device.cast()?;
            let _ = turns.SetMultithreadProtected(true);
            let buffer = D3D11_BUFFER_DESC { ByteWidth: size_of::<Numbers>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let sampler = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressW: D3D11_TEXTURE_ADDRESS_MIRROR,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let pixels = |name| -> Result<ID3D11PixelShader> { made(|s| device.CreatePixelShader(&compile(name, s!("ps_4_0"))?, None, Some(s))) };
            Ok(Card {
                film: CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?,
                factory: adapter.GetParent()?,
                numbers: made(|b| device.CreateBuffer(&buffer, None, Some(b)))?,
                corner: made(|s| device.CreateVertexShader(&compile(s!("corner"), s!("vs_4_0"))?, None, Some(s)))?,
                differ: pixels(s!("differ"))?,
                lens: pixels(s!("lens"))?,
                smooth: made(|s| device.CreateSamplerState(&sampler, Some(s)))?,
                count: made(|q| device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_OCCLUSION, MiscFlags: 0 }, Some(q)))?,
                context: context.ok_or(Error::empty())?,
                turns,
                device,
            })
        }
    }
    fn draw(&self, with: &ID3D11PixelShader, from: [Option<ID3D11ShaderResourceView>; 2], to: Option<&ID3D11RenderTargetView>, n: &Numbers) {
        let c = &self.context;
        unsafe {
            self.turns.Enter();
            c.UpdateSubresource(&self.numbers, 0, None, n as *const _ as _, 0, 0);
            // First where to: a picture that is still being painted on cannot be read.
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(Some(&[to.cloned()]), None);
            c.PSSetShaderResources(0, Some(&from));
            c.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.VSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.corner, None);
            c.PSSetShader(with, None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: n.size[0], Height: n.size[1], MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.Draw(4, 0);
            self.turns.Leave();
        }
    }
    fn view(&self, t: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
        made(|v| unsafe { self.device.CreateShaderResourceView(t, None, Some(v)) })
    }
    fn target(&self, t: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        made(|v| unsafe { self.device.CreateRenderTargetView(t, None, Some(v)) })
    }
}

/// The screen, and smaller and smaller ones for wider blur.
struct Frame {
    pixels: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

#[derive(Debug, PartialEq)]
enum Need {
    Nothing,
    Compare,
    Paint,
}
/// What glass in these places asks for. `touched` tells whether something may have changed behind it.
fn need(panes: &[Pane], drawn: &mut Vec<Pane>, touched: bool) -> Need {
    if panes.is_empty() {
        // Nobody looks behind it until it comes back, so it is painted then, even in the same place.
        drawn.clear();
    }
    if panes != &drawn[..] {
        Need::Paint
    } else if touched && !panes.is_empty() {
        Need::Compare
    } else {
        Need::Nothing
    }
}

/// One screen that is being filmed.
struct Stage {
    scene: Weak<Scene>,
    monitor: isize,
    window: isize,
    size: [f32; 2],
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// Frames say where they differ from the one before.
    regions: bool,
    swap: IDXGISwapChain1,
    /// A frame that made no difference to the glass, or not yet.
    next: Option<Direct3D11CaptureFrame>,
    /// The newest frame that did, and the one before it.
    frames: [Frame; 2],
    filmed: bool,
    /// The smaller ones are still those of an older frame.
    fresh: bool,
    drawn: Vec<Pane>,
    told: bool,
}

fn array(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

/// Whether our window is in what others film.
fn seen(window: isize, on: bool) -> Result<()> {
    unsafe { SetWindowDisplayAffinity(HWND(window as _), if on { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE }) }
}

fn meets(a: &Rect, b: &Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

impl Stage {
    fn new(card: &Card, s: &Arc<Scene>, bare: bool) -> Result<Stage> {
        unsafe {
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(HMONITOR(s.monitor as _))?;
            let size = item.Size()?;
            let (w, h) = (size.Width as u32, size.Height as u32);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = card.factory.CreateSwapChainForComposition(&card.device, &desc, None)?;
            let frame = || -> Result<Frame> {
                let d = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 6,
                    ArraySize: 1,
                    Format: FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                    ..Default::default()
                };
                let pixels = made(|t| card.device.CreateTexture2D(&d, None, Some(t)))?;
                Ok(Frame { view: card.view(&pixels)?, pixels })
            };
            let frames = [frame()?, frame()?];
            // One of them may be kept as `next`.
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&card.film, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            let g = Stage {
                scene: Arc::downgrade(s),
                monitor: s.monitor,
                window: s.window,
                size: [w as f32, h as f32],
                pool,
                session,
                regions: false,
                swap,
                next: None,
                frames,
                filmed: false,
                fresh: false,
                drawn: vec![],
                told: false,
            };
            g.film(s.bell, bare)
        }
    }
    fn film(mut self, bell: Bell, bare: bool) -> Result<Stage> {
        seen(self.window, bare)?;
        self.pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            bell.ring();
            Ok(())
        }))?;
        // Better no live glass than a yellow frame around the screen all day.
        let _ = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)?.join();
        self.session.SetIsBorderRequired(false)?;
        self.session.SetIsCursorCaptureEnabled(false)?;
        self.regions = self.session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly).is_ok();
        self.session.StartCapture()?;
        Ok(self)
    }
    /// Get the newest frame. Tells whether something may have changed behind the glass.
    fn take(&mut self, panes: &[Pane]) -> Result<bool> {
        let mut touched = false;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            touched |= !self.regions
                || f.DirtyRegions()?.into_iter().any(|r| panes.iter().any(|p| meets(&p.shape.rect.inset(-SPARE, -SPARE), &rect(r.X as f32, r.Y as f32, r.Width as f32, r.Height as f32))));
            if let Some(old) = self.next.replace(f) {
                old.Close()?;
            }
        }
        Ok(touched)
    }
    /// Look at the newest frame, and paint if that makes a difference. Tells whether it did. While
    /// `bare`, new frames show the glass itself, so it makes do with the last one before.
    fn step(&mut self, card: &Card, scene: &Scene, bare: bool) -> Result<bool> {
        // The one the compositor is about to show.
        let panes = scene.panes(Instant::now() + Duration::from_millis(16));
        let touched = !bare && self.take(&panes)?;
        let need = need(&panes, &mut self.drawn, touched);
        if need == Need::Nothing {
            return Ok(false);
        }
        if let Some(f) = self.next.take() {
            self.frames.swap(0, 1);
            unsafe {
                let t: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                card.context.CopySubresourceRegion(&self.frames[0].pixels, 0, 0, 0, 0, &t, 0, None);
            }
            f.Close()?;
            (self.filmed, self.fresh) = (true, true);
        }
        if !self.filmed || (need == Need::Compare && !self.differs(card, &panes)?) {
            return Ok(false);
        }
        self.paint(card, &panes)?;
        self.drawn = panes;
        Ok(true)
    }
    /// Whether anything behind the glass looks other than in the frame before.
    fn differs(&self, card: &Card, panes: &[Pane]) -> Result<bool> {
        unsafe {
            card.context.Begin(&card.count);
            for p in panes.iter().filter(|p| !p.card) {
                let n = Numbers { area: array(p.shape.rect.inset(-SPARE, -SPARE)), size: self.size, ..Default::default() };
                card.draw(&card.differ, self.frames.each_ref().map(|f| Some(f.view.clone())), None, &n);
            }
            card.context.End(&card.count);
            // Nothing is written until the graphics card has got that far.
            let mut n = u64::MAX;
            loop {
                card.context.GetData(&card.count, Some(&mut n as *mut _ as _), 8, 0)?;
                if n != u64::MAX {
                    return Ok(n > 0);
                }
                std::thread::sleep(Duration::from_micros(100));
            }
        }
    }
    fn paint(&mut self, card: &Card, panes: &[Pane]) -> Result<()> {
        unsafe {
            if std::mem::take(&mut self.fresh) {
                card.context.GenerateMips(&self.frames[0].view);
            }
            let to = card.target(&self.swap.GetBuffer(0)?)?;
            let [w, h] = self.size;
            let mut parts = vec![];
            // The spare part of one may lie on another, so with several each is painted once more without.
            let first = panes.iter().filter(|p| !p.card).map(|p| (SPARE, p));
            let again = panes.iter().filter(|_| panes.len() > 1).map(|p| (0.0, p));
            for (more, Pane { shape: s, look, .. }) in first.chain(again) {
                let n = Numbers {
                    area: array(s.rect.inset(-more, -more)),
                    glass: array(s.rect),
                    size: [w, h],
                    radius: s.radius.min(s.rect.w.min(s.rect.h) / 2.0),
                    bezel: look.bezel.min(s.rect.w.min(s.rect.h) / 2.0),
                    pull: look.pull,
                    blur: look.blur,
                    tone: look.tone,
                    ..Default::default()
                };
                card.draw(&card.lens, [Some(self.frames[0].view.clone()), None], Some(&to), &n);
            }
            for p in panes.iter().filter(|p| !p.card) {
                let area = p.shape.rect.inset(-SPARE, -SPARE);
                let r = RECT { left: area.x.max(0.0) as i32, top: area.y.max(0.0) as i32, right: area.right().min(w) as i32, bottom: area.bottom().min(h) as i32 };
                if r.left < r.right && r.top < r.bottom {
                    parts.push(r);
                }
            }
            // The very first picture has to be a whole one.
            let some = if self.told { &mut parts[..] } else { &mut [] };
            let how = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: some.len() as u32, pDirtyRects: some.as_mut_ptr(), ..Default::default() };
            self.swap.Present1(0, DXGI_PRESENT(0), &how).ok()
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = seen(self.window, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_that_comes_back_is_painted() {
        let pane = || vec![Pane { shape: crate::Shape { rect: rect(0.0, 0.0, 9.0, 9.0), radius: 2.0 }, look: Look { blur: 1.0, bezel: 1.0, pull: 1.0, tone: 0.0 }, card: false }];
        let mut drawn = vec![];
        assert_eq!(need(&pane(), &mut drawn, false), Need::Paint);
        drawn = pane();
        assert_eq!(need(&pane(), &mut drawn, false), Need::Nothing);
        assert_eq!(need(&pane(), &mut drawn, true), Need::Compare);
        assert_eq!(need(&[], &mut drawn, true), Need::Nothing);
        assert_eq!(need(&pane(), &mut drawn, false), Need::Paint);
    }
    /// A mistake in them would otherwise only show as glass that never comes alive.
    #[test]
    fn shaders_compile() {
        compile(s!("corner"), s!("vs_4_0")).unwrap();
        for name in [s!("differ"), s!("lens")] {
            compile(name, s!("ps_4_0")).unwrap();
        }
        assert_eq!(size_of::<Numbers>() % 16, 0);
    }
}
