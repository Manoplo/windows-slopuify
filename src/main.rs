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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => panel::main(),
        // Lo pide `slop preview`, que recoge la salida.
        ["--preview", theme, image] => {
            if let Err(why) = panel::preview::save(theme.as_ref(), image.as_ref()) {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
        [theme, ..] => escena::main(theme),
    }
}
