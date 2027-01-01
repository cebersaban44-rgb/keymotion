import { describe, expect, it } from "vitest";
import {
  handle,
  REPORTS_PER_COUNTRY_PER_DAY,
  REPORTS_PER_COUNTRY_PER_HOUR,
  REPORTS_PER_DAY,
  REPORTS_PER_DEVICE_PER_DAY,
  REPORTS_PER_HOUR,
  update,
  USAGE_BATCHES_PER_DEVICE_PER_DAY,
  type Env,
} from "../src/index";
import { purge } from "../src/inbox";
import { cardNotEnough, checkEvents, checkReport, sha256Hex } from "../src/validate";
import { compareVersions, parseVersion } from "../src/version";
import { fakeD1, fakeEvents } from "./fakes";

const UA = { "user-agent": "Keymotion/1.4.0 (Windows)" };
const app = { device: "KM-7Q4F-K2XM", version: "1.4.0", channel: "github", locale: "tr" } as const;

function env() {
  const events = fakeEvents();
  return { env: { DB: fakeD1(), EVENTS: events, STAGE: "test", INBOX_REPO: "o/inbox" } satisfies Env, events };
}

const post = (path: string, body: unknown, headers: Record<string, string> = UA) =>
  new Request(`https://api.test${path}`, { method: "POST", headers: { ...headers, "content-type": "application/json" }, body: JSON.stringify(body) });

describe("events", () => {
  type Row = { device: string; day: string; country: string; events: string };
  const rows = async (db: D1Database) => (await db.prepare("SELECT device, day, country, events FROM usage_batches ORDER BY id").all<Row>()).results;
  const batch = (events: unknown[], device: string = app.device) => post("/v1/events", { v: 1, ...app, device, consent: "yes", events });
  const DAY1 = new Date("2026-12-28T09:00:00Z");
  const DAY2 = new Date("2026-12-29T09:00:00Z");

  it("keeps every event of a batch, as it came", async () => {
    const { env: e, events } = env();
    const full = Array.from({ length: 50 }, (_, i) => ({ name: "guide-step", feature: "macros", value: `ajazz-ak820-pro/1.14:macros:n${i}` }));
    expect((await handle(batch(full), e, DAY1)).status).toBe(200);
    const [row] = await rows(e.DB);
    expect(JSON.parse(row.events)).toEqual(full);
    expect(row).toMatchObject({ device: app.device, day: "2026-12-28", country: "" });
    expect(events.points).toHaveLength(50);
  });

  it("keeps a batch sent again once a day, and the same one on another day", async () => {
    const { env: e } = env();
    const same = [{ name: "active", value: "none" }];
    for (const at of [DAY1, DAY1, DAY2]) expect((await handle(batch(same), e, at)).status).toBe(200);
    expect((await rows(e.DB)).map((r) => r.day)).toEqual(["2026-12-28", "2026-12-29"]);
  });

  it("keeps only what the checks let through, and nothing for an empty batch", async () => {
    const { env: e } = env();
    await handle(batch([{ name: "keystrokes" }, { name: "active", value: "known" }]), e, DAY1);
    await handle(batch([{ name: "keystrokes" }]), e, DAY1);
    expect((await rows(e.DB)).map((r) => r.events)).toEqual(['[{"name":"active","value":"known"}]']);
  });

  it("stops keeping a device's batches past its share, and still takes them", async () => {
    const { env: e, events } = env();
    for (let i = 0; i < USAGE_BATCHES_PER_DEVICE_PER_DAY + 3; i++) {
      expect((await handle(batch([{ name: "error", value: `e${i}` }]), e, DAY1)).status).toBe(200);
    }
    await handle(batch([{ name: "active" }], "KM-0000-0000"), e, DAY1);
    const kept = await rows(e.DB);
    expect(kept.filter((r) => r.device === app.device)).toHaveLength(USAGE_BATCHES_PER_DEVICE_PER_DAY);
    expect(kept.some((r) => r.device === "KM-0000-0000")).toBe(true);
    expect(events.points).toHaveLength(USAGE_BATCHES_PER_DEVICE_PER_DAY + 4);
  });

  it("asks the app to send again when the batch can't be kept, and counts nothing", async () => {
    const { env: e, events } = env();
    await e.DB.prepare("DROP TABLE usage_batches").run();
    expect((await handle(batch([{ name: "active" }]), e, DAY1)).status).toBe(503);
    expect(events.points).toHaveLength(0);
  });

  it("deletes a batch after 90 days", async () => {
    const { env: e } = env();
    await handle(batch([{ name: "active" }]), e, DAY1);
    await purge(e.DB, new Date(DAY1.getTime() + 89 * 86_400_000));
    expect(await rows(e.DB)).toHaveLength(1);
    await purge(e.DB, new Date(DAY1.getTime() + 91 * 86_400_000));
    expect(await rows(e.DB)).toHaveLength(0);
  });

  it("accepts known events and writes one point each, without the IP", async () => {
    const { env: e, events } = env();
    const req = post("/v1/events", { v: 1, ...app, consent: "yes", events: [{ name: "active", value: "known" }, { name: "feature", feature: "lighting.effect", bucket: "5m-30m" }] });
    const res = await handle(req, e);
    expect(res.status).toBe(200);
    expect(events.points).toHaveLength(2);
    expect(events.points[1].blobs?.slice(0, 3)).toEqual(["feature", "lighting.effect", "5m-30m"]);
    expect(JSON.stringify(events.points)).not.toMatch(/\d+\.\d+\.\d+\.\d+.*\d+\.\d+\.\d+\.\d+/);
  });

  it("refuses unknown names, features, fields and devices", () => {
    // A name or feature id this Worker doesn't know is left out, never stored; the rest is kept.
    const newer = checkEvents({
      v: 1, ...app, consent: "yes",
      events: [{ name: "keystrokes" }, { name: "feature", feature: "not.a.feature" }, { name: "active", value: "known" }],
    });
    expect(newer.ok && newer.value.events).toEqual([{ name: "active", value: "known" }]);
    expect(newer.skipped).toBe(2);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "has spaces" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "feature", feature: "C:\\Users\\x" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "feature" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "active", path: "C:\\Users\\x" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", user: "x", events: [{ name: "active" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", device: "KM-ILOU-0000", events: [{ name: "active" }] }).ok).toBe(false);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "error", value: "has spaces in it" }] }).ok).toBe(false);
    // The connection a keyboard was on: one of three, nothing else.
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "connection", value: "bluetooth" }] }).ok).toBe(true);
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "connection", value: "AK980 PRO-1" }] }).ok).toBe(false);
    // The inbox's counts (the app's tally::INBOX_EVENTS), with a message id.
    for (const name of ["inbox.open", "inbox.action", "survey.answer", "inbox.answer"]) {
      const r = checkEvents({ v: 1, ...app, consent: "yes", events: [{ name, value: "2026-12-15-tip-profiles" }] });
      expect(r.ok).toBe(true);
      if (r.ok) expect(r.value.events.length).toBe(1);
    }
    const odd = checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "connection" }, { name: "connection", value: "usb2" }, { name: "active", value: "known" }] });
    expect(odd.ok && odd.value.events.map((e) => e.name)).toEqual(["active"]);
    // Updates, notifications and how the app ran: only values from the lists.
    const listed = [
      ["update", "found"], ["update", "done"], ["update", "failed-keyboard-busy"], ["update", "mode-auto"],
      ["notice", "shown-reply"], ["notice", "quiet-support"], ["notice", "clicked-several"], ["notice", "off-app"], ["notice", "off-windows"],
      ["run", "window"], ["run", "tray"], ["run", "sign-in"],
      ["read-only", "identity"], ["read-only", "light"],
    ].map(([name, value]) => ({ name, value }));
    const all = checkEvents({ v: 1, ...app, consent: "yes", events: listed });
    expect(all.ok && all.value.events).toEqual(listed);
    const unlisted = [
      { name: "update" }, { name: "update", value: "1.4.3" }, { name: "update", value: "failed-" },
      { name: "notice", value: "shown" }, { name: "notice", value: "shown-2026-12-15-tip-profiles" }, { name: "notice", value: "off" },
      { name: "run", value: "Window" }, { name: "run", value: "KM-0000-0000" },
      { name: "read-only" }, { name: "read-only", value: "effect-mode" }, { name: "read-only", value: "19-FF-FF-FF" },
    ];
    const rest = checkEvents({ v: 1, ...app, consent: "yes", events: [...unlisted, { name: "active", value: "known" }] });
    expect(rest.ok && rest.value.events).toEqual([{ name: "active", value: "known" }]);
    expect(rest.skipped).toBe(unlisted.length);
    // Catching keyboards and the test guide (plan Konu 3.2, 4.5, 11).
    const caught = [
      { name: "seen", value: "untested/0C45:8802/1.29/usb/3fa9c1d2e4/y/AJAZZ_AK980_V2_PRO" },
      { name: "feature-map", feature: "macros", value: "ajazz-ak980-v2-pro/1.29/usb:untested" },
      { name: "feature-off", feature: "macros", value: "untested" },
      { name: "guide-step", feature: "macros", value: "ajazz-ak980-v2-pro/1.29:macros:failed-stuck" },
    ];
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: caught }).ok).toBe(true);
    for (const name of ["feature-map", "feature-off", "guide-step"]) {
      expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name, value: "untested" }] }).ok, name).toBe(false);
    }
    expect(checkEvents({ v: 1, ...app, consent: "yes", events: [{ name: "seen", value: "unknown/0C45:8047/1.19/usb/ab/n/AJAZZ KEYBOARD" }] }).ok).toBe(false);
  });

  it("refuses events while Analytics Engine is not bound", async () => {
    const { env: e } = env();
    const res = await handle(post("/v1/events", { v: 1, ...app, consent: "yes", events: [{ name: "active" }] }), { ...e, EVENTS: undefined });
    expect(res.status).toBe(503);
  });

  it("drops card-only consent from the asking countries and needs a consent field", async () => {
    const { env: e, events } = env();
    const req = new Request("https://api.test/v1/events", {
      method: "POST",
      headers: { ...UA, "content-type": "application/json" },
      body: JSON.stringify({ v: 1, ...app, consent: "card", events: [{ name: "active" }] }),
    });
    Object.defineProperty(req, "cf", { value: { country: "PL" } });
    expect(await (await handle(req, e)).json()).toEqual({ ok: true, stored: 0 });
    expect(events.points).toHaveLength(0);
    expect(checkEvents({ v: 1, ...app, events: [{ name: "active" }] }).ok).toBe(false);
  });

  it("drops card-only consent where Cloudflare can't tell the country (unknown, Tor), keeps it elsewhere", async () => {
    const cases: [string | undefined, number][] = [[undefined, 0], ["", 0], ["XX", 0], ["T1", 0], ["US", 1], ["TR", 1]];
    for (const [country, stored] of cases) {
      const { env: e, events } = env();
      const req = post("/v1/events", { v: 1, ...app, consent: "card", events: [{ name: "active" }] });
      if (country !== undefined) Object.defineProperty(req, "cf", { value: { country } });
      expect(await (await handle(req, e)).json(), String(country)).toMatchObject({ ok: true, stored });
      expect(events.points, String(country)).toHaveLength(stored);
    }
    expect(cardNotEnough("PL")).toBe(true);
    expect(cardNotEnough("us")).toBe(true);
    // A "yes" counts wherever it is sent from.
    const { env: e, events } = env();
    const yes = post("/v1/events", { v: 1, ...app, consent: "yes", events: [{ name: "active" }] });
    Object.defineProperty(yes, "cf", { value: { country: "T1" } });
    expect((await handle(yes, e)).status).toBe(200);
    expect(events.points).toHaveLength(1);
  });

  it("only answers the app", async () => {
    const { env: e } = env();
    const res = await handle(post("/v1/events", { v: 1, ...app, consent: "yes", events: [{ name: "active" }] }, { "user-agent": "curl/8" }), e);
    expect(res.status).toBe(403);
    expect((await handle(new Request("https://api.test/v1/health"), e)).status).toBe(200);
  });
});

describe("reports and replies", () => {
  const inboxKey = "k".repeat(43);
  const report = async (body = "Lights stay off after saving.") => ({
    v: 1, ...app, inboxHash: await sha256Hex(inboxKey), kind: "problem", body, errorKey: "err.save",
  });

  it("stores a report once per day for the same text and limits per device", async () => {
    const { env: e } = env();
    const first = await (await handle(post("/v1/reports", await report()), e)).json<{ id: number }>();
    expect(first.id).toBe(1);
    const again = await (await handle(post("/v1/reports", await report()), e)).json<{ duplicate?: boolean }>();
    expect(again.duplicate).toBe(true);
    for (let i = 1; i < REPORTS_PER_DEVICE_PER_DAY; i++) {
      expect((await handle(post("/v1/reports", await report(`text ${i}`)), e)).status).toBe(200);
    }
    expect((await handle(post("/v1/reports", await report("one too many")), e)).status).toBe(429);
  });

  const NOW = new Date("2026-12-16T12:00:00Z");
  const from = async (e: Env, country: string | undefined, extra: Record<string, unknown> = {}, now = NOW) => {
    const req = post("/v1/reports", { ...(await report()), ...extra });
    if (country !== undefined) Object.defineProperty(req, "cf", { value: { country } });
    return (await handle(req, e, now)).status;
  };
  const device = (i: number) => `KM-0000-${String(i).padStart(4, "0")}`;
  const counted = async (e: Env, name: string) =>
    (await e.DB.prepare("SELECT value FROM counters WHERE name = ?1 AND day = '2026-12-16'").bind(name).first<{ value: number }>())?.value ?? 0;
  const count = (e: Env, name: string, value: number) =>
    e.DB.prepare("INSERT INTO counters (name, day, value) VALUES (?1, '2026-12-16', ?2) ON CONFLICT (name, day) DO UPDATE SET value = excluded.value").bind(name, value).run();

  it("a device refused over and over uses up none of what everyone shares", async () => {
    const { env: e } = env();
    for (let i = 0; i < REPORTS_PER_HOUR + 10; i++) expect(await from(e, "PL", { body: `text ${i}` })).toBe(i < REPORTS_PER_DEVICE_PER_DAY ? 200 : 429);
    expect(await counted(e, "reports-day")).toBe(REPORTS_PER_DEVICE_PER_DAY);
    expect(await from(e, "PL", { device: device(1) })).toBe(200);
  });

  it("one sender making up device numbers uses up only its country's part", async () => {
    const { env: e } = env();
    const hour = (n: number) => new Date(NOW.getTime() + n * 3600_000);
    let taken = 0;
    for (let h = 0; h < 6; h++) {
      let now = 0;
      for (let i = 0; i < REPORTS_PER_COUNTRY_PER_HOUR + 5; i++) if ((await from(e, "FR", { device: device(h * 100 + i) }, hour(h))) === 200) now++;
      expect(now).toBeLessThanOrEqual(REPORTS_PER_COUNTRY_PER_HOUR);
      taken += now;
      expect(await from(e, "TR", { device: device(9000 + h) }, hour(h)), "another country").toBe(200);
    }
    expect(taken).toBe(REPORTS_PER_COUNTRY_PER_DAY);
    expect(await counted(e, "reports-day")).toBe(REPORTS_PER_COUNTRY_PER_DAY + 6);
    // A small part of the day's and the hour's total.
    expect(REPORTS_PER_COUNTRY_PER_DAY / REPORTS_PER_DAY).toBeLessThanOrEqual(1 / 5);
    expect(REPORTS_PER_COUNTRY_PER_HOUR / REPORTS_PER_HOUR).toBeLessThanOrEqual(1 / 3);
  });

  it("reports from where Cloudflare can't tell share one part", async () => {
    const { env: e } = env();
    await count(e, "reports-country-day:XX", REPORTS_PER_COUNTRY_PER_DAY);
    for (const country of [undefined, "", "XX", "T1"]) expect(await from(e, country), String(country)).toBe(503);
    expect(await from(e, "PL")).toBe(200);
  });

  it("a busy hour or day uses up no device's own limit", async () => {
    const { env: e } = env();
    for (const [name, max] of [["reports-hour:2026-12-16T12", REPORTS_PER_HOUR], ["reports-day", REPORTS_PER_DAY]] as const) {
      await count(e, name, max);
      for (let i = 0; i <= REPORTS_PER_DEVICE_PER_DAY; i++) expect(await from(e, "PL", { body: `text ${i}` })).toBe(503);
      await count(e, name, 0);
    }
    expect(await from(e, "PL")).toBe(200);
  });

  it("holds the limits when reports arrive together", async () => {
    const { env: e } = env();
    const same = await Promise.all(Array.from({ length: 30 }, (_, i) => from(e, "PL", { body: `text ${i}` })));
    expect(same.filter((s) => s === 200)).toHaveLength(REPORTS_PER_DEVICE_PER_DAY);
    expect(await counted(e, "reports-day")).toBe(REPORTS_PER_DEVICE_PER_DAY);
  });

  it("gives replies only to the inbox key's holder", async () => {
    const { env: e } = env();
    await handle(post("/v1/reports", await report()), e);
    await e.DB.prepare("INSERT INTO replies (report_id, created_at, comment_id, body) VALUES (1, '2026-12-13T10:00:00Z', 99, 'Fixed in 1.4.1')").run();
    const mine = await (await handle(post("/v1/inbox/mine", { device: app.device, key: inboxKey }), e)).json<{ items: { reply: string }[] }>();
    expect(mine.items[0].reply).toBe("Fixed in 1.4.1");
    const other = await (await handle(post("/v1/inbox/mine", { device: app.device, key: "x".repeat(43) }), e)).json<{ items: unknown[] }>();
    expect(other.items).toHaveLength(0);
  });

  it("checks report fields", async () => {
    expect(checkReport({ ...(await report()), kind: "spam" }).ok).toBe(false);
    expect(checkReport({ ...(await report()), body: "x".repeat(70 * 1024) }).ok).toBe(false);
    expect(checkReport({ ...(await report()), email: "not an address" }).ok).toBe(false);
    expect(checkReport({ ...(await report()), ip: "1.2.3.4" }).ok).toBe(false);
  });

  it("takes a mistake in the translation with its text alone", async () => {
    const wrong = {
      v: 1, ...app, inboxHash: await sha256Hex(inboxKey), kind: "translation", locale: "ru", notifySupported: false,
      body: "Page: lighting\n\nIn their words:\n«…» → «…»",
    };
    expect(checkReport(wrong).ok).toBe(true);
    for (const [k, v] of Object.entries({ model: "AK980 PRO", firmware: "3.01", fingerprint: "a".repeat(64), errorKey: "err.save", email: "x@y.co" })) {
      expect(checkReport({ ...wrong, [k]: v })).toEqual({ ok: false, error: `field ${k}` });
    }
    // No diagnostics come with it, so it is short; a problem may be longer.
    expect(checkReport({ ...wrong, body: "x".repeat(16 * 1024) }).ok).toBe(true);
    expect(checkReport({ ...wrong, body: "x".repeat(16 * 1024 + 1) })).toEqual({ ok: false, error: "body too large" });
    expect(checkReport({ ...wrong, kind: "problem", body: "x".repeat(16 * 1024 + 1) }).ok).toBe(true);
  });

  it("stops taking reports while paused", async () => {
    const { env: e } = env();
    await e.DB.prepare("INSERT INTO switches (name, on_since) VALUES ('reports_paused', '2026-12-13')").run();
    expect((await handle(post("/v1/reports", await report()), e)).status).toBe(503);
  });
});

describe("inbox", () => {
  it("serves the signed document as stored, or nothing", async () => {
    const { env: e } = env();
    expect((await handle(new Request("https://api.test/v1/inbox", { headers: UA }), e)).status).toBe(204);
    await e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('inbox', '{\"v\":1}', 'c2ln', 'now')").run();
    const doc = await (await handle(new Request("https://api.test/v1/inbox", { headers: UA }), e)).json<{ body: string; sig: string }>();
    expect(doc).toEqual({ body: '{"v":1}', sig: "c2ln" });
  });

  it("serves the signed recognition table apart from the notice list", async () => {
    const { env: e } = env();
    const get = (path: string) => handle(new Request(`https://api.test${path}`, { headers: UA }), e);
    await e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('inbox', '{\"v\":1}', 'aW5ib3g=', 'now')").run();
    expect((await get("/v1/recognition")).status).toBe(204);
    await e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('recognition', '{\"v\":1,\"usb\":[]}', 'cmVj', 'now')").run();
    expect(await (await get("/v1/recognition")).json()).toEqual({ body: '{"v":1,"usb":[]}', sig: "cmVj" });
    expect(await (await get("/v1/inbox")).json()).toEqual({ body: '{"v":1}', sig: "aW5ib3g=" });
    expect((await handle(new Request("https://api.test/v1/recognition", { method: "POST", headers: UA }), e)).status).toBe(404);
  });

  it("serves a document with fields it doesn't know, such as kind, exactly as signed", async () => {
    const { env: e } = env();
    const get = async (path: string) => (await handle(new Request(`https://api.test${path}`, { headers: UA }), e)).json<{ body: string; sig: string }>();
    const docs = {
      inbox: '{"v":1,"kind":"inbox","issued":"2026-12-14T00:00:00Z","minVersion":null,"pause":[],"note":"Güncelleme  ✓ \\"quoted\\""}',
      recognition: '{"v":1, "kind":"recognition", "issued":"2026-12-14T00:00:00Z", "usb":[]}',
    };
    for (const [name, body] of Object.entries(docs)) {
      await e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES (?1, ?2, 'c2ln', 'now')").bind(name, body).run();
    }
    expect((await get("/v1/inbox")).body).toBe(docs.inbox);
    expect((await get("/v1/recognition")).body).toBe(docs.recognition);
  });
});

describe("errors", () => {
  // D1 failing every query, as when the database can't be reached.
  const broken = async () => {
    throw new Error("D1_ERROR: storage unavailable");
  };
  const down = { prepare: () => ({ bind() { return this; }, first: broken, all: broken, run: broken }) } as unknown as D1Database;

  it("answers 503, not 400, when storage fails, and keeps 400 and 413 for what the app got wrong", async () => {
    const e: Env = { DB: down, EVENTS: fakeEvents(), STAGE: "test", INBOX_REPO: "o/inbox" };
    const key = "k".repeat(43);
    const report = { v: 1, ...app, inboxHash: await sha256Hex(key), kind: "problem", body: "Lights stay off." };
    for (const req of [
      post("/v1/reports", report),
      post("/v1/events", { v: 1, ...app, consent: "yes", events: [{ name: "active" }] }),
      post("/v1/inbox/mine", { device: app.device, key }),
      post("/v1/forget", { device: app.device, key }),
      new Request("https://api.test/v1/inbox", { headers: UA }),
      new Request("https://api.test/v1/update/latest.json?bucket=5", { headers: { "user-agent": "tauri-plugin-updater/2.9" } }),
    ]) {
      const res = await handle(req, e);
      expect(res.status, new URL(req.url).pathname).toBe(503);
      expect(await res.json()).toEqual({ ok: false, error: "unavailable" });
    }
    const cut = new Request("https://api.test/v1/reports", { method: "POST", headers: { ...UA, "content-type": "application/json" }, body: '{"v":1,' });
    expect((await handle(cut, e)).status).toBe(400);
    expect((await handle(post("/v1/reports", { ...report, kind: "spam" }), e)).status).toBe(400);
    expect((await handle(post("/v1/forget", { device: app.device, key: "short" }), e)).status).toBe(400);
    expect((await handle(post("/v1/reports", { ...report, body: "x".repeat(90 * 1024) }), e)).status).toBe(413);
  });
});

describe("staged updates", () => {
  const manifest = JSON.stringify({ version: "1.4.1", platforms: {} });
  const serving = (text: string) => (async () => new Response(text, { status: 200 })) as unknown as typeof fetch;
  const ask = (db: D1Database, bucket: string, version?: string, text = manifest) =>
    update(db, new URL(`https://api.test/v1/update/latest.json?bucket=${bucket}${version === undefined ? "" : `&version=${version}`}`), serving(text));
  const rollout = (db: D1Database, percent: string) =>
    db.prepare("INSERT INTO meta (name, value) VALUES ('rollout_percent', ?1) ON CONFLICT (name) DO UPDATE SET value = excluded.value").bind(percent).run();
  const notices = (db: D1Database, body: string) =>
    db.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('inbox', ?1, 'c2ln', 'now') ON CONFLICT (name) DO UPDATE SET body = excluded.body").bind(body).run();

  it("serves everyone by default and only the rollout's share once one is set", async () => {
    const { env: e } = env();
    expect(await (await ask(e.DB, "99")).text()).toBe(manifest);
    await rollout(e.DB, "10");
    expect((await ask(e.DB, "9")).status).toBe(200);
    expect((await ask(e.DB, "10")).status).toBe(204);
    expect((await ask(e.DB, "abc")).status).toBe(400);
    expect((await ask(e.DB, "100")).status).toBe(400);
    expect((await ask(e.DB, "9", "latest")).status).toBe(400);
  });

  it("never holds back a version below the notice list's minVersion", async () => {
    const { env: e } = env();
    await rollout(e.DB, "0");
    await notices(e.DB, '{"v":1,"kind":"inbox","minVersion":"1.4.1","pause":[]}');
    expect(await (await ask(e.DB, "99", "1.4.0")).text()).toBe(manifest);
    expect((await ask(e.DB, "99", "1.4.1-beta.1")).status).toBe(200);
    // 1.4.0 doesn't say its version: it is offered the update too.
    expect((await ask(e.DB, "99")).status).toBe(200);
    // Supported versions wait for their share, as before.
    const newer = JSON.stringify({ version: "1.4.2" });
    expect((await ask(e.DB, "99", "1.4.1", newer)).status).toBe(204);
    // A list that sets no lowest version, or can't be read, holds as if there were none.
    for (const body of ['{"v":1,"minVersion":null}', '{"v":1,"minVersion":"soon"}', "null", "{not json"]) {
      await notices(e.DB, body);
      expect((await ask(e.DB, "99", "1.4.0")).status, body).toBe(204);
    }
  });

  it("never offers a version that isn't newer than the app's", async () => {
    const { env: e } = env();
    const cases: [string | undefined, string, number][] = [
      ["1.4.0", "1.4.1", 200],
      ["1.4.1", "1.4.1", 204],
      ["1.4.2", "1.4.1", 204],
      ["1.10.0", "1.9.9", 204],
      ["1.9.9", "v1.10.0", 200],
      ["1.5.0-beta.1", "1.4.9", 204],
      ["1.5.0-beta.1", "1.5.0", 200],
      // An app that doesn't say its version is 1.4.0 or later.
      [undefined, "1.4.0", 204],
      [undefined, "1.3.1", 204],
    ];
    for (const [have, offered, status] of cases) {
      expect((await ask(e.DB, "0", have, JSON.stringify({ version: offered }))).status, `${have} offered ${offered}`).toBe(status);
    }
    // Not even to one the notice list no longer supports.
    await notices(e.DB, '{"v":1,"minVersion":"2.0.0"}');
    await rollout(e.DB, "0");
    expect((await ask(e.DB, "0", "1.4.1")).status).toBe(204);
    // A manifest without a version it can compare: the updater asks GitHub itself.
    for (const text of ["{}", "null", "<html>", '{"version":"new"}']) expect((await ask(e.DB, "0", "1.4.0", text)).status, text).toBe(502);
  });

  it("orders versions as semver does", () => {
    const order = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1", "1.1.0", "2.0.0"];
    const v = order.map((t) => parseVersion(t)!);
    for (let i = 0; i < v.length; i++) {
      for (let j = 0; j < v.length; j++) expect(Math.sign(compareVersions(v[i], v[j])), `${order[i]} ${order[j]}`).toBe(Math.sign(i - j));
    }
    for (const bad of ["1.4", "1.4.0.0", "", " 1.4.0", "1.4.0-", null, 140]) expect(parseVersion(bad), String(bad)).toBeNull();
  });

  it("answers the updater's own user agent, and fails over when GitHub can't be read", async () => {
    const { env: e } = env();
    // Share 0: answered without asking GitHub (no network in tests).
    await e.DB.prepare("INSERT INTO meta (name, value) VALUES ('rollout_percent', '0')").run();
    const res = await handle(new Request("https://api.test/v1/update/latest.json?bucket=5", { headers: { "user-agent": "tauri-plugin-updater/2.9" } }), e);
    expect(res.status).toBe(204);
    const down = (async () => new Response("", { status: 503 })) as unknown as typeof fetch;
    const fresh = env().env;
    expect((await update(fresh.DB, new URL("https://api.test/v1/update/latest.json?bucket=5"), down)).status).toBe(502);
  });
});
