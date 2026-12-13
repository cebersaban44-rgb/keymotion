// The feature registry (crates/kb-features), as `cargo test` exports it.
// Pages, locks and texts ask it instead of keeping their own lists.

import type { Connection } from "../bindings/Connection";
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
