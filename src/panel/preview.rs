//! Miniaturas. Se pintan a partir del `theme.json`, con las mismas funciones que la
//! escena: un tema nuevo sale solo, sin capturas que hacer ni que guardar.

use std::path::Path;

use slopuify::theme::{
    Align, Background, BarEdge, Dock, Layer, Length, Piece, Rgba, Side, Start, TextStyle, Theme,
};
use windows::{
    UI::Composition::Compositor,
    Win32::{
        Foundation::{GENERIC_READ, RECT},
        Graphics::Imaging::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Ole::OleInitialize,
        },
    },
    core::{HSTRING, Result},
};
use windows_numerics::Vector2;

use crate::escena::{
    apps::{App, Own},
    bar, card,
    dock::{self, Axis},
    facts::Facts,
    scene::beside,
    sound,
    ui::*,
};

/// Ancho del escritorio imaginario. Menos que una pantalla real: así, encogido, el
/// texto todavía se distingue.
pub const DESKTOP: f32 = 1500.0;
/// Un fondo más grande que esto no se aprecia en la miniatura.
const PHOTO_MAX: u32 = 1400;

/// Lo que no sale del tema: las apps del usuario y los datos del momento.
pub struct Props {
    pub apps: Vec<App>,
    pub bin: App,
    /// Los primeros iconos del escritorio de Windows.
    pub desktop: Vec<App>,
    pub facts: Facts,
}

/// Dónde va la miniatura: llena `size`, pero sus piezas se quedan entre `top` y
/// `bottom`, que es lo que el corte en diagonal no toca.
#[derive(Clone, Copy)]
pub struct Frame {
    pub size: Vector2,
    pub top: f32,
    pub bottom: f32,
    /// Ancho del escritorio que representa.
    pub wide: f32,
}

impl Frame {
    fn zoom(&self) -> f32 {
        self.size.x / self.wide
    }

    fn desktop(&self) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right: self.wide as i32,
            bottom: ((self.bottom - self.top) / self.zoom()) as i32,
        }
    }

    /// Dibuja como si fuera el escritorio imaginario.
    fn draw(&self, pen: &Pen, font: &str, f: impl FnOnce(&Pen) -> Result<()>) -> Result<()> {
        pen.zoomed(v2(0.0, self.top), self.zoom(), font, f)
    }
}

pub fn theme(
    pen: &Pen,
    frame: Frame,
    theme: &Theme,
    photo: Option<&IWICBitmap>,
    props: &Props,
) -> Result<()> {
    let screen = frame.desktop();
    match (&theme.background, photo) {
        (Some(b), _) => {
            pen.rect(0.0, 0.0, frame.size.x, frame.size.y, opaque(b.color))?;
            frame.draw(pen, &theme.font, |pen| background(pen, screen, b))?;
        }
        (None, Some(photo)) => pen.photo(photo, v2(0.0, 0.0), frame.size)?,
        (None, None) => {}
    }
    frame.draw(pen, &theme.font, |pen| {
        if theme.desktop_icons {
            desktop(pen, beside(screen, theme.dock(), 1.0), props)?;
        }
        for piece in &theme.pieces {
            if let Piece::Card(c) = piece {
                let (x, y) = card::corner(1.0, screen, c);
                if let Some(s) = &c.surface {
                    let size = v2(c.width, c.height);
                    pen.surface(v2(x, y), size, s, theme.material(s), None)?;
                }
                pen.zoomed(v2(x, y), 1.0, &theme.font, |pen| {
                    let still = card::Look {
                        wave: Some(&sound::sample()),
                        ..Default::default()
                    };
                    card::paint(pen, theme, c, &props.facts, still)
                })?;
            }
        }
        let area = beside(screen, theme.dock(), 1.0);
        for piece in &theme.pieces {
            if let Piece::Bar(b) = piece
                && b.visible
            {
                let size = v2(
                    (area.right - area.left) as f32 - 2.0 * b.side_margin,
                    b.height,
                );
                let y = match b.edge {
                    BarEdge::Top => b.margin,
                    BarEdge::Bottom => area.bottom as f32 - b.margin - b.height,
                };
                let at = v2(area.left as f32 + b.side_margin, y);
                let flush = (b.margin == 0.0 && b.side_margin == 0.0).then_some(Side::from(b.edge));
                pen.surface(at, size, &b.surface, theme.material(&b.surface), flush)?;
                pen.zoomed(at, 1.0, &theme.font, |pen| {
                    let words = bar::words(b, &props.facts);
                    bar::paint(pen, b, &words, (size.x, size.y)).map(|_| ())
                })?;
            }
        }
        apps(pen, screen, theme, theme.dock(), props)
    })
}

/// El escritorio de siempre: su fondo y una barra de tareas.
pub fn windows(pen: &Pen, frame: Frame, photo: Option<&IWICBitmap>, props: &Props) -> Result<()> {
    let color = |r, g, b, a| Rgba { r, g, b, a }.into();
    match photo {
        Some(photo) => pen.photo(photo, v2(0.0, 0.0), frame.size)?,
        // Sin imagen: un azul parecido al de serie.
        None => {
            let corners = [
                v2(0.0, 0.0),
                v2(frame.size.x, 0.0),
                frame.size,
                v2(0.0, frame.size.y),
            ];
            let shape = pen.polygon(&corners, &[0.0; 4])?;
            let sky = [color(20, 60, 130, 255), color(70, 150, 230, 255)];
            pen.fill(&shape, &pen.gradient(corners[0], frame.size, &sky)?);
        }
    }
    let k = frame.zoom();
    let (high, icon, pitch) = (68.0, 42.0, 62.0);
    // La barra llega hasta abajo del todo, también por donde baja el corte.
    let top = frame.bottom - high * k;
    pen.rect(
        0.0,
        top,
        frame.size.x,
        frame.size.y - top,
        color(24, 28, 38, 225),
    )?;
    frame.draw(pen, "Segoe UI Variable Text", |pen| {
        let screen = frame.desktop();
        let y = screen.bottom as f32 - high + (high - icon) / 2.0;
        let long = (props.apps.len() + 1) as f32 * pitch;
        let mut x = (frame.wide - long + pitch - icon) / 2.0;
        for i in 0..4 {
            let (side, step) = (icon * 0.43, icon * 0.48);
            let (dx, dy) = ((i % 2) as f32 * step, (i / 2) as f32 * step);
            let sky = color(76, 194, 255, 255);
            pen.round(x + 1.0 + dx, y + 1.0 + dy, side, side, 2.0, sky)?;
        }
        for app in &props.apps {
            x += pitch;
            if let Some(pixels) = &app.icon {
                pen.image(pixels, v2(x, y), icon)?;
            }
        }
        Ok(())
    })
}

/// Una columna de iconos, como los pone Windows.
fn desktop(pen: &Pen, area: RECT, props: &Props) -> Result<()> {
    let (icon, across, down) = (46.0, 96.0, 104.0);
    let style = TextStyle {
        font: Some("Segoe UI".into()),
        size: 14.0,
        weight: 400,
        italic: false,
        color: Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
    };
    let shadow = TextStyle {
        color: Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 190,
        },
        ..style.clone()
    };
    for (i, app) in props.desktop.iter().enumerate() {
        let x = area.left as f32 + 20.0 + across / 2.0;
        let y = 64.0 + i as f32 * down;
        if y + down > area.bottom as f32 - 120.0 {
            break;
        }
        if let Some(pixels) = &app.icon {
            pen.image(pixels, v2(x - icon / 2.0, y), icon)?;
        }
        let mut name: String = app.name.chars().take(11).collect();
        if name.len() < app.name.len() {
            name.push('…');
        }
        let y = y + icon + 16.0;
        pen.write(&name, v2(x + 1.0, y + 1.0), &shadow, Align::Center)?;
        pen.write(&name, v2(x, y), &style, Align::Center)?;
    }
    Ok(())
}

fn background(pen: &Pen, screen: RECT, spec: &Background) -> Result<()> {
    let (w, h) = (screen.right as f32, screen.bottom as f32);
    for layer in &spec.layers {
        match layer {
            Layer::Glow(g) => {
                let fade = [(0.0, 1.0), (0.35, 0.72), (0.7, 0.2), (1.0, 0.0)].map(|(at, part)| {
                    let a = (g.color.a as f32 * part) as u8;
                    (at, Rgba { a, ..g.color }.into())
                });
                let [x, y] = g.path[0];
                pen.glow(v2(x * w, y * h), g.size * h / 2.0, &fade)?;
            }
            Layer::Cutout(c) => {
                let shape = blob(c.x * w, c.y * h, c.radius * h, &c.outline);
                pen.curve(&shape, true, 0.0, c.color.into())?;
            }
            Layer::Polygon(p) => {
                let points: Vec<_> = figure(p, h)
                    .iter()
                    .map(|at| v2(at.x + p.x * w, at.y + p.y * h))
                    .collect();
                let shape = pen.polygon(&points, &vec![p.round * h; points.len()])?;
                pen.fill(&shape, &pen.ink(p.color.into())?);
            }
            Layer::Stroke(s) => {
                let points: Vec<_> = s.points.iter().map(|[x, y]| v2(x * w, y * h)).collect();
                pen.curve(&points, false, s.width, s.color.into())?;
            }
        }
    }
    Ok(())
}

fn apps(pen: &Pen, screen: RECT, theme: &Theme, spec: &Dock, props: &Props) -> Result<()> {
    let depth = match spec.edge {
        Side::Left | Side::Right => screen.right,
        Side::Top | Side::Bottom => screen.bottom,
    } as f32;
    let axis = Axis::new(spec.edge, screen, depth);
    let (icons, full) = (&spec.icons, spec.length == Length::Full);
    let thickness = spec.thickness;
    // El que se esconde sale a medias.
    let margin = if spec.auto_hide {
        -thickness * 0.6
    } else {
        spec.margin
    };
    let pitch = icons.size + icons.gap;
    let mine = dock::own_icons(spec);
    let own = mine.len();
    let bin = spec.recycle_bin.then_some(&props.bin);
    let count = props.apps.len() + own + bin.iter().count();
    let rest = (count as f32 * pitch).max(1.0);

    // Igual que en el dock de verdad: si no caben, encogen.
    let (center, zoom) = if full {
        let head = match spec.start {
            Start::Mark(_) => dock::HEAD,
            Start::Icon(_) => dock::END,
        } + spec.margin;
        let foot = if spec.clock.is_some() {
            dock::FOOT
        } else {
            dock::END
        } + spec.margin;
        let room = axis.along - head - foot;
        (head + room / 2.0, (room / rest).min(1.0))
    } else {
        let wanted = rest + 2.0 * icons.padding;
        (axis.along / 2.0, ((axis.along - 120.0) / wanted).min(1.0))
    };
    let (long, thick) = if full {
        (axis.along - 2.0 * spec.margin, thickness)
    } else {
        let long = (rest - icons.gap + 2.0 * icons.padding) * zoom;
        (long, thickness * zoom)
    };
    let corner = |u: f32, v: f32, across: f32| {
        let p = axis.at(u, v, across);
        v2(p.x, p.y)
    };
    pen.surface(
        corner((axis.along - long) / 2.0, margin, thick),
        axis.size(long, thick),
        &spec.surface,
        theme.material(&spec.surface),
        (full && spec.margin == 0.0).then_some(spec.edge),
    )?;

    if let Start::Mark(mark) = &spec.start {
        let size = axis.size(dock::HEAD, thickness);
        pen.zoomed(
            corner(spec.margin, margin, thickness),
            1.0,
            &theme.font,
            |pen| {
                let own = dock::first_own(spec);
                dock::paint_mark(pen, mark, own, size, axis.vertical())
            },
        )?;
    }
    if let Some(clock) = &spec.clock {
        let at = corner(axis.along - spec.margin - dock::FOOT, margin, thickness);
        pen.zoomed(at, 1.0, &theme.font, |pen| {
            let size = (dock::FOOT, thickness);
            dock::paint_clock(pen, clock, &props.facts, size, axis.vertical())
        })?;
    }

    let side = icons.size * zoom;
    let floor = margin
        + if full {
            icons.inset + (icons.size - side) / 2.0
        } else {
            icons.inset * zoom
        };
    for i in 0..count {
        let u = center + (i as f32 + 0.5 - count as f32 / 2.0) * pitch * zoom;
        let at = corner(u - side / 2.0, floor, side);
        if let Some(plate) = &icons.plate {
            let grow = plate.grow * zoom;
            let front = plate.front.as_ref().filter(|_| i == own);
            let surface = front.unwrap_or(&plate.surface);
            let full = side + 2.0 * grow;
            let at = v2(at.x - grow, at.y - grow);
            pen.surface(at, v2(full, full), surface, theme.material(surface), None)?;
        }
        if let Some(own) = mine.get(i) {
            dock::paint_own(pen, &spec.start, *own, at, side)?;
            continue;
        }
        let Some(pixels) = props
            .apps
            .get(i - own)
            .or(bin)
            .and_then(|a| a.icon.as_ref())
        else {
            continue;
        };
        match &icons.print {
            Some(p) => {
                let rgb = |c: slopuify::theme::Rgb| [c.r, c.g, c.b];
                pen.image(&pixels.printed(rgb(p.ink), rgb(p.paper)), at, side)?;
            }
            None => pen.image(pixels, at, side)?,
        }
    }
    // La primera app, como si estuviera abierta y delante.
    if let Some(m) = spec.marker.as_ref().filter(|_| !props.apps.is_empty()) {
        let u = center + (own as f32 + 0.5 - count as f32 / 2.0) * pitch * zoom;
        let long = m.front * zoom;
        let size = axis.size(long, m.thickness);
        let at = corner(u - long / 2.0, margin + m.inset, m.thickness);
        let radius = if m.round { m.thickness / 2.0 } else { 0.0 };
        pen.round(at.x, at.y, size.x, size.y, radius, m.color.into())?;
    }
    Ok(())
}

/// Saves how a theme looks on a screen of that size as a PNG, for `slop preview`. It uses apps
/// found in every Windows: whoever asks for the image need not know which ones the person has.
pub fn save(file: &Path, image: &Path, (w, h): (u32, u32)) -> std::result::Result<(), String> {
    let spec = Theme::load(file).map_err(|e| e.to_string())?;
    let why = |e: windows::core::Error| format!("no se pudo dibujar: {}", e.message());
    let _queue = start_thread().map_err(why)?;
    // SAFETY: una vez, en este hilo; se cierra con el proceso.
    unsafe { OleInitialize(None) }.map_err(why)?;
    let photo_file = spec
        .wallpaper_path(file.parent().unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?
        .filter(|_| spec.background.is_none());
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let sample: Vec<App> = [
        "explorer.exe",
        r"System32\cmd.exe",
        r"System32\Taskmgr.exe",
        "regedit.exe",
        r"System32\mmc.exe",
        r"System32\charmap.exe",
        r"System32\cleanmgr.exe",
    ]
    .iter()
    .filter_map(|app| App::load(&format!(r"{windir}\{app}")).ok())
    .collect();
    let mut facts = Facts::default();
    facts.update_sample();
    // El uso de CPU se mide entre dos lecturas.
    std::thread::sleep(std::time::Duration::from_millis(60));
    facts.update_sample();
    let props = Props {
        desktop: Vec::new(),
        apps: sample,
        bin: App::own(Own::Bin),
        facts,
    };
    let size = v2(w as f32, h as f32);
    let frame = Frame {
        size,
        top: 0.0,
        bottom: size.y,
        wide: size.x,
    };
    let draw = || {
        let photo = photo_file.map(|f| photo(&f)).transpose()?;
        let ui = Ui::new(Compositor::new()?, 1.0)?;
        ui.save(size, image, |pen| {
            theme(pen, frame, &spec, photo.as_ref(), &props)
        })
    };
    draw().map_err(why)
}

/// Abre una imagen y la deja en memoria, encogida si hace falta.
pub fn photo(file: &Path) -> Result<IWICBitmap> {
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
        let shrink = (PHOTO_MAX as f32 / w.max(h).max(1) as f32).min(1.0);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &frame,
            ((w as f32 * shrink) as u32).max(1),
            ((h as f32 * shrink) as u32).max(1),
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
