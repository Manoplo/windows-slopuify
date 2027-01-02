//! El catálogo: las piezas con las que un tema compone el escritorio.
//!
//! Los límites (`range`, `length`) se declaran una sola vez, aquí. `check.rs` los lee
//! del esquema que sale de estas `struct`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Rgb, Rgba, text};

/// Un borde de la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// De qué está hecha una superficie. Con `blur` es cristal; sin él, papel o plástico.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// Desenfoca lo que hay detrás. Necesita `windows.transparency`.
    #[serde(default)]
    pub blur: bool,
    /// Color de la superficie. Sobre cristal, un velo: con alfa alto deja de parecerlo.
    pub fill: Gradient,
    #[serde(default)]
    pub edge: Option<Edge>,
    /// Mejor negra y semitransparente: un gris opaco brilla sobre una ventana oscura.
    #[serde(default)]
    pub shadow: Option<Shadow>,
    /// Segunda sombra, del color de la luz y hacia el lado contrario. Las dos juntas, con
    /// un `fill` igual que el fondo, hacen que la superficie parezca salir de él. En el
    /// dock se apaga sola mientras tiene una ventana detrás, donde parecería un halo.
    #[serde(default)]
    pub highlight: Option<Shadow>,
    /// Hundida en vez de levantada: las sombras caen por dentro. Solo para lo que va
    /// sobre otra pieza: los paneles de una tarjeta y las placas de los iconos.
    #[serde(default)]
    pub sunken: bool,
}

impl Material {
    /// Hueco alrededor de la superficie para que la sombra quepa entera.
    pub fn margin(&self) -> f32 {
        if self.sunken {
            return 0.0;
        }
        self.shadows()
            .map(|s| (s.blur + s.offset_x.abs().max(s.offset_y.abs())).ceil())
            .fold(0.0, f32::max)
    }
}

impl Material {
    pub fn shadows(&self) -> impl Iterator<Item = &Shadow> {
        self.shadow.iter().chain(&self.highlight)
    }
}

/// Degradado vertical.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    pub top: Rgba,
    pub bottom: Rgba,
}

/// Línea del contorno. Más clara arriba que abajo parece luz cenital. En una pieza
/// pegada a los bordes de la pantalla solo se dibuja el lado que da al escritorio.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    #[schemars(range(min = 0, max = 4))]
    pub width: f32,
    pub top: Rgba,
    pub bottom: Rgba,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shadow {
    /// Difuminado.
    #[schemars(range(min = 0, max = 64))]
    pub blur: f32,
    /// Desplazamiento hacia la derecha; negativo, hacia la izquierda.
    #[schemars(range(min = -32, max = 32))]
    #[serde(default)]
    pub offset_x: f32,
    /// Desplazamiento hacia abajo; negativo, hacia arriba.
    #[schemars(range(min = -32, max = 32))]
    pub offset_y: f32,
    pub color: Rgba,
}

/// La superficie de una pieza.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// Nombre de uno de los `materials` del tema.
    #[schemars(length(min = 1, max = 40))]
    pub material: String,
    /// Radio de las esquinas. Como mucho, la mitad del lado corto.
    #[schemars(range(min = 0, max = 400))]
    #[serde(default)]
    pub radius: f32,
    /// Capa extra entre el fondo y el color, para que el texto se lea mejor.
    #[serde(default)]
    pub shade: Option<Rgba>,
}

/// Aspecto de un texto.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    /// Tipografía instalada en Windows. Por defecto, la `font` del tema. Con
    /// «Segoe Fluent Icons» el texto son símbolos: \uE701 es la red y \uE767, el volumen.
    #[schemars(length(min = 1, max = 60))]
    #[serde(default)]
    pub font: Option<String>,
    #[schemars(range(min = 8, max = 300))]
    pub size: f32,
    #[schemars(range(min = 100, max = 900))]
    #[serde(default = "regular")]
    pub weight: i32,
    #[serde(default)]
    pub italic: bool,
    pub color: Rgba,
}

fn regular() -> i32 {
    400
}

/// Cómo aparece una pieza al poner el tema.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Enter {
    /// Lado desde el que se desliza. Sin él, solo se funde.
    #[serde(default)]
    pub from: Option<Side>,
    #[schemars(range(min = 0, max = 400))]
    #[serde(default = "enter_distance")]
    pub distance: f32,
    /// Milisegundos de espera.
    #[schemars(range(min = 0, max = 3000))]
    #[serde(default)]
    pub delay: u32,
}

fn enter_distance() -> f32 {
    120.0
}

/// Lo que hay encima del fondo.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Piece {
    Dock(Box<Dock>),
    Bar(Bar),
    Card(Card),
}

// ---------------------------------------------------------------- dock

/// Las apps del usuario. Obligatorio, y solo uno: sustituye a la barra de Windows.
/// Qué apps lleva no se dice aquí: las elige el usuario.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Dock {
    /// El usuario puede cambiarlo en los ajustes.
    pub edge: Side,
    pub length: Length,
    #[schemars(range(min = 40, max = 160))]
    pub thickness: f32,
    /// Distancia al borde de la pantalla. Con 0 queda pegado.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default)]
    pub margin: f32,
    pub surface: Surface,
    pub icons: Icons,
    pub start: Start,
    /// Si se ve el botón de Inicio. Sin él, su sitio lo ocupa uno de apagado con el mismo
    /// aspecto. El usuario puede cambiarlo en los ajustes.
    #[serde(default = "yes")]
    pub show_start: bool,
    /// Un icono que abre el buscador de Windows, junto al de Inicio. El usuario puede
    /// cambiarlo en los ajustes.
    #[serde(default)]
    pub search: bool,
    /// La papelera de reciclaje, al final. El usuario puede cambiarlo en los ajustes.
    #[serde(default)]
    pub recycle_bin: bool,
    /// Se esconde y vuelve al llevar el ratón a su borde. Escondido no reserva hueco: las
    /// ventanas maximizadas lo ocupan. El usuario puede cambiarlo en los ajustes.
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default)]
    pub hover: Hover,
    /// Qué hace el icono al pulsarlo.
    #[serde(default)]
    pub click: Click,
    /// Rapidez del movimiento: 15 es suave y 30, seco.
    #[schemars(range(min = 5, max = 60))]
    #[serde(default = "speed")]
    pub speed: f32,
    /// Marca de las apps abiertas. Sin ella no se distinguen.
    #[serde(default)]
    pub marker: Option<Marker>,
    pub separator: Separator,
    pub label: Label,
    /// Hora y accesos a red y notificaciones, al final. Solo con `length` «full».
    #[serde(default)]
    pub clock: Option<DockClock>,
    #[serde(default)]
    pub enter: Option<Enter>,
}

fn yes() -> bool {
    true
}

fn speed() -> f32 {
    20.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Length {
    /// Lo justo para las apps, centrado.
    Fit,
    /// Todo el borde de la pantalla.
    Full,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Icons {
    /// El usuario puede pedirlos más pequeños o más grandes en los ajustes.
    #[schemars(range(min = 20, max = 96))]
    pub size: f32,
    #[schemars(range(min = 0, max = 60))]
    pub gap: f32,
    /// Del lado exterior del dock al icono. `inset` + `size` no pueden pasar de `thickness`.
    #[schemars(range(min = 0, max = 100))]
    pub inset: f32,
    /// Hueco entre las apps y los extremos del dock.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default = "icon_padding")]
    pub padding: f32,
    /// Iconos impresos en una sola tinta, que recuperan el color con el ratón encima.
    /// Sin esto, siempre van a color.
    #[serde(default)]
    pub print: Option<Print>,
    /// Una superficie detrás de cada icono.
    #[serde(default)]
    pub plate: Option<Plate>,
}

/// La placa sobre la que va cada icono del dock.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plate {
    /// Cuánto sobresale del icono por cada lado. Tiene que caber en el dock y no pasar de
    /// la mitad de `gap`.
    #[schemars(range(min = 0, max = 30))]
    pub grow: f32,
    pub surface: Surface,
    /// La de la app activa, por ejemplo hundida. Por defecto, la misma.
    #[serde(default)]
    pub front: Option<Surface>,
}

fn icon_padding() -> f32 {
    16.0
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Print {
    /// Color de las zonas oscuras del icono.
    pub ink: Rgb,
    /// Color de las zonas claras.
    pub paper: Rgb,
}

/// El botón de Inicio.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Start {
    Icon(StartIcon),
    Mark(StartMark),
}

/// Un icono más, el primero: cuatro ventanitas sobre una placa.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartIcon {
    pub plate: Rgba,
    pub panes: [Rgba; 4],
}

/// Una letra o símbolo al principio del dock. Solo con `length` «full».
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartMark {
    #[schemars(length(min = 1, max = 3))]
    pub text: String,
    pub style: TextStyle,
    /// Color del punto que sigue al texto.
    #[serde(default)]
    pub dot: Option<Rgba>,
}

/// Con el ratón encima.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hover {
    /// Cuánto crece el icono: 0 nada, 1 el doble.
    #[schemars(range(min = 0, max = 1))]
    #[serde(default)]
    pub grow: f32,
    /// Hasta dónde contagia el crecimiento a sus vecinos.
    #[schemars(range(min = 20, max = 300))]
    #[serde(default = "reach")]
    pub reach: f32,
    /// Cuánto se asoma hacia el escritorio.
    #[schemars(range(min = 0, max = 20))]
    #[serde(default)]
    pub shift: f32,
}

fn reach() -> f32 {
    74.0
}

impl Default for Hover {
    fn default() -> Self {
        Self {
            grow: 0.0,
            reach: reach(),
            shift: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Click {
    #[default]
    None,
    /// Rebota mientras se abre la app.
    Bounce,
    /// Da un toque hacia el escritorio.
    Nudge,
}

/// Marca junto al icono. Su largo dice cómo está la app; si coinciden varios casos,
/// manda el mayor.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub color: Rgba,
    #[schemars(range(min = 1, max = 12))]
    pub thickness: f32,
    /// Del lado exterior del dock a la marca.
    #[schemars(range(min = 0, max = 100))]
    #[serde(default)]
    pub inset: f32,
    /// Extremos redondos. Con largos iguales a `thickness` es un punto.
    #[serde(default)]
    pub round: bool,
    /// Largo si está abierta.
    #[schemars(range(min = 0, max = 80))]
    pub open: f32,
    /// Largo si es la app activa.
    #[schemars(range(min = 0, max = 80))]
    pub front: f32,
    /// Largo con el ratón encima, aunque esté cerrada.
    #[schemars(range(min = 0, max = 80))]
    #[serde(default)]
    pub hover: f32,
}

/// Entre las apps del usuario y las demás que estén abiertas.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Separator {
    pub color: Rgba,
    #[schemars(range(min = 0, max = 6))]
    pub thickness: f32,
    #[schemars(range(min = 0, max = 160))]
    pub length: f32,
    /// Espacio que añade entre los dos grupos.
    #[schemars(range(min = 0, max = 60))]
    pub space: f32,
}

/// El nombre de la app señalada.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub style: TextStyle,
    pub background: Rgba,
    /// Color de «Quitar», al arrastrar una app fuera del dock.
    pub remove: Rgba,
    #[schemars(range(min = 16, max = 80))]
    pub height: f32,
    #[schemars(range(min = 0, max = 40))]
    pub padding: f32,
    #[schemars(range(min = 0, max = 40))]
    #[serde(default)]
    pub radius: f32,
    /// Color de una franja a la izquierda.
    #[serde(default)]
    pub stripe: Option<Rgba>,
    /// Distancia al dock o al icono, lo que más sobresalga.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default = "label_gap")]
    pub gap: f32,
    /// Cuánto se desliza al aparecer.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default = "label_slide")]
    pub slide: f32,
}

fn label_gap() -> f32 {
    10.0
}
fn label_slide() -> f32 {
    4.0
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DockClock {
    /// Línea que lo separa de las apps.
    pub rule: Rgba,
    /// Símbolos de red y volumen; `size` hasta 24.
    pub symbols: TextStyle,
    /// `size` hasta 48.
    pub hour: TextStyle,
    /// `size` hasta 48.
    pub minute: TextStyle,
}

// ---------------------------------------------------------------- bar

/// Barra de textos a lo ancho de la pantalla. Las ventanas maximizadas la respetan.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bar {
    pub edge: BarEdge,
    /// Con `false` empieza oculta, y el usuario puede sacarla en los ajustes.
    #[serde(default = "yes")]
    pub visible: bool,
    #[schemars(range(min = 24, max = 100))]
    pub height: f32,
    /// Distancia al borde de la pantalla.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default)]
    pub margin: f32,
    /// Distancia a los lados.
    #[schemars(range(min = 0, max = 800))]
    #[serde(default)]
    pub side_margin: f32,
    pub surface: Surface,
    #[schemars(range(min = 0, max = 60))]
    #[serde(default = "bar_padding")]
    pub padding: f32,
    #[schemars(length(max = 8))]
    #[serde(default)]
    pub left: Vec<BarItem>,
    #[schemars(length(max = 8))]
    #[serde(default)]
    pub center: Vec<BarItem>,
    #[schemars(length(max = 8))]
    #[serde(default)]
    pub right: Vec<BarItem>,
    #[serde(default)]
    pub enter: Option<Enter>,
}

fn bar_padding() -> f32 {
    20.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum BarEdge {
    Top,
    Bottom,
}

impl From<BarEdge> for Side {
    fn from(edge: BarEdge) -> Self {
        match edge {
            BarEdge::Top => Self::Top,
            BarEdge::Bottom => Self::Bottom,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BarItem {
    /// Admite los datos entre llaves; ver `text` en las tarjetas.
    #[schemars(length(min = 1, max = 120))]
    pub text: String,
    pub style: TextStyle,
    /// Hueco con el elemento anterior.
    #[schemars(range(min = 0, max = 200))]
    #[serde(default = "item_gap")]
    pub gap: f32,
    /// Panel de Windows que abre al pulsarlo.
    #[serde(default)]
    pub opens: Option<Opens>,
}

fn item_gap() -> f32 {
    24.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Opens {
    /// El menú Inicio.
    Start,
    /// Red, volumen y brillo.
    Controls,
    /// Notificaciones y calendario.
    Notifications,
}

// ---------------------------------------------------------------- card

/// Tarjeta sobre el escritorio, detrás de las ventanas: un reloj, unos medidores o una
/// frase suelta. Sin `surface` no se ve la tarjeta, solo su contenido.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Su nombre en la lista de widgets de los ajustes, donde la persona los pone y los
    /// quita: «Calendario». Corto y sin repetir en el tema.
    #[schemars(length(min = 1, max = 40))]
    #[serde(default)]
    pub name: Option<String>,
    /// Con `false` empieza sin poner, y la persona puede sacarla en los ajustes.
    #[serde(default = "yes")]
    pub visible: bool,
    pub anchor: Anchor,
    /// Desplazamiento desde `anchor`. En los lados, hacia dentro de la pantalla; en el
    /// centro, hacia la derecha.
    #[schemars(range(min = -4000, max = 4000))]
    pub x: f32,
    /// Igual que `x`: arriba y abajo, hacia dentro; en el centro, hacia abajo.
    #[schemars(range(min = -4000, max = 4000))]
    pub y: f32,
    #[schemars(range(min = 40, max = 2000))]
    pub width: f32,
    #[schemars(range(min = 20, max = 1400))]
    pub height: f32,
    #[serde(default)]
    pub surface: Option<Surface>,
    /// Si se puede arrastrar con el ratón.
    #[serde(default)]
    pub movable: bool,
    /// Segundos entre cambios. Las frases cansan si cambian cada segundo.
    #[schemars(range(min = 1, max = 60))]
    #[serde(default = "every")]
    pub every: u32,
    /// Cuándo se ve. Con «music», solo mientras haya música puesta, aunque esté en pausa.
    #[serde(default)]
    pub when: When,
    #[schemars(length(min = 1, max = 48))]
    pub content: Vec<Element>,
    #[serde(default)]
    pub enter: Option<Enter>,
}

fn every() -> u32 {
    1
}

/// What a card is mostly about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Calendar,
    Music,
    System,
    Clock,
    Greeting,
    Date,
    Other,
}

impl Kind {
    /// What a card with no name is called.
    fn label(self) -> &'static str {
        match self {
            Self::Calendar => "Calendario",
            Self::Music => "Música",
            Self::System => "Sistema",
            Self::Clock => "Reloj",
            Self::Greeting => "Saludo",
            Self::Date => "Fecha",
            Self::Other => "Tarjeta",
        }
    }
}

impl Card {
    pub fn is_musical(&self) -> bool {
        self.when == When::Music || self.content.iter().any(Element::is_musical)
    }

    pub fn kind(&self) -> Kind {
        let any = |f: fn(&Element) -> bool| self.content.iter().any(f);
        let says = |names: &[&str]| {
            let mut all = self.content.iter();
            all.any(|e| matches!(e, Element::Text(t) if text::mentions(&t.text, names)))
        };
        if any(|e| matches!(e, Element::Calendar(_))) {
            Kind::Calendar
        } else if self.is_musical() {
            Kind::Music
        } else if any(|e| matches!(e, Element::Hand(_))) || says(&["time", "hour"]) {
            Kind::Clock
        } else if says(&["greeting"]) {
            Kind::Greeting
        } else if says(&["cpu", "ram"]) {
            Kind::System
        } else if says(&["date", "day", "weekday", "month"]) {
            Kind::Date
        } else {
            Kind::Other
        }
    }
}

/// A card, as the list in the settings shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widget {
    /// Unique in its theme: the settings remember it by this.
    pub name: String,
    pub kind: Kind,
    pub on: bool,
}

/// One per card, in the order of the theme.
pub fn widgets<'a>(cards: impl Iterator<Item = &'a Card>) -> Vec<Widget> {
    let cards: Vec<_> = cards.collect();
    let mut taken: Vec<&str> = cards.iter().filter_map(|c| c.name.as_deref()).collect();
    let mut counts = std::collections::HashMap::new();
    taken.sort_unstable();
    let mut list = Vec::new();
    for card in cards {
        let kind = card.kind();
        let name = card.name.clone().unwrap_or_else(|| {
            let count = counts.entry(kind.label()).or_insert(0);
            loop {
                *count += 1;
                let name = match *count {
                    1 => kind.label().to_string(),
                    n => format!("{} {n}", kind.label()),
                };
                if taken.binary_search(&name.as_str()).is_err() {
                    break name;
                }
            }
        });
        let on = card.visible;
        list.push(Widget { name, kind, on });
    }
    list
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum When {
    #[default]
    Always,
    Music,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// Contenido de una tarjeta. Las posiciones se cuentan desde su esquina superior
/// izquierda.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Element {
    Text(TextElement),
    Ring(Ring),
    Line(Line),
    Panel(PanelElement),
    Cover(CoverArt),
    Wave(Wave),
    Button(Button),
    Calendar(Calendar),
    Hand(Hand),
    Ticks(Ticks),
    Numerals(Numerals),
}

impl Element {
    /// Whether it shows or controls the music.
    pub fn is_musical(&self) -> bool {
        match self {
            Self::Text(t) => text::mentions_music(&t.text),
            Self::Ring(r) => r.value == Gauge::Song,
            Self::Line(l) => l.value == Gauge::Song,
            Self::Cover(_) | Self::Wave(_) => true,
            Self::Button(b) => b.action.months().is_none(),
            Self::Panel(_)
            | Self::Calendar(_)
            | Self::Hand(_)
            | Self::Ticks(_)
            | Self::Numerals(_) => false,
        }
    }
}

/// Los días de un mes, en semanas. Empiezan por el día que la persona tenga en Windows. El
/// nombre del mes va aparte, en un texto con {Month} y {year}.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Calendar {
    /// Esquina superior izquierda.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Se reparte entre los siete días.
    #[schemars(range(min = 100, max = 2000))]
    pub width: f32,
    /// Se reparte entre las semanas, que son cinco o seis, y la fila de `weekdays`.
    #[schemars(range(min = 80, max = 1400))]
    pub height: f32,
    pub style: TextStyle,
    /// Las iniciales de los días, encima. Sin esto, no salen.
    #[serde(default)]
    pub weekdays: Option<TextStyle>,
    /// Color de sábados y domingos. Por defecto, el de los demás.
    #[serde(default)]
    pub weekend: Option<Rgba>,
    /// Color de los días del mes anterior y del siguiente. Sin esto, su hueco queda vacío.
    #[serde(default)]
    pub outside: Option<Rgba>,
    pub today: Today,
}

/// La marca del día de hoy, detrás de su número.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Today {
    pub color: Rgba,
    /// Lado. No puede pisar los días de alrededor.
    #[schemars(range(min = 8, max = 300))]
    pub size: f32,
    /// Radio de las esquinas. Por defecto, un círculo.
    #[schemars(range(min = 0, max = 150))]
    #[serde(default)]
    pub radius: Option<f32>,
    /// Grosor, para que sea solo un contorno. Sin esto, va rellena.
    #[schemars(range(min = 0.5, max = 20))]
    #[serde(default)]
    pub outline: Option<f32>,
    /// Color del número. Por defecto, el de los demás.
    #[serde(default)]
    pub text: Option<Rgba>,
}

/// Una aguja de reloj. La esfera se dibuja aparte, con «panel», «ticks» y «numerals».
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hand {
    pub value: HandValue,
    /// Centro de la esfera.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Del centro a la punta.
    #[schemars(range(min = 4, max = 700))]
    pub length: f32,
    /// Lo que asoma por el otro lado.
    #[schemars(range(min = 0, max = 200))]
    #[serde(default)]
    pub tail: f32,
    /// Grosor en el centro.
    #[schemars(range(min = 0.5, max = 60))]
    pub thickness: f32,
    /// Grosor en la punta. Por defecto, `thickness`; con menos, se afila.
    #[schemars(range(min = 0, max = 60))]
    #[serde(default)]
    pub tip: Option<f32>,
    pub color: Rgba,
    /// Extremos redondos.
    #[serde(default)]
    pub round: bool,
    /// Radio de un círculo en el centro, del mismo color.
    #[schemars(range(min = 0, max = 100))]
    #[serde(default)]
    pub cap: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum HandValue {
    Hour,
    Minute,
    Second,
}

/// Marcas repartidas alrededor de una esfera. Con 60 y otras 12 más largas encima, los
/// minutos y las horas.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ticks {
    /// Centro de la esfera.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Del centro al extremo de fuera.
    #[schemars(range(min = 6, max = 700))]
    pub radius: f32,
    #[schemars(range(min = 2, max = 120))]
    pub count: u32,
    /// Hacia dentro. Igual que `thickness` y con `round`, son puntos.
    #[schemars(range(min = 0.5, max = 300))]
    pub length: f32,
    #[schemars(range(min = 0.5, max = 60))]
    pub thickness: f32,
    pub color: Rgba,
    #[serde(default)]
    pub round: bool,
}

/// Los números de una esfera, del 1 al 12.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Numerals {
    /// Centro de la esfera.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Del centro de la esfera al de cada número.
    #[schemars(range(min = 6, max = 700))]
    pub radius: f32,
    pub style: TextStyle,
    /// Solo 12, 3, 6 y 9.
    #[serde(default)]
    pub quarters: bool,
    /// En números romanos.
    #[serde(default)]
    pub roman: bool,
}

/// La portada de lo que suena, cuadrada.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverArt {
    /// Esquina superior izquierda.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    #[schemars(range(min = 16, max = 800))]
    pub size: f32,
    /// Radio de las esquinas. La mitad de `size` es un círculo.
    #[schemars(range(min = 0, max = 400))]
    #[serde(default)]
    pub radius: f32,
    /// Color del hueco si no hay portada; encima lleva una nota musical.
    pub empty: Rgba,
    /// Impresa en una tinta, como un grabado. Sin esto, a todo color.
    #[serde(default)]
    pub print: Option<Print>,
}

/// Una onda que se mueve con el sonido real del equipo. En silencio queda en reposo. Va
/// siempre por encima del resto de la tarjeta.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    /// Borde izquierdo.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    /// Centro vertical.
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    #[schemars(range(min = 10, max = 2000))]
    pub width: f32,
    /// Lo que mide con el sonido más fuerte.
    #[schemars(range(min = 6, max = 800))]
    pub height: f32,
    #[serde(default)]
    pub shape: WaveShape,
    /// Cuántas barras, o cuántas crestas tiene la línea. Tienen que caber: el ancho
    /// repartido entre ellas no puede ser menor que `thickness`.
    #[schemars(range(min = 3, max = 64))]
    pub bars: u32,
    /// Grosor de cada barra o de la línea.
    #[schemars(range(min = 1, max = 40))]
    pub thickness: f32,
    pub color: Rgba,
    /// Extremos redondos. En reposo, cada barra es un punto.
    #[serde(default)]
    pub round: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum WaveShape {
    /// Barras que crecen desde el centro, arriba y abajo.
    #[default]
    Bars,
    /// Barras que crecen desde abajo.
    Columns,
    /// Una línea continua que vibra.
    Line,
}

/// Un símbolo que se puede pulsar. Para darle una placa, pon un «panel» debajo.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub action: Action,
    /// Centro.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Alto del símbolo.
    #[schemars(range(min = 8, max = 200))]
    pub size: f32,
    pub color: Rgba,
    /// Color con el ratón encima. Por defecto, el mismo; siempre crece un poco.
    #[serde(default)]
    pub hover: Option<Rgba>,
    /// Lado de la zona que se puede pulsar, centrada en el símbolo. Por defecto, `size`
    /// más 16. Las zonas de dos botones no deben pisarse.
    #[schemars(range(min = 16, max = 400))]
    #[serde(default)]
    pub area: Option<f32>,
}

impl Button {
    pub fn side(&self) -> f32 {
        self.area.unwrap_or(self.size + 16.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Pone o pausa la música; el símbolo cambia solo.
    PlayPause,
    Next,
    Previous,
    /// Los meses del calendario de la tarjeta. Vuelve solo al de hoy al rato de dejarlo.
    PreviousMonth,
    NextMonth,
}

impl Action {
    /// How many months it moves the calendar, if that is what it does.
    pub fn months(self) -> Option<i32> {
        match self {
            Self::PreviousMonth => Some(-1),
            Self::NextMonth => Some(1),
            Self::PlayPause | Self::Next | Self::Previous => None,
        }
    }
}

/// Una superficie dentro de la tarjeta: un marco, un botón, el hueco de un medidor. Con
/// `radius` igual a la mitad del lado es un círculo.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanelElement {
    /// Esquina superior izquierda.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    #[schemars(range(min = 4, max = 2000))]
    pub width: f32,
    #[schemars(range(min = 4, max = 1400))]
    pub height: f32,
    /// Su material no puede llevar `blur`.
    pub surface: Surface,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextElement {
    /// Una línea de texto. Entre llaves, datos vivos: {time} 09:05, {hour}, {minute},
    /// {date} «lunes, 28 de diciembre», {weekday}, {day}, {month} «diciembre» y {year} (los
    /// del mes que enseñe el calendario de la tarjeta), {greeting} «Buenos días», {cpu} y {ram} de 0 a
    /// 100, {mood} «El equipo está tranquilo», {app} título de la ventana activa. De la
    /// música: {title}, {artist}, {album}, {elapsed} 1:07 y {length} 3:42. Con la inicial en
    /// mayúscula, {Month}, el dato también la lleva: «Diciembre».
    #[schemars(length(min = 1, max = 200))]
    pub text: String,
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    /// Centro vertical del texto.
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    /// Qué parte del texto queda en `x`.
    #[serde(default)]
    pub align: Align,
    /// Ancho máximo: lo que no cabe acaba en «…». Imprescindible con {title}, {artist},
    /// {album} y {app}, que pueden ser muy largos.
    #[schemars(range(min = 20, max = 2000))]
    #[serde(default, rename = "maxWidth")]
    pub max_width: Option<f32>,
    pub style: TextStyle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Un dato que se puede medir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Gauge {
    Cpu,
    Ram,
    /// La parte del día que ha pasado.
    Day,
    /// La parte de la canción que ha sonado. En una «line», pulsarla salta a ese punto.
    Song,
}

/// Medidor circular.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ring {
    pub value: Gauge,
    /// Centro.
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    #[schemars(range(min = 6, max = 600))]
    pub radius: f32,
    #[schemars(range(min = 1, max = 80))]
    pub thickness: f32,
    pub color: Rgba,
    /// Color de la parte vacía.
    pub track: Rgba,
}

/// Medidor en línea recta, de izquierda a derecha.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Line {
    pub value: Gauge,
    #[schemars(range(min = 0, max = 2000))]
    pub x: f32,
    /// Centro vertical.
    #[schemars(range(min = 0, max = 1400))]
    pub y: f32,
    #[schemars(range(min = 10, max = 2000))]
    pub width: f32,
    #[schemars(range(min = 1, max = 80))]
    pub thickness: f32,
    pub color: Rgba,
    /// Color de la parte vacía.
    pub track: Rgba,
    /// Grosor de la parte vacía. Por defecto, `thickness`.
    #[schemars(range(min = 1, max = 80))]
    #[serde(default)]
    pub track_thickness: Option<f32>,
    /// Extremos redondos.
    #[serde(default)]
    pub round: bool,
}

// ---------------------------------------------------------------- fondo

/// Fondo vivo: un color liso o el `wallpaper`, con capas encima que pueden moverse. Se para
/// con una ventana maximizada delante.
///
/// Las posiciones son fracciones de la pantalla, de 0 a 1 desde la esquina superior
/// izquierda; los tamaños, fracciones de su altura.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Background {
    /// Color liso que lo cubre todo, también el `wallpaper`. Sin él, las capas van sobre la
    /// imagen del `wallpaper`.
    #[serde(default)]
    pub color: Option<Rgb>,
    /// Milisegundos que tarda en aparecer.
    #[schemars(range(min = 0, max = 3000))]
    #[serde(default = "fade")]
    pub fade: u32,
    /// De atrás adelante.
    #[schemars(length(max = 16))]
    #[serde(default)]
    pub layers: Vec<Layer>,
}

fn fade() -> u32 {
    500
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Layer {
    Glow(Glow),
    Cutout(Cutout),
    Polygon(Polygon),
    Stroke(Stroke),
}

/// Mancha de luz difusa a la deriva.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    pub color: Rgba,
    /// Diámetro.
    #[schemars(range(min = 0.05, max = 4))]
    pub size: f32,
    /// Puntos [x, y] por los que pasa el centro, en bucle. Con uno solo, no se mueve.
    #[schemars(length(min = 1, max = 8), inner(inner(range(min = -2, max = 3))))]
    pub path: Vec<[f32; 2]>,
    /// Lo que tarda en dar la vuelta.
    #[schemars(range(min = 5, max = 600))]
    #[serde(default = "seconds")]
    pub seconds: u32,
}

/// Forma orgánica de color plano, como cortada con tijera: una nube, una hoja, una colina.
/// Su contorno siempre se suaviza; para esquinas y lados rectos, usa «polygon».
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cutout {
    pub color: Rgba,
    /// Centro.
    #[schemars(range(min = -1, max = 2))]
    pub x: f32,
    #[schemars(range(min = -1, max = 2))]
    pub y: f32,
    #[schemars(range(min = 0.01, max = 1.5))]
    pub radius: f32,
    /// Silueta: cuánto se aleja del centro en cada dirección. 1 es `radius`. El primer
    /// valor apunta a la derecha y los demás giran como las agujas del reloj, repartidos por
    /// igual. Todo 1 da un círculo; alternar 1.1 y 0.6, una estrella blanda.
    #[schemars(length(min = 3, max = 48), inner(range(min = 0.1, max = 2)))]
    pub outline: Vec<f32>,
    /// Grados que se balancea.
    #[schemars(range(min = -180, max = 180))]
    #[serde(default)]
    pub swing: f32,
    /// Lo que tarda en ir y volver.
    #[schemars(range(min = 5, max = 600))]
    #[serde(default = "seconds")]
    pub seconds: u32,
    #[serde(default)]
    pub enter: Option<Enter>,
}

/// Figura de color plano con lados rectos: un tejado, una torre, un rayo de luz, una franja.
/// Todas sus medidas son fracciones de la altura de la pantalla, así que conserva su forma
/// en cualquier monitor.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Polygon {
    pub color: Rgba,
    /// Su punto de referencia, en fracciones de la pantalla. Varias figuras con el mismo
    /// `x` e `y` forman un solo dibujo que no se descuadra.
    #[schemars(range(min = -1, max = 2))]
    pub x: f32,
    #[schemars(range(min = -1, max = 2))]
    pub y: f32,
    /// Vértices [x, y] en orden, contados desde el punto de referencia: hacia la derecha y
    /// hacia abajo, en fracciones de la altura. [0.1, 0] está a un 10 % de la altura a la
    /// derecha.
    #[schemars(length(min = 3, max = 64), inner(inner(range(min = -2, max = 2))))]
    pub points: Vec<[f32; 2]>,
    /// Radio de las esquinas, también en fracciones de la altura. 0 las deja en punta.
    #[schemars(range(min = 0, max = 0.5))]
    #[serde(default)]
    pub round: f32,
    /// Grados que se balancea alrededor de su punto de referencia.
    #[schemars(range(min = -180, max = 180))]
    #[serde(default)]
    pub swing: f32,
    /// Lo que tarda en ir y volver.
    #[schemars(range(min = 5, max = 600))]
    #[serde(default = "seconds")]
    pub seconds: u32,
    #[serde(default)]
    pub enter: Option<Enter>,
}

/// Trazo suave que pasa por varios puntos. Sus extremos son siempre redondos: para una
/// franja de extremos rectos, usa «polygon».
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub color: Rgba,
    /// Grosor, en píxeles lógicos: no crece con la pantalla, al contrario que los puntos.
    #[schemars(range(min = 0.5, max = 80))]
    pub width: f32,
    /// Puntos [x, y].
    #[schemars(length(min = 2, max = 48), inner(inner(range(min = -1, max = 2))))]
    pub points: Vec<[f32; 2]>,
    #[serde(default)]
    pub enter: Option<Enter>,
}

fn seconds() -> u32 {
    30
}
