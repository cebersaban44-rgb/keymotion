// The feature registry (crates/kb-features), as `cargo test` exports it.
// Pages, locks and texts ask it instead of keeping their own lists.

import type { Feature } from "../bindings/Feature";
import type { FeatureId } from "../bindings/FeatureId";
import type { FeatureInfo } from "../bindings/FeatureInfo";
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
 * current connection) has what `id` needs. A feature that needs nothing of
 * the model (profiles, backups) is always available here.
 */
export function featureAvailable(id: FeatureId, offered: readonly Feature[] | undefined): boolean {
  const needs = featureInfo(id).needs;
  return needs === null || !!offered?.includes(needs as Feature);
}
