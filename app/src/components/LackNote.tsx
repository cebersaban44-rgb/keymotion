// What a keyboard on the cable does not have, said on the page that is about
// it: one without lights has none to choose, one whose keys can't show live
// lights shows none of theirs, and one without a screen Keymotion can use has
// nothing to show pictures on. Also what stays as it is
// on magnetic switches, and the
// keyboard that waits beside one Keymotion was tried on: writes go to one
// keyboard at a time (kb-core detect.rs `waiting`).

import { Keyboard, LightbulbOff, Magnet, MonitorOff } from "lucide-react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { modelTitle, useT } from "../lib/i18n";
import { useUnsupported } from "../lib/report";
import { useApp } from "../lib/store";
import { InfoBar } from "./controls";

export function LackNote({ kb, missing }: { kb: KeyboardInfo; missing: "keys" | "macros" | "lights" | "live" | "screen" }) {
  const t = useT();
  const setPage = useApp((s) => s.setPage);
  const Icon = missing === "screen" ? MonitorOff : missing === "lights" || missing === "live" ? LightbulbOff : Keyboard;
  return (
    <InfoBar
      icon={<Icon size={20} strokeWidth={1.6} />}
      title={t(`lack.${missing}.title`)}
      data={`lacks-${missing}`}
      actions={
        // Where it says why, or where the keys are changed.
        missing === "live" || missing === "macros" ? (
          <button type="button" className="btn-secondary" onClick={() => setPage(missing === "live" ? "connection" : "keymap")} data-lacks-go>
            {t(missing === "live" ? "brief.why" : "nav.keymap")}
          </button>
        ) : undefined
      }
    >
      {t(`lack.${missing}.body`, { model: modelTitle(t, kb.modelId, kb.modelName) })}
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
