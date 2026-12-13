// What a failed action says to the user. The backend's error text is
// technical and English; the user gets what happened and what to do, in
// the UI language, in plain words (the rules are in lib/errorRules.ts). The
// original goes to the console and to the app's log, so "Copy diagnostics"
// can carry it. An unexpected one is also offered for reporting, once a
// session (lib/report.ts).

import { errorRule, EXPECTED } from "./errorRules";
import type { MessageKey, MessageVars } from "./i18n";
import { logUiError } from "./ipc";
import { offerProblem } from "./report";
import { noteError } from "./usage";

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

/** A short, translated message for an error from the backend; logged and
 *  counted. The caller that shows it offers the report itself (the save
 *  bar's "Report the problem"), so the corner card never repeats it. */
export function explainError(e: unknown, t: (key: MessageKey, vars?: MessageVars) => string): ExplainedError {
  const raw = e instanceof Error ? e.message : String(e);
  const { key, vars } = errorRule(raw);
  const expected = EXPECTED.has(key);
  (expected ? console.warn : console.error)(raw);
  noteError(key);
  void logUiError(`${expected ? "action refused" : "action failed"}: ${raw}`);
  return { message: vars ? t(key, vars) : t(key), raw, key, unexpected: !expected };
}

/** A short, translated message for an error from the backend. An
 *  unexpected one is also offered for reporting in the corner card. */
export function friendlyError(e: unknown, t: (key: MessageKey, vars?: MessageVars) => string, quiet = false): string {
  if (quiet) {
    const { key, vars } = errorRule(e instanceof Error ? e.message : String(e));
    return vars ? t(key, vars) : t(key);
  }
  const explained = explainError(e, t);
  if (explained.unexpected) offerProblem(explained.raw);
  return explained.message;
}
