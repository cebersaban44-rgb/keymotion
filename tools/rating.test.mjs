// node --test tools/rating.test.mjs
// When the Store build asks for a rating (app/src/lib/ratingRules.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asksRating, NEW, readRating, savedOnce, SAVES, started } from "../app/src/lib/ratingRules.ts";

const DAY = 86_400_000;
const at = (days, store = true) => ({ store, sinceMs: 0, nowMs: days * DAY });
const saved = (n) => Array.from({ length: n }).reduce(savedOnce, NEW);

test("asked after two weeks and three saves, in the Store build only", () => {
  assert.equal(asksRating(saved(3), at(14)), true);
  assert.equal(asksRating(saved(2), at(60)), false);
  assert.equal(asksRating(saved(3), at(13.9)), false);
  assert.equal(asksRating(saved(3), at(60, false)), false);
  assert.equal(asksRating(saved(3), { store: true, sinceMs: null, nowMs: 60 * DAY }), false, "unknown counts as new");
});

test("never twice", () => {
  assert.equal(asksRating({ ...saved(9), asked: true }, at(400)), false);
  assert.equal(readRating(JSON.stringify({ ...saved(9), asked: true })).asked, true);
});

test("not after trouble, this time or the last", () => {
  const troubled = { ...saved(3), trouble: true };
  assert.equal(asksRating(troubled, at(20)), false);
  assert.equal(asksRating(started(troubled), at(20)), false, "the next start");
  assert.equal(asksRating(started(started(troubled)), at(20)), true, "a start without any since");
});

test("what was kept reads back, and anything else counts as new", () => {
  assert.deepEqual(readRating(JSON.stringify(saved(2))), saved(2));
  for (const bad of [null, "", "{", "7", "null", '"x"']) assert.deepEqual(readRating(bad), NEW, String(bad));
  assert.equal(readRating('{"saves":"9","asked":"yes"}').saves, 0);
  assert.equal(readRating('{"saves":1e9}').saves, SAVES);
});
