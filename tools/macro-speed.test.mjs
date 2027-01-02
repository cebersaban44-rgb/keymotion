// How fast a macro runs (app/src/lib/macroSpeed.ts): what "fast" makes of a
// recording, and the way back.
//
//   node --test tools/macro-speed.test.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { asRecorded, atSpeed, choicesOf, FAST, fast, plain, recall, reshaped, ROUND_END, secondsOf, setWaits, speedForMore, speedOf } from "../app/src/lib/macroSpeed.ts";
import { Take } from "../app/src/lib/recording.ts";

const CTRL = 0xe0;
const SHIFT = 0xe1;
const ALT_GR = 0xe6;
const [A, C, L, V, W, SPACE] = [0x04, 0x06, 0x0f, 0x19, 0x1a, 0x2c];
const LEFT = { mouse: 1 };
const RIGHT = { mouse: 2 };

const step = (kind, k, delayMs) => (typeof k === "number" ? { kind: `key-${kind}`, code: k, delayMs } : { kind: `mouse-${kind}`, code: k.mouse, delayMs });
const down = (k, ms) => step("down", k, ms);
const up = (k, ms) => step("up", k, ms);
const waits = (steps) => steps.map((s) => s.delayMs);
const order = (steps) => steps.map((s) => `${s.kind} ${s.code}`);
/** When each step happens. */
const times = (steps) => steps.map((_, i) => waits(steps).slice(0, i).reduce((a, b) => a + b, 0));

/** "merhaba" by somebody who looks for each letter: 3.6 seconds, two of them
 *  between r and h. */
const MERHABA = [
  ["m", 0x10, 95, 180],
  ["e", 0x08, 110, 140],
  ["r", 0x15, 90, 2007],
  ["h", 0x0b, 105, 120],
  ["a", 0x04, 100, 130],
  ["b", 0x05, 115, 210],
  ["a", 0x04, 98, 10],
].flatMap(([, code, hold, pause]) => [down(code, hold), up(code, pause)]);

test("a word comes at once: the same keys, a third of a second", () => {
  const quick = fast(MERHABA);
  assert.equal(secondsOf(MERHABA), 3.5);
  assert.equal(secondsOf(quick), 0.4);
  assert.deepEqual(order(quick), order(MERHABA));
  assert.deepEqual(waits(quick).slice(0, 4), [30, 20, 30, 20]);
});

test("what overlapped still overlaps, and nothing changes places", () => {
  // The next key goes down before the last one is up.
  const rolled = [down(A, 70), down(C, 25), up(A, 60), down(L, 8), up(C, 90), up(L, 10)];
  const quick = fast(rolled);
  assert.deepEqual(order(quick), order(rolled));
  // None gets longer than it was.
  assert.deepEqual(waits(quick), [30, 25, 20, 8, 20, 30]);
  // Shift around a letter, and AltGr: the letter is typed with them.
  const capital = fast([down(SHIFT, 400), down(A, 90), up(A, 200), up(SHIFT, 300), down(ALT_GR, 600), down(A, 90), up(A, 200), up(ALT_GR, 10)]);
  assert.deepEqual(waits(capital), [30, 30, 20, 20, 30, 30, 20, 30]);
});

test("a key held on purpose is held as long, with all that happens meanwhile", () => {
  // Run for two seconds, jump on the way.
  const run = [down(W, 1000), down(SPACE, 80), up(SPACE, 920), up(W, 700), down(A, 90), up(A, 10)];
  const quick = fast(run);
  assert.deepEqual(waits(quick), [1000, 80, 920, 20, 30, 30]);
  // Half a second is the line.
  assert.equal(fast([down(W, 499), up(W, 300), down(A, 50), up(A, 10)])[0].delayMs, FAST.press);
  assert.equal(fast([down(W, 500), up(W, 300), down(A, 50), up(A, 10)])[0].delayMs, 500);
  // A mouse button too.
  assert.equal(fast([down(LEFT, 1500), up(LEFT, 10)])[0].delayMs, 1500);
});

test("Ctrl and its like are held around the keys pressed with them; alone, as long as they were", () => {
  const copy = fast([down(CTRL, 450), down(C, 120), up(C, 300), up(CTRL, 10)]);
  assert.deepEqual(waits(copy), [30, 30, 20, 30]);
  // Crouched for a second and a half, in a game.
  assert.equal(fast([down(CTRL, 1500), up(CTRL, 400), down(A, 60), up(A, 10)])[0].delayMs, 1500);
  // Running: Shift, and W held inside it.
  assert.deepEqual(waits(fast([down(SHIFT, 200), down(W, 2000), up(W, 150), up(SHIFT, 10)])), [30, 2000, 20, 30]);
});

test("after a shortcut the program gets a moment", () => {
  const ref = [down(CTRL, 200), down(C, 90), up(C, 80), up(CTRL, 600), down(CTRL, 180), down(V, 90), up(V, 70), up(CTRL, 10)];
  const quick = fast(ref);
  // From C to the next press a tenth of a second.
  assert.equal(times(quick)[4] - times(quick)[1], FAST.shortcut);
  assert.equal(secondsOf(quick), 0.2);
  // With Ctrl kept down between them, as well.
  const kept = times(fast([down(CTRL, 200), down(C, 90), up(C, 400), down(V, 90), up(V, 70), up(CTRL, 10)]));
  assert.equal(kept[3] - kept[1], FAST.shortcut);
  // Not after a capital letter, nor longer than it was.
  const capital = times(fast([down(SHIFT, 90), down(A, 90), up(A, 90), up(SHIFT, 90), down(C, 90), up(C, 10)]));
  assert.equal(capital[4] - capital[1], 70);
  const soon = times(fast([down(CTRL, 30), down(C, 30), up(C, 10), up(CTRL, 10), down(V, 30), up(V, 10)]));
  assert.equal(soon[4] - soon[1], 50);
});

test("a double click stays one, two clicks stay two", () => {
  const clicks = (apart) => [down(LEFT, 60), up(LEFT, apart - 60), down(LEFT, 60), up(LEFT, 10)];
  const between = (steps) => times(steps)[2] - times(steps)[0];
  // Windows' line is anywhere from 200 to 900 ms: what is below it, or above
  // it, has to stay there.
  for (const apart of [90, 180, 200, 350, 500, 700, 900, 1000]) assert.equal(between(fast(clicks(apart))), apart, `${apart} ms`);
  assert.equal(between(fast(clicks(5000))), FAST.click);
  // Also with a shortcut between them; the other button doesn't count.
  const around = [down(LEFT, 60), up(LEFT, 400), down(CTRL, 90), down(C, 90), up(C, 90), up(CTRL, 400), down(LEFT, 60), up(LEFT, 10)];
  assert.equal(times(fast(around))[6], 1000);
  assert.equal(times(fast([down(LEFT, 60), up(LEFT, 400), down(RIGHT, 60), up(RIGHT, 10)]))[2], 50);
});

test("a game that looks 60 times a second sees every key go down, and the same one twice", () => {
  const frame = 1000 / 60;
  const quick = fast([down(L, 90), up(L, 250), down(L, 90), up(L, 250), down(A, 90), up(A, 10)]);
  assert.deepEqual(waits(quick), [30, 30, 30, 20, 30, 30]);
  assert.ok(Math.min(...waits(quick)) > frame);
});

test("a round takes a tenth of a second at least, and ends with the keys up", () => {
  const sum = (steps) => waits(steps).reduce((a, b) => a + b, 0);
  assert.equal(sum(fast([down(A, 90), up(A, ROUND_END)])), FAST.round);
  assert.equal(sum(fast([down(CTRL, 200), down(V, 90), up(V, 90), up(CTRL, ROUND_END)])), 110);
  // A pause somebody set there by hand stays: a click each second.
  assert.deepEqual(waits(fast([down(LEFT, 20), up(LEFT, 1000)])), [20, 1000]);
});

test("every wait is one each kind of keyboard can keep", () => {
  const rust = (path) => readFileSync(new URL(`../crates/kb-protocol/src/${path}`, import.meta.url), "utf8");
  const least = (path, re) => Number(rust(path).match(re)[1]);
  const shortest = {
    "04 xx": least("sonix/macros.rs", /MIN_DELAY_MS: u16 = (\d+)/),
    AA: least("aa/macros.rs", /MIN_DELAY_MS: u16 = (\d+)/),
    Shinetek: least("shinetek/macros.rs", /UNITS_MS: \[u32; 4\] = \[(\d+)/),
    SparkLink: 0,
  };
  assert.deepEqual(shortest, { "04 xx": 10, AA: 5, Shinetek: 10, SparkLink: 0 });
  for (const ms of [FAST.press, FAST.release]) {
    assert.ok(ms > Math.max(...Object.values(shortest)) && ms % shortest.Shinetek === 0, `${ms} ms`);
  }
  // None is above the longest wait there is: the recorded one, or a second.
  const quick = fast([down(LEFT, 60), up(LEFT, 31000), down(LEFT, 30), up(LEFT, 30)]);
  assert.ok(Math.max(...waits(quick)) <= 1000);
});

test("there and back: the recorded waits are still there", () => {
  const quick = fast(MERHABA);
  assert.deepEqual(waits(asRecorded(quick)), waits(MERHABA));
  assert.deepEqual(waits(fast(asRecorded(fast(quick)))), waits(quick));
  assert.equal(speedOf(quick), "fast");
  assert.equal(speedOf(asRecorded(quick)), "recorded");
  // Also once the keyboard, which has only the waits in use, was read again.
  const read = recall(plain(quick), quick);
  assert.deepEqual(waits(asRecorded(read)), waits(MERHABA));
  assert.deepEqual(Object.keys(plain(quick)[0]), ["kind", "code", "delayMs"]);
  // Another macro in its place has nothing of it.
  assert.deepEqual(recall([down(A, 30), up(A, 30)], quick), [down(A, 30), up(A, 30)]);
});

test("a macro from before is left as it is, and offered both", () => {
  const before = structuredClone(MERHABA);
  assert.equal(speedOf(MERHABA), "recorded");
  const choices = choicesOf(MERHABA, null, 10);
  assert.deepEqual(MERHABA, before);
  assert.deepEqual(choices.map((c) => [c.speed, c.seconds]), [["fast", 0.4], ["recorded", 3.5]]);
  assert.deepEqual(waits(choices[1].steps), waits(MERHABA));
  // Nothing to choose where both take as long, such as one key.
  assert.deepEqual(choicesOf([down(A, 90), up(A, 10)], null, 10), []);
  assert.deepEqual(choicesOf([], null, 10), []);
});

test("waits set by hand are a speed of their own, and lose neither of the others", () => {
  // Fast, but with a pause for a window that opens.
  const own = setWaits(fast(MERHABA), (i) => (i === 3 ? 500 : undefined));
  assert.equal(speedOf(own), "own");
  assert.deepEqual(choicesOf(own, null).map((c) => [c.speed, c.seconds]), [["fast", 0.4], ["recorded", 3.5], ["own", 0.8]]);
  // Another one tried: there is a way back while the macro is open.
  const quick = atSpeed(own, "fast");
  assert.deepEqual(choicesOf(quick, own).map((c) => c.speed), ["fast", "recorded", "own"]);
  assert.deepEqual(waits(choicesOf(quick, own)[2].steps), waits(own));
  // Not once other keys are in it.
  assert.deepEqual(choicesOf(quick.slice(2), own).map((c) => c.speed), ["fast", "recorded"]);
  // A macro from before, all waits set alike; the pause at the end is in each.
  const alike = setWaits(MERHABA, () => 100);
  assert.deepEqual(choicesOf(alike, null).map((c) => c.seconds), [0.4, 3.6, 1.4]);
});

test("a step added, moved or deleted leaves it as fast as it was", () => {
  const click = [down(LEFT, FAST.press), up(LEFT, FAST.release)];
  const quick = fast([down(A, 90), up(A, 10)]);
  assert.deepEqual(waits(quick), [30, 70]);
  // The pause at the end is not one between steps.
  assert.deepEqual(waits(reshaped(quick, [...quick, ...click])), [30, 10, 30, 30]);
  assert.equal(speedOf(reshaped(MERHABA, [...MERHABA, ...click])), "recorded");
  const own = setWaits(fast(MERHABA), () => 50);
  assert.equal(speedOf(reshaped(own, own.slice(2))), "own");
});

test("keys at the end run as fast as their macro", () => {
  assert.equal(speedForMore(fast(MERHABA)), "fast");
  assert.equal(speedForMore(MERHABA), "recorded");
  // One key, where nothing shows a difference.
  assert.equal(speedForMore([down(A, 90), up(A, 10)]), "fast");
  assert.equal(speedForMore([]), "fast");
});

test("from the recorder: whole milliseconds, and a key still held when it ends was held until then", () => {
  const take = new Take({ minDelay: 10, maxDelay: 65535, maxSteps: 60, end: ROUND_END });
  take.down(A, 0);
  take.up(A, 80.4);
  take.down(W, 300);
  take.stop(2300);
  assert.deepEqual(waits(take.all), [80, 220, 2000, ROUND_END]);
  assert.deepEqual(waits(fast(take.all)), [30, 20, 2000, 30]);
});
