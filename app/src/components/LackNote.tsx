// What a keyboard on the cable does not have, said on the page that is about
// it: one without lights has none to choose, and one without a screen
// Keymotion can use has nothing to show pictures on. Also what stays as it is
// on magnetic switches, and the
// keyboard that waits beside one Keymotion was tried on: writes go to one
// keyboard at a time (kb-core detect.rs `waiting`).

import { Keyboard, LightbulbOff, Magnet, MonitorOff } from "lucide-react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { keysOnlyAsAWhole } from "../lib/differences";
import { modelTitle, useT } from "../lib/i18n";
import { useUnsupported } from "../lib/report";
import { InfoBar } from "./controls";

export function LackNote({ kb, missing }: { kb: KeyboardInfo; missing: "keys" | "lights" | "screen" }) {
  const t = useT();
  const Icon = missing === "screen" ? MonitorOff : missing === "lights" ? LightbulbOff : Keyboard;
  return (
    <InfoBar icon={<Icon size={20} strokeWidth={1.6} />} title={t(`lack.${missing}.title`)} data={`lacks-${missing}`}>
      {t(missing === "keys" && keysOnlyAsAWhole(kb) ? "lack.keys.whole" : `lack.${missing}.body`, { model: modelTitle(t, kb.modelId, kb.modelName) })}
    </InfoBar>
  );
}

/** On the key mapping page of a keyboard with magnetic switches. */
export function MagneticNote({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  if (!kb.magnetic) return null;
  return (
    <InfoBar icon={<Magnet size={20} strokeWidth={1.6} />} title={t("km.magnetic.title")} data="magnetic">
      {t("km.magnetic.body")}
    </InfoBar>
  );
}

/** On the Fn layer of a keyboard that doesn't report which of its Fn
 *  shortcuts are its own (`AaStatus.fnLayerClosed`,
 *  `KeyActionSupport.fnLayer`). */
export function FnLayerNote() {
  const t = useT();
  return (
    <InfoBar icon={<Keyboard size={20} strokeWidth={1.6} />} title={t("km.fnClosed.title")} data="fn-layer-closed">
      {t("km.fnClosed.body")}
    </InfoBar>
  );
}

/** On the macros page of a keyboard that holds one where no macro belongs
 *  (`AaStatus.macrosClosed`). */
export function MacrosNote() {
  const t = useT();
  return (
    <InfoBar icon={<Keyboard size={20} strokeWidth={1.6} />} title={t("mc.closed.title")} data="macros-closed">
      {t("mc.closed.body")}
    </InfoBar>
  );
}

export function WaitingNote({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const waiting = useUnsupported().list.find((u) => u.waiting)?.waiting;
  if (!waiting || kb.connection === "bluetooth") return null;
  return (
    <InfoBar icon={<Keyboard size={20} strokeWidth={1.6} />} title={t("wait.title", { waiting })} data="waiting">
      {t(kb.connection === "usb" ? "wait.body" : "wait.body.radio", { model: modelTitle(t, kb.modelId, kb.modelName) })}
    </InfoBar>
  );
}
