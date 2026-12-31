// What Windows starts at sign-in (tray.rs): Keymotion, or only its look for
// new messages (look.rs).
//
// No imports but types: tools/background.test.mjs runs this file in Node.

import type { BackgroundSettings } from "../bindings/BackgroundSettings";

/** Keymotion starts with Windows. Turned off in Task Manager, it doesn't. */
export const startsWithWindows = (s: BackgroundSettings) => s.startWithWindows && !s.startTurnedOff;

/** The settings with the look for new messages on, or null when there is
 *  nothing to offer: it is on, Keymotion starts with Windows anyway, or only
 *  Windows' own settings can change it. */
export function withLook(s: BackgroundSettings): BackgroundSettings | null {
  if (s.lookAtSignIn || startsWithWindows(s) || s.startLocked) return null;
  return { ...s, startWithWindows: false, lookAtSignIn: true };
}
