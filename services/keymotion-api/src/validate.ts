// What the app may send, checked before anything is stored. Everything the
// app sends is listed here; anything else is refused (Konu 1: the "never"
// list stays out by construction, not by trust).

import features from "../../../app/src/bindings/features.json";

/** Feature ids from the registry (crates/kb-features). */
export const FEATURE_IDS: ReadonlySet<string> = new Set(features.map((f: { id: string }) => f.id));

/** Usage events (Konu 1.1 and its additions). */
export const EVENT_NAMES = [
  "active", // once a day: keyboard none / unknown / known
  "feature", // once a day per feature, with a duration bucket
  "pages", // once a day: pages opened
  "error", // an errorRules key
  "crash", // where in the code
  "update", // a new version: found, installed or why not, and the "Updates" setting, each once a day
  "notice", // a Windows notification: shown, put away quietly or clicked, by what it was about; or turned off
  "run", // how the app ran: its window open, in the notification area, started with Windows; each once a day
  "read-only", // a keyboard is only read: which part of its answers looked unexpected, never what it held
  "unsupported", // an unknown keyboard's VID:PID
  "write", // a write's outcome: screen upload done / cut / recovered, refused, budget
  "conflict", // the kind of conflicting program, from a fixed list
  "firmware-question", // "untested firmware" asked, and the answer
  "resources", // the app's CPU and memory bucket, once a day
  "seen", // a keyboard seen: kind, VID:PID, firmware, connection, fingerprint, in AJAZZ's list, name
  "feature-map", // once a day per feature of the connected keyboard: on, or the reason it isn't
  "feature-off", // a feature someone reached but couldn't use, and the reason
  "guide-step", // a test guide step's answer: keyboard, step, worked / failed-… / skipped
  "connection", // a connection a known keyboard was on: usb / dongle / bluetooth, once a day each
  "inbox.open", // an inbox message opened: its id (or "reply")
  "inbox.action", // a message's button pressed: its id (or "reply")
  "survey.answer", // a survey answered: the message id
  "inbox.answer", // written back to a reply: always "reply"
] as const;
export type EventName = (typeof EVENT_NAMES)[number];
/** Events about one feature: they must name it. */
const NAMES_WITH_FEATURE = ["feature", "feature-map", "feature-off", "guide-step"] as const;

export const DURATION_BUCKETS = ["lt5m", "5m-30m", "30m-2h", "gt2h"] as const;
/** The `connection` event's values (the app's `tally::Connection`). */
export const CONNECTIONS = ["usb", "dongle", "bluetooth"] as const;
/** The `update` event's values. The Store's copy only sends `done`: the
 *  Store updates it. */
export const UPDATES = [
  "found", // a newer version is known
  "done", // a newer version runs
  "failed-offline", "failed-no-release", "failed-signature", "failed-keyboard-busy", "failed-other",
  "mode-notify", "mode-auto", "mode-off", // Settings › Updates
] as const;
/** What a Windows notification was about, by kind and never by its text
 *  (`notices.rs` in the app). `several`: more than one message in one. */
export const NOTICE_KINDS = [
  "required", "alert", "reply", "question", "support", // to this person
  "update", "updated", "news", "survey", "invite", // to everyone
  "several",
] as const;
/** The `notice` event's values: `shown-reply`, `quiet-reply` (straight to
 *  the notification centre), `clicked-reply`, …; `off-app` and
 *  `off-windows` when notifications are turned off in Keymotion or in
 *  Windows. */
export const NOTICES: readonly string[] = [
  ...["shown", "quiet", "clicked"].flatMap((what) => NOTICE_KINDS.map((kind) => `${what}-${kind}`)),
  "off-app",
  "off-windows",
];
/** The `run` event's values: the window was open, the app ran in the
 *  notification area, Windows started it at sign-in. */
export const RUNS = ["window", "tray", "sign-in"] as const;
/** The `read-only` event's values: who the keyboard says it is, its keys, its
 *  macros, its light, or a part that is missing or cut short. */
export const PARTS = ["identity", "keys", "macros", "light", "length"] as const;
/** Events whose value comes only from a fixed list. */
const VALUES: ReadonlyMap<string, readonly string[]> = new Map([
  ["connection", CONNECTIONS],
  ["update", UPDATES],
  ["notice", NOTICES],
  ["run", RUNS],
  ["read-only", PARTS],
]);
export const CHANNELS = ["github", "store", "dev"] as const;
export const REPORT_KINDS = ["problem", "unsupported", "firmware", "crash", "guide", "translation"] as const;
/** A mistake in the app's translation is about a text alone: whatever says
 *  more about the sender or their keyboard is refused with it. */
const NOT_WITH_TRANSLATION = ["model", "firmware", "fingerprint", "errorKey", "email"] as const;
/** The app's languages (app/src/lib/i18n/locales.ts). */
export const APP_LANGUAGES: readonly string[] = ["en", "tr", "ru", "zh-CN"];

/** `KM-XXXX-XXXX`, Crockford base32 (no I, L, O, U). */
const DEVICE = /^KM-[0-9A-HJKMNP-TV-Z]{4}-[0-9A-HJKMNP-TV-Z]{4}$/;
const VERSION = /^\d{1,3}\.\d{1,3}\.\d{1,4}(-[0-9A-Za-z.]{1,20})?$/;
const LOCALE = /^[a-z]{2}(-[A-Z]{2})?$/;
/** Short free values (error keys, VID:PID, outcomes): letters, digits and a few signs. */
const SHORT = /^[A-Za-z0-9._:\-/]{1,80}$/;
const HEX64 = /^[0-9a-f]{64}$/;

export const MAX_EVENTS = 50;
export const MAX_EVENTS_BYTES = 16 * 1024;
export const MAX_REPORT_BYTES = 60 * 1024;
/** A mistake in the translation has no diagnostics with it. */
export const MAX_TRANSLATION_BYTES = 16 * 1024;

export interface AppInfo {
  device: string;
  version: string;
  channel: (typeof CHANNELS)[number];
  locale: string;
}

export interface UsageEvent {
  name: EventName;
  feature?: string;
  bucket?: (typeof DURATION_BUCKETS)[number];
  value?: string;
}

export interface EventBatch extends AppInfo {
  v: 1;
  /** "yes" when the user answered the question, "card" when usage is on
   *  because the one-time card was shown (outside the asking countries). */
  consent: "yes" | "card";
  events: UsageEvent[];
}

export interface Report extends AppInfo {
  v: 1;
  inboxHash: string;
  kind: (typeof REPORT_KINDS)[number];
  model?: string;
  firmware?: string;
  fingerprint?: string;
  errorKey?: string;
  body: string;
  email?: string;
  notifySupported?: boolean;
}

export type Checked<T> = { ok: true; value: T } | { ok: false; error: string };

const isObject = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);
const fail = (error: string): { ok: false; error: string } => ({ ok: false, error });

function checkApp(x: Record<string, unknown>): string | null {
  if (typeof x.device !== "string" || !DEVICE.test(x.device)) return "device";
  if (typeof x.version !== "string" || !VERSION.test(x.version)) return "version";
  if (!CHANNELS.includes(x.channel as never)) return "channel";
  if (typeof x.locale !== "string" || !LOCALE.test(x.locale)) return "locale";
  return null;
}

/** A batch of usage events, or why it was refused. Unknown fields are refused. */
export function checkEvents(raw: unknown): Checked<EventBatch> & { skipped?: number } {
  if (!isObject(raw) || raw.v !== 1) return fail("v");
  const unknown = Object.keys(raw).filter((k) => !["v", "device", "version", "channel", "locale", "consent", "events"].includes(k));
  if (unknown.length) return fail(`field ${unknown[0]}`);
  const app = checkApp(raw);
  if (app) return fail(app);
  if (raw.consent !== "yes" && raw.consent !== "card") return fail("consent");
  if (!Array.isArray(raw.events) || raw.events.length === 0 || raw.events.length > MAX_EVENTS) return fail("events");
  // A newer app may send an event name or a feature id this Worker doesn't
  // know yet: that event is left out (never stored) and the rest of the
  // batch is kept, so a release doesn't wait on a deploy. The shape is still
  // checked strictly.
  const kept: UsageEvent[] = [];
  for (const e of raw.events) {
    if (!isObject(e)) return fail("event");
    const extra = Object.keys(e).filter((k) => !["name", "feature", "bucket", "value"].includes(k));
    if (extra.length) return fail(`event field ${extra[0]}`);
    if (typeof e.name !== "string" || !SHORT.test(e.name)) return fail("event name");
    if (e.feature !== undefined && (typeof e.feature !== "string" || !SHORT.test(e.feature))) return fail("feature");
    if (NAMES_WITH_FEATURE.includes(e.name as never) && e.feature === undefined) return fail("feature missing");
    if (e.bucket !== undefined && !DURATION_BUCKETS.includes(e.bucket as never)) return fail("bucket");
    if (e.value !== undefined && (typeof e.value !== "string" || !SHORT.test(e.value))) return fail("value");
    if (!EVENT_NAMES.includes(e.name as never) || (e.feature !== undefined && !FEATURE_IDS.has(e.feature as string))) continue;
    // A value only from its fixed list, where the event has one (a newer
    // one is left out too).
    if (VALUES.get(e.name)?.includes(e.value as string) === false) continue;
    kept.push(e as unknown as UsageEvent);
  }
  return { ok: true, value: { ...(raw as unknown as EventBatch), events: kept }, skipped: raw.events.length - kept.length };
}

/** A report, or why it was refused. */
export function checkReport(raw: unknown): Checked<Report> {
  if (!isObject(raw) || raw.v !== 1) return fail("v");
  const allowed = [
    "v", "device", "version", "channel", "locale", "inboxHash", "kind", "model", "firmware",
    "fingerprint", "errorKey", "body", "email", "notifySupported",
  ];
  const unknown = Object.keys(raw).filter((k) => !allowed.includes(k));
  if (unknown.length) return fail(`field ${unknown[0]}`);
  const app = checkApp(raw);
  if (app) return fail(app);
  if (typeof raw.inboxHash !== "string" || !HEX64.test(raw.inboxHash)) return fail("inboxHash");
  if (!REPORT_KINDS.includes(raw.kind as never)) return fail("kind");
  if (raw.kind === "translation") {
    const extra = NOT_WITH_TRANSLATION.find((k) => raw[k] !== undefined);
    if (extra) return fail(`field ${extra}`);
  }
  for (const k of ["model", "firmware", "fingerprint", "errorKey"] as const) {
    if (raw[k] !== undefined && (typeof raw[k] !== "string" || (raw[k] as string).length > 120)) return fail(k);
  }
  if (typeof raw.body !== "string" || raw.body.trim() === "") return fail("body");
  if (new TextEncoder().encode(raw.body).length > (raw.kind === "translation" ? MAX_TRANSLATION_BYTES : MAX_REPORT_BYTES)) return fail("body too large");
  if (raw.email !== undefined && (typeof raw.email !== "string" || raw.email.length > 200 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(raw.email))) {
    return fail("email");
  }
  if (raw.notifySupported !== undefined && typeof raw.notifySupported !== "boolean") return fail("notifySupported");
  return { ok: true, value: raw as unknown as Report };
}

/** A message id in the signed messages document (tools/inbox/sign.mjs checks the same). */
export const MESSAGE_ID = /^[a-z0-9][a-z0-9-]{0,79}$/;
/** A survey option's id. */
export const OPTION_ID = /^[a-z0-9-]{1,40}$/;
export const MAX_SURVEY_OPTIONS = 10;
/** Characters (code points), as the app counts them. */
export const MAX_SURVEY_COMMENT = 500;
export const MAX_SURVEY_BYTES = 8 * 1024;

/** A survey answer from the inbox (gelen kutusu plan §3, §4). */
export interface SurveyAnswer {
  device: string;
  /** The device's inbox key: binds the answer to it, so only its holder changes or deletes it. */
  key: string | null;
  message: string;
  options: string[];
  comment: string | null;
  lang: string;
  app: string;
}

/** A survey answer, or why it was refused. Unknown fields are refused. */
export function checkSurvey(raw: unknown): Checked<SurveyAnswer> {
  if (!isObject(raw)) return fail("body");
  const unknown = Object.keys(raw).filter((k) => !["device", "key", "message", "options", "comment", "lang", "app"].includes(k));
  if (unknown.length) return fail(`field ${unknown[0]}`);
  if (typeof raw.device !== "string" || !DEVICE.test(raw.device)) return fail("device");
  const key = raw.key ?? null;
  if (key !== null && (typeof key !== "string" || key.length < 32 || key.length > 200)) return fail("key");
  if (typeof raw.message !== "string" || !MESSAGE_ID.test(raw.message)) return fail("message");
  const options = raw.options;
  if (!Array.isArray(options) || options.length === 0 || options.length > MAX_SURVEY_OPTIONS) return fail("options");
  if (!options.every((o) => typeof o === "string" && OPTION_ID.test(o))) return fail("option");
  if (new Set(options).size !== options.length) return fail("options repeated");
  const comment = raw.comment ?? null;
  if (comment !== null && (typeof comment !== "string" || [...comment].length > MAX_SURVEY_COMMENT)) return fail("comment");
  if (typeof raw.lang !== "string" || !LOCALE.test(raw.lang)) return fail("lang");
  if (typeof raw.app !== "string" || !VERSION.test(raw.app)) return fail("app");
  return {
    ok: true,
    value: {
      device: raw.device,
      key: key as string | null,
      message: raw.message,
      options: options as string[],
      // An empty comment is no comment.
      comment: typeof comment === "string" && comment.trim() !== "" ? comment : null,
      lang: raw.lang,
      app: raw.app,
    },
  };
}

/** The longest answer to one of our replies. */
export const MAX_ANSWER = 1000;
export const MAX_ANSWER_BYTES = 8 * 1024;

/** What a user writes back to a reply (POST /v1/answer). */
export interface Answer {
  device: string;
  key: string;
  report: number;
  text: string;
}

export function checkAnswer(raw: unknown): Checked<Answer> {
  const r = raw as Record<string, unknown> | null;
  if (typeof r !== "object" || r === null || Array.isArray(r)) return { ok: false, error: "body" };
  if (typeof r.device !== "string" || !DEVICE.test(r.device)) return { ok: false, error: "device" };
  if (typeof r.key !== "string" || r.key.length < 32 || r.key.length > 200) return { ok: false, error: "key" };
  if (!Number.isSafeInteger(r.report) || (r.report as number) <= 0) return { ok: false, error: "report" };
  const text = typeof r.text === "string" ? r.text.trim() : "";
  if (!text || [...text].length > MAX_ANSWER) return { ok: false, error: "text" };
  return { ok: true, value: { device: r.device, key: r.key, report: r.report as number, text } };
}

/** SHA-256 of a text, hex. */
export async function sha256Hex(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Countries where nothing is counted before the user says yes (the app's
 *  consent.rs list, with the EU's outermost regions and Åland). */
export const ASK_FIRST = new Set([
  "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT", "NL",
  "PL", "PT", "RO", "SK", "SI", "ES", "SE", "IS", "LI", "NO", "CH", "GB",
  "RE", "GP", "MQ", "GF", "YT", "MF", "AX", "IC", "EA", "GI", "GG", "JE", "IM",
]);

/** What Cloudflare says when it can't tell the country: XX (unknown), T1
 *  (Tor), or nothing at all. */
export const UNKNOWN_COUNTRIES: ReadonlySet<string> = new Set(["", "XX", "T1"]);

/** Whether usage that is on only because of the one-time card is left out
 *  when sent from `country`: an asking country, or one Cloudflare can't
 *  name (the PC may well be in an asking country). */
export function cardNotEnough(country: string): boolean {
  return ASK_FIRST.has(country) || UNKNOWN_COUNTRIES.has(country) || !/^[A-Z]{2}$/.test(country);
}
