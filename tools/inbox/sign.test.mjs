// node --test tools/inbox/sign.test.mjs
// What sign.mjs agrees to sign: every document says which kind it is (the
// notice list, the recognition table and the inbox's messages share one
// key), and no kind carries another's fields. The messages' own checks are
// in message.test.mjs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { appRange, prepare } from "./sign.mjs";

const NOW = Date.parse("2026-12-14T00:00:00Z");
const inbox = { v: 1, issued: "2026-12-13T02:00:00Z", minVersion: null, pause: [] };
const table = { v: 1, issued: "2026-12-13T02:00:00Z", usb: [], codes: [{ code: 18, name: "MK87" }] };
const messages = { v: 1, issued: "2026-12-13T02:00:00Z", messages: [] };

test("the kind goes into the signed text, from --name", () => {
  assert.equal(prepare(inbox, "inbox", NOW), '{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","minVersion":null,"pause":[]}');
  const body = JSON.parse(prepare(table, "recognition", NOW));
  assert.equal(body.kind, "recognition");
  assert.deepEqual(Object.keys(body).slice(0, 3), ["v", "kind", "issued"]);
  // A document that already says its kind keeps it.
  assert.equal(JSON.parse(prepare({ ...inbox, kind: "inbox" }, "inbox", NOW)).kind, "inbox");
  assert.equal(prepare(messages, "messages", NOW), '{"v":1,"kind":"messages","issued":"2026-12-13T02:00:00Z","messages":[]}');
});

test("a document whose kind disagrees with --name is refused", () => {
  assert.throws(() => prepare({ ...table, kind: "recognition" }, "inbox", NOW), /"kind": "recognition".*"inbox"/);
  assert.throws(() => prepare({ ...inbox, kind: "inbox" }, "recognition", NOW), /"kind": "inbox".*"recognition"/);
  assert.throws(() => prepare({ ...inbox, kind: null }, "inbox", NOW), /"kind": null/);
  assert.throws(() => prepare({ ...messages, kind: "inbox" }, "messages", NOW), /"kind": "inbox".*"messages"/);
  assert.throws(() => prepare({ ...inbox, kind: "messages" }, "inbox", NOW), /"kind": "messages".*"inbox"/);
});

test("neither kind carries the other's fields", () => {
  assert.throws(() => prepare({ ...table, pause: [] }, "recognition", NOW), /can't hold pause/);
  assert.throws(() => prepare({ ...table, minVersion: "1.4.0" }, "recognition", NOW), /can't hold minVersion/);
  for (const field of ["usb", "codes", "makers"]) {
    assert.throws(() => prepare({ ...inbox, [field]: [] }, "inbox", NOW), new RegExp(`can't hold ${field}`));
  }
  // A recognition table published as the notice list, the mistake this guards against.
  assert.throws(() => prepare(table, "inbox", NOW), /can't hold usb, codes/);
});

test("the messages document holds v, kind, issued and messages, and no other kind's fields", () => {
  for (const field of ["minVersion", "pause", "usb", "codes", "makers"]) {
    assert.throws(() => prepare({ ...messages, [field]: [] }, "messages", NOW), new RegExp(`messages document can't hold ${field}`));
  }
  assert.throws(() => prepare({ ...messages, pause: [], usb: [] }, "messages", NOW), /can't hold pause, usb: those belong in the inbox or recognition document/);
  for (const name of ["inbox", "recognition"]) {
    assert.throws(() => prepare({ ...(name === "inbox" ? inbox : table), messages: [] }, name, NOW), /can't hold messages: that belongs in the messages document/);
  }
  // A notice list signed as messages: refused for its fields, before anything else.
  assert.throws(() => prepare(inbox, "messages", NOW), /can't hold minVersion, pause/);
  assert.throws(() => prepare({ ...messages, message: [] }, "messages", NOW), /Unknown field message/);
  assert.throws(() => prepare({ v: 1, issued: messages.issued }, "messages", NOW), /"messages" must be a list/);
  // The app reads RFC 3339 times; a looser date Date.parse takes is refused.
  assert.throws(() => prepare({ ...messages, issued: "2026-12-13" }, "messages", NOW), /RFC 3339/);
});

test("unknown fields, other versions, bad or future times and other names are refused", () => {
  assert.throws(() => prepare({ ...inbox, message: "hi" }, "inbox", NOW), /Unknown field message/);
  assert.throws(() => prepare({ ...inbox, v: 2 }, "inbox", NOW), /"v": 1/);
  assert.throws(() => prepare({ ...inbox, issued: "soon" }, "inbox", NOW), /"issued"/);
  assert.throws(() => prepare({ ...inbox, issued: "2026-12-15T00:00:00Z" }, "inbox", NOW), /future/);
  assert.throws(() => prepare([inbox], "inbox", NOW), /not a JSON object/);
  assert.throws(() => prepare(inbox, "other", NOW), /--name is "inbox" \(the default\), "recognition" or "messages"/);
});

test("target.app: the ranges the app reads, and only those (app-ranges.json, which target.rs tests too)", () => {
  const cases = JSON.parse(readFileSync(new URL("./app-ranges.json", import.meta.url), "utf8"));
  assert.ok(cases.read.length > 10 && cases.refused.length > 10);
  for (const range of cases.read) assert.equal(appRange(range), true, `reads ${JSON.stringify(range)}`);
  for (const range of cases.refused) assert.equal(appRange(range), false, `refuses ${JSON.stringify(range)}`);
  for (const notText of [null, undefined, 140, [">=1.4.0"]]) assert.equal(appRange(notText), false, String(notText));
});

test("the example document signs as it is", () => {
  const example = JSON.parse(readFileSync(new URL("./example.json", import.meta.url), "utf8"));
  assert.equal(JSON.parse(prepare(example, "inbox", Date.parse(example.issued))).kind, "inbox");
});
