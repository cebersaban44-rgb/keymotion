// Klavye ayarları: the keyboard's own settings page (`04 17` in the "04 xx"
// family): sleep time, key response level and the Windows key / Alt+F4 /
// Alt+Tab locks. Stored on the keyboard, so they hold with Keymotion closed
// (on the cable, K4; over 2.4 GHz and Bluetooth still to be checked, Konu
// 5b.6). The keyboard cannot report them: the card
// shows what this computer last wrote for this keyboard (the maker's
// defaults, said so, only when it never wrote them), and every
// change writes the whole page at once, as Windows Settings saves a switch
// the moment it moves. The keyboard confirms the page by its byte sum.
// Which sleep times there are, if any, is the keyboard's own (its maker's
// program: `KeyboardInfo.settings`). On a keyboard whose owner hasn't tried
// them the card is locked and leads to the test guide's step.
//
// An "AA" keyboard says what it holds (`settings.held`): there the card
// shows that, in minutes of its own, and a change writes the one setting the
// user changed and nothing else.

import { FlaskConical, Keyboard, Lock, Moon, Timer } from "lucide-react";
import { useEffect, useState } from "react";
import type { OwnChoice } from "../bindings/OwnChoice";
import type { OwnSettings } from "../bindings/OwnSettings";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { KeyboardSettings } from "../bindings/KeyboardSettings";
import type { KeyboardSettingsState } from "../bindings/KeyboardSettingsState";
import type { SettingsCut } from "../bindings/SettingsCut";
import type { SleepTime } from "../bindings/SleepTime";
import { aaStatusOf } from "../lib/aa";
import { openGuide, useGuide } from "../lib/aaGuide";
import { inlineError, type InlineError } from "../lib/errors";
import { featureReason, featureState } from "../lib/features";
import { useAgo, useT, type MessageKey } from "../lib/i18n";
import { getKeyboardSettings, putSettingsBack, writeHeldSettings, writeKeyboardSettings } from "../lib/ipc";
import { isAk980 } from "../lib/panel";
import { noteFeatureOff } from "../lib/usage";
import { InfoBar, Row, Segmented, Toggle } from "./controls";
import { ErrorText } from "./ErrorText";

/** The page's sleep values; what each means is the keyboard's own. */
const SLEEP: readonly SleepTime[] = ["never", "1min", "5min", "30min"];

/** Minutes of sleep in words. */
export const sleepText = (t: ReturnType<typeof useT>, minutes: number): string =>
  minutes === 0 ? t("kbset.sleep.never") : t("kbset.sleep.min", { n: minutes });

const LEVELS = ["1", "2", "3", "4", "5"] as const;

/** The Windows key, Alt+F4 and Alt+Tab locks are on the same page, but on
 *  the AK980 PRO (firmware 1.06, 13 Dec) the Windows key lock came off by
 *  itself when the switch went back to USB, and after writes over the
 *  receiver; a cable re-plug kept it. Hidden, and written off, until it is
 *  understood (notes: donanim-dogrulama.md). */
const SHOW_LOCKS = false;

const LOCKS: { key: "lockWindowsKey" | "lockAltF4" | "lockAltTab"; title: MessageKey; desc: MessageKey }[] = [
  { key: "lockWindowsKey", title: "kbset.lock.win", desc: "kbset.lock.win.hint" },
  { key: "lockAltF4", title: "kbset.lock.altF4", desc: "kbset.lock.altF4.hint" },
  { key: "lockAltTab", title: "kbset.lock.altTab", desc: "kbset.lock.altTab.hint" },
];

type Save = { kind: "idle" | "busy" | "ok" } | { kind: "error"; error: InlineError };

/** A change of the keyboard's own settings was cut off: one step puts back
 *  what it held before. Where it may be another keyboard of the model, the
 *  button says what it takes for granted. Where what is there now isn't what
 *  such a change leaves, it is only said. */
export function SettingsCutOff({ cut }: { cut: SettingsCut }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<InlineError | null>(null);
  const back = async () => {
    setBusy(true);
    setError(null);
    try {
      await putSettingsBack(cut.atMs);
    } catch (e) {
      setError(inlineError(e, t));
    } finally {
      setBusy(false);
    }
  };
  if (!cut.fits) {
    return (
      <InfoBar tone="warn" title={t("kbset.cut.unread.title")} data="kbset-unread">
        {t("kbset.cut.unread")}
      </InfoBar>
    );
  }
  const held = { min: sleepText(t, cut.held.sleep), level: cut.held.responseLevel };
  return (
    <InfoBar tone="warn" title={t("kbset.cut.title")} data="kbset-cut">
      {t(cut.wireless ? "kbset.cut.body" : "kbset.cut.body.response", held)}
      {!cut.same && ` ${t("kbset.cut.other")}`}
      {/* Under the text: the guide's panel is narrow. */}
      <span className="mt-2 block">
        <button type="button" className="btn-secondary" disabled={busy} onClick={() => void back()} data-kbset-cut-back={cut.same ? "same" : "other"}>
          {t(busy ? "kbset.saving" : cut.same ? "kbset.cut.back" : "kbset.cut.back.other")}
        </button>
      </span>
      {error && <ErrorText className="mt-2 block text-danger" error={error} />}
    </InfoBar>
  );
}

/** The card, on a keyboard whose settings page Keymotion knows. Off the
 *  cable it shows what was saved, and how to change it. */
export function KeyboardSettingsCard({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const ago = useAgo();
  const state = featureState("keyboard.settings", kb);
  const [record, setRecord] = useState<KeyboardSettingsState | null>(null);
  const [save, setSave] = useState<Save>({ kind: "idle" });
  const guideOpen = useGuide((g) => g.open);
  // The guide wrote to the page, or put it back: another record.
  const tried = kb.trial?.settings ?? null;
  // What the keyboard says it holds, and a choice on its way there.
  const held = kb.settings?.held ?? null;
  const [wish, setWish] = useState<OwnSettings | null>(null);
  useEffect(() => setWish(null), [held?.sleep, held?.responseLevel]);
  const reports = held !== null;

  useEffect(() => {
    if (reports) return;
    let live = true;
    getKeyboardSettings(kb.recordId).then(
      (r) => live && setRecord(r),
      (e) => console.error(e),
    );
    return () => {
      live = false;
    };
  }, [kb.recordId, tried, reports]);

  const locked = featureReason(kb, "keyboard.settings") === "untested";
  useEffect(() => {
    if (locked) noteFeatureOff("keyboard.settings", "untested");
  }, [locked]);

  if (kb.settingsCut) {
    return (
      <section className="flex flex-col" data-keyboard-settings="cut">
        <h2 className="section-title">
          <span className="flex items-center gap-2">
            <Keyboard size={16} strokeWidth={1.6} aria-hidden />
            {t("kbset.title")}
          </span>
        </h2>
        <SettingsCutOff cut={kb.settingsCut} />
      </section>
    );
  }
  // Nothing to set: its maker's program has none of it, or (a keyboard that
  // says what it holds) it wasn't read, or holds something not known here.
  if ((!state.ok && state.reason === "capability") || !kb.settings) return null;
  const editable = state.ok && kb.hasCommandChannel && !locked && !aaStatusOf(kb)?.readOnly;
  const { sleep } = kb.settings;
  const s = record?.settings;
  const now = wish ?? held;

  const change = async (next: KeyboardSettings) => {
    const before = record;
    if (before) setRecord({ ...before, settings: next });
    setSave({ kind: "busy" });
    try {
      setRecord(
        await writeKeyboardSettings(SHOW_LOCKS ? next : { ...next, lockWindowsKey: false, lockAltF4: false, lockAltTab: false }),
      );
      setSave({ kind: "ok" });
    } catch (e) {
      setRecord(before);
      setSave({ kind: "error", error: inlineError(e, t) });
    }
  };

  const changeHeld = async (now: OwnSettings, choice: OwnChoice) => {
    setWish({ ...now, ...choice });
    setSave({ kind: "busy" });
    try {
      await writeHeldSettings(choice);
      setSave({ kind: "ok" });
    } catch (e) {
      setWish(null);
      setSave({ kind: "error", error: inlineError(e, t) });
    }
  };

  const status =
    save.kind === "busy"
      ? t("kbset.saving")
      : save.kind === "ok"
        ? t("kbset.saved")
        : held
          ? t("kbset.source.read")
          : record?.source === "written" && record.writtenMs !== null
          ? t("kbset.source.written", { ago: ago(record.writtenMs) })
          : record?.source === "backup"
            ? t("kbset.source.backup")
            : t(isAk980(kb.modelId) ? "kbset.source.default" : "kbset.source.unknown");

  const disabled = !editable || !(held ?? s) || save.kind === "busy";

  return (
    <section className="flex flex-col" data-keyboard-settings={editable ? "edit" : "saved"}>
      <h2 className="section-title">
        <span className="flex items-center gap-2">
          <Keyboard size={16} strokeWidth={1.6} aria-hidden />
          {t("kbset.title")}
        </span>
      </h2>
      <p className="mb-2 text-[13px] text-ink-2">{t("kbset.desc")}</p>
      {!state.ok && (
        <InfoBar className="mb-2" data="kbset-off-cable">
          {t("kbset.offCable")}
        </InfoBar>
      )}
      {tried === "waiting" && !guideOpen && (
        <InfoBar tone="warn" className="mb-2" data="kbset-waiting">
          {t("kbset.waiting")}
        </InfoBar>
      )}
      {kb.settings.stays && !guideOpen && (
        <InfoBar className="mb-2" data="kbset-stays">
          {sleep.length > 0
            ? t("kbset.stays.sleep", { min: sleepText(t, kb.settings.stays.sleep) })
            : t("kbset.stays.response", { level: kb.settings.stays.responseLevel })}
        </InfoBar>
      )}
      {state.ok && locked && !guideOpen && (
        <section className="infobar mb-2 !items-start" data-infobar="kbset-locked">
          <span className="flex shrink-0 pt-0.5 text-ink-2" aria-hidden>
            <Lock size={18} strokeWidth={1.7} />
          </span>
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <h3 className="text-[14px] font-semibold">{t("trial.lock.title", { feature: t("feature.keyboard.settings") })}</h3>
            <p className="max-w-[80ch] text-[13px] text-ink-2">{t(held || record?.source === "written" ? "kbset.locked.known" : "kbset.locked")}</p>
            <div className="mt-2">
              <button type="button" className="btn-secondary" onClick={() => openGuide("settings")} data-kbset-try>
                <FlaskConical size={14} aria-hidden />
                {t("trial.c.start")}
              </button>
            </div>
          </div>
        </section>
      )}
      <div className="rows">
        {/* Six choices: under the text where the window is narrow. */}
        {now && sleep.length > 0 && (
          <Row
            icon={Moon}
            title={t("kbset.sleep")}
            desc={t("kbset.sleep.hint")}
            data="kbset-sleep"
            className="flex-wrap [&>.row-text]:!min-w-[220px]"
          >
            <Segmented<string>
              label={t("kbset.sleep")}
              value={String(now.sleep)}
              disabled={disabled}
              onChange={(v) => void changeHeld(now, { sleep: Number(v) })}
              options={sleep.map((minutes) => ({ value: String(minutes), label: sleepText(t, minutes) }))}
            />
          </Row>
        )}
        {!now && sleep.length === SLEEP.length && (
          <Row icon={Moon} title={t("kbset.sleep")} desc={t("kbset.sleep.hint")} data="kbset-sleep">
            <Segmented<SleepTime>
              label={t("kbset.sleep")}
              value={s?.sleep ?? "5min"}
              disabled={disabled}
              onChange={(v) => s && void change({ ...s, sleep: v })}
              options={SLEEP.map((value, i) => ({ value, label: sleepText(t, sleep[i] ?? 0) }))}
            />
          </Row>
        )}
        <Row icon={Timer} title={t("kbset.response")} desc={t("kbset.response.hint")} data="kbset-response">
          <Segmented<(typeof LEVELS)[number]>
            label={t("kbset.response")}
            value={String(now?.responseLevel ?? s?.responseLevel ?? 2) as (typeof LEVELS)[number]}
            disabled={disabled}
            onChange={(v) => (now ? void changeHeld(now, { responseLevel: Number(v) }) : s && void change({ ...s, responseLevel: Number(v) }))}
            options={LEVELS.map((v) => ({ value: v, label: v }))}
          />
        </Row>
        {SHOW_LOCKS &&
          LOCKS.map((l) => (
          <Row key={l.key} icon={Lock} title={t(l.title)} desc={t(l.desc)} data={`kbset-${l.key}`}>
            <Toggle
              label={t(l.title)}
              checked={s?.[l.key] ?? false}
              disabled={disabled}
              onChange={(on) => s && void change({ ...s, [l.key]: on })}
            />
          </Row>
          ))}
      </div>
      {!held && (
        <p className="mt-2 text-[12px] text-ink-2" data-kbset-together>
          {t(sleep.length ? "kbset.together" : "kbset.together.response")}
        </p>
      )}
      <p className="mt-1 text-[12px] text-ink-3" aria-live="polite" data-kbset-status={save.kind}>
        {save.kind === "error" ? <ErrorText className="text-danger" error={save.error} /> : status}
      </p>
    </section>
  );
}
