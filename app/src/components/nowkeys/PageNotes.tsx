// What a feature's page says about the others: that its light is on but
// covered now, with the way to bring it forward, and its place in the order.

import { ListOrdered } from "lucide-react";
import { useEffect, useState } from "react";
import type { LightLayer } from "../../bindings/LightLayer";
import { useFocusOnMount } from "../../lib/focus";
import { useT } from "../../lib/i18n";
import { useOnKeys } from "../../lib/onKeys";
import { movedAbove } from "../../lib/onKeysRules";
import { useNowPanel } from "../../lib/nowPanel";
import { useApp, type PageId } from "../../lib/store";
import { InfoBar, Row } from "../controls";
import { LIGHT_OF_PAGE, useLightSwitches } from "./lights";
import { useStatus } from "./OrderStep";
import { Said } from "./parts";
import { moveText, nameOf, useHiddenBy, useMusicKeepsKeys, useNow } from "./useNow";

/** What bringing a light forward did: the words, the order it made and the one
 *  before. */
interface Done {
  text: string;
  order: string;
  back: LightLayer[] | null;
}

/** On, but another light covers it. Brought forward from here, it says what
 *  that hides, with the way back. */
export function CoveredNote({ page }: { page: PageId }) {
  const light = LIGHT_OF_PAGE[page];
  const by = useHiddenBy(light);
  const order = useOnKeys((s) => s.state?.order.join());
  const [done, setDone] = useState<Done | null>(null);
  const [undone, setUndone] = useState(false);
  // Covered again, or put in another order since: what was said is over.
  const stale = !!done && (!!by || order !== done.order);
  useEffect(() => {
    if (stale) setDone(null);
  }, [stale]);
  if (!light) return null;
  if (by) return <Covered light={light} by={by} focused={undone} onDone={setDone} />;
  return done && !stale ? <Brought {...done} onUndone={() => setUndone(true)} /> : null;
}

function Brought({ text, back, onUndone }: Done & { onUndone: () => void }) {
  const t = useT();
  const setOrder = useOnKeys((s) => s.setOrder);
  const [failed, setFailed] = useState(false);
  const focus = useFocusOnMount<HTMLButtonElement>();
  return (
    <InfoBar
      tone={failed ? "error" : "ok"}
      live
      data="brought-forward"
      actions={
        <button
          ref={focus}
          type="button"
          className="btn-secondary"
          onClick={() =>
            setOrder(back).then(onUndone, (e) => {
              console.error(e);
              setFailed(true);
            })
          }
          data-covered-undo
        >
          {t("now.undo")}
        </button>
      }
    >
      {failed ? t("now.fail") : text}
    </InfoBar>
  );
}

/** `focused`: it is back after Undo, which had the focus. */
function Covered({ light, by, focused, onDone }: { light: LightLayer; by: LightLayer; focused: boolean; onDone: (done: Done) => void }) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const now = useNow();
  const switches = useLightSwitches();
  const keepsKeys = useMusicKeepsKeys();
  const showOrder = useNowPanel((s) => s.showOrder);
  const setOrder = useOnKeys((s) => s.setOrder);
  const [failed, setFailed] = useState(false);
  const focus = useFocusOnMount<HTMLButtonElement>();
  if (!now) return null;
  const front = () => {
    const before = now.state.order;
    const after = movedAbove(before, light, by);
    const text = moveText(light, before, after, (l) => switches[l].on, { t, locale, keepsKeys });
    setOrder(after).then(
      () => onDone({ text, order: after.join(), back: now.state.defaultOrder ? null : before }),
      (e) => {
        console.error(e);
        setFailed(true);
      },
    );
  };
  return (
    <InfoBar
      title={t("now.note.title")}
      live
      data="covered"
      actions={
        <>
          <button ref={focused ? focus : undefined} type="button" className="btn-secondary" onClick={front} data-covered-front>
            {t("now.front")}
          </button>
          <button type="button" className="btn-subtle" onClick={() => showOrder(light)} data-now-open>
            {t("now.note.order")}
          </button>
        </>
      }
    >
      {failed ? t("now.fail") : now.main === by ? <Said text={now.said.say.replace(/<\/?b>/g, "")} /> : `${t("now.behind", { names: nameOf(by, t) })}.`}
    </InfoBar>
  );
}

/** The feature's place among the lights, at the end of its page. */
export function PlaceRow({ page }: { page: PageId }) {
  const light = LIGHT_OF_PAGE[page];
  return light ? <Place light={light} /> : null;
}

function Place({ light }: { light: LightLayer }) {
  const t = useT();
  const now = useNow();
  const switches = useLightSwitches();
  const status = useStatus(now, switches, now?.state.order ?? []);
  const showOrder = useNowPanel((s) => s.showOrder);
  if (!now || now.away === "lacks") return null;
  return (
    <div className="rows mt-6" data-now-open>
      <Row icon={ListOrdered} title={t("now.place", { place: now.state.order.indexOf(light) + 1 })} desc={status(light).text} onOpen={() => showOrder(light)} data="light-order" />
    </div>
  );
}
