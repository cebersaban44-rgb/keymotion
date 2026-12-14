// Focus for dialogs and for buttons that disappear when pressed, so a
// keyboard or screen reader user keeps their place:
// - useHoldPage: while a dialog is open, the page behind and the corner
//   cards are out of reach (App and Reporting make them `inert`);
// - useReturnFocus: when a dialog closes, focus goes back to where it was
//   before it opened (the button that opened it), or to the fallback;
// - useFocusOnMount: a ref that focuses its element once, when it appears;
// - focusFallback: the current page's sidebar item, when the place focus
//   was in is gone (a card closed, a dialog answered);
// - focusWhenFree: a given element (or the fallback), for panels that
//   aren't dialogs (the test guide).
import { useCallback, useEffect, useMemo } from "react";
import { create } from "zustand";

const useHolds = create<{ n: number }>(() => ({ n: 0 }));

/** While `open`, the page behind is out of reach. */
export function useHoldPage(open: boolean): void {
  useEffect(() => {
    if (!open) return;
    useHolds.setState((s) => ({ n: s.n + 1 }));
    return () => useHolds.setState((s) => ({ n: s.n - 1 }));
  }, [open]);
}

/** Whether a dialog holds the page. */
export const usePageHeld = (): boolean => useHolds((s) => s.n > 0);

const IN_DIALOG = '[role="dialog"],[role="alertdialog"]';

// The last element focused outside any dialog, for when the focused element
// is already gone as a dialog opens (a card's button that closed its card).
let lastOutside: HTMLElement | null = null;
if (typeof document !== "undefined") {
  document.addEventListener("focusin", (e) => {
    const el = e.target;
    if (el instanceof HTMLElement && !el.closest(IN_DIALOG)) lastOutside = el;
  });
}

/** The focused element outside any dialog, or the last one. */
function outsideNow(): HTMLElement | null {
  const el = document.activeElement;
  return el instanceof HTMLElement && el !== document.body && !el.closest(IN_DIALOG) ? el : lastOutside;
}

function fallbackTarget(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-nav][aria-current="page"]') ?? document.querySelector<HTMLElement>("main h1");
}

/** Focus `el`, or the fallback if it's gone, once the page is in reach again. */
export function focusWhenFree(el: HTMLElement | null): void {
  let tries = 0;
  const go = () => {
    const target = el && el.isConnected && el !== document.body ? el : fallbackTarget();
    if (!target) return;
    if (target.closest("[inert]") && tries++ < 40) {
      window.setTimeout(go, 25);
      return;
    }
    target.focus();
  };
  // After the commit that closed the dialog (not a frame: a hidden window
  // draws none).
  window.setTimeout(go, 0);
}

/** The current page's sidebar item takes focus (its place is gone). */
export function focusFallback(): void {
  focusWhenFree(null);
}

/** When `open` turns false, focus goes back to where it was before. */
export function useReturnFocus(open: boolean): void {
  // Read in the render that opens the dialog, before its autoFocus moves
  // focus inside.
  const back = useMemo(() => (open ? outsideNow() : null), [open]);
  useEffect(() => {
    if (!open) return;
    return () => focusWhenFree(back);
  }, [open, back]);
}

/** A ref that focuses its element when it appears (React drops autoFocus
 *  on anything but form controls). */
export function useFocusOnMount<T extends HTMLElement>(): (el: T | null) => void {
  return useCallback((el: T | null) => el?.focus(), []);
}
