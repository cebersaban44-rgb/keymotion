// node --test tools/background.test.mjs
// Which of the two Windows starts at sign-in, and when the report window
// offers the look for new messages (app/src/lib/background.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { startsWithWindows, withLook } from "../app/src/lib/background.ts";

const off = { closeToTray: true, startWithWindows: false, startTurnedOff: false, startLocked: false, lookAtSignIn: false };

test("the look is offered only where it would do something", () => {
  assert.deepEqual(withLook(off), { ...off, lookAtSignIn: true });
  assert.equal(withLook({ ...off, lookAtSignIn: true }), null, "on already");
  assert.equal(withLook({ ...off, startWithWindows: true }), null, "Keymotion starts anyway");
  assert.equal(withLook({ ...off, startLocked: true }), null, "only Windows' settings can change it");
  // Turned off in Task Manager: Keymotion doesn't start. Offered, and it
  // doesn't turn the start on again.
  const turnedOff = { ...off, startWithWindows: true, startTurnedOff: true };
  assert.ok(!startsWithWindows(turnedOff));
  assert.deepEqual(withLook(turnedOff), { ...turnedOff, startWithWindows: false, lookAtSignIn: true });
});
