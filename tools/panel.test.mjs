// node --test tools/panel.test.mjs
// Which keyboards get the AK980's screen drawn, and the shape of the others'
// pictures (app/src/lib/panel.ts), against every keyboard the app knows.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { fitScreen, isAk980 } from "../app/src/lib/panel.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const boards = JSON.parse(read("crates/kb-devices/boards.json")).boards;
const models = readdirSync(new URL("../crates/kb-devices/models/", import.meta.url)).map((f) => f.replace(/\.toml$/, ""));

test("only the AK980 PRO and the V2 PRO show the AK980's screen", () => {
  assert.deepEqual(models.filter(isAk980), ["ajazz-ak980-pro", "ajazz-ak980-v2-pro"]);
  assert.deepEqual(boards.map((b) => b.id).filter(isAk980), []);
  // Four of them have a screen as wide as the AK980's window.
  assert.ok(boards.some((b) => b.screen && b.screen[0] >= 2.5 * b.screen[1]));
  // The drawing asks for the model, not for the screen's shape.
  assert.ok(read("app/src/components/KeyboardView.tsx").includes("isAk980(modelId)"));
});

test("a picture keeps its screen's shape in every box the app draws it in", () => {
  const boxes = [[480, 270], [160, 90], [135, 76], [120, 68], [96, 54]];
  // The AK980's stays as it always was, to the pixel.
  for (const [w, h] of boxes) assert.deepEqual(fitScreen({ width: 240, height: 135 }, w, h), { width: w, height: h });
  assert.deepEqual(fitScreen({ width: 128, height: 128 }, 480, 270), { width: 270, height: 270 });
  const sizes = new Map(boards.filter((b) => b.screen).map((b) => [b.screen.slice(0, 2).join("x"), b.screen]));
  assert.ok(sizes.size > 10);
  for (const [name, [width, height]] of sizes) {
    for (const [w, h] of boxes) {
      const box = fitScreen({ width, height }, w, h);
      assert.ok(box.width <= w && box.height <= h, `${name} in ${w}×${h}: ${box.width}×${box.height}`);
      // Half a pixel of rounding on each side, no more.
      assert.ok(Math.abs(box.width * height - box.height * width) <= (width + height) / 2 + 1e-9, `${name} in ${w}×${h}: ${box.width}×${box.height}`);
    }
  }
});
