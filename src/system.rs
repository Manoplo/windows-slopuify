//! Lectura y escritura del fondo de escritorio con la API oficial de Windows.
//!
//! No tocamos el Registro a mano: `SPIF_UPDATEINIFILE` hace que Windows guarde el
//! cambio como lo haría su propio panel de configuración.

use std::{io, mem::size_of};

use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

const BUFFER_CHARS: usize = 1024;

fn to_io(e: windows::core::Error) -> io::Error {
    io::Error::other(e.to_string())
}

/// Ruta del fondo actual. Vacía si no hay imagen (color sólido).
pub fn current_wallpaper() -> io::Result<String> {
    let mut buffer = [0u16; BUFFER_CHARS];
    // SAFETY: Windows escribe como mucho `BUFFER_CHARS` caracteres en el búfer.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            BUFFER_CHARS as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(to_io)?;
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(BUFFER_CHARS);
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
        )
    }
    .map_err(to_io)
}

// El tamaño del búfer debe coincidir con el tipo que espera la API.
const _: () = assert!(size_of::<u16>() == 2);
