//! Escena glassmorphislop: todo flota y todo es cristal.

use windows::{Win32::Foundation::RECT, core::Result};

use crate::{Cover, Scene, dock::Dock, hud::*, shelf::Rack, ui::*};

pub struct Slop {
    time: Widget,
    rings: Widget,
    sky: Sky,
    bar: Bar,
    dock: Dock,
    bar_end: f32,
}

impl Slop {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let right = screen.right as f32 - ui.px(50.0);
        let (w, top) = (ui.px(340.0), screen.top as f32 + ui.px(96.0));
        // Lo último que se manda al fondo queda más atrás: el cielo va al final.
        Ok(Self {
            time: Widget::new(ui, right - w, top, w, ui.px(190.0), 550)?,
            rings: Widget::new(ui, right - w, top + ui.px(212.0), w, ui.px(160.0), 700)?,
            sky: Sky::new(ui, screen)?,
            bar: Bar::new(ui, screen)?,
            dock: Dock::new(ui, screen)?,
            bar_end: screen.top as f32 + ui.px(60.0),
        })
    }
}

impl Scene for Slop {
    fn pointer(&mut self, at: Option<(f32, f32)>) -> Result<()> {
        self.dock.pointer(at)
    }

    fn click(&mut self) {
        self.dock.click();
    }

    fn tap(&mut self, x: f32, y: f32) -> bool {
        let on_bar = y < self.bar_end;
        if on_bar {
            self.bar.tap(x);
        }
        on_bar
    }

    fn rack(&mut self) -> &mut dyn Rack {
        &mut self.dock.shelf
    }

    fn sync(&mut self, ui: &Ui) -> Result<bool> {
        self.dock.sync(ui)
    }

    fn second(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        self.time.clock(ui)?;
        self.rings.load(ui, load)?;
        self.front(ui, load)
    }

    fn front(&mut self, ui: &Ui, load: &Load) -> Result<()> {
        self.bar.update(ui, load)
    }

    fn tick(&mut self, dt: f32) -> Result<bool> {
        self.dock.tick(dt)
    }

    fn cover(&mut self, cover: &Cover) {
        self.sky.pause(*cover != Cover::None);
        let visible = *cover != Cover::Fullscreen;
        self.dock.show(visible);
        self.bar.show(visible);
    }
}
