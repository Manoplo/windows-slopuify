//! Qué temas hay y cómo se cargan.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use slopuify::theme::Theme;

/// Un tema ya comprobado, listo para montar.
#[derive(Clone)]
pub struct Loaded {
    /// `None` si es el que va dentro del ejecutable.
    pub file: Option<PathBuf>,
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
        let theme = Theme::load(&file)
            .map_err(|e| format!("{} no se puede usar:\n\n{e}", file.display()))?;
        Ok(Self {
            file: Some(file),
            theme,
        })
    }

    pub fn default_theme() -> Result<Self, String> {
        Self::find("glassmorphislop").or_else(|_| {
            Ok(Self {
                file: None,
                theme: Theme::builtin().map_err(|e| e.to_string())?,
            })
        })
    }
}

fn folder(file: &Path) -> String {
    file.parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Durante el prototipo los temas se buscan junto al código, subiendo desde el `.exe`.
pub fn all() -> Vec<PathBuf> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let Some(folder) = exe
        .ancestors()
        .map(|d| d.join("themes"))
        .find(|d| d.is_dir())
    else {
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
