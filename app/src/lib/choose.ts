// "Which keyboard is yours?" (crates/kb-devices/src/choices.rs): a keyboard
// whose name says nothing, or that shares it with one that has other keys.
// The user picks theirs from the drawings and presses the keys that tell it
// from the rest; the backend then takes it for that model, locked like every
// keyboard nobody tried. Nothing is sent to the keyboard.

import { create } from "zustand";
import type { KeyboardChoice } from "../bindings/KeyboardChoice";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";

/** The keyboard being asked about, as it was when the window opened: once
 *  picked, it leaves the list of keyboards that aren't known. */
export const useChoose = create<{ asked: UnsupportedKeyboard | null }>(() => ({ asked: null }));

export const openChoose = (k: UnsupportedKeyboard) => useChoose.setState({ asked: k });
export const closeChoose = () => useChoose.setState({ asked: null });

/** How a pressed key went: the one asked for, another key of the drawing,
 *  or one the drawing doesn't have. */
export type Pressed = "asked" | "drawn" | "absent";

export function pressed(choice: KeyboardChoice, asked: number | undefined, hid: number): Pressed {
  if (hid === asked) return "asked";
  return choice.geometry.keys.some((k) => k.hid === hid) ? "drawn" : "absent";
}

/** Keys that work the window itself while it waits for a key press. */
export const WINDOW_KEYS = new Set(["Escape", "Tab", "Enter", "Space"]);

/** Caps of the keys the window may ask about (kb-devices choices.rs `ASK`),
 *  for one the drawing doesn't have. */
export const CAPS: Record<number, string> = {
  0x58: "Enter",
  0x5b: "3",
  0x57: "+",
  0x49: "Ins",
  0x4d: "End",
  0x4a: "Home",
  0x4e: "PgDn",
  0x4b: "PgUp",
  0x4c: "Del",
  0x43: "F10",
  0x3d: "F4",
  0x64: "<",
  0xe4: "Ctrl",
  0x52: "↑",
  0x4f: "→",
  0x35: "`",
  0x31: "\\",
  0x2d: "-",
  0x1d: "Z",
};

/** The right one of a pair whose caps say the same. */
export const RIGHT_CTRL = 0xe4;

/** On the number pad, where a cap says the same as another key's. */
export const onNumpad = (hid: number) => hid >= 0x53 && hid <= 0x63;
