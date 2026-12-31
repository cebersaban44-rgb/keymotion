// The pictures of the way to the cable (components/ConnectGuide.tsx): two
// for the steps, three for what to try when nothing changed. Drawn dark in
// both themes, like the keyboard. The words beside each picture say what it
// shows, so a screen reader passes them by.

import { useT } from "../lib/i18n";

const BODY = "#2a2d33";
const EDGE = "#474c57";
const KEY = "#3b4049";
const DARK = "#0d0e10";
const METAL = "#c3c7ce";
const TEXT = "#a9a59e";
const BRIGHT = "#ece9e3";
const CABLE = "#ff9a55";
const OTHER = "#8b909a";
const CHARGE = "#fcb34d";
const RIGHT = "#6ccb5f";

/** A block of keys from (x, y): columns, rows, each key's size, the gap. */
function Keys({ x, y, cols, rows, w, h, gap }: { x: number; y: number; cols: number; rows: number; w: number; h: number; gap: number }) {
  return (
    <>
      {Array.from({ length: cols * rows }, (_, n) => (
        <rect key={n} x={x + (n % cols) * (w + gap)} y={y + Math.floor(n / cols) * (h + gap)} width={w} height={h} rx={2} fill={KEY} />
      ))}
    </>
  );
}

/** The connection switch, on USB (`.cn-thumb` moves it there). */
function Switch({ x, y, className }: { x: number; y: number; className?: string }) {
  return (
    <g className={className} fontSize={11} textAnchor="middle">
      <rect x={x} y={y} width={116} height={22} rx={11} fill={DARK} stroke={EDGE} strokeWidth={1.5} />
      <text x={x + 20} y={y - 7} fill={TEXT}>
        2.4G
      </text>
      <text x={x + 58} y={y - 7} fill={CABLE} fontWeight={600} className="cn-usb">
        USB
      </text>
      <text x={x + 96} y={y - 7} fill={TEXT}>
        BT
      </text>
      <rect x={x + 41} y={y + 3} width={34} height={16} rx={8} fill={CABLE} className="cn-thumb" />
    </g>
  );
}

const PICTURE = { "aria-hidden": true, className: "block h-auto w-full" } as const;

/** Step 1, from above: the cable goes into the keyboard and the computer,
 *  and the receiver, when there is one, stays where it is. */
export function CablePicture({ receiver }: { receiver: boolean }) {
  return (
    <svg viewBox="0 0 280 160" {...PICTURE}>
      <rect x={204} y={-14} width={110} height={112} rx={12} fill={BODY} stroke={EDGE} strokeWidth={1.5} />
      <Keys x={217} y={0} cols={7} rows={3} w={9} h={9} gap={3} />
      <rect x={226} y={46} width={60} height={38} rx={5} fill="none" stroke={EDGE} strokeWidth={1.5} />
      {receiver && (
        <>
          <rect x={184} y={10} width={20} height={13} rx={3.5} fill="#5a606c" />
          <g fill="none" stroke={TEXT} strokeWidth={1.7} strokeLinecap="round" opacity={0.75}>
            <path d="M178 12q-4 4.5 0 9" />
            <path d="M172.5 9q-6.5 7.5 0 15" />
          </g>
        </>
      )}
      <path d="M178 60C148 60 152 22 126 22C108 22 104 32 104 46V66" fill="none" stroke={CABLE} strokeWidth={4} strokeLinecap="round" />
      <rect x={177} y={53} width={28} height={14} rx={3.5} fill={CABLE} />
      <g className="cn-plug">
        <path d="M104 62V86" stroke={CABLE} strokeWidth={4} strokeLinecap="round" />
        <rect x={100.5} y={98} width={7} height={8} rx={1.5} fill={METAL} />
        <rect x={97.5} y={82} width={13} height={18} rx={3.5} fill={CABLE} />
      </g>
      <path d="M14 114a12 12 0 0 1 12-12H97V107H111V102H176a12 12 0 0 1 12 12V180H14Z" fill={BODY} stroke={EDGE} strokeWidth={1.5} />
      <Keys x={26} y={115} cols={12} rows={3} w={10.5} h={11} gap={2.5} />
    </svg>
  );
}

/** Step 2, the back of the keyboard: its switch, or Fn and another key. */
export function SwitchPicture() {
  const t = useT();
  return (
    <svg viewBox="0 0 280 160" {...PICTURE}>
      <Keys x={28} y={18} cols={15} rows={1} w={12} h={20} gap={3} />
      <rect x={14} y={30} width={252} height={60} rx={13} fill={BODY} stroke={EDGE} strokeWidth={1.5} />
      <Switch x={32} y={58} />
      <rect x={203} y={58} width={38} height={20} rx={10} fill={DARK} stroke={EDGE} strokeWidth={1.5} />
      <path d="M222 70V112Q222 134 244 134H284" fill="none" stroke={CABLE} strokeWidth={4} />
      <rect x={208} y={61} width={28} height={14} rx={6} fill={CABLE} />
      <g fontSize={12} textAnchor="middle" fill={BRIGHT}>
        <text x={62} y={129} fill={TEXT} textAnchor="end">
          {t("connect.or")}
        </text>
        <rect x={72} y={110} width={36} height={29} rx={6} fill={KEY} stroke={EDGE} />
        <text x={90} y={129} fontWeight={600}>
          Fn
        </text>
        <text x={121} y={129} fill={TEXT}>
          +
        </text>
        <rect x={134} y={110} width={29} height={29} rx={6} fill={KEY} stroke={EDGE} />
        <text x={148.5} y={129}>
          ?
        </text>
      </g>
    </svg>
  );
}

/** The switch slides onto USB. */
function SlidePicture() {
  return (
    <svg viewBox="0 0 150 84" {...PICTURE}>
      <rect x={6} y={14} width={138} height={58} rx={12} fill={BODY} stroke={EDGE} strokeWidth={1.5} />
      <Switch x={17} y={40} className="cn-slide" />
    </svg>
  );
}

/** A cable that only charges, and the one from the keyboard's box. */
function CablesPicture() {
  return (
    <svg viewBox="0 0 150 84" {...PICTURE}>
      <g fill="none" strokeWidth={3.5} strokeLinecap="round">
        <path d="M16 22H36C50 22 48 40 34 40S18 58 32 58H50" stroke={OTHER} />
        <path d="M90 22H106C122 22 120 40 106 40S90 58 104 58H122" stroke={CABLE} />
      </g>
      <rect x={8} y={16} width={14} height={12} rx={3} fill={OTHER} />
      <rect x={46} y={52} width={14} height={12} rx={3} fill={OTHER} />
      <rect x={82} y={16} width={14} height={12} rx={3} fill={CABLE} />
      <rect x={118} y={52} width={14} height={12} rx={3} fill={CABLE} />
      <path d="M50 12l-7 11h6l-3 9 9-12h-6z" fill={CHARGE} />
      <path d="M66 42h9m-4-4l4.5 4-4.5 4" fill="none" stroke={TEXT} strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" />
      <path d="M126 20l5 5 9-10" fill="none" stroke={RIGHT} strokeWidth={2.5} strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** The cable moves to the computer's other port. */
function PortsPicture() {
  return (
    <svg viewBox="0 0 150 84" {...PICTURE}>
      <rect x={84} y={-10} width={90} height={104} rx={12} fill={BODY} stroke={EDGE} strokeWidth={1.5} />
      <Keys x={98} y={2} cols={5} rows={3} w={9} h={9} gap={3} />
      <rect x={81} y={20} width={6} height={16} rx={2} fill={DARK} stroke={EDGE} />
      <rect x={81} y={50} width={6} height={16} rx={2} fill={DARK} stroke={EDGE} />
      <g className="cn-port">
        <path d="M-14 28H58" stroke={CABLE} strokeWidth={4} />
        <rect x={52} y={21} width={26} height={14} rx={3.5} fill={CABLE} />
        <rect x={77} y={24} width={7} height={8} fill={METAL} />
      </g>
    </svg>
  );
}

export const TRY_PICTURES = [SlidePicture, CablesPicture, PortsPicture] as const;
