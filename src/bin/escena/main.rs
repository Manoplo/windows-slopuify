// PROTOTIPO: una escena completa para decidir si la idea merece la pena. Apps y
// posiciones fijas, un solo monitor. Clic derecho en el dock: cambiar de
// escena o salir.
#![windows_subsystem = "windows"]
#![allow(clippy::too_many_arguments)]

mod apps;
mod clay;
mod dock;
mod hud;
mod slop;
mod ui;

use std::{
    error::Error,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

use slopuify::{snapshot, theme::Theme, titlebars};
use ui::*;
use windows::{
    UI::Composition::Compositor,
    Win32::{
        Foundation::*,
        Graphics::Dwm::DwmFlush,
        System::{Threading::CreateMutexW, WinRT::*},
        UI::{
            Accessibility::*,
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
                SetProcessDpiAwarenessContext,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

fn main() {
    if let Err(e) = run() {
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
    let (_queue, _single, screen, scale) = unsafe {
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
        let mut screen = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        if offscreen() {
            screen.left += 10_000;
            screen.right += 10_000;
        }
        (queue, single, screen, GetDpiForSystem() as f32 / 96.0)
    };

    let ui = Ui::new(Compositor::new()?, scale, Theme::builtin()?.dock)?;
    let control = create_window(Role::Control, RECT::default(), false)?;
    let mut kind = match std::env::args().nth(1).as_deref() {
        Some("clay") => Kind::Clay,
        _ => Kind::Slop,
    };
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

    let mut moving = false;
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
                Event::DockClick(x, y) => {
                    scene.pointer(Some((x, y)))?;
                    scene.click();
                    wake = true;
                }
                Event::Second | Event::Foreground => {
                    if event == Event::Second {
                        load.update();
                        scene.second(&ui, &load)?;
                    } else {
                        scene.front(&ui, &load)?;
                    }
                    wake = scene.wants_tick();
                    scene.cover(&covering(screen));
                }
                Event::Menu => menu(control, kind),
                Event::Swap => {
                    titlebars::set_active(None);
                    drop(scene);
                    destroy_windows();
                    kind = kind.other();
                    scene = kind.build(&ui, screen)?;
                    orders.send(kind)?;
                    push(Event::Second);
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
    /// Si ha cambiado algo que deba animarse sin que intervenga el ratón.
    fn wants_tick(&mut self) -> bool {
        false
    }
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

fn menu(owner: HWND, kind: Kind) {
    let swap = match kind {
        Kind::Slop => w!("Cambiar a Clay"),
        Kind::Clay => w!("Cambiar a glassmorphislop"),
    };
    // SAFETY: el menú se crea y se destruye aquí; los textos son estáticos.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, swap);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("Salir y restaurar Windows"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Sin esto, el menú no se cierra al pulsar fuera.
        let _ = SetForegroundWindow(owner);
        let flags = TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_NONOTIFY;
        match TrackPopupMenu(menu, flags, at.x, at.y, None, owner, None).0 {
            1 => push(Event::Swap),
            2 => push(Event::Quit),
            _ => {}
        }
        let _ = DestroyMenu(menu);
    }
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
