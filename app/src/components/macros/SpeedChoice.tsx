// "Speed: Fast (0.4 seconds) / As I recorded it (3.6 seconds)": how fast a
// macro runs, where its recording is named and where it is edited
// (lib/macroSpeed.ts). Not there when both take as long.

import { useState } from "react";
import type { MacroStepInfo } from "../../bindings/MacroStepInfo";
import { decimal, useT, type MessageKey } from "../../lib/i18n";
import { choicesOf, speedOf, type Speed } from "../../lib/macroSpeed";
import { Segmented } from "../controls";

const LABEL: Record<Speed, MessageKey> = { fast: "mc.speed.fast", recorded: "mc.speed.recorded", own: "mc.speed.own" };

export function SpeedChoice({ steps, minDelay, onChange }: { steps: MacroStepInfo[]; minDelay: number; onChange: (steps: MacroStepInfo[]) => void }) {
  const t = useT();
  /** Waits set by hand, while another speed is tried. */
  const [own, setOwn] = useState<MacroStepInfo[] | null>(null);
  const now = speedOf(steps);
  const choices = choicesOf(steps, own, minDelay);
  if (choices.length === 0) return null;
  return (
    <div className="flex flex-col gap-2" data-macro-speed={now}>
      <h3 className="text-[14px] font-semibold">{t("mc.speed")}</h3>
      <div>
        <Segmented
          label={t("mc.speed")}
          value={now}
          onChange={(speed) => {
            const next = choices.find((c) => c.speed === speed);
            if (!next || speed === now) return;
            if (now === "own") setOwn(steps);
            onChange(next.steps);
          }}
          options={choices.map((c) => ({ value: c.speed, label: t(LABEL[c.speed], { s: decimal(c.seconds, 1) }) }))}
        />
      </div>
      <p className="max-w-[72ch] text-[13px] text-ink-2">{t("mc.speed.note")}</p>
    </div>
  );
}
