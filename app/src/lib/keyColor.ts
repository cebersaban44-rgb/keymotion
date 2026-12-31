// How a key and its light look and are named: parsing the CSS colours the
// pages pass to the keyboard drawing, telling lit from dark keys, the cap
// and its legend (three tones by what the key is for, readable with the light
// on or off), and naming a colour in words for screen readers ("Q, orange"
// instead of "Q #ff8a3d"). Pure: `tools/key-color.test.mjs` measures the
// contrast of every tone and colour.

import type { MessageKey } from "./i18n";

export type Rgb = [number, number, number];

/** "#rgb", "#rrggbb" or "rgb(r, g, b)" → channels; anything else → null. */
export function parseColor(css: string | undefined | null): Rgb | null {
  if (!css) return null;
  const s = css.trim();
  if (s[0] === "#") {
    const h = s.slice(1);
    if (/^[0-9a-f]{3}$/i.test(h)) return [0, 1, 2].map((i) => parseInt(h[i]! + h[i]!, 16)) as Rgb;
    if (/^[0-9a-f]{6}/i.test(h)) return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as Rgb;
    return null;
  }
  const m = /^rgba?\(\s*(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)/i.exec(s);
  return m ? ([m[1], m[2], m[3]].map((v) => Math.min(255, Math.round(Number(v)))) as Rgb) : null;
}

const linear = (c: number) => {
  const v = c / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};

/** WCAG relative luminance, 0 (black) to 1 (white). */
export function luminance([r, g, b]: Rgb): number {
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** Below this the LED is off or too dim to read as a colour. */
const DARK = 0.006;
/** Above this a dark legend reads better than a light one. */
const BRIGHT = 0.18;

export type KeyTone = "off" | "deep" | "bright";

/** Off (drawn as an unlit cap), a deep colour (light legend) or a bright one (dark legend). */
export function keyTone(rgb: Rgb | null): KeyTone {
  if (!rgb) return "off";
  const l = luminance(rgb);
  return l < DARK ? "off" : l > BRIGHT ? "bright" : "deep";
}

/** Keys come in three tones, so a keyboard with its lights off still shows
 *  where its letters, its modifiers and Esc, Enter and the arrows are. */
export type KeyRole = "letter" | "modifier" | "accent";

const ENTER = 0x28;
const ESC = 0x29;
const BACKSPACE = 0x2a;
const SPACE = 0x2c;
const KP_ENTER = 0x58;
const between = (hid: number, from: number, to: number) => hid >= from && hid <= to;

/** A key's role, from its default HID usage (nothing else is known of it). */
export function keyRole(hid: number): KeyRole {
  if (hid === ESC || hid === ENTER || hid === KP_ENTER || between(hid, 0x4f, 0x52)) return "accent";
  const types =
    between(hid, 0x04, 0x27) || // letters and digits
    hid === SPACE ||
    between(hid, 0x2d, 0x38) || // punctuation
    between(hid, 0x3a, 0x45) || // F1–F12
    between(hid, 0x59, 0x64); // the number pad's digits, the key beside an ISO left Shift
  return types ? "letter" : "modifier";
}

/** The legend drawn on a key: none on the space bar, and a short one on a
 *  Backspace no wider than a letter key. */
export const keyLegend = (k: { hid: number; label: string; w: number }) =>
  k.hid === SPACE ? "" : k.hid === BACKSPACE && k.w < 1.5 ? "Bksp" : k.label;

/** The caps with their light off, the same in both themes. Nobody told us the
 *  colour of any keyboard's caps: these are greys, not a claim about it. */
export const CAPS: Record<KeyRole, Rgb> = {
  letter: [74, 79, 88],
  modifier: [54, 58, 66],
  accent: [95, 101, 112],
};
/** What the caps stand in. */
export const WELL: Rgb = [16, 17, 20];
/** Legends: on a bright cap, and on a dark one. */
export const INK: Record<"dark" | "light", Rgb> = { dark: [12, 13, 15], light: [255, 255, 255] };

/** The shading painted over a cap: white at the top edge that is almost gone
 *  half-way down, a little black at the bottom (keyDrawing.ts draws it). */
export const SHADE = { top: 0.11, middle: 0.02, bottom: 0.08 };
/** The most of that white behind a legend, which starts below the edge. */
const BEHIND = 0.1;

/** What a legend's contrast against its cap is kept above (WCAG AA). */
export const READABLE = 4.5;

export const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
/** `rgb` with `share` of white (above zero) or black (below) laid over it. */
export const over = (rgb: Rgb, share: number) => rgb.map((v) => (share > 0 ? v + (255 - v) * share : v * (1 + share))) as Rgb;

export interface Cap {
  /** The cap's top. */
  face: Rgb;
  /** The legend on it. */
  ink: "dark" | "light";
}

/** The least contrast a legend has on a cap with its shading: a white one at
 *  its top, a dark one at its foot. */
export const legendContrast = (face: Rgb, ink: Cap["ink"]) =>
  contrast(luminance(INK[ink]), luminance(ink === "light" ? over(face, BEHIND) : face));

/**
 * A cap with `light` on it (`null`: none). The light adds to the cap, whose
 * own grey gives way as the light gets stronger, so a strong colour is the
 * one chosen and a dim one only tints the cap. In the narrow band where neither legend would be
 * readable the cap is moved a little to the darker or the lighter side.
 */
export function capOf(light: Rgb | null, role: KeyRole): Cap {
  const cap = CAPS[role];
  const grey = light ? 1 - 0.96 * (Math.max(...light) / 255) : 1;
  let face = cap.map((v, i) => 255 - (255 - v * grey) * (1 - (light?.[i] ?? 0) / 255)) as Rgb;
  const ink = legendContrast(face, "light") >= legendContrast(face, "dark") ? "light" : "dark";
  for (let i = 0; i < 24 && legendContrast(face, ink) < READABLE + 0.05; i++) face = over(face, ink === "light" ? -0.02 : 0.02);
  return { face: face.map(Math.round) as Rgb, ink };
}

/** Colour name (message key) for a lit key; `null` when the key is off. */
export function colorNameKey(rgb: Rgb | null): MessageKey | null {
  if (!rgb || keyTone(rgb) === "off") return null;
  const [r, g, b] = rgb.map((v) => v / 255) as Rgb;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
  if (s < 0.18 || d < 0.08) return l > 0.78 ? "color.white" : "color.gray";
  let h: number;
  if (max === r) h = ((g - b) / d) % 6;
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  h = (h * 60 + 360) % 360;
  if (h < 15 || h >= 340) return "color.red";
  if (h < 40) return "color.orange";
  if (h < 66) return "color.yellow";
  if (h < 95) return "color.lime";
  if (h < 160) return "color.green";
  if (h < 190) return "color.cyan";
  if (h < 215) return "color.sky";
  if (h < 250) return "color.blue";
  if (h < 285) return "color.violet";
  if (h < 320) return "color.magenta";
  return "color.pink";
}
