//! La escena: monta las piezas que pide el tema. No sabe de ningún tema concreto.

use slopuify::{
    desktop,
    system::with_transparency,
    theme::{Dock as DockSpec, Length, Piece, Side, Theme},
};
use windows::{
    Win32::Foundation::{HWND, RECT},
    core::Result,
};

use super::{
    Cover,
    background::Background,
    bar::Bar,
    card::{Card, Request},
    dock::Dock,
    facts::Facts,
    search::Spot,
    shelf::Rack,
    sound::Levels,
    ui::*,
};

pub struct Scene {
    dock: Dock,
    bars: Vec<Bar>,
    cards: Vec<Card>,
    background: Option<Background>,
    /// Whether a window hides the desktop, and with it whatever moves there.
    covered: bool,
}

/// Un dock lateral de borde a borde se queda la esquina: las barras empiezan tras él.
pub fn beside(screen: RECT, dock: &DockSpec, scale: f32) -> RECT {
    let mut area = screen;
    if dock.length == Length::Full {
        let taken = ((dock.thickness + 2.0 * dock.margin) * scale).round() as i32;
        match dock.edge {
            Side::Left => area.left += taken,
            Side::Right => area.right -= taken,
            Side::Top | Side::Bottom => {}
        }
    }
    area
}

/// El mismo tema, con todo ya en su sitio.
fn still(theme: &Theme) -> Theme {
    let mut theme = theme.clone();
    for piece in &mut theme.pieces {
        match piece {
            Piece::Dock(d) => d.enter = None,
            Piece::Bar(b) => b.enter = None,
            Piece::Card(c) => c.enter = None,
        }
    }
    theme
}

impl Scene {
    pub fn new(ui: &mut Ui, screen: RECT, theme: &Theme) -> Result<Self> {
        Self::build(ui, screen, theme, None)
    }

    /// Como `new`, pero sin entradas y con el fondo que ya había: para cambiar un ajuste
    /// sin que parezca que se pone otro tema.
    pub fn again(
        ui: &mut Ui,
        screen: RECT,
        theme: &Theme,
        kept: Option<Background>,
    ) -> Result<Self> {
        Self::build(ui, screen, &still(theme), kept)
    }

    pub fn take_background(&mut self) -> Option<Background> {
        self.background.take()
    }

    fn build(ui: &mut Ui, screen: RECT, theme: &Theme, kept: Option<Background>) -> Result<Self> {
        if !offscreen() && theme.materials.values().any(|m| m.blur) {
            // Los colores de Windows llegan después que las piezas. Si el cristal nace con
            // las transparencias apagadas, se queda en negro aunque luego se enciendan.
            with_transparency(|| Self::mount(ui, screen, theme, kept))
        } else {
            Self::mount(ui, screen, theme, kept)
        }
    }

    fn mount(ui: &mut Ui, screen: RECT, theme: &Theme, kept: Option<Background>) -> Result<Self> {
        ui.font = theme.font.clone();
        let ui = &*ui;
        let area = beside(screen, theme.dock(), ui.scale);
        let (mut bars, mut cards) = (Vec::new(), Vec::new());
        for piece in &theme.pieces {
            match piece {
                Piece::Bar(b) if b.visible => bars.push(Bar::new(ui, area, theme, b)?),
                Piece::Card(c) if c.visible => cards.push(Card::new(ui, screen, theme, c)?),
                Piece::Bar(_) | Piece::Card(_) | Piece::Dock(_) => {}
            }
        }
        // Lo último que se manda al fondo queda más atrás: después de las tarjetas.
        let background = match (kept, &theme.background) {
            (Some(mut kept), _) => {
                kept.place(theme.desktop_icons)?;
                Some(kept)
            }
            (None, Some(b)) => {
                let picture = theme.picture.as_deref();
                Some(Background::new(
                    ui,
                    screen,
                    b,
                    picture,
                    theme.desktop_icons,
                )?)
            }
            (None, None) => None,
        };
        if !offscreen() {
            // Con fondo propio basta con taparlos.
            desktop::show_icons(theme.desktop_icons || background.is_some());
        }
        Ok(Self {
            dock: Dock::new(ui, screen, theme)?,
            bars,
            cards,
            background,
            covered: false,
        })
    }

    pub fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        self.dock.pointer(at)
    }

    /// Dónde poner el buscador de Windows.
    pub fn search_spot(&self) -> Spot {
        let mut spot = self.dock.search_spot();
        for bar in &self.bars {
            bar.keep_clear(&mut spot.free);
        }
        spot
    }

    /// Mientras `on`, el dock no se esconde.
    /// Devuelve si eso cambia algo.
    pub fn hold(&mut self, on: bool) -> bool {
        self.dock.hold(on)
    }

    pub fn watch_bin(&mut self, ui: &Ui, now: bool) -> Result<bool> {
        self.dock.watch_bin(ui, now)
    }

    /// Si hay que mirar de vez en cuando qué tiene detrás el dock.
    pub fn minds_behind(&self) -> bool {
        self.dock.glow_reach.is_some()
    }

    /// Mira si el dock tiene una ventana detrás. Devuelve si ha cambiado.
    pub fn look_behind(&mut self) -> bool {
        self.dock.look_behind()
    }

    pub fn click(&mut self) {
        self.dock.click();
    }

    /// Un clic fuera de la balda. Devuelve si cayó en algo que lo atiende.
    pub fn tap(&mut self, x: f32, y: f32) -> bool {
        self.dock.tap(x, y) || self.bars.iter().any(|b| b.tap(x, y))
    }

    pub fn rack(&mut self) -> &mut dyn Rack {
        &mut self.dock.shelf
    }

    /// Pone el dock al día con las apps. Devuelve si hay algo que animar.
    pub fn sync(&mut self, ui: &Ui) -> Result<bool> {
        self.dock.sync(ui)
    }

    pub fn second(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        self.dock.clock(ui, facts)?;
        if let Some(b) = &mut self.background {
            b.watch();
        }
        for card in &mut self.cards {
            card.update(ui, facts, false)?;
        }
        self.front(ui, facts)
    }

    /// The song has changed, or whether it plays.
    pub fn music(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        for card in self.cards.iter_mut().filter(|c| c.musical) {
            card.update(ui, facts, true)?;
        }
        self.front(ui, facts)
    }

    /// The mouse over the buttons of a card; `None` when it leaves.
    pub fn point(
        &mut self,
        ui: &Ui,
        facts: &Facts,
        window: HWND,
        at: Option<(f32, f32)>,
    ) -> Result<()> {
        match self.cards.iter_mut().find(|c| c.hwnd == window) {
            Some(card) => card.point(ui, facts, at),
            None => Ok(()),
        }
    }

    /// What a click on a card asks for.
    pub fn press(
        &mut self,
        ui: &Ui,
        facts: &Facts,
        window: HWND,
        x: f32,
        y: f32,
    ) -> Result<Option<Request>> {
        match self.cards.iter_mut().find(|c| c.hwnd == window) {
            Some(card) => card.press(ui, facts, x, y),
            None => Ok(None),
        }
    }

    /// Whether there is a sound wave that can be seen now.
    pub fn shows_wave(&self) -> bool {
        !self.covered && self.cards.iter().any(Card::shows_wave)
    }

    /// Moves the waves towards those levels. Returns whether they have yet to come to rest.
    pub fn wave(&mut self, ui: &Ui, levels: &Levels, dt: f32) -> Result<bool> {
        let mut moving = false;
        for card in &mut self.cards {
            moving |= card.wave(ui, levels, dt)?;
        }
        Ok(moving)
    }

    /// Ha cambiado la app activa.
    pub fn front(&mut self, ui: &Ui, facts: &Facts) -> Result<()> {
        self.bars.iter_mut().try_for_each(|b| b.update(ui, facts))
    }

    /// Un fotograma. Devuelve si queda algo moviéndose.
    pub fn tick(&mut self, dt: f32) -> Result<bool> {
        self.dock.tick(dt)
    }

    pub fn cover(&mut self, cover: &Cover) {
        if let Some(b) = &mut self.background {
            b.pause(*cover != Cover::None);
        }
        self.covered = *cover != Cover::None;
        let visible = *cover != Cover::Fullscreen;
        self.dock.show(visible);
        self.bars.iter().for_each(|b| b.show(visible));
    }
}
