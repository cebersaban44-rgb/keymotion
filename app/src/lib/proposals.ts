// Changes of the keys that an AI agent proposes (`keymotion-cli keymap
// propose`): the backend asks whether they can be made, this page answers by
// the rules its own buttons go by, and the strip on Key mapping shows them.
//
// Nothing of a proposal is among the unsaved changes before "Open the
// proposal" is clicked: somebody who saves their own changes never saves one
// they have not seen. Opened, it is like any change made by hand: the save
// bar saves it or takes it back. What became of it is told to the agent.

import { create } from "zustand";
import type { AgentKeyChange } from "../bindings/AgentKeyChange";
import type { AgentKeyNow } from "../bindings/AgentKeyNow";
import type { AgentKeyOpens } from "../bindings/AgentKeyOpens";
import type { AgentKeysAnswer } from "../bindings/AgentKeysAnswer";
import type { AgentKeysAsk } from "../bindings/AgentKeysAsk";
import type { AgentKeyWhy } from "../bindings/AgentKeyWhy";
import type { AgentPress } from "../bindings/AgentPress";
import type { AgentProposal } from "../bindings/AgentProposal";
import type { AgentProposalEnd } from "../bindings/AgentProposalEnd";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeyActionSupport } from "../bindings/KeyActionSupport";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyGeo } from "../bindings/KeyGeo";
import type { MacroStepInfo } from "../bindings/MacroStepInfo";
import { aaStatusOf, writeBlock } from "./aa";
import { hasRoom } from "./changedKeys";
import { follow } from "./follow";
import { tNow } from "./i18n";
import { codeFromHid } from "./hidCodes";
import { allowProposalsAgain, answerAgentKeys, getAgentProposal, onAgentKeys, onAgentProposal, tellAgentProposal } from "./ipc";
import { useActions, viewOf, type KeyActionView } from "./keyActions";
import { F13, F24 } from "./keyReach";
import { adoptKeymapRecord, FN_USAGE, LAYERS, normalize, sameAction, useKeymap, type Layers } from "./keymap";
import { dirtyKeys, giveMacro, loadKeysAndMacros, macrosShut, useSaving, type KeyAt } from "./keysAndMacros";
import { useLayout } from "./layout";
import { adoptMacrosRecord, budgetOf, dirtySlots, roomForOne, stepsLeft, useMacros, withNew, type Slots } from "./macros";
import { fast, plain } from "./macroSpeed";
import { pressesOf } from "./recording";
import { activeKeyboard, hasOnCable, useApp } from "./store";

/** A proposal among the unsaved changes: who made it stays with them, also
 *  over a start of the app, until they are saved or taken back. */
export interface Opened {
  id: string;
  agent: string;
  recordId: string;
  /** What each key gets; of a macro, its steps. */
  keys: (KeyAt & { action: KeyActionInfo; steps: MacroStepInfo[] | null })[];
}

interface Proposals {
  /** The one that waits to be opened. */
  waiting: AgentProposal | null;
  opened: Opened | null;
  /** Why the last one is gone, and nothing has changed: said in its place,
   *  until the page was left. After a "no" agents rest for an hour, unless
   *  they are allowed again. */
  gone: AgentProposalEnd | "declined" | "outdated" | "allowed" | null;
}

const KEY = "ks.proposal.v1";

function kept(): Opened | null {
  try {
    const o = JSON.parse(localStorage.getItem(KEY) ?? "null") as Opened | null;
    return o && typeof o.agent === "string" && Array.isArray(o.keys) ? o : null;
  } catch {
    return null;
  }
}

function keep(opened: Opened | null) {
  try {
    if (opened) localStorage.setItem(KEY, JSON.stringify(opened));
    else localStorage.removeItem(KEY);
  } catch {
    /* per-machine convenience only */
  }
}

export const useProposals = create<Proposals>(() => ({ waiting: null, opened: kept(), gone: null }));

// -------------------------------------------------------------- the macro

/** A wait above every one that `fast` leaves. */
const LONG = 200;

/** The steps of presses one after another, each let go before the next, as
 *  fast as a recorded macro runs (lib/macroSpeed.ts). */
export function stepsOf(presses: readonly AgentPress[]): MacroStepInfo[] {
  const steps = presses.flatMap(({ modifiers, code }): MacroStepInfo[] => {
    const held = [0, 1, 2, 3, 4, 5, 6, 7].filter((bit) => modifiers & (1 << bit)).map((bit) => 0xe0 + bit);
    const down = code ? [...held, code] : held;
    return [
      ...down.map((c): MacroStepInfo => ({ kind: "key-down", code: c, delayMs: LONG })),
      ...down.toReversed().map((c): MacroStepInfo => ({ kind: "key-up", code: c, delayMs: LONG })),
    ];
  });
  return plain(fast(steps.map((s, i) => (i === steps.length - 1 ? { ...s, delayMs: 0 } : s))));
}

const samePresses = (a: readonly MacroStepInfo[], b: readonly MacroStepInfo[]) =>
  a.length === b.length && a.every((s, i) => s.kind === b[i]!.kind && s.code === b[i]!.code);

// -------------------------------------------------------------- the rules

const keyOf = (kb: KeyboardInfo, id: string): KeyGeo | undefined => kb.geometry?.keys.find((k) => k.id === id);

/** Keys that go back to their default first: they make room for the others
 *  where only so many can be changed. */
const inOrder = (changes: readonly AgentKeyChange[]): number[] => {
  const frees = (c: AgentKeyChange) => c.job.kind === "action" && c.job.action.kind === "default";
  const all = changes.map((_, i) => i);
  return [...all.filter((i) => frees(changes[i]!)), ...all.filter((i) => !frees(changes[i]!))];
};

/** Whether the keyboard takes `a`, as the picker offers it. */
function takes(s: KeyActionSupport, a: KeyActionInfo): boolean {
  switch (a.kind) {
    case "default":
      return true;
    case "disabled":
      return s.disabled;
    case "mouse":
      return s.mouse && (a.button !== "double-click" || s.doubleClick);
    case "wheel":
      return s.mouse;
    case "media":
      return !s.media || s.media.includes(a.usage);
    case "macro":
      return false;
    case "key": {
      const held = [0, 1, 2, 3, 4, 5, 6, 7].filter((bit) => a.modifiers & (1 << bit)).map((bit) => 0xe0 + bit);
      const sent = a.code ? [...held, a.code] : held;
      if (sent.length > 1 && !s.shortcuts) return false;
      return sent.every((c) => !s.missingKeys.includes(c) && (s.highFKeys || c < F13 || c > F24));
    }
  }
}

/** For each change: that the keyboard does it already, why it can't be made,
 *  or `null` when it can. By what the keyboard has: nothing else is unsaved
 *  when a proposal is opened. */
export function verdictsOn(kb: KeyboardInfo, changes: readonly AgentKeyChange[]): ("same" | AgentKeyWhy | null)[] {
  const keys = useKeymap.getState();
  const macros = useMacros.getState();
  const support = kb.limits.keyActions;
  const rule = kb.limits.macroBudget;
  const saved: Layers = keys.saved ?? { base: {}, fn: {} };
  const after = { base: { ...saved.base }, fn: { ...saved.fn } };
  const fnClosed = !support.fnLayer || (aaStatusOf(kb)?.fnLayerClosed ?? false);
  const noMacros = !hasOnCable(kb, "macros") || !!macrosShut(kb, tNow) || !!writeBlock(kb, tNow, "macros");
  const slots = { ...macros, draft: macros.saved ?? [] };
  const verdict = ({ key, layer, job }: AgentKeyChange): "same" | AgentKeyWhy | null => {
    const k = keyOf(kb, key);
    if (!k) return "no-key";
    if (k.hid === FN_USAGE) return "fn-key";
    if (layer === "fn" && fnClosed) return "no-fn-layer";
    if (keys.fixed[layer].includes(k.led)) return "fixed";
    const has = saved[layer][k.led];
    if (job.kind === "macro") {
      const steps = stepsOf(job.presses);
      if (has?.kind === "macro" && samePresses(macros.saved?.[has.slot]?.steps ?? [], steps)) return "same";
      if (noMacros) return "no-macros";
      if (!hasRoom(after[layer], k.led, kb.limits.changedKeys)) return "full";
      const budget = budgetOf(rule, macros.limits.budget, kb.device?.macroBytes);
      if (!roomForOne(slots, rule, budget) || stepsLeft(slots, rule, budget, null) < steps.length) return "macro-room";
      const made = withNew(slots, rule, { name: job.name, steps });
      if (!made) return "macro-room";
      slots.draft = made.draft;
      after[layer][k.led] = { kind: "macro", slot: made.slot, mode: "once", count: 1 };
      return null;
    }
    const action = normalize(layer, k.hid, job.action);
    if (sameAction(has, action)) return "same";
    if (action.kind === "default") {
      if (keys.pinned[layer].includes(k.led)) return "no-default";
      delete after[layer][k.led];
      return null;
    }
    if (!takes(support, action)) return "kind";
    if (!hasRoom(after[layer], k.led, kb.limits.changedKeys)) return "full";
    after[layer][k.led] = action;
    return null;
  };
  const out: ("same" | AgentKeyWhy | null)[] = [];
  for (const i of inOrder(changes)) out[i] = verdict(changes[i]!);
  return out;
}

/** Letters, digits, signs, Enter, Backspace, Space, Delete (Ctrl + Alt +
 *  Delete), Ctrl, Shift, Alt and Win: without one of them somebody may not get
 *  into Windows. */
const signsIn = (hid: number): boolean =>
  (hid >= 0x04 && hid <= 0x28) ||
  hid === 0x2a ||
  (hid >= 0x2c && hid <= 0x38) ||
  hid === 0x4c ||
  hid === 0x64 ||
  (hid >= 0xe0 && hid <= 0xe7);

/** The one key that `action` is, on the key `k`; `null` when it is more or
 *  something else. */
function keyIn(k: KeyGeo, action: KeyActionInfo | undefined): number | null {
  if (!action || action.kind === "default") return k.hid;
  if (action.kind !== "key") return null;
  if (action.modifiers === 0) return action.code;
  const bit = Math.log2(action.modifiers);
  return action.code === 0 && Number.isInteger(bit) ? 0xe0 + bit : null;
}

/** The keys that no longer do what they do now, by the proposal, wherever the
 *  keyboard is used: at the Windows sign-in too. Of a letter that the user
 *  moved, the key it is on now, unless it gets another. */
export function keysLost(kb: KeyboardInfo, changes: readonly AgentKeyChange[]): number[] {
  const { saved } = useKeymap.getState();
  const keys = kb.geometry?.keys ?? [];
  const base = new Map(keys.map((k) => [k.led, saved?.base[k.led]]));
  const changed = changes.flatMap(({ key, layer, job }) => {
    const k = keyOf(kb, key);
    if (!k || layer !== "base") return [];
    // A macro is no single key, whatever it presses.
    base.set(k.led, job.kind === "action" ? normalize(layer, k.hid, job.action) : { kind: "disabled" });
    return [k];
  });
  const there = new Set(keys.map((k) => keyIn(k, base.get(k.led))));
  return changed.flatMap((k) => {
    const had = keyIn(k, saved?.base[k.led]);
    const same = had === null || !signsIn(had) || keyIn(k, base.get(k.led)) === had;
    return same || (had !== k.hid && there.has(had)) ? [] : [k.led];
  });
}

const ENTER = [0x28, 0x58];
const [TAB, SPACE, ESCAPE, F10, MENU] = [0x2b, 0x2c, 0x29, 0x43, 0x65];

/** It opens Start, a Windows shortcut or a menu: what comes next chooses there. */
const opensMenu = ({ modifiers, code }: AgentPress): boolean =>
  (modifiers & 0x88) !== 0 || code === MENU || (code === ESCAPE && (modifiers & 0x11) !== 0) || (code === F10 && (modifiers & 0x22) !== 0);

/** It can start a program or a command: it presses Enter, something after a
 *  press with Win, or Space after Tab (a button). */
export const mayStart = (presses: readonly AgentPress[]): boolean =>
  presses.some((p, i) => {
    const before = presses.slice(0, i);
    return ENTER.includes(p.code) || before.some(opensMenu) || (p.code === SPACE && before.some((b) => b.code === TAB));
  });

/** The media keys that open a program: the player, mail, the calculator, the
 *  file manager, the browser. */
export const opensProgram = (job: AgentKeyChange["job"]): boolean =>
  job.kind === "action" && job.action.kind === "media" && [0x183, 0x18a, 0x192, 0x194, 0x221, 0x223, 0x22a].includes(job.action.usage);

// ---------------------------------------------------- what the agent asks

const NOTHING: AgentKeysAnswer = { problem: null, recordId: "", model: "", refused: [], same: [], needsCable: false, keys: [] };

/** What sort of quick action. Its name stays here: of a website it is the
 *  address, with all that is in it. */
function opensOf({ job }: KeyActionView): AgentKeyOpens {
  switch (job?.kind) {
    case "app":
      return "program";
    case "path":
      return job.folder ? "folder" : "file";
    case "web":
      return "site";
    case "text":
    case "focus":
      return job.kind;
    default:
      return "other";
  }
}

/** What the key an action stands for types on the user's layout. */
function typesOf(a: KeyActionInfo): string | null {
  const code = a.kind === "key" ? codeFromHid(a.code) : undefined;
  const types = code && useLayout.getState().map?.get(code);
  return types && [...types].length === 1 ? types : null;
}

/** The keys that do something else than what is printed on them. What is in a
 *  macro, and which program, file, address or text a key has, stays here. */
function keysNow(kb: KeyboardInfo): AgentKeyNow[] {
  const { saved, recordId } = useKeymap.getState();
  const macros = useMacros.getState().saved ?? [];
  const actions = useActions.getState().state;
  return LAYERS.flatMap((layer) =>
    (kb.geometry?.keys ?? []).flatMap((k): AgentKeyNow[] => {
      const action = saved?.[layer][k.led];
      if (!action) return [];
      const macro = action.kind === "macro" ? macros[action.slot] : null;
      const view = viewOf(action, actions, {}, { keyboard: recordId, layer, led: k.led, saved: action });
      return [
        {
          key: k.id,
          layer,
          action,
          types: typesOf(action),
          opens: view && opensOf(view),
          name: macro?.name || null,
          presses: macro ? pressesOf(macro.steps).length : null,
        },
      ];
    }),
  );
}

/** What the page answers a question about the keys. */
export async function answerTo(ask: Pick<AgentKeysAsk, "changes">): Promise<AgentKeysAnswer> {
  const kb = activeKeyboard();
  if (!kb || kb.key === "offline") return { ...NOTHING, problem: "no-keyboard" };
  if (!hasOnCable(kb, "keymap") || !kb.geometry || (ask.changes && writeBlock(kb, tNow, "keymap"))) return { ...NOTHING, problem: "closed" };
  const here = () => useKeymap.getState().recordId === kb.recordId && useMacros.getState().recordId === kb.recordId;
  if (!here()) await loadKeysAndMacros(kb.recordId);
  // On its cable a keyboard is read a moment after it is connected, and the
  // app is started: that is waited for, well within the time an answer has.
  for (let more = onCable(kb) ? 7 : 0; here() && unread(kb); more--) {
    await Promise.all([adoptKeymapRecord(kb.recordId), adoptMacrosRecord(kb.recordId)]);
    if (!unread(kb)) break;
    if (more === 0) return { ...NOTHING, problem: "unread" };
    await new Promise((done) => setTimeout(done, 300));
  }
  // Another keyboard meanwhile.
  if (!here()) return { ...NOTHING, problem: "no-keyboard" };
  const answer = { ...NOTHING, recordId: kb.recordId, model: kb.modelName, needsCable: !onCable(kb) };
  if (!ask.changes) return { ...answer, keys: keysNow(kb) };
  // Also one from before the last start, which the backend knows nothing of.
  if (useProposals.getState().opened?.recordId === kb.recordId) return { ...NOTHING, problem: "unsaved" };
  const verdicts = verdictsOn(kb, ask.changes);
  return {
    ...answer,
    refused: verdicts.flatMap((why, index) => (why && why !== "same" ? [{ index, why }] : [])),
    same: verdicts.flatMap((v, i) => (v === "same" ? [i] : [])),
  };
}

/** It tells what its keys do, and has never been asked: what the app shows of
 *  them is nothing it knows. */
const unread = (kb: KeyboardInfo) => kb.facts.readWhenOpened && useKeymap.getState().readMs === null;

const onCable = (kb: KeyboardInfo) => kb.connection === "usb" && kb.hasCommandChannel;

// ------------------------------------------------------ the user's answer

export type Hindrance = "keyboard" | "edits" | "changed" | "loading" | "unread";

/** Why the proposal can't be opened now. Their own changes are saved or taken
 *  back first: then "Revert" takes back the proposal and nothing else. */
export function hindranceOf(kb: KeyboardInfo, p: AgentProposal): Hindrance | null {
  const keys = useKeymap.getState();
  const macros = useMacros.getState();
  if (p.recordId !== kb.recordId) return "keyboard";
  if (keys.recordId !== kb.recordId || macros.recordId !== kb.recordId || !keys.saved || !macros.saved) return "loading";
  if (unread(kb)) return "unread";
  if (dirtyKeys(keys).length > 0 || Object.keys(keys.chosen).length > 0 || dirtySlots(macros).length > 0) return "edits";
  return verdictsOn(kb, p.changes).some((v) => v && v !== "same") ? "changed" : null;
}

/** "Open the proposal": its keys and macros become unsaved changes, as if
 *  they had been made on the page. Nothing is written. */
export function openProposal(kb: KeyboardInfo, p: AgentProposal): boolean {
  if (useProposals.getState().waiting?.id !== p.id || hindranceOf(kb, p)) return false;
  const verdicts = verdictsOn(kb, p.changes);
  const keys: Opened["keys"] = [];
  for (const i of inOrder(p.changes)) {
    const { key, layer, job } = p.changes[i]!;
    const k = keyOf(kb, key);
    if (!k || verdicts[i] === "same") continue;
    const at = { layer, led: k.led };
    if (job.kind === "macro") {
      const steps = stepsOf(job.presses);
      const slot = useMacros.getState().create({ name: job.name, steps }, tNow("km.macro"));
      if (slot !== null) giveMacro(at, { kind: "macro", slot, mode: "once", count: 1 }, kb);
    } else {
      useKeymap.getState().assign(k.led, normalize(layer, k.hid, job.action), layer);
    }
    const action = useKeymap.getState().draft[layer][k.led] ?? { kind: "default" };
    keys.push({ ...at, action, steps: job.kind === "macro" ? stepsOf(job.presses) : null });
  }
  const opened = { id: p.id, agent: p.agent, recordId: kb.recordId, keys };
  keep(opened);
  useProposals.setState({ waiting: null, opened, gone: null });
  // The layer its first key is on, if none of them is on the open one.
  const first = keys[0];
  if (first && !keys.some((k) => k.layer === useKeymap.getState().layer)) useKeymap.getState().setLayer(first.layer);
  void tellAgentProposal(p.id, "opened").catch(console.error);
  // It fits what the keyboard has already after all.
  settle();
  return true;
}

/** "I don't want it": it goes, and no other one comes for an hour. Where it no
 *  longer fits the keys that is no answer to it, and none rests. */
export function declineProposal(kb: KeyboardInfo, p: AgentProposal) {
  const gone = hindranceOf(kb, p) === "changed" ? "outdated" : "declined";
  useProposals.setState({ waiting: null, gone });
  void tellAgentProposal(p.id, gone).catch(console.error);
}

/** "Allow again": agents may propose before the hour is over. */
export function allowAgain() {
  allowProposalsAgain()
    .then(() => useProposals.setState((s) => (s.gone === "declined" ? { gone: "allowed" } : s)))
    .catch(console.error);
}

const hasKey = (k: Opened["keys"][number], layers: Layers, macros: Slots): boolean => {
  const now = layers[k.layer][k.led];
  if (!k.steps) return sameAction(now, k.action);
  return now?.kind === "macro" && samePresses(macros[now.slot]?.steps ?? [], k.steps);
};

/** Once nothing of it is among the unsaved changes any more: whether its keys
 *  are on the keyboard. */
function settle() {
  const { opened } = useProposals.getState();
  if (!opened || useSaving.getState().running) return;
  const keys = useKeymap.getState();
  const macros = useMacros.getState();
  if (keys.recordId !== opened.recordId || macros.recordId !== opened.recordId || !keys.saved || !macros.saved) return;
  // Something else took its place among the unsaved changes (a backup, another
  // choice for each key): what is there now is no agent's.
  const pending = dirtyKeys(keys).length > 0 || dirtySlots(macros).length > 0;
  if (pending && opened.keys.some((k) => hasKey(k, keys.draft, macros.draft))) return;
  const { saved } = keys;
  const on = opened.keys.filter((k) => hasKey(k, saved, macros.saved ?? [])).length;
  const outcome = on === opened.keys.length ? "saved" : on > 0 ? "partly-saved" : pending ? "outdated" : "declined";
  keep(null);
  useProposals.setState({ opened: null, gone: outcome === "declined" ? outcome : null });
  void tellAgentProposal(opened.id, outcome).catch(console.error);
}

/** Follow the agents' proposals for the whole session, whatever page is
 *  open, and answer what the backend asks. */
export function startProposals(): () => void {
  const offs = [
    follow(getAgentProposal, onAgentProposal, ({ waiting, ended }) => useProposals.setState((s) => ({ waiting, gone: waiting ? null : (ended ?? s.gone) }))),
    useKeymap.subscribe(settle),
    useMacros.subscribe(settle),
    useSaving.subscribe(settle),
    // Read: not there again the next time.
    useApp.subscribe((now, before) => {
      if (before.page === "keymap" && now.page !== "keymap") useProposals.setState({ gone: null });
    }),
  ];
  const asks = onAgentKeys((ask) => {
    answerTo(ask)
      .then((answer) => answerAgentKeys(ask.id, answer))
      .catch(console.error);
  });
  return () => {
    offs.forEach((off) => off());
    asks.then((off) => off()).catch(console.error);
  };
}
