// Hand-crafted vector atmosphere: refined dusk-studio scenes, sakura blossoms,
// and the RhythmSync studio cat mascot across every page.
// Every SVG scopes its <defs> IDs with React useId() so gradients never collide.
import { useId, useMemo } from "react";

/** Deterministic pseudo-random sequence so art stays stable between renders. */
function rng(seed: number) {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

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

/** A graceful sakura branch with layered blossoms and buds. */
export function Branch({
  seed,
  d,
  flowers,
  prefix,
}: {
  seed: number;
  d: string;
  flowers: [number, number][];
  prefix: string;
}) {
  const r = rng(seed);
  return (
    <g>
      <path d={d} stroke="#1d1427" strokeWidth="7.5" fill="none" strokeLinecap="round" />
      <path d={d} stroke="#362544" strokeWidth="3.2" fill="none" strokeLinecap="round" />
      <path d={d} stroke="#5d4270" strokeWidth="1.1" fill="none" strokeLinecap="round" opacity="0.55" />
      {flowers.map(([x, y], i) => (
        <Flower key={i} x={x} y={y} r={10 + r() * 11} rot={r() * 72} light={r() > 0.5} prefix={prefix} />
      ))}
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

export function PetalShape({ size, rot, hue = 0 }: { size: number; rot: number; hue?: number }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg
      width={size}
      height={size}
      viewBox="-12 -12 24 24"
      style={{ transform: `rotate(${rot}deg)`, filter: hue ? `hue-rotate(${hue}deg)` : undefined }}
    >
      <PetalDefs prefix={id} />
      <path d={PETAL_PATH} fill={`url(#${id}-pFill)`} />
      <path d="M 0 -7 L 0 6" stroke="#fff2fa" strokeWidth="0.65" strokeLinecap="round" opacity="0.55" />
    </svg>
  );
}

/** Scattered drifting petals for page edges. */
export function Petals({ count = 9, seed = 7, region = "full" }: { count?: number; seed?: number; region?: "full" | "edges" }) {
  const items = useMemo(() => {
    const r = rng(seed);
    return Array.from({ length: count }, (_, i) => {
      let left = r() * 100;
      if (region === "edges") left = i % 2 ? 84 + r() * 14 : r() * 12;
      return { left, top: r() * 100, size: 13 + r() * 22, rot: r() * 360, delay: -r() * 14, dur: 11 + r() * 9, blur: r() > 0.72 };
    });
  }, [count, seed, region]);
  return (
    <div className="petals drift" aria-hidden>
      {items.map((p, i) => (
        <div
          key={i}
          className="petal"
          style={{
            left: `${p.left}%`,
            top: `${p.top}%`,
            animationDelay: `${p.delay}s`,
            animationDuration: `${p.dur}s`,
            filter: p.blur ? "blur(1.4px)" : undefined,
            opacity: p.blur ? 0.38 : 0.68,
          }}
        >
          <PetalShape size={p.size} rot={p.rot} />
        </div>
      ))}
    </div>
  );
}

/** Refined sakura blossom cluster for card corners. */
export function CornerBlossom({ seed }: { seed: number }) {
  const id = useId().replace(/:/g, "");
  const r = rng(seed);
  const pts: [number, number][] = [
    [98, 22],
    [72, 38],
    [112, 60],
    [52, 16],
    [88, 80],
  ];
  return (
    <svg className="corner" viewBox="0 0 136 124" aria-hidden>
      <PetalDefs prefix={id} />
      <path d="M 136 6 C 106 20 82 28 38 20" stroke="#2c1f3a" strokeWidth="3.2" fill="none" strokeLinecap="round" />
      <path d="M 122 14 C 115 40 106 62 90 88" stroke="#2c1f3a" strokeWidth="2.4" fill="none" strokeLinecap="round" />
      <path d="M 136 6 C 106 20 82 28 38 20" stroke="#533b68" strokeWidth="0.9" fill="none" opacity="0.6" />
      {pts.map(([x, y], i) => (
        <Flower key={i} x={x} y={y} r={8.5 + r() * 7.5} rot={r() * 72} light={i % 2 === 0} prefix={id} />
      ))}
    </svg>
  );
}

/**
 * Compact, cohesive dusk-studio vignette illustrations for secondary pages.
 * Keeps the beloved studio cat & sakura atmosphere consistent across the entire app
 * without bloating headers or distracting from telemetry.
 */
export type PageArtKind = "library" | "training" | "progress" | "calibration" | "devices" | "settings" | "session";

export function PageVignette({ kind }: { kind: PageArtKind }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg className="page-vignette" viewBox="0 0 240 112" width="240" height="112" aria-hidden>
      <PetalDefs prefix={id} />
      <defs>
        <radialGradient id={`${id}-bg`} cx="58%" cy="54%" r="52%">
          <stop offset="0%" stopColor="#b59cff" stopOpacity="0.18" />
          <stop offset="60%" stopColor="#f2a7cb" stopOpacity="0.07" />
          <stop offset="100%" stopColor="#13101a" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`${id}-bar`} x1="0" y1="0" x2="1" y2="0">
          <stop offset="0%" stopColor="#b59cff" />
          <stop offset="100%" stopColor="#f2a7cb" />
        </linearGradient>
        <linearGradient id={`${id}-cyan`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#8fd8e4" stopOpacity="0.85" />
          <stop offset="100%" stopColor="#b59cff" stopOpacity="0.2" />
        </linearGradient>
      </defs>
      <ellipse cx="142" cy="60" rx="92" ry="48" fill={`url(#${id}-bg)`} />

      {kind === "library" && (
        <>
          {/* Stacked illuminated chart sleeves + 4K note accents */}
          <g transform="translate(36 22)">
            <rect x="0" y="18" width="54" height="54" rx="10" fill="#1e182a" stroke="rgba(236,228,255,0.14)" transform="rotate(-8 27 45)" />
            <rect x="18" y="12" width="56" height="56" rx="10" fill="#251d34" stroke="rgba(181,156,255,0.32)" transform="rotate(4 46 40)" />
            {/* Mini 4K playfield inside front chart sleeve */}
            <g transform="translate(28 22) rotate(4)">
              {[0, 9, 18, 27].map((lx, i) => (
                <line key={i} x1={lx + 3} y1="2" x2={lx + 3} y2="34" stroke="rgba(236,228,255,0.12)" strokeWidth="1" />
              ))}
              <rect x="0" y="7" width="6.5" height="3.2" rx="1.5" fill="#8fd8e4" />
              <rect x="9" y="14" width="6.5" height="3.2" rx="1.5" fill="#f2a7cb" />
              <rect x="18" y="19" width="6.5" height="10" rx="1.5" fill="#b59cff" opacity="0.85" />
              <rect x="27" y="10" width="6.5" height="3.2" rx="1.5" fill="#f3d48c" />
              <line x1="-2" y1="31" x2="36" y2="31" stroke="#f2a7cb" strokeWidth="1.2" opacity="0.7" />
            </g>
          </g>
          {/* Curious studio cat peeking over a desk ledge */}
          <StudioCat prefix={`${id}-cat`} pose="curious" scale={0.78} x={164} y={66} />
          <line x1="114" y1="84" x2="218" y2="84" stroke="rgba(236,228,255,0.18)" strokeWidth="1.5" strokeLinecap="round" />
          <Flower x={208} y={24} r={10} rot={16} light prefix={id} />
          <path d={sparklePath(122, 22, 4.5)} fill="#f3d48c" opacity="0.85" />
        </>
      )}

      {kind === "training" && (
        <>
          {/* Sleek 4K practice keypad with glowing mania keys & falling notes */}
          <g transform="translate(24 18)">
            {/* Falling note lanes above keys */}
            {[0, 1, 2, 3].map((i) => (
              <line key={i} x1={16 + i * 24} y1="0" x2={16 + i * 24} y2="44" stroke="rgba(236,228,255,0.09)" strokeDasharray="3 3" />
            ))}
            <rect x="8" y="8" width="16" height="5" rx="2.5" fill="#8fd8e4" opacity="0.9" />
            <rect x="32" y="20" width="16" height="5" rx="2.5" fill="#f2a7cb" />
            <rect x="56" y="4" width="16" height="16" rx="3" fill="#b59cff" opacity="0.75" />
            <rect x="80" y="26" width="16" height="5" rx="2.5" fill="#f3d48c" />
            {/* 4 mechanical keycaps */}
            {["D", "F", "J", "K"].map((k, i) => (
              <g key={k} transform={`translate(${5 + i * 24} 48)`}>
                <rect width="20" height="22" rx="5.5" fill="#1e182b" stroke={i === 1 ? "#f2a7cb" : "rgba(181,156,255,0.34)"} strokeWidth="1.2" />
                <rect x="2.5" y="2.5" width="15" height="14" rx="3.5" fill={i === 1 ? "rgba(242,167,203,0.16)" : "rgba(255,255,255,0.04)"} />
                <text x="10" y="13" textAnchor="middle" fill="#ede8f6" fontSize="8.5" fontFamily="var(--mono)" fontWeight="600">{k}</text>
              </g>
            ))}
          </g>
          {/* Focused cat ready to drill */}
          <StudioCat prefix={`${id}-cat`} pose="ready" scale={0.86} x={174} y={62} />
          <Flower x={212} y={24} r={9.5} rot={-12} prefix={id} />
          <path d={sparklePath(136, 20, 4.5)} fill="#8fd8e4" opacity="0.85" />
        </>
      )}

      {kind === "progress" && (
        <>
          {/* Glowing rising constellation arc + crescent moon */}
          <path d="M 32 82 Q 72 68 98 52 T 156 26" fill="none" stroke={`url(#${id}-bar)`} strokeWidth="2.2" strokeLinecap="round" />
          <path d="M 32 82 Q 72 68 98 52 T 156 26 L 156 90 L 32 90 Z" fill={`url(#${id}-cyan)`} opacity="0.14" />
          {[[32, 82], [68, 67], [98, 52], [128, 38], [156, 26]].map(([cx, cy], i) => (
            <g key={i}>
              <circle cx={cx} cy={cy} r={i === 4 ? 6.5 : 3.5} fill={i === 4 ? "#f2a7cb" : "#b59cff"} opacity={i === 4 ? 0.25 : 0.22} />
              <circle cx={cx} cy={cy} r={i === 4 ? 3.2 : 2.1} fill={i === 4 ? "#fff3fa" : "#d8c8ff"} />
            </g>
          ))}
          <path d={sparklePath(156, 26, 7)} fill="#f3d48c" opacity="0.95" />
          {/* Crescent moon */}
          <path d="M 52 16 A 12 12 0 1 0 66 30 A 9.5 9.5 0 1 1 52 16 Z" fill="#f6d8b5" opacity="0.85" />
          {/* Cat watching stars */}
          <StudioCat prefix={`${id}-cat`} pose="curious" scale={0.78} x={190} y={70} />
          <Flower x={122} y={18} r={8} rot={24} light prefix={id} />
        </>
      )}

      {kind === "calibration" && (
        <>
          {/* Precision timing scope + bounded LFM chirp waveform + cat wearing studio headphones */}
          <g transform="translate(22 22)">
            <rect width="108" height="66" rx="12" fill="#171322" stroke="rgba(236,228,255,0.14)" />
            {/* Subtle horizontal baseline & center 0 ms marker */}
            <line x1="10" y1="31" x2="98" y2="31" stroke="rgba(236,228,255,0.08)" strokeWidth="1" />
            <line x1="54" y1="8" x2="54" y2="50" stroke="#96d9ae" strokeWidth="1.2" strokeDasharray="3 2.5" opacity="0.85" />
            {/* Cleanly bounded frequency-swept chirp wave */}
            <path
              d="M 10 31 C 16 31 18 22 23 22 C 28 22 30 40 35 40 C 39 40 41 19 45 19 C 49 19 50 44 54 44 C 58 44 59 16 62 16 C 65 16 66 42 69 42 C 72 42 74 24 77 24 C 80 24 82 35 86 35 C 90 35 93 31 98 31"
              fill="none"
              stroke={`url(#${id}-bar)`}
              strokeWidth="1.9"
              strokeLinecap="round"
            />
            <circle cx="54" cy="31" r="2.4" fill="#96d9ae" />
            <text x="54" y="60" textAnchor="middle" fill="#96d9ae" fontSize="8" fontFamily="var(--mono)">0.0 ms</text>
          </g>
          {/* Floating music sparkle */}
          <path d={sparklePath(142, 22, 4.5)} fill="#f2a7cb" opacity="0.9" />
          <StudioCat prefix={`${id}-cat`} pose="listen" scale={0.86} x={182} y={62} />
          <Flower x={218} y={24} r={9} rot={10} light prefix={id} />
        </>
      )}

      {kind === "devices" && (
        <>
          {/* Mini desktop monitor with 4K lanes + sleek mechanical board */}
          <g transform="translate(24 16)">
            <rect x="0" y="0" width="96" height="56" rx="9" fill="#181324" stroke="rgba(181,156,255,0.34)" strokeWidth="1.3" />
            {/* 4K lanes inside monitor */}
            <rect x="34" y="4" width="28" height="48" fill="rgba(13,11,18,0.65)" rx="3" />
            {[0, 7, 14, 21].map((lx, i) => (
              <rect key={i} x={35.5 + lx} y={10 + ((i * 11) % 24)} width="5" height="3.2" rx="1.2" fill={i % 2 ? "#f2a7cb" : "#8fd8e4"} />
            ))}
            <line x1="35" y1="44" x2="61" y2="44" stroke="#f3eefe" strokeWidth="1.4" opacity="0.8" />
            <text x="8" y="15" fill="#96d9ae" fontSize="7.5" fontFamily="var(--mono)">1000Hz</text>
            {/* Monitor stand */}
            <path d="M 42 56 L 40 66 L 56 66 L 54 56 Z" fill="#2c243d" />
            <rect x="32" y="65" width="32" height="3.5" rx="1.7" fill="#3c3152" />
            {/* Keyboard bar */}
            <rect x="8" y="74" width="80" height="11" rx="3.5" fill="#211a30" stroke="rgba(242,167,203,0.28)" />
            {[0, 1, 2, 3].map((k) => (
              <rect key={k} x={24 + k * 12} y="77" width="9" height="5" rx="1.5" fill={k % 2 ? "#b59cff" : "#f2a7cb"} opacity="0.85" />
            ))}
          </g>
          {/* Cozy sleeping cat beside the rig */}
          <StudioCat prefix={`${id}-cat`} pose="sleep" scale={0.62} x={178} y={76} />
          <Flower x={212} y={24} r={9.5} rot={-18} light prefix={id} />
        </>
      )}

      {kind === "settings" && (
        <>
          {/* Signature cozy studio cushion + sleeping cat + blossom on head + privacy shield */}
          <ellipse cx="144" cy="84" rx="64" ry="15" fill="#231b34" stroke="rgba(181,156,255,0.24)" strokeWidth="1.1" />
          <StudioCat prefix={`${id}-cat`} pose="sleep" scale={0.78} x={148} y={67} />
          <Flower x={119} y={40} r={8.5} rot={-22} light prefix={id} />
          <text className="sleep-z z1" x="150" y="34" fontSize="11" fill="#dfd2ff" fontWeight="600">z</text>
          <text className="sleep-z z2" x="160" y="23" fontSize="9" fill="#f2a7cb" fontWeight="600">z</text>
          {/* Minimal offline privacy lock charm */}
          <g transform="translate(46 42)">
            <circle cx="16" cy="22" r="22" fill="rgba(150,217,174,0.08)" stroke="rgba(150,217,174,0.28)" strokeWidth="1" />
            <path d="M 10 20 V 15 A 6 6 0 0 1 22 15 V 20" fill="none" stroke="#96d9ae" strokeWidth="1.8" strokeLinecap="round" />
            <rect x="8" y="20" width="16" height="12" rx="3.5" fill="rgba(150,217,174,0.18)" stroke="#96d9ae" strokeWidth="1.5" />
            <circle cx="16" cy="26" r="1.6" fill="#96d9ae" />
          </g>
          <path d={sparklePath(90, 24, 4)} fill="#f3d48c" opacity="0.8" />
        </>
      )}

      {kind === "session" && (
        <>
          {/* Timing error distribution bell + glowing Marvelous window */}
          <g transform="translate(24 20)">
            <rect x="44" y="8" width="24" height="58" rx="4" fill="rgba(243,238,254,0.07)" />
            <line x1="56" y1="6" x2="56" y2="66" stroke="#f2a7cb" strokeWidth="1.3" strokeDasharray="3 2" />
            {[10, 18, 30, 48, 56, 46, 32, 16, 8].map((h, i) => (
              <rect
                key={i}
                x={14 + i * 10}
                y={66 - h}
                width="7"
                height={h}
                rx="2.5"
                fill={i === 4 ? "#f3eefe" : i === 3 || i === 5 ? "#f3d48c" : "#b59cff"}
                opacity={i === 4 ? 0.95 : 0.72}
              />
            ))}
          </g>
          <StudioCat prefix={`${id}-cat`} pose="curious" scale={0.76} x={182} y={70} />
          <Flower x={214} y={24} r={9} rot={14} light prefix={id} />
        </>
      )}
    </svg>
  );
}

/** Elevated dusk-window studio hero scene: twilight sky, crescent moon, smooth hills,
 *  city bokeh, glowing studio lamp, 4K backlit keyboard, sculpted cat-ear headphones,
 *  sleeping studio cat, and layered sakura branches. */
export function HeroScene() {
  const id = useId().replace(/:/g, "");
  const stars = useMemo(() => {
    const r = rng(42);
    return Array.from({ length: 42 }, () => ({
      x: 545 + r() * 395,
      y: 12 + r() * 175,
      o: 0.25 + r() * 0.65,
      s: 0.7 + r() * 1.15,
      spark: r() > 0.84,
    }));
  }, []);
  const lights = useMemo(() => {
    const r = rng(13);
    return Array.from({ length: 78 }, () => ({
      x: 545 + r() * 395,
      y: 312 + r() * 56,
      o: 0.28 + r() * 0.7,
      r: 0.7 + r() * 1.1,
      c: r() > 0.62 ? "#ffe0b2" : r() > 0.28 ? "#f7b5d8" : "#c7b2ff",
    }));
  }, []);

  return (
    <svg viewBox="0 0 1200 520" preserveAspectRatio="xMaxYMin slice" aria-hidden>
      <PetalDefs prefix={id} />
      <defs>
        <linearGradient id={`${id}-wall`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#1b1527" />
          <stop offset="100%" stopColor="#0f0c16" />
        </linearGradient>
        <linearGradient id={`${id}-sky`} x1="0" y1="0" x2="0.1" y2="1">
          <stop offset="0%" stopColor="#171436" />
          <stop offset="36%" stopColor="#3c2a6b" />
          <stop offset="68%" stopColor="#94538f" />
          <stop offset="86%" stopColor="#dc85a9" />
          <stop offset="100%" stopColor="#f8b7c4" />
        </linearGradient>
        <radialGradient id={`${id}-horizon`} cx="50%" cy="100%" r="70%">
          <stop offset="0%" stopColor="#ffd7c4" stopOpacity="0.48" />
          <stop offset="55%" stopColor="#e88bb4" stopOpacity="0.18" />
          <stop offset="100%" stopColor="#e88bb4" stopOpacity="0" />
        </radialGradient>
        <radialGradient id={`${id}-lampGlow`} cx="50%" cy="50%" r="50%">
          <stop offset="0%" stopColor="#ffd4f0" stopOpacity="0.82" />
          <stop offset="36%" stopColor="#c78ae8" stopOpacity="0.28" />
          <stop offset="100%" stopColor="#c78ae8" stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`${id}-lampShade`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#fff5fc" />
          <stop offset="52%" stopColor="#f4bee5" />
          <stop offset="100%" stopColor="#b57cd6" />
        </linearGradient>
        <linearGradient id={`${id}-desk`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#281e34" />
          <stop offset="100%" stopColor="#110d17" />
        </linearGradient>
        <radialGradient id={`${id}-windowSpill`} cx="50%" cy="0%" r="100%">
          <stop offset="0%" stopColor="#e892b8" stopOpacity="0.24" />
          <stop offset="100%" stopColor="#e892b8" stopOpacity="0" />
        </radialGradient>
        <clipPath id={`${id}-winClip`}>
          <rect x="540" y="-8" width="408" height="370" rx="4" />
        </clipPath>
      </defs>

      {/* Studio wall */}
      <rect width="1200" height="520" fill={`url(#${id}-wall)`} />

      {/* Dusk window vista */}
      <g clipPath={`url(#${id}-winClip)`}>
        <rect x="540" y="-8" width="408" height="394" fill={`url(#${id}-sky)`} />
        <ellipse cx="744" cy="378" rx="230" ry="110" fill={`url(#${id}-horizon)`} />

        {/* Twinkling stars & subtle 4-point sparkles */}
        {stars.map((s, i) =>
          s.spark ? (
            <path
              key={i}
              className="hero-star"
              d={sparklePath(s.x, s.y, s.s * 3.1)}
              fill="#fff7fd"
              opacity={s.o}
              style={{ animationDelay: `${(i * 0.41) % 4.5}s`, animationDuration: `${3.0 + (i % 5) * 0.65}s` }}
            />
          ) : (
            <circle
              key={i}
              className="hero-star"
              cx={s.x}
              cy={s.y}
              r={s.s}
              fill="#ffffff"
              opacity={s.o}
              style={{ animationDelay: `${(i * 0.37) % 4.5}s`, animationDuration: `${2.8 + (i % 5) * 0.7}s` }}
            />
          ),
        )}

        {/* Luminous crescent moon */}
        <g transform="translate(866 64)">
          <circle r="34" fill="#ffe6f4" opacity="0.09" />
          <path d="M 4 -15 A 16 16 0 1 0 18 7 A 12.5 12.5 0 1 1 4 -15 Z" fill="#fff3e2" opacity="0.92" />
        </g>

        {/* Soft dusk cloud ribbons */}
        <path d="M 540 206 Q 625 190 710 204 T 870 198 T 960 208 L 960 226 Q 860 218 750 224 T 540 222 Z" fill="#f3a6c8" opacity="0.16" />
        <path d="M 580 156 Q 660 144 744 155 T 920 148 L 920 160 Q 815 168 710 162 T 580 166 Z" fill="#d9a6e8" opacity="0.12" />

        {/* Smooth layered mountain ridges (bezier, not jagged triangles) */}
        <path
          d="M 536 306 C 585 268 628 282 678 248 C 722 218 766 262 818 244 C 864 228 906 254 956 266 L 956 390 L 536 390 Z"
          fill="#583c7a"
          opacity="0.72"
        />
        <path
          d="M 536 332 C 594 302 648 320 704 294 C 756 270 806 312 868 294 C 908 282 934 300 956 312 L 956 390 L 536 390 Z"
          fill="#372654"
        />
        <path
          d="M 536 354 C 612 338 690 352 770 338 C 845 324 904 346 956 338 L 956 390 L 536 390 Z"
          fill="#221836"
        />

        {/* Distant warm city bokeh */}
        {lights.map((l, i) => (
          <circle key={i} cx={l.x} cy={l.y} r={l.r} fill={l.c} opacity={l.o} />
        ))}
      </g>

      {/* Window frame & glass sheen */}
      <rect x="536" y="-10" width="416" height="378" fill="none" stroke="#100c17" strokeWidth="16" />
      <rect x="544" y="-2" width="400" height="362" fill="none" stroke="rgba(248,195,222,0.12)" strokeWidth="1.5" />
      <rect x="738" y="-10" width="13" height="374" fill="#100c17" />
      <rect x="540" y="168" width="408" height="11" fill="#100c17" />
      <rect x="540" y="362" width="408" height="158" fill={`url(#${id}-windowSpill)`} />

      {/* Desk surface & soft deskmat */}
      <path d="M 360 368 L 1200 368 L 1200 520 L 360 520 Z" fill={`url(#${id}-desk)`} />
      <rect x="360" y="365" width="840" height="4.5" fill="#46365c" opacity="0.85" />
      <rect x="500" y="382" width="560" height="92" rx="18" fill="#181222" opacity="0.72" stroke="rgba(181,156,255,0.12)" />

      {/* Sleek backlit 4K/mechanical keyboard on left-center of desk */}
      <g transform="translate(522 396)">
        <rect width="176" height="42" rx="9" fill="#1c1628" stroke="rgba(236,228,255,0.16)" strokeWidth="1.2" />
        {/* Key rows */}
        {Array.from({ length: 10 }, (_, i) => (
          <rect key={`r1-${i}`} x={10 + i * 16} y="8" width="12.5" height="9.5" rx="2.5" fill="#2b223b" />
        ))}
        {/* 4 highlighted mania keys (glowing lavender/sakura) */}
        {Array.from({ length: 10 }, (_, i) => {
          const isMania = i === 1 || i === 2 || i === 6 || i === 7;
          return (
            <rect
              key={`r2-${i}`}
              x={10 + i * 16}
              y="22"
              width="12.5"
              height="10.5"
              rx="2.5"
              fill={isMania ? (i < 4 ? "#b59cff" : "#f2a7cb") : "#282038"}
              opacity={isMania ? 0.94 : 1}
            />
          );
        })}
        {/* Soft underglow */}
        <ellipse cx="88" cy="43" rx="76" ry="5" fill="#d9a6f2" opacity="0.22" />
      </g>

      {/* Ceramic dusk desk lamp with warm volumetric glow */}
      <g transform="translate(1054 260)">
        <circle className="lamp-glow" cx="0" cy="4" r="196" fill={`url(#${id}-lampGlow)`} />
        {/* Curved lantern shade */}
        <path
          d="M -38 -42 C -38 -56 38 -56 38 -42 L 46 60 C 46 70 -46 70 -46 60 Z"
          fill={`url(#${id}-lampShade)`}
        />
        <ellipse cx="0" cy="-42" rx="37" ry="7" fill="#fff8fd" opacity="0.85" />
        {/* Warm ceramic base */}
        <path d="M -34 66 L 34 66 L 40 108 C 40 114 -40 114 -40 108 Z" fill="#2b203c" stroke="rgba(246,196,226,0.22)" strokeWidth="1.2" />
        <ellipse cx="0" cy="112" rx="126" ry="14" fill="#f2b8e2" opacity="0.16" />
      </g>

      {/* Sculpted cat-ear studio headphones */}
      <g transform="translate(762 276)">
        <ellipse cx="0" cy="108" rx="88" ry="12" fill="#07050b" opacity="0.4" />
        {/* Outer & cushioned headband */}
        <path d="M -68 58 C -72 -24 72 -24 68 58" stroke="#181221" strokeWidth="18" fill="none" strokeLinecap="round" />
        <path d="M -62 54 C -65 -14 65 -14 62 54" stroke="#312445" strokeWidth="5.5" fill="none" strokeLinecap="round" />
        {/* Glowing cat-ear attachments */}
        <path d="M -56 -8 L -46 -46 L -22 -18 Z" fill="#1b1426" stroke="#f2a7cb" strokeWidth="2.4" strokeLinejoin="round" />
        <path d="M -49 -13 L -44 -34 L -31 -19 Z" fill="#f2a7cb" opacity="0.28" />
        <path d="M 56 -8 L 46 -46 L 22 -18 Z" fill="#1b1426" stroke="#f2a7cb" strokeWidth="2.4" strokeLinejoin="round" />
        <path d="M 49 -13 L 44 -34 L 31 -19 Z" fill="#f2a7cb" opacity="0.28" />
        {/* Left & right ear cups */}
        <ellipse cx="-64" cy="70" rx="28" ry="35" fill="#171120" stroke="rgba(236,228,255,0.12)" strokeWidth="1.5" />
        <ellipse cx="62" cy="72" rx="33" ry="39" fill="#21192e" stroke="rgba(242,167,203,0.34)" strokeWidth="1.8" />
        <circle cx="62" cy="72" r="20" fill="#181222" stroke="#f2a7cb" strokeWidth="2" opacity="0.88" />
        <Flower x={62} y={72} r={9.5} rot={18} light prefix={id} />
      </g>

      {/* Signature sleeping lavender studio cat */}
      <g transform="translate(898 352)">
        <ellipse cx="2" cy="24" rx="74" ry="13" fill="#06040a" opacity="0.42" />
        <StudioCat prefix={`${id}-heroCat`} pose="sleep" scale={1.15} x={0} y={0} />
        <text className="sleep-z z1" x="-16" y="-44" fontSize="14" fill="#e5d8ff" fontWeight="600">z</text>
        <text className="sleep-z z2" x="-2" y="-61" fontSize="11.5" fill="#f2a7cb" fontWeight="600">z</text>
        <text className="sleep-z z3" x="11" y="-75" fontSize="9.5" fill="#c7b2ff" fontWeight="600">✦</text>
      </g>

      {/* Framing sakura branches */}
      <g className="branch-sway">
        <Branch
          seed={3}
          prefix={id}
          d="M 1205 26 C 1126 52 1062 28 992 64 C 948 86 916 70 874 92"
          flowers={[
            [1156, 38],
            [1104, 54],
            [1052, 34],
            [1008, 60],
            [958, 78],
            [900, 88],
            [1082, 76],
            [1174, 70],
          ]}
        />
      </g>
      <g className="branch-sway-alt">
        <Branch
          seed={5}
          prefix={id}
          d="M 412 -12 C 436 42 478 62 522 72 C 562 82 600 60 644 76"
          flowers={[
            [438, 22],
            [470, 50],
            [506, 62],
            [548, 72],
            [592, 64],
            [630, 76],
            [456, 84],
            [522, 30],
          ]}
        />
      </g>
      <Branch
        seed={11}
        prefix={id}
        d="M 722 -12 C 702 20 692 40 652 54"
        flowers={[
          [710, 16],
          [690, 38],
          [660, 50],
          [736, 34],
        ]}
      />
    </svg>
  );
}
