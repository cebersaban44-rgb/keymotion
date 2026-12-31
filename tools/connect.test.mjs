// node --test tools/connect.test.mjs
// What the page shows while Keymotion waits for a keyboard's cable
// (app/src/lib/connectRules.ts; Node runs the TypeScript file as it is):
// for whom the steps are, when a keyboard was "found", and the order the
// pictures move in.
import assert from "node:assert/strict";
import { test } from "node:test";
import { arrived, beat, connectView, REST, unknownOnCable } from "../app/src/lib/connectRules.ts";

const device = (id, more = {}) => ({ id, receiver: false, receiverOf: null, ...more });
const RECEIVER = device("05AC:024F:usb", { receiver: true });
const NAMED = device("0C45:FEFC:usb", { receiver: true, receiverOf: "AJAZZ AK820 MAX" });
const BLUETOOTH = device("0C45:FEFE:bluetooth");
const KEYBOARD = device("1A2C:6E81:usb");

test("nothing seen: the steps, for no one in particular", () => {
  assert.deepEqual(connectView([]), { keyboards: [], steps: null, receiverToo: false });
});

test("a receiver on its own: its card, by the keyboard's name when one says it", () => {
  assert.deepEqual(connectView([RECEIVER]), { keyboards: [], steps: { kind: "receiver", device: RECEIVER }, receiverToo: false });
  assert.equal(connectView([RECEIVER, NAMED]).steps.device, NAMED);
});

test("a keyboard over Bluetooth asks for the cable too, before a receiver", () => {
  assert.deepEqual(connectView([RECEIVER, BLUETOOTH]), { keyboards: [], steps: { kind: "bluetooth", device: BLUETOOTH }, receiverToo: true });
  assert.equal(unknownOnCable(BLUETOOTH), false);
});

test("a keyboard on the cable comes first, and the receiver is one line", () => {
  // Windows lists the receiver first (0C45 before 1A2C).
  for (const list of [[NAMED, KEYBOARD], [KEYBOARD, NAMED]]) {
    assert.deepEqual(connectView(list), { keyboards: [KEYBOARD], steps: undefined, receiverToo: true });
  }
  assert.deepEqual(connectView([KEYBOARD, BLUETOOTH]), { keyboards: [KEYBOARD], steps: undefined, receiverToo: false });
  // An AK980 PRO on a new firmware has a card of its own.
  assert.deepEqual(connectView([RECEIVER], true), { keyboards: [], steps: undefined, receiverToo: true });
  assert.deepEqual(connectView([], true), { keyboards: [], steps: undefined, receiverToo: false });
});

test("a keyboard is found when it comes onto the cable while its steps are on screen", () => {
  const usb = { key: "ajazz-ak820-pro:Usb", connection: "usb" };
  const radio = { key: "ajazz-ak980-pro:Dongle", connection: "dongle" };
  assert.equal(arrived([], [usb], true), usb.key);
  assert.equal(arrived([radio], [usb, radio], true), usb.key);
  // Nobody was asked, it is not on the cable, or it was there before.
  assert.equal(arrived([], [usb], false), null);
  assert.equal(arrived([], [radio], true), null);
  assert.equal(arrived([usb], [usb], true), null);
  assert.equal(arrived([usb], [], true), null);
});

test("the pictures: the cable first, then the switch, and at rest both done", () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((n) => beat(n).frame), [0, 1, 2, 2, 2, 0]);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((n) => beat(n).step), [1, 1, 2, 2, 2, 1]);
  assert.deepEqual(beat(REST), { frame: 2, step: null });
  assert.deepEqual(beat(REST + 7), { frame: 2, step: null });
  // Nothing jumps when they come to rest.
  assert.equal(beat(REST - 1).frame, beat(REST).frame);
});
