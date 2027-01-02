// What a kind of keyboard does otherwise than most, and why: the box on the
// Connection page, and the short line other pages have about lights. By what
// was found in the makers' own programs; where a fact or a feature decides, it
// is asked, so that an entry goes when the keyboard gets the feature.

import type { Feature } from "../bindings/Feature";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyboardProtocol } from "../bindings/KeyboardProtocol";
import type { MessageKey } from "./i18n";

export type Known = Pick<KeyboardInfo, "protocol" | "facts" | "features" | "alertLights">;

/** When the lights that come by themselves show: whenever they come, only
 *  over a live light that is on (and by themselves as its owner chose,
 *  `KeyboardInfo.alertLights`), or never. */
export function briefLights(kb: Pick<Known, "facts" | "alertLights"> | null): "always" | "over" | "none" {
  if (!kb || kb.facts.briefLights) return "always";
  if (kb.alertLights?.state === "on" && kb.alertLights.limit === null) return "always";
  return kb.facts.liveLights ? "over" : "none";
}

/** The same for the light of a program's rule, which its owner can't let come
 *  by itself (device.rs `comes_alone`). */
export const ruleLights = (kb: Pick<Known, "facts"> | null) => briefLights(kb && { facts: kb.facts });

/** A reminder's wave lights the keys if it comes now: the keyboard has live
 *  lights, nothing holds them back, and they come by themselves or a light
 *  they can show over is on. */
export function waveShows(kb: Pick<KeyboardInfo, "facts" | "alertLights" | "featureStates">): boolean {
  const held = kb.featureStates.some((f) => f.id === "reminders" && f.reason !== null);
  return !held && kb.facts.liveLights && (kb.facts.briefLights || !!kb.alertLights?.shows);
}

/** Nothing of a reminder that goes off now would be seen or heard. Without the
 *  keyboard on the cable it comes as a notification, and so it does once the
 *  day's lights are used up (reminders.rs). */
export function showsNowhere(
  kb: Pick<KeyboardInfo, "facts" | "alertLights" | "featureStates" | "connection" | "hasCommandChannel"> | null,
  has: { notify: boolean; sound: boolean; card: boolean },
): boolean {
  if (!kb || kb.connection !== "usb" || !kb.hasCommandChannel || has.notify || has.sound || has.card) return false;
  return kb.alertLights?.state !== "full" && !waveShows(kb);
}

export interface Difference {
  title: MessageKey;
  body: MessageKey;
  /** Only while this holds. */
  when?: (kb: Known) => boolean;
}

const has = (f: Feature) => (kb: Known) => kb.features.includes(f);
const lacks = (f: Feature) => (kb: Known) => !kb.features.includes(f);

const ACTIONS: Difference = { title: "km.cat.actions", body: "diff.actions" };

const DIFFERENCES: Record<KeyboardProtocol, readonly Difference[]> = {
  // The app was made with these two.
  "sonix-ff13": [],
  "ajazz-aa": [],
  "shinetek-ff02": [
    { title: "diff.brief.title", body: "diff.brief", when: (kb) => !kb.facts.briefLights && kb.facts.liveLights },
    { title: "nav.macros", body: "diff.macros.none", when: lacks("macros") },
    { title: "nav.macros", body: "diff.macros.some", when: has("macros") },
    { title: "diff.keys.title", body: "diff.keys" },
    ACTIONS,
    { title: "diff.backup.title", body: "diff.backup.keys" },
  ],
  "shinetek-ff01": [
    { title: "diff.color.title", body: "diff.color" },
    { title: "diff.live.title", body: "diff.live.unknown", when: (kb) => !kb.facts.liveLights },
    { title: "nav.macros", body: "diff.macros.none", when: lacks("macros") },
    { title: "diff.keys.title", body: "diff.keys.only", when: has("keymap") },
    ACTIONS,
    { title: "diff.backup.title", body: "diff.backup.all" },
  ],
  sparklink: [
    { title: "diff.live.title", body: "diff.live.stuck", when: (kb) => !kb.facts.liveLights },
    ACTIONS,
    { title: "diff.macros.title", body: "diff.macros.magnetic", when: has("macros") },
    { title: "diff.travel.title", body: "diff.travel" },
  ],
};

export function differencesOf(kb: Known): readonly Difference[] {
  return DIFFERENCES[kb.protocol].filter((d) => d.when?.(kb) ?? true);
}
