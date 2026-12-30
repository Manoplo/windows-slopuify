//! La guía con la que un agente crea temas, y su instalación como skill.

use std::{fs, path::PathBuf};

use crate::system::data_file;

const GUIDE: &str = include_str!("../assets/slopuify-theme.md");
const NAME: &str = "slopuify-theme";
/// Si ya se preguntó: se pregunta una sola vez.
const ASKED: &str = "skill.txt";
/// Dónde buscan skills los agentes: Claude en la suya; Grok, Codex, Cursor y otros, en la
/// común.
const HOMES: [&str; 2] = [".claude", ".agents"];

/// La guía, con la ruta de la CLI: `slop.exe` está junto a este programa y no en el PATH.
fn text() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cli = exe.with_file_name("slop.exe");
    Ok(GUIDE
        .replace("\r\n", "\n")
        .replace("{slop}", &cli.display().to_string()))
}

/// Si todavía no se ha preguntado, dónde se guarda la respuesta.
pub fn pending() -> Option<PathBuf> {
    let file = data_file(ASKED).ok()?;
    (!file.exists()).then_some(file)
}

/// Guarda la respuesta y, si es que sí, instala la guía. Antes de instalar, así que si
/// falla no se vuelve a preguntar.
pub fn answer(yes: bool) -> Result<(), String> {
    let file = data_file(ASKED)?;
    fs::write(&file, if yes { "yes" } else { "no" })
        .map_err(|e| format!("no se pudo guardar la respuesta: {e}"))?;
    if yes {
        install()?;
    }
    Ok(())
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

    /// Lo instala la app, pero la ruta que escribe es la de la CLI.
    #[test]
    fn the_guide_points_at_the_cli_even_when_the_app_installs_it() {
        let text = text().unwrap();
        assert!(text.contains("slop.exe"));
        assert!(!text.contains("slopuify.exe"));
    }
}

#[cfg(test)]
mod consent {
    use super::*;

    /// Usa carpetas de prueba: no toca el perfil ni los datos reales.
    /// `cargo test consent -- --ignored`
    #[test]
    #[ignore = "escribe en carpetas de prueba del perfil"]
    fn asks_once_and_installs_only_on_yes() {
        let base = std::env::temp_dir().join("slopuify-consent-test");
        let _ = fs::remove_dir_all(&base);
        // SAFETY: el test es el único que cambia estas variables.
        unsafe {
            std::env::set_var("SLOPUIFY_DATA", base.join("datos"));
            std::env::set_var("USERPROFILE", base.join("perfil"));
        }
        assert!(pending().is_some());
        answer(false).unwrap();
        assert!(pending().is_none(), "un no tampoco se vuelve a preguntar");
        assert!(
            !base
                .join("perfil/.claude/skills/slopuify-theme/SKILL.md")
                .exists()
        );
        let _ = fs::remove_file(base.join("datos/skill.txt"));
        assert!(pending().is_some());
        answer(true).unwrap();
        let skill =
            fs::read_to_string(base.join("perfil/.claude/skills/slopuify-theme/SKILL.md")).unwrap();
        assert!(skill.contains("slop.exe"));
        assert!(
            base.join("perfil/.agents/skills/slopuify-theme/SKILL.md")
                .is_file()
        );
        remove().unwrap();
        let _ = fs::remove_dir_all(&base);
    }
}
