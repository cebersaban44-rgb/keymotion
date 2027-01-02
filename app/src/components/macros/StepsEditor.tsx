// A macro step by step: what is pressed and let go, the waits, the order, and
// mouse clicks. On Macros only, and closed at first.

import { ArrowDown, ArrowUp, ChevronDown, Circle, MousePointerClick, X } from "lucide-react";
import { useId, useMemo, useState, type ReactNode } from "react";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { MacroInfo } from "../../bindings/MacroInfo";
import type { MacroStepInfo } from "../../bindings/MacroStepInfo";
import { useT, type MessageKey } from "../../lib/i18n";
import { budgetOf, longestPause, stepsLeft, useMacros } from "../../lib/macros";
import { lengthText, useStepName } from "./Recorder";

const MOUSE: { mask: number; key: MessageKey }[] = [
  { mask: 1, key: "mc.mouse.left" },
  { mask: 2, key: "mc.mouse.right" },
  { mask: 4, key: "mc.mouse.middle" },
];

export function StepsEditor({
  kb,
  slot,
  macro,
  open,
  onOpen,
  onMore,
}: {
  kb: KeyboardInfo;
  slot: number;
  macro: MacroInfo;
  open: boolean;
  onOpen: (open: boolean) => void;
  /** Record more keys at the end. */
  onMore: () => void;
}) {
  const t = useT();
  const macros = useMacros();
  const { setSteps, limits } = macros;
  const nameOf = useStepName();
  const [allMs, setAllMs] = useState(20);
  const body = useId();
  const steps = macro.steps;
  const rule = kb.limits.macroBudget;
  const maxDelay = longestPause(rule);
  const wait = (ms: number) => Math.min(maxDelay, Math.max(limits.minDelayMs, Math.round(ms)));
  const room = stepsLeft(macros, rule, budgetOf(rule, limits.budget, kb.device?.macroBytes), slot) - steps.length;

  const update = (i: number, patch: Partial<MacroStepInfo>) =>
    setSteps(
      slot,
      steps.map((s, j) => (j === i ? { ...s, ...patch } : s)),
    );
  const move = (i: number, by: number) => {
    const j = i + by;
    if (j < 0 || j >= steps.length) return;
    const next = steps.slice();
    [next[i], next[j]] = [next[j]!, next[i]!];
    setSteps(slot, next);
  };
  const addClick = (mask: number) =>
    setSteps(slot, [
      ...steps,
      { kind: "mouse-down", code: mask, delayMs: wait(20) },
      { kind: "mouse-up", code: mask, delayMs: wait(20) },
    ]);
  const unbalanced = useMemo(() => {
    const down = new Set<string>();
    for (const s of steps) {
      const id = `${s.kind.startsWith("mouse") ? "m" : "k"}${s.code}`;
      if (s.kind.endsWith("down")) down.add(id);
      else down.delete(id);
    }
    return down.size > 0;
  }, [steps]);

  return (
    <div className="flex flex-col gap-3" data-macro-steps={steps.length}>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={body}
        onClick={() => onOpen(!open)}
        className="flex items-center gap-3 self-start rounded-md text-left"
        data-macro-steps-open
      >
        <h3 className="text-[14px] font-semibold">{t("mc.stepsTitle")}</h3>
        <span className="text-[13px] text-ink-2">{lengthText(steps, limits.minDelayMs, t)}</span>
        <ChevronDown size={16} className={`text-ink-2 transition-transform ${open ? "rotate-180" : ""}`} aria-hidden />
      </button>
      {unbalanced && <p className="text-[13px] text-warn">{t("mc.unbalanced")}</p>}
      {open && (
        <div id={body} className="flex flex-col gap-3">
          {steps.length > 0 && (
            <ol className="flex max-h-[360px] flex-col gap-1 overflow-y-auto pr-1">
              {steps.map((s, i) => {
                const down = s.kind.endsWith("down");
                return (
                  <li
                    key={i}
                    className="group grid grid-cols-[28px_20px_1fr_auto_auto] items-center gap-2.5 rounded-lg px-2 py-1 hover:bg-surface-2"
                  >
                    <span className="num text-right text-[12px] text-ink-3">{i + 1}</span>
                    <span className={down ? "text-signal" : "text-ink-3"} aria-hidden>
                      {down ? <ArrowDown size={14} /> : <ArrowUp size={14} />}
                    </span>
                    <span className="flex items-center gap-2 text-[13px]">
                      <span className="num rounded-md border border-line bg-surface px-1.5 py-0.5 text-[12px]">{nameOf(s)}</span>
                      <span className="text-[12px] text-ink-3">{t(down ? "mc.press" : "mc.release")}</span>
                    </span>
                    <label className="flex items-center gap-1 text-[12px] text-ink-3">
                      <input
                        type="number"
                        min={limits.minDelayMs}
                        max={maxDelay}
                        value={s.delayMs}
                        aria-label={t("mc.delay")}
                        onChange={(e) => update(i, { delayMs: Number(e.target.value) || 0 })}
                        onBlur={(e) => update(i, { delayMs: wait(Number(e.target.value) || 0) })}
                        className="num h-7 w-[72px] rounded-md border border-line bg-surface px-1.5 text-right text-[12px] text-ink outline-none focus:border-signal"
                      />
                      ms
                    </label>
                    <span className="flex opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
                      <IconButton label={t("mc.up")} disabled={i === 0} onClick={() => move(i, -1)}>
                        <ArrowUp size={13} />
                      </IconButton>
                      <IconButton label={t("mc.down")} disabled={i === steps.length - 1} onClick={() => move(i, 1)}>
                        <ArrowDown size={13} />
                      </IconButton>
                      <IconButton
                        label={t("mc.removeStep")}
                        onClick={() =>
                          setSteps(
                            slot,
                            steps.filter((_, j) => j !== i),
                          )
                        }
                      >
                        <X size={13} />
                      </IconButton>
                    </span>
                  </li>
                );
              })}
            </ol>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <button type="button" className="btn-secondary btn-sm" disabled={room < 2} onClick={onMore} data-macro-more>
              <Circle size={11} fill="var(--danger)" stroke="none" aria-hidden />
              {t("mc.more")}
            </button>
            {kb.limits.keyActions.mouseInMacros &&
              MOUSE.map((m) => (
                <button key={m.mask} type="button" disabled={room < 2} onClick={() => addClick(m.mask)} className="btn-secondary btn-sm">
                  <MousePointerClick size={13} aria-hidden />
                  {t(m.key)}
                </button>
              ))}
          </div>
          {steps.length > 0 && (
            <div className="flex flex-wrap items-center gap-2 text-[13px] text-ink-2">
              <label className="flex items-center gap-2">
                {t("mc.allWaits")}
                <input
                  type="number"
                  min={limits.minDelayMs}
                  max={maxDelay}
                  value={allMs}
                  onChange={(e) => setAllMs(Number(e.target.value) || limits.minDelayMs)}
                  className="num h-8 w-20 rounded-lg border border-line bg-surface px-2 text-right text-ink outline-none focus:border-signal"
                />
                ms
              </label>
              <button
                type="button"
                className="btn-secondary btn-sm"
                onClick={() =>
                  setSteps(
                    slot,
                    steps.map((s) => ({ ...s, delayMs: wait(allMs) })),
                  )
                }
              >
                {t("mc.allWaits.set")}
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function IconButton({ label, disabled, onClick, children }: { label: string; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={onClick}
      className="flex h-7 w-7 items-center justify-center rounded-md text-ink-3 hover:bg-surface hover:text-ink disabled:opacity-30"
    >
      {children}
    </button>
  );
}
