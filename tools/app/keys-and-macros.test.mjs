// Macros and the keys that run them, through the app's own stores and its one
// save (app/src/lib/keysAndMacros.ts), with a stand-in keyboard.
//
//   node --test "tools/app/*.test.mjs"      (needs app/node_modules)

import assert from "node:assert/strict";
import { after, test } from "node:test";
import { loadApp } from "./load.mjs";

const copy = (x) => structuredClone(x);
const steps = (code) => [
  { kind: "key-down", code, delayMs: 10 },
  { kind: "key-up", code, delayMs: 10 },
];
const macro = (code, name = `m${code}`) => ({ name, steps: steps(code) });
const run = (slot, mode = "once") => ({ kind: "macro", slot, mode, count: 1 });
const A = { kind: "key", modifiers: 0, code: 4 };
const [F9, F10, F11] = [9, 10, 11];
const RULE = { "04 xx": "ff13", aa: "aa", shinetek: "each", sparklink: "steps" };
const KINDS = Object.keys(RULE);

/** The backend, as far as keys and macros go (device.rs, pages.rs): what each
 *  keyboard holds, and which one is connected. */
const backend = {
  boards: {},
  connected: null,
  log: [],
  /** Called as a write begins and as it ends; either can fail it. */
  begins: async () => {},
  ends: async () => {},
  actions: [],

  marks(b) {
    // "04 xx" and Shinetek report nothing. SparkLink's mark of either record
    // covers the macros' heads.
    if (b.kind === "04 xx" || b.kind === "shinetek") return { keys: null, macros: null };
    return b.kind === "aa" ? { keys: `k${b.keysRev}`, macros: `m${b.macrosRev}` } : { keys: `k${b.keysRev}${b.macrosRev}`, macros: `m${b.keysRev}${b.macrosRev}` };
  },
  async getKeymapState(id) {
    const b = backend.boards[id];
    const layer = (l) => ({ assignments: Object.entries(copy(b.keys[l])).map(([led, action]) => ({ led: Number(led), action })), writtenMs: 1, fixed: [], builtin: [], pinned: [], unsure: false });
    return { base: layer("base"), fn: layer("fn"), readMs: null, source: backend.marks(b).keys };
  },
  async getMacrosState(id) {
    const b = backend.boards[id];
    return { slots: copy(b.macros), writtenMs: 1, budget: 2700, maxSlots: 100, minDelayMs: 10, maxName: 40, fixed: copy(b.fixed), readMs: null, source: backend.marks(b).macros, unsure: false };
  },
  async write(part, base, change) {
    backend.log.push(part);
    await backend.begins(part);
    // It goes to whatever is connected.
    const id = backend.connected;
    const b = backend.boards[id];
    if (base !== null && base !== backend.marks(b)[part]) throw new Error(`the keyboard's ${part} changed in another program since Keymotion read them`);
    change(b);
    b[`${part}Rev`] += 1;
    await backend.ends(part);
    return id;
  },
  async applyKeymap(layer, assignments, base) {
    const id = await backend.write("keys", base, (b) => {
      b.keys[layer] = Object.fromEntries(copy(assignments).map((a) => [a.led, a.action]));
    });
    return backend.getKeymapState(id);
  },
  async applyMacros(slots, base) {
    const id = await backend.write("macros", base, (b) => {
      b.macros = copy(slots);
    });
    return backend.getMacrosState(id);
  },
  async getActions() {
    return { actions: copy(backend.actions.filter(Boolean)), listening: "on" };
  },
  async saveAction(slot, name, job) {
    await backend.begins("action");
    const at = slot ?? backend.actions.length;
    backend.actions[at] = { slot: at, name, job, shortcut: null, on: true, tried: false, keys: [], key: { kind: "media", usage: 0x1d0 + at } };
    return at;
  },
  async tidyActions(slots) {
    for (const s of slots) delete backend.actions[s];
  },

  /** What the page said became of an agent's proposal. */
  told: [],
  async getAgentProposal() {
    return { waiting: null, ended: null };
  },
  async onAgentProposal(cb) {
    backend.propose = cb;
    return () => {};
  },
  async onAgentKeys(cb) {
    backend.ask = (changes) => new Promise((done) => {
      backend.answerAgentKeys = async (id, answer) => done(answer);
      cb({ id: 7, changes });
    });
    return () => {};
  },
  async tellAgentProposal(id, outcome) {
    backend.told.push(`${id} ${outcome}`);
  },
};

const app = await loadApp(["keymap.ts", "macros.ts", "keysAndMacros.ts", "beforeSave.ts", "store.ts", "jointSave.ts", "errors.ts", "keyActions.ts", "recorder.ts", "macroSpeed.ts", "proposals.ts"], backend);
after(() => app.close());
const { useKeymap, useMacros, useSaving, useBeforeSave, useApp } = app;
const t = (key, vars = {}) => `${key}${vars.keys ? ` ${vars.keys}` : ""}`;

const keyboard = (id, kind, over = {}) => ({
  recordId: id,
  modelId: id,
  connection: "usb",
  hasCommandChannel: true,
  features: ["keymap", "macros"],
  modes: [{ connection: "usb", features: ["keymap", "macros"] }],
  facts: { writable: true },
  featureStates: [],
  limits: { macroBudget: RULE[kind], keyActions: {} },
  geometry: { keys: [F9, F10, F11].map((led) => ({ led, hid: 0x42, label: `F${led}` })) },
  ...over,
});

let count = 0;
/** Another keyboard of `kind` is connected, with this on it. */
async function connect(kind, { macros = [], base = {}, fn = {}, fixed = [], over } = {}) {
  const id = `kb${++count}`;
  backend.boards[id] = { kind, macros: copy(macros), keys: { base: copy(base), fn: copy(fn) }, fixed, keysRev: 1, macrosRev: 1 };
  backend.connected = id;
  const kb = keyboard(id, kind, over);
  useApp.setState({ keyboards: [kb] });
  await app.loadKeysAndMacros(id);
  return { id, kb, on: backend.boards[id] };
}

/** One keyboard, and what the pages do with it. */
async function start(kind, holds) {
  Object.assign(backend, { log: [], actions: [], begins: async () => {}, ends: async () => {} });
  const { id, kb, on } = await connect(kind, holds);
  const keys = () => useKeymap.getState();
  const macros = () => useMacros.getState();
  return {
    id,
    kb,
    on,
    keys,
    macros,
    give: (led, slot, mode) => app.giveMacro({ layer: "base", led }, run(slot, mode), kb),
    free: (led) => keys().assign(led, { kind: "default" }, "base"),
    record: (code) => macros().create({ name: "", steps: steps(code) }, "Macro"),
    pending: () => app.pendingOf(kb, t, macros(), keys()),
    save: () => app.saveKeysAndMacros(kb, t),
  };
}

/** No key of the keyboard runs a place without a macro. */
function sound({ on }) {
  for (const a of [...Object.values(on.keys.base), ...Object.values(on.keys.fn)])
    if (a.kind === "macro") assert.ok(on.macros[a.slot] || on.fixed.some((f) => f.slot === a.slot), `a key runs M${a.slot + 1}, which isn't there`);
}

for (const kind of KINDS) {
  test(`${kind}: a macro and its key, recorded, saved, deleted and brought back`, async () => {
    const k = await start(kind);
    const slot = k.record(11);
    k.give(F9, slot);
    assert.deepEqual([k.pending().macros, k.pending().keys, k.pending().blocked], [1, 1, null]);
    await k.save();
    assert.deepEqual(backend.log, ["macros", "keys"]);
    assert.deepEqual(k.on.keys.base, { [F9]: run(0) });
    sound(k);

    k.free(F9);
    k.macros().remove(0);
    await k.save();
    assert.deepEqual(backend.log.slice(2), ["keys", "macros"]);
    assert.deepEqual([k.on.keys.base, k.on.macros], [{}, []]);

    app.goBack();
    assert.equal(useBeforeSave.getState().back, true);
    assert.deepEqual([k.pending().macros, k.pending().keys], [1, 1], "both come back, as edits");
    await k.save();
    assert.deepEqual([k.on.keys.base, k.on.macros.length], [{ [F9]: run(0) }, 1]);
    sound(k);
  });

  test(`${kind}: the macro is deleted, and "Cancel" on its key brings it back`, async () => {
    const k = await start(kind, { macros: [macro(4), macro(5)], base: { [F9]: run(0), [F10]: run(0) } });
    k.free(F9);
    k.free(F10);
    k.macros().remove(0);
    app.takeBack({ layer: "base", led: F9 });
    assert.deepEqual(k.macros().draft, [macro(4), macro(5)]);
    assert.deepEqual([k.pending().macros, k.pending().keys], [0, 1], "the other key stays taken off");
    await k.save();
    assert.deepEqual(k.on.keys.base, { [F9]: run(0) });
    sound(k);
  });

  test(`${kind}: a key whose macro is gone is never saved, whatever brought it there`, async () => {
    // Only the key's edit goes back; only the macros' edits are dropped; a
    // deletion waits and a key still runs it.
    const cases = [
      async (k) => {
        k.free(F9);
        k.macros().remove(0);
        k.keys().revertKey(F9, "base");
      },
      async (k) => {
        k.give(F10, k.record(7));
        k.macros().discard();
      },
      async (k) => k.macros().remove(0),
      async (k) => k.keys().assign(F10, run(6), "base"),
    ];
    for (const [i, edit] of cases.entries()) {
      const k = await start(kind, { macros: [macro(4)], base: { [F9]: run(0) } });
      await edit(k);
      const before = copy(k.on);
      const { blocked } = k.pending();
      assert.equal(blocked, `save.noMacro F${i % 2 ? F10 : F9}`, `case ${i + 1}`);
      await assert.rejects(k.save(), (e) => e instanceof app.CantSave && app.explainError(e, t).message === blocked && !app.explainError(e, t).unexpected);
      assert.deepEqual([k.on, backend.log], [before, []], "nothing was written");
    }
  });

  test(`${kind}: a profile writes macros while a macro and its key wait: both edits go`, async () => {
    const k = await start(kind, { macros: [macro(4)], base: { [F9]: run(0) } });
    k.give(F10, k.record(7));
    k.on.macros = [macro(20)];
    k.on.macrosRev += 1;
    await app.adoptMacrosRecord(k.id);
    assert.deepEqual([k.pending().macros, k.pending().keys, k.pending().blocked], [0, 0, null]);
    assert.deepEqual(k.keys().draft.base, { [F9]: run(0) });
  });

  test(`${kind}: a profile writes keys while a deletion waits: the macro stays`, async () => {
    const k = await start(kind, { macros: [macro(4), macro(5)], base: { [F9]: run(0) } });
    k.free(F9);
    k.macros().remove(0);
    k.on.keys.base = { [F11]: run(0) };
    k.on.keysRev += 1;
    await app.adoptKeymapRecord(k.id);
    assert.deepEqual([k.pending().macros, k.pending().keys], [0, 0]);
    assert.deepEqual(k.macros().draft, [macro(4), macro(5)]);
    sound(k);
  });

  test(`${kind}: another keyboard is connected between the two writes`, async () => {
    const k = await start(kind);
    k.give(F9, k.record(11));
    let other;
    backend.ends = async () => {
      if (!other) other = await connect(kind, { base: { [F10]: A } });
    };
    await assert.rejects(k.save(), /another keyboard was connected/);
    assert.deepEqual(backend.log, ["macros"], "nothing goes to the other one");
    assert.deepEqual([other.on.keys.base, other.on.macros], [{ [F10]: A }, []]);
    assert.deepEqual([k.keys().recordId, k.keys().draft.base, k.macros().saved], [other.id, { [F10]: A }, []], "nor does its page get the first one's");
    assert.equal(useBeforeSave.getState().before, null, "and no step back to the first one's");
  });

  test(`${kind}: two saves at once write once`, async () => {
    const k = await start(kind);
    k.give(F9, k.record(11));
    const both = [k.save(), k.save()];
    assert.ok(useSaving.getState().running, "the other bar sees it");
    await Promise.all(both);
    assert.deepEqual(backend.log, ["macros", "keys"]);
    assert.equal(useSaving.getState().running, null);
  });

  test(`${kind}: what is edited during a save waits for the next one`, async () => {
    const k = await start(kind, { macros: [macro(4)], base: { [F9]: run(0) } });
    k.give(F10, k.record(7));
    let edited = false;
    backend.begins = async () => {
      if (edited) return;
      edited = true;
      // Another new macro on a key, the first one renamed, a plain key.
      k.give(F11, k.record(8));
      k.macros().rename(0, "later");
      k.keys().assign(20, A, "base");
    };
    await k.save();
    assert.deepEqual(k.on.keys.base, { [F9]: run(0), [F10]: run(1) }, "only what was there as it began");
    assert.equal(k.on.macros.length, 2);
    sound(k);
    assert.deepEqual([k.pending().macros, k.pending().keys, k.pending().blocked], [2, 2, null]);
    await k.save();
    assert.deepEqual(k.on.keys.base, { [F9]: run(0), [F10]: run(1), [F11]: run(2), 20: A });
    assert.deepEqual(k.on.macros.map((m) => m.name), ["later", "Macro 2", "Macro 3"]);
    sound(k);
  });
}

test("the second save, asked for meanwhile, writes what is left", async () => {
  const k = await start("aa");
  k.give(F9, k.record(11));
  let again;
  backend.ends = async () => {
    if (again) return;
    k.keys().assign(20, A, "base");
    again = k.save();
  };
  await k.save();
  await again;
  assert.deepEqual(backend.log, ["macros", "keys", "keys"]);
  assert.deepEqual(k.on.keys.base, { [F9]: run(0), 20: A });
});

test("a save that fails says why to the bar of the other page too, and can be done again", async () => {
  const k = await start("sparklink");
  k.give(F9, k.record(11));
  backend.begins = async (part) => {
    if (part === "keys") throw new Error("device disconnected");
  };
  await assert.rejects(k.save(), (e) => e instanceof app.PartlySaved && e.done === "macros");
  const { running, failed } = useSaving.getState();
  assert.ok(running === null && failed instanceof app.PartlySaved);
  backend.begins = async () => {};
  await k.save();
  assert.deepEqual([useSaving.getState().failed, backend.log], [null, ["macros", "keys", "keys"]]);
  sound(k);
});

test("a quick action changed during the save isn't lost either", async () => {
  const open = (name) => ({ name, job: { kind: "web", url: name } });
  const names = () => backend.actions.filter(Boolean).map((a) => a.name);
  // While it is kept on this computer, and while its key is written.
  for (const when of ["action", "keys"]) {
    const k = await start("04 xx");
    k.keys().assignAction(F9, open("first"), "base");
    backend.begins = async (part) => {
      if (part !== when) return;
      backend.begins = async () => {};
      k.keys().assignAction(F9, open("second"), "base");
    };
    await k.save();
    assert.deepEqual([names(), k.pending().keys], [["first"], 1], when);
    await k.save();
    assert.deepEqual([names(), k.pending().keys], [["second"], 0], when);
    const key = k.on.keys.base[F9];
    assert.ok(backend.actions.some((a) => a && a.key.usage === key.usage), "its key starts it");
  }
});

test("the places end where the keyboard's do", async () => {
  for (const [kind, most] of [["sparklink", 16], ["aa", 99], ["04 xx", 100]]) {
    const over = { device: { macroBytes: 9000 } };
    const k = await start(kind, { macros: Array.from({ length: most }, (_, i) => macro(4, `m${i}`)), over });
    const room = () => app.roomForOne(k.macros(), RULE[kind], 1e6);
    assert.equal(room(), false, `${kind}: full`);
    assert.equal(k.record(5), null);
    k.macros().remove(3);
    assert.equal(room(), false, "the deleted one is still in its place");
    assert.equal(k.record(5), null);
    await k.save();
    assert.equal(room(), true);
    assert.equal(k.record(5), 3);
  }
});

test("where a macro runs one way, a further key takes it and nothing else changes", async () => {
  const k = await start("sparklink", { macros: [macro(4)], base: { [F9]: run(0, "hold") } });
  k.give(F10, 0, "once");
  assert.deepEqual(k.keys().draft.base, { [F9]: run(0, "hold"), [F10]: run(0, "hold") });
  assert.equal(k.pending().keys, 1);
  // Changed on one of them, it is changed on all: that is asked for.
  app.playOn({ layer: "base", led: F10 }, run(0, "once"), k.kb);
  assert.deepEqual(k.keys().draft.base, { [F9]: run(0), [F10]: run(0) });
  const other = await start("aa", { macros: [macro(4)], base: { [F9]: run(0, "toggle") } });
  other.give(F10, 0, "once");
  assert.deepEqual(other.keys().draft.base, { [F9]: run(0, "toggle"), [F10]: run(0) });
});

test("edits kept from before that no longer fit one record go together", async () => {
  const k = await start("aa", { macros: [macro(4)], base: { [F9]: run(0) } });
  k.give(F10, k.record(7));
  // The app is closed; the macros are changed in another program.
  useKeymap.setState({ recordId: null, saved: null, draft: { base: {}, fn: {} } });
  useMacros.setState({ recordId: null, saved: null, draft: [] });
  k.on.macros = [macro(9)];
  k.on.macrosRev += 1;
  await app.loadKeysAndMacros(k.id);
  assert.deepEqual([k.pending().macros, k.pending().keys], [0, 0]);
  assert.deepEqual(k.keys().draft.base, { [F9]: run(0) });
});

test("macros need the cable on every keyboard, quick actions don't", async () => {
  for (const kind of KINDS) {
    const k = await start(kind);
    k.record(11);
    assert.deepEqual([k.pending().cable, k.pending().local], [true, kind === "shinetek"], kind);
  }
  const k = await start("04 xx", { base: { [F9]: { kind: "media", usage: 0x1d0 } } });
  await backend.saveAction(null, "one", { kind: "focus" });
  app.useActions.getState().set(await backend.getActions());
  useKeymap.setState({ chosen: { 0: { name: "two", job: { kind: "focus" } } } });
  assert.deepEqual([k.pending().keys, k.pending().cable, k.pending().local], [1, false, true]);
});

test("no step back once another keyboard is there", async () => {
  const k = await start("aa");
  k.give(F9, k.record(11));
  await k.save();
  assert.ok(useBeforeSave.getState().before);
  await connect("aa");
  assert.equal(useBeforeSave.getState().before, null);
});

/** A, typed slowly: as the recorder hears it, and as it is fast. */
const SLOW = [
  { kind: "key-down", code: 4, delayMs: 300 },
  { kind: "key-up", code: 4, delayMs: 1200 },
  { kind: "key-down", code: 5, delayMs: 250 },
  { kind: "key-up", code: 5, delayMs: 30 },
];
const waits = (m) => m.steps.map((s) => s.delayMs);
const { useRecorder } = app;
const recordedAs = (what, heard = SLOW) => {
  useRecorder.getState().open(what);
  useRecorder.getState().start();
  useRecorder.getState().end(copy(heard));
  return useRecorder.getState().take.steps;
};

for (const kind of KINDS) {
  test(`${kind}: a recording is fast by itself, and its own speed outlives the save and a restart`, async () => {
    const k = await start(kind);
    assert.deepEqual(recordedAs({ kind: "new" }).map((s) => s.delayMs), [30, 20, 30, 30]);
    k.give(F9, useRecorder.getState().use("", "Macro"));
    await k.save();
    // The keyboard gets the steps and nothing else.
    assert.deepEqual(k.on.macros[0].steps, [30, 20, 30, 30].map((delayMs, i) => ({ ...SLOW[i], delayMs })));
    assert.deepEqual([k.pending().macros, k.pending().keys], [0, 0]);

    // The app starts again, and reads the keyboard.
    useMacros.setState({ recordId: null, saved: null, draft: [] });
    await app.loadKeysAndMacros(k.id);
    const macro = k.macros().draft[0];
    assert.equal(app.speedOf(macro.steps), "fast");
    k.macros().setSteps(0, app.atSpeed(macro.steps, "recorded"));
    assert.deepEqual(waits(k.macros().draft[0]), [300, 1200, 250, 30]);
    assert.equal(k.pending().macros, 1);
    // Taken back, or there and back: nothing is left to save.
    k.macros().setSteps(0, app.atSpeed(k.macros().draft[0].steps, "fast"));
    assert.equal(k.pending().macros, 0);
    k.macros().setSteps(0, app.atSpeed(k.macros().draft[0].steps, "recorded"));
    k.macros().discard();
    assert.equal(app.choicesOf(k.macros().draft[0].steps, null, 10).length, 2, "the recorded one can still be chosen");
  });

  test(`${kind}: a macro from before is as it was, whatever is done with the others`, async () => {
    const old = { name: "old", steps: copy(SLOW) };
    const k = await start(kind, { macros: [old], base: { [F9]: run(0) } });
    assert.deepEqual([k.pending().macros, waits(k.macros().draft[0])], [0, [300, 1200, 250, 30]]);
    recordedAs({ kind: "new" });
    k.give(F10, useRecorder.getState().use("", "Macro"));
    await k.save();
    assert.deepEqual(k.on.macros[0], old);
    // More keys for it run at its speed; recorded again, it is fast.
    recordedAs({ kind: "more", slot: 0 });
    useRecorder.getState().use("", "Macro");
    assert.deepEqual(waits(k.macros().draft[0]), [300, 1200, 250, 30, 300, 1200, 250, 30]);
    recordedAs({ kind: "again", slot: 0 });
    useRecorder.getState().use("", "Macro");
    assert.deepEqual(waits(k.macros().draft[0]), [30, 20, 30, 30]);
    // And more keys for a fast one are fast.
    recordedAs({ kind: "more", slot: 0 });
    useRecorder.getState().use("", "Macro");
    assert.equal(app.speedOf(k.macros().draft[0].steps), "fast");
    assert.equal(k.macros().draft[0].steps.length, 8);
  });
}

// ------------------------------------------- what an AI agent proposes

const { useProposals } = app;
app.startProposals();
const [KEY_A, ENTER, FN, PLUS] = [20, 21, 22, 23];
const SUPPORT = { disabled: true, highFKeys: true, media: null, shortcuts: true, mouse: true, doubleClick: true, fnLayer: true, missingKeys: [] };
/** A keyboard with more keys than F9 to F11, and the actions it takes. */
const board = (kind, support = {}, limits = {}) => ({
  modelName: "Board",
  limits: { macroBudget: RULE[kind], keyActions: { ...SUPPORT, ...support }, ...limits },
  geometry: {
    keys: [
      ...[F9, F10, F11].map((led) => ({ led, id: `f${led}`, hid: 0x39 + led, label: `F${led}` })),
      { led: KEY_A, id: "a", hid: 0x04, label: "A" },
      { led: ENTER, id: "enter", hid: 0x28, label: "Enter" },
      { led: FN, id: "fn", hid: 0xaf, label: "Fn" },
      { led: PLUS, id: "kp-plus", hid: 0x57, label: "+" },
    ],
  },
});
const MUTE = { kind: "media", usage: 0xe2 };
const does = (key, action, layer = "base") => ({ key, layer, job: { kind: "action", action } });
const plays = (key, presses, name = "Yorum", layer = "base") => ({ key, layer, job: { kind: "macro", name, presses } });
const COMMENT = [{ modifiers: 1, code: 0x0e }, { modifiers: 1, code: 0x06 }];
let proposals = 0;
/** An agent proposes `changes`: the page is asked, and then shows them. */
async function proposed(k, changes) {
  const answer = await backend.ask(changes);
  assert.deepEqual([answer.problem, answer.refused, answer.recordId], [null, [], k.id]);
  const p = { id: `k${++proposals}`, agent: "codex", atMs: 1, recordId: k.id, model: "Board", changes };
  backend.told = [];
  backend.propose({ waiting: p, ended: null });
  return p;
}

for (const kind of KINDS) {
  test(`${kind}: a proposal changes nothing until it is opened, and is then saved like any change`, async () => {
    const k = await start(kind, { macros: [macro(4)], base: { [F9]: run(0) }, over: board(kind) });
    const p = await proposed(k, [does("kp-plus", MUTE), plays("f10", COMMENT), does("f9", { kind: "default" })]);
    assert.deepEqual([k.pending().keys, k.pending().macros, app.hindranceOf(k.kb, p)], [0, 0, null]);

    // Their own changes come first: saving them saves nothing of an agent's.
    k.keys().assign(F11, A, "base");
    assert.equal(app.hindranceOf(k.kb, p), "edits");
    assert.equal(app.openProposal(k.kb, p), false);
    await k.save();
    assert.deepEqual(k.on.keys.base, { [F9]: run(0), [F11]: A });

    assert.equal(app.openProposal(k.kb, p), true);
    assert.deepEqual([k.pending().keys, k.pending().macros, k.pending().blocked], [3, 1, null]);
    assert.deepEqual(k.on.keys.base, { [F9]: run(0), [F11]: A }, "opened is not written");
    assert.equal(JSON.parse(localStorage.getItem("ks.proposal.v1")).agent, "codex", "whose they are outlives a restart");
    await k.save();
    assert.deepEqual(k.on.keys.base, { [F10]: run(1), [F11]: A, [PLUS]: MUTE });
    assert.deepEqual(k.on.macros[1].steps.map((s) => [s.kind, s.code, s.delayMs]), [
      ["key-down", 0xe0, 30], ["key-down", 0x0e, 30], ["key-up", 0x0e, 20], ["key-up", 0xe0, 50],
      ["key-down", 0xe0, 30], ["key-down", 0x06, 30], ["key-up", 0x06, 20], ["key-up", 0xe0, 30],
    ]);
    assert.equal(app.speedOf(k.macros().draft[1].steps), "fast");
    assert.deepEqual(backend.told, [`${p.id} opened`, `${p.id} saved`]);
    assert.deepEqual([useProposals.getState().opened, localStorage.getItem("ks.proposal.v1")], [null, null]);
    sound(k);

    // The same once more: there is nothing to change, and no second macro.
    assert.deepEqual((await backend.ask(p.changes)).same, [0, 1, 2]);
  });

  test(`${kind}: a proposal taken back, or not wanted, leaves everything as it was`, async () => {
    const k = await start(kind, { macros: [macro(4)], base: { [F9]: run(0) }, over: board(kind) });
    const changes = [plays("f9", COMMENT), does("kp-plus", MUTE, "fn")];
    let p = await proposed(k, changes);
    app.openProposal(k.kb, p);
    app.dropPending();
    assert.deepEqual(backend.told, [`${p.id} opened`, `${p.id} declined`]);
    assert.deepEqual([k.pending().keys, k.pending().macros, useProposals.getState().gone], [0, 0, "declined"]);

    p = await proposed(k, changes);
    app.declineProposal(p);
    assert.deepEqual([backend.told, useProposals.getState().waiting], [[`${p.id} declined`], null]);
    assert.deepEqual([backend.log, k.pending().keys], [[], 0]);

    // A backup opened over it: what waits then is no agent's any more.
    p = await proposed(k, changes);
    app.openProposal(k.kb, p);
    app.stageKeymapImport(k.id, { base: { assignments: [{ led: F11, action: A }] }, fn: { assignments: [] } });
    app.stageMacrosImport(k.id, [macro(4)]);
    assert.deepEqual([backend.told.at(-1), useProposals.getState().opened, k.pending().keys > 0], [`${p.id} declined`, null, true]);
    app.dropPending();

    // One key of two kept: the agent hears that it was not all.
    p = await proposed(k, changes);
    app.openProposal(k.kb, p);
    k.keys().revertKey(PLUS, "fn");
    await k.save();
    assert.deepEqual(backend.told, [`${p.id} opened`, `${p.id} partly-saved`]);
  });
}

test("the page's own rules say which keys a proposal can't have", async () => {
  const whys = async (k, changes) => {
    const a = await backend.ask(changes);
    return changes.map((_, i) => a.refused.find((r) => r.index === i)?.why ?? (a.same.includes(i) ? "same" : null));
  };
  const key = (modifiers, code) => ({ kind: "key", modifiers, code });
  let k = await start("04 xx", { base: { [F9]: MUTE }, over: board("04 xx") });
  useKeymap.setState({ fixed: { base: [F10], fn: [] }, pinned: { base: [F9], fn: [] } });
  assert.deepEqual(
    await whys(k, [does("f99", MUTE), does("fn", MUTE), does("f10", MUTE), does("f9", { kind: "default" }), does("a", key(0, 4)), does("a", key(0, 4), "fn"), does("f11", key(3, 0x10))]),
    ["no-key", "fn-key", "fixed", "no-default", "same", null, null],
  );
  k = await start("sparklink", { over: board("sparklink", { shortcuts: false, highFKeys: false, media: [0xe9], mouse: false, disabled: false, fnLayer: false, missingKeys: [0xe7] }) });
  assert.deepEqual(
    await whys(k, [
      does("f9", key(1, 6)), does("f9", key(0, 0x68)), does("f9", MUTE), does("f9", { kind: "wheel", up: true }), does("f9", { kind: "disabled" }),
      does("f9", key(0x80, 0)), does("f9", key(3, 0)), does("f9", key(1, 0)), does("f9", { kind: "media", usage: 0xe9 }), does("f9", key(0, 6), "fn"),
    ]),
    ["kind", "kind", "kind", "kind", "kind", "kind", "kind", null, null, "no-fn-layer"],
  );
  // Twelve keys at most, on a real one; a key that goes back makes room,
  // wherever it is in the list.
  k = await start("04 xx", { base: { [F9]: MUTE }, over: board("04 xx", {}, { changedKeys: 2 }) });
  assert.deepEqual(await whys(k, [does("f10", MUTE), does("f11", MUTE)]), [null, "full"]);
  assert.deepEqual(await whys(k, [does("f10", MUTE), does("f11", MUTE), does("f9", { kind: "default" })]), [null, null, null]);
  // No macros there, or no room for so long a one.
  k = await start("04 xx", { over: { ...board("04 xx"), features: ["keymap"], modes: [{ connection: "usb", features: ["keymap"] }] } });
  assert.deepEqual(await whys(k, [plays("f9", COMMENT), does("f9", MUTE)]), ["no-macros", null]);
  k = await start("shinetek", { over: board("shinetek") });
  const long = Array.from({ length: 11 }, () => ({ modifiers: 3, code: 4 }));
  assert.deepEqual(await whys(k, [plays("f9", long.slice(1)), plays("f10", long)]), [null, "macro-room"]);
  // Changed since the agent asked: it can't be opened any more.
  const p = await proposed(k, [does("f9", MUTE)]);
  useKeymap.setState({ fixed: { base: [F9], fn: [] } });
  assert.deepEqual([app.hindranceOf(k.kb, p), app.openProposal(k.kb, p)], ["changed", false]);
});

test("one that goes by itself says why, until the page was left", async () => {
  const k = await start("04 xx", { over: board("04 xx") });
  for (const ended of ["expired", "withdrawn", "off"]) {
    await proposed(k, [does("f9", MUTE)]);
    backend.propose({ waiting: null, ended });
    assert.deepEqual([useProposals.getState().waiting, useProposals.getState().gone], [null, ended]);
  }
  // Somebody who was on another page then finds it on this one, once.
  useApp.setState({ page: "keymap" });
  assert.equal(useProposals.getState().gone, "off");
  useApp.setState({ page: "overview" });
  assert.equal(useProposals.getState().gone, null);
  backend.propose({ waiting: null, ended: "expired" });
  await proposed(k, [does("f9", MUTE)]);
  assert.equal(useProposals.getState().gone, null, "and not beside another one");
});

test("a proposal is for the keyboard it was made for", async () => {
  const first = await start("04 xx", { over: board("04 xx") });
  const p = await proposed(first, [does("f9", MUTE)]);
  const other = await start("aa", { over: board("aa") });
  assert.deepEqual([app.hindranceOf(other.kb, p), app.openProposal(other.kb, p)], ["keyboard", false]);
  useApp.setState({ keyboards: [] });
  assert.equal((await backend.ask(null)).problem, "no-keyboard");
});

test("keys somebody needs to get into Windows are named, and a macro that enters something", async () => {
  const k = await start("04 xx", { base: { [ENTER]: MUTE }, over: board("04 xx") });
  const key = { kind: "key", modifiers: 0, code: 0x39 };
  assert.deepEqual(app.keysLost(k.kb, [does("a", key), does("f9", key), does("kp-plus", key)]), [KEY_A]);
  assert.deepEqual(app.keysLost(k.kb, [plays("a", COMMENT)]), [KEY_A]);
  // Not with Fn, not when it gets its own job, nor when it had lost it before.
  assert.deepEqual(app.keysLost(k.kb, [does("a", key, "fn"), does("a", { kind: "default" }), does("a", A), does("enter", key)]), []);
  const press = (code) => ({ modifiers: 0, code });
  assert.deepEqual([[press(4), press(0x28)], [{ modifiers: 8, code: 0x15 }, press(6), press(0x58)], COMMENT, [press(0x28)]].map(app.pressesEnter), [true, true, false, false]);
});

test("an agent sees what keys do by name, never what is in a macro, a path or a text", async () => {
  const k = await start("04 xx", { macros: [{ name: "Giriş", steps: [...steps(4), ...steps(5)] }], base: { [F9]: run(0), [F10]: { kind: "media", usage: 0x1d0 } }, fn: { [PLUS]: MUTE }, over: board("04 xx") });
  app.useActions.setState({ state: { listening: "on", actions: [{ slot: 0, name: "Rapor", job: { kind: "path", path: "C:\\Gizli\\rapor.docx", folder: false }, keys: [{ keyboard: k.id, fnLayer: false, led: F10 }], on: true, tried: true, shortcut: null }] } });
  const { keys } = await backend.ask(null);
  assert.deepEqual(keys.map((x) => [x.key, x.layer, x.name, x.presses]), [["f9", "base", "Giriş", 2], ["f10", "base", "Rapor", null], ["kp-plus", "fn", null, null]]);
  assert.doesNotMatch(JSON.stringify(keys), /Gizli|key-down|docx/);
  app.useActions.setState({ state: null });
  assert.equal(k.pending().keys, 0);
});
