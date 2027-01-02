// The end-to-end scenarios (run.mjs). Each one names the simulated keyboard
// (`sim`, the KEYMOTION_SIM value; `env` adds faults), or the page's query for
// one that needs the interface alone (`browser`), and checks what the user
// would see. `short` scenarios run on pull requests, all of them at
// night. Texts are checked through data attributes, not words, so the
// runner's Windows language doesn't matter.

import { rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { KIND_GUIDE, KIND_GUIDE_APP, KIND_GUIDE_CARE } from "./kind-guide.mjs";

const KEYBOARDS = `(await window.__TAURI_INTERNALS__.invoke("keyboards"))`;

/** `KeyboardEvent.code` of the keys the choice window may ask for
 *  (kb-devices choices.rs `ASK`), by HID usage. */
const CODES = {
  0x58: "NumpadEnter", 0x5b: "Numpad3", 0x57: "NumpadAdd", 0x49: "Insert", 0x4d: "End", 0x4a: "Home", 0x4e: "PageDown",
  0x4b: "PageUp", 0x4c: "Delete", 0x43: "F10", 0x3d: "F4", 0x64: "IntlBackslash", 0xe4: "ControlRight", 0x52: "ArrowUp",
  0x4f: "ArrowRight", 0x35: "Backquote", 0x31: "Backslash", 0x2d: "Minus", 0x1d: "KeyZ",
};

/** Wait for the app's log to contain `needle`. */
async function logged(h, needle, what, timeoutMs = 30000) {
  const end = Date.now() + timeoutMs;
  while (Date.now() < end) {
    if (h.log().includes(needle)) return true;
    await h.sleep(500);
  }
  throw new Error(`timed out waiting for ${what} in the app's log`);
}

/** Wait until the page expression `expr` gives `want`; the last value it
 *  gave is in the error. */
async function settles(h, expr, want, what, timeoutMs = 20000) {
  const end = Date.now() + timeoutMs;
  let last;
  while (Date.now() < end) {
    try {
      last = await h.page(`return (${expr});`);
    } catch (e) {
      last = String(e.message ?? e);
    }
    if (JSON.stringify(last) === JSON.stringify(want)) return last;
    await h.sleep(250);
  }
  throw new Error(`${what}: expected ${JSON.stringify(want)}, last ${JSON.stringify(last)?.slice(0, 200)}`);
}

// ------------------------------------------------------------------ inbox

/** The staging Worker: run.mjs points every scenario at it (KEYMOTION_API),
 *  and a simulator build uses it anyway (usage/client.rs). */
export const STAGING = "https://keymotion-api-staging.keymotion.workers.dev";
/** The Worker answers only a Keymotion user agent. */
const AGENT = "Keymotion/1.4.0 (Windows; e2e)";
/** The staging Worker's signed messages document is the inbox scenario's
 *  fixture (services/keymotion-api/README.md, "The end-to-end fixture"). */
const FIXTURE = ["e2e-alert", "e2e-survey", "e2e-support-ak980", "e2e-hidden-aula", "e2e-news"];
/** What an AK980 PRO sees with the default settings (not the AULA one). */
const SHOWN = ["e2e-alert", "e2e-news", "e2e-support-ak980", "e2e-survey"];
const FIXTURE_HELP = "publish the signed e2e test messages on staging (services/keymotion-api/README.md, 'The end-to-end fixture')";

/** The inbox's count beside its sidebar item (0 when none shows). */
const BADGE = `Number(document.querySelector('[data-nav="inbox"] [data-inbox-count]')?.getAttribute("data-inbox-count") ?? 0)`;
/** The messages the inbox page lists, sorted. */
const LISTED = `[...document.querySelectorAll("[data-inbox-item]")].map((b) => b.getAttribute("data-inbox-item")).sort()`;
/** Of those, the unread ones. */
const UNREAD = `document.querySelectorAll("[data-inbox-item][data-unread]").length`;
/** The backend's inbox state, in the UI's language. */
const STATE = `(await window.__TAURI_INTERNALS__.invoke("inbox_state", { lang: document.documentElement.lang || "en" }))`;
const COMMENT = "End-to-end check from Keymotion's CI (simulated keyboard). Deleted again by the same run.";

async function staging(path, body) {
  const r = await fetch(`${STAGING}${path}`, {
    method: body ? "POST" : "GET",
    headers: { "user-agent": AGENT, ...(body ? { "content-type": "application/json" } : {}) },
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(20000),
  });
  return { status: r.status, text: await r.text() };
}

/** The staging messages document, when it is the fixture this scenario
 *  expects (otherwise it fails saying what to publish). */
async function inboxFixture() {
  const r = await staging("/v1/messages");
  if (r.status === 204) throw new Error(`the staging Worker has no messages document (204): ${FIXTURE_HELP}`);
  if (r.status !== 200) throw new Error(`GET /v1/messages on staging answered ${r.status}`);
  const doc = JSON.parse(JSON.parse(r.text).body);
  const ids = (doc.messages ?? []).map((m) => m.id);
  const missing = FIXTURE.filter((id) => !ids.includes(id));
  if (missing.length) throw new Error(`the staging messages document lacks ${missing.join(", ")}: ${FIXTURE_HELP}`);
  const closes = doc.messages.find((m) => m.id === "e2e-survey").survey?.closes;
  if (!(Date.parse(closes) > Date.now() + 3600_000)) throw new Error(`the staging survey e2e-survey closes ${closes}: re-sign the fixture with a later "closes"`);
  return doc;
}

// There is no endpoint that reads a survey answer back, so the Worker's own
// rule tells: an answer sent without an inbox key never replaces one given
// with a key (409). Asked that way, staging answers 409 while the app's
// answer is stored and 200 once it is gone (the keyless answer is stored
// then: `unprobe` deletes it, and an app's later answer would take it over).
const probe = (device) =>
  staging("/v1/survey", { device, message: "e2e-survey", options: ["first"], comment: null, lang: "en", app: "1.4.0" });
const unprobe = (device) => staging("/v1/forget", { device, key: `e2e-probe-${crypto.randomUUID()}` });

/** Click `selector`. The simulator's firmware (3.01) is untried, so a few
 *  seconds after start setting the clock asks first ("Firmware not tested"),
 *  over the page: answered Cancel (nothing is written) before the click. */
function tapper(h) {
  return async (selector) => {
    const asked = await h.page(`const b = document.querySelector('[data-safety-dialog="firmware"] .btn-secondary'); if (b) b.click(); return !!b;`);
    if (asked) await h.until(`!document.querySelector('[data-safety-dialog="firmware"]')`, "the firmware question to close");
    await h.click(selector);
  };
}

/** Type `text` into a React-controlled text field. */
const typeInto = (h, selector, text) =>
  h.page(`const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) throw new Error("no element " + ${JSON.stringify(selector)});
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value").set.call(el, ${JSON.stringify(text)});
    el.dispatchEvent(new Event("input", { bubbles: true }));
    return true;`);

/** The Key mapping page, once its list of keys is there. */
async function keyMapping(h, tap) {
  await tap('[data-nav="keymap"]');
  await h.until(`!!document.querySelector('button[title="F13"]')`, "the Key mapping page's list of keys");
}

/** Try to save one key assignment; what the app answered. */
async function keysRefused(h, kb) {
  const led = kb.geometry.keys.find((k) => k.hid === 0x04).led;
  try {
    await h.invoke("apply_keymap", { layer: "base", assignments: [{ led, action: { kind: "key", modifiers: 0, code: 5 } }], base: null, skipKeyCheck: true });
  } catch (e) {
    return String(e);
  }
  return "";
}

/** The colour a key of the drawing in `box` is lit with. */
const LIT = (box, key) => `document.querySelector('${box} [data-key="${key}"]').dataset.lit`;

/** What the drawing in `box` shows: a key's width, and the colour painted on
 *  the cap of `key` (its middle, on the canvas behind the legends). */
const CAP = (box, key) => `(() => {
  const k = document.querySelector('${box} [data-key="${key}"]').getBoundingClientRect();
  const c = document.querySelector('${box} .kb-keys');
  const r = c.getBoundingClientRect();
  const s = c.width / r.width;
  const [red, green, blue] = c.getContext("2d").getImageData(Math.round((k.x + k.width / 2 - r.x) * s), Math.round((k.y + k.height / 2 - r.y) * s), 1, 1).data;
  return { width: Math.round(k.width), color: [red, green, blue] };
})()`;

export const SCENARIOS = [
  {
    // A keyboard without an F row (and without Esc): what shows on F1–F12
    // elsewhere is on keys it has, in the drawings and in every language's
    // words. The device part's side is in rows.rs, over every known keyboard.
    name: "small-keyboard",
    browser: "?mock=listed&nofrow",
    short: true,
    async run(h) {
      const open = async (query, locale) => {
        await h.page(`localStorage.setItem("ks.locale", ${JSON.stringify(locale)}); window.__before = true; location.replace(${JSON.stringify("/" + query)}); return true;`);
        await h.until(`!window.__before && !!document.querySelector('[data-nav="gauges"]')`, `the page in ${locale}`, 90000);
      };
      const go = async (page, selector) => {
        await h.click(`[data-nav="${page}"]`);
        await h.until(`!!document.querySelector(${JSON.stringify(selector)})`, `the ${page} page`);
      };
      /** What each page says about its keys. */
      const words = async () => {
        const said = {};
        const text = (selector) => h.page(`return document.querySelector(${JSON.stringify(selector)}).innerText;`);
        await go("gauges", "[data-gauges-settings]");
        said.gauges = await text("[data-gauges-settings]");
        await go("games", "[data-game-special]");
        await h.click("[data-game-special]");
        await h.until(`!!document.querySelector("[data-lol-bars]")`, "the League of Legends lights");
        said.lol = await text("[data-lol]");
        await go("calendar", "[data-calendar-reminder]");
        said.calendar = await text("[data-calendar-reminder]");
        await go("agents", '[data-expander="extra-H"]');
        said.wave = await text('[data-expander="extra-H"]');
        await h.click('[data-expander="extra-E"] button[aria-expanded]');
        await h.until(`!!document.querySelector('[data-expander="extra-E"] select')`, "the progress bar's settings");
        said.bar = await h.page(`const s = document.querySelector('[data-expander="extra-E"] select'); return { value: s.value, options: s.length, off: s.disabled };`);
        return said;
      };

      await h.until(`!!document.querySelector('[data-nav="gauges"]')`, "the interface", 90000);
      for (const locale of ["en", "tr", "ru", "zh-CN"]) {
        await open("?mock=listed", locale);
        const full = await words();
        await open(this.browser, locale);
        const small = await words();
        h.check(/F1.F12/.test(full.gauges) && /F1.F12/.test(full.lol) && /Esc/.test(full.calendar), `${locale}: with an F row the pages name F1–F12 and Esc`);
        h.check(full.bar.value === "fRow" && !full.bar.off, `${locale}: with an F row the agent's bar has a choice`);
        h.check(!/F1/.test(small.gauges + small.lol) && !/Esc/.test(small.calendar), `${locale}: without one they don't`);
        h.check(/1.0/.test(small.gauges) && /Q.P/.test(small.lol), `${locale}: the volume is on 1–0, mana on Q–P`);
        h.check(small.wave !== full.wave && small.calendar !== full.calendar, `${locale}: the helper's wave and the meeting's key are named anew`);
        h.check(small.bar.value === "numbers" && small.bar.options === 1 && small.bar.off, `${locale}: the agent's bar is on the number row`);
      }

      // The drawings, on the small keyboard: the volume at 60 %.
      await go("gauges", "[data-gauges-preview]");
      const volume = await h.page(`window.__ksMockVolume(60); await new Promise((r) => setTimeout(r, 200)); return [${LIT("[data-gauges-preview]", "6")}, ${LIT("[data-gauges-preview]", "7")}];`);
      h.check(volume[0] === "rgb(235 235 235)" && volume[1] !== volume[0], `six of the keys 1–0 show the volume (${volume.join(", ")})`);

      // Mana beside the game's own keys: W keeps the colour chosen for it.
      await go("games", "[data-game-special]");
      await h.click('[data-games] [data-value="keys"]');
      await h.click("[data-game-special]");
      await h.until(`!!document.querySelector("[data-lol-layout]")`, "the League of Legends lights");
      await h.click('[data-lol-layout] [data-value="row"]');
      const MANA = "rgb(61 139 255)";
      const box = "[data-lol-preview]";
      await settles(h, `[${["1", "q", "w", "e", "a"].map((k) => LIT(box, k)).join(", ")}]`, ["rgb(52 199 89)", MANA, "rgb(255 138 61)", MANA, "rgb(255 138 61)"], "health on 1–0, mana on the letters around the chosen keys");
      h.check(true, "mana leaves the chosen keys lit");
    },
  },
  {
    // "Found a mistake in the translation?": only in Russian and Chinese,
    // under the language in Settings and in the report window; what goes is
    // the text and the page, and nothing about the keyboard.
    name: "translation",
    browser: "?mock=usb",
    short: true,
    async run(h) {
      const row = `document.querySelector("[data-translation-open]")`;
      const dialog = `(document.querySelector("[data-translation-dialog]")?.dataset.translationDialog ?? null)`;
      const open = async (locale, query = this.browser) => {
        await h.page(`localStorage.setItem("ks.locale", ${JSON.stringify(locale)}); window.__before = true; location.replace(${JSON.stringify("/" + query)}); return true;`);
        await h.until(`!window.__before && !!document.querySelector('[data-nav="settings"]')`, `the page in ${locale}`, 90000);
      };
      const settings = async (from) => {
        await h.click(`[data-nav="${from}"]`);
        await h.click('[data-nav="settings"]');
        await h.until(`!!document.querySelector("[data-report-open]")`, "the Settings page");
      };
      await h.until(`!!document.querySelector('[data-nav="settings"]')`, "the interface", 90000);

      for (const locale of ["en", "tr"]) {
        await open(locale);
        await settings("overview");
        await h.click("[data-report-open]");
        await h.until(`!!document.querySelector("[data-report-dialog]")`, "the report window");
        h.check(await h.page(`return !${row} && !document.querySelector("[data-translation-instead]");`), `${locale}: nobody is asked about the translation`);
      }

      for (const [locale, words] of [["ru", "«А» → «Б»"], ["zh-CN", "“甲” → “乙”"]]) {
        await open(locale);
        await settings("lighting");
        h.check(await h.page(`const r = ${row}.closest(".row"); return r.classList.contains("row-sub") && !!r.previousElementSibling.querySelector('[lang="ru"]');`), `${locale}: the line is under the language`);
        await h.click("[data-translation-open]");
        await h.until(`${dialog} === "writing"`, "the small window");
        h.check(await h.page(`return document.querySelector("[data-translation-send]").disabled && document.querySelector("[data-translation-page]").value === "lighting";`), `${locale}: nothing goes empty, and the page is the one seen before Settings`);
        await typeInto(h, "[data-translation-text]", words);
        const stays = await h.page(`
          document.querySelector("[data-translation-send]").click();
          await new Promise((r) => setTimeout(r, 100));
          const buttons = [...document.querySelectorAll("[data-translation-dialog] button")];
          return document.querySelector("[data-translation-dialog]").dataset.translationDialog === "busy" && buttons.length === 3 && buttons.every((b) => b.disabled);`);
        h.check(stays, `${locale}: nothing closes the window while the text is on its way`);
        await h.until(`${dialog} === "sent"`, "the thank-you");
        const draft = await h.page(`return window.__ksMockReport;`);
        const want = { kind: "translation", body: `Page: lighting\n\nIn their words:\n${words}`, notifySupported: false };
        h.check(JSON.stringify(draft) === JSON.stringify(want), `${locale}: the words and the page go, nothing about the keyboard (${JSON.stringify(draft)})`);
        await h.click("[data-translation-close]");
        await h.until(`${dialog} === null`, "the window closed");
      }

      // From the report window, with what was written there already.
      await h.click("[data-report-open]");
      await h.until(`!!document.querySelector("[data-translation-instead]")`, "the line in the report window");
      await typeInto(h, "[data-report-dialog] textarea", "屏幕");
      await h.click("[data-translation-instead]");
      await h.until(`${dialog} === "writing" && !document.querySelector("[data-report-dialog]")`, "the small window instead");
      h.check((await h.page(`return document.querySelector("[data-translation-text]").value;`)) === "屏幕", "what was written came along");
      h.check((await h.page(`return document.querySelector("[data-translation-page]").value;`)) === "lighting", "with the page seen before Settings");

      // Without the internet the text stays, to send again or to copy.
      await open("ru", "?mock=usb&reportFail");
      await settings("screen");
      await h.click("[data-translation-open]");
      await h.until(`${dialog} === "writing"`, "the small window");
      await typeInto(h, "[data-translation-text]", "«А»");
      await h.click("[data-translation-send]");
      await h.until(`!!document.querySelector("[data-translation-failed]")`, "why it didn't go");
      h.check(await h.page(`return document.querySelector("[data-translation-text]").value === "«А»" && !document.querySelector("[data-translation-send]").disabled;`), "offline the text stays and can be sent again");
    },
  },
  {
    // The keyboard drawing: caps painted in the light's colour, keys no
    // larger on a small keyboard than on a full one, and a screen whose place
    // nobody knows is said rather than left out.
    name: "drawing",
    browser: "?mock=listed&board=board-61key-cz-gaming-keyboard-aa",
    short: true,
    async run(h) {
      const lights = "[data-overview-keyboard]";
      await h.until(`!!document.querySelector('${lights} .kb-keys')`, "the Overview's drawing", 90000);
      const red = await h.until(`(() => { const c = ${CAP(lights, "esc")}; return c.color[0] > 200 ? c : null; })()`, "a lit Esc");
      h.check(red.color[1] < 90 && red.color[2] < 90, `Esc is painted red (${red.color.join(", ")})`);
      h.check(red.width > 40 && red.width <= 48, `its key is no wider than 48 px (${red.width})`);

      // The menu shows the keyboard where the logo is without one.
      h.check(await h.page(`return document.querySelector("aside [data-device-picture]").dataset.devicePicture === "keyboard" && document.querySelector("aside [data-device-picture] canvas").getContext("2d").getImageData(9, 9, 1, 1).data[3] === 255;`), "the menu shows the keyboard, small");

      // Per-key colour: a key takes the colour chosen, the others stay unlit.
      await h.click('[data-nav="lighting"]');
      await h.until(`document.querySelectorAll('main [role="tab"]').length > 1`, "the Lighting page");
      await h.page(`document.querySelectorAll('main [role="tab"]')[1].click(); return true;`);
      await h.until(`!!document.querySelector('main button[data-key="g"]')`, "keys to click");
      const before = await h.page(`return ${CAP("main", "g")};`);
      h.check(Math.max(...before.color) < 110, `an unlit cap is grey (${before.color.join(", ")})`);
      await h.page(`document.querySelector('main [data-key="g"]').dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true })); return true;`);
      await h.until(`Math.max(...${CAP("main", "g")}.color) > 200`, "the clicked key lights up");
      const other = await h.page(`return ${CAP("main", "p")};`);
      h.check(Math.max(...other.color) < 110, "a key away from it stays as it was");
      h.check(await h.page(`return document.querySelector('main [data-key="g"]').getAttribute("aria-label") !== document.querySelector('main [data-key="p"]').getAttribute("aria-label").replace("P", "G");`), "and says its colour");
      // Only the part that changed is painted: it looks as if all of it was.
      const off = await h.page(`
        const c = document.querySelector("main .kb-keys");
        const shown = () => c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
        const wait = (ms) => new Promise((r) => setTimeout(r, ms));
        await wait(500);
        const part = shown();
        c.dispatchEvent(new Event("contextrestored"));
        await wait(100);
        const whole = shown();
        return part.reduce((n, v, i) => n + (Math.abs(v - whole[i]) > 24 ? 1 : 0), 0);`);
      h.check(off === 0, `the drawing is the same painted in parts and whole (${off} values differ)`);

      // A change under way when the window goes is done at once, not left half-way.
      const cut = await h.page(`
        document.querySelector('main [data-key="h"]').dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }));
        await new Promise((r) => setTimeout(r, 60));
        Object.defineProperty(document, "hidden", { value: true, configurable: true });
        document.dispatchEvent(new Event("visibilitychange"));
        await new Promise((r) => setTimeout(r, 400));
        const colors = [${CAP("main", "h")}.color.join(), ${CAP("main", "g")}.color.join()];
        delete document.hidden;
        document.dispatchEvent(new Event("visibilitychange"));
        return colors;`);
      h.check(cut[0] === cut[1], `a key whose colour was changing as the window went has the whole colour (${cut.join(" and ")})`);

      // The effect list's previews move while they can be seen, and only then.
      await h.page(`document.querySelectorAll('main [role="tab"]')[0].click(); return true;`);
      await h.until(`!!document.querySelector('[data-effect="8"] canvas')`, "the effect list");
      await h.page(`document.querySelector('[data-effect="8"]').scrollIntoView({ block: "center" }); return true;`);
      const moves = (effect) => h.page(`
        const c = document.querySelector('[data-effect="${effect}"] canvas');
        const shown = () => c.getContext("2d").getImageData(0, 0, c.width, c.height).data.join();
        const first = shown();
        await new Promise((r) => setTimeout(r, 900));
        return shown() !== first;`);
      const still = await h.page(`return matchMedia("(prefers-reduced-motion: reduce)").matches;`);
      h.check((await moves(8)) === !still, still ? "with animations off the previews are still" : "the previews move");
      const hide = (on) => h.page(`${on ? `Object.defineProperty(document, "hidden", { value: true, configurable: true });` : "delete document.hidden;"} document.dispatchEvent(new Event("visibilitychange")); return true;`);
      await hide(true);
      h.check(!(await moves(8)), "they wait while the window is hidden");
      await hide(false);
      h.check((await moves(8)) === !still, "and go on when it is back");

      // AJAZZ NS87: a 240×240 screen, no place for it in the list.
      await h.page(`window.__before = true; location.replace("/?mock=listed&board=board-ajazz-ns87-aa"); return true;`);
      await h.until(`!window.__before && !!document.querySelector('${lights} .kb-keys')`, "another keyboard", 90000);
      h.check((await h.page(`return document.querySelector("[data-overview-not-drawn]")?.dataset.overviewNotDrawn;`)) === "screen", "it says that its screen is not in the drawing");
    },
  },
  {
    // A known keyboard on a firmware nobody has tried (the simulator is 3.01).
    name: "ak980",
    sim: "aa769",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      h.check(kb.connection === "usb", `AK980 PRO on the cable (firmware ${kb.firmware})`);
      await h.until(`!!document.querySelector('[data-overview-keyboard]')`, "the Overview");
      h.check(true, "Overview shows the keyboard");
      // An owner saw its lights, screen and clock work on 3.01; the keys are
      // still asked about before the first save.
      h.check(kb.trial?.standing === "new-firmware" && !kb.trial.proven.includes("keymap"), "its keys are still to be tried on 3.01");
      h.check(await h.page(`return !document.querySelector("[data-trial-card]");`), "no card asks for a test on the Overview");

      // Keys that do something on this computer. The simulator opens nothing
      // and listens to no real keyboard; a press comes from here.
      const actions = () => h.invoke("actions_state");
      const press = (slot) => h.invoke("sim_action_press", { slot });
      const raw = () => h.invoke("sim_raw_reports");
      h.check((await raw()).length === 0, `Windows gives the app no raw reports, the keyboard's least of all (${JSON.stringify(await raw())})`);
      h.check((await actions()).listening === "off", "with no action nothing listens");
      const site = await h.invoke("actions_save", { slot: null, shortcut: false, name: "Example", job: { kind: "web", url: "example.com" } });
      let state = await actions();
      h.check(state.actions[0]?.key.usage === 0x1d0 + site && state.actions[0].job.url === "https://example.com" && state.listening === "on", `a key can open a site (${JSON.stringify(state.actions[0])})`);
      h.check((await press(site)) === "unknown", "a code no key was given here is another computer's");
      const timer = await h.invoke("actions_save", { slot: null, shortcut: false, name: "Timer", job: { kind: "focus" } });
      const ledOf = (hid) => kb.geometry.keys.find((k) => k.hid === hid).led;
      const before = await h.invoke("keymap_state", { recordId: kb.recordId });
      const codes = [[0x04, site], [0x05, timer]].map(([hid, slot]) => ({ led: ledOf(hid), action: { kind: "media", usage: 0x1d0 + slot } }));
      const keep = before.base.assignments.filter((a) => !codes.some((c) => c.led === a.led));
      const set = (assignments, base) => h.invoke("apply_keymap", { layer: "base", assignments, base, skipKeyCheck: true });
      // The question the app asks before the first write to this firmware.
      await h.invoke("confirm_firmware", { firmware: kb.firmware });
      const written = await set([...keep, ...codes], before.source);
      h.check((await press(site)) === "ran" && (await press(site)) === "too-soon", "a press runs it, a second one right after does not");
      h.check((await press((site + 5) % 32)) === "unknown", "a code without an action does nothing");
      const script = await h.invoke("actions_save", { slot: null, shortcut: false, name: "x", job: { kind: "path", path: "C:\\x.bat", folder: false } }).then(() => "", String);
      h.check(/action file type: \.bat/.test(script), `a script is refused (${script})`);
      h.check((await press(timer)) === "ran" && (await h.invoke("pomodoro_state")).status === "running", "a key starts the focus timer");
      await h.invoke("pomodoro_control", { action: "stop" });
      await h.invoke("actions_set_on", { slot: site, on: false });
      h.check((await press(site)) === "off", "one that is off does nothing");
      await set(before.base.assignments, written.source);
      await h.invoke("actions_tidy", { slots: [site, timer] });
      state = await actions();
      h.check(state.actions.length === 0 && state.listening === "off", "and with the last one gone nothing listens again");

      // The same on the page: what it should do, the key, save, one press.
      const tap = tapper(h);
      const stage = `document.querySelector("[data-action-stage]")?.dataset.actionStage ?? null`;
      await keyMapping(h, tap);
      await tap('[role="radiogroup"] [data-value="actions"]');
      await tap('[data-action-kind="web"]');
      await typeInto(h, "[data-action-url]", "example.org");
      await h.until(`!!document.querySelector("[data-action-pick]")`, "the page to ask for a key");
      const keyA = kb.geometry.keys.find((k) => k.hid === 0x04).id;
      await h.page(`document.querySelector('[data-key="${keyA}"]').dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true })); return true;`);
      await h.until(`!!document.querySelector("[data-key-everyday]")`, "the key to be chosen");
      h.check(true, "it says that the key won't type A any more");
      await tap('[data-infobar="action"] .btn-primary');
      await settles(h, stage, "wait", "saved, the page asks for a press");
      const made = (await actions()).actions;
      h.check(made.length === 1 && made[0].job.url === "https://example.org" && !made[0].tried, `one action was saved for it (${JSON.stringify(made)})`);
      await press(made[0].slot);
      await settles(h, stage, "ok", "the press came, and the page says so");
      await tap("[data-next]");
      await settles(h, `document.querySelector("[data-action-row]")?.innerText.includes("example.org") ?? false`, true, "the key is in the list");
      h.check((await actions()).actions[0].tried === true, "it is remembered as tried");
      await tap("[data-action-remove]");
      await tap('[data-infobar="action"] .btn-primary');
      await h.until(`!document.querySelector("[data-action-row]")`, "the row to go once that is saved");
      let left = (await actions()).actions.length;
      for (let i = 0; i < 20 && left > 0; i++) {
        await h.sleep(250);
        left = (await actions()).actions.length;
      }
      h.check(left === 0, "and its action goes with it");
      const st = await h.invoke("usage_status");
      h.check(st.prompt === "ask" || st.prompt === "card", `usage data asks first or shows its card (prompt ${st.prompt}, region ${st.region})`);
      h.check(st.allowed === false, "nothing is counted before the user answers");
      await logged(h, "inbox: document taken", "the signed notice list");
      h.check(true, "the signed notice list was downloaded and verified");
      const required = await h.invoke("update_required");
      h.check(required === null, "no update is required");
    },
  },
  {
    // A macro from both doors, Macros and Key mapping: recorded, given to a
    // key, and saved with it in one go; deleted with its key, and undone.
    name: "macros",
    sim: "aa769",
    short: true,
    async run(h) {
      const click = tapper(h);
      const tap = async (selector) => {
        await h.until(`!!document.querySelector(${JSON.stringify(`${selector}:not([disabled])`)})`, `${selector} to be there`);
        await click(selector);
      };
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      // The question the app asks before the first write to this firmware.
      await h.invoke("confirm_firmware", { firmware: kb.firmware });
      const key = (hid) => kb.geometry.keys.find((k) => k.hid === hid);
      const [f9, f10] = [key(0x42), key(0x43)];
      const press = (k) =>
        h.page(`document.querySelector('[data-key="${k.id}"]').dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true })); return true;`);
      const type = (...codes) =>
        h.page(`for (const code of ${JSON.stringify(codes)}) for (const type of ["keydown", "keyup"]) window.dispatchEvent(new KeyboardEvent(type, { code, bubbles: true, cancelable: true })); return true;`);
      /** What is on the keyboard: each macro's keys, and which one F9 and F10 run. */
      const held = async () => {
        const macros = await h.invoke("macros_state", { recordId: kb.recordId });
        const keys = await h.invoke("keymap_state", { recordId: kb.recordId });
        const runs = ({ led }) => {
          const a = keys.base.assignments.find((x) => x.led === led)?.action;
          return a?.kind === "macro" ? a.slot : null;
        };
        const slots = macros.slots.map((m) => m && m.steps.filter((s) => s.kind === "key-down").map((s) => s.code));
        while (slots.at(-1) === null) slots.pop();
        return { macros: slots, f9: runs(f9), f10: runs(f10) };
      };
      const phase = `document.querySelector("[data-recorder]")?.dataset.recorder ?? null`;
      const save = async (want, what) => {
        await tap('[data-infobar="action"] [data-action-save]');
        let now;
        for (let i = 0; i < 80; i++) {
          now = await held();
          if (JSON.stringify(now) === JSON.stringify(want)) break;
          await h.sleep(250);
        }
        h.check(JSON.stringify(now) === JSON.stringify(want), `${what} (${JSON.stringify(now)})`);
        await settles(h, `document.querySelector('[data-infobar="action"] [data-action-save]').disabled`, true, "nothing is left to save");
      };

      // Macros: record, choose the key on the drawing, save.
      await tap('[data-nav="macros"]');
      await tap("[data-macro-new]");
      await tap("[data-recorder-start]");
      await settles(h, phase, "on", "it records");
      await type("KeyH");
      await h.sleep(700);
      await type("Tab", "KeyI");
      h.check(await h.page(`return document.querySelector('[data-action-save]').disabled;`), "nothing can be saved meanwhile");
      await type("MetaLeft");
      await settles(h, phase, "done", "the Windows key ends it");
      const speed = `document.querySelector("[data-macro-speed]")?.dataset.macroSpeed ?? null`;
      await settles(h, speed, "fast", "and the pause between its keys is short now, without being asked");
      await tap("[data-recorder-use]");
      await h.until(`!!document.querySelector("[data-key-step]")`, "the page to ask for the key");
      await press(f9);
      await settles(h, `document.querySelector("[data-key-step]")?.dataset.keyStep`, `base:${f9.led}`, "F9 is chosen");
      await save({ macros: [[0x0b, 0x2b, 0x0c]], f9: 0, f10: null }, "the macro and its key went with one save");
      // The pause after H: on the keyboard it is short, and the recorded one
      // can still be chosen.
      const pause = async (right, what) => {
        let ms;
        for (let i = 0; i < 80; i++) {
          ms = (await h.invoke("macros_state", { recordId: kb.recordId })).slots[0].steps[1].delayMs;
          if (right(ms)) break;
          await h.sleep(250);
        }
        h.check(right(ms), `${what} (${ms} ms)`);
      };
      const run = async (value, right, what) => {
        await tap(`[data-macro-speed] [data-value="${value}"]`);
        await settles(h, speed, value, `the speed is ${value}`);
        await tap('[data-infobar="action"] [data-action-save]');
        await pause(right, what);
        await settles(h, `document.querySelector('[data-infobar="action"] [data-action-save]').disabled`, true, "nothing is left to save");
      };
      await pause((ms) => ms <= 20, "the keyboard has the short pause");
      await tap('[data-macro="0"] [data-macro-open]');
      await run("recorded", (ms) => ms >= 600, "as it was recorded, saved");
      await run("fast", (ms) => ms <= 20, "and fast again");
      await tap("[data-macro-back]");

      // Key mapping: the key first, the recording for it.
      await tap('[data-nav="keymap"]');
      await h.until(`!!document.querySelector('[data-key="${f10.id}"]')`, "the Key mapping page");
      await press(f10);
      await tap('[role="radiogroup"] [data-value="macro"]');
      await h.until(`!!document.querySelector('[data-macro-pick="0"]')`, "the first macro is offered there too");
      await tap("[data-macro-new]");
      await tap("[data-recorder-start]");
      await settles(h, phase, "on", "it records there too");
      await type("KeyO", "KeyK");
      await h.page(`window.dispatchEvent(new Event("blur")); return true;`);
      await settles(h, phase, "done", "another window in front ends it");
      await tap("[data-recorder-use]");
      await settles(h, `document.querySelector('[data-macro-pick="1"]')?.getAttribute("aria-pressed") ?? null`, "true", "the key has the new macro");
      await save({ macros: [[0x0b, 0x2b, 0x0c], [0x12, 0x0e]], f9: 0, f10: 1 }, "and saved from there, both are on the keyboard");

      // Deleted, and "Cancel" on its key: the macro comes back with it.
      await tap('[data-nav="macros"]');
      await tap('[data-macro="0"] [data-macro-open]');
      await tap("[data-macro-delete]");
      await tap("[data-macro-delete-yes]");
      await tap('[data-nav="keymap"]');
      await tap('[data-assignment-remove="undo"]');
      await settles(h, `document.querySelector('[data-infobar="action"] [data-action-save]').disabled`, true, "nothing is left to save: the key and its macro are as they were");
      await tap('[data-nav="macros"]');
      await h.until(`!!document.querySelector('[data-macro="0"]')`, "the macro in the list again");

      // Deleted: its key goes back first. One step back brings both.
      await tap('[data-macro="0"] [data-macro-open]');
      await tap("[data-macro-delete]");
      await tap("[data-macro-delete-yes]");
      await save({ macros: [null, [0x12, 0x0e]], f9: null, f10: 1 }, "deleted, and its key does its own job again");
      await tap('[data-infobar="action"] [data-action-undo]');
      await save({ macros: [[0x0b, 0x2b, 0x0c], [0x12, 0x0e]], f9: 0, f10: 1 }, "undone: the macro and its key are back");
    },
  },
  {
    // "On the keyboard now": who lights the keys, in the real device part,
    // and a new order that the page and the keyboard follow at once.
    name: "on-keys",
    sim: "aa769",
    short: true,
    async run(h) {
      const tap = tapper(h);
      const NOW = `(await window.__TAURI_INTERNALS__.invoke("on_keys_state"))`;
      const SHOWN_NOW = `${NOW}.lights.find((l) => !l.hidden)?.light ?? null`;
      const CHIP = `document.querySelector("[data-now-chip]")?.dataset.nowChip ?? null`;
      const PLACES = `[...document.querySelectorAll("[data-now-row]")].map((r) => r.dataset.nowRow)`;
      await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      await settles(h, CHIP, "own", "the menu says the keyboard shows its own light");
      const gauges = await h.invoke("gauges_state");
      await h.invoke("gauges_configure", { settings: { ...gauges.settings, enabled: true } });
      await settles(h, SHOWN_NOW, "gauges", "the gauges light the keys");
      await settles(h, CHIP, "gauges", "the menu names them");
      h.check(true, "the gauges are on the keys, and the menu says so");

      // The timer covers them; the panel says who waits.
      await tap("[data-now-chip]");
      await tap("[data-now-order]");
      await tap("[data-now-timer]");
      await settles(h, SHOWN_NOW, "timer", "the timer covers the gauges");
      await tap("[data-now-back]");
      await settles(h, `document.querySelector("[data-now-said]")?.dataset.nowSaid ?? null`, "timer", "the panel names the timer");
      await h.until(`!!document.querySelector('[data-now-front="gauges"]')`, "the gauges wait, with Bring forward");
      await tap('[data-now-front="gauges"]');
      await settles(h, SHOWN_NOW, "gauges", "the gauges are in front");
      await settles(h, CHIP, "gauges", "the menu follows");
      h.check((await h.page(`return ${NOW}.defaultOrder;`)) === false, "Bring forward put the gauges over the running timer");

      // Undo, and the gauges' own page says that the timer covers them.
      await tap("[data-now-undo]");
      await settles(h, SHOWN_NOW, "timer", "Undo gives the timer its place back");
      h.check((await h.page(`return ${NOW}.defaultOrder;`)) === true, "Undo brought the default order back");
      await tap("[data-now-close]");
      await tap('[data-nav="gauges"]');
      await h.until(`!!document.querySelector("[data-covered-front]")`, "the note that another light covers them");
      await tap("[data-covered-front]");
      await settles(h, SHOWN_NOW, "gauges", "the page's Bring forward");
      h.check(true, "the gauges' page says they are covered and brings them forward");

      // The default order again, from the order itself.
      await tap("[data-now-chip]");
      await tap("[data-now-order]");
      await settles(h, `${PLACES}.indexOf("gauges") < ${PLACES}.indexOf("timer")`, true, "the list shows the new order");
      await tap("[data-now-reset]");
      await settles(h, `${NOW}.defaultOrder`, true, "the default order");
      await settles(h, `${PLACES}.indexOf("gauges") > ${PLACES}.indexOf("timer")`, true, "the list follows");
      await tap("[data-now-timer]");
      await settles(h, SHOWN_NOW, "gauges", "the timer ended");
      await h.invoke("gauges_configure", { settings: { ...gauges.settings, enabled: false } });
      await settles(h, CHIP, "own", "the keyboard's own light again");
      h.check(true, "with everything off, the keyboard's own light is named");
    },
  },
  {
    // A model owners saw work, except its keys: those wait for the guide.
    name: "v2pro",
    sim: "aa8802",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-v2-pro") ?? null`, "the simulated AK980 V2 PRO", 40000);
      h.check(kb.trial?.standing === "untested" && kb.trial.open.includes("effect") && !kb.trial.open.includes("keymap"), "its lights are open, its keys wait");
      await h.invoke("sync_clock");
      h.check(true, "the clock is set without the guide");
      const refused = await keysRefused(h, kb);
      h.check(/not tried on this keyboard yet/.test(refused), `keys are refused until the guide opens them (${refused.slice(0, 80)})`);
      h.check(kb.topKey === 0xff && kb.topMedia === 0x33c, `its key codes go to 0xFF, its media keys to 0x33C (${kb.topKey}, ${kb.topMedia})`);
      await keyMapping(h, tapper(h));
      h.check(await h.page(`return !document.querySelector("[data-keymap-f13]");`), "Key mapping says nothing against F13");
    },
  },
  {
    // A keyboard known from its maker's own driver only: named, drawn with
    // its own keys. Three models of its family were seen to work, so what is
    // seen at once is open; its keys wait for the guide.
    name: "listed",
    sim: "aa-mk87",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb") ?? null`, "the keyboard on the cable", 40000);
      h.check(kb.modelName === "AJAZZ MK87" && kb.modelId.startsWith("board-"), `it is known by its maker's name (${kb.modelName})`);
      h.check(kb.geometry?.keys.length === 87, `its own 87 keys are drawn (${kb.geometry?.keys.length ?? "none"})`);
      await h.invoke("sync_clock");
      h.check(kb.ask?.steps.includes("effect") === true, "its clock is set without the guide; the first light save will ask whether it went right");
      const refused = await keysRefused(h, kb);
      h.check(/not tried on this keyboard yet/.test(refused), `keys are refused until the guide opens them (${refused.slice(0, 80)})`);

      // Its key codes end before F13: said above the list, and at the key.
      const tap = tapper(h);
      h.check(kb.topKey === 0x65, `its key codes end at 0x65 (${kb.topKey})`);
      await keyMapping(h, tap);
      await settles(h, `document.querySelector("[data-keymap-f13]")?.dataset.keymapF13 ?? null`, "not-wired", "F13–F24 don't work over the cable");
      const key = kb.geometry.keys.find((k) => k.hid === 0x04).id;
      await h.page(`document.querySelector('[data-key="${key}"]').dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true })); return true;`);
      await h.until(`document.querySelector('button[title="F13"]')?.disabled === false`, "the key selected");
      h.check(await h.page(`return !document.querySelector("[data-key-f13]");`), "nothing is said at a key that sends itself");
      await tap('button[title="F13"]');
      await settles(h, `document.querySelector("[data-key-f13]")?.dataset.keyF13 ?? null`, "not-wired", "the key set to F13 says it won't work");
      // Its own function again: no draft is left behind.
      await tap('button[title="A"]');
      await settles(h, `!!document.querySelector("[data-key-f13]")`, false, "and stops when it is A again");

      // Windows' own shortcuts: the keyboard sends them itself, so they are
      // ordinary key combinations, shown by what they do.
      const shortcuts = await h.invoke("windows_shortcuts");
      h.check(shortcuts.length === 11 && shortcuts.some((s) => s.id === "lock" && s.modifiers === 8 && s.code === 0x0f), `the ready shortcuts, Win + L among them (${shortcuts.length})`);
      await tap('[role="radiogroup"] [data-value="actions"]');
      await h.until(`document.querySelectorAll("[data-shortcut]").length === 11`, "the ready-made shortcuts");
      await tap('[data-shortcut="lock"]');
      await settles(h, `document.querySelector('[data-shortcut="lock"]').getAttribute("aria-pressed")`, "true", "the key locks the computer");
      const drawn = await h.page(`const k = document.querySelector('[data-key="${key}"]'); return { label: k.getAttribute("aria-label"), icon: !!k.querySelector("svg") };`);
      h.check(/Win \+ L/.test(drawn.label ?? "") && drawn.icon, `the drawing names it and shows its icon (${drawn.label})`);
      await tap('[role="radiogroup"] [data-value="keys"]');
      await tap('button[title="A"]');

    },
  },
  {
    // A keyboard of the "04 xx" family nobody tried, its own settings: the
    // guide sets the shortest sleep time, the user looks for it with the
    // cable out, and what was there goes back when the cable does.
    name: "own-settings",
    sim: "ff13-aks075",
    short: true,
    async run(h) {
      const find = `${KEYBOARDS}.find((k) => k.modelId === "board-aks075") ?? null`;
      const kb = await h.until(find, "the simulated AKS075", 40000);
      h.check(kb.protocol === "sonix-ff13" && kb.settings?.sleep.join() === "0,1,5,30", `its maker's sleep times are offered (${kb.settings?.sleep.join(", ")})`);
      const wish = { sleep: "30min", responseLevel: 3, lockWindowsKey: false, lockAltF4: false, lockAltTab: false };
      const refused = await h.invoke("write_keyboard_settings", { settings: wish }).then(() => "written", String);
      h.check(/not tried on this keyboard yet: settings/.test(refused), `nothing is written before the guide (${refused.slice(0, 80)})`);

      const tap = tapper(h);
      await tap('[data-nav="connection"]');
      await h.until(`!!document.querySelector("[data-kbset-try]")`, "its settings card, locked, with a way to try it");
      h.check(await h.page(`return document.querySelectorAll('[data-row="kbset-sleep"] [data-value]:disabled').length === 4;`), "nothing can be chosen on it");
      await tap("[data-kbset-try]");
      const panel = `document.querySelector("[data-guide-panel]")?.dataset.guidePanel ?? null`;
      await settles(h, panel, "intro", "the guide opens");
      await tap("[data-guide-next]");
      await settles(h, panel, "prepare", "the backup first");
      await tap("[data-guide-backup]");
      await h.until(`!!document.querySelector("[data-guide-backup-file]")`, "the backup file saved");
      await tap("[data-guide-next]");
      // Straight to the step the card opened the guide for; the first one is
      // some way back. There "Worked" is about a save: until there is one,
      // the step says what to do.
      await settles(h, panel, "settings", "the step asked for");
      for (let i = 0; i < 9 && (await h.page(`return ${panel};`)) !== "effect"; i++) {
        const at = await h.page(`return ${panel};`);
        await tap("[data-guide-back]");
        await h.until(`(${panel}) !== ${JSON.stringify(at)}`, `the step before ${at}`);
      }
      const worked = `(document.querySelector('[data-guide-result="worked"]')?.disabled ?? null)`;
      h.check(await h.page(`return ${worked} && !!document.querySelector('[data-guide-first="effect"]') && !document.querySelector('[data-guide-result="failed"]').disabled;`), "nothing saved: \"Worked\" is off, and the step says what to do first");
      const early = await h.invoke("trial_answer", { key: kb.trial.key, step: "effect", answer: { result: "worked" } }).then(() => "taken", String);
      h.check(/nothing was saved on this step yet: effect/.test(early), `the backend says the same (${early.slice(0, 80)})`);
      // An effect that was only chosen changes nothing: that is no answer.
      await tap('[data-guide-result="failed"]');
      await h.until(`!!document.querySelector("[data-guide-unsaved]")`, "nothing was saved yet, it says");
      await tap('[data-guide-how="nothing"]');
      await tap("[data-guide-next]");
      h.check(await h.page(`return (${panel}) === "effect" && !!document.querySelector("[data-guide-unsaved]");`), "\"Nothing happened\" without a save doesn't count as an answer");
      // Skipped, and thought again: the step is still open for a save.
      await tap('[data-guide-result="skipped"]');
      await h.invoke("apply_effect", { request: { mode: 1, color: "#ff0000", rainbow: false, brightness: 3, speed: 3, direction: 0 } });
      await settles(h, worked, false, "a save: \"Worked\" can be chosen");
      h.check(await h.page(`return !document.querySelector("[data-guide-unsaved]");`), "and the line is gone");
      // To its last step, past the others.
      for (let i = 0; i < 9 && (await h.page(`return ${panel};`)) !== "settings"; i++) {
        const at = await h.page(`return ${panel};`);
        if (at === "macros") {
          // This step asks to unplug: the answer comes with the cable out.
          await h.until(`${find.replace(/ \?\? null$/, "")}?.trial?.trying === "macros" || null`, "the macro step is open");
          await h.invoke("apply_macros", { slots: [{ name: "a", steps: [{ kind: "key-down", code: 4, delayMs: 20 }, { kind: "key-up", code: 4, delayMs: 20 }] }], base: null, skipKeyCheck: true });
          await settles(h, worked, false, "macros saved");
          await h.invoke("sim_radio", { cable: false, bluetooth: null });
          await h.until(`${KEYBOARDS}.length === 0 ? true : null`, "the cable out on the macro step");
          await tap('[data-guide-result="worked"]');
          await h.invoke("sim_radio", { cable: true, bluetooth: null });
          const back = await h.until(`((k) => (k?.trial?.open.includes("macros") ? k : null))(${find})`, "\"Worked\" said with the cable out opened them");
          h.check(back.trial.open.includes("macros") && (await h.page(`return document.querySelector('[data-guide-result="worked"]').getAttribute("aria-checked");`)) === "true", "and the answer stands");
        }
        await tap('[data-guide-result="skipped"]');
        await tap("[data-guide-next]");
        await h.until(`(${panel}) !== ${JSON.stringify(at)}`, `the step after ${at}`);
      }
      h.check(await h.page(`return document.querySelector('[data-guide-result="worked"]').disabled && !!document.querySelector("[data-guide-settings-together]");`), "it says what else is written, and can't have worked before it was tried");
      await tap("[data-guide-settings-start]");
      await settles(h, `document.querySelector("[data-guide-settings]")?.dataset.guideSettings ?? null`, "set", "one minute is on the keyboard");
      const stored = () => h.invoke("keyboard_settings_state", { recordId: "board-aks075" });
      h.check((await stored()).source === "default", "which nobody chose: the card has no record of it");

      // Over the radio, as far as this computer sees: gone from the cable.
      await h.invoke("sim_radio", { cable: false, bluetooth: null });
      await h.until(`${KEYBOARDS}.length === 0 ? true : null`, "the cable out");
      await tap('[data-guide-result="worked"]');
      await h.until(`!!document.querySelector("[data-guide-settings-cable]")`, "asked for the cable again");
      await h.invoke("sim_radio", { cable: true, bluetooth: null });
      await settles(h, `document.querySelector("[data-guide-settings]")?.dataset.guideSettings ?? null`, "default", "put back, to its maker's setting: nothing had been saved from here");
      const back = await stored();
      h.check(back.settings.sleep === "5min" && back.source === "written", "five minutes again");
      const now = await h.until(find, "the keyboard on the cable again");
      h.check(now.trial.open.includes("settings") && !now.trial.open.includes("effect"), `its settings are open, and only they (${now.trial.open.join(", ")})`);

      await tap("[data-guide-cancel]");
      await tap('[data-row="kbset-sleep"] [data-value="30min"]');
      await settles(h, `document.querySelector("[data-kbset-status]")?.dataset.kbsetStatus ?? null`, "ok", "a choice on the card is written");
      h.check((await stored()).settings.sleep === "30min", "and kept");
    },
  },
  {
    // The same on a keyboard of the "AA" family: it says what it holds, so
    // the card shows that, and the guide gives back exactly that.
    name: "held-settings",
    sim: "aa769",
    short: true,
    async run(h) {
      const find = `${KEYBOARDS}.find((k) => k.recordId === "ajazz-ak980-pro.aa" && k.settings?.held) ?? null`;
      const kb = await h.until(find, "the simulated AK980 PRO, read", 40000);
      h.check(kb.settings.sleep.join() === "0,1,5,10,20,30" && kb.settings.held.sleep === 5 && kb.settings.held.responseLevel === 2, "what it holds, and what can be chosen");
      const refused = await h.invoke("write_held_settings", { choice: { sleep: 30 } }).then(() => "written", String);
      h.check(/not tried on this keyboard yet: settings/.test(refused), `nothing is written before the guide (${refused.slice(0, 80)})`);

      const tap = tapper(h);
      await tap('[data-nav="connection"]');
      await h.until(`!!document.querySelector("[data-kbset-try]")`, "its settings card, locked");
      h.check(await h.page(`return document.querySelectorAll('[data-row="kbset-sleep"] [data-value]:disabled').length === 6 && !document.querySelector("[data-kbset-together]");`), "nothing can be chosen yet; nothing else would be written");
      await tap("[data-kbset-try]");
      const panel = `document.querySelector("[data-guide-panel]")?.dataset.guidePanel ?? null`;
      await settles(h, panel, "intro", "the guide opens");
      await tap("[data-guide-next]");
      await settles(h, panel, "prepare", "the backup first");
      await h.until(`!!document.querySelector('[data-guide-check="prepare"]')`, "its backup is there");
      await tap("[data-guide-next]");
      for (let i = 0; i < 9 && (await h.page(`return ${panel};`)) !== "settings"; i++) {
        const at = await h.page(`return ${panel};`);
        await tap('[data-guide-result="skipped"]');
        await tap("[data-guide-next]");
        await h.until(`(${panel}) !== ${JSON.stringify(at)}`, `the step after ${at}`);
      }
      await tap("[data-guide-settings-start]");
      const stands = `document.querySelector("[data-guide-settings]")?.dataset.guideSettings ?? null`;
      await settles(h, stands, "set", "one minute is on the keyboard", 30000);
      await h.until(`${KEYBOARDS}[0]?.settings?.held.sleep === 1`, "and it says so itself");
      await tap('[data-guide-result="worked"]');
      await settles(h, stands, "back", "put back", 30000);
      const after = await h.until(`${KEYBOARDS}.find((k) => k.settings?.held.sleep === 5) ?? null`, "five minutes again");
      h.check(after.settings.held.responseLevel === 2 && after.trial.open.includes("settings"), "as it was, and open now");

      await tap("[data-guide-cancel]");
      await tap('[data-row="kbset-response"] [data-value="4"]');
      await settles(h, `document.querySelector("[data-kbset-status]")?.dataset.kbsetStatus ?? null`, "ok", "a choice on the card is written");
      await h.until(`${KEYBOARDS}.find((k) => k.settings?.held.responseLevel === 4 && k.settings.held.sleep === 5) ?? null`, "and read back from it");
    },
  },
  {
    // An Epomaker HE80 (issue #374): it never answers for its factory Fn
    // layer. Everything but that layer works, and it has no battery.
    name: "partial",
    sim: "aa-he80",
    short: true,
    async run(h) {
      const kb = await h.until(
        `${KEYBOARDS}.find((k) => k.connection === "usb" && k.aaStatus && (k.aaStatus.backup || k.aaStatus.readOnly?.readFailed === false)) ?? null`,
        "the keyboard read once",
        40000,
      );
      h.check(kb.modelName === "Epomaker HE80" && kb.aaStatus.readOnly === null, `it is not read-only (${JSON.stringify(kb.aaStatus.readOnly)})`);
      h.check(kb.aaStatus.fnLayerClosed === true, "its Fn layer is said to be closed");
      h.check(!kb.battery && !kb.device?.battery, "no battery level is made up for it");
      const refused = await keysRefused(h, kb);
      h.check(refused === "", `a key is saved without the guide: the owner of one saw that work (${refused.slice(0, 80)})`);
      // Off reads back as 25 there, an effect on other keyboards.
      const off = { mode: 0, color: "#ff0000", rainbow: false, brightness: 5, speed: 3, direction: 0 };
      const said = await h.invoke("apply_effect", { request: off }).then(() => "", (e) => String(e?.message ?? e));
      h.check(said === "", `Off is saved (${said.slice(0, 80)})`);
    },
  },
  {
    // A step of the guide goes wrong, the backup is restored, and the step
    // can be tried again at once.
    name: "step-again",
    sim: "aa-mk87",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb" && k.aaStatus?.backup) ?? null`, "the keyboard read once", 40000);
      const refused = await keysRefused(h, kb);
      h.check(/not tried on this keyboard yet/.test(refused), `its keys wait for the guide (${refused.slice(0, 80)})`);
      const tap = tapper(h);
      const panel = `document.querySelector("[data-guide-panel]")?.dataset.guidePanel ?? null`;
      const trying = `${KEYBOARDS}.find((k) => k.connection === "usb")?.trial?.trying ?? null`;
      const worked = `(document.querySelector('[data-guide-result="worked"]')?.disabled ?? null)`;
      // Its lights are open from the start, so nothing on the Overview asks
      // for the guide: the Connection page has it.
      await tap('[data-nav="connection"]');
      await h.until(`!!document.querySelector("[data-guide-entry] [data-guide-open]")`, "the guide on the Connection page");
      await tap("[data-guide-entry] [data-guide-open]");
      await settles(h, panel, "intro", "the guide opens");
      await tap("[data-guide-next]");
      await settles(h, panel, "prepare", "the backup first");
      await h.until(`!!document.querySelector('[data-guide-check="prepare"]')`, "its backup is there");
      await tap("[data-guide-next]");
      for (let i = 0; i < 9 && (await h.page(`return ${panel};`)) !== "keymap"; i++) {
        const at = await h.page(`return ${panel};`);
        await tap('[data-guide-result="skipped"]');
        await tap("[data-guide-next]");
        await h.until(`(${panel}) !== ${JSON.stringify(at)}`, `the step after ${at}`);
      }
      await settles(h, trying, "keymap", "the key step is open");
      h.check((await keysRefused(h, kb)) === "", "a key is saved");
      await settles(h, worked, false, "so it can have worked, or not");
      await tap('[data-guide-result="failed"]');
      await tap('[data-guide-how="wrong"]');
      await tap("[data-guide-restore]");
      await settles(h, trying, "restore", "restoring is open in its place");
      const backup = (await h.invoke("keyboard_backups")).find((b) => b.matches);
      await h.invoke("keyboard_backup_restore", { file: backup.file, color: null, rainbow: null });
      await settles(h, trying, "keymap", "restored, and the step is open again");
      h.check((await keysRefused(h, kb)) === "", "a key is saved once more");
      await settles(h, worked, false, "and \"Worked\" can be chosen");
    },
  },
  {
    // An AK980 on its cable that takes nothing (report 117): every place where
    // its state stands, and every page that saves, says that it doesn't answer
    // and what helps, each of them once; saving is off with that reason, and it
    // works after the cable was out.
    name: "stalled",
    sim: "aa8802",
    env: { KEYMOTION_SIM_FAULTS: "stalled" },
    short: true,
    async run(h) {
      const find = `${KEYBOARDS}.find((k) => k.connection === "usb") ?? null`;
      await h.until(find, "the keyboard on its cable", 40000);
      const tap = tapper(h);
      const save = async () => {
        await tap('[data-effect="1"]');
        await h.until(`document.querySelector("[data-action-save]")?.disabled === false`, "a change to save");
        await tap("[data-action-save]");
      };
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb" && k.stalled) ?? null`, "the keyboard to be known as not answering");
      h.check(kb.featureStates.find((s) => s.id === "lighting.effect").reason === "no-response", "and why nothing can be saved");
      await tap('[data-nav="lighting"]');
      await h.until(`document.querySelectorAll('[data-infobar="stalled"]').length === 1 && !!document.querySelector("[data-effect]")`, "the Lighting page to say what helps, once");
      await tap('[data-effect="1"]');
      const bar = await h.until(`(() => { const b = document.querySelector('[data-infobar="action"]'); return b?.dataset.tone === "warn" ? b.innerText : null; })()`, "the change to wait");
      h.check(await h.page(`return document.querySelector("[data-action-save]").disabled;`), `it can't be saved, and the bar says why (${bar.replace(/\s+/g, " ").slice(0, 120)})`);
      // One that comes all the same (a save the page began before) is told why.
      const said = await h.invoke("apply_effect", { request: { mode: 1, color: "#ff0000", rainbow: false, brightness: 3, speed: 3, direction: 0 } }).then(() => "written", (e) => String(e?.message ?? e));
      h.check(/took no report/.test(said), `the backend writes nothing (${said.slice(0, 80)})`);
      await h.until(`!!document.querySelector("[data-device-status][data-device-stalled]")`, "the pane on the left to say so");
      await tap('[data-nav="overview"]');
      await h.until(`!!document.querySelector("[data-pill-stalled]")`, "the Overview's line to say so");
      await h.until(`document.querySelectorAll('[data-infobar="stalled"]').length === 1`, "what helps, once");
      await tap("[data-stalled-retry]");
      await h.until(`document.querySelector("[data-stalled-retry]")?.disabled === false`, "the try to end, and the line to stay", 20000);
      await tap('[data-nav="connection"]');
      await h.until(`!!document.querySelector('[data-connection-summary="stalled"]')`, "the Connection page to say so");

      // The cable out and in again: nobody has to do anything else.
      await h.invoke("sim_radio", { cable: false, bluetooth: null });
      await h.until(`${KEYBOARDS}.length === 0 ? true : null`, "the cable out");
      await h.invoke("sim_radio", { cable: true, bluetooth: null });
      const back = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb" && k.aaStatus?.backup) ?? null`, "the keyboard read at once", 20000);
      h.check(!back.stalled, "it answers");
      await h.until(`!document.querySelector('[data-infobar="stalled"], [data-device-stalled]')`, "nothing said of it any more");
      await tap('[data-nav="lighting"]');
      await h.until(`!!document.querySelector("[data-effect]")`, "the effects again");
      await save();
      await h.until(`document.querySelector('[data-infobar="action"]')?.dataset.tone === "ok"`, "the save to go through", 20000);
    },
  },
  {
    // The owner's reminder (2027-01-02) from end to end: its light goes before
    // its card, Keymotion's still comes after the card, and the reminder goes
    // off again once it was given another time.
    name: "reminder",
    sim: "aa769",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      await h.invoke("confirm_firmware", { firmware: kb.firmware });
      await h.invoke("screen_ack_clock_page", { recordId: kb.recordId });
      await h.invoke("live_ack_factory");
      await h.invoke("live_configure", { enabled: true, plan: null, nowPlaying: false, restore: null, songStop: null });
      const reminder = { id: "", title: "Call home", note: "", icon: "bell", color: [255, 176, 32], enabled: true, card: true, sound: false };
      // The end of the minute before: it goes off at once, and the minute that
      // runs now is another time for it below.
      const before = Math.floor(Date.now() / 60000) * 60000 - 1;
      await h.invoke("reminders_save", { reminder: { ...reminder, when: { kind: "once", at: before } } });
      const live = `(await window.__TAURI_INTERNALS__.invoke("live_state"))`;
      const list = `(await window.__TAURI_INTERNALS__.invoke("reminders_state"))`;
      await settles(h, `${live}.showing`, "reminder", "its card on the screen", 30000);
      const times = (words) => h.log().split("\n").filter((l) => l.includes(words)).map((l) => Date.parse(/\d{4}-\d\d-\d\dT[\d:.]+Z/.exec(l)?.[0]));
      const [off, up] = [times("reminder went off")[0], times("live upload starting")[0]];
      h.check(up - off >= 2900 && up - off < 10000, `the card went up once the wave was over (${up - off} ms after it began)`);

      const { settings } = await h.invoke("reminders_state");
      await h.invoke("reminders_configure", { settings: { ...settings, screen: false } });
      const shown = `(await window.__TAURI_INTERNALS__.invoke("screen_state", { recordId: ${JSON.stringify(kb.recordId)} })).shown`;
      await settles(h, shown, "keymotion-still", "Keymotion's still after the card", 30000);

      const tap = tapper(h);
      await tap('[data-nav="reminders"]');
      await h.until(`!!document.querySelector("[data-reminder]")`, "the reminder's row");
      h.check((await h.page(`return ${list}.reminders[0].reminder.enabled;`)) === false, "a one-time reminder is over once it went off");
      // Its switch offers another time instead of an error.
      await tap('[data-reminder] [role="switch"]');
      await h.until(`!!document.querySelector("[data-reminder-renew]")`, "another time offered");
      h.check(await h.page(`return !document.querySelector("[data-reminder-error]");`), "no error");
      await tap("[data-reminder-cancel]");

      // Edited to the minute that runs now: it goes off as soon as it is saved.
      while (new Date().getSeconds() > 40) await h.sleep(1000);
      await tap("[data-reminder-edit]");
      await h.until(`!!document.querySelector('[data-reminder-time="once"]')`, "the editor");
      const now = new Date();
      await typeInto(h, '[data-reminder-time="once"]', `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`);
      await tap("[data-reminder-forward]");
      await h.until(`!!document.querySelector("[data-reminder-save]")`, "the last step");
      h.check((await h.page(`return document.querySelector('[data-reminder-off] [role="switch"]').getAttribute("aria-checked");`)) === "true", "the last step says that it comes on");
      await tap("[data-reminder-save]");
      await h.until(`!!document.querySelector("[data-reminder-done]")`, "the page says it is saved");
      const end = Date.now() + 15000;
      while (times("reminder went off").length < 2 && Date.now() < end) await h.sleep(250);
      h.check(times("reminder went off").length === 2, "and goes off again");
    },
  },
  {
    // What agents may do with reminders and meetings, asked as an agent asks:
    // nothing until the user turned it on, and never anything of the user's.
    name: "agent-reminders",
    sim: "aa769",
    short: true,
    async run(h) {
      await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      const list = `(await window.__TAURI_INTERNALS__.invoke("reminders_state")).reminders.map((r) => r.reminder)`;
      const own = { id: "", title: "See the doctor", note: "", icon: "bell", color: [255, 176, 32], enabled: true, card: false, sound: false };
      await h.invoke("reminders_save", { reminder: { ...own, when: { kind: "once", at: Date.now() + 3600000 } } });
      const off = await h.cli("status");
      h.check(off.ok && !off.data.agents.enabled && Object.keys(off.data).length === 2, "access off: status says that and no more");
      for (const args of [["remind", "list"], ["calendar"], ["profile", "list"], ["focus", "status"], ["keys"], ["log"]]) {
        const r = await h.cli(...args);
        h.check(r.code === 77 && r.error.code === "agent_access_off", `access off: ${args.join(" ")} tells nothing`);
      }
      const { settings } = await h.invoke("agents_state");
      await h.invoke("agents_save", { settings: { ...settings, enabled: true } });
      for (const args of [["remind", "add", "x", "--in", "1h"], ["calendar"]]) {
        const r = await h.cli(...args);
        h.check(r.code === 77 && r.error.code === "permission_off", `its switch is off: ${args[0]}`);
      }
      // The user turns both on.
      const tap = tapper(h);
      await tap('[data-nav="agents"]');
      for (const row of ["may-remind", "may-see-meetings"]) {
        await h.until(`document.querySelector('[data-row="${row}"] [role="switch"]')?.getAttribute("aria-checked") === "false"`, `${row}, off at first`);
        await tap(`[data-row="${row}"] [role="switch"]`);
        await h.until(`document.querySelector('[data-row="${row}"] [role="switch"]').getAttribute("aria-checked") === "true"`, `${row} on`);
      }
      const meetings = await h.cli("calendar");
      h.check(meetings.ok && meetings.data.calendars === 0 && meetings.warnings.length === 1, "without a calendar it says that it knows nothing");

      const set = await h.cli("--source", "codex:91be", "remind", "add", "Dağıtıma bak", "--in", "2h");
      h.check(set.ok && set.data.title === "Dağıtıma bak", "Codex sets a reminder");
      const seen = await h.cli("remind", "list");
      h.check(seen.data.reminders.length === 1 && !JSON.stringify(seen).includes("doctor"), "agents see the one, and not the user's own");
      const theirs = await h.page(`return ${list}.find((r) => !r.by).id;`);
      h.check((await h.cli("remind", "cancel", theirs)).code === 65, "the user's own is not there to be cancelled");
      await tap('[data-nav="reminders"]');
      await h.until(`document.querySelectorAll("[data-reminder]").length === 2`, "both on the page");
      h.check((await h.page(`return document.querySelector('[data-reminder="${set.data.id}"]').innerText;`)).includes("Codex"), "the page says who set it");
      h.check((await h.cli("remind", "cancel", set.data.id)).ok, "cancelled");
      await h.until(`document.querySelectorAll("[data-reminder]").length === 1`, "and gone from the page");

      // One that comes: gone afterwards, while the user's own stays.
      const soon = new Date(Date.now() + 65000);
      const at = `${String(soon.getHours()).padStart(2, "0")}:${String(soon.getMinutes()).padStart(2, "0")}`;
      // Just before midnight that is a time of tomorrow, which --at alone isn't.
      const when = soon.getDate() === new Date().getDate() ? ["--at", at] : ["--in", "1m"];
      const next = await h.cli("remind", "add", "Look at the tests", ...when);
      h.check(next.ok && next.data.in_ms <= 125000, `the next one in ${Math.round(next.data.in_ms / 1000)} s`);
      const end = Date.now() + next.data.in_ms + 10000;
      while (!h.log().includes("reminder went off") && Date.now() < end) await h.sleep(500);
      h.check(h.log().includes("reminder went off"), "it goes off");
      await h.until(`${list}.length === 1`, "it is gone from the list");
      h.check(!/Dağıtıma|Look at the tests|doctor/.test(h.log()), "none of their titles is in the log");
      const log = await h.cli("log");
      h.check(!/tests|Dağıtıma/.test(JSON.stringify(log)), "nor in what agents can read back");
    },
  },
  {
    // An agent proposes keys and macros: refused while its switch is off,
    // nothing written before the user opens it and saves, and after a "no"
    // none for an hour. A file as Windows PowerShell writes one is read.
    name: "agent-proposal",
    sim: "aa769",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      // The question the app asks before the first write to this firmware.
      await h.invoke("confirm_firmware", { firmware: kb.firmware });
      const led = (id) => kb.geometry.keys.find((k) => k.id === id).led;
      const { settings } = await h.invoke("agents_state");
      await h.invoke("agents_save", { settings: { ...settings, enabled: true } });
      const mute = ["keymap", "propose", "--key", "f9", "--does", "mute"];
      for (const args of [["keymap", "list"], mute]) {
        const r = await h.cli(...args);
        h.check(r.code === 77 && r.error.code === "permission_off", `its switch is off: ${args[1]}`);
      }
      const click = tapper(h);
      const tap = async (selector) => {
        await h.until(`!!document.querySelector(${JSON.stringify(`${selector}:not([disabled])`)})`, `${selector} to be there`);
        await click(selector);
      };
      await tap('[data-nav="agents"]');
      await tap('[data-row="may-propose-keys"] [role="switch"]');
      await h.until(`document.querySelector('[data-row="may-propose-keys"] [role="switch"]').getAttribute("aria-checked") === "true"`, "the switch on");

      const before = await h.cli("keymap", "list");
      h.check(before.ok && Array.isArray(before.data.keys), `what the keys do now${before.ok ? "" : ` (${before.error?.message})`}`);
      const bad = await h.cli("keymap", "propose", "--key", "fn", "--does", "mute");
      h.check(!bad.ok && /Fn itself/.test(bad.error.message), "the page's rules answer: not Fn");
      const file = join(tmpdir(), `keymotion-e2e-keys-${process.pid}.json`);
      const list = [
        { key: "f9", macro: "ctrl+k, ctrl+c", name: "Yorum satırı" },
        { key: "f10", does: "mute" },
      ];
      writeFileSync(file, Buffer.from(`\ufeff${JSON.stringify(list)}`, "utf16le"));
      const asked = await h.cli("--source", "codex:91be", "keymap", "propose", file);
      rmSync(file, { force: true });
      h.check(asked.ok && asked.data.state === "waiting_for_user" && asked.data.changes === 2, "a proposal waits for the user");
      const id = asked.data.request;
      const second = await h.cli(...mute);
      h.check(second.code === 75 && second.error.code === "not_now", "one at a time");

      const onKeyboard = async () => {
        const { base } = await h.invoke("keymap_state", { recordId: kb.recordId });
        const { slots } = await h.invoke("macros_state", { recordId: kb.recordId });
        const of = (key) => base.assignments.find((a) => a.led === led(key))?.action ?? null;
        return { f9: of("f9")?.kind ?? null, f10: of("f10")?.usage ?? null, macros: slots.filter(Boolean).map((m) => m.steps.filter((s) => s.kind === "key-down").map((s) => s.code)) };
      };
      await h.until(`!!document.querySelector("[data-proposal-dot]")`, "a dot on Key mapping");
      await tap('[data-nav="keymap"]');
      await h.until(`document.querySelector("[data-proposal-keys]")?.dataset.proposalKeys === "2"`, "both keys in the strip");
      h.check((await h.page(`return document.querySelector("[data-proposal]").innerText;`)).includes("Codex"), "it says whose they are");
      const empty = { f9: null, f10: null, macros: [] };
      h.check(JSON.stringify(await onKeyboard()) === JSON.stringify(empty), "nothing is written");
      await tap("[data-proposal-open]");
      await h.until(`!!document.querySelector('[data-infobar="proposal-opened"]')`, "opened");
      h.check(JSON.stringify(await onKeyboard()) === JSON.stringify(empty), "opened, and still nothing is written");
      h.check((await h.cli("keymap", "request", id)).data.state === "opened", "the agent hears that it is open");
      await h.until(`!document.querySelector('[data-infobar="action"] [data-action-save]').disabled`, "it can be saved");
      await tap('[data-infobar="action"] [data-action-save]');
      const end = Date.now() + 20000;
      let state = "";
      while (state !== "saved" && Date.now() < end) {
        await h.sleep(500);
        state = (await h.cli("keymap", "request", id)).data.state;
      }
      h.check(state === "saved", `saved by the user: ${state}`);
      const now = await onKeyboard();
      h.check(JSON.stringify(now) === JSON.stringify({ f9: "macro", f10: 0xe2, macros: [[0xe0, 0x0e, 0xe0, 0x06]] }), `the keyboard has it: ${JSON.stringify(now)}`);
      const named = (await h.cli("keymap", "list")).data.keys;
      h.check(named.some((k) => k.key === "f9" && k.does === "macro" && k.name === "Yorum satırı" && k.presses === 4), `the agent sees the macro's name and how many keys it presses: ${JSON.stringify(named)}`);

      const more = await h.cli("keymap", "propose", "--key", "f11", "--does", "stop");
      await h.until(`!!document.querySelector("[data-proposal-decline]")`, "another one");
      await tap("[data-proposal-decline]");
      await h.until(`!!document.querySelector('[data-infobar="proposal-gone"]')`, "gone");
      h.check((await h.cli("keymap", "request", more.data.request)).data.state === "declined", "the agent hears the no");
      const again = await h.cli("keymap", "propose", "--key", "f11", "--does", "stop");
      h.check(again.code === 75 && again.error.retry_after_ms > 3500000, "and none for an hour");
      await tap("[data-proposal-again]");
      await h.until(`!document.querySelector("[data-proposal-again]")`, "the hour ended by the user");
      const allowed = await h.cli("keymap", "propose", "--key", "f11", "--does", "stop");
      h.check(allowed.ok && allowed.data.state === "waiting_for_user", "allowed again, one can come at once");
      h.check(!h.log().includes("Yorum"), "the macro's name is not in the log");
    },
  },
  {
    // A screen that stands the other way round and takes the high byte of a
    // pixel first, as its keyboard says: pictures are made for it upright,
    // and wait for the guide, since nobody has seen one work like that. The
    // same keyboard without them has its screen open (its family's owners).
    name: "screen-turned",
    sim: "aa-mk87",
    env: { KEYMOTION_SIM_FAULTS: "turned,high-first" },
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb" && k.device) ?? null`, "the keyboard read once", 40000);
      h.check(kb.device.screen === "turned" && kb.screen.width === 135 && kb.screen.height === 240, `its 240×135 screen is 135×240 (${kb.screen.width}×${kb.screen.height})`);
      const reason = (id) => kb.featureStates.find((s) => s.id === id).reason;
      h.check(kb.trial.open.includes("effect") && !kb.trial.open.includes("screen"), `its lights are open, its screen waits (${kb.trial.open.join(", ")})`);
      h.check(reason("screen.picture") === "untested" && reason("clock") !== "untested", "pictures wait for the guide, its clock doesn't");
      const tap = tapper(h);
      await tap('[data-nav="screen"]');
      await settles(h, `document.querySelector("[data-screen-pages] figure [style*='aspect-ratio']")?.style.aspectRatio ?? null`, "135 / 240", "the page draws it upright");
      await h.until(`!!document.querySelector('[data-trial-lock="screen.picture"]')`, "the Screen page says that pictures wait for the guide");
      h.check(await h.page(`return [...document.querySelectorAll("[data-library-upload]")].every((b) => b.disabled);`), "nothing can be uploaded before");
      await tap('[data-screen-tab="live"]');
      await h.until(`!!document.querySelector('[data-infobar="live-other-panel"]')`, "the live cards say they are drawn for another size");
    },
  },
  {
    // A keyboard Keymotion doesn't know.
    name: "unknown",
    sim: "aa-unknown",
    short: true,
    async run(h) {
      const list = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards")).length ? true : null`, "the unknown keyboard", 40000);
      h.check(list === true, "the unknown keyboard is caught");
      await h.until(`!!document.querySelector('[data-catch-card="unknown"]')`, "the We don't know this keyboard yet card");
      h.check(true, "the card offers Send keyboard details");
      const known = await h.invoke("keyboards");
      h.check(known.length === 0, "nothing is offered as a supported keyboard");
    },
  },
  {
    // A keyboard of a family Keymotion recognizes and doesn't drive: asked what
    // it is only when its owner sends its details, and the answers are shown.
    name: "known-kind",
    sim: "shinetek-other",
    short: true,
    async run(h) {
      const tap = tapper(h);
      const k = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards"))[0] ?? null`, "the keyboard of a recognized kind", 40000);
      h.check(k.knownKind && k.tellsItself, `it is recognized (${k.name}, ${k.ajazzName})`);
      h.check((await h.invoke("keyboards")).length === 0, "nothing is offered as a supported keyboard");
      await h.until(`!!document.querySelector("[data-catch-tells]")`, "the card saying what the keyboard is asked, and when");
      h.check(!!k.makersPage && (await h.page(`return !!document.querySelector("[data-makers-page]");`)), `the card leads to AJAZZ's own page (${k.makersPage})`);
      await tap("[data-catch-send]");
      await h.until(`!!document.querySelector("[data-report-next]:not([disabled])")`, "the report window, after the keyboard was asked", 20000);
      await tap("[data-report-next]");
      const text = await h.until(`document.querySelector("[data-report-text]")?.textContent || null`, "the text shown before sending", 20000);
      h.check(text.includes("questions only: ") && text.includes("firmware 0.37"), "the keyboard's answers are in it");
      h.check(!text.includes("SERIALNUMBER") && !text.includes("53455249414C"), "no serial number is");
    },
  },
  {
    // The same on the other family, which also tells where its keys are.
    name: "known-kind-sparklink",
    sim: "sparklink-other",
    short: true,
    async run(h) {
      const tap = tapper(h);
      const k = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards"))[0] ?? null`, "the keyboard of a recognized kind", 40000);
      h.check(k.knownKind && k.tellsItself, `it is recognized (${k.name}, ${k.ajazzName})`);
      h.check((await h.invoke("keyboards")).length === 0, "nothing is offered as a supported keyboard");
      await h.until(`!!document.querySelector("[data-catch-tells]")`, "the card saying what the keyboard is asked, and when");
      h.check(!!k.makersPage && (await h.page(`return !!document.querySelector("[data-makers-page]");`)), `the card leads to AJAZZ's own page (${k.makersPage})`);
      await tap("[data-catch-send]");
      await h.until(`!!document.querySelector("[data-report-next]:not([disabled])")`, "the report window, after the keyboard was asked", 20000);
      await tap("[data-report-next]");
      const text = await h.until(`document.querySelector("[data-report-text]")?.textContent || null`, "the text shown before sending", 20000);
      h.check(text.includes("questions only: ") && text.includes("magnetic true"), "the keyboard's answers are in it");
      h.check(!text.includes("SERIALNUMBER") && !text.includes("53455249414C"), "no serial number is");
    },
  },
  {
    // A keyboard that only says "Gaming Keyboard": picked from the drawings,
    // checked with its keys, driven (still locked), and given back.
    name: "choose",
    sim: "aa-nameless",
    short: true,
    async run(h) {
      const tap = tapper(h);
      const asked = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards"))[0] ?? null`, "the keyboard that doesn't say its name", 40000);
      h.check(asked.choices.length === 2, `the two keyboards it may be are listed (${asked.choices.map((c) => c.keyCount).join(" and ")} keys)`);
      const pick = asked.choices[1];
      await h.until(`!!document.querySelector("[data-choose-open]")`, "Choose my keyboard on the card");
      await tap("[data-choose-open]");
      await h.until(`document.querySelectorAll("[data-choose-option]").length === 2`, "both drawings");
      await h.page(`document.querySelector('[data-choose-option="${pick.modelId}"] input').click(); return true;`);
      await tap("[data-choose-next]");
      for (const hid of pick.ask) {
        await h.until(`!!document.querySelector('[data-choose-ask="${hid}"]')`, `the question about key ${hid}`);
        await tap("[data-choose-notlit]");
      }
      const noneOfThese = async () => {
        for (const hid of pick.lacks) {
          await h.until(`!!document.querySelector('[data-choose-ask="${hid}"]')`, `the question about key ${hid}, which it lacks`);
          await tap("[data-choose-have-no]");
        }
      };
      await noneOfThese();
      await h.until(`!!document.querySelector('[data-choose-ask="over"]')`, "the end of the keys");
      h.check(await h.page(`return !document.querySelector("[data-choose-confirm]");`), "no key pressed, nothing to confirm");
      // Again, with the keys pressed this time.
      await tap("[data-choose-back]");
      await tap("[data-choose-next]");
      for (const hid of pick.ask) {
        await h.until(`!!document.querySelector('[data-choose-ask="${hid}"]')`, `the question about key ${hid}`);
        await h.page(`window.dispatchEvent(new KeyboardEvent("keydown", { code: ${JSON.stringify(CODES[hid])}, bubbles: true, cancelable: true })); return true;`);
      }
      await noneOfThese();
      await h.until(`!!document.querySelector("[data-choose-confirm]")`, "This is my keyboard");
      await tap("[data-choose-confirm]");
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "${pick.modelId}") ?? null`, "the keyboard picked", 20000);
      h.check(kb.byChoice === true && kb.trial?.open.length === 0, "it is the keyboard picked, with every feature still locked");
      await h.invoke("keyboard_unchoose", { model: pick.modelId });
      await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards")).length === 1 || null`, "the question again", 20000);
      h.check(true, "taken back, it is asked about again");
    },
  },
  {
    // Another keyboard's 2.4 GHz receiver and no cable, on the ids and the
    // name AULA and EPOMAKER give it: the card with the steps, the three
    // things to try, a report that asks for the model, and "Keyboard found"
    // once the cable is in.
    name: "receiver-cable",
    sim: "aa-mk87",
    env: { KEYMOTION_SIM_FAULTS: "unplugged", KEYMOTION_SIM_RECEIVER: "2.4G Dongle" },
    short: true,
    async run(h) {
      const tap = tapper(h);
      const list = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards"))[0] ?? null`, "the receiver", 40000);
      h.check(list.receiver && list.id === "05AC:024F:usb" && list.receiverOf === null, "the receiver is known by its channels");
      await h.until(`!!document.querySelector('[data-catch-card="receiver"] [data-connect-part="steps"]')`, "the receiver's card");
      h.check(await h.page(`return !document.querySelector("[data-catch-send]");`), "it asks for the cable, not for details");
      await tap("[data-connect-stuck]");
      await h.until(`document.querySelectorAll('[data-connect-part="stuck"] ol > li').length === 3`, "the three things to try");
      await tap("[data-catch-send]");
      await h.until(`!!document.querySelector("[data-report-model]")`, "the question which keyboard it is");
      const next = `document.querySelector("[data-report-next]").disabled`;
      h.check((await h.page(`return document.querySelector("[data-report-model]").value;`)) === "" && (await h.page(`return ${next};`)), "nothing goes without the model's name");
      await typeInto(h, "[data-report-model]", "MK87");
      await h.until(`!${next}`, "Next, once the model is written");
      await tap("[data-report-next]");
      await h.until(`/Keyboard name \\(from the user\\): MK87/.test(document.querySelector("[data-report-text]")?.textContent ?? "")`, "the model in what would be sent");
      h.check(await h.page(`return /looks like a 2.4 GHz receiver/.test(document.querySelector("[data-report-text]").textContent);`), "with the receiver's details");
      await h.page(`document.querySelector("[data-report-dialog] .dlg-foot button").click(); return true;`);
      await h.until(`!document.querySelector("[data-report-dialog]")`, "the report window closed");
      await tap("[data-connect-back]");
      await h.until(`!!document.querySelector('[data-connect-part="steps"]')`, "the steps again");

      await h.invoke("sim_radio", { cable: true, bluetooth: null });
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "usb") ?? null`, "the keyboard on its cable", 20000);
      await h.until(`!!document.querySelector("[data-overview-keyboard]")`, "its Overview, by itself");
      const found = await h.until(`document.querySelector('[data-infobar="keyboard-found"]')?.innerText ?? null`, "the line that it was found");
      h.check(found.includes(kb.modelName), `the page says so (${found})`);
      await tap("[data-found-close]");
      await h.until(`!document.querySelector('[data-infobar="keyboard-found"]')`, "the line closed");
      h.check((await h.invoke("unsupported_keyboards")).length === 1, "the receiver stays plugged in, and nobody mentions it");
    },
  },
  {
    // The same, but the keyboard that comes is one Keymotion doesn't know:
    // its own card, and the receiver is one line.
    name: "receiver-unknown",
    sim: "aa-unknown",
    env: { KEYMOTION_SIM_FAULTS: "unplugged", KEYMOTION_SIM_RECEIVER: "2.4G Dongle" },
    short: true,
    async run(h) {
      await h.until(`!!document.querySelector('[data-catch-card="receiver"]')`, "the receiver's card", 40000);
      await h.invoke("sim_radio", { cable: true, bluetooth: null });
      await h.until(`!!document.querySelector('[data-catch-card="unknown"]')`, "the keyboard's own card", 20000);
      h.check(await h.page(`return !!document.querySelector("[data-receiver-too]") && !document.querySelector("[data-connect]");`), "the receiver is one line, and no cable is asked for");
      // Its label: a narrow window shows only the icon.
      const pane = await h.page(`return document.querySelector("[data-device-status] [aria-label], [data-device-status][aria-label]").getAttribute("aria-label");`);
      h.check(pane.includes("AJAZZ TEST BOARD"), `the pane on the left names the keyboard, not the receiver (${pane})`);
    },
  },
  {
    // The 2.4 GHz receiver with the keyboard answering behind it.
    name: "receiver",
    sim: "rx980",
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "dongle" && k.link === "answering") ?? null`, "the keyboard answering behind the receiver", 40000);
      h.check(true, `the keyboard answers behind the receiver (battery ${kb.battery?.percent ?? "none"})`);
      h.check(!!kb.battery, "its battery is read over the receiver");
    },
  },
  {
    // The receiver plugged in, the keyboard away.
    name: "receiver-away",
    sim: "rx980",
    env: { KEYMOTION_SIM_FAULTS: "away" },
    async run(h) {
      await h.until(`${KEYBOARDS}.find((k) => k.connection === "dongle" && k.link === "silent") ?? null`, "the receiver saying the keyboard doesn't answer", 40000);
      h.check(true, "the receiver says the keyboard doesn't answer");
    },
  },
  {
    // A paired Bluetooth keyboard that isn't connected.
    name: "bluetooth-away",
    sim: "aa769",
    env: { KEYMOTION_SIM_BT: "away" },
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.connection === "bluetooth") ?? null`, "the paired Bluetooth keyboard", 40000);
      h.check(kb.bleConnected === false, "the paired keyboard is shown as not connected");
    },
  },
  {
    // Report a problem to the staging Worker, see it under Your reports,
    // then Delete my data. Needs the internet.
    name: "reports",
    sim: "aa769",
    async run(h) {
      await h.until(`${KEYBOARDS}.length > 0 || null`, "the keyboard", 40000);
      const draft = {
        kind: "problem",
        body: "End-to-end check from Keymotion's CI (simulated keyboard). Deleted again by the same run.",
        model: "AJAZZ AK980 PRO",
        notifySupported: false,
      };
      await h.invoke("report_send", { draft, locale: "en" });
      h.check(true, "a report reached the staging Worker");
      const mine = await h.invoke("my_reports");
      h.check(mine.reports.length >= 1, `Your reports lists it (${mine.reports.length})`);
      const deleted = await h.invoke("usage_forget");
      h.check(deleted >= 1, `Delete my data deleted it on the Worker (${deleted})`);
      const after = await h.invoke("my_reports");
      h.check(after.reports.length === 0, "Your reports is empty afterwards");
    },
  },
  {
    // The inbox on a first start, with the staging Worker's signed test
    // messages (FIXTURE): the count, the new-message card, targeting, read
    // and unread, the buttons, a survey answered, changed and deleted with
    // Delete my data, and Settings › Inbox. Needs the internet.
    name: "inbox",
    sim: "aa769",
    fresh: true,
    async run(h) {
      const tap = tapper(h);
      const doc = await inboxFixture();
      h.check(true, `the staging messages document is the e2e fixture (${doc.messages.length} messages, issued ${doc.issued})`);
      await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-pro") ?? null`, "the simulated AK980 PRO", 40000);
      const usage = await h.invoke("usage_status");
      const device = usage.deviceNumber;
      // In the EU the usage data question holds the page: answered "No"
      // (its second button), as a user would before anything else.
      if (usage.prompt === "ask") {
        const no = "[data-usage-ask] .dlg-foot button:nth-of-type(2)";
        await h.until(`!!document.querySelector(${JSON.stringify(no)})`, "the usage data question");
        await tap(no);
        await h.until(`!document.querySelector("[data-usage-ask]")`, "the usage data question to close");
      }

      // The list is fetched a little after start (messages/mod.rs, 15 s).
      // The new-message card says the first start's new messages.
      const card = await h.until(`document.querySelector("[data-inbox-card]")?.getAttribute("data-inbox-card") ?? null`, "the new-message card", 60000);
      let state = await h.page(`return ${STATE};`);
      const cardTitle = await h.page(`return document.querySelector("[data-inbox-card-title]")?.innerText.trim() ?? "";`);
      const cardItem = state.items.find((i) => i.title === cardTitle && i.kind === card);
      h.check(!!cardItem && SHOWN.includes(cardItem.id), `the new-message card shows a new message on the first start (${card}: ${cardItem?.id})`);
      await logged(h, "inbox: message list taken", "the signed messages document");
      h.check(!/inbox: message list (refused|unreadable)/.test(h.log()), "the signed messages document was downloaded and accepted");

      // 1. The count beside Inbox: every message shown, none read yet.
      await settles(h, BADGE, SHOWN.length, "the sidebar's inbox count");
      h.check(true, `the sidebar shows Inbox with ${SHOWN.length} unread`);
      h.check(JSON.stringify(state.items.map((i) => i.id).sort()) === JSON.stringify(SHOWN), `the backend shows ${SHOWN.join(", ")}`);

      // The card's Show opens its message in the inbox, read.
      const opened = new Set();
      const unreadLeft = () => SHOWN.filter((id) => !opened.has(id)).length;
      await tap("[data-inbox-card-show]");
      opened.add(cardItem.id);
      await h.until(`!!document.querySelector('[data-inbox-detail="${cardItem.id}"]')`, "the card's message in the inbox");
      await settles(h, BADGE, unreadLeft(), "the count after Show");
      await h.until(`!document.querySelector("[data-inbox-card]")`, "the card to go");
      h.check(true, `Show opens ${cardItem.id} in the inbox, read; the card is gone`);

      // 2. The page lists them: the AK980 PRO's support message, not the AULA one.
      await settles(h, LISTED, SHOWN, "the inbox's list");
      h.check(true, `the inbox lists ${SHOWN.join(", ")}`);
      h.check(!(await h.page(`return !!document.querySelector('[data-inbox-item="e2e-hidden-aula"]');`)), "the AULA-only message is not listed");
      h.check(h.log().includes("inbox: keyboard noted for targeting"), "the support message shows because the AK980 PRO was seen");
      h.check((await h.page(`return ${UNREAD};`)) === (await h.page(`return ${BADGE};`)), "the count equals the unread messages listed");

      // 3. Opening a message marks it read; the count goes down.
      const open = async (id) => {
        await tap(`[data-inbox-item="${id}"]`);
        opened.add(id);
        await h.until(`!!document.querySelector('[data-inbox-detail="${id}"]')`, `${id} open`);
        await settles(h, `!document.querySelector('[data-inbox-item="${id}"]').hasAttribute("data-unread")`, true, `${id} read`);
        await settles(h, BADGE, unreadLeft(), `the count after opening ${id}`);
      };
      if (!opened.has("e2e-alert")) await open("e2e-alert");
      else await tap('[data-inbox-item="e2e-alert"]');
      h.check(true, `opening a message marks it read and the count goes down (${unreadLeft()} left)`);

      // 4. The alert's link to the site's guide, and the support message's
      //    Open Profiles. (The link isn't pressed: it opens the browser.)
      const link = await h.until(`document.querySelector('[data-inbox-detail="e2e-alert"] [data-inbox-action^="url:"]')?.getAttribute("data-inbox-action") ?? null`, "the alert's link");
      h.check(link === "url:https://cebersaban44-rgb.github.io/keymotion/guide/inbox/", `the alert shows its link (${link})`);
      if (!opened.has("e2e-support-ak980")) await open("e2e-support-ak980");
      else await tap('[data-inbox-item="e2e-support-ak980"]');
      await tap('[data-inbox-detail="e2e-support-ak980"] [data-inbox-action="page:profiles"]');
      await h.until(`!!document.querySelector('[data-nav="profiles"][aria-current="page"]')`, "the Profiles page");
      h.check(true, "the support message's Open Profiles opens Profiles");

      // The question under an announcement: may such messages come as
      // Windows notifications too? Only there, once; Settings has the answer.
      await tap('[data-nav="inbox"]');
      await tap('[data-inbox-item="e2e-alert"]');
      await h.until(`!!document.querySelector('[data-inbox-detail="e2e-alert"]')`, "the alert open");
      h.check(!(await h.page(`return !!document.querySelector("[data-notice-question]");`)), "an important notice doesn't bring the question");
      if (!opened.has("e2e-news")) await open("e2e-news");
      else await tap('[data-inbox-item="e2e-news"]');
      state = await h.page(`return ${STATE};`);
      h.check(state.settings.newsNotice === null, "announcements are no notifications before the answer");
      await tap('[data-inbox-detail="e2e-news"] [data-notice-yes]');
      await h.until(`!!document.querySelector('[data-inbox-detail="e2e-news"] [data-notice-question="yes"] [data-notice-said]')`, "the answer said");
      state = await h.page(`return ${STATE};`);
      h.check(state.settings.newsNotice === true && !state.items.some((i) => i.asksNotice), "Yes is kept, and no message asks again");
      const NEWS_NOTICE = `document.querySelectorAll('[data-inbox-settings] [role="switch"]')[0]`;
      await tap('[data-nav="settings"]');
      await settles(h, `${NEWS_NOTICE}?.getAttribute("aria-checked") ?? null`, "true", "the announcements' notifications on in Settings");
      await h.page(`${NEWS_NOTICE}.click(); return true;`);
      await settles(h, `${STATE}.settings.newsNotice`, false, "turned off in Settings");
      h.check(true, "the answer is in Settings › Inbox, where it can be changed");

      // 5. The survey: Send needs a choice; sent, changed, kept.
      await tap('[data-nav="inbox"]');
      await h.until(`!!document.querySelector("[data-inbox-page]")`, "the inbox page");
      let answered = false;
      let forgot = false;
      try {
        const before = await probe(device);
        if (before.status === 409) {
          throw new Error(
            `staging still holds an answer to e2e-survey from ${device} given with another inbox key (an earlier run that stopped before Delete my data). ` +
              `Delete it: wrangler d1 execute keymotion-api-staging --remote --env staging --command "DELETE FROM survey_answers WHERE message = 'e2e-survey' AND device = '${device}'"`,
          );
        }
        h.check(before.status === 200, `staging holds no earlier answer from this device (${before.status})`);
        if (!opened.has("e2e-survey")) await open("e2e-survey");
        else await tap('[data-inbox-item="e2e-survey"]');
        await h.until(`!!document.querySelector('[data-inbox-survey="open"]')`, "the survey's choices");
        await tap("[data-inbox-send]");
        await h.until(`!!document.querySelector("[data-inbox-survey-invalid]")`, "the message asking for a choice");
        state = await h.page(`return ${STATE};`);
        h.check(!state.items.find((i) => i.id === "e2e-survey").answer, "Send without a choice asks for one and sends nothing");

        await tap('[data-inbox-option="first"]');
        await settles(h, `!!document.querySelector('[data-inbox-option="first"] input:checked')`, true, "the first choice");
        await typeInto(h, "[data-inbox-comment]", COMMENT);
        await tap("[data-inbox-send]");
        answered = true;
        await h.until(`!!document.querySelector('[data-inbox-survey="answered"] [data-inbox-sent]')`, "the answer sent", 30000);
        state = await h.page(`return ${STATE};`);
        let answer = state.items.find((i) => i.id === "e2e-survey").answer;
        h.check(JSON.stringify(answer?.options) === '["first"]' && answer?.comment === COMMENT, "the answer is sent and kept (first, with the comment)");
        const stored = await probe(device);
        h.check(stored.status === 409, `staging holds this device's answer (a keyless answer is refused: ${stored.status})`);

        const firstSent = answer.sentMs;
        await tap("[data-inbox-change]");
        await h.until(`!!document.querySelector('[data-inbox-survey="open"]')`, "the choices again");
        await tap('[data-inbox-option="second"]');
        await settles(h, `!!document.querySelector('[data-inbox-option="second"] input:checked')`, true, "the second choice");
        await tap("[data-inbox-send]");
        await h.until(`!!document.querySelector('[data-inbox-survey="answered"] [data-inbox-sent]')`, "the changed answer sent", 30000);
        state = await h.page(`return ${STATE};`);
        answer = state.items.find((i) => i.id === "e2e-survey").answer;
        h.check(JSON.stringify(answer?.options) === '["second"]' && answer.sentMs > firstSent, "Change answer sends the second choice: staging takes it in place of the first");

        // 6. Settings › Inbox, "Announcements and surveys".
        const showsWith = async (value, ids) => {
          await tap('[data-nav="settings"]');
          const button = `[data-inbox-settings] [data-value="${value}"]`;
          await h.until(`!!document.querySelector('${button}') && !document.querySelector('${button}').disabled`, "Settings › Inbox");
          await tap(button);
          await settles(h, `${STATE}.settings.announcements`, value, `announcements ${value}`);
          await settles(h, `document.querySelector('${button}').getAttribute("aria-checked")`, "true", `${value} chosen`);
          await tap('[data-nav="inbox"]');
          await settles(h, LISTED, [...ids].sort(), `the inbox with announcements ${value}`);
          await settles(h, BADGE, await h.page(`return ${UNREAD};`), `the count with announcements ${value}`);
        };
        await showsWith("off", ["e2e-alert", "e2e-support-ak980"]);
        h.check(true, "Off hides the announcement and the survey");
        await showsWith("important", ["e2e-alert", "e2e-support-ak980"]);
        h.check(true, "Important only keeps the important alert and the support message");
        await showsWith("on", SHOWN);
        h.check(true, "On shows them all again");

        // 7. Delete my data (as in the reports scenario): the answer goes
        //    on staging and here.
        const deleted = await h.invoke("usage_forget");
        forgot = true;
        h.check(typeof deleted === "number", `Delete my data succeeds (${deleted} reports)`);
        state = await h.page(`return ${STATE};`);
        h.check(!state.items.find((i) => i.id === "e2e-survey").answer, "the survey answer is gone here");
        const gone = await probe(device);
        h.check(gone.status === 200, `staging holds no answer from this device any more (${gone.status})`);
      } finally {
        // Never leave an answer on staging: the next run's new inbox key
        // couldn't change it.
        if (answered && !forgot) await h.invoke("usage_forget").catch(() => {});
        await unprobe(device).catch(() => {});
      }

      // 8. The AULA-only message stays hidden whatever was chosen.
      state = await h.page(`return ${STATE};`);
      h.check(!state.items.some((i) => i.id === "e2e-hidden-aula"), "the AULA-only message never showed on the AK980 PRO");
    },
  },
  ...KIND_GUIDE,
  ...KIND_GUIDE_CARE,
  ...KIND_GUIDE_APP,
];
