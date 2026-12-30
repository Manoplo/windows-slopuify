//! La guía con la que un agente crea temas, y su instalación como skill.

use std::{fs, path::PathBuf};

const GUIDE: &str = include_str!("../assets/slopuify-theme.md");
const NAME: &str = "slopuify-theme";
/// Dónde buscan skills los agentes: Claude en la suya; Grok, Codex, Cursor y otros, en la
/// común.
const HOMES: [&str; 2] = [".claude", ".agents"];

/// La guía, con la ruta de este mismo programa: no está en el PATH.
fn text() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(GUIDE
        .replace("\r\n", "\n")
        .replace("{slop}", &exe.display().to_string()))
}

/// Sin la cabecera, que solo sirve a quien busca skills.
pub fn guide() -> Result<String, String> {
    let text = text()?;
    let body = text.splitn(3, "---\n").nth(2).unwrap_or(&text);
    Ok(body.trim_start().into())
}

fn folders() -> Result<Vec<PathBuf>, String> {
    let user = std::env::var_os("USERPROFILE").ok_or("no se encuentra %USERPROFILE%")?;
    let folder = |home| PathBuf::from(&user).join(home).join("skills").join(NAME);
    Ok(HOMES.map(folder).into())
}

pub fn install() -> Result<Vec<PathBuf>, String> {
    let text = text()?;
    let mut files = Vec::new();
    for folder in folders()? {
        let file = folder.join("SKILL.md");
        fs::create_dir_all(&folder)
            .and_then(|()| fs::write(&file, &text))
            .map_err(|e| format!("no se pudo guardar {}: {e}", file.display()))?;
        files.push(file);
    }
    Ok(files)
}

/// Quita solo lo que pone `install`: si hay algo más en la carpeta, se queda.
pub fn remove() -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for folder in folders()? {
        let file = folder.join("SKILL.md");
        if !file.is_file() {
            continue;
        }
        fs::remove_file(&file).map_err(|e| format!("no se pudo borrar {}: {e}", file.display()))?;
        let _ = fs::remove_dir(&folder);
        files.push(file);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_says_what_to_ask_first_and_where_the_program_is() {
        let guide = guide().unwrap();
        assert!(guide.starts_with("# Crear un theme"));
        assert!(guide.contains("¿Quieres controlar las características o me lo dejas a mí?"));
        assert!(!guide.contains("{slop}"));
        assert!(
            text()
                .unwrap()
                .starts_with("---\nname: slopuify-theme\ndescription: ")
        );
    }
}
