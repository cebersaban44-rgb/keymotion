#!/usr/bin/env node
// The inbox's messages document (gelen kutusu plan §2), before it is signed:
// the same checks sign.mjs makes, a plain-text preview of what each
// language shows, a warning when messages come too often, and one when
// "issued" is old: an app takes a list only if its "issued" is newer than
// the one it has, so a list issued at or before the live one is ignored.
//
//   node tools/inbox/message.mjs check msgs.json             every language
//   node tools/inbox/message.mjs check msgs.json --lang tr   one language
//   node tools/inbox/message.mjs check msgs.json --live 2026-12-15T10:00:00Z
//                                   also warn unless "issued" is after the
//                                   live list's (GET /v1/messages, its body)
//
// Then sign and publish it (services/keymotion-api/README.md, "The inbox's
// messages"):
//
//   node tools/inbox/sign.mjs sign msgs.json --name messages > msgs.sql
//
// Exits 1 when the document can't be signed; warnings alone don't fail.

import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LANGUAGES, prepare } from "./sign.mjs";

const DAY_MS = 86_400_000;
const HOUR_MS = 3_600_000;
/** At most one message of a type in this many days: a warning here. The app itself shows at most one notification a week about them (notices.rs). */
export const FREQUENCY = { news: 7, survey: 30 };

const isObject = (x) => typeof x === "object" && x !== null && !Array.isArray(x);

/** "A new version is out", for the computers below it (update-message.mjs).
 *  Only one per copy is in the list, and it leaves once installed, so it
 *  doesn't count towards how often announcements come. */
export const isUpdateMessage = (m) =>
  isObject(m) &&
  m.type === "news" &&
  Array.isArray(m.actions) &&
  m.actions.some((a) => a?.do === "update") &&
  /^\s*<\s*\d/.test(m.target?.app ?? "");

/** Messages of one type published closer together than FREQUENCY allows, by `published`. */
export function frequencyWarnings(messages) {
  const warnings = [];
  if (!Array.isArray(messages)) return warnings;
  for (const [type, days] of Object.entries(FREQUENCY)) {
    const list = messages
      .filter((m) => isObject(m) && m.type === type && !isUpdateMessage(m) && !Number.isNaN(Date.parse(m.published)))
      .sort((a, b) => Date.parse(a.published) - Date.parse(b.published));
    for (let i = 1; i < list.length; i++) {
      const gap = Date.parse(list[i].published) - Date.parse(list[i - 1].published);
      if (gap < days * DAY_MS) {
        warnings.push(
          `More than one ${type} in ${days} days: ${list[i - 1].id} and ${list[i].id} are ${(gap / DAY_MS).toFixed(1)} days apart (at most one every ${days} days).`,
        );
      }
    }
  }
  return warnings;
}

/**
 * Warnings about the list's `issued`. Every app keeps the list with the
 * newest `issued` it has seen and ignores one issued at or before it, so:
 * one issued an hour ago or more likely isn't newer than the live list, and
 * one at or before `live` (the live list's `issued`, when known) is ignored
 * for certain.
 */
export function issuedWarnings(issued, now = Date.now(), live = undefined) {
  const at = Date.parse(issued);
  if (typeof issued !== "string" || Number.isNaN(at)) return [];
  const warnings = [];
  const liveAt = typeof live === "string" ? Date.parse(live) : Number.NaN;
  if (!Number.isNaN(liveAt) && at <= liveAt) {
    warnings.push(`"issued" ${issued} is not after the live list's ${live}: apps keep the live list and ignore this one. Set "issued" to now.`);
  }
  if (at <= now - HOUR_MS) {
    warnings.push(
      `"issued" ${issued} is an hour old or more: apps take a list only if its "issued" is newer than the one they have, and ignore one older than or equal to the live list's. Set it to now.`,
    );
  }
  return warnings;
}

/** A time as the preview shows it: 2026-12-15 10:00 UTC. */
const when = (s) => {
  const t = Date.parse(s);
  return Number.isNaN(t) ? String(s) : `${new Date(t).toISOString().slice(0, 16).replace("T", " ")} UTC`;
};

/** A text in `lang`, or in English (marked) when the message has none in it. */
const pick = (texts, lang) => {
  if (!isObject(texts)) return "";
  if (typeof texts[lang] === "string") return texts[lang];
  return typeof texts.en === "string" ? `[en] ${texts.en}` : "";
};

const indent = (text, pad) =>
  String(text)
    .split(/\r?\n/)
    .map((line) => (line ? pad + line : ""))
    .join("\n");

/** What the inbox shows in `lang`, as plain text: one block per message. */
export function preview(doc, lang) {
  const out = [`== ${lang} ==`];
  const list = isObject(doc) && Array.isArray(doc.messages) ? doc.messages : [];
  if (list.length === 0) out.push("", "(no messages)");
  list.forEach((m, i) => {
    if (!isObject(m)) return;
    const tags = [m.type, m.priority === "important" ? "important" : null].filter(Boolean).join(", ");
    const dates = [when(m.published), m.expires ? `until ${when(m.expires)}` : null].filter(Boolean).join(" · ");
    out.push("", `${i + 1}. [${tags}] ${m.id} · ${dates}`, indent(pick(m.title, lang), "   "));
    const body = pick(m.body, lang);
    if (body) out.push("", indent(body, "   "));
    if (Array.isArray(m.actions) && m.actions.length) {
      out.push("", ...m.actions.map((a) => `   [ ${pick(a?.label, lang)} ] -> ${a?.do}`));
    }
    const s = m.survey;
    if (isObject(s)) {
      const kind = { single: "pick one", multi: "pick any", scale: "1 to 5" }[s.kind] ?? s.kind;
      out.push("", `   Survey (${kind}): ${pick(s.question, lang)}`);
      const mark = s.kind === "multi" ? "[ ]" : "( )";
      if (Array.isArray(s.options) && s.options.length) {
        for (const o of s.options) out.push(`     ${mark} ${pick(o?.label, lang)}  {${o?.id}}`);
      } else if (s.kind === "scale") {
        out.push("     ( )1  ( )2  ( )3  ( )4  ( )5");
      }
      if (s.comment) out.push("     Comment: optional, at most 500 characters");
      out.push(`     Closes ${when(s.closes)}`);
    }
    if (isObject(m.target)) {
      const t = Object.entries(m.target)
        .filter(([, v]) => v !== null && v !== undefined && !(Array.isArray(v) && v.length === 0))
        .map(([k, v]) => `${k} ${Array.isArray(v) ? v.join(", ") : v}`);
      out.push("", `   For: ${t.length ? t.join("; ") : "everyone"}`);
    }
  });
  return out.join("\n");
}

/** Check a draft (its JSON text): what stops it being signed, warnings, and
 *  the preview. `live`: the live list's `issued`, when known. */
export function check(text, { now = Date.now(), langs = LANGUAGES, live = undefined } = {}) {
  const errors = [];
  const warnings = [];
  let doc;
  try {
    doc = JSON.parse(text);
  } catch (e) {
    return { errors: [`Not JSON: ${e.message}`], warnings, preview: "" };
  }
  try {
    prepare(doc, "messages", now, (w) => warnings.push(w));
  } catch (e) {
    errors.push(...e.message.split("\n"));
  }
  warnings.push(...issuedWarnings(doc?.issued, now, live));
  warnings.push(...frequencyWarnings(doc?.messages));
  return { errors, warnings, preview: langs.map((l) => preview(doc, l)).join("\n\n") };
}

function main(argv) {
  const [cmd, file, ...rest] = argv;
  const langAt = rest.indexOf("--lang");
  const langs = langAt >= 0 ? [rest[langAt + 1]] : LANGUAGES;
  const liveAt = rest.indexOf("--live");
  const live = liveAt >= 0 ? rest[liveAt + 1] : undefined;
  const liveBad = liveAt >= 0 && (typeof live !== "string" || Number.isNaN(Date.parse(live)));
  if (cmd !== "check" || !file || !langs.every((l) => LANGUAGES.includes(l)) || liveBad) {
    console.error(`Usage: message.mjs check <msgs.json> [--lang ${LANGUAGES.join("|")}] [--live <the live list's issued>]`);
    process.exit(2);
  }
  const { errors, warnings, preview: shown } = check(readFileSync(file, "utf8"), { langs, live });
  if (shown) console.log(shown);
  console.log("");
  for (const w of warnings) console.log(`warning: ${w}`);
  for (const e of errors) console.log(`error: ${e}`);
  if (errors.length) {
    console.log(`\n${errors.length} error(s): not ready to sign.`);
    process.exit(1);
  }
  console.log(`Ready to sign${warnings.length ? `, with ${warnings.length} warning(s)` : ""}: node tools/inbox/sign.mjs sign ${file} --name messages > msgs.sql`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
