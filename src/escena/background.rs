//! El fondo vivo. Lo mueve el compositor: nuestro proceso no trabaja.

use std::path::Path;

use slopuify::{
    desktop,
    theme::{Background as Spec, Cutout, Glow, Layer, Polygon, Rgba, Stroke},
};
use windows::{
    UI::Composition::{Desktop::DesktopWindowTarget, *},
    Win32::Foundation::{HWND, RECT},
    core::{HSTRING, Interface, Result},
};
use windows_numerics::Vector2;

use super::ui::*;

/// Lo que se anima sin fin en cada capa.
const DRIFT: &str = "Offset";
const SWAY: &str = "RotationAngleInDegrees";

pub struct Background {
    _target: DesktopWindowTarget,
    pub hwnd: HWND,
    screen: RECT,
    /// Si los iconos del escritorio deben verse encima, y si ya se ven.
    icons: bool,
    behind: bool,
    moving: Vec<(SpriteVisual, &'static str)>,
    paused: bool,
}

impl Background {
    pub fn new(
        ui: &Ui,
        screen: RECT,
        spec: &Spec,
        picture: Option<&Path>,
        icons: bool,
    ) -> Result<Self> {
        let hwnd = create_window(Role::Plain, screen, false)?;
        let size = v2(
            (screen.right - screen.left) as f32,
            (screen.bottom - screen.top) as f32,
        );
        let root = ui.c.CreateContainerVisual()?;
        root.SetSize(size)?;
        root.SetClip(&ui.c.CreateInsetClip()?)?;
        // Primero se conecta: una animación que arranca suelta no llega a su destino.
        let target = ui.attach(hwnd, &root)?;
        ui.fade_in(&root.cast()?, 0, spec.fade.max(1) as u64)?;
        let layers = root.Children()?;
        if let Some(color) = spec.color {
            layers.InsertAtTop(&ui.solid(size.x, size.y, opaque(color))?)?;
        } else if let Some(file) = picture {
            // Our own copy, not Windows' wallpaper behind: this one also hides the icons.
            let image = photo(file, size)?;
            let canvas = ui.canvas(size.x, size.y)?;
            ui.draw(&canvas, |pen| pen.photo(&image, v2(0.0, 0.0), size))?;
            layers.InsertAtTop(&canvas.visual)?;
        }

        let mut moving = Vec::new();
        for layer in &spec.layers {
            match layer {
                Layer::Glow(g) => {
                    let v = glow(ui, size, g, &layers)?;
                    moving.push((v, DRIFT));
                }
                Layer::Cutout(c) => {
                    let v = cutout(ui, size, c, &layers)?;
                    moving.push((v, SWAY));
                }
                Layer::Polygon(p) => {
                    let v = polygon(ui, size, p, &layers)?;
                    moving.push((v, SWAY));
                }
                Layer::Stroke(s) => stroke(ui, size, s, &layers)?,
            }
        }
        let mut background = Self {
            _target: target,
            hwnd,
            screen,
            icons,
            behind: false,
            moving,
            paused: false,
        };
        background.place(icons)?;
        Ok(background)
    }

    /// Detrás de los iconos del escritorio o tapándolos.
    pub fn place(&mut self, icons: bool) -> Result<()> {
        self.icons = icons;
        if icons && !offscreen() {
            self.behind = desktop::put_behind_icons(self.hwnd, self.screen).is_ok();
        } else if self.behind {
            self.behind = false;
            desktop::take_out(self.hwnd, self.screen)?;
        }
        // Suelto, tiene que quedar por detrás de las tarjetas.
        if self.behind {
            Ok(())
        } else {
            to_back(self.hwnd)
        }
    }

    /// El Explorador puede no estar listo al poner el tema, o recolocar lo suyo después.
    pub fn watch(&mut self) {
        if self.icons && !offscreen() && !desktop::is_behind_icons(self.hwnd) {
            self.behind = desktop::put_behind_icons(self.hwnd, self.screen).is_ok();
        }
    }

    pub fn pause(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        for (visual, property) in &self.moving {
            // Una capa quieta no tiene animación que parar.
            if let Ok(c) = visual.TryGetAnimationController(&HSTRING::from(*property)) {
                let _ = if paused { c.Pause() } else { c.Resume() };
            }
        }
    }
}

fn glow(ui: &Ui, screen: Vector2, g: &Glow, layers: &VisualCollection) -> Result<SpriteVisual> {
    let side = g.size * screen.y;
    let brush = ui.c.CreateRadialGradientBrush()?;
    for (at, alpha) in [(0.0, 1.0), (0.35, 0.72), (0.7, 0.2), (1.0, 0.0)] {
        let stop = Rgba {
            a: (g.color.a as f32 * alpha) as u8,
            ..g.color
        };
        brush.ColorStops()?.Append(
            &ui.c
                .CreateColorGradientStopWithOffsetAndColor(at, stop.into())?,
        )?;
    }
    let v = ui.c.CreateSpriteVisual()?;
    v.SetSize(v2(side, side))?;
    v.SetBrush(&brush)?;
    layers.InsertAtTop(&v)?;

    let at = |[x, y]: [f32; 2]| v3(x * screen.x - side / 2.0, y * screen.y - side / 2.0);
    v.SetOffset(at(g.path[0]))?;
    if g.path.len() > 1 {
        let drift = ui.c.CreateVector3KeyFrameAnimation()?;
        let ease = ui.sway()?;
        for (i, point) in g.path.iter().chain([&g.path[0]]).enumerate() {
            let moment = i as f32 / g.path.len() as f32;
            drift.InsertKeyFrameWithEasingFunction(moment, at(*point), &ease)?;
        }
        drift.SetDuration(ms(g.seconds as u64 * 1000))?;
        drift.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        v.StartAnimation(&HSTRING::from(DRIFT), &drift)?;
    }
    Ok(v)
}

fn cutout(ui: &Ui, screen: Vector2, c: &Cutout, layers: &VisualCollection) -> Result<SpriteVisual> {
    let r = c.radius * screen.y;
    // La curva puede salirse un poco de los puntos por los que pasa.
    let widest = c.outline.iter().fold(1.0f32, |a, b| a.max(*b));
    let side = (r * widest * 2.2).ceil();
    let shape = ui.canvas(side, side)?;
    ui.draw(&shape, |pen| {
        let points = blob(side / 2.0, side / 2.0, r, &c.outline);
        pen.curve(&points, true, 0.0, c.color.into())
    })?;
    let v = shape.visual;
    v.SetCenterPoint(v3(side / 2.0, side / 2.0))?;
    layers.InsertAtTop(&v)?;
    let at = v3(c.x * screen.x - side / 2.0, c.y * screen.y - side / 2.0);
    ui.enter(&v.cast()?, at, c.enter.as_ref())?;

    swing(ui, &v, c.swing, c.seconds)?;
    Ok(v)
}

fn polygon(
    ui: &Ui,
    screen: Vector2,
    p: &Polygon,
    layers: &VisualCollection,
) -> Result<SpriteVisual> {
    let points = figure(p, screen.y);
    // The texture is just the figure's box, plus a pixel for the smoothed edge.
    let bounds = |pick: fn(&Vector2) -> f32| {
        let (low, high) = points
            .iter()
            .map(pick)
            .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        (low.floor() - 1.0, (high - low).ceil() + 3.0)
    };
    let ((left, w), (top, h)) = (bounds(|p| p.x), bounds(|p| p.y));
    let shape = ui.canvas(w, h)?;
    ui.draw(&shape, |pen| {
        let local: Vec<_> = points.iter().map(|p| v2(p.x - left, p.y - top)).collect();
        let outline = pen.polygon(&local, &vec![p.round * screen.y; local.len()])?;
        pen.fill(&outline, &pen.ink(p.color.into())?);
        Ok(())
    })?;
    let v = shape.visual;
    // It swings around its reference point, which may be outside the figure.
    v.SetCenterPoint(v3(-left, -top))?;
    layers.InsertAtTop(&v)?;
    let at = v3(p.x * screen.x + left, p.y * screen.y + top);
    ui.enter(&v.cast()?, at, p.enter.as_ref())?;
    swing(ui, &v, p.swing, p.seconds)?;
    Ok(v)
}

/// Rocks a layer back and forth forever. With 0 degrees it stays still.
fn swing(ui: &Ui, v: &SpriteVisual, degrees: f32, seconds: u32) -> Result<()> {
    if degrees == 0.0 {
        return Ok(());
    }
    let sway = ui.c.CreateScalarKeyFrameAnimation()?;
    let ease = ui.sway()?;
    for (at, angle) in [(0.0, 0.0), (0.5, degrees), (1.0, 0.0)] {
        sway.InsertKeyFrameWithEasingFunction(at, angle, &ease)?;
    }
    sway.SetDuration(ms(seconds as u64 * 1000))?;
    sway.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    v.StartAnimation(&HSTRING::from(SWAY), &sway)
}

fn stroke(ui: &Ui, screen: Vector2, s: &Stroke, layers: &VisualCollection) -> Result<()> {
    let points: Vec<_> = s
        .points
        .iter()
        .map(|[x, y]| v2(x * screen.x, y * screen.y))
        .collect();
    // La textura, justa: el trazo, su grosor y lo que la curva se sale de los puntos.
    let bounds = |pick: fn(&Vector2) -> f32| {
        let (low, high) = points
            .iter()
            .map(pick)
            .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let pad = (high - low) * 0.15 + s.width * ui.scale;
        ((low - pad).floor(), (high - low + 2.0 * pad).ceil())
    };
    let ((left, w), (top, h)) = (bounds(|p| p.x), bounds(|p| p.y));
    let line = ui.canvas(w, h)?;
    ui.draw(&line, |pen| {
        let local: Vec<_> = points.iter().map(|p| v2(p.x - left, p.y - top)).collect();
        pen.curve(&local, false, ui.px(s.width).max(1.0), s.color.into())
    })?;
    layers.InsertAtTop(&line.visual)?;
    ui.enter(&line.visual.cast()?, v3(left, top), s.enter.as_ref())
}
