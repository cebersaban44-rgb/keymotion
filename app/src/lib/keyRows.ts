// Which keys a feature's bar or lone light takes on a keyboard, for what
// the pages say and the browser preview draws. The backend decides what is
// lit (src-tauri/src/rows.rs): keep the two in step. Pure:
// `tools/key-rows.test.mjs` runs it under Node.

/** What is asked of a keyboard's layout (`GeometryInfo`). */
type Keys<K extends { id: string }> = { keys: readonly K[] } | null | undefined;

/** Left to right. Every known keyboard with 58 keys or more has all of them;
 *  a one-hand keyboard has the first few and a number pad none. A bar takes
 *  the keys there are. */
export const NUMBERS: readonly string[] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
export const Q_TO_P: readonly string[] = ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
/** Every known keyboard has all twelve or none, but for two one-hand ones
 *  with the first five or six. */
export const F_ROW: readonly string[] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];

/** Whether the keyboard has an F row; one whose keys aren't known is taken
 *  to have one, as most do. */
export const hasFRow = <K extends { id: string }>(g: Keys<K>) => !g || g.keys.some((k) => F_ROW.includes(k.id));

/** The row of a bar that comes for a moment (the volume, an agent's
 *  progress or wave): the F row, else 1–0. */
export const topRow = <K extends { id: string }>(g: Keys<K>) => (hasFRow(g) ? F_ROW : NUMBERS);

/** The row of a bar that shows beside one on 1–0 (mana beside health): the
 *  F row, else Q–P without the keys that are `taken` (a colour the user
 *  chose for them), or all of Q–P when none is left. */
export function besideNumbers<K extends { id: string }>(g: Keys<K>, taken: readonly string[] = []): readonly string[] {
  if (!g || hasFRow(g)) return F_ROW;
  const free = Q_TO_P.filter((id) => !taken.includes(id) && g.keys.some((k) => k.id === id));
  return free.length ? free : Q_TO_P;
}

/** Whether a bar on this keyboard is shorter than the page says ("some" of
 *  the row's keys) or has no keys at all. */
export function rowsHere<K extends { id: string }>(g: Keys<K>): "all" | "some" | "none" {
  if (!g || NUMBERS.every((id) => g.keys.some((k) => k.id === id))) return "all";
  return g.keys.some((k) => NUMBERS.includes(k.id)) ? "some" : "none";
}

/** The key of a light that has one to itself: the chosen one, or on a
 *  keyboard without that key the one in its place. */
export function singleKey<K extends { id: string }>(g: Keys<K>, chosen: string | undefined): K | undefined {
  if (!g || !chosen) return undefined;
  const key = (id: string) => g.keys.find((k) => k.id === id);
  const [first, then] = chosen === "esc" ? ["grave", "tab"] : ["backspace", "caps"];
  return key(chosen) ?? key(first!) ?? key(then!);
}
