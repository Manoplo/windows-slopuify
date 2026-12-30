// Dibuja el logo y lo guarda como `logo.svg`, `slopuify.ico` y `loading.svg` (el de espera).
// Uso, solo si se cambia el dibujo: node assets/icon.mjs   (usa Edge para rasterizar)
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const EDGE = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
const SIDE = 1200;

// Las cuatro hojas: esquinas en el sentido del reloj desde arriba a la izquierda, con
// su radio. Las de fuera son redondas y las que dan a la cruz, casi vivas.
const PANES = {
  topLeft: { at: [[105, 218], [567, 129], [567, 757], [105, 616]], r: [48, 16, 5, 48] },
  topRight: { at: [[627, 119], [1092, 26], [1092, 523], [627, 377]], r: [16, 52, 48, 5] },
  bottomRight: { at: [[627, 437], [1092, 577], [1092, 987], [627, 1077]], r: [5, 48, 52, 16] },
  bottomLeft: { at: [[105, 675], [567, 822], [567, 1088], [105, 1172]], r: [48, 5, 16, 52] },
};
// Degradado de cada hoja, en diagonal.
const COLORS = {
  topLeft: ["#62F5DC", "#4BDDE8", "#46C2F0"],
  topRight: ["#54DAEA", "#2B9BF4", "#7C72F0"],
  bottomRight: ["#7270F3", "#A562F3", "#D856E6"],
  bottomLeft: ["#27B9EA", "#3080EE", "#8E6BEE"],
};
// Los dos lóbulos de la S, cada uno recortado por su hoja.
const LOBES = [
  { c: [455, 537], r: 163, pane: "topLeft", colors: ["#2AA3DC", "#4079EA"] },
  { c: [745, 664], r: 164, pane: "bottomRight", colors: ["#2088EA", "#6B50D2"] },
];

const n = (v) => +v.toFixed(1);
const lerp = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];

function rounded({ at, r }) {
  const d = [];
  at.forEach((p, i) => {
    const before = at[(i + 3) % 4], after = at[(i + 1) % 4];
    const near = (q) => lerp(p, q, r[i] / Math.hypot(q[0] - p[0], q[1] - p[1])).map(n);
    d.push(`${i ? "L" : "M"}${near(before)}Q${p.map(n)} ${near(after)}`);
  });
  return d.join("") + "Z";
}

/// El polígono, encogido (o crecido, en negativo) la misma distancia por todos sus lados.
function inset({ at, r }, by) {
  const lines = at.map((p, i) => {
    const q = at[(i + 1) % 4];
    const long = Math.hypot(q[0] - p[0], q[1] - p[1]);
    const u = [(q[0] - p[0]) / long, (q[1] - p[1]) / long];
    return { p: [p[0] - u[1] * by, p[1] + u[0] * by], u };
  });
  const corners = lines.map((b, i) => {
    const a = lines[(i + 3) % 4];
    const cross = a.u[0] * b.u[1] - a.u[1] * b.u[0];
    const t = ((b.p[0] - a.p[0]) * b.u[1] - (b.p[1] - a.p[1]) * b.u[0]) / cross;
    return [a.p[0] + a.u[0] * t, a.p[1] + a.u[1] * t];
  });
  return { at: corners, r: r.map((v) => Math.max(v - by, 2)) };
}

/// Círculo recortado por una hoja, como polígono fino.
function lobe({ c, r, pane }, at = PANES[pane].at) {
  let points = Array.from({ length: 180 }, (_, i) => {
    const a = (i / 180) * 2 * Math.PI;
    return [c[0] + r * Math.cos(a), c[1] + r * Math.sin(a)];
  });
  at.forEach((p, i) => {
    const q = at[(i + 1) % 4];
    const side = (v) => (q[0] - p[0]) * (v[1] - p[1]) - (q[1] - p[1]) * (v[0] - p[0]);
    points = points.flatMap((v, k) => {
      const w = points[(k + 1) % points.length];
      const [a, b] = [side(v), side(w)];
      const cut = a * b < 0 ? [lerp(v, w, a / (a - b))] : [];
      return a >= 0 ? [v, ...cut] : cut;
    });
  });
  return "M" + points.map((p) => p.map(n)).join("L") + "Z";
}

function gradient(id, points, colors) {
  const xs = points.map((p) => p[0]), ys = points.map((p) => p[1]);
  const stops = colors.map((c, i) => `<stop offset="${i / (colors.length - 1)}" stop-color="${c}"/>`);
  return `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="${n(Math.min(...xs))}" y1="${n(Math.min(...ys))}" x2="${n(Math.max(...xs))}" y2="${n(Math.max(...ys))}">${stops.join("")}</linearGradient>`;
}

/// `gap`: cuánto se ensancha la cruz para que no se cierre en tamaños pequeños.
function svg({ gap = 0, edge = true, lobes = true } = {}) {
  const defs = [], body = [];
  for (const [name, pane] of Object.entries(PANES)) {
    const shape = inset(pane, gap);
    defs.push(gradient(name, shape.at, COLORS[name]));
    body.push(`<path fill="url(#${name})" d="${rounded(shape)}"/>`);
    for (const l of LOBES.filter((l) => lobes && l.pane === name)) {
      const [[x, y], r] = [l.c, l.r];
      defs.push(gradient(name + "Lobe", [[x - r / 2, y - r], [x + r / 2, y + r]], l.colors));
      body.push(`<path fill="url(#${name}Lobe)" d="${lobe(l, shape.at)}"/>`);
    }
    // El canto de cristal, por dentro.
    if (edge) body.push(`<path fill="none" stroke="#FFFFFF" stroke-opacity="0.34" stroke-width="11" d="${rounded(inset(shape, 5.5))}"/>`);
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${SIDE} ${SIDE}" width="${SIDE}" height="${SIDE}">\n<defs>\n${defs.join("\n")}\n</defs>\n${body.join("\n")}\n</svg>\n`;
}

// El logo en trazos: se dibuja y se desdibuja, sin parar. En un navegador se anima solo; el
// panel lee de aquí las líneas, el grosor y los tiempos (`src/panel/loading.rs`).
const LINE = 58, CYCLE = 1.8, STAGGER = 0.1;

// Las hojas de la S llevan su lóbulo como una muesca en el canto que da a la cruz: un solo
// trazo por hoja. Es más pequeña que en el logo, para que no se pegue al borde.
const NOTCHES = { topLeft: { side: 1, c: [470, 505], r: 105 }, bottomRight: { side: 3, c: [724, 696], r: 105 } };

/// El contorno de una hoja como puntos muy seguidos: así se sabe también cuánto mide.
function trace({ at, r }, notch) {
  const points = at.flatMap((p, i) => {
    const near = (q) => lerp(p, q, r[i] / Math.hypot(q[0] - p[0], q[1] - p[1]));
    const [a, b] = [near(at[(i + 3) % 4]), near(at[(i + 1) % 4])];
    const corner = Array.from({ length: 9 }, (_, k) => lerp(lerp(a, p, k / 8), lerp(p, b, k / 8), k / 8));
    if (notch?.side !== i) return corner;
    // El canto es vertical: del primer cruce con el círculo al segundo, rodeándolo por dentro.
    const { c, r: radius } = notch;
    const open = Math.acos((p[0] - c[0]) / radius * Math.sign(p[0] - c[0]));
    const start = p[0] > c[0] ? -open : Math.PI - open;
    const turn = 2 * Math.PI - 2 * open;
    const arc = Array.from({ length: 41 }, (_, k) => start - turn * k / 40);
    return [...corner, ...arc.map((v) => [c[0] + radius * Math.cos(v), c[1] + radius * Math.sin(v)])];
  });
  const long = points.reduce((sum, p, i) => {
    const q = points[(i + 1) % points.length];
    return sum + Math.hypot(q[0] - p[0], q[1] - p[1]);
  }, 0);
  return { d: "M" + points.map((p) => p.map(n)).join("L") + "Z", long };
}

function loading() {
  const lines = Object.entries(PANES).map(([name, pane]) => trace(inset(pane, LINE / 2), NOTCHES[name]));
  // Escondida, la línea se aparta también lo que sobresale su punta redonda.
  const paths = lines.map(({ d, long }, i) =>
    `<path style="--long:${n(long)}px;animation-delay:${n(i * STAGGER * 100) / 100}s" d="${d}"/>`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${SIDE} ${SIDE}" width="${SIDE}" height="${SIDE}" fill="none" stroke="#FFFFFF" stroke-width="${LINE}" stroke-linecap="round" stroke-linejoin="round">
<style>
path { --out: calc(var(--long) + ${LINE}px); stroke-dasharray: var(--long) calc(var(--long) + ${2 * LINE}px); animation: loading ${CYCLE}s ease-in-out infinite both }
@keyframes loading { from { stroke-dashoffset: var(--out) } 42%, 62% { stroke-dashoffset: 0 } to { stroke-dashoffset: calc(-1 * var(--out)) } }
@media (prefers-reduced-motion: reduce) { path { animation: none } }
</style>
${paths.join("\n")}
</svg>
`;
}

const variant = (size) =>
  size <= 20 ? svg({ gap: 14, edge: false, lobes: false })
  : size <= 32 ? svg({ gap: 6, edge: false })
  : svg();

// Edge los pinta todos de una vez en un lienzo y los devuelve como texto en la página.
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const jobs = JSON.stringify(sizes.map((size) => ({ size, svg: variant(size) }))).replaceAll("<", "\\u003c");
const page = `<!doctype html><pre id="out"></pre><script>
Promise.all(${jobs}.map(async ({ size, svg }) => {
  const image = new Image();
  image.src = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  await image.decode();
  const canvas = Object.assign(document.createElement("canvas"), { width: size, height: size });
  canvas.getContext("2d").drawImage(image, 0, 0, size, size);
  return canvas.toDataURL("image/png").split(",")[1];
})).then((all) => { document.getElementById("out").textContent = "PNG:" + all.join(" ") + ":END"; });
</script>`;
const temp = mkdtempSync(join(tmpdir(), "slopuify-icon-"));
let dom;
try {
  writeFileSync(join(temp, "page.html"), page);
  dom = execFileSync(EDGE, ["--headless", "--disable-gpu", "--no-first-run", `--user-data-dir=${join(temp, "edge")}`,
    "--virtual-time-budget=5000", "--dump-dom", pathToFileURL(join(temp, "page.html")).href],
    { encoding: "utf8", timeout: 40_000, maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "ignore"] });
} catch (e) {
  // A veces Edge tarda en cerrarse aunque ya lo haya devuelto todo.
  dom = e.stdout ?? "";
} finally {
  try { rmSync(temp, { recursive: true, force: true, maxRetries: 3 }); } catch {}
}
const found = dom.match(/PNG:([^:]+):END/);
if (!found) throw new Error("Edge no ha devuelto las imágenes");
const images = found[1].split(" ").map((data, i) => ({ size: sizes[i], data: Buffer.from(data, "base64") }));

const head = Buffer.alloc(6 + 16 * images.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(images.length, 4);
let offset = head.length;
images.forEach(({ size, data }, i) => {
  const at = 6 + 16 * i;
  head[at] = head[at + 1] = size % 256; // 256 se escribe como 0
  head.writeUInt16LE(1, at + 4);
  head.writeUInt16LE(32, at + 6);
  head.writeUInt32LE(data.length, at + 8);
  head.writeUInt32LE(offset, at + 12);
  offset += data.length;
});
const here = (name) => new URL(name, import.meta.url);
writeFileSync(here("logo.svg"), svg());
writeFileSync(here("loading.svg"), loading());
writeFileSync(here("slopuify.ico"), Buffer.concat([head, ...images.map((i) => i.data)]));
console.log(`logo.svg, loading.svg y slopuify.ico (${images.map((i) => i.size).join(", ")} px)`);
