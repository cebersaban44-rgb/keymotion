// node --test tools/on-keys.test.mjs
// Who is on the keys, and what a new order hides (app/src/lib/onKeysRules.ts).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { aboutNow, agentAbout, change, DEFAULT_ORDER, fresh, FRESH_MS, hiddenDuring, isWhole, moved, movedAbove, seconds, showing, SIGNALS } from "../app/src/lib/onKeysRules.ts";

const ORDER = [...DEFAULT_ORDER];
const light = (light, { full = isWhole(light), hidden = null } = {}) => ({ light, full, hidden });
const under = (l) => ({ hidden: { by: "light", light: l } });
const all = () => true;

test("the same lights and order as the device part", () => {
  const rust = readFileSync(new URL("../app/src-tauri/src/on_keys.rs", import.meta.url), "utf8");
  const list = rust.match(/DEFAULT_ORDER: \[LightLayer; \d+\] = \[([^\]]+)\]/)[1].match(/LightLayer::(\w+)/g);
  assert.deepEqual(list.map((l) => l.slice(12).toLowerCase()), ORDER);
  const whole = rust.match(/matches!\(self, ([^)]+)\)/)[1].match(/Self::(\w+)/g).map((l) => l.slice(6).toLowerCase());
  assert.deepEqual(ORDER.filter(isWhole).sort(), whole.sort());
  assert.deepEqual([...ORDER.filter((l) => !isWhole(l))], [...SIGNALS]);
});

test("who shows, over what, and who waits", () => {
  const on = (lights, preview = null) => showing({ lights, preview });
  assert.deepEqual(on([light("reminders"), light("music"), light("gauges", under("music"))]), { main: "music", over: ["reminders"], waiting: ["gauges"], stop: null });
  assert.deepEqual(on([light("alerts")]), { main: null, over: ["alerts"], waiting: [], stop: null });
  assert.deepEqual(on([]), { main: null, over: [], waiting: [], stop: null });
  // An agent on every key: it is the one on the keys, the music waits.
  assert.deepEqual(on([light("agent", { full: true }), light("music"), light("gauges", under("music"))]), { main: "agent", over: [], waiting: ["music", "gauges"], stop: null });
  const quiet = { hidden: { by: "game" } };
  assert.deepEqual(on([light("music", quiet), light("gauges", quiet)]), { main: null, over: [], waiting: ["music", "gauges"], stop: "game" });
  assert.deepEqual(on([light("nudges", { full: true }), light("music", quiet)]), { main: "nudges", over: [], waiting: ["music"], stop: null });
  assert.equal(on([light("music", { hidden: { by: "preview" } })], "lighting.preview").stop, "preview");
  // On a keyboard where it doesn't come on by itself: the keyboard's own light.
  assert.deepEqual(on([light("profile", { hidden: { by: "alone" } })]), { main: null, over: [], waiting: ["profile"], stop: null });
});

test("a move keeps the others in their order", () => {
  assert.deepEqual(moved(ORDER, "music", 0), ["music", "nudges", "reminders", "alerts", "agent", "timer", "game", "gauges", "profile"]);
  assert.deepEqual(moved(ORDER, "nudges", 99).at(-1), "nudges");
  assert.deepEqual(moved(ORDER, "game", ORDER.indexOf("game")), ORDER);
  assert.deepEqual(movedAbove(ORDER, "gauges", "music"), ["nudges", "reminders", "alerts", "agent", "timer", "game", "gauges", "music", "profile"]);
  assert.deepEqual(movedAbove(["music", ...ORDER.filter((l) => l !== "music")], "nudges", "music")[0], "nudges");
});

test("what a move hides or brings back, for the features that are on", () => {
  const up = moved(ORDER, "music", 2);
  assert.deepEqual(change(ORDER, up, "music", all), { by: ["music"], hidden: ["alerts", "agent", "timer", "game"], seen: [] });
  assert.deepEqual(change(ORDER, up, "music", (l) => l !== "timer" && l !== "game"), { by: ["music"], hidden: ["alerts", "agent"], seen: [] });
  assert.deepEqual(change(up, ORDER, "music", (l) => !["timer", "game"].includes(l)), { by: ["music"], hidden: [], seen: ["alerts", "agent"] });
  // A signal passes a light of the whole keyboard.
  assert.deepEqual(change(ORDER, moved(ORDER, "agent", 6), "agent", (l) => l !== "timer"), { by: ["game", "music"], hidden: ["agent"], seen: [] });
  assert.deepEqual(change(up, moved(up, "agent", 2), "agent", all), { by: ["music"], hidden: [], seen: ["agent"] });
  // Under the gauges it is never seen: they are named alone.
  assert.deepEqual(change(ORDER, moved(ORDER, "nudges", 99), "nudges", all), { by: ["gauges"], hidden: ["nudges"], seen: [] });
  assert.equal(change(ORDER, ORDER, "music", all), null);
  assert.equal(change(ORDER, up, "music", (l) => l !== "music"), null, "an off feature changes nothing");
  assert.equal(change(ORDER, moved(ORDER, "alerts", 0), "alerts", all), null, "signals don't cover each other");
});

test("a row says what keeps it away, and only that", () => {
  assert.deepEqual(hiddenDuring(ORDER, "music", all), [], "as it comes: the page needn't say it");
  assert.deepEqual(hiddenDuring(ORDER, "profile", all), ["gauges"]);
  assert.deepEqual(hiddenDuring(ORDER, "profile", (l) => l !== "gauges"), []);
  assert.deepEqual(hiddenDuring(moved(ORDER, "music", 0), "nudges", all), ["music"]);
});

test("what showed just now, until the view was closed", () => {
  const now = 10 * FRESH_MS;
  const r = (light, ago, extra = {}) => ({ light, about: null, fromMs: now - ago - 3000, untilMs: now - ago, missed: null, ...extra });
  const list = [r("nudges", 1000), r("alerts", 1000), r("agent", FRESH_MS + 1), r("music", 10), r("agent", 0, { untilMs: null })];
  assert.deepEqual(fresh(list, now, 0).map((x) => x.light), ["nudges"]);
  assert.deepEqual(fresh(list, now, now), []);
  assert.equal(aboutNow([r("agent", 0, { untilMs: null, about: "codex:done" })], "agent"), "codex:done");
  assert.equal(aboutNow([r("agent", 5, { about: "codex:done" })], "agent"), null);
});

test("times and agents", () => {
  assert.equal(seconds({ fromMs: 0, untilMs: null }), null);
  assert.equal(seconds({ fromMs: 0, untilMs: 200 }), 1);
  assert.equal(seconds({ fromMs: 1000, untilMs: 5200 }), 4);
  assert.deepEqual(agentAbout("claude-code:done"), { agent: "claude-code", kind: "done" });
  assert.deepEqual(agentAbout(":try"), { agent: "", kind: "try" });
  assert.equal(agentAbout(null), null);
});
