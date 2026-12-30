//! Lo que se ve mientras algo tarda: el logo en trazos, que se dibuja y se desdibuja, y una
//! luz que da vueltas por el borde de una hoja.

use slopuify::theme::Rgb;
use windows::{
    UI::Color,
    Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1Geometry},
    core::Result,
};
use windows_numerics::Vector2;

use super::veil;
use crate::escena::ui::{Pen, opaque, v2};

/// En un navegador se anima solo. Direct2D no anima los SVG: aquí se rehace cada fotograma.
const SOURCE: &str = include_str!("../../assets/loading.svg");
const DRAWN: f32 = 1200.0;
/// Lo que tarda en dibujarse y desdibujarse. Los tiempos, como en el SVG.
const CYCLE: f32 = 1.8;
const FULL: (f32, f32) = (0.42, 0.62);
/// Un momento en el que está entero, para cuando no hay animaciones.
pub const STILL: f32 = CYCLE * 0.6;

/// Lo que tarda la luz en dar la vuelta, y qué parte del borde ocupa su cola.
const LAP: f32 = 1.6;
const TAIL: f32 = 0.42;
/// La cola son trazos superpuestos, cada vez más cortos: así se va encendiendo.
const LAYERS: usize = 24;

/// Cuánto se ha apartado una línea en ese momento, en largos: 1 sin empezar, 0 entera, -1
/// ya borrada.
fn shift(seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let t = (seconds / CYCLE).fract();
    if t < FULL.0 {
        1.0 - ease(t / FULL.0)
    } else if t < FULL.1 {
        0.0
    } else {
        -ease((t - FULL.1) / (1.0 - FULL.1))
    }
}

/// El trozo de `s` entre dos marcas.
fn between<'a>(s: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &s[s.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

/// El SVG tal como está `seconds` después de empezar.
fn frame(seconds: f32) -> String {
    let number = |s: &str, from, to| between(s, from, to).and_then(|v| v.parse::<f32>().ok());
    let line = number(SOURCE, "stroke-width=\"", "\"").unwrap_or(58.0);
    let mut svg = SOURCE
        .split("<style>")
        .next()
        .unwrap_or_default()
        .to_owned();
    for path in SOURCE.split("<path ").skip(1) {
        let (Some(long), Some(delay), Some(d)) = (
            number(path, "--long:", "px"),
            number(path, "animation-delay:", "s"),
            between(path, " d=\"", "\""),
        ) else {
            continue;
        };
        // Escondida, se aparta también lo que sobresale su punta redonda.
        let out = long + line;
        let offset = out * shift(seconds - delay);
        if offset.abs() < out {
            svg += &format!(
                r#"<path d="{d}" stroke-dasharray="{long} {}" stroke-dashoffset="{offset:.1}"/>"#,
                long + 2.0 * line
            );
        }
    }
    svg + "</svg>"
}

/// El logo de espera, a `side` píxeles.
pub fn logo(pen: &Pen, at: Vector2, side: f32, seconds: f32) -> Result<()> {
    pen.svg(&frame(seconds), DRAWN, at, side)
}

/// Un punto de luz que recorre el borde y deja una cola de colores.
pub fn light(
    pen: &Pen,
    shape: &ID2D1Geometry,
    size: Vector2,
    hues: &[Color; 3],
    seconds: f32,
) -> Result<()> {
    let around = pen.perimeter(shape)?;
    let head = (seconds / LAP).fract() * around;
    let color = pen.gradient(v2(0.0, 0.0), size, hues)?;
    let white = pen.ink(opaque(Rgb::new(0xFF, 0xFF, 0xFF)))?;
    let tail = |pen: &Pen, brush: &ID2D1Brush, thick: f32, alpha: f32, tail: f32| {
        // SAFETY: el pincel es de este hilo.
        unsafe { brush.SetOpacity(alpha) };
        (1..=LAYERS).try_for_each(|i| {
            let part = i as f32 / LAYERS as f32;
            let long = around * tail * part * part;
            pen.stretch(shape, brush, pen.px(thick), around, head - long, long)
        })
    };
    // El resplandor, el borde de color y, en la punta, blanco.
    pen.blurred(pen.px(6.0), v2(0.0, 0.0), |pen| {
        tail(pen, &color, 12.0, 0.13, TAIL * 0.8)
    })?;
    tail(pen, &color, 3.5, 0.2, TAIL)?;
    tail(pen, &white, 2.5, 0.12, TAIL * 0.4)?;
    let tip = pen.along(shape, head)?;
    let halo = [(0.0, veil(0x90)), (0.25, veil(0x38)), (1.0, veil(0x00))];
    pen.glow(tip, pen.px(20.0), &halo)
}

/// El borde encendido entero, sin moverse.
pub fn glow(pen: &Pen, shape: &ID2D1Geometry, size: Vector2, hues: &[Color; 3]) -> Result<()> {
    let color = pen.gradient(v2(0.0, 0.0), size, hues)?;
    pen.blurred(pen.px(6.0), v2(0.0, 0.0), |pen| {
        pen.outline(shape, &color, pen.px(12.0));
        Ok(())
    })?;
    pen.outline(shape, &color, pen.px(3.5));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_draws_itself_and_goes_away() {
        let paths = |t| frame(t).matches("<path").count();
        assert_eq!(paths(0.0), 0);
        assert_eq!(paths(STILL), 4);
        assert_eq!(frame(STILL).matches("dashoffset=\"0.0\"").count(), 4);
        // Entra por un lado y sale por el otro.
        assert!(shift(0.3) > 0.0 && shift(CYCLE - 0.3) < 0.0);
        assert!(shift(CYCLE - 0.001) < -0.99);
    }

    #[test]
    fn the_times_are_those_of_the_file() {
        assert!(SOURCE.contains(&format!("loading {CYCLE}s")));
        assert!(SOURCE.contains("42%, 62%"));
    }
}
