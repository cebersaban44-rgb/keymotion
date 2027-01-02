import { create } from "zustand";
import { forgetBefore, notBack } from "./beforeSave";
import type { SaveOptions } from "./errors";
import type { MacroBudgetRule } from "../bindings/MacroBudgetRule";
import type { MacroFixed } from "../bindings/MacroFixed";
import type { MacroInfo } from "../bindings/MacroInfo";
import type { MacroStepInfo } from "../bindings/MacroStepInfo";
import type { MacrosState } from "../bindings/MacrosState";
import { draftFits, freeMacroSlot, IMPORTED } from "./aaText";
import { applyMacros, getMacrosState } from "./ipc";
import { deletedSlots, slotsAfter } from "./jointSave";
import { useKeymap } from "./keymap";
import { plain, recall } from "./macroSpeed";
import { roomFor } from "./recording";
import { activeKeyboard } from "./store";

/** Slot `i` is macro `i`; `null` is an unused slot. Steps recorded here keep
 *  their recorded waits too (lib/macroSpeed.ts `Step`). */
export type Slots = (MacroInfo | null)[];

export interface MacroLimits {
  budget: number;
  maxSlots: number;
  minDelayMs: number;
  maxName: number;
}

export interface MacroStore {
  /** Record id (`KeyboardInfo.recordId`) of the keyboards the state below
   *  belongs to. */
  recordId: string | null;
  /** What the keyboard has: what the app last wrote ("04 xx"), or what the
   *  keyboard itself holds ("AA", `readMs`); `null` until loaded. */
  saved: Slots | null;
  writtenMs: number | null;
  /** Macros made in another program that Keymotion can neither show nor
   *  change ("AA" family): their slots stay as they are, and a save keeps
   *  them. */
  fixed: MacroFixed[];
  /** When `saved` was read from the keyboard itself; `null`: the app's own
   *  record. */
  readMs: number | null;
  /** The keyboard's macro memory `saved` was read from ("AA"): sent with a
   *  save, which the keyboard refuses when it changed since. */
  source: string | null;
  /** A save of them was cut off: what the keyboard has is not sure until the
   *  next one. */
  unsure: boolean;
  limits: MacroLimits;
  /** Edits being made; equals `saved` when nothing is pending. */
  draft: Slots;
  /** As the keys' (lib/keymap.ts). */
  load: (recordId: string) => Promise<boolean>;
  /** A new macro in the first free slot; returns the slot, or `null` when
   *  full. Its name without one: "Macro 3" (`word` and a number no other has). */
  create: (macro: { name: string; steps: MacroStepInfo[] }, word: string) => number | null;
  rename: (slot: number, name: string) => void;
  setSteps: (slot: number, steps: MacroStepInfo[]) => void;
  /** Free the slot; later slots keep their numbers. */
  remove: (slot: number) => void;
  /** Write every macro (one flash write). Called by lib/keysAndMacros.ts,
   *  which saves the keys with them. `skipKeyCheck`: "Save anyway" after the
   *  held-key warning. */
  save: (opts: MacrosSave) => Promise<void>;
  discard: () => void;
  /** A deleted macro that the keyboard still has, in its place again. */
  bringBack: (slot: number) => void;
  /** Edits as they were: the macros of an earlier moment. */
  putBack: (draft: Slots) => void;
}

/** What a save writes: the macros as it began. Edits made since wait for the
 *  next one. */
export interface MacrosSave extends SaveOptions {
  slots: Slots;
  /** Fails once another keyboard is here (lib/jointSave.ts `saveParts`). */
  still: () => void;
}

const KEY = "ks.macros.v1";

const DEFAULT_LIMITS: MacroLimits = { budget: 0xa8c, maxSlots: 100, minDelayMs: 10, maxName: 40 };

interface Persisted {
  /** The record id. Named after the model id it was until 1.2.x: the same
   *  value for a keyboard of the "04 xx" family, so drafts saved then still
   *  match. */
  modelId: string;
  draft: Slots;
  /** The record's `source` the draft was made against ("AA"). */
  source?: string | null;
}

function loadPersisted(): Partial<Persisted> {
  try {
    const raw = localStorage.getItem(KEY);
    return raw ? (JSON.parse(raw) as Partial<Persisted>) : {};
  } catch {
    return {};
  }
}

function persist(p: Persisted) {
  try {
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    /* per-machine convenience only */
  }
}

/** Unused slots at the end carry no information. */
export function trim(slots: Slots): Slots {
  const out = slots.slice();
  while (out.length && out[out.length - 1] === null) out.pop();
  return out;
}

function clone(slots: Slots): Slots {
  return slots.map((m) => (m ? { name: m.name, steps: m.steps.map((s) => ({ ...s })) } : null));
}

/** Macros read again, from the keyboard or the app's record, which have only
 *  the waits that are used: with the recorded ones this computer still has. */
const recalled = (slots: Slots, known: Slots): Slots => slots.map((m, i) => m && { name: m.name, steps: recall(m.steps, known[i]?.steps) });

export const useMacros = create<MacroStore>((set, get) => {
  const save = () => {
    const { recordId, draft, source } = get();
    if (recordId) persist({ modelId: recordId, draft, source });
  };
  const update = (patch: Partial<MacroStore>) => {
    set(patch);
    save();
  };
  /** A change of the draft by the user. */
  const change = (patch: Partial<MacroStore>) => {
    update(patch);
    notBack();
  };
  const record = (state: MacrosState) => ({
    saved: trim(state.slots),
    writtenMs: state.writtenMs,
    fixed: state.fixed,
    readMs: state.readMs,
    source: state.source,
    unsure: state.unsure,
    limits: {
      budget: state.budget,
      maxSlots: state.maxSlots,
      minDelayMs: state.minDelayMs,
      maxName: state.maxName,
    },
  });
  const edit = (slot: number, fn: (m: MacroInfo) => MacroInfo) => {
    const draft = get().draft.slice();
    const m = draft[slot];
    if (!m) return;
    draft[slot] = fn(m);
    change({ draft });
  };
  return {
    recordId: null,
    saved: null,
    writtenMs: null,
    fixed: [],
    readMs: null,
    source: null,
    unsure: false,
    limits: DEFAULT_LIMITS,
    draft: [],
    load: async (recordId) => {
      const state = await getMacrosState(recordId);
      const kept = loadPersisted();
      const r = record({ ...state, slots: recalled(state.slots, kept.modelId === recordId && Array.isArray(kept.draft) ? kept.draft : []) });
      // A draft made against macros the keyboard no longer holds ("AA":
      // changed in another program since) goes.
      const same = kept.modelId === recordId && Array.isArray(kept.draft) && draftFits(kept.source, r.source);
      const { saved, recordId: last } = get();
      if (last !== recordId || !saved || dirtySlots({ saved, draft: r.saved }).length > 0) forgetBefore();
      update({
        recordId,
        ...r,
        draft: same ? withoutFixed(clone(kept.draft as Slots), r.fixed) : clone(r.saved),
      });
      return kept.modelId === recordId && !same && Array.isArray(kept.draft);
    },
    create: ({ name, steps }, word) => {
      const { draft } = get();
      const made = withNew(get(), activeKeyboard()?.limits.macroBudget ?? "unknown", { name: name.trim(), steps });
      if (!made) return null;
      const m = made.draft[made.slot]!;
      made.draft[made.slot] = { ...m, name: m.name || freeName(draft, word, made.slot) };
      change({ draft: made.draft });
      return made.slot;
    },
    rename: (slot, name) => edit(slot, (m) => ({ ...m, name: name.slice(0, get().limits.maxName) })),
    setSteps: (slot, steps) => edit(slot, (m) => ({ ...m, steps })),
    remove: (slot) => {
      const draft = get().draft.slice();
      if (slot >= draft.length) return;
      draft[slot] = null;
      change({ draft: trim(draft) });
    },
    save: (opts) =>
      keepingMacros(async () => {
        // "AA": refused when the macros changed on the keyboard since `source`.
        const sent = trim(opts.slots);
        const state = await applyMacros(sent.map((m) => m && { name: m.name, steps: plain(m.steps) }), get().source, opts.skipKeyCheck);
        opts.still();
        const r = record({ ...state, slots: recalled(state.slots, sent) });
        update({ ...r, draft: trim(slotsAfter(clone(get().draft), opts.slots, clone(r.saved), sameMacro)) });
      }),
    discard: () => {
      const saved = get().saved;
      if (!saved) return;
      change({ draft: clone(saved) });
    },
    bringBack: (slot) => {
      const { saved } = get();
      const had = saved?.[slot];
      const draft = get().draft.slice();
      if (!had || draft[slot]) return;
      for (let i = draft.length; i < slot; i++) draft[i] = null;
      draft[slot] = had;
      change({ draft });
    },
    putBack: (draft) => change({ draft: withoutFixed(clone(draft), get().fixed) }),
  };
});

/**
 * Macros from a backup, opened as unsaved edits for the keyboards of
 * `recordId`: nothing is written to the keyboard until the user saves them
 * on the Macros page.
 */
export function stageMacrosImport(recordId: string, slots: Slots) {
  const store = useMacros.getState();
  const draft = withoutFixed(clone(trim(slots)), store.recordId === recordId ? store.fixed : []);
  if (store.recordId === recordId) useMacros.setState({ draft });
  notBack();
  persist({ modelId: recordId, draft, source: store.recordId === recordId ? store.source : IMPORTED });
}

/** The place a new macro gets, among those this keyboard has: none that holds
 *  one made in another program, nor one the keyboard still has a deleted macro
 *  in. A save that stops half way would else leave a key of the old one with
 *  the new one. */
const freeSlot = (s: Pick<MacroStore, "draft" | "saved" | "fixed" | "limits">, rule: MacroBudgetRule): number | null =>
  freeMacroSlot(s.draft, [...s.fixed.map((f) => f.slot), ...deletedSlots(s.saved ?? [], s.draft)], slotsOf(rule, s.limits.maxSlots));

/** The macros with `macro` in the place a new one gets; `null`: there is none. */
export function withNew(s: Pick<MacroStore, "draft" | "saved" | "fixed" | "limits">, rule: MacroBudgetRule, macro: MacroInfo): { slot: number; draft: Slots } | null {
  const slot = freeSlot(s, rule);
  if (slot === null) return null;
  const draft = s.draft.slice();
  for (let i = draft.length; i < slot; i++) draft[i] = null;
  draft[slot] = macro;
  return { slot, draft };
}

/** "Macro 3": its place, or the next number no macro has. */
function freeName(slots: Slots, word: string, slot: number): string {
  const taken = new Set(slots.map((m) => m?.name));
  for (let n = slot + 1; ; n++) if (!taken.has(`${word} ${n}`)) return `${word} ${n}`;
}

/** A save runs: the record is read again after it. */
let saving = 0;
let adoptAfterSave: string | null = null;

/** As `keepingKeys` (lib/keymap.ts), for the macros. */
export async function keepingMacros<T>(save: () => Promise<T>): Promise<T> {
  saving += 1;
  try {
    return await save();
  } finally {
    saving -= 1;
    if (saving === 0 && adoptAfterSave) {
      const id = adoptAfterSave;
      adoptAfterSave = null;
      void adoptMacrosRecord(id).catch(console.error);
    }
  }
}

/** As `readKeysAgain` (lib/keymap.ts): before the macros are written after
 *  the keys of the same save. */
export async function readMacrosAgain(): Promise<void> {
  const { recordId, saved, fixed } = useMacros.getState();
  if (!recordId) return;
  const state = await getMacrosState(recordId);
  // Another keyboard by now: the save stops.
  if (useMacros.getState().recordId !== recordId) return;
  if (!saved || dirtySlots({ saved, draft: trim(state.slots) }).length > 0 || JSON.stringify(fixed) !== JSON.stringify(state.fixed)) {
    adoptAfterSave = recordId;
    throw new Error("the keyboard's macros changed in another program since Keymotion read them; nothing was written");
  }
  useMacros.setState({ unsure: state.unsure, readMs: state.readMs, source: state.source });
}

/**
 * The record may have changed outside the editor (a profile was loaded):
 * read it again. When it did, the draft (made against the old one) goes, and
 * the keys' with it: they name macros by their place, and another one may be
 * in it now.
 */
export async function adoptMacrosRecord(recordId: string) {
  if (saving > 0) {
    adoptAfterSave = recordId;
    return;
  }
  const state = await getMacrosState(recordId);
  if (saving > 0) {
    adoptAfterSave = recordId;
    return;
  }
  const store = useMacros.getState();
  const loaded = store.recordId === recordId;
  const saved = recalled(trim(state.slots), loaded ? store.draft : []);
  const sameFixed = JSON.stringify(store.fixed) === JSON.stringify(state.fixed);
  if (loaded && store.saved && sameFixed && dirtySlots({ saved: store.saved, draft: saved }).length === 0) {
    // Read again, the same macros: the draft still fits.
    useMacros.setState({ unsure: state.unsure, readMs: state.readMs, source: state.source });
    persist({ modelId: recordId, draft: store.draft, source: state.source });
    return;
  }
  if (loaded) {
    useMacros.setState({
      saved,
      writtenMs: state.writtenMs,
      fixed: state.fixed,
      readMs: state.readMs,
      source: state.source,
      unsure: state.unsure,
      draft: clone(saved),
    });
    forgetBefore();
    if (useKeymap.getState().recordId === recordId) useKeymap.getState().discard();
  } else if (state.source !== null && draftFits(loadPersisted().source, state.source)) {
    // Not loaded yet, and a kept draft still fits the keyboard: `load`
    // takes it.
    return;
  }
  persist({ modelId: recordId, draft: clone(saved), source: state.source });
}

function sameStep(a: MacroStepInfo, b: MacroStepInfo): boolean {
  return a.kind === b.kind && a.code === b.code && a.delayMs === b.delayMs;
}

function sameMacro(a: MacroInfo | null | undefined, b: MacroInfo | null | undefined): boolean {
  if (!a || !b) return !a && !b;
  return a.name === b.name && a.steps.length === b.steps.length && a.steps.every((s, i) => sameStep(s, b.steps[i]!));
}

/** Slots whose draft differs from what the keyboard has. */
export function dirtySlots(s: Pick<MacroStore, "saved" | "draft">): number[] {
  const saved = s.saved;
  if (!saved) return [];
  const n = Math.max(saved.length, s.draft.length);
  const out: number[] = [];
  for (let i = 0; i < n; i++) if (!sameMacro(s.draft[i], saved[i])) out.push(i);
  return out;
}

/** Bytes of keyboard memory the macros need, by the keyboard's rule
 *  (`KeyboardInfo.limits.macroBudget`): `(steps + slots) × 8` in the "04 xx"
 *  family, `(steps + slots) × 4` in the "AA" family; "steps" counts the
 *  steps alone, not bytes, and "each" those of the longest macro. */
export function budgetUsed(slots: Slots, rule: MacroBudgetRule = "ff13", fixed: readonly MacroFixed[] = []): number {
  const used = trim(slots);
  // Macros made in another program take memory too (and are kept).
  const steps = used.reduce((n, m) => n + (m?.steps.length ?? 0), 0) + fixed.reduce((n, f) => n + f.steps, 0);
  const macros = used.filter((m) => m !== null).length + fixed.length;
  switch (rule) {
    case "ff13":
      return (steps + used.length) * 8;
    case "aa":
      return (steps + macros) * 4;
    case "steps":
      return steps;
    case "each":
      return Math.max(0, ...used.map((m) => m?.steps.length ?? 0));
    case "unknown":
      return 0;
  }
}

/** How many steps macro `slot` can have next to the others; `slot` `null`: a
 *  new one. */
export function stepsLeft(s: Pick<MacroStore, "draft" | "saved" | "fixed" | "limits">, rule: MacroBudgetRule, budget: number, slot: number | null): number {
  const at = slot ?? freeSlot(s, rule) ?? s.draft.length;
  const others = s.draft.map((m, i) => (i === at ? null : m));
  const steps = others.reduce((n, m) => n + (m?.steps.length ?? 0), 0) + s.fixed.reduce((n, f) => n + f.steps, 0);
  return roomFor(rule, budget, steps, {
    macros: others.filter(Boolean).length + s.fixed.length + 1,
    places: Math.max(trim(others).length, at + 1),
  });
}

/** There is a place for one more macro, and room for a key in it. */
export const roomForOne = (s: Pick<MacroStore, "draft" | "saved" | "fixed" | "limits">, rule: MacroBudgetRule, budget: number): boolean =>
  freeSlot(s, rule) !== null &&
  s.draft.filter(Boolean).length + s.fixed.length < slotsOf(rule, s.limits.maxSlots) &&
  stepsLeft(s, rule, budget, null) >= 2;

/** SparkLink keeps the way a macro plays with the macro, not with the key: two
 *  keys can't play one in two ways. */
export const oneWay = (rule: MacroBudgetRule): boolean => rule === "steps";

/** Slots without the macros made in another program (never changed from
 *  here). */
function withoutFixed(slots: Slots, fixed: readonly MacroFixed[]): Slots {
  return trim(slots.map((m, i) => (fixed.some((f) => f.slot === i) ? null : m)));
}

/** The keyboard's macro memory in bytes: the record's (`MacrosState.budget`,
 *  the "04 xx" family's), or in the "AA" family what the keyboard reports
 *  (`DeviceReport.macroBytes`, at most one flash page; 512 until it has). */
export function budgetOf(rule: MacroBudgetRule, recordBudget: number, reported?: number | null): number {
  switch (rule) {
    case "ff13":
      return recordBudget;
    case "aa":
      return reported ?? AA_DEFAULT_BYTES;
    case "steps":
      return OWN_STEPS;
    case "each":
      return STEPS_EACH;
    case "unknown":
      return 0;
  }
}

/** "steps": room for so many, in so many macros (kb-protocol `MacroSpace`). */
const OWN_STEPS = 960;
const OWN_SLOTS = 16;

/** "aa": its table has one place more, which stays empty (kb-protocol
 *  `aa::macros::MAX_STORED`). */
const AA_SLOTS = 99;

/** "each": the steps one macro can have (kb-protocol `shinetek::macros`). */
export const STEPS_EACH = 60;

/** How many macros a keyboard holds. */
export function slotsOf(rule: MacroBudgetRule, listed: number): number {
  switch (rule) {
    case "steps":
      return Math.min(OWN_SLOTS, listed);
    case "aa":
      return Math.min(AA_SLOTS, listed);
    case "ff13":
    case "each":
    case "unknown":
      return listed;
  }
}

/** The longest pause a step can have, in ms. */
export const longestPause = (rule: MacroBudgetRule): number => (rule === "steps" ? 32767 : rule === "each" ? 31000 : 65535);

/** "AA" macro memory before the keyboard reported its own: what AJAZZ's
 *  driver writes on every keyboard. */
const AA_DEFAULT_BYTES = 512;
