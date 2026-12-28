//! Copia del estado antes de tocar nada, en disco, para volver exactamente atrás.
//!
//! El archivo vive mientras hay un cambio activo. Si la app se cierra a mitad,
//! `slop restore` lo encuentra y repone el original.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{system, theme::Theme};

const FILE: &str = "snapshot.json";

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    /// Fondo que había antes del cambio. Vacío si era un color sólido.
    pub original_wallpaper: String,
    /// Fondo que pusimos. Sirve para no restaurar sobre un cambio ajeno.
    pub applied_wallpaper: String,
}

/// Carpeta de datos de Slopuify: `%LOCALAPPDATA%\Slopuify`.
pub fn data_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("no se encuentra %LOCALAPPDATA%")?;
    Ok(PathBuf::from(base).join("Slopuify"))
}

/// Aplica el fondo del tema, guardando antes el original.
pub fn apply(theme_file: &Path, theme: &Theme) -> Result<String, String> {
    let dir = data_dir()?;
    let snapshot_path = dir.join(FILE);
    if snapshot_path.exists() {
        return Err("ya hay un cambio activo: ejecuta `slop restore` antes".into());
    }

    let theme_dir = theme_file.parent().unwrap_or(Path::new("."));
    let wallpaper = theme
        .wallpaper_path(theme_dir)
        .map_err(|e| e.to_string())?
        .ok_or("este tema no trae fondo de escritorio")?;
    let wanted = wallpaper
        .canonicalize()
        .map_err(|e| format!("no se pudo abrir {}: {e}", wallpaper.display()))?
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();

    let original = system::current_wallpaper().map_err(|e| e.to_string())?;
    // Primero el archivo, después el cambio: si se corta entre medias, restore sabe qué hacer.
    write_atomic(
        &snapshot_path,
        &Snapshot {
            original_wallpaper: original.clone(),
            applied_wallpaper: wanted.clone(),
        },
    )?;

    system::set_wallpaper(&wanted).map_err(|e| e.to_string())?;
    if !same_path(
        &system::current_wallpaper().map_err(|e| e.to_string())?,
        &wanted,
    ) {
        // Windows no ha aceptado el cambio: deshacemos lo que sí se haya movido.
        let _ = system::set_wallpaper(&original);
        let _ = fs::remove_file(&snapshot_path);
        return Err("Windows no ha aplicado el fondo; no se ha cambiado nada".into());
    }
    Ok(format!("fondo aplicado: {wanted}"))
}

/// Repone el fondo original y borra la copia solo cuando Windows lo confirma.
pub fn restore() -> Result<String, String> {
    let snapshot_path = data_dir()?.join(FILE);
    let text = fs::read_to_string(&snapshot_path)
        .map_err(|_| "no hay ningún cambio que deshacer".to_string())?;
    let snapshot: Snapshot = serde_json::from_str(&text)
        .map_err(|e| format!("la copia guardada está dañada ({e}); no se toca nada"))?;

    system::set_wallpaper(&snapshot.original_wallpaper).map_err(|e| e.to_string())?;
    let now = system::current_wallpaper().map_err(|e| e.to_string())?;
    if !same_path(&now, &snapshot.original_wallpaper) {
        return Err("Windows no ha repuesto el fondo; la copia se conserva para reintentar".into());
    }
    fs::remove_file(&snapshot_path)
        .map_err(|e| format!("fondo restaurado, pero no se pudo borrar la copia: {e}"))?;
    Ok(format!("fondo restaurado: {}", snapshot.original_wallpaper))
}

/// Windows no distingue mayúsculas en rutas.
fn same_path(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn write_atomic(path: &Path, snapshot: &Snapshot) -> Result<(), String> {
    fs::create_dir_all(path.parent().ok_or("ruta sin carpeta")?)
        .map_err(|e| format!("no se pudo crear la carpeta de datos: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(snapshot).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| format!("no se pudo escribir la copia: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("no se pudo guardar la copia: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_roundtrips_through_json() {
        let s = Snapshot {
            original_wallpaper: r"C:\Windows\web\wallpaper\a.jpg".into(),
            applied_wallpaper: String::new(),
        };
        let back: Snapshot = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn paths_compare_without_case() {
        assert!(same_path(r"C:\Windows\A.jpg", r"c:\windows\a.JPG"));
        assert!(!same_path(r"C:\a.jpg", r"C:\b.jpg"));
    }
}
