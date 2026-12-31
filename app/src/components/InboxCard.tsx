// The inbox's corner card (top right, in Reporting's stack): a new message
// came. It was the "There's a reply from Keymotion" card; a reply keeps
// those words, any other message says "New message from Keymotion" with its
// title. Show opens the message in the inbox; Close (or Escape) puts the
// card away, and the next message that waits for its card brings it back: a
// newer one, one that came with it, or one that came while the window was
// closed. The first announcement's card also asks whether such messages come
// as Windows notifications too (NoticeQuestion); closed without an answer,
// that is a no, but not by an Escape pressed elsewhere. Also the kinds' icons and names, which the inbox page uses
// too.

import {
  CircleCheck,
  FlaskConical,
  ListChecks,
  Mail,
  Megaphone,
  MessageCircleReply,
  TriangleAlert,
  type LucideIcon,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef } from "react";
import { focusFallback, usePageHeld } from "../lib/focus";
import { useT, type MessageKey } from "../lib/i18n";
import type { InboxKind } from "../bindings/InboxKind";
import { useInbox } from "../lib/inbox";
import { knownKind } from "../lib/inboxRules";
import { inboxCard } from "../lib/ipc";
import { useApp } from "../lib/store";
import { NoticeQuestion } from "./NoticeQuestion";

/** Each kind's icon, name and colour (an important notice is yellow). */
const KINDS: Record<InboxKind, { icon: LucideIcon; name: MessageKey; tone: string }> = {
  reply: { icon: MessageCircleReply, name: "inbox.kind.reply", tone: "text-signal" },
  support: { icon: CircleCheck, name: "inbox.kind.support", tone: "text-ok" },
  news: { icon: Megaphone, name: "inbox.kind.news", tone: "text-signal" },
  survey: { icon: ListChecks, name: "inbox.kind.survey", tone: "text-signal" },
  alert: { icon: TriangleAlert, name: "inbox.kind.alert", tone: "text-warn" },
  invite: { icon: FlaskConical, name: "inbox.kind.invite", tone: "text-signal" },
  other: { icon: Mail, name: "inbox.kind.other", tone: "text-ink-2" },
};

/** A kind's icon, name and colour; one this version doesn't know is a
 *  plain message. */
export function kindInfo(kind: string) {
  return KINDS[knownKind(kind)];
}

/** Editing text or in a dialog, Escape is theirs. */
const ESCAPE_ELSEWHERE = 'input, textarea, select, [contenteditable="true"], [role="dialog"], [role="alertdialog"], .guide-pane';

export function InboxCard() {
  const t = useT();
  const card = useInbox((s) => s.card);
  const item = useInbox((s) => (s.card ? (s.state?.items.find((i) => i.id === s.card?.id) ?? null) : null));
  const closeCard = useInbox((s) => s.closeCard);
  const openItem = useInbox((s) => s.openItem);
  // Not over the inbox itself, nor while a dialog holds the page.
  const onInbox = useApp((s) => s.page === "inbox");
  const held = usePageHeld();
  const box = useRef<HTMLDivElement>(null);
  const show = !!card && !!item && !onInbox;
  const windowShown = useApp((s) => s.windowShown);
  const seen = show && windowShown && !held ? card.id : null;

  // On screen, not just drawn in a window kept in the tray: it isn't owed
  // any more.
  useEffect(() => {
    if (seen) inboxCard(seen, false).catch(console.error);
  }, [seen]);

  useEffect(() => {
    if (!show || held) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const el = document.activeElement;
      const inCard = !!el && !!box.current?.contains(el);
      if (!inCard && el instanceof Element && el.closest(ESCAPE_ELSEWHERE)) return;
      e.preventDefault();
      // Pressed elsewhere it may be meant for something else: a question on
      // the card isn't answered by it.
      closeCard(!inCard);
      if (inCard) focusFallback();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [show, held, closeCard]);

  const reply = item ? knownKind(item.kind) === "reply" : false;
  const Icon = item ? kindInfo(item.kind).icon : Mail;
  return (
    <AnimatePresence>
      {show && item && (
        <motion.div
          ref={box}
          key="inbox-card"
          initial={{ opacity: 0, y: -8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          className="card pointer-events-auto flex flex-col gap-2.5 p-4 shadow-xl"
          role="status"
          data-inbox-card={knownKind(item.kind)}
        >
          <div className="flex items-start gap-2.5">
            <Icon size={17} className={`mt-0.5 shrink-0 ${item.kind === "alert" ? "text-warn" : "text-signal"}`} aria-hidden />
            <span className="flex-1 text-[14px] font-semibold">{t(reply ? "replies.card.title" : "inbox.card.title")}</span>
          </div>
          <p className="line-clamp-3 text-[13px] text-ink-2 [overflow-wrap:anywhere]" data-inbox-card-title>
            {reply ? t("replies.card.body") : item.title}
          </p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary" onClick={() => openItem(item.id)} data-inbox-card-show>
              {t(reply ? "replies.card.show" : "inbox.card.show")}
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                closeCard();
                focusFallback();
              }}
              data-inbox-card-close
            >
              {t("inbox.card.close")}
            </button>
          </div>
          <NoticeQuestion item={item} className="-mx-4 mt-1 -mb-4 rounded-b-[7px] border-t border-line p-4 pt-3.5" />
        </motion.div>
      )}
    </AnimatePresence>
  );
}
