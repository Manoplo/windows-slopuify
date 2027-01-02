//! What is playing, from whatever app plays it. Windows knows it for Spotify, browsers and
//! most players; nothing is sent anywhere.
//!
//! A thread of its own talks to the player, which may take its time to answer. It sleeps until
//! Windows reports a change or a button is pressed.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use slopuify::theme::Action;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::IRandomAccessStreamReference,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Imaging::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream},
            WinRT::{CreateStreamOverRandomAccessStream, RO_INIT_MULTITHREADED, RoInitialize},
        },
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::{Interface, Result},
};

use super::{apps::Pixels, ui::WM_MEDIA};

/// Side of the covers kept in memory: enough for the largest ones on a scaled screen.
const COVER: u32 = 480;
/// Windows counts in units of 100 nanoseconds…
const TICKS: f64 = 1e7;
/// …and from the year 1601.
const EPOCH_1601: f64 = 11_644_473_600.0;

#[derive(Clone, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub next: bool,
    pub previous: bool,
    pub toggle: bool,
    pub cover: Option<Arc<Pixels>>,
    /// Seconds. 0 if the player does not say: a live stream, for example.
    pub length: f64,
    /// Where it was at `seen`.
    pub position: f64,
    pub seen: Option<Instant>,
}

impl Song {
    /// Seconds played so far.
    pub fn elapsed(&self) -> f64 {
        let since = match self.seen {
            Some(seen) if self.playing => seen.elapsed().as_secs_f64(),
            _ => 0.0,
        };
        let now = self.position + since;
        if self.length > 0.0 {
            now.clamp(0.0, self.length)
        } else {
            now.max(0.0)
        }
    }

    pub fn progress(&self) -> f32 {
        if self.length > 0.0 {
            (self.elapsed() / self.length) as f32
        } else {
            0.0
        }
    }

    /// For the thumbnails, which must not show what the person is listening to.
    pub fn sample() -> Self {
        Self {
            title: "Luz de invierno".into(),
            artist: "Canción de muestra".into(),
            album: "Slopuify".into(),
            playing: true,
            next: true,
            previous: true,
            toggle: true,
            cover: Some(Arc::new(sample_cover())),
            length: 222.0,
            position: 94.0,
            seen: None,
        }
    }
}

/// A low sun over the sea.
fn sample_cover() -> Pixels {
    let size = 240;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (u, v) = (x as f32 / size as f32, y as f32 / size as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
                [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
            };
            let edge = |d: f32| (d * size as f32).clamp(0.0, 1.0);
            let sky = mix([52.0, 38.0, 92.0], [255.0, 158.0, 108.0], v / 0.66);
            let sun = edge(0.17 - (u - 0.5).hypot(v - 0.52));
            let color = mix(sky, [255.0, 232.0, 186.0], sun);
            let sea = mix([74.0, 44.0, 96.0], [28.0, 22.0, 58.0], (v - 0.66) / 0.34);
            let glint = if (v * 26.0).fract() < 0.4 {
                edge(0.16 - (u - 0.5).abs() - (v - 0.66) * 0.3) * 0.55
            } else {
                0.0
            };
            let sea = mix(sea, [255.0, 190.0, 140.0], glint);
            let [r, g, b] = mix(color, sea, edge(v - 0.66));
            data.extend([b as u8, g as u8, r as u8, 255]);
        }
    }
    Pixels { size, data }
}

enum Order {
    /// Another app is the one playing now, or none.
    Session,
    /// Title, artist or cover.
    Song,
    /// Playing or paused, and where.
    State,
    Do(Action),
    /// Jump to this part of the song, from 0 to 1.
    Seek(f32),
}

/// Handle to the thread. It goes on until the app closes.
pub struct Media {
    orders: Sender<Order>,
    song: Arc<Mutex<Option<Song>>>,
}

impl Media {
    /// `window` gets a `WM_MEDIA` each time `song` changes.
    pub fn start(window: HWND) -> Self {
        let (orders, inbox) = channel();
        let song = Arc::new(Mutex::new(None));
        let (mine, seat, window) = (orders.clone(), song.clone(), window.0 as usize);
        thread::spawn(move || {
            let tell = |song: Option<Song>| {
                *seat.lock().unwrap_or_else(PoisonError::into_inner) = song;
                // SAFETY: if the window is gone, the message is simply lost.
                let _ = unsafe {
                    PostMessageW(Some(HWND(window as _)), WM_MEDIA, WPARAM(0), LPARAM(0))
                };
            };
            // Without it the theme works the same, as if nothing were playing.
            if let Err(e) = work(&mine, &inbox, tell) {
                eprintln!("música: {e}");
            }
        });
        Self { orders, song }
    }

    pub fn song(&self) -> Option<Song> {
        let song = self.song.lock().unwrap_or_else(PoisonError::into_inner);
        song.clone()
    }

    pub fn act(&self, action: Action) {
        let _ = self.orders.send(Order::Do(action));
    }

    pub fn seek(&self, part: f32) {
        let _ = self.orders.send(Order::Seek(part));
    }
}

fn work(
    orders: &Sender<Order>,
    inbox: &Receiver<Order>,
    tell: impl Fn(Option<Song>),
) -> Result<()> {
    // SAFETY: once, at the start of this thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
    let manager = Manager::RequestAsync()?.join()?;
    let to = orders.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(Order::Session);
        Ok(())
    }))?;
    let _ = orders.send(Order::Session);

    let mut listened: Option<Listened> = None;
    let mut song: Option<Song> = None;
    while let Ok(first) = inbox.recv() {
        // Changes come in bursts: one look answers them all.
        let (mut session, mut details, mut state) = (false, false, false);
        for order in std::iter::once(first).chain(inbox.try_iter()) {
            match order {
                Order::Session => session = true,
                Order::Song => details = true,
                Order::State => state = true,
                // The player reports the result as one more change.
                Order::Do(action) => act(listened.as_ref(), action),
                Order::Seek(part) => {
                    if let (Some(l), Some(song)) = (&listened, &song) {
                        let to = (song.length * part as f64 * TICKS) as i64;
                        let _ = l.session.TryChangePlaybackPositionAsync(to);
                    }
                }
            }
        }
        if session {
            listened = manager
                .GetCurrentSession()
                .ok()
                .and_then(|s| Listened::new(s, orders).ok());
            details = true;
        }
        if !(details || state) {
            continue;
        }
        song = listened.as_ref().and_then(|l| {
            let mut next = song.take().filter(|_| !session).unwrap_or_default();
            if details {
                read_details(&l.session, &mut next).ok()?;
            }
            read_state(&l.session, &mut next).ok()?;
            // Some apps open a session long before they have something to play.
            (!next.title.is_empty()).then_some(next)
        });
        tell(song.clone());
    }
    Ok(())
}

/// A session whose changes we hear about, until it is dropped.
struct Listened {
    session: Session,
    tokens: [i64; 3],
}

impl Listened {
    fn new(session: Session, orders: &Sender<Order>) -> Result<Self> {
        let [a, b, c] = [(); 3].map(|_| orders.clone());
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Order::Song);
                Ok(())
            }))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Order::State);
                Ok(())
            }))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = c.send(Order::State);
                Ok(())
            }))?,
        ];
        Ok(Self { session, tokens })
    }
}

impl Drop for Listened {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

/// Asks the player, without waiting for it.
fn act(listened: Option<&Listened>, action: Action) {
    let Some(Listened { session, .. }) = listened else {
        return;
    };
    let _ = match action {
        Action::PlayPause => session.TryTogglePlayPauseAsync(),
        Action::Next => session.TrySkipNextAsync(),
        Action::Previous => session.TrySkipPreviousAsync(),
        Action::PreviousMonth | Action::NextMonth => return,
    };
}

fn read_details(session: &Session, song: &mut Song) -> Result<()> {
    let info = session.TryGetMediaPropertiesAsync()?.join()?;
    // A line break would hide the rest of the text.
    let line = |s: windows::core::HSTRING| {
        let s = s.to_string_lossy();
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    song.title = line(info.Title()?);
    song.artist = line(info.Artist().unwrap_or_default());
    song.album = line(info.AlbumTitle().unwrap_or_default());
    let cover = info.Thumbnail().and_then(|t| read_cover(&t)).ok();
    // The same picture keeps its place in memory: nothing is drawn again for it.
    let same = matches!((&cover, &song.cover), (Some(new), Some(old)) if new.data == old.data);
    if !same {
        song.cover = cover.map(Arc::new);
    }
    Ok(())
}

fn read_state(session: &Session, song: &mut Song) -> Result<()> {
    let info = session.GetPlaybackInfo()?;
    song.playing = info.PlaybackStatus()? == Status::Playing;
    let can = info.Controls()?;
    song.next = can.IsNextEnabled()?;
    song.previous = can.IsPreviousEnabled()?;
    song.toggle =
        can.IsPlayPauseToggleEnabled()? || can.IsPlayEnabled()? || can.IsPauseEnabled()?;

    let line = session.GetTimelineProperties()?;
    let start = line.StartTime()?.duration as f64 / TICKS;
    song.length = (line.EndTime()?.duration as f64 / TICKS - start).max(0.0);
    song.position = line.Position()?.duration as f64 / TICKS - start;
    // The position is the one of a moment ago. Players that do not say when give nonsense.
    let then = line.LastUpdatedTime()?.universal_time as f64 / TICKS - EPOCH_1601;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let late = now - then;
    if song.playing && late > 0.0 && song.position + late <= song.length {
        song.position += late;
    }
    song.seen = Some(Instant::now());
    Ok(())
}

/// The picture, cut to its central square.
fn read_cover(thumbnail: &IRandomAccessStreamReference) -> Result<Pixels> {
    let source = thumbnail.OpenReadAsync()?.join()?;
    // SAFETY: standard WIC calls; the pixels are copied to a local buffer of that size.
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&source)?;
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (mut w, mut h) = (0, 0);
        converter.GetSize(&mut w, &mut h)?;
        let side = w.min(h);
        let clipper = wic.CreateBitmapClipper()?;
        clipper.Initialize(
            &converter,
            &WICRect {
                X: ((w - side) / 2) as i32,
                Y: ((h - side) / 2) as i32,
                Width: side as i32,
                Height: side as i32,
            },
        )?;
        let size = side.clamp(1, COVER);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&clipper, size, size, WICBitmapInterpolationModeFant)?;
        let mut data = vec![0; (size * size * 4) as usize];
        scaler
            .cast::<IWICBitmapSource>()?
            .CopyPixels(std::ptr::null(), size * 4, &mut data)?;
        Ok(Pixels { size, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_song_moves_only_while_it_plays() {
        let mut song = Song {
            length: 100.0,
            position: 40.0,
            seen: Instant::now().checked_sub(Duration::from_secs(10)),
            ..Song::default()
        };
        assert_eq!(song.elapsed(), 40.0);
        song.playing = true;
        assert!((song.elapsed() - 50.0).abs() < 0.1);
        song.position = 98.0;
        assert_eq!(song.progress(), 1.0);
        // A live stream has no end.
        song.length = 0.0;
        assert!(song.elapsed() > 100.0);
        assert_eq!(song.progress(), 0.0);
    }
}
