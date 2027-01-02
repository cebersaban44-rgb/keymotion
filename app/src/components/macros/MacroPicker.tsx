// Key mapping › Macro: the macro the selected key runs, and how. One that is
// there is chosen; a new one is recorded here, for this key. Its steps are
// changed on Macros.

import { AlertTriangle, Pencil, Plus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { KeyActionInfo } from "../../bindings/KeyActionInfo";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import { listOf, useT } from "../../lib/i18n";
import { useKeymap } from "../../lib/keymap";
import { giveMacro, keysOf, macrosShut, playOn, wayOf, type KeyAt } from "../../lib/keysAndMacros";
import { useMacroFlow } from "../../lib/macroFlow";
import { budgetOf, dirtySlots, oneWay, roomForOne, useMacros } from "../../lib/macros";
import { useRecorder } from "../../lib/recorder";
import { pressesOf } from "../../lib/recording";
import { useApp } from "../../lib/store";
import { playing, PlayMode, type Play } from "./PlayMode";
import { Recorder } from "./Recorder";

const MODE_ONCE: Play = { mode: "once", count: 2 };

export function MacroPicker({
  kb,
  off,
  at,
  capOf,
  chip,
}: {
  kb: KeyboardInfo;
  off: boolean;
  /** The selected key. */
  at: KeyAt | null;
  capOf: (at: KeyAt) => string;
  chip: (active: boolean) => string;
}) {
  const t = useT();
  const macros = useMacros();
  const keys = useKeymap((s) => s.draft);
  const setPage = useApp((s) => s.setPage);
  const locale = useApp((s) => s.locale);
  const take = useRecorder((s) => s.take);
  const openRecorder = useRecorder((s) => s.open);
  const openView = useMacroFlow((s) => s.open);
  const [play, setPlay] = useState<Play>(MODE_ONCE);
  /** The key a recording is for: it stays that one. */
  const [target, setTarget] = useState<KeyAt | null>(null);
  // Once the recording is on the key, what comes next is read out.
  const how = useRef<HTMLHeadingElement>(null);
  const [used, setUsed] = useState(0);
  useEffect(() => {
    if (used) how.current?.focus({ preventScroll: true });
  }, [used]);
  const action: KeyActionInfo | undefined = at ? keys[at.layer][at.led] : undefined;
  const current = action?.kind === "macro" ? action : null;
  const shut = macrosShut(kb, t);
  const rule = kb.limits.macroBudget;
  const room = roomForOne(macros, rule, budgetOf(rule, macros.limits.budget, kb.device?.macroBytes));

  // How the selected key runs its macro now. Choosing another macro keeps it.
  const id = at ? `${at.layer}:${at.led}` : "";
  useEffect(() => {
    setPlay(current ? { mode: current.mode, count: current.mode === "times" ? current.count : 2 } : MODE_ONCE);
    // Only when another key is selected.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);

  if (take && target) {
    return (
      <Recorder
        kb={kb}
        title={t("rec.for", { key: capOf(target) })}
        use={t("rec.use")}
        onUsed={(slot) => {
          giveMacro(target, playing(slot, play), kb);
          setTarget(null);
          setUsed((n) => n + 1);
        }}
        onCancel={() => setTarget(null)}
      />
    );
  }

  const list = macros.draft.flatMap((m, slot) => (m ? [{ m, slot }] : []));
  const dirty = dirtySlots(macros);
  const held = off || !!shut;
  const choose = (key: KeyAt, slot: number) => {
    const action = wayOf(key, playing(slot, play), kb);
    giveMacro(key, action, kb);
    setPlay({ mode: action.mode, count: action.mode === "times" ? action.count : play.count });
  };
  const change = (next: Play) => {
    setPlay(next);
    if (at && current && !held) playOn(at, playing(current.slot, next), kb);
  };
  return (
    <div className="flex flex-col gap-4">
      {shut && <p className="text-[13px] text-warn">{shut}</p>}
      {list.length === 0 && <p className="text-[14px] text-ink-2">{t("km.macro.none")}</p>}
      {list.length > 0 && (
        <div className="grid grid-cols-1 gap-2 @2xl:grid-cols-2" role="group" aria-label={t("km.cat.macro")}>
          {list.map(({ m, slot }) => {
            const here = current?.slot === slot;
            const on = keysOf(kb, keys, slot);
            return (
              <button
                key={slot}
                type="button"
                disabled={held || m.steps.length === 0}
                aria-pressed={here}
                onClick={() => at && choose(at, slot)}
                className={`${chip(here)} h-auto min-h-[52px] justify-start py-1.5 text-left`}
                data-macro-pick={slot}
              >
                <span className="num rounded-md bg-bg-raise px-1.5 text-[12px] text-ink-2">M{slot + 1}</span>
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[14px] text-ink">{m.name || t("mc.unnamed")}</span>
                  <span className="block truncate text-[12px] text-ink-2">
                    {t("mc.keys", { count: pressesOf(m.steps).length })}
                    {on.length > 0 && ` · ${t("mc.runs", { keys: listOf(on.map(capOf), locale) })}`}
                  </span>
                </span>
                {dirty.includes(slot) && <span className="text-[12px] text-signal">{t("km.macro.unsaved")}</span>}
              </button>
            );
          })}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          className={list.length === 0 ? "btn-primary" : "btn-secondary"}
          disabled={held || !at || !room}
          onClick={() => {
            setTarget(at);
            openRecorder({ kind: "new" });
          }}
          data-macro-new
        >
          <Plus size={15} strokeWidth={1.6} aria-hidden />
          {t("mc.new")}
        </button>
        {current && macros.draft[current.slot] && (
          <button
            type="button"
            className="btn-secondary"
            onClick={() => {
              openView({ at: "edit", slot: current.slot });
              setPage("macros");
            }}
            data-macro-edit
          >
            <Pencil size={15} strokeWidth={1.6} aria-hidden />
            {t("km.macro.edit", { name: macros.draft[current.slot]!.name || t("mc.unnamed") })}
          </button>
        )}
      </div>
      {!room && !shut && <p className="text-[13px] text-ink-2">{t("mc.full")}</p>}
      {current && (
        <div className="flex flex-col gap-2 border-t border-line pt-4">
          <h3 ref={how} tabIndex={-1} className="text-[14px] font-semibold !outline-none">
            {t("km.play")}
          </h3>
          <PlayMode value={play} onChange={change} support={kb.limits.keyActions} label={t("km.play")} disabled={held} />
          {oneWay(rule) && keysOf(kb, keys, current.slot).length > 1 && <p className="text-[13px] text-ink-2">{t("km.play.oneWay")}</p>}
          {kb.limits.keyActions.holdMacroBroken && current.mode === "hold" && (
            <p className="flex gap-2 rounded-lg border border-warn/30 bg-warn/10 p-3 text-[13px]" data-keymap-hold-note>
              <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" aria-hidden />
              {t("km.play.holdBroken")}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
