//! Lo común a todas las piezas: ventanas, dibujo en texturas y superficies.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    mem::ManuallyDrop,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use slopuify::{
    desktop, session, snapshot, taskbar,
    theme::{Align, Edge, Enter, Material, Rgb, Rgba, Shadow, Side, Surface, TextStyle},
};

use super::{apps::Pixels, drop};
use windows::{
    Foundation::{Size, TimeSpan},
    Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat},
    System::DispatcherQueueController,
    UI::{
        Color,
        Composition::{Desktop::DesktopWindowTarget, *},
    },
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            DirectWrite::*,
            Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
            Imaging::*,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            WinRT::{Composition::*, *},
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Shell::{
                ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_REMOVE, ABM_SETPOS,
                APPBARDATA, SHAppBarMessage, SHCreateMemStream,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Interface, Result, w},
};
use windows_numerics::{Matrix3x2, Vector2, Vector3};

pub const fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}
pub fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { x, y, z: 0.0 }
}
pub fn opaque(c: Rgb) -> Color {
    Color {
        A: 255,
        R: c.r,
        G: c.g,
        B: c.b,
    }
}

/// Contorno irregular alrededor de un centro, como cortado con tijera.
pub fn blob(cx: f32, cy: f32, r: f32, outline: &[f32]) -> Vec<Vector2> {
    let n = outline.len() as f32;
    outline
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let a = i as f32 / n * std::f32::consts::TAU;
            v2(cx + r * k * a.cos(), cy + r * k * a.sin())
        })
        .collect()
}

/// Corners of a `polygon` layer in pixels, measured from its reference point. Both axes use
/// the screen height, so the figure keeps its proportions on any monitor.
pub fn figure(p: &slopuify::theme::Polygon, height: f32) -> Vec<Vector2> {
    p.points
        .iter()
        .map(|[x, y]| v2(x * height, y * height))
        .collect()
}

/// Lo que nos cuenta Windows. `wndproc` solo apunta; el bucle principal actúa. Así
/// Windows nunca nos llama en mitad de un cambio.
#[derive(Clone, Copy, PartialEq)]
pub enum Event {
    DockMove(f32, f32),
    DockLeave,
    DockPress(f32, f32),
    DockRelease(f32, f32),
    DockCancel,
    /// Clic en una zona que no es la balda.
    Tap(f32, f32),
    /// The mouse is over a button of this card, measured from its window's corner.
    CardMove(HWND, f32, f32),
    CardLeave(HWND),
    CardTap(HWND, f32, f32),
    /// The song has changed, or whether it plays.
    Media,
    /// Time to move the sound waves.
    Wave,
    /// Si caería en la papelera, en vez de anclarse.
    DragOver(f32, f32, bool),
    DragLeave,
    Dropped,
    /// La lista de apps ha cambiado desde fuera.
    Reload,
    /// Ha cambiado la pantalla o se ha reiniciado el Explorador.
    Display,
    ShellBack,
    Menu,
    /// Montar el siguiente tema de la lista.
    Swap,
    /// Montar el tema que espera en `take_wanted`.
    Open,
    Second,
    Foreground,
    /// Windows ya tiene los colores del encargo con ese número.
    Themed(usize),
    /// Han cambiado los ajustes del tema puesto.
    Settings,
    /// Clic en la lupa del dock.
    ToggleSearch,
    /// Mirar dónde está el buscador de Windows.
    Search,
    /// Mirar si el dock tiene una ventana detrás.
    Behind,
    /// Mirar cómo está la papelera.
    Bin,
    /// Enseñar las opciones de apagado.
    Power,
    Quit,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}
pub fn push(e: Event) {
    EVENTS.with_borrow_mut(|q| q.push_back(e));
}
pub fn next_event() -> Option<Event> {
    EVENTS.with_borrow_mut(|q| q.pop_front())
}

thread_local! {
    static WANTED: Cell<Option<PathBuf>> = const { Cell::new(None) };
}
/// Pide montar un tema. Si se piden varios seguidos, solo cuenta el último.
pub fn want(file: PathBuf) {
    WANTED.set(Some(file));
    push(Event::Open);
}
pub fn take_wanted() -> Option<PathBuf> {
    WANTED.take()
}

/// Lo primero de cada proceso con ventanas: píxeles reales, y una cola en este hilo para
/// el compositor.
pub fn start_thread() -> Result<DispatcherQueueController> {
    // SAFETY: arranque estándar, antes de crear ninguna ventana.
    unsafe {
        // Si no, Windows estira la imagen y sale borrosa.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })
    }
}

/// `ESCENA_PRUEBA=1`: dibuja fuera de la pantalla y no toca Windows, para revisar el
/// aspecto sin molestar a quien esté usando el PC.
pub fn offscreen() -> bool {
    static TEST: LazyLock<bool> = LazyLock::new(|| std::env::var_os("ESCENA_PRUEBA").is_some());
    *TEST
}

/// Papel de cada ventana; se guarda en la propia ventana.
#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    /// Se ve pero los clics la atraviesan.
    Ghost = 1,
    /// Invisible: recibe el ratón del dock.
    DockInput,
    /// Se puede arrastrar.
    Widget,
    /// A card with buttons that stays put.
    Board,
    Plain,
    /// Nunca se ve: recibe el temporizador y los avisos, y sobrevive a las escenas.
    Control,
    /// Invisible: recibe clics sueltos.
    Tap,
}

const DISPLAY_TIMER: usize = 2;
/// Mientras el buscador de Windows está abierto.
pub const SEARCH_TIMER: usize = 3;
/// Mientras haya que saber si el dock tiene una ventana detrás.
pub const BEHIND_TIMER: usize = 4;
/// While a sound wave moves.
pub const WAVE_TIMER: usize = 5;
/// Aviso de Windows: el Explorador ha arrancado y hay una barra de tareas nueva.
static SHELL_BACK: LazyLock<u32> =
    // SAFETY: texto estático.
    LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

pub const WM_THEMED: u32 = WM_APP + 2;
/// Solo para pruebas: cambiar de escena sin abrir el menú.
pub const WM_SWAP: u32 = WM_APP + 3;
pub const WM_MEDIA: u32 = WM_APP + 7;

thread_local! {
    /// Ventanas de la escena actual y si reservan hueco en la pantalla.
    static WINDOWS: RefCell<Vec<(HWND, bool)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Where each card has something to press, in pixels from its window's corner.
    static ZONES: RefCell<HashMap<isize, Vec<RECT>>> = RefCell::default();
}

pub fn set_zones(hwnd: HWND, zones: Vec<RECT>) {
    ZONES.with_borrow_mut(|all| all.insert(hwnd.0 as isize, zones));
}

/// Whether there is something to press at that point of the card.
fn pressable(hwnd: HWND, x: f32, y: f32) -> bool {
    ZONES.with_borrow(|all| {
        all.get(&(hwnd.0 as isize))
            .is_some_and(|zones| zones.iter().any(|z| contains(z, x, y)))
    })
}

pub fn contains(r: &RECT, x: f32, y: f32) -> bool {
    (r.left as f32..r.right as f32).contains(&x) && (r.top as f32..r.bottom as f32).contains(&y)
}

/// Cierra todo lo que se ve de la escena actual.
pub fn destroy_windows() {
    destroy(retire_windows(None));
}

/// Aparta las ventanas de la escena sin cerrarlas: se siguen viendo mientras se monta la
/// que las sustituye, pero ya no reservan hueco. `keep` se queda en la lista.
pub fn retire_windows(keep: Option<HWND>) -> Vec<HWND> {
    let (kept, old): (Vec<_>, Vec<_>) = WINDOWS.take().into_iter().partition(|w| Some(w.0) == keep);
    WINDOWS.set(kept);
    for (hwnd, reserved) in &old {
        if *reserved {
            // SAFETY: ventana de este hilo, todavía viva.
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut appbar(*hwnd)) };
        }
    }
    old.into_iter().map(|w| w.0).collect()
}

pub fn destroy(windows: Vec<HWND>) {
    for hwnd in windows {
        drop::forget(hwnd);
        ZONES.with_borrow_mut(|all| all.remove(&(hwnd.0 as isize)));
        // SAFETY: ventanas creadas en este hilo y retiradas ya de la lista.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

/// Atiende los mensajes pendientes sin esperar a que lleguen más.
pub fn pump() {
    // SAFETY: bucle de mensajes estándar.
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn show_window(hwnd: HWND, visible: bool) {
    // SAFETY: un hwnd caducado solo hace fallar la llamada.
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

/// Por detrás de todas las ventanas, pero delante de lo que se mande atrás después.
pub fn to_back(hwnd: HWND) -> Result<()> {
    // SAFETY: ventana de este hilo.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

fn appbar(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

/// Mecanismo oficial de Windows para barras: las ventanas maximizadas respetan el hueco.
pub fn reserve(hwnd: HWND, edge: Side, area: RECT) {
    if offscreen() {
        return;
    }
    let mut data = appbar(hwnd);
    data.uCallbackMessage = WM_APP + 9;
    data.uEdge = match edge {
        Side::Left => ABE_LEFT,
        Side::Right => ABE_RIGHT,
        Side::Top => ABE_TOP,
        Side::Bottom => ABE_BOTTOM,
    };
    data.rc = area;
    // SAFETY: `data` está completo y vive durante las llamadas.
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut data);
        SHAppBarMessage(ABM_SETPOS, &mut data);
    }
    WINDOWS.with_borrow_mut(|list| {
        for w in list.iter_mut().filter(|w| w.0 == hwnd) {
            w.1 = true;
        }
    });
}

pub fn create_window(role: Role, r: RECT, topmost: bool) -> Result<HWND> {
    let class = session::CLASS;
    // SAFETY: la clase es estática; registrarla dos veces solo falla sin efectos.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        });
        let mut ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if topmost {
            ex |= WS_EX_TOPMOST;
        }
        if role == Role::Ghost {
            ex |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
        }
        let hwnd = CreateWindowExW(
            ex,
            class,
            if role == Role::Control {
                session::title()
            } else {
                w!("Slopuify escena")
            },
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, role as isize);
        if role != Role::Control {
            WINDOWS.with_borrow_mut(|list| list.push((hwnd, false)));
        }
        if role == Role::Ghost {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        }
        if role == Role::DockInput {
            drop::listen(hwnd)?;
        }
        let on = BOOL::from(true);
        DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), 4)?;
        Ok(hwnd)
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    // SAFETY: hwnd es válido durante la llamada.
    unsafe {
        let role = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        let card = role == Role::Widget as isize || role == Role::Board as isize;
        match msg {
            WM_NCHITTEST if card => {
                let (left, top) = corner(hwnd);
                return LRESULT(if pressable(hwnd, x - left, y - top) {
                    HTCLIENT as isize
                } else if role == Role::Widget as isize {
                    HTCAPTION as isize
                } else {
                    HTTRANSPARENT as isize
                });
            }
            WM_SETCURSOR if card && (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                SetCursor(LoadCursorW(None, IDC_HAND).ok());
                return LRESULT(1);
            }
            WM_MOUSEMOVE if card => {
                follow(hwnd);
                push(Event::CardMove(hwnd, x, y));
            }
            WM_MOUSELEAVE if card => push(Event::CardLeave(hwnd)),
            WM_LBUTTONUP if card => push(Event::CardTap(hwnd, x, y)),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE if role == Role::DockInput as isize => {
                follow(hwnd);
                let (left, top) = corner(hwnd);
                push(Event::DockMove(x + left, y + top));
            }
            WM_MOUSELEAVE => push(Event::DockLeave),
            WM_LBUTTONDOWN if role == Role::DockInput as isize => {
                // Así el arrastre sigue llegando aunque el ratón salga de la ventana.
                if !offscreen() {
                    SetCapture(hwnd);
                }
                let (left, top) = corner(hwnd);
                push(Event::DockPress(x + left, y + top));
            }
            WM_LBUTTONUP if role == Role::DockInput as isize => {
                let (left, top) = corner(hwnd);
                push(Event::DockRelease(x + left, y + top));
                let _ = ReleaseCapture();
            }
            WM_CAPTURECHANGED => push(Event::DockCancel),
            WM_LBUTTONUP if role == Role::Tap as isize => {
                let (left, top) = corner(hwnd);
                push(Event::Tap(x + left, y + top));
            }
            WM_RBUTTONUP if role == Role::DockInput as isize || role == Role::Tap as isize => {
                push(Event::Menu)
            }
            WM_SWAP => push(Event::Swap),
            WM_COPYDATA if role == Role::Control as isize => {
                let data = &*(lp.0 as *const COPYDATASTRUCT);
                if data.dwData != session::OPEN_THEME || data.lpData.is_null() {
                    return LRESULT(0);
                }
                // Byte a byte: nadie garantiza que venga alineado.
                let bytes =
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
                let path: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect();
                want(std::ffi::OsString::from_wide(&path).into());
                return LRESULT(1);
            }
            // Windows se apaga y no espera al bucle principal: se restaura aquí mismo.
            WM_ENDSESSION if role == Role::Control as isize && wp.0 != 0 => {
                if !offscreen() {
                    desktop::show_icons(true);
                    let _ = taskbar::restore();
                    if snapshot::is_active() {
                        let _ = snapshot::restore();
                    }
                }
                push(Event::Quit);
            }
            WM_CLOSE => push(Event::Quit),
            WM_TIMER if wp.0 == DISPLAY_TIMER => {
                let _ = KillTimer(Some(hwnd), DISPLAY_TIMER);
                push(Event::Display);
            }
            WM_TIMER if wp.0 == SEARCH_TIMER => push(Event::Search),
            WM_TIMER if wp.0 == BEHIND_TIMER => push(Event::Behind),
            WM_TIMER if wp.0 == WAVE_TIMER => push(Event::Wave),
            WM_TIMER => push(Event::Second),
            session::WM_RELOAD => push(Event::Reload),
            // Llegan varios seguidos: se espera a que la pantalla se asiente.
            WM_DISPLAYCHANGE if role == Role::Control as isize => {
                SetTimer(Some(hwnd), DISPLAY_TIMER, 700, None);
            }
            _ if msg == *SHELL_BACK && role == Role::Control as isize => push(Event::ShellBack),
            WM_THEMED => push(Event::Themed(wp.0)),
            WM_MEDIA => push(Event::Media),
            session::WM_SETTINGS => push(Event::Settings),
            session::WM_BIN => push(Event::Bin),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}

/// Asks Windows to say when the mouse leaves this window.
fn follow(hwnd: HWND) {
    if offscreen() {
        return;
    }
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `track` is complete.
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

fn corner(hwnd: HWND) -> (f32, f32) {
    let mut r = RECT::default();
    // SAFETY: `r` es un RECT válido.
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    (r.left as f32, r.top as f32)
}

/// Todo lo necesario para crear visuales y pintar en ellos.
pub struct Ui {
    pub c: Compositor,
    pub scale: f32,
    /// La tipografía del tema, para los textos que no dicen otra.
    pub font: String,
    d2d: ID2D1Device,
    text: IDWriteFactory,
    graphics: CompositionGraphicsDevice,
}

impl Ui {
    pub fn new(c: Compositor, scale: f32) -> Result<Self> {
        // SAFETY: llamadas de creación estándar; los punteros de salida son locales.
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let dxgi: IDXGIDevice = d3d.expect("dispositivo creado").cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let graphics = c.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&d2d)?;
            let text = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                c,
                scale,
                font: String::new(),
                d2d,
                text,
                graphics,
            })
        }
    }

    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn attach(&self, hwnd: HWND, root: &ContainerVisual) -> Result<DesktopWindowTarget> {
        let interop: ICompositorDesktopInterop = self.c.cast()?;
        // SAFETY: hwnd es de este hilo.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
        target.SetRoot(root)?;
        Ok(target)
    }

    pub fn solid(&self, w: f32, h: f32, c: Color) -> Result<SpriteVisual> {
        let v = self.c.CreateSpriteVisual()?;
        v.SetSize(v2(w, h))?;
        v.SetBrush(&self.c.CreateColorBrushWithColor(c)?)?;
        Ok(v)
    }

    /// Un `<canvas>`: visual con textura propia. El tamaño va en píxeles reales.
    pub fn canvas(&self, w: f32, h: f32) -> Result<Canvas> {
        let surface = self.graphics.CreateDrawingSurface(
            Size {
                Width: w,
                Height: h,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let visual = self.c.CreateSpriteVisual()?;
        visual.SetSize(v2(w, h))?;
        visual.SetBrush(&self.c.CreateSurfaceBrushWithSurface(&surface)?)?;
        Ok(Canvas { visual, surface })
    }

    /// Un trozo de una textura como visual aparte: lo que se pinte después en ella se ve
    /// también en él.
    pub fn slice(&self, canvas: &Canvas, at: Vector2, size: Vector2) -> Result<SpriteVisual> {
        let brush = self.c.CreateSurfaceBrushWithSurface(&canvas.surface)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        brush.SetOffset(v2(-at.x, -at.y))?;
        let visual = self.c.CreateSpriteVisual()?;
        visual.SetSize(size)?;
        visual.SetOffset(v3(at.x, at.y))?;
        visual.SetBrush(&brush)?;
        Ok(visual)
    }

    pub fn draw(&self, canvas: &Canvas, f: impl FnOnce(&Pen) -> Result<()>) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = canvas.surface.cast()?;
        let mut origin = POINT::default();
        // SAFETY: cada BeginDraw va seguido de su EndDraw, aunque el dibujo falle.
        unsafe {
            let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut origin)?;
            dc.SetTransform(&Matrix3x2::translation(origin.x as f32, origin.y as f32));
            dc.Clear(None);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let result = f(&Pen {
                dc: &dc,
                text: &self.text,
                d2d: &self.d2d,
                font: &self.font,
                scale: self.scale,
                base: Matrix3x2::translation(origin.x as f32, origin.y as f32),
            });
            interop.EndDraw()?;
            result
        }
    }

    /// Como `draw`, pero en un archivo PNG.
    pub fn save(
        &self,
        size: Vector2,
        file: &Path,
        f: impl FnOnce(&Pen) -> Result<()>,
    ) -> Result<()> {
        let (w, h) = (size.x as u32, size.y as u32);
        // SAFETY: todo sale del mismo dispositivo, y los píxeles se copian antes de soltarlos.
        unsafe {
            let dc = self
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let bitmap = |options| {
                let like = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: options,
                    ..Default::default()
                };
                let size = D2D_SIZE_U {
                    width: w,
                    height: h,
                };
                dc.CreateBitmap(size, None, 0, &like)
            };
            let canvas = bitmap(D2D1_BITMAP_OPTIONS_TARGET)?;
            dc.SetTarget(&canvas);
            dc.BeginDraw();
            dc.Clear(Some(&color_f(opaque(Rgb::new(0, 0, 0)))));
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let drawn = f(&Pen {
                dc: &dc,
                text: &self.text,
                d2d: &self.d2d,
                font: &self.font,
                scale: self.scale,
                base: Matrix3x2::identity(),
            });
            dc.EndDraw(None, None)?;
            drawn?;

            let copy = bitmap(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
            copy.CopyFromBitmap(None, &canvas, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let pixels = std::slice::from_raw_parts(map.bits, (map.pitch * h) as usize).to_vec();
            copy.Unmap()?;

            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut page = None;
            encoder.CreateNewFrame(&mut page, std::ptr::null_mut())?;
            let page = page.expect("fotograma creado");
            page.Initialize(None)?;
            page.SetSize(w, h)?;
            // Sin transparencia: el fondo del tema lo cubre todo.
            page.SetPixelFormat(&mut { GUID_WICPixelFormat32bppBGR })?;
            let line =
                wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, map.pitch, &pixels)?;
            page.WriteSource(&line, std::ptr::null())?;
            page.Commit()?;
            encoder.Commit()
        }
    }

    /// Anchura de un texto en píxeles reales.
    pub fn measure(&self, s: &str, style: &TextStyle) -> Result<f32> {
        width(&text_layout(&self.text, s, style, &self.font, self.scale)?)
    }

    /// Coloca una pieza en `to`, con la entrada que pida el tema.
    pub fn enter(&self, visual: &Visual, to: Vector3, enter: Option<&Enter>) -> Result<()> {
        visual.SetOffset(to)?;
        let Some(enter) = enter else {
            return Ok(());
        };
        let delay = enter.delay as u64;
        let Some(side) = enter.from else {
            return self.fade_in(visual, delay, 700);
        };
        let far = self.px(enter.distance);
        let (x, y) = match side {
            Side::Left => (-far, 0.0),
            Side::Right => (far, 0.0),
            Side::Top => (0.0, -far),
            Side::Bottom => (0.0, far),
        };
        // Se pasa un poco del destino y vuelve, como un muelle.
        let ease = self
            .c
            .CreateCubicBezierEasingFunction(v2(0.2, 1.35), v2(0.35, 1.0))?;
        let slide = self.c.CreateVector3KeyFrameAnimation()?;
        slide.InsertKeyFrame(0.0, v3(to.x + x, to.y + y))?;
        slide.InsertKeyFrameWithEasingFunction(1.0, to, &ease)?;
        slide.SetDuration(ms(850))?;
        slide.SetDelayTime(ms(delay))?;
        slide.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
        visual.StartAnimation(&HSTRING::from("Offset"), &slide)?;
        self.fade_in(visual, delay, 450)
    }

    /// Ritmo de los vaivenes del fondo: arranca y frena despacio.
    pub fn sway(&self) -> Result<CubicBezierEasingFunction> {
        self.c
            .CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))
    }

    pub fn fade_in(&self, visual: &Visual, delay: u64, length: u64) -> Result<()> {
        let fade = self.c.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(0.0, 0.0)?;
        fade.InsertKeyFrame(1.0, 1.0)?;
        fade.SetDuration(ms(length))?;
        fade.SetDelayTime(ms(delay))?;
        fade.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
        visual.StartAnimation(&HSTRING::from("Opacity"), &fade)
    }

    fn gradient(&self, top: Color, bottom: Color) -> Result<CompositionLinearGradientBrush> {
        let b = self.c.CreateLinearGradientBrush()?;
        b.SetEndPoint(v2(0.0, 1.0))?;
        b.ColorStops()?
            .Append(&self.c.CreateColorGradientStopWithOffsetAndColor(0.0, top)?)?;
        b.ColorStops()?.Append(
            &self
                .c
                .CreateColorGradientStopWithOffsetAndColor(1.0, bottom)?,
        )?;
        Ok(b)
    }
}

pub struct Canvas {
    pub visual: SpriteVisual,
    surface: CompositionDrawingSurface,
}

pub struct Pen<'a> {
    pub dc: &'a ID2D1DeviceContext,
    text: &'a IDWriteFactory,
    d2d: &'a ID2D1Device,
    font: &'a str,
    pub scale: f32,
    /// Dónde cae el punto (0, 0) de este lápiz dentro de la textura.
    base: Matrix3x2,
}

fn width(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut m = DWRITE_TEXT_METRICS::default();
    // SAFETY: `m` es local.
    unsafe { layout.GetMetrics(&mut m)? };
    Ok(m.width)
}

fn text_layout(
    factory: &IDWriteFactory,
    s: &str,
    style: &TextStyle,
    font: &str,
    scale: f32,
) -> Result<IDWriteTextLayout> {
    // Si la tipografía no está instalada, Windows pone otra.
    let family = HSTRING::from(style.font.as_deref().unwrap_or(font));
    // SAFETY: el texto se copia dentro de la maquetación.
    unsafe {
        let format = factory.CreateTextFormat(
            &family,
            None,
            DWRITE_FONT_WEIGHT(style.weight),
            if style.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            },
            DWRITE_FONT_STRETCH_NORMAL,
            style.size * scale,
            w!("es-es"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        factory.CreateTextLayout(&wide, &format, 4000.0, 1000.0)
    }
}

fn color_f(c: Color) -> D2D1_COLOR_F {
    let f = |v: u8| v as f32 / 255.0;
    D2D1_COLOR_F {
        r: f(c.R),
        g: f(c.G),
        b: f(c.B),
        a: f(c.A),
    }
}

impl Pen<'_> {
    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    pub fn measure(&self, s: &str, style: &TextStyle) -> Result<f32> {
        width(&text_layout(self.text, s, style, self.font, self.scale)?)
    }

    /// Dibuja en píxeles lógicos dentro de una zona que empieza en `at`, encogida `zoom`.
    pub fn zoomed(
        &self,
        at: Vector2,
        zoom: f32,
        font: &str,
        f: impl FnOnce(&Pen) -> Result<()>,
    ) -> Result<()> {
        let b = self.base;
        let base = Matrix3x2 {
            m11: b.m11 * zoom,
            m12: 0.0,
            m21: 0.0,
            m22: b.m22 * zoom,
            m31: b.m31 + at.x * b.m11,
            m32: b.m32 + at.y * b.m22,
        };
        // SAFETY: `dc` está dibujando mientras exista el lápiz.
        unsafe { self.dc.SetTransform(&base) };
        let result = f(&Pen {
            font,
            scale: 1.0,
            base,
            ..*self
        });
        // SAFETY: igual que arriba.
        unsafe { self.dc.SetTransform(&b) };
        result
    }

    /// Todo lo que pinte `f` se recorta con esa forma.
    pub fn clipped(&self, shape: &ID2D1Geometry, f: impl FnOnce() -> Result<()>) -> Result<()> {
        let far = 1e6;
        let mut layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F {
                left: -far,
                top: -far,
                right: far,
                bottom: far,
            },
            geometricMask: ManuallyDrop::new(Some(shape.clone())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            ..Default::default()
        };
        // SAFETY: cada PushLayer lleva su PopLayer; la forma se suelta una sola vez.
        unsafe {
            self.dc.PushLayer(&layer, None);
            let result = f();
            self.dc.PopLayer();
            ManuallyDrop::drop(&mut layer.geometricMask);
            result
        }
    }

    /// Polígono con un radio por esquina.
    pub fn polygon(&self, points: &[Vector2], radii: &[f32]) -> Result<ID2D1Geometry> {
        let n = points.len();
        // SAFETY: la geometría se cierra antes de devolverla.
        unsafe {
            let path = self.d2d.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            for (i, p) in points.iter().enumerate() {
                let toward = |q: Vector2| {
                    let (x, y) = (q.x - p.x, q.y - p.y);
                    let long = x.hypot(y).max(0.001);
                    let part = (radii[i] / long).min(0.5);
                    v2(p.x + x * part, p.y + y * part)
                };
                let start = toward(points[(i + n - 1) % n]);
                if i == 0 {
                    sink.BeginFigure(start, D2D1_FIGURE_BEGIN_FILLED);
                } else {
                    sink.AddLine(start);
                }
                sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: *p,
                    point2: toward(points[(i + 1) % n]),
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            path.cast()
        }
    }

    /// Un rectángulo con los extremos redondos.
    pub fn pill(&self, at: Vector2, size: Vector2) -> Result<ID2D1Geometry> {
        self.rounded(at, size, size.x.min(size.y) / 2.0)
    }

    pub fn rounded(&self, at: Vector2, size: Vector2, radius: f32) -> Result<ID2D1Geometry> {
        let area = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: at.x,
                top: at.y,
                right: at.x + size.x,
                bottom: at.y + size.y,
            },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: el rectángulo vive durante la llamada.
        unsafe {
            let factory = self.d2d.GetFactory()?;
            factory.CreateRoundedRectangleGeometry(&area)?.cast()
        }
    }

    /// Degradado de `from` a `to`, con los colores a la misma distancia.
    pub fn gradient(&self, from: Vector2, to: Vector2, colors: &[Color]) -> Result<ID2D1Brush> {
        let last = (colors.len() - 1).max(1) as f32;
        let stops: Vec<_> = colors
            .iter()
            .enumerate()
            .map(|(i, c)| (i as f32 / last, *c))
            .collect();
        // SAFETY: los puntos viven durante la llamada.
        unsafe {
            self.dc
                .CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: from,
                        endPoint: to,
                    },
                    None,
                    &self.stops(&stops)?,
                )?
                .cast()
        }
    }

    unsafe fn stops(&self, stops: &[(f32, Color)]) -> Result<ID2D1GradientStopCollection> {
        let stops: Vec<_> = stops
            .iter()
            .map(|(position, c)| D2D1_GRADIENT_STOP {
                position: *position,
                color: color_f(*c),
            })
            .collect();
        // SAFETY: Windows copia la lista. La versión con un solo espacio de color es la
        // que usa también el compositor.
        unsafe {
            self.dc
                .cast::<ID2D1RenderTarget>()?
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
        }
    }

    /// Mancha redonda que se desvanece hacia fuera.
    pub fn glow(&self, at: Vector2, radius: f32, stops: &[(f32, Color)]) -> Result<()> {
        // SAFETY: los puntos y la elipse viven durante las llamadas.
        unsafe {
            let brush = self.dc.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: at,
                    gradientOriginOffset: v2(0.0, 0.0),
                    radiusX: radius,
                    radiusY: radius,
                },
                None,
                &self.stops(stops)?,
            )?;
            let area = D2D1_ELLIPSE {
                point: at,
                radiusX: radius,
                radiusY: radius,
            };
            self.dc.FillEllipse(&area, &brush);
        }
        Ok(())
    }

    pub fn ink(&self, c: Color) -> Result<ID2D1Brush> {
        self.brush(c)?.cast()
    }

    pub fn fill(&self, shape: &ID2D1Geometry, brush: &ID2D1Brush) {
        // SAFETY: los dos viven durante la llamada.
        unsafe { self.dc.FillGeometry(shape, brush, None) };
    }

    pub fn outline(&self, shape: &ID2D1Geometry, brush: &ID2D1Brush, thick: f32) {
        // SAFETY: los dos viven durante la llamada.
        unsafe { self.dc.DrawGeometry(shape, brush, thick, None) };
    }

    /// Lo que mide el borde de una forma.
    pub fn perimeter(&self, shape: &ID2D1Geometry) -> Result<f32> {
        // SAFETY: solo se lee.
        unsafe { shape.ComputeLength(None, 0.25) }
    }

    /// El punto del borde que está a `long` de su principio.
    pub fn along(&self, shape: &ID2D1Geometry, long: f32) -> Result<Vector2> {
        let mut at = Vector2::default();
        // SAFETY: `at` es local.
        unsafe { shape.ComputePointAtLength(long, None, 0.25, Some(&mut at), None)? };
        Ok(at)
    }

    /// Un tramo del borde de una forma cerrada: `long` desde `from`, aunque pase por donde
    /// empieza. `around` es lo que mide entero.
    pub fn stretch(
        &self,
        shape: &ID2D1Geometry,
        brush: &ID2D1Brush,
        thick: f32,
        around: f32,
        from: f32,
        long: f32,
    ) -> Result<()> {
        // Una raya y un hueco que juntos dan justo la vuelta. Se miden en grosores.
        let dashes = [long / thick, (around - long).max(0.0) / thick];
        let style = D2D1_STROKE_STYLE_PROPERTIES {
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 1.0,
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            dashOffset: (-from).rem_euclid(around) / thick,
            ..Default::default()
        };
        // SAFETY: todo vive durante las llamadas.
        unsafe {
            let factory = self.d2d.GetFactory()?;
            let style = factory.CreateStrokeStyle(&style, Some(&dashes))?;
            self.dc.DrawGeometry(shape, brush, thick, &style);
        }
        Ok(())
    }

    /// Solo la sombra de una forma, difuminada y en su sitio.
    fn cast_shadow(&self, shape: &ID2D1Geometry, shadow: &Shadow) -> Result<()> {
        let k = self.scale;
        // El compositor difumina con esta misma desviación.
        let by = v2(shadow.offset_x * k, shadow.offset_y * k);
        self.blurred(shadow.blur * k / 3.0, by, |pen| {
            pen.fill(shape, &pen.ink(shadow.color.into())?);
            Ok(())
        })
    }

    /// Lo que pinte `f`, difuminado y apartado `by`.
    pub fn blurred(
        &self,
        deviation: f32,
        by: Vector2,
        f: impl FnOnce(&Pen) -> Result<()>,
    ) -> Result<()> {
        // Se graba aparte: el difuminado necesita una imagen entera.
        // SAFETY: la grabación se cierra antes de usarla y todo sale del mismo dispositivo.
        unsafe {
            let side = self
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let tape = side.CreateCommandList()?;
            side.SetTarget(&tape);
            side.BeginDraw();
            let drawn = f(&Pen {
                dc: &side,
                base: Matrix3x2::identity(),
                ..*self
            });
            side.EndDraw(None, None)?;
            tape.Close()?;
            drawn?;

            let blur = self.dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            blur.SetInput(0, &tape, true);
            blur.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &deviation.to_ne_bytes(),
            )?;
            self.dc.DrawImage(
                &blur.GetOutput()?,
                Some(&by),
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
        }
        Ok(())
    }

    /// Todo menos la forma: su sombra es la que cae dentro de un hueco.
    fn around(&self, shape: &ID2D1Geometry, at: Vector2, size: Vector2) -> Result<ID2D1Geometry> {
        let far = 200.0 * self.scale;
        // SAFETY: los rectángulos y la lista viven durante las llamadas.
        unsafe {
            let factory = self.d2d.GetFactory()?;
            let all: ID2D1Geometry = factory
                .CreateRectangleGeometry(&D2D_RECT_F {
                    left: at.x - far,
                    top: at.y - far,
                    right: at.x + size.x + far,
                    bottom: at.y + size.y + far,
                })?
                .cast()?;
            let both = [Some(all), Some(shape.clone())];
            factory
                .CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &both)?
                .cast()
        }
    }

    /// Una superficie del tema, en una textura: no desenfoca lo de detrás. Sobre cristal
    /// no lleva sombra, que se vería a través.
    pub fn surface(
        &self,
        at: Vector2,
        size: Vector2,
        surface: &Surface,
        material: &Material,
        flush: Option<Side>,
    ) -> Result<()> {
        let (x, y, w, h) = (at.x, at.y, size.x, size.y);
        let radius = (surface.radius * self.scale).min(w.min(h) / 2.0);
        let shape = self.rounded(at, size, radius)?;
        if !material.sunken && !material.blur {
            for shadow in material.shadows() {
                self.cast_shadow(&shape, shadow)?;
            }
        }
        if let Some(shade) = surface.shade {
            self.fill(&shape, &self.ink(shade.into())?);
        }
        let tint =
            |top: Rgba, bottom: Rgba| self.gradient(at, v2(x, y + h), &[top.into(), bottom.into()]);
        self.fill(&shape, &tint(material.fill.top, material.fill.bottom)?);
        if material.sunken {
            let around = self.around(&shape, at, size)?;
            self.clipped(&shape, || {
                material
                    .shadows()
                    .try_for_each(|shadow| self.cast_shadow(&around, shadow))
            })?;
        }
        let Some(edge) = material.edge.as_ref().filter(|e| e.width > 0.0) else {
            return Ok(());
        };
        let t = edge.width * self.scale;
        let color = edge.top.into();
        match flush {
            None => self.outline(&shape, &tint(edge.top, edge.bottom)?, t),
            Some(Side::Left) => self.rect(x + w - t, y, t, h, color)?,
            Some(Side::Right) => self.rect(x, y, t, h, color)?,
            Some(Side::Top) => self.rect(x, y + h - t, w, t, color)?,
            Some(Side::Bottom) => self.rect(x, y, w, t, color)?,
        }
        Ok(())
    }

    /// Una foto que llena la zona, recortada por donde sobre.
    pub fn photo(&self, image: &IWICBitmap, at: Vector2, size: Vector2) -> Result<()> {
        // SAFETY: los rectángulos viven durante las llamadas.
        unsafe {
            let bitmap = self.dc.CreateBitmapFromWicBitmap(image, None)?;
            let real = bitmap.GetSize();
            let zoom = (size.x / real.width).max(size.y / real.height);
            let (w, h) = (size.x / zoom, size.y / zoom);
            let (left, top) = ((real.width - w) / 2.0, (real.height - h) / 2.0);
            self.dc.DrawBitmap(
                &bitmap,
                Some(&D2D_RECT_F {
                    left: at.x,
                    top: at.y,
                    right: at.x + size.x,
                    bottom: at.y + size.y,
                }),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                Some(&D2D_RECT_F {
                    left,
                    top,
                    right: left + w,
                    bottom: top + h,
                }),
                None,
            );
        }
        Ok(())
    }

    /// Un SVG cuadrado, de `drawn` unidades de lado, a `side` píxeles.
    pub fn svg(&self, source: &str, drawn: f32, at: Vector2, side: f32) -> Result<()> {
        self.zoomed(at, side / drawn, self.font, |pen| {
            // SAFETY: Windows copia el texto del SVG.
            unsafe {
                let dc: ID2D1DeviceContext5 = pen.dc.cast()?;
                let stream = SHCreateMemStream(Some(source.as_bytes()))
                    .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
                let size = D2D_SIZE_F {
                    width: drawn,
                    height: drawn,
                };
                dc.DrawSvgDocument(&dc.CreateSvgDocument(&stream, size)?);
            }
            Ok(())
        })
    }

    fn brush(&self, c: Color) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: el color vive durante la llamada.
        unsafe { self.dc.CreateSolidColorBrush(&color_f(c), None) }
    }

    /// As much of a text as fits in `room` pixels, ending in «…» if something is missing.
    pub fn shorten(&self, s: &str, style: &TextStyle, room: f32) -> Result<String> {
        if self.measure(s, style)? <= room {
            return Ok(s.into());
        }
        let chars: Vec<char> = s.chars().collect();
        let cut = |n: usize| {
            let kept: String = chars[..n].iter().collect();
            format!("{}…", kept.trim_end())
        };
        // `low` characters always fit; `high`, never.
        let (mut low, mut high) = (0, chars.len());
        while high - low > 1 {
            let middle = (low + high) / 2;
            if self.measure(&cut(middle), style)? <= room {
                low = middle;
            } else {
                high = middle;
            }
        }
        Ok(cut(low))
    }

    /// Texto centrado en vertical sobre `at.y`. Devuelve su anchura.
    pub fn write(&self, s: &str, at: Vector2, style: &TextStyle, align: Align) -> Result<f32> {
        let (x, y) = (at.x, at.y);
        let c = style.color.into();
        let layout = text_layout(self.text, s, style, self.font, self.scale)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: `m` es válido y el layout vive durante el dibujo.
        unsafe {
            layout.GetMetrics(&mut m)?;
            let x = match align {
                Align::Left => x,
                Align::Center => x - m.width / 2.0,
                Align::Right => x - m.width,
            };
            let at = v2(x.round(), (y - m.height / 2.0).round());
            self.dc
                .DrawTextLayout(at, &layout, &self.brush(c)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(m.width)
    }

    pub fn round(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, c: Color) -> Result<()> {
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let r = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: la geometría vive durante la llamada.
        unsafe { self.dc.FillRoundedRectangle(&r, &self.brush(c)?) };
        Ok(())
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color) -> Result<()> {
        let r = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: el rectángulo vive durante la llamada.
        unsafe { self.dc.FillRectangle(&r, &self.brush(c)?) };
        Ok(())
    }

    /// Curva suave que pasa por todos los puntos. Rellena si es cerrada; si no, traza.
    pub fn curve(&self, points: &[Vector2], closed: bool, thick: f32, c: Color) -> Result<()> {
        let n = points.len() as i32;
        let at = |i: i32| {
            points[if closed {
                i.rem_euclid(n)
            } else {
                i.clamp(0, n - 1)
            } as usize]
        };
        // SAFETY: la geometría se cierra antes de dibujarla.
        unsafe {
            let factory = self.d2d.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let begin = if closed {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            };
            sink.BeginFigure(at(0), begin);
            for i in 0..(if closed { n } else { n - 1 }) {
                // Catmull-Rom convertida a Bézier.
                let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: v2(b.x + (c.x - a.x) / 6.0, b.y + (c.y - a.y) / 6.0),
                    point2: v2(c.x - (d.x - b.x) / 6.0, c.y - (d.y - b.y) / 6.0),
                    point3: c,
                });
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            let brush = self.brush(c)?;
            if closed {
                self.dc.FillGeometry(&path, &brush, None);
            } else {
                let round = factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        ..Default::default()
                    },
                    None,
                )?;
                self.dc.DrawGeometry(&path, &brush, thick, &round);
            }
        }
        Ok(())
    }

    /// Imagen BGRA cuadrada, ajustada a `side` píxeles.
    pub fn image(&self, pixels: &Pixels, at: Vector2, side: f32) -> Result<()> {
        let size = pixels.size;
        let format = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let dest = D2D_RECT_F {
            left: at.x,
            top: at.y,
            right: at.x + side,
            bottom: at.y + side,
        };
        // SAFETY: `data` contiene size × size píxeles de 4 bytes.
        unsafe {
            let bitmap = self.dc.CreateBitmap(
                D2D_SIZE_U {
                    width: size,
                    height: size,
                },
                Some(pixels.data.as_ptr().cast()),
                size * 4,
                &format,
            )?;
            self.dc.DrawBitmap(
                &bitmap,
                Some(&dest),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
        Ok(())
    }

    /// Anillo de progreso, de 0 a 1, con el color lleno y el vacío.
    pub fn ring(
        &self,
        at: Vector2,
        r: f32,
        thick: f32,
        value: f32,
        [c, track]: [Color; 2],
    ) -> Result<()> {
        let (cx, cy) = (at.x, at.y);
        // SAFETY: la geometría se cierra antes de dibujarla.
        unsafe {
            let base = D2D1_ELLIPSE {
                point: v2(cx, cy),
                radiusX: r,
                radiusY: r,
            };
            self.dc.DrawEllipse(&base, &self.brush(track)?, thick, None);
            let value = value.clamp(0.005, 0.999);
            let factory = self.d2d.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(v2(cx, cy - r), D2D1_FIGURE_BEGIN_HOLLOW);
            let a = value * std::f32::consts::TAU;
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: v2(cx + r * a.sin(), cy - r * a.cos()),
                size: D2D_SIZE_F {
                    width: r,
                    height: r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if value > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                },
                None,
            )?;
            self.dc.DrawGeometry(&path, &self.brush(c)?, thick, &round);
        }
        Ok(())
    }
}

/// Una superficie del tema, capaz de cambiar de tamaño mientras se ve.
pub struct Panel {
    pub root: ContainerVisual,
    sized: Vec<Visual>,
    clips: Vec<RectangleClip>,
    outline: Option<(CompositionRoundedRectangleGeometry, f32)>,
    shadows: Vec<(
        CompositionRoundedRectangleGeometry,
        CompositionVisualSurface,
    )>,
    /// La línea de una pieza pegada a un borde, solo por el lado de dentro.
    rim: Option<(SpriteVisual, Side, f32)>,
    /// La luz de fuera y el filo que la sustituye cuando no tiene dónde caer.
    light: Option<(SpriteVisual, Option<ShapeVisual>)>,
}

impl Panel {
    /// `flush`: el borde de la pantalla al que va pegada de lado a lado, si lo está.
    pub fn new(
        ui: &Ui,
        w: f32,
        h: f32,
        surface: &Surface,
        material: &Material,
        flush: Option<Side>,
    ) -> Result<Self> {
        let c = &ui.c;
        let root = c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let mut panel = Self {
            root,
            sized: Vec::new(),
            clips: Vec::new(),
            outline: None,
            shadows: Vec::new(),
            rim: None,
            light: None,
        };
        let radius = surface.radius * ui.scale;
        let r = v2(radius, radius);

        for st in material.shadows() {
            let mask = c.CreateRoundedRectangleGeometry()?;
            mask.SetCornerRadius(r)?;
            let fill = c.CreateSpriteShapeWithGeometry(&mask)?;
            let black = Rgb::new(0, 0, 0);
            fill.SetFillBrush(&c.CreateColorBrushWithColor(opaque(black))?)?;
            let shape = c.CreateShapeVisual()?;
            shape.Shapes()?.Append(&fill)?;
            panel.sized.push(shape.cast()?);
            let source = c.CreateVisualSurface()?;
            source.SetSourceVisual(&shape)?;
            let shadow = c.CreateDropShadow()?;
            shadow.SetBlurRadius(st.blur * ui.scale)?;
            shadow.SetOffset(v3(st.offset_x * ui.scale, st.offset_y * ui.scale))?;
            shadow.SetColor(Color::from(st.color))?;
            shadow.SetMask(&c.CreateSurfaceBrushWithSurface(&source)?)?;
            let caster = c.CreateSpriteVisual()?;
            caster.SetShadow(&shadow)?;
            layers.InsertAtTop(&caster)?;
            panel.sized.push(caster.cast()?);
            // La luz va detrás de la sombra: si la hay, es la última.
            panel.light = material.highlight.as_ref().map(|_| (caster, None));
            panel.shadows.push((mask, source));
        }

        let tint = |t: Rgba, b: Rgba| ui.gradient(t.into(), b.into());
        let mut brushes: Vec<CompositionBrush> = Vec::new();
        if material.blur {
            brushes.push(c.CreateHostBackdropBrush()?.cast()?);
        }
        if let Some(shade) = surface.shade {
            brushes.push(c.CreateColorBrushWithColor(shade.into())?.cast()?);
        }
        brushes.push(tint(material.fill.top, material.fill.bottom)?.cast()?);
        for brush in brushes {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&brush)?;
            let clip = c.CreateRectangleClipWithSidesAndRadius(0.0, 0.0, w, h, r, r, r, r)?;
            v.SetClip(&clip)?;
            layers.InsertAtTop(&v)?;
            panel.sized.push(v.cast()?);
            panel.clips.push(clip);
        }

        // Sin borde propio, el filo hace de borde solo cuando la luz se apaga.
        let filo = material.highlight.as_ref().map(|light| Edge {
            width: 1.5,
            top: light.color,
            bottom: Rgba {
                a: light.color.a / 2,
                ..light.color
            },
        });
        match (material.edge.as_ref().or(filo.as_ref()), flush) {
            (Some(edge), Some(side)) if edge.width > 0.0 => {
                let thick = ui.px(edge.width).max(1.0);
                let rim = ui.solid(thick, thick, edge.top.into())?;
                layers.InsertAtTop(&rim)?;
                panel.rim = Some((rim, side, thick));
            }
            (Some(edge), None) if edge.width > 0.0 => {
                let Edge { width, top, bottom } = edge;
                let stroke = width * ui.scale;
                let outline = c.CreateRoundedRectangleGeometry()?;
                outline.SetOffset(v2(stroke / 2.0, stroke / 2.0))?;
                let r = (radius - stroke / 2.0).max(0.0);
                outline.SetCornerRadius(v2(r, r))?;
                let line = c.CreateSpriteShapeWithGeometry(&outline)?;
                line.SetStrokeThickness(stroke)?;
                line.SetStrokeBrush(&tint(*top, *bottom)?)?;
                let shape = c.CreateShapeVisual()?;
                shape.Shapes()?.Append(&line)?;
                layers.InsertAtTop(&shape)?;
                panel.sized.push(shape.cast()?);
                if material.edge.is_none()
                    && let Some((_, filo)) = &mut panel.light
                {
                    shape.SetOpacity(0.0)?;
                    *filo = Some(shape);
                }
                panel.outline = Some((outline, stroke));
            }
            _ => {}
        }
        panel.resize(w, h)?;
        Ok(panel)
    }

    /// Con una ventana detrás la luz de fuera parecería un halo: de 0, encendida, a 1.
    pub fn dim(&self, part: f32) -> Result<()> {
        if let Some((light, filo)) = &self.light {
            light.SetOpacity(1.0 - part)?;
            if let Some(filo) = filo {
                filo.SetOpacity(part)?;
            }
        }
        Ok(())
    }

    pub fn resize(&self, w: f32, h: f32) -> Result<()> {
        for v in &self.sized {
            v.SetSize(v2(w, h))?;
        }
        for clip in &self.clips {
            clip.SetRight(w)?;
            clip.SetBottom(h)?;
        }
        for (mask, source) in &self.shadows {
            mask.SetSize(v2(w, h))?;
            source.SetSourceSize(v2(w, h))?;
        }
        if let Some((rim, side, thick)) = &self.rim {
            let (size, at) = match side {
                Side::Left => (v2(*thick, h), v3(w - thick, 0.0)),
                Side::Right => (v2(*thick, h), v3(0.0, 0.0)),
                Side::Top => (v2(w, *thick), v3(0.0, h - thick)),
                Side::Bottom => (v2(w, *thick), v3(0.0, 0.0)),
            };
            rim.SetSize(size)?;
            rim.SetOffset(at)?;
        }
        if let Some((outline, stroke)) = &self.outline {
            outline.SetSize(v2(w - stroke, h - stroke))?;
        }
        Ok(())
    }
}

/// Windows cuenta el tiempo en unidades de 100 nanosegundos.
pub fn ms(v: u64) -> TimeSpan {
    TimeSpan {
        duration: v as i64 * 10_000,
    }
}

/// Opens an image, shrunk if it has more than it takes to fill `size`.
pub fn photo(file: &Path, size: Vector2) -> Result<IWICBitmap> {
    // SAFETY: llamadas estándar de WIC; los punteros de salida son locales.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = wic.CreateDecoderFromFilename(
            &HSTRING::from(file),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let fill = (size.x / w.max(1) as f32).max(size.y / h.max(1) as f32);
        let shrink = fill.min(1.0);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &frame,
            ((w as f32 * shrink).round() as u32).max(1),
            ((h as f32 * shrink).round() as u32).max(1),
            WICBitmapInterpolationModeFant,
        )?;
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        wic.CreateBitmapFromSource(&converter, WICBitmapCacheOnLoad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slopuify::system::{
        RegValue, announce_colors, read_registry, with_transparency, write_registry,
    };
    use std::{thread::sleep, time::Duration};
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};

    /// Apaga un momento las transparencias de Windows y pinta en la pantalla:
    /// `cargo test glass -- --ignored`.
    #[test]
    #[ignore = "cambia Windows un momento"]
    fn glass_is_clear_even_if_transparency_was_off() -> Result<()> {
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        const NAME: &str = "EnableTransparency";
        let _queue = start_thread()?;
        let ui = Ui::new(Compositor::new()?, 1.0)?;
        let show = |x: i32, w: i32, brush: &CompositionBrush| {
            let r = RECT {
                left: x,
                top: 40,
                right: x + w,
                bottom: 100,
            };
            let hwnd = create_window(Role::Ghost, r, true)?;
            let sprite = ui.c.CreateSpriteVisual()?;
            sprite.SetSize(v2(w as f32, 60.0))?;
            sprite.SetBrush(brush)?;
            let root = ui.c.CreateContainerVisual()?;
            root.Children()?.InsertAtTop(&sprite)?;
            let target = ui.attach(hwnd, &root)?;
            show_window(hwnd, true);
            Ok::<_, windows::core::Error>(target)
        };
        let was = read_registry(KEY, NAME).unwrap();
        let seen = (|| {
            write_registry(KEY, NAME, Some(&RegValue::dword(0))).unwrap();
            announce_colors();
            sleep(Duration::from_millis(1000));
            let color =
                ui.c.CreateColorBrushWithColor(opaque(Rgb::new(200, 120, 60)))?;
            let mut kept = vec![show(30, 420, &color.cast()?)?];
            for i in 0..5 {
                kept.push(with_transparency(|| {
                    let glass = ui.c.CreateHostBackdropBrush()?;
                    show(40 + 80 * i, 60, &glass.cast()?)
                })?);
            }
            let off = read_registry(KEY, NAME).unwrap();
            assert_eq!(off, Some(RegValue::dword(0)), "no se ha dejado como estaba");
            for _ in 0..60 {
                pump();
                sleep(Duration::from_millis(10));
            }
            // SAFETY: el contexto de la pantalla se suelta al acabar.
            Ok::<_, windows::core::Error>(unsafe {
                let dc = GetDC(None);
                let seen = [0, 1, 2, 3, 4].map(|i| GetPixel(dc, 70 + 80 * i, 70).0);
                ReleaseDC(None, dc);
                seen
            })
        })();
        write_registry(KEY, NAME, was.as_ref()).unwrap();
        announce_colors();
        destroy_windows();
        assert_eq!(seen?, [0x003C_78C8; 5]);
        Ok(())
    }
}
