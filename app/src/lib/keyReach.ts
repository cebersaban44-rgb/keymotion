// Which key codes a keyboard's own report can carry to Windows over the
// cable. No runtime imports: tools/key-reach.test.mjs runs this file as it is.
import type { KeyActionInfo } from "../bindings/KeyActionInfo";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";

/** F13 and F24, as HID usages. */
export const F13 = 0x68;
export const F24 = 0x73;

/** What there is to say about F13–F24 on a keyboard: they don't arrive over
 *  the cable, and nothing is known about its other connections; or they
 *  arrive over 2.4 GHz and Bluetooth only. */
export type ReachNote = "not-wired" | "only-wireless";

/**
 * What to say about key `code` (F13–F24) on `kb`; `null` when there is
 * nothing to say: it can arrive, or Windows doesn't tell (`topKey`).
 *
 * All three connections were measured on the AK980 PRO with firmware 1.06
 * only (2026-12-12), so only there do 2.4 GHz and Bluetooth come up, also
 * while it is connected that way.
 */
export function reachNote(kb: Pick<KeyboardInfo, "modelId" | "protocol" | "connection" | "topKey">, code: number): ReachNote | null {
  const measured = kb.modelId === "ajazz-ak980-pro" && kb.protocol === "sonix-ff13";
  if (kb.connection !== "usb") return measured ? "only-wireless" : null;
  if (kb.topKey === undefined || code <= kb.topKey) return null;
  return measured ? "only-wireless" : "not-wired";
}

/** The F13–F24 an action sends, if it does. */
export function farKey(action: KeyActionInfo | undefined): number | null {
  return action?.kind === "key" && action.code >= F13 && action.code <= F24 ? action.code : null;
}
