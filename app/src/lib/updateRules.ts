// When the update dialog is on screen. One rule for the dialog and for the
// page behind it, which can't be used while it is open (App.tsx): a page kept
// out of reach by a dialog that isn't drawn can't be left.

import type { UpdateStatus } from "../bindings/UpdateStatus";

/** Whether the dialog has something to show for `status`. */
const shows = (status: UpdateStatus) => status.kind !== "idle" && status.kind !== "upToDate" && status.kind !== "checking";

/** The dialog is drawn: it was asked for, and there is something to show. */
export function dialogShows(asked: boolean, status: UpdateStatus | undefined): boolean {
  return asked && status !== undefined && shows(status);
}

/** Whether an open dialog stays asked for when the state becomes `status`:
 *  over a second look, not once there is nothing to install. */
export function dialogStays(asked: boolean, status: UpdateStatus): boolean {
  return asked && (shows(status) || status.kind === "checking");
}
