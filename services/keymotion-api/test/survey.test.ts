// The inbox's messages document and survey answers (gelen kutusu plan §4).

import { describe, expect, it } from "vitest";
import { findSurvey, handle, SURVEY_ANSWERS_PER_DEVICE_PER_DAY, SURVEY_ANSWERS_PER_HOUR, type Env } from "../src/index";
import { purge, SURVEY_ANSWER_DAYS } from "../src/inbox";
import { checkSurvey, MAX_SURVEY_BYTES, sha256Hex } from "../src/validate";
import { fakeD1, fakeEvents } from "./fakes";

const UA = { "user-agent": "Keymotion/1.4.0 (Windows)" };
const KEY = "k".repeat(43);
const NOW = new Date("2026-12-16T12:00:00Z");
const DAY_MS = 86_400_000;

const fresh = (): Env => ({ DB: fakeD1(), EVENTS: fakeEvents(), STAGE: "test", INBOX_REPO: "o/inbox" });
const get = (e: Env, path: string, headers: Record<string, string> = UA) => handle(new Request(`https://api.test${path}`, { headers }), e, NOW);
const post = (e: Env, path: string, body: unknown, now = NOW) =>
  handle(
    new Request(`https://api.test${path}`, {
      method: "POST",
      headers: { ...UA, "content-type": "application/json" },
      body: typeof body === "string" ? body : JSON.stringify(body),
    }),
    e,
    now,
  );

const answer = (extra: Record<string, unknown> = {}) => ({
  device: "KM-7Q4F-K2XM",
  key: KEY,
  message: "2026-12-15-survey-next",
  options: ["weather"],
  comment: "More colours, please.",
  lang: "tr",
  app: "1.4.0",
  ...extra,
});

const rows = async (e: Env) =>
  (
    await e.DB.prepare("SELECT device, message, key_hash, options, comment, lang, app, created_at, updated_at FROM survey_answers ORDER BY id").all<{
      device: string;
      message: string;
      key_hash: string | null;
      options: string;
      comment: string | null;
      lang: string;
      app: string;
      created_at: string;
      updated_at: string;
    }>()
  ).results;

const publish = (e: Env, doc: unknown) =>
  e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('messages', ?1, 'c2ln', 'now')")
    .bind(typeof doc === "string" ? doc : JSON.stringify(doc))
    .run();

const messagesDoc = (closes: unknown, survey = true) => ({
  v: 1,
  kind: "messages",
  issued: "2026-12-15T10:00:00Z",
  messages: [
    { id: "2026-12-15-tip-profiles", type: "news", title: { en: "Tip", tr: "İpucu" }, body: { en: "…", tr: "…" } },
    {
      id: "2026-12-15-survey-next",
      type: "survey",
      title: { en: "Next?", tr: "Sırada ne?" },
      body: { en: "…", tr: "…" },
      ...(survey ? { survey: { question: { en: "?", tr: "?" }, kind: "single", options: [{ id: "weather", label: { en: "W", tr: "H" } }], comment: true, closes } } : {}),
    },
  ],
});

/** The ten options of the survey most tests answer. */
const OPTIONS = ["weather", "lighting", "focus", "a", "b-2", "3", "b", "c", "d", "changed"];
const surveyMessage = (id: string, kind: string, options: string[] | undefined, closes = "2099-12-31T23:59:59Z") => ({
  id,
  type: "survey",
  title: { en: "?", tr: "?" },
  body: { en: "…", tr: "…" },
  survey: {
    question: { en: "?", tr: "?" },
    kind,
    ...(options ? { options: options.map((o) => ({ id: o, label: { en: o, tr: o } })) } : {}),
    comment: true,
    closes,
  },
});
/** The signed messages document the answers below are for. */
const surveysDoc = () => ({
  v: 1,
  kind: "messages",
  issued: "2026-12-15T10:00:00Z",
  messages: [
    surveyMessage("2026-12-15-survey-next", "multi", OPTIONS),
    ...["2027-01-20-survey-other", "other-survey", "keyless-survey", "theirs"].map((id) => surveyMessage(id, "multi", ["weather", "lighting"])),
  ],
});
/** A Worker serving that document. */
const ready = async (): Promise<Env> => {
  const e = fresh();
  await publish(e, surveysDoc());
  return e;
};

describe("messages document", () => {
  it("answers 204 when there is none, with the same cache header", async () => {
    const e = fresh();
    const res = await get(e, "/v1/messages");
    expect(res.status).toBe(204);
    expect(res.headers.get("cache-control")).toBe("public, max-age=300");
  });

  it("serves the signed text byte for byte, cached for 5 minutes", async () => {
    const e = fresh();
    // Spacing, escapes and non-ASCII exactly as signed: the signature covers these bytes.
    const body =
      '{"v":1, "kind":"messages","issued":"2026-12-15T10:00:00Z","messages":[{"id":"a","type":"news","title":{"en":"Hi \\"there\\"","tr":"Merhaba  ✓ ğüşİ"},"body":{"en":"a\\n\\nb","tr":"ç"},"zh":"配置"}]}';
    await publish(e, body);
    const res = await get(e, "/v1/messages");
    expect(res.status).toBe(200);
    expect(res.headers.get("cache-control")).toBe("public, max-age=300");
    expect(res.headers.get("content-type")).toBe("application/json; charset=utf-8");
    const doc = await res.json<{ body: string; sig: string }>();
    expect(doc).toEqual({ body, sig: "c2ln" });
    expect(Buffer.from(doc.body, "utf8").equals(Buffer.from(body, "utf8"))).toBe(true);
  });

  it("keeps the notice list uncached and apart from the messages", async () => {
    const e = fresh();
    await publish(e, '{"v":1}');
    const inbox = await get(e, "/v1/inbox");
    expect(inbox.status).toBe(204);
    expect(inbox.headers.get("cache-control")).toBe("no-store");
    await e.DB.prepare("INSERT INTO public_docs (name, body, sig, updated_at) VALUES ('inbox', '{\"v\":2}', 'aW5ib3g=', 'now')").run();
    const res = await get(e, "/v1/inbox");
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(await res.json()).toEqual({ body: '{"v":2}', sig: "aW5ib3g=" });
    expect(await (await get(e, "/v1/messages")).json()).toEqual({ body: '{"v":1}', sig: "c2ln" });
  });

  it("only answers the app, and only to GET", async () => {
    const e = fresh();
    await publish(e, '{"v":1}');
    expect((await get(e, "/v1/messages", { "user-agent": "curl/8" })).status).toBe(403);
    expect((await get(e, "/v1/messages", {})).status).toBe(403);
    expect((await post(e, "/v1/messages", {})).status).toBe(404);
  });
});

describe("survey answers", () => {
  it("stores a valid answer", async () => {
    const e = await ready();
    const res = await post(e, "/v1/survey", answer());
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ ok: true });
    expect(await rows(e)).toEqual([
      {
        device: "KM-7Q4F-K2XM",
        message: "2026-12-15-survey-next",
        key_hash: await sha256Hex(KEY),
        options: '["weather"]',
        comment: "More colours, please.",
        lang: "tr",
        app: "1.4.0",
        created_at: NOW.toISOString(),
        updated_at: NOW.toISOString(),
      },
    ]);
  });

  it("takes several options, no comment, no key, and 500 characters of comment counted as the app counts them", async () => {
    const e = await ready();
    expect((await post(e, "/v1/survey", answer({ options: ["a", "b-2", "3"], comment: null }))).status).toBe(200);
    expect((await post(e, "/v1/survey", answer({ device: "KM-0000-0001", key: undefined, comment: undefined }))).status).toBe(200);
    expect((await post(e, "/v1/survey", answer({ device: "KM-0000-0002", key: null, comment: "   " }))).status).toBe(200);
    expect((await post(e, "/v1/survey", answer({ device: "KM-0000-0003", comment: "😀".repeat(500) }))).status).toBe(200);
    const stored = await rows(e);
    expect(stored.map((r) => [r.options, r.comment, r.key_hash === null])).toEqual([
      ['["a","b-2","3"]', null, false],
      ['["weather"]', null, true],
      ['["weather"]', null, true],
      ['["weather"]', "😀".repeat(500), false],
    ]);
  });

  it("refuses what the app must not send, with 400 (413 when too large)", async () => {
    const e = await ready();
    const bad: [string, unknown][] = [
      ["device", answer({ device: "KM-ILOU-0000" })],
      ["device missing", answer({ device: undefined })],
      ["key short", answer({ key: "short" })],
      ["key not text", answer({ key: 5 })],
      ["message upper case", answer({ message: "Survey" })],
      ["message leading dash", answer({ message: "-survey" })],
      ["message too long", answer({ message: "a".repeat(81) })],
      ["message with a slash", answer({ message: "a/b" })],
      ["options empty", answer({ options: [] })],
      ["options not a list", answer({ options: "weather" })],
      ["eleven options", answer({ options: Array.from({ length: 11 }, (_, i) => `o${i}`) })],
      ["option repeated", answer({ options: ["a", "a"] })],
      ["option upper case", answer({ options: ["Weather"] })],
      ["option too long", answer({ options: ["a".repeat(41)] })],
      ["option empty", answer({ options: [""] })],
      ["option not text", answer({ options: [1] })],
      ["comment too long", answer({ comment: "x".repeat(501) })],
      ["comment not text", answer({ comment: 5 })],
      ["lang", answer({ lang: "turkish" })],
      ["app", answer({ app: "latest" })],
      ["unknown field", answer({ email: "a@b.co" })],
      ["not an object", [answer()]],
    ];
    for (const [what, body] of bad) {
      const res = await post(e, "/v1/survey", body);
      expect(res.status, what).toBe(400);
    }
    expect((await post(e, "/v1/survey", '{"device":')).status).toBe(400);
    expect((await post(e, "/v1/survey", answer({ comment: "x".repeat(MAX_SURVEY_BYTES) }))).status).toBe(413);
    expect(await rows(e)).toEqual([]);
    expect(checkSurvey(answer({ options: Array.from({ length: 10 }, (_, i) => `o${i}`) })).ok).toBe(true);
    expect(checkSurvey(answer({ message: "a".repeat(80) })).ok).toBe(true);
    expect(checkSurvey(answer({ options: ["a".repeat(40)] })).ok).toBe(true);
  });

  it("replaces the device's answer when it answers again, keeping when it first answered", async () => {
    const e = await ready();
    await post(e, "/v1/survey", answer());
    const later = new Date(NOW.getTime() + 3600_000);
    expect((await post(e, "/v1/survey", answer({ options: ["lighting", "focus"], comment: null, lang: "en", app: "1.4.1" }), later)).status).toBe(200);
    // Another survey from the same device is a row of its own.
    expect((await post(e, "/v1/survey", answer({ message: "2027-01-20-survey-other" }), later)).status).toBe(200);
    const stored = await rows(e);
    expect(stored).toHaveLength(2);
    expect(stored[0]).toMatchObject({
      options: '["lighting","focus"]',
      comment: null,
      lang: "en",
      app: "1.4.1",
      created_at: NOW.toISOString(),
      updated_at: later.toISOString(),
    });
  });

  it("lets only the inbox key that answered change the answer", async () => {
    const e = await ready();
    await post(e, "/v1/survey", answer({ key: null, options: ["a"] }));
    // A keyless answer is taken over by the first key that answers.
    expect((await post(e, "/v1/survey", answer({ options: ["b"] }))).status).toBe(200);
    const other = await post(e, "/v1/survey", answer({ key: "z".repeat(43), options: ["c"] }));
    expect(other.status).toBe(409);
    expect((await post(e, "/v1/survey", answer({ key: null, options: ["d"] }))).status).toBe(409);
    const stored = await rows(e);
    expect(stored.map((r) => [r.options, r.key_hash])).toEqual([['["b"]', await sha256Hex(KEY)]]);
  });

  it("answers 410 once the signed document says the survey closed", async () => {
    const e = fresh();
    await publish(e, messagesDoc("2026-12-16T11:59:59Z"));
    const res = await post(e, "/v1/survey", answer());
    expect(res.status).toBe(410);
    expect(await res.json()).toEqual({ ok: false, error: "closed" });
    expect(await rows(e)).toEqual([]);
    // The same second it closes counts as closed; another survey isn't touched.
    const exact = fresh();
    await publish(exact, { ...messagesDoc(NOW.toISOString()), messages: [...messagesDoc(NOW.toISOString()).messages, surveyMessage("open-survey", "single", ["weather"])] });
    expect((await post(exact, "/v1/survey", answer())).status).toBe(410);
    expect((await post(exact, "/v1/survey", answer({ message: "open-survey" }))).status).toBe(200);
  });

  it("takes answers while the survey is open, or when nothing says it closed", async () => {
    const open: [string, unknown][] = [
      ["closes later", messagesDoc("2026-12-21T23:59:59Z")],
      ["closes with an offset, later", messagesDoc("2026-12-16T16:00:00+03:00")],
      ["no closing date", messagesDoc(undefined)],
      ["closing date not a date", messagesDoc("soon")],
    ];
    for (const [what, doc] of open) {
      const e = fresh();
      await publish(e, doc);
      expect((await post(e, "/v1/survey", answer())).status, what).toBe(200);
    }
  });

  it("answers 404 unless the signed document lists the survey, and stores nothing", async () => {
    const lists: [string, unknown, Record<string, unknown>?][] = [
      ["a message the document doesn't list", messagesDoc("2026-12-21T23:59:59Z"), { message: "not-in-the-document" }],
      ["a message that is no survey", messagesDoc("2026-12-21T23:59:59Z"), { message: "2026-12-15-tip-profiles" }],
      ["a message without its survey", messagesDoc(null, false)],
      ["a survey of a kind the app doesn't know", { ...surveysDoc(), messages: [surveyMessage("2026-12-15-survey-next", "ranking", ["weather"])] }],
      ["a survey with no option the app shows", { ...surveysDoc(), messages: [surveyMessage("2026-12-15-survey-next", "single", ["Bad Id"])] }],
      ["a document without messages", { v: 1, kind: "messages", issued: "2026-12-15T10:00:00Z" }],
      ["a document that isn't JSON", "{not json"],
    ];
    for (const [what, doc, extra] of lists) {
      const e = fresh();
      await publish(e, doc);
      const res = await post(e, "/v1/survey", answer(extra));
      expect(res.status, what).toBe(404);
      expect(await res.json(), what).toEqual({ ok: false, error: "no such survey" });
      expect(await rows(e), what).toEqual([]);
    }
    const none = fresh();
    expect((await post(none, "/v1/survey", answer())).status, "no document").toBe(404);
    // A made-up survey uses up no one's daily limit.
    const e = await ready();
    for (let i = 0; i < SURVEY_ANSWERS_PER_DEVICE_PER_DAY + 2; i++) {
      expect((await post(e, "/v1/survey", answer({ message: `made-up-${i}` }))).status).toBe(404);
    }
    expect((await post(e, "/v1/survey", answer())).status).toBe(200);
  });

  it("takes only the survey's own options: one for single and scale, any of them for multi", async () => {
    const e = fresh();
    await publish(e, {
      ...surveysDoc(),
      messages: [
        surveyMessage("pick-one", "single", ["weather", "lighting"]),
        surveyMessage("pick-any", "multi", ["weather", "lighting", "focus"]),
        surveyMessage("score", "scale", undefined),
        surveyMessage("score-named", "scale", ["low", "high"]),
      ],
    });
    const status = async (message: string, options: string[]) => (await post(e, "/v1/survey", answer({ message, options }))).status;
    expect(await status("pick-one", ["lighting"])).toBe(200);
    expect(await status("pick-one", ["weather", "lighting"]), "two for single").toBe(400);
    expect(await status("pick-one", ["focus"]), "not its option").toBe(400);
    expect(await status("pick-any", ["weather", "focus"])).toBe(200);
    expect(await status("pick-any", ["weather", "music"]), "one not its option").toBe(400);
    expect(await status("score", ["4"]), "a scale without options: 1 to 5").toBe(200);
    expect(await status("score", ["6"])).toBe(400);
    expect(await status("score", ["1", "2"]), "two for scale").toBe(400);
    expect(await status("score-named", ["high"])).toBe(200);
    expect(await status("score-named", ["3"]), "a scale's listed options, not 1 to 5").toBe(400);
    const res = await post(e, "/v1/survey", answer({ message: "pick-one", options: ["focus"] }));
    expect(await res.json()).toEqual({ ok: false, error: "options" });
    expect((await rows(e)).map((r) => [r.message, r.options])).toEqual([
      ["pick-one", '["lighting"]'],
      ["pick-any", '["weather","focus"]'],
      ["score", '["4"]'],
      ["score-named", '["high"]'],
    ]);
    // Options that aren't the survey's use up no limit either.
    const before = await e.DB.prepare("SELECT COUNT(*) AS n FROM counters WHERE name LIKE 'survey:%'").first<{ n: number }>();
    for (let i = 0; i < SURVEY_ANSWERS_PER_DEVICE_PER_DAY + 2; i++) expect(await status("pick-one", ["focus"])).toBe(400);
    const after = await e.DB.prepare("SELECT value FROM counters WHERE name LIKE 'survey:KM-7Q4F-K2XM:%'").first<{ value: number }>();
    expect(before?.n).toBe(1);
    expect(after?.value).toBe(4);
  });

  it("reads the survey from the document as the app shows it", async () => {
    const e = fresh();
    expect(await findSurvey(e.DB, "2026-12-15-survey-next"), "no document").toBeNull();
    await publish(e, {
      ...surveysDoc(),
      messages: [
        surveyMessage("many", "multi", [...Array.from({ length: 12 }, (_, i) => `o${i}`), "o0", "Bad Id"]),
        surveyMessage("closes", "single", ["a", "b"], "2026-12-21T23:59:59+02:00"),
        surveyMessage("never", "single", ["a"], "soon"),
      ],
    });
    expect((await findSurvey(e.DB, "many"))?.options).toEqual(Array.from({ length: 10 }, (_, i) => `o${i}`));
    expect(await findSurvey(e.DB, "closes")).toEqual({ kind: "single", options: ["a", "b"], closes: Date.parse("2026-12-21T21:59:59Z") });
    expect((await findSurvey(e.DB, "never"))?.closes).toBeNull();
    expect(await findSurvey(e.DB, "absent")).toBeNull();
  });

  it("limits answers per device and key, and in all", async () => {
    const e = await ready();
    for (let i = 0; i < SURVEY_ANSWERS_PER_DEVICE_PER_DAY; i++) {
      expect((await post(e, "/v1/survey", answer({ options: [OPTIONS[i]] }))).status).toBe(200);
    }
    const res = await post(e, "/v1/survey", answer({ options: ["weather"] }));
    expect(res.status).toBe(429);
    expect(JSON.parse((await rows(e))[0].options)).toEqual([OPTIONS[SURVEY_ANSWERS_PER_DEVICE_PER_DAY - 1]]);
    // Someone claiming the same number with another key has a limit of their own.
    expect((await post(e, "/v1/survey", answer({ key: "z".repeat(43), message: "other-survey" }))).status).toBe(200);
    // The next day the device answers again.
    expect((await post(e, "/v1/survey", answer({ options: ["focus"] }), new Date(NOW.getTime() + DAY_MS))).status).toBe(200);

    const busy = await ready();
    await busy.DB.prepare("INSERT INTO counters (name, day, value) VALUES (?1, ?2, ?3)")
      .bind(`survey-hour:${NOW.toISOString().slice(0, 13)}`, NOW.toISOString().slice(0, 10), SURVEY_ANSWERS_PER_HOUR)
      .run();
    const full = await post(busy, "/v1/survey", answer());
    expect(full.status).toBe(503);
    expect(await full.json()).toEqual({ ok: false, error: "busy" });
    expect(await rows(busy)).toEqual([]);
    // Refused answers count against no one: not the device's own limit above, nor everyone's.
    const day = await e.DB.prepare("SELECT value FROM counters WHERE name = 'survey-day' AND day = ?1").bind(NOW.toISOString().slice(0, 10)).first();
    expect(day).toEqual({ value: SURVEY_ANSWERS_PER_DEVICE_PER_DAY + 1 });
    expect(await busy.DB.prepare("SELECT name FROM counters WHERE name LIKE 'survey:%'").first()).toBeNull();
  });

  it("answers 503 when storage fails", async () => {
    const broken = async () => {
      throw new Error("D1_ERROR: storage unavailable");
    };
    const down = { prepare: () => ({ bind() { return this; }, first: broken, all: broken, run: broken }) } as unknown as D1Database;
    const e: Env = { ...fresh(), DB: down };
    for (const res of [await post(e, "/v1/survey", answer()), await get(e, "/v1/messages")]) {
      expect(res.status).toBe(503);
      expect(await res.json()).toEqual({ ok: false, error: "unavailable" });
    }
    expect((await post(e, "/v1/survey", answer({ options: [] }))).status).toBe(400);
  });

  it("the README's result queries work", async () => {
    const e = await ready();
    await post(e, "/v1/survey", answer({ device: "KM-0000-0001", options: ["weather", "focus"], lang: "en", comment: "Nice" }));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0002", options: ["weather"], comment: null }));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0003", options: ["lighting"], message: "other-survey" }));
    const perOption = await e.DB.prepare(
      "SELECT o.value AS option, COUNT(*) AS answers FROM survey_answers, json_each(survey_answers.options) AS o WHERE message = '2026-12-15-survey-next' GROUP BY o.value ORDER BY answers DESC, option",
    ).all();
    expect(perOption.results).toEqual([
      { option: "weather", answers: 2 },
      { option: "focus", answers: 1 },
    ]);
    const perSurvey = await e.DB.prepare(
      "SELECT message, COUNT(*) AS answers, SUM(comment IS NOT NULL) AS comments FROM survey_answers GROUP BY message ORDER BY message",
    ).all();
    expect(perSurvey.results).toEqual([
      { message: "2026-12-15-survey-next", answers: 2, comments: 1 },
      { message: "other-survey", answers: 1, comments: 1 },
    ]);
  });
});

describe("delete my data and keeping answers", () => {
  it("deletes the device's survey answers with its key, even with no reports", async () => {
    const e = await ready();
    await post(e, "/v1/survey", answer());
    await post(e, "/v1/survey", answer({ message: "keyless-survey", key: null }));
    // Another Windows user on the same PC (another key), and another device.
    await post(e, "/v1/survey", answer({ message: "theirs", key: "z".repeat(43) }));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0009" }));
    // A key that isn't the device's deletes only what was given without a key.
    const wrong = await post(e, "/v1/forget", { device: "KM-7Q4F-K2XM", key: "x".repeat(43) });
    expect(await wrong.json()).toEqual({ ok: true, deleted: 0 });
    expect((await rows(e)).map((r) => r.message)).toEqual(["2026-12-15-survey-next", "theirs", "2026-12-15-survey-next"]);
    const res = await post(e, "/v1/forget", { device: "KM-7Q4F-K2XM", key: KEY });
    expect(await res.json()).toEqual({ ok: true, deleted: 0 });
    expect((await rows(e)).map((r) => [r.device, r.message])).toEqual([
      ["KM-7Q4F-K2XM", "theirs"],
      ["KM-0000-0009", "2026-12-15-survey-next"],
    ]);
    // The device's own counter goes too (it holds the device number).
    const counters = await e.DB.prepare("SELECT name FROM counters WHERE name LIKE 'survey:KM-7Q4F-K2XM:%'").all<{ name: string }>();
    expect(counters.results).toEqual([{ name: `survey:KM-7Q4F-K2XM:${await sha256Hex("z".repeat(43))}` }]);
  });

  it("deletes answers along with reports", async () => {
    const e = await ready();
    const report = { v: 1, device: "KM-7Q4F-K2XM", version: "1.4.0", channel: "github", locale: "tr", inboxHash: await sha256Hex(KEY), kind: "problem", body: "Lights off." };
    expect((await post(e, "/v1/reports", report)).status).toBe(200);
    await post(e, "/v1/survey", answer());
    expect(await (await post(e, "/v1/forget", { device: "KM-7Q4F-K2XM", key: KEY })).json()).toEqual({ ok: true, deleted: 1 });
    expect(await rows(e)).toEqual([]);
  });

  it(`purges answers first given more than ${SURVEY_ANSWER_DAYS} days ago`, async () => {
    const e = await ready();
    const now = new Date();
    await post(e, "/v1/survey", answer({ device: "KM-0000-0001" }), new Date(now.getTime() - (SURVEY_ANSWER_DAYS + 1) * DAY_MS));
    // First given long ago, changed recently: the first answer's date counts.
    await post(e, "/v1/survey", answer({ device: "KM-0000-0002" }), new Date(now.getTime() - (SURVEY_ANSWER_DAYS + 2) * DAY_MS));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0002", options: ["changed"] }), new Date(now.getTime() - 10 * DAY_MS));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0003" }), new Date(now.getTime() - (SURVEY_ANSWER_DAYS - 1) * DAY_MS));
    await post(e, "/v1/survey", answer({ device: "KM-0000-0004" }), now);
    await purge(e.DB, now);
    expect((await rows(e)).map((r) => r.device)).toEqual(["KM-0000-0003", "KM-0000-0004"]);
  });
});
