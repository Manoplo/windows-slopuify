//! Las apps que el usuario tiene en el dock. Son suyas, no del tema: al cambiar de
//! tema se conservan. Viven en `%LOCALAPPDATA%\Slopuify\dock.json`.
//!
//! Cada app es un texto: su identificador en Windows («Chrome»), o una ruta si es un
//! programa suelto, una carpeta o un archivo. Hace falta COM iniciado en el hilo.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        System::Com::{CoTaskMemFree, IDataObject},
        UI::Shell::*,
    },
    core::{GUID, HSTRING, Interface, PWSTR, Result},
};

use crate::system::data_file;

const FILE: &str = "dock.json";
/// La carpeta virtual de las apps instaladas (`shell:AppsFolder`).
const APPS_FOLDER: &str = "::{4234d49b-0245-4df3-b780-3893943456e1}";
/// Con cuántas apps empieza un dock nuevo, como mucho.
const FIRST_RUN: usize = 14;

/// Para el primer arranque; las que no estén instaladas se saltan.
const COMMON: [&str; 11] = [
    "Microsoft.Windows.Explorer",
    "Chrome",
    "MSEdge",
    "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
    "dev.warp.Warp",
    "Claude_pzs8sxrjxfjjc!Claude",
    "com.squirrel.Discord.Discord",
    r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\Steam.exe",
    "Microsoft.Office.WINWORD.EXE.15",
    "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
];

/// `System.Link.TargetParsingPath`: el `.exe` al que apunta una app o acceso directo.
const LINK_TARGET: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};
/// `System.Link.Arguments`.
const LINK_ARGUMENTS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674),
    pid: 100,
};

#[derive(Serialize, Deserialize)]
struct Saved {
    apps: Vec<String>,
}

/// Lee la lista; la primera vez la crea con las apps habituales y las ancladas.
pub fn load() -> Vec<String> {
    let Ok(file) = data_file(FILE) else {
        return defaults();
    };
    if let Ok(json) = fs::read_to_string(&file) {
        match serde_json::from_str::<Saved>(json.trim_start_matches('\u{feff}')) {
            Ok(saved) => return saved.apps,
            // Editado a mano con un error: se aparta en vez de perderlo.
            Err(_) => {
                let _ = fs::rename(&file, file.with_extension("json.error"));
            }
        }
    }
    let apps = defaults();
    let _ = save(&apps);
    apps
}

pub fn save(apps: &[String]) -> std::result::Result<(), String> {
    let write = || {
        let file = data_file(FILE).map_err(std::io::Error::other)?;
        let saved = Saved {
            apps: apps.to_vec(),
        };
        let tmp = file.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(&saved)?)?;
        fs::rename(&tmp, file)
    };
    write().map_err(|e: std::io::Error| format!("no se pudo guardar el dock: {e}"))
}

/// Windows no distingue mayúsculas ni en rutas ni en identificadores.
pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

/// Coloca `target` en la posición `at`. Si ya estaba, lo mueve.
pub fn insert(apps: &mut Vec<String>, at: usize, target: String) {
    let mut at = at.min(apps.len());
    if let Some(old) = apps.iter().position(|a| same(a, &target)) {
        apps.remove(old);
        if old < at {
            at -= 1;
        }
    }
    apps.insert(at, target);
}

/// Dirección que entiende Windows para abrir o consultar una app guardada.
pub fn address(target: &str) -> String {
    if target.starts_with("::") {
        format!("shell:{target}")
    } else if is_path(target) {
        target.into()
    } else {
        format!(r"shell:AppsFolder\{target}")
    }
}

pub fn item(target: &str) -> Result<IShellItem2> {
    // SAFETY: la ruta vive durante la llamada.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(address(target)), None) }
}

pub fn name(item: &IShellItem2) -> Result<String> {
    // SAFETY: Windows cede la cadena y `take` la libera.
    unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|s| take(s)) }
}

/// El `.exe` de una app; vacío si no se sabe.
pub fn program(item: &IShellItem2) -> String {
    text(item, &LINK_TARGET)
}

/// Lo que se está arrastrando.
pub fn dragged(data: &IDataObject) -> Result<IShellItemArray> {
    // SAFETY: `data` es válido mientras dura el arrastre.
    unsafe { SHCreateShellItemArrayFromDataObject(data) }
}

/// Lo que se ha soltado sobre el dock, listo para guardar.
pub fn from_drop(data: &IDataObject) -> Vec<String> {
    // SAFETY: `data` es válido mientras dura el arrastre.
    unsafe {
        let Ok(items) = dragged(data) else {
            return Vec::new();
        };
        (0..items.GetCount().unwrap_or(0))
            .filter_map(|i| target_of(&items.GetItemAt(i).ok()?.cast().ok()?))
            .collect()
    }
}

/// Busca por ruta o por nombre, para la CLI.
pub fn find(what: &str) -> std::result::Result<String, String> {
    if let Ok(full) = Path::new(what).canonicalize() {
        let full = full.to_string_lossy();
        return item(full.trim_start_matches(r"\\?\"))
            .ok()
            .and_then(|i| target_of(&i))
            .ok_or_else(|| format!("no se puede añadir {what}"));
    }
    let wanted = what.to_lowercase();
    let apps: Vec<(String, String)> = installed()
        .into_iter()
        .filter_map(|i| Some((name(&i).ok()?, target_of(&i)?)))
        .collect();
    let exact = apps.iter().find(|a| a.0.to_lowercase() == wanted);
    let similar: Vec<_> = apps
        .iter()
        .filter(|a| a.0.to_lowercase().contains(&wanted))
        .collect();
    match (exact, similar.as_slice()) {
        (Some(app), _) => Ok(app.1.clone()),
        (None, [app]) => Ok(app.1.clone()),
        (None, []) => Err(format!("no hay ninguna app instalada llamada «{what}»")),
        (None, many) => {
            let names: Vec<_> = many.iter().take(8).map(|a| a.0.as_str()).collect();
            Err(format!("hay varias, concreta más: {}", names.join(", ")))
        }
    }
}

/// Convierte un elemento de Windows en el texto que se guarda.
fn target_of(item: &IShellItem2) -> Option<String> {
    // SAFETY: Windows cede la cadena y `take` la libera.
    let full = unsafe { take(item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?) };
    // SAFETY: ídem.
    let folder = unsafe {
        item.GetParent()
            .and_then(|p| p.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING))
            .map(|s| take(s))
    };
    // De una app instalada, Windows ya da solo su identificador.
    if folder.is_ok_and(|f| same(&f, APPS_FOLDER)) {
        return Some(full);
    }
    let kind = full
        .rsplit_once('.')
        .map(|e| e.1.to_lowercase())
        .unwrap_or_default();
    match kind.as_str() {
        "exe" => Some(installed_as(&full, None).unwrap_or(full)),
        "lnk" => {
            let program = program(item);
            // Con argumentos, el .exe solo no basta: dos accesos pueden compartirlo.
            let plain = text(item, &LINK_ARGUMENTS).is_empty();
            let label = if plain { None } else { name(item).ok() };
            if let Some(id) = installed_as(&program, label.as_deref()) {
                Some(id)
            } else if plain && Path::new(&program).exists() {
                Some(program)
            } else {
                keep_copy(&full)
            }
        }
        "url" => keep_copy(&full),
        _ => Some(full),
    }
}

/// Identificador de la app instalada que abre ese programa. Es mejor que la ruta:
/// sobrevive a las actualizaciones que cambian de carpeta.
fn installed_as(program: &str, label: Option<&str>) -> Option<String> {
    if program.is_empty() {
        return None;
    }
    let app = installed().into_iter().find(|i| {
        same(&self::program(i), program)
            && label.is_none_or(|l| name(i).is_ok_and(|n| same(&n, l)))
            && (label.is_some() || text(i, &LINK_ARGUMENTS).is_empty())
    })?;
    target_of(&app)
}

/// Copia un acceso directo a nuestra carpeta, para que borrar el del escritorio no
/// deje el dock con una app rota.
fn keep_copy(file: &str) -> Option<String> {
    let folder = data_file("shortcuts").ok()?;
    fs::create_dir_all(&folder).ok()?;
    let copy = folder.join(Path::new(file).file_name()?);
    if !same(&copy.to_string_lossy(), file) {
        fs::copy(file, &copy).ok()?;
    }
    Some(copy.to_string_lossy().into())
}

/// Nombre y destino de todo lo que se puede tener en el dock: primero lo que ya está, en
/// su orden, y después las apps instaladas, por nombre.
pub fn catalog(pins: &[String]) -> Vec<(String, String)> {
    let mine = pins.iter().filter_map(|target| {
        let name = name(&item(target).ok()?).ok()?;
        Some((name, target.clone()))
    });
    let mut all: Vec<_> = mine.collect();
    let mut rest: Vec<_> = installed()
        .iter()
        .filter_map(|i| Some((name(i).ok()?, target_of(i)?)))
        .filter(|(_, target)| !pins.iter().any(|p| same(p, target)))
        .collect();
    rest.sort_by_cached_key(|(name, _)| name.to_lowercase());
    all.extend(rest);
    for (name, _) in &mut all {
        name.truncate(name.trim_end_matches(".exe").len());
    }
    all
}

/// Todas las apps instaladas, las mismas que enseña el menú Inicio.
fn installed() -> Vec<IShellItem2> {
    // SAFETY: el enumerador solo entrega elementos válidos.
    unsafe {
        let list = || -> Result<Vec<IShellItem2>> {
            let folder: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None)?;
            let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut found = Vec::new();
            loop {
                let mut one = [None];
                if all.Next(&mut one, None).is_err() {
                    break;
                }
                let [Some(item)] = one else { break };
                found.push(item.cast()?);
            }
            Ok(found)
        };
        list().unwrap_or_default()
    }
}

fn defaults() -> Vec<String> {
    let mut apps: Vec<String> = COMMON
        .iter()
        .filter(|t| item(t).is_ok())
        .map(|t| t.to_string())
        .collect();
    // Las apps de escritorio que ya tenía ancladas en la barra de Windows.
    let pinned = std::env::var_os("APPDATA").map(|base| {
        Path::new(&base)
            .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
            .read_dir()
    });
    for file in pinned.into_iter().flatten().flatten().flatten() {
        let path = file.path();
        // El Explorador ya está, y su acceso directo es un caso especial.
        if path.extension().is_some_and(|e| e == "lnk")
            && path.file_stem().is_some_and(|n| n != "File Explorer")
            && let Some(target) = item(&path.to_string_lossy())
                .ok()
                .and_then(|i| target_of(&i))
            && !apps.iter().any(|a| same(a, &target))
        {
            apps.push(target);
        }
    }
    apps.truncate(FIRST_RUN);
    apps
}

fn is_path(target: &str) -> bool {
    target.as_bytes().get(1) == Some(&b':') || target.starts_with(r"\\")
}

fn text(item: &IShellItem2, key: &PROPERTYKEY) -> String {
    // SAFETY: Windows cede la cadena y `take` la libera.
    unsafe { item.GetString(key).map(|s| take(s)).unwrap_or_default() }
}

/// Copia una cadena que nos ha dado Windows, y la libera.
///
/// # Safety
/// Tiene que ser nuestra y no usarse más.
pub unsafe fn take(s: PWSTR) -> String {
    // SAFETY: quien llama nos cede la cadena; se copia y se libera.
    unsafe {
        let text = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0.cast()));
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn inserting_moves_what_was_already_there() {
        let mut apps = list(&["a", "b", "c"]);
        insert(&mut apps, 3, "A".into());
        assert_eq!(apps, list(&["b", "c", "A"]));
        insert(&mut apps, 0, "c".into());
        assert_eq!(apps, list(&["c", "b", "A"]));
        insert(&mut apps, 99, "d".into());
        assert_eq!(apps, list(&["c", "b", "A", "d"]));
    }

    #[test]
    fn tells_ids_from_paths() {
        assert_eq!(address("Chrome"), r"shell:AppsFolder\Chrome");
        assert_eq!(address(r"C:\a.exe"), r"C:\a.exe");
        assert_eq!(address("::{645FF040}"), "shell:::{645FF040}");
        // Un identificador puede llevar barras sin ser una ruta.
        assert_eq!(address(r"{7C}\S.exe"), r"shell:AppsFolder\{7C}\S.exe");
    }
}
