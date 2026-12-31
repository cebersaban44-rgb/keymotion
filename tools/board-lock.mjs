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
//   node tools/board-lock.mjs --accept ID ...  take over a change to these
//                                              keyboards that is meant
//
// Without --accept nothing already in the file changes. One line for each
// keyboard and USB id: record id, command family, USB id, number of keys and
// a checksum of their places and indices, what it has, USB product name.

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
        (b.screen || b.clock) && "clock",
        b.screen && `screen ${w}x${h}x${frames}`,
        mine(b.one_color) && "one-color",
        mine(b.level_max) && `level-max-${mine(b.level_max)[2]}`,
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

/** What became of the locked lines: `added`, `changed` (`from`, `to`; `to`
 *  is null for a keyboard that is gone), without those in `accepted`. */
export function compare(locked, now, accepted = []) {
  const at = new Map(now.map((l) => [whoOf(l), l]));
  const was = new Set(locked.map(whoOf));
  const changed = locked
    .map((from) => ({ from, to: at.get(whoOf(from)) ?? null }))
    .filter(({ from, to }) => from !== to && !accepted.includes(idOf(from)));
  return { added: now.filter((l) => !was.has(whoOf(l))), changed };
}

function main(args) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const file = join(root, "crates/kb-devices/boards.lock");
  const read = (p) => readFileSync(p, "utf8").replaceAll("\r\n", "\n");
  const now = linesOf(JSON.parse(read(join(root, "crates/kb-devices/boards.json"))));
  let locked = [];
  try {
    locked = parse(read(file));
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  const check = args.includes("--check");
  const accept = args.indexOf("--accept");
  const accepted = accept < 0 ? [] : args.slice(accept + 1);
  const { added, changed } = compare(locked, now, accepted);
  const show = (l) => (l === null ? "(gone)" : l.replaceAll("\t", " | "));
  for (const { from, to } of changed) console.error(`- ${show(from)}\n+ ${show(to)}\n`);
  if (changed.length) {
    console.error(
      `board-lock: ${changed.length} keyboards are not what boards.lock says. An id that changes or moves loses ` +
        "its owner's settings; put it back. If what the keyboard has was wrong: node tools/board-lock.mjs --accept ID",
    );
    return 1;
  }
  if (check && (added.length || accepted.length)) {
    console.error(`board-lock: ${added.length} keyboards are not in boards.lock. Run: node tools/board-lock.mjs`);
    return 1;
  }
  if (!check) writeFileSync(file, `${HEAD}${now.join("\n")}\n`);
  console.log(`board-lock: ${now.length} lines, ${check ? "up to date" : `${added.length} added`}.`);
  return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) process.exit(main(process.argv.slice(2)));
