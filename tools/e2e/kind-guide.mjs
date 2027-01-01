// The test guide for the kinds of keyboard nobody of the project has
// (app/src/components/KindGuide.tsx), for scenarios.mjs: to the end, given up
// halfway at every step, the cable out at every step, an unexpected answer at
// every button, and "Didn't work" in the middle. `browser` scenarios have the
// stand-in's backend (app/src/lib/mockGuide.ts), which tells what it was asked
// for and what is still changed on the keyboard; those with `sim` go through
// the app itself and its simulated keyboard (device/guided_tests.rs looks at
// what reached that one).

import { KIND_RISKS } from "../../app/src/lib/kindGuideRules.ts";

/** Each kind's steps, and what its buttons ask for. */
const BUTTONS = {
  max: {
    ask: ["ask"],
    light: [],
    effect: ["light-dimmer", "light-steady", "light-back"],
    cable: [],
    live: ["live-show"],
    perKey: ["paint-esc", "light-back"],
    keymap: ["key-change", "key-back"],
    macros: ["macro-put", "macro-back"],
  },
  v108: {
    ask: ["ask"],
    light: [],
    effect: ["light-steady", "light-dimmer", "light-back"],
    cable: [],
    live: ["live-show"],
    perKey: ["paint-esc", "light-back"],
    keymap: ["key-change", "key-back"],
    macros: ["macro-put", "macro-back"],
  },
  v2: {
    ask: ["ask"],
    backup: ["backup"],
    effect: ["light-same light-dimmer", "light-other", "light-back compare"],
    cable: [],
    keymap: ["key-change", "key-back"],
    macros: ["macro-put", "macro-back"],
    perKey: ["paint-esc", "paint-back"],
  },
  old: { light: [], effect: ["light-steady", "light-dimmer", "light-back"], cable: [], keymap: ["key-change", "key-back"] },
};
const WAYS = ["effect", "live", "perKey", "keymap", "macros"];
/** `TrialInfo.key` of the stand-ins. */
const KEYS = { max: "ajazz-ak820-max@0.37", v108: "ajazz-ak108-v2@0.29", v2: "ajazz-ak820-v2@1.00", old: "ajazz-ak820@0.08" };
const MANNER = { max: "colors", v108: "colors", v2: "reads", old: "oneColor" };
const UNREAD = { max: ["colors", "keys"], v108: ["light", "colors", "keys"], v2: [], old: ["light", "all-keys"] };
/** What its owner is told before a button of the step is pressed. */
const LOST = { max: ["perKey", "keymap", "macros"], v108: ["light", "perKey", "keymap", "macros"], v2: [], old: ["light", "keymap"] };
const QUESTIONS = { max: ["painted", "keys", "broken"], v108: ["painted", "keys", "broken"], v2: ["painted", "keys", "broken"], old: ["keys", "broken"] };

/** What a scenario does with the guide, by what its owner sees. `quiet`:
 *  nobody changes the light with the keyboard's own keys. */
function guide(h, kind, quiet = false) {
  const at = (sel) => JSON.stringify(sel);
  const see = (sel, what = sel, ms) => h.until(`!!document.querySelector(${at(sel)})`, `${kind}: ${what}`, ms);
  const gone = (sel, what = sel) => h.until(`!document.querySelector(${at(sel)})`, `${kind}: ${what} to go`);
  const press = async (sel, ms) => {
    await see(`${sel}:not([disabled])`, sel, ms);
    await h.click(`${sel}:not([disabled])`);
  };
  const g = {
    see,
    gone,
    press,
    shows: (screen) => see(`[data-guide-panel="${screen}"]`, `the guide at "${screen}"`),
    next: () => press("[data-guide-next]"),
    /** The macro left on Page Down by a step given up is seen off first. */
    ready: async () => {
      if (await h.page(`return !document.querySelector("[data-kind-press]") && !!document.querySelector('[data-kind-off="ask"]');`)) {
        await h.page(`document.querySelector("[data-kind-box]").dispatchEvent(new KeyboardEvent("keydown", { code: "PageDown", bubbles: true })); return true;`);
        await see('[data-kind-press="0"]:not([disabled]), [data-kind-agree]', "the step from its beginning");
      }
    },
    button: async (i = 0) => {
      await g.ready();
      // The macro on Page Down itself is accepted apart.
      if (await h.page(`return document.querySelector("[data-kind-agree]")?.checked === false;`)) await press("[data-kind-agree]");
      await press(Object.keys(BUTTONS[kind]).length && (await h.page(`return !!document.querySelector('[data-kind-press="0"]');`)) ? `[data-kind-press="${i}"]` : "[data-kind-press]");
      // Until it is done: the next one is free, or the answer is asked for.
      await h.until(`!document.querySelector('[data-kind-press] .animate-spin')`, `${kind}: button ${i + 1} to finish`);
    },
    key: (code) => h.page(`window.dispatchEvent(new KeyboardEvent("keydown", { code: ${at(code)}, bubbles: true })); return true;`),
    answer: async (r) => {
      await press(`[data-guide-result="${r}"]`);
      await see("[data-guide-next]:not([disabled])", `an answer of "${r}"`);
    },
    read: async () => {
      await press("[data-guide-start]");
      await g.shows("read");
      h.check(await h.page(`return document.querySelector("[data-guide-next]").disabled;`), `${kind}: the guide doesn't begin before the risk is accepted`);
      for (const q of QUESTIONS[kind]) await press(`[data-kind-question="${q}"] [data-value="no"]`);
      h.check(await h.page(`return document.querySelector("[data-guide-next]").disabled;`), `${kind}: nor with the questions alone`);
      await press("[data-kind-accept]");
      await g.next();
    },
    /** What the owner does on a step before its buttons. */
    light: async () => {
      if (kind === "max" && !quiet) await see('[data-kind-ok="heard"]', "the light heard from the keyboard");
      else {
        if (kind === "max") await press("[data-kind-list]");
        // Not while the keyboard is still asked what it is.
        await see("[data-kind-pick]:not([disabled]) option:nth-child(3)", "the list of lights");
        await h.page(`const s = document.querySelector("[data-kind-pick]"); const v = s.options[2].value;
          Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(s, v); s.dispatchEvent(new Event("change", { bubbles: true })); return true;`);
        await see('[data-kind-ok="picked"]', "the light picked from the list");
      }
    },
    /** The guide opened again at `step`. The first time since the page was
     *  loaded, its owner says first which light is on. */
    arrives: async (step) => {
      await h.until(`["light", ${at(step)}].includes(document.querySelector("[data-guide-panel]")?.dataset.guidePanel)`, `${kind}: the guide at "${step}", or asking for the light first`);
      if (step === "light" || (await h.page(`return document.querySelector("[data-guide-panel]").dataset.guidePanel;`)) === step) return;
      const how = await h.until(
        `document.querySelector('[data-kind-confirm]:not([disabled])') ? "noted" : document.querySelector('[data-kind-ok="heard"]') ? "heard" : document.querySelector("[data-kind-pick]:not([disabled]) option:nth-child(3)") ? "list" : null`,
        `${kind}: its light, before "${step}"`,
      );
      if (how === "noted") await press("[data-kind-confirm]");
      else await g.light();
      await g.next();
      await g.shows(step);
    },
  };
  return g;
}

/** The stand-in's side. */
function standIn(h) {
  const plug = (what) => h.page(`window.__ksMockPlug(${JSON.stringify(what)}); return true;`);
  return {
    sent: () => h.page(`return [...window.__ksMockGuide.sent];`),
    changed: () => h.page(`return [...window.__ksMockGuide.changed];`),
    fault: (f) => h.page(`window.__ksMockGuide.fault = ${JSON.stringify(f)}; return true;`),
    out: () => plug("none"),
    in: () => plug(null),
  };
}

/** Open the page with the guide left at `at`, everything before it answered;
 *  without `at`, as on the first day. `answers`: to the questions, where not
 *  "no". */
async function load(h, kind, at, query = "", answers = {}) {
  const steps = Object.keys(BUTTONS[kind]);
  const before = at === "done" ? steps : at ? steps.slice(0, steps.indexOf(at)) : [];
  const book = at && {
    [KEYS[kind]]: {
      model: "AK820",
      firmware: null,
      steps,
      manner: MANNER[kind],
      questions: { ...Object.fromEntries(QUESTIONS[kind].map((q) => [q, "no"])), ...answers },
      accepted: true,
      risks: KIND_RISKS,
      unread: UNREAD[kind],
      at,
      results: Object.fromEntries(before.filter((s) => WAYS.includes(s)).map((s) => [s, "worked"])),
      cable: before.includes("cable") ? "same" : undefined,
      drawing: before.includes("backup") ? "yes" : undefined,
      stops: [],
      later: false,
      shared: false,
    },
  };
  await h.page(`localStorage.removeItem("ks.kindGuide.v1"); ${book ? `localStorage.setItem("ks.kindGuide.v1", ${JSON.stringify(JSON.stringify(book))});` : ""}
    window.__before = true; location.replace(${JSON.stringify(`/?mock=kind&kind=${kind}${query}`)}); return true;`);
  await h.until(`!window.__before && !!document.querySelector('[data-nav="connection"]') && !!window.__ksMockGuide`, `the page for ${kind}, and the stand-in behind it`, 90000);
}

/** Open the guide from the Connection page. */
async function reopen(h, g) {
  await h.click('[data-nav="connection"]');
  await g.press("[data-guide-open]");
  await g.see("[data-kind-guide]", "the guide");
}

/** From the first step to the last. `results`: what each way is answered
 *  with ("worked" where nothing else is said). `before` runs on each step
 *  before its first button. */
async function toTheEnd(h, kind, k, g, results = {}, before = async () => {}, look = async () => {}) {
  await g.read();
  for (const step of Object.keys(BUTTONS[kind])) {
    await g.shows(step);
    const said = await h.page(`return !!document.querySelector('[data-kind-hint="lost"], [data-kind-hint="untold"]');`);
    h.check(said === LOST[kind].includes(step), `${kind}, ${step}: before its first button it says what won't come back, where something won't`);
    await before(step);
    if (step === "light") await g.light();
    if (step === "cable") {
      await k.out();
      await g.see('[data-kind-wait="in"]', "the guide waiting for the cable");
      await k.in();
      await g.press('[data-kind-cable="same"]');
    }
    const buttons = BUTTONS[kind][step];
    for (let i = 0; i < buttons.length; i++) {
      if (step === "macros" && i === 1) {
        // The macro types into the box; it goes again by itself.
        // On a Russian layout: the same keys, other letters.
        await h.page(`const el = document.querySelector("[data-kind-box]"); const letters = "лунмщешщт";
          [..."KEYMOTION"].forEach((c, i) => ["keydown", "keyup"].forEach((on) => el.dispatchEvent(new KeyboardEvent(on, { code: "Key" + c, key: letters[i], bubbles: true })))); return true;`);
        await g.see('[data-kind-ok="macro"]', "the macro's text seen, and the macro gone");
        if (kind !== "v2") {
          await h.page(`document.querySelector("[data-kind-box]").dispatchEvent(new KeyboardEvent("keydown", { code: "PageDown", bubbles: true })); return true;`);
          await g.see('[data-kind-ok="macro-gone"]', "Page Down seen again");
        }
        continue;
      }
      await g.button(i);
      if (step === "keymap" && i === 0) {
        await g.key("PageDown");
        await g.see('[data-kind-hint="key-old"]', "the old key told from the new one");
        await g.key("Pause");
        await g.see('[data-kind-ok="key"]', "Pause seen");
      }
      if (step === "keymap" && i === 1) {
        const worked = () => h.page(`return !document.querySelector('[data-guide-result="worked"]').disabled;`);
        await g.key("Pause");
        await g.see('[data-kind-hint="key-still"]', "that it still acts as Pause");
        h.check(!(await worked()), `${kind}: "Worked" waits until the key is itself again`);
        await g.key("PageDown");
        await g.see('[data-kind-ok="key-back"]', "PgDn seen again");
        h.check(await worked(), `${kind}: then it can be chosen`);
      }
    }
    if (step === "backup") await g.press('[data-value="yes"]');
    if (WAYS.includes(step)) await g.answer(results[step] ?? "worked");
    await g.next();
    // The two looks at a live light, where it works; each can be skipped.
    if (step === "live" && (results.live ?? "worked") === "worked") {
      for (const at of ["alone", "kept"]) {
        await g.shows(at);
        await look(at);
        await g.next();
      }
    }
  }
  await g.shows("done");
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export const KIND_GUIDE = Object.keys(BUTTONS).flatMap((kind) => [
  {
    // All the way through, and what the keyboard was asked for, in order.
    name: `kind-guide-${kind}`,
    browser: `?mock=kind&kind=${kind}`,
    short: true,
    async run(h) {
      const g = guide(h, kind);
      const k = standIn(h);
      await load(h, kind);
      await g.see('[data-trial-card="kind"]', "the card on the Overview");
      h.check((await k.sent()).length === 0, `${kind}: nothing is asked for before the guide`);
      await toTheEnd(h, kind, k, g);
      const sent = (await k.sent()).filter((a) => a !== "stop");
      const expected = Object.entries(BUTTONS[kind]).flatMap(([step, buttons]) => {
        if (step === "light") return { max: [], v108: ["old-light"], old: ["ask", "old-light"] }[kind];
        if (step === "cable") return kind === "v2" ? ["ask", "after-replug"] : ["ask"];
        const asked = buttons.flatMap((b) => b.split(" "));
        // Page Down seen back, where the keyboard can't be asked.
        return step === "macros" && kind !== "v2" ? [...asked, "macro-gone"] : asked;
      });
      h.check(same(sent, expected), `${kind}: each button asked for its own, in order (${sent.join(", ")})`);
      h.check((await k.changed()).length === 0, `${kind}: nothing is left changed`);
      const ways = Object.keys(BUTTONS[kind]).filter((s) => WAYS.includes(s));
      const opened = await h.page(`return document.querySelector("[data-guide-summary-locks]").dataset.opened;`);
      h.check(opened === ways.join(), `${kind}: what worked is open (${opened})`);
      await g.press("[data-guide-close]");
      await g.see('[data-guide-closed="done"]', "the note after it");
      await g.gone("[data-kind-guide]");

      // Once more, with "Didn't work" in the middle and a step skipped.
      if (ways.length < 2) return;
      await load(h, kind);
      await toTheEnd(h, kind, k, g, { [ways[1]]: "failed", [ways[2]]: "skipped" });
      const open = await h.page(`return document.querySelector("[data-guide-summary-locks]").dataset.opened;`);
      h.check(open === ways.filter((_, i) => i !== 1 && i !== 2).join(), `${kind}: a step that didn't work stays locked, and the guide goes on (${open})`);
      h.check((await k.changed()).length === 0, `${kind}: nothing is left changed after it either`);
    },
  },
  {
    // At every step: given up, the cable out, an unexpected answer.
    name: `kind-guide-breaks-${kind}`,
    browser: `?mock=kind&kind=${kind}`,
    short: true,
    async run(h) {
      const g = guide(h, kind);
      const k = standIn(h);
      for (const [step, buttons] of Object.entries(BUTTONS[kind])) {
        await load(h, kind, step);
        await reopen(h, g);
        await g.arrives(step);

        // Given up after each button that leaves something changed.
        for (let i = 0; i < Math.max(1, buttons.length); i++) {
          for (let n = 0; n < Math.min(i, buttons.length); n++) await g.button(n);
          await g.press("[data-guide-cancel]");
          await g.gone("[data-kind-guide]", "the panel");
          h.check((await k.changed()).length === 0, `${kind}, ${step}: given up after ${i} buttons, nothing is left changed`);
          await reopen(h, g);
          await g.shows(step);
        }

        // It can't go back now (another program): the backend does it later.
        if (step === "effect") {
          await g.button(0);
          await k.fault("stop:error");
          await g.press("[data-guide-cancel]");
          await g.see('[data-guide-closed="later"]', "why the light isn't back yet");
          await reopen(h, g);
          await g.shows(step);
        }

        // The cable out after the first button, and in again.
        if (step !== "cable") {
          if (buttons.length > 1) await g.button(0);
          await k.out();
          await g.see('[data-kind-wait="cable"]', "the guide waiting for the cable");
          h.check(await h.page(`return document.querySelector("[data-guide-next]").disabled && !document.querySelector("[data-kind-press]");`), `${kind}, ${step}: no button without the keyboard`);
          await k.in();
          await g.gone('[data-kind-wait="cable"]');
          // A macro on Page Down itself: that it is off again has to be seen.
          const unseen = step === "macros" && kind !== "v2";
          if (buttons.length > 1) await g.see(unseen ? '[data-kind-off="ask"]' : '[data-kind-hint="interrupted-cable"]', "the step starting over");
          await g.arrives(step);
          h.check((await k.changed()).length === 0, `${kind}, ${step}: nothing is left changed by the cable`);
        }

        // An unexpected answer to each thing the step asks for.
        const asked = buttons.flatMap((b, i) => b.split(" ").map((a) => [a, i]));
        for (const [action, i] of asked) {
          await g.shows(step);
          await g.ready();
          for (let n = 0; n < i; n++) await g.button(n);
          await k.fault(`${action}:wrong-answer`);
          await h.click(buttons.length > 1 ? `[data-kind-press="${i}"]` : "[data-kind-press]");
          await g.shows("stopped");
          const sent = (await k.sent()).length;
          h.check(await h.page(`return !document.querySelector("[data-guide-next]") && !document.querySelector("[data-kind-press]") && !!document.querySelector("[data-guide-send]");`), `${kind}, ${step}: ${action} stops the guide, and no button leads on`);
          await g.press("[data-guide-close]");
          await g.gone("[data-kind-guide]", "the panel");
          await reopen(h, g);
          await g.shows("stopped");
          h.check((await k.sent()).length === sent, `${kind}, ${step}: nothing is sent after ${action} stopped it`);
          await k.out();
          await k.in();
          await g.arrives(step);
        }
      }
    },
  },
]);

/** The window goes to the tray, or comes back. */
const hide = (h, away) =>
  h.page(`Object.defineProperty(document, "visibilityState", { value: ${JSON.stringify(away ? "hidden" : "visible")}, configurable: true });
    document.dispatchEvent(new Event("visibilitychange")); return true;`);

export const KIND_GUIDE_CARE = [
  {
    // What the guide must not get wrong: what it says before a button, what it
    // takes for the owner's light, and when something can't have worked.
    name: "kind-guide-care",
    browser: "?mock=kind&kind=max",
    short: true,
    async run(h) {
      const has = (sel) => h.page(`return !!document.querySelector(${JSON.stringify(sel)});`);
      const g = guide(h, "max", true);
      const k = standIn(h);

      // Nothing can be written to the kind yet: no start button anywhere.
      for (const kind of ["v2", "max"]) {
        await load(h, kind, undefined, "&nowriter");
        await g.see('[data-trial-card="known-kind"] [data-trial-send]', `${kind}: the card that only asks for its details`);
        h.check(!(await has("[data-guide-start]")), `${kind}: no guide is offered on it`);
        await h.click('[data-nav="lighting"]');
        await g.see("[data-trial-lock]", `${kind}: why its light can't be saved`);
        h.check(!(await has("[data-trial-lock-start]")), `${kind}: nor there`);
        await h.click('[data-nav="connection"]');
        await h.sleep(300);
        h.check(!(await h.page(`return !!document.querySelector("[data-guide-start], [data-trial-lock-start], [data-guide-entry]");`)), `${kind}: nor on the Connection page`);
        h.check((await k.sent()).length === 0, `${kind}: and nothing is sent`);
      }

      // A light noted in another run of the app is asked about, not taken;
      // painted colors are spoken of before the first effect.
      await load(h, "max", undefined, "&noted&quiet");
      await g.press("[data-guide-start]");
      await g.see('[data-kind-hint="reset-keys"]', "the keys its manual names");
      await g.press('[data-kind-question="painted"] [data-value="unknown"]');
      for (const q of ["keys", "broken"]) await g.press(`[data-kind-question="${q}"] [data-value="no"]`);
      await g.press("[data-kind-accept]");
      await g.next();
      await g.button(0);
      await g.next();
      await g.shows("light");
      await g.see("[data-kind-noted]", "the light noted before");
      h.check((await has('[data-kind-hint="painted-goes"]')) && !(await has("[data-kind-ok]")), "nothing is taken for heard, and painted colors are spoken of");
      h.check(await h.page(`return document.querySelector("[data-guide-next]").disabled;`), "the guide waits for an answer");
      await g.press("[data-kind-confirm]");
      await g.next();
      await g.shows("effect");
      h.check(await has('[data-kind-hint="painted-goes"]'), "again before the first effect");

      // The window goes to the tray in the middle of the step.
      await g.button(0);
      h.check((await k.changed()).includes("light"), "the light is changed");
      await hide(h, true);
      await h.until(`window.__ksMockGuide.changed.size === 0`, "the light sent back behind the hidden window");
      await hide(h, false);
      await g.see('[data-kind-hint="interrupted-window"]', "the step starting over");
      await g.see('[data-kind-press="0"]:not([disabled])', "its first button");
      // The same, and another program is in the way: it doesn't say it's back.
      await g.button(0);
      await k.fault("stop:error");
      await hide(h, true);
      await h.sleep(300);
      await hide(h, false);
      await g.see('[data-kind-hint="interrupted-waits"]', "that it goes back later");

      // Opened again after a restart, behind the light step.
      await load(h, "max", "keymap", "&noted&quiet");
      await reopen(h, g);
      await g.shows("light");
      await g.press("[data-kind-confirm]");
      await g.next();
      await g.shows("keymap");

      // Pause never arrived: "Worked" can't be chosen.
      await g.button(0);
      await g.button(1);
      await g.see("[data-guide-result]", "the question");
      h.check(await h.page(`return document.querySelector('[data-guide-result="worked"]').disabled && !document.querySelector('[data-guide-result="failed"]').disabled;`), "without Pause it can't have worked");
      await g.press("[data-kind-again]");
      await g.button(0);
      await g.key("Pause");
      await g.see('[data-kind-ok="key"]', "Pause seen");
      await g.button(1);
      await g.key("PageDown");
      await g.see('[data-kind-ok="key-back"]', "PgDn seen again");
      await g.answer("worked");

      // Finished in another run of the app, and one step back.
      await load(h, "max", "done", "&noted&quiet");
      await reopen(h, g);
      await g.shows("done");
      await g.press("[data-guide-back]");
      await g.shows("light");
      await g.see("[data-kind-noted]", "the light asked about, not sent");
      h.check((await k.sent()).every((a) => a === "ask" || a === "stop"), "nothing is sent before it is confirmed");

      // Other keys were painted meanwhile: Esc stays as the guide left it.
      await load(h, "v2", "perKey", "&esc");
      await reopen(h, g);
      await g.shows("perKey");
      await g.button(0);
      await g.button(1);
      await g.see('[data-kind-hint="esc-stays"]', "why Esc is still orange");
      await g.see("[data-kind-painted-remove]", "the button it names, in the same step");

      // What couldn't go back yet is said on the Connection page.
      await load(h, "max", "effect", "&waits");
      await h.click('[data-nav="connection"]');
      await g.see('[data-guide-entry] [data-guide-waits="kg.waits.light.tells"]', "the light that is still to go back");
      await g.see('[data-guide-entry] [data-guide-waits="kg.waits.key"]', "and the key");

      // Of the other keyboards no such keys are known.
      for (const kind of ["v108", "old"]) {
        await load(h, kind);
        await guide(h, kind).press("[data-guide-start]");
        await g.see('[data-kind-hint="no-reset-keys"]', `no reset keys on the ${kind}`);
      }
    },
  },
  {
    // A macro that goes onto Page Down itself: accepted apart, and Page Down
    // pressed again afterwards, as the keyboard can't be asked.
    name: "kind-guide-macro",
    browser: "?mock=kind&kind=max",
    short: true,
    async run(h) {
      const g = guide(h, "max", true);
      const k = standIn(h);
      const disabled = (sel) => h.page(`return document.querySelector(${JSON.stringify(sel)}).disabled;`);
      const type = (code, up = true) =>
        h.page(`const el = document.querySelector("[data-kind-box]"); for (const on of ${up ? '["keydown", "keyup"]' : '["keydown"]'}) el.dispatchEvent(new KeyboardEvent(on, { code: ${JSON.stringify(code)}, bubbles: true })); return true;`);
      const types = async (lastUp = true) => {
        const word = [..."KEYMOTION"].map((c) => `Key${c}`);
        for (const [i, code] of word.entries()) await type(code, lastUp || i < word.length - 1);
      };
      const macro = async () => (await k.sent()).filter((a) => /^(macro|key)-/.test(a));
      const open = async (query = "") => {
        await load(h, "max", "macros", `&noted&quiet${query}`);
        await reopen(h, g);
        await g.shows("light");
        await g.press("[data-kind-confirm]");
        await g.next();
        await g.shows("macros");
      };

      await open();
      await g.see('[data-kind-hint="macro-risk"]', "what may stay on the key");
      h.check(await disabled('[data-kind-press="0"]'), "nothing is sent before it is accepted");
      await g.press("[data-kind-agree]");
      await g.button(0);
      await types(false);
      h.check(same(await macro(), ["macro-put"]), "the macro stays while its last key is down");
      await type("KeyN");
      await g.see('[data-kind-off="ask"]', "asked to press Page Down once more");
      h.check(await disabled('[data-guide-result="worked"]'), "it can't have worked before that");
      await type("PageDown");
      await g.see('[data-kind-ok="macro-gone"]', "Page Down again");
      await g.answer("worked");

      // Only the other way takes it off: macros stay locked all the same.
      await open();
      await g.press("[data-kind-agree]");
      await g.button(0);
      await types();
      for (const left of ["still", "other"]) {
        await g.see('[data-kind-off="ask"]', "asked to press Page Down once more");
        await types();
        await g.see(`[data-kind-off="${left}"]`, "the macro is still there");
        await g.press("[data-kind-remove]");
      }
      await g.see('[data-kind-off="ask"]', "asked once more");
      await type("PageDown");
      await g.see('[data-kind-hint="macro-gone-other"]', "Page Down again, and why macros stay locked");
      await g.see("[data-guide-next]:not([disabled])", "the step answered by itself");
      h.check((await macro()).at(-1) === "macro-gone", "the keyboard is no longer noted as unsure");
      h.check((await h.page(`return document.querySelector('[data-guide-result="failed"]').getAttribute("aria-checked");`)) === "true" && (await disabled('[data-guide-result="worked"]')), "that way is not one that worked");

      // It doesn't come off, whatever is tried.
      await open();
      await g.press("[data-kind-agree]");
      await g.button(0);
      await types();
      for (const left of ["still", "other"]) {
        await g.see('[data-kind-off="ask"]', "asked to press Page Down once more");
        await types();
        await g.see(`[data-kind-off="${left}"]`, "the macro is still there");
        await g.press("[data-kind-remove]");
      }
      await g.see('[data-kind-off="ask"]', "asked the last time");
      await types();
      await g.see('[data-kind-off="stuck"] [data-makers-page]', "AJAZZ's own page for it");
      await g.see("[data-guide-next]:not([disabled])", "the step answered by itself");
      h.check((await h.page(`return document.querySelector('[data-guide-result="failed"]').getAttribute("aria-checked");`)) === "true" && (await disabled('[data-guide-result="worked"]')), "it didn't work, and macros stay locked");
      h.check(same(await macro(), ["macro-put", "macro-back", "macro-back", "key-anew"]), `each way once (${(await macro()).join(", ")})`);

      // Gone after the second command only: the pages send one.
      await open();
      await g.button(0);
      await types();
      await g.press("[data-kind-odd]");
      await g.see('[data-kind-off="still"]', "something else came, or nothing");
      await g.press("[data-kind-remove]");
      await g.see('[data-kind-off="ask"]', "asked once more");
      await type("PageDown");
      await g.see('[data-kind-hint="macro-gone-second"]', "why macros stay locked");
      await g.see("[data-guide-next]:not([disabled])", "the step answered by itself");
      h.check(await disabled('[data-guide-result="worked"]'), "the second command is not one that worked");

      // A job given to Page Down in Keymotion is what comes back.
      await open("&job=home");
      await g.button(0);
      await types();
      await g.see("[data-kind-job]", "asked about its own job");
      await type("Home");
      await g.see('[data-kind-ok="macro-gone"]', "its job seen");
      await g.answer("worked");
      await open("&job=mute");
      await g.button(0);
      await types();
      await g.press("[data-kind-job]");
      await g.see('[data-kind-ok="macro-gone"]', "a job the page can't see, said by its owner");
      await g.answer("worked");

      // Its owner gave it a job in AJAZZ's program meanwhile: that one stays.
      await open();
      await g.button(0);
      await types();
      await g.press("[data-kind-mine]");
      await g.see('[data-kind-hint="macro-gone-mine"]', "left as it is");
      await g.see("[data-guide-next]:not([disabled])", "the step answered by itself");
      h.check((await macro()).at(-1) === "macro-gone" && (await disabled('[data-guide-result="worked"]')), "nothing more is sent to it, and macros stay locked");

      // Left before anybody looked: said, and the step opens with that.
      await open();
      await g.button(0);
      await g.press("[data-guide-cancel]");
      await g.see('[data-guide-closed="macro"]', "not said to be back");
      await h.click('[data-nav="connection"]');
      await g.see('[data-guide-waits="macro-unseen"]', "what to look at, on the Connection page");
      await g.press("[data-guide-open]");
      await g.shows("macros");
      await g.see('[data-kind-off="ask"]', "Page Down first");
      h.check(!(await h.page(`return !!document.querySelector("[data-kind-press]");`)), "no second macro before that");
      await types();
      await g.see('[data-kind-off="still"]', "the macro is still there");
      await g.press("[data-kind-remove]");
      await g.see('[data-kind-off="ask"]', "asked once more");
      await type("PageDown");
      await g.see('[data-kind-hint="macro-gone-second"]', "gone now");

      // The app was closed in the middle of it.
      await load(h, "max", "macros", "&noted&quiet&unseen");
      await reopen(h, g);
      await g.shows("macros");
      await g.see('[data-kind-off="ask"]', "Page Down first");
      await type("PageDown");
      await g.see('[data-kind-ok="macro-gone"]', "Page Down again");
      await g.see('[data-kind-press="0"]', "the step from its beginning");
      // Its job in Keymotion is known then too.
      await load(h, "max", "macros", "&noted&quiet&unseen&job=mute");
      await reopen(h, g);
      await g.shows("macros");
      await g.press("[data-kind-job]");
      await g.see('[data-kind-ok="macro-gone"]', "its job seen");
      await g.see('[data-kind-press="0"]', "the step from its beginning");
    },
  },
  {
    // A keyboard that reads back: why the guide stopped, what stays changed,
    // the way out for who changed the keys' settings, and keys another
    // program painted.
    name: "kind-guide-ways-out",
    browser: "?mock=kind&kind=v2",
    short: true,
    async run(h) {
      const g = guide(h, "v2");
      const k = standIn(h);
      const at = async (step, query = "") => {
        await load(h, "v2", step, query);
        await reopen(h, g);
        await g.shows(step);
      };
      const press = async (i) => h.click(`[data-kind-press="${i}"]:not([disabled])`);

      // Only the comparison differs: no lock, and a way on.
      await at("effect");
      await g.button(0);
      await g.button(1);
      await k.fault("compare:magnetic-differs");
      await press(2);
      await g.see('[data-kind-stopped="magnetic-differs"]', "why it stopped");
      h.check(!(await h.page(`return !!document.querySelector("[data-kind-stays]");`)), "nothing is said to stay changed");
      await g.see('[data-kind-again="magnetic-differs"]', "a new backup, as the same one would stop it again");
      h.check(await h.page(`const b = document.querySelector("[data-kind-own-change]"); return b.scrollWidth <= b.clientWidth && b.getBoundingClientRect().right <= b.parentElement.getBoundingClientRect().right;`), "the button fits its panel");
      await g.press("[data-kind-own-change]");
      await g.shows("effect");
      await g.see('[data-kind-press="0"]:not([disabled])', "the step from its beginning");

      // Locked: what stays changed is said, after the cable too.
      await g.button(0);
      await k.fault("light-other:magnetic-changed:forGood");
      await press(1);
      await g.see('[data-kind-stopped="magnetic-changed"] [data-kind-stays="1"] [data-makers-page]', "what stays changed, and where it goes back");
      await k.out();
      await k.in();
      await g.shows("effect");
      await press(0);
      await g.see('[data-kind-stopped="magnetic-changed"] [data-kind-stays="1"]', "still locked, as the keyboard says");
      await g.press("[data-kind-own-change]");
      await g.shows("effect");
      await g.button(0);
      await g.see('[data-kind-press="1"]:not([disabled])', "the step going on");

      // Changed from somewhere else: back to the profile, or the switch.
      await k.fault("light-other:settings-changed:profile");
      await press(1);
      await g.see('[data-kind-stopped="settings-changed"] [data-kind-where="profile"]', "which profile to go back to");
      await k.out();
      await k.in();
      await g.button(0);
      await k.fault("light-other:settings-changed");
      await press(1);
      await g.see('[data-kind-where="switch"]', "the switch on the keyboard");

      // Another program's key colors are in the way until they are taken off.
      await at("perKey", "&elsewhere");
      await g.see("[data-kind-painted]", "the colors in the way");
      h.check(await h.page(`return document.querySelector('[data-kind-press="0"]').disabled && !document.querySelector('[data-guide-result="skipped"]').disabled;`), "Esc isn't painted over them, and the step can be skipped");
      await g.press("[data-kind-painted-remove]");
      h.check(!(await k.sent()).includes("colors-off"), "asked once more first");
      await g.press("[data-kind-painted-yes]");
      await g.see('[data-kind-ok="cleared"]', "the colors gone");
      await g.button(0);
      await g.see('[data-kind-press="1"]:not([disabled])', "Esc painted");

      // Outside the guide: the same way out, and what waits for its profile.
      await load(h, "v2", "effect", "&locked");
      await g.see("[data-own-change]", "the way out on the Overview");
      await load(h, "v2", "effect", "&waits=profile");
      await h.click('[data-nav="connection"]');
      await g.see('[data-guide-waits="kg.waits.profile"]', "which profile to go back to, on the Connection page");
    },
  },
  {
    // What the light does around a live one: seen by its owner, and the
    // keyboard is left alone until they have said it.
    name: "kind-guide-looks",
    browser: "?mock=kind&kind=max&quiet",
    short: true,
    async run(h) {
      const g = guide(h, "max", true);
      const k = standIn(h);
      let from = 0;
      const open = async () => {
        await load(h, "max", "perKey", "&noted&quiet");
        await reopen(h, g);
        await g.shows("light");
        await g.press("[data-kind-confirm]");
        await g.next();
        await g.shows("perKey");
        await g.press("[data-guide-back]");
        await g.shows("kept");
        await g.press("[data-guide-back]");
        await g.shows("alone");
        from = (await k.sent()).length;
      };
      const sent = async () => (await k.sent()).slice(from).filter((a) => a.startsWith("live-") || a.startsWith("light-answer") || a === "stop");

      await open();
      await g.press("[data-kind-look-start]");
      await g.see('[data-kind-wait="lit"]', "the keys lit");
      await g.see('[data-kind-wait="silent"]', "nothing sent", 9000);
      await g.press('[data-kind-look="yes"]', 15000);
      await g.see('[data-kind-ok="seen-yes"]', "what it means");
      h.check(same(await sent(), ["live-alone", "light-answer:returns:yes"]), `only the light and the answer (${(await sent()).join(", ")})`);
      await g.next();

      // The cable comes out because it is asked to.
      await g.shows("kept");
      for (const answer of ["lit", "yes"]) {
        await g.press("[data-kind-look-start]");
        await h.sleep(400);
        await k.out();
        await h.sleep(300);
        h.check(!(await h.page(`return !!document.querySelector('[data-kind-wait="cable"], [data-kind-hint^="interrupted"]');`)), `${answer}: no word of a cable that came out`);
        const before = (await k.sent()).length;
        await k.in();
        await g.see(`[data-kind-look="${answer}"]`, "asked what came on");
        await h.sleep(500);
        h.check((await k.sent()).length === before, `${answer}: nothing is sent before the answer`);
        await g.press(`[data-kind-look="${answer}"]`);
        await g.see(answer === "lit" ? '[data-kind-hint="seen-lit"]' : '[data-kind-ok="seen-yes"]', "what it means");
      }
      await g.next();
      await g.shows("perKey");

      // Left in the middle: the light goes back, also with the cable out.
      await open();
      await g.press("[data-kind-look-start]");
      await g.see('[data-kind-wait="lit"]', "the keys lit");
      await g.press("[data-guide-next]");
      await g.shows("kept");
      await g.press("[data-kind-look-start]");
      await h.sleep(400);
      await k.out();
      await h.sleep(300);
      await g.press("[data-guide-cancel]");
      await g.gone("[data-kind-guide]", "the panel");
      await h.sleep(300);
      h.check(same(await sent(), ["live-alone", "stop", "live-unplug", "stop"]), `ended each time (${(await sent()).join(", ")})`);
    },
  },
];

KIND_GUIDE.push({
  // The older AK820 keeps its changed keys in one list: what goes is said
  // before the button, and who has some says yes to it first.
  name: "kind-guide-all-keys",
  browser: "?mock=kind&kind=old",
  short: true,
  async run(h) {
    const g = guide(h, "old");
    const k = standIn(h);
    await load(h, "old");
    await g.press("[data-guide-start]");
    await g.press('[data-kind-question="keys"] [data-value="no"]');
    await g.gone('[data-kind-hint="keys"]', "nothing said to who changed none");
    await g.press('[data-kind-question="keys"] [data-value="yes"]');
    await g.see('[data-kind-hint="keys"]', "that the step deletes them");

    await load(h, "old", "keymap", "&noted", { keys: "yes" });
    await reopen(h, g);
    await g.arrives("keymap");
    await g.see('[data-kind-hint="lost"] [data-kind-keys-go]', "what goes, and the box to accept it");
    h.check(await h.page(`return document.querySelector('[data-kind-press="0"]').disabled;`), "the button waits for the box");
    await h.click("[data-kind-keys-go]");
    await g.button(0);
    await g.gone('[data-kind-hint="lost"]', "the warning");
    await g.key("Pause");
    await g.button(1);
    await g.see('[data-kind-ok="key"]', "the keys given back");

    // The list gets stuck on its way: what helps, and the other way out.
    await load(h, "old", "keymap", "&noted");
    await reopen(h, g);
    await g.arrives("keymap");
    await g.gone("[data-kind-keys-go]", "the box, for who changed none");
    await k.fault("key-change:write-failed");
    await g.button(0);
    await g.see('[data-kind-stopped="write-failed"]', "the guide stopped");
    await g.see("[data-kind-stop-key]", "the cable");
    await g.see("[data-kind-stop-page]", "AJAZZ's page");
  },
});

/** Kinds with a model file, and their simulated keyboards. */
const SIMS = { max: "shinetek-ak820max", v108: "shinetek-ak108v2", old: "shinetek-ak820", v2: "sparklink-ak820v2" };
const KEYBOARD = `(await window.__TAURI_INTERNALS__.invoke("keyboards")).find((k) => k.facts.guideActs && k.trial)`;

/** The cable of the simulated keyboard. */
const cable = (h) => ({
  out: () => h.invoke("sim_radio", { cable: false, bluetooth: null }),
  in: () => h.invoke("sim_radio", { cable: true, bluetooth: null }),
});

/** Reminders light the keys by themselves once their owner allowed it, and
 *  each costs one of the day's `most`. */
async function alertLights(h, g, most) {
  const now = (want, what) => h.until(`((a) => (a && ${want} ? a : null))(${KEYBOARD}?.alertLights)`, what, 15000);
  const remind = () => h.invoke("reminders_try", { color: [255, 120, 0], sound: false });
  await now('a.state === "off"', "alert lights off at first");
  await h.click('[data-nav="connection"]');
  await g.press('[data-alert-lights="off"] [role="switch"]');
  await g.see("[data-alert-lights-risk]", "the risk before it is turned on");
  await g.press("[data-alert-lights-ok]");
  await g.see('[data-alert-lights="on"]', "the switch on");
  const on = await now('a.state === "on"', "the backend has it");
  h.check(on.used === 0 && on.limit === most && on.agents === most / 2, `none used yet, ${on.limit} a day (${on.used})`);
  await remind();
  await now("a.used === 1", "a reminder lit the keys");
  await remind();
  await h.until(`document.querySelector("[data-alert-lights-used]")?.textContent.trim().startsWith("1 /") || null`, "the page counts it");
  await new Promise((r) => setTimeout(r, 2500));
  const after = await now("a.used > 0", "the count after the second");
  h.check(after.used === 1, `the next one within ten seconds costs nothing (${after.used})`);
  await g.press('[data-alert-lights="on"] [role="switch"]');
  await now('a.state === "off"', "and off again");
}

export const KIND_GUIDE_APP = [
  ...Object.entries(SIMS).map(([kind, sim]) => ({
    // All the way through with the app's own backend: the cable out in the
    // middle of a step, the guide closed in the middle of another.
    name: `kind-guide-app-${kind}`,
    sim,
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARD} ?? null`, "the simulated keyboard", 40000);
      h.check(kb.trial.standing === "untested" && kb.trial.open.length === 0, `nothing is open on it (${kb.modelName}, firmware ${kb.firmware})`);
      const g = guide(h, kind, true);
      const k = cable(h);
      await g.see('[data-trial-card="kind"]', "the card on the Overview");
      const ways = Object.keys(BUTTONS[kind]).filter((s) => WAYS.includes(s));
      // A backup can be put back once every way it writes has worked; the
      // others have none.
      if (kind === "v2") ways.push("restore");
      const before = async (step) => {
        if (step === "effect") {
          await g.button(0);
          await k.out();
          await g.see('[data-kind-wait="cable"]', "the guide waiting for the cable");
          await k.in();
          await g.see('[data-kind-hint="interrupted-cable"]', "the step starting over");
          // Off the cable its light may have been changed.
          if (kind !== "v2") await g.shows("light");
          await g.arrives(step);
        }
        if (["perKey", "keymap", "macros"].includes(step)) {
          await g.button(0);
          await g.press("[data-guide-cancel]");
          // A macro on Page Down itself: nobody has seen yet that it is off.
          await g.see(`[data-guide-closed="${step === "macros" && kind !== "v2" ? "macro" : "undone"}"]`, "what it changed sent back");
          await reopen(h, g);
          await g.shows(step);
        }
      };
      // One look each; "no" leaves the daily limit as it is.
      const look = async (at) => {
        if (at !== (kind === "max" ? "alone" : "kept")) return;
        await g.press("[data-kind-look-start]");
        if (at === "kept") {
          await h.until(`!!document.querySelector('[data-guide-panel="kept"] [aria-current="step"]')`, "the keys lit");
          await h.sleep(1500);
          await k.out();
          await k.in();
        }
        await g.see('[data-kind-look="no"]', "what its owner saw", 30000);
        await g.press('[data-kind-look="no"]');
        await g.see('[data-kind-ok="seen-no"]', "the answer taken");
      };
      await toTheEnd(h, kind, k, g, {}, before, look);
      const now = await h.until(`${KEYBOARD} ?? null`, "the keyboard after the guide");
      h.check(same([...now.trial.open].sort(), [...ways].sort()), `what worked is open, and nothing else (${now.trial.open.join(", ")})`);
      await g.press("[data-guide-close]");
      await g.see('[data-guide-closed="done"]', "the note after it");
      if (ways.includes("live")) await alertLights(h, g, kind === "max" ? 20 : 10);
    },
  })),
  {
    // It doesn't answer: the guide stops at its first question, and stays
    // stopped until the cable was out.
    name: "kind-guide-app-silent",
    sim: SIMS.max,
    env: { KEYMOTION_SIM_FAULTS: "silent" },
    short: true,
    async run(h) {
      await h.until(`${KEYBOARD} ?? null`, "the simulated keyboard", 40000);
      const g = guide(h, "max", true);
      await g.read();
      await g.shows("ask");
      await g.press("[data-kind-press]");
      await g.see('[data-guide-panel="stopped"]', "the guide stopped", 20000);
      h.check(await h.page(`return !document.querySelector("[data-guide-next]") && !!document.querySelector("[data-guide-send]");`), "no button leads on, and the answer can be sent");
      await g.press("[data-guide-close]");
      await reopen(h, g);
      await g.shows("stopped");
      const now = await h.until(`${KEYBOARD} ?? null`, "the keyboard");
      h.check(now.trial.open.length === 0, "nothing is open on it");
    },
  },
];
