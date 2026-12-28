//! El dock: magnificación, rebote al abrir y punto en las apps abiertas.

use windows::{
    UI::Composition::{Desktop::DesktopWindowTarget, ShapeVisual},
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
        UI::WindowsAndMessaging::*,
    },
    core::Result,
};

use crate::{
    apps::{self, App},
    ui::*,
};

const ICON: f32 = 52.0;
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
const HEIGHT: f32 = 78.0;
const GROW: f32 = 0.6;
const REACH: f32 = 74.0;
/// Espacio sobre el dock para iconos ampliados y etiquetas.
const HEADROOM: f32 = 100.0;
const LABEL_H: f32 = 30.0;

struct Item {
    app: App,
    icon: Canvas,
    label: Canvas,
    label_w: f32,
    dot: ShapeVisual,
    size: f32,
    glow: f32,
    bounce: f32,
    open: bool,
}

pub struct Dock {
    _target: DesktopWindowTarget,
    pub hwnd: HWND,
    input: HWND,
    panel: Panel,
    items: Vec<Item>,
    /// Centro horizontal en la pantalla y línea inferior del dock.
    center: f32,
    window_w: f32,
    bottom: f32,
    cursor: Option<f32>,
    scale: f32,
}

impl Dock {
    pub fn new(ui: &Ui, screen: RECT) -> Result<Self> {
        let apps = apps::installed(ui.px(ICON * (1.0 + GROW)) as i32);
        let n = apps.len() as f32;
        let wide = n * ICON + (n - 1.0) * GAP + 2.0 * PAD + 220.0;
        let (w, h) = (ui.px(wide), ui.px(HEADROOM + HEIGHT + 24.0));
        let center = (screen.left + screen.right) as f32 / 2.0;
        let bottom = screen.bottom as f32 - ui.px(14.0);
        let top = bottom - ui.px(HEADROOM + HEIGHT);
        let left = (center - w / 2.0).round();
        let rect = RECT {
            left: left as i32,
            top: top as i32,
            right: (left + w) as i32,
            bottom: (top + h) as i32,
        };
        let hwnd = create_window(Role::Ghost, rect, true)?;
        let input = create_window(Role::DockInput, rect, true)?;

        let root = ui.c.CreateContainerVisual()?;
        let layers = root.Children()?;
        let panel = Panel::new(ui, 100.0, ui.px(HEIGHT), ui.px(26.0), rgba(12, 14, 40, 70))?;
        layers.InsertAtTop(&panel.root)?;

        let mut items = Vec::new();
        for app in apps {
            let big = ui.px(ICON * (1.0 + GROW));
            let icon = ui.canvas(big, big)?;
            ui.draw(&icon, |pen| {
                let size = app.icon.size;
                let format = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                let dest = D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: big,
                    bottom: big,
                };
                // SAFETY: `data` contiene size × size píxeles de 4 bytes.
                unsafe {
                    let bitmap = pen.dc.CreateBitmap(
                        D2D_SIZE_U {
                            width: size,
                            height: size,
                        },
                        Some(app.icon.data.as_ptr().cast()),
                        size * 4,
                        &format,
                    )?;
                    pen.dc.DrawBitmap(
                        &bitmap,
                        Some(&dest),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                Ok(())
            })?;

            // La etiqueta se mide dibujándola una vez y después se pinta a medida.
            let mut label_w = 0.0;
            let probe = ui.canvas(ui.px(400.0), ui.px(LABEL_H))?;
            ui.draw(&probe, |pen| {
                label_w = pen.text(
                    &app.name,
                    0.0,
                    10.0,
                    13.0,
                    600,
                    rgba(255, 255, 255, 255),
                    Align::Left,
                )?;
                Ok(())
            })?;
            let label_w = (label_w + ui.px(26.0)).round();
            let label = ui.canvas(label_w, ui.px(LABEL_H))?;
            ui.draw(&label, |pen| {
                pen.pill(label_w, ui.px(LABEL_H), rgba(14, 16, 40, 215))?;
                pen.text(
                    &app.name,
                    label_w / 2.0,
                    ui.px(LABEL_H) / 2.0,
                    13.0,
                    600,
                    rgba(255, 255, 255, 255),
                    Align::Center,
                )?;
                Ok(())
            })?;
            label.visual.SetOpacity(0.0)?;

            let dot = ui.c.CreateShapeVisual()?;
            let d = ui.px(5.0);
            dot.SetSize(v2(d, d))?;
            let circle = ui.c.CreateEllipseGeometry()?;
            circle.SetCenter(v2(d / 2.0, d / 2.0))?;
            circle.SetRadius(v2(d / 2.0, d / 2.0))?;
            let fill = ui.c.CreateSpriteShapeWithGeometry(&circle)?;
            fill.SetFillBrush(&ui.c.CreateColorBrushWithColor(rgba(255, 255, 255, 230))?)?;
            dot.Shapes()?.Append(&fill)?;
            dot.SetOpacity(0.0)?;

            layers.InsertAtTop(&icon.visual)?;
            layers.InsertAtTop(&dot)?;
            layers.InsertAtTop(&label.visual)?;
            items.push(Item {
                app,
                icon,
                label,
                label_w,
                dot,
                size: ICON,
                glow: 0.0,
                bounce: 0.0,
                open: false,
            });
        }

        let target = ui.attach(hwnd, &root)?;
        ui.animate_in(
            &windows::core::Interface::cast(&root)?,
            v3(0.0, ui.px(190.0)),
            v3(0.0, 0.0),
            350,
        )?;
        let mut dock = Self {
            _target: target,
            hwnd,
            input,
            panel,
            items,
            center,
            window_w: w,
            bottom,
            cursor: None,
            scale: ui.scale,
        };
        dock.layout()?;
        dock.place_input()?;
        dock.refresh()?;
        // SAFETY: ventanas de este hilo.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(input, SW_SHOWNOACTIVATE);
        }
        Ok(dock)
    }

    /// Centro de cada icono en reposo, relativo al centro del dock, sin escalar.
    fn rest(&self, i: usize) -> f32 {
        (i as f32 - (self.items.len() as f32 - 1.0) / 2.0) * (ICON + GAP)
    }

    fn width(&self) -> f32 {
        self.items.iter().map(|i| i.size).sum::<f32>()
            + (self.items.len() as f32 - 1.0) * GAP
            + 2.0 * PAD
    }

    fn hovered(&self) -> Option<usize> {
        let x = self.cursor?;
        (0..self.items.len()).find(|&i| (x - self.rest(i)).abs() <= (ICON + GAP) / 2.0)
    }

    pub fn pointer(&mut self, screen_x: Option<f32>) -> Result<()> {
        let entered = self.cursor.is_none() != screen_x.is_none();
        // La anchura crece alrededor del cursor: se deshace esa expansión para que el
        // icono señalado sea siempre el que está debajo.
        self.cursor = screen_x.map(|x| {
            let ratio = (self.width() - 2.0 * PAD) / (self.items.len() as f32 * (ICON + GAP) - GAP);
            (x - self.center) / self.scale / ratio
        });
        if entered { self.place_input() } else { Ok(()) }
    }

    pub fn click(&mut self) {
        if let Some(i) = self.hovered()
            && self.items[i].app.activate()
        {
            self.items[i].bounce = 1.0;
        }
    }

    pub fn refresh(&mut self) -> Result<()> {
        let open = apps::open_windows();
        for item in &mut self.items {
            item.open = item.app.window(&open).is_some();
            item.dot.SetOpacity(if item.open { 1.0 } else { 0.0 })?;
        }
        Ok(())
    }

    /// Un fotograma. Devuelve si todavía hay algo moviéndose.
    pub fn tick(&mut self, dt: f32) -> Result<bool> {
        let hovered = self.hovered();
        let follow = 1.0 - (-dt * 20.0).exp();
        let mut moving = false;
        for i in 0..self.items.len() {
            let near = self
                .cursor
                .map_or(0.0, |x| (-((x - self.rest(i)) / REACH).powi(2)).exp());
            let item = &mut self.items[i];
            for (value, target, small) in [
                (&mut item.size, ICON * (1.0 + GROW * near), 0.05),
                (&mut item.glow, (hovered == Some(i)) as u8 as f32, 0.01),
            ] {
                *value += (target - *value) * follow;
                if (target - *value).abs() > small {
                    moving = true
                } else {
                    *value = target
                }
            }
            if item.bounce > 0.0 {
                item.bounce = (item.bounce - dt / 1.6).max(0.0);
                moving = true;
            }
        }
        self.layout()?;
        Ok(moving)
    }

    fn layout(&mut self) -> Result<()> {
        let s = self.scale;
        let width = self.width() * s;
        let left = (self.window_w - width) / 2.0;
        self.panel.resize(width, HEIGHT * s)?;
        self.panel.root.SetOffset(v3(left, HEADROOM * s))?;
        let floor = (HEADROOM + HEIGHT - 14.0) * s;
        let mut x = left + PAD * s;
        for item in &self.items {
            let size = item.size * s;
            let hop =
                (item.bounce * std::f32::consts::PI * 3.0).sin().abs() * item.bounce * 26.0 * s;
            item.icon.visual.SetSize(v2(size, size))?;
            item.icon.visual.SetOffset(v3(x, floor - size - hop))?;
            item.dot
                .SetOffset(v3((x + size / 2.0 - 2.5 * s).round(), floor + 5.0 * s))?;
            item.label.visual.SetOpacity(item.glow)?;
            item.label.visual.SetOffset(v3(
                (x + (size - item.label_w) / 2.0).round(),
                floor - size - (LABEL_H + 6.0 + 4.0 * item.glow) * s,
            ))?;
            x += size + GAP * s;
        }
        Ok(())
    }

    /// La zona que recibe el ratón: justa en reposo, más alta con iconos ampliados.
    fn place_input(&self) -> Result<()> {
        let s = self.scale;
        let n = self.items.len() as f32;
        let (extra_w, extra_h) = if self.cursor.is_some() {
            (90.0, 30.0)
        } else {
            (0.0, 0.0)
        };
        let w = (n * ICON + (n - 1.0) * GAP + 2.0 * PAD + extra_w) * s;
        let h = (HEIGHT + extra_h) * s;
        // SAFETY: ventana de este hilo.
        unsafe {
            SetWindowPos(
                self.input,
                Some(HWND_TOPMOST),
                (self.center - w / 2.0) as i32,
                (self.bottom - h) as i32,
                w as i32,
                h as i32,
                SWP_NOACTIVATE,
            )
        }
    }

    pub fn show(&self, visible: bool) {
        for hwnd in [self.hwnd, self.input] {
            // SAFETY: ventanas de este hilo.
            unsafe {
                let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}
