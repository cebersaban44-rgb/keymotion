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
    { title: "diff.keymap.title", body: "diff.keymap", when: lacks("keymap") },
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

/** Its keys could be changed, but only all of them at once, over whatever its
 *  owner has on them. */
export const keysOnlyAsAWhole = (kb: Known) => differencesOf(kb).some((d) => d.body === "diff.keymap");
