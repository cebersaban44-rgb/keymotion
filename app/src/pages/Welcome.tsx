// First run, or no keyboard connected: which keyboards the app supports, how
// to connect it, and what works without it. Shown in place of Genel bakış
// and Bağlantı until a keyboard is found (the app looks every 2 seconds).
// A SONiX or AJAZZ keyboard the app doesn't support yet gets a card on top
// (card A, components/CatchCards.tsx) with "Send details"; one that looks
// like a 2.4 GHz receiver also says to connect the keyboard with its cable. An AK980 PRO
// on an AJAZZ firmware Keymotion doesn't know yet gets its own card: what it
// is, calmly. (Firmware 769, 3.01, and the AK980 V2 PRO are supported in
// beta: such a keyboard opens the app as usual.)

import { ArrowUpRight, BellRing, Images, Keyboard, Timer, type LucideIcon } from "lucide-react";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { useState } from "react";
import { sendUnknownDetails, UnknownKeyboardCard } from "../components/CatchCards";
import { BetaPill } from "../components/KeyboardNotices";
import { ModeSwitch } from "../components/ModeSwitch";
import { modelTitle, useT, type MessageKey } from "../lib/i18n";
import { openLink } from "../lib/ipc";
import { SUPPORTED_MODEL, SUPPORTED_MODEL_ID, SUPPORTED_MODELS, docsPage } from "../lib/offline";
import { dismissCard, useCatch } from "../lib/catchCards";
import { useUnsupported } from "../lib/report";
import { useApp } from "../lib/store";
import { useFocusOnMount } from "../lib/focus";

const STEPS: MessageKey[] = ["welcome.step1", "welcome.step2", "welcome.step3"];

/** An AK980 PRO on an AJAZZ firmware Keymotion doesn't know yet: what it
 *  is, without alarm, and that nothing is sent to it. "Send details"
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
        <button type="button" onClick={() => sendUnknownDetails(k, "firmware", version)} className="btn-primary" data-catch-send>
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

  const tools: { icon: LucideIcon; title: MessageKey; body: MessageKey; open: () => void }[] = [
    { icon: Timer, title: "nav.focus", body: "welcome.focus", open: () => setPage("focus") },
    { icon: BellRing, title: "nav.reminders", body: "welcome.reminders", open: () => setPage("reminders") },
    { icon: Images, title: "welcome.screen", body: "welcome.screen.body", open: () => openScreen("visuals") },
  ];

  return (
    <div className="mx-auto flex max-w-[680px] flex-col gap-7 pt-4" data-welcome>
      <header className="flex flex-col gap-2">
        <img src="/app-icon.svg" alt="" className="h-14 w-14" />
        <h1 className="page-title mt-2">{t("welcome.title")}</h1>
        <p className="page-desc">{t("welcome.desc")}</p>
      </header>

      {unsupported.newFirmware.map(({ keyboard: k, version }) => (
        <NewFirmwareCard key={k.id} k={k} version={version} />
      ))}
      {unsupported.others.map((k) => (
        <UnknownKeyboardCard key={k.id} k={k} />
      ))}

      <section className="card flex flex-wrap gap-x-8 gap-y-5 p-6" aria-labelledby="welcome-connect">
        <div className="flex min-w-[260px] flex-1 flex-col gap-3.5">
          <h2 id="welcome-connect" className="eyebrow">
            {t("welcome.connect")}
          </h2>
          <ol className="flex list-decimal flex-col gap-2 pl-5 text-[14px] text-ink-2">
            {STEPS.map((k) => (
              <li key={k}>{t(k)}</li>
            ))}
          </ol>
          <p className="mt-1 flex items-center gap-2.5 text-[13px] text-ink-3" role="status" data-welcome-searching>
            <span className="h-2 w-2 rounded-full bg-signal motion-safe:animate-pulse" aria-hidden />
            {/* A keyboard is plugged in, but not one Keymotion supports: say so,
                and keep looking for one that is. */}
            {t(unsupported.list.length ? "welcome.searching.other" : "welcome.searching")}
          </p>
        </div>
        <figure className="flex w-[190px] flex-col items-center justify-center gap-2">
          <figcaption className="text-[12px] text-ink-3">{t("welcome.back")}</figcaption>
          <div className="w-[180px]">
            <ModeSwitch value="usb" target />
          </div>
        </figure>
      </section>

      <section className="flex flex-wrap items-center justify-between gap-4 border-t border-line pt-5">
        <div className="flex flex-col gap-0.5">
          <span className="text-[12px] text-ink-3">{t("welcome.supported")}</span>
          {SUPPORTED_MODELS.map((m) => (
            <span key={m.id} className="flex items-center gap-2 text-[15px] font-semibold" data-welcome-model={m.id}>
              {modelTitle(t, m.id, m.name)}
              {m.beta && <BetaPill />}
            </span>
          ))}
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

      <p className="text-[12px] leading-relaxed text-ink-3">{t("welcome.independent", { name: t("app.name") })}</p>
    </div>
  );
}
