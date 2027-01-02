// What the pages say about a keyboard of AJAZZ's "AA" family on the cable
// (the AK980 PRO on firmware 3.01, lib/aa.ts), one component for each
// thing, so every page says it the same way:
//
// - KeyboardNotices: nothing is written to it, and why; another program
//   seems to talk to it. On every page that writes to the keyboard.
// - StalledNotice: a keyboard of any family that is on the cable and
//   doesn't answer, and what helps. Where its state stands (the Overview,
//   the Connection page), and above every page that saves to it or lights
//   its keys (App.tsx); saving is off there with the same reason
//   (lib/aa.ts `writeBlock`).
// - LiveLightsNotice: live lighting doesn't show on its keys for now, and
//   why. On every page that turns live lighting on.
// - PaintedNotice: some keys have colors the app knows nothing of, and what
//   that means for the lights. On the Lighting page.

import { Loader2, MessageSquareWarning, RadioTower } from "lucide-react";
import { useState } from "react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { aaStatusOf, useWriteBlock } from "../lib/aa";
import { liveOffReason, notSaneBody } from "../lib/aaText";
import { errorRule } from "../lib/errorRules";
import { errorMessage, inlineError, type InlineError } from "../lib/errors";
import { useT, type MessageKey } from "../lib/i18n";
import { askKeyboardAgain, removeKeyColors } from "../lib/ipc";
import { featureUntested } from "../lib/features";
import { ownChange, useKindGuide } from "../lib/kindGuide";
import { useReport } from "../lib/report";
import { useActiveKeyboard } from "../lib/store";
import { InfoBar } from "./controls";
import { ErrorText } from "./ErrorText";

const READ_ONLY: Record<string, { title: MessageKey; body: MessageKey }> = {
  "not-sane": { title: "aa.ro.notSane.title", body: "aa.ro.notSane.body" },
  "no-backup": { title: "aa.ro.backup.title", body: "aa.ro.backup.body" },
  "magnetic-changed": { title: "aa.ro.magnetic.title", body: "aa.ro.magnetic.body" },
  unproven: { title: "aa.ro.unproven.title", body: "aa.ro.unproven.body" },
  "notes-damaged": { title: "aa.ro.notes.title", body: "aa.ro.notes.body" },
};

/** Nothing is written to the keyboard, and why; another program seems to
 *  talk to it. Nothing for any other keyboard. */
export function KeyboardNotices({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const openReport = useReport((s) => s.openReport);
  const status = aaStatusOf(kb);
  if (!status) return null;
  const ro = status.readOnly;
  const text = ro ? READ_ONLY[ro.kind] : null;
  // A read that did not finish says what to try (the background reads
  // again); data that failed the check asks for a report.
  const readFailed = ro?.kind === "not-sane" && ro.readFailed;
  // A kind nobody of the project has: its lock ends when the change was its
  // owner's (the guide's `own-change`).
  const own = ro?.kind === "magnetic-changed" && kb.facts.guideActs;
  const body = ro?.kind === "not-sane" ? notSaneBody(ro.readFailed) : own ? "aa.ro.magnetic.own" : text?.body;
  return (
    <>
      {ro && text && body && (
        <InfoBar
          tone="warn"
          title={t(text.title)}
          data={`aa-read-only-${ro.kind}${readFailed ? "-read" : ""}`}
          actions={
            (ro.kind === "not-sane" && !readFailed) || ro.kind === "magnetic-changed" || ro.kind === "notes-damaged" ? (
              <button
                type="button"
                className="btn-secondary"
                onClick={() =>
                  openReport({
                    kind: "bug",
                    title: `[Problem] ${kb.modelName} firmware ${kb.firmware ?? "?"}: only read, ${
                      ro.kind === "magnetic-changed" ? "magnetic settings changed" : ro.kind === "notes-damaged" ? "own notes damaged" : "not as expected"
                    }`,
                    // The reasons come grouped (diagnostics.rs
                    // summarize_reasons), one per line.
                    context:
                      ro.kind === "magnetic-changed"
                        ? `The magnetic settings of ${ro.keys} keys changed after a save.`
                        : ro.kind === "notes-damaged"
                          ? "Which keyboards are locked can't be read."
                          : `The keyboard does not look as expected:\n${
                            (ro.kind === "not-sane" && ro.reasons.map((r) => `- ${r}`).join("\n")) || "(no reason given)"
                          }`,
                  })
                }
                data-aa-report
              >
                <MessageSquareWarning size={14} aria-hidden />
                {t("report.settings.problem")}
              </button>
            ) : undefined
          }
        >
          <span className="block max-w-[80ch]">{t(body, ro.kind === "unproven" ? { n: ro.profile + 1 } : undefined)}</span>
          {own && kb.trial && <OwnChange trialKey={kb.trial.key} />}
        </InfoBar>
      )}
      {status.otherProgramSuspected && (
        <InfoBar icon={<RadioTower size={20} strokeWidth={1.6} />} title={t("aa.other.title")} data="aa-other-program">
          <span className="block max-w-[80ch]">{t("aa.other.body")}</span>
        </InfoBar>
      )}
    </>
  );
}

/** The way out of a lock whose reason was its owner, or another keyboard of
 *  the same model before this one. */
function OwnChange({ trialKey }: { trialKey: string }) {
  const t = useT();
  const [state, setState] = useState<"busy" | "failed" | null>(null);
  const error = useKindGuide((s) => s.error);
  return (
    <span className="mt-2 flex max-w-[80ch] flex-col items-start gap-2">
      <span>{t("kg.own.body")}</span>
      <button
        type="button"
        className="btn-secondary btn-sm"
        disabled={state === "busy"}
        onClick={() => {
          setState("busy");
          void ownChange(trialKey).then((done) => setState(done ? null : "failed"));
        }}
        data-own-change
      >
        {t("kg.own.button")}
      </button>
      {state === "failed" && (
        <span role="alert" className="text-danger">
          {error !== null ? errorMessage(error, t) : t("kg.notNow")}
        </span>
      )}
    </span>
  );
}

/** The keyboard is connected and doesn't answer: what helps, and "Try
 *  again" for who did it without pulling the cable. It goes by itself once the
 *  keyboard answers. */
export function StalledNotice({ kb, className }: { kb: KeyboardInfo; className?: string }) {
  const t = useT();
  const [asking, setAsking] = useState(false);
  if (!kb.stalled) return null;
  const again = async () => {
    setAsking(true);
    try {
      await askKeyboardAgain();
    } catch (e) {
      // Still no answer: the notice stays, and says all there is to say.
      console.warn("the keyboard still doesn't answer", e);
    } finally {
      setAsking(false);
    }
  };
  return (
    <InfoBar
      tone="warn"
      className={className}
      title={t("stalled.title")}
      data="stalled"
      actions={
        <button type="button" className="btn-secondary" disabled={asking} onClick={() => void again()} data-stalled-retry>
          {asking && <Loader2 size={15} className="animate-spin" aria-hidden />}
          {t("stalled.retry")}
        </button>
      }
    >
      <span className="block max-w-[80ch]">{t("stalled.body")}</span>
    </InfoBar>
  );
}

/**
 * Live lighting on an "AA" keyboard: it shows in any of the keyboard's
 * lighting modes, is never saved, and the keyboard's own lighting comes
 * back by itself a few seconds after it ends, so there is nothing to say
 * while it shows. Says that it doesn't show on the keys for now, and why
 * when the keyboard takes none (just after it is switched on, during a
 * reset or an update). One component for every page that turns live
 * lighting on.
 */
export function LiveLightsNotice() {
  const t = useT();
  const kb = useActiveKeyboard();
  const off = liveOffReason(aaStatusOf(kb)?.liveLightsOff);
  if (!off) return null;
  // A reason the app has no words for gets the general line, not
  // "something went wrong".
  const body =
    off.reason && errorRule(off.reason).key !== "err.generic"
      ? errorMessage(off.reason, t)
      : t("aa.live.off.body");
  return (
    <InfoBar tone="warn" title={t("aa.live.off.title")} data="aa-live-off">
      <span className="block max-w-[80ch]">{body}</span>
    </InfoBar>
  );
}

/**
 * Some keys have colors that Keymotion doesn't know: given in another program,
 * or by Keymotion on another computer. No effect shows on those, and a design
 * isn't saved over them, as they couldn't be brought back. Its owner can have
 * them taken off, and is asked once more first.
 */
export function PaintedNotice({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const blocked = useWriteBlock(kb, "lighting.per-key");
  // Not tried here yet: painting opens in the guide, and AJAZZ's program can
  // take the colors off as well.
  const untried = featureUntested(kb, "lighting.per-key");
  const [asked, setAsked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  if (!aaStatusOf(kb)?.paintedElsewhere) return null;
  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      await removeKeyColors();
    } catch (e) {
      setError(inlineError(e, t));
    } finally {
      setBusy(false);
      setAsked(false);
    }
  };
  return (
    <InfoBar
      tone="warn"
      title={t(asked ? "light.painted.ask" : "light.painted.title")}
      data="painted-elsewhere"
      actions={
        untried ? undefined : asked ? (
          <>
            <button type="button" className="btn-secondary" disabled={busy} onClick={() => setAsked(false)} data-painted-cancel>
              {t("guide.cancel")}
            </button>
            <button type="button" className="btn-primary" disabled={busy || !!blocked} title={blocked ?? undefined} onClick={() => void remove()} data-painted-yes>
              {t("light.painted.yes")}
            </button>
          </>
        ) : (
          <button type="button" className="btn-secondary" disabled={!!blocked} title={blocked ?? undefined} onClick={() => setAsked(true)} data-painted-remove>
            {t("light.painted.remove")}
          </button>
        )
      }
    >
      <span className="block max-w-[80ch]">{error ? <ErrorText className="text-danger" error={error} /> : t(untried ? "light.painted.body.untried" : "light.painted.body", { step: t("guide.s.perKey.title") })}</span>
    </InfoBar>
  );
}
