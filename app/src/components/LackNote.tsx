// What a keyboard on the cable does not have, said on the page that is about
// it: a keyboard with magnetic switches keeps its keys as they are, and one
// without a screen Keymotion can use has nothing to show pictures on. Also the
// keyboard that waits beside one Keymotion was tried on: writes go to one
// keyboard at a time (kb-core detect.rs `waiting`).

import { Keyboard, Magnet, MonitorOff } from "lucide-react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { modelTitle, useT } from "../lib/i18n";
import { useUnsupported } from "../lib/report";
import { InfoBar } from "./controls";

export function LackNote({ kb, missing }: { kb: KeyboardInfo; missing: "keys" | "screen" }) {
  const t = useT();
  const Icon = missing === "keys" ? Magnet : MonitorOff;
  return (
    <InfoBar icon={<Icon size={20} strokeWidth={1.6} />} title={t(`lack.${missing}.title`)} data={`lacks-${missing}`}>
      {t(`lack.${missing}.body`, { model: modelTitle(t, kb.modelId, kb.modelName) })}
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
