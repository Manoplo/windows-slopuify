// PROTOTIPO: una escena completa que sustituye a la barra de tareas. Clic derecho en
// el dock: apps, cambiar de escena o salir.
#![windows_subsystem = "windows"]
#![allow(clippy::too_many_arguments)]

mod apps;
mod clay;
mod dock;
mod drop;
mod hud;
mod shelf;
mod slop;
mod ui;

use std::{
    error::Error,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

use shelf::Rack;
use slopuify::{session, snapshot, taskbar, theme::Theme, titlebars};
use ui::*;
use windows::{
    UI::Composition::Compositor,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        },
        System::{Ole::OleInitialize, Threading::CreateMutexW, WinRT::*},
        UI::{
            Accessibility::*,
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
                SetProcessDpiAwarenessContext,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

fn main() {
    if session::ran_as_guardian() {
        return;
    }
    if let Err(e) = run() {
        // Antes que el mensaje: sin barra ni dock, el usuario no tendría nada.
        if taskbar::hidden_by(std::process::id()) {
            let _ = taskbar::restore();
        }
        let _ = put_back();
        // SAFETY: el texto vive hasta que termina la llamada.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(e.to_string()),
                w!("Slopuify"),
                MB_ICONERROR,
            )
        };
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // SAFETY: arranque estándar, antes de crear ninguna ventana.
    let (_queue, _single) = unsafe {
        let single = CreateMutexW(None, true, w!("SlopuifyEscena"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        let queue = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?;
        // Permite que se suelten cosas encima del dock.
        OleInitialize(None)?;
        (queue, single)
    };
    let (mut screen, scale) = display();

    let mut ui = Ui::new(Compositor::new()?, scale, Theme::builtin()?.dock)?;
    let control = create_window(Role::Control, RECT::default(), false)?;
    let mut kind = match std::env::args().nth(1).as_deref() {
        Some("clay") => Kind::Clay,
        _ => Kind::Slop,
    };
    // Antes de la escena: mientras la barra reserve hueco, el dock no puede ocuparlo.
    if !offscreen() {
        taskbar::hide()?;
    }
    let mut scene = kind.build(&ui, screen)?;
    let mut load = hud::Load::default();
    // El uso de CPU se mide entre dos lecturas; así la primera cifra ya es real.
    load.update();
    std::thread::sleep(Duration::from_millis(120));

    // Los colores de Windows tardan un par de segundos: en otro hilo, para que la
    // entrada no se congele. Los encargos se atienden de uno en uno.
    let (orders, inbox) = mpsc::channel::<Kind>();
    let window = control.0 as usize;
    let painter = std::thread::spawn(move || -> Result<(), String> {
        while let Ok(mut order) = inbox.recv() {
            // Si se ha cambiado varias veces de escena, solo importa la última.
            std::thread::sleep(Duration::from_millis(250));
            while let Ok(newer) = inbox.try_recv() {
                order = newer;
            }
            paint_windows(order)?;
            // SAFETY: si la ventana ya no existe, el mensaje se pierde sin más.
            let _ =
                unsafe { PostMessageW(Some(HWND(window as _)), WM_THEMED, WPARAM(0), LPARAM(0)) };
        }
        put_back()
    });
    orders.send(kind)?;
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
    let mut last = Instant::now();
    'main: loop {
        // SAFETY: bucle de mensajes estándar.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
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
                Event::DragOver(x, y) => {
                    scene.rack().incoming(true);
                    scene.pointer(Some((x, y)))?;
                    wake = true;
                }
                Event::DragLeave => {
                    scene.rack().incoming(false);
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
                    if event == Event::Second {
                        load.update();
                        scene.second(&ui, &load)?;
                    } else {
                        scene.front(&ui, &load)?;
                    }
                    wake = scene.sync(&ui)?;
                    // Con la barra original a la vista, el dock le deja sitio.
                    scene.cover(&match peeking {
                        Some(_) => Cover::Fullscreen,
                        None => covering(screen),
                    });
                }
                Event::Menu => {
                    // El menú se queda esperando; los avisos se atienden al cerrarlo.
                    let target = scene.rack().target();
                    match menu(control, kind, target.as_ref()) {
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
                    scene = kind.build(&ui, screen)?;
                    scene.cover(&covering(screen));
                    push(Event::Second);
                    wake = true;
                }
                Event::Swap => {
                    titlebars::set_active(None);
                    drop(scene);
                    destroy_windows();
                    kind = kind.other();
                    scene = kind.build(&ui, screen)?;
                    orders.send(kind)?;
                    push(Event::Second);
                    wake = true;
                }
                Event::Themed => titlebars::set_active(snapshot::active_title_bar()),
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

    titlebars::set_active(None);
    drop(scene);
    destroy_windows();
    if !offscreen() {
        taskbar::restore()?;
    }
    drop(orders); // sin más encargos, el hilo restaura Windows y termina
    painter
        .join()
        .map_err(|_| "no se pudo restaurar: ejecuta `slop restore`")??;
    Ok(())
}

/// Lo que sabe hacer una escena. El bucle principal no distingue cuál es.
pub trait Scene {
    fn pointer(&mut self, at: Option<(f32, f32)>) -> windows::core::Result<()>;
    fn click(&mut self);
    fn second(&mut self, ui: &Ui, load: &hud::Load) -> windows::core::Result<()>;
    fn front(&mut self, ui: &Ui, load: &hud::Load) -> windows::core::Result<()>;
    /// Un fotograma. Devuelve si queda algo moviéndose.
    fn tick(&mut self, dt: f32) -> windows::core::Result<bool>;
    /// Un clic fuera de la balda. Devuelve si cayó en algo que lo atiende.
    fn tap(&mut self, x: f32, y: f32) -> bool;
    fn rack(&mut self) -> &mut dyn Rack;
    /// Pone el dock al día con las apps. Devuelve si hay algo que animar.
    fn sync(&mut self, ui: &Ui) -> windows::core::Result<bool>;
    fn cover(&mut self, cover: &Cover);
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Slop,
    Clay,
}

impl Kind {
    fn build(self, ui: &Ui, screen: RECT) -> windows::core::Result<Box<dyn Scene>> {
        Ok(match self {
            Self::Slop => Box::new(slop::Slop::new(ui, screen)?),
            Self::Clay => Box::new(clay::Clay::new(ui, screen)?),
        })
    }

    fn other(self) -> Self {
        match self {
            Self::Slop => Self::Clay,
            Self::Clay => Self::Slop,
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Self::Slop => "glassmorphislop",
            Self::Clay => "clay",
        }
    }
}

fn paint_windows(kind: Kind) -> Result<(), String> {
    if offscreen() {
        return Ok(());
    }
    put_back()?;
    // Sin tema la escena sigue funcionando; solo faltan los colores de Windows.
    if let Some(file) = theme_file(kind)
        && let Ok(theme) = Theme::load(&file)
    {
        let _ = snapshot::apply(&file, &theme);
    }
    Ok(())
}

fn put_back() -> Result<(), String> {
    if offscreen() || !snapshot::is_active() {
        return Ok(());
    }
    snapshot::restore().map(|_| ())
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

fn menu(owner: HWND, kind: Kind, target: Option<&shelf::Target>) -> Choice {
    const SWAP: usize = 1;
    const QUIT: usize = 2;
    const CATALOG: usize = 3;
    const PEEK: usize = 4;
    const LAUNCH: usize = 5;
    const PIN: usize = 6;
    const CLOSE: usize = 7;
    /// A partir de aquí, una entrada por ventana abierta.
    const WINDOWS: usize = 100;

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
        add(
            SWAP,
            match kind {
                Kind::Slop => "Cambiar a Clay",
                Kind::Clay => "Cambiar a glassmorphislop",
            },
        );
        add(QUIT, "Salir y restaurar Windows");

        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Sin esto, el menú no se cierra al pulsar fuera.
        let _ = SetForegroundWindow(owner);
        let flags = TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_NONOTIFY;
        let picked = TrackPopupMenu(menu, flags, at.x, at.y, None, owner, None).0 as usize;
        let _ = DestroyMenu(menu);
        picked
    };
    match (picked, target) {
        (SWAP, _) => push(Event::Swap),
        (QUIT, _) => push(Event::Quit),
        (CATALOG, _) => apps::open_catalog(),
        (PEEK, _) => return Choice::Peek,
        (LAUNCH, Some(t)) => return Choice::Launch(t.index),
        (PIN, Some(t)) if t.pinned => return Choice::Unpin(t.index),
        (PIN, Some(t)) => return Choice::Pin(t.index),
        (CLOSE, Some(t)) => t.windows.iter().for_each(|w| apps::close(w.0)),
        (WINDOWS.., Some(t)) => {
            if let Some(w) = t.windows.get(picked - WINDOWS) {
                apps::bring(w.0);
            }
        }
        _ => {}
    }
    Choice::Nothing
}

/// Durante el prototipo el tema se busca junto al código, subiendo desde el `.exe`.
fn theme_file(kind: Kind) -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .ancestors()
        .map(|d| d.join("themes").join(kind.folder()).join("theme.json"))
        .find(|p| p.exists())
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
