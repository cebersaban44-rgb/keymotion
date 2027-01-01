// What the app may say about a keyboard's own screen, and how a picture for
// it is drawn on ours. Pure: `tools/panel.test.mjs` runs it under Node.

/** Whether what the app says about the keyboard's screen holds: a window
 *  with the clock page or the uploaded picture and mountains printed beside
 *  it, two pages, Fn+Home, the factory animation. Measured on the AK980 PRO;
 *  the V2 PRO's screen is taken to be the same (its model file says why).
 *  Another keyboard's may have the same size and show something else, so
 *  nothing is told from a screen's shape. */
export const isAk980 = (modelId: string) => modelId === "ajazz-ak980-pro" || modelId === "ajazz-ak980-v2-pro";

/** The largest size within `width`×`height` that has the screen's shape:
 *  all of it for a 240×135 one, a square for a 128×128 one. */
export function fitScreen(screen: { width: number; height: number }, width: number, height: number) {
  const scale = Math.min(width / screen.width, height / screen.height);
  return { width: Math.round(screen.width * scale), height: Math.round(screen.height * scale) };
}
