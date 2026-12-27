//! Glass that bends what is really behind it. Windows films each screen without our own windows; a
//! thread of its own softens and bends that picture where there is glass, on the graphics card, and
//! puts it into a picture as large as the screen. The glass shows its part of that.
//!
//! Our windows are left out of the film, but it still delivers a new frame whenever they change. To
//! paint on every frame would therefore never end: we only do it when the glass has moved or the
//! pixels behind it are others than before.
use crate::glass::{Body, Pane, Part};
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
/// How far the rim bends what is behind it, in points. `lens.hlsl` has this number too.
const REACH: f32 = 78.0;
/// How strong the patch behind writing on the switcher is.
pub const UNDER: f32 = 0.3;

/// The finished picture of a screen, for `CreateCompositionSurfaceForSwapChain`.
pub struct Picture(pub IDXGISwapChain1);
// Swap chains may be used on any thread.
unsafe impl Send for Picture {}

type Tell = Box<dyn Fn(isize, Option<Picture>) + Send>;

/// The kinds of glass macOS 27 has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Make {
    /// The Dock.
    Dock,
    /// The app switcher: the same glass, cut out on its own.
    Switcher,
    /// A tile of Control Center.
    Tile,
    Menu,
    /// The same glass, but it stands higher.
    Dialog,
    /// A name above the Dock, with a tip that points at its icon.
    Label,
    Note,
    /// The field of Spotlight, and what is found with it. The writing on both is white in either mode.
    Field,
    Night,
}

/// How a piece of glass treats what is behind it. Lengths are in pixels. Pairs are for its upper and
/// lower edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub blur: f32,
    /// Share of the light from behind that gets through.
    pub light: [f32; 2],
    /// How much stronger colours get compared to that.
    pub colour: f32,
    /// Light of its own.
    pub own: [f32; 2],
    /// The line where the edge faces up or down, and the soft glow inside it.
    pub shine: f32,
    pub glow: f32,
    /// The dark line around it: everywhere, and on top of that at the sides.
    pub dark: [f32; 2],
    /// Height of the tip below it.
    pub tail: f32,
    /// Pixels in a point.
    pub unit: f32,
}

impl Make {
    /// The Dock, the switcher and the tiles are fitted to pictures of macOS 27 that show the same place
    /// with and without the glass. The others are clearer than there, as far as writing stays readable.
    /// Colours are weaker than there: a Mac makes them stronger than they are behind the glass.
    /// All that is so with `solid` at 0.5. At 0 glass is as clear as can be, at 1 almost solid.
    pub fn look(self, dark: bool, solid: f32, unit: f32) -> Look {
        let l = Look { blur: 4.0 * unit, light: [0.73; 2], colour: 1.25, own: [0.156; 2], shine: 0.0, glow: 0.05, dark: [0.0, 0.0], tail: 0.0, unit };
        let both = |light: f32, own: f32| ([light; 2], [own; 2]);
        let (light, own) = match (self, dark) {
            (Make::Dock | Make::Switcher, false) => both(0.73, 0.156),
            // There is no such picture of these two in dark mode, so this is a guess.
            (Make::Dock | Make::Switcher, true) => both(0.62, 0.10),
            // The same in both modes.
            (Make::Tile, _) => both(0.61, 0.127),
            (Make::Menu | Make::Dialog | Make::Label | Make::Note, false) => both(0.56, 0.41),
            (Make::Menu | Make::Dialog | Make::Label | Make::Note, true) => both(0.47, 0.07),
            (Make::Field, _) => ([0.42, 0.52], [0.02, 0.05]),
            (Make::Night, _) => ([0.46, 0.52], [0.04, 0.05]),
        };
        let l = Look { light, own, ..l };
        let l = match self {
            Make::Dock => l,
            Make::Switcher => Look { blur: 5.0 * unit, shine: 0.25, dark: [0.0, 0.45], ..l },
            Make::Tile => Look { shine: 0.42, glow: 0.148, dark: [0.0, 0.45], ..l },
            Make::Menu | Make::Dialog => Look { blur: 6.0 * unit, shine: 0.25, glow: 0.10, dark: [0.1, 0.35], ..l },
            Make::Label => Look { shine: 0.20, glow: 0.05, dark: [0.1, 0.2], tail: 6.2 * unit, ..l },
            Make::Note | Make::Field | Make::Night => Look { blur: 5.0 * unit, shine: 0.25, glow: 0.10, dark: [0.1, 0.35], ..l },
        };
        let (light, own, blur, colour) = match (self, dark) {
            (Make::Dock, _) if solid < 0.5 => (0.94, 0.01, 0.1, 1.0),
            (Make::Tile, _) if solid < 0.5 => (0.72, 0.015, 0.1, 1.0),
            // Any clearer, and writing could not be read over the worst that may be behind it.
            (Make::Switcher, false) if solid < 0.5 => (0.85, 0.10, 0.5, 1.0),
            (Make::Switcher, true) if solid < 0.5 => (0.74, 0.03, 0.5, 1.0),
            (Make::Field | Make::Night, _) if solid < 0.5 => (0.56, 0.0, 0.5, 1.0),
            (_, false) if solid < 0.5 => (0.61, 0.37, 0.5, 1.0),
            (_, true) if solid < 0.5 => (0.50, 0.03, 0.5, 1.0),
            (Make::Tile, _) => (0.08, 0.17, 1.0, l.colour),
            (Make::Field | Make::Night, _) => (0.08, 0.10, 1.0, l.colour),
            // The Recycle Bin is white.
            (Make::Dock | Make::Switcher, false) => (0.08, 0.70, 1.0, l.colour),
            (_, false) => (0.08, 0.90, 1.0, l.colour),
            (_, true) => (0.08, 0.13, 1.0, l.colour),
        };
        let far = (2.0 * solid - 1.0).abs().min(1.0);
        let to = |from: f32, end: f32| from + (end - from) * far;
        Look { light: l.light.map(|v| to(v, light)), own: l.own.map(|v| to(v, own)), blur: to(l.blur, l.blur * blur), colour: to(l.colour, colour), ..l }
    }
    pub fn shade(self, unit: f32) -> Shade {
        let (blur, black, drop, grow) = match self {
            // Dims everything around the tiles.
            Make::Tile => (48.0, 0.098, 0.0, 41.0),
            Make::Dock | Make::Menu => (9.0, 0.22, 4.0, 0.0),
            Make::Label => (5.0, 0.12, 2.0, 0.0),
            Make::Switcher => (20.0, 0.10, 6.0, 0.0),
            Make::Note => (36.0, 0.25, 4.0, 0.0),
            Make::Dialog | Make::Field | Make::Night => (21.0, 0.38, 21.0, 0.0),
        };
        Shade { blur: blur * unit, black, drop: drop * unit, grow: grow * unit }
    }
}

/// The shadow of glass that stands `apart`, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub blur: f32,
    pub black: f32,
    /// How far it lies below what throws it, and how much larger it is on every side.
    pub drop: f32,
    pub grow: f32,
}
impl Shade {
    fn cast(&self, by: Rect) -> Rect {
        by.inset(-self.grow, -self.grow).offset(0.0, self.drop)
    }
    /// As far as anything can be seen of it, and of what throws it.
    pub(crate) fn area(&self, by: Rect) -> Rect {
        self.cast(by).inset(-2.8 * self.blur, -2.8 * self.blur)
    }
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
    power: f32,
    light: [f32; 2],
    own: [f32; 2],
    dark: [f32; 2],
    shine: f32,
    glow: f32,
    colour: f32,
    blur: f32,
    tail: f32,
    unit: f32,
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
    card: ID3D11PixelShader,
    shade: ID3D11PixelShader,
    /// Shadows and soft edges lie on what is there already.
    over: ID3D11BlendState,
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
            let mut over = D3D11_BLEND_DESC::default();
            over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let pixels = |name| -> Result<ID3D11PixelShader> { made(|s| device.CreatePixelShader(&compile(name, s!("ps_4_0"))?, None, Some(s))) };
            Ok(Card {
                film: CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?,
                factory: adapter.GetParent()?,
                numbers: made(|b| device.CreateBuffer(&buffer, None, Some(b)))?,
                corner: made(|s| device.CreateVertexShader(&compile(s!("corner"), s!("vs_4_0"))?, None, Some(s)))?,
                differ: pixels(s!("differ"))?,
                lens: pixels(s!("lens"))?,
                card: pixels(s!("card"))?,
                shade: pixels(s!("shade"))?,
                over: made(|b| device.CreateBlendState(&over, Some(b)))?,
                smooth: made(|s| device.CreateSamplerState(&sampler, Some(s)))?,
                count: made(|q| device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_OCCLUSION, MiscFlags: 0 }, Some(q)))?,
                context: context.ok_or(Error::empty())?,
                turns,
                device,
            })
        }
    }
    fn draw(&self, with: &ID3D11PixelShader, over: bool, from: [Option<ID3D11ShaderResourceView>; 2], to: Option<&ID3D11RenderTargetView>, n: &Numbers) {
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
            c.OMSetBlendState(over.then_some(&self.over), None, u32::MAX);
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
impl Pane {
    /// All that is painted for it.
    fn area(&self) -> Rect {
        let r = self.shape.rect;
        match self.part {
            Part::Lens(_) => r.inset(-SPARE, -SPARE),
            Part::Card(l) => {
                let r = r.inset(-l.unit - 1.0, -l.unit - 1.0);
                Rect { h: r.h + l.tail, ..r }
            }
            Part::Shade(s) => s.area(r),
        }
    }
    /// Where it matters what is behind it.
    fn behind(&self) -> Option<Rect> {
        let (least, l) = match self.part {
            Part::Lens(l) => (SPARE, l),
            Part::Card(l) => (0.0, l),
            Part::Shade(_) => return None,
        };
        let r = self.shape.rect;
        // Thin glass shows on one side what is beyond the other.
        let over = |side: f32| ((REACH * l.unit - side).max(0.0) + 2.0 * l.blur).max(least);
        Some(r.inset(-over(r.w), -over(r.h) - l.tail))
    }
    fn numbers(&self, area: Rect, size: [f32; 2]) -> Numbers {
        let s = &self.shape;
        let most = s.rect.w.min(s.rect.h) / 2.0;
        let round = s.radius.min(most);
        let l = match self.part {
            Part::Lens(l) | Part::Card(l) => l,
            Part::Shade(s) => return Numbers { area: array(area), glass: array(s.cast(self.shape.rect)), size, light: [s.black; 2], blur: s.blur, ..Default::default() },
        };
        // Apple's corners start to bend earlier than a circle that is as round in its middle.
        let radius = if matches!(self.part, Part::Card(_)) { (round * 1.285).min(most) } else { round };
        let power = -1.0 / (1.0 - 0.2929 * round / radius.max(1.0)).log2();
        let Look { blur, light, colour, own, shine, glow, dark, tail, unit } = l;
        Numbers { area: array(area), glass: array(s.rect), size, radius, power, light, own, dark, shine, glow, colour, blur, tail, unit }
    }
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
    /// The shadows in the picture. Where they no longer are, they have to be taken out.
    shades: Vec<Pane>,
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
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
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
                shades: vec![],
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
            touched |= !self.regions || f.DirtyRegions()?.into_iter().any(|r| panes.iter().filter_map(Pane::behind).any(|p| meets(&p, &rect(r.X as f32, r.Y as f32, r.Width as f32, r.Height as f32))));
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
            for r in panes.iter().filter_map(Pane::behind) {
                let n = Numbers { area: array(r), size: self.size, ..Default::default() };
                card.draw(&card.differ, false, self.frames.each_ref().map(|f| Some(f.view.clone())), None, &n);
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
            let put = |with, over, area: Rect, p: &Pane| card.draw(with, over, [Some(self.frames[0].view.clone()), None], Some(&to), &p.numbers(area, [w, h]));
            let all = |of: fn(&Part) -> bool| panes.iter().filter(move |p| of(&p.part));
            let lenses = || all(|p| matches!(p, Part::Lens(_)));
            let shades = || all(|p| matches!(p, Part::Shade(_)));
            lenses().for_each(|p| put(&card.lens, false, p.area(), p));
            let gone: Vec<Pane> = self.shades.iter().filter(|p| !panes.contains(p)).copied().collect();
            // Where a shadow was or is going to be, what was there before has to go.
            for p in gone.iter().chain(shades()) {
                let nothing = Pane { part: Part::Shade(Shade { blur: 1.0, black: 0.0, drop: 0.0, grow: 0.0 }), ..*p };
                put(&card.shade, false, p.area(), &nothing);
            }
            // The spare part of one may lie on another, so with several each is painted once more without.
            lenses().filter(|_| panes.len() > 1 || !gone.is_empty()).for_each(|p| put(&card.lens, false, p.shape.rect, p));
            shades().for_each(|p| put(&card.shade, true, p.area(), p));
            all(|p| matches!(p, Part::Card(_))).for_each(|p| put(&card.card, true, p.area(), p));
            for p in gone.iter().chain(lenses()).chain(shades()) {
                let area = p.area();
                let r = RECT { left: area.x.max(0.0) as i32, top: area.y.max(0.0) as i32, right: area.right().min(w) as i32, bottom: area.bottom().min(h) as i32 };
                if r.left < r.right && r.top < r.bottom {
                    parts.push(r);
                }
            }
            self.shades = shades().copied().collect();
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
        let pane = || vec![Pane { shape: crate::Shape { rect: rect(0.0, 0.0, 9.0, 9.0), radius: 2.0 }, part: Part::Lens(Make::Dock.look(false, 0.5, 1.0)) }];
        let mut drawn = vec![];
        assert_eq!(need(&pane(), &mut drawn, false), Need::Paint);
        drawn = pane();
        assert_eq!(need(&pane(), &mut drawn, false), Need::Nothing);
        assert_eq!(need(&pane(), &mut drawn, true), Need::Compare);
        assert_eq!(need(&[], &mut drawn, true), Need::Nothing);
        assert_eq!(need(&pane(), &mut drawn, false), Need::Paint);
    }
    #[test]
    fn thin_glass_watches_all_it_shows() {
        let l = Make::Label.look(false, 0.5, 2.0);
        let pane = Pane { shape: crate::Shape { rect: rect(100.0, 500.0, 400.0, 52.0), radius: 26.0 }, part: Part::Card(l) };
        let r = pane.behind().unwrap();
        assert!(r.y <= 552.0 - 2.0 * REACH && r.bottom() >= 500.0 + 2.0 * REACH);
        assert!(r.x > 50.0);
    }
    const ALL: [Make; 9] = [Make::Dock, Make::Switcher, Make::Tile, Make::Menu, Make::Dialog, Make::Label, Make::Note, Make::Field, Make::Night];
    /// Clear enough to see what is behind it unless it was made solid, and always readable over the
    /// worst of that.
    #[test]
    fn no_glass_is_dense() {
        use Make::*;
        let linear = |v: f32| ((v + 0.055) / 1.055).powf(2.4) + 0.05;
        for (dark, step) in [false, true].into_iter().flat_map(|d| (0..=20).map(move |n| (d, n))) {
            let solid = step as f32 / 20.0;
            for make in ALL {
                let l = make.look(dark, solid, 1.0);
                for (light, own) in l.light.into_iter().zip(l.own) {
                    assert!(solid > 0.5 || light >= 0.4 && own <= 0.42 && l.blur <= 6.0, "{make:?} {dark} {solid} {l:?}");
                    assert!(light + own <= 1.0, "{make:?} {dark} {solid} loses what is bright behind it");
                    assert!(light * l.colour < 0.95, "{make:?} {dark} {solid} is more colourful than what is behind it");
                    // Writing is black or white at .9, and pure white on Spotlight. Tiles are as light as on a Mac.
                    let contrast = match make {
                        Menu | Dialog | Label | Note if !dark => linear(own) / linear(own * 0.1),
                        Menu | Dialog | Label | Note => linear(0.9 + 0.1 * (light + own)) / linear(light + own),
                        Field | Night => linear(1.0) / linear(light + own),
                        Switcher if !dark => {
                            let b = own * (1.0 - UNDER) + UNDER;
                            linear(b) / linear(b * 0.1)
                        }
                        Switcher => {
                            let b = (light + own) * (1.0 - UNDER);
                            linear(0.9 + 0.1 * b) / linear(b)
                        }
                        _ => 9.0,
                    };
                    assert!(contrast >= 3.0, "{make:?} {dark} {solid} {contrast}");
                }
            }
        }
    }
    #[test]
    fn glass_goes_from_clear_to_solid() {
        for (dark, make) in [false, true].into_iter().flat_map(|d| ALL.map(|m| (d, m))) {
            let at = |solid: f32| make.look(dark, solid, 1.0);
            let who = format!("{make:?} {dark}");
            for i in 0..2 {
                let [light, own] = [|l: Look, i: usize| l.light[i], |l: Look, i: usize| l.own[i]].map(|f| [0.0, 0.25, 0.5, 0.75, 1.0].map(|s| f(at(s), i)));
                assert!(light.is_sorted_by(|a, b| a > b) && own.is_sorted_by(|a, b| a < b), "{who} {light:?} {own:?}");
                assert!(light[4] <= 0.1, "{who} is not solid");
                // Tiles have white writing in both modes, so they may not get brighter over white.
                assert!(make != Make::Tile || light[0] + own[0] <= light[2] + own[2], "{who}");
            }
            assert!(at(0.0).blur <= at(0.5).blur * 0.7, "{who} is as soft as ever");
            assert_eq!((at(-3.0), at(9.0)), (at(0.0), at(1.0)));
        }
        let l = Make::Dock.look(false, 0.0, 1.0);
        assert!(l.light[0] >= 0.9 && l.own[0] <= 0.03 && l.blur <= 0.5, "{l:?}");
        // The Recycle Bin is white.
        let l = Make::Dock.look(false, 1.0, 1.0);
        assert!(l.light[0] + l.own[0] <= 0.8, "{l:?}");
        // What was fitted to macOS stays where it was.
        let l = Make::Dock.look(false, 0.5, 1.0);
        assert_eq!((l.light, l.own, l.blur, l.colour), ([0.73; 2], [0.156; 2], 4.0, 1.25));
        let l = Make::Field.look(true, 0.5, 2.0);
        assert_eq!((l.light, l.own, l.blur, l.colour), ([0.42, 0.52], [0.02, 0.05], 10.0, 1.25));
    }
    /// A mistake in them would otherwise only show as glass that never comes alive.
    #[test]
    fn shaders_compile() {
        compile(s!("corner"), s!("vs_4_0")).unwrap();
        for name in [s!("differ"), s!("lens"), s!("card"), s!("shade")] {
            compile(name, s!("ps_4_0")).unwrap();
        }
        assert_eq!(size_of::<Numbers>() % 16, 0);
    }
}
