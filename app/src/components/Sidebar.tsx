// The navigation pane (Windows Settings' pane): at the top the connected
// keyboard, like the account block in Windows Settings (its drawing, "Connected
// keyboard", its name and how it is connected), who lights its keys now; a
// search box that narrows the list; the pages in groups; the inbox with its unread count and
// Settings at the bottom. Below 1200 px the pane shrinks to its icons.

import {
  AudioLines,
  BellRing,
  Bot,
  Cable,
  CalendarDays,
  Gamepad2,
  Gauge,
  Inbox,
  Keyboard,
  Layers,
  LayoutGrid,
  Lock,
  Monitor,
  Search,
  Settings2,
  Sparkles,
  Timer,
  Workflow,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent, type SyntheticEvent } from "react";
import type { FeatureId } from "../bindings/FeatureId";
import { cardBack, useGuide } from "../lib/aaGuide";
import { guideOffered, isFamily, markShown, onlyKeysLeft } from "../lib/aaGuideRules";
import { putKindAway, useKindMark } from "../lib/kindGuide";
import { cardsBack, useCatch } from "../lib/catchCards";
import { featureInfo, featureState, featureUntested, lacks, storesOnKeyboard, writingFeaturesOf } from "../lib/features";
import { connectionKey, modelTitle, percent, useT, type MessageKey } from "../lib/i18n";
import { useProposals } from "../lib/proposals";
import { useInbox } from "../lib/inbox";
import { fmtClock, phaseColor, remainingNow, usePomodoro } from "../lib/pomodoro";
import { SUPPORTED_MODEL, SUPPORTED_MODEL_ID } from "../lib/offline";
import { unknownOnCable } from "../lib/connectRules";
import { useUnsupported } from "../lib/report";
import { useActiveKeyboard, useApp, useNarrowWindow, type PageId } from "../lib/store";
import { useUnsaved } from "../lib/unsaved";
import { useUpdates } from "../lib/updates";
import { KeyboardThumb } from "./KeyboardThumb";
import { NowChip } from "./nowkeys/NowChip";
import { NowPanel } from "./nowkeys/NowPanel";
import { UpdateCard } from "./Updates";

/** The Profiles page's entry (it works without the keyboard; loading needs the cable). */
export const PROFILES_ENABLED = true;

interface NavItem {
  id: PageId;
  label: MessageKey;
  icon: LucideIcon;
  /** Page is this feature of the registry; it is locked while the keyboard
   *  doesn't offer what the feature needs (today only the USB cable does). */
  feature?: FeatureId;
}

interface NavGroup {
  title: MessageKey;
  items: NavItem[];
}

const GROUPS: NavGroup[] = [
  {
    title: "nav.section.device",
    items: [
      { id: "overview", label: "nav.overview", icon: LayoutGrid },
      {
        id: "lighting",
        label: "nav.lighting",
        icon: Sparkles,
        feature: "lighting.effect",
      },
      { id: "keymap", label: "nav.keymap", icon: Keyboard, feature: "keymap" },
      { id: "macros", label: "nav.macros", icon: Workflow, feature: "macros" },
      // The screen library works without the keyboard; only uploads need it.
      { id: "screen", label: "nav.screen", icon: Monitor },
      ...(PROFILES_ENABLED ? [{ id: "profiles", label: "nav.profiles", icon: Layers } as NavItem] : []),
      { id: "connection", label: "nav.connection", icon: Cable },
    ],
  },
  {
    // Tools that use the whole keyboard (lights and screen) for a task;
    // they also work without it.
    title: "nav.section.tools",
    items: [
      { id: "focus", label: "nav.focus", icon: Timer },
      { id: "gauges", label: "nav.gauges", icon: Gauge },
      { id: "music", label: "nav.music", icon: AudioLines },
      { id: "reminders", label: "nav.reminders", icon: BellRing },
      { id: "calendar", label: "nav.calendar", icon: CalendarDays },
      { id: "games", label: "nav.games", icon: Gamepad2 },
      { id: "agents", label: "nav.agents", icon: Bot },
    ],
  },
];

/** Settings, at the bottom of the pane as in Windows. */
const SETTINGS: NavItem = { id: "settings", label: "nav.settings", icon: Settings2 };
/** Keymotion's messages, just above Settings (no keyboard needed). */
const INBOX: NavItem = { id: "inbox", label: "nav.inbox", icon: Inbox };

type ShowTip = (text: string) => (e: SyntheticEvent<HTMLElement>) => void;

export function Sidebar() {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const page = useApp((s) => s.page);
  const setPage = useApp((s) => s.setPage);
  const kb = useActiveKeyboard();
  const unsupported = useUnsupported();
  const unsavedPages = new Set(useUnsaved().filter((i) => !i.background).map((i) => i.page));
  // A new version waits: a dot on Settings, where the update is.
  const updateKind = useUpdates((s) => s.state?.status.kind);
  const updateWaits = updateKind === "available" || updateKind === "ready";
  const collapsed = useNarrowWindow();
  // Messages not read yet: a count beside the inbox.
  const unread = useInbox((s) => s.state?.unread ?? 0);
  // An AI agent proposes something for the keys: a dot on Key mapping.
  const proposed = useProposals((s) => s.waiting !== null);
  // A card put away with "Not now" (cards A, B and C): a dot beside the
  // Overview brings it back.
  const guideProgress = useGuide((s) => s.progress);
  const dismissed = useCatch((s) => s.dismissed);
  const kindMark = useKindMark(kb);
  const trialMark = kindMark || (!kb?.facts.guideActs && markShown(guideProgress, guideOffered(kb)) && !onlyKeysLeft(guideProgress, kb));
  const unknownAway = kb ? [] : unsupported.list.filter((u) => dismissed.includes(u.fingerprint)).map((u) => u.fingerprint);
  const cardMark = trialMark || unknownAway.length > 0;
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  // Collapsed, the names show as tooltips beside the icons. They are drawn
  // fixed, so the scrolling list does not clip them.
  const [tip, setTip] = useState<{ text: string; y: number } | null>(null);
  const showTip: ShowTip = (text) => (e) => {
    if (!collapsed) return;
    const r = e.currentTarget.getBoundingClientRect();
    setTip({ text, y: r.top + r.height / 2 });
  };
  const hideTip = () => setTip(null);
  useEffect(() => setTip(null), [collapsed, page]);
  useEffect(() => {
    if (collapsed) setQuery("");
  }, [collapsed]);

  // The search narrows the list to the pages whose name has the words typed.
  const words = query.trim().toLocaleLowerCase(locale).split(/\s+/).filter(Boolean);
  const matches = (it: NavItem) => {
    const name = t(it.label).toLocaleLowerCase(locale);
    return words.every((w) => name.includes(w));
  };
  const groups = GROUPS.map((g) => ({ ...g, items: words.length ? g.items.filter(matches) : g.items })).filter(
    (g) => g.items.length > 0,
  );
  // At the bottom, the inbox and Settings.
  const bottom = [INBOX, SETTINGS].filter((it) => !words.length || matches(it));
  const found = [...groups.flatMap((g) => g.items), ...(words.length ? bottom : [])];
  const onSearchKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape" && query) {
      e.preventDefault();
      setQuery("");
    } else if (e.key === "Enter" && words.length && found[0]) {
      e.preventDefault();
      setPage(found[0].id);
      setQuery("");
    }
  };

  const item = (it: NavItem) => {
    const active = page === it.id;
    // A model nobody tried: locked while every feature writing from the
    // page waits for the test guide (the registry's pages).
    const writing = writingFeaturesOf(it.id);
    const untried = !!kb && writing.length > 0 && writing.every((f) => featureUntested(kb, f));
    // No lock over Bluetooth for what the keyboard keeps (Konu 5b.3): the
    // page explains instead (what was seen to keep working, how to change it).
    const state = it.feature && kb ? featureState(it.feature, kb) : null;
    const explained =
      !!it.feature &&
      kb?.connection === "bluetooth" &&
      state?.ok === false &&
      state.reason === "connection" &&
      storesOnKeyboard(featureInfo(it.feature));
    const locked = (!!it.feature && (!kb || (!!state && !state.ok && !explained))) || untried;
    const unsaved = unsavedPages.has(it.id);
    const Icon = it.icon;
    const label = t(it.label);
    const mark = it.id === "overview" && cardMark;
    const proposal = it.id === "keymap" && proposed;
    const count = it.id === "inbox" ? unread : 0;
    const counted = count > 0 ? `${label}, ${t("inbox.unreadCount", { count })}` : label;
    // Nothing the cable would open: its keys are not known yet, or it
    // hasn't what the page is about.
    const lacking = locked && !!it.feature && lacks(kb, it.feature);
    const tipText = lacking ? t(kb && isFamily(kb.modelId) ? "family.nav" : "nav.lacks", { page: label }) : untried ? t("nav.untried", { page: label }) : locked ? t("nav.locked", { page: label }) : mark ? t("trial.mark", { page: label }) : proposal ? t("ap.dot", { page: label }) : counted;
    return (
      <li key={it.id}>
        <button
          type="button"
          onClick={() => {
            if (mark) {
              if (kindMark) putKindAway(kb!, false);
              else if (trialMark) cardBack();
              if (unknownAway.length) cardsBack(unknownAway);
            }
            setPage(it.id);
            setQuery("");
          }}
          aria-current={active ? "page" : undefined}
          aria-label={collapsed ? tipText : undefined}
          onMouseEnter={showTip(tipText)}
          onFocus={showTip(tipText)}
          onMouseLeave={hideTip}
          onBlur={hideTip}
          className={`nav-item ${collapsed ? "justify-center !px-0" : ""}`}
          data-nav={it.id}
        >
          <Icon size={16} strokeWidth={1.6} className={`shrink-0 ${locked ? "text-ink-3" : ""}`} aria-hidden />
          {!collapsed && <span className="min-w-0 flex-1 truncate">{label}</span>}
          {unsaved && (
            <span
              role="img"
              aria-label={t("unsaved.dot")}
              title={t("unsaved.dot")}
              className={`h-2 w-2 shrink-0 rounded-full bg-warn ${collapsed ? "absolute top-1.5 right-2" : ""}`}
            />
          )}
          {mark && !unsaved && (
            <span
              role="img"
              aria-label={t("trial.mark", { page: label })}
              title={t("trial.mark", { page: label })}
              className={`h-2 w-2 shrink-0 rounded-full bg-signal ${collapsed ? "absolute top-1.5 right-2" : ""}`}
              data-card-mark
            />
          )}
          {proposal && !unsaved && (
            <span
              role="img"
              aria-label={t("ap.dot", { page: label })}
              title={t("ap.dot", { page: label })}
              className={`h-2 w-2 shrink-0 rounded-full bg-signal ${collapsed ? "absolute top-1.5 right-2" : ""}`}
              data-proposal-dot
            />
          )}
          {it.id === "settings" && updateWaits && !unsaved && (
            <span
              role="img"
              aria-label={t("update.dot")}
              title={t("update.dot")}
              className={`h-2 w-2 shrink-0 rounded-full bg-signal ${collapsed ? "absolute top-1.5 right-2" : ""}`}
              data-update-dot
            />
          )}
          {count > 0 && (
            <span
              className={`num grid h-[18px] min-w-[18px] shrink-0 place-items-center rounded-full bg-signal px-1.5 text-[11px] leading-none font-semibold text-signal-ink ${
                collapsed ? "absolute top-0.5 right-1 h-4 min-w-4 px-1 text-[10px]" : ""
              }`}
              data-inbox-count={count}
            >
              <span aria-hidden>{count > 99 ? "99+" : count}</span>
              {!collapsed && <span className="sr-only">, {t("inbox.unreadCount", { count })}</span>}
            </span>
          )}
          {locked && !collapsed && (
            <Lock size={12} className="shrink-0 text-ink-3" aria-label={t(lacking ? (kb && isFamily(kb.modelId) ? "family.short" : "lack.short") : untried ? "trial.lock.short" : "soon.needsUsb")} data-nav-lock={lacking ? "lacks" : untried ? "untried" : "usb"} />
          )}
        </button>
      </li>
    );
  };

  // A keyboard is there that Keymotion can't drive yet (an AK980 PRO on an
  // AJAZZ firmware it doesn't know, or another model): say so rather than
  // "Waiting for a keyboard". A 2.4 GHz receiver, or a keyboard over
  // Bluetooth: connect the keyboard's cable instead.
  const newFirmware = !kb && unsupported.newFirmware.length > 0;
  // A keyboard on the cable says more than one over Bluetooth, and that one
  // more than a receiver.
  const other = kb || newFirmware
    ? null
    : (unsupported.others.find(unknownOnCable) ?? unsupported.others.find((o) => !o.receiver) ?? unsupported.others[0] ?? null);
  const deviceTitle = kb
    ? modelTitle(t, kb.modelId, kb.modelName)
    : newFirmware
      ? modelTitle(t, SUPPORTED_MODEL_ID, SUPPORTED_MODEL)
      : other
        ? other.receiver
          ? t(connectionKey("dongle"))
          : (other.name ?? t("unsupported.unnamed"))
        : t("device.none.title");
  // Paired over Bluetooth, but Windows does not see it connected.
  const away = kb?.connection === "bluetooth" && !kb.bleConnected;
  const deviceSub = kb
    ? away
      ? t("bt.off.short")
      : kb.connection === "dongle" && kb.link && kb.link !== "answering"
        ? `${t(connectionKey(kb.connection))} · ${t(kb.link === "silent" ? "conn.link.silent.short" : "conn.link.checking.short")}`
      : kb.stalled
        ? `${t(connectionKey(kb.connection))} · ${t("conn.link.silent.short")}`
      : t(connectionKey(kb.connection))
    : newFirmware
      ? t("newfw.sub")
      : other
        ? t(unknownOnCable(other) ? "unsupported.sub" : "unsupported.receiver.sub")
        : t("device.none.sub");
  // Not green for the receiver alone (only once the keyboard answers behind
  // it), nor for a paired keyboard Windows doesn't see connected, nor for
  // one on its cable that doesn't answer.
  const connected = !!kb && !away && !kb.stalled && (kb.connection !== "dongle" || kb.link === "answering");

  return (
    <aside
      className={`flex h-full shrink-0 flex-col pb-3 ${collapsed ? "w-[60px] items-stretch px-1.5 pt-3" : "w-[300px] px-2 pt-2"}`}
      data-sidebar={collapsed ? "collapsed" : "full"}
    >
      {/* The connected keyboard, like the account block in Windows Settings. */}
      <div
        className={`flex items-center ${collapsed ? "justify-center pb-3" : "mx-1 mt-1 mb-2 gap-3.5 py-1"}`}
        role={collapsed ? "img" : "group"}
        aria-label={`${kb ? `${t(away ? "nav.keyboard.paired" : "nav.keyboard")}: ` : ""}${deviceTitle}, ${deviceSub}`}
        tabIndex={collapsed ? 0 : undefined}
        onMouseEnter={showTip(`${deviceTitle}, ${deviceSub}`)}
        onFocus={showTip(`${deviceTitle}, ${deviceSub}`)}
        onMouseLeave={hideTip}
        onBlur={hideTip}
        data-device-stalled={kb?.stalled || undefined}
        data-device-status={kb ? kb.connection : newFirmware ? "new-firmware" : other ? "unsupported" : "none"}
      >
        {kb?.geometry ? (
          <span className={`kb-tile ${collapsed ? "h-8 w-12" : "h-11 w-[68px]"}`} data-device-picture="keyboard">
            <KeyboardThumb geometry={kb.geometry} width={collapsed ? 44 : 64} height={collapsed ? 28 : 40} />
          </span>
        ) : (
          <img
            src="/app-icon.svg"
            alt=""
            data-device-picture="logo"
            className={`shrink-0 rounded-[10px] shadow-[0_0_0_1px_var(--line-strong)] ${collapsed ? "h-9 w-9" : "h-11 w-11"} ${
              kb ? "" : "opacity-50 grayscale"
            }`}
          />
        )}
        {!collapsed && (
          <div className="flex min-w-0 flex-col" aria-hidden>
            {kb && (
              <span className="text-[12px] leading-4 text-ink-2">{t(away ? "nav.keyboard.paired" : "nav.keyboard")}</span>
            )}
            <span className="truncate text-[14px] leading-5 font-semibold">{deviceTitle}</span>
            <span className="flex items-center gap-1.5 text-[12px] leading-4 text-ink-2">
              <span
                className={`h-2 w-2 shrink-0 rounded-full ${connected ? "bg-ok" : "shadow-[inset_0_0_0_1.5px_var(--ink-3)]"}`}
              />
              <span className="num truncate">
                {deviceSub}
                {kb?.battery && !away ? ` · ${percent(kb.battery.percent)}` : ""}
              </span>
            </span>
          </div>
        )}
      </div>

      <NowChip collapsed={collapsed} showTip={showTip} hideTip={hideTip} />

      {!collapsed && (
        <label className="relative mx-1 mb-1.5 flex h-8 items-center">
          <input
            ref={search}
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={onSearchKey}
            placeholder={t("nav.search")}
            aria-label={t("nav.search")}
            spellCheck={false}
            className="nav-search h-8 w-full rounded-md border border-line bg-bg-raise pr-9 pl-3 text-[13px] outline-none placeholder:text-ink-3"
            data-nav-search
          />
          {query ? (
            <button
              type="button"
              onClick={() => {
                setQuery("");
                search.current?.focus();
              }}
              className="absolute right-1 grid h-6 w-7 place-items-center rounded-[3px] text-ink-2 hover:bg-[var(--subtle-hover)]"
              aria-label={t("nav.search.clear")}
            >
              <X size={14} aria-hidden />
            </button>
          ) : (
            <Search size={14} className="pointer-events-none absolute right-3 text-ink-2" aria-hidden />
          )}
        </label>
      )}

      <nav
        className={`flex min-h-0 flex-1 flex-col overflow-y-auto ${collapsed ? "gap-1 [scrollbar-width:none]" : "-mx-1 px-1"}`}
        aria-label={t("app.name")}
      >
        {groups.map((g, i) => (
          <div key={g.title} className={collapsed && i > 0 ? "mt-1 border-t border-line pt-1" : ""}>
            {!collapsed && <div className="nav-group px-4 pt-2 pb-1">{t(g.title)}</div>}
            <ul className="mx-1 flex flex-col gap-0.5" aria-label={collapsed ? t(g.title) : undefined}>
              {g.items.map(item)}
            </ul>
          </div>
        ))}
        {words.length > 0 && found.length === 0 && (
          <p role="status" className="px-4 pt-3 text-[13px] text-ink-2" data-nav-none>
            {t("nav.search.none")}
          </p>
        )}
      </nav>

      <div className={`flex flex-col gap-2 pt-2 ${collapsed ? "" : "mx-1"}`}>
        <UpdateCard collapsed={collapsed} onTip={showTip} onTipEnd={hideTip} />
        <PomodoroChip collapsed={collapsed} showTip={showTip} hideTip={hideTip} />
        <ul className={`flex flex-col gap-0.5 ${collapsed ? "" : "mx-0"}`}>{bottom.map(item)}</ul>
      </div>

      <NowPanel collapsed={collapsed} />

      {collapsed && tip && (
        <div
          aria-hidden
          className="flyout pointer-events-none fixed left-[64px] z-50 -translate-y-1/2 px-2.5 py-1 text-[12px] whitespace-nowrap text-ink"
          style={{ top: tip.y }}
          data-nav-tip
        >
          {tip.text}
        </div>
      )}
    </aside>
  );
}

/** The running focus timer, on every page; opens its page. */
function PomodoroChip({ collapsed, showTip, hideTip }: { collapsed: boolean; showTip: ShowTip; hideTip: () => void }) {
  const t = useT();
  const p = usePomodoro((x) => x.state);
  const setPage = useApp((s) => s.setPage);
  const onPage = useApp((s) => s.page === "focus");
  const [, tick] = useState(0);
  const running = p?.status === "running";
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => tick((n) => n + 1), 500);
    return () => window.clearInterval(id);
  }, [running]);
  // Not needed on the timer's own page.
  if (!p || p.status === "idle" || onPage) return null;
  const color = phaseColor(p.settings, p.phase);
  const phase = p.phase === "focus" ? t("pomo.phase.focus") : t("pomo.phase.break");
  const left = fmtClock(remainingNow(p));
  const sub = t("pomo.chip.sub", { phase, round: p.block, rounds: p.settings.blocks.length });
  const summary = t("pomo.chip", { phase, time: left });
  return (
    <button
      type="button"
      title={collapsed ? undefined : t("pomo.go")}
      aria-label={collapsed ? summary : undefined}
      onClick={() => setPage("focus")}
      onMouseEnter={showTip(summary)}
      onFocus={showTip(summary)}
      onMouseLeave={hideTip}
      onBlur={hideTip}
      className={`flex items-center rounded-md border border-line bg-surface text-left transition-colors hover:bg-surface-2 ${
        collapsed ? "h-10 justify-center" : "gap-3 px-3.5 py-2.5"
      }`}
      data-pomo-chip
    >
      <Timer size={16} style={{ color }} aria-hidden />
      {!collapsed && (
        <>
          <span className="min-w-0 flex-1 leading-tight">
            <span className="block truncate text-[12px] text-ink-2">{sub}</span>
            <span className="num block text-[15px] font-semibold">
              {left}
              {p.status === "paused" && <span className="ml-1.5 text-[12px] font-normal text-ink-2">{t("pomo.paused")}</span>}
            </span>
          </span>
          <span className="h-2 w-2 rounded-full" style={{ background: color }} aria-hidden />
        </>
      )}
    </button>
  );
}
