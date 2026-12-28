// Sin consola: en Windows, un .exe es "de consola" salvo que se indique lo contrario.
#![windows_subsystem = "windows"]

use std::{error::Error, path::Path};

use slopuify::{glass::Glass, snapshot, theme::Theme, titlebars};
use windows::{
    Win32::UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, MB_ICONERROR, MB_OK, MSG, MessageBoxW, TranslateMessage,
        },
    },
    core::{HSTRING, w},
};

fn main() {
    if let Err(error) = run() {
        // Sin consola no hay stderr visible: los errores se enseñan en un mensaje.
        // SAFETY: el HSTRING vive hasta que termina la llamada.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(error.to_string()),
                w!("Slopuify"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // `slopuify.exe` usa el tema incluido; `slopuify.exe mi-tema.json`, ese archivo.
    let theme = match std::env::args_os().nth(1) {
        Some(path) => Theme::load(Path::new(&path))?,
        None => Theme::builtin()?,
    };

    // Trabajamos en píxeles reales; si no, Windows estira la imagen y sale borrosa.
    // SAFETY: se llama antes de crear ninguna ventana.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };

    let _glass = Glass::show(&theme.dock)?;

    // Si hay un tema aplicado, seguimos pintando las ventanas que se abran.
    let _watcher = titlebars::Watcher::start();
    titlebars::set_active(snapshot::active_title_bar());

    // El event loop. GetMessageW duerme hasta que pasa algo: en reposo no gasta CPU.
    let mut msg = MSG::default();
    // SAFETY: `msg` es válido durante todo el bucle.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
