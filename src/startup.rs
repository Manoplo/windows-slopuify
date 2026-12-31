//! Putting the theme back when the person signs in.
//!
//! Shutting down leaves Windows as it was, so something has to open the theme again: an entry in
//! the user's `Run` key. It exists while a theme is on, and goes away when the person quits or
//! restores Windows. They can also turn it off in Windows' own list of startup apps, and that
//! choice is kept apart: writing the entry again does not undo it.

use std::{
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant},
};

use windows::{
    Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible},
    core::w,
};

use crate::{
    session,
    system::{RegValue, write_registry},
    taskbar,
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What the person reads in the list of startup apps.
const NAME: &str = "Slopuify";
pub const FLAG: &str = "--startup";
/// If the taskbar is not there by then, it is not coming.
const PATIENCE: Duration = Duration::from_secs(60);

/// The theme is not in the command: Windows only takes 260 characters, and two paths may not fit.
fn command(exe: &Path) -> String {
    format!("\"{}\" {FLAG}", exe.display())
}

/// From now on, signing in puts back the theme that is on.
pub fn enable() {
    if session::is_test() {
        return;
    }
    // If it fails, only the next sign-in notices; the theme works all the same.
    if let Ok(exe) = session::app_exe() {
        let value = RegValue::string(&command(&exe));
        if let Err(e) = write_registry(RUN, NAME, Some(&value)) {
            eprintln!("inicio con Windows: {e}");
        }
    }
}

/// The person has gone back to their Windows: signing in no longer opens anything.
pub fn disable() {
    if session::is_test() {
        return;
    }
    if let Err(e) = write_registry(RUN, NAME, None) {
        eprintln!("inicio con Windows: {e}");
    }
}

/// The theme to put back when signing in, once Windows is ready for it. `None` if there is
/// nothing to do.
pub fn theme() -> Option<PathBuf> {
    if session::is_open() {
        return None;
    }
    let Some(file) = session::last_theme().filter(|f| f.is_file()) else {
        disable();
        return None;
    };
    if session::is_test() {
        return Some(file);
    }
    if crate::theme::Theme::load(&file).is_err() {
        // The scene will explain why, but not again at every sign-in.
        disable();
    }
    wait_for_taskbar();
    // If the shutdown was cut short, the note names a process from before the restart, and
    // another one may have its number now.
    if taskbar::is_pending() {
        let _ = taskbar::restore();
    }
    Some(file)
}

/// Without a taskbar, Windows gives no hint of whether the person hides it, and that is what is
/// saved to put it back.
fn wait_for_taskbar() {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        // SAFETY: read-only queries with static text.
        let ready = unsafe {
            FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|bar| IsWindowVisible(bar).as_bool())
        };
        if ready {
            return;
        }
        sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_spaces_stay_whole() {
        let exe = Path::new(r"C:\Mis programas\slopuify.exe");
        assert_eq!(command(exe), r#""C:\Mis programas\slopuify.exe" --startup"#);
    }

    /// `cargo test the_entry -- --ignored`
    #[test]
    #[ignore = "writes the real startup entry for a moment"]
    fn the_entry_comes_and_goes() {
        use crate::system::read_registry;
        let before = read_registry(RUN, NAME).unwrap();
        enable();
        let exe = session::app_exe().unwrap();
        let expected = RegValue::string(&command(&exe));
        let written = read_registry(RUN, NAME).unwrap();
        disable();
        let gone = read_registry(RUN, NAME).unwrap();
        write_registry(RUN, NAME, before.as_ref()).unwrap();
        assert_eq!(written, Some(expected));
        assert_eq!(gone, None);
    }
}
