// What a keyboard's effects are called and what they take: the app's list,
// or the keyboard's own (`KeyboardInfo.ownEffects`).

import type { EffectInfo } from "../bindings/EffectInfo";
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
    color: e.colors === "any",
    rainbow: e.colors === "any",
    directions: e.direction ? 2 : 0,
    motion: null,
    factoryDefault: false,
  }));
}
