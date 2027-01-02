// The test guide for the kinds of keyboard nobody of the project has: its
// steps, buttons and progress (app/src/lib/kindGuideRules.ts). What its owner
// sees is in tools/e2e/kind-guide.mjs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  KIND_TEXT_MAX,
  KIND_WAYS,
  STOPS_MAX,
  afterCable,
  allPressed,
  asksApart,
  asksForLight,
  buttonsOf,
  canGoOn,
  countOf,
  followKind,
  freshKind,
  halfway,
  isWay,
  kindInvites,
  kindMarked,
  kindState,
  kindText,
  keysInManual,
  macroKeys,
  mannerOf,
  opensAt,
  paintedBefore,
  pickedLight,
  parseKinds,
  questionsOf,
  screenAfter,
  screenBefore,
  screensOf,
  undoOf,
  unreadOf,
  allKeysGo,
  answersGone,
  keysChangedBefore,
  staysText,
  waitingText,
  withKindStop,
} from "../app/src/lib/kindGuideRules.ts";

const facts = JSON.parse(readFileSync(new URL("../app/src/bindings/family-facts.json", import.meta.url), "utf8"));
const board = (family, features, more = {}) => ({
  modelName: "AK820",
  firmware: "1.00",
  oneColor: false,
  features,
  facts: facts[family],
  ...more,
});
const LIT = ["lighting", "per-key-rgb", "keymap"];
const KINDS = {
  colors: board("shinetek-ff02", [...LIT, "battery"]),
  reads: board("sparklink", [...LIT, "macros"]),
  oneColor: board("shinetek-ff01", ["lighting", "keymap"], { oneColor: true }),
};
const NOTHING = { pressed: 0, light: null, noted: null, replugged: false };
const LIGHT = { effect: { mode: 201, color: "#ff0000", rainbow: false, brightness: 5, speed: 3, direction: 0 }, exact: true, change: "same" };

test("the families it is for, and no other", () => {
  const acts = Object.keys(facts).filter((f) => facts[f].guideActs);
  assert.deepEqual(acts.sort(), ["shinetek-ff01", "shinetek-ff02", "sparklink"]);
  for (const f of Object.keys(facts)) assert.equal(facts[f].makersPage !== null, facts[f].guideActs, f);
});

test("each kind has its steps, in the order the owner approved", () => {
  const steps = (k) => freshKind(KINDS[k]).steps.join(" ");
  assert.equal(steps("colors"), "ask light effect cable live perKey keymap");
  assert.equal(steps("reads"), "ask backup effect cable keymap macros perKey");
  assert.equal(steps("oneColor"), "light effect cable keymap");
  for (const [k, kb] of Object.entries(KINDS)) assert.equal(mannerOf(kb), k);
  // A feature the keyboard doesn't offer isn't tried.
  assert.equal(freshKind(board("shinetek-ff02", ["keymap"])).steps.join(" "), "ask light cable keymap");
  assert.deepEqual(questionsOf(freshKind(KINDS.colors).steps), ["painted", "keys", "broken"]);
  assert.deepEqual(questionsOf(freshKind(KINDS.oneColor).steps), ["keys", "broken"]);
});

test("what can't be read back is said until the keyboard says otherwise", () => {
  const unread = (p) => ["light", "colors", "keys"].filter((u) => unreadOf(p, u)).join();
  assert.equal(unread(freshKind(KINDS.colors)), "light,colors,keys");
  assert.equal(unread(freshKind(KINDS.oneColor)), "light,colors,keys");
  assert.equal(unread(freshKind(KINDS.reads)), "", "there is a backup of it");
  assert.equal(unread({ ...freshKind(KINDS.colors), unread: ["colors", "keys"] }), "colors,keys");
  // Kept with the progress: the warning is there when the guide is opened again.
  const kept = parseKinds({ k: { ...freshKind(KINDS.colors), unread: ["keys", "other", "light"] } }).k;
  assert.deepEqual(kept.unread, ["light", "keys"]);
  assert.equal("unread" in parseKinds({ k: freshKind(KINDS.colors) }).k, false);
});

test("a keyboard with one list of changed keys says that all of them go", () => {
  const one = freshKind(KINDS.oneColor);
  assert.equal(allKeysGo(one), true, "before it has answered, too");
  assert.equal(allKeysGo({ ...one, unread: ["light", "all-keys"] }), true);
  for (const k of ["colors", "reads"]) assert.equal(allKeysGo(freshKind(KINDS[k])), false);
  assert.deepEqual(parseKinds({ k: { ...one, unread: ["all-keys", "light"] } }).k.unread, ["light", "all-keys"]);
  for (const [answer, asked] of [["yes", true], ["unknown", true], ["no", false], [undefined, false]])
    assert.equal(keysChangedBefore({ ...one, questions: { keys: answer } }), asked, String(answer));
});

test("nothing is asked for before the risk is accepted and the questions answered", () => {
  for (const kb of Object.values(KINDS)) {
    let p = freshKind(kb);
    assert.equal(p.at, "read");
    assert.equal(canGoOn(p, NOTHING, false), false);
    p = { ...p, accepted: true };
    assert.equal(canGoOn(p, NOTHING, false), false, "the questions");
    for (const q of questionsOf(p.steps)) p = { ...p, questions: { ...p.questions, [q]: "unknown" } };
    assert.equal(canGoOn(p, NOTHING, false), true);
    assert.equal(canGoOn({ ...p, accepted: false }, NOTHING, false), false, "the box");
    // Not even a locked page leads past it.
    assert.equal(opensAt({ ...p, accepted: false, at: "effect", cable: "same" }, "keymap"), "read");
  }
});

test("what a step changes, its last button puts back", () => {
  const backs = { "light-back": "light", "key-back": "key", "macro-back": "macro", "paint-back": "light" };
  const changes = { "light-dimmer": "light", "light-steady": "light", "light-other": "light", "paint-esc": "light", "key-change": "key", "macro-put": "macro" };
  const heard = { light: { mode: 201, brightness: 5, exact: true, how: "heard" } };
  for (const p of [...Object.values(KINDS).map(freshKind), { ...freshKind(KINDS.colors), ...heard }]) {
    for (const step of p.steps) {
      const buttons = buttonsOf(step, p);
      if (!isWay(step)) {
        assert.ok(buttons.flat().every((a) => !changes[a]), `${step} writes`);
        continue;
      }
      const left = new Set();
      for (const a of buttons.flat()) {
        if (changes[a]) left.add(changes[a]);
        if (backs[a]) left.delete(backs[a]);
      }
      assert.equal(left.size, 0, `${p.manner} ${step}`);
      // The live lights end by themselves (guide.rs).
      const undo = undoOf(step, p.manner);
      assert.ok(backs[undo], step);
      // Halfway: between the first button and the last.
      const at = { ...p, accepted: true, at: step };
      for (let n = 0; n <= buttons.length; n++) {
        assert.equal(halfway(at, n), n > 0 && n < buttons.length, `${step} ${n}`);
        assert.equal(allPressed(at, step, n), n === buttons.length);
      }
    }
  }
  // The first thing ever written is the smallest: what it has already, or one
  // level less. Of a light from a list nobody knows the level, so a steady one
  // comes first and is made dimmer.
  const effect = (k, more = {}) => buttonsOf("effect", { ...freshKind(KINDS[k]), ...more });
  assert.deepEqual(effect("colors", heard), [["light-dimmer"], ["light-steady"], ["light-back"]]);
  const picked = [["light-steady"], ["light-dimmer"], ["light-back"]];
  assert.deepEqual(effect("colors"), picked);
  assert.deepEqual(effect("colors", { light: { ...heard.light, exact: false, how: "picked" } }), picked);
  assert.deepEqual(effect("oneColor"), picked);
  assert.deepEqual(effect("reads")[0], ["light-same", "light-dimmer"]);
  assert.deepEqual(effect("reads").at(-1), ["light-back", "compare"]);
  assert.deepEqual(Object.values(KINDS).map((kb) => pickedLight(freshKind(kb))), [true, false, true]);
  assert.deepEqual(afterCable("reads"), ["ask", "after-replug"]);
  assert.deepEqual(afterCable("colors"), ["ask"]);
});

test("the guide goes on after any answer, and only after one", () => {
  for (const kb of Object.values(KINDS)) {
    let p = { ...freshKind(kb), accepted: true };
    const shown = { ...NOTHING };
    const seen = [p.at];
    for (let i = 0; i < 20 && p.at !== "done"; i++) {
      p = { ...p, at: screenAfter(p) };
      seen.push(p.at);
      if (!isWay(p.at)) continue;
      assert.equal(canGoOn(p, { ...shown, pressed: 9 }, true), false, `${p.at} without an answer`);
      for (const r of ["worked", "failed", "skipped"]) assert.equal(canGoOn({ ...p, results: { [p.at]: r } }, shown, true), true, `${p.at} ${r}`);
    }
    assert.deepEqual(seen, screensOf(p));
    assert.equal(screenBefore({ ...p, at: "read" }), "read");
    assert.deepEqual(countOf({ ...p, at: "read" }), { n: 1, count: p.steps.length + 1 });
  }
  const p = { ...freshKind(KINDS.reads), accepted: true };
  assert.equal(canGoOn({ ...p, at: "ask" }, NOTHING, false), false);
  assert.equal(canGoOn({ ...p, at: "ask" }, NOTHING, true), true);
  assert.equal(canGoOn({ ...p, at: "backup" }, { ...NOTHING, pressed: 1 }, true), false);
  assert.equal(canGoOn({ ...p, at: "backup", drawing: "yes" }, NOTHING, true), true);
  assert.equal(canGoOn({ ...p, at: "backup", drawing: "no" }, { ...NOTHING, pressed: 1 }, true), false, "another keyboard's drawing");
  assert.equal(canGoOn({ ...p, at: "cable" }, { ...NOTHING, replugged: true }, true), false);
  assert.equal(canGoOn({ ...p, at: "cable", cable: "stayed" }, NOTHING, true), true);
  const light = { ...freshKind(KINDS.colors), accepted: true, at: "light" };
  assert.equal(canGoOn(light, NOTHING, true), false, "no light to go back to");
  assert.equal(canGoOn(light, { ...NOTHING, light: LIGHT }, true), true);
});

test("a stop is kept for the report; whether the keyboard is locked is the backend's to say", () => {
  let p = { ...freshKind(KINDS.reads), accepted: true, at: "effect" };
  p = withKindStop(p, { state: "stopped", why: "wrong-answer", locked: "untilReplug", reports: ["0503"] });
  assert.deepEqual(p.stops, [{ step: "effect", why: "wrong-answer", reports: ["0503"] }]);
  for (let i = 0; i < 9; i++) p = withKindStop(p, { state: "stopped", why: "no-answer", locked: "untilReplug" });
  assert.equal(p.stops.length, STOPS_MAX);
  p = withKindStop(p, { state: "stopped", why: "magnetic-changed", locked: "forGood" });
  assert.equal(kindState(p), "partial");
  // Nor is it taken from the progress an earlier version kept.
  assert.equal("closed" in parseKinds({ a: { ...p, closed: "magnetic-changed" } }).a, false);
  assert.deepEqual(staysText(["effect", "live", "perKey", "keymap"]), ["kg.stays.light", "kg.stays.esc", "kg.stays.key"]);
  assert.deepEqual(staysText(undefined), []);
});

test("the two looks at a live light come behind it, where it worked", () => {
  const p = { ...freshKind(KINDS.colors), accepted: true, at: "alone", results: { live: "worked" }, looks: { alone: "yes", kept: "lit" } };
  const all = screensOf(p);
  assert.deepEqual(all.slice(all.indexOf("live"), all.indexOf("live") + 3), ["live", "alone", "kept"]);
  assert.deepEqual(countOf(p), countOf({ ...p, at: "live" }));
  assert.equal(screensOf({ ...p, results: { live: "failed" } }).includes("alone"), false);
  assert.equal(screensOf({ ...freshKind(KINDS.reads), results: { live: "worked" } }).includes("alone"), false);
  const back = parseKinds({ a: p }).a;
  assert.deepEqual([back.at, back.looks], ["alone", { alone: "yes", kept: "lit" }]);
  // They are no steps: nobody is asked about the risks again for them.
  assert.equal(followKind(p, KINDS.colors).accepted, true);
  assert.match(kindText(p, [], ""), /comes back by itself after a live light: yes/);
});

test("the firmware is the one the keyboard tells, where it does", () => {
  assert.equal(freshKind(KINDS.colors).firmware, "1.00");
  assert.equal(freshKind(KINDS.reads).firmware, null, "its USB descriptor gives another number");
});

test("the card and its mark", () => {
  const p = freshKind(KINDS.colors);
  assert.deepEqual([kindInvites(p), kindMarked(p), kindState(p)], [true, false, "new"]);
  const away = { ...p, later: true };
  assert.deepEqual([kindInvites(away), kindMarked(away)], [false, true]);
  // Left in the middle, the card says that it goes on, until it is put away.
  const begun = { ...p, accepted: true };
  assert.deepEqual([kindInvites(begun), kindMarked(begun), kindState(begun)], [true, false, "partial"]);
  assert.deepEqual([kindInvites({ ...begun, later: true }), kindMarked({ ...begun, later: true })], [false, true]);
  const all = { ...begun, results: Object.fromEntries(p.steps.filter(isWay).map((s) => [s, "skipped"])) };
  assert.deepEqual([kindInvites(all), kindMarked({ ...all, later: true }), kindState(all)], [false, false, "done"]);
  // A locked page opens the guide at its own step once the first ones, which
  // the others build on, are behind.
  assert.equal(opensAt({ ...begun, at: "effect" }, "keymap"), "effect");
  assert.equal(opensAt({ ...begun, at: "live", cable: "same" }, "keymap"), "keymap");
  assert.equal(opensAt({ ...begun, at: "live", cable: "same" }, "macros"), "live", "not a step of this keyboard");
});

test("a light noted before is asked about once the app was started again", () => {
  const p = { ...freshKind(KINDS.colors), accepted: true };
  for (const at of ["effect", "cable", "live", "perKey", "keymap"]) assert.deepEqual([asksForLight(p, at, false), asksForLight(p, at, true)], [true, false], at);
  for (const at of ["read", "ask", "light", "done"]) assert.equal(asksForLight(p, at, false), false, at);
  assert.equal(asksForLight({ ...freshKind(KINDS.reads), accepted: true }, "keymap", false), false, "it says so itself");
});

test("the macro is known by its keys, whatever letters they type", () => {
  const type = (codes) => codes.reduce((s, c) => ({ ...macroKeys(s.keys, c), ever: s.ever || macroKeys(s.keys, c).all }), { keys: [], ever: false }).ever;
  const word = [..."KEYMOTION"].map((c) => `Key${c}`);
  assert.equal(type(word), true);
  assert.equal(type(["PageDown", "KeyK", ...word, "Enter"]), true);
  assert.equal(type(word.slice(1)), false);
  assert.equal(type([...word.slice(0, 4), "KeyX", ...word.slice(4)]), false);
});

test("a macro that goes onto its key is accepted by itself, as the last step", () => {
  const p = freshKind(board("shinetek-ff02", [...LIT, "macros"]));
  assert.equal(p.steps.at(-1), "macros");
  assert.deepEqual([asksApart("macros", p), asksApart("keymap", p), asksApart("macros", freshKind(KINDS.reads))], [true, false, false]);
  const kept = { ...p, accepted: true, agreed: true };
  assert.equal(parseKinds({ a: kept }).a.agreed, true);
  assert.equal("agreed" in parseKinds({ a: p }).a, false);
  // The results say how the macro came off, or that nobody looked.
  const put = { ...kept, pressed: { macros: 1 } };
  const line = (q) => kindText(q, [], "").split("\n").find((l) => l.startsWith("Macro on Page Down"));
  assert.equal(line(kept), undefined);
  assert.equal(line(put), "Macro on Page Down: nobody saw whether it is gone.");
  assert.equal(line({ ...put, macroOff: "second" }), "Macro on Page Down: gone after the second command only.");
  assert.equal(line({ ...put, macroOff: "later" }), "Macro on Page Down: gone, nobody saw after which command.");
  assert.equal(parseKinds({ a: { ...put, macroOff: "second" } }).a.macroOff, "second");
  // A version that has the step asks whoever accepted the risks without it.
  const before = { ...freshKind(KINDS.colors), accepted: true, at: "done" };
  assert.equal(followKind(before, board("shinetek-ff02", [...LIT, "macros"])).accepted, false);
});

test("what still has to go back is said, as the keyboard takes it", () => {
  const max = { ...freshKind(KINDS.colors), unread: ["colors", "keys"] };
  assert.deepEqual(waitingText(max, undefined), []);
  assert.deepEqual(waitingText(max, ["perKey"]), ["kg.waits.light.tells"]);
  assert.deepEqual(waitingText(freshKind(KINDS.oneColor), ["effect"]), ["kg.waits.light"]);
  assert.deepEqual(waitingText(max, ["live", "keymap"]), ["kg.waits.light.tells", "kg.waits.key"]);
  assert.deepEqual(waitingText(max, ["macros"]), ["kg.waits.macro"]);
  // What was read goes back only on its profile and its side of the switch.
  const reads = freshKind(KINDS.reads);
  assert.deepEqual(waitingText(reads, ["keymap"], 1), ["kg.waits.key", "kg.waits.profile"]);
  assert.deepEqual(waitingText(reads, ["keymap"]), ["kg.waits.key", "kg.waits.switch"]);
  assert.deepEqual(waitingText(reads, undefined, 1), []);
  // Sent three times, and never read back.
  assert.deepEqual(waitingText(reads, ["keymap"], undefined, true), ["kg.waits.key", "kg.cable.body"]);
});

test("what worked and is open no more is asked again", () => {
  const p = { ...freshKind(KINDS.reads), results: { effect: "worked", keymap: "failed" } };
  assert.equal(answersGone(p, ["effect", "restore"]), false);
  assert.equal(answersGone(p, []), true);
  assert.equal(answersGone({ ...p, results: { effect: "failed" } }, []), false, "nothing was ever open");
});

test("only the keys a manual names are told as the keyboard's", () => {
  assert.deepEqual(["ajazz-ak820-max@0.37", "ajazz-ak108-v2@0.29", "ajazz-ak820@0.08", "ajazz-ak820-max-aa@1.00", null].map(keysInManual), [true, false, false, false, false]);
});

test("the progress is read back as it was kept, and what is damaged is left out", () => {
  const p = withKindStop(
    { ...freshKind(KINDS.reads), accepted: true, at: "keymap", questions: { painted: "no", keys: "yes", broken: "unknown" }, results: { effect: "worked" }, cable: "same", drawing: "yes", pressed: { ask: 1, effect: 2 }, light: { mode: 201, brightness: 5, exact: true, how: "heard" } },
    { state: "stopped", why: "no-answer", locked: "untilReplug" },
  );
  assert.deepEqual(parseKinds(JSON.parse(JSON.stringify({ "a@1": p }))), { "a@1": p });
  for (const bad of [null, 3, "x", [], { a: null }, { a: { model: 1 } }, { a: { model: "x", steps: ["effect"], manner: "?" } }]) assert.deepEqual(parseKinds(bad), {});
  const odd = parseKinds({ a: { ...p, at: "screen", results: { effect: "?", clock: "worked" }, questions: 7, stops: [{ step: "x" }, 4], cable: "?" } }).a;
  assert.deepEqual([odd.at, odd.results, odd.questions, odd.stops, odd.cable], ["read", {}, {}, [], undefined]);
  // Never past the risk it wasn't accepted.
  assert.equal(parseKinds({ a: { ...p, accepted: false } }).a.at, "read");
  // A newer Keymotion with other steps for it.
  const less = followKind(p, board("sparklink", ["lighting"]));
  assert.deepEqual([less.steps.join(" "), less.at], ["ask backup effect cable", "read"]);
  assert.equal(followKind(p, KINDS.reads), p);
  // With one step more, or another risk, the first page is asked again; the
  // answers stay.
  const more = followKind({ ...p, steps: p.steps.filter((s) => s !== "macros") }, KINDS.reads);
  assert.deepEqual([more.accepted, more.at, more.results], [false, "read", p.results]);
  const risk = followKind({ ...p, risks: 0 }, KINDS.reads);
  assert.deepEqual([risk.accepted, risk.at, followKind(risk, KINDS.reads)], [false, "read", risk]);
  assert.equal(parseKinds({ a: { ...p, risks: undefined } }).a.risks, 0);
});

test("the text its owner may send", () => {
  let p = { ...freshKind(KINDS.reads), firmware: "1.2.0.1", accepted: true, questions: { painted: "no", keys: "no", broken: "no" }, results: { effect: "worked", keymap: "failed" }, cable: "other", drawing: "yes" };
  p = withKindStop({ ...p, at: "macros" }, { state: "stopped", why: "wrong-answer", locked: "untilReplug", reports: ["0701AB"] });
  const text = kindText(p, ["effect"], "App version: 1.4.3\n");
  for (const line of ["AK820, firmware 1.2.0.1", "Open on this computer: effect.", "Lighting effects: worked.", "Key mapping: failed.", "Macros: not answered.", "Cable: another light", "Stopped at macros: wrong-answer.", "  0701AB", "App version: 1.4.3"])
    assert.ok(text.includes(line), line);
  // What was done comes before the diagnostics, and both ends survive a cut.
  const did = kindText({ ...freshKind(KINDS.colors), pressed: { ask: 1, effect: 3, perKey: 1 }, unread: ["colors", "keys"], light: { mode: 209, brightness: 4, exact: true, how: "heard" } }, [], "report");
  for (const line of ["Light to go back to: effect 209, brightness 4, heard from the keyboard.", "can't be asked for its colors, keys.", "Buttons pressed: ask 1/1, effect 3/3, live 0/1, perKey 1/2, keymap 0/2."]) assert.ok(did.includes(line), line);
  assert.ok(did.indexOf("Buttons pressed") < did.indexOf("report"));
  const long = kindText(p, [], `begins ${"x".repeat(20_000)} ends`);
  assert.ok(long.length <= KIND_TEXT_MAX && long.includes("begins") && long.trimEnd().endsWith("ends") && long.includes("characters left out"));
  assert.equal(paintedBefore(p), false);
  assert.equal(paintedBefore({ ...p, questions: { painted: "unknown" } }), true);
  assert.ok(KIND_WAYS.every((w) => !kindText(freshKind(KINDS.colors), [], "").includes("undefined")) );
});
