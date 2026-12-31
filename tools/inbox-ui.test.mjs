// node --test tools/inbox-ui.test.mjs
// The inbox's rules on the app's side (app/src/lib/inboxRules.ts and
// errorRules.ts; Node runs the TypeScript files as they are): a message's
// button shows only for an action this version knows, and opens only the
// project's own pages, even if the backend's check were to let another
// address through; a survey answer's error codes get their own words.
import assert from "node:assert/strict";
import { test } from "node:test";
import { EXPECTED, errorRule, reportText } from "../app/src/lib/errorRules.ts";
import { allowedLink, answerStands, cardAfter, filterItems, inboxAction, knownKind, paragraphs, previewLine, settingsShow } from "../app/src/lib/inboxRules.ts";

const PAGES = ["overview", "profiles", "connection", "settings"];

test("the project's own site and repository are allowed", () => {
  for (const url of [
    "https://cebersaban44-rgb.github.io/keymotion/",
    "https://cebersaban44-rgb.github.io/keymotion/tr/guide/inbox/",
    "https://github.com/cebersaban44-rgb/keymotion",
    "https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.0",
    "https://github.com/cebersaban44-rgb/keymotion?tab=readme",
    "https://github.com/cebersaban44-rgb/keymotion#readme",
  ]) {
    assert.ok(allowedLink(url), url);
  }
});

test("any other address is refused", () => {
  for (const url of [
    "",
    "https://example.com/",
    "http://cebersaban44-rgb.github.io/keymotion/",
    "https://cebersaban44-rgb.github.io/keymotion",
    "https://cebersaban44-rgb.github.io/other/",
    "https://cebersaban44-rgb.github.io/keymotion/../other/",
    "https://cebersaban44-rgb.github.io/keymotion/%2e%2e/other/",
    "https://github.com/cebersaban44-rgb/keymotion-evil",
    "https://github.com/cebersaban44-rgb/keymotion.evil.com/",
    "https://github.com/cebersaban44-rgb/keymotion/../other",
    "https://github.com/cebersaban44-rgb/keymotion\\@evil.com",
    "https://github.com/cebersaban44-rgb/keymotion @evil.com",
    "https://github.com.evil.com/cebersaban44-rgb/keymotion",
    "javascript:alert(1)",
    "file:///C:/Windows/System32/calc.exe",
  ]) {
    assert.equal(allowedLink(url), null, url);
  }
});

test("writing back: the errors read like an answer's, and a report no longer kept says so", () => {
  const key = (raw) => errorRule(raw).key;
  assert.equal(key("answer offline: dns error"), "err.survey.offline");
  assert.equal(key("answer busy"), "err.survey.busy");
  assert.equal(key("answer too many"), "err.survey.tooMany");
  assert.equal(key("answer gone"), "err.answer.gone");
  assert.equal(key("answer refused: 400 text"), "err.survey.failed");
  assert.ok(EXPECTED.has("err.answer.gone"));
});

test("a known action shows, an unknown or disallowed one is hidden", () => {
  assert.deepEqual(inboxAction("page:profiles", PAGES), { kind: "page", page: "profiles", section: null });
  // As sign.mjs allows: a section of a page (Settings › About).
  assert.deepEqual(inboxAction("page:settings/about", PAGES), { kind: "page", page: "settings", section: "about" });
  assert.deepEqual(inboxAction("guide", PAGES), { kind: "guide" });
  assert.deepEqual(inboxAction("update", PAGES), { kind: "update" });
  assert.deepEqual(inboxAction("report:12", PAGES), { kind: "report", id: "12" });
  assert.deepEqual(inboxAction("url:https://github.com/cebersaban44-rgb/keymotion/releases", PAGES), {
    kind: "url",
    url: "https://github.com/cebersaban44-rgb/keymotion/releases",
  });
  for (const action of ["page:nowhere", "page:", "page:Profiles", "page:../settings", "page:settings/", "page:settings/a/b", "page:nowhere/about", "url:https://example.com/", "report:", "report:a b", "open:x", "guide:now", "", ":", "updates"]) {
    assert.equal(inboxAction(action, PAGES), null, action);
  }
});

test("a kind this version doesn't know is a plain message", () => {
  assert.equal(knownKind("survey"), "survey");
  assert.equal(knownKind("poll"), "other");
});

test("plain text: a blank line between paragraphs, line breaks kept inside one", () => {
  assert.deepEqual(paragraphs("One\nline two\n\n  Second \r\n\r\nThird"), ["One\nline two", "Second", "Third"]);
  assert.equal(previewLine("A  first\n\nline"), "A first line");
  assert.equal(previewLine("x".repeat(200), 10), `${"x".repeat(9)}…`);
});

const item = (id, kind, publishedMs, more = {}) => ({ id, kind, publishedMs, read: false, important: false, ...more });

test("the card a message still owes comes once, and not over the inbox", () => {
  const a = { id: "a", kind: "news" };
  const b = { id: "b", kind: "reply" };
  assert.equal(cardAfter(null, a, null, false), a, "it came while the window was closed");
  assert.equal(cardAfter(a, null, null, false), a, "on screen, it isn't owed any more and stays");
  assert.equal(cardAfter(a, b, null, false), b, "the newest one");
  assert.equal(cardAfter(null, a, "a", false), null, "an answer on its way when it was closed");
  assert.equal(cardAfter(null, b, "a", false), b);
  assert.equal(cardAfter(null, a, null, true), null, "the list shows it");
  assert.equal(cardAfter(null, null, null, false), null);
  // An important notice stays until it is closed; the others come after it.
  const alert = { id: "c", kind: "alert" };
  assert.equal(cardAfter(alert, b, null, false), alert);
  assert.equal(cardAfter(b, alert, null, false), alert);
  const newer = { id: "d", kind: "alert" };
  assert.equal(cardAfter(alert, newer, null, false), newer);
  // Its question was just answered: the card stays to say so.
  assert.equal(cardAfter(a, b, null, false, "a"), a);
  assert.equal(cardAfter(a, b, null, false, "c"), b);
  assert.equal(cardAfter(null, b, null, false, "a"), b);
  assert.equal(cardAfter(a, alert, null, false, "a"), alert, "an important notice doesn't wait");
});

test("the answer about Windows notifications is said while the setting is still that", () => {
  const settings = (newsNotice) => ({ announcements: "on", windowsNotice: true, newsNotice });
  const yes = { id: "a", on: true };
  assert.equal(answerStands(yes, settings(true)), yes);
  assert.equal(answerStands(yes, settings(false)), null, "turned off in Settings or on a notification");
  assert.equal(answerStands(yes, settings(null)), yes, "a state from before it was saved");
  assert.equal(answerStands(null, settings(true)), null);
});

test("the filters, newest first; under Unread the open message stays", () => {
  const items = [item("a", "news", 1, { read: true }), item("b", "survey", 3), item("c", "reply", 2), item("d", "reply", 4, { read: true })];
  assert.deepEqual(filterItems(items, "all", null).map((i) => i.id), ["d", "b", "c", "a"]);
  assert.deepEqual(filterItems(items, "unread", null).map((i) => i.id), ["b", "c"]);
  assert.deepEqual(filterItems(items, "unread", "d").map((i) => i.id), ["d", "b", "c"]);
  assert.deepEqual(filterItems(items, "surveys", null).map((i) => i.id), ["b"]);
  assert.deepEqual(filterItems(items, "replies", null).map((i) => i.id), ["d", "c"]);
});

test("Announcements and surveys: replies, support news and important notices always come", () => {
  const on = { announcements: "on", windowsNotice: true };
  const important = { announcements: "important", windowsNotice: true };
  const off = { announcements: "off", windowsNotice: true };
  for (const kind of ["reply", "support", "alert"]) {
    assert.ok(settingsShow({ kind, important: false }, off), kind);
  }
  // A kind this version doesn't know ("other", or one the backend passes on
  // as it is) follows the setting like an announcement.
  for (const kind of ["news", "survey", "invite", "other", "poll-v2"]) {
    assert.ok(settingsShow({ kind, important: false }, on), kind);
    assert.equal(settingsShow({ kind, important: false }, important), false, kind);
    assert.ok(settingsShow({ kind, important: true }, important), kind);
    assert.equal(settingsShow({ kind, important: true }, off), false, kind);
  }
});

test("a survey answer's error codes: their own words; only the unexpected ones offer a report", () => {
  const cases = [
    ["survey offline: error sending request: operation timed out", "err.survey.offline", true],
    ["survey busy", "err.survey.busy", true],
    ["survey closed", "err.survey.closed", true],
    ["survey other account", "err.survey.otherAccount", true],
    ["survey too many", "err.survey.tooMany", true],
    ["survey unknown", "err.survey.failed", false],
    ["survey options", "err.survey.failed", false],
    ["survey refused: 400 bad answer", "err.survey.failed", false],
  ];
  for (const [raw, key, expected] of cases) {
    assert.equal(errorRule(raw).key, key, raw);
    assert.equal(EXPECTED.has(key), expected, raw);
    assert.equal(reportText(raw), expected ? null : raw, raw);
  }
});
