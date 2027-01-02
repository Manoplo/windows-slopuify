//! La ventana de Slopuify: un escritorio en cada hoja. Se pulsa una y se pone.
//!
//! La escena vive en otro proceso, así que cerrar el panel no quita el tema.

mod grid;
mod loading;
mod options;
pub mod preview;

use std::{
    cell::RefCell,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant, SystemTime},
};

use slopuify::{
    pins, session,
    settings::{self, Settings},
    snapshot,
    theme::{Align, Rgb, Rgba, TextStyle, Theme},
    themes,
};
use windows::{
    UI::{
        Color,
        Composition::{Compositor, ContainerVisual, Desktop::DesktopWindowTarget, Visual},
    },
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::ID2D1Geometry,
            Dwm::*,
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
                ScreenToClient,
            },
            Imaging::IWICBitmap,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Interface, Result, w},
};
use windows_numerics::{Vector2, Vector3};

use crate::escena::{
    apps::{self, App, Own, Pixels},
    complain,
    facts::Facts,
    ui::*,
};
use grid::{HEADER, MARGIN, Pane};
use options::{Act, Choice, Icon, List, Subject, Way, Zone};
use preview::{Frame, Props};

const LOGO: &str = include_str!("../../assets/logo.svg");
const LOGO_SIDE: f32 = 1200.0;
/// El número con el que `build.rs` guarda el icono en el ejecutable.
const ICON: usize = 1;

const SIZE: (f32, f32) = (1080.0, 780.0);
const SIZE_MIN: (f32, f32) = (760.0, 660.0);
/// Franja con el nombre, al pie de cada hoja.
const STRIP: f32 = 54.0;
/// Lo que se separa el texto del zócalo de los lados.
const PAD: f32 = 22.0;
/// Lo que puede salirse de la hoja la luz de su borde.
const HALO: f32 = 24.0;
/// Las apps que caben en una miniatura sin apretarse.
const APPS_MAX: usize = 7;
const DESKTOP_MAX: usize = 6;
/// Píxeles de los iconos de la lista: de sobra para pantallas al 200 %.
const PICKER_ICON: i32 = 64;
/// Lo que se desplaza cada trozo al cambiar de pantalla.
const TRAVEL: f32 = 110.0;
/// Milisegundos hasta que la pantalla que se va ya no se ve.
const LEAVING: u32 = 330;
/// Si en este tiempo la escena no ha dicho nada, algo ha ido mal.
const PATIENCE: Duration = Duration::from_secs(15);

const FONT: &str = "Segoe UI Variable Display";
const BACK: Rgb = Rgb::new(0x17, 0x1C, 0x27);
const SLATE: Rgb = Rgb::new(0x23, 0x2B, 0x39);
const SLATE_LIT: Rgb = Rgb::new(0x2F, 0x3A, 0x4E);
const TEXT: Rgb = Rgb::new(0xF2, 0xF5, 0xFA);
const QUIET: Rgb = Rgb::new(0xA9, 0xB4, 0xC6);
const WRONG: Rgb = Rgb::new(0xFF, 0x9E, 0x9E);
/// For what cannot be undone.
const DANGER: Rgb = Rgb::new(0xFF, 0x7B, 0x7B);
/// Sobre los colores del logo.
const DARK: Rgb = Rgb::new(0x0B, 0x10, 0x20);

/// Los degradados de las hojas del logo, en el orden en que se colocan aquí.
const HUES: [[Rgb; 3]; 4] = [
    [
        Rgb::new(0x62, 0xF5, 0xDC),
        Rgb::new(0x4B, 0xDD, 0xE8),
        Rgb::new(0x46, 0xC2, 0xF0),
    ],
    [
        Rgb::new(0x54, 0xDA, 0xEA),
        Rgb::new(0x2B, 0x9B, 0xF4),
        Rgb::new(0x8C, 0x84, 0xF5),
    ],
    [
        Rgb::new(0x27, 0xB9, 0xEA),
        Rgb::new(0x4A, 0x90, 0xF2),
        Rgb::new(0x9C, 0x7E, 0xF2),
    ],
    [
        Rgb::new(0x8A, 0x86, 0xF6),
        Rgb::new(0xB0, 0x72, 0xF5),
        Rgb::new(0xDE, 0x68, 0xEA),
    ],
];

const WATCH: usize = 1;
const SETTLE: usize = 2;
/// Mientras se pone un tema: el logo y el borde de su hoja van dando vueltas.
const SPIN: usize = 3;
const WM_RESTORED: u32 = WM_APP + 1;
const WM_FOUND: u32 = WM_APP + 2;

/// Lo que ofrece una hoja.
enum Offer {
    Theme(Box<Ready>),
    /// Un tema que no se puede poner, y por qué.
    Broken(String, String),
    Windows(Option<IWICBitmap>),
}

/// Un tema que se puede poner.
struct Ready {
    file: PathBuf,
    /// Tal como está en su archivo.
    base: Theme,
    settings: Settings,
    /// Con los ajustes puestos: lo que se verá.
    theme: Theme,
    photo: Option<IWICBitmap>,
}

impl Ready {
    fn tune(&mut self) {
        self.theme = self.base.clone();
        self.settings.apply(&mut self.theme);
    }
}

/// La vista de ajustes.
struct Options {
    /// La hoja del tema que se ajusta.
    tile: usize,
    root: ContainerVisual,
    pieces: Vec<Piece>,
    /// Lo de dentro de la tarjeta, recortado para que no pise la miniatura.
    inside: ContainerVisual,
    rows: Vec<Piece>,
    picker: Option<Picker>,
    /// La lista que se está yendo.
    closing: Option<Picker>,
    /// Lo que se escribe; cada trozo se ve en su propia pieza.
    page: Canvas,
    picture: Canvas,
    zones: Vec<Zone>,
    over: Option<Act>,
    pressed: Option<Act>,
    focus: Option<Act>,
}

/// A list, inside the card of the settings.
struct Picker {
    list: List,
    rows: Vec<Choice>,
    /// What the thread that looks for the apps is finding.
    inbox: Option<Receiver<Found>>,
    loading: bool,
    scroll: f32,
    view: Canvas,
    pieces: Vec<Piece>,
}

enum Found {
    Apps(Vec<(String, String)>),
    /// El icono de esa fila.
    Icon(usize, Pixels),
}

/// Un trozo de una pantalla: entra y sale por su lado.
#[derive(Clone)]
struct Piece {
    visual: Visual,
    /// Su sitio.
    home: Vector3,
    way: Way,
}

impl Piece {
    /// Tal como está colocado ahora.
    fn new(visual: Visual, way: Way) -> Result<Self> {
        let home = visual.Offset()?;
        Ok(Self { visual, home, way })
    }

    fn place(&self, scale: f32, show: bool) -> (Vector3, f32) {
        if show {
            return (self.home, 1.0);
        }
        let far = TRAVEL * scale;
        let (x, y) = match self.way {
            Way::Left => (-far, 0.0),
            Way::Right => (far, 0.0),
            Way::Up => (0.0, -far / 2.0),
            Way::Stay => (0.0, 0.0),
        };
        (v3(self.home.x + x, self.home.y + y), 0.0)
    }

    fn put(&self, scale: f32, show: bool) -> Result<()> {
        let (at, opacity) = self.place(scale, show);
        self.visual.SetOffset(at)?;
        self.visual.SetOpacity(opacity)
    }

    /// El mismo trozo, saliendo por otro lado.
    fn turned(&self, way: Way) -> Self {
        Self {
            way,
            ..self.clone()
        }
    }
}

impl Options {
    /// Lo que se ve ahora, para moverlo todo junto.
    fn all(&self) -> Vec<Piece> {
        let card = self.picker.as_ref().map_or(&self.rows, |p| &p.pieces);
        self.pieces.iter().chain(card).cloned().collect()
    }
}

impl Picker {
    fn start(ui: &Ui, hwnd: HWND, list: List) -> Result<Self> {
        let inbox = (list == List::Apps).then(|| Self::find_apps(hwnd));
        Ok(Self {
            list,
            rows: Vec::new(),
            loading: inbox.is_some(),
            inbox,
            scroll: 0.0,
            view: ui.canvas(1.0, 1.0)?,
            pieces: Vec::new(),
        })
    }

    /// Empieza a buscar las apps: los nombres llegan enseguida y los iconos, poco a poco.
    fn find_apps(hwnd: HWND) -> Receiver<Found> {
        let (found, inbox) = channel();
        let window = hwnd.0 as usize;
        apps::with_com(move || {
            let tell = |what| {
                let heard = found.send(what).is_ok();
                // SAFETY: si la ventana ya no existe, el mensaje se pierde sin más.
                let _ = unsafe {
                    PostMessageW(Some(HWND(window as _)), WM_FOUND, WPARAM(0), LPARAM(0))
                };
                heard
            };
            let all = pins::catalog(&pins::load());
            let targets: Vec<_> = all.iter().map(|a| a.1.clone()).collect();
            if !tell(Found::Apps(all)) {
                return;
            }
            for (i, target) in targets.iter().enumerate() {
                // Si han cerrado la lista, nadie escucha.
                if let Ok(icon) = apps::icon_of(target, PICKER_ICON)
                    && !tell(Found::Icon(i, icon))
                {
                    return;
                }
            }
        });
        inbox
    }

    /// La coloca en la tarjeta, a su tamaño.
    fn mount(mut self, ui: &Ui, inside: &ContainerVisual, size: Vector2) -> Result<Self> {
        self.view = ui.canvas(size.x, size.y)?;
        self.pieces.clear();
        for part in options::picker_parts(ui.scale, size) {
            let visual = ui.slice(&self.view, part.at, part.size)?;
            inside.Children()?.InsertAtTop(&visual)?;
            self.pieces.push(Piece::new(visual.cast()?, part.way)?);
        }
        let (view, long) = options::list_heights(ui.scale, size.y, self.rows.len());
        self.scroll = self.scroll.min((long - view).max(0.0));
        Ok(self)
    }

    fn remove(&self, inside: &ContainerVisual) -> Result<()> {
        let layers = inside.Children()?;
        for piece in &self.pieces {
            layers.Remove(&piece.visual)?;
        }
        Ok(())
    }
}

struct Tile {
    offer: Offer,
    pane: Pane,
    /// Su hueco en la lista: es lo que se mueve al cambiar de pantalla.
    slot: ContainerVisual,
    root: ContainerVisual,
    /// La miniatura cuesta pintarla; el nombre y el borde cambian a menudo.
    picture: Canvas,
    cover: Canvas,
}

/// Lo que se mueve encima de la hoja que se está poniendo. Va aparte: así no hay que
/// repintar la hoja en cada fotograma.
struct Light {
    tile: usize,
    canvas: Canvas,
    since: Instant,
}

/// What can be pressed in a sheet.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    /// The sheet itself.
    Body,
    /// The button that asks to delete the theme.
    Bin,
    /// The two answers to that question.
    Keep,
    Delete,
}

enum Busy {
    No,
    /// Con el aviso de si la escena no ha podido recibirlo.
    Opening(PathBuf, Instant, Receiver<String>),
    Restoring(Receiver<std::result::Result<String, String>>),
    /// Deleting a theme.
    Removing(PathBuf, Receiver<std::result::Result<(), String>>),
}

struct Panel {
    hwnd: HWND,
    ui: Ui,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    /// La pantalla de los temas y sus trozos.
    home: ContainerVisual,
    pieces: Vec<Piece>,
    header: Option<Canvas>,
    /// La lista, y dentro de ella lo que se desplaza.
    list: ContainerVisual,
    sheet: ContainerVisual,
    tiles: Vec<Tile>,
    props: Props,
    /// Con qué archivos se montó la lista: si cambian, se rehace.
    seen: Vec<(PathBuf, Option<SystemTime>)>,
    size: Vector2,
    scroll: f32,
    longest: f32,
    current: Option<PathBuf>,
    themed: bool,
    busy: Busy,
    light: Option<Light>,
    /// Desde cuándo está la escena poniendo un tema, lo haya pedido quien lo haya pedido.
    loading: Option<Instant>,
    /// Si las hojas se pintaron apagadas la última vez.
    dimmed: bool,
    options: Option<Options>,
    /// Cuántas apps hay en el dock.
    pinned: usize,
    /// La vista de ajustes que se está yendo.
    leaving: Option<Options>,
    problem: Option<String>,
    /// La hoja señalada. La siguiente a la última es el botón de ajustes.
    over: Option<usize>,
    pressed: Option<usize>,
    /// La elegida con el teclado.
    focus: Option<usize>,
    /// Which part of the sheet is pointed at and pressed.
    spot: Spot,
    pressed_spot: Spot,
    /// The sheet asking whether to delete its theme, and the answer chosen with the keyboard.
    asking: Option<(usize, Spot)>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

pub fn main() {
    if let Err(e) = run() {
        complain(&format!("No se pudo abrir Slopuify: {e}"));
    }
}

fn run() -> Result<()> {
    // SAFETY: un hwnd caducado solo hace fallar las llamadas.
    unsafe {
        if !offscreen()
            && let Ok(open) = FindWindowW(session::PANEL_CLASS, None)
            && session::is_outdated(open)
        {
            // Es de otra versión: la releva esta.
            let _ = PostMessageW(Some(open), WM_CLOSE, WPARAM(0), LPARAM(0));
        } else if !offscreen()
            && let Ok(open) = FindWindowW(session::PANEL_CLASS, None)
        {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return Ok(());
        }
    }
    let _queue = start_thread()?;
    let hwnd = create()?;
    let panel = Panel::new(hwnd)?;
    PANEL.with_borrow_mut(|p| *p = Some(panel));
    with(|p| p.arrange());
    // SAFETY: ventana de este hilo; bucle de mensajes estándar.
    unsafe {
        let how = if offscreen() {
            SW_SHOWNOACTIVATE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, how);
        SetTimer(Some(hwnd), WATCH, 200, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    PANEL.take();
    Ok(())
}

/// Hace algo con el panel. Si Windows nos llama en mitad de otra cosa, se salta.
fn with(f: impl FnOnce(&mut Panel) -> Result<()>) {
    PANEL.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut()
            && let Some(panel) = slot.as_mut()
            && let Err(e) = f(panel)
        {
            eprintln!("{e}");
        }
    });
}

const STYLE: WINDOW_STYLE = WS_OVERLAPPEDWINDOW;

fn create() -> Result<HWND> {
    // SAFETY: textos estáticos; los atributos describen variables locales.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let icon = |metric| {
            let side = GetSystemMetrics(metric);
            let name = windows::core::PCWSTR(ICON as *const u16);
            LoadImageW(
                Some(instance.into()),
                name,
                IMAGE_ICON,
                side,
                side,
                LR_SHARED,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default()
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(SM_CXICON),
            hIconSm: icon(SM_CXSMICON),
            lpszClassName: session::PANEL_CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            session::PANEL_CLASS,
            w!("Slopuify"),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            100,
            100,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        session::mark_build(hwnd);
        // La barra de título, del mismo color que la ventana: se ven como una pieza.
        let on = BOOL::from(true);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const on).cast(),
            4,
        );
        for (what, c) in [
            (DWMWA_CAPTION_COLOR, BACK),
            (DWMWA_BORDER_COLOR, SLATE_LIT),
            (DWMWA_TEXT_COLOR, QUIET),
        ] {
            let c = COLORREF(u32::from_le_bytes([c.r, c.g, c.b, 0]));
            let _ = DwmSetWindowAttribute(hwnd, what, (&raw const c).cast(), 4);
        }

        // En el centro del monitor donde Windows la haya puesto, y sin salirse.
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let work = info.rcWork;
        let (room_x, room_y) = (work.right - work.left, work.bottom - work.top);
        let wanted = outer(hwnd, SIZE);
        let (w, h) = (wanted.0.min(room_x), wanted.1.min(room_y));
        let far = if offscreen() { 10_000 } else { 0 };
        SetWindowPos(
            hwnd,
            None,
            work.left + (room_x - w) / 2 + far,
            work.top + (room_y - h) / 2,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
        Ok(hwnd)
    }
}

fn scale_of(hwnd: HWND) -> f32 {
    // SAFETY: consulta de solo lectura.
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

/// Tamaño de la ventana, con su marco, para que dentro quepa eso.
fn outer(hwnd: HWND, (w, h): (f32, f32)) -> (i32, i32) {
    let scale = scale_of(hwnd);
    let mut r = RECT {
        right: (w * scale) as i32,
        bottom: (h * scale) as i32,
        ..Default::default()
    };
    // SAFETY: `r` es local.
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let _ = AdjustWindowRectExForDpi(&mut r, STYLE, false, WINDOW_EX_STYLE(0), dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}

fn style(size: f32, weight: i32, color: Rgb) -> TextStyle {
    TextStyle {
        font: None,
        size,
        weight,
        italic: false,
        color: solid(color),
    }
}

fn solid(c: Rgb) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: 255,
    }
}

/// Cuánto se apaga la tarjeta mientras se pone un tema, y cuánto ocupa el logo de espera.
const VEIL: u8 = 0xB8;
const LOGO_SHARE: f32 = 0.5;

fn shade(alpha: u8) -> Color {
    Rgba {
        a: alpha,
        ..solid(Rgb::new(0, 0, 0))
    }
    .into()
}

fn veil(alpha: u8) -> Color {
    Rgba {
        a: alpha,
        ..solid(Rgb::new(255, 255, 255))
    }
    .into()
}

/// Cuándo se guardó cada tema.
fn stamps() -> Vec<(PathBuf, Option<SystemTime>)> {
    themes::all()
        .into_iter()
        .map(|f| {
            let saved = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
            (f, saved)
        })
        .collect()
}

impl Panel {
    fn new(hwnd: HWND) -> Result<Self> {
        let mut ui = Ui::new(Compositor::new()?, scale_of(hwnd))?;
        ui.font = FONT.into();
        let root = ui.c.CreateContainerVisual()?;
        let home = ui.c.CreateContainerVisual()?;
        let list = ui.c.CreateContainerVisual()?;
        list.SetClip(&ui.c.CreateInsetClip()?)?;
        let sheet = ui.c.CreateContainerVisual()?;
        list.Children()?.InsertAtTop(&sheet)?;
        let target = ui.attach(hwnd, &root)?;
        let mut facts = Facts::default();
        facts.update_sample();
        let desktop = apps::on_desktop(DESKTOP_MAX);
        // El uso de CPU se mide entre dos lecturas.
        std::thread::sleep(Duration::from_millis(60));
        facts.update_sample();
        let mut panel = Self {
            hwnd,
            ui,
            _target: target,
            root,
            home,
            pieces: Vec::new(),
            header: None,
            list,
            sheet,
            tiles: Vec::new(),
            props: Props {
                apps: Vec::new(),
                bin: App::own(Own::Bin),
                desktop,
                facts,
            },
            seen: Vec::new(),
            size: v2(0.0, 0.0),
            scroll: 0.0,
            longest: 0.0,
            current: session::current_theme(),
            themed: session::is_themed(),
            busy: Busy::No,
            light: None,
            loading: None,
            dimmed: false,
            options: None,
            pinned: 0,
            leaving: None,
            problem: None,
            over: None,
            pressed: None,
            focus: None,
            spot: Spot::Body,
            pressed_spot: Spot::Body,
            asking: None,
        };
        panel.read_dock();
        panel.load()?;
        Ok(panel)
    }

    /// Las apps del dock, para las miniaturas. Devuelve si han cambiado.
    fn read_dock(&mut self) -> bool {
        let pins = pins::load();
        self.pinned = pins.len();
        let mut old = std::mem::take(&mut self.props.apps);
        let before: Vec<_> = old.iter().map(|a| a.target.clone()).collect();
        self.props.apps = pins
            .iter()
            .filter_map(
                |p| match old.iter().position(|a| pins::same(&a.target, p)) {
                    Some(i) => Some(old.swap_remove(i)),
                    None => App::load(p).ok(),
                },
            )
            .take(APPS_MAX)
            .collect();
        !self.props.apps.iter().map(|a| &a.target).eq(&before)
    }

    /// Lee los temas y prepara una hoja para cada uno, y la última para Windows.
    fn load(&mut self) -> Result<()> {
        self.seen = stamps();
        let mut offers: Vec<Offer> = self
            .seen
            .iter()
            .map(|(file, _)| match Theme::load(file) {
                Ok(base) => {
                    let photo = base
                        .picture
                        .as_ref()
                        .and_then(|f| photo(f, preview::PHOTO).ok());
                    let mut ready = Ready {
                        file: file.clone(),
                        theme: base.clone(),
                        base,
                        settings: settings::load(file),
                        photo,
                    };
                    ready.tune();
                    Offer::Theme(Box::new(ready))
                }
                Err(e) => Offer::Broken(themes::folder(file), e.to_string()),
            })
            .collect();
        offers.push(Offer::Windows(
            snapshot::own_wallpaper().and_then(|f| photo(&f, preview::PHOTO).ok()),
        ));

        self.sheet.Children()?.RemoveAll()?;
        (self.over, self.pressed, self.focus) = (None, None, None);
        self.asking = None;
        let (panes, _) = grid::arrange(offers.len(), 100.0, 100.0, 1.0);
        self.tiles = offers
            .into_iter()
            .zip(panes)
            .map(|(offer, pane)| {
                let root = self.ui.c.CreateContainerVisual()?;
                let slot = self.ui.c.CreateContainerVisual()?;
                slot.Children()?.InsertAtTop(&root)?;
                self.sheet.Children()?.InsertAtTop(&slot)?;
                Ok(Tile {
                    offer,
                    pane,
                    slot,
                    root,
                    // De momento; `arrange` les da su tamaño.
                    picture: self.ui.canvas(1.0, 1.0)?,
                    cover: self.ui.canvas(1.0, 1.0)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(())
    }

    /// Ajusta todo al tamaño de la ventana y lo pinta de nuevo.
    fn arrange(&mut self) -> Result<()> {
        let mut r = RECT::default();
        // SAFETY: `r` es local.
        unsafe { GetClientRect(self.hwnd, &mut r)? };
        self.size = v2(r.right as f32, r.bottom as f32);
        if self.size.x < 50.0 || self.size.y < 50.0 {
            return Ok(()); // minimizada
        }
        let ui = &self.ui;
        let (top, margin) = (ui.px(HEADER), ui.px(MARGIN));
        let children = self.root.Children()?;
        children.RemoveAll()?;
        children.InsertAtTop(&ui.solid(self.size.x, self.size.y, opaque(BACK))?)?;
        children.InsertAtTop(&self.home)?;
        let children = self.home.Children()?;
        children.RemoveAll()?;
        self.pieces.clear();
        let header = ui.canvas(self.size.x, top)?;
        for part in options::header_parts(ui.scale, self.size.x) {
            let visual = ui.slice(&header, part.at, part.size)?;
            children.InsertAtTop(&visual)?;
            self.pieces.push(Piece::new(visual.cast()?, part.way)?);
        }
        self.header = Some(header);

        // La lista ocupa también los márgenes: las hojas crecen un poco al señalarlas.
        let view = v2(self.size.x, self.size.y - top);
        self.list.SetOffset(v3(0.0, top))?;
        self.list.SetSize(view)?;
        children.InsertAtTop(&self.list)?;
        let (panes, long) = grid::arrange(
            self.tiles.len(),
            view.x - 2.0 * margin,
            view.y - margin,
            ui.scale,
        );
        self.longest = (long + margin - view.y).max(0.0);
        for (tile, pane) in self.tiles.iter_mut().zip(panes) {
            let way = if pane.at.x + pane.size.x / 2.0 < view.x / 2.0 - margin {
                Way::Left
            } else {
                Way::Right
            };
            tile.slot.SetOffset(v3(margin + pane.at.x, pane.at.y))?;
            tile.slot.SetOpacity(1.0)?;
            self.pieces.push(Piece::new(tile.slot.cast()?, way)?);
            tile.root.SetSize(pane.size)?;
            tile.root
                .SetCenterPoint(v3(pane.size.x / 2.0, pane.size.y / 2.0))?;
            tile.picture = ui.canvas(pane.size.x, pane.size.y)?;
            tile.cover = ui.canvas(pane.size.x, pane.size.y)?;
            let layers = tile.root.Children()?;
            layers.RemoveAll()?;
            layers.InsertAtTop(&tile.picture.visual)?;
            layers.InsertAtTop(&tile.cover.visual)?;
            tile.pane = pane;
        }
        self.scroll_to(self.scroll)?;
        self.paint_pictures()?;
        // Con las hojas nuevas, la luz se vuelve a poner desde cero.
        self.light = None;
        self.paint_state()?;
        self.leaving = None;
        if let Some(o) = &self.options {
            self.open_options(o.tile)?;
            // Los temas esperan fuera, por si se vuelve a ellos.
            for piece in &self.pieces {
                piece.put(self.ui.scale, false)?;
            }
        }
        self.settle()
    }

    fn ready(&self, i: usize) -> Option<&Ready> {
        match &self.tiles.get(i)?.offer {
            Offer::Theme(ready) => Some(ready),
            _ => None,
        }
    }

    /// Los ajustes del tema puesto o, sin ninguno, del primero.
    fn toggle_options(&mut self) -> Result<()> {
        self.settle()?;
        if let Some(old) = self.options.take() {
            // Las miniaturas, con lo que se haya cambiado.
            self.paint_pictures()?;
            self.paint_state()?;
            self.home.SetIsVisible(true)?;
            self.glide(&old.all(), false)?;
            self.glide(&self.pieces, true)?;
            self.leaving = Some(old);
        } else {
            let themes = || (0..self.tiles.len()).filter(|i| self.ready(*i).is_some());
            let current = themes().find(|i| self.is_current(&self.tiles[*i].offer));
            let Some(tile) = current.or(themes().next()) else {
                return Ok(());
            };
            self.open_options(tile)?;
            if let Some(new) = &self.options {
                let all = new.all();
                for piece in &all {
                    piece.put(self.ui.scale, false)?;
                }
                self.glide(&self.pieces, false)?;
                self.glide(&all, true)?;
            }
        }
        // SAFETY: ventana de este hilo.
        unsafe { SetTimer(Some(self.hwnd), SETTLE, LEAVING, None) };
        Ok(())
    }

    /// Enciende la luz de la hoja que se está poniendo, o la quita si ya no hay ninguna.
    fn light_up(&mut self) -> Result<()> {
        let busy = self.tiles.iter().position(|t| self.is_busy(&t.offer));
        if self.light.as_ref().map(|l| l.tile) == busy {
            return Ok(());
        }
        if let Some(old) = self.light.take() {
            // SAFETY: ventana de este hilo; si no hay temporizador, solo falla.
            let _ = unsafe { KillTimer(Some(self.hwnd), SPIN) };
            // Si han cambiado las hojas, ya no está ahí.
            if let Some(tile) = self.tiles.get(old.tile) {
                let _ = tile.root.Children()?.Remove(&old.canvas.visual);
            }
        }
        let Some(i) = busy else {
            return Ok(());
        };
        let (tile, room) = (&self.tiles[i], self.ui.px(HALO));
        let size = tile.pane.size;
        let canvas = self.ui.canvas(size.x + 2.0 * room, size.y + 2.0 * room)?;
        canvas.visual.SetOffset(v3(-room, -room))?;
        tile.root.Children()?.InsertAtTop(&canvas.visual)?;
        self.light = Some(Light {
            tile: i,
            canvas,
            since: Instant::now(),
        });
        self.spin()?;
        if animations() {
            // SAFETY: ventana de este hilo.
            unsafe { SetTimer(Some(self.hwnd), SPIN, 10, None) };
        }
        Ok(())
    }

    /// Un fotograma de la luz y del logo de espera.
    fn spin(&self) -> Result<()> {
        let Some(light) = &self.light else {
            // SAFETY: ventana de este hilo; si no hay temporizador, solo falla.
            let _ = unsafe { KillTimer(Some(self.hwnd), SPIN) };
            return Ok(());
        };
        let Some(tile) = self.tiles.get(light.tile) else {
            return Ok(());
        };
        let (pane, hues) = (&tile.pane, HUES[light.tile % 4].map(opaque));
        self.ui.draw(&light.canvas, |pen| {
            let room = pen.px(HALO);
            let corners = pane.corners.map(|p| v2(p.x + room, p.y + room));
            let shape = pen.polygon(&corners, &pane.radii)?;
            let size = v2(pane.size.x + 2.0 * room, pane.size.y + 2.0 * room);
            // Velo negro sobre la tarjeta: lo que hay debajo se ve apagado mientras tanto.
            pen.fill(&shape, &pen.ink(shade(VEIL))?);
            let seconds = if animations() {
                let seconds = light.since.elapsed().as_secs_f32();
                loading::light(pen, &shape, size, &hues, seconds)?;
                seconds
            } else {
                loading::glow(pen, &shape, size, &hues)?;
                loading::STILL
            };
            // En el centro de la tarjeta, a un tamaño que se adapta a su lado menor.
            let side = pane.size.x.min(pane.size.y) * LOGO_SHARE;
            let at = v2(
                room + (pane.size.x - side) / 2.0,
                room + (pane.size.y - side) / 2.0,
            );
            loading::logo(pen, at, side, seconds)
        })
    }

    /// Mueve los trozos de una pantalla a su hueco o hacia su lado, uno detrás de otro.
    /// Salen desde donde estén: se puede volver a mitad de camino.
    fn glide(&self, pieces: &[Piece], show: bool) -> Result<()> {
        if !animations() {
            return pieces.iter().try_for_each(|p| p.put(self.ui.scale, show));
        }
        let c = &self.ui.c;
        // Se van con prisa y llegan frenando.
        let (curve, length, wait, step) = if show {
            ((v2(0.1, 0.8), v2(0.2, 1.0)), 420, 110, 22)
        } else {
            ((v2(0.5, 0.0), v2(0.9, 0.6)), 190, 0, 6)
        };
        let ease = c.CreateCubicBezierEasingFunction(curve.0, curve.1)?;
        for (i, piece) in pieces.iter().enumerate() {
            let (to, opacity) = piece.place(self.ui.scale, show);
            let delay = ms(wait + i as u64 * step);
            let slide = c.CreateVector3KeyFrameAnimation()?;
            slide.InsertKeyFrameWithEasingFunction(1.0, to, &ease)?;
            slide.SetDuration(ms(length))?;
            slide.SetDelayTime(delay)?;
            let fade = c.CreateScalarKeyFrameAnimation()?;
            fade.InsertKeyFrameWithEasingFunction(1.0, opacity, &ease)?;
            fade.SetDuration(ms(length))?;
            fade.SetDelayTime(delay)?;
            let visual = &piece.visual;
            visual.StartAnimation(&HSTRING::from("Offset"), &slide)?;
            visual.StartAnimation(&HSTRING::from("Opacity"), &fade)?;
        }
        Ok(())
    }

    /// Quita de en medio la pantalla que se ha ido.
    fn settle(&mut self) -> Result<()> {
        // SAFETY: ventana de este hilo; si no hay temporizador, solo falla.
        let _ = unsafe { KillTimer(Some(self.hwnd), SETTLE) };
        if let Some(old) = self.leaving.take() {
            // Si ya no está en el árbol, no hay nada que quitar.
            let _ = self.root.Children()?.Remove(&old.root);
        }
        if let Some(o) = &mut self.options
            && let Some(old) = o.closing.take()
        {
            old.remove(&o.inside)?;
        }
        self.home.SetIsVisible(self.options.is_none())
    }

    /// Monta la vista encima de todo, al tamaño de la ventana y ya en su sitio.
    fn open_options(&mut self, tile: usize) -> Result<()> {
        let ui = &self.ui;
        let root = ui.c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let mut pieces = Vec::new();
        let mut add = |visual: Visual, way| -> Result<()> {
            layers.InsertAtTop(&visual)?;
            pieces.push(Piece::new(visual, way)?);
            Ok(())
        };

        let (at, size) = options::picture(ui.scale, self.size);
        let picture = ui.canvas(size.x, size.y)?;
        picture.visual.SetOffset(v3(at.x, at.y))?;
        add(picture.visual.cast()?, Way::Left)?;
        let (at, size) = options::card(ui.scale, self.size);
        let card = ui.canvas(size.x, size.y)?;
        ui.draw(&card, |pen| options::paint_card(pen, size))?;
        card.visual.SetOffset(v3(at.x, at.y))?;
        add(card.visual.cast()?, Way::Right)?;
        let page = ui.canvas(self.size.x, self.size.y)?;
        for part in options::parts(ui.scale, self.size) {
            add(ui.slice(&page, part.at, part.size)?.cast()?, part.way)?;
        }
        let inside = ui.c.CreateContainerVisual()?;
        inside.SetOffset(v3(at.x, at.y))?;
        inside.SetSize(size)?;
        let clip = ui.c.CreateInsetClip()?;
        // Por los demás lados no estorba, y al entrar viene desde la derecha.
        clip.SetRightInset(-2.0 * ui.px(TRAVEL))?;
        inside.SetClip(&clip)?;
        layers.InsertAtTop(&inside)?;
        let mut rows = Vec::new();
        for part in options::row_parts(ui.scale, self.size) {
            let visual = ui.slice(&page, part.at, part.size)?;
            visual.SetOffset(v3(part.at.x - at.x, part.at.y - at.y))?;
            inside.Children()?.InsertAtTop(&visual)?;
            rows.push(Piece::new(visual.cast()?, part.way)?);
        }

        let children = self.root.Children()?;
        let mut picker = None;
        if let Some(old) = &mut self.options {
            let _ = children.Remove(&old.root);
            // La lista sigue abierta, con el tamaño nuevo.
            if let Some(p) = old.picker.take() {
                picker = Some(p.mount(ui, &inside, size)?);
                for row in &rows {
                    row.turned(Way::Left).put(ui.scale, false)?;
                }
            }
        }
        children.InsertAtTop(&root)?;
        let focus = self.options.as_ref().and_then(|o| o.focus);
        self.options = Some(Options {
            tile,
            root,
            pieces,
            inside,
            rows,
            picker,
            closing: None,
            page,
            picture,
            zones: Vec::new(),
            over: None,
            pressed: None,
            focus,
        });
        self.paint_setup()?;
        self.paint_options()
    }

    /// La miniatura de la vista de ajustes.
    fn paint_setup(&self) -> Result<()> {
        let Some(o) = &self.options else {
            return Ok(());
        };
        let Some(r) = self.ready(o.tile) else {
            return Ok(());
        };
        let (_, size) = options::picture(self.ui.scale, self.size);
        self.ui.draw(&o.picture, |pen| {
            options::paint_picture(pen, size, |frame| {
                preview::theme(pen, frame, &r.theme, r.photo.as_ref(), &self.props)
            })
        })
    }

    /// The cards of the theme in view: they change with it.
    fn list_widgets(&mut self) {
        let Some(tile) = self.options.as_ref().map(|o| o.tile) else {
            return;
        };
        let (scale, size) = (self.ui.scale, self.size);
        let widgets = self.ready(tile).map(|r| r.theme.widgets());
        if let Some(p) = self.options.as_mut().and_then(|o| o.picker.as_mut())
            && p.list == List::Widgets
        {
            p.rows = widgets
                .unwrap_or_default()
                .into_iter()
                .map(|w| Choice {
                    target: w.name.clone(),
                    name: w.name,
                    icon: Icon::Widget(w.kind),
                    on: w.on,
                })
                .collect();
            let (_, card) = options::card(scale, size);
            let (view, long) = options::list_heights(scale, card.y, p.rows.len());
            p.scroll = p.scroll.min((long - view).max(0.0));
        }
    }

    fn paint_options(&mut self) -> Result<()> {
        self.list_widgets();
        let Some(o) = &self.options else {
            return Ok(());
        };
        let Some(r) = self.ready(o.tile) else {
            return Ok(());
        };
        let themes = (0..self.tiles.len()).filter(|i| self.ready(*i).is_some());
        let subject = Subject {
            name: &r.theme.name,
            base: &r.base,
            theme: &r.theme,
            settings: &r.settings,
            current: self.current.as_ref() == Some(&r.file),
            several: themes.count() > 1,
            problem: self.problem.as_deref(),
            apps: self.pinned,
        };
        let mut zones = Vec::new();
        self.ui.draw(&o.page, |pen| {
            zones = options::paint(pen, self.size, &subject, o.over, o.focus)?;
            Ok(())
        })?;
        if let Some(p) = &o.picker {
            let (at, size) = options::card(self.ui.scale, self.size);
            // Las opciones de debajo ya no están.
            zones.retain(|z| matches!(z.act, Act::Back | Act::Step(_)));
            let picker = options::Picker {
                list: p.list,
                size,
                rows: &p.rows,
                scroll: p.scroll,
                loading: p.loading,
            };
            self.ui.draw(&p.view, |pen| {
                zones.extend(options::paint_picker(pen, at, &picker, o.over, o.focus)?);
                Ok(())
            })?;
        }
        if let Some(o) = &mut self.options {
            o.zones = zones;
        }
        Ok(())
    }

    /// Into a list, or out of it.
    fn toggle_picker(&mut self, open: Option<List>) -> Result<()> {
        self.settle()?;
        let (_, size) = options::card(self.ui.scale, self.size);
        let Some(o) = &mut self.options else {
            return Ok(());
        };
        if o.picker.is_some() == open.is_some() {
            return Ok(());
        }
        (o.over, o.pressed) = (None, None);
        let left: Vec<_> = o.rows.iter().map(|r| r.turned(Way::Left)).collect();
        if let Some(list) = open {
            let picker =
                Picker::start(&self.ui, self.hwnd, list)?.mount(&self.ui, &o.inside, size)?;
            let pieces = picker.pieces.clone();
            o.picker = Some(picker);
            // Con el teclado se sigue desde el botón de volver.
            o.focus = o.focus.map(|_| Act::ListBack);
            for piece in &pieces {
                piece.put(self.ui.scale, false)?;
            }
            self.paint_options()?;
            self.glide(&left, false)?;
            self.glide(&pieces, true)?;
        } else if let Some(old) = o.picker.take() {
            o.focus = o.focus.map(|_| Act::Open(old.list));
            let pieces = old.pieces.clone();
            o.closing = Some(old);
            self.paint_options()?;
            self.glide(&pieces, false)?;
            self.glide(&left, true)?;
        }
        // SAFETY: ventana de este hilo.
        unsafe { SetTimer(Some(self.hwnd), SETTLE, LEAVING, None) };
        Ok(())
    }

    /// Recoge lo que ha encontrado el hilo de las apps.
    fn collect(&mut self) -> Result<()> {
        let Some(p) = self.options.as_mut().and_then(|o| o.picker.as_mut()) else {
            return Ok(());
        };
        let Some(inbox) = &p.inbox else {
            return Ok(());
        };
        let mut news = false;
        while let Ok(found) = inbox.try_recv() {
            news = true;
            match found {
                Found::Apps(apps) => {
                    let pins = pins::load();
                    p.loading = false;
                    p.rows = apps
                        .into_iter()
                        .map(|(name, target)| Choice {
                            on: pins.iter().any(|t| pins::same(t, &target)),
                            name,
                            target,
                            icon: Icon::Pending,
                        })
                        .collect();
                }
                Found::Icon(i, icon) => {
                    if let Some(row) = p.rows.get_mut(i) {
                        row.icon = Icon::App(icon);
                    }
                }
            }
        }
        if news { self.paint_options() } else { Ok(()) }
    }

    /// Puts on or takes off what is in that row.
    fn choose(&mut self, row: usize) -> Result<()> {
        let Some(o) = &self.options else {
            return Ok(());
        };
        let Some(p) = &o.picker else {
            return Ok(());
        };
        match (p.list, p.rows.get(row)) {
            (List::Apps, _) => self.choose_app(row),
            (List::Widgets, Some(widget)) => {
                let (tile, name, on) = (o.tile, widget.target.clone(), !widget.on);
                self.adjust(tile, |r| r.settings.set_widget(&r.base, &name, on))
            }
            (List::Widgets, None) => Ok(()),
        }
    }

    /// Pone o quita una app. Las nuevas van al final.
    fn choose_app(&mut self, row: usize) -> Result<()> {
        let Some(p) = self.options.as_mut().and_then(|o| o.picker.as_mut()) else {
            return Ok(());
        };
        let Some(target) = p.rows.get(row).map(|r| r.target.clone()) else {
            return Ok(());
        };
        // Se lee otra vez: el dock también cambia la lista al arrastrar.
        let mut pins = pins::load();
        let on = !pins.iter().any(|t| pins::same(t, &target));
        if on {
            pins.push(target);
        } else {
            pins.retain(|t| !pins::same(t, &target));
        }
        self.problem = pins::save(&pins).err();
        if self.problem.is_none() {
            p.rows[row].on = on;
            session::reload_dock();
            self.read_dock();
        }
        self.paint_setup()?;
        self.paint_options()
    }

    fn scroll_picker(&mut self, by: f32) -> Result<()> {
        let (_, size) = options::card(self.ui.scale, self.size);
        let Some(p) = self.options.as_mut().and_then(|o| o.picker.as_mut()) else {
            return Ok(());
        };
        let (view, long) = options::list_heights(self.ui.scale, size.y, p.rows.len());
        let to = (p.scroll + by).clamp(0.0, (long - view).max(0.0)).round();
        if std::mem::replace(&mut p.scroll, to) == to {
            return Ok(());
        }
        self.paint_options()
    }

    fn act(&mut self, act: Act) -> Result<()> {
        let Some(tile) = self.options.as_ref().map(|o| o.tile) else {
            return Ok(());
        };
        match act {
            Act::Back => return self.toggle_options(),
            Act::Open(list) => return self.toggle_picker(Some(list)),
            Act::ListBack => return self.toggle_picker(None),
            Act::Row(row) => return self.choose(row),
            Act::Step(forward) => {
                let n = self.tiles.len();
                let step = if forward { 1 } else { n - 1 };
                let next = (1..=n)
                    .map(|k| (tile + k * step) % n)
                    .find(|i| self.ready(*i).is_some());
                if let (Some(o), Some(next)) = (&mut self.options, next) {
                    o.tile = next;
                }
            }
            _ => {
                return self.adjust(tile, |r| {
                    options::change(act, &r.base, &r.theme, &mut r.settings);
                });
            }
        }
        self.paint_setup()?;
        self.paint_options()
    }

    /// Changes the settings of the theme in that sheet, and saves them.
    fn adjust(&mut self, tile: usize, change: impl FnOnce(&mut Ready)) -> Result<()> {
        let Offer::Theme(r) = &mut self.tiles[tile].offer else {
            return Ok(());
        };
        let before = r.settings.clone();
        change(r);
        if r.settings == before {
            return Ok(());
        }
        self.problem = settings::save(&r.file, &r.settings).err();
        if self.problem.is_some() {
            // Lo que se ve tiene que ser lo que hay guardado.
            r.settings = before;
        } else {
            r.tune();
            session::settings_changed(&r.file);
        }
        self.paint_setup()?;
        self.paint_options()
    }

    fn scroll_to(&mut self, wanted: f32) -> Result<()> {
        self.scroll = wanted.clamp(0.0, self.longest).round();
        self.sheet.SetOffset(v3(0.0, -self.scroll))
    }

    fn paint_pictures(&self) -> Result<()> {
        let strip = self.ui.px(STRIP);
        for Tile {
            offer,
            pane,
            picture,
            ..
        } in &self.tiles
        {
            let frame = Frame {
                size: pane.size,
                top: pane.clear_top(),
                bottom: pane.clear_bottom() - strip,
                wide: preview::DESKTOP,
            };
            self.ui.draw(picture, |pen| {
                let shape = pen.polygon(&pane.corners, &pane.radii)?;
                pen.clipped(&shape, || match offer {
                    Offer::Theme(r) => {
                        preview::theme(pen, frame, &r.theme, r.photo.as_ref(), &self.props)
                    }
                    Offer::Windows(photo) => {
                        preview::windows(pen, frame, photo.as_ref(), &self.props)
                    }
                    Offer::Broken(_, why) => {
                        pen.rect(0.0, 0.0, frame.size.x, frame.size.y, opaque(DARK))?;
                        let x = pen.px(24.0);
                        let mut y = frame.top + pen.px(36.0);
                        let title = style(16.0, 600, WRONG);
                        pen.write("Este tema tiene errores", v2(x, y), &title, Align::Left)?;
                        let text = style(13.0, 400, QUIET);
                        for line in wrap(pen, why, &text, frame.size.x - 2.0 * x)? {
                            y += pen.px(22.0);
                            if y > frame.bottom - pen.px(12.0) {
                                break;
                            }
                            pen.write(&line, v2(x, y), &text, Align::Left)?;
                        }
                        Ok(())
                    }
                })
            })?;
        }
        Ok(())
    }

    /// Si esa hoja es lo que hay ahora en el escritorio.
    fn is_current(&self, offer: &Offer) -> bool {
        match offer {
            Offer::Theme(r) => self.current.as_ref() == Some(&r.file),
            Offer::Windows(_) => !self.themed,
            Offer::Broken(..) => false,
        }
    }

    fn is_busy(&self, offer: &Offer) -> bool {
        match (&self.busy, offer) {
            (Busy::Opening(wanted, ..), Offer::Theme(r)) => *wanted == r.file,
            (Busy::Restoring(_), Offer::Windows(_)) => true,
            (Busy::Removing(file, _), Offer::Theme(r)) => *file == r.file,
            // Lo han pedido desde el dock.
            (Busy::No, Offer::Theme(_)) => self.locked() && self.is_current(offer),
            _ => false,
        }
    }

    /// Mientras se pone un tema no se puede pedir otro. Si no acaba nunca, se suelta: hay
    /// que poder restaurar Windows.
    fn locked(&self) -> bool {
        !matches!(self.busy, Busy::No)
            || self.loading.is_some_and(|since| since.elapsed() < PATIENCE)
    }

    /// Lo que cambia al usarla: cabecera, nombres y bordes.
    fn paint_state(&mut self) -> Result<()> {
        self.paint_header()?;
        (0..self.tiles.len()).try_for_each(|i| self.paint_cover(i))?;
        self.light_up()
    }

    fn paint_header(&self) -> Result<()> {
        let Some(header) = &self.header else {
            return Ok(());
        };
        let last = self.tiles.len();
        let (hint, color) = match (&self.problem, self.current.is_some()) {
            (None, _) if self.locked() => ("Un momento: Windows está cambiando", QUIET),
            (Some(problem), _) => (problem.lines().next().unwrap_or_default(), WRONG),
            (None, true) => ("Apps y más opciones: clic derecho en el dock", QUIET),
            (None, false) => ("Elige un escritorio", QUIET),
        };
        self.ui.draw(header, |pen| {
            let (left, middle) = (pen.px(MARGIN), pen.px(HEADER) / 2.0 - pen.px(4.0));
            let side = pen.px(54.0);
            pen.svg(LOGO, LOGO_SIDE, v2(left, middle - side / 2.0), side)?;
            let name = v2(left + side + pen.px(14.0), middle);
            pen.write("SlopUiFy", name, &style(30.0, 600, TEXT), Align::Left)?;
            let (lit, focus) = (self.over == Some(last), self.focus == Some(last));
            options::paint_corner(pen, self.size.x, "\u{E713}", lit, focus)?;
            let (corner, _) = options::corner(pen.scale, self.size.x);
            let end = v2(corner.x - pen.px(16.0), middle);
            pen.write(hint, end, &style(15.0, 400, color), Align::Right)?;
            Ok(())
        })
    }

    fn state(&self, offer: &Offer) -> &'static str {
        match (offer, self.is_busy(offer), self.is_current(offer)) {
            (Offer::Broken(..), ..) => "No se puede poner",
            (Offer::Theme(_), true, _) if matches!(self.busy, Busy::Removing(..)) => "Borrando…",
            (Offer::Theme(_), true, _) => "Poniendo…",
            (Offer::Theme(_), _, true) => "Puesto",
            (Offer::Theme(_), ..) => "Poner",
            (Offer::Windows(_), true, _) => "Restaurando…",
            (Offer::Windows(_), _, true) => "Sin tema",
            (Offer::Windows(_), ..) => "Restaurar",
        }
    }

    fn paint_cover(&self, i: usize) -> Result<()> {
        let Some(tile) = self.tiles.get(i) else {
            return self.paint_header();
        };
        let Tile {
            offer, pane, cover, ..
        } = tile;
        let busy = self.is_busy(offer);
        // Hasta que no acaba de ponerse, no está puesto.
        let current = self.is_current(offer) && !busy;
        // Apagada: mientras se pone otro tema, no se puede pulsar.
        let off = self.locked() && !busy;
        tile.root.SetOpacity(if off { 0.4 } else { 1.0 })?;
        let lit = self.over == Some(i) && !current && self.can_use(offer);
        let name = match offer {
            Offer::Theme(r) => r.theme.name.as_str(),
            Offer::Broken(folder, _) => folder.as_str(),
            Offer::Windows(_) => "Tu Windows",
        };
        let state = self.state(offer);
        let hues = HUES[i % 4].map(opaque);
        let asking = self.asking.filter(|(tile, _)| *tile == i);
        // It shows up when needed: a row of bins would be the first thing seen.
        let bin = self.can_delete(i)
            && (self.over == Some(i)
                || self.focus == Some(i)
                || matches!(offer, Offer::Broken(..)));
        let spot = (self.over == Some(i)).then_some(self.spot);
        self.ui.draw(cover, |pen| {
            let shape = pen.polygon(&pane.corners, &pane.radii)?;
            let strip = pen.px(STRIP);
            let w = pane.size.x;
            let rainbow = pen.gradient(v2(0.0, 0.0), pane.size, &hues)?;
            pen.clipped(&shape, || {
                // Paralela al corte, como si la hoja tuviera un zócalo.
                let foot = [
                    v2(0.0, pane.floor(0.0) - strip),
                    v2(w, pane.floor(w) - strip),
                    v2(w, pane.size.y),
                    v2(0.0, pane.size.y),
                ];
                let foot = pen.polygon(&foot, &[0.0; 4])?;
                let across = pen.gradient(v2(0.0, 0.0), v2(w, 0.0), &hues)?;
                if current {
                    pen.fill(&foot, &across);
                } else {
                    let slate = if lit || busy { SLATE_LIT } else { SLATE };
                    pen.fill(&foot, &pen.ink(opaque(slate))?);
                }
                // La mitad de fuera de la línea la quita el recorte.
                let (brush, thick) = match (self.focus == Some(i), current || lit) {
                    (true, _) => (pen.ink(opaque(TEXT))?, 7.0),
                    (_, true) => (rainbow, 5.0),
                    _ => (pen.ink(veil(0x24))?, 2.0),
                };
                pen.outline(&shape, &brush, pen.px(thick));
                Ok(())
            })?;
            let at = |x: f32| v2(x, pane.floor(x) - strip / 2.0);
            let (title, word) = match (current, lit || busy) {
                (true, _) => (DARK, DARK),
                (_, true) => (TEXT, TEXT),
                _ => (TEXT, QUIET),
            };
            let pad = pen.px(PAD);
            pen.write(name, at(pad), &style(18.0, 600, title), Align::Left)?;
            let label = style(14.0, 600, word);
            let wide = pen.write(state, at(w - pad), &label, Align::Right)?;
            if current {
                let mut tick = label;
                tick.font = Some("Segoe Fluent Icons".into());
                let x = w - pad - wide - pen.px(8.0);
                pen.write("\u{E73E}", at(x), &tick, Align::Right)?;
            }
            if let Some((_, chosen)) = asking {
                let chosen = (self.focus == Some(i)).then_some(chosen);
                return ask(pen, pane, &shape, name, current, spot, chosen);
            }
            if bin {
                let (at, side) = pane.bin(pen.scale);
                let lit = spot == Some(Spot::Bin);
                let back = if lit { opaque(DANGER) } else { shade(0xA0) };
                pen.round(at.x, at.y, side, side, pen.px(10.0), back)?;
                let mut symbol = style(16.0, 400, if lit { DARK } else { TEXT });
                symbol.font = Some("Segoe Fluent Icons".into());
                let middle = v2(at.x + side / 2.0, at.y + side / 2.0);
                pen.write("\u{E74D}", middle, &symbol, Align::Center)?;
            }
            Ok(())
        })
    }

    /// The file of the theme in that sheet, even if it has errors.
    fn file(&self, i: usize) -> Option<&PathBuf> {
        self.seen.get(i).map(|(file, _)| file)
    }

    fn can_delete(&self, i: usize) -> bool {
        !self.locked()
            && self
                .file(i)
                .is_some_and(|f| themes::own_folder(f).is_some())
    }

    /// Opens or closes the question in a sheet.
    fn ask_about(&mut self, tile: Option<usize>) -> Result<()> {
        // Deleting is never the answer by default.
        let before = std::mem::replace(&mut self.asking, tile.map(|i| (i, Spot::Keep)));
        self.spot = Spot::Body;
        for i in before.map(|(i, _)| i).into_iter().chain(tile) {
            self.paint_cover(i)?;
            self.lift(i)?;
        }
        Ok(())
    }

    fn delete(&mut self, i: usize) -> Result<()> {
        self.ask_about(None)?;
        let Some(file) = self.file(i).filter(|_| self.can_delete(i)).cloned() else {
            return Ok(());
        };
        self.problem = None;
        // If it is on, Windows has to be restored first, and that takes a couple of seconds.
        let (done, result) = channel();
        let (hwnd, theme) = (self.hwnd.0 as usize, file.clone());
        std::thread::spawn(move || {
            let _ = done.send(session::remove_theme(&theme));
            // SAFETY: if the window is gone, the message is simply lost.
            let _ =
                unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_RESTORED, WPARAM(0), LPARAM(0)) };
        });
        self.busy = Busy::Removing(file, result);
        self.paint_state()
    }

    fn can_use(&self, offer: &Offer) -> bool {
        !self.locked() && !self.is_current(offer) && !matches!(offer, Offer::Broken(..))
    }

    fn at(&self, x: f32, y: f32) -> (Option<usize>, Spot) {
        let nothing = (None, Spot::Body);
        let (corner, side) = options::corner(self.ui.scale, self.size.x);
        if (corner.x..corner.x + side).contains(&x) && (corner.y..corner.y + side).contains(&y) {
            return (Some(self.tiles.len()), Spot::Body);
        }
        let (x, y) = (x - self.ui.px(MARGIN), y - self.ui.px(HEADER));
        if y < 0.0 {
            return nothing;
        }
        let y = y + self.scroll;
        let Some(i) = self.tiles.iter().position(|t| t.pane.contains(x, y)) else {
            return nothing;
        };
        let pane = &self.tiles[i].pane;
        let inside = |(at, size): (Vector2, Vector2)| {
            let (x, y) = (x - pane.at.x - at.x, y - pane.at.y - at.y);
            (0.0..size.x).contains(&x) && (0.0..size.y).contains(&y)
        };
        let spot = if self.asking.is_some_and(|(tile, _)| tile == i) {
            let [keep, delete] = pane.answers(self.ui.scale);
            match (inside(keep), inside(delete)) {
                (true, _) => Spot::Keep,
                (_, true) => Spot::Delete,
                _ => Spot::Body,
            }
        } else {
            let (at, side) = pane.bin(self.ui.scale);
            if self.can_delete(i) && inside((at, v2(side, side))) {
                Spot::Bin
            } else {
                Spot::Body
            }
        };
        (Some(i), spot)
    }

    fn point(&mut self, (over, spot): (Option<usize>, Spot)) -> Result<()> {
        if (self.over, self.spot) == (over, spot) {
            return Ok(());
        }
        self.spot = spot;
        let before = std::mem::replace(&mut self.over, over).filter(|i| Some(*i) != over);
        for i in before.into_iter().chain(over) {
            self.paint_cover(i)?;
            self.lift(i)?;
        }
        Ok(())
    }

    /// La hoja señalada se acerca un poco; pulsada, se hunde.
    fn lift(&self, i: usize) -> Result<()> {
        let Some(tile) = self.tiles.get(i) else {
            return Ok(());
        };
        let asking = self.asking.is_some_and(|(tile, _)| tile == i);
        let usable = self.can_use(&tile.offer) && !asking;
        let to = match (usable && self.over == Some(i), self.pressed == Some(i)) {
            (true, true) => 0.992,
            (true, false) => 1.012,
            _ => 1.0,
        };
        let to = Vector3 {
            x: to,
            y: to,
            z: 1.0,
        };
        if !animations() {
            return tile.root.SetScale(to);
        }
        let slide = self.ui.c.CreateVector3KeyFrameAnimation()?;
        let ease = self
            .ui
            .c
            .CreateCubicBezierEasingFunction(v2(0.2, 0.0), v2(0.0, 1.0))?;
        slide.InsertKeyFrameWithEasingFunction(1.0, to, &ease)?;
        slide.SetDuration(ms(180))?;
        // La señalada, por encima de sus vecinas.
        if usable && self.over == Some(i) {
            let layers = self.sheet.Children()?;
            layers.Remove(&tile.slot)?;
            layers.InsertAtTop(&tile.slot)?;
        }
        tile.root.StartAnimation(&HSTRING::from("Scale"), &slide)
    }

    fn use_tile(&mut self, i: usize) -> Result<()> {
        if i == self.tiles.len() {
            return self.toggle_options();
        }
        let Some(tile) = self.tiles.get(i).filter(|t| self.can_use(&t.offer)) else {
            return Ok(());
        };
        self.problem = None;
        match &tile.offer {
            Offer::Theme(r) => {
                // La escena puede tardar en contestar: aparte, para no congelar la ventana.
                let (failed, why) = channel();
                let file = r.file.clone();
                std::thread::spawn(move || {
                    if let Err(e) = session::open_theme(&file) {
                        let _ = failed.send(e);
                    }
                });
                self.busy = Busy::Opening(r.file.clone(), Instant::now(), why);
            }
            Offer::Windows(_) => {
                // Tarda un par de segundos: aparte, para que la ventana siga viva.
                let (done, result) = channel();
                let hwnd = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    let _ = done.send(session::restore_windows());
                    // SAFETY: si la ventana ya no existe, el mensaje se pierde sin más.
                    let _ = unsafe {
                        PostMessageW(Some(HWND(hwnd as _)), WM_RESTORED, WPARAM(0), LPARAM(0))
                    };
                });
                self.busy = Busy::Restoring(result);
            }
            Offer::Broken(..) => {}
        }
        self.paint_state()?;
        self.lift(i)
    }

    /// Mira qué hay puesto: también se puede cambiar desde el dock o la terminal.
    fn watch(&mut self) -> Result<()> {
        let now = (session::current_theme(), session::is_themed());
        let mut changed = now != (self.current.clone(), self.themed);
        let loading = session::is_busy();
        if loading {
            self.loading.get_or_insert(Instant::now());
        } else {
            self.loading = None;
        }
        (self.current, self.themed) = now;
        match &self.busy {
            Busy::Opening(wanted, since, failed) => {
                if let Ok(why) = failed.try_recv() {
                    self.busy = Busy::No;
                    self.problem = Some(why);
                    changed = true;
                } else if self.current.as_ref() == Some(wanted) && !loading {
                    self.busy = Busy::No;
                    changed = true;
                } else if since.elapsed() > PATIENCE {
                    self.busy = Busy::No;
                    self.problem = Some("El tema no ha llegado a ponerse. Prueba otra vez.".into());
                    changed = true;
                }
            }
            Busy::Restoring(result) => {
                if let Ok(result) = result.try_recv() {
                    self.problem = result.err();
                    self.busy = Busy::No;
                    changed = true;
                }
            }
            Busy::No | Busy::Removing(..) => {}
        }
        if let Busy::Removing(_, result) = &self.busy
            && let Ok(result) = result.try_recv()
        {
            self.problem = result.err();
            self.busy = Busy::No;
            changed = true;
            self.refresh()?;
        }
        let locked = self.locked();
        changed |= std::mem::replace(&mut self.dimmed, locked) != locked;
        let minute = self.props.facts.now.minute;
        self.props.facts.update_sample();
        if self.props.facts.now.minute != minute {
            self.paint_pictures()?;
            self.paint_setup()?;
        }
        if changed {
            self.paint_state()?;
            if let Some(i) = self.over {
                self.lift(i)?;
            }
            self.paint_options()?;
        }
        Ok(())
    }

    /// Al volver a la ventana: puede haber temas nuevos o cambiados.
    fn refresh(&mut self) -> Result<()> {
        if self.seen != stamps() {
            let file = |p: &Self| {
                let tile = p.options.as_ref()?.tile;
                p.ready(tile).map(|r| r.file.clone())
            };
            let open = file(self);
            self.load()?;
            // El mismo tema puede haber cambiado de sitio, o ya no estar.
            let place = (0..self.tiles.len()).find(|i| {
                self.ready(*i)
                    .is_some_and(|r| Some(&r.file) == open.as_ref())
            });
            match (&mut self.options, place) {
                (Some(o), Some(place)) => o.tile = place,
                (options, _) => *options = None,
            }
            self.arrange()?;
        }
        // También se cambian arrastrando en el dock.
        if self.read_dock() {
            self.paint_pictures()?;
            self.paint_setup()?;
            self.paint_options()?;
        }
        self.watch()
    }

    /// El ratón está en ese punto, o fuera de la ventana.
    fn mouse(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        let Some(o) = &mut self.options else {
            let over = at.map_or((None, Spot::Body), |(x, y)| self.at(x, y));
            return self.point(over);
        };
        let over = at.and_then(|(x, y)| o.zones.iter().find(|z| z.contains(x, y)));
        let over = over.map(|z| z.act);
        if o.over == over {
            return Ok(());
        }
        o.over = over;
        self.paint_options()
    }

    fn press(&mut self) -> Result<()> {
        if let Some(o) = &mut self.options {
            o.pressed = o.over;
            if o.focus.take().is_some() {
                return self.paint_options();
            }
            return Ok(());
        }
        (self.pressed, self.pressed_spot) = (self.over, self.spot);
        // Con el ratón, el marco del teclado sobra.
        if let Some(i) = self.focus.take() {
            self.paint_cover(i)?;
        }
        self.over.map_or(Ok(()), |i| self.lift(i))
    }

    fn release(&mut self) -> Result<()> {
        if let Some(o) = &mut self.options {
            return match (o.pressed.take(), o.over) {
                (Some(pressed), Some(over)) if pressed == over => self.act(over),
                _ => Ok(()),
            };
        }
        let pressed = self.pressed.take();
        if let Some(i) = pressed {
            self.lift(i)?;
        }
        if pressed.is_none() || pressed != self.over || self.pressed_spot != self.spot {
            return Ok(());
        }
        match (pressed, self.spot) {
            (Some(i), Spot::Bin) => self.ask_about(Some(i)),
            (Some(i), Spot::Delete) => self.delete(i),
            // While it asks, anywhere else means no.
            _ if self.asking.is_some() => self.ask_about(None),
            (Some(i), _) => self.use_tile(i),
            _ => Ok(()),
        }
    }

    /// Si lo señalado se puede pulsar.
    fn clickable(&self) -> bool {
        match (&self.options, self.over) {
            (Some(o), _) => o.over.is_some(),
            _ if self.spot != Spot::Body => true,
            _ if self.asking.is_some() => false,
            (None, Some(i)) => self.tiles.get(i).is_none_or(|t| self.can_use(&t.offer)),
            _ => false,
        }
    }

    fn key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        // SAFETY: consulta del teclado.
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        if let Some(o) = &mut self.options {
            let n = o.zones.len();
            let at = o
                .focus
                .and_then(|f| o.zones.iter().position(|z| z.act == f));
            // En la lista se baja también por lo que no se ve.
            if let (Some(p), Some(Act::Row(row))) = (&o.picker, o.focus)
                && matches!(key, VK_UP | VK_DOWN)
                && let Some(next) = match key {
                    VK_UP => row.checked_sub(1),
                    _ => Some(row + 1).filter(|r| *r < p.rows.len()),
                }
            {
                let (_, size) = options::card(self.ui.scale, self.size);
                let to = options::scroll_for(self.ui.scale, size.y, p.scroll, next);
                let by = to - p.scroll;
                o.focus = Some(Act::Row(next));
                self.scroll_picker(by)?;
                return self.paint_options();
            }
            let to = match (key, at) {
                (VK_ESCAPE, _) if o.picker.is_some() => return self.act(Act::ListBack),
                (VK_ESCAPE, _) => return self.act(Act::Back),
                (VK_RETURN | VK_SPACE, Some(i)) => {
                    let act = o.zones[i].act;
                    return self.act(act);
                }
                (VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT, None) => 0,
                // Con el tabulador, la lista cuenta como una parada.
                (VK_TAB, Some(_)) if !shift && matches!(o.focus, Some(Act::Row(_))) => 0,
                (VK_TAB, Some(i)) if shift && matches!(o.focus, Some(Act::Row(_))) => {
                    let list = |z: &Zone| matches!(z.act, Act::Row(_));
                    o.zones.iter().position(list).unwrap_or(i).saturating_sub(1)
                }
                (VK_TAB, Some(i)) if shift => (i + n - 1) % n,
                (VK_UP | VK_LEFT, Some(i)) => (i + n - 1) % n,
                (VK_TAB | VK_DOWN | VK_RIGHT, Some(i)) => (i + 1) % n,
                _ => return Ok(()),
            };
            o.focus = o.zones.get(to).map(|z| z.act);
            return self.paint_options();
        }
        if let Some((i, chosen)) = self.asking {
            match key {
                VK_ESCAPE => return self.ask_about(None),
                VK_RETURN | VK_SPACE if chosen == Spot::Delete => return self.delete(i),
                VK_RETURN | VK_SPACE => return self.ask_about(None),
                VK_LEFT | VK_RIGHT | VK_TAB => {
                    let other = match chosen {
                        Spot::Delete => Spot::Keep,
                        _ => Spot::Delete,
                    };
                    self.asking = Some((i, other));
                    self.focus = Some(i);
                    return self.paint_cover(i);
                }
                _ => return Ok(()),
            }
        }
        // El último es el botón de ajustes.
        let last = self.tiles.len();
        let from = self.focus;
        if key == VK_DELETE {
            let tile = from.filter(|i| self.can_delete(*i));
            return tile.map_or(Ok(()), |i| self.ask_about(Some(i)));
        }
        let to = match (key, from) {
            (VK_RETURN | VK_SPACE, Some(i)) => return self.use_tile(i),
            (VK_ESCAPE, _) => None,
            (VK_TAB, Some(i)) if shift => Some(i.checked_sub(1).unwrap_or(last)),
            (VK_TAB, Some(i)) => Some((i + 1) % (last + 1)),
            (VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, None) => Some(0),
            (VK_LEFT, Some(i)) => Some(i.saturating_sub(1)),
            (VK_RIGHT, Some(i)) => Some((i + 1).min(last)),
            (VK_UP, Some(i)) => Some(if i >= 2 { i - 2 } else { i }),
            (VK_DOWN, Some(i)) => Some(if i + 2 <= last { i + 2 } else { i }),
            _ => return Ok(()),
        };
        self.focus = to;
        for i in from.into_iter().chain(to) {
            self.paint_cover(i)?;
        }
        if let Some(tile) = to.and_then(|i| self.tiles.get(i)) {
            // Que se vea entera la hoja elegida.
            let (at, size) = (tile.pane.at.y, tile.pane.size.y);
            let view = self.size.y - self.ui.px(HEADER) - self.ui.px(MARGIN);
            self.scroll_to(self.scroll.max(at + size - view).min(at))?;
        }
        Ok(())
    }
}

/// Asks in the sheet itself whether to delete its theme.
fn ask(
    pen: &Pen,
    pane: &Pane,
    shape: &ID2D1Geometry,
    name: &str,
    current: bool,
    over: Option<Spot>,
    focus: Option<Spot>,
) -> Result<()> {
    pen.fill(shape, &pen.ink(shade(0xDC))?);
    let answers = pane.answers(pen.scale);
    let middle = pane.size.x / 2.0;
    let wide = pane.size.x - 2.0 * pen.px(PAD);
    let note = if current {
        "Se restaurará tu Windows y se borrarán sus archivos y ajustes. No se puede deshacer."
    } else {
        "Se borrarán sus archivos y ajustes. No se puede deshacer."
    };
    let text = style(14.0, 400, QUIET);
    let lines = wrap(pen, note, &text, wide)?;
    let step = pen.px(20.0);
    let mut y = answers[0].0.y - pen.px(28.0) - lines.len() as f32 * step;
    let title = style(19.0, 600, TEXT);
    let question = options::fit(pen, &format!("¿Borrar «{name}»?"), &title, wide)?;
    pen.write(
        &question,
        v2(middle, y - pen.px(10.0)),
        &title,
        Align::Center,
    )?;
    for line in &lines {
        y += step;
        pen.write(line, v2(middle, y), &text, Align::Center)?;
    }
    for ((at, size), (spot, label)) in answers
        .into_iter()
        .zip([(Spot::Keep, "Cancelar"), (Spot::Delete, "Borrar")])
    {
        let lit = over == Some(spot);
        let (back, color) = match (spot, lit) {
            (Spot::Delete, true) => (opaque(WRONG), DARK),
            (Spot::Delete, false) => (opaque(DANGER), DARK),
            (_, true) => (veil(0x38), TEXT),
            _ => (veil(0x20), TEXT),
        };
        pen.round(at.x, at.y, size.x, size.y, pen.px(10.0), back)?;
        if focus == Some(spot) {
            options::ring(pen, at, size, 10.0)?;
        }
        let middle = v2(at.x + size.x / 2.0, at.y + size.y / 2.0);
        pen.write(label, middle, &style(14.0, 600, color), Align::Center)?;
    }
    Ok(())
}

/// Parte un texto en líneas que quepan en `width`.
fn wrap(pen: &Pen, text: &str, style: &TextStyle, width: f32) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let longer = format!("{line} {word}");
            let longer = longer.trim_start();
            if !line.is_empty() && pen.measure(longer, style)? > width {
                lines.push(std::mem::replace(&mut line, word.into()));
            } else {
                line = longer.into();
            }
        }
        lines.push(line);
    }
    Ok(lines)
}

/// Si el usuario no ha quitado las animaciones de Windows.
fn animations() -> bool {
    let mut on = BOOL::from(true);
    // SAFETY: Windows escribe un BOOL en la variable local.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    on.as_bool()
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xFFFF) as i16;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16;
    // SAFETY: hwnd es válido durante la llamada, y `lp` apunta a lo que dice cada mensaje.
    unsafe {
        match msg {
            WM_SIZE => with(|p| p.arrange()),
            WM_GETMINMAXINFO => {
                let (w, h) = outer(hwnd, SIZE_MIN);
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: w, y: h };
            }
            WM_DPICHANGED => {
                // Antes de mover la ventana: al cambiar de tamaño ya se pinta con esta.
                let scale = (wp.0 & 0xFFFF) as f32 / 96.0;
                with(|p| {
                    p.ui.scale = scale;
                    Ok(())
                });
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                with(|p| p.arrange());
            }
            WM_MOUSEMOVE => {
                if !offscreen() {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                with(|p| p.mouse(Some((x as f32, y as f32))));
            }
            WM_MOUSELEAVE => with(|p| {
                p.pressed = None;
                p.mouse(None)
            }),
            WM_LBUTTONDOWN => with(|p| {
                p.mouse(Some((x as f32, y as f32)))?;
                p.press()
            }),
            WM_LBUTTONUP => with(|p| {
                p.mouse(Some((x as f32, y as f32)))?;
                p.release()
            }),
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let mut hand = false;
                with(|p| {
                    hand = p.clickable();
                    Ok(())
                });
                let shape = if hand { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, shape).ok());
                return LRESULT(1);
            }
            WM_MOUSEWHEEL => {
                let turn = (wp.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32;
                // Este mensaje trae la posición en la pantalla, no en la ventana.
                let mut at = POINT {
                    x: x as i32,
                    y: y as i32,
                };
                let _ = ScreenToClient(hwnd, &mut at);
                with(|p| {
                    if p.options.is_some() {
                        p.scroll_picker(-turn * p.ui.px(108.0))?;
                        return p.mouse(Some((at.x as f32, at.y as f32)));
                    }
                    p.scroll_to(p.scroll - turn * p.ui.px(110.0))?;
                    p.point(p.at(at.x as f32, at.y as f32))
                });
            }
            WM_KEYDOWN => with(|p| p.key(VIRTUAL_KEY(wp.0 as u16))),
            WM_ACTIVATE if wp.0 & 0xFFFF != 0 => with(|p| p.refresh()),
            WM_TIMER if wp.0 == SETTLE => with(|p| p.settle()),
            WM_TIMER if wp.0 == SPIN => with(|p| p.spin()),
            WM_TIMER if !IsIconic(hwnd).as_bool() => with(|p| p.watch()),
            WM_RESTORED => with(|p| p.watch()),
            WM_FOUND => with(|p| p.collect()),
            WM_ERASEBKGND => return LRESULT(1),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}
