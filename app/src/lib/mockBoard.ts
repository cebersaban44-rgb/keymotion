// Browser mock (development only): any keyboard Keymotion knows, by its id,
// for `?mock=listed&board=<id>` (lib/ipc.ts). The list is the backend's own
// (crates/kb-devices/boards.json); what is made of it here is a small copy
// of the backend's rules (crates/kb-devices/src/boards.rs `furnish`,
// `model`): keep the two in step. `tools/mock-board.test.mjs` runs it over
// every keyboard; `tools/check-stand-in.mjs` checks that none of it is in the
// built app.

import familyFacts from "../bindings/family-facts.json" with { type: "json" };
import type { AlertLightsInfo } from "../bindings/AlertLightsInfo";
import type { AlertLightsState } from "../bindings/AlertLightsState";
import type { AaReadBack } from "../bindings/AaReadBack";
import type { Feature } from "../bindings/Feature";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyboardProtocol } from "../bindings/KeyboardProtocol";
import type { ColorRow } from "../bindings/ColorRow";
import type { KeyActionSupport } from "../bindings/KeyActionSupport";
import type { OwnEffect } from "../bindings/OwnEffect";
import type { RectGeo } from "../bindings/RectGeo";
import type { SettingsOffer } from "../bindings/SettingsOffer";

/** What the stand-in takes from the list, or from a model file. */
export interface MockBoard {
  id: string;
  name: string;
  /** Its USB product string and product id. */
  product: string;
  pid: string;
  /** One its owners reported; null: none known, so none is shown. */
  firmware: string | null;
  vendor: string;
  protocol: KeyboardProtocol;
  layout: string;
  hasKnob: boolean;
  magnetic: boolean;
  byChoice: boolean;
  /** Its key lights have one colour. */
  oneColor: boolean;
  /** The highest brightness and speed of its maker's driver. */
  topLevel: number;
  /** Built-in effects it doesn't have. */
  noEffects: number[];
  /** Effects past the family's own that it has. */
  moreEffects: number[];
  screen: { width: number; height: number } | null;
  /** The most frames its screen takes; 0 without one. */
  maxFrames: number;
  features: Feature[];
  /** It keeps its changed keys in one list of twelve. */
  keysInOneList?: boolean;
  /** Its own settings, as the backend offers them (dto.rs `SettingsOffer`). */
  settings?: SettingsOffer;
  /** Its own effects, where they are none of the app's
   *  (`KeyboardFacts.ownEffects`). */
  ownEffects?: OwnEffect[];
  geometry: GeometryInfo;
}

/** What SparkLink's tell: "off" and twenty numbers. */
const SPARK_EFFECTS: OwnEffect[] = [
  { mode: 0, name: null, speed: false, direction: false, colors: "none" },
  ...Array.from({ length: 20 }, (_, n): OwnEffect => ({ mode: 64 + n, name: null, speed: true, direction: true, colors: "row" })),
];

/** Shinetek's effects (kb-protocol `shinetek::light`): the numbers, and which
 *  of them have no speed, run two ways, or choose no colour or a fade. */
function shinetek(from: number, numbers: number[], knobs: { still: number; ways?: number[]; plain: number[]; fade?: number }): OwnEffect[] {
  const colors = (n: number): OwnEffect["colors"] => (knobs.plain.includes(n) ? "none" : n === knobs.fade ? "fades" : "row");
  return numbers.map((n) => ({ mode: from + n, name: null, speed: n !== knobs.still, direction: !!knobs.ways?.includes(n), colors: colors(n) }));
}
const TWENTY = Array.from({ length: 20 }, (_, i) => i + 1);
const SHINETEK_EFFECTS = {
  "ajazz-ak820-max": shinetek(200, TWENTY.filter((n) => ![10, 13, 14, 20].includes(n)), { still: 7, ways: [1, 3, 6, 9, 19], plain: [2, 5] }),
  "ajazz-ak108-v2": shinetek(200, TWENTY, { still: 7, plain: [2, 5], fade: 10 }),
  "ajazz-ak820": shinetek(220, TWENTY.filter((n) => n !== 2), { still: 1, plain: TWENTY }),
};
const SHINETEK_COLORS: ColorRow = {
  colors: ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ff00ff", "#00ffff", "#ffffff"],
  fades: [
    ["#ffff00", "#ff0000"], ["#ffff00", "#00ff00"], ["#8800ff", "#0000ff"], ["#00ffff", "#00ff00"],
    ["#00ffff", "#0000ff"], ["#ffffff", "#ff0000"], ["#ffffff", "#00ff00"], ["#ffffff", "#0000ff"],
  ],
  change: false,
};
/** SparkLink's, where two can be the same. */
const SPARK_COLORS: ColorRow = { colors: [...SHINETEK_COLORS.colors.slice(0, 6), "#ff0000"], fades: [], change: true };
/** The media keys its makers' pages offer (shinetek.rs `MEDIA`). */
const SHINETEK_MEDIA = [0x183, 0xea, 0xe9, 0xe2, 0xb7, 0xb6, 0xcd, 0xb5, 0x18a, 0x223, 0x192, 0x224, 0x225, 0x226, 0x227, 0x221, 0x22a, 0x194];
function fnLight(own: OwnEffect[]): KeyboardInfo["effectNow"] {
  const mode = Number(new URLSearchParams(location.search).get("fn"));
  return own.some((e) => e.mode === mode) ? { mode, color: "#ffffff", rainbow: true, brightness: 5, speed: 3, direction: 0 } : undefined;
}

type UsbId = [vid: number, pid: number];

/** boards.json, as far as it is used here. */
interface BoardList {
  /** HID usage, light, "AA" index, id, label. */
  keys: [number, number, number, string, string][];
  /** For each layout its keys: HID usage, x, y, width, height. */
  layouts: [number, number, number, number, number][][];
  boards: {
    id: string;
    name: string;
    title?: string;
    family: "ff13" | "aa";
    ids: UsbId[];
    layout: number;
    screen?: [number, number, number];
    magnetic?: boolean;
    knob?: boolean;
    unlit?: UsbId[];
    no_macros?: boolean;
    one_color?: UsbId[];
    no_per_key?: boolean;
    level_max?: [vid: number, pid: number, level: number][];
    no_effects?: [vid: number, pid: number, effects: number[]][];
    more_effects?: [vid: number, pid: number, effects: number[]][];
    /** Minutes of its sleep values 1 to 3 ("04 xx"). */
    settings?: { sleep?: [number, number, number]; sleep_default?: number };
    no_settings?: UsbId[];
    choice?: boolean;
  }[];
}

/** Places in the list are in twentieths of a key. */
const UNIT = 20;

/** How sellers call a keyboard with this many keys (`size_of`). */
const SIZES: [most: number, name: string][] = [[57, ""], [64, "60"], [71, "65"], [84, "75"], [93, "80"], [102, "98"], [Infinity, "100"]];

/** The most frames of this screen an upload holds (kb-protocol
 *  sonix/screen.rs `Panel::max_frames`), and never more than its maker says. */
const frames = (width: number, height: number, said: number) =>
  Math.min(said || Infinity, 255, Math.floor((2215 * 4096 - 256) / (width * height * 2)));

const hex = (n: number) => n.toString(16).toUpperCase().padStart(4, "0");

function drawing(list: BoardList, layout: number): GeometryInfo {
  const known = new Map(list.keys.map((k) => [k[0], k]));
  const keys = (list.layouts[layout] ?? []).map(([hid, x, y, w, h]) => {
    const key = known.get(hid);
    if (!key) throw new Error(`no key for usage 0x${hid.toString(16)}`);
    return { id: key[3], label: key[4], led: key[1], hid, x: x / UNIT, y: y / UNIT, w: w / UNIT, h: h / UNIT };
  });
  return {
    width: Math.max(...keys.map((k) => k.x + k.w)),
    height: Math.max(...keys.map((k) => k.y + k.h)),
    source: "maker's driver, key list",
    screen: null,
    knob: null,
    keys,
  };
}

/** The drawing with the keyboard's screen and knob where there is free room
 *  for them: the knob in the top right corner, the screen beside it in the
 *  top row or, on a compact keyboard, in the right column's gap. */
export function furnish(plain: GeometryInfo, screen: { width: number; height: number } | null, hasKnob: boolean): GeometryInfo {
  const free = (r: RectGeo) => {
    const clear = (a: number, b: number, c: number, d: number) => a + b <= c + 0.05 || c + d <= a + 0.05;
    return r.x >= 0 && r.y >= 0 && plain.keys.every((k) => clear(r.x, r.w, k.x, k.w) || clear(r.y, r.h, k.y, k.h));
  };
  const corner = { x: plain.width - 1, y: 0, w: 1, h: 1 };
  const knob = hasKnob && free(corner) ? { x: corner.x, y: corner.y, d: 1 } : null;
  return { ...plain, knob, screen: screen && screenPlace(plain, screen.width / screen.height, knob?.x ?? plain.width, free) };
}

/** Where a screen of this shape is drawn; `end`: where the top row's room
 *  ends. */
function screenPlace(plain: GeometryInfo, shape: number, end: number, free: (r: RectGeo) => boolean): RectGeo | null {
  const rowEnd = Math.max(0, ...plain.keys.filter((k) => k.y < 0.9).map((k) => k.x + k.w));
  const room = end - rowEnd;
  if (room >= 0.99) {
    const w = Math.min(shape, room - 0.1, 3);
    const h = Math.min(w / shape, 1);
    const r = { x: rowEnd + (room - w) / 2, y: (1 - h) / 2, w, h };
    return free(r) ? r : null;
  }
  // Only on the compact boards: elsewhere nobody told us.
  if (plain.keys.length > 84) return null;
  const column = plain.keys.filter((k) => k.x + k.w > plain.width - 0.9).sort((a, b) => a.y - b.y);
  let gap = { top: 0, bottom: 0 };
  column.slice(1).forEach((k, i) => {
    const above = column[i]!;
    // Of two gaps as wide, the lower one, as in the backend.
    if (k.y - (above.y + above.h) >= gap.bottom - gap.top) gap = { top: above.y + above.h, bottom: k.y };
  });
  if (gap.bottom - gap.top < 0.9) return null;
  const h = Math.min(1 / shape, gap.bottom - gap.top - 0.1);
  const w = Math.min(h * shape, 1);
  const r = { x: plain.width - (1 + w) / 2, y: (gap.top + gap.bottom - h) / 2, w, h };
  return free(r) ? r : null;
}

/** The keyboard `id` of the list; null when it isn't there. */
export function listedBoard(list: BoardList, id: string): MockBoard | null {
  const b = list.boards.find((x) => x.id === id);
  if (!b) return null;
  const screen = b.screen ? { width: b.screen[0], height: b.screen[1] } : null;
  const geometry = furnish(drawing(list, b.layout), screen, !!b.knob);
  // Of its USB ids, one sold with lights, if there is one.
  const among = (ids: UsbId[] | undefined, [vid, pid]: UsbId) => !!ids?.some((u) => u[0] === vid && u[1] === pid);
  const dark = (x: UsbId) => among(b.unlit, x);
  const usb = b.ids.find((x) => !dark(x)) ?? b.ids[0]!;
  const oneColor = among(b.one_color, usb);
  const at = <T,>(list: [number, number, T][] | undefined) => list?.find((x) => x[0] === usb[0] && x[1] === usb[1])?.[2];
  const own = b.magnetic || among(b.no_settings, usb) ? undefined : b.settings;
  const protocol = b.family === "aa" ? "ajazz-aa" : "sonix-ff13";
  const features: Feature[] = [
    ...(dark(usb) ? [] : (["lighting"] as const)),
    ...(dark(usb) || oneColor || b.no_per_key ? [] : (["per-key-rgb"] as const)),
    "keymap",
    ...(b.no_macros ? [] : (["macros"] as const)),
    ...(own ? (["options"] as const) : []),
    ...(screen ? (["screen", "clock"] as const) : []),
  ];
  return {
    id,
    name: b.title ?? b.name,
    product: b.name,
    pid: hex(usb[1]),
    // Any real one on the cable says its own; the guide goes by it.
    firmware: "1.00",
    vendor: "",
    protocol,
    layout: SIZES.find(([most]) => geometry.keys.length <= most)![1],
    hasKnob: !!b.knob,
    magnetic: !!b.magnetic,
    byChoice: !!b.choice,
    oneColor,
    topLevel: at(b.level_max) ?? 5,
    noEffects: at(b.no_effects) ?? [],
    moreEffects: at(b.more_effects) ?? [],
    screen,
    maxFrames: b.screen ? frames(...b.screen) : 0,
    features,
    settings: own && {
      sleep: own.sleep ? [0, ...own.sleep] : [],
      usual: { sleep: own.sleep?.[(own.sleep_default ?? 2) - 1] ?? 0, responseLevel: 2 },
      // One that says what it holds: here what they come with.
      ...(familyFacts[protocol].reportsSettings && { held: { sleep: 5, responseLevel: 2 }, guide: { sleep: 5, responseLevel: 5 } }),
    },
    geometry,
  };
}

/** The keyboards with a model file (crates/kb-devices/models) that have no
 *  stand-in of their own: what the file says of them. */
export const MODEL_FILES: Record<string, Omit<MockBoard, "id" | "geometry">> = Object.fromEntries([
  ...(
    [
      ["ajazz-ak820-pro", "AJAZZ AK820 Pro", "AK820", "8009", "1.14", "AJAZZ", "75", 128, 128, 140],
      ["aula-ea75-max", "AULA EA75 Max", "AULA EA75MAX", "800A", null, "AULA", "75", 135, 240, 141],
      ["aula-f108-pro", "AULA F108 Pro", "AULA F108Pro", "800A", null, "AULA", "100", 240, 135, 141],
      ["aula-f75-max", "AULA F75 Max", "AULA F75Max", "800A", "1.10", "AULA", "75", 128, 128, 255],
    ] as const
  ).map(([id, name, product, pid, firmware, vendor, layout, width, height, said]) => [
    id,
    {
      name,
      product,
      pid,
      firmware,
      vendor,
      layout,
      maxFrames: frames(width, height, said),
      protocol: "sonix-ff13",
      hasKnob: true,
      magnetic: false,
      byChoice: false,
      oneColor: false,
      topLevel: 5,
      noEffects: [],
      moreEffects: [],
      screen: { width, height },
      features: ["lighting", "per-key-rgb", "keymap", "macros", "options", "screen", "clock"],
      settings: { sleep: [0, 1, 5, 30], usual: { sleep: id === "aula-ea75-max" ? 1 : 5, responseLevel: 2 } },
    },
  ]),
  // Shinetek's boards (USB vendor 1A2C): no screen, and no settings of their
  // own that are known.
  ...(
    [
      ["ajazz-ak108-v2", "AJAZZ AK108 V2", "AJAZZ Keyboard", "A143", "0.29", "shinetek-ff02", "108"],
      ["ajazz-ak820", "AJAZZ AK820", "AK820", "6E81", "0.08", "shinetek-ff01", "75"],
      ["ajazz-ak820-max", "AJAZZ AK820 MAX", "AK820MAX", "A036", "0.37", "shinetek-ff02", "75"],
    ] as const
  ).map(([id, name, product, pid, firmware, protocol, layout]) => [
    id,
    {
      name,
      product,
      pid,
      firmware,
      vendor: "AJAZZ",
      layout,
      maxFrames: 0,
      protocol,
      hasKnob: false,
      magnetic: false,
      byChoice: false,
      oneColor: id === "ajazz-ak820",
      keysInOneList: id === "ajazz-ak820",
      topLevel: 5,
      noEffects: [],
      moreEffects: [],
      screen: null,
      features: id === "ajazz-ak820" ? ["lighting", "keymap"] : ["lighting", "per-key-rgb", "keymap", "macros", "battery"],
      ownEffects: SHINETEK_EFFECTS[id],
    },
  ]),
  // SparkLink's (USB vendor 1CA6): magnetic, no screen, and they tell their
  // drawing and their effects once they are open.
  ...(
    [
      ["ajazz-ak820-v2", "AJAZZ AK820 V2", "AJAZZ AK820 V2", "090E", "75"],
      ["ajazz-ak980-max", "AJAZZ AK980 MAX", "AJAZZ Keyboard", "5405", "98"],
    ] as const
  ).map(([id, name, product, pid, layout]) => [
    id,
    {
      name,
      product,
      pid,
      firmware: "1.00",
      vendor: "AJAZZ",
      layout,
      maxFrames: 0,
      protocol: "sparklink",
      hasKnob: false,
      magnetic: true,
      byChoice: false,
      oneColor: false,
      topLevel: 5,
      noEffects: [],
      moreEffects: [],
      screen: null,
      features: ["lighting", "per-key-rgb", "keymap", "macros"],
      ownEffects: SPARK_EFFECTS,
    },
  ]),
] as [string, Omit<MockBoard, "id" | "geometry">][]);

/** What each family's record ids end with (crates/kb-devices/src/facts.rs). */
const RECORD_SUFFIX: Record<KeyboardProtocol, string> = {
  "sonix-ff13": "",
  "ajazz-aa": ".aa",
  "shinetek-ff02": ".st",
  "shinetek-ff01": ".st1",
  sparklink: ".spark",
};

/** Lights that come by themselves, where they cost writes (the backend's
 *  alert_lights.rs). `&alerts=`: how it stands with them, `off` without it;
 *  `free`: on, without a daily limit. `&alertsUsed=`: how many came today. */
let alertsNow: { state: AlertLightsState | "free"; used: number } | null = null;

export function setMockAlertLights(on: boolean) {
  alertsNow = { used: 0, ...alertsNow, state: on ? "on" : "off" };
}

function alertLights(limit: number): AlertLightsInfo {
  const q = new URLSearchParams(location.search);
  alertsNow ??= { state: (q.get("alerts") ?? "off") as AlertLightsState | "free", used: Number(q.get("alertsUsed") ?? 6) };
  const { state, used } = alertsNow;
  if (state === "free") return { state: "on", used: 0, limit: null, agents: null, agentsLeft: null, over: false, shows: true };
  const came = state === "full" ? limit : used;
  return { state, used: came, limit, agents: limit / 2, agentsLeft: Math.min(limit / 2, limit - came), over: false, shows: state === "on" };
}

/** What differs for a keyboard whose effects are its own (pages.rs
 *  `own_effects`, driver.rs `family::limits`), once it has told them. */
function told(b: MockBoard, kb: KeyboardInfo, readBack: AaReadBack): Partial<KeyboardInfo> {
  if (!b.ownEffects) return {};
  const { limits } = kb;
  const { ownEffects } = b;
  if (!familyFacts[b.protocol].confirmsSaves) {
    const level = { min: 1, max: 5 };
    const keyActions: KeyActionSupport = {
      disabled: false, holdMacro: false, holdMacroBroken: false, doubleClick: false, toggleMacro: false, mouseInMacros: false,
      highFKeys: false, shortcuts: false, mouse: false, fnLayer: false, missingKeys: [0x32], media: b.keysInOneList ? [] : SHINETEK_MEDIA,
    };
    return {
      protocol: b.protocol,
      facts: familyFacts[b.protocol],
      ownEffects,
      ownColors: b.oneColor ? undefined : SHINETEK_COLORS,
      effects: ownEffects.map((e) => e.mode),
      // `&fn=207`: that one was chosen on the keyboard since.
      tellsLight: b.id === "ajazz-ak820-max",
      alertLights: b.oneColor ? undefined : alertLights(b.id === "ajazz-ak820-max" ? 20 : 10),
      effectNow: fnLight(ownEffects),
      limits: { ...limits, brightness: level, speed: level, macroBudget: b.oneColor ? "unknown" : "each", keyActions, changedKeys: b.keysInOneList ? 12 : undefined },
      batteryOverUsb: !b.oneColor,
      aaStatus: undefined,
    };
  }
  const keyActions = {
    ...limits.keyActions, disabled: true, holdMacro: true, holdMacroBroken: false,
    doubleClick: false, toggleMacro: false, mouseInMacros: false, highFKeys: false,
    media: [0x6f, 0x70, 0xb5, 0xb6, 0xb7, 0xcd, 0xe2, 0xe9, 0xea, 0x183, 0x18a, 0x192, 0x194, 0x223],
  };
  const level = { min: 0, max: 5 };
  return {
    protocol: b.protocol,
    // As once it is written to.
    facts: { ...familyFacts[b.protocol], writable: true },
    ownEffects,
    ownColors: SPARK_COLORS,
    effects: ownEffects.map((e) => e.mode),
    limits: { ...limits, brightness: level, speed: level, macroBudget: "steps", keyActions },
    batteryOverUsb: false,
    // Its Fn layer is never changed. `&painted`: another program gave some of
    // its keys colors.
    aaStatus: {
      readOnly: null,
      liveLightsOff: null,
      fnLayerClosed: true,
      macrosClosed: false,
      otherProgramSuspected: false,
      backup: "spark-090e-0100-1798799400000.json",
      effectColorKnown: true,
      belowTop: false,
      paintedElsewhere: new URLSearchParams(location.search).has("painted") && readBack.perKey === null,
      readBack: { ...readBack },
    },
  };
}

/** Another keyboard's drawing for one that tells its own. */
const standIn = (g: GeometryInfo): GeometryInfo => ({ ...g, screen: null });

/** The measured drawing of a keyboard with a model file. */
async function fileDrawing(id: string): Promise<GeometryInfo | null> {
  switch (id) {
    case "ajazz-ak108-v2":
      return (await import("../bindings/geometry-ajazz-ak108-v2.json")).default;
    case "ajazz-ak820":
      return (await import("../bindings/geometry-ajazz-ak820.json")).default;
    case "ajazz-ak820-max":
      return (await import("../bindings/geometry-ajazz-ak820-max.json")).default;
    case "ajazz-ak820-pro":
      return (await import("../bindings/geometry-ajazz-ak820-pro.json")).default;
    case "ajazz-ak820-v2":
      return standIn((await import("../bindings/geometry-ajazz-ak820-pro.json")).default);
    case "ajazz-ak980-max":
      return standIn((await import("../bindings/geometry-ajazz-ak980-pro.json")).default);
    case "aula-ea75-max":
      return (await import("../bindings/geometry-aula-ea75-max.json")).default;
    case "aula-f108-pro":
      return (await import("../bindings/geometry-aula-f108-pro.json")).default;
    case "aula-f75-max":
      return (await import("../bindings/geometry-aula-f75-max.json")).default;
    default:
      return null;
  }
}

/** A keyboard with what follows from its family. */
export interface LoadedBoard extends MockBoard {
  recordId: string;
  /** What it says of itself, on top of everything else. */
  told: (kb: KeyboardInfo, readBack: AaReadBack) => Partial<KeyboardInfo>;
}

/** The keyboard the address asks for. An id nobody knows is an error: a
 *  picture of another keyboard would be taken for it. */
export async function loadBoard(id: string): Promise<LoadedBoard> {
  const b = await readBoard(id);
  return { ...b, recordId: b.id + RECORD_SUFFIX[b.protocol], told: (kb, readBack) => told(b, kb, readBack) };
}

async function readBoard(id: string): Promise<MockBoard> {
  const file = MODEL_FILES[id];
  const drawn = await fileDrawing(id);
  if (file && drawn) return { id, ...file, geometry: drawn };
  // As text: its thousands of numbers are not for the type checker to read.
  const { default: text } = await import("../../../crates/kb-devices/boards.json?raw");
  const board = listedBoard(JSON.parse(text) as BoardList, id);
  if (!board) throw new Error(`?board=${id}: no such keyboard in crates/kb-devices (boards.json, models)`);
  return board;
}
