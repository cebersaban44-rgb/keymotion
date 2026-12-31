// The connected keyboard, small: the picture beside its name in the menu. It
// shows which keyboard it is, not its light: reading that is left to the
// pages and to the menu's own small keyboard (nowkeys/NowChip.tsx).

import { useLayoutEffect, useRef, useState } from "react";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import { paintSmall } from "../lib/keyDrawing";
import { CASE } from "../lib/keyScale";

export function KeyboardThumb({ geometry: g, width, height, className = "" }: { geometry: GeometryInfo; width: number; height: number; className?: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [scale, setScale] = useState(() => window.devicePixelRatio);
  useLayoutEffect(() => {
    const media = matchMedia(`(resolution: ${scale}dppx)`);
    const changed = () => setScale(window.devicePixelRatio);
    media.addEventListener("change", changed);
    return () => media.removeEventListener("change", changed);
  }, [scale]);
  // As large as fits in both directions.
  const u = Math.min(width / (g.width + 2 * CASE), height / (g.height + 2 * CASE));
  useLayoutEffect(() => {
    const c = ref.current!;
    // Painted twice as large: at three pixels a key every gap counts.
    const u2 = u * scale * 2;
    c.width = Math.ceil((g.width + 2 * CASE) * u2);
    c.height = Math.ceil((g.height + 2 * CASE) * u2);
    paintSmall(c.getContext("2d")!, g, u2);
  }, [g, u, scale]);
  return <canvas ref={ref} className={className} style={{ width: (g.width + 2 * CASE) * u, height: (g.height + 2 * CASE) * u }} aria-hidden />;
}
