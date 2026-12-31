// A known keyboard and its cable: "Keyboard found" once it comes onto the
// cable while the page asked for it, and the same steps
// (ConnectGuide.tsx) for one that is on the receiver or Bluetooth.

import { X } from "lucide-react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { closeFound, useConnect } from "../lib/connect";
import { modelTitle, useT } from "../lib/i18n";
import { useReport } from "../lib/report";
import { ConnectGuide } from "./ConnectGuide";
import { InfoBar } from "./controls";

/** One line at the top of its page, until it is closed or the page is left. */
export function KeyboardFound({ kb, className = "" }: { kb: KeyboardInfo; className?: string }) {
  const t = useT();
  const found = useConnect((s) => s.found === kb.key);
  if (!found) return null;
  return (
    <InfoBar
      tone="ok"
      live
      data="keyboard-found"
      className={`cn-found ${className}`}
      title={t("connect.found", { model: modelTitle(t, kb.modelId, kb.modelName) })}
      actions={
        <button type="button" onClick={closeFound} aria-label={t("report.close")} className="flex h-8 w-8 items-center justify-center rounded-md text-ink-3 hover:bg-surface-2 hover:text-ink" data-found-close>
          <X size={15} aria-hidden />
        </button>
      }
    />
  );
}

const STEPS_ID = "cable-steps";

export function StepsToggle({ open, onToggle }: { open: boolean; onToggle: () => void }) {
  const t = useT();
  return (
    <button type="button" className="btn-secondary" aria-expanded={open} aria-controls={open ? STEPS_ID : undefined} onClick={onToggle} data-cable-steps>
      {t("locked.steps")}
    </button>
  );
}

/** The steps for a keyboard Keymotion knows by its receiver or Bluetooth. */
export function KnownKeyboardSteps({ kb }: { kb: KeyboardInfo }) {
  // Its name is known: an ordinary report, with the app's details.
  const send = () =>
    useReport.getState().openReport({
      kind: "bug",
      title: "[Problem] The keyboard doesn't show up over the USB cable",
      context: `${kb.modelName} is connected over ${kb.connection}; its cable was connected and the keyboard did not show up over USB.`,
      model: kb.modelName,
    });
  return (
    <div id={STEPS_ID} className="card mt-2 max-w-[680px]">
      <ConnectGuide data="known" from={kb.connection === "usb" ? null : kb.connection} onSend={send} />
    </div>
  );
}
