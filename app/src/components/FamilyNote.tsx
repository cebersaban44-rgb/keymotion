// A keyboard without a model file (crates/kb-devices/src/family.rs): it
// speaks a command family Keymotion knows, so its built-in light effects,
// and the clock of one with a screen, can be tried through the test guide.
// What needs the place of its keys or the size of its screen is not there
// yet: its pages say so, and "Send keyboard details" is the way to it.

import { Keyboard } from "lucide-react";
import { useState } from "react";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import type { UnsupportedKeyboard } from "../bindings/UnsupportedKeyboard";
import { isFamily } from "../lib/aaGuideRules";
import { dismissCard, useCatch } from "../lib/catchCards";
import { lacks, lacksLive } from "../lib/features";
import { modelTitle, useT, type MessageKey } from "../lib/i18n";
import { useUnsupported } from "../lib/report";
import { useApp, type PageId } from "../lib/store";
import { sendUnknownDetails } from "./CatchCards";
import { ChooseButton } from "./ChooseKeyboard";
import { LackNote } from "./LackNote";

/** What "Send keyboard details" sends for `kb`: its entry among the keyboards whose
 *  details are wanted. */
export function useFamilyDetails(kb: KeyboardInfo): UnsupportedKeyboard | null {
  const { list } = useUnsupported();
  return isFamily(kb.modelId) ? (list.find((u) => u.family) ?? null) : null;
}

/** What is missing: the page's keys, its lights on the keys, the screen, or
 *  all of it (the Overview). */
type Missing = "keys" | "live" | "screen" | "overview";
const BODY: Record<Missing, MessageKey> = {
  keys: "family.note.keys",
  live: "family.note.live",
  screen: "family.note.screen",
  overview: "family.note.overview",
};

export function FamilyNote({ kb, missing }: { kb: KeyboardInfo; missing: Missing }) {
  const t = useT();
  const details = useFamilyDetails(kb);
  const setPage = useApp((s) => s.setPage);
  const page = useApp((s) => s.page);
  const [away, setAway] = useState(false);
  const dismissed = useCatch((s) => !!details && s.dismissed.includes(details.fingerprint));
  // On the Overview it is an offer that can be put away; a page without its
  // feature always says why.
  const offer = missing === "overview";
  if (!isFamily(kb.modelId) || (offer && (away || dismissed || !details))) return null;
  return (
    <section className="infobar !items-start" data-infobar="family" data-family-note={missing}>
      <span className="flex shrink-0 pt-0.5 text-ink-2" aria-hidden>
        <Keyboard size={20} strokeWidth={1.6} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <h2 className="text-[14px] font-semibold">{t("family.note.title")}</h2>
        <p className="max-w-[80ch] text-[13px] text-ink-2">{t(BODY[missing], { model: modelTitle(t, kb.modelId, kb.modelName) })}</p>
        <div className="mt-2 flex flex-wrap gap-2">
          <ChooseButton k={details} primary />
          {details && (
            <button type="button" className="btn-secondary" onClick={() => void sendUnknownDetails(details)} data-family-send>
              {t("catch.send")}
            </button>
          )}
          {missing === "keys" && page !== "lighting" && (
            <button type="button" className="btn-subtle" onClick={() => setPage("lighting")} data-family-lights>
              {t("overview.light.go")}
            </button>
          )}
          {offer && details && (
            <button
              type="button"
              className="btn-subtle"
              onClick={() => {
                dismissCard(details.fingerprint);
                setAway(true);
              }}
              data-family-later
            >
              {t("guide.invite.later")}
            </button>
          )}
        </div>
      </div>
    </section>
  );
}

/** Pages that work on without the keyboard but show something on its keys
 *  or its screen. */
const PAGE: Partial<Record<PageId, Missing>> = {
  focus: "live",
  gauges: "live",
  music: "live",
  games: "live",
  agents: "live",
  screen: "screen",
};

/** Above such a page, for a keyboard without a model file, one sold without
 *  key lights, or one whose keys can't show live lights. */
export function PageFamilyNote({ page, kb }: { page: PageId; kb: KeyboardInfo | null }) {
  const missing = PAGE[page];
  if (kb && missing === "live" && !isFamily(kb.modelId) && lacksLive(kb)) {
    return (
      <div className="mb-5">
        <LackNote kb={kb} missing={lacks(kb, "lighting.effect") ? "lights" : "live"} />
      </div>
    );
  }
  if (!kb || !missing || !isFamily(kb.modelId)) return null;
  return (
    <div className="mb-5">
      <FamilyNote kb={kb} missing={missing} />
    </div>
  );
}
