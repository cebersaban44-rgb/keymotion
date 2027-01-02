// Recording a macro: which key went down and up when, as steps. Kept apart
// from the macro list until it is used (lib/recorder.ts).
//
// No imports but types: tools/recording.test.mjs runs this file in Node.

import type { MacroBudgetRule } from "../bindings/MacroBudgetRule";
import type { MacroStepInfo } from "../bindings/MacroStepInfo";

export interface TakeRules {
  /** The shortest and the longest wait of a step, in ms. */
  minDelay: number;
  maxDelay: number;
  /** After the last step: the pause before the next round (lib/macroSpeed.ts
   *  `ROUND_END`). */
  end: number;
  /** Room for so many steps. */
  maxSteps: number;
}

/** One recording. A step's wait is the time until the next one. */
export class Take {
  private steps: MacroStepInfo[] = [];
  private held: number[] = [];
  private last = 0;
  private readonly rules: TakeRules;
  constructor(rules: TakeRules) {
    this.rules = rules;
  }

  /** `false`: no room for one more key (each goes down and up again). */
  down(code: number, at: number): boolean {
    if (this.held.includes(code)) return true;
    if (this.steps.length + this.held.length + 2 > this.rules.maxSteps) return false;
    this.held.push(code);
    this.add("key-down", code, at);
    return true;
  }

  up(code: number, at: number): void {
    if (!this.held.includes(code)) return;
    this.held = this.held.filter((c) => c !== code);
    this.add("key-up", code, at);
  }

  /** It ends: what is still held was held until now. */
  stop(at: number): void {
    const before = this.steps[this.steps.length - 1];
    if (before && this.held.length > 0) before.delayMs = this.wait(at - this.last);
  }

  /** The steps so far, with the keys still held let go: a macro never leaves
   *  one down. */
  get all(): MacroStepInfo[] {
    const rest = this.held.map((code): MacroStepInfo => ({ kind: "key-up", code, delayMs: this.rules.minDelay }));
    const all = [...this.steps, ...rest];
    return all.map((s, i) => (i === all.length - 1 ? { ...s, delayMs: this.rules.end } : s));
  }

  private add(kind: MacroStepInfo["kind"], code: number, at: number) {
    const before = this.steps[this.steps.length - 1];
    if (before) before.delayMs = this.wait(at - this.last);
    this.steps.push({ kind, code, delayMs: this.rules.minDelay });
    this.last = at;
  }

  private wait(ms: number): number {
    return Math.min(this.rules.maxDelay, Math.max(this.rules.minDelay, Math.round(ms)));
  }
}

/** The keys (and mouse buttons) pressed, in order. */
export const pressesOf = (steps: readonly MacroStepInfo[]): MacroStepInfo[] => steps.filter((s) => s.kind.endsWith("down"));

/** Room for the steps of one macro, next to `others` (their steps), by the
 *  keyboard's rule (lib/macros.ts `budgetUsed`). With this one there are so
 *  many `macros`, and so many `places` up to the last, empty ones among them. */
export function roomFor(rule: MacroBudgetRule, budget: number, others: number, { macros, places }: { macros: number; places: number }): number {
  switch (rule) {
    case "ff13":
      return Math.max(0, Math.floor(budget / 8) - others - places);
    case "aa":
      return Math.max(0, Math.floor(budget / 4) - others - macros);
    case "steps":
      return Math.max(0, budget - others);
    case "each":
      return budget;
    case "unknown":
      return 0;
  }
}
