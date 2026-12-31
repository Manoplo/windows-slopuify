//! Coordinación entre procesos: el guardián que limpia si la app muere y los avisos
//! de la CLI a la app abierta.

use std::{
    fs, io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, UNIX_EPOCH},
};

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, HWND, LPARAM,
            SetHandleInformation, WAIT_TIMEOUT, WPARAM,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            DataExchange::COPYDATASTRUCT,
            Threading::*,
        },
        UI::WindowsAndMessaging::{
            FindWindowW, GetPropW, GetWindowThreadProcessId, PostMessageW, RemovePropW,
            SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, WM_APP, WM_CLOSE, WM_COPYDATA,
        },
    },
    core::{PCWSTR, w},
};

use crate::{
    desktop, settings, snapshot, startup,
    system::{self, data_file},
    taskbar, themes,
};

const FLAG: &str = "--guardian";
/// Ventana invisible de la app que recibe los avisos.
pub const CLASS: PCWSTR = w!("SlopuifyEscena");
const TITLE: PCWSTR = w!("Slopuify control");
const TEST_TITLE: PCWSTR = w!("Slopuify control de prueba");
/// La ventana con los temas.
pub const PANEL_CLASS: PCWSTR = w!("SlopuifyPanel");
/// Marca de un `WM_COPYDATA` que lleva la ruta de un tema.
pub const OPEN_THEME: usize = 0x510B;
/// Qué tema está puesto. Solo vale mientras la escena está abierta.
const CURRENT: &str = "current-theme.txt";
/// The text of the last error shown, whole.
pub const LAST_ERROR: &str = "last-error.txt";
/// La lista de apps del dock ha cambiado.
pub const WM_RELOAD: u32 = WM_APP + 4;
/// Los ajustes del tema puesto han cambiado.
pub const WM_SETTINGS: u32 = WM_APP + 5;
/// La papelera se ha llenado o vaciado.
pub const WM_BIN: u32 = WM_APP + 6;
/// Marca en la ventana de la escena mientras pone un tema. Si la escena muere, se va con
/// ella: nadie se queda esperando.
const BUSY: PCWSTR = w!("SlopuifyBusy");
/// Marca con la versión del programa que abrió la ventana.
const BUILD: PCWSTR = w!("SlopuifyBuild");
/// Lo que se espera a que la escena salga por las buenas.
const GOODBYE: Duration = Duration::from_secs(8);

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
        desktop::show_icons(true);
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

fn kill(pid: u32) -> bool {
    // SAFETY: es nuestra propia escena; el handle se cierra siempre.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
        }
    }
    wait(pid, 2000)
}

/// Las pruebas fuera de pantalla no se mezclan con la escena de verdad.
pub fn title() -> PCWSTR {
    if is_test() { TEST_TITLE } else { TITLE }
}

/// Test runs stay off the screen and change nothing in Windows.
pub fn is_test() -> bool {
    std::env::var_os("ESCENA_PRUEBA").is_some()
}

/// Whether a scene is open.
pub fn is_open() -> bool {
    app().is_some()
}

fn app() -> Option<HWND> {
    // SAFETY: textos estáticos.
    unsafe { FindWindowW(CLASS, title()) }.ok()
}

/// El programa que abre ventanas. La CLI es otro y no sabe montar una escena: es el que
/// tiene al lado.
pub fn app_exe() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if exe.file_stem().is_some_and(|n| n == "slop") {
        return Ok(exe.with_file_name("slopuify.exe"));
    }
    Ok(exe)
}

/// El `.exe` tal como está ahora en el disco: cambia al actualizarlo.
fn build() -> Option<usize> {
    let file = fs::metadata(app_exe().ok()?).ok()?;
    let since = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    // Impar: la marca no puede ser cero.
    Some((since.as_nanos() as usize ^ file.len() as usize) | 1)
}

/// Apunta en la ventana de qué versión es. Hay que llamarla nada más arrancar.
pub fn mark_build(window: HWND) {
    if let Some(build) = build() {
        // SAFETY: la marca es un número; nadie la usa como puntero.
        let _ = unsafe { SetPropW(window, BUILD, Some(HANDLE(build as _))) };
    }
}

/// Si la abrió otra versión del programa. Las de antes de esta marca también cuentan.
pub fn is_outdated(window: HWND) -> bool {
    // SAFETY: consulta de solo lectura.
    let mark = unsafe { GetPropW(window, BUILD) };
    build().is_some_and(|now| now != mark.0 as usize)
}

/// Cierra una escena de otra versión: no entendería los temas de esta.
fn retire_outdated() -> Result<(), String> {
    if !app().is_some_and(is_outdated) {
        return Ok(());
    }
    if !close_app() {
        return Err("la versión anterior sigue abierta y no se cierra; reinicia la sesión".into());
    }
    // Si ha habido que terminarla, no le ha dado tiempo a dejarlo todo en su sitio.
    if taskbar::is_pending() || snapshot::is_active() {
        restore_windows()?;
    }
    Ok(())
}

/// Pide a la app que relea el dock. `false` si no está abierta.
pub fn reload_dock() -> bool {
    // SAFETY: un hwnd caducado solo hace fallar la llamada.
    app().is_some_and(|w| unsafe { PostMessageW(Some(w), WM_RELOAD, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Avisa a la escena de que mire cómo está la papelera.
pub fn bin_changed() {
    if let Some(window) = app() {
        // SAFETY: un hwnd caducado solo hace fallar la llamada.
        let _ = unsafe { PostMessageW(Some(window), WM_BIN, WPARAM(0), LPARAM(0)) };
    }
}

/// Pone un tema: en la escena abierta o, si no la hay, abriendo una.
pub fn open_theme(file: &Path) -> Result<(), String> {
    retire_outdated()?;
    let Some(window) = app() else {
        return start_scene(file).map_err(|e| format!("no se pudo abrir la escena: {e}"));
    };
    let path: Vec<u16> = file.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT {
        dwData: OPEN_THEME,
        cbData: size_of_val(path.as_slice()) as u32,
        lpData: path.as_ptr() as *mut _,
    };
    // SAFETY: Windows copia `data` y `path`, que viven durante toda la llamada.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        )
    };
    if sent.0 == 0 {
        return Err("la escena no responde; prueba a restaurar Windows".into());
    }
    Ok(())
}

/// Abre la escena desligada de quien la pide: si ha sido un agente desde su terminal, tiene
/// que seguir ahí cuando este acabe, y no tenerlo esperando.
fn start_scene(file: &Path) -> io::Result<()> {
    let exe = app_exe()?;
    // SAFETY: solo se evita que el proceso nuevo herede la salida de este.
    unsafe {
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if let Ok(handle) = GetStdHandle(which) {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    let start = |flags: PROCESS_CREATION_FLAGS| {
        Command::new(&exe)
            .arg(file)
            .current_dir(exe.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags.0)
            .spawn()
            .map(|_| ())
    };
    // Algunas terminales no dejan salir de su grupo de procesos.
    start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(PROCESS_CREATION_FLAGS(0)))
}

/// La escena avisa de que está poniendo un tema, hasta que Windows tiene sus colores.
pub fn set_busy(window: HWND, busy: bool) {
    // SAFETY: la marca solo tiene que ser distinta de cero; nadie la usa como puntero.
    unsafe {
        let _ = match busy {
            true => SetPropW(window, BUSY, Some(HANDLE(window.0))),
            false => RemovePropW(window, BUSY).map(|_| ()),
        };
    }
}

/// Si la escena está todavía poniendo un tema.
pub fn is_busy() -> bool {
    // SAFETY: consulta de solo lectura.
    app().is_some_and(|w| !unsafe { GetPropW(w, BUSY) }.is_invalid())
}

/// Avisa a la escena, si es ese el tema que enseña, de que relea sus ajustes.
pub fn settings_changed(theme: &Path) {
    if current_theme().as_deref() == Some(theme)
        && let Some(window) = app()
    {
        // SAFETY: un hwnd caducado solo hace fallar la llamada.
        let _ = unsafe { PostMessageW(Some(window), WM_SETTINGS, WPARAM(0), LPARAM(0)) };
    }
}

/// La escena apunta aquí lo que enseña; `None` mientras no enseña nada.
pub fn set_current_theme(file: Option<&Path>) {
    let Ok(note) = data_file(CURRENT) else { return };
    // Si falla, el panel no marca cuál está puesto; nada más depende de ello.
    let _ = match file {
        Some(file) => fs::write(note, file.to_string_lossy().as_bytes()),
        None => fs::remove_file(note),
    };
}

/// El tema puesto ahora mismo, si hay una escena abierta.
pub fn current_theme() -> Option<PathBuf> {
    app()?;
    last_theme()
}

/// The last theme that was on, even if its scene is gone.
pub fn last_theme() -> Option<PathBuf> {
    let path = fs::read_to_string(data_file(CURRENT).ok()?).ok()?;
    Some(path.into())
}

/// Si hay algo de un tema que deshacer, aunque la escena muriera de golpe.
pub fn is_themed() -> bool {
    app().is_some() || taskbar::is_pending() || snapshot::is_active()
}

/// Cierra la escena y deja Windows como estaba.
pub fn restore_windows() -> Result<String, String> {
    startup::disable();
    let closed = close_app();
    let pending = taskbar::is_pending();
    // Siempre: aunque no conste nada, que la barra quede a la vista.
    desktop::show_icons(true);
    taskbar::restore()?;
    if snapshot::is_active() || !(closed || pending) {
        match snapshot::restore() {
            // El guardián puede haberse adelantado si la escena ha muerto de golpe.
            Err(_) if closed && !snapshot::is_active() => {}
            result => return result,
        }
    }
    Ok("restaurado: Windows está como antes del tema".into())
}

/// Deletes a theme the user created and everything it left behind: its folder, what the person
/// changed in it, the note of the current theme, the last error if it was about it, and its
/// images in Windows' recent backgrounds. If it is on, Windows is restored first.
pub fn remove_theme(file: &Path) -> Result<(), String> {
    let file = &std::path::absolute(file).map_err(|e| e.to_string())?;
    let folder = themes::own_folder(file).ok_or_else(|| {
        let name = themes::folder(file);
        format!("«{name}» viene con Slopuify o no está en su carpeta de temas: no se borra")
    })?;
    let mentions = |note: &Path| {
        fs::read_to_string(note).is_ok_and(|text| {
            let folder = folder.to_string_lossy().to_lowercase();
            text.to_lowercase().contains(&format!("{folder}\\"))
        })
    };
    let current = data_file(CURRENT)?;
    // The note outlives a scene that died suddenly, and Windows would still be themed.
    if mentions(&current) && is_themed() {
        restore_windows()?;
    }
    // A failure here leaves the theme whole: it can be tried again.
    fs::remove_dir_all(&folder)
        .map_err(|e| format!("no se pudo borrar {}: {e}", folder.display()))?;
    settings::save(file, &settings::Settings::default())?;
    for note in [current, data_file(LAST_ERROR)?] {
        if mentions(&note) {
            fs::remove_file(&note)
                .map_err(|e| format!("no se pudo borrar {}: {e}", note.display()))?;
        }
    }
    system::forget_wallpapers(&folder)
        .map_err(|e| format!("borrado, pero sigue entre los fondos recientes de Windows: {e}"))
}

/// Abre el panel o, si ya lo está, lo trae al frente.
pub fn open_panel() -> io::Result<()> {
    Command::new(std::env::current_exe()?).spawn().map(|_| ())
}

/// Cierra la app, que restaura Windows al salir. Si no responde, la termina: su guardián
/// hace lo que ella no ha podido. `true` si estaba abierta y ha salido.
pub fn close_app() -> bool {
    let Some(window) = app() else { return false };
    let mut pid = 0;
    // SAFETY: `pid` es local; un hwnd caducado solo hace fallar la llamada.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    wait(pid, GOODBYE.as_millis() as u32) || kill(pid)
}
