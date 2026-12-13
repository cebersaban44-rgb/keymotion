// Usage data (1.4.0 tracking skeleton): the choice, the device number and
// what was sent, from the backend (src-tauri/src/usage). Pages and errors
// are counted through `notePage` / `noteError`; the backend drops them while
// usage data is off.

import type { FeatureId } from "../bindings/FeatureId";
import type { FeatureReason } from "../bindings/FeatureReason";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { MyReports } from "../bindings/MyReports";
import { create } from "zustand";
import type { UsageChoice } from "../bindings/UsageChoice";
import type { UsageSent } from "../bindings/UsageSent";
import type { UsageStatus } from "../bindings/UsageStatus";
import { inTauri } from "./ipc";

const mock = import.meta.env.DEV && !inTauri;

/** The browser preview: `?usage=ask` (the EU question) or `?usage=card`. */
function mockStatus(): UsageStatus {
  const p = new URLSearchParams(location.search).get("usage");
  return {
    deviceNumber: "KM-7Q4F-K2XM",
    choice: p === "ask" || p === "card" ? "unasked" : "on",
    allowed: !(p === "ask" || p === "card"),
    prompt: p === "ask" ? "ask" : p === "card" ? "card" : "none",
    region: p === "card" ? "TR" : "PL",
    pendingDays: 0,
    lastSentMs: Date.now() - 3_600_000,
  };
}

interface UsageStore {
  status: UsageStatus | null;
  /** Replies to this PC's reports not shown yet (from the hourly check). */
  unseenReplies: number;
  reportsOpen: boolean;
  openReports: (open: boolean) => void;
  load: () => Promise<void>;
  setChoice: (choice: UsageChoice) => Promise<void>;
  cardShown: () => Promise<void>;
}

export const useUsage = create<UsageStore>((set, get) => ({
  status: null,
  unseenReplies: mock && new URLSearchParams(location.search).has("reply") ? 1 : 0,
  reportsOpen: false,
  openReports: (reportsOpen) => set(reportsOpen ? { reportsOpen, unseenReplies: 0 } : { reportsOpen }),
  load: async () => {
    const status = mock ? mockStatus() : await invoke<UsageStatus>("usage_status");
    set({ status });
  },
  setChoice: async (choice) => {
    if (mock) {
      const s = get().status;
      if (s) set({ status: { ...s, choice, allowed: choice === "on", prompt: "none" } });
      return;
    }
    await invoke("usage_set_choice", { choice });
    await get().load();
  },
  cardShown: async () => {
    if (!mock) await invoke("usage_card_shown");
    const s = get().status;
    if (s) set({ status: { ...s, prompt: "none", allowed: s.choice !== "off" } });
  },
}));

export function usageSent(): Promise<UsageSent[]> {
  if (mock) return Promise.resolve([]);
  return invoke<UsageSent[]>("usage_sent");
}

export function notePage(page: string, locale: string): void {
  if (mock) return;
  invoke("usage_note", { page, locale }).catch(() => {});
}

export function noteError(key: string): void {
  if (mock) return;
  invoke("usage_note", { error: key }).catch(() => {});
}

/** A feature the user reached but couldn't use, and why (the "reason"
 *  code; counted once a day per pair). */
export function noteFeatureOff(feature: FeatureId, reason: FeatureReason): void {
  if (mock) return;
  invoke("usage_note", { featureOff: { feature, reason } }).catch(() => {});
}

if (!mock) {
  void listen<number>("usage://replies", (e) => useUsage.setState({ unseenReplies: e.payload }));
}

const MOCK_REPORTS: MyReports = {
  reports: [
    {
      id: 3,
      kind: "problem",
      sent: "2026-12-12T21:14:00Z",
      status: "solved",
      replies: [
        { text: "Thanks, we could repeat it.", at: "2026-12-12T22:00:00Z" },
        { text: "Fixed: the lights now come back after saving.", at: "2026-12-13T09:30:00Z", solvedIn: "1.4.1" },
      ],
    },
    { id: 5, kind: "unsupported", sent: "2026-12-13T08:00:00Z", status: "received", replies: [] },
  ],
  unseen: 1,
};

export function myReports(): Promise<MyReports> {
  if (mock) return Promise.resolve(new URLSearchParams(location.search).has("noReports") ? { reports: [], unseen: 0 } : MOCK_REPORTS);
  return invoke<MyReports>("my_reports");
}

/** The replies up to `at` (the newest shown, ISO time) were seen. */
export function repliesSeen(at: string): void {
  if (!mock) invoke("replies_seen", { at }).catch(() => {});
}

/** "Delete my data": how many reports the server deleted. */
export function forgetData(): Promise<number> {
  if (mock) return new Promise((ok) => setTimeout(() => ok(2), 300));
  return invoke<number>("usage_forget");
}
