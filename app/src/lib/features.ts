// The feature registry (crates/kb-features), as `cargo test` exports it.
// Pages, locks and texts ask it instead of keeping their own lists.

import type { Connection } from "../bindings/Connection";
import type { Feature } from "../bindings/Feature";
import type { FeatureId } from "../bindings/FeatureId";
import type { FeatureInfo } from "../bindings/FeatureInfo";
import type { FeatureReason } from "../bindings/FeatureReason";
import type { FeatureRow } from "../bindings/FeatureRow";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { ModeInfo } from "../bindings/ModeInfo";
import type { UnlockStep } from "../bindings/UnlockStep";
import registry from "../bindings/features.json";

/** Every feature, in registry order. */
export const FEATURES = registry as FeatureInfo[];

const BY_ID = new Map(FEATURES.map((f) => [f.id, f]));

/** The registry entry of `id`. */
export function featureInfo(id: FeatureId): FeatureInfo {
  const f = BY_ID.get(id);
  if (!f) throw new Error(`feature ${id} is not in the registry`);
  return f;
}

/**
 * Whether a keyboard that offers `offered` (its model capabilities in the
 * current connection) has what `id` needs, and the app offers `id` over that
 * connection (the 2.4 GHz receiver offers the lighting capability for its
 * effects, never for the live lights). A feature that needs nothing of the
 * model (profiles, backups) is always available here.
 */
export function featureAvailable(
  id: FeatureId,
  offered: readonly Feature[] | undefined,
  connection?: Connection,
): boolean {
  const f = featureInfo(id);
  if (connection && f.needs !== null && !f.connections.includes(connection)) return false;
  return f.needs === null || !!offered?.includes(f.needs as Feature);
}

/** The connections in the order the app shows them. */
export const CONNECTIONS: readonly Connection[] = ["usb", "dongle", "bluetooth"];

/**
 * Whether `id` works on `kb` now, and if not, why:
 * - `connection`: the app does not offer it on this connection (the
 *   registry's `connections`, or this connection's mode lacks what it
 *   needs). `works`: the connections where it would; `stored`: what it
 *   saved on the keyboard was seen to keep working here (the registry's
 *   `storedWorksOn`; Bluetooth has no vendor channel, but the keyboard
 *   keeps its settings).
 * - `capability`: this keyboard does not have what it needs at all.
 */
export type FeatureState =
  | { ok: true }
  | { ok: false; reason: "connection"; works: Connection[]; stored: boolean }
  | { ok: false; reason: "capability" };

/** What the app offers on `connection` of a keyboard with these modes. */
function offeredOn(f: FeatureInfo, connection: Connection, modes: readonly ModeInfo[]): boolean {
  if (!f.connections.includes(connection)) return false;
  const mode = modes.find((m) => m.connection === connection);
  return !!mode && (f.needs === null || mode.features.includes(f.needs as Feature));
}

/** A feature that keeps what it writes on the keyboard (its settings
 *  memory or the screen), not live frames or the clock. */
export function storesOnKeyboard(f: FeatureInfo): boolean {
  return f.writes.length > 0 && f.writes.every((w) => w === "flash" || w === "screen");
}

export function featureState(id: FeatureId, kb: KeyboardInfo): FeatureState {
  const f = featureInfo(id);
  // Live lights and the mirror work key by key: nothing to draw on without
  // the key layout; and a family may show none (catch.rs `feature_states`).
  const live = f.writes.includes("live");
  if (kb.connection === "usb" && (((id === "mirror" || live) && !kb.geometry) || (live && !kb.facts.liveLights))) {
    return { ok: false, reason: "capability" };
  }
  if (featureAvailable(id, kb.features) && f.connections.includes(kb.connection)) return { ok: true };
  const works = CONNECTIONS.filter((c) => c !== kb.connection && offeredOn(f, c, kb.modes));
  if (works.length === 0) return { ok: false, reason: "capability" };
  return { ok: false, reason: "connection", works, stored: f.storedWorksOn.includes(kb.connection) };
}

/** One cell of the Connection page's table. `effect`: of the lighting row,
 *  only the built-in effects (the 2.4 GHz receiver: no per-key table);
 *  `saved`: changed elsewhere, but what is saved on the keyboard works here;
 *  `last`: the last reading from another connection (the battery on the
 *  cable). */
export type RowCell = "yes" | "effect" | "saved" | "last" | "no";

/** The Connection page's rows, in this order (a new row in the registry
 *  does not compile until it has a place here). */
const ROW_ORDER: Record<FeatureRow, number> = {
  lighting: 0,
  keymap: 1,
  macros: 2,
  screen: 3,
  settings: 4,
  clock: 5,
  live: 6,
  battery: 7,
};

/** The rows of the registry that apply to a keyboard with these modes, each
 *  with its cell per connection. */
export function connectionRows(modes: readonly ModeInfo[]): { row: FeatureRow; cell: (c: Connection) => RowCell }[] {
  const rows = new Map<FeatureRow, FeatureInfo[]>();
  for (const f of FEATURES) {
    if (f.row) rows.set(f.row, [...(rows.get(f.row) ?? []), f]);
  }
  const anywhere = (fs: FeatureInfo[]) => fs.some((f) => CONNECTIONS.some((c) => offeredOn(f, c, modes)));
  return [...rows.entries()]
    .filter(([, fs]) => anywhere(fs))
    .sort(([a], [b]) => ROW_ORDER[a] - ROW_ORDER[b])
    .map(([row, fs]) => ({
      row,
      cell: (c: Connection): RowCell => {
        if (fs.some((f) => offeredOn(f, c, modes))) {
          return row === "lighting" && !fs.every((f) => offeredOn(f, c, modes)) ? "effect" : "yes";
        }
        // What the keyboard keeps was seen to work on this connection.
        if (fs.every((f) => f.storedWorksOn.includes(c))) return "saved";
        // Over USB a keyboard of the "04 xx" family reports no battery:
        // the last Bluetooth reading is shown instead.
        if (row === "battery" && c === "usb") return "last";
        return "no";
      },
    }));
}

/**
 * Why `id` can't be used on `kb` right now (the backend's "reason" code,
 * `KeyboardInfo.featureStates`), or `null` when it can. Without a keyboard,
 * or for a keyboard the backend described before 1.4, nothing is said.
 */
export function featureReason(kb: KeyboardInfo | null | undefined, id: FeatureId): FeatureReason | null {
  return kb?.featureStates?.find((s) => s.id === id)?.reason ?? null;
}

/** Whether the keyboard on the cable is one that can't do `id` at all: a
 *  cable changes nothing, and its page says why. Not the stand-in shown
 *  while nothing is connected (lib/offline.ts). */
export function lacks(kb: KeyboardInfo | null | undefined, id: FeatureId): boolean {
  if (!kb || kb.connection !== "usb" || kb.key === "offline") return false;
  const state = featureState(id, kb);
  return !state.ok && state.reason === "capability";
}

/** No live light ever shows on the keys of the keyboard on the cable (music,
 *  gauges, a game's, the focus timer's, an agent's): it has no lights, where
 *  its keys are isn't known, or its family shows none
 *  (`KeyboardFacts.liveLights`). The pages say so and can't turn one on for it;
 *  what is on stays on for its owner's other keyboards. */
export const lacksLive = (kb: KeyboardInfo | null | undefined): boolean => lacks(kb, "gauges");

/** The light of `id` doesn't show on the keyboard on the cable for now: nobody
 *  has tried it there, it is paused, or the keyboard doesn't answer. It can
 *  still be turned on. */
export function lightWaits(kb: KeyboardInfo | null | undefined, id: FeatureId): boolean {
  if (!kb || kb.connection !== "usb" || lacksLive(kb)) return false;
  const reason = featureReason(kb, id);
  return kb.stalled || reason === "untested" || reason === "paused";
}

/** A keyboard is there and no card can show on it: it has no screen, or none
 *  the cards are drawn for. The pages leave the cards out then, and what is
 *  set for another keyboard stays. Without a keyboard nothing is left out. */
export function lacksCards(kb: KeyboardInfo | null | undefined): boolean {
  return !!kb && kb.key !== "offline" && (!kb.screen || featureReason(kb, "screen.live") === "unsupported");
}

/** Nobody has seen a way of writing work on it yet, so it is asked nothing on
 *  its own (device.rs `all_locked`; a restore is the guide's way out). */
export function nothingOpen(kb: KeyboardInfo): boolean {
  return kb.trial?.standing === "untested" && !kb.trial.trying && kb.trial.open.every((s) => s === "restore");
}

/** Whether `id` waits for the test guide on `kb` (a model nobody tried). */
export function featureUntested(kb: KeyboardInfo | null | undefined, id: FeatureId): boolean {
  return featureReason(kb, id) === "untested";
}

/** The guide step that opens `id` (its own, else the first of what it
 *  writes through). */
export function unlockStepOf(id: FeatureId): UnlockStep | null {
  const f = featureInfo(id);
  if (f.guideStep) return f.guideStep;
  for (const v of f.via) {
    const s = featureInfo(v).guideStep;
    if (s) return s;
  }
  return null;
}

/** Pages that never show the guide's lock as a whole: they hold
 *  information (the Overview, Connection) or the app's own settings; their
 *  rows that write say it themselves (the clock, restoring a backup). */
const NEVER_LOCKED = new Set(["overview", "connection", "settings"]);

/**
 * The features that write to the keyboard from `page` (the registry's
 * `pages`): on a model nobody tried, the page shows the guide's lock while
 * every one of them waits, and a note for the first that does.
 */
export function writingFeaturesOf(page: string): FeatureId[] {
  if (NEVER_LOCKED.has(page)) return [];
  return FEATURES.filter((f) => f.pages.includes(page) && f.writes.length > 0).map((f) => f.id);
}
