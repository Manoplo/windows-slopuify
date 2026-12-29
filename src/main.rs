//! La app. Sin nada detrás abre el panel; con un tema, monta su escena.
//!
//! `slopuify.exe [tema | theme.json]`

// Sin consola: en Windows, un .exe es "de consola" salvo que se indique lo contrario.
#![windows_subsystem = "windows"]

mod escena;
mod panel;

fn main() {
    if slopuify::session::ran_as_guardian() {
        return;
    }
    match std::env::args().nth(1) {
        Some(theme) => escena::main(&theme),
        None => panel::main(),
    }
}
