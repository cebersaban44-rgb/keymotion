// What a command family is known for is in one table
// (crates/kb-devices/src/facts.rs, KeyboardInfo.facts), and the code asks it
// for the fact it needs. A place that asks "is it this family?" instead takes
// the next family for one of the others, and nothing says so: this test looks
// for the ways of asking that have been written here so far. It reads text,
// not meaning: a new way of asking passes it.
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
const code = (text) =>
  text
    .split(/\n#\[cfg\(test\)\]\nmod /)[0]
    .split("\n")
    .map((l) => (/^\s*(\/\/|\*|\/\*)/.test(l) ? "" : l));

const FAMILY = String.raw`(?:(?:kb_devices|dto|crate::dto)::)?(?:Keyboard)?Protocol::`;
const NAMES = "sonix-ff13|ajazz-aa|shinetek-ff0[12]|sparklink|ff13|aa";
const RUST = [
  new RegExp(String.raw`[!=]= \(?${FAMILY}`),
  new RegExp(String.raw`(if|while) let [^=]*${FAMILY}`),
  /\baa(_driver|_mut)?\(\)\s*\.is_(some|none)\(\)/,
  /(ends_with|strip_suffix)\("\.(aa|st1?|spark)"\)/,
];
const PAGES = [
  new RegExp(String.raw`[!=]==? "(${NAMES})"`),
  new RegExp(String.raw`(endsWith|includes)\("\.(aa|st1?|spark)"\)`),
];

/** The `_ =>` and `other =>` arms of a match (rustfmt's layout) that has a
 *  family's arm too: they take every family to come. */
function catchAlls(lines) {
  const at = (l) => l.length - l.trimStart().length;
  return lines.filter((l, i) => {
    if (!/^\s*[a-z_][a-z0-9_]*( if .*)? =>/.test(l)) return false;
    for (let j = i - 1; j >= 0 && (lines[j].trim() === "" || at(lines[j]) >= at(l)); j--)
      if (at(lines[j]) === at(l) && new RegExp(`^\\s*[(]?.*${FAMILY}\\w+.*(=>|\\|)`).test(lines[j])) return true;
    return false;
  });
}

/** What `open` starts, up to the bracket that closes it. */
function blocks(text, open) {
  return [...text.matchAll(open)].map((m) => {
    let depth = 0;
    let end = m.index + m[0].length - 1;
    for (; end < text.length; end++) {
      if ("([{".includes(text[end])) depth++;
      else if (")]}".includes(text[end]) && --depth === 0) break;
    }
    return text.slice(m.index, end + 1);
  });
}

const asks = (file, text) => {
  const lines = code(text);
  const whole = lines.join("\n");
  const named = new RegExp(`"(${NAMES})"`);
  if (file.endsWith(".rs"))
    return [
      ...lines.filter((l) => RUST.some((r) => r.test(l))),
      ...catchAlls(lines),
      ...blocks(whole, /\bmatches!\(/g).filter((b) => new RegExp(FAMILY).test(b)),
    ];
  return [
    ...lines.filter((l) => PAGES.some((r) => r.test(l))),
    // `switch (…) {`, when what it doesn't name has an answer too.
    ...blocks(whole, /\bswitch \([^\n]*\) \{/g).filter((b) => new RegExp(`case "(${NAMES})"`).test(b) && /\bdefault:/.test(b)),
    ...[...whole.matchAll(/\[[^[\]]*\]( as const\))?\s*\.(includes|indexOf|some)\(/g)].map((m) => m[0]).filter((b) => named.test(b)),
  ];
};

/** Those that ask for a family, and why each may. */
const ALLOWED = {
  "app/src/lib/ipc.ts": 4, // the browser's stand-ins, which are made per family, and a switch in its address
  "app/src/lib/mockBoard.ts": 1, // the same, from the makers' list
  "app/src/lib/keyReach.ts": 1, // measured on one keyboard with one firmware
  "app/src-tauri/src/device.rs": 2, // the "AA" driver's own diagnostics, and its reading again
  "crates/kb-cli/src/main.rs": 1, // speaks "04 xx" only
  "crates/kb-core/src/detect.rs": 1, // about the layout of the "AA" screen channel
};

test("no code asks which family a keyboard is of", () => {
  const found = {};
  const all = [...files("app/src", /\.tsx?$/), ...files("app/src-tauri/src", /\.rs$/), ...files("crates", /\/src\/.*\.rs$/)];
  assert.ok(all.length > 200);
  for (const f of all.filter((f) => !/tests?\.rs$|_tests\.rs$|kb-devices\/src\/facts\.rs$/.test(f))) {
    const lines = asks(f, readFileSync(join(root, f), "utf8"));
    if (lines.length) found[f] = lines.map((l) => l.trim());
  }
  const counts = Object.fromEntries(Object.entries(found).map(([f, l]) => [f, l.length]));
  assert.deepEqual(counts, ALLOWED, `ask KeyboardInfo.facts or Protocol::facts() instead:\n${JSON.stringify(found, null, 2)}`);
});

test("the ways of asking it knows", () => {
  const rust = (text) => asks("x.rs", text).length;
  for (const line of [
    "if k.protocol() == Protocol::AjazzAa {",
    "if (m.protocol, m.role) == (kb_devices::Protocol::AjazzAa, Role::Display) {",
    "info.protocol != dto::KeyboardProtocol::SonixFf13",
    "if let Protocol::AjazzAa = p {",
    "matches!(p, Protocol::AjazzAa | Protocol::SparkLink)",
    "if self.aa_driver().is_none() {",
    "if d.aa().is_some() {",
    "matches!(\n    (p, role),\n    (Protocol::AjazzAa, Role::Command)\n)",
    "match p {\n    Protocol::AjazzAa => 1,\n    other => later(other),\n}",
    'id.ends_with(".aa")',
    "match p {\n    Protocol::AjazzAa => 1,\n    _ => 0,\n}",
    "match (p, role) {\n    (Protocol::AjazzAa, Role::Command) => {\n        one()\n    }\n    // The rest.\n    _ => 0,\n}",
  ])
    assert.equal(rust(line), 1, line);
  for (const line of [
    "match p {\n    Protocol::AjazzAa => 1,\n    Protocol::SonixFf13 => 0,\n}",
    "match n {\n    1 => match p {\n        Protocol::AjazzAa => 1,\n        Protocol::SonixFf13 => 0,\n    },\n    _ => 0,\n}",
    "// not when p == Protocol::AjazzAa",
    "use kb_devices::Protocol::AjazzAa;",
  ])
    assert.equal(rust(line), 0, line);
  const page = (text) => asks("x.tsx", text).length;
  for (const line of [
    'kb.protocol === "ajazz-aa"',
    'rule !== "aa"',
    'recordId.endsWith(".aa")',
    '["ajazz-aa"].includes(kb.protocol)',
    '[\n  "ajazz-aa",\n  "sparklink",\n].includes(kb.protocol)',
    'switch (kb.protocol) {\n  case "ajazz-aa":\n    return 1;\n  default:\n    return 0;\n}',
  ])
    assert.equal(page(line), 1, line);
  // One that names every family: the compiler asks for the next one.
  assert.equal(page('switch (kb.protocol) {\n  case "ajazz-aa":\n    return 1;\n  case "sonix-ff13":\n    return 0;\n}'), 0);
  assert.equal(page('t(facts.backups ? "aa.rs.title" : "x")'), 0);
});
