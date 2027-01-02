// Which key runs the macro? Chosen on the drawing, as on Key mapping, on
// either layer: Windows hears what a key sends, not which key it is, so a key
// that runs a macro already, or is off, could not be chosen by pressing it.

import { AlertTriangle, ArrowLeft } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { KeymapLayer } from "../../bindings/KeymapLayer";
import { aaStatusOf } from "../../lib/aa";
import { useT } from "../../lib/i18n";
import { actionSays, useActions, viewOf } from "../../lib/keyActions";
import { FN_USAGE, useKeymap } from "../../lib/keymap";
import { actionText } from "../../lib/keymapLabels";
import { isEveryday, NO_KEYS, typesSomething, useCatalog, useKeyName, useMacroNames } from "../../lib/keyNames";
import { keysOf, playOn, type KeyAt } from "../../lib/keysAndMacros";
import { useLayoutLabel } from "../../lib/layout";
import { oneWay } from "../../lib/macros";
import { useReadyShortcuts } from "../../lib/windowsShortcuts";
import { KeysPlate } from "../keyactions/KeysPlate";
import { Tabs } from "../controls";
import { playing, PlayMode, type Play } from "./PlayMode";

export function KeyStep({ kb, slot, leave, onLeave }: { kb: KeyboardInfo; slot: number; leave: (picked: boolean) => string; onLeave: () => void }) {
  const t = useT();
  const catalog = useCatalog();
  const ready = useReadyShortcuts();
  const names = useMacroNames();
  const layout = useLayoutLabel();
  const actions = useActions((s) => s.state);
  const { recordId, draft, chosen, saved, fixed, builtin, pinned, putBack } = useKeymap();
  const keys = kb.geometry?.keys ?? NO_KEYS;
  const nameOf = useKeyName(catalog, keys);
  const fnOpen = kb.limits.keyActions.fnLayer && !(aaStatusOf(kb)?.fnLayerClosed ?? false);
  const [layer, setLayer] = useState<KeymapLayer>("base");
  const [picked, setPicked] = useState<KeyAt | null>(null);
  const [refused, setRefused] = useState<number | null>(null);
  // Another key of it says how it runs, on a keyboard where that is one for all.
  const [play, setPlay] = useState<Play>(() => {
    const other = keysOf(kb, draft, slot)[0]?.action;
    return other && oneWay(kb.limits.macroBudget) ? { mode: other.mode, count: other.count } : { mode: "once", count: 2 };
  });
  /** The keys before one was chosen here: choosing another puts them back. */
  const before = useRef({ draft, chosen, saved });
  if (before.current.saved !== saved) before.current = { draft, chosen, saved };
  const head = useRef<HTMLHeadingElement>(null);
  useEffect(() => head.current?.focus({ preventScroll: true }), []);

  // In a small window the drawing fills it: what the key does now comes into
  // view, above the save bar.
  const about = useRef<HTMLDivElement>(null);
  const at = picked ? `${picked.layer}:${picked.led}` : refused;
  useEffect(() => {
    if (at !== null) about.current?.scrollIntoView({ block: "nearest" });
  }, [at]);

  const pick = (led: number | null, on: KeymapLayer = layer) => {
    setRefused(null);
    if (led === null) return;
    const k = keys.find((x) => x.led === led);
    if (!k || k.hid === FN_USAGE || fixed[on].includes(led)) return setRefused(led);
    if (picked) putBack(before.current.draft, before.current.chosen);
    playOn({ layer: on, led }, playing(slot, play), kb);
    setPicked({ layer: on, led });
    setLayer(on);
  };
  const drop = () => {
    putBack(before.current.draft, before.current.chosen);
    setPicked(null);
  };
  const how = (next: Play) => {
    setPlay(next);
    if (picked) playOn(picked, playing(slot, next), kb);
  };

  const cap = picked ? `${picked.layer === "fn" ? "Fn + " : ""}${nameOf(picked.led)}` : "";
  const hid = picked ? (keys.find((k) => k.led === picked.led)?.hid ?? 0) : 0;
  const was = picked ? before.current.draft[picked.layer][picked.led] : undefined;
  const view = picked
    ? viewOf(was, actions, before.current.chosen, { keyboard: recordId, ...picked, saved: saved?.[picked.layer][picked.led] })
    : null;
  const stuck = !!picked && pinned[picked.layer].includes(picked.led);

  /** What the key does now, as it is about to stop. */
  const now = (): ReactNode => {
    if (!picked) return null;
    if (was?.kind === "macro") {
      const name = actionText({ ...was, mode: "once", count: 1 }, catalog, t, names, layout, ready);
      return was.slot === slot ? null : t("mc.key.nowMacro", { key: cap, name });
    }
    if (was) return t("mc.key.now", { key: cap, what: view ? actionSays(view, t) : actionText(was, catalog, t, names, layout, ready) });
    if (picked.layer === "fn") return t("mc.key.fn", { key: cap });
    if (!isEveryday(hid)) return t("mc.key.own", { key: cap });
    return (
      <span className="flex flex-wrap items-center gap-x-3 gap-y-2 text-ink">
        <AlertTriangle size={15} className="shrink-0 text-warn" aria-hidden />
        <span className="min-w-0">{typesSomething(hid) ? t("act.warn.letter", { key: cap }) : t("act.warn.daily")}</span>
        {fnOpen && !fixed.fn.includes(picked.led) && (
          <button type="button" className="btn-secondary btn-sm" onClick={() => pick(picked.led, "fn")} data-key-fn>
            {t("act.warn.fn", { key: nameOf(picked.led) })}
          </button>
        )}
      </span>
    );
  };

  return (
    <div className="flex flex-col gap-4" data-key-step={at ?? ""}>
      <div className="flex flex-wrap items-end justify-between gap-x-6 gap-y-2">
        <div className="flex flex-col gap-1">
          <h2 ref={head} tabIndex={-1} className="km-title outline-none">
            {t("mc.key.title")}
          </h2>
          <p className="max-w-[80ch] text-[14px] text-ink-2">{t(fnOpen ? "mc.key.body" : "mc.key.bodyNoFn")}</p>
        </div>
        {fnOpen && (
          <Tabs
            label={t("mc.key.title")}
            value={layer}
            onChange={setLayer}
            options={[
              { value: "base", label: t("mc.key.alone") },
              { value: "fn", label: t("mc.key.withFn") },
            ]}
          />
        )}
      </div>
      <KeysPlate
        kb={kb}
        layer={layer}
        catalog={catalog}
        ready={ready}
        selected={picked?.layer === layer ? picked.led : null}
        // The chosen key again, or the empty plate: it stays.
        onSelect={(led) => pick(led)}
      />
      <div ref={about} className="flex scroll-mb-28 flex-col gap-4">
        <div className="flex min-h-[44px] flex-col gap-3" role="status">
          {refused !== null && (
            <p className="text-[13px] text-warn" data-key-refused>
              {keys.find((k) => k.led === refused)?.hid === FN_USAGE ? t("km.fnLocked") : t(builtin[layer].includes(refused) ? "mc.key.builtin" : "mc.key.fixed")}
            </p>
          )}
          {picked && <div className="text-[14px] text-ink-2" data-key-now>{now()}</div>}
          {stuck && <p className="text-[13px] text-warn">{t("mc.key.pinned", { key: cap })}</p>}
        </div>
        {picked && (
          <div className="flex flex-col gap-2">
            <h3 className="text-[14px] font-semibold">{t("km.play")}</h3>
            <PlayMode value={play} onChange={how} support={kb.limits.keyActions} label={t("km.play")} />
            {oneWay(kb.limits.macroBudget) && keysOf(kb, draft, slot).length > 1 && <p className="text-[13px] text-ink-2">{t("km.play.oneWay")}</p>}
          </div>
        )}
        <div className="flex flex-wrap gap-2">
          {picked && (
            <button type="button" className="btn-secondary" onClick={drop} data-key-drop>
              {t("mc.key.drop", { key: cap })}
            </button>
          )}
          <button type="button" className="btn-secondary" onClick={onLeave} data-key-leave>
            <ArrowLeft size={15} strokeWidth={1.6} aria-hidden />
            {leave(!!picked)}
          </button>
        </div>
      </div>
    </div>
  );
}
