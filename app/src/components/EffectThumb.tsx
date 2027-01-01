// Small moving picture of a built-in effect for the effect list
// (lib/effectPictures.ts).

import { useLayoutEffect, useMemo, useRef } from "react";
import { hasPicture, previewOf } from "../lib/effectPictures";
import { showPreview } from "../lib/effectPreview";
import { effectNumber } from "../lib/effects";

export function EffectThumb({ id, color, rainbow }: { id: number; color: string; rainbow: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const preview = useMemo(() => previewOf(id, color, rainbow), [id, color, rainbow]);
  useLayoutEffect(() => showPreview(ref.current!, preview), [preview]);
  return (
    <div className="fxp" aria-hidden data-effect-unseen={hasPicture(id) ? undefined : ""}>
      <canvas ref={ref} />
      {!hasPicture(id) && (
        <span className="num absolute inset-0 m-auto flex h-6 min-w-6 w-fit items-center justify-center rounded-full bg-bg-raise px-1.5 text-[13px] text-ink-2">
          {effectNumber(id) ?? "?"}
        </span>
      )}
    </div>
  );
}
