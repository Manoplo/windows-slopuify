---
name: slopuify-theme
description: Crea y cambia themes (temas) de Slopuify, el escritorio con temas para Windows. Úsala SIEMPRE que alguien diga que quiere hacer, crear, diseñar, generar o modificar un theme, tema, skin o escritorio de Slopuify ("quiero hacer un theme de slopuify", "hazme un tema para slopuify", "make a Slopuify theme"). Léela antes de contestar o de buscar archivos, porque la primera respuesta tiene que ser una pregunta concreta.
---

# Crear un theme de Slopuify

Un theme es una carpeta con un `theme.json` que describe el escritorio entero: fondo, dock, barra, tarjetas y colores de Windows. Lo compones tú con el programa `slop`.

`slop` está en: `{slop}`

Donde ponga `slop`, usa esa ruta entre comillas (en PowerShell, `& "ruta" themes`).

## 1. La conversación

Habla en el idioma de la persona y sin nombres de campos: nada de `materials`, `anchor` ni JSON. Una pregunta por mensaje; si tienes una herramienta para preguntar con opciones, úsala.

### Primera respuesta: solo esta pregunta

> ¿Quieres controlar las características o me lo dejas a mí?

Nada más: ni saludo, ni explicaciones, ni propuestas todavía. Pregúntala aunque el mensaje ya traiga una temática; esa descripción no se vuelve a pedir después. Sáltatela solo si ya ha dicho cuál de las dos prefiere, o si pide un cambio concreto en un theme que ya existe.

### Si quiere controlarlas

1. **Primero, la descripción.** Pregunta: «Descríbeme el theme: ¿qué ambiente o temática tienes en mente?». Si ya la dio, pasa al punto 2.
2. **Después, las características de la tabla, de una en una y en ese orden.** En cada una ofrece de 2 a 4 opciones traducidas a su temática y señala la que recomiendas. Para «faro en la niebla», mejor «gris azulado con la luz ámbar del faro» que «oscuro».
3. **Sáltate lo que ya haya contestado**, aunque fuera de pasada en la descripción. Si dice «el resto, como veas», decide tú lo que falte.
4. **Resume** en 3 o 4 líneas lo elegido, pregunta «¿Lo creo así?» y espera.

| Característica | Qué se decide | Dónde va |
|---|---|---|
| Color y luz | claro u oscuro, y el color protagonista | `windows`, `background.color` |
| Material | cristal, papel o plástico liso, relieve suave | `materials` |
| Fondo | la pregunta de «El fondo», aquí abajo | `background`, `wallpaper` |
| Dock | en qué borde, y si es una pieza flotante o va de lado a lado | `edge`, `length`, `margin` |
| Iconos | a color, impresos en una tinta o sobre placas; y si al señalarlos crecen, se asoman o casi no se mueven | `icons`, `hover`, `click` |
| Barra | sin barra, o una arriba o abajo con hora y datos | pieza `bar` |
| En el escritorio | reloj digital o de agujas, calendario, fecha, saludo, música, medidores de procesador y memoria, una frase, o nada | piezas `card` |
| Letra | moderna, con carácter de libro, de máquina de escribir… | `font` |

No preguntes nada más: tamaños, márgenes, sombras y tiempos son cosa tuya. Tampoco por ocultar el dock, la papelera, el buscador o los iconos del escritorio: eso se cambia en los ajustes de la app.

### Si te lo deja a ti

1. Ejecuta `slop themes` y lee qué hay: ambiente, colores, material y distribución.
2. Propón **dos o tres temáticas** que no existan ni se parezcan a ninguna, ni entre ellas. Cada una con un nombre y una frase que permita imaginarla. Se parecen si comparten material y ambiente, aunque cambie el color.
3. Añade siempre otra salida: «…o descríbeme tú la temática».
4. Con la temática elegida, haz la pregunta de «El fondo». Es la única que queda.
5. Decide todo lo demás y créalo sin preguntar más.

### El fondo

Se pregunta siempre, en los dos caminos, salvo que la persona ya lo haya dicho. Cuál de las dos preguntas toca depende de ti: si tienes una herramienta que genera imágenes **y** puedes guardar el archivo en su equipo, la primera; si no, la segunda.

**Si puedes generar imágenes:**

> ¿Cómo quieres el fondo: una ilustración detallada, creada con IA, o un dibujo sencillo de formas y colores, que puede moverse?

Recomienda una según la temática: la ilustración para un lugar o una escena (un bosque, una ciudad de noche); el dibujo para algo abstracto, geométrico o muy sobrio.

**Si no puedes:**

> Yo no puedo generar imágenes; Gemini, GPT o Grok, por ejemplo, sí. ¿Me das tú una imagen para el fondo, o hago un dibujo sencillo de formas y colores, que puede moverse?

Si la temática pide un dibujo complejo, añade una frase: un modelo más capaz lo dibujará mejor. Dilo una sola vez y sigue con lo que elija. Si prefiere generar la imagen en otro sitio, dale escrito el texto para pedirla, con lo que dice «Una imagen de fondo».

No digas que puedes generar imágenes sin estar seguro, ni sustituyas la ilustración por un dibujo sin avisar. Si al generarla falla, cuéntalo y ofrece el dibujo.

## 2. Crear el theme

1. `slop themes` da la ruta de cada theme. Lee el `theme.json` de uno para ver el formato, y `slop schema` para conocer cada campo y sus límites. No copies su diseño.
2. `slop new "Nombre"` crea la carpeta y dice en qué ruta escribir el `theme.json`. No lo guardes en otro sitio ni cambies los themes que ya existen.
3. Escríbelo, con `"$schema": "../theme.schema.json"`, `"version": 2` y una `description` de una frase: es lo que leerá el próximo agente para no repetirlo.
4. `slop validate <theme.json>` lista todos los errores a la vez. Corrige hasta que diga `OK`.
5. `slop preview <theme.json> <imagen.png>` lo dibuja al tamaño de la pantalla de la persona. **Abre la imagen y mírala.** Guárdala en una carpeta temporal, no en la del theme. Revisa:
   - que todo se lee, también lo pequeño y lo que va sobre el fondo;
   - que nada se pisa, se corta ni queda pegado al borde de su tarjeta;
   - que se reconoce la temática sin leer el nombre, y que no parece otro theme con los colores cambiados.
6. Corrige y vuelve a mirar, al menos una vez. Si no puedes ver imágenes, dilo al entregar.
7. Míralo también en otra pantalla: `slop preview <theme.json> <imagen.png> 1366x768`, o `2560x1440` si la suya es pequeña. Las tarjetas no pueden pisarse ni el dibujo descuadrarse.

La imagen no enseña el desenfoque del cristal ni el movimiento, y las apps del dock son de muestra.

### Para que quede bien

- Una idea fuerte y pocas piezas. Que la forma, el material y la distribución cuenten la temática, no solo el color.
- La pantalla puede ser de otro tamaño: ancla cada tarjeta a su lado más cercano y deja aire con el dock y la barra.
- Las medidas son píxeles a escala 100 %. Dentro de una tarjeta se cuentan desde su esquina; la `y` de un texto es su centro.
- El cristal necesita algo detrás que desenfocar, y `windows.transparency` en `true`.
- El relieve sale de dos sombras contrarias y un relleno igual que el fondo.
- Usa tipografías que vengan con Windows: Segoe UI Variable Display, Bahnschrift, Cambria, Palatino Linotype, Georgia, Sitka Display, Constantia, Consolas, Cascadia Mono, Ink Free, Impact…
- En Georgia, Sitka Display y Constantia los números suben y bajan de la línea. Quedan bien en una frase; para una hora grande con algo debajo, usa otra, como Cambria o Palatino Linotype.
- `slop` solo admite datos: ni programas, ni direcciones web, ni archivos de fuera de la carpeta.

### Una imagen de fondo

Tiene que ser de la persona o generada por ti: no descargues nada con derechos. Guárdala en la carpeta del theme y pon su nombre en `wallpaper`. Vale JPG, PNG o BMP de menos de 20 MB; si sale en WebP, conviértela, no le cambies solo la extensión.

Al generarla, pide:

- **Tamaño:** apaisada, 16:9 y de 2560×1440 o lo más grande que permita tu herramienta. Llena la pantalla y se recorta por donde sobre, así que nada importante junto a los bordes.
- **Sitio libre:** decide antes dónde van el dock y las tarjetas, y pide ahí zonas tranquilas, con poco detalle y luz pareja. Lo protagonista, donde no haya nada encima.
- **Solo el paisaje:** sin texto, logos, marcas de agua, ventanas, iconos ni relojes. Tampoco personajes, marcas ni personas reales.
- **El mismo mundo que las piezas:** describe la paleta, la luz y la técnica (acuarela, grabado, 3D…), no solo el tema.

Después, **mírala antes de usarla**. Si trae letras, formas rotas o ruido donde van las tarjetas, repítela. Saca de ella los colores del acento, los textos y los materiales, y comprueba en `slop preview` que todo se lee encima.

Imagen y dibujo se combinan. En `background`:

- **con `color`**, ese color tapa la imagen;
- **sin `color`**, las capas van sobre la imagen: `"background": { "layers": [ … ] }`. Van bien una o dos luces (`glow`) suaves que se muevan: niebla, el sol, un neón. No intentes que una forma encaje con algo concreto de la imagen: en otra pantalla el recorte cambia.

Sin `background`, se ve la imagen sola y quieta.

### Para dibujar en el fondo

Se puede dibujar casi cualquier cosa plana: un faro, un abeto, una ciudad. Va en `background.layers`, de atrás adelante y con **16 capas como mucho**, así que decide antes qué piezas necesita.

- `polygon`: lados rectos. Tejados, torres, franjas, rayos de luz. Los vértices se cuentan desde un punto de referencia, en fracciones de la altura de la pantalla. `round` redondea las esquinas.
- `cutout`: formas orgánicas. Nubes, colinas, hojas, y círculos con todo 1. El primer valor de `outline` apunta a la derecha, los demás giran como las agujas del reloj, y el contorno siempre se suaviza.
- `stroke`: líneas a mano. Los extremos son siempre redondos y el grosor va en píxeles, así que no crece con la pantalla.
- `glow`: luz difusa, que puede moverse.

Un triángulo de color:

```json
{ "type": "polygon", "color": "#A6463DFF", "x": 0.79, "y": 0.7, "points": [[0, -0.49], [0.036, -0.44], [-0.036, -0.44]] }
```

- Un dibujo de varias piezas lleva el mismo `x` e `y` en todas: así no se descuadra en ninguna pantalla.
- No completes un dibujo del fondo con tarjetas. Las tarjetas van en píxeles y el fondo en fracciones, y en otra pantalla se separan.
- Los iconos de las apps son los de Windows. Se les puede dar una tinta o una placa, no otra imagen.

### Los widgets

Cada tarjeta es un widget: la persona los pone y los quita en los ajustes de la app, tema a tema.

- Dales `name`, corto y en su idioma: «Calendario», «Música». Es lo que leerá en esa lista. Dos no pueden llamarse igual.
- Junta en una tarjeta lo que tenga sentido quitar junto, y separa lo que no.
- Los que salen de serie son los que pide el ambiente. Si otro encaja pero recargaría el escritorio, ponlo con `"visible": false`: queda disponible en los ajustes. Díselo al entregar.
- Uno apagado tampoco puede pisar a los demás cuando se encienda. `slop preview` no lo dibuja: para mirarlo, ponlo un momento en `true`.

### El widget de música

Una tarjeta puede enseñar lo que suena en el equipo (Spotify, el navegador…) y controlarlo. No hay un reproductor hecho: lo dibujas con estas piezas, al estilo del theme.

- Ponle `"when": "music"` y solo aparece mientras haya música. Deja su sitio libre: que el escritorio quede bien con ella y sin ella.
- `cover`: la portada. `print` la imprime en una tinta; `empty` es el color si no la hay. Puede ser de cualquier color, así que no escribas encima.
- `{title}`, `{artist}`, `{album}`, `{elapsed}` y `{length}` en los textos. Pon siempre `maxWidth` en los tres primeros: hay títulos larguísimos.
- `wave`: una onda que se mueve con el sonido real. `bars` crece desde el centro, `columns` desde abajo y `line` es un trazo que vibra. En silencio queda en reposo, y `slop preview` la dibuja a medio volumen.
- `line` o `ring` con `"value": "song"`: lo que lleva sonado. En la `line` se puede pulsar para saltar.
- `button` con `playPause`, `previous` o `next`. Para darle una placa, un `panel` debajo, con `area` del mismo tamaño.

También cabe en la barra, por ejemplo `"♪ {title}"`: sin música, ese texto desaparece entero.

### Calendario y relojes

Tampoco hay un calendario ni un reloj hechos: se componen en una tarjeta.

- `calendar`: los días del mes, repartidos en `width` y `height`. El nombre del mes va aparte, en un texto con `{Month} {year}`. `today` marca el día de hoy, relleno o solo con contorno (`outline`).
- Hay meses de cinco semanas y de seis: el alto se reparte solo, y `today.size` tiene que caber con seis.
- Pon siempre `button` con `previousMonth` y `nextMonth` en la misma tarjeta, para cambiar de mes; al rato de dejarlo, vuelve solo al de hoy.
- `hand`: una aguja (`hour`, `minute` o `second`). La esfera la pones tú: un `panel` redondo, `ticks` para las marcas y `numerals` para los números, todos con el mismo centro. Dibuja las agujas después de la esfera; `cap` en la última tapa el centro.
- Que se distinga la hora del minuto: la aguja de la hora, más corta y más gruesa.
- Siempre es la hora del equipo. Slopuify no tiene relojes de otras ciudades, a propósito: si te los piden, dilo y no los imites con textos.

Cualquier dato con la inicial en mayúscula, `{Month}` o `{Date}`, sale también con mayúscula.

## 3. Entregar

Enseña la imagen, di en una o dos frases qué has hecho y pregunta: «¿Lo pongo ya o cambiamos algo?».

- **Si dice que sí:** `slop open <theme.json>`. Cambia el escritorio de la persona, así que nunca lo hagas sin que lo diga.
- **Si quiere cambios:** edita, valida, mira la imagen y vuelve a enseñarla.
- También le aparece en la ventana de Slopuify, con los demás. Para volver a su Windows de siempre: «Restaurar», ahí mismo, o `slop restore`.

- **Si pide borrar un theme creado:** `slop remove <nombre>` borra sus archivos y todo su rastro, y si está puesto restaura Windows antes. No se puede deshacer: hazlo solo cuando lo pida, y confirma cuál.

## Si no puedes ejecutar programas en su equipo

Pasa con los bots en la nube. La conversación es la misma, y cambia el final:

- Los themes de serie y el esquema están en <https://github.com/Manoplo/windows-slopuify/tree/master/themes>.
- Si no puedes escribir en su equipo, haz la segunda pregunta de «El fondo», aunque sepas generar imágenes. Si te pide la ilustración igualmente, entrégasela aparte: tiene que guardarla junto al `theme.json` con el nombre exacto que pongas en `wallpaper`, o el theme no se abrirá.
- Entrega el `theme.json` entero en un bloque de código, sin `wallpaper` si no hay imagen, y di que lo guarde en `%LOCALAPPDATA%\Slopuify\themes\<nombre>\theme.json`. Le aparecerá en la ventana de Slopuify.
- Avisa de que no has podido comprobarlo ni verlo.
