//! El tema: un JSON que describe el aspecto, nunca código.
//!
//! Estas `struct` son la única definición del formato. De ellas salen la lectura
//! del JSON, la validación y el esquema que usan los editores y las IA. Los
//! comentarios `///` de los campos acaban como descripciones en ese esquema.

use std::{
    borrow::Cow,
    fmt,
    path::{Path, PathBuf},
};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::colors::accent_palette;

pub const FORMAT_VERSION: u32 = 1;
const DEFAULT_THEME: &str = include_str!("../themes/glassmorphislop/theme.json");

// Límites. Los comparten el esquema y `check`, para que no puedan contradecirse.
const NAME_MAX: usize = 40;
const WIDTH: (f32, f32) = (120.0, 1600.0);
const HEIGHT: (f32, f32) = (40.0, 160.0);
const RADIUS: (f32, f32) = (0.0, 80.0);
const BOTTOM_GAP: (f32, f32) = (0.0, 200.0);
const SHADOW_BLUR: (f32, f32) = (0.0, 64.0);
const SHADOW_OFFSET_Y: (f32, f32) = (0.0, 32.0);
const EDGE_WIDTH: (f32, f32) = (0.0, 4.0);
/// Mínimo de WCAG AA para texto normal.
const MIN_CONTRAST: f32 = 4.5;

/// Tema de Slopuify. Todas las medidas son píxeles lógicos, como los `px` de CSS.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Theme {
    /// Ruta al esquema, para que el editor autocomplete. Slopuify la ignora.
    #[serde(rename = "$schema", default)]
    pub schema: Option<String>,
    /// Versión del formato. Por ahora siempre 1.
    #[schemars(range(min = FORMAT_VERSION, max = FORMAT_VERSION))]
    pub version: u32,
    /// Nombre visible del tema.
    #[schemars(length(min = 1, max = NAME_MAX))]
    pub name: String,
    pub dock: Dock,
    /// Imagen de fondo, dentro de la carpeta del tema. Opcional.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    pub wallpaper: Option<String>,
    /// Colores del propio Windows. Opcional: sin esta parte, no se tocan.
    #[serde(default)]
    pub windows: Option<WindowsColors>,
}

/// Aspecto general de Windows y de las ventanas de otras apps.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowsColors {
    pub mode: Mode,
    /// Efectos translúcidos de Windows. Sin ellos, el dock pierde el cristal.
    pub transparency: bool,
    /// Color de botones y selecciones. En modo claro lleva texto blanco encima, así
    /// que no puede ser muy claro; en modo oscuro lleva texto negro.
    pub accent: Rgb,
    pub title_bar: TitleBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Light,
    Dark,
}

/// Barra de título y borde de las ventanas. Las apps que dibujan su propia barra
/// (navegadores, editores) solo muestran el borde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TitleBar {
    pub background: Rgb,
    /// Debe leerse bien sobre `background`: contraste mínimo 4.5.
    pub text: Rgb,
    pub border: Rgb,
}

/// Píldora de cristal en la parte inferior. El fondo desenfocado lo pone Windows.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Dock {
    #[schemars(range(min = WIDTH.0, max = WIDTH.1))]
    pub width: f32,
    #[schemars(range(min = HEIGHT.0, max = HEIGHT.1))]
    pub height: f32,
    /// Radio de las esquinas. No puede superar la mitad de `height` ni de `width`.
    #[schemars(range(min = RADIUS.0, max = RADIUS.1))]
    pub radius: f32,
    /// Distancia al borde inferior de la pantalla.
    #[schemars(range(min = BOTTOM_GAP.0, max = BOTTOM_GAP.1))]
    pub bottom_gap: f32,
    pub shadow: Shadow,
    /// Velo de color sobre el fondo desenfocado. Con alfa alto deja de parecer cristal.
    pub tint: Gradient,
    pub edge: Edge,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shadow {
    /// Difuminado.
    #[schemars(range(min = SHADOW_BLUR.0, max = SHADOW_BLUR.1))]
    pub blur: f32,
    /// Desplazamiento hacia abajo.
    #[schemars(range(min = SHADOW_OFFSET_Y.0, max = SHADOW_OFFSET_Y.1))]
    pub offset_y: f32,
    pub color: Rgba,
}

/// Degradado vertical.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    pub top: Rgba,
    pub bottom: Rgba,
}

/// Línea del contorno. Más clara arriba que abajo parece luz cenital.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    #[schemars(range(min = EDGE_WIDTH.0, max = EDGE_WIDTH.1))]
    pub width: f32,
    pub top: Rgba,
    pub bottom: Rgba,
}

impl Dock {
    /// Hueco transparente alrededor del dock. Sale de la sombra para que siempre
    /// quepa entera: ningún tema puede cortarla.
    pub fn margin(&self) -> f32 {
        (self.shadow.blur + self.shadow.offset_y).ceil()
    }
}

/// Color con transparencia, escrito `#RRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl TryFrom<String> for Rgba {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let error = || format!("color no válido {text:?}: usa #RRGGBBAA, por ejemplo #FFFFFF40");
        let hex = text.strip_prefix('#').ok_or_else(error)?;
        // `from_str_radix` admite un signo inicial, así que se comprueban los dígitos.
        if hex.len() != 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error());
        }
        let [r, g, b, a] = u32::from_str_radix(hex, 16)
            .map_err(|_| error())?
            .to_be_bytes();
        Ok(Self { r, g, b, a })
    }
}

impl JsonSchema for Rgba {
    fn schema_name() -> Cow<'static, str> {
        "Rgba".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "description": "Color #RRGGBBAA. AA es la opacidad: 00 transparente, FF opaco.",
            "pattern": "^#[0-9A-Fa-f]{8}$"
        })
    }
}

/// Color opaco, escrito `#RRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Mezcla con otro color; 0 es este color y 1 es `other`.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
        Self::new(
            blend(self.r, other.r),
            blend(self.g, other.g),
            blend(self.b, other.b),
        )
    }

    /// Contraste WCAG, de 1 (iguales) a 21 (negro sobre blanco).
    pub fn contrast(self, other: Self) -> f32 {
        let luminance = |c: Self| {
            let [r, g, b] = [c.r, c.g, c.b].map(|v| {
                let v = v as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(self), luminance(other));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let error = || format!("color no válido {text:?}: usa #RRGGBB, por ejemplo #8B7CF6");
        let hex = text.strip_prefix('#').ok_or_else(error)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error());
        }
        let [_, r, g, b] = u32::from_str_radix(hex, 16)
            .map_err(|_| error())?
            .to_be_bytes();
        Ok(Self { r, g, b })
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> Self {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    }
}

impl JsonSchema for Rgb {
    fn schema_name() -> Cow<'static, str> {
        "Rgb".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "description": "Color opaco #RRGGBB.",
            "pattern": "^#[0-9A-Fa-f]{6}$"
        })
    }
}

/// Todo lo que está mal en un tema, no solo el primer fallo: así una persona o
/// una IA pueden corregirlo de una vez.
#[derive(Debug)]
pub struct ThemeError(pub Vec<String>);

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl std::error::Error for ThemeError {}

/// Tamaño máximo del fondo. Por encima, algo no encaja en un tema ligero.
const WALLPAPER_MAX_BYTES: u64 = 20 * 1024 * 1024;
const WALLPAPER_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "bmp"];

impl Theme {
    /// Ruta del fondo, dentro de la carpeta del tema. Nunca sale de ella.
    pub fn wallpaper_path(&self, theme_dir: &Path) -> Result<Option<PathBuf>, ThemeError> {
        let Some(name) = &self.wallpaper else {
            return Ok(None);
        };
        let fail = |why: String| ThemeError(vec![format!("wallpaper {name:?}: {why}")]);

        let relative = Path::new(name);
        if relative.is_absolute() || relative.has_root() || name.contains(':') {
            return Err(fail(
                "debe ser una ruta relativa dentro de la carpeta del tema".into(),
            ));
        }
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(fail("no puede usar '..' ni rutas especiales".into()));
        }
        let extension = relative
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !WALLPAPER_EXTENSIONS.contains(&extension.as_str()) {
            return Err(fail(format!(
                "formato no admitido; usa {}",
                WALLPAPER_EXTENSIONS.join(", ")
            )));
        }

        let path = theme_dir.join(relative);
        let meta = std::fs::metadata(&path)
            .map_err(|_| fail("no existe en la carpeta del tema".into()))?;
        if !meta.is_file() {
            return Err(fail("no es un archivo".into()));
        }
        if meta.len() > WALLPAPER_MAX_BYTES {
            return Err(fail(format!(
                "pesa más de {} MB",
                WALLPAPER_MAX_BYTES / 1024 / 1024
            )));
        }
        Ok(Some(path))
    }

    /// El tema que va dentro del ejecutable.
    pub fn builtin() -> Result<Self, ThemeError> {
        Self::parse(DEFAULT_THEME)
    }

    pub fn load(path: &Path) -> Result<Self, ThemeError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ThemeError(vec![format!("no se pudo leer {}: {e}", path.display())]))?;
        let theme = Self::parse(&text)?;
        // Un tema cuyo fondo falta no es válido, aunque el JSON esté bien.
        theme.wallpaper_path(path.parent().unwrap_or(Path::new(".")))?;
        Ok(theme)
    }

    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        // Algunos editores de Windows añaden una marca invisible (BOM) al principio.
        let text = text.trim_start_matches('\u{feff}');
        let theme: Self =
            serde_json::from_str(text).map_err(|e| ThemeError(vec![e.to_string()]))?;
        let errors = theme.check();
        if errors.is_empty() {
            Ok(theme)
        } else {
            Err(ThemeError(errors))
        }
    }

    /// Reglas que la forma del JSON no garantiza por sí sola.
    fn check(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if self.version != FORMAT_VERSION {
            errors.push(format!(
                "version: {} no está soportada; usa {FORMAT_VERSION}",
                self.version
            ));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > NAME_MAX {
            errors.push(format!("name: debe tener entre 1 y {NAME_MAX} caracteres"));
        }

        let d = &self.dock;
        for (field, value, (min, max)) in [
            ("dock.width", d.width, WIDTH),
            ("dock.height", d.height, HEIGHT),
            ("dock.radius", d.radius, RADIUS),
            ("dock.bottomGap", d.bottom_gap, BOTTOM_GAP),
            ("dock.shadow.blur", d.shadow.blur, SHADOW_BLUR),
            ("dock.shadow.offsetY", d.shadow.offset_y, SHADOW_OFFSET_Y),
            ("dock.edge.width", d.edge.width, EDGE_WIDTH),
        ] {
            if !(min..=max).contains(&value) {
                errors.push(format!("{field}: {value} debe estar entre {min} y {max}"));
            }
        }
        let limit = d.height.min(d.width) / 2.0;
        if d.radius > limit {
            errors.push(format!(
                "dock.radius: {} es más de la mitad del lado corto; máximo {limit}",
                d.radius
            ));
        }
        if let Some(w) = &self.windows {
            // Los tonos y el color de texto que Windows usa en sus botones.
            let palette = accent_palette(w.accent);
            let (button, label, name) = match w.mode {
                Mode::Light => (palette[4], Rgb::new(255, 255, 255), "blanco"),
                Mode::Dark => (palette[1], Rgb::new(0, 0, 0), "negro"),
            };
            for (field, contrast, hint) in [
                (
                    "windows.titleBar.text",
                    w.title_bar.text.contrast(w.title_bar.background),
                    "aléjalo de `background`".to_string(),
                ),
                (
                    "windows.accent",
                    button.contrast(label),
                    format!("en este modo los botones llevan texto {name}"),
                ),
            ] {
                if contrast < MIN_CONTRAST {
                    errors.push(format!(
                        "{field}: contraste {contrast:.1}, mínimo {MIN_CONTRAST}; {hint}"
                    ));
                }
            }
        }
        errors
    }
}

/// Esquema JSON del formato, listo para guardar.
pub fn schema_json() -> String {
    let schema = schemars::schema_for!(Theme);
    let mut text = serde_json::to_string_pretty(&schema).expect("un esquema siempre es JSON");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(from: &str, to: &str) -> Vec<String> {
        assert!(
            DEFAULT_THEME.contains(from),
            "el tema ya no contiene {from}"
        );
        Theme::parse(&DEFAULT_THEME.replacen(from, to, 1))
            .expect_err("debería ser inválido")
            .0
    }

    #[test]
    fn builtin_theme_is_valid() {
        let theme = Theme::builtin().unwrap();
        assert_eq!(
            theme.dock.shadow.color,
            Rgba {
                r: 0,
                g: 0,
                b: 0,
                a: 90
            }
        );
        assert_eq!(theme.dock.margin(), 17.0);
    }

    #[test]
    fn accepts_a_byte_order_mark() {
        Theme::parse(&format!("\u{feff}{DEFAULT_THEME}")).unwrap();
    }

    #[test]
    fn rejects_invented_properties() {
        let e = errors("\"radius\"", "\"sparkles\": 9, \"radius\"");
        assert!(e[0].contains("sparkles"), "{e:?}");
    }

    #[test]
    fn rejects_bad_colors() {
        for bad in ["red", "#FFF", "#GG000000", "#+0000000", "#ñ00000"] {
            let e = errors("#0000005A", bad);
            assert!(e[0].contains("#RRGGBBAA"), "{e:?}");
        }
    }

    #[test]
    fn reports_every_problem_at_once() {
        let text = DEFAULT_THEME
            .replacen("\"version\": 1", "\"version\": 2", 1)
            .replacen("\"width\": 560", "\"width\": 9999", 1)
            .replacen("\"blur\": 14", "\"blur\": -1", 1);
        let e = Theme::parse(&text).unwrap_err().0;
        assert_eq!(e.len(), 3, "{e:?}");
    }

    #[test]
    fn contrast_matches_wcag() {
        let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((black.contrast(white) - 21.0).abs() < 0.01);
        assert!((white.contrast(Rgb::new(0x77, 0x77, 0x77)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn rejects_unreadable_colors() {
        let e = errors("\"text\": \"#F1EEFF\"", "\"text\": \"#202020\"");
        assert!(e[0].starts_with("windows.titleBar.text"), "{e:?}");
        // Amarillo: bien en oscuro, ilegible en claro con texto blanco.
        let yellow =
            DEFAULT_THEME.replacen("\"accent\": \"#8B7CF6\"", "\"accent\": \"#FFE000\"", 1);
        Theme::parse(&yellow).unwrap();
        let light = yellow.replacen("\"dark\"", "\"light\"", 1);
        let e = Theme::parse(&light).unwrap_err().0;
        assert!(e[0].starts_with("windows.accent"), "{e:?}");
    }

    #[test]
    fn wallpaper_must_stay_inside_the_theme_folder() {
        let dir = std::env::temp_dir();
        for bad in [
            "../x.jpg",
            r"C:\x.jpg",
            "/x.jpg",
            "sub/../../x.jpg",
            "x.gif",
            "nope.jpg",
        ] {
            let theme = Theme {
                wallpaper: Some(bad.into()),
                ..Theme::builtin().unwrap()
            };
            assert!(
                theme.wallpaper_path(&dir).is_err(),
                "{bad} debería rechazarse"
            );
        }
    }

    #[test]
    fn rejects_a_radius_that_does_not_fit() {
        let e = errors("\"radius\": 28", "\"radius\": 39");
        assert!(e[0].contains("máximo 38"), "{e:?}");
    }

    /// Si falla: `cargo run --bin slop -- schema themes/theme.schema.json`
    #[test]
    fn published_schema_is_up_to_date() {
        let saved = include_str!("../themes/theme.schema.json").replace("\r\n", "\n");
        assert_eq!(saved, schema_json());
    }
}
