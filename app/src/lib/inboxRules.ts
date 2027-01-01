// The inbox's rules that need no app around them: which of a message's
// actions may show (and what they do), the only addresses a message may
// open, how its plain text breaks into paragraphs, and what each filter
// lists.
//
// No imports but types: tools/inbox-ui.test.mjs runs this file in Node.

import type { InboxItem } from "../bindings/InboxItem";
import type { InboxKind } from "../bindings/InboxKind";
import type { InboxNewest } from "../bindings/InboxNewest";
import type { InboxSettings } from "../bindings/InboxSettings";

/** What a message's button does, once its `do` is known and allowed. */
export type InboxDo =
  | { kind: "page"; page: string; section: string | null }
  | { kind: "guide" }
  | { kind: "update" }
  | { kind: "report"; id: string }
  | { kind: "url"; url: string };

/** The project's own pages: a message may open nothing else (the backend's
 *  open_link refuses other addresses too). */
const SITE = "https://cebersaban44-rgb.github.io/keymotion/";
const REPO = "https://github.com/cebersaban44-rgb/keymotion";

/**
 * The address, when a message may open it: it starts with the project's
 * site or its GitHub repository, and reads the same once parsed (no
 * `..` that leaves the folder, no user name, no other host). Null for
 * anything else, so its button is hidden.
 */
export function allowedLink(raw: string): string | null {
  if (!raw || /[\s\\]/.test(raw)) return null;
  const site = raw.startsWith(SITE);
  // "…/keymotion-other" is another repository.
  const repo = raw.startsWith(REPO) && (raw.length === REPO.length || "/?#".includes(raw.charAt(REPO.length)));
  if (!site && !repo) return null;
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password || url.port) return null;
  if (site) {
    if (url.host !== "cebersaban44-rgb.github.io" || !url.pathname.startsWith("/keymotion/")) return null;
  } else {
    const path = url.pathname;
    if (url.host !== "github.com" || (path !== "/cebersaban44-rgb/keymotion" && !path.startsWith("/cebersaban44-rgb/keymotion/"))) return null;
  }
  return url.href;
}

/**
 * What a message's `do` does, or null when this version doesn't know it or
 * may not do it (the button is hidden): `page:<id>` (one of `pages`), also
 * `page:<id>/<section>` (Settings › About is `page:settings/about`; a
 * section this version lacks opens the page), `guide`, `update`,
 * `report:<id>`, `url:<address>` (allowedLink).
 */
export function inboxAction(action: string, pages: readonly string[]): InboxDo | null {
  if (action === "guide") return { kind: "guide" };
  if (action === "update") return { kind: "update" };
  const colon = action.indexOf(":");
  if (colon < 1) return null;
  const head = action.slice(0, colon);
  const rest = action.slice(colon + 1);
  if (head === "page") {
    const m = /^([a-z0-9-]+)(?:\/([a-z0-9-]+))?$/.exec(rest);
    return m && pages.includes(m[1]!) ? { kind: "page", page: m[1]!, section: m[2] ?? null } : null;
  }
  if (head === "report") return /^[\w-]{1,64}$/.test(rest) ? { kind: "report", id: rest } : null;
  if (head === "url") {
    const url = allowedLink(rest);
    return url ? { kind: "url", url } : null;
  }
  return null;
}

/** The kinds this version draws as they are; any other is a plain message
 *  (its title and text, no buttons). */
const KNOWN: readonly InboxKind[] = ["reply", "support", "news", "survey", "alert", "invite", "other"];

/** `kind` if this version knows it, else "other". */
export function knownKind(kind: string): InboxKind {
  return (KNOWN as readonly string[]).includes(kind) ? (kind as InboxKind) : "other";
}

/** A message's plain text as paragraphs (a blank line between them); single
 *  line breaks stay inside a paragraph. */
export function paragraphs(body: string): string[] {
  return body
    .replace(/\r\n?/g, "\n")
    .split(/\n[ \t]*\n/)
    .map((p) => p.trim())
    .filter(Boolean);
}

/** The list's one-line preview: the text's start on one line. */
export function previewLine(body: string, max = 160): string {
  const line = body.replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

export type InboxFilter = "all" | "unread" | "surveys" | "replies";

/**
 * The messages a filter lists, newest first. Under "Unread" the open
 * message stays listed after it was read, until another is chosen.
 */
export function filterItems(items: readonly InboxItem[], filter: InboxFilter, selected: string | null): InboxItem[] {
  const keep = (i: InboxItem) => {
    if (filter === "unread") return !i.read || i.id === selected;
    if (filter === "surveys") return i.kind === "survey";
    if (filter === "replies") return i.kind === "reply";
    return true;
  };
  return items.filter(keep).sort((a, b) => b.publishedMs - a.publishedMs);
}

/** The kinds that come whatever "Announcements and surveys" says. */
const ALWAYS: readonly string[] = ["reply", "support", "alert"];

/**
 * Whether the settings let a message show (the backend decides; the
 * browser stand-in follows the same rule): replies, support news and
 * important notices always come; announcements, surveys, invitations and
 * any kind this version doesn't know follow "Announcements and surveys"
 * (Off hides them, "Important only" keeps the important ones), so a later
 * kind of message can't get past Off.
 */
export function settingsShow(item: Pick<InboxItem, "kind" | "important">, settings: InboxSettings): boolean {
  if (ALWAYS.includes(item.kind)) return true;
  if (settings.announcements === "off") return false;
  if (settings.announcements === "important") return item.important;
  return true;
}

/** The answer just given to "as Windows notifications too?", and on which
 *  message. */
export interface NoticeAnswer {
  id: string;
  on: boolean;
}

/** The answer is said where it was given until the setting is another one
 *  (Settings, or a notification's own button, may change it). Not answered
 *  yet is what a state from before the save says. */
export function answerStands(answer: NoticeAnswer | null, settings: InboxSettings): NoticeAnswer | null {
  return answer && (settings.newsNotice ?? answer.on) === answer.on ? answer : null;
}

/**
 * The corner card after the backend's answer: the message whose card is next
 * (`next`) takes the place of the card shown (`now`), but an important notice
 * stays until it is closed, unless another one comes. Not on the inbox page,
 * whose list shows them, and not `closed`, the card closed last: an answer
 * already on its way then must not bring it back. Nor does another card
 * take the place of the one that says what was just `answered` on it, but
 * for an important notice's.
 */
export function cardAfter(now: InboxNewest | null, next: InboxNewest | null, closed: string | null, onInbox: boolean, answered: string | null = null): InboxNewest | null {
  if (!next || onInbox || next.id === closed) return now;
  if (now && now.id === answered && next.kind !== "alert") return now;
  return now?.kind === "alert" && next.kind !== "alert" ? now : next;
}
