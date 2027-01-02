#!/usr/bin/env node
// End-to-end checks on the real app in simulator mode (plan 8.4): each
// scenario starts the built app with a simulated keyboard and a throwaway
// home, drives its WebView2 over CDP, checks what the user would see, and
// closes it. Nothing reaches a real keyboard: the build must have the `sim`
// feature, and the app refuses to start otherwise.
//
//   pnpm --dir app tauri build --debug --no-bundle --features sim
//   cargo build -p keymotion-cli        # for the scenarios of the AI agents
//   node tools/e2e/run.mjs [--exe target/debug/keymotion.exe] [--only a,b]
//                          [--set short|full] [--fresh] [--logs dir]
//
// `--fresh` deletes the simulator's own settings folders
// (%APPDATA%\dev.keymotion.sim, %LOCALAPPDATA%\dev.keymotion.sim) before each
// scenario, for a clean CI runner; never the installed app's. A scenario
// with `fresh: true` (the inbox's first start) gets that without the flag.
// A scenario with `browser` (its value: the page's query) runs without the
// app: the interface from its own dev server, in a headless Edge, with one of
// the browser preview's stand-in keyboards (app/src/lib/ipc.ts `?mock=`). It
// needs `pnpm --dir app install`, no build.
// The reports scenario sends one report to the staging Worker and deletes
// it again with Delete my data in the same run; the inbox scenario does the
// same with a survey answer.

import { spawn, spawnSync, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { SCENARIOS, STAGING } from "./scenarios.mjs";

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : fallback;
};
const exe = resolve(opt("--exe", process.env.CARGO_TARGET_DIR ? join(process.env.CARGO_TARGET_DIR, "debug/keymotion.exe") : "target/debug/keymotion.exe"));
const set = opt("--set", "full");
const only = opt("--only", "")
  .split(",")
  .map((s) => s.trim())
  .filter(Boolean);
const fresh = args.includes("--fresh");
const logs = resolve(opt("--logs", join(tmpdir(), "keymotion-e2e-logs")));
// Each scenario gets its own debugging port: a WebView2 process of the
// previous one can outlive the app for a moment and keep its port.
const BASE_PORT = Number(opt("--port", "9333"));
let PORT = BASE_PORT;

mkdirSync(logs, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A CDP session on the app's page. */
async function connect(timeoutMs) {
  const until = Date.now() + timeoutMs;
  let target;
  while (Date.now() < until) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
      target = list.find((t) => t.type === "page" && !t.url.startsWith("devtools"));
      if (target) break;
    } catch {
      // Not up yet.
    }
    await sleep(500);
  }
  if (!target) throw new Error(`no WebView2 page on port ${PORT} after ${timeoutMs / 1000} s`);
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r, j) => {
    ws.onopen = r;
    ws.onerror = () => j(new Error("CDP connection failed"));
  });
  let next = 1;
  const pending = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) {
      pending.get(m.id)(m);
      pending.delete(m.id);
    }
  };
  const call = (method, params) =>
    new Promise((r) => {
      const id = next++;
      pending.set(id, r);
      ws.send(JSON.stringify({ id, method, params }));
    });
  /** Evaluate an async function body in the page; returns its value. */
  const page = async (body) => {
    const m = await call("Runtime.evaluate", {
      expression: `(async () => { ${body} })()`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (m.result?.exceptionDetails) {
      // A rejected `invoke` carries the app's error text as the value.
      const ex = m.result.exceptionDetails.exception;
      throw new Error(typeof ex?.value === "string" ? ex.value : (ex?.description ?? JSON.stringify(m.result.exceptionDetails)));
    }
    return m.result?.result?.value;
  };
  const shot = async (file) => {
    const m = await call("Page.captureScreenshot", { format: "png" });
    if (m.result?.data) writeFileSync(file, Buffer.from(m.result.data, "base64"));
  };
  return { page, shot, close: () => ws.close() };
}

/** Helpers every scenario gets, on top of `page`. */
function helpers(page) {
  const invoke = (cmd, a = {}) => page(`return await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(a)});`);
  /** Wait until `cond` (a JS expression) is truthy in the page. */
  const until = async (cond, what, timeoutMs = 20000) => {
    const end = Date.now() + timeoutMs;
    let last;
    while (Date.now() < end) {
      try {
        last = await page(`return (${cond});`);
        if (last) return last;
      } catch (e) {
        last = String(e.message ?? e);
      }
      await sleep(250);
    }
    throw new Error(`timed out waiting for ${what} (last: ${JSON.stringify(last)?.slice(0, 200)})`);
  };
  const text = () => page(`return document.body.innerText;`);
  const click = (selector) =>
    page(`const el = document.querySelector(${JSON.stringify(selector)}); if (!el) throw new Error("no element " + ${JSON.stringify(selector)}); el.click(); return true;`);
  return { invoke, until, text, click, sleep };
}

/** `keymotion-cli` as an agent runs it, on the simulated app: its exit code
 *  and its JSON. The pipe is one for the whole computer. Only while this app
 *  serves it: with the installed one open, that would be asked instead. */
function cliOf(invoke) {
  const cli = join(dirname(exe), "keymotion-cli.exe");
  return async (...args) => {
    const { server } = await invoke("agents_state");
    if (!server.running) throw new Error(`another Keymotion has the agents' pipe: ${server.error}`);
    const r = spawnSync(cli, [...args, "--json", "--no-start"], { encoding: "utf8", timeout: 30000, windowsHide: true });
    if (r.error) throw new Error(`${cli}: ${r.error.message}`);
    return { code: r.status, ...JSON.parse(r.stdout) };
  };
}

function kill(child) {
  if (!child || child.exitCode !== null) return;
  try {
    execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
  } catch {
    child.kill();
  }
}

/** What the WebView2 processes were started with and which debugging ports
 *  listen, for a scenario whose window never answered. */
function diagnose() {
  const ps = [
    "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Select-Object -First 4 -ExpandProperty CommandLine",
    "netstat -ano -p tcp | Select-String LISTENING | Select-String ':93'",
    "Get-ChildItem 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge' -Recurse -ErrorAction SilentlyContinue | Out-String",
  ].join("; '----'; ");
  try {
    return execFileSync("powershell", ["-NoProfile", "-Command", ps], { encoding: "utf8", timeout: 30000 });
  } catch (e) {
    return String(e.message ?? e);
  }
}

function clearSimData() {
  for (const base of [process.env.APPDATA, process.env.LOCALAPPDATA]) {
    if (!base) continue;
    const dir = join(base, "dev.keymotion.sim");
    if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  }
}

const chosen = SCENARIOS.filter((s) => (only.length ? only.includes(s.name) : set === "full" || s.short));
if (!chosen.length) {
  console.error(`e2e: no scenario matches (available: ${SCENARIOS.map((s) => s.name).join(", ")})`);
  process.exit(2);
}

if (chosen.some((s) => !s.browser) && !existsSync(exe)) {
  console.error(`e2e: ${exe} not found. Build it with: pnpm --dir app tauri build --debug --no-bundle --features sim`);
  process.exit(2);
}

/** The interface on its dev server. The cache is the scenario's own, so
 *  another dev server's stays as it is. */
async function serve(cacheDir) {
  const root = fileURLToPath(new URL("../../app/", import.meta.url));
  const { createServer } = await import(pathToFileURL(createRequire(join(root, "package.json")).resolve("vite")).href);
  const port = PORT + 500;
  const server = await createServer({ root, configFile: join(root, "vite.config.ts"), cacheDir, logLevel: "error", server: { port } });
  await server.listen();
  return { url: `http://127.0.0.1:${port}/`, close: () => server.close() };
}

function edge() {
  const found = [process.env["ProgramFiles(x86)"], process.env.ProgramFiles, process.env.LOCALAPPDATA]
    .filter(Boolean)
    .map((dir) => join(dir, "Microsoft", "Edge", "Application", "msedge.exe"))
    .find((p) => existsSync(p));
  if (!found) throw new Error("Microsoft Edge not found");
  return found;
}

/** Whether anything still answers on `port`. */
async function answers(port) {
  try {
    await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(1000) });
    return true;
  } catch {
    return false;
  }
}

const results = [];
for (const [index, s] of chosen.entries()) {
  PORT = BASE_PORT + index;
  if (await answers(PORT)) throw new Error(`port ${PORT} is already in use; pass --port with a free base`);
  // A scenario that checks a first start (the inbox) always starts clean.
  if ((fresh || s.fresh) && !s.browser) clearSimData();
  const home = mkdtempSync(join(tmpdir(), `keymotion-e2e-${s.name}-`));
  const env = {
    ...process.env,
    KEYMOTION_SIM: s.sim,
    KEYMOTION_CLI_TEST_HOME: home,
    // The simulator passes it to WebView2 itself (sim.rs): WebView2 ignored
    // WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS on the CI runner.
    KEYMOTION_SIM_CDP_PORT: String(PORT),
    // Reports and survey answers go to the staging Worker, never the real one.
    KEYMOTION_API: STAGING,
    RUST_LOG: process.env.RUST_LOG ?? "keymotion=debug",
    ...(s.env ?? {}),
  };
  // Never both missing: the app only runs simulated with both (sim isolation).
  if (!s.browser && (!env.KEYMOTION_SIM || !env.KEYMOTION_CLI_TEST_HOME)) throw new Error("simulator isolation missing");
  const log = join(logs, `${s.name}.log`);
  const out = [];
  const server = s.browser ? await serve(join(home, "vite")) : null;
  const child = server
    ? spawn(edge(), ["--headless=new", `--remote-debugging-port=${PORT}`, `--user-data-dir=${join(home, "edge")}`, "--no-first-run", "--window-size=1280,1400", server.url + s.browser], { stdio: ["ignore", "pipe", "pipe"] })
    : spawn(exe, [], { env, stdio: ["ignore", "pipe", "pipe"], windowsHide: false });
  child.stdout.on("data", (d) => out.push(d));
  child.stderr.on("data", (d) => out.push(d));
  const started = Date.now();
  let cdp;
  const steps = [];
  let failed = null;
  try {
    cdp = await connect(90000);
    const h = helpers(cdp.page);
    await h.until(`document.readyState === "complete" && !!document.querySelector("main, [data-overview], h1")`, "the window to load", 60000);
    const check = (ok, what) => {
      steps.push(`${ok ? "ok  " : "FAIL"} ${what}`);
      if (!ok) throw new Error(what);
    };
    await s.run({ ...h, page: cdp.page, check, cli: cliOf(h.invoke), log: () => Buffer.concat(out).toString("utf8") });
  } catch (e) {
    failed = String(e.message ?? e);
    if (!cdp) writeFileSync(join(logs, `${s.name}.diag.txt`), diagnose());
    try {
      await cdp?.shot(join(logs, `${s.name}.png`));
    } catch {
      // No window to capture.
    }
  } finally {
    cdp?.close();
    kill(child);
    await server?.close();
    // The app is single-instance: the next one must not start while this
    // one is still closing.
    for (let i = 0; i < 40 && (child.exitCode === null || (await answers(PORT))); i++) await sleep(250);
    writeFileSync(log, Buffer.concat(out));
    // Edge lets go of its profile a moment after it closed.
    rmSync(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  }
  const secs = ((Date.now() - started) / 1000).toFixed(1);
  results.push({ name: s.name, failed, steps, secs });
  console.log(`\n${failed ? "FAIL" : "PASS"} ${s.name} (${secs} s)`);
  for (const step of steps) console.log(`  ${step}`);
  if (failed) console.log(`  -> ${failed}\n  log: ${log}`);
}

const bad = results.filter((r) => r.failed);
console.log(`\ne2e: ${results.length - bad.length}/${results.length} scenarios passed`);
process.exit(bad.length ? 1 : 0);
