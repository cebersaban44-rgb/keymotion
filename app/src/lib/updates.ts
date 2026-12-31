// Updates (roadmap stage 6): what the app knows about a newer Keymotion.
// The backend (updates.rs) looks on GitHub and installs; this keeps its
// state for the settings row, the strip above the page and the install
// dialog, and the user's "Later" for this run.

import { create } from "zustand";
import type { UpdateMode } from "../bindings/UpdateMode";
import type { UpdateState } from "../bindings/UpdateState";
import type { UpdateStatus } from "../bindings/UpdateStatus";
import { intlTag, type Locale } from "./i18n";
import { inTauri, invoke, listen, mockGithubCopy, mockStore } from "./ipc";
import { dialogStays } from "./updateRules";

const EVENT_UPDATE = "update-state";
/** A notification or the tray menu asks for the install dialog. */
const EVENT_UPDATE_OPEN = "update-open";

/** The release's page on GitHub (its notes, in English). */
export const releasePage = (version: string) => `https://github.com/cebersaban44-rgb/keymotion/releases/tag/v${version}`;

// ----------------------------------------------------------- browser mock

/** Browser preview: `?update=available|ready|none|offline|norelease` (default: none). */
const mockMode = () => new URLSearchParams(location.search).get("update") ?? "none";

const MOCK_NOTES = JSON.stringify({
  en: "- Focus timer: a sequence of focus and break blocks\n- Overview: key letters on the keyboard drawing\n- A tried reminder card goes back to your picture",
  tr: "- Odak zamanlayıcısında odak ve mola bloklarından bir sıra\n- Genel bakış'ta klavye çiziminde tuş yazıları\n- Denenen hatırlatıcı kartından sonra kendi görseliniz geri gelir",
});

const mock = {
  state: {
    current: __APP_VERSION__,
    mode: "notify",
    lastCheckMs: null,
    status: { kind: "idle" },
    store: mockStore(),
    githubCopy: mockGithubCopy(),
    waiting: null,
    asked: false,
  } as UpdateState,
  timer: 0,
  emit: null as ((s: UpdateState) => void) | null,
};

function mockSet(status: UpdateStatus, patch: Partial<UpdateState> = {}) {
  mock.state = { ...mock.state, ...patch, status };
  mock.emit?.(mock.state);
}

/** The stand-in's newer version: the next patch release after this one. */
const mockNext = (current: string) => current.replace(/^(\d+)\.(\d+)\.(\d+).*$/, (_, a, b, c) => `${a}.${b}.${Number(c) + 1}`);

function mockLook(): UpdateState {
  const now = Date.now();
  const mode = mockMode();
  if (mode === "available" || mode === "ready") {
    mockSet({ kind: mode, version: mockNext(mock.state.current), notes: MOCK_NOTES, dateMs: now - 86_400_000 }, { lastCheckMs: now });
  } else if (mode === "offline" || mode === "norelease") {
    mockSet({ kind: "failed", reason: mode === "offline" ? "offline" : "noRelease" }, { lastCheckMs: now });
  } else {
    mockSet({ kind: "upToDate" }, { lastCheckMs: now });
  }
  return mock.state;
}

function mockInstall() {
  const s = mock.state.status;
  if (s.kind !== "available" && s.kind !== "ready") return;
  const total = 9.8e6;
  let done = 0;
  window.clearInterval(mock.timer);
  mock.timer = window.setInterval(() => {
    done = Math.min(total, done + 0.7e6);
    if (done < total) mockSet({ kind: "downloading", version: s.version, done, total });
    else {
      window.clearInterval(mock.timer);
      mockSet({ kind: "installing", version: s.version });
    }
  }, 250);
}

// ------------------------------------------------------------------- ipc

const devMock = import.meta.env.DEV && !inTauri;

async function getState(): Promise<UpdateState> {
  if (devMock) return mock.state;
  return invoke<UpdateState>("update_state");
}

// ----------------------------------------------------------------- store

interface UpdatesStore {
  state: UpdateState | null;
  /** "Later" on the strip: hidden for this version until the app restarts. */
  laterFor: string | null;
  dialog: boolean;
  /** The last button press failed (shown under the row). */
  error: string | null;
  check: () => Promise<void>;
  setMode: (mode: UpdateMode) => Promise<void>;
  install: () => Promise<void>;
  cancel: () => Promise<void>;
  later: () => void;
  openDialog: (open: boolean) => void;
}

export const useUpdates = create<UpdatesStore>((set, get) => ({
  state: null,
  laterFor: null,
  dialog: false,
  error: null,
  check: async () => {
    set({ error: null });
    try {
      if (devMock) {
        mockSet({ kind: "checking" });
        await new Promise((r) => setTimeout(r, 700));
        set({ state: mockLook() });
        return;
      }
      set({ state: await invoke<UpdateState>("update_check") });
    } catch (e) {
      set({ error: String(e) });
    }
  },
  setMode: async (mode) => {
    if (devMock) {
      mockSet(mock.state.status, { mode });
      set({ state: mock.state });
      return;
    }
    set({ state: await invoke<UpdateState>("update_mode", { mode }) });
  },
  install: async () => {
    set({ error: null });
    try {
      if (devMock) {
        mockInstall();
        return;
      }
      set({ state: await invoke<UpdateState>("update_install") });
    } catch (e) {
      set({ error: String(e) });
    }
  },
  cancel: async () => {
    if (devMock) {
      window.clearInterval(mock.timer);
      const s = mock.state.status;
      if (s.kind === "downloading") mockSet({ kind: "available", version: s.version, notes: MOCK_NOTES, dateMs: null });
      return;
    }
    set({ state: await invoke<UpdateState>("update_cancel") });
  },
  later: () => {
    const s = get().state?.status;
    if (s?.kind !== "available" && s?.kind !== "ready") return;
    set({ laterFor: s.version });
    if (!devMock) void invoke("update_later").catch((e) => console.error("update later", e));
  },
  openDialog: (open) => set({ dialog: open }),
}));

/** Load the state and follow the backend's changes. Returns the stop function. */
export function startUpdates(): () => void {
  let stopped = false;
  const onState = (s: UpdateState) => {
    if (!stopped) useUpdates.setState((u) => ({ state: s, dialog: dialogStays(u.dialog, s.status) }));
  };
  const first = async () => {
    // A run stopped meanwhile leaves the question to the next.
    if (stopped) return;
    await getState().then(
      (s) => {
        onState(s);
        if (!stopped && s.asked) useUpdates.setState({ dialog: dialogStays(true, s.status) });
      },
      (e) => console.error("update state", e),
    );
  };
  if (devMock) {
    void first();
    mock.emit = onState;
    // The daily look a moment after starting, as the app does.
    const t = window.setTimeout(() => {
      if (mock.state.mode !== "off" && mockMode() !== "none") mockLook();
    }, 1500);
    return () => {
      stopped = true;
      window.clearTimeout(t);
      mock.emit = null;
    };
  }
  const unlisten = listen<UpdateState>(EVENT_UPDATE, (e) => onState(e.payload));
  const unlistenOpen = listen(EVENT_UPDATE_OPEN, () => {
    if (!stopped) useUpdates.setState((u) => ({ dialog: !!u.state && dialogStays(true, u.state.status), laterFor: null }));
  });
  // Asked once both are heard, so no change in between is missed.
  void Promise.allSettled([unlisten, unlistenOpen]).then(first);
  return () => {
    stopped = true;
    void unlisten.then((f) => f());
    void unlistenOpen.then((f) => f());
  };
}

// ----------------------------------------------------------------- notes

/**
 * The release notes as short lines, in the first of `languages` that has
 * some (the UI passes its own language). The release pipeline
 * (tools/release/latest-json.mjs) writes them as a JSON object of Markdown
 * lists keyed by language: {"en": "...", "tr": "...", "ru": "...",
 * "zh-CN": "..."}. Null when none of `languages` has notes (the UI then
 * links to the release page instead of showing another language).
 */
export function notesFor(notes: string | null, languages: readonly Locale[]): string[] | null {
  if (!notes) return null;
  let text: string | undefined;
  let byLanguage: Record<string, unknown>;
  try {
    const parsed: unknown = JSON.parse(notes);
    byLanguage = parsed && typeof parsed === "object" ? (parsed as Record<string, unknown>) : {};
  } catch {
    // Plain text: written in English.
    byLanguage = { en: notes };
  }
  for (const lang of languages) {
    const found = byLanguage[lang];
    if (typeof found === "string" && found.trim()) {
      text = found;
      break;
    }
  }
  if (typeof text !== "string" || !text.trim()) return null;
  const lines: string[] = [];
  for (const raw of text.split(/\r?\n/)) {
    if (!raw.trim() || /^\s*#/.test(raw)) continue;
    const plain = raw
      .replace(/\*\*|__|`/g, "")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .trim();
    const item = /^\s*[-*]\s+/.test(raw);
    if (item || lines.length === 0) lines.push(plain.replace(/^[-*]\s+/, ""));
    else lines[lines.length - 1] += " " + plain;
  }
  return lines.slice(0, 12);
}

/** Bytes as "6,1 MB" in the UI language. */
export function megabytes(bytes: number, locale: Locale): string {
  return (bytes / 1e6).toLocaleString(intlTag(locale), { maximumFractionDigits: 1, minimumFractionDigits: 1 });
}
