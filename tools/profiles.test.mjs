// What the Profiles page says about the settings on the keyboard now
// (app/src/lib/profilesRules.ts).
import assert from "node:assert/strict";
import test from "node:test";
import { losesCurrent, othersOnKeyboard } from "../app/src/lib/profilesRules.ts";

const profile = (patch) => ({
  id: "p",
  name: "P",
  builtIn: false,
  lighting: { kind: "effect", mode: 11 },
  keymap: 3,
  macros: 1,
  screen: null,
  onKeyboard: false,
  toWrite: [],
  absent: [],
  otherModel: false,
  ...patch,
});
const factory = (toWrite, absent = []) => profile({ id: "default", builtIn: true, keymap: 0, macros: 0, toWrite, absent });
const known = { lighting: true, screen: null };

test("the keyboard has other settings", () => {
  assert.equal(othersOnKeyboard(profile({ toWrite: ["keymap"] }), known), true);
  assert.equal(othersOnKeyboard(profile({ onKeyboard: true }), known), false);
  assert.equal(othersOnKeyboard(profile({ toWrite: ["lighting"] }), { ...known, lighting: false }), false, "its light isn't known");
  assert.equal(othersOnKeyboard(profile({ toWrite: [], absent: ["macros"] }), known), false, "nothing to compare");
  assert.equal(othersOnKeyboard(factory(["lighting"]), known), false);
});

test("the question says that the current settings are in no profile only when they aren't", () => {
  const game = profile({ toWrite: ["lighting", "keymap"] });
  const all = ["lighting", "keymap", "macros"];
  assert.equal(losesCurrent(game, { profiles: [game], factory: factory(all) }), true);
  const work = profile({ id: "w", onKeyboard: true });
  assert.equal(losesCurrent(game, { profiles: [game, work], factory: factory(all) }), false);
  const light = profile({ id: "l", keymap: null, macros: null });
  assert.equal(losesCurrent(game, { profiles: [game, light], factory: factory(all) }), true, "the keys are in none");
  assert.equal(losesCurrent(game, { profiles: [game, light], factory: factory(["lighting", "macros"]) }), false, "the keys are at their default");
  const other = { ...work, otherModel: true };
  assert.equal(losesCurrent(game, { profiles: [game, other], factory: factory(all) }), true);
});

test("a light no factory setting can bring back is lost", () => {
  const game = profile({ toWrite: ["lighting"] });
  assert.equal(losesCurrent(game, { profiles: [game], factory: factory([], ["lighting"]) }), true);
});
