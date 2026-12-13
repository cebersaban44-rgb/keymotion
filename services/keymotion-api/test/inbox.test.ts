import { describe, expect, it } from "vitest";
import { handle, type Env } from "../src/index";
import {
  clean,
  clearForgotten,
  fenced,
  GitHubError,
  groupKey,
  ISSUE_BODY,
  ISSUES_PER_DAY,
  MAX_ATTEMPTS,
  openIssues,
  parseReply,
  purge,
  restGitHub,
  takeReplies,
  type Comment,
  type GitHub,
} from "../src/inbox";
import { sha256Hex } from "../src/validate";
import { fakeD1, fakeEvents } from "./fakes";

const UA = { "user-agent": "Keymotion/1.4.0 (Windows)", "content-type": "application/json" };
const KEY = "k".repeat(43);

function fakeGitHub() {
  const issues: { number: number; title: string; body: string; labels: string[] }[] = [];
  const comments: { id: number; issue: number; body: string }[] = [];
  let incoming: Comment[] = [];
  let failNext: number | null = null;
  const gh: GitHub = {
    async createIssue(title, body, labels) {
      issues.push({ number: issues.length + 1, title, body, labels });
      return issues.length;
    },
    async comment(issue, body) {
      if (failNext) {
        const s = failNext;
        failNext = null;
        throw new GitHubError(s, "/comments");
      }
      const id = 100 + comments.length;
      comments.push({ id, issue, body });
      return id;
    },
    async commentsSince(since) {
      return incoming.filter((c) => c.createdAt > since);
    },
    async issueComments(issue) {
      return comments.filter((c) => c.issue === issue).map((c) => ({ id: c.id, body: c.body }));
    },
    async deleteComment(id) {
      const i = comments.findIndex((c) => c.id === id);
      if (i >= 0) comments.splice(i, 1);
    },
  };
  return { gh, issues, comments, reply: (c: Comment[]) => (incoming = c), fail: (s: number) => (failNext = s) };
}

async function setup() {
  const env: Env = { DB: fakeD1(), EVENTS: fakeEvents(), STAGE: "test", INBOX_REPO: "o/inbox" };
  const send = async (device: string, body: string, extra: Record<string, unknown> = {}, key = KEY) => {
    const r = { v: 1, device, version: "1.4.0", channel: "github", locale: "tr", inboxHash: await sha256Hex(key), kind: "problem", body, ...extra };
    const res = await handle(new Request("https://api.test/v1/reports", { method: "POST", headers: UA, body: JSON.stringify(r) }), env);
    expect(res.status).toBe(200);
    return ((await res.json()) as { id: number }).id;
  };
  const mine = async (device: string, key = KEY) =>
    (
      await (await handle(new Request("https://api.test/v1/inbox/mine", { method: "POST", headers: UA, body: JSON.stringify({ device, key }) }), env)).json<{
        items: { report: number; reply: string | null; solvedIn: string | null; status: string }[];
      }>()
    ).items;
  return { env, send, mine };
}

describe("reports to issues", () => {
  it("puts each report in its own comment on its problem's issue, with a neutral issue body", async () => {
    const { env, send } = await setup();
    const { gh, issues, comments } = fakeGitHub();
    await send("KM-AAAA-0001", "Lights stay off", { model: "AJAZZ AK980 PRO", errorKey: "err.save", email: "a@b.co" });
    await send("KM-AAAA-0002", "Same here", { model: "AJAZZ AK980 PRO", errorKey: "err.save" });
    await send("KM-AAAA-0003", "Something else", { model: "AJAZZ AK980 PRO", errorKey: "err.upload" });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 2, comments: 1, failed: 0 });
    expect(issues.map((i) => i.title)).toEqual(["problem · AJAZZ AK980 PRO · err.save", "problem · AJAZZ AK980 PRO · err.upload"]);
    expect(issues[0].body).toBe(ISSUE_BODY);
    expect(comments.map((c) => c.issue)).toEqual([1, 1, 2]);
    expect(comments[0].body).toMatch(/^### Report #1\n/);
    expect(comments[0].body).toContain("| E-mail | yes (in D1 only) |");
    expect(comments[0].body).not.toContain("a@b.co");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 0, failed: 0 });
  });

  it("one report that keeps failing doesn't stop the others", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "Too big for GitHub", { errorKey: "err.a" });
    await send("KM-AAAA-0002", "Fine", { errorKey: "err.b" });
    for (let i = 0; i < MAX_ATTEMPTS; i++) {
      fail(422);
      await openIssues(env.DB, gh);
    }
    expect(comments.map((c) => c.body.slice(0, 13))).toContain("### Report #2");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 0, failed: 0 });
  });

  it("stops opening issues at the daily limit but still comments, and goes on the next day", async () => {
    const { env, send } = await setup();
    const { gh } = fakeGitHub();
    const now = new Date();
    await send("KM-AAAA-0001", "First", { errorKey: "err.save" });
    await openIssues(env.DB, gh, now);
    await env.DB.prepare("UPDATE counters SET value = ?1 WHERE name = 'issues'").bind(ISSUES_PER_DAY).run();
    await send("KM-AAAA-0002", "New problem", { errorKey: "err.other" });
    await send("KM-AAAA-0003", "Same as first", { errorKey: "err.save" });
    expect(await openIssues(env.DB, gh, now)).toEqual({ issues: 0, comments: 1, failed: 0 });
    expect(await openIssues(env.DB, gh, new Date(now.getTime() + 86_400_000))).toEqual({ issues: 1, comments: 0, failed: 0 });
  });
});

describe("replies", () => {
  it("a reply reaches the report it names; -hepsi reaches all; plain only a single report", async () => {
    const { env, send, mine } = await setup();
    const { gh, reply } = fakeGitHub();
    const a = await send("KM-AAAA-0001", "Lights stay off", { errorKey: "err.save" });
    const b = await send("KM-AAAA-0002", "Same", { errorKey: "err.save" }, "z".repeat(43));
    await openIssues(env.DB, gh);
    reply([
      { id: 10, issue: 1, body: `/cevap #${a} Only for you.`, owner: true, createdAt: "2099-01-01T10:00:00Z" },
      { id: 11, issue: 1, body: "/cevap Ambiguous on a shared issue.", owner: true, createdAt: "2099-01-01T10:01:00Z" },
      { id: 12, issue: 1, body: "/cevap-hepsi Thanks, everyone.", owner: true, createdAt: "2099-01-01T10:02:00Z" },
      { id: 13, issue: 1, body: `/cevap #${a} not the owner`, owner: false, createdAt: "2099-01-01T10:03:00Z" },
      { id: 14, issue: 1, body: "/cozuldu-hepsi 1.4.1 Fixed.", owner: true, createdAt: "2099-01-01T11:00:00Z" },
      { id: 15, issue: 1, body: "/cevap #999 not on this issue", owner: true, createdAt: "2099-01-01T11:01:00Z" },
    ]);
    expect(await takeReplies(env.DB, gh)).toBe(5);
    expect(await takeReplies(env.DB, gh)).toBe(0);
    expect((await mine("KM-AAAA-0001")).map((i) => i.reply)).toEqual(["Only for you.", "Thanks, everyone.", "Fixed."]);
    const theirs = await mine("KM-AAAA-0002", "z".repeat(43));
    expect(theirs.map((i) => i.reply)).toEqual(["Thanks, everyone.", "Fixed."]);
    expect(theirs[0].report).toBe(b);
    expect(theirs[1].solvedIn).toBe("1.4.1");
  });

  it("parses the commands", () => {
    expect(parseReply("/cevap #12  Hello\nsecond line")).toEqual({ target: 12, text: "Hello\nsecond line", solvedIn: null });
    expect(parseReply("/cevap-hepsi Hi")).toEqual({ target: "all", text: "Hi", solvedIn: null });
    expect(parseReply("/cevap Hi")).toEqual({ target: "only", text: "Hi", solvedIn: null });
    expect(parseReply("/cozuldu #3 1.4.1")).toEqual({ target: 3, text: "", solvedIn: "1.4.1" });
    expect(parseReply("/cevap-hepsi #3 both")).toBeNull();
    expect(parseReply("/cevapx Hi")).toBeNull();
    expect(parseReply("/cevap")).toBeNull();
    expect(parseReply("thanks /cevap")).toBeNull();
  });
});

describe("delete my data", () => {
  it("deletes only the key holder's report comment and our replies naming it", async () => {
    const { env, send } = await setup();
    const { gh, comments } = fakeGitHub();
    const mineId = await send("KM-AAAA-0001", "Mine", { errorKey: "err.save", email: "me@x.co" });
    await send("KM-AAAA-0002", "Theirs", { errorKey: "err.save" }, "z".repeat(43));
    await openIssues(env.DB, gh);
    comments.push({ id: 900, issue: 1, body: `/cevap #${mineId} quoting your text` });
    const call = (device: string, key: string) =>
      handle(new Request("https://api.test/v1/forget", { method: "POST", headers: UA, body: JSON.stringify({ device, key }) }), env);
    // Someone claiming the victim's number with their own key deletes nothing.
    expect(await (await call("KM-AAAA-0001", "x".repeat(43))).json()).toEqual({ ok: true, deleted: 0 });
    expect(await (await call("KM-AAAA-0001", KEY)).json()).toEqual({ ok: true, deleted: 1 });
    expect(await clearForgotten(env.DB, gh)).toBe(2);
    expect(comments.map((c) => c.body.slice(0, 13))).toEqual(["### Report #2"]);
    const left = await env.DB.prepare("SELECT device FROM reports").all<{ device: string }>();
    expect(left.results).toEqual([{ device: "KM-AAAA-0002" }]);
    expect(await clearForgotten(env.DB, gh)).toBe(0);
  });
});

describe("keeping only what the policy says", () => {
  it("deletes old reports with their comments, old e-mails, and old counters", async () => {
    const { env, send } = await setup();
    const { gh, comments } = fakeGitHub();
    await send("KM-AAAA-0001", "Old one", { errorKey: "err.a" });
    await send("KM-AAAA-0002", "Recent with mail", { errorKey: "err.b", email: "x@y.co" });
    await openIssues(env.DB, gh);
    await env.DB.prepare("UPDATE reports SET created_at = '2026-01-01T00:00:00Z' WHERE id = 1").run();
    await env.DB.prepare("UPDATE reports SET created_at = ?1 WHERE id = 2").bind(new Date(Date.now() - 100 * 86_400_000).toISOString()).run();
    await env.DB.prepare("INSERT INTO counters (name, day, value) VALUES ('reports:KM-OLD', '2026-01-01', 3)").run();
    await purge(env.DB);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(comments).toHaveLength(1);
    const rows = await env.DB.prepare("SELECT id, email FROM reports").all<{ id: number; email: string | null }>();
    expect(rows.results).toEqual([{ id: 2, email: null }]);
    expect(await env.DB.prepare("SELECT 1 FROM counters WHERE name = 'reports:KM-OLD'").first()).toBeNull();
  });
});

describe("safety of what goes to GitHub", () => {
  it("cannot break out of the code block, mention anyone or link in a cell", () => {
    const f = fenced("```\n@octocat look ````");
    expect(f.startsWith("`````text\n")).toBe(true);
    expect(clean("@octocat\nhi")).toBe("＠octocat hi");
    expect(clean("![x](http://evil) | [a](b)")).toBe("\\!\\[x\\]\\(http://evil\\) \\| \\[a\\]\\(b\\)");
    expect(groupKey({ kind: "problem", error_key: null })).toBeNull();
    expect(groupKey({ kind: "unsupported", fingerprint: "0C45:8009/1.06", model: null })).toBe("unsupported:-:0C45:8009/1.06");
  });

  it("calls GitHub with the token and the API version, and reads pages", async () => {
    const calls: string[] = [];
    const fetcher = (async (url: string, init: RequestInit) => {
      calls.push(`${init.method ?? "GET"} ${url}`);
      const h = init.headers as Record<string, string>;
      expect(h.authorization).toBe("Bearer t0ken");
      expect(h["x-github-api-version"]).toBe("2022-11-28");
      if (init.method === "DELETE") return new Response(null, { status: url.endsWith("/7") ? 404 : 204 });
      const page = url.match(/&page=(\d+)$/)?.[1];
      if (page === "1") return new Response(JSON.stringify(Array.from({ length: 100 }, (_, i) => ({ id: i, body: "" }))), { status: 200 });
      if (page === "2") return new Response(JSON.stringify([{ id: 100, body: "x" }]), { status: 200 });
      return new Response(JSON.stringify({ number: 7, id: 7 }), { status: 201 });
    }) as unknown as typeof fetch;
    const gh = restGitHub("t0ken", "o/inbox", fetcher);
    expect(await gh.createIssue("t", "b", ["kind:problem"])).toBe(7);
    expect(await gh.issueComments(3)).toHaveLength(101);
    await gh.deleteComment(7);
    expect(calls[0]).toBe("POST https://api.github.com/repos/o/inbox/issues");
  });
});
