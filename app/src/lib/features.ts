// The feature registry (crates/kb-features), as `cargo test` exports it.
// Pages, locks and texts ask it instead of keeping their own lists.

import type { Connection } from "../bindings/Connection";
import type { Feature } from "../bindings/Feature";
import type { FeatureId } from "../bindings/FeatureId";
import type { FeatureInfo } from "../bindings/FeatureInfo";
import type { FeatureReason } from "../bindings/FeatureReason";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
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

/**
 * Why `id` can't be used on `kb` right now (the backend's "reason" code,
 * `KeyboardInfo.featureStates`), or `null` when it can. Without a keyboard,
 * or for a keyboard the backend described before 1.4, nothing is said.
 */
export function featureReason(kb: KeyboardInfo | null | undefined, id: FeatureId): FeatureReason | null {
  return kb?.featureStates?.find((s) => s.id === id)?.reason ?? null;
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
