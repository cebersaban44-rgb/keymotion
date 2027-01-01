// Calls to the backend that only mean something in the order they were made.
// Tauri hands each one over by itself, so of several made in one breath a later
// one can arrive first (seen 2026-11-10: mirror on, off, on arrived as on, on,
// off; 2027-01: the test guide clicked through quickly left the backend at a
// step that was only passed by).

/** A queue: what it is given starts when what came before is over, whether
 *  that went well or not. */
export function inOrder(): <T>(call: () => Promise<T>) => Promise<T> {
  let before: Promise<unknown> = Promise.resolve();
  return (call) => {
    const now = before.then(call);
    // A call that failed is its caller's to hear of, not the next one's.
    before = now.catch(() => undefined);
    return now;
  };
}
