// What the app shows while no keyboard is connected: the models it supports,
// where the list of keyboards lives, and a stand-in keyboard for the pages
// that work without one (tools and the screen library).

import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { KeyboardFacts } from "../bindings/KeyboardFacts";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyboardLimits } from "../bindings/KeyboardLimits";
import type { Locale } from "./i18n/locales";
// Generated from Rust by `cargo test` (dto.rs export_mock_geometry).
import familyFacts from "../bindings/family-facts.json";
import ak980Geometry from "../bindings/geometry-ajazz-ak980-pro.json";

/** The keyboard the app supports today (site: help/keyboards), the one the
 *  stand-in below is and whose new firmware has a card of its own. */
export const SUPPORTED_MODEL = "AJAZZ AK980 PRO";
export const SUPPORTED_MODEL_ID = "ajazz-ak980-pro";


/** The project's documentation site (site/, published from main). */
export const DOCS_URL = "https://cebersaban44-rgb.github.io/keymotion/";

/** Each interface language's folder on the documentation site (English is the root). */
const DOCS_FOLDER: Record<Locale, string> = { en: "", tr: "tr/", ru: "ru/", "zh-CN": "zh-cn/" };

/** A page of the documentation site in the interface language ("" is the home page). */
export const docsPage = (path: string, locale: Locale) => `${DOCS_URL}${DOCS_FOLDER[locale]}${path}`;

/**
 * The limits of a keyboard of SONiX's "04 xx" family (the backend's
 * driver.rs `family::limits`): the stand-in keyboard's, and the browser
 * preview's.
 */
export const FF13_LIMITS: KeyboardLimits = {
  brightness: { min: 0, max: 5 },
  speed: { min: 0, max: 5 },
  macroBudget: "ff13",
  screen: { maxFrames: 140, provenFrames: 135, pageMs: 145 },
  // Firmware unknown: "while held" is offered (1.06 hides it, ipc.ts mock).
  keyActions: {
    disabled: true,
    holdMacro: true,
    holdMacroBroken: false,
    doubleClick: true,
    toggleMacro: true,
    mouseInMacros: true,
    highFKeys: true,
    media: null,
    shortcuts: true,
    mouse: true,
    fnLayer: true, missingKeys: [],
  },
};

/** What is known about the "04 xx" family, as the backend writes it out
 *  (crates/kb-devices/src/facts.rs). */
export const FF13_FACTS: KeyboardFacts = familyFacts["sonix-ff13"];

/**
 * Stand-in for the supported model while nothing is connected. No channel
 * is open and no feature is usable, so every page that gets it shows its
 * "connect the cable" state and sends nothing; the drawing and the screen
 * library (stored per model) still work.
 */
export const OFFLINE_KEYBOARD: KeyboardInfo = {
  key: "offline",
  modelId: SUPPORTED_MODEL_ID,
  protocol: "sonix-ff13",
  facts: FF13_FACTS,
  recordId: SUPPORTED_MODEL_ID,
  limits: FF13_LIMITS,
  batteryOverUsb: false,
  byChoice: false,
  magnetic: false,
  oneColor: false,
  // All of the family's: a draft isn't forgotten while nothing is connected.
  effects: Array.from({ length: 20 }, (_, id) => id),
  moreEffects: [],
  tellsLight: false,
  modelName: SUPPORTED_MODEL,
  vendor: "AJAZZ",
  layout: "98",
  keyCount: 97,
  hasKnob: true,
  hasSideLight: true,
  screen: { width: 240, height: 135, verified: true },
  connection: "usb",
  product: null,
  firmware: null,
  features: [],
  modes: [],
  hasCommandChannel: false,
  hasDisplayChannel: false,
  stalled: false,
  bleName: null,
  bleAddress: null,
  bleConnected: false,
  battery: null,
  geometry: ak980Geometry as GeometryInfo,
  featureStates: [],
};
