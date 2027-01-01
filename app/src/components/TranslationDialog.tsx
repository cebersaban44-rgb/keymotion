// "Found a mistake in the translation?": one question, the page, Send. Opened
// from Settings, under the language, and from the report window. It goes the
// way a report goes, so a reply can come back to the inbox, but it is about a
// text alone: nothing of the keyboard, no diagnostics, no records, no e-mail.

import { ArrowUpRight, Check, CircleCheck, Copy, Languages, Loader2, X } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { copyText } from "../lib/diagnostics";
import { intlTag, useT, type MessageKey } from "../lib/i18n";
import { openIssue } from "../lib/ipc";
import { reportFailure, sendReport, type TranslationRequest } from "../lib/report";
import { PAGE_IDS, useApp, type PageId } from "../lib/store";

const FIELD = "w-full rounded-lg border border-line bg-bg-raise px-3 text-[13px]";
type Sending = { state: "writing" | "busy" | "sent" } | { state: "failed"; error: string };

export function TranslationDialog({ request, onClose }: { request: TranslationRequest; onClose: () => void }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const [text, setText] = useState(request.text ?? "");
  const [page, setPage] = useState<PageId | "other">(request.page);
  const [sending, setSending] = useState<Sending>({ state: "writing" });
  const [copied, setCopied] = useState<"no" | "copied" | "opened" | "failed">("no");
  // Close once it is sent, Try again when it couldn't be.
  const main = useRef<HTMLButtonElement>(null);
  const failure = useRef<HTMLDivElement>(null);
  const sent = sending.state === "sent";
  const busy = sending.state === "busy";
  // Something written: Escape doesn't throw it away (Cancel and the x do).
  // While it is being sent nothing closes the window: it would go all the same.
  const dirty = !sent && text.trim() !== "";

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !dirty && !document.querySelector('[role="alertdialog"]')) {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, dirty]);
  useEffect(() => {
    if (sending.state === "sent" || sending.state === "failed") main.current?.focus();
    // In a low window it would start below the edge.
    failure.current?.scrollIntoView({ block: "end" });
  }, [sending.state]);

  // English around the user's words, like every report (we read it).
  const body = `Page: ${page === "other" ? "something else" : page}\n\nIn their words:\n${text.trim()}`;
  const send = async () => {
    setSending({ state: "busy" });
    try {
      await sendReport({ kind: "translation", body, notifySupported: false }, locale);
      setSending({ state: "sent" });
    } catch (e) {
      setSending({ state: "failed", error: e instanceof Error ? e.message : String(e) });
    }
  };
  const instead = async (how: "copied" | "opened") => {
    try {
      await copyText(body);
      if (how === "opened") await openIssue("bug", `[Translation] ${intlTag(locale)}`);
      setCopied(how);
    } catch (e) {
      console.error(e);
      setCopied("failed");
    }
  };

  return (
    <motion.div
      className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.15 }}
    >
      <motion.div
        role="dialog"
        aria-modal="true"
        aria-labelledby="translation-title"
        className="dlg flex max-h-full w-full max-w-[480px] flex-col"
        initial={{ opacity: 0, y: 8, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={{ opacity: 0, y: 4, scale: 0.98 }}
        transition={{ duration: 0.18, ease: "easeOut" }}
        data-translation-dialog={sending.state}
      >
        <div className="flex min-h-0 flex-col gap-4 overflow-y-auto p-6">
          <div className="flex items-start gap-3">
            <span className="grid h-9 w-9 shrink-0 place-items-center rounded-full bg-signal/15 text-signal">
              <Languages size={17} aria-hidden />
            </span>
            <h2 id="translation-title" className="subtitle flex-1 pt-1">
              {t("settings.language.fix")}
            </h2>
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              aria-label={t("report.close")}
              className="flex h-8 w-8 items-center justify-center rounded-md text-ink-3 enabled:hover:bg-surface-2 enabled:hover:text-ink disabled:opacity-40"
            >
              <X size={15} aria-hidden />
            </button>
          </div>

          {sent ? (
            <div className="flex flex-col gap-2" role="status">
              <p className="flex items-center gap-2 text-[15px] font-semibold">
                <CircleCheck size={19} className="text-ok" aria-hidden />
                {t("report.sent")}
              </p>
              <p className="text-[13px] text-ink-2">{t("report.sent.body")}</p>
            </div>
          ) : (
            <>
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.translation.ask")}
                <textarea
                  className={`${FIELD} min-h-[92px] resize-y py-2`}
                  value={text}
                  onChange={(e) => setText(e.target.value)}
                  placeholder={locale === "zh-CN" ? "“…” → “…”" : "«…» → «…»"}
                  maxLength={2000}
                  readOnly={busy}
                  autoFocus
                  data-translation-text
                />
              </label>
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.translation.page")}
                <select className={`${FIELD} h-9`} value={page} onChange={(e) => setPage(e.target.value as PageId | "other")} disabled={busy} data-translation-page>
                  {PAGE_IDS.map((p) => (
                    <option key={p} value={p}>
                      {t(`nav.${p}` as MessageKey)}
                    </option>
                  ))}
                  <option value="other">{t("report.doing.other")}</option>
                </select>
              </label>
              <p className="text-[12px] text-ink-3">{t("report.translation.sends")}</p>
              {sending.state === "failed" && (
                <div ref={failure} className="flex flex-col gap-2" role="alert" data-translation-failed>
                  <p className="text-[13px] font-semibold">{t("report.fail.title")}</p>
                  <p className="text-[13px] text-ink-2">{t(reportFailure(sending.error))}</p>
                  <div className="flex flex-wrap gap-2">
                    <button type="button" className="btn-secondary" onClick={() => void instead("copied")}>
                      {copied === "copied" ? <Check size={14} aria-hidden /> : <Copy size={14} aria-hidden />}
                      {t("report.copy")}
                    </button>
                    <button type="button" className="btn-secondary" onClick={() => void instead("opened")}>
                      {t("report.github")}
                      <ArrowUpRight size={14} aria-hidden />
                    </button>
                  </div>
                  {copied === "opened" && <p className="text-[12.5px] text-ink-2">{t("report.opened")}</p>}
                  {copied === "failed" && <p className="text-[12.5px] text-danger">{t("report.failed")}</p>}
                </div>
              )}
            </>
          )}
        </div>

        <div className={`dlg-foot ${sent ? "" : "!justify-between"}`}>
          {sent ? (
            <button ref={main} type="button" className="btn-primary justify-center" onClick={onClose} data-translation-close>
              {t("report.close")}
            </button>
          ) : (
            <>
              <button type="button" className="btn-secondary justify-center" onClick={onClose} disabled={busy} data-translation-cancel>
                {t("report.cancel")}
              </button>
              <button
                ref={main}
                type="button"
                className="btn-primary justify-center"
                onClick={() => void send()}
                disabled={busy || !text.trim()}
                data-translation-send
              >
                {busy && <Loader2 size={14} className="animate-spin" aria-hidden />}
                {t(busy ? "report.sending" : sending.state === "failed" ? "report.retry" : "report.send.worker")}
              </button>
            </>
          )}
        </div>
      </motion.div>
    </motion.div>
  );
}
