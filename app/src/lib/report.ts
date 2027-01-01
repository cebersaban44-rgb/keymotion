// Reporting problems. The report window (components/ReportDialog.tsx) shows
// everything first and sends it to Keymotion's Worker only when the user
// presses Send; copying the text or opening GitHub's form stays as a
// fallback.
//
// Offered from: Settings, a page that failed to draw (ErrorBoundary), an
// unexpected error where it is said (components/ErrorText.tsx, the save
// bar), the corner card for one with no line of its own (errors.ts
// `unplacedError`; each one once a session), a crash note from an earlier
// run (once), and a keyboard that isn't supported yet (Welcome).

import { invoke } from "@tauri-apps/api/core";
import { useEffect } from "react";
import { create } from "zustand";
import type { ReportDraft } from "../bindings/ReportDraft";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { unknownOnCable } from "./connectRules";
import { follow } from "./follow";
import type { MessageKey } from "./i18n";
import { getUnsupportedKeyboards, inTauri, onUnsupportedChanged, unsupportedReport } from "./ipc";
import { firmwareVersion, isAk980Candidate, isNewAk980Firmware, parseDetails, type KeyboardDetails } from "./newFirmware";
import type { PageId } from "./store";

export interface ReportRequest {
  /** A problem (the "bug" form) or a keyboard support request. */
  kind: "bug" | "keyboard";
  /** The issue's title; empty keeps the form's own. Issues are English. */
  title: string;
  /** What happened, for a problem: an error, a crash note. */
  context?: string;
  /** The unsupported keyboard's id, for a support request; without one,
   *  the app's own details go (nothing was seen). */
  keyboardId?: string;
  /** Its name, for the form's model field. */
  model?: string;
  /** What Windows calls it doesn't say which keyboard it is (a receiver,
   *  or nothing seen at all): the user has to say, or the report is no
   *  help. */
  askModel?: boolean;
  /** What the Worker files it as; by default a problem, or an unsupported
   *  keyboard for a support request. */
  reportKind?: "problem" | "unsupported" | "firmware" | "crash" | "guide";
  /** The keyboard's fingerprint (`UnsupportedKeyboard.fingerprint`), so
   *  reports about the same model and firmware are put together. */
  fingerprint?: string;
  /** Called once the report reached Keymotion's service (not on Cancel,
   *  copy or GitHub). */
  onSent?: () => void;
}

/** A mistake in the translation: a small window of its own
 *  (components/TranslationDialog.tsx), from Settings or from the report
 *  window, with what was written there already. */
export interface TranslationRequest {
  kind: "translation";
  text?: string;
  page: PageId | "other";
}

/** Sends a report; the error says why not (`reportFailure`). */
export function sendReport(draft: ReportDraft, locale: string): Promise<number> {
  if (import.meta.env.DEV && !inTauri) {
    (window as unknown as { __ksMockReport: ReportDraft }).__ksMockReport = draft;
    return new Promise((ok, fail) =>
      setTimeout(() => (new URLSearchParams(location.search).has("reportFail") ? fail(new Error("report offline: test")) : ok(1)), 400),
    );
  }
  return invoke<number>("report_send", { draft, locale });
}

/** What to say when a report couldn't be sent. */
export function reportFailure(error: string): MessageKey {
  if (error.startsWith("report too many")) return "report.fail.tooMany";
  if (error.startsWith("report paused")) return "report.fail.paused";
  if (error.startsWith("report busy")) return "report.fail.busy";
  if (error.startsWith("report refused")) return "report.fail.refused";
  return "report.fail.offline";
}

interface ReportStore {
  /** The report dialog's request, while it is open. */
  request: ReportRequest | TranslationRequest | null;
  /** An unexpected error (its original text) offered for reporting. */
  problem: string | null;
  openReport: (request: ReportRequest | TranslationRequest) => void;
  closeReport: () => void;
  dismissProblem: () => void;
}

export const useReport = create<ReportStore>((set) => ({
  request: null,
  problem: null,
  openReport: (request) => set({ request, problem: null }),
  closeReport: () => set({ request: null }),
  dismissProblem: () => set({ problem: null }),
}));

/** Errors already offered this session, by their text without numbers. */
const offered = new Set<string>();

/** Offer an unexpected error for reporting, once a session. */
export function offerProblem(raw: string): void {
  const key = raw.replace(/\d+/g, "#").slice(0, 300);
  if (offered.has(key)) return;
  offered.add(key);
  if (!useReport.getState().request) useReport.setState({ problem: raw });
}

const TITLE_TEXT = 90;

/** "[Problem] …" with the first line of what happened. */
export function problemTitle(what: string): string {
  const line = what.split("\n").find((l) => l.trim())?.trim() ?? "";
  const short = line.length > TITLE_TEXT ? `${line.slice(0, TITLE_TEXT - 1)}…` : line;
  return short ? `[Problem] ${short}` : "";
}

/** The title for a crash note: its message line. */
export function crashTitle(note: string): string {
  const message = /^Message: (.*)$/m.exec(note)?.[1] ?? "";
  return problemTitle(`Crash: ${message || "no message"}`);
}

/** Each AK980 PRO candidate's support details, read once while it is
 *  plugged in (lib/newFirmware.ts). */
const useDetails = create<{ byId: Record<string, KeyboardDetails | null> }>(() => ({ byId: {} }));
const asked = new Set<string>();
const NONE: UnsupportedKeyboard[] = [];

/** The keyboards the backend sees and doesn't take; `null` until it said. */
const useKnown = create<{ list: UnsupportedKeyboard[] | null }>(() => ({ list: null }));

/** Follow them, for the app's whole life (App.tsx, once). */
export function useUnsupportedFollow() {
  useEffect(
    () =>
      follow(getUnsupportedKeyboards, onUnsupportedChanged, (list) => {
        useKnown.setState({ list });
        readDetails(list);
      }),
    [],
  );
}

/** One of them is a keyboard on the cable. */
export const useUnknownOnCable = () => useKnown((s) => !!s.list?.some(unknownOnCable));

/** Read the details of the keyboards that may run AJAZZ's new firmware; a
 *  keyboard that went away is read again when it comes back (its firmware
 *  may have changed). */
function readDetails(list: UnsupportedKeyboard[]) {
  const here = new Set(list.map((k) => k.id));
  const gone = [...asked].filter((id) => !here.has(id));
  if (gone.length) {
    gone.forEach((id) => asked.delete(id));
    useDetails.setState((s) => ({ byId: Object.fromEntries(Object.entries(s.byId).filter(([id]) => here.has(id))) }));
  }
  for (const k of list) {
    if (!isAk980Candidate(k) || asked.has(k.id)) continue;
    asked.add(k.id);
    unsupportedReport(k.id)
      .then(parseDetails, () => null)
      .then((d) => useDetails.setState((s) => ({ byId: { ...s.byId, [k.id]: d } })));
  }
}

export interface UnsupportedView {
  /** Every keyboard that looks like a SONiX or AJAZZ one but isn't supported. */
  list: UnsupportedKeyboard[];
  /** AK980 PROs on an AJAZZ firmware Keymotion doesn't know yet, with its
   *  version when known. */
  newFirmware: { keyboard: UnsupportedKeyboard; version: string | null }[];
  /** The rest (an AK980 PRO whose details are still being read waits). */
  others: UnsupportedKeyboard[];
}

/** Keyboards that look like SONiX or AJAZZ ones but aren't supported yet,
 *  with the AK980 PROs on AJAZZ's new firmware told apart. */
export function useUnsupported(): UnsupportedView {
  const list = useKnown((s) => s.list) ?? NONE;
  const byId = useDetails((s) => s.byId);
  const fresh = list.filter((k) => isNewAk980Firmware(k, byId[k.id]));
  return {
    list,
    newFirmware: fresh.map((k) => ({ keyboard: k, version: firmwareVersion(byId[k.id]?.release) })),
    others: list.filter((k) => !fresh.includes(k) && (!isAk980Candidate(k) || k.id in byId)),
  };
}
