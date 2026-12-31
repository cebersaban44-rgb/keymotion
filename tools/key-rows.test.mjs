// node --test tools/key-rows.test.mjs
// Which keys the bars and lone lights take (app/src/lib/keyRows.ts), as the
// device part does (src-tauri/src/rows.rs), on every keyboard on the list.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { besideNumbers, F_ROW, hasFRow, NUMBERS, Q_TO_P, singleKey, topRow } from "../app/src/lib/keyRows.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const list = JSON.parse(read("crates/kb-devices/boards.json"));
const idOf = new Map(list.keys.map(([hid, , , id]) => [hid, id]));
const boards = list.boards.map((b) => ({ id: b.id, keys: list.layouts[b.layout].map(([hid]) => ({ id: idOf.get(hid) })) }));

test("the same rows as the device part", () => {
  const rust = read("app/src-tauri/src/rows.rs");
  const row = (name) => [...rust.match(new RegExp(`pub const ${name}: [^=]+= \\[([^\\]]+)\\]`))[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(row("NUMBERS"), NUMBERS);
  assert.deepEqual(row("Q_TO_P"), Q_TO_P);
  assert.deepEqual(row("F_ROW"), F_ROW);
  assert.match(rust, /if chosen == "esc" \{ "grave" \} else \{ "backspace" \}/);
});

test("every listed keyboard has the rows it is given", () => {
  let without = 0;
  for (const b of boards) {
    const ids = new Set(b.keys.map((k) => k.id));
    for (const row of [topRow(b), besideNumbers(b), NUMBERS]) assert.ok(row.every((id) => ids.has(id)), b.id);
    assert.notEqual(besideNumbers(b), NUMBERS, "health and mana never share a row");
    if (hasFRow(b)) {
      assert.deepEqual([topRow(b), besideNumbers(b)], [F_ROW, F_ROW], b.id);
      assert.equal(singleKey(b, "delete")?.id, ids.has("delete") ? "delete" : undefined, b.id);
      continue;
    }
    without += 1;
    assert.deepEqual([topRow(b), besideNumbers(b)], [NUMBERS, Q_TO_P], b.id);
    assert.equal(singleKey(b, "delete").id, ids.has("delete") ? "delete" : "backspace", b.id);
    assert.equal(singleKey(b, "esc").id, ids.has("esc") ? "esc" : "grave", b.id);
  }
  assert.ok(without > 200, `${without}`);
});

test("a keyboard whose keys aren't known", () => {
  assert.equal(topRow(null), F_ROW);
  assert.equal(singleKey(null, "esc"), undefined);
});
