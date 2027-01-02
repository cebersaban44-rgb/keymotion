// On the Connection page of a keyboard where a light that comes by itself
// costs writes (`KeyboardInfo.alertLights`; the backend's alert_lights.rs):
// its owner turns reminder, calendar and agent lights on, after reading what
// that may do, and sees how many of today's are used up.

import { useEffect, useRef, useState } from "react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { inlineError, type InlineError } from "../lib/errors";
import { useT, type MessageKey } from "../lib/i18n";
import { setAlertLights } from "../lib/ipc";
import { openKindGuide } from "../lib/kindGuide";
import { Toggle } from "./controls";
import { ErrorText } from "./ErrorText";

export function AlertLightsCard({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const a = kb.alertLights;
  const [reading, setReading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  const risk = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLElement>(null);
  // The question goes, with the button that answered it: back to the switch.
  const answered = () => window.setTimeout(() => card.current?.querySelector<HTMLElement>('[role="switch"]')?.focus(), 0);
  useEffect(() => {
    if (reading) risk.current?.focus();
  }, [reading]);
  if (!a) return null;
  const on = a.state === "on" || a.state === "full";
  const can = on || a.state === "off";
  const turn = async (to: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await setAlertLights(to);
      setReading(false);
      if (to) answered();
    } catch (e) {
      setError(inlineError(e, t));
    } finally {
      setBusy(false);
    }
  };
  const body: MessageKey = a.state === "full" ? "alerts.on" : `alerts.${a.state}`;
  return (
    <section ref={card} className="card flex flex-col gap-3 p-5" data-alert-lights={a.state}>
      <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
        <div className="min-w-[240px] flex-1">
          <h2 className="text-[14px] font-semibold">{t("alerts.title")}</h2>
          <p className="max-w-[72ch] text-[13px] text-ink-2">{t(body)}</p>
        </div>
        <Toggle
          checked={on}
          disabled={!can || busy}
          onChange={(to) => {
            setError(null);
            if (to) setReading(true);
            else void turn(false);
          }}
          label={t("alerts.title")}
          state
        />
      </div>

      {a.state === "locked" && (
        <div>
          <button type="button" className="btn-secondary" onClick={() => openKindGuide(kb)} data-alert-lights-guide>
            {t("guide.open")}
          </button>
        </div>
      )}

      {reading && a.state === "off" && (
        <div
          ref={risk}
          tabIndex={-1}
          role="group"
          aria-label={t("alerts.risk.title")}
          className="flex flex-col gap-2 rounded-lg border border-line bg-surface-2/60 p-4 text-[13px] outline-none"
          data-alert-lights-risk
        >
          <h3 className="font-semibold">{t("alerts.risk.title")}</h3>
          <p className="max-w-[76ch]">{t("alerts.risk.body")}</p>
          <p className="max-w-[76ch]">{a.limit === null ? t("alerts.risk.free") : t("alerts.risk.limit", { n: a.limit })}</p>
          <div className="mt-1 flex flex-wrap gap-2">
            <button type="button" className="btn-secondary" disabled={busy} onClick={() => { setReading(false); answered(); }}>
              {t("alerts.risk.cancel")}
            </button>
            <button type="button" className="btn-primary" disabled={busy} onClick={() => void turn(true)} data-alert-lights-ok>
              {t("alerts.risk.ok")}
            </button>
          </div>
        </div>
      )}

      {on && a.limit === null && <p className="text-[13px] text-ink-2">{t("alerts.free")}</p>}
      {on && a.limit !== null && (
        <div className="flex max-w-[420px] flex-col gap-1.5">
          <div className="flex justify-between text-[13px]">
            <span>{t("alerts.today")}</span>
            <span className="num" data-alert-lights-used>
              {a.used} / {a.limit}
            </span>
          </div>
          <div
            className="h-1.5 overflow-hidden rounded-full bg-surface-2"
            role="progressbar"
            aria-label={t("alerts.today")}
            aria-valuemin={0}
            aria-valuemax={a.limit}
            aria-valuenow={Math.min(a.used, a.limit)}
          >
            <div
              className={`h-full rounded-full ${a.state === "full" ? "bg-ink-3" : "bg-signal"}`}
              style={{ width: `${Math.min(100, (a.used / a.limit) * 100)}%` }}
            />
          </div>
        </div>
      )}
      {a.state === "full" && <p className="text-[13px]">{t("alerts.full", { n: a.limit ?? 0 })}</p>}
      {on && (
        <p className="max-w-[80ch] text-[12px] text-ink-3">
          {a.state === "on" && a.agents !== null && `${t("alerts.note", { agents: a.agents })} `}
          {t("alerts.note.others")}
        </p>
      )}
      {error && <ErrorText error={error} />}
    </section>
  );
}
