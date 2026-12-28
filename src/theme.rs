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
use serde::Deserialize;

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
        Self::parse(&text)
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
