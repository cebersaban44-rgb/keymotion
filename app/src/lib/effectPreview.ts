// The effect list's small moving pictures, all on one clock: about twenty of
// them are on the page, so only those in sight are painted, a few times a
// second less than the screen could show, and none while nobody looks
// (attention.ts). What each effect does is in components/EffectThumb.tsx.

import { onStill, whileSeen } from "./attention";

export const COLS = 8;
export const ROWS = 3;

export type Kind = "none" | "pulse" | "flash" | "twinkle" | "dip" | "beat" | "hue" | "shuttle";

/** One key of a preview. */
export interface PreviewKey {
  /** It moves; otherwise it stays at `still`. */
  on: boolean;
  /** Where in the cycle it starts, 0–1. */
  lag: number;
  /** Its level in a still picture, and always when it doesn't move. */
  still: number;
  /** Its hue in a still picture ("hue"). */
  hue: number;
  color: string;
}

export interface Preview {
  kind: Kind;
  /** Seconds a cycle takes. */
  period: number;
  /** The level between flashes. */
  lo: number;
  keys: PreviewKey[];
}

/** Time between two pictures (about 24 a second). */
const STEP_MS = 41;

/** CSS' cubic-bezier(x1, 0, x2, 1): the share of the change done at `x`. */
function eased(x: number, x1: number, x2: number): number {
  let [lo, hi] = [0, 1];
  for (let i = 0; i < 20; i++) {
    const t = (lo + hi) / 2;
    const at = 3 * (1 - t) ** 2 * t * x1 + 3 * (1 - t) * t * t * x2 + t ** 3;
    if (at < x) lo = t;
    else hi = t;
  }
  return 3 * (1 - lo) * lo * lo + lo ** 3;
}
const linear = (x: number) => x;
const easeOut = (x: number) => eased(x, 0, 0.58);
const easeInOut = (x: number) => eased(x, 0.42, 0.58);

type Curve = { ease: (x: number) => number; points: [at: number, level: number][] };

/** How bright a key is through one cycle. */
function curveOf(kind: Kind, lo: number): Curve | null {
  switch (kind) {
    case "pulse":
      return { ease: easeInOut, points: [[0, lo], [0.5, 1], [1, lo]] };
    case "flash":
      return { ease: easeOut, points: [[0, 1], [0.4, lo], [1, lo]] };
    case "twinkle":
      return { ease: linear, points: [[0, lo], [0.06, 1], [0.22, lo], [1, lo]] };
    case "dip":
      return { ease: easeOut, points: [[0, 1], [0.06, 0.04], [0.45, 1], [1, 1]] };
    case "beat":
      return { ease: easeOut, points: [[0, 0.15], [0.1, 1], [0.2, 0.4], [0.3, 1], [0.5, 0.15], [1, 0.15]] };
    default:
      return null;
  }
}

const POINTS = 256;
const tables = new Map<string, Float32Array>();

/** The levels of a cycle, worked out once for each kind and floor. */
export function levels(kind: Kind, lo: number): Float32Array | null {
  const curve = curveOf(kind, lo);
  if (!curve) return null;
  const name = `${kind} ${lo}`;
  let table = tables.get(name);
  if (!table) {
    table = Float32Array.from({ length: POINTS }, (_, i) => {
      const x = i / POINTS;
      const next = curve.points.findIndex(([at]) => at > x);
      const [[from, a], [to, b]] = [curve.points[next - 1]!, curve.points[next]!];
      return a + (b - a) * curve.ease((x - from) / (to - from));
    });
    tables.set(name, table);
  }
  return table;
}

const HUES = Array.from({ length: 72 }, (_, i) => `oklch(0.74 0.17 ${i * 5})`);
const hueAt = (turn: number) => HUES[Math.floor((((turn % 1) + 1) % 1) * HUES.length)]!;

/** The band of the shuttle effect: dark but for a lit stretch, wider than
 *  the picture and moved from one side to the other and back. */
const BAND = 2.6;
const BAND_FROM = 0.22;
const BAND_TO = 0.78;

type Span = [start: number, size: number];

interface Item {
  canvas: HTMLCanvasElement;
  c: CanvasRenderingContext2D;
  preview: Preview;
  /** The unlit cap, from the theme. */
  cap: string;
  /** Where each column and row starts and how wide it is, in the screen's
   *  own pixels: whole ones, so edges stay sharp, with the same gap between
   *  all of them. */
  x: Span[];
  y: Span[];
  round: number;
  seen: boolean;
  /** What each key shows (level and colour): only keys that change are
   *  painted, and most effects leave most keys alone most of the time. */
  shown: string[];
}

const items = new Set<Item>();
const byCanvas = new WeakMap<Element, Item>();
let still = false;
let timer = 0;
let frame = 0;

const moves = (p: Preview) => p.kind === "shuttle" || p.keys.some((k) => k.on);

function draw(it: Item, ms: number) {
  const { c, canvas, preview: p, round, shown } = it;
  if (!it.x.length) return;
  const table = levels(p.kind, p.lo);
  const turn = ms / 1000 / p.period;
  // The band lies over all of them and what is between them.
  if (p.kind === "shuttle") {
    shown.length = 0;
    c.clearRect(0, 0, canvas.width, canvas.height);
  }
  p.keys.forEach((k, i) => {
    const moving = k.on && !still;
    const phase = (((turn - k.lag) % 1) + 1) % 1;
    // In steps too small to see.
    const level = Math.round((moving && table ? table[Math.floor(phase * POINTS)]! : k.still) * 100) / 100;
    const color = p.kind === "hue" ? hueAt(moving ? phase : k.hue / 360) : k.color;
    const now = `${level} ${color}`;
    if (shown[i] === now) return;
    shown[i] = now;
    const [x, w] = it.x[i % COLS]!;
    const [y, h] = it.y[Math.floor(i / COLS)]!;
    c.clearRect(x, y, w, h);
    c.beginPath();
    c.roundRect(x, y, w, h, round);
    if (level < 1) {
      c.globalAlpha = 1;
      c.fillStyle = it.cap;
      c.fill();
    }
    if (level <= 0) return;
    c.globalAlpha = level;
    c.fillStyle = color;
    c.fill();
  });
  if (p.kind !== "shuttle") return;
  // In a still picture the band is in the middle.
  const there = still ? 0.5 : turn % 2;
  const way = easeInOut(there > 1 ? 2 - there : there);
  const w = canvas.width * BAND;
  const left = (canvas.width - w) * (BAND_FROM + (BAND_TO - BAND_FROM) * way);
  const band = c.createLinearGradient(left, 0, left + w, 0);
  for (const [at, dark] of [[0, 0.88], [0.42, 0.88], [0.47, 0], [0.53, 0], [0.58, 0.88], [1, 0.88]] as const) band.addColorStop(at, `rgb(8 9 11 / ${dark})`);
  c.globalAlpha = 1;
  c.fillStyle = band;
  c.fillRect(0, 0, canvas.width, canvas.height);
}

/** One clock for all of them; it stops with the last one in sight. */
function run() {
  if (timer || frame || still) return;
  if (![...items].some((it) => it.seen && moves(it.preview))) return;
  timer = window.setTimeout(() => {
    timer = 0;
    frame = requestAnimationFrame((now) => {
      frame = 0;
      for (const it of items) if (it.seen && moves(it.preview)) draw(it, now);
      run();
    });
  }, STEP_MS - 8);
}

const drawAll = () => items.forEach((it) => draw(it, performance.now()));

function measure(it: Item) {
  const scale = window.devicePixelRatio;
  // Its own size, whatever an opening page scales it to.
  const style = getComputedStyle(it.canvas);
  const [width, height] = [style.width, style.height].map((v) => Math.round(parseFloat(v) * scale)) as [number, number];
  it.cap = style.color;
  // Not laid out (or hidden).
  if (!(width > 0)) return;
  if (it.canvas.width !== width || it.canvas.height !== height) Object.assign(it.canvas, { width, height });
  else it.c.clearRect(0, 0, width, height);
  // Space around and between the keys: 4 and 2 pixels (styles.css .fxp).
  const [pad, gap] = [Math.round(4 * scale), Math.max(1, Math.round(2 * scale))];
  const key = (width - 2 * pad - (COLS - 1) * gap) / COLS;
  const start = (i: number) => Math.round(pad + i * (key + gap));
  const place = (n: number) => Array.from({ length: n }, (_, i): Span => [start(i), start(i + 1) - gap - start(i)]);
  it.x = place(COLS);
  it.y = place(ROWS);
  it.round = 2 * scale;
  it.shown = [];
  draw(it, performance.now());
}

let sizes: ResizeObserver | null = null;

function start() {
  if (sizes) return;
  sizes = new ResizeObserver((list) => list.forEach((e) => byCanvas.get(e.target) && measure(byCanvas.get(e.target)!)));
  onStill((on) => {
    still = on;
    drawAll();
    run();
  });
  // Another scale, or a screen with another one: as many pixels as it has.
  const scaled = () => {
    matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener("change", scaled, { once: true });
    items.forEach(measure);
  };
  scaled();
  // The theme's cap colour.
  new MutationObserver(() => items.forEach(measure)).observe(document.documentElement, { attributeFilter: ["data-theme"] });
}

/** Shows `preview` on `canvas` until the returned function is called. */
export function showPreview(canvas: HTMLCanvasElement, preview: Preview): () => void {
  start();
  const it: Item = { canvas, c: canvas.getContext("2d")!, preview, cap: "", x: [], y: [], round: 0, seen: false, shown: [] };
  items.add(it);
  byCanvas.set(canvas, it);
  measure(it);
  sizes!.observe(canvas);
  // The graphics driver restarted: the canvas is empty.
  const again = () => measure(it);
  canvas.addEventListener("contextrestored", again);
  const unwatch = whileSeen(canvas, (_, lookedAt) => {
    it.seen = lookedAt;
    run();
  });
  return () => {
    unwatch();
    canvas.removeEventListener("contextrestored", again);
    sizes?.unobserve(canvas);
    byCanvas.delete(canvas);
    items.delete(it);
  };
}
