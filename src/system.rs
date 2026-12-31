//! Ajustes de Windows: fondo de escritorio y valores del Registro del usuario.
//!
//! Solo se escribe en `HKEY_CURRENT_USER`: no hace falta ser administrador y nada
//! afecta a otros usuarios del PC.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WIN32_ERROR, WPARAM},
        System::Registry::{
            HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
            RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
        },
        UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER,
            SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
            SendMessageTimeoutW, SystemParametersInfoW, WM_SETTINGCHANGE,
        },
    },
    core::{HSTRING, w},
};

const WALLPAPER_CHARS: usize = 1024;

/// Un archivo en `%LOCALAPPDATA%\Slopuify`. `SLOPUIFY_DATA` usa otra carpeta, para
/// probar sin tocar los datos reales.
pub fn data_file(name: &str) -> Result<PathBuf, String> {
    let folder = match std::env::var_os("SLOPUIFY_DATA") {
        Some(folder) => PathBuf::from(folder),
        None => {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no se encuentra %LOCALAPPDATA%")?)
                .join("Slopuify")
        }
    };
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("no se pudo crear {}: {e}", folder.display()))?;
    Ok(folder.join(name))
}

/// Ruta del fondo actual. Vacía si no hay imagen (color sólido).
pub fn current_wallpaper() -> io::Result<String> {
    let mut buffer = [0u16; WALLPAPER_CHARS];
    // SAFETY: Windows escribe como mucho `WALLPAPER_CHARS` caracteres en el búfer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            WALLPAPER_CHARS as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
    }
    let len = buffer
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(WALLPAPER_CHARS);
    Ok(String::from_utf16_lossy(&buffer[..len]))
}

/// Cambia el fondo. Una ruta vacía quita la imagen.
pub fn set_wallpaper(path: &str) -> io::Result<()> {
    let mut wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` termina en cero y vive durante la llamada, como exige la API.
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_mut_ptr().cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )?;
    }
    Ok(())
}

/// Un valor del Registro tal cual está guardado: tipo y bytes, sin interpretar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegValue {
    pub kind: u32,
    pub data: Vec<u8>,
}

impl RegValue {
    pub fn dword(value: u32) -> Self {
        Self {
            kind: REG_DWORD.0,
            data: value.to_le_bytes().to_vec(),
        }
    }

    pub fn string(value: &str) -> Self {
        Self {
            kind: REG_SZ.0,
            data: value
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect(),
        }
    }

    /// The value as text, without its final zero.
    fn text(&self) -> String {
        let units: Vec<u16> = self
            .data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    }

    pub fn binary(data: Vec<u8>) -> Self {
        Self {
            kind: REG_BINARY.0,
            data,
        }
    }
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const TRANSPARENCY: &str = "EnableTransparency";

/// Quien lea o cambie las transparencias espera a que `with_transparency` las deje como
/// estaban: si no, la copia de los ajustes del usuario podría guardar las prestadas.
static LENT: Mutex<()> = Mutex::new(());

fn wait_turn(name: &str) -> Option<MutexGuard<'static, ()>> {
    (name == TRANSPARENCY).then(|| LENT.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Hace algo con las transparencias de Windows encendidas, aunque el usuario o el tema las
/// tengan apagadas, y las deja como estaban. No avisa a nadie: tiene que ser breve.
pub fn with_transparency<T>(f: impl FnOnce() -> T) -> T {
    let _turn = wait_turn(TRANSPARENCY);
    let off = RegValue::dword(0);
    // Sin valor, Windows las da por encendidas.
    let lend = matches!(read(PERSONALIZE, TRANSPARENCY), Ok(Some(v)) if v == off)
        && write(PERSONALIZE, TRANSPARENCY, Some(&RegValue::dword(1))).is_ok();
    let result = f();
    if lend {
        let _ = write(PERSONALIZE, TRANSPARENCY, Some(&off));
    }
    result
}

/// Lee un valor de `HKEY_CURRENT_USER`. `None` significa que no existe.
pub fn read_registry(key: &str, name: &str) -> io::Result<Option<RegValue>> {
    let _turn = wait_turn(name);
    read(key, name)
}

fn read(key: &str, name: &str) -> io::Result<Option<RegValue>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let flags = RRF_RT_ANY | RRF_NOEXPAND;
    let mut kind = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    // SAFETY: sin búfer de destino, Windows solo devuelve el tipo y el tamaño.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            flags,
            Some(&mut kind),
            None,
            Some(&mut len),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(status)?;

    let mut data = vec![0u8; len as usize];
    // SAFETY: `len` es el tamaño real del búfer; si no bastara, daría error.
    check(unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            flags,
            Some(&mut kind),
            Some(data.as_mut_ptr().cast()),
            Some(&mut len),
        )
    })?;
    data.truncate(len as usize);
    Ok(Some(RegValue { kind: kind.0, data }))
}

/// Escribe un valor en `HKEY_CURRENT_USER`, o lo borra si es `None`.
pub fn write_registry(key: &str, name: &str, value: Option<&RegValue>) -> io::Result<()> {
    let _turn = wait_turn(name);
    write(key, name, value)
}

fn write(key: &str, name: &str, value: Option<&RegValue>) -> io::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: el puntero y la longitud describen el mismo `Vec`.
    let status = unsafe {
        match value {
            Some(v) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                v.kind,
                Some(v.data.as_ptr().cast()),
                v.data.len() as u32,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name),
        }
    };
    if value.is_none() && status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status)
}

fn check(status: WIN32_ERROR) -> io::Result<()> {
    Ok(status.ok()?)
}

/// Escribir en el Registro no redibuja nada: hay que avisar a las ventanas para que
/// vuelvan a leer los colores.
pub fn announce_colors() {
    // SAFETY: el texto es estático. Las ventanas colgadas se saltan.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}

const WALLPAPERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";
/// Windows keeps the last five backgrounds to offer them again in its settings.
const RECENT: std::ops::Range<usize> = 0..5;

/// Takes the images in that folder out of Windows' list of recent backgrounds.
pub fn forget_wallpapers(folder: &Path) -> io::Result<()> {
    let name = |i| format!("BackgroundHistoryPath{i}");
    let mut kept = Vec::new();
    let mut found = false;
    for i in RECENT {
        let Some(value) = read_registry(WALLPAPERS, &name(i))? else {
            continue;
        };
        if is_inside(&value.text(), folder) {
            found = true;
        } else {
            kept.push(value);
        }
    }
    if !found {
        return Ok(());
    }
    // The rest move up, so that no gap is left in the list.
    for i in RECENT {
        write_registry(WALLPAPERS, &name(i), kept.get(i))?;
    }
    Ok(())
}

/// Windows paths ignore case, and it writes the ones in that list in lowercase.
fn is_inside(file: &str, folder: &Path) -> bool {
    let folder = folder.to_string_lossy().to_lowercase();
    file.to_lowercase()
        .strip_prefix(&folder)
        .is_some_and(|rest| rest.starts_with('\\'))
}

/// El fondo es una presentación o Contenido destacado. Solo sabemos reponer la
/// imagen que se ve ahora, no ese modo.
pub fn wallpaper_rotates() -> bool {
    let kind = read_registry(WALLPAPERS, "BackgroundType").ok().flatten();
    [2, 3]
        .map(RegValue::dword)
        .iter()
        .any(|v| kind.as_ref() == Some(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_images_of_that_theme_are_forgotten() {
        let folder = Path::new(r"C:\Datos\themes\faro");
        assert!(is_inside(r"c:\datos\themes\faro\foto.png", folder));
        assert!(!is_inside(r"c:\datos\themes\faro-rojo\foto.png", folder));
        assert!(!is_inside(r"c:\windows\web\img.jpg", folder));
        assert!(!is_inside("", folder));
    }

    #[test]
    fn registry_text_stops_at_its_zero() {
        let data = "ñu\0x".encode_utf16().flat_map(u16::to_le_bytes);
        let value = RegValue {
            kind: 1,
            data: data.collect(),
        };
        assert_eq!(value.text(), "ñu");
        assert_eq!(RegValue::string("año").text(), "año");
    }
}
