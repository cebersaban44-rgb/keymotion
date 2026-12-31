// Your reports and our replies (plan Konu 2.5c), and "Delete my data"
// (Settings › About). A new reply also comes to the inbox, whose corner
// card says so (components/InboxCard.tsx).

import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import type { MyReports } from "../bindings/MyReports";
import { useHoldPage, useReturnFocus } from "../lib/focus";
import { useT, type MessageKey } from "../lib/i18n";
import { useInbox } from "../lib/inbox";
import { useApp } from "../lib/store";
import { forgetData, myReports, repliesSeen, useUsage } from "../lib/usage";
import { Row, secondaryButton } from "./BackupCard";

/** "Your reports", opened from a reply in the inbox or from Settings. */
export function MyReportsDialog() {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const isOpen = useUsage((s) => s.reportsOpen);
  const open = useUsage((s) => s.openReports);
  const [data, setData] = useState<MyReports | null>(null);
  const [failed, setFailed] = useState(false);
  useHoldPage(isOpen);
  useReturnFocus(isOpen);
  useEffect(() => {
    if (!isOpen) return;
    setData(null);
    setFailed(false);
    myReports().then(
      (d) => {
        setData(d);
        const newest = d.reports.flatMap((r) => r.replies.map((p) => p.at)).sort().pop();
        if (newest) repliesSeen(newest);
      },
      (e) => {
        console.error(e);
        setFailed(true);
      },
    );
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && open(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isOpen, open]);
  // A reply is answered in the inbox, where it is a message of its own.
  const inbox = useInbox((s) => s.state?.items);
  const itemOf = (report: number, at: string | undefined) => (at ? inbox?.find((i) => i.id === `reply:${report}:${Date.parse(at)}`) : undefined);
  const when = (iso: string) => new Date(iso).toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" });

  return (
    <AnimatePresence>
      {isOpen && (
        <motion.div
          className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={() => open(false)}
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby="my-reports-title"
            className="dlg flex max-h-[80vh] w-full max-w-[600px] flex-col"
            onClick={(e) => e.stopPropagation()}
            data-my-reports
          >
            <div className="flex min-h-0 flex-col gap-3 overflow-y-auto p-6">
              <h2 id="my-reports-title" className="subtitle">
                {t("reports.title")}
              </h2>
              {failed && <p className="text-danger">{t("reports.failed")}</p>}
              {!failed && !data && <p className="text-ink-3">{t("reports.loading")}</p>}
              {data && data.reports.length === 0 && <p className="text-ink-2">{t("reports.empty")}</p>}
              {data?.reports
                .slice()
                .reverse()
                .map((r) => (
                  <section key={r.id} className="rounded-lg border border-line bg-bg-raise p-3.5" data-report-id={r.id}>
                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                      <span className="text-[13.5px] font-semibold">{t(`reports.kind.${r.kind}` as MessageKey)}</span>
                      <span className="text-[12px] text-ink-3">
                        {when(r.sent)} · {t(`reports.status.${r.status}` as MessageKey)}
                      </span>
                    </div>
                    {r.replies.map((p, i) => (
                      <div key={i} className="mt-2.5 border-l-2 border-signal/50 pl-3">
                        <p className="text-[13px] whitespace-pre-wrap">{p.text}</p>
                        <p className="mt-1 text-[11.5px] text-ink-3">
                          {when(p.at)}
                          {p.solvedIn ? ` · ${t("reports.solvedIn", { version: p.solvedIn })}` : ""}
                        </p>
                      </div>
                    ))}
                    {(() => {
                      const item = itemOf(r.id, r.replies.at(-1)?.at);
                      return (
                        item && (
                          <button
                            type="button"
                            className="mt-2.5 text-[13px] text-signal hover:underline"
                            onClick={() => {
                              open(false);
                              useInbox.getState().openItem(item.id);
                            }}
                            data-report-write={r.id}
                          >
                            {t("reports.write")}
                          </button>
                        )
                      );
                    })()}
                  </section>
                ))}
            </div>
            <div className="dlg-foot">
              <button type="button" className="btn-secondary justify-center" onClick={() => open(false)} autoFocus>
                {t("reports.close")}
              </button>
            </div>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** Settings › About: your reports, and "Delete my data" with its question. */
export function ReportRows() {
  const t = useT();
  const open = useUsage((s) => s.openReports);
  const load = useUsage((s) => s.load);
  const [asking, setAsking] = useState(false);
  const [state, setState] = useState<"idle" | "busy" | "done" | "failed">("idle");
  // Over the Settings page, which goes out of reach meanwhile; focus goes
  // back to "Delete my data" afterwards.
  useHoldPage(asking);
  useReturnFocus(asking);
  useEffect(() => {
    if (!asking || state === "busy") return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setAsking(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [asking, state]);
  const forget = () => {
    setState("busy");
    forgetData().then(
      () => {
        setState("done");
        setAsking(false);
        load().catch(console.error);
        // Replies to the deleted reports leave the inbox too.
        useInbox.getState().load().catch(console.error);
      },
      (e) => {
        console.error(e);
        setState("failed");
      },
    );
  };
  return (
    <>
      <Row label={t("settings.reports")} hint={t("settings.reports.hint")}>
        <button type="button" className={secondaryButton} onClick={() => open(true)}>
          {t("settings.reports.show")}
        </button>
      </Row>
      <Row label={t("settings.forget")} hint={state === "done" ? t("forget.done") : t("settings.forget.hint")}>
        <button type="button" className={`${secondaryButton} text-danger`} onClick={() => setAsking(true)}>
          {t("settings.forget")}
        </button>
      </Row>
      {/* Said once it's done (the row's hint changes silently). */}
      <p className="sr-only" aria-live="polite">
        {state === "done" ? t("forget.done") : ""}
      </p>
      {createPortal(
      <AnimatePresence>
        {asking && (
          <motion.div
            className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
          >
            <div
              role="alertdialog"
              aria-modal="true"
              aria-labelledby="forget-title"
              aria-describedby="forget-body"
              className="dlg flex w-full max-w-[480px] flex-col"
              data-forget
            >
              <div className="flex flex-col gap-3 p-6">
                <h2 id="forget-title" className="subtitle">
                  {t("forget.title")}
                </h2>
                <p id="forget-body" className="text-ink-2">
                  {t("forget.body")}
                </p>
                {state === "failed" && (
                  <p className="text-[13px] text-danger" role="alert">
                    {t("forget.failed")}
                  </p>
                )}
                <p className="text-[13px] text-ink-3 empty:hidden" role="status">
                  {state === "busy" ? t("forget.busy") : ""}
                </p>
              </div>
              <div className="dlg-foot">
                <button type="button" className="btn-secondary justify-center" onClick={() => setAsking(false)} autoFocus>
                  {t("forget.no")}
                </button>
                <button type="button" className="btn-secondary justify-center text-danger" onClick={forget} disabled={state === "busy"}>
                  {t("forget.yes")}
                </button>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>,
      document.body,
      )}
    </>
  );
}
