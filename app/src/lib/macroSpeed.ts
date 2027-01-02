// How fast a macro runs: fast, as it was recorded, or with waits set by hand.
// Somebody who records a word looks for its letters, and nobody wants to
// watch those pauses again: fast is the default, the recorded speed the choice.
//
// Each step keeps the wait it was recorded with (`recordedMs`) beside the one
// that is used, so there is a way back. The keyboard has no room for it: it
// stays with the draft on this computer (lib/macros.ts).
//
// No imports but types: tools/macro-speed.test.mjs runs this file in Node.

import type { MacroStepInfo } from "../bindings/MacroStepInfo";

export interface Step extends MacroStepInfo {
  /** The wait as it was recorded, or saved before it was changed here. Not
   *  set: `delayMs` is that wait. */
  recordedMs?: number;
}

export type Speed = "fast" | "recorded" | "own";

/** The waits of a fast macro, in ms: none gets longer than it was. They are
 *  far above what the keyboards need (10 at most, `tools/macro-speed.test.mjs`)
 *  and whole tens, as Shinetek's count in tens. */
export const FAST = {
  /** After a press. A game looks at the keys once per picture, every 17 ms at
   *  60 a second: shorter, and it can miss the key. */
  press: 30,
  /** After a release; before the same key again it is `press`, or a game
   *  sees one long press. */
  release: 20,
  /** Held this long, a key or a mouse button was meant to be held: nothing in
   *  between is shortened. Windows starts to repeat a held key here. */
  held: 500,
  /** From a key pressed with Ctrl, Alt or Win to the next press: the program
   *  has to copy, or to change the window, first. */
  shortcut: 100,
  /** From one press of a mouse button to its next: kept up to this, so that
   *  two clicks don't become a double click. Windows lets a double click take
   *  900 at most. */
  click: 1000,
  /** One round at least: ten a second, where Windows itself repeats a held
   *  key thirty times. */
  round: 100,
} as const;

/** What follows the last step is no recorded wait but the pause before the
 *  next round, where the key runs the macro again and again: long enough to
 *  see the last key let go. */
export const ROUND_END = FAST.press;

const isDown = (s: MacroStepInfo) => s.kind.endsWith("down");
const isMouse = (s: MacroStepInfo) => s.kind.startsWith("mouse");
const sameKey = (a: MacroStepInfo, b: MacroStepInfo) => a.code === b.code && isMouse(a) === isMouse(b);
const isModifier = (s: MacroStepInfo) => !isMouse(s) && s.code >= 0xe0 && s.code <= 0xe7;
/** Ctrl, Alt or Win: with them a key is a shortcut. Shift and AltGr type. */
const isCommand = (s: MacroStepInfo) => isModifier(s) && ![0xe1, 0xe5, 0xe6].includes(s.code);

const waitOf = (s: Step): number => s.recordedMs ?? s.delayMs;

const withWaits = (steps: readonly Step[], waits: readonly number[]): Step[] =>
  steps.map((s, i) => ({ ...s, delayMs: waits[i]!, recordedMs: waitOf(s) }));

/** With the waits it was recorded with. */
export const asRecorded = (steps: readonly Step[]): Step[] => withWaits(steps, steps.map(waitOf));

/**
 * The same presses and releases in the same order, with short waits. Keys
 * that overlapped still do, since nothing changes places. What was held on
 * purpose is held as long: a key or a mouse button from half a second on, and
 * all that happens meanwhile. Ctrl, Shift, Alt and Win only count when nothing
 * is pressed with them: around a C, Ctrl is held for the C.
 */
export function fast(steps: readonly Step[]): Step[] {
  const was = steps.map(waitOf);
  const last = steps.length - 1;
  const time = (waits: readonly number[], from: number, to: number) => waits.slice(from, to).reduce((a, b) => a + b, 0);

  const meant = new Set<number>();
  steps.forEach((s, i) => {
    if (!isDown(s)) return;
    const up = steps.findIndex((x, j) => j > i && !isDown(x) && sameKey(x, s));
    if (up < 0 || time(was, i, up) < FAST.held) return;
    if (isModifier(s) && steps.slice(i + 1, up).some(isDown)) return;
    for (let k = i; k < up; k++) meant.add(k);
  });

  const waits = steps.map((s, i) => {
    const next = steps[i + 1];
    if (!next || meant.has(i)) return was[i]!;
    return Math.min(was[i]!, isDown(s) || (isDown(next) && sameKey(s, next)) ? FAST.press : FAST.release);
  });

  /** At least `ms` from step `from` to step `to`, or as long as it was. */
  const apart = (from: number, to: number, ms: number) => {
    const lacks = Math.min(ms, time(was, from, to)) - time(waits, from, to);
    if (lacks <= 0) return;
    for (let k = to - 1; k >= from; k--) {
      if (meant.has(k)) continue;
      waits[k]! += lacks;
      return;
    }
  };
  const commands = new Set<number>();
  steps.forEach((s, i) => {
    if (isCommand(s)) {
      if (isDown(s)) commands.add(s.code);
      else commands.delete(s.code);
      return;
    }
    if (!isDown(s)) return;
    if (commands.size > 0) {
      const next = steps.findIndex((x, j) => j > i && isDown(x));
      if (next > 0) apart(i, next, FAST.shortcut);
    }
    if (isMouse(s)) {
      const again = steps.findIndex((x, j) => j > i && isDown(x) && sameKey(x, s));
      if (again > 0) apart(i, again, FAST.click);
    }
  });

  // A pause somebody set there by hand stays.
  if (last >= 0) waits[last] = Math.max(was[last]!, ROUND_END, FAST.round - time(waits, 0, last));
  return withWaits(steps, waits);
}

/** How it runs now. The pause after the last step is no sign of it. */
export function speedOf(steps: readonly Step[]): Speed {
  const like = (other: readonly Step[]) => steps.every((s, i) => i === steps.length - 1 || s.delayMs === other[i]!.delayMs);
  return like(fast(steps)) ? "fast" : like(asRecorded(steps)) ? "recorded" : "own";
}

export const atSpeed = (steps: readonly Step[], speed: Speed): Step[] =>
  speed === "fast" ? fast(steps) : speed === "recorded" ? asRecorded(steps) : steps.slice();

/** After a step was added, moved or deleted: as fast as it was before. */
export const reshaped = (before: readonly Step[], after: readonly Step[]): Step[] => atSpeed(after, speedOf(before));

/** Waits set by hand, for the steps `ms` has one for. The recorded ones are
 *  kept; the pause at the end was never recorded. */
export const setWaits = (steps: readonly Step[], ms: (i: number) => number | undefined): Step[] =>
  steps.map((s, i) => {
    const delayMs = ms(i) ?? s.delayMs;
    return { ...s, delayMs, recordedMs: i === steps.length - 1 ? delayMs : waitOf(s) };
  });

/** In tenths of a second, as it is shown: 0.1 at least. */
export const secondsOf = (steps: readonly Step[], minDelay = 0): number =>
  Math.max(1, Math.round(steps.reduce((t, s) => t + Math.max(s.delayMs, minDelay), 0) / 100)) / 10;

export interface Choice {
  speed: Speed;
  steps: Step[];
  seconds: number;
}

const samePresses = (a: readonly Step[], b: readonly Step[]): boolean =>
  a.length === b.length && a.every((s, i) => s.kind === b[i]!.kind && s.code === b[i]!.code);

/** The speeds to choose from, the present one among them; none when they all
 *  take as long. `own`: the waits somebody set by hand a moment ago. */
export function choicesOf(steps: readonly Step[], own: readonly Step[] | null, minDelay = 0): Choice[] {
  const now = speedOf(steps);
  const hand = now === "own" ? steps : own && samePresses(own, steps) ? own : null;
  const all = (["fast", "recorded", "own"] as const).flatMap((speed): Choice[] => {
    const at = speed === now ? steps.slice() : speed === "own" ? hand?.slice() : atSpeed(steps, speed);
    return at ? [{ speed, steps: at, seconds: secondsOf(at, minDelay) }] : [];
  });
  const present = all.find((c) => c.speed === now)!;
  const shown = all.filter((c) => c === present || c.seconds !== present.seconds);
  return shown.length > 1 ? shown : [];
}

/** More keys at the end of a macro run as fast as it does. Fast, unless the
 *  recorded speed is what somebody has there, and sees. */
export const speedForMore = (steps: readonly Step[]): "fast" | "recorded" =>
  speedOf(steps) === "recorded" && choicesOf(steps, null).length > 0 ? "recorded" : "fast";

/** `steps`, as the keyboard or the app's record has them, with the recorded
 *  waits that `known` has of the same presses. */
export const recall = (steps: readonly Step[], known: readonly Step[] | undefined): Step[] =>
  known && samePresses(steps, known) ? steps.map((s, i) => (known[i]!.recordedMs === undefined ? s : { ...s, recordedMs: known[i]!.recordedMs })) : steps.slice();

/** Only what the keyboard gets. */
export const plain = (steps: readonly Step[]): MacroStepInfo[] => steps.map(({ kind, code, delayMs }) => ({ kind, code, delayMs }));
