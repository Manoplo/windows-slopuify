//! La forma de las hojas: la ventana del logo, con su corte en diagonal.

use windows_numerics::Vector2;

use crate::escena::ui::v2;

/// Medidas en píxeles lógicos.
pub const HEADER: f32 = 96.0;
pub const MARGIN: f32 = 28.0;
const GAP: f32 = 14.0;
/// Lo que baja el corte de lado a lado de una hoja.
const SLANT: f32 = 24.0;
/// Las esquinas de fuera, las de arriba y abajo de la cruz, y las de la propia cruz.
const OUTER: f32 = 22.0;
const MIDDLE: f32 = 10.0;
const CROSS: f32 = 4.0;
/// Menos que esto no deja ver el escritorio: se desplaza la lista.
const ROW_MIN: f32 = 220.0;

/// Una hoja: su caja y, dentro de ella, su contorno.
#[derive(Clone, Debug)]
pub struct Pane {
    pub at: Vector2,
    pub size: Vector2,
    /// Desde arriba a la izquierda, como las agujas del reloj.
    pub corners: [Vector2; 4],
    pub radii: [f32; 4],
}

impl Pane {
    /// Altura del borde de abajo en ese punto.
    pub fn floor(&self, x: f32) -> f32 {
        let [_, _, right, left] = self.corners;
        left.y + (right.y - left.y) * x / self.size.x
    }

    fn ceiling(&self, x: f32) -> f32 {
        let [left, right, _, _] = self.corners;
        left.y + (right.y - left.y) * x / self.size.x
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let (x, y) = (x - self.at.x, y - self.at.y);
        (0.0..self.size.x).contains(&x) && (self.ceiling(x)..self.floor(x)).contains(&y)
    }

    /// The corner and side of the button that deletes the theme, up on the right.
    pub fn bin(&self, scale: f32) -> (Vector2, f32) {
        let (side, gap) = ((36.0 * scale).round(), (14.0 * scale).round());
        let at = v2(self.size.x - gap - side, self.clear_top() + gap);
        (at, side)
    }

    /// Where the two answers go when it asks whether to delete the theme.
    pub fn answers(&self, scale: f32) -> [(Vector2, Vector2); 2] {
        let px = |v: f32| (v * scale).round();
        let (size, gap) = (v2(px(124.0), px(38.0)), px(10.0));
        let left = (self.size.x / 2.0 - size.x - gap / 2.0).round();
        let y = (self.clear_top() + self.clear_bottom()) / 2.0 + px(30.0);
        [left, left + size.x + gap].map(|x| (v2(x, y.round()), size))
    }

    /// El borde de arriba más bajo: a partir de ahí no hay corte.
    pub fn clear_top(&self) -> f32 {
        self.corners[0].y.max(self.corners[1].y)
    }

    /// El borde de abajo más alto.
    pub fn clear_bottom(&self) -> f32 {
        self.corners[2].y.min(self.corners[3].y)
    }
}

/// Coloca `count` hojas de dos en dos, y devuelve lo que ocupan de alto. Todo va en
/// píxeles reales; `width` y `height` son los de la zona visible.
pub fn arrange(count: usize, width: f32, height: f32, scale: f32) -> (Vec<Pane>, f32) {
    let rows = count.div_ceil(2);
    let gap = (GAP * scale).round();
    let slant = SLANT * scale;
    // Con dos filas llenan la ventana, como en el logo; las demás salen al desplazar.
    let shown = rows.clamp(1, 2) as f32;
    let tall = ((height - gap * (shown - 1.0)) / shown).max(ROW_MIN * scale);
    let wide = (width - gap) / 2.0;
    let total = rows as f32 * (tall + gap) - gap;

    // El centro del hueco que hay encima de cada fila. El primero y el último van rectos.
    let line = |row: usize, x: f32| {
        if row == 0 {
            -gap / 2.0
        } else if row == rows {
            total + gap / 2.0
        } else {
            row as f32 * (tall + gap) - gap / 2.0 + (x / width - 0.5) * 2.0 * slant
        }
    };
    let panes = (0..count)
        .map(|i| {
            let (row, right) = (i / 2, i % 2 == 1);
            let x = if right { wide + gap } else { 0.0 };
            let (top, bottom) = (
                [x, x + wide].map(|x| line(row, x) + gap / 2.0),
                [x, x + wide].map(|x| line(row + 1, x) - gap / 2.0),
            );
            let start = top[0].min(top[1]).floor();
            let end = bottom[0].max(bottom[1]).ceil();
            let inner = |edge: bool| if edge { MIDDLE } else { CROSS };
            let (up, down) = (inner(row == 0), inner(row + 1 == rows));
            let radii = if right {
                [up, OUTER, OUTER, down]
            } else {
                [OUTER, up, down, OUTER]
            };
            Pane {
                at: v2(x, start),
                size: v2(wide, end - start),
                corners: [
                    v2(0.0, top[0] - start),
                    v2(wide, top[1] - start),
                    v2(wide, bottom[1] - start),
                    v2(0.0, bottom[0] - start),
                ],
                radii: radii.map(|r| r * scale),
            }
        })
        .collect();
    (panes, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_is_one_line_and_nothing_overlaps() {
        let (panes, total) = arrange(4, 1000.0, 600.0, 1.0);
        assert_eq!(total, 600.0);
        let bottom = |i: usize, x: f32| panes[i].at.y + panes[i].floor(x);
        let top = |i: usize, x: f32| panes[i].at.y + panes[i].ceiling(x);
        for (above, below) in [(0, 2), (1, 3)] {
            for x in [0.0, panes[above].size.x] {
                assert!((top(below, x) - bottom(above, x) - GAP).abs() < 0.01);
            }
        }
        // Baja de izquierda a derecha, y sigue en la hoja de al lado.
        assert!(bottom(0, 0.0) < bottom(0, panes[0].size.x));
        assert!(bottom(0, panes[0].size.x) < bottom(1, 0.0));
    }

    #[test]
    fn every_point_belongs_to_one_pane_at_most() {
        let (panes, total) = arrange(5, 900.0, 500.0, 1.0);
        assert!(total > 500.0, "la tercera fila se ve al desplazar");
        for x in (0..900).step_by(7) {
            for y in (0..total as i32).step_by(5) {
                let hits = panes.iter().filter(|p| p.contains(x as f32, y as f32));
                assert!(hits.count() <= 1);
            }
        }
    }
}
