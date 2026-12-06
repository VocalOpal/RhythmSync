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
        {roll.length > 2 && <polyline points={roll.map((p) => p.join(",")).join(" ")} fill="none" stroke="var(--text-3)" strokeDasharray="4 3" strokeWidth="1.6" />}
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
  start_ms: number; end_ms: number; best_play_id: number; plays: number; completed: number; accuracy_median: number; accuracy_q25: number; accuracy_q75: number;
  spread_median: number | null; bias_median: number | null; best_label: string; best_accuracy: number; gap_days: number | null;
}

const sessionValue = (s: SessionPoint, m: SessionMetric): number | null => {
  const v = m === "accuracy" ? s.accuracy_median : m === "spread" ? s.spread_median : m === "completed" ? (s.plays > 0 ? (s.completed / s.plays) * 100 : null) : s.bias_median;
  return v != null && Number.isFinite(v) ? v : null;
};
const fmtVal = (v: number, m: SessionMetric) =>
  m === "accuracy" ? `${v.toFixed(1)}%` : m === "completed" ? `${v.toFixed(0)}%` : m === "spread" ? `${v.toFixed(1)} ms` : `${Math.abs(v).toFixed(0)} ms ${v < 0 ? "early" : "late"}`;
const shortDate = (ms: number) => new Date(ms).toLocaleDateString("en-GB", { day: "numeric", month: "short" });

/** One column per sitting; shaded columns contain plays in a comparison window. */
export function SessionChart({
  sessions,
  metric,
  firstRange,
  latestRange,
  windowSize,
  height = 240,
  onOpen,
}: {
  sessions: SessionPoint[];
  metric: SessionMetric;
  firstRange: [number, number] | null;
  latestRange: [number, number] | null;
  windowSize: number;
  height?: number;
  onOpen?: (s: SessionPoint) => void;
}) {
  const [ref, w] = useWidth(800);
  const [hover, setHover] = useState<number | null>(null);
  const pts = sessions.flatMap((s, i) => {
    const v = sessionValue(s, metric);
    return v == null ? [] : [{ s, i, v }];
  });
  if (pts.length === 0) return <div ref={ref} className="progress-chart-empty">No sittings with this measure yet.</div>;

  const pad = { l: 48, r: 16, t: 26, b: 30 };
  const plotH = height - pad.t - pad.b;
  const invert = metric === "spread";
  const vals = pts.flatMap((p) => metric === "accuracy" ? [p.s.accuracy_q25, p.s.accuracy_q75, p.v] : [p.v]);
  let lo = Math.min(...vals);
  let hi = Math.max(...vals);
  if (metric === "bias") {
    hi = Math.max(Math.abs(lo), Math.abs(hi), 10);
    lo = -hi;
  } else if (metric === "completed") {
    lo = 0;
    hi = 100;
  } else {
    const padding = Math.max(2, (hi - lo) * 0.12);
    lo = Math.max(0, lo - padding);
    hi = metric === "accuracy" ? Math.min(100, hi + padding) : hi + padding;
  }

  const n = sessions.length;
  const colW = (w - pad.l - pad.r) / n;
  const sx = (i: number) => pad.l + colW * (i + 0.5);
  const sy = (v: number) => {
    const t = (v - lo) / (hi - lo);
    return pad.t + (invert ? t : 1 - t) * plotH;
  };
  const ticks = Array.from({ length: 5 }, (_, i) => lo + (hi - lo) * i / 4);
  const line = pts.map((p, i) => (i ? "L" : "M") + " " + sx(p.i) + " " + sy(p.v)).join(" ");
  const every = Math.max(1, Math.ceil(60 / colW));
  const hv = pts.find((p) => p.i === hover);
  const windows = [
    { range: firstRange, name: "First", className: "first" },
    { range: latestRange, name: "Latest", className: "latest" },
  ].flatMap(({ range, name, className }) => {
    if (!range || !windowSize) return [];
    const first = sessions.findIndex((s) => s.end_ms >= range[0] && s.start_ms <= range[1]);
    const last = sessions.reduce((index, s, i) => s.end_ms >= range[0] && s.start_ms <= range[1] ? i : index, first);
    return first < 0 ? [] : [{ first, last, name, className }];
  });
  let breakLabelEnd = pad.l;
  return (
    <div ref={ref} className="progress-chart-wrap">
      {windows.length > 0 && (
        <div className="progress-window-legend">
          {windows.map((item) => <span key={item.name}><i className={"progress-window-swatch " + item.className} />{item.name} {windowSize}</span>)}
          <span className="progress-note">Shading marks sittings containing those plays</span>
        </div>
      )}
      <div className="progress-chart-wrap">
        <svg className="chart" width={w} height={height} aria-label="Session history" onMouseLeave={() => setHover(null)}>
          {windows.map(({ first, last, name, className }, lane) => (
            <g key={name} className={"progress-window-range " + className}>
              <rect x={pad.l + colW * first} y={pad.t} width={colW * (last - first + 1)} height={plotH} />
              <line x1={pad.l + colW * first} x2={pad.l + colW * (last + 1)} y1={pad.t - 3 - lane * 4} y2={pad.t - 3 - lane * 4} />
            </g>
          ))}
          <g className="axis">
            {ticks.map((v, i) => (
              <g key={i}>
                <line className={metric === "bias" && i === 2 ? "progress-zero-line" : undefined} x1={pad.l} x2={w - pad.r} y1={sy(v)} y2={sy(v)} />
                <text x={pad.l - 8} y={sy(v) + 4} textAnchor="end">{v.toFixed(0)}{metric === "accuracy" || metric === "completed" ? "%" : " ms"}</text>
              </g>
            ))}
          </g>
          {sessions.map((s, i) => {
            if (i === 0 || s.gap_days == null || s.gap_days < 14) return null;
            const x = sx(i) - colW / 2;
            const label = Math.round(s.gap_days) + "d break";
            const chipW = label.length * 6.4 + 12;
            const chipX = Math.min(x + 3, w - pad.r - chipW);
            const showChip = chipX >= breakLabelEnd + 3;
            if (showChip) breakLabelEnd = chipX + chipW;
            return (
              <g key={s.start_ms}>
                <title>{Math.round(s.gap_days)}-day break before {shortDate(s.start_ms)}</title>
                <line className="progress-event-line" x1={x} x2={x} y1={pad.t} y2={pad.t + plotH} />
                {showChip && <><rect className="progress-event-chip" x={chipX} y={2} width={chipW} height={17} rx={4} /><text className="progress-event-label" x={chipX + 6} y={14}>{label}</text></>}
              </g>
            );
          })}
          {metric === "accuracy" && pts.map((p) => <line key={p.i} x1={sx(p.i)} x2={sx(p.i)} y1={sy(p.s.accuracy_q25)} y2={sy(p.s.accuracy_q75)} stroke="var(--violet)" strokeWidth={Math.min(10, colW * 0.35)} strokeLinecap="round" opacity=".24" />)}
          <path d={line} fill="none" stroke="var(--violet)" strokeWidth="2" />
          {pts.map((p) => (
            <g key={p.i} role={onOpen ? "button" : undefined} tabIndex={onOpen ? 0 : undefined}
              aria-label={shortDate(p.s.start_ms) + " · " + fmtVal(p.v, metric) + " · " + p.s.plays + " plays"}
              className="progress-plot-action"
              onFocus={() => setHover(p.i)} onBlur={() => setHover(null)} onMouseEnter={() => setHover(p.i)}
              onClick={() => onOpen?.(p.s)} onKeyDown={(e) => {
                if (onOpen && (e.key === "Enter" || e.key === " ")) {
                  e.preventDefault();
                  onOpen(p.s);
                }
              }}>
              <rect x={sx(p.i) - colW / 2} y={pad.t} width={colW} height={plotH} fill="transparent" />
              <circle cx={sx(p.i)} cy={sy(p.v)} r={3 + Math.min(4, Math.sqrt(p.s.plays))} fill="var(--violet)" stroke={hover === p.i ? "var(--text)" : "var(--ink-1)"} strokeWidth="2" />
            </g>
          ))}
          <g className="axis">
            {sessions.map((s, i) => (i === n - 1 || (i % every === 0 && (i === 0 ? n > 1 && colW * (n - 1) >= 48 : n - 1 - i >= every)) ? (
              <text key={i} x={sx(i)} y={height - 10} textAnchor="middle">{shortDate(s.start_ms)}</text>
            ) : null))}
          </g>
        </svg>
        {hv && (
          <div className="tooltip" style={{ left: Math.max(0, Math.min(w - 230, sx(hv.i) - 100)), top: Math.max(0, sy(hv.v) - 100) }}>
            <strong>{shortDate(hv.s.start_ms)}</strong>
            <div className="mono">{fmtVal(hv.v, metric)}{metric === "accuracy" ? " median" : ""}</div>
            <div className="faint">{hv.s.plays} plays · {hv.s.completed} finished</div>
            <div className="faint">Best · {hv.s.best_label} ({hv.s.best_accuracy.toFixed(1)}%)</div>
          </div>
        )}
      </div>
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
  if (runs.length === 0) return <div ref={ref} className="progress-chart-empty">No runs recorded.</div>;

  const pad = { l: 48, r: 18, t: dividers.length ? 30 : 18, b: 52 };
  const width = Math.max(w, pad.l + pad.r + runs.length * 112);
  const plotW = width - pad.l - pad.r;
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

  if (vals.length === 0) return <div ref={ref} className="progress-chart-empty">No runs with this measure yet.</div>;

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

  const barColor = (r: SittingRun, v: number | null) => {
    if (!r.completed || (metric === "bias" && v != null && Math.abs(v) > 10)) return "var(--amber)";
    return "var(--violet)";
  };

  const fmtDirect = (v: number) => {
    if (metric === "bias") return `${v > 0 ? "+" : ""}${v.toFixed(1)}`;
    if (metric === "spread") return `${v.toFixed(1)}`;
    return `${v.toFixed(1)}%`;
  };

  return (
    <div ref={ref} className="progress-sitting-scroll">
      <svg className="chart" style={{ width }} height={height} aria-label="Latest sitting runs">
        {metric === "bias" && (
          <rect
            x={pad.l}
            y={sy(Math.min(10, yMax))}
            width={plotW}
            height={Math.max(0, sy(Math.max(-10, yMin)) - sy(Math.min(10, yMax)))}
            fill="var(--green)"
            opacity={0.12}
            rx={4}
          />
        )}
        <g className="axis">
          {ticks.map((t) => (
            <g key={t}>
              <line
                x1={pad.l}
                x2={width - pad.r}
                y1={sy(t)}
                y2={sy(t)}
                className={metric === "bias" && t === 0 ? "progress-zero-line" : undefined}
              />
              <text x={pad.l - 7} y={sy(t) + 3.5} textAnchor="end">
                {metric === "bias" ? `${t > 0 ? "+" : ""}${t}` : metric === "spread" ? `${t}ms` : `${t}%`}
              </text>
            </g>
          ))}
        </g>

        {dividers.map((d, idx) => {
          const x = pad.l + d.before_index * colW;
          const limit = dividers[idx + 1] ? pad.l + dividers[idx + 1].before_index * colW - x - 5 : width - x - 4;
          const maxChars = Math.max(0, Math.floor((limit - 12) / 6.4));
          const label = d.label.length > maxChars ? d.label.slice(0, Math.max(0, maxChars - 1)) + "…" : d.label;
          return (
            <g key={idx}>
              <title>{d.label}</title>
              <line className="progress-event-line" x1={x} x2={x} y1={pad.t - 6} y2={pad.t + plotH} />
              {maxChars > 4 && (
                <>
                  <rect className="progress-event-chip" x={x + 3} y={3} width={label.length * 6.4 + 12} height={18} rx={4} />
                  <text className="progress-event-label" x={x + 9} y={16}>{label}</text>
                </>
              )}
            </g>
          );
        })}

        {runs.map((r, i) => {
          const raw = valOf(r);
          const v = raw != null && Number.isFinite(raw) ? raw : null;
          const x = cx(i);
          const yv = v == null ? y0 : sy(v);
          const top = Math.min(y0, yv);
          const h = Math.max(4, Math.abs(yv - y0));
          const col = barColor(r, v);
          const labelY = metric === "bias" && v != null && v < 0 ? Math.min(pad.t + plotH - 2, top + h + 13) : Math.max(pad.t + 10, top - 6);
          const subTag = [
            r.scroll_speed != null ? "Scroll " + (r.scroll_speed / 10).toFixed(1) : null,
            r.is_pb ? "PB" : !r.completed ? "Fail" : null,
          ]
            .filter(Boolean)
            .join(" · ");
          return (
            <g
              key={r.play_id}
              className="progress-plot-action"
              role={onOpen ? "button" : undefined}
              tabIndex={onOpen ? 0 : undefined}
              aria-label={r.short_label + " · " + r.chart_label + (subTag ? " · " + subTag : "")}
              onClick={() => onOpen?.(r.play_id)}
              onKeyDown={(e) => {
                if (onOpen && (e.key === "Enter" || e.key === " ")) {
                  e.preventDefault();
                  onOpen(r.play_id);
                }
              }}
            >
              <title>{`${r.chart_label}\nAcc: ${r.accuracy.toFixed(2)}%${r.marv_pct != null ? ` · Marv: ${r.marv_pct.toFixed(1)}%` : ""}${r.bias != null ? ` · Bias: ${r.bias >= 0 ? "+" : ""}${r.bias.toFixed(1)} ms` : ""}${r.spread != null ? ` · MAD: ${r.spread.toFixed(1)} ms` : ""}${r.scroll_speed != null ? ` · Scroll ${(r.scroll_speed / 10).toFixed(1)}` : ""}`}</title>
              <rect x={x - colW / 2} y={pad.t} width={colW} height={plotH + pad.b} fill="transparent" />
              {v != null && <rect className="progress-run-bar" x={x - barW / 2} y={top} width={barW} height={h} rx={3} fill={col} />}
              <text
                x={x}
                y={labelY}
                textAnchor="middle"
                fill="var(--text)"
                fontSize={11}
                fontWeight={600}
                fontFamily="var(--mono)"
              >
                {v == null ? "—" : fmtDirect(v)}
              </text>
              <text x={x} y={height - 20} textAnchor="middle" fill="var(--text)" fontSize={11} fontWeight={r.is_pb ? 600 : 400}>
                {r.short_label.length > 16 ? r.short_label.slice(0, 15) + "…" : r.short_label}
              </text>
              {subTag && (
                <text x={x} y={height - 6} textAnchor="middle" fill={r.is_pb ? "var(--green)" : "var(--text-3)"} fontSize={11} fontFamily="var(--mono)">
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
              <text x={x} y={labelY} textAnchor="middle" fill="var(--text)" fontSize={11} fontWeight={600} fontFamily="var(--mono)">
                {b.median_bias_ms > 0 ? "+" : ""}{b.median_bias_ms.toFixed(1)}
              </text>
              <text x={x} y={height - 16} textAnchor="middle" fill={b.is_current ? "var(--pink)" : "var(--text)"} fontSize={11} fontWeight={b.is_current ? 600 : 400}>
                {b.band}
              </text>
              <text x={x} y={height - 4} textAnchor="middle" fill="var(--text-3)" fontSize={11} fontFamily="var(--mono)">
                {b.n_plays}p{b.is_current ? " · now" : ""}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}
