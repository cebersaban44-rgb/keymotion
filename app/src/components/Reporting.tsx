import { TriangleAlert, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import type { CrashNote } from "../bindings/CrashNote";
import { useT } from "../lib/i18n";
import { crashPending, crashSeen } from "../lib/ipc";
import { crashTitle, problemTitle, useReport } from "../lib/report";
import { InboxCard } from "./InboxCard";
import { RatingCard } from "./RatingCard";
import { ReportDialog } from "./ReportDialog";
import { TranslationDialog } from "./TranslationDialog";
import { UpdateRequired } from "./UpdateRequired";
import { UsageCard } from "./UsageConsent";
import { useCornerRight } from "../lib/aaGuide";
import { useHoldPage, usePageHeld, useReturnFocus } from "../lib/focus";

/** The report dialog and the notices that offer it: an unexpected error,
 *  and a crash note from an earlier run. Top right, clear of the save bars
 *  at the bottom of the pages. */
export function Reporting() {
  const request = useReport((s) => s.request);
  const closeReport = useReport((s) => s.closeReport);
  useHoldPage(!!request);
  useReturnFocus(!!request);
  // Behind a dialog, the cards are out of reach like the page.
  const held = usePageHeld();
  // Left of the test guide while it is open, never over it.
  const right = useCornerRight();
  return (
    <>
      {/* Every corner card in one stack, so none covers another. */}
      <div className={`pointer-events-none fixed top-5 z-40 flex w-[360px] flex-col gap-3 ${right}`} inert={held}>
        <LastRunNotice />
        <ProblemNotice />
        <UpdateRequired />
        <InboxCard />
        <UsageCard />
        <RatingCard />
      </div>
      <AnimatePresence>
        {request &&
          (request.kind === "translation" ? (
            <TranslationDialog key="translation" request={request} onClose={closeReport} />
          ) : (
            <ReportDialog key="report" request={request} onClose={closeReport} />
          ))}
      </AnimatePresence>
    </>
  );
}

const noticeClass = "card pointer-events-auto flex flex-col gap-2.5 p-4 shadow-xl";

/** "Something unexpected went wrong", once per error; it goes after a while. */
function ProblemNotice() {
  const t = useT();
  const problem = useReport((s) => s.problem);
  const dismiss = useReport((s) => s.dismissProblem);
  const openReport = useReport((s) => s.openReport);
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (!problem || held) return;
    const id = window.setTimeout(dismiss, 20_000);
    return () => window.clearTimeout(id);
  }, [problem, held, dismiss]);
  return (
    <AnimatePresence>
      {problem && (
        <motion.div
          key="problem"
          initial={{ opacity: 0, y: -8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          className={noticeClass}
          role="status"
          data-problem-notice
          onMouseEnter={() => setHeld(true)}
          onMouseLeave={() => setHeld(false)}
          onFocus={() => setHeld(true)}
        >
          <NoticeHead title={t("report.problem.title")} onClose={dismiss} />
          <p className="text-[12.5px] text-ink-2">{t("report.problem.body")}</p>
          <button
            type="button"
            onClick={() => openReport({ kind: "bug", title: problemTitle(problem), context: problem })}
            className="self-start text-[12.5px] font-medium text-signal hover:underline"
          >
            {t("report.problem.report")}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** A crash note from an earlier run, offered once at start. */
function LastRunNotice() {
  const t = useT();
  const openReport = useReport((s) => s.openReport);
  const [note, setNote] = useState<CrashNote | null>(null);
  useEffect(() => {
    crashPending().then(setNote, console.error);
  }, []);
  const done = () => {
    if (note) crashSeen(note.name).catch(console.error);
    setNote(null);
  };
  return (
    <AnimatePresence>
      {note && (
        <motion.div
          key="crash"
          initial={{ opacity: 0, y: -8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          className={noticeClass}
          role="status"
          data-crash-notice
        >
          <NoticeHead title={t("report.crash.title")} onClose={done} />
          <p className="text-[12.5px] text-ink-2">{t("report.crash.body")}</p>
          <button
            type="button"
            onClick={() => {
              openReport({ kind: "bug", reportKind: "crash", title: crashTitle(note.text), context: note.text });
              done();
            }}
            className="self-start text-[12.5px] font-medium text-signal hover:underline"
          >
            {t("report.crash.report")}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function NoticeHead({ title, onClose }: { title: string; onClose: () => void }) {
  const t = useT();
  return (
    <div className="flex items-start justify-between gap-2">
      <span className="flex items-center gap-2 text-[13px] font-semibold">
        <TriangleAlert size={14} className="shrink-0 text-warn" aria-hidden />
        {title}
      </span>
      <button
        type="button"
        onClick={onClose}
        aria-label={t("report.close")}
        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-ink-3 hover:bg-surface-2 hover:text-ink"
      >
        <X size={14} />
      </button>
    </div>
  );
}
