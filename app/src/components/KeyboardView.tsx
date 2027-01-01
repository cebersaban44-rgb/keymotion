import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import type { Connection } from "../bindings/Connection";
import type { GeometryInfo } from "../bindings/GeometryInfo";
import type { KeyGeo } from "../bindings/KeyGeo";
import { useT } from "../lib/i18n";
import { capOf, colorNameKey, keyLegend, keyRole, parseColor } from "../lib/keyColor";
import { KeyPainter, lookOf, rainbow, REACH } from "../lib/keyDrawing";
import { CASE, keySize, legendSize, MAX_KEY, type LegendSize } from "../lib/keyScale";
import { isAk980 } from "../lib/panel";
import { useApp } from "../lib/store";
import { GifPicture, useGifPage } from "../pages/screen/common";

interface Props {
  geometry: GeometryInfo;
  battery?: number | null;
  connection: Connection;
  /**
   * The keyboard's model: with it the drawing shows the keyboard's screen,
   * the picture the app put there. The AK980's own clock page is known too;
   * another keyboard's isn't, so without a picture its screen stays dark, as
   * every screen does without this.
   */
  modelId?: string;
  /**
   * led → CSS colour ("#rrggbb" or "rgb(r,g,b)") the key is lit with. Lit
   * keys take the colour on the whole cap; keys missing from the map (or
   * black) are drawn unlit. `null`/`undefined` plays an idle rainbow, a
   * stand-in when the real lights are unknown.
   */
  colors?: Record<number, string> | null;
  /**
   * "lights" (default): the drawing shows key lights. "plain": every cap
   * unlit and no colour in the key names (keymap).
   */
  look?: "lights" | "plain";
  /** Small preview (focus timer, gauges): a dark screen, and the light
   *  follows its frames at once. */
  compact?: boolean;
  /** How many keys wide the drawing next to this one is: both then have
   *  keys of the same size. */
  beside?: number;
  /** Accessible name of the drawing when its keys are not buttons. */
  label?: string;
  /**
   * Makes keys interactive. `press` on pointer down (or Enter/Space on a
   * focused key), `drag` when the pointer enters a key with the button
   * held. `additive` is true while Ctrl, Shift or ⌘ is held.
   */
  onKeyAction?: (led: number, action: KeyAction, additive: boolean) => void;
  /** Keys drawn with a selection ring. */
  selected?: ReadonlySet<number>;
  /** Pointer and ARIA semantics: painting (default) or selecting keys. */
  tool?: "brush" | "select";
  /**
   * led → legend shown instead of the keycap label, with the original
   * label small underneath (keymap view).
   */
  legends?: Record<number, Legend>;
  /** led → extra class on the key (`is-pending`, `is-locked`, `is-pressed`, …). */
  keyClass?: Record<number, string>;
}

export interface Legend {
  main: ReactNode;
  /** Text for assistive technology when `main` is an icon. */
  text: string;
  sub?: ReactNode;
}

export type KeyAction = "press" | "drag";

/** Ticks once a second; kept local so only the mini screen re-renders. */
function useNow() {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1_000);
    return () => clearInterval(id);
  }, []);
  return now;
}

type Vars = CSSProperties & Record<`--${string}`, string | number>;

const STILL = "(prefers-reduced-motion: reduce)";

/**
 * The keys' canvas: painted when the light, the size or the screen's scale
 * changes. Resolves the legends' size too, which only changes at thresholds.
 */
function usePainter(g: GeometryInfo, units: number, colors: Props["colors"], keyClass: Props["keyClass"], { plain, compact }: { plain: boolean; compact: boolean }) {
  const stage = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const painter = useRef<KeyPainter | null>(null);
  const [legends, setLegends] = useState<LegendSize>("full");
  const windowShown = useApp((s) => s.windowShown);
  const inView = useRef(true);
  const [still, setStill] = useState(() => matchMedia(STILL).matches);

  useLayoutEffect(() => {
    painter.current = new KeyPainter(canvas.current!);
    return () => {
      painter.current?.dispose();
      painter.current = null;
    };
  }, []);

  useLayoutEffect(() => {
    const el = stage.current!;
    let scale: MediaQueryList | null = null;
    const measure = () => {
      // Its own width, whatever an opening window scales it to.
      const u = keySize(parseFloat(getComputedStyle(el).width), units);
      setLegends(legendSize(u));
      painter.current?.size(g, u, Math.min(2, window.devicePixelRatio));
    };
    const scaled = () => {
      scale?.removeEventListener("change", scaled);
      scale = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      scale.addEventListener("change", scaled);
      measure();
    };
    scaled();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => {
      ro.disconnect();
      scale?.removeEventListener("change", scaled);
    };
  }, [g, units]);

  // Nothing moves while nobody can see it, nor with Windows' animations off.
  useEffect(() => {
    const seen = () => painter.current?.visible(inView.current && windowShown && !document.hidden);
    const io = new IntersectionObserver(([e]) => {
      inView.current = e!.isIntersecting;
      seen();
    });
    io.observe(stage.current!);
    document.addEventListener("visibilitychange", seen);
    const media = matchMedia(STILL);
    const motion = () => setStill(media.matches);
    media.addEventListener("change", motion);
    seen();
    return () => {
      io.disconnect();
      document.removeEventListener("visibilitychange", seen);
      media.removeEventListener("change", motion);
    };
  }, [windowShown]);

  const idle = !plain && colors == null;
  const look = useMemo(() => {
    const down = new Set(g.keys.filter((k) => keyClass?.[k.led]?.includes("is-pressed")).map((k) => k.led));
    return idle ? null : lookOf(g.keys, (k) => (plain ? null : parseColor(colors?.[k.led])), down);
  }, [g, colors, keyClass, plain, idle]);
  useLayoutEffect(() => {
    if (look) painter.current?.show(look, !compact && !still);
    else if (still) painter.current?.show(rainbow(g.keys, 0), false);
    else painter.current?.move((ms) => rainbow(g.keys, ms));
  }, [look, g, compact, still]);

  return { stage, canvas, legends, idle };
}

/**
 * Top-down drawing of the keyboard from the model's measured geometry, the
 * one used everywhere in the app: a case, the keys in it at their places and
 * the keyboard's screen and knob. Keys are drawn at one size on every
 * keyboard as far as there is room, so a small keyboard looks small. The case
 * and the caps are plain greys in both themes, because nobody told us their
 * colour; a lit cap takes its light's.
 */
export function KeyboardView({
  geometry: g,
  battery,
  connection,
  modelId,
  colors,
  look = "lights",
  compact = false,
  beside = 0,
  label,
  onKeyAction,
  selected,
  tool = "brush",
  legends,
  keyClass,
}: Props) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const plain = look === "plain";
  const units = Math.max(g.width, beside);
  const { stage, canvas, legends: shown, idle } = usePainter(g, units, colors, keyClass, { plain, compact });
  const vars: Vars = {
    "--u": `min(${MAX_KEY}px, 100cqw / ${units + 2 * CASE})`,
    "--case": CASE,
    "--reach": REACH,
    "--cols": g.width,
    "--rows": g.height,
  };
  const paintable = !!onKeyAction;
  // Always the page's latest: the keys themselves stay as they are.
  const act = useRef(onKeyAction);
  useLayoutEffect(() => {
    act.current = onKeyAction;
  });
  const at = (x: number, y: number, w: number, h: number): CSSProperties => ({
    left: `calc(${x + CASE} * var(--u))`,
    top: `calc(${y + CASE} * var(--u))`,
    width: `calc(${w} * var(--u))`,
    height: `calc(${h} * var(--u))`,
  });

  const keys = g.keys.map((k) => {
    const name = k.label || k.id;
    const rgb = plain || idle ? null : parseColor(colors?.[k.led]);
    const legend = legends?.[k.led];
    let aria: string | undefined;
    if (!paintable) aria = undefined;
    else if (legend) aria = t("kb.key.action", { key: name, action: legend.text });
    else if (!plain && !idle) {
      const color = colorNameKey(rgb);
      aria = color ? t("kb.key.color", { key: name, color: t(color).toLocaleLowerCase(locale) }) : t("kb.key.off", { key: name });
    } else aria = name;
    const cls = [
      "kb-key",
      `ink-${idle ? "dark" : capOf(rgb, keyRole(k.hid)).ink}`,
      keyLegend(k).length >= 4 && k.w <= 1 ? "kb-long" : "",
      selected?.has(k.led) ? "is-selected" : "",
      keyClass?.[k.led] ?? "",
    ]
      .filter(Boolean)
      .join(" ");
    return (
      <Key
        key={k.id}
        k={k}
        cls={cls}
        lit={rgb ? `rgb(${rgb.join(" ")})` : undefined}
        aria={aria}
        chosen={paintable && tool === "select" ? (selected?.has(k.led) ?? false) : undefined}
        act={paintable ? act : null}
        legend={legend}
      />
    );
  });

  return (
    <div
      ref={stage}
      className="kb-stage"
      role={!paintable && label ? "img" : undefined}
      aria-label={!paintable ? label : undefined}
      aria-hidden={!paintable && !label ? true : undefined}
    >
      <div
        className={[
          "kb",
          paintable ? "kb-paint" : "",
          tool === "select" ? "kb-select" : "",
          shown === "none" ? "kb-nolegend" : shown === "main" ? "kb-nosub" : "",
        ]
          .filter(Boolean)
          .join(" ")}
        style={vars}
      >
        <canvas ref={canvas} className="kb-keys" aria-hidden />
        {keys}
        {g.screen && (
          <div className="kb-screen" style={at(g.screen.x, g.screen.y, g.screen.w, g.screen.h)}>
            {!compact && modelId && (isAk980(modelId) ? <MiniScreen battery={battery ?? null} connection={connection} /> : <Picture />)}
          </div>
        )}
        {g.knob && <div className="kb-knob" style={at(g.knob.x, g.knob.y, g.knob.d, g.knob.d)} />}
      </div>
    </div>
  );
}

/** One key: its legend, and what a click on it does. The cap itself is on
 *  the canvas behind. */
const Key = memo(function Key({
  k,
  cls,
  lit,
  aria,
  chosen,
  act,
  legend,
}: {
  k: KeyGeo;
  cls: string;
  /** The light on it, for the tests. */
  lit?: string;
  aria?: string;
  chosen?: boolean;
  act: { current: Props["onKeyAction"] } | null;
  legend?: Legend;
}) {
  const style: Vars = { "--x": k.x, "--y": k.y, "--w": k.w, "--h": k.h };
  const text = <KeyLegend label={keyLegend(k)} legend={legend} />;
  if (!act)
    return (
      <div className={cls} style={style} data-key={k.id} data-lit={lit}>
        {text}
      </div>
    );
  const additive = (e: KeyboardEvent | PointerEvent) => e.ctrlKey || e.shiftKey || e.metaKey;
  return (
    <button
      type="button"
      className={cls}
      style={style}
      data-key={k.id}
      data-lit={lit}
      aria-label={aria}
      aria-pressed={chosen}
      onPointerDown={(e) => {
        e.preventDefault();
        act.current?.(k.led, "press", additive(e));
      }}
      onPointerEnter={(e) => {
        if (e.buttons & 1) act.current?.(k.led, "drag", true);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          act.current?.(k.led, "press", additive(e));
        }
      }}
    >
      {text}
    </button>
  );
});

function KeyLegend({ label, legend }: { label: string; legend?: Legend }) {
  if (!legend) return <span className="kb-cap">{label}</span>;
  return (
    <>
      <span className="kb-legend">{legend.main}</span>
      {legend.sub !== undefined && <span className="sub">{legend.sub}</span>}
    </>
  );
}

/** Another keyboard's screen: the picture the app put there, else dark. */
function Picture() {
  const gif = useGifPage();
  if (!gif.shown && !gif.showsLive) return null;
  return (
    <div className="h-full bg-black" data-kb-picture>
      <GifPicture gif={gif} />
    </div>
  );
}

const pad = (n: number) => String(n).padStart(2, "0");

/**
 * The AK980's window. On the left what its screen shows, the same as on the
 * Overview's glass strip: the picture the app put there, else an imitation
 * of the stock home page, matched to a photo of the real panel (2026-11-10):
 * blue status card with date, charge state, clock with seconds and the
 * status chips (WIN, USB, 2.4G, BT1, Win lock, Caps, Num). On the right the
 * line-art mountains printed on black.
 */
function MiniScreen({ battery, connection }: { battery: number | null; connection: Connection }) {
  const gif = useGifPage();
  const picture = !!gif.shown || gif.showsLive;
  return (
    <>
      <HomePage battery={battery} connection={connection} />
      {picture && (
        <div className="absolute inset-y-0 left-0 aspect-[240/135] bg-black" data-kb-picture>
          <GifPicture gif={gif} />
        </div>
      )}
    </>
  );
}

function HomePage({ battery, connection }: { battery: number | null; connection: Connection }) {
  const now = useNow();
  const date = `${now.getFullYear()}/${pad(now.getMonth() + 1)}/${pad(now.getDate())}`;
  const time = `${pad(now.getHours())}: ${pad(now.getMinutes())}: ${pad(now.getSeconds())}`;
  const level = battery == null ? 4 : Math.max(1, Math.round(battery / 25));
  const mono = "JetBrains Mono Variable, monospace";
  // Lining serif digits like the panel's clock (Georgia uses old-style figures).
  const clockFont = "'Times New Roman', Times, serif";

  // Chip colours as on the panel; the active connection is filled.
  const chips: { label: string; color: string; active: boolean }[] = [
    { label: "WIN", color: "#5fe3ff", active: true },
    { label: "USB", color: "#8a6bff", active: connection === "usb" },
    { label: "2.4", color: "#7ee08a", active: connection === "dongle" },
    { label: "BT1", color: "#3aa0ff", active: connection === "bluetooth" },
    { label: "lock", color: "#e8d24a", active: false },
    { label: "A", color: "#e8d24a", active: false },
    { label: "1", color: "#e8d24a", active: false },
  ];

  return (
    <svg viewBox="0 0 300 100" width="100%" height="100%" preserveAspectRatio="xMidYMid slice">
      <defs>
        <linearGradient id="status" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#123a73" />
          <stop offset="1" stopColor="#0a2550" />
        </linearGradient>
      </defs>
      <rect width="300" height="100" fill="#020305" />
      <rect x="3" y="4" width="146" height="92" rx="6" fill="url(#status)" />
      <text x="12" y="22" fill="#7fd3ff" fontFamily={mono} fontSize="11">
        {date}
      </text>
      {/* charge bolt + battery */}
      <path d="M113 12 l-4 7 h3 l-2 6 l5 -8 h-3 l2 -5 z" fill="#5fe3ff" />
      <rect x="120" y="12" width="20" height="10" rx="1.5" fill="none" stroke="#5fe3ff" strokeWidth="1.3" />
      <rect x="140.5" y="15" width="1.6" height="4" fill="#5fe3ff" />
      {Array.from({ length: 4 }, (_, i) => (
        <rect key={i} x={122 + i * 4.3} y="14" width="3.2" height="6" fill={i < level ? "#5fe3ff" : "#163a5a"} />
      ))}
      <text x="76" y="56" textAnchor="middle" fill="#f4f8ff" fontFamily={clockFont} fontSize="26">
        {time}
      </text>
      {chips.map((c, i) => (
        <g key={c.label} transform={`translate(${9 + i * 19.6} 72)`}>
          <rect
            width="17"
            height="16"
            rx="3"
            fill={c.active ? c.color : "none"}
            fillOpacity={c.active ? 0.85 : 0}
            stroke={c.color}
            strokeWidth="1.3"
          />
          {c.label === "lock" ? (
            // Win-lock padlock: shackle + body.
            <g fill="none" stroke={c.active ? "#071426" : c.color} strokeWidth="1.2">
              <path d="M6 7.5 V5.6 a2.5 2.5 0 0 1 5 0 V7.5" />
              <rect x="4.6" y="7.5" width="7.8" height="5.6" rx="1" />
            </g>
          ) : (
            <text
              x="8.5"
              y="11.5"
              textAnchor="middle"
              fill={c.active ? "#071426" : c.color}
              fontFamily={mono}
              fontSize={c.label.length > 2 ? 6 : 9}
              fontWeight="700"
            >
              {c.label}
            </text>
          )}
        </g>
      ))}
      {/* line-art mountains and birds, as in the stock artwork */}
      <g transform="translate(156 0)" stroke="#d6d9dc" strokeWidth="1.1" fill="none" strokeLinejoin="round">
        <path d="M4 92 L26 48 L36 58 L56 22 L70 44 L84 30 L104 62 L118 40 L136 76" />
        <path d="M26 48 L30 66 L40 74 M56 22 L50 46 L62 64 L74 90 M84 30 L80 52 L94 72 M118 40 L112 60 L124 82" opacity="0.7" />
        <path d="M40 92 L64 70 L88 92" opacity="0.6" />
        <path d="M70 14 l3 2 l3 -2 M96 10 l3 2 l3 -2 M118 18 l2.5 1.6 l2.5 -1.6" strokeWidth="0.9" />
      </g>
    </svg>
  );
}
