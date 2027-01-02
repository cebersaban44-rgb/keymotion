import { useEffect, useState } from "react";
import { create } from "zustand";
import type { Feature } from "../bindings/Feature";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { ThemePreference } from "../bindings/ThemePreference";
import type { UiEnvironment } from "../bindings/UiEnvironment";
import { LOCALES, localeForWindows, type Locale } from "./i18n/locales";

export type PageId =
  | "overview"
  | "lighting"
  | "keymap"
  | "macros"
  | "screen"
  | "profiles"
  | "connection"
  | "focus"
  | "gauges"
  | "music"
  | "reminders"
  | "calendar"
  | "games"
  | "agents"
  | "inbox"
  | "settings";
/** Every page of the app (a message's "page:<id>" button may open one);
 *  the type checker asks for each PageId here. */
const PAGES: Record<PageId, true> = {
  overview: true,
  lighting: true,
  keymap: true,
  macros: true,
  screen: true,
  profiles: true,
  connection: true,
  focus: true,
  gauges: true,
  music: true,
  reminders: true,
  calendar: true,
  games: true,
  agents: true,
  inbox: true,
  settings: true,
};
export const PAGE_IDS = Object.keys(PAGES) as PageId[];
/** Whether `id` is one of the app's pages (an id from outside, such as
 *  the backend's "open-page"). */
export const isPageId = (id: string): id is PageId => (PAGE_IDS as string[]).includes(id);
/** Tabs of the Screen page. */
export type ScreenTab = "visuals" | "live";

interface AppState {
  keyboards: KeyboardInfo[];
  loaded: boolean;
  env: UiEnvironment | null;
  page: PageId;
  /** The page Settings was opened from: what someone has to say there is
   *  mostly about that one. */
  beforeSettings: PageId;
  screenTab: ScreenTab;
  theme: ThemePreference;
  locale: Locale;
  /** The window is on screen (false while the app runs in the tray or the
   *  window is minimized). */
  windowShown: boolean;
  /** A profile chosen in the tray menu: the Profiles page asks to load it. */
  profileRequest: string | null;
  setKeyboards: (k: KeyboardInfo[]) => void;
  setEnv: (e: UiEnvironment) => void;
  setPage: (p: PageId) => void;
  setScreenTab: (t: ScreenTab) => void;
  /** Open the Screen page on a tab (links from elsewhere in the app). */
  openScreen: (t: ScreenTab) => void;
  setTheme: (t: ThemePreference) => void;
  setLocale: (l: Locale) => void;
  setWindowShown: (shown: boolean) => void;
  /** Open the Profiles page on this profile's load confirmation. */
  requestProfile: (id: string) => void;
  clearProfileRequest: () => void;
}

// UI preferences are per-machine conveniences; storage may be unavailable.
function load<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v && (allowed as readonly string[]).includes(v) ? (v as T) : fallback;
  } catch {
    return fallback;
  }
}

/** The language to start in until the user picks one in Settings: Windows'
 *  display language when the app has it, English otherwise (the rules are
 *  in localeForWindows). WebView2 starts with Windows' display language, so
 *  `navigator.language` is it. */
function windowsLocale(): Locale {
  try {
    return localeForWindows(navigator.language);
  } catch {
    return "en";
  }
}

function save(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* ignore */
  }
}

export const useApp = create<AppState>((set) => ({
  keyboards: [],
  loaded: false,
  env: null,
  page: "overview",
  beforeSettings: "overview",
  screenTab: load<ScreenTab>("ks.screenTab", ["visuals", "live"], "visuals"),
  theme: load<ThemePreference>("ks.theme", ["system", "dark", "light"], "system"),
  locale: load<Locale>("ks.locale", LOCALES, windowsLocale()),
  windowShown: true,
  profileRequest: null,
  setKeyboards: (keyboards) => set({ keyboards, loaded: true }),
  setEnv: (env) => {
    // For theme-boot.js, which marks the window translucent before the app
    // can ask (the launch animation shows on it).
    save("ks.mica", String(env.mica));
    set({ env });
  },
  setPage: (page) => set((s) => ({ page, beforeSettings: page === "settings" && s.page !== "settings" ? s.page : s.beforeSettings })),
  setScreenTab: (screenTab) => {
    save("ks.screenTab", screenTab);
    set({ screenTab });
  },
  openScreen: (screenTab) => {
    save("ks.screenTab", screenTab);
    set({ page: "screen", screenTab });
  },
  setTheme: (theme) => {
    save("ks.theme", theme);
    set({ theme });
  },
  setLocale: (locale) => {
    save("ks.locale", locale);
    set({ locale });
  },
  setWindowShown: (windowShown) => set({ windowShown }),
  requestProfile: (id) => set({ page: "profiles", profileRequest: id }),
  clearProfileRequest: () => set({ profileRequest: null }),
}));

// Development only (`pnpm dev` in a browser): tools/screenshots opens pages
// through the store. Vite drops this from the installed app.
if (import.meta.env.DEV && typeof window !== "undefined") {
  (window as unknown as { __keymotionStore?: typeof useApp }).__keymotionStore = useApp;
}

/** Below this window width the sidebar shrinks to icons. */
const NARROW = "(max-width: 1199px)";

/** Whether the window is narrow (sidebar as icons). */
export function useNarrowWindow(): boolean {
  const [narrow, setNarrow] = useState(() => matchMedia(NARROW).matches);
  useEffect(() => {
    const media = matchMedia(NARROW);
    const update = () => setNarrow(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return narrow;
}

/**
 * Which entry to show when the app sees the keyboard more than one way,
 * lowest first (the backend's `KeyboardInfo::focus_rank`, which the tray
 * follows): the cable; the 2.4 GHz receiver while the keyboard answers
 * behind it, or Bluetooth while the keyboard says it is connected; the
 * receiver not asked yet; the receiver nothing answers behind; Bluetooth
 * not known to be connected.
 */
export function focusRank(k: KeyboardInfo): number {
  if (k.connection === "usb") return 0;
  if (k.connection === "bluetooth") return k.bleConnected ? 1 : 4;
  return k.link === "answering" ? 1 : k.link === "silent" ? 3 : 2;
}

/** The keyboard the UI is focused on (focusRank). */
export function useActiveKeyboard(): KeyboardInfo | null {
  return useApp(activeOf);
}

const activeOf = ({ keyboards }: { keyboards: readonly KeyboardInfo[] }): KeyboardInfo | null =>
  [...keyboards].sort((a, b) => focusRank(a) - focusRank(b))[0] ?? null;

/** The same, now. */
export const activeKeyboard = (): KeyboardInfo | null => activeOf(useApp.getState());

/** Whether `kb` has `feature` on the cable, where it is saved to it. Over
 *  Bluetooth or its receiver a keyboard offers less; which of them its model
 *  has is asked then. Nothing is known against no keyboard. */
export function hasOnCable(kb: KeyboardInfo | null, feature: Feature): boolean {
  if (!kb) return true;
  return kb.connection === "usb" ? kb.features.includes(feature) : kb.modes.some((m) => m.connection === "usb" && m.features.includes(feature));
}

/** What can be saved to `kb`'s lights: colours key by key, and which of the
 *  built-in effects (`null`: nothing is known against any). */
export interface Savable {
  designs: boolean;
  effects: readonly number[] | null;
}

export function savableLights(kb: KeyboardInfo | null): Savable {
  // A keyboard with effects of its own tells them once it is open.
  const told = kb && (kb.ownEffects || !kb.facts.ownEffects);
  return { designs: hasOnCable(kb, "per-key-rgb"), effects: told ? openEffects(kb) : null };
}

/** `kb`'s effects without the makers' extra ones its owner still has to try
 *  in the test guide. */
export function openEffects(kb: KeyboardInfo): number[] {
  const t = kb.trial;
  const open = !t || t.open.includes("moreEffects") || t.trying === "moreEffects";
  return open ? kb.effects : kb.effects.filter((e) => !kb.moreEffects.includes(e));
}

/**
 * The record id of the keyboard of `modelId` the UI shows (focusRank): its
 * keymap, macros and screen are kept per command family (the backend's
 * `record_of`). The model id, the "04 xx" family's, while none is there.
 */
export function recordOf(modelId: string): string {
  const shown = useApp
    .getState()
    .keyboards.filter((k) => k.modelId === modelId)
    .sort((a, b) => focusRank(a) - focusRank(b))[0];
  return shown?.recordId ?? modelId;
}
