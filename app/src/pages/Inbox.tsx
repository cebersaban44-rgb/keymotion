// The inbox (plan "Gelen kutusu" §1), laid out like a mail program: the
// messages on the left (kind, title, date and a line of the text; unread
// ones in bold) under the filters All / Unread / Surveys / Replies, and the
// chosen message on the right: its kind and date, title, text, buttons, a
// survey's choices, a box to write back under a reply, and Mark as unread /
// Remove from inbox. It works
// without a keyboard.

import { ArrowUpRight, Inbox as InboxIcon } from "lucide-react";
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ErrorText } from "../components/ErrorText";
import { kindInfo } from "../components/InboxCard";
import { NoticeQuestion } from "../components/NoticeQuestion";
import { inlineError, unplacedError, type InlineError } from "../lib/errors";
import { focusWhenFree } from "../lib/focus";
import { clockTime, intlTag, listOf, shortDate, useT, type Locale, type MessageKey } from "../lib/i18n";
import type { InboxAnswer } from "../bindings/InboxAnswer";
import type { InboxItem } from "../bindings/InboxItem";
import type { InboxSurvey } from "../bindings/InboxSurvey";
import { actionOf, COMMENT_MAX, runAction, useInbox, WRITE_MAX, type ActionOutcome } from "../lib/inbox";
import { filterItems, knownKind, paragraphs, previewLine, type InboxFilter } from "../lib/inboxRules";
import { inboxCard } from "../lib/ipc";
import { useApp } from "../lib/store";

const FILTERS: { id: InboxFilter; label: MessageKey; empty: MessageKey }[] = [
  { id: "all", label: "inbox.filter.all", empty: "inbox.empty" },
  { id: "unread", label: "inbox.filter.unread", empty: "inbox.empty.unread" },
  { id: "surveys", label: "inbox.filter.surveys", empty: "inbox.empty.surveys" },
  { id: "replies", label: "inbox.filter.replies", empty: "inbox.empty.replies" },
];

/** The list's date: the time today, the day this year, else the date. */
function listDate(ms: number, locale: Locale): string {
  const d = new Date(ms);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return clockTime(ms, locale);
  if (d.getFullYear() === now.getFullYear()) return shortDate(ms, locale);
  return d.toLocaleDateString(intlTag(locale), { dateStyle: "medium" });
}

/** The message's date and time: "December 14, 2026, 10:00". */
function fullDate(ms: number, locale: Locale): string {
  const day = new Date(ms).toLocaleDateString(intlTag(locale), { day: "numeric", month: "long", year: "numeric" });
  return `${day}, ${clockTime(ms, locale)}`;
}

const itemSelector = (id: string) => `[data-inbox-item="${CSS.escape(id)}"]`;

export function Inbox() {
  const t = useT();
  const state = useInbox((s) => s.state);
  const failed = useInbox((s) => s.failed);
  const selected = useInbox((s) => s.selected);
  const load = useInbox((s) => s.load);
  const [filter, setFilter] = useState<InboxFilter>("all");
  // What a screen reader hears after Mark as unread or Remove.
  const [said, setSaid] = useState("");
  // Read once if nothing is yet: the store follows the backend afterwards.
  useEffect(() => {
    if (!useInbox.getState().state) load().catch(console.error);
  }, [load]);

  // A message opened from the card or a Windows notification shows whatever
  // the filter was.
  const opened = useInbox((s) => s.opened);
  useEffect(() => setFilter("all"), [opened]);

  const items = state ? filterItems(state.items, filter, selected) : [];
  const open = items.find((i) => i.id === selected) ?? null;
  const unread = state?.unread ?? 0;
  // With the list in front, no card or Windows notification needs to say
  // what is in it.
  useEffect(() => {
    const seen = () => {
      if (document.hasFocus()) inboxCard(null, true).catch(console.error);
    };
    seen();
    window.addEventListener("focus", seen);
    return () => window.removeEventListener("focus", seen);
  }, [unread]);
  const emptyText = FILTERS.find((f) => f.id === filter)?.empty ?? "inbox.empty";

  /** After Remove, focus goes to the next message in the list (or the one
   *  before, or the filters when none is left). */
  const removed = (id: string) => {
    setSaid(t("inbox.removed"));
    const i = items.findIndex((x) => x.id === id);
    const next = items[i + 1] ?? items[i - 1];
    focusWhenFree(document.querySelector<HTMLElement>(next ? itemSelector(next.id) : "[data-inbox-filter]"));
  };

  return (
    <div className="flex flex-col gap-5" data-inbox-page>
      <header>
        <h1 className="page-title">{t("nav.inbox")}</h1>
        <p className="page-desc">{t("inbox.desc")}</p>
      </header>

      <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("inbox.filter")}>
        {FILTERS.map((f) => {
          const on = f.id === filter;
          return (
            <button
              key={f.id}
              type="button"
              aria-pressed={on}
              onClick={() => setFilter(f.id)}
              className={`inline-flex h-8 items-center gap-1.5 rounded-full border px-3.5 text-[13px] transition-colors ${
                on ? "border-signal/60 bg-signal/15 text-ink" : "border-line-strong text-ink-2 hover:bg-[var(--subtle-hover)] hover:text-ink"
              }`}
              data-inbox-filter={f.id}
            >
              {t(f.label)}
              {f.id === "unread" && unread > 0 && <span className="num text-[12px] text-ink-3">{unread}</span>}
            </button>
          );
        })}
      </div>

      {failed && !state ? (
        <div className="card flex flex-wrap items-center gap-3 p-4" role="alert">
          <p className="flex-1 text-[14px] text-danger">{t("inbox.failed")}</p>
          <button type="button" className="btn-secondary" onClick={() => load().catch((e) => unplacedError(e, t))}>
            {t("inbox.retry")}
          </button>
        </div>
      ) : state ? (
        <div className="grid grid-cols-[minmax(0,1fr)] items-start gap-4 @min-[860px]:grid-cols-[minmax(280px,380px)_minmax(0,1fr)]">
          <MessageList items={items} empty={t(emptyText)} />
          {open ? (
            <MessageView key={open.id} item={open} onSay={setSaid} onRemoved={removed} />
          ) : items.length > 0 && (
            <div className="card hidden min-h-[240px] flex-col items-center justify-center gap-3 p-8 text-center @min-[860px]:flex" data-inbox-none>
              <InboxIcon size={28} strokeWidth={1.4} className="text-ink-3" aria-hidden />
              <p className="text-[14px] text-ink-2">{t("inbox.choose")}</p>
            </div>
          )}
        </div>
      ) : null}
      <p className="sr-only" role="status">
        {said}
      </p>
    </div>
  );
}

/** The messages, newest first: buttons in a list; Up and Down move between
 *  them, Enter opens one (focus goes to it). */
function MessageList({ items, empty }: { items: InboxItem[]; empty: string }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const selected = useInbox((s) => s.selected);
  const select = useInbox((s) => s.select);

  const onKey = (e: KeyboardEvent<HTMLUListElement>) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const buttons = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("[data-inbox-item]")];
    const i = buttons.findIndex((b) => b === document.activeElement);
    if (i < 0) return;
    e.preventDefault();
    const last = buttons.length - 1;
    const next = e.key === "Home" ? 0 : e.key === "End" ? last : Math.min(last, Math.max(0, i + (e.key === "ArrowDown" ? 1 : -1)));
    buttons[next]?.focus();
  };

  if (!items.length) {
    return (
      <div className="card p-6 text-[14px] text-ink-2" data-inbox-empty>
        {empty}
      </div>
    );
  }
  return (
    <ul className="card flex min-w-0 flex-col gap-0.5 p-1.5" aria-label={t("inbox.list")} onKeyDown={onKey}>
      {items.map((item) => {
        const info = kindInfo(item.kind);
        const Icon = info.icon;
        const on = item.id === selected;
        return (
          <li key={item.id}>
            <button
              type="button"
              aria-current={on ? "true" : undefined}
              onClick={() => select(item.id, true)}
              className={`relative flex w-full items-start gap-3 rounded-md py-2.5 pr-3 pl-3.5 text-left transition-colors ${
                on ? "bg-[var(--subtle-sel)]" : "hover:bg-[var(--subtle-hover)]"
              }`}
              data-inbox-item={item.id}
              data-unread={item.read ? undefined : ""}
            >
              {on && <span className="absolute top-3 bottom-3 left-0 w-[3px] rounded-sm bg-signal" aria-hidden />}
              <Icon size={16} strokeWidth={1.7} className={`mt-0.5 shrink-0 ${info.tone}`} aria-hidden />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="flex items-baseline gap-2">
                  {!item.read && <span className="sr-only">{t("inbox.unread")}, </span>}
                  <span className="sr-only">{t(info.name)}: </span>
                  <span className={`min-w-0 flex-1 truncate text-[14px] leading-5 [overflow-wrap:anywhere] ${item.read ? "" : "font-semibold"}`}>{item.title}</span>
                  <span className={`num shrink-0 text-[12px] ${item.read ? "text-ink-3" : "font-semibold text-ink-2"}`}>
                    {listDate(item.publishedMs, locale)}
                  </span>
                </span>
                <span className="flex items-center gap-2">
                  <span className="min-w-0 flex-1 truncate text-[12.5px] leading-[18px] text-ink-2 [overflow-wrap:anywhere]">{previewLine(item.body)}</span>
                  {!item.read && <span className="h-2 w-2 shrink-0 rounded-full bg-signal" aria-hidden />}
                </span>
                {item.asks && item.written.length === 0 && <span className="text-[12px] leading-[18px] font-medium text-signal">{t("inbox.reply.awaited")}</span>}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** The chosen message. */
function MessageView({ item, onSay, onRemoved }: { item: InboxItem; onSay: (text: string) => void; onRemoved: (id: string) => void }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const focusDetail = useInbox((s) => s.focusDetail);
  const mark = useInbox((s) => s.mark);
  const remove = useInbox((s) => s.remove);
  const heading = useRef<HTMLHeadingElement>(null);
  const [outcome, setOutcome] = useState<ActionOutcome>("done");
  const outcomeText = outcome === "guideNeedsCable" ? t("inbox.guide.cable") : outcome === "guideNotNeeded" ? t("inbox.guide.notNeeded") : "";
  const titleId = useId();

  // Chosen in the list or from the card: its heading takes the focus.
  useEffect(() => {
    if (!focusDetail) return;
    heading.current?.focus();
    useInbox.setState({ focusDetail: false });
  }, [focusDetail]);

  const kind = knownKind(item.kind);
  const info = kindInfo(kind);
  const Icon = info.icon;
  // A kind this version doesn't know: its title and text, no buttons.
  const plain = kind === "other";
  const actions = plain ? [] : item.actions.filter((a) => actionOf(a.do));

  return (
    <article
      className="card flex min-w-0 flex-col gap-4 p-6 @min-[860px]:sticky @min-[860px]:top-4"
      aria-labelledby={titleId}
      data-inbox-detail={item.id}
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12.5px] text-ink-2">
        <Icon size={15} strokeWidth={1.7} className={info.tone} aria-hidden />
        <span className="font-medium">{t(info.name)}</span>
        {item.important && kind !== "alert" && (
          <span className="rounded-sm border border-warn/50 px-1.5 text-[11.5px] leading-[18px] text-warn">{t("inbox.important")}</span>
        )}
        {item.asks && item.written.length === 0 && (
          <span className="rounded-sm border border-signal/60 px-1.5 text-[11.5px] leading-[18px] text-ink" data-inbox-awaited>
            {t("inbox.reply.awaited")}
          </span>
        )}
        <span aria-hidden>·</span>
        <time dateTime={new Date(item.publishedMs).toISOString()}>{fullDate(item.publishedMs, locale)}</time>
      </div>
      {/* A long word (an address, a model code) breaks rather than widening the page. */}
      <h2 id={titleId} ref={heading} tabIndex={-1} className="subtitle -mt-1 rounded-[2px] [overflow-wrap:anywhere] focus-visible:outline-offset-4">
        {item.title}
      </h2>
      <div className="flex max-w-[72ch] min-w-0 flex-col gap-3 text-[14px] leading-[22px] [overflow-wrap:anywhere]" data-inbox-body>
        {paragraphs(item.body).map((p, i) => (
          <p key={i} className="whitespace-pre-line">
            {p}
          </p>
        ))}
      </div>
      {actions.length > 0 && (
        <div className="flex flex-wrap gap-2">
          {actions.map((a, i) => {
            const link = actionOf(a.do)?.kind === "url";
            return (
              <button key={`${i}-${a.do}`} type="button" className={i === 0 ? "btn-primary" : "btn-secondary"} data-inbox-action={a.do} onClick={() => void runAction(item.id, a.do).then(setOutcome).catch((e) => unplacedError(e, t))}>
                {a.label}
                {link && <ArrowUpRight size={14} aria-hidden />}
              </button>
            );
          })}
        </div>
      )}
      <p className={outcomeText ? "text-[13px] text-ink-2" : "sr-only"} role="status">
        {outcomeText}
      </p>
      {item.survey && !plain && <Survey item={item} survey={item.survey} />}
      {kind === "reply" && <WriteBack item={item} />}
      <NoticeQuestion item={item} className="max-w-[72ch] rounded-md border border-signal/35 px-3.5 py-[13px]" />
      <div className="flex flex-wrap gap-x-5 gap-y-2 border-t border-line pt-3 text-[13px]">
        <button type="button" className="text-signal hover:underline" data-inbox-mark onClick={() => mark(item.id, !item.read).then(() => onSay(t(item.read ? "inbox.marked.unread" : "inbox.marked.read"))).catch((e) => unplacedError(e, t))}>
          {t(item.read ? "inbox.markUnread" : "inbox.markRead")}
        </button>
        <button type="button" className="text-signal hover:underline" title={t("inbox.remove.hint")} aria-describedby={`${titleId}-remove`} data-inbox-remove onClick={() => remove(item.id).then(() => onRemoved(item.id)).catch((e) => unplacedError(e, t))}>
          {t("inbox.remove")}
        </button>
        <span id={`${titleId}-remove`} className="sr-only">
          {t("inbox.remove.hint")}
        </span>
      </div>
    </article>
  );
}

/** What is typed but not sent, by message: opening another one keeps it. */
const unsent = new Map<string, string>();

/** Under a reply: what was written back to it, and a box to write more. It
 *  goes with the reply's report. */
function WriteBack({ item }: { item: InboxItem }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const write = useInbox((s) => s.write);
  const [text, setText] = useState(unsent.get(item.id) ?? "");
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const id = useId();

  const type = (value: string) => {
    setText(value);
    setSent(false);
    if (value) unsent.set(item.id, value);
    else unsent.delete(item.id);
  };
  const submit = () => {
    setSending(true);
    setSent(false);
    setError(null);
    write(item.id, text.trim()).then(
      () => {
        setSending(false);
        type("");
        setSent(true);
        focusWhenFree(box.current);
      },
      (e) => {
        setSending(false);
        setError(inlineError(e, t));
      },
    );
  };

  return (
    <section className="flex flex-col gap-3 rounded-lg border border-line bg-bg-raise p-4" aria-labelledby={`${id}-label`} data-inbox-write>
      {item.written.length > 0 && (
        <ul className="flex flex-col gap-3" data-inbox-written>
          {item.written.map((w, i) => (
            <li key={i} className="border-l-2 border-signal/50 pl-3 text-[13px]">
              <p className="text-[12px] text-ink-3">
                {t("inbox.reply.you")} · {fullDate(w.sentMs, locale)}
              </p>
              <p className="mt-0.5 whitespace-pre-line [overflow-wrap:anywhere]">{w.text}</p>
            </li>
          ))}
        </ul>
      )}
      <label className="flex flex-col gap-1.5 text-[13px]">
        <span className="flex items-baseline justify-between gap-3">
          <span id={`${id}-label`} className="font-semibold">
            {t("inbox.reply.label")}
          </span>
          <span className="num text-[12px] text-ink-3" aria-hidden>
            {text.length}/{WRITE_MAX}
          </span>
        </span>
        <textarea
          ref={box}
          className="min-h-[84px] w-full resize-y rounded-lg border border-line bg-surface px-3 py-2 text-[13px]"
          value={text}
          maxLength={WRITE_MAX}
          readOnly={sending}
          aria-describedby={`${id}-sends`}
          onChange={(e) => type(e.target.value)}
          data-inbox-write-text
        />
      </label>
      {error && (
        <p role="alert" className="text-[13px] text-danger">
          <ErrorText error={error} />
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <button type="button" className="btn-primary" onClick={submit} disabled={sending || !text.trim()} data-inbox-write-send>
          {t(sending ? "inbox.survey.sending" : "inbox.survey.send")}
        </button>
        <p role="status" className="text-[13px] text-ink-2" data-inbox-write-sent={sent ? "" : undefined}>
          {sent ? t("inbox.reply.sent") : ""}
        </p>
      </div>
      <p id={`${id}-sends`} className="text-[12px] text-ink-3">
        {t("inbox.reply.sends")}
      </p>
    </section>
  );
}

/** A survey: its question and choices (one, several or 1 to 5) and an
 *  optional comment; Send and Answer later. Once sent: what was sent, until
 *  when it can change, and Change answer. Closed: read-only. */
function Survey({ item, survey }: { item: InboxItem; survey: InboxSurvey }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const send = useInbox((s) => s.answer);
  const select = useInbox((s) => s.select);
  const answer = item.answer;
  const [editing, setEditing] = useState(!answer && !survey.closed);
  const [chosen, setChosen] = useState<string[]>(answer?.options ?? []);
  const [comment, setComment] = useState(answer?.comment ?? "");
  const [invalid, setInvalid] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  // The button pressed goes away: after Send or Cancel, Change answer
  // takes the focus; after Change answer, the choice does.
  const [focusChange, setFocusChange] = useState(0);
  const [focusChoice, setFocusChoice] = useState(0);
  const group = useRef<HTMLFieldSetElement>(null);
  const changeButton = useRef<HTMLButtonElement>(null);
  const closedNote = useRef<HTMLDivElement>(null);
  const wasClosed = useRef(survey.closed);
  const id = useId();

  // It closed while open here (Send found it closed): the note says so and
  // takes the focus, Send being gone.
  useEffect(() => {
    if (survey.closed && !wasClosed.current) closedNote.current?.focus();
    wasClosed.current = survey.closed;
  }, [survey.closed]);

  useEffect(() => {
    if (focusChange) changeButton.current?.focus();
  }, [focusChange]);
  useEffect(() => {
    if (!focusChoice) return;
    const inputs = group.current?.querySelectorAll<HTMLInputElement>("input");
    const list = inputs ? [...inputs] : [];
    (list.find((i) => i.checked) ?? list[0])?.focus();
  }, [focusChoice]);

  const options = survey.options.length
    ? survey.options
    : survey.kind === "scale"
      ? ["1", "2", "3", "4", "5"].map((n) => ({ id: n, label: n }))
      : [];
  const labelOf = (option: string) => options.find((o) => o.id === option)?.label ?? option;
  const answerText = (a: InboxAnswer) => listOf(a.options.map(labelOf), locale);
  const until = survey.closesMs
    ? new Date(survey.closesMs).toLocaleDateString(intlTag(locale), { day: "numeric", month: "long" })
    : null;
  const multi = survey.kind === "multi";
  const scale = survey.kind === "scale";
  const showSent = !!answer && !editing && !survey.closed;
  // What the choices show: the answer sent, unless it is being changed (a
  // choice not sent before the survey closed doesn't stay marked).
  const marked = survey.closed ? (answer?.options ?? []) : editing ? chosen : (answer?.options ?? chosen);

  const toggle = (option: string) => {
    setInvalid(false);
    setChosen((c) => (multi ? (c.includes(option) ? c.filter((x) => x !== option) : [...c, option]) : [option]));
  };
  const submit = () => {
    if (!chosen.length) {
      setInvalid(true);
      group.current?.querySelector<HTMLInputElement>("input")?.focus();
      return;
    }
    setSending(true);
    setError(null);
    const text = survey.comment ? comment.trim().slice(0, COMMENT_MAX) : "";
    send(item.id, chosen, text || null).then(
      () => {
        setSending(false);
        setEditing(false);
        setFocusChange((n) => n + 1);
      },
      (e) => {
        setSending(false);
        setError(inlineError(e, t));
      },
    );
  };
  // Answer later: the message closes, the survey waits in the list.
  const later = () => {
    const row = document.querySelector<HTMLElement>(itemSelector(item.id));
    select(null);
    focusWhenFree(row);
  };
  const cancel = () => {
    setEditing(false);
    setChosen(answer?.options ?? []);
    setComment(answer?.comment ?? "");
    setInvalid(false);
    setError(null);
    setFocusChange((n) => n + 1);
  };
  const change = () => {
    setEditing(true);
    setFocusChoice((n) => n + 1);
  };

  const state = survey.closed ? "closed" : showSent ? "answered" : "open";
  return (
    <section className="flex flex-col gap-3 rounded-lg border border-line bg-bg-raise p-4" data-inbox-survey={state}>
      <fieldset
        ref={group}
        disabled={!editing || survey.closed || sending}
        aria-describedby={invalid ? `${id}-err` : undefined}
        className="m-0 min-w-0 border-0 p-0"
      >
        <legend className="mb-2.5 p-0 text-[14px] font-semibold [overflow-wrap:anywhere]">{survey.question}</legend>
        <div className={scale ? "flex flex-wrap gap-2" : "flex flex-col gap-1.5"}>
          {options.map((o) => {
            const on = marked.includes(o.id);
            return (
              <label
                key={o.id}
                className={`flex items-center rounded-md border text-[13.5px] transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-signal/60 has-[:disabled]:cursor-default ${
                  scale ? "h-10 min-w-11 justify-center px-3" : "gap-3 px-3 py-2"
                } ${on ? "border-signal bg-surface" : "border-line has-[:enabled]:cursor-pointer has-[:enabled]:hover:bg-surface/60"} ${
                  !on && (survey.closed || !editing) ? "text-ink-2" : ""
                }`}
                data-inbox-option={o.id}
              >
                <input
                  type={multi ? "checkbox" : "radio"}
                  name={`${id}-choice`}
                  value={o.id}
                  checked={on}
                  onChange={() => toggle(o.id)}
                  className="sr-only"
                />
                {!scale && (
                  <span
                    aria-hidden
                    className={`flex h-4 w-4 shrink-0 items-center justify-center border-2 ${multi ? "rounded-[3px]" : "rounded-full"} ${
                      on ? "border-signal" : "border-ink-3"
                    }`}
                  >
                    {on && <span className={`h-2 w-2 bg-signal ${multi ? "rounded-[1px]" : "rounded-full"}`} />}
                  </span>
                )}
                <span className={scale ? "num" : "min-w-0 [overflow-wrap:anywhere]"}>{o.label}</span>
              </label>
            );
          })}
        </div>
      </fieldset>
      {invalid && (
        <p id={`${id}-err`} role="alert" className="text-[13px] text-danger" data-inbox-survey-invalid>
          {t("inbox.survey.choose")}
        </p>
      )}

      {survey.comment && editing && !survey.closed && (
        <label className="flex flex-col gap-1.5 text-[13px]">
          <span className="flex items-baseline justify-between gap-3">
            <span>{t("inbox.survey.comment")}</span>
            <span className="num text-[12px] text-ink-3" aria-hidden>
              {comment.length}/{COMMENT_MAX}
            </span>
          </span>
          <textarea
            className="min-h-[72px] w-full resize-y rounded-lg border border-line bg-bg-raise px-3 py-2 text-[13px]"
            value={comment}
            maxLength={COMMENT_MAX}
            disabled={sending}
            onChange={(e) => setComment(e.target.value)}
            data-inbox-comment
          />
        </label>
      )}

      {/* Said once the answer is sent. */}
      <div role="status" className={showSent ? "flex flex-col gap-1 text-[13px]" : "sr-only"} data-inbox-sent={showSent ? "" : undefined}>
        {showSent && answer && (
          <>
            <p>
              {t("inbox.survey.sent", { answer: answerText(answer) })}
              {until ? ` ${t("inbox.survey.until", { date: until })}` : ""}
            </p>
            {answer.comment && <p className="whitespace-pre-line text-ink-2 italic [overflow-wrap:anywhere]">{answer.comment}</p>}
          </>
        )}
      </div>

      {survey.closed && (
        <div ref={closedNote} tabIndex={-1} className="flex flex-col gap-1 text-[13px] outline-none" data-inbox-survey-closed>
          <p className="font-semibold text-ink-2">{t("inbox.survey.closed")}</p>
          {answer && <p className="text-ink-2">{t("inbox.survey.yours", { answer: answerText(answer) })}</p>}
        </div>
      )}

      {/* Closed meanwhile: the note above says it. */}
      {error && !survey.closed && (
        <p role="alert" className="text-[13px] text-danger">
          <ErrorText error={error} />
        </p>
      )}

      {editing && !survey.closed && (
        <>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary" onClick={submit} disabled={sending} data-inbox-send>
              {t(sending ? "inbox.survey.sending" : "inbox.survey.send")}
            </button>
            {answer ? (
              <button type="button" className="btn-secondary" onClick={cancel} disabled={sending}>
                {t("inbox.survey.cancel")}
              </button>
            ) : (
              <button type="button" className="btn-secondary" onClick={later} disabled={sending} data-inbox-later>
                {t("inbox.survey.later")}
              </button>
            )}
          </div>
          <p className="text-[12px] text-ink-3">{t("inbox.survey.sends")}</p>
        </>
      )}
      {showSent && (
        <div>
          <button ref={changeButton} type="button" className="btn-secondary" onClick={change} data-inbox-change>
            {t("inbox.survey.change")}
          </button>
        </div>
      )}
    </section>
  );
}
