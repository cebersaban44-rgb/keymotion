// "Now press Num +": right after saving, the keys with a new quick action
// are tried one by one. It works only when both came true: the key reached
// Keymotion, and Windows opened the thing. A key that doesn't arrive can
// get the second way (a shortcut) from here.

import { Check, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useFocusOnMount } from "../../lib/focus";
import type { ActionOutcome } from "../../bindings/ActionOutcome";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { KeymapLayer } from "../../bindings/KeymapLayer";
import { inlineError, type InlineError } from "../../lib/errors";
import { useT, type MessageKey } from "../../lib/i18n";
import { onActionPressed } from "../../lib/ipc";
import { slotOf, useActions, viewOf } from "../../lib/keyActions";
import { useKeymap } from "../../lib/keymap";
import { saveKeysAndMacros, takeBack } from "../../lib/keysAndMacros";
import { useReport } from "../../lib/report";
import { ErrorText } from "../ErrorText";
import { ActionIcon } from "./ActionIcon";

/** After this long without a press the page says so. It can't know
 *  whether the key was pressed, so it never says that it didn't arrive. */
const QUIET_MS = 20_000;

export interface AskedKey {
  layer: KeymapLayer;
  led: number;
}

type Phase = "wait" | "came" | "ok" | "failed" | "wireless" | "miss";

/** Outcomes that say it was not done. */
const NOT_DONE: readonly ActionOutcome[] = ["missing", "blocked", "declined", "game", "admin", "no-field", "held", "failed"];

/** The press came, and nothing was to happen: why. Every other way from
 *  here would mend what is not broken. */
const CAME = {
  "too-soon": "act.came.soon",
  resting: "act.came.resting",
  away: "act.came.away",
  off: "act.came.off",
  unknown: "act.came.unknown",
} as const satisfies Partial<Record<ActionOutcome, MessageKey>>;
const why = (o: ActionOutcome): MessageKey | null => (o in CAME ? CAME[o as keyof typeof CAME] : null);

export function PressStage({
  kb,
  asked,
  more,
  count,
  nameOf,
  onNext,
  onEnd,
  onEdit,
}: {
  kb: KeyboardInfo;
  asked: AskedKey;
  /** Another key waits after this one. */
  more: boolean;
  /** "1 / 3", with more than one key. */
  count: string | null;
  /** What the key is called ("Num +"). */
  nameOf: (led: number) => string;
  onNext: () => void;
  /** Done, or later; the list shows the key's row. */
  onEnd: () => void;
  onEdit: () => void;
}) {
  const t = useT();
  const { layer, led } = asked;
  const action = useKeymap((s) => s.saved?.[layer][led]);
  const state = useActions((s) => s.state);
  const view = viewOf(action, state, {});
  const slot = slotOf(action);
  const [phase, setPhase] = useState<Phase>("wait");
  const [outcome, setOutcome] = useState<ActionOutcome | null>(null);
  const [came, setCame] = useState<MessageKey | null>(null);
  const [quiet, setQuiet] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  const box = useRef<HTMLElement>(null);
  // It opens in place of the save bar, whose button had the focus.
  const heading = useFocusOnMount<HTMLHeadingElement>();

  useEffect(() => {
    if (slot === null) return;
    let live = true;
    const off = onActionPressed((p) => {
      if (!live || p.slot !== slot) return;
      if (p.outcome === "ran") setPhase("ok");
      else if (NOT_DONE.includes(p.outcome)) {
        setOutcome(p.outcome);
        setPhase("failed");
      } else {
        setCame(why(p.outcome));
        // A second press right after the one that worked is no news.
        setPhase((was) => (was === "ok" || was === "failed" ? was : "came"));
      }
    });
    return () => {
      live = false;
      off.then((f) => f()).catch(console.error);
    };
  }, [slot]);

  useEffect(() => {
    if (phase !== "wait") return;
    setQuiet(false);
    const timer = window.setTimeout(() => setQuiet(true), QUIET_MS);
    return () => window.clearTimeout(timer);
  }, [phase, slot]);

  // The next thing to do has the focus, so Enter goes on.
  useEffect(() => {
    if (phase !== "wait") box.current?.querySelector<HTMLElement>("[data-next]")?.focus({ preventScroll: true });
  }, [phase]);

  if (!view?.job) return null;
  const cap = nameOf(led);
  const key = layer === "fn" ? `Fn + ${cap}` : cap;
  const { job, name } = view;

  const write = async (change: () => void) => {
    setError(null);
    setBusy(true);
    try {
      change();
      await saveKeysAndMacros(kb, t);
      return true;
    } catch (e) {
      // Nothing half done: the draft is what the keyboard has.
      takeBack({ layer, led });
      setError(inlineError(e, t));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const asShortcut = async () => {
    const done = await write(() => useKeymap.getState().assignAction(led, { name, job, shortcut: true }, layer));
    if (done) setPhase("wait");
  };
  const giveUp = async () => {
    if (await write(() => useKeymap.getState().assign(led, { kind: "default" }, layer))) onEnd();
  };

  const reset = (
    <button type="button" className="btn-subtle" disabled={busy} onClick={() => void giveUp()}>
      {t("km.resetKey")}
    </button>
  );
  const again = (
    <button type="button" className="btn-secondary" disabled={busy} onClick={() => setPhase("wait")}>
      {t("act.miss.again")}
    </button>
  );
  const later = (
    <button type="button" className="btn-subtle" onClick={onEnd} data-action-later>
      {t("act.try.later")}
    </button>
  );
  const next = (label: string, onClick: () => void) => (
    <button type="button" className="btn-primary" disabled={busy} onClick={onClick} data-next>
      {label}
    </button>
  );

  let title: string;
  let body: ReactNode;
  let buttons: ReactNode;
  if (phase === "wait") {
    title = t(layer === "fn" ? "act.try.pressFn" : "act.try.press", { key: cap });
    body = quiet
      ? t("act.try.quiet")
      : job.kind === "focus"
        ? t("act.try.focus")
        : job.kind === "text"
          ? t("act.try.text")
          : t("act.try.opens", { name });
    buttons = (
      <>
        <button
          type="button"
          className={quiet ? "btn-primary" : "btn-secondary"}
          // The connection first: away from the cable the key may take
          // another road, and a shortcut would not mend that.
          onClick={() => setPhase(kb.connection === "usb" ? "miss" : "wireless")}
          data-action-nothing
        >
          {t("act.try.nothing")}
        </button>
        {later}
      </>
    );
  } else if (phase === "came") {
    title = t("act.came.title");
    body = came && t(came);
    buttons = (
      <>
        {next(t("act.miss.again"), () => setPhase("wait"))}
        {later}
      </>
    );
  } else if (phase === "ok") {
    title = t("act.try.ok.title");
    body =
      job.kind === "focus"
        ? t("act.try.ok.focus")
        : job.kind === "text"
          ? t("act.try.ok.text")
          : t("act.try.ok.opens", { name });
    buttons = more ? next(t("act.try.next"), onNext) : next(t("act.try.done"), onEnd);
  } else if (phase === "failed") {
    const text = job.kind === "text";
    title = text ? t("act.notice.admin.title") : t("act.notice.missing.title", { name });
    body = !text
      ? t("act.notice.missing.body")
      : outcome === "admin"
        ? t("act.notice.admin.body")
        : outcome === "game"
          ? t("act.notice.game.body")
          : outcome === "no-field"
            ? t("act.notice.field.body")
            : outcome === "held"
              ? t("act.notice.held.body")
              : null;
    buttons = text ? (
      <>
        {next(t("act.miss.again"), () => setPhase("wait"))}
        {later}
      </>
    ) : (
      <>
        {next(t("act.list.again"), onEdit)}
        {again}
      </>
    );
  } else if (phase === "wireless") {
    title = t("act.link.title");
    body = t("act.link.wireless");
    buttons = (
      <>
        {next(t("act.miss.again"), () => setPhase("wait"))}
        {later}
      </>
    );
  } else if (view.shortcut) {
    title = t("act.miss.both.title");
    body = t("act.miss.both.body");
    buttons = (
      <>
        {next(t("km.resetKey"), () => void giveUp())}
        <button
          type="button"
          className="btn-secondary"
          onClick={() =>
            useReport.getState().openReport({
              kind: "bug",
              title: "A quick action's key does not arrive",
              context: `Quick action: neither the code nor the shortcut of ${key} arrived (${kb.modelId}, ${kb.connection}).`,
            })
          }
        >
          {t("report.title")}
        </button>
      </>
    );
  } else {
    title = t("act.miss.title");
    body = t("act.miss.body");
    buttons = (
      <>
        {next(t("act.miss.way2"), () => void asShortcut())}
        {again}
        {reset}
      </>
    );
  }

  const good = phase === "ok";
  return (
    <section
      ref={box}
      className="card km-stage"
      data-tone={good ? "ok" : phase === "wait" || phase === "came" ? "ask" : "warn"}
      data-action-stage={phase}
      aria-label={title}
    >
      <div className="km-big" aria-hidden>
        {phase === "wait" && (
          <>
            <i className="km-ripple" />
            <i className="km-ripple" />
          </>
        )}
        <span className="km-big-base" />
        <span className="km-big-top">
          <span className="km-big-label num">{key}</span>
          <span className="km-cap km-big-icon">
            <ActionIcon job={job} size={26} />
          </span>
        </span>
        {phase !== "wait" && phase !== "came" && <span className="km-badge">{good ? <Check size={24} /> : <X size={22} />}</span>}
      </div>
      <div>
        {(count ?? (phase === "wait" && kb.connection === "usb" && !quiet)) && (
          <span className="km-pill num">
            {count ?? (
              <>
                <Check size={13} aria-hidden />
                {t("bar.saved")}
              </>
            )}
          </span>
        )}
        <div role="status">
          <h2 ref={heading} tabIndex={-1} className="font-display text-[26px] leading-[33px] font-semibold outline-none">
            {title}
          </h2>
          <p className="mt-1 text-[15px] leading-[21px] text-ink-2">{body}</p>
        </div>
        {/* Where the text goes: the cursor is in it, whatever was in front. */}
        {job.kind === "text" && (phase === "wait" || phase === "ok") && (
          <textarea
            className="mt-3 block min-h-[60px] w-full"
            aria-label={t("act.text.try")}
            placeholder={t("act.text.try")}
            autoFocus
            data-action-text-here
          />
        )}
        {error && <ErrorText className="mt-2 text-danger" error={error} />}
        <div className="mt-5 flex flex-wrap gap-2">{buttons}</div>
      </div>
    </section>
  );
}
