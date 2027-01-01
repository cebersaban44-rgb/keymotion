// Small drawings for the quick actions: what each kind does, and where
// Keymotion stays when its window is closed. Dark in both themes, like the
// keyboard drawing they stand beside.

import { ChevronUp, Music, Volume2, Wifi } from "lucide-react";
import type { ActionJob } from "../../bindings/ActionJob";
import type { Locale } from "../../lib/i18n/locales";
import { useApp } from "../../lib/store";

const FONT = "Segoe UI, system-ui, sans-serif";

function Window() {
  return <rect x="13" y="6" width="62" height="44" rx="5" fill="#26282d" stroke="#fff" strokeOpacity=".16" />;
}

/** "Hello" in the interface's language, short enough for the drawing. */
const HELLO: Record<Locale, string> = { en: "Hello", tr: "Merhaba", ru: "Привет", "zh-CN": "你好" };

/** 88×56. */
export function Scene({ kind }: { kind: ActionJob["kind"] }) {
  const sample = HELLO[useApp((s) => s.locale)];
  return (
    <svg viewBox="0 0 88 56" aria-hidden className="km-scene">
      {kind === "app" && (
        <>
          <Window />
          <path d="M13 16h62" stroke="#fff" strokeOpacity=".14" />
          <circle cx="19" cy="11" r="1.6" fill="#ff8cc6" />
          <path d="M62 11h2m4 0h2" stroke="#fff" strokeOpacity=".5" strokeLinecap="round" />
          <rect x="33" y="22" width="22" height="22" rx="5" fill="#ff8cc6" />
          <path d="M33 39h22a5 5 0 0 1-5 5H38a5 5 0 0 1-5-5z" fill="#000" fillOpacity=".18" />
          <Music x="37" y="25" width="14" height="14" color="#16171a" strokeWidth={2.2} />
        </>
      )}
      {kind === "path" && (
        <>
          <path
            d="M20 14a4 4 0 0 1 4-4h12l5 5h23a4 4 0 0 1 4 4v23a4 4 0 0 1-4 4H24a4 4 0 0 1-4-4z"
            fill="#c98a2e"
          />
          <rect x="28" y="12" width="33" height="26" rx="2.5" fill="#f4f1ea" />
          <path d="M33 18h20M33 23h14" stroke="#8a857b" strokeWidth="1.6" strokeLinecap="round" />
          <path d="M17 26a3 3 0 0 1 3-3h48a3 3 0 0 1 3 3.4l-2.6 17a4 4 0 0 1-4 3.6H23.6a4 4 0 0 1-4-3.6z" fill="#ffc56b" />
        </>
      )}
      {kind === "web" && (
        <>
          <Window />
          <rect x="18" y="11" width="52" height="10" rx="5" fill="#111114" />
          <circle cx="24" cy="16" r="2.4" fill="#74bcff" />
          <path d="M30 16h22" stroke="#fff" strokeOpacity=".55" strokeWidth="1.6" strokeLinecap="round" />
          <rect x="18" y="26" width="30" height="18" rx="2.5" fill="#74bcff" />
          <path d="M29.5 31.5v7l6-3.5z" fill="#16171a" />
          <path d="M53 28h16M53 33h12M53 38h14" stroke="#fff" strokeOpacity=".28" strokeWidth="1.8" strokeLinecap="round" />
        </>
      )}
      {kind === "text" && (
        <>
          <rect x="13" y="12" width="62" height="32" rx="5" fill="#26282d" stroke="#fff" strokeOpacity=".16" />
          <text x="21" y="32.5" fontSize="12.5" fontWeight="600" fill="#cbb8ff" fontFamily={FONT}>
            {sample}
          </text>
          <path d="M70.5 21v14" stroke="#fff" strokeWidth="1.6" strokeLinecap="round" />
        </>
      )}
      {kind === "focus" && (
        <>
          <circle cx="44" cy="29" r="19" fill="none" stroke="#fff" strokeOpacity=".14" strokeWidth="5" />
          <path d="M44 10a19 19 0 1 1-17.8 25.6" fill="none" stroke="#ff8f7d" strokeWidth="5" strokeLinecap="round" />
          <text x="44" y="33.3" textAnchor="middle" fontSize="11.5" fontWeight="600" fill="#fff" fontFamily={FONT}>
            25
          </text>
        </>
      )}
    </svg>
  );
}

/** A closed window, and the icon beside the clock it goes on in. 300×104. */
export function TrayPicture({ label }: { label: string }) {
  return (
    <svg viewBox="0 0 300 104" role="img" aria-label={label} className="block h-auto w-full">
      <defs>
        <linearGradient id="km-wall" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#1c3557" />
          <stop offset=".55" stopColor="#3a3157" />
          <stop offset="1" stopColor="#7a4a3c" />
        </linearGradient>
      </defs>
      <rect width="300" height="104" fill="url(#km-wall)" />
      <rect
        x="28"
        y="14"
        width="104"
        height="48"
        rx="5"
        fill="#fff"
        fillOpacity=".05"
        stroke="#fff"
        strokeOpacity=".5"
        strokeDasharray="4 4"
      />
      <path d="M118.5 21.5l5 5m0-5l-5 5" stroke="#fff" strokeOpacity=".85" strokeWidth="1.5" strokeLinecap="round" />
      <g fill="none" stroke="#ff9a55" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
        <path d="M140 36c26 0 40 8 43 26" strokeDasharray="1 5" />
        <path d="M178.5 58l4.7 5.5 4-6" />
      </g>
      <rect y="70" width="300" height="34" fill="#16171b" fillOpacity=".9" />
      <ChevronUp x="152" y="80" width="14" height="14" color="#e6e6e6" strokeWidth={1.7} />
      <Wifi x="205" y="80" width="14" height="14" color="#e6e6e6" strokeWidth={1.7} />
      <Volume2 x="225" y="80" width="14" height="14" color="#e6e6e6" strokeWidth={1.7} />
      <rect x="172" y="75" width="24" height="24" rx="5" fill="#ff9a55" fillOpacity=".24" stroke="#ff9a55" strokeWidth="1.5" />
      <image href="/app-icon.svg" x="176" y="79" width="16" height="16" />
      <text x="288" y="90.5" fill="#f2f2f2" fontSize="8.5" fontFamily={FONT} textAnchor="end">
        14:32
      </text>
    </svg>
  );
}
