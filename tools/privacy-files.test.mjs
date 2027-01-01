// The privacy page says what Keymotion keeps on the computer, file by file.
// A file the app starts to write and nobody adds there is found here: every
// name of a .json file in the backend's code, and every folder of its data
// folder, has to be on the page in all four languages and in PRIVACY.md. It
// reads names, not what the code does with them: one put together from parts
// passes it.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const root = join(import.meta.dirname, "..");
const read = (path) => readFileSync(join(root, path), "utf8");

const BACKEND = "app/src-tauri/src";
const PAGES = ["PRIVACY.md", ...["", "tr/", "ru/", "zh-cn/"].map((l) => `site/src/content/docs/${l}about/privacy.mdx`)];

/** Names in the code that are no file of the data folder. */
const OTHERS = new Map([
  ["aa-live-armed.json", "an early beta's note; only deleted now"],
  ["backup.json", "the name of an exported backup, which goes to the Downloads folder"],
  ["library.json", "the list of pictures in `screen\\`, which is named"],
  ["package.json", "an agent's own, only read"],
]);

/** The code of a source file: not its tests, nor its comments. */
const code = (text) =>
  text
    .split(/\n *#\[cfg\(test\)\]\n *(?:pub(?:\([a-z]+\))? )?mod /)[0]
    .split("\n")
    .filter((l) => !/^\s*\/\//.test(l))
    .join("\n");

const sources = readdirSync(join(root, BACKEND), { recursive: true })
  .map((f) => f.replaceAll("\\", "/"))
  .filter((f) => f.endsWith(".rs") && !/(^|\/)(tests|[a-z_]*_tests)(\/|\.rs$)/.test(f));

/** Name → the source file that has it. */
function kept(text, file, names) {
  for (const [, name] of text.matchAll(/"([a-z0-9][a-z0-9-]*\.json)"/g)) if (!OTHERS.has(name)) names.set(name, file);
  for (const [, name] of text.matchAll(/const (?:\w+_)?(?:FOLDER|DIR): &str = "([^"]+)"/g)) names.set(`${name}\\`, file);
  return names;
}

test("every file the app keeps is on the privacy page", () => {
  const names = new Map();
  for (const f of sources) kept(code(read(`${BACKEND}/${f}`)), f, names);
  assert.ok(names.has("trials.json") && names.has("spark-locked.json") && names.has("shinetek\\"), "the names are found");
  const missing = PAGES.flatMap((page) => {
    const text = read(page);
    return [...names].filter(([name]) => !text.includes(`\`${name}\``)).map(([name, file]) => `${page}: ${name} (${file})`);
  });
  assert.deepEqual(missing, []);
});

test("a new file is found, its tests' and comments' names aren't", () => {
  const source = `// see "old.json"\nconst FILE: &str = "new-thing.json";\nconst FOLDER: &str = "things";\n\n#[cfg(test)]\nmod tests {\n    const X: &str = "x.json";\n}\n`;
  assert.deepEqual([...kept(code(source), "a.rs", new Map()).keys()], ["new-thing.json", "things\\"]);
});
