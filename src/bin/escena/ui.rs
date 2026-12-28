//! Piezas comunes: ventanas, dibujo en texturas y paneles de cristal.

use std::{cell::RefCell, collections::VecDeque, sync::LazyLock};

use slopuify::{
    session, snapshot, taskbar,
    theme::{Dock as Style, Rgba},
};

use crate::{apps::Pixels, drop};
use windows::{
    Foundation::{Size, TimeSpan},
    Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat},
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
        },
        System::{LibraryLoader::GetModuleHandleW, WinRT::Composition::*},
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Shell::{ABM_NEW, ABM_REMOVE, ABM_SETPOS, APPBARDATA, SHAppBarMessage},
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
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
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
    DragOver(f32, f32),
    DragLeave,
    Dropped,
    /// La lista de apps ha cambiado desde fuera.
    Reload,
    /// Ha cambiado la pantalla o se ha reiniciado el Explorador.
    Display,
    ShellBack,
    Menu,
    Swap,
    Second,
    Foreground,
    Themed,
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
    Plain,
    /// Nunca se ve: recibe el temporizador y los avisos, y sobrevive a las escenas.
    Control,
    /// Invisible: recibe clics sueltos.
    Tap,
}

const DISPLAY_TIMER: usize = 2;
/// Aviso de Windows: el Explorador ha arrancado y hay una barra de tareas nueva.
static SHELL_BACK: LazyLock<u32> =
    // SAFETY: texto estático.
    LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

pub const WM_THEMED: u32 = WM_APP + 2;
/// Solo para pruebas: cambiar de escena sin abrir el menú.
pub const WM_SWAP: u32 = WM_APP + 3;

thread_local! {
    /// Ventanas de la escena actual y si reservan hueco en la pantalla.
    static WINDOWS: RefCell<Vec<(HWND, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Cierra todo lo que se ve de la escena actual.
pub fn destroy_windows() {
    for (hwnd, reserved) in WINDOWS.take() {
        // SAFETY: ventanas creadas en este hilo y retiradas ya de la lista.
        unsafe {
            if reserved {
                SHAppBarMessage(ABM_REMOVE, &mut appbar(hwnd));
            }
            drop::forget(hwnd);
            let _ = DestroyWindow(hwnd);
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
pub fn reserve(hwnd: HWND, edge: u32, area: RECT) {
    if offscreen() {
        return;
    }
    let mut data = appbar(hwnd);
    data.uCallbackMessage = WM_APP + 9;
    data.uEdge = edge;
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
                session::TITLE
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
        match msg {
            WM_NCHITTEST if role == Role::Widget as isize => return LRESULT(HTCAPTION as isize),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE if role == Role::DockInput as isize => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if !offscreen() {
                    let _ = TrackMouseEvent(&mut track);
                }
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
            // Windows se apaga y no espera al bucle principal: se restaura aquí mismo.
            WM_ENDSESSION if role == Role::Control as isize && wp.0 != 0 => {
                if !offscreen() {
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
            WM_TIMER => push(Event::Second),
            session::WM_RELOAD => push(Event::Reload),
            // Llegan varios seguidos: se espera a que la pantalla se asiente.
            WM_DISPLAYCHANGE if role == Role::Control as isize => {
                SetTimer(Some(hwnd), DISPLAY_TIMER, 700, None);
            }
            _ if msg == *SHELL_BACK && role == Role::Control as isize => push(Event::ShellBack),
            WM_THEMED => push(Event::Themed),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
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
    pub style: Style,
    d2d: ID2D1Device,
    text: IDWriteFactory,
    graphics: CompositionGraphicsDevice,
}

impl Ui {
    pub fn new(c: Compositor, scale: f32, style: Style) -> Result<Self> {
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
                style,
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
                scale: self.scale,
            });
            interop.EndDraw()?;
            result
        }
    }

    /// Anchura de un texto en píxeles reales.
    pub fn measure(&self, s: &str, size: f32, weight: i32, face: Face) -> Result<f32> {
        let layout = text_layout(&self.text, s, size * self.scale, weight, face)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: `m` es local.
        unsafe { layout.GetMetrics(&mut m)? };
        Ok(m.width)
    }

    pub fn animate_in(
        &self,
        visual: &Visual,
        from: Vector3,
        to: Vector3,
        delay: u64,
    ) -> Result<()> {
        // Se pasa un poco del destino y vuelve, como un muelle.
        let ease = self
            .c
            .CreateCubicBezierEasingFunction(v2(0.2, 1.35), v2(0.35, 1.0))?;
        let slide = self.c.CreateVector3KeyFrameAnimation()?;
        slide.InsertKeyFrame(0.0, from)?;
        slide.InsertKeyFrameWithEasingFunction(1.0, to, &ease)?;
        slide.SetDuration(ms(850))?;
        slide.SetDelayTime(ms(delay))?;
        slide.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
        visual.SetOffset(to)?;
        visual.StartAnimation(&HSTRING::from("Offset"), &slide)?;
        self.fade_in(visual, delay, 450)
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

#[derive(Clone, Copy)]
pub enum Face {
    Sans,
    Serif,
    SerifItalic,
    /// Los símbolos de Windows 11.
    Icons,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Pen<'a> {
    pub dc: &'a ID2D1DeviceContext,
    text: &'a IDWriteFactory,
    d2d: &'a ID2D1Device,
    scale: f32,
}

/// `size` en píxeles reales.
fn text_layout(
    factory: &IDWriteFactory,
    s: &str,
    size: f32,
    weight: i32,
    face: Face,
) -> Result<IDWriteTextLayout> {
    let (family, style) = match face {
        Face::Sans => (w!("Segoe UI Variable Display"), DWRITE_FONT_STYLE_NORMAL),
        Face::Serif => (w!("Sitka Display"), DWRITE_FONT_STYLE_NORMAL),
        Face::Icons => (w!("Segoe Fluent Icons"), DWRITE_FONT_STYLE_NORMAL),
        Face::SerifItalic => (w!("Sitka Display"), DWRITE_FONT_STYLE_ITALIC),
    };
    // SAFETY: el texto se copia dentro de la maquetación.
    unsafe {
        let format = factory.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT(weight),
            style,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("es-es"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        factory.CreateTextLayout(&wide, &format, 4000.0, 1000.0)
    }
}

impl Pen<'_> {
    fn brush(&self, c: Color) -> Result<ID2D1SolidColorBrush> {
        let f = |v: u8| v as f32 / 255.0;
        let color = D2D1_COLOR_F {
            r: f(c.R),
            g: f(c.G),
            b: f(c.B),
            a: f(c.A),
        };
        // SAFETY: el color vive durante la llamada.
        unsafe { self.dc.CreateSolidColorBrush(&color, None) }
    }

    pub fn serif(
        &self,
        s: &str,
        at: Vector2,
        size: f32,
        weight: i32,
        c: Color,
        align: Align,
    ) -> Result<f32> {
        self.write(s, at, size, weight, c, align, Face::Serif)
    }

    /// Texto centrado en vertical sobre `y`. Todo en píxeles reales salvo `size`.
    pub fn text(
        &self,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        weight: i32,
        c: Color,
        align: Align,
    ) -> Result<f32> {
        self.write(s, v2(x, y), size, weight, c, align, Face::Sans)
    }

    pub fn write(
        &self,
        s: &str,
        at: Vector2,
        size: f32,
        weight: i32,
        c: Color,
        align: Align,
        face: Face,
    ) -> Result<f32> {
        let (x, y) = (at.x, at.y);
        let layout = text_layout(self.text, s, size * self.scale, weight, face)?;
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

    pub fn pill(&self, w: f32, h: f32, c: Color) -> Result<()> {
        self.round(0.0, 0.0, w, h, h / 2.0, c)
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
    pub fn image(&self, pixels: &Pixels, side: f32) -> Result<()> {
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
            left: 0.0,
            top: 0.0,
            right: side,
            bottom: side,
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

    /// Anillo de progreso, de 0 a 1.
    pub fn ring(&self, cx: f32, cy: f32, r: f32, thick: f32, value: f32, c: Color) -> Result<()> {
        // SAFETY: la geometría se cierra antes de dibujarla.
        unsafe {
            let base = D2D1_ELLIPSE {
                point: v2(cx, cy),
                radiusX: r,
                radiusY: r,
            };
            self.dc
                .DrawEllipse(&base, &self.brush(rgba(255, 255, 255, 38))?, thick, None);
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

/// El cristal de siempre, pero capaz de cambiar de tamaño mientras se ve.
pub struct Panel {
    pub root: ContainerVisual,
    sized: Vec<Visual>,
    clips: Vec<RectangleClip>,
    outline: CompositionRoundedRectangleGeometry,
    mask: CompositionRoundedRectangleGeometry,
    surface: CompositionVisualSurface,
    stroke: f32,
}

impl Panel {
    /// `shade` oscurece el cristal para que el texto se lea sobre cualquier fondo.
    pub fn new(ui: &Ui, w: f32, h: f32, radius: f32, shade: Color) -> Result<Self> {
        let (c, st) = (&ui.c, &ui.style);
        let root = c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let mut sized: Vec<Visual> = Vec::new();
        let mut clips = Vec::new();

        let mask = c.CreateRoundedRectangleGeometry()?;
        mask.SetCornerRadius(v2(radius, radius))?;
        let fill = c.CreateSpriteShapeWithGeometry(&mask)?;
        fill.SetFillBrush(&c.CreateColorBrushWithColor(rgba(0, 0, 0, 255))?)?;
        let shape = c.CreateShapeVisual()?;
        shape.Shapes()?.Append(&fill)?;
        sized.push(shape.cast()?);
        let surface = c.CreateVisualSurface()?;
        surface.SetSourceVisual(&shape)?;
        let shadow = c.CreateDropShadow()?;
        shadow.SetBlurRadius(st.shadow.blur * ui.scale)?;
        shadow.SetOffset(v3(0.0, st.shadow.offset_y * ui.scale))?;
        shadow.SetColor(Color::from(st.shadow.color))?;
        shadow.SetMask(&c.CreateSurfaceBrushWithSurface(&surface)?)?;
        let caster = c.CreateSpriteVisual()?;
        caster.SetShadow(&shadow)?;
        layers.InsertAtTop(&caster)?;
        sized.push(caster.cast()?);

        let tint = |t: Rgba, b: Rgba| ui.gradient(t.into(), b.into());
        let brushes: [CompositionBrush; 3] = [
            c.CreateHostBackdropBrush()?.cast()?,
            c.CreateColorBrushWithColor(shade)?.cast()?,
            tint(st.tint.top, st.tint.bottom)?.cast()?,
        ];
        for brush in brushes {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&brush)?;
            let r = v2(radius, radius);
            let clip = c.CreateRectangleClipWithSidesAndRadius(0.0, 0.0, w, h, r, r, r, r)?;
            v.SetClip(&clip)?;
            layers.InsertAtTop(&v)?;
            sized.push(v.cast()?);
            clips.push(clip);
        }

        let stroke = st.edge.width * ui.scale;
        let outline = c.CreateRoundedRectangleGeometry()?;
        outline.SetOffset(v2(stroke / 2.0, stroke / 2.0))?;
        outline.SetCornerRadius(v2(radius - stroke / 2.0, radius - stroke / 2.0))?;
        let line = c.CreateSpriteShapeWithGeometry(&outline)?;
        line.SetStrokeThickness(stroke)?;
        line.SetStrokeBrush(&tint(st.edge.top, st.edge.bottom)?)?;
        let edge = c.CreateShapeVisual()?;
        edge.Shapes()?.Append(&line)?;
        layers.InsertAtTop(&edge)?;
        sized.push(edge.cast()?);

        let panel = Self {
            root,
            sized,
            clips,
            outline,
            mask,
            surface,
            stroke,
        };
        panel.resize(w, h)?;
        Ok(panel)
    }

    pub fn resize(&self, w: f32, h: f32) -> Result<()> {
        for v in &self.sized {
            v.SetSize(v2(w, h))?;
        }
        for clip in &self.clips {
            clip.SetRight(w)?;
            clip.SetBottom(h)?;
        }
        self.mask.SetSize(v2(w, h))?;
        self.surface.SetSourceSize(v2(w, h))?;
        self.outline.SetSize(v2(w - self.stroke, h - self.stroke))
    }
}

/// Windows cuenta el tiempo en unidades de 100 nanosegundos.
pub fn ms(v: u64) -> TimeSpan {
    TimeSpan {
        duration: v as i64 * 10_000,
    }
}
