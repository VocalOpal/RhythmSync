// Interactive note timeline: hit error over song time, misses, releases and density.
// Uses a cached offscreen static canvas + binary-search hit testing so hovering never redraws all notes.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AnalysedEvent, SectionStats } from "../lib/api";
import { fmtTime } from "../lib/format";

const J_COL: Record<string, string> = { marv: "#f3eefe", perf: "#f3d48c", great: "#8fd8a6", good: "#7fb8f0", okay: "#c79cf5", miss: "#f08a96" };

export interface TimelineFilter { heads: boolean; releases: boolean; lane: number | null; tagBit: number | null; onlyMisses: boolean }

export const Timeline = memo(function Timeline({ events, sections, rate, okayWindow, selected, onSelect, filter, height = 300 }: {
  events: AnalysedEvent[]; sections: SectionStats[]; rate: number; okayWindow: number; selected: number | null;
  onSelect: (i: number | null) => void; filter: TimelineFilter; height?: number;
}) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const staticCanvas = useRef<HTMLCanvasElement | null>(null);
  const lastSize = useRef<{ w: number; h: number; dpr: number }>({ w: 0, h: 0, dpr: 0 });
  const [w, setW] = useState(900);
  const [hover, setHover] = useState<number | null>(null);
  const span = Math.ceil((okayWindow * 1.5) / rate / 10) * 10 + 10; // y-range covers release windows too
  const pad = { l: 44, r: 12, t: 12, b: 46 };
  const plotH = height - pad.t - pad.b;

  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const o = new ResizeObserver(([e]) => {
      const next = Math.max(300, Math.round(e.contentRect.width));
      setW((prev) => (prev === next ? prev : next));
    });
    o.observe(el);
    return () => o.disconnect();
  }, []);

  // Pre-sort visible event indices by target_ms once so hit-testing is O(log n) instead of O(n).
  const { t0, t1, visibleIdx } = useMemo(() => {
    if (events.length === 0) return { t0: 0, t1: 1, visibleIdx: [] as number[] };
    let mn = Infinity;
    let mx = -Infinity;
    const vis: number[] = [];
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      const t = e.target_ms;
      if (t < mn) mn = t;
      if (t > mx) mx = t;
      if (e.kind === "mine") continue;
      if (e.kind === "head" && !filter.heads) continue;
      if (e.kind === "release" && !filter.releases) continue;
      if (filter.lane != null && e.lane !== filter.lane) continue;
      if (filter.tagBit != null && (e.tags & filter.tagBit) === 0) continue;
      if (filter.onlyMisses && e.judgement !== "miss") continue;
      vis.push(i);
    }
    vis.sort((a, b) => events[a].target_ms - events[b].target_ms);
    return { t0: mn, t1: mx, visibleIdx: vis };
  }, [events, filter]);

  const timeSpan = Math.max(1, t1 - t0);
  const plotW = Math.max(1, w - pad.l - pad.r);
  const sx = useCallback((t: number) => pad.l + ((t - t0) / timeSpan) * plotW, [t0, timeSpan, plotW, pad.l]);
  const sy = useCallback((err: number) => pad.t + (0.5 - Math.max(-span, Math.min(span, err)) / (2 * span)) * plotH, [pad.t, span, plotH]);
  const yOf = useCallback(
    (e: AnalysedEvent) => {
      if (e.hit_error_ms != null && e.judgement !== "miss") return sy(e.hit_error_ms);
      if (e.miss_kind === "early_press" || e.miss_kind === "early_release") return pad.t + plotH - 4;
      return pad.t + 4;
    },
    [sy, pad.t, plotH],
  );

  // Paint overlay (static bitmap + up to 2 highlight circles) in < 0.1 ms.
  const paintOverlay = useCallback(
    (hvIdx: number | null, selIdx: number | null) => {
      const c = canvas.current;
      const sc = staticCanvas.current;
      if (!c || !sc) return;
      const dpr = window.devicePixelRatio || 1;
      if (lastSize.current.w !== w || lastSize.current.h !== height || lastSize.current.dpr !== dpr) {
        c.width = Math.round(w * dpr);
        c.height = Math.round(height * dpr);
        lastSize.current = { w, h: height, dpr };
      }
      const g = c.getContext("2d")!;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, height);
      g.drawImage(sc, 0, 0, w, height);
      for (const idx of [hvIdx, selIdx]) {
        if (idx == null || !events[idx]) continue;
        const e = events[idx];
        g.strokeStyle = idx === selIdx ? "#f2a7cb" : "rgba(255,255,255,0.75)";
        g.lineWidth = 2;
        g.beginPath();
        g.arc(sx(e.target_ms), yOf(e), 7, 0, Math.PI * 2);
        g.stroke();
      }
    },
    [events, w, height, sx, yOf],
  );

  // Render static layer (grid, density bars, all visible notes, time axis) ONLY when data/filter/size changes.
  useEffect(() => {
    const dpr = window.devicePixelRatio || 1;
    let sc = staticCanvas.current;
    if (!sc) {
      sc = document.createElement("canvas");
      staticCanvas.current = sc;
    }
    sc.width = Math.round(w * dpr);
    sc.height = Math.round(height * dpr);
    const g = sc.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, height);

    let maxNps = 1;
    for (let i = 0; i < sections.length; i++) {
      if (sections[i].nps > maxNps) maxNps = sections[i].nps;
    }
    g.fillStyle = "rgba(181,156,255,0.16)";
    for (let i = 0; i < sections.length; i++) {
      const s = sections[i];
      const x0 = sx(s.start_ms), x1 = sx(Math.min(s.end_ms, t1));
      const hgt = (s.nps / maxNps) * 22;
      g.fillRect(x0, height - 18 - hgt, Math.max(1, x1 - x0 - 1), hgt);
    }

    g.fillStyle = "rgba(160,150,180,0.8)";
    g.font = '11px "Geist Mono Variable", "Geist Mono", ui-monospace, monospace';
    g.textAlign = "right";
    for (const v of [-span / 2, 0, span / 2]) {
      g.beginPath();
      g.moveTo(pad.l, sy(v));
      g.lineTo(w - pad.r, sy(v));
      g.strokeStyle = v === 0 ? "rgba(255,255,255,0.18)" : "rgba(255,255,255,0.05)";
      g.stroke();
      g.fillText(v === 0 ? "0" : `${v > 0 ? "+" : ""}${v}`, pad.l - 8, sy(v) + 4);
    }
    g.textAlign = "left";
    g.fillText("late", pad.l + 4, sy(span) + 12);
    g.fillText("early", pad.l + 4, sy(-span) - 4);

    g.globalAlpha = 0.85;
    for (let vi = 0; vi < visibleIdx.length; vi++) {
      const e = events[visibleIdx[vi]];
      const x = sx(e.target_ms), y = yOf(e);
      const col = J_COL[e.judgement];
      if (e.judgement === "miss") {
        g.strokeStyle = col;
        g.lineWidth = 1.6;
        g.beginPath();
        g.moveTo(x - 3, y - 3); g.lineTo(x + 3, y + 3); g.moveTo(x + 3, y - 3); g.lineTo(x - 3, y + 3);
        g.stroke();
      } else if (e.kind === "release") {
        g.strokeStyle = col;
        g.lineWidth = 1.2;
        g.beginPath(); g.arc(x, y, 2.6, 0, Math.PI * 2); g.stroke();
      } else {
        g.fillStyle = col;
        g.beginPath(); g.arc(x, y, 2.2, 0, Math.PI * 2); g.fill();
      }
    }
    g.globalAlpha = 1;

    g.fillStyle = "rgba(160,150,180,0.8)";
    g.textAlign = "center";
    const ticks = 8;
    for (let i = 0; i <= ticks; i++) {
      const t = t0 + (timeSpan * i) / ticks;
      g.fillText(fmtTime(t, rate), sx(t), height - 2);
    }
    paintOverlay(hover, selected);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [events, visibleIdx, w, height, sections, rate, span, t0, t1]);

  // Cheap overlay redraw on hover or selection change only.
  useEffect(() => {
    paintOverlay(hover, selected);
  }, [hover, selected, paintOverlay]);

  // O(log n) binary-search hit test on x window [mx - 14, mx + 14].
  const pick = useCallback(
    (mx: number, my: number) => {
      if (visibleIdx.length === 0) return null;
      const tMin = t0 + ((mx - 14 - pad.l) / plotW) * timeSpan;
      const tMax = t0 + ((mx + 14 - pad.l) / plotW) * timeSpan;
      let lo = 0, hi = visibleIdx.length;
      while (lo < hi) {
        const mid = (lo + hi) >>> 1;
        if (events[visibleIdx[mid]].target_ms < tMin) lo = mid + 1;
        else hi = mid;
      }
      let best = -1, bd = 14 * 14;
      for (let k = lo; k < visibleIdx.length; k++) {
        const idx = visibleIdx[k];
        const e = events[idx];
        if (e.target_ms > tMax) break;
        const dx = sx(e.target_ms) - mx;
        const dy = yOf(e) - my;
        const d = dx * dx + dy * dy;
        if (d < bd) { bd = d; best = idx; }
      }
      return best < 0 ? null : best;
    },
    [visibleIdx, events, t0, timeSpan, plotW, pad.l, sx, yOf],
  );

  const hv = hover != null ? events[hover] : null;
  return (
    <div ref={wrap} style={{ position: "relative" }}>
      <canvas
        ref={canvas}
        style={{ width: w, height, display: "block", cursor: hover != null ? "pointer" : "default" }}
        onMouseMove={(ev) => {
          const hit = pick(ev.nativeEvent.offsetX, ev.nativeEvent.offsetY);
          setHover((prev) => (prev === hit ? prev : hit));
        }}
        onMouseLeave={() => setHover((prev) => (prev === null ? null : null))}
        onClick={(ev) => onSelect(pick(ev.nativeEvent.offsetX, ev.nativeEvent.offsetY))}
      />
      {hv && (
        <div className="tooltip" style={{ left: Math.min(w - 210, sx(hv.target_ms) + 12), top: Math.max(0, yOf(hv) - 50) }}>
          <div>{hv.kind === "release" ? "Release" : "Note"} · lane {hv.lane} · {fmtTime(hv.target_ms, rate)}</div>
          <div className="mono" style={{ color: J_COL[hv.judgement] }}>
            {hv.judgement.toUpperCase()} {hv.hit_error_ms != null && hv.judgement !== "miss" ? `${hv.hit_error_ms > 0 ? "+" : ""}${hv.hit_error_ms.toFixed(1)} ms` : (hv.miss_kind ?? "").replace(/_/g, " ")}
          </div>
        </div>
      )}
    </div>
  );
});

/** Vertical lanes around a selected event: notes as bars, inputs as ticks. */
export const MiniField = memo(function MiniField({ events, center, keyCount, rate, windowMs = 1200, laneKeys = [] }: { events: AnalysedEvent[]; center: AnalysedEvent; keyCount: number; rate: number; windowMs?: number; laneKeys?: string[] }) {
  const h = 260, laneW = 30, w = keyCount * laneW + 24;
  const span = windowMs * rate;
  const t = center.target_ms;
  const sy = (ms: number) => h / 2 - ((ms - t) / span) * (h / 2);
  const near = useMemo(() => {
    const out: AnalysedEvent[] = [];
    const lim = span * 1.2;
    for (let i = 0; i < events.length; i++) {
      if (Math.abs(events[i].target_ms - t) < lim) out.push(events[i]);
    }
    return out;
  }, [events, t, span]);
  return (
    <svg width={w} height={h} className="mini-field" style={{ display: "block" }}>
      {Array.from({ length: keyCount }, (_, i) => (
        <g key={i}>
          <rect x={12 + i * laneW} y={0} width={laneW - 2} height={h} fill={i % 2 ? "rgba(255,255,255,0.02)" : "rgba(255,255,255,0.035)"} />
          {laneKeys[i] && (
            <text x={12 + i * laneW + (laneW - 2) / 2} y={h - 6} textAnchor="middle" fill="var(--text-3)" fontSize="9.5" fontFamily="var(--mono)">
              {laneKeys[i]}
            </text>
          )}
        </g>
      ))}
      <line x1={0} x2={w} y1={h / 2} y2={h / 2} stroke="rgba(242,167,203,0.6)" strokeDasharray="4 3" />
      {near.map((e, i) => {
        const x = 12 + (e.lane - 1) * laneW;
        const y = sy(e.target_ms);
        const sel = e === center;
        return (
          <g key={i}>
            <rect x={x + 3} y={y - 4} width={laneW - 8} height={8} rx={3} fill={e.kind === "release" ? "none" : J_COL[e.judgement]} stroke={J_COL[e.judgement]} strokeWidth={e.kind === "release" ? 1.5 : 0} opacity={sel ? 1 : 0.7} />
            {e.input_ms != null && <line x1={x + 1} x2={x + laneW - 3} y1={sy(e.input_ms)} y2={sy(e.input_ms)} stroke="#fff" strokeWidth={sel ? 2 : 1} opacity={sel ? 0.95 : 0.35} />}
            {sel && <rect x={x} y={y - 9} width={laneW - 2} height={18} rx={5} fill="none" stroke="#f2a7cb" strokeWidth={2} />}
          </g>
        );
      })}
    </svg>
  );
});
