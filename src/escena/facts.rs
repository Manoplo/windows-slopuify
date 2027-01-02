//! Los datos vivos que un tema puede enseñar: hora, uso del equipo, app activa.

use std::time::{Duration, Instant};

use slopuify::{
    theme::{Gauge, text},
    time::Moment,
};
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

use super::{apps, media::Song};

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
/// Players close and open their session between songs: until then it only counts as a pause.
const GONE: Duration = Duration::from_secs(3);

/// Una lectura de todo. Las piezas solo se repintan si cambia algo de lo que enseñan.
#[derive(Default)]
pub struct Facts {
    load: Load,
    pub now: Moment,
    app: String,
    song: Option<Song>,
    /// Since when nobody plays `song`.
    gone: Option<Instant>,
}

impl Facts {
    pub fn update(&mut self) {
        self.load.update();
        if self.gone.is_some_and(|since| since.elapsed() > GONE) {
            (self.song, self.gone) = (None, None);
        }
        self.now = Moment::local();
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

    pub fn song(&self) -> Option<&Song> {
        self.song.as_ref()
    }

    pub fn set_song(&mut self, song: Option<Song>) {
        match (song, &mut self.song) {
            (Some(new), _) => (self.song, self.gone) = (Some(new), None),
            (None, Some(old)) => {
                old.position = old.elapsed();
                old.playing = false;
                self.gone.get_or_insert_with(Instant::now);
            }
            (None, None) => {}
        }
    }

    /// Para las miniaturas: lo del momento, pero sin enseñar qué hay abierto.
    pub fn update_sample(&mut self) {
        self.update();
        self.song.get_or_insert_with(Song::sample);
        self.app = "Explorador de archivos".into();
    }

    pub fn fill(&self, template: &str) -> String {
        self.fill_at(template, 0)
    }

    /// With the month and the year that many months from today.
    pub fn fill_at(&self, template: &str, months: i32) -> String {
        text::fill(template, |name| self.get(name, months).unwrap_or_default())
    }

    fn get(&self, name: &str, months: i32) -> Option<String> {
        let now = self.now;
        let weekday = DAYS[now.weekday as usize];
        let (year, month) = now.month_at(months);
        let percent = |v: f32| format!("{:.0}", v * 100.0);
        let music = |f: fn(&Song) -> String| self.song.as_ref().map(f).unwrap_or_default();
        Some(match name {
            "time" => format!("{:02}:{:02}", now.hour, now.minute),
            "hour" => format!("{:02}", now.hour),
            "minute" => format!("{:02}", now.minute),
            "date" => {
                let month = MONTHS[now.month as usize - 1];
                format!("{weekday}, {} de {month}", now.day)
            }
            "weekday" => weekday.into(),
            "day" => now.day.to_string(),
            "month" => MONTHS[month as usize - 1].into(),
            "year" => year.to_string(),
            "cpu" => percent(self.load.cpu),
            "ram" => percent(self.load.ram),
            "app" => self.app.clone(),
            "title" => music(|s| s.title.clone()),
            "artist" => music(|s| s.artist.clone()),
            "album" => music(|s| s.album.clone()),
            "elapsed" => music(|s| clock(s.elapsed())),
            "length" => music(|s| clock(s.length)),
            "greeting" => match now.hour {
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
            Gauge::Day => (self.now.hour * 60 + self.now.minute) as f32 / 1440.0,
            Gauge::Song => self.song.as_ref().map_or(0.0, Song::progress),
        }
    }
}

/// `3:07`, or `1:02:33`.
fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    let (hours, minutes, s) = (s / 3600, s / 60 % 60, s % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{s:02}")
    } else {
        format!("{minutes}:{s:02}")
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
            let value = Facts::default().get(name, 0);
            assert!(value.is_some(), "falta {name}");
        }
    }

    #[test]
    fn the_month_follows_the_calendar() {
        let facts = Facts {
            now: Moment {
                year: 2026,
                month: 12,
                day: 31,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(facts.fill_at("{Month} {year}", 1), "Enero 2027");
        assert_eq!(facts.fill("{day} {month} {year}"), "31 diciembre 2026");
    }

    #[test]
    fn a_song_that_goes_away_stays_a_moment() {
        let mut facts = Facts::default();
        facts.set_song(Some(Song::sample()));
        assert_eq!(facts.fill("{elapsed} de {length}"), "1:34 de 3:42");
        facts.set_song(None);
        assert!(facts.song().is_some_and(|s| !s.playing));
        facts.gone = Instant::now().checked_sub(GONE + Duration::from_millis(1));
        facts.update();
        assert!(facts.song().is_none());
        assert_eq!(clock(3753.0), "1:02:33");
    }
}
