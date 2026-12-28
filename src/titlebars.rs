//! Barras de título y bordes de las ventanas de otras apps.
//!
//! Windows permite dar color a una ventana ajena, pero solo a las que ya existen.
//! Por eso `slopuify.exe` se queda escuchando y pinta las nuevas al aparecer.

use std::cell::Cell;

use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, WPARAM},
        Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR,
            DwmSetWindowAttribute,
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, w},
};

use crate::{
    glass,
    theme::{Rgb, TitleBar},
};

/// Mensaje de la CLI a la app: 1 = hay un tema activo, reléelo; 0 = deja de pintar.
pub const WM_THEME_CHANGED: u32 = WM_APP + 1;

/// Marca que dejamos en cada ventana pintada, para despintar solo esas.
const PAINTED: PCWSTR = w!("SlopuifyPainted");

thread_local! {
    static ACTIVE: Cell<Option<TitleBar>> = const { Cell::new(None) };
}

/// Pinta todas las ventanas abiertas y devuelve cuántas.
pub fn paint_all(bar: &TitleBar) -> usize {
    top_level_windows()
        .into_iter()
        .filter(|&hwnd| has_title_bar(hwnd) && paint(hwnd, bar))
        .count()
}

/// Devuelve al color por defecto las ventanas que pintamos, y solo esas.
pub fn reset_all() -> usize {
    let default = COLORREF(DWMWA_COLOR_DEFAULT);
    top_level_windows()
        .into_iter()
        // SAFETY: si la ventana ya no existe, las llamadas fallan sin más.
        .filter(|&hwnd| unsafe {
            !GetPropW(hwnd, PAINTED).is_invalid()
                && set_colors(hwnd, default, default, default)
                && RemovePropW(hwnd, PAINTED).is_ok()
        })
        .count()
}

/// Avisa a `slopuify.exe`, si está abierto. Devuelve si lo estaba.
pub fn notify_app(active: bool) -> bool {
    // SAFETY: el nombre de clase es estático y una ventana cerrada solo da error.
    unsafe {
        let Ok(hwnd) = FindWindowW(glass::WINDOW_CLASS, None) else {
            return false;
        };
        SendMessageTimeoutW(
            hwnd,
            WM_THEME_CHANGED,
            WPARAM(active as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
    true
}

/// Cambia lo que pinta la app. `None` deja de pintar.
pub fn set_active(bar: Option<TitleBar>) {
    ACTIVE.set(bar);
    if let Some(bar) = bar {
        paint_all(&bar);
    }
}

/// Vigila las ventanas nuevas mientras exista.
pub struct Watcher([HWINEVENTHOOK; 2]);

impl Watcher {
    pub fn start() -> Self {
        // Las apps de la Store no "aparecen": se crean ocultas y luego se destapan.
        Self([EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED].map(|event| {
            // SAFETY: `on_event` tiene la firma esperada. OUTOFCONTEXT hace que
            // Windows nos llame en nuestro proceso: no se inyecta nada en otros.
            unsafe {
                SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            }
        }))
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        for hook in self.0 {
            // SAFETY: cada hook se quita una sola vez, en el hilo que lo creó.
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // Los botones, menús y demás piezas internas también generan eventos.
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    if let Some(bar) = ACTIVE.get()
        && has_title_bar(hwnd)
    {
        paint(hwnd, &bar);
    }
}

fn paint(hwnd: HWND, bar: &TitleBar) -> bool {
    // SAFETY: la marca solo tiene que ser distinta de cero; nadie la usa como puntero. Las ventanas de
    // administrador rechazan la marca y se quedan como están.
    unsafe {
        SetPropW(hwnd, PAINTED, Some(HANDLE(hwnd.0))).is_ok()
            && set_colors(
                hwnd,
                colorref(bar.background),
                colorref(bar.text),
                colorref(bar.border),
            )
    }
}

fn set_colors(hwnd: HWND, background: COLORREF, text: COLORREF, border: COLORREF) -> bool {
    [
        (DWMWA_CAPTION_COLOR, background),
        (DWMWA_TEXT_COLOR, text),
        (DWMWA_BORDER_COLOR, border),
    ]
    .iter()
    // SAFETY: el puntero y el tamaño describen el mismo COLORREF.
    .all(|(attribute, color)| unsafe {
        DwmSetWindowAttribute(
            hwnd,
            *attribute,
            (color as *const COLORREF).cast(),
            size_of::<COLORREF>() as u32,
        )
        .is_ok()
    })
}

fn colorref(c: Rgb) -> COLORREF {
    COLORREF(u32::from_be_bytes([0, c.b, c.g, c.r]))
}

fn has_title_bar(hwnd: HWND) -> bool {
    // SAFETY: solo se consultan datos; un hwnd caducado devuelve ceros.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        IsWindowVisible(hwnd).as_bool()
            && GetAncestor(hwnd, GA_ROOT) == hwnd
            && style & WS_CAPTION.0 == WS_CAPTION.0
            && extended & WS_EX_TOOLWINDOW.0 == 0
    }
}

fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` es el Vec de abajo, vivo mientras dura EnumWindows.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: EnumWindows llama a `collect` antes de volver, nunca después.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut windows as isize));
    }
    windows
}
