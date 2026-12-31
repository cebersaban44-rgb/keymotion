// tools/board-lock.mjs: what it lets into the lock file, and what it never
// changes without being told. That the app agrees with the file is
// crates/kb-core/tests/listed_keyboards.rs.
//
//   node --test tools/board-lock.test.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { compare, linesOf, parse } from "./board-lock.mjs";

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

const LIST = {
  keys: [
    [41, 1, 0, "esc", "Esc"],
    [4, 56, 49, "a", "A"],
  ],
  layouts: [[[41, 0, 0, 20, 20]], [[41, 0, 0, 20, 20], [4, 20, 0, 20, 20]]],
  boards: [
    { id: "board-one", name: "One", family: "ff13", ids: [[0x0c45, 0x8006]], layout: 0 },
    { id: "board-two-aa", name: "Two", family: "aa", ids: [[0x0c45, 0x8006], [0x05ac, 0x24f]], layout: 1, unlit: [[0x05ac, 0x24f]] },
    { id: "choice-a", name: "USB", family: "ff13", ids: [[0x0c45, 0x8009]], layout: 0, choice: true, title: "A" },
    { id: "choice-b", name: "USB", family: "ff13", ids: [[0x0c45, 0x8009]], layout: 1, choice: true, title: "B" },
  ],
};
const locked = linesOf(LIST);
const change = (f) => {
  const list = structuredClone(LIST);
  f(list.boards, list);
  return compare(locked, linesOf(list));
};
const ids = (r) => r.changed.map(({ from, to }) => [from.split("\t")[0], to && to.split("\t")[0]]);

test("the file is what the list says", () => {
  const { added, changed } = compare(parse(read("crates/kb-devices/boards.lock")), linesOf(JSON.parse(read("crates/kb-devices/boards.json"))));
  assert.deepEqual({ added, changed }, { added: [], changed: [] }, "node tools/board-lock.mjs");
});

test("a line for each USB id, with what that one has", () => {
  assert.equal(locked.length, 5);
  assert.match(locked[1], /^board-two-aa\.aa\taa\t0C45:8006\t2\/[0-9a-f]{8}\tlighting per-key-rgb keymap macros\t"Two"$/);
  assert.match(locked[2], /\t05AC:024F\t2\/[0-9a-f]{8}\tkeymap macros\t/, "sold without lights");
  const plain = structuredClone(LIST);
  Object.assign(plain.boards[0], { one_color: [[0x0c45, 0x8006]], level_max: [[0x0c45, 0x8006, 4]] });
  assert.match(linesOf(plain)[0], /\tlighting keymap macros one-color level-max-4\t/);
});

test("a new keyboard is added, and nothing else moves", () => {
  const { added, changed } = change((b) => b.push({ id: "board-new", name: "New", family: "aa", ids: [[1, 2]], layout: 0 }));
  assert.deepEqual([added.length, changed.length], [1, 0]);
  // Another keyboard its owner can tell from the two that say the same.
  assert.equal(change((b) => b.push({ ...b[2], id: "choice-c" })).changed.length, 0);
});

test("an id that changes, moves or goes is refused", () => {
  assert.deepEqual(ids(change((b) => (b[0].id = "board-uno"))), [["board-one", "board-uno"]]);
  // What making the whole list again did with small keyboards let in: the
  // id of one goes to another.
  const moved = change((b) => {
    b[0].id = "board-one-8006";
    b.push({ id: "board-one", name: "One", family: "ff13", ids: [[0x0c45, 0x2729]], layout: 1 });
  });
  assert.deepEqual(ids(moved), [["board-one", "board-one-8006"]]);
  assert.equal(moved.added.length, 1);
  assert.deepEqual(ids(change((b) => b.splice(0, 1))), [["board-one", null]]);
  assert.deepEqual(ids(change((b) => (b[3].id = "choice-z"))), [["choice-b", null]]);
});

test("keys, places and features change only when they are accepted", () => {
  assert.deepEqual(ids(change((_, l) => (l.layouts[0][0][1] = 5))), [["board-one", "board-one"], ["choice-a", "choice-a"]]);
  assert.deepEqual(ids(change((b) => (b[1].no_macros = true))).length, 2);
  const list = structuredClone(LIST);
  list.boards[0].magnetic = true;
  list.boards[1].no_macros = true;
  assert.deepEqual(ids(compare(locked, linesOf(list), ["board-two-aa"])), [["board-one", "board-one"]]);
});
