// The keyboard drawing's keys, painted on a canvas: the dark wells the keys
// stand in, the light between them, the caps and their shading. The letters,
// the case, the screen and the knob are ordinary elements around it
// (components/KeyboardView.tsx), so they stay text and take clicks.
//
// What never changes at one size (wells, shading) is painted once and kept;
// a light that moves costs one pass over the caps.

import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { KeyGeo } from "../bindings/KeyGeo";
import { capOf, CAPS, keyRole, over, SHADE, WELL, type Rgb } from "./keyColor";
import { CASE } from "./keyScale";

/** How far the canvas reaches past the keys, in keys. */
export const REACH = 0.3;

type Place = Pick<KeyGeo, "x" | "y" | "w" | "h">;

/** Where keys side by side meet on an edge: their wells are one, straight
 *  along it. `[x, y, dx, dy]`: the point and the side to fill. */
function joins(keys: readonly Place[]): [number, number, number, number][] {
  const out: [number, number, number, number][] = [];
  const eq = (a: number, b: number) => Math.abs(a - b) < 0.03;
  for (const a of keys)
    for (const b of keys) {
      if (a === b) continue;
      if (eq(a.x + a.w, b.x)) {
        if (eq(a.y, b.y)) out.push([b.x, a.y, 0, -1]);
        if (eq(a.y + a.h, b.y + b.h)) out.push([b.x, a.y + a.h, 0, 1]);
      }
      if (eq(a.y + a.h, b.y) && a.x < b.x + b.w && b.x < a.x + a.w) {
        if (eq(a.x, b.x)) out.push([a.x, b.y, -1, 0]);
        if (eq(a.x + a.w, b.x + b.w)) out.push([a.x + a.w, b.y, 1, 0]);
      }
    }
  return out;
}

const WELL_EDGE = 0.07;
const WELL_ROUND = 0.16;

/** The wells, in keys: rounded where a group of keys ends, straight where
 *  two keys meet. */
function wells(keys: readonly Place[]): Path2D {
  const p = new Path2D();
  const e = WELL_EDGE;
  const s = e + 0.12;
  for (const k of keys) p.roundRect(k.x - e, k.y - e, k.w + 2 * e, k.h + 2 * e, WELL_ROUND);
  for (const [x, y, dx, dy] of joins(keys)) {
    if (dy) p.rect(x - s, dy < 0 ? y - e : y + e - s, 2 * s, s);
    else p.rect(dx < 0 ? x - e : x + e - s, y - s, s, 2 * s);
  }
  return p;
}

const pathOf = new WeakMap<GeometryInfo, Path2D>();
function wellPath(g: GeometryInfo): Path2D {
  let p = pathOf.get(g);
  if (!p) pathOf.set(g, (p = wells(g.keys)));
  return p;
}

type Box = [x: number, y: number, w: number, h: number];
type Ctx = CanvasRenderingContext2D;

/** `small`: not worth the graphics card's while (a few thousand pixels
 *  painted over and over, each blended with what is there). */
function canvas(w: number, h: number, small = false): Ctx {
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.ceil(w));
  c.height = Math.max(1, Math.ceil(h));
  return c.getContext("2d", { willReadFrequently: small })!;
}

const fillRound = (c: Ctx, [x, y, w, h]: Box, r: number) => {
  c.beginPath();
  c.roundRect(x, y, w, h, r);
  c.fill();
};
const css = (rgb: ArrayLike<number>, at = 0) => `rgb(${rgb[at]! | 0} ${rgb[at + 1]! | 0} ${rgb[at + 2]! | 0})`;

/** Pixels per key of the light between the keys: painted small and drawn
 *  large, which is what makes it soft. */
const GLOW = 6;
const GLOW_EDGE = 1;

/** One keyboard at one size, ready to paint. */
export interface Plan {
  width: number;
  height: number;
  /** Each key's cap and the top of it, in whole device pixels, so their
   *  edges stay sharp. */
  caps: Box[];
  tops: Box[];
  round: number;
  /** How far a key held down sinks. */
  sink: number;
  wells: HTMLCanvasElement;
  shade: HTMLCanvasElement;
  mask: HTMLCanvasElement;
  light: Ctx;
  lit: Ctx;
}

/** `u`: a key's width in device pixels. */
export function plan(g: GeometryInfo, u: number): Plan {
  const width = Math.ceil((g.width + 2 * REACH) * u);
  const height = Math.ceil((g.height + 2 * REACH) * u);
  const px = (v: number) => Math.max(1, Math.round(v * u));
  const at = (v: number) => Math.round((v + REACH) * u);
  const gap = px(0.035);
  const caps = g.keys.map((k): Box => {
    const [x, y] = [at(k.x) + gap, at(k.y) + gap];
    return [x, y, at(k.x + k.w) - gap - x, at(k.y + k.h) - gap - y];
  });
  const [side, above, below] = [px(0.068), px(0.034), px(0.116)];
  const tops = caps.map(([x, y, w, h]): Box => [x + side, y + above, w - 2 * side, h - above - below]);
  const round = 0.12 * u;

  const path = wellPath(g);
  const wellsIn = (c: Ctx, color: string, down: number) => {
    c.save();
    c.setTransform(u, 0, 0, u, REACH * u, REACH * u + down);
    c.fillStyle = color;
    c.fill(path);
    c.restore();
  };
  // The lower rim of each well catches light; the upper one is in shadow.
  const base = canvas(width, height);
  wellsIn(base, "rgb(255 255 255 / 0.13)", Math.max(1, 0.03 * u));
  base.globalCompositeOperation = "destination-out";
  wellsIn(base, "#000", 0);
  base.globalCompositeOperation = "source-over";
  const well = canvas(width, height);
  wellsIn(well, "#08090b", 0);
  well.globalCompositeOperation = "source-atop";
  wellsIn(well, css(WELL), 0.05 * u);
  base.drawImage(well.canvas, 0, 0);

  const shade = canvas(width, height);
  caps.forEach((cap, i) => {
    const [, y, , h] = cap;
    const top = tops[i]!;
    const [tx, ty, tw, th] = top;
    // The cap's sides, seen around its top.
    let d = shade.createLinearGradient(0, y, 0, y + h);
    d.addColorStop(0, "rgb(255 255 255 / 0.1)");
    d.addColorStop(0.5, "rgb(0 0 0 / 0.08)");
    d.addColorStop(1, "rgb(0 0 0 / 0.4)");
    shade.fillStyle = d;
    fillRound(shade, cap, round);
    // Not on the top: it has a shading of its own.
    shade.globalCompositeOperation = "destination-out";
    shade.fillStyle = "#000";
    fillRound(shade, top, round * 0.85);
    shade.globalCompositeOperation = "source-over";
    d = shade.createLinearGradient(0, ty, 0, ty + th);
    d.addColorStop(0, `rgb(255 255 255 / ${SHADE.top})`);
    d.addColorStop(0.45, `rgb(255 255 255 / ${SHADE.middle})`);
    d.addColorStop(0.5, "rgb(0 0 0 / 0)");
    d.addColorStop(1, `rgb(0 0 0 / ${SHADE.bottom})`);
    shade.fillStyle = d;
    fillRound(shade, top, round * 0.85);
    // A fine line of light along the top's upper edge.
    shade.save();
    shade.beginPath();
    shade.roundRect(tx, ty, tw, th, round * 0.85);
    shade.clip();
    shade.beginPath();
    shade.roundRect(tx + 0.5, ty + 0.5, tw - 1, th + u * 0.3, round * 0.85);
    shade.strokeStyle = "rgb(255 255 255 / 0.22)";
    shade.lineWidth = Math.max(1, Math.round(u / 48));
    shade.stroke();
    shade.restore();
  });

  // The light is soft: half the size is enough for it.
  const half = canvas(width / 2, height / 2);
  half.setTransform(u / 2, 0, 0, u / 2, (REACH * u) / 2, (REACH * u) / 2);
  half.fillStyle = "#000";
  half.fill(path);
  return {
    width,
    height,
    caps,
    tops,
    round,
    sink: Math.max(1, Math.round(0.05 * u)),
    wells: base.canvas,
    shade: shade.canvas,
    mask: half.canvas,
    light: canvas((g.width + 2 * GLOW_EDGE) * GLOW, (g.height + 2 * GLOW_EDGE) * GLOW, true),
    lit: canvas(width / 2, height / 2),
  };
}

/** The light that comes out between the keys, kept to the wells; `part`: the
 *  only part of the drawing to paint. */
function paintLight(c: Ctx, g: GeometryInfo, p: Plan, light: ArrayLike<number>, u: number, [x, y, w, h]: Box) {
  const s = p.light;
  s.setTransform(1, 0, 0, 1, 0, 0);
  s.globalAlpha = 1;
  s.globalCompositeOperation = "source-over";
  s.fillStyle = "#000";
  s.fillRect(0, 0, s.canvas.width, s.canvas.height);
  s.setTransform(GLOW, 0, 0, GLOW, GLOW_EDGE * GLOW, GLOW_EDGE * GLOW);
  // Not added up: between four orange keys the light would turn yellow.
  s.globalCompositeOperation = "lighten";
  // With no key lit the layer is painted all the same: it also makes the
  // wells' outline a little firmer, which must not depend on the light.
  g.keys.forEach((k, i) => {
    if (light[i * 3]! + light[i * 3 + 1]! + light[i * 3 + 2]! < 8) return;
    s.fillStyle = css(light, i * 3);
    for (const [edge, share] of [
      [0.5, 0.16],
      [0.27, 0.28],
      [0.08, 0.5],
    ] as const) {
      s.globalAlpha = share;
      s.fillRect(k.x - edge, k.y - edge, k.w + 2 * edge, k.h + 2 * edge);
    }
  });
  const t = p.lit;
  t.save();
  t.beginPath();
  // A little more than the part: enlarged, its edge takes in what is beside.
  t.rect(x / 2 - 2, y / 2 - 2, Math.ceil(w / 2) + 4, Math.ceil(h / 2) + 4);
  t.clip();
  t.globalCompositeOperation = "copy";
  t.drawImage(p.mask, 0, 0);
  t.globalCompositeOperation = "source-in";
  const k = u / 2 / GLOW;
  t.imageSmoothingQuality = "high";
  t.drawImage(s.canvas, (REACH - GLOW_EDGE) * (u / 2), (REACH - GLOW_EDGE) * (u / 2), s.canvas.width * k, s.canvas.height * k);
  t.restore();
  c.globalCompositeOperation = "lighter";
  c.globalAlpha = 0.62;
  c.drawImage(t.canvas, 0, 0, p.width, p.height);
  c.globalAlpha = 1;
  c.globalCompositeOperation = "source-over";
}

/** The sides of a cap are its own colour, darker. */
const SIDE = 0.56;

/**
 * Paints the keys as `look` says: its faces are the colours of the caps'
 * tops (keyColor.ts `capOf`), its light what is under them. `part`: only
 * this part of the drawing changed.
 */
function paint(c: Ctx, g: GeometryInfo, p: Plan, u: number, { faces, light, down }: Look, part: Box) {
  const [left, top, wide, high] = part;
  c.save();
  c.beginPath();
  c.rect(left, top, wide, high);
  c.clip();
  c.clearRect(left, top, wide, high);
  c.drawImage(p.wells, 0, 0);
  paintLight(c, g, p, light, u, part);
  const side = [0, 0, 0];
  p.caps.forEach((cap, i) => {
    if (cap[0] > left + wide || cap[0] + cap[2] < left || cap[1] > top + high || cap[1] + cap[3] < top) return;
    for (let j = 0; j < 3; j++) side[j] = faces[i * 3 + j]! * SIDE;
    c.fillStyle = css(side);
    fillRound(c, cap, p.round);
    const [x, y, w, h] = p.tops[i]!;
    c.fillStyle = css(faces, i * 3);
    fillRound(c, [x, down?.has(g.keys[i]!.led) ? y + p.sink : y, w, h], p.round * 0.85);
  });
  c.drawImage(p.shade, 0, 0);
  c.restore();
}

/** The part of the drawing where `b` differs from `a`, with the light around
 *  the keys that changed; `null`: nothing does. */
function changed(p: Plan, keys: readonly KeyGeo[], u: number, a: Look, b: Look): Box | null {
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  p.caps.forEach(([x, y, w, h], i) => {
    const led = keys[i]!.led;
    let same = (a.down?.has(led) ?? false) === (b.down?.has(led) ?? false);
    for (let j = i * 3; same && j < i * 3 + 3; j++) same = a.faces[j] === b.faces[j] && a.light[j] === b.light[j];
    if (same) return;
    x0 = Math.min(x0, x);
    y0 = Math.min(y0, y);
    x1 = Math.max(x1, x + w);
    y1 = Math.max(y1, y + h);
  });
  if (x1 < 0) return null;
  // As far as a key's light reaches, on whole pixels of the light's canvas,
  // which is half the size.
  const edge = 0.7 * u;
  const even = (v: number) => 2 * Math.floor(v / 2);
  x0 = Math.max(0, even(x0 - edge));
  y0 = Math.max(0, even(y0 - edge));
  return [x0, y0, Math.min(p.width, even(x1 + edge) + 2) - x0, Math.min(p.height, even(y1 + edge) + 2) - y0];
}

/** How much white each tone gets on the small drawing: the tones stay apart. */
const SMALL_CAPS = { letter: 0.55, modifier: 0.34, accent: 0.8 };

/**
 * The whole keyboard at a few pixels a key, for the menu: its case, its keys
 * in their three tones, its screen and knob, with the lights off. `u`: a
 * key's width in device pixels.
 */
export function paintSmall(c: Ctx, g: GeometryInfo, u: number) {
  const [w, h] = [(g.width + 2 * CASE) * u, (g.height + 2 * CASE) * u];
  const line = Math.max(1, u * 0.12);
  const body = c.createLinearGradient(0, 0, 0, h);
  body.addColorStop(0, "#34373c");
  body.addColorStop(0.2, "#212327");
  body.addColorStop(1, "#141518");
  c.fillStyle = body;
  fillRound(c, [0, 0, w, h], u * 0.6);
  c.strokeStyle = "rgb(255 255 255 / 0.2)";
  c.lineWidth = line;
  c.beginPath();
  c.roundRect(line / 2, line / 2, w - line, h - line, u * 0.55);
  c.stroke();
  c.save();
  c.translate(CASE * u, CASE * u);
  c.scale(u, u);
  c.fillStyle = "#08090b";
  c.fill(wellPath(g));
  for (const k of g.keys) {
    // Lighter than on the large drawing, and the case darker: this small,
    // the gaps take much of each cap's light away.
    c.fillStyle = css(over(CAPS[keyRole(k.hid)], SMALL_CAPS[keyRole(k.hid)]));
    fillRound(c, [k.x + 0.08, k.y + 0.09, k.w - 0.16, k.h - 0.18], 0.14);
  }
  if (g.screen) {
    c.fillStyle = "#050607";
    fillRound(c, [g.screen.x, g.screen.y, g.screen.w, g.screen.h], 0.13);
  }
  if (g.knob) {
    c.fillStyle = "#c9cdd3";
    c.beginPath();
    c.arc(g.knob.x + g.knob.d / 2, g.knob.y + g.knob.d / 2, g.knob.d * 0.38, 0, 2 * Math.PI);
    c.fill();
  }
  c.restore();
}

/** What the keys show: three bytes a key, in the order of the drawing. */
export interface Look {
  faces: Float32Array;
  light: Float32Array;
  down?: ReadonlySet<number>;
}

const alike = (a: Look, b: Look) =>
  a.faces.length === b.faces.length &&
  a.faces.every((v, i) => v === b.faces[i]) &&
  a.light.every((v, i) => v === b.light[i]) &&
  (a.down?.size ?? 0) === (b.down?.size ?? 0) &&
  [...(a.down ?? [])].every((led) => b.down?.has(led));

/** A change of light is eased, as light is; this long. */
const EASE_MS = 220;
/** Time between two paintings while the light moves (about 30 a second). */
const STEP_MS = 30;
/** The same for the slow rainbow that stands in for a light nobody can read. */
const DRIFT_STEP_MS = 60;

/** Keeps one canvas showing the keys. It paints only when something changed.
 *  A change of light is eased while the drawing is in sight; the look that
 *  moves by itself moves while it is looked at (attention.ts). */
export class KeyPainter {
  private readonly c: Ctx;
  private g: GeometryInfo | null = null;
  private p: Plan | null = null;
  private u = 0;
  private now: Look | null = null;
  /** What is on the canvas; `null`: nothing, or not this. */
  private on: Look | null = null;
  private from: Look | null = null;
  private goal: Look | null = null;
  private started = 0;
  private raf = 0;
  private timer = 0;
  private seen = true;
  private lookedAt = true;
  private drift: ((ms: number) => Look) | null = null;

  constructor(private readonly canvas: HTMLCanvasElement) {
    this.c = canvas.getContext("2d")!;
    // The graphics driver restarted: everything painted so far is gone.
    canvas.addEventListener("contextrestored", this.again);
  }

  /** `u`: a key's width in CSS pixels. */
  size(g: GeometryInfo, u: number, scale: number) {
    const wide = u * scale;
    // Not laid out (or hidden): there is no width yet.
    if (!(u > 0) || (g === this.g && wide === this.u)) return;
    this.g = g;
    this.u = wide;
    this.p = plan(g, wide);
    this.canvas.width = this.p.width;
    this.canvas.height = this.p.height;
    this.canvas.style.width = `${this.p.width / scale}px`;
    this.canvas.style.height = `${this.p.height / scale}px`;
    this.on = null;
    this.repaint();
  }

  /** `ease`: the light changes softly to `look`; otherwise at once. */
  show(look: Look, ease: boolean) {
    // A page that draws itself again mostly shows the same.
    if (!this.drift && this.goal && alike(this.goal, look)) return;
    this.drift = null;
    const now = this.now;
    this.goal = look;
    if (!ease || !this.seen || !now || now.faces.length !== look.faces.length) {
      this.stop();
      this.now = look;
      this.repaint();
      return;
    }
    // From what is on the screen now, half-way colours included.
    this.from = { faces: now.faces.slice(), light: now.light.slice() };
    this.now = { faces: now.faces.slice(), light: now.light.slice(), down: look.down };
    this.started = performance.now();
    this.run();
  }

  /** A look that keeps moving by itself. */
  move(look: (ms: number) => Look) {
    this.drift = look;
    this.now = look(performance.now());
    this.repaint();
    this.run();
  }

  /** Whether the drawing is in sight, and looked at. */
  visible(inSight: boolean, lookedAt: boolean) {
    this.seen = inSight;
    this.lookedAt = lookedAt;
    if (this.drift) {
      if (lookedAt) this.run();
      else this.stop();
    } else if (!inSight) {
      // A change under way is done at once: the drawing is never left half-way.
      this.stop();
      if (this.goal) this.now = this.goal;
      this.repaint();
    }
  }

  dispose() {
    this.stop();
    this.canvas.removeEventListener("contextrestored", this.again);
  }

  private readonly again = () => {
    if (this.g) this.p = plan(this.g, this.u);
    this.on = null;
    this.repaint();
  };

  private readonly repaint = () => {
    const { g, p, now, on } = this;
    // Between two keyboards: what is to show comes with the next call.
    if (!g || !p || !now || now.faces.length !== g.keys.length * 3) return;
    const part: Box | null = on ? changed(p, g.keys, this.u, on, now) : [0, 0, p.width, p.height];
    if (!part) return;
    paint(this.c, g, p, this.u, now, part);
    this.on = { faces: now.faces.slice(), light: now.light.slice(), down: now.down };
  };

  private stop() {
    cancelAnimationFrame(this.raf);
    window.clearTimeout(this.timer);
    this.raf = this.timer = 0;
  }

  /** Paints again `wait` ms from now: a timer, because asking for every
   *  frame of the screen costs even when nothing is painted in it. */
  private run(wait = 0) {
    if (this.raf || this.timer || !(this.drift ? this.lookedAt : this.seen)) return;
    const next = () => {
      this.timer = 0;
      this.raf = requestAnimationFrame(this.frame);
    };
    // The next frame comes up to 16 ms after the timer.
    if (wait) this.timer = window.setTimeout(next, wait - 8);
    else next();
  }

  private readonly frame = (t: number) => {
    this.raf = 0;
    if (this.drift) {
      this.now = this.drift(t);
      this.repaint();
      this.run(DRIFT_STEP_MS);
      return;
    }
    const { from, now, goal } = this;
    if (!from || !now || !goal) return;
    const k = Math.min(1, Math.max(0, (t - this.started) / EASE_MS));
    const e = 1 - (1 - k) ** 3;
    for (const part of ["faces", "light"] as const)
      for (let i = 0; i < now[part].length; i++) now[part][i] = from[part][i]! + (goal[part][i]! - from[part][i]!) * e;
    if (k === 1) this.now = goal;
    this.repaint();
    if (k < 1) this.run(STEP_MS);
  };
}

/** What the keys show, with the light `lightOf` gives each of them. */
export function lookOf(keys: readonly KeyGeo[], lightOf: (k: KeyGeo) => Rgb | null, down?: ReadonlySet<number>): Look {
  const look: Look = { faces: new Float32Array(keys.length * 3), light: new Float32Array(keys.length * 3), down };
  keys.forEach((k, i) => {
    const light = lightOf(k);
    look.faces.set(capOf(light, keyRole(k.hid)).face, i * 3);
    if (light) look.light.set(light, i * 3);
  });
  return look;
}

/** Rainbow colours by hue: OKLCH 0.76, 0.16 in sRGB. */
const HUES: Rgb[] = Array.from({ length: 360 }, (_, i) => {
  const [L, a, b] = [0.76, 0.16 * Math.cos((i * Math.PI) / 180), 0.16 * Math.sin((i * Math.PI) / 180)];
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return linear.map((v) => 255 * (v <= 0.0031308 ? 12.92 * Math.max(0, v) : 1.055 * Math.min(1, v) ** (1 / 2.4) - 0.055)) as Rgb;
});

/** A light nobody can read, `ms` into its slow drift: a rainbow by place. */
export const rainbow = (keys: readonly KeyGeo[], ms: number) =>
  lookOf(keys, (k) => {
    const hue = (k.x + k.w / 2) * 17 - (ms * 360) / 14_000;
    return HUES[Math.floor(((hue % 360) + 360) % 360)]!;
  });
