// Quick actions: keys that do something on this computer. The keyboard only
// sends a key no one uses; what it stands for is in the backend's
// actions.json (src-tauri/src/actions). This file knows which keys those
// are, what the backend has for each, and what the user has chosen but not
// saved yet (kept with the key mapping's draft, lib/keymap.ts).

import { create } from "zustand";
import type { ActionInfo } from "../bindings/ActionInfo";
import type { ActionJob } from "../bindings/ActionJob";
import type { ActionsState } from "../bindings/ActionsState";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeymapLayer } from "../bindings/KeymapLayer";
import type { MessageKey } from "./i18n";

/** Media codes 0x1D0–0x1EF, then Ctrl+Alt+Shift with F1–F11
 *  (kb-winsys `action_keys`). */
const FIRST_CODE = 0x1d0;
const CODES = 32;
const SHORTCUT_MODS = 0b0111;
const F1 = 0x3a;
const SHORTCUTS = 11;

/** A key given something new has no slot before it is saved: until then
 *  the draft has a media code no keyboard can send. */
const FRESH = 0x10000;

/** What the user chose for a key, not saved yet. */
export interface NewAction {
  name: string;
  job: ActionJob;
  /** The key sends a shortcut, as its code did not arrive. */
  shortcut?: boolean;
}

/** By the draft's stand-in code (`FRESH` on: a new one) or by slot (a
 *  change to one the key has already). */
export type NewActions = Record<number, NewAction>;

export const isFresh = (a: KeyActionInfo | undefined): boolean => a?.kind === "media" && a.usage >= FRESH;

/** A stand-in for a new action, one no other in `taken` has. */
export function freshKey(taken: NewActions): KeyActionInfo {
  let usage = FRESH;
  while (taken[usage]) usage += 1;
  return { kind: "media", usage };
}

/** The slot a key sends, `null` for every other key. A shortcut's may also
 *  be one the user set up for another program: ask the backend's list. */
export function slotOf(a: KeyActionInfo | undefined): number | null {
  if (a?.kind === "media" && a.usage >= FIRST_CODE && a.usage < FIRST_CODE + CODES) return a.usage - FIRST_CODE;
  if (a?.kind === "key" && a.modifiers === SHORTCUT_MODS && a.code >= F1 && a.code < F1 + SHORTCUTS)
    return CODES + a.code - F1;
  return null;
}

/** What a key with an action is for the UI. */
export interface KeyActionView {
  /** `null`: chosen, not saved yet. */
  slot: number | null;
  /** `null`: this computer has nothing for the key (it was set up on
   *  another one). */
  job: ActionJob | null;
  name: string;
  on: boolean;
  tried: boolean;
  missing: boolean;
  /** Another program has its shortcut. */
  refused: boolean;
  shortcut: boolean;
  /** Set in a later version of the app, or `locked`. */
  newer: boolean;
  /** A text of another Windows account or computer: not to be opened here. */
  locked?: boolean;
}

/** A key of the keyboard whose keys are shown, and what it is known to
 *  have (`saved`). */
export interface KeyAt {
  keyboard: string | null;
  layer: KeymapLayer;
  led: number;
  saved: KeyActionInfo | undefined;
}

/** The key has the code of an action here, but this computer did not give
 *  it that: another one did, and means something else by it. */
export const isStrange = (own: ActionInfo, at: KeyAt): boolean =>
  slotOf(at.saved) === own.slot &&
  !own.keys.some((k) => k.keyboard === at.keyboard && k.fnLayer === (at.layer === "fn") && k.led === at.led);

/** What `a` stands for; `null` when it is not an action's key. `at`: the
 *  key it is on. */
export function viewOf(
  a: KeyActionInfo | undefined,
  state: ActionsState | null,
  chosen: NewActions,
  at?: KeyAt,
): KeyActionView | null {
  const none = { slot: null, job: null, name: "", on: true, tried: false, missing: false, refused: false, shortcut: false, newer: false };
  if (a?.kind === "media" && a.usage >= FRESH) {
    const c = chosen[a.usage];
    return c ? { ...none, ...c, shortcut: !!c.shortcut } : null;
  }
  const slot = slotOf(a);
  if (slot === null || !state) return null;
  const own = state.actions.find((x) => x.slot === slot);
  if (own && !(at && isStrange(own, at))) {
    const edit = chosen[slot];
    return {
      ...none,
      slot,
      job: edit?.job ?? own.job,
      name: edit?.name ?? own.name,
      on: own.on,
      tried: own.tried && !edit,
      missing: own.missing && !edit,
      refused: own.refused,
      shortcut: own.shortcut,
    };
  }
  const newer = own ? undefined : state.newer.find((x) => x.slot === slot);
  if (newer) return { ...none, slot, name: newer.name, newer: true, locked: newer.locked };
  // A code means nothing else; a shortcut without an action is the user's.
  return a?.kind === "media" ? { ...none, slot } : null;
}

export const sameJob = (a: ActionJob, b: ActionJob): boolean => JSON.stringify(a) === JSON.stringify(b);

export const actionIn = (state: ActionsState | null, slot: number | null): ActionInfo | undefined =>
  slot === null ? undefined : state?.actions.find((x) => x.slot === slot);

interface ActionsStore {
  /** The backend's list; `null` until read (App.tsx follows it). */
  state: ActionsState | null;
  set: (state: ActionsState) => void;
}

export const useActions = create<ActionsStore>((set) => ({
  state: null,
  set: (state) => set({ state }),
}));

type T = (key: MessageKey, vars?: Record<string, string | number>) => string;

/** "Opens Spotify", for the selected key, the list and the drawing. */
export function actionSays(v: KeyActionView, t: T): string {
  if (v.locked) return t("act.sel.text");
  if (v.newer) return v.name || t("act.list.newer");
  if (!v.job) return t("act.list.elsewhere");
  if (v.job.kind === "text") return t("act.sel.text");
  return v.job.kind === "focus" ? t("act.focus") : t("act.sel.opens", { name: v.name });
}

/** Longest text a key types (actions/book.rs). */
export const TEXT_MAX = 500;

/** A text as it is kept: on one line, as a line end would press Enter
 *  (kb-winsys `type_text::one_line`). */
export const oneLine = (text: string): string => text.replace(/[\s\u0085]*[\r\n\t\v\f\u0085\u2028\u2029][\s\u0085]*/g, " ");

/** `youtube.com` for `https://youtube.com/`. */
export const siteName = (url: string): string =>
  url.trim().replace(/^https?:\/\//i, "").replace(/^www\./i, "").replace(/\/$/, "");

/** What the backend's `web_address` takes, for the tick beside the box. */
export function webAddressOk(text: string): boolean {
  const v = text.trim();
  if (/[\s"]/.test(v)) return false;
  const m = /^(?:https?:\/\/)?([^/?#]+)/i.exec(v);
  const host = m?.[1] ?? "";
  if (/[@\\]/.test(host) || host.includes("://")) return false;
  const name = host.split(":")[0]!;
  return name.includes(".") && name.split(".").every((part) => part.length > 0) && !/^[a-z]:/i.test(v);
}

/** The name of a chosen file for the list: a program without its ending. */
export const pathName = (name: string): string => name.replace(/\.exe$/i, "");
