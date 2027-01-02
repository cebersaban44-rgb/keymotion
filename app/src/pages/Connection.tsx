// Bağlantı: how the keyboard is connected, where its mode switch sits, what
// the app can do over each connection (the feature registry's rows), the
// keyboard clock and the keyboard's own settings. The mode is chosen only
// with the switch on the back of the keyboard; the app cannot change it. A
// keyboard paired over Bluetooth that Windows does not see connected says
// so. A keyboard of AJAZZ's "AA" family (the AK980 PRO on firmware 3.01,
// the AK980 V2 PRO) also shows its battery, that its support is new, the
// test guide, and the backups Keymotion saved of its settings.

import { Bluetooth, BluetoothOff, Check, Radio, Usb, type LucideIcon } from "lucide-react";
import { useState } from "react";
import type { Connection as Conn } from "../bindings/Connection";
import type { FeatureRow } from "../bindings/FeatureRow";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { AlertLightsCard } from "../components/AlertLights";
import { ClockCard } from "../components/ClockCard";
import { KeyboardFound } from "../components/ConnectNotes";
import { KeyboardBackups } from "../components/KeyboardBackups";
import { KeyboardNotices, StalledNotice } from "../components/KeyboardNotices";
import { WaitingNote } from "../components/LackNote";
import { KeyboardSettingsCard } from "../components/KeyboardSettingsCard";
import { ModeSwitch } from "../components/ModeSwitch";
import { GuideEntry } from "../components/TestGuide";
import { writeBlock } from "../lib/aa";
import { guideOffered, isFamily } from "../lib/aaGuideRules";
import { differencesOf } from "../lib/differences";
import { isAk980 } from "../lib/panel";
import { CONNECTIONS, connectionRows, nothingOpen, type RowCell } from "../lib/features";
import { connectionKey, modelTitle, percent, useAgo, useT, type MessageKey } from "../lib/i18n";
import { unchooseKeyboard } from "../lib/ipc";

export const CONNECTION_ICON: Record<Conn, LucideIcon> = { usb: Usb, dongle: Radio, bluetooth: Bluetooth };

/** The Fn key that brings the keyboard back to its Bluetooth channel `n`:
 *  Fn+Q to channel 1 measured, Fn+W moves it to channel 2. Channel 3 isn't
 *  measured, so it gets the general sentence. */
const CHANNEL_KEY: Record<string, string> = { "1": "Fn+Q", "2": "Fn+W" };

/** What this connection allows, in a sentence or two. Over the 2.4 GHz
 *  receiver: whether the keyboard answers behind it, and what works there
 *  (what the registry offers over the receiver, KeyboardInfo.features). */
export function connectionSummary(kb: KeyboardInfo): MessageKey {
  if (kb.stalled) return "conn.summary.stalled";
  if (kb.connection === "usb") {
    if (isFamily(kb.modelId)) return nothingOpen(kb) ? "conn.summary.family.untried" : "conn.summary.family";
    if (!kb.facts.writable) return "err.noWriter";
    if (nothingOpen(kb)) return "conn.summary.untried";
    // What it does otherwise, or waits for the guide, is said further down.
    if (differencesOf(kb).length > 0) return "conn.summary.some";
    return kb.trial?.standing === "untested" && kb.featureStates.some((f) => f.reason === "untested") ? "conn.summary.partly" : "conn.summary.usb";
  }
  if (kb.connection === "bluetooth") return "conn.summary.bluetooth";
  switch (kb.link) {
    case "checking":
      return "conn.summary.dongle.checking";
    case "silent":
      return "conn.summary.dongle.silent";
    case "answering": {
      const clock = kb.features.includes("clock");
      const effect = kb.features.includes("lighting");
      return clock && effect
        ? "conn.summary.dongle.answering.all"
        : clock
          ? "conn.summary.dongle.answering.clock"
          : effect
            ? "conn.summary.dongle.answering.effect"
            : "conn.summary.dongle.answering.battery";
    }
    default:
      // Not asked: several receivers plugged in.
      return "conn.summary.dongle";
  }
}

/** The text of each registry row (crates/kb-features `Row`). */
const ROW_LABEL: Record<FeatureRow, MessageKey> = {
  lighting: "conn.row.lighting",
  keymap: "conn.row.keymap",
  macros: "conn.row.macros",
  screen: "conn.row.screen",
  settings: "conn.row.settings",
  clock: "conn.row.clock",
  live: "conn.row.live",
  battery: "conn.row.battery",
};

type Cell = RowCell;

/** The user said which keyboard this is (lib/choose.ts): they can take it
 *  back, and it is asked about again. */
function PickedByUser({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const [failed, setFailed] = useState(false);
  return (
    <div className="flex basis-full flex-wrap items-center justify-between gap-3 border-t border-line pt-4" data-picked={kb.modelId}>
      <p className="max-w-[60ch] text-[13px] text-ink-2">{t(failed ? "choose.change.failed" : "choose.picked", { model: `${kb.modelName} (${t("choose.keys", { count: kb.keyCount })})` })}</p>
      <button
        type="button"
        className="btn-secondary"
        onClick={() => {
          setFailed(false);
          unchooseKeyboard(kb.modelId).catch((e) => {
            console.error("pick not taken back", e);
            setFailed(true);
          });
        }}
        data-picked-change
      >
        {t("choose.change")}
      </button>
    </div>
  );
}

/** What this kind of keyboard does otherwise, and why, in one place. */
function Differences({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const list = differencesOf(kb);
  if (!list.length) return null;
  return (
    <section className="card flex flex-col gap-3 p-5" data-differences>
      <div>
        <h2 className="text-[14px] font-semibold">{t("diff.title")}</h2>
        <p className="text-[13px] text-ink-2">{t("diff.desc")}</p>
      </div>
      <dl className="flex flex-col divide-y divide-line">
        {list.map((d) => (
          <div key={d.body} className="grid gap-x-6 gap-y-1 py-3 text-[13px] sm:grid-cols-[220px_minmax(0,1fr)]">
            <dt className="font-medium">{t(d.title)}</dt>
            <dd className="max-w-[72ch] text-ink-2">{t(d.body)}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

export function Connection({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const ago = useAgo();
  // Paired over Bluetooth, but Windows does not see it connected.
  const away = kb.connection === "bluetooth" && !kb.bleConnected;
  const Icon = away ? BluetoothOff : CONNECTION_ICON[kb.connection];
  const channel = kb.bleName?.match(/-(\d)$/)?.[1];
  const featuresOf = (c: Conn) => kb.modes.find((m) => m.connection === c)?.features ?? [];
  const columns = CONNECTIONS.filter((c) => kb.modes.some((m) => m.connection === c));
  // Typing works everywhere; the other rows come from the feature registry,
  // so a new feature or driver shows up here by itself.
  const rows: { label: MessageKey; cell: (c: Conn) => Cell }[] = [
    { label: kb.hasKnob ? "conn.row.typing" : "conn.row.typing.noKnob", cell: () => "yes" },
    ...connectionRows(kb.modes).map((r) => ({
      label: r.row === "live" && !kb.facts.briefLights ? "conn.row.live.few" : ROW_LABEL[r.row],
      cell: (c: Conn): Cell => {
        // A keyboard that reports its battery on the cable ("AA") offers it there.
        if (r.row === "battery" && featuresOf(c).includes("battery")) return "yes";
        // No live light without the place of its keys either.
        return r.row === "live" && (!kb.facts.liveLights || !kb.geometry) ? "no" : r.cell(c);
      },
    })),
  ];
  // Settings that can be changed over the receiver too (the registry).
  const radioWrites = featuresOf("dongle").some((f) => f === "lighting" || f === "clock");

  // The model name, not the USB product string (which names the chip maker).
  const details: [MessageKey, string, string?][] = [["overview.mode.device", modelTitle(t, kb.modelId, kb.modelName)]];
  // Not the number of its USB descriptor where the keyboard tells another.
  if (kb.firmware && !kb.facts.tellsFirmware) details.push(["conn.firmware", kb.firmware, "num"]);
  // A keyboard that reports its battery on the cable ("AA"): its own reading.
  if (kb.connection === "usb" && kb.batteryOverUsb && kb.battery) details.push(["conn.battery", percent(kb.battery.percent), "num"]);
  // Behind the 2.4 GHz receiver: what the keyboard said, while it answers.
  if (kb.connection === "dongle" && kb.battery) details.push(["conn.battery", percent(kb.battery.percent), "num"]);
  if (away && kb.battery) {
    details.push(["conn.battery.last", t("conn.battery.lastValue", { level: percent(kb.battery.percent), ago: ago(kb.battery.readAtMs) }), "num"]);
  }
  if (kb.bleName) details.push(["overview.mode.btName", kb.bleName]);
  if (channel) details.push(["overview.mode.channel", `${channel} / 3`, "num"]);
  if (kb.bleAddress) details.push(["overview.mode.btAddress", kb.bleAddress, "mono text-[12px]"]);

  return (
    <div className="flex flex-col gap-6" data-connection>
      <header className="flex flex-col gap-2">
        <h1 className="page-title">{t("nav.connection")}</h1>
        <p className="page-desc">{t("conn.desc")}</p>
      </header>

      <KeyboardFound kb={kb} />
      <StalledNotice kb={kb} />
      <KeyboardNotices kb={kb} />
      <WaitingNote kb={kb} />

      <section className="card flex flex-wrap items-start justify-between gap-x-8 gap-y-5 p-5">
        <div className="flex min-w-[280px] flex-1 flex-col gap-1">
          <span className="text-[12px] text-ink-3">{t("conn.current")}</span>
          <span className="flex items-center gap-2.5 text-[20px] font-semibold" data-connection-current={kb.connection}>
            <Icon size={20} className={away || kb.stalled ? "text-ink-3" : "text-signal"} aria-hidden />
            {away ? t("bt.off.short") : t(connectionKey(kb.connection))}
          </span>
          <p className="text-[13px] text-ink-2" data-connection-summary={away ? "away" : kb.stalled ? "stalled" : (kb.link ?? kb.connection)}>
            {away
              ? channel && CHANNEL_KEY[channel]
                ? t("bt.off.bodyChannel", { channel, key: CHANNEL_KEY[channel] })
                : t("bt.off.body")
              : t(connectionSummary(kb))}
          </p>
          {details.length > 0 && (
            <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-[13px]">
              {details.map(([label, value, cls]) => (
                <div key={label} className="contents">
                  <dt className="text-ink-3">{t(label)}</dt>
                  <dd className={cls}>{value}</dd>
                </div>
              ))}
            </dl>
          )}
        </div>
        {/* Other keyboards' switches go in another order, and some have
            none. */}
        {isAk980(kb.modelId) && (
          <div className="flex w-[260px] flex-col gap-2">
            <span className="text-[12px] text-ink-3">{t("conn.switch")}</span>
            <ModeSwitch value={kb.connection} />
            <span className="text-[12px] text-ink-3">{t("conn.switch.hint")}</span>
          </div>
        )}
        {kb.byChoice && <PickedByUser kb={kb} />}
        {guideOffered(kb) && (
          <div className="basis-full border-t border-line pt-4">
            <GuideEntry kb={kb} />
          </div>
        )}
      </section>

      <section className="card flex flex-col gap-3 p-5" data-connection-map>
        <h2 className="eyebrow">{t("conn.map.title")}</h2>
        <table className="w-full table-fixed border-collapse text-[13px]">
          <thead>
            <tr>
              <th className="w-[44%] pb-2 text-left font-normal" />
              {columns.map((c) => (
                <th
                  key={c}
                  scope="col"
                  className={`pb-2 text-center text-[12px] font-normal ${c === kb.connection ? "text-ink" : "text-ink-3"}`}
                >
                  <span className="block font-medium">{t(connectionKey(c))}</span>
                  {c === kb.connection && <span className="block text-[11px] text-signal">{t("conn.now")}</span>}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.label} className="border-t border-line">
                <th scope="row" className="py-2.5 pr-3 text-left font-normal">
                  {t(row.label)}
                </th>
                {columns.map((c) => {
                  const v = row.cell(c);
                  return (
                    <td
                      key={c}
                      className={`py-2.5 text-center ${c === kb.connection ? "bg-surface-2/60" : ""}`}
                      data-cell={`${row.label}:${c}:${v}`}
                    >
                      {v === "yes" ? (
                        <Check size={15} strokeWidth={2.5} className="inline text-ok" aria-label={t("conn.cell.yes")} />
                      ) : v === "last" ? (
                        <span className="text-[12px] text-ink-2" title={t("conn.cell.last.hint")}>
                          {t("conn.cell.last")}
                        </span>
                      ) : v === "effect" ? (
                        <span className="text-[12px] text-ink-2">{t("conn.cell.effectOnly")}</span>
                      ) : v === "saved" ? (
                        <span className="text-[12px] text-ink-2">{t("conn.cell.saved")}</span>
                      ) : (
                        <span className="text-ink-3" aria-label={t("conn.cell.no")}>
                          —
                        </span>
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
        <div className="flex flex-col gap-1 text-[12px] text-ink-3">
          {kb.facts.briefLights && <p>{t("conn.note.live")}</p>}
          {rows.some((r) => columns.some((c) => r.cell(c) === "saved")) && <p>{t("conn.note.saved")}</p>}
          <p>{t(radioWrites ? "conn.note.modes.radio" : "conn.note.modes")}</p>
        </div>
      </section>

      <AlertLightsCard kb={kb} />
      <Differences kb={kb} />

      {(kb.features.includes("clock") || featuresOf("usb").includes("clock")) && (
        <ClockCard
          usb={kb.features.includes("clock")}
          blocked={
            // Behind the receiver, only while the keyboard answers there.
            kb.connection === "dongle" && kb.link !== "answering" && featuresOf("dongle").includes("clock")
              ? t("clock.radio.silent")
              : writeBlock(kb, t, "clock")
          }
          turns={kb.facts.clockTurnsTheScreen && isAk980(kb.modelId)}
          radio={featuresOf("dongle").includes("clock")}
        />
      )}

      <KeyboardSettingsCard kb={kb} />

      {kb.facts.backups && kb.connection === "usb" && <KeyboardBackups kb={kb} />}
    </div>
  );
}
