// The bar at the bottom of every editor (lighting, key mapping, macros), a
// Windows info bar: "Not saved to the keyboard yet", what is pending in one
// line, "Revert" and "Save to keyboard". After a save, "Revert" is "Undo"
// where the page can bring back what was there before. It stays in view while
// the page scrolls, and it is the only place on the page that counts the changes
// (the navigation pane's dot is the other, app-wide).

import { Info, Loader2, Undo2 } from "lucide-react";
import { useEffect, useEffectEvent, useRef, useState, type ReactNode } from "react";
import { useFacts } from "../lib/aa";
import { useGuide } from "../lib/aaGuide";
import { explainError, type InlineError, type SaveOptions } from "../lib/errors";
import { reportText } from "../lib/errorRules";
import { useT } from "../lib/i18n";
import { ratingSaved } from "../lib/rating";
import { useReport } from "../lib/report";
import { useActiveKeyboard } from "../lib/store";
import type { UnlockStep } from "../bindings/UnlockStep";
import { InfoBar } from "./controls";
import { ErrorText } from "./ErrorText";
import { WorkedAsk } from "./WorkedAsk";

/** An error is said here only (M4, 2026-12-12: the bar and the corner card
 *  both said it, neither why); an unexpected one keeps a link to report it. */
type Status =
  | { kind: "idle" }
  | { kind: "busy" }
  | { kind: "ok" }
  | ({ kind: "error" } & InlineError)
  // A modifier key looked held (a macro may be playing): nothing was
  // written; "Save anyway" skips the check once.
  | { kind: "held"; message: string }
  // A light the keyboard took and answered otherwise to: only the user sees
  // whether it is right. Asked once for each answer on a keyboard.
  | { kind: "asks"; raw: string }
  | { kind: "answering" }
  | { kind: "right" }
  | { kind: "wrong"; raw: string };

export function ActionBar({
  left,
  changes,
  offer,
  unsure = false,
  blocked,
  canSave,
  onSave,
  onAnswer,
  onRevert,
  onBack,
  back = false,
  step,
  toSee = false,
  local = false,
  quiet = false,
  saved,
  running = false,
  failed = null,
}: {
  /** Optional control on the left, such as "Klavyede önizle". */
  left?: ReactNode;
  /** What is not on the keyboard yet, as a sentence; `null` when nothing. */
  changes: string | null;
  /** Nothing is pending, but saving the same again is worth it, and why. */
  offer?: string | null;
  /** The last save was cut off: what the keyboard has is not sure, and it
   *  can be saved again with nothing pending. Said also while `blocked`. */
  unsure?: boolean;
  /** Why saving is not possible right now (shown instead of `changes`). */
  blocked?: string | null;
  /** The keyboard can be written (connected over USB, records loaded). */
  canSave: boolean;
  onSave: (opts?: SaveOptions) => Promise<void>;
  /** What the user says of a light the keyboard answered otherwise to. */
  onAnswer?: (right: boolean) => Promise<void>;
  /** Drop the pending changes; omitted when there is nothing to go back to. */
  onRevert?: () => void;
  /** Nothing is pending: bring back, as pending changes, what was there
   *  before the last save. Omitted when that can't be had. */
  onBack?: () => void;
  /** What is pending is that. */
  back?: boolean;
  /** The way of writing a save here is: the first one on a keyboard like
   *  the owners' asks whether it went right. */
  step?: UnlockStep;
  /** What was chosen shows on the keyboard only once it is saved: the bar
   *  says so, not only that it isn't (some makers' programs save on the
   *  click, and their users wait for the lights). */
  toSee?: boolean;
  /** The changes are this computer's only: nothing is written to the
   *  keyboard. */
  local?: boolean;
  /** Not there at all while there is nothing to save or to say. */
  quiet?: boolean;
  /** After a save, what to do now ("Press Num * to try it"). */
  saved?: string | null;
  /** The same save runs, started here or elsewhere. */
  running?: boolean;
  /** Why it failed, also when it was started elsewhere. */
  failed?: unknown;
}) {
  const t = useT();
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const busy = status.kind === "busy" || running;
  const kb = useActiveKeyboard();
  const openReport = useReport((s) => s.openReport);
  // It doesn't answer a save: the bar can say only that it was sent.
  const { confirmsSaves } = useFacts();
  const pending = changes !== null;
  const cut = !pending && unsure;
  const again = !pending && (!!offer || unsure) && !blocked;
  const notSaved = t(local ? "act.bar.local" : "bar.notSaved");
  // What the last save was: afterwards nothing is pending any more.
  const [savedLocal, setSavedLocal] = useState(false);

  // The test guide points at the button, once, when its user looked for a
  // change before saving.
  const point = useGuide((s) => s.pointAtSave);
  const seenPoint = useRef(point);
  const [pointed, setPointed] = useState(false);
  useEffect(() => {
    if (point === seenPoint.current) return;
    seenPoint.current = point;
    if (!point || point.step !== step) return;
    setPointed(true);
    const id = window.setTimeout(() => setPointed(false), 2500);
    return () => {
      window.clearTimeout(id);
      setPointed(false);
    };
  }, [point, step]);

  // A new edit replaces the last result ("saved" or the error).
  useEffect(() => {
    if (changes !== null) setStatus((s) => (s.kind === "busy" || s.kind === "answering" ? s : { kind: "idle" }));
  }, [changes]);

  // A save started elsewhere ended.
  const ran = useRef(running);
  const ended = useEffectEvent(() => {
    if (failed) setStatus(statusOf(failed));
    else if (ran.current && !running) setStatus((s) => (s.kind === "idle" ? { kind: "ok" } : s));
    ran.current = running;
  });
  useEffect(() => ended(), [running, failed]);

  const statusOf = (e: unknown): Status => {
    const { message, raw, key } = explainError(e, t);
    return key === "err.stuckKey" ? { kind: "held", message } : { kind: "error", message, report: reportText(raw) };
  };
  const save = async (opts?: SaveOptions) => {
    setStatus({ kind: "busy" });
    setSavedLocal(local);
    try {
      await onSave(opts);
      setStatus({ kind: "ok" });
      ratingSaved();
    } catch (e) {
      const { raw, key } = explainError(e, t);
      setStatus(key === "err.oddLight" && onAnswer ? { kind: "asks", raw } : statusOf(e));
    }
  };

  const answer = async (right: boolean, raw: string) => {
    setStatus({ kind: "answering" });
    try {
      await onAnswer?.(right);
      setStatus(right ? { kind: "right" } : { kind: "wrong", raw });
      if (right) ratingSaved();
    } catch (e) {
      const { message, raw: text } = explainError(e, t);
      setStatus({ kind: "error", message, report: reportText(text) });
    }
  };

  // The line under the title: what changed, unless it only repeats it.
  const detail = changes && changes !== notSaved ? changes : null;
  const asks = status.kind === "asks" || status.kind === "answering";
  let tone: "info" | "warn" | "error" | "ok" = "info";
  let title: ReactNode = null;
  let line: ReactNode = null;
  let icon: ReactNode | undefined;
  if (busy) {
    title = t("bar.saving");
    icon = <Loader2 size={20} className="animate-spin" />;
  } else if (status.kind === "error") {
    tone = "error";
    title = notSaved;
    line = <ErrorText className="text-danger" error={status} />;
  } else if (status.kind === "held") {
    tone = "warn";
    title = notSaved;
    line = <span className="text-warn">{status.message}</span>;
  } else if (asks) {
    title = t("ask.light.right");
  } else if (status.kind === "wrong") {
    tone = "error";
    title = t("ask.light.notSaved");
    line = t("ask.light.again");
  } else if (status.kind === "right") {
    tone = "ok";
    title = t("bar.saved");
    line = t("ask.light.kept");
  } else if (blocked && pending) {
    tone = "warn";
    title = notSaved;
    line = blocked;
  } else if (pending && back) {
    title = t("bar.back.title");
    line = t("bar.back");
  } else if (pending) {
    title = toSee ? t("bar.saveToSee") : notSaved;
    line = detail && <span className="num">{detail}</span>;
  } else if (cut) {
    tone = "warn";
    title = t("err.spark.partly");
    line = blocked;
  } else if (status.kind === "ok") {
    tone = "ok";
    title = t(savedLocal ? "bar.savedLocal" : confirmsSaves ? "bar.saved" : "bar.sent");
    line = savedLocal ? null : !confirmsSaves ? (
      [t("bar.sent.look"), saved].filter(Boolean).join(" ")
    ) : (
      <>
        {saved && <span className="block">{saved}</span>}
        {step && <WorkedAsk step={step} />}
      </>
    );
  } else if (again) {
    title = offer;
    icon = <Info size={20} strokeWidth={1.6} className="text-ink-3" />;
  } else {
    icon = <Info size={20} strokeWidth={1.6} className="text-ink-3" />;
  }

  const undo = pending ? onRevert : onBack;
  if (quiet && !pending && !cut && !onBack && status.kind === "idle") return null;
  return (
    <InfoBar
      floating
      live
      tone={tone}
      icon={icon}
      title={title}
      data="action"
      actions={
        asks ? (
          <span className="flex flex-wrap gap-2" data-light-ask>
            {[true, false].map((right) => (
              <button
                key={String(right)}
                type="button"
                className="btn-secondary min-w-[84px] justify-center"
                disabled={status.kind !== "asks"}
                data-light-right={right}
                onClick={() => status.kind === "asks" && void answer(right, status.raw)}
              >
                {t(right ? "ask.light.yes" : "ask.light.no")}
              </button>
            ))}
          </span>
        ) : status.kind === "wrong" ? (
          <>
            <button
              type="button"
              className="btn-secondary"
              onClick={() =>
                openReport({
                  kind: "bug",
                  title: `[Keyboard] ${kb?.modelName ?? "keyboard"} firmware ${kb?.firmware ?? "?"}: a light isn't as wanted`,
                  context: `The keyboard took the light and answered otherwise, and its owner says that it isn't as wanted.\n${status.raw}`,
                  model: kb?.modelName,
                })
              }
            >
              {t("report.problem.report")}
            </button>
            <button
              type="button"
              className="btn-primary"
              disabled={!canSave || !pending || !!blocked}
              data-action-save
              onClick={() => void save()}
            >
              {t("ask.light.retry")}
            </button>
          </>
        ) : (
            <>
              {left && <div className="mr-2 flex min-w-0 items-center gap-3">{left}</div>}
              <button
                type="button"
                className="btn-secondary"
                disabled={!undo || busy}
                title={!pending && onBack ? t("bar.undo.hint") : undefined}
                data-action-undo
                onClick={() => {
                  undo?.();
                  setStatus({ kind: "idle" });
                }}
              >
                <Undo2 size={15} strokeWidth={1.6} aria-hidden />
                {t(!pending && onBack ? "bar.undo" : "bar.revert")}
              </button>
              {status.kind === "held" && (
                <button
                  type="button"
                  className="btn-secondary"
                  disabled={!canSave || !pending || !!blocked}
                  data-action-save-anyway
                  onClick={() => void save({ skipKeyCheck: true })}
                >
                  {t("bar.saveAnyway")}
                </button>
              )}
              <button
                type="button"
                className={`btn-primary ${pointed ? "outline-2 outline-offset-3 outline-signal" : ""}`}
                data-action-pointed={pointed ? "" : undefined}
                disabled={!canSave || !(pending || again) || !!blocked || busy}
                // Why it stays off, on hover too: a locked feature or a keyboard
                // that takes no writes says so even before anything changed.
                title={blocked ?? undefined}
                data-action-save
                onClick={() => void save()}
              >
                {busy && <Loader2 size={15} className="animate-spin" aria-hidden />}
                {t(local || (savedLocal && status.kind === "ok") ? "bar.saveLocal" : "bar.save")}
              </button>
            </>
        )
      }
    >
      {line}
    </InfoBar>
  );
}
