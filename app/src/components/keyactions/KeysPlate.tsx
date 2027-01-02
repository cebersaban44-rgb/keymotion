// The keyboard with what its keys do, on one layer: to choose a key on Key
// mapping, and the key that runs a macro on Macros.

import { Keyboard } from "lucide-react";
import { useMemo } from "react";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { KeymapCatalog } from "../../bindings/KeymapCatalog";
import type { KeymapLayer } from "../../bindings/KeymapLayer";
import { useT } from "../../lib/i18n";
import { actionSays, useActions, viewOf } from "../../lib/keyActions";
import { FN_USAGE, sameAction, useKeymap } from "../../lib/keymap";
import { actionShort, actionText } from "../../lib/keymapLabels";
import { NO_KEYS, useMacroNames } from "../../lib/keyNames";
import { layoutLabel, useLayout } from "../../lib/layout";
import type { ReadyShortcut } from "../../lib/windowsShortcuts";
import { KeyboardView, type Legend } from "../KeyboardView";
import { ActionIcon } from "./ActionIcon";

export function KeysPlate({
  kb,
  layer,
  catalog,
  ready,
  selected,
  onSelect,
  asked = null,
  off = false,
}: {
  kb: KeyboardInfo;
  layer: KeymapLayer;
  catalog: KeymapCatalog | null;
  ready: ReadyShortcut[];
  selected: number | null;
  onSelect: (led: number | null) => void;
  /** The key to press now, or the one whose row is pointed at. */
  asked?: number | null;
  /** No key can be chosen for now: a macro is being recorded. */
  off?: boolean;
}) {
  const t = useT();
  const actions = useActions((s) => s.state);
  const chosen = useKeymap((s) => s.chosen);
  const recordId = useKeymap((s) => s.recordId);
  const draft = useKeymap((s) => s.draft[layer]);
  const saved = useKeymap((s) => s.saved?.[layer] ?? null);
  const fixed = useKeymap((s) => s.fixed[layer]);
  const builtin = useKeymap((s) => s.builtin[layer]);
  const keys = kb.geometry?.keys ?? NO_KEYS;
  const names = useMacroNames();
  const layoutMap = useLayout((s) => s.map);

  // Reassigned keys get an orange edge (a red one when turned off), keys
  // not saved yet a dot; the change count is in the bar below.
  const { legends, classes } = useMemo(() => {
    const layout = (hid: number) => layoutLabel(layoutMap, hid);
    const legends: Record<number, Legend> = {};
    const classes: Record<number, string> = {};
    for (const k of keys) {
      const a = draft[k.led];
      const cls: string[] = [];
      if (fixed.includes(k.led)) {
        // Set in another program, or the keyboard's own function: shown as
        // such, not editable.
        const own = builtin.includes(k.led);
        legends[k.led] = { main: own ? "ƒ" : "•••", text: t(own ? "km.builtin.title" : "km.fixed.title"), sub: k.label };
        classes[k.led] = own ? "is-locked" : "is-mapped is-locked";
        continue;
      }
      const view = viewOf(a, actions, chosen, { keyboard: recordId, layer, led: k.led, saved: saved?.[k.led] });
      if (view) {
        legends[k.led] = { main: <ActionIcon job={view.job} size={16} />, text: actionSays(view, t), sub: k.label };
        cls.push(view.on ? "is-mapped" : "is-mapped is-rest");
      } else if (a) {
        legends[k.led] = {
          main: actionShort(a, catalog, layout, ready),
          text: actionText(a, catalog, t, names, layout, ready),
          sub: k.label,
        };
        cls.push(a.kind === "disabled" ? "is-blocked" : "is-mapped");
      }
      if (k.led === asked) cls.push("is-asked");
      if (k.hid === FN_USAGE) cls.push("is-locked");
      else if (saved && (!sameAction(a, saved[k.led]) || (view?.slot != null && view.slot in chosen)))
        cls.push("is-pending");
      if (cls.length) classes[k.led] = cls.join(" ");
    }
    return { legends, classes };
  }, [keys, recordId, layer, draft, saved, fixed, builtin, catalog, ready, t, names, layoutMap, actions, chosen, asked]);

  const selectedSet = useMemo(() => new Set(selected === null ? [] : [selected]), [selected]);

  return (
    <section
      onPointerDown={(e) => {
        if (!(e.target as HTMLElement).closest(".kb-key")) onSelect(null);
      }}
      className={`dev ${off ? "opacity-45" : ""}`}
      inert={off}
    >
      {kb.geometry && (
        <div className="dev-plate">
          <KeyboardView
            geometry={kb.geometry}
            battery={kb.battery?.percent ?? null}
            connection={kb.connection}
            modelId={kb.modelId}
            look="plain"
            legends={legends}
            keyClass={classes}
            selected={selectedSet}
            tool="select"
            onKeyAction={(led, action) => {
              if (action === "press") onSelect(led === selected ? null : led);
            }}
          />
        </div>
      )}
      <div className="dev-live">
        <span className="flex items-center gap-2">
          <Keyboard size={13} />
          {t(layer === "base" ? "km.layer.base.caption" : "km.layer.fn.caption")}
        </span>
      </div>
    </section>
  );
}
