// Honest Model Calibration & Proof component: shows whether RhythmSync's predictions
// actually beat simpler baselines on the player's own replays out-of-sample.
import type { ArchetypeCalibration, LivePredictionSummary, MetricCalibration, SubsetAuditSummary, SurvivalCalibration } from "../lib/api";
import { CalibrationProofChart, type PredictionAuditPointView } from "./SkillProfileCharts";

export interface CalibrationReportView {
  n_evaluated: number;
  mae_pp: number | null;
  rmse_pp: number | null;
  signed_bias_pp: number | null;
  brier_score: number | null;
  interval_80_coverage: number | null;
  winkler_80_pp?: number | null;
  crps_pp?: number | null;
  baseline_mean_mae_pp: number | null;
  baseline_mean_winkler_pp?: number | null;
  baseline_diff_mae_pp?: number | null;
  skill_vs_naive_gain_pp: number;
  beats_naive: boolean;
  beats_game_diff: boolean;
  weight_skill: number;
  weight_game_diff: number;
  weight_mean: number;
  learned_rate_exponent: number;
  learned_acc_slope: number;
  residual_sd_pp: number;
  skill_only_mae_pp?: number | null;
  mae_trend_pp?: number | null;
  survival?: SurvivalCalibration;
  metrics?: MetricCalibration[];
  unfamiliar_audit?: SubsetAuditSummary;
  familiar_audit?: SubsetAuditSummary;
  by_archetype?: ArchetypeCalibration[];
  status: "insufficient_data" | "learning" | "calibrated" | "uncertain";
  verdict: string;
  recent_points: PredictionAuditPointView[];
}

const STATUS_LABEL: Record<CalibrationReportView["status"], string> = {
  calibrated: "Calibrated & verified",
  learning: "Learning your profile",
  uncertain: "Uncertain — widening zones",
  insufficient_data: "Gathering baseline plays",
};

const fin = (v: number | null | undefined): v is number => typeof v === "number" && Number.isFinite(v);
const percent = (value: number | null) => fin(value) ? `${Math.round(value * 100)}%` : "—";

function PairedGain({ value, lower, count, unit }: {
  value?: number | null;
  lower?: number | null;
  count?: number;
  unit: string;
}) {
  if (!fin(value)) return <>—</>;
  const support = !fin(lower) ? "Too few pairs for an interval" : lower > 0 ? "Positive gain supported" : "Positive gain uncertain";
  return (
    <>
      <span className="mono">{value >= 0 ? "+" : ""}{value.toFixed(unit === "Brier" ? 3 : 2)} {unit}</span>
      <div className="faint xs" title={fin(lower) ? `95% block-bootstrap lower bound ${lower.toFixed(3)}` : undefined}>
        {count ?? 0} pairs · {support}
      </div>
    </>
  );
}

export function CalibrationProofCard({
  report,
  liveSummary,
  compact = false,
  onOpenPlay,
}: {
  report: CalibrationReportView;
  liveSummary?: LivePredictionSummary | null;
  compact?: boolean;
  onOpenPlay?: (playId: number) => void;
}) {
  const covPct = fin(report.interval_80_coverage) ? Math.round(report.interval_80_coverage * 100) : null;
  const wSkill = Math.round(report.weight_skill * 100);
  const wDiff = Math.round(report.weight_game_diff * 100);
  const wMean = Math.max(0, 100 - wSkill - wDiff);
  const pairedMetrics = report.metrics?.filter((m) => fin(m.paired_naive_gain) || fin(m.paired_diff_gain)) ?? [];
  const survival = report.survival;
  const hasSurvivalPairs = fin(survival?.paired_base_gain) || fin(survival?.paired_diff_gain);

  return (
    <div className="card">
      <div className="section-head">
        <h3>Prediction proof &amp; self-calibration</h3>
        <span className="grow" />
        <span className={`calib-badge ${report.status}`}>{STATUS_LABEL[report.status]}</span>
      </div>

      <p className="muted small" style={{ margin: "0 0 14px", lineHeight: 1.5 }}>
        {report.verdict}
      </p>

      <div className="stats-row" style={{ marginBottom: 14 }}>
        <div className="stat" title="Walk-forward out-of-sample Mean Absolute Error on cleared plays (predicted before each play, never fitted on future plays)">
          <div className="v">{report.n_evaluated > 0 && fin(report.mae_pp) ? `${report.mae_pp.toFixed(1)} pp` : "—"}</div>
          <div className="l">Out-of-sample MAE</div>
          <div className="ci">
            {report.n_evaluated} cleared plays tested
            {fin(report.mae_trend_pp) ? ` · trend ${report.mae_trend_pp <= 0 ? "" : "+"}${report.mae_trend_pp.toFixed(1)} pp` : ""}
          </div>
        </div>
        <div className="stat" title="Compare against a naive player-average baseline and a raw Quaver difficulty-only baseline on the same cleared plays">
          <div className="v" style={{ color: report.beats_naive ? "var(--green)" : "var(--amber)" }}>
            {report.n_evaluated > 0 && fin(report.skill_vs_naive_gain_pp) ? `${report.skill_vs_naive_gain_pp >= 0 ? "+" : ""}${report.skill_vs_naive_gain_pp.toFixed(1)} pp` : "—"}
          </div>
          <div className="l">Gain vs naive mean</div>
          <div className="ci">
            {fin(report.baseline_mean_mae_pp) ? `naive ${report.baseline_mean_mae_pp.toFixed(1)} pp` : "naive —"}
            {fin(report.baseline_diff_mae_pp) ? ` · diff ${report.baseline_diff_mae_pp.toFixed(1)} pp` : ""}
          </div>
        </div>
        <div className="stat" title="Adaptive forecast ranges targeting ~80% historical coverage on cleared plays, scored with the Winkler Interval Score (penalises overly wide intervals)">
          <div className="v" style={{ color: covPct != null && covPct >= 70 && covPct <= 90 ? "var(--green)" : "var(--amber)" }}>
            {covPct != null ? `${covPct}%` : "—"}
          </div>
          <div className="l">80% range hit-rate</div>
          <div className="ci">
            {fin(report.winkler_80_pp) ? `Winkler ${report.winkler_80_pp.toFixed(1)}` : `Brier ${fin(report.brier_score) ? report.brier_score.toFixed(3) : "—"}`}
            {fin(report.crps_pp) ? ` · CRPS ${report.crps_pp.toFixed(2)}` : ""}
          </div>
        </div>
        <div className="stat" title="Self-correcting ensemble blend learned purely from past out-of-sample errors">
          <div className="v" style={{ fontSize: 16 }}>
            {wSkill}/{wDiff}/{wMean}%
          </div>
          <div className="l">Skill / Diff / Mean blend</div>
          <div className="ci">
            {report.survival && report.survival.n_evaluated >= 5 && fin(report.survival.brier_score)
              ? `clear Brier ${report.survival.brier_score.toFixed(3)}`
              : `rate exp ${report.learned_rate_exponent.toFixed(2)}`}
          </div>
        </div>
      </div>

      {!compact && (
        <CalibrationProofChart
          points={report.recent_points}
          maePp={fin(report.mae_pp) ? report.mae_pp : 2.5}
          height={215}
          onOpenPlay={onOpenPlay}
        />
      )}

      {!compact && (report.metrics?.length || report.by_archetype?.length || report.unfamiliar_audit || survival) && (
        <details className="adv-drawer" style={{ marginTop: 12 }}>
          <summary className="small muted" style={{ cursor: "pointer" }}>
            Detailed 5-metric &amp; archetype audit
          </summary>
          <div style={{ marginTop: 10 }} className="stack">
            {report.unfamiliar_audit && report.unfamiliar_audit.n_evaluated > 0 && (
              <div className="faint xs">
                <b>Unfamiliar (first-time) plays ({report.unfamiliar_audit.n_evaluated}):</b>{" "}
                MAE <span className="mono">{fin(report.unfamiliar_audit.mae_pp) ? `${report.unfamiliar_audit.mae_pp.toFixed(1)} pp` : "—"}</span>
                {" · "}Winkler <span className="mono">{fin(report.unfamiliar_audit.winkler_80) ? report.unfamiliar_audit.winkler_80.toFixed(1) : "—"}</span>
                {" · "}80% hit <span className="mono">{fin(report.unfamiliar_audit.coverage_80) ? `${Math.round(report.unfamiliar_audit.coverage_80 * 100)}%` : "—"}</span>
                {report.familiar_audit && report.familiar_audit.n_evaluated > 0 && fin(report.familiar_audit.mae_pp) && (
                  <> · Repeated ({report.familiar_audit.n_evaluated}): MAE <span className="mono">{report.familiar_audit.mae_pp.toFixed(1)} pp</span></>
                )}
              </div>
            )}
            {(pairedMetrics.length > 0 || (survival && hasSurvivalPairs)) && (
              <div className="table-scroll">
                <b className="small">Gain on matched plays</b>
                <p className="faint xs">Positive values mean lower prediction error. Support uses the 95% block-bootstrap lower bound.</p>
                <table className="table">
                  <thead><tr><th>Metric</th><th>Vs simple baseline</th><th>Vs difficulty</th></tr></thead>
                  <tbody>
                    {pairedMetrics.map((m) => (
                      <tr key={m.key}>
                        <td>{m.label}</td>
                        <td><PairedGain value={m.paired_naive_gain} lower={m.paired_naive_ci_lo} count={m.paired_naive_n} unit={m.unit} /></td>
                        <td><PairedGain value={m.paired_diff_gain} lower={m.paired_diff_ci_lo} count={m.paired_diff_n} unit={m.unit} /></td>
                      </tr>
                    ))}
                    {survival && hasSurvivalPairs && (
                      <tr>
                        <td>Clear chance</td>
                        <td><PairedGain value={survival.paired_base_gain} lower={survival.paired_base_ci_lo} count={survival.paired_base_n} unit="Brier" /></td>
                        <td><PairedGain value={survival.paired_diff_gain} lower={survival.paired_diff_ci_lo} count={survival.paired_diff_n} unit="Brier" /></td>
                      </tr>
                    )}
                  </tbody>
                </table>
              </div>
            )}
            {survival && survival.n_evaluated > 0 && !!survival.calibration_bins?.length && (
              <div className="table-scroll">
                <b className="small">Clear-chance reliability</b>
                {fin(survival.reliability) && fin(survival.resolution) && fin(survival.uncertainty) && (
                  <div className="faint xs mono" title="Murphy decomposition of the binned Brier score: reliability − resolution + uncertainty">
                    REL {survival.reliability.toFixed(3)} · RES {survival.resolution.toFixed(3)} · UNC {survival.uncertainty.toFixed(3)}
                  </div>
                )}
                <table className="table">
                  <thead><tr><th>Clear chance</th><th className="r">Plays</th><th className="r">Predicted</th><th className="r">Observed</th></tr></thead>
                  <tbody>
                    {survival.calibration_bins.map((bin, i) => (
                      <tr key={bin.lo}>
                        <td>{["Low", "Mid", "High"][i]} <span className="faint xs">{percent(bin.lo)}–{percent(bin.hi)}</span></td>
                        <td className="r mono">{bin.n}</td>
                        <td className="r mono">{percent(bin.mean_probability)}</td>
                        <td className="r mono">{percent(bin.clear_rate)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {report.metrics && report.metrics.length > 0 && (
              <div className="table-scroll"><table className="table">
                <thead>
                  <tr>
                    <th>Metric</th><th className="r">n</th><th className="r">MAE</th><th className="r">Naive MAE</th>
                    <th className="r">80% hit</th><th className="r">Winkler</th>
                  </tr>
                </thead>
                <tbody>
                  {report.metrics.map((m) => (
                    <tr key={m.key}>
                      <td>{m.label}</td>
                      <td className="r mono">{m.n_evaluated}</td>
                      <td className="r mono">{fin(m.mae) ? `${m.mae.toFixed(1)} ${m.unit}` : "—"}</td>
                      <td className="r mono faint">{fin(m.baseline_mean_mae) ? `${m.baseline_mean_mae.toFixed(1)} ${m.unit}` : "—"}</td>
                      <td className="r mono">{fin(m.coverage_80) ? `${Math.round(m.coverage_80 * 100)}%` : "—"}</td>
                      <td className="r mono">{fin(m.winkler_80) ? m.winkler_80.toFixed(1) : "—"}</td>
                    </tr>
                  ))}
                  {report.survival && report.survival.n_evaluated > 0 && (
                    <tr>
                      <td>Clear / survival</td>
                      <td className="r mono">{report.survival.n_evaluated}</td>
                      <td className="r mono">Brier {fin(report.survival.brier_score) ? report.survival.brier_score.toFixed(3) : "—"}</td>
                      <td className="r mono faint">Base {fin(report.survival.baseline_rate_brier) ? report.survival.baseline_rate_brier.toFixed(3) : "—"}</td>
                      <td className="r mono">{fin(report.survival.clear_rate) ? `${Math.round(report.survival.clear_rate * 100)}% clr` : "—"}</td>
                      <td className="r mono">LL {fin(report.survival.log_loss) ? report.survival.log_loss.toFixed(2) : "—"}</td>
                    </tr>
                  )}
                </tbody>
              </table></div>
            )}
            {report.by_archetype && report.by_archetype.length > 0 && (
              <div className="table-scroll"><table className="table">
                <thead>
                  <tr>
                    <th>Archetype</th><th className="r">n</th><th className="r">MAE</th><th className="r">Bias</th>
                    <th className="r">80% hit</th><th className="r">Clear rate</th>
                  </tr>
                </thead>
                <tbody>
                  {report.by_archetype.map((a) => (
                    <tr key={a.skill}>
                      <td>{a.label}</td>
                      <td className="r mono">{a.n_evaluated}</td>
                      <td className="r mono">{fin(a.mae_pp) ? `${a.mae_pp.toFixed(1)} pp` : "—"}</td>
                      <td className="r mono">{fin(a.signed_bias_pp) ? `${a.signed_bias_pp >= 0 ? "+" : ""}${a.signed_bias_pp.toFixed(1)} pp` : "—"}</td>
                      <td className="r mono">{fin(a.coverage_80) ? `${Math.round(a.coverage_80 * 100)}%` : "—"}</td>
                      <td className="r mono">{fin(a.clear_rate) ? `${Math.round(a.clear_rate * 100)}%` : "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table></div>
            )}
          </div>
        </details>
      )}

      {liveSummary && (liveSummary.n_resolved > 0 || liveSummary.n_pending > 0) && (
        <div className="callout info small" style={{ marginTop: 12 }}>
          <b>Immutable prospective audit:</b>{" "}
          {liveSummary.n_resolved > 0 ? (
            <>
              Matched <span className="mono">{liveSummary.n_resolved}</span> played recommendation{liveSummary.n_resolved === 1 ? "" : "s"}
              {liveSummary.n_unfamiliar_resolved != null && liveSummary.n_unfamiliar_resolved > 0 && <> ({liveSummary.n_unfamiliar_resolved} unfamiliar)</>}
              {liveSummary.mae_pp != null && <> · MAE <span className="mono">{liveSummary.mae_pp.toFixed(1)} pp</span></>}
              {liveSummary.winkler_80_pp != null && <> · Winkler <span className="mono">{liveSummary.winkler_80_pp.toFixed(1)}</span></>}
              {liveSummary.coverage_80 != null && <> · 80% hit <span className="mono">{Math.round(liveSummary.coverage_80 * 100)}%</span></>}
              {liveSummary.n_pending > 0 && <> · {liveSummary.n_pending} open awaiting replays</>}
            </>
          ) : (
            <>{liveSummary.n_pending} immutable predictions recorded — play any recommended song in Quaver to verify live accuracy.</>
          )}
          {liveSummary.version_note && <div className="faint xs">{liveSummary.version_note}</div>}
        </div>
      )}

      <div className="faint xs" style={{ marginTop: 10, lineHeight: 1.45 }}>
        Every point is scored <b>before</b> the model sees that play (prequential walk-forward validation). If complex chart features fail to beat simpler baselines, ensemble weights automatically shrink back toward the better-calibrated predictor.
      </div>
    </div>
  );
}
