// A keyboard that keeps its changed keys in one list
// (app/src/lib/changedKeys.ts): how many more there is room for.
import assert from "node:assert/strict";
import test from "node:test";
import { hasRoom } from "../app/src/lib/changedKeys.ts";

const keys = (n) => Object.fromEntries(Array.from({ length: n }, (_, led) => [led, { kind: "key" }]));

test("a 13th key has no room, one of the twelve can still be changed", () => {
  assert.equal(hasRoom(keys(11), 50, 12), true);
  assert.equal(hasRoom(keys(12), 50, 12), false);
  assert.equal(hasRoom(keys(12), 3, 12), true);
  assert.equal(hasRoom(keys(90), 95, undefined), true, "elsewhere there is no limit");
});
