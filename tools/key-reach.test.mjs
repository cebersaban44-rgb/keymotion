// node --test tools/key-reach.test.mjs
// What Key mapping says about F13–F24, by how far the key codes of the
// keyboard's own report go (app/src/lib/keyReach.ts; the backend reads it
// from the report descriptor: kb_core `DetectedKeyboard::reach`).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { F13, F24, farKey, reachNote } from "../app/src/lib/keyReach.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** Keyboards as the backend describes them; the limits are the ones in
 *  their owners' reports. */
const kb = (modelId, protocol, topKey, connection = "usb") => ({ modelId, protocol, connection, topKey });
const AK980 = kb("ajazz-ak980-pro", "sonix-ff13", 0x65);
const AK820_PRO = kb("ajazz-ak820-pro", "sonix-ff13", 0x65);
const F75_MAX = kb("aula-f75-max", "sonix-ff13", 0xff);
const AK980_301 = kb("ajazz-ak980-pro", "ajazz-aa", 0x65);
const MK87 = kb("board-ajazz-mk87-aa", "ajazz-aa", 0x65);
const HE80 = kb("board-epomaker-he80-aa", "ajazz-aa", 0xff);

test("a keyboard whose report ends before F13 says so, in either family", () => {
  for (const k of [AK820_PRO, AK980_301, MK87]) assert.equal(reachNote(k, F13), "not-wired", k.modelId);
});

test("one whose report goes further says nothing", () => {
  for (const k of [F75_MAX, HE80]) {
    assert.equal(reachNote(k, F13), null, k.modelId);
    assert.equal(reachNote(k, F24), null, k.modelId);
  }
});

test("where Windows doesn't tell, nothing is said", () => {
  for (const k of [AK980, AK820_PRO, F75_MAX, MK87]) assert.equal(reachNote({ ...k, topKey: undefined }, F13), null, k.modelId);
});

test("2.4 GHz and Bluetooth come up on the measured keyboard only", () => {
  assert.equal(reachNote(AK980, F13), "only-wireless");
  // Connected that way, its report carries them; the cable still doesn't.
  assert.equal(reachNote({ ...AK980, connection: "dongle", topKey: 0xff }, F13), "only-wireless");
  assert.equal(reachNote({ ...AK980, connection: "bluetooth", topKey: undefined }, F13), "only-wireless");
  // Another keyboard's wireless report says nothing about its cable.
  assert.equal(reachNote({ ...AK820_PRO, connection: "dongle" }, F13), null);
  assert.equal(reachNote({ ...AK820_PRO, connection: "bluetooth" }, F13), null);
  // A firmware of the AK980 PRO whose cable carries them.
  assert.equal(reachNote({ ...AK980, topKey: 0xff }, F13), null);
});

test("a key past the end is told apart from one before it", () => {
  const k = { ...MK87, topKey: 0x6f };
  assert.equal(reachNote(k, 0x6f), null);
  assert.equal(reachNote(k, 0x70), "not-wired");
});

test("only F13–F24 are asked about", () => {
  const key = (code, modifiers = 0) => ({ kind: "key", modifiers, code });
  assert.equal(farKey(key(F13)), F13);
  assert.equal(farKey(key(F24, 1)), F24, "held with Ctrl too");
  for (const a of [undefined, key(0x45), key(0x67), key(0x74), key(0, 1), { kind: "media", usage: F13 }, { kind: "disabled" }]) {
    assert.equal(farKey(a), null, JSON.stringify(a));
  }
  // The same F13 and F24 as in the list to pick from.
  const keys = JSON.parse(read("app/src/bindings/keymap-catalog.json")).keys;
  assert.deepEqual([F13, F24].map((c) => keys.find((k) => k.code === c).label), ["F13", "F24"]);
});

test("the model that was measured is the shipped one", () => {
  assert.match(read("crates/kb-devices/models/ajazz-ak980-pro.toml"), /^id = "ajazz-ak980-pro"$/m);
});

test("every language says it, and names 2.4 GHz only in the measured texts", () => {
  for (const lang of ["en", "tr", "ru", "zh-CN"]) {
    const dict = read(`app/src/lib/i18n/${lang}.ts`);
    const text = (key) => dict.match(new RegExp(`"${key.replaceAll(".", "\\.")}": "([^"]+)"`))?.[1] ?? "";
    for (const key of ["km.f13Wired", "km.f13Key.wireless"]) assert.match(text(key), /Bluetooth|蓝牙/, `${lang} ${key}`);
    for (const key of ["km.f13NotWired", "km.f13Key"]) {
      assert.ok(text(key), `${lang} ${key}`);
      assert.doesNotMatch(text(key), /GHz|ГГц|Bluetooth|蓝牙/, `${lang} ${key}`);
    }
  }
});
