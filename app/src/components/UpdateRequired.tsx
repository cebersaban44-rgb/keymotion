// When Keymotion's signed document says this version is no longer
// supported (remote.rs): a card that asks to update, with the way there.

import { invoke } from "@tauri-apps/api/core";
import { CircleArrowUp, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { useT } from "../lib/i18n";
import { inTauri } from "../lib/ipc";
import { useApp } from "../lib/store";

function updateRequired(): Promise<string | null> {
  if (import.meta.env.DEV && !inTauri) return Promise.resolve(new URLSearchParams(location.search).get("minVersion"));
  return invoke<string | null>("update_required");
}

export function UpdateRequired() {
  const t = useT();
  const setPage = useApp((s) => s.setPage);
  const [need, setNeed] = useState<string | null>(null);
  const [closed, setClosed] = useState(false);
  useEffect(() => {
    const ask = () => updateRequired().then(setNeed, console.error);
    // The document comes 20 seconds after start, then every 12 hours.
    const first = window.setTimeout(ask, 30_000);
    const every = window.setInterval(ask, 3_600_000);
    void ask();
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
    };
  }, []);
  return (
    <AnimatePresence>
      {need && !closed && (
        <motion.div
          initial={{ opacity: 0, y: -8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          className="card pointer-events-auto flex flex-col gap-2.5 p-4 shadow-xl"
          role="status"
          data-update-required
        >
          <div className="flex items-start gap-2.5">
            <CircleArrowUp size={17} className="mt-0.5 shrink-0 text-signal" aria-hidden />
            <span className="flex-1 text-[14px] font-semibold">{t("required.title")}</span>
            <button type="button" aria-label={t("report.close")} className="text-ink-3 hover:text-ink" onClick={() => setClosed(true)}>
              <X size={15} aria-hidden />
            </button>
          </div>
          <p className="text-[13px] text-ink-2">{t("required.body", { version: need })}</p>
          <button
            type="button"
            className="btn-primary self-start"
            onClick={() => {
              setPage("settings");
              setClosed(true);
              // The update row is under About, far down the page.
              window.setTimeout(() => document.querySelector("[data-update-row]")?.scrollIntoView({ block: "center" }), 400);
            }}
          >
            {t("required.open")}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
