// The test guide for a keyboard on the cable nobody tried Keymotion with,
// or on a firmware nobody tried (rules: lib/aaGuideRules.ts; the panel, the
// cards and the Connection page's entry: components/TestGuide.tsx). Here:
// its store, kept on this computer, and what follows the keyboard while the
// app runs.
//
// - The progress (answers, notes, the checks seen, the invitation's
//   answers) is in the webview's local storage, as the UI's other
//   preferences: it survives a restart, never leaves the computer and is
//   shared only when the user copies the results. Each keyboard model has
//   its own, about one firmware: another firmware starts afresh, another
//   model keeps its own (`bookFor`).
// - The panel stays open beside every page: "Go there" opens a page, the
//   guide waits at the side.
// - The guide writes nothing to the keyboard. It only opens the pages that
//   do, and the user saves there. On a model nobody tried, the step it
//   shows opens that way of writing for the session (the backend's lock,
//   trial.rs), and "Worked" keeps it open on this computer.

import { useEffect } from "react";
import { create } from "zustand";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { aaStatusOf } from "./aa";
import type { UnlockStep } from "../bindings/UnlockStep";
import {
  answeredLater,
  bookFor,
  currentProgress,
  isFamily,
  stepsFor,
  stepsOf,
  emptyBook,
  OWN_STEPS,
  after,
  guideFollows,
  guideOffered,
  inviteShown,
  newlyChecked,
  onlyKeysLeft,
  openAt,
  openedHere,
  parseBook,
  unlocks,
  untested,
  workedUnlocks,
  withCardBack,
  withCurrent,
  withNote,
  withResult,
  GUIDE_STEPS,
  type CheckFacts,
  type FailedHow,
  type GuideBook,
  type GuideGo,
  type GuideProgress,
  type GuideResult,
  type GuideStep,
} from "./aaGuideRules";
import { confirmFirmware, exportBackup as backupExport, trialAnswer, trialBringIn, trialTry, tryKeyboardSettings } from "./ipc";
import { useKeymap } from "./keymap";
import { useLighting } from "./lighting";
import { focusRank, useActiveKeyboard, useApp } from "./store";
import { focusWhenFree } from "./focus";
import { actingKeyboard, openKindGuide, useKindGuide } from "./kindGuide";

/** Every keyboard's progress (`GuideBook`). */
const KEY = "ks.aaGuide.v2";
/** Keymotion 1.3's, one keyboard's progress: read into the book while
 *  there is none yet, and left as it is (for a 1.3 installed again). */
const KEY_V1 = "ks.aaGuide.v1";

function load(): GuideBook {
  try {
    const raw = localStorage.getItem(KEY) ?? localStorage.getItem(KEY_V1);
    return raw ? parseBook(JSON.parse(raw)) : emptyBook();
  } catch {
    return emptyBook();
  }
}

function persist(book: GuideBook) {
  try {
    localStorage.setItem(KEY, JSON.stringify(book));
  } catch {
    /* storage unavailable: the progress lasts until the app closes */
  }
}

const loaded = load();

/** What the guide set of the keyboard's own settings. */
export interface SettingsTried {
  minutes: number | null;
  level: number;
  read: boolean;
}

interface GuideStore {
  /** Every keyboard's progress. */
  book: GuideBook;
  /** The progress of the keyboard the guide follows (`book.current`). */
  progress: GuideProgress;
  /** The panel is open. */
  open: boolean;
  /** When it opened: only saves from then on are its own checks. */
  openedAtMs: number;
  /** "Not now" was answered since the keyboard was connected. */
  laterNow: boolean;
  /** What the guide says for a moment after it closes: finished, or cut
   *  short (Cancel), with the steps that worked. */
  closedNotice: { kind: "done" | "cut"; opened: number } | null;
  /** Bumped when "Open the guide" is clicked while it is open: the panel
   *  draws the eye to itself. */
  attention: number;
  /** A keyboard without a backup of its own (the "04 xx" family): the
   *  app's backup file was saved from the guide in this session. */
  backupFile: string | null;
  /** The guide's try of the keyboard's own settings: the sleep time it set,
   *  in minutes, or `null` for the key response (`level`); `read`: read back
   *  from the keyboard. Kept while the keyboard is off the cable,
   *  where the sleep time shows. `key`: whose they are. */
  settingsTry: (SettingsTried & { key: string }) | null;
  /** The step a page opened the guide for: after the backup it comes first,
   *  before those the user didn't ask about. */
  goal: UnlockStep | null;
}

export const useGuide = create<GuideStore>(() => ({
  book: loaded,
  progress: currentProgress(loaded),
  open: false,
  openedAtMs: 0,
  laterNow: false,
  closedNotice: null,
  attention: 0,
  backupFile: null,
  settingsTry: null,
  goal: null,
}));

/** Keep and show `book` (and `more` of the store with it). */
function setBook(book: GuideBook, more?: Partial<GuideStore>) {
  persist(book);
  useGuide.setState({ ...more, book, progress: currentProgress(book) });
}

/** Change the progress of the keyboard the guide follows. */
function update(change: (p: GuideProgress) => GuideProgress) {
  const { book, progress } = useGuide.getState();
  setBook(withCurrent(book, change(progress)));
}

/** Open the panel where the guide was left (the summary once every step
 *  is answered); at `step`, a locked page's way of writing, once the
 *  backup is behind (it can't be skipped). */
// The control that opened the guide: focus goes back there when it closes.
let opener: HTMLElement | null = null;

export function openGuide(step?: UnlockStep) {
  // A kind of keyboard nobody of the project has: its own guide.
  const acting = actingKeyboard();
  if (acting) return openKindGuide(acting, step);
  if (useGuide.getState().open) {
    useGuide.setState((s) => ({ attention: s.attention + 1 }));
    return;
  }
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  update((p) => {
    const known = step && stepsOf(p).includes(step);
    const at = known && p.results.prepare === "worked" ? GUIDE_STEPS.indexOf(step) : openAt(p);
    return { ...p, opened: true, at };
  });
  useGuide.setState({ open: true, openedAtMs: Date.now(), closedNotice: null, goal: step ?? null });
}

/** The step after the backup: the one the guide was opened for, once. */
export function afterBackup(p: GuideProgress, at: number): number {
  const goal = useGuide.getState().goal;
  useGuide.setState({ goal: null });
  return goal && stepsOf(p).includes(goal) ? GUIDE_STEPS.indexOf(goal) : after(p, at);
}

/** Close the panel; the progress stays. `cut`: Cancel before the end
 *  (else Close after the summary); either way the guide says for a moment
 *  what stays open. */
export function closeGuide(cut: boolean) {
  const opened = workedUnlocks(useGuide.getState().progress).length;
  useGuide.setState({ open: false, closedNotice: { kind: cut ? "cut" : "done", opened } });
  focusWhenFree(opener);
  opener = null;
}

/** Past the backup, the steps begin: the user chose to try this firmware,
 *  so saving asks no "untested firmware" question while they do (the
 *  backend's lock still holds each way of writing on a model nobody
 *  tried). */
export function beginSteps() {
  const kb = [...useApp.getState().keyboards].sort((a, b) => focusRank(a) - focusRank(b))[0] ?? null;
  if (kb?.trial && kb.firmware) confirmFirmware(kb.firmware).catch((e) => console.error("firmware not confirmed", e));
}

/** The trial key of the keyboard the answers are about, when it is the
 *  one on the cable now (`TrialInfo.key`). */
function trialKey(): string | null {
  const kb = [...useApp.getState().keyboards].sort((a, b) => focusRank(a) - focusRank(b))[0] ?? null;
  const p = useGuide.getState().progress.keyboard;
  if (!kb?.trial || !p) return null;
  return kb.trial.key === `${p.modelId}@${p.firmware}` ? kb.trial.key : null;
}

/** The trial key of the keyboard the answers are about, while it is off the
 *  cable for its sleep time to be seen. */
function keyOffTheCable(): string | null {
  return settingsTryOf(useGuide.getState()) ? followed(useGuide.getState()) : null;
}

/** The trial key of the keyboard the guide follows. */
const followed = ({ progress: { keyboard: p } }: GuideStore) => (p ? `${p.modelId}@${p.firmware}` : null);

/** The try of its own settings, when it is of the keyboard the guide
 *  follows (and not of one that was on the cable before it). */
export const settingsTryOf = (s: GuideStore) => (s.settingsTry && s.settingsTry.key === followed(s) ? s.settingsTry : null);

/** Try the keyboard's own settings: the backend puts aside what was last
 *  saved and writes a value the user can tell, `minutes` of sleep or the
 *  slowest key response. It goes back when the step is answered or left. */
export async function trySettings(set: SettingsTried): Promise<void> {
  const key = trialKey();
  await tryKeyboardSettings();
  useGuide.setState({ settingsTry: key ? { key, ...set } : null });
}

/** `step`'s answer. A step that opens a way of writing also tells the
 *  backend: "Worked" keeps it open on a model nobody tried, anything else
 *  locks it again; the answer is counted while usage data is on. */
export function answerStep(step: GuideStep, result: GuideResult, how?: FailedHow) {
  update((p) => withResult(p, step, result, how));
  const key = trialKey() ?? (step === "settings" ? keyOffTheCable() : null);
  if (key && unlocks(step)) {
    const answer = result === "failed" ? { result: "failed" as const, how: how ?? "other" } : { result };
    trialAnswer(key, step as UnlockStep, answer).catch((e) => console.error("guide answer not kept", e));
  }
}

/** "Restore the backup" after a step that went wrong: on a model nobody
 *  tried, restoring is opened for the session first (the safety net comes
 *  before the lock), then the backups are shown. */
export function restoreFromGuide() {
  const key = trialKey();
  const go = () => goThere({ page: "connection", backups: true });
  if (key) trialTry(key, "restore").then(go, (e) => {
    console.error("restore not opened", e);
    go();
  });
  else go();
}

/** Save the app's backup file before the steps, for a keyboard that keeps
 *  no backup of its own. */
export async function saveGuideBackup(): Promise<string> {
  const d = new Date();
  const stamp = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const r = await backupExport(false, `keymotion-before-test-guide-${stamp}`);
  useGuide.setState({ backupFile: r.file });
  return r.file;
}

/** The mark in the pane on the left: bring the card back on the Overview. */
export function cardBack() {
  update(withCardBack);
  useGuide.setState({ laterNow: false });
  useApp.getState().setPage("overview");
}

/** An assigned key was pressed and sent what it was given. */
export function markPressed() {
  if (!useGuide.getState().progress.pressed) update((p) => ({ ...p, pressed: true }));
}

export function noteStep(step: GuideStep, note: string) {
  update((p) => withNote(p, step, note));
}

/** Show step `at` (`SUMMARY`: the summary). */
export function showStep(at: number) {
  update((p) => ({ ...p, at }));
}

/** "Not now" on the invitation; whether it was the last time it shows. */
export function inviteLater(): boolean {
  const { book, progress: now } = useGuide.getState();
  const { progress, last } = answeredLater(now);
  setBook(withCurrent(book, progress), { laterNow: true });
  return last;
}

/** "Don't show again" (Keymotion 1.3's invitation; kept for its tests). */
export function inviteNever() {
  update((p) => ({ ...p, never: true }));
}

/** The results were copied: the invitation never shows again. */
export function markShared() {
  update((p) => ({ ...p, shared: true }));
}

/** Open the page a step's "Go there" names; the panel stays open. */
export function goThere(go: GuideGo) {
  const app = useApp.getState();
  if (go.page === "lighting") {
    useLighting.getState().setTab(go.tab);
    app.setPage("lighting");
  } else if (go.page === "screen") {
    app.openScreen(go.tab);
  } else {
    // The page opens on the layer it was left on. The guide's steps are
    // about keys pressed on their own: an owner whose page was still on the
    // Fn layer saved there, pressed the key without Fn and saw nothing.
    if (go.page === "keymap") useKeymap.getState().setLayer("base");
    app.setPage(go.page);
  }
  if (go.page === "connection" && go.backups) scrollWhenShown("[data-keyboard-backups]");
  if (go.page === "connection" && go.clock) scrollWhenShown("[data-clock]");
}

/** Scroll `selector` into view once the page that holds it has drawn (a
 *  page change fades the old one out first). */
function scrollWhenShown(selector: string) {
  let tries = 0;
  const look = () => {
    const el = document.querySelector(selector);
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (el) el.scrollIntoView({ block: "start", behavior: reduced ? "auto" : "smooth" });
    else if (++tries < 20) window.setTimeout(look, 100);
  };
  window.setTimeout(look, 250);
}

/** What the guide's checks look at, from the keyboard the UI shows. One
 *  Keymotion keeps backups of has its own and reports each save read back;
 *  another has the app's backup file saved from the guide, and no read-back;
 *  without a model file, nothing of it needs one
 *  (`stepsFor`). */
export function checkFacts(kb: KeyboardInfo | null | undefined): CheckFacts | null {
  if (!kb || kb.connection !== "usb") return null;
  const s = kb.facts.readWhenOpened ? aaStatusOf(kb) : undefined;
  if (s === null) return null;
  const own = kb.facts.backups ? !!s?.backup : isFamily(kb.modelId) || useGuide.getState().backupFile !== null;
  return { backup: own, writable: canWrite(kb), readBack: s?.readBack ?? {} };
}

/** Whether Keymotion can write to `kb` now, as far as its family and, once
 *  it is read, the keyboard itself say. */
const canWrite = (kb: KeyboardInfo) => kb.facts.writable && (!kb.facts.readWhenOpened || aaStatusOf(kb)?.readOnly === null);

/** A keyboard the guide is for, and whether Keymotion can write to it. */
function writableAa(kb: KeyboardInfo | null): { aaOnCable: boolean; writable: boolean } {
  const aaOnCable = guideOffered(kb);
  return { aaOnCable, writable: aaOnCable && !!kb && canWrite(kb) };
}

/** Whether the invitation shows on the Overview now. */
export function useGuideInvite(): boolean {
  const kb = useActiveKeyboard();
  const progress = useGuide((s) => s.progress);
  const laterNow = useGuide((s) => s.laterNow);
  const guideOpen = useGuide((s) => s.open);
  return !kb?.facts.guideActs && !onlyKeysLeft(progress, kb) && inviteShown(progress, { ...writableAa(kb), laterNow, guideOpen });
}

/** The panel's width (components/TestGuide.tsx), and where a notice in the
 *  window's bottom or top right corner goes meanwhile: left of the panel,
 *  never over its buttons. */
export const GUIDE_WIDTH = "w-[340px]";

export function useCornerRight(): string {
  return useGuideOpen() ? "right-[364px]" : "right-6";
}

/** Whether either guide is open beside the page. */
export function useGuideOpen(): boolean {
  const kinds = useKindGuide((s) => s.open);
  return useGuide((s) => s.open) || kinds;
}

/** The 1.4.0 beta's guide answers "Worked" on a model nobody had tried:
 *  brought in once as unlocks (plan Konu 4.11). */
const BROUGHT_IN = "ks.aaGuide.broughtIn";

function bringInBeta(kb: KeyboardInfo) {
  if (!untested(kb) || !kb.trial) return;
  try {
    const done = new Set<string>(JSON.parse(localStorage.getItem(BROUGHT_IN) ?? "[]"));
    if (done.has(kb.trial.key)) return;
    const p = useGuide.getState().book.byModel[kb.modelId];
    const fits = p?.keyboard && `${p.keyboard.modelId}@${p.keyboard.firmware}` === kb.trial.key;
    const steps = fits ? GUIDE_STEPS.filter((s) => unlocks(s) && p.results[s] === "worked") : [];
    const key = kb.trial.key;
    trialBringIn(key, steps as UnlockStep[]).then(
      () => {
        done.add(key);
        localStorage.setItem(BROUGHT_IN, JSON.stringify([...done]));
      },
      (e) => console.error("beta answers not brought in", e),
    );
  } catch {
    /* storage unavailable: tried again next start */
  }
}

/** For the whole session (App): the progress follows the keyboard on the
 *  cable the guide is for (its model's own; another firmware starts
 *  afresh), "Not now" lasts until the keyboard is connected again, while
 *  the panel is open the saves that read back are noted as its checks, and
 *  on a model nobody tried the step it shows is open for the session. */
export function useGuideFollow() {
  const kb = useActiveKeyboard();
  const on = guideFollows(kb) && !kb?.facts.guideActs ? kb : null;
  const onCable = on !== null;
  useEffect(() => {
    if (!onCable && useGuide.getState().laterNow) useGuide.setState({ laterNow: false });
  }, [onCable]);
  const modelId = on?.modelId ?? null;
  const model = on?.modelName ?? null;
  const firmware = on?.firmware?.trim() ?? "";
  const features = on?.features.join() ?? "";
  const proven = on?.trial?.proven.join() ?? "";
  const opened = openedHere(on?.trial).join();
  const backups = !!on?.facts.backups;
  const more = !!on?.moreEffects.length;
  useEffect(() => {
    if (!modelId || !model || !firmware) return;
    const now = useGuide.getState().book;
    const own = stepsFor(modelId, features.split(","), backups, proven.split(","), more);
    const steps = own === GUIDE_STEPS ? {} : { steps: own };
    const next = bookFor(now, { modelId, model, firmware, ...steps }, opened.split(","));
    if (next !== now) setBook(next);
  }, [modelId, model, firmware, features, backups, proven, more, opened]);
  const open = useGuide((s) => s.open);
  const since = useGuide((s) => s.openedAtMs);
  const trialKeyNow = on?.trial?.key ?? null;
  const isUntested = untested(on);
  useEffect(() => {
    if (on && trialKeyNow) bringInBeta(on);
    // Once per keyboard and firmware.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trialKeyNow]);
  const at = useGuide((s) => s.progress.at);
  const shownStep = open ? GUIDE_STEPS[at] : undefined;
  const locked = isUntested || (!!shownStep && OWN_STEPS.includes(shownStep));
  const trying = locked && trialKeyNow && shownStep && unlocks(shownStep) ? shownStep : null;
  const waits = isUntested || more || (on?.features.includes("options") ?? false);
  useEffect(() => {
    if (!trialKeyNow || !waits) return;
    trialTry(trialKeyNow, trying as UnlockStep | null).catch((e) => console.error("guide step not opened", e));
  }, [trialKeyNow, waits, trying]);
  const facts = checkFacts(kb);
  const key = JSON.stringify(facts?.readBack ?? null);
  useEffect(() => {
    if (!open) return;
    const seen = newlyChecked(useGuide.getState().progress, checkFacts(kb), since);
    if (seen.length) update((p) => ({ ...p, checked: { ...p.checked, ...Object.fromEntries(seen.map((s) => [s, true])) } }));
    // The read-back times are what changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, since, key]);
}
