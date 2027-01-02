// Loads the app's own modules (app/src) in Node, with a stand-in for the
// backend, so that a test can go through the real stores and the real save.
// Vite does the loading, as in development, so app/node_modules has to be
// there: CI runs these after installing the app's packages, apart from
// tools/*.test.mjs, which need none.

import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../app", import.meta.url));

/** What the page's modules look for as they load. */
function browser() {
  const kept = new Map();
  const nothing = () => {};
  const define = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  define("localStorage", { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k), clear: () => kept.clear() });
  define("location", { search: "", href: "http://localhost/", origin: "http://localhost" });
  define("window", globalThis);
  define("addEventListener", nothing);
  define("removeEventListener", nothing);
  define("matchMedia", () => ({ matches: false, addEventListener: nothing, removeEventListener: nothing }));
  define("document", { documentElement: { lang: "en", dataset: {}, style: {} }, addEventListener: nothing, removeEventListener: nothing, createElement: () => ({ getContext: () => null, style: {} }) });
}

/** Every function of lib/ipc.ts, as one of `backend` with the same name; those
 *  it doesn't have do nothing. */
function standIn() {
  const ipc = readFileSync(join(root, "src/lib/ipc.ts"), "utf8");
  const names = [...ipc.matchAll(/^export (?:async )?(?:function|const) (\w+)/gm)].map((m) => m[1]);
  return names.map((n) => (n === "inTauri" ? "export const inTauri = false;" : `export const ${n} = (...a) => globalThis.__backend.${n}?.(...a);`)).join("\n");
}

/** The modules in `names` (app/src/lib), and `close`. Whatever they ask of the
 *  backend (lib/ipc.ts) goes to `backend`. */
export async function loadApp(names, backend) {
  browser();
  const { createServer } = await import(new URL("../../app/node_modules/vite/dist/node/index.js", import.meta.url).href);
  globalThis.__backend = backend;
  const server = await createServer({
    root,
    configFile: false,
    logLevel: "error",
    appType: "custom",
    cacheDir: join(tmpdir(), "keymotion-app-tests"),
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] },
    define: { __APP_VERSION__: '"0.0.0"' },
    plugins: [
      {
        name: "stand-in-backend",
        enforce: "pre",
        resolveId: (id) => (/(^|\/)ipc$/.test(id) ? "\0ipc" : null),
        load: (id) => (id === "\0ipc" ? standIn() : null),
      },
    ],
  });
  const loaded = {};
  for (const name of names) Object.assign(loaded, await server.ssrLoadModule(`/src/lib/${name}`));
  return { ...loaded, close: () => server.close() };
}
