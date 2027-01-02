// The Lighting page of a keyboard with effects of its own: what they are
// called, which have a picture, and which colours they take.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { previewOf, hasPicture } from "../app/src/lib/effectPictures.ts";
import { choosing, effectsOf, followed, sameEffect, sameOwnLight, standsStill, swatchAt, swatchesOf, withChange } from "../app/src/lib/effects.ts";
import { briefLights, differencesOf, ruleLights } from "../app/src/lib/differences.ts";
import { MODEL_FILES } from "../app/src/lib/mockBoard.ts";

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8");
const facts = JSON.parse(read("app/src/bindings/family-facts.json"));
const LANGUAGES = ["en", "tr", "ru", "zh-CN"].map((l) => read(`app/src/lib/i18n/${l}.ts`));
const colors = { colors: ["#ff0000", "#00ff00"], fades: [["#ffff00", "#ff0000"], ["#8800ff", "#0000ff"], ["#ffffff", "#0000ff"]], change: false };
const own = (mode, kind, more) => ({ mode, name: null, speed: true, direction: false, colors: kind, ...more });
const kb = { ownColors: colors, ownEffects: [own(201, "row"), own(202, "none"), own(207, "row", { speed: false }), own(210, "fades")] };
const light = (color, rainbow = false) => ({ mode: 201, color, rainbow, brightness: 5, speed: 3, direction: 0 });

test("an effect takes one of the keyboard's colours, a fade, or none", () => {
  const row = swatchesOf(kb, 201);
  assert.deepEqual(row.map((s) => s.shows), [["#ff0000"], ["#00ff00"], null]);
  const fades = swatchesOf(kb, 210);
  assert.deepEqual(fades.map((s) => s.shows), colors.fades);
  // A fade is named by the colour in its place, the last by the rainbow.
  assert.deepEqual(fades.map((s) => s.ask), row.map((s) => s.ask));
  assert.equal(swatchesOf(kb, 202), null);
  assert.equal(swatchesOf({ ...kb, ownColors: undefined }, 201), null);
  assert.deepEqual([light("#00FF00"), light("#123456", true), light("#123456")].map((l) => swatchAt(row, l)), [1, 2, -1]);
});

test("a colour of the row can become another, in its own square", () => {
  const changes = { ...kb, ownColors: { colors: ["#ff0000", "#00ff00", "#ff0000"], fades: [], change: true } };
  const row = swatchesOf(changes, 201);
  assert.deepEqual(row.map((s) => s.ask.swatch), [1, 2, 3, undefined]);
  // Two are the same: the one that was pressed.
  const third = { ...light("#00ff00"), ...row[2].ask };
  assert.deepEqual([swatchAt(row, third), swatchAt(row, light("#ff0000"))], [2, 0]);
  const changed = { ...third, color: "#123456" };
  assert.equal(swatchAt(row, changed), 2);
  assert.deepEqual(withChange(row, changed).map((s) => s.shows), [["#ff0000"], ["#00ff00"], ["#123456"], null]);
  // Another effect keeps it; many at once has none.
  assert.deepEqual(choosing(changes, 207, changed), { mode: 207 });
  const many = { ...changed, ...row[3].ask };
  assert.deepEqual([swatchAt(row, many), many.swatch, withChange(row, many)[2].shows[0]], [3, undefined, "#ff0000"]);
  // A row that can't change knows no numbers.
  assert.equal(swatchAt(swatchesOf(kb, 201), changed), -1);
});

test("another square of the same colour is something to save", () => {
  const red = { ...light("#ff0000"), swatch: 1 };
  assert.ok(sameEffect(red, { ...red, color: "#FF0000" }) && !sameEffect(red, { ...red, swatch: 3 }));
  assert.ok(!sameEffect(red, { ...red, brightness: 1 }) && !sameEffect(red, { ...red, rainbow: true }));
  // Many at once has no square.
  assert.ok(sameEffect({ ...red, rainbow: true }, { ...red, rainbow: true, swatch: undefined }));
});

test("a colour that another program changed is the saved light's too", () => {
  const now = { ownColors: { colors: ["#ff0000", "#00ff00", "#123456"], fades: [], change: true } };
  const saved = { ...light("#0000ff"), swatch: 3 };
  const theirs = { ...saved, color: "#123456" };
  // Only the brightness is being edited: it follows. An own colour stays.
  assert.deepEqual(followed(now, { appliedEffect: saved, effect: { ...saved, brightness: 2 } }), { appliedEffect: theirs, effect: { ...theirs, brightness: 2 } });
  const own = { ...saved, color: "#abcdef" };
  assert.deepEqual(followed(now, { appliedEffect: saved, effect: own }), { appliedEffect: theirs, effect: own });
  // Saved before the squares had numbers: the one that is chosen now.
  const { swatch: _, ...old } = saved;
  assert.deepEqual(followed({ ...now, effectNow: theirs }, { appliedEffect: old, effect: old }), { appliedEffect: theirs, effect: theirs });
  const nothing = [theirs, { ...saved, rainbow: true }, light("#00ff00"), old, null];
  for (const appliedEffect of nothing) assert.equal(followed(now, { appliedEffect, effect: saved }), null);
  assert.equal(followed({ ownColors: { ...now.ownColors, change: false } }, { appliedEffect: saved, effect: saved }), null);
});

test("a colour it doesn't have becomes its rainbow", () => {
  assert.deepEqual(choosing(kb, 210, light("#ff8a3d")), { mode: 210, color: "#ffffff", rainbow: true });
  assert.deepEqual(choosing(kb, 210, light("#00ff00")), { mode: 210 });
  assert.deepEqual(choosing(kb, 202, light("#ff8a3d")), { mode: 202 });
  assert.deepEqual([201, 202, 207, 210].filter((m) => standsStill(kb, m)), [207]);
});

test("the light on the keyboard is compared by what its effect uses", () => {
  const steady = { ...light("#00ff00"), mode: 207 };
  assert.ok(sameOwnLight(kb, steady, { ...steady, speed: 1, direction: 1, color: "#00FF00" }));
  assert.ok(!sameOwnLight(kb, steady, { ...steady, color: "#ff0000" }) && !sameOwnLight(kb, steady, { ...steady, brightness: 2 }));
  assert.ok(sameOwnLight(kb, { ...steady, rainbow: true }, { ...steady, rainbow: true, color: "#ffffff" }));
  assert.ok(!sameOwnLight(kb, light("#00ff00"), { ...light("#00ff00"), speed: 1 }));
});

test("every effect of these keyboards has its name, and a picture when it is known", () => {
  const unseen = {};
  for (const [id, m] of Object.entries(MODEL_FILES)) {
    if (!m.ownEffects || m.magnetic) continue;
    for (const e of effectsOf(m, [])) for (const text of LANGUAGES) assert.match(text, new RegExp(`"fx\\.${e.id}": "`), `${id}: ${e.id}`);
    unseen[id] = m.ownEffects.map((e) => e.mode).filter((n) => !hasPicture(n));
  }
  assert.deepEqual(unseen, {
    "ajazz-ak108-v2": [210, 214, 220],
    "ajazz-ak820": [],
    "ajazz-ak820-max": [],
  });
  // Two lights pass each other: a key lights twice, except where they meet.
  const two = previewOf(209, "#ffffff", false).keys;
  assert.ok(two.every((k) => k.also !== undefined && k.also !== k.lag));
  assert.equal(previewOf(201, "#ffffff", false).keys[0].also, undefined);
  // The spiral goes over every key once.
  const order = previewOf(234, "#ffffff", false).keys.map((k) => Math.round(k.lag * 40)).sort((a, b) => a - b);
  assert.deepEqual(order, Array.from({ length: 24 }, (_, i) => i));
});

test("what is different is said with its reason, in every language", () => {
  const ids = (protocol, features, more) => differencesOf({ protocol, features, facts: { ...facts[protocol], ...more } }).map((d) => d.body);
  assert.deepEqual(ids("sonix-ff13", ["lighting"]), []);
  const now = ids("shinetek-ff02", ["lighting", "keymap"]);
  assert.ok(now.includes("diff.brief") && now.includes("diff.macros.none"));
  // Both go by themselves when that changes.
  const later = ids("shinetek-ff02", ["lighting", "keymap", "macros"], { briefLights: true });
  assert.ok(!later.includes("diff.brief") && !later.includes("diff.macros.none"));
  for (const family of Object.keys(facts))
    for (const d of differencesOf({ protocol: family, features: [], facts: facts[family] }))
      for (const key of [d.title, d.body]) for (const text of LANGUAGES) assert.ok(text.includes(`"${key}": "`), key);
  const shows = Object.fromEntries(Object.entries(facts).map(([f, known]) => [f, briefLights({ facts: known })]));
  assert.deepEqual(shows, { "sonix-ff13": "always", "ajazz-aa": "always", "shinetek-ff02": "over", "shinetek-ff01": "none", sparklink: "none" });
  // A rule's light never comes by itself there, whatever its owner allowed
  // the alerts.
  const allowed = { facts: facts["shinetek-ff02"], alertLights: { state: "on", limit: null } };
  assert.deepEqual([briefLights(allowed), ruleLights(allowed), ruleLights(null)], ["always", "over", "always"]);
});
