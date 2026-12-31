// What the page shows while Keymotion waits for a keyboard's cable
// (pages/Welcome.tsx, components/ConnectGuide.tsx), and the order its
// pictures move in.
//
// Only types are imported: tools/connect.test.mjs runs this file in Node.

import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";

/** An unknown device, as far as these rules look at it. */
export type Device = Pick<UnsupportedKeyboard, "id" | "receiver" | "receiverOf">;

/** Connected over Bluetooth (the id's bus, "0C45:FEFE:bluetooth"). */
export const overBluetooth = (k: Pick<Device, "id">) => k.id.endsWith(":bluetooth");

/** A keyboard on the cable that Keymotion doesn't drive. */
export const unknownOnCable = (k: Device) => !k.receiver && !overBluetooth(k);

export interface ConnectView<T extends Device> {
  /** Keyboards on the cable that Keymotion doesn't know: their own cards. */
  keyboards: T[];
  /** The steps to the cable: for whom, or for nothing seen yet (`null`).
   *  `undefined`: no steps, a keyboard is on the cable already. */
  steps: { kind: "receiver" | "bluetooth"; device: T } | null | undefined;
  /** A receiver beside the one the page is about: a line of its own. */
  receiverToo: boolean;
}

/** What to show with no keyboard to drive. `list`: every unknown device;
 *  `elsewhere`: a keyboard on the cable has a card of another kind (an
 *  AK980 PRO on a new firmware). */
export function connectView<T extends Device>(list: readonly T[], elsewhere = false): ConnectView<T> {
  const keyboards = list.filter(unknownOnCable);
  const receivers = list.filter((k) => k.receiver);
  if (keyboards.length > 0 || elsewhere) return { keyboards, steps: undefined, receiverToo: receivers.length > 0 };
  // A keyboard over Bluetooth says its own name, a receiver hardly ever does.
  const radio = list.find(overBluetooth);
  if (radio) return { keyboards, steps: { kind: "bluetooth", device: radio }, receiverToo: receivers.length > 0 };
  const receiver = receivers.find((k) => k.receiverOf) ?? receivers[0];
  return { keyboards, steps: receiver ? { kind: "receiver", device: receiver } : null, receiverToo: false };
}

/** The keyboard that came onto the cable while its steps were on screen:
 *  the page says it was found. One that was there before, or that came while
 *  nobody was asked for it, needs no word. */
export function arrived(
  before: readonly Pick<KeyboardInfo, "key" | "connection">[],
  after: readonly Pick<KeyboardInfo, "key" | "connection">[],
  asked: boolean,
): string | null {
  const wired = (list: typeof before) => list.find((k) => k.connection === "usb")?.key ?? null;
  return asked && wired(before) === null ? wired(after) : null;
}

/** One beat of the pictures, in milliseconds. */
export const BEAT_MS = 1100;
const BEATS = 5;
const ROUNDS = 3;
/** The beat they rest on: three rounds, then the cable in and the switch on
 *  USB. */
export const REST = BEATS * ROUNDS;

export interface Beat {
  /** 0: nothing is plugged in; 1: the cable is; 2: the switch is on USB too. */
  frame: 0 | 1 | 2;
  /** The step that is moving now. */
  step: 1 | 2 | null;
}

/** What the pictures show on beat `n`. */
export function beat(n: number): Beat {
  if (n >= REST) return { frame: 2, step: null };
  const at = n % BEATS;
  return { frame: at === 0 ? 0 : at === 1 ? 1 : 2, step: at < 2 ? 1 : 2 };
}
