// What the Profiles page says about the settings on the keyboard now.
//
// No imports but types: tools/profiles.test.mjs runs this file in Node.

import type { ProfileInfo } from "../bindings/ProfileInfo";
import type { ProfilePart } from "../bindings/ProfilePart";
import type { ProfilesState } from "../bindings/ProfilesState";

/** The keyboard has other settings than `p`, one of the user's profiles.
 *  Not said while only its light differs and the app doesn't know which one
 *  the keyboard has. */
export function othersOnKeyboard(p: ProfileInfo, current: ProfilesState["current"]): boolean {
  if (p.builtIn || p.onKeyboard || p.otherModel) return false;
  return p.toWrite.some((part) => part !== "lighting" || current.lighting);
}

/** `p` holds `part` just as the keyboard has it now. */
const holds = (p: ProfileInfo, part: ProfilePart): boolean =>
  !p.otherModel &&
  p[part] !== null &&
  !p.toWrite.includes(part) &&
  !p.absent.includes(part) &&
  !(part === "screen" && !p.screen?.inLibrary);

/** Changing to `p` replaces something no profile has: it can't be brought
 *  back later. What is at its factory state can. */
export function losesCurrent(p: ProfileInfo, state: Pick<ProfilesState, "profiles" | "factory">): boolean {
  const all = [...state.profiles, state.factory];
  return p.toWrite.some((part) => !all.some((q) => holds(q, part)));
}
