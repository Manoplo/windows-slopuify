//! Qué temas hay y cómo se cargan.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use slopuify::{settings, system::data_file, theme::Theme};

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
        let path = Path::new(what);
        let file = if path.is_dir() {
            path.join("theme.json")
        } else if path.is_file() {
            path.into()
        } else {
            all()
                .into_iter()
                .find(|f| folder(f).eq_ignore_ascii_case(what))
                .ok_or_else(|| format!("no hay ningún tema «{what}»"))?
        };
        Self::open(&file)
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
        include_bytes!("../../themes/theme.schema.json"),
    ),
    (
        "clay/theme.json",
        include_bytes!("../../themes/clay/theme.json"),
    ),
    (
        "clay/wallpaper.png",
        include_bytes!("../../themes/clay/wallpaper.png"),
    ),
    (
        "fosforo/theme.json",
        include_bytes!("../../themes/fosforo/theme.json"),
    ),
    (
        "glassmorphislop/theme.json",
        include_bytes!("../../themes/glassmorphislop/theme.json"),
    ),
    (
        "glassmorphislop/wallpaper.jpg",
        include_bytes!("../../themes/glassmorphislop/wallpaper.jpg"),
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

pub fn all() -> Vec<PathBuf> {
    let Some(folder) = home() else {
        return Vec::new();
    };
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("theme.json"))
        .filter(|f| f.is_file())
        .collect();
    files.sort();
    files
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
