// Hand-crafted vector atmosphere: refined dusk-studio scenes, sakura blossoms,
// and the RhythmSync studio cat mascot across every page.
// Every SVG scopes its <defs> IDs with React useId() so gradients never collide.
import { useId } from "react";

/** Realistic notched sakura petal silhouette (centered around origin, pointing up). */
const PETAL_PATH =
  "M 0 -10.5 C 1.8 -10.5 3.6 -9.4 5.2 -7.6 C 7.6 -4.8 7.8 0.2 5.4 4.8 C 3.8 7.8 1.6 9.6 0 10.6 C -1.6 9.6 -3.8 7.8 -5.4 4.8 C -7.8 0.2 -7.6 -4.8 -5.2 -7.6 C -3.6 -9.4 -1.8 -10.5 -0.9 -10.5 L 0 -7.6 L 0.9 -10.5 Z";

/** Soft 4-point sparkle star path centered at (cx, cy). */
function sparklePath(cx: number, cy: number, r: number): string {
  const k = r * 0.24;
  return `M ${cx} ${cy - r} Q ${cx + k} ${cy - k} ${cx + r} ${cy} Q ${cx + k} ${cy + k} ${cx} ${cy + r} Q ${cx - k} ${cy + k} ${cx - r} ${cy} Q ${cx - k} ${cy - k} ${cx} ${cy - r} Z`;
}

export function PetalDefs({ prefix }: { prefix: string }) {
  return (
    <defs>
      <linearGradient id={`${prefix}-pFill`} x1="0" y1="0" x2="0.2" y2="1">
        <stop offset="0%" stopColor="#fbd3e8" />
        <stop offset="52%" stopColor="#e8a4d2" />
        <stop offset="100%" stopColor="#9f6ec7" />
      </linearGradient>
      <linearGradient id={`${prefix}-pLight`} x1="0" y1="0" x2="0.15" y2="1">
        <stop offset="0%" stopColor="#fff0f8" />
        <stop offset="48%" stopColor="#f6c4e1" />
        <stop offset="100%" stopColor="#c58ed9" />
      </linearGradient>
      <radialGradient id={`${prefix}-pCore`} cx="50%" cy="50%" r="50%">
        <stop offset="0%" stopColor="#fff7fb" />
        <stop offset="55%" stopColor="#f3b1d4" />
        <stop offset="100%" stopColor="#b578c9" stopOpacity="0" />
      </radialGradient>
    </defs>
  );
}

export function Flower({
  x,
  y,
  r,
  rot = 0,
  light = false,
  prefix,
}: {
  x: number;
  y: number;
  r: number;
  rot?: number;
  light?: boolean;
  prefix: string;
}) {
  const fill = light ? `url(#${prefix}-pLight)` : `url(#${prefix}-pFill)`;
  return (
    <g transform={`translate(${x} ${y}) rotate(${rot}) scale(${r / 11})`}>
      {[0, 72, 144, 216, 288].map((a) => (
        <g key={a} transform={`rotate(${a}) translate(0 -8.2)`}>
          <path d={PETAL_PATH} fill={fill} />
          <path d="M 0 -5.5 L 0 5.5" stroke="#fff4fa" strokeWidth="0.55" strokeLinecap="round" opacity="0.42" />
        </g>
      ))}
      <circle r="4.2" fill={`url(#${prefix}-pCore)`} />
      {[12, 62, 118, 174, 230, 286, 332].map((a, idx) => {
        const rad = (a * Math.PI) / 180;
        const dist = idx % 2 === 0 ? 4.8 : 3.6;
        const sx = Math.cos(rad) * dist;
        const sy = Math.sin(rad) * dist;
        return (
          <g key={a}>
            <line x1="0" y1="0" x2={sx} y2={sy} stroke="#ffeef7" strokeWidth="0.45" opacity="0.7" />
            <circle cx={sx} cy={sy} r="0.85" fill="#fff6d6" opacity="0.92" />
          </g>
        );
      })}
      <circle r="1.9" fill="#f7c0db" />
    </g>
  );
}

/** Precision sakura-timing brand mark for the sidebar. */
export function Logo({ size = 62 }: { size?: number }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg className="logo-bloom" width={size} height={size} viewBox="-44 -44 88 88" aria-hidden>
      <defs>
        <linearGradient id={`${id}-petal`} x1="0" y1="-1" x2="0.35" y2="1">
          <stop offset="0%" stopColor="#efe4ff" />
          <stop offset="48%" stopColor="#c99df4" />
          <stop offset="100%" stopColor="#f4a5cc" />
        </linearGradient>
        <linearGradient id={`${id}-petalInner`} x1="0" y1="-1" x2="0" y2="1">
          <stop offset="0%" stopColor="#ffffff" stopOpacity="0.65" />
          <stop offset="100%" stopColor="#f2a7cb" stopOpacity="0" />
        </linearGradient>
        <radialGradient id={`${id}-glow`} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#f2a7cb" stopOpacity="0.36" />
          <stop offset="60%" stopColor="#b59cff" stopOpacity="0.12" />
          <stop offset="100%" stopColor="#b59cff" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`${id}-ring`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#c4b0ff" stopOpacity="0.65" />
          <stop offset="50%" stopColor="#f5abce" stopOpacity="0.25" />
          <stop offset="100%" stopColor="#8fd8e4" stopOpacity="0.6" />
        </linearGradient>
      </defs>
      {/* Ambient studio halo */}
      <circle r="40" fill={`url(#${id}-glow)`} />
      {/* Precision timing dial ring with cardinal micro-ticks */}
      <circle r="35.5" fill="none" stroke={`url(#${id}-ring)`} strokeWidth="1.15" strokeDasharray="34 8 10 8" />
      {[0, 90, 180, 270].map((a) => (
        <line
          key={a}
          x1="0"
          y1="-39"
          x2="0"
          y2="-35"
          stroke="#e8dcff"
          strokeWidth="1.2"
          strokeLinecap="round"
          opacity="0.6"
          transform={`rotate(${a})`}
        />
      ))}
      {/* Five notched sakura petals with soft inner highlight */}
      {[0, 72, 144, 216, 288].map((a) => (
        <g key={a} transform={`rotate(${a})`}>
          <path
            d="M 0 -5.5 C 8.5 -12.5 14 -22.5 6.8 -30.5 C 3.5 -34 1.2 -30.5 0 -27.2 C -1.2 -30.5 -3.5 -34 -6.8 -30.5 C -14 -22.5 -8.5 -12.5 0 -5.5 Z"
            fill={`url(#${id}-petal)`}
            opacity="0.95"
          />
          <path
            d="M 0 -8.5 C 3.8 -13.5 5.4 -20 2.5 -25.2 C 0.8 -22.8 -0.8 -22.8 -2.5 -25.2 C -5.4 -20 -3.8 -13.5 0 -8.5 Z"
            fill={`url(#${id}-petalInner)`}
          />
        </g>
      ))}
      {/* Luminous pearl-blossom center */}
      <circle r="6.2" fill="#231932" opacity="0.45" />
      <circle r="4.6" fill="#fff5fa" />
      <circle r="2.2" fill="#f29cc6" />
      <circle cx="-1.1" cy="-1.2" r="0.9" fill="#ffffff" />
    </svg>
  );
}

/** Reusable studio cat drawing helper with layered fur shading, ear tufts, paws & expression. */
function StudioCat({
  prefix,
  pose = "sleep",
  scale = 1,
  x = 0,
  y = 0,
}: {
  prefix: string;
  pose?: "sleep" | "curious" | "listen" | "ready";
  scale?: number;
  x?: number;
  y?: number;
}) {
  return (
    <g transform={`translate(${x} ${y}) scale(${scale})`}>
      <defs>
        <linearGradient id={`${prefix}-fur`} x1="0" y1="0" x2="0.2" y2="1">
          <stop offset="0%" stopColor="#efe8ff" />
          <stop offset="55%" stopColor="#d1c3ee" />
          <stop offset="100%" stopColor="#9c8bc4" />
        </linearGradient>
        <linearGradient id={`${prefix}-furHi`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#faf5ff" />
          <stop offset="65%" stopColor="#dfd3f5" />
          <stop offset="100%" stopColor="#b9a8de" />
        </linearGradient>
        <linearGradient id={`${prefix}-earIn`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#f9c2de" />
          <stop offset="100%" stopColor="#d989b4" />
        </linearGradient>
      </defs>

      {pose === "sleep" && (
        <g className="cat-breathe">
          {/* Curled tail with soft tip highlight */}
          <path
            className="cat-tail"
            d="M 46 15 C 72 17 82 2 70 -7 C 61 -14 52 -5 58 2"
            stroke="#b5a5da"
            strokeWidth="8.5"
            fill="none"
            strokeLinecap="round"
          />
          <path
            className="cat-tail"
            d="M 59 -5 C 67 -10 74 -3 70 4"
            stroke="#e9dffb"
            strokeWidth="2.5"
            fill="none"
            strokeLinecap="round"
            opacity="0.7"
          />
          {/* Plush curled body */}
          <path
            d="M -56 20 C -58 -12 -22 -28 16 -24 C 48 -21 62 -3 58 19 C 56 23 -54 24 -56 20 Z"
            fill={`url(#${prefix}-fur)`}
          />
          {/* Subtle back tabby markings */}
          <path d="M 6 -23 C 10 -15 11 -10 9 -6" stroke="#a290cc" strokeWidth="3.2" strokeLinecap="round" opacity="0.45" fill="none" />
          <path d="M 18 -22 C 21 -14 21 -9 19 -5" stroke="#a290cc" strokeWidth="3" strokeLinecap="round" opacity="0.4" fill="none" />
          <path d="M 30 -18 C 32 -12 31 -7 29 -4" stroke="#a290cc" strokeWidth="2.6" strokeLinecap="round" opacity="0.35" fill="none" />
          {/* Rim highlight along back */}
          <path d="M -18 -21 C 4 -26 28 -23 44 -14" stroke="#fff6fd" strokeWidth="1.6" strokeLinecap="round" opacity="0.55" fill="none" />
          {/* Head */}
          <g transform="translate(-31 -4)">
            {/* Left & right ears */}
            <path d="M -21 -11 L -22 -33 L -4 -21 Z" fill={`url(#${prefix}-furHi)`} stroke="#d7caf2" strokeWidth="1.2" strokeLinejoin="round" />
            <path d="M -18 -13 L -19 -26 L -8 -18 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
            <path d="M 5 -21 L 20 -34 L 22 -11 Z" fill={`url(#${prefix}-furHi)`} stroke="#d7caf2" strokeWidth="1.2" strokeLinejoin="round" />
            <path d="M 9 -18 L 18 -27 L 19 -13 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
            {/* Rounded face with soft cheek puffs */}
            <path
              d="M -25 2 C -26 -14 -14 -24 0 -24 C 14 -24 26 -14 25 2 C 25 14 14 21 0 21 C -14 21 -25 14 -25 2 Z"
              fill={`url(#${prefix}-furHi)`}
            />
            {/* Forehead tabby wisps */}
            <path d="M -4 -20 L -3 -14 M 0 -21 L 0 -13 M 4 -20 L 3 -14" stroke="#9f8ec9" strokeWidth="1.7" strokeLinecap="round" opacity="0.55" />
            {/* Peaceful sleeping crescent eyes */}
            <path d="M -14 2 Q -9 6.5 -4 2" stroke="#4d3f69" strokeWidth="2" fill="none" strokeLinecap="round" />
            <path d="M 4 2 Q 9 6.5 14 2" stroke="#4d3f69" strokeWidth="2" fill="none" strokeLinecap="round" />
            {/* Delicate whiskers */}
            <path d="M -20 5 L -30 3 M -20 9 L -29 10" stroke="#a998cf" strokeWidth="1.1" strokeLinecap="round" opacity="0.65" />
            <path d="M 20 5 L 30 3 M 20 9 L 29 10" stroke="#a998cf" strokeWidth="1.1" strokeLinecap="round" opacity="0.65" />
            {/* Rosy blush */}
            <ellipse cx="-14" cy="9" rx="4.6" ry="2.6" fill="#f3a2c8" opacity="0.55" />
            <ellipse cx="14" cy="9" rx="4.6" ry="2.6" fill="#f3a2c8" opacity="0.55" />
            {/* Tiny pink nose & :3 mouth */}
            <path d="M -2.2 6.2 L 2.2 6.2 L 0 8.5 Z" fill="#f095c1" />
            <path d="M -3.8 10.5 Q -1.8 12.6 0 10.4 Q 1.8 12.6 3.8 10.5" stroke="#5d4c7c" strokeWidth="1.4" fill="none" strokeLinecap="round" />
          </g>
          {/* Tucked little paws */}
          <ellipse cx="-44" cy="18" rx="9" ry="5.5" fill="#f2ebff" />
          <ellipse cx="-20" cy="19" rx="8.5" ry="5" fill="#ede4fd" />
          <path d="M -46 18 L -46 21 M -42 18 L -42 21" stroke="#c3b3e3" strokeWidth="1" strokeLinecap="round" />
        </g>
      )}

      {pose === "curious" && (
        <g className="cat-breathe">
          {/* Peeking head & paws */}
          <path d="M -18 -9 L -21 -29 L -4 -18 Z" fill={`url(#${prefix}-furHi)`} stroke="#d7caf2" strokeWidth="1.1" strokeLinejoin="round" />
          <path d="M -16 -11 L -18 -23 L -7 -16 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
          <path d="M 4 -18 L 21 -29 L 18 -9 Z" fill={`url(#${prefix}-furHi)`} stroke="#d7caf2" strokeWidth="1.1" strokeLinejoin="round" />
          <path d="M 7 -16 L 18 -23 L 16 -11 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
          <path d="M -23 2 C -24 -13 -13 -22 0 -22 C 13 -22 24 -13 23 2 C 23 13 13 19 0 19 C -13 19 -23 13 -23 2 Z" fill={`url(#${prefix}-furHi)`} />
          <path d="M -3.5 -19 L -2.5 -14 M 0 -20 L 0 -13 M 3.5 -19 L 2.5 -14" stroke="#9f8ec9" strokeWidth="1.5" strokeLinecap="round" opacity="0.55" />
          {/* Bright curious eyes with starlight speculars */}
          <circle cx="-9" cy="1" r="3.4" fill="#35284d" />
          <circle cx="9" cy="1" r="3.4" fill="#35284d" />
          <circle cx="-10.1" cy="-0.3" r="1.25" fill="#ffffff" />
          <circle cx="7.9" cy="-0.3" r="1.25" fill="#ffffff" />
          <circle cx="-7.8" cy="2.1" r="0.65" fill="#f6b5d6" />
          <circle cx="10.2" cy="2.1" r="0.65" fill="#f6b5d6" />
          <ellipse cx="-14" cy="7" rx="4" ry="2.2" fill="#f3a2c8" opacity="0.52" />
          <ellipse cx="14" cy="7" rx="4" ry="2.2" fill="#f3a2c8" opacity="0.52" />
          <path d="M -2 4.5 L 2 4.5 L 0 6.8 Z" fill="#f095c1" />
          <path d="M -3.5 8.8 Q -1.7 10.8 0 8.7 Q 1.7 10.8 3.5 8.8" stroke="#5d4c7c" strokeWidth="1.35" fill="none" strokeLinecap="round" />
          {/* Little paws resting on ledge */}
          <ellipse cx="-14" cy="19" rx="6.8" ry="4.4" fill="#f5efff" stroke="#cfc1ec" strokeWidth="0.8" />
          <ellipse cx="14" cy="19" rx="6.8" ry="4.4" fill="#f5efff" stroke="#cfc1ec" strokeWidth="0.8" />
        </g>
      )}

      {pose === "listen" && (
        <g className="cat-breathe">
          {/* Sitting body */}
          <path d="M -20 30 C -22 8 -14 -4 0 -4 C 14 -4 22 8 20 30 Z" fill={`url(#${prefix}-fur)`} />
          <ellipse cx="0" cy="18" rx="9" ry="10" fill="#f4edff" opacity="0.65" />
          {/* Head */}
          <g transform="translate(0 -12)">
            <path d="M -17 -9 L -19 -27 L -4 -17 Z" fill={`url(#${prefix}-furHi)`} />
            <path d="M -15 -11 L -16 -22 L -7 -15 Z" fill={`url(#${prefix}-earIn)`} opacity="0.8" />
            <path d="M 4 -17 L 19 -27 L 17 -9 Z" fill={`url(#${prefix}-furHi)`} />
            <path d="M 7 -15 L 16 -22 L 15 -11 Z" fill={`url(#${prefix}-earIn)`} opacity="0.8" />
            <circle cx="0" cy="0" r="19" fill={`url(#${prefix}-furHi)`} />
            {/* Mini studio headphones */}
            <path d="M -20 -1 C -21 -21 21 -21 20 -1" stroke="#2c2240" strokeWidth="3.6" fill="none" strokeLinecap="round" />
            <path d="M -19 -2 C -19 -19 19 -19 19 -2" stroke="#f2a7cb" strokeWidth="1" fill="none" opacity="0.7" />
            <rect x="-23.5" y="-6" width="6.2" height="13" rx="3.1" fill="#2a203d" stroke="#f2a7cb" strokeWidth="1.2" />
            <rect x="17.3" y="-6" width="6.2" height="13" rx="3.1" fill="#2a203d" stroke="#f2a7cb" strokeWidth="1.2" />
            {/* Happy vibing closed eyes */}
            <path d="M -11 1 Q -7.5 -2.5 -4 1" stroke="#4d3f69" strokeWidth="1.9" fill="none" strokeLinecap="round" />
            <path d="M 4 1 Q 7.5 -2.5 11 1" stroke="#4d3f69" strokeWidth="1.9" fill="none" strokeLinecap="round" />
            <ellipse cx="-11" cy="6" rx="3.5" ry="2" fill="#f3a2c8" opacity="0.55" />
            <ellipse cx="11" cy="6" rx="3.5" ry="2" fill="#f3a2c8" opacity="0.55" />
            <path d="M -1.8 4 L 1.8 4 L 0 6 Z" fill="#f095c1" />
            <path d="M -3 8 Q 0 10.5 3 8" stroke="#5d4c7c" strokeWidth="1.35" fill="none" strokeLinecap="round" />
          </g>
          {/* Tail */}
          <path className="cat-tail" d="M 18 26 C 32 25 36 14 29 9" stroke="#b5a5da" strokeWidth="5.5" fill="none" strokeLinecap="round" />
        </g>
      )}

      {pose === "ready" && (
        <g className="cat-breathe">
          {/* Focused training cat with sakura collar */}
          <path d="M -22 30 C -24 9 -14 -3 0 -3 C 14 -3 24 9 22 30 Z" fill={`url(#${prefix}-fur)`} />
          {/* Pink studio ribbon collar + gold bell */}
          <path d="M -13 1 Q 0 7 13 1" stroke="#f29cc6" strokeWidth="3.6" fill="none" strokeLinecap="round" />
          <circle cx="0" cy="6.5" r="3" fill="#f3d48c" stroke="#c79e4a" strokeWidth="0.7" />
          {/* Head */}
          <g transform="translate(0 -14)">
            <path d="M -17 -9 L -20 -28 L -4 -17 Z" fill={`url(#${prefix}-furHi)`} />
            <path d="M -15 -11 L -17 -23 L -7 -15 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
            <path d="M 4 -17 L 20 -28 L 17 -9 Z" fill={`url(#${prefix}-furHi)`} />
            <path d="M 7 -15 L 17 -23 L 15 -11 Z" fill={`url(#${prefix}-earIn)`} opacity="0.82" />
            <circle cx="0" cy="0" r="19" fill={`url(#${prefix}-furHi)`} />
            <path d="M -3.5 -16 L -2.5 -11 M 0 -17 L 0 -10 M 3.5 -16 L 2.5 -11" stroke="#9f8ec9" strokeWidth="1.5" strokeLinecap="round" opacity="0.5" />
            {/* Determined cute eyes */}
            <circle cx="-7.5" cy="0.5" r="3.1" fill="#35284d" />
            <circle cx="7.5" cy="0.5" r="3.1" fill="#35284d" />
            <circle cx="-8.5" cy="-0.6" r="1.15" fill="#fff" />
            <circle cx="6.5" cy="-0.6" r="1.15" fill="#fff" />
            <ellipse cx="-12" cy="6" rx="3.4" ry="2" fill="#f3a2c8" opacity="0.52" />
            <ellipse cx="12" cy="6" rx="3.4" ry="2" fill="#f3a2c8" opacity="0.52" />
            <path d="M -1.8 4 L 1.8 4 L 0 6 Z" fill="#f095c1" />
            <path d="M -3.2 8.2 Q -1.5 9.8 0 8.1 Q 1.5 9.8 3.2 8.2" stroke="#5d4c7c" strokeWidth="1.35" fill="none" strokeLinecap="round" />
          </g>
          {/* Two little paws raised slightly ready to tap */}
          <ellipse cx="-12" cy="25" rx="6" ry="4" fill="#f5efff" />
          <ellipse cx="12" cy="25" rx="6" ry="4" fill="#f5efff" />
        </g>
      )}
    </g>
  );
}

/** Refined sleeping studio cat & sakura charm for empty states. */
export function CuteEmptyArt({ mood = "sleep" }: { mood?: "sleep" | "curious" }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg className="empty-art" width="136" height="92" viewBox="-68 -46 136 92" aria-hidden>
      <PetalDefs prefix={id} />
      <defs>
        <radialGradient id={`${id}-cushion`} cx="50%" cy="40%" r="55%">
          <stop offset="0%" stopColor="#3b2d57" />
          <stop offset="100%" stopColor="#1e172c" />
        </radialGradient>
        <radialGradient id={`${id}-halo`} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#c59cff" stopOpacity="0.18" />
          <stop offset="100%" stopColor="#c59cff" stopOpacity="0" />
        </radialGradient>
      </defs>
      <ellipse cx="0" cy="18" rx="58" ry="24" fill={`url(#${id}-halo)`} />
      <ellipse cx="0" cy="25" rx="44" ry="11" fill={`url(#${id}-cushion)`} stroke="rgba(236,228,255,0.12)" strokeWidth="1" />
      <StudioCat prefix={`${id}-c`} pose={mood} scale={0.58} x={mood === "sleep" ? 4 : 0} y={mood === "sleep" ? 13 : 16} />
      <Flower x={40} y={-14} r={10} rot={18} light prefix={id} />
      <path d={sparklePath(-42, -18, 4.5)} fill="#f3d48c" opacity="0.8" />
      <path d={sparklePath(22, -30, 3)} fill="#d8c8ff" opacity="0.7" />
      {mood === "sleep" && (
        <>
          <text className="sleep-z z1" x="2" y="-12" fontSize="10" fill="#dfd2ff" fontWeight="600">z</text>
          <text className="sleep-z z2" x="11" y="-22" fontSize="8" fill="#f2a7cb" fontWeight="600">z</text>
        </>
      )}
    </svg>
  );
}
