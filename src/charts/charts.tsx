// Custom, dependency-free charts.
import { useCallback, useRef, useState } from "react";
import type { Histogram as H, ScrollSpeedBand, SettingDivider, SittingRun } from "../lib/api";

export function useWidth(initial = 600) {
  const [w, setW] = useState(initial);
  const obs = useRef<ResizeObserver | null>(null);
  const set = useCallback((el: HTMLDivElement | null) => {
    obs.current?.disconnect();
    if (el) {
      obs.current = new ResizeObserver(([e]) => setW(Math.max(200, e.contentRect.width)));
      obs.current.observe(el);
    }
  }, []);
  return [set, w] as const;
}

const J_COLORS = ["var(--j-marv)", "var(--j-perf)", "var(--j-great)", "var(--j-good)", "var(--j-okay)", "var(--j-miss)"];

export function ErrorHistogram({ h, windows, median, height = 190, rate = 1 }: { h: H; windows: number[]; median?: number; height?: number; rate?: number }) {
  const [ref, w] = useWidth();
  const pad = { l: 6, r: 6, t: 10, b: 24 };
  let max = 1;
  for (const c of h.counts) if (c > max) max = c;
  const span = Math.max(1, -h.start_ms);
  const safeRate = Number.isFinite(rate) && rate > 0 ? rate : 1;
  const sx = (v: number) => pad.l + ((v + span) / (2 * span)) * (w - pad.l - pad.r);
  const bw = (w - pad.l - pad.r) / Math.max(1, h.counts.length);
  const realWindows = windows.slice(0, 5).map((x) => x / safeRate);
  return (
    <div ref={ref}>
      <svg className="chart" width={w} height={height}>
        {realWindows.slice().reverse().map((win, i) => {
          const idx = 4 - i;
          return <rect key={idx} x={sx(-win)} width={Math.max(0, sx(win) - sx(-win))} y={pad.t} height={height - pad.t - pad.b} fill={J_COLORS[idx]} opacity={0.035} />;
        })}
        {h.counts.map((c, i) => {
          const x0 = h.start_ms + i * h.bin_ms + h.bin_ms / 2;
          const bh = (c / max) * (height - pad.t - pad.b);
          const abs = Math.abs(x0);
          const j = realWindows.findIndex((win) => abs <= win);
          return <rect key={i} x={pad.l + i * bw + 0.5} width={Math.max(1, bw - 1)} y={height - pad.b - bh} height={bh} rx={1.5} fill={J_COLORS[j < 0 ? 5 : j]} opacity={0.85} />;
        })}
        <line x1={sx(0)} x2={sx(0)} y1={pad.t} y2={height - pad.b} stroke="rgba(238,234,243,0.42)" strokeWidth="1.2" />
        {median != null && Number.isFinite(median) && <line x1={sx(median)} x2={sx(median)} y1={pad.t - 4} y2={height - pad.b} stroke="var(--pink)" strokeWidth="2" strokeDasharray="4 3" />}
        <g className="axis">
          {[-1, -0.5, 0, 0.5, 1].map((f) => (
            <text key={f} x={sx(f * span)} y={height - 6} textAnchor="middle">{f === 0 ? "0" : `${f > 0 ? "+" : ""}${Math.round(f * span)}`}</text>
          ))}
        </g>
        <text x={pad.l} y={pad.t + 10} fill="var(--text-3)" fontSize="11">← Early</text>
        <text x={w - pad.r} y={pad.t + 10} fill="var(--text-3)" fontSize="11" textAnchor="end">Late →</text>
      </svg>
    </div>
  );
}

export function Sparkline({ values, width = 120, height = 30 }: { values: number[]; width?: number; height?: number }) {
  if (values.length < 2) return <svg width={width} height={height} />;
  const min = Math.min(...values), max = Math.max(...values);
  const r = max - min || 1;
  const pts = values.map((v, i) => `${(i / (values.length - 1)) * width},${height - 3 - ((v - min) / r) * (height - 6)}`);
  return (
    <svg width={width} height={height}>
      <polyline points={pts.join(" ")} fill="none" stroke="var(--violet)" strokeWidth="1.6" />
    </svg>
  );
}

/** Simple dot plot of points over time for long-term trends. */
export function DotTrend({ points, height = 150, unit = "" }: { points: { x: number; y: number; label: string }[]; height?: number; unit?: string }) {
  const [ref, w] = useWidth();
  const [hover, setHover] = useState<number | null>(null);
  if (points.length === 0) return <div ref={ref} style={{ height }} className="faint small">No data yet.</div>;
  const pad = { l: 34, r: 10, t: 10, b: 20 };
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const p of points) {
    if (p.x < x0) x0 = p.x;
    if (p.x > x1) x1 = p.x;
    if (p.y < y0) y0 = p.y;
    if (p.y > y1) y1 = p.y;
  }
  if (y1 - y0 < 1e-9) { y0 -= 1; y1 += 1; }
  const sx = (x: number) => pad.l + (x1 === x0 ? 0.5 : (x - x0) / (x1 - x0)) * (w - pad.l - pad.r);
  const sy = (y: number) => pad.t + (1 - (y - y0) / (y1 - y0)) * (height - pad.t - pad.b);
  // rolling median of 5 for the guide line
  const sorted = points.map((p, i) => ({ ...p, i })).sort((a, b) => a.x - b.x);
  const roll = sorted.map((_, i) => {
    const win = sorted.slice(Math.max(0, i - 2), i + 3).map((p) => p.y).sort((a, b) => a - b);
    return [sx(sorted[i].x), sy(win[Math.floor(win.length / 2)])];
  });
  return (
    <div ref={ref} style={{ position: "relative" }}>
      <svg className="chart" width={w} height={height} onMouseLeave={() => setHover(null)}>
        <g className="axis">
          {[y0, (y0 + y1) / 2, y1].map((v, i) => (
            <g key={i}><line x1={pad.l} x2={w - pad.r} y1={sy(v)} y2={sy(v)} /><text x={pad.l - 6} y={sy(v) + 4} textAnchor="end">{v.toFixed(0)}</text></g>
          ))}
        </g>
        <g className="axis">
          <text x={pad.l} y={height - 4} textAnchor="start">{new Date(x0).toLocaleDateString("en-GB", { day: "numeric", month: "short" })}</text>
          {x1 !== x0 && <text x={w - pad.r} y={height - 4} textAnchor="end">{new Date(x1).toLocaleDateString("en-GB", { day: "numeric", month: "short" })}</text>}
        </g>
        {roll.length > 2 && <polyline points={roll.map((p) => p.join(",")).join(" ")} fill="none" stroke="var(--pink)" strokeWidth="1.8" opacity=".8" />}
        {points.map((p, i) => (
          <circle key={i} cx={sx(p.x)} cy={sy(p.y)} r={hover === i ? 5.5 : 3.6} fill="var(--violet)" opacity={0.85} onMouseEnter={() => setHover(i)} />
        ))}
      </svg>
      {hover != null && (
        <div className="tooltip" style={{ left: Math.min(w - 240, Math.max(0, sx(points[hover].x) - 60)), top: Math.max(0, sy(points[hover].y) - 58) }}>
          <div className="mono">{points[hover].y.toFixed(1)}{unit}</div>
          <div className="faint">{points[hover].label}</div>
        </div>
      )}
    </div>
  );
}

export type SessionMetric = "accuracy" | "spread" | "completed" | "bias";
export const SESSION_METRICS: { k: SessionMetric; label: string; hint: string }[] = [
  { k: "accuracy", label: "Accuracy", hint: "higher is better" },
  { k: "spread", label: "Timing spread", hint: "lower is better, so the axis is flipped: up = tighter" },
  { k: "completed", label: "Plays finished", hint: "share of plays not failed or quit" },
  { k: "bias", label: "Early / late", hint: "0 is perfectly centred; below = early, above = late" },
];

export interface SessionPoint {
  start_ms: number; plays: number; completed: number; accuracy_median: number; accuracy_q25: number; accuracy_q75: number;
  spread_median: number | null; bias_median: number | null; best_label: string; best_accuracy: number; gap_days: number | null;
}

const sessionValue = (s: SessionPoint, m: SessionMetric): number | null => {
  const v = m === "accuracy" ? s.accuracy_median : m === "spread" ? s.spread_median : m === "completed" ? (s.plays > 0 ? (s.completed / s.plays) * 100 : null) : s.bias_median;
  return v != null && Number.isFinite(v) ? v : null;
};
const fmtVal = (v: number, m: SessionMetric) =>
  m === "accuracy" ? `${v.toFixed(1)}%` : m === "completed" ? `${v.toFixed(0)}%` : m === "spread" ? `${v.toFixed(1)} ms` : `${Math.abs(v).toFixed(0)} ms ${v < 0 ? "early" : "late"}`;
const shortDate = (ms: number) => new Date(ms).toLocaleDateString("en-GB", { day: "numeric", month: "short" });

/** One column per play session, evenly spaced so long breaks don't squash the chart; breaks are marked instead. */
export function SessionChart({ sessions, metric, height = 260, onOpen }: { sessions: SessionPoint[]; metric: SessionMetric; height?: number; onOpen?: (s: SessionPoint) => void }) {
  const [ref, w] = useWidth(800);
  const [hover, setHover] = useState<number | null>(null);
  const pts = sessions.map((s, i) => ({ s, i, v: sessionValue(s, metric) })).filter((p) => p.v != null) as { s: SessionPoint; i: number; v: number }[];
  if (pts.length === 0) return <div ref={ref} className="faint small" style={{ height, display: "grid", placeItems: "center" }}>No sessions with this measure yet.</div>;
  const pad = { l: 52, r: 18, t: 16, b: 40 };
  const invert = metric === "spread";
  const vals = pts.flatMap((p) => (metric === "accuracy" ? [p.s.accuracy_q25, p.s.accuracy_q75, p.v] : [p.v]));
  let y0 = Math.min(...vals), y1 = Math.max(...vals);
  if (metric === "bias") { const m = Math.max(Math.abs(y0), Math.abs(y1), 10); y0 = -m; y1 = m; }
  if (metric === "completed") { y0 = 0; y1 = 100; }
  if (y1 - y0 < 4) { y0 -= 2; y1 += 2; }
  const yp = metric === "completed" || metric === "bias" ? 0 : (y1 - y0) * 0.12;
  y0 -= yp; y1 += yp;
  const n = sessions.length;
  const colW = (w - pad.l - pad.r) / Math.max(1, n);
  const sx = (i: number) => pad.l + colW * (i + 0.5);
  const sy = (v: number) => { const t = (v - y0) / (y1 - y0); return pad.t + (invert ? t : 1 - t) * (height - pad.t - pad.b); };
  const ticks = [y0 + (y1 - y0) * 0.1, (y0 + y1) / 2, y1 - (y1 - y0) * 0.1];
  const line = pts.map((p, k) => `${k ? "L" : "M"} ${sx(p.i)} ${sy(p.v)}`).join(" ");
  // label every k-th session so dates never overlap
  const every = Math.max(1, Math.ceil(58 / colW));
  const hv = hover != null ? pts.find((p) => p.i === hover) : null;
  return (
    <div ref={ref} style={{ position: "relative" }}>
      <svg className="chart" width={w} height={height} onMouseLeave={() => setHover(null)}>
        <g className="axis">
          {ticks.map((v, i) => (
            <g key={i}><line x1={pad.l} x2={w - pad.r} y1={sy(v)} y2={sy(v)} /><text x={pad.l - 8} y={sy(v) + 4} textAnchor="end">{metric === "accuracy" || metric === "completed" ? `${v.toFixed(0)}%` : `${v.toFixed(0)}`}</text></g>
          ))}
          {metric === "bias" && <line x1={pad.l} x2={w - pad.r} y1={sy(0)} y2={sy(0)} stroke="var(--line-2)" strokeDasharray="4 4" />}
          <text x={pad.l - 8} y={pad.t - 4} textAnchor="end">{invert ? "↑ tighter" : metric === "bias" ? "late ↑" : "↑ better"}</text>
          {metric === "bias" && <text x={pad.l - 8} y={height - pad.b + 12} textAnchor="end">early ↓</text>}
        </g>
        {sessions.map((s, i) =>
          i > 0 && s.gap_days != null && s.gap_days >= 14 ? (
            <g key={`gap${i}`}>
              <line x1={sx(i) - colW / 2} x2={sx(i) - colW / 2} y1={pad.t} y2={height - pad.b} stroke="var(--pink)" strokeDasharray="3 4" opacity=".55" />
              <text x={sx(i) - colW / 2 + 5} y={pad.t + 10} fill="var(--pink)" fontSize="11" opacity=".9">{s.gap_days >= 60 ? `${Math.round(s.gap_days / 30)} months off` : `${Math.round(s.gap_days / 7)} weeks off`}</text>
            </g>
          ) : null,
        )}
        {metric === "accuracy" && pts.map((p) => <line key={`r${p.i}`} x1={sx(p.i)} x2={sx(p.i)} y1={sy(p.s.accuracy_q25)} y2={sy(p.s.accuracy_q75)} stroke="var(--violet)" strokeWidth={Math.min(10, colW * 0.35)} strokeLinecap="round" opacity=".22" />)}
        <path d={line} fill="none" stroke="var(--violet)" strokeWidth="2" />
        {pts.map((p) => (
          <circle key={p.i} cx={sx(p.i)} cy={sy(p.v)} r={hover === p.i ? 7 : 3 + Math.min(4, Math.sqrt(p.s.plays))} fill={hover === p.i ? "var(--pink)" : "var(--violet)"} stroke="var(--ink-1)" strokeWidth="2"
            style={{ cursor: onOpen ? "pointer" : "default" }} onMouseEnter={() => setHover(p.i)} onClick={() => onOpen?.(p.s)} />
        ))}
        <g className="axis">
          {sessions.map((s, i) => (i % every === 0 || i === n - 1 ? <text key={i} x={sx(i)} y={height - pad.b + 18} textAnchor="middle">{shortDate(s.start_ms)}</text> : null))}
        </g>
        {/* wide invisible hover targets per column */}
        {pts.map((p) => <rect key={`h${p.i}`} x={sx(p.i) - colW / 2} y={pad.t} width={colW} height={height - pad.t - pad.b} fill="transparent" onMouseEnter={() => setHover(p.i)} onClick={() => onOpen?.(p.s)} style={{ cursor: onOpen ? "pointer" : "default" }} />)}
      </svg>
      {hv && (
        <div className="tooltip" style={{ left: Math.min(w - 250, Math.max(0, sx(hv.i) - 110)), top: Math.max(0, sy(hv.v) - 108) }}>
          <div><b style={{ fontWeight: 500 }}>{new Date(hv.s.start_ms).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", year: "numeric" })}</b></div>
          <div className="mono" style={{ color: "var(--pink)" }}>{fmtVal(hv.v, metric)}{metric === "accuracy" ? " median" : ""}</div>
          <div className="faint">{hv.s.plays} plays · {hv.s.completed} finished</div>
          <div className="faint">Best: {hv.s.best_label} ({hv.s.best_accuracy.toFixed(1)}%)</div>
        </div>
      )}
    </div>
  );
}

export type SittingMetric = "bias" | "accuracy" | "marv" | "spread";
export const SITTING_METRICS: { k: SittingMetric; label: string }[] = [
  { k: "bias", label: "Median Bias" },
  { k: "accuracy", label: "Accuracy" },
  { k: "marv", label: "Marvelous %" },
  { k: "spread", label: "Spread (MAD)" },
];

/** Run-by-run storytelling bar chart for the latest sitting with target zones, setting-change dividers, and direct value labels. */
export function SittingChart({
  runs,
  dividers,
  metric,
  height = 225,
  onOpen,
}: {
  runs: SittingRun[];
  dividers: SettingDivider[];
  metric: SittingMetric;
  height?: number;
  onOpen?: (playId: number) => void;
}) {
  const [ref, w] = useWidth(760);
  if (runs.length === 0) return null;

  const pad = { l: 48, r: 16, t: 24, b: 44 };
  const plotW = Math.max(120, w - pad.l - pad.r);
  const plotH = Math.max(80, height - pad.t - pad.b);
  const colW = plotW / runs.length;
  const barW = Math.min(58, Math.max(20, colW * 0.56));
  const cx = (i: number) => pad.l + colW * (i + 0.5);

  const valOf = (r: SittingRun): number | null => {
    if (metric === "bias") return r.bias;
    if (metric === "accuracy") return r.accuracy;
    if (metric === "marv") return r.marv_pct;
    return r.spread;
  };
  const vals = runs.map(valOf).filter((v): v is number => v != null && Number.isFinite(v));

  let yMin = 0;
  let yMax = 100;
  if (metric === "bias") {
    const lo = Math.min(-15, ...(vals.length ? vals : [-20]));
    const hi = Math.max(12, ...(vals.length ? vals : [12]));
    yMin = Math.floor((lo - 5) / 5) * 5;
    yMax = Math.ceil((hi + 4) / 5) * 5;
  } else if (metric === "accuracy") {
    yMin = 0;
    yMax = 100;
  } else if (metric === "marv") {
    yMin = 0;
    yMax = Math.min(100, Math.max(50, Math.ceil((Math.max(40, ...vals) + 8) / 10) * 10));
  } else {
    yMin = 0;
    yMax = Math.max(35, Math.ceil((Math.max(30, ...vals) + 6) / 5) * 5);
  }
  const sy = (v: number) => pad.t + (1 - (v - yMin) / Math.max(1, yMax - yMin)) * plotH;
  const y0 = metric === "bias" ? sy(0) : pad.t + plotH;

  const ticks = metric === "bias"
    ? [yMin, -20, -10, 0, 10, yMax].filter((v, i, arr) => v >= yMin && v <= yMax && arr.indexOf(v) === i)
    : [yMin, Math.round((yMin + yMax) / 2), yMax];

  const barColor = (r: SittingRun, v: number) => {
    if (metric === "bias") return Math.abs(v) <= 12 ? "var(--j-great)" : Math.abs(v) <= 22 ? "var(--amber)" : "var(--pink)";
    if (metric === "spread") return v <= 25 ? "var(--j-great)" : v <= 34 ? "var(--violet)" : "var(--amber)";
    if (metric === "marv") return v >= 40 ? "var(--j-great)" : "var(--violet)";
    return r.is_pb ? "var(--j-great)" : r.completed ? "var(--violet)" : "var(--amber)";
  };

  const fmtDirect = (v: number) => {
    if (metric === "bias") return `${v > 0 ? "+" : ""}${v.toFixed(1)}`;
    if (metric === "spread") return `${v.toFixed(1)}`;
    return `${v.toFixed(1)}%`;
  };

  return (
    <div ref={ref}>
      <svg className="chart" width={w} height={height}>
        {metric === "bias" && (
          <rect
            x={pad.l}
            y={sy(Math.min(10, yMax))}
            width={plotW}
            height={Math.max(0, sy(Math.max(-10, yMin)) - sy(Math.min(10, yMax)))}
            fill="var(--j-great)"
            opacity={0.09}
            rx={4}
          />
        )}
        <g className="axis">
          {ticks.map((t) => (
            <g key={t}>
              <line
                x1={pad.l}
                x2={w - pad.r}
                y1={sy(t)}
                y2={sy(t)}
                stroke={metric === "bias" && t === 0 ? "var(--j-great)" : undefined}
                strokeDasharray={metric === "bias" && t === 0 ? "4 3" : undefined}
                opacity={metric === "bias" && t === 0 ? 0.75 : 0.45}
              />
              <text x={pad.l - 7} y={sy(t) + 3.5} textAnchor="end" fill={metric === "bias" && t === 0 ? "var(--j-great)" : undefined}>
                {metric === "bias" ? `${t > 0 ? "+" : ""}${t}` : metric === "spread" ? `${t}ms` : `${t}%`}
              </text>
            </g>
          ))}
        </g>

        {dividers.map((d, idx) => {
          const x = pad.l + d.before_index * colW;
          return (
            <g key={idx}>
              <line x1={x} x2={x} y1={pad.t - 8} y2={pad.t + plotH} stroke="var(--pink)" strokeWidth={1.3} strokeDasharray="3 3" opacity={0.85} />
              <text x={x + 5} y={pad.t - 10} fill="var(--pink)" fontSize={10.5} fontWeight={600}>
                {d.label}
              </text>
            </g>
          );
        })}

        {runs.map((r, i) => {
          const v = valOf(r);
          if (v == null || !Number.isFinite(v)) return null;
          const x = cx(i);
          const yv = sy(v);
          const top = Math.min(y0, yv);
          const h = Math.max(4, Math.abs(yv - y0));
          const col = barColor(r, v);
          const labelY = metric === "bias" && v < 0 ? Math.min(pad.t + plotH - 2, top + h + 13) : Math.max(pad.t + 10, top - 6);
          const subTag = [
            r.scroll_speed != null ? `spd ${(r.scroll_speed / 10).toFixed(1)}` : null,
            r.is_pb ? "PB" : !r.completed ? "fail" : null,
          ]
            .filter(Boolean)
            .join(" · ");
          return (
            <g
              key={r.play_id}
              style={{ cursor: onOpen ? "pointer" : "default" }}
              onClick={() => onOpen?.(r.play_id)}
            >
              <title>{`${r.chart_label}\nAcc: ${r.accuracy.toFixed(2)}%${r.marv_pct != null ? ` · Marv: ${r.marv_pct.toFixed(1)}%` : ""}${r.bias != null ? ` · Bias: ${r.bias >= 0 ? "+" : ""}${r.bias.toFixed(1)} ms` : ""}${r.spread != null ? ` · MAD: ${r.spread.toFixed(1)} ms` : ""}${r.scroll_speed != null ? ` · Scroll ${(r.scroll_speed / 10).toFixed(1)}` : ""}`}</title>
              <rect x={x - barW / 2} y={top} width={barW} height={h} rx={4} fill={col} opacity={0.86} />
              <text
                x={x}
                y={labelY}
                textAnchor="middle"
                fill={metric === "bias" && Math.abs(v) <= 12 ? "var(--j-great)" : "var(--text)"}
                fontSize={11}
                fontWeight={600}
                fontFamily="var(--mono)"
              >
                {fmtDirect(v)}
              </text>
              <text x={x} y={height - 20} textAnchor="middle" fill="var(--text)" fontSize={10.5} fontWeight={r.is_pb ? 600 : 400}>
                {r.short_label}
              </text>
              {subTag && (
                <text x={x} y={height - 6} textAnchor="middle" fill={r.is_pb ? "var(--j-great)" : "var(--text-3)"} fontSize={9.5} fontFamily="var(--mono)">
                  {subTag}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}

/** Visual comparison of median timing bias across Quaver scroll-speed bands. */
export function ScrollSpeedProfileChart({ bands, height = 165 }: { bands: ScrollSpeedBand[]; height?: number }) {
  const [ref, w] = useWidth(520);
  if (bands.length === 0) return null;
  const pad = { l: 44, r: 14, t: 18, b: 36 };
  const plotW = Math.max(120, w - pad.l - pad.r);
  const plotH = Math.max(60, height - pad.t - pad.b);
  const colW = plotW / bands.length;
  const barW = Math.min(54, Math.max(22, colW * 0.52));
  const lo = Math.min(-15, ...bands.map((b) => b.median_bias_ms));
  const hi = Math.max(12, ...bands.map((b) => b.median_bias_ms));
  const yMin = Math.floor((lo - 5) / 5) * 5;
  const yMax = Math.ceil((hi + 5) / 5) * 5;
  const sy = (v: number) => pad.t + (1 - (v - yMin) / Math.max(1, yMax - yMin)) * plotH;
  const y0 = sy(0);

  return (
    <div ref={ref}>
      <svg className="chart" width={w} height={height}>
        <rect
          x={pad.l}
          y={sy(Math.min(10, yMax))}
          width={plotW}
          height={Math.max(0, sy(Math.max(-10, yMin)) - sy(Math.min(10, yMax)))}
          fill="var(--j-great)"
          opacity={0.09}
          rx={4}
        />
        <line x1={pad.l} x2={w - pad.r} y1={y0} y2={y0} stroke="var(--j-great)" strokeDasharray="4 3" opacity={0.75} />
        <g className="axis">
          <text x={pad.l - 6} y={y0 + 3.5} textAnchor="end" fill="var(--j-great)">0</text>
          <text x={pad.l - 6} y={sy(yMin) + 3.5} textAnchor="end">{yMin}</text>
          <text x={pad.l - 6} y={sy(yMax) + 3.5} textAnchor="end">+{yMax}</text>
        </g>
        {bands.map((b, i) => {
          const x = pad.l + colW * (i + 0.5);
          const yv = sy(b.median_bias_ms);
          const top = Math.min(y0, yv);
          const h = Math.max(4, Math.abs(yv - y0));
          const col = Math.abs(b.median_bias_ms) <= 12 ? "var(--j-great)" : b.is_current ? "var(--pink)" : "var(--amber)";
          const labelY = b.median_bias_ms < 0 ? Math.min(pad.t + plotH - 2, top + h + 12) : Math.max(pad.t + 10, top - 5);
          return (
            <g key={b.band}>
              <rect x={x - barW / 2} y={top} width={barW} height={h} rx={4} fill={col} opacity={b.is_current ? 0.95 : 0.72} stroke={b.is_current ? "var(--text)" : "none"} strokeWidth={1.2} />
              <text x={x} y={labelY} textAnchor="middle" fill="var(--text)" fontSize={10.5} fontWeight={600} fontFamily="var(--mono)">
                {b.median_bias_ms > 0 ? "+" : ""}{b.median_bias_ms.toFixed(1)}
              </text>
              <text x={x} y={height - 16} textAnchor="middle" fill={b.is_current ? "var(--pink)" : "var(--text)"} fontSize={10} fontWeight={b.is_current ? 600 : 400}>
                {b.band}
              </text>
              <text x={x} y={height - 4} textAnchor="middle" fill="var(--text-3)" fontSize={9.5} fontFamily="var(--mono)">
                {b.n_plays}p{b.is_current ? " · now" : ""}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}
