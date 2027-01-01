// The keys that do something: this keyboard's quick actions and Windows
// shortcuts, on both layers, in the order of the keys.

import { Keyboard, Pencil, Trash2, TriangleAlert, Undo2 } from "lucide-react";
import type { KeyActionInfo } from "../../bindings/KeyActionInfo";
import type { KeyGeo } from "../../bindings/KeyGeo";
import type { KeymapLayer } from "../../bindings/KeymapLayer";
import { useT, type MessageKey } from "../../lib/i18n";
import { actionSays, siteName, useActions, viewOf, type KeyActionView, type KeyAt, type NewActions } from "../../lib/keyActions";
import { LAYERS, sameAction, useKeymap, type Layers } from "../../lib/keymap";
import { readyShortcut, type ReadyShortcut } from "../../lib/windowsShortcuts";
import type { ActionsState } from "../../bindings/ActionsState";
import { Toggle } from "../controls";
import { ActionIcon } from "./ActionIcon";

export interface ActionRow {
  layer: KeymapLayer;
  led: number;
  /** The key's cap, "Fn + " before it on that layer. */
  cap: string;
  /** A quick action, or one of Windows' own shortcuts. */
  view: KeyActionView | null;
  ready: ReadyShortcut | null;
  /** Not on the keyboard yet. */
  unsaved: boolean;
  /** Taken off the key, not saved yet. */
  gone: boolean;
  /** Gone, and the key gets something else, not its default. */
  replaced?: boolean;
}

export function actionRows(
  keys: readonly KeyGeo[],
  {
    recordId,
    draft,
    saved,
    chosen,
  }: { recordId: string | null; draft: Layers; saved: Layers | null; chosen: NewActions },
  state: ActionsState | null,
  ready: readonly ReadyShortcut[],
): ActionRow[] {
  const of = (a: KeyActionInfo | undefined, on: KeyAt) => {
    const view = viewOf(a, state, chosen, on);
    const known = a && !view ? (readyShortcut(ready, a) ?? null) : null;
    return view || known ? { view, ready: known } : null;
  };
  return LAYERS.flatMap((layer) =>
    keys.flatMap((k): ActionRow[] => {
      const now = draft[layer][k.led];
      const was = saved?.[layer][k.led];
      const at = { layer, led: k.led, cap: `${layer === "fn" ? "Fn + " : ""}${k.label || "␣"}` };
      const on = { keyboard: recordId, layer, led: k.led, saved: was };
      const own = of(now, on);
      if (own) return [{ ...at, ...own, unsaved: !sameAction(now, was), gone: false }];
      const before = of(was, on);
      return before ? [{ ...at, ...before, unsaved: true, gone: true, replaced: now !== undefined }] : [];
    }),
  );
}

/** The action is here, but the key does not have it yet: from a backup, or
 *  the write failed. Until it is saved the key does nothing. */
export const waits = (r: ActionRow): boolean => r.unsaved && !r.gone && r.view?.slot != null && !!r.view.job;

const kindOf = (v: KeyActionView): MessageKey =>
  v.job?.kind === "path"
    ? v.job.folder
      ? "act.list.folder"
      : "act.list.file"
    : v.job?.kind === "web"
      ? "act.list.site"
      : v.job?.kind === "text"
        ? "act.list.text"
      : v.job?.kind === "focus"
        ? "act.focus.help"
        : "act.list.program";

/** What the row calls it: a text by its first words. */
function nameOf(v: KeyActionView, t: ReturnType<typeof useT>): string {
  if (v.locked) return t("act.list.text");
  if (v.job?.kind === "focus") return t("act.focus");
  if (v.job?.kind === "text") return `“${v.job.text}”`;
  return v.name || actionSays(v, t);
}

/** What it really opens, where the name alone does not say it: an action
 *  that came with a backup has the name its maker gave it. */
function targetOf(v: KeyActionView): string | null {
  if (v.job?.kind === "path") return v.job.path;
  if (v.job?.kind === "web") return siteName(v.job.url) === v.name ? null : v.job.url;
  if (v.job?.kind === "app") return v.on ? null : v.job.id;
  return null;
}

export function ActionList({
  rows,
  fresh,
  onTry,
  onEdit,
  onSwitch,
  onAgain,
  onHover,
}: {
  rows: ActionRow[];
  /** `layer:led` of the row that was just set. */
  fresh: string | null;
  onTry: (row: ActionRow) => void;
  onEdit: (row: ActionRow) => void;
  onSwitch: (slot: number, on: boolean) => void;
  /** Ask Windows again for a shortcut another program had. */
  onAgain: () => void;
  onHover: (row: ActionRow | null) => void;
}) {
  const t = useT();
  const assign = useKeymap((s) => s.assign);
  const saved = useKeymap((s) => s.saved);
  const listening = useActions((s) => s.state?.listening);
  return (
    <ul className="-mx-2 flex flex-col gap-px" data-action-list>
      {rows.map((row) => {
        const { layer, led, cap, view, ready, gone, unsaved, replaced } = row;
        const id = `${layer}:${led}`;
        const off = !!view && !view.on;
        const name = ready ? t(ready.name) : nameOf(view!, t);
        const Ready = ready?.icon;
        const known = !!view?.job;
        const saveable = known && view.slot !== null && !unsaved && !gone;
        const target = view && !gone ? targetOf(view) : null;
        const refused = !!view?.refused && !gone && !unsaved;
        const warn = (view?.missing || refused) && !gone;
        const sub = gone
          ? t(replaced ? "act.list.replaced" : "act.list.gone")
          : view?.newer
            ? t(view.locked ? "act.list.locked" : "act.list.newer")
            : view && !view.job
              ? null
              : view?.missing
                ? t("act.list.missing")
                : refused
                  ? t("act.list.refused")
                  : waits(row)
                    ? t("act.list.waits")
                    : off
                      ? t("act.list.off")
                      : unsaved
                        ? t("act.list.unsaved")
                        : ready
                          ? t("act.list.keyboard")
                          : !view!.tried
                            ? t("act.list.tryOnce")
                            : t(kindOf(view!));
        return (
          <li
            key={id}
            className={`km-row ${gone ? "is-gone" : ""} ${off ? "is-off" : ""} ${fresh === id ? "is-fresh" : ""}`}
            data-action-row={id}
            onPointerEnter={() => onHover(row)}
            onPointerLeave={() => onHover(null)}
          >
            <span className="km-keychip num">{cap}</span>
            <span className="km-cap" aria-hidden>
              {Ready ? <Ready size={18} strokeWidth={1.8} /> : <ActionIcon job={view?.job ?? null} size={20} />}
            </span>
            <span className="min-w-0">
              <span className="km-row-name">{name}</span>
              {sub && (
                <span className={`flex items-center gap-1 text-[12px] ${warn ? "text-warn" : "text-ink-2"}`}>
                  {warn && <TriangleAlert size={13} className="shrink-0" aria-hidden />}
                  {sub}
                </span>
              )}
              {target && (
                <span className="block truncate text-[12px] text-ink-3" title={target} data-action-target>
                  {target}
                </span>
              )}
            </span>
            <span className="flex items-center gap-0.5">
              {gone ? (
                <button
                  type="button"
                  className="btn-secondary btn-sm"
                  onClick={() => assign(led, saved?.[layer][led] ?? { kind: "default" }, layer)}
                >
                  <Undo2 size={14} aria-hidden />
                  {t("act.list.undo")}
                </button>
              ) : (
                <>
                  {view && (view.locked || !view.newer) && (!known || view.missing) ? (
                    <button type="button" className="btn-secondary btn-sm" onClick={() => onEdit(row)}>
                      {t(known ? "act.list.again" : "act.list.choose")}
                    </button>
                  ) : refused ? (
                    <button type="button" className="btn-secondary btn-sm" onClick={onAgain} data-action-again>
                      {t("act.miss.again")}
                    </button>
                  ) : (
                    saveable && (
                      <button
                        type="button"
                        className={`${view.tried || off ? "btn-secondary" : "btn-primary"} btn-sm`}
                        disabled={off || listening === "failed"}
                        onClick={() => onTry(row)}
                        data-action-try
                      >
                        {t("act.list.try")}
                      </button>
                    )
                  )}
                  {!view?.newer && (
                    <button
                      type="button"
                      className="km-iconbtn"
                      aria-label={t("act.list.edit", { key: cap })}
                      title={t("act.list.edit", { key: cap })}
                      onClick={() => onEdit(row)}
                    >
                      <Pencil size={15} aria-hidden />
                    </button>
                  )}
                  <button
                    type="button"
                    className="km-iconbtn"
                    aria-label={t("act.list.remove", { key: cap })}
                    title={t("act.list.remove", { key: cap })}
                    onClick={() => assign(led, { kind: "default" }, layer)}
                    data-action-remove
                  >
                    <Trash2 size={15} aria-hidden />
                  </button>
                  <span className="ml-2 grid w-10 place-items-center">
                    {saveable ? (
                      <Toggle
                        label={t("act.list.switch", { key: cap, name })}
                        checked={view.on}
                        onChange={(on) => onSwitch(view.slot!, on)}
                      />
                    ) : (
                      ready && <Keyboard size={16} className="text-ink-3" aria-hidden />
                    )}
                  </span>
                </>
              )}
            </span>
          </li>
        );
      })}
    </ul>
  );
}
