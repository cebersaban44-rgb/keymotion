import { create } from "zustand";
import type { EffectRequest } from "../bindings/EffectRequest";
import type { LedColor } from "../bindings/LedColor";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { LevelRange } from "../bindings/LevelRange";
import { followed, sameEffect } from "./effects";
import type { MessageKey } from "./i18n";
import { applyEffect, applyPerKey, lightAnswer, lightingLoad, lightingSave } from "./ipc";
import type { Savable } from "./store";

export type LightingTab = "effects" | "per-key";
/** Per-key tools: paint what you touch, or select keys and then colour them. */
export type PaintTool = "brush" | "select";
/** The lighting setup with edits not yet stored on the keyboard (last edited wins). */
export type LightingDraft = "effect" | "per-key" | null;

/** led index → "#rrggbb" */
export type ColorMap = Record<number, string>;

export interface LightingState {
  tab: LightingTab;
  effect: EffectRequest;
  /** Last effect successfully stored on the keyboard. */
  appliedEffect: EffectRequest | null;
  perKey: ColorMap;
  perKeyBrightness: number;
  /**
   * Per-key design last stored on the keyboard by this app, or `null` when
   * the keyboard is not showing one (nothing saved yet, or an effect was
   * applied since).
   */
  savedPerKey: { colors: ColorMap; brightness: number } | null;
  brush: string;
  tool: PaintTool;
  livePreview: boolean;
  /**
   * Which setup was edited since the last store. The keyboard holds one
   * lighting setup at a time, so only the most recently edited one counts.
   */
  draft: LightingDraft;
  /** The light the keyboard had before the last save here: "Undo" brings it
   *  back as an edit. `null` when there was none in this session, or the app
   *  doesn't know it. */
  before: LightSaved | null;
  /** The draft is that, not saved yet. */
  back: boolean;
  setTab: (t: LightingTab) => void;
  setTool: (t: PaintTool) => void;
  setEffect: (patch: Partial<EffectRequest>) => void;
  markApplied: (e: EffectRequest) => void;
  /**
   * The keyboard's lighting changed outside this page (a backup was put
   * back): `effect` is what it shows now, `null` when that isn't known (or
   * it is a per-key design), so the page offers a save. Edits being made
   * stay.
   */
  followKeyboard: (effect: EffectRequest | null) => void;
  /** `kb` has other colors for its effects than before. */
  followColors: (kb: KeyboardInfo) => void;
  markPerKeySaved: (colors: ColorMap, brightness: number) => void;
  /** Back to the effect last stored on the keyboard. */
  revertEffect: () => void;
  revertPerKey: () => void;
  paint: (leds: number[], color: string | null) => void;
  setPerKey: (m: ColorMap) => void;
  setPerKeyBrightness: (b: number) => void;
  setBrush: (c: string) => void;
  setLivePreview: (on: boolean) => void;
  /** Store the effect being edited on the keyboard (flash write). */
  applyEffectDraft: () => Promise<void>;
  /** What the user says of the light just sent, which the keyboard answered
   *  otherwise to: as wanted, it is the one saved. */
  answerLight: (right: boolean) => Promise<void>;
  /** Store the per-key design on the keyboard (flash write). */
  savePerKeyDraft: () => Promise<void>;
  /** Drop unsaved edits: back to what the keyboard stores, where known. */
  discardDraft: () => void;
  /** Open the light from before the last save, as an edit: nothing is written
   *  until it is saved. */
  goBack: () => void;
  /** Not that one after all: the light the keyboard has, on its own tab. */
  stay: () => void;
  /** Another keyboard is there: nothing to go back to. */
  forgetBefore: () => void;
}

/** The light in the keyboard: an effect or a design, never both. */
export type LightSaved = Pick<LightingState, "appliedEffect" | "savedPerKey">;

/**
 * Where the state lived before it moved to the backend (`lighting.json`,
 * lighting.rs). `initLighting` moves it over once and removes it.
 */
const LEGACY_KEY = "ks.lighting.v1";

const defaults = {
  tab: "effects" as LightingTab,
  effect: { mode: 11, color: "#ff8a3d", rainbow: true, brightness: 5, speed: 3, direction: 0 } as EffectRequest,
  appliedEffect: null as EffectRequest | null,
  perKey: {} as ColorMap,
  perKeyBrightness: 5,
  savedPerKey: null as { colors: ColorMap; brightness: number } | null,
  brush: "#ff8a3d",
  tool: "brush" as PaintTool,
  livePreview: true,
  draft: null as LightingDraft,
};

type Persisted = typeof defaults;

const HEX = /^#[0-9a-f]{6}$/i;

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const isByte = (v: unknown, max = 255): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= max;
const isHex = (v: unknown): v is string => typeof v === "string" && HEX.test(v);

function cleanEffect(v: unknown): EffectRequest | null {
  if (!isObject(v)) return null;
  const { mode, color, rainbow, brightness, speed, direction, swatch } = v;
  if (!isByte(mode) || !isHex(color) || typeof rainbow !== "boolean") return null;
  if (!isByte(brightness, 5) || !isByte(speed) || !isByte(direction)) return null;
  return { mode, color, rainbow, brightness, speed, direction, ...(isByte(swatch) && swatch > 0 ? { swatch } : {}) };
}

function cleanColors(v: unknown): ColorMap {
  const out: ColorMap = {};
  if (!isObject(v)) return out;
  for (const [led, hex] of Object.entries(v)) {
    const n = Number(led);
    if (isByte(n) && isHex(hex)) out[n] = hex;
  }
  return out;
}

/**
 * Saved lighting state from any source (the backend, the old local copy, a
 * backup): each field checked, anything odd back to its default.
 */
function sanitize(raw: unknown): Persisted {
  const s = isObject(raw) ? raw : {};
  const saved = isObject(s.savedPerKey) ? s.savedPerKey : null;
  const state: Persisted = {
    tab: s.tab === "per-key" ? "per-key" : "effects",
    effect: cleanEffect(s.effect) ?? defaults.effect,
    appliedEffect: cleanEffect(s.appliedEffect),
    perKey: cleanColors(s.perKey),
    perKeyBrightness: isByte(s.perKeyBrightness, 5) ? s.perKeyBrightness : defaults.perKeyBrightness,
    savedPerKey: saved
      ? { colors: cleanColors(saved.colors), brightness: isByte(saved.brightness, 5) ? saved.brightness : 5 }
      : null,
    brush: isHex(s.brush) ? s.brush : defaults.brush,
    tool: s.tool === "select" ? "select" : "brush",
    livePreview: typeof s.livePreview === "boolean" ? s.livePreview : defaults.livePreview,
    draft: s.draft === "effect" || s.draft === "per-key" ? s.draft : null,
  };
  // State saved before drafts were tracked: infer pending edits once, so
  // changes left unsaved then are still flagged.
  if (!("draft" in s)) state.draft = inferDraft(state);
  return state;
}

function inferDraft(s: Persisted): LightingDraft {
  const saved = s.savedPerKey;
  if (saved && (saved.brightness !== s.perKeyBrightness || !sameColors(saved.colors, s.perKey))) return "per-key";
  if (s.appliedEffect && !sameEffect(s.effect, s.appliedEffect)) return "effect";
  return null;
}

function readLegacy(): Persisted | null {
  try {
    const raw = localStorage.getItem(LEGACY_KEY);
    return raw ? sanitize(JSON.parse(raw)) : null;
  } catch {
    return null;
  }
}

function removeLegacy() {
  try {
    localStorage.removeItem(LEGACY_KEY);
  } catch {
    /* nothing to clean up */
  }
}

// Saving: the newest state goes to the backend, one write at a time and at
// most every SAVE_MS (painting changes the state on every key touched).
const SAVE_MS = 150;
let ready = false;
let pending: Persisted | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;
let writing = false;

function persist(s: Persisted) {
  // Before `initLighting` the store holds defaults, not the saved state.
  if (!ready) return;
  pending = s;
  if (!timer && !writing) timer = setTimeout(flush, SAVE_MS);
}

async function flush() {
  timer = null;
  if (writing || !pending) return;
  const next = pending;
  pending = null;
  writing = true;
  try {
    await lightingSave(next);
  } catch (e) {
    console.error(e);
  } finally {
    writing = false;
    if (pending && !timer) timer = setTimeout(flush, SAVE_MS);
  }
}

/**
 * Load the saved state from the backend before the first render. The first
 * time, the copy the app kept in local storage before is moved over (and
 * removed once the backend has it). Safe to call again (after an import).
 */
export async function initLighting(): Promise<void> {
  // A write still waiting would put back what is being replaced.
  pending = null;
  if (timer) clearTimeout(timer);
  timer = null;
  let state: Persisted | null = null;
  try {
    const saved = await lightingLoad();
    if (saved) {
      state = sanitize(saved);
      removeLegacy();
    } else {
      state = readLegacy();
      if (state) {
        await lightingSave(state);
        removeLegacy();
      }
    }
  } catch (e) {
    console.error(e);
    state ??= readLegacy();
  }
  if (state) {
    const { appliedEffect, savedPerKey, before } = useLighting.getState();
    // Read again after a profile or a backup brought another light.
    const same = sameSaved({ appliedEffect, savedPerKey }, state);
    useLighting.setState({ ...state, before: same ? before : null, back: false });
  }
  ready = true;
}

export const useLighting = create<LightingState>((set, get) => {
  const save = () => {
    const { tab, effect, appliedEffect, perKey, perKeyBrightness, savedPerKey, brush, tool, livePreview, draft } = get();
    persist({ tab, effect, appliedEffect, perKey, perKeyBrightness, savedPerKey, brush, tool, livePreview, draft });
  };
  const update = (patch: Partial<LightingState>) => {
    // Any other edit, and a save, is no longer just the light from before.
    set("draft" in patch ? { back: false, ...patch } : patch);
    save();
  };
  /** A light was saved: what was there before it can be brought back. */
  const saved = (now: LightSaved) => {
    const { appliedEffect, savedPerKey, before } = get();
    const last = { appliedEffect, savedPerKey };
    const known = appliedEffect || savedPerKey ? last : null;
    update({ ...now, draft: null, before: known && sameSaved(known, now) ? before : known });
  };
  /** `light` in its editor; `draft`: as an edit. */
  const open = ({ appliedEffect, savedPerKey }: LightSaved, draft: boolean) => {
    if (savedPerKey)
      update({
        perKey: { ...savedPerKey.colors },
        perKeyBrightness: savedPerKey.brightness,
        tab: "per-key",
        draft: draft ? "per-key" : null,
        back: draft,
      });
    else if (appliedEffect)
      update({ effect: { ...appliedEffect }, tab: "effects", draft: draft ? "effect" : null, back: draft });
  };
  /** Notes the light last sent as the one saved. */
  let sent = () => {};
  return {
    ...defaults,
    before: null,
    back: false,
    setTab: (tab) => update({ tab }),
    setTool: (tool) => update({ tool }),
    // A color without a place in the keyboard's row leaves the last one's.
    setEffect: (patch) =>
      update({ effect: { ...get().effect, ...(patch.color ? { swatch: undefined } : {}), ...patch }, draft: "effect" }),
    // The keyboard shows one lighting setup at a time: storing an effect
    // replaces the per-key design and vice versa.
    markApplied: (appliedEffect) => saved({ appliedEffect, savedPerKey: null }),
    followColors: (kb) => {
      const now = followed(kb, get());
      if (now) update(now);
    },
    followKeyboard: (known) => {
      const { draft, effect } = get();
      update({
        appliedEffect: known ? { ...known } : null,
        savedPerKey: null,
        effect: known && draft !== "effect" ? { ...known } : effect,
        before: null,
        back: false,
      });
    },
    markPerKeySaved: (colors, brightness) =>
      saved({ savedPerKey: { colors: { ...colors }, brightness }, appliedEffect: null }),
    revertEffect: () => {
      const { appliedEffect, draft } = get();
      if (appliedEffect) update({ effect: { ...appliedEffect }, draft: draft === "effect" ? null : draft });
    },
    revertPerKey: () => {
      const { savedPerKey: saved, draft } = get();
      if (saved)
        update({ perKey: { ...saved.colors }, perKeyBrightness: saved.brightness, draft: draft === "per-key" ? null : draft });
    },
    paint: (leds, color) => {
      const next = { ...get().perKey };
      for (const l of leds) {
        if (color) next[l] = color;
        else delete next[l];
      }
      update({ perKey: next, draft: "per-key" });
    },
    setPerKey: (perKey) => update({ perKey, draft: "per-key" }),
    setPerKeyBrightness: (perKeyBrightness) => update({ perKeyBrightness, draft: "per-key" }),
    setBrush: (brush) => update({ brush }),
    setLivePreview: (livePreview) => update({ livePreview }),
    applyEffectDraft: async () => {
      const effect = { ...get().effect };
      sent = () => get().markApplied(effect);
      await applyEffect(effect);
      sent();
    },
    answerLight: async (right) => {
      await lightAnswer(right);
      if (right) sent();
    },
    savePerKeyDraft: async () => {
      const { perKey, perKeyBrightness } = get();
      const colors = { ...perKey };
      sent = () => get().markPerKeySaved(colors, perKeyBrightness);
      await applyPerKey(toLedColors(colors), perKeyBrightness);
      sent();
    },
    discardDraft: () => {
      const { draft, appliedEffect, savedPerKey } = get();
      if (draft === "effect" && appliedEffect) update({ effect: { ...appliedEffect }, draft: null });
      else if (draft === "per-key" && savedPerKey)
        update({ perKey: { ...savedPerKey.colors }, perKeyBrightness: savedPerKey.brightness, draft: null });
      else update({ draft: null });
    },
    goBack: () => {
      const { before } = get();
      if (before) open(before, true);
    },
    stay: () => open(get(), false),
    forgetBefore: () => set({ before: null, back: false }),
  };
});

export function hexToRgb(hex: string): [number, number, number] {
  const v = parseInt(hex.replace("#", ""), 16);
  return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
}

export function rgbToHex(r: number, g: number, b: number): string {
  return `#${[r, g, b].map((n) => n.toString(16).padStart(2, "0")).join("")}`;
}

/** Whether a save on the page of the guide's light step `step` has something
 *  to save: an effect of the kind the step is about (`more`: the makers'
 *  extra ones) or a design that isn't the keyboard's. */
export function lightToSave(
  s: Pick<Persisted, "effect" | "appliedEffect" | "perKey" | "perKeyBrightness" | "savedPerKey">,
  step: "effect" | "perKey" | "moreEffects",
  more: readonly number[],
): boolean {
  if (step === "perKey") {
    return !s.savedPerKey || s.savedPerKey.brightness !== s.perKeyBrightness || !sameColors(s.savedPerKey.colors, s.perKey);
  }
  if (more.includes(s.effect.mode) !== (step === "moreEffects")) return false;
  return !s.appliedEffect || !sameEffect(s.effect, s.appliedEffect);
}

/**
 * Which lighting edits are not on the keyboard yet, or `null`. Edits that
 * end up equal to what is stored do not count, nor does what this keyboard
 * doesn't have (`on`): a design or an effect of another keyboard, or from a
 * version that offered it, is nothing to save here.
 */
export function lightingUnsaved(
  s: Pick<LightingState, "draft" | "effect" | "appliedEffect" | "perKey" | "perKeyBrightness" | "savedPerKey">,
  on: Savable,
): LightingDraft {
  if (s.draft === "effect" && on.effects && !on.effects.includes(s.effect.mode)) return null;
  if (s.draft === "effect") return s.appliedEffect && sameEffect(s.effect, s.appliedEffect) ? null : "effect";
  if (s.draft === "per-key" && on.designs) {
    const saved = s.savedPerKey;
    const same = saved
      ? saved.brightness === s.perKeyBrightness && sameColors(saved.colors, s.perKey)
      : Object.keys(s.perKey).length === 0;
    return same ? null : "per-key";
  }
  return null;
}

/** Whether the light kept in `s` is at the 5 of earlier versions on a
 *  keyboard that goes one level higher (`AaStatus.belowTop`): saving it
 *  again, unchanged, takes it there. */
export function oneMoreLevel(s: Pick<LightingState, "appliedEffect" | "savedPerKey">, kb: Pick<KeyboardInfo, "aaStatus">): LightingDraft {
  if (!kb.aaStatus?.belowTop) return null;
  if (s.savedPerKey) return s.savedPerKey.brightness === 5 ? "per-key" : null;
  return s.appliedEffect && Math.max(s.appliedEffect.brightness, s.appliedEffect.speed) === 5 ? "effect" : null;
}

/** `level` as a keyboard with these levels shows it: the record is one for
 *  every keyboard, and one starts at 1 or stops at 4 where another has 0–5. */
export function inRange(level: number, range: LevelRange): number {
  return Math.min(Math.max(level, range.min), range.max);
}

/** The same light in the keyboard. */
function sameSaved(a: LightSaved, b: LightSaved): boolean {
  if (a.savedPerKey || b.savedPerKey)
    return (
      !!a.savedPerKey &&
      !!b.savedPerKey &&
      a.savedPerKey.brightness === b.savedPerKey.brightness &&
      sameColors(a.savedPerKey.colors, b.savedPerKey.colors)
    );
  return a.appliedEffect && b.appliedEffect ? sameEffect(a.appliedEffect, b.appliedEffect) : a.appliedEffect === b.appliedEffect;
}

/** Same colours on the same keys (case-insensitive hex). */
export function sameColors(a: ColorMap, b: ColorMap): boolean {
  const ka = Object.keys(a);
  if (ka.length !== Object.keys(b).length) return false;
  return ka.every((k) => b[Number(k)]?.toLowerCase() === a[Number(k)]?.toLowerCase());
}

export function toLedColors(map: ColorMap): LedColor[] {
  return Object.entries(map).map(([led, hex]) => {
    const [r, g, b] = hexToRgb(hex);
    return { led: Number(led), r, g, b };
  });
}

/** Effects that react to key presses rather than animating on their own
 *  (from 204 on Shinetek's, effectPictures.ts). */
export const REACTIVE_EFFECTS = new Set([2, 3, 13, 14, 15, 204, 212, 229, 230, 231, 232]);
/** Of those, the ones that leave every key dark until one is pressed
 *  (Single key off is lit until then, and so is 232). */
export const DARK_UNTIL_PRESSED = new Set([2, 13, 14, 15, 204, 212, 229, 230, 231]);

/**
 * The one colour palette of the app's light pickers (effects, per-key,
 * focus timer, gauges) and of the calibration pattern. Names are read out
 * instead of the colour code.
 */
export const PALETTE: readonly { hex: string; name: MessageKey }[] = [
  { hex: "#ffffff", name: "color.white" },
  { hex: "#ff3b30", name: "color.red" },
  { hex: "#ff8a3d", name: "color.orange" },
  { hex: "#ffcc00", name: "color.yellow" },
  { hex: "#a8e43a", name: "color.lime" },
  { hex: "#34c759", name: "color.green" },
  { hex: "#2ee6d6", name: "color.cyan" },
  { hex: "#38b6ff", name: "color.sky" },
  { hex: "#3a5bff", name: "color.blue" },
  { hex: "#8b5cf6", name: "color.violet" },
  { hex: "#e040fb", name: "color.magenta" },
  { hex: "#ff4fa3", name: "color.pink" },
];

export const SWATCHES = PALETTE.map((p) => p.hex);
