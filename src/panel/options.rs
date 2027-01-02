//! Los ajustes de un tema: su miniatura a un lado y las opciones al otro.

use slopuify::{
    settings::{self, IconSize, Settings},
    theme::{Align, Kind, Side, TextStyle, Theme},
};
use windows::core::Result;
use windows_numerics::Vector2;

use super::{
    DARK, HUES, QUIET, SLATE, SLATE_LIT, TEXT, WRONG,
    grid::{HEADER, MARGIN},
    preview, solid, style, veil,
};
use crate::escena::{apps::Pixels, ui::*};

const GAP: f32 = 14.0;
const PAD: f32 = 24.0;
const RADIUS: f32 = 22.0;
/// Lo que ocupa el nombre del tema, debajo de la miniatura.
const CAPTION: f32 = 96.0;
const FOOT: f32 = 58.0;
const ROW_MAX: f32 = 74.0;
/// Cuántas opciones hay.
const ROWS: usize = 10;
/// La lista de apps: lo que ocupan su cabecera y cada fila.
const TOP: f32 = 76.0;
const CHOICE: f32 = 54.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Back,
    /// Al tema anterior o al siguiente.
    Step(bool),
    AutoHide,
    Edge(Side),
    Icons(IconSize),
    Bar,
    Start,
    Search,
    Bin,
    DesktopIcons,
    Reset,
    /// Into one of the lists, and back.
    Open(List),
    ListBack,
    /// Puts on or takes off what is in that row.
    Row(usize),
}

/// What can be chosen in a list, one by one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum List {
    /// The apps in the dock, the same ones in every theme.
    Apps,
    /// The cards of this theme.
    Widgets,
}

/// Una zona que se puede pulsar.
#[derive(Clone, Copy)]
pub struct Zone {
    at: Vector2,
    size: Vector2,
    pub act: Act,
}

impl Zone {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.at.x..self.at.x + self.size.x).contains(&x)
            && (self.at.y..self.at.y + self.size.y).contains(&y)
    }
}

/// Lo que se está ajustando.
pub struct Subject<'a> {
    pub name: &'a str,
    /// Como lo hizo su autor, y con los ajustes puestos.
    pub base: &'a Theme,
    pub theme: &'a Theme,
    pub settings: &'a Settings,
    pub current: bool,
    /// Si hay más temas a los que pasar.
    pub several: bool,
    pub problem: Option<&'a str>,
    /// Cuántas apps hay en el dock.
    pub apps: usize,
}

/// Cambia un ajuste. Lo que coincide con el tema no se guarda: así, si su autor lo cambia,
/// se nota.
pub fn change(act: Act, base: &Theme, theme: &Theme, settings: &mut Settings) {
    let (was, now) = (base.dock(), theme.dock());
    let only = |new: bool, own: bool| (new != own).then_some(new);
    match act {
        Act::AutoHide => settings.auto_hide = only(!now.auto_hide, was.auto_hide),
        Act::Start => settings.start = only(!now.show_start, was.show_start),
        Act::Search => settings.search = only(!now.search, was.search),
        Act::Bin => settings.recycle_bin = only(!now.recycle_bin, was.recycle_bin),
        Act::DesktopIcons => {
            settings.desktop_icons = only(!theme.desktop_icons, base.desktop_icons);
        }
        Act::Bar => {
            settings.bar = only(!settings::bar_visible(theme), settings::bar_visible(base));
        }
        Act::Edge(edge) => settings.edge = (edge != was.edge).then_some(edge),
        Act::Icons(size) => settings.icons = (size != IconSize::Medium).then_some(size),
        Act::Reset => *settings = Settings::default(),
        Act::Back | Act::Step(_) | Act::Open(_) | Act::ListBack | Act::Row(_) => {}
    }
}

/// El botón de la esquina: abre los ajustes o vuelve a los temas.
pub fn corner(scale: f32, width: f32) -> (Vector2, f32) {
    let side = (44.0 * scale).round();
    let middle = ((HEADER / 2.0 - 4.0) * scale).round();
    let x = width - (MARGIN * scale).round() - side;
    (v2(x, middle - side / 2.0), side)
}

pub fn paint_corner(pen: &Pen, width: f32, symbol: &str, lit: bool, focus: bool) -> Result<()> {
    let (at, side) = corner(pen.scale, width);
    let back = if lit { SLATE_LIT } else { SLATE };
    pen.round(at.x, at.y, side, side, pen.px(12.0), opaque(back))?;
    if focus {
        ring(pen, at, v2(side, side), 12.0)?;
    }
    let middle = v2(at.x + side / 2.0, at.y + side / 2.0);
    pen.write(symbol, middle, &symbols(19.0, TEXT), Align::Center)?;
    Ok(())
}

/// Dónde va la miniatura.
pub fn picture(scale: f32, window: Vector2) -> (Vector2, Vector2) {
    let px = |v: f32| (v * scale).round();
    let wide = ((window.x - 2.0 * px(MARGIN) - px(GAP)) / 2.0).round();
    let room = window.y - px(HEADER) - px(MARGIN) - px(CAPTION);
    (
        v2(px(MARGIN), px(HEADER)),
        v2(wide, (wide * 0.64).min(room).round()),
    )
}

/// La forma de la miniatura: una hoja, con el corte del logo abajo.
pub fn paint_picture(
    pen: &Pen,
    size: Vector2,
    draw: impl FnOnce(preview::Frame) -> Result<()>,
) -> Result<()> {
    let (round, small) = (RADIUS * pen.scale, 10.0 * pen.scale);
    let corners = box_of(v2(0.0, 0.0), size);
    let shape = pen.polygon(&corners, &[round, small, round, small])?;
    pen.clipped(&shape, || {
        draw(preview::Frame {
            size,
            top: 0.0,
            bottom: size.y,
            wide: preview::DESKTOP,
        })?;
        pen.outline(&shape, &pen.ink(veil(0x24))?, pen.px(2.0));
        Ok(())
    })
}

fn box_of(at: Vector2, size: Vector2) -> [Vector2; 4] {
    let (x, y) = (at.x + size.x, at.y + size.y);
    [at, v2(x, at.y), v2(x, y), v2(at.x, y)]
}

fn widget_symbol(kind: Kind) -> &'static str {
    match kind {
        Kind::Calendar => "\u{E787}",
        Kind::Music => "\u{EC4F}",
        Kind::System => "\u{EC4A}",
        Kind::Clock => "\u{E823}",
        Kind::Greeting => "\u{E76E}",
        Kind::Date => "\u{E8BF}",
        Kind::Other => "\u{E8A5}",
    }
}

fn symbols(size: f32, color: slopuify::theme::Rgb) -> slopuify::theme::TextStyle {
    let mut style = style(size, 400, color);
    style.font = Some("Segoe Fluent Icons".into());
    style
}

/// El marco de lo elegido con el teclado.
pub fn ring(pen: &Pen, at: Vector2, size: Vector2, radius: f32) -> Result<()> {
    let shape = pen.polygon(&box_of(at, size), &[radius * pen.scale; 4])?;
    pen.outline(&shape, &pen.ink(opaque(TEXT))?, pen.px(2.0));
    Ok(())
}

/// Por dónde se va cada trozo al cambiar de pantalla.
#[derive(Clone, Copy)]
pub enum Way {
    Left,
    Right,
    Up,
    /// Se funde en su sitio.
    Stay,
}

/// Un trozo de una pantalla, que se mueve entero.
pub struct Part {
    pub at: Vector2,
    pub size: Vector2,
    pub way: Way,
}

/// La cabecera: a un lado el título, y en la esquina el botón, que está en las dos.
pub fn header_parts(scale: f32, width: f32) -> [Part; 3] {
    let (button, side) = corner(scale, width);
    let high = (HEADER * scale).round();
    // Por fuera del botón, para que quepa su marco.
    let edge = button.x - (4.0 * scale).round();
    let middle = (width * 0.45).round();
    let part = |from: f32, to: f32, way| Part {
        at: v2(from, 0.0),
        size: v2(to - from, high),
        way,
    };
    debug_assert!(edge + side < width);
    [
        part(0.0, middle, Way::Left),
        part(middle, edge, Way::Up),
        part(edge, width, Way::Stay),
    ]
}

/// Los trozos de la página de ajustes que rodean a la tarjeta, en el orden en que entran.
/// La miniatura va aparte.
pub fn parts(scale: f32, window: Vector2) -> Vec<Part> {
    let px = |v: f32| (v * scale).round();
    let (at, size) = picture(scale, window);
    let below = at.y + size.y;
    let caption = Part {
        at: v2(0.0, below),
        size: v2(at.x + size.x + px(4.0), window.y - below),
        way: Way::Left,
    };
    header_parts(scale, window.x)
        .into_iter()
        .chain([caption])
        .collect()
}

/// Los trozos de dentro de la tarjeta.
pub fn row_parts(scale: f32, window: Vector2) -> Vec<Part> {
    let px = |v: f32| (v * scale).round();
    let (at, size) = card(scale, window);
    // Cada opción por separado, y al final el botón.
    let high = row_height(scale, size.y);
    let top = at.y + px(10.0);
    let row = |from: f32, to: f32| Part {
        at: v2(at.x, from),
        size: v2(size.x, to - from),
        way: Way::Right,
    };
    let last = top + ROWS as f32 * high;
    (0..ROWS)
        .map(|i| row(top + i as f32 * high, top + (i + 1) as f32 * high))
        .chain([row(last, at.y + size.y)])
        .collect()
}

/// Dónde va la tarjeta con las opciones.
pub fn card(scale: f32, window: Vector2) -> (Vector2, Vector2) {
    let px = |v: f32| (v * scale).round();
    let (left, small) = picture(scale, window);
    let at = v2(left.x + small.x + px(GAP), left.y);
    (at, v2(small.x, window.y - at.y - px(MARGIN)))
}

pub fn paint_card(pen: &Pen, size: Vector2) -> Result<()> {
    pen.round(0.0, 0.0, size.x, size.y, pen.px(RADIUS), opaque(SLATE))
}

fn row_height(scale: f32, card: f32) -> f32 {
    let px = |v: f32| (v * scale).round();
    let room = card - px(10.0 + FOOT);
    (room / ROWS as f32).min(px(ROW_MAX)).floor()
}

struct Page<'a> {
    pen: &'a Pen<'a>,
    zones: Vec<Zone>,
    over: Option<Act>,
    focus: Option<Act>,
}

/// Pinta la página, sin fondo ni tarjeta, y devuelve lo que se puede pulsar, en el orden del tabulador.
pub fn paint(
    pen: &Pen,
    window: Vector2,
    subject: &Subject,
    over: Option<Act>,
    focus: Option<Act>,
) -> Result<Vec<Zone>> {
    let mut page = Page {
        pen,
        zones: Vec::new(),
        over,
        focus,
    };
    page.header(window, subject)?;
    page.caption(window, subject)?;

    let (at, size) = card(pen.scale, window);
    page.rows(at, size, subject)?;
    Ok(page.zones)
}

impl Page<'_> {
    fn zone(&mut self, at: Vector2, size: Vector2, act: Act) {
        self.zones.push(Zone { at, size, act });
    }

    fn header(&mut self, window: Vector2, subject: &Subject) -> Result<()> {
        let pen = self.pen;
        let (left, middle) = (pen.px(MARGIN), pen.px(HEADER) / 2.0 - pen.px(4.0));
        let title = style(30.0, 600, TEXT);
        let wide = pen.write("Ajustes", v2(left, middle), &title, Align::Left)?;
        let (at, side) = corner(pen.scale, window.x);
        if let Some(problem) = subject.problem {
            let text = style(14.0, 400, WRONG);
            let end = v2(at.x - pen.px(16.0), middle);
            if wide + pen.measure(problem, &text)? < end.x - left {
                pen.write(problem, end, &text, Align::Right)?;
            }
        }
        let (lit, focus) = (self.lit(Act::Back), self.focus == Some(Act::Back));
        paint_corner(pen, window.x, "\u{E72B}", lit, focus)?;
        self.zone(at, v2(side, side), Act::Back);
        Ok(())
    }

    fn lit(&self, act: Act) -> bool {
        self.over == Some(act)
    }

    fn caption(&mut self, window: Vector2, subject: &Subject) -> Result<()> {
        let pen = self.pen;
        let (at, size) = picture(pen.scale, window);
        let y = at.y + size.y + pen.px(36.0);
        let name = style(22.0, 600, TEXT);
        pen.write(subject.name, v2(at.x, y), &name, Align::Left)?;
        let note = if subject.current {
            "Puesto: los cambios se ven al momento"
        } else {
            "Se usarán cuando pongas este tema"
        };
        let below = v2(at.x, y + pen.px(28.0));
        pen.write(note, below, &style(14.0, 400, QUIET), Align::Left)?;
        if !subject.several {
            return Ok(());
        }
        let side = pen.px(38.0);
        let end = at.x + size.x;
        for (x, symbol, forward) in [
            (end - 2.0 * side - pen.px(8.0), "\u{E76B}", false),
            (end - side, "\u{E76C}", true),
        ] {
            let act = Act::Step(forward);
            let corner = v2(x, y - side / 2.0);
            self.button(corner, v2(side, side), act, false)?;
            let middle = v2(x + side / 2.0, y);
            pen.write(symbol, middle, &symbols(15.0, TEXT), Align::Center)?;
        }
        Ok(())
    }

    /// Un botón vacío: fondo, marco y zona.
    fn button(&mut self, at: Vector2, size: Vector2, act: Act, on: bool) -> Result<()> {
        let pen = self.pen;
        let shape = pen.polygon(&box_of(at, size), &[10.0 * pen.scale; 4])?;
        if on {
            pen.fill(&shape, &hue(pen, at, size)?);
        } else {
            let shade = if self.lit(act) { 0x30 } else { 0x16 };
            pen.fill(&shape, &pen.ink(veil(shade))?);
        }
        if self.focus == Some(act) {
            pen.outline(&shape, &pen.ink(opaque(TEXT))?, pen.px(2.0));
        }
        self.zone(at, size, act);
        Ok(())
    }

    fn rows(&mut self, at: Vector2, size: Vector2, subject: &Subject) -> Result<()> {
        let pen = self.pen;
        let (base, theme) = (subject.base, subject.theme);
        let dock = theme.dock();
        let pad = pen.px(PAD);
        let high = row_height(pen.scale, size.y);
        let (x, wide) = (at.x + pad, size.x - 2.0 * pad);
        let mut y = at.y + pen.px(10.0);
        let mut next = || {
            y += high;
            (v2(x, y - high), v2(wide, high))
        };

        let hide = "Vuelve al llevar el ratón a su borde";
        self.switch(
            next(),
            "Ocultar el dock",
            hide,
            Act::AutoHide,
            dock.auto_hide,
        )?;

        let row = next();
        let where_ = match dock.edge {
            Side::Left => "Izquierda",
            Side::Right => "Derecha",
            Side::Top => "Arriba",
            Side::Bottom => "Abajo",
        };
        self.words(row, "Borde del dock", where_, true)?;
        let edges = [Side::Left, Side::Top, Side::Bottom, Side::Right];
        for (i, edge) in edges.into_iter().enumerate() {
            let on = dock.edge == edge;
            let fits = settings::edge_fits(theme, edge);
            let middle = self.segment(row, i, edges.len(), Act::Edge(edge), on, fits)?;
            let color = match (on, fits) {
                (true, _) => opaque(DARK),
                (_, true) => opaque(TEXT),
                _ => veil(0x40),
            };
            edge_symbol(pen, middle, edge, color)?;
        }

        let row = next();
        let size_now = subject.settings.icons.unwrap_or(IconSize::Medium);
        let sizes = [
            (IconSize::Small, 7.0, "Pequeños"),
            (IconSize::Medium, 11.0, "Medianos, como en el tema"),
            (IconSize::Large, 16.0, "Grandes"),
        ];
        let which = sizes.iter().find(|s| s.0 == size_now).map_or("", |s| s.2);
        self.words(row, "Iconos del dock", which, true)?;
        for (i, (icons, side, _)) in sizes.into_iter().enumerate() {
            let on = icons == size_now;
            let middle = self.segment(row, i, sizes.len(), Act::Icons(icons), on, true)?;
            let side = pen.px(side);
            let color = opaque(if on { DARK } else { TEXT });
            let corner = v2(middle.x - side / 2.0, middle.y - side / 2.0);
            pen.round(corner.x, corner.y, side, side, side * 0.28, color)?;
        }

        let count = match subject.apps {
            0 => "Ninguna elegida".into(),
            1 => "1 elegida".into(),
            n => format!("{n} elegidas"),
        };
        self.entry(next(), "Elegir aplicaciones del dock", &count, List::Apps)?;

        let widgets = theme.widgets();
        let row = next();
        if widgets.is_empty() {
            self.words(row, "Widgets del escritorio", "Este tema no tiene", false)?;
        } else {
            let on = widgets.iter().filter(|w| w.on).count();
            let count = format!("{on} de {} puestos", widgets.len());
            self.entry(row, "Widgets del escritorio", &count, List::Widgets)?;
        }

        let row = next();
        if settings::has_bar(base) {
            let on = settings::bar_visible(theme);
            self.switch(
                row,
                "Barra superior",
                "Hora, app activa y accesos",
                Act::Bar,
                on,
            )?;
        } else {
            self.words(row, "Barra superior", "Este tema no tiene", false)?;
        }

        let start = if dock.show_start {
            "Abre el menú Inicio de Windows"
        } else {
            "En su sitio, el botón de apagado"
        };
        self.switch(
            next(),
            "Inicio en el dock",
            start,
            Act::Start,
            dock.show_start,
        )?;
        let search = "Abre la búsqueda de Windows";
        self.switch(
            next(),
            "Buscador en el dock",
            search,
            Act::Search,
            dock.search,
        )?;
        self.switch(
            next(),
            "Papelera en el dock",
            "Clic derecho para vaciarla",
            Act::Bin,
            dock.recycle_bin,
        )?;
        self.switch(
            next(),
            "Iconos del escritorio",
            "Los que tienes en Windows, sobre el fondo",
            Act::DesktopIcons,
            theme.desktop_icons,
        )?;

        let changed = *subject.settings != Settings::default();
        let tall = pen.px(38.0);
        let corner = v2(x, at.y + size.y - tall - pen.px(16.0));
        let middle = v2(x + wide / 2.0, corner.y + tall / 2.0);
        let mut text = style(14.0, 600, TEXT);
        if changed {
            self.button(corner, v2(wide, tall), Act::Reset, false)?;
        } else {
            text.color.a = 0x50;
        }
        let label = "Volver a los valores del tema";
        pen.write(label, middle, &text, Align::Center)?;
        Ok(())
    }

    /// El nombre de una opción y, debajo, cómo está.
    fn words(
        &self,
        (at, size): (Vector2, Vector2),
        name: &str,
        note: &str,
        enabled: bool,
    ) -> Result<()> {
        let pen = self.pen;
        let middle = at.y + size.y / 2.0;
        let color = if enabled { TEXT } else { QUIET };
        let title = style(16.0, 600, color);
        pen.write(name, v2(at.x, middle - pen.px(10.0)), &title, Align::Left)?;
        let below = v2(at.x, middle + pen.px(12.0));
        pen.write(note, below, &style(13.0, 400, QUIET), Align::Left)?;
        let line = pen.px(1.0).max(1.0);
        pen.rect(at.x, at.y + size.y - line, size.x, line, veil(0x14))
    }

    /// An option that opens a list.
    fn entry(&mut self, row: (Vector2, Vector2), name: &str, note: &str, list: List) -> Result<()> {
        let (pen, act) = (self.pen, Act::Open(list));
        self.words(row, name, note, true)?;
        let (at, size) = row;
        let side = pen.px(34.0);
        let corner = v2(at.x + size.x - side, (at.y + (size.y - side) / 2.0).round());
        let shade = veil(if self.lit(act) { 0x30 } else { 0x16 });
        pen.round(corner.x, corner.y, side, side, pen.px(10.0), shade)?;
        if self.focus == Some(act) {
            ring(pen, corner, v2(side, side), 10.0)?;
        }
        let middle = v2(corner.x + side / 2.0, corner.y + side / 2.0);
        pen.write("\u{E76C}", middle, &symbols(14.0, TEXT), Align::Center)?;
        self.zone(at, size, act);
        Ok(())
    }

    fn switch(
        &mut self,
        row: (Vector2, Vector2),
        name: &str,
        note: &str,
        act: Act,
        on: bool,
    ) -> Result<()> {
        self.words(row, name, note, true)?;
        let pen = self.pen;
        let (at, size) = row;
        let (w, h) = (pen.px(46.0), pen.px(26.0));
        let corner = v2(at.x + size.x - w, at.y + (size.y - h) / 2.0);
        let lit = self.lit(act);
        if on {
            let shape = pen.polygon(&box_of(corner, v2(w, h)), &[0.0; 4])?;
            // El degradado se recorta con la píldora de abajo.
            let pill = pen.pill(corner, v2(w, h))?;
            pen.clipped(&pill, || {
                pen.fill(&shape, &hue(pen, corner, v2(w, h))?);
                Ok(())
            })?;
        } else {
            let shade = veil(if lit { 0x3C } else { 0x26 });
            pen.round(corner.x, corner.y, w, h, h / 2.0, shade)?;
        }
        let (inset, color) = if on { (3.0, DARK) } else { (4.0, TEXT) };
        let inset = pen.px(inset);
        let side = h - 2.0 * inset;
        let x = if on {
            corner.x + w - side - inset
        } else {
            corner.x + inset
        };
        pen.round(
            x,
            corner.y + inset,
            side,
            side,
            side / 2.0,
            solid(color).into(),
        )?;
        if self.focus == Some(act) {
            let out = pen.px(3.0);
            let shape = pen.pill(
                v2(corner.x - out, corner.y - out),
                v2(w + 2.0 * out, h + 2.0 * out),
            )?;
            pen.outline(&shape, &pen.ink(opaque(TEXT))?, pen.px(2.0));
        }
        // Se puede pulsar toda la fila.
        self.zone(at, size, act);
        Ok(())
    }

    /// Una de varias casillas, pegadas a la derecha. Devuelve su centro.
    fn segment(
        &mut self,
        (at, size): (Vector2, Vector2),
        i: usize,
        count: usize,
        act: Act,
        on: bool,
        enabled: bool,
    ) -> Result<Vector2> {
        let pen = self.pen;
        let (w, h, gap) = (pen.px(38.0), pen.px(34.0), pen.px(4.0));
        let x = at.x + size.x - (count - i) as f32 * (w + gap) + gap;
        let corner = v2(x, (at.y + (size.y - h) / 2.0).round());
        if enabled {
            self.button(corner, v2(w, h), act, on)?;
        }
        Ok(v2(x + w / 2.0, corner.y + h / 2.0))
    }
}

/// A row of a list.
pub struct Choice {
    pub name: String,
    /// What the name stands for: the path of the app, or the widget itself.
    pub target: String,
    pub icon: Icon,
    pub on: bool,
}

pub enum Icon {
    /// Yet to be found.
    Pending,
    App(Pixels),
    Widget(Kind),
}

/// A list, as it has to be painted.
pub struct Picker<'a> {
    pub list: List,
    /// Ocupa toda la tarjeta.
    pub size: Vector2,
    pub rows: &'a [Choice],
    pub scroll: f32,
    pub loading: bool,
}

/// Alto de lo que se ve de la lista, y de la lista entera.
pub fn list_heights(scale: f32, card: f32, count: usize) -> (f32, f32) {
    let px = |v: f32| (v * scale).round();
    (card - px(TOP) - px(12.0), count as f32 * px(CHOICE))
}

/// Lo que hay que desplazar la lista para que se vea entera esa fila.
pub fn scroll_for(scale: f32, card: f32, scroll: f32, row: usize) -> f32 {
    let high = (CHOICE * scale).round();
    let (view, _) = list_heights(scale, card, 0);
    let top = row as f32 * high;
    scroll.max(top + high - view).min(top)
}

/// Los trozos de la lista: su cabecera y las filas. Desde la esquina de la tarjeta.
pub fn picker_parts(scale: f32, card: Vector2) -> [Part; 2] {
    let top = (TOP * scale).round();
    let part = |from: f32, to: f32| Part {
        at: v2(0.0, from),
        size: v2(card.x, to - from),
        way: Way::Right,
    };
    [part(0.0, top), part(top, card.y)]
}

/// Pinta la lista y devuelve lo que se puede pulsar, desde la esquina `at` de la tarjeta.
pub fn paint_picker(
    pen: &Pen,
    at: Vector2,
    picker: &Picker,
    over: Option<Act>,
    focus: Option<Act>,
) -> Result<Vec<Zone>> {
    let mut page = Page {
        pen,
        zones: Vec::new(),
        over,
        focus,
    };
    page.picker(picker)?;
    for zone in &mut page.zones {
        zone.at = v2(zone.at.x + at.x, zone.at.y + at.y);
    }
    Ok(page.zones)
}

/// El texto, cortado con puntos suspensivos si no cabe.
pub fn fit(pen: &Pen, text: &str, style: &TextStyle, width: f32) -> Result<String> {
    if pen.measure(text, style)? <= width {
        return Ok(text.into());
    }
    let mut short: String = text.into();
    while short.pop().is_some() {
        let tried = format!("{}…", short.trim_end());
        if pen.measure(&tried, style)? <= width {
            return Ok(tried);
        }
    }
    Ok(String::new())
}

impl Page<'_> {
    fn picker(&mut self, picker: &Picker) -> Result<()> {
        let pen = self.pen;
        let size = picker.size;
        let (pad, top) = (pen.px(PAD), pen.px(TOP));
        let side = pen.px(38.0);
        let corner = v2(pad, ((top - side) / 2.0).round());
        self.button(corner, v2(side, side), Act::ListBack, false)?;
        let middle = v2(corner.x + side / 2.0, corner.y + side / 2.0);
        pen.write("\u{E72B}", middle, &symbols(15.0, TEXT), Align::Center)?;
        let x = corner.x + side + pen.px(14.0);
        let title = style(16.0, 600, TEXT);
        let up = v2(x, middle.y - pen.px(10.0));
        let (name, note, none) = match picker.list {
            List::Apps => (
                "Aplicaciones del dock",
                "Las mismas en todos los temas",
                "No se han encontrado aplicaciones",
            ),
            List::Widgets => (
                "Widgets del escritorio",
                "Cada tema tiene los suyos",
                "Este tema no tiene widgets",
            ),
        };
        pen.write(name, up, &title, Align::Left)?;
        let down = v2(x, middle.y + pen.px(12.0));
        pen.write(note, down, &style(13.0, 400, QUIET), Align::Left)?;
        pen.rect(pad, top - 1.0, size.x - 2.0 * pad, 1.0, veil(0x14))?;

        let (view, long) = list_heights(pen.scale, size.y, picker.rows.len());
        if picker.rows.is_empty() {
            let text = if picker.loading {
                "Buscando tus aplicaciones…"
            } else {
                none
            };
            let middle = v2(size.x / 2.0, top + view / 2.0);
            pen.write(text, middle, &style(14.0, 400, QUIET), Align::Center)?;
            return Ok(());
        }
        let window = pen.polygon(&box_of(v2(0.0, top), v2(size.x, view)), &[0.0; 4])?;
        pen.clipped(&window, || self.choices(picker, top, view))?;
        if long > view {
            let (wide, room) = (pen.px(4.0), view - pen.px(12.0));
            let tall = (room * view / long).max(pen.px(28.0));
            let y = top + pen.px(6.0) + (room - tall) * picker.scroll / (long - view);
            let x = size.x - pen.px(10.0);
            pen.round(x, y, wide, tall, wide / 2.0, veil(0x38))?;
        }
        Ok(())
    }

    fn choices(&mut self, picker: &Picker, top: f32, view: f32) -> Result<()> {
        let pen = self.pen;
        let high = pen.px(CHOICE);
        let (x, wide) = (pen.px(PAD - 10.0), picker.size.x - 2.0 * pen.px(PAD - 10.0));
        let inner = pen.px(10.0);
        for (i, choice) in picker.rows.iter().enumerate() {
            let y = top + i as f32 * high - picker.scroll;
            if y + high <= top || y >= top + view {
                continue;
            }
            let act = Act::Row(i);
            let (at, size) = (v2(x, y + pen.px(2.0)), v2(wide, high - pen.px(4.0)));
            if self.lit(act) {
                pen.round(at.x, at.y, size.x, size.y, pen.px(10.0), veil(0x12))?;
            }
            if self.focus == Some(act) {
                ring(
                    pen,
                    v2(at.x + 1.0, at.y + 1.0),
                    v2(size.x - 2.0, size.y - 2.0),
                    10.0,
                )?;
            }
            let middle = y + high / 2.0;
            let icon = pen.px(32.0);
            let corner = v2(x + inner, (middle - icon / 2.0).round());
            match &choice.icon {
                Icon::App(pixels) => pen.image(pixels, corner, icon)?,
                Icon::Pending => {
                    pen.round(corner.x, corner.y, icon, icon, pen.px(8.0), veil(0x10))?
                }
                Icon::Widget(kind) => {
                    pen.round(corner.x, corner.y, icon, icon, pen.px(8.0), veil(0x16))?;
                    let middle = v2(corner.x + icon / 2.0, corner.y + icon / 2.0);
                    let symbol = widget_symbol(*kind);
                    pen.write(symbol, middle, &symbols(16.0, TEXT), Align::Center)?;
                }
            }
            let side = pen.px(22.0);
            let tick = v2(x + wide - inner - side, (middle - side / 2.0).round());
            let shape = pen.polygon(&box_of(tick, v2(side, side)), &[pen.px(6.0); 4])?;
            if choice.on {
                pen.fill(&shape, &hue(pen, tick, v2(side, side))?);
                let middle = v2(tick.x + side / 2.0, tick.y + side / 2.0);
                pen.write("\u{E73E}", middle, &symbols(13.0, DARK), Align::Center)?;
            } else {
                pen.outline(&shape, &pen.ink(veil(0x60))?, pen.px(1.5));
            }
            let left = corner.x + icon + pen.px(14.0);
            let text = style(15.0, if choice.on { 600 } else { 400 }, TEXT);
            let name = fit(pen, &choice.name, &text, tick.x - pen.px(12.0) - left)?;
            pen.write(&name, v2(left, middle), &text, Align::Left)?;

            // Solo la parte que se ve.
            let (from, to) = (y.max(top), (y + high).min(top + view));
            self.zone(v2(x, from), v2(wide, to - from), act);
        }
        Ok(())
    }
}

/// El degradado del logo, para lo que está encendido.
fn hue(
    pen: &Pen,
    at: Vector2,
    size: Vector2,
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1Brush> {
    let to = v2(at.x + size.x, at.y + size.y);
    pen.gradient(at, to, &HUES[0].map(opaque))
}

/// Una pantalla con el dock en ese borde.
fn edge_symbol(pen: &Pen, middle: Vector2, edge: Side, color: windows::UI::Color) -> Result<()> {
    let (w, h, thick) = (pen.px(20.0), pen.px(15.0), pen.px(4.0));
    let at = v2((middle.x - w / 2.0).round(), (middle.y - h / 2.0).round());
    let shape = pen.polygon(&box_of(at, v2(w, h)), &[3.0 * pen.scale; 4])?;
    pen.outline(&shape, &pen.ink(color)?, pen.px(1.5));
    let (x, y, w, h) = match edge {
        Side::Left => (at.x, at.y, thick, h),
        Side::Right => (at.x + w - thick, at.y, thick, h),
        Side::Top => (at.x, at.y, w, thick),
        Side::Bottom => (at.x, at.y + h - thick, w, thick),
    };
    pen.rect(x, y, w, h, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_to_the_themes_value_leaves_nothing_saved() {
        let base = Theme::builtin().unwrap();
        let mut settings = Settings::default();
        let press = |act, settings: &mut Settings| {
            let mut theme = base.clone();
            settings.apply(&mut theme);
            change(act, &base, &theme, settings);
        };
        for act in [
            Act::AutoHide,
            Act::Bar,
            Act::Start,
            Act::Search,
            Act::Bin,
            Act::DesktopIcons,
        ] {
            press(act, &mut settings);
            assert_ne!(settings, Settings::default(), "{act:?}");
            press(act, &mut settings);
            assert_eq!(settings, Settings::default(), "{act:?}");
        }
        press(Act::Edge(Side::Left), &mut settings);
        press(Act::Icons(IconSize::Large), &mut settings);
        assert_eq!(settings.edge, Some(Side::Left));
        press(Act::Edge(base.dock().edge), &mut settings);
        press(Act::Icons(IconSize::Medium), &mut settings);
        assert_eq!(settings, Settings::default());
    }
}
