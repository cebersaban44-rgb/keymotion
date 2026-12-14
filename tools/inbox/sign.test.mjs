// node --test tools/inbox/sign.test.mjs
// What sign.mjs agrees to sign: every document says which kind it is (the
// notice list and the recognition table share one key), and neither kind
// carries the other's fields.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { prepare } from "./sign.mjs";

const NOW = Date.parse("2026-12-14T00:00:00Z");
const inbox = { v: 1, issued: "2026-12-13T02:00:00Z", minVersion: null, pause: [] };
const table = { v: 1, issued: "2026-12-13T02:00:00Z", usb: [], codes: [{ code: 18, name: "MK87" }] };

test("the kind goes into the signed text, from --name", () => {
  assert.equal(prepare(inbox, "inbox", NOW), '{"v":1,"kind":"inbox","issued":"2026-12-13T02:00:00Z","minVersion":null,"pause":[]}');
  const body = JSON.parse(prepare(table, "recognition", NOW));
  assert.equal(body.kind, "recognition");
  assert.deepEqual(Object.keys(body).slice(0, 3), ["v", "kind", "issued"]);
  // A document that already says its kind keeps it.
  assert.equal(JSON.parse(prepare({ ...inbox, kind: "inbox" }, "inbox", NOW)).kind, "inbox");
});

test("a document whose kind disagrees with --name is refused", () => {
  assert.throws(() => prepare({ ...table, kind: "recognition" }, "inbox", NOW), /"kind": "recognition".*"inbox"/);
  assert.throws(() => prepare({ ...inbox, kind: "inbox" }, "recognition", NOW), /"kind": "inbox".*"recognition"/);
  assert.throws(() => prepare({ ...inbox, kind: null }, "inbox", NOW), /"kind": null/);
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

test("unknown fields, other versions, bad or future times and other names are refused", () => {
  assert.throws(() => prepare({ ...inbox, message: "hi" }, "inbox", NOW), /Unknown field message/);
  assert.throws(() => prepare({ ...inbox, v: 2 }, "inbox", NOW), /"v": 1/);
  assert.throws(() => prepare({ ...inbox, issued: "soon" }, "inbox", NOW), /"issued"/);
  assert.throws(() => prepare({ ...inbox, issued: "2026-12-15T00:00:00Z" }, "inbox", NOW), /future/);
  assert.throws(() => prepare([inbox], "inbox", NOW), /not a JSON object/);
  assert.throws(() => prepare(inbox, "other", NOW), /--name/);
});

test("the example document signs as it is", () => {
  const example = JSON.parse(readFileSync(new URL("./example.json", import.meta.url), "utf8"));
  assert.equal(JSON.parse(prepare(example, "inbox", Date.parse(example.issued))).kind, "inbox");
});
