// node --test tools/updates.test.mjs
// When the update dialog is on screen (app/src/lib/updateRules.ts).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { dialogShows, dialogStays } from "../app/src/lib/updateRules.ts";

const found = { version: "9.9.9", notes: null, dateMs: null };
const STATUS = {
  idle: { kind: "idle" },
  checking: { kind: "checking" },
  upToDate: { kind: "upToDate" },
  available: { kind: "available", ...found },
  ready: { kind: "ready", ...found },
  downloading: { kind: "downloading", version: "9.9.9", done: 0, total: null },
  installing: { kind: "installing", version: "9.9.9" },
  failed: { kind: "failed", reason: "offline" },
};

test("the dialog is drawn only with something to show", () => {
  const drawn = Object.keys(STATUS).filter((k) => dialogShows(true, STATUS[k]));
  assert.deepEqual(drawn, ["available", "ready", "downloading", "installing", "failed"]);
  assert.equal(dialogShows(true, undefined), false, "before the state is known");
  for (const k of Object.keys(STATUS)) assert.equal(dialogShows(false, STATUS[k]), false, k);
});

test("nothing left to install puts the dialog away for good", () => {
  assert.equal(dialogStays(true, STATUS.upToDate), false);
  assert.equal(dialogStays(true, STATUS.idle), false, "just updated, started with the old address");
  assert.equal(dialogStays(true, STATUS.checking), true, "a second look brings it back");
  assert.equal(dialogStays(false, STATUS.available), false);
});

test("the page behind is out of reach by the same rule that draws the dialog", () => {
  const read = (p) => readFileSync(new URL(`../app/src/${p}`, import.meta.url), "utf8");
  assert.match(read("App.tsx"), /const updateOpen = useUpdates\(\(s\) => dialogShows\(s\.dialog, s\.state\?\.status\)\)/);
  assert.match(read("components/Updates.tsx"), /const open = dialogShows\(dialog, st\)/);
});
