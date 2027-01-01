// These keys work while Keymotion runs: said beside them, with the switch
// that starts it with Windows (the same setting as on the Settings page).

import { ArrowUpRight } from "lucide-react";
import { useEffect, useState } from "react";
import type { BackgroundSettings } from "../../bindings/BackgroundSettings";
import { inlineError, type InlineError } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { getBackground, openWindowsPage, setBackground } from "../../lib/ipc";
import { Toggle } from "../controls";
import { ErrorText } from "../ErrorText";
import { TrayPicture } from "./scenes";

export function NeedsCard() {
  const t = useT();
  const [settings, setSettings] = useState<BackgroundSettings | null>(null);
  const [error, setError] = useState<InlineError | null>(null);
  useEffect(() => {
    getBackground().then(setSettings, console.error);
  }, []);
  const starts = !!settings && settings.startWithWindows && !settings.startTurnedOff;
  const change = (startWithWindows: boolean) => {
    if (!settings) return;
    setError(null);
    setBackground({ ...settings, startWithWindows }).then(setSettings, (e) => setError(inlineError(e, t)));
  };
  return (
    <section className="card overflow-hidden text-[13px]" data-action-needs>
      {!starts && <TrayPicture label={t("act.tray.picture")} />}
      <div className="flex flex-col gap-3 px-[18px] py-3.5">
        <div>
          <b className="text-[14px] font-semibold">{t("act.needs.title")}</b>
          {/* Only true while closing the window keeps it running. */}
          {settings?.closeToTray && <p className="mt-0.5 text-ink-2">{t("act.needs.body")}</p>}
        </div>
        <div className="flex items-center gap-3.5 border-t border-line pt-3">
          <span className="flex-1">{t("bg.start")}</span>
          {settings?.startLocked ? (
            <button type="button" className="btn-secondary" onClick={() => void openWindowsPage("startup-apps")}>
              {t("bg.start.openSettings")}
              <ArrowUpRight size={14} aria-hidden />
            </button>
          ) : (
            <Toggle label={t("bg.start")} checked={starts} disabled={!settings} onChange={change} />
          )}
        </div>
        {error && <ErrorText className="text-danger" error={error} />}
      </div>
    </section>
  );
}
