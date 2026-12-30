//! El buscador de Windows. Su ventana es del sistema y se coloca donde estaría la barra
//! original, así que nuestro dock la taparía: mientras está abierta, se la pone al lado.

use std::time::{Duration, Instant};

use slopuify::theme::Side;
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

use super::{apps, ui::offscreen};

/// Entre el dock y el buscador.
const GAP: i32 = 10;
/// Lo que puede tardar en abrirse.
const PATIENCE: Duration = Duration::from_millis(2500);
/// Windows puede cerrarlo al pulsar el ratón, antes de que nos llegue el clic: si se ha
/// visto abierto hace menos de esto, el clic era para cerrarlo.
const JUST_NOW: Duration = Duration::from_millis(300);

/// Lo que se le da a cada intento de cerrarlo.
const EACH_TRY: Duration = Duration::from_millis(250);

/// El sitio que hay para el buscador.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub edge: Side,
    /// La pantalla sin el dock ni las barras.
    pub free: RECT,
    /// El icono que lo abre, a lo largo del dock.
    pub along: i32,
}

#[derive(Default)]
pub struct Search {
    window: Option<HWND>,
    /// Hasta cuándo se espera a que se abra.
    until: Option<Instant>,
    seen: Option<Instant>,
    /// Cierre en marcha: cuántos intentos van y cuándo toca el siguiente.
    shut: Option<(u8, Instant)>,
    /// Quién estaba delante al abrirlo.
    before: Option<HWND>,
    /// Estaba abierto cuando se pulsó el ratón.
    closing: bool,
    /// Dónde lo tenía Windows, para devolverlo a su sitio.
    home: Option<RECT>,
}

impl Search {
    /// Se ha pulsado el ratón sobre el dock; todavía no se sabe dónde se soltará.
    pub fn press(&mut self) {
        self.closing = self.is_open() || self.seen.is_some_and(|at| at.elapsed() < JUST_NOW);
    }

    /// El clic en la lupa: lo abre o, si ya lo estaba, lo cierra.
    pub fn toggle(&mut self) {
        if !std::mem::take(&mut self.closing) {
            self.before = Some(apps::front());
            self.until = Some(Instant::now() + PATIENCE);
            apps::press_with_win(Some(b'S'));
            return;
        }
        if offscreen() || !self.is_open() {
            return;
        }
        self.shut = Some((0, Instant::now()));
    }

    /// Un intento de cerrarlo. El sistema no dice si ha hecho caso, así que `tend` mira si
    /// sigue abierto y pasa al siguiente.
    fn shut(&mut self) {
        let Some((tries, _)) = self.shut.filter(|s| Instant::now() >= s.1) else {
            return;
        };
        // Escape solo si le va a llegar a él. El primero puede que solo borre lo escrito.
        let ours = apps::program(apps::front()) == "searchhost.exe";
        match tries {
            0 | 1 if ours => apps::press_escape(),
            0..=2 => {
                // SAFETY: un hwnd caducado solo hace fallar la llamada.
                unsafe {
                    let before = self.before.filter(|w| IsWindowVisible(*w).as_bool());
                    let _ = SetForegroundWindow(before.unwrap_or_else(|| GetShellWindow()));
                }
            }
            3 => apps::press_with_win(Some(b'S')),
            _ => {
                self.shut = None;
                return;
            }
        }
        self.shut = Some((tries + 1, Instant::now() + EACH_TRY));
    }

    /// Lo coloca si está abierto. Devuelve si hay que seguir pendiente de él.
    pub fn tend(&mut self, spot: Spot) -> bool {
        if offscreen() {
            return false;
        }
        if !self.is_open() {
            self.shut = None;
            return self.until.is_some_and(|until| Instant::now() < until);
        }
        self.until = None;
        self.shut();
        self.seen = Some(Instant::now());
        let Some((window, now)) = self.window.and_then(|w| Some((w, area(w)?))) else {
            return false;
        };
        let wanted = place(now, spot);
        if now != wanted {
            self.home.get_or_insert(now);
            move_to(window, wanted);
        }
        true
    }

    pub fn is_open(&mut self) -> bool {
        if offscreen() {
            return false;
        }
        if self.window.is_none_or(|w| area(w).is_none()) {
            self.window = find();
        }
        self.window.is_some_and(|w| !apps::cloaked(w))
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        if let (Some(window), Some(home)) = (self.window, self.home) {
            move_to(window, home);
        }
    }
}

/// Junto al dock, a la altura del icono y sin salirse de la zona libre.
fn place(now: RECT, spot: Spot) -> RECT {
    let free = spot.free;
    let wide = (now.right - now.left).min(free.right - free.left);
    let high = (now.bottom - now.top).min(free.bottom - free.top - 2 * GAP);
    // Si no cabe a un lado del icono, se corre lo justo.
    let slide = |long: i32, from: i32, to: i32| {
        (spot.along - long / 2)
            .min(to - GAP - long)
            .max(from + GAP)
            .min(to - long)
    };
    let (left, top) = match spot.edge {
        Side::Left => (free.left + GAP, slide(high, free.top, free.bottom)),
        Side::Right => (free.right - GAP - wide, slide(high, free.top, free.bottom)),
        Side::Top => (slide(wide, free.left, free.right), free.top + GAP),
        Side::Bottom => (slide(wide, free.left, free.right), free.bottom - GAP - high),
    };
    RECT {
        left,
        top,
        right: left + wide,
        bottom: top + high,
    }
}

fn move_to(window: HWND, to: RECT) {
    // SAFETY: un hwnd caducado solo hace fallar la llamada. Sin esperar respuesta: si el
    // buscador se cuelga, el dock no.
    let _ = unsafe {
        SetWindowPos(
            window,
            None,
            to.left,
            to.top,
            to.right - to.left,
            to.bottom - to.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    };
}

fn area(window: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    // SAFETY: `r` es local.
    unsafe { GetWindowRect(window, &mut r) }.ok()?;
    Some(r)
}

/// Está siempre creada, oculta por el sistema mientras no se usa.
fn find() -> Option<HWND> {
    let mut last = None;
    // SAFETY: textos estáticos; la búsqueda termina al no encontrar más.
    while let Ok(window) = unsafe {
        let class = w!("Windows.UI.Core.CoreWindow");
        FindWindowExW(None, last, class, PCWSTR::null())
    } {
        if apps::program(window) == "searchhost.exe" {
            return Some(window);
        }
        last = Some(window);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Donde lo pone Windows en una pantalla de 2560 × 1440.
    const NOW: RECT = rect(851, 502, 1709, 1392);

    #[test]
    fn sits_next_to_the_dock_wherever_it_is() {
        let at = |edge, free, along| place(NOW, Spot { edge, free, along });
        let below = at(Side::Bottom, rect(0, 38, 2560, 1334), 1280);
        assert_eq!(below, rect(851, 434, 1709, 1324));
        let left = at(Side::Left, rect(92, 0, 2560, 1440), 100);
        assert_eq!(left, rect(102, 10, 960, 900));
        let right = at(Side::Right, rect(0, 0, 2468, 1440), 1430);
        assert_eq!(right, rect(1600, 540, 2458, 1430));
        // Una vez colocado, no se mueve más.
        let spot = Spot {
            edge: Side::Bottom,
            free: rect(0, 38, 2560, 1334),
            along: 1280,
        };
        assert_eq!(place(below, spot), below);
    }

    #[test]
    fn shrinks_on_a_small_screen() {
        let free = rect(0, 38, 1366, 660);
        let spot = Spot {
            edge: Side::Bottom,
            free,
            along: 300,
        };
        assert_eq!(place(NOW, spot), rect(10, 48, 868, 650));
    }
}
