// When a reminder is on after it was edited, and which time to offer for one
// that passed. Kept apart from the page, so that the tests need no window
// (tools/reminder-rules.test.mjs).

import type { Reminder } from "../bindings/Reminder";
import type { ReminderWhen } from "../bindings/ReminderWhen";

const MINUTE = 60_000;
/** One that passed less than this ago is offered again shortly. */
const JUST_NOW = 60 * MINUTE;
const SOON = 5 * MINUTE;

/** A one-time reminder's time is over. The fields know minutes, so a time in
 *  the minute that runs now still goes off, at once (reminders.rs `clean`). */
export const passed = (when: ReminderWhen, now: number) => when.kind === "once" && when.at + MINUTE <= now;

/** Whether `r` is on once it is saved. `before` is the reminder as it was (none
 *  for a new one), `chosen` what the user set the switch beside "Save" to.
 *
 *  A one-time reminder that is off and gets another time, one still ahead, is on
 *  again: also when the user had turned it off, and when it was a repeating one
 *  before (owner's wish, 2027-01-02). A repeating one that is off stays off,
 *  unless it was a one-time one that had gone off. The page says which beside
 *  "Save", with the switch there. */
export function onWhenSaved(before: Reminder | null, r: Reminder, chosen: boolean | null, now: number): boolean {
  if (chosen !== null || r.enabled || !before) return chosen ?? r.enabled;
  const was = before.when;
  if (r.when.kind === "once") return !passed(r.when, now) && !(was.kind === "once" && was.at === r.when.at);
  return was.kind === "once" && was.at <= now;
}

/** Another time for a one-time reminder whose time `at` passed: in five minutes
 *  if that was within the hour, else when its clock time comes next. */
export function offeredTime(at: number, now: number): number {
  if (now - at < JUST_NOW) return Math.ceil((now + SOON) / MINUTE) * MINUTE;
  const then = new Date(at);
  const next = new Date(now);
  next.setHours(then.getHours(), then.getMinutes(), 0, 0);
  if (next.getTime() <= now) next.setDate(next.getDate() + 1);
  return next.getTime();
}
