// node --test tools/aa-guide.test.mjs
// The test guide ("try and open", plan Konu 4) for a keyboard nobody tried
// Keymotion with, or a firmware nobody tried, in any family (the AK980 V2
// PRO, the AK980 PRO on 3.01; app/src/lib/aaGuideRules.ts; Node runs the
// TypeScript file as it is): which keyboards it is for, when the card
// shows, the progress kept on this computer (each keyboard's apart), the
// checks Keymotion makes itself, and the English text the report window
// sends.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  guideKey,
  stepsOf,
  stepsFor,
  before,
  after,
  FORM_DETAILS,
  FORM_FAILS,
  FORM_QUESTION,
  FORM_WORKS,
  GUIDE_CHECK,
  GUIDE_GO,
  GUIDE_STEPS,
  LATER_MAX,
  NOTE_MAX,
  SHARED_MAX,
  SUMMARY,
  answered,
  answeredLater,
  bookFor,
  checkHolds,
  checkShown,
  currentProgress,
  emptyBook,
  emptyProgress,
  failedSteps,
  formAnswer,
  guideIssue,
  guideFollows,
  guideOffered,
  guideState,
  keyCame,
  keysToTry,
  onlyKeysLeft,
  inviteShown,
  newlyChecked,
  nextAt,
  openAt,
  openedHere,
  parseBook,
  parseProgress,
  progressFor,
  reportParts,
  sharedKeyboard,
  sharedText,
  INTRO,
  SCREENS,
  UNLOCK_STEPS,
  markShown,
  restoreAfter,
  screenNumber,
  untested,
  withCardBack,
  workedUnlocks,
  withCurrent,
  mayHaveWorked,
  onlyChosen,
  refusedAnswer,
  savedBefore,
  withDone,
  withoutResult,
  withNote,
  withResult,
} from "../app/src/lib/aaGuideRules.ts";

const ready = { aaOnCable: true, writable: true, laterNow: false, guideOpen: false };

/** Every step answered with `result`. */
const all = (result) => GUIDE_STEPS.reduce((p, s) => withResult(p, s, result), emptyProgress());

test("the backup, then a step for each way of writing; twelve screens with what will happen", () => {
  assert.deepEqual(GUIDE_STEPS, ["prepare", "effect", "live", "perKey", "keymap", "macros", "screen", "clock", "restore", "settings", "moreEffects"]);
  assert.deepEqual([...UNLOCK_STEPS], GUIDE_STEPS.slice(1), "every step after the backup opens one way of writing");
  assert.equal(SUMMARY, 11);
  assert.equal(SCREENS, 12, "what will happen, the backup and ten ways of writing");
  assert.equal(screenNumber(INTRO), 1);
  assert.equal(screenNumber(GUIDE_STEPS.length - 1), SCREENS);
  assert.equal(GUIDE_GO.prepare, null);
  assert.deepEqual(GUIDE_GO.effect, { page: "lighting", tab: "effects" });
  assert.deepEqual(GUIDE_GO.perKey, { page: "lighting", tab: "per-key" });
  assert.deepEqual(GUIDE_GO.clock, { page: "connection", clock: true });
  assert.deepEqual(GUIDE_GO.restore, { page: "connection", backups: true });
  // Nothing Keymotion could tell by itself: live lighting, the screen, the clock.
  assert.equal(GUIDE_CHECK.live, null);
  assert.equal(GUIDE_CHECK.screen, null);
  assert.equal(GUIDE_CHECK.clock, null);
  assert.equal(GUIDE_CHECK.prepare, "backup");
  // The registry's guide steps are these (crates/kb-features).
  const features = JSON.parse(readFileSync(new URL("../app/src/bindings/features.json", import.meta.url), "utf8"));
  for (const f of features) if (f.guideStep) assert.ok(UNLOCK_STEPS.includes(f.guideStep), f.id);
  // Keyboards that misbehaved get the backup offered.
  assert.equal(restoreAfter("stuck"), true);
  assert.equal(restoreAfter("wrong"), true);
  assert.equal(restoreAfter("nothing"), false);
});

test("the invitation: only an AA keyboard on the cable that takes writes", () => {
  const p = emptyProgress();
  assert.equal(inviteShown(p, ready), true);
  assert.equal(inviteShown(p, { ...ready, aaOnCable: false }), false, "1.06 (FF13), or not on the cable");
  assert.equal(inviteShown(p, { ...ready, writable: false }), false, "read-only");
  assert.equal(inviteShown(p, { ...ready, guideOpen: true }), false, "the guide is open");
});

test("the card: Not now puts it away, the dot brings it back", () => {
  let p = emptyProgress();
  assert.equal(markShown(p, true), false, "no dot while the card shows");
  const r = answeredLater(p);
  p = r.progress;
  assert.equal(r.last, true);
  assert.equal(p.later, LATER_MAX);
  assert.equal(inviteShown(p, ready), false, "put away");
  assert.equal(markShown(p, true), true, "a dot beside the Overview");
  assert.equal(markShown(p, false), false, "not for a keyboard the guide isn't for");
  p = withCardBack(p);
  assert.equal(inviteShown(p, ready), true, "back");
  assert.equal(answeredLater(answeredLater(p).progress).progress.later, LATER_MAX, "the count stops");
});

test("the card: never once sent or answered all through; still there after the guide was opened", () => {
  assert.equal(inviteShown({ ...emptyProgress(), never: true }, ready), false, "1.3's Don't show again");
  assert.equal(inviteShown({ ...emptyProgress(), opened: true }, ready), true, "opened but not finished");
  assert.equal(inviteShown({ ...emptyProgress(), shared: true }, ready), false);
  assert.equal(inviteShown(all("worked"), ready), false, "every step answered");
  assert.equal(markShown({ ...all("worked"), later: 1 }, true), false);
});

test("progress: answers, notes, where Next goes and where the guide opens", () => {
  let p = emptyProgress();
  assert.equal(guideState(p), "new");
  assert.equal(p.at, INTRO, "what will happen first");
  assert.equal(openAt(p), INTRO);
  assert.equal(nextAt(p), 0, "then the backup");
  p = { ...p, at: 0 };
  assert.equal(nextAt(p), null, "the backup can't be skipped");
  assert.equal(nextAt(p, true), 1, "once it is there");
  p = withResult(p, "prepare", "worked");
  p = { ...p, at: 1 };
  assert.equal(nextAt(p), null, "Choose a result first");
  p = withResult(p, "effect", "worked");
  assert.equal(nextAt(p), 2);
  assert.equal(guideState(p), "partial");
  assert.equal(answered(p), 2);
  assert.deepEqual(workedUnlocks(p), ["effect"]);
  // What happened on a step that didn't work, kept only with that answer.
  p = withResult(p, "macros", "failed", "stuck");
  assert.equal(p.how.macros, "stuck");
  p = withResult(p, "macros", "skipped");
  assert.equal(p.how.macros, undefined);
  p = withNote(p, "prepare", "x".repeat(NOTE_MAX + 50));
  assert.equal(p.notes.prepare.length, NOTE_MAX);
  p = withNote(p, "prepare", "   ");
  assert.equal(p.notes.prepare, undefined, "an empty note is none");

  p = { ...all("worked"), at: 4 };
  assert.equal(guideState(p), "done");
  assert.equal(openAt(p), SUMMARY, "every step answered: the summary");
  assert.equal(guideState({ ...p, shared: true }), "shared");
  // Left on the summary with a step unanswered (an older progress): the
  // first one without an answer.
  const gap = { ...p, results: { ...p.results, keymap: undefined }, at: SUMMARY, opened: true };
  delete gap.results.keymap;
  assert.equal(openAt(gap), GUIDE_STEPS.indexOf("keymap"));
  assert.equal(openAt({ ...emptyProgress(), at: 3, opened: true }), 3, "where it was left");
  assert.equal(nextAt({ ...p, at: SUMMARY }), null);
  assert.equal(failedSteps(withResult(withResult(p, "macros", "failed"), "screen", "skipped")), 1);
});

test("progress read back from storage: anything that doesn't fit is left out", () => {
  for (const raw of [null, undefined, 3, "x", [], { results: 5 }]) assert.deepEqual(parseProgress(raw), emptyProgress());
  const p = parseProgress({
    results: { prepare: "worked", effect: "maybe", nope: "worked", macros: "failed" },
    how: { macros: "stuck", prepare: "stuck", live: "loud" },
    notes: { macros: "y".repeat(500), other: "z", live: 7 },
    checked: { effect: true, live: true, prepare: "yes" },
    at: 42,
    opened: true,
    later: 9,
    never: "true",
    shared: true,
  });
  assert.deepEqual(p.results, { prepare: "worked", macros: "failed" });
  assert.deepEqual(p.how, { macros: "stuck" }, "only for a step that didn't work");
  assert.equal(p.notes.macros.length, NOTE_MAX);
  assert.deepEqual(Object.keys(p.notes), ["macros"]);
  assert.deepEqual(p.checked, { effect: true }, "only steps that have a check");
  assert.equal(p.at, SUMMARY);
  assert.equal(p.later, LATER_MAX);
  assert.equal(p.opened, true);
  assert.equal(p.never, false);
  assert.equal(p.shared, true);
  // What JSON gives back is what was kept.
  const kept = { ...all("skipped"), notes: { live: "ok" }, how: {}, checked: { keymap: true }, at: 5, later: 1 };
  assert.deepEqual(parseProgress(JSON.parse(JSON.stringify(kept))), kept);
});

test("Keymotion's own checks: only what happened, only while the guide was open", () => {
  const since = 1_000;
  const facts = { backup: true, writable: true, readBack: { effect: 999, perKey: 1_000, keymap: null, macros: 2_000 } };
  assert.equal(checkHolds("backup", facts, since), true);
  assert.equal(checkHolds("backup", { ...facts, writable: false }, since), false, "a keyboard that takes no writes");
  assert.equal(checkHolds("effect", facts, since), false, "saved before the guide opened");
  assert.equal(checkHolds("perKey", facts, since), true);
  assert.equal(checkHolds("keymap", facts, since), false, "never saved");
  assert.equal(checkHolds("restore", facts, since), false, "not reported");
  assert.equal(checkHolds("backup", null, since), false, "no keyboard on the cable");

  let p = emptyProgress();
  assert.deepEqual(newlyChecked(p, facts, since), ["perKey", "macros"], "save checks only");
  p = { ...p, checked: { perKey: true } };
  assert.deepEqual(newlyChecked(p, facts, since), ["macros"]);
  // A save check stays once seen (the keyboard may be unplugged in between);
  // a state check shows only while it holds; a step without one never.
  assert.equal(checkShown(p, "perKey", null), true);
  assert.equal(checkShown(p, "macros", facts), false, "not noted yet");
  assert.equal(checkShown(p, "prepare", facts), true);
  assert.equal(checkShown(p, "prepare", null), false);
  assert.equal(checkShown(p, "prepare", { ...facts, writable: false }), false);
  assert.equal(checkShown({ ...p, checked: { live: true } }, "live", facts), false);
});

/** A diagnostics report shaped like app/src-tauri/src/diagnostics.rs's. */
const REPORT = [
  "Keymotion diagnostics",
  "Created: 2026-11-25T10:00:00Z",
  "App version: 1.3.0-beta.3",
  "Windows: Windows 11 Home 25H2 (build 26200.7171)",
  "Processor: ARM64 (Keymotion runs as x64, translated by Windows)",
  "WebView2: 142.0.3595.80",
  "UI language: tr",
  "",
  "Keyboards:",
  '  AJAZZ AK980 PRO (ajazz-ak980-pro), usb, firmware 3.01, product "AK980 PRO"',
  "",
  '"AA" keyboard:',
  "  ajazz-ak980-pro.aa on USB 8039, firmware 3.01",
  "  full read: done, passed the sanity check",
  "  writes: allowed",
  "  saves read back as written since connected: effect, keymap",
  "",
  "Data files:",
  "  macros.json (1.1 KB)",
  "",
  "Last 2 log lines (addresses, user names and names of Bluetooth devices removed):",
  "2026-11-25T10:00:01Z  INFO macro saved text=hello secret world",
  "2026-11-25T10:00:02Z  INFO lighting saved mode=wave",
  "",
].join("\n");

test("an assigned key, tried for real: which key to press, and what its press says", () => {
  const keys = [{ led: 13, hid: 0x45 }, { led: 12, hid: 0x44 }];
  const key = (code, modifiers = 0) => ({ kind: "key", code, modifiers });
  const none = { base: {}, fn: {} };
  const base = keysToTry(none, { base: { 13: key(0x68) }, fn: {} }, keys);
  assert.deepEqual(base, [{ layer: "base", led: 13, own: 0x45, gets: 0x68 }]);
  assert.equal(keyCame(base, 0x68).kind, "new", "F13 arrived");
  assert.equal(keyCame(base, 0x45).kind, "own", "F12 still sends F12");
  assert.equal(keyCame(base, 0x04), null, "another key says nothing");
  // Report 65: saved in the Fn layer, pressed without Fn.
  const fn = keysToTry(none, { base: {}, fn: { 13: key(0x68) } }, keys);
  assert.deepEqual(keyCame(fn, 0x45), { kind: "own", key: fn[0] });
  assert.equal(fn[0].layer, "fn");
  // What was there before the step is not asked about; nor what a press can't show.
  const had = { base: { 12: key(0x68) }, fn: {} };
  assert.deepEqual(keysToTry(had, had, keys), []);
  const others = { 13: key(0x68, 1), 12: { kind: "macro", slot: 0 }, 99: key(0x68) };
  assert.deepEqual(keysToTry(none, { base: others, fn: {} }, keys), []);
  assert.deepEqual(keysToTry(none, { base: { 13: key(0x45) }, fn: {} }, keys), [], "its own key");
  assert.deepEqual(keysToTry(null, null, keys), []);
  assert.equal(parseProgress({ pressed: true }).pressed, true);
  assert.ok(!("pressed" in parseProgress({ pressed: "yes" })));
  const share = { model: "K", firmware: "1.00", checks: {}, report: "" };
  assert.match(sharedText({ ...share, progress: { ...emptyProgress(), pressed: true } }), /Key mapping: not answered\. Seen by Keymotion: the key sent/);
  assert.doesNotMatch(sharedText({ ...share, progress: emptyProgress() }), /Seen by Keymotion/);
});

test("the report's parts the shared text takes: versions and the AA section only", () => {
  const parts = reportParts(REPORT);
  assert.equal(parts.app, "1.3.0-beta.3");
  assert.equal(parts.windows, "Windows 11 Home 25H2 (build 26200.7171)");
  assert.equal(parts.processor, "ARM64 (Keymotion runs as x64, translated by Windows)");
  assert.deepEqual(parts.aa, [
    "  ajazz-ak980-pro.aa on USB 8039, firmware 3.01",
    "  full read: done, passed the sanity check",
    "  writes: allowed",
    "  saves read back as written since connected: effect, keymap",
  ]);
  assert.deepEqual(parts.keyboards, ['  AJAZZ AK980 PRO (ajazz-ak980-pro), usb, firmware 3.01, product "AK980 PRO"']);
  assert.deepEqual(reportParts("Keymotion diagnostics\r\nApp version: 1.0.0\r\n"), { app: "1.0.0", windows: null, processor: null, aa: [], keyboards: [] });
});

test("the shared text: results, notes, checks, versions and the AA section; nothing else", () => {
  let progress = withDone(withDone(all("worked"), "effect"), "live");
  assert.equal(withDone(progress, "effect"), progress, "once");
  progress = withResult(progress, "macros", "failed", "stuck");
  progress = withResult(progress, "screen", "skipped");
  progress = withNote(progress, "macros", "Typed half of it\nafter the cable came back");
  const checks = { prepare: true, effect: true, keymap: true, live: true };
  const trial = { standing: "new-firmware", open: ["effect", "live"] };
  const text = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress, checks, report: REPORT, trial });
  const lines = text.split("\n");
  assert.equal(lines[0], "Keymotion test guide: AJAZZ AK980 PRO, firmware 3.01");
  assert.equal(lines[1], "Standing: a firmware nobody had tried. Open on this computer: effect, live.");
  assert.ok(lines.includes("1. Backup: worked. Checked by Keymotion: the keyboard's backup exists and the keyboard takes writes."), text);
  assert.ok(lines.includes("2. Lighting effect: worked. Saved on this step. Checked by Keymotion: an effect save read back as written."), text);
  assert.ok(lines.includes("3. Live lighting: worked. Lights were shown on this step."), "a step without a check never claims one");
  assert.ok(lines.includes("4. Per-key color: worked. No save seen on this step."), "a check that didn't happen isn't claimed");
  assert.ok(lines.includes("6. Macros: didn't work (the keyboard stopped responding). No save seen on this step. Note: Typed half of it after the cable came back"), text);
  assert.ok(lines.includes("7. Screen (optional): skipped."), text);
  assert.ok(lines.includes("8. Clock: worked. No save seen on this step."), text);
  assert.ok(lines.includes("App version: 1.3.0-beta.3"));
  assert.ok(lines.includes("Windows: Windows 11 Home 25H2 (build 26200.7171)"));
  assert.ok(lines.includes("Processor: ARM64 (Keymotion runs as x64, translated by Windows)"));
  assert.ok(text.includes('"AA" keyboard:\n  ajazz-ak980-pro.aa on USB 8039, firmware 3.01\n'), text);
  // Not the log (where a macro's text could be), the data files, the UI
  // language or the keyboard list (the "AA" section says more).
  for (const no of ["secret", "macros.json", "Data files", "UI language", "Last 2 log lines", "product"]) {
    assert.ok(!text.includes(no), `${no}:\n${text}`);
  }
  assert.ok(!text.includes("not answered"));
  assert.ok(!/[ğüşıöçĞÜŞİÖÇ]/.test(text.replace(/Note: .*/g, "")), "English, whatever the UI language");
});

test("the shared text without an AA section, and never too long", () => {
  const short = sharedText({ model: "AJAZZ AK980 PRO", firmware: null, progress: emptyProgress(), checks: {}, report: "" });
  assert.ok(short.startsWith("Keymotion test guide: AJAZZ AK980 PRO, firmware unknown\n"));
  assert.ok(short.includes("1. Backup: not answered."));
  assert.ok(short.includes("Keyboards:\n  not connected when this text was made\n"));
  // A keyboard of the "04 xx" family: its line from the keyboard list.
  const ff13 = sharedText({ model: "AJAZZ AK980 PRO", firmware: "1.07", progress: emptyProgress(), checks: {}, report: REPORT.split('"AA" keyboard:')[0] });
  assert.ok(ff13.includes('Keyboards:\n  AJAZZ AK980 PRO (ajazz-ak980-pro), usb, firmware 3.01'), ff13);
  assert.ok(short.includes("App version: unknown"));

  // The longest notes and the backend's longest AA section (6,000
  // characters) stay well under the limit.
  let progress = all("failed");
  for (const s of GUIDE_STEPS) progress = withNote(progress, s, "n".repeat(NOTE_MAX));
  const aa = Array.from({ length: 10 }, (_, i) => `  line ${i} ${"x".repeat(590)}`);
  const report = ['App version: 1.3.0', '"AA" keyboard:', ...aa, ""].join("\n");
  const full = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress, checks: {}, report });
  assert.ok(full.length < SHARED_MAX, `${full.length}`);
  assert.ok(full.length < 20_000);
  // And a report far past it is cut, saying so.
  const huge = ['"AA" keyboard:', ...Array.from({ length: 100 }, () => `  ${"y".repeat(500)}`)].join("\n");
  const cut = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress, checks: {}, report: huge });
  assert.ok(cut.length <= SHARED_MAX + 60, `${cut.length}`);
  assert.match(cut, /\[… \d+ characters left out\]\n$/);
});

test("GitHub's form: the title and model, the body goes by the clipboard", () => {
  assert.deepEqual(guideIssue("AJAZZ AK980 PRO", "3.01"), {
    title: "[Keyboard] AJAZZ AK980 PRO firmware 3.01 — test guide",
    model: "AJAZZ AK980 PRO firmware 3.01",
  });
  assert.deepEqual(guideIssue("AJAZZ AK980 PRO", null), {
    title: "[Keyboard] AJAZZ AK980 PRO — test guide",
    model: "AJAZZ AK980 PRO",
  });
});

test("GitHub's form: the question, its answers and the box are the form's own words", () => {
  const form = readFileSync(new URL("../.github/ISSUE_TEMPLATE/keyboard.yml", import.meta.url), "utf8");
  for (const words of [FORM_QUESTION, FORM_WORKS, FORM_FAILS, FORM_DETAILS]) assert.ok(form.includes(words), words);
  assert.equal(formAnswer(all("worked")), FORM_WORKS);
  assert.equal(formAnswer(withResult(all("worked"), "screen", "skipped")), FORM_WORKS);
  assert.equal(formAnswer(withResult(all("worked"), "macros", "failed")), FORM_FAILS);
});

const K301 = { modelId: "ajazz-ak980-pro", model: "AJAZZ AK980 PRO", firmware: "3.01" };

test("progress belongs to a model on a firmware: another one starts afresh", () => {
  // The first keyboard met is noted; the same one keeps everything.
  let p = withNote(withResult({ ...emptyProgress(), at: 3, opened: true, later: 1 }, "prepare", "worked"), "prepare", "ok");
  p = progressFor(p, K301);
  assert.deepEqual(p.keyboard, K301);
  assert.equal(p.results.prepare, "worked", "kept when nothing was noted yet");
  assert.equal(progressFor(p, { ...K301 }), p, "the same keyboard: the same progress");
  // Another firmware: nothing of the old answers, the invitation's rules
  // start over; only "Don't show again" stays.
  const shared = { ...all("failed"), keyboard: K301, checked: { effect: true }, opened: true, later: 2, shared: true, at: SUMMARY };
  const next = progressFor(shared, { ...K301, firmware: "3.02" });
  assert.deepEqual(next, { ...emptyProgress(), keyboard: { ...K301, firmware: "3.02" } });
  assert.equal(inviteShown(next, ready), true, "the invitation may show again for that firmware");
  const never = progressFor({ ...shared, never: true }, { ...K301, firmware: "3.02" });
  assert.equal(never.never, true);
  assert.equal(inviteShown(never, ready), false);
  // Another model too.
  assert.equal(answered(progressFor(shared, { ...K301, modelId: "other" })), 0);
  // Kept and read back with the rest.
  assert.deepEqual(parseProgress(JSON.parse(JSON.stringify(shared))).keyboard, K301);
  assert.equal(parseProgress({ keyboard: { modelId: "x", model: "", firmware: "3.01" } }).keyboard, null);
});

test("the shared text names the firmware the answers were collected on", () => {
  const progress = { ...all("worked"), keyboard: K301 };
  assert.deepEqual(sharedKeyboard(progress, "AJAZZ AK980 PRO", "3.02"), { model: "AJAZZ AK980 PRO", firmware: "3.01" });
  assert.deepEqual(sharedKeyboard(emptyProgress(), "AJAZZ AK980 PRO", "3.02"), { model: "AJAZZ AK980 PRO", firmware: "3.02" });
  const text = sharedText({ model: "Something else", firmware: "9.99", progress, checks: {}, report: REPORT });
  assert.ok(text.startsWith("Keymotion test guide: AJAZZ AK980 PRO, firmware 3.01\n\n1. "), text);
});

test("the shared text says when the keyboard was the simulator", () => {
  const sim = REPORT.replace(
    "  ajazz-ak980-pro.aa on USB 8039, firmware 3.01\n",
    "  ajazz-ak980-pro.aa on USB 8039, firmware 3.01\n  simulated keyboard (a development build with KEYMOTION_SIM), not a real one\n",
  );
  const text = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress: all("worked"), checks: {}, report: sim });
  assert.ok(text.startsWith("Keymotion test guide: AJAZZ AK980 PRO, firmware 3.01\n(simulated keyboard)\n\n"), text);
  const real = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress: all("worked"), checks: {}, report: REPORT });
  assert.ok(!real.includes("simulated"));
});

// ------------------------------------------------------ the AK980 V2 PRO

const V2 = { modelId: "ajazz-ak980-v2-pro", model: "AJAZZ AK980 V2 PRO", firmware: "1.29" };
const info = (standing, connection = "usb") => ({ connection, trial: standing ? { standing } : null });

test("the guide is for any keyboard on the cable nobody tried, or on a firmware nobody tried", () => {
  assert.equal(guideOffered(info("untested")), true, "the AK980 V2 PRO");
  assert.equal(untested(info("untested")), true, "card C: locked until tried");
  assert.equal(guideOffered(info("new-firmware")), true, "the AK980 PRO on 3.01, a 1.06 board on 1.07");
  assert.equal(untested(info("new-firmware")), false, "card B: no lock");
  assert.equal(guideOffered(info(null)), false, "the AK980 PRO on 1.06");
  assert.equal(guideOffered(info("verified")), false);
  assert.equal(guideOffered(info("untested", "dongle")), false, "not on the cable");
  assert.equal(guideOffered(null), false);
  assert.equal(guideOffered(undefined), false);
});

/** A diagnostics report for the AK980 V2 PRO, its "AA" section as the
 *  simulator's 8802 profile gives it. */
const REPORT_V2 = REPORT.replace(
  '  AJAZZ AK980 PRO (ajazz-ak980-pro), usb, firmware 3.01, product "AK980 PRO"',
  '  AJAZZ AK980 V2 PRO (ajazz-ak980-v2-pro), usb, firmware 1.29, product "AJAZZ AK980 V2 PRO"',
).replace(
  "  ajazz-ak980-pro.aa on USB 8039, firmware 3.01\n",
  "  ajazz-ak980-v2-pro.aa on USB 8802, firmware 1.29\n  parsed: vid 0C45 pid 8802 version 0129 product 000E work mode 0 battery 100\n",
);

test("the AK980 V2 PRO's results name it, its firmware and its product code", () => {
  assert.deepEqual(guideIssue(V2.model, V2.firmware), {
    title: "[Keyboard] AJAZZ AK980 V2 PRO firmware 1.29 — test guide",
    model: "AJAZZ AK980 V2 PRO firmware 1.29",
  });
  const progress = { ...all("worked"), keyboard: V2 };
  const text = sharedText({ model: "AJAZZ AK980 PRO", firmware: "3.01", progress, checks: {}, report: REPORT_V2 });
  assert.ok(text.startsWith("Keymotion test guide: AJAZZ AK980 V2 PRO, firmware 1.29\n\n1. "), text);
  assert.ok(text.includes('"AA" keyboard:\n  ajazz-ak980-v2-pro.aa on USB 8802, firmware 1.29\n'), text);
  // The device information's product code (14 expected) goes as reported.
  assert.ok(text.includes("  parsed: vid 0C45 pid 8802 version 0129 product 000E "), text);
});

test("each keyboard keeps its own progress: an AK980 PRO and an AK980 V2 PRO never mix", () => {
  // The AK980 PRO first: half way, "Not now" once.
  let book = bookFor(emptyBook(), K301);
  assert.equal(book.current, K301.modelId);
  book = withCurrent(book, { ...withResult(currentProgress(book), "prepare", "worked"), later: 1, at: 1 });
  assert.equal(bookFor(book, K301), book, "the same keyboard again: nothing changes");
  // The V2 PRO: its own, fresh progress.
  book = bookFor(book, V2);
  assert.equal(book.current, V2.modelId);
  assert.deepEqual(currentProgress(book), { ...emptyProgress(), keyboard: V2 });
  assert.equal(inviteShown(currentProgress(book), ready), true, "its own invitation");
  book = withCurrent(book, withResult(withResult(currentProgress(book), "prepare", "failed"), "connection", "worked"));
  // Back to the AK980 PRO: where it was left.
  book = bookFor(book, K301);
  let p = currentProgress(book);
  assert.deepEqual(p.results, { prepare: "worked" });
  assert.equal(p.later, 1);
  assert.equal(p.at, 1);
  // And the V2 PRO's answers are still its own.
  p = currentProgress(bookFor(book, V2));
  assert.deepEqual(p.results, { prepare: "failed", connection: "worked" });
  // Another firmware on one starts that one afresh, never the other.
  book = bookFor(book, { ...V2, firmware: "1.30" });
  assert.equal(answered(currentProgress(book)), 0);
  assert.equal(answered(currentProgress(bookFor(book, K301))), 1);
});

test("each keyboard: Don't show again carries to a keyboard met later; a progress from before any keyboard is the first one's", () => {
  let book = bookFor(emptyBook(), K301);
  book = withCurrent(book, { ...currentProgress(book), never: true });
  book = bookFor(book, V2);
  assert.equal(currentProgress(book).never, true);
  assert.equal(inviteShown(currentProgress(book), ready), false);
  // A progress noted before the guide met a keyboard goes to the first one.
  const loose = withCurrent(emptyBook(), { ...emptyProgress(), later: 1 });
  assert.equal(currentProgress(loose).later, 1);
  const met = bookFor(loose, V2);
  assert.equal(currentProgress(met).later, 1);
  assert.deepEqual(currentProgress(met).keyboard, V2);
  assert.deepEqual(Object.keys(met.byModel), [V2.modelId]);
});

test("each keyboard, read back from storage: Keymotion 1.3's progress becomes its keyboard's", () => {
  // 1.3 kept one keyboard's progress.
  const old = { ...withResult(emptyProgress(), "macros", "failed"), keyboard: K301, at: 6 };
  const book = parseBook(JSON.parse(JSON.stringify(old)));
  assert.equal(book.current, K301.modelId);
  assert.deepEqual(currentProgress(book), old);
  assert.equal(currentProgress(parseBook({ later: 1 })).later, 1, "one from before any keyboard");
  for (const raw of [null, undefined, 3, "x", [], { keyboard: { modelId: "Not An Id!", model: "x", firmware: "1" } }]) {
    assert.deepEqual(parseBook(raw), emptyBook());
  }
  // What JSON gives back is what was kept.
  let both = bookFor(book, V2);
  both = withCurrent(both, withNote(currentProgress(both), "screen", "the clock page stayed"));
  assert.deepEqual(parseBook(JSON.parse(JSON.stringify(both))), both);
  // A progress not under its own keyboard's model, or a current model
  // without one, is left out.
  const odd = parseBook({
    current: "constructor",
    byModel: { "ajazz-ak980-pro": { ...old, keyboard: V2 }, [V2.modelId]: { keyboard: V2 }, "": { keyboard: K301 } },
  });
  assert.deepEqual(Object.keys(odd.byModel), [V2.modelId]);
  assert.equal(odd.current, null);
  assert.deepEqual(currentProgress(odd), emptyProgress());
});

// ------------------------------------------- a keyboard without a model file

const F75 = {
  modelId: "family-0c45-800a-aula-f75max",
  model: "AULA F75Max",
  firmware: "1.09",
  steps: stepsFor("family-0c45-800a-aula-f75max", ["lighting", "clock"], false),
};

test("steps opened before the keyboard was on the list count as answered in its guide", () => {
  const features = ["lighting", "per-key-rgb", "keymap", "macros", "clock"];
  const now = { modelId: "board-x", model: "X", firmware: "1.09", steps: stepsFor("board-x", features, false) };
  const trial = { standing: "untested", open: ["effect", "live", "clock"], proven: ["live"], used: [] };
  assert.deepEqual(openedHere(trial), ["effect", "clock"], "what owners saw is nobody's answer here");
  assert.deepEqual(openedHere({ ...trial, used: ["clock"] }), ["effect"], "nor is what was only used");
  // Nothing is locked on a new firmware of a known keyboard: "open" says
  // nothing about what was tried.
  assert.deepEqual(openedHere({ ...trial, standing: "new-firmware" }), []);
  assert.deepEqual(openedHere(null), []);

  // Met for the first time.
  const before = bookFor(emptyBook(), F75);
  const book = bookFor(before, now, openedHere(trial));
  assert.deepEqual(currentProgress(book).results, { effect: "worked", clock: "worked" });
  assert.equal(book.byModel[F75.modelId], before.byModel[F75.modelId], "the old one stays");
  assert.equal(bookFor(book, now, openedHere(trial)), book, "nothing new");

  // Met by an earlier version, which didn't know of the steps: an AULA S75
  // Pro that went from 1.4.1 to 1.4.2. What was answered there stays.
  const empty = bookFor(before, now);
  assert.deepEqual(currentProgress(empty).results, {});
  assert.deepEqual(currentProgress(bookFor(empty, now, openedHere(trial))).results, { effect: "worked", clock: "worked" });
  const answeredThere = withCurrent(empty, withResult(withResult(currentProgress(empty), "effect", "skipped"), "keymap", "failed", "wrong"));
  const filled = currentProgress(bookFor(answeredThere, now, openedHere(trial)));
  assert.deepEqual(filled.results, { effect: "skipped", keymap: "failed", clock: "worked" });
  assert.equal(filled.how.keymap, "wrong");
  // Another firmware is another keyboard, with its own steps open.
  assert.deepEqual(currentProgress(bookFor(answeredThere, { ...now, firmware: "1.10" }, [])).results, {});
});

test("a keyboard has the steps of what it offers", () => {
  const all = ["lighting", "per-key-rgb", "keymap", "macros", "options", "screen", "clock", "battery"];
  assert.equal(stepsFor("ajazz-ak980-v2-pro", all, true, [], true), GUIDE_STEPS, "everything: every step");
  const STEPS = GUIDE_STEPS.filter((s) => s !== "moreEffects");
  assert.deepEqual(stepsFor("ajazz-ak980-v2-pro", all, true), STEPS, "its maker lists no extra effects");
  const without = (...f) => all.filter((x) => !f.includes(x));
  assert.deepEqual(
    stepsFor("aula-f75-max", all, false),
    STEPS.filter((s) => s !== "restore"),
    "no keyboard backups in the 04 xx family",
  );
  assert.deepEqual(
    stepsFor("board-x", without("screen", "clock"), true),
    ["prepare", "effect", "live", "perKey", "keymap", "macros", "restore", "settings"],
    "no screen",
  );
  assert.deepEqual(
    stepsFor("board-x", without("macros"), true),
    STEPS.filter((s) => s !== "macros"),
    "no macros (KD2): the keys still go back from a backup, as trial.rs says",
  );
  assert.deepEqual(
    stepsFor("board-x", without("keymap", "macros", "options"), true),
    ["prepare", "effect", "live", "perKey", "screen", "clock"],
    "no keys, and no backup put back, which would write them",
  );
});

test("a keyboard's own settings are asked about on their card only", () => {
  const features = ["lighting", "keymap", "options"];
  const known = { connection: "usb", trial: { standing: "verified", proven: ["effect", "keymap"], open: ["effect", "keymap"], used: [] } };
  const steps = stepsFor("ajazz-ak820-pro", features, false, ["effect", "live", "keymap"]);
  assert.deepEqual(steps, ["prepare", "settings"]);
  assert.equal(guideFollows(known), true, "the guide has a step for it");
  assert.equal(guideOffered(known), false, "and nothing on the Overview or the Connection page asks for one");
  assert.equal(guideFollows({ connection: "usb", trial: null }), false, "the AK980 PRO on 1.06");
  assert.equal(guideFollows({ ...known, connection: "dongle" }), false);
  assert.deepEqual(openedHere(known.trial), []);
  assert.deepEqual(openedHere({ ...known.trial, open: ["effect", "keymap", "settings"] }), ["settings"]);
  // Someone who finished the guide before the step was there is not asked again.
  const kb = { modelId: "board-aks075", model: "AKS075", firmware: "1.10", steps: ["prepare", "effect", "settings"] };
  const done = { ...emptyProgress(), keyboard: kb, opened: true, results: { prepare: "worked", effect: "worked" } };
  assert.equal(inviteShown(done, ready), false);
  assert.equal(markShown({ ...done, later: 1 }, true), false);
  assert.equal(guideState(done), "partial", "the Connection page says so");
  // Their summary was the ninth screen: now it is the new step.
  assert.equal(openAt({ ...done, at: 9 }), GUIDE_STEPS.indexOf("settings"));
  // Without it, the summary as before.
  const without = { ...done, keyboard: { ...kb, steps: ["prepare", "effect"] }, at: 9 };
  assert.equal(openAt(without), SUMMARY);
});

test("the makers' extra effects are asked about on the Lighting page only", () => {
  const all = ["lighting", "per-key-rgb", "keymap", "macros"];
  const lights = ["effect", "live", "perKey"];
  const steps = stepsFor("board-ace75-keyboard-aa", all, true, lights, true);
  assert.deepEqual(steps, ["prepare", "keymap", "macros", "restore", "moreEffects"]);
  const trial = { standing: "untested", proven: lights, open: lights, used: [] };
  const kb = { modelId: "board-ace75-keyboard-aa", model: "ACE75", firmware: "1.00", steps };
  const p = { ...emptyProgress(), keyboard: kb };
  assert.equal(onlyKeysLeft(p, { connection: "usb", trial }), true, "as without them");
  assert.deepEqual(openedHere({ ...trial, open: [...lights, "moreEffects"] }), ["moreEffects"]);
  // Who finished the guide on 1.4.2 is asked nothing, and finds the step.
  const results = { prepare: "worked", keymap: "worked", macros: "worked", restore: "worked" };
  const done = { ...p, opened: true, results, at: 9 };
  assert.equal(inviteShown(done, ready), false);
  assert.equal(markShown({ ...done, later: 1 }, true), false);
  assert.equal(openAt(done), GUIDE_STEPS.indexOf("moreEffects"));
  // Once owners saw them, there is nothing to ask.
  assert.ok(!stepsFor(kb.modelId, all, true, [...lights, "moreEffects"], true).includes("moreEffects"));
  assert.ok(!stepsFor(kb.modelId, ["keymap"], true, [], true).includes("moreEffects"), "no lights");
});

test("a step the user said didn't work is the guide's again", () => {
  // catch.rs leaves it out of `proven` then.
  const all = ["lighting", "per-key-rgb", "keymap", "macros", "screen", "clock"];
  const steps = stepsFor("ajazz-ak980-v2-pro", all, true, ["live", "perKey", "screen", "clock"]);
  assert.ok(steps.includes("effect"));
});

test("what owners already saw work is not a step; with only keys left, no card asks", () => {
  const all = ["lighting", "per-key-rgb", "keymap", "macros", "screen", "clock"];
  const proven = ["effect", "live", "perKey", "screen", "clock"];
  const steps = stepsFor("ajazz-ak980-v2-pro", all, true, proven);
  assert.deepEqual(steps, ["prepare", "keymap", "macros", "restore"]);
  const kb = { modelId: "ajazz-ak980-v2-pro", model: "V2 PRO", firmware: "1.29" };
  const p = { ...emptyProgress(), keyboard: { ...kb, steps } };
  const trial = (proven) => ({ connection: "usb", trial: { standing: "untested", proven } });
  assert.equal(onlyKeysLeft(p, trial(proven)), true);
  assert.equal(onlyKeysLeft({ ...p, keyboard: kb }, trial([])), false, "nothing seen by anyone: the card asks");
  const lights = stepsFor("ajazz-ak980-v2-pro", all, true, ["effect"]);
  assert.equal(onlyKeysLeft({ ...p, keyboard: { ...kb, steps: lights } }, trial(["effect"])), false);
  assert.equal(onlyKeysLeft(p, null), false);
});

test("a keyboard without a model file has only the steps it offers", () => {
  assert.deepEqual(F75.steps, ["prepare", "effect", "clock"]);
  assert.deepEqual(stepsFor(F75.modelId, ["lighting"], false), ["prepare", "effect"]);
  assert.equal(stepsOf(emptyProgress()), GUIDE_STEPS);

  let p = progressFor(emptyProgress(), F75);
  assert.equal(openAt(p), INTRO);
  p = { ...p, opened: true, at: 0 };
  assert.equal(nextAt(p), null, "the first step waits");
  const effect = GUIDE_STEPS.indexOf("effect");
  const clock = GUIDE_STEPS.indexOf("clock");
  assert.equal(nextAt(p, true), effect);
  p = withResult({ ...withResult(p, "prepare", "worked"), at: effect }, "effect", "worked");
  assert.equal(nextAt(p), clock, "nothing between them");
  assert.deepEqual([screenNumber(INTRO, F75.steps), screenNumber(0, F75.steps), screenNumber(effect, F75.steps), screenNumber(clock, F75.steps)], [1, 2, 3, 4]);
  assert.deepEqual([before(p, SUMMARY), before(p, clock), before(p, effect), before(p, 0)], [clock, effect, 0, INTRO]);
  assert.equal(after(p, clock), SUMMARY);
  assert.equal(guideState(p), "partial");
  p = withResult({ ...p, at: clock }, "clock", "skipped");
  assert.equal(guideState(p), "done");
  assert.equal(openAt(p), SUMMARY);
});

test("its steps are kept, and follow what it offers", () => {
  const p = { ...progressFor(emptyProgress(), F75), opened: true, at: GUIDE_STEPS.indexOf("clock") };
  assert.deepEqual(parseProgress(JSON.parse(JSON.stringify(p))), p);
  // A step left behind, and one no longer offered.
  const odd = parseProgress({ ...p, keyboard: { ...F75, steps: ["effect", "teleport", 3] } });
  assert.deepEqual(odd.keyboard.steps, ["effect"]);
  assert.equal(openAt(odd), GUIDE_STEPS.indexOf("effect"), "a step it doesn't have: the first it has");
  const less = progressFor(p, { ...F75, steps: ["prepare", "effect"] });
  assert.deepEqual(stepsOf(less), ["prepare", "effect"]);
  assert.equal(progressFor(p, { ...F75 }), p, "nothing changed");
});

test("\"Worked\" can be chosen once something was saved on the step", () => {
  for (const step of UNLOCK_STEPS) {
    assert.equal(mayHaveWorked(step, null, null), false, step);
    assert.equal(mayHaveWorked(step, step, null), true, step);
    assert.equal(mayHaveWorked(step, null, "worked"), true, "an answer that is there stays");
    assert.equal(mayHaveWorked(step, null, "failed"), false);
    const other = UNLOCK_STEPS.find((s) => s !== step);
    assert.equal(mayHaveWorked(step, other, null), false, "a save on another step is not this one's");
  }
  assert.equal(mayHaveWorked("prepare", null, null), true, "the backup has a check of its own");
  // Kept with the progress, for the results; nothing else is taken for one.
  const p = withDone(emptyProgress(), "macros");
  assert.deepEqual(parseProgress(JSON.parse(JSON.stringify(p))).done, { macros: true });
  assert.deepEqual(parseProgress({ done: { macros: 1, prepare: true, nope: true } }).done, {});
});

test("a save that ended in an error is told as one, until one goes well", () => {
  let p = withDone(emptyProgress(), "effect", "error");
  assert.deepEqual(parseProgress(JSON.parse(JSON.stringify(p))).done, { effect: "error" });
  assert.equal(withDone(p, "effect", "error"), p, "once");
  const line = (q) => sharedText({ model: "x", firmware: "1.00", progress: q, checks: {}, report: "", trial: null }).split("\n").find((l) => l.includes("Lighting effect"));
  assert.match(line(withResult(p, "effect", "worked")), /worked\. A save on this step ended in an error\. It worked all the same, its owner says\.$/);
  assert.match(line(withResult(p, "effect", "failed", "nothing")), /A save on this step ended in an error\.$/);
  p = withDone(p, "effect");
  assert.equal(withDone(p, "effect", "error"), p, "a later error takes nothing back");
  assert.match(line(withResult(p, "effect", "worked")), /worked\. Saved on this step\.$/);
});

test("\"Nothing happened\" to what was only chosen is no answer", () => {
  for (const step of ["effect", "perKey", "moreEffects"]) {
    assert.ok(onlyChosen(step, null) && onlyChosen(step, null, "nothing"), step);
    for (const how of ["wrong", "stuck", "other"]) assert.ok(!onlyChosen(step, null, how), `${step}: ${how} always counts`);
    assert.ok(!onlyChosen(step, step, "nothing"), `${step}: saved, and nothing happened`);
  }
  for (const step of GUIDE_STEPS.filter((s) => !["effect", "perKey", "moreEffects"].includes(s))) assert.ok(!onlyChosen(step, null, "nothing"), step);
  // A step saved on before asks for another save, not for the first.
  const p = withDone(withDone(emptyProgress(), "effect"), "clock");
  assert.ok(savedBefore(p, "effect") && !savedBefore(p, "perKey") && !savedBefore(p, "clock"));
});

test("an answer the backend did not take goes back", () => {
  assert.ok(refusedAnswer("nothing was saved on this step yet: macros"));
  assert.ok(refusedAnswer(new Error("the guide has not tried this keyboard's own settings yet")));
  assert.ok(!refusedAnswer("answers not saved: disk full"), "that one is kept, for this session");
  const p = withNote(withResult(withResult(emptyProgress(), "effect", "worked"), "macros", "failed", "wrong"), "macros", "a word");
  const q = withoutResult(p, "macros");
  assert.deepEqual([q.results, q.how, q.notes], [{ effect: "worked" }, {}, { macros: "a word" }]);
});

test("its shared text speaks of no backup and no other step", () => {
  let p = progressFor(emptyProgress(), F75);
  p = withResult(withResult(p, "prepare", "worked"), "effect", "worked");
  const text = sharedText({ model: "x", firmware: null, progress: p, checks: { prepare: true }, report: "", trial: { standing: "untested", open: ["effect"] } });
  assert.match(text, /AULA F75Max, firmware 1\.09/);
  assert.match(text, /without a model file/);
  assert.match(text, /1\. Other programs closed: worked\.\n2\. Lighting effect: worked\. No save seen on this step\.\n3\. Clock: not answered\./);
  assert.doesNotMatch(text, /[Bb]ackup|Macros|Key mapping/);
});

test("the guide asks for a key that every listed keyboard has", () => {
  const list = JSON.parse(readFileSync(new URL("../crates/kb-devices/boards.json", import.meta.url), "utf8"));
  const key = new Map(list.keys.map(([hid, , , id, label]) => [hid, { id, label }]));
  const asked = { perKey: new Set(), keymap: new Set() };
  for (const b of list.boards) {
    const keys = list.layouts[b.layout].map(([hid]) => key.get(hid));
    for (const step of ["perKey", "keymap"]) {
      const said = guideKey(step, keys);
      asked[step].add(said);
      const usual = step === "perKey" ? "esc" : "f12";
      if (said === null) assert.ok(keys.some((k) => k.id === usual), `${b.id}: ${step}`);
      else assert.ok(keys.some((k) => k.id === said || k.label === said), `${b.id}: ${step} asks for ${said}`);
    }
  }
  assert.deepEqual([...asked.keymap].sort(), ["Backspace", "caps", null].sort());
  assert.ok(asked.perKey.size >= 2);
  assert.equal(guideKey("effect", []), null);
  assert.equal(guideKey("perKey", undefined), null);
});
