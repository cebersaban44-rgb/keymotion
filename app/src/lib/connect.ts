// Waiting for a keyboard's cable: whether its steps are on screen
// (components/ConnectGuide.tsx), and the keyboard that came while they were
// (lib/connectRules.ts `arrived`), for the line on its page.

import { useEffect } from "react";
import { create } from "zustand";
import { arrived } from "./connectRules";
import { useApp } from "./store";

interface ConnectStore {
  /** Guides on screen now. */
  asking: number;
  /** The keyboard found meanwhile (`KeyboardInfo.key`), until its line is
   *  closed or the page is left. */
  found: string | null;
}

export const useConnect = create<ConnectStore>(() => ({ asking: 0, found: null }));

/** While mounted, the page asks for the cable. */
export function useAsking() {
  useEffect(() => {
    useConnect.setState((s) => ({ asking: s.asking + 1 }));
    return () => useConnect.setState((s) => ({ asking: s.asking - 1 }));
  }, []);
}

export const closeFound = () => useConnect.setState({ found: null });

// Before the page draws the new list: the steps are still on screen then.
useApp.subscribe((now, before) => {
  if (now.keyboards !== before.keyboards) {
    const key = arrived(before.keyboards, now.keyboards, useConnect.getState().asking > 0);
    if (key) useConnect.setState({ found: key });
    else if (!now.keyboards.some((k) => k.key === useConnect.getState().found)) closeFound();
  }
  if (now.page !== before.page) closeFound();
});
