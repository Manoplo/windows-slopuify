//! El escritorio de Windows: su fondo y los iconos que el usuario tiene en él.
//!
//! Los iconos son una lista dentro de una vista transparente, y el fondo se pinta detrás.
//! Lo que se mete justo debajo de la vista queda entre los dos, y los iconos siguen
//! siendo los de siempre: se abren, se arrastran y tienen su menú.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::WindowsAndMessaging::*,
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::system::{RegValue, read_registry};

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

struct Desktop {
    /// La ventana que lo contiene todo, y dentro de ella la vista de los iconos.
    root: HWND,
    view: HWND,
}

fn find() -> Result<Desktop> {
    let name = w!("SHELLDLL_DefView");
    // SAFETY: textos estáticos.
    unsafe {
        let root = FindWindowW(w!("Progman"), None)?;
        let view = FindWindowExW(Some(root), None, name, PCWSTR::null())?;
        Ok(Desktop { root, view })
    }
}

/// Pide al Explorador que pinte el fondo aparte de los iconos. Es lo que hacen todos los
/// fondos animados; Windows lo mantiene así, sin que se note, hasta reiniciar.
fn split(desktop: &Desktop) -> Result<()> {
    const SPLIT: u32 = 0x052C;
    // SAFETY: textos estáticos; si el Explorador no contesta, se sigue.
    unsafe {
        let wallpaper =
            || FindWindowExW(Some(desktop.root), None, w!("WorkerW"), PCWSTR::null()).map(|_| ());
        if wallpaper().is_err() {
            let how = SMTO_ABORTIFHUNG;
            SendMessageTimeoutW(desktop.root, SPLIT, WPARAM(0xD), LPARAM(1), how, 1000, None);
        }
        wallpaper()
    }
}

/// Si esa ventana sigue justo debajo de los iconos. Al cambiar el fondo, el Explorador
/// puede poner el suyo por medio.
pub fn is_behind_icons(window: HWND) -> bool {
    // SAFETY: consulta de solo lectura.
    find().is_ok_and(|d| unsafe { GetWindow(d.view, GW_HWNDNEXT) }.is_ok_and(|w| w == window))
}

/// Coloca una ventana nuestra detrás de los iconos, ocupando esa zona de la pantalla.
/// Falla si el Explorador no está o si su vista no es transparente (antes de Windows 11
/// 24H2): entonces no se vería.
pub fn put_behind_icons(window: HWND, area: RECT) -> Result<()> {
    let desktop = find()?;
    // SAFETY: `window` es de este hilo; las demás, si caducan, solo hacen fallar.
    unsafe {
        let ex = GetWindowLongPtrW(desktop.view, GWL_EXSTYLE) as u32;
        if ex & WS_EX_LAYERED.0 == 0 {
            return Err(Error::empty());
        }
        split(&desktop)?;
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        SetWindowLongPtrW(
            window,
            GWL_STYLE,
            ((style & !WS_POPUP.0) | WS_CHILD.0) as isize,
        );
        if let Err(e) = SetParent(window, Some(desktop.root)) {
            SetWindowLongPtrW(window, GWL_STYLE, style as isize);
            return Err(e);
        }
        let mut at = POINT {
            x: area.left,
            y: area.top,
        };
        let _ = ScreenToClient(desktop.root, &mut at);
        SetWindowPos(
            window,
            Some(desktop.view),
            at.x,
            at.y,
            area.right - area.left,
            area.bottom - area.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

/// Lo contrario: vuelve a ser una ventana suelta, que tapa los iconos.
pub fn take_out(window: HWND, area: RECT) -> Result<()> {
    // SAFETY: `window` es de este hilo.
    unsafe {
        SetParent(window, None)?;
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        SetWindowLongPtrW(
            window,
            GWL_STYLE,
            ((style & !WS_CHILD.0) | WS_POPUP.0) as isize,
        );
        SetWindowPos(
            window,
            Some(HWND_BOTTOM),
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

/// Enseña u oculta los iconos, sin cambiar la opción del usuario en Windows: si él los
/// tiene ocultos, siguen ocultos.
pub fn show_icons(show: bool) {
    let hidden = read_registry(ADVANCED, "HideIcons").ok().flatten();
    if hidden == Some(RegValue::dword(1)) {
        return;
    }
    let Ok(desktop) = find() else { return };
    // SAFETY: textos estáticos; un hwnd caducado solo hace fallar la llamada.
    unsafe {
        let list = FindWindowExW(
            Some(desktop.view),
            None,
            w!("SysListView32"),
            PCWSTR::null(),
        );
        if let Ok(list) = list
            && IsWindowVisible(list).as_bool() != show
        {
            let _ = ShowWindowAsync(list, if show { SW_SHOWNA } else { SW_HIDE });
        }
    }
}
