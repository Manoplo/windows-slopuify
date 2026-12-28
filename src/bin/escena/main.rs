// PROTOTIPO: una escena completa para decidir si la idea merece la pena. Apps y
// posiciones fijas, un solo monitor. Clic derecho en el dock: salir y restaurar.
#![windows_subsystem = "windows"]
#![allow(clippy::too_many_arguments)]

mod apps;
mod dock;
mod hud;
mod ui;

use std::{error::Error, path::PathBuf, time::Instant};

use slopuify::{snapshot, theme::Theme, titlebars};
use ui::{Event, Ui, WM_THEMED, next_event, push};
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
        if ui::offscreen() {
            screen.left += 10_000;
            screen.right += 10_000;
        }
        (queue, single, screen, GetDpiForSystem() as f32 / 96.0)
    };

    let ui = Ui::new(Compositor::new()?, scale, Theme::builtin()?.dock)?;
    let right = screen.right as f32 - ui.px(50.0);
    let (ww, top) = (ui.px(340.0), ui.px(96.0));
    // Lo último que se manda al fondo queda más atrás: el cielo va al final.
    let mut time = hud::Widget::new(&ui, right - ww, top, ww, ui.px(190.0), 550)?;
    let mut rings = hud::Widget::new(&ui, right - ww, top + ui.px(212.0), ww, ui.px(160.0), 700)?;
    let mut sky = hud::Sky::new(&ui, screen)?;
    let mut bar = hud::Bar::new(&ui, screen)?;
    let mut dock = dock::Dock::new(&ui, screen)?;
    let mut load = hud::Load::default();

    // Los colores de Windows tardan un par de segundos: en otro hilo, para que la
    // entrada no se congele.
    let main_window = bar.hwnd.0 as usize;
    let theme = std::thread::spawn(move || {
        let applied = !ui::offscreen()
            && theme_file().is_some_and(|file| {
                Theme::load(&file).is_ok_and(|theme| snapshot::apply(&file, &theme).is_ok())
            });
        // SAFETY: si la ventana ya no existe, el mensaje se pierde sin más.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(main_window as _)),
                WM_THEMED,
                WPARAM(0),
                LPARAM(0),
            )
        };
        applied
    });
    let _watcher = titlebars::Watcher::start();
    // SAFETY: `on_front` tiene la firma esperada y se ejecuta en este hilo.
    unsafe {
        SetTimer(Some(bar.hwnd), 1, 1000, None);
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
            match event {
                Event::DockMove(x) => dock.pointer(Some(x))?,
                Event::DockLeave => dock.pointer(None)?,
                Event::DockClick(x) => {
                    dock.pointer(Some(x))?;
                    dock.click();
                }
                Event::Second | Event::Foreground => {
                    if event == Event::Second {
                        load.update();
                        time.clock(&ui)?;
                        rings.load(&ui, &load)?;
                        dock.refresh()?;
                    }
                    bar.update(&ui, &load)?;
                    let cover = covering(screen);
                    sky.pause(cover != Cover::None);
                    let visible = cover != Cover::Fullscreen;
                    dock.show(visible);
                    // SAFETY: ventana de este hilo.
                    unsafe {
                        let _ =
                            ShowWindow(bar.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                    }
                }
                Event::Themed => titlebars::set_active(snapshot::active_title_bar()),
                Event::Quit => break 'main,
            }
            if matches!(
                event,
                Event::DockMove(_) | Event::DockLeave | Event::DockClick(_)
            ) && !moving
            {
                moving = true;
                last = Instant::now();
            }
        }
        // SAFETY: DwmFlush espera al siguiente fotograma; WaitMessage duerme sin gastar.
        unsafe {
            if moving {
                let dt = last.elapsed().as_secs_f32().clamp(0.001, 0.05);
                last = Instant::now();
                moving = dock.tick(dt)?;
                let _ = DwmFlush();
            } else {
                let _ = WaitMessage();
            }
        }
    }

    titlebars::set_active(None);
    hud::release_top(bar.hwnd);
    // Solo se deshace lo que hayamos aplicado nosotros.
    if theme.join().unwrap_or(false) {
        snapshot::restore()?;
    }
    Ok(())
}

/// Durante el prototipo el tema se busca junto al código, subiendo desde el `.exe`.
fn theme_file() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .ancestors()
        .map(|d| d.join("themes/glassmorphislop/theme.json"))
        .find(|p| p.exists())
}

#[derive(PartialEq)]
enum Cover {
    None,
    Maximized,
    Fullscreen,
}

fn covering(screen: RECT) -> Cover {
    if ui::offscreen() {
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
