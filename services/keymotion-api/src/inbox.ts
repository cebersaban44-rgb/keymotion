// The hourly job (plan: Konu 2.7 and 2.8):
// 1. New reports become issues in the private keymotion-inbox repository;
//    a report of a problem that already has an issue (same group key) is a
//    comment on it. At most ISSUES_PER_DAY new issues a day; the rest wait.
// 2. Our replies, written on an issue as `/cevap …` or `/cozuldu 1.4.1 …`,
//    are taken into D1, where the app reads them (/v1/inbox/mine).
// Only comments by the repository's owner count as replies. The e-mail
// address never goes to GitHub, only whether there is one.

export const ISSUES_PER_DAY = 50;
export const REPORTS_PER_RUN = 25;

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
  comment(issue: number, body: string): Promise<void>;
  /** Comments on any issue of the repository updated after `since`, oldest first. */
  commentsSince(since: string): Promise<Comment[]>;
  /** The issue's body, and its comments (id and body). */
  issue(number: number): Promise<{ body: string; comments: { id: number; body: string }[] }>;
  editIssue(number: number, body: string): Promise<void>;
  editComment(id: number, body: string): Promise<void>;
}

export const CLEARED = "_Deleted at the reporter's request (Delete my data)._";

/** "Delete my data", second half: the issue body or the comments that carried
 *  a deleted report (they name its device number) are replaced. */
export async function clearForgotten(db: D1Database, gh: GitHub): Promise<number> {
  const { results } = await db.prepare("SELECT id, device, issue_number FROM forget_queue ORDER BY id LIMIT 20").all<{
    id: number;
    device: string;
    issue_number: number;
  }>();
  let cleared = 0;
  for (const q of results) {
    const issue = await gh.issue(q.issue_number);
    const mark = `| Device | ${q.device} |`;
    if (issue.body.includes(mark)) {
      await gh.editIssue(q.issue_number, CLEARED);
      cleared++;
    }
    for (const c of issue.comments) {
      if (c.body.includes(mark)) {
        await gh.editComment(c.id, CLEARED);
        cleared++;
      }
    }
    await db.prepare("DELETE FROM forget_queue WHERE id = ?1").bind(q.id).run();
  }
  return cleared;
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

/** Reports of the same problem share this: kind and the keyboard fingerprint (or error key). */
export function groupKey(r: { kind: string; fingerprint?: string | null; error_key?: string | null; model?: string | null }): string | null {
  const what = r.kind === "problem" || r.kind === "crash" ? r.error_key : r.fingerprint;
  return what ? `${r.kind}:${r.model ?? "-"}:${what}` : null;
}

/** A label-safe, mention-free short text (no @, no newlines, ≤ 60 characters). */
export function clean(s: string | null | undefined, max = 60): string {
  return (s ?? "").replace(/[\r\n\t]+/g, " ").replace(/@/g, "＠").trim().slice(0, max);
}

/** A code fence longer than any run of backticks in the text, so the text cannot close it. */
export function fenced(text: string): string {
  const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map((m) => m[0].length));
  const fence = "`".repeat(longest + 1);
  return `${fence}text\n${text}\n${fence}`;
}

export function issueTitle(r: ReportRow): string {
  const parts = [r.kind, clean(r.model, 40) || "no keyboard", clean(r.error_key ?? r.firmware, 40)].filter(Boolean);
  return parts.join(" · ");
}

export function issueBody(r: ReportRow): string {
  const rows: [string, string][] = [
    ["Report", `#${r.id} · ${r.created_at}`],
    ["Device", r.device],
    ["Keymotion", `${r.app_version} (${r.channel}) · ${r.locale}${r.country ? ` · ${r.country}` : ""}`],
    ["Keyboard", [clean(r.model, 80), r.firmware ? `firmware ${clean(r.firmware, 40)}` : ""].filter(Boolean).join(" · ") || "-"],
    ["Fingerprint", clean(r.fingerprint, 80) || "-"],
    ["Error", clean(r.error_key, 80) || "-"],
    ["E-mail", r.email ? "yes (in D1 only)" : "no"],
    ["Notify when supported", r.notify_supported ? "yes" : "no"],
  ];
  const table = ["| | |", "|---|---|", ...rows.map(([k, v]) => `| ${k} | ${v.replace(/\|/g, "\\|")} |`)].join("\n");
  const help = "Reply with `/cevap <text>`; mark solved with `/cozuldu <version> <text>`.";
  return `${table}\n\n${fenced(r.body)}\n\n${help}`;
}

export function labels(r: ReportRow): string[] {
  return [`kind:${r.kind}`, `lang:${r.locale}`, `from:${r.channel}`, `v${r.app_version}`].map((l) => clean(l, 50));
}

/** `/cevap text` or `/cozuldu 1.4.1 text`; anything else is not a reply. */
export function parseReply(body: string): { text: string; solvedIn: string | null } | null {
  const m = body.trim().match(/^\/(cevap|cozuldu)\b[ \t]*([\s\S]*)$/i);
  if (!m) return null;
  let rest = m[2].trim();
  let solvedIn: string | null = null;
  if (m[1].toLowerCase() === "cozuldu") {
    const v = rest.match(/^(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\b[ \t]*/);
    solvedIn = v ? v[1] : "";
    rest = v ? rest.slice(v[0].length).trim() : rest;
  }
  if (!rest && solvedIn === null) return null;
  return { text: rest.slice(0, 8000), solvedIn };
}

const day = (now: Date) => now.toISOString().slice(0, 10);

async function issuesToday(db: D1Database, now: Date): Promise<number> {
  const row = await db.prepare("SELECT value FROM counters WHERE name = 'issues' AND day = ?1").bind(day(now)).first<{ value: number }>();
  return row?.value ?? 0;
}

/** Step 1: reports without an issue get one, or a comment on their group's issue. */
export async function openIssues(db: D1Database, gh: GitHub, now = new Date()): Promise<{ issues: number; comments: number }> {
  const { results } = await db
    .prepare("SELECT * FROM reports WHERE issue_number IS NULL ORDER BY id LIMIT ?1")
    .bind(REPORTS_PER_RUN)
    .all<ReportRow>();
  let issues = 0;
  let comments = 0;
  for (const r of results) {
    const key = groupKey(r);
    const existing = key
      ? await db
          .prepare("SELECT issue_number FROM reports WHERE group_key = ?1 AND issue_number IS NOT NULL AND status != 'solved' ORDER BY id DESC LIMIT 1")
          .bind(key)
          .first<{ issue_number: number }>()
      : null;
    let number: number;
    if (existing) {
      await gh.comment(existing.issue_number, `Another report of this (${r.device}).\n\n${issueBody(r)}`);
      number = existing.issue_number;
      comments++;
    } else {
      if ((await issuesToday(db, now)) >= ISSUES_PER_DAY) break;
      number = await gh.createIssue(issueTitle(r), issueBody(r), labels(r));
      await db
        .prepare("INSERT INTO counters (name, day, value) VALUES ('issues', ?1, 1) ON CONFLICT (name, day) DO UPDATE SET value = value + 1")
        .bind(day(now))
        .run();
      issues++;
    }
    await db.prepare("UPDATE reports SET issue_number = ?1, group_key = ?2 WHERE id = ?3").bind(number, key, r.id).run();
  }
  return { issues, comments };
}

/** Step 2: our replies on the issues, into D1 for every report of that issue. */
export async function takeReplies(db: D1Database, gh: GitHub, now = new Date()): Promise<number> {
  const cursor = await db.prepare("SELECT value FROM meta WHERE name = 'comments_since'").first<{ value: string }>();
  const since = cursor?.value ?? new Date(now.getTime() - 7 * 86400_000).toISOString();
  const comments = await gh.commentsSince(since);
  let taken = 0;
  let latest = since;
  for (const c of comments) {
    if (c.createdAt > latest) latest = c.createdAt;
    if (!c.owner) continue;
    const reply = parseReply(c.body);
    if (!reply) continue;
    const { results } = await db.prepare("SELECT id FROM reports WHERE issue_number = ?1").bind(c.issue).all<{ id: number }>();
    for (const { id } of results) {
      const inserted = await db
        .prepare("INSERT OR IGNORE INTO replies (report_id, created_at, comment_id, body, solved_in) VALUES (?1, ?2, ?3, ?4, ?5)")
        .bind(id, c.createdAt, c.id, reply.text, reply.solvedIn)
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
    if (!res.ok) throw new Error(`GitHub ${res.status} on ${path}`);
    return res.json();
  };
  return {
    async createIssue(title, body, labels) {
      const issue = (await call("/issues", { method: "POST", body: JSON.stringify({ title, body, labels }) })) as { number: number };
      return issue.number;
    },
    async comment(issue, body) {
      await call(`/issues/${issue}/comments`, { method: "POST", body: JSON.stringify({ body }) });
    },
    async issue(number) {
      const issue = (await call(`/issues/${number}`)) as { body: string | null };
      const comments = (await call(`/issues/${number}/comments?per_page=100`)) as { id: number; body: string | null }[];
      return { body: issue.body ?? "", comments: comments.map((c) => ({ id: c.id, body: c.body ?? "" })) };
    },
    async editIssue(number, body) {
      await call(`/issues/${number}`, { method: "PATCH", body: JSON.stringify({ body }) });
    },
    async editComment(id, body) {
      await call(`/issues/comments/${id}`, { method: "PATCH", body: JSON.stringify({ body }) });
    },
    async commentsSince(since) {
      const list = (await call(`/issues/comments?sort=created&direction=asc&per_page=100&since=${encodeURIComponent(since)}`)) as {
        id: number;
        issue_url: string;
        body: string;
        author_association: string;
        created_at: string;
      }[];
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
