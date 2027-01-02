import {
  AudioLines,
  BoxSelect,
  Check,
  Eraser,
  Keyboard,
  MousePointer2,
  PaintBucket,
  Paintbrush,
  Radio,
  RotateCcw,
  Sparkles,
  Usb,
  Gauge,
  X,
} from "lucide-react";
import { useEffect, useEffectEvent, useMemo, useRef, useState, type ReactNode } from "react";
import type { EffectInfo } from "../bindings/EffectInfo";
import type { EffectMotion } from "../bindings/EffectMotion";
import type { KeyboardInfo } from "../bindings/KeyboardInfo";
import { FamilyNote } from "../components/FamilyNote";
import { isFamily } from "../lib/aaGuideRules";
import type { KeyGeo } from "../bindings/KeyGeo";
import { ConnectionNote } from "../components/ConnectionNote";
import { ActionBar } from "../components/ActionBar";
import { ColorPicker, InfoBar, Row, Rows, Segmented, Steps, SwatchRow, Tabs, Toggle } from "../components/controls";
import { EffectThumb } from "../components/EffectThumb";
import { KeyboardView, type KeyAction } from "../components/KeyboardView";
import { KeyboardNotices, LiveLightsNotice, PaintedNotice } from "../components/KeyboardNotices";
import { useWriteBlock } from "../lib/aa";
import { featureAvailable, lacks, lacksLive } from "../lib/features";
import { getLightingCatalog, setLiveFrame } from "../lib/ipc";
import { hasPicture } from "../lib/effectPictures";
import { choosing, effectName, effectsOf, sameEffect, sameOwnLight, standsStill, swatchAt, swatchesOf, withChange } from "../lib/effects";
import { useT, type MessageKey } from "../lib/i18n";
import {
  inRange,
  oneMoreLevel,
  REACTIVE_EFFECTS,
  sameColors,
  toLedColors,
  useLighting,
  type ColorMap,
  type PaintTool,
} from "../lib/lighting";
import { useGauges } from "../lib/gauges";
import { useMusic } from "../lib/music";
import { useMirror } from "../lib/mirror";
import { openEffects, useApp } from "../lib/store";
import { openGuide, useGuide } from "../lib/aaGuide";

/**
 * Labels for direction codes 0 and 1, by how the effect moves. Measured on
 * the AK980 PRO (fw 0x0106) with `kb direction-probe`; codes 2 and 3 repeat
 * 1 and 0, so only two are offered.
 */
const DIRECTION_LABELS: Record<EffectMotion, [MessageKey, MessageKey]> = {
  vertical: ["light.dir.down", "light.dir.up"],
  horizontal: ["light.dir.right", "light.dir.left"],
  rotation: ["light.dir.ccw", "light.dir.cw"],
  path: ["light.dir.forward", "light.dir.reverse"],
  diagonal: ["light.dir.upRight", "light.dir.downLeft"],
};

/** Of an effect nobody has seen: which way is which isn't known. */
const UNSEEN_DIRECTIONS: [MessageKey, MessageKey] = ["light.dir.a", "light.dir.b"];

/** The effect pictures of a keyboard whose lights have one colour: which
 *  one, its maker's driver doesn't say. */
const ONE_COLOR = "#ffffff";

/** The AK980 PRO's light as it comes: Rolling, in rainbow. */
const FACTORY = { mode: 11, rainbow: true, brightness: 5, speed: 3, direction: 0 };

/** Direction code → 0 or 1 (2 behaves like 1, 3 like 0). */
const directionGroup = (d: number) => (d === 1 || d === 2 ? 1 : 0);

export function Lighting({ kb }: { kb: KeyboardInfo }) {
  const t = useT();
  const { tab: kept, setTab } = useLighting();
  // Lights without colours key by key: the effects are all there is, and
  // the other tab is not shown. (A keyboard without a model file keeps it:
  // it says there what is missing.)
  const perKeyLacks = lacks(kb, "lighting.per-key") && !isFamily(kb.modelId);
  const tab = perKeyLacks ? "effects" : kept;
  const usb = kb.connection === "usb" && kb.hasCommandChannel;
  // Over the 2.4 GHz receiver: the built-in effects only, saved with Save,
  // once the registry offers them there; nothing live, no colour read-back.
  const radio = kb.connection === "dongle" && featureAvailable("lighting.effect", kb.features, kb.connection);
  const answering = kb.link === "answering";
  // Without the key layout nothing is drawn, and no live light runs.
  const drawn = !!kb.geometry;
  const mirror = useMirror(usb && drawn && !kb.stalled && tab === "effects", kb.facts.redReadBackIsOpen);
  const perKey = useLighting((s) => s.perKey);
  // The gauges draw the keys while on: the saved lighting does not show.
  // Neither shows on keys without live lights, whatever is on for another
  // keyboard.
  const live = !lacksLive(kb);
  const gaugesOn = useGauges((s) => live && !!s.state?.settings.enabled);
  // So does music mode while sound plays.
  const musicOn = useMusic((s) => live && !!s.state?.settings.enabled);
  const setPage = useApp((s) => s.setPage);

  return (
    <div className="@container flex flex-col gap-5">
      <header>
        <h1 className="page-title">{t("nav.lighting")}</h1>
        <p className="page-desc">{t(perKeyLacks ? "light.desc.effects" : "light.desc")}</p>
        {!perKeyLacks && (
          <Tabs
            className="mt-3.5"
            label={t("nav.lighting")}
            value={tab}
            onChange={setTab}
            options={[
              { value: "effects", label: t("light.tab.effects"), icon: Sparkles },
              { value: "per-key", label: t("light.tab.perKey"), icon: Keyboard },
            ]}
          />
        )}
      </header>

      {radio && tab === "effects" ? (
        answering ? (
          <InfoBar icon={<Radio size={20} strokeWidth={1.6} />} title={t("light.radio.info")} data="radio" />
        ) : (
          <InfoBar tone="warn" icon={<Radio size={20} strokeWidth={1.6} />} title={t("light.radio.silent")} data="radio-silent" />
        )
      ) : (
        !usb && (
          <ConnectionNote
            kb={kb}
            // Over the receiver the effects are offered but per-key colors
            // are not: the note follows the tab.
            feature={tab === "effects" ? "lighting.effect" : "lighting.per-key"}
            fallback={<InfoBar tone="warn" icon={<Usb size={20} strokeWidth={1.6} />} title={t("light.needsUsb")} data="usb" />}
          />
        )
      )}
      <KeyboardNotices kb={kb} />
      <PaintedNotice kb={kb} />
      <LiveLightsNotice />
      {usb && drawn && gaugesOn && (
        <InfoBar
          icon={<Gauge size={20} strokeWidth={1.6} />}
          title={t("light.gaugesOn")}
          data="gauges"
          actions={
            <button type="button" onClick={() => setPage("gauges")} className="btn-secondary" data-light-gauges>
              {t("light.gaugesGo")}
            </button>
          }
        />
      )}
      {usb && drawn && musicOn && (
        <InfoBar
          icon={<AudioLines size={20} strokeWidth={1.6} />}
          title={t("light.musicOn")}
          data="music"
          actions={
            <button type="button" onClick={() => setPage("music")} className="btn-secondary" data-light-music>
              {t("light.musicGo")}
            </button>
          }
        />
      )}

      {tab === "per-key" && isFamily(kb.modelId) ? (
        <FamilyNote kb={kb} missing="keys" />
      ) : tab === "effects" ? (
        <EffectsTab key="effects" kb={kb} canWrite={usb || (radio && answering)} mirror={mirror} />
      ) : (
        <PerKeyTab key="per-key" kb={kb} usb={usb} perKey={perKey} />
      )}
    </div>
  );
}

function Plate({
  kb,
  colors,
  caption,
  onKeyAction,
  selected,
  tool,
  onBackgroundPress,
}: {
  kb: KeyboardInfo;
  colors: ColorMap | null;
  caption?: { text: string; live: boolean; aside?: string };
  onKeyAction?: (led: number, action: KeyAction, additive: boolean) => void;
  selected?: ReadonlySet<number>;
  tool?: PaintTool;
  /** Pointer down on the plate outside any key (clears a selection). */
  onBackgroundPress?: () => void;
}) {
  if (!kb.geometry) return null;
  return (
    <section className="dev">
      <div
        onPointerDown={(e) => {
          if (!(e.target as HTMLElement).closest(".kb-key")) onBackgroundPress?.();
        }}
        className="dev-plate"
      >
        <KeyboardView
          geometry={kb.geometry}
          battery={kb.battery?.percent ?? null}
          connection={kb.connection}
          modelId={kb.modelId}
          colors={colors}
          onKeyAction={onKeyAction}
          selected={selected}
          tool={tool}
        />
      </div>
      {caption && (
        <div className="dev-live">
          <span className="flex items-center gap-2">
            <span className={`h-[7px] w-[7px] rounded-full ${caption.live ? "bg-ok" : "bg-ink-3"}`} aria-hidden />
            <span className="num">{caption.text}</span>
          </span>
          {caption.aside && <span>{caption.aside}</span>}
        </div>
      )}
    </section>
  );
}

function EffectsTab({ kb, canWrite, mirror }: { kb: KeyboardInfo; canWrite: boolean; mirror: ColorMap | null }) {
  const t = useT();
  const { effect, setEffect, applyEffectDraft, answerLight, appliedEffect, savedPerKey, revertEffect, before, goBack, stay } = useLighting();
  // The effect from before the last save is open, not saved.
  const back = useLighting((s) => s.back && s.draft === "effect");
  const [every, setEvery] = useState<EffectInfo[]>([]);

  useEffect(() => {
    getLightingCatalog().then(setEvery).catch(console.error);
  }, []);

  // The effects this keyboard's maker shows for it.
  const open = openEffects(kb);
  const catalog = effectsOf({ ...kb, effects: open }, every);
  const untried = kb.effects.filter((e) => !open.includes(e));
  const guideOpen = useGuide((s) => s.open);
  // None when the effect chosen last is another keyboard's.
  const current = catalog.find((e) => e.id === effect.mode);
  const { brightness, speed } = kb.limits;
  const effects = catalog.filter((e) => e.id !== 0);
  const blocked = useWriteBlock(kb, "lighting.effect");
  const off = catalog.find((e) => e.id === 0);
  // Unknown until the app stores an effect once; then whatever differs.
  const changes = !appliedEffect ? t("bar.notSaved") : sameEffect(effect, appliedEffect) ? null : t("bar.effectChanged");
  const row = current && swatchesOf(kb, current.id);
  // The light it has now: what the keyboard says, else what was saved last.
  const nowOn = (kb.effectNow ?? appliedEffect)?.mode;
  // Another one was chosen on the keyboard since: saving brings this back.
  const chosenThere = !!kb.effectNow && !!appliedEffect && !sameOwnLight(kb, kb.effectNow, appliedEffect);
  // Where it doesn't say which one is on, the dot can mark only the last one
  // sent.
  const dot = t(kb.tellsLight || kb.facts.confirmsSaves ? "light.onKeyboard" : "light.sentLast");
  // Of its own effects, those nobody has described go by their names: a
  // list under the pictures, or all there is.
  const unseen = kb.ownEffects ? effects.filter((e) => !hasPicture(e.id)) : [];
  const pictured = effects.filter((e) => !unseen.includes(e));
  const still = !!current && standsStill(kb, current.id);
  // One that stands still can be drawn: every key in its one colour.
  const stillColor = kb.oneColor ? ONE_COLOR : effect.rainbow ? null : effect.color;
  const drawn: ColorMap | null =
    !mirror && still && stillColor ? Object.fromEntries((kb.geometry?.keys ?? NO_KEYS).map((k) => [k.led, stillColor])) : null;

  const byName = (fx: EffectInfo) => (
    <button
      key={fx.id}
      type="button"
      onClick={() => setEffect(choosing(kb, fx.id, effect))}
      aria-pressed={fx.id === effect.mode}
      className="gallery-item flex min-h-11 items-center gap-2 px-3 py-2 text-left text-[13px] leading-[17px]"
      data-effect={fx.id}
    >
      <span className="min-w-0 flex-1">{effectName(fx.id, t)}</span>
      {nowOn === fx.id && <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-ok" role="img" aria-label={dot} />}
    </button>
  );

  const card = (fx: EffectInfo) => {
    const selected = fx.id === effect.mode;
    const isApplied = nowOn === fx.id;
    const unseen = kb.moreEffects.includes(fx.id);
    const notes = [unseen && t("light.unseen"), REACTIVE_EFFECTS.has(fx.id) && t("light.reactive"), fx.factoryDefault && t("light.factory")].filter(Boolean);
    return (
      <button
        key={fx.id}
        type="button"
        onClick={() => setEffect(choosing(kb, fx.id, effect))}
        aria-pressed={selected}
        className="gallery-item group flex flex-col gap-2 p-2 pb-2.5 text-left"
        data-effect={fx.id}
      >
        <EffectThumb
          id={fx.id}
          color={kb.oneColor ? ONE_COLOR : effect.color}
          // Out of a row of colours "many at once" is one of them, for every effect.
          rainbow={!kb.oneColor && (selected || !!kb.ownColors) && fx.color && fx.rainbow && effect.rainbow}
        />
        <span className="flex min-w-0 flex-col px-0.5">
          <span className="flex items-center gap-1.5">
            <span className="truncate text-[13px] leading-[17px]" title={effectName(fx.id, t)}>
              {effectName(fx.id, t)}
            </span>
            {isApplied && <span className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-ok" aria-hidden />}
          </span>
          {notes.length > 0 && <span className="num truncate text-[11.5px] leading-4 text-ink-2">{notes.join(" · ")}</span>}
        </span>
        {selected && (
          <span className="gallery-check" aria-hidden>
            <Check size={13} strokeWidth={2.4} />
          </span>
        )}
      </button>
    );
  };
  const rainbowOn = !kb.oneColor && !!current?.color && !!current.rainbow && effect.rainbow;

  return (
    <>
      <Plate
        kb={kb}
        // Nothing chosen yet: no light to draw, not even the one it may have.
        colors={mirror ?? drawn ?? (current ? null : NO_COLORS)}
        caption={{
          text: t(mirror ? "light.mirror.on" : kb.ownEffects && current && current.id !== 0 && !still ? "light.noPreview" : "light.mirror.off"),
          live: !!mirror,
          aside: current ? [effectName(current.id, t), rainbowOn ? t("light.rainbow") : null].filter(Boolean).join(" · ") : undefined,
        }}
      />

      <div className="grid grid-cols-1 items-start gap-4 @3xl:grid-cols-[minmax(0,1fr)_336px]">
        <section data-effects>
          <h2 className="section-title">
            <span>
              {t("light.effects")}
              <span className="count num">{catalog.length}</span>
            </span>
          </h2>
          {pictured.length > 0 && (
            <div className="grid grid-cols-2 gap-2 @2xl:grid-cols-4">
              {off && card(off)}
              {pictured.map(card)}
            </div>
          )}
          {unseen.length > 0 && (
            <div data-effects-by-name>
              {pictured.length > 0 && <p className="mb-2 mt-4 text-[13px] text-ink-2">{t("light.unseen")}</p>}
              <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-1.5">
                {!pictured.length && off && byName(off)}
                {unseen.map(byName)}
              </div>
            </div>
          )}
          {kb.ownEffects && (
            <p className="mt-2.5 flex items-center gap-2 text-[12px] text-ink-2">
              <span className="h-1.5 w-1.5 rounded-full bg-ok" aria-hidden />
              {dot}
            </p>
          )}
          {untried.length > 0 && !guideOpen && kb.connection === "usb" && (
            <div className="mt-3">
              <InfoBar
                icon={<Sparkles size={20} strokeWidth={1.6} />}
                title={t("light.more.title")}
                data="more-effects"
                actions={
                  <button type="button" className="btn-secondary" onClick={() => openGuide("moreEffects")} data-light-more>
                    {t("light.more.try")}
                  </button>
                }
              >
                {t("light.more.body", { list: untried.map((e) => t(`fx.${e}` as MessageKey)).join(", ") })}
              </InfoBar>
            </div>
          )}
        </section>

        <section className="@3xl:sticky @3xl:top-4" data-effect-settings>
          <h2 className="section-title">
            <span>{t("light.settings")}</span>
            <span className="text-[13px] font-normal text-ink-2">{current && effectName(current.id, t)}</span>
          </h2>
          <div className="rows">
            {!current && every.length > 0 && <Row title={t("light.pickEffect")} data="pick-effect" />}
            {current && current.id === 0 && <InfoBar tone="warn" title={t("light.offWarning")} />}
            {kb.oneColor && <Row title={t("light.oneColor")} data="one-color" />}
            {current && row && (
              <div className="row row-tall">
                <span className="row-title">{t("light.color")}</span>
                <div className="mt-2">
                  <SwatchRow
                    row={withChange(row, effect)}
                    chosen={swatchAt(row, effect)}
                    onChange={(s) => setEffect(s.ask)}
                    onColor={(color) => setEffect({ color, swatch: row[swatchAt(row, effect)]?.ask.swatch })}
                    label={t("light.color")}
                  />
                </div>
                <span className="row-desc mt-2">
                  {row.some((s) => s.shows?.length === 2)
                    ? t("light.fades")
                    : kb.ownColors?.change
                      ? t("light.swatches.change", { n: kb.ownColors.colors.length })
                      : t("light.swatches")}
                </span>
              </div>
            )}
            {current && kb.ownColors && !row && current.id !== 0 && <Row title={t("light.ownColorsOnly")} data="own-colors-only" />}
            {current?.color && !kb.oneColor && !row && (
              <div className="row row-tall">
                <span className="row-title">{t("light.color")}</span>
                {current.rainbow && <span className="row-desc">{t("light.color.rainbowNote")}</span>}
                <div className="mt-2">
                  <ColorPicker
                    label={t("light.color")}
                    value={effect.color}
                    onChange={(color) => setEffect({ color, rainbow: false })}
                    disabled={current.rainbow && effect.rainbow}
                  />
                </div>
              </div>
            )}
            {current?.rainbow && current.color && !kb.oneColor && !row && (
              <Row title={t("light.rainbow")} desc={t("light.rainbow.desc")}>
                <Toggle state label={t("light.rainbow")} checked={effect.rainbow} onChange={(rainbow) => setEffect({ rainbow })} />
              </Row>
            )}
            {current?.brightness && (
              <div className="row row-tall">
                <span className="flex items-baseline justify-between gap-3">
                  <span className="row-title">{t("light.brightness")}</span>
                  <span className="num text-[13px] text-ink-2">
                    {inRange(effect.brightness, brightness)} / {brightness.max}
                  </span>
                </span>
                <Steps
                  label={t("light.brightness")}
                  value={inRange(effect.brightness, brightness)}
                  onChange={(v) => setEffect({ brightness: v })}
                  min={brightness.min}
                  max={brightness.max}
                />
              </div>
            )}
            {current?.speed && (
              <div className="row row-tall">
                <span className="flex items-baseline justify-between gap-3">
                  <span className="row-title">{t("light.speed")}</span>
                  <span className="num text-[13px] text-ink-2">
                    {inRange(effect.speed, speed)} / {speed.max}
                  </span>
                </span>
                <Steps
                  label={t("light.speed")}
                  value={inRange(effect.speed, speed)}
                  onChange={(v) => setEffect({ speed: v })}
                  min={speed.min}
                  max={speed.max}
                />
              </div>
            )}
            {current && current.directions > 0 && (
              <Row title={t("light.direction")}>
                <select
                  value={directionGroup(effect.direction)}
                  onChange={(e) => setEffect({ direction: Number(e.target.value) })}
                  aria-label={t("light.direction")}
                  className="h-8 min-w-[132px] rounded-md border border-line bg-bg-raise px-2.5 text-[13px]"
                  data-direction
                >
                  {(current.motion ? DIRECTION_LABELS[current.motion] : UNSEEN_DIRECTIONS).map((label, v) => (
                    <option key={v} value={v}>
                      {t(label)}
                    </option>
                  ))}
                </select>
              </Row>
            )}
            {current && current.id !== 0 && !current.brightness && !current.speed && !current.color && !kb.oneColor && (
              <Row title={t("light.noSettings")} />
            )}
          </div>
          {kb.effects.includes(FACTORY.mode) && (
            <button type="button" onClick={() => setEffect(FACTORY)} className="btn-subtle btn-sm mt-2 text-ink-2">
              <RotateCcw size={13} aria-hidden />
              {t("light.factoryReset")}
            </button>
          )}
        </section>
      </div>

      {kb.ownEffects && !kb.facts.confirmsSaves && (
        <p className="max-w-[80ch] text-[12px] text-ink-2" data-light-back>
          {t(kb.tellsLight ? "light.back.tells" : kb.facts.liveLights ? "light.back.silent" : "light.back.sent")}
        </p>
      )}

      <ActionBar
        // Nothing chosen, nothing to save: what comes first instead.
        changes={current || blocked ? changes : null}
        offer={!current ? t("bar.chooseEffect") : chosenThere ? t("bar.chosenThere") : oneMoreLevel({ appliedEffect, savedPerKey }, kb) === "effect" ? t("bar.oneMoreLevel") : null}
        blocked={blocked}
        canSave={canWrite && !!current}
        onSave={applyEffectDraft}
        onAnswer={answerLight}
        onRevert={back ? stay : appliedEffect ? revertEffect : undefined}
        onBack={before ? goBack : undefined}
        back={back}
        step={current && kb.moreEffects.includes(current.id) ? "moreEffects" : "effect"}
        toSee
      />
    </>
  );
}

const NO_COLORS: ColorMap = {};

/** One empty list, so a keyboard without geometry keeps the memos below stable. */
const NO_KEYS: readonly KeyGeo[] = [];

function PerKeyTab({ kb, usb, perKey }: { kb: KeyboardInfo; usb: boolean; perKey: ColorMap }) {
  const t = useT();
  const {
    brush,
    setBrush,
    paint,
    setPerKey,
    perKeyBrightness,
    setPerKeyBrightness,
    livePreview,
    setLivePreview,
    savedPerKey,
    savePerKeyDraft,
    answerLight,
    revertPerKey,
    before,
    goBack,
    stay,
    tool,
    setTool,
  } = useLighting();
  // The design from before the last save is open, not saved.
  const back = useLighting((s) => s.back && s.draft === "per-key");
  const keys = kb.geometry?.keys ?? NO_KEYS;
  const blocked = useWriteBlock(kb, "lighting.per-key");
  // The preview covers every other light (agents, music, the focus timer,
  // reminders): only while the window is on screen, not in the tray.
  const windowShown = useApp((s) => s.windowShown);
  // Nor is there one on keys without live lights: what is painted shows there
  // once it is saved.
  const dark = lacksLive(kb);
  const live = usb && livePreview && !dark && windowShown;

  // Select tool: keys stay selected and every colour pick recolours them.
  // The ref mirrors the state so rapid drags and colour picks never see a
  // stale selection.
  const [selection, setSelection] = useState<ReadonlySet<number>>(() => new Set());
  const selectionRef = useRef<ReadonlySet<number>>(selection);
  const select = (next: ReadonlySet<number>) => {
    selectionRef.current = next;
    setSelection(next);
    // Show the selection's colour in the picker when the keys share one.
    const design = useLighting.getState().perKey;
    const shared = new Set([...next].map((led) => design[led]?.toLowerCase()));
    const [only] = shared;
    if (shared.size === 1 && only) setBrush(only);
  };
  const switchTool = (next: PaintTool) => {
    setTool(next);
    select(new Set());
  };
  const onKeyAction = (led: number, action: KeyAction, additive: boolean) => {
    if (tool === "brush") {
      paint([led], currentBrush());
      return;
    }
    const prev = selectionRef.current;
    if (action === "drag") {
      if (!prev.has(led)) select(new Set([...prev, led]));
    } else if (additive) {
      const next = new Set(prev);
      if (next.has(led)) next.delete(led);
      else next.add(led);
      select(next);
    } else {
      select(new Set([led]));
    }
  };
  const pickColor = (color: string) => {
    setBrush(color);
    if (tool === "select" && selectionRef.current.size) paint([...selectionRef.current], color);
  };
  const eraseSelection = () => paint([...selectionRef.current], null);
  const selectAll = () => select(new Set(keys.map((k) => k.led)));

  // Select-tool shortcuts; ignored while typing in a field. An effect event,
  // so the listener always sees the current keys and handlers without being
  // added again on every render.
  const onShortcut = useEffectEvent((e: KeyboardEvent) => {
    const target = e.target instanceof Element ? e.target : null;
    if (target?.closest("input, textarea, [contenteditable]")) return;
    if (e.key === "Escape") {
      select(new Set());
    } else if ((e.key === "Delete" || e.key === "Backspace") && selectionRef.current.size) {
      e.preventDefault();
      eraseSelection();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      selectAll();
    }
  });
  useEffect(() => {
    if (tool !== "select") return;
    const onKey = (e: KeyboardEvent) => onShortcut(e);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tool]);

  // Stream the design to the keyboard's RAM while previewing; stop on leave.
  // It begins with the first painted key: with none, every key would go dark
  // as the page opens. Once begun, a design that is cleared is shown.
  const timer = useRef<number | undefined>(undefined);
  const begun = useRef(false);
  const painted = Object.keys(perKey).length > 0;
  useEffect(() => {
    if (!live) {
      window.clearTimeout(timer.current);
      begun.current = false;
      setLiveFrame("lighting.preview", null).catch(console.error);
      return;
    }
    if (!painted && !begun.current) return;
    begun.current = true;
    window.clearTimeout(timer.current);
    // Brightness is applied by the backend after calibration, with the
    // firmware's own scale, so the preview matches the stored design.
    timer.current = window.setTimeout(() => {
      setLiveFrame("lighting.preview", toLedColors(perKey), perKeyBrightness).catch(console.error);
    }, 40);
  }, [live, painted, perKey, perKeyBrightness]);
  // A frame still waiting on the timer would restart the stream after the
  // stop and keep it running on another tab (seen when switching tabs
  // within 40 ms of opening this one).
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
      void setLiveFrame("lighting.preview", null).catch(console.error);
    },
    [],
  );

  const byId = useMemo(() => new Map(keys.map((k) => [k.id, k.led])), [keys]);
  const preset = (name: "wasd" | "rainbow" | "home") => {
    const map: ColorMap = {};
    if (name === "rainbow" && kb.geometry) {
      for (const k of keys) {
        const hue = ((k.x + k.w / 2) / kb.geometry.width) * 330;
        map[k.led] = hslHex(hue, 95, 55);
      }
    } else {
      const ids = name === "wasd" ? ["w", "a", "s", "d", "up", "left", "down", "right"] : ["a", "s", "d", "f", "j", "k", "l", "semicolon"];
      for (const id of ids) {
        const led = byId.get(id);
        if (led !== undefined) map[led] = currentBrush();
      }
    }
    setPerKey(map);
  };

  // What differs from the design stored on the keyboard (none stored: everything).
  const base = savedPerKey?.colors ?? {};
  const changedKeys = changedLeds(base, perKey);
  const brightnessChanged = !!savedPerKey && savedPerKey.brightness !== perKeyBrightness;
  const matchesSaved = !!savedPerKey && !brightnessChanged && sameColors(savedPerKey.colors, perKey);
  const changes = matchesSaved
    ? null
    : changedKeys > 0
      ? t("bar.keysChanged", { count: changedKeys })
      : brightnessChanged
        ? t("bar.brightnessChanged")
        : t("bar.notSaved");

  return (
    <>
      {/* Tool and colour, right above the keys they act on. */}
      <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
        <Segmented<PaintTool>
          label={t("light.tool")}
          value={tool}
          onChange={switchTool}
          options={[
            { value: "brush", label: t("light.tool.brush"), icon: <Paintbrush size={13} /> },
            { value: "select", label: t("light.tool.select"), icon: <MousePointer2 size={13} /> },
          ]}
        />
        <ColorPicker inline label={t("light.brush")} value={brush} onChange={pickColor} />
      </div>

      <Plate
        kb={kb}
        colors={perKey}
        onKeyAction={onKeyAction}
        selected={tool === "select" ? selection : undefined}
        tool={tool}
        onBackgroundPress={() => tool === "select" && selection.size > 0 && select(new Set())}
      />

      <div className="-mt-3 flex min-h-8 flex-wrap items-center justify-between gap-x-6 gap-y-2 text-[13px]">
        {tool === "select" && selection.size > 0 ? (
          <span className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <span className="num font-medium text-ink">{t("light.keysSelected", { count: selection.size })}</span>
            <span className="text-[12px] text-ink-3">{t("light.selectShortcuts")}</span>
          </span>
        ) : (
          <span className="max-w-[80ch] text-ink-2">{t(tool === "brush" ? "light.tool.brushHint" : "light.tool.selectHint")}</span>
        )}
        {tool === "select" && (
          <span className="flex flex-wrap gap-2">
            <ToolButton icon={<BoxSelect size={14} />} label={t("light.selectAll")} onClick={selectAll} />
            {selection.size > 0 && (
              <>
                <ToolButton icon={<Eraser size={14} />} label={t("light.eraseSelected")} onClick={eraseSelection} />
                <ToolButton icon={<X size={14} />} label={t("light.deselect")} onClick={() => select(new Set())} />
              </>
            )}
          </span>
        )}
      </div>

      <Rows>
        <Row
          title={t("light.brightness")}
          desc={
            <span className="num">
              {inRange(perKeyBrightness, kb.limits.brightness)} / {kb.limits.brightness.max}
            </span>
          }
        >
          <div className="w-[264px] max-w-full">
            <Steps
              label={t("light.brightness")}
              value={inRange(perKeyBrightness, kb.limits.brightness)}
              onChange={setPerKeyBrightness}
              min={kb.limits.brightness.min}
              max={kb.limits.brightness.max}
            />
          </div>
        </Row>
        <Row title={t("light.presets")}>
          <div className="flex flex-wrap justify-end gap-2">
            <ToolButton label={t("light.preset.wasd")} onClick={() => preset("wasd")} />
            <ToolButton label={t("light.preset.home")} onClick={() => preset("home")} />
            <ToolButton label={t("light.preset.rainbow")} onClick={() => preset("rainbow")} />
          </div>
        </Row>
        <Row title={t("light.tools")} desc={`${t("light.paintHint")} ${t("light.indicatorNote")}`}>
          <div className="flex flex-wrap justify-end gap-2">
            <ToolButton
              icon={<PaintBucket size={14} />}
              label={t("light.fillAll")}
              onClick={() => paint(keys.map((k) => k.led), currentBrush())}
            />
            <ToolButton icon={<Eraser size={14} />} label={t("light.clear")} onClick={() => setPerKey({})} />
          </div>
        </Row>
      </Rows>

      {/* Nothing is read back from it: what it holds can't be shown or kept. */}
      {!kb.facts.confirmsSaves && (
        <p className="max-w-[80ch] text-[12px] text-ink-2" data-paint-replaces>
          {t("light.paint.replaces")}
        </p>
      )}

      <ActionBar
        left={
          <label className="flex items-center gap-2.5 text-[14px]" title={t(dark ? "lack.live.title" : kb.facts.saysLightLingers ? "light.livePreviewHint.aa" : "light.livePreviewHint")}>
            <span className={usb && !dark ? "text-ink" : "text-ink-3"}>{t("light.livePreview")}</span>
            <Toggle label={t("light.livePreview")} checked={livePreview && !dark} onChange={setLivePreview} disabled={!usb || dark} />
          </label>
        }
        changes={changes}
        offer={oneMoreLevel({ appliedEffect: null, savedPerKey }, kb) ? t("bar.oneMoreLevel") : null}
        blocked={blocked}
        canSave={usb}
        onSave={savePerKeyDraft}
        onAnswer={answerLight}
        onRevert={back ? stay : savedPerKey ? revertPerKey : undefined}
        onBack={before ? goBack : undefined}
        back={back}
        step="perKey"
        toSee={!livePreview || dark}
      />
    </>
  );
}

/** Keys whose colour differs between two designs (painted, recoloured or cleared). */
function changedLeds(a: ColorMap, b: ColorMap): number {
  const leds = new Set([...Object.keys(a), ...Object.keys(b)]);
  let n = 0;
  for (const led of leds) if (a[Number(led)]?.toLowerCase() !== b[Number(led)]?.toLowerCase()) n += 1;
  return n;
}

/**
 * The brush colour at the moment of painting. Read from the store, not from
 * the render closure: a key pressed right after a colour change (before
 * React re-renders) must still get the new colour.
 */
const currentBrush = () => useLighting.getState().brush;

function ToolButton({ icon, label, onClick }: { icon?: ReactNode; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="btn-secondary btn-sm"
    >
      {icon}
      {label}
    </button>
  );
}

function hslHex(h: number, s: number, l: number): string {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    const c = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    return Math.round(c * 255)
      .toString(16)
      .padStart(2, "0");
  };
  return `#${f(0)}${f(8)}${f(4)}`;
}
