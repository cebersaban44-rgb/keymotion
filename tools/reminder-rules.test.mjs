// A reminder that went off, edited (app/src/lib/reminderRules.ts). The owner
// gave one that had gone off a time a minute ahead: it stayed off and never
// came (2027-01-02).

import assert from "node:assert/strict";
import { test } from "node:test";
import { offeredTime, onWhenSaved, passed } from "../app/src/lib/reminderRules.ts";

const MIN = 60_000;
const now = new Date(2027, 0, 2, 14, 30, 20).getTime();
const at = (h, m, day = 2) => new Date(2027, 0, day, h, m).getTime();
const once = (time, enabled) => ({ id: "r1", title: "Annemi ara", when: { kind: "once", at: time }, enabled });
const daily = (minute, enabled) => ({ id: "r2", title: "İlaç", when: { kind: "daily", minute, days: 127 }, enabled });

test("one that went off comes again with a time ahead", () => {
  const was = once(at(14, 0), false);
  assert.equal(onWhenSaved(was, once(at(14, 31), false), null, now), true);
  // Made into a daily one as well.
  assert.equal(onWhenSaved(was, daily(600, false), null, now), true);
  // The title alone: its time is over all the same.
  assert.equal(onWhenSaved(was, { ...was, title: "x" }, null, now), false);
});

test("one the user turned off: a one-time one comes on with another time, a repeating one stays off", () => {
  const ahead = once(at(18, 0), false);
  assert.equal(onWhenSaved(ahead, { ...ahead, title: "x" }, null, now), false);
  assert.equal(onWhenSaved(ahead, once(at(19, 0), false), null, now), true);
  assert.equal(onWhenSaved(daily(600, false), once(at(19, 0), false), null, now), true, "a daily one made into a one-time one");
  const pill = daily(600, false);
  assert.equal(onWhenSaved(pill, daily(660, false), null, now), false, "a repeating one");
  assert.equal(onWhenSaved(pill, pill, true, now), true, "the switch beside Save");
  assert.equal(onWhenSaved(daily(600, true), daily(660, true), null, now), true);
  assert.equal(onWhenSaved(once(at(14, 0), false), once(at(15, 0), false), false, now), false, "the switch wins");
  assert.equal(onWhenSaved(null, once(at(15, 0), true), null, now), true, "a new one");
});

test("the minute that runs now is not over yet", () => {
  assert.equal(passed({ kind: "once", at: at(14, 30) }, now), false, "set at 14:29, saved at 14:30:20");
  assert.equal(passed({ kind: "once", at: at(14, 29) }, now), true);
  assert.equal(passed({ kind: "daily", minute: 0, days: 127 }, now), false);
});

test("a time that passed gets another one offered", () => {
  assert.equal(offeredTime(at(14, 29), now), at(14, 36), "just now: in five minutes, on the minute");
  assert.equal(offeredTime(at(18, 0, 1), now), at(18, 0), "yesterday at six: today at six");
  assert.equal(offeredTime(at(9, 15), now), at(9, 15, 3), "this morning: tomorrow");
  for (const t of [at(14, 29), at(13, 31), at(9, 15), at(14, 30, 1)]) assert.ok(offeredTime(t, now) > now + MIN);
});
