// Takvim (phase C, third source). The backend reads the calendars, decides
// when a meeting's card is due and blinks the reminder key
// (app/src-tauri/src/calendar.rs); the UI sets it up, shows the meetings
// ahead and draws the cards it asks for, which go through the live mode.
// The browser preview keeps a small copy of the card times for its fake
// meetings: keep the two in step.

import { create } from "zustand";
import type { CalendarCard } from "../bindings/CalendarCard";
import type { CalendarEvent } from "../bindings/CalendarEvent";
import type { CalendarProvider } from "../bindings/CalendarProvider";
import type { CalendarSettings } from "../bindings/CalendarSettings";
import type { CalendarState } from "../bindings/CalendarState";
import { clockTime, type MessageKey } from "./i18n";
import { inTauri, invoke, listen } from "./ipc";
import { mockLiveHold, mockReturnAfter, submitLive, useLive } from "./live";
import { useApp } from "./store";
import type { Prepared } from "./screenImport";

export const CALENDAR_SOURCE = "calendar";

export const DEFAULT_CALENDAR: CalendarSettings = {
  screen: true,
  leadMin: 10,
  until: "shortly",
  reminder: true,
  reminderKey: "esc",
};

export const LEAD_CHOICES = [5, 10, 15, 30] as const;

/** `host` is `domain` or one of its subdomains (not "evilgoogle.com"). */
const hostIs = (host: string, domain: string) => host === domain || host.endsWith(`.${domain}`);
const isGoogle = (host: string) => hostIs(host, "google.com");
// outlook.live.com, outlook.office.com, outlook.office365.com, outlook.com.
const isOutlook = (host: string) => ["outlook.com", "office.com", "office365.com", "live.com"].some((d) => hostIs(host, d));
const isApple = (host: string) => hostIs(host, "icloud.com");

/** Where a calendar comes from, by the host of its address. */
export function providerOf(url: string): CalendarProvider {
  const host = (url.trim().split("://")[1] ?? "").split(/[/?#]/)[0]!.toLowerCase();
  if (isGoogle(host)) return "google";
  if (isOutlook(host)) return "outlook";
  if (isApple(host)) return "apple";
  return "other";
}

/** The backend takes `https://` and `webcal://` addresses only. */
export function addressOk(url: string) {
  return /^(https|webcals?):\/\/[^\s/?#]+/i.test(url.trim());
}

/**
 * Links people paste by mistake: an event's link, the calendar's page, a
 * published calendar's web page. `blocks`: it can never work, so it is
 * not added; otherwise only a warning (owner's first try, 2026-11-11: an
 * event's "invite by link" address).
 */
export function linkProblem(url: string): { key: MessageKey; blocks: boolean } | null {
  let u: URL;
  try {
    u = new URL(url.trim().replace(/^webcals?:/i, "https:"));
  } catch {
    return null;
  }
  const host = u.hostname.toLowerCase();
  const path = u.pathname.toLowerCase();
  if (isGoogle(host)) {
    if (path.includes("/calendar/ical/")) {
      return path.includes("/public/") ? { key: "calendar.link.googlePublic", blocks: false } : null;
    }
    if (path.includes("/calendar/event") || u.searchParams.has("eid") || u.searchParams.get("action") === "TEMPLATE") {
      return { key: "calendar.link.googleEvent", blocks: true };
    }
    return { key: "calendar.link.googlePage", blocks: true };
  }
  if (isOutlook(host) && path.endsWith(".html")) return { key: "calendar.link.outlookHtml", blocks: true };
  if (isApple(host) && !path.includes("/published/")) return { key: "calendar.link.applePage", blocks: true };
  return null;
}

const rgb = (c: readonly number[]) => `rgb(${c[0]},${c[1]},${c[2]})`;
export const calendarColor = rgb;

/** "14:00", in the interface language (clockTime). */
export function hhmm(ms: number) {
  return clockTime(ms);
}

// ------------------------------------------------------------------ mock

const MIN = 60_000;
const SHORTLY = 5 * MIN;
const BRIDGE = 3 * MIN;

function mockEvents(source: string, color: [number, number, number]): CalendarEvent[] {
  // Round to the minute: a meeting soon, one later, one tomorrow, a whole day.
  const now = Math.floor(Date.now() / MIN) * MIN;
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  const ev = (title: string, location: string, start: number, len: number, allDay = false): CalendarEvent => ({
    title,
    location,
    startMs: start,
    endMs: start + len,
    allDay,
    color,
    source,
  });
  // Sample names in the interface language, so screenshots read naturally.
  const tr = useApp.getState().locale === "tr";
  return [
    ev(tr ? "Proje teslimi" : "Project deadline", "", day.getTime(), 24 * 60 * MIN, true),
    ev(tr ? "Günlük toplantı" : "Daily stand-up", "Meet", now + 3 * MIN, 15 * MIN),
    ev(tr ? "Tasarım incelemesi" : "Design review", tr ? "Toplantı odası 2" : "Meeting room 2", now + 120 * MIN, 60 * MIN),
    ev(tr ? "Birebir görüşme" : "One-to-one", tr ? "Ofis" : "Office", now + 22 * 60 * MIN, 30 * MIN),
  ];
}

/** The backend's `card_windows` and `showing`. */
function mockShowing(events: CalendarEvent[], s: CalendarSettings, now: number): CalendarEvent | null {
  const windows: [number, number, CalendarEvent][] = [];
  for (const e of events.filter((e) => !e.allDay).sort((a, b) => a.startMs - b.startMs)) {
    const to = s.until === "start" ? e.startMs : s.until === "shortly" ? e.startMs + SHORTLY : Math.max(e.endMs, e.startMs + SHORTLY);
    let from = e.startMs - s.leadMin * MIN;
    const prev = Math.max(...windows.map((w) => w[1]), -Infinity);
    if (from > prev && from - prev < BRIDGE) from = prev;
    windows.push([from, to, e]);
  }
  const due = windows.filter(([from, to]) => from <= now && now < to).map((w) => w[2]);
  return due.sort((a, b) => b.startMs - a.startMs)[0] ?? null;
}

function mockNext(events: CalendarEvent[], s: CalendarSettings, now: number): number | null {
  const froms = events.filter((e) => !e.allDay).map((e) => e.startMs - s.leadMin * MIN).filter((f) => f > now);
  return froms.length ? Math.min(...froms) : null;
}

const mock = {
  settings: { ...DEFAULT_CALENDAR },
  sources: [] as (CalendarState["sources"][number] & { list: CalendarEvent[] })[],
  shownKey: null as string | null,
  timer: 0,
  emit: null as ((s: CalendarState) => void) | null,
  onCard: null as ((c: CalendarCard) => void) | null,
};

function mockAll() {
  return mock.sources
    .filter((s) => s.enabled)
    .flatMap((s) => s.list.map((e) => ({ ...e, color: s.color })))
    .sort((a, b) => a.startMs - b.startMs);
}

function mockState(): CalendarState {
  const now = Date.now();
  const all = mockAll();
  return {
    settings: { ...mock.settings },
    sources: mock.sources.map(({ list, ...s }) => ({ ...s, events: list.filter((e) => e.endMs > now).length })),
    upcoming: all.filter((e) => e.endMs > now && e.startMs < now + 24 * 60 * MIN).slice(0, 12),
    showing: mock.settings.screen ? mockShowing(all, mock.settings, now) : null,
    nextCardMs: mock.settings.screen ? mockNext(all, mock.settings, now) : null,
    reading: false,
  };
}

function mockTick() {
  const s = mockState();
  const liveOn = !!useLive.getState().state?.enabled;
  const show = liveOn ? s.showing : null;
  const key = show ? `${show.source}@${show.startMs}` : null;
  if (key !== mock.shownKey) {
    mock.shownKey = key;
    mockLiveHold(CALENDAR_SOURCE, !!show);
    if (show) {
      const all = mockAll();
      const next = all.find((n) => !n.allDay && n.startMs > show.startMs && n.startMs < show.startMs + 12 * 60 * MIN) ?? null;
      mock.onCard?.({ event: show, next });
    } else if (liveOn) {
      mockReturnAfter(CALENDAR_SOURCE, 5_000);
    }
  }
  mock.emit?.(s);
}

function mockStart() {
  if (!mock.timer) mock.timer = window.setInterval(mockTick, 1_000);
}

// ------------------------------------------------------------------- ipc

export function getCalendar(): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve(mockState());
  return invoke<CalendarState>("calendar_state");
}

export function configureCalendar(settings: CalendarSettings): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) {
    mock.settings = { ...settings };
    return Promise.resolve(mockState());
  }
  return invoke<CalendarState>("calendar_configure", { settings });
}

export async function addCalendar(url: string, name: string): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) {
    if (!addressOk(url)) throw new Error("not https");
    await new Promise((r) => setTimeout(r, 600));
    const n = mock.sources.length;
    const colors: [number, number, number][] = [
      [66, 133, 244],
      [52, 168, 83],
      [234, 67, 53],
    ];
    const color = colors[n % colors.length]!;
    const id = `c${Date.now().toString(16)}${n}`;
    const host = (url.trim().split("://")[1] ?? "").split(/[/?#]/)[0]!.toLowerCase();
    mock.sources.push({
      id,
      name: name.trim() || host,
      provider: providerOf(url),
      host,
      color,
      enabled: true,
      lastOkMs: Date.now(),
      error: null,
      events: 0,
      list: mockEvents(id, color),
    });
    mockStart();
    return mockState();
  }
  return invoke<CalendarState>("calendar_add", { url, name });
}

export function updateCalendar(
  id: string,
  patch: { name?: string; color?: [number, number, number]; enabled?: boolean },
): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) {
    const src = mock.sources.find((s) => s.id === id);
    if (src) Object.assign(src, patch);
    return Promise.resolve(mockState());
  }
  return invoke<CalendarState>("calendar_update", {
    id,
    name: patch.name ?? null,
    color: patch.color ?? null,
    enabled: patch.enabled ?? null,
  });
}

export function removeCalendar(id: string): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) {
    mock.sources = mock.sources.filter((s) => s.id !== id);
    return Promise.resolve(mockState());
  }
  return invoke<CalendarState>("calendar_remove", { id });
}

export function refreshCalendars(): Promise<CalendarState> {
  if (import.meta.env.DEV && !inTauri) {
    for (const s of mock.sources) s.lastOkMs = Date.now();
    return Promise.resolve(mockState());
  }
  return invoke<CalendarState>("calendar_refresh");
}

/** After a tried card went to the live mode: send it now, own picture
 *  back after a minute. */
export function tryCardBack(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockReturnAfter(CALENDAR_SOURCE, 60_000);
    return Promise.resolve();
  }
  return invoke("calendar_try_card");
}

/** The card to preview: the next meeting, or a sample one when there is none. */
export function previewCard(
  c: CalendarState,
  sample: { title: string; location: string },
): { card: CalendarCard; sample: boolean } {
  const timed = c.upcoming.filter((e) => !e.allDay);
  const first = timed.find((e) => e.endMs > Date.now());
  if (first) {
    const next = timed.find((n) => n.startMs > first.startMs && n.startMs < first.startMs + 12 * 60 * MIN) ?? null;
    return { card: { event: first, next }, sample: false };
  }
  const quarter = 15 * MIN;
  const start = Math.ceil(Date.now() / quarter) * quarter + quarter;
  const src = c.sources[0];
  return {
    card: {
      event: {
        title: sample.title,
        location: sample.location,
        startMs: start,
        endMs: start + 30 * MIN,
        allDay: false,
        color: src?.color ?? [66, 133, 244],
        source: src?.id ?? "",
      },
      next: null,
    },
    sample: true,
  };
}

export function tryReminder(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve();
  return invoke("calendar_try_reminder");
}

// ----------------------------------------------------------------- store

interface CalendarStore {
  state: CalendarState | null;
  /** Card drawing failed. */
  drawError: string | null;
  load: () => Promise<void>;
  configure: (patch: Partial<CalendarSettings>) => Promise<void>;
  add: (url: string, name: string) => Promise<CalendarState>;
  update: (id: string, patch: { name?: string; color?: [number, number, number]; enabled?: boolean }) => Promise<void>;
  remove: (id: string) => Promise<void>;
  refresh: () => Promise<void>;
}

export const useCalendar = create<CalendarStore>((set, get) => ({
  state: null,
  drawError: null,
  load: async () => set({ state: await getCalendar() }),
  configure: async (patch) => {
    const s = get().state;
    const settings = { ...(s?.settings ?? DEFAULT_CALENDAR), ...patch };
    if (s) set({ state: { ...s, settings } });
    set({ state: await configureCalendar(settings) });
  },
  add: async (url, name) => {
    const state = await addCalendar(url, name);
    set({ state });
    return state;
  },
  update: async (id, patch) => set({ state: await updateCalendar(id, patch) }),
  remove: async (id) => set({ state: await removeCalendar(id) }),
  refresh: async () => set({ state: await refreshCalendars() }),
}));

/**
 * Listen to the backend for the whole app session: the calendars' state,
 * and the cards it asks for, which are drawn by `draw` and handed to the
 * live mode.
 */
export function startCalendar(draw: (c: CalendarCard) => Promise<Prepared>): () => void {
  const onCard = async (c: CalendarCard) => {
    if (!useLive.getState().state?.enabled) return;
    try {
      const card = await draw(c);
      useLive.setState({ state: await submitLive(card, CALENDAR_SOURCE) });
      useCalendar.setState({ drawError: null });
    } catch (e) {
      console.error(e);
      useCalendar.setState({ drawError: String(e) });
    }
  };
  useCalendar.getState().load().catch(console.error);
  if (import.meta.env.DEV && !inTauri) {
    mock.emit = (s) => useCalendar.setState({ state: s });
    mock.onCard = (c) => void onCard(c);
    return () => {
      mock.emit = null;
      mock.onCard = null;
      window.clearInterval(mock.timer);
      mock.timer = 0;
    };
  }
  const offs = [
    listen<CalendarState>("calendar", (e) => useCalendar.setState({ state: e.payload })),
    listen<CalendarCard>("calendar-card", (e) => void onCard(e.payload)),
  ];
  return () => offs.forEach((p) => p.then((off) => off()).catch(console.error));
}
