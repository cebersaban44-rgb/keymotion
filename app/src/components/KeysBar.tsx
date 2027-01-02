// The save bar of Key mapping and Macros. It is the same on both: it counts
// what waits on either page, and saves, reverts and undoes it together
// (lib/keysAndMacros.ts).

import { useEffect, useState } from "react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { useBeforeSave } from "../lib/beforeSave";
import type { SaveOptions } from "../lib/errors";
import { listOf, useT } from "../lib/i18n";
import { useKeymap } from "../lib/keymap";
import { dropPending, goBack, pendingOf, saveKeysAndMacros, useCanGoBack, useSaving, type KeyAt } from "../lib/keysAndMacros";
import { useMacros } from "../lib/macros";
import { useRecorder } from "../lib/recorder";
import { useApp } from "../lib/store";
import { ActionBar } from "./ActionBar";

export function KeysBar({
  kb,
  page,
  nameOf,
  only,
  quiet,
  onDropped,
  onSaved,
}: {
  kb: KeyboardInfo;
  page: "keymap" | "macros";
  /** What a key is called, "Fn + " before it on that layer. */
  nameOf: (at: KeyAt) => string;
  /** The one change there is, in words. */
  only?: string | null;
  quiet?: boolean;
  /** After "Revert" or "Undo". */
  onDropped?: () => void;
  onSaved?: () => void;
}) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const macros = useMacros();
  const keys = useKeymap();
  const recording = useRecorder((s) => s.take !== null);
  const back = useBeforeSave((s) => s.back);
  const canGoBack = useCanGoBack();
  const p = pendingOf(kb, t, macros, keys, nameOf);
  const { running, failed } = useSaving();
  const loaded = keys.saved !== null && keys.recordId === kb.recordId;
  const usb = kb.connection === "usb" && kb.hasCommandChannel;
  const counted = [
    p.macros > 0 ? t("bar.n.macros", { count: p.macros }) : null,
    p.keys > 0 ? t("bar.n.keys", { count: p.keys }) : null,
  ].filter((x): x is string => !!x);
  const changes =
    counted.length === 2
      ? t("bar.changed", { list: listOf(counted, locale) })
      : p.macros > 0
        ? t("bar.macrosChanged", { count: p.macros })
        : p.keys > 0
          ? (only ?? t("bar.keysChanged", { count: p.keys }))
          : null;
  const unplugged = !usb && p.cable && kb.connection !== "usb";
  // The bar says now why the last save failed: not again on the other page.
  useEffect(() => {
    if (failed) useSaving.setState({ failed: null });
  }, [failed]);
  // The keys that got a macro with the last save: the first one is named.
  const [played, setPlayed] = useState<string | null>(null);
  const save = async (opts?: SaveOptions) => {
    const first = p.played[0];
    await saveKeysAndMacros(kb, t, opts);
    setPlayed(first ? t("bar.macroTry", { key: nameOf(first) }) : null);
    onSaved?.();
  };
  return (
    <ActionBar
      changes={changes}
      unsure={p.unsure}
      local={p.local && !unplugged}
      // Half a recording is not a macro yet.
      blocked={recording ? t("rec.first") : (p.blocked ?? (unplugged ? t("unsaved.needsUsb") : null))}
      canSave={(usb || !p.cable) && loaded && !recording}
      running={running !== null}
      failed={failed}
      onSave={save}
      onRevert={() => {
        dropPending();
        onDropped?.();
      }}
      onBack={
        canGoBack
          ? () => {
              goBack();
              onDropped?.();
            }
          : undefined
      }
      back={back}
      step={page}
      quiet={quiet && !recording}
      saved={played}
    />
  );
}
