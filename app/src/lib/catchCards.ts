// Card A (plan Konu 3.1): a keyboard Keymotion doesn't know. "Not now"
// puts its card away for that model and firmware (its fingerprint); a dot
// beside the Overview in the pane on the left brings it back. Kept in the
// window's storage, like the UI's other preferences. Cards B and C keep
// theirs with the test guide's progress (lib/aaGuide.ts).

import { create } from "zustand";
import type { IdentityInfo } from "../bindings/IdentityInfo";
import { askUnsupported, readIdentity } from "./ipc";

const KEY = "ks.catch.dismissed.v1";

function load(): string[] {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(raw) ? raw.filter((x): x is string => typeof x === "string").slice(-50) : [];
  } catch {
    return [];
  }
}

function persist(list: string[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
  } catch {
    /* storage unavailable: the card stays away until the app closes */
  }
}

interface CatchStore {
  /** Fingerprints of the keyboards whose card was put away. */
  dismissed: string[];
  /** Identity reads running, by keyboard id. */
  reading: Record<string, boolean>;
  /** The keyboard didn't answer, by keyboard id (this session). */
  readFailed: Record<string, boolean>;
  /** What each keyboard said, by keyboard id (the backend lists it with
   *  the keyboard too; this shows it at once). */
  read: Record<string, IdentityInfo>;
}

export const useCatch = create<CatchStore>(() => ({ dismissed: load(), reading: {}, readFailed: {}, read: {} }));

export function dismissCard(fingerprint: string) {
  const dismissed = [...useCatch.getState().dismissed.filter((f) => f !== fingerprint), fingerprint];
  persist(dismissed);
  useCatch.setState({ dismissed });
}

/** Every card put away comes back (the dot beside the Overview). */
export function cardsBack(fingerprints: string[]) {
  const dismissed = useCatch.getState().dismissed.filter((f) => !fingerprints.includes(f));
  persist(dismissed);
  useCatch.setState({ dismissed });
}

/** Ask a keyboard of a kind Keymotion recognizes what it is, before its
 *  details are shown and sent. One that says nothing, or can't be asked now,
 *  is no reason to stop: the text then says so. */
export async function askWhatItIs(id: string): Promise<void> {
  useCatch.setState((s) => ({ reading: { ...s.reading, [id]: true } }));
  try {
    await askUnsupported(id);
  } catch (e) {
    console.warn("the keyboard was not asked what it is", e);
  } finally {
    useCatch.setState((s) => ({ reading: { ...s.reading, [id]: false } }));
  }
}

/** Read the keyboard's identity because the user asked (its device
 *  information, one read, nothing changes on it). The backend keeps the
 *  answer and lists it with the keyboard. */
export async function askIdentity(id: string): Promise<IdentityInfo | null> {
  useCatch.setState((s) => ({ reading: { ...s.reading, [id]: true }, readFailed: { ...s.readFailed, [id]: false } }));
  try {
    const info = await readIdentity(id);
    useCatch.setState((s) => ({ read: { ...s.read, [id]: info } }));
    return info;
  } catch (e) {
    console.error("identity not read", e);
    useCatch.setState((s) => ({ readFailed: { ...s.readFailed, [id]: true } }));
    return null;
  } finally {
    useCatch.setState((s) => ({ reading: { ...s.reading, [id]: false } }));
  }
}
