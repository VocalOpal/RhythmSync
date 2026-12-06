import { useMemo, useState } from "react";
import { DotTrend, SESSION_METRICS, SITTING_METRICS, SessionChart, SittingChart, type SessionMetric, type SittingMetric } from "../charts/charts";
import { QuaverSettingPrompt, type PendingSettingConflict } from "../components/QuaverSettingPrompt";
import { SkillFrontierBars, SpreadDensityChart, StaminaCurveChart } from "../components/SkillProfileCharts";
import { CiTrack, Cover, Empty, ErrorNote, Loading, SignedTimingGauge, SubNav, useLoad, useNav, type ProgressView } from "../components/ui";
import { api, type AbRow, type ChartProgress, type DimensionTrend, type Growth, type GrowthComparison, type LatestSitting, type Milestone, type TrainingCoachResponse } from "../lib/api";
import { fmtCi, fmtDate, fmtDateTime, fmtMs, fmtNum } from "../lib/format";

const WINDOWS = [5, 10, 20];
const VERDICTS = { better: "Improved", worse: "Slipped", unclear: "No clear change", not_enough: "Low sample" } as const;
const SORTS = { gain: "Biggest gain", latest: "Latest played", attempts: "Most played" };
type ChartSort = keyof typeof SORTS;

function signed(value: number, digits: number) {
  return (value > 0 ? "+" : value < 0 ? "−" : "") + Math.abs(value).toFixed(digits);
}

function fmtValue(c: GrowthComparison, v: number | null): string {
  if (v == null) return "—";
  if (c.key === "accuracy") return v.toFixed(1) + "%";
  if (c.key === "completed") return v.toFixed(0) + "%";
  if (c.key === "spread") return v.toFixed(1) + " ms";
  return signed(v, 0) + " ms";
}

function deltaText(c: GrowthComparison): string {
  if (c.then == null || c.now == null) return VERDICTS[c.verdict];
  const d = c.now - c.then;
  if (c.key === "accuracy") return signed(d, 1) + " pp";
  if (c.key === "completed") return signed(d, 0) + " pp";
  if (c.key === "spread") return signed(d, 1) + " ms";
  return signed(Math.abs(c.now) - Math.abs(c.then), 0) + " ms from center";
}

function rangeText(range: [number, number] | null) {
  if (!range) return "";
  const start = fmtDate(range[0]);
  const end = fmtDate(range[1]);
  return start === end ? start : start + " – " + end;
}

export function Progress() {
  const nav = useNav();
  const view = nav.views.progress;
  const [win, setWin] = useState(10);
  const [keyCount, setKeyCount] = useState<number>();
  const [metric, setMetric] = useState<SessionMetric>(() =>
    SESSION_METRICS.find((item) => item.k === nav.settings.progress_dimension)?.k ?? "accuracy",
  );
  const [chartSearch, setChartSearch] = useState("");
  const [chartSort, setChartSort] = useState<ChartSort>("gain");
  const growthLoad = useLoad(() => api.getGrowth(win, keyCount), [nav.version, win, keyCount]);
  const shownKeyCount = growthLoad.data?.key_count;
  const needCoach = view === "skills" && Boolean(shownKeyCount) && (growthLoad.data?.total_plays ?? 0) > 0;
  const coachLoad = useLoad(
    () => needCoach ? api.getTrainingCoach({ key_count: shownKeyCount ?? undefined, read_only: true }) : Promise.resolve(null),
    [nav.version, shownKeyCount, needCoach],
  );
  const g = growthLoad.data;
  const keyModes = g?.key_counts ?? [];
  const maxWindow = Math.floor((g?.total_plays ?? 0) / 2);

  const filteredCharts = useMemo(() => {
    const query = chartSearch.trim().toLowerCase();
    const charts = (g?.charts ?? []).filter((c) => c.label.toLowerCase().includes(query));
    return charts.sort((a, b) => {
      if (chartSort === "attempts") return b.attempts.length - a.attempts.length;
      if (chartSort === "latest") return (b.attempts.at(-1)?.played_at_ms ?? 0) - (a.attempts.at(-1)?.played_at_ms ?? 0);
      return b.change - a.change;
    });
  }, [g, chartSearch, chartSort]);
  const chartSpan = useMemo(() => {
    let span = 3;
    for (const chart of g?.charts ?? []) {
      for (const attempt of chart.attempts) span = Math.max(span, Math.abs(attempt.accuracy - chart.first));
    }
    return span * 1.18;
  }, [g]);

  if (growthLoad.error) return <div className="page-inner progress-page"><ErrorNote error={growthLoad.error} /></div>;
  if (!g) return <Loading />;

  const subItems: { id: ProgressView; label: string; count?: number | null }[] = [
    { id: "trends", label: "Trends" },
    { id: "sitting", label: "Latest sitting", count: g.latest_sitting?.runs.length || null },
    { id: "charts", label: "Chart comparisons", count: g.charts.length || null },
    { id: "skills", label: "Skill profile" },
  ];

  return (
    <div className="page-inner progress-page">
      <header className="page-header">
        <div className="page-header-copy">
          <h1 className="page-title">Progress</h1>
          {shownKeyCount ? <span className="kind-tag mono" aria-label="Active key mode">{shownKeyCount}K</span> : null}
          {g.total_plays > 0 && (
            <p className="page-sub">
              {g.total_plays.toLocaleString()} validated {g.total_plays === 1 ? "play" : "plays"}
              {g.sessions.length > 0 && <> across {g.sessions.length} {g.sessions.length === 1 ? "sitting" : "sittings"}</>}
            </p>
          )}
        </div>
        {keyModes.length > 1 && (
          <select className="input" aria-label="Key mode" value={keyCount && keyModes.includes(keyCount) ? keyCount : shownKeyCount ?? ""} onChange={(e) => setKeyCount(Number(e.target.value))}>
            {keyModes.map((kc) => <option key={kc} value={kc}>{kc}K</option>)}
          </select>
        )}
      </header>

      {g.total_plays === 0 ? (
        <section className="progress-zero">
          <h2 className="progress-headline">No validated plays yet</h2>
          <p>Connect a game folder and sync your replays to start tracking progress.</p>
          <button className="btn primary" type="button" onClick={() => nav.goGames()}>Open game settings</button>
          <dl className="progress-unlocks">
            <div><dt>Trends</dt><dd>Compare your early and recent accuracy and timing.</dd></div>
            <div><dt>Latest sitting</dt><dd>See timing changes from one run to the next.</dd></div>
            <div><dt>Chart comparisons</dt><dd>Track how you improve on charts you replay.</dd></div>
            <div><dt>Skill profile</dt><dd>See your current playing density and stamina by skill.</dd></div>
          </dl>
        </section>
      ) : (
        <>
          <SubNav items={subItems} active={view} onSelect={(next) => nav.setView("progress", next)} label="Progress views" />
          {view === "trends" && <Trends g={g} win={win} maxWindow={maxWindow} setWin={setWin} metric={metric} setMetric={setMetric} />}
          {view === "sitting" && (
            g.latest_sitting?.runs.length ? <LatestSittingCard sitting={g.latest_sitting} /> : (
              <Empty title="No sitting recorded yet" compact>Sync a recent play to see timing and accuracy run by run.</Empty>
            )
          )}
          {view === "charts" && (
            <section className="progress-section">
              <div className="progress-section-head">
                <div>
                  <h2>Same chart, then vs. now</h2>
                  {g.charts.length > 0 && (
                    <p className="progress-note">
                      You beat your first attempt on <strong>{g.charts_improved} of {g.charts.length}</strong> replayed charts
                      {g.charts_median_change != null && <> · Median change <span className="mono">{signed(g.charts_median_change, 1)} pp</span></>}.
                    </p>
                  )}
                </div>
                {g.charts.length > 0 && (
                  <div className="progress-controls">
                    <input className="input" aria-label="Filter replayed charts" placeholder="Filter charts…" value={chartSearch} onChange={(e) => setChartSearch(e.target.value)} />
                    <select className="input" aria-label="Sort charts" value={chartSort} onChange={(e) => setChartSort(e.target.value as ChartSort)}>
                      {Object.entries(SORTS).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
                    </select>
                  </div>
                )}
              </div>
              {g.charts.length === 0 ? (
                <Empty title="No repeated charts yet" compact>Replay one of your charts at the same rate to unlock a comparison.</Empty>
              ) : filteredCharts.length === 0 ? (
                <Empty title="No matching charts" compact>Try another song or difficulty name.</Empty>
              ) : (
                <>
                  <p className="progress-legend"><span className="progress-dashed" /> First-attempt baseline <span className="progress-hollow" /> Incomplete attempt</p>
                  <div className="progress-chart-list">
                    {filteredCharts.map((c) => <ChartRow key={c.chart_id + "-" + c.rate} c={c} span={chartSpan} />)}
                  </div>
                </>
              )}
            </section>
          )}
          {view === "skills" && (coachLoad.data && coachLoad.data.key_count !== shownKeyCount && !coachLoad.error
            ? <Loading /> : <SkillProfile key={shownKeyCount} coachLoad={coachLoad} />)}
        </>
      )}
    </div>
  );
}

function Trends({
  g, win, maxWindow, setWin, metric, setMetric,
}: {
  g: Growth; win: number; maxWindow: number; setWin: (value: number) => void;
  metric: SessionMetric; setMetric: (value: SessionMetric) => void;
}) {
  const nav = useNav();
  const better = g.comparisons.filter((c) => c.verdict === "better");
  const worse = g.comparisons.some((c) => c.verdict === "worse");
  const dThen = g.difficulty_then;
  const dNow = g.difficulty_now;
  const shift = dThen == null || dNow == null ? null : dNow - dThen;
  const harder = shift != null && shift >= 0.3;
  const easier = shift != null && shift <= -0.3;
  const needMore = Math.max(0, 2 * WINDOWS[0] - g.total_plays);
  const hasComparison = g.window > 0 && g.comparisons.length > 0;
  let headline = "No clear change yet";
  if (needMore) headline = "Play " + needMore + " more " + (needMore === 1 ? "chart" : "charts") + " to compare";
  else if (!hasComparison || g.comparisons.every((c) => c.verdict === "not_enough")) headline = "Still building a baseline";
  else if (better.length && worse) headline = "Mixed changes across metrics";
  else if (worse) headline = "Recent metrics slipped";
  else if (better.length === 1) headline = better[0].label + " improved";
  else if (better.length) headline = "Clear improvement across metrics";

  const metricInfo = SESSION_METRICS.find((m) => m.k === metric)!;
  return (
    <div className="progress-flow">
      <section className="progress-section">
        <div className="progress-section-head progress-hero">
          <div className="progress-verdict">
            <h2 className="progress-headline">{headline}</h2>
            {hasComparison && dThen != null && dNow != null && (
              <div className="progress-difficulty">
                <span>{harder ? "Harder charts now" : easier ? "Easier charts now" : "Similar chart difficulty"}</span>
                <span className="mono">{dThen.toFixed(1)} → {dNow.toFixed(1)}</span>
              </div>
            )}
          </div>
          <div className="progress-window">
            <div className="seg" role="group" aria-label="Comparison window size">
              {WINDOWS.map((w) => (
                <button key={w} type="button" disabled={w > maxWindow} aria-pressed={g.window === w} className={g.window === w ? "on" : ""} onClick={() => setWin(w)}>
                  {w} plays
                </button>
              ))}
            </div>
            {g.window > 0 && g.window < win && <span className="progress-note">Using {g.window} (max for your plays)</span>}
          </div>
        </div>

        {hasComparison ? (
          <>
            <div className="progress-window-key">
              <span><b>First {g.window}</b> {rangeText(g.then_range)}</span>
              <span><b>Latest {g.window}</b> {rangeText(g.now_range)}</span>
            </div>
            <ul className="progress-metrics">
              {g.comparisons.map((c) => (
                <li key={c.key} className="progress-metric">
                  <div className="progress-metric-copy">
                    <strong>{c.label}</strong>
                    <p>{c.sentence}</p>
                  </div>
                  <div className="progress-metric-values">
                    <span className="progress-pair mono"><span>{fmtValue(c, c.then)}</span><span aria-hidden="true">→</span><b>{fmtValue(c, c.now)}</b></span>
                    {c.key === "bias" && c.now != null && <SignedTimingGauge value={c.now} span={35} width={82} showReadout={false} />}
                  </div>
                  <span className={"progress-delta " + c.verdict} title={VERDICTS[c.verdict]}>
                    <span className="mono">{deltaText(c)}</span>
                    {c.then != null && c.now != null && <span>{VERDICTS[c.verdict]}</span>}
                  </span>
                </li>
              ))}
            </ul>
            <p className="progress-note">Verdicts require a 95% confidence interval that excludes zero and additional checks for small samples.</p>
          </>
        ) : (
          <p className="progress-note">Trends compare two separate groups of at least five validated plays.</p>
        )}
      </section>

      <section className="progress-section">
        <div className="progress-section-head">
          <div>
            <h2>Session by session</h2>
            <p className="progress-legend"><span className="progress-dot-size" /> Larger dots mean more plays</p>
          </div>
          <select className="input" aria-label="Session chart metric" value={metric} onChange={(e) => setMetric(e.target.value as SessionMetric)}>
            {SESSION_METRICS.map((m) => <option key={m.k} value={m.k}>{m.label}</option>)}
          </select>
        </div>
        <SessionChart sessions={g.sessions} metric={metric} firstRange={g.then_range} latestRange={g.now_range} windowSize={g.window}
          onOpen={(s) => nav.go("session", s.best_play_id, "review")} />
        <p className="progress-note">{metricInfo.hint[0].toUpperCase() + metricInfo.hint.slice(1)}. Select a dot to review that sitting’s best play.</p>
      </section>

      <div className="progress-split">
        <section className="progress-section">
          <h2>Milestones</h2>
          {g.milestones.length === 0 ? <p className="progress-note">Personal bests, first clears, and new grades appear here.</p> : (
            <div>{g.milestones.slice(0, 10).map((m, i) => <MilestoneRow key={i} m={m} />)}</div>
          )}
        </section>
        <section className="progress-section">
          <h2>Recent sittings</h2>
          {g.sessions.length === 0 ? <p className="progress-note">No sittings recorded yet.</p> : (
            <div className="progress-list">
              {[...g.sessions].reverse().slice(0, 10).map((s) => (
                <button className="progress-row-button progress-session" type="button" key={s.start_ms} onClick={() => nav.go("session", s.best_play_id, "review")}>
                  <span><strong>{fmtDate(s.start_ms)}</strong><span className="progress-note">{s.completed} of {s.plays} finished{s.gap_days != null && s.gap_days >= 14 ? " · After a " + Math.round(s.gap_days) + "-day break" : ""}</span></span>
                  <span className="mono">{s.accuracy_median.toFixed(1)}%{s.spread_median != null && <span className="progress-note mono">{s.spread_median.toFixed(1)} ms spread</span>}</span>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

function ChartRow({ c, span }: { c: ChartProgress; span: number }) {
  const nav = useNav();
  const first = c.attempts[0];
  const latest = c.attempts.at(-1);
  if (!first || !latest) return null;
  const changes = c.attempts.map((a) => a.accuracy - c.first);
  const x = (i: number) => 6 + i / Math.max(1, c.attempts.length - 1) * 148;
  const y = (change: number) => 20 - change / span * 15;
  return (
    <button type="button" className="progress-row-button progress-chart-row" onClick={() => nav.go("session", latest.play_id, "review")}>
      <span className="progress-chart-title">
        <Cover play={{ background_path: c.background_path, title: c.label, key_count: null }} size={40} />
        <span>
          <strong>{c.label}</strong>
          <span className="progress-note">{c.attempts.length} attempts · {fmtDate(first.played_at_ms)} → {fmtDate(latest.played_at_ms)}</span>
          {(c.bias_first != null && c.bias_latest != null || c.spread_first != null && c.spread_latest != null) && (
            <span className="progress-note">
              {c.bias_first != null && c.bias_latest != null && <>Bias <span className="mono">{fmtMs(c.bias_first)} → {fmtMs(c.bias_latest)}</span></>}
              {c.bias_first != null && c.bias_latest != null && c.spread_first != null && c.spread_latest != null && " · "}
              {c.spread_first != null && c.spread_latest != null && <>Spread <span className="mono">{c.spread_first.toFixed(0)} → {c.spread_latest.toFixed(0)} ms</span></>}
            </span>
          )}
        </span>
      </span>
      <svg className="progress-sparkline" viewBox="0 0 160 40" aria-label="Accuracy relative to first attempt" role="img">
        <line x1="0" x2="160" y1={y(0)} y2={y(0)} className="progress-event-line" />
        <polyline points={changes.map((change, i) => [x(i), y(change)].join(",")).join(" ")} fill="none" stroke="var(--violet)" strokeWidth="1.5" />
        {c.attempts.map((a, i) => (
          <circle key={a.play_id} cx={x(i)} cy={y(changes[i])} r={a === latest ? 3.7 : 2.8} fill={a.completed ? "var(--violet)" : "var(--ink-1)"} stroke="var(--violet)" strokeWidth="1.4">
            <title>{fmtDate(a.played_at_ms) + " · " + a.accuracy.toFixed(2) + "%" + (a.completed ? "" : " · Incomplete")}</title>
          </circle>
        ))}
      </svg>
      <span className="progress-chart-readout">
        <span className="progress-note">First → Latest · Best</span>
        <span className="progress-pair mono"><span>{c.first.toFixed(1)}%</span><span>→</span><b>{c.latest.toFixed(1)}%</b><span>·</span><span>{c.best.toFixed(1)}%</span></span>
      </span>
      <span className={"progress-delta mono " + (c.change > 0 ? "better" : c.change < 0 ? "worse" : "unclear")}>{signed(c.change, 1)} pp</span>
    </button>
  );
}

const M_ICON: Record<Milestone["kind"], string> = { chart_best: "★", first_clear: "✓", grade: "◆" };

function MilestoneRow({ m }: { m: Milestone }) {
  const nav = useNav();
  return (
    <button type="button" className="progress-row-button progress-milestone" onClick={() => nav.go("session", m.play_id, "review")}>
      <span className={"m-icon " + m.kind}>{M_ICON[m.kind]}</span>
      <span><strong>{m.title}</strong><span className="progress-note">{m.detail}</span></span>
      <span className="progress-note">{fmtDate(m.played_at_ms)}</span>
    </button>
  );
}

type CoachLoad = ReturnType<typeof useLoad<TrainingCoachResponse | null>>;

function SkillProfile({ coachLoad }: { coachLoad: CoachLoad }) {
  const [showMeasures, setShowMeasures] = useState(false);
  if (coachLoad.error) {
    return (
      <section className="progress-section">
        <h2>Couldn’t load the skill profile</h2>
        <ErrorNote error={coachLoad.error} />
        <button type="button" className="btn small" onClick={coachLoad.reload}>Try again</button>
      </section>
    );
  }
  if (!coachLoad.data && coachLoad.loading) return <Loading />;
  const coach = coachLoad.data;
  if (!coach?.model.n_plays) {
    return <Empty title="Not enough plays for a skill profile" compact>Play more full charts to estimate your density, stamina, and timing by skill.</Empty>;
  }
  const { model, progression } = coach;
  const drift = progression?.drift_monitor;
  const summary = [
    { label: "Current frontier", value: model.overall_frontier_nps.toFixed(1) + " nps", note: coach.key_count + "K · Target " + model.target_acc.toFixed(1) + "%" },
    { label: "Demonstrated ceiling", value: model.overall_ceiling_nps.toFixed(1) + " nps", note: model.n_plays + " modelled plays" },
    { label: "Hand balance", value: model.hand_profile.weaker_hand ? model.hand_profile.weaker_hand + " +" + (model.hand_profile.hand_gap_ms ?? 0).toFixed(1) + " ms" : "Balanced", note: model.is_rusty ? Math.round(model.rust_days) + "-day break · Wider uncertainty" : "Timing spread between hands" },
    { label: "Steady stamina", value: model.stamina.comfortable_length_s > 0 ? "≈" + Math.round(model.stamina.comfortable_length_s) + " s" : "Building", note: "Burst " + model.stamina.burst_nps.toFixed(1) + " nps" },
  ];
  return (
    <div className="progress-flow">
      <section className="progress-section">
        <div className="progress-section-head">
          <div><h2>Skill frontier</h2><p className="progress-note">Playable density in notes per second at your target accuracy.</p></div>
        </div>
        <dl className="progress-skill-summary">
          {summary.map((item) => <div key={item.label}><dt>{item.label}</dt><dd className="mono">{item.value}</dd><dd className="progress-note">{item.note}</dd></div>)}
        </dl>
        <SkillFrontierBars skills={model.skills} weakestSkill={model.weakest_skill} strongestSkill={model.strongest_skill} />
      </section>
      <div className="progress-split">
        <section className="progress-section">
          <h2>Stamina by duration</h2>
          <p className="progress-note">{model.stamina.n_plays} supporting plays · Dashed line shows the model fit</p>
          <StaminaCurveChart curve={model.stamina} height={190} />
        </section>
        <section className="progress-section">
          <h2>Timing spread by density</h2>
          <p className="progress-note">
            {model.spread_curve.spread_at_frontier != null ? model.spread_curve.spread_at_frontier.toFixed(1) + " ms at your frontier" : "Timing spread (MAD)"}
            {model.spread_curve.nps_at_20ms != null && <> · Reaches 20 ms near {model.spread_curve.nps_at_20ms.toFixed(1)} nps</>}
          </p>
          <SpreadDensityChart curve={model.spread_curve} height={190} />
        </section>
      </div>
      <div>
        <details className="progress-disclosure">
          <summary>Learning &amp; drift</summary>
          {progression ? (
            <div className="progress-list">
              <p>{progression.headline}</p>
              {drift && drift.status !== "insufficient_data" && (
                <div><strong>Unfamiliar chart accuracy · {drift.status === "stable" ? "Stable" : drift.status === "upward_drift" ? "Trending up" : "Trending down"}</strong><p className="progress-note">{drift.summary}</p></div>
              )}
              {progression.insights.filter((ins) => ins.key !== "sitting_drift" || !drift || drift.status === "insufficient_data").map((ins) => (
                <div key={ins.key}><strong>{ins.title}</strong><p className="progress-note">{ins.detail}</p></div>
              ))}
              {progression.weakness_resolutions.map((wr) => (
                <div key={wr.skill}><strong>{wr.label} · {wr.status.replaceAll("_", " ")}</strong><p className="progress-note">{wr.detail}</p></div>
              ))}
            </div>
          ) : <p className="progress-note">Learning trends need more varied plays. Try a mix of familiar and new charts.</p>}
        </details>
        <details className="progress-disclosure" onToggle={(e) => { if (e.currentTarget.open) setShowMeasures(true); }}>
          <summary>Detailed measures</summary>
          {showMeasures && <DetailedMeasures />}
        </details>
      </div>
    </div>
  );
}

function DetailedMeasures() {
  const nav = useNav();
  const profile = useLoad(api.getProfile, [nav.version]);
  if (profile.error) return <ErrorNote error={profile.error} />;
  if (profile.loading && !profile.data) return <Loading />;
  const dimensions = (profile.data?.dimensions ?? []).filter((d) => d.points.length > 0);
  return dimensions.length ? (
    <>
      <p className="progress-note">Measures include all key modes.</p>
      <div className="progress-split">{dimensions.map((d) => <DimensionRow key={d.key} d={d} />)}</div>
    </>
  ) : <p className="progress-note">No detailed measures yet. They’ll appear as more replays contain measurable patterns.</p>;
}

function DimensionRow({ d }: { d: DimensionTrend }) {
  const nav = useNav();
  const pts = d.points.map((p) => ({ x: p.played_at_ms, y: p.value, label: p.chart_label + " · " + fmtDate(p.played_at_ms) + " · n=" + p.n }));
  const value = (v: number | null) => v != null ? fmtNum(v) + " " + d.unit : "—";
  return (
    <div className="progress-section">
      <h3>{d.label}</h3>
      <p className="progress-note">{d.description} Lower is better.</p>
      <p className="progress-note">Earlier <b className="mono">{value(d.earlier_median)}</b> · Last 30 days <b className="mono">{value(d.recent_median)}</b></p>
      <DotTrend points={pts} unit={" " + d.unit} />
      {d.change && (
        <>
          <CiTrack ci={d.change} span={Math.max(5, Math.abs(d.change.lo) * 1.4, Math.abs(d.change.hi) * 1.4)} />
          <p className="progress-note">Change {fmtCi(d.change, d.unit)}</p>
        </>
      )}
      <p className="progress-note">{d.verdict}</p>
      <button type="button" className="btn ghost small" onClick={() => nav.go("session", d.points[d.points.length - 1].play_id, "review")}>Open latest play</button>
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
    <section className="progress-section progress-sitting">
      <header className="progress-section-head">
        <div>
          <p className="progress-note">{fmtDateTime(sitting.start_ms)} · {sitting.runs.length} {sitting.runs.length === 1 ? "play" : "plays"}</p>
          <h2 className="progress-headline">{sitting.headline}</h2>
          {sitting.subheadline && <p className="progress-note">{sitting.subheadline}</p>}
        </div>
      </header>

      {sitting.fps_warning && (
        <div className="progress-warning" role="status">
          <span>{sitting.fps_warning}</span>
          <button type="button" className="btn small" disabled={fixingFps || fpsConflict != null} onClick={() => void fixTiming()}>
            {fixingFps ? "Applying…" : isAudioClock ? "Enable Smooth Timing" : "Set Quaver FPS to 1000"}
          </button>
        </div>
      )}
      {fpsConflict && <QuaverSettingPrompt conflict={fpsConflict} onDone={() => setFpsConflict(null)} />}

      <div className="progress-section-head progress-plot-controls">
        <div>
          <h3>Run by run</h3>
          <p className="progress-legend">
            {metric === "bias" && <><span className="progress-target" /> ±10 ms target</>}
            {sitting.dividers.length > 0 && <><span className="progress-dashed" /> Setting change</>}
            {sitting.runs.some((r) => r.is_pb) && <span className="progress-note">PB = Personal best</span>}
          </p>
        </div>
        <div className="seg" role="group" aria-label="Sitting metric">
          {SITTING_METRICS.map((m) => (
            <button key={m.k} type="button" aria-pressed={metric === m.k} className={metric === m.k ? "on" : ""} onClick={() => setMetric(m.k)}>{m.label}</button>
          ))}
        </div>
      </div>
      <SittingChart runs={sitting.runs} dividers={sitting.dividers} metric={metric} height={260} onOpen={(id) => nav.go("session", id, "review")} />
      {sitting.fatigue_nudge && <p className="progress-note">{sitting.fatigue_nudge}</p>}

      {(sitting.ab_cards.length > 0 || sitting.skill_wins.length > 0) && (
        <section className="progress-section progress-sitting-comparisons">
          <h3>Sitting comparisons</h3>
          <div className="progress-split">
            {sitting.ab_cards.map((card, i) => (
              <button key={i} type="button" className="progress-ab progress-row-button" onClick={() => nav.go("session", card.play_id_after, "review")}>
                <span className="progress-note">{card.eyebrow}</span>
                <span className="progress-ab-link">{card.title} <span aria-hidden="true">↗</span></span>
                <SittingChanges rows={card.rows} />
              </button>
            ))}
            {sitting.skill_wins.length > 0 && (
              <div className="progress-ab">
                <h4>Same-chart gains</h4>
                <SittingChanges rows={sitting.skill_wins} />
              </div>
            )}
          </div>
        </section>
      )}
    </section>
  );
}

function SittingChanges({ rows }: { rows: AbRow[] }) {
  return (
    <span className="progress-ab-values">
      {rows.map((row, i) => (
        <span key={i}>
          <span>{row.label}</span>
          <span className="progress-pair mono">
            <span>{row.before}</span><span>→</span>
            <b className={row.improved ? "progress-improved" : undefined}>{row.after}</b>
          </span>
        </span>
      ))}
    </span>
  );
}
