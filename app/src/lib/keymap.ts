import { forgetBefore, notBack } from "./beforeSave";
import { hasRoom } from "./changedKeys";
import { keysAfter } from "./jointSave";
import { useMacros } from "./macros";
import { create } from "zustand";
import type { SaveOptions } from "./errors";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeyAssignment } from "../bindings/KeyAssignment";
import type { KeymapLayer } from "../bindings/KeymapLayer";
import type { KeymapState } from "../bindings/KeymapState";
import { draftFits, IMPORTED, withoutFixed } from "./aaText";
import { actionIn, freshKey, isFresh, isStrange, sameJob, slotOf, useActions, type NewAction, type NewActions } from "./keyActions";
import { applyKeymap, getActions, getKeymapState, saveAction, tidyActions } from "./ipc";

/** led → action; keys not listed use the firmware default. */
export type LayerMap = Record<number, KeyActionInfo>;
export type Layers = Record<KeymapLayer, LayerMap>;

export const LAYERS: readonly KeymapLayer[] = ["base", "fn"];
/** HID usage of the Fn key; it is never reassigned. */
export const FN_USAGE = 0xaf;

const EMPTY: Layers = { base: {}, fn: {} };

export interface KeymapStore {
  /** Record id (`KeyboardInfo.recordId`) of the keyboards the state below
   *  belongs to. */
  recordId: string | null;
  /**
   * What the keyboard has: what the app last wrote ("04 xx", which cannot
   * report its keymap), or what the keyboard itself holds ("AA", `readMs`).
   * `null` until loaded.
   */
  saved: Layers | null;
  writtenMs: Record<KeymapLayer, number | null>;
  /** LEDs of keys Keymotion neither shows nor changes ("AA" family): set
   *  in another program, or one of the keyboard's own functions
   *  (`builtin`). Not editable, kept by a save. */
  fixed: Record<KeymapLayer, number[]>;
  /** The part of `fixed` that is the keyboard's own function in the layer
   *  (a factory reset, a mode switch). */
  builtin: Record<KeymapLayer, number[]>;
  /** Keys with an action whose default never comes back (their factory
   *  function is one of the keyboard's own): no reset. */
  pinned: Record<KeymapLayer, number[]>;
  /** A save of the layer was cut off: what the keyboard has is not sure
   *  until the next one. */
  unsure: Record<KeymapLayer, boolean>;
  /** So many keys of the keyboard can be changed at the same time
   *  (`KeyboardLimits.changedKeys`); the page says. */
  most: number | undefined;
  /** One more was tried: said until something else is done. */
  full: boolean;
  /** When `saved` was read from the keyboard itself; `null`: the app's own
   *  record. */
  readMs: number | null;
  /** The keyboard's tables `saved` was read from ("AA"): sent with a save,
   *  which the keyboard refuses when they changed since. */
  source: string | null;
  /** Edits being made; equals `saved` when nothing is pending. */
  draft: Layers;
  /** Quick actions chosen but not saved (lib/keyActions.ts). */
  chosen: NewActions;
  layer: KeymapLayer;
  selected: number | null;
  /** Load the record for `recordId`, keeping an unsaved draft for the same
   *  keyboards. Resolves with whether one was dropped, as it no longer fits. */
  load: (recordId: string) => Promise<boolean>;
  setLayer: (layer: KeymapLayer) => void;
  select: (led: number | null) => void;
  /** Assign `action` in `layer` (default: the current one); `default` removes the entry. */
  assign: (led: number, action: KeyActionInfo, layer?: KeymapLayer) => void;
  /** Give a key a quick action. One the key has already is changed in
   *  place: the keyboard needs no write for it. */
  assignAction: (led: number, action: NewAction, layer?: KeymapLayer) => void;
  /** A key back to what the keyboard has. */
  revertKey: (led: number, layer?: KeymapLayer) => void;
  /** Every key of `layer` back to the firmware default (in the draft). */
  resetLayer: (layer: KeymapLayer) => void;
  /** Write every layer that differs from the record (flash writes). Called
   *  by lib/keysAndMacros.ts, which saves the macros with them.
   *  `skipKeyCheck`: "Save anyway" after the held-key warning. */
  save: (opts: KeysSave) => Promise<void>;
  /** Drop the draft: back to what the keyboard has. */
  discard: () => void;
  /** Edits as they were: the keys of an earlier moment, and the quick
   *  actions chosen for them then. */
  putBack: (draft: Layers, chosen: NewActions) => void;
  /** Drop one layer's draft: a layer that can't be saved keeps none. */
  dropLayer: (layer: KeymapLayer) => void;
}

/** What a save writes: the keys as it began. Edits made since wait for the
 *  next one. */
export interface KeysSave extends SaveOptions {
  layers: Layers;
  chosen: NewActions;
  /** Fails once another keyboard is here (lib/jointSave.ts `saveParts`). */
  still: () => void;
}

const KEY = "ks.keymap.v1";

interface Persisted {
  /** The record id. Named after the model id it was until 1.2.x: the same
   *  value for a keyboard of the "04 xx" family, so drafts saved then still
   *  match. */
  modelId: string;
  draft: Layers;
  chosen?: NewActions;
  layer: KeymapLayer;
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
  // A text for a key is only kept sealed, by the backend: until it is saved
  // it lasts as long as the window.
  const chosen = Object.fromEntries(Object.entries(p.chosen ?? {}).filter(([, c]) => c.job.kind !== "text"));
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...p, chosen }));
  } catch {
    /* per-machine convenience only */
  }
}

function fromAssignments(list: KeyAssignment[]): LayerMap {
  const map: LayerMap = {};
  for (const a of list) if (a.action.kind !== "default") map[a.led] = a.action;
  return map;
}

export function toAssignments(map: LayerMap): KeyAssignment[] {
  return Object.entries(map).map(([led, action]) => ({ led: Number(led), action }));
}

function layersOf(state: KeymapState): Layers {
  return { base: fromAssignments(state.base.assignments), fn: fromAssignments(state.fn.assignments) };
}

export const useKeymap = create<KeymapStore>((set, get) => {
  const stored = loadPersisted();
  const save = () => {
    const { recordId, draft, chosen, layer, source } = get();
    if (recordId) persist({ modelId: recordId, draft, chosen, layer, source });
  };
  const update = (patch: Partial<KeymapStore>) => {
    set(patch);
    save();
  };
  /** A change of the draft by the user. An action kept for a key whose
   *  write failed, or restored and not saved, goes with its last key: left
   *  on and unseen it would keep its slot, its text and its shortcut. */
  const change = (patch: Partial<KeymapStore>) => {
    const before = [get().saved, get().draft];
    update({ ...patch, full: false });
    notBack();
    if (saving === 0) void tidyAfter(before, get());
  };
  /** Whether `led` of `layer` can be changed; else it is said why not. */
  const room = (layer: KeymapLayer, led: number) => {
    const ok = hasRoom(get().draft[layer], led, get().most);
    if (!ok) set({ full: true });
    return ok;
  };
  const record = (state: KeymapState) => ({
    saved: layersOf(state),
    writtenMs: { base: state.base.writtenMs, fn: state.fn.writtenMs },
    fixed: fixedOf(state),
    builtin: { base: [...state.base.builtin], fn: [...state.fn.builtin] },
    pinned: { base: [...state.base.pinned], fn: [...state.fn.pinned] },
    unsure: { base: state.base.unsure, fn: state.fn.unsure },
    readMs: state.readMs,
    source: state.source,
  });
  return {
    recordId: null,
    saved: null,
    writtenMs: { base: null, fn: null },
    fixed: { base: [], fn: [] },
    builtin: { base: [], fn: [] },
    pinned: { base: [], fn: [] },
    unsure: { base: false, fn: false },
    most: undefined,
    full: false,
    readMs: null,
    source: null,
    draft: EMPTY,
    chosen: {},
    layer: stored.layer === "fn" ? "fn" : "base",
    selected: null,
    load: async (recordId) => {
      const state = await getKeymapState(recordId);
      const r = record(state);
      const kept = loadPersisted();
      // A draft made against what the keyboard no longer holds ("AA": its
      // keys changed in another program since) goes.
      const fits = kept.modelId === recordId && draftFits(kept.source, r.source);
      const chosen = (fits && kept.draft && kept.chosen) || {};
      const draft = fits && kept.draft ? sanitize(withChosen(kept.draft, chosen), r.fixed) : clone(r.saved);
      const { saved, recordId: last } = get();
      if (last !== recordId || !saved || !LAYERS.every((l) => sameLayer(saved[l], r.saved[l]))) forgetBefore();
      update({ recordId, ...r, draft, chosen: stillChosen(draft, chosen) });
      const dropped = kept.modelId === recordId && !fits && !!kept.draft;
      if (dropped) tidyDropped({ ...EMPTY, ...kept.draft }, get());
      return dropped;
    },
    setLayer: (layer) => update({ layer }),
    select: (selected) => set({ selected, full: false }),
    assign: (led, action, target) => {
      const { draft } = get();
      const layer = target ?? get().layer;
      // Set in another program: kept as the keyboard has it. A key whose
      // default never comes back takes other actions only.
      if (get().fixed[layer].includes(led)) return;
      if (action.kind === "default" && get().pinned[layer].includes(led)) return;
      if (action.kind !== "default" && !room(layer, led)) return;
      const next = { ...draft[layer] };
      if (action.kind === "default") delete next[led];
      else next[led] = action;
      const all = { ...draft, [layer]: next };
      change({ draft: all, chosen: stillChosen(all, get().chosen) });
    },
    assignAction: (led, action, target) => {
      const { draft, saved, fixed } = get();
      const layer = target ?? get().layer;
      if (fixed[layer].includes(led) || !room(layer, led)) return;
      const chosen = { ...get().chosen };
      const now = draft[layer][led];
      const had = saved?.[layer][led];
      const slot = action.shortcut ? null : slotOf(had);
      const here = actionIn(useActions.getState().state, slot);
      const own = here && !isStrange(here, { keyboard: get().recordId, layer, led, saved: had }) ? here : undefined;
      let key: KeyActionInfo;
      if (had && own && keysWith(draft, had) <= (sameAction(now, had) ? 1 : 0)) {
        // The key's own action, on this key alone: changed in place.
        key = had;
        if (sameJob(own.job, action.job)) delete chosen[own.slot];
        else chosen[own.slot] = action;
      } else {
        key = now && isFresh(now) ? now : freshKey(chosen);
        if (key.kind === "media") chosen[key.usage] = action;
      }
      const next = { ...draft, [layer]: { ...draft[layer], [led]: key } };
      change({ draft: next, chosen: stillChosen(next, chosen) });
    },
    revertKey: (led, target) => {
      const { draft, saved } = get();
      const layer = target ?? get().layer;
      const had = saved?.[layer][led];
      if (had && !room(layer, led)) return;
      const next = { ...draft[layer] };
      if (had) next[led] = had;
      else delete next[led];
      const chosen = { ...get().chosen };
      const slot = slotOf(had);
      if (slot !== null) delete chosen[slot];
      const all = { ...draft, [layer]: next };
      change({ draft: all, chosen: stillChosen(all, chosen) });
    },
    resetLayer: (layer) => {
      // Keys whose default never comes back keep what they have.
      const { draft, pinned } = get();
      const kept: LayerMap = {};
      for (const led of pinned[layer]) if (draft[layer][led]) kept[led] = draft[layer][led];
      const all = { ...draft, [layer]: kept };
      change({ draft: all, chosen: stillChosen(all, get().chosen) });
    },
    save: (opts) =>
      keepingKeys(async () => {
        const before = [get().saved, get().draft];
        try {
          const sent = await saveChosen(get, update, opts);
          const { unsure, saved } = get();
          for (const layer of LAYERS.filter((l) => unsure[l] || !sameLayer(sent[l], saved?.[l] ?? {}))) {
            opts.still();
            // "AA": refused when the keys changed on the keyboard since `source`.
            const state = await applyKeymap(layer, toAssignments(sent[layer]), get().source, opts.skipKeyCheck);
            opts.still();
            const r = record(state);
            // The backend stores keys in canonical form; keep the draft in step.
            const draft = { ...get().draft, [layer]: keysAfter(get().draft[layer], sent[layer], r.saved[layer], (a, b) => sameAction(a ?? undefined, b ?? undefined)) };
            update({ ...r, draft });
          }
        } finally {
          // Waited for: "Undo" goes by the actions that are left.
          await tidyAfter(before, get());
        }
      }),
    discard: () => {
      const { saved } = get();
      if (!saved) return;
      change({ draft: clone(saved), chosen: {} });
    },
    putBack: (draft, chosen) => change({ draft: clone(draft), chosen: stillChosen(draft, chosen) }),
    dropLayer: (layer) => {
      const { draft, saved } = get();
      if (saved && dirtyLayers(get()).includes(layer)) change({ draft: { ...draft, [layer]: clone(saved)[layer] } });
    },
  };
});

/** How many keys of `layers` have `key`. */
const keysWith = (layers: Layers, key: KeyActionInfo): number =>
  LAYERS.reduce((n, l) => n + Object.values(layers[l]).filter((a) => sameAction(a, key)).length, 0);

/** Only the chosen actions some key of the draft still has. */
function stillChosen(draft: Layers, chosen: NewActions): NewActions {
  const on = new Set(
    LAYERS.flatMap((l) => Object.values(draft[l]).map((a) => (isFresh(a) && a.kind === "media" ? a.usage : slotOf(a)))),
  );
  return Object.fromEntries(Object.entries(chosen).filter(([id]) => on.has(Number(id))));
}

/** A kept draft without the stand-ins nothing is known about. */
function withChosen(draft: Partial<Layers>, chosen: NewActions): Partial<Layers> {
  const known = (l: LayerMap | undefined) =>
    Object.fromEntries(
      Object.entries(l ?? {}).filter(([, a]) => !isFresh(a) || (a.kind === "media" && !!chosen[a.usage])),
    );
  return { base: known(draft.base), fn: known(draft.fn) };
}

/** Save what was chosen on this computer, and give the stand-ins the keys the
 *  backend has for them, in the draft and in what is written (the answer).
 *  Done one by one: what is saved is not asked for again when a later one
 *  fails. */
async function saveChosen(get: () => KeymapStore, update: (patch: Partial<KeymapStore>) => void, sent: KeysSave): Promise<Layers> {
  let { layers } = sent;
  for (const id of Object.keys(sent.chosen).map(Number)) {
    sent.still();
    const c = sent.chosen[id]!;
    const old: KeyActionInfo = { kind: "media", usage: id };
    const fresh = isFresh(old);
    const slot = await saveAction(fresh ? null : id, c.name, c.job, !!c.shortcut);
    const state = await getActions();
    useActions.getState().set(state);
    sent.still();
    const key = actionIn(state, slot)?.key;
    const swap = (l: LayerMap): LayerMap =>
      key ? Object.fromEntries(Object.entries(l).map(([led, a]) => [led, sameAction(a, old) ? key : a])) : l;
    const swapped = (l: Layers): Layers => (fresh ? { base: swap(l.base), fn: swap(l.fn) } : l);
    const { [id]: now, ...chosen } = get().chosen;
    // Changed again meanwhile: that waits, for the action's own place by now.
    if (now && now !== c) chosen[fresh ? slot : id] = now;
    update({ chosen, draft: swapped(get().draft) });
    layers = swapped(layers);
  }
  return layers;
}

/** Actions whose last key was given something else go from this computer
 *  too (the backend keeps those another keyboard or a profile has). */
async function tidyAfter(before: (Layers | null)[], now: Pick<KeymapStore, "saved" | "draft">): Promise<void> {
  const gone = slotsGone(before, now);
  if (gone.length > 0) await tidyActions(gone).catch(console.error);
}

function slotsGone(before: (Layers | null)[], now: Pick<KeymapStore, "saved" | "draft">): number[] {
  const slots = (all: (Layers | null)[]) =>
    new Set(all.flatMap((x) => (x ? LAYERS.flatMap((l) => Object.values(x[l]).map(slotOf)) : [])));
  const kept = slots([now.saved, now.draft]);
  return [...slots(before)].filter((s): s is number => s !== null && !kept.has(s));
}

/** A draft was dropped, as the keyboard has other keys now. Only actions no
 *  key ever got go with it: one whose key another program took is still the
 *  user's. */
function tidyDropped(draft: Layers, now: Pick<KeymapStore, "saved" | "draft">) {
  const gone = slotsGone([draft], now);
  if (gone.length === 0) return;
  getActions()
    .then((state) => gone.filter((slot) => actionIn(state, slot)?.keys.length === 0))
    .then((never) => (never.length > 0 ? tidyActions(never) : undefined))
    .catch(console.error);
}

/** Changes to actions the keys have already: saved on this computer, the
 *  keyboard needs no write. */
export const changedActions = (s: Pick<KeymapStore, "chosen">): number =>
  Object.keys(s.chosen).filter((id) => !isFresh({ kind: "media", usage: Number(id) })).length;

/**
 * A keymap from a backup, opened as unsaved edits for the keyboards of
 * `recordId`: nothing is written to the keyboard until the user saves it on
 * the Key mapping page.
 */
export function stageKeymapImport(recordId: string, state: KeymapState) {
  const store = useKeymap.getState();
  const draft = sanitize(layersOf(state), store.recordId === recordId ? store.fixed : { base: [], fn: [] });
  if (store.recordId === recordId) useKeymap.setState({ draft, chosen: {} });
  notBack();
  persist({ modelId: recordId, draft, chosen: {}, layer: store.layer, source: store.recordId === recordId ? store.source : IMPORTED });
}

/** A save of the page runs: the record is read again after it, not in the
 *  middle (that would replace the draft of a layer still to be written). */
let saving = 0;
let adoptAfterSave: string | null = null;

/** Run `save` with the record left alone: what the keyboard reports
 *  meanwhile (a refused save, another program, the macros saved with the
 *  keys) is read once nothing is being written. */
export async function keepingKeys<T>(save: () => Promise<T>): Promise<T> {
  saving += 1;
  try {
    return await save();
  } finally {
    saving -= 1;
    if (saving === 0 && adoptAfterSave) {
      const id = adoptAfterSave;
      adoptAfterSave = null;
      void adoptKeymapRecord(id).catch(console.error);
    }
  }
}

/** Before the keys are written after the macros of the same save: the record
 *  again, as its mark (`source`) can cover the macros too. The edits stay.
 *  Fails when the keyboard has other keys by now; they are read after the
 *  save, and the edits go. */
export async function readKeysAgain(): Promise<void> {
  const { recordId, saved, fixed } = useKeymap.getState();
  if (!recordId) return;
  const state = await getKeymapState(recordId);
  // Another keyboard by now: the save stops.
  if (useKeymap.getState().recordId !== recordId) return;
  const now = { saved: layersOf(state), fixed: fixedOf(state) };
  if (!saved || !LAYERS.every((l) => sameLayer(saved[l], now.saved[l]) && fixed[l].join(",") === now.fixed[l].join(","))) {
    adoptAfterSave = recordId;
    throw new Error("the keyboard's keys changed in another program since Keymotion read them; nothing was written");
  }
  useKeymap.setState({ unsure: { base: state.base.unsure, fn: state.fn.unsure }, readMs: state.readMs, source: state.source });
}

/**
 * The record may have changed outside the editor (a profile was loaded,
 * the keyboard reported other keys): read it again. When it did, the draft
 * (made against the old one) goes, and the macros' with it: the keys it has
 * now may run a macro that was to be deleted.
 */
export async function adoptKeymapRecord(recordId: string) {
  if (saving > 0) {
    adoptAfterSave = recordId;
    return;
  }
  const state = await getKeymapState(recordId);
  if (saving > 0) {
    adoptAfterSave = recordId;
    return;
  }
  const saved = layersOf(state);
  const fixed = fixedOf(state);
  const builtin = { base: [...state.base.builtin], fn: [...state.fn.builtin] };
  const store = useKeymap.getState();
  const loaded = store.recordId === recordId;
  const old = loaded ? store.saved : null;
  const sameFixed = LAYERS.every((l) => store.fixed[l].join(",") === fixed[l].join(","));
  if (old && sameFixed && LAYERS.every((l) => sameLayer(old[l], saved[l]))) {
    // Read again, the same keys: the draft still fits.
    useKeymap.setState({ unsure: { base: state.base.unsure, fn: state.fn.unsure }, readMs: state.readMs, source: state.source });
    persist({
      modelId: recordId,
      draft: store.draft,
      chosen: store.chosen,
      layer: store.layer,
      source: state.source,
    });
    return;
  }
  if (loaded) {
    useKeymap.setState({
      saved,
      writtenMs: { base: state.base.writtenMs, fn: state.fn.writtenMs },
      fixed,
      builtin,
      pinned: { base: [...state.base.pinned], fn: [...state.fn.pinned] },
      unsure: { base: state.base.unsure, fn: state.fn.unsure },
      readMs: state.readMs,
      source: state.source,
      draft: clone(saved),
      chosen: {},
    });
    forgetBefore();
    tidyDropped(store.draft, { saved, draft: saved });
    if (useMacros.getState().recordId === recordId) useMacros.getState().discard();
  } else if (state.source !== null && draftFits(loadPersisted().source, state.source)) {
    // Not loaded yet, and a kept draft still fits the keyboard: `load`
    // takes it.
    return;
  }
  persist({ modelId: recordId, draft: clone(saved), layer: store.layer, source: state.source });
}

function clone(l: Layers): Layers {
  return { base: { ...l.base }, fn: { ...l.fn } };
}

/** Keys Keymotion neither shows nor changes, per layer: set in another
 *  program, or the keyboard's own functions. */
function fixedOf(state: KeymapState): Record<KeymapLayer, number[]> {
  return {
    base: [...state.base.fixed, ...state.base.builtin],
    fn: [...state.fn.fixed, ...state.fn.builtin],
  };
}

/** A draft as kept or imported: whole layers, without the keys set in
 *  another program (never changed from here). */
function sanitize(l: Partial<Layers>, fixed: Record<KeymapLayer, readonly number[]>): Layers {
  return { base: withoutFixed(l.base ?? {}, fixed.base), fn: withoutFixed(l.fn ?? {}, fixed.fn) };
}

export function sameAction(a: KeyActionInfo | undefined, b: KeyActionInfo | undefined): boolean {
  const x = a ?? { kind: "default" };
  const y = b ?? { kind: "default" };
  if (x.kind !== y.kind) return false;
  switch (x.kind) {
    case "key":
      return y.kind === "key" && x.modifiers === y.modifiers && x.code === y.code;
    case "media":
      return y.kind === "media" && x.usage === y.usage;
    case "mouse":
      return y.kind === "mouse" && x.button === y.button;
    case "wheel":
      return y.kind === "wheel" && x.up === y.up;
    case "macro":
      return y.kind === "macro" && x.slot === y.slot && x.mode === y.mode && x.count === y.count;
    default:
      return true;
  }
}

export function sameLayer(a: LayerMap, b: LayerMap): boolean {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)].map(Number));
  return [...keys].every((led) => sameAction(a[led], b[led]));
}

/** Layers whose draft differs from what the keyboard has. */
export function dirtyLayers(s: Pick<KeymapStore, "saved" | "draft">): KeymapLayer[] {
  const saved = s.saved;
  if (!saved) return [];
  return LAYERS.filter((l) => !sameLayer(s.draft[l], saved[l]));
}

/** The action a key sends when assigned keyboard usage `code`. */
export function usageAction(code: number, modifiers = 0): KeyActionInfo {
  if (code >= 0xe0 && code <= 0xe7) return { kind: "key", modifiers: modifiers | (1 << (code - 0xe0)), code: 0 };
  return { kind: "key", modifiers, code };
}

/**
 * Canonical form, as the backend stores it: on the base layer a key
 * assigned its own usage is the default (it sends the same either way).
 */
export function normalize(layer: KeymapLayer, keyHid: number, action: KeyActionInfo): KeyActionInfo {
  if (layer === "base" && sameAction(action, usageAction(keyHid))) return { kind: "default" };
  return action;
}
