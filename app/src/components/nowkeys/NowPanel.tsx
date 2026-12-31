// "On the keyboard now": opens beside the menu, the page stays where it is.
// First the answer (just now, now, next), then the order with the features'
// switches. Closed with Escape, its button, or by going on elsewhere.

import { ArrowLeft, ChevronDown, ChevronRight, History, Keyboard, ListOrdered, RotateCcw, Undo2, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import type { LightLayer } from "../../bindings/LightLayer";
import { followAgents } from "../../lib/agents";
import { followAuto } from "../../lib/autoprofile";
import { usePageHeld } from "../../lib/focus";
import { useT } from "../../lib/i18n";
import { useLighting } from "../../lib/lighting";
import { useOnKeys } from "../../lib/onKeys";
import { useNowPanel } from "../../lib/nowPanel";
import { usePomodoro } from "../../lib/pomodoro";
import { useApp, type PageId } from "../../lib/store";
import { Toggle } from "../controls";
import { LIGHTS, useLightSwitches } from "./lights";
import { OrderStep } from "./OrderStep";
import { Cap, Said } from "./parts";
import { moveText, nameOf, useMusicKeepsKeys, useNow, type Now, type Off } from "./useNow";

interface Msg {
  text: string;
  tone?: "error" | "hint";
  undo?: () => Promise<unknown>;
}

export interface Doing {
  /** Do it, then say `text` with an Undo. */
  act: (run: () => Promise<unknown>, text: string, undo?: () => Promise<unknown>) => Promise<void>;
  /** Put the lights in this order, `light` being the one that moved. `from`:
   *  what Undo goes back to, when not the order now. */
  move: (light: LightLayer, order: LightLayer[], from?: LightLayer[]) => Promise<void>;
  /** What a move does, in words. */
  effect: (light: LightLayer, before: readonly LightLayer[], after: readonly LightLayer[], start?: boolean) => string;
  say: (msg: Msg | null) => void;
  go: (page: PageId) => void;
}

export function NowPanel({ collapsed }: { collapsed: boolean }) {
  const open = useNowPanel((s) => s.open);
  const close = useNowPanel((s) => s.close);
  // Another page was opened: the answer was for the one before.
  const page = useApp((s) => s.page);
  useEffect(() => () => close(), [page, close]);
  // A dialog takes the page away: this isn't left open behind it.
  const held = usePageHeld();
  useEffect(() => {
    if (held) close();
  }, [held, close]);
  return open && !held ? <Panel collapsed={collapsed} /> : null;
}

function Panel({ collapsed }: { collapsed: boolean }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const now = useNow(true);
  const view = useNowPanel((s) => s.view);
  const show = useNowPanel((s) => s.show);
  const showOrder = useNowPanel((s) => s.showOrder);
  const close = useNowPanel((s) => s.close);
  const setPage = useApp((s) => s.setPage);
  const switches = useLightSwitches();
  const setOrder = useOnKeys((s) => s.setOrder);
  const [msg, setMsg] = useState<Msg | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const place = usePlace(collapsed, view);
  const keepsKeys = useMusicKeepsKeys();

  // Their pages follow these; here their switches show too.
  useEffect(() => followAgents(), []);
  useEffect(() => followAuto(), []);

  const leave = () => {
    close();
    const back = opener.current?.isConnected ? opener.current : document.querySelector<HTMLElement>("[data-now-chip]");
    back?.focus({ preventScroll: true });
  };

  // Where the focus was as it opened: it goes back there.
  useLayoutEffect(() => {
    const el = document.activeElement;
    if (el instanceof HTMLElement && el !== document.body && !root.current?.contains(el)) opener.current = el;
  }, []);

  // Focus goes in as it opens, and to the step's start as the step changes.
  useLayoutEffect(() => {
    root.current?.querySelector<HTMLElement>("[data-now-start]")?.focus({ preventScroll: true });
    setMsg(null);
  }, [view]);

  // Going on elsewhere closes it; what was pressed still works.
  useEffect(() => {
    const outside = (e: Event) => {
      const el = e.target;
      if (el instanceof Element && !root.current?.contains(el) && !el.closest("[data-now-open]")) close();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
    };
  }, [close]);

  // A button that did its work may be gone: the focus stays in the panel.
  useEffect(() => {
    if (document.activeElement !== document.body) return;
    const at = (s: string) => root.current?.querySelector<HTMLElement>(s);
    (at("[data-now-start]") ?? at("[data-now-undo]") ?? at("[data-now-back]"))?.focus({ preventScroll: true });
  }, [msg, now]);

  // Escape closes it wherever the focus is (a click on its text takes it
  // away). A row held with the pointer comes first (OrderStep.tsx).
  const leaveRef = useRef(leave);
  leaveRef.current = leave;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      leaveRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  if (!now) return null;

  const on = (l: LightLayer) => switches[l].on;
  const doing: Doing = {
    say: setMsg,
    act: async (run, text, undo) => {
      // It may wait behind a screen upload.
      const late = window.setTimeout(() => setMsg({ text: t("now.busy"), tone: "hint" }), 2000);
      try {
        await run().finally(() => window.clearTimeout(late));
        setMsg({ text, undo });
      } catch (e) {
        console.error(e);
        setMsg({ text: t("now.fail"), tone: "error" });
      }
    },
    effect: (light, before, after, start) => moveText(light, before, after, on, { t, locale, keepsKeys, start }),
    move: (light, order, from = now.state.order) => {
      const back = now.state.defaultOrder && from === now.state.order ? null : from;
      return doing.act(() => setOrder(order), doing.effect(light, from, order), () => setOrder(back));
    },
    go: (page) => {
      close();
      setPage(page);
    },
  };

  const bar = msg ?? (view === "order" ? { text: t("now.order.hint"), tone: "hint" as const } : null);
  return (
    <div ref={root} className="now-panel" role="dialog" aria-labelledby="now-title" style={place} data-now-panel={view}>
      <header className={`flex min-h-12 shrink-0 items-center gap-1 py-2 pr-2 ${view === "order" ? "pl-2" : "pl-4"}`}>
        {view === "order" && (
          <button type="button" className="now-icon-btn" onClick={show} aria-label={t("now.back")} title={t("now.back")} data-now-back>
            <ArrowLeft size={16} aria-hidden />
          </button>
        )}
        <h2 id="now-title" className="min-w-0 flex-1 text-[14px] leading-5 font-semibold">
          {t(view === "order" ? "now.order.title" : "now.title")}
        </h2>
        {view === "order" && (
          <button
            type="button"
            className="btn-subtle !min-h-8 !px-2.5 text-[13px]"
            aria-disabled={now.state.defaultOrder}
            onClick={() => {
              if (now.state.defaultOrder) return;
              const before = now.state.order;
              void doing.act(() => setOrder(null), t("now.fx.reset"), () => setOrder(before));
            }}
            data-now-reset
          >
            <RotateCcw size={14} aria-hidden />
            {t("now.order.reset")}
          </button>
        )}
        <button type="button" className="now-icon-btn" onClick={leave} aria-label={t("now.close")} title={t("now.close")} data-now-close>
          <X size={16} aria-hidden />
        </button>
      </header>
      {view === "order" ? <OrderStep now={now} switches={switches} doing={doing} /> : <Answer now={now} doing={doing} collapsed={collapsed} toOrder={() => showOrder()} />}
      {/* Always there: a screen reader says what comes into it. */}
      <div className="now-msg" role="status" data-tone={bar?.tone} data-empty={!bar || undefined} data-now-msg>
        {bar && <span className="min-w-0 flex-1">{bar.text}</span>}
        {msg?.undo && (
          <button type="button" className="btn-secondary !min-h-8 !px-2.5 text-[13px]" onClick={() => void doing.act(msg.undo!, t("now.fx.undone"))} data-now-undo>
            <Undo2 size={14} aria-hidden />
            {t("now.undo")}
          </button>
        )}
      </div>
    </div>
  );
}

/** Level with the summary in the menu, or at the top when the window is low. */
function usePlace(collapsed: boolean, view: string) {
  const [top, setTop] = useState(8);
  useLayoutEffect(() => {
    const set = () => {
      const chip = document.querySelector(".now-chip");
      setTop(collapsed || window.innerHeight < 760 || !chip ? 8 : Math.max(8, chip.getBoundingClientRect().top));
    };
    set();
    window.addEventListener("resize", set);
    return () => window.removeEventListener("resize", set);
  }, [collapsed, view]);
  return { left: collapsed ? 64 : 304, top, maxHeight: `calc(100vh - ${top + 8}px)`, maxWidth: `calc(100vw - ${(collapsed ? 64 : 304) + 8}px)` };
}

// ---------------------------------------------------------------- answer

const MAX_PAST = 2;

function Answer({ now, doing, collapsed, toOrder }: { now: Now; doing: Doing; collapsed: boolean; toOrder: () => void }) {
  const t = useT();
  const mini = useNowPanel((s) => s.mini);
  const setMini = useNowPanel((s) => s.setMini);
  const [logOpen, setLogOpen] = useState(false);
  const { said } = now;
  // What a press meant may have just moved away from under the pointer: a
  // light came, or the press before this one changed it.
  const shape = `${said.name}|${now.past.length}|${now.next.map((n) => n.key).join()}`;
  const changed = useRef(0);
  useEffect(() => {
    changed.current = performance.now();
  }, [shape]);
  const meant = (e: MouseEvent, run: () => unknown) => {
    // A key press (detail 0) is always meant.
    if (e.detail > 1 || (e.detail === 1 && performance.now() - changed.current < 300)) return;
    void run();
  };
  // The oldest on top, as on every timeline.
  const past = now.past.slice(0, MAX_PAST).reverse();
  const log = [...now.past.slice(MAX_PAST), ...now.log];

  const off = (what: Off) => {
    if (what === "timer") return doing.act(() => usePomodoro.getState().control("stop"), t("now.fx.timerOff"));
    if (what === "preview") {
      const set = (on: boolean) => Promise.resolve(useLighting.getState().setLivePreview(on));
      return doing.act(() => set(false), t("now.fx.off", { name: t("now.preview.name") }), () => set(true));
    }
    return doing.act(() => switchOf(what)(false), t("now.fx.off", { name: nameOf(what, t) }), () => switchOf(what)(true));
  };
  const switches = useLightSwitches();
  const switchOf = (l: LightLayer) => switches[l].set ?? (() => Promise.resolve());

  return (
    <div className="now-body">
      <ol className="now-rail">
        {past.map((p) => (
          <li key={p.key} data-now-past={p.light} data-missed={p.missed || undefined}>
            <span className="k">
              <Cap icon={LIGHTS[p.light].icon} look="past" color={LIGHTS[p.light].color} />
            </span>
            <span className="min-w-0">
              <span className="when num">{t("now.past", { time: p.time })}</span>
              <span className="what font-semibold">{p.what}</span>
              <span className={`why ${p.missed ? "!text-warn" : ""}`}>{p.how}</span>
            </span>
            <span className="self-center">
              {p.front ? (
                <button type="button" className="btn-secondary !min-h-8 !px-2.5 text-[13px]" onClick={(e) => meant(e, () => doing.move(p.light, p.front!))} aria-label={t("now.front.aria", { name: nameOf(p.light, t) })}>
                  {t("now.front")}
                </button>
              ) : (
                <button type="button" className="now-icon-btn" onClick={() => doing.go(LIGHTS[p.light].page)} aria-label={t("now.open", { name: nameOf(p.light, t) })} title={t("now.open", { name: nameOf(p.light, t) })}>
                  <ChevronRight size={16} aria-hidden />
                </button>
              )}
            </span>
          </li>
        ))}
        <li className="is-now" aria-current="true" data-now-said={now.main ?? now.stop ?? now.away ?? "own"}>
          <span className="k">
            <Cap icon={said.icon} look={said.look === "dark" ? "wait" : said.look} color={said.color} size="lg" />
          </span>
          <div className="min-w-0 outline-none" tabIndex={-1} data-now-start>
            <span className="when">{t("now.now")}</span>
            <p className="said">
              <Said text={said.say} />
            </p>
            {said.more && <p className="why mt-1 !text-[13px] !leading-[18px]">{said.more}</p>}
            <div className="mt-3 flex flex-wrap gap-1.5">
              {said.off && (
                <button key={said.off} type="button" className="btn-secondary !min-h-8 !px-2.5 text-[13px]" onClick={(e) => meant(e, () => off(said.off!))} data-now-off={said.off}>
                  {t(`now.off.${said.off}`)}
                </button>
              )}
              {[said.page, said.also].map(
                (p, i) =>
                  p && (
                    <button
                      key={p.id}
                      type="button"
                      className={`btn-subtle !min-h-8 !px-2.5 text-[13px] ${i === 0 && !said.off ? "-ml-2.5" : ""}`}
                      onClick={(e) => meant(e, () => doing.go(p.id))}
                      data-now-go={p.id}
                    >
                      {t("now.open", { name: p.name })}
                    </button>
                  ),
              )}
            </div>
          </div>
        </li>
        {now.next.map((n) => (
          <li key={n.key} data-now-next={n.key}>
            <span className="k">
              <Cap icon={n.light ? LIGHTS[n.light].icon : Keyboard} look="wait" />
            </span>
            <span className="min-w-0">
              <span className="when num">{n.when}</span>
              <span className="what">{n.what}</span>
              <span className={`why ${n.warn ? "!text-warn" : ""}`}>{n.why}</span>
            </span>
            <span className="self-center">
              {n.front && n.light && (
                <button
                  type="button"
                  className="btn-secondary !min-h-8 !px-2.5 text-[13px]"
                  onClick={(e) => meant(e, () => doing.move(n.light!, n.front!))}
                  aria-label={t("now.front.aria", { name: nameOf(n.light, t) })}
                  data-now-front={n.light}
                >
                  {t("now.front")}
                </button>
              )}
            </span>
          </li>
        ))}
      </ol>
      <div className="border-t border-line p-1">
        <button type="button" className="now-more" onClick={toOrder} data-now-order>
          <ListOrdered size={16} strokeWidth={1.6} className="shrink-0 text-ink-2" aria-hidden />
          <span className="min-w-0 flex-1">{t("now.toOrder")}</span>
          <ChevronRight size={16} className="shrink-0 text-ink-2" aria-hidden />
        </button>
        {log.length > 0 && (
          <>
            <button type="button" className="now-more" onClick={() => setLogOpen(!logOpen)} aria-expanded={logOpen} data-now-log>
              <History size={16} strokeWidth={1.6} className="shrink-0 text-ink-2" aria-hidden />
              <span className="min-w-0 flex-1">{t("now.log")}</span>
              <span className="num text-[12px] text-ink-2">{log.length}</span>
              <ChevronDown size={16} className={`shrink-0 text-ink-2 ${logOpen ? "rotate-180" : ""}`} aria-hidden />
            </button>
            {logOpen && (
              <ul className="flex flex-col gap-2 pt-1 pr-3 pb-2 pl-[42px]">
                {log.map((p) => (
                  <li key={p.key} className="grid grid-cols-[44px_minmax(0,1fr)] gap-x-2 text-[13px] leading-[18px]">
                    <span className="num text-ink-2">{p.time}</span>
                    <span className="min-w-0">
                      <span className="block break-words">{p.what}</span>
                      <span className={`block text-[12px] leading-4 ${p.missed ? "text-warn" : "text-ink-2"}`}>{p.how}</span>
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
        <div className="now-more">
          <Keyboard size={16} strokeWidth={1.6} className="shrink-0 text-ink-2" aria-hidden />
          <span className="flex min-w-0 flex-1 flex-col">
            {t("now.mini")}
            {(collapsed || now.away) && <span className="text-[12px] leading-4 text-ink-2">{t(now.away ? "now.mini.cable" : "now.mini.wide")}</span>}
          </span>
          <Toggle checked={mini} onChange={setMini} label={t("now.mini")} />
        </div>
      </div>
    </div>
  );
}
