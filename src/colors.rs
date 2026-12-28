//! Traduce la parte `windows` de un tema a valores concretos del Registro.

use crate::{
    system::RegValue,
    theme::{Mode, Rgb, WindowsColors},
};

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DWM: &str = r"Software\Microsoft\Windows\DWM";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
const DESKTOP: &str = r"Control Panel\Desktop";

/// Clave, nombre y valor.
pub type Setting = (&'static str, &'static str, RegValue);

pub fn registry_settings(colors: &WindowsColors) -> Vec<Setting> {
    let light = RegValue::dword((colors.mode == Mode::Light) as u32);
    let palette = accent_palette(colors.accent);
    // Tono 3: el acento. Tono 4: el siguiente más oscuro, que usa el menú Inicio.
    let (accent, start) = (palette[3], palette[4]);
    let mut bytes = Vec::with_capacity(32);
    for c in palette {
        bytes.extend([c.r, c.g, c.b, 0]);
    }

    vec![
        // Si no, Windows recalcula el acento a partir del fondo y pisa el del tema.
        (DESKTOP, "AutoColorization", RegValue::dword(0)),
        (PERSONALIZE, "AppsUseLightTheme", light.clone()),
        (PERSONALIZE, "SystemUsesLightTheme", light),
        (
            PERSONALIZE,
            "EnableTransparency",
            RegValue::dword(colors.transparency as u32),
        ),
        (ACCENT, "AccentPalette", RegValue::binary(bytes)),
        (ACCENT, "AccentColorMenu", RegValue::dword(abgr(accent))),
        (ACCENT, "StartColorMenu", RegValue::dword(abgr(start))),
        (DWM, "AccentColor", RegValue::dword(abgr(accent))),
        (DWM, "ColorizationColor", RegValue::dword(argb(accent))),
        (DWM, "ColorizationAfterglow", RegValue::dword(argb(accent))),
    ]
}

/// Windows no guarda un acento sino ocho tonos: tres más claros, el elegido, tres
/// más oscuros y uno para avisos.
pub fn accent_palette(accent: Rgb) -> [Rgb; 8] {
    const WHITE: Rgb = Rgb::new(255, 255, 255);
    const BLACK: Rgb = Rgb::new(0, 0, 0);
    [
        accent.mix(WHITE, 0.6),
        accent.mix(WHITE, 0.4),
        accent.mix(WHITE, 0.2),
        accent,
        accent.mix(BLACK, 0.15),
        accent.mix(BLACK, 0.4),
        accent.mix(BLACK, 0.6),
        accent,
    ]
}

/// Cada clave usa un orden de bytes distinto; es así en Windows.
fn abgr(c: Rgb) -> u32 {
    u32::from_be_bytes([0xFF, c.b, c.g, c.r])
}

fn argb(c: Rgb) -> u32 {
    u32::from_be_bytes([0xC4, c.r, c.g, c.b])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valores leídos de un Windows 11 con el azul de serie.
    #[test]
    fn byte_order_matches_windows() {
        let blue = Rgb::new(0x00, 0x78, 0xD4);
        assert_eq!(abgr(blue), 0xffd4_7800);
        assert_eq!(argb(blue), 0xc400_78d4);
        assert_eq!(accent_palette(blue)[3], blue);
    }
}
