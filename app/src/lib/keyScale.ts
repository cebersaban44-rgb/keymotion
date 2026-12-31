// How large the keyboard drawing is. Pure: `tools/key-drawing.test.mjs` runs it
// over every keyboard Keymotion knows.

/** The case around the keys, in keys (1 = the width of a letter key). */
export const CASE = 0.42;
/** A key is drawn no wider than this many pixels, whatever the window: a
 *  number pad does not grow to a full keyboard's size. */
export const MAX_KEY = 48;

/** How wide a key is in a drawing `keys` wide with `room` pixels for it. */
export const keySize = (room: number, keys: number) => Math.min(MAX_KEY, room / (keys + 2 * CASE));

/** Which legends fit: the small one under a new meaning goes first, then all
 *  of them. Under 9 px they are left out rather than shrunk. */
export type LegendSize = "full" | "main" | "none";
/** Legend sizes as a share of a key (styles.css has the same two). */
const LEGEND = 0.3;
const SUB = 0.22;
const MIN_PX = 9;
export const legendSize = (key: number): LegendSize => (key * SUB >= MIN_PX ? "full" : key * LEGEND >= MIN_PX ? "main" : "none");
