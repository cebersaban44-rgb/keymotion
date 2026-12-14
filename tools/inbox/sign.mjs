#!/usr/bin/env node
// The signed document everyone's Keymotion downloads (plan Konu 2.5a, C2):
// kill switches that pause one feature's writes, and the lowest version
// still supported. It can only turn things off; nothing in it can turn a
// write on. Signed here, offline, with an ECDSA P-256 key that never leaves
// this computer; the app checks the signature with the public key built
// into it (app/src-tauri/src/remote.rs) and never takes an older document.
//
//   node tools/inbox/sign.mjs keygen          make the key (once), print the public key
//   node tools/inbox/sign.mjs pubkey          print the public key again
//   node tools/inbox/sign.mjs sign doc.json   print the SQL that publishes doc.json
//   node tools/inbox/sign.mjs sign table.json --name recognition
//                                          the same for a newer "What AJAZZ says" table
//                                          (crates/kb-devices/recognition.toml's fields as JSON,
//                                          with "v": 1 and "issued"; recognition only)
//   node tools/inbox/sign.mjs sign msgs.json --name messages
//                                          the same for the inbox's messages (news, surveys,
//                                          alerts…); check and preview a draft first with
//                                          tools/inbox/message.mjs check msgs.json
//
// All documents are signed with the same key, so the signed text says which
// one it is: "kind" is written from --name ("inbox", "recognition" or
// "messages"), and the app refuses a document of another kind, of none, or
// holding another kind's fields. A recognition table taken for the notice
// list would otherwise lift every pause.
//
// The private key: %USERPROFILE%\.keymotion\inbox-signing-key.pem. Keep a
// copy in a password manager; without it no new document can be signed
// (the app then keeps the last one it took).

import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const KEY = join(homedir(), ".keymotion", "inbox-signing-key.pem");

// The fields each kind may hold. The app (remote.rs, recognition.rs) refuses
// a document holding the other kind's fields (`OTHER`), and leaves out any
// field it doesn't know, so a later version can add one. Signing refuses
// unknown fields all the same: a misspelt "pause" would otherwise be signed,
// and left out by every app.
export const FIELDS = {
  inbox: ["v", "kind", "issued", "minVersion", "pause"],
  recognition: ["v", "kind", "issued", "usb", "codes", "makers"],
  messages: ["v", "kind", "issued", "messages"],
};
const NAMES = Object.keys(FIELDS);
const NAME_HELP = '--name is "inbox" (the default), "recognition" or "messages".';

/** The text to sign for `doc` as a document of kind `name`, or an Error
 *  saying why it can't be signed. `now` (ms) is for the time checks; `warn`
 *  gets what is allowed but likely a mistake (messages only). */
export function prepare(doc, name, now = Date.now(), warn = () => {}) {
  if (!Object.hasOwn(FIELDS, name)) throw new Error(NAME_HELP);
  if (doc === null || typeof doc !== "object" || Array.isArray(doc)) throw new Error("The document is not a JSON object.");
  if (doc.v !== 1 || typeof doc.issued !== "string" || Number.isNaN(Date.parse(doc.issued))) {
    throw new Error('The document needs "v": 1 and an ISO "issued" time.');
  }
  // The app never takes a document older than the one it has: a date in
  // the future would lock every later document out.
  if (Date.parse(doc.issued) > now + 3600_000) throw new Error('"issued" is in the future; use the current time.');
  if (Object.hasOwn(doc, "kind") && doc.kind !== name) {
    throw new Error(`The document says "kind": ${JSON.stringify(doc.kind)}, but it is signed as "${name}" (--name).`);
  }
  const foreign = Object.keys(doc).filter((k) => !FIELDS[name].includes(k) && NAMES.some((n) => FIELDS[n].includes(k)));
  if (foreign.length) {
    const owners = NAMES.filter((n) => n !== name && foreign.some((k) => FIELDS[n].includes(k)));
    throw new Error(
      `The ${name} document can't hold ${foreign.join(", ")}: ${foreign.length > 1 ? "those belong" : "that belongs"} in the ${owners.join(" or ")} document.`,
    );
  }
  const unknown = Object.keys(doc).filter((k) => !FIELDS[name].includes(k));
  if (unknown.length) throw new Error(`Unknown field ${unknown.join(", ")}; a misspelling? The app would leave it out.`);
  if (name === "messages") {
    if (!isTime(doc.issued)) throw new Error('"issued" is not an RFC 3339 time such as 2026-12-15T10:00:00Z.');
    const { errors, warnings } = checkMessages(doc.messages, now);
    for (const w of warnings) warn(w);
    if (errors.length) throw new Error(errors.join("\n"));
  }
  const { v, kind: _, issued, ...rest } = doc;
  const text = JSON.stringify({ v, kind: name, issued, ...rest });
  if (name === "messages" && Buffer.byteLength(text) > LIMITS.bytes) {
    throw new Error(`The document is ${Buffer.byteLength(text)} bytes; at most ${LIMITS.bytes} (256 KiB).`);
  }
  if (name === "messages" && servedBytes(text) > LIMITS.served) {
    throw new Error(
      `The Worker would serve the document as ${servedBytes(text)} bytes (its quotes, backslashes and line breaks escaped once more); ` +
        `at most ${LIMITS.served} (400 KiB). Shorten the texts.`,
    );
  }
  return text;
}

/** What `GET /v1/messages` sends for the signed text `text`: the text as a
 *  JSON string next to the signature (services/keymotion-api `json`), its
 *  quotes, backslashes and line breaks escaped again. The app takes a reply
 *  of up to 512 KiB (messages/mod.rs `MAX_LIST_REPLY`). */
export function servedBytes(text) {
  // An ECDSA P-256 signature, base64: 88 characters.
  return Buffer.byteLength(JSON.stringify({ body: text, sig: "x".repeat(88) }));
}

// The inbox's messages (gelen kutusu plan §2). The app shows a message only
// as far as it understands it: an unknown type as a plain message, an
// unknown action or address not at all, a message with an unknown target
// field to no one. So what is signed is checked here, strictly.

export const MESSAGE_TYPES = ["reply", "support", "news", "survey", "alert", "invite"];
/** The app's languages; "en" and "tr" are required, the others fall back to "en". */
export const LANGUAGES = ["en", "tr", "ru", "zh-CN"];
const REQUIRED_LANGUAGES = ["en", "tr"];
export const LIMITS = { messages: 50, bytes: 256 * 1024, served: 400 * 1024, title: 120, body: 4000, options: 10 };
/** The only addresses a `url:` action may open (the app holds the same list). */
export const URL_PREFIXES = ["https://cebersaban44-rgb.github.io/keymotion/", "https://github.com/cebersaban44-rgb/keymotion"];
/** The Worker takes survey answers for these ids only (services/keymotion-api/src/validate.ts). */
const MESSAGE_ID = /^[a-z0-9][a-z0-9-]{0,79}$/;
const OPTION_ID = /^[a-z0-9-]{1,40}$/;
const PAGE = /^page:[a-z0-9][a-z0-9/-]{0,63}$/;
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?(Z|[+-]\d{2}:\d{2})$/;
const PRIORITIES = ["normal", "important"];
const CHANNELS = ["store", "github"];
const SURVEY_KINDS = ["single", "multi", "scale"];
const MESSAGE_FIELDS = ["id", "type", "priority", "published", "expires", "title", "body", "actions", "target", "survey"];
const ACTION_FIELDS = ["label", "do"];
const TARGET_LISTS = ["models", "brands", "firmware", "languages", "requested"];
const TARGET_FIELDS = [...TARGET_LISTS, "app", "channel"];
const SURVEY_FIELDS = ["question", "kind", "options", "comment", "closes"];
const OPTION_FIELDS = ["id", "label"];

const isObject = (x) => typeof x === "object" && x !== null && !Array.isArray(x);

// target.app as the app reads it (app/src-tauri/src/messages/target.rs
// `parse_range`): the semver crate's version requirement (`>=1.4.0`,
// `>=1.4.0, <2.0.0`, `~1.4`, `1.*`), or npm's comparators separated by
// spaces (`>=1.4.0 <2.0.0`), turned into the former. No `||`, no hyphen
// ranges, no `v`. tools/inbox/app-ranges.json holds cases both test.

/** Rust's `str::trim` (Unicode White_Space), as doc.rs trims the range. */
const RUST_SPACE = "[\\t\\n\\u000b\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]";
const RUST_TRIM = new RegExp(`^${RUST_SPACE}+|${RUST_SPACE}+$`, "g");
const U64_MAX = 18446744073709551615n;
const skipSpaces = (s) => s.replace(/^ +/, "");

/** A number of a version (no leading zero, at most u64), or null; the rest. */
function semverNumber(text) {
  const digits = /^[0-9]+/.exec(text)?.[0];
  if (!digits || (digits.length > 1 && digits[0] === "0") || BigInt(digits) > U64_MAX) return null;
  return text.slice(digits.length);
}

/** `*`, `x` or `X` first: the rest; else null. */
const semverWildcard = (text) => (/^[*xX]/.test(text) ? text.slice(1) : null);

/** A pre-release (`pre`) or build tag: dot-separated [0-9A-Za-z-] parts, none
 *  empty (a numeric pre-release part without a leading zero). `{ empty,
 *  rest }`, or null. */
function semverTag(input, pre) {
  let at = 0;
  for (;;) {
    const part = /^[0-9A-Za-z-]*/.exec(input.slice(at))[0];
    const boundary = input.charAt(at + part.length);
    if (!part) return at === 0 && boundary !== "." ? { empty: true, rest: input } : null;
    if (pre && part.length > 1 && /^[0-9]+$/.test(part) && part[0] === "0") return null;
    at += part.length;
    if (boundary !== ".") return { empty: false, rest: input.slice(at) };
    at += 1;
  }
}

/** One comparator (`>=1.4.0-beta.1`, `~1.4`, `1.*`): the rest after it and
 *  its trailing spaces, or null. */
function semverComparator(input) {
  let text = skipSpaces(input.replace(/^(>=|<=|=|>|<|~|\^)/, ""));
  text = semverNumber(text);
  if (text === null) return null;
  let wildcard = false;
  let patch = false;
  if (text.startsWith(".")) {
    text = text.slice(1);
    const rest = semverWildcard(text);
    wildcard = rest !== null;
    text = wildcard ? rest : semverNumber(text);
    if (text === null) return null;
  }
  if (text.startsWith(".")) {
    text = text.slice(1);
    const rest = semverWildcard(text);
    if (rest !== null) text = rest;
    else if (wildcard) return null;
    else {
      text = semverNumber(text);
      if (text === null) return null;
      patch = true;
    }
  }
  for (const [sign, pre] of [["-", true], ["+", false]]) {
    if (!patch || !text.startsWith(sign)) continue;
    const tag = semverTag(text.slice(1), pre);
    if (!tag || tag.empty) return null;
    text = tag.rest;
  }
  return skipSpaces(text);
}

/** Whether the semver crate's `VersionReq::parse` takes `input`. */
function semverRequirement(input) {
  let text = skipSpaces(input);
  const star = semverWildcard(text);
  if (star !== null) return skipSpaces(star) === "";
  // At most 32 comparators, separated by commas.
  for (let count = 1; ; count++) {
    text = semverComparator(text);
    if (text === null) return false;
    if (text === "") return true;
    if (!text.startsWith(",") || count === 32) return false;
    text = skipSpaces(text.slice(1));
  }
}

/** npm's `>=1.4.0 <2.0.0` as `>=1.4.0, <2.0.0` (a bare operator joins the
 *  next word), as target.rs `npm_range` does. */
function npmRange(range) {
  const parts = [];
  let pending = "";
  for (const word of range.split(/[ ,]/).filter(Boolean)) {
    pending += word;
    if (![...word].every((c) => "<>=~^".includes(c))) {
      parts.push(pending);
      pending = "";
    }
  }
  if (pending) parts.push(pending);
  return parts.join(", ");
}

/** Whether the app reads `range` as a target.app range. */
export function appRange(range) {
  if (typeof range !== "string") return false;
  const text = range.replace(RUST_TRIM, "");
  return semverRequirement(text) || semverRequirement(npmRange(text));
}

/** Characters as the app counts them (code points, not UTF-16 units). */
export const chars = (s) => [...s].length;
/** An RFC 3339 time, such as 2026-12-15T10:00:00Z. */
export const isTime = (s) => typeof s === "string" && RFC3339.test(s) && !Number.isNaN(Date.parse(s));

/** Whether a `url:` action's address is one the app opens: under the site,
 *  or the repository itself (not another repository whose name starts the
 *  same). Checked as written and as the browser reads it, so "/../" can't
 *  climb out. */
export function allowedUrl(address) {
  if (typeof address !== "string" || /[\s\\\u0000-\u001f\u007f]/.test(address)) return false;
  let parsed;
  try {
    parsed = new URL(address);
  } catch {
    return false;
  }
  if (parsed.username || parsed.password) return false;
  const under = (u) =>
    u.startsWith(URL_PREFIXES[0]) || (u.startsWith(URL_PREFIXES[1]) && /^($|[/#])/.test(u.slice(URL_PREFIXES[1].length)));
  return under(address) && under(parsed.href);
}

/** Why an action's `do` can't be signed, or null. */
function checkDo(d) {
  if (typeof d !== "string") return "is not a text";
  if (d === "guide" || d === "update") return null;
  if (d.startsWith("page:")) return PAGE.test(d) ? null : "needs a page id, such as page:profiles";
  if (d.startsWith("url:")) return allowedUrl(d.slice(4)) ? null : `may only open an address under ${URL_PREFIXES.join(" or ")}`;
  if (d.startsWith("report:")) return "report: is only for the app's own reply items";
  return "is not one the app knows: page:<page>, guide, update or url:<address>";
}

/** What is wrong with a message list (`errors`: not signed) and what looks
 *  like a mistake (`warnings`). `now` (ms) is for "already past" warnings. */
export function checkMessages(list, now = Date.now()) {
  const errors = [];
  const warnings = [];
  if (!Array.isArray(list)) return { errors: ['"messages" must be a list (it may be empty).'], warnings };
  if (list.length > LIMITS.messages) errors.push(`${list.length} messages; at most ${LIMITS.messages}.`);
  const ids = new Set();
  list.forEach((m, i) => {
    let at = `messages[${i}]`;
    if (!isObject(m)) {
      errors.push(`${at} is not an object.`);
      return;
    }
    if (typeof m.id === "string" && m.id) at += ` (${m.id})`;
    const err = (s) => errors.push(`${at}: ${s}`);
    const warning = (s) => warnings.push(`${at}: ${s}`);
    const unknown = (obj, allowed, where) => {
      const extra = Object.keys(obj).filter((k) => !allowed.includes(k));
      if (extra.length) err(`unknown field ${extra.map((k) => where + k).join(", ")}; a misspelling?`);
    };
    const texts = (where, value, max) => {
      if (!isObject(value)) return err(`${where} needs a text per language, such as { "en": "…", "tr": "…" }.`);
      for (const lang of REQUIRED_LANGUAGES) if (!Object.hasOwn(value, lang)) err(`${where}.${lang} is required.`);
      for (const [lang, text] of Object.entries(value)) {
        if (typeof text !== "string" || text.trim() === "") err(`${where}.${lang} is empty or not a text; leave a language out to show English.`);
        else if (max && chars(text) > max) err(`${where}.${lang} is ${chars(text)} characters; at most ${max}.`);
        if (!LANGUAGES.includes(lang)) warning(`${where}.${lang}: the app has no such language (${LANGUAGES.join(", ")}); it is never shown.`);
      }
    };
    unknown(m, MESSAGE_FIELDS, "");
    if (typeof m.id !== "string" || !MESSAGE_ID.test(m.id)) err('"id" must be lower-case letters, digits and "-" (at most 80), such as 2026-12-15-tip-profiles.');
    else if (ids.has(m.id)) err(`"id" ${m.id} is used twice.`);
    else ids.add(m.id);
    if (typeof m.type !== "string" || !m.type) err('"type" is missing.');
    else if (!MESSAGE_TYPES.includes(m.type)) {
      warning(`type "${m.type}" is not one the app knows (${MESSAGE_TYPES.join(", ")}); it is shown as a plain message, and like an announcement ("Announcements and surveys" can hide it).`);
    }
    if (m.priority !== undefined && !PRIORITIES.includes(m.priority)) err(`"priority" is ${PRIORITIES.join(" or ")}.`);
    if (!isTime(m.published)) err('"published" must be an RFC 3339 time, such as 2026-12-15T10:00:00Z.');
    if (m.expires !== undefined && m.expires !== null) {
      if (!isTime(m.expires)) err('"expires" must be null or an RFC 3339 time.');
      else if (Date.parse(m.expires) <= now) warning('"expires" has passed; the app drops this message.');
    }
    texts("title", m.title, LIMITS.title);
    texts("body", m.body, LIMITS.body);
    if (m.actions !== undefined) {
      if (!Array.isArray(m.actions)) err('"actions" must be a list.');
      else
        m.actions.forEach((a, j) => {
          if (!isObject(a)) return err(`actions[${j}] is not an object.`);
          unknown(a, ACTION_FIELDS, `actions[${j}].`);
          texts(`actions[${j}].label`, a.label, LIMITS.title);
          const why = checkDo(a.do);
          if (why) err(`actions[${j}].do ${JSON.stringify(a.do)} ${why}.`);
        });
    }
    if (m.target !== undefined && m.target !== null) {
      if (!isObject(m.target)) err('"target" must be an object.');
      else {
        // The app shows a message with a target field it doesn't know to no one.
        unknown(m.target, TARGET_FIELDS, "target.");
        for (const k of TARGET_LISTS) {
          const v = m.target[k];
          if (v !== undefined && (!Array.isArray(v) || !v.every((x) => typeof x === "string" && x))) err(`target.${k} must be a list of texts.`);
        }
        if (m.target.app !== undefined && m.target.app !== null && (typeof m.target.app !== "string" || !m.target.app.trim())) {
          err("target.app must be null or a version range, such as >=1.4.0.");
        } else if (typeof m.target.app === "string" && !appRange(m.target.app)) {
          // The app shows a message whose range it can't read to no one.
          err(`target.app ${JSON.stringify(m.target.app)} is not a range the app reads; write it like >=1.4.0 or >=1.4.0, <2.0.0 (no ||, no hyphen ranges).`);
        }
        if (m.target.channel !== undefined && m.target.channel !== null && !CHANNELS.includes(m.target.channel)) {
          err(`target.channel is null, ${CHANNELS.join(" or ")}.`);
        }
      }
    }
    if (m.survey === undefined || m.survey === null) {
      if (m.type === "survey") err('a "survey" message needs a "survey".');
      return;
    }
    if (!isObject(m.survey)) return err('"survey" must be an object.');
    if (m.type !== "survey") warning(`has a "survey" but its type is "${m.type}".`);
    const s = m.survey;
    unknown(s, SURVEY_FIELDS, "survey.");
    texts("survey.question", s.question);
    if (!SURVEY_KINDS.includes(s.kind)) err(`survey.kind is ${SURVEY_KINDS.join(", ")}.`);
    // A scale is 1–5 points; its options, if listed, name the points.
    if (s.options === undefined && s.kind === "scale") {
      // nothing to check
    } else if (!Array.isArray(s.options) || s.options.length < (s.kind === "scale" ? 1 : 2) || s.options.length > LIMITS.options) {
      err(`survey.options must list ${s.kind === "scale" ? 1 : 2}–${LIMITS.options} options.`);
    } else {
      const seen = new Set();
      s.options.forEach((o, j) => {
        if (!isObject(o)) return err(`survey.options[${j}] is not an object.`);
        unknown(o, OPTION_FIELDS, `survey.options[${j}].`);
        if (typeof o.id !== "string" || !OPTION_ID.test(o.id)) err(`survey.options[${j}].id must be 1–40 lower-case letters, digits or "-".`);
        else if (seen.has(o.id)) err(`survey.options[${j}].id ${o.id} is used twice.`);
        else seen.add(o.id);
        texts(`survey.options[${j}].label`, o.label);
      });
    }
    if (s.comment !== undefined && typeof s.comment !== "boolean") err("survey.comment is true or false.");
    if (!isTime(s.closes)) err("survey.closes must be an RFC 3339 time, such as 2026-12-21T23:59:59Z.");
    else if (Date.parse(s.closes) <= now) warning("survey.closes has passed; the survey shows as closed.");
  });
  return { errors, warnings };
}

function publicKeyOf(pem) {
  return createPublicKey(createPrivateKey(pem)).export({ type: "spki", format: "der" }).toString("base64");
}

function main(argv) {
  const [cmd, file, ...rest] = argv;
  const nameAt = rest.indexOf("--name");
  const docName = nameAt >= 0 ? rest[nameAt + 1] : "inbox";
  if (!Object.hasOwn(FIELDS, docName)) {
    console.error(NAME_HELP);
    process.exit(1);
  }
  if (cmd === "keygen") {
    if (existsSync(KEY)) {
      console.error(`A key is already there (${KEY}); not replacing it.`);
      process.exit(1);
    }
    const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
    mkdirSync(join(homedir(), ".keymotion"), { recursive: true });
    writeFileSync(KEY, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600, flag: "wx" });
    console.log(`Key saved to ${KEY}`);
    console.log(`Public key (SPKI, base64): ${publicKeyOf(readFileSync(KEY, "utf8"))}`);
  } else if (cmd === "pubkey") {
    console.log(publicKeyOf(readFileSync(KEY, "utf8")));
  } else if (cmd === "sign" && file) {
    let body;
    try {
      body = prepare(JSON.parse(readFileSync(file, "utf8")), docName, Date.now(), (w) => console.error(`warning: ${w}`));
    } catch (e) {
      console.error(e.message);
      process.exit(1);
    }
    const sig = sign("sha256", Buffer.from(body), { key: createPrivateKey(readFileSync(KEY, "utf8")), dsaEncoding: "ieee-p1363" }).toString("base64");
    const q = (s) => `'${s.replace(/'/g, "''")}'`;
    console.log(
      `INSERT INTO public_docs (name, body, sig, updated_at) VALUES (${q(docName)}, ${q(body)}, ${q(sig)}, ${q(new Date().toISOString())}) ` +
        `ON CONFLICT (name) DO UPDATE SET body = excluded.body, sig = excluded.sig, updated_at = excluded.updated_at;`,
    );
  } else {
    console.error("Usage: sign.mjs keygen | pubkey | sign <doc.json> [--name inbox|recognition|messages]");
    process.exit(2);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
