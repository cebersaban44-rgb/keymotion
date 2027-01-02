// One save for macros and the keys that play them: what of the two goes to
// the keyboard, in which order, and what is said when only the first part
// went. lib/keysAndMacros.ts calls it for both pages.
//
// No imports but types: tools/joint-save.test.mjs runs this file in Node.

import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeymapLayer } from "../bindings/KeymapLayer";
import type { MacroInfo } from "../bindings/MacroInfo";

export type Part = "macros" | "keys";

type Layers = Record<KeymapLayer, Record<number, KeyActionInfo>>;
type Slots = readonly (MacroInfo | null)[];

/** Places that hold a macro in `saved` and none in `draft`. */
export const deletedSlots = (saved: Slots, draft: Slots): number[] =>
  saved.flatMap((m, slot) => (m && !draft[slot] ? [slot] : []));

const LAYERS = ["base", "fn"] as const;

/** The macro places the keys of `layers` play. */
export const playedSlots = (layers: Layers): Set<number> =>
  new Set(LAYERS.flatMap((l) => Object.values(layers[l]).flatMap((a) => (a.kind === "macro" ? [a.slot] : []))));

export interface SaveState {
  macros: {
    saved: Slots;
    draft: Slots;
    /** Places that differ. */
    dirty: readonly number[];
    /** The last write was cut off. */
    unsure: boolean;
    /** Why they can't be written now. */
    blocked: string | null;
  };
  keys: {
    saved: Layers;
    draft: Layers;
    /** The keyboard, or this computer's list of quick actions, lacks some. */
    pending: boolean;
    /** Keys with something else than they had. */
    dirty: readonly { layer: KeymapLayer; led: number }[];
    blocked: string | null;
  };
}

export interface SavePlan {
  /** What a save writes, in this order. */
  parts: Part[];
  /** Why a save isn't possible although something is pending. */
  blocked: string | null;
}

/**
 * What a save would do. No key is ever left on an empty place:
 * - Macros were added or changed: the macros first. If the keys fail then,
 *   they still do what they did.
 * - One was deleted: the keys first. If the macros fail then, the deleted one
 *   only stays in the memory.
 * A part that can't be written waits, and the other one goes, unless it needs
 * the one that waits.
 */
export function savePlan({ macros, keys }: SaveState): SavePlan {
  const gone = deletedSlots(macros.saved, macros.draft);
  const order: Part[] = gone.length > 0 ? ["keys", "macros"] : ["macros", "keys"];
  const pending = { macros: macros.dirty.length > 0 || macros.unsure, keys: keys.pending };
  const shut = order.filter((p) => pending[p] && (p === "macros" ? macros.blocked : keys.blocked) !== null);
  const parts = order.filter((p) => pending[p] && !shut.includes(p));
  if (shut.length === 0) return { parts, blocked: null };
  const why = (shut[0] === "macros" ? macros.blocked : keys.blocked) as string;
  if (parts.length === 0) return { parts: [], blocked: why };
  const needs =
    shut[0] === "macros"
      ? // A key that gets a macro the keyboard doesn't have as it is now.
        keys.dirty.some(({ layer, led }) => {
          const a = keys.draft[layer][led];
          return a?.kind === "macro" && macros.dirty.includes(a.slot);
        })
      : // A macro that goes while a key of the keyboard still plays it.
        gone.some((slot) => playedSlots(keys.saved).has(slot));
  return needs ? { parts: [], blocked: why } : { parts, blocked: null };
}

/** Only the first part of a save went. Its text is the second's error. */
export class PartlySaved extends Error {
  readonly done: Part;
  /** The macros that went stay on this computer until a key has them. */
  here = false;
  /** A key that went runs a macro the keyboard doesn't have yet. */
  waits = false;
  constructor(done: Part, cause: unknown) {
    super(cause instanceof Error ? cause.message : String(cause), { cause });
    this.name = "PartlySaved";
    this.done = done;
  }
}

/** How one part is written. */
export interface PartWriter {
  write: (skipKeyCheck: boolean) => Promise<void>;
  /** Read the record again after the other part was written: on SparkLink the
   *  keyboard's mark for the keys covers the macros' heads too, and the other
   *  way round. Fails when the keyboard holds something else by now than the
   *  edits were made against. */
  again: () => Promise<void>;
}

/** Write `parts` in order. Held keys are asked about before the first only:
 *  the second belongs to it. */
export async function saveParts(parts: readonly Part[], writers: Record<Part, PartWriter>, skipKeyCheck = false): Promise<void> {
  let done: Part | null = null;
  for (const part of parts) {
    try {
      if (done) await writers[part].again();
      await writers[part].write(skipKeyCheck || done !== null);
    } catch (e) {
      throw done ? new PartlySaved(done, e) : e;
    }
    done = part;
  }
}
