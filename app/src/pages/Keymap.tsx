import { AlertTriangle, Ban, Info, Lock, Mouse, RotateCcw, Trash2, Usb } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeyActionSupport } from "../bindings/KeyActionSupport";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyGeo } from "../bindings/KeyGeo";
import type { KeymapCatalog } from "../bindings/KeymapCatalog";
import type { KeyUsageGroup } from "../bindings/KeyUsageGroup";
import type { KeymapLayer } from "../bindings/KeymapLayer";
import { FnLayerNote, MagneticNote } from "../components/LackNote";
import { ConnectionNote } from "../components/ConnectionNote";
import { KeysBar } from "../components/KeysBar";
import { InfoBar, Segmented, Tabs } from "../components/controls";
import { KeyboardNotices } from "../components/KeyboardNotices";
import { ActionList, actionRows, waits, type ActionRow } from "../components/keyactions/ActionList";
import { ActionsPanel, Tiles, type ActionKind } from "../components/keyactions/ActionsPanel";
import { AssignmentsCard } from "../components/keyactions/AssignmentsCard";
import { KeysPlate } from "../components/keyactions/KeysPlate";
import { MacroPicker } from "../components/macros/MacroPicker";
import { NeedsCard } from "../components/keyactions/NeedsCard";
import { PressStage, type AskedKey } from "../components/keyactions/PressStage";
import { ProposalStrip } from "../components/keyactions/ProposalStrip";
import { aaStatusOf } from "../lib/aa";
import { useBeforeSave } from "../lib/beforeSave";
import { listenAgain, setActionOn } from "../lib/ipc";
import { useAgo, useT, type MessageKey } from "../lib/i18n";
import { F13, F24, farKey, reachNote, type ReachNote } from "../lib/keyReach";
import { actionSays, useActions, viewOf, type KeyActionView, type NewAction } from "../lib/keyActions";
import type { Assignment, AssignmentKind } from "../lib/assignments";
import { changedActions, FN_USAGE, LAYERS, normalize, sameAction, usageAction, useKeymap, type LayerMap } from "../lib/keymap";
import { actionText, comboText, MEDIA_ICONS, MOD_TOGGLES, usageShort } from "../lib/keymapLabels";
import { isEveryday, NO_KEYS, typesSomething, useCatalog, useKeyName, useMacroNames } from "../lib/keyNames";
import { takeBack, type KeyAt } from "../lib/keysAndMacros";
import { useMacroFlow } from "../lib/macroFlow";
import { useRecorder } from "../lib/recorder";
import { readyShortcut, useReadyShortcuts, type ReadyShortcut } from "../lib/windowsShortcuts";
import { useLayoutLabel } from "../lib/layout";

type Category = "keys" | "media" | "mouse" | "macro" | "actions" | "special";

/** The tabs of the picker on a keyboard that takes `support`, and `macros`. */
function offered(support: KeyActionSupport, macros: boolean): Category[] {
  const list: Category[] = ["keys"];
  if (support.media?.length !== 0) list.push("media");
  if (support.mouse) list.push("mouse");
  if (macros) list.push("macro");
  if (support.highFKeys || support.shortcuts) list.push("actions");
  // Without "off" there is only the way back in it, and the card of the
  // chosen key has that too.
  if (support.disabled || support.mouse) list.push("special");
  return list;
}

/** The tab a key's assignment was chosen on. */
const TAB_OF: Record<AssignmentKind, Category> = {
  key: "keys",
  shortcut: "keys",
  media: "media",
  mouse: "mouse",
  macro: "macro",
  action: "actions",
  off: "special",
};

const GROUPS: KeyUsageGroup[] = ["letter", "digit", "function", "editing", "navigation", "symbol", "keypad", "modifier"];

/** What was chosen before a key was: a quick action or a ready shortcut. */
type Waiting = { action: NewAction } | { key: KeyActionInfo };

export function Keymap({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const usb = kb.connection === "usb" && kb.hasCommandChannel && kb.features.includes("keymap");
  const catalog = useCatalog();
  const ready = useReadyShortcuts();
  const { layer, setLayer, saved, selected, select, recordId } = useKeymap();
  const loaded = saved !== null && recordId === kb.recordId;
  const keys = kb.geometry?.keys ?? NO_KEYS;
  const nameOf = useKeyName(catalog, keys);
  const selectedKey = keys.find((k) => k.led === selected) ?? null;
  // A macro is being recorded for a key: it stays that key.
  const recording = useRecorder((s) => s.take !== null);
  const capOf = ({ layer: on, led }: KeyAt) => `${on === "fn" ? "Fn + " : ""}${nameOf(led)}`;
  /** The functions below the drawing, as far as they should be in view. */
  const picker = useRef<HTMLSpanElement>(null);
  const showPicker = () => window.requestAnimationFrame(() => picker.current?.scrollIntoView({ block: "nearest" }));
  // The keyboard doesn't say which of its Fn shortcuts are built in: that
  // layer stays as it is.
  const { keyActions } = kb.limits;
  const fnClosed = !keyActions.fnLayer || (aaStatusOf(kb)?.fnLayerClosed ?? false);
  const closed = layer === "fn" && fnClosed;
  // Edits made on it before that was known (an earlier version, a backup
  // file) could never be saved.
  const fnDraft = useKeymap((s) => s.draft.fn);
  const dropLayer = useKeymap((s) => s.dropLayer);
  useEffect(() => {
    if (loaded && fnClosed) dropLayer("fn");
  }, [loaded, fnClosed, fnDraft, dropLayer]);

  // ------------------------------------------------------- quick actions
  const draft = useKeymap((s) => s.draft);
  const chosen = useKeymap((s) => s.chosen);
  const { assign, assignAction } = useKeymap.getState();
  const actions = useActions((s) => s.state);
  const rows = useMemo(
    () =>
      actionRows(keys, { recordId, draft, saved, chosen }, actions, ready).map((r) => ({
        ...r,
        cap: `${r.layer === "fn" ? "Fn + " : ""}${nameOf(r.led)}`,
      })),
    [keys, recordId, draft, saved, chosen, actions, ready, nameOf],
  );
  // Someone who has quick actions finds them open.
  const [category, setCategory] = useState<Category | null>(null);
  const macros = kb.features.includes("macros");
  const tabs = offered(keyActions, macros);
  // The one chosen last may not be there: another keyboard is connected, or
  // the key holds something this one doesn't take.
  const wanted: Category = category ?? (rows.some((r) => r.view) ? "actions" : "keys");
  const shown: Category = tabs.includes(wanted) ? wanted : "keys";
  const [kind, setKind] = useState<ActionKind | null>(null);
  const [waiting, setWaiting] = useState<Waiting | null>(null);
  const [stage, setStage] = useState<{ queue: AskedKey[]; at: number } | null>(null);
  const [fresh, setFresh] = useState<string | null>(null);
  const [hot, setHot] = useState<ActionRow | null>(null);
  const wantsText = useMacroFlow((s) => s.text);
  useEffect(() => {
    if (!wantsText) return;
    useMacroFlow.setState({ text: false });
    setCategory("actions");
    setKind("text");
  }, [wantsText]);
  const now = selectedKey ? draft[layer][selectedKey.led] : undefined;
  const at = (led: number) => ({ keyboard: recordId, layer, led, saved: saved?.[layer][led] });
  const view = selectedKey ? viewOf(now, actions, chosen, at(selectedKey.led)) : null;
  const pickable = (led: number, on: KeymapLayer = layer) => {
    const k = keys.find((x) => x.led === led);
    return !!k && k.hid !== FN_USAGE && !useKeymap.getState().fixed[on].includes(led);
  };

  const pick = (led: number | null) => {
    setStage(null);
    setFresh(null);
    select(led);
    if (led === null) {
      // The empty plate was clicked: what waits for a key stays.
      if (!waiting) setKind(null);
      return;
    }
    if (waiting && pickable(led)) {
      if ("action" in waiting) assignAction(led, waiting.action);
      else assign(led, waiting.key);
      setWaiting(null);
      return;
    }
    const a = draft[layer][led];
    const v = viewOf(a, actions, chosen, at(led));
    // What it should do was chosen first: it stays chosen for this key.
    const first = !v && !selectedKey && pickable(led) ? kind : null;
    setWaiting(null);
    setKind(v?.job?.kind ?? first);
    if (v || first || (a && readyShortcut(ready, a))) setCategory("actions");
    else if (a?.kind === "macro") setCategory("macro");
    showPicker();
  };
  const editRow = (row: ActionRow) => {
    if (row.layer !== layer) setLayer(row.layer);
    setStage(null);
    setFresh(null);
    setHot(null);
    setWaiting(null);
    select(row.led);
    setKind(row.view?.job?.kind ?? null);
    setCategory("actions");
  };
  /** A row of "Your assignments": its key, with what it does open. */
  const openKey = (row: Assignment, what: AssignmentKind) => {
    if (row.layer !== layer) setLayer(row.layer);
    setFresh(null);
    setWaiting(null);
    select(row.led);
    const at = { keyboard: recordId, layer: row.layer, led: row.led, saved: saved?.[row.layer][row.led] };
    setKind(viewOf(draft[row.layer][row.led], actions, chosen, at)?.job?.kind ?? null);
    if (!row.gone) setCategory(readyShortcut(ready, row.action) ? "actions" : TAB_OF[what]);
  };
  const choose = (action: NewAction) => {
    setFresh(null);
    if (selectedKey) assignAction(selectedKey.led, action);
    else setWaiting({ action });
  };
  const chooseKind = (next: ActionKind) => {
    if (next === kind) return;
    setKind(next);
    // Another kind: what was chosen for the last one no longer waits.
    setWaiting(null);
    if (next === "focus") choose({ name: t("act.focus"), job: { kind: "focus" } });
  };
  const cancel = () => {
    if (selectedKey) takeBack(at(selectedKey.led));
    setWaiting(null);
    setKind(null);
    select(null);
  };
  /** Try these keys: each is on the drawing's layer while it is asked for. */
  const openStage = (queue: AskedKey[], at = 0) => {
    const next = queue[at];
    if (!next) return;
    select(null);
    setKind(null);
    setWaiting(null);
    setHot(null);
    setCategory("actions");
    setLayer(next.layer);
    setStage({ queue, at });
  };
  /** Quick actions just given to a key: each is pressed once. */
  const tryNew = () => {
    const before = useBeforeSave.getState().before?.layers;
    const after = useKeymap.getState().saved;
    const state = useActions.getState().state;
    if (state?.listening !== "on") return;
    const queue = LAYERS.flatMap((l) =>
      keys
        .filter((k) => {
          const a = after?.[l][k.led];
          const v = viewOf(a, state, {});
          return !!v?.job && v.on && !v.tried && !sameAction(a, before?.[l][k.led]);
        })
        .map((k) => ({ layer: l, led: k.led })),
    );
    if (queue.length > 0) openStage(queue);
  };
  const asked = stage?.queue[stage.at] ?? null;
  const endStage = () => {
    if (asked) setFresh(`${asked.layer}:${asked.led}`);
    setStage(null);
  };
  const waitingView: KeyActionView | null =
    waiting && "action" in waiting
      ? { slot: null, on: true, tried: false, missing: false, refused: false, newer: false, ...waiting.action, shortcut: false }
      : null;
  const macroNames = useMacroNames();
  const changes = useKeymap((s) => countChanges(s.draft, s.saved)) + changedActions({ chosen });
  const pendingRows = rows.filter((r) => r.unsaved || (r.view?.slot != null && r.view.slot in chosen));
  const only = changes === 1 && pendingRows.length === 1 ? pendingRows[0]! : null;
  const change = only
    ? `${only.cap}: ${only.gone ? t("km.default") : only.ready ? t(only.ready.name) : actionSays(only.view!, t)}`
    : null;
  const list = (
    <>
      <div className="flex items-baseline gap-2">
        <h2 className="km-title">{t("act.list.title")}</h2>
        <span className="num text-ink-2">{rows.filter((r) => !r.gone).length}</span>
      </div>
      {actions?.listening === "failed" && (
        <div className="mt-2 flex flex-wrap items-center gap-3 text-[13px] text-warn" role="status" data-actions-deaf>
          <span className="flex min-w-0 flex-1 items-start gap-2">
            <AlertTriangle size={15} className="mt-0.5 shrink-0" aria-hidden />
            {t("act.list.deaf")}
          </span>
          <button type="button" className="btn-secondary btn-sm" onClick={() => void listenAgain().catch(console.error)}>
            {t("act.miss.again")}
          </button>
        </div>
      )}
      {rows.some((r) => waits(r) && !r.view!.on) && (
        <p className="mt-2 flex items-start gap-2 text-[13px] text-ink-2" data-actions-wait>
          <Info size={15} className="mt-0.5 shrink-0 text-signal" aria-hidden />
          {t("act.list.restored")}
        </p>
      )}
      <ActionList
        rows={rows}
        fresh={fresh}
        onTry={(r) => openStage([{ layer: r.layer, led: r.led }])}
        onEdit={editRow}
        onSwitch={(slot, on) => void setActionOn(slot, on).catch(console.error)}
        onAgain={() => void listenAgain().catch(console.error)}
        onHover={setHot}
      />
    </>
  );
  const locked = !!selectedKey && !pickable(selectedKey.led);
  const busy = !!selectedKey || !!kind || !!waiting;
  const panel = (shortcuts: ReactNode) =>
    // The app's own actions need a code this keyboard can't send.
    !kb.limits.keyActions.highFKeys ? (
      shortcuts
    ) : rows.length > 0 && !busy ? (
      <div className="flex flex-col gap-2">
        {list}
        <div className="mt-2 flex flex-col gap-2.5 border-t border-line pt-4">
          <div className="eyebrow">{t("act.list.add")}</div>
          <Tiles kind={null} small disabled={!loaded} onKind={chooseKind} />
        </div>
      </div>
    ) : (
      <ActionsPanel
        key={selectedKey ? `${layer}:${selectedKey.led}` : "none"}
        cap={selectedKey ? `${layer === "fn" ? "Fn + " : ""}${nameOf(selectedKey.led)}` : null}
        view={selectedKey ? view : waitingView}
        pending={!!waiting}
        kind={kind}
        onKind={chooseKind}
        onChoose={choose}
        onUndo={() => (selectedKey ? takeBack(at(selectedKey.led)) : setWaiting(null))}
        onCancel={cancel}
        disabled={!loaded || locked}
        shortcuts={shortcuts}
      />
    );
  const useFn =
    fnClosed || !selectedKey || !pickable(selectedKey.led, "fn") || draft.fn[selectedKey.led]
      ? null
      : () => {
          const led = selectedKey.led;
          if (view?.job && view.slot === null) assignAction(led, { name: view.name, job: view.job }, "fn");
          else if (now && !view && !sameAction(now, saved?.base[led])) assign(led, now, "fn");
          takeBack({ layer: "base", led });
          setLayer("fn");
          select(led);
        };

  const what: MessageKey = keyActions.highFKeys
    ? "km.eyebrow"
    : keyActions.shortcuts
      ? "km.eyebrow.keys"
      : macros
        ? "km.eyebrow.plain.macros"
        : keyActions.media?.length === 0
          ? "km.eyebrow.only"
          : "km.eyebrow.plain";

  return (
    <div className="@container flex flex-col gap-5">
      <header>
        <h1 className="page-title">{t("nav.keymap")}</h1>
        <p className="page-desc">{t(what)}</p>
        <div inert={recording}>
          <Tabs
            className="mt-3.5"
            label={t("nav.keymap")}
            value={layer}
            onChange={(l) => {
              setStage(null);
              setLayer(l);
            }}
            options={[
              { value: "base", label: t("km.layer.base") },
              { value: "fn", label: t("km.layer.fn") },
            ]}
          />
        </div>
      </header>

      <MagneticNote kb={kb} />
      {closed && <FnLayerNote />}

      {!usb && (
        <ConnectionNote kb={kb} feature="keymap" fallback={<InfoBar tone="warn" icon={<Usb size={20} strokeWidth={1.6} />} title={t("km.needsUsb")} data="usb" />} />
      )}
      <KeyboardNotices kb={kb} />
      <ProposalStrip kb={kb} capOf={capOf} catalog={catalog} ready={ready} macroNames={macroNames} />

      <KeysPlate
        kb={kb}
        layer={layer}
        catalog={catalog}
        ready={ready}
        onSelect={pick}
        selected={selected}
        asked={asked?.led ?? hot?.led ?? null}
        off={recording}
      />

      {!closed && kb.limits.changedKeys !== undefined && <ChangedKeys most={kb.limits.changedKeys} />}

      {!closed && (
        <div className="grid grid-cols-1 items-start gap-5 @4xl:grid-cols-[minmax(0,1fr)_340px]">
          {stage && asked ? (
            <PressStage
              key={`${stage.at}:${asked.layer}:${asked.led}`}
              kb={kb}
              asked={asked}
              more={stage.at < stage.queue.length - 1}
              count={stage.queue.length > 1 ? t("act.try.count", { n: stage.at + 1, count: stage.queue.length }) : null}
              nameOf={nameOf}
              onNext={() => openStage(stage.queue, stage.at + 1)}
              onEnd={endStage}
              onEdit={() => {
                const row = rows.find((r) => r.layer === asked.layer && r.led === asked.led);
                if (row) editRow(row);
              }}
            />
          ) : (
            <div className="relative flex min-w-0 flex-col gap-5">
              {/* In a small window the drawing fills it: after a key is
                  chosen, this much of what it can do comes into view, above
                  the save bar. */}
              <span ref={picker} aria-hidden className="pointer-events-none absolute top-0 h-[190px] w-px scroll-mb-24" />
              <Picker
                kb={kb}
                capOf={capOf}
                category={shown}
                onCategory={(c) => {
                  setCategory(c);
                  setWaiting(null);
                  setKind(c === "actions" ? (view?.job?.kind ?? null) : null);
                }}
                panel={panel}
                onWaitKey={(key) => setWaiting({ key })}
                layer={layer}
                catalog={catalog}
                ready={ready}
                keyGeo={selectedKey}
                disabled={!loaded}
                support={kb.limits.keyActions}
                f13={reachNote(kb, F13)}
                tabs={tabs}
              />
              {shown === "actions" && rows.length > 0 && busy && (
                <section className="card flex flex-col gap-2 p-5">{list}</section>
              )}
            </div>
          )}
          {/* While a macro is recorded for a key, nothing else is changed. */}
          <div className={`flex flex-col gap-5 @4xl:sticky @4xl:top-4 ${recording ? "opacity-45" : ""}`} inert={recording}>
            {!stage && (
              <SelectedCard
                kb={kb}
                layer={layer}
                catalog={catalog}
                ready={ready}
                keyGeo={selectedKey}
                view={view}
                warn={shown === "actions" && layer === "base"}
                nameOf={nameOf}
                onFn={useFn}
              />
            )}
            {!stage && (
              <AssignmentsCard
                keys={keys}
                nameOf={nameOf}
                catalog={catalog}
                ready={ready}
                macroNames={macroNames}
                selected={selectedKey ? { layer, led: selectedKey.led } : null}
                onOpen={openKey}
              />
            )}
            {shown === "actions" && !(now && readyShortcut(ready, now)) ? <NeedsCard /> : <LayerCard layer={layer} />}
          </div>
        </div>
      )}

      {/* What its keys do can't be read: the page has only its own changes.
          Where all of them go together, the line above says what that means:
          there no key of another program's stays. */}
      {!closed && !kb.facts.confirmsSaves && kb.limits.changedKeys === undefined && (
        <p className="max-w-[80ch] text-[12px] text-ink-2" data-keys-unread>
          {t("km.unread")}
        </p>
      )}

      {!stage && <KeyTester />}

      {!stage && (
        <KeysBar
          kb={kb}
          page="keymap"
          nameOf={capOf}
          only={change}
          quiet={shown === "actions"}
          onDropped={() => {
            setKind(null);
            setWaiting(null);
          }}
          onSaved={tryNew}
        />
      )}
    </div>
  );
}

/** A keyboard with one list of changed keys: how many there are, why one more
 *  can't be, and what a save does to the list. */
function ChangedKeys({ most }: { most: number }) {
  const t = useT();
  const count = useKeymap((s) => Object.keys(s.draft.base).length);
  const full = useKeymap((s) => s.full);
  useEffect(() => {
    useKeymap.setState({ most });
    return () => useKeymap.setState({ most: undefined, full: false });
  }, [most]);
  return (
    <div className="flex flex-col gap-2.5" data-changed-keys={count}>
      <p className="flex items-center gap-3 text-[13px] text-ink-2" role="status">
        <span className="flex gap-[3px]" aria-hidden>
          {Array.from({ length: most }, (_, i) => (
            <span key={i} className={`h-1.5 w-3 rounded-sm ${i < count ? "bg-signal" : "bg-line-strong"}`} />
          ))}
        </span>
        {t("km.most.count", { count, most })}
      </p>
      {full && (
        <InfoBar tone="warn" title={t("km.most.full.title", { most })} data="keys-full">
          {t("km.most.full")}
        </InfoBar>
      )}
      <p className="text-[13px] text-ink-2">{t("km.most.note")}</p>
    </div>
  );
}

/** Assign the selected key, normalising "a key sends itself" to the default. */
function useAssign(layer: KeymapLayer, keyGeo: KeyGeo | null) {
  const assign = useKeymap((s) => s.assign);
  const fixed = useKeymap((s) => s.fixed[layer]);
  return (action: KeyActionInfo) => {
    if (!keyGeo || keyGeo.hid === FN_USAGE || fixed.includes(keyGeo.led)) return;
    assign(keyGeo.led, normalize(layer, keyGeo.hid, action));
  };
}

function Picker({
  kb,
  capOf,
  category,
  onCategory,
  panel,
  onWaitKey,
  layer,
  catalog,
  ready,
  keyGeo,
  disabled,
  support,
  f13,
  tabs,
}: {
  kb: KeyboardInfo;
  /** A key's name, "Fn + " before it on that layer. */
  capOf: (at: KeyAt) => string;
  category: Category;
  onCategory: (c: Category) => void;
  /** The quick actions, around the row of Windows' own shortcuts. */
  panel: (shortcuts: ReactNode) => ReactNode;
  /** A ready shortcut chosen before a key. */
  onWaitKey: (key: KeyActionInfo) => void;
  layer: KeymapLayer;
  catalog: KeymapCatalog | null;
  /** Windows' own shortcuts, on this computer's layout. */
  ready: ReadyShortcut[];
  keyGeo: KeyGeo | null;
  disabled: boolean;
  /** The actions this keyboard takes besides the common ones. */
  support: KeyActionSupport;
  /** Where F13–F24 don't reach Windows from this keyboard. */
  f13: ReachNote | null;
  /** What this keyboard has of it. */
  tabs: Category[];
}) {
  const t = useT();
  const layout = useLayoutLabel();
  const recording = useRecorder((s) => s.take !== null);
  const [mods, setMods] = useState(0);
  const current = useKeymap((s) => (keyGeo ? s.draft[layer][keyGeo.led] : undefined));
  const assignRaw = useAssign(layer, keyGeo);
  const setElsewhere = useKeymap((s) => !!keyGeo && s.fixed[layer].includes(keyGeo.led));
  const locked = keyGeo?.hid === FN_USAGE || setElsewhere;
  const off = disabled || !keyGeo || locked || !catalog;

  // A new key starts without "held with" modifiers.
  useEffect(() => setMods(0), [keyGeo?.led]);

  const assign = (a: KeyActionInfo) => {
    assignRaw(a);
    setMods(0);
  };
  const isCurrent = (a: KeyActionInfo) => !off && !!keyGeo && sameAction(normalize(layer, keyGeo.hid, a), current);

  const chip = (active: boolean) =>
    `flex h-8 min-w-9 items-center justify-center gap-1.5 rounded-lg border px-2.5 text-[13px] transition-colors disabled:cursor-not-allowed ${
      active
        ? "border-signal bg-signal/15 text-ink"
        : "border-line bg-surface-2 text-ink-2 hover:border-line-strong hover:text-ink"
    }`;

  // The quick actions can be chosen before a key.
  const dim = off && category !== "actions";
  return (
    <section className={`card flex flex-col gap-4 p-5 ${dim ? "opacity-60" : ""}`} aria-disabled={dim}>
      {/* The title above: beside it, the row doesn't fit in English and Russian. */}
      <div className="flex flex-col items-start gap-2.5">
        <div className="eyebrow">{t("km.target")}</div>
        {tabs.length > 1 && (
          <Segmented
            label={t("km.target")}
            value={category}
            onChange={onCategory}
            disabled={!catalog || recording}
            options={tabs.map((value) => ({
              value,
              label: t(`km.cat.${value}`),
              title: value === "actions" ? t("km.cat.actions.hint") : undefined,
            }))}
          />
        )}
      </div>

      {!keyGeo && category !== "actions" && (
        <p className="flex items-center gap-2 text-[13px] text-ink-2">
          <Info size={14} className="shrink-0 text-ink-3" />
          {t("km.selectHint")}
        </p>
      )}

      {category === "keys" && catalog && (
        <div className="flex flex-col gap-4">
          {support.shortcuts && (
            <div className="flex flex-wrap items-center gap-2 rounded-lg border border-line bg-bg-raise px-3 py-2.5">
              <span className="mr-1 text-[12px] font-medium">{t("km.with")}</span>
              {MOD_TOGGLES.map((m) => (
                <button
                  key={m.bit}
                  type="button"
                  aria-pressed={(mods & m.bit) !== 0}
                  disabled={off}
                  onClick={() => setMods(mods ^ m.bit)}
                  className={chip((mods & m.bit) !== 0)}
                >
                  {m.name}
                </button>
              ))}
              <span className="ml-auto text-[11px] text-ink-2">{t("km.with.hint")}</span>
            </div>
          )}
          {GROUPS.map((g) => {
            const items = catalog.keys.filter(
              (k) => k.group === g && !support.missingKeys.includes(k.code) && (support.highFKeys || k.code < F13 || k.code > F24),
            );
            return (
              <div key={g} className="flex flex-col gap-2">
                <div className="text-[12px] font-semibold text-ink-3">
                  {t(`km.group.${g}` as MessageKey)}
                </div>
                {g === "function" && f13 && (
                  <p className="flex items-center gap-1.5 text-[12px] text-ink-3" data-keymap-f13={f13}>
                    <Info size={13} className="shrink-0" />
                    {t(f13 === "only-wireless" ? "km.f13Wired" : "km.f13NotWired")}
                  </p>
                )}
                <div className="flex flex-wrap gap-1.5">
                  {items.map((u) => {
                    const a = usageAction(u.code, mods);
                    return (
                      <button
                        key={u.code}
                        type="button"
                        disabled={off}
                        title={u.label}
                        aria-pressed={isCurrent(a)}
                        onClick={() => assign(a)}
                        className={`${chip(isCurrent(a))} num`}
                      >
                        {g === "keypad" ? usageShort(u) : (layout(u.code) ?? u.label)}
                      </button>
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {category === "media" && catalog && (
        <div className="grid grid-cols-3 gap-2">
          {catalog.media.filter((m) => !support.media || support.media.includes(m.usage)).map((m) => {
            const a: KeyActionInfo = { kind: "media", usage: m.usage };
            const Icon = MEDIA_ICONS[m.id];
            return (
              <button
                key={m.usage}
                type="button"
                disabled={off}
                aria-pressed={isCurrent(a)}
                onClick={() => assign(a)}
                className={`${chip(isCurrent(a))} h-10 justify-start`}
              >
                {Icon && <Icon size={15} />}
                <span className="truncate">{t(`km.media.${m.id}` as MessageKey)}</span>
              </button>
            );
          })}
        </div>
      )}

      {category === "mouse" && catalog && (
        <div className="grid grid-cols-3 gap-2">
          {[
            ...catalog.mouse
              .filter((b) => b !== "double-click" || support.doubleClick)
              .map((b) => ({ a: { kind: "mouse", button: b } as KeyActionInfo, key: `mouse.${b}` })),
            { a: { kind: "wheel", up: true } as KeyActionInfo, key: "wheel.up" },
            { a: { kind: "wheel", up: false } as KeyActionInfo, key: "wheel.down" },
          ].map(({ a, key }) => (
            <button
              key={key}
              type="button"
              disabled={off}
              aria-pressed={isCurrent(a)}
              onClick={() => assign(a)}
              className={`${chip(isCurrent(a))} h-10 justify-start`}
            >
              <Mouse size={15} />
              <span className="truncate">{t(`km.${key}` as MessageKey)}</span>
            </button>
          ))}
        </div>
      )}

      {category === "macro" && (
        <MacroPicker kb={kb} off={off} at={keyGeo ? { layer, led: keyGeo.led } : null} capOf={capOf} chip={chip} />
      )}

      {category === "actions" && panel(
        <div className="flex flex-col gap-2.5" data-keymap-shortcuts>
          <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
            <div className="text-[12px] font-semibold text-ink-3">{t("act.win.title")}</div>
            <span className="text-[12px] text-ink-3">{t("act.win.hint")}</span>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {ready.map(({ id, name, icon: Icon, action }) => (
              <button
                key={id}
                type="button"
                disabled={disabled || locked || !catalog}
                title={comboText(action, catalog, layout)}
                aria-pressed={isCurrent(action)}
                onClick={() => (keyGeo ? assign(action) : onWaitKey(action))}
                className={chip(isCurrent(action))}
                data-shortcut={id}
              >
                <Icon size={15} className="shrink-0" />
                {t(name)}
              </button>
            ))}
          </div>
        </div>,
      )}

      {category === "special" && (
        <div className="grid grid-cols-2 gap-2">
          {(
            [
              { a: { kind: "default" }, label: "km.default", hint: "km.default.hint", icon: <RotateCcw size={15} /> },
              { a: { kind: "disabled" }, label: "km.disabled", hint: "km.disabled.hint", icon: <Ban size={15} /> },
            ] as { a: KeyActionInfo; label: MessageKey; hint: MessageKey; icon: ReactNode }[]
          )
            .filter(({ a }) => a.kind !== "disabled" || support.disabled)
            .map(({ a, label, hint, icon }) => (
            <button
              key={label}
              type="button"
              disabled={off}
              aria-pressed={isCurrent(a)}
              onClick={() => assign(a)}
              className={`${chip(isCurrent(a))} h-auto flex-col items-start gap-1 py-2.5 text-left`}
            >
              <span className="flex items-center gap-1.5 font-medium text-ink">
                {icon}
                {t(label)}
              </span>
              <span className="text-[12px] text-ink-3">{t(hint)}</span>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

function SelectedCard({
  kb,
  layer,
  catalog,
  ready,
  keyGeo,
  view,
  warn,
  nameOf,
  onFn,
}: {
  kb: KeyboardInfo;
  layer: KeymapLayer;
  catalog: KeymapCatalog | null;
  ready: ReadyShortcut[];
  keyGeo: KeyGeo | null;
  /** Its quick action. */
  view: KeyActionView | null;
  /** Say what an everyday key loses with an action on it. */
  warn: boolean;
  nameOf: (led: number) => string;
  /** Use Fn with the key instead; `null` where that is not possible. */
  onFn: (() => void) | null;
}) {
  const t = useT();
  const action = useKeymap((s) => (keyGeo ? s.draft[layer][keyGeo.led] : undefined));
  const setElsewhere = useKeymap((s) => !!keyGeo && s.fixed[layer].includes(keyGeo.led));
  const builtin = useKeymap((s) => !!keyGeo && s.builtin[layer].includes(keyGeo.led));
  // Its default never comes back: no reset.
  const pinned = useKeymap((s) => !!keyGeo && s.pinned[layer].includes(keyGeo.led));
  // What the keyboard has for it, taken off here and not saved yet.
  const removed = useKeymap((s) => !!keyGeo && !s.draft[layer][keyGeo.led] && !!s.saved?.[layer][keyGeo.led]);
  const assign = useAssign(layer, keyGeo);
  const names = useMacroNames();
  const layout = useLayoutLabel();
  if (!keyGeo) return null;
  const locked = keyGeo.hid === FN_USAGE;
  const own = layer === "base" ? t("km.ownFunction") : t("km.fnDefault");
  const far = farKey(action);
  const note = far === null ? null : reachNote(kb, far);
  if (setElsewhere) {
    return (
      <section className="card flex flex-col gap-3 p-5" data-key-fixed>
        <div className="eyebrow">{t("km.selected")}</div>
        <div className="flex items-center gap-3">
          <span className="num flex h-11 min-w-11 items-center justify-center rounded-lg border border-line-strong bg-surface-2 px-2.5 text-[14px] font-semibold">
            {keyGeo.label || "␣"}
          </span>
          <span className="text-ink-3">→</span>
          <span className="font-display text-[17px] font-semibold">{t(builtin ? "km.builtin.title" : "km.fixed.title")}</span>
        </div>
        <p className="flex gap-2 text-[12px] text-ink-2">
          <Lock size={14} className="mt-0.5 shrink-0" />
          {t(builtin ? "km.builtin.note" : "km.fixed.note")}
        </p>
      </section>
    );
  }
  return (
    <section className="card flex flex-col gap-3 p-5">
      <div className="eyebrow">{t("km.selected")}</div>
      <div className="flex items-center gap-3">
        <span className="num flex h-11 min-w-11 items-center justify-center rounded-lg border border-line-strong bg-surface-2 px-2.5 text-[14px] font-semibold">
          {nameOf(keyGeo.led)}
        </span>
        <span className="text-ink-3">→</span>
        <span className="font-display text-[17px] font-semibold">
          {locked ? "Fn" : view ? actionSays(view, t) : action ? actionText(action, catalog, t, names, layout, ready) : own}
        </span>
      </div>
      {warn && !locked && isEveryday(keyGeo.hid) && (
        <div className="flex gap-2 rounded-lg border border-warn/30 bg-warn/10 p-3 text-[12.5px]" data-key-everyday>
          <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" />
          <div className="flex flex-col items-start gap-2">
            {typesSomething(keyGeo.hid) ? t("act.warn.letter", { key: nameOf(keyGeo.led) }) : t("act.warn.daily")}
            {onFn && (
              <button type="button" className="btn-secondary btn-sm" onClick={onFn} data-action-fn>
                {t("act.warn.fn", { key: nameOf(keyGeo.led) })}
              </button>
            )}
          </div>
        </div>
      )}
      {far !== null && note && (
        <p className="flex gap-2 rounded-lg border border-warn/30 bg-warn/10 p-3 text-[12.5px]" data-key-f13={note}>
          <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" />
          {t(note === "only-wireless" ? "km.f13Key.wireless" : "km.f13Key", { key: `F${far - F13 + 13}` })}
        </p>
      )}
      {locked ? (
        <p className="flex gap-2 text-[12px] text-ink-2">
          <Lock size={14} className="mt-0.5 shrink-0" />
          {t("km.fnLocked")}
        </p>
      ) : (
        (action || removed) &&
        !pinned && (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <button
              type="button"
              onClick={() => (removed ? takeBack({ layer, led: keyGeo.led }) : assign({ kind: "default" }))}
              className="btn-secondary"
              data-key-remove={removed ? "undo" : ""}
            >
              {removed ? null : <Trash2 size={15} strokeWidth={1.6} aria-hidden />}
              {t(removed ? "unsaved.cancel" : "km.resetKey")}
            </button>
            {removed && <span className="text-[13px] text-ink-2">{t("km.mine.gone")}</span>}
          </div>
        )
      )}
    </section>
  );
}

/** About the layer: how the app knows it, the Fn caveat, and a reset. */
function LayerCard({ layer }: { layer: KeymapLayer }) {
  const t = useT();
  const ago = useAgo();
  const layerEmpty = useKeymap((s) => Object.keys(s.draft[layer]).length === 0);
  const writtenMs = useKeymap((s) => s.writtenMs[layer]);
  const readMs = useKeymap((s) => s.readMs);
  const resetLayer = useKeymap((s) => s.resetLayer);

  return (
    <section className="card flex flex-col gap-3 p-5 text-[12px] text-ink-2">
      {layer === "fn" && (
        <p className="flex gap-2 rounded-lg border border-warn/30 bg-warn/10 p-3">
          <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" />
          {t("km.fnNote")}
        </p>
      )}
      <p className="flex gap-2" data-keymap-source={readMs ? "keyboard" : "record"}>
        <Info size={14} className="mt-0.5 shrink-0 text-ink-3" />
        {readMs ? (
          // "AA": the keyboard reports its keymap.
          <span>
            {t("km.readNote.aa")} <span className="text-ink-3">{t("km.record.read", { ago: ago(readMs) })}</span>
          </span>
        ) : (
          <span>
            {t("km.readNote")}{" "}
            <span className="text-ink-3">
              {writtenMs ? t("km.record.at", { ago: ago(writtenMs) }) : t("km.record.never")}
            </span>
          </span>
        )}
      </p>
      <div className="border-t border-line pt-3">
        <button
          type="button"
          disabled={layerEmpty}
          onClick={() => resetLayer(layer)}
          className="flex items-center gap-1.5 text-[12px] text-ink-2 hover:text-ink disabled:cursor-not-allowed disabled:text-ink-3"
        >
          <RotateCcw size={12} />
          {t("km.resetLayer")}
        </button>
      </div>
    </section>
  );
}

function countChanges(draft: Record<KeymapLayer, LayerMap>, saved: Record<KeymapLayer, LayerMap> | null): number {
  if (!saved) return 0;
  let n = 0;
  for (const l of ["base", "fn"] as const) {
    const leds = new Set([...Object.keys(draft[l]), ...Object.keys(saved[l])].map(Number));
    for (const led of leds) if (!sameAction(draft[l][led], saved[l][led])) n += 1;
  }
  return n;
}

/** Media keys as the browser names them (KeyboardEvent.key). */
const BROWSER_MEDIA: Record<string, string> = {
  MediaPlayPause: "play-pause",
  MediaTrackNext: "next",
  MediaTrackPrevious: "previous",
  MediaStop: "stop",
  AudioVolumeUp: "volume-up",
  AudioVolumeDown: "volume-down",
  AudioVolumeMute: "mute",
  LaunchMediaPlayer: "media-player",
  LaunchMail: "mail",
  LaunchApplication2: "calculator",
  LaunchApplication1: "my-computer",
  BrowserHome: "browser-home",
  BrowserBack: "browser-back",
  BrowserForward: "browser-forward",
  BrowserStop: "browser-stop",
  BrowserRefresh: "browser-refresh",
  BrowserFavorites: "browser-favorites",
  BrowserSearch: "browser-search",
};

const MOUSE_BUTTONS = ["left", "middle", "right", "back", "forward"] as const;

/** Shows what reaches Windows when keys are pressed, to check a new keymap. */
function KeyTester() {
  const t = useT();
  const [events, setEvents] = useState<{ id: number; text: string }[]>([]);
  const push = (text: string) => setEvents((list) => [{ id: performance.now(), text }, ...list].slice(0, 24));
  const keyText = (e: KeyboardEvent) => {
    const media = BROWSER_MEDIA[e.key];
    if (media) return t(`km.media.${media}` as MessageKey);
    const mods = [e.ctrlKey && "Ctrl", e.shiftKey && "Shift", e.altKey && "Alt", e.metaKey && "Win"].filter(Boolean);
    const isMod = ["Control", "Shift", "Alt", "Meta"].includes(e.key);
    const name = e.key.length === 1 ? e.key.toUpperCase() : e.key === " " ? "Space" : e.key;
    return isMod ? (e.code.endsWith("Right") ? `R ${name}` : name) : [...mods, name].join(" + ");
  };
  return (
    <section className="card flex flex-col gap-3 p-5">
      <div className="flex items-baseline justify-between">
        <div className="eyebrow">{t("km.test.title")}</div>
        <span className="text-[12px] text-ink-3">{t("km.test.hint")}</span>
      </div>
      <div
        tabIndex={0}
        role="textbox"
        aria-label={t("km.test.title")}
        onKeyDown={(e) => {
          if (e.key === "Tab") return;
          e.preventDefault();
          if (!e.repeat) push(keyText(e));
        }}
        onMouseDown={(e) => {
          if (e.button !== 0) e.preventDefault();
          push(`${t("km.test.mouse")} ${t(`km.mouse.${MOUSE_BUTTONS[e.button] ?? "left"}` as MessageKey)}`);
        }}
        onAuxClick={(e) => e.preventDefault()}
        onContextMenu={(e) => e.preventDefault()}
        onWheel={(e) => push(`${t("km.test.wheel")} ${e.deltaY < 0 ? "↑" : "↓"}`)}
        className="flex min-h-14 flex-wrap items-center gap-1.5 rounded-lg border border-dashed border-line-strong bg-bg-raise px-3 py-2.5 outline-none focus:border-signal"
      >
        {events.length === 0 ? (
          <span className="text-[13px] text-ink-2">{t("km.test.empty")}</span>
        ) : (
          events.map((ev, i) => (
            <span
              key={ev.id}
              className={`num rounded-lg border px-2 py-1 text-[12px] ${
                i === 0 ? "border-signal bg-signal/15 text-ink" : "border-line text-ink-2"
              }`}
            >
              {ev.text}
            </span>
          ))
        )}
      </div>
    </section>
  );
}
