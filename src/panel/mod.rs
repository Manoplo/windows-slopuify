//! La ventana de Slopuify: un escritorio en cada hoja. Se pulsa una y se pone.
//!
//! La escena vive en otro proceso, así que cerrar el panel no quita el tema.

mod grid;
mod preview;

use std::{
    cell::RefCell,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant, SystemTime},
};

use slopuify::{
    pins, session, snapshot,
    theme::{Align, Rgb, Rgba, TextStyle, Theme},
};
use windows::{
    UI::{
        Color,
        Composition::{Compositor, ContainerVisual, Desktop::DesktopWindowTarget},
    },
    Win32::{
        Foundation::*,
        Graphics::{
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
    core::{BOOL, HSTRING, Result, w},
};
use windows_numerics::Vector2;

use crate::escena::{apps::App, complain, facts::Facts, themes, ui::*};
use grid::{HEADER, MARGIN, Pane};
use preview::{Frame, Props};

const LOGO: &str = include_str!("../../assets/logo.svg");
const LOGO_SIDE: f32 = 1200.0;
/// El número con el que `build.rs` guarda el icono en el ejecutable.
const ICON: usize = 1;

const SIZE: (f32, f32) = (1080.0, 780.0);
const SIZE_MIN: (f32, f32) = (760.0, 560.0);
/// Franja con el nombre, al pie de cada hoja.
const STRIP: f32 = 54.0;
/// Las apps que caben en una miniatura sin apretarse.
const APPS_MAX: usize = 7;
/// Si en este tiempo la escena no ha dicho nada, algo ha ido mal.
const PATIENCE: Duration = Duration::from_secs(15);

const FONT: &str = "Segoe UI Variable Display";
const BACK: Rgb = Rgb::new(0x17, 0x1C, 0x27);
const SLATE: Rgb = Rgb::new(0x23, 0x2B, 0x39);
const SLATE_LIT: Rgb = Rgb::new(0x2F, 0x3A, 0x4E);
const TEXT: Rgb = Rgb::new(0xF2, 0xF5, 0xFA);
const QUIET: Rgb = Rgb::new(0xA9, 0xB4, 0xC6);
const WRONG: Rgb = Rgb::new(0xFF, 0x9E, 0x9E);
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
const WM_RESTORED: u32 = WM_APP + 1;

/// Lo que ofrece una hoja.
enum Offer {
    Theme(PathBuf, Box<Theme>, Option<IWICBitmap>),
    /// Un tema que no se puede poner, y por qué.
    Broken(String, String),
    Windows(Option<IWICBitmap>),
}

struct Tile {
    offer: Offer,
    pane: Pane,
    root: ContainerVisual,
    /// La miniatura cuesta pintarla; el nombre y el borde cambian a menudo.
    picture: Canvas,
    cover: Canvas,
}

enum Busy {
    No,
    Opening(PathBuf, Instant),
    Restoring(Receiver<std::result::Result<String, String>>),
}

struct Panel {
    hwnd: HWND,
    ui: Ui,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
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
    problem: Option<String>,
    over: Option<usize>,
    pressed: Option<usize>,
    /// La hoja elegida con el teclado.
    focus: Option<usize>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

pub fn main() {
    if let Err(e) = run() {
        complain(None, &format!("No se pudo abrir Slopuify: {e}"));
    }
}

fn run() -> Result<()> {
    // SAFETY: un hwnd caducado solo hace fallar las llamadas.
    unsafe {
        if let Ok(open) = FindWindowW(session::PANEL_CLASS, None) {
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
        SetTimer(Some(hwnd), WATCH, 400, None);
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
        let list = ui.c.CreateContainerVisual()?;
        list.SetClip(&ui.c.CreateInsetClip()?)?;
        let sheet = ui.c.CreateContainerVisual()?;
        list.Children()?.InsertAtTop(&sheet)?;
        let target = ui.attach(hwnd, &root)?;
        let mut facts = Facts::default();
        facts.update_sample();
        let apps: Vec<App> = pins::load()
            .iter()
            .filter_map(|p| App::load(p).ok())
            .take(APPS_MAX)
            .collect();
        // El uso de CPU se mide entre dos lecturas.
        std::thread::sleep(Duration::from_millis(60));
        facts.update_sample();
        let mut panel = Self {
            hwnd,
            ui,
            _target: target,
            root,
            header: None,
            list,
            sheet,
            tiles: Vec::new(),
            props: Props { apps, facts },
            seen: Vec::new(),
            size: v2(0.0, 0.0),
            scroll: 0.0,
            longest: 0.0,
            current: session::current_theme(),
            themed: session::is_themed(),
            busy: Busy::No,
            problem: None,
            over: None,
            pressed: None,
            focus: None,
        };
        panel.load()?;
        Ok(panel)
    }

    /// Lee los temas y prepara una hoja para cada uno, y la última para Windows.
    fn load(&mut self) -> Result<()> {
        self.seen = stamps();
        let mut offers: Vec<Offer> = self
            .seen
            .iter()
            .map(|(file, _)| match Theme::load(file) {
                Ok(theme) => {
                    let photo = theme
                        .background
                        .is_none()
                        .then(|| theme.wallpaper_path(file.parent()?).ok()?)
                        .flatten()
                        .and_then(|f| preview::photo(&f).ok());
                    Offer::Theme(file.clone(), Box::new(theme), photo)
                }
                Err(e) => Offer::Broken(themes::folder(file), e.to_string()),
            })
            .collect();
        offers.push(Offer::Windows(
            snapshot::own_wallpaper().and_then(|f| preview::photo(&f).ok()),
        ));

        self.sheet.Children()?.RemoveAll()?;
        (self.over, self.pressed, self.focus) = (None, None, None);
        let (panes, _) = grid::arrange(offers.len(), 100.0, 100.0, 1.0);
        self.tiles = offers
            .into_iter()
            .zip(panes)
            .map(|(offer, pane)| {
                let root = self.ui.c.CreateContainerVisual()?;
                self.sheet.Children()?.InsertAtTop(&root)?;
                Ok(Tile {
                    offer,
                    pane,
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
        let header = ui.canvas(self.size.x, top)?;
        children.InsertAtTop(&header.visual)?;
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
            tile.root.SetOffset(v3(margin + pane.at.x, pane.at.y))?;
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
        self.paint_state()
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
            };
            self.ui.draw(picture, |pen| {
                let shape = pen.polygon(&pane.corners, &pane.radii)?;
                pen.clipped(&shape, || match offer {
                    Offer::Theme(_, theme, photo) => {
                        preview::theme(pen, frame, theme, photo.as_ref(), &self.props)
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
            Offer::Theme(file, ..) => self.current.as_ref() == Some(file),
            Offer::Windows(_) => !self.themed,
            Offer::Broken(..) => false,
        }
    }

    fn is_busy(&self, offer: &Offer) -> bool {
        match (&self.busy, offer) {
            (Busy::Opening(wanted, _), Offer::Theme(file, ..)) => wanted == file,
            (Busy::Restoring(_), Offer::Windows(_)) => true,
            _ => false,
        }
    }

    /// Lo que cambia al usarla: cabecera, nombres y bordes.
    fn paint_state(&self) -> Result<()> {
        self.paint_header()?;
        (0..self.tiles.len()).try_for_each(|i| self.paint_cover(i))
    }

    fn paint_header(&self) -> Result<()> {
        let Some(header) = &self.header else {
            return Ok(());
        };
        let (hint, color) = match (&self.problem, self.current.is_some()) {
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
            let end = v2(self.size.x - left, middle);
            pen.write(hint, end, &style(15.0, 400, color), Align::Right)?;
            Ok(())
        })
    }

    fn paint_cover(&self, i: usize) -> Result<()> {
        let Tile {
            offer, pane, cover, ..
        } = &self.tiles[i];
        let (current, busy) = (self.is_current(offer), self.is_busy(offer));
        let lit = self.over == Some(i) && !current && self.can_use(offer);
        let (name, state) = match offer {
            Offer::Theme(_, theme, _) => (
                theme.name.as_str(),
                match (busy, current) {
                    (true, _) => "Poniendo…",
                    (_, true) => "Puesto",
                    _ => "Poner",
                },
            ),
            Offer::Broken(folder, _) => (folder.as_str(), "No se puede poner"),
            Offer::Windows(_) => (
                "Tu Windows",
                match (busy, current) {
                    (true, _) => "Restaurando…",
                    (_, true) => "Sin tema",
                    _ => "Restaurar",
                },
            ),
        };
        let hues = HUES[i % 4].map(opaque);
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
                let (brush, thick) = match (self.focus == Some(i), current || lit || busy) {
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
            let pad = pen.px(22.0);
            pen.write(name, at(pad), &style(18.0, 600, title), Align::Left)?;
            let label = style(14.0, 600, word);
            let wide = pen.write(state, at(w - pad), &label, Align::Right)?;
            if current {
                let mut tick = label;
                tick.font = Some("Segoe Fluent Icons".into());
                let x = w - pad - wide - pen.px(8.0);
                pen.write("\u{E73E}", at(x), &tick, Align::Right)?;
            }
            Ok(())
        })
    }

    fn can_use(&self, offer: &Offer) -> bool {
        matches!(self.busy, Busy::No)
            && !self.is_current(offer)
            && !matches!(offer, Offer::Broken(..))
    }

    fn at(&self, x: f32, y: f32) -> Option<usize> {
        let (x, y) = (x - self.ui.px(MARGIN), y - self.ui.px(HEADER));
        if y < 0.0 {
            return None;
        }
        let y = y + self.scroll;
        self.tiles.iter().position(|t| t.pane.contains(x, y))
    }

    fn point(&mut self, over: Option<usize>) -> Result<()> {
        if self.over == over {
            return Ok(());
        }
        let before = std::mem::replace(&mut self.over, over);
        for i in before.into_iter().chain(over) {
            self.paint_cover(i)?;
            self.lift(i)?;
        }
        Ok(())
    }

    /// La hoja señalada se acerca un poco; pulsada, se hunde.
    fn lift(&self, i: usize) -> Result<()> {
        let tile = &self.tiles[i];
        let usable = self.can_use(&tile.offer);
        let to = match (usable && self.over == Some(i), self.pressed == Some(i)) {
            (true, true) => 0.992,
            (true, false) => 1.012,
            _ => 1.0,
        };
        let to = windows_numerics::Vector3 {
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
            layers.Remove(&tile.root)?;
            layers.InsertAtTop(&tile.root)?;
        }
        tile.root.StartAnimation(&HSTRING::from("Scale"), &slide)
    }

    fn use_tile(&mut self, i: usize) -> Result<()> {
        let Some(tile) = self.tiles.get(i).filter(|t| self.can_use(&t.offer)) else {
            return Ok(());
        };
        self.problem = None;
        match &tile.offer {
            Offer::Theme(file, ..) => match session::open_theme(file) {
                Ok(()) => self.busy = Busy::Opening(file.clone(), Instant::now()),
                Err(why) => self.problem = Some(why),
            },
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
        (self.current, self.themed) = now;
        match &self.busy {
            Busy::Opening(wanted, since) => {
                if self.current.as_ref() == Some(wanted) {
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
            Busy::No => {}
        }
        let minute = self.props.facts.minute;
        self.props.facts.update_sample();
        if self.props.facts.minute != minute {
            self.paint_pictures()?;
        }
        if changed {
            self.paint_state()?;
            if let Some(i) = self.over {
                self.lift(i)?;
            }
        }
        Ok(())
    }

    /// Al volver a la ventana: puede haber temas nuevos o cambiados.
    fn refresh(&mut self) -> Result<()> {
        if self.seen != stamps() {
            self.load()?;
            self.arrange()?;
        }
        self.watch()
    }

    fn key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        let last = self.tiles.len() - 1;
        let from = self.focus;
        // SAFETY: consulta del teclado.
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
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
        if let Some(i) = to {
            // Que se vea entera la hoja elegida.
            let (at, size) = (self.tiles[i].pane.at.y, self.tiles[i].pane.size.y);
            let view = self.size.y - self.ui.px(HEADER) - self.ui.px(MARGIN);
            self.scroll_to(self.scroll.max(at + size - view).min(at))?;
        }
        Ok(())
    }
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
                with(|p| p.point(p.at(x as f32, y as f32)));
            }
            WM_MOUSELEAVE => with(|p| {
                p.pressed = None;
                p.point(None)
            }),
            WM_LBUTTONDOWN => with(|p| {
                p.point(p.at(x as f32, y as f32))?;
                p.pressed = p.over;
                // Con el ratón, el marco del teclado sobra.
                if let Some(i) = p.focus.take() {
                    p.paint_cover(i)?;
                }
                p.over.map_or(Ok(()), |i| p.lift(i))
            }),
            WM_LBUTTONUP => with(|p| {
                let pressed = p.pressed.take();
                if let Some(i) = pressed {
                    p.lift(i)?;
                }
                match p.at(x as f32, y as f32) {
                    Some(i) if pressed == Some(i) => p.use_tile(i),
                    _ => Ok(()),
                }
            }),
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let mut hand = false;
                with(|p| {
                    hand = p.over.is_some_and(|i| p.can_use(&p.tiles[i].offer));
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
                    p.scroll_to(p.scroll - turn * p.ui.px(110.0))?;
                    p.point(p.at(at.x as f32, at.y as f32))
                });
            }
            WM_KEYDOWN => with(|p| p.key(VIRTUAL_KEY(wp.0 as u16))),
            WM_ACTIVATE if wp.0 & 0xFFFF != 0 => with(|p| p.refresh()),
            WM_TIMER if !IsIconic(hwnd).as_bool() => with(|p| p.watch()),
            WM_RESTORED => with(|p| p.watch()),
            WM_ERASEBKGND => return LRESULT(1),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    LRESULT(0)
}
