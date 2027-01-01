// Small moving picture of a built-in effect for the effect list: 8×3 mini
// keys, each effect with its own motion (an approximation, not a render of
// the firmware). Single-colour effects use the chosen colour, so "Sabit"
// is one solid colour; Renk cümbüşü and Spektrum change colour themselves.

import { useLayoutEffect, useMemo, useRef } from "react";
import { COLS, levels, ROWS, showPreview, type Kind, type Preview } from "../lib/effectPreview";
import { effectNumber } from "../lib/effects";

interface Cell {
  /** Animated; otherwise it stays at `still`. */
  on: boolean;
  /** Seconds after the start of a cycle when this key lights. */
  d: number;
  /** Level in a still frame (reduced motion) and for keys that do not move. */
  still?: number;
  /** Starting hue for colour-cycling effects. */
  h0?: number;
}

interface Spec {
  kind: Kind;
  /** Seconds per cycle. */
  period: number;
  /** Level between flashes. */
  lo?: number;
  cell: (c: number, r: number, i: number) => Cell;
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

const SPECS: Record<number, Spec> = {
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

/** The preview of effect `id`: what each key does, in the colours chosen.
 *  One nobody has described has its keys unlit. */
function previewOf(id: number, color: string, rainbow: boolean): Preview {
  const spec = SPECS[id] ?? SPECS[0]!;
  const lo = spec.lo ?? 0.1;
  const table = levels(spec.kind, lo);
  const keys = Array.from({ length: COLS * ROWS }, (_, i) => {
    const c = i % COLS;
    const cell = spec.cell(c, Math.floor(i / COLS), i);
    const part = (v: number) => ((v % 1) + 1) % 1;
    // A still picture: everything about a third into the cycle.
    const then = table && spec.kind !== "beat" ? table[Math.floor(part(0.3 - cell.d / spec.period) * table.length)]! : 1;
    return {
      on: cell.on,
      lag: part(cell.d / spec.period),
      still: cell.still ?? (cell.on ? (spec.kind === "beat" ? 0.7 : then) : 1),
      hue: cell.h0 ?? 0,
      color: rainbow ? `oklch(0.74 0.17 ${c * 45})` : color,
    };
  });
  return { kind: spec.kind, period: spec.period, lo, keys };
}

export function EffectThumb({ id, color, rainbow }: { id: number; color: string; rainbow: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const preview = useMemo(() => previewOf(id, color, rainbow), [id, color, rainbow]);
  useLayoutEffect(() => showPreview(ref.current!, preview), [preview]);
  return (
    <div className="fxp" aria-hidden data-effect-unseen={SPECS[id] ? undefined : ""}>
      <canvas ref={ref} />
      {!SPECS[id] && (
        <span className="num absolute inset-0 m-auto flex h-6 min-w-6 w-fit items-center justify-center rounded-full bg-bg-raise px-1.5 text-[13px] text-ink-2">
          {effectNumber(id) ?? "?"}
        </span>
      )}
    </div>
  );
}
