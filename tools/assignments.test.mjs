// "Your assignments" on the Key mapping page (app/src/lib/assignments.ts):
// which keys it lists, and what sort of thing each does.
import assert from "node:assert/strict";
import test from "node:test";
import { assignmentsOf, kindOfAssignment } from "../app/src/lib/assignments.ts";

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const none = { base: [], fn: [] };
const A = { kind: "key", modifiers: 0, code: 4 };
const MUTE = { kind: "media", usage: 0xe2 };

test("both layers in the order of the keys, and a key at its default is not there", () => {
  const layers = { base: { 7: A, 3: MUTE }, fn: { 3: A } };
  const rows = assignmentsOf([3, 5, 7], { draft: layers, saved: layers, fixed: none, pinned: none }, same);
  assert.deepEqual(rows.map((r) => `${r.layer}:${r.led}`), ["base:3", "base:7", "fn:3"]);
  assert.ok(rows.every((r) => !r.gone && !r.unsaved));
});

test("one taken off stays, with what it did, until it is saved", () => {
  const saved = { base: { 7: A }, fn: {} };
  const [row] = assignmentsOf([7], { draft: { base: {}, fn: {} }, saved, fixed: none, pinned: none }, same);
  assert.deepEqual(row, { layer: "base", led: 7, action: A, gone: true, unsaved: true });
  assert.deepEqual(assignmentsOf([7], { draft: { base: {}, fn: {} }, saved: { base: {}, fn: {} }, fixed: none, pinned: none }, same), []);
});

test("a new one is not saved yet, and neither is one that does something else now", () => {
  const draft = { base: { 1: A, 2: MUTE, 3: A }, fn: {} };
  const rows = assignmentsOf([1, 2, 3], { draft, saved: { base: { 2: A, 3: A }, fn: {} }, fixed: none, pinned: none }, same);
  assert.deepEqual(rows.map((r) => r.unsaved), [true, true, false]);
});

test("no key that can't be given back its default", () => {
  const layers = { base: { 1: A, 2: A }, fn: { 1: A } };
  const rows = assignmentsOf([1, 2], { draft: layers, saved: layers, fixed: { base: [1], fn: [] }, pinned: { base: [], fn: [1] } }, same);
  assert.deepEqual(rows.map((r) => `${r.layer}:${r.led}`), ["base:2"]);
});

test("a key, a shortcut, and a modifier on its own", () => {
  const key = (modifiers, code) => kindOfAssignment({ kind: "key", modifiers, code }, false);
  assert.equal(key(0, 4), "key");
  assert.equal(key(1, 0), "key", "Ctrl alone");
  assert.equal(key(1, 6), "shortcut");
  assert.equal(key(3, 0), "shortcut", "Ctrl + Shift");
  assert.equal(kindOfAssignment({ kind: "key", modifiers: 7, code: 0x3a }, true), "action");
  assert.equal(kindOfAssignment({ kind: "wheel", up: true }, false), "mouse");
  assert.equal(kindOfAssignment({ kind: "disabled" }, false), "off");
});
