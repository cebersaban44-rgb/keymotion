// Asking for a rating in the Microsoft Store (the Store build only): once,
// and only someone who has used Keymotion for a while without trouble just
// before. Everyone who fits is asked, with the same words, and gets nothing
// for it. Pure: `tools/rating.test.mjs` runs it under Node.

/** What this computer keeps about it (localStorage `km.rating`). */
export interface RatingState {
  /** Saves to the keyboard that went right, counted up to `SAVES`. */
  saves: number;
  /** The card was shown: it never comes again. */
  asked: boolean;
  /** An error was shown since the app started, and the time before. */
  trouble: boolean;
  troubleBefore: boolean;
}

/** Keymotion has been on this computer at least this long. */
export const DAYS = 14;
export const SAVES = 3;

export const NEW: RatingState = { saves: 0, asked: false, trouble: false, troubleBefore: false };

/** What was kept, as far as it reads. */
export function readRating(text: string | null): RatingState {
  try {
    const s = JSON.parse(text ?? "null") as Partial<RatingState> | null;
    if (!s || typeof s !== "object") return NEW;
    const saves = typeof s.saves === "number" && s.saves > 0 ? Math.min(SAVES, Math.floor(s.saves)) : 0;
    return { saves, asked: s.asked === true, trouble: s.trouble === true, troubleBefore: s.troubleBefore === true };
  } catch {
    return NEW;
  }
}

/** The app started: this time's trouble becomes the last time's. */
export const started = (s: RatingState): RatingState => ({ ...s, trouble: false, troubleBefore: s.trouble });

export const savedOnce = (s: RatingState): RatingState => ({ ...s, saves: Math.min(SAVES, s.saves + 1) });

/** Whether to ask now. `sinceMs`: since when Keymotion's data is on this
 *  computer; unknown counts as new. */
export function asksRating(s: RatingState, at: { store: boolean; sinceMs: number | null; nowMs: number }): boolean {
  const days = at.sinceMs === null ? 0 : (at.nowMs - at.sinceMs) / 86_400_000;
  return at.store && !s.asked && !s.trouble && !s.troubleBefore && s.saves >= SAVES && days >= DAYS;
}
