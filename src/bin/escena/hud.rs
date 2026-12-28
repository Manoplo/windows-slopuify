//! Barra superior, widgets y fondo vivo.

use windows::{
    UI::Composition::{Desktop::DesktopWindowTarget, *},
    Win32::{
        Foundation::{FILETIME, HWND, RECT},
        System::{
            SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
        UI::{Shell::ABE_TOP, WindowsAndMessaging::GetWindowRect},
    },
    core::{HSTRING, Interface, Result},
};

use crate::{apps, ui::*};

const DAYS: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
];
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

pub struct Clock {
    pub time: String,
    pub date: String,
}

pub fn clock() -> Clock {
    // SAFETY: sin parámetros.
    let t = unsafe { GetLocalTime() };
    Clock {
        time: format!("{:02}:{:02}", t.wHour, t.wMinute),
        date: format!(
            "{}, {} de {}",
            DAYS[t.wDayOfWeek as usize],
            t.wDay,
            MONTHS[t.wMonth as usize - 1]
        ),
    }
}

/// Uso de CPU entre dos lecturas, y de memoria.
#[derive(Default)]
pub struct Load {
    idle: u64,
    total: u64,
    pub cpu: f32,
    pub ram: f32,
}

impl Load {
    pub fn update(&mut self) {
        let (mut i, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let mut m = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: todos los punteros son a variables locales.
        unsafe {
            let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
            let _ = GlobalMemoryStatusEx(&mut m);
        }
        let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        let (idle, total) = (n(i), n(k) + n(u)); // el tiempo de kernel ya incluye el inactivo
        if self.total != 0 && total > self.total {
            self.cpu = 1.0 - (idle - self.idle) as f32 / (total - self.total) as f32;
        }
        (self.idle, self.total) = (idle, total);
        self.ram = m.dwMemoryLoad as f32 / 100.0;
    }
}

pub struct Bar {
    _target: DesktopWindowTarget,
    hwnd: HWND,
    input: HWND,
    canvas: Canvas,
    size: (f32, f32),
    shown: String,
}

impl Bar {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let m = ui.px(20.0);
        let (w, h) = (
            (screen.right - screen.left) as f32 - ui.px(20.0),
            ui.px(38.0),
        );
        let top = screen.top as f32 + ui.px(8.0);
        let rect = RECT {
            left: screen.left,
            top: screen.top,
            right: screen.right,
            bottom: (top + h + m) as i32,
        };
        let hwnd = create_window(Role::Ghost, rect, true)?;
        let root = ui.c.CreateContainerVisual()?;
        let panel = Panel::new(ui, w, h, h / 2.0, rgba(12, 14, 40, 90))?;
        let canvas = ui.canvas(w, h)?;
        panel.root.Children()?.InsertAtTop(&canvas.visual)?;
        panel.root.SetOffset(v3(ui.px(10.0), ui.px(8.0)))?;
        root.Children()?.InsertAtTop(&panel.root)?;
        let target = ui.attach(hwnd, &root)?;
        ui.animate_in(&root.cast()?, v3(0.0, -ui.px(80.0)), v3(0.0, 0.0), 150)?;
        let area = RECT {
            bottom: (top + h) as i32,
            ..screen
        };
        reserve(hwnd, ABE_TOP, area);
        show_window(hwnd, true);
        // La sombra deja pasar los clics; el cuerpo de la barra, no.
        let input = create_window(
            Role::Tap,
            RECT {
                left: screen.left + ui.px(10.0) as i32,
                top: top as i32,
                right: screen.right - ui.px(10.0) as i32,
                bottom: (top + h) as i32,
            },
            true,
        )?;
        show_window(input, true);
        Ok(Self {
            _target: target,
            hwnd,
            input,
            canvas,
            size: (w, h),
            shown: String::new(),
        })
    }

    pub fn show(&self, visible: bool) {
        show_window(self.hwnd, visible);
        show_window(self.input, visible);
    }

    /// A la derecha, red y volumen; en el reloj, notificaciones; a la izquierda, Inicio.
    pub fn tap(&self, x: f32) {
        let mut r = RECT::default();
        // SAFETY: `r` es local.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        match (x - r.left as f32) / (r.right - r.left) as f32 {
            ..0.1 => apps::press_with_win(None),
            0.44..0.56 => apps::press_with_win(Some(b'N')),
            0.7.. => apps::press_with_win(Some(b'A')),
            _ => {}
        }
    }

    pub fn update(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        let c = clock();
        let front = apps::front();
        let mut title = match apps::class(front).as_str() {
            "Progman" | "WorkerW" | "SlopuifyEscena" => String::new(),
            _ => apps::title(front),
        };
        if title.chars().count() > 70 {
            title = title.chars().take(69).chain(['…']).collect();
        }
        let status = format!(
            "CPU {:.0} %    RAM {:.0} %",
            load.cpu * 100.0,
            load.ram * 100.0
        );
        // Solo se repinta si cambia algo de lo que se ve.
        let key = format!("{title}{status}{}", c.time);
        if key == self.shown {
            return Ok(());
        }
        self.shown = key;
        let (w, h) = self.size;
        let white = rgba(255, 255, 255, 245);
        let soft = rgba(255, 255, 255, 185);
        ui.draw(&self.canvas, |pen| {
            let used = pen.text(
                "✦  slopuify",
                ui.px(20.0),
                h / 2.0,
                14.0,
                700,
                white,
                Align::Left,
            )?;
            pen.text(
                &title,
                ui.px(44.0) + used,
                h / 2.0,
                13.5,
                500,
                soft,
                Align::Left,
            )?;
            pen.text(&c.time, w / 2.0, h / 2.0, 14.5, 700, white, Align::Center)?;
            let icons = v2(w - ui.px(20.0), h / 2.0);
            pen.write(
                "\u{E701}  \u{E767}",
                icons,
                15.0,
                400,
                white,
                Align::Right,
                Face::Icons,
            )?;
            let used = pen.text(
                &c.date,
                w - ui.px(86.0),
                h / 2.0,
                13.5,
                600,
                white,
                Align::Right,
            )?;
            pen.text(
                &status,
                w - ui.px(114.0) - used,
                h / 2.0,
                13.0,
                500,
                soft,
                Align::Right,
            )?;
            Ok(())
        })
    }
}

pub struct Widget {
    _target: DesktopWindowTarget,
    canvas: Canvas,
    size: (f32, f32),
    shown: String,
}

impl Widget {
    pub fn new(ui: &Ui, x: f32, y: f32, w: f32, h: f32, delay: u64) -> Result<Self> {
        let m = ui.px(20.0);
        let rect = RECT {
            left: (x - m) as i32,
            top: (y - m) as i32,
            right: (x + w + m) as i32,
            bottom: (y + h + m) as i32,
        };
        let hwnd = create_window(Role::Widget, rect, false)?;
        let root = ui.c.CreateContainerVisual()?;
        let panel = Panel::new(ui, w, h, ui.px(30.0), rgba(12, 14, 40, 50))?;
        let canvas = ui.canvas(w, h)?;
        panel.root.Children()?.InsertAtTop(&canvas.visual)?;
        root.Children()?.InsertAtTop(&panel.root)?;
        let target = ui.attach(hwnd, &root)?;
        ui.animate_in(
            &panel.root.cast()?,
            v3(m + ui.px(120.0), m),
            v3(m, m),
            delay,
        )?;
        to_back(hwnd)?;
        Ok(Self {
            _target: target,
            canvas,
            size: (w, h),
            shown: String::new(),
        })
    }

    pub fn clock(&mut self, ui: &Ui) -> Result<()> {
        let c = clock();
        if self.shown == c.time {
            return Ok(());
        }
        let (w, h) = self.size;
        ui.draw(&self.canvas, |pen| {
            pen.text(
                &c.time,
                w / 2.0,
                h * 0.42,
                92.0,
                600,
                rgba(255, 255, 255, 250),
                Align::Center,
            )?;
            pen.text(
                &c.date,
                w / 2.0,
                h * 0.80,
                17.0,
                500,
                rgba(255, 255, 255, 210),
                Align::Center,
            )?;
            Ok(())
        })?;
        self.shown = c.time;
        Ok(())
    }

    pub fn load(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        let key = format!("{:.0} {:.0}", load.cpu * 100.0, load.ram * 100.0);
        if self.shown == key {
            return Ok(());
        }
        let (w, h) = self.size;
        ui.draw(&self.canvas, |pen| {
            for (x, name, value, color) in [
                (0.27, "CPU", load.cpu, rgba(126, 231, 255, 255)),
                (0.73, "RAM", load.ram, rgba(255, 158, 214, 255)),
            ] {
                let (cx, cy) = (w * x, h * 0.5);
                pen.ring(cx, cy, ui.px(48.0), ui.px(9.0), value, color)?;
                pen.text(
                    &format!("{:.0}", value * 100.0),
                    cx,
                    cy - ui.px(6.0),
                    27.0,
                    700,
                    rgba(255, 255, 255, 250),
                    Align::Center,
                )?;
                pen.text(
                    name,
                    cx,
                    cy + ui.px(17.0),
                    12.0,
                    600,
                    rgba(255, 255, 255, 190),
                    Align::Center,
                )?;
            }
            Ok(())
        })?;
        self.shown = key;
        Ok(())
    }
}

/// Manchas de color a la deriva. Las mueve el compositor: nuestro proceso no trabaja.
pub struct Sky {
    _target: DesktopWindowTarget,
    blobs: Vec<SpriteVisual>,
    paused: bool,
}

impl Sky {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let hwnd = create_window(Role::Plain, screen, false)?;
        let (w, h) = (
            (screen.right - screen.left) as f32,
            (screen.bottom - screen.top) as f32,
        );
        let root = ui.c.CreateContainerVisual()?;
        root.SetSize(v2(w, h))?;
        root.SetClip(&ui.c.CreateInsetClip()?)?;
        let base = ui.c.CreateSpriteVisual()?;
        base.SetSize(v2(w, h))?;
        base.SetBrush(&ui.c.CreateColorBrushWithColor(rgba(22, 18, 64, 255))?)?;
        root.Children()?.InsertAtTop(&base)?;

        let mut blobs = Vec::new();
        // Color, diámetro respecto al ancho, recorrido (en fracciones) y segundos.
        for (color, d, path, secs) in [
            (
                rgba(64, 98, 255, 235),
                0.85,
                [(-0.25, -0.45), (0.10, -0.20), (-0.10, 0.05)],
                37,
            ),
            (
                rgba(255, 76, 160, 215),
                0.70,
                [(0.55, 0.15), (0.30, 0.35), (0.62, -0.20)],
                43,
            ),
            (
                rgba(255, 150, 84, 200),
                0.55,
                [(0.62, 0.45), (0.45, 0.10), (0.20, 0.50)],
                31,
            ),
            (
                rgba(60, 220, 232, 190),
                0.55,
                [(0.05, 0.45), (0.30, 0.55), (-0.10, 0.20)],
                29,
            ),
            (
                rgba(150, 84, 255, 220),
                0.65,
                [(0.25, -0.40), (0.50, -0.30), (0.15, 0.00)],
                47,
            ),
        ] {
            let size = w * d;
            let brush = ui.c.CreateRadialGradientBrush()?;
            for (at, alpha) in [(0.0, 1.0), (0.35, 0.72), (0.7, 0.2), (1.0, 0.0)] {
                let stop = rgba(color.R, color.G, color.B, (color.A as f32 * alpha) as u8);
                brush
                    .ColorStops()?
                    .Append(&ui.c.CreateColorGradientStopWithOffsetAndColor(at, stop)?)?;
            }
            let blob = ui.c.CreateSpriteVisual()?;
            blob.SetSize(v2(size, size))?;
            blob.SetBrush(&brush)?;
            root.Children()?.InsertAtTop(&blob)?;

            let drift = ui.c.CreateVector3KeyFrameAnimation()?;
            let ease =
                ui.c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?;
            for (i, at) in [0.0, 0.33, 0.66, 1.0].into_iter().enumerate() {
                let (x, y) = path[i % 3];
                drift.InsertKeyFrameWithEasingFunction(at, v3(x * w, y * h), &ease)?;
            }
            drift.SetDuration(ms(secs * 1000))?;
            drift.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            blob.StartAnimation(&HSTRING::from("Offset"), &drift)?;
            blobs.push(blob);
        }
        let target = ui.attach(hwnd, &root)?;
        ui.fade_in(&root.cast()?, 0, 900)?;
        to_back(hwnd)?;
        Ok(Self {
            _target: target,
            blobs,
            paused: false,
        })
    }

    pub fn pause(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        for blob in &self.blobs {
            if let Ok(c) = blob.TryGetAnimationController(&HSTRING::from("Offset")) {
                let _ = if paused { c.Pause() } else { c.Resume() };
            }
        }
    }
}
