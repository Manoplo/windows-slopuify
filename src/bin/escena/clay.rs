//! Escena Clay: el escritorio como una página impresa. Nada flota, nada es
//! translúcido; un carril a la izquierda y tipografía en vez de widgets.

use windows::{
    UI::{
        Color,
        Composition::{AnimationIterationBehavior, Desktop::DesktopWindowTarget, SpriteVisual},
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

struct Item {
    app: App,
    printed: Canvas,
    color: Canvas,
    mark: SpriteVisual,
    label: Canvas,
    /// 0 en reposo, 1 con el ratón encima.
    glow: f32,
    /// Altura de la marca de tinta del borde.
    ink: f32,
    nudge: f32,
    open: bool,
    front: bool,
}

pub struct Clay {
    _targets: [DesktopWindowTarget; 3],
    rail: HWND,
    labels: HWND,
    items: Vec<Item>,
    foot: Canvas,
    text: Canvas,
    first_y: f32,
    screen: RECT,
    cursor: Option<f32>,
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
                right: area.right + ui.px(340.0) as i32,
                ..screen
            },
            true,
        )?;
        let root = ui.c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let sheet = ui.solid(width, height, CARD)?;
        layers.InsertAtTop(&sheet)?;
        let rule = ui.solid(ui.px(1.0), height, RULE)?;
        rule.SetOffset(v3(width - ui.px(1.0), 0.0))?;
        layers.InsertAtTop(&rule)?;

        // Marca propia: una S de imprenta y un punto de arcilla.
        let head = ui.canvas(width, ui.px(110.0))?;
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
        let foot = ui.canvas(width, ui.px(120.0))?;
        foot.visual.SetOffset(v3(0.0, height - ui.px(120.0)))?;
        layers.InsertAtTop(&foot.visual)?;

        let label_root = ui.c.CreateContainerVisual()?;
        let apps = apps::installed(ui.px(ICON * 2.0) as i32);
        let first_y = (height - (apps.len() as f32 - 1.0) * ui.px(STEP)) / 2.0;
        let mut items = Vec::new();
        for app in apps {
            let side = ui.px(ICON);
            let printed = ui.canvas(side, side)?;
            let ink = app.icon.printed([38, 36, 32], [250, 249, 245]);
            ui.draw(&printed, |pen| pen.image(&ink, side))?;
            let color = ui.canvas(side, side)?;
            ui.draw(&color, |pen| pen.image(&app.icon, side))?;
            let mark = ui.solid(ui.px(5.0), 0.0, CLAY)?;

            let mut text_w = 0.0;
            let probe = ui.canvas(ui.px(320.0), ui.px(LABEL_H))?;
            ui.draw(&probe, |pen| {
                text_w = pen.serif(&app.name, v2(0.0, 10.0), 19.0, 500, INK, Align::Left)?;
                Ok(())
            })?;
            let (w, h) = ((text_w + ui.px(34.0)).round(), ui.px(LABEL_H));
            let label = ui.canvas(w, h)?;
            ui.draw(&label, |pen| {
                pen.rect(0.0, 0.0, w, h, INK)?;
                pen.rect(0.0, 0.0, ui.px(5.0), h, CLAY)?;
                let at = v2(ui.px(19.0), h / 2.0);
                pen.serif(&app.name, at, 19.0, 500, PAPER, Align::Left)?;
                Ok(())
            })?;
            label.visual.SetOpacity(0.0)?;

            for v in [&printed.visual, &color.visual, &mark] {
                layers.InsertAtTop(v)?;
            }
            label_root.Children()?.InsertAtTop(&label.visual)?;
            items.push(Item {
                app,
                printed,
                color,
                mark,
                label,
                glow: 0.0,
                ink: 0.0,
                nudge: 0.0,
                open: false,
                front: false,
            });
        }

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
            items,
            foot,
            text,
            first_y,
            screen,
            cursor: None,
            scale: ui.scale,
            shown: Default::default(),
        };
        clay.refresh();
        clay.layout()?;
        Ok(clay)
    }

    fn hovered(&self) -> Option<usize> {
        let step = STEP * self.scale;
        let y = self.cursor? - self.screen.top as f32 - self.first_y + step / 2.0;
        let i = (y / step).floor();
        (i >= 0.0 && (i as usize) < self.items.len()).then_some(i as usize)
    }

    /// Devuelve si ha cambiado algo que haya que animar.
    fn refresh(&mut self) -> bool {
        let open = apps::open_windows();
        let front = apps::front();
        let mut changed = false;
        for item in &mut self.items {
            let window = item.app.window(&open);
            let now = (window.is_some(), item.app.owns(&open, front));
            changed |= now != (item.open, item.front);
            (item.open, item.front) = now;
        }
        changed
    }

    fn layout(&self) -> Result<()> {
        let s = self.scale;
        for (i, item) in self.items.iter().enumerate() {
            let y = self.first_y + i as f32 * STEP * s;
            let x = (RAIL - ICON) / 2.0 * s + (item.glow * 4.0 + item.nudge * 8.0) * s;
            let at = v3(x, y - ICON / 2.0 * s);
            item.printed.visual.SetOffset(at)?;
            item.color.visual.SetOffset(at)?;
            item.color.visual.SetOpacity(item.glow)?;
            item.mark.SetSize(v2(5.0 * s, item.ink * s))?;
            item.mark.SetOffset(v3(0.0, y - item.ink * s / 2.0))?;
            item.label.visual.SetOpacity(item.glow)?;
            item.label.visual.SetOffset(v3(
                (10.0 - 22.0 * (1.0 - item.glow)) * s,
                (y - LABEL_H / 2.0 * s).round(),
            ))?;
        }
        Ok(())
    }
}

impl Scene for Clay {
    fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        self.cursor = at.map(|p| p.1);
        Ok(())
    }

    fn click(&mut self) {
        if let Some(i) = self.hovered() {
            self.items[i].app.activate();
            self.items[i].nudge = 1.0;
        }
    }

    fn second(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        // SAFETY: sin parámetros.
        let now = unsafe { GetLocalTime() };
        let c = clock();
        if self.shown.0 != c.time {
            let (w, h) = (ui.px(RAIL), ui.px(120.0));
            ui.draw(&self.foot, |pen| {
                pen.rect(w * 0.3, ui.px(8.0), w * 0.4, ui.px(1.0), RULE)?;
                let (hour, minute) = c.time.split_once(':').unwrap_or_default();
                let mid = w / 2.0;
                pen.serif(hour, v2(mid, h * 0.36), 32.0, 600, INK, Align::Center)?;
                pen.serif(minute, v2(mid, h * 0.64), 32.0, 400, CLAY, Align::Center)?;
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

    fn wants_tick(&mut self) -> bool {
        self.refresh()
    }

    fn tick(&mut self, dt: f32) -> Result<bool> {
        let hovered = self.hovered();
        // Más seco que el cristal: llega y se para, sin rebote.
        let follow = 1.0 - (-dt * 26.0).exp();
        let mut moving = false;
        for (i, item) in self.items.iter_mut().enumerate() {
            let over = hovered == Some(i);
            let ink = match (item.front, over, item.open) {
                (true, _, _) => 34.0,
                (_, true, _) => 20.0,
                (_, _, true) => 7.0,
                _ => 0.0,
            };
            let glow = if over { 1.0 } else { 0.0 };
            for (value, target, small) in [
                (&mut item.glow, glow, 0.005),
                (&mut item.ink, ink, 0.1),
                (&mut item.nudge, 0.0, 0.01),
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
    let at = v3(ui.px(RAIL + 110.0), (h * 0.5 - ui.px(190.0)).round());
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
