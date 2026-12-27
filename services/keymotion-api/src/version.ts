// Versions as the app compares them (semver, as in remote.rs and the
// updater), for deciding which one is newer.

export interface Version {
  core: [number, number, number];
  /** The parts of a test version's suffix: `beta`, `1` in 1.5.0-beta.1. */
  pre: string[];
}

/** `1.4.1`, `v1.4.1` (the updater takes both) or `1.5.0-beta.1`; null for anything else. */
export function parseVersion(text: unknown): Version | null {
  if (typeof text !== "string" || text.length > 64) return null;
  const m = text.match(/^v?(\d{1,6})\.(\d{1,6})\.(\d{1,6})(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z.-]+)?$/);
  return m && { core: [Number(m[1]), Number(m[2]), Number(m[3])], pre: m[4]?.split(".") ?? [] };
}

/** Below 0 when `a` is older than `b`, 0 when they are the same, above 0 when it is newer. */
export function compareVersions(a: Version, b: Version): number {
  for (let i = 0; i < 3; i++) if (a.core[i] !== b.core[i]) return a.core[i] - b.core[i];
  // A test version comes before the version it tests.
  if (!a.pre.length || !b.pre.length) return b.pre.length - a.pre.length;
  for (let i = 0; i < Math.min(a.pre.length, b.pre.length); i++) {
    const [x, y] = [a.pre[i], b.pre[i]];
    if (x === y) continue;
    const [xNumber, yNumber] = [/^\d+$/.test(x), /^\d+$/.test(y)];
    if (xNumber && yNumber) return Number(x) - Number(y);
    // Numbers come before words.
    if (xNumber !== yNumber) return xNumber ? -1 : 1;
    return x < y ? -1 : 1;
  }
  return a.pre.length - b.pre.length;
}
