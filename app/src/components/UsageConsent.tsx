// Usage data: the first-start question (the EU, EEA, Switzerland, the UK, or
// an unknown region: two equal buttons, nothing counted before "Yes"), the
// one-time card elsewhere (on, with "Turn off sending"), and the rows in
// Settings › About (device number, the switch, what was sent).

import { BarChart3, Check, Copy, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import type { UsageSent } from "../bindings/UsageSent";
import { unplacedError } from "../lib/errors";
import { focusFallback, useFocusOnMount, useHoldPage, useReturnFocus } from "../lib/focus";
import { useT, type MessageKey } from "../lib/i18n";
import { openLink } from "../lib/ipc";
import { docsPage } from "../lib/offline";
import { useApp } from "../lib/store";
import { usageSent, useUsage } from "../lib/usage";
import { Row, secondaryButton } from "./BackupCard";
import { Toggle } from "./controls";
import { ReportRows } from "./MyReports";

function WhatIsSent() {
  const t = useT();
  const locale = useApp((s) => s.locale);
  return (
    <button
      type="button"
      className="text-[13px] text-signal hover:underline"
      onClick={() => openLink(docsPage("about/privacy/", locale)).catch((e) => unplacedError(e, t))}
    >
      {t("usage.what")}
    </button>
  );
}

/** A moment after the window opens: the first screen settles first. */
function useReady(): boolean {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    const id = window.setTimeout(() => setReady(true), 1500);
    return () => window.clearTimeout(id);
  }, []);
  return ready;
}

/** The question (the EU and its neighbours), once; and once more when more is
 *  counted than it said, where "No" keeps what was agreed before. */
export function UsageConsent() {
  const t = useT();
  const { status, load, setChoice, keep } = useUsage();
  const ready = useReady();
  useEffect(() => {
    load().catch(console.error);
  }, [load]);
  const prompt = ready ? status?.prompt : "none";
  // The page goes out of reach only once the question shows, and focus
  // starts on the question itself: neither answer is pre-selected.
  const again = prompt === "askAgain";
  const asks = prompt === "ask" || again;
  useHoldPage(asks);
  useReturnFocus(asks);
  const focusBox = useFocusOnMount<HTMLDivElement>();

  return (
    <>
      <AnimatePresence>
        {asks && (
          <motion.div
            className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.15 }}
            data-usage-ask={again ? "again" : "first"}
          >
            <motion.div
              role="dialog"
              aria-modal="true"
              aria-labelledby="usage-title"
              aria-describedby="usage-body1 usage-body2"
              className="dlg flex w-full max-w-[480px] flex-col outline-none"
              tabIndex={-1}
              ref={focusBox}
              initial={{ opacity: 0, scale: 1.04 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 1.02 }}
              transition={{ duration: 0.18, ease: "easeOut" }}
            >
              <div className="flex flex-col gap-3 p-6">
                <h2 id="usage-title" className="subtitle">
                  {t("usage.ask.title")}
                </h2>
                <p id="usage-body1" className="text-ink-2">
                  {t("usage.ask.body1")}
                </p>
                <p id="usage-body2" className="text-ink-2">
                  {t(again ? "usage.again.body" : "usage.ask.body2")}
                </p>
                <div>
                  <WhatIsSent />
                </div>
              </div>
              {/* Two equal buttons: neither answer is the "right" one. */}
              <div className="dlg-foot !justify-stretch">
                <button type="button" className="btn-secondary flex-1 justify-center" onClick={() => setChoice("on").catch((e) => unplacedError(e, t))}>
                  {t("usage.ask.yes")}
                </button>
                <button type="button" className="btn-secondary flex-1 justify-center" onClick={() => (again ? keep() : setChoice("off")).catch((e) => unplacedError(e, t))}>
                  {t(again ? "usage.again.no" : "usage.ask.no")}
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

/** The one-time card elsewhere: on, with "Turn off sending" (in the corner
 *  stack); once more, with what is new, when more is counted than it said. */
export function UsageCard() {
  const t = useT();
  const { status, setChoice, cardShown } = useUsage();
  const ready = useReady();
  const prompt = ready ? status?.prompt : "none";
  return (
      <AnimatePresence>
        {(prompt === "card" || prompt === "cardAgain") && (
          <motion.div
            initial={{ opacity: 0, y: -8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -8 }}
            className="card pointer-events-auto flex flex-col gap-2.5 p-4 shadow-xl"
            role="status"
            data-usage-card={prompt === "cardAgain" ? "again" : "first"}
          >
            <div className="flex items-start gap-2.5">
              <BarChart3 size={17} className="mt-0.5 shrink-0 text-signal" aria-hidden />
              <span className="flex-1 text-[14px] font-semibold">{t("usage.card.title")}</span>
              <button type="button" aria-label={t("usage.card.ok")} className="text-ink-3 hover:text-ink" onClick={() => cardShown().then(focusFallback).catch((e) => unplacedError(e, t))}>
                <X size={15} aria-hidden />
              </button>
            </div>
            <p className="text-[13px] text-ink-2">{t("usage.card.body")}</p>
            {prompt === "cardAgain" && <p className="text-[13px] text-ink-2">{t("usage.card.again")}</p>}
            <div className="flex flex-wrap items-center gap-2">
              <button type="button" className="btn-primary" onClick={() => cardShown().then(focusFallback).catch((e) => unplacedError(e, t))}>
                {t("usage.card.ok")}
              </button>
              <button
                type="button"
                className={secondaryButton}
                onClick={() => void setChoice("off").then(() => cardShown()).then(focusFallback).catch((e) => unplacedError(e, t))}
              >
                {t("usage.card.off")}
              </button>
              <span className="ml-auto">
                <WhatIsSent />
              </span>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
  );
}

/** Settings › About: the device number, the switch and what was sent. */
export function UsageRows() {
  const t = useT();
  const { status, load, setChoice } = useUsage();
  const locale = useApp((s) => s.locale);
  const [copied, setCopied] = useState(false);
  const [sent, setSent] = useState<UsageSent[] | null>(null);
  useHoldPage(!!sent);
  useReturnFocus(!!sent);
  useEffect(() => {
    load().catch(console.error);
  }, [load]);
  if (!status) return null;

  const copy = () => {
    navigator.clipboard.writeText(status.deviceNumber).then(
      () => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 2000);
      },
      (e) => console.error(e),
    );
  };
  const last = status.lastSentMs ? t("settings.usage.last", { when: new Date(status.lastSentMs).toLocaleString(locale) }) : "";

  return (
    <>
      <Row label={t("settings.device")} hint={t("settings.device.hint")}>
        <span className="num select-all text-[14px]" data-device-number>
          {status.deviceNumber}
        </span>
        <button type="button" onClick={copy} className={secondaryButton}>
          {copied ? <Check size={14} aria-hidden /> : <Copy size={14} aria-hidden />}
          {copied ? t("settings.device.copied") : t("settings.device.copy")}
        </button>
      </Row>
      {/* On by an earlier wording: the line says what that one covered. */}
      <Row label={t("settings.usage")} hint={[t(status.allowed && !status.countsAll ? "settings.usage.hint.before" : "settings.usage.hint"), last].filter(Boolean).join(" ")}>
        <Toggle
          state
          label={t("settings.usage")}
          checked={status.choice === "on" || (status.choice === "unasked" && status.allowed)}
          onChange={(on) => setChoice(on ? "on" : "off").catch((e) => unplacedError(e, t))}
        />
      </Row>
      <Row label={t("settings.usage.sent")} hint={t("settings.usage.sent.hint")}>
        <WhatIsSent />
        <button type="button" className={secondaryButton} onClick={() => usageSent().then(setSent, console.error)}>
          {t("settings.usage.sent.show")}
        </button>
      </Row>
      <ReportRows />
      {/* Over the Settings page, which goes out of reach meanwhile. */}
      {createPortal(<AnimatePresence>{sent && <SentDialog items={sent} onClose={() => setSent(null)} />}</AnimatePresence>, document.body)}
    </>
  );
}

/** What an item is about in the UI language, for those whose names say
 *  little on their own. */
const ABOUT: Record<string, MessageKey> = {
  update: "usage.sent.update",
  notice: "usage.sent.notice",
  run: "usage.sent.run",
  "read-only": "usage.sent.readOnly",
};

/** The last events sent, exactly as they left the computer. */
function SentDialog({ items, onClose }: { items: UsageSent[]; onClose: () => void }) {
  const t = useT();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <motion.div
      className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="usage-sent-title"
        className="dlg flex max-h-[80vh] w-full max-w-[640px] flex-col"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex min-h-0 flex-col gap-3 p-6">
          <h2 id="usage-sent-title" className="subtitle">
            {t("usage.sent.title")}
          </h2>
          {items.length === 0 ? (
            <p className="text-ink-2">{t("usage.sent.empty")}</p>
          ) : (
            <ul className="min-h-0 overflow-auto rounded-md border border-line bg-bg-raise p-3 font-mono text-[12px] leading-relaxed" data-usage-sent>
              {items.map((s, i) => {
                const about = ABOUT[s.event.name];
                return (
                  <li key={i} className="flex gap-3">
                    <span className="shrink-0 text-ink-3">{s.day}</span>
                    <span className="min-w-0">
                      <span className="break-all">{JSON.stringify(s.event)}</span>
                      {about && <span className="block font-sans text-ink-2">{t(about)}</span>}
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
        <div className="dlg-foot">
          <button type="button" className="btn-secondary justify-center" onClick={onClose} autoFocus>
            {t("usage.sent.close")}
          </button>
        </div>
      </div>
    </motion.div>
  );
}
