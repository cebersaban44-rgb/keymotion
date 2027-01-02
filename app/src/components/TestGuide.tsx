// The test guide ("try and open", plan Konu 4) for a keyboard on the cable
// nobody tried Keymotion with, or on a firmware nobody tried, in any
// command family (lib/aaGuide.ts, lib/aaGuideRules.ts), in its places:
//
// - TrialCard: once on the Overview, a strip that keeps the page usable
//   (never a dialog). Card C, a model nobody tried: its writes are locked
//   until tried, "Start the test" / "Not now". Card B, a known model on a
//   firmware nobody tried: "Help test it", "Send keyboard details", "Not now".
//   "Not now" puts it away; a dot beside the Overview in the pane on the
//   left brings it back (Sidebar).
// - GuideEntry: always on the Connection page: how far the guide got, the
//   ways of writing open on the keyboard, and the button that opens it.
// - TrialLockNote: on a page whose feature waits for the guide, what that
//   means and "Start the test".
// - GuidePanel: the guide itself, beside every page (App). What will
//   happen, the backup (it can't be skipped), then one step per way of
//   writing: what to do, "Go there", Keymotion's own check when it has
//   one, and Worked / Didn't work / Skip ("Didn't work" asks what
//   happened, and offers the backup when the keyboard misbehaved). On a
//   model nobody tried, the step shown opens only its own way of writing
//   for the session, and "Worked" keeps it open. Cancel at every step:
//   the guide closes and says what stays open. After the last step, the
//   summary lists what opened and what stays locked, and "Send results"
//   opens the report window with the text filled in.
//
// A kind of keyboard nobody of the project has (`KeyboardFacts.guideActs`) has
// a guide of its own in the same places: KindGuide.tsx.
//
// The words name the keyboard and the firmware the progress is about (each
// model keeps its own), never a fixed model. Nothing here writes to the
// keyboard but the last step, on the user's click: the user saves on the
// pages. The keyboard's own settings (`SettingsStep`) are set to a value
// that can be told, and put back when the step is answered or left.

import { ArrowRight, Check, FlaskConical, Lock, MessageSquareWarning, Send, TriangleAlert, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { FeatureId } from "../bindings/FeatureId";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyboardSettingsState } from "../bindings/KeyboardSettingsState";
import {
  afterBackup,
  answerStep,
  pointAtSave,
  beginSteps,
  checkFacts,
  markPressed,
  closeGuide,
  goThere,
  inviteLater,
  markShared,
  noteStep,
  openGuide,
  restoreFromGuide,
  saveGuideBackup,
  showStep,
  settingsTryOf,
  trySettings,
  useGuide,
  useGuideInvite,
  useGuideOpen,
  GUIDE_WIDTH,
} from "../lib/aaGuide";
import { aaStatusOf } from "../lib/aa";
import { sendUnknownDetails } from "./CatchCards";
import { ChooseButton, chooseLine } from "./ChooseKeyboard";
import { ErrorText } from "./ErrorText";
import { KindCard, KindEntry, KindGuidePanel } from "./KindGuide";
import { useFamilyDetails } from "./FamilyNote";
import { SettingsCutOff, sleepText } from "./KeyboardSettingsCard";
import {
  FAILED_HOW,
  GUIDE_CHECK,
  GUIDE_GO,
  keyCame,
  keysToTry,
  GUIDE_STEPS,
  OWN_STEPS,
  INTRO,
  NOTE_MAX,
  SUMMARY,
  UNLOCK_STEPS,
  after,
  answered,
  before,
  checkShown,
  failedSteps,
  guideOffered,
  guideState,
  isFamily,
  mayHaveWorked,
  onlyChosen,
  savedBefore,
  guideKey,
  nextAt,
  restoreAfter,
  screenNumber,
  sharedKeyboard,
  sharedText,
  stepsOf,
  typesWords,
  unlocks,
  untested,
  type FailedHow,
  type GuideGo,
  type GuideResult,
  type GuideState,
  type GuideStep,
  type UnlockingStep,
} from "../lib/aaGuideRules";
import { featureReason, unlockStepOf, writingFeaturesOf } from "../lib/features";
import { modelTitle, useT, type MessageKey, type Translate } from "../lib/i18n";
import { lightToSave, useLighting } from "../lib/lighting";
import { codeFromHid, hidFromCode } from "../lib/hidCodes";
import { inlineError, type InlineError } from "../lib/errors";
import { getDiagnostics, getKeyboardSettings } from "../lib/ipc";
import { useKeymap } from "../lib/keymap";
import { useReport } from "../lib/report";
import { noteFeatureOff } from "../lib/usage";
import { useActiveKeyboard, useApp } from "../lib/store";
import { useFocusOnMount } from "../lib/focus";

const TITLE: Record<GuideStep, MessageKey> = {
  prepare: "guide.s.prepare.title",
  effect: "guide.s.effect.title",
  live: "guide.s.live.title",
  perKey: "guide.s.perKey.title",
  keymap: "guide.s.keymap.title",
  macros: "guide.s.macros.title",
  screen: "guide.s.screen.title",
  clock: "guide.s.clock.title",
  restore: "guide.s.restore.title",
  settings: "kbset.title",
  moreEffects: "guide.s.moreEffects.title",
};

/** What to do; the keyboard's own settings say it themselves. */
const BODY: Record<Exclude<GuideStep, "settings">, MessageKey> = {
  prepare: "guide.s.prepare.body",
  effect: "guide.s.effect.body",
  live: "guide.s.live.body",
  perKey: "guide.s.perKey.body",
  keymap: "guide.s.keymap.body",
  macros: "guide.s.macros.body",
  screen: "guide.s.screen.body",
  clock: "guide.s.clock.body",
  restore: "guide.s.restore.body",
  moreEffects: "guide.s.moreEffects.body",
};

/** What Keymotion's own check on a step says (steps with one). */
const CHECKED: Partial<Record<GuideStep, MessageKey>> = {
  prepare: "guide.s.prepare.check",
  effect: "guide.s.effect.check",
  perKey: "guide.s.perKey.check",
  keymap: "guide.s.keymap.check",
  macros: "guide.s.macros.check",
  restore: "guide.s.restore.check",
  settings: "guide.s.settings.check",
};

/** A way of writing in a sentence ("… opens only the lighting effects"). */
const UNLOCK_NAME: Record<UnlockingStep, MessageKey> = {
  effect: "guide.u.effect",
  live: "guide.u.live",
  perKey: "guide.u.perKey",
  keymap: "guide.u.keymap",
  macros: "guide.u.macros",
  screen: "guide.u.screen",
  clock: "guide.u.clock",
  restore: "guide.u.restore",
  settings: "guide.u.settings",
  moreEffects: "guide.u.moreEffects",
};

/** What to do on a step before "Worked" can be chosen (`mayHaveWorked`). */
const FIRST: Record<UnlockingStep, MessageKey> = {
  effect: "guide.first.effect",
  live: "guide.first.live",
  perKey: "guide.first.perKey",
  keymap: "guide.first.keymap",
  macros: "guide.first.macros",
  screen: "guide.first.screen",
  clock: "guide.first.clock",
  restore: "guide.first.restore",
  settings: "guide.first.settings",
  moreEffects: "guide.first.moreEffects",
};

const RESULTS: GuideResult[] = ["worked", "failed", "skipped"];
const RESULT: Record<GuideResult, MessageKey> = { worked: "guide.r.worked", failed: "guide.r.failed", skipped: "guide.r.skipped" };
const HOW: Record<FailedHow, MessageKey> = {
  nothing: "guide.how.nothing",
  wrong: "guide.how.wrong",
  stuck: "guide.how.stuck",
  other: "guide.how.other",
};

const STATE: Record<GuideState, MessageKey> = {
  new: "guide.state.new",
  partial: "guide.state.partial",
  done: "guide.state.done",
  shared: "guide.state.shared",
};

/** Where "Go there" leads, in the words of the sidebar and the tabs. */
function goLabel(t: Translate, go: GuideGo): string {
  switch (go.page) {
    case "connection":
      if (go.backups) return `${t("nav.connection")} › ${t("aa.bk.title")}`;
      if (go.clock) return `${t("nav.connection")} › ${t("clock.title")}`;
      return t("nav.connection");
    case "lighting":
      return `${t("nav.lighting")} › ${t(go.tab === "effects" ? "light.tab.effects" : "light.tab.perKey")}`;
    case "screen":
      return `${t("nav.screen")} › ${t("sc.tab.visuals")}`;
    case "music":
      return t("nav.music");
    case "keymap":
      return t("nav.keymap");
    case "macros":
      return t("nav.macros");
  }
}

/** The report window for card B's "Send keyboard details": a known keyboard on a
 *  firmware nobody tried. */
function sendFirmwareDetails(kb: KeyboardInfo) {
  useReport.getState().openReport({
    kind: "bug",
    reportKind: "firmware",
    title: `[Keyboard] ${kb.modelName} firmware ${kb.firmware ?? "?"}`,
    context: `A known keyboard on a firmware nobody had tried: ${kb.modelName}, firmware ${kb.firmware ?? "unknown"}.`,
    model: kb.modelName,
    fingerprint: kb.trial?.fingerprint,
  });
}

// ------------------------------------------------------------- the cards

/** Once on the Overview (cards B and C, lib/aaGuideRules.ts `inviteShown`),
 *  by the keyboard's name and firmware. */
export function TrialCard({ kb }: { kb: KeyboardInfo }) {
  return kb.facts.guideActs ? <KindCard kb={kb} /> : <PageTrialCard kb={kb} />;
}

function PageTrialCard({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const shown = useGuideInvite();
  const details = useFamilyDetails(kb);
  // "Not now" was answered, until the page is left. The line takes focus
  // from the button that went away.
  const [after, setAfter] = useState(false);
  const focusLine = useFocusOnMount<HTMLParagraphElement>();
  if (after) {
    return (
      <p ref={focusLine} tabIndex={-1} className="text-[12.5px] text-ink-2 outline-none" role="status" data-trial-card-after>
        {t("trial.card.closed")}
      </p>
    );
  }
  if (!shown) return null;
  const c = untested(kb);
  // Owners of keyboards like it opened some of it.
  const some = !!kb.trial?.proven.length;
  const family = isFamily(kb.modelId);
  const choices = family && !!details?.choices.length;
  const model = modelTitle(t, kb.modelId, kb.modelName);
  return (
    <section className="infobar !items-start" data-infobar="trial-card" data-trial-card={family ? "family" : c ? "untested" : "new-firmware"} aria-labelledby="trial-card-title">
      <span className="flex shrink-0 pt-0.5 text-signal" aria-hidden>
        <FlaskConical size={20} strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <h2 id="trial-card-title" className="text-[14px] font-semibold">
          {family ? t("family.card.title") : c ? t(some ? "trial.c.title.some" : "trial.c.title") : t("trial.b.title", { firmware: kb.firmware ?? "?" })}
        </h2>
        <p className="max-w-[80ch] text-[13px] text-ink-2" data-trial-card-body>
          {family ? t("family.card.body", { model }) : c ? t(some ? "trial.c.body.some" : "trial.c.body", { model }) : t("trial.b.body", { model, firmware: kb.firmware ?? "?" })}
        </p>
        {choices && <p className="max-w-[80ch] text-[13px]">{chooseLine(t, details.choices.length)}</p>}
        <div className="mt-2 flex flex-wrap gap-2">
          {/* Known by its drawing, it can have every feature, not only the
              light effects. */}
          {choices && <ChooseButton k={details} primary />}
          <button type="button" className={choices ? "btn-secondary" : "btn-primary"} onClick={() => openGuide()} data-guide-start>
            {t(c ? "trial.c.start" : "trial.b.start")}
          </button>
          {family && details && (
            <button type="button" className="btn-secondary" onClick={() => void sendUnknownDetails(details)} data-trial-send>
              {t("catch.send")}
            </button>
          )}
          {!c && (
            <button type="button" className="btn-secondary" onClick={() => sendFirmwareDetails(kb)} data-trial-send>
              {t("catch.send")}
            </button>
          )}
          <button
            type="button"
            className="btn-subtle"
            onClick={() => {
              inviteLater();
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

/** On a page whose feature waits for the guide on this keyboard (a model
 *  nobody tried): what that means, and "Start the test" at that step.
 *  `lightOnly`: only the page's light waits, and everything else on it works. */
export function TrialLockNote({ feature, kb, lightOnly = false }: { feature: FeatureId; kb: KeyboardInfo | null; lightOnly?: boolean }) {
  const t = useT();
  if (featureReason(kb, feature) !== "untested") return null;
  const step = unlockStepOf(feature);
  // A kind of keyboard without a way of writing yet: there is no test either.
  const tries = !kb?.facts.guideActs || kb.facts.writable;
  return (
    <section className="infobar !items-start" data-infobar="trial-lock" data-trial-lock={feature}>
      <span className="flex shrink-0 pt-0.5 text-ink-2" aria-hidden>
        <Lock size={18} strokeWidth={1.7} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <h2 className="text-[14px] font-semibold">{t("trial.lock.title", { feature: t(`feature.${feature}` as MessageKey) })}</h2>
        <p className="max-w-[80ch] text-[13px] text-ink-2">{t(!tries ? "err.noWriter" : lightOnly ? "trial.lock.light" : "trial.lock.body")}</p>
        {tries && (
          <div className="mt-2">
            <button type="button" className="btn-secondary" onClick={() => openGuide(step ?? undefined)} data-trial-lock-start>
              {t("trial.c.start")}
            </button>
          </div>
        )}
      </div>
    </section>
  );
}

/** The pages under Tools: they save nothing to the keyboard, and only their
 *  light waits for the guide. */
const LIGHT_ONLY = new Set(["focus", "gauges", "music", "reminders", "calendar", "games", "agents"]);

/** Above a page whose writing features wait for the guide (the first
 *  that does; the registry's pages; the keyboard's own settings say it on
 *  their card). Counted once a day as a feature
 *  reached but not usable, while usage data is on. */
export function PageTrialNote({ page, kb }: { page: string; kb: KeyboardInfo | null }) {
  const first = writingFeaturesOf(page).find((f) => f !== "keyboard.settings" && featureReason(kb, f) === "untested") ?? null;
  // With the guide open beside the page, the guide says what is locked
  // and what its step opens; a second note on the page would only repeat it.
  const guideOpen = useGuideOpen();
  useEffect(() => {
    if (first) noteFeatureOff(first, "untested");
  }, [first]);
  if (!first || guideOpen) return null;
  return (
    <div className="mb-5">
      <TrialLockNote feature={first} kb={kb} lightOnly={LIGHT_ONLY.has(page)} />
    </div>
  );
}

// ------------------------------------------------------- Connection page

/** On the Connection page of a keyboard the guide is for: the guide's
 *  state, what is open on a model nobody tried, and the button. */
export function GuideEntry({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const progress = useGuide((s) => s.progress);
  if (kb.facts.guideActs) return <KindEntry kb={kb} />;
  if (!guideOffered(kb)) return null;
  const state = guideState(progress);
  const done = answered(progress);
  const open = kb.trial?.open ?? [];
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2" data-guide-entry={state}>
      <div className="flex min-w-0 flex-1 flex-col">
        <span className="text-[14px] font-medium">{t("guide.title")}</span>
        <span className="text-[13px] text-ink-2">
          {t(state === "new" && isFamily(kb.modelId) ? "guide.state.new.family" : STATE[state], {
            done: done > 0 ? done + 1 : 0,
            count: stepsOf(progress).length + 1,
          })}
        </span>
        {untested(kb) && (
          <span className="text-[13px] text-ink-2" data-guide-open-steps={open.length}>
            {open.length
              ? t("trial.entry.open", { list: open.map((s) => t(UNLOCK_NAME[s])).join(", ") })
              : t("trial.entry.none")}
          </span>
        )}
      </div>
      <button type="button" className="btn-secondary" onClick={() => openGuide()} data-guide-open>
        <FlaskConical size={14} aria-hidden />
        {t(state === "done" ? "guide.share" : "guide.open")}
      </button>
    </div>
  );
}

// ------------------------------------------------------------- the panel

/** The guide beside the page, while it is open, and the note after it. */
export function GuidePanel() {
  const open = useGuide((s) => s.open);
  return (
    <>
      <AnimatePresence>{open && <Panel key="guide" />}</AnimatePresence>
      <ClosedNotice />
      <KindGuidePanel />
    </>
  );
}

function Panel() {
  const t = useT();
  const at = useGuide((s) => s.progress.at);
  const attention = useGuide((s) => s.attention);
  const step = GUIDE_STEPS[at];
  const box = useRef<HTMLElement>(null);
  const [flash, setFlash] = useState(false);
  // "Open the guide" while it is open: its heading takes the focus and the
  // panel lights up for a moment.
  useEffect(() => {
    if (attention === 0) return;
    box.current?.querySelector<HTMLElement>("[data-guide-step]")?.focus();
    setFlash(true);
    const id = window.setTimeout(() => setFlash(false), 900);
    return () => window.clearTimeout(id);
  }, [attention]);
  return (
    <motion.aside
      ref={box}
      className={`guide-pane flex h-full ${GUIDE_WIDTH} shrink-0 flex-col transition-shadow ${flash ? "shadow-[inset_0_0_0_2px_var(--signal)]" : ""}`}
      aria-label={t("guide.title")}
      initial={{ opacity: 0, x: 16 }}
      animate={{ opacity: 1, x: 0 }}
      exit={{ opacity: 0, x: 16 }}
      transition={{ duration: 0.18 }}
      data-guide-panel={at === INTRO ? "intro" : (step ?? "summary")}
    >
      <header className="flex items-center gap-2 px-5 pt-5 pb-2">
        <FlaskConical size={16} className="text-signal" aria-hidden />
        <span className="text-[13px] font-semibold text-ink-2">{t("guide.title")}</span>
      </header>
      <GuideKeyboardLine />
      <ReadOnlyNote />
      {at === INTRO ? <IntroView /> : step ? <StepView key={at} step={step} at={at} /> : <Summary />}
    </motion.aside>
  );
}

/** The keyboard the answers are about, by its name and firmware: each
 *  model keeps its own progress. */
function GuideKeyboardLine() {
  const t = useT();
  const kb = useGuide((s) => s.progress.keyboard);
  if (!kb) return null;
  return (
    <p className="-mt-1 truncate pr-5 pb-2 pl-11 text-[12px] text-ink-3" data-guide-keyboard={kb.modelId}>
      {modelTitle(t, kb.modelId, kb.model)} · {t("conn.firmware")} <span className="num">{kb.firmware}</span>
    </p>
  );
}

/** The keyboard takes no writes now: the steps that save can't work. Says
 *  so plainly, and offers a report. */
function ReadOnlyNote() {
  const t = useT();
  const kb = useActiveKeyboard();
  const openReport = useReport((s) => s.openReport);
  const ro = kb ? aaStatusOf(kb)?.readOnly : null;
  if (!kb || !ro) return null;
  const reasons =
    ro.kind === "not-sane"
      ? ro.reasons
      : ro.kind === "no-backup"
        ? [ro.error]
        : ro.kind === "unproven"
          ? [`last save to profile ${ro.profile + 1} not compared`]
          : ro.kind === "notes-damaged"
            ? ["Keymotion's own notes can't be read"]
            : [`magnetic settings of ${ro.keys} keys changed after a save`];
  return (
    <div className="mx-5 mb-2 flex flex-col gap-2 rounded-lg bg-warn/12 p-3 text-[13px]" role="status" data-guide-read-only>
      <span className="flex items-start gap-2">
        <TriangleAlert size={15} className="mt-0.5 shrink-0 text-warn" aria-hidden />
        {t("guide.readOnly")}
      </span>
      <button
        type="button"
        className="btn-secondary btn-sm self-start"
        onClick={() =>
          openReport({
            kind: "bug",
            title: `[Problem] ${kb.modelName} firmware ${kb.firmware ?? "?"}: the test guide can't save`,
            context: `Keymotion writes nothing to the keyboard (${ro.kind}):\n${reasons.map((r) => `- ${r}`).join("\n") || "(no reason given)"}`,
          })
        }
        data-guide-report
      >
        <MessageSquareWarning size={14} aria-hidden />
        {t("report.settings.problem")}
      </button>
    </div>
  );
}

/** The step counter and bar: what will happen, then every step. */
function Progress({ at }: { at: number }) {
  const t = useT();
  const progress = useGuide((s) => s.progress);
  const steps = stepsOf(progress);
  const n = screenNumber(at, steps);
  return (
    <>
      <ol className="mb-3 flex gap-1" aria-hidden>
        {Array.from({ length: steps.length + 1 }, (_, i) => {
          const step = steps[i - 1];
          const r = step ? progress.results[step] : undefined;
          const past = i + 1 < n;
          const color =
            i + 1 === n
              ? "bg-signal"
              : r === "failed"
                ? "bg-danger"
                : r === "worked" || (past && !step)
                  ? "bg-ok"
                  : r === "skipped"
                    ? "bg-ink-3"
                    : "bg-[var(--line-strong)]";
          return <li key={i} className={`h-1 flex-1 rounded-full ${color}`} />;
        })}
      </ol>
      <p className="text-[12px] text-ink-3" data-guide-count={n}>
        {t("guide.step", { n, count: steps.length + 1 })}
      </p>
    </>
  );
}

function Footer({ at, onNext, last }: { at: number; onNext: () => void; last?: boolean }) {
  const t = useT();
  const progress = useGuide((s) => s.progress);
  return (
    <footer className="flex items-center justify-between gap-2 border-t border-line px-5 py-3">
      <button type="button" className="btn-subtle" onClick={() => closeGuide(true)} data-guide-cancel>
        {t("guide.cancel")}
      </button>
      <div className="flex gap-2">
        {at > INTRO && (
          <button type="button" className="btn-secondary" onClick={() => showStep(before(progress, at))} data-guide-back>
            {t("guide.back")}
          </button>
        )}
        <button type="button" className="btn-primary" onClick={onNext} data-guide-next>
          {t(at === INTRO ? "guide.begin" : last ? "guide.finish" : "guide.next")}
        </button>
      </div>
    </footer>
  );
}

/** The guide changes nothing of its keys: a keyboard without a model file.
 *  No backup is put back on it either. */
const keepsKeys = (kb: KeyboardInfo | null) => !!kb && isFamily(kb.modelId);

/** What will happen, before the backup (Konu 4.3, 1). */
function IntroView() {
  const t = useT();
  const kb = useActiveKeyboard();
  const family = !!kb && isFamily(kb.modelId);
  const lightsOnly = keepsKeys(kb);
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    title.current?.focus({ preventScroll: true });
  }, []);
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">
        <Progress at={INTRO} />
        <h2 ref={title} tabIndex={-1} className="mt-1 text-[16px] font-semibold outline-none" data-guide-step="intro">
          {t("guide.intro.title")}
        </h2>
        <p className="mt-1.5 text-[13.5px] leading-relaxed text-ink-2">{t(family ? "guide.intro.family" : untested(kb) ? "guide.intro.c" : "guide.intro.b")}</p>
        <p className="mt-2 text-[13.5px] leading-relaxed text-ink-2">{t(lightsOnly ? "guide.intro.undo.family" : "guide.intro.undo")}</p>
      </div>
      <Footer at={INTRO} onNext={() => showStep(0)} />
    </>
  );
}

/** Under the key step: once an assignment is saved, which key to press, and
 *  what arrived when it was. The page can't show that a key works; a user
 *  who presses it and sees nothing happen can't tell either. */
function KeyTry() {
  const t = useT();
  const kb = useActiveKeyboard();
  const saved = useKeymap((s) => s.saved);
  const seen = useGuide((s) => s.progress.pressed === true);
  // What the keyboard had when the step came up.
  const [before] = useState(saved);
  const [came, setCame] = useState<ReturnType<typeof keyCame>>(null);
  const keys = kb?.geometry?.keys;
  const tries = useMemo(() => keysToTry(before, saved, keys ?? []), [before, saved, keys]);
  useEffect(() => {
    if (!tries.length) return;
    const onKey = (e: KeyboardEvent) => {
      const hid = hidFromCode(e.code);
      if (hid === undefined || e.repeat) return;
      const c = keyCame(tries, hid);
      if (!c) return;
      setCame(c);
      if (c.kind === "new") markPressed();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [tries]);
  const name = (hid: number) => keys?.find((k) => k.hid === hid)?.label || codeFromHid(hid) || "?";
  if (seen) {
    return (
      <p className="mt-2.5 flex items-start gap-1.5 text-[13px] text-ok" role="status" data-guide-key="seen">
        <Check size={15} strokeWidth={2.5} className="mt-0.5 shrink-0" aria-hidden />
        <span>{came?.kind === "new" ? t("guide.try.came", { key: name(came.key.gets) }) : t("guide.try.seen")}</span>
      </p>
    );
  }
  const ask = tries[tries.length - 1];
  if (!ask) return null;
  const fn = ask.layer === "fn";
  return (
    <div className="mt-2.5 rounded-lg bg-signal/10 p-3 text-[13px]" role="status" data-guide-key={came ? "own" : "ask"}>
      <p>{t(fn ? "guide.try.pressFn" : "guide.try.press", { key: name(ask.own) })}</p>
      {came?.kind === "own" && (
        <p className="mt-1 text-ink-2">{t(came.key.layer === "fn" ? "guide.try.ownFn" : "guide.try.own", { key: name(came.key.own) })}</p>
      )}
    </div>
  );
}

/** The last step: Keymotion sets the keyboard's shortest sleep time, or,
 *  where its maker's program has none, the slowest key response; the user
 *  tells what they saw, and what was there goes back. The sleep time shows
 *  over the radio only, so the keyboard leaves the cable meanwhile. */
function SettingsStep({ answered }: { answered: boolean }) {
  const t = useT();
  const kb = useActiveKeyboard();
  const tried = useGuide(settingsTryOf);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  const [record, setRecord] = useState<KeyboardSettingsState | null>(null);
  const onCable = kb?.connection === "usb" && !!kb.settings;
  // What an "AA" keyboard says it holds, and what the guide sets there.
  const held = (onCable && kb.settings?.held) || null;
  const guide = (onCable && kb.settings?.guide) || null;
  const recordId = onCable && !held ? kb.recordId : null;
  const state = onCable ? (kb.trial?.settings ?? null) : null;
  useEffect(() => {
    if (!recordId) return;
    let live = true;
    getKeyboardSettings(recordId).then(
      (r) => live && setRecord(r),
      (e) => console.error(e),
    );
    return () => {
      live = false;
    };
  }, [recordId, state]);
  // Over: another try starts from the beginning.
  const over = state === "back" || state === "default" || state === "other";
  useEffect(() => {
    if (over) useGuide.setState({ settingsTry: null });
  }, [over]);
  const sleep = (onCable && kb.settings?.sleep) || [];
  const minutes = sleep.length ? (guide?.sleep ?? sleep[1] ?? null) : null;
  const level = guide?.responseLevel ?? 5;
  const value = minutes === null ? String(level) : sleepText(t, minutes);
  const words = typesWords(kb?.geometry?.keys);
  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      await trySettings({ minutes, level, read: held !== null });
    } catch (e) {
      setError(inlineError(e, t));
    } finally {
      setBusy(false);
    }
  };
  const p = "mt-1.5 text-[13.5px] leading-relaxed text-ink-2";
  const waiting = state === "waiting" && (
    <p className="mt-2.5 text-[13px] text-warn" role="status" data-guide-settings-waiting>
      {t("kbset.waiting")}
    </p>
  );
  // A change was cut off: that comes first.
  if (kb?.connection === "usb" && kb.settingsCut?.fits) {
    return (
      <div className="mt-2.5" data-guide-settings="cut">
        <SettingsCutOff cut={kb.settingsCut} />
      </div>
    );
  }
  // Written, and nothing put back yet: what to look for.
  if (tried && (!onCable || state === "set" || state === "waiting")) {
    const response = tried.read ? "guide.s.response.body" : "guide.s.response.confirmed";
    const asked = tried.minutes === null ? response : tried.minutes === 2 ? "guide.s.sleep.body.2" : "guide.s.sleep.body";
    return (
      <>
        <p className={p} data-guide-settings="set">
          {t(asked, { level: tried.level })}
          {tried.minutes === null && ` ${t(words ? "guide.s.response.words" : "guide.s.response.keys")}`}
        </p>
        {answered && !onCable && (
          <p className="mt-2.5 text-[13px] text-ink-2" role="status" data-guide-settings-cable>
            {t("guide.s.settings.cable")}
          </p>
        )}
        {waiting}
      </>
    );
  }
  // An "AA" keyboard that was read, and holds something not known here.
  if (kb?.connection === "usb" && kb.facts.reportsSettings && kb.aaStatus && !kb.settings) {
    return (
      <p className={p} data-guide-settings="unread">
        {t("guide.s.settings.unread")}
      </p>
    );
  }
  const makers = kb?.settings?.usual;
  const usual = { min: sleepText(t, makers?.sleep ?? 0), level: makers?.responseLevel ?? 2 };
  // A record from a backup file says nothing about this keyboard.
  const unknown = !held && record !== null && record.source !== "written";
  return (
    <>
      {state === "other" && answered && (
        <p className={p} role="status" data-guide-settings="other">
          {t("guide.s.settings.other")}
        </p>
      )}
      {over && state !== "other" && answered && (
        <p className="mt-2.5 flex items-start gap-1.5 text-[13px] text-ok" role="status" data-guide-settings={state}>
          <Check size={15} strokeWidth={2.5} className="mt-0.5 shrink-0" aria-hidden />
          <span>
            {state === "back"
              ? t(sleep.length ? "guide.s.sleep.back" : "guide.s.response.back")
              : t(sleep.length ? "guide.s.settings.default" : "guide.s.settings.default.response", usual)}
          </span>
        </p>
      )}
      {onCable && !(over && answered) && (
        <>
          <p className={p} data-guide-settings-before>
            {t(minutes !== null ? "guide.s.settings.before.sleep" : words ? "guide.s.settings.before.response" : "guide.s.settings.before.keys", { min: value, level })}
            {(record || held) && ` ${unknown ? t(sleep.length ? "guide.s.settings.unknown" : "guide.s.settings.unknown.response", usual) : t("guide.s.settings.known")}`}
          </p>
          {!held && (
            <p className={p} data-guide-settings-together>
              {t(sleep.length ? "kbset.together" : "kbset.together.response")}
            </p>
          )}
          {sleep.length > 0 && <p className={p}>{t("guide.s.settings.same")}</p>}
          {waiting}
        </>
      )}
      {onCable && (
        <button type="button" className="btn-secondary btn-sm mt-3" disabled={busy} onClick={() => void start()} data-guide-settings-start>
          {busy ? t("kbset.saving") : t("guide.s.settings.set", { value })}
        </button>
      )}
      {error && <ErrorText className="mt-2 text-[13px] text-danger" error={error} />}
    </>
  );
}

function StepView({ step, at }: { step: GuideStep; at: number }) {
  const t = useT();
  const progress = useGuide((s) => s.progress);
  const backupFile = useGuide((s) => s.backupFile);
  const kb = useActiveKeyboard();
  // Keyed by the step: its error starts empty.
  const [error, setError] = useState<MessageKey | null>(null);
  const [saving, setSaving] = useState<"no" | "busy" | "failed">("no");
  const title = useRef<HTMLHeadingElement>(null);
  // Each step's title takes the focus (read out).
  useEffect(() => {
    title.current?.focus({ preventScroll: true });
  }, []);
  const result = progress.results[step] ?? null;
  const how = progress.how[step];
  const go = GUIDE_GO[step];
  const facts = checkFacts(kb);
  // Without a model file there is no backup to take or to speak of.
  const family = !!kb && isFamily(kb.modelId);
  const checkKey = GUIDE_CHECK[step] !== null && !(family && step === "prepare") ? CHECKED[step] : undefined;
  const ticked = checkKey !== undefined && checkShown(progress, step, facts);
  const last = after(progress, at) === SUMMARY;
  const prepare = step === "prepare";
  const own = step === "settings";
  // The extra effects of its maker's program.
  const more = kb?.moreEffects ?? [];
  const done = useGuide((s) => s.done);
  const errored = useGuide((s) => s.errored);
  const seen = done ?? errored;
  const ready = mayHaveWorked(step, seen, result);
  // "Didn't work" on something that was only chosen: no answer yet.
  const [asked, setAsked] = useState<"no" | "asked" | "nothing">("no");
  const unsaved = asked !== "no" && onlyChosen(step, seen);
  // Whether that page's save button has something to save.
  const toSave = useLighting((s) => {
    if (step === "perKey") return lightToSave(s, step, more);
    return (step === "effect" || step === "moreEffects") && !!kb?.effects.includes(s.effect.mode) && lightToSave(s, step, more);
  });
  const choose = (r: GuideResult, h?: FailedHow) => {
    setError(null);
    if (r === "failed" && onlyChosen(step, seen, h)) {
      if (!unsaved && toSave) pointAtSave(step);
      setAsked(h ? "nothing" : "asked");
      return;
    }
    setAsked("no");
    answerStep(step, r, h);
  };
  const shownHow = unsaved ? (asked === "nothing" ? "nothing" : undefined) : how;
  // Nothing can have worked before it was tried, nor after "Didn't work"
  // until it is tried again.
  const tried = useGuide(settingsTryOf) !== null || result === "worked";
  const backups = !!kb?.facts.backups;
  // Small keyboards have no Esc or F12 to try things on.
  const key = guideKey(step, kb?.geometry?.keys);
  const body = () => {
    // `SettingsStep` has words of its own.
    if (step === "settings") return null;
    if (prepare && family) return t("guide.s.prepare.body.family");
    if (prepare && !backups) return t("guide.s.prepare.body.file");
    if (step === "effect" && kb?.oneColor) return t("guide.s.effect.body.oneColor");
    if (key === "caps") return t("guide.s.keymap.body.small");
    if (key) return t(step === "perKey" ? "guide.s.perKey.body.key" : "guide.s.keymap.body.key", { key });
    return t(BODY[step], { list: more.map((e) => t(`fx.${e}` as MessageKey)).join(", ") });
  };
  const lightsOnly = keepsKeys(kb);
  const next = () => {
    if (prepare) {
      if (nextAt(progress, ticked || family) === null) {
        setError("guide.backup.first");
        return;
      }
      answerStep("prepare", "worked");
      beginSteps();
      showStep(afterBackup(progress, at));
      return;
    }
    const to = nextAt(progress);
    if (unsaved || to === null) setError("guide.pick");
    else if (result === "failed" && !how) setError("guide.how.pick");
    else showStep(to);
  };
  const backUp = async () => {
    setSaving("busy");
    try {
      await saveGuideBackup();
      setSaving("no");
      setError(null);
    } catch (e) {
      console.error(e);
      setSaving("failed");
    }
  };
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">
        <Progress at={at} />
        <h2 ref={title} tabIndex={-1} className="mt-1 text-[16px] font-semibold outline-none" data-guide-step={step}>
          {t(prepare && family ? "guide.s.prepare.title.family" : TITLE[step])}
        </h2>
        {unlocks(step) && (
          <p className="mt-1 text-[12.5px] text-signal" data-guide-hint>
            {OWN_STEPS.includes(step) || untested(kb) ? t("guide.hint.c", { what: t(UNLOCK_NAME[step]) }) : t("guide.hint.b")}
          </p>
        )}
        {step === "settings" ? (
          <SettingsStep answered={result !== null} />
        ) : (
          <p className="mt-1.5 text-[13.5px] leading-relaxed text-ink-2">{body()}</p>
        )}
        {ticked && checkKey && (
          <p className="mt-2.5 flex items-start gap-1.5 text-[13px] text-ok" data-guide-check={step}>
            <Check size={15} strokeWidth={2.5} className="mt-0.5 shrink-0" aria-hidden />
            <span>{prepare ? t(checkKey) : t("guide.checked", { what: t(checkKey) })}</span>
          </p>
        )}
        {step === "keymap" && <KeyTry />}
        {prepare && !backups && !family && !ticked && (
          <div className="mt-3 flex flex-col gap-1.5">
            <button type="button" className="btn-secondary btn-sm self-start" disabled={saving === "busy"} onClick={backUp} data-guide-backup>
              {t("guide.backup.save")}
            </button>
            {saving === "failed" && (
              <p role="alert" className="text-[13px] text-danger">
                {t("guide.backup.failed")}
              </p>
            )}
          </div>
        )}
        {prepare && !backups && backupFile && (
          <p className="mt-1 text-[12px] text-ink-3" data-guide-backup-file>
            {t("guide.backup.where", { file: backupFile })}
          </p>
        )}
        {go && (
          <div className="mt-3.5 flex flex-wrap items-center gap-x-3 gap-y-1">
            <button type="button" className="btn-secondary btn-sm" onClick={() => goThere(go)} data-guide-go>
              {t("guide.go")}
              <ArrowRight size={14} aria-hidden />
            </button>
            <span className="text-[12px] text-ink-3">{goLabel(t, go)}</span>
          </div>
        )}
        {!prepare && (
          <>
            <p id="guide-result" className="mt-5 mb-1.5 text-[13px] text-ink-2">
              {t("guide.result")}
            </p>
            <div role="radiogroup" aria-labelledby="guide-result" className="seg">
              {RESULTS.map((r) => (
                <button
                  key={r}
                  type="button"
                  role="radio"
                  aria-checked={unsaved ? r === "failed" : result === r}
                  disabled={(own && !tried && r !== "skipped") || (r === "worked" && !ready)}
                  aria-describedby={r === "worked" && !ready ? "guide-first" : undefined}
                  onClick={() => choose(r, r === "failed" ? how : undefined)}
                  data-guide-result={r}
                >
                  {t(RESULT[r])}
                </button>
              ))}
            </div>
            {(!ready || unsaved) && unlocks(step) && (
              <p
                id="guide-first"
                role="status"
                className={`mt-1.5 text-[12.5px] ${unsaved ? "text-warn" : "text-ink-2"}`}
                data-guide-first={step}
                data-guide-unsaved={unsaved ? "" : undefined}
              >
                {t(unsaved ? (toSave ? "guide.unsaved" : "guide.unsaved.same") : savedBefore(progress, step) ? "guide.first.again" : FIRST[step])}
              </p>
            )}
            {errored === step && !result && (
              <p role="status" className="mt-1.5 text-[12.5px] text-ink-2" data-guide-save-error>
                {t("guide.saveError")}
              </p>
            )}
            {(result === "failed" || unsaved) && (
              <div className="mt-3" data-guide-how-group>
                <p id="guide-how" className="mb-1.5 text-[13px] text-ink-2">
                  {t("guide.how")}
                </p>
                <div role="radiogroup" aria-labelledby="guide-how" className="flex flex-wrap gap-1.5">
                  {FAILED_HOW.map((h) => (
                    <button
                      key={h}
                      type="button"
                      role="radio"
                      aria-checked={shownHow === h}
                      className={`btn-sm ${shownHow === h ? "btn-primary" : "btn-secondary"}`}
                      onClick={() => choose("failed", h)}
                      data-guide-how={h}
                    >
                      {t(HOW[h])}
                    </button>
                  ))}
                </div>
                {restoreAfter(shownHow) && !own && (
                  <div className="mt-3 flex flex-col gap-2 rounded-lg bg-warn/12 p-3 text-[13px]" role="status" data-guide-restore-offer>
                    <span className="flex items-start gap-2">
                      <TriangleAlert size={15} className="mt-0.5 shrink-0 text-warn" aria-hidden />
                      {t(lightsOnly ? "guide.restore.offer.family" : backups ? "guide.restore.offer" : "guide.restore.offer.file")}
                    </span>
                    {!lightsOnly && (
                      <button
                        type="button"
                        className="btn-primary btn-sm self-start"
                        onClick={() => (backups ? restoreFromGuide() : useApp.getState().setPage("settings"))}
                        data-guide-restore
                      >
                        {t(backups ? "guide.restore.go" : "guide.restore.goSettings")}
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
            <textarea
              rows={2}
              maxLength={NOTE_MAX}
              value={progress.notes[step] ?? ""}
              onChange={(e) => noteStep(step, e.target.value)}
              placeholder={t("guide.note.placeholder")}
              aria-label={t("guide.note")}
              className="mt-3 w-full resize-none rounded-lg border border-line bg-bg-raise px-3 py-2 text-[13px]"
              data-guide-note
            />
          </>
        )}
        {error && (
          <p role="alert" className="mt-1.5 text-[13px] text-danger" data-guide-error>
            {t(error)}
          </p>
        )}
      </div>
      <Footer at={at} onNext={next} last={last} />
    </>
  );
}

/** After the last step: what opened and what stays locked, and "Send
 *  results", which opens the report window with the text filled in. */
function Summary() {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const progress = useGuide((s) => s.progress);
  const kb = useActiveKeyboard();
  const openReport = useReport((s) => s.openReport);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    title.current?.focus({ preventScroll: true });
  }, []);
  const c = untested(kb);
  const steps = stepsOf(progress);
  const ways = UNLOCK_STEPS.filter((s) => steps.includes(s));
  const opened = ways.filter((s) => progress.results[s] === "worked");
  const closed = ways.filter((s) => progress.results[s] !== "worked");
  const bad = failedSteps(progress);
  const { model, firmware } = sharedKeyboard(progress, kb?.modelName ?? "unknown keyboard", kb?.firmware ?? null);

  const send = async () => {
    setBusy(true);
    setFailed(false);
    try {
      const report = await getDiagnostics(locale);
      const facts = checkFacts(kb);
      const checks = Object.fromEntries(steps.map((s) => [s, checkShown(progress, s, facts)]));
      const text = sharedText({ model, firmware, progress, checks, report, trial: kb?.trial ?? null });
      openReport({
        kind: "bug",
        reportKind: "guide",
        title: `[Keyboard] ${firmware ? `${model} firmware ${firmware}` : model} — test guide`,
        context: text,
        model,
        // Of the keyboard the answers are about, if it is still there.
        fingerprint: kb?.modelId === progress.keyboard?.modelId ? kb?.trial?.fingerprint : undefined,
        // Only a report that was really sent counts as shared.
        onSent: markShared,
      });
    } catch (e) {
      console.error(e);
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">
        <h2 ref={title} tabIndex={-1} className="text-[16px] font-semibold outline-none" data-guide-step="summary">
          {t("guide.done.title")}
        </h2>
        {c ? (
          <div className="mt-2 flex flex-col gap-1.5 text-[13.5px]" data-guide-summary-locks>
            <p>
              <span className="text-ok">{t("guide.done.opened")}</span>{" "}
              {opened.length ? opened.map((s) => t(UNLOCK_NAME[s])).join(", ") : t("guide.done.none")}
            </p>
            <p className="text-ink-2">
              <span className="text-ink-3">{t("guide.done.locked")}</span>{" "}
              {closed.length
                ? closed.map((s) => `${t(UNLOCK_NAME[s])} (${t(progress.results[s] === "failed" ? "guide.done.didnt" : "guide.done.skipped")})`).join(", ")
                : t("guide.done.none")}
            </p>
          </div>
        ) : (
          <p className="mt-1 text-[13.5px] text-ink-2">{bad > 0 ? t("guide.done.failed", { count: bad }) : t("guide.done.ok")}</p>
        )}
        <ol className="mt-3 flex flex-col text-[13px]" data-guide-results>
          {steps.filter((s) => s !== "prepare").map((s) => {
            const r = progress.results[s];
            return (
              <li key={s} className="flex items-center justify-between gap-3 border-t border-line py-1.5 first:border-t-0">
                <span className="min-w-0">{t(TITLE[s])}</span>
                <span className={`shrink-0 ${r === "failed" ? "text-danger" : r === "worked" ? "text-ok" : "text-ink-3"}`}>
                  {r ? t(r === "skipped" ? "guide.r.skippedPast" : RESULT[r]) : "—"}
                </span>
              </li>
            );
          })}
        </ol>
        <p className="mt-4 text-[13px] text-ink-2">{t("guide.done.why")}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          <button type="button" className="btn-primary" disabled={busy} onClick={send} data-guide-send>
            <Send size={14} aria-hidden />
            {t("guide.share")}
          </button>
        </div>
        {failed && (
          <p role="alert" className="mt-2 text-[13px] text-danger" data-guide-text-failed>
            {t("guide.text.failed")}
          </p>
        )}
      </div>
      <footer className="flex items-center justify-between gap-2 border-t border-line px-5 py-3">
        <button type="button" className="btn-secondary" onClick={() => showStep(before(progress, SUMMARY))} data-guide-back>
          {t("guide.back")}
        </button>
        <button type="button" className="btn-primary" onClick={() => closeGuide(false)} data-guide-close>
          {t("report.close")}
        </button>
      </footer>
    </>
  );
}

/** After the guide closes: "finished" with what opened, or, after Cancel,
 *  what stays open and where the backup is; for a few seconds. */
function ClosedNotice() {
  const t = useT();
  const shown = useGuide((s) => s.closedNotice);
  const kb = useActiveKeyboard();
  useEffect(() => {
    if (!shown) return;
    const id = window.setTimeout(() => useGuide.setState({ closedNotice: null }), 9000);
    return () => window.clearTimeout(id);
  }, [shown]);
  let text = "";
  if (shown) {
    const n = shown.opened;
    const where = !!kb?.facts.backups;
    if (shown.kind === "done") text = untested(kb) && n > 0 ? t("guide.closed.done.c", { count: n }) : t("guide.closed.done");
    else if (kb && isFamily(kb.modelId) && n > 0) text = t("guide.closed.cut.open.family");
    else if (untested(kb) && n > 0) text = t(where ? "guide.closed.cut.open" : "guide.closed.cut.open.file", { count: n });
    else text = t(where ? "guide.closed.cut" : "guide.closed.cut.file");
  }
  return (
    <AnimatePresence>
      {shown && (
        <motion.div
          initial={{ opacity: 0, y: 12 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: 12 }}
          className="flyout fixed right-6 bottom-24 z-40 flex w-[340px] items-start gap-2 p-4"
          role="status"
          data-guide-closed={shown.kind}
        >
          {shown.kind === "done" ? (
            <Check size={14} className="mt-0.5 shrink-0 text-ok" aria-hidden />
          ) : (
            <FlaskConical size={14} className="mt-0.5 shrink-0 text-signal" aria-hidden />
          )}
          <p className="flex-1 text-[13px]">{text}</p>
          <button
            type="button"
            onClick={() => useGuide.setState({ closedNotice: null })}
            aria-label={t("report.close")}
            className="btn-subtle btn-sm !px-2"
          >
            <X size={14} />
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
