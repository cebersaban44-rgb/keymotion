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
  postAnswers,
  purge,
  restGitHub,
  takeReplies,
  TRANSLATION_BODY,
  type Comment,
  type GitHub,
} from "../src/inbox";
import { sha256Hex } from "../src/validate";
import { fakeD1, fakeEvents } from "./fakes";

const UA = { "user-agent": "Keymotion/1.4.0 (Windows)", "content-type": "application/json" };
const KEY = "k".repeat(43);

type Method = "createIssue" | "comment" | "issueComments" | "deleteComment";

function fakeGitHub() {
  const issues: { number: number; title: string; body: string; labels: string[] }[] = [];
  const comments: { id: number; issue: number; body: string }[] = [];
  let incoming: Comment[] = [];
  let nextId = 100;
  const failing: Record<Method, number[]> = { createIssue: [], comment: [], issueComments: [], deleteComment: [] };
  const calls: Record<Method, number> = { createIssue: 0, comment: 0, issueComments: 0, deleteComment: 0 };
  let afterComment: (() => Promise<unknown>) | null = null;
  // Each call takes the next status queued for its method, if any, and fails with it.
  const enter = (method: Method) => {
    calls[method]++;
    const status = failing[method].shift();
    if (status) throw new GitHubError(status, `/${method}`);
  };
  const gh: GitHub = {
    async createIssue(title, body, labels) {
      enter("createIssue");
      issues.push({ number: issues.length + 1, title, body, labels });
      return issues.length;
    },
    async comment(issue, body) {
      enter("comment");
      const id = nextId++;
      comments.push({ id, issue, body });
      // Something that happens while the comment is posted but not yet recorded.
      const then = afterComment;
      afterComment = null;
      if (then) await then();
      return id;
    },
    async commentsSince(since) {
      return incoming.filter((c) => c.createdAt > since);
    },
    async issueComments(issue) {
      enter("issueComments");
      return comments.filter((c) => c.issue === issue).map((c) => ({ id: c.id, body: c.body }));
    },
    async deleteComment(id) {
      enter("deleteComment");
      const i = comments.findIndex((c) => c.id === id);
      if (i >= 0) comments.splice(i, 1);
    },
  };
  return {
    gh,
    issues,
    comments,
    calls,
    reply: (c: Comment[]) => (incoming = c),
    fail: (method: Method, ...statuses: number[]) => failing[method].push(...statuses),
    afterComment: (f: () => Promise<unknown>) => (afterComment = f),
  };
}

const forgetMe = (env: Env, device: string, key = KEY) =>
  handle(new Request("https://api.test/v1/forget", { method: "POST", headers: UA, body: JSON.stringify({ device, key }) }), env);

const meta = async (env: Env, name: string) =>
  JSON.parse((await env.DB.prepare("SELECT value FROM meta WHERE name = ?1").bind(name).first<{ value: string }>())?.value ?? "null");

const count = async (env: Env, table: "reports" | "forget_queue") =>
  (await env.DB.prepare(`SELECT COUNT(*) AS n FROM ${table}`).first<{ n: number }>())?.n;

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
      fail("comment", 422);
      await openIssues(env.DB, gh);
    }
    expect(comments.map((c) => c.body.slice(0, 13))).toContain("### Report #2");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 0, failed: 0 });
  });

  it("an outage, an expired token or a rate limit uses up no tries, and the report goes once GitHub is back", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "Lights stay off", { errorKey: "err.save" });
    const at = new Date("2026-12-14T03:07:00Z");
    // Six hours of trouble: more than MAX_ATTEMPTS.
    for (const status of [503, 502, 500, 401, 403, 429]) {
      fail("createIssue", status);
      expect(await openIssues(env.DB, gh, at)).toEqual({ issues: 0, comments: 0, failed: 1 });
    }
    expect(await env.DB.prepare("SELECT attempts FROM reports").all()).toEqual({ results: [{ attempts: 0 }] });
    expect(await meta(env, "failure:forward")).toEqual({ at: at.toISOString(), status: 429, where: "/createIssue" });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 1, comments: 0, failed: 0 });
    expect(comments.map((c) => c.body.slice(0, 13))).toEqual(["### Report #1"]);
  });

  it("stops the run when GitHub turns the account away, and goes past an outage", async () => {
    const { env, send } = await setup();
    const { gh, comments, calls, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "One", { errorKey: "err.a" });
    await send("KM-AAAA-0002", "Two", { errorKey: "err.b" });
    await send("KM-AAAA-0003", "Three", { errorKey: "err.c" });
    fail("createIssue", 401);
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 0, failed: 1 });
    // The other two would have failed the same way: not tried.
    expect(calls.createIssue).toBe(1);
    // A 5xx is that one call's trouble: the others go.
    fail("createIssue", 502);
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 2, comments: 0, failed: 1 });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 1, comments: 0, failed: 0 });
    expect(comments).toHaveLength(3);
  });

  it("a report whose issue was deleted goes onto a new one, without using up a try", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "First", { errorKey: "err.save" });
    await openIssues(env.DB, gh);
    await send("KM-AAAA-0002", "Same", { errorKey: "err.save" });
    fail("comment", 404);
    expect(await openIssues(env.DB, gh)).toMatchObject({ issues: 0, failed: 1 });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 1, comments: 0, failed: 0 });
    expect(comments.at(-1)).toMatchObject({ issue: 2 });
    expect(await env.DB.prepare("SELECT attempts FROM reports WHERE id = 2").first()).toEqual({ attempts: 0 });
  });

  it("puts reports about the same keyboard on one issue, whatever it is called and whichever kind they are", async () => {
    const { env, send } = await setup();
    const { gh, issues, comments } = fakeGitHub();
    const fingerprint = "a".repeat(64);
    await send("KM-AAAA-0001", "Details", { kind: "unsupported", model: "AJAZZ AF82", fingerprint });
    await send("KM-AAAA-0002", "Details", { kind: "unsupported", model: "af 82 keyboard", fingerprint });
    await send("KM-AAAA-0003", "Details", { kind: "unsupported", fingerprint });
    await send("KM-AAAA-0004", "Results", { kind: "guide", model: "AF82", fingerprint });
    // Another keyboard under the same name, a problem on this one, and results without a fingerprint: apart.
    await send("KM-AAAA-0005", "Details", { kind: "unsupported", model: "AJAZZ AF82", fingerprint: "b".repeat(64) });
    await send("KM-AAAA-0006", "Lights off", { kind: "problem", model: "AJAZZ AF82", errorKey: "err.save", fingerprint });
    await send("KM-AAAA-0007", "Results", { kind: "guide", model: "AF82" });
    await send("KM-AAAA-0008", "Results", { kind: "guide", model: "AF82" });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 5, comments: 3, failed: 0 });
    expect(comments.map((c) => c.issue)).toEqual([1, 1, 1, 1, 2, 3, 4, 5]);
    expect(issues[0].title).toBe("unsupported · AJAZZ AF82");
    // Each comment says its kind, as the issue's title is the first report's.
    expect(comments[3].body).toContain("| Kind | guide |");
  });

  it("still finds the issue of a keyboard whose reports were grouped by the typed name too, until it is solved or deleted", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    const fingerprint = "a".repeat(64);
    const details = (device: string, model: string) => send(device, "Details", { kind: "unsupported", model, fingerprint });
    // As 1.4.0's Worker left them: one keyboard, two names, two issues.
    for (const [i, model] of ["AF82", "AJAZZ AF82"].entries()) {
      const id = await details(`KM-AAAA-000${i + 1}`, model);
      await env.DB.prepare("UPDATE reports SET issue_number = ?1, group_key = ?2 WHERE id = ?3").bind(i + 41, `unsupported:${model}:${fingerprint}`, id).run();
    }
    await details("KM-AAAA-0003", "Some other name");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 1, failed: 0 });
    expect(comments.at(-1)?.issue).toBe(42);
    // That issue is deleted on GitHub: the next one goes onto the older issue.
    await details("KM-AAAA-0004", "AF82");
    fail("comment", 404);
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 1, failed: 1 });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 1, failed: 0 });
    expect(comments.at(-1)?.issue).toBe(41);
    // Solved there: a later report opens a new issue.
    await env.DB.prepare("UPDATE reports SET status = 'solved' WHERE issue_number = 41").run();
    await details("KM-AAAA-0005", "AF82");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 1, comments: 0, failed: 0 });
  });

  it("puts mistakes in the translation on one issue for each language and quarter, and answers and deletes them like any report", async () => {
    const { env, send, mine } = await setup();
    const { gh, issues, comments, reply } = fakeGitHub();
    const wrong = (device: string, locale: string, body: string, key = KEY) => send(device, body, { kind: "translation", locale, notifySupported: false }, key);
    const first = await wrong("KM-AAAA-0001", "ru", "Page: lighting\n\nIn their words:\n«…» → «…»");
    const second = await wrong("KM-AAAA-0002", "ru", "Page: screen\n\nIn their words:\n«…»");
    await wrong("KM-AAAA-0003", "zh-CN", "Page: lighting\n\nIn their words:\n“…”");
    // A problem from the same language stays on its own.
    await send("KM-AAAA-0004", "Lights off", { locale: "ru" });
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 3, comments: 1, failed: 0 });
    const at = (await env.DB.prepare("SELECT created_at FROM reports WHERE id = ?1").bind(first).first<{ created_at: string }>())?.created_at ?? "";
    const now = `${at.slice(0, 4)}-Q${Math.floor((Number(at.slice(5, 7)) + 2) / 3)}`;
    expect(issues.map((i) => i.title)).toEqual([`translation · ru · ${now}`, `translation · zh-CN · ${now}`, "problem · no keyboard"]);
    // Nothing is offered to all of them at once: each is about another text.
    expect(issues[0].body).toBe(TRANSLATION_BODY);
    expect(TRANSLATION_BODY).not.toContain("-hepsi");
    expect(issues[2].body).toBe(ISSUE_BODY);
    expect(issues[0].labels).toEqual(["kind:translation", "lang:ru", "from:github", "v1.4.0"]);
    expect(comments.map((c) => c.issue)).toEqual([1, 1, 2, 3]);
    expect(comments[0].body).toContain("«…» → «…»");
    expect(comments[0].body).toContain("| Kind | translation |");
    expect(comments[0].body).not.toMatch(/\| (Keyboard|Fingerprint|Error|E-mail|Notify when supported) \|/);

    // `/cevap #id` reaches the one; once one is solved, the next still goes to the same issue.
    reply([
      { id: 900, issue: 1, body: `/cevap #${first} Спасибо!`, owner: true, createdAt: "2030-01-01T10:00:00Z" },
      { id: 901, issue: 1, body: `/cozuldu #${second} 1.4.4 Исправлено`, owner: true, createdAt: "2030-01-01T10:01:00Z" },
    ]);
    expect(await takeReplies(env.DB, gh)).toBe(2);
    expect(await mine("KM-AAAA-0001")).toMatchObject([{ kind: "translation", reply: "Спасибо!", status: "answered" }]);
    expect(await mine("KM-AAAA-0002")).toMatchObject([{ reply: "Исправлено", solvedIn: "1.4.4", status: "solved" }]);
    await wrong("KM-AAAA-0005", "ru", "Page: macros\n\nIn their words:\n«…»");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 0, comments: 1, failed: 0 });
    expect(comments.at(-1)?.issue).toBe(1);

    await forgetMe(env, "KM-AAAA-0001");
    await clearForgotten(env.DB, gh);
    expect(comments.some((c) => c.body.includes(`### Report #${first}\n`))).toBe(false);
    expect(comments.some((c) => c.body.includes(`### Report #${second}\n`))).toBe(true);
  });

  it("starts a new issue for translation mistakes each quarter, and one for all languages the app doesn't have", async () => {
    const { env, send } = await setup();
    const { gh, issues, comments } = fakeGitHub();
    const wrong = async (device: string, locale: string, at: string) => {
      const id = await send(device, `Page: lighting\n\nIn their words:\n${device}`, { kind: "translation", locale });
      await env.DB.prepare("UPDATE reports SET created_at = ?1 WHERE id = ?2").bind(at, id).run();
    };
    await wrong("KM-AAAA-0001", "ru", "2027-03-31T23:59:59.000Z");
    await wrong("KM-AAAA-0002", "ru", "2027-04-01T00:00:00.000Z");
    await wrong("KM-AAAA-0003", "ru", "2027-06-30T10:00:00.000Z");
    for (const [i, locale] of ["de", "xx", "fr-FR"].entries()) await wrong(`KM-AAAA-001${i}`, locale, "2027-04-02T00:00:00.000Z");
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 3, comments: 3, failed: 0 });
    expect(issues.map((i) => i.title)).toEqual(["translation · ru · 2027-Q1", "translation · ru · 2027-Q2", "translation · other · 2027-Q2"]);
    expect(issues[2].labels).toContain("lang:other");
    expect(comments.map((c) => c.issue)).toEqual([1, 2, 2, 3, 3, 3]);
    // The report itself still says which language it named.
    expect(comments[5].body).toContain("· fr-FR |");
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
    expect(parseReply("/cevap #12  Hello\nsecond line")).toEqual({ target: 12, text: "Hello\nsecond line", solvedIn: null, asks: false });
    expect(parseReply("/cevap-hepsi Hi")).toEqual({ target: "all", text: "Hi", solvedIn: null, asks: false });
    expect(parseReply("/cevap Hi")).toEqual({ target: "only", text: "Hi", solvedIn: null, asks: false });
    expect(parseReply("/cozuldu #3 1.4.1")).toEqual({ target: 3, text: "", solvedIn: "1.4.1", asks: false });
    expect(parseReply("/cevap-hepsi #3 both")).toBeNull();
    expect(parseReply("/cevapx Hi")).toBeNull();
    expect(parseReply("/cevap")).toBeNull();
    expect(parseReply("thanks /cevap")).toBeNull();
    expect(parseReply("/soru #12 Which keys?")).toEqual({ target: 12, text: "Which keys?", solvedIn: null, asks: true });
    expect(parseReply("/soru")).toBeNull();
  });
});

describe("writing back to a reply", () => {
  const answer = async (env: Env, device: string, report: number, text: string, key = KEY) =>
    handle(new Request("https://api.test/v1/answer", { method: "POST", headers: UA, body: JSON.stringify({ device, key, report, text }) }), env);
  const say = (id: number, body: string, createdAt: string): Comment => ({ id, issue: 1, body, owner: true, createdAt });

  it("goes onto the report's issue once, as a comment that mentions no one", async () => {
    const { env, send, mine } = await setup();
    const { gh, comments, reply } = fakeGitHub();
    const id = await send("KM-AAAA-0001", "My keyboard", { kind: "unsupported", fingerprint: "3fa9c1d2e4" });
    await openIssues(env.DB, gh);
    // Nothing to answer yet, another key, another device: the same 404.
    expect((await answer(env, "KM-AAAA-0001", id, "hello")).status).toBe(404);
    reply([say(1, `/soru #${id} Which keys light up?`, new Date(Date.now() - 1000).toISOString())]);
    expect(await takeReplies(env.DB, gh)).toBe(1);
    expect((await mine("KM-AAAA-0001"))[0]).toMatchObject({ reply: "Which keys light up?", asks: 1, solvedIn: null });
    expect((await answer(env, "KM-AAAA-0001", id, "hello", "x".repeat(43))).status).toBe(404);
    expect((await answer(env, "KM-AAAA-0002", id, "hello")).status).toBe(404);
    // Sent twice (a lost answer from us, tried again): kept once.
    expect((await answer(env, "KM-AAAA-0001", id, "All but Esc\n```\n@octocat")).status).toBe(200);
    expect(await (await answer(env, "KM-AAAA-0001", id, "All but Esc\n```\n@octocat")).json()).toMatchObject({ ok: true, duplicate: true });
    expect(await postAnswers(env.DB, gh)).toBe(1);
    expect(await postAnswers(env.DB, gh)).toBe(0);
    expect(comments).toHaveLength(2);
    // The same word to another question, later: said again, so it goes too.
    const later = new Request("https://api.test/v1/answer", { method: "POST", headers: UA, body: JSON.stringify({ device: "KM-AAAA-0001", key: KEY, report: id, text: "All but Esc\n```\n@octocat" }) });
    expect(await (await handle(later, env, new Date(Date.now() + 6 * 60_000))).json()).toEqual({ ok: true });
    expect(await postAnswers(env.DB, gh)).toBe(1);
    expect(comments[1].issue).toBe(1);
    expect(comments[1].body).toContain(`### Answer to report #${id}\n`);
    expect(comments[1].body).toContain("````text\nAll but Esc\n```\n@octocat\n````");
  });

  it("refuses what isn't an answer, and too many of them", async () => {
    const { env, send } = await setup();
    const { gh, reply } = fakeGitHub();
    const id = await send("KM-AAAA-0001", "My keyboard");
    await openIssues(env.DB, gh);
    reply([say(1, `/cevap #${id} Thanks`, new Date(Date.now() - 1000).toISOString())]);
    await takeReplies(env.DB, gh);
    expect((await answer(env, "KM-AAAA-0001", id, "   ")).status).toBe(400);
    expect((await answer(env, "KM-AAAA-0001", id, "x".repeat(1001))).status).toBe(400);
    expect((await answer(env, "KM-AAAA-0001", -1, "x")).status).toBe(400);
    expect((await answer(env, "KM-AAAA-0001", id, "ş".repeat(1000))).status).toBe(200);
    for (let i = 1; i < 10; i++) expect((await answer(env, "KM-AAAA-0001", id, `n${i}`)).status).toBe(200);
    expect((await answer(env, "KM-AAAA-0001", id, "one more")).status).toBe(429);
  });

  it("goes with its report: here and on GitHub", async () => {
    const { env, send } = await setup();
    const { gh, comments, reply } = fakeGitHub();
    const id = await send("KM-AAAA-0001", "My keyboard");
    await openIssues(env.DB, gh);
    reply([say(1, `/cevap #${id} Thanks`, new Date(Date.now() - 1000).toISOString())]);
    await takeReplies(env.DB, gh);
    await answer(env, "KM-AAAA-0001", id, "posted");
    await postAnswers(env.DB, gh);
    await answer(env, "KM-AAAA-0001", id, "still waiting");
    expect((await forgetMe(env, "KM-AAAA-0001")).status).toBe(200);
    expect((await env.DB.prepare("SELECT COUNT(*) AS n FROM answers").first<{ n: number }>())?.n).toBe(0);
    await clearForgotten(env.DB, gh);
    expect(comments).toHaveLength(0);
    expect(await postAnswers(env.DB, gh)).toBe(0);
  });

  it("waits out GitHub being unwell, and leaves out what GitHub refuses", async () => {
    const { env, send } = await setup();
    const { gh, reply, fail } = fakeGitHub();
    const id = await send("KM-AAAA-0001", "My keyboard");
    await openIssues(env.DB, gh);
    reply([say(1, `/cevap #${id} Thanks`, new Date(Date.now() - 1000).toISOString())]);
    await takeReplies(env.DB, gh);
    await answer(env, "KM-AAAA-0001", id, "hello");
    fail("comment", 503, 401);
    expect(await postAnswers(env.DB, gh)).toBe(0);
    expect(await postAnswers(env.DB, gh)).toBe(0);
    expect(await meta(env, "failure:answers")).toMatchObject({ status: 401 });
    expect(await postAnswers(env.DB, gh)).toBe(1);
    await answer(env, "KM-AAAA-0001", id, "refused");
    fail("comment", ...Array<number>(MAX_ATTEMPTS).fill(422));
    for (let i = 0; i < MAX_ATTEMPTS; i++) expect(await postAnswers(env.DB, gh)).toBe(0);
    expect(await postAnswers(env.DB, gh)).toBe(0);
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

  it("keeps a deletion through an expired token, rate limits and outages, without counting them", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save" });
    await openIssues(env.DB, gh);
    await forgetMe(env, "KM-AAAA-0001");
    const at = new Date("2026-12-14T04:07:00Z");
    // Six hours of trouble: one more than the five that used to drop the row.
    for (const status of [401, 403, 429, 500, 502, 503]) {
      fail("deleteComment", status);
      expect(await clearForgotten(env.DB, gh, at)).toBe(0);
    }
    expect(await env.DB.prepare("SELECT attempts FROM forget_queue").all()).toEqual({ results: [{ attempts: 0 }] });
    expect(await meta(env, "failure:forget")).toEqual({ at: at.toISOString(), status: 503, where: "/deleteComment" });
    expect(comments).toHaveLength(1);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(comments).toHaveLength(0);
    expect(await count(env, "forget_queue")).toBe(0);
  });

  it("stops the run when GitHub turns the account away, and goes past an outage", async () => {
    const { env, send } = await setup();
    const { gh, comments, calls, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "One", { errorKey: "err.a" });
    await send("KM-AAAA-0001", "Two", { errorKey: "err.b" });
    await openIssues(env.DB, gh);
    await forgetMe(env, "KM-AAAA-0001");
    fail("deleteComment", 401);
    expect(await clearForgotten(env.DB, gh)).toBe(0);
    expect(calls.deleteComment).toBe(1);
    fail("deleteComment", 502);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(comments).toHaveLength(0);
    expect(await count(env, "forget_queue")).toBe(0);
  });

  it("drops a deletion only once GitHub says the issue is gone; a refusal is counted and kept", async () => {
    const { env, send } = await setup();
    const { gh, comments, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save" });
    await openIssues(env.DB, gh);
    await forgetMe(env, "KM-AAAA-0001");
    for (let i = 0; i < 6; i++) {
      fail("deleteComment", 422);
      await clearForgotten(env.DB, gh);
    }
    expect(await env.DB.prepare("SELECT attempts FROM forget_queue").all()).toEqual({ results: [{ attempts: 6 }] });
    // The issue was deleted on GitHub, its comments with it.
    comments.length = 0;
    fail("issueComments", 404);
    await clearForgotten(env.DB, gh);
    expect(await count(env, "forget_queue")).toBe(0);
  });

  it("deletes the comment at once when the report was deleted while it was being forwarded", async () => {
    const { env, send } = await setup();
    const { gh, comments, afterComment } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save" });
    afterComment(() => forgetMe(env, "KM-AAAA-0001"));
    expect(await openIssues(env.DB, gh)).toEqual({ issues: 1, comments: 0, failed: 0 });
    expect(comments).toHaveLength(0);
    expect(await count(env, "reports")).toBe(0);
    expect(await count(env, "forget_queue")).toBe(0);
  });

  it("queues that comment when GitHub can't take the deletion right then", async () => {
    const { env, send } = await setup();
    const { gh, comments, afterComment, fail } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save" });
    afterComment(() => forgetMe(env, "KM-AAAA-0001"));
    fail("deleteComment", 503);
    await openIssues(env.DB, gh);
    expect(comments).toHaveLength(1);
    expect(await count(env, "forget_queue")).toBe(1);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(comments).toHaveLength(0);
  });

  it("queues the comment when forwarding lands between the queue and the delete", async () => {
    const { env, send } = await setup();
    const { gh, comments } = fakeGitHub();
    await send("KM-AAAA-0001", "Mine", { errorKey: "err.save" });
    // The hourly job runs while "Delete my data" is between its two steps.
    const real = env.DB;
    let between: (() => Promise<unknown>) | null = () => openIssues(real, gh);
    const racing = {
      prepare(sql: string) {
        const st = real.prepare(sql);
        const then = between;
        if (then && sql.startsWith("DELETE FROM replies")) {
          between = null;
          const run = st.run.bind(st);
          st.run = (async () => {
            await then();
            return run();
          }) as typeof st.run;
        }
        return st;
      },
    } as unknown as D1Database;
    expect(await (await forgetMe({ ...env, DB: racing }, "KM-AAAA-0001")).json()).toEqual({ ok: true, deleted: 1 });
    expect(comments).toHaveLength(1);
    expect(await clearForgotten(env.DB, gh)).toBe(1);
    expect(comments).toHaveLength(0);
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

describe("how long each kind of data is kept", () => {
  const NOW = new Date("2026-12-16T12:07:00Z");
  const ago = (days: number) => new Date(NOW.getTime() - days * 86_400_000).toISOString();

  it("reports 180 days, asked to be told or not, and 30 days once solved", async () => {
    const { env, send } = await setup();
    const aged = async (i: number, days: number, extra: Record<string, unknown> = {}, solvedDaysAgo?: number) => {
      const id = await send(`KM-AAAA-000${i}`, "Details", { kind: "unsupported", ...extra });
      await env.DB.prepare("UPDATE reports SET created_at = ?1, status = ?2 WHERE id = ?3").bind(ago(days), solvedDaysAgo === undefined ? "received" : "solved", id).run();
      if (solvedDaysAgo !== undefined) {
        await env.DB.prepare("INSERT INTO replies (report_id, created_at, comment_id, body, solved_in) VALUES (?1, ?2, ?1, 'Done', '1.4.1')").bind(id, ago(solvedDaysAgo)).run();
      }
      return id;
    };
    const kept = [await aged(1, 179), await aged(2, 179, { notifySupported: true }), await aged(3, 60, {}, 29)];
    await aged(4, 181);
    await aged(5, 181, { notifySupported: true });
    await aged(6, 60, {}, 31);
    await aged(7, 181, {}, 1);
    await purge(env.DB, NOW);
    expect((await env.DB.prepare("SELECT id FROM reports ORDER BY id").all<{ id: number }>()).results.map((r) => r.id)).toEqual(kept);
    expect((await env.DB.prepare("SELECT report_id AS id FROM replies").all<{ id: number }>()).results.map((r) => r.id)).toEqual([kept[2]]);
  });

  it("an e-mail address 90 days after the last message, counters two days after theirs", async () => {
    const { env, send } = await setup();
    for (const [i, days] of [89, 91, 170].entries()) {
      const id = await send(`KM-AAAA-000${i}`, "Details", { kind: "unsupported", email: "x@y.co" });
      await env.DB.prepare("UPDATE reports SET created_at = ?1 WHERE id = ?2").bind(ago(days), id).run();
      // The oldest one was answered lately.
      if (days === 170) await env.DB.prepare("INSERT INTO replies (report_id, created_at, comment_id, body) VALUES (?1, ?2, 1, 'Hi')").bind(id, ago(10)).run();
    }
    await env.DB.prepare("DELETE FROM counters").run();
    for (const days of [0, 2, 3]) await env.DB.prepare("INSERT INTO counters (name, day, value) VALUES ('reports-day', ?1, 1)").bind(ago(days).slice(0, 10)).run();
    await purge(env.DB, NOW);
    const mails = await env.DB.prepare("SELECT email FROM reports ORDER BY id").all<{ email: string | null }>();
    expect(mails.results.map((r) => r.email)).toEqual(["x@y.co", null, "x@y.co"]);
    const days = await env.DB.prepare("SELECT day FROM counters ORDER BY day").all<{ day: string }>();
    expect(days.results.map((c) => c.day)).toEqual(["2026-12-14", "2026-12-16"]);
  });
});

describe("safety of what goes to GitHub", () => {
  it("cannot break out of the code block, mention anyone or link in a cell", () => {
    const f = fenced("```\n@octocat look ````");
    expect(f.startsWith("`````text\n")).toBe(true);
    expect(clean("@octocat\nhi")).toBe("＠octocat hi");
    expect(clean("![x](http://evil) | [a](b)")).toBe("\\!\\[x\\]\\(http://evil\\) \\| \\[a\\]\\(b\\)");
    expect(groupKey({ kind: "problem", error_key: null })).toBeNull();
    expect(groupKey({ kind: "problem", error_key: "err.save", model: "AK980 PRO" })).toBe("problem:AK980 PRO:err.save");
    expect(groupKey({ kind: "unsupported", fingerprint: "3fa9c1d2e4", model: "AF82" })).toBe("keyboard:3fa9c1d2e4");
    expect(groupKey({ kind: "guide", fingerprint: null, model: "AF82" })).toBeNull();
    expect(groupKey({ kind: "translation", locale: "ru", created_at: "2027-12-31T10:00:00.000Z" })).toBe("translation:ru:2027-Q4");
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
