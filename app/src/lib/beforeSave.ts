// "Undo" after a save of keys and macros: what the keyboard had before it.
// One step, for this session, and for both together: a key whose macro was
// deleted in the same save comes back with its macro (lib/keysAndMacros.ts).

import { create } from "zustand";
import type { Slots } from "./macros";
import type { Layers } from "./keymap";
import type { PointedAt } from "./pointedAt";

export interface KeyboardBefore {
  layers: Layers;
  macros: Slots;
  /** The quick actions its keys started. */
  points: PointedAt;
}

interface BeforeStore {
  /** `null`: no save in this session, or the keyboard has had other keys or
   *  macros since. */
  before: KeyboardBefore | null;
  /** What is pending is that state, as it was. */
  back: boolean;
}

export const useBeforeSave = create<BeforeStore>(() => ({ before: null, back: false }));

/** Something else wrote the keyboard, or another one is there. */
export const forgetBefore = () => useBeforeSave.setState({ before: null, back: false });

/** An edit by the user: what is pending is no longer just that state. */
export const notBack = () => {
  if (useBeforeSave.getState().back) useBeforeSave.setState({ back: false });
};
