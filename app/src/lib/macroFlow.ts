// Which part of the Macros page is open. Kept outside the page, so that Key
// mapping can open one macro in it; leaving the page closes it again.

import { create } from "zustand";

export type MacroView =
  | { at: "list" }
  /** A new macro: step 1, the recording. */
  | { at: "record" }
  /** The key for `slot`: step 2 of a new one, or one more key. */
  | { at: "key"; slot: number; more: boolean }
  | { at: "edit"; slot: number };

interface MacroFlow {
  view: MacroView;
  open: (view: MacroView) => void;
  /** Key mapping opens on "Type my saved text": the easier way to a text. */
  text: boolean;
}

export const useMacroFlow = create<MacroFlow>((set) => ({
  view: { at: "list" },
  open: (view) => set({ view }),
  text: false,
}));
