// Keymotion's Worker. Routes (all versioned):
//   GET  /v1/health        → { ok, stage }
//   POST /v1/events        usage events → D1 (EU) in full, and Analytics Engine (no IP, country from the edge)
//   POST /v1/reports       a report → D1 (EU); the issue in keymotion-inbox comes with the cron
//   GET  /v1/inbox         the signed document everyone downloads (announcements, kill switches…)
//   GET  /v1/recognition   a newer signed copy of the app's "What AJAZZ says" table (recognition only)
//   POST /v1/inbox/mine    a device's replies, for the holder of its inbox key
//   GET  /v1/update/latest.json?bucket=0..99&version=1.4.1   the updater's
//                          manifest when it is newer than `version`, for the
//                          share of PCs the rollout has reached and any below
//                          the notice list's minVersion (204 = nothing, or not yet)
//   GET  /v1/messages      the inbox's signed messages document, the same for everyone (cached 5 minutes)
//   POST /v1/survey        a survey answer from the inbox, for a survey in the signed messages document;
//                          the same device changes it until the survey closes
//   POST /v1/answer        what a user writes back to our reply, for the holder of the report's inbox key
//   POST /v1/forget        "Delete my data": a device's reports, replies, what was written back to them, e-mail and
//                          survey answers, for the same key
// Only the app talks to it: requests without a "Keymotion/<version>" user
// agent are refused (Cloudflare also turns away default library agents).

import { clearForgotten, noteFailure, openIssues, postAnswers, purge, queueForget, queueRemoved, restGitHub, takeReplies } from "./inbox";
import {
  cardNotEnough,
  checkAnswer,
  checkEvents,
  checkReport,
  checkSurvey,
  MAX_ANSWER_BYTES,
  MAX_SURVEY_BYTES,
  MAX_SURVEY_OPTIONS,
  OPTION_ID,
  sha256Hex,
  UNKNOWN_COUNTRIES,
  type Answer,
  type EventBatch,
  type Report,
  type SurveyAnswer,
} from "./validate";
import { compareVersions, parseVersion, type Version } from "./version";

export interface Env {
  DB: D1Database;
  /** Missing until Analytics Engine is on for the account: events are then refused (503), nothing else changes. */
  EVENTS?: AnalyticsEngineDataset;
  STAGE: string;
  /** owner/name of the private repository reports go to. */
  INBOX_REPO: string;
  /** Fine-grained token: Issues read and write on INBOX_REPO only (a secret). */
  GITHUB_TOKEN?: string;
}

/** Limits (Konu 2.9). The device number is the sender's word, so a device's
 *  own limit is keyed on its number and inbox key together, and global caps
 *  hold the total whatever anyone claims to be. One sender making up numbers
 *  (or deleting its data between reports, which clears its count) could
 *  still use up the total, and the IP that would tell is never read: so a
 *  country, which Cloudflare names at the edge, gets only a part of it, and
 *  the others can still send. */
export const REPORTS_PER_DEVICE_PER_DAY = 5;
export const REPORTS_PER_COUNTRY_PER_HOUR = 20;
export const REPORTS_PER_COUNTRY_PER_DAY = 60;
export const REPORTS_PER_HOUR = 60;
export const REPORTS_PER_DAY = 300;
export const EVENT_BATCHES_PER_DAY = 50_000;
/** Batches kept in D1. A day is a few batches at most (50 events each), and
 *  up to 14 days wait on a computer that was offline. Past these, a batch
 *  goes to Analytics Engine only. */
export const USAGE_BATCHES_PER_DEVICE_PER_DAY = 60;
export const USAGE_BATCHES_PER_DAY = 10_000;
export const SAME_REPORT_HOURS = 24;
/** Survey answers: the same kind of limits. A device changing its answer a
 *  few times fits well under its own; the global caps hold the total. */
export const SURVEY_ANSWERS_PER_DEVICE_PER_DAY = 10;
export const SURVEY_ANSWERS_PER_HOUR = 600;
export const SURVEY_ANSWERS_PER_DAY = 5_000;
/** Answers to our replies: a conversation, not a feed. */
export const ANSWERS_PER_DEVICE_PER_DAY = 10;
export const ANSWERS_PER_HOUR = 200;
export const ANSWERS_PER_DAY = 1_000;
/** The same text again this soon is the app trying again after a lost
 *  answer from here; later, it is said again ("Yes" to another question). */
export const SAME_ANSWER_MINUTES = 5;

const json = (body: unknown, status = 200, cache = "no-store"): Response =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": cache },
  });

const today = (now: Date): string => now.toISOString().slice(0, 10);

/** A body the app must not send again as it is (the app drops it): 400, or
 *  413 when too large. Any other error is ours and answered with 503. */
class BadRequest extends Error {
  constructor(
    readonly status: 400 | 413,
    message: string,
  ) {
    super(message);
  }
}

/** The body as JSON, read no further than `maxBytes`. */
async function readJson(req: Request, maxBytes: number): Promise<unknown> {
  const len = Number(req.headers.get("content-length") ?? "0");
  if (len > maxBytes) throw new BadRequest(413, "too large");
  if (!req.body) throw new BadRequest(400, "bad request");
  const reader = req.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > maxBytes) {
      await reader.cancel();
      throw new BadRequest(413, "too large");
    }
    chunks.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.byteLength;
  }
  try {
    return JSON.parse(new TextDecoder().decode(all));
  } catch {
    // A JSON body cut short reads as a bad request, not as too large.
    throw new BadRequest(400, "bad request");
  }
}

/** One data point per event: blobs are text columns, the index is the sampling key. */
export function eventPoints(batch: EventBatch, country: string): AnalyticsEngineDataPoint[] {
  return batch.events.map((e) => ({
    indexes: [batch.device],
    blobs: [e.name, e.feature ?? "", e.bucket ?? "", e.value ?? "", batch.version, batch.channel, batch.locale, country],
    doubles: [1],
  }));
}

/** Keeps a batch as it came: Analytics Engine keeps only a sample of what one
 *  device sends at once. */
export async function storeUsage(db: D1Database, batch: EventBatch, country: string, now: Date): Promise<void> {
  if (!batch.events.length) return;
  const events = JSON.stringify(batch.events);
  const limits = [
    { name: `usage:${batch.device}`, max: USAGE_BATCHES_PER_DEVICE_PER_DAY },
    { name: "usage", max: USAGE_BATCHES_PER_DAY },
  ];
  if (await take(db, limits, today(now))) return;
  await db
    .prepare(
      "INSERT OR IGNORE INTO usage_batches (device, day, hash, version, channel, locale, country, events, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(batch.device, today(now), await sha256Hex(events), batch.version, batch.channel, batch.locale, country, events, now.toISOString())
    .run();
}

async function bump(db: D1Database, name: string, day: string): Promise<number> {
  const row = await db
    .prepare(
      "INSERT INTO counters (name, day, value) VALUES (?1, ?2, 1) ON CONFLICT (name, day) DO UPDATE SET value = value + 1 RETURNING value",
    )
    .bind(name, day)
    .first<{ value: number }>();
  return row?.value ?? 1;
}

interface Limit {
  /** The counter's name. */
  name: string;
  max: number;
}

/** Counts one more against each of `limits`, or returns the first that is
 *  used up. They are all looked at first, so a refused request counts
 *  against none: a sender refused over and over can't use up what everyone
 *  shares, and a busy hour doesn't use up a device's own. Requests that
 *  arrive together are held by the counting itself; for them too the
 *  sender's own limit goes first in `limits`, the shared ones last. */
async function take(db: D1Database, limits: Limit[], day: string): Promise<Limit | null> {
  const { results } = await db
    .prepare(`SELECT name, value FROM counters WHERE day = ?1 AND name IN (${limits.map((_, i) => `?${i + 2}`).join(", ")})`)
    .bind(day, ...limits.map((l) => l.name))
    .all<{ name: string; value: number }>();
  const used = new Map(results.map((c) => [c.name, c.value]));
  for (const l of limits) if ((used.get(l.name) ?? 0) >= l.max) return l;
  for (const l of limits) if ((await bump(db, l.name, day)) > l.max) return l;
  return null;
}

export async function storeReport(db: D1Database, r: Report, country: string, now: Date): Promise<Response> {
  if (await db.prepare("SELECT 1 FROM switches WHERE name = 'reports_paused'").first()) {
    return json({ ok: false, error: "paused" }, 503);
  }
  const bodyHash = await sha256Hex(r.body);
  const since = new Date(now.getTime() - SAME_REPORT_HOURS * 3600_000).toISOString();
  const same = await db
    .prepare("SELECT id FROM reports WHERE device = ?1 AND body_hash = ?2 AND created_at > ?3 LIMIT 1")
    .bind(r.device, bodyHash, since)
    .first<{ id: number }>();
  if (same) return json({ ok: true, id: same.id, duplicate: true });
  const hour = now.toISOString().slice(0, 13);
  const own = { name: `reports:${r.device}:${r.inboxHash}`, max: REPORTS_PER_DEVICE_PER_DAY };
  // Where Cloudflare can't tell the country, those reports share one part.
  const from = UNKNOWN_COUNTRIES.has(country) ? "XX" : country;
  const full = await take(
    db,
    [
      own,
      { name: `reports-country-hour:${from}:${hour}`, max: REPORTS_PER_COUNTRY_PER_HOUR },
      { name: `reports-country-day:${from}`, max: REPORTS_PER_COUNTRY_PER_DAY },
      { name: `reports-hour:${hour}`, max: REPORTS_PER_HOUR },
      { name: "reports-day", max: REPORTS_PER_DAY },
    ],
    today(now),
  );
  if (full === own) return json({ ok: false, error: "too many reports today" }, 429);
  if (full) return json({ ok: false, error: "busy" }, 503);
  const row = await db
    .prepare(
      `INSERT INTO reports (created_at, device, inbox_hash, kind, locale, app_version, channel, country, model, firmware,
         fingerprint, error_key, body, body_hash, email, notify_supported)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) RETURNING id`,
    )
    .bind(
      now.toISOString(), r.device, r.inboxHash, r.kind, r.locale, r.version, r.channel, country,
      r.model ?? null, r.firmware ?? null, r.fingerprint ?? null, r.errorKey ?? null,
      r.body, bodyHash, r.email ?? null, r.notifySupported ? 1 : 0,
    )
    .first<{ id: number }>();
  return json({ ok: true, id: row?.id });
}

export async function myReplies(db: D1Database, raw: unknown): Promise<Response> {
  const body = raw as { device?: unknown; key?: unknown };
  if (typeof body?.device !== "string" || typeof body?.key !== "string" || body.key.length < 32 || body.key.length > 200) {
    return json({ ok: false, error: "bad request" }, 400);
  }
  const hash = await sha256Hex(body.key);
  const { results } = await db
    .prepare(
      `SELECT r.id AS report, r.kind, r.created_at AS sent, r.status, p.body AS reply, p.created_at AS answered, p.solved_in AS solvedIn,
         p.asks AS asks
       FROM reports r LEFT JOIN replies p ON p.report_id = r.id
       WHERE r.device = ?1 AND r.inbox_hash = ?2 ORDER BY r.id, p.id`,
    )
    .bind(body.device, hash)
    .all();
  return json({ ok: true, items: results });
}

const answerCounter = (device: string, keyHash: string) => `answer:${device}:${keyHash}`;

/** A user's answer to our reply on one of their reports: only with the key
 *  the report was sent with, and only where there is a reply to answer (404
 *  otherwise, the same for both, so report numbers tell no one anything).
 *  The hourly job puts it on the report's issue. */
export async function storeAnswer(db: D1Database, a: Answer, now: Date): Promise<Response> {
  const hash = await sha256Hex(a.key);
  const report = await db
    .prepare(
      `SELECT id FROM reports r WHERE id = ?1 AND device = ?2 AND inbox_hash = ?3
         AND EXISTS (SELECT 1 FROM replies p WHERE p.report_id = r.id)`,
    )
    .bind(a.report, a.device, hash)
    .first<{ id: number }>();
  if (!report) return json({ ok: false, error: "no such report" }, 404);
  const since = new Date(now.getTime() - SAME_ANSWER_MINUTES * 60_000).toISOString();
  const same = await db
    .prepare("SELECT 1 FROM answers WHERE report_id = ?1 AND body = ?2 AND created_at > ?3 LIMIT 1")
    .bind(a.report, a.text, since)
    .first();
  if (same) return json({ ok: true, duplicate: true });
  const own = { name: answerCounter(a.device, hash), max: ANSWERS_PER_DEVICE_PER_DAY };
  const full = await take(
    db,
    [own, { name: `answer-hour:${now.toISOString().slice(0, 13)}`, max: ANSWERS_PER_HOUR }, { name: "answer-day", max: ANSWERS_PER_DAY }],
    today(now),
  );
  if (full === own) return json({ ok: false, error: "too many answers today" }, 429);
  if (full) return json({ ok: false, error: "busy" }, 503);
  await db.prepare("INSERT INTO answers (report_id, created_at, body) VALUES (?1, ?2, ?3)").bind(a.report, now.toISOString(), a.text).run();
  return json({ ok: true });
}

/** The per-device survey counter: the device number with the inbox key's
 *  hash, so someone claiming a number can't use up its holder's limit. */
const surveyCounter = (device: string, keyHash: string | null) => `survey:${device}:${keyHash ?? ""}`;

/** A survey of the signed messages document, as far as an answer is
 *  checked against it. */
export interface ListedSurvey {
  kind: "single" | "multi" | "scale";
  /** Its option ids, as the app shows them: the first ten valid ones, or
   *  "1"…"5" for a scale that lists none. */
  options: string[];
  /** When it closes (ms), when the document says so in a time it reads. */
  closes: number | null;
}

const SURVEY_KINDS = ["single", "multi", "scale"] as const;
const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);

/** The survey of `message` in the signed messages document, or null: no
 *  document, one it can't read, no such message, or a message without a
 *  survey the app would show. The app checks the signature; the Worker only
 *  reads what it serves. */
export async function findSurvey(db: D1Database, message: string): Promise<ListedSurvey | null> {
  const doc = await db.prepare("SELECT body FROM public_docs WHERE name = 'messages'").first<{ body: string }>();
  if (!doc) return null;
  let list: unknown;
  try {
    list = (JSON.parse(doc.body) as { messages?: unknown })?.messages;
  } catch {
    return null;
  }
  if (!Array.isArray(list)) return null;
  const m = list.find((x) => isRecord(x) && x.id === message) as Record<string, unknown> | undefined;
  const s = m?.survey;
  if (!isRecord(s) || !SURVEY_KINDS.includes(s.kind as never)) return null;
  const kind = s.kind as ListedSurvey["kind"];
  const listed = (Array.isArray(s.options) ? s.options : []).map((o) => (isRecord(o) ? o.id : undefined));
  const ids = [...new Set(listed.filter((id): id is string => typeof id === "string" && OPTION_ID.test(id)))].slice(0, MAX_SURVEY_OPTIONS);
  const options = ids.length === 0 && kind === "scale" ? ["1", "2", "3", "4", "5"] : ids;
  if (options.length === 0) return null;
  const at = typeof s.closes === "string" ? Date.parse(s.closes) : Number.NaN;
  return { kind, options, closes: Number.isNaN(at) ? null : at };
}

/** A survey answer: one row per device and message, replaced when the same
 *  device answers again, until the survey closes (410). Only for a survey
 *  the signed messages document lists (404 otherwise), with options of that
 *  survey (400 otherwise; one for `single` and `scale`): checked before the
 *  limits, so made-up answers use up no one's. An answer given with an inbox
 *  key is changed only with that key (409 otherwise): the device number is
 *  the sender's word. */
export async function storeSurvey(db: D1Database, a: SurveyAnswer, now: Date): Promise<Response> {
  const survey = await findSurvey(db, a.message);
  if (!survey) return json({ ok: false, error: "no such survey" }, 404);
  if (survey.closes !== null && survey.closes <= now.getTime()) return json({ ok: false, error: "closed" }, 410);
  const one = survey.kind !== "multi";
  if (!a.options.every((o) => survey.options.includes(o)) || (one && a.options.length !== 1)) {
    return json({ ok: false, error: "options" }, 400);
  }
  const keyHash = a.key ? await sha256Hex(a.key) : null;
  const hour = now.toISOString().slice(0, 13);
  const own = { name: surveyCounter(a.device, keyHash), max: SURVEY_ANSWERS_PER_DEVICE_PER_DAY };
  const full = await take(
    db,
    [own, { name: `survey-hour:${hour}`, max: SURVEY_ANSWERS_PER_HOUR }, { name: "survey-day", max: SURVEY_ANSWERS_PER_DAY }],
    today(now),
  );
  if (full === own) return json({ ok: false, error: "too many answers today" }, 429);
  if (full) return json({ ok: false, error: "busy" }, 503);
  const saved = await db
    .prepare(
      `INSERT INTO survey_answers (device, message, key_hash, options, comment, lang, app, created_at, updated_at)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
       ON CONFLICT (device, message) DO UPDATE SET
         key_hash = COALESCE(excluded.key_hash, survey_answers.key_hash), options = excluded.options,
         comment = excluded.comment, lang = excluded.lang, app = excluded.app, updated_at = excluded.updated_at
       WHERE survey_answers.key_hash IS NULL OR survey_answers.key_hash = excluded.key_hash`,
    )
    .bind(a.device, a.message, keyHash, JSON.stringify(a.options), a.comment, a.lang, a.app, now.toISOString())
    .run();
  if (!saved.meta.changes) return json({ ok: false, error: "answered with another key" }, 409);
  return json({ ok: true });
}

/** "Delete my data": every report of the device that the key opens, with its
 *  replies and e-mail address, and its survey answers, at once; the comments
 *  that carried the reports are deleted by the hourly job. Usage events have
 *  no link to the key and expire on their own after three months (the
 *  privacy policy says so). */
export async function forget(db: D1Database, raw: unknown, now: Date): Promise<Response> {
  const body = raw as { device?: unknown; key?: unknown };
  if (typeof body?.device !== "string" || typeof body?.key !== "string" || body.key.length < 32 || body.key.length > 200) {
    return json({ ok: false, error: "bad request" }, 400);
  }
  const hash = await sha256Hex(body.key);
  // Survey answers given with this key, and those from this device given
  // without one; an answer another key gave (another Windows user on the
  // same PC) stays.
  await db.prepare("DELETE FROM survey_answers WHERE device = ?1 AND (key_hash IS NULL OR key_hash = ?2)").bind(body.device, hash).run();
  await db.prepare("DELETE FROM counters WHERE name IN (?1, ?2)").bind(surveyCounter(body.device, hash), surveyCounter(body.device, null)).run();
  const { results } = await db.prepare("SELECT id FROM reports WHERE device = ?1 AND inbox_hash = ?2").bind(body.device, hash).all<{ id: number }>();
  if (results.length === 0) return json({ ok: true, deleted: 0 });
  // Each report's own comment and our replies naming it (not the device
  // number, which anyone can claim).
  await queueForget(db, "device = ?2 AND inbox_hash = ?3", [body.device, hash], now);
  await db.prepare("DELETE FROM replies WHERE report_id IN (SELECT id FROM reports WHERE device = ?1 AND inbox_hash = ?2)").bind(body.device, hash).run();
  await db.prepare("DELETE FROM answers WHERE report_id IN (SELECT id FROM reports WHERE device = ?1 AND inbox_hash = ?2)").bind(body.device, hash).run();
  const removed = await db
    .prepare("DELETE FROM reports WHERE device = ?1 AND inbox_hash = ?2 RETURNING id, device, issue_number, comment_id")
    .bind(body.device, hash)
    .all<{ id: number; device: string; issue_number: number | null; comment_id: number | null }>();
  // A report the hourly job put on GitHub after the queue above was written:
  // its comment goes too.
  await queueRemoved(db, removed.results, now);
  await db.prepare("DELETE FROM counters WHERE name IN (?1, ?2)").bind(`reports:${body.device}:${hash}`, answerCounter(body.device, hash)).run();
  return json({ ok: true, deleted: removed.results.length });
}

/** The signed documents everyone downloads, by path: their `public_docs` name. */
export const PUBLIC_DOCS: Readonly<Record<string, string>> = {
  "/v1/inbox": "inbox",
  "/v1/recognition": "recognition",
  "/v1/messages": "messages",
};

/** How long a document may be cached, by name. The notice list (kill
 *  switches) and the recognition table are never cached; the messages
 *  document is the same for everyone and fetched every 6 hours, so a few
 *  minutes late is fine. */
export const DOC_CACHE: Readonly<Record<string, string>> = { messages: "public, max-age=300" };

/** The release manifest the app's updater reads (GitHub's latest release). */
export const LATEST_MANIFEST = "https://github.com/cebersaban44-rgb/keymotion/releases/latest/download/latest.json";

/** The version of an app that asks without saying its own: 1.4.0 is the
 *  first to ask here, and doesn't say it. Such an app is at least this, so
 *  nothing up to it is an update for it, and a minVersion above it may well
 *  mean it. */
export const FIRST_TO_ASK = "1.4.0";

/** The lowest version still supported: `minVersion` of the signed notice
 *  list, by which the app shows "update required". Null when there is none.
 *  The app checks the signature; the Worker only reads what it serves. */
async function minVersion(db: D1Database): Promise<Version | null> {
  const doc = await db.prepare("SELECT body FROM public_docs WHERE name = 'inbox'").first<{ body: string }>();
  try {
    return parseVersion((JSON.parse(doc?.body ?? "null") as { minVersion?: unknown } | null)?.minVersion);
  } catch {
    return null;
  }
}

/** The version a release manifest offers, or null when it can't be read. */
function offeredVersion(manifest: string): Version | null {
  try {
    return parseVersion((JSON.parse(manifest) as { version?: unknown } | null)?.version);
  } catch {
    return null;
  }
}

/** Staged updates (plan C1): a PC whose bucket (a random 0–99 it keeps,
 *  not an identifier) is under the rollout share gets the manifest; the
 *  rest get 204, "no update", until the share grows. The share is
 *  `rollout_percent` in `meta` (100 when unset). A version below the notice
 *  list's minVersion isn't held back whatever the share: the app tells its
 *  user to update, so there must be one to get. A manifest that isn't newer
 *  than the app's `version` is no update either (204). If GitHub can't be
 *  read, or its manifest names no version, an error makes the updater go to
 *  GitHub itself, its next address. */
export async function update(db: D1Database, url: URL, fetcher: typeof fetch = fetch): Promise<Response> {
  const bucket = Number(url.searchParams.get("bucket"));
  if (!Number.isInteger(bucket) || bucket < 0 || bucket > 99) return json({ ok: false, error: "bucket" }, 400);
  const have = parseVersion(url.searchParams.get("version") ?? FIRST_TO_ASK);
  if (!have) return json({ ok: false, error: "version" }, 400);
  const row = await db.prepare("SELECT value FROM meta WHERE name = 'rollout_percent'").first<{ value: string }>();
  const percent = row ? Math.min(100, Math.max(0, Number(row.value) || 0)) : 100;
  if (bucket >= percent) {
    const min = await minVersion(db);
    if (!min || compareVersions(have, min) >= 0) return new Response(null, { status: 204 });
  }
  const res = await fetcher(LATEST_MANIFEST, { redirect: "follow" });
  if (!res.ok) return json({ ok: false, error: "upstream" }, 502);
  const manifest = await res.text();
  const offered = offeredVersion(manifest);
  if (!offered) return json({ ok: false, error: "upstream" }, 502);
  if (compareVersions(offered, have) <= 0) return new Response(null, { status: 204 });
  return new Response(manifest, { headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" } });
}

export async function handle(req: Request, env: Env, now = new Date()): Promise<Response> {
  const url = new URL(req.url);
  if (url.pathname === "/v1/health") return json({ ok: true, stage: env.STAGE });
  try {
    // The updater sends its own user agent (tauri-plugin-updater).
    if (req.method === "GET" && url.pathname === "/v1/update/latest.json") return await update(env.DB, url);
    if (!/^Keymotion\/\d+\.\d+\.\d+/.test(req.headers.get("user-agent") ?? "")) return json({ ok: false, error: "client" }, 403);
    const country = (req as Request & { cf?: { country?: string } }).cf?.country ?? "";
    if (req.method === "POST" && url.pathname === "/v1/events") {
      const checked = checkEvents(await readJson(req, 16 * 1024));
      if (!checked.ok) return json({ ok: false, error: checked.error }, 400);
      // On only because of the card, yet sent from where the question is
      // asked (a Windows region set elsewhere), or from a country Cloudflare
      // can't tell (unknown, Tor): not counted.
      if (checked.value.consent === "card" && cardNotEnough(country)) return json({ ok: true, stored: 0 });
      if (!env.EVENTS) return json({ ok: false, error: "events off" }, 503);
      if ((await bump(env.DB, "event-batches", today(now))) > EVENT_BATCHES_PER_DAY) return json({ ok: false, error: "busy" }, 503);
      // First: if it fails, the app keeps the batch and sends it again, and
      // nothing was counted twice.
      await storeUsage(env.DB, checked.value, country, now);
      for (const p of eventPoints(checked.value, country)) env.EVENTS.writeDataPoint(p);
      return json({ ok: true, stored: checked.value.events.length, skipped: checked.skipped ?? 0 });
    }
    if (req.method === "POST" && url.pathname === "/v1/reports") {
      const checked = checkReport(await readJson(req, 80 * 1024));
      if (!checked.ok) return json({ ok: false, error: checked.error }, 400);
      return await storeReport(env.DB, checked.value, country, now);
    }
    // The signed documents (tools/inbox/sign.mjs): served as stored, the
    // app checks the signature and reads them itself.
    const docName = req.method === "GET" ? PUBLIC_DOCS[url.pathname] : undefined;
    if (docName) {
      const cache = DOC_CACHE[docName] ?? "no-store";
      const doc = await env.DB.prepare("SELECT body, sig FROM public_docs WHERE name = ?1").bind(docName).first<{ body: string; sig: string }>();
      return doc ? json({ body: doc.body, sig: doc.sig }, 200, cache) : new Response(null, { status: 204, headers: { "cache-control": cache } });
    }
    if (req.method === "POST" && url.pathname === "/v1/survey") {
      const checked = checkSurvey(await readJson(req, MAX_SURVEY_BYTES));
      if (!checked.ok) return json({ ok: false, error: checked.error }, 400);
      return await storeSurvey(env.DB, checked.value, now);
    }
    if (req.method === "POST" && url.pathname === "/v1/answer") {
      const checked = checkAnswer(await readJson(req, MAX_ANSWER_BYTES));
      if (!checked.ok) return json({ ok: false, error: checked.error }, 400);
      return await storeAnswer(env.DB, checked.value, now);
    }
    if (req.method === "POST" && url.pathname === "/v1/inbox/mine") {
      return await myReplies(env.DB, await readJson(req, 2 * 1024));
    }
    if (req.method === "POST" && url.pathname === "/v1/forget") {
      return await forget(env.DB, await readJson(req, 2 * 1024), now);
    }
  } catch (e) {
    if (e instanceof BadRequest) return json({ ok: false, error: e.message }, e.status);
    // Ours (D1 failing, a bug), not the app's: 503, so the app keeps what it
    // sent and tries again later instead of dropping it as refused.
    return json({ ok: false, error: "unavailable" }, 503);
  }
  return json({ ok: false, error: "not found" }, 404);
}

export default {
  fetch: (req: Request, env: Env) => handle(req, env),
  // Hourly: new reports into keymotion-inbox, our replies back into D1.
  scheduled: async (_event: ScheduledController, env: Env) => {
    // Each step on its own: one failing can't stop the others.
    const step = async (name: string, f: () => Promise<unknown>) => {
      try {
        await f();
      } catch (e) {
        // Tried again next hour. Workers Logs are off, so the last failure
        // is kept in `meta` for the maintainer (README, "The hourly job").
        await noteFailure(env.DB, name, e, new Date());
      }
    };
    await step("purge", () => purge(env.DB));
    if (!env.GITHUB_TOKEN) return;
    const gh = restGitHub(env.GITHUB_TOKEN, env.INBOX_REPO);
    await step("forget", () => clearForgotten(env.DB, gh));
    await step("forward", () => openIssues(env.DB, gh));
    await step("answers", () => postAnswers(env.DB, gh));
    await step("replies", () => takeReplies(env.DB, gh));
  },
} satisfies ExportedHandler<Env>;
