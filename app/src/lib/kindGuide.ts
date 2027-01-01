// The test guide for the kinds of keyboard nobody of this project has (what
// it shows and asks: lib/kindGuideRules.ts; the panel: components/KindGuide.tsx).
// Here: its store, and everything that reaches the backend (guide.rs).
//
// - Each answer and where the guide was left are kept on this computer, by
//   the keyboard's model and firmware. What is on the keyboard at the moment
//   is the backend's to know: it notes each change down before it is sent and
//   puts it back by itself when the guide is left, the cable comes out or the
//   app closes.
// - One thing is asked for at a time. Leaving a step (`turn`) makes what is
//   still on its way say nothing here any more.
// - The keyboard is asked what it is first on every connection, before
//   anything else a button wants.

import { useEffect } from "react";
import { create } from "zustand";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { GuideAction } from "../bindings/GuideAction";
import type { GuideAnswer } from "../bindings/GuideAnswer";
import type { GuideLight } from "../bindings/GuideLight";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { UnlockStep } from "../bindings/UnlockStep";
import { focusWhenFree } from "./focus";
import { guideStep, guideStop, trialAnswer, trialTry } from "./ipc";
import {
  afterCable,
  buttonsOf,
  followKind,
  freshKind,
  halfway,
  isWay,
  kindInvites,
  kindMarked,
  opensAt,
  parseKinds,
  screenAfter,
  screenBefore,
  undoOf,
  withKindStop,
  type KindButton,
  type KindProgress,
  type KindResult,
  type KindScreen,
  type KindShown,
  type KindWay,
} from "./kindGuideRules";
import { useApp } from "./store";

const KEY = "ks.kindGuide.v1";

function load(): Record<string, KindProgress> {
  try {
    return parseKinds(JSON.parse(localStorage.getItem(KEY) ?? "{}"));
  } catch {
    return {};
  }
}

interface KindStore {
  /** Every keyboard's progress, by `TrialInfo.key`. */
  book: Record<string, KindProgress>;
  open: boolean;
  /** The keyboard the guide is open for. */
  key: string | null;
  /** It is on the cable now. */
  here: boolean;
  /** It answered what it is since it was connected. */
  asked: boolean;
  /** What happened on the screen that is shown. */
  shown: KindShown;
  /** The last answer on this screen, for what the page says of it. */
  answer: GuideAnswer | null;
  /** The light as the steps of this screen left it. */
  now: GuideLight | null;
  /** What is being asked for. */
  busy: GuideAction["do"] | null;
  /** The cable came out in the middle of this step: it starts over. */
  interrupted: boolean;
  /** Something unexpected: nothing more is sent (`GuideState` "stopped"). */
  stopped: GuideAnswer | null;
  /** Nothing was sent, and why isn't known here (`GuideState` "not-now"). */
  notNow: boolean;
  /** The backend refused, in its own words (lib/errors.ts). */
  error: unknown;
  /** Bumped when the guide is asked for while it is open. */
  attention: number;
  /** What the guide says for a moment after it closes: finished, cut short
   *  between two steps or in the middle of one (`undone`), or without its
   *  keyboard. `later`: what it changed couldn't go back yet (`error` says
   *  why), which the backend does by itself. */
  closed: "done" | "cut" | "undone" | "later" | "away" | null;
}

const NOTHING: KindShown = { pressed: 0, light: null, replugged: false };

export const useKindGuide = create<KindStore>(() => ({
  book: load(),
  open: false,
  key: null,
  here: false,
  asked: false,
  shown: NOTHING,
  answer: null,
  now: null,
  busy: null,
  interrupted: false,
  stopped: null,
  notNow: false,
  error: null,
  attention: 0,
  closed: null,
}));

const get = useKindGuide.getState;
const set = useKindGuide.setState;

/** A keyboard this guide is for: on the cable, before its owner opened all
 *  of it. */
export const actsFor = (kb: KeyboardInfo | null | undefined): kb is KeyboardInfo & { trial: NonNullable<KeyboardInfo["trial"]> } =>
  !!kb && kb.connection === "usb" && kb.facts.guideActs && kb.facts.writable && kb.trial?.standing === "untested";

/** The one on the cable now. */
export const actingKeyboard = (keyboards: readonly KeyboardInfo[] = useApp.getState().keyboards) => keyboards.find(actsFor);

/** The progress of `kb`; a fresh one while there is none. */
export function progressOf(book: Record<string, KindProgress>, kb: KeyboardInfo): KindProgress {
  const own = kb.trial && book[kb.trial.key];
  return own ? followKind(own, kb) : freshKind(kb);
}

/** Keep `p` for the keyboard `key`. */
function keep(key: string, p: KindProgress) {
  const book = { ...get().book, [key]: p };
  set({ book });
  try {
    localStorage.setItem(KEY, JSON.stringify(book));
  } catch {
    /* storage unavailable: the progress lasts until the app closes */
  }
}

/** The progress the panel shows. */
export const currentKind = (s: KindStore): KindProgress | null => (s.key ? (s.book[s.key] ?? null) : null);

/** Change it. */
export function updateKind(change: (p: KindProgress) => KindProgress) {
  const { key } = get();
  const p = currentKind(get());
  if (key && p) keep(key, change(p));
}

// ------------------------------------------------------ asking the backend

/** Counts the screens shown and the connections: an answer to something
 *  asked for before is dropped. */
let turn = 0;
/** The step's way of writing is being opened (`trialTry`): what a button
 *  asks for waits for it. */
let opening: Promise<unknown> = Promise.resolve();

/** An answer other than "done". */
function refused(a: GuideAnswer) {
  if (a.state === "not-now") set({ notNow: true });
  // The panel says that the cable is out, and goes on when it is back in.
  else if (a.why !== "unplugged") {
    updateKind((p) => withKindStop(p, a));
    set({ stopped: a });
  }
}

/** Ask for `actions`, one after the other, as long as each is done; the last
 *  answer, or `null` when one wasn't, or the step was left meanwhile. */
async function ask(actions: readonly GuideAction[]): Promise<GuideAnswer | null> {
  const { key, busy, here, asked } = get();
  if (!key || busy || !here || !actions.length) return null;
  const mine = ++turn;
  const all: readonly GuideAction[] = asked || actions[0]!.do === "ask" ? actions : [{ do: "ask" }, ...actions];
  set({ busy: all[0]!.do, error: null, notNow: false, interrupted: false });
  try {
    await opening;
    let last: GuideAnswer | null = null;
    for (const a of all) {
      if (mine !== turn) return null;
      set({ busy: a.do });
      const answer = await guideStep(key, a);
      if (mine !== turn) return null;
      if (answer.state !== "done") {
        refused(answer);
        return null;
      }
      heard(a, answer);
      last = answer;
    }
    set({ answer: last });
    return last;
  } catch (error) {
    if (mine === turn) set({ error });
    return null;
  } finally {
    if (mine === turn) set({ busy: null });
  }
}

/** What an answer tells about the keyboard. */
function heard(a: GuideAction, answer: GuideAnswer) {
  if (a.do === "ask") {
    set({ asked: true });
    const { unread } = answer;
    if (unread) updateKind((p) => ({ ...p, unread }));
  }
  const light = answer.light ?? null;
  if (!light) return;
  // What Keymotion set there last may not be the light any more: where the
  // light is asked for, its owner says it.
  if (a.do === "ask" && !light.exact && currentKind(get())?.at === "light") return;
  // The light to go back to; the others are the guide's own.
  if (a.do === "ask" || a.do === "listen" || a.do === "old-light") set((s) => ({ shown: { ...s.shown, light } }));
  else set({ now: light });
}

const only = (b: KindButton): GuideAction[] => b.map((name) => ({ do: name }));

/** The next button of the step shown was pressed. */
export async function pressKind(): Promise<void> {
  const p = currentKind(get());
  if (!p || p.at === "read" || p.at === "done") return;
  const button = buttonsOf(p.at, p.manner)[get().shown.pressed];
  if (button && (await ask(only(button)))) set((s) => ({ shown: { ...s.shown, pressed: s.shown.pressed + 1 } }));
}

/** "Didn't work": bring the light or the key back once more. */
export async function undoKind(step: KindWay): Promise<boolean> {
  const p = currentKind(get());
  const action = p && undoOf(step, p.manner);
  return !!action && (await ask(only([action]))) !== null;
}

/** The light its owner says it has. */
export async function pickLight(light: EffectRequest): Promise<void> {
  await ask([{ do: "old-light", light }]);
}

/** Listen until the returned function is called: whenever the light is
 *  changed on the keyboard, it is the one to go back to. Nothing is sent but
 *  the question what it is, when it wasn't asked on this connection. */
export function listenForLight(): () => void {
  let on = true;
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const { key } = get();
  const loop = async () => {
    while (on && key) {
      try {
        if (!get().asked && !(await ask([{ do: "ask" }]))) return;
        if (!on) return;
        const answer = await guideStep(key, { do: "listen" });
        if (!on) return;
        if (answer.state === "stopped") return refused(answer);
        if (answer.state === "done") {
          set({ error: null });
          heard({ do: "listen" }, answer);
          continue;
        }
      } catch (error) {
        if (!on) return;
        set({ error });
      }
      await pause(2000);
    }
  };
  void loop();
  return () => {
    on = false;
    if (key) void endKind(key);
  };
}

/** End what runs, and have put back what the guide changed and hasn't put
 *  back. Whether all of it is as it was. */
async function endKind(key: string): Promise<boolean> {
  try {
    const answer = await guideStop(key);
    if (answer.state === "stopped") refused(answer);
    return answer.state !== "stopped" || answer.why === "unplugged";
  } catch (error) {
    // Off the cable there is nobody to ask: the backend knows what is left.
    if (!get().here) return true;
    set({ error });
    return false;
  }
}

/** "Stop now" while the live lights show: the button's own answer comes. */
export function stopShow() {
  const { key } = get();
  if (key) void endKind(key);
}

/** Something of the guide's is, or may be, on the keyboard. */
function changed(): boolean {
  const { shown, busy } = get();
  const p = currentKind(get());
  return !!p && (halfway(p, shown.pressed) || (isWay(p.at) && busy !== null));
}

// ------------------------------------------------------------- the screens

/** Show `at`; what the one before left on the keyboard goes back first. */
export async function showKind(at: KindScreen): Promise<void> {
  const { key, here } = get();
  if (key && here && changed() && !(await endKind(key))) return;
  turn++;
  set((s) => ({ shown: { ...NOTHING, light: s.shown.light }, answer: null, now: null, busy: null, error: null, notNow: false, interrupted: false }));
  updateKind((p) => ({ ...p, at }));
}

export const nextKind = () => {
  const p = currentKind(get());
  if (p) void showKind(screenAfter(p));
};
export const backKind = () => {
  const p = currentKind(get());
  if (p) void showKind(screenBefore(p));
};

/** A step's answer. "Worked" opens its way of writing on this computer,
 *  anything else keeps it locked; the guide goes on either way. */
export async function answerKind(step: KindWay, result: KindResult): Promise<void> {
  const { key, here } = get();
  if (!key) return;
  set({ error: null });
  // Skipped halfway: what was changed goes back first.
  if (result === "skipped" && here && changed()) {
    if (!(await endKind(key))) return;
    turn++;
    set((s) => ({ busy: null, shown: { ...s.shown, pressed: 0 } }));
  }
  try {
    await opening;
    await trialAnswer(key, step, result === "failed" ? { result, how: "other" } : { result });
  } catch (error) {
    set({ error });
    return;
  }
  updateKind((p) => ({ ...p, results: { ...p.results, [step]: result } }));
}

// The control that opened the guide: focus goes back there when it closes.
let opener: HTMLElement | null = null;

/** Open the guide for `kb` where it was left; at `way`, a locked page's,
 *  once the steps before all others are behind. */
export function openKindGuide(kb: KeyboardInfo, way?: UnlockStep) {
  if (!actsFor(kb)) return;
  if (get().open) {
    set((s) => ({ attention: s.attention + 1 }));
    return;
  }
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const p = progressOf(get().book, kb);
  // A stop holds until the cable was out, also for a guide opened again.
  const stopped = get().key === kb.trial.key ? get().stopped : null;
  turn++;
  keep(kb.trial.key, { ...p, at: opensAt(p, way) });
  set({ open: true, key: kb.trial.key, here: true, asked: false, shown: NOTHING, answer: null, now: null, busy: null, interrupted: false, stopped, notNow: false, error: null, closed: null });
}

/** Close the panel. `cut`: before the end, so what the guide changed goes
 *  back first. When the keyboard stops the guide at that, the panel stays and
 *  says so; when it can't be done now, the backend does it later. */
export async function closeKindGuide(cut: boolean): Promise<void> {
  const { key, here, stopped } = get();
  const p = currentKind(get());
  const inStep = changed();
  const undone = !cut || !key || !here || !!stopped || !inStep || (await endKind(key));
  if (!undone && get().stopped) return;
  turn++;
  // After a stop nothing is sent any more: nothing to say about it.
  const closed = stopped || p?.closed ? null : !cut ? "done" : !here ? "away" : !undone ? "later" : inStep ? "undone" : "cut";
  set({ open: false, busy: null, closed });
  focusWhenFree(opener);
  opener = null;
}

/** "Not now" on the card, and the mark that brings it back. */
export function putKindAway(kb: KeyboardInfo, later: boolean) {
  if (kb.trial) keep(kb.trial.key, { ...progressOf(get().book, kb), later });
}

export const markKindShared = () => updateKind((p) => ({ ...p, shared: true }));

// --------------------------------------------------- what the app shows

/** Whether the card shows on the Overview for `kb`. */
export function useKindInvite(kb: KeyboardInfo | null | undefined): boolean {
  const open = useKindGuide((s) => s.open);
  const book = useKindGuide((s) => s.book);
  return !open && actsFor(kb) && kindInvites(progressOf(book, kb));
}

/** Whether its mark shows in the pane on the left. */
export function useKindMark(kb: KeyboardInfo | null | undefined): boolean {
  const book = useKindGuide((s) => s.book);
  return actsFor(kb) && kindMarked(progressOf(book, kb));
}

/** For the whole session (App): the guide follows its keyboard off the cable
 *  and back, and the step it shows is open in the backend (trial.rs). */
export function useKindGuideFollow() {
  const open = useKindGuide((s) => s.open);
  const key = useKindGuide((s) => s.key);
  const there = useApp((s) => s.keyboards.some((k) => k.connection === "usb" && k.trial?.key === key));
  const here = open && there;
  useEffect(() => {
    // Out: a stop lasts until now (one for good is in the progress).
    if (!there && get().stopped) set({ stopped: null });
  }, [there]);
  useEffect(() => {
    const before = get();
    if (!before.open || before.here === here) return;
    turn++;
    if (!here) {
      // Out: a step that was under way starts over. The backend puts its
      // change back when the keyboard is there.
      const cut = changed();
      set((s) => ({
        here,
        asked: false,
        busy: null,
        error: null,
        notNow: false,
        interrupted: cut || s.interrupted,
        shown: { ...s.shown, pressed: 0, replugged: false },
      }));
      return;
    }
    set({ here });
    const p = currentKind(before);
    if (p?.at !== "cable") return;
    void ask(only(afterCable(p.manner))).then((a) => {
      if (a) set((s) => ({ shown: { ...s.shown, replugged: true } }));
    });
  }, [here]);

  const at = useKindGuide((s) => currentKind(s)?.at);
  const step = here && at && isWay(at) ? at : null;
  useEffect(() => {
    if (!key || !there) return;
    opening = trialTry(key, step).catch((e) => console.error("guide step not opened", e));
  }, [key, there, step]);
}
