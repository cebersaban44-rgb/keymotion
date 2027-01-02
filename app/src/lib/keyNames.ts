// What keys and macros are called on the pages that give keys a job (Key
// mapping, Macros), and which keys people use all the time.

import { useCallback, useEffect, useMemo, useState } from "react";
import type { KeyGeo } from "../bindings/KeyGeo";
import type { KeymapCatalog } from "../bindings/KeymapCatalog";
import { getKeymapCatalog } from "./ipc";
import type { MacroNames } from "./keymapLabels";
import { layoutLabel, useLayout } from "./layout";
import { useMacros } from "./macros";

/** Names of the macros being edited, for key legends and the panel. */
export function useMacroNames(): MacroNames {
  const draft = useMacros((s) => s.draft);
  return useMemo(() => (slot: number) => draft[slot]?.name || undefined, [draft]);
}

let catalogCache: Promise<KeymapCatalog> | null = null;

export function useCatalog(): KeymapCatalog | null {
  const [catalog, setCatalog] = useState<KeymapCatalog | null>(null);
  useEffect(() => {
    catalogCache ??= getKeymapCatalog();
    let live = true;
    catalogCache.then((c) => live && setCatalog(c)).catch(console.error);
    return () => {
      live = false;
    };
  }, []);
  return catalog;
}

/** One empty list, so a keyboard without geometry keeps memos stable. */
export const NO_KEYS: readonly KeyGeo[] = [];

/** What a key is called: its letter on the user's layout, else its name
 *  ("Num +", not "+"). */
export function useKeyName(catalog: KeymapCatalog | null, keys: readonly KeyGeo[]) {
  const layoutMap = useLayout((s) => s.map);
  return useCallback(
    (led: number) => {
      const k = keys.find((x) => x.led === led);
      if (!k) return "";
      const usage = catalog?.keys.find((u) => u.code === k.hid);
      const typed = usage && ["letter", "digit", "symbol"].includes(usage.group) ? layoutLabel(layoutMap, k.hid) : undefined;
      return typed ?? usage?.label ?? (k.label || "␣");
    },
    [catalog, keys, layoutMap],
  );
}

/** Letters, digits and signs: the key writes something. */
export const typesSomething = (hid: number): boolean => (hid >= 0x04 && hid <= 0x27) || (hid >= 0x2d && hid <= 0x38);

/** Keys used all the time: those, Enter, Backspace, Tab, Space, Caps Lock,
 *  the arrows, Ctrl, Shift, Alt and Win. */
export const isEveryday = (hid: number): boolean =>
  typesSomething(hid) ||
  [0x28, 0x2a, 0x2b, 0x2c, 0x39].includes(hid) ||
  (hid >= 0x4f && hid <= 0x52) ||
  (hid >= 0xe0 && hid <= 0xe7);
