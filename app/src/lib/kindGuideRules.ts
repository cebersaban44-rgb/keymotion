// The test guide for the kinds of keyboard nobody of this project has
// (`KeyboardFacts.guideActs`: Shinetek's and SparkLink's): what it shows, in
// which order, and what each button asks of the backend (guide.rs). Pure, so
// that tools/kind-guide.test.mjs can go through every kind.
//
// The other guide (lib/aaGuideRules.ts) opens a page and waits for a save.
// This one does one small thing at a time itself, because nobody has seen
// any of it work: first what may go wrong, which its owner has to accept,
// then a question, then the smallest change, its way back, and so on. What
// one owner saw opens nothing for others, so everybody goes through it.

import type { GuideAction } from "../bindings/GuideAction";
import type { GuideAnswer } from "../bindings/GuideAnswer";
import type { GuideLight } from "../bindings/GuideLight";
import type { Unread } from "../bindings/Unread";

/** The ways of writing it can open (`UnlockStep`). */
export const KIND_WAYS = ["effect", "live", "perKey", "keymap", "macros"] as const;
export type KindWay = (typeof KIND_WAYS)[number];
export type KindStep = "ask" | "light" | "backup" | "cable" | KindWay;
/** What the panel shows: `read` comes before the steps, `done` after. */
export type KindScreen = "read" | KindStep | "done";

export const isWay = (s: string): s is KindWay => (KIND_WAYS as readonly string[]).includes(s);

/** What a keyboard's steps depend on (`KeyboardInfo`). */
export interface KindBoard {
  modelName: string;
  firmware: string | null;
  oneColor: boolean;
  features: readonly string[];
  facts: { backups: boolean; reportsItself: boolean; liveLights: boolean };
}

/** How the three kinds differ on the page:
 *  `reads`: it tells all it holds, so there is a backup, and its effects have
 *  numbers and no names; `colors`: it tells next to nothing; `oneColor`: it
 *  tells nothing, and its light has one colour. */
export type KindManner = "reads" | "colors" | "oneColor";

export const mannerOf = (kb: KindBoard): KindManner => (kb.facts.backups ? "reads" : kb.oneColor ? "oneColor" : "colors");

/** The steps of a keyboard, in order. Painting comes last where it is only
 *  done on a keyboard without painted keys. */
export function kindSteps(kb: KindBoard): KindStep[] {
  const has = (f: string) => kb.features.includes(f);
  const offered: Record<KindWay, boolean> = {
    effect: has("lighting"),
    live: has("lighting") && has("per-key-rgb") && kb.facts.liveLights,
    perKey: has("per-key-rgb"),
    keymap: has("keymap"),
    macros: has("macros"),
  };
  const ways: KindWay[] = kb.facts.backups ? ["keymap", "macros", "live", "perKey"] : ["live", "perKey", "keymap", "macros"];
  const steps: KindStep[] = [];
  if (kb.facts.reportsItself) steps.push("ask");
  steps.push(kb.facts.backups ? "backup" : "light");
  if (offered.effect) steps.push("effect");
  steps.push("cable");
  return [...steps, ...ways.filter((w) => offered[w])];
}

// ----------------------------------------------------------- the questions

export type KindQuestion = "painted" | "keys" | "broken";
export const KIND_ANSWERS = ["no", "yes", "unknown"] as const;
export type KindAnswer = (typeof KIND_ANSWERS)[number];

/** What is asked before the steps: what the guide could not put back. */
export function questionsOf(steps: readonly KindStep[]): KindQuestion[] {
  const all: [KindQuestion, boolean][] = [
    ["painted", steps.includes("perKey")],
    ["keys", steps.includes("keymap")],
    ["broken", true],
  ];
  return all.filter(([, asked]) => asked).map(([q]) => q);
}

// ------------------------------------------------------------- the buttons

/** What the page asks of the backend, by name. `old-light` carries the light
 *  its owner picked, and is not behind a button of these. */
export type KindDo = Exclude<GuideAction["do"], "old-light">;

/** One button of a step: what it asks for, one after the other. The next is
 *  asked for only when the one before is done. */
export type KindButton = readonly KindDo[];

/** The buttons of a step, in the order they are pressed: each undoes or goes
 *  on from the one before. `light` listens and the cable step waits; neither
 *  has one. */
export function buttonsOf(step: KindStep, manner: KindManner): readonly KindButton[] {
  const reads = manner === "reads";
  switch (step) {
    case "ask":
      return [["ask"]];
    case "backup":
      return [["backup"]];
    case "light":
    case "cable":
      return [];
    case "effect":
      // The smallest change goes first. One colour: nobody knows how bright
      // the light is, so a steady one comes before it is made dimmer.
      if (reads) return [["light-same", "light-dimmer"], ["light-other"], ["light-back", "compare"]];
      if (manner === "oneColor") return [["light-steady"], ["light-dimmer"], ["light-back"]];
      return [["light-dimmer"], ["light-steady"], ["light-back"]];
    case "live":
      return [["live-show"]];
    case "perKey":
      return [["paint-esc"], [reads ? "paint-back" : "light-back"]];
    case "keymap":
      return [["key-change"], ["key-back"]];
    case "macros":
      return [["macro-put"], ["macro-back"]];
  }
}

/** What brings a step's change back once more, after "Didn't work". */
export function undoOf(step: KindWay, manner: KindManner): KindDo | null {
  // Only the guide's own macro is taken out, however often it is asked for.
  if (step === "macros") return manner === "reads" ? "macro-back" : null;
  if (step === "keymap") return "key-back";
  return step === "perKey" && manner === "reads" ? "paint-back" : "light-back";
}

/** What the page does by itself once the cable is back in. */
export const afterCable = (manner: KindManner): KindButton => (manner === "reads" ? ["ask", "after-replug"] : ["ask"]);

// ------------------------------------------------------------ the progress

export const KIND_RESULTS = ["worked", "failed", "skipped"] as const;
export type KindResult = (typeof KIND_RESULTS)[number];

/** Which light showed after the cable was out and in again. `stayed`: it
 *  never went out (a battery), which says nothing. */
export const KIND_CABLE = ["same", "other", "stayed"] as const;
export type KindCable = (typeof KIND_CABLE)[number];

/** An answer that stopped the guide, for the text its owner may send. */
export interface KindStop {
  step: KindScreen;
  why: string;
  reports: string[];
}

/** One keyboard's progress, by `TrialInfo.key` (model and firmware). */
export interface KindProgress {
  model: string;
  firmware: string | null;
  steps: KindStep[];
  manner: KindManner;
  questions: Partial<Record<KindQuestion, KindAnswer>>;
  /** What of its owner's it can't be asked for (`GuideAnswer.unread`), as it
   *  last said; missing before that. */
  unread?: Unread[];
  /** What may go wrong was read and accepted. */
  accepted: boolean;
  at: KindScreen;
  results: Partial<Record<KindWay, KindResult>>;
  cable?: KindCable;
  /** Whether the drawing it described looks like it. */
  drawing?: "yes" | "no";
  stops: KindStop[];
  /** The guide stopped for good on it (`GuideLock`), and why. */
  closed?: string;
  /** "Not now" on the card. */
  later: boolean;
  shared: boolean;
}

/** The longest list of stops kept: the last ones. */
export const STOPS_MAX = 5;

export function freshKind(kb: KindBoard): KindProgress {
  return {
    model: kb.modelName,
    firmware: kb.firmware,
    steps: kindSteps(kb),
    manner: mannerOf(kb),
    questions: {},
    accepted: false,
    at: "read",
    results: {},
    stops: [],
    later: false,
    shared: false,
  };
}

/** `p` for the keyboard as it is now: a newer Keymotion may offer other
 *  steps on it. A step that is gone is not where the guide opens. */
export function followKind(p: KindProgress, kb: KindBoard): KindProgress {
  const steps = kindSteps(kb);
  const manner = mannerOf(kb);
  if (steps.join() === p.steps.join() && manner === p.manner && p.model === kb.modelName) return p;
  const at = p.at === "read" || p.at === "done" || steps.includes(p.at) ? p.at : "read";
  return { ...p, steps, manner, model: kb.modelName, at };
}

const record = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const oneOf = <T extends string>(list: readonly T[], v: unknown): T | undefined => list.find((x) => x === v);
const STEPS: readonly KindStep[] = ["ask", "light", "backup", "cable", ...KIND_WAYS];

/** Every keyboard's progress read back from storage; what doesn't fit is
 *  left out (a fresh start, never an error). */
export function parseKinds(raw: unknown): Record<string, KindProgress> {
  const out: Record<string, KindProgress> = {};
  for (const [key, v] of Object.entries(record(raw))) {
    const r = record(v);
    const steps = Array.isArray(r.steps) ? r.steps.filter((s): s is KindStep => STEPS.includes(s as KindStep)) : [];
    const manner = oneOf(["reads", "colors", "oneColor"] as const, r.manner);
    if (typeof r.model !== "string" || !steps.length || !manner) continue;
    const questions: KindProgress["questions"] = {};
    for (const q of ["painted", "keys", "broken"] as const) {
      const a = oneOf(KIND_ANSWERS, record(r.questions)[q]);
      if (a) questions[q] = a;
    }
    const results: KindProgress["results"] = {};
    for (const w of KIND_WAYS) {
      const a = oneOf(KIND_RESULTS, record(r.results)[w]);
      if (a) results[w] = a;
    }
    const screens: readonly KindScreen[] = ["read", "done", ...STEPS];
    const stops = (Array.isArray(r.stops) ? r.stops : []).map(record).flatMap((s): KindStop[] => {
      const step = oneOf(screens, s.step);
      const reports = Array.isArray(s.reports) ? s.reports.filter((x): x is string => typeof x === "string") : [];
      return step && typeof s.why === "string" ? [{ step, why: s.why, reports }] : [];
    });
    const accepted = r.accepted === true;
    const p: KindProgress = {
      model: r.model,
      firmware: typeof r.firmware === "string" ? r.firmware : null,
      steps,
      manner,
      questions,
      accepted,
      at: (accepted && oneOf<KindScreen>(["read", "done", ...steps], r.at)) || "read",
      results,
      stops: stops.slice(-STOPS_MAX),
      later: r.later === true,
      shared: r.shared === true,
    };
    if (Array.isArray(r.unread)) p.unread = UNREAD.filter((u) => (r.unread as unknown[]).includes(u));
    const cable = oneOf(KIND_CABLE, r.cable);
    const drawing = oneOf(["yes", "no"] as const, r.drawing);
    if (cable) p.cable = cable;
    if (drawing) p.drawing = drawing;
    if (typeof r.closed === "string") p.closed = r.closed;
    out[key] = p;
  }
  return out;
}

export const screensOf = (p: KindProgress): KindScreen[] => ["read", ...p.steps, "done"];

/** "Step n of m": what may go wrong is the first. */
export function countOf(p: KindProgress): { n: number; count: number } {
  return { n: screensOf(p).indexOf(p.at) + 1, count: p.steps.length + 1 };
}

export function screenAfter(p: KindProgress): KindScreen {
  const all = screensOf(p);
  return all[all.indexOf(p.at) + 1] ?? "done";
}

export function screenBefore(p: KindProgress): KindScreen {
  const all = screensOf(p);
  return all[Math.max(0, all.indexOf(p.at) - 1)]!;
}

const UNREAD: readonly Unread[] = ["light", "colors", "keys"];

/** Whether the keyboard can't be asked for its owner's `what`: a step that
 *  changes it can't bring it back, and says so before its button is pressed.
 *  Taken for so of a keyboard that hasn't answered yet and has no backup. */
export const unreadOf = (p: KindProgress, what: Unread) => (p.unread ? p.unread.includes(what) : p.manner !== "reads");

/** Painting would replace colours its owner has (or may have) put there. */
export const paintedBefore = (p: KindProgress) => p.questions.painted === "yes" || p.questions.painted === "unknown";

/** What happened on the screen that is shown (not kept). */
export interface KindShown {
  /** Buttons pressed and done. */
  pressed: number;
  /** The light the guide goes back to, once it is known. */
  light: GuideLight | null;
  /** The cable was out and is in again. */
  replugged: boolean;
}

/** Whether "Next" can be pressed; `asked`: it answered on this connection. A
 *  drawing that isn't the keyboard's ends it: what Keymotion takes for a key
 *  may be another one. */
export function canGoOn(p: KindProgress, shown: KindShown, asked: boolean): boolean {
  switch (p.at) {
    case "read":
      return p.accepted && questionsOf(p.steps).every((q) => p.questions[q]);
    case "ask":
      return asked;
    case "light":
      return shown.light !== null;
    case "backup":
      return p.drawing === "yes";
    case "cable":
      return p.cable !== undefined;
    case "done":
      return false;
    default:
      return p.results[p.at] !== undefined;
  }
}

/** Whether a step may be answered: every button of it was pressed. "Skip"
 *  needs none. */
export const allPressed = (p: KindProgress, step: KindWay, pressed: number) => pressed >= buttonsOf(step, p.manner).length;

/** Something of the step shown is on the keyboard now, and its way back is
 *  still to come. */
export const halfway = (p: KindProgress, pressed: number) => isWay(p.at) && pressed > 0 && !allPressed(p, p.at, pressed);

export function withKindStop(p: KindProgress, a: GuideAnswer): KindProgress {
  const why = a.why ?? "unknown";
  const next: KindProgress = { ...p, stops: [...p.stops, { step: p.at, why, reports: a.reports ?? [] }].slice(-STOPS_MAX) };
  return a.locked === "forGood" ? { ...next, closed: why } : next;
}

/** The card shows: the guide was not begun, and the card not put away. */
export const kindInvites = (p: KindProgress) => !p.later && !p.accepted && !p.closed;

/** The mark in the pane on the left: the card was put away. */
export const kindMarked = (p: KindProgress) => p.later && !p.accepted && !p.closed;

export type KindState = "new" | "partial" | "done" | "closed";

export function kindState(p: KindProgress): KindState {
  if (p.closed) return "closed";
  if (!p.accepted) return "new";
  return p.steps.every((s) => !isWay(s) || p.results[s]) ? "done" : "partial";
}

/** Where the guide opens: at `way` (a locked page's) once the steps that
 *  come before the others are behind, else where it was left. */
export function opensAt(p: KindProgress, way?: string): KindScreen {
  if (!p.accepted) return "read";
  const free = p.steps.slice(p.steps.indexOf("cable") + 1);
  return way && isWay(way) && p.cable && free.includes(way) ? way : p.at;
}

// ---------------------------------------------------------------- the text

const WAY_TEXT: Record<KindWay, string> = {
  effect: "Lighting effects",
  live: "Live lights",
  perKey: "Per-key colors",
  keymap: "Key mapping",
  macros: "Macros",
};
const QUESTION_TEXT: Record<KindQuestion, string> = {
  painted: "Own key colors before",
  keys: "Keys changed with AJAZZ's program before",
  broken: "A key that didn't work before",
};
const CABLE_TEXT: Record<KindCable, string> = {
  same: "the same light after the cable was out",
  other: "another light after the cable was out",
  stayed: "the light stayed on without the cable",
};

/** The longest text shared. */
export const KIND_TEXT_MAX = 12_000;

/** What its owner may send: each answer, each stop with what the keyboard
 *  said, and the diagnostics. English. */
export function kindText(p: KindProgress, open: readonly string[], report: string): string {
  const out = [
    `Keymotion test guide, new kind of keyboard: ${p.model}, firmware ${p.firmware ?? "unknown"}`,
    `Open on this computer: ${open.length ? open.join(", ") : "nothing yet"}.`,
    "",
    ...questionsOf(p.steps).map((q) => `${QUESTION_TEXT[q]}: ${p.questions[q] ?? "not answered"}.`),
  ];
  if (p.drawing) out.push(`Drawing looks like the keyboard: ${p.drawing}.`);
  if (p.cable) out.push(`Cable: ${CABLE_TEXT[p.cable]}.`);
  for (const s of p.steps) if (isWay(s)) out.push(`${WAY_TEXT[s]}: ${p.results[s] ?? "not answered"}.`);
  for (const s of p.stops) out.push(`Stopped at ${s.step}: ${s.why}.`, ...s.reports.map((r) => `  ${r}`));
  const text = [...out, "", report.trim(), ""].join("\n");
  return text.length > KIND_TEXT_MAX ? `${text.slice(0, KIND_TEXT_MAX - 40)}\n[… ${text.length - KIND_TEXT_MAX + 40} characters left out]\n` : text;
}
