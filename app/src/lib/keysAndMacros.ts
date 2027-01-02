// Keys and the macros they play belong together: one set of pending changes,
// one save and one step back for both, whichever page they are made on (Key
// mapping, Macros) and when the window closes with some left.

import { create } from "zustand";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import { aaStatusOf, writeBlock } from "./aa";
import { useBeforeSave } from "./beforeSave";
import type { SaveOptions } from "./errors";
import { featureUntested } from "./features";
import type { Translate } from "./i18n";
import { CantSave, PartlySaved, playedSlots, saveParts, savePlan, type KeyAt, type Part, type SavePlan, type SaveState } from "./jointSave";
import { slotOf, useActions } from "./keyActions";
import { changedActions, dirtyLayers, keepingKeys, LAYERS, readKeysAgain, sameAction, useKeymap, type KeymapStore, type Layers } from "./keymap";
import {
  budgetOf,
  budgetUsed,
  dirtySlots,
  keepingMacros,
  oneWay,
  readMacrosAgain,
  slotsOf,
  STEPS_EACH,
  useMacros,
  type MacroStore,
  type Slots,
} from "./macros";
import { plain } from "./macroSpeed";
import { changedSince, pointedAt, stillThere } from "./pointedAt";
import { activeKeyboard, hasOnCable } from "./store";

export type { KeyAt };

/** Both records of the keyboard, and the edits kept for it. Edits that no
 *  longer fit one of them go together, as the record's changes do
 *  (lib/keymap.ts `adoptKeymapRecord`). */
export async function loadKeysAndMacros(recordId: string): Promise<void> {
  const dropped = await Promise.all([useKeymap.getState().load(recordId), useMacros.getState().load(recordId)]);
  if (dropped.includes(true) && useKeymap.getState().recordId === recordId && useMacros.getState().recordId === recordId) dropPending();
}

/** Keys with something else than the keyboard has. */
export function dirtyKeys({ saved, draft }: Pick<KeymapStore, "saved" | "draft">): KeyAt[] {
  if (!saved) return [];
  return LAYERS.flatMap((layer) =>
    [...new Set([...Object.keys(saved[layer]), ...Object.keys(draft[layer])].map(Number))]
      .filter((led) => !sameAction(draft[layer][led], saved[layer][led]))
      .map((led) => ({ layer, led })),
  );
}

/** The keys that run macro `slot`, with how: as they lie on the keyboard. */
export function keysOf(kb: KeyboardInfo, layers: Layers, slot: number): (KeyAt & { action: KeyActionInfo & { kind: "macro" } })[] {
  const on = LAYERS.flatMap((layer) =>
    Object.entries(layers[layer]).flatMap(([led, action]) =>
      action.kind === "macro" && action.slot === slot ? [{ layer, led: Number(led), action }] : [],
    ),
  );
  return on.sort(asTheyLie(kb));
}

/** The plain layer first, then in the order of the drawing. */
function asTheyLie(kb: KeyboardInfo) {
  const place = ({ layer, led }: KeyAt) => LAYERS.indexOf(layer) * 1000 + (kb.geometry?.keys.findIndex((k) => k.led === led) ?? 0);
  return (a: KeyAt, b: KeyAt) => place(a) - place(b);
}

type Runs = KeyActionInfo & { kind: "macro" };

/** Change how a key runs macro `action.slot`. On SparkLink the way goes with
 *  the macro: every key that runs it gets the same, and the page says so. */
export function playOn(at: KeyAt, action: Runs, kb: KeyboardInfo) {
  const { assign, draft } = useKeymap.getState();
  assign(at.led, action, at.layer);
  if (!oneWay(kb.limits.macroBudget)) return;
  for (const k of keysOf(kb, draft, action.slot))
    if (k.led !== at.led || k.layer !== at.layer) assign(k.led, action, k.layer);
}

/** Give a key macro `action.slot`. Where a macro runs one way on all its keys,
 *  a further key takes the way it has: nothing changes on the others. */
export function giveMacro(at: KeyAt, action: Runs, kb: KeyboardInfo) {
  useKeymap.getState().assign(at.led, wayOf(at, action, kb), at.layer);
}

/** `action`, with the way the macro has already where there is only one. */
export function wayOf(at: KeyAt | null, action: Runs, kb: KeyboardInfo): Runs {
  if (!oneWay(kb.limits.macroBudget)) return action;
  const other = keysOf(kb, useKeymap.getState().draft, action.slot).find((k) => k.led !== at?.led || k.layer !== at.layer);
  return other ? { ...action, mode: other.action.mode, count: other.action.count } : action;
}

/** "Cancel" on a key that was taken off or changed: what it had comes back.
 *  If that was a macro that is deleted in the same edits, so does the macro:
 *  the key would have nothing to run. */
export function takeBack({ layer, led }: KeyAt) {
  const { saved, revertKey } = useKeymap.getState();
  const had = saved?.[layer][led];
  if (had?.kind === "macro") useMacros.getState().bringBack(had.slot);
  revertKey(led, layer);
}

/** Why macros can't be made or given to keys on `kb` at all: nobody has tried
 *  them there, or the keyboard holds some the app doesn't know. Not for want
 *  of the cable: they can be prepared without it. */
export const macrosShut = (kb: KeyboardInfo, t: Translate): string | null =>
  featureUntested(kb, "macros") ? t("trial.lock.short") : aaStatusOf(kb)?.macrosClosed ? t("mc.closed.title") : null;

/** Why the macros can't be written as they are; `null` when they can. */
function macrosBlock(kb: KeyboardInfo, t: Translate, s: MacroStore): string | null {
  const shut = writeBlock(kb, t, "macros") ?? macrosShut(kb, t);
  if (shut) return shut;
  const empty = s.draft.find((m) => m && m.steps.length === 0);
  if (empty) return t("mc.empty", { name: empty.name || t("mc.unnamed") });
  const rule = kb.limits.macroBudget;
  const fits = budgetUsed(s.draft, rule, s.fixed) <= budgetOf(rule, s.limits.budget, kb.device?.macroBytes);
  const places = s.draft.filter(Boolean).length + s.fixed.length <= slotsOf(rule, s.limits.maxSlots);
  return fits && places ? null : rule === "each" ? t("err.st.macroKeys.most", { n: STEPS_EACH / 2 }) : t("mc.overBudget");
}

export interface Pending extends SavePlan {
  /** Macros and keys that wait. */
  macros: number;
  keys: number;
  /** A save was cut off: what the keyboard has is not sure. */
  unsure: boolean;
  /** Nothing of it goes to the keyboard: it stays on this computer. */
  local: boolean;
  /** It can only be saved with the cable in. Macros need it even where they
   *  stay on this computer for now: the backend saves them with the keyboard. */
  cable: boolean;
  /** Keys that get a macro with the next save. */
  played: KeyAt[];
}

/** A key as the keyboard has it printed, "Fn + " before it on that layer. */
function printed(kb: KeyboardInfo, { layer, led }: KeyAt): string {
  const label = kb.geometry?.keys.find((k) => k.led === led)?.label || String(led);
  return layer === "fn" ? `Fn + ${label}` : label;
}

/** What waits on both pages, and what a save would do with it. `nameOf`: what
 *  the page calls a key. */
export function pendingOf(kb: KeyboardInfo, t: Translate, m: MacroStore, k: KeymapStore, nameOf = (at: KeyAt) => printed(kb, at)): Pending {
  const offered = hasOnCable(kb, "macros");
  const mine = m.recordId === kb.recordId && k.recordId === kb.recordId;
  const macros = offered && mine ? dirtySlots(m) : [];
  const keys = mine ? dirtyKeys(k) : [];
  const actions = mine ? changedActions(k) : 0;
  const unsure = { macros: offered && m.unsure, keys: k.unsure.base || k.unsure.fn };
  const onKeyboard = keys.length > 0 || unsure.keys;
  const empty: Layers = { base: {}, fn: {} };
  const state: SaveState = {
    macros: {
      saved: m.saved ?? [],
      draft: m.draft,
      fixed: m.fixed.map((f) => f.slot),
      dirty: macros,
      unsure: unsure.macros,
      blocked: offered ? macrosBlock(kb, t, m) : null,
    },
    keys: {
      saved: k.saved ?? empty,
      draft: k.draft,
      pending: onKeyboard || actions > 0,
      dirty: keys,
      // Changes to quick actions only are this computer's.
      blocked: onKeyboard ? writeBlock(kb, t, "keymap") : null,
    },
  };
  const plan = savePlan(state);
  const lost = [...plan.lost].sort(asTheyLie(kb)).map(nameOf);
  return {
    ...plan,
    blocked: lost.length > 0 ? t("save.noMacro", { keys: [...new Set(lost)].join(", ") }) : plan.blocked,
    macros: macros.length,
    keys: keys.length + actions,
    unsure: unsure.macros || unsure.keys,
    local: !onKeyboard && !unsure.macros && (macros.length === 0 ? actions > 0 : staysHere(kb, state)),
    cable: macros.length > 0 || unsure.macros || onKeyboard,
    played: keys.filter(({ layer, led }) => k.draft[layer][led]?.kind === "macro").sort(asTheyLie(kb)),
  };
}

/** "each": a macro goes out with the keys that play it, so what no key has
 *  yet, or a new name, stays on this computer. */
function staysHere(kb: KeyboardInfo, { macros, keys }: SaveState): boolean {
  if (kb.limits.macroBudget !== "each") return false;
  const steps = (slots: Slots | readonly unknown[], slot: number) => {
    const m = (slots as Slots)[slot];
    return m ? JSON.stringify(plain(m.steps)) : undefined;
  };
  const on = playedSlots(keys.saved);
  return !macros.dirty.some((slot) => on.has(slot) && steps(macros.saved, slot) !== steps(macros.draft, slot));
}

interface Saving {
  /** The save that runs now, wherever it was started: in the bar of either
   *  page or as the window closes. */
  running: Promise<void> | null;
  /** Why the last one failed, until the next one or an undo. */
  failed: unknown;
}

export const useSaving = create<Saving>(() => ({ running: null, failed: null }));

/** Save what waits, macros and keys in the order that leaves no key on an
 *  empty place (lib/jointSave.ts). One at a time: asked for while one runs, it
 *  waits for that and saves what is left. */
export function saveKeysAndMacros(kb: KeyboardInfo, t: Translate, opts?: SaveOptions): Promise<void> {
  const { running } = useSaving.getState();
  if (running) return running.catch(() => {}).then(() => saveKeysAndMacros(kb, t, opts));
  const run = saveNow(kb, t, opts).then(
    () => useSaving.setState({ running: null }),
    (failed: unknown) => {
      useSaving.setState({ running: null, failed });
      throw failed;
    },
  );
  useSaving.setState({ running: run, failed: null });
  return run;
}

async function saveNow(kb: KeyboardInfo, t: Translate, opts?: SaveOptions): Promise<void> {
  const { parts, blocked } = pendingOf(kb, t, useMacros.getState(), useKeymap.getState());
  if (blocked) throw new CantSave(blocked);
  const was = onKeyboard();
  // All of it as it is now: what is edited meanwhile waits for the next save.
  const slots = useMacros.getState().draft;
  const { draft: layers, chosen } = useKeymap.getState();
  const still = () => {
    if (!isHere(kb.recordId)) throw new Error("another keyboard was connected during the save");
  };
  try {
    await keepingKeys(() =>
      keepingMacros(() =>
        saveParts(
          parts,
          {
            macros: { write: (skipKeyCheck) => useMacros.getState().save({ skipKeyCheck, slots, still }), again: readMacrosAgain },
            keys: { write: (skipKeyCheck) => useKeymap.getState().save({ skipKeyCheck, layers, chosen, still }), again: readKeysAgain },
          },
          still,
          opts?.skipKeyCheck,
        ).then(() => readOther(parts)),
      ),
    );
    useBeforeSave.setState({ back: false });
  } catch (e) {
    if (e instanceof PartlySaved && isHere(kb.recordId)) {
      e.here = kb.limits.macroBudget === "each";
      const { saved, draft } = useMacros.getState();
      e.waits = [...playedSlots(useKeymap.getState().draft)].some((slot) => draft[slot] && !saved?.[slot]);
    }
    throw e;
  } finally {
    // Also after a save cut off half way: what it wrote can be undone.
    if (was && isHere(kb.recordId) && differs(was)) useBeforeSave.setState({ before: was });
  }
}

/** What was written last can have changed the other record's mark too
 *  (SparkLink): the next save goes by the new one. If the keyboard holds
 *  something else by now, it is read once this save is over. */
async function readOther(parts: readonly Part[]): Promise<void> {
  const last = parts[parts.length - 1];
  if (last) await (last === "keys" ? readMacrosAgain() : readKeysAgain()).catch(console.warn);
}

/** The keyboard of `recordId` is the one the pages have, and the one that is
 *  connected. Without any, the write itself says so. */
function isHere(recordId: string): boolean {
  const now = activeKeyboard();
  return (!now || now.recordId === recordId) && useKeymap.getState().recordId === recordId && useMacros.getState().recordId === recordId;
}

const actionsNow = () => useActions.getState().state?.actions;

/** What the keyboard has now, as the pages know it. */
function onKeyboard() {
  const { saved: layers } = useKeymap.getState();
  const { saved: macros } = useMacros.getState();
  if (!layers || !macros) return null;
  const points = pointedAt(LAYERS.flatMap((l) => Object.values(layers[l])), slotOf, actionsNow());
  return { layers, macros, points };
}

type OnKeyboard = NonNullable<ReturnType<typeof onKeyboard>>;

function differs(was: OnKeyboard): boolean {
  const { saved: layers } = useKeymap.getState();
  const { saved: macros } = useMacros.getState();
  return (
    dirtyLayers({ saved: layers, draft: was.layers }).length > 0 ||
    dirtySlots({ saved: macros, draft: was.macros }).length > 0 ||
    Object.keys(changedSince(was.points, actionsNow())).length > 0
  );
}

/** Whether what was there before the last save can be brought back: not once
 *  a quick action its keys started is gone from this computer. */
export function useCanGoBack(): boolean {
  const before = useBeforeSave((s) => s.before);
  const actions = useActions((s) => s.state?.actions);
  return !!before && stillThere(before.points, actions);
}

/** Open what was there before the last save, macros and keys, as edits:
 *  nothing is written until they are saved. */
export function goBack() {
  const { before } = useBeforeSave.getState();
  if (!before || !stillThere(before.points, actionsNow())) return;
  useMacros.getState().putBack(before.macros);
  useKeymap.getState().putBack(before.layers, changedSince(before.points, actionsNow()));
  useBeforeSave.setState({ back: true });
  useSaving.setState({ failed: null });
}

/** Drop what waits on both pages. */
export function dropPending() {
  useMacros.getState().discard();
  useKeymap.getState().discard();
  useSaving.setState({ failed: null });
}
