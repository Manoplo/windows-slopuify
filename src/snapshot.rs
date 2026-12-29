//! Copia del estado antes de tocar nada, en disco, para volver exactamente atrás.
//!
//! El archivo existe mientras hay un tema activo. Si algo se interrumpe a mitad,
//! `slop restore` lo encuentra y repone el original.

use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    colors, system,
    system::RegValue,
    theme::{Theme, TitleBar},
    titlebars,
};

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Snapshot {
    /// Fondo anterior; vacío si era un color sólido. `None` si el tema no lo cambia.
    original_wallpaper: Option<String>,
    #[serde(default)]
    registry: Vec<SavedSetting>,
    /// Colores activos, para que la app pinte las ventanas nuevas.
    #[serde(default)]
    title_bar: Option<TitleBar>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct SavedSetting {
    key: String,
    name: String,
    /// `None`: el valor no existía, así que restaurar es borrarlo.
    original: Option<RegValue>,
}

/// Aplica un tema guardando antes lo que había. Si algo falla, lo deshace todo.
pub fn apply(theme_file: &Path, theme: &Theme) -> Result<String, String> {
    let file = snapshot_file()?;
    if file.exists() {
        return Err("ya hay un tema activo: ejecuta `slop restore` antes".into());
    }
    let wallpaper = theme
        .wallpaper_path(theme_file.parent().unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?
        .map(|path| absolute(&path))
        .transpose()?;
    if wallpaper.is_none() && theme.windows.is_none() {
        return Err("este tema no cambia nada de Windows: no trae `wallpaper` ni `windows`".into());
    }
    let settings = theme
        .windows
        .as_ref()
        .map(colors::registry_settings)
        .unwrap_or_default();

    let snapshot = Snapshot {
        original_wallpaper: match wallpaper {
            Some(_) => Some(system::current_wallpaper().map_err(text)?),
            None => None,
        },
        registry: settings
            .iter()
            .map(|(key, name, _)| {
                Ok(SavedSetting {
                    key: key.to_string(),
                    name: name.to_string(),
                    original: system::read_registry(key, name).map_err(text)?,
                })
            })
            .collect::<Result<_, String>>()?,
        title_bar: theme.windows.as_ref().map(|w| w.title_bar),
    };
    let rotates = wallpaper.is_some() && system::wallpaper_rotates();
    // Primero la copia, después los cambios: si se corta entre medias, hay vuelta atrás.
    write_atomic(&file, &snapshot)?;

    if let Err(why) = change_windows(&settings, wallpaper.as_deref()) {
        return Err(match undo(&snapshot).and_then(|()| remove(&file)) {
            Ok(()) => format!("{why}; se ha deshecho todo"),
            Err(e) => format!("{why}; y al deshacerlo: {e}. Ejecuta `slop restore`"),
        });
    }

    let mut report = vec![format!("tema aplicado: {}", theme.name)];
    if let Some(bar) = &snapshot.title_bar {
        let painted = titlebars::paint_all(bar);
        report.push(format!("ventanas pintadas: {painted}"));
    }
    if rotates {
        report.push(
            "aviso: tu fondo cambiaba solo; al restaurar volverá la imagen, no la rotación".into(),
        );
    }
    Ok(report.join("\n"))
}

/// Repone todo y borra la copia solo cuando se ha comprobado.
pub fn restore() -> Result<String, String> {
    let file = snapshot_file()?;
    if !file.exists() {
        return Err("no hay ningún tema que deshacer".into());
    }
    undo(&read(&file)?)?;
    remove(&file)?;
    Ok("restaurado: Windows está como antes del tema".into())
}

/// Si hay un tema aplicado que se pueda deshacer.
pub fn is_active() -> bool {
    snapshot_file().is_ok_and(|file| file.exists())
}

/// El fondo que tenía el usuario: el guardado si un tema lo ha cambiado; si no, el actual.
pub fn own_wallpaper() -> Option<PathBuf> {
    let saved = snapshot_file()
        .ok()
        .and_then(|file| read(&file).ok())
        .and_then(|s| s.original_wallpaper);
    saved
        .or_else(|| system::current_wallpaper().ok())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Colores de barra del tema activo, si hay uno.
pub fn active_title_bar() -> Option<TitleBar> {
    read(&snapshot_file().ok()?).ok()?.title_bar
}

fn change_windows(settings: &[colors::Setting], wallpaper: Option<&str>) -> Result<(), String> {
    for (key, name, value) in settings {
        system::write_registry(key, name, Some(value)).map_err(|e| format!("{name}: {e}"))?;
    }
    if let Some(path) = wallpaper {
        system::set_wallpaper(path).map_err(text)?;
    }
    if !settings.is_empty() {
        system::announce_colors();
    }
    verify(
        settings.iter().map(|(k, n, v)| (*k, *n, Some(v))),
        wallpaper,
    )
}

fn undo(snapshot: &Snapshot) -> Result<(), String> {
    titlebars::reset_all();

    // Un fallo suelto no impide reponer el resto; `verify` dirá qué falta.
    if let Some(path) = &snapshot.original_wallpaper {
        let _ = system::set_wallpaper(path);
    }
    for s in &snapshot.registry {
        let _ = system::write_registry(&s.key, &s.name, s.original.as_ref());
    }
    if !snapshot.registry.is_empty() {
        system::announce_colors();
    }
    verify(
        snapshot
            .registry
            .iter()
            .map(|s| (s.key.as_str(), s.name.as_str(), s.original.as_ref())),
        snapshot.original_wallpaper.as_deref(),
    )
}

/// Relee todo tras un momento: Windows reacciona a los avisos y podría cambiarlo.
fn verify<'a>(
    settings: impl Iterator<Item = (&'a str, &'a str, Option<&'a RegValue>)>,
    wallpaper: Option<&str>,
) -> Result<(), String> {
    sleep(Duration::from_millis(400));
    let mut wrong = Vec::new();
    for (key, name, expected) in settings {
        if system::read_registry(key, name).map_err(text)?.as_ref() != expected {
            wrong.push(name);
        }
    }
    if let Some(path) = wallpaper
        // Windows no distingue mayúsculas en rutas.
        && !system::current_wallpaper()
            .map_err(text)?
            .eq_ignore_ascii_case(path)
    {
        wrong.push("fondo");
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("Windows no ha aceptado: {}", wrong.join(", ")))
    }
}

/// `%LOCALAPPDATA%\Slopuify\snapshot.json`
fn snapshot_file() -> Result<PathBuf, String> {
    system::data_file("snapshot.json")
}

fn read(file: &Path) -> Result<Snapshot, String> {
    let json = fs::read_to_string(file).map_err(|e| format!("no se pudo leer la copia: {e}"))?;
    serde_json::from_str(&json)
        .map_err(|e| format!("la copia guardada está dañada ({e}); no se toca nada"))
}

fn write_atomic(file: &Path, snapshot: &Snapshot) -> Result<(), String> {
    let save = || {
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
        let tmp = file.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(snapshot)?)?;
        fs::rename(&tmp, file)
    };
    save().map_err(|e: std::io::Error| format!("no se pudo guardar la copia: {e}"))
}

fn remove(file: &Path) -> Result<(), String> {
    fs::remove_file(file).map_err(|e| format!("restaurado, pero no se pudo borrar la copia: {e}"))
}

/// `canonicalize` añade un prefijo `\\?\` que el fondo de escritorio no entiende.
fn absolute(path: &Path) -> Result<String, String> {
    let full = path
        .canonicalize()
        .map_err(|e| format!("no se pudo abrir {}: {e}", path.display()))?;
    Ok(full.to_string_lossy().trim_start_matches(r"\\?\").into())
}

fn text(e: std::io::Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_values_survive_the_file() {
        let saved = Snapshot {
            original_wallpaper: Some(String::new()),
            registry: vec![SavedSetting {
                key: "k".into(),
                name: "n".into(),
                original: None,
            }],
            title_bar: None,
        };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<Snapshot>(&json).unwrap(), saved);
    }

    /// Una copia hecha con la versión que solo cambiaba el fondo debe poder deshacerse.
    #[test]
    fn reads_wallpaper_only_snapshots() {
        let old = r#"{"original_wallpaper":"c:\\a.jpg","applied_wallpaper":"c:\\b.jpg"}"#;
        let s: Snapshot = serde_json::from_str(old).unwrap();
        assert_eq!(s.original_wallpaper.as_deref(), Some(r"c:\a.jpg"));
        assert!(s.registry.is_empty());
    }
}
