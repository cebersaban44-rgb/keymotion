// node --test tools/errors-once.test.mjs
// An error is said in one place only (M4, 2026-12-12: a save bar and the
// "Something unexpected went wrong" corner card both said it). Where the
// user acted (a save bar, a card, a dialog, a page's notice) the error is
// said there, and an unexpected one ends with that line's own "Report the
// problem" (app/src/components/ErrorText.tsx); only a failed click with no
// line of its own raises the corner card (lib/errors.ts `unplacedError`).
// What is reported comes from app/src/lib/errorRules.ts (Node runs the
// TypeScript file as it is); the rest is checked in the app's sources.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { EXPECTED, errorRule, reportText } from "../app/src/lib/errorRules.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const src = "app/src";

/** Every .ts and .tsx file of the app, with its text, by its path under app/src. */
function sources(dir = src) {
  const out = new Map();
  for (const name of readdirSync(join(root, dir))) {
    const p = join(dir, name);
    if (statSync(join(root, p)).isDirectory()) {
      for (const [k, v] of sources(p)) out.set(k, v);
    } else if (/\.tsx?$/.test(name)) {
      out.set(p.slice(src.length + 1).replaceAll("\\", "/"), readFileSync(join(root, p), "utf8"));
    }
  }
  return out;
}

const files = sources();
/** The files whose text matches `re`. */
const using = (re) => [...files].filter(([, text]) => re.test(text)).map(([path]) => path).sort();

test("an unexpected error's line offers its own text for reporting", () => {
  for (const raw of [
    "device write failed: report 0x05 timed out",
    "keyboard write failed: the device answered 0xFF to 0x0B",
    "something nobody planned for",
  ]) {
    assert.equal(EXPECTED.has(errorRule(raw).key), false, raw);
    assert.equal(reportText(raw), raw, raw);
  }
});

// Report 117 (2027-01-01): every save said "Something went wrong, restart
// the app", which helps nothing; pulling the cable out did, for another owner.
test("a keyboard that takes nothing is the user's to cure, not a problem to report", () => {
  const raw = "the keyboard took no report for 1000 ms";
  assert.equal(errorRule(raw).key, "err.stalled");
  assert.equal(reportText(raw), null);
  // A restore that broke off still says so first.
  assert.equal(errorRule(`the restore stopped while writing the macros (already written: base layer): ${raw}`).key, "err.aa.restoreStopped");
  // So does a screen upload on a "04 xx" keyboard: close SignalRGB, OpenRGB.
  assert.equal(errorRule(`screen upload stopped at page 3 of 16: ${raw}`).key, "err.uploadStopped");
  // Cut off, and the cable wasn't out since: what helps is the same.
  assert.equal(errorRule("the list of changed keys was cut off, and the cable has to be out once before more is sent").key, "err.stalled");
  // The AK820's list of changed keys is full: its owner can make room.
  const full = errorRule("invalid value: this keyboard keeps 12 changed keys at most, not 13").key;
  assert.deepEqual([full, EXPECTED.has(full)], ["err.changedKeys", true]);
  assert.equal(errorRule("on this keyboard a key can become another key, nothing else").key, "err.st.onlyAKey");
  // It answered when it was asked again (device.rs): no cable to pull.
  assert.equal(errorRule("no answer to a write for 1000 ms").key, "err.noAnswer");
});

test("an expected error (a held key, a busy or paused keyboard, a cancel) offers nothing to report", () => {
  for (const raw of [
    "a key looks held, so nothing was written: a macro may be playing on the keyboard (Ctrl)",
    "the keyboard did not answer in time",
    "keyboard writes are paused remotely for now",
    "the test guide is at work on this keyboard",
    "the test guide stopped on this keyboard; unplug it first",
    "write cancelled by the user",
    "no keyboard connected",
  ]) {
    assert.equal(EXPECTED.has(errorRule(raw).key), true, raw);
    assert.equal(reportText(raw), null, raw);
  }
});

test("the old double path is gone: no page says an error and offers it in the corner card too", () => {
  assert.deepEqual(using(/\bfriendlyError\b/), []);
});

test("only errors.ts raises the corner card for an error, for a click with no line of its own", () => {
  assert.deepEqual(using(/\bofferProblem\(/), ["lib/errors.ts", "lib/report.ts"]);
  const errors = files.get("lib/errors.ts");
  // offerProblem is called once, in unplacedError; inlineError never calls it.
  assert.equal(errors.match(/\bofferProblem\(/g).length, 1);
  const inline = /export function inlineError[\s\S]*?\n}\n/.exec(errors)?.[0] ?? "";
  assert.ok(inline, "inlineError not found");
  assert.doesNotMatch(inline, /offerProblem/);
  const unplaced = /export function unplacedError[\s\S]*?\n}\n/.exec(errors)?.[0] ?? "";
  assert.match(unplaced, /offerProblem\(/);
});

test("a failed click that raises the corner card has no error line of its own", () => {
  for (const [path, text] of files) {
    for (const m of text.matchAll(/\.catch\(\(\w+\) => unplacedError\(/g)) {
      const line = text.slice(text.lastIndexOf("\n", m.index) + 1, text.indexOf("\n", m.index));
      // A click's own handler, not a save or a load whose page shows errors.
      assert.match(line, /onClick=|onChange=/, `${path}: ${line.trim()}`);
    }
  }
});

test("every error said where the user acted is shown with its report link", () => {
  // Where an inlineError ends up being drawn, when not in the same file.
  const drawnIn = { "lib/aa.ts": "components/KeyboardBackups.tsx" };
  const said = using(/\binlineError\(/).filter((p) => p !== "lib/errors.ts");
  assert.ok(said.length >= 14, `only ${said.length} files say errors inline`);
  for (const path of said) {
    const shownIn = drawnIn[path] ?? path;
    assert.match(files.get(shownIn), /<ErrorText\b/, `${path}: its error is not drawn with ErrorText (in ${shownIn})`);
  }
  // The save bar takes the same rule from explainError.
  const bar = files.get("components/ActionBar.tsx");
  assert.match(bar, /reportText\(/);
  assert.match(bar, /<ErrorText\b/);
});

test("the report link opens the report window with the error's own text", () => {
  const text = files.get("components/ErrorText.tsx");
  assert.match(text, /openReport\(\{ kind: "bug", title: problemTitle\(report\), context: report \}\)/);
  assert.match(text, /t\("report\.problem\.report"\)/);
});

test("a question the report window can't cover steps aside before it opens", () => {
  // The report window leaves Escape to an alertdialog over it, so one that
  // shows an error's report link closes itself first (the quit question).
  for (const [path, text] of files) {
    if (!/role="alertdialog"/.test(text) || !/<ErrorText\b/.test(text)) continue;
    for (const m of text.matchAll(/<ErrorText\b[^>]*\/>/g)) assert.match(m[0], /onReport=/, `${path}: ${m[0]}`);
  }
  assert.match(files.get("components/UnsavedDialog.tsx"), /<ErrorText error=\{error\} onReport=\{onCancel\} \/>/);
});

test("a file Windows refused is a save error, not a missing keyboard", () => {
  assert.equal(errorRule("could not write settings.json: Access is denied. (os error 5)").key, "err.save");
  assert.equal(errorRule("hid: access denied").key, "err.noKeyboard");
});
