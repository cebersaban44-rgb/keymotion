import { AlertTriangle, ArrowUpRight } from "lucide-react";
import { useEffect, useState } from "react";
import type { BackgroundSettings } from "../bindings/BackgroundSettings";
import { inlineError, type InlineError } from "../lib/errors";
import { startsWithWindows } from "../lib/background";
import { useT } from "../lib/i18n";
import { getBackground, openWindowsPage, setBackground } from "../lib/ipc";
import { useReport } from "../lib/report";
import { useUpdates } from "../lib/updates";
import { Row, secondaryButton } from "./BackupCard";
import { Toggle } from "./controls";
import { ErrorText } from "./ErrorText";

/** Keep running in the tray when the window is closed; start with Windows,
 *  or only look for new messages then. */
export function BackgroundCard() {
  const t = useT();
  const store = useUpdates((s) => !!s.state?.store);
  const [settings, setSettings] = useState<BackgroundSettings | null>(null);
  const [error, setError] = useState<InlineError | null>(null);

  // Read again once the report window closes: it can turn the look on.
  const reporting = useReport((s) => !!s.request);
  useEffect(() => {
    if (!reporting) getBackground().then(setSettings, console.error);
  }, [reporting]);

  const change = (next: BackgroundSettings) => {
    setError(null);
    setBackground(next).then(setSettings, (e) => setError(inlineError(e, t)));
  };

  // Turned off in Task Manager: Windows skips it, so the switch shows off.
  const startOn = !!settings && startsWithWindows(settings);
  // The Store build, turned off in Windows' settings: only they turn it on.
  const locked = !!settings?.startLocked;
  const startHint = locked ? t("bg.start.locked") : settings?.startTurnedOff ? t("bg.start.off") : t("bg.start.hint");

  return (
    <section className="rows">
      <h2 className="section-title">{t("bg.title")}</h2>
      <p className="max-w-[80ch] pb-2 text-[13px] text-ink-2">{t("bg.intro")}</p>
      <Row label={t("bg.tray")} hint={t("bg.tray.hint")}>
        <Toggle
          label={t("bg.tray")}
          checked={settings?.closeToTray ?? true}
          disabled={!settings}
          onChange={(v) => settings && change({ ...settings, closeToTray: v })}
        />
      </Row>
      <Row label={t("bg.start")} hint={startHint}>
        {locked ? (
          <button type="button" className={secondaryButton} onClick={() => void openWindowsPage("startup-apps")}>
            {t("bg.start.openSettings")}
            <ArrowUpRight size={14} aria-hidden />
          </button>
        ) : (
          <Toggle
            label={t("bg.start")}
            checked={startOn}
            disabled={!settings}
            onChange={(v) => settings && change({ ...settings, startWithWindows: v, startTurnedOff: false })}
          />
        )}
      </Row>
      <Row label={t("bg.look")} hint={t(startOn ? "bg.look.notNeeded" : locked ? "bg.start.locked" : store ? "bg.look.hint.store" : "bg.look.hint")}>
        <Toggle
          label={t("bg.look")}
          checked={!!settings?.lookAtSignIn}
          disabled={!settings || startOn || locked}
          onChange={(v) => settings && change({ ...settings, startWithWindows: false, lookAtSignIn: v })}
        />
      </Row>
      {error && (
        <p role="alert" className="flex items-start gap-2 pt-1 text-[13px] text-danger">
          <AlertTriangle size={14} className="mt-0.5 shrink-0" />
          <ErrorText error={error} />
        </p>
      )}
    </section>
  );
}
