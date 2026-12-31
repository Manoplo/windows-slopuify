//! La CLI. Es un ejecutable aparte porque un programa de ventana no puede
//! escribir bien en la terminal, y aquí la salida es lo importante.

use std::{
    fs,
    path::Path,
    process::{Command, ExitCode},
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};

use slopuify::{
    pins, session, skill, snapshot, taskbar,
    theme::{Theme, schema_json},
    themes::{self, Loaded},
};

use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

const HELP: &str = "\
slop: herramientas para temas de Slopuify

  slop guide                   cómo crear un tema: léela antes de hacer uno
  slop themes                  lista los temas que hay y cómo es cada uno
  slop new <nombre>            prepara la carpeta de un tema nuevo
  slop validate <theme.json>   comprueba un tema y lista todos sus errores
  slop preview <theme.json> <imagen.png> [ancho x alto]
                               lo dibuja en una imagen; por defecto, del tamaño de esta pantalla
  slop open <tema>             lo pone, como al pulsarlo en la ventana
  slop remove <tema>           borra un tema creado y todo su rastro; no se puede deshacer
  slop skill install|remove    enseña a los agentes de este equipo a crear temas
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
        ["guide"] => skill::guide().map(|text| print!("{text}")),
        ["skill", "install"] => skill::install().map(|files| {
            println!("Instalada. Abre una sesión nueva del agente y di: «quiero hacer un theme de slopuify»");
            files.iter().for_each(|f| println!("  {}", f.display()));
        }),
        ["skill", "remove"] => skill::remove().map(|files| match files.as_slice() {
            [] => println!("No estaba instalada."),
            files => files.iter().for_each(|f| println!("quitada: {}", f.display())),
        }),
        ["themes"] => {
            list();
            Ok(())
        }
        ["new", name] => themes::create(name)
            .map(|file| println!("Escribe el tema en:\n{}", file.display())),
        ["preview", theme, image] => preview(theme, image, &own_screen()),
        ["preview", theme, image, size] => preview(theme, image, size),
        ["remove", theme] => themes::locate(theme).and_then(|file| {
            session::remove_theme(&file)?;
            println!("borrado: {}", themes::folder(&file));
            Ok(())
        }),
        ["open", theme] => open(theme),
        ["apply", path] => Theme::load(Path::new(path))
            .map_err(|e| e.to_string())
            .and_then(|theme| snapshot::apply(Path::new(path), &theme))
            .map(|msg| println!("{msg}")),
        ["restore"] => session::restore_windows().map(|msg| println!("{msg}")),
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
        ["schema", path] => fs::write(path, schema_json())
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

fn list() {
    for file in themes::all() {
        match Theme::load(&file) {
            Ok(theme) => println!("{}\n{}", theme.name, themes::describe(&theme)),
            Err(_) => println!("{} (con errores)", themes::folder(&file)),
        }
        println!("Archivo: {}\n", file.display());
    }
}

/// This PC's main screen, in logical pixels: the ones themes are measured in. This program does
/// not declare itself DPI aware, so Windows already divides them by the scale.
fn own_screen() -> String {
    // SAFETY: read-only queries.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let size = format!("{w}x{h}");
    themes::screen(&size).map_or("1920x1080".into(), |_| size)
}

/// Lo dibuja la app, que es la que sabe: aquí solo se le pide.
fn preview(theme: &str, image: &str, size: &str) -> Result<(), String> {
    themes::screen(size)?;
    let theme = Loaded::find(theme)?.file;
    let image = std::path::absolute(image).map_err(|e| e.to_string())?;
    let exe = session::app_exe().map_err(|e| e.to_string())?;
    // La hora de los archivos puede ir un poco por detrás.
    let before = SystemTime::now() - Duration::from_secs(1);
    let done = Command::new(&exe)
        .arg("--preview")
        .args([&theme, &image])
        .arg(size)
        .output()
        .map_err(|e| format!("no se pudo abrir {}: {e}", exe.display()))?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).trim().into());
    }
    let saved = fs::metadata(&image).and_then(|m| m.modified());
    if !saved.is_ok_and(|at| at >= before) {
        return Err(format!(
            "{} no la ha dibujado: ¿es de otra versión?",
            exe.display()
        ));
    }
    println!("imagen guardada ({size}): {}", image.display());
    Ok(())
}

fn open(theme: &str) -> Result<(), String> {
    let theme = Loaded::find(theme)?;
    session::open_theme(&theme.file)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        sleep(Duration::from_millis(200));
        if session::current_theme().as_ref() == Some(&theme.file) && !session::is_busy() {
            println!("puesto: {}", theme.theme.name);
            return Ok(());
        }
    }
    Err("el tema no ha llegado a ponerse; mira si Slopuify enseña algún aviso".into())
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
