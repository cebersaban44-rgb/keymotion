import { ArrowUpRight, Check, Copy } from "lucide-react";
import { useState } from "react";
import type { ThemePreference } from "../bindings/ThemePreference";
import { BackgroundCard } from "../components/BackgroundCard";
import { BackupCard, Row, secondaryButton } from "../components/BackupCard";
import { UpdateRows } from "../components/Updates";
import { CalibrationCard } from "../components/CalibrationCard";
import { InboxSettings } from "../components/InboxSettings";
import { RatingRow } from "../components/RatingCard";
import { UsageRows } from "../components/UsageConsent";
import { Segmented } from "../components/controls";
import { copyDiagnostics } from "../lib/diagnostics";
import { unplacedError } from "../lib/errors";
import { ASKS_FOR_MISTAKES, LOCALE_NAMES, LOCALES, useT, type Locale, type MessageKey } from "../lib/i18n";
import { openFolder, openIssue, openLink } from "../lib/ipc";
import { docsPage } from "../lib/offline";
import { useReport } from "../lib/report";
import { useApp } from "../lib/store";
import { useUpdates } from "../lib/updates";

export function Settings() {
  const t = useT();
  // The Microsoft Store build never asks GitHub for a new version.
  const store = useUpdates((s) => !!s.state?.store);
  const { theme, setTheme, locale, setLocale, env } = useApp();
  // The order Windows uses.
  const themes: ThemePreference[] = ["light", "dark", "system"];
  // An import may replace the calibration: its card reads it again.
  const [imports, setImports] = useState(0);
  const [copied, setCopied] = useState<"no" | "busy" | "yes" | "failed">("no");
  const openReport = useReport((s) => s.openReport);

  const copy = () => {
    setCopied("busy");
    copyDiagnostics().then(
      () => {
        setCopied("yes");
        setTimeout(() => setCopied((c) => (c === "yes" ? "no" : c)), 2500);
      },
      (e) => {
        console.error(e);
        setCopied("failed");
      },
    );
  };

  return (
    <div className="flex max-w-[1000px] flex-col gap-6">
      <header>
        <h1 className="page-title">{t("nav.settings")}</h1>
        <p className="page-desc">{t("settings.desc")}</p>
      </header>

      <section className="rows" data-section="appearance">
        <h2 className="section-title">{t("settings.appearance")}</h2>
        <Row label={t("settings.theme")}>
          <Segmented
            label={t("settings.theme")}
            value={theme}
            onChange={setTheme}
            options={themes.map((v) => ({ value: v, label: t(`settings.theme.${v}` as MessageKey) }))}
          />
        </Row>
        <Row label={t("settings.language")}>
          <Segmented<Locale>
            label={t("settings.language")}
            value={locale}
            onChange={setLocale}
            options={LOCALES.map((l) => ({ value: l, label: LOCALE_NAMES[l], lang: l }))}
          />
        </Row>
        {ASKS_FOR_MISTAKES.includes(locale) && (
          <Row sub label={t("settings.language.fix")}>
            <button
              type="button"
              onClick={() => openReport({ kind: "translation", page: useApp.getState().beforeSettings })}
              className={secondaryButton}
              data-translation-open
            >
              {t("settings.language.fix.button")}
            </button>
          </Row>
        )}
      </section>

      <BackgroundCard />

      <InboxSettings />

      <CalibrationCard key={imports} />

      <BackupCard onImported={() => setImports((n) => n + 1)} />

      <section className="rows" data-section="about">
        <h2 className="section-title">{t("settings.about")}</h2>
        <UpdateRows />
        <UsageRows />
        <Row label={t("settings.backdrop")}>
          <span className="num text-[13px] text-ink-2" title={env && env.osBuild > 0 ? t("settings.build", { build: env.osBuild }) : undefined}>
            {env?.mica ? t("settings.backdrop.mica") : t("settings.backdrop.solid")}
          </span>
        </Row>
        <Row label={t("settings.guide")} hint={t("settings.guide.hint")}>
          <button
            type="button"
            onClick={() => openLink(docsPage("", locale)).catch((e) => unplacedError(e, t))}
            className={secondaryButton}
            data-guide-open
          >
            {t("settings.guide.open")}
            <ArrowUpRight size={14} aria-hidden />
          </button>
        </Row>
        <Row label={t("report.feedback")} hint={t("report.feedback.hint")}>
          <div className="flex flex-wrap justify-end gap-2">
            <button
              type="button"
              onClick={() => openReport({ kind: "bug", title: "" })}
              className={secondaryButton}
              data-report-open
            >
              {t("report.settings.problem")}
            </button>
            <button
              type="button"
              onClick={() => openIssue("idea", "").catch((e) => unplacedError(e, t))}
              className={secondaryButton}
            >
              {t("report.settings.idea")}
              <ArrowUpRight size={14} aria-hidden />
            </button>
          </div>
        </Row>
        <RatingRow />
        <Row
          label={t("data.diag")}
          hint={copied === "yes" ? t("data.diag.copied") : copied === "failed" ? t("data.diag.failed") : t("data.diag.hint")}
        >
          <button type="button" onClick={copy} disabled={copied === "busy"} className={secondaryButton}>
            {copied === "yes" ? <Check size={14} /> : <Copy size={14} />}
            {t("data.diag.copyShort")}
          </button>
        </Row>
        <Row label={t("data.logs")} hint={t("data.logs.hint")}>
          <button type="button" onClick={() => openFolder("logs").catch((e) => unplacedError(e, t))} className={secondaryButton}>
            {t("data.open")}
          </button>
        </Row>
        <Row label={t("data.folder")} hint={t("data.folder.hint")}>
          <button type="button" onClick={() => openFolder("data").catch((e) => unplacedError(e, t))} className={secondaryButton}>
            {t("data.open")}
          </button>
        </Row>
        <Row label={t("data.privacy")} hint={t(store ? "data.privacy.body.store" : "data.privacy.body")} />
      </section>
    </div>
  );
}
