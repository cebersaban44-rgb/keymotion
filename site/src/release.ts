// The version the site names beside its downloads: the app's own, from
// app/package.json, which tools/release/prepare.mjs bumps at release. So a
// published site never shows another version than the one it offers.
import app from "../../app/package.json";

export const VERSION: string = app.version;

/** The release notes page, in each site language. */
export function releaseNotesPath(prefix: string): string {
  return `/keymotion/${prefix}about/release-notes/`;
}
