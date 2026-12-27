//! Valores de glassmorphislop. Es el archivo que hay que tocar para afinar el aspecto.
//!
//! Las medidas están en píxeles lógicos, como los `px` de CSS: al dibujar se
//! multiplican por la escala del monitor.

use windows::UI::Color;

pub const WIDTH: f32 = 560.0;
pub const HEIGHT: f32 = 76.0;
pub const RADIUS: f32 = 28.0;
/// Distancia entre la píldora y el borde inferior de la zona útil de la pantalla.
pub const BOTTOM_GAP: f32 = 14.0;

/// Espacio transparente alrededor de la píldora para que quepa la sombra.
pub const MARGIN: f32 = 32.0;
pub const SHADOW_BLUR: f32 = 14.0;
pub const SHADOW_OFFSET_Y: f32 = 3.0;
pub const SHADOW: Color = rgba(0, 0, 0, 90);

// Si la sombra no cabe en el margen, se corta con un borde recto. Mejor que falle
// al compilar a que se vea mal.
const _: () = assert!(
    SHADOW_BLUR + SHADOW_OFFSET_Y <= MARGIN,
    "la sombra no cabe: baja SHADOW_BLUR o SHADOW_OFFSET_Y, o sube MARGIN"
);

/// Velo de color sobre el fondo desenfocado: más claro arriba que abajo.
pub const TINT_TOP: Color = rgba(255, 255, 255, 64);
pub const TINT_BOTTOM: Color = rgba(255, 255, 255, 20);

/// Borde: brillo arriba que se apaga hacia abajo, como luz cenital.
pub const EDGE_WIDTH: f32 = 1.0;
pub const EDGE_TOP: Color = rgba(255, 255, 255, 190);
pub const EDGE_BOTTOM: Color = rgba(255, 255, 255, 40);

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}
