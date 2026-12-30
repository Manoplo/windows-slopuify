//! Tarjetas: textos y medidores sobre el escritorio, detrás de las ventanas.

use slopuify::theme::{Anchor, Card as Spec, Element, Theme};
use windows::{
    UI::Composition::Desktop::DesktopWindowTarget,
    Win32::Foundation::RECT,
    core::{Interface, Result},
};

use windows_numerics::Vector2;

use super::{facts::Facts, ui::*};

pub struct Card {
    _target: DesktopWindowTarget,
    theme: Theme,
    spec: Spec,
    canvas: Canvas,
    shown: String,
}

impl Card {
    pub fn new(ui: &Ui, screen: RECT, theme: &Theme, spec: &Spec) -> Result<Self> {
        let (w, h) = (ui.px(spec.width), ui.px(spec.height));
        let (x, y) = corner(ui.scale, screen, spec);
        let material = spec.surface.as_ref().map(|s| (s, theme.material(s)));
        // Hueco para la sombra.
        let m = material.map_or(0.0, |(_, m)| ui.px(m.margin() + 3.0));
        let role = if spec.movable {
            Role::Widget
        } else {
            Role::Ghost
        };
        let hwnd = create_window(
            role,
            RECT {
                left: (x - m) as i32,
                top: (y - m) as i32,
                right: (x + w + m) as i32,
                bottom: (y + h + m) as i32,
            },
            false,
        )?;
        let root = ui.c.CreateContainerVisual()?;
        let body = ui.c.CreateContainerVisual()?;
        let canvas = ui.canvas(w, h)?;
        if let Some((surface, material)) = material {
            let panel = Panel::new(ui, w, h, surface, material, None)?;
            body.Children()?.InsertAtTop(&panel.root)?;
        }
        body.Children()?.InsertAtTop(&canvas.visual)?;
        root.Children()?.InsertAtTop(&body)?;
        let target = ui.attach(hwnd, &root)?;
        ui.enter(&body.cast()?, v3(m, m), spec.enter.as_ref())?;
        to_back(hwnd)?;
        Ok(Self {
            _target: target,
            theme: theme.clone(),
            spec: spec.clone(),
            canvas,
            shown: String::new(),
        })
    }

    pub fn update(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        let due = facts.second.is_multiple_of(self.spec.every as u16);
        if !self.shown.is_empty() && !due {
            return Ok(());
        }
        // Lo que se vería ahora mismo, para no repintar si es lo de antes.
        let key: String = self
            .spec
            .content
            .iter()
            .map(|e| match e {
                Element::Text(t) => facts.fill(&t.text) + "\n",
                Element::Ring(r) => format!("{:.2}\n", facts.gauge(r.value)),
                Element::Line(l) => format!("{:.3}\n", facts.gauge(l.value)),
                Element::Panel(_) => "\n".into(),
            })
            .collect();
        if key == self.shown {
            return Ok(());
        }
        ui.draw(&self.canvas, |pen| {
            paint(pen, &self.theme, &self.spec, facts)
        })?;
        self.shown = key;
        Ok(())
    }
}

/// El contenido de la tarjeta, desde su esquina.
pub fn paint(pen: &Pen, theme: &Theme, spec: &Spec, facts: &Facts) -> Result<()> {
    for element in &spec.content {
        match element {
            Element::Text(t) => {
                let at = v2(t.x * pen.scale, t.y * pen.scale);
                pen.write(&facts.fill(&t.text), at, &t.style, t.align)?;
            }
            Element::Ring(r) => pen.ring(
                v2(r.x * pen.scale, r.y * pen.scale),
                pen.px(r.radius),
                pen.px(r.thickness).max(1.0),
                facts.gauge(r.value),
                [r.color.into(), r.track.into()],
            )?,
            Element::Line(l) => {
                let (x, y, w) = (pen.px(l.x), pen.px(l.y), pen.px(l.width));
                let part = facts.gauge(l.value).clamp(0.0, 1.0);
                for (w, thick, color) in [
                    (w, l.track_thickness.unwrap_or(l.thickness), l.track),
                    (w * part, l.thickness, l.color),
                ] {
                    let thick = pen.px(thick).max(1.0);
                    // Con los extremos redondos, por poco que marque sigue siendo un punto.
                    let (w, r) = if l.round {
                        (w.max(thick), thick / 2.0)
                    } else {
                        (w, 0.0)
                    };
                    pen.round(x, y - thick / 2.0, w, thick, r, color.into())?;
                }
            }
            Element::Panel(p) => {
                let (at, size) = (v2(p.x, p.y), v2(p.width, p.height));
                let px = |v: Vector2| v2(pen.px(v.x), pen.px(v.y));
                let material = theme.material(&p.surface);
                pen.surface(px(at), px(size), &p.surface, material, None)?;
            }
        }
    }
    Ok(())
}

/// Esquina superior izquierda de la tarjeta en la pantalla.
pub fn corner(scale: f32, screen: RECT, spec: &Spec) -> (f32, f32) {
    use Anchor::*;
    let px = |v: f32| (v * scale).round();
    let (w, h) = (px(spec.width), px(spec.height));
    // -1 al principio, 0 en el centro, 1 al final.
    let (across, down) = match spec.anchor {
        TopLeft => (-1, -1),
        Top => (0, -1),
        TopRight => (1, -1),
        Left => (-1, 0),
        Center => (0, 0),
        Right => (1, 0),
        BottomLeft => (-1, 1),
        Bottom => (0, 1),
        BottomRight => (1, 1),
    };
    let place = |start: i32, end: i32, side: i32, offset: f32, size: f32| {
        let (start, end, offset) = (start as f32, end as f32, px(offset));
        match side {
            -1 => start + offset,
            0 => ((start + end - size) / 2.0).round() + offset,
            _ => end - offset - size,
        }
    };
    (
        place(screen.left, screen.right, across, spec.x, w),
        place(screen.top, screen.bottom, down, spec.y, h),
    )
}
