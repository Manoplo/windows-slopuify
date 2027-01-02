//! El tema: un JSON que describe el aspecto, nunca código.
//!
//! Estas `struct` son la única definición del formato. De ellas salen la lectura
//! del JSON, la validación y el esquema que usan los editores y las IA. Los
//! comentarios `///` de los campos acaban como descripciones en ese esquema.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::colors::accent_palette;

mod check;
mod pieces;
pub mod text;

pub use pieces::*;

pub const FORMAT_VERSION: u32 = 2;
const DEFAULT_THEME: &str = include_str!("../themes/macslop/theme.json");

/// Mínimo de WCAG AA para texto normal.
const MIN_CONTRAST: f32 = 4.5;

/// Tema de Slopuify. Todas las medidas son píxeles lógicos, como los `px` de CSS, salvo
/// las del fondo.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Theme {
    /// Ruta al esquema, para que el editor autocomplete. Slopuify la ignora.
    #[serde(rename = "$schema", default)]
    pub schema: Option<String>,
    /// Versión del formato. Por ahora siempre 2.
    #[schemars(range(min = FORMAT_VERSION, max = FORMAT_VERSION))]
    pub version: u32,
    /// Nombre visible del tema.
    #[schemars(length(min = 1, max = 40))]
    pub name: String,
    /// La temática en una frase. No se ve en la app: sale en `slop themes`, para que quien
    /// cree otro tema no lo repita.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    pub description: Option<String>,
    /// Imagen de fondo, dentro de la carpeta del tema. Opcional.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    pub wallpaper: Option<String>,
    /// Colores del propio Windows. Opcional: sin esta parte, no se tocan.
    #[serde(default)]
    pub windows: Option<WindowsColors>,
    /// Tipografía de los textos que no digan otra. Debe estar instalada en Windows.
    #[schemars(length(min = 1, max = 60))]
    #[serde(default = "default_font")]
    pub font: String,
    /// Los materiales del tema, con el nombre que quieras: «cristal», «papel»…
    pub materials: BTreeMap<String, Material>,
    /// Sin esta parte se ve el `wallpaper`, quieto.
    #[serde(default)]
    pub background: Option<Background>,
    /// The `wallpaper` file, when the theme lets it be seen. Filled in by `load`.
    #[serde(skip)]
    pub picture: Option<PathBuf>,
    /// Si se ven los iconos que el usuario tiene en su escritorio de Windows, por encima
    /// del fondo y por debajo de las piezas. El usuario puede cambiarlo en los ajustes.
    #[serde(default)]
    pub desktop_icons: bool,
    /// Lo que hay en el escritorio. Tiene que haber un dock, y solo uno.
    #[schemars(length(min = 1, max = 12))]
    pub pieces: Vec<Piece>,
}

fn default_font() -> String {
    "Segoe UI Variable Display".into()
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

impl From<Rgba> for windows::UI::Color {
    fn from(c: Rgba) -> Self {
        Self {
            A: c.a,
            R: c.r,
            G: c.g,
            B: c.b,
        }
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
        let mut theme = Self::parse(&text)?;
        // Un tema cuyo fondo falta no es válido, aunque el JSON esté bien.
        let image = theme.wallpaper_path(path.parent().unwrap_or(Path::new(".")))?;
        let plain = theme.background.as_ref().and_then(|b| b.color);
        theme.picture = image.filter(|_| plain.is_none());
        Ok(theme)
    }

    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        // Algunos editores de Windows añaden una marca invisible (BOM) al principio.
        let text = text.trim_start_matches('\u{feff}');
        let value: Value =
            serde_json::from_str(text).map_err(|e| ThemeError(vec![e.to_string()]))?;
        // Con otro formato, el resto de errores solo despistaría.
        if value["version"] == 1 {
            return Err(ThemeError(vec![format!(
                "version: el formato 1 solo describía un dock y ya no se admite; usa \
                 {FORMAT_VERSION} y describe el escritorio en `materials` y `pieces` \
                 (ejemplo: themes/claudeslop/theme.json)"
            )]));
        }
        let mut errors = check::check(&schema(), &value);
        match serde_json::from_value::<Self>(value) {
            Ok(theme) => {
                // También con errores previos: así salen todos juntos.
                errors.extend(theme.check());
                if errors.is_empty() {
                    return Ok(theme);
                }
            }
            // Lo que no se puede leer ya está explicado arriba, y mejor.
            Err(e) if errors.is_empty() => errors.push(e.to_string()),
            Err(_) => {}
        }
        Err(ThemeError(errors))
    }

    /// El dock, que un tema validado siempre tiene.
    pub fn dock(&self) -> &Dock {
        self.pieces
            .iter()
            .find_map(|p| match p {
                Piece::Dock(d) => Some(&**d),
                _ => None,
            })
            .expect("un tema validado tiene dock")
    }

    /// Whether any piece shows or controls the music.
    pub fn plays_music(&self) -> bool {
        self.pieces.iter().any(|piece| match piece {
            Piece::Dock(_) => false,
            Piece::Bar(b) => [&b.left, &b.center, &b.right]
                .into_iter()
                .flatten()
                .any(|item| text::mentions_music(&item.text)),
            Piece::Card(c) => c.visible && c.is_musical(),
        })
    }

    /// The cards, for the person to choose which ones are on.
    pub fn widgets(&self) -> Vec<Widget> {
        pieces::widgets(self.pieces.iter().filter_map(|p| match p {
            Piece::Card(c) => Some(c),
            _ => None,
        }))
    }

    pub fn material(&self, surface: &Surface) -> &Material {
        &self.materials[&surface.material]
    }

    /// Reglas entre varios campos, que el esquema no puede expresar.
    fn check(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if let Some(b) = &self.background
            && b.color.is_none()
            && self.wallpaper.is_none()
        {
            errors.push(
                "background.color: falta; solo sobra si hay una imagen en `wallpaper`".into(),
            );
        }
        let docks = self
            .pieces
            .iter()
            .filter(|p| matches!(p, Piece::Dock(_)))
            .count();
        if docks != 1 {
            errors.push(format!(
                "pieces: tiene que haber exactamente un \"dock\"; hay {docks}"
            ));
        }
        let mut edges: Vec<Side> = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        for (i, piece) in self.pieces.iter().enumerate() {
            let at = format!("pieces[{i}]");
            let edge = match piece {
                Piece::Dock(d) => {
                    self.check_dock(d, &at, &mut errors);
                    Some(d.edge)
                }
                Piece::Bar(b) => {
                    self.check_surface(&b.surface, b.height, &at, &mut errors);
                    self.check_raised(&b.surface, &at, &mut errors);
                    for (side, items) in [
                        ("left", &b.left),
                        ("center", &b.center),
                        ("right", &b.right),
                    ] {
                        for (n, item) in items.iter().enumerate() {
                            if let Some(why) = text::problem(&item.text) {
                                errors.push(format!("{at}.{side}[{n}].text: {why}"));
                            }
                        }
                    }
                    Some(b.edge.into())
                }
                Piece::Card(c) => {
                    if let Some(name) = c.name.as_deref() {
                        if names.contains(&name) {
                            errors.push(format!("{at}.name: ya hay otra tarjeta «{name}»"));
                        }
                        names.push(name);
                    }
                    if let Some(s) = &c.surface {
                        self.check_surface(s, c.width.min(c.height), &at, &mut errors);
                        self.check_raised(s, &at, &mut errors);
                    }
                    let calendar = c.content.iter().any(|e| matches!(e, Element::Calendar(_)));
                    for (n, element) in c.content.iter().enumerate() {
                        let here = format!("{at}.content[{n}]");
                        match element {
                            Element::Button(b) if b.action.months().is_some() && !calendar => {
                                errors.push(format!(
                                    "{here}.action: cambia el mes, y esta tarjeta no tiene ningún \"calendar\""
                                ));
                            }
                            Element::Calendar(c) => check_calendar(c, &here, &mut errors),
                            _ => {}
                        }
                        if let Element::Text(t) = element
                            && let Some(why) = text::problem(&t.text)
                        {
                            errors.push(format!("{at}.content[{n}].text: {why}"));
                        }
                        if let Element::Panel(p) = element {
                            let at = format!("{at}.content[{n}]");
                            self.check_surface(&p.surface, p.width.min(p.height), &at, &mut errors);
                            self.check_flat(&p.surface, &at, &mut errors);
                        }
                        if let Element::Cover(art) = element
                            && art.radius > art.size / 2.0
                        {
                            errors.push(format!(
                                "{at}.content[{n}].radius: {} es más de la mitad de `size`; máximo {}",
                                art.radius,
                                art.size / 2.0
                            ));
                        }
                        if let Element::Wave(w) = element
                            && w.width / (w.bars as f32) < w.thickness
                        {
                            errors.push(format!(
                                "{at}.content[{n}].bars: {} de grosor {} no caben en {}; máximo {}",
                                w.bars,
                                w.thickness,
                                w.width,
                                (w.width / w.thickness).floor()
                            ));
                        }
                    }
                    None
                }
            };
            if let Some(edge) = edge {
                if edges.contains(&edge) {
                    errors.push(format!("{at}.edge: ya hay otra pieza en ese borde"));
                }
                edges.push(edge);
            }
        }
        let opaque = self.windows.as_ref().is_some_and(|w| !w.transparency);
        for (name, _) in self.materials.iter().filter(|(_, m)| opaque && m.blur) {
            errors.push(format!(
                "materials.{name}.blur: con `windows.transparency` en false, Windows no desenfoca"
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

fn check_calendar(c: &Calendar, at: &str, errors: &mut Vec<String>) {
    // The longest months take six weeks.
    let rows = if c.weekdays.is_some() { 7.0 } else { 6.0 };
    let room = (c.width / 7.0).min(c.height / rows).floor();
    for (field, size) in [("today.size", c.today.size), ("style.size", c.style.size)] {
        if size > room {
            errors.push(format!(
                "{at}.{field}: {size} pisa los días de alrededor en un mes de seis semanas; máximo {room}"
            ));
        }
    }
}

impl Theme {
    fn check_surface(&self, s: &Surface, short: f32, at: &str, errors: &mut Vec<String>) {
        if !self.materials.contains_key(&s.material) {
            let names: Vec<_> = self.materials.keys().map(String::as_str).collect();
            errors.push(format!(
                "{at}.surface.material: {:?} no está en `materials`; hay {}",
                s.material,
                names.join(", ")
            ));
        }
        if s.radius > short / 2.0 {
            errors.push(format!(
                "{at}.surface.radius: {} es más de la mitad del lado corto; máximo {}",
                s.radius,
                short / 2.0
            ));
        }
    }

    /// Lo que va suelto sobre el escritorio no tiene dónde hundirse.
    fn check_raised(&self, s: &Surface, at: &str, errors: &mut Vec<String>) {
        if self.materials.get(&s.material).is_some_and(|m| m.sunken) {
            errors.push(format!(
                "{at}.surface.material: {:?} es `sunken`, y eso solo vale para los \"panel\" de una tarjeta y las placas de los iconos",
                s.material
            ));
        }
    }

    /// Lo que se pinta dentro de otra pieza no puede desenfocar lo de detrás.
    fn check_flat(&self, s: &Surface, at: &str, errors: &mut Vec<String>) {
        if self.materials.get(&s.material).is_some_and(|m| m.blur) {
            errors.push(format!(
                "{at}.surface.material: {:?} lleva `blur`, que aquí no se puede usar",
                s.material
            ));
        }
    }

    fn check_dock(&self, d: &Dock, at: &str, errors: &mut Vec<String>) {
        self.check_surface(&d.surface, d.thickness, at, errors);
        self.check_raised(&d.surface, at, errors);
        if let Some(p) = &d.icons.plate {
            for (name, s) in [("surface", Some(&p.surface)), ("front", p.front.as_ref())] {
                let Some(s) = s else { continue };
                let at = format!("{at}.icons.plate.{name}");
                self.check_surface(s, d.icons.size + 2.0 * p.grow, &at, errors);
                self.check_flat(s, &at, errors);
            }
            let room = d
                .icons
                .inset
                .min(d.thickness - d.icons.inset - d.icons.size)
                .min(d.icons.gap / 2.0);
            if p.grow > room {
                errors.push(format!(
                    "{at}.icons.plate.grow: {} no cabe alrededor del icono; máximo {}",
                    p.grow,
                    room.max(0.0)
                ));
            }
        }
        if d.icons.inset + d.icons.size > d.thickness {
            errors.push(format!(
                "{at}.icons: `inset` + `size` suman {}, más que `thickness` ({})",
                d.icons.inset + d.icons.size,
                d.thickness
            ));
        }
        if d.length == Length::Fit {
            if matches!(d.start, Start::Mark(_)) {
                errors.push(format!(
                    "{at}.start: \"mark\" solo cabe con `length` \"full\"; usa \"icon\""
                ));
            }
            if d.clock.is_some() {
                errors.push(format!("{at}.clock: solo cabe con `length` \"full\""));
            }
        }
        let mut limit = |field: &str, size: f32, max: f32| {
            if size > max {
                errors.push(format!("{at}.{field}.size: {size} no cabe; máximo {max}"));
            }
        };
        if let Start::Mark(m) = &d.start {
            limit("start.style", m.style.size, d.thickness * 0.8);
        }
        if let Some(c) = &d.clock {
            limit("clock.symbols", c.symbols.size, 24.0);
            limit("clock.hour", c.hour.size, 48.0);
            limit("clock.minute", c.minute.size, 48.0);
        }
        limit("label.style", d.label.style.size, d.label.height);
        // Si se transparenta mucho, el contraste depende de lo que haya detrás.
        let (text, back) = (d.label.style.color, d.label.background);
        let contrast = text.opaque().contrast(back.opaque());
        if back.a >= 0x80 && contrast < MIN_CONTRAST {
            errors.push(format!(
                "{at}.label.style.color: contraste {contrast:.1} con `background`, mínimo {MIN_CONTRAST}"
            ));
        }
    }
}

impl Rgba {
    fn opaque(self) -> Rgb {
        Rgb::new(self.r, self.g, self.b)
    }
}

fn schema() -> Value {
    schemars::schema_for!(Theme).to_value()
}

/// Esquema JSON del formato, listo para guardar.
pub fn schema_json() -> String {
    let mut text = serde_json::to_string_pretty(&schema()).expect("un esquema siempre es JSON");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cambia un valor del tema incluido, señalado con un puntero JSON.
    fn with(changes: &[(&str, Value)]) -> Result<Theme, ThemeError> {
        let mut theme: Value = serde_json::from_str(DEFAULT_THEME).unwrap();
        for (at, new) in changes {
            let (parent, key) = at.rsplit_once('/').unwrap();
            match theme.pointer_mut(parent).unwrap() {
                Value::Array(items) => match key.parse::<usize>() {
                    Ok(i) => items[i] = new.clone(),
                    Err(_) => items.push(new.clone()),
                },
                parent => parent[key] = new.clone(),
            }
        }
        Theme::parse(&theme.to_string())
    }

    fn problems(changes: &[(&str, Value)]) -> Vec<String> {
        with(changes).expect_err("debería ser inválido").0
    }

    #[test]
    fn included_themes_are_valid() {
        Theme::builtin().unwrap();
        for folder in std::fs::read_dir("themes").unwrap().flatten() {
            let file = folder.path().join("theme.json");
            if file.exists() {
                Theme::load(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            }
        }
    }

    #[test]
    fn accepts_a_byte_order_mark() {
        Theme::parse(&format!("\u{feff}{DEFAULT_THEME}")).unwrap();
    }

    #[test]
    fn explains_the_old_format() {
        let e = Theme::parse(r#"{ "version": 1, "name": "x", "dock": { "width": 560 } }"#)
            .unwrap_err()
            .0;
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("pieces"), "{e:?}");
    }

    #[test]
    fn rejects_bad_colors() {
        for bad in ["red", "#FFF", "#GG000000", "#+0000000", "#ñ00000"] {
            let e = problems(&[("/materials/glass/fill/top", bad.into())]);
            assert!(e[0].starts_with("materials.glass.fill.top"), "{e:?}");
            assert!(e[0].contains("#RRGGBBAA"), "{e:?}");
        }
    }

    #[test]
    fn reports_every_problem_at_once() {
        let added = format!("pieces[{}].type", Theme::builtin().unwrap().pieces.len());
        let e = problems(&[
            ("/sparkles", 9.into()),
            ("/pieces/0/hover/grow", 3.into()),
            ("/pieces/0/edge", "middle".into()),
            ("/pieces/1/height", "alta".into()),
            ("/pieces/-", serde_json::json!({ "type": "clippy" })),
            ("/background/layers/0/path", serde_json::json!([[0.5]])),
        ]);
        for (at, why) in [
            ("sobra \"sparkles\"", "materials"),
            ("pieces[0].hover.grow", "entre 0 y 1"),
            ("pieces[0].edge", "\"left\""),
            ("pieces[1].height", "un número"),
            (&added, "\"card\""),
            ("background.layers[0].path[0]", "2 elementos"),
        ] {
            assert!(
                e.iter().any(|e| e.starts_with(at) && e.contains(why)),
                "falta {at} en {e:#?}"
            );
        }
        assert_eq!(e.len(), 6, "{e:#?}");
    }

    #[test]
    fn checks_rules_between_fields() {
        for (at, value, why) in [
            ("/pieces/0/surface/material", "oro".into(), "no está en"),
            ("/pieces/0/surface/radius", 40.into(), "máximo 39"),
            ("/pieces/0/icons/inset", 30.into(), "`thickness`"),
            ("/pieces/0/edge", "top".into(), "ya hay otra pieza"),
            ("/pieces/2/content/0/text", "{hora}".into(), "{time}"),
            ("/windows/transparency", false.into(), "no desenfoca"),
            (
                "/pieces/0/label/style/color",
                "#202020FF".into(),
                "contraste",
            ),
        ] {
            let e = problems(&[(at, value)]);
            assert!(e[0].contains(why), "{at}: {e:?}");
        }
        // Un límite del esquema y una regla entre campos, juntos.
        let e = problems(&[
            ("/pieces/0/thickness", 999.into()),
            ("/pieces/0/surface/material", "oro".into()),
        ]);
        assert_eq!(e.len(), 2, "{e:?}");
        let mut theme: Value = serde_json::from_str(DEFAULT_THEME).unwrap();
        theme["pieces"].as_array_mut().unwrap().remove(0);
        let e = Theme::parse(&theme.to_string()).unwrap_err().0;
        assert!(e[0].contains("exactamente un"), "{e:?}");
    }

    #[test]
    fn sunken_and_inner_surfaces_have_their_place() {
        let hole = serde_json::json!({
            "sunken": true,
            "fill": { "top": "#E0E0E0FF", "bottom": "#E0E0E0FF" }
        });
        let hole = ("/materials/hole", hole);
        let inner = |material: &str| {
            let surface = serde_json::json!({ "material": material, "radius": 10 });
            serde_json::json!({
                "type": "panel", "x": 0, "y": 0, "width": 40, "height": 40, "surface": surface
            })
        };
        with(&[hole.clone(), ("/pieces/2/content/-", inner("hole"))]).unwrap();
        // Suelta en el escritorio, no hay dónde hundirla.
        let e = problems(&[hole.clone(), ("/pieces/2/surface/material", "hole".into())]);
        assert!(e[0].contains("sunken"), "{e:?}");
        let e = problems(&[("/pieces/2/content/-", inner("glass"))]);
        assert!(e[0].contains("blur"), "{e:?}");
        // La placa tiene que caber entre dos iconos.
        let plate = |grow: f32| {
            let surface = serde_json::json!({ "material": "hole" });
            serde_json::json!({ "grow": grow, "surface": surface })
        };
        with(&[hole.clone(), ("/pieces/0/icons/plate", plate(6.0))]).unwrap();
        let e = problems(&[hole, ("/pieces/0/icons/plate", plate(9.0))]);
        assert!(e[0].contains("máximo 6"), "{e:?}");
    }

    #[test]
    fn music_elements_have_to_fit() {
        let wave = |bars: u32| {
            serde_json::json!({
                "type": "wave", "x": 0, "y": 20, "width": 100, "height": 30,
                "bars": bars, "thickness": 4, "color": "#FFFFFFFF"
            })
        };
        assert!(
            with(&[("/pieces/2/content/-", wave(25))])
                .unwrap()
                .plays_music()
        );
        let e = problems(&[("/pieces/2/content/-", wave(26))]);
        assert!(e[0].contains("máximo 25"), "{e:?}");
        let cover = serde_json::json!({
            "type": "cover", "x": 0, "y": 0, "size": 80, "radius": 41, "empty": "#FFFFFFFF"
        });
        let e = problems(&[("/pieces/2/content/-", cover)]);
        assert!(e[0].contains("máximo 40"), "{e:?}");
    }

    #[test]
    fn clocks_and_calendars_are_checked() {
        let hand = serde_json::json!({
            "type": "hand", "value": "hour", "x": 50, "y": 50, "length": 20,
            "thickness": 3, "color": "#FFFFFFFF"
        });
        with(&[("/pieces/2/content/-", hand)]).unwrap();
        let turn = serde_json::json!({
            "type": "button", "action": "nextMonth", "x": 50, "y": 50, "size": 12,
            "color": "#FFFFFFFF"
        });
        let month = |size: f32| {
            serde_json::json!({
                "type": "calendar", "x": 0, "y": 0, "width": 210, "height": 180,
                "style": { "size": 12, "color": "#FFFFFFFF" },
                "today": { "size": size, "color": "#FFFFFFFF" }
            })
        };
        let e = problems(&[("/pieces/2/content/-", turn.clone())]);
        assert!(e[0].contains("calendar"), "{e:?}");
        let turn = ("/pieces/2/content/-", turn);
        let theme = with(&[turn.clone(), ("/pieces/2/content/-", month(30.0))]).unwrap();
        // Moving the month is not about the music.
        assert!(matches!(&theme.pieces[2], Piece::Card(c) if c.kind() == Kind::Calendar));
        let e = problems(&[turn, ("/pieces/2/content/-", month(31.0))]);
        assert!(e[0].contains("máximo 30"), "{e:?}");
    }

    #[test]
    fn every_widget_has_its_own_name() {
        let names =
            |t: &Theme| -> Vec<String> { t.widgets().into_iter().map(|w| w.name).collect() };
        let card = |name: Option<&str>, text: &str| {
            let style = serde_json::json!({ "size": 12, "color": "#FFFFFFFF" });
            let content = serde_json::json!([
                { "type": "text", "text": text, "x": 0, "y": 20, "style": style }
            ]);
            let mut card = serde_json::json!({
                "type": "card", "anchor": "left", "x": 0, "y": 0, "width": 90, "height": 40,
                "content": content
            });
            if let Some(name) = name {
                card["name"] = name.into();
            }
            ("/pieces/-", card)
        };
        let own = names(&Theme::builtin().unwrap());
        let theme = with(&[
            card(None, "{hour}"),
            card(None, "{greeting}"),
            card(None, "Hola"),
            card(None, "Adiós"),
            card(Some("Tarjeta 2"), "Otra"),
        ])
        .unwrap();
        assert!(own.iter().any(|n| n == "Reloj"));
        assert_eq!(
            names(&theme)[own.len()..],
            ["Reloj 2", "Saludo", "Tarjeta", "Tarjeta 3", "Tarjeta 2"]
        );
        let e = problems(&[card(Some("Reloj"), "{time}")]);
        assert!(e[0].contains("«Reloj»"), "{e:?}");
    }

    #[test]
    fn contrast_matches_wcag() {
        let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((black.contrast(white) - 21.0).abs() < 0.01);
        assert!((white.contrast(Rgb::new(0x77, 0x77, 0x77)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn rejects_unreadable_colors() {
        let e = problems(&[("/windows/titleBar/text", "#202020".into())]);
        assert!(e[0].starts_with("windows.titleBar.text"), "{e:?}");
        // Amarillo: bien en oscuro, ilegible en claro con texto blanco.
        let yellow = ("/windows/accent", Value::from("#FFE000"));
        with(std::slice::from_ref(&yellow)).unwrap();
        let e = problems(&[yellow, ("/windows/mode", "light".into())]);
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
    fn the_image_shows_only_without_a_plain_color() {
        let dir = std::env::temp_dir().join(format!("slopuify-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("w.png"), "x").unwrap();
        let mut value: Value = serde_json::from_str(DEFAULT_THEME).unwrap();
        value["wallpaper"] = "w.png".into();
        let load = |value: &Value| {
            let file = dir.join("theme.json");
            std::fs::write(&file, value.to_string()).unwrap();
            Theme::load(&file)
        };
        let covered = load(&value).unwrap().picture;
        value["background"].as_object_mut().unwrap().remove("color");
        let seen = load(&value).unwrap().picture;
        value.as_object_mut().unwrap().remove("wallpaper");
        let neither = load(&value).unwrap_err().to_string();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(covered, None);
        assert_eq!(seen, Some(dir.join("w.png")));
        assert!(neither.contains("background.color"), "{neither}");
    }

    /// Si falla: `cargo run --bin slop -- schema themes/theme.schema.json`
    #[test]
    fn published_schema_is_up_to_date() {
        let saved = include_str!("../themes/theme.schema.json").replace("\r\n", "\n");
        assert_eq!(saved, schema_json());
    }
}
