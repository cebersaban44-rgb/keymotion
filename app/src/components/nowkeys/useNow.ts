// What the "On the keyboard now" view says: one sentence about who lights
// the keys, what came just before and who comes next. The menu's summary,
// the panel and the pages' notes all read it from here, so they agree.

import { Eye, Gamepad2, Keyboard, KeyboardOff, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { LightLayer } from "../../bindings/LightLayer";
import type { OnKeys } from "../../bindings/OnKeys";
import type { RecentLight } from "../../bindings/RecentLight";
import { isFamily } from "../../lib/aaGuideRules";
import { agentName } from "../../lib/agents";
import { hhmm, useCalendar } from "../../lib/calendar";
import { waveShows } from "../../lib/differences";
import { featureReason, lacksLive } from "../../lib/features";
import { intlTag, listOf, useT, type Locale, type MessageKey, type Translate } from "../../lib/i18n";
import { singleKey } from "../../lib/keyRows";
import { useOnKeys } from "../../lib/onKeys";
import { aboutNow, agentAbout, change, fresh, FRESH_MS, isWhole, movedAbove, seconds, showing, signalsOf } from "../../lib/onKeysRules";
import { useNowPanel } from "../../lib/nowPanel";
import { useMusic } from "../../lib/music";
import { fmtClock, remainingNow, usePomodoro } from "../../lib/pomodoro";
import { useReminders } from "../../lib/reminders";
import { useUnknownOnCable } from "../../lib/report";
import { useActiveKeyboard, useApp, type PageId } from "../../lib/store";
import { LIGHTS, useLightSwitches } from "./lights";

/** Music mode stays on the keys in silence too (its "When it's quiet"). */
export const useMusicKeepsKeys = () => useMusic((s) => !!s.state && s.state.settings.silence !== "saved");

/** Why no light of a feature can show on this keyboard now. */
export type Away = "none" | "unknown" | "cable" | "lacks" | "locked" | null;

export function useAway(): Away {
  const kb = useActiveKeyboard();
  // One Keymotion can't drive yet is plugged in all the same.
  const unknown = useUnknownOnCable();
  if (!kb) return unknown ? "unknown" : "none";
  if (kb.connection !== "usb") return "cable";
  if (!kb.hasCommandChannel) return "locked";
  if (lacksLive(kb) && !isFamily(kb.modelId)) return "lacks";
  return featureReason(kb, "gauges") ? "locked" : null;
}

/** What the "Turn off" button of the sentence does. */
export type Off = "music" | "gauges" | "game" | "profile" | "timer" | "preview";

export interface Said {
  name: string;
  /** The menu's second line. */
  sub: string;
  /** The sentence; `<b>` marks what is stressed (Said.tsx). */
  say: string;
  more: string | null;
  icon: LucideIcon;
  color: string | null;
  /** `lit`: a feature lights the keys; `own`: the keyboard's own light. */
  look: "lit" | "own" | "dark";
  off: Off | null;
  page: { id: PageId; name: string };
  /** The page of the light on a few keys over it. */
  also?: { id: PageId; name: string } | null;
}

export interface NextRow {
  key: string;
  light: LightLayer | null;
  when: string;
  what: string;
  why: string;
  warn: boolean;
  /** The order that brings it to the front. */
  front: LightLayer[] | null;
}

export interface PastRow {
  key: string;
  light: LightLayer;
  time: string;
  /** "Reminder: “Drink water”". */
  what: string;
  /** "Reminder", for the menu. */
  short: string;
  how: string;
  missed: boolean;
  front: LightLayer[] | null;
}

/** Reminders due later than this aren't "next". */
const SOON_MS = 12 * 3600_000;

const AGENT_SAYS: Record<string, MessageKey> = {
  done: "now.agent.done",
  attention: "now.agent.attention",
  error: "now.agent.error",
  busy: "now.agent.busy",
};

function agentSays(about: string | null, t: Translate): { agent: string; what: string; kind: string } {
  const a = agentAbout(about);
  return {
    agent: a?.agent ? agentName(a.agent, t) : t("now.one.agent"),
    what: t(AGENT_SAYS[a?.kind ?? ""] ?? "now.agent.info"),
    kind: a?.kind ?? "",
  };
}

/** "5 seconds", "2 minutes". */
function lasted(s: number, locale: Locale): string {
  const [n, unit] = s < 90 ? [s, "second"] : [Math.round(s / 60), "minute"];
  return new Intl.NumberFormat(intlTag(locale), { style: "unit", unit, unitDisplay: "long" }).format(n);
}

export const nameOf = (l: LightLayer, t: Translate) => t(LIGHTS[l].name);
export const namesOf = (list: readonly LightLayer[], t: Translate) => listOf(list.map((l) => nameOf(l, t)));
/** One after another, without "and": a name may have one ("Volume and
 *  microphone"). */
export const row = (names: string[], t: Translate) => names.join(t("now.comma"));
/** Sentences one after another: Chinese puts no space between them. */
export const sentences = (list: (string | null)[], locale: Locale) => list.filter(Boolean).join(locale === "zh-CN" ? "" : " ");
/** At most two by name, the rest as a number. */
export const shortNamesOf = (list: readonly LightLayer[], t: Translate) =>
  list.length > 3 ? t("now.names.more", { a: namesOf(list.slice(0, 1), t), b: namesOf(list.slice(1, 2), t), count: list.length - 2 }) : row(list.map((l) => nameOf(l, t)), t);

/** One word for why a light is on. */
function reason(light: LightLayer, about: string | null, t: Translate): string {
  switch (light) {
    case "nudges":
    case "reminders":
      return about ? t("now.quoted", { text: about }) : t(light === "nudges" ? "now.one.nudges" : "now.one.reminders");
    case "alerts":
      return t("now.idle.alerts");
    case "agent":
      return agentSays(about, t).what;
    case "timer":
      return t("overview.on");
    case "game":
      return about ? t("now.sub.game", { game: about }) : t("overview.on");
    case "music":
      return t("now.sub.music");
    case "gauges":
      return t("now.sub.gauges");
    case "profile":
      return about ? t("now.sub.profile", { program: about }) : t("overview.on");
  }
}

const ENDS: Record<LightLayer, MessageKey> = {
  nudges: "now.ends.light",
  reminders: "now.ends.light",
  alerts: "now.ends.light",
  agent: "now.ends.light",
  timer: "now.ends.timer",
  game: "now.ends.game",
  music: "now.ends.music",
  gauges: "now.ends.gauges",
  profile: "now.ends.profile",
};

export interface Now {
  state: OnKeys;
  away: Away;
  /** The light that fills the keyboard, when one does and the keyboard can
   *  show it. */
  main: LightLayer | null;
  over: LightLayer[];
  /** On, with nothing on that they could show over (on_keys.rs
   *  `HiddenBy::Alone`). */
  alone: LightLayer[];
  stop: "preview" | "game" | null;
  said: Said;
  /** What lit up a moment ago and wasn't looked at yet, newest first. */
  past: PastRow[];
  /** The other signals of today. */
  log: PastRow[];
  next: NextRow[];
}

/** `ticking`: the focus timer's time counts down in the sentence. */
export function useNow(ticking = false): Now | null {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const state = useOnKeys((s) => s.state);
  const seenMs = useNowPanel((s) => s.seenMs);
  const away = useAway();
  // A reminder that comes now lights no key: nothing is on to show it over,
  // and it isn't let come by itself, or not any more today.
  const kb = useActiveKeyboard();
  const unlit = !!kb && !away && !waveShows(kb);
  const timer = usePomodoro((s) => s.state);
  const reminders = useReminders((s) => s.state);
  const switches = useLightSwitches();
  // The key a meeting blinks on, as it is named on this keyboard.
  const blinking = useCalendar((s) => s.state?.settings.reminderKey);
  const label = useApp((s) => {
    return singleKey(s.keyboards.find((k) => k.connection === "usb")?.geometry, blinking)?.label || null;
  });
  const sound = useMusic((s) => s.state === null || s.state.status === "playing");
  const keepsKeys = useMusicKeepsKeys();
  const anyOn = Object.entries(switches).some(([l, s]) => l !== "timer" && s.on);
  const [clock, setClock] = useState(() => Date.now());

  // "Just now" ends by itself, and a new light starts it again. (`clock`
  // must stay out of the dependencies: it would set itself off.)
  useEffect(() => {
    let id: number | undefined;
    const look = () => {
      const now = Date.now();
      setClock(now);
      const ends = fresh(state?.recent ?? [], now, seenMs).map((r) => r.untilMs! + FRESH_MS - now);
      if (ends.length) id = window.setTimeout(look, Math.min(...ends) + 50);
    };
    look();
    return () => window.clearTimeout(id);
  }, [state, seenMs]);

  const timed = !!state && showing(state).main === "timer";
  const counts = ticking && timed && timer?.status === "running";
  const [, tick] = useState(0);
  useEffect(() => {
    if (!counts) return;
    const id = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(id);
  }, [counts]);
  // Changes every second, but only while the sentence says it.
  const left = timed && timer ? fmtClock(remainingNow(timer)) : "";
  const phase = timer?.phase;

  return useMemo(() => {
    if (!state) return null;
    const shown = showing(state);
    const main = away || shown.stop ? null : shown.main;
    // In a game the keyboard is left alone for, meetings and reminders may
    // still be let through: those are over the keyboard's own light.
    const over = away ? [] : shown.over;
    const stop = away ? null : shown.stop;
    const alone = away ? [] : state.lights.filter((l) => l.hidden?.by === "alone").map((l) => l.light);
    // Nothing waits for a cable that is in already, and what needs another
    // light isn't next when this one ends.
    const waiting = away === "lacks" ? [] : away ? state.lights.map((l) => l.light) : shown.waiting.filter((l) => !alone.includes(l));
    const about = (l: LightLayer) => aboutNow(state.recent, l);
    // With "Dim color" or "Dark" for silence, the music keeps the keys.
    const endOf = (l: LightLayer): MessageKey => (l === "music" && keepsKeys ? "now.ends.music.off" : ENDS[l]);
    const own = t("now.own");

    // The colour calibration in Settings previews too.
    const calibrating = state.preview === "calibration";

    let said: Said;
    const page = (id: PageId, name: MessageKey) => ({ id, name: t(name) });
    if (away === "none")
      said = { name: t("now.none.name"), sub: t("now.none.sub"), say: t("now.none.say"), more: t("now.none.more"), icon: KeyboardOff, color: null, look: "dark", off: null, page: page("connection", "nav.connection") };
    else if (away === "unknown")
      said = { name: t("now.none.name"), sub: t("unsupported.tray"), say: t("now.unknown.say"), more: t("now.unknown.more"), icon: KeyboardOff, color: null, look: "dark", off: null, page: page("overview", "nav.overview") };
    else if (away === "cable")
      said = { name: own, sub: t("now.cable.sub"), say: t("now.cable.say"), more: t("now.cable.more"), icon: Keyboard, color: null, look: "own", off: null, page: page("connection", "nav.connection") };
    else if (away === "lacks")
      said = { name: own, sub: t("now.own.sub"), say: t("now.own.say"), more: t("now.lacks.more"), icon: Keyboard, color: null, look: "own", off: null, page: page("connection", "nav.connection") };
    else if (away)
      said = { name: own, sub: t("now.own.sub"), say: t("now.own.say"), more: t("now.locked.more"), icon: Keyboard, color: null, look: "own", off: null, page: page("overview", "nav.overview") };
    else if (stop === "preview")
      said = { name: t("now.preview.name"), sub: t("now.preview.sub"), say: t("now.preview.say"), more: t("now.preview.more"), icon: Eye, color: "#e79bff", look: "lit", off: calibrating ? null : "preview", page: calibrating ? page("settings", "nav.settings") : page("lighting", "nav.lighting") };
    else if (stop === "game")
      said = { name: own, sub: t("now.quiet.sub"), say: t("now.quiet.say"), more: t("now.quiet.more"), icon: Gamepad2, color: null, look: "own", off: null, page: page("games", "nav.games") };
    else if (!main)
      said = { name: own, sub: t("now.own.sub"), say: t("now.own.say"), more: over.length ? null : alone.length ? t("now.alone", { names: shortNamesOf(alone, t) }) : t(anyOn ? "now.own.idle" : "now.own.off"), icon: Keyboard, color: null, look: "own", off: null, page: page("lighting", "nav.lighting") };
    else {
      const what = about(main);
      const agent = main === "agent" ? agentSays(what, t) : null;
      const say = {
        nudges: () => (what ? t("now.say.nudges", { title: what }) : t("now.say.nudges.none")),
        reminders: () => t("now.say.reminders", { title: what ?? t("now.one.reminders") }),
        alerts: () => t("now.say.alerts"),
        agent: () => t("now.say.agent", { agent: agent!.agent, what: agent!.what }),
        timer: () => t("now.say.timer", { time: left }),
        game: () => (what ? t("now.say.game", { game: what }) : t("now.say.game.none")),
        music: () => t(sound ? "now.say.music" : "now.say.music.quiet"),
        gauges: () => t("now.say.gauges"),
        profile: () => (what ? t("now.say.profile", { program: what }) : t("now.say.profile.none")),
      }[main]();
      const info = LIGHTS[main];
      said = {
        name: main === "nudges" ? t("now.one.nudges") : agent ? agent.agent : nameOf(main, t),
        sub: main === "timer" ? t(phase === "focus" ? "pomo.phase.focus" : "pomo.phase.break") : main === "music" && !sound ? t("now.sub.music.quiet") : reason(main, what, t),
        say,
        more: main === "gauges" ? t("now.more.gauges") : main === "nudges" ? t("now.more.brief") : null,
        icon: info.icon,
        color: info.color,
        look: "lit",
        off: main === "music" || main === "gauges" || main === "game" || main === "profile" || main === "timer" ? main : null,
        page: { id: info.page, name: main === "profile" ? t("nav.profiles") : nameOf(main, t) },
      };
    }
    // The lights on a few keys join the same answer.
    if (over.length) {
      const list = row(
        over.map((l) => {
          const title = l === "nudges" || l === "reminders" ? about(l) : null;
          const name = l === "reminders" && label ? t("now.onKey", { name: nameOf(l, t), key: label }) : nameOf(l, t);
          return title ? t("now.with", { name, title: t("now.quoted", { text: title }) }) : name;
        }),
        t,
      );
      const first = over[0];
      const also = first ? { id: LIGHTS[first].page, name: first === "alerts" ? t("nav.gauges") : nameOf(first, t) } : null;
      // Without a light of the whole keyboard under them, the other keys go
      // dark meanwhile: the saved light isn't seen either.
      if (first && !main) {
        const names = row(over.map((l) => nameOf(l, t)), t);
        said = { name: names, sub: said.sub, say: t("now.say.few", { names: list }), more: null, icon: LIGHTS[first].icon, color: LIGHTS[first].color, look: "lit", off: null, page: { id: LIGHTS[first].page, name: first === "alerts" ? t("nav.gauges") : nameOf(first, t) } };
      }
      said = { ...said, also: also && also.id !== said.page.id ? also : null, sub: !main && first && over.length === 1 ? reason(first, about(first), t) : over.length === 1 && over[0] === "reminders" && label ? t("now.onKey", { name: nameOf("reminders", t), key: label }) : t("now.few.sub", { names: shortNamesOf(over, t) }), more: main ? sentences([t("now.few", { names: list }), said.more], locale) : t("now.say.few.more") };
    }

    const past = (r: RecentLight): PastRow => {
      const agent = r.light === "agent" ? agentSays(r.about, t) : null;
      const one = r.light === "agent" ? agent!.agent : t(r.light === "nudges" ? "now.one.nudges" : "now.one.reminders");
      const covered = !!r.missed && state.order.indexOf(r.light) > state.order.indexOf(r.missed);
      return {
        key: `${r.light}-${r.fromMs}`,
        light: r.light,
        time: hhmm(r.fromMs),
        short: one,
        what: agent ? t("now.log.agent", { agent: agent.agent, what: agent.what }) : r.about ? t("now.log.titled", { name: one, title: r.about }) : one,
        how: r.missed ? t("now.log.missed", { name: nameOf(r.missed, t) }) : t("now.log.shown", { time: lasted(seconds(r) ?? 1, locale) }),
        missed: !!r.missed,
        front: covered ? movedAbove(state.order, r.light, r.missed!) : null,
      };
    };
    const just = fresh(state.recent, clock, seenMs);
    const today = new Date(clock).toDateString();
    const log = signalsOf(state.recent).filter((r) => r.untilMs !== null && !just.includes(r) && new Date(r.fromMs).toDateString() === today);

    // Who comes next, each tied to the end of the one before.
    const next: NextRow[] = [];
    let when: MessageKey = away ? "now.ends.cable" : stop === "preview" ? "now.ends.preview" : stop === "game" ? "now.ends.game" : main ? endOf(main) : "now.last";
    const lasting = !!main && isWhole(main);
    const covers: LightLayer[] = lasting ? [main] : [];
    const due = reminders?.settings.enabled && !reminders.away
      ? reminders.reminders.filter((r) => r.nextMs !== null && r.nextMs > clock && r.nextMs - clock < SOON_MS).sort((a, b) => a.nextMs! - b.nextMs!)[0]
      : undefined;
    // After a light of a few seconds comes the one below it, then the time.
    const lastingOne = [main, ...waiting].find((l) => l && isWhole(l)) ?? null;
    let soon: NextRow | null = null;
    if (due && !away && !stop && main !== "nudges") {
      const place = state.order.indexOf("nudges");
      const by = [main, ...waiting].filter((l): l is LightLayer => !!l && isWhole(l) && state.order.indexOf(l) < place);
      soon = {
        key: "soon",
        light: "nudges",
        when: t("now.at", { time: hhmm(due.nextMs!) }),
        what: t("now.log.titled", { name: t("now.one.nudges"), title: due.reminder.title }),
        why: by.length
          ? t("now.soon.hidden", { names: namesOf(by, t) })
          : unlit
            ? t("now.st.alone")
            : t("now.soon.why", { name: lastingOne ? nameOf(lastingOne, t) : own }),
        warn: by.length > 0 || unlit,
        front: by[0] ? movedAbove(state.order, "nudges", by[0]) : null,
      };
    }
    const putSoon = () => {
      if (soon) next.push(soon);
      soon = null;
    };
    if (lasting || !lastingOne) putSoon();
    for (const l of waiting) {
      next.push({
        key: l,
        light: l,
        when: t(when),
        what: nameOf(l, t),
        why: covers.length ? t("now.behind", { names: namesOf(covers, t) }) : main ? t("now.waits") : reason(l, about(l), t),
        warn: false,
        front: covers[0] ? movedAbove(state.order, l, covers[0]) : null,
      });
      if (isWhole(l)) {
        when = endOf(l);
        if (covers.length || main) covers.push(l);
        putSoon();
      }
    }
    if (said.look !== "own" && away !== "none" && away !== "unknown")
      next.push({ key: "own", light: null, when: t("now.last"), what: own, why: t("now.last.why"), warn: false, front: null });

    return { state, away, main, over, alone, stop, said, past: just.map(past), log: log.map(past), next };
  }, [state, away, unlit, phase, left, sound, keepsKeys, label, reminders, anyOn, clock, seenMs, t, locale]);
}

/** The lights of the whole keyboard that hide `light` now, for its page. */
export function useHiddenBy(light: LightLayer | undefined): LightLayer | null {
  const away = useAway();
  return useOnKeys((s) => {
    const by = away ? null : s.state?.lights.find((l) => l.light === light)?.hidden;
    return by?.by === "light" ? by.light : null;
  });
}


/** "while sound plays": when a light of the whole keyboard is on. `keepsKeys`:
 *  the music's own, in silence too. */
export const duringOf = (l: LightLayer, t: Translate, keepsKeys: boolean) =>
  t(l === "music" && keepsKeys ? "now.during.music.on" : isWhole(l) ? (`now.during.${l}` as MessageKey) : "now.ends.light");

/** What moving `light` does, in words; `start`: as a sentence of its own. */
export function moveText(
  light: LightLayer,
  before: readonly LightLayer[],
  after: readonly LightLayer[],
  on: (l: LightLayer) => boolean,
  words: { t: Translate; locale: Locale; keepsKeys: boolean; start?: boolean },
): string {
  const { t, locale, keepsKeys, start = true } = words;
  const c = change(before, after, light, on);
  if (!c) return t("now.fx.place", { name: nameOf(light, t), place: after.indexOf(light) + 1 });
  const during = listOf(c.by.map((l) => duringOf(l, t, keepsKeys)));
  const list = c.hidden.length ? c.hidden : c.seen;
  const text =
    list.length > 1
      ? t(c.hidden.length ? "now.fx.hides" : "now.fx.shows", { during, names: shortNamesOf(list, t) })
      : t(c.hidden.length ? "now.fx.hide" : "now.fx.show", { during, name: namesOf(list, t) });
  return start ? text.charAt(0).toLocaleUpperCase(locale) + text.slice(1) : text;
}
