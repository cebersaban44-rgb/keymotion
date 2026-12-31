// After the first save of a kind that other owners' results opened on this
// keyboard (trial.rs `to_ask`): one line, once, whether it went right. "No"
// closes that way of writing here (or has Keymotion ask before the next save)
// and offers a report; either answer is the
// test guide's own, so the next owner of such a keyboard gains by it.

import { useState } from "react";
import type { UnlockStep } from "../bindings/UnlockStep";
import { useT } from "../lib/i18n";
import { trialAnswer } from "../lib/ipc";
import { ratingTrouble } from "../lib/rating";
import { useReport } from "../lib/report";
import { useActiveKeyboard } from "../lib/store";

export function WorkedAsk({ step }: { step: UnlockStep }) {
  const t = useT();
  const kb = useActiveKeyboard();
  const openReport = useReport((s) => s.openReport);
  // The keyboard leaves `ask` with the answer; what was said stays.
  const [said, setSaid] = useState<"yes" | "no" | null>(null);
  const [about] = useState(kb);
  const [closes] = useState(kb?.ask?.closes ?? true);
  const ask = kb?.ask;
  const answer = (yes: boolean) => {
    if (!ask) return;
    setSaid(yes ? "yes" : "no");
    if (!yes) ratingTrouble();
    trialAnswer(ask.key, step, yes ? { result: "worked" } : { result: "failed", how: "other" }).catch((e) => console.error("answer not kept", e));
  };
  if (said === "yes") return <span data-worked-ask="yes">{t("ask.thanks")}</span>;
  if (said === "no") {
    return (
      <span className="flex flex-wrap items-center gap-x-3 gap-y-1" data-worked-ask="no">
        {t(closes ? "ask.closed" : "ask.noted")}
        <button
          type="button"
          className="btn-subtle btn-sm"
          onClick={() =>
            openReport({
              kind: "bug",
              title: `[Keyboard] ${about?.modelName ?? "keyboard"} firmware ${about?.firmware ?? "?"}: ${step} didn't work`,
              context: `Opened by other owners' results, and didn't work here: ${step} on ${about?.modelName ?? "?"}, firmware ${about?.firmware ?? "?"}.`,
              model: about?.modelName,
            })
          }
        >
          {t("report.problem.report")}
        </button>
      </span>
    );
  }
  if (!ask?.steps.includes(step)) return null;
  return (
    <span className="flex flex-wrap items-center gap-x-3 gap-y-1" data-worked-ask="ask">
      {t("ask.right")}
      <span className="flex gap-1.5">
        <button type="button" className="btn-secondary btn-sm" onClick={() => answer(true)} data-worked-yes>
          {t("ask.yes")}
        </button>
        <button type="button" className="btn-secondary btn-sm" onClick={() => answer(false)} data-worked-no>
          {t("ask.no")}
        </button>
      </span>
    </span>
  );
}
