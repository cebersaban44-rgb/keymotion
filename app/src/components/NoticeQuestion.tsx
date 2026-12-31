// The one-time question that goes with an announcement: should such
// messages come as Windows notifications too? On its corner card and, while
// it isn't answered, under the message itself. Two equal buttons; the
// answer is said in their place. Until then none come (messages/mod.rs
// `news_notice`), and Settings › Inbox changes the answer later.

import { AlertTriangle, CircleCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { InboxItem } from "../bindings/InboxItem";
import { inlineError, type InlineError } from "../lib/errors";
import { useT } from "../lib/i18n";
import { useInbox } from "../lib/inbox";
import { ErrorText } from "./ErrorText";

export function NoticeQuestion({ item, className }: { item: InboxItem; className: string }) {
  const t = useT();
  const answer = useInbox((s) => (s.noticeAnswer?.id === item.id ? s.noticeAnswer.on : null));
  const answerNotice = useInbox((s) => s.answerNotice);
  const [error, setError] = useState<InlineError | null>(null);
  const said = useRef<HTMLParagraphElement>(null);
  const pressed = useRef(false);

  // The buttons are gone: the focus goes to what took their place.
  useEffect(() => {
    if (answer === null || !pressed.current) return;
    pressed.current = false;
    said.current?.focus();
  }, [answer]);

  if (answer === null && !item.asksNotice) return null;

  const press = (on: boolean) => {
    pressed.current = true;
    setError(null);
    answerNotice(item.id, on).catch((e) => setError(inlineError(e, t)));
  };

  return (
    <div className={`flex flex-col gap-[11px] bg-signal/[0.07] ${className}`} data-notice-question={answer === null ? "open" : answer ? "yes" : "no"}>
      {answer === null ? (
        <>
          <p className="text-[13px] leading-[19px] text-balance">{t("news.ask.body")}</p>
          <div className="grid max-w-[340px] grid-cols-2 gap-2">
            <button type="button" className="btn-secondary h-auto min-h-8 py-1 whitespace-normal" onClick={() => press(true)} data-notice-yes>
              {t("news.ask.yes")}
            </button>
            <button type="button" className="btn-secondary h-auto min-h-8 py-1 whitespace-normal" onClick={() => press(false)} data-notice-no>
              {t("news.ask.no")}
            </button>
          </div>
        </>
      ) : (
        <p ref={said} tabIndex={-1} role="status" className="flex items-start gap-[9px] rounded-[2px] text-[13px] leading-[19px]" data-notice-said>
          <CircleCheck size={17} strokeWidth={1.7} className="mt-px shrink-0 text-ok" aria-hidden />
          <span>{t(answer ? "news.ask.done.yes" : "news.ask.done.no")}</span>
        </p>
      )}
      {error && (
        <p role="alert" className="flex items-start gap-2 text-[13px] text-danger">
          <AlertTriangle size={14} className="mt-0.5 shrink-0" />
          <ErrorText error={error} />
        </p>
      )}
    </div>
  );
}
