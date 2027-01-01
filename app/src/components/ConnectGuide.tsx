// The way to the cable, the same everywhere a keyboard is missing from it: a
// 2.4 GHz receiver on its own, a keyboard over Bluetooth, nothing at all
// (pages/Welcome.tsx), and a keyboard Keymotion knows that is not on its
// cable (pages/Overview.tsx). Two steps with pictures and a line that says
// Keymotion is watching; nothing has to be pressed. "I connected it, nothing
// changed" leads to the three likely reasons: Keymotion sees none of them,
// so it asks about them all. Only then come the details to send.

import { Bluetooth, Cable, Usb } from "lucide-react";
import { useReducedMotion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Connection } from "../bindings/Connection";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { dismissCard, useCatch } from "../lib/catchCards";
import { useAsking } from "../lib/connect";
import { beat, BEAT_MS, REST } from "../lib/connectRules";
import { useT, type MessageKey } from "../lib/i18n";
import { useReport } from "../lib/report";
import { useApp } from "../lib/store";
import { sendUnknownDetails } from "./CatchCards";
import { CablePicture, SwitchPicture, TRY_PICTURES } from "./ConnectPictures";

type Wireless = Exclude<Connection, "usb">;
const AFTER: Record<Wireless, MessageKey> = { dongle: "connect.after", bluetooth: "connect.after.bluetooth" };

const TRIES: MessageKey[] = ["connect.try.switch", "connect.try.cable", "connect.try.port"];

function Num({ n }: { n: number }) {
  return (
    <span className="cn-num num" aria-hidden>
      {n}
    </span>
  );
}

/** The two steps. The pictures play a few rounds while the window is on
 *  screen and rest on the finished picture. */
function Steps({ from }: { from: Wireless | null }) {
  const t = useT();
  const still = useReducedMotion();
  const shown = useApp((s) => s.windowShown);
  const [at, setAt] = useState(0);
  const playing = !still && shown && at < REST;
  useEffect(() => {
    if (!playing) return;
    const id = window.setTimeout(() => setAt((n) => n + 1), BEAT_MS);
    return () => window.clearTimeout(id);
  }, [playing, at]);
  const now = beat(still ? REST : at);
  return (
    <>
      <ol className="cn-steps" data-frame={now.frame}>
        <li data-now={now.step === 1 || undefined}>
          <div className="cn-pic">
            <CablePicture receiver={from === "dongle"} />
          </div>
          <div className="cn-text">
            <Num n={1} />
            <span>{t("connect.step.cable")}</span>
          </div>
        </li>
        <li data-now={now.step === 2 || undefined}>
          <div className="cn-pic">
            <SwitchPicture />
          </div>
          <div className="cn-text">
            <Num n={2} />
            <span>{t("connect.step.switch")}</span>
          </div>
        </li>
      </ol>
      {/* The cable isn't for good: a switch left on USB keeps the keyboard
          from working wirelessly. */}
      {from && <p className="mt-4 text-[12px] leading-4 text-pretty text-ink-2">{t(AFTER[from])}</p>}
    </>
  );
}

function Tries() {
  const t = useT();
  return (
    <ol className="cn-tries">
      {TRIES.map((text, i) => {
        const Picture = TRY_PICTURES[i]!;
        return (
          <li key={text}>
            <div className="cn-pic">
              <Picture />
            </div>
            <div className="cn-text">
              <Num n={i + 1} />
              <span>{t(text)}</span>
            </div>
          </li>
        );
      })}
    </ol>
  );
}

/**
 * `title` and `why` stand over the steps; without a title (inside another
 * box that has one) only the steps show. `from`: how the keyboard was used
 * until now, and will be again once the cable is out. `onSend`: "Still nothing, send
 * details". `onLater`: "Not now", where the card can be put away.
 */
export function ConnectGuide({
  icon = null,
  over,
  title,
  why,
  from = null,
  onSend,
  onLater,
  data,
}: {
  icon?: ReactNode;
  over?: string | null;
  title?: string;
  why?: string;
  from?: Wireless | null;
  onSend: () => void;
  onLater?: () => void;
  data: string;
}) {
  const t = useT();
  useAsking();
  const [stuck, setStuck] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  // The buttons of the other part went away: focus goes to where to read on,
  // and back to the button it came from.
  const turned = useRef(false);
  useEffect(() => {
    if (!turned.current) return;
    (stuck ? heading.current : button.current)?.focus();
  }, [stuck]);
  const turn = (to: boolean) => {
    turned.current = true;
    setStuck(to);
  };
  const head = stuck ? t("connect.stuck.title") : title;
  return (
    <section className="cn" data-from={from ?? undefined} data-connect={data} data-connect-part={stuck ? "stuck" : "steps"} aria-labelledby={head ? `connect-${data}` : undefined}>
      {head && (
        <div className="flex gap-[15px]">
          <span className="cn-icon" aria-hidden>
            {stuck ? <Cable size={20} strokeWidth={1.7} /> : icon}
          </span>
          <div className="flex min-w-0 flex-col justify-center">
            {!stuck && over && <span className="text-[12px] leading-4 text-ink-3">{over}</span>}
            <h2 id={`connect-${data}`} ref={heading} tabIndex={-1} className="cn-title">
              {head}
            </h2>
            {!stuck && why && <p className="mt-1 text-[13px] leading-[19px] text-pretty text-ink-2">{why}</p>}
          </div>
        </div>
      )}
      {stuck ? <Tries /> : <Steps from={from} />}
      <div className="cn-foot">
        <p className="flex items-center gap-[11px] text-[13.5px] text-ink-2" role="status" data-connect-waiting>
          <span className="cn-dot" aria-hidden />
          {t("connect.waiting")}
        </p>
        <div className="flex flex-wrap gap-2">
          {stuck ? (
            <>
              <button type="button" className="btn-secondary" onClick={onSend} data-catch-send>
                {t("connect.send")}
              </button>
              <button type="button" className="btn-subtle" onClick={() => turn(false)} data-connect-back>
                {t("connect.back")}
              </button>
            </>
          ) : (
            <>
              <button ref={button} type="button" className="btn-secondary" onClick={() => turn(true)} data-connect-stuck>
                {t("connect.stuck")}
              </button>
              {onLater && (
                <button type="button" className="btn-subtle" onClick={onLater} data-catch-later>
                  {t("guide.invite.later")}
                </button>
              )}
            </>
          )}
        </div>
      </div>
    </section>
  );
}

/** The card of a 2.4 GHz receiver whose keyboard isn't on the cable, or of a
 *  keyboard Keymotion only sees over Bluetooth. */
export function CableCard({ kind, device: k }: { kind: "receiver" | "bluetooth"; device: UnsupportedKeyboard }) {
  const t = useT();
  const away = useCatch((s) => s.dismissed.includes(k.fingerprint));
  // "Not now" was answered just now: the line takes focus from the button
  // that went away.
  const [closed, setClosed] = useState(false);
  const line = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (closed) line.current?.focus();
  }, [closed]);
  if (away) {
    return (
      <p ref={line} tabIndex={-1} className="text-[13px] text-ink-2 outline-none" role="status" data-catch-after={k.id}>
        {t("trial.card.closed")}
      </p>
    );
  }
  const later = () => {
    dismissCard(k.fingerprint);
    setClosed(true);
  };
  return (
    <div className="card" data-unsupported={k.id} data-catch-card={kind}>
      {kind === "bluetooth" ? (
        <ConnectGuide
          data={kind}
          from="bluetooth"
          icon={<Bluetooth size={20} strokeWidth={1.7} />}
          over={k.name}
          title={t("catch.bt.title")}
          why={t("catch.bt.body")}
          onSend={() => void sendUnknownDetails(k)}
          onLater={later}
        />
      ) : (
        <ConnectGuide
          data={kind}
          from="dongle"
          icon={<Usb size={20} strokeWidth={1.7} />}
          title={k.receiverOf ? t("connect.receiver.titleOf", { model: k.receiverOf }) : t("connect.receiver.title")}
          why={t("connect.receiver.why")}
          onSend={() => void sendUnknownDetails(k)}
          onLater={later}
        />
      )}
    </div>
  );
}

/** Nothing seen yet: the same steps for the first keyboard. */
export function FirstKeyboardCard() {
  const t = useT();
  // Nothing to describe: the report asks which keyboard it is, and takes
  // what Keymotion sees on this computer.
  const send = () => useReport.getState().openReport({ kind: "keyboard", title: "", askModel: true });
  return (
    <div className="card">
      <ConnectGuide data="nothing" icon={<Usb size={20} strokeWidth={1.7} />} title={t("welcome.connect")} onSend={send} />
    </div>
  );
}
