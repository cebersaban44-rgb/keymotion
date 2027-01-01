// What a command family is known for is in one table
// (crates/kb-devices/src/facts.rs, KeyboardInfo.facts), and the code asks it
// for the fact it needs. A place that asks "is it this family?" instead takes
// the next family for one of the others, and nothing says so: this test does.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = join(import.meta.dirname, "..");
const files = (dir, ends) =>
  readdirSync(join(root, dir), { recursive: true })
    .map((f) => `${dir}/${f.replaceAll("\\", "/")}`)
    .filter((f) => ends.test(f) && !/node_modules|\/bindings\/|\/target\//.test(f));

/** Lines of the code itself: not of its comments, nor of a file's tests. */
const code = (file) =>
  readFileSync(join(root, file), "utf8")
    .split(/\n#\[cfg\(test\)\]\nmod /)[0]
    .split("\n")
    .filter((l) => !/^\s*(\/\/|\*|\/\*)/.test(l));

/** Those that compare with a family's name, and why each may. */
const ALLOWED = {
  "app/src/lib/ipc.ts": 3, // the browser's stand-ins, which are made per family
  "app/src/lib/keyReach.ts": 1, // measured on one keyboard with one firmware
  "app/src-tauri/src/device.rs": 1, // the "AA" driver's own diagnostics
  "crates/kb-cli/src/main.rs": 1, // speaks "04 xx" only
  "crates/kb-core/src/detect.rs": 1, // about the layout of the "AA" screen channel
};

test("no code asks which family a keyboard is of", () => {
  const asks = /\bprotocol\w*(\(\w*\))? [!=]==? "[a-z]|[!=]= \(?(kb_devices::)?Protocol::|matches!\(.*\bProtocol::/;
  const found = {};
  const all = [...files("app/src", /\.tsx?$/), ...files("app/src-tauri/src", /\.rs$/), ...files("crates", /\/src\/.*\.rs$/)];
  assert.ok(all.length > 200);
  for (const f of all.filter((f) => !/tests?\.rs$|_tests\.rs$|kb-devices\/src\/facts\.rs$/.test(f))) {
    const n = code(f).filter((l) => asks.test(l) && !l.includes('"https:"')).length;
    if (n) found[f] = n;
  }
  assert.deepEqual(found, ALLOWED, "ask KeyboardInfo.facts or Protocol::facts() for what the code needs to know");
});
