import { Lock } from "lucide-react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { Row } from "./components/controls";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { RestoreToast } from "./components/KeyboardBackups";
import { Reporting } from "./components/Reporting";
import { Sidebar } from "./components/Sidebar";
import { UnsavedDialog } from "./components/UnsavedDialog";
import { ChooseKeyboardDialog } from "./components/ChooseKeyboard";
import { SafetyDialogs, useSafetyDialogOpen } from "./components/SafetyDialogs";
import type { KeyboardInfo } from "./bindings/KeyboardInfo";
import { FamilyNote, PageFamilyNote } from "./components/FamilyNote";
import { StalledNotice } from "./components/KeyboardNotices";
import { ReplugNotice } from "./components/KindGuide";
import { GuidePanel, PageTrialNote } from "./components/TestGuide";
import {
  cancelQuit,
  closeWindow,
  getActions,
  getKeyboards,
  getUiEnvironment,
  isWindowShown,
  onActionsChanged,
  onCloseRequested,
  onKeyboardsChanged,
  onOpenPage,
  onTrayProfile,
  onWindowShown,
  setTrayTexts,
  setUnsavedFlag,
  setWindowTheme,
} from "./lib/ipc";
import { watchAttention } from "./lib/attention";
import { follow } from "./lib/follow";
import { useGuideFollow } from "./lib/aaGuide";
import { useKindGuideFollow } from "./lib/kindGuide";
import { cardsBack } from "./lib/catchCards";
import { unknownOnCable } from "./lib/connectRules";
import { isFamily } from "./lib/aaGuideRules";
import { lacks } from "./lib/features";
import { LackNote } from "./components/LackNote";
import { useUnsupported, useUnsupportedFollow } from "./lib/report";
import { keepRecording, useRecorder } from "./lib/recorder";
import { useUnsaved } from "./lib/unsaved";
import { connectionKey, modelNames, tNow, useT, type MessageKey } from "./lib/i18n";
import { useActions } from "./lib/keyActions";
import { loadKeysAndMacros } from "./lib/keysAndMacros";
import { useLayout } from "./lib/layout";
import { startAgentCards } from "./lib/agentCards";
import { startLive } from "./lib/live";
import {
  agentCard,
  agentCardWords,
  calendarCard,
  calendarWords,
  gameStartCard,
  gameSummaryCard,
  gameWords,
  nowPlayingCard,
  pomodoroCard,
  pomodoroWords,
  reminderCard,
  reminderWords,
} from "./lib/liveCards";
import { gameCover, startGames } from "./lib/games";
import { programIconData } from "./lib/icons";
import { startPomodoro, usePomodoro, DEFAULT_SETTINGS } from "./lib/pomodoro";
import { followGauges, useGauges } from "./lib/gauges";
import { followMusic, useMusic } from "./lib/music";
import { startCalendar, useCalendar } from "./lib/calendar";
import { startReminders } from "./lib/reminders";
import { startUpdates, useUpdates } from "./lib/updates";
import { dialogShows } from "./lib/updateRules";
import { UpdateDialog, UpdateStrip } from "./components/Updates";
import { useLighting } from "./lib/lighting";
import { defaultKeepsLight, followAutoWrites, followKeyboardRecords, useProfiles } from "./lib/profiles";
import { useScreen } from "./lib/screen";
import { followSelectWidths } from "./lib/selectWidth";
import { OFFLINE_KEYBOARD } from "./lib/offline";
import { isPageId, useActiveKeyboard, useApp, type PageId } from "./lib/store";
import { Calendar } from "./pages/Calendar";
import { Games } from "./pages/Games";
import { Connection } from "./pages/Connection";
import { Keymap } from "./pages/Keymap";
import { Macros } from "./pages/Macros";
import { Focus } from "./pages/Focus";
import { Gauges } from "./pages/Gauges";
import { Music } from "./pages/Music";
import { Reminders } from "./pages/Reminders";
import { Lighting } from "./pages/Lighting";
import { Overview } from "./pages/Overview";
import { Profiles } from "./pages/Profiles";
import { Screen, ScreenUploadToast } from "./pages/Screen";
import { ScreenNotices } from "./pages/screen/Safety";
import { Settings } from "./pages/Settings";
import { Agents } from "./pages/Agents";
import { Inbox } from "./pages/Inbox";
import { startInbox } from "./lib/inbox";
import { startProposals } from "./lib/proposals";
import { MyReportsDialog } from "./components/MyReports";
import { UsageConsent } from "./components/UsageConsent";
import { notePage } from "./lib/usage";
import { usePageHeld } from "./lib/focus";
import { Welcome } from "./pages/Welcome";
import { finishIntro } from "./lib/intro";
import { followOnKeys } from "./lib/onKeys";
import { PlaceRow } from "./components/nowkeys/PageNotes";

function useBootstrap() {
  const setKeyboards = useApp((s) => s.setKeyboards);
  const setEnv = useApp((s) => s.setEnv);
  useEffect(() => {
    getUiEnvironment().then(setEnv).catch(console.error);
    const off = follow(getKeyboards, onKeyboardsChanged, setKeyboards);
    // Key labels follow the Windows keyboard layout; it can change while
    // the app is in the background.
    const refreshLayout = () => void useLayout.getState().refresh();
    refreshLayout();
    window.addEventListener("focus", refreshLayout);
    return () => {
      off();
      window.removeEventListener("focus", refreshLayout);
    };
  }, [setKeyboards, setEnv]);
  // What keys do on this computer (Key mapping › Quick actions).
  useEffect(() => follow(getActions, onActionsChanged, useActions.getState().set), []);
  // Who lights the keys now: every page says it.
  useEffect(() => followOnKeys(), []);
  // List boxes as wide as their longest choice, whatever is chosen.
  useEffect(() => followSelectWidths(), []);
}

function useThemeSync() {
  const theme = useApp((s) => s.theme);
  const locale = useApp((s) => s.locale);
  const mica = useApp((s) => s.env?.mica);
  useEffect(() => {
    const media = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const resolved = theme === "system" ? (media.matches ? "dark" : "light") : theme;
      document.documentElement.dataset.theme = resolved;
    };
    apply();
    media.addEventListener("change", apply);
    setWindowTheme(theme).catch(console.error);
    return () => media.removeEventListener("change", apply);
  }, [theme]);
  useEffect(() => {
    // Until the backend answers, theme-boot.js's mark from the last start stays.
    if (mica !== undefined) document.documentElement.dataset.mica = String(mica);
  }, [mica]);
  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);
}

/**
 * Load the app's keymap, macro and screen records for the connected
 * keyboard (kept per record id: model and command family), so unsaved edits
 * are known (and guarded) before their pages are opened.
 */
function useKeyboardRecords() {
  const kb = useActiveKeyboard();
  const modelId = kb?.modelId;
  const recordId = kb?.recordId;
  const screen = kb?.screen && `${kb.screen.width}x${kb.screen.height}`;
  useEffect(() => {
    if (!recordId) return;
    loadKeysAndMacros(recordId).catch(console.error);
  }, [recordId]);
  // Its size too: a keyboard may say that its screen stands the other way
  // round, and pictures are made for the screen as it stands.
  useEffect(() => {
    if (recordId) useScreen.getState().load(recordId).catch(console.error);
  }, [recordId, screen]);
  // Another model: the light from before the last save is the last one's.
  // Without the cable it is still the same keyboard.
  const lastModel = useRef(modelId);
  useEffect(() => {
    if (!modelId) return;
    if (lastModel.current && lastModel.current !== modelId) useLighting.getState().forgetBefore();
    lastModel.current = modelId;
  }, [modelId]);
  // A profile written by the per-app profiles: those records are read again.
  useEffect(() => (modelId ? followAutoWrites(modelId) : undefined), [modelId]);
  // The colors a keyboard keeps for its effects, as it has them now.
  const colors = JSON.stringify([kb?.ownColors, kb?.effectNow]);
  useEffect(() => {
    if (kb) useLighting.getState().followColors(kb);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [colors]);
  // An "AA" keyboard's keys and macros, as the keyboard holds them.
  useEffect(() => (modelId ? followKeyboardRecords(modelId) : undefined), [modelId]);
}

/** Words of the Pomodoro cards in the current language. */
/** The live screen and the Pomodoro run for the whole session, whatever
 *  page is open. */
function useLiveScreen() {
  useEffect(() => startLive((track, cover) => nowPlayingCard(track, cover, tNow("sc.live.card.np"))), []);
  useEffect(
    () =>
      startPomodoro((card) =>
        pomodoroCard(card, usePomodoro.getState().state?.settings ?? DEFAULT_SETTINGS, pomodoroWords(tNow)),
      ),
    [],
  );
  useEffect(
    () =>
      startCalendar((card) => {
        const name = useCalendar.getState().state?.sources.find((s) => s.id === card.event.source)?.name ?? "";
        return calendarCard(card, name, calendarWords(tNow, useApp.getState().locale));
      }),
    [],
  );
  useEffect(() => startReminders((card) => reminderCard(card, reminderWords(tNow, useApp.getState().locale))), []);
  useEffect(() => startAgentCards((card) => agentCard(card, agentCardWords(tNow, useApp.getState().locale))), []);
  useEffect(
    () =>
      startGames(async (card) => {
        if (card.kind !== "start") return gameSummaryCard(card, gameWords(tNow));
        const cover = card.steamApp != null ? await gameCover(card.steamApp) : null;
        // No cover (or one that can't be read): the program's own icon.
        const exe = card.exe;
        return gameStartCard(card, cover, gameWords(tNow), () => (exe ? programIconData(exe, 48) : Promise.resolve(null)));
      }),
    [],
  );
  useEffect(() => startUpdates(), []);
  // The inbox: its count in the sidebar and the new-message card.
  useEffect(() => startInbox(), []);
  useEffect(() => startProposals(), []);
  // Whether the system gauges are on (the Lighting page says so); the
  // tray menu can switch them too.
  useEffect(() => {
    useGauges.getState().load().catch(console.error);
    return followGauges();
  }, []);
  // Whether music mode is on (the Lighting and gauges pages say so); the
  // tray menu can switch it too.
  useEffect(() => {
    useMusic.getState().load().catch(console.error);
    return followMusic();
  }, []);
}

/**
 * The tray: its menu's words in the UI language, whether the window is on
 * screen (hidden, the app runs in the tray), profiles chosen there, and a
 * page it opens ("Inbox", also from a Windows notification).
 */
function useTray() {
  const locale = useApp((s) => s.locale);
  const setWindowShown = useApp((s) => s.setWindowShown);
  const requestProfile = useApp((s) => s.requestProfile);
  const setPage = useApp((s) => s.setPage);
  // A keyboard Keymotion can't drive yet (an AK980 PRO on an AJAZZ firmware
  // it doesn't know, or another model): the menu says why no keyboard shows.
  // Only 2.4 GHz receivers, or a keyboard over Bluetooth: to connect the
  // keyboard's cable.
  const unsupported = useUnsupported();
  const newFirmware = unsupported.newFirmware.length > 0;
  const otherKeyboard = unsupported.list.length > 0;
  const needsCable = otherKeyboard && !unsupported.list.some(unknownOnCable);
  // The factory light isn't known for the keyboard here: only its keys and
  // macros go back, and the menu says no more than that.
  const keepsLight = useProfiles((s) => !!s.state && defaultKeepsLight(s.state.factory));
  useEffect(() => {
    // Templates go as they are: the backend fills in {min}, {n}, ….
    setTrayTexts({
      locale,
      open: tNow("tray.open"),
      noKeyboard: tNow(
        newFirmware
          ? "newfw.tray"
          : needsCable
            ? "unsupported.receiver.sub"
            : otherKeyboard
              ? "unsupported.tray"
              : "tray.noKeyboard",
      ),
      battery: tNow("tray.battery"),
      connUsb: tNow(connectionKey("usb")),
      connDongle: tNow(connectionKey("dongle")),
      connBluetooth: tNow(connectionKey("bluetooth")),
      connBluetoothOff: tNow("bt.off.short"),
      connSilent: tNow("conn.link.silent.short"),
      focus: tNow("tray.focus"),
      focusStart: tNow("tray.focus.start"),
      focusPause: tNow("tray.focus.pause"),
      focusResume: tNow("tray.focus.resume"),
      focusSkip: tNow("tray.focus.skip"),
      focusStop: tNow("tray.focus.stop"),
      phaseFocus: tNow("tray.phase.focus"),
      phaseBreak: tNow("tray.phase.break"),
      round: tNow("tray.round"),
      left: tNow("tray.left"),
      paused: tNow("tray.paused"),
      ready: tNow("tray.ready"),
      reminders: tNow("tray.reminders"),
      remindersOn: tNow("tray.reminders.on"),
      remindersOff: tNow("tray.reminders.off"),
      remindersNext: tNow("tray.reminders.next"),
      remindersNone: tNow("tray.reminders.none"),
      tomorrow: tNow("tray.tomorrow"),
      gauges: tNow("tray.gauges"),
      music: tNow("tray.music"),
      profiles: tNow("tray.profiles"),
      defaultProfile: tNow(keepsLight ? "prof.default.keys" : "prof.default"),
      quit: tNow("tray.quit"),
      hiddenTitle: tNow("tray.hidden.title"),
      hiddenBody: tNow("tray.hidden.body"),
      alertsFull: tNow("tray.alerts.full"),
      alertsFullAgents: tNow("tray.alerts.full.agents"),
      alertMeeting: tNow("tray.alert.meeting"),
      cardSkipWords: {
        liveOff: tNow("reminder.noPicture.liveOff"),
        noCable: tNow("reminder.noPicture.noCable"),
        meeting: tNow("reminder.noPicture.meeting"),
        budget: tNow("reminder.noPicture.budget"),
      },
      // As "On the keyboard now" says it (useNow.ts `agentSays`).
      agentWords: {
        line: tNow("now.log.agent"),
        some: tNow("now.one.agent"),
        cli: tNow("ag.src.cli"),
        done: tNow("now.agent.done"),
        attention: tNow("now.agent.attention"),
        error: tNow("now.agent.error"),
        busy: tNow("now.agent.busy"),
        info: tNow("now.agent.info"),
      },
      reminderByAgent: tNow("tray.reminder.agent"),
      proposalTitle: tNow("tray.proposal.title"),
      proposalBody: tNow("tray.proposal.body"),
      updateAvailable: tNow("tray.update.available"),
      updateReady: tNow("tray.update.ready"),
      updateTooltip: tNow("tray.update.tooltip"),
      game: tNow("tray.game"),
      gameHours: tNow("games.time.hours"),
      gameMinutes: tNow("games.time.minutes"),
      gameLess: tNow("games.time.less"),
      autoProfile: tNow("tray.autoProfile"),
      noticeReadyTitle: tNow("notice.update.ready.title"),
      noticeReadyBody: tNow("notice.update.ready.body"),
      noticeInstall: tNow("notice.update.install"),
      noticeLater: tNow("update.later"),
      noticeInstalledTitle: tNow("notice.update.installed.title"),
      noticeInstalledAuto: tNow("notice.update.installed.auto"),
      noticeWhatsNew: tNow("update.whatsNew"),
      noticeRequiredTitle: tNow("required.title"),
      noticeRequiredBody: tNow("required.body"),
      batteryLowTitle: tNow("tray.battery.lowTitle"),
      batteryLowBody: tNow("tray.battery.lowBody"),
      batteryEmptyTitle: tNow("tray.battery.emptyTitle"),
      batteryEmptyBody: tNow("tray.battery.emptyBody"),
      batteryLowTooltip: tNow("tray.battery.lowTooltip"),
      unreadTooltip: tNow("tray.unread.tooltip"),
      modelNames: modelNames(),
      // "Inbox"; the backend adds the unread count in brackets.
      inbox: tNow("nav.inbox"),
      actionMissingTitle: tNow("act.notice.missing.title"),
      actionMissingBody: tNow("act.notice.missing.body"),
      actionFastTitle: tNow("act.notice.fast.title"),
      actionFastBody: tNow("act.notice.fast.body"),
      actionTextTitle: tNow("act.notice.admin.title"),
      actionAdminBody: tNow("act.notice.admin.body"),
      actionGameBody: tNow("act.notice.game.body"),
      actionFieldBody: tNow("act.notice.field.body"),
      actionHeldBody: tNow("act.notice.held.body"),
    }).catch(console.error);
  }, [locale, newFirmware, otherKeyboard, needsCable, keepsLight]);
  useEffect(() => {
    let alive = true;
    const offs: (() => void)[] = [];
    const keep = (off: () => void) => (alive ? offs.push(off) : off());
    // On screen: shown by the backend (not in the tray, not minimized) and
    // not hidden to the page itself, where WebView2 says so.
    let shown = true;
    const update = () => setWindowShown(shown && document.visibilityState !== "hidden");
    const fromBackend = (value: boolean) => {
      shown = value;
      update();
    };
    watchAttention();
    isWindowShown().then(fromBackend).catch(console.error);
    onWindowShown(fromBackend).then(keep);
    document.addEventListener("visibilitychange", update);
    onTrayProfile(requestProfile).then(keep);
    // Only a page this version has.
    onOpenPage((id) => (isPageId(id) ? setPage(id) : console.warn("open-page: no page", id))).then(keep);
    return () => {
      alive = false;
      offs.forEach((off) => off());
      document.removeEventListener("visibilitychange", update);
    };
  }, [setWindowShown, requestProfile, setPage]);
}

/**
 * Ask before closing while changes are not on the keyboard. The backend
 * only intercepts the close when told something is unsaved.
 */
function useCloseGuard() {
  const t = useT();
  const items = useUnsaved();
  const [asking, setAsking] = useState(false);
  // Also a recording that is going on: it becomes a macro that isn't saved.
  const recording = useRecorder((s) => !!s.take && s.take.steps.length > 0);
  const unsaved = items.length > 0 || recording;
  const keep = useEffectEvent(() => keepRecording(t("mc.newName")));
  useEffect(() => {
    setUnsavedFlag(unsaved).catch(console.error);
  }, [unsaved]);
  useEffect(() => {
    let off: (() => void) | undefined;
    onCloseRequested(() => {
      keep();
      setAsking(true);
    }).then((u) => (off = u));
    return () => off?.();
  }, []);
  // Nothing left to ask about (saved in the meantime): just close.
  useEffect(() => {
    if (asking && !unsaved) closeWindow().catch(console.error);
  }, [asking, unsaved]);
  const cancel = () => {
    setAsking(false);
    // After "Quit" in the tray: closing hides the window again.
    cancelQuit().catch(console.error);
  };
  return { items, asking: asking && unsaved, cancel };
}

/** Pages that change the keyboard's own settings: without it they say so. */
const LOCKED_PAGE: Partial<Record<PageId, { title: MessageKey; desc: MessageKey }>> = {
  lighting: { title: "nav.lighting", desc: "light.desc" },
  keymap: { title: "nav.keymap", desc: "km.eyebrow" },
  macros: { title: "nav.macros", desc: "mc.eyebrow" },
};

/** Pages that save to the keyboard or light its keys: with one that doesn't
 *  answer, each says so, and what helps. The Overview and Connection have
 *  the same note in a place of their own. */
const SAYS_SILENT: ReadonlySet<PageId> = new Set<PageId>(["lighting", "keymap", "macros", "screen", "profiles", "focus", "gauges", "music", "reminders", "calendar", "games", "agents"]);

/** Pages that say that the cable has to come out before the rest of what the
 *  guide changed goes back. */
const SAYS_REPLUG: ReadonlySet<PageId> = new Set<PageId>(["overview", "lighting", "keymap", "macros", "profiles"]);

/** A keyboard page while no keyboard is connected, or with one that hasn't
 *  what the page is about (`kb`). */
function DeviceLocked({ page, kb }: { page: PageId; kb?: KeyboardInfo }) {
  const t = useT();
  const setPage = useApp((s) => s.setPage);
  const unsupported = useUnsupported();
  const info = LOCKED_PAGE[page];
  return (
    <div className="flex flex-col gap-6" data-locked={page}>
      {info && (
        <header>
          <h1 className="page-title">{t(info.title)}</h1>
          <p className="page-desc">{t(info.desc)}</p>
        </header>
      )}
      {kb ? (
        isFamily(kb.modelId) ? (
          <FamilyNote kb={kb} missing="keys" />
        ) : (
          <LackNote kb={kb} missing={page === "lighting" ? "lights" : page === "macros" && !lacks(kb, "keymap") ? "macros" : "keys"} />
        )
      ) : (
        <div className="rows">
          <Row icon={Lock} title={t("locked.title")} desc={t("locked.body")}>
            <button
              type="button"
              onClick={() => {
                // The steps are on a card that may have been put away.
                cardsBack(unsupported.list.map((k) => k.fingerprint));
                setPage("overview");
              }}
              className="btn-secondary"
            >
              {t("locked.steps")}
            </button>
          </Row>
        </div>
      )}
    </div>
  );
}

export default function App() {
  useBootstrap();
  useThemeSync();
  useKeyboardRecords();
  useLiveScreen();
  useUnsupportedFollow();
  useTray();
  useGuideFollow();
  useKindGuideFollow();
  const guard = useCloseGuard();
  const safetyOpen = useSafetyDialogOpen();
  const updateOpen = useUpdates((s) => dialogShows(s.dialog, s.state?.status));
  // The report window, "Your reports", the usage question, What was sent and
  // Delete my data keep the page behind out of reach while they are open
  // (lib/focus.ts).
  const ownDialog = usePageHeld();
  const page = useApp((s) => s.page);
  const locale = useApp((s) => s.locale);
  const loaded = useApp((s) => s.loaded);
  // Usage data: the pages opened today (dropped while usage data is off).
  useEffect(() => notePage(page, locale), [page, locale]);
  const kb = useActiveKeyboard();
  // The launch animation (index.html) ends once the first page can show,
  // and never later than a few seconds, should the keyboards not answer.
  useEffect(() => {
    if (loaded) void finishIntro();
  }, [loaded]);
  useEffect(() => {
    const id = window.setTimeout(() => void finishIntro(), 4000);
    return () => window.clearTimeout(id);
  }, []);

  const content = () => {
    if (page === "settings") return <Settings />;
    // Keymotion's messages need no keyboard.
    if (page === "inbox") return <Inbox />;
    if (!loaded) return null;
    // Tools, the screen library and the profiles work without the keyboard.
    const tool = kb ?? OFFLINE_KEYBOARD;
    switch (page) {
      case "profiles":
        return <Profiles kb={tool} />;
      case "focus":
        return <Focus kb={tool} />;
      case "gauges":
        return <Gauges kb={tool} />;
      case "music":
        return <Music kb={tool} />;
      case "reminders":
        return <Reminders kb={tool} />;
      case "calendar":
        return <Calendar />;
      case "games":
        return <Games kb={tool} />;
      case "screen":
        return <Screen kb={tool} />;
      case "agents":
        return <Agents />;
    }
    if (!kb) return page === "overview" || page === "connection" ? <Welcome /> : <DeviceLocked page={page} />;
    if ((page === "keymap" || page === "macros") && lacks(kb, page)) return <DeviceLocked page={page} kb={kb} />;
    if (page === "lighting" && lacks(kb, "lighting.effect")) return <DeviceLocked page={page} kb={kb} />;
    switch (page) {
      case "overview":
        return <Overview kb={kb} />;
      case "connection":
        return <Connection kb={kb} />;
      case "lighting":
        return <Lighting kb={kb} />;
      case "keymap":
        return <Keymap kb={kb} />;
      case "macros":
        return <Macros kb={kb} />;
    }
  };

  return (
    // Follows Windows' "Animation effects" setting.
    <MotionConfig reducedMotion="user">
    <div className="flex h-full">
      <div className="contents" inert={guard.asking || safetyOpen || updateOpen || ownDialog}>
        <Sidebar />
        <main className="page-layer relative min-w-0 flex-1 overflow-x-hidden overflow-y-auto">
          <AnimatePresence mode="wait">
            <motion.div
              key={page + (kb?.key ?? "none")}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
              className="@container mx-auto min-h-full max-w-[1240px] px-6 pt-[26px] pb-11 min-[1200px]:px-10"
            >
              {/* A new version found by the daily look (or downloading). */}
              <UpdateStrip />
              {/* A model nobody tried: the first feature of this page that
                  waits for the test guide. */}
              <PageTrialNote page={page} kb={kb} />
              <PageFamilyNote page={page} kb={kb} />
              {kb?.stalled && SAYS_SILENT.has(page) && <StalledNotice kb={kb} className="mb-5" />}
              {kb && SAYS_REPLUG.has(page) && <ReplugNotice kb={kb} className="mb-5" />}
              {/* A page that fails to draw leaves the sidebar usable. */}
              <ErrorBoundary>
                {content()}
                <PlaceRow page={page} />
              </ErrorBoundary>
            </motion.div>
          </AnimatePresence>
        </main>
        {/* The test guide, beside every page while it is open. */}
        <GuidePanel />
      </div>
      <ScreenUploadToast />
      <RestoreToast />
      <SafetyDialogs />
      <ScreenNotices />
      <Reporting />
      <UsageConsent />
      <MyReportsDialog />
      <ChooseKeyboardDialog />
      <UpdateDialog />
      <AnimatePresence>
        {guard.asking && <UnsavedDialog items={guard.items} onCancel={guard.cancel} />}
      </AnimatePresence>
    </div>
    </MotionConfig>
  );
}
