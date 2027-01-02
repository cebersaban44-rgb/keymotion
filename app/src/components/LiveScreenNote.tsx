// A card for the keyboard's screen is on, and the live screen that sends it
// is off: nothing would come. Said the same way wherever such a card is
// turned on (reminders, calendar, game session, focus timer, AI agents), and
// turned on from there.

import { Radio } from "lucide-react";
import { useState } from "react";
import { unplacedError } from "../lib/errors";
import { lacksCards } from "../lib/features";
import { useT } from "../lib/i18n";
import { useLive } from "../lib/live";
import { useActiveKeyboard } from "../lib/store";
import { InfoBar } from "./controls";

/** Shown by a page only while its card is on. Nothing on a keyboard without
 *  a screen for it. */
export function LiveScreenNote() {
  const t = useT();
  const kb = useActiveKeyboard();
  const live = useLive((s) => s.state);
  const configure = useLive((s) => s.configure);
  // Turned on from here: the bar says that it worked.
  const [opened, setOpened] = useState(false);
  if (!live || lacksCards(kb)) return null;
  // Asks first where the factory animation would be lost (pages/screen/Safety.tsx).
  const turnOn = () => {
    setOpened(true);
    return configure({ enabled: true });
  };
  if (live.enabled)
    return opened ? (
      <InfoBar tone="ok" live title={t("live.note.onTitle")} data="live-on">
        {t("live.note.onBody")}
      </InfoBar>
    ) : null;
  return (
    <InfoBar
      tone="warn"
      live
      title={t("live.note.title")}
      data="live-off"
      actions={
        <button
          type="button"
          className="btn-primary"
          onClick={() => turnOn().catch((e) => unplacedError(e, t))}
          data-live-open
        >
          <Radio size={15} strokeWidth={1.6} aria-hidden />
          {t("live.note.open")}
        </button>
      }
    >
      {t(live.factoryAckNeeded ? "live.note.factory" : "live.note.picture")} {!live.own && `${t("live.note.still")} `}
      {live.nowPlaying && t("live.note.song")}
    </InfoBar>
  );
}
