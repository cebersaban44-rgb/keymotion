// The menu's summary under the keyboard's name: who lights the keys now, and
// the one thing about it that helps most. Always two lines, so a light of a
// few seconds doesn't make the menu jump. Opens the panel.

import { ChevronRight } from "lucide-react";
import type { SyntheticEvent } from "react";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import { useT, type Translate } from "../../lib/i18n";
import { useMirror } from "../../lib/mirror";
import { useNowPanel } from "../../lib/nowPanel";
import { useActiveKeyboard, useApp } from "../../lib/store";
import { KeyboardView } from "../KeyboardView";
import { LIGHTS } from "./lights";
import { Cap } from "./parts";
import { useNow, type Now } from "./useNow";

/** The menu's second line. */
function lineOf(now: Now, t: Translate, locale: string): { text: string; plain: boolean; fresh: boolean } {
  const last = now.past[0];
  // Its own news comes first: what the agent wants, which reminder, why no
  // light shows.
  const news = !!now.away || !!now.stop || now.over.length > 0 || now.main === "agent" || now.main === "nudges" || now.main === "reminders";
  if (news || !last) return { text: news ? now.said.sub.charAt(0).toLocaleUpperCase(locale) + now.said.sub.slice(1) : now.said.sub, plain: !news, fresh: false };
  return { text: t(last.missed ? "now.missedShort" : "now.justNow", { name: last.short, time: last.time }), plain: false, fresh: true };
}

export function NowChip({ collapsed, showTip, hideTip }: { collapsed: boolean; showTip: (text: string) => (e: SyntheticEvent<HTMLElement>) => void; hideTip: () => void }) {
  const t = useT();
  const now = useNow();
  const kb = useActiveKeyboard();
  const locale = useApp((s) => s.locale);
  const open = useNowPanel((s) => s.open);
  const show = useNowPanel((s) => s.show);
  const close = useNowPanel((s) => s.close);
  const mini = useNowPanel((s) => s.mini);
  // A keyboard sold without key lights has nothing to say here.
  if (!now || now.away === "lacks") return null;
  const title = t("now.title");
  const line = lineOf(now, t, locale);
  const full = `${title}: ${now.said.name}, ${line.text}`;
  const mark = (line.fresh ? now.past[0]?.light : now.over[0]) ?? null;
  return (
    <div className={`now-chip ${collapsed ? "is-narrow" : ""}`} data-open={open || undefined}>
      {mini && !collapsed && !now.away && kb && <Mini kb={kb} />}
      <button
        type="button"
        onClick={() => (open ? close() : show())}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={full}
        title={collapsed ? undefined : full}
        onMouseEnter={showTip(full)}
        onFocus={showTip(full)}
        onMouseLeave={hideTip}
        onBlur={hideTip}
        data-now-open
        data-now-chip={now.main ?? now.stop ?? now.away ?? "own"}
      >
        <span className="relative flex">
          <Cap icon={now.said.icon} look={now.said.look === "dark" ? "wait" : now.said.look} color={now.said.color} size={collapsed ? "md" : "chip"} />
          {collapsed && mark && <i className="now-second" style={{ background: LIGHTS[mark].color }} />}
        </span>
        {!collapsed && (
          <>
            <span className="flex min-w-0 flex-1 flex-col text-left">
              <span className="truncate text-[14px] leading-5 font-semibold">{now.said.name}</span>
              <span className={`num truncate text-[12px] leading-4 ${line.fresh ? "text-ink" : "text-ink-2"}`} data-now-line>
                {line.plain && `${t("now.short")} · `}
                {line.text}
              </span>
            </span>
            <ChevronRight size={16} className="shrink-0 text-ink-2" aria-hidden />
          </>
        )}
      </button>
    </div>
  );
}

/** The keyboard as it is lit now, small. */
function Mini({ kb }: { kb: KeyboardInfo }) {
  const colors = useMirror(kb.hasCommandChannel && !kb.stalled && !!kb.geometry, kb.facts.redReadBackIsOpen, true);
  if (!kb.geometry) return null;
  return (
    <div className="now-mini" aria-hidden data-now-mini>
      <KeyboardView geometry={kb.geometry} connection={kb.connection} colors={colors ?? {}} compact />
    </div>
  );
}
