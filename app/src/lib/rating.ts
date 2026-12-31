// The rating question's state on this computer (rules: ratingRules.ts).
// Nothing of it is sent anywhere.

import { create } from "zustand";
import { openLink, openWindowsPage } from "./ipc";
import { asksRating, readRating, savedOnce, started, type RatingState } from "./ratingRules";
import { useApp } from "./store";
import { useUpdates } from "./updates";

const KEY = "km.rating";

function read(): RatingState {
  try {
    return readRating(localStorage.getItem(KEY));
  } catch {
    return readRating(null);
  }
}

function keep(s: RatingState): RatingState {
  try {
    localStorage.setItem(KEY, JSON.stringify(s));
  } catch {
    // Not kept: the card can then come once more, never more than once a run.
  }
  return s;
}

let state = keep(started(read()));

/** The browser preview: `?channel=store&rate=1` shows the card after a save. */
const forced = import.meta.env.DEV && new URLSearchParams(location.search).has("rate");

export const useRating = create<{ card: boolean; close: () => void }>((set) => ({
  card: false,
  close: () => set({ card: false }),
}));

/** An error was shown. */
export function ratingTrouble(): void {
  if (!state.trouble) state = keep({ ...state, trouble: true });
  useRating.getState().close();
}

/** A save to the keyboard went right: the moment the question may come, a
 *  little later, when the page has said so. */
export function ratingSaved(): void {
  state = keep(savedOnce(state));
  window.setTimeout(() => {
    const store = !!useUpdates.getState().state?.store;
    const sinceMs = useApp.getState().env?.dataSinceMs ?? null;
    if (!(forced && store) && !asksRating(state, { store, sinceMs, nowMs: Date.now() })) return;
    state = keep({ ...state, asked: true });
    useRating.setState({ card: true });
  }, 2500);
}

export const REPOSITORY = "https://github.com/cebersaban44-rgb/keymotion";

/** The Store's own rating window for Keymotion. */
export const rateInStore = () => openWindowsPage("store-review");
export const starOnGitHub = () => openLink(REPOSITORY);
