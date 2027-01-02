//! What the PC's sound looks like: how strong each band is, from low to high.
//!
//! It listens to what comes out of the speakers, never to the microphone, and only while a
//! wave is in sight. Each sample is turned into bands and forgotten: nothing is saved.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Media::Audio::*,
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
        },
    },
    core::Result,
};

pub const BANDS: usize = 64;
/// Strength of each band, from 0 to 1.
pub type Levels = [f32; BANDS];
pub const REST: Levels = [0.0; BANDS];

/// A moment of an invented song, for the thumbnails.
pub fn sample() -> Levels {
    std::array::from_fn(|i| {
        let t = i as f32;
        let beat = 0.5 + 0.3 * (t * 0.9).sin() + 0.2 * (t * 2.3 + 1.0).cos();
        beat * (1.0 - 0.45 * t / BANDS as f32)
    })
}

/// Samples in each look: at 48 kHz, 43 ms.
const WINDOW: usize = 2048;
const RATE: u32 = 48_000;
const LOW: f32 = 45.0;
const HIGH: f32 = 14_000.0;
/// From the strongest sound to the weakest one drawn.
const RANGE_DB: f32 = 34.0;
/// Below this it is silence, not quiet music.
const SILENCE: f32 = 2e-5;
const PAUSE: Duration = Duration::from_millis(16);

struct Shared {
    on: AtomicBool,
    levels: Mutex<Levels>,
}

pub struct Sound {
    shared: Arc<Shared>,
    thread: Thread,
}

impl Sound {
    /// Starts asleep.
    pub fn start() -> Self {
        let shared = Arc::new(Shared {
            on: AtomicBool::new(false),
            levels: Mutex::new(REST),
        });
        let mine = shared.clone();
        let thread = thread::spawn(move || {
            // SAFETY: once, at the start of this thread.
            let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            loop {
                while !mine.on.load(Ordering::Acquire) {
                    thread::park();
                }
                // Without speakers, or while they change, the wave stays at rest.
                if listen(&mine).is_err() {
                    thread::sleep(Duration::from_millis(700));
                }
                mine.publish(REST);
            }
        })
        .thread()
        .clone();
        Self { shared, thread }
    }

    pub fn listen(&self, on: bool) {
        if self.shared.on.swap(on, Ordering::AcqRel) != on && on {
            self.thread.unpark();
        }
    }

    pub fn levels(&self) -> Levels {
        let levels = self.shared.levels.lock();
        *levels.unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shared {
    fn publish(&self, levels: Levels) {
        *self.levels.lock().unwrap_or_else(PoisonError::into_inner) = levels;
    }
}

/// Listens to the speakers in use until nobody looks or they are no longer the ones in use.
fn listen(shared: &Shared) -> Result<()> {
    // SAFETY: standard WASAPI calls. Each buffer is copied before it is given back.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let current = || -> Result<(IMMDevice, String)> {
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            Ok((device, name))
        };
        let (device, name) = current()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // Always the same format: Windows converts whatever the speakers use.
        let format = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            2_000_000,
            0,
            &format,
            None,
        )?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let mut samples = vec![0.0f32; WINDOW];
        let mut ear = Ear::new();
        let (mut heard, mut checked) = (Instant::now(), Instant::now());
        while shared.on.load(Ordering::Acquire) {
            thread::sleep(PAUSE);
            let mut fresh = false;
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let quiet = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if quiet || data.is_null() {
                    samples.extend(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    let both = std::slice::from_raw_parts(data.cast::<[f32; 2]>(), frames as usize);
                    samples.extend(both.iter().map(|[l, r]| (l + r) / 2.0));
                }
                capture.ReleaseBuffer(frames)?;
                fresh = true;
            }
            if fresh {
                samples.drain(..samples.len() - WINDOW);
                shared.publish(ear.hear(&samples));
                heard = Instant::now();
            } else if heard.elapsed() > Duration::from_millis(120) {
                // With nothing playing, Windows stops sending.
                shared.publish(REST);
            }
            if checked.elapsed() > Duration::from_secs(1) {
                checked = Instant::now();
                if current()?.1 != name {
                    break;
                }
            }
        }
        client.Stop()
    }
}

/// Turns sound into bands. It gets used to the volume: quiet music moves the wave as well.
struct Ear {
    hann: Vec<f32>,
    peak: f32,
}

impl Ear {
    fn new() -> Self {
        let turn = std::f32::consts::TAU / WINDOW as f32;
        Self {
            hann: (0..WINDOW)
                .map(|i| 0.5 - 0.5 * (i as f32 * turn).cos())
                .collect(),
            peak: SILENCE,
        }
    }

    fn hear(&mut self, samples: &[f32]) -> Levels {
        let mut re: Vec<f32> = samples.iter().zip(&self.hann).map(|(s, h)| s * h).collect();
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let bin = RATE as f32 / WINDOW as f32;
        let edge = |i: usize| LOW * (HIGH / LOW).powf(i as f32 / BANDS as f32) / bin;
        let bands: Levels = std::array::from_fn(|i| {
            let (from, to) = (edge(i), edge(i + 1));
            let last = (to as usize).max(from as usize);
            let strongest = (from as usize..=last)
                .map(|k| re[k].hypot(im[k]))
                .fold(0.0, f32::max);
            // Music is weaker the higher it sounds; the ear makes up for it, and so do we.
            strongest / WINDOW as f32 * 4.0 * (from * bin / 200.0).sqrt().clamp(0.6, 6.0)
        });
        let now = bands.iter().copied().fold(0.0, f32::max);
        // It rises at once and takes several seconds to come down.
        self.peak = now.max(self.peak * 0.997).max(SILENCE);
        if self.peak <= SILENCE {
            return REST;
        }
        bands.map(|v| (1.0 + 20.0 * (v / self.peak).max(1e-6).log10() / RANGE_DB).clamp(0.0, 1.0))
    }
}

/// Fourier transform in place. The length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        for k in 0..half {
            let (s, c) = (-std::f32::consts::TAU * k as f32 / size as f32).sin_cos();
            for a in (k..n).step_by(size) {
                let b = a + half;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, volume: f32) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| volume * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
            .collect()
    }

    fn strongest(levels: &Levels) -> usize {
        (0..BANDS)
            .max_by(|a, b| levels[*a].total_cmp(&levels[*b]))
            .unwrap()
    }

    #[test]
    fn each_tone_has_its_place() {
        let place = |hz| strongest(&Ear::new().hear(&tone(hz, 0.5)));
        let (low, mid, high) = (place(80.0), place(800.0), place(8000.0));
        assert!(low < mid && mid < high, "{low} {mid} {high}");
        let right = (BANDS as f32 * (800.0 / LOW).ln() / (HIGH / LOW).ln()) as usize;
        assert!(mid.abs_diff(right) <= 1, "{mid} y debía ser {right}");
    }

    #[test]
    fn quiet_music_moves_it_and_silence_does_not() {
        let level = |volume| {
            Ear::new()
                .hear(&tone(800.0, volume))
                .into_iter()
                .fold(0.0, f32::max)
        };
        assert!(level(0.5) > 0.99);
        assert!(level(0.005) > 0.99);
        assert_eq!(level(0.0), 0.0);
        // A quieter passage after a loud one is still quieter.
        let mut ear = Ear::new();
        ear.hear(&tone(800.0, 0.5));
        let after = ear.hear(&tone(800.0, 0.05)).into_iter().fold(0.0, f32::max);
        assert!((0.3..0.6).contains(&after), "{after}");
    }
}
