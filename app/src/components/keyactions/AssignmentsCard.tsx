// "Your assignments": every key that isn't at its default, on both layers and
// whatever it does, each with a button that takes it off. What is taken off
// stays in the list, struck through, until it is saved.

import type { KeyGeo } from "../../bindings/KeyGeo";
import type { KeymapCatalog } from "../../bindings/KeymapCatalog";
import type { KeymapLayer } from "../../bindings/KeymapLayer";
import { assignmentsOf, kindOfAssignment, type Assignment, type AssignmentKind } from "../../lib/assignments";
import { useT, type MessageKey } from "../../lib/i18n";
import { actionSays, useActions, viewOf } from "../../lib/keyActions";
import { sameAction, useKeymap } from "../../lib/keymap";
import { actionText, type MacroNames } from "../../lib/keymapLabels";
import { takeBack } from "../../lib/keysAndMacros";
import { useLayoutLabel } from "../../lib/layout";
import { useMacros } from "../../lib/macros";
import type { ReadyShortcut } from "../../lib/windowsShortcuts";

const KIND: Record<AssignmentKind, MessageKey> = {
  key: "km.kind.key",
  shortcut: "km.kind.shortcut",
  media: "km.cat.media",
  mouse: "km.cat.mouse",
  macro: "km.cat.macro",
  action: "km.kind.action",
  off: "km.disabled.hint",
};

export function AssignmentsCard({
  keys,
  nameOf,
  catalog,
  ready,
  macroNames,
  selected,
  onOpen,
}: {
  keys: readonly KeyGeo[];
  nameOf: (led: number) => string;
  catalog: KeymapCatalog | null;
  ready: readonly ReadyShortcut[];
  macroNames: MacroNames;
  selected: { layer: KeymapLayer; led: number } | null;
  /** The row was clicked: show its key. */
  onOpen: (row: Assignment, kind: AssignmentKind) => void;
}) {
  const t = useT();
  const layout = useLayoutLabel();
  const actions = useActions((s) => s.state);
  const { recordId, draft, saved, fixed, pinned, chosen, assign } = useKeymap();
  const macros = useMacros();
  if (!saved) return null;
  const rows = assignmentsOf(
    keys.map((k) => k.led),
    { draft, saved, fixed, pinned },
    sameAction,
  );
  const count = rows.filter((r) => !r.gone).length;
  return (
    <section className="card flex flex-col gap-2 p-5" aria-labelledby="km-mine" data-assignments={count}>
      <div className="flex items-baseline justify-between gap-3">
        <h2 id="km-mine" className="eyebrow">
          {t("km.mine.title")}
        </h2>
        {count > 0 && <span className="num text-[12px] text-ink-2">{t("km.mine.count", { count })}</span>}
      </div>
      {rows.length === 0 ? (
        <p className="text-[13px] text-ink-2">{t("km.mine.empty")}</p>
      ) : (
        <ul className="-mx-2 flex max-h-[292px] flex-col gap-px overflow-y-auto">
          {rows.map((row) => {
            const { layer, led, action, gone, unsaved } = row;
            const view = viewOf(action, actions, chosen, { keyboard: recordId, layer, led, saved: saved[layer][led] });
            const kind = kindOfAssignment(action, !!view);
            const cap = `${layer === "fn" ? "Fn + " : ""}${nameOf(led)}`;
            const here = selected?.layer === layer && selected.led === led;
            // The save stopped after the keys: its macro isn't there yet.
            const waits = !unsaved && action.kind === "macro" && !!macros.draft[action.slot] && !macros.saved?.[action.slot];
            // No macro to run at all: nothing else says why the key is dead.
            const lost = !gone && action.kind === "macro" && macros.saved !== null && !macros.draft[action.slot] && !macros.fixed.some((m) => m.slot === action.slot);
            const button = t(gone ? "unsaved.cancel" : "km.mine.remove");
            return (
              <li
                key={`${layer}:${led}`}
                className={`km-row is-slim ${gone ? "is-gone" : ""}`}
                aria-current={here || undefined}
                data-assignment={`${layer}:${led}`}
              >
                <button type="button" className="km-row-open" onClick={() => onOpen(row, kind)}>
                  <span className="km-keychip num">{cap}</span>
                  <span className="min-w-0">
                    <span className="km-row-name text-[14px]">
                      {view ? actionSays(view, t) : actionText(action, catalog, t, macroNames, layout, ready)}
                    </span>
                    <span className="block text-[12px] text-ink-2">
                      {gone ? t("km.mine.gone") : unsaved || (view?.slot != null && view.slot in chosen) ? `${t(KIND[kind])} · ${t("km.legend.pending")}` : t(KIND[kind])}
                    </span>
                    {lost && <span className="block text-[12px] text-warn">{t("km.mine.noMacro")}</span>}
                    {waits && <span className="block text-[12px] text-warn">{t("mc.waits")}</span>}
                  </span>
                </button>
                <button
                  type="button"
                  className="btn-secondary btn-sm"
                  aria-label={`${button}: ${cap}`}
                  onClick={() => (gone ? takeBack({ layer, led }) : assign(led, { kind: "default" }, layer))}
                  data-assignment-remove={gone ? "undo" : ""}
                >
                  {button}
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
