// node --test tools/key-drawing.test.mjs
// The keyboard drawing (app/src/components/KeyboardView.tsx): its caps and
// legends stay readable with the light on or off (app/src/lib/keyColor.ts) and
// it fits its room on every keyboard Keymotion knows (app/src/lib/keyScale.ts).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { capOf, CAPS, contrast, INK, keyLegend, keyRole, legendContrast, luminance, parseColor, READABLE, WELL } from "../app/src/lib/keyColor.ts";
import { CASE, keySize, legendSize, MAX_KEY } from "../app/src/lib/keyScale.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const list = JSON.parse(read("crates/kb-devices/boards.json"));
const css = read("app/src/styles.css");
const ROLES = Object.keys(CAPS);
const hex = (rgb) => `#${rgb.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

test("with the lights off every cap stands out from the case and its legend is readable", () => {
  for (const role of ROLES) {
    const cap = capOf(null, role);
    assert.deepEqual(cap.face, CAPS[role], `${role} keeps its own grey`);
    const seen = contrast(luminance(cap.face), luminance(WELL));
    assert.ok(seen >= 1.6, `${role}: ${seen.toFixed(2)} against what it stands in`);
    assert.ok(legendContrast(cap.face, cap.ink) >= READABLE, role);
    assert.deepEqual(capOf([0, 0, 0], role), cap, "a black light is no light");
  }
  // The three tones are told apart: letters between the other two.
  const [letter, modifier, accent] = ["letter", "modifier", "accent"].map((r) => luminance(CAPS[r]));
  assert.ok(contrast(letter, modifier) >= 1.3 && contrast(accent, letter) >= 1.25);
});

test("a legend is readable on a cap lit in any colour", () => {
  let least = Infinity;
  for (const role of ROLES)
    for (let r = 0; r <= 255; r += 17)
      for (let g = 0; g <= 255; g += 17)
        for (let b = 0; b <= 255; b += 17) {
          const { face, ink } = capOf([r, g, b], role);
          least = Math.min(least, legendContrast(face, ink));
        }
  assert.ok(least >= READABLE, `${least}`);
  // A key shows the colour picked for it, not a pale one: the app's palette.
  const palette = [...read("app/src/lib/lighting.ts").matchAll(/\{ hex: "(#[0-9a-f]{6})", name:/g)].map((m) => parseColor(m[1]));
  assert.ok(palette.length >= 12);
  for (const color of palette)
    for (const role of ROLES) {
      const off = Math.max(...capOf(color, role).face.map((v, i) => Math.abs(v - color[i])));
      assert.ok(off <= 20, `${hex(color)} is off by ${off} on a ${role} key`);
    }
});

test("the stylesheet's legends are the ones measured here", () => {
  const ink = (name) => css.match(new RegExp(`\\.kb-key\\.ink-${name} \\{\\s*color: (#[0-9a-f]+)`))[1];
  assert.equal(ink("dark"), hex(INK.dark));
  assert.equal(ink("light"), "#fff");
  assert.deepEqual(INK.light, [255, 255, 255]);
  // Shares of a key that keyScale.ts decides by.
  assert.match(css, /font-size: min\(15px, calc\(var\(--u\) \* 0\.3\)\)/);
  assert.match(css, /font-size: min\(11px, calc\(var\(--u\) \* 0\.22\)\)/);
});

test("each key's tone comes from what it is for", () => {
  const roles = Object.fromEntries(ROLES.map((r) => [r, list.keys.filter(([hid]) => keyRole(hid) === r).map(([, , , id]) => id)]));
  assert.deepEqual(roles.accent.sort(), ["down", "enter", "esc", "kp-enter", "left", "right", "up"]);
  for (const id of ["a", "0", "space", "f12", "kp7", "iso-hash", "iso-backslash"]) assert.ok(roles.letter.includes(id), id);
  for (const id of ["tab", "caps", "lshift", "fn", "delete", "numlock", "kp-plus", "menu"]) assert.ok(roles.modifier.includes(id), id);
  assert.equal(keyLegend({ hid: 0x2c, label: "SPACE", w: 6.25 }), "", "nothing is printed on a space bar");
  assert.equal(keyLegend({ hid: 0x2a, label: "Backspace", w: 2 }), "Backspace");
  // On every keyboard a legend fits its cap: about five letters for each key
  // of width, at the size they are drawn.
  const label = new Map(list.keys.map(([hid, , , , l]) => [hid, l]));
  for (const layout of list.layouts)
    for (const [hid, , , w] of layout) {
      const legend = keyLegend({ hid, label: label.get(hid), w: w / 20 });
      assert.ok(legend.length <= (w / 20) * 5.2, `${legend} on ${w / 20} keys`);
    }
});

test("the drawing fits its room, and a small keyboard is not blown up", () => {
  const widths = list.layouts.map((l) => Math.max(...l.map(([, x, , w]) => (x + w) / 20)));
  for (const keys of [...widths, 3, 4, 6.5])
    for (const room of [288, 360, 720, 846, 900, 1160]) {
      const u = keySize(room, keys);
      assert.ok(u <= MAX_KEY && u * (keys + 2 * CASE) <= room + 0.001, `${keys} keys in ${room}`);
      assert.ok(u === MAX_KEY || Math.abs(u * (keys + 2 * CASE) - room) < 0.001, "as large as it may be");
    }
  // Where the Overview has room for a full keyboard, all have one key size.
  assert.ok(widths.every((w) => keySize(1160, w) === MAX_KEY));
  assert.equal(keySize(900, 4), MAX_KEY);
  // A legend is never under 9 px.
  assert.deepEqual([29, 30, 40, 41, 48].map(legendSize), ["none", "main", "main", "full", "full"]);
});
