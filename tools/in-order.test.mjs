// app/src/lib/inOrder.ts: calls that count by their order, as the test guide's
// "this step is shown".

import assert from "node:assert/strict";
import test from "node:test";
import { inOrder } from "../app/src/lib/inOrder.ts";

/** A backend that takes each call only after `ms`, and keeps the last one. */
function backend() {
  const got = [];
  return { got, send: (what, ms) => () => new Promise((r) => setTimeout(() => r(got.push(what)), ms)) };
}

test("three steps shown in one breath arrive in that order, the slowest first", async () => {
  // Without the queue the last one shown isn't the last to arrive.
  const loose = backend();
  await Promise.all([["clock", 30], [null, 15], ["settings", 1]].map(([step, ms]) => loose.send(step, ms)()));
  assert.equal(loose.got.at(-1), "clock");

  const b = backend();
  const queue = inOrder();
  await Promise.all([["clock", 30], [null, 15], ["settings", 1]].map(([step, ms]) => queue(b.send(step, ms))));
  assert.deepEqual(b.got, ["clock", null, "settings"]);
});

test("a call that fails is told to its caller, and the next one goes all the same", async () => {
  const b = backend();
  const queue = inOrder();
  const failed = queue(() => Promise.reject(new Error("another keyboard")));
  const next = queue(b.send("settings", 1));
  await assert.rejects(failed, /another keyboard/);
  assert.equal(await next, 1);
});
