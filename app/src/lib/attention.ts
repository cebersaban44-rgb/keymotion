// Whether anyone can see a moving picture, in two answers:
//   in sight   it is on the page's visible part and the window is on screen
//   looked at  in sight, and the window has had the focus within the last
//              minute
// Pictures that move by themselves (the drawing's rainbow, the effect
// previews, the focus timer's run on a loop) move while looked at. What the
// keyboard really shows (music, gauges, a running timer, a change of colour)
// moves while in sight: on a second screen a still one would be wrong.

import { useApp } from "./store";

/** A window left open behind another one or on a second screen rests after
 *  this long without the focus, and goes on when it is back. */
const REST_AFTER_MS = 60_000;

const listeners = new Set<() => void>();
let started = false;
let resting = false;
let timer = 0;
/** The window is on screen; and had the focus lately. */
let shown = true;
let looked = true;

function update() {
  const now = useApp.getState().windowShown && !document.hidden;
  if (now === shown && (now && !resting) === looked) return;
  shown = now;
  looked = now && !resting;
  // styles.css stops the endless animation of the Welcome page by this.
  document.documentElement.toggleAttribute("data-resting", !looked);
  listeners.forEach((tell) => tell());
}

/** Begins to watch the window's focus; once for the app. */
export function watchAttention() {
  if (started) return;
  started = true;
  const back = () => {
    window.clearTimeout(timer);
    resting = false;
    update();
  };
  const away = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      resting = true;
      update();
    }, REST_AFTER_MS);
  };
  window.addEventListener("focus", back);
  window.addEventListener("blur", away);
  // Pointed at without the focus: looked at all the same.
  window.addEventListener("pointermove", () => resting && (back(), away()), { passive: true });
  document.addEventListener("visibilitychange", update);
  useApp.subscribe(update);
  if (!document.hasFocus()) away();
  update();
}

const inView = new WeakMap<Element, (on: boolean) => void>();
let views: IntersectionObserver | null = null;

/** Tells `cb` whether `el` is in sight and whether it is looked at, now and
 *  whenever one of them changes. */
export function whileSeen(el: Element, cb: (inSight: boolean, lookedAt: boolean) => void): () => void {
  watchAttention();
  // Taken to be in view until the observer has looked, which is at once.
  let here = true;
  let told: [boolean, boolean] | null = null;
  const tell = () => {
    const now: [boolean, boolean] = [here && shown, here && looked];
    if (told && now[0] === told[0] && now[1] === told[1]) return;
    told = now;
    cb(...now);
  };
  inView.set(el, (on) => {
    here = on;
    tell();
  });
  views ??= new IntersectionObserver((list) => list.forEach((e) => inView.get(e.target)?.(e.isIntersecting)));
  views.observe(el);
  listeners.add(tell);
  tell();
  return () => {
    views?.unobserve(el);
    inView.delete(el);
    listeners.delete(tell);
  };
}

/** Whether Windows' animations are off, and `cb` when that changes. */
export function onStill(cb: (still: boolean) => void): () => void {
  const media = matchMedia("(prefers-reduced-motion: reduce)");
  const tell = () => cb(media.matches);
  media.addEventListener("change", tell);
  tell();
  return () => media.removeEventListener("change", tell);
}
