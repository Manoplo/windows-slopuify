// Sin consola: en Windows, un .exe es "de consola" salvo que se indique lo contrario.
#![windows_subsystem = "windows"]

use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW},
    core::w,
};

fn main() {
    // SAFETY: los textos son literales estáticos en UTF-16 y no pasamos ventana padre.
    unsafe {
        MessageBoxW(
            None,
            w!("Hola, slop. Rust y Windows ya se hablan."),
            w!("Slopuify"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}
