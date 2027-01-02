// The one save of macros and the keys that run them (app/src/lib/jointSave.ts):
// its order on every kind of keyboard, what waits when one part is locked, and
// what is left when the second part fails.
//
//   node --test tools/joint-save.test.mjs

import assert from "node:assert/strict";
import { test } from "node:test";
import { deletedSlots, keysAfter, PartlySaved, playedSlots, saveParts, savePlan, slotsAfter } from "../app/src/lib/jointSave.ts";

const macro = (code) => ({
  name: "",
  steps: [
    { kind: "key-down", code, delayMs: 10 },
    { kind: "key-up", code, delayMs: 10 },
  ],
});
const run = (slot, mode = "once") => ({ kind: "macro", slot, mode, count: 1 });
const A = { kind: "key", modifiers: 0, code: 4 };
const copy = (x) => JSON.parse(JSON.stringify(x));
const still = () => {};
const same = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
const layers = (base = {}, fn = {}) => ({ base, fn });

/**
 * A keyboard, and the page's two edits of it. Both writes check what the real
 * ones do:
 * - no key may run an empty place;
 * - "sparklink": the mark of either record covers the macros' heads, so it is
 *   another one after the other part was written, and a write against an old
 *   one is refused;
 * - "shinetek": a macro goes out with its key; without one it stays here.
 */
function board(kind, start) {
  const on = copy(start);
  const log = [];
  const fail = new Set();
  let rev = 1;
  const page = { saved: copy(start), draft: copy(start), mark: { macros: 1, keys: 1 } };
  const ends = (ok, what) => {
    if (!ok) throw new Error(what);
  };
  const write = (part) => async (skipKeyCheck) => {
    log.push(skipKeyCheck ? `${part} (not asked)` : part);
    if (fail.delete(part)) throw new Error("device disconnected");
    if (kind === "sparklink") ends(page.mark[part] === rev, "changed in another program");
    if (part === "macros") {
      for (const slot of playedSlots(on.keys)) ends(page.draft.macros[slot], `a key runs place ${slot}`);
      on.macros = copy(page.draft.macros);
    } else {
      for (const slot of playedSlots(page.draft.keys)) if (!playedSlots(on.keys).has(slot)) ends(on.macros[slot] || deletes(), `a key runs place ${slot}`);
      on.keys = copy(page.draft.keys);
    }
    page.saved[part] = copy(page.draft[part]);
    rev += 1;
    page.mark[part] = rev;
  };
  // With a deletion the keys go first: a new macro's key waits for it.
  const deletes = () => deletedSlots(page.saved.macros, page.draft.macros).length > 0;
  const again = (part) => async () => {
    log.push(`read ${part}`);
    ends(same(on[part], page.saved[part]), "changed in another program");
    page.mark[part] = rev;
  };
  const writers = { macros: { write: write("macros"), again: again("macros") }, keys: { write: write("keys"), again: again("keys") } };
  const state = (blocked = {}) => {
    const { saved, draft } = page;
    const dirty = draft.macros.flatMap((m, i) => (same(m, saved.macros[i]) ? [] : [i]));
    const keys = ["base", "fn"].flatMap((layer) =>
      [...new Set([...Object.keys(saved.keys[layer]), ...Object.keys(draft.keys[layer])])]
        .filter((led) => !same(saved.keys[layer][led], draft.keys[layer][led]))
        .map((led) => ({ layer, led: Number(led) })),
    );
    return {
      macros: { saved: saved.macros, draft: draft.macros, fixed: start.fixed ?? [], dirty, unsure: false, blocked: blocked.macros ?? null },
      keys: { saved: saved.keys, draft: draft.keys, pending: keys.length > 0, dirty: keys, blocked: blocked.keys ?? null },
    };
  };
  return { on, log, fail, page, state, save: (blocked) => saveParts(savePlan(state(blocked)).parts, writers, still) };
}

const KINDS = ["04 xx", "aa", "shinetek", "sparklink"];

for (const kind of KINDS) {
  test(`${kind}: a new macro goes before its key`, async () => {
    const b = board(kind, { macros: [null, null], keys: layers() });
    b.page.draft.macros[0] = macro(4);
    b.page.draft.keys.base[9] = run(0);
    await b.save();
    assert.deepEqual(b.log, ["macros", "read keys", "keys (not asked)"]);
    assert.deepEqual(b.on, b.page.draft);
  });

  test(`${kind}: the keys fail after the macros, and the next save sends only them`, async () => {
    const b = board(kind, { macros: [null, null], keys: layers({ 9: A }) });
    b.page.draft.macros[0] = macro(4);
    b.page.draft.keys.base[9] = run(0);
    b.fail.add("keys");
    await assert.rejects(b.save(), (e) => e instanceof PartlySaved && e.done === "macros" && /disconnected/.test(e.message));
    assert.deepEqual(b.on.keys.base[9], A, "the key still does its old job");
    b.log.length = 0;
    await b.save();
    assert.deepEqual(b.log, ["keys"]);
    assert.deepEqual(b.on, b.page.draft);
  });

  test(`${kind}: a macro is deleted after its keys`, async () => {
    const b = board(kind, { macros: [macro(4), null], keys: layers({ 9: run(0) }, { 10: run(0) }) });
    b.page.draft = { macros: [null, null], keys: layers() };
    await b.save();
    assert.deepEqual(b.log, ["keys", "read macros", "macros (not asked)"]);
    assert.deepEqual(b.on, b.page.draft);
  });

  test(`${kind}: the macros fail after the keys: the deleted one only stays in the memory`, async () => {
    const b = board(kind, { macros: [macro(4), null], keys: layers({ 9: run(0) }) });
    // Deleted, and a new one for another key in the same save.
    b.page.draft = { macros: [null, macro(5)], keys: layers({ 10: run(1) }) };
    b.fail.add("macros");
    await assert.rejects(b.save(), (e) => e instanceof PartlySaved && e.done === "keys");
    assert.equal(playedSlots(b.on.keys).has(0), false, "no key runs the deleted one");
    assert.ok(b.on.macros[0]);
    b.log.length = 0;
    await b.save();
    assert.deepEqual(b.log, ["macros"]);
    assert.deepEqual(b.on, b.page.draft);
  });

  test(`${kind}: nothing went when the first part fails`, async () => {
    const b = board(kind, { macros: [null], keys: layers() });
    const before = copy(b.on);
    b.page.draft.macros[0] = macro(4);
    b.page.draft.keys.base[9] = run(0);
    b.fail.add("macros");
    await assert.rejects(b.save(), (e) => !(e instanceof PartlySaved) && /disconnected/.test(e.message));
    assert.deepEqual(b.on, before);
    assert.deepEqual(b.log, ["macros"]);
  });
}

test("sparklink: the second part is refused without reading the record again", async () => {
  const b = board("sparklink", { macros: [null], keys: layers() });
  b.page.draft.macros[0] = macro(4);
  b.page.draft.keys.base[9] = run(0);
  const { parts } = savePlan(b.state());
  const writers = { macros: { again: async () => {}, write: async () => {} }, keys: { again: async () => {}, write: async () => {} } };
  await saveParts(parts, writers, still);
  await b.save();
  assert.deepEqual(b.on, b.page.draft);
  // The mark is the other part's by now.
  b.page.draft.keys.base[9] = run(0, "hold");
  b.page.mark.keys -= 1;
  await assert.rejects(b.save(), /changed in another program/);
});

test("another program changed the keys between the two writes", async () => {
  const b = board("aa", { macros: [null], keys: layers() });
  b.page.draft.macros[0] = macro(4);
  b.page.draft.keys.base[9] = run(0);
  b.on.keys.base[20] = A;
  await assert.rejects(b.save(), (e) => e instanceof PartlySaved && e.done === "macros" && /another program/.test(e.message));
});

test("only one part changed: only that one is written, and held keys are asked about", async () => {
  const b = board("04 xx", { macros: [macro(4)], keys: layers({ 9: run(0) }) });
  b.page.draft.keys.base[9] = run(0, "toggle");
  await b.save();
  b.page.draft.macros[0] = macro(5);
  await b.save();
  assert.deepEqual(b.log, ["keys", "macros"]);
});

test("locked macros don't hold a plain key back", () => {
  const b = board("aa", { macros: [null], keys: layers() });
  b.page.draft.macros[0] = macro(4);
  b.page.draft.keys.base[3] = A;
  assert.deepEqual(savePlan(b.state({ macros: "locked" })), { parts: ["keys"], blocked: null, lost: [] });
  // But a key that needs the macro does.
  b.page.draft.keys.base[9] = run(0);
  assert.deepEqual(savePlan(b.state({ macros: "locked" })), { parts: [], blocked: "locked", lost: [] });
});

test("locked keys: a macro a key still runs can't be deleted", () => {
  const b = board("aa", { macros: [macro(4), null], keys: layers({ 9: run(0) }) });
  b.page.draft = { macros: [null, null], keys: layers() };
  assert.deepEqual(savePlan(b.state({ keys: "locked" })), { parts: [], blocked: "locked", lost: [] });
  b.page.draft = { macros: [macro(4), macro(5)], keys: layers({ 9: run(0), 3: A }) };
  assert.deepEqual(savePlan(b.state({ keys: "locked" })), { parts: ["macros"], blocked: null, lost: [] });
});

test("nothing pending: nothing to save", () => {
  const b = board("aa", { macros: [macro(4)], keys: layers({ 9: run(0) }) });
  assert.deepEqual(savePlan(b.state({ macros: "locked", keys: "locked" })), { parts: [], blocked: null, lost: [] });
});

test("a cut-off write is sent again although nothing differs", () => {
  const b = board("04 xx", { macros: [macro(4)], keys: layers() });
  const s = b.state();
  s.macros.unsure = true;
  assert.deepEqual(savePlan(s).parts, ["macros"]);
});

test("nothing goes that would leave a key without a macro", () => {
  const lost = (holds, draft, blocked) => {
    const b = board("aa", holds);
    b.page.draft = { ...copy(holds), ...draft };
    const plan = savePlan(b.state(blocked));
    assert.equal(plan.parts.length === 0, plan.lost.length > 0);
    return plan.lost.map((k) => `${k.layer}:${k.led}`);
  };
  const M = [macro(4), macro(5)];
  // A changed key on an empty place; a key whose macro goes, on either layer.
  assert.deepEqual(lost({ macros: M, keys: layers() }, { keys: layers({ 9: run(7) }) }), ["base:9"]);
  assert.deepEqual(lost({ macros: M, keys: layers({ 9: run(1) }, { 10: run(0) }) }, { macros: [null, macro(5)] }), ["fn:10"]);
  // Not when the key gets something else with it, or the macro is there.
  assert.deepEqual(lost({ macros: M, keys: layers({ 9: run(0) }) }, { macros: [null, macro(5)], keys: layers({ 9: run(1) }) }), []);
  // Another program's macro isn't in the list, but it is there.
  assert.deepEqual(lost({ macros: [null, macro(5)], keys: layers(), fixed: [0] }, { keys: layers({ 9: run(0) }) }), []);
  // A key that had none before, and isn't changed, doesn't hold the rest back.
  assert.deepEqual(lost({ macros: M, keys: layers({ 9: run(7) }) }, { keys: layers({ 9: run(7), 3: A }) }), []);
});

test("another keyboard: stopped before the next write, and before reading for it", async () => {
  const log = [];
  let here = true;
  const writer = (name) => ({
    write: async () => {
      log.push(name);
      here = false;
    },
    again: async () => void log.push(`read ${name}`),
  });
  const gone = () => {
    if (!here) throw new Error("another keyboard");
  };
  await assert.rejects(saveParts(["macros", "keys"], { macros: writer("macros"), keys: writer("keys") }, gone), (e) => e instanceof PartlySaved && e.done === "macros");
  assert.deepEqual(log, ["macros"]);
  await assert.rejects(saveParts(["keys"], { keys: writer("keys") }, gone), (e) => !(e instanceof PartlySaved));
  assert.deepEqual(log, ["macros"]);
});

test("after a save: what was edited meanwhile, the rest as the keyboard has it", () => {
  const eq = (a, b) => a === b;
  // Sent a and b; b came back as B; meanwhile a was changed and c added.
  assert.deepEqual(slotsAfter(["x", "b", "c"], ["a", "b"], ["a", "B"], eq), ["x", "B", "c"]);
  assert.deepEqual(slotsAfter([null, "b"], ["a", "b"], ["a", "b"], eq), [null, "b"], "deleted meanwhile");
  assert.deepEqual(keysAfter({ 1: "x", 3: "c" }, { 1: "a", 2: "b" }, { 1: "a", 2: "b" }, eq), { 1: "x", 3: "c" }, "2 was taken off");
  assert.deepEqual(keysAfter({ 1: "a" }, { 1: "a" }, { 1: "A" }, eq), { 1: "A" });
});
