// Browser mock (development only): the backend's side of the test guide for
// `?mock=kind` (lib/ipc.ts `guideStep`), with the rules of guide.rs that the
// page depends on: `ask` first on every connection, nothing after a stop until
// the cable was out, and whatever was changed goes back.
//
// `&guideFault=<action>:<why>` makes that action stop the guide once (a
// `StopReason`; "forGood" after another colon keeps it stopped), or answer
// "not-now", or fail with the backend's words ("error"); `stop:error`: what
// was changed can't go back yet. `&quiet`: the keyboard
// never says that its light was changed. `&darkest`: its light is at its lowest
// level; `&blue`: a steady blue one; `&noted`: Keymotion noted it down before. `window.__ksMockGuide` tells the
// end-to-end checks what was asked for and what is still changed.

import f75Geometry from "../bindings/geometry-aula-f75-max.json";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { GuideAction } from "../bindings/GuideAction";
import type { GuideAnswer } from "../bindings/GuideAnswer";
import type { GuideLight } from "../bindings/GuideLight";
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { LightChange } from "../bindings/LightChange";
import type { LightSeen } from "../bindings/LightSeen";
import type { LightTrial } from "../bindings/LightTrial";
import type { StopReason } from "../bindings/StopReason";
import type { UnlockStep } from "../bindings/UnlockStep";
import type { Unread } from "../bindings/Unread";

const q = new URLSearchParams(location.search);
const kind = q.get("kind") ?? "max";

const BLUE = "#0000ff";
const YELLOW = "#ffff00";
const steadyMode = kind === "old" ? 221 : 207;
const light = (mode: number, brightness: number, color = "#ff0000"): EffectRequest => ({ mode, color, rainbow: false, brightness, speed: 3, direction: 0 });
/** The light on the keyboard before the guide. */
const own = q.has("blue") ? light(steadyMode, 4, BLUE) : light(kind === "old" ? 223 : 201, q.has("darkest") ? 1 : 5);

const state = {
  /** Every action, in order, and `stop`. */
  sent: [] as string[],
  /** What is changed on the keyboard now. */
  changed: new Set<"light" | "key" | "macro">(),
  asked: false,
  stopped: false,
  forGood: false,
  /** `&elsewhere`: another program painted some keys. */
  elsewhere: q.has("elsewhere"),
  /** `&unseen`: the macro was sent off Page Down, and nobody saw it gone. */
  macroUnseen: q.has("unseen"),
  /** What stays changed while it is locked. */
  stays: undefined as UnlockStep[] | undefined,
  old: (q.has("noted") ? { effect: own, exact: kind === "max", change: "same" } : null) as GuideLight | null,
  now: null as EffectRequest | null,
  /** Ends what runs. */
  end: null as ((a: GuideAnswer) => void) | null,
  fault: q.get("guideFault"),
};
(window as unknown as { __ksMockGuide: typeof state }).__ksMockGuide = state;

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const done = (more: Partial<GuideAnswer> = {}): GuideAnswer => ({ state: "done", ...more });
const notNow: GuideAnswer = { state: "not-now" };
const shows = (effect: EffectRequest, change: LightChange = "same", exact = true): GuideLight => ({ effect, exact, change });

const tell = () => (window as unknown as { __ksMockPlug: (what: null) => void }).__ksMockPlug(null);
/** `&job=home` and `&job=mute`: Page Down has another job in Keymotion. */
export const pageDown: KeyActionInfo | undefined =
  q.get("job") === "home" ? { kind: "key", modifiers: 0, code: 0x4a } : q.get("job") === "mute" ? { kind: "media", usage: 0xe2 } : undefined;

/** Another program painted some keys, or they were cleared: the keyboard's
 *  next state says so. */
function elsewhere(painted: boolean) {
  state.elsewhere = painted;
  tell();
}

/** The cable came out: what was changed is put back by the backend once the
 *  keyboard is there again. */
export function unplugged() {
  state.asked = false;
  state.stopped = state.forGood;
  state.changed.clear();
  state.end?.({ state: "stopped", why: "unplugged", locked: "untilReplug" });
  state.end = null;
}

/** Something that takes `ms`, or ends with `stop`. */
function running(ms: number, answer: () => GuideAnswer): Promise<GuideAnswer> {
  return new Promise((resolve) => {
    const id = setTimeout(() => state.end?.(answer()), ms);
    state.end = (a) => {
      clearTimeout(id);
      state.end = null;
      resolve(a);
    };
  });
}

export async function step(a: GuideAction): Promise<GuideAnswer> {
  // Said again after every cable: the lock is the backend's.
  const locked = (): GuideAnswer => ({ state: "stopped", why: "magnetic-changed", locked: "forGood", stays: state.stays });
  if (a.do === "own-change") {
    if (!state.stopped) return notNow;
    state.sent.push(a.do);
    await wait(200);
    Object.assign(state, { stopped: false, forGood: false, asked: true, stays: undefined });
    state.changed.clear();
    return done({ backup: Date.now() });
  }
  if (state.forGood && a.do === "ask") return locked();
  if (state.stopped || state.end || (!state.asked && a.do !== "ask")) return notNow;
  const [faulty, why, lock] = state.fault?.split(":") ?? [];
  if (faulty === a.do) {
    state.fault = null;
    state.sent.push(a.do);
    await wait(200);
    if (why === "not-now") return notNow;
    if (why === "error") throw new Error("another program is talking to the keyboard: AJAZZ driver");
    state.stopped = true;
    state.forGood = lock === "forGood";
    if (state.forGood) {
      const ways = { light: "effect", key: "keymap", macro: "macros" } as const;
      if (state.changed.size) state.stays = [...state.changed].map((c) => ways[c]);
      return locked();
    }
    state.changed.clear();
    return { state: "stopped", profile: lock === "profile" ? 1 : undefined, why: why as StopReason, locked: "untilReplug", reports: why === "wrong-answer" ? ["AA55CC330E5E0300"] : undefined };
  }
  if (a.do !== "listen") state.sent.push(a.do);
  const old = state.old?.effect;
  const show = (effect: EffectRequest, change?: LightChange) => {
    state.changed.add("light");
    state.now = effect;
    return done({ light: shows(effect, change) });
  };
  const back = () => {
    state.changed.delete("light");
    state.now = null;
    return done({ light: state.old ?? undefined });
  };
  if (a.do === "listen") {
    if (q.has("quiet") || (state.old && !q.has("noted"))) return running(20_000, () => done());
    return running(1200, () => done({ light: (state.old = shows(own)) }));
  }
  if (a.do === "live-show") return running(5000, back);
  if (a.do === "live-alone") return running(15_000, () => done());
  if (a.do === "live-unplug") return running(30_000, back);
  await wait(250);
  switch (a.do) {
    case "ask":
      state.asked = true;
      if (kind === "v2") state.old = shows(own);
      return done({
        firmware: { max: "0.37", v108: "0.29", v2: "1.2.0.1", old: "0.08" }[kind],
        battery: kind === "max" ? 94 : undefined,
        unread: ({ max: ["colors", "keys"], v108: ["light", "colors", "keys"], old: ["light", "all-keys"] } as Record<string, Unread[]>)[kind],
        light: state.old ?? undefined,
      });
    case "old-light":
      return done({ light: (state.old = shows(a.light, "same", false)) });
    case "backup":
      return done({ backup: Date.now(), drawing: f75Geometry as GeometryInfo });
    case "light-dimmer": {
      const from = state.now ?? old!;
      return from.brightness <= 1 ? show({ ...from, brightness: 2 }, "brighter") : show({ ...from, brightness: from.brightness - 1 }, "dimmer");
    }
    case "light-steady":
      // One colour: no other to turn to, so another effect it is.
      if (kind === "old" && old!.mode === steadyMode) return show({ ...old!, mode: 223 });
      return show({ ...old!, mode: steadyMode, color: old!.mode === steadyMode && old!.color === BLUE ? YELLOW : BLUE });
    case "light-other":
      return show({ ...old!, mode: old!.mode + 1 });
    case "colors-off":
      elsewhere(false);
      return done();
    case "light-back":
      return back();
    case "paint-back":
      if (!q.has("esc")) return back();
      elsewhere(true);
      return { ...back(), escStays: true };
    case "paint-esc":
      state.changed.add("light");
      return done();
    case "key-change":
      state.changed.add("key");
      return done();
    case "key-anew":
      return done({ pageDown });
    case "key-back":
      state.changed.delete("key");
      return done();
    case "macro-put":
      state.changed.add("macro");
      state.macroUnseen = kind !== "v2";
      tell();
      return done({ pageDown });
    case "macro-back":
      state.changed.delete("macro");
      return done({ pageDown });
    case "macro-gone":
      state.macroUnseen = false;
      tell();
      return done();
    case "light-same":
    case "compare":
    case "after-replug":
      return done();
  }
}

/** What `live-alone` and `live-unplug` were answered. */
export async function lightAnswer(trial: LightTrial, answer: LightSeen): Promise<GuideAnswer> {
  state.sent.push(`light-answer:${trial}:${answer}`);
  await wait(250);
  state.changed.delete("light");
  return done({ light: state.old ?? undefined });
}

export async function stop(): Promise<GuideAnswer> {
  state.sent.push("stop");
  if (state.fault?.startsWith("stop:")) {
    state.fault = null;
    throw new Error("another program is using the keyboard (ajazz-driver)");
  }
  state.changed.clear();
  state.now = null;
  const answer = done({ light: state.old ?? undefined });
  state.end?.(answer);
  await wait(50);
  return answer;
}

export async function lights(): Promise<EffectRequest[]> {
  await wait(100);
  const modes = kind === "old" ? [221, 223, 224, 225, 226, 227, 228] : [201, 202, 203, 204, 205, 206, 207, 208, 209, 211, 212, 215, 216, 217, 218, 219];
  return modes.map((m) => light(m, 5));
}
