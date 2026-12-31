// Settings › Inbox: how many of Keymotion's announcements, surveys and
// invitations come and whether they show as Windows notifications too (off
// until the user says yes), and whether a reply or an important notice does.
// Replies, keyboard support news and important notices come whatever is
// chosen. While Windows shows none of Keymotion's notifications, a line says
// so and opens the place to change that.

import { AlertTriangle, ArrowUpRight, BellOff } from "lucide-react";
import { useEffect, useState } from "react";
import { inlineError, type InlineError } from "../lib/errors";
import { useT } from "../lib/i18n";
import type { InboxAnnouncements } from "../bindings/InboxAnnouncements";
import type { InboxSettings as Settings } from "../bindings/InboxSettings";
import { useInbox } from "../lib/inbox";
import { noticesBlocked, openWindowsPage } from "../lib/ipc";
import { Row, secondaryButton } from "./BackupCard";
import { InfoBar, Segmented, Toggle } from "./controls";
import { ErrorText } from "./ErrorText";

export function InboxSettings() {
  const t = useT();
  const settings = useInbox((s) => s.state?.settings ?? null);
  const load = useInbox((s) => s.load);
  const save = useInbox((s) => s.setSettings);
  const [error, setError] = useState<InlineError | null>(null);
  const [blocked, setBlocked] = useState(false);

  // Asked again when the user comes back, perhaps from Windows' settings.
  useEffect(() => {
    const ask = () => void noticesBlocked().then(setBlocked, console.error);
    ask();
    window.addEventListener("focus", ask);
    return () => window.removeEventListener("focus", ask);
  }, []);

  useEffect(() => {
    if (!useInbox.getState().state) load().catch(console.error);
  }, [load]);

  const change = (next: Settings) => {
    setError(null);
    save(next).catch((e) => setError(inlineError(e, t)));
  };

  const newsOff = settings?.announcements === "off";

  return (
    <section className="rows" data-section="inbox" data-inbox-settings>
      <h2 className="section-title">{t("nav.inbox")}</h2>
      {blocked && (
        <InfoBar
          tone="warn"
          icon={<BellOff size={20} strokeWidth={1.6} />}
          title={t("inbox.set.winoff.title")}
          data="notices-blocked"
          className="mb-1"
          live
          actions={
            <button type="button" className={secondaryButton} onClick={() => void openWindowsPage("notifications").catch(console.error)}>
              {t("inbox.set.winoff.open")}
              <ArrowUpRight size={14} aria-hidden />
            </button>
          }
        >
          {t("inbox.set.winoff.body")}
        </InfoBar>
      )}
      <Row label={t("inbox.set.news")} hint={t("inbox.set.news.hint")}>
        <Segmented<InboxAnnouncements>
          label={t("inbox.set.news")}
          value={settings?.announcements ?? "on"}
          disabled={!settings}
          onChange={(v) => settings && change({ ...settings, announcements: v })}
          options={[
            { value: "on", label: t("inbox.set.on") },
            { value: "important", label: t("inbox.set.important") },
            { value: "off", label: t("inbox.set.off") },
          ]}
        />
      </Row>
      <Row sub label={t("inbox.set.newsNotice")} hint={t(newsOff ? "inbox.set.newsNotice.off" : "inbox.set.newsNotice.hint")}>
        <Toggle
          state
          label={t("inbox.set.newsNotice")}
          checked={!newsOff && settings?.newsNotice === true}
          disabled={!settings || newsOff}
          onChange={(v) => settings && change({ ...settings, newsNotice: v })}
        />
      </Row>
      <Row label={t("inbox.set.notice")} hint={t("inbox.set.notice.hint")}>
        <Toggle
          state
          label={t("inbox.set.notice")}
          checked={settings?.windowsNotice ?? true}
          disabled={!settings}
          onChange={(v) => settings && change({ ...settings, windowsNotice: v })}
        />
      </Row>
      <p className="max-w-[80ch] pt-1 text-[13px] text-ink-2">{t("inbox.set.always")}</p>
      {error && (
        <p role="alert" className="flex items-start gap-2 pt-1 text-[13px] text-danger">
          <AlertTriangle size={14} className="mt-0.5 shrink-0" />
          <ErrorText error={error} />
        </p>
      )}
    </section>
  );
}
