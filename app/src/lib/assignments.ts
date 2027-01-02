// The keys that aren't at their default, for the Key mapping page's list
// "Your assignments": both layers, in the order of the keys.
//
// No imports but types: tools/assignments.test.mjs runs this file in Node.

import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeymapLayer } from "../bindings/KeymapLayer";

type Layers = Record<KeymapLayer, Record<number, KeyActionInfo>>;
type Leds = Record<KeymapLayer, readonly number[]>;

export interface Assignment {
  layer: KeymapLayer;
  led: number;
  /** What the key does, or did when it is `gone`. */
  action: KeyActionInfo;
  /** Taken off the key, not saved yet. */
  gone: boolean;
  /** The keyboard has something else for the key. */
  unsaved: boolean;
}

/**
 * Every key of `leds` with an assignment that can be taken off it. Not those
 * of another program or the keyboard's own (`fixed`), nor those whose default
 * never comes back (`pinned`): there is nothing to remove there.
 */
export function assignmentsOf(
  leds: readonly number[],
  { draft, saved, fixed, pinned }: { draft: Layers; saved: Layers | null; fixed: Leds; pinned: Leds },
  same: (a: KeyActionInfo | undefined, b: KeyActionInfo | undefined) => boolean,
): Assignment[] {
  return (["base", "fn"] as const).flatMap((layer) =>
    leds.flatMap((led): Assignment[] => {
      if (fixed[layer].includes(led) || pinned[layer].includes(led)) return [];
      const now = draft[layer][led];
      const was = saved?.[layer][led];
      if (now) return [{ layer, led, action: now, gone: false, unsaved: !same(now, was) }];
      return was ? [{ layer, led, action: was, gone: true, unsaved: true }] : [];
    }),
  );
}

export type AssignmentKind = "key" | "shortcut" | "media" | "mouse" | "macro" | "action" | "off";

/** What sort of thing `a` is. `action`: this computer knows it as a quick
 *  action, whatever code the key sends for it. */
export function kindOfAssignment(a: KeyActionInfo, action: boolean): AssignmentKind {
  if (action) return "action";
  switch (a.kind) {
    case "key": {
      // A modifier on its own is a key; two of them, or one held with a key,
      // are a shortcut.
      const held = a.modifiers.toString(2).replace(/0/g, "").length;
      return held + (a.code ? 1 : 0) > 1 ? "shortcut" : "key";
    }
    case "wheel":
      return "mouse";
    case "media":
    case "mouse":
    case "macro":
      return a.kind;
    default:
      return "off";
  }
}
