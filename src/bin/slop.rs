//! La CLI. Es un ejecutable aparte porque un programa de ventana no puede
//! escribir bien en la terminal, y aquí la salida es lo importante.

use std::{
    path::Path,
    process::ExitCode,
    thread::sleep,
    time::{Duration, Instant},
};

use slopuify::{
    pins, session, snapshot, taskbar,
    theme::{Theme, schema_json},
};

const HELP: &str = "\
slop: herramientas para temas de Slopuify

  slop validate <theme.json>   comprueba un tema y lista todos sus errores
  slop apply <theme.json>      aplica el tema a Windows, guardando antes lo que había
  slop restore                 cierra Slopuify y deja Windows como estaba
  slop dock                    lista las apps del dock
  slop dock add <app|ruta>     añade una app, carpeta o archivo
  slop dock remove <app|nº>    quita una app
  slop barra [segundos]        prueba: esconde la barra de Windows y la devuelve sola
  slop schema [archivo]        muestra o guarda el esquema JSON del formato

Código de salida: 0 correcto, 1 tema o archivo con errores, 2 comando mal escrito.";

fn main() -> ExitCode {
    if session::ran_as_guardian() {
        return ExitCode::SUCCESS;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match args.as_slice() {
        ["validate", path] => Theme::load(Path::new(path))
            .map(|theme| println!("OK: {}", theme.name))
            .map_err(|e| e.to_string()),
        ["apply", path] => Theme::load(Path::new(path))
            .map_err(|e| e.to_string())
            .and_then(|theme| snapshot::apply(Path::new(path), &theme))
            .map(|msg| println!("{msg}")),
        ["restore"] => restore(),
        ["dock", rest @ ..] => dock(rest),
        ["barra"] => hide_for(30),
        ["barra", secs] => match secs.parse() {
            Ok(secs @ 5..=300) => hide_for(secs),
            _ => Err("los segundos van de 5 a 300".into()),
        },
        ["schema"] => {
            print!("{}", schema_json());
            Ok(())
        }
        ["schema", path] => std::fs::write(path, schema_json())
            .map_err(|e| format!("no se pudo escribir {path}: {e}")),
        ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn restore() -> Result<(), String> {
    let closed = session::close_app();
    let pending = taskbar::is_pending();
    // Siempre: aunque no conste nada, que la barra quede a la vista.
    taskbar::restore()?;
    if snapshot::is_active() || !(closed || pending) {
        return snapshot::restore().map(|msg| println!("{msg}"));
    }
    println!("restaurado: Windows está como antes del tema");
    Ok(())
}

fn hide_for(secs: u64) -> Result<(), String> {
    println!("Escondo la barra de tareas {secs} segundos. Mientras, prueba:");
    println!("  - la tecla Windows (Inicio) y escribir para buscar");
    println!("  - Alt+Tab");
    println!("  - Windows+A (red y volumen) y Windows+N (notificaciones)");
    println!("  - llevar el ratón al borde de abajo: no debería salir nada");
    taskbar::hide()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        taskbar::conceal();
        sleep(Duration::from_millis(250));
    }
    taskbar::restore()?;
    println!("La barra ha vuelto.");
    Ok(())
}

fn dock(args: &[&str]) -> Result<(), String> {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    // SAFETY: una vez por proceso, antes de usar las funciones de `pins`.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    let mut apps = pins::load();
    let name = |target: &str| {
        pins::item(target)
            .and_then(|i| pins::name(&i))
            .unwrap_or_else(|_| format!("{target} (no encontrada)"))
    };
    match args {
        [] => {
            for (i, app) in apps.iter().enumerate() {
                println!("{:>2}  {}", i + 1, name(app));
            }
            return Ok(());
        }
        ["add", what] => {
            let target = pins::find(what)?;
            if apps.iter().any(|a| pins::same(a, &target)) {
                return Err(format!("{} ya está en el dock", name(&target)));
            }
            println!("añadida: {}", name(&target));
            apps.push(target);
        }
        ["remove", what] => {
            let wanted = what.to_lowercase();
            let at = what
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .filter(|n| *n < apps.len())
                .or_else(|| apps.iter().position(|a| name(a).to_lowercase() == wanted))
                .ok_or_else(|| format!("«{what}» no está en el dock; mira `slop dock`"))?;
            println!("quitada: {}", name(&apps.remove(at)));
        }
        _ => return Err("uso: slop dock [add <app> | remove <app>]".into()),
    }
    pins::save(&apps)?;
    session::reload_dock();
    Ok(())
}
