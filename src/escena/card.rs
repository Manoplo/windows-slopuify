//! Tarjetas: textos, medidores y botones sobre el escritorio, detrás de las ventanas.

use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
    time::{Duration, Instant},
};

use slopuify::{
    theme::{
        Action, Align, Anchor, Button, Calendar, Card as Spec, CoverArt, Element, Enter, Gauge,
        Hand, HandValue, Numerals, TextStyle, Theme, Ticks, Wave as WaveSpec, WaveShape, When,
    },
    time::{first_weekday, month_grid},
};
use windows::{
    UI::Composition::{ContainerVisual, Desktop::DesktopWindowTarget},
    Win32::Foundation::{HWND, RECT},
    core::{Interface, Result},
};

use windows_numerics::Vector2;

use super::{
    facts::{Facts, View},
    media::Song,
    sound::{BANDS, Levels, REST},
    ui::*,
};

/// How much a button grows under the mouse.
const GROW: f32 = 1.12;
/// Opacity of a button that would do nothing now.
const OFF: f32 = 0.35;
/// A thin line is hard to hit: at least this high, in logical pixels.
const SEEK_HEIGHT: f32 = 22.0;
/// A calendar left on another month goes back to the one of today.
const BACK: Duration = Duration::from_secs(30);
/// Ten years, both ways.
const MONTHS_MAX: i32 = 120;
/// Straight lines in each round end.
const CAP_STEPS: usize = 12;
/// From Sunday.
const INITIALS: [&str; 7] = ["D", "L", "M", "X", "J", "V", "S"];
const ROMAN: [&str; 12] = [
    "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII",
];

pub struct Card {
    pub hwnd: HWND,
    /// Shows something that changes with the music.
    pub musical: bool,
    _target: DesktopWindowTarget,
    theme: Theme,
    spec: Spec,
    body: ContainerVisual,
    /// Where `body` goes inside the window: the rest is for the shadow.
    margin: f32,
    canvas: Canvas,
    waves: Vec<Wave>,
    zones: Vec<Zone>,
    hover: Option<usize>,
    /// How many months from today its calendar is, and when it was last touched.
    months: i32,
    touched: Instant,
    /// `None` until it has to decide.
    visible: Option<bool>,
    shown: String,
}

/// Something to press: which element, and where in the window.
struct Zone {
    element: usize,
    area: RECT,
}

/// What a click asks for.
pub enum Request {
    Do(Action),
    /// Jump to this part of the song, from 0 to 1.
    Seek(f32),
}

/// What is on a card besides the data.
#[derive(Clone, Copy, Default)]
pub struct Look<'a> {
    /// Draws the waves like this. In the scene they have their own texture.
    pub wave: Option<&'a Levels>,
    /// The element under the mouse.
    pub hover: Option<usize>,
    /// How many months from today the calendar is.
    pub months: i32,
}

impl Card {
    pub fn new(ui: &Ui, screen: RECT, theme: &Theme, spec: &Spec) -> Result<Self> {
        let (w, h) = (ui.px(spec.width), ui.px(spec.height));
        let (x, y) = corner(ui.scale, screen, spec);
        let material = spec.surface.as_ref().map(|s| (s, theme.material(s)));
        // Hueco para la sombra.
        let m = material.map_or(0.0, |(_, m)| ui.px(m.margin() + 3.0));
        let zones = zones(ui, spec, m);
        let role = if spec.movable {
            Role::Widget
        } else if zones.is_empty() {
            Role::Ghost
        } else {
            Role::Board
        };
        let hwnd = create_window(
            role,
            RECT {
                left: (x - m) as i32,
                top: (y - m) as i32,
                right: (x + w + m) as i32,
                bottom: (y + h + m) as i32,
            },
            false,
        )?;
        let root = ui.c.CreateContainerVisual()?;
        let body = ui.c.CreateContainerVisual()?;
        let canvas = ui.canvas(w, h)?;
        if let Some((surface, material)) = material {
            let panel = Panel::new(ui, w, h, surface, material, None)?;
            body.Children()?.InsertAtTop(&panel.root)?;
        }
        body.Children()?.InsertAtTop(&canvas.visual)?;
        let mut waves = Vec::new();
        for element in &spec.content {
            if let Element::Wave(spec) = element {
                let wave = Wave::new(ui, spec)?;
                body.Children()?.InsertAtTop(&wave.canvas.visual)?;
                waves.push(wave);
            }
        }
        root.Children()?.InsertAtTop(&body)?;
        let target = ui.attach(hwnd, &root)?;
        to_back(hwnd)?;
        set_zones(hwnd, zones.iter().map(|z| z.area).collect());
        let mut card = Self {
            hwnd,
            musical: spec.when == When::Music || spec.content.iter().any(Element::is_musical),
            _target: target,
            theme: theme.clone(),
            spec: spec.clone(),
            body,
            margin: m,
            canvas,
            waves,
            zones,
            hover: None,
            months: 0,
            touched: Instant::now(),
            visible: None,
            shown: String::new(),
        };
        if spec.when == When::Always {
            card.show(ui, true)?;
        } else {
            show_window(hwnd, false);
        }
        Ok(card)
    }

    fn show(&mut self, ui: &Ui, visible: bool) -> Result<()> {
        // The theme's delay is for when everything comes in together.
        let first = self.visible.is_none();
        self.visible = Some(visible);
        if visible {
            let enter = self.spec.enter.as_ref().map(|e| Enter {
                delay: if first { e.delay } else { 0 },
                ..e.clone()
            });
            let to = v3(self.margin, self.margin);
            ui.enter(&self.body.cast()?, to, enter.as_ref())?;
        }
        show_window(self.hwnd, visible);
        Ok(())
    }

    /// `now`: without waiting for its turn.
    pub fn update(&mut self, ui: &Ui, facts: &Facts, now: bool) -> Result<()> {
        if self.spec.when == When::Music {
            let wanted = facts.song().is_some();
            if self.visible.unwrap_or(false) != wanted {
                self.show(ui, wanted)?;
            }
            if !wanted {
                return Ok(());
            }
        }
        let due = facts.now.second.is_multiple_of(self.spec.every);
        let forgotten = self.hover.is_none() && self.touched.elapsed() > BACK;
        if forgotten {
            self.months = 0;
        }
        if !self.shown.is_empty() && !due && !now {
            return Ok(());
        }
        // Lo que se vería ahora mismo, para no repintar si es lo de antes.
        let song = facts.song();
        let key: String = self
            .spec
            .content
            .iter()
            .map(|e| match e {
                Element::Text(t) => facts.fill_in(&t.text, view(&t.zone, self.months)) + "\n",
                Element::Ring(r) => format!("{:.2}\n", facts.gauge(r.value)),
                Element::Line(l) => format!("{:.3}\n", facts.gauge(l.value)),
                Element::Cover(_) => {
                    let cover = song.and_then(|s| s.cover.as_ref()).map(Arc::as_ptr);
                    format!("{cover:?}\n")
                }
                Element::Button(b) => {
                    let playing = song.is_some_and(|s| s.playing);
                    format!("{playing} {}\n", works(b.action, facts))
                }
                Element::Calendar(_) => {
                    let now = facts.now;
                    format!("{} {} {}\n", now.year, now.month, now.day)
                }
                Element::Hand(h) => format!("{:.4}\n", turn(h, facts)),
                Element::Panel(_) | Element::Wave(_) | Element::Ticks(_) | Element::Numerals(_) => {
                    "\n".into()
                }
            })
            .chain([format!("{:?} {}", self.hover, self.months)])
            .collect();
        if key == self.shown {
            return Ok(());
        }
        let look = Look {
            wave: None,
            hover: self.hover,
            months: self.months,
        };
        ui.draw(&self.canvas, |pen| {
            paint(pen, &self.theme, &self.spec, facts, look)
        })?;
        self.shown = key;
        Ok(())
    }

    fn zone(&self, x: f32, y: f32) -> Option<&Zone> {
        self.zones.iter().find(|z| contains(&z.area, x, y))
    }

    pub fn point(&mut self, ui: &Ui, facts: &Facts, at: Option<(f32, f32)>) -> Result<()> {
        let hover = at.and_then(|(x, y)| self.zone(x, y)).map(|z| z.element);
        if hover == self.hover {
            return Ok(());
        }
        self.hover = hover;
        self.touched = Instant::now();
        self.update(ui, facts, true)
    }

    /// What it asks for. Its own calendar, it moves by itself.
    pub fn press(&mut self, ui: &Ui, facts: &Facts, x: f32, y: f32) -> Result<Option<Request>> {
        let Some(zone) = self.zone(x, y) else {
            return Ok(None);
        };
        Ok(match &self.spec.content[zone.element] {
            Element::Button(b) => match b.action.months() {
                Some(months) => {
                    self.months = (self.months + months).clamp(-MONTHS_MAX, MONTHS_MAX);
                    self.touched = Instant::now();
                    self.update(ui, facts, true)?;
                    None
                }
                None => Some(Request::Do(b.action)),
            },
            _ => {
                let (from, to) = (zone.area.left as f32, zone.area.right as f32);
                Some(Request::Seek(((x - from) / (to - from)).clamp(0.0, 1.0)))
            }
        })
    }

    pub fn shows_wave(&self) -> bool {
        self.visible == Some(true) && !self.waves.is_empty()
    }

    /// Returns whether some wave has yet to come to rest.
    pub fn wave(&mut self, ui: &Ui, levels: &Levels, dt: f32) -> Result<bool> {
        let mut moving = false;
        for wave in &mut self.waves {
            moving |= wave.tick(ui, levels, dt)?;
        }
        Ok(moving)
    }
}

fn view(zone: &Option<String>, months: i32) -> View<'_> {
    View {
        zone: zone.as_deref(),
        months,
    }
}

/// Whether that button would do something now.
fn works(action: Action, facts: &Facts) -> bool {
    let song = |f: fn(&Song) -> bool| facts.song().is_some_and(f);
    match action {
        Action::PlayPause => song(|s| s.toggle),
        Action::Next => song(|s| s.next),
        Action::Previous => song(|s| s.previous),
        Action::PreviousMonth | Action::NextMonth => true,
    }
}

/// Where a hand points to: the part of a whole turn, from 12.
fn turn(hand: &Hand, facts: &Facts) -> f32 {
    let now = facts.now_in(hand.zone.as_deref());
    match hand.value {
        HandValue::Hour => (now.hour % 12 * 60 + now.minute) as f32 / 720.0,
        HandValue::Minute => now.minute as f32 / 60.0,
        HandValue::Second => now.second as f32 / 60.0,
    }
}

/// From the centre of a dial: that far towards that part of the turn.
fn around(centre: Vector2, turn: f32, far: f32) -> Vector2 {
    let (sin, cos) = (turn * TAU).sin_cos();
    v2(centre.x + far * sin, centre.y - far * cos)
}

/// A straight bar along a radius, from one distance to another, as wide as said at each end.
fn paint_spoke(
    pen: &Pen,
    (centre, turn): (Vector2, f32),
    (from, to): (f32, f32),
    (wide, tip): (f32, f32),
    round: bool,
    color: windows::UI::Color,
) -> Result<()> {
    let (sin, cos) = (turn * TAU).sin_cos();
    let corner = |far: f32, side: f32| {
        v2(
            centre.x + far * sin + side * cos,
            centre.y - far * cos + side * sin,
        )
    };
    let shape: Vec<Vector2> = if round {
        // One outline for all: with a translucent colour, two that overlap would show.
        // The ends are inside the length.
        let (from, to) = (from + wide / 2.0, to - tip / 2.0);
        let half = |at: f32, r: f32, start: f32| {
            (0..=CAP_STEPS).map(move |i| {
                let (s, c) = (start + PI * i as f32 / CAP_STEPS as f32).sin_cos();
                corner(at + r * s, -r * c)
            })
        };
        half(to.max(from), tip / 2.0, 0.0)
            .chain(half(from, wide / 2.0, PI))
            .collect()
    } else {
        vec![
            corner(from, -wide / 2.0),
            corner(to, -tip / 2.0),
            corner(to, tip / 2.0),
            corner(from, wide / 2.0),
        ]
    };
    let shape = pen.polygon(&shape, &vec![0.0; shape.len()])?;
    pen.fill(&shape, &pen.ink(color)?);
    Ok(())
}

fn paint_hand(pen: &Pen, hand: &Hand, facts: &Facts) -> Result<()> {
    let s = pen.scale;
    let centre = v2(hand.x * s, hand.y * s);
    let wide = hand.thickness * s;
    let tip = hand.tip.unwrap_or(hand.thickness) * s;
    let color = hand.color.into();
    let spoke = (centre, turn(hand, facts));
    let ends = (-hand.tail * s, hand.length * s);
    paint_spoke(pen, spoke, ends, (wide, tip), hand.round, color)?;
    if hand.cap > 0.0 {
        let r = hand.cap * s;
        pen.round(centre.x - r, centre.y - r, 2.0 * r, 2.0 * r, r, color)?;
    }
    Ok(())
}

fn paint_ticks(pen: &Pen, t: &Ticks) -> Result<()> {
    let s = pen.scale;
    let centre = v2(t.x * s, t.y * s);
    let ends = ((t.radius - t.length) * s, t.radius * s);
    let wide = t.thickness * s;
    for i in 0..t.count {
        let spoke = (centre, i as f32 / t.count as f32);
        paint_spoke(pen, spoke, ends, (wide, wide), t.round, t.color.into())?;
    }
    Ok(())
}

fn paint_numerals(pen: &Pen, n: &Numerals) -> Result<()> {
    let centre = v2(n.x * pen.scale, n.y * pen.scale);
    for hour in (1..=12usize).filter(|h| !n.quarters || h % 3 == 0) {
        let at = around(centre, hour as f32 / 12.0, n.radius * pen.scale);
        let arabic = hour.to_string();
        let text = if n.roman { ROMAN[hour - 1] } else { &arabic };
        pen.write(text, at, &n.style, Align::Center)?;
    }
    Ok(())
}

fn paint_calendar(pen: &Pen, c: &Calendar, facts: &Facts, months: i32) -> Result<()> {
    let s = pen.scale;
    let first = first_weekday();
    let (year, month) = facts.now.month_at(months);
    let days = month_grid(year, month, first);
    let header = c.weekdays.is_some() as usize;
    let rows = days.len() / 7 + header;
    let (wide, high) = (c.width * s / 7.0, c.height * s / rows as f32);
    let cell = |column: usize, row: usize| {
        v2(
            c.x * s + wide * (column as f32 + 0.5),
            c.y * s + high * (row as f32 + 0.5),
        )
    };
    if let Some(style) = &c.weekdays {
        for column in 0..7 {
            let name = INITIALS[(first as usize + column) % 7];
            pen.write(name, cell(column, 0), style, Align::Center)?;
        }
    }
    for (i, day) in days.iter().enumerate() {
        let at = cell(i % 7, i / 7 + header);
        let mut style = c.style.clone();
        if let (Some(color), 0 | 6) = (c.weekend, day.weekday) {
            style.color = color;
        }
        if !day.inside {
            let Some(color) = c.outside else { continue };
            style.color = color;
        } else if months == 0 && day.day == facts.now.day {
            let t = &c.today;
            let side = pen.px(t.size);
            let radius = t.radius.map_or(side / 2.0, |r| (r * s).min(side / 2.0));
            let corner = v2(at.x - side / 2.0, at.y - side / 2.0);
            let shape = pen.rounded(corner, v2(side, side), radius)?;
            let ink = pen.ink(t.color.into())?;
            match t.outline {
                Some(thick) => pen.outline(&shape, &ink, thick * s),
                None => pen.fill(&shape, &ink),
            }
            style.color = t.text.unwrap_or(style.color);
        }
        pen.write(&day.day.to_string(), at, &style, Align::Center)?;
    }
    Ok(())
}

/// What can be pressed, in pixels from the corner of a window with that margin.
fn zones(ui: &Ui, spec: &Spec, margin: f32) -> Vec<Zone> {
    let area = |x: f32, y: f32, w: f32, h: f32| RECT {
        left: (margin + ui.px(x - w / 2.0)) as i32,
        top: (margin + ui.px(y - h / 2.0)) as i32,
        right: (margin + ui.px(x + w / 2.0)) as i32,
        bottom: (margin + ui.px(y + h / 2.0)) as i32,
    };
    let elements = spec.content.iter().enumerate();
    elements
        .filter_map(|(element, e)| {
            let area = match e {
                Element::Button(b) => area(b.x, b.y, b.side(), b.side()),
                Element::Line(l) if l.value == Gauge::Song => {
                    let high = l.thickness.max(SEEK_HEIGHT);
                    area(l.x + l.width / 2.0, l.y, l.width, high)
                }
                _ => return None,
            };
            Some(Zone { element, area })
        })
        .collect()
}

/// A sound wave with its own texture: it changes at every frame, and the card does not.
struct Wave {
    spec: WaveSpec,
    canvas: Canvas,
    levels: Levels,
}

impl Wave {
    fn new(ui: &Ui, spec: &WaveSpec) -> Result<Self> {
        // The round ends and the line stand out a little.
        let pad = ui.px(spec.thickness);
        let (w, h) = (ui.px(spec.width), ui.px(spec.height));
        let canvas = ui.canvas(w + 2.0 * pad, h + 2.0 * pad)?;
        let (x, y) = (ui.px(spec.x), ui.px(spec.y));
        canvas
            .visual
            .SetOffset(v3(x - pad, (y - h / 2.0).round() - pad))?;
        let wave = Self {
            spec: spec.clone(),
            canvas,
            levels: REST,
        };
        wave.draw(ui)?;
        Ok(wave)
    }

    fn draw(&self, ui: &Ui) -> Result<()> {
        let pad = ui.px(self.spec.thickness);
        let middle = pad + ui.px(self.spec.height) / 2.0;
        ui.draw(&self.canvas, |pen| {
            paint_wave(pen, v2(pad, middle), &self.spec, &self.levels)
        })
    }

    fn tick(&mut self, ui: &Ui, to: &Levels, dt: f32) -> Result<bool> {
        if self.levels == REST && *to == REST {
            return Ok(false);
        }
        for (now, to) in self.levels.iter_mut().zip(to) {
            // Up at once, down slowly: the eye follows it better.
            let speed = if to > now { 30.0 } else { 9.0 };
            *now += (to - *now) * (1.0 - (-dt * speed).exp());
        }
        if *to == REST && self.levels.iter().all(|v| *v < 0.01) {
            self.levels = REST;
        }
        self.draw(ui)?;
        Ok(self.levels != REST)
    }
}

/// `at`: the left end, at half its height.
fn paint_wave(pen: &Pen, at: Vector2, spec: &WaveSpec, levels: &Levels) -> Result<()> {
    let (w, h) = (pen.px(spec.width), pen.px(spec.height));
    let thick = pen.px(spec.thickness).max(1.0);
    let n = spec.bars as usize;
    let color = spec.color.into();
    // Each bar takes its share of the bands.
    let level = |i: usize| {
        let from = i * BANDS / n;
        let to = ((i + 1) * BANDS / n).max(from + 1);
        levels[from..to].iter().sum::<f32>() / (to - from) as f32
    };
    if spec.shape == WaveShape::Line {
        // Each crest to one side, and both ends still.
        let step = w / (n + 1) as f32;
        let points: Vec<Vector2> = (0..n + 2)
            .map(|i| {
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                let high = match i {
                    0 => 0.0,
                    i if i == n + 1 => 0.0,
                    i => level(i - 1) * (std::f32::consts::PI * i as f32 / (n + 1) as f32).sin(),
                };
                v2(
                    at.x + step * i as f32,
                    at.y + side * high * (h - thick) / 2.0,
                )
            })
            .collect();
        return pen.curve(&points, false, thick, color);
    }
    let step = (w - thick) / (n - 1).max(1) as f32;
    for i in 0..n {
        let high = (level(i) * h).max(thick);
        let top = match spec.shape {
            WaveShape::Columns => at.y + h / 2.0 - high,
            _ => at.y - high / 2.0,
        };
        let radius = if spec.round { thick / 2.0 } else { 0.0 };
        pen.round(at.x + step * i as f32, top, thick, high, radius, color)?;
    }
    Ok(())
}

fn paint_cover(pen: &Pen, art: &CoverArt, facts: &Facts) -> Result<()> {
    let (at, side) = (v2(pen.px(art.x), pen.px(art.y)), pen.px(art.size));
    let shape = pen.rounded(at, v2(side, side), art.radius * pen.scale)?;
    let Some(cover) = facts.song().and_then(|s| s.cover.as_deref()) else {
        pen.fill(&shape, &pen.ink(art.empty.into())?);
        let c = art.empty;
        let bright = c.r as u32 * 3 + c.g as u32 * 6 + c.b as u32 > 1275;
        let shade = if bright { 0 } else { 255 };
        let note = TextStyle {
            font: Some("Segoe Fluent Icons".into()),
            size: art.size * 0.36,
            weight: 400,
            italic: false,
            color: slopuify::theme::Rgba {
                r: shade,
                g: shade,
                b: shade,
                a: 130,
            },
        };
        let middle = v2(at.x + side / 2.0, at.y + side / 2.0);
        pen.write("\u{E8D6}", middle, &note, slopuify::theme::Align::Center)?;
        return Ok(());
    };
    pen.clipped(&shape, || match &art.print {
        Some(p) => {
            let rgb = |c: slopuify::theme::Rgb| [c.r, c.g, c.b];
            pen.image(&cover.printed(rgb(p.ink), rgb(p.paper)), at, side)
        }
        None => pen.image(cover, at, side),
    })
}

fn paint_button(pen: &Pen, b: &Button, facts: &Facts, hover: bool) -> Result<()> {
    let works = works(b.action, facts);
    let hover = hover && works;
    let mut color = b.hover.filter(|_| hover).unwrap_or(b.color);
    if !works {
        color.a = (color.a as f32 * OFF) as u8;
    }
    let size = b.size * pen.scale * if hover { GROW } else { 1.0 };
    let at = v2(b.x * pen.scale, b.y * pen.scale);
    let ink = pen.ink(color.into())?;
    // Corners measured from the centre, with the height as the unit.
    let draw = |points: &[[f32; 2]]| {
        let points: Vec<_> = points
            .iter()
            .map(|[x, y]| v2(at.x + x * size, at.y + y * size))
            .collect();
        let shape = pen.polygon(&points, &vec![size * 0.09; points.len()])?;
        pen.fill(&shape, &ink);
        Ok(())
    };
    let block = |x: f32, w: f32, h: f32| {
        let (top, bottom) = (-h / 2.0, h / 2.0);
        draw(&[[x, top], [x + w, top], [x + w, bottom], [x, bottom]])
    };
    match b.action {
        Action::PlayPause if facts.song().is_some_and(|s| s.playing) => {
            block(-0.38, 0.28, 0.94)?;
            block(0.10, 0.28, 0.94)
        }
        // Its weight is to the left: a little to the right, it looks centred.
        Action::PlayPause => draw(&[[-0.34, -0.52], [0.54, 0.0], [-0.34, 0.52]]),
        Action::Next => {
            draw(&[[-0.48, -0.44], [0.28, 0.0], [-0.48, 0.44]])?;
            block(0.30, 0.17, 0.84)
        }
        Action::Previous => {
            draw(&[[0.48, -0.44], [-0.28, 0.0], [0.48, 0.44]])?;
            block(-0.47, 0.17, 0.84)
        }
        Action::PreviousMonth | Action::NextMonth => {
            let side = if b.action == Action::NextMonth {
                1.0
            } else {
                -1.0
            };
            let half = [[-0.24, -0.34], [-0.12, -0.46], [0.34, 0.0]];
            let rest = [[-0.12, 0.46], [-0.24, 0.34], [0.1, 0.0]];
            let points: Vec<[f32; 2]> = half
                .into_iter()
                .chain(rest)
                .map(|[x, y]| [x * side, y])
                .collect();
            draw(&points)
        }
    }
}

/// El contenido de la tarjeta, desde su esquina.
pub fn paint(pen: &Pen, theme: &Theme, spec: &Spec, facts: &Facts, look: Look) -> Result<()> {
    for (i, element) in spec.content.iter().enumerate() {
        match element {
            Element::Text(t) => {
                let at = v2(t.x * pen.scale, t.y * pen.scale);
                let mut text = facts.fill_in(&t.text, view(&t.zone, look.months));
                if let Some(room) = t.max_width {
                    text = pen.shorten(&text, &t.style, room * pen.scale)?;
                }
                pen.write(&text, at, &t.style, t.align)?;
            }
            Element::Ring(r) => pen.ring(
                v2(r.x * pen.scale, r.y * pen.scale),
                pen.px(r.radius),
                pen.px(r.thickness).max(1.0),
                facts.gauge(r.value),
                [r.color.into(), r.track.into()],
            )?,
            Element::Line(l) => {
                let (x, y, w) = (pen.px(l.x), pen.px(l.y), pen.px(l.width));
                let part = facts.gauge(l.value).clamp(0.0, 1.0);
                for (w, thick, color) in [
                    (w, l.track_thickness.unwrap_or(l.thickness), l.track),
                    (w * part, l.thickness, l.color),
                ] {
                    let thick = pen.px(thick).max(1.0);
                    // Con los extremos redondos, por poco que marque sigue siendo un punto.
                    let (w, r) = if l.round {
                        (w.max(thick), thick / 2.0)
                    } else {
                        (w, 0.0)
                    };
                    pen.round(x, y - thick / 2.0, w, thick, r, color.into())?;
                }
            }
            Element::Panel(p) => {
                let (at, size) = (v2(p.x, p.y), v2(p.width, p.height));
                let px = |v: Vector2| v2(pen.px(v.x), pen.px(v.y));
                let material = theme.material(&p.surface);
                pen.surface(px(at), px(size), &p.surface, material, None)?;
            }
            Element::Cover(art) => paint_cover(pen, art, facts)?,
            Element::Button(b) => paint_button(pen, b, facts, look.hover == Some(i))?,
            Element::Calendar(c) => paint_calendar(pen, c, facts, look.months)?,
            Element::Hand(h) => paint_hand(pen, h, facts)?,
            Element::Ticks(t) => paint_ticks(pen, t)?,
            Element::Numerals(n) => paint_numerals(pen, n)?,
            Element::Wave(_) => {}
        }
    }
    let Some(levels) = look.wave else {
        return Ok(());
    };
    // Last, as in the scene, where they go over everything else.
    for element in &spec.content {
        if let Element::Wave(w) = element {
            paint_wave(pen, v2(pen.px(w.x), pen.px(w.y)), w, levels)?;
        }
    }
    Ok(())
}

/// Esquina superior izquierda de la tarjeta en la pantalla.
pub fn corner(scale: f32, screen: RECT, spec: &Spec) -> (f32, f32) {
    use Anchor::*;
    let px = |v: f32| (v * scale).round();
    let (w, h) = (px(spec.width), px(spec.height));
    // -1 al principio, 0 en el centro, 1 al final.
    let (across, down) = match spec.anchor {
        TopLeft => (-1, -1),
        Top => (0, -1),
        TopRight => (1, -1),
        Left => (-1, 0),
        Center => (0, 0),
        Right => (1, 0),
        BottomLeft => (-1, 1),
        Bottom => (0, 1),
        BottomRight => (1, 1),
    };
    let place = |start: i32, end: i32, side: i32, offset: f32, size: f32| {
        let (start, end, offset) = (start as f32, end as f32, px(offset));
        match side {
            -1 => start + offset,
            0 => ((start + end - size) / 2.0).round() + offset,
            _ => end - offset - size,
        }
    };
    (
        place(screen.left, screen.right, across, spec.x, w),
        place(screen.top, screen.bottom, down, spec.y, h),
    )
}
