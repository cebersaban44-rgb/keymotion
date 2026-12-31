// Windows' own shortcuts, ready to be put on a key (Key mapping › Quick
// actions). The keyboard sends them by itself; the backend says which keys
// they are on the user's keyboard layout (shortcuts.rs).

import {
  ClipboardList,
  ClipboardPaste,
  Copy,
  Crop,
  Folder,
  Layers,
  LockKeyhole,
  Monitor,
  Scissors,
  Smile,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect } from "react";
import { create } from "zustand";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { WindowsShortcut } from "../bindings/WindowsShortcut";
import type { MessageKey } from "./i18n";
import { getWindowsShortcuts } from "./ipc";
import { useLayout } from "./layout";

export interface ReadyShortcut {
  id: string;
  name: MessageKey;
  icon: LucideIcon;
  action: Extract<KeyActionInfo, { kind: "key" }>;
}

const LOOK: Record<string, { name: MessageKey; icon: LucideIcon }> = {
  desktop: { name: "act.win.desktop", icon: Monitor },
  lock: { name: "act.win.lock", icon: LockKeyhole },
  shot: { name: "act.win.shot", icon: Crop },
  emoji: { name: "act.win.emoji", icon: Smile },
  clipboard: { name: "act.win.clipboard", icon: ClipboardList },
  explorer: { name: "act.win.explorer", icon: Folder },
  windows: { name: "act.win.windows", icon: Layers },
  close: { name: "act.win.close", icon: X },
  copy: { name: "act.win.copy", icon: Copy },
  paste: { name: "act.win.paste", icon: ClipboardPaste },
  cut: { name: "act.win.cut", icon: Scissors },
};

/** The backend's list with names and icons, in its order. */
export function readyShortcuts(list: readonly WindowsShortcut[]): ReadyShortcut[] {
  return list.flatMap(({ id, modifiers, code }) => {
    const look = LOOK[id];
    return look ? [{ id, ...look, action: { kind: "key", modifiers, code } }] : [];
  });
}

/** The ready-made shortcut `action` is, however the key was given it. */
export function readyShortcut(list: readonly ReadyShortcut[], action: KeyActionInfo): ReadyShortcut | undefined {
  if (action.kind !== "key") return undefined;
  return list.find((s) => s.action.code === action.code && s.action.modifiers === action.modifiers);
}

const useStore = create<{ list: ReadyShortcut[] }>(() => ({ list: [] }));

/** The list, asked again when the window comes back to the front: the
 *  layout may have been switched meanwhile (`useLayout` is re-read then). */
export function useReadyShortcuts(): ReadyShortcut[] {
  const layout = useLayout((s) => s.map);
  useEffect(() => {
    getWindowsShortcuts()
      .then((list) => useStore.setState({ list: readyShortcuts(list) }))
      .catch(console.error);
  }, [layout]);
  return useStore((s) => s.list);
}
