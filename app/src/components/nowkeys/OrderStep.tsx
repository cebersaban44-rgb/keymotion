// The second step of "On the keyboard now": every feature that lights keys,
// the one that shows over the others on top. Each says what it does now or
// what keeps it away; it is switched on and off here, and moved by dragging,
// with the arrows on its handle, or with the buttons under it.

import { ArrowDown, ArrowUp, ArrowUpToLine, Eye, Gamepad2, GripVertical, Lock } from "lucide-react";
import { Reorder, useDragControls } from "motion/react";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { LightLayer } from "../../bindings/LightLayer";
import { hhmm } from "../../lib/calendar";
import { ruleLights } from "../../lib/differences";
import { listOf, useT, type MessageKey } from "../../lib/i18n";
import { hiddenDuring, isWhole, moved } from "../../lib/onKeysRules";
import { useNowPanel } from "../../lib/nowPanel";
import { usePomodoro } from "../../lib/pomodoro";
import { useReminders } from "../../lib/reminders";
import { useActiveKeyboard, useApp } from "../../lib/store";
import { Toggle } from "../controls";
import { LIGHTS, type LightSwitches } from "./lights";
import type { Doing } from "./NowPanel";
import { Cap, Thumb } from "./parts";
import { duringOf, nameOf, sentences, useMusicKeepsKeys, type Now } from "./useNow";

export interface Status {
  state: "lit" | "wait" | "off";
  text: string;
  warn?: boolean;
}

/** Who fills the keyboard with the lights in `order`, and who is on a few
 *  keys over it. */
function shownIn(now: Now, order: readonly LightLayer[]): { main: LightLayer | null; over: LightLayer[] } {
  if (now.away) return { main: null, over: [] };
  // Kept away by the preview or by a game: not in the running.
  const active = order.filter((l) => now.state.lights.some((x) => x.light === l && (!x.hidden || x.hidden.by === "light")));
  const at = active.findIndex((l) => now.state.lights.find((x) => x.light === l)!.full);
  return at < 0 ? { main: null, over: active } : { main: active[at] ?? null, over: active.slice(0, at) };
}

/** One line about a feature: its row here, and the row on its page. */
export function useStatus(now: Now | null, switches: LightSwitches, order: readonly LightLayer[]): (l: LightLayer) => Status {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const keepsKeys = useMusicKeepsKeys();
  const next = useReminders((s) => {
    const times = s.state?.reminders.map((r) => r.nextMs).filter((n): n is number => n !== null) ?? [];
    return times.length ? Math.min(...times) : null;
  });
  const few = ruleLights(useActiveKeyboard()) !== "always";
  return (l) => {
    if (!now) return { state: "wait", text: "" };
    const { main, over } = shownIn(now, order);
    const on = (x: LightLayer) => switches[x].on;
    if (l === "alerts" && !on("gauges")) return { state: "off", text: t("now.st.alertsOff") };
    if (l === "reminders" && !switches.reminders.set) return { state: "off", text: t("now.st.calendarNone") };
    if (main === l) return { state: "lit", text: t("now.st.now") };
    if (over.includes(l)) return { state: "lit", text: t("now.st.few") };
    const active = now.state.lights.some((x) => x.light === l);
    if (!on(l) && !active) return { state: "off", text: t("overview.off") };
    if (active) {
      if (now.away) return { state: "wait", text: t(now.away === "lacks" ? "lack.live.off" : "now.st.cable") };
      if (now.stop) return { state: "wait", text: t(now.stop === "preview" ? "now.st.preview" : "now.st.quiet") };
      if (now.alone.includes(l)) return { state: "wait", warn: true, text: t("now.st.alone") };
      return { state: "wait", text: main ? t("now.behind", { names: nameOf(main, t) }) : "" };
    }
    const by = hiddenDuring(order, l, on);
    if (by.length) {
      const text = t("now.st.hidden", { during: listOf(by.map((x) => duringOf(x, t, keepsKeys))) });
      return { state: "wait", warn: true, text: text.charAt(0).toLocaleUpperCase(locale) + text.slice(1) };
    }
    if (l === "profile" && few) return { state: "wait", text: t("now.st.alone") };
    if (l === "nudges" && next) return { state: "wait", text: t("now.idle.next", { time: hhmm(next) }) };
    return { state: "wait", text: t(`now.idle.${l}` as MessageKey) };
  };
}

export function OrderStep({ now, switches, doing }: { now: Now; switches: LightSwitches; doing: Doing }) {
  const t = useT();
  const kb = useActiveKeyboard();
  const geometry = kb?.geometry ?? null;
  const row = useNowPanel((s) => s.row);
  const setRow = useNowPanel((s) => s.setRow);
  // The order being dragged, or saved.
  const [draft, setDraft] = useState<LightLayer[] | null>(null);
  const [held, setHeld] = useState<LightLayer | null>(null);
  const order = draft ?? now.state.order;
  const latest = useRef(order);
  latest.current = order;
  const saving = useRef(0);
  // Several steps with the arrows are one move to undo.
  const run = useRef<{ light: LightLayer; from: LightLayer[]; to: string } | null>(null);
  const list = useRef<HTMLOListElement>(null);
  // What a row says is what is true until it is dropped; the message says
  // what the drop would do.
  const settled = held === null ? order : now.state.order;
  const status = useStatus(now, switches, settled);
  const { main, over } = shownIn(now, settled);
  // A light on a few keys leaves the others dark: the saved light isn't seen.
  const ownShows = !main && !over.length && now.stop !== "preview" && now.away !== "none" && now.away !== "unknown";

  const save = async (light: LightLayer, after: LightLayer[], before: LightLayer[], step = false) => {
    const from = step && run.current?.light === light && run.current.to === before.join() ? run.current.from : before;
    run.current = { light, from, to: after.join() };
    setDraft(after);
    latest.current = after;
    const n = ++saving.current;
    await doing.move(light, after, from.join() === now.state.order.join() ? undefined : from);
    if (saving.current === n) setDraft(null);
  };
  // Escape puts a held row back; the panel stays.
  const cancelled = useRef(false);
  const { say } = doing;
  useEffect(() => {
    if (held === null) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      cancelled.current = true;
      setHeld(null);
      setDraft(null);
      say(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [held, say]);

  const place = (light: LightLayer, to: number) => {
    const before = latest.current;
    const after = moved(before, light, to);
    if (after.join() !== before.join()) void save(light, after, before, true);
  };

  // The row asked for from a page, or the one that is lit, takes the focus.
  useEffect(() => {
    const light = row ?? main ?? order[0];
    const el = list.current?.querySelector<HTMLElement>(`[data-now-row="${light}"]`);
    el?.scrollIntoView({ block: "nearest" });
    el?.querySelector<HTMLElement>(row ? "[data-now-name]" : "[data-now-grip]")?.focus({ preventScroll: true });
    // Only as the step opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const covers = main && isWhole(main);
  return (
    <div className="now-body [scrollbar-gutter:stable]">
      <p className="px-4 pb-2 text-[13px] leading-[18px] text-ink-2">
        {t("now.order.intro")}
        {now.away && now.away !== "lacks" && ` ${t("now.order.cable")}`}
      </p>
      <div className="now-fixed is-top" data-lit={now.stop ? true : undefined} data-now-always={now.stop ?? ""}>
        <Lock size={16} strokeWidth={1.6} className="justify-self-center text-ink-3" aria-hidden />
        <Cap icon={now.stop === "game" ? Gamepad2 : Eye} look={now.stop === "preview" ? "lit" : now.stop ? "own" : "wait"} color="#e79bff" size="sm" />
        <span className="flex min-w-0 flex-col">
          <span className="text-[14px] leading-5">{t("now.order.always")}</span>
          <span className="text-[12px] leading-4 text-ink-2">
            {t(now.stop === "preview" ? "now.order.always.preview" : now.stop === "game" ? "now.order.always.quiet" : "now.order.always.body")}
          </span>
        </span>
      </div>
      {now.stop && <Cut>{t(now.stop === "game" ? "now.order.cut.quiet" : "now.order.cut.other")}</Cut>}
      <Reorder.Group ref={list} as="ol" axis="y" values={order} onReorder={(next) => !cancelled.current && setDraft(next as LightLayer[])} className="now-order" aria-label={t("now.order.list")}>
        {order.map((l, i) => (
          <Fragment key={l}>
            <OrderRow
              light={l}
              place={i}
              last={i === order.length - 1}
              status={status(l)}
              open={row === l && held === null}
              held={held === l}
              within={list}
              thumb={<Thumb light={l} geometry={geometry} state={status(l).state} />}
              control={<Control light={l} now={now} switches={switches} doing={doing} order={order} />}
              onOpen={() => setRow(row === l ? null : l)}
              onPlace={(to) => place(l, to)}
              onPage={() => doing.go(LIGHTS[l].page)}
              onDragStart={() => {
                cancelled.current = false;
                setHeld(l);
                setDraft([...order]);
              }}
              onDrag={() => {
                const before = now.state.order;
                if (cancelled.current) return;
                if (latest.current.join() !== before.join()) say({ text: t("now.fx.drop", { text: doing.effect(l, before, latest.current, false) }), tone: "hint" });
              }}
              onDragEnd={(y) => {
                setHeld(null);
                if (cancelled.current || !list.current) return;
                const before = now.state.order;
                // A quick throw ends before the list has caught up with it:
                // it goes where the pointer let go.
                const rows = [...list.current.querySelectorAll<HTMLElement>("[data-now-row]")].filter((r) => r.dataset.nowRow !== l);
                const above = rows.filter((r) => {
                  const box = r.getBoundingClientRect();
                  return box.top + box.height / 2 < y;
                });
                latest.current = moved(latest.current, l, above.length);
                if (latest.current.join() === before.join()) {
                  setDraft(null);
                  say(null);
                } else void save(l, latest.current, before);
              }}
            />
            {covers && main === l && <Cut as="li">{t("now.order.cut")}</Cut>}
          </Fragment>
        ))}
      </Reorder.Group>
      <div className="now-fixed is-bottom" data-lit={(ownShows && !now.stop) || undefined}>
        <Lock size={16} strokeWidth={1.6} className="justify-self-center text-ink-3" aria-hidden />
        <Thumb light="own" geometry={geometry} state={ownShows ? "lit" : "wait"} />
        <span className="flex min-w-0 flex-col">
          <span className="text-[14px] leading-5">{t("now.own")}</span>
          <span className="text-[12px] leading-4 text-ink-2">{t("now.order.own")}</span>
        </span>
      </div>
    </div>
  );
}

function Cut({ children, as: As = "p" }: { children: ReactNode; as?: "p" | "li" }) {
  return (
    <As className="now-cut" data-now-cut>
      {children}
    </As>
  );
}

function OrderRow({
  light,
  place,
  last,
  status,
  open,
  held,
  within,
  thumb,
  control,
  onOpen,
  onPlace,
  onPage,
  onDragStart,
  onDrag,
  onDragEnd,
}: {
  light: LightLayer;
  place: number;
  last: boolean;
  status: Status;
  open: boolean;
  held: boolean;
  /** The list it is dragged in. */
  within: RefObject<HTMLOListElement | null>;
  thumb: ReactNode;
  control: ReactNode;
  onOpen: () => void;
  onPlace: (to: number) => void;
  onPage: () => void;
  onDragStart: () => void;
  onDrag: () => void;
  /** `y`: where the pointer let go. */
  onDragEnd: (y: number) => void;
}) {
  const t = useT();
  const drag = useDragControls();
  const item = useRef<HTMLLIElement>(null);
  const name = nameOf(light, t);
  // Put back with Escape: it lets go of the pointer too.
  useEffect(() => {
    if (!held) drag.stop();
  }, [held, drag]);
  // The browser drops the focus of an element that changes place.
  const keep = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!keep.current) return;
    const el = item.current?.querySelector<HTMLElement>(keep.current);
    keep.current = null;
    el?.focus({ preventScroll: true });
    item.current?.scrollIntoView({ block: "nearest" });
  }, [place]);
  // Unfolded, all of it is in view, also where the panel opens on it (its
  // height settles after this).
  useEffect(() => {
    if (!open) return;
    const id = window.setTimeout(() => item.current?.scrollIntoView({ block: "nearest" }), 0);
    return () => window.clearTimeout(id);
  }, [open]);
  const step = (to: number, from: string) => {
    keep.current = from;
    onPlace(to);
  };
  const onKey = (e: KeyboardEvent) => {
    const to = { ArrowUp: place - 1, ArrowDown: place + 1, Home: 0, End: 99 }[e.key];
    if (to === undefined || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    if (to >= 0 && !(last && to > place)) step(to, "[data-now-grip]");
  };
  const button = (id: string, Icon: typeof ArrowUp, label: string, to: number, disabled: boolean) => (
    <button
      type="button"
      className="btn-subtle !min-h-8 !px-2 text-[13px]"
      aria-disabled={disabled}
      aria-label={`${name}: ${label}`}
      onClick={() => !disabled && step(to, `[data-now-move="${id}"]`)}
      data-now-move={id}
    >
      <Icon size={14} aria-hidden />
      {label}
    </button>
  );
  return (
    <Reorder.Item
      ref={item}
      value={light}
      dragListener={false}
      dragControls={drag}
      dragConstraints={within}
      dragElastic={0}
      layout="position"
      tabIndex={-1}
      onDragStart={onDragStart}
      onDrag={onDrag}
      onDragEnd={(_, info) => onDragEnd(info.point.y - window.scrollY)}
      className="now-item"
      data-now-row={light}
      data-state={status.state}
      data-held={held || undefined}
    >
      <div className="now-row">
        <button
          type="button"
          className="now-grip"
          aria-label={t("now.order.grip", { name, place: place + 1 })}
          title={t("now.order.hint")}
          onPointerDown={(e) => drag.start(e)}
          onKeyDown={onKey}
          onClick={onOpen}
          data-now-grip
        >
          <GripVertical size={16} strokeWidth={1.6} aria-hidden />
        </button>
        {thumb}
        <button type="button" className="now-name" onClick={onOpen} aria-expanded={open} data-now-name>
          <span className="nm">{name}</span>
          <span className={`st num ${status.warn ? "!text-warn" : ""}`}>{status.text}</span>
        </button>
        <span className="justify-self-end">{control}</span>
      </div>
      {open && (
        <div className="now-det">
          {t(`now.about.${light}` as MessageKey)}
          <div className="mt-1.5 -ml-2 flex flex-wrap gap-1 text-ink">
            {button("up", ArrowUp, t("now.move.up"), place - 1, place === 0)}
            {button("down", ArrowDown, t("now.move.down"), place + 1, last)}
            {button("top", ArrowUpToLine, t("now.move.top"), 0, place === 0)}
            <button type="button" className="btn-subtle !min-h-8 !px-2 text-[13px]" onClick={onPage}>
              {t("now.open", { name: light === "profile" ? t("nav.profiles") : light === "alerts" ? t("nav.gauges") : name })}
            </button>
          </div>
        </div>
      )}
    </Reorder.Item>
  );
}

/** The feature's switch, or what stands in its place. */
function Control({ light, now, switches, doing, order }: { light: LightLayer; now: Now; switches: LightSwitches; doing: Doing; order: readonly LightLayer[] }) {
  const t = useT();
  const running = usePomodoro((s) => !!s.state && s.state.status !== "idle");
  const locale = useApp((s) => s.locale);
  const { on, set } = switches[light];
  const name = nameOf(light, t);
  const small = "btn-secondary !min-h-8 !px-2.5 text-[13px]";
  if (light === "timer") {
    const control = usePomodoro.getState().control;
    return (
      <button type="button" className={small} onClick={() => void doing.act(() => control(running ? "stop" : "start"), t(running ? "now.fx.timerOff" : "now.fx.timerOn"))} aria-label={`${name}: ${t(running ? "pomo.stop" : "pomo.start")}`} data-now-timer>
        {t(running ? "pomo.stop" : "pomo.start")}
      </button>
    );
  }
  if (light === "alerts") return <span className="text-[12px] text-ink-2">{t(on ? "overview.on" : "overview.off")}</span>;
  if (!set)
    return (
      <button type="button" className={small} onClick={() => doing.go(LIGHTS[light].page)}>
        {t("calendar.add")}
      </button>
    );
  // The gauges light keys at once: whether they show now is worth a word.
  const { main } = shownIn(now, order);
  const under = light === "gauges" && !on && main && isWhole(main) && order.indexOf(main) < order.indexOf(light);
  const text = (v: boolean) => sentences([t(v ? "now.fx.on" : "now.fx.off", { name }), v && under ? t("now.fx.behind", { name: nameOf(main, t) }) : null], locale);
  return <Toggle checked={on} onChange={(v) => void doing.act(() => set(v), text(v), () => set(!v))} label={name} />;
}
