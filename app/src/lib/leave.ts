import { useEffect, useEffectEvent, useRef } from "react";

/** Runs `f` once the component is really gone: not when React mounts it
 *  twice, as it does in development. */
export function useLeave(f: () => void) {
  const here = useRef(false);
  const leave = useEffectEvent(() => {
    if (!here.current) f();
  });
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
      queueMicrotask(leave);
    };
  }, []);
}
