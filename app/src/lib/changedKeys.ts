// Keyboards that keep their changed keys in one list (the AK820 on AJAZZ's
// older board, `KeyboardLimits.changedKeys`): so many at the same time, and
// every save writes all of them anew.

/** Whether `led` can be changed next to the keys of `changed`: there is room
 *  for one more, or it is one of them. `most`: none for a keyboard that takes
 *  any number. */
export const hasRoom = (changed: Readonly<Record<number, unknown>>, led: number, most: number | undefined) =>
  most === undefined || changed[led] !== undefined || Object.keys(changed).length < most;
