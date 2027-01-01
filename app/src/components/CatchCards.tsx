// Card A (plan Konu 3.1): a keyboard on the cable that Keymotion doesn't
// know yet, on the Welcome page (one over Bluetooth and a 2.4 GHz receiver
// need the cable first: ConnectGuide.tsx). Nothing is written to it. It says
// what Keymotion can tell without asking the keyboard anything: its name,
// the name AJAZZ's own list gives it (the recognition table, Konu 3.5), that
// it may be another brand's. A keyboard built like AJAZZ's newer ones can
// have its identity read, only when the user asks
// ("Read its identity": one read, nothing changes on it, Konu 3.4); what it
// said goes with the details, in plain words here and in full in the
// report. One of a kind Keymotion recognizes and can't change yet is asked
// what it is when its details are sent, and its owner is shown AJAZZ's own
// page meanwhile. "Send keyboard details" opens the report window; "Not now" puts the card
// away for this model and firmware, and a dot beside the Overview brings it
// back (Sidebar).

import { ArrowUpRight, Keyboard, Loader2 } from "lucide-react";
import { useState } from "react";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { askIdentity, askWhatItIs, dismissCard, useCatch } from "../lib/catchCards";
import { unplacedError } from "../lib/errors";
import { useT } from "../lib/i18n";
import { openMakersPage } from "../lib/ipc";
import { useReport } from "../lib/report";
import { useFocusOnMount } from "../lib/focus";
import { ChooseButton, chooseLine } from "./ChooseKeyboard";

/** The report window for a keyboard Keymotion doesn't know. A receiver's
 *  name says nothing about its keyboard: the window asks for the model. */
export async function sendUnknownDetails(k: UnsupportedKeyboard, reportKind: "unsupported" | "firmware" = "unsupported", firmware?: string | null) {
  if (k.tellsItself) await askWhatItIs(k.id);
  const askModel = k.receiver || !k.name;
  useReport.getState().openReport({
    kind: "keyboard",
    reportKind,
    title: `[Keyboard] ${k.name ?? k.id}${firmware ? ` (firmware ${firmware})` : ""}`,
    keyboardId: k.id,
    model: askModel ? undefined : k.name!,
    askModel,
    fingerprint: k.fingerprint,
  });
}

/** "Read its identity", and what the keyboard said, in plain words. */
function Identity({ k }: { k: UnsupportedKeyboard }) {
  const t = useT();
  const reading = useCatch((s) => s.reading[k.id] ?? false);
  const kept = useCatch((s) => s.read[k.id]);
  const failed = useCatch((s) => s.readFailed[k.id] ?? false) || k.identityFailed;
  if (!k.aaShaped) return null;
  const i = k.identity ?? kept ?? null;
  return (
    <div className="mt-1 border-t border-line pt-3" data-identity={i ? "read" : failed ? "failed" : "ask"}>
      {i ? (
        <p className="text-[13px] text-ok">
          {i.maker ? t("catch.a.read.maker", { maker: i.maker, firmware: i.firmware }) : t("catch.a.read", { firmware: i.firmware })}
        </p>
      ) : (
        <div className="flex flex-col gap-2">
          <p className="text-[13px] text-ink-2">{t(failed ? "catch.a.read.failed" : "catch.a.ask")}</p>
          {!failed && (
            <button type="button" className="btn-secondary btn-sm self-start" disabled={reading} onClick={() => void askIdentity(k.id)} data-identity-read>
              {reading && <Loader2 size={13} className="animate-spin" aria-hidden />}
              {t(reading ? "catch.a.reading" : "catch.a.readButton")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

export function UnknownKeyboardCard({ k }: { k: UnsupportedKeyboard }) {
  const t = useT();
  const away = useCatch((s) => s.dismissed.includes(k.fingerprint));
  const asking = useCatch((s) => s.reading[k.id] ?? false) && k.tellsItself;
  // "Not now" was answered, until the page is left. The line takes focus
  // from the button that went away.
  const [after, setAfter] = useState(false);
  const focusLine = useFocusOnMount<HTMLParagraphElement>();
  if (after) {
    return (
      <p ref={focusLine} tabIndex={-1} className="text-[12.5px] text-ink-2 outline-none" role="status" data-catch-after={k.id}>
        {t("trial.card.closed")}
      </p>
    );
  }
  if (away) return null;
  return (
    <section className="card flex flex-col gap-3 p-5" data-unsupported={k.id} data-catch-card="unknown">
      <div className="flex items-start gap-5">
        <span className="grid h-10 w-10 shrink-0 place-items-center rounded-lg bg-warn/15 text-warn">
          <Keyboard size={19} aria-hidden />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="text-[12px] text-ink-3">{t(k.knownKind ? "catch.k.title" : "catch.a.title")}</span>
          <span className="text-[15px] font-semibold">{k.name ?? t("unsupported.unnamed")}</span>
          <p className="text-[13px] text-ink-2">{t(k.knownKind ? "catch.k.body" : "catch.a.body")}</p>
          {k.tellsItself && (
            <p className="text-[13px] text-ink-2" data-catch-tells>
              {t("catch.k.ask")}
            </p>
          )}
          {k.makersPage && (
            <div className="flex flex-col items-start gap-1">
              <p className="text-[13px] text-ink-2">{t("catch.k.own")}</p>
              <button
                type="button"
                title={k.makersPage}
                onClick={() => openMakersPage(k.id, k.makersPage!).catch((e) => unplacedError(e, t))}
                className="flex items-center gap-1 rounded-md text-[13px] text-signal hover:underline"
                data-makers-page
              >
                {t("catch.k.page")}
                <ArrowUpRight size={14} aria-hidden />
              </button>
            </div>
          )}
          {k.ajazzName && (
            <p className="text-[13px]" data-ajazz-name>
              {t("catch.a.ajazz", { name: k.ajazzName })}
            </p>
          )}
          {!k.ajazz && (
            <p className="text-[13px] text-ink-2" data-other-brand>
              {t("catch.a.other")}
            </p>
          )}
          {k.choices.length > 0 && <p className="text-[13px]">{chooseLine(t, k.choices.length)}</p>}
          <Identity k={k} />
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2 pl-15">
        <ChooseButton k={k} primary />
        <button
          type="button"
          disabled={asking}
          onClick={() => void sendUnknownDetails(k)}
          className={k.choices.length > 0 ? "btn-secondary" : "btn-primary"}
          data-catch-send
        >
          {asking && <Loader2 size={14} className="animate-spin" aria-hidden />}
          {t(asking ? "catch.k.asking" : "catch.send")}
        </button>
        <button
          type="button"
          className="btn-subtle"
          onClick={() => {
            dismissCard(k.fingerprint);
            setAfter(true);
          }}
          data-catch-later
        >
          {t("guide.invite.later")}
        </button>
      </div>
    </section>
  );
}
