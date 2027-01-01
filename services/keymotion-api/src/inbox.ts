// The hourly job (plan: Konu 2.7 and 2.8), each step on its own so one
// failing item can't stop the rest:
// 1. clearForgotten: "Delete my data" and expired reports: their comments
//    in keymotion-inbox are deleted (not edited: an edit keeps the old text).
//    A deletion is kept until GitHub confirms the comment or issue is gone.
// 2. openIssues: each new report becomes a comment ("### Report #id") on its
//    problem's issue, opened with a neutral body when there is none yet. At
//    most ISSUES_PER_DAY new issues a day; a report whose issue exists still
//    goes. A report GitHub refuses MAX_ATTEMPTS times (a 4xx that won't
//    change) is left out.
// 3. takeReplies: the owner's `/cevap #id …` reaches that one report;
//    `/cevap-hepsi …` every report on the issue; `/cevap …` only when the
//    issue has a single report. `/soru` (a reply that asks something) and
//    `/cozuldu` work the same way. What the user writes back becomes a
//    comment ("### Answer to report #id") on the same issue (postAnswers).
// 4. purge: reports and their replies are kept 180 days, or 30 days once
//    solved, with what the user wrote back to them, whether or not they ask
//    to be told when the keyboard is supported (the app remembers that
//    itself); an e-mail address 90 days
//    after the last message; survey answers 365 days after they were first
//    given; counters two days after theirs.
// Only comments by the repository's owner count as replies. The e-mail
// address never goes to GitHub, only whether there is one.
// GitHub being unwell (an expired token, a rate limit, an outage) uses up no
// tries: the item waits for the next hour, and on 401/403/429 the rest of
// that step waits too. Each step's last failure is kept in `meta`
// ('failure:<step>'), since Workers Logs are off.

import { APP_LANGUAGES } from "./validate";

export const ISSUES_PER_DAY = 50;
export const REPORTS_PER_RUN = 25;
export const MAX_ATTEMPTS = 3;
/** The report text in a comment (GitHub takes 65,536 characters). */
export const TEXT_MAX = 60_000;
/** Survey answers are kept this long after they were first given. */
export const SURVEY_ANSWER_DAYS = 365;
/** Usage data: three months, as in Analytics Engine. */
export const USAGE_DAYS = 90;
const DAY_MS = 86_400_000;

export interface Comment {
  id: number;
  issue: number;
  body: string;
  owner: boolean;
  createdAt: string;
}

/** What the job needs from GitHub (tests pass a fake). */
export interface GitHub {
  createIssue(title: string, body: string, labels: string[]): Promise<number>;
  /** The new comment's id. */
  comment(issue: number, body: string): Promise<number>;
  /** Comments on any issue updated after `since`, oldest first. */
  commentsSince(since: string): Promise<Comment[]>;
  /** One issue's comments (id and body). */
  issueComments(issue: number): Promise<{ id: number; body: string }[]>;
  /** Gone already counts as done. */
  deleteComment(id: number): Promise<void>;
}

export class GitHubError extends Error {
  constructor(
    readonly status: number,
    readonly path: string,
  ) {
    super(`GitHub ${status} on ${path}`);
  }
}

interface ReportRow {
  id: number;
  created_at: string;
  device: string;
  kind: string;
  locale: string;
  app_version: string;
  channel: string;
  country: string | null;
  model: string | null;
  firmware: string | null;
  fingerprint: string | null;
  error_key: string | null;
  body: string;
  email: string | null;
  notify_supported: number;
}

/** Reports about a problem in the app. Every other kind but a mistake in the
 *  translation is about a keyboard ("Send details", the test guide's
 *  results). */
const PROBLEM_KINDS = ["problem", "crash"];
const TRANSLATION = "translation";

/** A mistake in the translation is about one of the app's languages; any
 *  other the sender may name is "other", so nobody can open issues by
 *  making languages up. */
const languageOf = (locale: string | undefined) => (locale !== undefined && APP_LANGUAGES.includes(locale) ? locale : "other");
/** `2027-Q1`, from an ISO time. */
const quarterOf = (at: string | undefined) => (at ? `${at.slice(0, 4)}-Q${Math.ceil(Number(at.slice(5, 7)) / 3)}` : "-");

/** Reports that belong on one issue share this. A problem: kind, model and
 *  error key. Mistakes in the translation: the language and the quarter, so
 *  the corrections to one language are read together, never use up the day's
 *  new issues, and never fill an issue up (GitHub stops at 2,500 comments).
 *  A keyboard: its fingerprint alone, since the model is the name the user
 *  typed, and two people name the same keyboard differently. */
export function groupKey(r: {
  kind: string;
  locale?: string;
  created_at?: string;
  fingerprint?: string | null;
  error_key?: string | null;
  model?: string | null;
}): string | null {
  if (r.kind === TRANSLATION) return `${TRANSLATION}:${languageOf(r.locale)}:${quarterOf(r.created_at)}`;
  if (PROBLEM_KINDS.includes(r.kind)) return r.error_key ? `${r.kind}:${r.model ?? "-"}:${r.error_key}` : null;
  return r.fingerprint ? `keyboard:${r.fingerprint}` : null;
}

/** The open issue of the report's group, if there is one. A keyboard's is
 *  looked up by the fingerprint column, not the key: rows from before
 *  1.4.1 have the kind and the typed name in theirs
 *  (`unsupported:AF82:<fingerprint>`). A row without a key was taken out of
 *  its group because its issue is gone. */
async function groupIssue(db: D1Database, r: ReportRow): Promise<number | undefined> {
  const key = groupKey(r);
  if (!key) return undefined;
  const [same, value] = PROBLEM_KINDS.includes(r.kind) || r.kind === TRANSLATION
    ? ["group_key = ?1", key]
    : ["fingerprint = ?1 AND group_key IS NOT NULL AND kind NOT IN ('problem', 'crash')", r.fingerprint];
  const row = await db
    .prepare(`SELECT issue_number FROM reports WHERE ${same} AND issue_number > 0 AND status != 'solved' ORDER BY id DESC LIMIT 1`)
    .bind(value)
    .first<{ issue_number: number }>();
  return row?.issue_number;
}

/** A short text safe in a title or a table cell: one line, no mentions, no markdown that links, embeds or breaks the table. */
export function clean(s: string | null | undefined, max = 60): string {
  return (s ?? "")
    .replace(/[\r\n\t]+/g, " ")
    .replace(/@/g, "＠")
    .replace(/[\\`*_[\]()<>!|#~]/g, (c) => `\\${c}`)
    .trim()
    .slice(0, max);
}

/** A code fence longer than any run of backticks in the text, so the text cannot close it. */
export function fenced(text: string): string {
  const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map((m) => m[0].length));
  const fence = "`".repeat(longest + 1);
  return `${fence}text\n${text}\n${fence}`;
}

export function issueTitle(r: ReportRow): string {
  if (r.kind === TRANSLATION) return `${TRANSLATION} · ${languageOf(r.locale)} · ${quarterOf(r.created_at)}`;
  const parts = [r.kind, clean(r.model, 40) || "no keyboard", clean(r.error_key ?? r.firmware, 40)].filter(Boolean);
  return parts.join(" · ");
}

export const ISSUE_BODY = [
  "Each report of this problem is a comment below, under its number.",
  "",
  "- `/cevap #<report> <text>`: reply to that report.",
  "- `/cevap-hepsi <text>`: reply to every report here.",
  "- `/soru #<report> <text>`: a reply that asks something; the app says an answer is awaited.",
  "- `/cozuldu #<report> <version> <text>` or `/cozuldu-hepsi <version> <text>`: solved in that version.",
].join("\n");

/** Each is about a text of its own, so nothing is said to all of them. */
export const TRANSLATION_BODY = [
  "Mistakes in the translation into this language. Each report is a comment below, under its number, and is answered by it.",
  "",
  "- `/cevap #<report> <text>`: reply to that report.",
  "- `/soru #<report> <text>`: a reply that asks something; the app says an answer is awaited.",
  "- `/cozuldu #<report> <version> <text>`: solved in that version.",
].join("\n");

export function reportComment(r: ReportRow): string {
  const about: [string, string][] = [
    ["Keyboard", [clean(r.model, 80), r.firmware ? `firmware ${clean(r.firmware, 40)}` : ""].filter(Boolean).join(" · ") || "-"],
    ["Fingerprint", clean(r.fingerprint, 80) || "-"],
    ["Error", clean(r.error_key, 80) || "-"],
    ["E-mail", r.email ? "yes (in D1 only)" : "no"],
    ["Notify when supported", r.notify_supported ? "yes" : "no"],
  ];
  const rows: [string, string][] = [
    ["Report", `#${r.id} · ${r.created_at}`],
    // The issue's title and labels are its first report's; a keyboard's issue takes every kind.
    ["Kind", r.kind],
    ["Device", r.device],
    ["Keymotion", `${clean(r.app_version, 32)} (${r.channel}) · ${r.locale}${r.country ? ` · ${clean(r.country, 4)}` : ""}`],
    // A mistake in the translation comes with none of these.
    ...(r.kind === TRANSLATION ? [] : about),
  ];
  const table = ["| | |", "|---|---|", ...rows.map(([k, v]) => `| ${k} | ${v} |`)].join("\n");
  const text = r.body.length > TEXT_MAX ? `${r.body.slice(0, TEXT_MAX)}\n[cut to fit]` : r.body;
  return `### Report #${r.id}\n\n${table}\n\n${fenced(text)}`;
}

export function labels(r: ReportRow): string[] {
  const lang = r.kind === TRANSLATION ? languageOf(r.locale) : r.locale;
  return [`kind:${r.kind}`, `lang:${lang}`, `from:${r.channel}`, `v${r.app_version}`].map((l) => l.replace(/[^A-Za-z0-9.:_-]/g, "").slice(0, 50));
}

export interface Reply {
  /** A report number, every report on the issue, or the issue's only report. */
  target: number | "all" | "only";
  text: string;
  solvedIn: string | null;
  /** `/soru`: an answer is awaited. */
  asks: boolean;
}

/** `/cevap [#id] text`, `/soru [#id] text`, `/cevap-hepsi text`, `/cozuldu [#id] version text`, `/cozuldu-hepsi version text`. */
export function parseReply(body: string): Reply | null {
  const m = body.trim().match(/^\/(cevap|cozuldu|soru)(-hepsi)?(?![\w-])[ \t]*(#\d+)?[ \t]*([\s\S]*)$/i);
  if (!m) return null;
  if (m[2] && m[3]) return null;
  const target: Reply["target"] = m[2] ? "all" : m[3] ? Number(m[3].slice(1)) : "only";
  let rest = m[4].trim();
  let solvedIn: string | null = null;
  if (m[1].toLowerCase() === "cozuldu") {
    const v = rest.match(/^(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\b[ \t]*/);
    solvedIn = v ? v[1] : "";
    rest = v ? rest.slice(v[0].length).trim() : rest;
  }
  if (!rest && solvedIn === null) return null;
  return { target, text: rest.slice(0, 8000), solvedIn, asks: m[1].toLowerCase() === "soru" };
}

const day = (now: Date) => now.toISOString().slice(0, 10);
const gone = (e: unknown) => e instanceof GitHubError && (e.status === 404 || e.status === 410);
/** The whole account is turned away for now (token expired or lacking, rate
 *  limit): every further call in this run would fail the same way. */
const blocked = (e: unknown) => e instanceof GitHubError && (e.status === 401 || e.status === 403 || e.status === 429);
/** Not the item's fault, and it will pass: the account is turned away, GitHub
 *  is down (5xx), or it wasn't reached (network, D1). Uses up no tries. */
const passing = (e: unknown) => !(e instanceof GitHubError) || blocked(e) || e.status >= 500;

/** Keep a step's last failure in `meta` as 'failure:<step>': when, GitHub's
 *  status (0 when it wasn't GitHub's answer), and where. Never throws. */
export async function noteFailure(db: D1Database, step: string, e: unknown, now: Date): Promise<void> {
  const value = JSON.stringify({
    at: now.toISOString(),
    status: e instanceof GitHubError ? e.status : 0,
    where: e instanceof GitHubError ? e.path : (e instanceof Error ? e.message : String(e)).slice(0, 200),
  });
  try {
    await db
      .prepare("INSERT INTO meta (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = excluded.value")
      .bind(`failure:${step}`, value)
      .run();
  } catch {
    // D1 itself is failing: nothing to keep it in.
  }
}

async function issuesToday(db: D1Database, now: Date): Promise<number> {
  const row = await db.prepare("SELECT value FROM counters WHERE name = 'issues' AND day = ?1").bind(day(now)).first<{ value: number }>();
  return row?.value ?? 0;
}

/** Step 2: reports without an issue go onto their problem's issue. */
export async function openIssues(db: D1Database, gh: GitHub, now = new Date()): Promise<{ issues: number; comments: number; failed: number }> {
  const { results } = await db
    .prepare("SELECT * FROM reports WHERE issue_number IS NULL AND attempts < ?1 ORDER BY id LIMIT ?2")
    .bind(MAX_ATTEMPTS, REPORTS_PER_RUN)
    .all<ReportRow>();
  let issues = 0;
  let comments = 0;
  let failed = 0;
  for (const r of results) {
    let number: number | undefined;
    try {
      number = await groupIssue(db, r);
      if (!number) {
        if ((await issuesToday(db, now)) >= ISSUES_PER_DAY) continue;
        number = await gh.createIssue(issueTitle(r), r.kind === TRANSLATION ? TRANSLATION_BODY : ISSUE_BODY, labels(r));
        await db
          .prepare("INSERT INTO counters (name, day, value) VALUES ('issues', ?1, 1) ON CONFLICT (name, day) DO UPDATE SET value = value + 1")
          .bind(day(now))
          .run();
        issues++;
      } else {
        comments++;
      }
      const commentId = await gh.comment(number, reportComment(r));
      const saved = await db
        .prepare("UPDATE reports SET issue_number = ?1, group_key = ?2, comment_id = ?3 WHERE id = ?4")
        .bind(number, groupKey(r), commentId, r.id)
        .run();
      // "Delete my data" took the report while it was on its way: its
      // comment goes straight away (the issue keeps only the neutral body).
      if (!saved.meta.changes) await unpost(db, gh, r.device, number, r.id, commentId, now);
    } catch (e) {
      failed++;
      await noteFailure(db, "forward", e, now);
      if (gone(e)) {
        // Its issue was deleted: the group's next report opens a new one (or
        // goes onto another of the group's), so the next try differs and
        // this one isn't counted. By the issue, not the key: a keyboard's
        // older rows have a key of another form.
        await db.prepare("UPDATE reports SET group_key = NULL WHERE issue_number = ?1").bind(number ?? 0).run();
      } else if (!passing(e)) {
        // GitHub refuses this report itself (a 422, say): left out after MAX_ATTEMPTS.
        await db.prepare("UPDATE reports SET attempts = attempts + 1 WHERE id = ?1").bind(r.id).run();
      }
      if (blocked(e)) break;
    }
  }
  return { issues, comments, failed };
}

/** A comment whose report is already deleted: deleted now, or queued for
 *  the next hour's clearForgotten if GitHub can't take it right now. */
async function unpost(db: D1Database, gh: GitHub, device: string, issue: number, reportId: number, commentId: number, now: Date): Promise<void> {
  try {
    await gh.deleteComment(commentId);
  } catch {
    await db
      .prepare("INSERT INTO forget_queue (device, issue_number, report_id, comment_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)")
      .bind(device, issue, reportId, commentId, now.toISOString())
      .run();
  }
}

/** How the comment with a user's answer starts: clearForgotten finds it by this. */
const answerHeading = (report: number) => `### Answer to report #${report}`;

/** Step 2b: what users wrote back, onto their report's issue. One GitHub
 *  refuses MAX_ATTEMPTS times is left out; it stays in D1. */
export async function postAnswers(db: D1Database, gh: GitHub, now = new Date()): Promise<number> {
  const { results } = await db
    .prepare(
      `SELECT a.id, a.body, a.created_at, r.id AS report, r.device, r.issue_number, r.locale FROM answers a JOIN reports r ON r.id = a.report_id
       WHERE a.comment_id IS NULL AND a.attempts < ?1 AND r.issue_number > 0 ORDER BY a.id LIMIT ?2`,
    )
    .bind(MAX_ATTEMPTS, REPORTS_PER_RUN)
    .all<{ id: number; body: string; created_at: string; report: number; device: string; issue_number: number; locale: string }>();
  let posted = 0;
  for (const a of results) {
    try {
      const text = `${answerHeading(a.report)}\n\n${a.device} · ${a.locale} · ${a.created_at}\n\n${fenced(a.body)}`;
      const commentId = await gh.comment(a.issue_number, text);
      const saved = await db.prepare("UPDATE answers SET comment_id = ?1 WHERE id = ?2").bind(commentId, a.id).run();
      // "Delete my data" came in between: its comment goes straight away.
      if (saved.meta.changes) posted++;
      else await unpost(db, gh, a.device, a.issue_number, a.report, commentId, now);
    } catch (e) {
      await noteFailure(db, "answers", e, now);
      if (!passing(e)) await db.prepare("UPDATE answers SET attempts = attempts + 1 WHERE id = ?1").bind(a.id).run();
      if (blocked(e)) break;
    }
  }
  return posted;
}

/** Step 3: our replies on the issues, into D1 for the reports they name. */
export async function takeReplies(db: D1Database, gh: GitHub, now = new Date()): Promise<number> {
  const cursor = await db.prepare("SELECT value FROM meta WHERE name = 'comments_since'").first<{ value: string }>();
  const since = cursor?.value ?? new Date(now.getTime() - 7 * DAY_MS).toISOString();
  const comments = await gh.commentsSince(since);
  let taken = 0;
  let latest = since;
  for (const c of comments) {
    if (c.createdAt > latest) latest = c.createdAt;
    if (!c.owner) continue;
    const reply = parseReply(c.body);
    if (!reply) continue;
    const { results } = await db.prepare("SELECT id FROM reports WHERE issue_number = ?1 ORDER BY id").bind(c.issue).all<{ id: number }>();
    const ids =
      reply.target === "all"
        ? results.map((r) => r.id)
        : reply.target === "only"
          ? results.length === 1
            ? [results[0].id]
            : []
          : results.some((r) => r.id === reply.target)
            ? [reply.target]
            : [];
    for (const id of ids) {
      const inserted = await db
        .prepare("INSERT OR IGNORE INTO replies (report_id, created_at, comment_id, body, solved_in, asks) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
        .bind(id, c.createdAt, c.id, reply.text, reply.solvedIn, reply.asks ? 1 : 0)
        .run();
      if (inserted.meta.changes) taken++;
      await db.prepare("UPDATE reports SET status = ?1 WHERE id = ?2").bind(reply.solvedIn === null ? "answered" : "solved", id).run();
    }
  }
  await db
    .prepare("INSERT INTO meta (name, value) VALUES ('comments_since', ?1) ON CONFLICT (name) DO UPDATE SET value = excluded.value")
    .bind(latest)
    .run();
  return taken;
}

/** Queue the GitHub copies of the reports matching `where` for deletion
 *  (before their rows go). `where` uses ?2, ?3… for `binds`. */
export async function queueForget(db: D1Database, where: string, binds: unknown[], now: Date): Promise<void> {
  await db
    .prepare(
      `INSERT INTO forget_queue (device, issue_number, report_id, comment_id, created_at)
       SELECT device, issue_number, id, comment_id, ?1 FROM reports WHERE issue_number > 0 AND (${where})`,
    )
    .bind(now.toISOString(), ...binds)
    .run();
}

/** The same for reports already deleted (`DELETE … RETURNING`) that aren't
 *  queued yet: one the hourly job put on GitHub between queueForget and the
 *  delete. */
export async function queueRemoved(
  db: D1Database,
  rows: { id: number; device: string; issue_number: number | null; comment_id: number | null }[],
  now: Date,
): Promise<void> {
  for (const r of rows) {
    if (!r.issue_number || r.issue_number <= 0) continue;
    await db
      .prepare(
        `INSERT INTO forget_queue (device, issue_number, report_id, comment_id, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM forget_queue WHERE report_id = ?3)`,
      )
      .bind(r.device, r.issue_number, r.id, r.comment_id, now.toISOString())
      .run();
  }
}

/** Step 1: a report's comment, and our replies naming it, are deleted. A
 *  row goes only once that is done or GitHub says the issue is gone; rows
 *  GitHub keeps refusing are counted and go last, behind the rest. */
export async function clearForgotten(db: D1Database, gh: GitHub, now = new Date()): Promise<number> {
  const { results } = await db.prepare("SELECT id, issue_number, report_id, comment_id, attempts FROM forget_queue ORDER BY attempts, id LIMIT 20").all<{
    id: number;
    issue_number: number;
    report_id: number | null;
    comment_id: number | null;
    attempts: number;
  }>();
  let deleted = 0;
  for (const q of results) {
    try {
      if (q.comment_id) {
        await gh.deleteComment(q.comment_id);
        deleted++;
      }
      if (q.report_id) {
        const naming = new RegExp(`^(?:/(cevap|cozuldu|soru)\\s+#|### Answer to report #)${q.report_id}(?!\\d)`, "i");
        for (const c of await gh.issueComments(q.issue_number)) {
          if (c.id !== q.comment_id && (naming.test(c.body.trim()) || c.body.includes(`| Report | #${q.report_id} ·`))) {
            await gh.deleteComment(c.id);
            deleted++;
          }
        }
      }
      await db.prepare("DELETE FROM forget_queue WHERE id = ?1").bind(q.id).run();
    } catch (e) {
      // The issue is gone, and every comment on it with it: done. (A gone
      // comment already counts as deleted in deleteComment.)
      if (gone(e)) {
        await db.prepare("DELETE FROM forget_queue WHERE id = ?1").bind(q.id).run();
        continue;
      }
      await noteFailure(db, "forget", e, now);
      // Kept until GitHub confirms: an expired token, a rate limit or an
      // outage only waits for the next hour; a refusal is counted.
      if (!passing(e)) await db.prepare("UPDATE forget_queue SET attempts = attempts + 1 WHERE id = ?1").bind(q.id).run();
      if (blocked(e)) break;
    }
  }
  return deleted;
}

/** Step 4: what the privacy policy says isn't kept, goes. */
export async function purge(db: D1Database, now = new Date()): Promise<void> {
  const old = new Date(now.getTime() - 180 * DAY_MS).toISOString();
  const solvedLong = new Date(now.getTime() - 30 * DAY_MS).toISOString();
  const expired = (a: string, b: string) =>
    `created_at < ${a} OR (status = 'solved' AND id IN (SELECT report_id FROM replies WHERE solved_in IS NOT NULL GROUP BY report_id HAVING MAX(created_at) < ${b}))`;
  await queueForget(db, expired("?2", "?3"), [old, solvedLong], now);
  // The reports first: when one was solved is read from its replies, so
  // with those gone it would stay for the full 180 days.
  await db.prepare(`DELETE FROM reports WHERE ${expired("?1", "?2")}`).bind(old, solvedLong).run();
  await db.prepare("DELETE FROM replies WHERE report_id NOT IN (SELECT id FROM reports)").run();
  await db.prepare("DELETE FROM answers WHERE report_id NOT IN (SELECT id FROM reports)").run();
  const mailGone = new Date(now.getTime() - 90 * DAY_MS).toISOString();
  await db
    .prepare(
      "UPDATE reports SET email = NULL WHERE email IS NOT NULL AND COALESCE((SELECT MAX(created_at) FROM replies p WHERE p.report_id = reports.id), created_at) < ?1",
    )
    .bind(mailGone)
    .run();
  const answersGone = new Date(now.getTime() - SURVEY_ANSWER_DAYS * DAY_MS).toISOString();
  await db.prepare("DELETE FROM survey_answers WHERE created_at < ?1").bind(answersGone).run();
  const usageGone = new Date(now.getTime() - USAGE_DAYS * DAY_MS).toISOString();
  await db.prepare("DELETE FROM usage_batches WHERE created_at < ?1").bind(usageGone).run();
  const counters = new Date(now.getTime() - 2 * DAY_MS).toISOString().slice(0, 10);
  await db.prepare("DELETE FROM counters WHERE day < ?1").bind(counters).run();
}

/** GitHub's REST API with a fine-grained token limited to the inbox repository. */
export function restGitHub(token: string, repo: string, fetcher: typeof fetch = fetch): GitHub {
  const call = async (path: string, init: RequestInit = {}) => {
    const res = await fetcher(`https://api.github.com/repos/${repo}${path}`, {
      ...init,
      headers: {
        authorization: `Bearer ${token}`,
        accept: "application/vnd.github+json",
        "x-github-api-version": "2022-11-28",
        "user-agent": "keymotion-api",
        "content-type": "application/json",
      },
    });
    if (!res.ok) throw new GitHubError(res.status, path);
    return res.status === 204 ? null : res.json();
  };
  const pages = async <T>(path: string, max = 10): Promise<T[]> => {
    const out: T[] = [];
    for (let page = 1; page <= max; page++) {
      const list = (await call(`${path}${path.includes("?") ? "&" : "?"}per_page=100&page=${page}`)) as T[];
      out.push(...list);
      if (list.length < 100) break;
    }
    return out;
  };
  return {
    async createIssue(title, body, labels) {
      const issue = (await call("/issues", { method: "POST", body: JSON.stringify({ title, body, labels }) })) as { number: number };
      return issue.number;
    },
    async comment(issue, body) {
      const c = (await call(`/issues/${issue}/comments`, { method: "POST", body: JSON.stringify({ body }) })) as { id: number };
      return c.id;
    },
    async issueComments(issue) {
      const list = await pages<{ id: number; body: string | null }>(`/issues/${issue}/comments`);
      return list.map((c) => ({ id: c.id, body: c.body ?? "" }));
    },
    async deleteComment(id) {
      try {
        await call(`/issues/comments/${id}`, { method: "DELETE" });
      } catch (e) {
        if (!gone(e)) throw e;
      }
    },
    async commentsSince(since) {
      const list = await pages<{ id: number; issue_url: string; body: string; author_association: string; created_at: string }>(
        `/issues/comments?sort=created&direction=asc&since=${encodeURIComponent(since)}`,
        5,
      );
      return list.map((c) => ({
        id: c.id,
        issue: Number(c.issue_url.split("/").pop()),
        body: c.body ?? "",
        owner: c.author_association === "OWNER",
        createdAt: c.created_at,
      }));
    },
  };
}
