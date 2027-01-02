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
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { LightSeen } from "../bindings/LightSeen";
import type { UnlockStep } from "../bindings/UnlockStep";
import { focusWhenFree } from "./focus";
import { getKeymapState, guideLightAnswer, guideStep, guideStop, trialAnswer, trialTry } from "./ipc";
import {
  LOOK_ASKS,
  LOOK_TRIAL,
  STOPS_MAX,
  afterCable,
  allPressed,
  answersGone,
  asksApart,
  asksForLight,
  buttonsOf,
  followKind,
  freshKind,
  halfway,
  isLook,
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
  type MacroOff,
  type KindLook,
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
  /** The light as the steps of this screen left it, and what did. */
  now: GuideLight | null;
  nowBy: GuideAction["do"] | null;
  /** The keyboard whose owner told its light since it is on the cable and the
   *  app runs. The guide's own cable step doesn't count: it asks itself. */
  told: string | null;
  /** Where the guide goes on after the light step, when it opened there only
   *  to have the light told ([`asksForLight`]). */
  resume: KindScreen | null;
  /** What is being asked for. */
  busy: GuideAction["do"] | null;
  /** The cable came out, or the window went away, in the middle of this
   *  step: it starts over. `waits`: the same as `window`, and what it had
   *  changed couldn't go back yet. */
  interrupted: "cable" | "window" | "waits" | null;
  /** What Page Down does by Keymotion's own record; `null`: it is itself. */
  pageDown: KeyActionInfo | null;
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
   *  why), which the backend does by itself. `macro`: nobody saw it come off
   *  Page Down yet. */
  closed: "done" | "cut" | "undone" | "later" | "away" | "macro" | null;
}

const NOTHING: KindShown = { pressed: 0, light: null, noted: null, replugged: false, look: null };

export const useKindGuide = create<KindStore>(() => ({
  book: load(),
  open: false,
  key: null,
  here: false,
  asked: false,
  shown: NOTHING,
  answer: null,
  now: null,
  nowBy: null,
  told: null,
  resume: null,
  busy: null,
  interrupted: null,
  stopped: null,
  notNow: false,
  error: null,
  attention: 0,
  closed: null,
  pageDown: null,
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
  return own && !answersGone(own, kb.trial?.open ?? []) ? followKind(own, kb) : freshKind(kb);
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
/** Its HID usage. */
const PAGE_DOWN = 0x4e;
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
  // Why the step starts over stays until something of it is asked for.
  set((s) => ({ busy: all[0]!.do, error: null, notNow: false, interrupted: actions[0]!.do === "ask" ? s.interrupted : null }));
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
    const { unread, firmware } = answer;
    if (firmware) updateKind((p) => ({ ...p, firmware }));
    if (unread) updateKind((p) => ({ ...p, unread }));
  }
  if (a.do === "macro-put" || a.do === "macro-back" || a.do === "key-anew") set({ pageDown: answer.pageDown ?? null });
  if (a.do === "macro-put") updateKind((p) => ({ ...p, macroOff: undefined }));
  const light = answer.light ?? null;
  if (!light) return;
  // The light to go back to; the others are the guide's own.
  if (a.do === "listen") tellLight(light, "heard");
  else if (a.do === "old-light") tellLight(light, "picked");
  // What was noted before may not be the light any more: until its owner has
  // said so, it is only that.
  else if (a.do === "ask") {
    set((s) => {
      const sure = s.told === s.key || !currentKind(s)?.steps.includes("light");
      return { shown: sure ? { ...s.shown, light } : { ...s.shown, noted: light } };
    });
  }
  else set({ now: light, nowBy: a.do });
}

/** The light to go back to is known now, and how. */
function tellLight(light: GuideLight, how: NonNullable<KindProgress["light"]>["how"]) {
  set((s) => ({ told: s.key, shown: { ...s.shown, light } }));
  updateKind((p) => ({ ...p, light: { mode: light.effect.mode, brightness: light.effect.brightness, exact: light.exact, how } }));
}

/** "Yes, that's my light": the one noted before is still on. */
export function confirmLight() {
  const { noted } = get().shown;
  if (noted) tellLight(noted, "confirmed");
}

const only = (b: KindButton): GuideAction[] => b.map((name) => ({ do: name }));

/** The next button of the step shown was pressed. */
export async function pressKind(): Promise<void> {
  const p = currentKind(get());
  if (!p || p.at === "read" || p.at === "done" || isLook(p.at)) return;
  const { at } = p;
  if (asksApart(at, p) && !p.agreed) return;
  const button = buttonsOf(at, p)[get().shown.pressed];
  if (!button || !(await ask(only(button)))) return;
  const pressed = get().shown.pressed + 1;
  set((s) => ({ shown: { ...s.shown, pressed } }));
  updateKind((now) => ({ ...now, pressed: { ...now.pressed, [at]: Math.max(pressed, now.pressed[at] ?? 0) } }));
}

/** "Didn't work": bring the light or the key back once more. */
export async function undoKind(step: KindWay): Promise<boolean> {
  const p = currentKind(get());
  const action = p && undoOf(step, p.manner);
  return !!action && (await ask(only([action]))) !== null;
}

/** The guide's macro was sent off Page Down, and nobody has seen it gone. */
export const macroUnseen = (key: string | null) => useApp.getState().keyboards.some((k) => k.trial?.key === key && !!k.macroUnseen);

/** How it came off, or didn't, as its owner saw it. Only the first command
 *  counts, as the app's pages send no other. `open`: the step is still to be
 *  tried, as it was left before anybody looked. */
export async function sawMacro(how: MacroOff, open = false): Promise<void> {
  // What was seen before the step was left says more than that it is gone now.
  updateKind((p) => ({ ...p, macroOff: how === "later" && p.macroOff && p.macroOff !== "stayed" ? p.macroOff : how }));
  if (how !== "stayed") await ask([{ do: "macro-gone" }]);
  if (how !== "first" && !open) await answerKind("macros", "failed");
}

/** What Page Down does by Keymotion's record, where no answer of the guide's
 *  has said it: the app was started again since. */
export async function readPageDown(kb: KeyboardInfo): Promise<void> {
  const led = kb.geometry?.keys.find((k) => k.hid === PAGE_DOWN)?.led;
  try {
    const { base } = await getKeymapState(kb.recordId);
    const job = base.assignments.find((a) => a.led === led)?.action;
    set({ pageDown: job && job.kind !== "default" ? job : null });
  } catch (e) {
    console.error("Page Down's job not read", e);
  }
}

/** The macro is still on its key: Page Down's own code once more, or, if that
 *  was done (`another`), another key's and then its own. */
export async function takeMacroOff(another: boolean): Promise<boolean> {
  return (await ask(only(another ? ["key-anew"] : ["macro-back"]))) !== null;
}

/** Ask the keyboard what it is, for the light noted before. */
export const askKind = () => void ask([{ do: "ask" }]);

/** The key press settings are its owner's own change, or this is another
 *  keyboard of its model: the present ones are the right ones now. It ends the
 *  stop, and the step starts over. Also with no guide open, where the backend
 *  keeps the keyboard `key` locked; whether it was done. */
export async function ownChange(key: string): Promise<boolean> {
  const mine = ++turn;
  set({ busy: "own-change", error: null, notNow: false });
  try {
    const answer = await guideStep(key, { do: "own-change" });
    const done = answer.state === "done";
    if (mine !== turn) return done;
    if (done && get().key === key) {
      set((s) => ({ stopped: null, asked: true, interrupted: null, shown: { ...NOTHING, light: s.shown.light, noted: s.shown.noted }, answer: null, now: null, nowBy: null }));
      updateKind((p) => ({ ...p, stops: [...p.stops, { step: p.at, why: "its owner changed the key press settings", reports: [] }].slice(-STOPS_MAX) }));
    } else if (answer.state === "not-now") set({ notNow: true });
    else if (!done) set({ stopped: answer });
    return done;
  } catch (error) {
    if (mine === turn) set({ error });
    return false;
  } finally {
    if (mine === turn) set({ busy: null });
  }
}

/** Take off the key colors another program left: they can't be brought back,
 *  and the painting step isn't done over them. */
export const clearKeyColors = async () => (await ask([{ do: "colors-off" }])) !== null;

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
        // The question may be on its way already, from a button before.
        if (!get().asked && get().busy) {
          await pause(200);
          continue;
        }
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

/** The keys light up for a look at what the light does afterwards. */
export async function startLook(at: KindLook): Promise<void> {
  set((s) => ({ shown: { ...s.shown, look: "lit" } }));
  const answer = await ask([{ do: LOOK_ASKS[at] }]);
  const { shown, busy, here } = get();
  // Out while they were lit is what the second one waits for: the cable itself
  // says so (`useKindGuideFollow`).
  if (shown.look !== "lit" || busy || !here) return;
  const unplugged = !answer && at === "kept" && !get().notNow && !get().error && !get().stopped;
  if (!unplugged) set((s) => ({ shown: { ...s.shown, look: !answer ? null : at === "kept" ? "again" : "ask" } }));
}

/** What its owner saw; the light from before goes back after it. */
export async function answerLook(at: KindLook, seen: LightSeen): Promise<void> {
  const { key, busy } = get();
  if (!key || busy) return;
  const mine = ++turn;
  set({ busy: LOOK_ASKS[at], error: null, notNow: false });
  try {
    const answer = await guideLightAnswer(key, LOOK_TRIAL[at], seen);
    if (mine !== turn) return;
    if (answer.state === "done") updateKind((p) => ({ ...p, looks: { ...p.looks, [at]: seen } }));
    else refused(answer);
    set((s) => ({ shown: { ...s.shown, look: null } }));
  } catch (error) {
    if (mine === turn) set({ error });
  } finally {
    if (mine === turn) set({ busy: null });
  }
}

/** "Stop now" while the live lights show: the button's own answer comes. */
export function stopShow() {
  const { key } = get();
  if (key) void endKind(key);
}

/** A look at the live light isn't over: the light from before is still to go
 *  back, also while the cable is out. */
const looking = (p: KindProgress, shown: KindShown) => isLook(p.at) && shown.look !== null && shown.look !== "again";

/** Something of the guide's is, or may be, on the keyboard. */
function changed(): boolean {
  const { shown, busy } = get();
  const p = currentKind(get());
  return !!p && (looking(p, shown) || halfway(p, shown.pressed) || (isWay(p.at) && busy !== null));
}

// ------------------------------------------------------------- the screens

/** Show `to`; what the one before left on the keyboard goes back first. A
 *  step behind the light step waits until its owner has told the light. */
export async function showKind(to: KindScreen): Promise<void> {
  const { key, here, shown } = get();
  const from = currentKind(get());
  if (key && changed() && (here || (from && looking(from, shown))) && !(await endKind(key))) return;
  turn++;
  const p = currentKind(get());
  const light = !!p && !(to === "macros" && macroUnseen(key)) && asksForLight(p, to, get().told === key);
  set((s) => ({
    shown: { ...NOTHING, light: light ? null : s.shown.light, noted: s.shown.noted },
    answer: null,
    now: null,
    nowBy: null,
    resume: light ? to : null,
    busy: null,
    error: null,
    notNow: false,
    interrupted: light ? s.interrupted : null,
  }));
  updateKind((now) => ({ ...now, at: light ? "light" : to }));
}

export const nextKind = () => {
  const p = currentKind(get());
  if (p) void showKind((p.at === "light" && get().resume) || screenAfter(p));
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
  const { key } = kb.trial;
  const stopped = get().key === key ? get().stopped : null;
  turn++;
  // First of all whether its macro is off Page Down again.
  const unseen = p.accepted && p.steps.includes("macros") && macroUnseen(key);
  const at = unseen ? "macros" : opensAt(p, way);
  const light = !unseen && asksForLight(p, at, get().told === key);
  keep(key, { ...p, at: light ? "light" : at });
  set({ open: true, key, here: true, asked: false, shown: NOTHING, answer: null, now: null, nowBy: null, resume: light ? at : null, busy: null, interrupted: null, stopped, notNow: false, error: null, closed: null });
}

/** Close the panel. `cut`: before the end, so what the guide changed goes
 *  back first. When the keyboard stops the guide at that, the panel stays and
 *  says so; when it can't be done now, the backend does it later. */
export async function closeKindGuide(cut: boolean): Promise<void> {
  const { key, here, stopped } = get();
  const inStep = changed();
  const at = currentKind(get());
  // The question is gone with the panel; the light goes back once it can.
  if (key && !here && at && looking(at, get().shown)) void endKind(key);
  const undone = !cut || !key || !here || !!stopped || !inStep || (await endKind(key));
  if (!undone && get().stopped) return;
  turn++;
  // After a stop nothing is sent any more: nothing to say about it.
  // The keyboard's next state may still be on its way with that.
  const unseen = macroUnseen(key) || (inStep && !!at && asksApart(at.at, at));
  const closed = stopped ? null : undone && here && unseen ? "macro" : !cut ? "done" : !here ? "away" : !undone ? "later" : inStep ? "undone" : "cut";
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
  // Closed, the window is only hidden: nobody sees the guide any more.
  const seen = useApp((s) => s.windowShown);
  useEffect(() => {
    // Out: a stop lasts until now (one for good is in the progress).
    if (!there && get().stopped) set({ stopped: null });
    // Nor is the light its owner told the one it has for sure.
    if (!there && !get().open) set({ told: null });
  }, [there]);
  useEffect(() => {
    const before = get();
    if (!before.open || before.here === here) return;
    turn++;
    if (!here) {
      // Out: a step that was under way starts over. The backend puts its
      // change back when the keyboard is there.
      const cut = changed();
      // Off the cable its light may be changed, over the radio too.
      const at = currentKind(before)?.at;
      // Also what the second look waits for.
      const look = at === "kept" && (before.shown.look === "lit" || before.shown.look === "ask");
      const own = at === "cable" || look;
      set((s) => ({
        here,
        told: own ? s.told : null,
        asked: false,
        busy: null,
        error: null,
        notNow: false,
        interrupted: cut && !look ? "cable" : s.interrupted,
        shown: { ...s.shown, pressed: 0, replugged: false, look: look ? "out" : null },
      }));
      return;
    }
    set({ here });
    const p = currentKind(before);
    if (!p) return;
    if (p.at === "kept" && get().shown.look === "out") {
      // Nothing is sent to it before its owner has answered.
      set((s) => ({ shown: { ...s.shown, look: "ask" } }));
      return;
    }
    if (p.at !== "cable") {
      if (!(p.at === "macros" && macroUnseen(before.key)) && asksForLight(p, p.at, before.told === before.key)) void showKind(p.at);
      return;
    }
    void ask(only(afterCable(p.manner))).then((a) => {
      if (a) set((s) => ({ shown: { ...s.shown, replugged: true } }));
    });
  }, [here]);

  useEffect(() => {
    const { key, shown } = get();
    if (seen || !key || !changed()) return;
    // What the step changed goes back now, and the step starts over.
    const mine = ++turn;
    set({ busy: null, error: null, notNow: false, interrupted: "waits", shown: { ...shown, pressed: 0, look: null } });
    void endKind(key).then((back) => {
      if (back && mine === turn) set({ interrupted: "window" });
    });
  }, [seen]);

  const at = useKindGuide((s) => currentKind(s)?.at);
  // Behind a hidden window the step is closed, so that the rest of the app can
  // use the keyboard: unless all of it was done and only its answer is
  // missing, which counts for what was done while it was open.
  const asking = useKindGuide((s) => {
    const p = currentKind(s);
    return !!p && isWay(p.at) && allPressed(p, p.at, s.shown.pressed) && !p.results[p.at];
  });
  const way = at && (isWay(at) ? at : isLook(at) ? "live" : null);
  const step = here && way && (seen || asking) ? way : null;
  useEffect(() => {
    if (!key || !there) return;
    opening = trialTry(key, step).catch((e) => console.error("guide step not opened", e));
  }, [key, there, step]);
}
