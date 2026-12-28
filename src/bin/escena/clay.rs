//! Escena Clay: el escritorio como una página impresa. Nada flota, nada es
//! translúcido; un carril a la izquierda y tipografía en vez de widgets.

use windows::{
    UI::{
        Color,
        Composition::{
            AnimationIterationBehavior, Desktop::DesktopWindowTarget, SpriteVisual,
            VisualCollection,
        },
    },
    Win32::{
        Foundation::{HWND, RECT},
        System::SystemInformation::GetLocalTime,
        UI::Shell::ABE_LEFT,
    },
    core::{HSTRING, Interface, Result},
};
use windows_numerics::Vector2;

use crate::{
    Cover, Scene,
    apps::{self, App},
    hud::{Load, clock},
    shelf::{Rack, Shelf},
    ui::*,
};

const PAPER: Color = rgba(250, 249, 245, 255);
const CARD: Color = rgba(240, 238, 230, 255);
const RULE: Color = rgba(218, 215, 203, 255);
const INK: Color = rgba(20, 20, 19, 255);
const FADED: Color = rgba(112, 110, 100, 255);
const CLAY: Color = rgba(217, 119, 87, 255);
const OLIVE: Color = rgba(120, 140, 93, 255);
const SKY: Color = rgba(106, 155, 204, 255);
const SAND: Color = rgba(232, 214, 184, 255);

const RAIL: f32 = 84.0;
const ICON: f32 = 36.0;
const STEP: f32 = 62.0;
const LABEL_H: f32 = 40.0;
/// Ancho de la zona de etiquetas, y hasta dónde sigue al ratón una app arrastrada.
const LABELS_W: f32 = 480.0;
const LEASH: f32 = LABELS_W - 180.0;
const SEPARATOR: f32 = 18.0;
/// Lo que ocupan la marca de arriba y el reloj de abajo.
const HEAD: f32 = 110.0;
const FOOT: f32 = 160.0;

struct Look {
    printed: Canvas,
    color: Canvas,
    mark: SpriteVisual,
    label: Canvas,
    /// 0 en reposo, 1 con el ratón encima.
    glow: f32,
    /// Altura de la marca de tinta del borde.
    ink: f32,
    nudge: f32,
}

pub struct Clay {
    _targets: [DesktopWindowTarget; 3],
    rail: HWND,
    labels: HWND,
    layers: VisualCollection,
    label_layers: VisualCollection,
    rule: SpriteVisual,
    /// La app arrastrada, que sigue al ratón fuera del carril.
    floating: SpriteVisual,
    bin: Canvas,
    shelf: Shelf<Look>,
    foot: Canvas,
    text: Canvas,
    screen: RECT,
    scale: f32,
    shown: (String, String),
}

impl Clay {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let (page_target, text) = page(ui, screen)?;

        let height = (screen.bottom - screen.top) as f32;
        let width = ui.px(RAIL);
        let area = RECT {
            right: screen.left + width as i32,
            ..screen
        };
        let rail = create_window(Role::DockInput, area, true)?;
        let labels = create_window(
            Role::Ghost,
            RECT {
                left: area.right,
                right: area.right + ui.px(LABELS_W) as i32,
                ..screen
            },
            true,
        )?;
        let root = ui.c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let sheet = ui.solid(width, height, CARD)?;
        layers.InsertAtTop(&sheet)?;
        let edge = ui.solid(ui.px(1.0), height, RULE)?;
        edge.SetOffset(v3(width - ui.px(1.0), 0.0))?;
        layers.InsertAtTop(&edge)?;
        let rule = ui.solid(width * 0.4, ui.px(1.0), RULE)?;
        layers.InsertAtTop(&rule)?;

        // Marca propia: una S de imprenta y un punto de arcilla.
        let head = ui.canvas(width, ui.px(HEAD))?;
        ui.draw(&head, |pen| {
            let at = v2(width / 2.0 - ui.px(4.0), ui.px(52.0));
            let w = pen.serif("S", at, 46.0, 600, INK, Align::Center)?;
            let dot = blob(
                at.x + w / 2.0 + ui.px(7.0),
                at.y + ui.px(11.0),
                ui.px(4.5),
                &[1.0; 6],
            );
            pen.curve(&dot, true, 0.0, CLAY)
        })?;
        layers.InsertAtTop(&head.visual)?;
        let foot = ui.canvas(width, ui.px(FOOT))?;
        foot.visual.SetOffset(v3(0.0, height - ui.px(FOOT)))?;
        layers.InsertAtTop(&foot.visual)?;

        let label_root = ui.c.CreateContainerVisual()?;
        let label_layers = label_root.Children()?;
        let bin = tag(ui, "Quitar", CLAY)?;
        label_layers.InsertAtTop(&bin.visual)?;
        let floating = ui.c.CreateSpriteVisual()?;
        floating.SetOpacity(0.0)?;
        label_layers.InsertAtTop(&floating)?;

        let targets = [
            page_target,
            ui.attach(rail, &root)?,
            ui.attach(labels, &label_root)?,
        ];
        ui.animate_in(&root.cast()?, v3(-width, 0.0), v3(0.0, 0.0), 100)?;
        reserve(rail, ABE_LEFT, area);
        show_window(rail, true);
        show_window(labels, true);
        let mut clay = Self {
            _targets: targets,
            rail,
            labels,
            layers,
            label_layers,
            rule,
            floating,
            bin,
            shelf: Shelf::new(STEP, SEPARATOR, Vec::new()),
            foot,
            text,
            screen,
            scale: ui.scale,
            shown: Default::default(),
        };
        clay.sync(ui)?;
        clay.shelf.settle();
        clay.layout()?;
        Ok(clay)
    }

    /// Centro de la balda en la pantalla, entre la marca y el reloj, y cuánto encoge
    /// si no cabe.
    fn frame(&self) -> (f32, f32) {
        let height = (self.screen.bottom - self.screen.top) as f32 / self.scale;
        let room = height - HEAD - FOOT;
        let zoom = (room / self.shelf.rest().1.max(1.0)).min(1.0);
        ((HEAD + room / 2.0) * self.scale, zoom)
    }

    fn layout(&self) -> Result<()> {
        let s = self.scale;
        let (middle, zoom) = self.frame();
        let (centers, _) = self.shelf.rest();
        let held = self.shelf.held();
        let icon = ICON * zoom.max(0.6) * s;
        for (i, (item, center)) in self.shelf.items.iter().zip(&centers).enumerate() {
            let look = &item.view;
            let y = middle + center * zoom * s;
            let x = (RAIL * s - icon) / 2.0
                + (look.glow * 4.0 + look.nudge * 8.0 + item.away.min(LEASH)) * s;
            let at = v3(x, y - icon / 2.0);
            for v in [&look.printed.visual, &look.color.visual] {
                v.SetSize(v2(icon, icon))?;
                v.SetOffset(at)?;
            }
            let lifted = held.is_some_and(|h| h.0 == i);
            look.color
                .visual
                .SetOpacity(if lifted { 1.0 } else { look.glow })?;
            look.mark.SetSize(v2(5.0 * s, look.ink * zoom * s))?;
            look.mark
                .SetOffset(v3(0.0, y - look.ink * zoom * s / 2.0))?;
            look.label.visual.SetOpacity(look.glow)?;
            look.label.visual.SetOffset(v3(
                (10.0 - 22.0 * (1.0 - look.glow)) * s,
                (y - LABEL_H / 2.0 * s).round(),
            ))?;
            if lifted {
                // La misma imagen en la ventana de al lado: el carril la recorta.
                self.floating.SetBrush(&look.color.visual.Brush()?)?;
                self.floating.SetSize(v2(icon, icon))?;
                self.floating.SetOffset(v3(at.x - RAIL * s, at.y))?;
                self.bin
                    .visual
                    .SetOffset(v3(at.x - RAIL * s + icon + 12.0 * s, y - LABEL_H / 2.0 * s))?;
            }
        }
        let leaving = held.is_some_and(|h| h.1);
        self.floating.SetOpacity(match held {
            Some((_, true)) => 0.55,
            Some(_) => 1.0,
            None => 0.0,
        })?;
        self.bin
            .visual
            .SetOpacity(if leaving { 1.0 } else { 0.0 })?;
        let first = self.shelf.first_running();
        let line = self.shelf.items.get(first).filter(|_| first > 0);
        if let Some(item) = line {
            let y = centers[first] - item.shift - (STEP + SEPARATOR) / 2.0;
            self.rule.SetOffset(v3(
                (RAIL * 0.3 * s).round(),
                (middle + y * zoom * s).round(),
            ))?;
        }
        self.rule.SetOpacity(if line.is_some() { 1.0 } else { 0.0 })
    }
}

impl Look {
    fn new(
        ui: &Ui,
        layers: &VisualCollection,
        labels: &VisualCollection,
        app: &App,
    ) -> Result<Self> {
        let side = ui.px(ICON);
        let printed = ui.canvas(side, side)?;
        let color = ui.canvas(side, side)?;
        if let Some(icon) = &app.icon {
            let ink = icon.printed([38, 36, 32], [250, 249, 245]);
            ui.draw(&printed, |pen| pen.image(&ink, side))?;
            ui.draw(&color, |pen| pen.image(icon, side))?;
        }
        let mark = ui.solid(ui.px(5.0), 0.0, CLAY)?;
        let label = tag(ui, &app.name, INK)?;
        for v in [&printed.visual, &color.visual, &mark] {
            layers.InsertAtTop(v)?;
        }
        labels.InsertAtBottom(&label.visual)?;
        Ok(Self {
            printed,
            color,
            mark,
            label,
            glow: 0.0,
            ink: 0.0,
            nudge: 0.0,
        })
    }

    fn remove(self, layers: &VisualCollection, labels: &VisualCollection) {
        // Si ya no está en el árbol, no hay nada que quitar.
        for v in [&self.printed.visual, &self.color.visual, &self.mark] {
            let _ = layers.Remove(v);
        }
        let _ = labels.Remove(&self.label.visual);
    }
}

/// Etiqueta de imprenta, a la medida del texto. Empieza invisible.
fn tag(ui: &Ui, text: &str, back: Color) -> Result<Canvas> {
    let w = (ui.measure(text, 19.0, 500, Face::Serif)? + ui.px(34.0)).round();
    let h = ui.px(LABEL_H);
    let canvas = ui.canvas(w, h)?;
    ui.draw(&canvas, |pen| {
        pen.rect(0.0, 0.0, w, h, back)?;
        pen.rect(0.0, 0.0, ui.px(5.0), h, CLAY)?;
        pen.serif(
            text,
            v2(ui.px(19.0), h / 2.0),
            19.0,
            500,
            PAPER,
            Align::Left,
        )?;
        Ok(())
    })?;
    canvas.visual.SetOpacity(0.0)?;
    Ok(canvas)
}

impl Scene for Clay {
    fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        let (middle, zoom) = self.frame();
        let s = self.scale;
        let (left, top) = (self.screen.left as f32, self.screen.top as f32);
        self.shelf
            .point(at.map(|(x, y)| ((y - top - middle) / (zoom * s), (x - left) / s - RAIL / 2.0)));
        Ok(())
    }

    fn click(&mut self) {
        if let Some((i, _)) = self.shelf.click() {
            self.shelf.items[i].view.nudge = 1.0;
        }
    }

    /// La marca abre Inicio; al pie, los símbolos abren red y volumen, y el reloj,
    /// las notificaciones.
    fn tap(&mut self, _: f32, y: f32) -> bool {
        let from_top = (y - self.screen.top as f32) / self.scale;
        let from_bottom = (self.screen.bottom as f32 - y) / self.scale;
        if from_top < HEAD {
            apps::press_with_win(None);
        } else if from_bottom < FOOT - 50.0 {
            apps::press_with_win(Some(b'N'));
        } else if from_bottom < FOOT {
            apps::press_with_win(Some(b'A'));
        } else {
            return false;
        }
        true
    }

    fn rack(&mut self) -> &mut dyn Rack {
        &mut self.shelf
    }

    fn sync(&mut self, ui: &Ui) -> Result<bool> {
        let (layers, labels) = (&self.layers, &self.label_layers);
        self.shelf.sync(
            |app| Look::new(ui, layers, labels, app),
            |look| look.remove(layers, labels),
        )
    }

    fn second(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        // SAFETY: sin parámetros.
        let now = unsafe { GetLocalTime() };
        let c = clock();
        if self.shown.0 != c.time {
            let (w, h) = (ui.px(RAIL), ui.px(FOOT));
            ui.draw(&self.foot, |pen| {
                pen.rect(w * 0.3, ui.px(4.0), w * 0.4, ui.px(1.0), RULE)?;
                let at = v2(w / 2.0, ui.px(28.0));
                pen.write(
                    "\u{E701} \u{E767}",
                    at,
                    16.0,
                    400,
                    FADED,
                    Align::Center,
                    Face::Icons,
                )?;
                let (hour, minute) = c.time.split_once(':').unwrap_or_default();
                let mid = w / 2.0;
                pen.serif(
                    hour,
                    v2(mid, h - ui.px(77.0)),
                    32.0,
                    600,
                    INK,
                    Align::Center,
                )?;
                pen.serif(
                    minute,
                    v2(mid, h - ui.px(43.0)),
                    32.0,
                    400,
                    CLAY,
                    Align::Center,
                )?;
                Ok(())
            })?;
            self.shown.0 = c.time.clone();
        }

        // Frases en lugar de medidores. Cada cinco segundos: se lee, no se vigila.
        let mood = match (load.cpu * 100.0) as u32 {
            0..25 => "El equipo está tranquilo",
            25..65 => "El equipo está trabajando",
            _ => "El equipo va a toda máquina",
        };
        let facts = format!(
            "{mood}: {:.0} % de CPU y {:.0} % de memoria.",
            load.cpu * 100.0,
            load.ram * 100.0
        );
        let first = self.shown.1.is_empty();
        if !first && !now.wSecond.is_multiple_of(5) {
            return Ok(());
        }
        let hello = match now.wHour {
            6..14 => "Buenos días.",
            14..21 => "Buenas tardes.",
            _ => "Buenas noches.",
        };
        let day = (now.wHour as f32 * 60.0 + now.wMinute as f32) / 1440.0;
        let date = format!("Es {}.", c.date);
        let key = format!("{hello}{date}{facts}{day:.3}");
        if key != self.shown.1 {
            ui.draw(&self.text, |pen| {
                pen.serif(hello, v2(0.0, ui.px(92.0)), 128.0, 400, INK, Align::Left)?;
                let at = v2(ui.px(6.0), ui.px(196.0));
                pen.write(&date, at, 38.0, 400, FADED, Align::Left, Face::SerifItalic)?;
                // El día como una línea que se va llenando.
                let (x, y, w) = (ui.px(8.0), ui.px(262.0), ui.px(620.0));
                pen.rect(x, y, w, ui.px(2.0), RULE)?;
                pen.rect(x, y - ui.px(1.0), w * day, ui.px(4.0), CLAY)?;
                pen.serif(&facts, v2(x, ui.px(302.0)), 21.0, 400, INK, Align::Left)?;
                Ok(())
            })?;
            self.shown.1 = key;
        }
        Ok(())
    }

    fn front(&mut self, _: &Ui, _: &Load) -> Result<()> {
        Ok(())
    }

    fn tick(&mut self, dt: f32) -> Result<bool> {
        // Más seco que el cristal: llega y se para, sin rebote.
        let follow = 1.0 - (-dt * 26.0).exp();
        let mut moving = self.shelf.tick(follow);
        if let Some(item) = self.shelf.just_lifted() {
            // Por encima de sus vecinas mientras se arrastra.
            self.layers.Remove(&item.view.color.visual)?;
            self.layers.InsertAtTop(&item.view.color.visual)?;
        }
        let hovered = self.shelf.hovered();
        let dragging = self.shelf.dragging();
        for (i, item) in self.shelf.items.iter_mut().enumerate() {
            let over = hovered == Some(i) && !dragging;
            let ink = match (item.front, over, item.open()) {
                _ if dragging && hovered == Some(i) => 0.0,
                (true, _, _) => 34.0,
                (_, true, _) => 20.0,
                (_, _, true) => 7.0,
                _ => 0.0,
            };
            let look = &mut item.view;
            for (value, target, small) in [
                (&mut look.glow, over as u8 as f32, 0.005),
                (&mut look.ink, ink, 0.1),
                (&mut look.nudge, 0.0, 0.01),
            ] {
                *value += (target - *value) * follow;
                if (target - *value).abs() > small {
                    moving = true;
                } else {
                    *value = target;
                }
            }
        }
        self.layout()?;
        Ok(moving)
    }

    fn cover(&mut self, cover: &Cover) {
        let visible = *cover != Cover::Fullscreen;
        show_window(self.rail, visible);
        show_window(self.labels, visible);
    }
}

/// La página: papel, texto a la izquierda y una composición de recortes a la derecha.
fn page(ui: &Ui, screen: RECT) -> Result<(DesktopWindowTarget, Canvas)> {
    let hwnd = create_window(Role::Plain, screen, false)?;
    let (w, h) = (
        (screen.right - screen.left) as f32,
        (screen.bottom - screen.top) as f32,
    );
    let root = ui.c.CreateContainerVisual()?;
    root.SetSize(v2(w, h))?;
    root.SetClip(&ui.c.CreateInsetClip()?)?;
    // Primero se conecta: una animación que arranca suelta no llega a su destino.
    let target = ui.attach(hwnd, &root)?;
    ui.fade_in(&root.cast()?, 0, 500)?;
    let layers = root.Children()?;
    layers.InsertAtTop(&ui.solid(w, h, PAPER)?)?;

    // Recortes: centro y radio en fracciones de la altura, silueta, color, giro y ritmo.
    type Cutout<'a> = (f32, f32, f32, &'a [f32], Color, f32, u64);
    let shapes: [Cutout; 4] = [
        (
            -0.47,
            0.44,
            0.33,
            &[1.0, 0.94, 1.04, 0.98, 0.9, 1.02, 1.06],
            SAND,
            9.0,
            26,
        ),
        (
            -0.27,
            0.63,
            0.23,
            &[1.05, 0.98, 0.86, 1.02, 1.1, 0.9],
            CLAY,
            -12.0,
            21,
        ),
        (
            -0.68,
            0.70,
            0.12,
            &[1.0, 0.96, 1.05, 0.95, 1.02],
            SKY,
            10.0,
            17,
        ),
        (
            -0.24,
            0.27,
            0.13,
            &[
                1.15, 0.55, 1.05, 0.6, 1.2, 0.5, 1.1, 0.58, 1.0, 0.55, 1.12, 0.6, 1.05, 0.52,
            ],
            OLIVE,
            24.0,
            24,
        ),
    ];
    for (i, (x, y, r, outline, color, swing, secs)) in shapes.into_iter().enumerate() {
        let side = (r * h * 2.5).round();
        let shape = ui.canvas(side, side)?;
        ui.draw(&shape, |pen| {
            pen.curve(
                &blob(side / 2.0, side / 2.0, r * h, outline),
                true,
                0.0,
                color,
            )
        })?;
        let v = &shape.visual;
        v.SetCenterPoint(v3(side / 2.0, side / 2.0))?;
        layers.InsertAtTop(v)?;
        let at = v3(w + x * h - side / 2.0, y * h - side / 2.0);
        ui.animate_in(
            &v.cast()?,
            v3(at.x + ui.px(160.0), at.y),
            at,
            200 + 110 * i as u64,
        )?;
        let sway = ui.c.CreateScalarKeyFrameAnimation()?;
        let ease =
            ui.c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?;
        for (at, angle) in [(0.0, 0.0), (0.5, swing), (1.0, 0.0)] {
            sway.InsertKeyFrameWithEasingFunction(at, angle, &ease)?;
        }
        sway.SetDuration(ms(secs * 1000))?;
        sway.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        v.StartAnimation(&HSTRING::from("RotationAngleInDegrees"), &sway)?;
    }

    // Un trazo a mano por encima de todo.
    let line = ui.canvas((h * 0.62).round(), (h * 0.40).round())?;
    let (lw, lh) = (h * 0.62, h * 0.40);
    ui.draw(&line, |pen| {
        let points = [
            (0.04, 0.72),
            (0.16, 0.38),
            (0.27, 0.60),
            (0.36, 0.86),
            (0.47, 0.52),
            (0.44, 0.22),
            (0.34, 0.40),
            (0.52, 0.72),
            (0.70, 0.58),
            (0.82, 0.24),
            (0.96, 0.36),
        ]
        .map(|(x, y)| v2(x * lw, y * lh));
        pen.curve(&points, false, ui.px(5.0), INK)
    })?;
    line.visual.SetOffset(v3(w - h * 0.72, h * 0.34))?;
    layers.InsertAtTop(&line.visual)?;
    ui.fade_in(&line.visual.cast()?, 800, 700)?;

    let text = ui.canvas(ui.px(1000.0), ui.px(340.0))?;
    let at = v3(ui.px(RAIL + 150.0), (h * 0.5 - ui.px(190.0)).round());
    layers.InsertAtTop(&text.visual)?;
    ui.animate_in(&text.visual.cast()?, v3(at.x, at.y + ui.px(40.0)), at, 300)?;

    to_back(hwnd)?;
    Ok((target, text))
}

/// Contorno irregular alrededor de un centro, como cortado con tijera.
fn blob(cx: f32, cy: f32, r: f32, outline: &[f32]) -> Vec<Vector2> {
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
