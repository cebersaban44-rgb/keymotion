import { describe, expect, it } from "vitest";
import { handle, type Env } from "../src/index";
import { clean, CLEARED, clearForgotten, fenced, groupKey, ISSUES_PER_DAY, openIssues, parseReply, restGitHub, takeReplies, type Comment, type GitHub } from "../src/inbox";
import { sha256Hex } from "../src/validate";
import { fakeD1, fakeEvents } from "./fakes";

const UA = { "user-agent": "Keymotion/1.4.0 (Windows)", "content-type": "application/json" };
const KEY = "k".repeat(43);

function fakeGitHub() {
  const issues: { number: number; title: string; body: string; labels: string[] }[] = [];
  const comments: { id: number; issue: number; body: string }[] = [];
  let incoming: Comment[] = [];
  const gh: GitHub = {
    async createIssue(title, body, labels) {
      issues.push({ number: issues.length + 1, title, body, labels });
      return issues.length;
    },
    async comment(issue, body) {
      comments.push({ id: 100 + comments.length, issue, body });
    },
    async issue(number) {
      const i = issues.find((x) => x.number === number)!;
      return { body: i.body, comments: comments.filter((c) => c.issue === number).map((c) => ({ id: c.id, body: c.body })) };
    },
    async editIssue(number, body) {
      issues.find((x) => x.number === number)!.body = body;
    },
    async editComment(id, body) {
      comments.find((c) => c.id === id)!.body = body;
    },
    async commentsSince(since) {
      return incoming.filter((c) => c.createdAt > since);
    },
  };
  return { gh, issues, comments, reply: (c: Comment[]) => (incoming = c) };
}

async function setup() {
  const env: Env = { DB: fakeD1(), EVENTS: fakeEvents(), STAGE: "test", INBOX_REPO: "o/inbox" };
  const send = async (device: string, body: string, extra: Record<string, unknown> = {}) => {
    const r = { v: 1, device, version: "1.4.0", channel: "github", locale: "tr", inboxHash: await sha256Hex(KEY), kind: "problem", body, ...extra };
    const res = await handle(new Request("https://api.test/v1/reports", { method: "POST", headers: UA, body: JSON.stringify(r) }), env);
    expect(res.status).toBe(200);
  };
  return { env, send };
}

describe("reports to issues", () => {
  it("opens one issue per problem and comments for the same problem elsewhere", async () => {
    const { env, send } = await setup();
    const { gh, issues, comments } = fakeGitHub();
    await send("KM-AAAA-0001", "Lights stay off", { model: "AJAZZ AK980 PRO", errorKey: "err.save", email: "a@b.co" });
    await send("KM-AAAA-0002", "Same here", { model: "AJAZZ AK980 PRO", errorKey: "err.save" });
    await send("KM-AAAA-0003", "Something else", { model: "AJAZZ AK980 PRO", errorKey: "err.upload" });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 2, comments: 1 });
    expect(issues.map((i) => i.title)).toEqual(["problem · AJAZZ AK980 PRO · err.save", "problem · AJAZZ AK980 PRO · err.upload"]);
    expect(issues[0].body).toContain("| E-mail | yes (in D1 only) |");
    expect(issues[0].body).not.toContain("a@b.co");
    expect(issues[0].labels).toContain("kind:problem");
    expect(comments[0].issue).toBe(1);
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 0 });
  });

  it("stops at the daily issue limit and goes on the next day", async () => {
    const { env, send } = await setup();
    const { gh, issues } = fakeGitHub();
    const now = new Date("2026-12-13T10:00:00Z");
    await env.DB.prepare("INSERT INTO counters (name, day, value) VALUES ('issues', '2026-12-13', ?1)").bind(ISSUES_PER_DAY).run();
    await send("KM-AAAA-0001", "Waits for tomorrow");
    expect(await openIssues(env.DB, gh, now)).toEqual({ issues: 0, comments: 0 });
    expect(await openIssues(env.DB, gh, new Date("2026-12-14T10:00:00Z"))).toEqual({ issues: 1, comments: 0 });
    expect(issues).toHaveLength(1);
  });
});

describe("replies", () => {
  it("takes the owner's replies into every report of the issue, once", async () => {
    const { env, send } = await setup();
    const { gh, reply } = fakeGitHub();
    await send("KM-AAAA-0001", "Lights stay off", { errorKey: "err.save" });
    await send("KM-AAAA-0002", "Same", { errorKey: "err.save" });
    await openIssues(env.DB, gh);
    reply([
      { id: 10, issue: 1, body: "/cevap Thanks, looking into it.", owner: true, createdAt: "2099-01-01T10:00:00Z" },
      { id: 11, issue: 1, body: "/cevap I can't see this", owner: false, createdAt: "2099-01-01T10:05:00Z" },
      { id: 12, issue: 1, body: "Just a note to myself", owner: true, createdAt: "2099-01-01T10:06:00Z" },
      { id: 13, issue: 1, body: "/cozuldu 1.4.1 Fixed, please update.", owner: true, createdAt: "2099-01-01T11:00:00Z" },
    ]);
    expect(await takeReplies(env.DB, gh)).toBe(4);
    expect(await takeReplies(env.DB, gh)).toBe(0);
    const mine = await (
      await handle(new Request("https://api.test/v1/inbox/mine", { method: "POST", headers: UA, body: JSON.stringify({ device: "KM-AAAA-0002", key: KEY }) }), env)
    ).json<{ items: { reply: string; solvedIn: string | null; status: string }[] }>();
    expect(mine.items.map((i) => i.reply)).toEqual(["Thanks, looking into it.", "Fixed, please update."]);
    expect(mine.items[1].solvedIn).toBe("1.4.1");
    expect(mine.items[0].status).toBe("solved");
  });

  it("parses the commands", () => {
    expect(parseReply("/cevap  Hello\nsecond line")).toEqual({ text: "Hello\nsecond line", solvedIn: null });
    expect(parseReply("/cozuldu 1.4.1")).toEqual({ text: "", solvedIn: "1.4.1" });
    expect(parseReply("/cozuldu Fixed in the next one")).toEqual({ text: "Fixed in the next one", solvedIn: "" });
    expect(parseReply("/cevap")).toBeNull();
    expect(parseReply("thanks /cevap")).toBeNull();
  });
});

describe("safety of what goes to GitHub", () => {
  it("cannot break out of the code block or mention anyone", () => {
    const body = "```\n@octocat look ````";
    const f = fenced(body);
    expect(f.startsWith("`````text\n")).toBe(true);
    expect(clean("@octocat\nhi")).toBe("＠octocat hi");
    expect(groupKey({ kind: "problem", error_key: null })).toBeNull();
    expect(groupKey({ kind: "unsupported", fingerprint: "0C45:8009/1.06", model: null })).toBe("unsupported:-:0C45:8009/1.06");
  });

  it("calls GitHub with the token and the API version", async () => {
    const calls: { url: string; init: RequestInit }[] = [];
    const fetcher = (async (url: string, init: RequestInit) => {
      calls.push({ url, init });
      return new Response(JSON.stringify({ number: 7 }), { status: 201 });
    }) as unknown as typeof fetch;
    const gh = restGitHub("t0ken", "o/inbox", fetcher);
    expect(await gh.createIssue("t", "b", ["kind:problem"])).toBe(7);
    expect(calls[0].url).toBe("https://api.github.com/repos/o/inbox/issues");
    const h = calls[0].init.headers as Record<string, string>;
    expect(h.authorization).toBe("Bearer t0ken");
    expect(h["x-github-api-version"]).toBe("2022-11-28");
  });
});

describe("delete my data", () => {
  it("deletes the key holder's reports and clears what GitHub carried, nobody else's", async () => {
    const { env, send } = await setup();
    const { gh, issues, comments } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save", email: "me@x.co" });
    await send("KM-AAAA-0002", "Theirs", { errorKey: "err.save" });
    await openIssues(env.DB, gh);
    const call = (key: string) =>
      handle(new Request("https://api.test/v1/forget", { method: "POST", headers: UA, body: JSON.stringify({ device: "KM-AAAA-0001", key }) }), env);
    expect(await (await call("x".repeat(43))).json()).toEqual({ ok: true, deleted: 0 });
    expect(await (await call(KEY)).json()).toEqual({ ok: true, deleted: 1 });
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(issues[0].body).toBe(CLEARED);
    expect(comments[0].body).toContain("KM-AAAA-0002");
    const left = await env.DB.prepare("SELECT device, email FROM reports").all<{ device: string; email: string | null }>();
    expect(left.results).toEqual([{ device: "KM-AAAA-0002", email: null }]);
    expect(await clearForgotten(env.DB, gh)).toBe(0);
  });
});
