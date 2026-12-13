// Usage data (1.4.0 tracking skeleton): the choice, the device number and
// what was sent, from the backend (src-tauri/src/usage). Pages and errors
// are counted through `notePage` / `noteError`; the backend drops them while
// usage data is off.

import { invoke } from "@tauri-apps/api/core";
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
  load: () => Promise<void>;
  setChoice: (choice: UsageChoice) => Promise<void>;
  cardShown: () => Promise<void>;
}

export const useUsage = create<UsageStore>((set, get) => ({
  status: null,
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
