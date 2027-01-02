// How a key runs its macro: once, so many times, until it is pressed again,
// or while it is held, as far as the keyboard can.

import type { KeyActionSupport } from "../../bindings/KeyActionSupport";
import type { MacroPlayMode } from "../../bindings/MacroPlayMode";
import { useT, type MessageKey } from "../../lib/i18n";
import { Segmented } from "../controls";

export interface Play {
  mode: MacroPlayMode;
  count: number;
}

const MODES: { value: MacroPlayMode; label: MessageKey }[] = [
  { value: "once", label: "km.play.once" },
  { value: "times", label: "km.play.times" },
  { value: "toggle", label: "km.play.toggle" },
  { value: "hold", label: "km.play.hold" },
];

const times = (n: number) => Math.min(255, Math.max(1, Math.round(n) || 1));

/** As a key's action has it: the number only counts for "so many times". */
export const playing = (slot: number, { mode, count }: Play) => ({
  kind: "macro" as const,
  slot,
  mode,
  count: mode === "times" ? times(count) : 1,
});

export function PlayMode({
  value,
  onChange,
  support,
  label,
  disabled,
}: {
  value: Play;
  onChange: (play: Play) => void;
  support: KeyActionSupport;
  /** Accessible name, such as "F9: how should it run?". */
  label: string;
  disabled?: boolean;
}) {
  const t = useT();
  return (
    <div className="flex flex-wrap items-center gap-3">
      <Segmented
        label={label}
        value={value.mode}
        // Twice, unless it was said otherwise: once is "Once".
        onChange={(mode) => onChange({ mode, count: mode === "times" ? Math.max(2, value.count) : value.count })}
        disabled={disabled}
        options={MODES.filter((m) => (m.value !== "hold" || support.holdMacro) && (m.value !== "toggle" || support.toggleMacro)).map((m) => ({
          value: m.value,
          label: t(m.label),
        }))}
      />
      {value.mode === "times" && (
        <label className="flex items-center gap-1.5 text-[13px] text-ink-2">
          <input
            type="number"
            min={1}
            max={255}
            value={value.count}
            disabled={disabled}
            onChange={(e) => onChange({ mode: "times", count: times(Number(e.target.value)) })}
            className="num h-8 w-16 rounded-lg border border-line bg-surface px-2 text-right outline-none focus:border-signal"
          />
          {t("km.play.count", { count: value.count })}
        </label>
      )}
    </div>
  );
}
