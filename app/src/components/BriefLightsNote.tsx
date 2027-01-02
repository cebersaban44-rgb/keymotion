// One quiet line where a page offers a light that comes by itself (a
// reminder's wave, a meeting, an agent's news): on some keyboards it shows
// only over a live light that is on, by itself only so many times a day once
// its owner turned that on (`KeyboardInfo.alertLights`), or not at all
// (`KeyboardFacts.briefLights`, `liveLights`). It goes away by itself once
// the facts say otherwise; its words are `brief.*`.

import { briefLights, ruleLights } from "../lib/differences";
import { useT, type MessageKey } from "../lib/i18n";
import { useActiveKeyboard, useApp } from "../lib/store";

/** `agents`: on the agents' page, whose lights have a part of the day's.
 *  `rule`: of a program's rule, whose light is never let come by itself. */
export function BriefLightsNote({ agents, rule }: { agents?: boolean; rule?: boolean }) {
  const t = useT();
  const kb = useActiveKeyboard();
  const shows = rule ? ruleLights(kb) : briefLights(kb);
  const setPage = useApp((s) => s.setPage);
  if (!kb || shows === "always") return null;
  const alerts = rule ? undefined : kb.alertLights;
  const on = alerts?.state === "on" || alerts?.state === "full";
  let link: MessageKey = "brief.why";
  if (alerts) link = on ? "brief.settings" : "brief.also";
  return (
    <span className="block max-w-[80ch] text-[12px] text-ink-2" data-brief-lights={on ? alerts.state : shows}>
      {on ? t(alerts.state === "full" ? "brief.full" : "brief.on", { n: alerts.limit ?? 0 }) : t(rule ? `brief.rule.${shows}` : `brief.${shows}`)}{" "}
      {agents && alerts?.state === "on" && alerts.agents !== null && `${t("brief.agents", { n: alerts.agents })} `}
      <button type="button" className="text-signal hover:underline" onClick={() => setPage("connection")}>
        {t(link)}
      </button>
    </span>
  );
}
