//! La balda: qué apps hay, en qué orden y qué pasa al arrastrarlas. No sabe dibujar;
//! cada escena pone el aspecto (`V`) y le dice dónde está el ratón.
//!
//! Orden: piezas fijas, apps del usuario, las abiertas que no ha anclado y la papelera.

use std::{cmp::Ordering, collections::HashSet};

use slopuify::pins;
use windows::{Win32::Foundation::HWND, core::Result};

use super::apps::{self, App, Own};

/// Cuánto hay que mover el ratón para que un clic pase a ser un arrastre.
const DRAG_FROM: f32 = 8.0;
/// A esta distancia de la balda, soltar una app la quita.
const REMOVE_FROM: f32 = 95.0;

pub struct Item<V> {
    pub app: App,
    pub view: V,
    pub windows: Vec<HWND>,
    pub front: bool,
    /// Lo que falta para llegar a su sitio: a lo largo y a lo ancho de la balda.
    pub shift: f32,
    pub away: f32,
    place: Place,
    /// Hueco abierto justo antes, de 0 a 1.
    space: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Fixed,
    Pinned,
    Running,
    /// Fija también, pero al final.
    Last,
}

impl Place {
    /// Lo que no es una app: ni se arrastra ni se quita.
    fn is_ours(self) -> bool {
        matches!(self, Self::Fixed | Self::Last)
    }
}

impl<V> Item<V> {
    fn new(app: App, view: V, place: Place) -> Self {
        Self {
            app,
            view,
            windows: Vec::new(),
            front: false,
            shift: 0.0,
            away: 0.0,
            place,
            space: 0.0,
        }
    }

    pub fn open(&self) -> bool {
        !self.windows.is_empty()
    }
}

pub struct Shelf<V> {
    pub items: Vec<Item<V>>,
    /// Distancia entre iconos y anchura del separador, sin escalar.
    step: f32,
    separator: f32,
    pins: Vec<String>,
    /// Lo que no se ha podido cargar: no se reintenta cada segundo.
    broken: HashSet<String>,
    /// Ratón: a lo largo desde el centro, y a lo ancho hacia fuera.
    cursor: Option<(f32, f32)>,
    press: Option<(f32, f32)>,
    held: Option<usize>,
    lifted: bool,
    incoming: bool,
    /// Lo que viene de fuera caería en la papelera.
    to_bin: bool,
    /// Hueco tras la última app del usuario, de 0 a 1.
    tail: f32,
}

/// Lo que el menú necesita saber de una app.
pub struct Target {
    pub index: usize,
    pub name: String,
    pub pinned: bool,
    pub windows: Vec<(HWND, String)>,
}

/// La parte de la balda que no depende del aspecto.
pub trait Rack {
    fn press(&mut self);
    /// Suelta el botón. Devuelve si era un arrastre y no un clic.
    fn release(&mut self) -> bool;
    fn cancel(&mut self);
    /// Algo de fuera se está arrastrando por encima.
    fn incoming(&mut self, on: bool, to_bin: bool);
    fn accept(&mut self, targets: Vec<String>);
    fn target(&self) -> Option<Target>;
    /// El icono propio que se está señalando.
    fn own(&self) -> Option<Own>;
    fn launch(&self, index: usize);
    fn pin(&mut self, index: usize);
    fn unpin(&mut self, index: usize);
    /// Vuelve a leer la lista guardada.
    fn reload(&mut self);
}

impl<V> Shelf<V> {
    pub fn new(step: f32, separator: f32, fixed: Vec<(App, V)>, last: Option<(App, V)>) -> Self {
        let place = |place| move |(app, view)| Item::new(app, view, place);
        Self {
            items: fixed
                .into_iter()
                .map(place(Place::Fixed))
                .chain(last.map(place(Place::Last)))
                .collect(),
            step,
            separator,
            pins: pins::load(),
            broken: HashSet::new(),
            cursor: None,
            press: None,
            held: None,
            lifted: false,
            incoming: false,
            to_bin: false,
            tail: 0.0,
        }
    }

    /// Centro de cada pieza respecto al de la balda, y longitud total. `width` dice lo
    /// que ocupa cada una; la que se arrastra no ocupa nada y sigue al ratón.
    pub fn arrange(&self, width: impl Fn(&Item<V>) -> f32) -> (Vec<f32>, f32) {
        let mut x = 0.0;
        let mut centers = Vec::with_capacity(self.items.len());
        let first_running = self.first_running();
        for (i, item) in self.items.iter().enumerate() {
            if i == first_running {
                x += self.tail * self.step;
                if i > 0 {
                    x += self.separator;
                }
            }
            if self.held == Some(i) {
                centers.push(f32::NAN);
                continue;
            }
            let w = width(item);
            x += item.space * self.step;
            centers.push(x + w / 2.0);
            x += w;
        }
        if first_running == self.items.len() {
            x += self.tail * self.step;
        }
        for (i, c) in centers.iter_mut().enumerate() {
            *c = if c.is_nan() {
                self.cursor.map_or(0.0, |p| p.0)
            } else {
                *c - x / 2.0 + self.items[i].shift
            };
        }
        (centers, x)
    }

    /// Posiciones en reposo.
    pub fn rest(&self) -> (Vec<f32>, f32) {
        self.arrange(|_| self.step)
    }

    /// Dónde acaban las apps del usuario: ahí va el separador.
    pub fn first_running(&self) -> usize {
        self.items
            .iter()
            .position(|i| matches!(i.place, Place::Running | Place::Last))
            .unwrap_or(self.items.len())
    }

    pub fn point(&mut self, at: Option<(f32, f32)>) {
        // Con el botón pulsado, el ratón puede salirse sin que perdamos el arrastre.
        if at.is_none() && self.press.is_some() {
            return;
        }
        self.cursor = at;
        let (Some(now), Some(from)) = (at, self.press) else {
            return;
        };
        if self.held.is_none() && (now.0 - from.0).hypot(now.1 - from.1) > DRAG_FROM {
            // Lo que se agarra es lo que había al pulsar, no donde está ya el ratón.
            if let Some(i) = self.at(from.0).filter(|&i| !self.items[i].place.is_ours()) {
                self.held = Some(i);
                self.items[i].shift = 0.0;
                // El hueco aparece ya abierto: el resto no debe dar un salto.
                match self.gap() {
                    Some(g) if g < self.first_running() => self.items[g].space = 1.0,
                    Some(_) => self.tail = 1.0,
                    None => {}
                }
            } else {
                self.press = None;
            }
        }
    }

    fn at(&self, x: f32) -> Option<usize> {
        let (centers, _) = self.rest();
        (0..centers.len()).find(|&i| (x - centers[i]).abs() <= self.step / 2.0)
    }

    /// Pieza bajo el ratón. Durante un arrastre, la arrastrada.
    pub fn hovered(&self) -> Option<usize> {
        if self.held.is_some() || self.incoming {
            return self.held;
        }
        self.at(self.cursor?.0)
    }

    /// Ratón a lo largo de la balda, desde el centro.
    pub fn cursor_along(&self) -> Option<f32> {
        self.cursor.map(|p| p.0)
    }

    /// Si hay algo entre manos: un botón pulsado o un arrastre.
    pub fn in_use(&self) -> bool {
        self.press.is_some() || self.dragging()
    }

    pub fn dragging(&self) -> bool {
        self.held.is_some() || self.incoming
    }

    /// La pieza arrastrada y si, al soltarla ahora, se quitaría.
    pub fn held(&self) -> Option<(usize, bool)> {
        let i = self.held?;
        Some((i, self.outside() && self.items[i].place == Place::Pinned))
    }

    /// La papelera, si lo que se arrastra está encima.
    pub fn over_bin(&self) -> Option<usize> {
        let last = self.items.len().checked_sub(1)?;
        if self.items[last].place != Place::Last {
            return None;
        }
        let here = if self.held.is_some() {
            let (x, away) = self.cursor?;
            // Sin contar el hueco: al cerrarse mueve la papelera, y no debe escaparse.
            let gap = self.tail + self.items.iter().map(|i| i.space).sum::<f32>();
            let off = x - (self.rest().0[last] - gap * self.step / 2.0);
            away.abs() <= REMOVE_FROM && off > -self.step * 0.4 && off < self.step
        } else {
            self.incoming && self.to_bin
        };
        here.then_some(last)
    }

    /// Soltarla ahí la quita del dock.
    fn outside(&self) -> bool {
        self.over_bin().is_some() || self.cursor.is_none_or(|p| p.1.abs() > REMOVE_FROM)
    }

    /// Dónde caería lo que se arrastra: antes de la pieza con ese índice.
    fn gap(&self) -> Option<usize> {
        if !self.dragging() || self.outside() {
            return None;
        }
        let x = self.cursor?.0;
        let (centers, _) = self.rest();
        let end = self.first_running();
        Some(
            (0..end)
                .filter(|&i| self.items[i].place == Place::Pinned && self.held != Some(i))
                .find(|&i| x < centers[i])
                .unwrap_or(end),
        )
    }

    /// Un fotograma de las posiciones. Devuelve si algo se mueve todavía.
    pub fn tick(&mut self, follow: f32) -> bool {
        let gap = self.gap();
        let end = self.first_running();
        let mut moving = false;
        let mut ease = |value: &mut f32, target: f32, small: f32| {
            *value += (target - *value) * follow;
            if (target - *value).abs() > small {
                moving = true;
            } else {
                *value = target;
            }
        };
        for (i, item) in self.items.iter_mut().enumerate() {
            let here = gap == Some(i) && i < end;
            ease(&mut item.space, here as u8 as f32, 0.003);
            if self.held == Some(i) {
                item.away = self.cursor.map_or(0.0, |p| p.1);
            } else {
                ease(&mut item.shift, 0.0, 0.1);
                ease(&mut item.away, 0.0, 0.1);
            }
        }
        ease(&mut self.tail, (gap == Some(end)) as u8 as f32, 0.003);
        moving
    }

    /// Coloca todo en su sitio sin animar: para la primera vez que se ve.
    pub fn settle(&mut self) {
        self.items.iter_mut().for_each(|i| i.shift = 0.0);
    }

    /// La pieza que se acaba de levantar; solo la primera vez que se pregunta.
    pub fn just_lifted(&mut self) -> Option<&Item<V>> {
        if self.held.is_none() {
            self.lifted = false;
            return None;
        }
        if std::mem::replace(&mut self.lifted, true) {
            return None;
        }
        self.held.map(|i| &self.items[i])
    }

    /// Cambia el orden y hace que cada pieza se deslice desde donde se la veía.
    fn rearrange(&mut self, change: impl FnOnce(&mut Self)) {
        let (seen, _) = self.rest();
        let before: Vec<_> = self
            .items
            .iter()
            .zip(seen)
            .map(|(i, x)| (i.app.target.clone(), x))
            .collect();
        change(self);
        for item in &mut self.items {
            (item.shift, item.space) = (0.0, 0.0);
        }
        self.tail = 0.0;
        let (now, _) = self.rest();
        for (item, x) in self.items.iter_mut().zip(now) {
            if let Some((_, old)) = before.iter().find(|b| pins::same(&b.0, &item.app.target)) {
                item.shift = old - x;
            }
        }
    }

    /// Pone las piezas al día con la lista del usuario y las ventanas abiertas.
    /// Devuelve si ha cambiado algo.
    pub fn sync(
        &mut self,
        mut make: impl FnMut(&App) -> Result<V>,
        mut gone: impl FnMut(V),
    ) -> Result<bool> {
        // A mitad de un arrastre los índices no pueden bailar.
        if self.press.is_some() || self.incoming {
            return Ok(false);
        }
        let open = apps::open_windows();
        let front = apps::front();
        let state = |s: &Self| -> Vec<(String, Place, bool, bool)> {
            s.items
                .iter()
                .map(|i| (i.app.target.clone(), i.place, i.open(), i.front))
                .collect()
        };
        let before = state(self);
        let mut result = Ok(());
        self.rearrange(|s| result = s.rebuild(&open, front, &mut make, &mut gone));
        result?;
        Ok(before != state(self))
    }

    fn rebuild(
        &mut self,
        open: &[apps::Window],
        front: HWND,
        make: &mut impl FnMut(&App) -> Result<V>,
        gone: &mut impl FnMut(V),
    ) -> Result<()> {
        let mut old = std::mem::take(&mut self.items);
        let fixed = old.iter().take_while(|i| i.place == Place::Fixed).count();
        let rest = old.split_off(fixed);
        let mut next = old;
        let (last, mut old): (Vec<_>, Vec<_>) =
            rest.into_iter().partition(|i| i.place == Place::Last);
        for pin in &self.pins {
            if let Some(i) = old.iter().position(|i| pins::same(&i.app.target, pin)) {
                let mut item = old.remove(i);
                item.place = Place::Pinned;
                next.push(item);
            } else if !self.broken.contains(pin) {
                match App::load(pin) {
                    Ok(app) => {
                        let view = make(&app)?;
                        next.push(Item::new(app, view, Place::Pinned));
                    }
                    Err(_) => {
                        self.broken.insert(pin.clone());
                    }
                }
            }
        }
        for mut item in old {
            item.place = Place::Running;
            next.push(item);
        }

        for item in &mut next {
            item.windows.clear();
            item.front = false;
        }
        for window in open {
            // Primero por identidad; por programa solo si nadie la reclama.
            let owner = next
                .iter()
                .position(|i| i.app.is(window))
                .or_else(|| next.iter().position(|i| i.app.runs(window)));
            let owner = match owner {
                Some(i) => i,
                None => {
                    let mut found = None;
                    for id in window.identities() {
                        if self.broken.contains(id) {
                            continue;
                        }
                        found = App::load(id).ok();
                        if found.is_some() {
                            break;
                        }
                        self.broken.insert(id.into());
                    }
                    let Some(app) = found else { continue };
                    let view = make(&app)?;
                    next.push(Item::new(app, view, Place::Running));
                    next.len() - 1
                }
            };
            next[owner].windows.push(window.hwnd);
            next[owner].front |= window.hwnd == front;
        }
        let (keep, leave): (Vec<_>, Vec<_>) = next
            .into_iter()
            .partition(|i| i.place != Place::Running || i.open());
        self.items = keep;
        self.items.extend(last);
        leave.into_iter().for_each(|i| gone(i.view));
        Ok(())
    }

    /// El orden que se ve pasa a ser la lista del usuario.
    fn save_order(&mut self) {
        let missing: Vec<_> = self
            .pins
            .iter()
            .filter(|p| self.broken.contains(*p))
            .cloned()
            .collect();
        self.pins = self
            .items
            .iter()
            .filter(|i| i.place == Place::Pinned)
            .map(|i| i.app.target.clone())
            .chain(missing)
            .collect();
        self.save();
    }

    fn save(&self) {
        if cfg!(test) {
            return; // los tests no tocan la lista real
        }
        // Si no se puede escribir, el cambio vale hasta cerrar la app.
        let _ = pins::save(&self.pins);
    }

    /// Clic: abre la app, la trae al frente o alterna entre sus ventanas.
    pub fn click(&mut self) -> Option<(usize, bool)> {
        let i = self.hovered()?;
        Some((i, self.items[i].app.activate(&self.items[i].windows)))
    }
}

impl<V> Rack for Shelf<V> {
    fn press(&mut self) {
        self.press = self.cursor;
    }

    fn release(&mut self) -> bool {
        self.press = None;
        let Some(from) = self.held else { return false };
        let gap = self.gap();
        let outside = self.outside();
        self.rearrange(|s| {
            s.held = None;
            match gap {
                Some(gap) => {
                    let mut item = s.items.remove(from);
                    item.place = Place::Pinned;
                    let to = match gap.cmp(&from) {
                        Ordering::Greater => gap - 1,
                        _ => gap,
                    };
                    s.items.insert(to, item);
                }
                None if outside && s.items[from].place == Place::Pinned => {
                    // `sync` la retira, o la pasa a abiertas si tiene ventanas.
                    let item = s.items.remove(from);
                    s.items.push(item);
                    s.items.last_mut().expect("recién añadida").place = Place::Running;
                }
                None => {}
            }
        });
        self.save_order();
        true
    }

    fn cancel(&mut self) {
        self.press = None;
        if self.held.is_some() {
            self.rearrange(|s| s.held = None);
        }
    }

    fn incoming(&mut self, on: bool, to_bin: bool) {
        self.incoming = on;
        self.to_bin = to_bin;
    }

    fn accept(&mut self, targets: Vec<String>) {
        let gap = self.gap().unwrap_or(self.first_running());
        self.incoming = false;
        // El hueco se cuenta entre las piezas visibles; la lista puede tener más.
        let after = self.items[..gap]
            .iter()
            .rev()
            .find(|i| i.place == Place::Pinned)
            .and_then(|i| self.pins.iter().position(|p| pins::same(p, &i.app.target)));
        let mut at = after.map_or(0, |i| i + 1);
        for target in targets {
            self.broken.remove(&target);
            pins::insert(&mut self.pins, at, target.clone());
            at = self
                .pins
                .iter()
                .position(|p| pins::same(p, &target))
                .map_or(at, |i| i + 1);
        }
        self.save();
    }

    fn target(&self) -> Option<Target> {
        let index = self.hovered()?;
        let item = &self.items[index];
        (!item.place.is_ours()).then(|| Target {
            index,
            name: item.app.name.clone(),
            pinned: item.place == Place::Pinned,
            windows: item.windows.iter().map(|w| (*w, apps::title(*w))).collect(),
        })
    }

    fn own(&self) -> Option<Own> {
        self.items[self.hovered()?].app.own
    }

    fn launch(&self, index: usize) {
        self.items[index].app.launch();
    }

    fn pin(&mut self, index: usize) {
        self.rearrange(|s| {
            let mut item = s.items.remove(index);
            item.place = Place::Pinned;
            let end = s.first_running();
            s.items.insert(end, item);
        });
        self.save_order();
    }

    fn unpin(&mut self, index: usize) {
        self.rearrange(|s| {
            let mut item = s.items.remove(index);
            item.place = Place::Running;
            s.items.push(item);
        });
        self.save_order();
    }

    fn reload(&mut self) {
        self.pins = pins::load();
        self.broken.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        let mut app = App::own(apps::Own::Start);
        app.target = name.into();
        app
    }

    /// Inicio, a, b, c ancladas y x abierta.
    fn shelf() -> Shelf<()> {
        let item = |n: &str, place| Item::new(app(n), (), place);
        Shelf {
            items: vec![
                item("inicio", Place::Fixed),
                item("a", Place::Pinned),
                item("b", Place::Pinned),
                item("c", Place::Pinned),
                item("x", Place::Running),
            ],
            step: 60.0,
            separator: 14.0,
            pins: ["a", "b", "c"].map(String::from).to_vec(),
            broken: HashSet::new(),
            cursor: None,
            press: None,
            held: None,
            lifted: false,
            incoming: false,
            to_bin: false,
            tail: 0.0,
        }
    }

    fn drag(s: &mut Shelf<()>, item: usize, to: (f32, f32)) -> bool {
        let from = s.rest().0[item];
        s.point(Some((from, 0.0)));
        s.press();
        s.point(Some((from + 9.0, 0.0)));
        s.point(Some(to));
        (0..200).for_each(|_| {
            s.tick(0.3);
        });
        s.release()
    }

    #[test]
    fn dragging_reorders() {
        let mut s = shelf();
        let end = s.rest().0[3] + 20.0;
        assert!(drag(&mut s, 1, (end, 0.0)));
        assert_eq!(s.pins, ["b", "c", "a"]);
        let start = s.rest().0[0];
        // Nada puede colarse antes de Inicio.
        assert!(drag(&mut s, 3, (start - 40.0, 0.0)));
        assert_eq!(s.items[0].app.target, "inicio");
        assert_eq!(s.pins, ["a", "b", "c"]);
    }

    #[test]
    fn dropping_outside_removes_only_the_users_apps() {
        let mut s = shelf();
        assert!(drag(&mut s, 2, (0.0, 200.0)));
        assert_eq!(s.pins, ["a", "c"]);
        assert!(!drag(&mut s, 0, (0.0, 200.0)));
        assert_eq!(s.pins, ["a", "c"]);
    }

    #[test]
    fn dragging_a_running_app_in_pins_it() {
        let mut s = shelf();
        let before_b = s.rest().0[2] - 5.0;
        assert!(drag(&mut s, 4, (before_b, 0.0)));
        assert_eq!(s.pins, ["a", "x", "b", "c"]);
    }

    #[test]
    fn a_small_move_is_still_a_click() {
        let mut s = shelf();
        let x = s.rest().0[1];
        s.point(Some((x, 0.0)));
        s.press();
        s.point(Some((x + 5.0, 2.0)));
        assert!(!s.release());
        assert_eq!(s.pins, ["a", "b", "c"]);
    }

    #[test]
    fn outside_drops_land_where_the_gap_is() {
        let mut s = shelf();
        s.incoming(true, false);
        s.point(Some((s.rest().0[2] - 5.0, 0.0)));
        s.accept(vec!["n".into(), "m".into()]);
        assert_eq!(s.pins, ["a", "n", "m", "b", "c"]);
    }

    #[test]
    fn the_bin_stays_last_and_is_nobodys_app() {
        let mut s = shelf();
        s.items.push(Item::new(app("papelera"), (), Place::Last));
        // Ni se arrastra ni aparece en el menú de las apps.
        assert!(!drag(&mut s, 5, (0.0, 200.0)));
        s.point(Some((s.rest().0[5], 0.0)));
        assert!(s.target().is_none());
        // Una app soltada encima se quita del dock.
        let bin = s.rest().0[5];
        assert!(drag(&mut s, 3, (bin - 30.0, 0.0)));
        assert_eq!(s.pins, ["a", "b"]);
        s.pins.push("c".into());
        s.items = [shelf().items, vec![s.items.pop().unwrap()]]
            .into_iter()
            .flatten()
            .collect();
        s.items.last_mut().unwrap().app.target = "papelera".into();
        s.items.last_mut().unwrap().place = Place::Last;
        // Lo que se cierra o se desancla no se le pone detrás.
        s.unpin(1);
        s.rebuild(&[], HWND::default(), &mut |_| Ok(()), &mut |()| {})
            .unwrap();
        assert_eq!(s.items.last().unwrap().app.target, "papelera");
        // Sin apps abiertas, el hueco del final queda justo antes.
        assert_eq!(s.first_running(), s.items.len() - 1);
    }

    #[test]
    fn unreadable_apps_stay_in_the_list() {
        let mut s = shelf();
        s.pins.push("rota".into());
        s.broken.insert("rota".into());
        s.unpin(1);
        assert_eq!(s.pins, ["b", "c", "rota"]);
    }
}
