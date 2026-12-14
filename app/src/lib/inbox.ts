// The inbox (1.4.0, plan "Gelen kutusu" §1): everything Keymotion sends
// this computer in one list that stays (replies to its reports, "your
// keyboard is supported now", announcements, surveys, important notices,
// invitations to test). The backend (src-tauri) fetches the signed message
// list, picks what is meant for this computer, keeps what was read,
// removed and answered, and sends survey answers; this keeps its state for
// the page, the sidebar's count, the new-message card and Settings › Inbox.

import { create } from "zustand";
import { openGuide } from "./aaGuide";
import { guideOffered } from "./aaGuideRules";
import { inboxAnswer, inboxMark, inboxRemove, inboxSettings, inboxState, onInboxChanged, openLink, openWindowsPage } from "./ipc";
import { inboxAction } from "./inboxRules";
import { focusRank, PAGE_IDS, useApp, type PageId } from "./store";
import { useUpdates } from "./updates";
import { useUsage } from "./usage";

// ------------------------------------------------------------------ types
//
// The backend's IPC types, written here until its ts-rs bindings land in
// app/src/bindings (InboxKind.ts, InboxItem.ts, …): then these go and the
// imports point there. The names and fields are the same.

export type InboxKind = "reply" | "support" | "news" | "survey" | "alert" | "invite" | "other";
export interface InboxAction {
  label: string;
  do: string;
}
export interface InboxSurvey {
  question: string;
  kind: "single" | "multi" | "scale";
  options: { id: string; label: string }[];
  comment: boolean;
  closesMs: number | null;
  closed: boolean;
}
export interface InboxAnswer {
  options: string[];
  comment: string | null;
  sentMs: number;
}
export interface InboxItem {
  id: string;
  kind: InboxKind;
  important: boolean;
  title: string;
  body: string;
  publishedMs: number;
  expiresMs: number | null;
  read: boolean;
  actions: InboxAction[];
  survey: InboxSurvey | null;
  answer: InboxAnswer | null;
  reportId: string | null;
}
export interface InboxSettings {
  announcements: "on" | "important" | "off";
  windowsNotice: boolean;
}
export interface InboxState {
  items: InboxItem[];
  unread: number;
  settings: InboxSettings;
}
/** The `inbox://changed` event: the unread count and the newest message,
 *  when one came that the card may offer. */
export interface InboxChanged {
  unread: number;
  newest: { id: string; kind: InboxKind } | null;
}

/** A survey answer is at most this long. */
export const COMMENT_MAX = 500;

// ------------------------------------------------------------------ store

interface InboxStore {
  state: InboxState | null;
  /** The state couldn't be read (the page says so). */
  failed: boolean;
  /** The message the page shows. */
  selected: string | null;
  /** The message's heading takes the focus when it shows (chosen in the
   *  list or from the card). */
  focusDetail: boolean;
  /** The new message the corner card offers, until shown or closed. */
  card: InboxChanged["newest"];
  load: () => Promise<void>;
  /** Show `id` (null: none); an unread message is marked read. */
  select: (id: string | null, focus?: boolean) => void;
  mark: (id: string, read: boolean) => Promise<void>;
  remove: (id: string) => Promise<void>;
  answer: (id: string, options: string[], comment: string | null) => Promise<void>;
  setSettings: (settings: InboxSettings) => Promise<void>;
  /** The inbox page with `id` open (the card's Show). */
  openItem: (id: string) => void;
  closeCard: () => void;
}

const lang = () => useApp.getState().locale;

export const useInbox = create<InboxStore>((set, get) => ({
  state: null,
  failed: false,
  selected: null,
  focusDetail: false,
  card: null,
  load: async () => {
    try {
      set({ state: await inboxState(lang()), failed: false });
    } catch (e) {
      set({ failed: true });
      throw e;
    }
  },
  select: (selected, focus = false) => {
    set({ selected, focusDetail: focus && !!selected });
    const item = get().state?.items.find((i) => i.id === selected);
    if (item && !item.read) get().mark(item.id, true).catch(console.error);
  },
  mark: async (id, read) => {
    set({ state: await inboxMark(id, read, lang()) });
  },
  remove: async (id) => {
    const state = await inboxRemove(id, lang());
    set((s) => ({ state, selected: s.selected === id ? null : s.selected, card: s.card?.id === id ? null : s.card }));
  },
  answer: async (id, options, comment) => {
    set({ state: await inboxAnswer(id, options, comment, lang()) });
  },
  setSettings: async (settings) => {
    const saved = await inboxSettings(settings);
    set((s) => (s.state ? { state: { ...s.state, settings: saved } } : {}));
    // What shows may change with them (announcements off, say).
    await get().load();
  },
  openItem: (id) => {
    set({ card: null });
    useApp.getState().setPage("inbox");
    get().select(id, true);
  },
  closeCard: () => set({ card: null }),
}));

/** Load the inbox and follow the backend's changes and the UI language
 *  (the backend gives each message in it). Returns the stop function. */
export function startInbox(): () => void {
  let stopped = false;
  const { load } = useInbox.getState();
  load().catch((e) => console.error("inbox state", e));
  const unlisten = onInboxChanged((change) => {
    if (stopped) return;
    useInbox.setState((s) => ({
      state: s.state ? { ...s.state, unread: change.unread } : s.state,
      // Not over the inbox itself: the list shows it.
      card: change.newest && useApp.getState().page !== "inbox" ? change.newest : s.card,
    }));
    load().catch((e) => console.error("inbox state", e));
  });
  const offLocale = useApp.subscribe((s, prev) => {
    if (s.locale !== prev.locale) load().catch((e) => console.error("inbox state", e));
  });
  return () => {
    stopped = true;
    offLocale();
    void unlisten.then((off) => off());
  };
}

// ---------------------------------------------------------------- actions

/** What happened when an action ran, for the message to say. */
export type ActionOutcome = "done" | "guideNeedsCable" | "guideNotNeeded";

/** The action a message's button runs, or null: unknown, or not allowed
 *  (a page this version lacks, an address outside the project's own). */
export const actionOf = (action: string) => inboxAction(action, PAGE_IDS);

/** Keymotion's update: the Store's page for the Store build, the install
 *  dialog when a new version is known, else Settings and a look for one. */
function openUpdate() {
  const updates = useUpdates.getState();
  if (updates.state?.store) {
    void openWindowsPage("store-updates").catch(console.error);
    return;
  }
  const kind = updates.state?.status.kind;
  if (kind === "available" || kind === "ready" || kind === "downloading" || kind === "installing") {
    updates.openDialog(true);
    return;
  }
  useApp.getState().setPage("settings");
  void updates.check().then(() => {
    const found = useUpdates.getState().state?.status.kind;
    if (found === "available" || found === "ready") useUpdates.getState().openDialog(true);
  });
}

/** Run a message's action (`actionOf` allowed it). */
export async function runAction(action: string): Promise<ActionOutcome> {
  const what = actionOf(action);
  if (!what) return "done";
  switch (what.kind) {
    case "page":
      useApp.getState().setPage(what.page as PageId);
      return "done";
    case "guide": {
      // The guide is for a keyboard on the cable that nobody tried yet
      // ("Open the guide" on the Connection page shows only then).
      const kb = [...useApp.getState().keyboards].sort((a, b) => focusRank(a) - focusRank(b))[0] ?? null;
      if (!kb || kb.connection !== "usb") return "guideNeedsCable";
      if (!guideOffered(kb)) return "guideNotNeeded";
      openGuide();
      return "done";
    }
    case "update":
      openUpdate();
      return "done";
    case "report":
      useUsage.getState().openReports(true);
      return "done";
    case "url":
      await openLink(what.url);
      return "done";
  }
}
