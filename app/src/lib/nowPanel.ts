// The "On the keyboard now" view: whether it is open, on which of its two
// steps, and the user's choice about the small keyboard in the menu.

import { create } from "zustand";
import type { LightLayer } from "../bindings/LightLayer";

const MINI = "ks.nowkeys.mini.v1";

interface NowPanel {
  open: boolean;
  view: "answer" | "order";
  /** The row of the order that is unfolded. */
  row: LightLayer | null;
  /** When it was last closed: what lit up before is no longer "just now". */
  seenMs: number;
  /** The small live keyboard in the menu (off until the user turns it on). */
  mini: boolean;
  show: () => void;
  /** The order, with `row` unfolded. */
  showOrder: (row?: LightLayer | null) => void;
  setRow: (row: LightLayer | null) => void;
  close: () => void;
  setMini: (on: boolean) => void;
}

function readMini(): boolean {
  try {
    return localStorage.getItem(MINI) === "1";
  } catch {
    return false;
  }
}

export const useNowPanel = create<NowPanel>((set, get) => ({
  open: false,
  view: "answer",
  row: null,
  seenMs: 0,
  mini: readMini(),
  show: () => set({ open: true, view: "answer", row: null }),
  showOrder: (row = null) => set({ open: true, view: "order", row }),
  setRow: (row) => set({ row }),
  close: () => {
    if (get().open) set({ open: false, row: null, seenMs: Date.now() });
  },
  setMini: (mini) => {
    set({ mini });
    try {
      localStorage.setItem(MINI, mini ? "1" : "0");
    } catch (e) {
      console.error(e);
    }
  },
}));
