// Why a page's feature does not work on this connection, from the feature
// registry (lib/features.ts `featureState`). Over Bluetooth (no vendor
// channel, Konu 5b.3) there is no lock: a feature whose saved result was
// seen to keep working there says so and how to change it (the cable, or
// 2.4 GHz where the registry offers it there); one that keeps its result
// but wasn't checked there yet says only that it can't be changed; a live
// one says it is not on this connection and to switch to the cable. On the
// other connections the page's own text stands (`fallback`).

import { Bluetooth, Usb } from "lucide-react";
import type { ReactNode } from "react";
import type { FeatureId } from "../bindings/FeatureId";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { isFamily } from "../lib/aaGuideRules";
import { featureInfo, featureState, storesOnKeyboard } from "../lib/features";
import { useT, type MessageKey } from "../lib/i18n";
import { InfoBar } from "./controls";

/** What the keyboard keeps of a feature, in the sentence "… work over
 *  Bluetooth too" (only where the registry says it was seen to). */
const SAVED: Partial<Record<FeatureId, MessageKey>> = {
  "lighting.effect": "bt.saved.lighting",
  "lighting.per-key": "bt.saved.lighting",
  keymap: "bt.saved.keymap",
  macros: "bt.saved.macros",
};

/**
 * `fallback`: the page's note for the other connections (shown when the
 * feature is not there for any reason but Bluetooth's), `liveBody`: a live
 * feature's line under "Not on Bluetooth" (what to do, what still works).
 */
export function ConnectionNote({
  kb,
  feature,
  fallback,
  liveBody,
}: {
  kb: KeyboardInfo;
  feature: FeatureId;
  fallback: ReactNode;
  liveBody?: ReactNode;
}) {
  const t = useT();
  const state = featureState(feature, kb);
  if (state.ok) return null;
  // Not a matter of the cable: the page says it (FamilyNote).
  if (isFamily(kb.modelId) && state.reason === "capability") return null;
  if (kb.connection !== "bluetooth" || state.reason !== "connection") return <>{fallback}</>;
  const saved = SAVED[feature];
  const change = state.works.includes("dongle") ? "bt.change.cableOrDongle" : "bt.change.cable";
  if (storesOnKeyboard(featureInfo(feature))) {
    return (
      <InfoBar icon={<Bluetooth size={20} strokeWidth={1.6} />} title={t("bt.saved.title")} data="bt-saved">
        {state.stored && saved ? `${t(saved)} ` : ""}
        {t(change)}
      </InfoBar>
    );
  }
  return (
    <InfoBar tone="warn" icon={<Usb size={20} strokeWidth={1.6} />} title={t("bt.notHere")} data="bt-not-here">
      {liveBody ?? t("bt.live.body")}
    </InfoBar>
  );
}
