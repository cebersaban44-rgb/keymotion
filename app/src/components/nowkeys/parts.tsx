// The small pieces of the "On the keyboard now" view: a key cap that is lit
// or not, a tiny keyboard with a feature's look, and a sentence with its
// stressed words.

import { Keyboard, type LucideIcon } from "lucide-react";
import { useMemo, type CSSProperties } from "react";
import type { GeometryInfo } from "../../bindings/GeometryInfo";
import type { KeyGeo } from "../../bindings/KeyGeo";
import type { LightLayer } from "../../bindings/LightLayer";
import { LIGHTS } from "./lights";

type Vars = CSSProperties & Record<`--${string}`, string | number>;

const RAINBOW = "linear-gradient(90deg,#ff9d8a,#f2c14e,#8fd66b,#5cc9d6,#9fa8ff,#f08fd0)";

/** A key cap: lit in the feature's colour, dark while it waits. */
export function Cap({
  icon: Icon,
  look,
  color,
  size = "md",
}: {
  icon: LucideIcon;
  look: "lit" | "own" | "past" | "wait" | "off";
  color?: string | null;
  size?: "sm" | "md" | "chip" | "lg";
}) {
  const style: Vars = { "--face": look === "own" ? RAINBOW : (color ?? "transparent"), "--glow": look === "own" ? "#f2c14e" : (color ?? "transparent") };
  const px = { sm: 16, md: 18, chip: 18, lg: 22 }[size];
  return (
    <span className="now-cap" data-look={look} data-size={size} style={style} aria-hidden>
      <Icon size={px} strokeWidth={1.7} />
    </span>
  );
}

/** `<b>` in a text is what is stressed. */
export function Said({ text }: { text: string }) {
  return (
    <>
      {text.split(/<b>(.*?)<\/b>/).map((part, i) =>
        i % 2 ? (
          <b key={i} className="font-semibold">
            {part}
          </b>
        ) : (
          part
        ),
      )}
    </>
  );
}

const hue = (x: number) => `hsl(${Math.round((x * 17) % 360)} 72% 60%)`;
const NUMBERS = new Set(["grave", "1", "2", "3", "4", "5", "6", "7"]);
const Q_ROW = new Set(["q", "w", "e", "r", "t"]);
const A_ROW = new Set(["a", "s", "d"]);
const GAME = new Set(["w", "a", "s", "d", "q", "e", "r", "f", "space", "lshift", "lctrl", "1", "2", "3", "4", "5"]);

/** A feature's look on this keyboard, in its own colours; null: that key
 *  stays dark. */
function look(light: LightLayer | "own", g: GeometryInfo): (k: KeyGeo) => string | null {
  const c = light === "own" ? "" : LIGHTS[light].color;
  const x = (k: KeyGeo) => (k.x + k.w / 2) / g.width;
  switch (light) {
    case "own":
      return (k) => hue((k.x / g.width) * 20.5);
    case "nudges":
      return (k) => (Math.abs(x(k) - 0.42) < 0.17 ? c : null);
    case "reminders": {
      const one = ["f9", "9", "p"].find((id) => g.keys.some((k) => k.id === id));
      return (k) => (k.id === one ? c : null);
    }
    case "alerts": {
      const row = g.keys.some((k) => k.id === "f9") ? ["f9", "f10", "f11"] : ["7", "8", "9"];
      return (k) => (row.includes(k.id) ? c : null);
    }
    case "agent":
      return () => c;
    case "timer":
      return (k) => (x(k) < 0.6 ? c : null);
    case "game":
      return (k) => (GAME.has(k.id) ? c : null);
    case "music":
      return (k) => {
        const h = 0.42 + 0.34 * Math.sin(k.x * 0.9 + 2.8) + 0.24 * Math.sin(k.x * 0.37 - 4.4);
        const up = (g.height - k.y) / g.height;
        return up < h + 0.16 ? (up > 0.55 ? "#ffb066" : up > 0.3 ? "#ff8a86" : c) : null;
      };
    case "gauges":
      return (k) => (NUMBERS.has(k.id) ? "#6fdc97" : Q_ROW.has(k.id) ? "#5caaff" : A_ROW.has(k.id) ? "#ffc04d" : null);
    case "profile":
      return (k) => (k.y > 0.9 && k.y < g.height - 1.4 && x(k) < 0.72 ? c : null);
  }
}

/** The keyboard, tiny, as the feature lights it: filled while it does,
 *  outlined while it is on and waits, grey when it is off. */
export function Thumb({ light, geometry: g, state }: { light: LightLayer | "own"; geometry: GeometryInfo | null; state: "lit" | "wait" | "off" }) {
  const keys = useMemo(() => {
    if (!g) return null;
    const color = look(light, g);
    return g.keys.map((k) => {
      const c = color(k);
      return (
        <rect
          key={k.led}
          x={k.x + 0.07}
          y={k.y + 0.07}
          width={k.w - 0.14}
          height={k.h - 0.14}
          rx={0.16}
          className={c ? "on" : undefined}
          style={c ? ({ "--k": c } as Vars) : undefined}
        />
      );
    });
  }, [g, light]);
  // Without the key layout (no keyboard yet), the feature's cap stands for it.
  if (!g || !keys)
    return (
      <span className="grid w-[72px] place-items-center">
        <Cap
          icon={light === "own" ? Keyboard : LIGHTS[light].icon}
          look={state === "lit" ? (light === "own" ? "own" : "lit") : state}
          color={light === "own" ? null : LIGHTS[light].color}
          size="sm"
        />
      </span>
    );
  return (
    <span className="now-thumb" data-state={state} aria-hidden>
      <svg viewBox={`0 0 ${g.width} ${g.height}`} preserveAspectRatio="xMidYMid meet">
        {keys}
      </svg>
    </span>
  );
}
