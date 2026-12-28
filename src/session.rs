//! Coordinación entre procesos: el guardián que limpia si la app muere y los avisos
//! de la CLI a la app abierta.

use std::{io, os::windows::process::CommandExt, process::Command, time::Duration};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, WAIT_TIMEOUT, WPARAM},
        System::Threading::*,
        UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_APP, WM_CLOSE,
        },
    },
    core::{PCWSTR, w},
};

use crate::{snapshot, taskbar};

const FLAG: &str = "--guardian";
/// Ventana invisible de la app que recibe los avisos.
pub const CLASS: PCWSTR = w!("SlopuifyEscena");
pub const TITLE: PCWSTR = w!("Slopuify control");
/// La lista de apps del dock ha cambiado.
pub const WM_RELOAD: u32 = WM_APP + 4;

/// Arranca otra copia de este programa que espera a que muera la actual.
pub fn spawn_guardian() -> io::Result<()> {
    // Sin consola: así tampoco la cierra un Ctrl+C.
    Command::new(std::env::current_exe()?)
        .args([FLAG, &std::process::id().to_string()])
        .creation_flags(DETACHED_PROCESS.0)
        .spawn()?;
    Ok(())
}

/// Primera línea de cada `main`: si este proceso es el guardián, hace su trabajo y
/// devuelve `true`.
pub fn ran_as_guardian() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(FLAG) {
        return false;
    }
    let Some(pid) = args.next().and_then(|p| p.parse().ok()) else {
        return true;
    };
    wait(pid, INFINITE);
    // Tras un cierre normal ya no queda nada apuntado y no hay nada que hacer.
    if taskbar::hidden_by(pid) {
        let _ = taskbar::restore();
        if snapshot::is_active() {
            let _ = snapshot::restore();
        }
    }
    true
}

pub fn is_alive(pid: u32) -> bool {
    !wait(pid, 0)
}

/// Espera a que termine un proceso. `true` si ha terminado o no existe.
fn wait(pid: u32, millis: u32) -> bool {
    // SAFETY: el handle se cierra siempre tras usarlo.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return true;
        };
        let result = WaitForSingleObject(process, millis);
        let _ = CloseHandle(process);
        result != WAIT_TIMEOUT
    }
}

fn app() -> Option<HWND> {
    // SAFETY: textos estáticos.
    unsafe { FindWindowW(CLASS, TITLE) }.ok()
}

/// Pide a la app que relea el dock. `false` si no está abierta.
pub fn reload_dock() -> bool {
    // SAFETY: un hwnd caducado solo hace fallar la llamada.
    app().is_some_and(|w| unsafe { PostMessageW(Some(w), WM_RELOAD, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Cierra la app, que restaura Windows al salir. `true` si estaba abierta y ha salido.
pub fn close_app() -> bool {
    let Some(window) = app() else { return false };
    let mut pid = 0;
    // SAFETY: `pid` es local; un hwnd caducado solo hace fallar la llamada.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    wait(pid, Duration::from_secs(8).as_millis() as u32)
}
