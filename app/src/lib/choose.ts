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

/** On the number pad, where a cap says the same as another key's. */
export const onNumpad = (hid: number) => hid >= 0x53 && hid <= 0x63;
