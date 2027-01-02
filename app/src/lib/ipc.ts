// Typed bridge to the Rust backend. Types come from ts-rs bindings.
//
// Browser mock (development only): outside Tauri, `pnpm dev` in a browser
// uses stand-ins for the backend so the UI can be designed and tested
// (`?mock=usb|bluetooth|bt-away|dongle|none`, `?mock=dongle&link=answering|silent|checking`, `?failSettings`, `?fw=`, `?clock=wait`, `?reset=`, `?failPart=`,
// `?unsupported`, `?unsupported=receiver|receiver-named|bluetooth`, `?mock=newfw|old-8009`, `?mock=aa769&aa=…` (the AK980 PRO on 3.01),
// `?mock=aa8802&aa=…` (the AK980 V2 PRO on 1.29), `?mock=listed&board=<id>` (any keyboard Keymotion knows: lib/mockBoard.ts), `?crash`, `mock-close-requested`, `?inbox=new|reply|empty`, `?inboxFail[=busy|closed|other|many|refused]`, `?noticesOff`; lib/screen.ts, live.ts,
// pomodoro.ts, calendar.ts, reminders.ts and gauges.ts have their own). Every mock branch is guarded
// by `import.meta.env.DEV`, written out at the guard itself: Vite replaces
// it with `false` in a production build, so the mock code and its switches
// are not in the installed app. There, outside Tauri, calls reject (below).

import { invoke as tauriInvoke, isTauri, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { listen as tauriListen, type EventCallback, type EventName, type UnlistenFn } from "@tauri-apps/api/event";
import type { AgentKeysAnswer } from "../bindings/AgentKeysAnswer";
import type { AgentKeysAsk } from "../bindings/AgentKeysAsk";
import type { AgentProposalNow } from "../bindings/AgentProposalNow";
import type { AgentProposalOutcome } from "../bindings/AgentProposalOutcome";
import type { FeatureId } from "../bindings/FeatureId";
import type { KeyboardChoice } from "../bindings/KeyboardChoice";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { ReceiverLink } from "../bindings/ReceiverLink";
import type { ThemePreference } from "../bindings/ThemePreference";
import type { UiEnvironment } from "../bindings/UiEnvironment";
import type { WindowsShortcut } from "../bindings/WindowsShortcut";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { OwnChoice } from "../bindings/OwnChoice";
import type { OwnSettings } from "../bindings/OwnSettings";
import type { EffectInfo } from "../bindings/EffectInfo";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { LedColor } from "../bindings/LedColor";
import type { LightSeen } from "../bindings/LightSeen";
import type { LightTrial } from "../bindings/LightTrial";
import type { MirrorHint } from "../bindings/MirrorHint";
import type { ClockStatus } from "../bindings/ClockStatus";
import type { Calibration } from "../bindings/Calibration";
import type { CalibrationInfo } from "../bindings/CalibrationInfo";
import type { KeyAssignment } from "../bindings/KeyAssignment";
import type { KeymapCatalog } from "../bindings/KeymapCatalog";
import type { KeymapLayer } from "../bindings/KeymapLayer";
import type { KeymapState } from "../bindings/KeymapState";
import type { KeyboardSettings } from "../bindings/KeyboardSettings";
import type { KeyboardSettingsState } from "../bindings/KeyboardSettingsState";
import type { MacroInfo } from "../bindings/MacroInfo";
import type { MacrosState } from "../bindings/MacrosState";
import type { SettingsOffer } from "../bindings/SettingsOffer";
import type { SettingsReset } from "../bindings/SettingsReset";
import type { AppFolder } from "../bindings/AppFolder";
import type { BackupExported } from "../bindings/BackupExported";
import type { BackupImported } from "../bindings/BackupImported";
import type { BackupSection } from "../bindings/BackupSection";
import type { BackupSummary } from "../bindings/BackupSummary";
import type { PartLoaded } from "../bindings/PartLoaded";
import type { ProfileInfo } from "../bindings/ProfileInfo";
import type { ActionJob } from "../bindings/ActionJob";
import type { ActionPressed } from "../bindings/ActionPressed";
import type { ActionsState } from "../bindings/ActionsState";
import type { ChosenPath } from "../bindings/ChosenPath";
import type { InstalledApp } from "../bindings/InstalledApp";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { BackgroundSettings } from "../bindings/BackgroundSettings";
import type { WindowsPage } from "../bindings/WindowsPage";
import type { ProfilePart } from "../bindings/ProfilePart";
import type { ProfileParts } from "../bindings/ProfileParts";
import type { ProfileImported } from "../bindings/ProfileImported";
import type { ProfileSaved } from "../bindings/ProfileSaved";
import type { ProfilesState } from "../bindings/ProfilesState";
import type { ScreenItem } from "../bindings/ScreenItem";
import type { TrayTexts } from "../bindings/TrayTexts";
import type { CrashNote } from "../bindings/CrashNote";
import type { IssueKind } from "../bindings/IssueKind";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import type { IdentityInfo } from "../bindings/IdentityInfo";
import type { StepAnswer } from "../bindings/StepAnswer";
import type { UnlockStep } from "../bindings/UnlockStep";
import type { GuideAction } from "../bindings/GuideAction";
import type { GuideAnswer } from "../bindings/GuideAnswer";
import type { TrialInfo } from "../bindings/TrialInfo";
import type { Feature } from "../bindings/Feature";
import type { FeatureState } from "../bindings/FeatureState";
import { slotOf } from "./keyActions";
import { FEATURES, nothingOpen } from "./features";
import type { AaReadBack } from "../bindings/AaReadBack";
import type { AaStatus } from "../bindings/AaStatus";
import type { InboxChanged } from "../bindings/InboxChanged";
import type { InboxItem } from "../bindings/InboxItem";
import type { InboxSettings } from "../bindings/InboxSettings";
import type { InboxState } from "../bindings/InboxState";
import { settingsShow } from "./inboxRules";
import { inOrder } from "./inOrder";
// Generated from Rust by `cargo test` (dto.rs export_mock_geometry).
import ak980Geometry from "../bindings/geometry-ajazz-ak980-pro.json";
import f75Geometry from "../bindings/geometry-aula-f75-max.json";
import v2ProGeometry from "../bindings/geometry-ajazz-ak980-v2-pro.json";
import mockKeymapCatalog from "../bindings/keymap-catalog.json";
import mockWindowsShortcuts from "../bindings/windows-shortcuts.json";
import familyFacts from "../bindings/family-facts.json";
import mockCatalog from "../bindings/lighting-catalog.json";
import type { LoadedBoard } from "./mockBoard";
import { FF13_FACTS, FF13_LIMITS } from "./offline";

export const inTauri = isTauri();

const outsideApp = (what: string) => new Error(`Keymotion's backend is not available: this page runs outside the app (${what})`);

/** Development builds only: while tools/screenshots/capture.mjs takes the
 *  site's pictures from the real app, its guard refuses the commands that
 *  would write to the keyboard or to other programs' files. The app locks
 *  Tauri's own `invoke`, so every command asks the guard here, and
 *  `__ksGuardHook` tells it this build does. */
type GuardedWindow = Window & { __ksGuard?: { check: (cmd: string) => Error | null }; __ksGuardHook?: boolean };
if (import.meta.env.DEV) (window as GuardedWindow).__ksGuardHook = true;

/** Tauri's `invoke`; outside the app it rejects with a clear error. Use this one, not Tauri's. */
export function invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!inTauri) return Promise.reject(outsideApp(cmd));
  if (import.meta.env.DEV) {
    const refused = (window as GuardedWindow).__ksGuard?.check(cmd);
    if (refused) return Promise.reject(refused);
  }
  return tauriInvoke<T>(cmd, args, options);
}

/** Tauri's `listen`; outside the app it rejects with a clear error. Use this one, not Tauri's. */
export function listen<T>(event: EventName, handler: EventCallback<T>): Promise<UnlistenFn> {
  if (!inTauri) return Promise.reject(outsideApp(event));
  return tauriListen<T>(event, handler);
}

const EVENT_KEYBOARDS_CHANGED = "keyboards-changed";

export async function getKeyboards(): Promise<KeyboardInfo[]> {
  if (import.meta.env.DEV && !inTauri) {
    const q = new URLSearchParams(location.search);
    const id = q.get("mock") === "listed" ? q.get("board") : null;
    if (id) mockBoard ??= await (await import("./mockBoard")).loadBoard(id);
    return mockKeyboards();
  }
  return invoke<KeyboardInfo[]>("keyboards");
}

export async function refreshKeyboards(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("refresh_keyboards");
}

/** "Try again" on a keyboard that is connected and doesn't answer
 *  (`KeyboardInfo.stalled`): ask it now. Nothing is written to it. */
export async function askKeyboardAgain(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    await new Promise((r) => setTimeout(r, 1000));
    throw new Error(MOCK_STALLED);
  }
  await invoke("ask_keyboard_again");
}

export async function getUiEnvironment(): Promise<UiEnvironment> {
  if (import.meta.env.DEV && !inTauri) return { appVersion: __APP_VERSION__, mica: false, osBuild: 0, dataSinceMs: null };
  return invoke<UiEnvironment>("ui_environment");
}

/** Open one of the project's own pages in the browser (the backend opens
 *  nothing else). */
export async function openLink(url: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    window.open(url, "_blank", "noopener");
    return;
  }
  await invoke("open_link", { url });
}

/** Browser preview of the Microsoft Store build: `?channel=store`. */
export const mockStore = () => new URLSearchParams(location.search).get("channel") === "store";
/** …with the GitHub copy installed beside it: `?channel=store&githubCopy=1`. */
export const mockGithubCopy = () => mockStore() && new URLSearchParams(location.search).get("githubCopy") === "1";

/** Windows' startup or notification settings, or the Store's updates page or
 *  rating window (the Store build). */
export async function openWindowsPage(page: WindowsPage): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    console.info("would open", page);
    return;
  }
  await invoke("open_windows_page", { page });
}

export async function setWindowTheme(theme: ThemePreference): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("set_window_theme", { theme });
}

// ------------------------------------------------------- closing the app

/** Tell the backend whether closing should ask about unsaved changes. */
export async function setUnsavedFlag(unsaved: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("set_unsaved", { unsaved });
}

/**
 * Called when the user closes the window while changes are unsaved. The
 * handler must acknowledge (done here) or the backend closes anyway.
 */
export async function onCloseRequested(cb: () => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    // Browser mock: `dispatchEvent(new Event("mock-close-requested"))`
    // stands in for the window's close button.
    const on = () => cb();
    window.addEventListener("mock-close-requested", on);
    return () => window.removeEventListener("mock-close-requested", on);
  }
  return listen("close-requested", () => {
    invoke("ack_close_request").catch(console.error);
    cb();
  });
}

/** Close the window without asking again (after save or discard). */
export async function closeWindow(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("close_window");
}

/** The user stayed after "Quit" in the tray asked about unsaved changes:
 *  closing the window hides it again. */
export async function cancelQuit(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("quit_cancelled");
}

// ------------------------------------------------------- tray and background

/** Browser preview: `?startup=locked` shows a startup turned off in Windows' settings. */
let mockBackground: BackgroundSettings = {
  closeToTray: true,
  startWithWindows: false,
  startTurnedOff: false,
  startLocked: new URLSearchParams(location.search).get("startup") === "locked",
  lookAtSignIn: false,
};

/** Keep running in the tray when closed; start with Windows. */
export async function getBackground(): Promise<BackgroundSettings> {
  if (import.meta.env.DEV && !inTauri) return mockBackground;
  return invoke<BackgroundSettings>("background_state");
}

export async function setBackground(settings: BackgroundSettings): Promise<BackgroundSettings> {
  if (import.meta.env.DEV && !inTauri) {
    mockBackground = { ...settings, startTurnedOff: false, startLocked: mockBackground.startLocked };
    return mockBackground;
  }
  return invoke<BackgroundSettings>("background_configure", { settings });
}

/** The tray menu's words and the background notice, in the UI language. */
export async function setTrayTexts(texts: TrayTexts): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("tray_texts", { texts });
}

/** Whether the window is on screen (hidden: the app runs in the tray). */
export async function isWindowShown(): Promise<boolean> {
  if (import.meta.env.DEV && !inTauri) return true;
  return invoke<boolean>("window_shown");
}

export async function onWindowShown(cb: (shown: boolean) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<boolean>("window-shown", (e) => cb(e.payload));
}

/** The backend opens a page (its id): the tray menu's or a Windows
 *  notification's "Inbox". Browser preview:
 *  `dispatchEvent(new CustomEvent("mock-open-page", { detail: "inbox" }))`. */
export async function onOpenPage(cb: (page: string) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    const on = (e: Event) => cb(String((e as CustomEvent<unknown>).detail));
    window.addEventListener("mock-open-page", on);
    return () => window.removeEventListener("mock-open-page", on);
  }
  return listen<string>("open-page", (e) => cb(e.payload));
}

/** A question about the keys, for an AI agent (lib/proposals.ts). */
export async function onAgentKeys(cb: (ask: AgentKeysAsk) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<AgentKeysAsk>("agent-keys", (e) => cb(e.payload));
}

export async function answerAgentKeys(id: number, answer: AgentKeysAnswer): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("agents_keys_answer", { id, answer });
}

/** What an agent proposes for the keys, while it waits for the user, or why
 *  it is gone. Browser preview: `?proposal=3|letters|macro|24|other|expired`. */
export async function getAgentProposal(): Promise<AgentProposalNow> {
  if (import.meta.env.DEV && !inTauri) return (await import("./mockProposals")).mockProposal();
  return invoke<AgentProposalNow>("agents_proposal");
}

export async function onAgentProposal(cb: (now: AgentProposalNow) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<AgentProposalNow>("agent-proposal", (e) => cb(e.payload));
}

export async function tellAgentProposal(id: string, outcome: AgentProposalOutcome): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("agents_proposal_outcome", { id, outcome });
}

/** Agents may propose again before the hour after a "no" is over. */
export async function allowProposalsAgain(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("agents_proposals_again");
}

/** A profile chosen in the tray menu (its id). */
export async function onTrayProfile(cb: (id: string) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<string>("tray-profile", (e) => cb(e.payload));
}

export async function onKeyboardsChanged(cb: (k: KeyboardInfo[]) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    mockKeyboardListeners.add(cb);
    return () => {
      mockKeyboardListeners.delete(cb);
    };
  }
  return listen<KeyboardInfo[]>(EVENT_KEYBOARDS_CHANGED, (e) => cb(e.payload));
}

// ---------------------------------------------------------------- lighting

export async function getLightingCatalog(): Promise<EffectInfo[]> {
  if (import.meta.env.DEV && !inTauri) return mockCatalog as EffectInfo[];
  return invoke<EffectInfo[]>("lighting_catalog");
}

/** Store a firmware effect on the keyboard (flash write). */
export function applyEffect(request: EffectRequest): Promise<void> {
  return flashWrite(() =>
    import.meta.env.DEV && !inTauri
      ? mockDelay(300)
          .then(mockReceiverWrite)
          .then(mockOddLight)
          .then(() => mockSaved("effect"))
      : serial(() => invoke<void>("apply_effect", { request })),
  );
}

/** The light just saved is as wanted, or isn't: the keyboard had taken it and
 *  answered otherwise. Nothing is sent to the keyboard. */
export function lightAnswer(right: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockLightRight = right;
    if (right) mockSaved("effect");
    return mockDelay(150);
  }
  return serial(() => invoke<void>("light_answer", { right }));
}

/** Store per-key colours on the keyboard (flash write). */
export function applyPerKey(colors: LedColor[], brightness: number): Promise<void> {
  return flashWrite(() =>
    import.meta.env.DEV && !inTauri
      ? mockDelay(900)
          .then(mockOddLight)
          .then(() => mockSaved("perKey"))
      : serial(() => invoke<void>("apply_per_key", { colors, brightness })),
  );
}

/** Take the keys' own colors off the keyboard, whoever gave them: they
 *  can't be brought back, so the page asks first. */
export function removeKeyColors(): Promise<void> {
  return flashWrite(() =>
    import.meta.env.DEV && !inTauri ? mockDelay(900).then(() => mockSaved("perKey")) : serial(() => invoke<void>("remove_key_colors")),
  );
}

// ----------------------------------------------------------- device safety

/**
 * Asks the user whether to write on firmware nobody tested (lib/safety.ts
 * sets it). `fromUser`: the user's own action asked, not the live mode in
 * the background. Resolves `true` to go ahead.
 */
export type FirmwareGate = (version: string, fromUser: boolean) => Promise<boolean>;
let firmwareGate: FirmwareGate = () => Promise.resolve(false);

export function setFirmwareGate(gate: FirmwareGate) {
  firmwareGate = gate;
}

const UNTESTED = /untested keyboard firmware (\S+)/i;

/**
 * Run a write to the keyboard's memory. On untested firmware the backend
 * refuses the first write of a session; the user is asked here, outside
 * the serial queue so live previews keep going, and the write goes again
 * if they continue.
 */
export async function flashWrite<T>(run: () => Promise<T>): Promise<T> {
  try {
    if (import.meta.env.DEV && !inTauri) {
      if (mockStalled()) throw new Error(MOCK_STALLED);
      mockFirmwareCheck();
    }
    return await run();
  } catch (e) {
    const version = (e instanceof Error ? e.message : String(e)).match(UNTESTED)?.[1];
    if (!version) throw e;
    if (!(await firmwareGate(version, true))) throw new Error("write cancelled by the user", { cause: e });
    return run();
  }
}

/** Allow writes on this untested firmware version until the app closes. */
export async function confirmFirmware(version: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockConfirmedFirmware = version;
    return;
  }
  await invoke("confirm_firmware", { firmware: version });
}

/**
 * The untested firmware version the clock sync on connect waits on, if any
 * (its question may have gone out before the window was ready).
 */
export async function getFirmwareQuestion(): Promise<string | null> {
  if (import.meta.env.DEV && !inTauri) {
    // `?fw=1.07&clock=wait` plays the clock sync waiting at start-up.
    const fw = mockFirmware();
    return new URLSearchParams(location.search).get("clock") === "wait" && fw !== "1.06" ? fw : null;
  }
  return invoke<string | null>("firmware_question");
}

/** A write was refused for untested firmware (also from the live mode or the clock sync). */
export async function onFirmwareUnverified(cb: (version: string) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<string>("firmware-unverified", (e) => cb(e.payload));
}

/** Settings files that could not be read and went back to their defaults. */
export async function getSettingsResets(): Promise<SettingsReset[]> {
  if (import.meta.env.DEV && !inTauri) {
    // `?reset=keymap,macros` shows the notice in the browser.
    const names = new URLSearchParams(location.search).get("reset");
    return names ? names.split(",").map((n) => ({ file: `${n}.json`, backup: `${n}.json.bak-20261111-120000` })) : [];
  }
  return invoke<SettingsReset[]>("settings_resets");
}

/** The notice about the resets was shown; it does not come back. */
export async function dismissSettingsResets(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("dismiss_settings_resets");
}

// Browser-only: `?fw=1.07` plays a keyboard on untested firmware.
const mockFirmware = () => new URLSearchParams(location.search).get("fw") ?? "1.06";
// Browser-only: `&aa=stalled` plays a keyboard that takes nothing.
const mockStalled = () => (new URLSearchParams(location.search).get("aa") ?? "").split(",").includes("stalled");
const MOCK_STALLED = "the keyboard took no report for 1000 ms";
const mockBattery = () => Number(new URLSearchParams(location.search).get("battery") ?? 94);
let mockConfirmedFirmware: string | null = null;
function mockFirmwareCheck() {
  const fw = mockFirmware();
  if (fw !== "1.06" && fw !== mockConfirmedFirmware) throw new Error(`untested keyboard firmware ${fw}`);
}

// Stateful commands go through one queue, or two quick ones can arrive in the
// wrong order (inOrder.ts).
const serial = inOrder();

// Live frames: only the newest pending frame is sent.
let pendingFrame: { feature: FeatureId; colors: LedColor[] | null; brightness: number } | null = null;
let frameInFlight = false;

/**
 * RAM-only live frame in screen colours; `null` stops the stream and the
 * keyboard reverts. `brightness` (0–5) dims after calibration with the
 * firmware's own brightness scale, so the preview matches the saved design.
 * `feature` is whose preview it is (feature registry id).
 */
export function setLiveFrame(feature: FeatureId, colors: LedColor[] | null, brightness = 5): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve();
  pendingFrame = { feature, colors, brightness };
  if (frameInFlight) return Promise.resolve();
  frameInFlight = true;
  return serial(async () => {
    try {
      while (pendingFrame) {
        const next = pendingFrame;
        pendingFrame = null;
        await invoke("set_live_frame", { colors: next.colors, brightness: next.brightness, feature: next.feature });
      }
    } finally {
      frameInFlight = false;
    }
  });
}

/**
 * Ask the backend to mirror the colours shown on the keyboard. `hint` is
 * what the app last saved there; it resolves the read-back's red channel.
 */
export function setMirror(enabled: boolean, hint: MirrorHint | null = null, glance = false): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    return mockMirror(enabled);
  }
  return serial(() => invoke<void>("set_mirror", { enabled, hint, glance }));
}

export async function onMirror(cb: (colors: LedColor[]) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    mockMirrorListeners.add(cb);
    return () => mockMirrorListeners.delete(cb);
  }
  return listen<LedColor[]>("lighting-mirror", (e) => cb(e.payload));
}

// Browser mock: the mirror reports what the keys show, as the keyboard would:
// a feature's light while one is on them (lib/onKeys.ts says which, the same
// that the menu names), else what was last saved (a single-colour effect on
// every key, a rainbow across the board for the others and for a keyboard as
// it came, a per-key design as saved, nothing for an effect that is dark
// until a key is pressed), so previews and screenshots show lit keys.
const mockMirrorListeners = new Set<(colors: LedColor[]) => void>();
const mockMirrorRun = { turn: 0, timer: 0 };
/** What the features put on the keys now; null: nothing. */
let mockOnKeys: () => LedColor[] | null = () => null;

/** Browser preview only: who says what the features put on the keys. */
export function mockLightsFrom(read: () => LedColor[] | null) {
  if (import.meta.env.DEV && !inTauri) mockOnKeys = read;
}

/** About four times a second, as the backend reads it; told when it changed. */
async function mockMirror(enabled: boolean) {
  const turn = ++mockMirrorRun.turn;
  window.clearInterval(mockMirrorRun.timer);
  // Nothing is read back from such a one, nor before its owner tried
  // something in the guide (device.rs `send_mirror`).
  const kb = mockKeyboards().find((k) => k.connection === "usb");
  if (!enabled || (kb && (!kb.facts.colorsReadBack || nothingOpen(kb)))) return;
  const [{ DARK_UNTIL_PRESSED, useLighting }, { mirrorHint }] = await Promise.all([import("./lighting"), import("./mirror")]);
  if (turn !== mockMirrorRun.turn) return;
  let last = "";
  const look = () => {
    // Read here, not from the hint: an "AA" keyboard gets none.
    const light = useLighting.getState();
    const mode = light.appliedEffect?.mode;
    const saved = mirrorHint(light) ?? { brightness: 5, color: null, keys: null };
    const shown = mockMirrorColors(mode === 0 || (mode !== undefined && DARK_UNTIL_PRESSED.has(mode)) ? { ...saved, brightness: 0 } : saved);
    const colors = [...new Map([...shown, ...(mockOnKeys() ?? [])].map((c) => [c.led, c])).values()];
    const now = JSON.stringify(colors);
    if (now === last) return;
    last = now;
    mockMirrorListeners.forEach((cb) => cb(colors));
  };
  look();
  mockMirrorRun.timer = window.setInterval(look, 250);
}

function mockMirrorColors(hint: MirrorHint): LedColor[] {
  const scale = Math.max(0, Math.min(5, hint.brightness)) / 5;
  const dim = (c: LedColor): LedColor => ({
    led: c.led,
    r: Math.round(c.r * scale),
    g: Math.round(c.g * scale),
    b: Math.round(c.b * scale),
  });
  if (hint.keys) return hint.keys.map(dim);
  const { keys, width } = mockKeyboards()[0]?.geometry ?? (ak980Geometry as GeometryInfo);
  if (hint.color) {
    const n = Number.parseInt(hint.color.slice(1), 16);
    return keys.map((k) => dim({ led: k.led, r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 }));
  }
  return keys.map((k) => {
    // Hue by position, full saturation: the rainbow most effects start with.
    const h = ((k.x / width) * 360) % 360;
    const f = (o: number) => {
      const t = (o + h / 60) % 6;
      return Math.round(255 * (1 - Math.max(0, Math.min(1, Math.min(t, 4 - t)))));
    };
    return dim({ led: k.led, r: f(5), g: f(3), b: f(1) });
  });
}

// Browser-only stand-in for the keyboard clock state.
let mockClock: ClockStatus = { autoSync: true, lastSyncMs: Date.now() - 3 * 60_000 };

/** Keyboard clock sync state. */
export function getClockStatus(): Promise<ClockStatus> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve(mockClock);
  return invoke<ClockStatus>("clock_status");
}

/**
 * Set the keyboard clock to the PC's local time now (USB only). On untested
 * firmware it waits for the user's go-ahead, like a save (flashWrite).
 */
export function syncClock(): Promise<ClockStatus> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(300);
      await mockReceiverWrite();
      return (mockClock = { ...mockClock, lastSyncMs: Date.now() });
    }
    return serial(() => invoke<ClockStatus>("sync_clock"));
  });
}

/** Turn automatic clock sync (on USB connect, at most once a day) on or off. */
export function setClockAuto(enabled: boolean): Promise<ClockStatus> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve((mockClock = { ...mockClock, autoSync: enabled }));
  return serial(() => invoke<ClockStatus>("set_clock_auto", { enabled }));
}

/** Clock state changes, including automatic syncs in the background. */
export async function onClockChanged(cb: (status: ClockStatus) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) return () => {};
  return listen<ClockStatus>("clock-changed", (e) => cb(e.payload));
}

// ------------------------------------------------------------------ keymap

export async function getKeymapCatalog(): Promise<KeymapCatalog> {
  if (import.meta.env.DEV && !inTauri) return mockKeymapCatalog as KeymapCatalog;
  return invoke<KeymapCatalog>("keymap_catalog");
}

/** Windows' own shortcuts, ready for a key, on the layout in use now. */
export async function getWindowsShortcuts(): Promise<WindowsShortcut[]> {
  if (import.meta.env.DEV && !inTauri) return mockWindowsShortcuts;
  return invoke<WindowsShortcut[]>("windows_shortcuts");
}

// ----------------------------------------------------------- quick actions

// Browser-only stand-in: actions kept in memory, a few programs, and a
// press sent by hand (`dispatchEvent(new CustomEvent("mock-action-press",
// { detail: slot }))`).
const NO_ACTIONS: ActionsState = { actions: [], newer: [], full: false, listening: "off" };
let mockActions: ActionsState = NO_ACTIONS;
const mockActionViewers = new Set<(s: ActionsState) => void>();

/** As the backend does: the keys just written belong to their actions. */
function mockGiveKeys(layer: KeymapLayer, assignments: KeyAssignment[]) {
  const { modelId } = JSON.parse(localStorage.getItem("ks.keymap.v1") ?? "{}") as { modelId?: string };
  const keysOf = (slot: number) =>
    assignments
      .filter((x) => slotOf(x.action) === slot)
      .map((x) => ({ keyboard: modelId ?? "", fnLayer: layer === "fn", led: x.led }));
  mockSetActions(mockActions.actions.map((x) => ({ ...x, keys: [...x.keys, ...keysOf(x.slot)] })));
}

function mockSetActions(actions: ActionsState["actions"]) {
  mockActions = { ...NO_ACTIONS, actions, listening: actions.some((a) => a.on) ? "on" : "off" };
  mockActionViewers.forEach((cb) => cb(mockActions));
}

/** What keys do on this computer. */
export async function getActions(): Promise<ActionsState> {
  if (import.meta.env.DEV && !inTauri) return mockActions;
  return invoke<ActionsState>("actions_state");
}

export async function onActionsChanged(cb: (state: ActionsState) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    mockActionViewers.add(cb);
    return () => mockActionViewers.delete(cb);
  }
  return listen<ActionsState>("actions-changed", (e) => cb(e.payload));
}

/** A key with an action was pressed. */
export async function onActionPressed(cb: (press: ActionPressed) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    const on = (e: Event) => {
      const slot = (e as CustomEvent<number>).detail;
      const job = mockActions.actions.find((a) => a.slot === slot)?.job;
      if (job?.kind === "text") document.execCommand("insertText", false, job.text);
      cb({ slot, outcome: "ran" });
      mockSetActions(mockActions.actions.map((a) => (a.slot === slot ? { ...a, tried: true } : a)));
    };
    // Any other outcome: `{ detail: { slot, outcome } }`.
    const other = (e: Event) => cb((e as CustomEvent<ActionPressed>).detail);
    window.addEventListener("mock-action-press", on);
    window.addEventListener("mock-action-outcome", other);
    return () => {
      window.removeEventListener("mock-action-press", on);
      window.removeEventListener("mock-action-outcome", other);
    };
  }
  return listen<ActionPressed>("action-pressed", (e) => cb(e.payload));
}

/** Add an action (`slot` null) or change one; its slot. `shortcut`: a new
 *  one whose code did not arrive. */
export async function saveAction(
  slot: number | null,
  name: string,
  job: ActionJob,
  shortcut: boolean,
): Promise<number> {
  if (import.meta.env.DEV && !inTauri) {
    const taken = new Set(mockActions.actions.map((a) => a.slot));
    let free = shortcut ? 32 : 0;
    while (taken.has(free)) free += 1;
    const at = slot ?? free;
    const key: KeyActionInfo =
      at < 32 ? { kind: "media", usage: 0x1d0 + at } : { kind: "key", modifiers: 7, code: 0x3a + at - 32 };
    const own = mockActions.actions.find((a) => a.slot === at);
    const next = { slot: at, key, shortcut: at >= 32, name, on: own?.on ?? true, tried: false, keys: own?.keys ?? [], job, missing: false, refused: false };
    mockSetActions([...mockActions.actions.filter((a) => a.slot !== at), next].sort((a, b) => a.slot - b.slot));
    return at;
  }
  return invoke<number>("actions_save", { slot, name, job, shortcut });
}

export async function setActionOn(slot: number, on: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockSetActions(mockActions.actions.map((a) => (a.slot === slot ? { ...a, on } : a)));
    return;
  }
  await invoke("actions_set_on", { slot, on });
}

/** Take out those of `slots` that no key sends any more. */
export async function tidyActions(slots: number[]): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockSetActions(mockActions.actions.filter((a) => !slots.includes(a.slot)));
    return;
  }
  await invoke("actions_tidy", { slots });
}

/** Ask Windows once more for the presses or the shortcut it did not give. */
export async function listenAgain(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockActions = { ...mockActions, listening: "on" };
    mockSetActions(mockActions.actions.map((a) => ({ ...a, refused: false })));
    return;
  }
  await invoke("actions_listen_again");
}

/** The programs of the Start menu, by name. */
export async function getApps(): Promise<InstalledApp[]> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(300);
    const names = "Calculator Discord Excel Firefox Notepad OBS Paint Spotify Steam Word".split(" ");
    return names.map((name) => ({ id: name, name, open: name === "Discord" || name === "Spotify" }));
  }
  return invoke<InstalledApp[]>("actions_apps");
}

/** Downloads, Documents, Pictures and the desktop. */
export async function getUsualFolders(): Promise<ChosenPath[]> {
  if (import.meta.env.DEV && !inTauri)
    return ["Downloads", "Documents", "Pictures", "Desktop"].map((name) => ({ path: `C:\\Users\\me\\${name}`, name }));
  return invoke<ChosenPath[]>("actions_folders");
}

/** Windows' window to choose a file or folder; `null` when it was left. */
export async function choosePath(folder: boolean): Promise<ChosenPath | null> {
  if (import.meta.env.DEV && !inTauri)
    return folder
      ? { path: "D:\\Tatil 2026", name: "Tatil 2026" }
      : { path: "C:\\Program Files\\Game\\game.exe", name: "game.exe" };
  return invoke<ChosenPath | null>("actions_choose", { folder });
}

// Browser-only stand-in for the app's keymap record.
let mockKeymap: KeymapState = {
  base: { assignments: [], writtenMs: null, fixed: [], builtin: [], pinned: [], unsure: false },
  fn: { assignments: [], writtenMs: null, fixed: [], builtin: [], pinned: [], unsure: false },
  readMs: null,
  source: null,
};

/** The stand-in AA keyboard's `source` (`&aa=stale` makes saves see
 *  another one). */
const mockSource = "mock";

/** `?mock=aa769` or `aa8802`: the keyboard reports its keymap and macros;
 *  with `&aa=elsewhere`, B and macro M2 were set in AJAZZ's tool. */
function mockAaRecords<T extends KeymapState | MacrosState>(state: T, fixed: (s: T) => T): T {
  if (!mockAa()) return state;
  const flags = new Set((new URLSearchParams(location.search).get("aa") ?? "").split(","));
  const read = { ...state, readMs: Date.now() - 4 * 60_000, source: flags.has("stale") ? "stale" : mockSource };
  return flags.has("elsewhere") ? fixed(read) : read;
}

/**
 * The keymap of the keyboards with this record id (`KeyboardInfo.recordId`):
 * what the app last wrote ("04 xx", which can't report its keymap; layers
 * never written are the factory default), or what the keyboard itself
 * holds ("AA", `readMs`).
 */
export function getKeymapState(recordId: string): Promise<KeymapState> {
  if (import.meta.env.DEV && !inTauri) {
    const b = mockKeyboards()[0]?.geometry?.keys.find((k) => k.id === "b")?.led;
    const space = mockKeyboards()[0]?.geometry?.keys.find((k) => k.id === "space")?.led;
    // `?mock=kind&job=home`: Page Down has another job (mockGuide.ts).
    if (new URLSearchParams(location.search).has("job")) {
      const down = mockKeyboards()[0]?.geometry?.keys.find((k) => k.hid === 0x4e)?.led ?? 0;
      return import("./mockGuide").then(({ pageDown }) => ({ ...mockKeymap, base: { ...mockKeymap.base, assignments: pageDown ? [{ led: down, action: pageDown }] : [] } }));
    }
    return Promise.resolve(
      mockAaRecords(mockKeymap, (s) => ({
        ...s,
        base: { ...s.base, fixed: b === undefined ? [] : [b] },
        fn: { ...s.fn, builtin: space === undefined ? [] : [space] },
      })),
    );
  }
  return invoke<KeymapState>("keymap_state", { recordId });
}

/**
 * Write one whole keymap layer (flash write); keys not listed go back to
 * the default. Resolves with the app's updated record. `base`: the
 * record's `source` the change was made against ("AA": refused when the
 * keys changed on the keyboard since; `null` for the "04 xx" family).
 */
export function applyKeymap(
  layer: KeymapLayer,
  assignments: KeyAssignment[],
  base: string | null,
  skipKeyCheck = false,
): Promise<KeymapState> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(700);
      mockHeldKeys(skipKeyCheck);
      if (base !== null && base !== mockSource) {
        throw new Error("the keyboard's keys changed in another program since Keymotion read them; nothing was written");
      }
      mockKeymap = { ...mockKeymap, [layer]: { assignments, writtenMs: Date.now(), fixed: [], builtin: [], pinned: [], unsure: false } };
      mockGiveKeys(layer, assignments);
      mockSaved("keymap");
      return getKeymapState("");
    }
    return serial(() => invoke<KeymapState>("apply_keymap", { layer, assignments, base, skipKeyCheck }));
  });
}

// ------------------------------------------------------------------ keyboard settings

// Browser-only stand-in for the app's record of the settings page.
let mockKeyboardSettings: KeyboardSettingsState = {
  settings: { sleep: "5min", responseLevel: 2, lockWindowsKey: false, lockAltF4: false, lockAltTab: false },
  source: "default",
  writtenMs: null,
};

/** Browser preview only: what the AK980 PRO on firmware 3.01 holds, and what
 *  it held before the guide's try. */
let mockHeld: OwnSettings = { sleep: 5, responseLevel: 2 };
let mockHeldBefore: OwnSettings | null = null;
/** Browser preview only: `?cut`, a change of them was cut off; `?cut=other`:
 *  maybe on another keyboard of the model; `?cut=odd`: what is there isn't
 *  what that leaves. */
let mockCut: string | null = new URLSearchParams(location.search).get("cut");

/** As the backend offers them (dto.rs `SettingsOffer::read`). `?stays`: what
 *  it holds is what the guide left before a firmware update. */
function mockOffer(): SettingsOffer {
  const query = new URLSearchParams(location.search);
  const wireless = !query.has("nosleep");
  const held = mockHeld;
  const guide = wireless ? { ...held, sleep: held.sleep === 1 ? 2 : 1 } : { ...held, responseLevel: held.responseLevel === 5 ? 4 : 5 };
  const sleep = wireless ? [...new Set([0, 1, 5, 10, 20, 30, held.sleep])].sort((a, b) => a - b) : [];
  return { sleep, usual: held, held, guide, ...(query.has("stays") && { stays: held }) };
}

/** What the app last wrote to the settings page (sleep, key response, key
 *  locks) of the keyboards with this record id; AJAZZ's defaults when it
 *  never did (`source`). The keyboard cannot report them. */
export function getKeyboardSettings(recordId: string): Promise<KeyboardSettingsState> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve(mockKeyboardSettings);
  return invoke<KeyboardSettingsState>("keyboard_settings_state", { recordId });
}

/** The guide tries the keyboard's own settings (flash write): what was last
 *  saved from here is put aside and goes back when its step is answered or
 *  left. */
export function tryKeyboardSettings(): Promise<void> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(500);
      if (new URLSearchParams(location.search).has("failSettings")) throw new Error("no echo after command 04 02");
      mockTrial.settings = "set";
      if (mockAa()) {
        [mockHeldBefore, mockHeld] = [mockHeld, mockOffer().guide!];
        mockSaved("settings");
      }
      mockEmitKeyboards();
      return;
    }
    return serial(() => invoke("try_keyboard_settings"));
  });
}

/** A change of its own settings was cut off: put back what the keyboard held
 *  before the one made `atMs` (flash write, read back). */
export function putSettingsBack(atMs: number): Promise<void> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(500);
      if (new URLSearchParams(location.search).has("failSettings")) throw new Error("the keyboard settings read back differs from what was written");
      mockCut = null;
      mockEmitKeyboards();
      return;
    }
    return serial(() => invoke("put_settings_back", { atMs }));
  });
}

/** Set the sleep time or key response time of a keyboard that says what it
 *  holds (flash write, read back): it says so in the next keyboard list. What
 *  isn't chosen stays, or goes back to what it was before the guide's try. */
export function writeHeldSettings(choice: OwnChoice): Promise<void> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(500);
      if (new URLSearchParams(location.search).has("failSettings")) throw new Error("the keyboard settings read back differs from what was written");
      mockHeld = { ...(mockTrial.settings === "set" ? mockHeldBefore : null) ?? mockHeld, ...choice };
      mockHeldBefore = mockTrial.settings = null;
      mockSaved("settings");
      mockEmitKeyboards();
      return;
    }
    return serial(() => invoke("write_held_settings", { choice }));
  });
}

/** Write the whole settings page (flash write); the keyboard confirms it by
 *  the byte sum it echoes. Resolves with the app's updated record. */
export function writeKeyboardSettings(settings: KeyboardSettings): Promise<KeyboardSettingsState> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(500);
      if (new URLSearchParams(location.search).has("failSettings")) throw new Error("no echo after command 04 02");
      mockKeyboardSettings = { settings, source: "written", writtenMs: Date.now() };
      return mockKeyboardSettings;
    }
    return serial(() => invoke<KeyboardSettingsState>("write_keyboard_settings", { settings }));
  });
}

/** `?held=Ctrl`: the "04 xx" keyboard's save finds that key held (device.rs
 *  `STUCK_KEYS`) until "Save anyway". */
function mockHeldKeys(skip: boolean) {
  const held = new URLSearchParams(location.search).get("held");
  if (held && !skip) {
    throw new Error(`a key looks held, so nothing was written: a macro may be playing on the keyboard (${held})`);
  }
}

// ------------------------------------------------------------------ macros

// Browser-only stand-in for the app's macro record.
let mockMacros: MacrosState = {
  slots: [],
  writtenMs: null,
  budget: 0xa8c,
  maxSlots: 100,
  minDelayMs: 10,
  maxName: 40,
  fixed: [],
  readMs: null,
  source: null,
  unsure: false,
};

/** The macros of the keyboards with this record id
 *  (`KeyboardInfo.recordId`), with the keyboard's limits: what the app last
 *  wrote ("04 xx"), or what the keyboard itself holds ("AA", `readMs`). */
export function getMacrosState(recordId: string): Promise<MacrosState> {
  if (import.meta.env.DEV && !inTauri) {
    return Promise.resolve(mockAaRecords(mockMacros, (s) => ({ ...s, fixed: [{ slot: 1, steps: 6 }] })));
  }
  return invoke<MacrosState>("macros_state", { recordId });
}

/**
 * Write every macro (flash write); slot `i` is macro `i`, `null` leaves a
 * slot unused. Resolves with the app's updated record. `base`: as for
 * `applyKeymap`.
 */
export function applyMacros(slots: (MacroInfo | null)[], base: string | null, skipKeyCheck = false): Promise<MacrosState> {
  return flashWrite(async () => {
    if (import.meta.env.DEV && !inTauri) {
      await mockDelay(600);
      mockHeldKeys(skipKeyCheck);
      if (base !== null && base !== mockSource) {
        throw new Error("the keyboard's macros changed in another program since Keymotion read them; nothing was written");
      }
      while (slots.length && slots[slots.length - 1] === null) slots = slots.slice(0, -1);
      mockMacros = { ...mockMacros, slots, writtenMs: Date.now() };
      mockSaved("macros");
      return getMacrosState("");
    }
    return serial(() => invoke<MacrosState>("apply_macros", { slots, base, skipKeyCheck }));
  });
}

// ------------------------------------------------------------- calibration

const MOCK_CALIBRATION: CalibrationInfo = {
  current: { gamma: [2.2, 2.2, 2.2], gain: [1, 1, 1] },
  factory: { gamma: [2.2, 2.2, 2.2], gain: [1, 1, 1] },
  gammaMin: 1,
  gammaMax: 3,
};

export async function getCalibration(): Promise<CalibrationInfo> {
  if (import.meta.env.DEV && !inTauri) return MOCK_CALIBRATION;
  return invoke<CalibrationInfo>("calibration");
}

// Previews while a slider moves: only the newest value is sent.
let pendingCalibration: Calibration | null = null;
let calibrationInFlight = false;

/**
 * Use `calibration` at once. With `persist` it is also saved to disk and
 * the promise reports whether saving worked; previews are coalesced.
 */
export function setCalibration(calibration: Calibration, persist: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return persist ? mockDelay(120) : Promise.resolve();
  if (persist) return serial(() => invoke<void>("set_calibration", { calibration, persist: true }));
  pendingCalibration = calibration;
  if (calibrationInFlight) return Promise.resolve();
  calibrationInFlight = true;
  return serial(async () => {
    try {
      while (pendingCalibration) {
        const next = pendingCalibration;
        pendingCalibration = null;
        await invoke("set_calibration", { calibration: next, persist: false });
      }
    } finally {
      calibrationInFlight = false;
    }
  });
}

// ---------------------------------------------------- data and diagnostics

/** The Lighting page's saved state (lighting.ts owns the fields); `null` when none was saved yet. */
export async function lightingLoad(): Promise<Record<string, unknown> | null> {
  if (import.meta.env.DEV && !inTauri) {
    try {
      const raw = localStorage.getItem(MOCK_LIGHTING);
      return raw ? (JSON.parse(raw) as Record<string, unknown>) : null;
    } catch {
      return null;
    }
  }
  return invoke<Record<string, unknown> | null>("lighting_state");
}

export async function lightingSave(state: Record<string, unknown>): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    try {
      localStorage.setItem(MOCK_LIGHTING, JSON.stringify(state));
    } catch {
      /* browser preview only */
    }
    return;
  }
  await invoke("lighting_save", { state });
}

const MOCK_LIGHTING = "ks.mock.lighting";

/** Put a UI failure into the app's log (the backend removes addresses). */
export function logUiError(message: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve();
  return invoke<void>("log_ui_error", { message }).catch(() => undefined);
}

/** The diagnostics report as plain text (versions, keyboards, last log
 *  lines). A problem report passes what happened (`context`) for the top. */
export async function getDiagnostics(language: string, context?: string): Promise<string> {
  if (import.meta.env.DEV && !inTauri) {
    // Shaped like the real report (app/src-tauri/src/diagnostics.rs), with
    // made-up values, so previews and screenshots look right.
    await mockDelay(150);
    const what = context ? `\n\nWhat happened:\n  ${context.split("\n").join("\n  ")}` : "";
    // `?mock=aa769` or `aa8802`: the "AA" keyboard's section, as the
    // simulator gives it (app/src-tauri/src/aa.rs `AaDriver::diagnostics`).
    const aa = mockAa();
    const saved = (Object.keys(mockReadBack) as (keyof AaReadBack)[]).filter((k) => mockReadBack[k] !== null);
    const names: Record<keyof AaReadBack, string> = {
      effect: "effect",
      perKey: "per-key colours",
      keymap: "keymap",
      macros: "macros",
      restore: "restore", settings: "its own settings",
    };
    const aaSection = aa
      ? [
          "",
          '"AA" keyboard:',
          `  ${aa.modelId}.aa on USB ${aa.pid}, firmware ${aa.firmware}`,
          `  parsed: vid 0C45 pid ${aa.pid} version ${aa.release} product ${aa.productCode.toString(16).toUpperCase().padStart(4, "0")} work mode 0 battery 100 charge 2 macro space 3072 tft frames 146`,
          "  effect (0x13, 16 bytes, full, 10 non-zero): 01 FF FF FF FF 00 00 00 01 05 03 00 00 00 AA 55 = mode 1, colour FF FF FF, colour mode 1, brightness 5, speed 3, direction 0",
          "  per-key table (0x14, 512 bytes, full, 129 non-zero): 128 entries, 1 all zero; byte 0 = its index in 128 of 128 entries",
          "  full read: done, passed the sanity check",
          "  writes: allowed",
          `  saves read back as written since connected: ${saved.map((k) => names[k]).join(", ") || "none yet"}`,
          "  unexpected replies: 0, resets reported: 0, another program suspected: false",
          `  backup: ${mockAaBackupFile(aa)}`,
        ]
      : [];
    const keyboard = aa
      ? `  ${aa.name} (${aa.modelId}), usb, firmware ${aa.firmware}, product "${aa.product}"`
      : '  AJAZZ AK980 PRO (ajazz-ak980-pro), usb, firmware 1.06, product "AK980 PRO"';
    return [
      "Keymotion diagnostics",
      `Created: ${new Date().toISOString().replace(/\.\d{3}Z$/, "Z")}`,
      `App version: ${__APP_VERSION__}`,
      "Windows: Windows 11 Home 25H2 (build 26200.7171)",
      "Processor: x64",
      "WebView2: 142.0.3595.80",
      `UI language: ${language}${what}`,
      "",
      "Keyboards:",
      keyboard,
      ...aaSection,
      "",
      "Data files:",
      "  lighting.json (2.1 KB)",
      "  settings.json (1.4 KB)",
      "",
      "Last 3 log lines (addresses, user names and names of Bluetooth devices removed):",
      "2026-11-12T10:14:58Z  INFO keyboard connected model=ajazz-ak980-pro connection=usb",
      "2026-11-12T10:15:02Z  INFO lighting saved mode=wave brightness=4",
      "2026-11-12T10:15:40Z  INFO clock set",
      "",
    ].join("\n");
  }
  return invoke<string>("diagnostics_report", { language, context: context ?? null });
}

// ------------------------------------------------------- reporting problems

const ISSUE_PAGE = "https://github.com/cebersaban44-rgb/keymotion/issues/new";

/** Open a new issue on the project's GitHub page with its form; the title
 *  and (for a keyboard) the model are filled in. */
export async function openIssue(kind: IssueKind, title: string, model?: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    const q = new URLSearchParams({ template: `${kind}.yml` });
    if (title.trim()) q.set("title", title.trim());
    if (model?.trim()) q.set("model", model.trim());
    window.open(`${ISSUE_PAGE}?${q}`, "_blank", "noopener");
    return;
  }
  await invoke("open_issue", { kind, title, model: model ?? null });
}

/** The newest crash note from an earlier run not offered yet. */
export async function crashPending(): Promise<CrashNote | null> {
  if (import.meta.env.DEV && !inTauri) {
    if (!new URLSearchParams(location.search).has("crash")) return null;
    return {
      name: "crash-2026-11-12-101500.txt",
      text: `Crash note\nVersion: ${__APP_VERSION__}\nTime: 2026-11-12T10:15:00+03:00\nThread: device-actor\nLocation: src\\device.rs:812:9\nMessage: browser preview crash\n`,
    };
  }
  return invoke<CrashNote | null>("crash_pending");
}

/** The crash note `name` was offered: it isn't again. */
export async function crashSeen(name: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("crash_seen", { name });
}

/** An unsupported keyboard as the backend describes it, for the mocks. */
export function mockUnsupported(id: string, name: string | null, more: Partial<UnsupportedKeyboard> = {}): UnsupportedKeyboard {
  return {
    id,
    name,
    firmware: "1.09",
    receiver: false,
    receiverOf: null,
    family: false,
    knownKind: false,
    tellsItself: false,
    makersPage: null,
    ajazzName: null,
    ajazz: true,
    aaShaped: false,
    identity: null,
    identityFailed: false,
    fingerprint: "0".repeat(64),
    choices: [],
    waiting: null,
    ...more,
  };
}

/** `?unsupported`: an AK820 PRO (an AJAZZ name on the AK980's ids);
 *  `?unsupported=aa`: AJAZZ's MK87, built like the newer keyboards (its
 *  identity can be read), known to AJAZZ's own list; `?unsupported=other`:
 *  another brand's receiver-less board. */
const MOCK_UNSUPPORTED: UnsupportedKeyboard[] = [mockUnsupported("0C45:8009:usb", "SONiX AK820 PRO", { ajazzName: "AK820 Pro" })];
const MOCK_AA_UNSUPPORTED: UnsupportedKeyboard[] = [
  mockUnsupported("0C45:8047:usb", "AJAZZ KEYBOARD", { firmware: "1.19", ajazzName: "MK87", aaShaped: true }),
];
/** `?unsupported=kind`: a keyboard of a family Keymotion recognizes and
 *  doesn't drive yet. */
const MOCK_KIND: UnsupportedKeyboard[] = [mockUnsupported("1A2C:A036:usb", "AK820MAX", { firmware: "0.37", knownKind: true, tellsItself: true, makersPage: "https://ajazz.shinetek-ic.net/" })];
const MOCK_OTHER_BRAND: UnsupportedKeyboard[] = [mockUnsupported("0C45:4002:usb", "USB Keyboard", { ajazz: false })];
/** `?unsupported=receiver`: a 2.4 GHz receiver that doesn't say which
 *  keyboard it belongs to, as AULA and EPOMAKER sell it; `receiver-named`:
 *  one that does (an owner's report); `bluetooth`: a keyboard Keymotion only
 *  sees over Bluetooth. `__ksMockPlug` connects a cable meanwhile: "usb" (or
 *  another `?mock=`), or "unknown", a keyboard Keymotion doesn't know. */
const MOCK_RECEIVER: UnsupportedKeyboard[] = [mockUnsupported("05AC:024F:usb", "2.4G Dongle", { receiver: true, ajazz: false, firmware: "1.38" })];
const MOCK_NAMED_RECEIVER: UnsupportedKeyboard[] = [
  mockUnsupported("05AC:024F:usb", "AJAZZ AK820 MAX 2.4G", { receiver: true, receiverOf: "AJAZZ AK820 MAX", firmware: "1.38" }),
];
const MOCK_BLUETOOTH: UnsupportedKeyboard[] = [mockUnsupported("0C45:FEFE:bluetooth", "AK820-1", { firmware: "1.38" })];
const MOCK_PLUGGED: UnsupportedKeyboard = mockUnsupported("1A2C:6E81:usb", "Gaming Keyboard", { ajazz: false, fingerprint: "9".repeat(64) });
let mockPlugged: string | null = null;
const mockUnsupportedListeners = new Set<(list: UnsupportedKeyboard[]) => void>();
if (import.meta.env.DEV && !inTauri) {
  // With the page, not with the guide's first step: a cable that comes out, or
  // an end-to-end check, can be there before.
  if (new URLSearchParams(location.search).get("mock") === "kind") void import("./mockGuide");
  (window as unknown as { __ksMockPlug: (what: string | null) => void }).__ksMockPlug = (what) => {
    mockPlugged = what;
    if (what === "none") void import("./mockGuide").then((m) => m.unplugged());
    const list = mockKeyboards();
    mockKeyboardListeners.forEach((cb) => cb(list));
    void getUnsupportedKeyboards().then((unknown) => mockUnsupportedListeners.forEach((cb) => cb(unknown)));
  };
}
/** An AK980 PRO the backend doesn't take, and no supported keyboard:
 *  `?mock=newfw` on an AJAZZ firmware Keymotion doesn't know yet, as
 *  0C45:8029 with the new firmware's screen channel (usage page 0xFF67);
 *  `?mock=old-8009` on the old firmware but not taken (no 0xFF67: the
 *  generic card). Firmware 769 (3.01) and the AK980 V2 PRO are supported
 *  keyboards now: `?mock=aa769`, `?mock=aa8802`. */
const MOCK_AK980: Record<string, { id: string; release: string; pages: string[] }> = {
  newfw: { id: "0C45:8029:usb", release: "0302", pages: ["0001", "000C", "FF67", "FF68"] },
  "old-8009": { id: "0C45:8009:usb", release: "0106", pages: ["0001", "000C", "FF13"] },
};
/** `?mock=family`: a keyboard without a model file of a command family
 *  Keymotion knows (an AULA S75 Pro on the cable, as its owner reported it,
 *  December 2026); `&noclock`: one without a screen. */
const MOCK_FAMILY: UnsupportedKeyboard[] = [
  mockUnsupported("0C45:800A:usb", "AULA-S75Pro", { family: true, ajazz: false, fingerprint: "f".repeat(64) }),
];
/** `?unsupported=choose`: a keyboard that only says "Gaming Keyboard", with
 *  two it may be; `?mock=family&choose`: the same for one whose light
 *  effects work already; `&one`: a single one. */
const mockChoices = (): KeyboardChoice[] => {
  const choice = (modelId: string, name: string, geometry: GeometryInfo, screen: [number, number] | null, ask: number[], lacks: number[]): KeyboardChoice => ({
    modelId,
    name,
    keyCount: geometry.keys.length,
    screen: screen && { width: screen[0], height: screen[1], verified: false },
    geometry,
    magnetic: false,
    ask,
    lacks,
  });
  const all = [
    choice("choice-large", "Womier M90", ak980Geometry as GeometryInfo, [160, 96], [0x58, 0x5b, 0x57], []),
    choice("choice-small", "Womier SK80 PRO", f75Geometry as GeometryInfo, [128, 128], [0x4d, 0x4e, 0x4b], [0x58, 0xe4]),
  ];
  return new URLSearchParams(location.search).has("one") ? all.slice(0, 1) : all;
};
const mockFamily = () => new URLSearchParams(location.search).get("mock") === "family";
const mockAk980 = () => MOCK_AK980[new URLSearchParams(location.search).get("mock") ?? ""];

/** Keyboards that look like SONiX or AJAZZ ones but aren't supported yet. */
export async function getUnsupportedKeyboards(): Promise<UnsupportedKeyboard[]> {
  if (import.meta.env.DEV && !inTauri) {
    const ak980 = mockAk980();
    if (ak980) return [mockUnsupported(ak980.id, "AK980 PRO", { ajazzName: "AK980 PRO" })];
    const q = new URLSearchParams(location.search);
    if (mockFamily()) return q.has("choose") ? MOCK_FAMILY.map((k) => ({ ...k, name: "Gaming Keyboard", choices: mockChoices() })) : MOCK_FAMILY;
    if (q.get("unsupported") === "choose") {
      return [mockUnsupported("05AC:024F:usb", "Gaming Keyboard", { ajazz: false, fingerprint: "c".repeat(64), choices: mockChoices() })];
    }
    const plugged = mockPlugged === "unknown" ? [MOCK_PLUGGED] : [];
    if (q.get("unsupported") === "receiver") return [...MOCK_RECEIVER, ...plugged];
    if (q.get("unsupported") === "receiver-named") return [...MOCK_NAMED_RECEIVER, ...plugged];
    if (q.get("unsupported") === "bluetooth") return [...MOCK_BLUETOOTH, ...plugged];
    if (q.get("unsupported") === "aa") return MOCK_AA_UNSUPPORTED;
    if (q.get("unsupported") === "other") return MOCK_OTHER_BRAND;
    if (q.get("unsupported") === "kind") return MOCK_KIND;
    return q.has("unsupported") ? MOCK_UNSUPPORTED : [];
  }
  return invoke<UnsupportedKeyboard[]>("unsupported_keyboards");
}

export async function onUnsupportedChanged(cb: (list: UnsupportedKeyboard[]) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    mockUnsupportedListeners.add(cb);
    return () => {
      mockUnsupportedListeners.delete(cb);
    };
  }
  return listen<UnsupportedKeyboard[]>("unsupported-keyboards-changed", (e) => cb(e.payload));
}

/** Read an unsupported "AA"-shaped keyboard's identity (its device
 *  information, one read and nothing else), because the user asked on its
 *  card. */
export async function readIdentity(id: string): Promise<IdentityInfo> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(600);
    return { modelCode: 18, makerCode: 1, vid: 0x0c45, pid: 0x8047, firmware: "1.19", screen: true, frameLimit: 146, firmwareStatus: 0, ajazzName: "MK87", maker: "AJAZZ" };
  }
  return invoke<IdentityInfo>("unsupported_read_identity", { id });
}

/** Ask an unsupported keyboard of a kind Keymotion recognizes what it is,
 *  because its owner is sending its details: questions only. The answers are
 *  in the text they read before sending it. */
export async function askUnsupported(id: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return mockDelay(600);
  await invoke("unsupported_ask", { id });
}

/** Open `page`, AJAZZ's own for a keyboard, in the browser. The backend goes
 *  by the keyboard: an unsupported one's id, a listed one's key. */
export async function openMakersPage(id: string, page: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    window.open(page, "_blank", "noopener");
    return;
  }
  await invoke("open_makers_page", { id });
}

/** The user picked `model`, one of the choices of the unsupported keyboard
 *  `id`. Nothing is sent to the keyboard. */
export async function chooseKeyboard(id: string, model: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return mockDelay(300);
  await invoke("keyboard_choose", { id, model });
}

/** Take the pick of `model` back: the keyboard is asked about again. */
export async function unchooseKeyboard(model: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return mockDelay(300);
  await invoke("keyboard_unchoose", { model });
}

/** The guide shows `step` (or none) on the keyboard `key`: on a model
 *  nobody tried, that way of writing is open while it does. In order, or
 *  quick clicks could leave the backend at a step that was only passed by. */
export async function trialTry(key: string, step: UnlockStep | null): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    if (mockTrial.trying !== step) mockTrial.done = null;
    mockTrial.trying = step;
    if (step !== "settings") mockSettingsBack();
    mockEmitKeyboards();
    return;
  }
  return serial(() => invoke("trial_try", { key, step }));
}

/** One thing the test guide has the keyboard `key` do (guide.rs). Answers
 *  when it is finished. */
export async function guideStep(key: string, action: GuideAction): Promise<GuideAnswer> {
  if (import.meta.env.DEV && !inTauri) return (await import("./mockGuide")).step(action);
  return invoke<GuideAnswer>("guide_step", { key, action });
}

/** End what runs of the guide, and put back what it changed. */
export async function guideStop(key: string): Promise<GuideAnswer> {
  if (import.meta.env.DEV && !inTauri) return (await import("./mockGuide")).stop();
  return invoke<GuideAnswer>("guide_stop", { key });
}

/** What the owner of the keyboard `key` saw in one of the guide's two looks at
 *  a live light (`live-alone`: `returns`, `live-unplug`: `kept`); the light
 *  from before goes back. `not-now`: that look wasn't had. */
export async function guideLightAnswer(key: string, trial: LightTrial, answer: LightSeen): Promise<GuideAnswer> {
  if (import.meta.env.DEV && !inTauri) return (await import("./mockGuide")).lightAnswer(trial, answer);
  return invoke<GuideAnswer>("guide_light_answer", { key, trial, answer });
}

/** Reminder, calendar and agent lights come on by themselves, where they cost
 *  writes (`KeyboardInfo.alertLights`). */
export async function setAlertLights(on: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    (await import("./mockBoard")).setMockAlertLights(on);
    for (const cb of mockKeyboardListeners) cb(mockKeyboards());
    return;
  }
  return invoke<void>("set_alert_lights", { on });
}

/** The lights the owner of the keyboard `key` may have, to pick from. */
export async function guideLights(key: string): Promise<EffectRequest[]> {
  if (import.meta.env.DEV && !inTauri) return (await import("./mockGuide")).lights();
  return invoke<EffectRequest[]>("guide_lights", { key });
}

/** The answer to a guide step on the keyboard `key` ("Worked" keeps the
 *  way of writing open on a model nobody tried). */
export async function trialAnswer(key: string, step: UnlockStep, answer: StepAnswer): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    if (answer.result === "worked") {
      mockTrial.open.add(step);
      mockTrial.failed.delete(step);
    } else {
      mockTrial.open.delete(step);
      if (answer.result === "failed") mockTrial.failed.add(step);
    }
    if (step === "settings") mockSettingsBack();
    mockEmitKeyboards();
    return;
  }
  return serial(() => invoke("trial_answer", { key, step, answer }));
}

/** Unlocks from the 1.4.0 beta's guide, brought in once. */
export async function trialBringIn(key: string, steps: UnlockStep[]): Promise<boolean> {
  if (import.meta.env.DEV && !inTauri) return false;
  return invoke<boolean>("trial_bring_in", { key, steps });
}

/** A support request for an unsupported keyboard: versions, its ids, names
 *  and HID descriptions (read from Windows, nothing is sent to it). */
export async function unsupportedReport(id: string): Promise<string> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(200);
    const ak980 = mockAk980();
    if (ak980 && id === ak980.id) {
      const [vid, pid] = id.split(":");
      const pages = ak980.pages.map((p, i) => `  ${i + 1}. usage page 0x${p}, usage 0x0001, interface ${i}`);
      return `Keymotion keyboard support request\nApp version: ${__APP_VERSION__}\n\nKeyboard: AK980 PRO\nMaker: SONiX\nUSB ids: VID ${vid}, PID ${pid}, release 0x${ak980.release}\nConnection: USB\n\nCollections (${pages.length}):\n${pages.join("\n")}\n`;
    }
    const receiver = id === MOCK_PLUGGED.id ? undefined : (await getUnsupportedKeyboards()).find((k) => k.receiver && k.id === id);
    if (receiver) {
      // As the backend notes it (diagnostics.rs `keyboard_details`).
      const [vid, pid] = id.split(":");
      const note = receiver.receiver ? " (looks like a 2.4 GHz receiver)" : "";
      return `Keymotion keyboard support request\nApp version: ${__APP_VERSION__}\nWindows: Windows 11 Home 25H2 (build 26200.7171)\nProcessor: x64\n\nKeyboard: ${receiver.name}${note}\nMaker: SONiX\nUSB ids: VID ${vid}, PID ${pid}, release 0x0100\nConnection: USB\n\nCollections (2):\n  1. usage page 0x0001, usage 0x0006 (keyboard), interface 0\n     descriptor, 4 bytes:\n     05 01 09 06\n  2. usage page 0x000C, usage 0x0001, interface 1\n     descriptor, 4 bytes:\n     05 0C 09 01\n`;
    }
    return `Keymotion keyboard support request\nApp version: ${__APP_VERSION__}\n\nKeyboard: SONiX AK820 PRO\nUSB ids: ${id}\n\nCollections (1):\n  1. usage page 0x0001, usage 0x0006 (keyboard)\n     descriptor, 4 bytes:\n     05 01 09 06\n`;
  }
  return invoke<string>("unsupported_report", { id });
}

/** Open the app's log or data folder in Explorer. */
export async function openFolder(folder: AppFolder): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("open_folder", { folder });
}

/**
 * Write a backup file into the Downloads folder. Calendar addresses go in
 * only with `withAddresses`. In the browser preview the file downloads.
 */
export async function exportBackup(withAddresses: boolean, fileName: string): Promise<BackupExported> {
  if (import.meta.env.DEV && !inTauri) {
    const lighting = await lightingLoad();
    const backup = { kind: "kb-backup", version: 1, createdMs: Date.now(), appVersion: __APP_VERSION__, lighting };
    const url = URL.createObjectURL(new Blob([JSON.stringify(backup, null, 2)], { type: "application/json" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: `${fileName}.json` });
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    return { file: `${fileName}.json`, inDownloads: true };
  }
  return invoke<BackupExported>("backup_export", { withAddresses, fileName });
}

/** Show the last exported file in Explorer. */
export async function revealExport(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("backup_reveal");
}

// Browser-only stand-in for the backup waiting to be imported.
let mockPending: Record<string, unknown> | null = null;

/** Read and check a backup file; it waits for `importBackup`. Nothing changes yet. */
export async function inspectBackup(bytes: ArrayBuffer): Promise<BackupSummary> {
  if (import.meta.env.DEV && !inTauri) return mockInspect(bytes);
  return invoke<BackupSummary>("backup_inspect", bytes);
}

/** Restore the chosen parts of the inspected backup. Nothing is written to the keyboard. */
export async function importBackup(sections: BackupSection[]): Promise<BackupImported> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(300);
    const lighting = mockPending?.lighting;
    if (sections.includes("lighting") && lighting && typeof lighting === "object") {
      const local = (await lightingLoad()) ?? {};
      const tab = (lighting as Record<string, unknown>).tab;
      await lightingSave({
        ...(lighting as Record<string, unknown>),
        appliedEffect: local.appliedEffect ?? null,
        savedPerKey: local.savedPerKey ?? null,
        draft: tab === "per-key" ? "per-key" : "effect",
      });
    }
    mockPending = null;
    return { keymaps: [], macros: [], failed: [], skipped: 0, actionsOff: 0, actionKeys: 0 };
  }
  return invoke<BackupImported>("backup_import", { sections });
}

/** Forget the inspected backup. */
export async function cancelImport(): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    mockPending = null;
    return;
  }
  await invoke("backup_cancel");
}

/** Browser preview: the same checks and counts as backup.rs, roughly. */
async function mockInspect(bytes: ArrayBuffer): Promise<BackupSummary> {
  await mockDelay(200);
  let b: Record<string, unknown>;
  try {
    b = JSON.parse(new TextDecoder().decode(bytes).replace(/^\uFEFF/, "")) as Record<string, unknown>;
  } catch {
    throw new Error("not a backup");
  }
  if (!b || b.kind !== "kb-backup") throw new Error("not a backup");
  if (typeof b.version !== "number") throw new Error("backup damaged");
  if (b.version > 1) throw new Error("backup from a newer version");
  const sections: BackupSummary["sections"] = [];
  const list = (v: unknown, key: string) => {
    const x = v && typeof v === "object" ? (v as Record<string, unknown>)[key] : undefined;
    return Array.isArray(x) ? x.length : 0;
  };
  // Keymaps and macros count only when something was written (as in Rust).
  const models = (v: unknown) =>
    Object.values(((v ?? {}) as { models?: Record<string, Record<string, unknown>> }).models ?? {});
  const written = (l: unknown) => !!l && typeof l === "object" && (l as { writtenMs?: unknown }).writtenMs != null;
  const layers = models(b.keymaps).flatMap((m) => [m.base, m.fn]).filter(written).length;
  const macroModels = models(b.macros);
  if (b.lighting) sections.push({ section: "lighting", count: 0 });
  if (layers > 0) sections.push({ section: "keymap", count: layers });
  if (macroModels.some(written)) {
    const count = macroModels.reduce((n, m) => n + (Array.isArray(m.slots) ? m.slots.filter(Boolean).length : 0), 0);
    sections.push({ section: "macros", count });
  }
  if (list(b.screen, "items")) sections.push({ section: "screen", count: list(b.screen, "items") });
  if (b.calibration) sections.push({ section: "calibration", count: 0 });
  if (b.clock) sections.push({ section: "clock", count: 0 });
  if (b.pomodoro) sections.push({ section: "focus", count: 0 });
  if (b.gauges) sections.push({ section: "gauges", count: 0 });
  if (b.music) sections.push({ section: "music", count: 0 });
  if (b.reminders) sections.push({ section: "reminders", count: list(b.reminders, "reminders") });
  if (b.calendar) sections.push({ section: "calendar", count: list(b.calendar, "sources") });
  if (list(b.profiles, "profiles")) sections.push({ section: "profiles", count: list(b.profiles, "profiles") });
  mockPending = b;
  const here = new Set(mockProfiles().map((p) => p.id));
  const theirs = (b.profiles as { profiles?: { id?: string }[] } | undefined)?.profiles ?? [];
  return {
    createdMs: typeof b.createdMs === "number" ? b.createdMs : 0,
    appVersion: typeof b.appVersion === "string" ? b.appVersion : "",
    sections,
    screenNew: list(b.screen, "items"),
    profilesNew: theirs.filter((p) => !here.has(p.id ?? "")).length,
  };
}

// ------------------------------------------------------------------- inbox

const EVENT_INBOX_CHANGED = "inbox://changed";

/** The inbox's messages in `lang` (the UI language), how many are unread,
 *  and its settings. */
export async function inboxState(lang: string): Promise<InboxState> {
  if (import.meta.env.DEV && !inTauri) return mockInboxState();
  return invoke<InboxState>("inbox_state", { lang });
}

/** Mark a message read or unread. */
export async function inboxMark(id: string, read: boolean, lang: string): Promise<InboxState> {
  if (import.meta.env.DEV && !inTauri) {
    mockInboxItem(id).read = read;
    return mockInboxState();
  }
  return invoke<InboxState>("inbox_mark", { id, read, lang });
}

/** Remove a message from this computer's inbox. */
export async function inboxRemove(id: string, lang: string): Promise<InboxState> {
  if (import.meta.env.DEV && !inTauri) {
    const data = mockInboxData();
    mockInboxItem(id);
    data.items = data.items.filter((i) => i.id !== id);
    return mockInboxState();
  }
  return invoke<InboxState>("inbox_remove", { id, lang });
}

/** Send (or change) a survey answer: the options chosen and the comment,
 *  with the device number. Only the Send button calls this. */
export async function inboxAnswer(id: string, options: string[], comment: string | null, lang: string): Promise<InboxState> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(500);
    // The backend's error codes (messages/mod.rs `answer`), as strings.
    const item = mockInboxItem(id);
    const survey = item.survey;
    if (!survey) throw "survey unknown";
    const fail = new URLSearchParams(location.search).get("inboxFail");
    if (fail === "closed") survey.closed = true;
    if (survey.closed) throw "survey closed";
    if (fail !== null) throw MOCK_SURVEY_FAILS[fail] ?? "survey offline: test";
    const known = new Set(survey.options.map((o) => o.id));
    if (!options.length || options.some((o) => !known.has(o))) throw "survey options";
    if (survey.kind !== "multi" && options.length !== 1) throw "survey options";
    if (comment && comment.length > 500) throw "survey options";
    item.answer = { options, comment, sentMs: Date.now() };
    item.read = true;
    return mockInboxState();
  }
  return invoke<InboxState>("inbox_answer", { id, options, comment, lang });
}

/** Write back to a reply: the text goes with the reply's report. Only the
 *  Send button calls this. */
export async function inboxWrite(id: string, text: string, lang: string): Promise<InboxState> {
  if (import.meta.env.DEV && !inTauri) {
    await mockDelay(500);
    const item = mockInboxItem(id);
    const fail = new URLSearchParams(location.search).get("inboxFail");
    if (fail === "gone" || item.kind !== "reply") throw "answer gone";
    if (fail !== null) throw (MOCK_SURVEY_FAILS[fail] ?? "survey offline: test").replace(/^survey/, "answer");
    if (!text.trim()) throw "answer empty";
    item.written = [...item.written, { text: text.trim(), sentMs: Date.now() }];
    item.read = true;
    return mockInboxState();
  }
  return invoke<InboxState>("inbox_write", { id, text, lang });
}

/** Windows shows no notifications from Keymotion: turned off for it or for
 *  every app. Browser preview: `?noticesOff`. */
export async function noticesBlocked(): Promise<boolean> {
  if (import.meta.env.DEV && !inTauri) return new URLSearchParams(location.search).has("noticesOff");
  return invoke<boolean>("notices_blocked");
}

/** Settings › Inbox: announcements and surveys, the Windows notifications. */
export async function inboxSettings(settings: InboxSettings): Promise<InboxSettings> {
  if (import.meta.env.DEV && !inTauri) {
    mockInboxData().settings = { ...settings };
    return { ...settings };
  }
  return invoke<InboxSettings>("inbox_settings", { settings });
}

/** Message `id`'s card was on screen; without an id, the inbox itself is in
 *  front. `known`: the user closed the card or has the inbox in front, so no
 *  Windows notification needs to say it any more. */
export async function inboxCard(id: string | null, known: boolean): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return;
  await invoke("inbox_card", { id, known });
}

/** A message's button was pressed (counted for usage data while it is on;
 *  nothing waits for it). */
export function inboxNoteAction(id: string): void {
  if (import.meta.env.DEV && !inTauri) return;
  invoke("inbox_action", { id }).catch(console.error);
}

/** A message came, went, or was read (here or from the tray). */
export async function onInboxChanged(cb: (change: InboxChanged) => void): Promise<UnlistenFn> {
  if (import.meta.env.DEV && !inTauri) {
    mockInboxListeners.add(cb);
    return () => mockInboxListeners.delete(cb);
  }
  return listen<InboxChanged>(EVENT_INBOX_CHANGED, (e) => cb(e.payload));
}

// The browser stand-in: sample messages, kept in memory (read, removed,
// answered, the settings). `?inbox=new`: an invitation comes a moment after
// the start, with the new-message card; `?inbox=reply` (or `?reply`): a
// reply comes then; `?inbox=empty`: no messages; `?inboxFail`: sending a
// survey answer fails (no internet; `=busy`, `=closed`, `=other`, `=many`,
// `=refused` for the backend's other codes).
const MOCK_SURVEY_FAILS: Record<string, string> = {
  busy: "survey busy",
  other: "survey other account",
  many: "survey too many",
  refused: "survey refused: 400 bad answer",
};
const mockInboxListeners = new Set<(change: InboxChanged) => void>();
let mockInbox: { items: InboxItem[]; settings: InboxSettings } | null = null;

function mockInboxMessage(m: Partial<InboxItem> & Pick<InboxItem, "id" | "kind" | "title" | "body" | "publishedMs">): InboxItem {
  return { important: false, expiresMs: null, read: false, actions: [], survey: null, answer: null, reportId: null, asks: false, written: [], asksNotice: false, ...m };
}

function mockInboxData() {
  if (mockInbox) return mockInbox;
  const now = Date.now();
  const hour = 3_600_000;
  const day = 24 * hour;
  const q = new URLSearchParams(location.search);
  const later = q.get("inbox") === "new" ? "new" : q.get("inbox") === "reply" || q.has("reply") ? "reply" : null;
  const reply = mockInboxMessage({
    id: "reply:3:2",
    kind: "reply",
    title: "Reply to your report",
    body: "Fixed: the lights now come back after saving.\n\nThe fix is in version 1.4.1. Thanks for the details, they helped us repeat it.",
    publishedMs: now - 2 * hour,
    actions: [{ label: "Open report", do: "report:3" }],
    reportId: "3",
  });
  const items: InboxItem[] = [
    mockInboxMessage({
      id: "2026-12-14-next",
      kind: "survey",
      title: "What should come next?",
      body: "We're choosing what to build after 1.4.0. Pick the one you would use most; a comment helps too.",
      publishedMs: now - 5 * hour,
      survey: {
        question: "Which of these would you use most?",
        kind: "single",
        options: [
          { id: "weather", label: "Weather on the keyboard's screen" },
          { id: "game-lights", label: "Lighting for more games" },
          { id: "knob-media", label: "Music controls on the knob" },
          { id: "shared-profiles", label: "Profiles shared between computers" },
        ],
        comment: true,
        closesMs: now + 7 * day,
        closed: false,
      },
    }),
    mockInboxMessage({
      id: "2026-12-13-aula-f75-max",
      kind: "support",
      title: "AULA F75 Max is now supported",
      body: "Keymotion can now drive the AULA F75 Max: lighting, key mapping and macros.\n\nUpdate Keymotion, connect the keyboard with its USB cable and open the test guide. It checks each feature with you in about ten minutes.",
      publishedMs: now - day,
      actions: [
        { label: "Update", do: "update" },
        { label: "Open the test guide", do: "guide" },
      ],
    }),
    mockInboxMessage({
      id: "2026-12-12-fw301",
      kind: "alert",
      important: true,
      title: "Firmware 3.01: save with the cable connected",
      body: "On AJAZZ firmware 3.01 a save over the 2.4 GHz receiver can stop half way, and the keyboard keeps its old lighting.\n\nUntil a fix comes, connect the USB cable before you save lighting, keys or macros.",
      publishedMs: now - 2 * day,
      read: true,
      actions: [
        { label: "Open Connection", do: "page:connection" },
        // Hidden: not one of the project's own addresses.
        { label: "Read more", do: "url:https://example.com/firmware-301" },
      ],
    }),
    mockInboxMessage({
      id: "2026-12-10-release-140",
      kind: "news",
      title: "Keymotion 1.4.0 is here",
      body: "This version brings the inbox you are reading now, the test guide for new keyboards and support for AJAZZ firmware 3.01.\n\nThe full list of changes is on the release page.",
      publishedMs: now - 4 * day,
      read: true,
      actions: [{ label: "What's new", do: "url:https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.0" }],
    }),
  ];
  if (later !== "reply") items.unshift(reply);
  // `?inbox=asks`: a reply that asks something.
  if (q.get("inbox") === "asks") {
    items.unshift(
      mockInboxMessage({
        id: "reply:4:3",
        kind: "reply",
        title: "A question about your report",
        body: "Thanks for the details. Does your keyboard have a screen, and which keys light up when you save?",
        publishedMs: now - hour,
        actions: [{ label: "Open report", do: "report:4" }],
        reportId: "4",
        asks: true,
      }),
    );
  }
  mockInbox = { items: q.get("inbox") === "empty" ? [] : items, settings: { announcements: "on", windowsNotice: true, newsNotice: null } };
  if (later) {
    window.setTimeout(() => {
      const data = mockInboxData();
      const item =
        later === "reply"
          ? { ...reply, publishedMs: Date.now() }
          : mockInboxMessage({
              id: "2026-12-14-v2pro-invite",
              kind: "invite",
              title: "Help test the AK980 V2 PRO",
              body: "Have an AJAZZ AK980 V2 PRO? The test guide opens its features one by one as you try them, and your results help everyone with this keyboard.",
              publishedMs: Date.now(),
              actions: [{ label: "Open the test guide", do: "guide" }],
            });
      data.items.unshift(item);
      const unread = mockInboxState().unread;
      mockInboxListeners.forEach((cb) => cb({ unread, newest: { id: item.id, kind: item.kind } }));
    }, 2500);
  }
  return mockInbox;
}

function mockInboxItem(id: string): InboxItem {
  const item = mockInboxData().items.find((i) => i.id === id);
  if (!item) throw new Error(`no inbox message ${id}`);
  return item;
}

function mockInboxState(): InboxState {
  const data = mockInboxData();
  const asks = (kind: string) => data.settings.newsNotice === null && ["news", "survey", "invite"].includes(kind);
  const items = data.items.filter((i) => settingsShow(i, data.settings)).map((i) => ({ ...i, asksNotice: asks(i.kind) }));
  return structuredClone({ items, unread: items.filter((i) => !i.read).length, settings: data.settings, card: null, open: null });
}

// ---------------------------------------------------------------- profiles

/** The profiles for the keyboard of `modelId`: which one it has, what loading each would write. */
export async function getProfiles(modelId: string): Promise<ProfilesState> {
  if (import.meta.env.DEV && !inTauri) return mockProfilesState(modelId);
  return invoke<ProfilesState>("profiles_state", { modelId });
}

/** A new profile from what this computer recorded as saved on the keyboard (not the editors' drafts). */
export async function createProfile(modelId: string, name: string, parts: ProfileParts): Promise<ProfileSaved> {
  if (import.meta.env.DEV && !inTauri) return mockCreateProfile(modelId, name, parts);
  return invoke<ProfileSaved>("profiles_create", { modelId, name, parts });
}

/** The profile's own parts from what the keyboard has now. */
export async function updateProfile(modelId: string, id: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return mockUpdateProfile(modelId, id);
  await invoke("profiles_update", { modelId, id });
}

export async function renameProfile(id: string, name: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) return mockChange(id, (list, p) => {
    if (mockNameTaken(list, name, id)) throw new Error("profile name taken");
    p.name = name.trim().slice(0, 40);
  });
  await invoke("profiles_rename", { id, name });
}

/** A copy named `name` (made unique when taken). */
export async function duplicateProfile(id: string, name: string): Promise<ProfileSaved> {
  if (import.meta.env.DEV && !inTauri) {
    const source = id === MOCK_DEFAULT.id ? MOCK_DEFAULT : mockProfiles().find((p) => p.id === id);
    if (!source) throw new Error("unknown profile");
    return mockAdd({ ...structuredClone(source), name });
  }
  return invoke<ProfileSaved>("profiles_duplicate", { id, name });
}

export async function deleteProfile(id: string): Promise<void> {
  if (import.meta.env.DEV && !inTauri) {
    if (!mockProfiles().some((p) => p.id === id)) throw new Error("unknown profile");
    saveMockProfiles(mockProfiles().filter((p) => p.id !== id));
    return;
  }
  await invoke("profiles_delete", { id });
}

/** Write one profile to a file in the Downloads folder (its screen picture with it). */
export async function exportProfile(id: string, fileName: string): Promise<BackupExported> {
  if (import.meta.env.DEV && !inTauri) {
    const p = mockProfiles().find((x) => x.id === id);
    if (!p) throw new Error("unknown profile");
    const profile = { name: p.name, lighting: p.lighting, keymap: p.keymap, macros: p.macros, screen: p.screen };
    const file = { kind: "keymotion-profile", version: 1, createdMs: Date.now(), appVersion: __APP_VERSION__, profile };
    const url = URL.createObjectURL(new Blob([JSON.stringify(file, null, 2)], { type: "application/json" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: `${fileName}.json` });
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    return { file: `${fileName}.json`, inDownloads: true };
  }
  return invoke<BackupExported>("profiles_export", { id, fileName });
}

/** Add the profile in a file; it is checked whole first. */
export async function importProfile(bytes: ArrayBuffer): Promise<ProfileImported> {
  if (import.meta.env.DEV && !inTauri) return mockImportProfile(bytes);
  return invoke<ProfileImported>("profiles_import", bytes);
}

/**
 * Put one part of a profile on the keyboard (flash writes), unless it has
 * it already. The screen part is a library upload (`useScreen`).
 */
export function loadProfilePart(modelId: string, id: string, part: ProfilePart): Promise<PartLoaded> {
  return flashWrite(() =>
    import.meta.env.DEV && !inTauri
      ? mockLoadProfilePart(modelId, id, part)
      : serial(() => invoke<PartLoaded>("profiles_load", { modelId, id, part })),
  );
}

// Browser-only stand-in for profiles.rs: profiles in local storage, the
// keyboard's records from the mocks above. `?failPart=keymap` makes that
// part of a load fail, as another program on the keyboard would.

type MockLighting =
  | ({ kind: "effect" } & EffectRequest)
  | { kind: "per-key"; colors: Record<string, string>; brightness: number };

interface MockProfile {
  id: string;
  name: string;
  createdMs: number;
  updatedMs: number;
  lighting: MockLighting | null;
  keymap: { base: KeyAssignment[]; fn: KeyAssignment[] } | null;
  macros: (MacroInfo | null)[] | null;
  screen: { id: string; name: string } | null;
}

interface MockCurrent {
  lighting: MockLighting | null;
  keymap: { base: KeyAssignment[]; fn: KeyAssignment[] };
  macros: (MacroInfo | null)[];
  screen: { id: string; name: string } | null;
}

const MOCK_PROFILES = "ks.mock.profiles";
const MOCK_DEFAULT: MockProfile = {
  id: "default",
  name: "",
  createdMs: 0,
  updatedMs: 0,
  lighting: { kind: "effect", mode: 11, color: "#ff0000", rainbow: true, brightness: 5, speed: 3, direction: 0 },
  keymap: { base: [], fn: [] },
  macros: [],
  screen: null,
};

function mockProfiles(): MockProfile[] {
  try {
    const raw = localStorage.getItem(MOCK_PROFILES);
    return raw ? (JSON.parse(raw) as MockProfile[]) : [];
  } catch {
    return [];
  }
}

function saveMockProfiles(list: MockProfile[]) {
  try {
    localStorage.setItem(MOCK_PROFILES, JSON.stringify(list));
  } catch {
    /* browser preview only */
  }
}

const mockTrim = <T>(slots: (T | null)[]) => {
  const out = slots.slice();
  while (out.length && out[out.length - 1] === null) out.pop();
  return out;
};

async function mockLibrary(modelId: string): Promise<{ items: ScreenItem[]; shown: string | null }> {
  // Imported when used: screen.ts imports this module.
  const { getScreenState } = await import("./screen");
  const s = await getScreenState(modelId);
  return { items: s.items, shown: s.shown };
}

async function mockCurrent(modelId: string): Promise<MockCurrent> {
  const rec = (await lightingLoad()) ?? {};
  const saved = rec.savedPerKey as { colors?: Record<string, string>; brightness?: number } | null | undefined;
  const applied = rec.appliedEffect as EffectRequest | null | undefined;
  const lighting: MockLighting | null =
    saved && typeof saved === "object"
      ? { kind: "per-key", colors: { ...(saved.colors ?? {}) }, brightness: saved.brightness ?? 5 }
      : applied && typeof applied === "object"
        ? { kind: "effect", ...applied }
        : null;
  const lib = await mockLibrary(modelId);
  const shown = lib.items.find((i) => i.id === lib.shown);
  return {
    lighting,
    keymap: { base: mockKeymap.base.assignments, fn: mockKeymap.fn.assignments },
    macros: mockTrim(mockMacros.slots),
    screen: shown ? { id: shown.id, name: shown.name } : null,
  };
}

const sortedKeys = (l: KeyAssignment[]) => JSON.stringify([...l].sort((a, b) => a.led - b.led));

function mockSameLight(a: MockLighting, b: MockLighting | null): boolean {
  if (!b) return false;
  if (a.kind === "per-key" || b.kind === "per-key") {
    if (a.kind !== "per-key" || b.kind !== "per-key" || a.brightness !== b.brightness) return false;
    const ka = Object.keys(a.colors);
    return ka.length === Object.keys(b.colors).length && ka.every((k) => b.colors[k]?.toLowerCase() === a.colors[k]?.toLowerCase());
  }
  // As profiles.rs: the colour does not count while the rainbow is on.
  return (
    a.mode === b.mode &&
    a.rainbow === b.rainbow &&
    a.brightness === b.brightness &&
    a.speed === b.speed &&
    a.direction === b.direction &&
    (a.rainbow || a.color.toLowerCase() === b.color.toLowerCase())
  );
}

function mockMatches(p: MockProfile, part: ProfilePart, cur: MockCurrent): boolean {
  switch (part) {
    case "lighting":
      return !p.lighting || mockSameLight(p.lighting, cur.lighting);
    case "keymap":
      return !p.keymap || (["base", "fn"] as const).every((l) => sortedKeys(mockKeysAfter(p, p.keymap![l], cur)) === sortedKeys(cur.keymap[l]));
    case "macros":
      return !p.macros || JSON.stringify(mockTrim(p.macros)) === JSON.stringify(cur.macros);
    case "screen":
      return !p.screen || cur.screen?.id === p.screen.id;
  }
}

const PARTS: ProfilePart[] = ["lighting", "keymap", "macros", "screen"];

/** The stand-in keyboard has no place for this part (profiles.rs `Lacks`). */
function mockAbsent(p: MockProfile, part: ProfilePart): boolean {
  const kb = mockKeyboards().find((k) => k.connection === "usb");
  if (!kb || p[part] === null || part === "screen") return false;
  if (part === "lighting" && p.lighting?.kind === "effect" && !kb.effects.includes(p.lighting.mode)) return true;
  return !kb.features.includes(part !== "lighting" ? part : p.lighting?.kind === "per-key" ? "per-key-rgb" : "lighting");
}

function mockInfo(p: MockProfile, builtIn: boolean, cur: MockCurrent, items: ScreenItem[]): ProfileInfo {
  const has = (part: ProfilePart) => p[part] !== null;
  const item = p.screen ? items.find((i) => i.id === p.screen?.id) : undefined;
  const on = (part: ProfilePart) => mockMatches(p, part, cur);
  const differ = PARTS.filter((part) => has(part) && !on(part) && !(part === "screen" && !item));
  const toWrite = differ.filter((part) => !mockAbsent(p, part));
  return {
    id: p.id,
    name: builtIn ? "" : p.name,
    builtIn,
    createdMs: p.createdMs,
    updatedMs: p.updatedMs,
    lighting: !p.lighting
      ? null
      : p.lighting.kind === "effect"
        ? { kind: "effect", mode: p.lighting.mode, color: p.lighting.color, rainbow: p.lighting.rainbow, brightness: p.lighting.brightness }
        : { kind: "per-key", keys: Object.keys(p.lighting.colors).length, brightness: p.lighting.brightness },
    keymap: p.keymap ? p.keymap.base.length + p.keymap.fn.length : null,
    macros: p.macros ? p.macros.filter(Boolean).length : null,
    macrosGone: !p.macros || on("macros") ? 0 : cur.macros.filter((m) => m && !p.macros!.some((x) => JSON.stringify(x?.steps) === JSON.stringify(m.steps))).length,
    keysWithoutMacro: mockLost(p, toWrite, cur),
    screen: p.screen ? { id: p.screen.id, name: item?.name ?? p.screen.name, inLibrary: !!item, pages: item?.pages ?? 0 } : null,
    onKeyboard: PARTS.some(has) && PARTS.every(on),
    toWrite,
    absent: differ.filter((part) => mockAbsent(p, part)),
    otherModel: false,
  };
}

/** As profiles.rs `keys_after`: keys without those that have no macro to run
 *  once `p` is loaded. */
function mockKeysAfter(p: MockProfile, keys: KeyAssignment[], cur: MockCurrent): KeyAssignment[] {
  const slots = p.macros ?? cur.macros;
  return keys.filter(({ action: a }) => a.kind !== "macro" || !!slots[a.slot]);
}

/** As `ProfileInfo.keysWithoutMacro`. */
function mockLost(p: MockProfile, toWrite: ProfilePart[], cur: MockCurrent): number {
  const from = toWrite.includes("keymap") ? p.keymap : !p.keymap && toWrite.includes("macros") ? cur.keymap : null;
  if (!from) return 0;
  const all = [...from.base, ...from.fn];
  return all.length - mockKeysAfter(p, all, cur).length;
}

const mockRunsMacros = (cur: MockCurrent) => [...cur.keymap.base, ...cur.keymap.fn].some((a) => a.action.kind === "macro");

async function mockProfilesState(modelId: string): Promise<ProfilesState> {
  const cur = await mockCurrent(modelId);
  const { items } = await mockLibrary(modelId);
  const list = mockProfiles();
  return {
    profiles: list.map((p) => mockInfo(p, false, cur, items)),
    factory: mockInfo(MOCK_DEFAULT, true, cur, items),
    current: { lighting: !!cur.lighting, screen: cur.screen?.name ?? null, keysRunMacros: mockRunsMacros(cur) },
    full: list.length >= 100,
  };
}

function mockNameTaken(list: MockProfile[], name: string, except?: string) {
  const n = name.trim().toLowerCase();
  return list.some((p) => p.id !== except && p.name.toLowerCase() === n);
}

function mockAdd(p: MockProfile): ProfileSaved {
  const list = mockProfiles();
  if (list.length >= 100) throw new Error("profile limit reached");
  let name = p.name.trim().slice(0, 40);
  for (let n = 2; mockNameTaken(list, name); n++) name = `${p.name.trim().slice(0, 34)} (${n})`;
  const id = `p${Date.now().toString(16)}${list.length}`;
  saveMockProfiles([...list, { ...p, id, name, createdMs: Date.now(), updatedMs: Date.now() }]);
  return { id, name };
}

async function mockCreateProfile(modelId: string, name: string, parts: ProfileParts): Promise<ProfileSaved> {
  await mockDelay(150);
  if (!name.trim()) throw new Error("profile name empty");
  if (mockNameTaken(mockProfiles(), name)) throw new Error("profile name taken");
  const cur = await mockCurrent(modelId);
  const p: MockProfile = {
    id: "",
    name,
    createdMs: 0,
    updatedMs: 0,
    lighting: parts.lighting ? cur.lighting : null,
    keymap: parts.keymap ? structuredClone(cur.keymap) : null,
    macros: parts.macros || (parts.keymap && mockRunsMacros(cur)) ? structuredClone(cur.macros) : null,
    screen: parts.screen ? cur.screen : null,
  };
  if (!PARTS.some((part) => p[part] !== null)) throw new Error("nothing to put in the profile");
  return mockAdd(p);
}

function mockChange(id: string, f: (list: MockProfile[], p: MockProfile) => void): Promise<void> {
  if (id === MOCK_DEFAULT.id) return Promise.reject(new Error("the default profile cannot be changed"));
  const list = mockProfiles();
  const p = list.find((x) => x.id === id);
  if (!p) return Promise.reject(new Error("unknown profile"));
  try {
    f(list, p);
  } catch (e) {
    return Promise.reject(e);
  }
  p.updatedMs = Date.now();
  saveMockProfiles(list);
  return mockDelay(120);
}

async function mockUpdateProfile(modelId: string, id: string): Promise<void> {
  const cur = await mockCurrent(modelId);
  return mockChange(id, (_, p) => {
    if (p.lighting && cur.lighting) p.lighting = cur.lighting;
    if (p.keymap) p.keymap = structuredClone(cur.keymap);
    if (p.macros || (p.keymap && mockRunsMacros(cur))) p.macros = structuredClone(cur.macros);
    if (p.screen && cur.screen) p.screen = cur.screen;
  });
}

async function mockImportProfile(bytes: ArrayBuffer): Promise<ProfileImported> {
  await mockDelay(200);
  let f: Record<string, unknown>;
  try {
    f = JSON.parse(new TextDecoder().decode(bytes).replace(/^\s*/, "")) as Record<string, unknown>;
  } catch {
    throw new Error("not a profile file");
  }
  if (f?.kind === "kb-backup") throw new Error("a backup file, not a profile");
  if (f?.kind !== "keymotion-profile") throw new Error("not a profile file");
  if (typeof f.version !== "number") throw new Error("profile file damaged");
  if (f.version > 1) throw new Error("profile from a newer version");
  const p = f.profile as Partial<MockProfile> | undefined;
  if (!p || typeof p.name !== "string" || !p.name.trim()) throw new Error("profile file damaged");
  const profile: MockProfile = {
    id: "",
    name: p.name,
    createdMs: 0,
    updatedMs: 0,
    lighting: p.lighting ?? null,
    keymap: p.keymap ?? null,
    macros: p.macros ?? null,
    screen: p.screen ?? null,
  };
  if (!PARTS.some((part) => profile[part] !== null)) throw new Error("profile file damaged");
  return { ...mockAdd(profile), actionKeys: 0 };
}

async function mockLoadProfilePart(modelId: string, id: string, part: ProfilePart): Promise<PartLoaded> {
  const p = id === MOCK_DEFAULT.id ? MOCK_DEFAULT : mockProfiles().find((x) => x.id === id);
  if (!p) throw new Error("unknown profile");
  if (part === "screen") throw new Error("the screen part is uploaded from the library");
  const cur = await mockCurrent(modelId);
  if (mockMatches(p, part, cur)) return "same";
  if (mockAbsent(p, part)) return "absent";
  await mockDelay(part === "lighting" ? 400 : 700);
  if (new URLSearchParams(location.search).get("failPart") === part) {
    throw new Error(`profile part failed (${part}): another program is using the keyboard (signalrgb)`);
  }
  if (part === "lighting" && p.lighting) {
    const rec = (await lightingLoad()) ?? {};
    if (p.lighting.kind === "effect") {
      const { mode, color, rainbow, brightness, speed, direction } = p.lighting;
      const effect = { mode, color, rainbow, brightness, speed, direction };
      await lightingSave({ ...rec, effect, appliedEffect: effect, savedPerKey: null, tab: "effects", draft: null });
    } else {
      const { colors, brightness } = p.lighting;
      await lightingSave({
        ...rec,
        perKey: colors,
        perKeyBrightness: brightness,
        savedPerKey: { colors, brightness },
        appliedEffect: null,
        tab: "per-key",
        draft: null,
      });
    }
  }
  const keys = part === "keymap" ? p.keymap : part === "macros" && !p.keymap ? cur.keymap : null;
  if (keys) {
    const layer = (l: KeymapLayer) => ({ assignments: mockKeysAfter(p, keys[l], cur), writtenMs: Date.now(), fixed: [], builtin: [], pinned: [], unsure: false });
    mockKeymap = { base: layer("base"), fn: layer("fn"), readMs: null, source: null };
  }
  if (part === "macros" && p.macros) mockMacros = { ...mockMacros, slots: mockTrim(p.macros), writtenMs: Date.now() };
  return "written";
}

const mockDelay = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** A stand-in keyboard of AJAZZ's "AA" family: what it reports. */
export interface MockAa {
  modelId: string;
  /** The model file's name. */
  name: string;
  /** Its USB product string. */
  product: string;
  /** Its USB product id and release, as the reports write them. */
  pid: string;
  release: string;
  firmware: string;
  /** The product code in its device information (command 0x10). */
  productCode: number;
  /** The model file has a 2.4 GHz and a Bluetooth mode too. */
  wireless: boolean;
  /** The AK980 PRO's measured body: a knob, a side light, a screen tried
   *  on a keyboard. The V2 PRO's model file claims none of them. */
  ak980Body: boolean;
  /** Where its report's key codes end (its owner's report). */
  topKey: number;
}

/** `?mock=aa769`: an AK980 PRO on AJAZZ's firmware 3.01 ("769");
 *  `?mock=aa8802`: an AK980 V2 PRO on firmware 1.29 (issue #221; its model
 *  file has the cable only). */
export const MOCK_AA = {
  aa769: {
    modelId: "ajazz-ak980-pro",
    name: "AJAZZ AK980 PRO",
    product: "AK980 PRO",
    pid: "8039",
    release: "0301",
    firmware: "3.01",
    productCode: 0x33,
    wireless: true,
    ak980Body: true,
    topKey: 0x65,
  },
  aa8802: {
    modelId: "ajazz-ak980-v2-pro",
    name: "AJAZZ AK980 V2 PRO",
    product: "AJAZZ AK980 V2 PRO",
    pid: "8802",
    release: "0129",
    firmware: "1.29",
    productCode: 14,
    wireless: false,
    ak980Body: false,
    topKey: 0xff,
  },
} satisfies Record<string, MockAa>;

/** Browser preview only: the stand-in "AA" keyboard the address asks for
 *  (`?mock=aa769`, `?mock=aa8802`, a `&board=` of that family), if any. */
export function mockAa(): MockAa | null {
  if (!import.meta.env.DEV || inTauri || typeof location === "undefined") return null;
  if (mockBoard?.protocol === "ajazz-aa") {
    const { id, name, product, pid } = mockBoard;
    return { modelId: id, name, product, pid, release: "0110", firmware: "1.10", productCode: 0, wireless: false, ak980Body: false, topKey: 0xff };
  }
  const mode = new URLSearchParams(location.search).get("mock") ?? "";
  return Object.hasOwn(MOCK_AA, mode) ? MOCK_AA[mode as keyof typeof MOCK_AA] : null;
}

/** The backup the stand-in "AA" keyboard's first connection left. */
export function mockAaBackupFile(aa: MockAa, atMs = 1763500000000): string {
  return `aa-${aa.pid}-${aa.release}-${atMs}.json`;
}

/** `?mock=aa769`, `aa8802`: when a save of each kind last read back on the
 *  stand-in keyboard (`AaStatus.readBack`), and who follows its list. */
const mockReadBack: AaReadBack = { effect: null, perKey: null, keymap: null, macros: null, restore: null, settings: null };
const mockKeyboardListeners = new Set<(k: KeyboardInfo[]) => void>();

/** Browser preview only: a save of `kind` went well on the stand-in
 *  keyboard; the pages get its list again, as from the backend after a
 *  save that read back. */
export function mockSaved(kind: keyof AaReadBack) {
  if (!import.meta.env.DEV || inTauri) return;
  mockReadBack[kind] = Date.now();
  if (mockTrial.trying === kind || (kind === "effect" && mockTrial.trying === "moreEffects")) mockTrial.done = mockTrial.trying;
  const list = mockKeyboards();
  mockKeyboardListeners.forEach((cb) => cb(list));
}

/** `?mock=dongle&link=`: whether the keyboard answers behind the receiver
 *  (receiver.rs); answering when not given. */
function mockLink(): ReceiverLink {
  const link = new URLSearchParams(location.search).get("link");
  return link === "silent" || link === "checking" ? link : "answering";
}

/** `&aa=oddlight`: the keyboard takes a light and answers otherwise, until
 *  its owner says that it is right (device.rs `ERR_ODD_LIGHT`). */
let mockLightRight = false;
function mockOddLight(): Promise<void> {
  const flags = (new URLSearchParams(location.search).get("aa") ?? "").split(",");
  return flags.includes("oddlight") && !mockLightRight
    ? Promise.reject(
        new Error(
          "the keyboard took the light and answered otherwise: is it as wanted? (the effect read back differs from what was written)",
        ),
      )
    : Promise.resolve();
}

/** A write over the receiver while the keyboard does not answer fails as
 *  the backend's does (receiver.rs `ERR_SILENT`). */
function mockReceiverWrite(): Promise<void> {
  const q = new URLSearchParams(location.search);
  return q.get("mock") === "dongle" && mockLink() !== "answering"
    ? Promise.reject(new Error("the keyboard does not answer through the 2.4 GHz receiver"))
    : Promise.resolve();
}

/** Browser preview only: the stand-in keyboards' trial (`?mock=aa8802`, a
 *  model nobody tried: locked until its guide steps open; `?mock=aa769` and
 *  a 1.06 board on another firmware: a firmware nobody tried, no lock). */
const mockTrial = {
  open: new Set<UnlockStep>(mockWorked()),
  failed: new Set<UnlockStep>(),
  trying: null as UnlockStep | null,
  settings: null as TrialInfo["settings"],
  /** The step shown, once something was saved on it. */
  done: null as UnlockStep | null,
};
/** What worked in the guide before is open, as after a restart of the app. */
function mockWorked(): UnlockStep[] {
  if (!import.meta.env.DEV || inTauri || new URLSearchParams(location.search).get("mock") !== "kind") return [];
  const book = JSON.parse(localStorage.getItem("ks.kindGuide.v1") ?? "{}") as Record<string, { results?: Record<string, string> }>;
  return Object.values(book).flatMap((p) => Object.entries(p.results ?? {}).flatMap(([s, r]) => (r === "worked" ? [s as UnlockStep] : [])));
}
const ALL_STEPS: UnlockStep[] = ["effect", "live", "perKey", "keymap", "macros", "screen", "clock", "restore", "settings", "moreEffects"];

/** The settings the guide put aside are back on the keyboard. */
function mockSettingsBack() {
  if (mockTrial.settings !== "set") return;
  mockTrial.settings = !mockHeldBefore && mockKeyboardSettings.source === "default" ? "default" : "back";
  if (mockHeldBefore) [mockHeld, mockHeldBefore] = [mockHeldBefore, null];
}

function mockEmitKeyboards() {
  const list = mockKeyboards();
  mockKeyboardListeners.forEach((cb) => cb(list));
}

/** `kb` with its trial and each feature's state, as the backend adds them
 *  (catch.rs `trial_info`, `feature_states`). */
function withTrial(kb: KeyboardInfo): KeyboardInfo {
  const standing: TrialInfo["standing"] | null =
    kb.connection !== "usb" || (mockBoard && !new URLSearchParams(location.search).has("untried"))
      ? null
      : mockBoard || kb.modelId === "ajazz-ak980-v2-pro" || kb.facts.guideActs || !kb.geometry
        ? "untested"
        : kb.protocol === "ajazz-aa" || (kb.firmware !== null && kb.firmware !== "1.06")
          ? "new-firmware"
          : null;
  // Its own settings are its owner's to try, but on the keyboard they were
  // tried on; so are the makers' extra effects.
  const own: UnlockStep[] = kb.connection !== "usb" ? [] : [
    ...(kb.features.includes("options") && !(kb.modelId === "ajazz-ak980-pro" && !kb.facts.reportsSettings) ? (["settings"] as const) : []),
    ...(kb.moreEffects.length ? (["moreEffects"] as const) : []),
  ];
  const waits = own.length > 0;
  const but = (s: UnlockStep) =>
    own.includes(s) ? mockTrial.open.has(s) : s === "moreEffects" ? false : s !== "settings" || kb.features.includes("options");
  const trial: TrialInfo | undefined = standing || waits
    ? {
        standing: standing ?? "verified",
        key: `${kb.modelId}@${kb.firmware ?? "-"}`,
        fingerprint: "0".repeat(64),
        open: standing === "untested" ? ALL_STEPS.filter((s) => mockTrial.open.has(s)) : ALL_STEPS.filter(but),
        proven: standing ? [] : ALL_STEPS.filter((s) => !own.includes(s)),
        used: [],
        failed: ALL_STEPS.filter((s) => mockTrial.failed.has(s) && (standing === "untested" || own.includes(s))),
        trying: standing === "untested" || own.some((s) => s === mockTrial.trying) ? mockTrial.trying : null,
        done: mockTrial.done,
        errored: null,
        settings: mockTrial.settings,
      }
    : undefined;
  const open = (s: UnlockStep) => !trial || trial.open.includes(s) || trial.trying === s;
  const readOnly = kb.aaStatus?.readOnly ?? null;
  const featureStates: FeatureState[] = FEATURES.map((f) => {
    const reason = ((): FeatureState["reason"] => {
      if (kb.connection === "usb" && f.writes.includes("live") && !kb.facts.liveLights) return "unsupported";
      if (f.needs) {
        if (!kb.features.includes(f.needs as Feature)) {
          return kb.modes.some((m) => m.features.includes(f.needs as Feature)) ? "connection" : "unsupported";
        }
        if (!f.connections.includes(kb.connection)) return "connection";
        if (!kb.geometry && kb.connection === "usb" && (f.id === "mirror" || f.writes.includes("live"))) return "unsupported";
        if (f.id === "screen.live" && (kb.screen?.width !== 240 || kb.screen.height !== 135)) return "unsupported";
      } else if (kb.connection !== "usb" && f.writes.length > 0) {
        return "connection";
      }
      if (f.writes.length === 0) return null;
      if (kb.connection === "dongle" && kb.link !== "answering") return "no-response";
      if (readOnly) return readOnly.kind === "not-sane" && readOnly.readFailed ? "no-response" : "error";
      const steps = f.guideStep ? [f.guideStep] : f.via.map((v) => FEATURES.find((x) => x.id === v)?.guideStep).filter((x): x is UnlockStep => !!x);
      const locked = f.guideStep ? !open(f.guideStep) : !steps.some(open);
      return locked ? "untested" : null;
    })();
    return { id: f.id, reason };
  });
  return { ...kb, trial, featureStates };
}

/** Browser-only stand-in mirroring what the hardware reported on 2026-11-10. */
function mockKeyboards(): KeyboardInfo[] {
  return mockKeyboardsBare().map(withBoard).map(withTrial);
}

/** `?mock=listed&board=<id>`: any keyboard of the makers' list
 *  (crates/kb-devices/boards.json) or with a model file, as `loadBoard`
 *  read it: with its own name, keys, screen and knob, its owner done with
 *  the test guide (`&untried`: a keyboard nobody tried, before the guide).
 *  The other switches of `?mock=listed` go on top. */
let mockBoard: LoadedBoard | null = null;

function withBoard(kb: KeyboardInfo): KeyboardInfo {
  const b = mockBoard;
  if (!b) return kb;
  const q = new URLSearchParams(location.search);
  const without: string[] = [...(q.has("noscreen") ? ["screen", "clock"] : []), ...(q.has("unlit") ? ["lighting", "per-key-rgb"] : [])];
  const features = kb.features.filter((f) => (f === "battery" || b.features.includes(f)) && !without.includes(f));
  const screen = kb.screen && b.screen && !q.has("noscreen") ? { ...(q.has("panel") ? kb.screen : b.screen), verified: false } : null;
  const recordId = b.recordId;
  // As driver.rs `family::limits` and dto.rs `on_lights`.
  const levels = { ...kb.limits.brightness, max: Math.min(b.topLevel, 5) };
  return {
    ...kb,
    key: `${recordId}:Usb`,
    modelId: b.id,
    recordId,
    modelName: b.name,
    product: b.product,
    firmware: b.firmware,
    vendor: b.vendor,
    layout: b.layout,
    keyCount: b.geometry.keys.length,
    hasKnob: b.hasKnob,
    hasSideLight: false,
    byChoice: b.byChoice,
    magnetic: b.magnetic || kb.magnetic,
    oneColor: b.oneColor || kb.oneColor,
    effects: [...kb.effects.filter((e) => !b.noEffects.includes(e)), ...b.moreEffects],
    moreEffects: b.moreEffects,
    tellsLight: false,
    // Its light as 1.4.2 left it, until something is saved.
    aaStatus: kb.aaStatus && { ...kb.aaStatus, belowTop: b.topLevel > 5 && mockReadBack.effect === null && mockReadBack.perKey === null },
    screen,
    limits: { ...kb.limits, brightness: levels, speed: levels, screen: { ...kb.limits.screen, maxFrames: screen ? Math.min(b.maxFrames, kb.limits.screen.maxFrames) : kb.limits.screen.maxFrames, provenFrames: 0 } },
    features,
    modes: [{ connection: "usb", features, verified: false }],
    // Not in the list: nothing is said about its last key.
    topKey: undefined,
    topMedia: undefined,
    settings: b.settings,
    geometry: b.geometry,
    ...b.told(kb, mockReadBack),
  };
}

/** `?mock=kind&kind=max|v2|old`: a keyboard of a kind nobody of the project
 *  has, before its guide: an AK820 MAX (Shinetek), an AK820 V2 (SparkLink) or
 *  the older AK820 with one light colour. `lib/mockGuide.ts` answers for it. */
function mockKindKeyboard(): KeyboardInfo {
  const kinds = {
    max: { id: "ajazz-ak820-max", name: "AJAZZ AK820 MAX", protocol: "shinetek-ff02", firmware: "0.37", features: ["lighting", "per-key-rgb", "keymap", "macros", "battery"] },
    v108: { id: "ajazz-ak108-v2", name: "AJAZZ AK108 V2", protocol: "shinetek-ff02", firmware: "0.29", features: ["lighting", "per-key-rgb", "keymap", "macros", "battery"] },
    v2: { id: "ajazz-ak820-v2", name: "AJAZZ AK820 V2", protocol: "sparklink", firmware: "1.00", features: ["lighting", "per-key-rgb", "keymap", "macros"] },
    old: { id: "ajazz-ak820", name: "AJAZZ AK820", protocol: "shinetek-ff01", firmware: "0.08", features: ["lighting", "keymap"] },
  } as const;
  const query = new URLSearchParams(location.search);
  const kind = query.get("kind") ?? "max";
  const k = kinds[kind as keyof typeof kinds] ?? kinds.max;
  const guide = (window as unknown as { __ksMockGuide?: { elsewhere: boolean; macroUnseen: boolean } }).__ksMockGuide;
  const features: Feature[] = [...k.features];
  return {
    key: `${k.id}:Usb`,
    modelId: k.id,
    protocol: k.protocol,
    // `&nowriter`: before the family's way of writing is in.
    facts: { ...familyFacts[k.protocol], writable: !new URLSearchParams(location.search).has("nowriter") },
    recordId: k.id,
    // Shinetek's macros go out with their keys, each with room of its own.
    limits: k === kinds.old ? LIST_LIMITS : k === kinds.v2 ? FF13_LIMITS : { ...FF13_LIMITS, macroBudget: "each" },
    batteryOverUsb: false,
    byChoice: false,
    magnetic: k === kinds.v2,
    oneColor: k === kinds.old,
    effects: MOCK_EFFECTS,
    moreEffects: [],
    tellsLight: false,
    modelName: k.name,
    vendor: "AJAZZ",
    layout: "75",
    keyCount: 80,
    hasKnob: true,
    hasSideLight: false,
    screen: null,
    connection: "usb",
    product: k.name,
    firmware: k.firmware,
    features,
    modes: [{ connection: "usb", features, verified: false }],
    hasCommandChannel: true,
    stalled: false,
    hasDisplayChannel: false,
    bleName: null,
    bleAddress: null,
    bleConnected: false,
    battery: null,
    geometry: f75Geometry as GeometryInfo,
    featureStates: [],
    // `&elsewhere`: another program painted some keys, until the guide has
    // them taken off. `&locked`: nothing is written to it any more.
    ...((query.has("locked") || query.has("elsewhere") || query.has("esc")) && {
      aaStatus: {
        readOnly: query.has("locked") ? { kind: "magnetic-changed", keys: 3 } : null,
        liveLightsOff: null,
        fnLayerClosed: false,
        macrosClosed: false,
        otherProgramSuspected: false,
        backup: "sp-1ca6-090e.json",
        effectColorKnown: true,
        belowTop: false,
        paintedElsewhere: guide?.elsewhere ?? query.has("elsewhere"),
        readBack: { effect: null, perKey: null, keymap: null, macros: null, restore: null, settings: null },
      },
    }),
    ...((guide?.macroUnseen ?? query.has("unseen")) && { macroUnseen: true }),
    // `&waits`: what the guide changed couldn't go back yet; `&waits=profile`:
    // as another profile is on; `&waits=replug`: until the cable was out.
    ...(query.has("waits") && {
      putBackWaits: ["effect", "keymap"] as UnlockStep[],
      ...(query.get("waits") === "profile" && { putBackProfile: 1 }),
      ...(query.get("waits") === "replug" && { putBackReplug: true }),
    }),
  };
}

/** `?mock=listed&nofrow`: a small keyboard's layout, what is left under the
 *  top row (so there is no Esc either). */
function withoutTopRow(g: GeometryInfo): GeometryInfo {
  const keys = g.keys.filter((k) => k.y >= 1);
  const top = Math.min(...keys.map((k) => k.y));
  return { ...g, height: g.height - top, screen: null, knob: null, keys: keys.map((k) => ({ ...k, y: k.y - top })) };
}

function mockKeyboardsBare(): KeyboardInfo[] {
  const query = new URLSearchParams(location.search).get("mock") ?? "bluetooth";
  const mode = mockPlugged && mockPlugged !== "unknown" ? mockPlugged : query;
  if (mode === "none" || mode in MOCK_AK980) return [];
  const aa = mockAa();
  if (aa) return [mockAaKeyboard(aa)];
  if (mode === "kind") return [mockKindKeyboard()];
  if (mode === "family") {
    const features: KeyboardInfo["features"] = new URLSearchParams(location.search).has("noclock") ? ["lighting"] : ["lighting", "clock"];
    return [
      {
        key: "family-0c45-800a-aula-s75pro:Usb",
        modelId: "family-0c45-800a-aula-s75pro",
        protocol: "sonix-ff13",
        facts: FF13_FACTS,
        recordId: "family-0c45-800a-aula-s75pro",
        limits: FF13_LIMITS,
        batteryOverUsb: false,
        byChoice: false,
        magnetic: false,
        oneColor: false,
        effects: MOCK_EFFECTS,
        moreEffects: [],
        tellsLight: false,
        modelName: "AULA-S75Pro",
        vendor: "",
        layout: "",
        keyCount: 0,
        hasKnob: false,
        hasSideLight: false,
        screen: null,
        connection: "usb",
        product: "AULA-S75Pro",
        firmware: "1.09",
        features,
        modes: [{ connection: "usb", features, verified: false }],
        hasCommandChannel: true,
        hasDisplayChannel: false,
        stalled: false,
        bleName: null,
        bleAddress: null,
        bleConnected: false,
        topKey: 0x65,
        topMedia: 0x33c,
        battery: null,
        geometry: null,
        featureStates: [],
      },
    ];
  }
  // `?mock=listed`: a keyboard with another screen (AULA F75 Max, 128×128;
  // `&panel=160x96` for another size; `&noscreen`: one without a screen;
  // `&magnetic`: magnetic switches; `&unlit`: no lights; `&onecolor`:
  // lights of one colour, none key by key; `&unread`: Windows doesn't say
  // how far its key codes go).
  if (mode === "listed") {
    const [width, height] = (new URLSearchParams(location.search).get("panel") ?? "128x128").split("x").map(Number) as [number, number];
    const query = new URLSearchParams(location.search);
    const without: string[] = [...(query.has("noscreen") ? ["screen", "clock"] : []), ...(query.has("unlit") ? ["lighting", "per-key-rgb"] : []), ...(query.has("onecolor") ? ["per-key-rgb"] : [])];
    const every: KeyboardInfo["features"] = ["lighting", "per-key-rgb", "keymap", "macros", "options", "screen", "clock"];
    const features = every.filter((f) => !without.includes(f));
    return [
      {
        key: "aula-f75-max:Usb",
        modelId: "aula-f75-max",
        protocol: "sonix-ff13",
        facts: FF13_FACTS,
        recordId: "aula-f75-max",
        limits: { ...FF13_LIMITS, screen: { ...FF13_LIMITS.screen, maxFrames: 255, provenFrames: 0 } },
        batteryOverUsb: false,
        byChoice: false,
        magnetic: query.has("magnetic"),
        oneColor: query.has("onecolor"),
        effects: MOCK_EFFECTS,
        moreEffects: [],
        tellsLight: false,
        modelName: "AULA F75 Max",
        vendor: "AULA",
        layout: "75",
        keyCount: 80,
        hasKnob: true,
        hasSideLight: false,
        screen: query.has("noscreen") ? null : { width, height, verified: false },
        connection: "usb",
        product: "AULA F75Max",
        firmware: "1.10",
        features,
        modes: [{ connection: "usb", features, verified: false }],
        hasCommandChannel: true,
        hasDisplayChannel: true,
        stalled: false,
        bleName: null,
        bleAddress: null,
        bleConnected: false,
        topKey: query.has("unread") ? undefined : 0xff,
        topMedia: query.has("unread") ? undefined : 0x33c,
        // `&nosleep`: one whose maker's program has no sleep time.
        settings: query.has("nosleep") ? { sleep: [], usual: { sleep: 0, responseLevel: 2 } } : { sleep: [0, 1, 5, 30], usual: { sleep: 5, responseLevel: 2 } },
        battery: null,
        geometry: query.has("nofrow") ? withoutTopRow(f75Geometry as GeometryInfo) : (f75Geometry as GeometryInfo),
        featureStates: [],
      },
    ];
  }
  const usb = mode === "usb";
  const dongle = mode === "dongle";
  // `?mock=bt-away`: paired over Bluetooth, but Windows does not see it
  // connected (another channel, asleep, off).
  const away = mode === "bt-away";
  const usbFeatures: KeyboardInfo["features"] = ["lighting", "per-key-rgb", "keymap", "macros", "options", "screen", "clock"];
  // Over the receiver: what the registry offers there (kb_core::mode_capabilities).
  const dongleFeatures = [
    ...new Set(FEATURES.filter((f) => f.needs !== null && f.connections.includes("dongle")).map((f) => f.needs)),
  ] as KeyboardInfo["features"];
  const link = mockLink();
  const answering = dongle && link === "answering";
  return [
    {
      key: `ajazz-ak980-pro:${usb ? "Usb" : dongle ? "Dongle" : "Bluetooth"}`,
      modelId: "ajazz-ak980-pro",
      protocol: "sonix-ff13",
      facts: FF13_FACTS,
      recordId: "ajazz-ak980-pro",
      // Firmware 1.06 plays "while held" until pressed again (driver.rs).
      limits:
        usb && mockFirmware() === "1.06"
          ? { ...FF13_LIMITS, keyActions: { ...FF13_LIMITS.keyActions, holdMacro: false, holdMacroBroken: true } }
          : FF13_LIMITS,
      batteryOverUsb: false,
      byChoice: false,
      magnetic: false,
      oneColor: false,
      effects: MOCK_EFFECTS,
      moreEffects: [],
      tellsLight: false,
      modelName: "AJAZZ AK980 PRO",
      vendor: "AJAZZ",
      layout: "98",
      keyCount: 97,
      hasKnob: true,
      hasSideLight: true,
      screen: { width: 240, height: 135, verified: true },
      connection: usb ? "usb" : dongle ? "dongle" : "bluetooth",
      product: usb ? "AK980 PRO" : null,
      firmware: usb ? mockFirmware() : answering ? "1.06" : null,
      // What the app drives in each mode (kb_core::app_capabilities).
      features: usb ? usbFeatures : dongle ? dongleFeatures : away ? [] : ["battery"],
      modes: [
        { connection: "usb", features: usbFeatures, verified: true },
        { connection: "dongle", features: dongleFeatures, verified: false },
        { connection: "bluetooth", features: ["battery"], verified: true },
      ],
      hasCommandChannel: usb || dongle,
      hasDisplayChannel: usb,
      stalled: false,
      bleName: usb || dongle ? null : "AK980 PRO-1",
      bleAddress: usb || dongle ? null : "AA:BB:CC:DD:EE:FF",
      bleConnected: !usb && !dongle && !away,
      link: dongle ? link : undefined,
      // As measured: the cable's report ends before F13, the wireless ones
      // don't; how far the media keys go over Bluetooth was not read.
      topKey: usb ? 0x65 : away ? undefined : 0xff,
      topMedia: usb || dongle ? 0x33c : undefined,
      // `?battery=12`: a low battery over Bluetooth or the receiver (the amber level).
      battery: answering
        ? { percent: mockBattery(), readAtMs: Date.now() - 50_000 }
        : usb || dongle
          ? null
          : { percent: mockBattery(), readAtMs: Date.now() - (away ? 12 * 60_000 : 40_000) },
      settings: { sleep: [0, 1, 5, 30], usual: { sleep: 5, responseLevel: 2 } },
      geometry: ak980Geometry as GeometryInfo,
      featureStates: [],
    },
  ];
}

/** The family's own effects: most keyboards have them all. */
const MOCK_EFFECTS = (mockCatalog as EffectInfo[]).map((e) => e.id).filter((id) => id < 20);

/** The older AK820's (driver.rs `family::limits`): a key becomes another key,
 *  twelve of them at most. */
const LIST_LIMITS: KeyboardInfo["limits"] = {
  ...FF13_LIMITS,
  keyActions: { ...FF13_LIMITS.keyActions, disabled: false, holdMacro: false, doubleClick: false, toggleMacro: false, mouseInMacros: false, highFKeys: false, shortcuts: false, mouse: false, fnLayer: false, missingKeys: [0x32], media: [] },
  changedKeys: 12,
};

/** The limits of a keyboard of AJAZZ's "AA" family (driver.rs
 *  `family::limits`): 140 frames (its own report says 146; never above the
 *  app's), none proven, no "Disabled", "While held" or double click. */
const AA_LIMITS: KeyboardInfo["limits"] = {
  brightness: { min: 1, max: 5 },
  speed: { min: 1, max: 5 },
  macroBudget: "aa",
  screen: { maxFrames: 140, provenFrames: 0, pageMs: 145 },
  keyActions: { ...FF13_LIMITS.keyActions, disabled: false, holdMacro: false, doubleClick: false },
};

/**
 * `?mock=aa769`: an AK980 PRO on AJAZZ's firmware 3.01 ("769") on the cable,
 * the "AA" family, as the simulator reports it; `?mock=aa8802`: an AK980 V2
 * PRO on firmware 1.29, the same family. `&aa=` adds states, comma
 * separated: `insane`, `notread`, `nobackup` (why nothing is written);
 * `blocked` (live lights don't show on its keys for now: it was just
 * switched on or reset); `other` (another program talks to it); `charging`; `clock` (its clock page is at
 * risk: lib/screen.ts and live.ts); `magnetic` (its backup
 * holds what magnetic switches are set to); `nocolor` (a backup that doesn't know
 * its colour: lib/aa.ts); `cut` (the quiet time after a stopped upload:
 * lib/screen.ts); `elsewhere` (a key and a macro set in AJAZZ's tool, the
 * factory reset on Fn+Space); `stale` (saves see keys and macros changed
 * in another program); `nofn` (its Fn layer can't be changed and it has no
 * battery, as on an Epomaker HE80); `turned` (its screen stands the other
 * way round); `stalled` (it is connected and doesn't answer: every save
 * fails); `oddlight` (it takes a light and answers otherwise).
 */
function mockAaKeyboard(aa: MockAa): KeyboardInfo {
  const kb = mockAaAnswering(aa);
  // Nothing it says of itself is known then.
  return mockStalled() ? { ...kb, stalled: true, aaStatus: undefined, device: undefined, settings: undefined, battery: null } : kb;
}

function mockAaAnswering(aa: MockAa): KeyboardInfo {
  const flags = new Set((new URLSearchParams(location.search).get("aa") ?? "").split(",").filter(Boolean));
  const turned = flags.has("turned");
  // AJAZZ's web driver offers the AK980 PRO's own settings, not the V2 PRO's.
  const own = aa.modelId === "ajazz-ak980-pro";
  const features: KeyboardInfo["features"] = ["lighting", "per-key-rgb", "keymap", "macros", ...(own ? (["options"] as const) : []), "screen", "clock", "battery"];
  const readOnly: AaStatus["readOnly"] = flags.has("insane")
    ? { kind: "not-sane", reasons: ["keymap page 0x0E at slot 12 is not one this app knows"], readFailed: false }
    : flags.has("notread")
      ? { kind: "not-sane", reasons: ["no answer to command 0x10"], readFailed: true }
      : flags.has("nobackup")
        ? { kind: "no-backup", error: "Access is denied. (os error 5)" }
        : null;
  const liveLightsOff: AaStatus["liveLightsOff"] = flags.has("blocked")
    ? { kind: "blocked", reason: "the keyboard was just switched on or reset and ignores live lights for a moment" }
    : null;
  const wireless: KeyboardInfo["modes"] = aa.wireless
    ? [
        { connection: "dongle", features: [], verified: false },
        { connection: "bluetooth", features: ["battery"], verified: true },
      ]
    : [];
  return {
    key: `${aa.modelId}.aa:Usb`,
    modelId: aa.modelId,
    protocol: "ajazz-aa",
    facts: familyFacts["ajazz-aa"],
    recordId: `${aa.modelId}.aa`,
    limits: AA_LIMITS,
    batteryOverUsb: true,
    device: {
      battery: flags.has("nofn") ? null : 100,
      charge: flags.has("charging") ? "charging" : null,
      screenMaxFrames: 146,
      // Firmware 769: 2672 bytes, the editor one page (aa/macros.rs).
      macroBytes: 624,
      screen: turned ? "turned" : "as-listed",
    },
    aaStatus: {
      readOnly,
      liveLightsOff,
      fnLayerClosed: flags.has("nofn"),
      macrosClosed: flags.has("oddmacro"),
      otherProgramSuspected: flags.has("other"),
      backup: readOnly?.kind === "no-backup" ? null : mockAaBackupFile(aa),
      effectColorKnown: true,
      belowTop: false,
      paintedElsewhere: false,
      readBack: { ...mockReadBack },
    },
    byChoice: false,
    magnetic: false,
    oneColor: false,
    effects: MOCK_EFFECTS,
    moreEffects: [],
    tellsLight: false,
    modelName: aa.name,
    vendor: "AJAZZ",
    layout: "98",
    keyCount: 97,
    hasKnob: aa.ak980Body,
    hasSideLight: aa.ak980Body,
    screen: { width: turned ? 135 : 240, height: turned ? 240 : 135, verified: aa.ak980Body },
    connection: "usb",
    product: aa.product,
    firmware: aa.firmware,
    features,
    modes: [{ connection: "usb", features, verified: false }, ...wireless],
    hasCommandChannel: true,
    hasDisplayChannel: true,
    stalled: false,
    bleName: null,
    bleAddress: null,
    bleConnected: false,
    topKey: aa.topKey,
    topMedia: 0x33c,
    battery: flags.has("nofn") ? null : { percent: 100, readAtMs: Date.now() - 20_000 },
    settings: own && mockCut === null ? mockOffer() : undefined,
    settingsCut:
      own && mockCut !== null
        ? { atMs: Date.now() - 60_000, fits: mockCut !== "odd", held: mockHeld, wireless: !new URLSearchParams(location.search).has("nosleep"), same: mockCut !== "other" }
        : undefined,
    featureStates: [],
    geometry: (aa.ak980Body ? ak980Geometry : v2ProGeometry) as GeometryInfo,
  };
}
