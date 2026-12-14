// node --test tools/inbox/message.test.mjs
// The inbox's messages document (gelen kutusu plan §2): what sign.mjs
// refuses to sign, what it only warns about, and message.mjs's preview and
// frequency warnings.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { check, frequencyWarnings, issuedWarnings, preview } from "./message.mjs";
import { allowedUrl, checkMessages, LIMITS, prepare, servedBytes } from "./sign.mjs";

const NOW = Date.parse("2026-12-15T12:00:00Z");
const EXAMPLE = fileURLToPath(new URL("./messages.example.json", import.meta.url));

const news = (extra = {}) => ({
  id: "2026-12-15-tip-profiles",
  type: "news",
  published: "2026-12-15T10:00:00Z",
  title: { en: "Profiles", tr: "Profiller" },
  body: { en: "Text.\n\nMore text.", tr: "Metin.\n\nDaha fazla metin." },
  ...extra,
});
const survey = (extra = {}, surveyExtra = {}) => ({
  id: "2026-12-15-survey",
  type: "survey",
  published: "2026-12-15T10:00:00Z",
  title: { en: "Next?", tr: "Sırada ne?" },
  body: { en: "One question.", tr: "Tek soru." },
  survey: {
    question: { en: "Which?", tr: "Hangisi?" },
    kind: "single",
    options: [
      { id: "weather", label: { en: "Weather", tr: "Hava durumu" } },
      { id: "lighting", label: { en: "Lighting", tr: "Işık" } },
    ],
    comment: true,
    closes: "2026-12-21T23:59:59Z",
    ...surveyExtra,
  },
  ...extra,
});
const doc = (messages) => ({ v: 1, issued: "2026-12-15T10:00:00Z", messages });
const sign = (messages, warn) => prepare(doc(messages), "messages", NOW, warn);
/** The errors and warnings for one message list. */
const result = (messages) => checkMessages(messages, NOW);
const errorsOf = (messages) => result(messages).errors.join("\n");

test("the example signs with no errors or warnings, kind first", () => {
  const example = JSON.parse(readFileSync(EXAMPLE, "utf8"));
  const warnings = [];
  const body = JSON.parse(prepare(example, "messages", Date.parse(example.issued), (w) => warnings.push(w)));
  assert.deepEqual(Object.keys(body), ["v", "kind", "issued", "messages"]);
  assert.equal(body.kind, "messages");
  assert.deepEqual(warnings, []);
  assert.deepEqual(frequencyWarnings(example.messages), []);
});

test("a valid list signs, survey and all, every field kept as written", () => {
  const list = [news({ priority: "important", expires: null, target: { app: ">=1.4.0", channel: "store", models: ["ajazz-ak980-pro"] } }), survey()];
  assert.deepEqual(JSON.parse(sign(list)).messages, list);
  assert.deepEqual(result(list), { errors: [], warnings: [] });
});

test("ids: the format the Worker takes answers for, and no two the same", () => {
  for (const id of ["Tip", "-tip", "tip_1", "a".repeat(81), "", 5, undefined]) {
    assert.match(errorsOf([news({ id })]), /"id" must be lower-case/, String(id));
  }
  assert.equal(errorsOf([news({ id: "a".repeat(80) })]), "");
  assert.match(errorsOf([news(), survey({ id: news().id })]), /"id" 2026-12-15-tip-profiles is used twice/);
  assert.throws(() => sign([news(), news()]), /used twice/);
});

test("an unknown type is a warning, not an error; a missing one is an error", () => {
  const warnings = [];
  assert.equal(JSON.parse(sign([news({ type: "poll" })], (w) => warnings.push(w))).messages[0].type, "poll");
  assert.match(warnings.join("\n"), /type "poll" is not one the app knows.*plain message/);
  for (const type of ["reply", "support", "news", "alert", "invite"]) assert.deepEqual(result([news({ type })]), { errors: [], warnings: [] }, type);
  assert.match(errorsOf([news({ type: undefined })]), /"type" is missing/);
});

test("en and tr are required in titles, bodies, survey questions and option labels, and action labels", () => {
  assert.match(errorsOf([news({ title: { en: "Only English" } })]), /title\.tr is required/);
  assert.match(errorsOf([news({ body: { tr: "Yalnız Türkçe" } })]), /body\.en is required/);
  assert.match(errorsOf([news({ title: "Profiles" })]), /title needs a text per language/);
  assert.match(errorsOf([survey({}, { question: { en: "Which?" } })]), /survey\.question\.tr is required/);
  assert.match(
    errorsOf([survey({}, { options: [{ id: "a", label: { tr: "A" } }, { id: "b", label: { en: "B", tr: "B" } }] })]),
    /survey\.options\[0\]\.label\.en is required/,
  );
  assert.match(errorsOf([news({ actions: [{ label: { en: "Open" }, do: "guide" }] })]), /actions\[0\]\.label\.tr is required/);
  // Other languages are optional, but never empty (the app would show nothing instead of English).
  assert.equal(errorsOf([news({ title: { en: "A", tr: "B", ru: "В", "zh-CN": "乙" } })]), "");
  assert.match(errorsOf([news({ title: { en: "A", tr: "B", ru: "" } })]), /title\.ru is empty/);
  assert.match(result([news({ title: { en: "A", tr: "B", "zh-cn": "乙" } })]).warnings.join("\n"), /title\.zh-cn: the app has no such language/);
});

test("titles up to 120 characters, bodies up to 4000, counted as characters", () => {
  assert.equal(errorsOf([news({ title: { en: "x".repeat(LIMITS.title), tr: "ş".repeat(LIMITS.title) } })]), "");
  // 120 emoji are 240 UTF-16 units, still 120 characters.
  assert.equal(errorsOf([news({ title: { en: "😀".repeat(120), tr: "x" } })]), "");
  assert.match(errorsOf([news({ title: { en: "x".repeat(121), tr: "x" } })]), /title\.en is 121 characters; at most 120/);
  assert.equal(errorsOf([news({ body: { en: "x".repeat(LIMITS.body), tr: "x" } })]), "");
  assert.match(errorsOf([news({ body: { en: "x", tr: "x".repeat(4001) } })]), /body\.tr is 4001 characters; at most 4000/);
});

test("at most 50 messages and 256 KiB", () => {
  const many = (n) => Array.from({ length: n }, (_, i) => news({ id: `m-${i}` }));
  assert.equal(errorsOf(many(50)), "");
  assert.match(errorsOf(many(51)), /51 messages; at most 50/);
  // 12 messages of 4000 three-byte characters in two languages: over 256 KiB.
  const big = Array.from({ length: 12 }, (_, i) => news({ id: `big-${i}`, body: { en: "€".repeat(4000), tr: "€".repeat(4000) } }));
  assert.equal(errorsOf(big), "");
  assert.throws(() => sign(big), /bytes; at most 262144/);
  assert.doesNotThrow(() => sign(big.slice(0, 5)));
});

test("the list as the Worker serves it stays under 400 KiB (the app takes 512 KiB)", () => {
  // Quotes double once in the signed text and again in the Worker's reply:
  // under 256 KiB signed, over 400 KiB served.
  const quoted = Array.from({ length: 40 }, (_, i) => news({ id: `q-${i}`, body: { en: '"'.repeat(1500), tr: '"'.repeat(1500) } }));
  const text = JSON.stringify({ v: 1, kind: "messages", ...doc(quoted) });
  assert.ok(Buffer.byteLength(text) < LIMITS.bytes, "the signed text is under 256 KiB");
  assert.ok(servedBytes(text) > LIMITS.served);
  assert.equal(errorsOf(quoted), "", "each message is fine on its own");
  assert.throws(() => sign(quoted), /The Worker would serve the document as \d+ bytes.*at most 409600 \(400 KiB\)/);
  assert.doesNotThrow(() => sign(quoted.slice(0, 25)));
  // What the Worker sends: the signed text as a JSON string beside the signature.
  const served = JSON.stringify({ body: '{"a":"b\n"}', sig: "x".repeat(88) });
  assert.equal(servedBytes('{"a":"b\n"}'), Buffer.byteLength(served));
  assert.equal(LIMITS.served, 400 * 1024);
});

test("url: actions only open the site or the repository", () => {
  for (const ok of [
    "https://cebersaban44-rgb.github.io/keymotion/",
    "https://cebersaban44-rgb.github.io/keymotion/tr/guide/inbox/",
    "https://cebersaban44-rgb.github.io/keymotion/guide/?a=1#part",
    "https://github.com/cebersaban44-rgb/keymotion",
    "https://github.com/cebersaban44-rgb/keymotion/discussions/12",
    "https://github.com/cebersaban44-rgb/keymotion#readme",
  ]) {
    assert.equal(allowedUrl(ok), true, ok);
    assert.equal(errorsOf([news({ actions: [{ label: { en: "Open", tr: "Aç" }, do: `url:${ok}` }] })]), "", ok);
  }
  for (const bad of [
    "http://cebersaban44-rgb.github.io/keymotion/",
    "https://cebersaban44-rgb.github.io/keymotion",
    "https://cebersaban44-rgb.github.io/other/",
    "https://cebersaban44-rgb.github.io/keymotion/../other/",
    "https://cebersaban44-rgb.github.io/keymotion/%2e%2e/other/",
    "https://github.com/cebersaban44-rgb/keymotion-inbox",
    "https://github.com/cebersaban44-rgb/keymotion.evil.example",
    // The app can't open a query on the repository's address, so it hides that button.
    "https://github.com/cebersaban44-rgb/keymotion?tab=readme",
    "https://github.com/cebersaban44-rgb/keymotion/../keymotion-inbox",
    "https://github.com/cebersaban44-rgb/keymotion\\..\\keymotion-inbox",
    "https://github.com/cebersaban44-rgb/keymotion/ x",
    "https://github.com.evil.example/cebersaban44-rgb/keymotion",
    "https://evil.example/https://github.com/cebersaban44-rgb/keymotion",
    "javascript:alert(1)",
    "",
  ]) {
    assert.equal(allowedUrl(bad), false, bad);
    assert.match(errorsOf([news({ actions: [{ label: { en: "Open", tr: "Aç" }, do: `url:${bad}` }] })]), /may only open an address under/, bad);
  }
});

test("actions: page:, guide, update and url: only", () => {
  const act = (d) => errorsOf([news({ actions: [{ label: { en: "Go", tr: "Git" }, do: d }] })]);
  for (const d of ["page:profiles", "page:settings", "guide", "update"]) assert.equal(act(d), "", d);
  assert.match(act("report:12"), /only for the app's own reply items/);
  assert.match(act("page:"), /needs a page id/);
  assert.match(act("page:Profiles"), /needs a page id/);
  for (const d of ["open:profiles", "guide:1", "updates", "https://github.com/cebersaban44-rgb/keymotion", 5]) {
    assert.match(act(d), /is not one the app knows|is not a text/, String(d));
  }
  assert.match(errorsOf([news({ actions: { do: "guide" } })]), /"actions" must be a list/);
  assert.match(errorsOf([news({ actions: [{ label: { en: "Go", tr: "Git" }, do: "guide", url: "x" }] })]), /unknown field actions\[0\]\.url/);
});

test("surveys: kind, options, comment and an RFC 3339 closing time", () => {
  assert.match(errorsOf([survey({}, { kind: "poll" })]), /survey\.kind is single, multi, scale/);
  assert.equal(errorsOf([survey({}, { kind: "multi" })]), "");
  // A scale needs no options (1 to 5); single and multi need two to ten.
  assert.equal(errorsOf([survey({}, { kind: "scale", options: undefined })]), "");
  assert.match(errorsOf([survey({}, { options: [{ id: "only", label: { en: "A", tr: "A" } }] })]), /must list 2–10 options/);
  const eleven = Array.from({ length: 11 }, (_, i) => ({ id: `o${i}`, label: { en: "A", tr: "A" } }));
  assert.match(errorsOf([survey({}, { options: eleven })]), /must list 2–10 options/);
  assert.match(errorsOf([survey({}, { options: [{ id: "Bad id", label: { en: "A", tr: "A" } }, { id: "b", label: { en: "B", tr: "B" } }] })]), /options\[0\]\.id must be 1–40/);
  assert.match(errorsOf([survey({}, { options: [{ id: "a", label: { en: "A", tr: "A" } }, { id: "a", label: { en: "B", tr: "B" } }] })]), /id a is used twice/);
  assert.match(errorsOf([survey({}, { comment: "yes" })]), /survey\.comment is true or false/);
  for (const closes of ["2026-12-21", "2026-12-21 23:59:59Z", "tomorrow", "2026-12-21T23:59Z", "2026-13-01T00:00:00Z", undefined]) {
    assert.match(errorsOf([survey({}, { closes })]), /survey\.closes must be an RFC 3339 time/, String(closes));
  }
  assert.equal(errorsOf([survey({}, { closes: "2026-12-22T01:59:59.5+02:00" })]), "");
  assert.match(errorsOf([survey({ survey: undefined })]), /a "survey" message needs a "survey"/);
  assert.match(result([survey({}, { closes: "2026-12-15T11:00:00Z" })]).warnings.join("\n"), /survey\.closes has passed/);
  assert.match(errorsOf([survey({}, { anonymous: true })]), /unknown field survey\.anonymous/);
});

test("times, priority, unknown fields and targets", () => {
  assert.match(errorsOf([news({ published: undefined })]), /"published" must be an RFC 3339 time/);
  assert.match(errorsOf([news({ expires: "next week" })]), /"expires" must be null or an RFC 3339 time/);
  assert.match(result([news({ expires: "2026-12-15T11:00:00Z" })]).warnings.join("\n"), /"expires" has passed/);
  assert.match(errorsOf([news({ priority: "urgent" })]), /"priority" is normal or important/);
  assert.match(errorsOf([news({ expiers: null })]), /unknown field expiers; a misspelling/);
  // An unknown target field hides the message from everyone in the app: refused here.
  assert.match(errorsOf([news({ target: { model: ["ak980"] } })]), /unknown field target\.model/);
  assert.match(errorsOf([news({ target: { models: "ak980" } })]), /target\.models must be a list of texts/);
  assert.match(errorsOf([news({ target: { channel: "steam" } })]), /target\.channel is null, store or github/);
  assert.equal(errorsOf([news({ target: { models: [], brands: [], firmware: [], app: null, languages: [], channel: null, requested: [] } })]), "");
  assert.match(errorsOf([news(), "text"]), /messages\[1\] is not an object/);
});

test("target.app: a range the app can't read is refused, since the app would show the message to no one", () => {
  for (const app of [">=1.4.0", ">=1.4.0, <2.0.0", ">=1.4.0 <2.0.0", "~1.4", "1.*", ">=1.5.0-beta.1"]) {
    assert.equal(errorsOf([news({ target: { app } })]), "", app);
  }
  for (const app of ["1.4 || 1.5", "1.4.0 - 1.6.0", "v1.4.0", "latest", ">=1.4.0-", "1.*.3"]) {
    assert.match(errorsOf([news({ target: { app } })]), /target\.app ".*" is not a range the app reads/, app);
  }
  assert.match(errorsOf([news({ target: { app: "  " } })]), /target\.app must be null or a version range/);
  assert.match(errorsOf([news({ target: { app: 1.4 } })]), /target\.app must be null or a version range/);
  assert.throws(() => sign([news({ target: { app: ">=1.4 || >=2" } })]), /not a range the app reads/);
});

test("frequency: at most one news a week and one survey a month, by published", () => {
  const at = (days) => new Date(NOW + days * 86_400_000).toISOString();
  assert.deepEqual(frequencyWarnings([news({ id: "a", published: at(0) }), news({ id: "b", published: at(7) })]), []);
  assert.match(frequencyWarnings([news({ id: "a", published: at(0) }), news({ id: "b", published: at(3) })]).join(), /More than one news in 7 days: a and b are 3\.0 days apart/);
  // Order in the file doesn't matter; other types don't count.
  assert.equal(frequencyWarnings([news({ id: "b", published: at(6) }), news({ id: "x", type: "alert", published: at(1) }), news({ id: "a", published: at(0) })]).length, 1);
  assert.deepEqual(frequencyWarnings([survey({ id: "s1", published: at(0) }), survey({ id: "s2", published: at(30) })]), []);
  assert.match(frequencyWarnings([survey({ id: "s1", published: at(0) }), survey({ id: "s2", published: at(20) })]).join(), /More than one survey in 30 days: s1 and s2/);
  // check() reports them as warnings: the document still signs.
  const drafted = check(JSON.stringify(doc([news({ id: "a" }), news({ id: "b", published: "2026-12-15T11:00:00Z" })])), { now: NOW });
  assert.deepEqual(drafted.errors, []);
  assert.match(drafted.warnings.join(), /More than one news in 7 days/);
});

test("issued: a warning when it is an hour old or more, or not after the live list's", () => {
  const hour = 3_600_000;
  const at = (ms) => new Date(ms).toISOString().replace(".000", "");
  assert.deepEqual(issuedWarnings(at(NOW), NOW), []);
  assert.deepEqual(issuedWarnings(at(NOW - hour + 1000), NOW), [], "under an hour");
  assert.match(issuedWarnings(at(NOW - hour), NOW).join(), /an hour old or more.*ignore one older than or equal to the live list's/);
  assert.match(issuedWarnings(at(NOW), NOW, at(NOW)).join(), /is not after the live list's.*ignore this one/);
  assert.match(issuedWarnings(at(NOW - 1000), NOW, at(NOW)).join(), /not after the live list's/);
  assert.deepEqual(issuedWarnings(at(NOW), NOW, at(NOW - 1000)), [], "after the live one");
  assert.deepEqual(issuedWarnings("soon", NOW), [], "sign.mjs refuses that itself");
  // check() reports it, and the document still signs.
  const old = check(JSON.stringify({ ...doc([news()]), issued: at(NOW - 3 * hour) }), { now: NOW });
  assert.deepEqual(old.errors, []);
  assert.match(old.warnings.join(), /an hour old or more/);
  const fresh = check(JSON.stringify({ ...doc([news()]), issued: at(NOW) }), { now: NOW, live: at(NOW + 1000) });
  assert.deepEqual(fresh.errors, []);
  assert.match(fresh.warnings.join(), /not after the live list's/);
  assert.deepEqual(check(JSON.stringify({ ...doc([news()]), issued: at(NOW) }), { now: NOW }).warnings, []);
});

test("the preview shows each language, falling back to English where a text is missing", () => {
  const d = doc([news({ title: { en: "Profiles", tr: "Profiller", ru: "Профили" }, actions: [{ label: { en: "Open", tr: "Aç" }, do: "page:profiles" }] }), survey()]);
  const tr = preview(d, "tr");
  assert.match(tr, /^== tr ==/);
  assert.match(tr, /1\. \[news\] 2026-12-15-tip-profiles · 2026-12-15 10:00 UTC\n {3}Profiller/);
  assert.match(tr, /Metin\.\n\n {3}Daha fazla metin\./);
  assert.match(tr, /\[ Aç \] -> page:profiles/);
  assert.match(tr, /Survey \(pick one\): Hangisi\?\n {5}\( \) Hava durumu {2}\{weather\}/);
  assert.match(tr, /Closes 2026-12-21 23:59 UTC/);
  const ru = preview(d, "ru");
  assert.match(ru, /Профили/);
  assert.match(ru, /\[en\] Text\./);
  assert.match(ru, /\[ \[en\] Open \]/);
  assert.match(preview(doc([]), "en"), /\(no messages\)/);
  assert.match(check(JSON.stringify(d), { now: NOW }).preview, /== en ==[\s\S]*== tr ==[\s\S]*== ru ==[\s\S]*== zh-CN ==/);
});

test("check reports every message error at once, and JSON errors", () => {
  const { errors } = check(JSON.stringify(doc([news({ id: "Bad" }), news({ id: "ok", title: { en: "x".repeat(121), tr: "x" } })])), { now: NOW });
  assert.equal(errors.length, 2);
  assert.match(check("{ not json", { now: NOW }).errors.join(), /Not JSON/);
});

test("the command line: 0 for a document ready to sign, 1 for one that isn't", () => {
  const tool = fileURLToPath(new URL("./message.mjs", import.meta.url));
  const ok = spawnSync(process.execPath, [tool, "check", EXAMPLE, "--lang", "tr"], { encoding: "utf8" });
  assert.equal(ok.status, 0, ok.stdout + ok.stderr);
  assert.match(ok.stdout, /== tr ==[\s\S]*Ready to sign/);
  assert.doesNotMatch(ok.stdout, /== en ==/);
  const dir = mkdtempSync(join(tmpdir(), "keymotion-messages-"));
  const bad = join(dir, "bad.json");
  const past = { ...doc([news({ actions: [{ label: { en: "Go", tr: "Git" }, do: "url:https://example.com/" }] })]), issued: "2026-12-01T00:00:00Z" };
  writeFileSync(bad, JSON.stringify(past));
  const refused = spawnSync(process.execPath, [tool, "check", bad], { encoding: "utf8" });
  assert.equal(refused.status, 1);
  assert.match(refused.stdout, /error: .*may only open an address under/);
  assert.equal(spawnSync(process.execPath, [tool, "check", bad, "--lang", "de"], { encoding: "utf8" }).status, 2);
  // --live: the live list's issued; a warning only, not an error.
  const live = spawnSync(process.execPath, [tool, "check", EXAMPLE, "--lang", "en", "--live", "2099-01-01T00:00:00Z"], { encoding: "utf8" });
  assert.equal(live.status, 0, live.stdout + live.stderr);
  assert.match(live.stdout, /warning: "issued" 2026-12-14T00:00:00Z is not after the live list's 2099-01-01T00:00:00Z/);
  assert.equal(spawnSync(process.execPath, [tool, "check", EXAMPLE, "--live", "yesterday"], { encoding: "utf8" }).status, 2);
  assert.equal(spawnSync(process.execPath, [tool, "check", EXAMPLE, "--live"], { encoding: "utf8" }).status, 2);
});
