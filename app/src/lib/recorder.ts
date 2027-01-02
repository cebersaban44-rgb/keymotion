// The recording of a macro that is going on, on Macros or Key mapping. It is
// not in the macro list until it is used: the list can be read again
// meanwhile (a profile that changes by itself), and half a recording must not
// be saved. Nothing recorded is lost: leaving the page keeps it as a macro no
// key plays.

import { create } from "zustand";
import type { MacroStepInfo } from "../bindings/MacroStepInfo";
import { useMacros } from "./macros";
import { atSpeed, ROUND_END, speedForMore, speedOf } from "./macroSpeed";
import { Take, type TakeRules } from "./recording";

/** What a recording is for: a new macro, all of an existing one, or more
 *  steps at its end. */
export type For = { kind: "new" } | { kind: "again" | "more"; slot: number };

interface Recorder {
  /** `null`: no recording is open. */
  take: {
    for: For;
    phase: "ready" | "on" | "done";
    steps: MacroStepInfo[];
    /** It ended because there was no room for more keys. */
    full: boolean;
  } | null;
  open: (what: For) => void;
  start: () => void;
  /** So far, while it goes on. */
  heard: (steps: MacroStepInfo[]) => void;
  /** It is over, and its waits are short from now on (lib/macroSpeed.ts);
   *  keys at the end of a macro run as fast as it does. */
  end: (steps: MacroStepInfo[], full?: boolean) => void;
  /** The speed chosen for it. */
  change: (steps: MacroStepInfo[]) => void;
  /** Drop it. */
  cancel: () => void;
  /** Put it in the list; the macro's slot. `word`: "Macro", for its name. */
  use: (name: string, word: string) => number | null;
}

export const useRecorder = create<Recorder>((set, get) => {
  const patch = (p: Partial<NonNullable<Recorder["take"]>>) => {
    const { take } = get();
    if (take) set({ take: { ...take, ...p } });
  };
  return {
    take: null,
    open: (what) => set({ take: { for: what, phase: "ready", steps: [], full: false } }),
    start: () => patch({ phase: "on", steps: [], full: false }),
    heard: (steps) => patch({ steps }),
    // Nothing was pressed: it can begin again.
    end: (steps, full = false) => {
      const what = get().take?.for;
      const speed = what?.kind === "more" ? speedForMore(useMacros.getState().draft[what.slot]?.steps ?? []) : "fast";
      patch({ phase: steps.length > 0 ? "done" : "ready", steps: atSpeed(steps, speed), full });
    },
    change: (steps) => patch({ steps }),
    cancel: () => set({ take: null }),
    use: (name, word) => {
      const { take } = get();
      set({ take: null });
      if (!take || take.steps.length === 0) return null;
      const { create: add, setSteps, draft } = useMacros.getState();
      const { steps, for: what } = take;
      if (what.kind === "new" || !draft[what.slot]) return add({ name, steps }, word);
      const had = draft[what.slot]!.steps;
      setSteps(what.slot, what.kind === "more" ? joined(had, steps) : steps);
      return what.slot;
    },
  };
});

/** `more` at the end of a macro, all of it as fast as the macro is. Waits set
 *  by hand stay as they are. */
const joined = (had: MacroStepInfo[], more: MacroStepInfo[]): MacroStepInfo[] => {
  const all = [...had, ...more];
  return speedOf(had) === "own" ? all : atSpeed(all, speedForMore(had));
};

/** The page is left: what was recorded for now is kept as a macro of its own,
 *  never in the place of another. */
export function keepRecording(word: string) {
  const { take } = useRecorder.getState();
  if (!take) return;
  useRecorder.setState({ take: null });
  if (take.steps.length > 0) useMacros.getState().create({ name: "", steps: take.steps }, word);
}

/** The Windows keys (`KeyboardEvent.code`): they end a recording. With them
 *  Windows does things of its own, and a macro that presses one opens Start. */
const WIN_KEYS: ReadonlySet<string> = new Set(["MetaLeft", "MetaRight", "OSLeft", "OSRight"]);

/** Listen to the keys until the recording ends: by `stop`, the Windows key,
 *  another window in front, or no more room. Every key goes to the recording,
 *  also Tab, Enter and Escape. Returns `stop`. */
export function listen(rules: Omit<TakeRules, "end">, codeOf: (code: string) => number | undefined): () => void {
  const take = new Take({ ...rules, end: ROUND_END });
  const { heard, end } = useRecorder.getState();
  let over = false;
  const stop = (full = false) => {
    if (over) return;
    over = true;
    window.removeEventListener("keydown", down, true);
    window.removeEventListener("keyup", up, true);
    window.removeEventListener("blur", away);
    take.stop(performance.now());
    end(take.all, full);
  };
  const away = () => stop();
  const down = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (WIN_KEYS.has(e.code)) return stop();
    const code = codeOf(e.code);
    if (e.repeat || code === undefined) return;
    if (!take.down(code, performance.now())) return stop(true);
    heard(take.all);
  };
  const up = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const code = codeOf(e.code);
    if (code === undefined) return;
    take.up(code, performance.now());
    heard(take.all);
  };
  window.addEventListener("keydown", down, true);
  window.addEventListener("keyup", up, true);
  window.addEventListener("blur", away);
  return () => stop();
}
