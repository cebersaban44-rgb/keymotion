// Macros: the macros of this keyboard, and for each the keys that run it. A
// new one goes in three steps that stay in view: record it, choose its key,
// save. Key mapping has the same recorder and the same save for somebody who
// starts from a key. Steps, waits and mouse clicks are changed only here.

import { ArrowLeft, Check, Info, Keyboard, Lock, Pencil, Plus, TextCursorInput, Trash2, Usb } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { MacroInfo } from "../bindings/MacroInfo";
import { ConnectionNote } from "../components/ConnectionNote";
import { InfoBar } from "../components/controls";
import { KeyboardNotices } from "../components/KeyboardNotices";
import { KeysBar } from "../components/KeysBar";
import { MacrosNote } from "../components/LackNote";
import { KeyStep } from "../components/macros/KeyStep";
import { playing, PlayMode } from "../components/macros/PlayMode";
import { lengthText, Recorder } from "../components/macros/Recorder";
import { SpeedChoice } from "../components/macros/SpeedChoice";
import { StepsEditor } from "../components/macros/StepsEditor";
import { aaStatusOf } from "../lib/aa";
import { listOf, percent, useAgo, useT, type MessageKey } from "../lib/i18n";
import { useKeymap } from "../lib/keymap";
import { NO_KEYS, useCatalog, useKeyName } from "../lib/keyNames";
import { keysOf, macrosShut, playOn, type KeyAt } from "../lib/keysAndMacros";
import { useLeave } from "../lib/leave";
import { useMacroFlow } from "../lib/macroFlow";
import { budgetOf, budgetUsed, dirtySlots, oneWay, roomForOne, useMacros } from "../lib/macros";
import { useRecorder } from "../lib/recorder";
import { useApp } from "../lib/store";

export function Macros({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const usb = kb.connection === "usb" && kb.hasCommandChannel && kb.features.includes("macros");
  const macros = useMacros();
  const { draft, limits, recordId, saved, fixed } = macros;
  const loaded = saved !== null && recordId === kb.recordId;
  // The keyboard family counts macro memory its own way; macros made in
  // another program take their part.
  const rule = kb.limits.macroBudget;
  const budget = budgetOf(rule, limits.budget, kb.device?.macroBytes);
  const closed = aaStatusOf(kb)?.macrosClosed ?? false;
  const shut = macrosShut(kb, t);
  const { view: wanted, open } = useMacroFlow();
  const recording = useRecorder((s) => s.take !== null);
  const openRecorder = useRecorder((s) => s.open);
  // The macro that is open can go: deleted, or the list was read again. So
  // can a recording: the window was about to close.
  const gone = "slot" in wanted ? !draft[wanted.slot] : wanted.at === "record" && !recording;
  const view = gone ? ({ at: "list" } as const) : wanted;
  const catalog = useCatalog();
  const nameOf = useKeyName(catalog, kb.geometry?.keys ?? NO_KEYS);
  const capOf = ({ layer, led }: KeyAt) => `${layer === "fn" ? "Fn + " : ""}${nameOf(led)}`;
  // Back from one macro: the list's title is read out. Not when the page opens.
  const [opened, setOpened] = useState(false);
  if (view.at !== "list" && !opened) setOpened(true);
  // Left for another page: the list is what opens next time.
  useLeave(() => open({ at: "list" }));

  return (
    <div className="@container flex flex-col gap-5">
      <header className="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
        <div className="min-w-0">
          <h1 className="page-title">{t("nav.macros")}</h1>
          <p className="page-desc">{t("mc.eyebrow")}</p>
        </div>
        {/* "each": every macro has its own room. */}
        {rule !== "each" && <Memory used={budgetUsed(draft, rule, fixed)} budget={budget} />}
      </header>

      {!usb && (
        <ConnectionNote kb={kb} feature="macros" fallback={<InfoBar tone="warn" icon={<Usb size={20} strokeWidth={1.6} />} title={t("mc.needsUsb")} data="usb" />} />
      )}
      <KeyboardNotices kb={kb} />
      {closed && <MacrosNote />}

      {view.at === "list" ? (
        <List
          kb={kb}
          capOf={capOf}
          shut={shut}
          room={loaded && roomForOne(macros, rule, budget)}
          focus={opened}
          onNew={() => {
            openRecorder({ kind: "new" });
            open({ at: "record" });
          }}
        />
      ) : (
        <section className="card flex flex-col gap-5 p-5" data-macro-view={view.at}>
          {view.at === "record" && (
            <>
              <StepLine at={0} />
              <Recorder
                kb={kb}
                title={t("rec.new")}
                use={t("rec.toKey")}
                onUsed={(slot) => open({ at: "key", slot, more: false })}
                onCancel={() => open({ at: "list" })}
              />
            </>
          )}
          {view.at === "key" && (
            <>
              {!view.more && <KeyStepLine kb={kb} slot={view.slot} />}
              <KeyStep
                key={view.slot}
                kb={kb}
                slot={view.slot}
                leave={(picked) => t(view.more ? "mc.key.toMacro" : picked ? "mc.key.toList" : "mc.key.none")}
                onLeave={() => open(view.more ? { at: "edit", slot: view.slot } : { at: "list" })}
              />
            </>
          )}
          {view.at === "edit" && <Edit key={view.slot} kb={kb} slot={view.slot} macro={draft[view.slot]!} capOf={capOf} />}
        </section>
      )}

      <KeysBar
        kb={kb}
        page="macros"
        nameOf={capOf}
        onSaved={() => {
          // The new macro is done; one that was being changed stays open.
          if (view.at === "key") open(view.more ? { at: "edit", slot: view.slot } : { at: "list" });
        }}
      />
    </div>
  );
}

const STEPS: readonly MessageKey[] = ["mc.step.record", "mc.step.key", "mc.step.save"];

/** "1 Record it · 2 Choose its key · 3 Save": where a new macro is. */
function StepLine({ at }: { at: number }) {
  const t = useT();
  return (
    <ol className="flex flex-wrap items-center gap-x-4 gap-y-2 text-[13px]" data-macro-step={at + 1}>
      {STEPS.map((k, i) => (
        <li key={k} aria-current={i === at ? "step" : undefined} className={`flex items-center gap-1.5 ${i === at ? "font-semibold text-ink" : "text-ink-2"}`}>
          <span
            className={`num flex h-5 w-5 items-center justify-center rounded-full text-[12px] ${
              i < at ? "bg-ok text-bg" : i === at ? "bg-signal text-signal-ink" : "bg-surface-2"
            }`}
          >
            {i < at ? <Check size={11} aria-hidden /> : i + 1}
          </span>
          {t(k)}
        </li>
      ))}
    </ol>
  );
}

/** Once a key runs it, what is left is to save. */
function KeyStepLine({ kb, slot }: { kb: KeyboardInfo; slot: number }) {
  const on = useKeymap((s) => keysOf(kb, s.draft, slot).length > 0);
  return <StepLine at={on ? 2 : 1} />;
}

function Memory({ used, budget }: { used: number; budget: number }) {
  const t = useT();
  const pct = Math.min(100, Math.round((used / budget) * 100));
  const over = used > budget;
  return (
    <div className="flex w-[220px] flex-col gap-1.5">
      <div className="flex items-baseline justify-between text-[12px]">
        <span className="text-ink-2">{t("mc.memory")}</span>
        <span className={`num ${over ? "text-danger" : "text-ink-3"}`}>{percent(pct)}</span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-surface-2">
        <div className={`h-full rounded-full ${over ? "bg-danger" : "bg-signal"}`} style={{ width: `${Math.max(pct, used > 0 ? 2 : 0)}%` }} />
      </div>
    </div>
  );
}

function List({
  kb,
  capOf,
  shut,
  room,
  focus,
  onNew,
}: {
  kb: KeyboardInfo;
  capOf: (at: KeyAt) => string;
  shut: string | null;
  room: boolean;
  /** The title takes the focus: a part of the page was open before. */
  focus: boolean;
  onNew: () => void;
}) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const setPage = useApp((s) => s.setPage);
  const open = useMacroFlow((s) => s.open);
  const macros = useMacros();
  const keys = useKeymap();
  const dirty = dirtySlots(macros);
  const min = macros.limits.minDelayMs;
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (focus) head.current?.focus({ preventScroll: true });
    // Only as it opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // In the order of their places, those of another program among them.
  const rows = [
    ...macros.draft.flatMap((m, slot) => (m ? [{ slot, m: m as MacroInfo | null, steps: m.steps.length }] : [])),
    ...macros.fixed.map((f) => ({ slot: f.slot, m: null, steps: f.steps })),
  ].sort((a, b) => a.slot - b.slot);
  return (
    <>
      {kb.limits.keyActions.highFKeys && (
        <InfoBar
          icon={<TextCursorInput size={20} strokeWidth={1.6} />}
          data="macros-text"
          actions={
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                useMacroFlow.setState({ text: true });
                setPage("keymap");
              }}
              data-macro-text
            >
              {t("mc.text.go")}
            </button>
          }
        >
          {t("mc.text")}
        </InfoBar>
      )}
      <section className="card flex flex-col gap-3 p-5" aria-labelledby="mc-list" data-macro-list={rows.length}>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 ref={head} id="mc-list" tabIndex={-1} className="km-title outline-none">
            {t("mc.list")}
          </h2>
          <button type="button" disabled={!room || !!shut} title={shut ?? undefined} onClick={onNew} className="btn-primary" data-macro-new>
            <Plus size={15} strokeWidth={1.6} aria-hidden />
            {t("mc.new")}
          </button>
        </div>
        {shut && <p className="text-[13px] text-warn">{shut}</p>}
        {!room && !shut && macros.saved !== null && <p className="text-[13px] text-ink-2">{t("mc.full")}</p>}
        {rows.length === 0 && <p className="text-[14px] text-ink-2">{t("mc.none")}</p>}
        {rows.length > 0 && (
          <ul className="-mx-2 flex flex-col gap-px">
            {rows.map(({ m, slot, steps }) => {
              if (!m)
                return (
                  <li key={slot} className="km-row is-macro" title={t("mc.fixed.note")} data-macro-fixed={slot}>
                    <MacroNumber slot={slot} />
                    <span className="min-w-0">
                      <span className="km-row-name text-ink-2">{t("mc.fixed.name")}</span>
                      <span className="text-[13px] text-ink-2">{t("mc.steps", { count: steps })}</span>
                    </span>
                    <Lock size={15} className="mr-2 text-ink-3" aria-label={t("mc.fixed.note")} />
                  </li>
                );
              const on = keysOf(kb, keys.draft, slot);
              // Its key went to the keyboard, and it didn't: the save stopped
              // half way.
              const waits = !macros.saved?.[slot] && !!keys.saved && keysOf(kb, keys.saved, slot).length > 0;
              const name = m.name || t("mc.unnamed");
              return (
                <li key={slot} className="km-row is-macro" data-macro={slot}>
                  <MacroNumber slot={slot} />
                  <span className="min-w-0">
                    <span className="km-row-name text-[14px]">{name}</span>
                    <span className="block text-[13px] text-ink-2">
                      {lengthText(m.steps, min, t)}
                      {" · "}
                      {on.length > 0 ? t("mc.runs", { keys: listOf(on.map(capOf), locale) }) : t("mc.notBound")}
                      {dirty.includes(slot) && ` · ${t("km.legend.pending")}`}
                    </span>
                    {waits && <span className="block text-[13px] text-warn">{t("mc.waits")}</span>}
                  </span>
                  <span className="flex flex-wrap items-center justify-end gap-2">
                    {on.length === 0 && (
                      <button
                        type="button"
                        className="btn-secondary btn-sm"
                        disabled={!!shut || m.steps.length === 0}
                        aria-label={`${t("mc.step.key")}: ${name}`}
                        onClick={() => open({ at: "key", slot, more: false })}
                        data-macro-key
                      >
                        <Keyboard size={14} strokeWidth={1.6} aria-hidden />
                        {t("mc.step.key")}
                      </button>
                    )}
                    <button type="button" className="btn-secondary btn-sm" aria-label={`${t("mc.edit")}: ${name}`} onClick={() => open({ at: "edit", slot })} data-macro-open>
                      <Pencil size={14} strokeWidth={1.6} aria-hidden />
                      {t("mc.edit")}
                    </button>
                  </span>
                </li>
              );
            })}
          </ul>
        )}
        <RecordNote />
      </section>
    </>
  );
}

const MacroNumber = ({ slot }: { slot: number }) => (
  <span className="num flex h-8 w-10 shrink-0 items-center justify-center rounded-lg bg-surface-2 text-[12px] font-semibold text-ink-2">M{slot + 1}</span>
);

/** One macro: its name, the keys that run it, its steps, recording it again
 *  and deleting it. */
function Edit({ kb, slot, macro, capOf }: { kb: KeyboardInfo; slot: number; macro: MacroInfo; capOf: (at: KeyAt) => string }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const { rename, remove, setSteps, limits } = useMacros();
  const { draft: keys, pinned, assign } = useKeymap();
  const open = useMacroFlow((s) => s.open);
  const take = useRecorder((s) => s.take);
  const openRecorder = useRecorder((s) => s.open);
  const [asking, setAsking] = useState(false);
  const [steps, openSteps] = useState(false);
  const head = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  // Again after a recording for it.
  const recording = take !== null;
  useEffect(() => {
    if (!recording) head.current?.focus({ preventScroll: true });
  }, [recording]);
  useEffect(() => {
    if (asking) cancel.current?.focus();
  }, [asking]);
  const shut = macrosShut(kb, t);
  const on = keysOf(kb, keys, slot);
  // Its factory function is the keyboard's own and never comes back: with the
  // macro gone, the key would be left on an empty place.
  const stuck = on.filter((k) => pinned[k.layer].includes(k.led));
  const names = (list: KeyAt[]) => listOf(list.map(capOf), locale);

  if (take)
    return (
      <Recorder
        kb={kb}
        title={t(take.for.kind === "more" ? "rec.more" : "rec.replace", { name: macro.name || t("mc.unnamed") })}
        ownKeys={on.length > 0 ? names(on) : undefined}
        use={t("rec.use")}
        onUsed={() => {}}
        onCancel={() => {}}
      />
    );

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-center gap-3">
        <button type="button" className="btn-secondary" onClick={() => open({ at: "list" })} data-macro-back>
          <ArrowLeft size={15} strokeWidth={1.6} aria-hidden />
          {t("nav.macros")}
        </button>
        <MacroNumber slot={slot} />
        <input
          ref={head}
          value={macro.name}
          maxLength={limits.maxName}
          onChange={(e) => rename(slot, e.target.value)}
          aria-label={t("mc.name")}
          placeholder={t("mc.unnamed")}
          className="h-10 min-w-[180px] flex-1 rounded-lg border border-line-strong bg-bg-raise px-3 text-[15px] font-medium outline-none focus:border-signal"
          data-macro-name
        />
      </div>

      <Part title={t("mc.keysTitle")}>
        {on.length === 0 && <p className="text-[13px] text-ink-2">{t("mc.notBound")}</p>}
        {on.length > 0 && (
          <ul className="flex flex-col gap-2">
            {on.map((k) => (
              <li key={`${k.layer}:${k.led}`} className="flex flex-wrap items-center gap-3" data-macro-runs={`${k.layer}:${k.led}`}>
                <span className="km-keychip num min-w-[64px]">{capOf(k)}</span>
                <PlayMode
                  value={{ mode: k.action.mode, count: k.action.mode === "times" ? k.action.count : 2 }}
                  onChange={(play) => playOn(k, playing(slot, play), kb)}
                  support={kb.limits.keyActions}
                  label={`${capOf(k)}: ${t("km.play")}`}
                  disabled={!!shut}
                />
                <button
                  type="button"
                  className="btn-secondary btn-sm ml-auto"
                  disabled={stuck.includes(k)}
                  aria-label={`${t("km.mine.remove")}: ${capOf(k)}`}
                  onClick={() => assign(k.led, { kind: "default" }, k.layer)}
                  data-macro-unbind
                >
                  {t("km.mine.remove")}
                </button>
              </li>
            ))}
          </ul>
        )}
        {oneWay(kb.limits.macroBudget) && on.length > 1 && <p className="text-[13px] text-ink-2">{t("km.play.oneWay")}</p>}
        {stuck.length > 0 && <p className="text-[13px] text-ink-2">{t("mc.stuck", { keys: names(stuck) })}</p>}
        <div>
          <button type="button" className="btn-secondary" disabled={!!shut || macro.steps.length === 0} onClick={() => open({ at: "key", slot, more: true })} data-macro-key>
            <Plus size={15} strokeWidth={1.6} aria-hidden />
            {t(on.length > 0 ? "mc.key.more" : "mc.step.key")}
          </button>
        </div>
      </Part>

      <div className="flex flex-col gap-4 border-t border-line pt-4">
        {macro.steps.length === 0 && <p className="text-[13px] text-warn">{t("mc.empty", { name: macro.name || t("mc.unnamed") })}</p>}
        <SpeedChoice steps={macro.steps} minDelay={limits.minDelayMs} onChange={(next) => setSteps(slot, next)} />
        <StepsEditor kb={kb} slot={slot} macro={macro} open={steps} onOpen={openSteps} onMore={() => openRecorder({ kind: "more", slot })} />
      </div>

      <div className="flex flex-col gap-3 border-t border-line pt-4">
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" className="btn-secondary" disabled={!!shut} onClick={() => openRecorder({ kind: "again", slot })} data-macro-again>
            {t("mc.again")}
          </button>
          <button type="button" className="btn-secondary" disabled={asking || stuck.length > 0} onClick={() => setAsking(true)} data-macro-delete>
            <Trash2 size={15} strokeWidth={1.6} aria-hidden />
            {t("mc.delete")}
          </button>
        </div>
        {asking && (
          <InfoBar
            tone="warn"
            title={t("mc.delete.ask", { name: macro.name || t("mc.unnamed") })}
            data="macro-delete"
            actions={
              <>
                <button ref={cancel} type="button" className="btn-secondary" onClick={() => setAsking(false)}>
                  {t("unsaved.cancel")}
                </button>
                <button
                  type="button"
                  className="btn-primary"
                  onClick={() => {
                    for (const k of on) assign(k.led, { kind: "default" }, k.layer);
                    remove(slot);
                    open({ at: "list" });
                  }}
                  data-macro-delete-yes
                >
                  {t("mc.delete")}
                </button>
              </>
            }
          >
            {on.length > 0 ? t("mc.deleteBound", { keys: names(on) }) : t("mc.deleteHint")}
          </InfoBar>
        )}
      </div>
    </div>
  );
}

const Part = ({ title, children }: { title: string; children: ReactNode }) => (
  <div className="flex flex-col gap-3">
    <h3 className="text-[14px] font-semibold">{title}</h3>
    {children}
  </div>
);

/** Where the list comes from: what was last saved ("04 xx", which can't
 *  report its macros), or the keyboard itself ("AA"), and when. */
function RecordNote() {
  const t = useT();
  const ago = useAgo();
  const writtenMs = useMacros((s) => s.writtenMs);
  const readMs = useMacros((s) => s.readMs);
  return (
    <p className="flex gap-2 border-t border-line pt-3 text-[12px] text-ink-2" data-macros-source={readMs ? "keyboard" : "record"}>
      <Info size={13} className="mt-0.5 shrink-0 text-ink-3" aria-hidden />
      {readMs ? (
        <span>
          {t("mc.readNote.aa")} <span className="text-ink-3">{t("mc.record.read", { ago: ago(readMs) })}</span>
        </span>
      ) : (
        <span>
          {t("mc.readNote")} <span className="text-ink-3">{writtenMs ? t("mc.record.at", { ago: ago(writtenMs) }) : t("mc.record.never")}</span>
        </span>
      )}
    </p>
  );
}
