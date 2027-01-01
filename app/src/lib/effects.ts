// What a keyboard's effects are called and what they take: the app's list,
// or the keyboard's own (`KeyboardInfo.ownEffects`).

import type { EffectInfo } from "../bindings/EffectInfo";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { MessageKey, Translate } from "./i18n";

/** Effects that have a number on their keyboard and no name go by these in
 *  the app's records (spark/pages.rs `EFFECTS_FROM`). */
const NUMBERED_FROM = 64;
const NUMBERED_TO = 127;

/** Which one of its keyboard's numbered effects `mode` is, from 1; `null`
 *  for an effect with a name. */
export function effectNumber(mode: number): number | null {
  return mode >= NUMBERED_FROM && mode <= NUMBERED_TO ? mode - NUMBERED_FROM + 1 : null;
}

export function effectName(mode: number, t: Translate): string {
  const n = effectNumber(mode);
  return n === null ? t(`fx.${mode}` as MessageKey) : t("fx.numbered", { n });
}

/** The effects `kb` has, out of `every` the app knows or its own. */
export function effectsOf(kb: Pick<KeyboardInfo, "effects" | "ownEffects">, every: readonly EffectInfo[]): EffectInfo[] {
  if (!kb.ownEffects) return every.filter((e) => kb.effects.includes(e.id));
  return kb.ownEffects.map((e) => ({
    id: e.mode,
    name: e.name ?? "",
    brightness: e.mode !== 0,
    speed: e.speed,
    color: e.colors !== "none",
    rainbow: e.colors !== "none",
    directions: e.direction ? 2 : 0,
    motion: null,
    factoryDefault: false,
  }));
}

/** One square of a keyboard's own row of colours. */
export interface Swatch {
  /** What choosing it asks for. */
  ask: Pick<EffectRequest, "color" | "rainbow" | "swatch">;
  /** One colour, or the two it fades between; `null`: many at once. */
  shows: readonly string[] | null;
}

/** What `mode` can be given (`OwnColors` "row" and "fades"), in the keyboard's
 *  order; `null` where it takes no colour. */
export function swatchesOf(kb: Pick<KeyboardInfo, "ownEffects" | "ownColors">, mode: number): Swatch[] | null {
  const kind = kb.ownEffects?.find((e) => e.mode === mode)?.colors;
  const row = kb.ownColors;
  if (!row || (kind !== "row" && kind !== "fades")) return null;
  const shows = kind === "fades" ? row.fades : [...row.colors.map((c) => [c]), null];
  return shows.map((s, i) => {
    const color = row.colors[i];
    const ask = color ? { color, rainbow: false } : { color: "#ffffff", rainbow: true };
    // Where the colors can be changed, two can be the same.
    return { shows: s, ask: row.change ? { ...ask, swatch: color ? i + 1 : undefined } : ask };
  });
}

/** Which of them `effect` has; -1: a colour that isn't there. */
export function swatchAt(row: readonly Swatch[], effect: Swatch["ask"]): number {
  const color = effect.color.toLowerCase();
  const named = effect.rainbow || !effect.swatch ? -1 : row.findIndex((s) => s.ask.swatch === effect.swatch);
  return named >= 0 ? named : row.findIndex((s) => s.ask.rainbow === effect.rainbow && (effect.rainbow || s.ask.color === color));
}

/** The row with the colour `effect` gives one of them. */
export function withChange(row: readonly Swatch[], effect: Swatch["ask"]): Swatch[] {
  const at = swatchAt(row, effect);
  return row.map((s, i) => (i === at && s.ask.swatch ? { ...s, shows: [effect.color] } : s));
}

/** Changing to `mode`: a colour it can't have becomes its last one, many at
 *  once. */
export function choosing(kb: Pick<KeyboardInfo, "ownEffects" | "ownColors">, mode: number, effect: EffectRequest): Partial<EffectRequest> {
  const row = swatchesOf(kb, mode);
  return { mode, ...(row && swatchAt(row, effect) < 0 ? row.at(-1)!.ask : {}) };
}

const sameColor = (a: Swatch["ask"], b: Swatch["ask"]) =>
  a.rainbow === b.rainbow && a.color.toLowerCase() === b.color.toLowerCase() && (a.rainbow || a.swatch === b.swatch);

/** Nothing to save between them; two squares of one colour are two. */
export const sameEffect = (a: EffectRequest, b: EffectRequest) =>
  a.mode === b.mode && sameColor(a, b) && a.brightness === b.brightness && a.speed === b.speed && a.direction === b.direction;

/** The saved light in the colour its square has on `kb` by now, which another
 *  program can change, and with it an edit that left the colour alone; `null`:
 *  it is the same. */
export function followed(
  { ownColors: row, effectNow: now }: Pick<KeyboardInfo, "ownColors" | "effectNow">,
  { appliedEffect: saved, effect }: { appliedEffect: EffectRequest | null; effect: EffectRequest },
): { appliedEffect: EffectRequest; effect: EffectRequest } | null {
  if (!row?.change || !saved || saved.rainbow) return null;
  const had = saved.color.toLowerCase();
  // Saved without its square, and no square has that colour: the chosen one.
  const swatch = saved.swatch ?? (row.colors.includes(had) || now?.rainbow ? undefined : now?.swatch);
  const color = swatch && row.colors[swatch - 1];
  if (!color || color === had) return null;
  return {
    appliedEffect: { ...saved, color, swatch },
    effect: sameColor(effect, saved) ? { ...effect, color, swatch } : effect,
  };
}

/** A keyboard's own effect that stands still: neither a speed nor a way to
 *  run, and a colour of its own. */
export const standsStill = (kb: Pick<KeyboardInfo, "ownEffects">, mode: number) =>
  !!kb.ownEffects?.some((e) => e.mode === mode && mode !== 0 && !e.speed && !e.direction);

/** The same light on `kb`, which has effects of its own: what the effect
 *  doesn't use doesn't count, nor the colour behind many at once. */
export function sameOwnLight(kb: Pick<KeyboardInfo, "ownEffects">, a: EffectRequest, b: EffectRequest): boolean {
  const e = kb.ownEffects?.find((x) => x.mode === a.mode);
  if (!e || a.mode !== b.mode || a.brightness !== b.brightness) return false;
  const color = (x: EffectRequest) => (x.rainbow ? "many" : x.color.toLowerCase());
  return (!e.speed || a.speed === b.speed) && (!e.direction || a.direction === b.direction) && (e.colors === "none" || color(a) === color(b));
}
