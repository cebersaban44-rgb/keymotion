// "Undo" after a save, for keys with a quick action (app/src/lib/pointedAt.ts).
//
//   node --test tools/pointed-at.test.mjs

import assert from "node:assert/strict";
import { test } from "node:test";
import { changedSince, pointedAt, stillThere } from "../app/src/lib/pointedAt.ts";

const action = (slot, name, job = { kind: "app", path: name }) => ({ slot, name, job, shortcut: null });
const slotOf = (a) => (a.kind === "action" ? a.slot : null);
const keys = [{ kind: "action", slot: 2 }, { kind: "key", code: 4 }];

test("only the actions keys start are kept", () => {
  const was = pointedAt(keys, slotOf, [action(1, "Notes"), action(2, "Paint")]);
  assert.deepEqual(Object.keys(was), ["2"]);
  assert.equal(stillThere(was, [action(2, "Paint")]), true);
});

test("one deleted since: its key can't come back", () => {
  const was = pointedAt(keys, slotOf, [action(2, "Paint")]);
  assert.equal(stillThere(was, [action(1, "Notes")]), false);
  assert.equal(stillThere(was, undefined), false);
});

test("one that does something else now comes back as it was", () => {
  const was = pointedAt(keys, slotOf, [action(2, "Paint")]);
  assert.deepEqual(changedSince(was, [action(2, "Paint")]), {});
  assert.deepEqual(changedSince(was, [action(2, "Maps")]), { 2: { name: "Paint", job: { kind: "app", path: "Paint" }, shortcut: null } });
});

test("no quick actions: nothing stands in the way", () => {
  assert.equal(stillThere({}, undefined), true);
});
