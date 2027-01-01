// The report window (plan Konu 2.2): four steps, each with Cancel.
//   1 What happened (the user's words; a keyboard request: its name, what
//     they'd use, "tell me when it's supported"). Where only the user can
//     say which keyboard it is, Next waits for the model
//   2 Everything that will be sent, in full; "Add the app's recent records"
//   3 Where the reply goes: in Keymotion, which can look for it when the
//     computer starts, and by e-mail if they want
//   4 Sent (or why not, with Try again / Copy / Open on GitHub)
// What the device reads is filled in by itself and can't be edited; our
// guesses come filled in and can be changed; only the user's own words are
// asked, and none of them is required but that model.

import { ArrowUpRight, Check, CircleCheck, Copy, Loader2, MessageSquareWarning, X } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { BackgroundSettings } from "../bindings/BackgroundSettings";
import type { ReportDraft } from "../bindings/ReportDraft";
import { withLook } from "../lib/background";
import { copyText } from "../lib/diagnostics";
import { errorRule } from "../lib/errorRules";
import { inlineError, type InlineError } from "../lib/errors";
import { ASKS_FOR_MISTAKES, useT, type MessageKey } from "../lib/i18n";
import { getBackground, getDiagnostics, openIssue, setBackground, unsupportedReport } from "../lib/ipc";
import { reportFailure, sendReport, useReport, type ReportRequest } from "../lib/report";
import { PAGE_IDS, useActiveKeyboard, useApp, type PageId } from "../lib/store";
import { ErrorText } from "./ErrorText";

const OFTEN = ["once", "sometimes", "always"] as const;
const WANTS = ["lighting", "screen", "keymap", "macros"] as const;
type Step = 1 | 2 | 3 | 4;
const FIELD = "w-full rounded-lg border border-line bg-bg-raise px-3 text-[13px] aria-[invalid=true]:border-danger";
type Sending = { state: "idle" } | { state: "busy" } | { state: "sent" } | { state: "failed"; error: string };

/** The app's recent log lines are the last part of the diagnostics text. */
export function withoutLogs(text: string): string {
  return text.replace(/\n+Last \d+ log lines[\s\S]*$/, "\n");
}

export function reportKind(r: ReportRequest): ReportDraft["kind"] {
  if (r.reportKind) return r.reportKind;
  return r.kind === "keyboard" ? "unsupported" : "problem";
}

export function ReportDialog({ request, onClose }: { request: ReportRequest; onClose: () => void }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const currentPage = useApp((s) => s.page);
  const keyboard = request.kind === "keyboard";
  // The details are the keyboard's own; otherwise the app's, with its
  // recent records.
  const about = keyboard && !!request.keyboardId;
  // The test guide's results and a new firmware's details already say what
  // they are: step 1 only asks for anything to add.
  const simple = !keyboard && (request.reportKind === "guide" || request.reportKind === "firmware");
  const [step, setStep] = useState<Step>(1);
  // Step 1.
  const [what, setWhat] = useState("");
  const [page, setPage] = useState<PageId | "other">(currentPage);
  const [often, setOften] = useState<(typeof OFTEN)[number] | null>(null);
  const [model, setModel] = useState(request.model ?? "");
  const noModel = !!request.askModel && !model.trim();
  // The connected keyboard, so a report from Settings still says which one
  // (the issue's title and grouping use it).
  const active = useActiveKeyboard();
  const [wants, setWants] = useState<Set<(typeof WANTS)[number]>>(new Set());
  const [notify, setNotify] = useState(true);
  // Step 2.
  const [diag, setDiag] = useState<string | null>(null);
  const [diagFailed, setDiagFailed] = useState(false);
  const [logs, setLogs] = useState(true);
  const [copied, setCopied] = useState<"no" | "copied" | "opened" | "failed">("no");
  // Step 3.
  const [email, setEmail] = useState("");
  const [emailError, setEmailError] = useState(false);
  // The look for new messages at sign-in: offered only where it would do
  // something, and turned on once the report is sent.
  const [lookOn, setLookOn] = useState<BackgroundSettings | null>(null);
  const [look, setLook] = useState(false);
  const [lookError, setLookError] = useState<InlineError | null>(null);
  // Step 4.
  const [sending, setSending] = useState<Sending>({ state: "idle" });
  const next = useRef<HTMLButtonElement>(null);
  const result = useRef<HTMLDivElement>(null);
  const emailField = useRef<HTMLInputElement>(null);
  // Something the user wrote or picked: Escape doesn't throw it away (Cancel
  // and the x still do).
  const dirty =
    step < 4 &&
    (what.trim() !== "" || email.trim() !== "" || wants.size > 0 || (keyboard && model.trim() !== (request.model ?? "").trim()));

  useEffect(() => {
    getBackground().then((s) => setLookOn(withLook(s)), console.error);
  }, []);
  useEffect(() => {
    let gone = false;
    const load = keyboard && request.keyboardId ? unsupportedReport(request.keyboardId) : getDiagnostics(locale, request.context);
    load.then(
      (v) => !gone && setDiag(v),
      (e) => {
        console.error(e);
        if (!gone) setDiagFailed(true);
      },
    );
    return () => {
      gone = true;
    };
  }, [keyboard, request.keyboardId, request.context, locale]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // A dialog over this one (a safety question) takes its own Escape.
      if (e.key === "Escape" && !dirty && !document.querySelector('[role="alertdialog"]')) {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, sending.state, dirty]);

  // The text sent, in English like the rest of the report (we read it).
  const head = useMemo(() => {
    const lines: string[] = [];
    if (keyboard) {
      if (model.trim()) lines.push(`Keyboard name (from the user): ${model.trim()}`);
      if (wants.size) lines.push(`Would use: ${[...wants].join(", ")}`);
      lines.push(`Tell me when it's supported: ${notify ? "yes" : "no"}`);
    } else if (!simple) {
      lines.push(`What they were doing: ${page === "other" ? "something else" : `the ${page} page`}`);
      if (often) lines.push(`How often: ${often}`);
    }
    if (what.trim()) lines.push("", "In their words:", what.trim());
    return lines.join("\n");
  }, [keyboard, simple, model, wants, notify, page, often, what]);
  // Without the details (they couldn't be read) the user's own answers still go.
  const details = diagFailed ? "(Keymotion couldn't read its details for this report.)" : diag;
  const body = details === null ? null : `${head}\n\n${about || logs || diagFailed ? details : withoutLogs(details)}`.trim();

  // Next keeps focus from step to step (the step's name is said, below);
  // on step 4 Next is gone and the result takes it.
  const goTo = (s: Step) => {
    setStep(s);
    window.setTimeout(() => (s === 4 ? result.current : next.current)?.focus(), 0);
  };
  const forward = () => {
    if (step === 3) {
      const e = email.trim();
      if (e && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(e)) {
        setEmailError(true);
        emailField.current?.focus();
        return;
      }
      void send();
      return;
    }
    goTo((step + 1) as Step);
  };
  const send = async () => {
    if (body === null) return;
    goTo(4);
    setSending({ state: "busy" });
    const draft: ReportDraft = {
      kind: reportKind(request),
      body,
      model: (keyboard ? model.trim() : (request.model ?? active?.modelName)) || undefined,
      firmware: (!keyboard && active?.firmware) || undefined,
      errorKey: request.context && !keyboard && reportKind(request) !== "guide" ? errorRule(request.context).key : undefined,
      fingerprint: request.fingerprint,
      email: email.trim() || undefined,
      notifySupported: keyboard && notify,
    };
    try {
      await sendReport(draft, locale);
      setSending({ state: "sent" });
      request.onSent?.();
    } catch (e) {
      setSending({ state: "failed", error: e instanceof Error ? e.message : String(e) });
      return;
    }
    if (!look || !lookOn) return;
    setBackground(lookOn).then(
      () => setLookOn(null),
      (e) => setLookError(inlineError(e, t)),
    );
  };
  const fallback = async (how: "copied" | "opened") => {
    if (body === null) return;
    try {
      await copyText(body);
      const named = model.trim();
      if (how === "opened") await openIssue(request.kind, request.askModel ? `[Keyboard] ${named}` : request.title, request.askModel ? named : request.model);
      setCopied(how);
    } catch (e) {
      console.error(e);
      setCopied("failed");
    }
  };
  const restart = () => {
    setCopied("no");
    setWhat("");
    setOften(null);
    setEmail("");
    setLookError(null);
    setSending({ state: "idle" });
    goTo(1);
  };

  const steps: MessageKey[] = ["report.step.what", "report.step.text", "report.step.reply", "report.step.send"];
  const chip = (on: boolean) =>
    `rounded-md border px-2.5 py-1 text-[12.5px] transition-colors ${on ? "border-signal/60 bg-signal/15 text-signal" : "border-line-strong text-ink-2 hover:text-ink"}`;

  return (
    <motion.div
      className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.15 }}
    >
      <motion.div
        role="dialog"
        aria-modal="true"
        aria-labelledby="report-title"
        className="dlg flex max-h-full w-full max-w-[580px] flex-col"
        initial={{ opacity: 0, y: 8, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={{ opacity: 0, y: 4, scale: 0.98 }}
        transition={{ duration: 0.18, ease: "easeOut" }}
        data-report-dialog
        data-step={step}
      >
        <div className="flex min-h-0 flex-col gap-4 overflow-y-auto p-6">
          <div className="flex items-start gap-3">
            <span className="grid h-9 w-9 shrink-0 place-items-center rounded-full bg-signal/15 text-signal">
              <MessageSquareWarning size={17} aria-hidden />
            </span>
            <h2 id="report-title" className="subtitle flex-1 pt-1">
              {t(keyboard ? "report.keyboard.title" : simple ? (request.reportKind === "guide" ? "guide.share" : "catch.send") : "report.title")}
            </h2>
            <button
              type="button"
              onClick={onClose}
              aria-label={t("report.close")}
              className="flex h-8 w-8 items-center justify-center rounded-md text-ink-3 hover:bg-surface-2 hover:text-ink"
            >
              <X size={15} aria-hidden />
            </button>
          </div>
          <ol className="flex flex-wrap gap-1.5" aria-label={t("report.steps")}>
            {steps.map((k, i) => (
              <li
                key={k}
                aria-current={step === i + 1 ? "step" : undefined}
                className={`rounded-md px-2 py-0.5 text-[12px] ${step === i + 1 ? "bg-signal/15 text-signal" : "text-ink-3"}`}
              >
                {i + 1} {t(k)}
              </li>
            ))}
          </ol>
          {/* The step's name, said when it changes (focus stays on Next). */}
          <p className="sr-only" aria-live="polite">
            {`${step} / ${steps.length}: ${t(steps[step - 1] ?? "report.step.what")}`}
          </p>

          {step === 1 && keyboard && (
            <div className="flex flex-col gap-3.5" data-report-step="1">
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t(request.askModel ? "report.kb.model" : "report.kb.name")}
                <input
                  className={`${FIELD} h-9`}
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                  maxLength={100}
                  autoFocus
                  autoComplete="off"
                  aria-required={request.askModel}
                  aria-describedby="report-model-hint"
                  data-report-model
                />
                <span id="report-model-hint" className="text-[12px] text-ink-3">
                  {t(request.askModel ? "report.kb.model.hint" : "report.kb.name.hint")}
                  {/* Why Next is off. */}
                  {noModel && <span className="block text-ink-2">{t("report.kb.model.missing")}</span>}
                </span>
              </label>
              <div className="flex flex-col gap-1.5 text-[13px]">
                {t("report.kb.wants")}
                <div className="flex flex-wrap gap-1.5">
                  {WANTS.map((w) => (
                    <button
                      key={w}
                      type="button"
                      aria-pressed={wants.has(w)}
                      className={chip(wants.has(w))}
                      onClick={() =>
                        setWants((s) => {
                          const n = new Set(s);
                          if (n.has(w)) n.delete(w);
                          else n.add(w);
                          return n;
                        })
                      }
                    >
                      {t(`nav.${w}` as MessageKey)}
                    </button>
                  ))}
                </div>
              </div>
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.what.optional")}
                <textarea className={`${FIELD} min-h-[72px] resize-y py-2`} value={what} onChange={(e) => setWhat(e.target.value)} maxLength={4000} />
              </label>
              <label className="flex cursor-pointer items-center gap-2 text-[13px]">
                <input type="checkbox" checked={notify} onChange={(e) => setNotify(e.target.checked)} />
                {t("report.kb.notify")}
              </label>
            </div>
          )}

          {step === 1 && simple && (
            <div className="flex flex-col gap-3.5" data-report-step="1" data-report-simple={request.reportKind}>
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.more")}
                <textarea
                  className={`${FIELD} min-h-[84px] resize-y py-2`}
                  value={what}
                  onChange={(e) => setWhat(e.target.value)}
                  maxLength={4000}
                  autoFocus
                />
              </label>
            </div>
          )}

          {step === 1 && !keyboard && !simple && (
            <div className="flex flex-col gap-3.5" data-report-step="1">
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.what.optional")}
                <textarea
                  className={`${FIELD} min-h-[84px] resize-y py-2`}
                  value={what}
                  onChange={(e) => setWhat(e.target.value)}
                  placeholder={t("report.what.placeholder")}
                  maxLength={4000}
                  autoFocus
                />
              </label>
              {/* Not under an error: there the report is about that. */}
              {!request.context && ASKS_FOR_MISTAKES.includes(locale) && (
                <p className="text-[12px] text-ink-3">
                  {t("settings.language.fix")}{" "}
                  <button
                    type="button"
                    className="text-signal hover:underline"
                    onClick={() => {
                      // Opened in Settings, it has Settings chosen by itself.
                      const { page: now, beforeSettings } = useApp.getState();
                      useReport.getState().openReport({ kind: "translation", text: what, page: page === "settings" && now === page ? beforeSettings : page });
                    }}
                    data-translation-instead
                  >
                    {t("settings.language.fix.button")}
                  </button>
                </p>
              )}
              <label className="flex flex-col gap-1.5 text-[13px]">
                {t("report.doing")}
                <select className={`${FIELD} h-9`} value={page} onChange={(e) => setPage(e.target.value as PageId | "other")}>
                  {PAGE_IDS.map((p) => (
                    <option key={p} value={p}>
                      {t(`nav.${p}` as MessageKey)}
                    </option>
                  ))}
                  <option value="other">{t("report.doing.other")}</option>
                </select>
              </label>
              <div className="flex flex-col gap-1.5 text-[13px]">
                {t("report.often")}
                <div className="flex flex-wrap gap-1.5">
                  {OFTEN.map((o) => (
                    <button key={o} type="button" aria-pressed={often === o} className={chip(often === o)} onClick={() => setOften(often === o ? null : o)}>
                      {t(`report.often.${o}` as MessageKey)}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )}

          {step === 2 && (
            <div className="flex flex-col gap-2" data-report-step="2">
              <span className="text-[13px]">{t("report.included")}</span>
              {body !== null ? (
                <pre
                  tabIndex={0}
                  aria-label={t("report.included")}
                  className="num max-h-[280px] min-h-[140px] overflow-auto rounded-lg border border-line bg-bg-raise p-3 text-[11.5px] leading-relaxed whitespace-pre-wrap text-ink-2 [overflow-wrap:anywhere]"
                  data-report-text
                >
                  {body}
                </pre>
              ) : (
                <div className="flex min-h-[140px] items-center justify-center rounded-lg border border-line bg-bg-raise text-[12.5px] text-ink-3">
                  {diagFailed ? (
                    <span className="text-danger">{t("report.loadFailed")}</span>
                  ) : (
                    <Loader2 size={16} className="animate-spin" aria-label={t("report.loading")} />
                  )}
                </div>
              )}
              {!about && (
                <label className="flex cursor-pointer items-center gap-2 text-[13px]">
                  <input type="checkbox" checked={logs} onChange={(e) => setLogs(e.target.checked)} />
                  {t("report.logs")}
                </label>
              )}
              <p className="text-[12px] text-ink-3">
                {t("report.cleaned")}{" "}
                <button type="button" className="text-signal hover:underline" onClick={() => fallback("copied")}>
                  {copied === "copied" ? t("report.copied") : t("report.copy")}
                </button>
                {" · "}
                <button type="button" className="text-signal hover:underline" onClick={() => fallback("opened")}>
                  {t("report.github")}
                </button>
              </p>
              {copied === "opened" && <p className="text-[12.5px] text-ink-2">{t("report.opened")}</p>}
              {copied === "failed" && <p className="text-[12.5px] text-danger">{t("report.failed")}</p>}
            </div>
          )}

          {step === 3 && (
            <div className="flex flex-col gap-2" data-report-step="3">
              <p className="text-[14px]">{t("report.reply.inApp")}</p>
              {lookOn && (
                <label className="flex cursor-pointer items-start gap-2.5 rounded-md border border-line px-3 py-2.5" data-report-look>
                  <input type="checkbox" className="mt-[3px]" checked={look} onChange={(e) => setLook(e.target.checked)} />
                  <span className="flex min-w-0 flex-col gap-0.5">
                    <span className="text-[13px] font-semibold">{t("bg.look")}</span>
                    <span className="text-[12.5px] leading-[18px] text-ink-2">{t("report.reply.look.hint")}</span>
                  </span>
                </label>
              )}
              <p id="report-email-label" className="text-[13px] text-ink-2">
                {t("report.reply.email")}
              </p>
              <input
                ref={emailField}
                type="email"
                className={`${FIELD} h-9`}
                value={email}
                placeholder={t("report.reply.placeholder")}
                aria-labelledby="report-email-label"
                aria-describedby={emailError ? "report-email-bad" : undefined}
                aria-invalid={emailError}
                onChange={(e) => {
                  setEmail(e.target.value);
                  setEmailError(false);
                }}
                maxLength={200}
              />
              {emailError && (
                <span id="report-email-bad" className="text-[12.5px] text-danger" role="alert">
                  {t("report.reply.bad")}
                </span>
              )}
            </div>
          )}

          {step === 4 && (
            <div ref={result} tabIndex={-1} className="flex flex-col gap-2 outline-none" data-report-step="4" role="status">
              {sending.state === "busy" && (
                <p className="flex items-center gap-2 text-ink-2">
                  <Loader2 size={15} className="animate-spin" aria-hidden />
                  {t("report.sending")}
                </p>
              )}
              {sending.state === "sent" && (
                <>
                  <p className="flex items-center gap-2 text-[15px] font-semibold">
                    <CircleCheck size={19} className="text-ok" aria-hidden />
                    {t("report.sent")}
                  </p>
                  <p className="text-[13px] text-ink-2">{t("report.sent.body")}</p>
                  {lookError && (
                    <p className="text-[13px] text-danger" role="alert">
                      {t("bg.look")}: <ErrorText error={lookError} onReport={onClose} />
                    </p>
                  )}
                </>
              )}
              {sending.state === "failed" && (
                <>
                  <p className="text-[14px] font-semibold">{t("report.fail.title")}</p>
                  <p className="text-[13px] text-ink-2">{t(reportFailure(sending.error))}</p>
                  <div className="flex flex-wrap gap-2 pt-1">
                    <button type="button" className="btn-secondary" onClick={() => void send()} autoFocus>
                      {t("report.retry")}
                    </button>
                    <button type="button" className="btn-secondary" onClick={() => fallback("copied")}>
                      {copied === "copied" ? <Check size={14} aria-hidden /> : <Copy size={14} aria-hidden />}
                      {t("report.copy")}
                    </button>
                    <button type="button" className="btn-secondary" onClick={() => fallback("opened")}>
                      {t("report.github")}
                      <ArrowUpRight size={14} aria-hidden />
                    </button>
                  </div>
                  {copied === "opened" && <p className="text-[12.5px] text-ink-2">{t("report.opened")}</p>}
                  {copied === "failed" && <p className="text-[12.5px] text-danger">{t("report.failed")}</p>}
                </>
              )}
            </div>
          )}
        </div>

        <div className="dlg-foot !justify-between">
          {step < 4 || sending.state === "busy" ? (
            <button type="button" className="btn-secondary justify-center" onClick={onClose}>
              {t("report.cancel")}
            </button>
          ) : (
            <span />
          )}
          <div className="flex gap-2">
            {step > 1 && step < 4 && (
              <button type="button" className="btn-secondary justify-center" onClick={() => goTo((step - 1) as Step)}>
                {t("report.back")}
              </button>
            )}
            {step < 4 && (
              <button
                ref={next}
                type="button"
                className="btn-primary justify-center"
                onClick={forward}
                disabled={(step === 1 && noModel) || (step === 2 && body === null)}
                data-report-next
              >
                {step === 3 ? t("report.send.worker") : t("report.next")}
              </button>
            )}
            {step === 4 && sending.state === "sent" && (
              <>
                <button type="button" className="btn-secondary justify-center" onClick={restart}>
                  {t("report.again")}
                </button>
                <button type="button" className="btn-primary justify-center" onClick={onClose} autoFocus>
                  {t("report.close")}
                </button>
              </>
            )}
            {step === 4 && sending.state === "failed" && (
              <button type="button" className="btn-secondary justify-center" onClick={onClose}>
                {t("report.close")}
              </button>
            )}
          </div>
        </div>
      </motion.div>
    </motion.div>
  );
}
