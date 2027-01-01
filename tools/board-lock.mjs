#!/usr/bin/env node
// Keeps crates/kb-devices/boards.lock: what the app makes of every keyboard
// in crates/kb-devices/boards.json. A keyboard's id is the name its owner's
// records, profiles, backups and opened test-guide steps are kept under, so
// an id that changes loses them, and one that moves to another keyboard puts
// one keyboard's settings on the other. crates/kb-core/tests/listed_keyboards.rs
// holds the app to this file.
//
//   node tools/board-lock.mjs                  add the new keyboards
//   node tools/board-lock.mjs --check          fail if anything differs
//   node tools/board-lock.mjs --accept ID ...  take over other keys or
//                                              features of these keyboards
//   node tools/board-lock.mjs --against REF    fail if a keyboard in the
//                                              file at git REF has another
//                                              id here, or none (CI: the
//                                              branch a pull request goes to)
//
// Without --accept nothing already in the file changes, and an id never
// does: a keyboard that has to get another one needs code that carries its
// owner's things over first (family.rs `became`), and a change here with it.
// One line for each keyboard and USB id: record id, command family, USB id,
// number of keys and a checksum of their places and indices, what it has,
// USB product name.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HEAD = "# Written by tools/board-lock.mjs. Read its first lines before changing this.\n";
const hex4 = (n) => n.toString(16).toUpperCase().padStart(4, "0");

/** FNV-1a over each key's usage, light and "AA" index and place. */
function checksum(list, layout) {
  const key = new Map(list.keys.map(([hid, led, aa]) => [hid, [hid, led, aa]]));
  let h = 0x811c9dc5;
  for (const [hid, ...place] of list.layouts[layout]) {
    for (const v of [...key.get(hid), ...place]) {
      for (const byte of [v & 0xff, v >> 8]) h = Math.imul(h ^ byte, 0x01000193) >>> 0;
    }
  }
  return h.toString(16).padStart(8, "0");
}

/** The file's lines for `list` (boards.json), as crates/kb-devices/src/
 *  boards.rs makes the models. */
export function linesOf(list) {
  const sums = list.layouts.map((_, i) => checksum(list, i));
  return list.boards.flatMap((b) =>
    b.ids.map(([vid, pid]) => {
      const mine = (ids) => (ids ?? []).find(([v, p]) => v === vid && p === pid);
      const lit = !mine(b.unlit);
      const [w, h, frames] = b.screen ?? [];
      const has = [
        lit && "lighting",
        lit && !b.no_per_key && !mine(b.one_color) && "per-key-rgb",
        "keymap",
        !b.no_macros && "macros",
        b.screen && "clock",
        b.screen && `screen ${w}x${h}x${frames}`,
        // The minutes of its sleep times, when its maker's program has them.
        !mine(b.no_settings) && b.settings && ["settings", b.settings.sleep?.join("/")].filter(Boolean).join(" "),
        mine(b.one_color) && "one-color",
        mine(b.level_max) && `level-max-${mine(b.level_max)[2]}`,
        mine(b.no_effects) && `no-effects-${mine(b.no_effects)[2].join(",")}`,
        mine(b.more_effects) && `more-effects-${mine(b.more_effects)[2].join(",")}`,
        b.knob && "knob",
        b.magnetic && "magnetic",
        b.choice && "choice",
      ];
      return [
        b.family === "aa" ? `${b.id}.aa` : b.id,
        b.family,
        `${hex4(vid)}:${hex4(pid)}`,
        `${list.layouts[b.layout].length}/${sums[b.layout]}`,
        has.filter(Boolean).join(" "),
        JSON.stringify(b.name),
      ].join("\t");
    }),
  );
}

export const parse = (text) => text.split("\n").filter((l) => l && !l.startsWith("#"));
const idOf = (line) => line.split("\t")[0].replace(/\.aa$/, "");
/** What a line is about: the keyboard as it says who it is. Those that say
 *  the same are told apart by their owner, so by their id. */
const whoOf = (line) => {
  const [, family, usb, , has, name] = line.split("\t");
  return [family, usb, name.toLowerCase(), / ?choice$/.test(has) ? idOf(line) : ""].join("\t");
};

/** What became of the locked lines, against those of now: `added`; `moved`
 *  (another id, or `to` null: gone); `changed` (other keys or features under
 *  the same id). Each of the last two as `{ from, to }`. */
export function compare(locked, now) {
  const at = new Map(now.map((l) => [whoOf(l), l]));
  const was = new Set(locked.map(whoOf));
  const differ = locked.map((from) => ({ from, to: at.get(whoOf(from)) ?? null })).filter(({ from, to }) => from !== to);
  const kept = ({ from, to }) => to !== null && idOf(from) === idOf(to);
  return {
    added: now.filter((l) => !was.has(whoOf(l))),
    moved: differ.filter((d) => !kept(d)),
    changed: differ.filter(kept),
  };
}

const FILE = "crates/kb-devices/boards.lock";
const show = (l) => (l === null ? "(gone)" : l.replaceAll("\t", " | "));
const both = ({ from, to }) => `- ${show(from)}\n+ ${show(to)}\n`;
const MOVED =
  "have another id, or none. Their owners' records, profiles and opened test-guide steps are kept under it: put it back. No option takes this over.";

/** What to write, and what to say: `lines` is null when nothing may be
 *  written. `locked` is null without a file. */
export function update(locked, now, accepted = []) {
  if (!locked?.length) return { lines: null, said: [`${FILE} is missing or empty: take it back from git.`] };
  const { added, moved, changed } = compare(locked, now);
  const open = changed.filter(({ from }) => !accepted.includes(idOf(from)));
  const unknown = accepted.filter((id) => !changed.some(({ from }) => idOf(from) === id));
  const said = [];
  if (moved.length) said.push(...moved.map(both), `${moved.length} lines ${MOVED}`);
  if (open.length) {
    said.push(...open.map(both), `${open.length} lines have other keys or features. If that is meant: node tools/board-lock.mjs --accept ID`);
  }
  if (unknown.length) said.push(`Nothing to accept for ${unknown.join(", ")}.`);
  if (said.length) return { lines: null, said };
  return { lines: now, said: [...changed.map((d) => `accepted\n${both(d)}`), `${now.length} lines, ${added.length} added, ${changed.length} accepted.`] };
}

/** The file at git `ref`, or null when there is none in it. */
function lockAt(root, ref) {
  const git = (...args) => execFileSync("git", ["-C", root, ...args], { encoding: "utf8", maxBuffer: 1 << 26 });
  if (!git("ls-tree", "--name-only", `${ref}^{commit}`, "--", FILE).trim()) return null;
  return parse(git("show", `${ref}:${FILE}`).replaceAll("\r\n", "\n"));
}

function main(args) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const file = join(root, FILE);
  const read = (p) => readFileSync(p, "utf8").replaceAll("\r\n", "\n");
  let locked = null;
  try {
    locked = parse(read(file));
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  const against = args.indexOf("--against");
  if (against >= 0) {
    const ref = args[against + 1];
    if (!ref) throw new Error("--against needs a git ref");
    const before = lockAt(root, ref);
    if (!before) {
      console.log(`board-lock: ${ref} has no ${FILE}.`);
      return 0;
    }
    const { added, moved, changed } = compare(before, locked ?? []);
    if (changed.length) console.log(`Other keys or features than at ${ref}:\n\n${changed.map(both).join("\n")}`);
    if (moved.length) {
      console.error(`${moved.map(both).join("\n")}\nboard-lock: ${moved.length} lines of ${ref} ${MOVED}`);
      return 1;
    }
    console.log(`board-lock: every id at ${ref} is kept; ${added.length} lines added, ${changed.length} changed.`);
    return 0;
  }
  const now = linesOf(JSON.parse(read(join(root, "crates/kb-devices/boards.json"))));
  const accept = args.indexOf("--accept");
  const { lines, said } = update(locked, now, accept < 0 ? [] : args.slice(accept + 1));
  if (!lines) {
    console.error(`${said.join("\n")}\nboard-lock: nothing written.`);
    return 1;
  }
  if (args.includes("--check")) {
    if (lines.length !== locked.length) {
      console.error(`board-lock: ${lines.length - locked.length} new lines. Run: node tools/board-lock.mjs`);
      return 1;
    }
    console.log(`board-lock: ${lines.length} lines, up to date.`);
    return 0;
  }
  writeFileSync(file, `${HEAD}${lines.join("\n")}\n`);
  console.log(`board-lock: ${said.join("\n")}`);
  return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) process.exit(main(process.argv.slice(2)));
