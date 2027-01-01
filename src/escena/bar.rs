//! Barra de textos a lo ancho de la pantalla.

use slopuify::theme::{Align, Bar as Spec, BarEdge, BarItem, Opens, Side, Theme, text};
use windows::{
    UI::Composition::Desktop::DesktopWindowTarget,
    Win32::Foundation::{HWND, RECT},
    core::{Interface, Result},
};

use super::{
    apps,
    facts::{Facts, View},
    ui::*,
};

pub struct Bar {
    _target: DesktopWindowTarget,
    hwnd: HWND,
    input: HWND,
    spec: Spec,
    canvas: Canvas,
    size: (f32, f32),
    /// Dónde está el cuerpo de la barra en la pantalla.
    body: RECT,
    shown: Vec<String>,
    /// De dónde a dónde va cada texto que se puede pulsar.
    zones: Vec<(f32, f32, Opens)>,
}

impl Bar {
    /// `area` es la pantalla sin lo que ocupe un dock lateral de borde a borde.
    pub fn new(ui: &Ui, area: RECT, theme: &Theme, spec: &Spec) -> Result<Self> {
        let material = theme.material(&spec.surface);
        let (gap, side) = (ui.px(spec.margin), ui.px(spec.side_margin));
        let h = ui.px(spec.height);
        let w = (area.right - area.left) as f32 - 2.0 * side;
        let reserved = (gap + h) as i32;
        let shadow = ui.px(material.margin() + 3.0) as i32;
        let (window, strip, y) = match spec.edge {
            BarEdge::Top => (
                RECT {
                    bottom: area.top + reserved + shadow,
                    ..area
                },
                RECT {
                    bottom: area.top + reserved,
                    ..area
                },
                gap,
            ),
            BarEdge::Bottom => (
                RECT {
                    top: area.bottom - reserved - shadow,
                    ..area
                },
                RECT {
                    top: area.bottom - reserved,
                    ..area
                },
                shadow as f32,
            ),
        };
        let edge = Side::from(spec.edge);
        let flush = (gap == 0.0 && side == 0.0).then_some(edge);

        let hwnd = create_window(Role::Ghost, window, true)?;
        let root = ui.c.CreateContainerVisual()?;
        let panel = Panel::new(ui, w, h, &spec.surface, material, flush)?;
        let canvas = ui.canvas(w, h)?;
        panel.root.Children()?.InsertAtTop(&canvas.visual)?;
        panel.root.SetOffset(v3(side, y))?;
        root.Children()?.InsertAtTop(&panel.root)?;
        let target = ui.attach(hwnd, &root)?;
        ui.enter(&root.cast()?, v3(0.0, 0.0), spec.enter.as_ref())?;
        reserve(hwnd, edge, strip);
        show_window(hwnd, true);
        // La sombra deja pasar los clics; el cuerpo de la barra, no.
        let top = window.top + y as i32;
        let body = RECT {
            left: area.left + side as i32,
            top,
            right: area.right - side as i32,
            bottom: top + h as i32,
        };
        let input = create_window(Role::Tap, body, true)?;
        show_window(input, true);
        Ok(Self {
            _target: target,
            hwnd,
            input,
            spec: spec.clone(),
            canvas,
            size: (w, h),
            body,
            shown: Vec::new(),
            zones: Vec::new(),
        })
    }

    /// Quita de una zona de la pantalla lo que ocupa la barra.
    pub fn keep_clear(&self, free: &mut RECT) {
        match self.spec.edge {
            BarEdge::Top => free.top = free.top.max(self.body.bottom),
            BarEdge::Bottom => free.bottom = free.bottom.min(self.body.top),
        }
    }

    pub fn show(&self, visible: bool) {
        show_window(self.hwnd, visible);
        show_window(self.input, visible);
    }

    /// Devuelve si el clic cayó en la barra, aunque no abriera nada.
    pub fn tap(&self, x: f32, y: f32) -> bool {
        let b = self.body;
        let inside = (b.left as f32..b.right as f32).contains(&x)
            && (b.top as f32..b.bottom as f32).contains(&y);
        if inside {
            let x = x - b.left as f32;
            if let Some(zone) = self.zones.iter().find(|z| (z.0..z.1).contains(&x)) {
                apps::press_with_win(match zone.2 {
                    Opens::Start => None,
                    Opens::Controls => Some(b'A'),
                    Opens::Notifications => Some(b'N'),
                });
            }
        }
        inside
    }

    pub fn update(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        let spec = &self.spec;
        let texts = words(spec, facts);
        // Solo se repinta si cambia algo de lo que se ve.
        if texts == self.shown {
            return Ok(());
        }
        let mut zones = Vec::new();
        ui.draw(&self.canvas, |pen| {
            zones = paint(pen, spec, &texts, self.size)?;
            Ok(())
        })?;
        self.zones = zones;
        self.shown = texts;
        Ok(())
    }
}

fn groups(spec: &Spec) -> [&Vec<BarItem>; 3] {
    [&spec.left, &spec.center, &spec.right]
}

/// Los textos de la barra ahora mismo.
pub fn words(spec: &Spec, facts: &Facts) -> Vec<String> {
    let items = groups(spec).into_iter().flatten();
    items
        .map(|i| {
            // Without music, a text about it leaves no trace, not even its symbols.
            if facts.song().is_none() && text::mentions_music(&i.text) {
                return String::new();
            }
            let view = View {
                zone: i.zone.as_deref(),
                months: 0,
            };
            facts.fill_in(&i.text, view)
        })
        .collect()
}

/// Escribe la barra y devuelve de dónde a dónde va cada texto que se puede pulsar.
pub fn paint(
    pen: &Pen,
    spec: &Spec,
    texts: &[String],
    (w, h): (f32, f32),
) -> Result<Vec<(f32, f32, Opens)>> {
    let pad = pen.px(spec.padding);
    let mut zones = Vec::new();
    let mut words = texts.iter();
    for (n, group) in groups(spec).into_iter().enumerate() {
        // Lo que está vacío (sin app activa, por ejemplo) no deja hueco.
        let items: Vec<(&BarItem, &String, f32)> = group
            .iter()
            .zip(words.by_ref())
            .filter(|(_, text)| !text.is_empty())
            .map(|(i, text)| Ok((i, text, pen.measure(text, &i.style)?)))
            .collect::<Result<_>>()?;
        let gaps: f32 = items.iter().skip(1).map(|i| pen.px(i.0.gap)).sum();
        let total = items.iter().map(|i| i.2).sum::<f32>() + gaps;
        let mut x = match n {
            0 => pad,
            1 => (w - total) / 2.0,
            _ => w - pad - total,
        };
        for (i, (item, text, width)) in items.into_iter().enumerate() {
            if i > 0 {
                x += pen.px(item.gap);
            }
            pen.write(text, v2(x, h / 2.0), &item.style, Align::Left)?;
            if let Some(opens) = item.opens {
                // Un poco de margen: la letra es pequeña para acertar.
                let slack = pen.px(12.0);
                zones.push((x - slack, x + width + slack, opens));
            }
            x += width;
        }
    }
    Ok(zones)
}
