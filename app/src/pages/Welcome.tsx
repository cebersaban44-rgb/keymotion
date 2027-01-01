// First run, or no keyboard connected: how to connect it, and what works
// without it. Shown in place of Genel bakış and Bağlantı until a keyboard is
// found (the app looks every 2 seconds). The steps to the cable
// (components/ConnectGuide.tsx) are for a 2.4 GHz receiver on its own, a
// keyboard over Bluetooth, or nothing seen yet; once a keyboard Keymotion
// doesn't know is on the cable they make room for its card with "Send
// details" (card A, components/CatchCards.tsx), and a receiver beside it is
// one line. An AK980 PRO on an AJAZZ firmware Keymotion doesn't know yet
// gets its own card: what it is, calmly. (Firmware 769, 3.01, and the AK980 V2 PRO open the app as
// usual; the test guide turns their features on.)

import { ArrowUpRight, BellRing, Images, Keyboard, Timer, Usb, type LucideIcon } from "lucide-react";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { useState } from "react";
import { sendUnknownDetails, UnknownKeyboardCard } from "../components/CatchCards";
import { CableCard, FirstKeyboardCard } from "../components/ConnectGuide";
import { modelTitle, useT, type MessageKey } from "../lib/i18n";
import { openLink } from "../lib/ipc";
import { SUPPORTED_MODEL, SUPPORTED_MODEL_ID, docsPage } from "../lib/offline";
import { dismissCard, useCatch } from "../lib/catchCards";
import { connectView } from "../lib/connectRules";
import { useUnsupported } from "../lib/report";
import { useApp } from "../lib/store";
import { useFocusOnMount } from "../lib/focus";

/** An AK980 PRO on an AJAZZ firmware Keymotion doesn't know yet: what it
 *  is, without alarm, and that nothing is sent to it. "Send keyboard details"
 *  sends its details, which help add it. */
function NewFirmwareCard({ k, version }: { k: UnsupportedKeyboard; version: string | null }) {
  const t = useT();
  const away = useCatch((s) => s.dismissed.includes(k.fingerprint));
  // "Not now" was answered; the line takes focus from the button that went away.
  const [after, setAfter] = useState(false);
  const focusLine = useFocusOnMount<HTMLParagraphElement>();
  if (after) {
    return (
      <p ref={focusLine} tabIndex={-1} className="text-[12.5px] text-ink-2 outline-none" role="status" data-catch-after={k.id}>
        {t("trial.card.closed")}
      </p>
    );
  }
  if (away) return null;
  return (
    <section className="card flex flex-col gap-4 p-5" data-unsupported={k.id} data-new-firmware>
      <div className="flex items-start gap-5">
        <span className="grid h-10 w-10 shrink-0 place-items-center rounded-lg bg-surface-2 text-ink-2">
          <Keyboard size={19} aria-hidden />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="text-[12px] text-ink-3">{modelTitle(t, SUPPORTED_MODEL_ID, SUPPORTED_MODEL)}</span>
          <span className="text-[15px] font-semibold">{t("newfw.title")}</span>
          <p className="text-[13px] text-ink-2">{version ? t("newfw.body", { version }) : t("newfw.body.unknown")}</p>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2 pl-15">
        <button type="button" onClick={() => void sendUnknownDetails(k, "firmware", version)} className="btn-primary" data-catch-send>
          {t("catch.send")}
        </button>
        <button
          type="button"
          className="btn-subtle"
          onClick={() => {
            dismissCard(k.fingerprint);
            setAfter(true);
          }}
          data-catch-later
        >
          {t("guide.invite.later")}
        </button>
      </div>
    </section>
  );
}

export function Welcome() {
  const t = useT();
  const setPage = useApp((s) => s.setPage);
  const locale = useApp((s) => s.locale);
  const openScreen = useApp((s) => s.openScreen);
  const unsupported = useUnsupported();
  const view = connectView(unsupported.others, unsupported.list.length > unsupported.others.length);
  // First run: which brands it is for.
  const first = view.steps === null;

  const tools: { icon: LucideIcon; title: MessageKey; body: MessageKey; open: () => void }[] = [
    { icon: Timer, title: "nav.focus", body: "welcome.focus", open: () => setPage("focus") },
    { icon: BellRing, title: "nav.reminders", body: "welcome.reminders", open: () => setPage("reminders") },
    { icon: Images, title: "welcome.screen", body: "welcome.screen.body", open: () => openScreen("visuals") },
  ];

  return (
    <div className="mx-auto flex max-w-[680px] flex-col gap-7 pt-4" data-welcome>
      <header className="flex flex-col gap-2">
        <h1 className="page-title">{t("welcome.title")}</h1>
        <p className="page-desc !mt-0">{t("welcome.desc")}</p>
      </header>

      {unsupported.newFirmware.map(({ keyboard: k, version }) => (
        <NewFirmwareCard key={k.id} k={k} version={version} />
      ))}
      {view.keyboards.map((k) => (
        <UnknownKeyboardCard key={k.id} k={k} />
      ))}
      {view.steps && <CableCard key={view.steps.device.id} kind={view.steps.kind} device={view.steps.device} />}
      {first && <FirstKeyboardCard />}
      {view.receiverToo && (
        <p className="-mt-4 flex items-center gap-2.5 px-1 text-[13px] text-ink-2" data-receiver-too>
          <Usb size={16} strokeWidth={1.6} className="shrink-0" aria-hidden />
          {t("connect.receiver.too")}
        </p>
      )}

      <section className="flex flex-col gap-3" aria-labelledby="welcome-without">
        <h2 id="welcome-without" className="eyebrow">
          {t("welcome.without")}
        </h2>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
          {tools.map(({ icon: Icon, title, body, open }) => (
            <button
              key={title}
              type="button"
              onClick={open}
              className="flex flex-col gap-1 rounded-lg border border-line px-4 py-3.5 text-left transition-colors hover:bg-surface"
            >
              <span className="flex items-center gap-2 text-[14px] font-semibold">
                <Icon size={15} className="text-signal" aria-hidden />
                {t(title)}
              </span>
              <span className="text-[13px] text-ink-3">{t(body)}</span>
            </button>
          ))}
        </div>
      </section>

      {first && (
        <section className="flex flex-wrap items-center justify-between gap-4 border-t border-line pt-5">
          <div className="flex flex-col gap-0.5">
            <span className="text-[12px] text-ink-3">{t("welcome.supported")}</span>
            {/* The brands of the platform, not a list of models: plug a
                keyboard in and Keymotion says what it does with it. */}
            <span className="text-[15px] font-semibold" data-welcome-brands>
              {t("welcome.brands")}
            </span>
          </div>
          <button
            type="button"
            onClick={() => openLink(docsPage("help/keyboards/", locale)).catch(console.error)}
            className="flex items-center gap-1 rounded-md text-[13px] text-signal hover:underline"
            data-welcome-other
          >
            {t("welcome.other")}
            <ArrowUpRight size={14} aria-hidden />
          </button>
        </section>
      )}

      <p className="text-[12px] leading-relaxed text-ink-3">{t("welcome.independent", { name: t("app.name") })}</p>
    </div>
  );
}
