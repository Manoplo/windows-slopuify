//! El dock de cristal: magnificación, rebote al abrir y punto en las apps abiertas.

use windows::{
    UI::Composition::{Desktop::DesktopWindowTarget, ShapeVisual, SpriteVisual, VisualCollection},
    Win32::{
        Foundation::{HWND, RECT},
        UI::{Shell::ABE_BOTTOM, WindowsAndMessaging::*},
    },
    core::Result,
};

use crate::{apps::App, shelf::Shelf, ui::*};

const ICON: f32 = 52.0;
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
const HEIGHT: f32 = 78.0;
const GROW: f32 = 0.6;
const REACH: f32 = 74.0;
const SEPARATOR: f32 = 14.0;
const MARGIN: f32 = 14.0;
/// Espacio sobre el dock para iconos ampliados, etiquetas y arrastres.
const HEADROOM: f32 = 300.0;
const LABEL_H: f32 = 30.0;
/// Lo más lejos que se dibuja una app arrastrada: más allá la cortaría la ventana.
const LEASH: f32 = HEADROOM - ICON - LABEL_H - 24.0;

pub struct Look {
    icon: Canvas,
    label: Canvas,
    label_w: f32,
    dot: ShapeVisual,
    size: f32,
    glow: f32,
    bounce: f32,
}

pub struct Dock {
    _target: DesktopWindowTarget,
    hwnd: HWND,
    input: HWND,
    panel: Panel,
    layers: VisualCollection,
    line: SpriteVisual,
    /// «Quitar», mientras se arrastra una app hacia fuera.
    bin: (Canvas, f32),
    pub shelf: Shelf<Look>,
    /// Centro horizontal en la pantalla y línea inferior del dock.
    center: f32,
    window_w: f32,
    bottom: f32,
    inside: bool,
    scale: f32,
}

impl Dock {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let w = (screen.right - screen.left) as f32;
        let bottom = screen.bottom as f32 - ui.px(MARGIN);
        let rect = RECT {
            left: screen.left,
            top: (bottom - ui.px(HEADROOM + HEIGHT)) as i32,
            right: screen.right,
            bottom: screen.bottom,
        };
        let hwnd = create_window(Role::Ghost, rect, true)?;
        let input = create_window(Role::DockInput, rect, true)?;

        let root = ui.c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let panel = Panel::new(ui, 100.0, ui.px(HEIGHT), ui.px(26.0), rgba(12, 14, 40, 70))?;
        layers.InsertAtTop(&panel.root)?;
        let line = ui.solid(ui.px(1.5), ui.px(ICON * 0.7), rgba(255, 255, 255, 70))?;
        layers.InsertAtTop(&line)?;
        let bin = label(ui, "Quitar", rgba(200, 40, 70, 235))?;
        layers.InsertAtTop(&bin.0.visual)?;

        let start = App::start();
        let look = Look::new(ui, &layers, &start)?;
        let shelf = Shelf::new(ICON + GAP, SEPARATOR, vec![(start, look)]);

        let target = ui.attach(hwnd, &root)?;
        ui.animate_in(
            &windows::core::Interface::cast(&root)?,
            v3(0.0, ui.px(190.0)),
            v3(0.0, 0.0),
            350,
        )?;
        let area = RECT {
            top: screen.bottom - ui.px(HEIGHT + 2.0 * MARGIN) as i32,
            ..screen
        };
        reserve(hwnd, ABE_BOTTOM, area);
        let mut dock = Self {
            _target: target,
            hwnd,
            input,
            panel,
            layers,
            line,
            bin,
            shelf,
            center: (screen.left + screen.right) as f32 / 2.0,
            window_w: w,
            bottom,
            inside: false,
            scale: ui.scale,
        };
        dock.sync(ui)?;
        dock.shelf.settle();
        dock.layout()?;
        dock.place_input()?;
        dock.show(true);
        Ok(dock)
    }

    /// Con muchas apps, todo encoge para que el dock quepa.
    fn zoom(&self) -> f32 {
        let wanted = (self.shelf.rest().1 + 2.0 * PAD) * self.scale;
        ((self.window_w - 120.0 * self.scale) / wanted).min(1.0)
    }

    pub fn sync(&mut self, ui: &Ui) -> Result<bool> {
        let layers = &self.layers;
        let changed = self
            .shelf
            .sync(|app| Look::new(ui, layers, app), |look| look.remove(layers))?;
        if changed {
            self.place_input()?;
        }
        Ok(changed)
    }

    pub fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        // La anchura crece alrededor del cursor: se deshace esa expansión para que el
        // icono señalado sea siempre el que está debajo.
        let ratio = self.shelf.arrange(|i| i.view.size + GAP).1 / self.shelf.rest().1;
        let s = self.scale * self.zoom();
        let middle = self.bottom - (HEIGHT / 2.0) * s;
        self.shelf.point(at.map(|(x, y)| {
            let x = (x - self.center) / s / ratio;
            (x, (middle - y) / s)
        }));
        if self.inside != at.is_some() {
            self.inside = at.is_some();
            self.place_input()?;
        }
        Ok(())
    }

    pub fn click(&mut self) {
        if let Some((i, true)) = self.shelf.click() {
            self.shelf.items[i].view.bounce = 1.0;
        }
    }

    /// Un fotograma. Devuelve si todavía hay algo moviéndose.
    pub fn tick(&mut self, dt: f32) -> Result<bool> {
        let follow = 1.0 - (-dt * 20.0).exp();
        let mut moving = self.shelf.tick(follow);
        if let Some(item) = self.shelf.just_lifted() {
            // Por encima de sus vecinas mientras se arrastra.
            self.layers.Remove(&item.view.icon.visual)?;
            self.layers.InsertAtTop(&item.view.icon.visual)?;
        }
        let hovered = self.shelf.hovered();
        let dragging = self.shelf.dragging();
        let (centers, _) = self.shelf.rest();
        let cursor = self.shelf.cursor_along().filter(|_| !dragging);
        for (i, item) in self.shelf.items.iter_mut().enumerate() {
            let near = cursor.map_or(0.0, |x| (-((x - centers[i]) / REACH).powi(2)).exp());
            let look = &mut item.view;
            let glow = hovered == Some(i) && !dragging;
            for (value, target, small) in [
                (&mut look.size, ICON * (1.0 + GROW * near), 0.05),
                (&mut look.glow, glow as u8 as f32, 0.01),
            ] {
                *value += (target - *value) * follow;
                if (target - *value).abs() > small {
                    moving = true
                } else {
                    *value = target
                }
            }
            if look.bounce > 0.0 {
                look.bounce = (look.bounce - dt / 1.6).max(0.0);
                moving = true;
            }
        }
        self.layout()?;
        Ok(moving)
    }

    fn layout(&mut self) -> Result<()> {
        let s = self.scale * self.zoom();
        let (centers, length) = self.shelf.arrange(|i| i.view.size + GAP);
        let width = (length - GAP + 2.0 * PAD) * s;
        let middle = self.window_w / 2.0;
        let base = (HEADROOM + HEIGHT) * self.scale;
        self.panel.resize(width, HEIGHT * s)?;
        self.panel
            .root
            .SetOffset(v3(middle - width / 2.0, base - HEIGHT * s))?;
        let floor = base - 14.0 * s;
        let held = self.shelf.held();
        for (i, (item, x)) in self.shelf.items.iter().zip(&centers).enumerate() {
            let look = &item.view;
            let size = look.size * s;
            let x = middle + x * s;
            let hop =
                (look.bounce * std::f32::consts::PI * 3.0).sin().abs() * look.bounce * 26.0 * s;
            let top = floor - size - hop - item.away.min(LEASH) * s;
            let leaving = held == Some((i, true));
            look.icon.visual.SetSize(v2(size, size))?;
            look.icon.visual.SetOffset(v3(x - size / 2.0, top))?;
            look.icon
                .visual
                .SetOpacity(if leaving { 0.55 } else { 1.0 })?;
            look.dot
                .SetOpacity(if item.open() && held.is_none_or(|h| h.0 != i) {
                    1.0
                } else {
                    0.0
                })?;
            look.dot
                .SetOffset(v3((x - 2.5 * self.scale).round(), floor + 5.0 * s))?;
            look.label.visual.SetOpacity(look.glow)?;
            look.label.visual.SetOffset(v3(
                (x - look.label_w / 2.0).round(),
                floor - size - (LABEL_H + 6.0 + 4.0 * look.glow) * self.scale,
            ))?;
            if leaving {
                self.bin.0.visual.SetOffset(v3(
                    (x - self.bin.1 / 2.0).round(),
                    top - (LABEL_H + 8.0) * self.scale,
                ))?;
            }
        }
        let leaving = held.is_some_and(|h| h.1);
        self.bin
            .0
            .visual
            .SetOpacity(if leaving { 1.0 } else { 0.0 })?;

        let first = self.shelf.first_running();
        let line = self.shelf.items.get(first).filter(|_| first > 0);
        if let Some(item) = line {
            let edge = centers[first] - item.shift - (item.view.size + GAP + SEPARATOR) / 2.0;
            self.line
                .SetOffset(v3((middle + edge * s).round(), floor - ICON * 0.85 * s))?;
        }
        self.line.SetOpacity(if line.is_some() { 1.0 } else { 0.0 })
    }

    /// La zona que recibe el ratón: justa en reposo, más alta con iconos ampliados.
    fn place_input(&self) -> Result<()> {
        let s = self.scale * self.zoom();
        let (extra_w, extra_h) = if self.inside {
            (90.0, 30.0)
        } else {
            (0.0, 0.0)
        };
        let w = (self.shelf.rest().1 - GAP + 2.0 * PAD + extra_w) * s;
        let h = (HEIGHT + extra_h) * s;
        // SAFETY: ventana de este hilo.
        unsafe {
            SetWindowPos(
                self.input,
                Some(HWND_TOPMOST),
                (self.center - w / 2.0) as i32,
                (self.bottom - h) as i32,
                w as i32,
                h as i32,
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
    fn new(ui: &Ui, layers: &VisualCollection, app: &App) -> Result<Self> {
        let big = ui.px(ICON * (1.0 + GROW));
        let icon = ui.canvas(big, big)?;
        ui.draw(&icon, |pen| match &app.icon {
            Some(pixels) => pen.image(pixels, big),
            // Inicio: cuatro ventanitas sobre una placa clara.
            None => {
                pen.round(0.0, 0.0, big, big, big * 0.24, rgba(255, 255, 255, 60))?;
                let (side, gap) = (big * 0.22, big * 0.07);
                let first = (big - 2.0 * side - gap) / 2.0;
                for (i, color) in [
                    rgba(126, 231, 255, 255),
                    rgba(255, 158, 214, 255),
                    rgba(196, 170, 255, 255),
                    rgba(255, 255, 255, 255),
                ]
                .into_iter()
                .enumerate()
                {
                    let x = first + (i % 2) as f32 * (side + gap);
                    let y = first + (i / 2) as f32 * (side + gap);
                    pen.round(x, y, side, side, side * 0.3, color)?;
                }
                Ok(())
            }
        })?;
        let (label, label_w) = label(ui, &app.name, rgba(14, 16, 40, 215))?;

        let dot = ui.c.CreateShapeVisual()?;
        let d = ui.px(5.0);
        dot.SetSize(v2(d, d))?;
        let circle = ui.c.CreateEllipseGeometry()?;
        circle.SetCenter(v2(d / 2.0, d / 2.0))?;
        circle.SetRadius(v2(d / 2.0, d / 2.0))?;
        let fill = ui.c.CreateSpriteShapeWithGeometry(&circle)?;
        fill.SetFillBrush(&ui.c.CreateColorBrushWithColor(rgba(255, 255, 255, 230))?)?;
        dot.Shapes()?.Append(&fill)?;
        dot.SetOpacity(0.0)?;

        layers.InsertAtTop(&icon.visual)?;
        layers.InsertAtTop(&dot)?;
        layers.InsertAtTop(&label.visual)?;
        Ok(Self {
            icon,
            label,
            label_w,
            dot,
            // Aparece creciendo.
            size: ICON * 0.3,
            glow: 0.0,
            bounce: 0.0,
        })
    }

    fn remove(self, layers: &VisualCollection) {
        // Si ya no está en el árbol, no hay nada que quitar.
        let _ = layers.Remove(&self.icon.visual);
        let _ = layers.Remove(&self.dot);
        let _ = layers.Remove(&self.label.visual);
    }
}

/// Píldora con texto, a la medida. Empieza invisible.
fn label(ui: &Ui, text: &str, back: windows::UI::Color) -> Result<(Canvas, f32)> {
    let white = rgba(255, 255, 255, 255);
    let w = (ui.measure(text, 13.0, 600, Face::Sans)? + ui.px(26.0)).round();
    let h = ui.px(LABEL_H);
    let canvas = ui.canvas(w, h)?;
    ui.draw(&canvas, |pen| {
        pen.pill(w, h, back)?;
        pen.text(text, w / 2.0, h / 2.0, 13.0, 600, white, Align::Center)?;
        Ok(())
    })?;
    canvas.visual.SetOpacity(0.0)?;
    Ok((canvas, w))
}
