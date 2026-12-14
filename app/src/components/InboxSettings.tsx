// Settings › Inbox: how many of Keymotion's announcements, surveys and
// invitations come, and whether a reply or an important notice also shows
// as a Windows notification. Replies, keyboard support news and important
// notices come whatever is chosen.

import { AlertTriangle } from "lucide-react";
import { useEffect, useState } from "react";
import { inlineError, type InlineError } from "../lib/errors";
import { useT } from "../lib/i18n";
import type { InboxAnnouncements } from "../bindings/InboxAnnouncements";
import type { InboxSettings as Settings } from "../bindings/InboxSettings";
import { useInbox } from "../lib/inbox";
import { Row } from "./BackupCard";
import { Segmented, Toggle } from "./controls";
import { ErrorText } from "./ErrorText";

export function InboxSettings() {
  const t = useT();
  const settings = useInbox((s) => s.state?.settings ?? null);
  const load = useInbox((s) => s.load);
  const save = useInbox((s) => s.setSettings);
  const [error, setError] = useState<InlineError | null>(null);

  useEffect(() => {
    if (!useInbox.getState().state) load().catch(console.error);
  }, [load]);

  const change = (next: Settings) => {
    setError(null);
    save(next).catch((e) => setError(inlineError(e, t)));
  };

  return (
    <section className="rows" data-section="inbox" data-inbox-settings>
      <h2 className="section-title">{t("nav.inbox")}</h2>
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
