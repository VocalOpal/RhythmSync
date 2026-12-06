import { useMemo, useState } from "react";
import { DotTrend, SESSION_METRICS, SITTING_METRICS, SessionChart, SittingChart, type SessionMetric, type SittingMetric } from "../charts/charts";
import { CalibrationProofCard } from "../components/CalibrationProofCard";
import { QuaverSettingPrompt, type PendingSettingConflict } from "../components/QuaverSettingPrompt";
import { SkillFrontierBars, SpreadDensityChart, StaminaCurveChart } from "../components/SkillProfileCharts";
import {
  CiTrack,
  Cover,
  Empty,
  ErrorNote,
  KindTag,
  Loading,
  SignedTimingGauge,
  SubNav,
  TelemetryStrip,
  VerdictBadge,
  useLoad,
  useNav,
  type ProgressView,
} from "../components/ui";
import { api, type ChartProgress, type DimensionTrend, type GrowthComparison, type LatestSitting, type Milestone } from "../lib/api";
import { fmtCi, fmtDate, fmtDateTime, fmtMs, fmtNum } from "../lib/format";

const WINDOWS = [5, 10, 20];

function fmtValue(c: GrowthComparison, v: number | null): string {
  if (v == null) return "—";
  if (c.key === "accuracy") return `${v.toFixed(1)}%`;
  if (c.key === "completed") return `${v.toFixed(0)}%`;
  if (c.key === "spread") return `${v.toFixed(1)} ms`;
  return `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(0)} ms`;
}

function deltaText(c: GrowthComparison): string {
  if (c.then == null || c.now == null) return "—";
  const d = c.now - c.then;
  if (c.key === "accuracy") return `${d >= 0 ? "+" : "−"}${Math.abs(d).toFixed(1)} pp`;
  if (c.key === "completed") return `${d >= 0 ? "+" : "−"}${Math.abs(d).toFixed(0)} pp`;
  if (c.key === "spread") return `${d <= 0 ? "−" : "+"}${Math.abs(d).toFixed(1)} ms`;
  const closer = Math.abs(c.now) < Math.abs(c.then);
  const diff = Math.abs(Math.abs(c.now) - Math.abs(c.then));
  return `${closer ? "−" : "+"}${diff.toFixed(0)} ms from 0`;
}

const rangeText = (r: [number, number] | null) =>
  r ? (fmtDate(r[0]) === fmtDate(r[1]) ? fmtDate(r[0]) : `${fmtDate(r[0])} – ${fmtDate(r[1])}`) : "";

export function Progress() {
  const nav = useNav();
  const view = nav.views.progress;
  const setView = (v: ProgressView) => nav.setView("progress", v);

  const [win, setWin] = useState(10);
  const [keyCount, setKeyCount] = useState<number | undefined>(undefined);
  const defaultMetric = (SESSION_METRICS.some((m) => m.k === nav.settings.progress_dimension)
    ? nav.settings.progress_dimension
    : "accuracy") as SessionMetric;
  const [metric, setMetric] = useState<SessionMetric>(defaultMetric);
  const [chartSearch, setChartSearch] = useState("");
  const [skillPane, setSkillPane] = useState<"frontier" | "curves" | "learning" | "dimensions">("frontier");
  const [expandedRow, setExpandedRow] = useState<string | null>(null);

  const growthLoad = useLoad(() => api.getGrowth(win, keyCount), [nav.version, win, keyCount]);
  const needCoach = view === "skills" || view === "validation";
  const coachLoad = useLoad(
    () => (needCoach ? api.getTrainingCoach({ key_count: keyCount, read_only: true }).catch(() => null) : Promise.resolve(null)),
    [nav.version, keyCount, needCoach],
  );
  const needProfile = view === "skills" && skillPane === "dimensions";
  const profileLoad = useLoad(
    () => (needProfile ? api.getProfile() : Promise.resolve(null)),
    [nav.version, needProfile],
  );

  const g = growthLoad.data;
  const filteredCharts = useMemo(() => {
    if (!g) return [];
    const q = chartSearch.trim().toLowerCase();
    if (!q) return g.charts;
    return g.charts.filter((c) => c.label.toLowerCase().includes(q));
  }, [g, chartSearch]);

  if (growthLoad.error) return <div className="page-inner"><ErrorNote error={growthLoad.error} /></div>;
  if (!g) return <Loading />;

  const subItems: { id: ProgressView; label: string; count?: number | null }[] = [
    { id: "trends", label: "Trends" },
    { id: "sitting", label: "Latest sitting", count: g.latest_sitting?.runs.length ?? null },
    { id: "charts", label: "Chart comparisons", count: g.charts.length || null },
    { id: "skills", label: "Skill profile" },
    { id: "validation", label: "Model validation" },
  ];

  if (g.total_plays === 0) {
    return (
      <div className="page-inner">
        <div className="page-header">
          <div className="page-header-copy">
            <h1 className="page-title">Progress</h1>
            <p className="page-sub">Track verified improvement across sessions, repeated charts, and skillsets.</p>
          </div>
        </div>
        <div className="card">
          <Empty title="No validated plays yet">Sync your Quaver folder to measure real timing and accuracy changes over time.</Empty>
        </div>
      </div>
    );
  }

  const better = g.comparisons.filter((c) => c.verdict === "better");
  const worse = g.comparisons.filter((c) => c.verdict === "worse");
  const dThen = g.difficulty_then;
  const dNow = g.difficulty_now;
  const harder = dThen != null && dNow != null && dNow - dThen >= 0.3;
  const easier = dThen != null && dNow != null && dThen - dNow >= 0.3;
  const headline =
    better.length && !worse.length
      ? easier
        ? better.length === 1
          ? `${better[0].label} improved on easier charts.`
          : "Recent metrics improved on easier charts."
        : better.length === 1
          ? `Improvement in ${better[0].label.toLowerCase()}.`
          : "Clear improvement across metrics."
      : better.length && worse.length
        ? "Mixed changes across metrics."
        : worse.length
          ? "Recent metrics slipped."
          : g.comparisons.every((c) => c.verdict === "not_enough")
            ? "Play a few more charts to compare."
            : "No statistically clear change yet.";
  const metricInfo = SESSION_METRICS.find((m) => m.k === metric)!;
  const coach = coachLoad.data;
  // 4K and 7K are separate skills, so every Progress view shows one key mode at a time.
  const keyModes = needCoach ? coach?.available_key_counts ?? [] : [...(g?.key_counts ?? [])].sort((a, b) => a - b);
  const shownKeyCount = needCoach ? coach?.key_count : g?.key_count;
  const drift = coach?.progression?.drift_monitor;

  return (
    <div className="page-inner">
      <div className="page-header">
        <div className="page-header-copy">
          <h1 className="page-title">Progress</h1>
          <p className="page-sub">
            {g.total_plays.toLocaleString()} validated plays across {g.sessions.length} sitting{g.sessions.length === 1 ? "" : "s"}.
            {view === "trends" && ` Comparing first ${g.window} (${rangeText(g.then_range)}) vs latest ${g.window} (${rangeText(g.now_range)}).`}
          </p>
        </div>
        <div className="page-header-actions">
          {view === "trends" && (
            <div className="seg" role="group" aria-label="Comparison window size">
              {WINDOWS.map((w) => (
                <button key={w} type="button" className={win === w ? "on" : ""} onClick={() => setWin(w)}>
                  {w} plays
                </button>
              ))}
            </div>
          )}
          {keyModes.length > 1 && (
            <div className="seg" role="group" aria-label="Key mode">
              {keyModes.map((kc) => (
                <button key={kc} type="button" className={shownKeyCount === kc ? "on" : ""} onClick={() => setKeyCount(kc)}>
                  {kc}K
                </button>
              ))}
            </div>
          )}
        </div>
      </div>

      <SubNav items={subItems} active={view} onSelect={setView} label="Progress views" />

      {/* ============================================================
          SUB-VIEW 1: TRENDS (Unified Comparison Table + Session Chart)
          ============================================================ */}
      {view === "trends" && (
        <div className="stack" style={{ gap: 20 }}>
          <section className="band">
            <div className="row wrap" style={{ justifyContent: "space-between", alignItems: "baseline", gap: 16, marginBottom: 14 }}>
              <div>
                <h2 style={{ margin: 0, fontSize: 20, fontWeight: 600, letterSpacing: "-0.02em" }}>{headline}</h2>
                <div className="faint xs" style={{ marginTop: 4 }}>
                  Verdicts require a 95% confidence interval excluding zero. Click any metric row for the statistical note.
                </div>
              </div>
              {dThen != null && dNow != null && (
                <div className="meta-line">
                  <span className="faint">Chart difficulty (Quaver)</span>
                  <span className="mono">{dThen.toFixed(1)} → {dNow.toFixed(1)}</span>
                  <span style={{ color: harder ? "var(--pink)" : "var(--text-3)" }}>
                    {harder ? "(harder now)" : easier ? "(easier now)" : "(similar)"}
                  </span>
                </div>
              )}
            </div>

            <div className="table-scroll">
              <table className="table metric-table">
                <thead>
                  <tr>
                    <th>Metric</th>
                    <th className="r">First {g.window}</th>
                    <th className="r">Latest {g.window}</th>
                    <th>Direction / Scale</th>
                    <th className="r">Change</th>
                    <th>Verdict</th>
                  </tr>
                </thead>
                <tbody>
                  {g.comparisons.map((c) => {
                    const isOpen = expandedRow === c.key;
                    return (
                      <tr
                        key={c.key}
                        className="click"
                        onClick={() => setExpandedRow((cur) => (cur === c.key ? null : c.key))}
                        title={c.sentence}
                      >
                        <td>
                          <div style={{ fontWeight: 550 }}>{c.label}</div>
                          {isOpen && <div className="muted xs" style={{ marginTop: 4, maxWidth: 420 }}>{c.sentence}</div>}
                        </td>
                        <td className="r mono faint">{fmtValue(c, c.then)}</td>
                        <td className="r mono" style={{ fontWeight: 600 }}>{fmtValue(c, c.now)}</td>
                        <td>
                          {c.key === "bias" ? (
                            <SignedTimingGauge value={c.now} span={35} width={120} showReadout={false} />
                          ) : (
                            <span className="faint xs">
                              {c.better_when === "higher" ? "higher is better" : "lower is better"}
                            </span>
                          )}
                        </td>
                        <td className="r mono">{deltaText(c)}</td>
                        <td><VerdictBadge verdict={c.verdict} /></td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          </section>

          <section className="band">
            <div className="section-head">
              <h2>Session by session</h2>
              <span className="grow" />
              <div className="seg" role="group" aria-label="Session chart metric">
                {SESSION_METRICS.map((m) => (
                  <button key={m.k} type="button" className={metric === m.k ? "on" : ""} onClick={() => setMetric(m.k)}>
                    {m.label}
                  </button>
                ))}
              </div>
            </div>
            <SessionChart
              sessions={g.sessions}
              metric={metric}
              onOpen={(s) => {
                const found = g.sessions.find((x) => x.start_ms === s.start_ms);
                if (found) nav.go("session", found.best_play_id, "review");
              }}
            />
            <div className="faint xs" style={{ marginTop: 6 }}>
              One dot per sitting (plays &lt; 90 min apart; larger dot = more plays). {metricInfo.hint[0].toUpperCase() + metricInfo.hint.slice(1)}. Click any dot to open that session's best play.
            </div>
          </section>

          <div className="grid progress-summary-grid">
            <section className="band">
              <div className="section-head"><h3>Milestones</h3></div>
              {g.milestones.length === 0 ? (
                <div className="muted small">Personal bests, first clears, and new grades appear here.</div>
              ) : (
                <div className="clean-list">{g.milestones.slice(0, 10).map((m, i) => <MilestoneRow key={i} m={m} />)}</div>
              )}
            </section>
            <section className="band">
              <div className="section-head"><h3>Recent sittings</h3></div>
              <div className="table-scroll">
                <table className="table">
                  <thead><tr><th>Date</th><th className="r">Plays</th><th className="r">Finished</th><th className="r">Accuracy</th><th className="r">Spread</th></tr></thead>
                  <tbody>
                    {[...g.sessions].reverse().slice(0, 10).map((s) => (
                      <tr key={s.start_ms} className="click" onClick={() => nav.go("session", s.best_play_id, "review")}>
                        <td className="small">
                          {fmtDate(s.start_ms)}
                          {s.gap_days != null && s.gap_days >= 14 && (
                            <span className="faint xs" style={{ marginLeft: 8 }}>after {Math.round(s.gap_days)}d break</span>
                          )}
                        </td>
                        <td className="r mono">{s.plays}</td>
                        <td className="r mono">{s.completed}</td>
                        <td className="r mono">{s.accuracy_median.toFixed(1)}%</td>
                        <td className="r mono">{s.spread_median != null ? `${s.spread_median.toFixed(1)} ms` : "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </section>
          </div>
        </div>
      )}

      {/* ============================================================
          SUB-VIEW 2: LATEST SITTING
          ============================================================ */}
      {view === "sitting" && (
        g.latest_sitting ? (
          <LatestSittingCard sitting={g.latest_sitting} />
        ) : (
          <div className="band">
            <Empty title="No sitting recorded yet" compact>Import a recent Quaver play session to inspect run-by-run progression.</Empty>
          </div>
        )
      )}

      {/* ============================================================
          SUB-VIEW 3: CHART COMPARISONS (Same chart, then vs now)
          ============================================================ */}
      {view === "charts" && (
        <section className="band">
          <div className="section-head">
            <div>
              <h2>Same chart, then vs now</h2>
              <p className="muted xs" style={{ margin: "3px 0 0" }}>
                Beat your first attempt on <b>{g.charts_improved} of {g.charts.length}</b> replayed charts
                {g.charts_median_change != null && (
                  <> (median change <span className="mono" style={{ color: g.charts_median_change >= 0 ? "var(--green)" : "var(--red)" }}>
                    {g.charts_median_change >= 0 ? "+" : ""}{g.charts_median_change.toFixed(1)} pp
                  </span>)</>
                )}. Same notes, same difficulty.
              </p>
            </div>
            <span className="grow" />
            <input
              className="input"
              style={{ width: 220 }}
              placeholder="Filter replayed charts…"
              value={chartSearch}
              onChange={(e) => setChartSearch(e.target.value)}
            />
          </div>
          {g.charts.length === 0 ? (
            <div className="muted small">Replay a chart you've played before and it will appear here.</div>
          ) : (
            <div className="chart-rows">
              <div className="chart-row head faint xs">
                <span /><span>Chart</span><span>Attempts (hollow = fail/quit)</span><span className="r">First</span><span className="r">Latest</span><span className="r">Best</span><span className="r">Change</span>
              </div>
              {filteredCharts.map((c) => <ChartRow key={`${c.chart_id}-${c.rate}`} c={c} />)}
              {filteredCharts.length === 0 && <div className="faint small" style={{ padding: 16 }}>No replayed charts match "{chartSearch}".</div>}
            </div>
          )}
        </section>
      )}

      {/* ============================================================
          SUB-VIEW 4: SKILL PROFILE (Frontier, Curves, Learning, Dimensions)
          ============================================================ */}
      {view === "skills" && (
        coachLoad.loading && !coach ? <Loading /> :
        !coach || coach.model.n_plays === 0 ? (
          <div className="band">
            <Empty title="Not enough plays for a skill profile" compact>Sync more validated plays to estimate your continuous 8-skillset frontier.</Empty>
          </div>
        ) : (
          <div className="stack" style={{ gap: 18 }}>
            <section className="band">
              <TelemetryStrip
                items={[
                  { label: "Current frontier", value: `${coach.model.overall_frontier_nps.toFixed(1)} nps`, sub: `${coach.key_count}K · target ${coach.model.target_acc.toFixed(1)}%` },
                  { label: "Demonstrated ceiling", value: `${coach.model.overall_ceiling_nps.toFixed(1)} nps`, sub: `${coach.model.n_plays} modelled plays` },
                  {
                    label: "Hand balance",
                    value: coach.model.hand_profile.weaker_hand
                      ? `${coach.model.hand_profile.weaker_hand} +${(coach.model.hand_profile.hand_gap_ms ?? 0).toFixed(1)} ms`
                      : "Balanced",
                    sub: coach.model.is_rusty ? `${Math.round(coach.model.rust_days)}d break · wider uncertainty` : "Split-hand spread comparison",
                  },
                  {
                    label: "Stamina steady",
                    value: coach.model.stamina.comfortable_length_s > 0 ? `~${Math.round(coach.model.stamina.comfortable_length_s)}s` : "Building",
                    sub: `Burst ${coach.model.stamina.burst_nps.toFixed(1)} nps · k=${coach.model.stamina.decay_slope_k.toFixed(2)}`,
                  },
                ]}
              />
            </section>

            <div className="seg" role="tablist" aria-label="Skill profile sections" style={{ alignSelf: "flex-start" }}>
              <button type="button" role="tab" aria-selected={skillPane === "frontier"} className={skillPane === "frontier" ? "on" : ""} onClick={() => setSkillPane("frontier")}>
                8-skillset frontier
              </button>
              <button type="button" role="tab" aria-selected={skillPane === "curves"} className={skillPane === "curves" ? "on" : ""} onClick={() => setSkillPane("curves")}>
                Stamina &amp; spread
              </button>
              <button type="button" role="tab" aria-selected={skillPane === "learning"} className={skillPane === "learning" ? "on" : ""} onClick={() => setSkillPane("learning")}>
                Learning &amp; drift
              </button>
              <button type="button" role="tab" aria-selected={skillPane === "dimensions"} className={skillPane === "dimensions" ? "on" : ""} onClick={() => setSkillPane("dimensions")}>
                Detailed measures
              </button>
            </div>

            {skillPane === "frontier" && (
              <section className="band">
                <div className="section-head">
                  <h3>8-skillset frontier &amp; ceiling</h3>
                  <span className="grow" />
                  <span className="faint xs mono">Shared NPS axis · target {coach.model.target_acc.toFixed(1)}%</span>
                </div>
                <SkillFrontierBars
                  skills={coach.model.skills}
                  weakestSkill={coach.model.weakest_skill}
                  strongestSkill={coach.model.strongest_skill}
                />
              </section>
            )}

            {skillPane === "curves" && (
              <div className="grid progress-summary-grid">
                <section className="band">
                  <div className="section-head">
                    <h3>Stamina curve (density × duration)</h3>
                    <span className="grow" />
                    <span className="faint xs mono">{coach.model.stamina.n_plays} clean plays</span>
                  </div>
                  <StaminaCurveChart curve={coach.model.stamina} height={190} />
                  <div className="faint xs" style={{ marginTop: 6 }}>
                    Burst {coach.model.stamina.burst_nps.toFixed(1)} nps · decay slope k = {coach.model.stamina.decay_slope_k.toFixed(2)}.
                  </div>
                </section>
                <section className="band">
                  <div className="section-head">
                    <h3>Timing spread vs density</h3>
                    <span className="grow" />
                    <span className="faint xs mono">
                      {coach.model.spread_curve.spread_at_frontier != null ? `${coach.model.spread_curve.spread_at_frontier.toFixed(1)} ms @ frontier` : "continuous fit"}
                    </span>
                  </div>
                  <SpreadDensityChart curve={coach.model.spread_curve} height={190} />
                  <div className="faint xs" style={{ marginTop: 6 }}>
                    Continuous quantile fit
                    {coach.model.spread_curve.nps_at_20ms != null && <> · crosses 20 ms MAD near <span className="mono">{coach.model.spread_curve.nps_at_20ms.toFixed(1)} nps</span></>}.
                  </div>
                </section>
              </div>
            )}

            {skillPane === "learning" && coach.progression && (
              <section className="band">
                <div className="section-head">
                  <h3>How you're learning</h3>
                  <span className="grow" />
                  <KindTag k={coach.progression.transfer.evidence_level} />
                </div>
                <p className="muted small" style={{ margin: "0 0 14px", lineHeight: 1.5 }}>{coach.progression.headline}</p>
                {drift && drift.status !== "insufficient_data" && (
                  <div className="open-section" style={{ paddingTop: 12, paddingBottom: 12 }}>
                    <div className="row wrap" style={{ gap: 8, marginBottom: 4 }}>
                      <b>Unfamiliar chart accuracy</b>
                      <span className="state-tag">
                        {drift.status === "stable" ? "Stable" : drift.status === "upward_drift" ? "Upward drift" : "Downward drift"}
                      </span>
                      <span className="grow" />
                      <KindTag k={drift.evidence_level} />
                    </div>
                    <div className="muted small">{drift.summary}</div>
                  </div>
                )}
                <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))", gap: 14 }}>
                  {coach.progression.insights.filter((ins) => ins.key !== "sitting_drift" || !drift).map((ins) => (
                    <div key={ins.key} className="insight observation">
                      <div className="row" style={{ gap: 6, marginBottom: 4 }}>
                        <b style={{ fontWeight: 550, fontSize: 13.5 }}>{ins.title}</b>
                        <span className="grow" />
                        <KindTag k={ins.evidence_level} />
                      </div>
                      <p>{ins.detail}</p>
                    </div>
                  ))}
                </div>
                {coach.progression.weakness_resolutions.length > 0 && (
                  <div className="open-section" style={{ marginTop: 14 }}>
                    <h3 style={{ margin: "0 0 8px", fontSize: 14 }}>Weakness resolutions</h3>
                    <div className="stack" style={{ gap: 8 }}>
                      {coach.progression.weakness_resolutions.map((wr) => (
                        <div key={wr.skill} className="row wrap" style={{ gap: 8, fontSize: 12.5 }}>
                          <strong>{wr.label}</strong>
                          <span className="state-tag">{wr.status.replace("_", " ")}</span>
                          <KindTag k={wr.evidence_level} />
                          <span className="muted">{wr.detail}</span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </section>
            )}

            {skillPane === "dimensions" && (
              profileLoad.loading && !profileLoad.data ? <Loading /> : (
                <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(420px, 1fr))" }}>
                  {(profileLoad.data?.dimensions ?? []).filter((d) => d.points.length > 0).map((d) => (
                    <DimensionCard key={d.key} d={d} />
                  ))}
                </div>
              )
            )}
          </div>
        )
      )}

      {/* ============================================================
          SUB-VIEW 5: MODEL VALIDATION (Single dedicated owner)
          ============================================================ */}
      {view === "validation" && (
        coachLoad.loading && !coach ? <Loading /> :
        coach ? (
          <CalibrationProofCard
            report={coach.model.calibration}
            liveSummary={coach.live_predictions}
            onOpenPlay={(id) => nav.go("session", id, "review")}
          />
        ) : (
          <div className="band">
            <Empty title="Model validation unavailable" compact>Play a few validated charts to run walk-forward out-of-sample checks.</Empty>
          </div>
        )
      )}
    </div>
  );
}

function ChartRow({ c }: { c: ChartProgress }) {
  const nav = useNav();
  if (c.attempts.length === 0) return null;
  const accs = c.attempts.map((a) => a.accuracy);
  let minA = Infinity, maxA = -Infinity;
  for (const v of accs) { if (v < minA) minA = v; if (v > maxA) maxA = v; }
  const lo = minA - 3, hi = maxA + 3;
  const W = 210, H = 34;
  const x = (i: number) => 6 + (c.attempts.length === 1 ? 0.5 : i / (c.attempts.length - 1)) * (W - 12);
  const y = (v: number) => 4 + (1 - (v - lo) / Math.max(1, hi - lo)) * (H - 8);
  const latest = c.attempts[c.attempts.length - 1];
  return (
    <div className="chart-row click" onClick={() => nav.go("session", latest.play_id, "review")}>
      <Cover play={{ background_path: c.background_path, title: c.label, key_count: null }} size={36} />
      <div style={{ minWidth: 0 }}>
        <div className="ellipsis" style={{ fontWeight: 500 }}>{c.label}</div>
        <div className="faint xs">
          {c.attempts.length} attempts · {fmtDate(c.attempts[0].played_at_ms)} → {fmtDate(latest.played_at_ms)}
          {c.bias_first != null && c.bias_latest != null && <> · bias <span className="mono">{fmtMs(c.bias_first)} → {fmtMs(c.bias_latest)}</span></>}
          {c.spread_first != null && c.spread_latest != null && <> · MAD <span className="mono">{c.spread_first.toFixed(0)} → {c.spread_latest.toFixed(0)} ms</span></>}
        </div>
      </div>
      <svg width={W} height={H}>
        <polyline points={c.attempts.map((a, i) => `${x(i)},${y(a.accuracy)}`).join(" ")} fill="none" stroke="var(--violet)" strokeWidth="1.5" opacity=".7" />
        {c.attempts.map((a, i) => (
          <circle key={i} cx={x(i)} cy={y(a.accuracy)} r={3.4} fill={a.completed ? "var(--violet)" : "var(--ink-1)"} stroke="var(--violet)" strokeWidth="1.5">
            <title>{`${fmtDate(a.played_at_ms)}: ${a.accuracy.toFixed(2)}%${a.completed ? "" : " (failed or quit)"}`}</title>
          </circle>
        ))}
      </svg>
      <span className="r mono faint">{c.first.toFixed(1)}%</span>
      <span className="r mono">{c.latest.toFixed(1)}%</span>
      <span className="r mono">{c.best.toFixed(1)}%</span>
      <span className="r">
        <span className="delta" style={{ color: c.change > 0 ? "var(--green)" : c.change < 0 ? "var(--red)" : "var(--text-3)" }}>
          {c.change > 0 ? "+" : c.change < 0 ? "−" : ""}{Math.abs(c.change).toFixed(1)}
        </span>
      </span>
    </div>
  );
}

const M_ICON: Record<Milestone["kind"], string> = { chart_best: "★", first_clear: "✓", grade: "◆" };

function MilestoneRow({ m }: { m: Milestone }) {
  const nav = useNav();
  return (
    <div className="milestone click" onClick={() => nav.go("session", m.play_id, "review")}>
      <span className={`m-icon ${m.kind}`}>{M_ICON[m.kind]}</span>
      <div style={{ minWidth: 0, flex: 1 }}>
        <div className="ellipsis" style={{ fontWeight: 500 }}>{m.title}</div>
        <div className="faint xs">{m.detail}</div>
      </div>
      <span className="faint xs">{fmtDate(m.played_at_ms)}</span>
    </div>
  );
}

function DimensionCard({ d }: { d: DimensionTrend }) {
  const nav = useNav();
  const pts = d.points.map((p) => ({ x: p.played_at_ms, y: p.value, label: `${p.chart_label} · ${fmtDate(p.played_at_ms)} · n=${p.n}` }));
  return (
    <div className="band">
      <div className="row" style={{ alignItems: "flex-start" }}>
        <div style={{ flex: 1 }}>
          <h3 style={{ margin: 0, fontWeight: 550 }}>{d.label}</h3>
          <div className="faint xs" style={{ marginTop: 3 }}>{d.description} Lower is better.</div>
        </div>
        <KindTag k="measured" />
      </div>
      <TelemetryStrip
        compact
        items={[
          { label: "Earlier median", value: d.earlier_median != null ? `${fmtNum(d.earlier_median)} ${d.unit}` : "—" },
          { label: "Last 30 days", value: d.recent_median != null ? `${fmtNum(d.recent_median)} ${d.unit}` : "—" },
        ]}
      />
      <div style={{ marginTop: 10 }}>
        <DotTrend points={pts} unit={` ${d.unit}`} />
      </div>
      {d.change && (
        <div style={{ marginTop: 8 }}>
          <CiTrack ci={d.change} span={Math.max(5, Math.abs(d.change.lo) * 1.4, Math.abs(d.change.hi) * 1.4)} />
          <div className="faint xs">Change: {fmtCi(d.change, d.unit)}</div>
        </div>
      )}
      <div className="small muted" style={{ marginTop: 8 }}>{d.verdict}</div>
      <button type="button" className="btn ghost small" style={{ marginTop: 6, marginLeft: -10 }} onClick={() => nav.go("session", d.points[d.points.length - 1].play_id, "review")}>
        Open latest play
      </button>
    </div>
  );
}

function LatestSittingCard({ sitting }: { sitting: LatestSitting }) {
  const nav = useNav();
  const [metric, setMetric] = useState<SittingMetric>("bias");
  const [fixingFps, setFixingFps] = useState(false);
  const [fpsConflict, setFpsConflict] = useState<PendingSettingConflict | null>(null);

  const isAudioClock = sitting.timing_warning_kind === "audio_clock";

  const fixTiming = async () => {
    setFixingFps(true);
    const setting = isAudioClock ? "SmoothAudioTimingGameplay" : "CustomFpsLimit";
    const value = isAudioClock ? 1 : 1000;
    const label = isAudioClock ? "SmoothAudioTimingGameplay → On" : "CustomFpsLimit → 1000 FPS";
    try {
      const res = await api.applyQuaverSetting(setting, value, "auto");
      if (res.status === "quaver_open") {
        setFpsConflict({
          setting,
          label,
          value,
          inGamePath: res.in_game_path,
        });
      } else {
        setFpsConflict(null);
        nav.toast(`Updated Quaver ${label} (backup saved).`);
        nav.bump();
      }
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setFixingFps(false);
    }
  };

  return (
    <section className="band">
      <div className="row wrap" style={{ alignItems: "flex-start", gap: 12 }}>
        <div style={{ flex: 1, minWidth: 260 }}>
          <div className="meta-line" style={{ marginBottom: 4 }}>
            <KindTag k="measured" />
            <span>{fmtDateTime(sitting.start_ms)}</span>
            <span className="sep">·</span>
            <span className="mono">{sitting.runs.length} {sitting.runs.length === 1 ? "play" : "plays"}</span>
          </div>
          <h2 style={{ margin: "4px 0", fontSize: 20, fontWeight: 600 }}>{sitting.headline}</h2>
          {sitting.subheadline && <div className="muted small">{sitting.subheadline}</div>}
        </div>
        <div className="seg" role="group" aria-label="Sitting metric">
          {SITTING_METRICS.map((m) => (
            <button key={m.k} type="button" className={metric === m.k ? "on" : ""} onClick={() => setMetric(m.k)}>
              {m.label}
            </button>
          ))}
        </div>
      </div>

      <div style={{ marginTop: 14 }}>
        <SittingChart runs={sitting.runs} dividers={sitting.dividers} metric={metric} height={240} onOpen={(id) => nav.go("session", id, "review")} />
      </div>

      {sitting.fatigue_nudge && (
        <div className="callout small" style={{ marginTop: 12 }}>{sitting.fatigue_nudge}</div>
      )}

      {sitting.fps_warning && (
        <div className="callout warn small row wrap" style={{ marginTop: 12, gap: 12 }}>
          <span style={{ flex: 1 }}>{sitting.fps_warning}</span>
          <button type="button" className="btn small" disabled={fixingFps} onClick={() => void fixTiming()}>
            {fixingFps ? "Applying…" : isAudioClock ? "Enable Smooth Timing" : "Set Quaver FPS → 1000"}
          </button>
        </div>
      )}
      {fpsConflict && (
        <div style={{ marginTop: 10 }}>
          <QuaverSettingPrompt conflict={fpsConflict} onDone={() => setFpsConflict(null)} />
        </div>
      )}

      {(sitting.ab_cards.length > 0 || sitting.skill_wins.length > 0) && (
        <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))", gap: 14, marginTop: 16 }}>
          {sitting.ab_cards.map((card, i) => (
            <div key={i} className="compare-tile click" onClick={() => nav.go("session", card.play_id_after, "review")}>
              <div className="faint xs">{card.eyebrow}</div>
              <div style={{ fontWeight: 600, fontSize: 14.5, margin: "2px 0 8px" }}>{card.title}</div>
              {card.rows.map((r, ri) => (
                <div key={ri} className="row" style={{ justifyContent: "space-between", padding: "4px 0", borderTop: ri ? "1px solid var(--line)" : undefined }}>
                  <span className="faint small">{r.label}</span>
                  <span className="mono small">
                    <span className="faint">{r.before}</span> <span className="faint">→</span>{" "}
                    <b style={{ fontWeight: 600, color: r.improved ? "var(--green)" : "var(--text)" }}>{r.after}</b>
                  </span>
                </div>
              ))}
            </div>
          ))}
          {sitting.skill_wins.length > 0 && (
            <div className="compare-tile">
              <div className="faint xs">Same-chart wins vs prior runs</div>
              <div style={{ fontWeight: 600, fontSize: 14.5, margin: "2px 0 8px" }}>What improved this sitting</div>
              {sitting.skill_wins.map((w, wi) => (
                <div key={wi} className="row" style={{ justifyContent: "space-between", padding: "4px 0", borderTop: wi ? "1px solid var(--line)" : undefined }}>
                  <span className="faint small">{w.label}</span>
                  <span className="mono small">
                    <span className="faint">{w.before}</span> <span className="faint">→</span>{" "}
                    <b style={{ fontWeight: 600, color: "var(--green)" }}>{w.after}</b>
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
