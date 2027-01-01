// What the small pictures of the built-in effects show: 8×3 mini keys, each
// effect with its own motion (an approximation, not a render of the
// firmware). Single-colour effects use the chosen colour, so "Sabit" is one
// solid colour; Renk cümbüşü and Spektrum change colour themselves. They are
// painted by effectPreview.ts.

export const COLS = 8;
export const ROWS = 3;

export type Kind = "none" | "pulse" | "flash" | "twinkle" | "dip" | "beat" | "hue" | "shuttle";

/** One key of a preview. */
export interface PreviewKey {
  /** It moves; otherwise it stays at `still`. */
  on: boolean;
  /** Where in the cycle it starts, 0–1. */
  lag: number;
  /** It starts a second time in the same cycle, here. */
  also?: number;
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
export const easeInOut = (x: number) => eased(x, 0.42, 0.58);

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

/** Steps of a cycle. */
export const POINTS = 256;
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

interface Cell {
  /** Animated; otherwise it stays at `still`. */
  on: boolean;
  /** Seconds after the start of a cycle when this key lights. */
  d: number;
  /** Level in a still frame (reduced motion) and for keys that do not move. */
  still?: number;
  /** Starting hue for colour-cycling effects. */
  h0?: number;
  /** It lights a second time in each cycle: seconds after its start. */
  also?: number;
}

interface Spec {
  kind: Kind;
  /** Seconds per cycle. */
  period: number;
  /** Level between flashes. */
  lo?: number;
  cell: (c: number, r: number, i: number) => Cell;
  /** Every key has a colour of its own, whatever was chosen. */
  many?: boolean;
}

/** Stable pseudo-random 0–1 per key, so the picture does not change on re-render. */
const rnd = (i: number, k = 1) => {
  const x = Math.sin(i * 12.9898 + k * 78.233) * 43758.5453;
  return x - Math.floor(x);
};
const dist = (c: number, r: number, cx: number, cy: number) => Math.hypot(c - cx, (r - cy) * 1.3);
const CX = 3.5;
const CY = 1;

const all = (d: (c: number, r: number, i: number) => number) => (c: number, r: number, i: number) => ({ on: true, d: d(c, r, i) });
const some = (lit: [number, number, number][], rest: number) => (c: number, r: number) => {
  const hit = lit.find(([x, y]) => x === c && y === r);
  return hit ? { on: true, d: hit[2] } : { on: false, d: 0, still: rest };
};

const FF13: Record<number, Spec> = {
  0: { kind: "none", period: 1, cell: () => ({ on: false, d: 0, still: 0 }) },
  1: { kind: "none", period: 1, cell: () => ({ on: false, d: 0, still: 1 }) },
  // A pressed key lights up and fades.
  2: { kind: "flash", period: 3, lo: 0, cell: some([[1, 1, 0], [5, 0, 1], [6, 2, 2]], 0) },
  // Everything lit; a pressed key goes dark for a moment.
  3: { kind: "dip", period: 3, cell: some([[1, 1, 0], [5, 0, 1], [6, 2, 2]], 1) },
  4: { kind: "twinkle", period: 2.2, lo: 0.12, cell: all((_c, _r, i) => rnd(i) * 2.2) },
  5: { kind: "pulse", period: 3.2, lo: 0, cell: all((_c, _r, i) => rnd(i, 2) * 3.2) },
  6: { kind: "hue", period: 5, cell: (_c, _r, i) => ({ on: true, d: rnd(i, 3) * 5, h0: rnd(i, 3) * 360 }) },
  7: { kind: "pulse", period: 3, lo: 0.06, cell: all(() => 0) },
  8: { kind: "hue", period: 6, cell: all(() => 0) },
  9: { kind: "pulse", period: 2, lo: 0.08, cell: all((c, r) => dist(c, r, CX, CY) * 0.22) },
  10: { kind: "pulse", period: 1.8, lo: 0.1, cell: all((_c, r) => r * 0.35) },
  11: { kind: "pulse", period: 2.2, lo: 0.12, cell: all((c) => c * 0.16) },
  12: {
    kind: "pulse",
    period: 2.4,
    lo: 0.08,
    cell: all((c, r) => ((Math.atan2(r - CY, c - CX) + Math.PI) / (2 * Math.PI)) * 2.4),
  },
  // A burst around one key.
  13: { kind: "flash", period: 2.6, lo: 0, cell: all((c, r) => dist(c, r, 2, 1) * 0.07) },
  // Light shoots up from a key, then along the top row.
  14: {
    kind: "flash",
    period: 2.4,
    lo: 0,
    cell: (c, r) =>
      c === 4 ? { on: true, d: (2 - r) * 0.12 } : r === 0 ? { on: true, d: 0.24 + Math.abs(c - 4) * 0.1 } : { on: false, d: 0, still: 0 },
  },
  // Rings travelling out from a key.
  15: { kind: "flash", period: 1.5, lo: 0.04, cell: all((c, r) => dist(c, r, 5, 1) * 0.25) },
  // A light running along a snake path.
  16: { kind: "flash", period: 2.4, lo: 0.1, cell: all((c, r) => (r % 2 ? r * COLS + COLS - 1 - c : r * COLS + c) * 0.1) },
  17: { kind: "beat", period: 1.6, cell: all(() => 0) },
  18: { kind: "pulse", period: 2, lo: 0.08, cell: all((c, r) => (c + r) * 0.15) },
  19: { kind: "shuttle", period: 1.6, cell: () => ({ on: false, d: 0, still: 1 }) },
};

/** A pressed key in the middle row, for the effects that start from one. */
const PRESSED = 3;
/** A line on its way through a wave, from right to left: seconds after the
 *  start of a cycle when it is in column `c` at the height of row `r`. It
 *  passes the middle twice. */
const SINE = 2.4;
const sine = (c: number, r: number): Cell => {
  const from = ((COLS - c) / COLS) * SINE;
  return r === 1 ? { on: true, d: from, also: from + SINE / 2 } : { on: true, d: from + (r ? SINE / 4 : (SINE * 3) / 4) };
};
const SINE_LINE: Spec = { kind: "twinkle", period: SINE, lo: 0.08, cell: sine };
/** Two arms, opposite each other, turning round the middle. */
const TWO_ARMS: Spec = { kind: "pulse", period: 2.4, lo: 0, cell: all((c, r) => (((Math.atan2((r - CY) * 1.3, c - CX) + Math.PI) / Math.PI) % 1) * 2.4) };
/** Narrow bands, one behind the other, to the right. */
const BANDS: Spec = { kind: "pulse", period: 1.8, lo: 0, cell: all((c) => c * 0.6) };
/** Out of the pressed key along its row, both ways. */
const LASER: Spec = { kind: "flash", period: 2.4, lo: 0, cell: (c, r) => (r === 1 ? { on: true, d: Math.abs(c - PRESSED) * 0.1 } : { on: false, d: 0, still: 0 }) };
/** The pressed key's column, moving away to both sides. */
const COLUMNS: Spec = { kind: "flash", period: 2.6, lo: 0, cell: all((c) => Math.abs(c - PRESSED) * 0.18) };
/** A light that winds through the rows from the right. */
const SNAKE: Spec = { kind: "flash", period: 2.4, lo: 0.04, cell: all((c, r) => (r * COLS + (r % 2 ? c : COLS - 1 - c)) * 0.1) };

/** Everything lights up from the middle, `at` seconds into the cycle. */
const burst = (c: number, r: number, at: number) => at + dist(c, r, CX, CY) * 0.12;
/** The top and the bottom row at their own time, then the burst; the middle
 *  row has the burst alone. */
const thenBurst = (top: (c: number) => number, bottom: (c: number) => number, at: number) => (c: number, r: number): Cell =>
  r === 1 ? { on: true, d: burst(c, r, at) } : { on: true, d: (r ? bottom : top)(c), also: burst(c, r, at) };
/** Round the edge from the top right, then inwards: the how manieth key. */
const spiral = (c: number, r: number) => {
  if (r === 0) return COLS - 1 - c;
  if (r === 2) return COLS + 1 + c;
  return c === 0 ? COLS : c === COLS - 1 ? 2 * COLS + 1 : 3 * COLS - c;
};

/** The effects of Shinetek's keyboards. Those of the older AK820 move as in
 *  the preview of their maker's own program; the boards with colours as
 *  owners wrote, or as an effect of the same name does there or elsewhere
 *  (keymotion-notes surum-1-4-3/37). One of which only the name is known has
 *  no picture, and the Lighting page shows its name: to give it one,
 *  describe it here. */
const SHINETEK: Record<number, Spec> = {
  // The boards with colours: 200 and the maker's number.
  201: BANDS,
  202: { ...FF13[4]!, many: true },
  203: FF13[10]!,
  204: LASER,
  205: FF13[8]!,
  206: FF13[9]!,
  207: FF13[1]!,
  208: FF13[7]!,
  // Two lights, one from each side, pass through each other.
  209: { kind: "flash", period: 2.4, lo: 0.06, cell: (c) => ({ on: true, d: c * 0.2, also: (COLS - 1 - c) * 0.2 }) },
  // One key at a time, without anybody pressing it.
  211: FF13[2]!,
  212: COLUMNS,
  213: SNAKE,
  // The upper half of the keys sweeps to the right, the lower to the left.
  215: {
    kind: "flash",
    period: 2.2,
    lo: 0.06,
    cell: (c, r) => {
      const [right, left] = [c * 0.16, (COLS - 1 - c) * 0.16];
      return r === 1 ? { on: true, d: right, also: left } : { on: true, d: r ? left : right };
    },
  },
  // Short lines along the rows, each at its own time.
  216: { kind: "twinkle", period: 1.8, lo: 0.06, cell: all((c, r) => c * 0.12 + [0, 1.1, 0.5][r]!) },
  217: TWO_ARMS,
  218: SINE_LINE,
  // One row after the other, always from the left.
  219: { kind: "flash", period: 2.8, lo: 0.06, cell: all((c, r) => (r * COLS + c) * 0.1) },
  // The older AK820, with lights of one colour: 220 and the maker's number.
  221: FF13[1]!,
  223: FF13[7]!,
  224: TWO_ARMS,
  225: FF13[11]!,
  // From the middle to both sides, slowly and then in narrow bands.
  226: { kind: "pulse", period: 2.4, lo: 0, cell: all((c) => Math.abs(c - CX) * 0.32) },
  227: BANDS,
  228: { kind: "pulse", period: 1.8, lo: 0, cell: all((c) => Math.abs(c - CX) * 0.47) },
  229: COLUMNS,
  230: LASER,
  231: FF13[2]!,
  // Lit, and a dark band runs out from the pressed key.
  232: { kind: "dip", period: 2.6, cell: all((c) => Math.abs(c - PRESSED) * 0.18) },
  233: { kind: "flash", period: 3.4, lo: 0, cell: thenBurst((c) => c * 0.12, (c) => 0.96 + (COLS - 1 - c) * 0.12, 2.1) },
  234: { kind: "flash", period: 4, lo: 0, cell: (c, r) => ({ on: true, d: spiral(c, r) * 0.1, also: burst(c, r, 2.7) }) },
  235: { kind: "flash", period: 3.2, lo: 0, cell: thenBurst((c) => c * 0.14, (c) => (COLS - 1 - c) * 0.14, 1.8) },
  236: SNAKE,
  237: FF13[4]!,
  // Row by row, one to the right and the next to the left.
  238: { kind: "flash", period: 2.2, lo: 0.06, cell: all((c, r) => (r % 2 ? COLS - 1 - c : c) * 0.16) },
  239: FF13[18]!,
  240: SINE_LINE,
};

const SPECS: Record<number, Spec> = { ...FF13, ...SHINETEK };

/** There is a picture of effect `id`. */
export const hasPicture = (id: number) => id in SPECS;

/** The preview of effect `id`: what each key does, in the colours chosen.
 *  One nobody has described has its keys unlit. */
export function previewOf(id: number, color: string, rainbow: boolean): Preview {
  const spec = SPECS[id] ?? SPECS[0]!;
  const lo = spec.lo ?? 0.1;
  const table = levels(spec.kind, lo);
  const keys = Array.from({ length: COLS * ROWS }, (_, i) => {
    const c = i % COLS;
    const cell = spec.cell(c, Math.floor(i / COLS), i);
    const part = (v: number) => ((v % 1) + 1) % 1;
    // A still picture: everything about a third into the cycle.
    const at = (d: number) => table![Math.floor(part(0.3 - d / spec.period) * table!.length)]!;
    const then = table && spec.kind !== "beat" ? Math.max(at(cell.d), cell.also === undefined ? 0 : at(cell.also)) : 1;
    return {
      on: cell.on,
      lag: part(cell.d / spec.period),
      also: cell.also === undefined ? undefined : part(cell.also / spec.period),
      still: cell.still ?? (cell.on ? (spec.kind === "beat" ? 0.7 : then) : 1),
      hue: cell.h0 ?? 0,
      color: spec.many ? `oklch(0.74 0.17 ${Math.floor(rnd(i, 4) * 360)})` : rainbow ? `oklch(0.74 0.17 ${c * 45})` : color,
    };
  });
  return { kind: spec.kind, period: spec.period, lo, keys };
}
