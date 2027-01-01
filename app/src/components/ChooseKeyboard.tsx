// "Which keyboard is yours?" in three steps: pick the drawing, press the
// keys that tell it from the others, done (lib/choose.ts). Every step can be
// left, and nothing is written to the keyboard.

import { ArrowLeft, CircleCheck, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { KeyboardChoice } from "../bindings/KeyboardChoice";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { CAPS, closeChoose, onNumpad, openChoose, pressed, RIGHT_CTRL, useChoose, WINDOW_KEYS } from "../lib/choose";
import { useHoldPage, useReturnFocus } from "../lib/focus";
import { hidFromCode } from "../lib/hidCodes";
import { useT, type MessageKey, type Translate } from "../lib/i18n";
import { chooseKeyboard } from "../lib/ipc";
import { sendUnknownDetails } from "./CatchCards";
import { KeyboardView } from "./KeyboardView";

/** What a card says about the choices it offers. */
export const chooseLine = (t: Translate, count: number) => (count > 1 ? t("choose.card", { count }) : t("choose.cardSingle"));

/** Opens the window, on every card of a keyboard with choices. */
export function ChooseButton({ k, primary }: { k: UnsupportedKeyboard | null; primary?: boolean }) {
  const t = useT();
  if (!k?.choices.length) return null;
  return (
    <button type="button" className={primary ? "btn-primary" : "btn-secondary"} onClick={() => openChoose(k)} data-choose-open>
      {t("choose.button")}
    </button>
  );
}

export function ChooseKeyboardDialog() {
  const asked = useChoose((s) => s.asked);
  useHoldPage(!!asked);
  useReturnFocus(!!asked);
  return createPortal(<AnimatePresence>{asked && <Choose key={asked.id} k={asked} />}</AnimatePresence>, document.body);
}

type Step = "pick" | "press" | "done";
const STEPS: [Step, MessageKey][] = [
  ["pick", "choose.step.pick"],
  ["press", "choose.step.press"],
  ["done", "choose.step.done"],
];
/** The light of a pressed key in the drawing. */
const LIT = "#ff914d";

function Choose({ k }: { k: UnsupportedKeyboard }) {
  const t = useT();
  const [step, setStep] = useState<Step>("pick");
  const [choice, setChoice] = useState<KeyboardChoice | null>(null);
  const title = useRef<HTMLHeadingElement>(null);
  // Each step starts at its title, for the keyboard and a screen reader.
  useEffect(() => title.current?.focus(), [step]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      closeChoose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const heading =
    step === "done"
      ? t("choose.done", { model: choice?.name ?? "" })
      : step === "press"
        ? (choice?.name ?? "")
        : t(k.choices.length > 1 ? "choose.title" : "choose.titleSingle");

  return (
    <motion.div
      className="dlg-smoke fixed inset-0 z-50 flex items-center justify-center p-6"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.15 }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="choose-title"
        className="dlg flex max-h-full w-full max-w-[820px] flex-col gap-4 p-6"
        data-choose={step}
      >
        <div className="flex items-center justify-between gap-4">
          <ol className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[12px]">
            {STEPS.map(([id, label], i) => (
              <li key={id} aria-current={id === step ? "step" : undefined} className={id === step ? "font-semibold text-ink" : "text-ink-3"}>
                {i + 1}. {t(label)}
              </li>
            ))}
          </ol>
          {step !== "done" && (
            <button type="button" className="btn-subtle btn-sm" onClick={closeChoose} data-choose-cancel>
              <X size={14} aria-hidden /> {t("choose.cancel")}
            </button>
          )}
        </div>
        <h2 id="choose-title" ref={title} tabIndex={-1} className="subtitle flex items-center gap-2 !outline-none">
          {step === "done" && <CircleCheck size={20} className="text-ok" aria-hidden />}
          {heading}
        </h2>
        {step === "pick" && <Pick k={k} choice={choice} setChoice={setChoice} next={() => setStep("press")} />}
        {step === "press" && choice && <Press k={k} choice={choice} back={() => setStep("pick")} done={() => setStep("done")} />}
        {step === "done" && choice && (
          <>
            <p className="text-[13px] leading-relaxed text-ink-2">{t("choose.done.body")}</p>
            <Drawing choice={choice} lit={null} />
            <div className="flex justify-end">
              <button type="button" className="btn-primary" onClick={closeChoose} data-choose-close>
                {t("choose.close")}
              </button>
            </div>
          </>
        )}
      </div>
    </motion.div>
  );
}

/** The keyboard as its maker's driver describes it, with `lit` keys. */
function Drawing({ choice, lit, beside }: { choice: KeyboardChoice; lit: Set<number> | null; beside?: number }) {
  const t = useT();
  const colors = useMemo(() => {
    if (!lit) return undefined;
    return Object.fromEntries(choice.geometry.keys.filter((k) => lit.has(k.hid)).map((k) => [k.led, LIT]));
  }, [choice, lit]);
  return (
    <KeyboardView
      geometry={choice.geometry}
      connection="usb"
      colors={colors}
      look={lit ? "lights" : "plain"}
      compact
      beside={beside}
      label={t("choose.drawing", { model: choice.name, count: choice.keyCount })}
    />
  );
}

function Pick({
  k,
  choice,
  setChoice,
  next,
}: {
  k: UnsupportedKeyboard;
  choice: KeyboardChoice | null;
  setChoice: (c: KeyboardChoice) => void;
  next: () => void;
}) {
  const t = useT();
  const [missing, setMissing] = useState(false);
  const one = k.choices.length === 1;
  // One key size for all of them: a smaller keyboard looks smaller.
  const widest = Math.max(...k.choices.map((c) => c.geometry.width));
  return (
    <>
      <p className="text-[13px] leading-relaxed text-ink-2">
        {k.name ? t("choose.says", { name: k.name }) : t("choose.saysNothing")} {t(one ? "choose.lookSingle" : "choose.look")}
      </p>
      <div className="-mx-1 min-h-0 overflow-y-auto px-1 py-1">
        <div className={`grid gap-3 ${one ? "" : "min-[760px]:grid-cols-2"}`} role="radiogroup" aria-labelledby="choose-title">
          {k.choices.map((c) => {
            const on = choice?.modelId === c.modelId;
            const about = [
              t("choose.keys", { count: c.keyCount }),
              c.screen ? t("choose.screen", { width: c.screen.width, height: c.screen.height }) : t("choose.noScreen"),
              ...(c.magnetic ? [t("choose.magnetic")] : []),
            ].join(" · ");
            return (
              <label
                key={c.modelId}
                className={`flex cursor-pointer flex-col gap-3 rounded-xl border p-4 focus-within:outline-2 focus-within:outline-signal ${on ? "border-signal bg-signal/10" : "border-line hover:bg-surface-2"}`}
                data-choose-option={c.modelId}
              >
                <span className="flex items-center gap-2.5">
                  <input
                    type="radio"
                    name="choose-keyboard"
                    className="accent-signal"
                    checked={on}
                    onChange={() => {
                      setChoice(c);
                      setMissing(false);
                    }}
                  />
                  <span className="flex min-w-0 flex-col">
                    <span className="text-[14px] font-semibold">{c.name}</span>
                    <span className="num text-[12px] text-ink-3">{about}</span>
                  </span>
                </span>
                <Drawing choice={c} lit={null} beside={widest} />
              </label>
            );
          })}
        </div>
      </div>
      <p className="min-h-[18px] text-[12.5px] text-warn" role="status">
        {missing && t("choose.pickFirst")}
      </p>
      <div className="flex flex-wrap justify-end gap-2">
        <button
          type="button"
          className="btn-secondary"
          onClick={() => {
            closeChoose();
            void sendUnknownDetails(k);
          }}
          data-choose-none
        >
          {t(one ? "choose.noneSingle" : "choose.none")}
        </button>
        <button type="button" className="btn-primary" onClick={() => (choice ? next() : setMissing(true))} data-choose-next>
          {t("choose.next")}
        </button>
      </div>
    </>
  );
}

function Press({ k, choice, back, done }: { k: UnsupportedKeyboard; choice: KeyboardChoice; back: () => void; done: () => void }) {
  const t = useT();
  const [at, setAt] = useState(0);
  const [lit, setLit] = useState<Set<number>>(new Set());
  // The keys asked for that were pressed, and those that did not light.
  const [seen, setSeen] = useState(0);
  const [unlit, setUnlit] = useState(0);
  // The user has a key this keyboard doesn't: theirs is another one.
  const [other, setOther] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const asked = choice.ask[at];
  // After its own keys, the ones it doesn't have: a bigger keyboard has all
  // of its keys too.
  const lacked = asked === undefined ? choice.lacks[at - choice.ask.length] : undefined;
  const over = other || (asked === undefined && lacked === undefined);
  const fits = !other && seen > 0 && unlit < 2;

  useEffect(() => {
    if (asked === undefined) return;
    const onKey = (e: KeyboardEvent) => {
      if (WINDOW_KEYS.has(e.code)) return;
      // Not the app's or the window's shortcut now: a key of the drawing.
      e.preventDefault();
      e.stopPropagation();
      const hid = hidFromCode(e.code);
      if (hid === undefined || e.repeat) return;
      const how = pressed(choice, asked, hid);
      setNote(how === "absent" ? t("choose.press.absent") : null);
      if (how === "absent") return;
      setLit((l) => new Set(l).add(hid));
      if (how === "asked") {
        setSeen((n) => n + 1);
        setAt((n) => n + 1);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [choice, asked, t]);

  const name = (hid: number) => {
    const key = choice.geometry.keys.find((g) => g.hid === hid)?.label ?? CAPS[hid] ?? "";
    return onNumpad(hid) ? t("choose.key.numpad", { key }) : hid === RIGHT_CTRL ? t("choose.key.right", { key }) : key;
  };
  const confirm = async () => {
    setSaving(true);
    try {
      await chooseKeyboard(k.id, choice.modelId);
      done();
    } catch (e) {
      console.error("keyboard not picked", e);
      setNote(t("choose.failed"));
      setSaving(false);
    }
  };

  const [head, body] = other
    ? [t("choose.other"), t("choose.other.body")]
    : asked !== undefined
      ? [t("choose.press", { key: name(asked) }), t("choose.press.body", { n: at + 1, total: choice.ask.length })]
      : lacked !== undefined
        ? [t("choose.have", { key: name(lacked) }), t("choose.have.body")]
        : fits
          ? [t("choose.fits"), t("choose.fits.body")]
          : [t("choose.unsure"), t("choose.unsure.body")];

  return (
    <>
      <div role="status" className="flex flex-col gap-1">
        <p className="text-[15px] font-semibold" data-choose-ask={other ? "other" : (asked ?? lacked ?? "over")}>
          {head}
        </p>
        <p className="text-[13px] leading-relaxed text-ink-2">{note ?? body}</p>
      </div>
      <Drawing choice={choice} lit={lit} />
      <div className="flex flex-wrap justify-end gap-2">
        <button type="button" className="btn-subtle mr-auto" onClick={back} data-choose-back>
          <ArrowLeft size={14} aria-hidden /> {t("choose.back")}
        </button>
        {over ? (
          fits && (
            <button type="button" className="btn-primary" disabled={saving} onClick={() => void confirm()} data-choose-confirm>
              {t("choose.confirm")}
            </button>
          )
        ) : lacked !== undefined ? (
          <>
            <button type="button" className="btn-secondary" onClick={() => setOther(true)} data-choose-have-yes>
              {t("choose.have.yes")}
            </button>
            <button type="button" className="btn-secondary" onClick={() => setAt((n) => n + 1)} data-choose-have-no>
              {t("choose.have.no")}
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className="btn-subtle"
              onClick={() => {
                setNote(null);
                setUnlit((n) => n + 1);
                setAt((n) => n + 1);
              }}
              data-choose-notlit
            >
              {t("choose.notLit")}
            </button>
            <button type="button" className="btn-secondary" onClick={back} data-choose-missing>
              {t("choose.missing")}
            </button>
          </>
        )}
      </div>
    </>
  );
}
