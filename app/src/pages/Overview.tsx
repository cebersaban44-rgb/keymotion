// Genel Bakış: the connected keyboard at a glance (design A+E). At the top
// the keyboard's glass strip (its screen, the picture on the glass and the
// knob), under it one line with the keyboard's name and connection, then
// the drawing with the keyboard's real light (read back over USB about four
// times a second) and the keys held down while the app is in front, across
// the whole width so the keys' letters stay readable. Under it one row for
// each thing the app does (light, focus timer, calendar, reminders, system
// gauges, the screen, profile), each saying what is on now and opening its
// page. The connection details and the clock live on the Bağlantı page.

import { BatteryCharging, BatteryFull, BatteryLow, BatteryMedium, Radio, Usb } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { KeyboardView } from "../components/KeyboardView";
import { KeyboardFound, KnownKeyboardSteps, StepsToggle } from "../components/ConnectNotes";
import { KeyboardNotices, StalledNotice } from "../components/KeyboardNotices";
import { TrialCard } from "../components/TestGuide";
import { FamilyNote } from "../components/FamilyNote";
import { WaitingNote } from "../components/LackNote";
import { useNow } from "../components/nowkeys/useNow";
import { useNowPanel } from "../lib/nowPanel";
import { useGuideInvite } from "../lib/aaGuide";
import { guideOffered, isFamily } from "../lib/aaGuideRules";
import { featureReason, lacks, lacksLive, nothingOpen } from "../lib/features";
import { hidFromCode } from "../lib/hidCodes";
import { connectionKey, listOf, modelTitle, percent, useAgo, useT } from "../lib/i18n";
import { useMirror } from "../lib/mirror";
import { InfoBar, Rows } from "../components/controls";
import { DARK_UNTIL_PRESSED, useLighting } from "../lib/lighting";
import { CASE, MAX_KEY } from "../lib/keyScale";
import { isAk980 } from "../lib/panel";
import { useApp } from "../lib/store";
import { connectionSummary } from "./Connection";
import { FocusRow } from "./overview/FocusRow";
import { GlassStrip } from "./overview/GlassStrip";
import { CalendarRow, GaugesRow, LightRow, ProfileRow, RemindersRow, ScreenRow } from "./overview/tiles";

/** The keyboard's battery counts as low at this level or under (tray.rs). */
const BATTERY_LOW = 15;

/** LEDs of the keys held down while the window has focus. The Fn key and
 *  keys the system keeps (Win, Print Screen) send nothing here. */
function usePressedKeys(geometry: GeometryInfo | null): ReadonlySet<number> {
  const [down, setDown] = useState<ReadonlySet<number>>(new Set());
  useEffect(() => {
    if (!geometry) return;
    const byHid = new Map<number, number[]>();
    for (const k of geometry.keys) byHid.set(k.hid, [...(byHid.get(k.hid) ?? []), k.led]);
    const leds = (e: KeyboardEvent) => {
      const hid = hidFromCode(e.code);
      return hid == null ? [] : (byHid.get(hid) ?? []);
    };
    const press = (e: KeyboardEvent) => {
      if (e.repeat) return;
      const l = leds(e);
      if (l.length) setDown((s) => new Set([...s, ...l]));
    };
    const release = (e: KeyboardEvent) => {
      const l = new Set(leds(e));
      if (l.size) setDown((s) => new Set([...s].filter((x) => !l.has(x))));
    };
    const clear = () => setDown(new Set());
    window.addEventListener("keydown", press);
    window.addEventListener("keyup", release);
    window.addEventListener("blur", clear);
    return () => {
      window.removeEventListener("keydown", press);
      window.removeEventListener("keyup", release);
      window.removeEventListener("blur", clear);
    };
  }, [geometry]);
  return down;
}

const isRed = (c: string | undefined) => {
  if (!c) return false;
  const byte = (i: number) => parseInt(c.slice(i, i + 2), 16);
  return byte(1) > 180 && byte(3) < 60 && byte(5) < 60;
};

/** Readings in a row (about 2 s at four a second) before the charge state
 *  is shown, so a passing red in a moving effect does not count. */
const CHARGE_STEADY = 8;

/** Charging or fully charged over USB. A keyboard that reports itself says
 *  so (`KeyboardInfo.device`); another shows it on its Fn light
 *  ([`useFnLightCharge`]). */
function useChargeState(kb: KeyboardInfo, mirror: Record<number, string> | null, covered: boolean): "charging" | "full" | null {
  const says = kb.facts.reportsItself;
  const fromLight = useFnLightCharge(kb, says ? null : mirror, covered);
  return says ? (kb.device?.charge ?? null) : fromLight;
}

/** Charging or fully charged, read from the Fn light over USB. The firmware
 *  lights Fn red while the battery charges and turns it off when it is full,
 *  whatever the effect (AK980 PRO: red while charging on 2026-11-10; off with
 *  a full battery on the keyboard's own screen, owner, 2026-11-11). There is
 *  no battery level over USB, but this tells the two apart. A red effect
 *  would light the keys next to Fn too, so those must not be red.
 *  `covered`: a feature or a preview lights the keys now. */
function useFnLightCharge(kb: KeyboardInfo, mirror: Record<number, string> | null, covered: boolean): "charging" | "full" | null {
  const [state, setState] = useState<"charging" | "full" | null>(null);
  const run = useRef<{ red: boolean; n: number }>({ red: false, n: 0 });
  const led = (id: string) => kb.geometry?.keys.find((k) => k.id === id)?.led;
  const [fn, space, rctrl] = [led("fn"), led("space"), led("rctrl")];
  useEffect(() => {
    if (!mirror || fn == null || Object.keys(mirror).length === 0) {
      run.current = { red: false, n: 0 };
      setState(null);
      return;
    }
    // While Keymotion lights the keys, the colours are its own: what the Fn
    // light said before stays.
    if (covered) {
      run.current = { red: false, n: 0 };
      return;
    }
    const neighboursRed = [space, rctrl].every((l) => l != null && isRed(mirror[l]));
    const red = isRed(mirror[fn]) && !neighboursRed;
    run.current = run.current.red === red ? { red, n: run.current.n + 1 } : { red, n: 1 };
    if (run.current.n >= CHARGE_STEADY) setState(red ? "charging" : "full");
  }, [mirror, fn, space, rctrl, covered]);
  return state;
}

/** The keyboard firmware version ("1.06"), when the keyboard reports it; not
 *  the number of its USB descriptor where that isn't the firmware's. */
function firmwareOf(kb: KeyboardInfo): string | null {
  return kb.facts.tellsFirmware ? null : kb.firmware?.trim() || null;
}

/** "%98 düzen ve 97 tuş" in the UI language; a number pad's size has no
 *  name of its own. The screen and the knob are in the drawing. */
function useSpecs(kb: KeyboardInfo): string {
  const t = useT();
  const locale = useApp((s) => s.locale);
  if (!kb.keyCount) return "";
  const layout = /^\d+$/.test(kb.layout) ? percent(Number(kb.layout)) : kb.layout;
  const keys = t("overview.spec.keys", { count: kb.keyCount });
  return listOf(layout ? [t("overview.spec.layout", { layout }), keys] : [keys], locale);
}

/** Whether the light the app last saved is an effect that lights keys only
 *  as they are pressed (Launch, Ripples…), at a brightness above zero: the
 *  keys read back dark between presses, yet the light is on. */
function useLightOnPress(): boolean {
  const applied = useLighting((s) => s.appliedEffect);
  const saved = useLighting((s) => s.savedPerKey);
  return !saved && !!applied && DARK_UNTIL_PRESSED.has(applied.mode) && applied.brightness > 0;
}

/** How wide the keyboard's part of the page is: its drawing at its largest,
 *  and never too narrow for the lines around it. */
const across = (g: GeometryInfo | null) => (g ? Math.max(640, Math.round((g.width + 2 * CASE) * MAX_KEY)) : undefined);

/** The keyboard has a screen or a knob, but nothing says where: said, so its
 *  owner doesn't take them for unknown. */
function NotDrawn({ kb, geometry }: { kb: KeyboardInfo; geometry: GeometryInfo }) {
  const t = useT();
  const screen = kb.screen && !geometry.screen ? `${kb.screen.width}×${kb.screen.height}` : null;
  const knob = kb.hasKnob && !geometry.knob;
  if (!screen && !knob) return null;
  return (
    <p className="dev-live !flex-col" data-overview-not-drawn={[screen && "screen", knob && "knob"].filter(Boolean).join(" ")}>
      {screen && <span className="num">{t("kb.drawn.screenMissing", { size: screen })}</span>}
      {knob && <span>{t("kb.drawn.knobMissing")}</span>}
    </p>
  );
}

export function Overview({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const ago = useAgo();
  const usb = kb.connection === "usb";
  // Over the receiver: green only once the keyboard answers behind it.
  const receiver = kb.connection === "dongle";
  const answering = receiver && kb.link === "answering";
  // Without the key layout there is no drawing to show the light on.
  const live = usb && kb.hasCommandChannel && kb.features.includes("lighting") && !!kb.geometry;
  // Sold without lights: the line under the drawing says so, and the rows
  // about its light have nothing to offer.
  const unlit = lacks(kb, "lighting.effect") && !isFamily(kb.modelId);
  // Its colors can't be read, or not before its owner tried something in the
  // guide (device.rs `send_mirror`): the drawing is dark and says why.
  const unread = live && (!kb.facts.colorsReadBack ? "overview.kb.unread" : nothingOpen(kb) ? "overview.kb.untried" : null);
  // One that doesn't answer isn't asked, and its last colors are not drawn.
  const mirror = useMirror(live && !unread && !kb.stalled, kb.facts.redReadBackIsOpen);
  const now = useNow();
  const showNow = useNowPanel((s) => s.show);
  const pressed = usePressedKeys(kb.geometry ?? null);
  const pressedClass = useMemo(() => Object.fromEntries([...pressed].map((l) => [l, "is-pressed"])), [pressed]);
  // Off when nothing but the indicator keys (Num Lock, Caps Lock, Fn) is lit,
  // unless the keys light only as they are pressed: then the line says so,
  // pressed or not.
  const lit = mirror ? Object.values(mirror).filter((c) => c !== "#000000").length : 0;
  const onPress = useLightOnPress();
  const lightsOff = !onPress && !!mirror && Object.keys(mirror).length > 0 && lit <= 3;
  const covered = !!now && (now.stop === "preview" || now.state.lights.some((l) => !l.hidden));
  const charge = useChargeState(kb, live ? mirror : null, covered);
  const specs = useSpecs(kb);
  const invited = useGuideInvite();
  // The steps to the cable, for a keyboard on another connection.
  const [steps, setSteps] = useState(false);
  // On the cable, a keyboard that reports its battery ("AA") gives its own
  // reading; otherwise the level is the last Bluetooth one.
  const ownReading = usb && kb.batteryOverUsb;
  const lastRead = kb.battery
    ? ownReading
      ? t("overview.bat.own", { ago: ago(kb.battery.readAtMs) })
      : t("overview.bat.read", { level: percent(kb.battery.percent), ago: ago(kb.battery.readAtMs) })
    : undefined;
  const firmware = firmwareOf(kb);
  // Away from the cable at 15 % or less: amber, as the tray icon's dot
  // (tray.rs `BATTERY_LOW`). On the cable it charges.
  // A Bluetooth keyboard that isn't connected now keeps an old reading.
  const present = kb.connection !== "bluetooth" || kb.bleConnected;
  // Only a recent reading: one remembered from another connection (the last
  // Bluetooth reading on the receiver) says nothing about now (tray.rs).
  const fresh = !!kb.battery && Date.now() - kb.battery.readAtMs < 5 * 60_000;
  const lowBattery = !usb && present && fresh && !!kb.battery && kb.battery.percent <= BATTERY_LOW;

  return (
    <div className="flex flex-col" data-overview>
      <h1 className="page-title mb-5">{t("nav.overview")}</h1>
      <KeyboardFound kb={kb} className="mb-5" />

      {/* The glass strip, then the keyboard as it is lit right now: the
          whole width as far as the keys grow, so their letters and numbers
          stay readable. The strip and the lines around the drawing are as
          wide as the drawing. */}
      <section className="dev mx-auto w-full" style={{ maxWidth: across(kb.geometry) }} data-overview-keyboard>
        {kb.screen && isAk980(kb.modelId) && <GlassStrip knob={kb.hasKnob} />}
        <div className="dev-caption">
          <span className="text-[14px] font-semibold text-ink">{modelTitle(t, kb.modelId, kb.modelName)}</span>
          <span className="flex items-center gap-[7px] text-[13px] text-ink" data-pill="connection">
            <span className={`h-2 w-2 rounded-full ${(receiver && !answering) || !present || kb.stalled ? "bg-ink-3" : "bg-ok"}`} aria-hidden />
            {present ? t(connectionKey(kb.connection)) : t("bt.off.short")}
            {kb.stalled && (
              <span className="text-ink-2" data-pill-stalled>
                · {t("conn.link.silent")}
              </span>
            )}
            {receiver && kb.link && !answering && (
              <span className="text-ink-2" data-pill-link={kb.link}>
                · {t(kb.link === "silent" ? "conn.link.silent" : "conn.link.checking")}
              </span>
            )}
          </span>
          {firmware && <span>{t("overview.firmware.short", { version: firmware })}</span>}
          <span className="num" data-overview-specs>
            {specs}
          </span>
          <span className="ml-auto flex flex-wrap items-center gap-x-4 gap-y-1">
            {usb && charge && (
              <span title={lastRead} className="flex items-center gap-1.5 text-ink" data-overview-charge={charge}>
                {charge === "full" ? (
                  <BatteryFull size={15} className="text-ok" aria-hidden />
                ) : (
                  <BatteryCharging size={15} className="text-ok" aria-hidden />
                )}
                {t(charge === "charging" ? "overview.bat.charging" : "overview.bat.full")}
              </span>
            )}
            {(!usb || kb.batteryOverUsb) && present && kb.battery && (
              <span title={lastRead} className="flex items-center gap-1.5 text-ink" data-overview-battery>
                {lowBattery ? (
                  <BatteryLow size={15} className="text-warn" aria-hidden />
                ) : (
                  <BatteryMedium size={15} className="text-ok" aria-hidden />
                )}
                <span className={`num ${lowBattery ? "text-warn" : ""}`} data-overview-battery-low={lowBattery || undefined}>
                  {t("overview.bat.level", { level: percent(kb.battery.percent) })}
                  {lowBattery && ` · ${t("overview.bat.low")}`}
                </span>
              </span>
            )}
          </span>
        </div>
        {kb.geometry && (
          <div className="dev-plate">
            <KeyboardView
              geometry={kb.geometry}
              battery={kb.battery?.percent ?? null}
              connection={kb.connection}
              modelId={kb.modelId}
              colors={live ? (mirror ?? {}) : {}}
              keyClass={pressedClass}
            />
          </div>
        )}
        {kb.geometry && (
          <div className="dev-live">
            <span className="flex items-center gap-2" data-overview-live={live ? (unread ? "unread" : onPress ? "on-press" : lightsOff ? "off" : "on") : "unavailable"}>
              <span className={`h-[7px] w-[7px] rounded-full ${live && mirror ? "bg-ok" : "bg-ink-3"}`} aria-hidden />
              {unlit ? t("lack.lights.title") : kb.stalled ? t("overview.kb.stalled") : !live ? t("overview.kb.usbOnly") : now && (now.main || now.over.length > 0) ? t("now.live", { name: now.said.name }) : unread ? t(unread) : onPress ? t("overview.kb.onPress") : lightsOff ? t("overview.kb.off") : t("overview.kb.live")}
              {live && !kb.stalled && now && now.away !== "lacks" && (
                <button type="button" className="link" onClick={showNow} data-now-open data-overview-why>
                  {t("now.why")}
                </button>
              )}
            </span>
            <span>{t("overview.kb.press")}</span>
          </div>
        )}
        {kb.geometry && <NotDrawn kb={kb} geometry={kb.geometry} />}
      </section>

      <StalledNotice kb={kb} className="mt-6" />
      {!kb.stalled && (kb.aaStatus || guideOffered(kb)) && (
        <div className="mt-6 flex flex-col gap-3">
          {kb.aaStatus && <KeyboardNotices kb={kb} />}
          <TrialCard kb={kb} />
          {!invited && <FamilyNote kb={kb} missing="overview" />}
          <WaitingNote kb={kb} />
        </div>
      )}

      {!usb && (
        <InfoBar
          className="mt-6"
          icon={receiver ? <Radio size={20} strokeWidth={1.6} /> : <Usb size={20} strokeWidth={1.6} />}
          title={t(receiver ? "overview.receiver.title" : "overview.unlock.title")}
          data={receiver ? "receiver" : "usb"}
          actions={<StepsToggle open={steps} onToggle={() => setSteps((s) => !s)} />}
        >
          <span className="block max-w-[80ch]" data-overview-unlock={receiver ? "receiver" : "usb"}>
            {t(receiver ? (kb.link ? connectionSummary(kb) : "overview.receiver.body") : "overview.unlock.body")}
          </span>
        </InfoBar>
      )}
      {!usb && steps && <KnownKeyboardSteps kb={kb} />}

      {/* One row for each thing the app does. */}
      <div className="mt-6">
        <Rows title={t("overview.status")} data="overview">
          {!unlit && <LightRow />}
          <FocusRow />
          <CalendarRow />
          <RemindersRow />
          {!lacksLive(kb) && <GaugesRow geometry={kb.geometry ?? null} usb={usb && kb.hasCommandChannel} />}
          {kb.screen && <ScreenRow cards={featureReason(kb, "screen.live") !== "unsupported"} />}
          <ProfileRow modelId={kb.modelId} />
        </Rows>
      </div>
    </div>
  );
}
