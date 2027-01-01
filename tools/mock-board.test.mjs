// node --test tools/mock-board.test.mjs
// The browser stand-in as any keyboard of the list (app/src/lib/mockBoard.ts,
// `?mock=listed&board=<id>`): every one can be drawn, and its small copy of
// the backend's rules says what the backend says.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { parse } from "./board-lock.mjs";
import { furnish, listedBoard, MODEL_FILES } from "../app/src/lib/mockBoard.ts";
import { CAPTURES } from "./screenshots/capture-list.mjs";
import { SHOTS } from "./screenshots/shots.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const list = JSON.parse(read("crates/kb-devices/boards.json"));
const familyFacts = JSON.parse(read("app/src/bindings/family-facts.json"));
const drawingOf = (id) => JSON.parse(read(`app/src/bindings/geometry-${id}.json`));

test("every keyboard of the list can be shown, nothing drawn over a key", () => {
  const over = (a, b) => a.x + a.w > b.x + 0.06 && b.x + b.w > a.x + 0.06 && a.y + a.h > b.y + 0.06 && b.y + b.h > a.y + 0.06;
  assert.ok(list.boards.length > 800);
  for (const b of list.boards) {
    const board = listedBoard(list, b.id);
    const g = board.geometry;
    assert.equal(g.keys.length, list.layouts[b.layout].length, b.id);
    assert.ok(board.name && /^[0-9A-F]{4}$/.test(board.pid), b.id);
    assert.equal(board.features.includes("screen"), !!b.screen, b.id);
    if (b.screen) assert.ok(board.maxFrames >= 1 && board.maxFrames <= 255, `${b.id}: ${board.maxFrames}`);
    const parts = [g.screen, g.knob && { x: g.knob.x, y: g.knob.y, w: g.knob.d, h: g.knob.d }].filter(Boolean);
    for (const p of parts) {
      assert.ok(!g.keys.some((k) => over(p, k)), `${b.id}: a key is under its screen or knob`);
      assert.ok(p.x >= 0 && p.x + p.w <= g.width + 0.01, `${b.id}: outside the keyboard`);
    }
  }
  assert.equal(listedBoard(list, "board-nobody-made"), null);
});

// What the backend offers on each is in boards.lock, which a Rust test holds
// it to.
test("every keyboard of the list offers what the backend offers on it", () => {
  const locked = parse(read("crates/kb-devices/boards.lock")).map((l) => l.split("\t"));
  for (const b of list.boards) {
    const board = listedBoard(list, b.id);
    const record = b.family === "aa" ? `${b.id}.aa` : b.id;
    const line = locked.find(([id, , usb]) => id === record && usb.endsWith(`:${board.pid}`));
    assert.ok(line, b.id);
    const has = line[4].split(" ");
    for (const f of ["lighting", "per-key-rgb", "keymap", "macros", "screen", "clock"]) {
      assert.equal(board.features.includes(f), has.includes(f), `${b.id}: ${f}`);
    }
    assert.deepEqual([board.oneColor, board.magnetic], [has.includes("one-color"), has.includes("magnetic")], b.id);
    const said = (what) => has.find((h) => h.startsWith(what))?.slice(what.length);
    assert.deepEqual([`${board.topLevel}`, board.noEffects.join(",")], [said("level-max-") ?? "5", said("no-effects-") ?? ""], b.id);
    assert.equal(board.moreEffects.join(","), said("more-effects-") ?? "", b.id);
  }
});

// boards.rs `the_screen_and_the_knob_are_drawn_where_they_are`.
test("the screen and the knob go where the backend puts them", () => {
  const screens = { "ajazz-ak980-pro": [240, 135], "ajazz-ak980-v2-pro": [240, 135] };
  for (const [id, m] of Object.entries(MODEL_FILES)) if (m.screen) screens[id] = [m.screen.width, m.screen.height];
  for (const [id, [width, height]] of Object.entries(screens)) {
    const real = drawingOf(id);
    const drawn = furnish({ ...real, screen: null, knob: null }, { width, height }, !!real.knob);
    assert.equal(!!drawn.knob, !!real.knob, id);
    if (real.knob) assert.ok(Math.abs(drawn.knob.x - real.knob.x) < 0.5 && Math.abs(drawn.knob.y - real.knob.y) < 0.5, id);
    const inside = (at, from, long) => at > from && at < from + long;
    const [a, b] = [drawn.screen, real.screen];
    assert.ok(inside(a.x + a.w / 2, b.x, b.w) && inside(a.y + a.h / 2, b.y, b.h), `${id}: ${JSON.stringify(a)}, really ${JSON.stringify(b)}`);
  }
});

test("a keyboard with a model file is shown as the file says", () => {
  const files = readdirSync(new URL("../crates/kb-devices/models/", import.meta.url)).map((f) => f.replace(/\.toml$/, ""));
  // The two AK980s have stand-ins of their own.
  const own = ["ajazz-ak980-pro", "ajazz-ak980-v2-pro"];
  assert.deepEqual(Object.keys(MODEL_FILES).sort(), files.filter((f) => !own.includes(f)).sort());
  for (const [id, m] of Object.entries(MODEL_FILES)) {
    const toml = read(`crates/kb-devices/models/${id}.toml`);
    const field = (key) => toml.match(new RegExp(`^${key} = (.+)$`, "m"))[1].replace(/^\["|"\]$|^"|"$/g, "");
    const list = (key) => toml.match(new RegExp(`^${key} = \\[(.*)\\]$`, "m"))[1].split(", ").map((v) => v.replaceAll('"', ""));
    assert.ok(list("product_is").includes(m.product), id);
    assert.deepEqual(m.features, list("capabilities"), id);
    assert.equal(m.oneColor, /^one_color = true$/m.test(toml), id);
    assert.equal(m.magnetic, /^magnetic = true$/m.test(toml), id);
    assert.equal(!!m.ownEffects, familyFacts[m.protocol].ownEffects, id);
    const said = [field("name"), field("vendor"), field("protocol"), field("layout"), `0x${m.pid}`, field("has_knob")];
    assert.deepEqual([m.name, m.vendor, m.protocol, m.layout, field("pid"), String(m.hasKnob)], said, id);
    assert.equal(!!m.screen, /^\[screen\]$/m.test(toml), id);
    if (!m.screen) continue;
    assert.deepEqual([m.screen.width, m.screen.height], [Number(field("width")), Number(field("height"))], id);
    assert.ok(m.maxFrames <= Number(field("max_frames")), id);
  }
});

test("the pictures ask for keyboards there are, and are on the list of pictures", () => {
  const asked = SHOTS.filter((s) => s.query?.board);
  assert.ok(asked.length >= 3);
  for (const s of asked) {
    assert.ok(MODEL_FILES[s.query.board] || listedBoard(list, s.query.board), `${s.name}: ${s.query.board}`);
    assert.ok(CAPTURES.some((c) => c.name === s.name && c.source === "mock"), s.name);
  }
});
