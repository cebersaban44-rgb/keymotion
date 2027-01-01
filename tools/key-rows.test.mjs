// node --test tools/key-rows.test.mjs
// Which keys the bars and lone lights take (app/src/lib/keyRows.ts), as the
// device part does (src-tauri/src/rows.rs), on every keyboard on the list.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { besideNumbers, F_ROW, hasFRow, NUMBERS, Q_TO_P, rowsHere, singleKey, topRow } from "../app/src/lib/keyRows.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const list = JSON.parse(read("crates/kb-devices/boards.json"));
const idOf = new Map(list.keys.map(([hid, , , id]) => [hid, id]));
const listed = list.boards.map((b) => ({ id: b.id, keys: list.layouts[b.layout].map(([hid]) => ({ id: idOf.get(hid) })) }));
// Keyboards to type on; the smaller ones have only some of the rows' keys.
const boards = listed.filter((b) => b.keys.length >= 58);
const small = listed.filter((b) => b.keys.length < 58);

test("the same rows as the device part", () => {
  const rust = read("app/src-tauri/src/rows.rs");
  const row = (name) => [...rust.match(new RegExp(`pub const ${name}: [^=]+= \\[([^\\]]+)\\]`))[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(row("NUMBERS"), NUMBERS);
  assert.deepEqual(row("Q_TO_P"), Q_TO_P);
  assert.deepEqual(row("F_ROW"), F_ROW);
  assert.ok(rust.includes('if chosen == "esc" { ["grave", "tab"] } else { ["backspace", "caps"] }'));
});

test("every listed keyboard has the rows it is given", () => {
  let without = 0;
  for (const b of boards) {
    const ids = new Set(b.keys.map((k) => k.id));
    for (const row of [topRow(b), besideNumbers(b), NUMBERS]) assert.ok(row.every((id) => ids.has(id)), b.id);
    assert.notDeepEqual(besideNumbers(b), NUMBERS, "health and mana never share a row");
    const f = hasFRow(b);
    if (!f) without += 1;
    assert.deepEqual([topRow(b), besideNumbers(b)], f ? [F_ROW, F_ROW] : [NUMBERS, Q_TO_P], b.id);
    // The keyboard's own key where it has one, F row or not.
    assert.equal(singleKey(b, "delete").id, ids.has("delete") ? "delete" : "backspace", b.id);
    assert.equal(singleKey(b, "esc").id, ids.has("esc") ? "esc" : "grave", b.id);
    assert.equal(rowsHere(b), "all", b.id);
  }
  assert.ok(without > 200, `${without}`);
});

test("a small keyboard is said to have only some of the rows, or none", () => {
  const said = Object.groupBy(small, rowsHere);
  assert.equal(said.all, undefined);
  assert.ok(said.some.length >= 7 && said.none.length >= 2);
  for (const b of small) {
    const ids = b.keys.map((k) => k.id);
    // The lone lights have a key on all of them, outside the rows.
    for (const chosen of ["delete", "esc"]) assert.ok(![...NUMBERS, ...Q_TO_P, ...F_ROW].includes(singleKey(b, chosen).id), b.id);
    if (rowsHere(b) === "some" && !hasFRow(b)) assert.deepEqual(besideNumbers(b), Q_TO_P.filter((id) => ids.includes(id)), b.id);
  }
  assert.equal(rowsHere(null), "all", "nothing is said of keys nobody knows");
});

test("the rows are drawn left to right", () => {
  // The makers' own web drivers put the 4 of two keyboards after the 6.
  for (const b of list.boards) {
    const x = new Map(list.layouts[b.layout].map(([hid, left]) => [idOf.get(hid), left]));
    for (const row of [NUMBERS, Q_TO_P, F_ROW]) {
      const drawn = row.filter((id) => x.has(id));
      assert.deepEqual(drawn.toSorted((m, n) => x.get(m) - x.get(n)), drawn, b.id);
    }
  }
});

test("a bar on the letters leaves out the keys the user gave a colour", () => {
  const noF = { keys: [...NUMBERS, ...Q_TO_P].map((id) => ({ id })) };
  assert.deepEqual(besideNumbers(noF, ["q", "w", "e", "r", "d", "f", "b"]), ["t", "y", "u", "i", "o", "p"]);
  assert.deepEqual(besideNumbers(noF, Q_TO_P), Q_TO_P, "the whole row when none is left");
  const full = { keys: [...F_ROW, ...NUMBERS, ...Q_TO_P].map((id) => ({ id })) };
  assert.deepEqual(besideNumbers(full, ["f1", "q"]), F_ROW, "with an F row nothing changes");
});

test("a keyboard whose keys aren't known", () => {
  assert.equal(topRow(null), F_ROW);
  assert.equal(singleKey(null, "esc"), undefined);
});
