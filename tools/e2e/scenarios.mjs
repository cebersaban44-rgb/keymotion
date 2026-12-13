// The end-to-end scenarios (run.mjs). Each one names the simulated keyboard
// (`sim`, the KEYMOTION_SIM value; `env` adds faults) and checks what the
// user would see. `short` scenarios run on pull requests, all of them at
// night. Texts are checked through data attributes, not words, so the
// runner's Windows language doesn't matter.

const KEYBOARDS = `(await window.__TAURI_INTERNALS__.invoke("keyboards"))`;

/** Wait for the app's log to contain `needle`. */
async function logged(h, needle, what, timeoutMs = 30000) {
  const end = Date.now() + timeoutMs;
  while (Date.now() < end) {
    if (h.log().includes(needle)) return true;
    await h.sleep(500);
  }
  throw new Error(`timed out waiting for ${what} in the app's log`);
}

export const SCENARIOS = [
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
      await h.until(`!!document.querySelector('[data-trial-card="new-firmware"]')`, "the new-firmware card");
      h.check(true, "the new-firmware card asks for help testing");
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
    // A known model nobody has tried: everything that writes is locked.
    name: "v2pro",
    sim: "aa8802",
    short: true,
    async run(h) {
      const kb = await h.until(`${KEYBOARDS}.find((k) => k.modelId === "ajazz-ak980-v2-pro") ?? null`, "the simulated AK980 V2 PRO", 40000);
      h.check(!!kb.trial, "the keyboard is marked as not tried yet");
      await h.until(`!!document.querySelector('[data-trial-card="untested"]')`, "the untried-model card");
      h.check(true, "the untried-model card offers the test guide");
      let refused = "";
      try {
        await h.invoke("sync_clock");
      } catch (e) {
        refused = String(e);
      }
      h.check(/not tried on this keyboard yet/.test(refused), `a write is refused until the guide opens it (${refused.slice(0, 80)})`);
    },
  },
  {
    // A keyboard Keymotion doesn't know.
    name: "mk87",
    sim: "aa-mk87",
    short: true,
    async run(h) {
      const list = await h.until(`(await window.__TAURI_INTERNALS__.invoke("unsupported_keyboards")).length ? true : null`, "the unknown keyboard", 40000);
      h.check(list === true, "the unknown keyboard is caught");
      await h.until(`!!document.querySelector('[data-catch-card="unknown"]')`, "the We don't know this keyboard yet card");
      h.check(true, "the card offers Send details");
      const known = await h.invoke("keyboards");
      h.check(known.length === 0, "nothing is offered as a supported keyboard");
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
];
