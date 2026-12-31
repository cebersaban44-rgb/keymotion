import { useEffect, useMemo, useState } from "react";
import type { EffectInfo } from "../bindings/EffectInfo";
import type { KeyboardProtocol } from "../bindings/KeyboardProtocol";
import type { MirrorHint } from "../bindings/MirrorHint";
import catalog from "../bindings/lighting-catalog.json";
import { onMirror, setMirror } from "./ipc";
import { rgbToHex, toLedColors, useLighting, type ColorMap, type LightingState } from "./lighting";
import { useApp } from "./store";

/** Who shows the keyboard's colours now: the pages, and the menu's small
 *  keyboard (`glance`, for which nothing more is asked of the keyboard). The
 *  reading stops with the last of them. */
const watching = { page: 0, glance: 0 };
let lastHint: MirrorHint | null = null;

function tell(): Promise<void> {
  return watching.page + watching.glance === 0 ? setMirror(false) : setMirror(true, lastHint, watching.page === 0);
}

/**
 * Colours currently shown on the keyboard, read back about four times a
 * second while `enabled` and the window is on screen (not while the app
 * runs in the tray). `null` until the first reading. The "04 xx" family's
 * read-back (`04 F5`) needs a hint to tell its red apart ([`mirrorHint`]);
 * a family that reads its colours back exactly (`protocol`) gets none.
 */
export function useMirror(wanted: boolean, protocol: KeyboardProtocol = "sonix-ff13", glance = false): ColorMap | null {
  const shown = useApp((s) => s.windowShown);
  const enabled = wanted && shown;
  const [colors, setColors] = useState<ColorMap | null>(null);
  const appliedEffect = useLighting((s) => s.appliedEffect);
  const savedPerKey = useLighting((s) => s.savedPerKey);
  const ff13 = protocol === "sonix-ff13";
  const hint = useMemo(
    () => (ff13 ? mirrorHint({ appliedEffect, savedPerKey }) : null),
    [ff13, appliedEffect, savedPerKey],
  );

  useEffect(() => {
    if (!enabled) {
      setColors(null);
      return;
    }
    let off: (() => void) | undefined;
    let alive = true;
    const who = glance ? "glance" : "page";
    watching[who] += 1;
    onMirror((list) => {
      if (!alive) return;
      const map: ColorMap = {};
      for (const c of list) map[c.led] = rgbToHex(c.r, c.g, c.b);
      setColors(map);
    }).then((u) => (off = u));
    return () => {
      alive = false;
      off?.();
      watching[who] -= 1;
      tell().catch(console.error);
    };
  }, [enabled, glance]);

  // Starts the mirror and updates the hint whenever something new is saved.
  useEffect(() => {
    if (!enabled) return;
    lastHint = hint;
    tell().catch(console.error);
  }, [enabled, hint, glance]);

  return colors;
}

/**
 * What the app last saved to the keyboard. The read-back reports red as
 * `2·r mod 256`; knowing the expected colour lets the backend pick the
 * right one of the two values each byte can stand for.
 */
export function mirrorHint(s: Pick<LightingState, "appliedEffect" | "savedPerKey">): MirrorHint | null {
  if (s.appliedEffect) {
    const e = s.appliedEffect;
    const fx = (catalog as EffectInfo[]).find((f) => f.id === e.mode);
    const single = !!fx?.color && !(fx.rainbow && e.rainbow);
    return { brightness: e.brightness, color: single ? e.color : null, keys: null };
  }
  if (s.savedPerKey) {
    return { brightness: s.savedPerKey.brightness, color: null, keys: toLedColors(s.savedPerKey.colors) };
  }
  return null;
}
