// The features that light keys, as the "On the keyboard now" view names
// them: name, icon, page, colour, and their switches (the same ones as on
// their pages).

import { AppWindow, AudioLines, BellRing, Bot, CalendarDays, Gamepad2, Gauge, Timer, Volume2, type LucideIcon } from "lucide-react";
import { useMemo } from "react";
import type { LightLayer } from "../../bindings/LightLayer";
import { useAgents } from "../../lib/agents";
import { useAuto } from "../../lib/autoprofile";
import { useCalendar } from "../../lib/calendar";
import { useGames } from "../../lib/games";
import { useGauges } from "../../lib/gauges";
import type { MessageKey } from "../../lib/i18n";
import { useMusic } from "../../lib/music";
import { usePomodoro } from "../../lib/pomodoro";
import { useReminders } from "../../lib/reminders";
import type { PageId } from "../../lib/store";

export interface LightInfo {
  name: MessageKey;
  icon: LucideIcon;
  page: PageId;
  color: string;
}

export const LIGHTS: Record<LightLayer, LightInfo> = {
  nudges: { name: "nav.reminders", icon: BellRing, page: "reminders", color: "#4aa8ff" },
  reminders: { name: "nav.calendar", icon: CalendarDays, page: "calendar", color: "#ffc04d" },
  alerts: { name: "gauges.layer.alerts", icon: Volume2, page: "gauges", color: "#f1efe9" },
  agent: { name: "nav.agents", icon: Bot, page: "agents", color: "#b39bff" },
  timer: { name: "nav.focus", icon: Timer, page: "focus", color: "#ff8f5a" },
  game: { name: "nav.games", icon: Gamepad2, page: "games", color: "#ff7373" },
  music: { name: "nav.music", icon: AudioLines, page: "music", color: "#ff86b4" },
  gauges: { name: "nav.gauges", icon: Gauge, page: "gauges", color: "#6fdc97" },
  profile: { name: "now.light.profile", icon: AppWindow, page: "profiles", color: "#4fd0c8" },
};

/** The light a page is about. */
export const LIGHT_OF_PAGE: Partial<Record<PageId, LightLayer>> = {
  reminders: "nudges",
  calendar: "reminders",
  agents: "agent",
  focus: "timer",
  games: "game",
  music: "music",
  gauges: "gauges",
  profiles: "profile",
};

export interface LightSwitch {
  on: boolean;
  /** Not there: it has no switch of its own (the focus timer is started,
   *  the volume goes with the gauges), or nothing to switch yet. */
  set?: (on: boolean) => Promise<void>;
}

export type LightSwitches = Record<LightLayer, LightSwitch>;

export function useLightSwitches(): LightSwitches {
  const reminders = useReminders((s) => !!s.state?.settings.enabled);
  const calendar = useCalendar((s) => !!s.state?.settings.reminder);
  const calendars = useCalendar((s) => (s.state?.sources.length ?? 0) > 0);
  const gauges = useGauges((s) => !!s.state?.settings.enabled);
  const volume = useGauges((s) => !!s.state && (s.state.settings.volume || s.state.settings.mic));
  const agents = useAgents((s) => !!s.state?.settings.enabled);
  const timer = usePomodoro((s) => !!s.state?.settings.lights);
  const games = useGames((s) => !!s.state?.settings.enabled);
  const music = useMusic((s) => !!s.state?.settings.enabled);
  const auto = useAuto((s) => !!s.state?.settings.enabled);
  return useMemo(
    () => ({
      nudges: { on: reminders, set: (enabled) => useReminders.getState().configure({ enabled }) },
      reminders: {
        on: calendars && calendar,
        set: calendars ? (reminder) => useCalendar.getState().configure({ reminder }) : undefined,
      },
      alerts: { on: gauges && volume },
      agent: { on: agents, set: (enabled) => useAgents.getState().configure({ enabled }) },
      timer: { on: timer },
      game: { on: games, set: (enabled) => useGames.getState().configure({ enabled }) },
      music: { on: music, set: (enabled) => useMusic.getState().configure({ enabled }) },
      gauges: { on: gauges, set: (enabled) => useGauges.getState().configure({ enabled }) },
      profile: { on: auto, set: (enabled) => useAuto.getState().configure({ enabled }) },
    }),
    [reminders, calendar, calendars, gauges, volume, agents, timer, games, music, auto],
  );
}
