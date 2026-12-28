//! Esconde la barra de tareas mientras Slopuify la sustituye, y la devuelve.
//!
//! No se modifica Windows: se ocultan sus ventanas y se activa «ocultar
//! automáticamente» para que dejen de reservar hueco. Lo que había se apunta antes en
//! `taskbar.json`; mientras ese archivo exista, hay algo que devolver.

use std::{
    fs,
    thread::sleep,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

use crate::{session, system::data_file};

const FILE: &str = "taskbar.json";

#[derive(Serialize, Deserialize)]
struct Saved {
    /// Proceso que la escondió. Si ya no existe, hay que devolverla.
    owner: u32,
    /// Ajuste de «ocultar automáticamente» que tenía el usuario.
    state: u32,
}

/// Esconde la barra. El guardián arranca antes, por si nos cierran de golpe.
pub fn hide() -> Result<(), String> {
    if let Some(saved) = read() {
        if saved.owner != std::process::id() && session::is_alive(saved.owner) {
            return Err("Slopuify ya está sustituyendo la barra de tareas".into());
        }
        restore()?;
    }
    let state = get_state();
    let saved = Saved {
        owner: std::process::id(),
        state,
    };
    let json = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
    fs::write(data_file(FILE)?, json).map_err(|e| format!("no se pudo guardar la barra: {e}"))?;
    if let Err(e) = session::spawn_guardian() {
        let _ = fs::remove_file(data_file(FILE)?);
        return Err(format!("no se pudo proteger la barra de tareas: {e}"));
    }
    if state & ABS_AUTOHIDE == 0 {
        set_state(state | ABS_AUTOHIDE);
    }
    conceal();
    Ok(())
}

/// Vuelve a ocultarla si Windows la ha sacado por su cuenta. Barato: se llama a menudo.
pub fn conceal() {
    for bar in bars() {
        // SAFETY: un hwnd caducado solo hace fallar la llamada.
        unsafe {
            if IsWindowVisible(bar).as_bool() {
                let _ = ShowWindowAsync(bar, SW_HIDE);
            }
        }
    }
}

/// Enseña la barra original un momento, por ejemplo para los iconos de la bandeja.
pub fn peek() {
    reveal();
    // SAFETY: con el foco puesto, una barra que se oculta sola se queda a la vista.
    unsafe {
        if let Ok(bar) = FindWindowW(w!("Shell_TrayWnd"), None) {
            let _ = SetForegroundWindow(bar);
        }
    }
}

/// Deja la barra como estaba. Sin nada apuntado, solo se asegura de que se vea.
pub fn restore() -> Result<(), String> {
    let saved = read();
    reveal();
    if let Some(saved) = &saved
        && get_state() != saved.state
    {
        set_state(saved.state);
    }
    let start = Instant::now();
    // SAFETY: consulta de solo lectura.
    while bars()
        .iter()
        .any(|b| !unsafe { IsWindowVisible(*b) }.as_bool())
    {
        if start.elapsed() > Duration::from_secs(2) {
            return Err("la barra de tareas no ha vuelto; ejecuta `slop restore`".into());
        }
        sleep(Duration::from_millis(30));
    }
    let _ = fs::remove_file(data_file(FILE)?);
    Ok(())
}

/// Si la barra sigue escondida por ese proceso.
pub fn hidden_by(pid: u32) -> bool {
    read().is_some_and(|s| s.owner == pid)
}

/// Si hay una barra pendiente de devolver.
pub fn is_pending() -> bool {
    data_file(FILE).is_ok_and(|f| f.exists())
}

fn read() -> Option<Saved> {
    serde_json::from_str(&fs::read_to_string(data_file(FILE).ok()?).ok()?).ok()
}

fn reveal() {
    for bar in bars() {
        // SAFETY: un hwnd caducado solo hace fallar la llamada.
        unsafe {
            let _ = ShowWindowAsync(bar, SW_SHOWNA);
        }
    }
}

/// La barra principal y las de los demás monitores.
fn bars() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        // SAFETY: textos estáticos; la búsqueda termina al no encontrar más.
        while let Ok(bar) = unsafe { FindWindowExW(None, last, class, PCWSTR::null()) } {
            found.push(bar);
            last = Some(bar);
        }
    }
    found
}

fn data() -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        // SAFETY: texto estático.
        hWnd: unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default(),
        ..Default::default()
    }
}

fn get_state() -> u32 {
    // SAFETY: `data` está completo.
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data()) as u32 }
}

fn set_state(state: u32) {
    let mut data = data();
    data.lParam = LPARAM(state as isize);
    // SAFETY: `data` está completo.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}
