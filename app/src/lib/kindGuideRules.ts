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
import type { LightSeen } from "../bindings/LightSeen";
import type { LightTrial } from "../bindings/LightTrial";
import type { Unread } from "../bindings/Unread";

/** The ways of writing it can open (`UnlockStep`). */
export const KIND_WAYS = ["effect", "live", "perKey", "keymap", "macros"] as const;
export type KindWay = (typeof KIND_WAYS)[number];
export type KindStep = "ask" | "light" | "backup" | "cable" | KindWay;
/** What the panel shows: `read` comes before the steps, `done` after. */
export type KindScreen = "read" | KindStep | KindLook | "done";

/** Two looks at a live light, behind the live step where that worked: whether
 *  the keyboard's own light comes back by itself, and whether it is still there
 *  after the keyboard was off. They open nothing and make the lights that come
 *  by themselves cheaper, so they are extras, and not among the steps. */
export const KIND_LOOKS = ["alone", "kept"] as const;
export type KindLook = (typeof KIND_LOOKS)[number];
export const isLook = (s: string): s is KindLook => (KIND_LOOKS as readonly string[]).includes(s);
export const LOOK_ASKS = { alone: "live-alone", kept: "live-unplug" } as const satisfies Record<KindLook, KindDo>;
export const LOOK_TRIAL = { alone: "returns", kept: "kept" } as const satisfies Record<KindLook, LightTrial>;
const SEEN: readonly LightSeen[] = ["yes", "no", "unsure", "lit"];

export const isWay = (s: string): s is KindWay => (KIND_WAYS as readonly string[]).includes(s);

/** What a keyboard's steps depend on (`KeyboardInfo`). */
export interface KindBoard {
  modelName: string;
  firmware: string | null;
  oneColor: boolean;
  features: readonly string[];
  facts: { backups: boolean; reportsItself: boolean; liveLights: boolean; tellsFirmware: boolean };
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

/** Nobody knows how the light to go back to really looks: its owner picked it
 *  from a list, which has each effect at full brightness. */
export const pickedLight = (p: Pick<KindProgress, "manner" | "light">) => p.manner !== "reads" && !p.light?.exact;

/** The buttons of a step, in the order they are pressed: each undoes or goes
 *  on from the one before. `light` listens and the cable step waits; neither
 *  has one. */
export function buttonsOf(step: KindStep, p: Pick<KindProgress, "manner" | "light">): readonly KindButton[] {
  const reads = p.manner === "reads";
  switch (step) {
    case "ask":
      return [["ask"]];
    case "backup":
      return [["backup"]];
    case "light":
    case "cable":
      return [];
    case "effect":
      // The smallest change goes first. Where nobody knows how bright the
      // light is, one level less of it could as well be brighter: a steady
      // one comes before, and that is made dimmer.
      if (reads) return [["light-same", "light-dimmer"], ["light-other"], ["light-back", "compare"]];
      if (pickedLight(p)) return [["light-steady"], ["light-dimmer"], ["light-back"]];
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
export function undoOf(step: KindWay, manner: KindManner): KindDo {
  // Only the guide's own macro is taken off, however often it is asked for.
  if (step === "macros") return "macro-back";
  if (step === "keymap") return "key-back";
  return step === "perKey" && manner === "reads" ? "paint-back" : "light-back";
}

export const MACRO_OFF = ["first", "second", "other", "stayed", "later"] as const;
export type MacroOff = (typeof MACRO_OFF)[number];
const MACRO_TEXT: Record<MacroOff, string> = {
  first: "gone after the first command",
  second: "gone after the second command only",
  other: "gone the other way only (another key's code, then its own)",
  stayed: "not gone, whatever was sent",
  later: "gone, nobody saw after which command",
};

/** The macro goes onto Page Down itself, in the place of what was there, and
 *  nobody has seen it come off on a keyboard: the step asks its owner once
 *  more, and has Page Down pressed again afterwards. SparkLink's has places
 *  for macros, and reads back that it is gone. */
export const asksApart = (step: KindScreen, p: Pick<KindProgress, "manner">) => step === "macros" && p.manner !== "reads";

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
  /** The macro step was accepted by itself ([`asksApart`]). */
  agreed?: boolean;
  /** How the macro came off Page Down: after the first command, the second,
   *  the other way, or not; `later`: it was seen gone, and not after which.
   *  Missing: nobody saw it. */
  macroOff?: MacroOff;
  /** The light the guide goes back to, for the page and the text: its number
   *  and level, and whether they are the keyboard's own words (`exact`) or
   *  what its owner picked from a list. */
  light?: { mode: number; brightness: number; exact: boolean; how: "heard" | "picked" | "confirmed" };
  /** The most buttons pressed on a step. */
  pressed: Partial<Record<KindStep, number>>;
  /** The risks that were accepted ([`KIND_RISKS`]). */
  risks: number;
  results: Partial<Record<KindWay, KindResult>>;
  cable?: KindCable;
  /** Whether the drawing it described looks like it. */
  drawing?: "yes" | "no";
  /** What its owner saw at the two looks. */
  looks?: Partial<Record<KindLook, LightSeen>>;
  stops: KindStop[];
  /** "Not now" on the card. */
  later: boolean;
  shared: boolean;
}

/** Goes up when the first page says more of what may go wrong: whoever
 *  accepted less is asked again. */
export const KIND_RISKS = 1;

/** The longest list of stops kept: the last ones. */
export const STOPS_MAX = 5;

export function freshKind(kb: KindBoard): KindProgress {
  return {
    model: kb.modelName,
    // The number its USB descriptor gives isn't it where it tells its own:
    // that comes with its first answer (kindGuide.ts `heard`).
    firmware: kb.facts.tellsFirmware ? null : kb.firmware,
    steps: kindSteps(kb),
    manner: mannerOf(kb),
    questions: {},
    accepted: false,
    at: "read",
    pressed: {},
    risks: KIND_RISKS,
    results: {},
    stops: [],
    later: false,
    shared: false,
  };
}

/** `p` for the keyboard as it is now: a newer Keymotion may offer other
 *  steps on it. A step that is gone is not where the guide opens, and with one
 *  more, or another risk, the first page is asked about again. */
export function followKind(p: KindProgress, kb: KindBoard): KindProgress {
  const steps = kindSteps(kb);
  const manner = mannerOf(kb);
  const more = p.risks !== KIND_RISKS || steps.some((s) => !p.steps.includes(s));
  if (!more && steps.join() === p.steps.join() && manner === p.manner && p.model === kb.modelName) return p;
  const at = !more && screensOf({ ...p, steps }).includes(p.at) ? p.at : "read";
  return { ...p, steps, manner, model: kb.modelName, at, accepted: p.accepted && !more, risks: KIND_RISKS };
}

/** What worked is not open any more, none of it: the keyboard's firmware was
 *  updated, or this computer's answers were cleared. Then the guide asks
 *  again, from the beginning. */
export const answersGone = (p: KindProgress, open: readonly string[]) => open.length === 0 && Object.values(p.results).includes("worked");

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
    const pressed: KindProgress["pressed"] = {};
    for (const s of STEPS) {
      const n = record(r.pressed)[s];
      if (typeof n === "number" && n > 0) pressed[s] = n;
    }
    const screens: readonly KindScreen[] = ["read", "done", ...STEPS, ...KIND_LOOKS];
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
      at: (accepted && oneOf<KindScreen>(["read", "done", ...steps, ...(steps.includes("live") && results.live === "worked" ? KIND_LOOKS : [])], r.at)) || "read",
      pressed,
      risks: typeof r.risks === "number" ? r.risks : 0,
      results,
      stops: stops.slice(-STOPS_MAX),
      later: r.later === true,
      shared: r.shared === true,
    };
    if (Array.isArray(r.unread)) p.unread = UNREAD.filter((u) => (r.unread as unknown[]).includes(u));
    if (r.agreed === true) p.agreed = true;
    if (MACRO_OFF.some((m) => m === r.macroOff)) p.macroOff = r.macroOff as MacroOff;
    const l = record(r.light);
    const how = oneOf(["heard", "picked", "confirmed"] as const, l.how);
    if (how && typeof l.mode === "number" && typeof l.brightness === "number") p.light = { mode: l.mode, brightness: l.brightness, exact: l.exact === true, how };
    const cable = oneOf(KIND_CABLE, r.cable);
    const drawing = oneOf(["yes", "no"] as const, r.drawing);
    if (cable) p.cable = cable;
    if (drawing) p.drawing = drawing;
    const [alone, kept] = KIND_LOOKS.map((w) => oneOf(SEEN, record(r.looks)[w]));
    if (alone || kept) p.looks = { ...(alone && { alone }), ...(kept && { kept }) };
    out[key] = p;
  }
  return out;
}

export const screensOf = (p: KindProgress): KindScreen[] => ["read", ...p.steps.flatMap((s): KindScreen[] => (s === "live" && p.results.live === "worked" ? [s, ...KIND_LOOKS] : [s])), "done"];

/** "Step n of m": what may go wrong is the first. The two looks belong to the
 *  live step. */
export function countOf(p: KindProgress): { n: number; count: number } {
  const all: KindScreen[] = ["read", ...p.steps, "done"];
  return { n: all.indexOf(isLook(p.at) ? "live" : p.at) + 1, count: p.steps.length + 1 };
}

export function screenAfter(p: KindProgress): KindScreen {
  const all = screensOf(p);
  return all[all.indexOf(p.at) + 1] ?? "done";
}

export function screenBefore(p: KindProgress): KindScreen {
  const all = screensOf(p);
  return all[Math.max(0, all.indexOf(p.at) - 1)]!;
}

const UNREAD: readonly Unread[] = ["light", "colors", "keys", "all-keys"];

/** Whether the keyboard can't be asked for its owner's `what`: a step that
 *  changes it can't bring it back, and says so before its button is pressed.
 *  Taken for so of a keyboard that hasn't answered yet and has no backup. */
export const unreadOf = (p: KindProgress, what: Unread) => (p.unread ? p.unread.includes(what) : p.manner !== "reads");

/** Its changed keys go only together, and the first change of the guide's takes
 *  everything else with it. Before it has answered: the board of one colour. */
export const allKeysGo = (p: KindProgress) => (p.unread ? p.unread.includes("all-keys") : p.manner === "oneColor");

/** Its owner has, or may have, given keys other jobs in another program. */
export const keysChangedBefore = (p: KindProgress) => p.questions.keys === "yes" || p.questions.keys === "unknown";

/** Painting would replace colours its owner has (or may have) put there. */
export const paintedBefore = (p: KindProgress) => p.questions.painted === "yes" || p.questions.painted === "unknown";

/** What happened on the screen that is shown (not kept). */
export interface KindShown {
  /** Buttons pressed and done. */
  pressed: number;
  /** The light the guide goes back to, once its owner told it or the
   *  keyboard did. */
  light: GuideLight | null;
  /** The one Keymotion noted down before, for its owner to confirm: another
   *  one may have been chosen on the keyboard since. */
  noted: GuideLight | null;
  /** The cable was out and is in again. */
  replugged: boolean;
  /** Where a look at the live light is: its keys are lit, the cable is out,
   *  its owner is asked what they saw (the light from before goes back only
   *  then), or nothing came of it (`again`). */
  look: "lit" | "out" | "ask" | "again" | null;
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
    case "alone":
    case "kept":
      return true;
    default:
      return p.results[p.at] !== undefined;
  }
}

/** Whether a step may be answered: every button of it was pressed. "Skip"
 *  needs none. */
export const allPressed = (p: KindProgress, step: KindWay, pressed: number) => pressed >= buttonsOf(step, p).length;

/** Something of the step shown is on the keyboard now, and its way back is
 *  still to come. */
export const halfway = (p: KindProgress, pressed: number) => isWay(p.at) && pressed > 0 && !allPressed(p, p.at, pressed);

export function withKindStop(p: KindProgress, a: GuideAnswer): KindProgress {
  const why = a.why ?? "unknown";
  return { ...p, stops: [...p.stops, { step: p.at, why, reports: a.reports ?? [] }].slice(-STOPS_MAX) };
}

/** What a stop says that stays changed on the keyboard (`GuideAnswer.stays`),
 *  once each. */
export function staysText(steps: readonly string[] | undefined): ("kg.stays.light" | "kg.stays.esc" | "kg.stays.key" | "kg.stays.macro")[] {
  const names = { effect: "kg.stays.light", live: "kg.stays.light", perKey: "kg.stays.esc", keymap: "kg.stays.key", macros: "kg.stays.macro" } as const;
  return [...new Set((steps ?? []).flatMap((s) => (s in names ? [names[s as keyof typeof names]] : [])))];
}

/** The card shows: the guide was not begun or is not finished, and the card
 *  not put away. */
export const kindInvites = (p: KindProgress) => !p.later && kindState(p) !== "done";

/** The mark in the pane on the left: the card was put away. */
export const kindMarked = (p: KindProgress) => p.later && kindState(p) !== "done";

export type KindState = "new" | "partial" | "done";

export function kindState(p: KindProgress): KindState {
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

/** Whether its owner has to say first which light is on: the guide opens
 *  behind that step, and nothing was said since the app started (`told`).
 *  What was noted then may not be the light any more. */
export const asksForLight = (p: KindProgress, at: KindScreen, told: boolean) => !told && at !== "done" && p.steps.includes("light") && screensOf(p).indexOf(at) > screensOf(p).indexOf("light");

/** The keys of the guide's macro, "keymotion" (guide.rs). A macro sends keys
 *  and not letters: on a Russian layout they type something else. */
const MACRO_KEYS = [..."KEYMOTION"].map((c) => `Key${c}`);

/** `code` came after `before` (the keys so far): the keys to remember, and
 *  whether the macro's are all there, one after the other. */
export function macroKeys(before: readonly string[], code: string): { keys: string[]; all: boolean } {
  const keys = [...before, code].slice(-MACRO_KEYS.length);
  return { keys, all: keys.join() === MACRO_KEYS.join() };
}

/** The keyboards whose manual names the keys that change the light (Fn + \)
 *  and bring the factory settings back (Fn + Space): AJAZZ's for the AK820
 *  MAX. By `TrialInfo.key`. Of the others nobody here knows. */
export const keysInManual = (key: string | null) => key?.split("@")[0] === "ajazz-ak820-max";

/** What of its owner's is still to go back on the keyboard
 *  (`KeyboardInfo.putBackWaits`): said where the guide is, as it can take
 *  days. A keyboard that tells its light keeps one chosen meanwhile. */
export function waitingText(p: KindProgress, steps: readonly string[] | undefined, profile?: number, replug?: boolean) {
  const light = steps?.some((s) => s === "effect" || s === "live" || s === "perKey");
  const out: ("kg.waits.light" | "kg.waits.light.tells" | "kg.waits.key" | "kg.waits.macro" | "kg.waits.profile" | "kg.waits.switch" | "kg.cable.body")[] = [];
  if (light) out.push(unreadOf(p, "light") ? "kg.waits.light" : "kg.waits.light.tells");
  // The guide's own macro is on Page Down, or another key's code is. A
  // keyboard that reads back says itself when its macro is gone.
  if (steps?.includes("macros") && p.manner !== "reads") out.push("kg.waits.macro");
  else if (steps?.includes("keymap") || steps?.includes("macros")) out.push("kg.waits.key");
  // It was tried often enough with the cable in.
  if (out.length && replug) out.push("kg.cable.body");
  // What was read before goes back only where it was: its profile, and the
  // side its Windows/Mac switch was on.
  else if (out.length && p.manner === "reads") out.push(profile === undefined ? "kg.waits.switch" : "kg.waits.profile");
  return out;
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

const LIGHT_TEXT = { heard: "heard from the keyboard", picked: "picked from the list", confirmed: "noted before, and confirmed" } as const;

/** What was done, in short. */
function doneText(p: KindProgress): string[] {
  const buttons = p.steps.flatMap((s) => {
    const all = buttonsOf(s, p).length;
    return all ? [`${s} ${Math.min(p.pressed[s] ?? 0, all)}/${all}`] : [];
  });
  return [
    ...(p.light ? [`Light to go back to: effect ${p.light.mode}, brightness ${p.light.brightness}, ${LIGHT_TEXT[p.light.how]}${p.light.exact ? "" : " (not exact)"}.`] : []),
    ...(p.unread ? [p.unread.length ? `The keyboard can't be asked for its ${p.unread.map((u) => (u === "all-keys" ? "changed keys, which go only together" : u)).join(", ")}.` : "The keyboard tells all that the guide changes."] : []),
    `Buttons pressed: ${buttons.join(", ")}.`,
  ];
}

/** `text` within `max`, without its middle: the guide's own lines are at its
 *  beginning, and what went wrong last is at its end. */
function cutMiddle(text: string, max: number): string {
  if (text.length <= max) return text;
  const note = (n: number) => `\n[… ${n} characters left out]\n`;
  const keep = max - note(text.length).length;
  const head = Math.ceil(keep * 0.6);
  return text.slice(0, head) + note(text.length - keep) + text.slice(text.length - (keep - head));
}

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
  out.push(...doneText(p));
  if (p.looks?.alone) out.push(`Light comes back by itself after a live light: ${p.looks.alone}.`);
  if (p.looks?.kept) out.push(`Old light still there after the cable was out: ${p.looks.kept === "lit" ? "it stayed lit without the cable" : p.looks.kept}.`);
  if (p.manner !== "reads" && p.pressed.macros) out.push(`Macro on Page Down: ${p.macroOff ? MACRO_TEXT[p.macroOff] : "nobody saw whether it is gone"}.`);
  for (const s of p.stops) out.push(`Stopped at ${s.step}: ${s.why}.`, ...s.reports.map((r) => `  ${r}`));
  return cutMiddle([...out, "", report.trim(), ""].join("\n"), KIND_TEXT_MAX);
}
