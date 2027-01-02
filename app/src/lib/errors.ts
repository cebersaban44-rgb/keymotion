// What a failed action says to the user. The backend's error text is
// technical and English; the user gets what happened and what to do, in
// the UI language, in plain words (the rules are in lib/errorRules.ts). The
// original goes to the console and to the app's log, so "Copy diagnostics"
// can carry it.
//
// An error is said in one place only (M4, 2026-12-12: the line where the
// user acted and the corner card both said it). Where the user acted (a
// save bar, a card, a dialog, a page's notice) it is said there, and an
// unexpected one ends with that line's own "Report the problem"
// (components/ErrorText.tsx). Only an unexpected error with no line of its
// own raises the corner card ("Something unexpected went wrong",
// lib/report.ts), once a session.

import { CantSave, PartlySaved } from "./jointSave";
import { errorRule, EXPECTED, reportText } from "./errorRules";
import type { MessageKey, MessageVars } from "./i18n";
import { logUiError } from "./ipc";
import { offerProblem } from "./report";
import { ratingTrouble } from "./rating";
import { noteError } from "./usage";

type Translate = (key: MessageKey, vars?: MessageVars) => string;

/** What a failed action says, the backend's own text, its message's key,
 *  and whether it was unexpected (worth reporting). */
export interface ExplainedError {
  message: string;
  raw: string;
  key: MessageKey;
  unexpected: boolean;
}

/** How a save bar's save runs: `skipKeyCheck` is "Save anyway" after the
 *  held-key warning (`err.stuckKey`). */
export interface SaveOptions {
  skipKeyCheck?: boolean;
}

/** An error said where the user acted: its message, and the backend's
 *  text when it was unexpected, for the line's "Report the problem". */
export interface InlineError {
  message: string;
  report: string | null;
}

const textOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** A short, translated message for an error from the backend; logged and
 *  counted. The caller that shows it offers the report itself, so the
 *  corner card never repeats it. */
export function explainError(e: unknown, t: Translate): ExplainedError {
  // Said as it is: it was written for the user.
  if (e instanceof CantSave) return { message: e.message, raw: e.message, key: "bar.notSaved", unexpected: false };
  if (e instanceof PartlySaved) {
    // What went comes first, then why the rest didn't.
    const why = explainError(e.cause, t);
    const went = e.done === "keys" ? (e.waits ? "save.part.keys.new" : "save.part.keys") : e.here ? "save.part.macros.here" : "save.part.macros";
    return { ...why, message: `${t(went)} ${why.message}` };
  }
  const raw = textOf(e);
  const { key, vars } = errorRule(raw);
  const expected = EXPECTED.has(key);
  (expected ? console.warn : console.error)(raw);
  noteError(key);
  ratingTrouble();
  void logUiError(`${expected ? "action refused" : "action failed"}: ${raw}`);
  return { message: vars ? t(key, vars) : t(key), raw, key, unexpected: !expected };
}

/** An error to say where the user acted (show it with ErrorText): logged
 *  and counted, never in the corner card as well. */
export function inlineError(e: unknown, t: Translate): InlineError {
  const { message, raw } = explainError(e, t);
  return { message, report: reportText(raw) };
}

/** An error the app says itself (not a failed action of the user's), such
 *  as a stored reason: the message alone, neither logged nor offered. */
export function errorMessage(e: unknown, t: Translate): string {
  const { key, vars } = errorRule(textOf(e));
  return vars ? t(key, vars) : t(key);
}

/** A failed action with no line of its own on screen (a click that opens
 *  a folder or a page): logged and counted, and an unexpected one offered
 *  in the corner card. */
export function unplacedError(e: unknown, t: Translate): void {
  const { raw, unexpected } = explainError(e, t);
  if (unexpected) offerProblem(raw);
}
