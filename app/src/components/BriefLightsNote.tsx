// One quiet line where a page offers a light that comes by itself (a
// reminder's wave, a meeting, an agent's news): on some keyboards it shows
// only over a live light that is on, or not at all
// (`KeyboardFacts.briefLights`, `liveLights`). It goes away by itself once
// the facts say otherwise; its words are `brief.*`.

import { briefLights } from "../lib/differences";
import { useT } from "../lib/i18n";
import { useActiveKeyboard, useApp } from "../lib/store";

export function BriefLightsNote() {
  const t = useT();
  const shows = briefLights(useActiveKeyboard());
  const setPage = useApp((s) => s.setPage);
  if (shows === "always") return null;
  return (
    <span className="block max-w-[80ch] text-[12px] text-ink-2" data-brief-lights={shows}>
      {t(`brief.${shows}`)}{" "}
      <button type="button" className="text-signal hover:underline" onClick={() => setPage("connection")}>
        {t("brief.why")}
      </button>
    </span>
  );
}
