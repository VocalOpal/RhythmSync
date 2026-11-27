// Data visualisations for the continuous Skill Frontier, Stamina Density–Duration Curve,
// Spread-vs-Density Curve, and Model Calibration Proof (Predicted vs Actual Accuracy).
import { useState } from "react";
import { useWidth } from "../charts/charts";

export interface SkillStateView {
  skill: string;
  label: string;
  mu: number;
  sigma: number;
  n_obs: number;
  total_notes: number;
  frontier_nps: number;
  ceiling_nps: number;
  delta_30d?: number | null;
}

export interface StaminaPointView {
  window_secs: number;
  sustained_nps: number;
  n_supporting: number;
}

export interface StaminaCurveView {
  points: StaminaPointView[];
  burst_nps: number;
  decay_slope_k: number;
  comfortable_length_s: number;
  n_plays: number;
}

export interface SpreadCurvePointView {
  nps: number;
  mad_ms: number;
  n: number;
}

export interface SpreadCurveView {
  points: SpreadCurvePointView[];
  coeff_a: number | null;
  exp_b: number;
  nps_at_20ms?: number | null;
  nps_at_30ms?: number | null;
  spread_at_frontier?: number | null;
}

export interface PredictionAuditPointView {
  play_id: number;
  chart_label: string;
  played_at_ms: number;
  predicted_acc: number;
  actual_acc: number;
  error_pp: number;
  interval_lo: number;
  interval_hi: number;
  in_80_interval: boolean;
  p_target: number;
  hit_target: boolean;
  rate: number;
  primary_skill: string;
}

/**
 * Predicted vs Actual accuracy scatter plot proving whether the model actually understands
 * the player out-of-sample (walk-forward prequential predictions before each play).
 */
export function CalibrationProofChart({
  points,
  maePp,
  height = 220,
  onOpenPlay,
}: {
  points: PredictionAuditPointView[];
  maePp: number;
  height?: number;
  onOpenPlay?: (playId: number) => void;
}) {
  const [ref, w] = useWidth(520);
  const [hover, setHover] = useState<number | null>(null);

  if (points.length === 0) {
    return (
      <div ref={ref} className="faint small" style={{ height, display: "grid", placeItems: "center" }}>
        Play 4+ validated charts to start walk-forward out-of-sample prediction checks.
      </div>
    );
  }

  const pad = { l: 44, r: 16, t: 14, b: 32 };
  const plotW = Math.max(120, w - pad.l - pad.r);
  const plotH = Math.max(100, height - pad.t - pad.b);

  let lo = 100;
  let hi = 70;
  for (const p of points) {
    lo = Math.min(lo, p.predicted_acc, p.actual_acc);
    hi = Math.max(hi, p.predicted_acc, p.actual_acc);
  }
  const minV = Math.max(50, Math.floor((lo - 3) / 5) * 5);
  const maxV = Math.min(100, Math.ceil((hi + 2) / 5) * 5);
  const span = Math.max(5, maxV - minV);

  const sx = (v: number) => pad.l + ((Math.max(minV, Math.min(maxV, v)) - minV) / span) * plotW;
  const sy = (v: number) => pad.t + (1 - (Math.max(minV, Math.min(maxV, v)) - minV) / span) * plotH;

  const ticks = [minV, Math.round((minV + maxV) / 2), maxV];
  const band = Math.max(1.5, maePp);
  const polyPts = [
    `${sx(minV)},${sy(Math.min(maxV, minV + band))}`,
    `${sx(Math.max(minV, maxV - band))},${sy(maxV)}`,
    `${sx(maxV)},${sy(maxV)}`,
    `${sx(maxV)},${sy(Math.max(minV, maxV - band))}`,
    `${sx(Math.min(maxV, minV + band))},${sy(minV)}`,
    `${sx(minV)},${sy(minV)}`,
  ].join(" ");

  const hv = hover != null ? points[hover] : null;

  return (
    <div ref={ref} style={{ position: "relative" }}>
      <svg className="chart" width={w} height={height} onMouseLeave={() => setHover(null)}>
        <g className="axis">
          {ticks.map((t) => (
            <g key={t}>
              <line x1={pad.l} x2={w - pad.r} y1={sy(t)} y2={sy(t)} />
              <line x1={sx(t)} x2={sx(t)} y1={pad.t} y2={pad.t + plotH} strokeOpacity={0.35} />
              <text x={pad.l - 7} y={sy(t) + 3.5} textAnchor="end">{t}%</text>
              <text x={sx(t)} y={height - 14} textAnchor="middle">{t}%</text>
            </g>
          ))}
        </g>

        {/* ±MAE calibration band around y = x */}
        <polygon points={polyPts} fill="var(--violet)" opacity={0.11} />
        <line
          x1={sx(minV)}
          y1={sy(minV)}
          x2={sx(maxV)}
          y2={sy(maxV)}
          stroke="rgba(238,234,243,0.45)"
          strokeDasharray="4 3"
          strokeWidth={1.3}
        />

        {points.map((p, i) => {
          const cx = sx(p.predicted_acc);
          const cy = sy(p.actual_acc);
          const col = p.in_80_interval ? "var(--green)" : "var(--pink)";
          return (
            <circle
              key={`${p.play_id}-${i}`}
              cx={cx}
              cy={cy}
              r={hover === i ? 6 : 3.8}
              fill={col}
              stroke="var(--ink-1)"
              strokeWidth={1.2}
              opacity={hover === i ? 1 : 0.86}
              style={{ cursor: onOpenPlay ? "pointer" : "default" }}
              onMouseEnter={() => setHover(i)}
              onClick={() => onOpenPlay?.(p.play_id)}
            />
          );
        })}

        <text x={pad.l + plotW / 2} y={height - 2} textAnchor="middle" fill="var(--text-3)" fontSize="10.5">
          Predicted accuracy (before playing)
        </text>
        <text
          x={11}
          y={pad.t + plotH / 2}
          textAnchor="middle"
          fill="var(--text-3)"
          fontSize="10.5"
          transform={`rotate(-90 11 ${pad.t + plotH / 2})`}
        >
          Actual
        </text>
      </svg>

      {hv && (
        <div
          className="tooltip"
          style={{
            left: Math.min(w - 240, Math.max(pad.l, sx(hv.predicted_acc) - 80)),
            top: Math.max(4, sy(hv.actual_acc) - 74),
          }}
        >
          <div style={{ fontWeight: 550 }}>{hv.chart_label}{hv.rate !== 1 ? ` (${hv.rate.toFixed(2)}×)` : ""}</div>
          <div className="mono">
            Pred {hv.predicted_acc.toFixed(1)}% · Actual {hv.actual_acc.toFixed(1)}%{" "}
            <span style={{ color: hv.in_80_interval ? "var(--green)" : "var(--pink)" }}>
              ({hv.error_pp >= 0 ? "+" : ""}{hv.error_pp.toFixed(1)} pp)
            </span>
          </div>
          <div className="faint xs">
            80% band: {hv.interval_lo.toFixed(1)}–{hv.interval_hi.toFixed(1)}% · {hv.in_80_interval ? "Inside interval" : "Outside interval"}
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * 8-skillset Frontier (μ ± σ) + Ceiling visualization in real NPS (no arbitrary ratings or fixed bins).
 */
export function SkillFrontierBars({
  skills,
  weakestSkill,
  strongestSkill,
}: {
  skills: SkillStateView[];
  weakestSkill?: string | null;
  strongestSkill?: string | null;
}) {
  if (skills.length === 0) return null;
  const maxNps = Math.max(
    6,
    ...skills.map((s) => Math.max(s.ceiling_nps, Math.exp(s.mu + s.sigma), s.frontier_nps)),
  ) * 1.08;
  const pct = (v: number) => `${Math.max(0, Math.min(100, (v / maxNps) * 100))}%`;

  return (
    <div className="stack" style={{ gap: 10 }}>
      {skills.map((s) => {
        const loNps = Math.exp(s.mu - s.sigma);
        const hiNps = Math.exp(s.mu + s.sigma);
        const isWeak = weakestSkill === s.skill;
        const isStrong = strongestSkill === s.skill;
        const lowData = s.n_obs < 3;
        return (
          <div key={s.skill} className="frontier-row">
            <div className="row small" style={{ justifyContent: "space-between", marginBottom: 4, gap: 8 }}>
              <div className="row" style={{ gap: 8 }}>
                <span style={{ fontWeight: 550 }}>{s.label}</span>
                {isWeak && !lowData && <span className="xs" style={{ color: "var(--pink)", fontWeight: 550 }}>Priority focus</span>}
                {isStrong && !lowData && <span className="xs" style={{ color: "var(--green)", fontWeight: 550 }}>Strongest</span>}
                {lowData && <span className="faint xs">low sample</span>}
              </div>
              <div className="mono xs" style={{ color: "var(--text-2)" }}>
                <span>{s.frontier_nps.toFixed(1)} nps</span>
                {s.ceiling_nps > s.frontier_nps + 0.3 && (
                  <span className="faint"> · peak {s.ceiling_nps.toFixed(1)}</span>
                )}
                <span className="faint"> · n={s.n_obs}</span>
              </div>
            </div>
            <div
              style={{
                position: "relative",
                height: 8,
                borderRadius: 4,
                background: "var(--ink-1)",
                border: "1px solid var(--line)",
              }}
              title={`${s.label}: Frontier ${s.frontier_nps.toFixed(1)} nps (model spread ${loNps.toFixed(1)}–${hiNps.toFixed(1)} nps), Ceiling ${s.ceiling_nps.toFixed(1)} nps · ${s.n_obs} plays`}
            >
              {/* Frontier fill */}
              <div
                style={{
                  position: "absolute",
                  left: 0,
                  top: 0,
                  bottom: 0,
                  width: pct(s.frontier_nps),
                  borderRadius: 3,
                  background: isWeak ? "var(--pink)" : isStrong ? "var(--green)" : "var(--violet)",
                  opacity: lowData ? 0.45 : 0.8,
                }}
              />
              {/* Model spread whisker exp(μ ± σ) */}
              <div
                style={{
                  position: "absolute",
                  left: pct(loNps),
                  width: `calc(${pct(hiNps)} - ${pct(loNps)})`,
                  top: 2.5,
                  height: 2,
                  background: "rgba(238,234,243,0.78)",
                }}
              />
              {/* Ceiling diamond marker */}
              {s.ceiling_nps > 0.3 && (
                <div
                  style={{
                    position: "absolute",
                    left: pct(s.ceiling_nps),
                    top: 0.5,
                    width: 5.5,
                    height: 5.5,
                    marginLeft: -2.75,
                    transform: "rotate(45deg)",
                    background: "var(--text)",
                    border: "1px solid var(--ink-0)",
                  }}
                />
              )}
            </div>
          </div>
        );
      })}
      <div className="legend xs" style={{ marginTop: 4 }}>
        <span><i style={{ background: "var(--violet)" }} />Current frontier (μ)</span>
        <span><i style={{ background: "rgba(238,234,243,0.78)" }} />Model spread (±σ)</span>
        <span>◆ Demonstrated ceiling</span>
      </div>
    </div>
  );
}

/**
 * Stamina Density–Duration Curve D(L) across 5s .. 240s windows on a log-duration axis.
 */
export function StaminaCurveChart({ curve, height = 180 }: { curve: StaminaCurveView; height?: number }) {
  const [ref, w] = useWidth(460);
  const valid = curve.points.filter((p) => p.sustained_nps > 0);
  if (valid.length < 2) {
    return (
      <div ref={ref} className="faint small" style={{ height, display: "grid", placeItems: "center" }}>
        Play a few full songs of varying lengths to map your stamina curve.
      </div>
    );
  }

  const pad = { l: 40, r: 16, t: 14, b: 28 };
  const plotW = Math.max(120, w - pad.l - pad.r);
  const plotH = Math.max(80, height - pad.t - pad.b);

  const lnMin = Math.log(5);
  const lnMax = Math.log(240);
  const maxY = Math.max(6, ...valid.map((p) => p.sustained_nps)) * 1.15;

  const sx = (sec: number) => pad.l + ((Math.log(Math.max(5, sec)) - lnMin) / (lnMax - lnMin)) * plotW;
  const sy = (nps: number) => pad.t + (1 - Math.max(0, Math.min(maxY, nps)) / maxY) * plotH;

  const fitPts = [5, 10, 15, 30, 60, 120, 240]
    .map((sec) => {
      const y = Math.max(0.5, curve.burst_nps * Math.pow(sec / 5, -curve.decay_slope_k));
      return `${sx(sec)},${sy(y)}`;
    })
    .join(" ");

  return (
    <div ref={ref}>
      <svg className="chart" width={w} height={height}>
        <g className="axis">
          {[0, maxY / 2, maxY].map((v, i) => (
            <g key={i}>
              <line x1={pad.l} x2={w - pad.r} y1={sy(v)} y2={sy(v)} />
              <text x={pad.l - 6} y={sy(v) + 3.5} textAnchor="end">{v.toFixed(0)}</text>
            </g>
          ))}
          {[5, 15, 30, 60, 120, 240].map((sec) => (
            <text key={sec} x={sx(sec)} y={height - 6} textAnchor="middle">
              {sec >= 60 ? `${sec / 60}m` : `${sec}s`}
            </text>
          ))}
        </g>

        <polyline points={fitPts} fill="none" stroke="var(--pink)" strokeWidth={1.6} strokeDasharray="4 3" opacity={0.8} />
        <polyline
          points={valid.map((p) => `${sx(p.window_secs)},${sy(p.sustained_nps)}`).join(" ")}
          fill="none"
          stroke="var(--violet)"
          strokeWidth={2}
        />
        {valid.map((p) => (
          <g key={p.window_secs}>
            <circle cx={sx(p.window_secs)} cy={sy(p.sustained_nps)} r={4} fill="var(--violet)" stroke="var(--ink-1)" strokeWidth={1.5}>
              <title>{`${p.window_secs}s window: ${p.sustained_nps.toFixed(1)} nps sustained (${p.n_supporting} plays)`}</title>
            </circle>
            <text x={sx(p.window_secs)} y={sy(p.sustained_nps) - 8} textAnchor="middle" fill="var(--text)" fontSize="10" fontFamily="var(--mono)">
              {p.sustained_nps.toFixed(1)}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}

/**
 * Continuous Spread (MAD ms) vs Density (NPS) curve replacing hardcoded NPS bands.
 */
export function SpreadDensityChart({ curve, height = 180 }: { curve: SpreadCurveView; height?: number }) {
  const [ref, w] = useWidth(460);
  if (curve.points.length < 2) {
    return (
      <div ref={ref} className="faint small" style={{ height, display: "grid", placeItems: "center" }}>
        Not enough plays across densities to fit a continuous spread curve yet.
      </div>
    );
  }

  const pad = { l: 40, r: 16, t: 14, b: 28 };
  const plotW = Math.max(120, w - pad.l - pad.r);
  const plotH = Math.max(80, height - pad.t - pad.b);

  const minX = Math.max(0, Math.min(...curve.points.map((p) => p.nps)) * 0.85);
  const maxX = Math.max(minX + 2, Math.max(...curve.points.map((p) => p.nps)) * 1.08);
  const maxY = Math.max(25, ...curve.points.map((p) => p.mad_ms)) * 1.12;

  const sx = (nps: number) => pad.l + ((nps - minX) / (maxX - minX)) * plotW;
  const sy = (mad: number) => pad.t + (1 - Math.min(maxY, mad) / maxY) * plotH;

  const hasFit = typeof curve.coeff_a === "number" && Number.isFinite(curve.coeff_a) && curve.coeff_a > 0;
  const curvePts = hasFit
    ? Array.from({ length: 20 }, (_, i) => {
        const x = minX + ((maxX - minX) * i) / 19;
        const y = (curve.coeff_a as number) * Math.pow(Math.max(0.5, x), curve.exp_b);
        return `${sx(x)},${sy(y)}`;
      }).join(" ")
    : "";

  return (
    <div ref={ref}>
      <svg className="chart" width={w} height={height}>
        <g className="axis">
          {[0, Math.round(maxY / 2), Math.round(maxY)].map((v) => (
            <g key={v}>
              <line x1={pad.l} x2={w - pad.r} y1={sy(v)} y2={sy(v)} />
              <text x={pad.l - 6} y={sy(v) + 3.5} textAnchor="end">{v}ms</text>
            </g>
          ))}
          {[minX, (minX + maxX) / 2, maxX].map((v, i) => (
            <text key={i} x={sx(v)} y={height - 6} textAnchor="middle">{v.toFixed(1)} nps</text>
          ))}
        </g>

        {20 < maxY && (
          <line x1={pad.l} x2={w - pad.r} y1={sy(20)} y2={sy(20)} stroke="var(--green)" strokeDasharray="3 3" opacity={0.45} />
        )}
        {hasFit && <polyline points={curvePts} fill="none" stroke="var(--pink)" strokeWidth={1.8} opacity={0.85} />}
        {curve.points.map((p, i) => (
          <circle key={i} cx={sx(p.nps)} cy={sy(p.mad_ms)} r={3.5} fill="var(--violet)" opacity={0.8}>
            <title>{`${p.nps.toFixed(1)} nps → ${p.mad_ms.toFixed(1)} ms spread`}</title>
          </circle>
        ))}
      </svg>
    </div>
  );
}
