//! Qué temas hay y cómo se cargan.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use crate::{
    settings,
    system::data_file,
    theme::{Layer, Length, Mode, Piece, Side, Theme},
};

/// Un tema ya comprobado, listo para montar.
#[derive(Clone)]
pub struct Loaded {
    pub file: PathBuf,
    /// Con los ajustes del usuario ya aplicados.
    pub theme: Theme,
}

impl Loaded {
    /// `what`: la ruta de un tema, la de su carpeta o el nombre de uno incluido.
    pub fn find(what: &str) -> Result<Self, String> {
        Self::open(&locate(what)?)
    }

    pub fn open(file: &Path) -> Result<Self, String> {
        // Absoluta: así sigue valiendo al compararla o si cambia la carpeta actual.
        let file = std::path::absolute(file).map_err(|e| e.to_string())?;
        let mut theme = Theme::load(&file)
            .map_err(|e| format!("{} no se puede usar:\n\n{e}", file.display()))?;
        settings::load(&file).apply(&mut theme);
        Ok(Self { file, theme })
    }
}

/// Where a theme's file is, even if the theme has errors. `what` as in [`Loaded::find`].
pub fn locate(what: &str) -> Result<PathBuf, String> {
    let path = Path::new(what);
    if path.is_dir() {
        Ok(path.join("theme.json"))
    } else if path.is_file() {
        Ok(path.into())
    } else {
        all()
            .into_iter()
            .find(|f| folder(f).eq_ignore_ascii_case(what))
            .ok_or_else(|| format!("no hay ningún tema «{what}»"))
    }
}

/// A screen size written as `2560x1440`.
pub fn screen(size: &str) -> Result<(u32, u32), String> {
    size.to_lowercase()
        .split_once('x')
        .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
        .filter(|(w, h)| (800..=7680).contains(w) && (600..=4320).contains(h))
        .ok_or_else(|| format!("tamaño no válido «{size}»: usa, por ejemplo, 2560x1440"))
}

pub fn folder(file: &Path) -> String {
    file.parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Los temas de serie van dentro del ejecutable: funciona con copiar solo el `.exe`.
const INCLUDED: [(&str, &[u8]); 6] = [
    (
        "theme.schema.json",
        include_bytes!("../themes/theme.schema.json"),
    ),
    (
        "claudeslop/theme.json",
        include_bytes!("../themes/claudeslop/theme.json"),
    ),
    (
        "claudeslop/wallpaper.png",
        include_bytes!("../themes/claudeslop/wallpaper.png"),
    ),
    (
        "macslop/theme.json",
        include_bytes!("../themes/macslop/theme.json"),
    ),
    (
        "macslop/wallpaper.jpg",
        include_bytes!("../themes/macslop/wallpaper.jpg"),
    ),
    (
        "neumoslop/theme.json",
        include_bytes!("../themes/neumoslop/theme.json"),
    ),
];

/// La carpeta `themes` del proyecto, subiendo desde el `.exe`. En un PC sin ella, la de
/// los datos del usuario, con los temas de serie al día.
fn home() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let project = exe
        .ancestors()
        .map(|d| d.join("themes"))
        // El esquema la distingue de cualquier otra carpeta con ese nombre.
        .find(|d| d.join("theme.schema.json").is_file());
    project.or_else(|| {
        let folder = data_file("themes").ok()?;
        for (name, content) in INCLUDED {
            let file = folder.join(name);
            if std::fs::read(&file).is_ok_and(|now| now == content) {
                continue;
            }
            std::fs::create_dir_all(file.parent()?).ok()?;
            std::fs::write(file, content).ok()?;
        }
        Some(folder)
    })
}

/// Los temas de serie y, detrás, los que ha creado el usuario.
pub fn all() -> Vec<PathBuf> {
    let list = |folder: PathBuf| {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("theme.json"))
            .filter(|f| f.is_file())
            .collect();
        files.sort();
        files
    };
    let mut files = home().map(list).unwrap_or_default();
    // Con el proyecto delante, en la del usuario puede haber copias de los de serie.
    let known: HashSet<_> = files.iter().map(|f| folder(f).to_lowercase()).collect();
    let mine = data_file("themes").map(list).unwrap_or_default();
    files.extend(
        mine.into_iter()
            .filter(|f| !known.contains(&folder(f).to_lowercase())),
    );
    files
}

/// Prepara la carpeta de un tema nuevo, siempre en los datos del usuario, y devuelve dónde
/// escribir su `theme.json`.
pub fn create(name: &str) -> Result<PathBuf, String> {
    let slug = slug(name);
    if slug.is_empty() {
        return Err(format!("«{name}» no tiene letras ni números"));
    }
    if all().iter().any(|f| folder(f).eq_ignore_ascii_case(&slug)) {
        return Err(format!(
            "ya hay un tema en la carpeta «{slug}»: usa otro nombre"
        ));
    }
    let themes = data_file("themes")?;
    let folder = themes.join(&slug);
    let (schema, content) = INCLUDED[0];
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(themes.join(schema), content))
        .map_err(|e| format!("no se pudo crear {}: {e}", folder.display()))?;
    Ok(folder.join("theme.json"))
}

/// The folder of a theme the user created, which is the only kind that can be deleted: the
/// bundled ones would come back, and any other folder is not ours.
pub fn own_folder(file: &Path) -> Option<PathBuf> {
    let same = |a: &Path, b: &Path| {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    };
    let file = std::path::absolute(file).ok()?;
    let (folder, themes) = (file.parent()?, data_file("themes").ok()?);
    let name = folder.file_name()?.to_string_lossy().to_lowercase();
    let bundled = INCLUDED
        .iter()
        .any(|(f, _)| f.split_once('/').is_some_and(|(theme, _)| theme == name));
    (file.file_name()? == "theme.json" && same(folder.parent()?, &themes) && !bundled)
        .then(|| folder.into())
}

/// El nombre como carpeta: minúsculas sin tildes, y guiones para lo demás.
fn slug(name: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c if c.is_ascii_alphanumeric() => c,
        _ => '-',
    };
    let text: String = name.to_lowercase().chars().map(plain).collect();
    let words: Vec<_> = text.split('-').filter(|w| !w.is_empty()).collect();
    words.join("-")
}

/// Cómo es un tema, en pocas líneas: para no repetirlo al crear otro.
pub fn describe(theme: &Theme) -> String {
    let mut lines = Vec::new();
    lines.extend(theme.description.clone());
    let mut colors = Vec::new();
    if let Some(w) = &theme.windows {
        let mode = match w.mode {
            Mode::Light => "claro",
            Mode::Dark => "oscuro",
        };
        colors.push(format!("{mode}, acento {}", String::from(w.accent)));
    }
    if let Some(b) = &theme.background {
        let count = |what: fn(&Layer) -> bool| b.layers.iter().filter(|l| what(l)).count();
        let layers = [
            (count(|l| matches!(l, Layer::Glow(_))), "luces"),
            (
                count(|l| matches!(l, Layer::Cutout(_))),
                "formas recortadas",
            ),
            (count(|l| matches!(l, Layer::Polygon(_))), "figuras"),
            (count(|l| matches!(l, Layer::Stroke(_))), "trazos"),
        ];
        let layers: Vec<_> = layers
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| format!("{what} ({n})"))
            .collect();
        let with = if layers.is_empty() {
            "liso".into()
        } else {
            format!("con {}", layers.join(" y "))
        };
        let base = b.color.map_or("con imagen".into(), String::from);
        colors.push(format!("fondo {base} {with}"));
    } else if theme.wallpaper.is_some() {
        colors.push("una imagen de fondo".into());
    }
    colors.push(format!("letra {}", theme.font));
    lines.push(format!("Aspecto: {}", colors.join("; ")));

    let any = |what: fn(&crate::theme::Material) -> bool| theme.materials.values().any(what);
    let material = if any(|m| m.blur) {
        "cristal"
    } else if any(|m| m.highlight.is_some()) {
        "relieve"
    } else {
        "liso"
    };
    lines.push(format!("Material: {material}"));

    let edge = |side: Side| match side {
        Side::Left => "a la izquierda",
        Side::Right => "a la derecha",
        Side::Top => "arriba",
        Side::Bottom => "abajo",
    };
    let pieces = theme.pieces.iter().map(|piece| match piece {
        Piece::Dock(d) => {
            let long = match d.length {
                Length::Fit => "flotante",
                Length::Full => "de lado a lado",
            };
            format!("dock {} {long}", edge(d.edge))
        }
        Piece::Bar(b) => format!("barra {}", edge(b.edge.into())),
        Piece::Card(c) => {
            let texts: Vec<_> = c
                .content
                .iter()
                .filter_map(|e| match e {
                    crate::theme::Element::Text(t) => Some(t.text.as_str()),
                    _ => None,
                })
                .collect();
            format!("tarjeta con «{}»", texts.join(" · "))
        }
    });
    lines.push(format!("Piezas: {}", pieces.collect::<Vec<_>>().join("; ")));
    lines.join("\n")
}

/// Los temas y su nombre para el menú. El que tiene errores sale igual, avisando:
/// elegirlo los enseña. `current` se incluye aunque esté en otra carpeta.
pub fn list(current: Option<&Path>) -> Vec<(PathBuf, String)> {
    let mut seen = HashSet::new();
    all()
        .into_iter()
        .chain(current.map(Path::to_path_buf))
        .filter(|f| seen.insert(f.clone()))
        .map(|f| {
            let name = match Theme::load(&f) {
                Ok(theme) => theme.name,
                Err(_) => format!("{} (con errores)", folder(&f)),
            };
            (f, name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_have_plain_names() {
        assert_eq!(slug("  Faro en la Niebla!! "), "faro-en-la-niebla");
        assert_eq!(slug("Señal Ñandú 80's"), "senal-nandu-80-s");
        assert_eq!(slug("../.."), "");
    }

    #[test]
    fn screens_need_two_sensible_numbers() {
        assert_eq!(screen("2560x1440"), Ok((2560, 1440)));
        for bad in ["", "2560", "axb", "10x10", "99999x1080"] {
            assert!(screen(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_themes_the_user_made_can_be_deleted() {
        let themes = data_file("themes").unwrap();
        assert!(own_folder(&themes.join("faro/theme.json")).is_some());
        for safe in [
            themes.join("macslop/theme.json"),
            themes.join("MacSlop/theme.json"),
            themes.join("theme.json"),
            themes.join("faro/otra/theme.json"),
            themes.join("faro/foto.png"),
            themes.join("../theme.json"),
            PathBuf::from("themes/macslop/theme.json"),
            PathBuf::from("C:/theme.json"),
        ] {
            assert!(own_folder(&safe).is_none(), "{}", safe.display());
        }
    }

    #[test]
    fn descriptions_tell_themes_apart() {
        let text = |name| describe(&Loaded::find(name).unwrap().theme);
        assert!(text("macslop").contains("cristal"));
        assert!(text("neumoslop").contains("relieve"));
        assert!(text("claudeslop").contains("dock a la izquierda de lado a lado"));
    }

    /// Si falta uno, solo se vería en un PC sin el proyecto.
    #[test]
    fn every_theme_travels_inside_the_exe() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
        for theme in std::fs::read_dir(folder).unwrap().flatten() {
            let Ok(files) = std::fs::read_dir(theme.path()) else {
                continue; // un archivo suelto, como el esquema
            };
            for file in files.flatten() {
                let name = format!(
                    "{}/{}",
                    theme.file_name().display(),
                    file.file_name().display()
                );
                assert!(INCLUDED.iter().any(|i| i.0 == name), "falta {name}");
            }
        }
    }
}
