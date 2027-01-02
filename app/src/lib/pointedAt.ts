// The quick actions keys start, as they were at a time: "Undo" after a save
// brings keys back only while their actions are still on this computer.
//
// No imports but types: tools/pointed-at.test.mjs runs this file in Node.

import type { ActionInfo } from "../bindings/ActionInfo";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { NewAction } from "./keyActions";

/** By the slot of the action. */
export type PointedAt = Record<number, NewAction>;

/** The actions `keys` start now. `slotOf`: the action's slot a key sends. */
export function pointedAt(
  keys: readonly KeyActionInfo[],
  slotOf: (a: KeyActionInfo) => number | null,
  actions: readonly ActionInfo[] | undefined,
): PointedAt {
  const out: PointedAt = {};
  for (const a of keys) {
    const slot = slotOf(a);
    const own = actions?.find((x) => x.slot === slot);
    if (own) out[own.slot] = { name: own.name, job: own.job, shortcut: own.shortcut };
  }
  return out;
}

/** Every action in `was` is still there, whatever it does by now
 *  (`changedSince`). */
export const stillThere = (was: PointedAt, actions: readonly ActionInfo[] | undefined): boolean =>
  Object.keys(was).every((slot) => actions?.some((x) => x.slot === Number(slot)));

/** The actions of `was` that do something else now, as they were. */
export function changedSince(was: PointedAt, actions: readonly ActionInfo[] | undefined): Record<number, NewAction> {
  return Object.fromEntries(
    Object.entries(was).filter(([slot, a]) => {
      const now = actions?.find((x) => x.slot === Number(slot));
      return !!now && (now.name !== a.name || JSON.stringify(now.job) !== JSON.stringify(a.job));
    }),
  );
}
