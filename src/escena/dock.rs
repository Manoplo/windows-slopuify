//! El dock, en cualquier borde de la pantalla.
//!
//! Todo se calcula en dos ejes que no dependen del borde: `u`, a lo largo del dock, y
//! `v`, desde el borde de la pantalla hacia dentro. `Axis` los pasa a píxeles.

use std::time::{Duration, Instant};

use slopuify::theme::{
    Align, Click, Dock as Spec, DockClock, Icons, Label, Length, Rgba, Side, Start, StartIcon,
    StartMark, Surface, TextStyle, Theme,
};
use windows::{
    UI::Composition::{
        ContainerVisual, Desktop::DesktopWindowTarget, RectangleClip, SpriteVisual, Visual,
        VisualCollection,
    },
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, Result},
};
use windows_numerics::{Vector2, Vector3};

use super::{
    apps::{self, App, Own},
    drop,
    facts::Facts,
    search::Spot,
    shelf::{Item, Shelf},
    ui::*,
};

/// Lo que ocupan la marca de Inicio y el reloj en un dock de borde a borde.
pub const HEAD: f32 = 110.0;
pub const FOOT: f32 = 160.0;
/// La parte del reloj que abre las notificaciones; el resto abre la red.
const TIME: f32 = 110.0;
/// Sin marca o sin reloj, lo que se deja libre en ese extremo.
pub const END: f32 = 16.0;
/// Espacio hacia el escritorio para iconos ampliados, etiquetas y arrastres.
const ROOM_ACROSS: f32 = 300.0;
const ROOM_SIDE: f32 = 480.0;
/// Lo que se asoma un icono al pulsarlo, y lo que salta al abrirse.
const NUDGE: f32 = 8.0;
const HOP: f32 = 26.0;
/// Escondido, la franja del borde que lo hace volver.
const TRIGGER: f32 = 2.0;
/// Segundos que tarda en esconderse: al quitar el ratón y recién puesto el tema.
const LINGER: f32 = 0.5;
const LINGER_FIRST: f32 = 2.2;
/// Rapidez con la que se esconde y vuelve.
const HIDE_SPEED: f32 = 13.0;
/// Rapidez con la que aparece «Quitar».
const TAG_SPEED: f32 = 14.0;
/// Rapidez con la que se apaga la luz al ponerse una ventana detrás.
const DIM_SPEED: f32 = 10.0;
/// Cada cuánto se mira si la papelera se ha llenado o vaciado.
const BIN_EVERY: Duration = Duration::from_secs(4);

/// Los iconos del principio que no son apps. En un dock con marca, esa marca ya hace de
/// Inicio o de apagado.
pub fn own_icons(spec: &Spec) -> Vec<Own> {
    let first = matches!(spec.start, Start::Icon(_)).then_some(first_own(spec));
    first
        .into_iter()
        .chain(spec.search.then_some(Own::Search))
        .collect()
}

/// Sin Inicio no habría forma de apagar el PC: su sitio lo ocupa el botón de apagado.
pub fn first_own(spec: &Spec) -> Own {
    if spec.show_start {
        Own::Start
    } else {
        Own::Power
    }
}

#[derive(Clone, Copy)]
pub struct Axis {
    edge: Side,
    screen: RECT,
    /// Largo y fondo de la ventana, en píxeles reales.
    pub along: f32,
    depth: f32,
}

impl Axis {
    pub fn new(edge: Side, screen: RECT, depth: f32) -> Self {
        let along = match edge {
            Side::Left | Side::Right => screen.bottom - screen.top,
            Side::Top | Side::Bottom => screen.right - screen.left,
        } as f32;
        Self {
            edge,
            screen,
            along,
            depth,
        }
    }

    pub fn vertical(&self) -> bool {
        matches!(self.edge, Side::Left | Side::Right)
    }

    /// Lo que mide la pantalla desde el borde del dock hasta el contrario.
    fn across(&self) -> f32 {
        let s = &self.screen;
        let far = if self.vertical() {
            s.right - s.left
        } else {
            s.bottom - s.top
        };
        far as f32
    }

    pub fn size(&self, along: f32, across: f32) -> Vector2 {
        if self.vertical() {
            v2(across, along)
        } else {
            v2(along, across)
        }
    }

    /// Esquina de una caja que empieza en `u` y va de `v` hacia dentro.
    pub fn at(&self, u: f32, v: f32, across: f32) -> Vector3 {
        match self.edge {
            Side::Left => v3(v, u),
            Side::Right => v3(self.depth - v - across, u),
            Side::Top => v3(u, v),
            Side::Bottom => v3(u, self.depth - v - across),
        }
    }

    /// De un punto de la pantalla a `(u, v)`.
    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        let s = &self.screen;
        match self.edge {
            Side::Left => (y - s.top as f32, x - s.left as f32),
            Side::Right => (y - s.top as f32, s.right as f32 - x),
            Side::Top => (x - s.left as f32, y - s.top as f32),
            Side::Bottom => (x - s.left as f32, s.bottom as f32 - y),
        }
    }

    /// Una zona de la pantalla.
    fn area(&self, u: (f32, f32), v: (f32, f32)) -> RECT {
        let s = self.screen;
        let ((u0, u1), (v0, v1)) = ((u.0 as i32, u.1 as i32), (v.0 as i32, v.1 as i32));
        let (left, top, right, bottom) = match self.edge {
            Side::Left => (s.left + v0, s.top + u0, s.left + v1, s.top + u1),
            Side::Right => (s.right - v1, s.top + u0, s.right - v0, s.top + u1),
            Side::Top => (s.left + u0, s.top + v0, s.left + u1, s.top + v1),
            Side::Bottom => (s.left + u0, s.bottom - v1, s.left + u1, s.bottom - v0),
        };
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
}

pub struct Look {
    /// En una tinta; solo si el tema los imprime.
    printed: Option<Canvas>,
    color: Canvas,
    plate: Option<Plate>,
    /// Lo hundida que está la placa: 1 si es la app activa.
    pressed: f32,
    mark: Option<(SpriteVisual, RectangleClip)>,
    label: Tag,
    size: f32,
    /// 0 en reposo, 1 con el ratón encima.
    glow: f32,
    /// Largo de la marca.
    ink: f32,
    bounce: f32,
    nudge: f32,
    /// Lo que se hincha con algo encima a punto de caer dentro.
    lure: f32,
}

/// La placa de un icono en sus dos estados, y lo que miden con su sombra respecto al icono.
struct Plate {
    raised: Canvas,
    front: Option<(Canvas, f32)>,
    grow: f32,
}

impl Plate {
    fn new(ui: &Ui, theme: &Theme, icons: &Icons) -> Result<Option<Self>> {
        let Some(spec) = &icons.plate else {
            return Ok(None);
        };
        let side = icons.size + 2.0 * spec.grow;
        let paint = |surface: &Surface| -> Result<(Canvas, f32)> {
            let material = theme.material(surface);
            let room = material.margin();
            let all = ui.px(side + 2.0 * room);
            let canvas = ui.canvas(all, all)?;
            ui.draw(&canvas, |pen| {
                let (at, side) = (room * ui.scale, side * ui.scale);
                pen.surface(v2(at, at), v2(side, side), surface, material, None)
            })?;
            Ok((canvas, (side + 2.0 * room) / icons.size))
        };
        let (raised, grow) = paint(&spec.surface)?;
        let front = spec.front.as_ref().map(paint).transpose()?;
        Ok(Some(Self {
            raised,
            front,
            grow,
        }))
    }

    /// Centrada donde el icono, que mide `size`.
    fn place(&self, axis: &Axis, u: f32, v: f32, size: f32, seen: f32, pressed: f32) -> Result<()> {
        // Sin otra para la app activa, se queda la de siempre.
        let pressed = if self.front.is_some() { pressed } else { 0.0 };
        let raised = (&self.raised, self.grow, 1.0 - pressed);
        let front = self.front.as_ref().map(|(c, grow)| (c, *grow, pressed));
        for (canvas, grow, part) in [raised].into_iter().chain(front) {
            let side = size * grow;
            let visual = &canvas.visual;
            visual.SetSize(v2(side, side))?;
            visual.SetOffset(axis.at(u - side / 2.0, v - side / 2.0, side))?;
            visual.SetOpacity(seen * part)?;
        }
        Ok(())
    }

    fn canvases(&self) -> impl Iterator<Item = &Canvas> {
        [&self.raised]
            .into_iter()
            .chain(self.front.as_ref().map(|f| &f.0))
    }
}

pub struct Dock {
    theme: Theme,
    _target: DesktopWindowTarget,
    hwnd: HWND,
    input: HWND,
    spec: Spec,
    axis: Axis,
    panel: Panel,
    layers: VisualCollection,
    line: SpriteVisual,
    /// «Quitar», mientras se arrastra una app hacia fuera.
    bin: Tag,
    /// Cuánto se ve, de 0 a 1.
    bin_glow: f32,
    foot: Option<Canvas>,
    shown: Option<(u32, u32)>,
    pub shelf: Shelf<Look>,
    inside: bool,
    scale: f32,
    /// Lo que se desplaza al esconderse. Aparte de la raíz, que tiene su animación.
    body: ContainerVisual,
    hidden: bool,
    /// De 0, a la vista, a 1, escondido del todo.
    away: f32,
    /// Segundos que faltan para esconderse.
    linger: f32,
    /// Hay algo abierto junto al dock: no se esconde.
    hold: bool,
    /// Si la papelera se dibujó llena.
    bin_full: bool,
    bin_seen: Instant,
    /// Hasta dónde llega su luz por fuera, si el tema se la da.
    pub glow_reach: Option<f32>,
    /// Tiene una ventana detrás, y cuánto se ha apagado ya la luz por ello.
    covered: bool,
    dim: f32,
}

impl Dock {
    pub fn new(ui: &Ui, screen: RECT, theme: &Theme) -> Result<Self> {
        let spec = theme.dock().clone();
        let full = spec.length == Length::Full;
        let room = match spec.edge {
            Side::Left | Side::Right => ROOM_SIDE,
            Side::Top | Side::Bottom => ROOM_ACROSS,
        };
        let reach = ui.px(spec.margin) + ui.px(spec.thickness);
        let axis = Axis::new(spec.edge, screen, reach + ui.px(room));
        let window = axis.area((0.0, axis.along), (0.0, axis.depth));
        let hwnd = create_window(Role::Ghost, window, true)?;
        let input = create_window(Role::DockInput, window, true)?;

        let root = ui.c.CreateContainerVisual()?;
        let body = ui.c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        let layers = body.Children()?;
        let flush = (full && spec.margin == 0.0).then_some(spec.edge);
        let start = axis.size(ui.px(100.0), ui.px(spec.thickness));
        let material = theme.material(&spec.surface);
        let panel = Panel::new(ui, start.x, start.y, &spec.surface, material, flush)?;
        layers.InsertAtTop(&panel.root)?;
        let sep = &spec.separator;
        let line = axis.size(ui.px(sep.thickness), ui.px(sep.length));
        let line = ui.solid(line.x, line.y, sep.color.into())?;
        layers.InsertAtTop(&line)?;
        let bin = Tag::new(ui, "Quitar", &spec.label, true)?;
        layers.InsertAtTop(&bin.canvas.visual)?;

        let mut fixed = Vec::new();
        for own in own_icons(&spec) {
            let app = App::own(own);
            let look = Look::new(ui, &layers, theme, axis, &app)?;
            fixed.push((app, look));
        }
        let last = match spec.recycle_bin {
            true => {
                let app = App::own(Own::Bin);
                let look = Look::new(ui, &layers, theme, axis, &app)?;
                Some((app, look))
            }
            false => None,
        };
        if let Start::Mark(mark) = &spec.start {
            let size = axis.size(ui.px(HEAD), ui.px(spec.thickness));
            let head = ui.canvas(size.x, size.y)?;
            let own = first_own(&spec);
            ui.draw(&head, |pen| {
                paint_mark(pen, mark, own, size, axis.vertical())
            })?;
            let at = axis.at(
                ui.px(spec.margin),
                ui.px(spec.margin),
                ui.px(spec.thickness),
            );
            head.visual.SetOffset(at)?;
            layers.InsertAtTop(&head.visual)?;
        }
        let foot = match &spec.clock {
            Some(_) => {
                let size = axis.size(ui.px(FOOT), ui.px(spec.thickness));
                let foot = ui.canvas(size.x, size.y)?;
                foot.visual.SetOffset(axis.at(
                    axis.along - ui.px(spec.margin) - ui.px(FOOT),
                    ui.px(spec.margin),
                    ui.px(spec.thickness),
                ))?;
                layers.InsertAtTop(&foot.visual)?;
                Some(foot)
            }
            None => None,
        };

        let target = ui.attach(hwnd, &root)?;
        ui.enter(&root.cast::<Visual>()?, v3(0.0, 0.0), spec.enter.as_ref())?;
        if !spec.auto_hide {
            let taken = ui.px(spec.thickness + 2.0 * spec.margin);
            reserve(hwnd, spec.edge, axis.area((0.0, axis.along), (0.0, taken)));
        }
        let shelf = Shelf::new(spec.icons.size + spec.icons.gap, sep.space, fixed, last);
        let spec_bin = spec.recycle_bin;
        drop::set_bin(None);
        let mut dock = Self {
            theme: theme.clone(),
            _target: target,
            hwnd,
            input,
            spec,
            axis,
            panel,
            layers,
            line,
            bin,
            bin_glow: 0.0,
            foot,
            shown: None,
            shelf,
            inside: false,
            scale: ui.scale,
            body,
            hidden: false,
            away: 0.0,
            linger: LINGER_FIRST,
            hold: false,
            bin_full: spec_bin && apps::bin_is_full(),
            bin_seen: Instant::now(),
            // El difuminado se ve hasta dos tercios de lo que mide.
            glow_reach: material
                .highlight
                .as_ref()
                .map(|l| l.offset_x.abs().max(l.offset_y.abs()) + l.blur * 0.67),
            covered: false,
            dim: 0.0,
        };
        dock.sync(ui)?;
        dock.shelf.settle();
        if dock.spec.enter.is_none() {
            let size = dock.spec.icons.size;
            dock.shelf.items.iter_mut().for_each(|i| i.view.size = size);
        }
        // Al cambiar un ajuste con una ventana detrás, que no dé un destello.
        dock.look_behind();
        dock.dim = dock.covered as u8 as f32;
        dock.panel.dim(dock.dim)?;
        dock.layout()?;
        dock.place_input()?;
        dock.show(true);
        Ok(dock)
    }

    fn full(&self) -> bool {
        self.spec.length == Length::Full
    }

    /// Centro de la balda en `u` y cuánto encoge todo si no cabe.
    fn frame(&self) -> (f32, f32) {
        let s = self.scale;
        let rest = self.shelf.rest().1.max(1.0);
        if !self.full() {
            let wanted = (rest + 2.0 * self.spec.icons.padding) * s;
            let zoom = ((self.axis.along - 120.0 * s) / wanted).min(1.0);
            return (self.axis.along / 2.0, zoom);
        }
        let head = match self.spec.start {
            Start::Mark(_) => HEAD,
            Start::Icon(_) => END,
        } + self.spec.margin;
        let foot = if self.foot.is_some() { FOOT } else { END } + self.spec.margin;
        let room = self.axis.along / s - head - foot;
        ((head + room / 2.0) * s, (room / rest).min(1.0))
    }

    /// Grosor del dock, en píxeles reales. De borde a borde no encoge.
    fn thickness(&self, zoom: f32) -> f32 {
        let zoom = if self.full() { 1.0 } else { zoom };
        self.spec.thickness * self.scale * zoom
    }

    pub fn sync(&mut self, ui: &Ui) -> Result<bool> {
        let (layers, theme, axis) = (&self.layers, &self.theme, self.axis);
        let changed = self.shelf.sync(
            |app| Look::new(ui, layers, theme, axis, app),
            |look| look.remove(layers),
        )?;
        if changed {
            self.place_input()?;
        }
        Ok(changed)
    }

    /// Al llenar o vaciar la papelera cambia su icono. Devuelve si ha cambiado.
    /// `now`: sin esperar a que toque.
    pub fn watch_bin(&mut self, ui: &Ui, now: bool) -> Result<bool> {
        // Preguntarlo tarda más que un fotograma: solo de vez en cuando.
        if !self.spec.recycle_bin || (!now && self.bin_seen.elapsed() < BIN_EVERY) {
            return Ok(false);
        }
        self.bin_seen = Instant::now();
        let full = apps::bin_is_full();
        if std::mem::replace(&mut self.bin_full, full) == full {
            return Ok(false);
        }
        let is_bin = |i: &&mut Item<Look>| i.app.own == Some(Own::Bin);
        let Some(item) = self.shelf.items.iter_mut().find(is_bin) else {
            return Ok(false);
        };
        let app = App::own(Own::Bin);
        let mut look = Look::new(ui, &self.layers, &self.theme, self.axis, &app)?;
        look.size = item.view.size;
        look.glow = item.view.glow;
        item.app = app;
        std::mem::replace(&mut item.view, look).remove(&self.layers);
        Ok(true)
    }

    pub fn look_behind(&mut self) -> bool {
        let Some(reach) = self.glow_reach else {
            return false;
        };
        let (_, zoom) = self.frame();
        let margin = self.spec.margin * self.scale;
        let long = if self.full() {
            self.axis.along - 2.0 * margin
        } else {
            let icons = &self.spec.icons;
            (self.shelf.rest().1 - icons.gap + 2.0 * icons.padding) * self.scale * zoom
        };
        let (start, reach) = ((self.axis.along - long) / 2.0, reach * self.scale);
        let area = self.axis.area(
            (start - reach, start + long + reach),
            (0.0, margin + self.thickness(zoom) + reach),
        );
        let covered = apps::any_over(area);
        std::mem::replace(&mut self.covered, covered) != covered
    }

    pub fn hold(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.hold, on) != on
    }

    /// La pantalla sin el dock, y por dónde cae la lupa.
    pub fn search_spot(&self) -> Spot {
        let (center, zoom) = self.frame();
        let (centers, _) = self.shelf.rest();
        let lens = self
            .shelf
            .items
            .iter()
            .position(|i| i.app.own == Some(Own::Search));
        let u = lens.map_or(center, |i| center + centers[i] * self.scale * zoom);
        let deep = self.spec.margin * self.scale + self.thickness(zoom);
        let free = self
            .axis
            .area((0.0, self.axis.along), (deep, self.axis.across()));
        let from = if self.axis.vertical() {
            self.axis.screen.top
        } else {
            self.axis.screen.left
        };
        Spot {
            edge: self.spec.edge,
            free,
            along: from + u as i32,
        }
    }

    pub fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        // El largo crece alrededor del cursor: se deshace esa expansión para que el icono
        // señalado sea siempre el que está debajo.
        let gap = self.spec.icons.gap;
        let rest = self.shelf.rest().1.max(1.0);
        let ratio = self.shelf.arrange(|i| i.view.size + gap).1.max(1.0) / rest;
        let (center, zoom) = self.frame();
        let s = self.scale * zoom;
        let middle = self.spec.margin * self.scale + self.thickness(zoom) / 2.0;
        self.shelf.point(at.map(|(x, y)| {
            let (u, v) = self.axis.local(x, y);
            ((u - center) / s / ratio, (v - middle) / s)
        }));
        if self.inside != at.is_some() {
            self.inside = at.is_some();
            self.place_input()?;
        }
        Ok(())
    }

    pub fn click(&mut self) {
        if let Some((i, opening)) = self.shelf.click() {
            let look = &mut self.shelf.items[i].view;
            match self.spec.click {
                Click::Bounce if opening => look.bounce = 1.0,
                Click::Nudge => look.nudge = 1.0,
                _ => {}
            }
        }
    }

    /// La marca abre Inicio; en el reloj, los símbolos abren red y volumen, y la hora,
    /// las notificaciones.
    pub fn tap(&self, x: f32, y: f32) -> bool {
        let (u, v) = self.axis.local(x, y);
        let s = self.scale;
        if !self.full() || !(0.0..=(self.spec.margin + self.spec.thickness) * s).contains(&v) {
            return false;
        }
        let from_start = u / s - self.spec.margin;
        let from_end = (self.axis.along - u) / s - self.spec.margin;
        if from_start < HEAD && matches!(self.spec.start, Start::Mark(_)) {
            first_own(&self.spec).press();
        } else if from_end < FOOT && self.foot.is_some() {
            apps::press_with_win(Some(if from_end < TIME { b'N' } else { b'A' }));
        } else {
            return false;
        }
        true
    }

    pub fn clock(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        let (Some(foot), Some(spec)) = (&self.foot, &self.spec.clock) else {
            return Ok(());
        };
        let now = (facts.now.hour, facts.now.minute);
        if self.shown == Some(now) {
            return Ok(());
        }
        let size = (ui.px(FOOT), ui.px(self.spec.thickness));
        let vertical = self.axis.vertical();
        ui.draw(foot, |pen| paint_clock(pen, spec, facts, size, vertical))?;
        self.shown = Some(now);
        Ok(())
    }

    /// Un fotograma. Devuelve si todavía hay algo moviéndose.
    pub fn tick(&mut self, dt: f32) -> Result<bool> {
        let follow = 1.0 - (-dt * self.spec.speed).exp();
        let mut moving = self.shelf.tick(follow);
        if let Some(item) = self.shelf.just_lifted() {
            // Por encima de sus vecinas mientras se arrastra.
            for canvas in item.view.plate.iter().flat_map(Plate::canvases) {
                self.layers.Remove(&canvas.visual)?;
                self.layers.InsertAtTop(&canvas.visual)?;
            }
            self.layers.Remove(&item.view.color.visual)?;
            self.layers.InsertAtTop(&item.view.color.visual)?;
            self.layers.Remove(&self.bin.canvas.visual)?;
            self.layers.InsertAtTop(&self.bin.canvas.visual)?;
        }
        let hovered = self.shelf.hovered();
        let dragging = self.shelf.dragging();
        let lured = self.shelf.over_bin();
        let (centers, _) = self.shelf.rest();
        let cursor = self.shelf.cursor_along().filter(|_| !dragging);
        let (size, hover) = (self.spec.icons.size, &self.spec.hover);
        for (i, item) in self.shelf.items.iter_mut().enumerate() {
            let near = cursor.map_or(0.0, |x| (-((x - centers[i]) / hover.reach).powi(2)).exp());
            // Con una app del dock encima, el letrero que toca es «Quitar».
            let over = if dragging {
                lured == Some(i) && hovered.is_none()
            } else {
                hovered == Some(i)
            };
            let ink = match &self.spec.marker {
                // La que se arrastra va sin marca.
                Some(m) if !(dragging && hovered == Some(i)) => [
                    (item.front, m.front),
                    (item.open(), m.open),
                    (over, m.hover),
                ]
                .into_iter()
                .filter(|(is, _)| *is)
                .fold(0.0f32, |longest, (_, long)| longest.max(long)),
                _ => 0.0,
            };
            let front = item.front as u8 as f32;
            let look = &mut item.view;
            for (value, target, small) in [
                (&mut look.pressed, front, 0.005),
                (&mut look.size, size * (1.0 + hover.grow * near), 0.05),
                (&mut look.glow, over as u8 as f32, 0.005),
                (&mut look.ink, ink, 0.1),
                (&mut look.nudge, 0.0, 0.01),
                (&mut look.lure, (lured == Some(i)) as u8 as f32, 0.005),
            ] {
                *value += (target - *value) * follow;
                if (target - *value).abs() > small {
                    moving = true;
                } else {
                    *value = target;
                }
            }
            if look.bounce > 0.0 {
                look.bounce = (look.bounce - dt / 1.6).max(0.0);
                moving = true;
            }
        }
        let leaving = self.shelf.held().is_some_and(|h| h.1) as u8 as f32;
        self.bin_glow += (leaving - self.bin_glow) * (1.0 - (-dt * TAG_SPEED).exp());
        if (leaving - self.bin_glow).abs() > 0.005 {
            moving = true;
        } else {
            self.bin_glow = leaving;
        }
        let covered = self.covered as u8 as f32;
        if self.dim != covered {
            self.dim += (covered - self.dim) * (1.0 - (-dt * DIM_SPEED).exp());
            if (covered - self.dim).abs() < 0.005 {
                self.dim = covered;
            }
            self.panel.dim(self.dim)?;
            moving |= self.dim != covered;
        }
        self.layout()?;
        Ok(self.hide(dt)? || moving)
    }

    /// Se esconde cuando nadie lo usa. Devuelve si todavía le falta algo.
    fn hide(&mut self, dt: f32) -> Result<bool> {
        if !self.spec.auto_hide {
            return Ok(false);
        }
        let used = self.inside || self.hold || self.shelf.in_use();
        if used {
            self.linger = LINGER;
        } else {
            self.linger -= dt;
        }
        let hidden = self.linger <= 0.0;
        if hidden != self.hidden {
            self.hidden = hidden;
            self.place_input()?;
        }
        let target = hidden as u8 as f32;
        self.away += (target - self.away) * (1.0 - (-dt * HIDE_SPEED).exp());
        if (target - self.away).abs() < 0.002 {
            self.away = target;
        }
        // Un poco más que el dock, para que se vaya también su sombra.
        let far = (self.spec.margin + self.spec.thickness + 40.0) * self.scale * self.away;
        let (x, y) = match self.spec.edge {
            Side::Left => (-far, 0.0),
            Side::Right => (far, 0.0),
            Side::Top => (0.0, -far),
            Side::Bottom => (0.0, far),
        };
        self.body.SetOffset(v3(x, y))?;
        let waiting = !hidden && !used;
        Ok(waiting || self.away != target)
    }

    fn layout(&self) -> Result<()> {
        let (axis, spec) = (&self.axis, &self.spec);
        let (icons, scale) = (&spec.icons, self.scale);
        let (center, zoom) = self.frame();
        let s = scale * zoom;
        let margin = (spec.margin * scale).round();
        let thickness = self.thickness(zoom);
        let (centers, length) = self.shelf.arrange(|i| i.view.size + icons.gap);

        let long = if self.full() {
            axis.along - 2.0 * margin
        } else {
            (length - icons.gap + 2.0 * icons.padding) * s
        };
        let size = axis.size(long, thickness);
        self.panel.resize(size.x, size.y)?;
        self.panel
            .root
            .SetOffset(axis.at((axis.along - long) / 2.0, margin, thickness))?;

        // Dónde se apoyan los iconos. Si solo encogen ellos, siguen centrados en su sitio.
        let floor = margin
            + if self.full() {
                (icons.inset + icons.size / 2.0) * scale - icons.size * s / 2.0
            } else {
                icons.inset * s
            };
        // Lo más lejos que se dibuja una app arrastrada: más allá la cortaría la ventana.
        let tag = if axis.vertical() {
            180.0
        } else {
            spec.label.height + 24.0
        };
        let leash = axis.depth - floor - (icons.size + tag) * scale;
        let held = self.shelf.held();
        for (i, (item, x)) in self.shelf.items.iter().zip(&centers).enumerate() {
            let look = &item.view;
            let size = look.size * s;
            let u = center + x * s;
            let hop =
                (look.bounce * std::f32::consts::PI * 3.0).sin().abs() * look.bounce * HOP * s;
            let v = floor
                + hop
                + (look.glow * spec.hover.shift + look.nudge * NUDGE) * scale
                + (item.away * s).min(leash);
            let lifted = held.is_some_and(|h| h.0 == i);
            let leaving = held == Some((i, true));
            // Se hincha sin empujar a las demás.
            let size = size * (1.0 + 0.22 * look.lure);
            let mut v = v - look.size * s * 0.11 * look.lure;
            if let Some(plate) = &look.plate {
                // El icono crece dentro de su placa, que no cambia de tamaño.
                let rest = (icons.size * s).min(size);
                v -= (size - rest) / 2.0;
                let seen = if lifted {
                    1.0 - 0.45 * self.bin_glow
                } else {
                    1.0
                };
                plate.place(axis, u, v + size / 2.0, rest, seen, look.pressed)?;
            }
            let at = axis.at(u - size / 2.0, v, size);
            if item.app.own == Some(Own::Bin) {
                let half = (icons.size + icons.gap) * s / 2.0;
                let deep = margin + thickness + icons.size * scale;
                drop::set_bin(Some(axis.area((u - half, u + half), (0.0, deep))));
            }
            for canvas in look.printed.iter().chain([&look.color]) {
                canvas.visual.SetSize(v2(size, size))?;
                canvas.visual.SetOffset(at)?;
            }
            let color = match (lifted, look.printed.is_none()) {
                (true, _) => 1.0 - 0.45 * self.bin_glow,
                (_, true) => 1.0,
                _ => look.glow,
            };
            look.color.visual.SetOpacity(color)?;
            if let Some(printed) = &look.printed {
                printed.visual.SetOpacity(if lifted { 0.0 } else { 1.0 })?;
            }
            if let (Some((mark, clip)), Some(m)) = (&look.mark, &spec.marker) {
                let (long, thick) = (look.ink * s, (m.thickness * scale).round().max(1.0));
                let box_size = axis.size(long, thick);
                mark.SetSize(box_size)?;
                clip.SetRight(box_size.x)?;
                clip.SetBottom(box_size.y)?;
                let mut from = u - long / 2.0;
                if m.round {
                    from = from.round();
                }
                mark.SetOffset(axis.at(from, margin + (m.inset * scale).round(), thick))?;
            }

            // La etiqueta, por fuera de lo que más sobresalga.
            let outer = (margin + thickness).max(floor + size);
            let l = &spec.label;
            look.label.canvas.visual.SetOpacity(look.glow)?;
            look.label.place(
                axis,
                u,
                outer + (l.gap - l.slide * (1.0 - look.glow)) * scale,
            )?;
            if leaving {
                let plate = icons.plate.as_ref().map_or(0.0, |p| p.grow);
                self.bin.place(axis, u, v + size + (10.0 + plate) * scale)?;
            }
        }
        // Al irse se queda donde estaba, encogiéndose.
        self.bin.canvas.visual.SetOpacity(self.bin_glow)?;
        self.bin.grow(0.7 + 0.3 * self.bin_glow)?;

        let first = self.shelf.first_running();
        let line = self.shelf.items.get(first).filter(|_| first > 0);
        if let Some(item) = line {
            let sep = &spec.separator;
            let edge = centers[first] - item.shift - (item.view.size + icons.gap + sep.space) / 2.0;
            let across = (sep.length * scale).round();
            let v = floor + (icons.size * s - across) / 2.0;
            self.line
                .SetOffset(axis.at((center + edge * s).round(), v.round(), across))?;
        }
        self.line.SetOpacity(if line.is_some() { 1.0 } else { 0.0 })
    }

    /// La zona que recibe el ratón: justa en reposo, más ancha con iconos ampliados.
    fn place_input(&self) -> Result<()> {
        let (_, zoom) = self.frame();
        let s = self.scale * zoom;
        let grow = if self.inside {
            self.spec.hover.grow
        } else {
            0.0
        };
        let margin = self.spec.margin * self.scale;
        let inner = if self.hidden {
            (TRIGGER * self.scale).ceil()
        } else {
            margin + self.thickness(zoom) + 50.0 * grow * s
        };
        // Al volver, el ratón está en el mismo borde: ahí también tiene que contar.
        let outer = if self.spec.auto_hide { 0.0 } else { margin };
        let r = if self.full() {
            self.axis.area((0.0, self.axis.along), (0.0, inner))
        } else {
            let icons = &self.spec.icons;
            let long = (self.shelf.rest().1 - icons.gap + 2.0 * icons.padding + 150.0 * grow) * s;
            let start = (self.axis.along - long) / 2.0;
            self.axis.area((start, start + long), (outer, inner))
        };
        // SAFETY: ventana de este hilo.
        unsafe {
            SetWindowPos(
                self.input,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE,
            )
        }
    }

    pub fn show(&self, visible: bool) {
        show_window(self.hwnd, visible);
        show_window(self.input, visible);
    }
}

impl Look {
    fn new(
        ui: &Ui,
        layers: &VisualCollection,
        theme: &Theme,
        axis: Axis,
        app: &App,
    ) -> Result<Self> {
        let spec = theme.dock();
        let icons = &spec.icons;
        // Se dibuja al tamaño máximo: ampliado se ve nítido.
        let big = ui.px(icons.size * (1.0 + spec.hover.grow));
        let color = ui.canvas(big, big)?;
        let mut printed = None;
        match (&app.icon, app.own) {
            (Some(pixels), _) => {
                let corner = v2(0.0, 0.0);
                ui.draw(&color, |pen| pen.image(pixels, corner, big))?;
                if let Some(print) = &icons.print {
                    let (ink, paper) = (print.ink, print.paper);
                    let pixels = pixels.printed([ink.r, ink.g, ink.b], [paper.r, paper.g, paper.b]);
                    let canvas = ui.canvas(big, big)?;
                    ui.draw(&canvas, |pen| pen.image(&pixels, corner, big))?;
                    printed = Some(canvas);
                }
            }
            (None, Some(own)) => ui.draw(&color, |pen| {
                paint_own(pen, &spec.start, own, v2(0.0, 0.0), big)
            })?,
            (None, None) => {}
        }
        let label = Tag::new(ui, &app.name, &spec.label, false)?;
        if spec.label.gap < spec.label.slide {
            // Debajo del dock: al deslizarse, sale de detrás.
            layers.InsertAtBottom(&label.canvas.visual)?;
        } else {
            // No llega a tocarlo: encima, que su sombra no la manche.
            layers.InsertAtTop(&label.canvas.visual)?;
        }
        let plate = Plate::new(ui, theme, icons)?;
        let plates = plate.iter().flat_map(Plate::canvases);
        for canvas in plates.chain(&printed).chain([&color]) {
            layers.InsertAtTop(&canvas.visual)?;
        }
        let mark = match &spec.marker {
            Some(m) => {
                let size = axis.size(0.0, ui.px(m.thickness));
                let mark = ui.solid(size.x, size.y, m.color.into())?;
                let r = if m.round {
                    m.thickness * ui.scale / 2.0
                } else {
                    0.0
                };
                let r = v2(r, r);
                let clip = ui
                    .c
                    .CreateRectangleClipWithSidesAndRadius(0.0, 0.0, size.x, size.y, r, r, r, r)?;
                mark.SetClip(&clip)?;
                layers.InsertAtTop(&mark)?;
                Some((mark, clip))
            }
            None => None,
        };
        Ok(Self {
            printed,
            color,
            plate,
            pressed: 0.0,
            mark,
            label,
            // Aparece creciendo.
            size: icons.size * 0.3,
            glow: 0.0,
            ink: 0.0,
            bounce: 0.0,
            nudge: 0.0,
            lure: 0.0,
        })
    }

    fn remove(self, layers: &VisualCollection) {
        // Si ya no está en el árbol, no hay nada que quitar.
        let plates = self.plate.iter().flat_map(Plate::canvases);
        for canvas in plates
            .chain(&self.printed)
            .chain([&self.color, &self.label.canvas])
        {
            let _ = layers.Remove(&canvas.visual);
        }
        if let Some((mark, _)) = &self.mark {
            let _ = layers.Remove(mark);
        }
    }
}

fn glyph(own: Own) -> &'static str {
    match own {
        Own::Start => "\u{E782}",
        Own::Search => "\u{E721}",
        Own::Power => "\u{E7E8}",
        // Solo si Windows no da su icono.
        Own::Bin => "\u{E74D}",
    }
}

fn symbols(size: f32, color: Rgba) -> TextStyle {
    TextStyle {
        font: Some("Segoe Fluent Icons".into()),
        size,
        weight: 400,
        italic: false,
        color,
    }
}

/// Un icono propio, a `big` píxeles, con el aspecto que el tema da al de Inicio.
pub fn paint_own(pen: &Pen, start: &Start, own: Own, at: Vector2, big: f32) -> Result<()> {
    let middle = v2(at.x + big / 2.0, at.y + big / 2.0);
    let (part, color) = match start {
        Start::Icon(icon) if own == Own::Start => return paint_start(pen, icon, at, big),
        Start::Icon(icon) => {
            pen.round(at.x, at.y, big, big, big * 0.24, icon.plate.into())?;
            (0.5, icon.panes[3])
        }
        // Sin placa, como la marca: el símbolo llena más.
        Start::Mark(mark) => (0.72, mark.style.color),
    };
    let style = symbols(big * part / pen.scale, color);
    pen.write(glyph(own), middle, &style, Align::Center)?;
    Ok(())
}

/// La letra o el símbolo que hace de botón de Inicio o, sin él, el de apagado.
pub fn paint_mark(
    pen: &Pen,
    mark: &StartMark,
    own: Own,
    size: Vector2,
    vertical: bool,
) -> Result<()> {
    let mut at = if vertical {
        v2(size.x / 2.0, pen.px(52.0))
    } else {
        v2(pen.px(52.0), size.y / 2.0)
    };
    if own != Own::Start {
        let style = symbols(mark.style.size * 0.65, mark.style.color);
        pen.write(glyph(own), at, &style, Align::Center)?;
        return Ok(());
    }
    if mark.dot.is_some() {
        at.x -= pen.px(4.0);
    }
    let w = pen.write(&mark.text, at, &mark.style, Align::Center)?;
    if let Some(color) = mark.dot {
        // Como un punto final: proporcional a la letra.
        let k = mark.style.size / 46.0;
        let dot = blob(
            at.x + w / 2.0 + pen.px(7.0 * k),
            at.y + pen.px(11.0 * k),
            pen.px(4.5 * k),
            &[1.0; 6],
        );
        pen.curve(&dot, true, 0.0, color.into())?;
    }
    Ok(())
}

/// Las cuatro ventanitas de Inicio, a `big` píxeles.
fn paint_start(pen: &Pen, start: &StartIcon, at: Vector2, big: f32) -> Result<()> {
    pen.round(at.x, at.y, big, big, big * 0.24, start.plate.into())?;
    let (side, gap) = (big * 0.22, big * 0.07);
    let first = (big - 2.0 * side - gap) / 2.0;
    for (i, pane) in start.panes.iter().enumerate() {
        let x = at.x + first + (i % 2) as f32 * (side + gap);
        let y = at.y + first + (i / 2) as f32 * (side + gap);
        pen.round(x, y, side, side, side * 0.3, (*pane).into())?;
    }
    Ok(())
}

/// Hora y símbolos de red y volumen, en una zona de `long` por `wide`.
pub fn paint_clock(
    pen: &Pen,
    spec: &DockClock,
    facts: &Facts,
    (long, wide): (f32, f32),
    vertical: bool,
) -> Result<()> {
    let (hour, minute) = (facts.fill("{hour}"), facts.fill("{minute}"));
    let at = |u: f32| {
        if vertical {
            v2(wide / 2.0, u)
        } else {
            v2(u, wide / 2.0)
        }
    };
    let symbols = "\u{E701} \u{E767}";
    if vertical {
        pen.rect(
            wide * 0.3,
            pen.px(4.0),
            wide * 0.4,
            pen.px(1.0),
            spec.rule.into(),
        )?;
        pen.write(symbols, at(pen.px(28.0)), &spec.symbols, Align::Center)?;
        pen.write(&hour, at(long - pen.px(77.0)), &spec.hour, Align::Center)?;
        pen.write(
            &minute,
            at(long - pen.px(43.0)),
            &spec.minute,
            Align::Center,
        )?;
    } else {
        pen.rect(
            pen.px(4.0),
            wide * 0.3,
            pen.px(1.0),
            wide * 0.4,
            spec.rule.into(),
        )?;
        pen.write(symbols, at(pen.px(28.0)), &spec.symbols, Align::Center)?;
        let middle = long - pen.px(56.0);
        pen.write(&hour, at(middle - pen.px(2.0)), &spec.hour, Align::Right)?;
        pen.write(&minute, at(middle + pen.px(2.0)), &spec.minute, Align::Left)?;
    }
    Ok(())
}

/// Texto junto a un icono, a su medida. Empieza invisible.
struct Tag {
    canvas: Canvas,
    size: Vector2,
}

impl Tag {
    fn new(ui: &Ui, text: &str, spec: &Label, remove: bool) -> Result<Self> {
        let stripe = spec.stripe.map_or(0.0, |_| ui.px(5.0));
        let wide = ui.measure(text, &spec.style)? + 2.0 * spec.padding * ui.scale;
        let size = v2((stripe + wide).round(), ui.px(spec.height));
        let canvas = ui.canvas(size.x, size.y)?;
        let back = if remove { spec.remove } else { spec.background };
        ui.draw(&canvas, |pen| {
            let radius = (spec.radius * ui.scale).min(size.y / 2.0);
            pen.round(0.0, 0.0, size.x, size.y, radius, back.into())?;
            if let Some(color) = spec.stripe {
                pen.rect(0.0, 0.0, stripe, size.y, color.into())?;
            }
            let at = v2((stripe + size.x) / 2.0, size.y / 2.0);
            pen.write(text, at, &spec.style, Align::Center)?;
            Ok(())
        })?;
        canvas.visual.SetOpacity(0.0)?;
        Ok(Self { canvas, size })
    }

    /// La encoge o la estira desde su centro.
    fn grow(&self, k: f32) -> Result<()> {
        let visual = &self.canvas.visual;
        visual.SetCenterPoint(v3(self.size.x / 2.0, self.size.y / 2.0))?;
        visual.SetScale(Vector3 { x: k, y: k, z: 1.0 })
    }

    /// Centrada en `u` y desde `v` hacia dentro, sin salirse por los extremos.
    fn place(&self, axis: &Axis, u: f32, v: f32) -> Result<()> {
        let (along, across) = if axis.vertical() {
            (self.size.y, self.size.x)
        } else {
            (self.size.x, self.size.y)
        };
        let start = (u - along / 2.0).min(axis.along - along).max(0.0);
        self.canvas
            .visual
            .SetOffset(axis.at(start.round(), v, across))
    }
}
