//! La píldora de cristal: una ventana sin marco y un árbol de visuales.

use std::cell::Cell;

use windows::{
    System::DispatcherQueueController,
    UI::{
        Color,
        Composition::{
            CompositionLinearGradientBrush, CompositionSurfaceBrush, Compositor, ContainerVisual,
            Desktop::DesktopWindowTarget, Visual,
        },
    },
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
            Gdi::ScreenToClient,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            WinRT::{
                Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
                DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
            },
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::{BOOL, Interface, PCWSTR, Result, w},
};
use windows_numerics::{Vector2, Vector3};

use crate::{
    snapshot,
    theme::{Edge, Gradient, Rgba, Shadow, Theme},
    titlebars,
};

/// Nombre con el que la CLI encuentra la ventana de la app.
pub const WINDOW_CLASS: PCWSTR = w!("SlopuifyGlass");

thread_local! {
    /// Dónde está la píldora dentro de su ventana, en píxeles lógicos. `wndproc` la
    /// llama Windows, no nosotros, así que no podemos pasarle el tema.
    static PILL: Cell<Pill> = const { Cell::new(Pill { margin: 0.0, width: 0.0, height: 0.0 }) };
}

#[derive(Clone, Copy)]
struct Pill {
    margin: f32,
    width: f32,
    height: f32,
}

impl From<Rgba> for Color {
    fn from(c: Rgba) -> Self {
        Self {
            A: c.a,
            R: c.r,
            G: c.g,
            B: c.b,
        }
    }
}

/// La píldora de la etapa 1, con el material del dock del tema.
struct Style {
    width: f32,
    height: f32,
    radius: f32,
    bottom_gap: f32,
    fill: Gradient,
    edge: Edge,
    shadow: Shadow,
}

impl From<&Theme> for Style {
    fn from(theme: &Theme) -> Self {
        let dock = theme.dock();
        let material = theme.material(&dock.surface);
        let clear = Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        };
        Self {
            width: 560.0,
            height: dock.thickness,
            radius: dock.surface.radius,
            bottom_gap: dock.margin,
            fill: material.fill.clone(),
            edge: material.edge.clone().unwrap_or(Edge {
                width: 0.0,
                top: clear,
                bottom: clear,
            }),
            shadow: material.shadow.clone().unwrap_or(Shadow {
                blur: 0.0,
                offset_y: 0.0,
                color: clear,
            }),
        }
    }
}

impl Style {
    /// Hueco alrededor para que la sombra quepa entera.
    fn margin(&self) -> f32 {
        (self.shadow.blur + self.shadow.offset_y).ceil()
    }
}

/// Mientras este valor exista, el cristal se ve. Los campos con `_` no se usan
/// directamente, pero soltarlos destruiría lo que hay en pantalla.
pub struct Glass {
    _queue: DispatcherQueueController,
    _target: DesktopWindowTarget,
}

impl Glass {
    pub fn show(theme: &Theme) -> Result<Self> {
        let dock = &Style::from(theme);
        PILL.set(Pill {
            margin: dock.margin(),
            width: dock.width,
            height: dock.height,
        });
        let hwnd = create_window()?;
        // SAFETY: hwnd acaba de crearse en este mismo hilo.
        let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
        place_window(hwnd, dock, scale)?;

        // El compositor necesita una cola de tareas en el hilo que lo crea.
        // SAFETY: la estructura está completa y se llama una vez por hilo.
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?
        };

        // Permiso para que esta ventana use el pincel que ve lo que hay detrás.
        let enabled = BOOL::from(true);
        // SAFETY: el puntero y el tamaño describen el mismo BOOL.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const enabled).cast(),
                size_of::<BOOL>() as u32,
            )?;
        }

        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: hwnd es válido y pertenece a este hilo.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };
        target.SetRoot(&build_scene(&compositor, dock, scale)?)?;

        // SW_SHOWNOACTIVATE: aparece sin quitarle el foco a nadie.
        // SAFETY: hwnd es válido.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        Ok(Self {
            _queue: queue,
            _target: target,
        })
    }
}

/// El equivalente al HTML + CSS del cristal, de abajo arriba.
fn build_scene(c: &Compositor, dock: &Style, scale: f32) -> Result<ContainerVisual> {
    let size = Vector2 {
        x: dock.width * scale,
        y: dock.height * scale,
    };
    let margin = dock.margin() * scale;
    let radius = dock.radius * scale;
    let at_margin = Vector3 {
        x: margin,
        y: margin,
        z: 0.0,
    };

    let root = c.CreateContainerVisual()?;
    let layers = root.Children()?;

    // 1. Sombra. La máscara le da la forma: sin ella sería un rectángulo. El cristal
    //    tapa la parte central, y su pincel solo ve lo que hay detrás de la ventana.
    let shadow = c.CreateDropShadow()?;
    shadow.SetBlurRadius(dock.shadow.blur * scale)?;
    shadow.SetOffset(Vector3 {
        x: 0.0,
        y: dock.shadow.offset_y * scale,
        z: 0.0,
    })?;
    shadow.SetColor(dock.shadow.color.into())?;
    shadow.SetMask(&rounded_mask(c, size, radius)?)?;
    let caster = c.CreateSpriteVisual()?;
    caster.SetSize(size)?;
    caster.SetOffset(at_margin)?;
    caster.SetShadow(&shadow)?;
    layers.InsertAtTop(&caster)?;

    // 2. Fondo desenfocado.
    let blur = c.CreateSpriteVisual()?;
    blur.SetSize(size)?;
    blur.SetOffset(at_margin)?;
    blur.SetBrush(&c.CreateHostBackdropBrush()?)?;
    round(c, &blur.cast()?, size, radius)?;
    layers.InsertAtTop(&blur)?;

    // 3. Tinte.
    let tint = c.CreateSpriteVisual()?;
    tint.SetSize(size)?;
    tint.SetOffset(at_margin)?;
    tint.SetBrush(&vertical_gradient(c, dock.fill.top, dock.fill.bottom)?)?;
    round(c, &tint.cast()?, size, radius)?;
    layers.InsertAtTop(&tint)?;

    // 4. Borde con brillo. El trazo se dibuja centrado en la línea, así que se
    //    mete medio grosor hacia dentro para que no se corte.
    let stroke = dock.edge.width * scale;
    let outline = c.CreateRoundedRectangleGeometry()?;
    outline.SetOffset(Vector2 {
        x: stroke / 2.0,
        y: stroke / 2.0,
    })?;
    outline.SetSize(Vector2 {
        x: size.x - stroke,
        y: size.y - stroke,
    })?;
    let r = radius - stroke / 2.0;
    outline.SetCornerRadius(Vector2 { x: r, y: r })?;
    let line = c.CreateSpriteShapeWithGeometry(&outline)?;
    line.SetStrokeThickness(stroke)?;
    line.SetStrokeBrush(&vertical_gradient(c, dock.edge.top, dock.edge.bottom)?)?;
    let edge = c.CreateShapeVisual()?;
    edge.SetSize(size)?;
    edge.SetOffset(at_margin)?;
    edge.Shapes()?.Append(&line)?;
    layers.InsertAtTop(&edge)?;

    Ok(root)
}

/// Silueta de la píldora convertida en textura, para usarla como máscara.
fn rounded_mask(c: &Compositor, size: Vector2, radius: f32) -> Result<CompositionSurfaceBrush> {
    let outline = c.CreateRoundedRectangleGeometry()?;
    outline.SetSize(size)?;
    outline.SetCornerRadius(Vector2 {
        x: radius,
        y: radius,
    })?;
    let fill = c.CreateSpriteShapeWithGeometry(&outline)?;
    fill.SetFillBrush(&c.CreateColorBrushWithColor(Color {
        A: 255,
        R: 0,
        G: 0,
        B: 0,
    })?)?;
    let shape = c.CreateShapeVisual()?;
    shape.SetSize(size)?;
    shape.Shapes()?.Append(&fill)?;

    let surface = c.CreateVisualSurface()?;
    surface.SetSourceVisual(&shape)?;
    surface.SetSourceSize(size)?;
    c.CreateSurfaceBrushWithSurface(&surface)
}

/// `border-radius` + `overflow: hidden`.
fn round(c: &Compositor, visual: &Visual, size: Vector2, radius: f32) -> Result<()> {
    let r = Vector2 {
        x: radius,
        y: radius,
    };
    let clip = c.CreateRectangleClipWithSidesAndRadius(0.0, 0.0, size.x, size.y, r, r, r, r)?;
    visual.SetClip(&clip)
}

/// `linear-gradient(to bottom, top, bottom)`.
fn vertical_gradient(
    c: &Compositor,
    top: Rgba,
    bottom: Rgba,
) -> Result<CompositionLinearGradientBrush> {
    let brush = c.CreateLinearGradientBrush()?;
    brush.SetStartPoint(Vector2 { x: 0.0, y: 0.0 })?;
    brush.SetEndPoint(Vector2 { x: 0.0, y: 1.0 })?;
    let stops = brush.ColorStops()?;
    stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, top.into())?)?;
    stops.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, bottom.into())?)?;
    Ok(brush)
}

fn create_window() -> Result<HWND> {
    let class = WINDOW_CLASS;
    // SAFETY: `class` es estático y `wndproc` tiene la firma que Windows espera.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CreateWindowExW(
            // Sin lienzo opaco, siempre encima, fuera de Alt+Tab y sin robar el foco.
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Slopuify"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// Centra la píldora abajo, dentro de la zona que no ocupa la barra de tareas.
fn place_window(hwnd: HWND, dock: &Style, scale: f32) -> Result<()> {
    let mut area = RECT::default();
    // SAFETY: SPI_GETWORKAREA escribe exactamente un RECT.
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut area).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
    }
    let width = ((dock.width + 2.0 * dock.margin()) * scale).round() as i32;
    let height = ((dock.height + 2.0 * dock.margin()) * scale).round() as i32;
    let x = area.left + (area.right - area.left - width) / 2;
    let y = area.bottom - height + ((dock.margin() - dock.bottom_gap) * scale).round() as i32;
    // SAFETY: hwnd es válido.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        )
    }
}

/// Los `addEventListener` de la ventana: Windows llama aquí con cada evento.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Windows nos pasa un hwnd válido durante la llamada.
    unsafe {
        match msg {
            // "¿Qué hay en este punto?" Responder "barra de título" en la píldora
            // permite arrastrarla sin escribir código de arrastre.
            WM_NCHITTEST => {
                let mut point = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut point);
                let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
                let pill = PILL.get();
                let x = point.x as f32 / scale - pill.margin;
                let y = point.y as f32 / scale - pill.margin;
                let inside = (0.0..pill.width).contains(&x) && (0.0..pill.height).contains(&y);
                LRESULT(if inside {
                    HTCAPTION as isize
                } else {
                    HTTRANSPARENT as isize
                })
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            // Provisional, hasta que exista el menú de la etapa 2: clic derecho cierra.
            WM_NCRBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            // La CLI ha aplicado o quitado un tema.
            titlebars::WM_THEME_CHANGED => {
                let active = (wparam.0 != 0).then(snapshot::active_title_bar);
                titlebars::set_active(active.flatten());
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
