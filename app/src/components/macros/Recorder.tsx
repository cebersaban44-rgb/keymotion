// Recording a macro: start, press the keys, end. The same on Macros and on
// Key mapping (lib/recorder.ts has the recording, lib/recording.ts its
// rules). While it goes on every key goes to it, so it ends by a click, the
// Windows key, or another window in front.

import { Circle, Square } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { MacroStepInfo } from "../../bindings/MacroStepInfo";
import { hidFromCode } from "../../lib/hidCodes";
import { decimal, useT, type MessageKey, type Translate } from "../../lib/i18n";
import { useCatalog } from "../../lib/keyNames";
import { useLayoutLabel } from "../../lib/layout";
import { useLeave } from "../../lib/leave";
import { budgetOf, duration, longestPause, STEPS_EACH, stepsLeft, useMacros } from "../../lib/macros";
import { keepRecording, listen, useRecorder } from "../../lib/recorder";
import { pressesOf, shortWaits } from "../../lib/recording";

/** "Shorten the waits": none longer than this, in ms. */
const SHORT = 20;

const MOUSE: Record<number, MessageKey> = { 1: "mc.mouse.left", 2: "mc.mouse.right", 4: "mc.mouse.middle" };

/** What a step presses, on the user's layout. */
export function useStepName(): (s: MacroStepInfo) => string {
  const t = useT();
  const layout = useLayoutLabel();
  const catalog = useCatalog();
  return (s) => {
    if (s.kind === "mouse-down" || s.kind === "mouse-up") {
      const key = MOUSE[s.code];
      return key ? t(key) : `${t("mc.mouse")} ${s.code}`;
    }
    return layout(s.code) ?? catalog?.keys.find((k) => k.code === s.code)?.label ?? `0x${s.code.toString(16)}`;
  };
}

/** "7 keys, takes 3.4 seconds". */
export const lengthText = (steps: readonly MacroStepInfo[], minDelay: number, t: Translate): string =>
  t("rec.length", {
    keys: t("mc.keys", { count: pressesOf(steps).length }),
    s: decimal(Math.max(0.1, duration({ name: "", steps: [...steps] }, minDelay) / 1000), 1),
  });

/** What is pressed, in order. */
function Pressed({ steps }: { steps: readonly MacroStepInfo[] }) {
  const t = useT();
  const nameOf = useStepName();
  const end = useRef<HTMLSpanElement>(null);
  const keys = pressesOf(steps);
  useEffect(() => {
    end.current?.scrollIntoView({ block: "nearest" });
  }, [keys.length]);
  return (
    <div className="flex max-h-[104px] min-h-[46px] flex-wrap items-center gap-1.5 overflow-y-auto rounded-lg border border-line bg-bg-raise p-2" data-recorded={keys.length}>
      {keys.length === 0 && <span className="px-1 text-[13px] text-ink-2">{t("rec.none")}</span>}
      {keys.map((s, i) => (
        <span key={i} className="km-keychip num">
          {nameOf(s)}
        </span>
      ))}
      <span ref={end} />
    </div>
  );
}

export function Recorder({
  kb,
  title,
  ownKeys,
  use,
  onUsed,
  onCancel,
  children,
}: {
  kb: KeyboardInfo;
  /** "New macro", or for which key. */
  title: ReactNode;
  /** Keys that run the macro being recorded again: they would type it. */
  ownKeys?: string;
  /** The button that takes the recording. */
  use: string;
  onUsed: (slot: number) => void;
  onCancel: () => void;
  children?: ReactNode;
}) {
  const t = useT();
  const take = useRecorder((s) => s.take);
  const { start, change, cancel, use: put } = useRecorder.getState();
  const macros = useMacros();
  const [name, setName] = useState("");
  /** As they were recorded, while the waits are shortened. */
  const [long, setLong] = useState<MacroStepInfo[] | null>(null);
  const stop = useRef<(() => void) | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLHeadingElement>(null);
  const phase = take?.phase;
  const word = t("mc.newName");

  // The title is read out, and no button is pressed by a key that belongs to
  // the recording. All of it comes into view, above the save bar.
  useEffect(() => {
    head.current?.focus({ preventScroll: true });
    root.current?.scrollIntoView({ block: "nearest" });
  }, [phase]);

  // The page is left: it ends, and is kept.
  useLeave(() => {
    stop.current?.();
    keepRecording(word);
  });

  if (!take) return null;
  const slot = take.for.kind === "new" ? null : take.for.slot;
  const rule = kb.limits.macroBudget;
  const min = macros.limits.minDelayMs;
  const before = take.for.kind === "more" ? (macros.draft[take.for.slot]?.steps.length ?? 0) : 0;
  const maxSteps = stepsLeft(macros, rule, budgetOf(rule, macros.limits.budget, kb.device?.macroBytes), slot) - before;
  const short = Math.max(min, SHORT);

  const begin = () => {
    setLong(null);
    start();
    stop.current = listen({ minDelay: min, maxDelay: longestPause(rule), maxSteps }, hidFromCode);
  };
  const drop = () => {
    stop.current?.();
    cancel();
    onCancel();
  };
  const finish = () => {
    const at = put(name, word);
    if (at !== null) onUsed(at);
    else onCancel();
  };

  return (
    <div ref={root} className="flex scroll-mt-6 scroll-mb-28 flex-col gap-4" data-recorder={take.phase}>
      <div className="flex flex-col gap-1">
        <h2 ref={head} tabIndex={-1} className="km-title outline-none">
          {take.phase === "ready" ? title : t(take.phase === "on" ? "rec.on" : "rec.done")}
        </h2>
        <p className="text-[14px] text-ink-2">
          {take.phase === "ready" ? t("rec.ready") : take.phase === "on" ? t("rec.on.body") : lengthText(take.steps, min, t)}
        </p>
      </div>
      <span className="sr-only" role="status">
        {take.phase === "on" ? t("rec.sr.on") : take.phase === "done" ? t("rec.sr.done", { keys: t("mc.keys", { count: pressesOf(take.steps).length }) }) : ""}
      </span>
      {ownKeys && take.phase !== "done" && <p className="text-[13px] text-warn">{t("rec.own", { keys: ownKeys })}</p>}
      {take.phase !== "ready" && <Pressed steps={take.steps} />}
      {take.full && (
        <p className="text-[13px] text-warn" role="status" data-recorder-full>
          {rule === "each" ? t("rec.full.each", { n: STEPS_EACH / 2 }) : t("rec.full")}
        </p>
      )}
      {take.phase === "done" && (
        <div className="flex flex-wrap items-center gap-3">
          {take.for.kind === "new" && (
            <label className="flex items-center gap-2.5 text-[14px]">
              {t("rec.name")}
              <input
                value={name}
                maxLength={macros.limits.maxName}
                placeholder={word}
                onChange={(e) => setName(e.target.value)}
                className="h-9 w-[220px] rounded-lg border border-line-strong bg-bg-raise px-3 text-[14px] text-ink outline-none focus:border-signal"
                data-recorder-name
              />
            </label>
          )}
          {(long || take.steps.some((s) => s.delayMs > short)) && (
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                if (long) change(long);
                else change(shortWaits(take.steps, short));
                setLong(long ? null : take.steps);
              }}
              data-recorder-short={long ? "on" : "off"}
            >
              {t(long ? "rec.long" : "rec.short")}
            </button>
          )}
        </div>
      )}
      {children}
      <div className="flex flex-wrap items-center gap-2">
        {take.phase === "ready" && (
          <button type="button" className="btn-primary" disabled={maxSteps < 2} onClick={begin} data-recorder-start>
            <Circle size={12} fill="currentColor" stroke="none" aria-hidden />
            {t("mc.record")}
          </button>
        )}
        {take.phase === "on" && (
          <button type="button" className="btn-primary" onClick={() => stop.current?.()} data-recorder-stop>
            <Square size={12} fill="currentColor" stroke="none" aria-hidden />
            {t("mc.stop")}
          </button>
        )}
        {take.phase === "done" && (
          <>
            <button type="button" className="btn-primary" onClick={finish} data-recorder-use>
              {use}
            </button>
            <button type="button" className="btn-secondary" onClick={begin}>
              {t("rec.again")}
            </button>
          </>
        )}
        <button type="button" className="btn-secondary" onClick={drop} data-recorder-cancel>
          {t("unsaved.cancel")}
        </button>
      </div>
      {take.phase === "on" && <p className="text-[13px] text-ink-2">{t("rec.end")}</p>}
    </div>
  );
}
