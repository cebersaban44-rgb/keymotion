// An error said where the user acted (lib/errors.ts `inlineError`): its
// message and, after an unexpected one, "Report the problem", which opens
// the report window with the error's own text. The one place the error is
// said: the corner card never repeats it.

import type { InlineError } from "../lib/errors";
import { useT } from "../lib/i18n";
import { problemTitle, useReport } from "../lib/report";

export function ErrorText({
  error,
  className,
  onReport,
}: {
  error: InlineError;
  className?: string;
  /** Run first, by a dialog the report window must not open behind (the
   *  quit question steps aside). */
  onReport?: () => void;
}) {
  const t = useT();
  const openReport = useReport((s) => s.openReport);
  const report = error.report;
  return (
    <span className={className} data-error-text>
      {error.message}
      {report && (
        <>
          {" "}
          <button
            type="button"
            className="font-medium text-signal hover:underline"
            data-error-report
            onClick={() => {
              onReport?.();
              openReport({ kind: "bug", title: problemTitle(report), context: report });
            }}
          >
            {t("report.problem.report")}
          </button>
        </>
      )}
    </span>
  );
}
