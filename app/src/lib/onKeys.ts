// "On the keyboard now": who is on the keys, from the device part (src-tauri/src/on_keys.rs):
// the lights that are on, what hides those that don't show, their order and
// what showed a moment ago. Followed from the start: every page says it.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";
import type { HiddenBy } from "../bindings/HiddenBy";
import type { LightLayer } from "../bindings/LightLayer";
import type { LightNow } from "../bindings/LightNow";
import type { OnKeys } from "../bindings/OnKeys";
import { follow } from "./follow";
import { inTauri } from "./ipc";
import { DEFAULT_ORDER, isWhole } from "./onKeysRules";

const EVENT = "on-keys";
const mockOn = import.meta.env.DEV && !inTauri;

interface OnKeysStore {
  state: OnKeys | null;
  /** Put the lights in this order, the top one first (null: as they come). */
  setOrder: (order: LightLayer[] | null) => Promise<void>;
}

export const useOnKeys = create<OnKeysStore>((set) => ({
  state: null,
  setOrder: async (order) => set({ state: await saveOrder(order) }),
}));

const read = (): Promise<OnKeys> => (mockOn ? Promise.resolve(mockState()) : invoke<OnKeys>("on_keys_state"));

function saveOrder(order: LightLayer[] | null): Promise<OnKeys> {
  if (!mockOn) return invoke<OnKeys>("on_keys_order", { order });
  if (new URLSearchParams(location.search).get("keysFail") !== null) return Promise.reject("light order not saved: test");
  mock.order = order ? [...order] : [...MOCK_ORDER];
  return Promise.resolve(mockState());
}

/** Follow it while the app runs. Returns the stop function. */
export const followOnKeys = (): (() => void) =>
  follow<OnKeys>(
    read,
    (cb) => {
      if (mockOn) {
        mock.tell = cb;
        return Promise.resolve(() => {
          if (mock.tell === cb) mock.tell = null;
        });
      }
      return listen<OnKeys>(EVENT, (e) => cb(e.payload));
    },
    (state) => useOnKeys.setState({ state }),
  );

// The browser stand-in: `?keys=music` (the music over the gauges), `=nudge`
// (a reminder's wave comes now and then), `=agent` (an agent's light on every
// key), `=few` (a meeting's key over the music), `=timer`, `=missed`,
// `=preview`, `=game` (a game wants quiet), `=none`. The music's and the
// gauges' switches change it; without `keys` they and the focus timer are all
// there is.
const MOCK_ORDER: LightLayer[] = [...DEFAULT_ORDER];
const MOCK_START = Date.now();

const mock = {
  order: [...MOCK_ORDER],
  on: new Set<LightLayer>(),
  tell: null as ((s: OnKeys) => void) | null,
  started: false,
};

function mockStart() {
  if (mock.started) return;
  mock.started = true;
  const p = new URLSearchParams(location.search).get("keys");
  if (p === "none") return;
  if (p === null) {
    void mockSwitches(false);
    return;
  }
  const extra: Record<string, LightLayer> = { agent: "agent", few: "reminders", timer: "timer" };
  mock.on = new Set<LightLayer>([...(extra[p] ? [extra[p]] : []), "music", "gauges"]);
  void mockSwitches(true);
  if (p !== "nudge") return;
  window.setInterval(() => {
    mock.on.add("nudges");
    mock.tell?.(mockState());
    window.setTimeout(() => {
      mock.on.delete("nudges");
      mock.tell?.(mockState());
    }, 3500);
  }, 9000);
}

/** The lights follow the features' switches; `start`: both features begin on. */
async function mockSwitches(start: boolean) {
  const [{ useMusic }, { useGauges }, { usePomodoro }] = await Promise.all([import("./music"), import("./gauges"), import("./pomodoro")]);
  const follow = (light: LightLayer, on: boolean | undefined) => {
    if (on === undefined || mock.on.has(light) === on) return;
    if (on) mock.on.add(light);
    else mock.on.delete(light);
    mock.tell?.(mockState());
  };
  await useMusic.getState().load();
  await useGauges.getState().load();
  if (start) {
    await useMusic.getState().configure({ enabled: true });
    await useGauges.getState().configure({ enabled: true });
  } else {
    usePomodoro.subscribe((s) => follow("timer", s.state ? s.state.status !== "idle" && s.state.settings.lights : undefined));
  }
  useMusic.subscribe((s) => follow("music", s.state?.settings.enabled));
  useGauges.subscribe((s) => follow("gauges", s.state?.settings.enabled));
}

function mockState(): OnKeys {
  mockStart();
  const p = new URLSearchParams(location.search).get("keys");
  let cover: LightLayer | null = null;
  const lights: LightNow[] = mock.order
    .filter((l) => mock.on.has(l))
    .map((light) => {
      let hidden: HiddenBy | null = null;
      if (p === "preview") hidden = { by: "preview" };
      else if (p === "game") hidden = { by: "game" };
      else if (cover) hidden = { by: "light", light: cover };
      else if (isWhole(light)) cover = light;
      return { light, full: light !== "reminders" && light !== "alerts", hidden };
    });
  const now = Date.now();
  const minute = 60_000;
  return {
    order: [...mock.order],
    defaultOrder: mock.order.every((l, i) => l === MOCK_ORDER[i]),
    lights,
    preview: p === "preview" ? "lighting.preview" : null,
    recent:
      p === "none" || p === null
        ? []
        : [
            ...(mock.on.has("nudges") ? [{ light: "nudges" as const, about: "Drink water", fromMs: now, untilMs: null, missed: null }] : []),
            ...(p === "agent" ? [{ light: "agent" as const, about: "claude-code:attention", fromMs: now - 4000, untilMs: null, missed: null }] : []),
            ...(p === "few" ? [{ light: "reminders" as const, about: "Team meeting", fromMs: now - 9000, untilMs: null, missed: null }] : []),
            ...(p === "missed" ? [{ light: "nudges" as const, about: "Drink water", fromMs: now - minute, untilMs: now - minute + 5000, missed: "music" as const }] : []),
            { light: "agent", about: "claude-code:done", fromMs: MOCK_START - 3 * minute, untilMs: MOCK_START - 3 * minute + 2000, missed: null },
            { light: "nudges", about: "Stand up", fromMs: MOCK_START - 24 * minute, untilMs: MOCK_START - 24 * minute + 4000, missed: null },
            { light: "music", about: null, fromMs: MOCK_START - 26 * minute, untilMs: null, missed: null },
          ],
  };
}
