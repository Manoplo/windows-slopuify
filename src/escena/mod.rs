//! Monta el escritorio que describe un tema y sustituye a la barra de tareas. Vive en
//! su propio proceso: sigue ahí al cerrar el panel. Clic derecho en el dock: apps, otro
//! tema o salir.

pub mod apps;
mod background;
pub mod bar;
pub mod card;
pub mod dock;
mod drop;
pub mod facts;
pub mod media;
mod painter;
mod power;
pub mod scene;
mod search;
mod shelf;
pub mod sound;
pub mod ui;

use std::{
    error::Error,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use card::Request;
use facts::Facts;
use media::Media;
use scene::Scene;
use slopuify::{
    desktop, session, snapshot, startup,
    system::data_file,
    taskbar,
    themes::{self, Loaded},
    titlebars,
};
use sound::Sound;
use ui::*;
use windows::{
    UI::Composition::Compositor,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        },
        System::{Ole::OleInitialize, Threading::CreateMutexW},
        UI::{
            Accessibility::*,
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Owned, w},
};

/// Milisegundos entre miradas a lo que hay detrás del dock.
const BEHIND_EVERY: u32 = 120;
/// Milliseconds between frames of the sound waves.
const WAVE_EVERY: u32 = 16;

/// `what`: un `theme.json`, su carpeta o el nombre de un tema incluido.
pub fn main(what: &str) {
    if let Err(e) = run(what) {
        complain(&e.to_string());
    }
}

/// Un aviso en pantalla; en las pruebas, por la salida de errores. Espera a que se cierre.
pub fn complain(why: &str) {
    if offscreen() {
        eprintln!("{why}");
        return;
    }
    let file = data_file(session::LAST_ERROR)
        .ok()
        .filter(|f| std::fs::write(f, why).is_ok());
    let how = MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: el texto vive hasta que termina la llamada.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(brief(why, file.as_deref())),
            w!("Slopuify"),
            how,
        )
    };
}

/// Igual, pero sin esperar: con el aviso delante, el dock tiene que seguir funcionando.
pub fn tell(why: String) {
    std::thread::spawn(move || complain(&why));
}

/// Lo que cabe leer en un aviso, y dónde está el resto.
fn brief(why: &str, file: Option<&Path>) -> String {
    const MOST: usize = 6;
    let lines: Vec<_> = why.lines().collect();
    let mut text = lines[..lines.len().min(MOST)].join("\n");
    if lines.len() > MOST {
        text += &format!("\n… y {} líneas más", lines.len() - MOST);
        if let Some(file) = file {
            text += &format!(", en {}", file.display());
        }
    }
    text
}

fn run(what: &str) -> Result<(), Box<dyn Error>> {
    // SAFETY: arranque estándar, antes de crear ninguna ventana.
    let (_queue, _single) = unsafe {
        let single = CreateMutexW(None, true, w!("SlopuifyEscena"))?;
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        // Se suelta al terminar `run`: un aviso en pantalla no impide abrir otra escena.
        let single = Owned::new(single);
        // La de prueba no toca Windows: puede convivir con la de verdad.
        if taken && !offscreen() {
            return Ok(());
        }
        let queue = start_thread()?;
        // Permite que se suelten cosas encima del dock.
        OleInitialize(None)?;
        (queue, single)
    };
    // Lo primero: con un tema mal escrito no se toca nada.
    let current = Loaded::find(what)?;
    // Lo de la última vez ya no vale, y el panel mira en cuanto existe la ventana.
    session::set_current_theme(None);
    let control = create_window(Role::Control, RECT::default(), false)?;
    session::mark_build(control);
    session::set_busy(control, true);

    // Los colores de Windows tardan un par de segundos: en otro hilo, para que la
    // entrada no se congele.
    let (orders, inbox) = mpsc::channel::<(usize, Loaded)>();
    let window = control.0 as usize;
    let painter = std::thread::spawn(move || {
        painter::work(inbox, paint_windows, |order| {
            // SAFETY: si la ventana ya no existe, el mensaje se pierde sin más.
            let _ = unsafe {
                PostMessageW(Some(HWND(window as _)), WM_THEMED, WPARAM(order), LPARAM(0))
            };
        });
        put_back()
    });

    // Al volver, con o sin error, ya no hay encargos y el hilo restaura Windows.
    let result = stage(control, current, orders);

    titlebars::set_active(None);
    destroy_windows();
    if !offscreen() {
        desktop::show_icons(true);
    }
    // Antes que ningún mensaje: sin barra ni dock, el usuario no tendría nada.
    let bar = if taskbar::hidden_by(std::process::id()) {
        taskbar::restore()
    } else {
        Ok(())
    };
    // Windows avisa a todas las ventanas de que cambian los colores, y espera respuesta:
    // hay que seguir atendiendo también a las nuestras.
    while !painter.is_finished() {
        pump();
        std::thread::sleep(Duration::from_millis(10));
    }
    let colors = painter
        .join()
        .map_err(|_| "no se pudo restaurar: ejecuta `slop restore`".to_string())
        .flatten();
    // SAFETY: ventana de este hilo.
    let _ = unsafe { DestroyWindow(control) };
    result?;
    bar?;
    colors?;
    Ok(())
}

/// Monta la escena y la mantiene viva hasta que se pide salir.
fn stage(
    control: HWND,
    mut current: Loaded,
    orders: mpsc::Sender<(usize, Loaded)>,
) -> Result<(), Box<dyn Error>> {
    let (mut screen, scale) = display();
    let mut ui = Ui::new(Compositor::new()?, scale)?;
    // Antes de la escena: mientras la barra reserve hueco, el dock no puede ocuparlo.
    if !offscreen() {
        taskbar::hide()?;
    }
    let mut scene = Scene::new(&mut ui, screen, &current.theme)?;
    session::set_current_theme(Some(&current.file));
    startup::enable();
    let mut facts = Facts::default();
    // El uso de CPU se mide entre dos lecturas; así la primera cifra ya es real.
    facts.update();
    std::thread::sleep(Duration::from_millis(120));

    // El número del último encargo: mientras no esté hecho, se está poniendo un tema.
    let mut asked = 1;
    orders.send((asked, current.clone()))?;
    let _watcher = titlebars::Watcher::start();
    // SAFETY: `on_front` tiene la firma esperada y se ejecuta en este hilo.
    unsafe {
        SetTimer(Some(control), 1, 1000, None);
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_front),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
    push(Event::Second);

    // Las piezas nacen a medio colocar: el primer fotograma ya las mueve.
    let mut moving = true;
    let mut peeking: Option<Instant> = None;
    let mut search = search::Search::default();
    let mut last = Instant::now();
    // They start with the first theme that needs them.
    let mut media: Option<Media> = None;
    let mut sound: Option<Sound> = None;
    let mut waved: Option<Instant> = None;
    'main: loop {
        pump();
        while let Some(event) = next_event() {
            let mut wake = false;
            match event {
                Event::DockMove(x, y) => {
                    scene.pointer(Some((x, y)))?;
                    wake = true;
                }
                Event::DockLeave => {
                    scene.pointer(None)?;
                    wake = true;
                }
                Event::DockPress(x, y) => {
                    scene.pointer(Some((x, y)))?;
                    scene.rack().press();
                    search.press();
                }
                Event::DockRelease(x, y) => {
                    scene.pointer(Some((x, y)))?;
                    if scene.rack().release() {
                        scene.sync(&ui)?;
                    } else if !scene.tap(x, y) {
                        scene.click();
                    }
                    wake = true;
                }
                Event::DockCancel => {
                    scene.rack().cancel();
                    wake = true;
                }
                Event::Tap(x, y) => {
                    scene.tap(x, y);
                }
                Event::CardMove(card, x, y) => scene.point(&ui, &facts, card, Some((x, y)))?,
                Event::CardLeave(card) => scene.point(&ui, &facts, card, None)?,
                Event::CardTap(card, x, y) => {
                    if let Some(asked) = scene.press(&ui, &facts, card, x, y)?
                        && let Some(media) = &media
                    {
                        match asked {
                            Request::Do(action) => media.act(action),
                            Request::Seek(part) => media.seek(part),
                        }
                    }
                }
                Event::Media => {
                    if let Some(media) = &media {
                        facts.set_song(media.song());
                        scene.music(&ui, &facts)?;
                        push(Event::Wave);
                    }
                }
                Event::Wave => {
                    let wanted = facts.song().is_some_and(|s| s.playing) && scene.shows_wave();
                    if wanted {
                        sound.get_or_insert_with(Sound::start);
                    }
                    let Some(sound) = &sound else { continue };
                    sound.listen(wanted);
                    let levels = if wanted { sound.levels() } else { sound::REST };
                    let dt = waved.map_or(0.016, |t| t.elapsed().as_secs_f32().min(0.1));
                    let moving = scene.wave(&ui, &levels, dt)?;
                    let go = wanted || moving;
                    // SAFETY: ventana de este hilo.
                    unsafe {
                        if go && waved.is_none() {
                            SetTimer(Some(control), WAVE_TIMER, WAVE_EVERY, None);
                        } else if !go {
                            let _ = KillTimer(Some(control), WAVE_TIMER);
                        }
                    }
                    waved = go.then(Instant::now);
                }
                Event::DragOver(x, y, bin) => {
                    scene.rack().incoming(true, bin);
                    scene.pointer(Some((x, y)))?;
                    wake = true;
                }
                Event::DragLeave => {
                    scene.rack().incoming(false, false);
                    scene.pointer(None)?;
                    wake = true;
                }
                Event::Dropped => {
                    scene.rack().accept(drop::take_dropped());
                    scene.pointer(None)?;
                    scene.sync(&ui)?;
                    wake = true;
                }
                Event::Reload => {
                    scene.rack().reload();
                    wake = scene.sync(&ui)?;
                }
                Event::Second | Event::Foreground => {
                    if !offscreen() {
                        if peeking.is_some_and(|since| !still_peeking(since)) {
                            peeking = None;
                        }
                        if peeking.is_none() {
                            taskbar::conceal();
                        }
                    }
                    push(Event::Behind);
                    if event == Event::Second {
                        // SAFETY: ventana de este hilo.
                        unsafe {
                            if scene.minds_behind() {
                                SetTimer(Some(control), BEHIND_TIMER, BEHIND_EVERY, None);
                            } else {
                                let _ = KillTimer(Some(control), BEHIND_TIMER);
                            }
                        }
                        if media.is_none() && current.theme.plays_music() {
                            media = Some(Media::start(control));
                        }
                        facts.update();
                        scene.second(&ui, &facts)?;
                        wake = scene.watch_bin(&ui, false)?;
                    } else {
                        facts.update_app();
                        scene.front(&ui, &facts)?;
                        if search.is_open() {
                            push(Event::Search);
                        }
                    }
                    wake |= scene.sync(&ui)?;
                    // Con la barra original a la vista, el dock le deja sitio.
                    scene.cover(&match peeking {
                        Some(_) => Cover::Fullscreen,
                        None => covering(screen),
                    });
                    if waved.is_none() {
                        push(Event::Wave);
                    }
                }
                Event::Menu => {
                    // El menú se queda esperando; los avisos se atienden al cerrarlo.
                    let target = scene.rack().target();
                    if scene.rack().own() == Some(apps::Own::Bin) {
                        bin_menu(control);
                    } else {
                        match menu(control, &current, target.as_ref()) {
                            Choice::Peek => {
                                peeking = Some(Instant::now());
                                scene.cover(&Cover::Fullscreen);
                                taskbar::peek();
                            }
                            Choice::Launch(i) => scene.rack().launch(i),
                            Choice::Pin(i) => scene.rack().pin(i),
                            Choice::Unpin(i) => scene.rack().unpin(i),
                            Choice::Nothing => {}
                        }
                    }
                    scene.pointer(None)?;
                    scene.sync(&ui)?;
                    wake = true;
                }
                Event::Display | Event::ShellBack => {
                    let (now, scale) = display();
                    if event == Event::Display && (now, scale) == (screen, ui.scale) {
                        continue;
                    }
                    if !offscreen() {
                        taskbar::conceal();
                    }
                    drop(scene);
                    destroy_windows();
                    (screen, ui.scale) = (now, scale);
                    scene = Scene::new(&mut ui, screen, &current.theme)?;
                    scene.cover(&covering(screen));
                    push(Event::Second);
                    wake = true;
                }
                Event::Swap | Event::Open => {
                    let file = if event == Event::Open {
                        take_wanted()
                    } else {
                        let files = themes::all();
                        let here = files.iter().position(|f| *f == current.file);
                        let next = here.map_or(0, |i| i + 1) % files.len().max(1);
                        files.into_iter().nth(next)
                    };
                    let Some(file) = file else {
                        continue;
                    };
                    // Se comprueba antes de quitar nada: si está mal, sigue el de ahora.
                    let next = match Loaded::open(&file) {
                        Ok(next) => next,
                        Err(why) => {
                            tell(why);
                            continue;
                        }
                    };
                    session::set_busy(control, true);
                    titlebars::set_active(None);
                    drop(scene);
                    destroy_windows();
                    scene = match Scene::new(&mut ui, screen, &next.theme) {
                        Ok(scene) => {
                            current = next;
                            scene
                        }
                        // Windows no ha podido montarlo: se vuelve al anterior.
                        Err(e) => {
                            destroy_windows();
                            let scene = Scene::new(&mut ui, screen, &current.theme)?;
                            tell(format!("{}: {e}", next.theme.name));
                            scene
                        }
                    };
                    session::set_current_theme(Some(&current.file));
                    asked += 1;
                    orders.send((asked, current.clone()))?;
                    push(Event::Second);
                    wake = true;
                }
                Event::Themed(order) => {
                    // El de un tema que ya se ha cambiado no cuenta.
                    if order == asked {
                        titlebars::set_active(snapshot::active_title_bar());
                        session::set_busy(control, false);
                    }
                }
                Event::Settings => {
                    // El tema pudo estropearse mientras tanto: entonces, todo sigue igual.
                    let Ok(next) = Loaded::open(&current.file) else {
                        continue;
                    };
                    let kept = scene.take_background();
                    let old = retire_windows(kept.as_ref().map(|b| b.hwnd));
                    let again = Scene::again(&mut ui, screen, &next.theme, kept);
                    // La anterior se quita después: así no se ve el hueco.
                    drop(scene);
                    destroy(old);
                    scene = match again {
                        Ok(scene) => {
                            current = next;
                            scene
                        }
                        Err(e) => {
                            destroy_windows();
                            let scene = Scene::new(&mut ui, screen, &current.theme)?;
                            tell(format!("ajustes: {e}"));
                            scene
                        }
                    };
                    scene.cover(&covering(screen));
                    push(Event::Second);
                    wake = true;
                }
                Event::Behind => wake = scene.look_behind(),
                Event::Bin => wake = scene.watch_bin(&ui, true)?,
                Event::ToggleSearch => {
                    search.toggle();
                    push(Event::Search);
                }
                Event::Search => {
                    // Windows lo recoloca al abrirlo: se le sigue hasta que se cierra.
                    let pending = search.tend(scene.search_spot());
                    wake = scene.hold(search.is_open());
                    // SAFETY: ventana de este hilo.
                    unsafe {
                        if pending {
                            SetTimer(Some(control), SEARCH_TIMER, 30, None);
                        } else {
                            let _ = KillTimer(Some(control), SEARCH_TIMER);
                        }
                    }
                }
                Event::Power => {
                    power::menu(control);
                    scene.pointer(None)?;
                    wake = true;
                }
                Event::Quit => break 'main,
            }
            if wake && !moving {
                moving = true;
                last = Instant::now();
            }
        }
        // SAFETY: DwmFlush espera al siguiente fotograma; WaitMessage duerme sin gastar.
        unsafe {
            if moving {
                let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
                last = Instant::now();
                moving = scene.tick(dt)?;
                let _ = DwmFlush();
            } else {
                let _ = WaitMessage();
            }
        }
    }

    Ok(())
}

fn paint_windows(order: &Loaded) -> Result<(), String> {
    if offscreen() {
        return Ok(());
    }
    put_back()?;
    // Si falla, la escena sigue funcionando; solo faltan los colores de Windows.
    let _ = snapshot::apply(&order.file, &order.theme);
    Ok(())
}

fn put_back() -> Result<(), String> {
    if offscreen() || !snapshot::is_active() {
        return Ok(());
    }
    // Con cambios muy seguidos, Windows aún puede estar con el anterior.
    let mut result = snapshot::restore();
    for _ in 0..2 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
        result = snapshot::restore();
    }
    result.map(|_| ())
}

/// La pantalla principal y su escala.
fn display() -> (RECT, f32) {
    // SAFETY: consultas de solo lectura; el punto (0, 0) siempre es la principal.
    let (mut screen, dpi) = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let screen = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        (screen, x)
    };
    if offscreen() {
        screen.left += 10_000;
        screen.right += 10_000;
    }
    (screen, dpi as f32 / 96.0)
}

/// Si el usuario sigue usando la barra original o alguno de sus paneles.
fn still_peeking(since: Instant) -> bool {
    const SHELL: [&str; 6] = [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "TopLevelWindowForOverflowXamlIsland",
        "XamlExplorerHostIslandWindow",
        "ControlCenterWindow",
        "Windows.UI.Core.CoreWindow",
    ];
    since.elapsed() < Duration::from_secs(4) || SHELL.contains(&apps::class(apps::front()).as_str())
}

/// Lo que queda por hacer tras cerrar el menú.
enum Choice {
    Nothing,
    Peek,
    Launch(usize),
    Pin(usize),
    Unpin(usize),
}

/// Enseña un menú junto al ratón, espera y lo destruye. Devuelve lo elegido, o 0.
///
/// # Safety
/// `menu` tiene que estar vivo; después ya no vale.
unsafe fn popup(owner: HWND, menu: HMENU) -> usize {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Sin esto, el menú no se cierra al pulsar fuera.
        let _ = SetForegroundWindow(owner);
        let flags = TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_NONOTIFY;
        let picked = TrackPopupMenu(menu, flags, at.x, at.y, None, owner, None).0 as usize;
        let _ = DestroyMenu(menu);
        picked
    }
}

fn bin_menu(owner: HWND) {
    // SAFETY: `popup` destruye el menú; los textos son estáticos.
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Abrir la papelera"));
        let empty = if apps::bin_is_full() {
            MF_STRING
        } else {
            MF_GRAYED
        };
        let _ = AppendMenuW(menu, empty, 2, w!("Vaciar la papelera…"));
        popup(owner, menu)
    };
    match picked {
        1 => apps::open_bin(),
        2 => apps::empty_bin(),
        _ => {}
    }
}

fn menu(owner: HWND, current: &Loaded, target: Option<&shelf::Target>) -> Choice {
    const QUIT: usize = 2;
    const CATALOG: usize = 3;
    const PEEK: usize = 4;
    const LAUNCH: usize = 5;
    const PIN: usize = 6;
    const CLOSE: usize = 7;
    const PANEL: usize = 8;
    /// A partir de aquí, una entrada por ventana abierta.
    const WINDOWS: usize = 100;
    /// Y a partir de aquí, una por tema.
    const THEMES: usize = 1000;

    let files = themes::list(Some(&current.file));

    // SAFETY: el menú se crea y se destruye aquí; los textos se copian al añadirlos.
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return Choice::Nothing;
        };
        let add = |id: usize, text: &str| {
            // En un menú, `&` subraya la letra siguiente; doblada, se ve tal cual.
            let text = HSTRING::from(text.replace('&', "&&"));
            let _ = AppendMenuW(menu, MF_STRING, id, &text);
        };
        let line = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        };
        if let Some(t) = target {
            for (i, (_, title)) in t.windows.iter().enumerate().take(20) {
                let short: String = title.chars().take(60).collect();
                add(WINDOWS + i, &short);
            }
            if !t.windows.is_empty() {
                line();
                add(LAUNCH, "Abrir otra vez");
                add(
                    CLOSE,
                    if t.windows.len() > 1 {
                        "Cerrar todas las ventanas"
                    } else {
                        "Cerrar ventana"
                    },
                );
            } else {
                add(LAUNCH, &format!("Abrir {}", t.name));
            }
            add(
                PIN,
                if t.pinned {
                    "Quitar del dock"
                } else {
                    "Mantener en el dock"
                },
            );
            line();
        }
        add(CATALOG, "Añadir apps…");
        add(PEEK, "Mostrar la barra de Windows");
        line();
        if let Ok(submenu) = CreatePopupMenu() {
            for (i, (file, name)) in files.iter().enumerate() {
                let here = *file == current.file;
                let flags = if here { MF_CHECKED } else { MF_STRING };
                let name = HSTRING::from(name.replace('&', "&&"));
                let _ = AppendMenuW(submenu, flags, THEMES + i, &name);
            }
            // Al destruir el menú se destruye también el submenú.
            let _ = AppendMenuW(menu, MF_POPUP, submenu.0 as usize, w!("Tema"));
        }
        add(PANEL, "Abrir Slopuify");
        add(QUIT, "Salir y restaurar Windows");

        popup(owner, menu)
    };
    match (picked, target) {
        (QUIT, _) => {
            startup::disable();
            push(Event::Quit);
        }
        (CATALOG, _) => apps::open_catalog(),
        (PANEL, _) => {
            let _ = session::open_panel();
        }
        (PEEK, _) => return Choice::Peek,
        (LAUNCH, Some(t)) => return Choice::Launch(t.index),
        (PIN, Some(t)) if t.pinned => return Choice::Unpin(t.index),
        (PIN, Some(t)) => return Choice::Pin(t.index),
        (CLOSE, Some(t)) => t.windows.iter().for_each(|w| apps::close(w.0)),
        (THEMES.., _) => {
            if let Some((file, _)) = files.into_iter().nth(picked - THEMES) {
                want(file);
            }
        }
        (WINDOWS.., Some(t)) => {
            if let Some(w) = t.windows.get(picked - WINDOWS) {
                apps::bring(w.0);
            }
        }
        _ => {}
    }
    Choice::Nothing
}

#[derive(PartialEq)]
pub enum Cover {
    None,
    Maximized,
    Fullscreen,
}

fn covering(screen: RECT) -> Cover {
    if offscreen() {
        return Cover::None;
    }
    let hwnd = apps::front();
    if ["Progman", "WorkerW", "SlopuifyEscena", ""].contains(&apps::class(hwnd).as_str()) {
        return Cover::None;
    }
    let mut r = RECT::default();
    // SAFETY: consultas de solo lectura.
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        if r.left <= screen.left
            && r.top <= screen.top
            && r.right >= screen.right
            && r.bottom >= screen.bottom
        {
            // Una ventana maximizada sobresale unos píxeles; una a pantalla completa no.
            return if IsZoomed(hwnd).as_bool() {
                Cover::Maximized
            } else {
                Cover::Fullscreen
            };
        }
        if IsZoomed(hwnd).as_bool() {
            Cover::Maximized
        } else {
            Cover::None
        }
    }
}

unsafe extern "system" fn on_front(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    push(Event::Foreground);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_warnings_are_cut() {
        assert_eq!(brief("uno\ndos", None), "uno\ndos");
        let long = ["fallo"; 40].join("\n");
        let text = brief(&long, Some(Path::new("error.txt")));
        assert_eq!(text.lines().count(), 7);
        assert!(text.ends_with("34 líneas más, en error.txt"), "{text}");
    }
}
