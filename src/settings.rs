//! Los ajustes de la persona. El tema propone y ella decide: `theme.json` no se toca y
//! lo que cambie se guarda aparte, por tema, en `%LOCALAPPDATA%\Slopuify\settings.json`.

use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    system::data_file,
    theme::{Anchor, Bar, BarEdge, Card, Dock, Piece, Side, Theme},
};

const FILE: &str = "settings.json";
/// Lo que se separa una tarjeta de un dock o una barra que se le ha puesto encima.
const AIR: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IconSize {
    Small,
    Medium,
    Large,
}

impl IconSize {
    /// Respecto a lo que pide el tema.
    fn factor(self) -> f32 {
        match self {
            Self::Small => 0.8,
            Self::Medium => 1.0,
            Self::Large => 1.25,
        }
    }
}

/// Lo cambiado en un tema. `None`: como diga el tema.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_hide: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icons: Option<IconSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recycle_bin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_icons: Option<bool>,
    /// The cards put on or taken off, by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub widgets: BTreeMap<String, bool>,
}

type All = BTreeMap<String, Settings>;

fn read() -> All {
    // Un archivo ilegible no puede impedir que se ponga un tema: se ignora.
    data_file(FILE)
        .ok()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Windows no distingue mayúsculas en las rutas.
fn key(theme: &Path) -> String {
    theme.to_string_lossy().to_lowercase()
}

pub fn load(theme: &Path) -> Settings {
    read().remove(&key(theme)).unwrap_or_default()
}

pub fn save(theme: &Path, settings: &Settings) -> Result<(), String> {
    let mut all = read();
    if *settings == Settings::default() {
        all.remove(&key(theme));
    } else {
        all.insert(key(theme), settings.clone());
    }
    let file = data_file(FILE)?;
    let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    // Primero aparte: si se corta a mitad, queda el de antes.
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, json)
        .and_then(|()| fs::rename(&tmp, &file))
        .map_err(|e| format!("no se pudieron guardar los ajustes: {e}"))
}

impl Settings {
    /// Puts a card on or takes it off. What matches the theme is not saved.
    pub fn set_widget(&mut self, base: &Theme, name: &str, on: bool) {
        if base.widgets().iter().any(|w| w.name == name && w.on != on) {
            self.widgets.insert(name.into(), on);
        } else {
            self.widgets.remove(name);
        }
    }

    /// Deja el tema como lo quiere la persona.
    pub fn apply(&self, theme: &mut Theme) {
        theme.desktop_icons = self.desktop_icons.unwrap_or(theme.desktop_icons);
        for bar in bars(theme) {
            bar.visible = self.bar.unwrap_or(bar.visible);
        }
        let names = theme.widgets();
        for (card, widget) in cards(theme).zip(names) {
            card.visible = *self.widgets.get(&widget.name).unwrap_or(&card.visible);
        }
        let dock = dock(theme);
        dock.auto_hide = self.auto_hide.unwrap_or(dock.auto_hide);
        dock.show_start = self.start.unwrap_or(dock.show_start);
        dock.search = self.search.unwrap_or(dock.search);
        dock.recycle_bin = self.recycle_bin.unwrap_or(dock.recycle_bin);
        let (from, k) = (dock.edge, self.icons.map_or(1.0, IconSize::factor));
        resize(dock, k);
        if let Some(to) = self.edge.filter(|to| *to != from && edge_fits(theme, *to)) {
            move_dock(theme, from, to);
        }
    }
}

/// Si el dock cabe en ese borde. Una barra se aparta al borde contrario, si está libre.
pub fn edge_fits(theme: &Theme, edge: Side) -> bool {
    let taken = |side: Side| {
        let edges = theme.pieces.iter().filter_map(|p| match p {
            Piece::Bar(b) if b.visible => Some(Side::from(b.edge)),
            _ => None,
        });
        edges.filter(|e| *e == side).count() > 0
    };
    match edge {
        Side::Left | Side::Right => true,
        Side::Top | Side::Bottom => !(taken(Side::Top) && taken(Side::Bottom)),
    }
}

pub fn has_bar(theme: &Theme) -> bool {
    theme.pieces.iter().any(|p| matches!(p, Piece::Bar(_)))
}

pub fn bar_visible(theme: &Theme) -> bool {
    let mut pieces = theme.pieces.iter();
    pieces.any(|p| matches!(p, Piece::Bar(b) if b.visible))
}

fn dock(theme: &mut Theme) -> &mut Dock {
    let mut pieces = theme.pieces.iter_mut();
    pieces
        .find_map(|p| match p {
            Piece::Dock(d) => Some(&mut **d),
            _ => None,
        })
        .expect("un tema validado tiene dock")
}

fn bars(theme: &mut Theme) -> impl Iterator<Item = &mut Bar> {
    theme.pieces.iter_mut().filter_map(|p| match p {
        Piece::Bar(b) => Some(b),
        _ => None,
    })
}

fn cards(theme: &mut Theme) -> impl Iterator<Item = &mut Card> {
    theme.pieces.iter_mut().filter_map(|p| match p {
        Piece::Card(c) => Some(c),
        _ => None,
    })
}

/// Todo lo que acompaña a los iconos cambia con ellos: así el dock guarda la proporción.
fn resize(dock: &mut Dock, k: f32) {
    let icons = &mut dock.icons;
    for v in [
        &mut icons.size,
        &mut icons.gap,
        &mut icons.inset,
        &mut icons.padding,
        &mut dock.thickness,
        &mut dock.surface.radius,
        &mut dock.hover.reach,
        &mut dock.separator.length,
    ] {
        *v *= k;
    }
    if let Some(p) = &mut icons.plate {
        p.grow *= k;
        let surfaces = [Some(&mut p.surface), p.front.as_mut()];
        surfaces.into_iter().flatten().for_each(|s| s.radius *= k);
    }
    if let Some(m) = &mut dock.marker {
        m.inset *= k;
        for long in [&mut m.open, &mut m.front, &mut m.hover] {
            // Un punto sigue siendo un punto.
            if *long > m.thickness {
                *long = (*long * k).max(m.thickness);
            }
        }
    }
}

fn move_dock(theme: &mut Theme, from: Side, to: Side) {
    let dock = dock(theme);
    dock.edge = to;
    if let Some(enter) = dock.enter.as_mut().filter(|e| e.from == Some(from)) {
        enter.from = Some(to);
    }
    let taken = dock.thickness + 2.0 * dock.margin;
    let mut covered = vec![];
    if !dock.auto_hide {
        covered.push((to, taken));
    }
    for bar in bars(theme).filter(|b| b.visible && Side::from(b.edge) == to) {
        let old = Side::from(bar.edge);
        bar.edge = match bar.edge {
            BarEdge::Top => BarEdge::Bottom,
            BarEdge::Bottom => BarEdge::Top,
        };
        if let Some(enter) = bar.enter.as_mut().filter(|e| e.from == Some(old)) {
            enter.from = Some(bar.edge.into());
        }
        covered.push((bar.edge.into(), bar.height + bar.margin));
    }
    for (side, taken) in covered {
        clear(theme, side, taken + AIR);
    }
}

/// Aparta las tarjetas de ese lado, todas lo mismo para no montar unas sobre otras.
fn clear(theme: &mut Theme, side: Side, needed: f32) {
    use Anchor::*;
    let anchors = match side {
        Side::Left => [TopLeft, Left, BottomLeft],
        Side::Right => [TopRight, Right, BottomRight],
        Side::Top => [TopLeft, Top, TopRight],
        Side::Bottom => [BottomLeft, Bottom, BottomRight],
    };
    let across = matches!(side, Side::Left | Side::Right);
    let mut offsets: Vec<&mut f32> = theme
        .pieces
        .iter_mut()
        .filter_map(|p| match p {
            Piece::Card(c) if anchors.contains(&c.anchor) => {
                Some(if across { &mut c.x } else { &mut c.y })
            }
            _ => None,
        })
        .collect();
    let nearest = offsets.iter().map(|o| **o).fold(f32::MAX, f32::min);
    let push = (needed - nearest).max(0.0);
    offsets.iter_mut().for_each(|o| **o += push);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(name: &str) -> Theme {
        Theme::load(Path::new(&format!("themes/{name}/theme.json"))).unwrap()
    }

    fn with(name: &str, settings: Settings) -> Theme {
        let mut t = theme(name);
        settings.apply(&mut t);
        t
    }

    #[test]
    fn nothing_changed_means_the_theme_as_it_is() {
        for name in ["claudeslop", "macslop", "neumoslop"] {
            let same = with(name, Settings::default());
            assert_eq!(format!("{same:?}"), format!("{:?}", theme(name)));
        }
    }

    #[test]
    fn a_bar_makes_room_for_the_dock_only_if_it_can() {
        let top = Settings {
            edge: Some(Side::Top),
            ..Default::default()
        };
        let t = with("macslop", top.clone());
        assert_eq!(t.dock().edge, Side::Top);
        assert!(
            t.pieces
                .iter()
                .any(|p| matches!(p, Piece::Bar(b) if b.edge == BarEdge::Bottom))
        );

        // Con barra arriba y abajo no hay adónde apartarla: el dock se queda donde estaba.
        let mut full = with(
            "macslop",
            Settings {
                edge: Some(Side::Left),
                ..Default::default()
            },
        );
        let mut second = bars(&mut full).next().unwrap().clone();
        second.edge = BarEdge::Bottom;
        full.pieces.push(Piece::Bar(second));
        assert!(!edge_fits(&full, Side::Top));
        top.apply(&mut full);
        assert_eq!(full.dock().edge, Side::Left);
    }

    #[test]
    fn cards_step_aside_together() {
        let cards = |t: &Theme| -> Vec<(f32, f32)> {
            let all = t.pieces.iter().filter_map(|p| match p {
                Piece::Card(c) => Some((c.x, c.y)),
                _ => None,
            });
            all.collect()
        };
        let before = cards(&theme("macslop"));
        let right = Settings {
            edge: Some(Side::Right),
            ..Default::default()
        };
        let after = cards(&with("macslop", right));
        // El dock ocupa 78 + 2 × 14, y quedan 16 de aire.
        for (b, a) in before.iter().zip(&after) {
            assert_eq!((a.0, a.1), (b.0 + 72.0, b.1));
        }
    }

    #[test]
    fn icons_still_fit_in_every_size() {
        for name in ["claudeslop", "macslop", "neumoslop"] {
            for icons in [IconSize::Small, IconSize::Large] {
                let t = with(
                    name,
                    Settings {
                        icons: Some(icons),
                        ..Default::default()
                    },
                );
                let d = t.dock();
                assert!(d.icons.inset + d.icons.size <= d.thickness + 0.01, "{name}");
                assert!(d.surface.radius <= d.thickness / 2.0 + 0.01, "{name}");
            }
        }
    }

    #[test]
    fn widgets_are_put_on_and_taken_off_by_name() {
        let base = theme("macslop");
        let mut s = Settings::default();
        s.set_widget(&base, "Música", false);
        // One that is no longer in the theme.
        s.widgets.insert("Otro".into(), false);
        let t = with("macslop", s.clone());
        for w in t.widgets() {
            assert_eq!(w.on, w.name != "Música", "{}", w.name);
        }
        assert!(base.plays_music() && !t.plays_music());
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"widgets":{"Música":false,"Otro":false}}"#);
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        s.set_widget(&base, "Música", true);
        s.set_widget(&base, "Otro", true);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn survives_the_file() {
        let s = Settings {
            auto_hide: Some(true),
            edge: Some(Side::Left),
            icons: Some(IconSize::Large),
            desktop_icons: Some(true),
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(
            json,
            r#"{"autoHide":true,"edge":"left","icons":"large","desktopIcons":true}"#
        );
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        // Un ajuste de una versión posterior no estropea los demás.
        let newer = r#"{"autoHide":true,"brillo":3}"#;
        assert_eq!(
            serde_json::from_str::<Settings>(newer).unwrap().auto_hide,
            Some(true)
        );
    }
}
