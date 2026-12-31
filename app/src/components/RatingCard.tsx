// "Would you rate Keymotion in the Store?": a corner card of the Store
// build, once (lib/ratingRules.ts says when), and the row in Settings ›
// About that is always there: the Store build's opens the Store's rating
// window, the GitHub copy's the project's page.

import { ArrowUpRight, Star } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { unplacedError } from "../lib/errors";
import { focusFallback } from "../lib/focus";
import { useT } from "../lib/i18n";
import { useInbox } from "../lib/inbox";
import { rateInStore, starOnGitHub, useRating } from "../lib/rating";
import { useUpdates } from "../lib/updates";
import { Row, secondaryButton } from "./BackupCard";

export function RatingCard() {
  const t = useT();
  const close = useRating((s) => s.close);
  // A message from Keymotion comes first; the question waits behind it.
  const message = useInbox((s) => !!s.card);
  const show = useRating((s) => s.card) && !message;
  const leave = () => {
    close();
    focusFallback();
  };
  const rate = () => {
    leave();
    return rateInStore();
  };
  return (
    <AnimatePresence>
      {show && (
        <motion.div
          key="rating-card"
          initial={{ opacity: 0, y: -8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          className="card pointer-events-auto flex flex-col gap-2.5 p-4 shadow-xl"
          role="status"
          data-rating-card
        >
          <div className="flex items-start gap-2.5">
            <Star size={17} className="mt-0.5 shrink-0 text-signal" aria-hidden />
            <span className="flex-1 text-[14px] font-semibold">{t("rating.title")}</span>
          </div>
          <p className="text-[13px] text-ink-2">{t("rating.body")}</p>
          <div className="flex flex-wrap gap-2">
            <button type="button" className="btn-primary" onClick={() => rate().catch((e) => unplacedError(e, t))} data-rating-yes>
              {t("rating.rate")}
            </button>
            <button type="button" className="btn-secondary" onClick={leave} data-rating-no>
              {t("rating.no")}
            </button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** Settings › About. */
export function RatingRow() {
  const t = useT();
  const store = useUpdates((s) => !!s.state?.store);
  return (
    <Row label={t(store ? "rating.row.store" : "rating.row.github")} hint={t("rating.row.hint")}>
      <button
        type="button"
        className={secondaryButton}
        onClick={() => (store ? rateInStore() : starOnGitHub()).catch((e) => unplacedError(e, t))}
        data-rating-row={store ? "store" : "github"}
      >
        {t(store ? "rating.rate" : "rating.star")}
        <ArrowUpRight size={14} aria-hidden />
      </button>
    </Row>
  );
}
