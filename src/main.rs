//! La app. Sin nada detrás abre el panel; con un tema, monta su escena.
//!
//! `slopuify.exe [tema | theme.json]`

// Sin consola: en Windows, un .exe es "de consola" salvo que se indique lo contrario.
#![windows_subsystem = "windows"]

mod escena;
mod panel;

use slopuify::{session, skill, startup, themes::screen};
use windows::{
    Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    },
    core::{HSTRING, w},
};

/// The first time the app opens, asks whether this PC's agents may learn to create themes.
fn offer_skill() {
    if escena::ui::offscreen() || skill::pending().is_none() {
        return;
    }
    let question = "¿Quieres que los agentes de IA de este PC (Claude, Grok…) sepan crear temas \
        de Slopuify?\n\nSe instala una guía en las carpetas de skills de tu usuario: \
        .claude\\skills y .agents\\skills. Puedes quitarla cuando quieras con «slop skill remove».";
    // SAFETY: the texts live until the call returns.
    let reply = unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(question),
            w!("Slopuify"),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND,
        )
    };
    if let Err(why) = skill::answer(reply == IDYES) {
        escena::complain(&why);
    }
}

fn main() {
    if session::ran_as_guardian() {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => {
            // A theme put on by an earlier version, or by one in another folder.
            if session::current_theme().is_some() {
                startup::enable();
            }
            offer_skill();
            panel::main();
        }
        // Lo pide `slop preview`, que recoge la salida.
        ["--preview", theme, image, size] => {
            let saved = screen(size)
                .and_then(|size| panel::preview::save(theme.as_ref(), image.as_ref(), size));
            if let Err(why) = saved {
                eprintln!("{why}");
                std::process::exit(1);
            }
        }
        [startup::FLAG] => {
            if let Some(theme) = startup::theme() {
                escena::main(&theme.to_string_lossy());
            }
        }
        [theme, ..] => escena::main(theme),
    }
}
