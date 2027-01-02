// Which message a backend error gets (lib/errors.ts shows it): the
// backend's error text is technical and English, and each rule below picks
// the translated message that says what happened and what to do, with the
// numbers the message takes from the original text.
//
// No imports: tools/aa-ui.test.mjs runs this file in Node.

import type { MessageKey, MessageVars } from "./i18n";

/** A pattern, its message, and the numbers the message takes from the
 *  original text. */
type Rule = [RegExp, MessageKey, ((raw: string) => MessageVars | undefined)?];

/** "screen upload cancelled after 399 of 586 parts": how far it got. */
export function uploadCancelledAt(raw: string): { done: number; total: number } | null {
  const m = /screen upload cancelled after (\d+) of (\d+) parts/i.exec(raw);
  return m ? { done: Number(m[1]), total: Number(m[2]) } : null;
}

/** "a screen upload stopped part-way; no commands for another 4200 ms":
 *  the wait in whole seconds, at least 1. */
export function uploadWaitSeconds(raw: string): number | null {
  const m = /no commands for another (\d+) ms/i.exec(raw);
  return m ? Math.max(1, Math.ceil(Number(m[1]) / 1000)) : null;
}

/** "3 macros with 200 steps take 812 bytes; the keyboard takes 512": the
 *  bytes needed and the keyboard's memory. */
export function macroBytes(raw: string): { bytes: number; limit: number } | null {
  const m = /take (\d+) bytes; the keyboard takes (\d+)/i.exec(raw);
  return m ? { bytes: Number(m[1]), limit: Number(m[2]) } : null;
}

/** "the keyboard is on profile 2, and this belongs to profile 1". */
export function otherProfile(raw: string): { now: number; wanted: number } | null {
  const m = /on profile (\d+), and this belongs to profile (\d+)/i.exec(raw);
  return m ? { now: Number(m[1]), wanted: Number(m[2]) } : null;
}

/** The first number in the text, as `{n}`. */
export function numberIn(raw: string): { n: number } | undefined {
  const m = /\d+/.exec(raw);
  return m ? { n: Number(m[0]) } : undefined;
}

/** "… may be playing on the keyboard (Ctrl, Shift)": the keys named. */
export function stuckKeys(raw: string): string | null {
  const m = /may be playing on the keyboard \(([^)]+)\)/i.exec(raw);
  return m ? m[1]!.trim() : null;
}

const RULES: Rule[] = [
  // Quick actions (actions/book.rs): the backend's own words, whole.
  [/^action file type:/i, "act.file.blocked", (raw) => ({ type: raw.split(":")[1]?.trim() || "?" })],
  [/^no room for another action$/i, "act.err.full"],
  [/^no shortcut left for another action$/i, "act.err.noShortcut"],
  [/^action address$/i, "act.web.bad"],
  [/^action path$/i, "act.err.path"],
  [/^action text$/i, "act.err.text"],
  [/^(action name$|no such action$|actions unavailable$|actions not saved)/i, "act.err.save"],
  // Before the cause, which has a message of its own (kb_core::spark).
  [/only a part of it was saved/i, "err.spark.partly"],
  // A survey answer (messages/mod.rs `answer`): stable codes, first, since
  // "survey offline: …" carries the network's own words ("timed out").
  [/^survey offline\b/i, "err.survey.offline"],
  [/^survey busy\b/i, "err.survey.busy"],
  [/^survey closed\b/i, "err.survey.closed"],
  [/^survey other account\b/i, "err.survey.otherAccount"],
  [/^survey too many\b/i, "err.survey.tooMany"],
  [/^survey (unknown|options|refused)\b/i, "err.survey.failed"],
  // Writing back to a reply (messages/mod.rs `write_back`): the same words
  // as an answer's, but for a report no longer kept.
  [/^answer offline\b/i, "err.survey.offline"],
  [/^answer busy\b/i, "err.survey.busy"],
  [/^answer too many\b/i, "err.survey.tooMany"],
  [/^answer gone\b/i, "err.answer.gone"],
  [/^answer (empty|refused)\b/i, "err.survey.failed"],
  // "04 xx": a modifier key looked held before a keymap or macro write
  // (device.rs `STUCK_KEYS`); nothing was written.
  [/a key looks held, so nothing was written/i, "err.stuckKey", (raw) => ({ keys: stuckKeys(raw) ?? "Ctrl" })],
  // A keyboard of AJAZZ's "AA" family (aa.rs, kb_core::aa): first, since
  // their texts carry the driver's own errors after a colon.
  [/the restore stopped while writing/i, "err.aa.restoreStopped"],
  [/the keyboard on the usb cable could not be read/i, "err.aa.notRead"],
  [/did not answer when it was opened; it is tried again later/i, "err.aa.reopenLater"],
  [/could not be backed up first, so nothing was restored/i, "err.aa.restoreNoBackup"],
  [/backup is not of the keyboard on the usb cable|backup is from another keyboard|backup is another keyboard's/i, "err.aa.otherKeyboard"],
  [/not a keyboard backup|backup not read|backup format \d+ is not known|backup damaged:/i, "err.aa.badBackup"],
  // It didn't answer, or has to be read again first (kb_core::aa): nothing
  // about it looked wrong.
  [
    /does not look as expected, so nothing is written:.*(?:no answer to command|read it again before writing|is read again before the next one|nothing has been read)/i,
    "aa.ro.notSane.unread",
  ],
  [/does not look as expected, so nothing is written/i, "err.aa.notSane"],
  [/no backup of the keyboard could be saved/i, "err.aa.noBackup"],
  // A keyboard that shows only its active profile (spark.rs, kb_core::spark).
  [/magnetic settings of \d+ keys changed after a|nothing is written to this keyboard any more/i, "aa.ro.magnetic.short"],
  [/another program changed the magnetic settings/i, "err.spark.others"],
  [/magnetic settings could not be compared after a save/i, "aa.ro.unproven.short"],
  [/own notes about this kind of keyboard can't be read/i, "aa.ro.notes.short"],
  [/from before the save were not stored/i, "err.spark.notKept"],
  [/a macro plays in one way on this keyboard/i, "err.spark.oneWay"],
  [/a macro that ends with a key held down|the macro never lets go of key/i, "err.spark.held"],
  // Shinetek's: a macro is on the key that plays it (kb-protocol
  // `shinetek::macros`, shinetek.rs).
  [/a macro has 1 to 60 steps on this keyboard/i, "err.st.macroKeys.most", () => ({ n: 30 })],
  [/a macro waits 31 seconds at most on this keyboard/i, "err.st.macroWait"],
  [/the macro lets go of key \S+ before pressing it/i, "err.st.macroLetsGo"],
  [/is not a key the maker's tool assigns/i, "err.st.noKey"],
  [/a key can become another key or a media key, nothing else/i, "err.st.onlyKeys"],
  [/a key can become another key, nothing else/i, "err.st.onlyAKey"],
  [/only the keys without Fn can be changed/i, "err.st.baseOnly"],
  [/lights that come by themselves can't be turned on/i, "err.alerts"],
  [/on this keyboard a macro presses keys only/i, "err.st.macroKeys"],
  [/on this keyboard a macro plays once or so many times/i, "err.st.macroPlays"],
  [/keys were painted in another program/i, "err.spark.painted"],
  [/macro is too long: there is room for \d+ more steps/i, "err.spark.room", numberIn],
  [/this keyboard has room for \d+ macros/i, "err.spark.slots", numberIn],
  [/^no answer to \[/i, "err.spark.silent"],
  [/keyboard does not know \[/i, "err.spark.unknown"],
  [/doesn't tell where its keys are/i, "err.spark.noDrawing"],
  [/keyboard is on profile \d+, and this belongs to profile/i, "err.spark.profile", (raw) => otherProfile(raw) ?? undefined],
  [/keyboard is switched to the other system/i, "err.spark.system"],
  [/settings changed while they were being read/i, "err.spark.changed"],
  [/does not report its effect colou?r/i, "err.aa.color"],
  [/screen upload cancelled after \d+ of \d+ parts/i, "err.aa.cancelled", (raw) => uploadCancelledAt(raw) ?? undefined],
  [/screen upload cancelled before it started/i, "err.aa.cancelledBefore"],
  [/screen upload stopped part-way; no commands for another/i, "err.aa.wait", (raw) => ({ seconds: uploadWaitSeconds(raw) ?? 5 })],
  // Why live lights are held back for a moment (aa.rs `LIVE_SETTLING`).
  [/just switched on or reset and ignores live lights/i, "err.aa.settling"],
  [/cannot repeat while the key is held/i, "err.aa.holdMacro"],
  [/macros with \d+ steps take \d+ bytes; the keyboard takes/i, "err.aa.macroMemory", (raw) => macroBytes(raw) ?? undefined],
  [/not supported on this keyboard/i, "err.aa.unsupported"],
  [/another keyboard was connected during the save/i, "err.otherKeyboard"],
  // A save made against keys or macros changed in another program meanwhile
  // (aa.rs `ERR_KEYS_CHANGED`, `ERR_MACROS_CHANGED`), one that would replace
  // a macro made there, and a per-app profile whose macros would.
  [/keys changed in another program since keymotion read them/i, "err.aa.keysChanged"],
  [/macros changed in another program since keymotion read them|macro slot \d+ holds another macro/i, "err.aa.macrosChanged"],
  [
    /macro \d+ on the keyboard was made in another program and is not replaced/i,
    "err.aa.macroElsewhere",
    (raw) => {
      const m = /macro (\d+) on the keyboard/i.exec(raw);
      return m ? { slot: Number(m[1]) } : undefined;
    },
  ],
  [/does not report its macros/i, "mc.closed.title"],
  [/the profile's macros were not loaded: they would replace a macro made in another program/i, "err.aa.profileMacros"],
  // The app stopped waiting (DeviceHandle::call): the keyboard is busy, a
  // screen upload most likely, and the request still waits its turn.
  [/keyboard did not answer in time/i, "err.busy"],
  [/would replace the keyboard's clock page; not acknowledged/i, "err.clockPage"],
  [/not with the keyboard simulator/i, "err.sim.start"],
  // Writes refused before anything was sent (device.rs `WriteBlock`).
  // A picture for another keyboard's screen, or longer than this one takes
  // (device.rs `upload_screen_now`).
  [/picture is for a screen of another size/i, "err.screen.otherSize"],
  [/picture has more frames than this keyboard takes/i, "err.screen.tooMany"],
  [/more than one keyboard on the usb cable/i, "err.several"],
  [/paused remotely for now/i, "err.paused"],
  // A model nobody tried: this way of writing waits for the test guide
  // (trial.rs). Its step is the backend's `UnlockStep`.
  [/not tried on this keyboard yet/i, "err.notTried"],
  [/what this step changed is not back yet/i, "err.notBack"],
  [/nothing is written to this kind of keyboard yet/i, "err.noWriter"],
  [/the test guide is at work on this keyboard/i, "err.guide"],
  [/the test guide stopped on this keyboard/i, "err.guideStopped"],
  [/another program is using the keyboard \(ajazz-driver\)/i, "err.conflict.ajazz"],
  [/another program is using the keyboard \(ajazz-music\)/i, "err.conflict.music"],
  [/another program is using the keyboard \(signalrgb\)/i, "err.conflict.signalrgb"],
  [/another program is using the keyboard \(openrgb\)/i, "err.conflict.openrgb"],
  [/another program is using the keyboard \(kb-cli\)/i, "err.conflict.kb"],
  [/untested keyboard firmware/i, "err.untested"],
  // The 2.4 GHz receiver (receiver.rs).
  [/does not answer through the 2\.4 ghz receiver/i, "err.rx.silent"],
  [/not available over the 2\.4 ghz receiver/i, "err.rx.notOffered"],
  [/behind the 2\.4 ghz receiver is not this model/i, "err.rx.other"],
  [/too many writes through the 2\.4 ghz receiver/i, "err.rx.tooMany"],
  [/write cancelled by the user/i, "err.cancelled"],
  // Profiles and profile files (profiles.rs). A load's own failure reads
  // "profile part failed (keymap): …" and falls through to its cause.
  [/a backup file, not a profile/i, "err.profile.backup"],
  [/not a profile file/i, "err.profile.notProfile"],
  [/profile from a newer version/i, "err.profile.newer"],
  [/profile file damaged/i, "err.profile.damaged"],
  [/profile file too large/i, "err.profile.tooLarge"],
  [/profile for another keyboard model/i, "err.profile.otherModel"],
  [/profile name taken/i, "err.profile.nameTaken"],
  [/profile name empty/i, "err.profile.name"],
  [/profile limit reached/i, "err.profile.full"],
  [/nothing to put in the profile/i, "err.profile.nothing"],
  [/blocked by (the )?safety guard/i, "err.guard"],
  [/screen upload stopped/i, "err.uploadStopped"],
  // The keyboard is there and takes nothing (kb-transport `WriteStalled`),
  // in every family. After the restore and the upload that broke off on it:
  // theirs say more.
  [/the keyboard took no report for \d+ ms/i, "err.stalled"],
  [/the list of changed keys was cut off/i, "err.stalled"],
  [/this keyboard keeps \d+ changed keys at most/i, "err.changedKeys"],
  [/live mode is off/i, "err.liveOff"],
  [/fn key cannot be reassigned/i, "err.fn"],
  [/unsupported keyboard firmware/i, "err.firmware"],
  [/factory backup cannot be removed/i, "err.factory"],
  [/no official driver copy/i, "err.noDriver"],
  [/factory animation; not acknowledged/i, "err.factoryAck"],
  [/larger than|too large|at most 4096|frames; the keyboard takes|more than \d+ frames/i, "err.tooLarge"],
  [/not a gif|not a readable gif|no frames|expected binary data|unsupported/i, "err.badFile"],
  // A light saved on the Lighting page that only its owner can judge: the
  // bar asks (components/ActionBar.tsx); said elsewhere, it sends there.
  [/answered otherwise: is it as wanted/i, "err.oddLight"],
  // Its answer came too late: something else was saved, or the cable was out.
  [/no longer waits for an answer/i, "err.lightLater"],
  // "AA": "the effect read back differs from what was written".
  [/echoed different data|checksum|read back differs from what was written/i, "err.verify"],
  // "AA": "no answer to command 0x13", "only 32 of 64 bytes were written".
  [/refused|no valid echo|stayed busy|timed? ?out|status 0x|no answer to (command|a write)|bytes were written/i, "err.noAnswer"],
  // A file or folder (Rust's "… (os error 5)"), not the keyboard: a settings
  // file Windows wouldn't let Keymotion write isn't "can't reach the keyboard".
  [/\(os error \d+\)/i, "err.save"],
  // "AA": "channel not usable: …" (the keyboard went away).
  [
    /no keyboard|not connected|no command channel|disconnected|unavailable|no device|not found|access denied|channel not usable/i,
    "err.noKeyboard",
  ],
  [/not saved|os error|permission/i, "err.save"],
];

/** Situations the user can fix (another program open, no cable, a name
 *  taken, a wrong file): the log records them as warnings ("action
 *  refused"), so real errors stand out in the diagnostics. */
export const EXPECTED: ReadonlySet<MessageKey> = new Set<MessageKey>([
  "err.oddLight",
  "err.lightLater",
  "err.notTried",
  "err.notBack",
  "err.guide",
  "err.guideStopped",
  "err.stuckKey",
  "err.paused",
  "err.aa.reopenLater",
  "err.aa.otherKeyboard",
  "err.aa.notSane",
  "aa.ro.notSane.unread",
  "err.aa.settling",
  "err.aa.noBackup",
  "err.spark.profile",
  "err.spark.system",
  "err.spark.changed",
  "err.spark.others",
  "err.spark.notKept",
  "err.st.macroKeys.most",
  "err.st.macroWait",
  "err.st.macroLetsGo",
  "err.st.macroKeys",
  "err.st.noKey",
  "err.st.onlyKeys",
  "err.st.onlyAKey",
  "err.st.baseOnly",
  "err.alerts",
  "err.st.macroPlays",
  "err.spark.oneWay",
  "err.spark.held",
  "err.spark.painted",
  "err.spark.partly",
  "err.spark.room",
  "err.spark.slots",
  "aa.ro.unproven.short",
  "aa.ro.notes.short",
  "err.aa.color",
  "err.aa.cancelled",
  "err.aa.cancelledBefore",
  "err.aa.wait",
  "err.aa.holdMacro",
  "err.aa.macroMemory",
  "err.aa.unsupported",
  "err.aa.keysChanged",
  "err.aa.macrosChanged",
  "err.aa.macroElsewhere",
  "err.aa.profileMacros",
  "err.busy",
  "err.clockPage",
  "err.sim.start",
  "err.several",
  "err.conflict.ajazz",
  "err.conflict.music",
  "err.conflict.signalrgb",
  "err.conflict.openrgb",
  "err.conflict.kb",
  "err.untested",
  "err.cancelled",
  "err.profile.backup",
  "err.profile.notProfile",
  "err.profile.newer",
  "err.profile.damaged",
  "err.profile.tooLarge",
  "err.profile.otherModel",
  "err.profile.nameTaken",
  "err.profile.name",
  "err.profile.full",
  "err.profile.nothing",
  "err.liveOff",
  "err.fn",
  "err.factory",
  "err.noDriver",
  "err.factoryAck",
  "err.tooLarge",
  "err.badFile",
  "err.noKeyboard",
  "err.stalled",
  "err.changedKeys",
  // A survey answer that waits for the connection, the service, a new day,
  // or can't be given any more from here.
  "err.survey.offline",
  "err.survey.busy",
  "err.survey.closed",
  "err.survey.otherAccount",
  "err.survey.tooMany",
  "err.answer.gone",
]);

/** The message for a backend error text, and its numbers. */
export function errorRule(raw: string): { key: MessageKey; vars?: MessageVars } {
  const hit = RULES.find(([re]) => re.test(raw));
  if (!hit) return { key: "err.generic" };
  const vars = hit[2]?.(raw);
  return vars ? { key: hit[1], vars } : { key: hit[1] };
}

/** What a failed action's own line offers for reporting: the backend's
 *  text when the error was unexpected (its "Report the problem" link sends
 *  it), nothing for an expected one (a busy keyboard, a refusal, a wrong
 *  file). Said where the user acted, an error never also raises the
 *  corner card (lib/errors.ts `inlineError`). */
export function reportText(raw: string): string | null {
  return EXPECTED.has(errorRule(raw).key) ? null : raw;
}
