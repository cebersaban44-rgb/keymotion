// The quiet line under a reminder nobody would notice (Reminders.tsx): only
// where nothing at all of it can be seen or heard.

import assert from "node:assert/strict";
import { test } from "node:test";
import { showsNowhere, waveShows } from "../app/src/lib/differences.ts";

const none = { notify: false, sound: false, card: false };
const kb = (facts, alerts, more) => ({
  connection: "usb",
  hasCommandChannel: true,
  facts: { briefLights: true, liveLights: true, ...facts },
  alertLights: alerts && { used: 0, limit: 20, agents: 10, shows: false, ...alerts },
  featureStates: [{ id: "reminders", reason: null }],
  ...more,
});
const few = { briefLights: false };

test("a keyboard whose lights come by themselves never has the line", () => {
  assert.equal(waveShows(kb()), true);
  assert.equal(showsNowhere(kb(), none), false);
});

test("without a light that can come on, it is said, and any other way takes it away", () => {
  const silent = [
    kb(few, { state: "off" }),
    kb(few, { state: "painted" }),
    kb(few, { state: "locked" }),
    kb(few, { state: "paused" }),
    // The older AK820 and SparkLink's have no live lights.
    kb({ briefLights: false, liveLights: false }),
    // Nobody tried live lights on it yet, or Keymotion holds them back.
    kb({}, undefined, { featureStates: [{ id: "reminders", reason: "untested" }] }),
  ];
  for (const k of silent) {
    assert.equal(showsNowhere(k, none), true, JSON.stringify(k));
    for (const way of ["notify", "sound", "card"]) assert.equal(showsNowhere(k, { ...none, [way]: true }), false, way);
  }
});

test("not while the light can come on, nor where a notification comes anyway", () => {
  for (const k of [
    kb(few, { state: "on", shows: true }),
    // Over music that is on.
    kb(few, { state: "off", shows: true }),
    // Today's are used up: it comes as a notification.
    kb(few, { state: "full" }),
    // Off the cable, too.
    kb(few, { state: "off" }, { connection: "bluetooth" }),
    kb(few, { state: "off" }, { hasCommandChannel: false }),
    null,
  ])
    assert.equal(showsNowhere(k, none), false, JSON.stringify(k));
});
