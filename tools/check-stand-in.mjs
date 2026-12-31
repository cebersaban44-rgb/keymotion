#!/usr/bin/env node
// Checks that the built interface (app/dist, `pnpm --dir app build`) holds
// nothing of the browser stand-in: the made-up keyboards and data that
// `pnpm --dir app dev` shows in a browser (app/src/lib/ipc.ts) are left out
// of a production build because every use of them is behind
// `import.meta.env.DEV`. One use without it brings them into the app.
//
//   pnpm --dir app build && node tools/check-stand-in.mjs
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const dist = join(root, "app", "dist", "assets");

/** Text that is in the stand-in only. */
const boards = JSON.parse(readFileSync(join(root, "crates", "kb-devices", "boards.json"), "utf8")).boards;
const MARKS = [
  "ks.mock.", // its storage (ipc.ts)
  "__ksMock", // its switches for the screenshots (gauges.ts, music.ts, screen.ts, live.ts)
  "__ksGuard", // the capture guard's hook
  "__keymotionStore",
  "mock-close-requested",
  "?board=", // mockBoard.ts
  boards[0].id, // boards.json
  boards.at(-1).id,
];

let files;
try {
  files = readdirSync(dist).filter((f) => f.endsWith(".js"));
} catch {
  files = [];
}
if (!files.length) {
  console.error('No built interface in app/dist: run "pnpm --dir app build" first.');
  process.exit(1);
}
const found = files.flatMap((f) => {
  const text = readFileSync(join(dist, f), "utf8");
  return MARKS.filter((m) => text.includes(m)).map((m) => `  app/dist/assets/${f}: ${m}`);
});
if (found.length) {
  console.error(`The browser stand-in is in the built app: a use of it is not behind import.meta.env.DEV.\n${found.join("\n")}`);
  process.exit(1);
}
console.log(`No stand-in code in the built interface (${files.length} files, ${MARKS.length} marks).`);
