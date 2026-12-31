#!/usr/bin/env node
// Drafts "A new version of Keymotion is out": the announcement with an
// Update button for the computers that still run an older version. It takes
// the live list of messages, puts the new announcement in and takes the
// earlier one out, and writes the list to a file. It signs and publishes
// nothing.
//
//   curl -A "Keymotion/1.4.0" https://keymotion-api.keymotion.workers.dev/v1/messages > live.json
//   node tools/inbox/update-message.mjs 1.4.4 --list live.json --out msgs.json
//   node tools/inbox/update-message.mjs 1.4.4 --list live.json --out msgs.json --channel github --pick 1,2,4
//
//   --list     the live list: as the Worker serves it, or its document
//   --out      the file to write
//   --channel  github or store (both without it): two messages, as the two
//              copies get the version at different times
//   --pick     which of the version's changes the text names, by their
//              number in CHANGELOG.md (the first three without it)
//
// When: GitHub's message once the release is out and its rollout is at
// 100 % (else the button finds nothing), the Store's once the Store's page
// shows the version. In 1.4.3 and later the GitHub copy looks for the
// version as soon as the message comes, and doesn't tell it twice.
//
// The texts are a draft from the four CHANGELOG files: read them, shorten
// them, have the Turkish approved. Then check, sign and publish the list
// (services/keymotion-api/README.md, "The inbox's messages").

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { changelogSection, isPrerelease } from "../release/latest-json.mjs";
import { check, isUpdateMessage } from "./message.mjs";
import { LANGUAGES } from "./sign.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));

export const CHANNELS = ["github", "store"];
/** The announcement leaves by itself once the version is installed
 *  (`target.app`), and for everyone after this long. */
const DAYS = 90;
const NOTES = "https://cebersaban44-rgb.github.io/keymotion/about/release-notes/";

/** The words around the changes; the title is the app's own notification's
 *  (its `notice.update.ready.title`). */
const WORDS = {
  title: {
    en: "A new version of Keymotion is out: {version}",
    tr: "Keymotion'ın yeni sürümü çıktı: {version}",
    ru: "Вышла новая версия Keymotion: {version}",
    "zh-CN": "Keymotion 有新版本：{version}",
  },
  update: { en: "Update", tr: "Güncelle", ru: "Обновить", "zh-CN": "更新" },
  notes: { en: "What's new", tr: "Neler yeni", ru: "Что нового", "zh-CN": "更新内容" },
  /** GitHub's copy only: the Store closes and opens the app its own way. */
  last: {
    en: "Updating closes the app and opens it again in a few seconds.",
    tr: "Güncelleyince uygulama kapanır ve birkaç saniyede yeniden açılır.",
    ru: "При обновлении приложение закроется и через несколько секунд откроется снова.",
    "zh-CN": "更新时应用会关闭，几秒后重新打开。",
  },
};

const perLanguage = (make) => Object.fromEntries(LANGUAGES.map((lang) => [lang, make(lang)]));

/** Markdown as the plain text the inbox shows. */
const plain = (text) =>
  text
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|`)/g, "")
    .replace(/\s+/g, " ")
    .trim();

/** The changes a CHANGELOG section lists, as plain text, each cut to its
 *  first sentence (a bold lead that ends in a colon counts with the next). */
export function changes(section) {
  const items = [];
  for (const line of section.split(/\r?\n/)) {
    if (/^- /.test(line)) items.push(line.slice(2));
    else if (/^\s+\S/.test(line) && items.length) items[items.length - 1] += ` ${line.trim()}`;
  }
  return items.map((item) => {
    const text = plain(item);
    const end = /[.!?](?=\s+["«“(]?\p{Lu})|[。！？]/u.exec(text);
    return end ? text.slice(0, end.index + 1) : text;
  });
}

/** The announcement of `version`, one message per channel. `notes`: each
 *  language's CHANGELOG section; `pick`: the changes named, from 1. */
export function updateMessages({ version, notes, now, channels = CHANNELS, pick }) {
  if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
    throw new Error(isPrerelease(version ?? "") ? "A test version is never announced to everyone." : `Not a version: ${JSON.stringify(version)}.`);
  }
  const lists = perLanguage((lang) => {
    if (!notes[lang]) throw new Error(`${lang}: the changelog has no section for ${version}.`);
    return changes(notes[lang]);
  });
  const missing = LANGUAGES.filter((lang) => lists[lang].length !== lists.en.length);
  if (missing.length) {
    throw new Error(`${missing.join(", ")}: not as many changes as in English (${lists.en.length}), so a number would name another change. Write them first.`);
  }
  const chosen = pick ?? [1, 2, 3].slice(0, lists.en.length);
  if (!chosen.length || !chosen.every((n) => Number.isInteger(n) && n >= 1 && n <= lists.en.length)) {
    throw new Error(`--pick: ${version} has changes 1 to ${lists.en.length}.`);
  }
  const published = new Date(Math.floor(now / 1000) * 1000).toISOString().replace(".000", "");
  const expires = new Date(Date.parse(published) + DAYS * 86_400_000).toISOString().replace(".000", "");
  return channels.map((channel) => ({
    id: `update-${version.replaceAll(".", "-")}-${channel}`,
    type: "news",
    priority: "normal",
    published,
    expires,
    title: perLanguage((lang) => WORDS.title[lang].replace("{version}", version)),
    body: perLanguage((lang) => {
      const named = chosen.map((n) => `• ${lists[lang][n - 1]}`).join("\n");
      return channel === "github" ? `${named}\n\n${WORDS.last[lang]}` : named;
    }),
    actions: [
      { label: WORDS.update, do: "update" },
      { label: WORDS.notes, do: `url:${NOTES}` },
    ],
    target: { channel, app: `<${version}` },
  }));
}

/** The list with `messages` in, and the earlier announcements to the same
 *  copies out. One drafted again keeps the time it was published. */
export function withUpdate(doc, messages, now) {
  const channels = messages.map((m) => m.target.channel);
  const out = (m) => isUpdateMessage(m) && (!m.target.channel || channels.includes(m.target.channel));
  const removed = doc.messages.filter(out);
  const added = messages.map((m) => {
    const before = removed.find((r) => r.id === m.id);
    return before ? { ...m, published: before.published, expires: before.expires ?? m.expires } : m;
  });
  const list = {
    ...doc,
    issued: new Date(Math.floor(now / 1000) * 1000).toISOString().replace(".000", ""),
    messages: [...added, ...doc.messages.filter((m) => !out(m))],
  };
  return { list, removed: removed.map((m) => m.id) };
}

/** The document in `text`: as written for signing, or as the Worker serves
 *  it (the signed text in `body`). */
export function readList(text) {
  const read = JSON.parse(text);
  const doc = typeof read?.body === "string" ? JSON.parse(read.body) : read;
  if (doc?.kind !== undefined && doc.kind !== "messages") throw new Error(`a "${doc.kind}" document, not the messages'.`);
  if (!Array.isArray(doc?.messages)) throw new Error('no "messages" in it.');
  return doc;
}

const changelog = (lang) => resolve(root, lang === "en" ? "CHANGELOG.md" : `CHANGELOG.${lang}.md`);

function main(argv) {
  const fail = (text) => {
    console.error(text);
    process.exit(2);
  };
  let args;
  try {
    args = parseArgs({
      args: argv,
      allowPositionals: true,
      options: { list: { type: "string" }, out: { type: "string" }, channel: { type: "string" }, pick: { type: "string" } },
    });
  } catch (e) {
    fail(e.message);
  }
  const { list: listFile, out: outFile, channel, pick } = args.values;
  const [version, ...more] = args.positionals;
  if (!version || more.length || !listFile || !outFile || (channel !== undefined && !CHANNELS.includes(channel))) {
    fail("Usage: update-message.mjs <version> --list <live.json> --out <msgs.json> [--channel github|store] [--pick 1,2,3]");
  }
  const now = Date.now();
  let made;
  try {
    const notes = perLanguage((lang) =>
      existsSync(changelog(lang)) ? changelogSection(readFileSync(changelog(lang), "utf8"), version)?.body : undefined,
    );
    const messages = updateMessages({
      version,
      notes,
      now,
      channels: channel ? [channel] : CHANNELS,
      pick: pick?.split(",").map(Number),
    });
    made = withUpdate(readList(readFileSync(listFile, "utf8")), messages, now);
    changes(notes.en).forEach((text, i) => console.log(`${String(i + 1).padStart(3)}. ${text}`));
  } catch (e) {
    fail(e.message);
  }
  const text = `${JSON.stringify(made.list, null, 2)}\n`;
  const { errors, warnings, preview } = check(text, { now });
  console.log(`\n${preview}\n`);
  for (const id of made.removed) console.log(`taken out: ${id}`);
  for (const w of warnings) console.log(`warning: ${w}`);
  for (const e of errors) console.log(`error: ${e}`);
  if (errors.length) process.exit(1);
  writeFileSync(outFile, text);
  console.log(`\nA draft, in ${outFile}. Not signed, not published. Read it, shorten it, then: node tools/inbox/message.mjs check ${outFile}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
