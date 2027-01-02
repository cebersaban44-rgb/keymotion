// Changes the user made in the app that are not stored on the keyboard yet.
// Every page with such state contributes one hook below; the close guard
// (UnsavedDialog) and the sidebar read the combined list. A running screen
// upload counts too: closing would leave the GIF page half written. So does
// any other flash write the app runs by itself (a live card, going back to
// the own picture), though the sidebar does not mark it.

import { useEffect } from "react";
import type { MessageKey } from "./i18n";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { useT, type Translate } from "./i18n";
import { useKeymap, type KeymapStore } from "./keymap";
import { pendingOf, saveKeysAndMacros, type Pending } from "./keysAndMacros";
import { useMacros } from "./macros";
import { lightingUnsaved, useLighting } from "./lighting";
import { useScreen } from "./screen";
import { savableLights, useActiveKeyboard, type PageId } from "./store";
import { startWriting, useWriting, writingDone } from "./writing";

export interface UnsavedItem {
  id: string;
  page: PageId;
  /** Page name. */
  area: MessageKey;
  /** What is pending, in one line. */
  detail: MessageKey;
  /** Saving writes to the keyboard over USB. */
  needsUsb: boolean;
  /** Store the pending changes on the keyboard. */
  save: () => Promise<void>;
  /** Drop the pending changes. */
  discard: () => void;
  /** A write the app runs by itself: closing asks, the sidebar shows no mark. */
  background?: boolean;
  /** A write already running (an upload, a save): "save" waits for it, it
   *  cannot be undone. */
  running?: boolean;
  /** Why it can't be saved as it is, in one sentence. */
  blocked?: string;
}

/** Lighting: the most recently edited setup (an effect or a per-key design). */
function useLightingItem(): UnsavedItem | null {
  const on = savableLights(useActiveKeyboard());
  const pending = useLighting((s) => lightingUnsaved(s, on));
  if (!pending) return null;
  return {
    id: `lighting:${pending}`,
    page: "lighting",
    area: "nav.lighting",
    detail: pending === "effect" ? "unsaved.lighting.effect" : "unsaved.lighting.per-key",
    needsUsb: true,
    save: () => {
      const s = useLighting.getState();
      return pending === "effect" ? s.applyEffectDraft() : s.savePerKeyDraft();
    },
    discard: () => useLighting.getState().discardDraft(),
  };
}

/** What waits on the Key mapping and Macros pages: saved together, whichever
 *  page it is on (lib/keysAndMacros.ts). */
function useKeysAndMacros(): { kb: KeyboardInfo; t: Translate; pending: Pending; keys: KeymapStore } | null {
  const t = useT();
  const kb = useActiveKeyboard();
  const macros = useMacros();
  const keys = useKeymap();
  return kb ? { kb, t, pending: pendingOf(kb, t, macros, keys), keys } : null;
}

type KeysAndMacros = ReturnType<typeof useKeysAndMacros>;

const savedTogether = (x: NonNullable<KeysAndMacros>) => ({
  needsUsb: !x.pending.local,
  // The second of the two finds nothing left to save.
  save: () => saveKeysAndMacros(x.kb, x.t),
  ...(x.pending.blocked && { blocked: x.pending.blocked }),
});

/** Keymap: layers edited but not written to the keyboard, and quick actions
 *  changed but not saved on this computer. */
function keymapItem(x: KeysAndMacros): UnsavedItem | null {
  if (!x || x.pending.keys === 0) return null;
  return {
    id: "keymap",
    page: "keymap",
    area: "nav.keymap",
    detail: "unsaved.keymap",
    ...savedTogether(x),
    discard: () => useKeymap.getState().discard(),
  };
}

/** Macros: edits not written to the keyboard. */
function macrosItem(x: KeysAndMacros): UnsavedItem | null {
  if (!x || x.pending.macros === 0) return null;
  return {
    id: "macros",
    page: "macros",
    area: "nav.macros",
    detail: "unsaved.macros",
    ...savedTogether(x),
    discard: () => useMacros.getState().discard(),
  };
}

/** Screen: an upload is running. "Save" waits for it to finish. */
function useScreenItem(): UnsavedItem | null {
  const uploading = useScreen((s) => s.upload !== null);
  if (!uploading) return null;
  return {
    id: "screen",
    page: "screen",
    area: "nav.screen",
    detail: "unsaved.screen",
    needsUsb: true,
    save: () => useScreen.getState().running ?? Promise.resolve(),
    discard: () => {},
    running: true,
  };
}

/** Any other flash write in progress (the backend's `flash-write`): a live
 *  card, going back to the own picture, or a short settings write. "Save"
 *  waits for it to end; it cannot be undone. */
function useWriteItem(manualUpload: boolean): UnsavedItem | null {
  useEffect(startWriting, []);
  const kind = useWriting((s) => s.kind);
  // A manual upload has its own item above.
  if (!kind || (kind === "screen" && manualUpload)) return null;
  return {
    id: `write:${kind}`,
    page: kind === "screen" ? "screen" : "overview",
    area: kind === "screen" ? "nav.screen" : "unsaved.write.area",
    detail: kind === "screen" ? "unsaved.screen" : "unsaved.write",
    needsUsb: false,
    save: writingDone,
    discard: () => {},
    background: true,
    running: true,
  };
}

/** Every area with unsaved changes, in sidebar order. */
export function useUnsaved(): UnsavedItem[] {
  const lighting = useLightingItem();
  const both = useKeysAndMacros();
  const keymap = keymapItem(both);
  const macros = macrosItem(both);
  const screen = useScreenItem();
  const write = useWriteItem(screen !== null);
  return [lighting, keymap, macros, screen, write].filter((i): i is UnsavedItem => i !== null);
}
