// Whether anyone can see a moving picture: it is on the page's visible part,
// the window is on screen, and it has had the focus within the last minute.
// Moving pictures (the keyboard drawing's light, the effect previews, the CSS
// animations) stand still the rest of the time; what they show stays.

import { useApp } from "./store";

/** A window left open behind another one or on a second screen rests after
 *  this long without the focus, and goes on when it is back. */
const REST_AFTER_MS = 60_000;

const listeners = new Set<() => void>();
let started = false;
let resting = false;
let timer = 0;
let seen = true;

function update() {
  const now = useApp.getState().windowShown && !document.hidden && !resting;
  if (now === seen) return;
  seen = now;
  // styles.css holds every CSS animation still by this.
  document.documentElement.toggleAttribute("data-resting", !seen);
  listeners.forEach((tell) => tell());
}

function start() {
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

/** Tells `cb` whether `el` can be seen, now and whenever that changes. */
export function whileSeen(el: Element, cb: (seen: boolean) => void): () => void {
  start();
  // Taken to be in view until the observer has looked, which is at once.
  let here = true;
  let told: boolean | null = null;
  const tell = () => {
    const on = here && seen;
    if (on !== told) cb((told = on));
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
