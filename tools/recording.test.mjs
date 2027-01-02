// Recording a macro (app/src/lib/recording.ts): the steps, the waits, and
// where it ends.
//
//   node --test tools/recording.test.mjs

import assert from "node:assert/strict";
import { test } from "node:test";
import { pressesOf, roomFor, shortWaits, Take } from "../app/src/lib/recording.ts";

const rules = { minDelay: 10, maxDelay: 5000, maxSteps: 60 };
const said = (steps) => steps.map((s) => `${s.kind} ${s.code} ${s.delayMs}`);

test("a step waits until the next one, within the keyboard's limits", () => {
  const take = new Take(rules);
  take.down(4, 1000);
  take.up(4, 1002);
  take.down(5, 1400);
  take.up(5, 99000);
  assert.deepEqual(said(take.all), ["key-down 4 10", "key-up 4 398", "key-down 5 5000", "key-up 5 10"]);
  assert.equal(pressesOf(take.all).length, 2);
});

test("keys still held at the end are let go", () => {
  const take = new Take(rules);
  take.down(0xe0, 0);
  take.down(6, 50);
  take.up(6, 90);
  assert.deepEqual(said(take.all), ["key-down 224 50", "key-down 6 40", "key-up 6 10", "key-up 224 10"]);
});

test("a held key that repeats counts once, and a let-go without a press doesn't", () => {
  const take = new Take(rules);
  take.up(9, 0);
  assert.equal(take.down(4, 10), true);
  assert.equal(take.down(4, 40), true);
  assert.equal(take.all.length, 2);
});

test("30 keys on a keyboard with 60 steps a macro, never half a key", () => {
  const take = new Take(rules);
  for (let i = 0; i < 29; i++) {
    assert.equal(take.down(4, i * 20), true);
    take.up(4, i * 20 + 10);
  }
  assert.equal(take.down(5, 600), true);
  // The 31st while the 30th is still held.
  assert.equal(take.down(6, 610), false);
  assert.equal(take.all.length, 60);
  assert.equal(pressesOf(take.all).length, 30);
});

test("shorter waits leave the short ones and the keys", () => {
  const steps = [
    { kind: "key-down", code: 4, delayMs: 10 },
    { kind: "key-up", code: 4, delayMs: 900 },
  ];
  assert.deepEqual(said(shortWaits(steps, 20)), ["key-down 4 10", "key-up 4 20"]);
  assert.equal(steps[1].delayMs, 900);
});

test("room for one macro, by each keyboard's own count", () => {
  const first = { macros: 1, places: 1 };
  // "AA": one page of 624 bytes, 4 a step, one more per macro.
  assert.equal(roomFor("aa", 624, 0, first), 155);
  assert.equal(roomFor("aa", 624, 100, { macros: 2, places: 9 }), 54);
  // "04 xx": 8 a step, and empty places before it count.
  assert.equal(roomFor("ff13", 2696, 0, first), 336);
  assert.equal(roomFor("ff13", 2696, 100, { macros: 2, places: 9 }), 228);
  assert.equal(roomFor("each", 60, 500, { macros: 9, places: 9 }), 60);
  assert.equal(roomFor("steps", 960, 950, first), 10);
  assert.equal(roomFor("steps", 960, 970, first), 0);
  assert.equal(roomFor("unknown", 960, 0, first), 0);
});
