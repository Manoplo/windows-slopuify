//! Apagar, reiniciar y demás. Hace falta cuando el dock va sin Inicio.

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND},
        Security::{
            AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
            TOKEN_QUERY,
        },
        System::{
            Power::SetSuspendState,
            Shutdown::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, MF_SEPARATOR, MF_STRING},
    },
    core::{HSTRING, Result},
};

use super::{complain, popup, ui::offscreen};

#[derive(Clone, Copy, Debug)]
enum Action {
    Lock,
    SignOut,
    Sleep,
    Restart,
    ShutDown,
}

/// En el orden del menú; `None` es una línea.
const MENU: [Option<(&str, Action)>; 6] = [
    Some(("Bloquear", Action::Lock)),
    Some(("Cerrar sesión", Action::SignOut)),
    None,
    Some(("Suspender", Action::Sleep)),
    Some(("Reiniciar", Action::Restart)),
    Some(("Apagar", Action::ShutDown)),
];

/// Enseña las opciones y hace la elegida.
pub fn menu(owner: HWND) {
    // SAFETY: `popup` destruye el menú; los textos se copian al añadirlos.
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (i, entry) in MENU.iter().enumerate() {
            let _ = match entry {
                Some((name, _)) => AppendMenuW(menu, MF_STRING, i + 1, &HSTRING::from(*name)),
                None => AppendMenuW(menu, MF_SEPARATOR, 0, None),
            };
        }
        popup(owner, menu)
    };
    let Some(Some((name, action))) = picked.checked_sub(1).and_then(|i| MENU.get(i)) else {
        return;
    };
    if offscreen() {
        eprintln!("prueba: {action:?}");
        return;
    }
    if let Err(e) = run(*action) {
        complain(Some(owner), &format!("{name}: {e}"));
    }
}

/// Nunca se fuerza: una app con algo sin guardar puede parar el apagado, como en Inicio.
fn run(action: Action) -> Result<()> {
    let why = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    // SAFETY: llamadas sin punteros propios.
    unsafe {
        match action {
            Action::Lock => LockWorkStation(),
            Action::SignOut => ExitWindowsEx(EWX_LOGOFF, why),
            Action::Sleep => {
                allow()?;
                match SetSuspendState(0, 0, 0) {
                    0 => Err(windows::core::Error::from_thread()),
                    _ => Ok(()),
                }
            }
            Action::Restart => {
                allow()?;
                ExitWindowsEx(EWX_REBOOT, why)
            }
            // Híbrido: el mismo apagado que hace Inicio, con arranque rápido si está activo.
            Action::ShutDown => {
                allow()?;
                ExitWindowsEx(EWX_POWEROFF | EWX_HYBRID_SHUTDOWN, why)
            }
        }
    }
}

/// Todo usuario puede apagar, pero cada programa tiene que pedirlo antes.
fn allow() -> Result<()> {
    // SAFETY: punteros a variables locales; el token se cierra siempre.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let mut wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Attributes: SE_PRIVILEGE_ENABLED,
                ..Default::default()
            }],
        };
        let result = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut wanted.Privileges[0].Luid)
            .and_then(|()| AdjustTokenPrivileges(token, false, Some(&wanted), 0, None, None));
        let _ = CloseHandle(token);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solo pide el permiso; no apaga nada.
    #[test]
    fn may_ask_to_shut_down() {
        allow().unwrap();
        // Windows no da error si lo niega: lo deja apuntado aparte.
        // SAFETY: sin parámetros.
        let denied = unsafe { windows::Win32::Foundation::GetLastError() };
        assert_eq!(denied, windows::Win32::Foundation::ERROR_SUCCESS);
    }
}
