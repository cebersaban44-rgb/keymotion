// "On the keyboard now": what the view says about the features' lights,
// from what the device part reports (src-tauri/src/on_keys.rs). Pure:
// `tools/on-keys.test.mjs` runs it under Node.

import type { LightLayer } from "../bindings/LightLayer";
import type { LightNow } from "../bindings/LightNow";
import type { OnKeys } from "../bindings/OnKeys";
import type { RecentLight } from "../bindings/RecentLight";

/** The order they come in, the top one first (on_keys.rs `DEFAULT_ORDER`). */
export const DEFAULT_ORDER: readonly LightLayer[] = ["nudges", "reminders", "alerts", "agent", "timer", "game", "music", "gauges", "profile"];

/** Lights that cover the whole keyboard for as long as they are on: nothing
 *  below one shows (on_keys.rs `whole`). */
const WHOLE: ReadonlySet<LightLayer> = new Set(["timer", "game", "music", "gauges", "profile"]);
export const isWhole = (l: LightLayer) => WHOLE.has(l);

/** Short signals that say something: under a light that covers the whole
 *  keyboard they are missed. */
export const SIGNALS: readonly LightLayer[] = ["nudges", "reminders", "alerts", "agent"];

/** Who is on the keys. */
export interface Showing {
  /** The light that fills the keyboard; null: the one saved on it. */
  main: LightLayer | null;
  /** Shown over it, on some keys only. */
  over: LightLayer[];
  /** On, but not seen now, the top one first. */
  waiting: LightLayer[];
  /** What keeps every feature's light away: the Lighting page's preview, or
   *  a game the keyboard is left alone for. */
  stop: "preview" | "game" | null;
}

export function showing(s: Pick<OnKeys, "lights" | "preview">): Showing {
  const shown = s.lights.filter((l) => !l.hidden);
  const at = shown.findIndex((l) => l.full);
  const main = shown[at]?.light ?? null;
  const over = (at < 0 ? shown : shown.slice(0, at)).map((l) => l.light);
  const waiting = s.lights.map((l) => l.light).filter((l) => l !== main && !over.includes(l));
  const game = !main && s.lights.some((l: LightNow) => l.hidden?.by === "game");
  return { main, over, waiting, stop: s.preview ? "preview" : game ? "game" : null };
}

/** `light` moved to place `to` (0 is the top); the others keep their order. */
export function moved(order: readonly LightLayer[], light: LightLayer, to: number): LightLayer[] {
  const rest = order.filter((l) => l !== light);
  const at = Math.max(0, Math.min(rest.length, to));
  return [...rest.slice(0, at), light, ...rest.slice(at)];
}

/** `light` moved just above `over`. */
export function movedAbove(order: readonly LightLayer[], light: LightLayer, over: LightLayer): LightLayer[] {
  const rest = order.filter((l) => l !== light);
  return moved(order, light, rest.indexOf(over));
}

type On = (l: LightLayer) => boolean;

/** Of the lights that keep `light` from showing while they are on, only
 *  those worth naming: the gauges alone when they are above it (they never
 *  go off by themselves), else those the user put above it. */
export function hiddenDuring(order: readonly LightLayer[], light: LightLayer, on: On): LightLayer[] {
  const above = order.slice(0, order.indexOf(light)).filter((l) => isWhole(l) && on(l));
  if (above.includes("gauges")) return ["gauges"];
  return above.filter((l) => DEFAULT_ORDER.indexOf(l) > DEFAULT_ORDER.indexOf(light));
}

/** What a move changes: while `by` are on, `hidden` can't be seen any more,
 *  or `seen` can be seen again. */
export interface Change {
  by: LightLayer[];
  hidden: LightLayer[];
  seen: LightLayer[];
}

/** What moving `light` from its place in `before` to the one in `after`
 *  changes for the features that are on; null when nothing does. */
export function change(before: readonly LightLayer[], after: readonly LightLayer[], light: LightLayer, on: On): Change | null {
  const from = before.indexOf(light);
  const to = after.indexOf(light);
  if (from === to || !on(light)) return null;
  const passed = (to < from ? after.slice(to + 1, from + 1) : after.slice(from, to)).filter(on);
  const whole = passed.filter(isWhole);
  if (to < from) {
    if (isWhole(light)) return passed.length ? { by: [light], hidden: passed, seen: [] } : null;
    return whole.length ? { by: whole, hidden: [], seen: [light] } : null;
  }
  // Below the gauges it isn't seen at all: the others needn't be named.
  if (whole.length) return { by: whole.includes("gauges") ? ["gauges"] : whole, hidden: [light], seen: [] };
  return isWhole(light) && passed.length ? { by: [light], hidden: [], seen: passed } : null;
}

/** A signal is "just now" for this long. */
export const FRESH_MS = 5 * 60_000;

/** The signals worth a word: not the volume, which the user's own hand
 *  changed. */
export const signalsOf = (recent: readonly RecentLight[]): RecentLight[] => recent.filter((r) => r.light !== "alerts" && SIGNALS.includes(r.light));

/** Those that ended a moment ago and came after the view was last closed. */
export const fresh = (recent: readonly RecentLight[], now: number, seenMs: number): RecentLight[] =>
  signalsOf(recent).filter((r) => r.untilMs !== null && now - r.untilMs < FRESH_MS && r.untilMs > seenMs);

/** What the light that is on now is about. */
export const aboutNow = (recent: readonly RecentLight[], light: LightLayer): string | null =>
  recent.find((r) => r.light === light && r.untilMs === null)?.about ?? null;

/** How long a light showed, in whole seconds (at least 1); null while it
 *  still shows. */
export const seconds = (r: Pick<RecentLight, "fromMs" | "untilMs">): number | null =>
  r.untilMs === null ? null : Math.max(1, Math.round((r.untilMs - r.fromMs) / 1000));

/** An agent's light, `claude-code:done`: the agent and the kind of signal. */
export function agentAbout(about: string | null): { agent: string; kind: string } | null {
  if (!about) return null;
  const i = about.lastIndexOf(":");
  return i < 0 ? null : { agent: about.slice(0, i), kind: about.slice(i + 1) };
}
