// node --test tools/inbox/update-message.test.mjs
// The draft of "A new version of Keymotion is out": its texts from the
// changelogs, whom it reaches, and the list it goes into.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { check, frequencyWarnings, isUpdateMessage } from "./message.mjs";
import { LANGUAGES } from "./sign.mjs";
import { changes, readList, updateMessages, withUpdate } from "./update-message.mjs";

const NOW = Date.parse("2027-01-15T12:00:00.250Z");
const NOTES = {
  en: "### Added\n\n- **One:** first thing. More about it.\n- **Two**, the second,\n  over two lines. And (USB id 0C45:800A) more.\n\n### Fixed\n\n- Three [with a link](https://x.y/) and `code`.\n- Four.",
  tr: "- **Bir:** ilk şey. Dahası.\n- **İki**, ikincisi. Çok.\n- Üç.\n- Dört.",
  ru: "- **Раз:** первое. Ещё.\n- **Два**. Ещё.\n- Три.\n- Четыре.",
  "zh-CN": "- **一：** 第一件事。更多内容。\n- 二。\n- 三\n- 四。",
};
const draft = (more = {}) => updateMessages({ version: "1.4.4", notes: NOTES, now: NOW, ...more });
const list = (messages) => ({ v: 1, kind: "messages", issued: "2026-12-29T20:35:00Z", messages });
const news = (id) => ({ id, type: "news", published: "2026-12-14T07:55:00Z", title: { en: "T", tr: "B" }, body: { en: "T", tr: "M" } });

test("a changelog's changes: plain text, the first sentence of each", () => {
  assert.deepEqual(changes(NOTES.en), ["One: first thing.", "Two, the second, over two lines.", "Three with a link and code.", "Four."]);
  assert.deepEqual(changes(NOTES["zh-CN"]), ["一： 第一件事。", "二。", "三", "四。"]);
  // A version number or an abbreviation in the middle ends no sentence.
  assert.deepEqual(changes("- Works from 1.4.4 on, e.g. here. Next."), ["Works from 1.4.4 on, e.g. here."]);
});

test("one message for each copy, for the versions below, ready to sign", () => {
  const [github, store] = draft();
  assert.equal(github.id, "update-1-4-4-github");
  assert.deepEqual(github.target, { channel: "github", app: "<1.4.4" });
  assert.deepEqual(store.target, { channel: "store", app: "<1.4.4" });
  assert.deepEqual([github.published, github.expires], ["2027-01-15T12:00:00Z", "2027-04-15T12:00:00Z"]);
  assert.deepEqual(github.actions.map((a) => a.do), ["update", "url:https://cebersaban44-rgb.github.io/keymotion/about/release-notes/"]);
  assert.equal(github.title.tr, "Keymotion'ın yeni sürümü çıktı: 1.4.4");
  assert.equal(github.body.en, "• One: first thing.\n• Two, the second, over two lines.\n• Three with a link and code.\n\nUpdating closes the app and opens it again in a few seconds.");
  assert.ok(!store.body.en.includes("Updating"), "the Store closes and opens the app its own way");
  assert.deepEqual(draft({ pick: [4, 1], channels: ["store"] }).map((m) => m.body.tr), ["• Dört.\n• Bir: ilk şey."]);
  const { errors, warnings } = check(JSON.stringify({ ...list([github, store]), issued: "2027-01-15T12:00:00Z" }), { now: NOW });
  assert.deepEqual([errors, warnings], [[], []]);
});

test("what it refuses: a test version, a number out of reach, changelogs that differ", () => {
  assert.throws(() => draft({ version: "1.5.0-beta.1" }), /test version is never announced/);
  assert.throws(() => draft({ version: "1.4" }), /Not a version/);
  for (const pick of [[5], [0], [Number.NaN], []]) assert.throws(() => draft({ pick }), /changes 1 to 4/);
  assert.throws(() => draft({ notes: { ...NOTES, ru: undefined } }), /ru: the changelog has no section for 1\.4\.4/);
  assert.throws(() => draft({ notes: { ...NOTES, tr: "- Bir." } }), /tr: not as many changes/);
  // Fewer than three changes: all of them.
  const two = Object.fromEntries(LANGUAGES.map((l) => [l, "- A.\n- B."]));
  assert.match(draft({ notes: two })[1].body.en, /^• A\.\n• B\.$/);
});

test("the earlier announcement leaves the list, everything else stays", () => {
  const old = updateMessages({ version: "1.4.3", notes: NOTES, now: NOW - 86_400_000 * 20 });
  const before = list([...old, news("welcome"), { ...news("tip"), actions: [{ label: { en: "Go", tr: "Git" }, do: "page:profiles" }] }]);
  const both = withUpdate(before, draft(), NOW);
  assert.deepEqual(both.removed, ["update-1-4-3-github", "update-1-4-3-store"]);
  assert.deepEqual(both.list.messages.map((m) => m.id), ["update-1-4-4-github", "update-1-4-4-store", "welcome", "tip"]);
  assert.equal(both.list.issued, "2027-01-15T12:00:00Z");
  assert.equal(before.messages.length, 4, "the list read is left as it was");
  // GitHub first: the Store's people keep theirs until the Store has it.
  const github = withUpdate(before, draft({ channels: ["github"] }), NOW);
  assert.deepEqual(github.list.messages.map((m) => m.id), ["update-1-4-4-github", "update-1-4-3-store", "welcome", "tip"]);
  // Drafted again: in its place, published when it was.
  const again = withUpdate(both.list, draft({ now: NOW + 86_400_000, pick: [4] }), NOW + 86_400_000);
  assert.deepEqual([again.list.messages.length, again.list.messages[0].published], [4, "2027-01-15T12:00:00Z"]);
  assert.match(again.list.messages[0].body.en, /^• Four\./);
});

test("an update's announcement doesn't count as a week's announcement", () => {
  const [github, store] = draft();
  assert.ok(isUpdateMessage(github) && isUpdateMessage(store));
  assert.ok(!isUpdateMessage(news("a")) && !isUpdateMessage({ ...github, type: "alert" }) && !isUpdateMessage({ ...github, target: null }));
  assert.deepEqual(frequencyWarnings([github, store, { ...news("a"), published: github.published }]), []);
});

test("its title is the app's own notification's", () => {
  const [github] = draft();
  for (const lang of LANGUAGES) {
    const dictionary = readFileSync(fileURLToPath(new URL(`../../app/src/lib/i18n/${lang}.ts`, import.meta.url)), "utf8");
    const title = JSON.parse(/^ {2}"notice\.update\.ready\.title": (".*"),$/m.exec(dictionary)[1]);
    assert.equal(github.title[lang], title.replace("{version}", "1.4.4"), lang);
  }
});

test("the command line: reads the list the Worker serves, writes a draft, signs nothing", () => {
  const dir = mkdtempSync(join(tmpdir(), "km-update-message-"));
  const [live, out] = [join(dir, "live.json"), join(dir, "msgs.json")];
  writeFileSync(live, JSON.stringify({ body: JSON.stringify(list([news("welcome")])), sig: "x" }));
  const run = (...args) => spawnSync(process.execPath, [fileURLToPath(new URL("./update-message.mjs", import.meta.url)), ...args], { encoding: "utf8" });
  const made = run("1.4.2", "--list", live, "--out", out, "--channel", "github");
  assert.equal(made.status, 0, made.stderr);
  assert.match(made.stdout, /Not signed, not published/);
  const written = JSON.parse(readFileSync(out, "utf8"));
  assert.deepEqual(written.messages.map((m) => m.id), ["update-1-4-2-github", "welcome"]);
  assert.equal(written.sig, undefined);
  const other = join(dir, "none.json");
  for (const args of [["1.4.2"], ["9.9.9", "--list", live, "--out", other], ["1.4.2", "--list", live, "--out", other, "--channel", "beta"]]) {
    assert.equal(run(...args).status, 2, args.join(" "));
  }
  assert.ok(!existsSync(other));
  assert.throws(() => readList('{"kind":"inbox","messages":[]}'), /not the messages'/);
});
