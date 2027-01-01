// The test guide ("try and open", plan Konu 4) for a keyboard on the cable
// nobody has tried Keymotion with, in any command family: a model nobody
// tried at all (the AK980 V2 PRO: its writes stay locked until a step opens
// them, app/src-tauri/src/trial.rs), or a known model on a firmware nobody
// tried (the AK980 PRO on 3.01, a 1.06 board on 1.07: no lock, the guide
// collects results). It starts with what will happen and the backup, which
// can't be skipped. This file holds its rules: the steps, when the card on
// the Overview shows, the progress kept on this computer (each keyboard's
// apart), the checks Keymotion makes itself, and the text sent to the
// developers. The store and the side panel are in lib/aaGuide.ts and
// components/TestGuide.tsx; the words for the user are in the dictionaries
// (lib/i18n).
//
// The text sent is English whatever the UI language: the developers read
// it. It goes through the report window ("Send results"), only when the
// user presses Send there.
//
// No imports: tools/aa-guide.test.mjs runs this file in Node.

/** The steps, in order. New ones go at the end: the progress kept on this
 *  computer counts them (`GuideProgress.at`). */
export const GUIDE_STEPS = ["prepare", "effect", "live", "perKey", "keymap", "macros", "screen", "clock", "restore", "settings", "moreEffects"] as const;
export type GuideStep = (typeof GUIDE_STEPS)[number];

/** The summary after the last step (`GuideProgress.at`). */
export const SUMMARY = GUIDE_STEPS.length;
/** "What will happen", before the first step (`GuideProgress.at`). */
export const INTRO = -1;
/** Screens the guide counts ("Step n of 12"): what will happen and every
 *  step; the summary isn't one. */
export const SCREENS = GUIDE_STEPS.length + 1;
/** The number a screen shows (1 for what will happen), among the
 *  keyboard's own steps. */
export function screenNumber(at: number, steps: readonly GuideStep[] = GUIDE_STEPS): number {
  const step = GUIDE_STEPS[at];
  return step ? steps.indexOf(step) + 2 : at === INTRO ? 1 : steps.length + 2;
}

/** The steps that open one way of writing on a model nobody tried
 *  (`UnlockStep` in the bindings; kb-features). */
export const UNLOCK_STEPS = ["effect", "live", "perKey", "keymap", "macros", "screen", "clock", "restore", "settings", "moreEffects"] as const;
export type UnlockingStep = (typeof UNLOCK_STEPS)[number];
export const unlocks = (s: GuideStep): s is UnlockingStep => (UNLOCK_STEPS as readonly string[]).includes(s);

/** Steps a keyboard's owner opens for themself, wherever the keyboard stands
 *  (trial.rs `OWN`): its own settings, and the makers' extra effects. Their
 *  page offers them; nothing else asks. */
export const OWN_STEPS: readonly string[] = ["settings", "moreEffects"];

/** How the ids of keyboards without a model file start: Keymotion knows
 *  only their command family (crates/kb-devices/src/family.rs `ID_PREFIX`). */
export const FAMILY_ID = "family-";
export const isFamily = (modelId: string) => modelId.startsWith(FAMILY_ID);

/** The steps for a keyboard: those of what it offers (`features`). No
 *  screen, no picture and no clock; no lights, no effects; no keys, no macros
 *  and no backup put back, which would write them (trial.rs `offered`); no
 *  model file, no lights key by key. `backups`: whether Keymotion
 *  keeps any of this keyboard (`KeyboardFacts`). Nor what owners already saw
 *  work (`proven`). `more`: its maker lists extra effects for it. */
export function stepsFor(
  modelId: string,
  features: readonly string[],
  backups: boolean,
  proven: readonly string[] = [],
  more = false,
): readonly GuideStep[] {
  const has = (f: string) => features.includes(f);
  const drawn = !isFamily(modelId);
  const offered: Record<GuideStep, boolean> = {
    prepare: true,
    effect: has("lighting"),
    live: has("lighting") && drawn,
    perKey: has("per-key-rgb") && drawn,
    keymap: has("keymap"),
    macros: has("macros"),
    screen: has("screen"),
    clock: has("clock"),
    restore: backups && has("keymap"),
    settings: has("options"),
    moreEffects: more && has("lighting"),
  };
  const steps = GUIDE_STEPS.filter((s) => offered[s] && !proven.includes(s));
  return steps.length === GUIDE_STEPS.length ? GUIDE_STEPS : steps;
}

/** A step's answer. */
export type GuideResult = "worked" | "failed" | "skipped";
/** What happened on a step that didn't work (Konu 4.4). */
export type FailedHow = "nothing" | "wrong" | "stuck" | "other";
export const FAILED_HOW: readonly FailedHow[] = ["nothing", "wrong", "stuck", "other"];
/** Answers after which the keyboard is best put back as it was. */
export const restoreAfter = (how: FailedHow | undefined) => how === "wrong" || how === "stuck";

/** What a step's "Go there" opens; the guide stays open beside it. */
export type GuideGo =
  | { page: "connection"; backups?: true; clock?: true }
  | { page: "lighting"; tab: "effects" | "per-key" }
  | { page: "music" | "keymap" | "macros" }
  | { page: "screen"; tab: "visuals" };

export const GUIDE_GO: Record<GuideStep, GuideGo | null> = {
  prepare: null,
  effect: { page: "lighting", tab: "effects" },
  live: { page: "music" },
  perKey: { page: "lighting", tab: "per-key" },
  keymap: { page: "keymap" },
  macros: { page: "macros" },
  screen: { page: "screen", tab: "visuals" },
  clock: { page: "connection", clock: true },
  restore: { page: "connection", backups: true },
  // Tried in the panel itself (components/TestGuide.tsx `SettingsStep`).
  settings: null,
  moreEffects: { page: "lighting", tab: "effects" },
};

/** A save the keyboard read back as written (`AaStatus.readBack`). */
export type SaveKind = "effect" | "perKey" | "keymap" | "macros" | "restore" | "settings";

/** What Keymotion checks itself on a step: a state of the keyboard (the
 *  backup, which can't be skipped), or a save of a kind that read back
 *  while the guide was open. Steps without one (live lighting, the screen,
 *  the clock) have nothing Keymotion could tell. */
export type GuideCheck = "backup" | SaveKind;

export const GUIDE_CHECK: Record<GuideStep, GuideCheck | null> = {
  prepare: "backup",
  effect: "effect",
  live: null,
  perKey: "perKey",
  keymap: "keymap",
  macros: "macros",
  screen: null,
  clock: null,
  restore: "restore",
  settings: "settings",
  moreEffects: null,
};

/** The longest note kept for a step. */
export const NOTE_MAX = 300;
/** "Not now" on the card: once hides it (Konu 3.1: each kind once); the
 *  mark in the pane on the left and the Connection page still offer the
 *  guide. */
export const LATER_MAX = 1;
/** The longest shared text, well under GitHub's 65,536 characters for an
 *  issue (the diagnostics report's own limit is 20,000). */
export const SHARED_MAX = 12_000;

/** The keyboard a progress belongs to: the answers are about this model
 *  on this firmware, and another firmware starts afresh. */
export interface GuideKeyboard {
  modelId: string;
  /** Its name, for the shared text ("AJAZZ AK980 V2 PRO"). */
  model: string;
  /** As the keyboard reports it ("1.29"). */
  firmware: string;
  /** Its steps, when they are not all of them (`stepsFor`). */
  steps?: readonly GuideStep[];
}

/** The steps of the keyboard `p` is about. `at` counts in `GUIDE_STEPS`
 *  whatever the keyboard. */
export const stepsOf = (p: GuideProgress): readonly GuideStep[] => p.keyboard?.steps ?? GUIDE_STEPS;
const sameSteps = (a: GuideKeyboard, b: GuideKeyboard) => (a.steps ?? GUIDE_STEPS).join() === (b.steps ?? GUIDE_STEPS).join();

/** The progress, kept on this computer (it survives a restart). */
export interface GuideProgress {
  /** The keyboard the answers were collected on; `null` before the guide
   *  met one. */
  keyboard: GuideKeyboard | null;
  /** Each answered step's result. */
  results: Partial<Record<GuideStep, GuideResult>>;
  /** Each step's note, as typed (at most `NOTE_MAX` characters). */
  notes: Partial<Record<GuideStep, string>>;
  /** What happened on each step that didn't work. */
  how: Partial<Record<GuideStep, FailedHow>>;
  /** The save checks Keymotion saw hold while the guide was open. */
  checked: Partial<Record<GuideStep, true>>;
  /** Steps something was saved on (live lights: shown) while they were open
   *  (`TrialInfo.done`), or "error" where every save ended in one
   *  (`TrialInfo.errored`): the results say so. */
  done: Partial<Record<GuideStep, true | "error">>;
  /** A key assigned in the guide was pressed and sent what it was given:
   *  Keymotion saw it arrive (`keyCame`). Absent: not seen. */
  pressed?: true;
  /** The step the guide opens at; `INTRO`: what will happen; `SUMMARY`:
   *  the summary. */
  at: number;
  /** The guide was opened at least once. */
  opened: boolean;
  /** Times the card was answered with "Not now" (once hides it; the
   *  pane on the left keeps a mark that brings it back). */
  later: number;
  /** "Don't show again" (Keymotion 1.3's invitation). */
  never: boolean;
  /** The results were sent (or copied, before 1.4). */
  shared: boolean;
}

export function emptyProgress(): GuideProgress {
  return { keyboard: null, results: {}, notes: {}, how: {}, checked: {}, done: {}, at: INTRO, opened: false, later: 0, never: false, shared: false };
}

/** `p` for the "AA" keyboard on the cable now (`kb`): the same progress
 *  while it is the same model on the same firmware (the first one met is
 *  noted). Another firmware or model starts afresh, answers, checks and
 *  the invitation's "Not now" count included: the answers were about the
 *  other one. Only "Don't show again" stays, as the user said. */
export function progressFor(p: GuideProgress, kb: GuideKeyboard): GuideProgress {
  const was = p.keyboard;
  if (was && was.modelId === kb.modelId && was.firmware === kb.firmware) {
    return was.model === kb.model && sameSteps(was, kb) ? p : { ...p, keyboard: kb };
  }
  if (!was) return { ...p, keyboard: kb };
  return { ...emptyProgress(), never: p.never, keyboard: kb };
}

const RESULTS: readonly string[] = ["worked", "failed", "skipped"];
const isStep = (s: string): s is GuideStep => (GUIDE_STEPS as readonly string[]).includes(s);

/** Progress read back from storage; anything that doesn't fit is left
 *  out (a damaged or foreign value gives a fresh start, never an error). */
export function parseProgress(raw: unknown): GuideProgress {
  const p = emptyProgress();
  if (!raw || typeof raw !== "object") return p;
  const r = raw as Record<string, unknown>;
  const entries = (v: unknown) => (v && typeof v === "object" ? Object.entries(v as Record<string, unknown>) : []);
  const kb = r.keyboard && typeof r.keyboard === "object" ? (r.keyboard as Record<string, unknown>) : null;
  if (kb && [kb.modelId, kb.model, kb.firmware].every((v) => typeof v === "string" && v)) {
    p.keyboard = { modelId: kb.modelId as string, model: kb.model as string, firmware: kb.firmware as string };
    const listed = Array.isArray(kb.steps) ? kb.steps : null;
    const steps = GUIDE_STEPS.filter((s) => listed?.includes(s));
    if (steps.length) p.keyboard.steps = steps;
  }
  for (const [k, v] of entries(r.results)) {
    if (isStep(k) && typeof v === "string" && RESULTS.includes(v)) p.results[k] = v as GuideResult;
  }
  for (const [k, v] of entries(r.notes)) {
    if (isStep(k) && typeof v === "string" && v) p.notes[k] = v.slice(0, NOTE_MAX);
  }
  for (const [k, v] of entries(r.how)) {
    if (isStep(k) && typeof v === "string" && (FAILED_HOW as readonly string[]).includes(v) && p.results[k] === "failed") {
      p.how[k] = v as FailedHow;
    }
  }
  for (const [k, v] of entries(r.checked)) {
    if (isStep(k) && v === true && GUIDE_CHECK[k]) p.checked[k] = true;
  }
  for (const [k, v] of entries(r.done)) {
    if (isStep(k) && (v === true || v === "error") && unlocks(k)) p.done[k] = v;
  }
  if (typeof r.at === "number" && Number.isInteger(r.at)) p.at = Math.min(Math.max(r.at, INTRO), SUMMARY);
  if (r.pressed === true) p.pressed = true;
  p.opened = r.opened === true;
  if (typeof r.later === "number" && Number.isInteger(r.later)) p.later = Math.min(Math.max(r.later, 0), LATER_MAX);
  p.never = r.never === true;
  p.shared = r.shared === true;
  return p;
}

// --------------------------------------------------------- each keyboard

/** Every keyboard's progress, kept on this computer: someone with two "AA"
 *  keyboards (an AK980 PRO and an AK980 V2 PRO) keeps each one's answers,
 *  and shares each one's results apart. */
export interface GuideBook {
  /** The model the guide follows: the last "AA" keyboard met on the cable;
   *  `null` before the guide met one. */
  current: string | null;
  /** Each model's progress, by model id; the one from before any keyboard
   *  was met under "". */
  byModel: Record<string, GuideProgress>;
}

const NO_MODEL = "";
/** A model id as the model files write them ("ajazz-ak980-v2-pro"). */
const MODEL_ID = /^[a-z0-9][a-z0-9.-]*$/;

const kept = (b: GuideBook, id: string): GuideProgress | undefined => (Object.hasOwn(b.byModel, id) ? b.byModel[id] : undefined);

export function emptyBook(): GuideBook {
  return { current: null, byModel: {} };
}

/** The progress the guide shows: the current model's. */
export function currentProgress(b: GuideBook): GuideProgress {
  return kept(b, b.current ?? NO_MODEL) ?? emptyProgress();
}

/** `b` with the current model's progress now `p`. */
export function withCurrent(b: GuideBook, p: GuideProgress): GuideBook {
  return { ...b, byModel: { ...b.byModel, [b.current ?? NO_MODEL]: p } };
}

/** The steps the user opened on this keyboard, as the backend has them
 *  (`TrialInfo`): not those open because owners saw them work, or because
 *  something was saved that way before, and none on a keyboard where nothing
 *  was ever locked. */
export function openedHere(
  t: { standing: string; open: readonly string[]; proven: readonly string[]; used: readonly string[] } | null | undefined,
): UnlockingStep[] {
  if (!t) return [];
  const locked = (s: UnlockingStep) => t.standing === "untested" || OWN_STEPS.includes(s);
  return UNLOCK_STEPS.filter((s) => locked(s) && t.open.includes(s) && !t.proven.includes(s) && !t.used.includes(s));
}

/** `p` with "worked" on each of `opened` it has no answer for: steps opened
 *  while only the keyboard's command family was known, under another id
 *  (trial.rs `Trials::follow`). Without them the guide would ask again, and
 *  "Skip" would lock what works. An answer that is there stays, "skipped"
 *  too. A step that didn't work is not filled in: the guide offers it again. */
function withOpened(p: GuideProgress, opened: readonly string[]): GuideProgress {
  const missing = UNLOCK_STEPS.filter((s) => opened.includes(s) && !p.results[s]);
  if (!missing.length) return p;
  return { ...p, results: { ...p.results, ...Object.fromEntries(missing.map((s) => [s, "worked"])) } };
}

/** `b` for the "AA" keyboard on the cable now (`kb`): its model's own
 *  progress (`progressFor`: another firmware starts afresh), the other
 *  models' left as they are. A model met for the first time takes the
 *  progress from before any keyboard was met, or starts afresh with
 *  "Don't show again" kept if the user answered it for another keyboard.
 *  `opened`: the steps the user opened on it (`openedHere`), which count as
 *  answered. The same `b` when nothing changed. */
export function bookFor(b: GuideBook, kb: GuideKeyboard, opened: readonly string[] = []): GuideBook {
  const own = kept(b, kb.modelId);
  const loose = kept(b, NO_MODEL);
  const byModel = { ...b.byModel };
  let p: GuideProgress;
  if (own) {
    p = progressFor(own, kb);
  } else if (loose) {
    p = progressFor(loose, kb);
    delete byModel[NO_MODEL];
  } else {
    p = { ...emptyProgress(), never: Object.values(b.byModel).some((x) => x.never), keyboard: kb };
  }
  p = withOpened(p, opened);
  if (p === own && b.current === kb.modelId) return b;
  byModel[kb.modelId] = p;
  return { current: kb.modelId, byModel };
}

/** Every keyboard's progress read back from storage. A progress kept by
 *  Keymotion 1.3 (one keyboard's) becomes that keyboard's. Anything that
 *  doesn't fit is left out: a progress not under its own keyboard's model,
 *  a damaged value (a fresh start, never an error). */
export function parseBook(raw: unknown): GuideBook {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return emptyBook();
  const r = raw as Record<string, unknown>;
  if (!("byModel" in r)) {
    const p = parseProgress(raw);
    const id = p.keyboard?.modelId ?? NO_MODEL;
    if (id !== NO_MODEL && !MODEL_ID.test(id)) return emptyBook();
    return { current: p.keyboard ? id : null, byModel: { [id]: p } };
  }
  const book = emptyBook();
  const all = r.byModel && typeof r.byModel === "object" ? Object.entries(r.byModel as Record<string, unknown>) : [];
  for (const [id, v] of all) {
    const p = parseProgress(v);
    const fits = id === NO_MODEL ? p.keyboard === null : MODEL_ID.test(id) && p.keyboard?.modelId === id;
    if (fits) book.byModel[id] = p;
  }
  if (typeof r.current === "string" && r.current !== NO_MODEL && kept(book, r.current)) book.current = r.current;
  return book;
}

// ------------------------------------------------------------ invitation

/** What `guideOffered` looks at (`KeyboardInfo`). */
export interface GuideKeyboardInfo {
  connection: string;
  /** Set for a keyboard on the cable nobody tried yet, or on a firmware
   *  nobody tried (`TrialInfo`). */
  trial?: { standing: string; proven?: readonly string[] } | null;
}

/** Steps that write keys, and those of `OWN_STEPS`: their pages say
 *  themselves that they wait. */
const KEY_STEPS: readonly string[] = ["keymap", "macros", "restore", ...OWN_STEPS];

/** Only keys are left to try: lights, screen and clock work as on any
 *  keyboard, so nothing on the Overview asks for a test. */
export function onlyKeysLeft(p: GuideProgress, kb: GuideKeyboardInfo | null | undefined): boolean {
  return !!kb?.trial?.proven?.length && stepsOf(p).every((s) => s === "prepare" || KEY_STEPS.includes(s));
}

/** The keyboards the guide is for: on the cable, a model nobody tried
 *  Keymotion with (card C) or a known one on a firmware nobody tried
 *  (card B), in any command family. A keyboard tried in this project (the
 *  AK980 PRO on 1.06) never sees it. */
export function guideOffered(kb: GuideKeyboardInfo | null | undefined): boolean {
  if (!kb || kb.connection !== "usb") return false;
  return kb.trial?.standing === "untested" || kb.trial?.standing === "new-firmware";
}

/** The guide has something for the keyboard: one it is for, or a known one
 *  with a step of `OWN_STEPS`. That one is asked nothing; the step's page
 *  opens the guide. */
export function guideFollows(kb: GuideKeyboardInfo | null | undefined): boolean {
  return kb?.connection === "usb" && !!kb.trial;
}

/** Card C: a model nobody tried, whose writes stay locked until tried. */
export function untested(kb: GuideKeyboardInfo | null | undefined): boolean {
  return guideOffered(kb) && kb?.trial?.standing === "untested";
}

/** What the card looks at besides the progress. */
export interface InviteFacts {
  /** The keyboard the UI shows is one the guide is for (`guideOffered`). */
  aaOnCable: boolean;
  /** Keymotion can write to it (read, sane, backed up). */
  writable: boolean;
  /** "Not now" was answered since it was connected. */
  laterNow: boolean;
  /** The guide is open. */
  guideOpen: boolean;
}

/** The card on the Overview (B or C) shows: for a keyboard the guide is
 *  for that Keymotion can read and write to, until "Not now", the guide
 *  answered all through or the results sent, and not while the guide is
 *  open. */
export function inviteShown(p: GuideProgress, f: InviteFacts): boolean {
  if (!f.aaOnCable || !f.writable || f.laterNow || f.guideOpen) return false;
  return !p.shared && !p.never && p.later < LATER_MAX && unanswered(p);
}

/** Steps worth asking about on their own are left: not those of
 *  `OWN_STEPS`. */
const unanswered = (p: GuideProgress) => stepsOf(p).some((s) => !OWN_STEPS.includes(s) && !p.results[s]);

/** The mark in the pane on the left: the card was put away with "Not now"
 *  and the guide isn't done; clicking it brings the card back. */
export function markShown(p: GuideProgress, offered: boolean): boolean {
  return offered && !p.shared && (p.later >= LATER_MAX || p.never) && unanswered(p);
}

/** The card again, as the mark asks. */
export function withCardBack(p: GuideProgress): GuideProgress {
  return { ...p, later: 0, never: false };
}

/** After "Not now": the count goes up; whether it is the last time. */
export function answeredLater(p: GuideProgress): { progress: GuideProgress; last: boolean } {
  const later = Math.min(p.later + 1, LATER_MAX);
  return { progress: { ...p, later }, last: later >= LATER_MAX };
}

// --------------------------------------------------------------- progress

/** Steps answered so far. */
export function answered(p: GuideProgress): number {
  return stepsOf(p).filter((s) => p.results[s]).length;
}

/** Steps whose answer is "didn't work". */
export function failedSteps(p: GuideProgress): number {
  return stepsOf(p).filter((s) => p.results[s] === "failed").length;
}

/** What the Connection page says about the guide. */
export type GuideState = "new" | "partial" | "done" | "shared";

export function guideState(p: GuideProgress): GuideState {
  const n = answered(p);
  if (n === stepsOf(p).length) return p.shared ? "shared" : "done";
  return n === 0 ? "new" : "partial";
}

/** Whether "Worked" can be chosen on `step`: after something was saved on it
 *  (live lights: shown) since it was opened, `seen` being the step that is
 *  true of. A save that ended in an error counts: the keyboard may have done
 *  it all the same, and the results say what the answer followed. An answer already there can stay. The backend refuses it before
 *  (device.rs `may_have_worked`): answers open the same way of writing on
 *  other owners' keyboards, and one without a save says nothing. "Didn't
 *  work" and "Skip" need none. Steps that open no way of writing ask for
 *  nothing. The rule is the same in every family's guide. */
export function mayHaveWorked(step: GuideStep, seen: string | null | undefined, result: GuideResult | null): boolean {
  return !unlocks(step) || seen === step || result === "worked";
}

/** Steps whose page shows a choice before it is on the keyboard. */
const CHOSEN_FIRST: readonly GuideStep[] = ["effect", "perKey", "moreEffects"];

/** "Didn't work", or "Nothing happened", on a step nothing was saved on
 *  (`seen` as for `mayHaveWorked`): an effect or a color that was only
 *  chosen changes nothing on the keyboard, where some makers' programs save
 *  on the click. Two owners of an AULA NOVA75 told us so (reports 86, 109).
 *  No answer then; the step says what is missing. The backend refuses
 *  "Nothing happened" too. What else went wrong always counts. */
export function onlyChosen(step: GuideStep, seen: string | null | undefined, how?: FailedHow): boolean {
  return CHOSEN_FIRST.includes(step) && seen !== step && (how === undefined || how === "nothing");
}

/** Whether `step` had its save before it was opened now (in an earlier
 *  session, or before another step): it takes another one, and "first" would
 *  sound as if the earlier one was lost. */
export function savedBefore(p: GuideProgress, step: GuideStep): boolean {
  return p.done[step] === true && (CHOSEN_FIRST.includes(step) || step === "keymap" || step === "macros");
}

/** The backend took no answer: nothing was saved on the step
 *  (device.rs `trial_answer`). */
export function refusedAnswer(e: unknown): boolean {
  return /nothing was saved on this step yet|has not tried this keyboard's own settings/.test(String(e));
}

/** `p` once something was saved on `step`, or a save ended in an error; the
 *  same `p` when it says so already. */
export function withDone(p: GuideProgress, step: GuideStep, how: true | "error" = true): GuideProgress {
  return p.done[step] === true || p.done[step] === how ? p : { ...p, done: { ...p.done, [step]: how } };
}

/** `p` with `step` answered (what happened, for "didn't work"). */
export function withResult(p: GuideProgress, step: GuideStep, result: GuideResult, how?: FailedHow): GuideProgress {
  const kept = { ...p.how };
  if (result === "failed" && how) kept[step] = how;
  else delete kept[step];
  return { ...p, results: { ...p.results, [step]: result }, how: kept };
}

/** `p` without `step`'s answer. */
export function withoutResult(p: GuideProgress, step: GuideStep): GuideProgress {
  const results = { ...p.results };
  const how = { ...p.how };
  delete results[step];
  delete how[step];
  return { ...p, results, how };
}

/** `p` with `step`'s note (cut to `NOTE_MAX`; an empty one is none). */
export function withNote(p: GuideProgress, step: GuideStep, note: string): GuideProgress {
  const notes = { ...p.notes };
  const text = note.slice(0, NOTE_MAX);
  if (text.trim()) notes[step] = text;
  else delete notes[step];
  return { ...p, notes };
}

/** Where "Next step" goes: the next step, or the summary after the last;
 *  `null` while the step has no answer ("Choose a result first"). What will
 *  happen leads to the backup; the backup goes on only once it holds
 *  (`backupDone`), and needs no answer. */
export function nextAt(p: GuideProgress, backupDone = false): number | null {
  if (p.at === INTRO) return 0;
  const step = GUIDE_STEPS[p.at];
  if (!step) return null;
  if (step === "prepare") return backupDone ? after(p, p.at) : null;
  return p.results[step] ? after(p, p.at) : null;
}

/** The keyboard's step after `at`, or the summary. */
export function after(p: GuideProgress, at: number): number {
  const steps = stepsOf(p);
  const next = GUIDE_STEPS.findIndex((s, i) => i > at && steps.includes(s));
  return next < 0 ? SUMMARY : next;
}

/** Where "Back" goes from `at`: the keyboard's step before it, or what
 *  will happen. */
export function before(p: GuideProgress, at: number): number {
  const steps = stepsOf(p);
  return GUIDE_STEPS.findLastIndex((s, i) => i < at && steps.includes(s));
}

/** The steps that opened their way of writing ("Worked") on `p`. */
export function workedUnlocks(p: GuideProgress): UnlockingStep[] {
  return UNLOCK_STEPS.filter((s) => p.results[s] === "worked");
}

/** Where the guide opens: what will happen the first time, the summary
 *  once every step is answered (its Back leads to the steps), else where
 *  it was left. */
export function openAt(p: GuideProgress): number {
  const steps = stepsOf(p);
  if (answered(p) === steps.length) return SUMMARY;
  if (!p.opened) return INTRO;
  const step = GUIDE_STEPS[p.at];
  if (p.at >= SUMMARY || (step && !steps.includes(step))) {
    return Math.max(0, GUIDE_STEPS.findIndex((s) => steps.includes(s) && !p.results[s]));
  }
  return p.at;
}

// ------------------------------------------------------------------ checks

/** What Keymotion knows about the keyboard now (`AaStatus`); `null`
 *  without an "AA" keyboard on the cable. */
export interface CheckFacts {
  /** Its backup exists (an "AA" keyboard's from its first connection; the
   *  app's backup file saved from the guide otherwise) and it takes writes. */
  backup: boolean;
  /** It was read, passed the check and takes writes. */
  writable: boolean;
  /** Unix ms of the last save of each kind that read back as written. */
  readBack: Partial<Record<SaveKind, number | null>>;
}

/** Whether `check` holds now: the keyboard's state, or a save of its kind
 *  that read back at `sinceMs` or later (the guide opened). */
export function checkHolds(check: GuideCheck, f: CheckFacts | null, sinceMs: number): boolean {
  if (!f) return false;
  if (check === "backup") return f.backup && f.writable;
  const at = f.readBack[check];
  return typeof at === "number" && at >= sinceMs;
}

/** The steps whose save check holds now and isn't noted yet (the state
 *  checks are shown as they are, never noted). */
export function newlyChecked(p: GuideProgress, f: CheckFacts | null, sinceMs: number): GuideStep[] {
  return GUIDE_STEPS.filter((s) => {
    const c = GUIDE_CHECK[s];
    return c !== null && c !== "backup" && !p.checked[s] && checkHolds(c, f, sinceMs);
  });
}

/** The tick on a step: a state check while it holds, a save check once
 *  it was seen. Never one that didn't happen. */
export function checkShown(p: GuideProgress, step: GuideStep, f: CheckFacts | null): boolean {
  const c = GUIDE_CHECK[step];
  if (c === null) return false;
  if (c === "backup") return checkHolds(c, f, 0);
  return p.checked[step] === true;
}

// --------------------------------------------------- a key, tried for real

/** A saved assignment the guide can see for itself: an ordinary key,
 *  without modifiers, on a key that sends another one of its own. */
export interface TriedKey {
  layer: "base" | "fn";
  led: number;
  /** HID usage the key sends by itself. */
  own: number;
  /** HID usage it was given. */
  gets: number;
}

type SavedLayer = Record<number, { kind: string; code?: number; modifiers?: number }>;
type SavedLayers = Record<"base" | "fn", SavedLayer>;

/** The assignments of `now` that `before` (what the keyboard had when the
 *  step came up) didn't have, and that a key press can show. */
export function keysToTry(before: SavedLayers | null, now: SavedLayers | null, keys: readonly { led: number; hid: number }[]): TriedKey[] {
  if (!now) return [];
  const own = new Map(keys.map((k) => [k.led, k.hid]));
  return (["base", "fn"] as const).flatMap((layer) =>
    Object.entries(now[layer]).flatMap(([id, a]) => {
      const led = Number(id);
      const was = before?.[layer][led];
      const hid = own.get(led);
      if (a.kind !== "key" || !a.code || a.modifiers || hid === undefined || hid === a.code) return [];
      if (was?.kind === "key" && was.code === a.code && !was.modifiers) return [];
      return [{ layer, led, own: hid, gets: a.code }];
    }),
  );
}

/** What a key press says about `tries`: the new key arrived, or the key
 *  still sends its own. A key in the Fn layer sends its own without Fn. */
export function keyCame(tries: readonly TriedKey[], hid: number): { kind: "new" | "own"; key: TriedKey } | null {
  const given = tries.find((k) => k.gets === hid);
  if (given) return { kind: "new", key: given };
  const same = tries.find((k) => k.own === hid);
  return same ? { kind: "own", key: same } : null;
}

// ------------------------------------------------------------- shared text

const STEP_NAME: Record<GuideStep, string> = {
  prepare: "Backup",
  effect: "Lighting effect",
  live: "Live lighting",
  perKey: "Per-key color",
  keymap: "Key mapping",
  macros: "Macros",
  screen: "Screen (optional)",
  clock: "Clock",
  restore: "Restore",
  settings: "Keyboard settings (sleep, key response)",
  moreEffects: "The maker's extra lighting effects",
};

const HOW_TEXT: Record<FailedHow, string> = {
  nothing: "nothing happened",
  wrong: "something else happened",
  stuck: "the keyboard stopped responding",
  other: "something else",
};

const CHECK_TEXT: Record<GuideCheck, string> = {
  backup: "the keyboard's backup exists and the keyboard takes writes",
  effect: "an effect save read back as written",
  perKey: "a per-key color save read back as written",
  keymap: "a key mapping save read back as written",
  macros: "a macro save read back as written",
  restore: "a restore read back as written",
  settings: "the keyboard's own settings read back as written",
};

const RESULT_TEXT: Record<GuideResult, string> = { worked: "worked", failed: "didn't work", skipped: "skipped" };

/** The parts of the diagnostics report (app/src-tauri/src/diagnostics.rs)
 *  the shared text takes: the app and Windows versions, the kind of
 *  processor and the "AA" keyboard section, nothing else (not the log, not the data files). */
export function reportParts(report: string): { app: string | null; windows: string | null; processor: string | null; aa: string[]; keyboards: string[] } {
  const lines = report.split(/\r?\n/);
  const value = (prefix: string) => lines.find((l) => l.startsWith(prefix))?.slice(prefix.length).trim() || null;
  const aa: string[] = [];
  const start = lines.indexOf('"AA" keyboard:');
  if (start >= 0) {
    for (const line of lines.slice(start + 1)) {
      if (!line.startsWith("  ")) break;
      aa.push(line);
    }
  }
  const keyboards: string[] = [];
  const kbStart = lines.indexOf("Keyboards:");
  if (kbStart >= 0) {
    for (const line of lines.slice(kbStart + 1)) {
      if (!line.startsWith("  ")) break;
      keyboards.push(line);
    }
  }
  return { app: value("App version: "), windows: value("Windows: "), processor: value("Processor: "), aa, keyboards };
}

/** The keyboard form's required question (.github/ISSUE_TEMPLATE/
 *  keyboard.yml), its box for the text, and the answer that fits the
 *  results, word for word: GitHub fills in only the form's text fields
 *  from the address, so the panel tells the user which answer to pick. */
export const FORM_QUESTION = "What happens when you plug it in with Keymotion open?";
export const FORM_DETAILS = "Keyboard details";
export const FORM_WORKS = "Keymotion finds it, and everything I tried works";
export const FORM_FAILS = "Keymotion finds it, but something doesn't work (say what below)";

export function formAnswer(p: GuideProgress): string {
  return failedSteps(p) > 0 ? FORM_FAILS : FORM_WORKS;
}

/** The GitHub form's title and model for the shared results. */
export function guideIssue(model: string, firmware: string | null): { title: string; model: string } {
  const name = firmware ? `${model} firmware ${firmware}` : model;
  return { title: `[Keyboard] ${name} — test guide`, model: name };
}

/** How the "AA" section of a development build with the simulator names it
 *  (app/src-tauri/src/aa.rs `AaDriver::diagnostics`). */
export const SIMULATED = "simulated keyboard";

/** One line of a note: its line breaks as spaces. */
const oneLine = (s: string) => s.replace(/\s+/g, " ").trim().slice(0, NOTE_MAX);

/** What the shared text is made of. */
export interface ShareInput {
  /** The keyboard on the cable now, when the progress names none. */
  model: string;
  firmware: string | null;
  progress: GuideProgress;
  /** The tick each step shows (`checkShown`). */
  checks: Partial<Record<GuideStep, boolean>>;
  /** The diagnostics report; only `reportParts` of it go in. */
  report: string;
  /** Where the keyboard stands (`TrialInfo.standing`) and the ways of
   *  writing open on it now; absent: not on the cable. */
  trial?: { standing: string; open: readonly string[] } | null;
}

/** The model and firmware the shared results are about: those the answers
 *  were collected on. */
export function sharedKeyboard(p: GuideProgress, model: string, firmware: string | null): { model: string; firmware: string | null } {
  return p.keyboard ? { model: p.keyboard.model, firmware: p.keyboard.firmware } : { model, firmware };
}

/** The text the user shares: each step's result, note and Keymotion's own
 *  check, the app and Windows versions and the "AA" keyboard section of
 *  the diagnostics report (which never holds macro contents), the
 *  simulated keyboard of a development build said at the top. English,
 *  at most `SHARED_MAX` characters. */
export function sharedText(i: ShareInput): string {
  const { app, windows, processor, aa, keyboards } = reportParts(i.report);
  const kb = sharedKeyboard(i.progress, i.model, i.firmware);
  const out = [`Keymotion test guide: ${kb.model}, firmware ${kb.firmware ?? "unknown"}`];
  if (aa.some((l) => l.includes(SIMULATED))) out.push("(simulated keyboard)");
  const family = !!i.progress.keyboard && isFamily(i.progress.keyboard.modelId);
  if (i.trial) {
    const standing = family
      ? "a keyboard without a model file, known by its command family"
      : i.trial.standing === "untested"
        ? "a model nobody had tried"
        : i.trial.standing === "verified"
          ? "a known keyboard with a step of its owner's own"
          : "a firmware nobody had tried";
    out.push(`Standing: ${standing}. Open on this computer: ${i.trial.open.length ? i.trial.open.join(", ") : "nothing yet"}.`);
  }
  out.push("");
  stepsOf(i.progress).forEach((step, n) => {
    const result = i.progress.results[step];
    const how = result === "failed" ? i.progress.how[step] : undefined;
    let line = `${n + 1}. ${family && step === "prepare" ? "Other programs closed" : STEP_NAME[step]}: ${result ? RESULT_TEXT[result] : "not answered"}${how ? ` (${HOW_TEXT[how]})` : ""}.`;
    if (unlocks(step) && (result === "worked" || result === "failed")) {
      const [yes, no] = step === "live" ? ["Lights were shown on this step.", "No lights seen on this step."] : ["Saved on this step.", "No save seen on this step."];
      const saved = i.progress.done[step];
      line += ` ${saved === "error" ? "A save on this step ended in an error." : saved ? yes : no}`;
      if (saved === "error" && result === "worked") line += " It worked all the same, its owner says.";
    }
    const check = GUIDE_CHECK[step];
    if (check && i.checks[step] && !(family && check === "backup")) line += ` Checked by Keymotion: ${CHECK_TEXT[check]}.`;
    if (step === "keymap" && i.progress.pressed) line += " Seen by Keymotion: the key sent what was saved on it.";
    const note = oneLine(i.progress.notes[step] ?? "");
    if (note) line += ` Note: ${note}`;
    out.push(line);
  });
  out.push("", `App version: ${app ?? "unknown"}`, `Windows: ${windows ?? "unknown"}`, `Processor: ${processor ?? "unknown"}`, "");
  if (aa.length) out.push('"AA" keyboard:', ...aa);
  else out.push("Keyboards:", ...(keyboards.length ? keyboards : ["  not connected when this text was made"]));
  const text = out.join("\n") + "\n";
  return text.length > SHARED_MAX ? `${text.slice(0, SHARED_MAX - 40)}\n[… ${text.length - SHARED_MAX + 40} characters left out]\n` : text;
}

/** Whether words can be typed on a keyboard with these keys: not on a number
 *  pad. */
export const typesWords = (keys: readonly { id: string }[] | undefined): boolean => !keys?.length || keys.some((k) => k.id === "a");

/** The key the per-key colour and the key mapping steps try things on, by its
 *  label, where it isn't the usual one: Esc, and F12 (or Caps Lock, "caps",
 *  which has a sentence of its own). Small keyboards lack them. `null`: the
 *  usual one, as for a keyboard whose keys aren't known. */
export function guideKey(step: GuideStep, keys: readonly { id: string; label: string }[] | undefined): string | null {
  if (!keys?.length || (step !== "perKey" && step !== "keymap")) return null;
  const has = (id: string) => keys.find((k) => k.id === id);
  if (step === "perKey") return has("esc") ? null : keys[0]!.label;
  if (has("f12")) return null;
  return has("caps") ? "caps" : (has("backspace") ?? keys.at(-1)!).label;
}
