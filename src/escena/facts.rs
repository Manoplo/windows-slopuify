//! Los datos vivos que un tema puede enseñar: hora, uso del equipo, app activa.

use slopuify::theme::{Gauge, text};
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

use super::apps;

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
/// Un título más largo se corta.
const TITLE_MAX: usize = 70;

/// Una lectura de todo. Las piezas solo se repintan si cambia algo de lo que enseñan.
#[derive(Default)]
pub struct Facts {
    load: Load,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    date: String,
    app: String,
}

impl Facts {
    pub fn update(&mut self) {
        self.load.update();
        // SAFETY: sin parámetros.
        let t = unsafe { GetLocalTime() };
        (self.hour, self.minute, self.second) = (t.wHour, t.wMinute, t.wSecond);
        self.date = format!(
            "{}, {} de {}",
            DAYS[t.wDayOfWeek as usize],
            t.wDay,
            MONTHS[t.wMonth as usize - 1]
        );
        self.update_app();
    }

    /// Solo la app activa: cambia sin esperar al siguiente segundo.
    pub fn update_app(&mut self) {
        let front = apps::front();
        self.app = match apps::class(front).as_str() {
            "Progman" | "WorkerW" | "SlopuifyEscena" => String::new(),
            _ => apps::title(front),
        };
        if self.app.chars().count() > TITLE_MAX {
            self.app = self.app.chars().take(TITLE_MAX - 1).chain(['…']).collect();
        }
    }

    /// Para las miniaturas: lo del momento, pero sin enseñar qué hay abierto.
    pub fn update_sample(&mut self) {
        self.update();
        self.app = "Explorador de archivos".into();
    }

    pub fn fill(&self, template: &str) -> String {
        text::fill(template, |name| self.get(name).unwrap_or_default())
    }

    fn get(&self, name: &str) -> Option<String> {
        let percent = |v: f32| format!("{:.0}", v * 100.0);
        Some(match name {
            "time" => format!("{:02}:{:02}", self.hour, self.minute),
            "hour" => format!("{:02}", self.hour),
            "minute" => format!("{:02}", self.minute),
            "date" => self.date.clone(),
            "cpu" => percent(self.load.cpu),
            "ram" => percent(self.load.ram),
            "app" => self.app.clone(),
            "greeting" => match self.hour {
                6..14 => "Buenos días",
                14..21 => "Buenas tardes",
                _ => "Buenas noches",
            }
            .into(),
            "mood" => match (self.load.cpu * 100.0) as u32 {
                0..25 => "El equipo está tranquilo",
                25..65 => "El equipo está trabajando",
                _ => "El equipo va a toda máquina",
            }
            .into(),
            _ => return None,
        })
    }

    /// De 0 a 1.
    pub fn gauge(&self, gauge: Gauge) -> f32 {
        match gauge {
            Gauge::Cpu => self.load.cpu,
            Gauge::Ram => self.load.ram,
            Gauge::Day => (self.hour as f32 * 60.0 + self.minute as f32) / 1440.0,
        }
    }
}

/// Uso de CPU entre dos lecturas, y de memoria.
#[derive(Default)]
struct Load {
    idle: u64,
    total: u64,
    cpu: f32,
    ram: f32,
}

impl Load {
    fn update(&mut self) {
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
            // El tiempo inactivo retrocede de vez en cuando: Windows no lo garantiza.
            let idle = idle.saturating_sub(self.idle) as f32;
            self.cpu = (1.0 - idle / (total - self.total) as f32).clamp(0.0, 1.0);
        }
        (self.idle, self.total) = (idle, total);
        self.ram = m.dwMemoryLoad as f32 / 100.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_placeholder_has_a_value() {
        for name in text::PLACEHOLDERS {
            assert!(Facts::default().get(name).is_some(), "falta {name}");
        }
    }
}
