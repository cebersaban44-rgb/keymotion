// The inbox (1.4.0, plan "Gelen kutusu" §1): everything Keymotion sends
// this computer in one list that stays (replies to its reports, "your
// keyboard is supported now", announcements, surveys, important notices,
// invitations to test). The backend (src-tauri) fetches the signed message
// list, picks what is meant for this computer, keeps what was read,
// removed and answered, and sends survey answers; this keeps its state for
// the page, the sidebar's count, the new-message card and Settings › Inbox.

import { create } from "zustand";
import type { InboxNewest } from "../bindings/InboxNewest";
import type { InboxSettings } from "../bindings/InboxSettings";
import type { InboxState } from "../bindings/InboxState";
import { openGuide } from "./aaGuide";
import { guideOffered } from "./aaGuideRules";
import { inboxAnswer, inboxCard, inboxMark, inboxNoteAction, inboxRemove, inboxSettings, inboxState, inboxWrite, onInboxChanged, onOpenPage, openLink, openWindowsPage } from "./ipc";
import { answerStands, cardAfter, inboxAction, type NoticeAnswer } from "./inboxRules";
import { focusRank, PAGE_IDS, useApp, type PageId } from "./store";
import { useUpdates } from "./updates";
import { useUsage } from "./usage";

/** A survey answer is at most this long. */
export const COMMENT_MAX = 500;
/** What is written back to a reply is at most this long. */
export const WRITE_MAX = 1000;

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
  card: InboxNewest | null;
  /** The card closed last (its message). */
  closed: string | null;
  /** What was just answered to "as Windows notifications too?", said on that
   *  message in place of the question. */
  noticeAnswer: NoticeAnswer | null;
  /** How often a message was opened from outside the page (the card, a
   *  Windows notification): the page then lists every kind. */
  opened: number;
  load: () => Promise<void>;
  /** Show `id` (null: none), marked read (the backend counts the opening
   *  for usage data there). */
  select: (id: string | null, focus?: boolean) => void;
  mark: (id: string, read: boolean) => Promise<void>;
  remove: (id: string) => Promise<void>;
  answer: (id: string, options: string[], comment: string | null) => Promise<void>;
  /** Write back to a reply. */
  write: (id: string, text: string) => Promise<void>;
  setSettings: (settings: InboxSettings) => Promise<void>;
  /** Answer the question that goes with announcement `id`. */
  answerNotice: (id: string, on: boolean) => Promise<void>;
  /** The inbox page with `id` open (the card's Show). */
  openItem: (id: string) => void;
  /** Put the card away. Closed on purpose, a question on it that wasn't
   *  answered is a no; `aside` leaves it unanswered. */
  closeCard: (aside?: boolean) => void;
}

const lang = () => useApp.getState().locale;

export const useInbox = create<InboxStore>((set, get) => ({
  state: null,
  failed: false,
  selected: null,
  focusDetail: false,
  card: null,
  closed: null,
  noticeAnswer: null,
  opened: 0,
  load: async () => {
    let state: InboxState;
    try {
      state = await inboxState(lang());
    } catch (e) {
      set({ failed: true });
      throw e;
    }
    set((s) => {
      const noticeAnswer = answerStands(s.noticeAnswer, state.settings);
      return { state, failed: false, noticeAnswer, card: cardAfter(s.card, state.card, s.closed, useApp.getState().page === "inbox", noticeAnswer?.id) };
    });
    // A Windows notification or the tray menu asked, perhaps before this
    // page was there to hear it.
    if (state.open?.id) get().openItem(state.open.id);
    else if (state.open) useApp.getState().setPage("inbox");
  },
  select: (selected, focus = false) => {
    set((s) => ({ selected, focusDetail: focus && !!selected, noticeAnswer: s.noticeAnswer?.id === selected ? s.noticeAnswer : null }));
    const item = get().state?.items.find((i) => i.id === selected);
    if (item) get().mark(item.id, true).catch(console.error);
  },
  mark: async (id, read) => {
    set({ state: await inboxMark(id, read, lang()) });
  },
  remove: async (id) => {
    const state = await inboxRemove(id, lang());
    set((s) => ({ state, selected: s.selected === id ? null : s.selected, card: s.card?.id === id ? null : s.card }));
  },
  answer: async (id, options, comment) => {
    try {
      set({ state: await inboxAnswer(id, options, comment, lang()) });
    } catch (e) {
      // A survey that closed meanwhile is read-only now: the state says so.
      await get().load().catch(console.error);
      throw e;
    }
  },
  write: async (id, text) => {
    set({ state: await inboxWrite(id, text, lang()) });
  },
  setSettings: async (settings) => {
    const saved = await inboxSettings(settings);
    set((s) => (s.state ? { state: { ...s.state, settings: saved } } : {}));
    // What shows may change with them (announcements off, say).
    await get().load();
  },
  answerNotice: async (id, on) => {
    const settings = get().state?.settings;
    if (!settings) return;
    // Before the save: the backend tells of it at once, and what it says
    // must find the answer here, or another card takes this one's place.
    const before = get().noticeAnswer;
    set({ noticeAnswer: { id, on } });
    try {
      const saved = await inboxSettings({ ...settings, newsNotice: on });
      set((s) => (s.state ? { state: { ...s.state, settings: saved } } : {}));
    } catch (e) {
      set({ noticeAnswer: before });
      throw e;
    }
    await get().load();
  },
  openItem: (id) => {
    set((s) => ({ card: null, opened: s.opened + 1 }));
    useApp.getState().setPage("inbox");
    get().select(id, true);
  },
  closeCard: (aside = false) => {
    const { card, state } = get();
    if (!card) return;
    const { id } = card;
    set({ card: null, closed: id, noticeAnswer: null });
    // Closed without an answer to its question: no, and not asked again.
    const unanswered = !aside && state?.items.some((i) => i.id === id && i.asksNotice);
    const answered = state && unanswered ? inboxSettings({ ...state.settings, newsNotice: false }) : Promise.resolve();
    // Another message may still wait for its card.
    answered
      .then(() => inboxCard(id, true))
      .then(get().load)
      .catch((e) => console.error("inbox card", e));
  },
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
      card: cardAfter(s.card, change.newest, s.closed, useApp.getState().page === "inbox", s.noticeAnswer?.id),
    }));
    load().catch((e) => console.error("inbox state", e));
  });
  // The tray menu or a Windows notification opens the inbox: which message
  // is in the answer.
  const unlistenOpen = onOpenPage((page) => {
    if (!stopped && page === "inbox") load().catch((e) => console.error("inbox state", e));
  });
  const offLocale = useApp.subscribe((s, prev) => {
    if (s.locale !== prev.locale) load().catch((e) => console.error("inbox state", e));
  });
  return () => {
    stopped = true;
    offLocale();
    void unlisten.then((off) => off());
    void unlistenOpen.then((off) => off());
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

/** A section of the page just opened (`data-section`), scrolled to the
 *  top once the page shows; none by that name: the page stays at its top. */
function showSection(section: string) {
  let tries = 0;
  const go = () => {
    const el = document.querySelector<HTMLElement>(`[data-section="${CSS.escape(section)}"]`);
    if (el) el.scrollIntoView({ block: "start" });
    else if (tries++ < 30) window.setTimeout(go, 50);
  };
  window.setTimeout(go, 0);
}

/** Run the action of message `id`'s button (`actionOf` allowed it); the
 *  press is counted while usage data is on. */
export async function runAction(id: string, action: string): Promise<ActionOutcome> {
  const what = actionOf(action);
  if (!what) return "done";
  inboxNoteAction(id);
  switch (what.kind) {
    case "page":
      useApp.getState().setPage(what.page as PageId);
      if (what.section) showSection(what.section);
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
