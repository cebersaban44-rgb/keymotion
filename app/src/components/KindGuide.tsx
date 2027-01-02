// The test guide for the kinds of keyboard nobody of this project has
// (lib/kindGuide.ts, lib/kindGuideRules.ts), in the places the other guide has
// too (TestGuide.tsx):
//
// - KindCard: on the Overview. Keymotion knows the keyboard, nobody has tried
//   it; "See what it involves", "Not now", and AJAZZ's own page for whoever
//   doesn't want to try. As long as nothing can be written to the kind, it
//   says that instead, like the card of an unsupported keyboard.
// - KindEntry: on the Connection page, always.
// - KindGuidePanel: the guide beside every page. What may go wrong comes
//   first, with a few questions and a box to tick; nothing is sent before.
//   Then one small thing at a time, each behind a button, and its way back.
//   An unexpected answer ends it at once: the next button never shows.
//
// Every text about the light says how its owner can choose it again on the
// keyboard itself: the keys its manual names, or else the usual ones.

import { ArrowUpRight, Check, FlaskConical, Info, LifeBuoy, Loader2, Lock, MessageSquareWarning, Send, TriangleAlert, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { GuideAnswer } from "../bindings/GuideAnswer";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { LightSeen } from "../bindings/LightSeen";
import { aaStatusOf } from "../lib/aa";
import { GUIDE_WIDTH } from "../lib/aaGuide";
import { errorMessage, inlineError, unplacedError } from "../lib/errors";
import { effectName } from "../lib/effects";
import { useFocusOnMount } from "../lib/focus";
import { codeFromHid } from "../lib/hidCodes";
import { listOf, modelTitle, useT, type MessageKey } from "../lib/i18n";
import { getDiagnostics, guideLights, openMakersPage } from "../lib/ipc";
import {
  actsFor,
  answerLook,
  answerKind,
  askKind,
  clearKeyColors,
  backKind,
  closeKindGuide,
  confirmLight,
  currentKind,
  listenForLight,
  markKindShared,
  nextKind,
  openKindGuide,
  ownChange,
  readPageDown,
  sawMacro,
  pickLight,
  pressKind,
  progressOf,
  putKindAway,
  showKind,
  startLook,
  stopShow,
  takeMacroOff,
  undoKind,
  updateKind,
  useKindGuide,
  useKindInvite,
} from "../lib/kindGuide";
import {
  KIND_LOOKS,
  allPressed,
  asksApart,
  canGoOn,
  keysInManual,
  macroKeys,
  countOf,
  isLook,
  isWay,
  kindState,
  kindText,
  paintedBefore,
  pickedLight,
  unreadOf,
  allKeysGo,
  keysChangedBefore,
  staysText,
  waitingText,
  questionsOf,
  screenAfter,
  KIND_ANSWERS,
  KIND_RESULTS,
  type KindAnswer,
  type KindCable,
  type KindLook,
  type KindProgress,
  type KindQuestion,
  type KindResult,
  type KindScreen,
  type KindState,
  type KindStep,
  type KindWay,
} from "../lib/kindGuideRules";
import { useKeymap } from "../lib/keymap";
import { useReport } from "../lib/report";
import { useApp } from "../lib/store";
import { ErrorText } from "./ErrorText";
import { KeyboardThumb } from "./KeyboardThumb";
import { InfoBar, Segmented } from "./controls";
import { sentences } from "./nowkeys/useNow";

const TITLE: Record<KindStep, MessageKey> = {
  ask: "kg.ask.title",
  light: "kg.light.title",
  backup: "kg.backup.title",
  cable: "kg.cable.title",
  effect: "guide.s.effect.title",
  live: "guide.s.live.title",
  perKey: "guide.s.perKey.title",
  keymap: "guide.s.keymap.title",
  macros: "guide.s.macros.title",
};
const QUESTION: Record<KindQuestion, MessageKey> = { painted: "kg.q.painted", keys: "kg.q.keys", broken: "kg.q.broken" };
const ANSWER: Record<KindAnswer, MessageKey> = { no: "kg.a.no", yes: "kg.a.yes", unknown: "kg.a.unknown" };
const RESULT: Record<KindResult, MessageKey> = { worked: "guide.r.worked", failed: "guide.r.failed", skipped: "guide.r.skipped" };
const STATE: Record<KindState, MessageKey> = { new: "kg.state.new", partial: "kg.state.partial", done: "kg.state.done" };
const CABLE: Record<KindCable, MessageKey> = { same: "kg.cable.same", other: "kg.cable.other", stayed: "kg.cable.stayed" };
/** Stops with words of their own. */
const STOP: Partial<Record<string, MessageKey>> = {
  "wrong-switch": "kg.stop.wrong-switch",
  "keyboard-reset": "kg.stop.keyboard-reset",
  "settings-changed": "kg.stop.settings-changed",
  "magnetic-changed": "kg.stop.magnetic-changed",
  "magnetic-differs": "kg.stop.magnetic-differs",
};

/** Why the first button of a step may be answered "not now", by the step. */
const LACKS: Partial<Record<KindScreen, MessageKey>> = { perKey: "kg.paint.painted", keymap: "kg.notNow.key", macros: "kg.notNow.macro" };

const INTERRUPTED = { cable: "kg.interrupted", window: "kg.interrupted.window", waits: "kg.interrupted.waits" } as const;
const CLOSED = { done: "kg.closed.done", cut: "kg.closed.cut", undone: "kg.closed.undone", later: "kg.closed.later", away: "kg.closed.away", macro: "kg.closed.macro" } as const;

// ------------------------------------------------------ outside the guide

/** AJAZZ's own page for the keyboard, for its own keyboards. */
function MakersPage({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const page = kb.vendor === "AJAZZ" ? kb.facts.makersPage : null;
  if (!page) return null;
  return (
    <button
      type="button"
      title={page}
      onClick={() => openMakersPage(kb.key, page).catch((e) => unplacedError(e, t))}
      className="flex items-center gap-1 self-start rounded-md text-[13px] text-signal hover:underline"
      data-makers-page
    >
      {t("catch.k.page")}
      <ArrowUpRight size={14} aria-hidden />
    </button>
  );
}

/** On the Overview while Keymotion can't write to this kind yet: there is
 *  nothing to try, and the card says what the one of an unsupported keyboard
 *  of the kind does (components/CatchCards.tsx). */
function KnownKindCard({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  return (
    <section className="infobar !items-start" data-infobar="trial-card" data-trial-card="known-kind" aria-labelledby="known-kind-title">
      <span className="flex shrink-0 pt-0.5 text-signal" aria-hidden>
        <FlaskConical size={20} strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <h2 id="known-kind-title" className="text-[14px] font-semibold">
          {t("catch.k.title")}
        </h2>
        <p className="max-w-[80ch] text-[13px] text-ink-2">{t("catch.k.body")}</p>
        {kb.vendor === "AJAZZ" && kb.facts.makersPage && <p className="max-w-[80ch] text-[13px] text-ink-2">{t("catch.k.own")}</p>}
        <MakersPage kb={kb} />
        <div className="mt-2">
          <button type="button" className="btn-primary" onClick={() => sendKindDetails(kb)} data-trial-send>
            {t("catch.send")}
          </button>
        </div>
      </div>
    </section>
  );
}

/** The report window with its details; its owner sends them there. */
function sendKindDetails(kb: KeyboardInfo) {
  useReport.getState().openReport({
    kind: "bug",
    reportKind: "firmware",
    title: `[Keyboard] ${kb.modelName} firmware ${kb.firmware ?? "?"}`,
    context: `A keyboard of a kind that Keymotion knows and can't write to yet: ${kb.modelName}, firmware ${kb.firmware ?? "unknown"}.`,
    model: kb.modelName,
    fingerprint: kb.trial?.fingerprint,
  });
}

export function KindCard({ kb }: { kb: KeyboardInfo }) {
  return kb.facts.writable ? <GuideCard kb={kb} /> : <KnownKindCard kb={kb} />;
}

/** On the Overview until the guide is finished or the card put away: what it
 *  is, and once it was begun that it goes on. */
function GuideCard({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const shown = useKindInvite(kb);
  const book = useKindGuide((s) => s.book);
  const begun = kindState(progressOf(book, kb)) === "partial";
  const [after, setAfter] = useState(false);
  const focusLine = useFocusOnMount<HTMLParagraphElement>();
  if (after) {
    return (
      <p ref={focusLine} tabIndex={-1} className="text-[12.5px] text-ink-2 outline-none" role="status" data-trial-card-after>
        {t("trial.card.closed")}
      </p>
    );
  }
  // Nothing of it goes on while nothing may be written: the notice says why.
  if (!shown || (begun && kb.aaStatus?.readOnly)) return null;
  return (
    <section className="infobar !items-start" data-infobar="trial-card" data-trial-card={begun ? "kind-begun" : "kind"} aria-labelledby="kind-card-title">
      <span className="flex shrink-0 pt-0.5 text-signal" aria-hidden>
        <FlaskConical size={20} strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <h2 id="kind-card-title" className="text-[14px] font-semibold">
          {t(begun ? "guide.title" : "kg.card.title")}
        </h2>
        <p className="max-w-[80ch] text-[13px] text-ink-2" data-trial-card-body>
          {begun ? t("kg.state.partial") : t("kg.card.body", { model: modelTitle(t, kb.modelId, kb.modelName) })}
        </p>
        {!begun && (
          <>
            <p className="max-w-[80ch] text-[13px] text-ink-2">{t("kg.card.other")}</p>
            <MakersPage kb={kb} />
          </>
        )}
        <div className="mt-2 flex flex-wrap gap-2">
          <button type="button" className="btn-primary" onClick={() => openKindGuide(kb)} data-guide-start>
            {t(begun ? "kg.card.goOn" : "kg.card.look")}
          </button>
          <button
            type="button"
            className="btn-subtle"
            onClick={() => {
              putKindAway(kb, true);
              setAfter(true);
            }}
            data-guide-later
          >
            {t("guide.invite.later")}
          </button>
        </div>
      </div>
    </section>
  );
}

/** On the Connection page: how far the guide got, what is open, and the
 *  button that opens it. */
export function KindEntry({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const book = useKindGuide((s) => s.book);
  if (!actsFor(kb)) return null;
  const p = progressOf(book, kb);
  const state = kindState(p);
  const open = kb.trial.open;
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2" data-guide-entry={state}>
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="text-[14px] font-medium">{t("guide.title")}</span>
        <span className="text-[13px] text-ink-2">{t(STATE[state])}</span>
        <span className="text-[13px] text-ink-2" data-guide-open-steps={open.length}>
          {open.length ? t("trial.entry.open", { list: open.map((s) => t(`guide.u.${s}` as MessageKey)).join(", ") }) : t("trial.entry.none")}
        </span>
        {waitingText(p, kb.putBackWaits, kb.putBackProfile, kb.putBackReplug).map((k) => (
          <span key={k} className="max-w-[70ch] text-[13px] text-ink" data-guide-waits={k}>
            {t(k, { n: (kb.putBackProfile ?? 0) + 1 })}
          </span>
        ))}
        {kb.macroUnseen && !kb.putBackWaits?.includes("macros") && (
          <span className="max-w-[70ch] text-[13px] text-ink" data-guide-waits="macro-unseen">
            {t("kg.macro.later", { step: t("guide.s.macros.title") })}
          </span>
        )}
      </div>
      <button type="button" className="btn-secondary" onClick={() => openKindGuide(kb)} data-guide-open>
        <FlaskConical size={14} aria-hidden />
        {t("guide.open")}
      </button>
    </div>
  );
}

/** What the guide changed was sent back often enough and didn't read back: it
 *  goes again once the cable was out. On the pages that show what the keyboard
 *  has or write to it; the Connection page says it beside the guide. */
export function ReplugNotice({ kb, className }: { kb: KeyboardInfo; className?: string }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const book = useKindGuide((s) => s.book);
  const said = kb.putBackReplug ? waitingText(progressOf(book, kb), kb.putBackWaits, kb.putBackProfile, true) : [];
  if (!said.length) return null;
  return (
    <InfoBar tone="warn" className={className} title={t("kg.cable.title")} data="replug">
      {sentences(said.map((k) => t(k)), locale)}
    </InfoBar>
  );
}

// ------------------------------------------------------------- the panel

/** The guide beside the page, while it is open, and the note after it. */
export function KindGuidePanel() {
  const open = useKindGuide((s) => s.open);
  return (
    <>
      <AnimatePresence>{open && <Panel key="kind-guide" />}</AnimatePresence>
      <ClosedNote />
    </>
  );
}

function Panel() {
  const t = useT();
  const p = useKindGuide(currentKind);
  const here = useKindGuide((s) => s.here);
  const stopped = useKindGuide((s) => s.stopped);
  const attention = useKindGuide((s) => s.attention);
  const look = useKindGuide((s) => s.shown.look);
  const box = useRef<HTMLElement>(null);
  useEffect(() => {
    if (attention) box.current?.querySelector<HTMLElement>("[data-guide-step]")?.focus();
  }, [attention]);
  if (!p) return null;
  const away = !here && p.at !== "read" && p.at !== "done" && p.at !== "cable" && !(p.at === "kept" && look === "out");
  return (
    <motion.aside
      ref={box}
      className={`guide-pane flex h-full ${GUIDE_WIDTH} shrink-0 flex-col`}
      aria-label={t("guide.title")}
      initial={{ opacity: 0, x: 16 }}
      animate={{ opacity: 1, x: 0 }}
      exit={{ opacity: 0, x: 16 }}
      transition={{ duration: 0.18 }}
      data-guide-panel={stopped ? "stopped" : p.at}
      data-kind-guide
    >
      <header className="flex items-center gap-2 px-5 pt-5 pb-2">
        <FlaskConical size={16} className="text-signal" aria-hidden />
        <span className="text-[13px] font-semibold text-ink-2">{t("guide.title")}</span>
      </header>
      <p className="-mt-1 truncate pr-5 pb-2 pl-11 text-[12px] text-ink-3" data-guide-keyboard>
        {p.model}
        {p.firmware && (
          <>
            {" "}
            · {t("conn.firmware")} <span className="num">{p.firmware}</span>
          </>
        )}
      </p>
      {stopped ? <Stopped p={p} stop={stopped} /> : p.at === "done" ? <Done p={p} /> : <Step key={`${p.at}:${away}`} p={p} away={away} />}
    </motion.aside>
  );
}

const BODY = "mt-1.5 text-[13.5px] leading-relaxed text-ink-2";

/** The screen's title takes the focus (read out). */
function Title({ id, children }: { id: string; children: ReactNode }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, []);
  return (
    <h2 ref={ref} tabIndex={-1} className="mt-1 text-[16px] font-semibold outline-none" data-guide-step={id}>
      {children}
    </h2>
  );
}

/** The guide's macro may still be on Page Down. */
function MacroLater() {
  const t = useT();
  return (
    <Hint warn icon={TriangleAlert} data="macro-later">
      {t("kg.macro.later", { step: t("guide.s.macros.title") })}
    </Hint>
  );
}

function Ok({ children, data }: { children: ReactNode; data: string }) {
  return (
    <p className="mt-2.5 flex items-start gap-1.5 text-[13px] text-ok" role="status" data-kind-ok={data}>
      <Check size={15} strokeWidth={2.5} className="mt-0.5 shrink-0" aria-hidden />
      <span>{children}</span>
    </p>
  );
}

function Hint({ children, icon: Icon = Info, warn, data }: { children: ReactNode; icon?: typeof Info; warn?: boolean; data?: string }) {
  return (
    <p className={`mt-2.5 flex items-start gap-1.5 rounded-lg p-3 text-[13px] ${warn ? "bg-warn/12" : "bg-signal/10"}`} data-kind-hint={data}>
      <Icon size={15} className={`mt-0.5 shrink-0 ${warn ? "text-warn" : "text-ink-2"}`} aria-hidden />
      <span>{children}</span>
    </p>
  );
}

/** What its owner loses for good: a heading, the whole of it, and below it
 *  what has to be ticked. */
function Gone({ title, children, accept, data }: { title: string; children: ReactNode; accept?: ReactNode; data: string }) {
  return (
    <div className="mt-2.5 flex items-start gap-1.5 rounded-lg bg-warn/12 p-3 text-[13px]" data-kind-hint={data}>
      <TriangleAlert size={15} className="mt-0.5 shrink-0 text-warn" aria-hidden />
      <div className="flex min-w-0 flex-col gap-1.5">
        <b className="font-semibold">{title}</b>
        <p>{children}</p>
        {accept}
      </div>
    </div>
  );
}

function Waiting({ children, data }: { children: ReactNode; data: string }) {
  return (
    <p className="mt-2.5 flex items-center gap-2 text-[13px] text-ink-2" role="status" data-kind-wait={data}>
      <Loader2 size={14} className="shrink-0 animate-spin" aria-hidden />
      <span>{children}</span>
    </p>
  );
}

const Ask = ({ id, children }: { id?: string; children: ReactNode }) => (
  <p id={id} className="mt-5 mb-1.5 text-[13px] text-ink-2">
    {children}
  </p>
);

/** "Step n of m", with each step's result in its colour. */
function Progress({ p }: { p: KindProgress }) {
  const t = useT();
  const { n, count } = countOf(p);
  return (
    <>
      <ol className="mb-3 flex gap-1" aria-hidden>
        {(["read", ...p.steps] as const).map((s, i) => {
          const r = isWay(s) ? p.results[s] : undefined;
          const past = i + 1 < n;
          const color =
            i + 1 === n ? "bg-signal" : r === "failed" ? "bg-danger" : r === "skipped" ? "bg-ink-3" : r === "worked" || (past && !isWay(s)) ? "bg-ok" : "bg-[var(--line-strong)]";
          return <li key={s} className={`h-1 flex-1 rounded-full ${color}`} />;
        })}
      </ol>
      <p className="text-[12px] text-ink-3" data-guide-count={n}>
        {isLook(p.at) ? t("kg.extra.count", { n: KIND_LOOKS.indexOf(p.at) + 1, time: t(LOOK[p.at].time) }) : t("guide.step", { n, count })}
      </p>
    </>
  );
}

/** One screen between what may go wrong and the end. `away`: the cable came
 *  out where it shouldn't have. */
function Step({ p, away }: { p: KindProgress; away: boolean }) {
  const t = useT();
  const shown = useKindGuide((s) => s.shown);
  const busy = useKindGuide((s) => s.busy);
  const interrupted = useKindGuide((s) => s.interrupted);
  const notNow = useKindGuide((s) => s.notNow);
  const others = useApp((s) => s.keyboards.some((k) => k.connection === "usb"));
  const error = useKindGuide((s) => s.error);
  const asked = useKindGuide((s) => s.asked);
  const key = useKindGuide((s) => s.key);
  const unseen = useApp((s) => s.keyboards.some((k) => k.trial?.key === key && !!k.macroUnseen));
  const at = p.at;
  const first = at === "read";
  const last = screenAfter(p) === "done";
  const skips = isLook(at) && !p.looks?.[at];
  // The questions and the box are further down than the window shows.
  const needs = first && !canGoOn(p, shown, asked);
  // What a keyboard that tells all it holds lacks for the step.
  const lacks: MessageKey | undefined = p.manner === "reads" && shown.pressed === 0 ? LACKS[at] : undefined;
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">
        <Progress p={p} />
        <Title id={at}>{t(first ? "kg.read.title" : isLook(at) ? LOOK[at].title : TITLE[at as KindStep])}</Title>
        {away ? (
          <Waiting data="cable">{t(others ? "kg.cable.others" : "kg.cable.out")}</Waiting>
        ) : (
          <>
            {interrupted && !(unseen && at === "macros") && <Hint data={`interrupted-${interrupted}`}>{t(INTERRUPTED[interrupted])}</Hint>}
            {unseen && at !== "macros" && <MacroLater />}
            {first ? <Read p={p} /> : isWay(at) ? <Way p={p} way={at} /> : isLook(at) ? <LookStep key={at} p={p} at={at} /> : at === "ask" ? <AskStep /> : at === "light" ? <LightStep /> : at === "backup" ? <BackupStep p={p} /> : <CableStep p={p} />}
            {notNow && (
              <Hint warn icon={TriangleAlert} data="not-now">
                {t(at === "alone" ? "kg.alone.again" : (lacks ?? "kg.notNow"))}
              </Hint>
            )}
            {error != null && (
              <div className="mt-2.5 text-[13px]">
                <ErrorText className="text-danger" error={inlineError(error, t)} />
              </div>
            )}
          </>
        )}
      </div>
      {needs && (
        <p id="kind-needs" className="border-t border-line px-5 pt-2.5 text-[13px] text-ink-2" data-kind-needs>
          {t("kg.begin.need")}
        </p>
      )}
      <footer className={`flex items-center justify-between gap-2 px-5 py-3 ${needs ? "" : "border-t border-line"}`}>
        <button type="button" className="btn-subtle" onClick={() => void closeKindGuide(true)} data-guide-cancel>
          {t("guide.cancel")}
        </button>
        <div className="flex gap-2">
          {!first && (
            <button type="button" className="btn-secondary" disabled={busy !== null && busy !== "live-show" && !isLook(at)} onClick={backKind} data-guide-back>
              {t("guide.back")}
            </button>
          )}
          <button type="button" className={skips ? "btn-secondary" : "btn-primary"} disabled={away || (busy !== null && !isLook(at)) || !canGoOn(p, shown, asked)} aria-describedby={needs ? "kind-needs" : undefined} onClick={nextKind} data-guide-next>
            {t(first ? "guide.begin" : skips ? "guide.r.skipped" : last ? "guide.finish" : "guide.next")}
          </button>
        </div>
      </footer>
    </>
  );
}

/** What may go wrong, the questions and the box to tick. */
function Read({ p }: { p: KindProgress }) {
  const t = useT();
  const reads = p.manner === "reads";
  // The keyboard with a battery and a radio is the one that tells little.
  const radio = p.manner === "colors";
  const may: MessageKey[] = [
    reads ? "kg.read.light.backup" : "kg.read.light",
    ...(p.manner === "colors" ? (["kg.read.lost"] as const) : []),
    ...(reads ? (["kg.read.magnetic"] as const) : []),
    ...(p.steps.includes("macros") && asksApart("macros", p) ? (["kg.read.macro"] as const) : []),
    radio ? "kg.read.reset.radio" : "kg.read.reset",
  ];
  const questions = questionsOf(p.steps);
  const light = useLightKeys();
  const manual = useKindGuide((s) => keysInManual(s.key));
  const keys = keysChangedBefore(p);
  return (
    <>
      <p className={BODY}>{t("kg.read.body")}</p>
      <h3 className="mt-4 text-[13px] font-semibold">{t("kg.read.may")}</h3>
      <ul className="mt-1.5 flex list-disc flex-col gap-1.5 pl-4 text-[13.5px] leading-relaxed text-ink-2" data-kind-risks={may.length}>
        {may.map((k) => (
          <li key={k}>{t(k, { keys: light })}</li>
        ))}
      </ul>
      <Hint icon={LifeBuoy} data={manual ? "reset-keys" : "no-reset-keys"}>
        {t(manual ? "kg.read.last" : reads ? "kg.read.last.backup" : "kg.read.last.unknown")}
      </Hint>
      {reads && <Hint icon={LifeBuoy}>{t("kg.read.export")}</Hint>}
      <h3 className="mt-5 text-[13px] font-semibold">{t(questions.length === 1 ? "kg.q.titleOne" : questions.length === 2 ? "kg.q.titleTwo" : "kg.q.title")}</h3>
      {questions.map((q) => (
        <div key={q} className="mt-2.5 flex flex-col gap-1.5" data-kind-question={q}>
          <span className="text-[13px] text-ink-2">{t(QUESTION[q])}</span>
          <Segmented
            label={t(QUESTION[q])}
            value={p.questions[q] ?? ""}
            options={KIND_ANSWERS.map((a) => ({ value: a as KindAnswer | "", label: t(ANSWER[a]) }))}
            onChange={(a) => a && updateKind((now) => ({ ...now, questions: { ...now.questions, [q]: a } }))}
          />
        </div>
      ))}
      {paintedBefore(p) && <Hint warn={!reads} data="painted">{t(reads ? "kg.q.painted.then.reads" : "kg.q.painted.then")}</Hint>}
      {keys && !reads && (allKeysGo(p) ? <Gone data="keys" title={t("kg.q.keys.all.title")}>{t("kg.q.keys.all")}</Gone> : <Hint data="keys">{t("kg.q.keys.then")}</Hint>)}
      <p className={`${BODY} !mt-4`}>{t("kg.read.choice")}</p>
      <Hint data="close">{t("kg.read.close")}</Hint>
      <label className="mt-3 flex cursor-pointer items-start gap-2.5 rounded-md border border-line px-3 py-2.5 text-[13px]">
        <input type="checkbox" className="mt-0.5" checked={p.accepted} onChange={(e) => updateKind((now) => ({ ...now, accepted: e.target.checked, later: false }))} data-kind-accept />
        <span>{t("kg.read.accept")}</span>
      </label>
    </>
  );
}

/** The keys that change the light on the keyboard itself: as its manual says,
 *  or as most of AJAZZ's have them. */
function useLightKeys(): string {
  const t = useT();
  return useKindGuide((s) => keysInManual(s.key)) ? "Fn + \\" : t("kg.keys.usual");
}

/** Said before any effect is set: painted colors show no more after it. */
function PaintedGoes() {
  const t = useT();
  const shown = useKindGuide((s) => {
    const p = currentKind(s);
    return !!p && p.manner !== "reads" && paintedBefore(p);
  });
  if (!shown) return null;
  return (
    <Hint warn icon={TriangleAlert} data="painted-goes">
      {t("kg.light.painted")}
    </Hint>
  );
}

/** The one button of a screen that asks something. */
function AskButton({ label, again }: { label: MessageKey; again: boolean }) {
  const t = useT();
  const busy = useKindGuide((s) => s.busy);
  return (
    <button type="button" className={`${again ? "btn-secondary" : "btn-primary"} mt-3.5`} disabled={busy !== null} onClick={() => void pressKind()} data-kind-press>
      {busy !== null && <Loader2 size={14} className="animate-spin" aria-hidden />}
      {t(label)}
    </button>
  );
}

function AskStep() {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const pressed = useKindGuide((s) => s.shown.pressed);
  const answer = useKindGuide((s) => s.answer);
  const model = useKindGuide((s) => currentKind(s)?.model ?? "");
  const said = [
    model,
    ...(answer?.firmware ? [t("kg.ask.firmware", { firmware: answer.firmware })] : []),
    ...(answer?.battery != null ? [t("kg.ask.battery", { percent: answer.battery })] : []),
  ];
  return (
    <>
      <p className={BODY}>{t("kg.ask.body")}</p>
      <AskButton label="kg.ask.button" again={pressed > 0} />
      {pressed > 0 && <Ok data="ask">{t("kg.ask.came", { what: listOf(said, locale) })}</Ok>}
    </>
  );
}

/** The light to go back to: heard from the keyboard where it says so, else
 *  picked from the list. */
function LightStep() {
  const t = useT();
  const key = useKindGuide((s) => s.key);
  const tells = useKindGuide((s) => {
    const p = currentKind(s);
    return !!p && !unreadOf(p, "light");
  });
  const light = useKindGuide((s) => s.shown.light);
  const busy = useKindGuide((s) => s.busy);
  const [byList, setByList] = useState(false);
  const [list, setList] = useState<EffectRequest[]>([]);
  const listening = tells && !byList;
  useEffect(() => (listening ? listenForLight() : undefined), [listening]);
  // Back here only for its light, on a new connection: what was noted before
  // is asked for at once, to be confirmed. (Listening asks by itself.)
  const back = useKindGuide((s) => s.resume !== null && s.here && !s.asked && s.busy === null && !s.notNow && s.error === null && !s.stopped);
  useEffect(() => {
    if (back && !listening) askKind();
  }, [back, listening]);
  useEffect(() => {
    if (!key || listening) return;
    let live = true;
    guideLights(key).then(
      (l) => live && setList(l),
      (error) => live && useKindGuide.setState({ error }),
    );
    return () => {
      live = false;
    };
  }, [key, listening]);
  const noted = useKindGuide((s) => s.shown.noted);
  const keys = useLightKeys();
  const heard = useKindGuide((s) => currentKind(s)?.light?.how === "heard");
  const known = light && (
    <Ok data={heard ? "heard" : "picked"}>
      {heard
        ? t("kg.light.heard", { effect: effectName(light.effect.mode, t), level: light.effect.brightness })
        : t("kg.light.picked", { effect: effectName(light.effect.mode, t) })}
    </Ok>
  );
  // Noted down before, perhaps in another run of the app: only its owner
  // knows whether it is still on.
  const before = noted && !light && (
    <div className="mt-2.5 flex flex-col items-start gap-2 rounded-lg bg-signal/10 p-3 text-[13px]" data-kind-noted>
      <p>{t("kg.light.noted", { effect: effectName(noted.effect.mode, t), level: noted.effect.brightness })}</p>
      <button type="button" className="btn-secondary btn-sm" disabled={busy !== null} onClick={confirmLight} data-kind-confirm>
        {t("kg.light.confirm")}
      </button>
    </div>
  );
  if (listening) {
    return (
      <>
        <PaintedGoes />
        <p className={BODY}>{t("kg.light.listen")}</p>
        {before}
        {known ?? <Waiting data="listen">{t("kg.light.listening")}</Waiting>}
        <p className="mt-4 text-[13px] text-ink-2">{t("kg.light.quiet")}</p>
        <button type="button" className="btn-secondary btn-sm mt-2" onClick={() => setByList(true)} data-kind-list>
          {t("kg.light.toList")}
        </button>
      </>
    );
  }
  return (
    <>
      <PaintedGoes />
      <p className={BODY}>{t("kg.light.pick")}</p>
      {before}
      {!tells && <Hint data="untold">{t("kg.light.untold")}</Hint>}
      <label className="mt-3.5 flex flex-col gap-1.5 text-[13px] text-ink-2">
        {t("kg.light.label")}
        <select
          className="h-9 rounded-md border border-line bg-bg-raise px-2.5 text-[13px] text-ink"
          value={light ? light.effect.mode : ""}
          disabled={busy !== null || !list.length}
          onChange={(e) => {
            const picked = list.find((l) => l.mode === Number(e.target.value));
            if (picked) void pickLight(picked);
          }}
          data-kind-pick
        >
          <option value="" disabled>
            {t("kg.light.none")}
          </option>
          {list.map((l) => (
            <option key={l.mode} value={l.mode}>
              {effectName(l.mode, t)}
            </option>
          ))}
        </select>
      </label>
      {known}
      <p className="mt-3 text-[13px] text-ink-2">{t("kg.light.unsure", { keys })}</p>
      {tells && (
        <button type="button" className="btn-secondary btn-sm mt-2" onClick={() => setByList(false)} data-kind-listen>
          {t("kg.light.toListen")}
        </button>
      )}
    </>
  );
}

function BackupStep({ p }: { p: KindProgress }) {
  const t = useT();
  const pressed = useKindGuide((s) => s.shown.pressed);
  const drawing = useKindGuide((s) => s.answer?.drawing);
  const { send, busy } = useSend(p);
  return (
    <>
      <p className={BODY}>{t("kg.backup.body")}</p>
      <p className="mt-2 text-[13px] text-ink-2">{t("kg.backup.only")}</p>
      <AskButton label="kg.backup.button" again={pressed > 0} />
      {pressed > 0 && (
        <>
          <Ok data="backup">{t("kg.backup.done")}</Ok>
          {drawing && (
            <div className="mt-3 flex flex-col gap-1.5" data-kind-drawing>
              <KeyboardThumb geometry={drawing} width={298} height={130} />
              <span className="text-[12px] text-ink-3">{t("kg.backup.drawn")}</span>
            </div>
          )}
          <Ask>{t("kg.backup.looks")}</Ask>
          <Segmented
            label={t("kg.backup.looks")}
            value={p.drawing ?? ""}
            options={[
              { value: "yes" as "yes" | "no" | "", label: t("kg.backup.yes") },
              { value: "no", label: t("kg.backup.no") },
            ]}
            onChange={(v) => v && updateKind((now) => ({ ...now, drawing: v }))}
          />
          {p.drawing === "no" && (
            <>
              <Hint warn icon={TriangleAlert} data="drawing">
                {t("kg.backup.no.then")}
              </Hint>
              <button type="button" className="btn-secondary btn-sm mt-2" disabled={busy} onClick={() => void send()} data-guide-send>
                {t("catch.send")}
              </button>
            </>
          )}
        </>
      )}
    </>
  );
}

function CableStep({ p }: { p: KindProgress }) {
  const t = useT();
  const here = useKindGuide((s) => s.here);
  const busy = useKindGuide((s) => s.busy);
  const back = useKindGuide((s) => s.shown.replugged);
  const radio = p.manner === "colors";
  const choices: KindCable[] = radio ? ["same", "other", "stayed"] : ["same", "other"];
  return (
    <>
      <p className={BODY}>
        {radio && `${t("kg.cable.switch")} `}
        {t("kg.cable.body")}
      </p>
      {back ? (
        <>
          <Ok data="cable">{t("kg.cable.back")}</Ok>
          <Ask>{t("kg.cable.which")}</Ask>
          <div role="radiogroup" aria-label={t("kg.cable.which")} className="flex flex-col items-start gap-1.5">
            {choices.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={p.cable === c}
                className={`btn-sm ${p.cable === c ? "btn-primary" : "btn-secondary"}`}
                onClick={() => updateKind((now) => ({ ...now, cable: c }))}
                data-kind-cable={c}
              >
                {t(CABLE[c])}
              </button>
            ))}
          </div>
          {p.cable === "stayed" && <Hint>{t("kg.cable.stayed.then")}</Hint>}
          {p.cable === "other" && <Hint>{t("kg.cable.other.then")}</Hint>}
        </>
      ) : (
        <Waiting data={here ? (busy ? "ask" : "out") : "in"}>{t(here ? (busy ? "kg.busy" : "kg.cable.waitOut") : "kg.cable.out")}</Waiting>
      )}
    </>
  );
}

// --------------------------------------------- two looks at a live light

const LOOK = {
  alone: { title: "kg.alone.title", why: "kg.alone.why", time: "kg.alone.time", ask: "kg.alone.ask" },
  kept: { title: "kg.kept.title", why: "kg.kept.why", time: "kg.kept.time", ask: "kg.kept.ask" },
} as const;
const LOOK_ANSWERS: Record<KindLook, readonly (readonly [LightSeen, MessageKey])[]> = {
  alone: [
    ["yes", "kg.alone.yes"],
    ["no", "kg.alone.no"],
    ["unsure", "kg.alone.unsure"],
  ],
  kept: [
    ["yes", "kg.kept.own"],
    ["no", "kg.kept.other"],
    ["lit", "kg.kept.lit"],
  ],
};
/** How long the keys are lit in the first look, and how long nothing is sent
 *  then (guide.rs). */
const LIT_MS = 5000;
const SILENT_MS = 10_000;

/** What the keyboard does with its own light around a live one: nobody can
 *  read it, so its owner looks. Optional, each of them. */
function LookStep({ p, at }: { p: KindProgress; at: KindLook }) {
  const t = useT();
  const look = useKindGuide((s) => s.shown.look);
  const busy = useKindGuide((s) => s.busy !== null);
  const seen = p.looks?.[at];
  const over = look === null || look === "again";
  return (
    <>
      {over && !seen && <p className={BODY}>{t(LOOK[at].why)}</p>}
      {at === "alone" ? (
        <>
          {over && !seen && <p className={BODY}>{t("kg.alone.body")}</p>}
          {look === "lit" && <AloneTime />}
        </>
      ) : (
        look !== "ask" && !(over && seen && seen !== "lit") && <KeptSteps look={look} />
      )}
      {look === "again" && <Hint data="look-again">{t("kg.kept.again")}</Hint>}
      {look === "ask" && (
        <>
          <Ask id="kind-look">{t(LOOK[at].ask)}</Ask>
          <div role="group" aria-labelledby="kind-look" className="flex flex-col items-start gap-1.5">
            {LOOK_ANSWERS[at].map(([answer, label]) => (
              <button key={answer} type="button" className="btn-secondary btn-sm" disabled={busy} onClick={() => void answerLook(at, answer)} data-kind-look={answer}>
                {t(label)}
              </button>
            ))}
          </div>
          {at === "kept" && <p className="mt-2 text-[13px] text-ink-2">{t("kg.kept.ask.note")}</p>}
        </>
      )}
      {look === null && seen && <Seen at={at} seen={seen} />}
      {over && (
        <button type="button" className={`btn-sm mt-3.5 ${seen && seen !== "lit" ? "btn-secondary" : "btn-primary"}`} disabled={busy} onClick={() => void startLook(at)} data-kind-look-start>
          {t(seen && seen !== "lit" ? "kg.again" : "pomo.start")}
        </button>
      )}
    </>
  );
}

/** The keys are lit, then nothing is sent: how long it still takes. */
function AloneTime() {
  const t = useT();
  const [past, setPast] = useState(0);
  useEffect(() => {
    const from = Date.now();
    const id = window.setInterval(() => setPast(Date.now() - from), 250);
    return () => window.clearInterval(id);
  }, []);
  const lit = past < LIT_MS;
  const left = Math.max(0, Math.ceil((LIT_MS + SILENT_MS - past) / 1000));
  return (
    <>
      <Waiting data={lit ? "lit" : "silent"}>{t(lit ? "kg.alone.lit" : "kg.alone.wait")}</Waiting>
      {!lit && (
        <p className="num mt-2 text-[28px] font-semibold" aria-hidden>
          {left}
        </p>
      )}
    </>
  );
}

/** What its owner does with the cable, and how far that is. */
function KeptSteps({ look }: { look: "lit" | "out" | "again" | null }) {
  const t = useT();
  const at = look === "lit" ? 1 : look === "out" ? 2 : 0;
  return (
    <ol className="mt-2.5 flex flex-col gap-2 text-[13.5px]">
      {(["kg.kept.step1", "kg.kept.step2", "kg.kept.step3"] as const).map((k, i) => (
        <li key={k} className={`flex items-start gap-2 ${i === at ? "" : "text-ink-2"}`} aria-current={i === at && at > 0 ? "step" : undefined}>
          <span className={`grid h-5 w-5 shrink-0 place-items-center rounded-full text-[11px] ${at > i ? "bg-ok/15 text-ok" : "bg-[var(--line)] text-ink-2"}`} aria-hidden>
            {at > i ? <Check size={12} strokeWidth={3} /> : i + 1}
          </span>
          <span className={i === at && at > 0 ? "font-semibold" : ""}>{t(k)}</span>
        </li>
      ))}
    </ol>
  );
}

/** What the answer means, and the daily limit from now on. */
function Seen({ at, seen }: { at: KindLook; seen: LightSeen }) {
  const t = useT();
  const key = useKindGuide((s) => s.key);
  const limit = useApp((s) => s.keyboards.find((k) => k.trial?.key === key)?.alertLights?.limit);
  if (seen === "lit") return <Hint data="seen-lit">{t("kg.kept.done.lit")}</Hint>;
  const said: MessageKey = seen !== "yes" ? "kg.alone.done.no" : at === "alone" ? "kg.alone.done.yes" : "kg.kept.done.own";
  return (
    <>
      <Ok data={`seen-${seen}`}>{t(said)}</Ok>
      {limit !== undefined && <p className="mt-1.5 text-[13px] text-ink-2">{limit === null ? t("kg.extra.free") : t("kg.extra.limit", { n: limit })}</p>}
    </>
  );
}

// --------------------------------------------------- the steps that write

/** What each button of a step says. */
function labelsOf(way: KindWay, p: KindProgress): MessageKey[] {
  switch (way) {
    case "effect":
      if (p.manner === "oneColor") return ["kg.effect.other", "kg.effect.dimOne", "kg.effect.back"];
      if (pickedLight(p)) return ["kg.effect.blue", "kg.effect.dimOne", "kg.effect.back"];
      return ["kg.effect.dim", p.manner === "reads" ? "kg.effect.other" : "kg.effect.blue", "kg.effect.back"];
    case "live":
      return ["kg.live.button"];
    case "perKey":
      // SparkLink: a painted key shows over the effect, so the others stay lit.
      return ["kg.paint.button", p.manner === "reads" ? "kg.paint.back.reads" : "kg.paint.back"];
    case "keymap":
      return ["kg.key.button", "kg.key.back"];
    case "macros":
      return ["kg.macro.button", "kg.macro.back"];
  }
}

const YELLOW = "#ffff00";

/** What the three buttons of the light step did differently from what they
 *  say: a light at its lowest level can't get dimmer, one that is blue can't
 *  turn blue. Kept while the step shows. */
function useLightTurns() {
  const now = useKindGuide((s) => s.now);
  const by = useKindGuide((s) => s.nowBy);
  const pressed = useKindGuide((s) => s.shown.pressed);
  const [turns, setTurns] = useState({ brighter: false, yellow: false });
  useEffect(() => {
    if (pressed === 0) setTurns({ brighter: false, yellow: false });
    else if (now?.change === "brighter") setTurns((s) => ({ ...s, brighter: true }));
    else if (by === "light-steady" && now?.effect.color.toLowerCase() === YELLOW) setTurns((s) => ({ ...s, yellow: true }));
  }, [now, by, pressed]);
  return turns;
}

/** A step that tries one way of writing. */
function Way({ p, way }: { p: KindProgress; way: KindWay }) {
  const t = useT();
  const pressed = useKindGuide((s) => s.shown.pressed);
  const busy = useKindGuide((s) => s.busy);
  const now = useKindGuide((s) => s.now);
  const turns = useLightTurns();
  const key = useKindGuide((s) => s.key);
  const elsewhere = useApp((s) => s.keyboards.some((k) => k.trial?.key === key && aaStatusOf(k)?.paintedElsewhere));
  // Of the key and the macro: what arrived from the keyboard.
  const [came, setCame] = useState<"new" | "old" | null>(null);
  // Of the key given back: what arrived then.
  const [back, setBack] = useState<"own" | "still" | null>(null);
  const pageDown = usePageDown();
  // Whether the macro came off again, where the keyboard can't be asked.
  const [off, setOff] = useState<MacroOffState>(null);
  useEffect(() => {
    if (pressed === 0) setCame(null);
    if (pressed < 2) {
      setOff(null);
      setBack(null);
    }
  }, [pressed]);
  // What the key does before the step changes it is what has to arrive after.
  const fresh = way === "keymap" && pressed === 0;
  useEffect(() => {
    const now = fresh && useApp.getState().keyboards.find((k) => k.trial?.key === key);
    if (now) void readPageDown(now);
  }, [fresh, key]);
  const apart = asksApart(way, p);
  // Left in the middle, or the app closed: first whether it is off again.
  const unseen = useApp((s) => s.keyboards.some((k) => k.trial?.key === key && !!k.macroUnseen));
  const resumed = apart && pressed === 0 && (unseen || off !== null);
  const unseenFirst = resumed && unseen;
  // Read and accepted before the macro goes on; then the box is what counts.
  const warns = apart && !unseenFirst && pressed === 0;
  const escStays = useKindGuide((s) => s.answer?.escStays === true);
  const typed = way === "keymap" || way === "macros";
  // All its changed keys go with this step; who has some says yes to that.
  const together = way === "keymap" && allKeysGo(p);
  const [accepted, setAccepted] = useState(false);
  const toAccept = together && keysChangedBefore(p);
  const reads = p.manner === "reads";
  const all = allPressed(p, way, pressed);
  const labels = labelsOf(way, p);
  const result = p.results[way];
  const question: MessageKey =
    way === "effect"
      ? reads
        ? "kg.effect.ask.reads"
        : pickedLight(p)
          ? "kg.effect.ask.oneColor"
          : turns.brighter || turns.yellow
            ? "kg.effect.ask.changed"
            : "kg.effect.ask"
      : ({ live: "kg.live.ask", perKey: reads ? "kg.paint.ask.reads" : "kg.paint.ask", keymap: came === "new" ? "kg.key.ask" : "kg.key.ask.unseen", macros: "kg.macro.ask" } as const)[way];
  const body: MessageKey =
    way === "effect"
      ? reads
        ? "kg.effect.body.reads"
        : "kg.effect.body"
      : ({ live: "kg.live.body", perKey: reads ? "kg.paint.body.reads" : "kg.paint.body", keymap: "kg.key.body", macros: apart ? "kg.macro.body.key" : "kg.macro.body" } as const)[way];
  return (
    <>
      {!unseenFirst && <p className={BODY}>{t(body)}</p>}
      {way === "effect" && <PaintedGoes />}
      {/* Before its button is pressed: what the guide can't bring back. */}
      {way === "perKey" && unreadOf(p, "colors") && (
        <Hint warn icon={TriangleAlert} data="lost">
          {t("kg.paint.lost")}
        </Hint>
      )}
      {/* On these the painted keys lie over the effect. */}
      {way === "effect" && reads && (paintedBefore(p) || elsewhere) && <Hint data="painted-stay">{t("kg.effect.painted")}</Hint>}
      {way === "perKey" && paintedBefore(p) && (
        <Hint warn icon={TriangleAlert} data="paint-warn">
          {t("kg.paint.warn")}
        </Hint>
      )}
      {((way === "keymap" && !together) || warns) && unreadOf(p, "keys") && (
        <Hint warn icon={TriangleAlert} data="lost">
          {t(apart ? "kg.macro.lost" : "kg.key.lost")}
        </Hint>
      )}
      {together && pressed === 0 && (
        <Gone
          data="lost"
          title={t("kg.key.all.title")}
          accept={
            toAccept && (
              <label className="mt-1 flex cursor-pointer items-start gap-2.5">
                <input type="checkbox" className="mt-0.5" checked={accepted} disabled={busy !== null} onChange={(e) => setAccepted(e.target.checked)} data-kind-keys-go />
                <span>{t("kg.key.all.accept")}</span>
              </label>
            )
          }
        >
          {t("kg.key.all")}
        </Gone>
      )}
      {warns && (
        <>
          <Hint warn icon={TriangleAlert} data="macro-risk">
            {t("kg.macro.risk")}
          </Hint>
          <label className="mt-3 flex cursor-pointer items-start gap-2.5 rounded-md border border-line px-3 py-2.5 text-[13px]">
            <input type="checkbox" className="mt-0.5" checked={!!p.agreed} onChange={(e) => updateKind((now) => ({ ...now, agreed: e.target.checked }))} data-kind-agree />
            <span>{t("kg.macro.accept")}</span>
          </label>
        </>
      )}
      {way === "perKey" && <PaintedElsewhere there={elsewhere} before={pressed === 0} />}
      {resumed && <MacroOff resumed came={false} off={off} setOff={setOff} />}
      {!unseenFirst && (
        <ol className="mt-3.5 flex flex-col gap-2">
          {labels.map((label, i) => (
            <li key={label} className="flex items-center gap-2">
              {labels.length > 1 && (
                <span className={`grid h-5 w-5 shrink-0 place-items-center rounded-full text-[11px] ${pressed > i ? "bg-ok/15 text-ok" : "bg-[var(--line)] text-ink-2"}`} aria-hidden>
                  {pressed > i ? <Check size={12} strokeWidth={3} /> : i + 1}
                </span>
              )}
              <button
                type="button"
                className={`btn-sm ${pressed === i && !(way === "perKey" && i === 0 && paintedBefore(p)) ? "btn-primary" : "btn-secondary"}`}
                disabled={busy !== null || pressed !== i || (apart && !p.agreed) || (pressed === 0 && ((way === "perKey" && elsewhere) || (toAccept && !accepted)))}
                onClick={() => void pressKind()}
                data-kind-press={i}
              >
                {busy !== null && pressed === i && <Loader2 size={13} className="animate-spin" aria-hidden />}
                {t(label)}
              </button>
            </li>
          ))}
        </ol>
      )}
      {busy === "live-show" && (
        <div className="flex items-center gap-3">
          <Waiting data="show">{t("kg.live.running")}</Waiting>
          <button type="button" className="btn-subtle btn-sm mt-2.5" onClick={stopShow} data-kind-stop>
            {t("kg.live.stop")}
          </button>
        </div>
      )}
      {together && busy !== null && <Waiting data="list">{t("kg.key.all.writing")}</Waiting>}
      {way === "keymap" && pressed > 0 && <KeyCame back={all} came={came} setCame={setCame} returned={back} setReturned={setBack} own={pageDown} together={together} />}
      {way === "macros" && pressed > 0 && !(apart && all) && <MacroCame back={all} came={came} setCame={setCame} />}
      {apart && all && <MacroOff came={came === "new"} off={off} setOff={setOff} />}
      {/* By name: on one color, which effect comes depends on the owner's. */}
      {way === "effect" && pickedLight(p) && now && pressed > 0 && !all && <Hint data="now">{t("kg.effect.now", { effect: effectName(now.effect.mode, t) })}</Hint>}
      {way === "effect" && turns.brighter && <Hint data="brighter">{t("kg.effect.brighter")}</Hint>}
      {way === "effect" && turns.yellow && <Hint data="yellow">{t("kg.effect.yellow")}</Hint>}
      {all && way === "effect" && reads && <Ok data="read-back">{t("kg.effect.readBack")}</Ok>}
      {all && way === "live" && <Ok data="live">{t("kg.live.done")}</Ok>}
      {all && way === "perKey" && (escStays ? <Hint data="esc-stays">{t(elsewhere ? "kg.paint.escStays.here" : "kg.paint.escStays", { button: t("light.painted.remove") })}</Hint> : <Ok data="paint">{t("kg.paint.done")}</Ok>)}
      {/* What the key did was to arrive here; without that there is nothing to
          have worked. */}
      {all && typed && came !== "new" && (
        <button type="button" className="btn-secondary btn-sm mt-2.5" disabled={busy !== null} onClick={() => void showKind(way)} data-kind-again>
          {t("kg.again")}
        </button>
      )}
      <Result p={p} way={way} ready={all} seen={!typed || (came === "new" && (way === "keymap" ? back === "own" || !pageDown.code : !apart || off === "gone"))} result={result} question={question} />
    </>
  );
}

/** Keys another program painted are in the way of the step (the backend paints
 *  over none of them): its owner can have them taken off, and is asked twice,
 *  as on the Lighting page. */
function PaintedElsewhere({ there, before }: { there: boolean; before: boolean }) {
  const t = useT();
  const busy = useKindGuide((s) => s.busy !== null);
  const [asked, setAsked] = useState(false);
  const [cleared, setCleared] = useState(false);
  if (!there) return cleared ? <Ok data="cleared">{t("kg.paint.cleared")}</Ok> : null;
  return (
    <div className="mt-2.5 flex flex-col gap-2 rounded-lg bg-warn/12 p-3 text-[13px]" data-kind-painted>
      {(asked || before) && <p>{t(asked ? "light.painted.ask" : "kg.paint.elsewhere")}</p>}
      {asked ? (
        <div className="flex gap-2">
          <button type="button" className="btn-secondary btn-sm" disabled={busy} onClick={() => void clearKeyColors().then(setCleared)} data-kind-painted-yes>
            {t("light.painted.yes")}
          </button>
          <button type="button" className="btn-subtle btn-sm" disabled={busy} onClick={() => setAsked(false)} data-kind-painted-cancel>
            {t("guide.cancel")}
          </button>
        </div>
      ) : (
        <button type="button" className="btn-secondary btn-sm self-start" disabled={busy} onClick={() => setAsked(true)} data-kind-painted-remove>
          {t("light.painted.remove")}
        </button>
      )}
    </div>
  );
}

/** What Page Down does where nobody is at it: a job given to it in Keymotion,
 *  and the code that arrives from it. None: it can't be told here. */
function usePageDown() {
  const job = useKindGuide((s) => s.pageDown);
  const code = !job ? "PageDown" : job.kind === "key" && !job.modifiers ? codeFromHid(job.code) : undefined;
  return { job, code };
}

/** Page Down acts as Pause: which of the two arrives when it is pressed, and
 *  after it was given back whether it is itself again. */
function KeyCame({
  back,
  came,
  setCame,
  returned,
  setReturned,
  own,
  together,
}: {
  back: boolean;
  came: "new" | "old" | null;
  setCame: (c: "new" | "old") => void;
  returned: "own" | "still" | null;
  setReturned: (r: "own" | "still") => void;
  own: ReturnType<typeof usePageDown>;
  together: boolean;
}) {
  const t = useT();
  const listens = !back || (came === "new" && !!own.code);
  // Keys saved from here before come back with it.
  const ownKeys = useKeymap((s) => Object.keys(s.saved?.base ?? {}).length > 0);
  const done: MessageKey = together && !ownKeys ? "kg.key.all.done" : "kg.key.done";
  useEffect(() => {
    if (!listens) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat) return;
      if (back) {
        if (e.code === own.code) setReturned("own");
        else if (e.code === "Pause") setReturned("still");
      } else if (e.code === "Pause") setCame("new");
      else if (e.code === "PageDown") setCame("old");
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [listens, back, own.code, setCame, setReturned]);
  if (came === "new" && back) {
    return (
      <>
        <Ok data="key">{t(done)}</Ok>
        {returned === "own" ? (
          <Ok data="key-back">{t(own.job ? "kg.macro.gone.job" : "kg.macro.gone")}</Ok>
        ) : (
          own.code && <Hint data={returned ? "key-still" : "key-press-back"}>{t(returned ? "kg.key.still" : "kg.key.press.back")}</Hint>
        )}
      </>
    );
  }
  if (came === "new") return <Ok data="key">{t("kg.key.came")}</Ok>;
  if (back) {
    return (
      <>
        <Ok data="key">{t(done)}</Ok>
        <p className="mt-1.5 text-[13px] text-ink-2">{t("kg.key.unseen")}</p>
      </>
    );
  }
  return <Hint data={came ? "key-old" : "key-press"}>{t(came ? "kg.key.old" : "kg.key.press")}</Hint>;
}

/** The longest the guide waits for a key to come up again. */
const LAST_KEY_MS = 500;

/** The macro on Page Down types into the box; once all its keys have come, the
 *  macro goes again. */
function MacroCame({ back, came, setCame }: { back: boolean; came: "new" | "old" | null; setCame: (c: "new" | "old") => void }) {
  const t = useT();
  const [text, setText] = useState("");
  const keys = useRef<string[]>([]);
  // The macro goes only once it has let go of its last key: taken off under
  // it, that one could stay pressed.
  const ending = useRef(0);
  const ended = () => {
    if (!ending.current) return;
    window.clearTimeout(ending.current);
    ending.current = 0;
    void pressKind();
  };
  useEffect(() => () => window.clearTimeout(ending.current), []);
  if (back) return <Ok data="macro">{t(came === "new" ? "kg.macro.done" : "kg.macro.done.unseen")}</Ok>;
  return (
    <div className="mt-2.5 flex flex-col gap-2 rounded-lg bg-signal/10 p-3 text-[13px]">
      <label className="flex flex-col gap-2">
        {t("kg.macro.press")}
        <input
          className="h-9 rounded-md border border-line bg-bg-raise px-2.5 text-[13px]"
          value={text}
          aria-label={t("kg.macro.box")}
          placeholder={t("kg.macro.placeholder")}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.repeat) return;
            const now = macroKeys(keys.current, e.code);
            keys.current = now.keys;
            if (now.all && came !== "new") {
              setCame("new");
              ending.current = window.setTimeout(ended, LAST_KEY_MS);
            }
          }}
          onKeyUp={(e) => e.code === keys.current.at(-1) && ended()}
          data-kind-box
        />
      </label>
      <p className="text-[12.5px] text-ink-2">{t("kg.macro.layout")}</p>
    </div>
  );
}

type MacroOffState = "gone" | "gone-second" | "gone-other" | "gone-mine" | "still" | "other" | "stuck" | null;
const MACRO_GONE = { gone: "kg.macro.gone", "gone-second": "kg.macro.gone.second", "gone-other": "kg.macro.gone.closed", "gone-mine": "kg.macro.gone.mine" } as const;
/** By what its owner saw: the macro's keys, or something else. */
const MACRO_LEFT = {
  still: ["kg.macro.still", "kg.macro.still.odd"],
  other: ["kg.macro.still.other", "kg.macro.other.odd"],
  stuck: ["kg.macro.stuck", "kg.macro.stuck.odd"],
} as const;

/** Page Down pressed once more, after the macro was taken off: it says so
 *  itself, or types the nine keys again. Then its own code goes out once more,
 *  after that another key's and its own; if that doesn't help either, only
 *  AJAZZ's page is left. The app's pages take macros off with the first command
 *  alone, so macros stay closed where that wasn't enough. `resumed`: the step
 *  was left before anybody looked. */
function MacroOff({ came, off, setOff, resumed }: { came: boolean; off: MacroOffState; setOff: (o: MacroOffState) => void; resumed?: boolean }) {
  const t = useT();
  const busy = useKindGuide((s) => s.busy);
  const key = useKindGuide((s) => s.key);
  const kb = useApp((s) => s.keyboards.find((k) => k.trial?.key === key));
  // A job given to it in Keymotion: that one comes back. Only a single key
  // can be told here.
  const { job, code: own } = usePageDown();
  const keys = useRef<string[]>([]);
  const manual = keysInManual(key);
  const tries = useRef(0);
  const [odd, setOdd] = useState(false);
  const record = resumed ? kb?.recordId : undefined;
  useEffect(() => {
    const now = useApp.getState().keyboards.find((k) => k.recordId === record);
    if (now) void readPageDown(now);
  }, [record]);
  const gone = () => {
    const n = Math.min(tries.current, 2);
    setOff((["gone", "gone-second", "gone-other"] as const)[n]!);
    // Of a step left before, nobody knows how many commands it took.
    if (resumed && n < 2) void sawMacro("later", n === 0);
    else void sawMacro((["first", "second", "other"] as const)[n]!);
  };
  // Its owner may have given it a job in AJAZZ's program meanwhile: nothing
  // goes over that one.
  const mine = () => {
    setOff("gone-mine");
    void sawMacro("later", resumed);
  };
  const left = (by: "macro" | "odd") => {
    const now = (["still", "other", "stuck"] as const)[Math.min(tries.current, 2)]!;
    setOdd(by === "odd");
    setOff(now);
    if (now === "stuck") void sawMacro("stayed");
  };
  const arrived = (code: string) => {
    if (code === own) return gone();
    const now = macroKeys(keys.current, code);
    keys.current = now.all ? [] : now.keys;
    if (now.all) left("macro");
  };
  const remove = async () => {
    if (!(await takeMacroOff(off === "other"))) return;
    tries.current++;
    setOff(null);
  };
  const isGone = off === "gone" || off === "gone-second" || off === "gone-other" || off === "gone-mine";
  return (
    <>
      {(!resumed || !isGone) && <Ok data="macro">{t(resumed ? "kg.macro.resumed" : came ? "kg.macro.sent" : "kg.macro.sent.unseen")}</Ok>}
      {off === "gone" ? (
        <Ok data="macro-gone">{t(job ? "kg.macro.gone.job" : "kg.macro.gone")}</Ok>
      ) : isGone ? (
        <Hint data={`macro-${off}`}>{t(MACRO_GONE[off])}</Hint>
      ) : (
        <div className="mt-2.5 flex flex-col items-start gap-2 rounded-lg bg-signal/10 p-3 text-[13px]" data-kind-off={off ?? "ask"}>
          {off && <p>{t(MACRO_LEFT[off][odd ? 1 : 0])}</p>}
          {off === "stuck" && kb && <MakersPage kb={kb} />}
          {off === "stuck" && manual && <p>{t("kg.read.last")}</p>}
          {off && off !== "stuck" && (
            <button type="button" className="btn-secondary btn-sm" disabled={busy !== null} onClick={() => void remove()} data-kind-remove>
              {t(off === "other" ? "kg.macro.other" : odd ? "kg.macro.resend" : "kg.macro.back")}
            </button>
          )}
          {!off && (
            <>
              <label className="flex flex-col gap-2 self-stretch">
                {t(job ? "kg.macro.check.job" : "kg.macro.check")}
                <input
                  className="h-9 rounded-md border border-line bg-bg-raise px-2.5 text-[13px]"
                  aria-label={t("kg.macro.box")}
                  autoComplete="off"
                  spellCheck={false}
                  onKeyDown={(e) => !e.repeat && arrived(e.code)}
                  data-kind-box
                />
              </label>
              {job && (
                <button type="button" className="btn-secondary btn-sm" disabled={busy !== null} onClick={gone} data-kind-job>
                  {t("kg.macro.job")}
                </button>
              )}
              <button type="button" className="btn-secondary btn-sm !h-auto min-h-7 text-left !whitespace-normal" disabled={busy !== null} onClick={mine} data-kind-mine>
                {t("kg.macro.mine")}
              </button>
              <button type="button" className="btn-subtle btn-sm !h-auto min-h-7 text-left !whitespace-normal" disabled={busy !== null} onClick={() => left("odd")} data-kind-odd>
                {t("kg.macro.odd")}
              </button>
            </>
          )}
        </div>
      )}
    </>
  );
}

/** Worked, Didn't work or Skip. Skip is there from the beginning, the others
 *  once every button was pressed, and "Worked" only when what had to arrive
 *  from the keyboard did (`seen`). */
function Result({ p, way, ready, seen, result, question }: { p: KindProgress; way: KindWay; ready: boolean; seen: boolean; result: KindResult | undefined; question: MessageKey }) {
  const t = useT();
  const busy = useKindGuide((s) => s.busy);
  const [sent, setSent] = useState(false);
  const keys = useLightKeys();
  const escStays = useKindGuide((s) => s.answer?.escStays === true);
  if (!ready && !result) {
    return (
      <button type="button" className="btn-subtle btn-sm mt-4" disabled={busy !== null} onClick={() => void answerKind(way, "skipped")} data-guide-result="skipped">
        {t("guide.r.skipped")}
      </button>
    );
  }
  // Painted on a keyboard that reads: one key, like the key step.
  const esc = way === "perKey" && p.manner === "reads";
  const undo: MessageKey = way === "macros" ? "kg.macro.back" : way === "keymap" ? "kg.failed.keyButton" : esc ? "kg.paint.back.reads" : "kg.paint.back";
  return (
    <>
      <Ask id="kind-result">{t(question)}</Ask>
      <div role="radiogroup" aria-labelledby="kind-result" className="seg">
        {KIND_RESULTS.map((r) => (
          <button
            key={r}
            type="button"
            role="radio"
            aria-checked={result === r}
            disabled={busy !== null || (!ready && r !== "skipped") || (!seen && r === "worked")}
            onClick={() => {
              setSent(false);
              void answerKind(way, r);
            }}
            data-guide-result={r}
          >
            {t(RESULT[r])}
          </button>
        ))}
      </div>
      {result === "failed" && (
        <div className="mt-3 flex flex-col gap-2 rounded-lg bg-warn/12 p-3 text-[13px]" data-kind-failed>
          <p>{t(way === "macros" ? "kg.failed.macro" : way === "keymap" ? "kg.failed.key" : esc ? "kg.failed.esc" : "kg.failed.light", { keys })}</p>
          {!(p.manner === "reads" && way === "perKey" && !ready) && (
            <button type="button" className="btn-secondary btn-sm self-start" disabled={busy !== null} onClick={() => void undoKind(way).then(setSent)} data-kind-undo>
              {t(undo)}
            </button>
          )}
          {sent && !escStays && (
            <p role="status" className="text-ok">
              {t("kg.failed.sent")}
            </p>
          )}
          <p className="text-ink-2">{t(screenAfter(p) === "done" ? "kg.failed.locked" : "kg.failed.on")}</p>
        </div>
      )}
    </>
  );
}

// ------------------------------------------------------------- the ends

/** Opens the report window with the guide's text; the user sends it there. */
function useSend(p: KindProgress) {
  const locale = useApp((s) => s.locale);
  const key = useKindGuide((s) => s.key);
  const kb = useApp((s) => s.keyboards.find((k) => k.trial?.key === key));
  const openReport = useReport((s) => s.openReport);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const send = async () => {
    setBusy(true);
    setFailed(false);
    try {
      const text = kindText(p, kb?.trial?.open ?? [], await getDiagnostics(locale));
      openReport({
        kind: "bug",
        reportKind: "guide",
        title: `[Keyboard] ${p.firmware ? `${p.model} firmware ${p.firmware}` : p.model} — test guide`,
        context: text,
        model: p.model,
        fingerprint: kb?.trial?.fingerprint,
        onSent: markKindShared,
      });
    } catch (e) {
      console.error(e);
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };
  return { send, busy, failed };
}

function CloseFooter({ cut, back }: { cut: boolean; back?: boolean }) {
  const t = useT();
  return (
    <footer className="flex items-center justify-between gap-2 border-t border-line px-5 py-3">
      {back ? (
        <button type="button" className="btn-secondary" onClick={backKind} data-guide-back>
          {t("guide.back")}
        </button>
      ) : (
        <span />
      )}
      <button type="button" className="btn-primary" onClick={() => void closeKindGuide(cut)} data-guide-close>
        {t("report.close")}
      </button>
    </footer>
  );
}

/** Something unexpected. Nothing more is sent, and no button leads on. */
function Stopped({ p, stop }: { p: KindProgress; stop: GuideAnswer }) {
  const t = useT();
  const { send, busy, failed } = useSend(p);
  const key = useKindGuide((s) => s.key);
  const kb = useApp((s) => s.keyboards.find((k) => k.trial?.key === key));
  const asking = useKindGuide((s) => s.busy !== null);
  const notNow = useKindGuide((s) => s.notNow);
  const error = useKindGuide((s) => s.error);
  const why = stop.why ?? "";
  const forGood = stop.locked === "forGood";
  const stays = staysText(stop.stays);
  const keys = p.at === "keymap" || p.at === "macros";
  const own = why === "magnetic-changed" || why === "magnetic-differs";
  const light = useLightKeys();
  // The list of changed keys got stuck on its way.
  const list = p.at === "keymap" && allKeysGo(p) && why === "write-failed";
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4" data-kind-stopped={why}>
        <Title id="stopped">{t("kg.stop.title")}</Title>
        <p className={BODY}>{t(list ? "kg.stop.keys.title" : (STOP[why] ?? "kg.stop.body"))}</p>
        {own && key && (
          <div className="mt-3 flex flex-col gap-2 rounded-lg bg-signal/10 p-3 text-[13px]" data-kind-own>
            <p>{t("kg.own.body")}</p>
            <button type="button" className="btn-secondary btn-sm !h-auto min-h-7 !py-1 self-start text-left !whitespace-normal" disabled={asking} onClick={() => void ownChange(key)} data-kind-own-change>
              {asking && <Loader2 size={14} className="animate-spin" aria-hidden />}
              {t("kg.own.button")}
            </button>
            {(error !== null || notNow) && (
              <p role="alert" className="text-danger">
                {error !== null ? errorMessage(error, t) : t("kg.notNow")}
              </p>
            )}
          </div>
        )}
        <h3 className="mt-4 text-[13px] font-semibold">{t("kg.stop.now")}</h3>
        <ul className="mt-1.5 flex list-disc flex-col gap-1.5 pl-4 text-[13.5px] leading-relaxed text-ink-2">
          {why === "settings-changed" && p.manner === "reads" && (
            <li data-kind-where={stop.profile === undefined ? "switch" : "profile"}>{t(stop.profile === undefined ? "kg.stop.switch" : "kg.stop.profile", { n: (stop.profile ?? 0) + 1 })}</li>
          )}
          {stays.length > 0 && (
            <li data-kind-stays={stays.length}>
              {t("kg.stop.stays", { what: stays.map((k) => t(k)).join(", ") })}
              {kb && <MakersPage kb={kb} />}
            </li>
          )}
          <li>{t("kg.stop.light", { keys: light })}</li>
          {keys && !forGood && <li data-kind-stop-key>{t(list ? "kg.stop.keys" : "kg.stop.key")}</li>}
          {list && <li data-kind-stop-page>{t("kg.stop.keys.page")}</li>}
          {!forGood && <li data-kind-again={why}>{why === "magnetic-differs" ? t("kg.stop.backup", { step: t("kg.backup.title") }) : t("kg.stop.again")}</li>}
          {!forGood && kb?.trial?.open.includes("restore") && <li data-kind-restore>{t("kg.stop.restore")}</li>}
          <li>{t("kg.stop.send")}</li>
        </ul>
        <button type="button" className="btn-primary mt-4" disabled={busy} onClick={() => void send()} data-guide-send>
          <MessageSquareWarning size={14} aria-hidden />
          {t("catch.send")}
        </button>
        {failed && (
          <p role="alert" className="mt-2 text-[13px] text-danger">
            {t("guide.text.failed")}
          </p>
        )}
      </div>
      <CloseFooter cut />
    </>
  );
}

/** What opened and what stays locked, and "Send results". */
function Done({ p }: { p: KindProgress }) {
  const t = useT();
  const key = useKindGuide((s) => s.key);
  const kb = useApp((s) => s.keyboards.find((k) => k.trial?.key === key));
  const { send, busy, failed } = useSend(p);
  const ways = p.steps.filter(isWay);
  const opened = ways.filter((w) => p.results[w] === "worked");
  const closed = ways.filter((w) => p.results[w] !== "worked");
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">
        <Title id="summary">{t("guide.done.title")}</Title>
        <p className={BODY}>{t(opened.length ? "kg.done.body" : "kg.done.body.none")}</p>
        <div className="mt-3 flex flex-col gap-3 text-[13.5px]" data-guide-summary-locks data-opened={opened.join()}>
          {opened.length > 0 && (
            <div>
              <h3 className="text-[13px] font-semibold text-ok">{t("guide.done.opened")}</h3>
              <ul className="mt-1 flex flex-col gap-1">
                {opened.map((w) => (
                  <li key={w} className="flex items-start gap-1.5">
                    <Check size={15} strokeWidth={2.5} className="mt-0.5 shrink-0 text-ok" aria-hidden />
                    {t(TITLE[w])}
                  </li>
                ))}
              </ul>
            </div>
          )}
          {closed.length > 0 && (
            <div>
              <h3 className="text-[13px] font-semibold text-ink-2">{t("guide.done.locked")}</h3>
              <ul className="mt-1 flex flex-col gap-1 text-ink-2">
                {closed.map((w) => (
                  <li key={w} className="flex items-start gap-1.5">
                    <Lock size={14} className="mt-0.5 shrink-0" aria-hidden />
                    {`${t(TITLE[w])} · ${t(p.results[w] === "failed" ? "guide.done.didnt" : "guide.done.skipped")}`}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
        {p.manner === "colors" && opened.includes("live") && <Hint>{t("kg.done.brief")}</Hint>}
        {p.manner === "reads" && <Hint>{t("kg.done.live")}</Hint>}
        {kb?.macroUnseen && <MacroLater />}
        {kb?.trial?.open.includes("restore") && (
          <Hint icon={LifeBuoy} data="restore">
            {t("kg.done.restore")}
          </Hint>
        )}
        <p className="mt-4 text-[13px] text-ink-2">{t("kg.done.send")}</p>
        <button type="button" className="btn-primary mt-3" disabled={busy} onClick={() => void send()} data-guide-send>
          <Send size={14} aria-hidden />
          {t("guide.share")}
        </button>
        {failed && (
          <p role="alert" className="mt-2 text-[13px] text-danger">
            {t("guide.text.failed")}
          </p>
        )}
      </div>
      <CloseFooter cut={false} back />
    </>
  );
}

/** For a few seconds after the guide closes. */
function ClosedNote() {
  const t = useT();
  const closed = useKindGuide((s) => s.closed);
  const error = useKindGuide((s) => s.error);
  const why = closed === "later" ? errorMessage(error, t) : "";
  useEffect(() => {
    if (!closed) return;
    const id = window.setTimeout(() => useKindGuide.setState({ closed: null }), closed === "later" || closed === "macro" ? 20_000 : 9000);
    return () => window.clearTimeout(id);
  }, [closed]);
  return (
    <AnimatePresence>
      {closed && (
        <motion.div
          initial={{ opacity: 0, y: 12 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: 12 }}
          className="flyout fixed right-6 bottom-24 z-40 flex w-[340px] items-start gap-2 p-4"
          role="status"
          data-guide-closed={closed}
        >
          {closed !== "done" ? <FlaskConical size={14} className="mt-0.5 shrink-0 text-signal" aria-hidden /> : <Check size={14} className="mt-0.5 shrink-0 text-ok" aria-hidden />}
          <p className="flex-1 text-[13px]">{t(CLOSED[closed], { why })}</p>
          <button type="button" onClick={() => useKindGuide.setState({ closed: null })} aria-label={t("report.close")} className="btn-subtle btn-sm !px-2">
            <X size={14} />
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
