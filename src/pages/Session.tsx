// Analysis workspace: 3 interconnected views (Performance Review · Replay Studio · Technical Analysis)
// sharing the exact same play, playhead timestamp, brushed loop range, selected note, and pattern filters.
import { useEffect, useMemo, useState } from "react";
import { ErrorHistogram } from "../charts/charts";
import { CompactReplayStrip, ReplayStudio, type StudioSelection } from "../charts/ReplayStudio";
import type { TimelineFilter } from "../charts/Timeline";
import { ChartFingerprint } from "../components/ChartFingerprint";
import { IArrow, IBack, IPlay } from "../components/Icons";
import { QuaverSettingPrompt, type PendingSettingConflict } from "../components/QuaverSettingPrompt";
import {
  CiTrack,
  Cover,
  DisclosureLayer,
  Empty,
  ErrorNote,
  Grade,
  InsightView,
  JudgementBar,
  KindTag,
  LaneRhythmColumns,
  Loading,
  SignedTimingGauge,
  Status,
  SubNav,
  TelemetryStrip,
  useLoad,
  useNav,
  type SessionTab,
} from "../components/ui";
import { api, JUDGEMENTS, type GameId, type GroupStats, type SessionDetail } from "../lib/api";
import {
  buildHandComparison,
  buildMainFinding,
  buildNextSteps,
  buildPlainMetrics,
  diagnoseReplayGrid,
  summarizePopulations,
  type HandDetail,
} from "../lib/coach";
import { fmtCi, fmtDateTime, fmtMs, fmtNum, fmtPct, fmtTime, isOsu, STATUS_HELP } from "../lib/format";

export function Session({ id }: { id: number | null }) {
  const nav = useNav();
  if (id == null) {
    return (
      <div className="page-editorial">
        <div className="page-header">
          <div className="page-header-copy">
            <h1 className="page-title">Analysis</h1>
            <p className="page-sub">Select a play from Plays to review its timing, compare hands, or inspect Replay Studio.</p>
          </div>
          <div className="page-header-actions">
            <button type="button" className="btn primary" onClick={() => nav.go("library")}>Browse Plays</button>
          </div>
        </div>
        <div className="card">
          <Empty title="No play selected" compact>
            <button type="button" className="btn" style={{ marginTop: 10 }} onClick={() => nav.go("library")}>Open Plays</button>
          </Empty>
        </div>
      </div>
    );
  }
  return <SessionLoader id={id} />;
}

function SessionLoader({ id }: { id: number }) {
  const nav = useNav();
  const { data, error, reload } = useLoad(() => Promise.all([api.getSession(id), api.listDevices()]), [id, nav.version]);
  if (error) return <div className="page-inner"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;
  return <SessionView d={data[0]} devices={data[1]} reload={reload} />;
}

function SessionView({
  d,
  devices,
  reload,
}: {
  d: SessionDetail;
  devices: { id: number | null; name: string }[];
  reload: () => void;
}) {
  const nav = useNav();
  const { play, chart, analysis: a, validation: v, events } = d;
  const ev = events ?? [];
  const rate = v?.rate ?? play.rate;
  const windows = v?.windows_ms ?? [18, 43, 76, 106, 127, 164];
  const usable = play.status === "verified" || play.status === "approximate";
  const laneKeys = d.lane_keys ?? [];
  const laneName = (lane1: number) => (laneKeys[lane1 - 1] ? `Lane ${lane1} (${laneKeys[lane1 - 1]})` : `Lane ${lane1}`);

  const hardestSection = useMemo(() => {
    if (!a || !a.sections.length) return null;
    const active = a.sections.filter((s) => s.n_hits + s.n_miss >= 10);
    if (!active.length) return null;
    return active.reduce((best, s) => {
      const score = s.n_miss * 4 + (Number.isFinite(s.mad) ? s.mad * 0.4 : 0) + (100 - (Number.isFinite(s.accuracy) ? s.accuracy : 100)) * 0.6;
      const bScore = best.n_miss * 4 + (Number.isFinite(best.mad) ? best.mad * 0.4 : 0) + (100 - (Number.isFinite(best.accuracy) ? best.accuracy : 100)) * 0.6;
      return score > bScore ? s : best;
    }, active[0]);
  }, [a]);

  // Shared cross-view workspace state (Review <-> Replay Studio <-> Technical)
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [playheadMs, setPlayheadMs] = useState<number>(() => hardestSection?.start_ms ?? ev[0]?.target_ms ?? 0);
  const [selection, setSelection] = useState<StudioSelection | null>(() =>
    hardestSection ? { startMs: Math.max(0, hardestSection.start_ms - 2000), endMs: hardestSection.end_ms + 4000 } : null,
  );
  const [filter, setFilter] = useState<TimelineFilter>({ heads: true, releases: true, lane: null, tagBit: null, onlyMisses: false });
  const [tags, setTags] = useState(play.tags);
  const [fpsConflict, setFpsConflict] = useState<PendingSettingConflict | null>(null);
  const [clipping, setClipping] = useState(false);

  useEffect(() => {
    setTags(play.tags);
  }, [play.id, play.tags]);

  const ruleByKey = useMemo(() => {
    const m = new Map<string, (typeof d.pattern_rules)[number]>();
    for (const r of d.pattern_rules) m.set(`pattern:${r.key}`, r);
    return m;
  }, [d.pattern_rules]);

  const { corePatterns, advPatterns } = useMemo(() => {
    const all = [...(a?.patterns ?? [])].sort((x, y) => (y.spread_vs_rest?.estimate ?? -99) - (x.spread_vs_rest?.estimate ?? -99));
    const core: GroupStats[] = [];
    const adv: GroupStats[] = [];
    for (const g of all) {
      const meta = ruleByKey.get(g.key);
      if (meta?.tier === "advanced") adv.push(g);
      else core.push(g);
    }
    return { corePatterns: core, advPatterns: adv };
  }, [a, ruleByKey]);

  const totalMisses = play.counts[5] ?? 0;
  const totalJudged = play.counts.reduce((acc, n) => acc + n, 0);
  const marvCount = play.counts[0] ?? 0;
  const perfCount = play.counts[1] ?? 0;
  const maRatioText = marvCount === 0 && perfCount === 0 ? "—" : perfCount === 0 ? `${marvCount}:0` : `${(marvCount / perfCount).toFixed(2)}:1`;
  const urVal = a && Number.isFinite(a.heads.sd) ? a.heads.sd * 10 : null;

  const focusPatternInStudio = (tagBit: number) => {
    setFilter((prev) => ({ ...prev, heads: true, lane: null, tagBit }));
    nav.setSessionTab("replay");
  };

  const focusLaneInStudio = (lane: number) => {
    setFilter((prev) => ({ ...prev, heads: true, lane, tagBit: null }));
    nav.setSessionTab("replay");
  };

  const launchSong = async () => {
    try {
      const res = await api.launchInQuaver({ chartId: play.chart_id ?? undefined, playId: play.id });
      nav.toast(res.mode === "app_only" ? `Opened Quaver — search for "${res.title}"` : `Opening ${res.title} in Quaver…`);
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const clipSection = async (startMs: number, endMs: number, focusLabel: string) => {
    if (!play.chart_id) return;
    setClipping(true);
    try {
      const res = await api.createPracticeClip({
        chart_id: play.chart_id,
        start_ms: Math.max(0, Math.round(startMs)),
        end_ms: Math.round(endMs),
        lead_in_ms: Math.max(0, Math.round(startMs - 1500)),
        loops: 1,
        focus_label: focusLabel,
        launch: true,
      });
      nav.toast(`${res.launched ? "Sent to Quaver" : "Saved .qp"}: ${res.title} (${res.note_count} notes) — ${res.audio_note}`);
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setClipping(false);
    }
  };

  const gridDiag = useMemo(() => diagnoseReplayGrid(play, d.quaver_timing), [play, d.quaver_timing]);

  const applyTimingFix = async () => {
    if (!gridDiag?.actionSetting || gridDiag.actionValue == null) return;
    const setting = gridDiag.actionSetting;
    const value = gridDiag.actionValue;
    const label =
      setting === "SmoothAudioTimingGameplay"
        ? "SmoothAudioTimingGameplay → On"
        : `CustomFpsLimit → ${value} FPS`;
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
        nav.toast(`Set Quaver ${label} (backup saved).`);
        nav.bump();
      }
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const mainFinding = useMemo(() => (a ? buildMainFinding(play, a, d.timing_baseline) : null), [play, a, d.timing_baseline]);
  const plainMetrics = useMemo(() => (a ? buildPlainMetrics(play, a, d.quaver_timing) : []), [play, a, d.quaver_timing]);
  const nextSteps = useMemo(
    // Launching and drill clips go through Quaver, so osu! plays don't offer them.
    () =>
      a
        ? buildNextSteps(play, a, hardestSection, rate, d.timing_baseline).filter(
            (s) => !isOsu(play.game) || (s.action !== "launch_quaver" && s.action !== "clip_hardest"),
          )
        : [],
    [play, a, hardestSection, rate, d.timing_baseline],
  );
  const populations = useMemo(() => (a ? summarizePopulations(play, a) : null), [play, a]);
  const keyCount = chart?.key_count ?? play.key_count;
  const handComparison = useMemo(
    () => (a ? buildHandComparison(a, ev, keyCount, laneKeys, d.pattern_rules) : null),
    [a, ev, keyCount, laneKeys, d.pattern_rules],
  );

  const tab = nav.sessionTab;
  const subItems: { id: SessionTab; label: string }[] = [
    { id: "review", label: "Play Review" },
    { id: "hands", label: "Hands" },
    { id: "replay", label: "Replay Studio" },
    { id: "technical", label: "Technical" },
  ];

  // Contextual Strava-style comparison note derived strictly from timing_baseline.
  const contextNote = useMemo(() => {
    const tb = d.timing_baseline;
    if (!tb || tb.n_charts < 3) return null;
    if (tb.verdict === "map" && tb.chart_vs_player_ms != null) {
      return `Unusual for you: ${fmtMs(tb.chart_vs_player_ms)} off your usual timing across ${tb.n_charts} other charts (likely map timing).`;
    }
    if (tb.verdict === "player") {
      return `Consistent with your usual timing across ${tb.n_charts} other charts (${fmtMs(tb.player_median_ms)} median).`;
    }
    return `Compared against ${tb.n_charts} other charts (${fmtMs(tb.player_median_ms)} usual median).`;
  }, [d.timing_baseline]);

  const containerClass = tab === "replay" ? "page-inner wide" : "page-editorial";

  return (
    <div className={containerClass}>
      {/* Receding song header: ultra-compact in Replay Studio workstation mode */}
      {tab === "replay" ? (
        <div className="row wrap" style={{ justifyContent: "space-between", gap: 10, marginBottom: 8 }}>
          <div className="row" style={{ gap: 10, minWidth: 0 }}>
            <Cover play={play} size={32} />
            <div style={{ minWidth: 0 }}>
              <div className="row" style={{ gap: 6 }}>
                <strong className="ellipsis" style={{ fontSize: 14.5 }}>{play.title}</strong>
                <Grade g={play.grade} />
                <span className="mono xs faint">{play.accuracy.toFixed(2)}%</span>
                {a && <span className="mono xs faint">· {fmtMs(a.heads.median)}</span>}
              </div>
              <div className="faint xs ellipsis">
                {play.artist} · {play.difficulty_name}
                {play.rate !== 1 ? ` · ${play.rate}×` : ""}
              </div>
            </div>
          </div>
          <div className="row" style={{ gap: 8 }}>
            <SubNav items={subItems} active={tab} onSelect={nav.setSessionTab} label="Analysis views" />
          </div>
        </div>
      ) : (
        <>
          <header className="session-header">
            <Cover play={play} size={52} />
            <div style={{ flex: 1, minWidth: 220 }}>
              <div className="row" style={{ gap: 8, marginBottom: 4 }}>
                <button type="button" className="btn ghost small" style={{ marginLeft: -10, paddingInline: 6 }} onClick={() => nav.go("library")}>
                  <IBack /> Plays
                </button>
                <Status s={play.status} />
                <Grade g={play.grade} />
              </div>
              <h1 className="session-title">{play.title}</h1>
              <div className="meta-line" style={{ marginTop: 4 }}>
                <span>{play.artist}</span>
                <span className="sep">·</span>
                {keyCount ? <span className="kind-tag mono">{keyCount}K</span> : null}
                <span>{play.difficulty_name}</span>
                {chart && (
                  <>
                    <span className="sep">·</span>
                    <span className="mono">{fmtNum(chart.dominant_bpm, 0)} BPM</span>
                  </>
                )}
                {play.rate !== 1 && (
                  <>
                    <span className="sep">·</span>
                    <span className="mono">{play.rate}×</span>
                  </>
                )}
                {a?.map_dna && (
                  <>
                    <span className="sep">·</span>
                    <span title={a.map_dna.summary}>
                      {a.map_dna.primary_style}{a.map_dna.secondary_style ? ` / ${a.map_dna.secondary_style}` : ""}
                    </span>
                  </>
                )}
                <span className="sep">·</span>
                <span>{fmtDateTime(play.played_at)}</span>
                {play.game_offset_ms != null && (
                  <>
                    <span className="sep">·</span>
                    <span className="mono">Offset {play.game_offset_ms} ms</span>
                  </>
                )}
              </div>
            </div>
            <div className="page-header-actions">
              {ev.length > 0 && (
                <button type="button" className="btn primary small" onClick={() => nav.setSessionTab("replay")}>
                  <IPlay /> Replay Studio
                </button>
              )}
              {!isOsu(play.game) && (
                <button type="button" className="btn small" onClick={() => void launchSong()}>Play in Quaver</button>
              )}
            </div>
          </header>

          <SubNav
            items={subItems}
            active={tab}
            onSelect={nav.setSessionTab}
            label="Analysis views"
          />
        </>
      )}

      {/* Actionable Timing Clock / Input Quantisation Alert */}
      {gridDiag && gridDiag.showBanner && (
        <div
          className={`callout ${gridDiag.kind === "audio_clock" ? "info" : "warn"} small row wrap`}
          style={{ marginBottom: 14, gap: 12 }}
        >
          <span style={{ flex: 1 }}>
            <b>{gridDiag.title}:</b> {gridDiag.detail}
          </span>
          {gridDiag.actionLabel && (
            <button type="button" className="btn small" onClick={() => void applyTimingFix()}>
              {gridDiag.actionLabel}
            </button>
          )}
        </div>
      )}
      {fpsConflict && (
        <div style={{ marginBottom: 14 }}>
          <QuaverSettingPrompt conflict={fpsConflict} onDone={() => setFpsConflict(null)} />
        </div>
      )}

      {!usable && (
        <div className="callout warn" style={{ marginBottom: 14 }}>
          <b>{STATUS_HELP[play.status]}</b> {v?.validation.notes.join(" ") || play.status_detail}
        </div>
      )}

      {!a || !events ? (
        <div className="band">
          <TelemetryStrip
            items={[
              { label: "Accuracy", value: `${play.accuracy.toFixed(2)}%`, sub: `${play.max_combo}× max combo` },
              { label: "Timing bias", value: "—", sub: "Analysis unavailable" },
              { label: "Spread (MAD)", value: "—", sub: "Analysis unavailable" },
              { label: "Misses", value: String(totalMisses), sub: `${totalJudged.toLocaleString()} judged` },
            ]}
          />
          <p className="muted small" style={{ margin: "12px 0 0" }}>No reconstructed analysis available for this play. {play.status_detail}</p>
        </div>
      ) : tab === "review" ? (
        /* ================================================================
           VIEW 1: PLAY REVIEW — Editorial Report (Understand -> Explore -> Investigate)
           Budget: One main finding + one dominant visualisation first,
           actionable next steps second, deeper statistical evidence on demand.
           ================================================================ */
        <div>
          {/* LEVEL 1 (UNDERSTAND) + ONE DOMINANT VISUALISATION */}
          <section className="editorial-hero" aria-label="Primary performance finding">
            <div className="editorial-finding">
              {contextNote && <div className="editorial-context-pill">{contextNote}</div>}
              {mainFinding && (
                <>
                  <div className="meta-line">
                    <span className="eyebrow">{mainFinding.eyebrow}</span>
                    <span className="sep">·</span>
                    <span className="mono">{mainFinding.badge}</span>
                  </div>
                  <h2 className="finding-headline">
                    {mainFinding.headlinePrefix}
                    <em>{mainFinding.headlineEmphasis}</em>
                    {mainFinding.headlineSuffix}
                  </h2>
                  <p className="finding-body">{mainFinding.body}</p>
                  {mainFinding.causeNote && (
                    <p className="faint xs" style={{ marginTop: 8, lineHeight: 1.5 }}>{mainFinding.causeNote}</p>
                  )}

                  {a.accuracy_breakdown && a.accuracy_breakdown.centered_accuracy > a.accuracy_breakdown.actual_accuracy + 1.0 && (
                    <>
                      <div className="sim-compare">
                        <div>
                          <div className="faint xs">Recorded accuracy</div>
                          <div className="sim-val">{a.accuracy_breakdown.actual_accuracy.toFixed(2)}%</div>
                        </div>
                        <span className="sim-arrow" aria-hidden="true">→</span>
                        <div>
                          <div className="row" style={{ gap: 6 }}>
                            <span className="faint xs">Simulated centred</span>
                            <span className="state-tag">Simulation</span>
                          </div>
                          <div className="sim-val accent">
                            {a.accuracy_breakdown.centered_accuracy.toFixed(1)}%{" "}
                            <span className="xs faint">({a.accuracy_breakdown.centered_grade})</span>
                          </div>
                        </div>
                      </div>
                      <div className="sim-note">
                        Counterfactual simulation only: re-judges the same hits shifted by{" "}
                        <span className="mono">{fmtMs(-a.accuracy_breakdown.center_shift_ms)}</span> (misses unchanged). Calibration may explain part of the bias, not a guaranteed score.
                      </div>
                    </>
                  )}

                  <div className="row wrap" style={{ marginTop: 16, gap: 8 }}>
                    {mainFinding.primaryAction === "calibration" && (
                      <button type="button" className="btn primary small" onClick={() => nav.go("calibration", undefined, "offset")}>
                        {mainFinding.primaryLabel} <IArrow />
                      </button>
                    )}
                    {mainFinding.primaryAction === "clip" && !isOsu(play.game) && play.chart_id && hardestSection && (
                      <button
                        type="button"
                        className="btn primary small"
                        disabled={clipping}
                        onClick={() =>
                          void clipSection(Math.max(0, hardestSection.start_ms - 4000), hardestSection.end_ms + 6000, "Hardest section")
                        }
                      >
                        {clipping ? "Clipping…" : mainFinding.primaryLabel}
                      </button>
                    )}
                    <button type="button" className="btn small" onClick={() => nav.setSessionTab("replay")}>
                      <IPlay /> Open in Replay Studio
                    </button>
                    {handComparison && (
                      <button type="button" className="btn ghost small" onClick={() => nav.setSessionTab("hands")}>
                        Compare hands
                      </button>
                    )}
                  </div>
                </>
              )}
            </div>

            {/* Dominant Visual: Timing Distribution + Essential Play Readout */}
            <div className="editorial-visual">
              <div className="section-head" style={{ marginBottom: 8 }}>
                <h3>Timing distribution</h3>
                <span className="grow" />
                <span className="faint xs mono">n = {a.heads.n.toLocaleString()} hits</span>
              </div>
              <ErrorHistogram h={a.head_histogram} windows={windows} median={a.heads.median} rate={rate} height={208} />
              <div className="legend" style={{ marginTop: 8 }}>
                <span><i style={{ background: "var(--pink)" }} />Median ({fmtMs(a.heads.median)})</span>
                <span><i style={{ background: "rgba(238,234,243,0.45)" }} />0 ms</span>
                <span className="spacer" />
                <span className="faint xs">Shaded = judge windows</span>
              </div>
              <div style={{ marginTop: 14, paddingTop: 12, borderTop: "1px solid var(--line)" }}>
                <TelemetryStrip
                  compact
                  items={[
                    { label: "Accuracy", value: `${play.accuracy.toFixed(2)}%`, sub: `MA ${maRatioText}` },
                    { label: "Spread (MAD)", value: `${fmtNum(a.heads.mad)} ms`, sub: urVal != null ? `UR ${fmtNum(urVal, 1)}` : undefined },
                    { label: "Misses", value: String(totalMisses), tone: totalMisses === 0 ? "good" : totalMisses > 10 ? "bad" : "default", sub: `${totalJudged.toLocaleString()} judged` },
                  ]}
                />
              </div>
              <div style={{ marginTop: 12, paddingTop: 10, borderTop: "1px solid var(--line)" }}>
                <JudgementBar counts={play.counts} game={play.game} compact />
              </div>
            </div>
          </section>

          {/* LEVEL 2 (EXPLORE): Actionable Next Steps + Loss Drivers & Replay Overview */}
          <section className="editorial-explore-grid" aria-label="Explore next steps and breakdown">
            <div className="band">
              <div className="section-head">
                <h3>Recommended next steps</h3>
                <span className="grow" />
                <span className="faint xs">Direct routes</span>
              </div>
              <div className="stack" style={{ gap: 8 }}>
                {nextSteps.map((step, i) => (
                  <button
                    key={step.id}
                    type="button"
                    disabled={clipping && step.action === "clip_hardest"}
                    className={`next-step-btn ${step.primary ? "primary-step" : ""}`}
                    onClick={() => {
                      if (step.action === "calibration") nav.go("calibration", undefined, "offset");
                      else if (step.action === "training") nav.go("training", undefined, "today");
                      else if (step.action === "launch_quaver") void launchSong();
                      else if (step.action === "replay_pattern" && step.tagBit != null) focusPatternInStudio(step.tagBit);
                      else if (step.action === "clip_hardest" && step.startMs != null && step.endMs != null) {
                        void clipSection(step.startMs, step.endMs, step.focusLabel ?? "Practice section");
                      } else {
                        nav.setSessionTab("replay");
                      }
                    }}
                  >
                    <span className="next-step-num">{i + 1}</span>
                    <div style={{ flex: 1, minWidth: 0 }}>
                      <div style={{ fontWeight: 550, fontSize: 13.5 }}>{step.title}</div>
                      <div className="faint xs" style={{ marginTop: 2, lineHeight: 1.4 }}>{step.detail}</div>
                    </div>
                    <IArrow width={15} height={15} style={{ color: "var(--text-3)", flex: "none" }} />
                  </button>
                ))}
              </div>
            </div>

            <div className="band">
              <div className="section-head">
                <h3>What cost accuracy</h3>
                <span className="grow" />
                <span className="faint xs">percentage points</span>
              </div>
              {a.accuracy_breakdown && 100 - a.accuracy_breakdown.actual_accuracy >= 0.2 ? (
                <div className="stack" style={{ gap: 11 }}>
                  {(() => {
                    const ab = a.accuracy_breakdown!;
                    const maxLoss = Math.max(0.1, ab.loss_from_bias, ab.loss_from_spread, ab.loss_from_misses);
                    const rows = [
                      { label: "Early/late timing bias", pp: ab.loss_from_bias, color: "var(--violet)" },
                      { label: "Timing inconsistency", pp: ab.loss_from_spread, color: "var(--amber)" },
                      { label: `Missed notes (${ab.counts[5]})`, pp: ab.loss_from_misses, color: "var(--red)" },
                    ].sort((x, y) => y.pp - x.pp);
                    return rows.map((r) => (
                      <div key={r.label} className="attr-row">
                        <div className="row small" style={{ justifyContent: "space-between" }}>
                          <span className="muted">{r.label}</span>
                          <span className="mono" style={{ fontWeight: 600 }}>−{r.pp.toFixed(1)} pp</span>
                        </div>
                        <div className="attr-track">
                          <i style={{ width: `${Math.min(100, (r.pp / maxLoss) * 100)}%`, background: r.color }} />
                        </div>
                      </div>
                    ));
                  })()}
                  <div className="faint xs" style={{ lineHeight: 1.45 }}>
                    {a.accuracy_breakdown.takeaway}
                  </div>
                </div>
              ) : (
                <div className="muted small">Minimal accuracy loss in this play.</div>
              )}

              {a.accuracy_breakdown && (a.accuracy_breakdown.costliest_patterns.length > 0 || a.accuracy_breakdown.strongest_patterns.length > 0) && (
                <div className="stack" style={{ gap: 7, marginTop: 14, paddingTop: 12, borderTop: "1px solid var(--line)" }}>
                  {a.accuracy_breakdown.costliest_patterns.length > 0 && (
                    <div className="row wrap" style={{ gap: 6 }}>
                      <span className="faint xs" style={{ minWidth: 58 }}>Costliest</span>
                      {a.accuracy_breakdown.costliest_patterns.map((p) => (
                        <button
                          key={p.key}
                          type="button"
                          className="chip"
                          style={{ borderColor: "rgba(227,140,152,0.34)", color: "var(--red)" }}
                          onClick={() => focusPatternInStudio(p.tag_bit)}
                          title={`${p.label}: ${p.accuracy.toFixed(1)}% acc, −${p.acc_loss_pts.toFixed(1)} pp impact — inspect in Replay Studio`}
                        >
                          {p.label} <span className="mono">{p.accuracy.toFixed(0)}%</span>
                        </button>
                      ))}
                    </div>
                  )}
                  {a.accuracy_breakdown.strongest_patterns.length > 0 && (
                    <div className="row wrap" style={{ gap: 6 }}>
                      <span className="faint xs" style={{ minWidth: 58 }}>Strongest</span>
                      {a.accuracy_breakdown.strongest_patterns.map((p) => (
                        <button
                          key={p.key}
                          type="button"
                          className="chip"
                          style={{ borderColor: "rgba(143,195,177,0.32)", color: "var(--green)" }}
                          onClick={() => focusPatternInStudio(p.tag_bit)}
                          title={`${p.label}: ${p.accuracy.toFixed(1)}% acc — inspect in Replay Studio`}
                        >
                          {p.label} <span className="mono">{p.accuracy.toFixed(0)}%</span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          </section>

          {/* Compact Synchronised Replay Overview Strip */}
          <div style={{ marginTop: 16 }}>
            <CompactReplayStrip
              events={ev}
              rate={rate}
              playheadMs={playheadMs}
              selection={selection}
              onPlayheadChange={setPlayheadMs}
              onOpenStudio={() => nav.setSessionTab("replay")}
              onPractiseSection={
                !isOsu(play.game) && play.chart_id && (selection || hardestSection)
                  ? () => {
                      const s = selection ?? {
                        startMs: Math.max(0, hardestSection!.start_ms - 3000),
                        endMs: hardestSection!.end_ms + 5000,
                      };
                      void clipSection(s.startMs, s.endMs, `Section ${fmtTime(s.startMs, rate)}`);
                    }
                  : undefined
              }
              clipping={clipping}
            />
          </div>

          {/* LEVEL 3 (INVESTIGATE): Expandable deeper diagnostics on demand */}
          {d.prediction_comparison && (() => {
            const cmp = d.prediction_comparison!;
            const rep = cmp.report;
            return (
              <DisclosureLayer
                title="Investigate · Prediction vs reality"
                meta={`${rep.source === "prospective" ? "Pre-play forecast" : "Out-of-sample"} · ${cmp.prediction.zone.replace("_", " ")}`}
              >
                <div className="band">
                  <p className="muted small" style={{ margin: "0 0 10px", lineHeight: 1.5 }}>{rep.headline}</p>
                  <div className="pred-compare-grid">
                    {rep.metrics.map((m) => (
                      <div key={m.key} className={`pred-metric-tile ${m.tone}`}>
                        <div className="pm-label">{m.label}</div>
                        <div className="pm-actual mono">{m.actual_text}</div>
                        <div className="pm-pred mono">Pred {m.predicted_text} · {m.delta_text}</div>
                      </div>
                    ))}
                  </div>
                  <div className="pred-learned">
                    <strong>What RhythmSync learned:</strong> {rep.what_system_learned}
                  </div>
                  {(rep.hypotheses.length > 0 || rep.section_comparisons.length > 0) && (
                    <details style={{ marginTop: 10 }}>
                      <summary className="small muted" style={{ cursor: "pointer" }}>
                        Discrepancy hypotheses &amp; section-by-section comparison
                        {rep.section_correlation != null && ` (section match r = ${rep.section_correlation.toFixed(2)})`}
                      </summary>
                      <div className="stack" style={{ gap: 10, marginTop: 10 }}>
                        {rep.hypotheses.length > 0 && (
                          <ul style={{ margin: 0, paddingLeft: 18, display: "grid", gap: 6 }}>
                            {rep.hypotheses.map((h) => (
                              <li key={h.key} className="small" style={{ lineHeight: 1.45 }}>
                                <strong>{h.title}</strong> <KindTag k={h.evidence_level} /> — <span className="muted">{h.detail}</span>
                              </li>
                            ))}
                          </ul>
                        )}
                        {rep.section_comparisons.length > 0 && (
                          <table className="table">
                            <thead>
                              <tr>
                                <th>Section</th><th className="r">NPS</th><th className="r">Pred acc</th><th className="r">Actual acc</th>
                                <th className="r">Pred MAD</th><th className="r">Actual MAD</th><th className="r">Misses (pred / act)</th>
                              </tr>
                            </thead>
                            <tbody>
                              {rep.section_comparisons.map((sc) => (
                                <tr key={sc.start_ms}>
                                  <td className="mono">{fmtTime(sc.start_ms, rate)}–{fmtTime(sc.end_ms, rate)}</td>
                                  <td className="r mono">{sc.nps.toFixed(1)}</td>
                                  <td className="r mono faint">{sc.predicted_raw_acc.toFixed(1)}%</td>
                                  <td className="r mono">{sc.actual_raw_acc.toFixed(1)}%</td>
                                  <td className="r mono faint">{sc.predicted_mad_ms.toFixed(0)} ms</td>
                                  <td className="r mono">{Number.isFinite(sc.actual_mad_ms) ? `${sc.actual_mad_ms.toFixed(0)} ms` : "—"}</td>
                                  <td className="r mono">{sc.predicted_misses.toFixed(1)} / {sc.actual_misses}</td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        )}
                      </div>
                    </details>
                  )}
                </div>
              </DisclosureLayer>
            );
          })()}

          <DisclosureLayer
            title="Investigate · Chart fingerprint & timing metrics"
            meta={a.head_median_ci ? fmtCi(a.head_median_ci) : `${plainMetrics.length} indicators`}
          >
            <div className="editorial-explore-grid" style={{ marginTop: 0 }}>
              <div className="band">
                {a.map_dna ? (
                  <ChartFingerprint
                    dna={a.map_dna}
                    patternRules={d.pattern_rules}
                    activeTagBit={filter.tagBit}
                    keyCount={keyCount}
                    bpm={chart?.dominant_bpm ?? null}
                    onSelectPattern={(bit) => focusPatternInStudio(bit)}
                  />
                ) : (
                  <div className="muted small">Chart pattern fingerprint unavailable for this play.</div>
                )}
              </div>
              <div className="band">
                <div className="section-head">
                  <h3>Supporting indicators</h3>
                  <span className="grow" />
                  <button type="button" className="btn ghost small" onClick={() => nav.setSessionTab("technical")}>
                    Full technical inspector <IArrow />
                  </button>
                </div>
                <div className="kv-list">
                  {plainMetrics.map((m) => (
                    <div key={m.key} className="kv-row" title={m.technicalTooltip}>
                      <div>
                        <span className="kv-label">{m.label}</span>
                        <span className="kv-sub">{m.plainStatus}</span>
                      </div>
                      <span
                        className="kv-val"
                        style={{
                          color:
                            m.tone === "warn" ? "var(--pink)" :
                            m.tone === "good" ? "var(--green)" :
                            m.tone === "accent" ? "var(--violet)" : "var(--text)",
                        }}
                      >
                        {m.value}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          </DisclosureLayer>
        </div>
      ) : tab === "hands" ? (
        /* ================================================================
           VIEW 2: HAND BREAKDOWN — Symmetrical Comparison + Dominant Visual
           ================================================================ */
        !handComparison ? (
          <div className="band">
            <Empty title="Not enough note heads to compare hands" compact>
              Play a chart with notes on both hands to view the left vs right breakdown.
            </Empty>
          </div>
        ) : (
          <div className="stack" style={{ gap: 18 }}>
            {/* Head-to-Head Verdict + Symmetrical Balance Visual */}
            <section className="hands-symmetry-visual" aria-label="Symmetrical left vs right hand comparison">
              <div className="row wrap" style={{ alignItems: "flex-start", gap: 14, marginBottom: 16 }}>
                <div style={{ flex: 1, minWidth: 240 }}>
                  <div className="meta-line" style={{ marginBottom: 4 }}>
                    <span className="eyebrow">Left vs right hand</span>
                    <span className="sep">·</span>
                    <span className={`state-tag ${handComparison.betterHand === "even" ? "" : handComparison.statisticallyClear ? "good" : "accent"}`}>
                      {handComparison.betterHand === "even"
                        ? "Balanced"
                        : handComparison.statisticallyClear
                          ? "Statistically supported"
                          : "Single-play gap"}
                    </span>
                  </div>
                  <h2 style={{ margin: "4px 0 6px", fontSize: 22, fontWeight: 580, letterSpacing: "-0.02em" }}>{handComparison.headline}</h2>
                  <p className="muted small" style={{ margin: 0, lineHeight: 1.5 }}>{handComparison.summary}</p>
                </div>
                <button type="button" className="btn ghost small" onClick={() => nav.go("research", undefined, "experiments")}>
                  Mirror experiments <IArrow />
                </button>
              </div>

              {/* Opposing Symmetrical Comparison Bars */}
              {(() => {
                const L = handComparison.left;
                const R = handComparison.right;
                const maxMad = Math.max(10, Number.isFinite(L.mad) ? L.mad : 0, Number.isFinite(R.mad) ? R.mad : 0);
                const maxMissPct = Math.max(2, L.missRate * 100, R.missRate * 100);
                const leftBetterAcc = L.accuracy > R.accuracy + 0.3;
                const rightBetterAcc = R.accuracy > L.accuracy + 0.3;
                const leftBetterMad = Number.isFinite(L.mad) && Number.isFinite(R.mad) && L.mad < R.mad - 0.5;
                const rightBetterMad = Number.isFinite(L.mad) && Number.isFinite(R.mad) && R.mad < L.mad - 0.5;
                return (
                  <div style={{ marginBottom: 18 }}>
                    <div className="hands-vs-row" style={{ borderTop: 0, paddingTop: 0, paddingBottom: 4 }}>
                      <div className="hands-bar-side left faint xs" style={{ fontWeight: 600 }}>LEFT HAND</div>
                      <div className="hands-vs-label">VS</div>
                      <div className="hands-bar-side right faint xs" style={{ fontWeight: 600 }}>RIGHT HAND</div>
                    </div>
                    <div className="hands-vs-row">
                      <div className="hands-bar-side left">
                        <span className="mono small" style={{ color: leftBetterAcc ? "var(--green)" : "var(--text)" }}>{L.accuracy.toFixed(1)}%</span>
                        <div className="hands-bar-track">
                          <div className={`hands-bar-fill ${leftBetterAcc ? "win" : ""}`} style={{ width: `${Math.max(4, Math.min(100, L.accuracy))}%` }} />
                        </div>
                      </div>
                      <div className="hands-vs-label">Accuracy</div>
                      <div className="hands-bar-side right">
                        <div className="hands-bar-track">
                          <div className={`hands-bar-fill ${rightBetterAcc ? "win" : ""}`} style={{ width: `${Math.max(4, Math.min(100, R.accuracy))}%` }} />
                        </div>
                        <span className="mono small" style={{ color: rightBetterAcc ? "var(--green)" : "var(--text)" }}>{R.accuracy.toFixed(1)}%</span>
                      </div>
                    </div>
                    <div className="hands-vs-row">
                      <div className="hands-bar-side left">
                        <span className="mono small" style={{ color: leftBetterMad ? "var(--green)" : "var(--text)" }}>
                          {Number.isFinite(L.mad) ? `${L.mad.toFixed(1)} ms` : "—"}
                        </span>
                        <div className="hands-bar-track">
                          <div className={`hands-bar-fill ${leftBetterMad ? "win" : "rose"}`} style={{ width: `${Math.max(4, Math.min(100, ((Number.isFinite(L.mad) ? L.mad : 0) / maxMad) * 100))}%` }} />
                        </div>
                      </div>
                      <div className="hands-vs-label">Spread (lower better)</div>
                      <div className="hands-bar-side right">
                        <div className="hands-bar-track">
                          <div className={`hands-bar-fill ${rightBetterMad ? "win" : "rose"}`} style={{ width: `${Math.max(4, Math.min(100, ((Number.isFinite(R.mad) ? R.mad : 0) / maxMad) * 100))}%` }} />
                        </div>
                        <span className="mono small" style={{ color: rightBetterMad ? "var(--green)" : "var(--text)" }}>
                          {Number.isFinite(R.mad) ? `${R.mad.toFixed(1)} ms` : "—"}
                        </span>
                      </div>
                    </div>
                    <div className="hands-vs-row">
                      <div className="hands-bar-side left">
                        <span className="mono small">{(L.missRate * 100).toFixed(1)}% <span className="faint xs">({L.nMiss})</span></span>
                        <div className="hands-bar-track">
                          <div className="hands-bar-fill rose" style={{ width: `${Math.min(100, ((L.missRate * 100) / maxMissPct) * 100)}%` }} />
                        </div>
                      </div>
                      <div className="hands-vs-label">Miss rate</div>
                      <div className="hands-bar-side right">
                        <div className="hands-bar-track">
                          <div className="hands-bar-fill rose" style={{ width: `${Math.min(100, ((R.missRate * 100) / maxMissPct) * 100)}%` }} />
                        </div>
                        <span className="mono small">{(R.missRate * 100).toFixed(1)}% <span className="faint xs">({R.nMiss})</span></span>
                      </div>
                    </div>
                  </div>
                );
              })()}

              {/* Interactive Data-Derived Per-Lane Rhythm Columns */}
              <div style={{ paddingTop: 14, borderTop: "1px solid var(--line)" }}>
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                  <span className="faint xs">Per-finger lane consistency · click any lane to filter Replay Studio</span>
                  <span className="faint xs mono">
                    Offset diff:{" "}
                    {handComparison.biasDiffMs != null
                      ? `${handComparison.biasDiffMs >= 0 ? "+" : "−"}${Math.abs(handComparison.biasDiffMs).toFixed(1)} ms`
                      : "—"}
                  </span>
                </div>
                <LaneRhythmColumns
                  lanes={[
                    ...handComparison.left.lanes,
                    ...(handComparison.center ? handComparison.center.lanes : []),
                    ...handComparison.right.lanes,
                  ]}
                  onSelectLane={focusLaneInStudio}
                />
              </div>
            </section>

            {/* Side-by-Side Hand Cards */}
            <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fit, minmax(320px, 1fr))", gap: 16 }}>
              <HandPanelCard
                hand={handComparison.left}
                isWinner={handComparison.betterHand === "left"}
                game={play.game}
                onSelectLane={focusLaneInStudio}
              />
              <HandPanelCard
                hand={handComparison.right}
                isWinner={handComparison.betterHand === "right"}
                game={play.game}
                onSelectLane={focusLaneInStudio}
              />
            </div>

            {handComparison.center && (
              <HandPanelCard
                hand={handComparison.center}
                isWinner={false}
                game={play.game}
                onSelectLane={focusLaneInStudio}
              />
            )}

            {/* Pattern-by-Pattern Hand Comparison */}
            {handComparison.patterns.length > 0 && (
              <section className="band">
                <div className="section-head">
                  <h3>Which hand handles each pattern better</h3>
                  <span className="grow" />
                  <span className="faint xs">≥ 10 notes per hand · click row to inspect in Replay Studio</span>
                </div>
                <table className="table">
                  <thead>
                    <tr>
                      <th>Pattern</th>
                      <th className="r">Left acc (MAD)</th>
                      <th className="r">Right acc (MAD)</th>
                      <th className="r">Misses (L / R)</th>
                      <th className="r">Stronger</th>
                    </tr>
                  </thead>
                  <tbody>
                    {handComparison.patterns.map((p) => (
                      <tr key={p.key} className="click" onClick={() => focusPatternInStudio(p.tagBit)}>
                        <td>
                          <span style={{ fontWeight: 500 }}>{p.label}</span>{" "}
                          <span className="faint xs mono">({p.leftN} / {p.rightN})</span>
                        </td>
                        <td className="r mono">
                          <span style={{ fontWeight: p.better === "left" ? 600 : 400, color: p.better === "left" ? "var(--green)" : "var(--text)" }}>
                            {p.leftAcc.toFixed(1)}%
                          </span>{" "}
                          <span className="faint xs">({fmtNum(p.leftMad)} ms)</span>
                        </td>
                        <td className="r mono">
                          <span style={{ fontWeight: p.better === "right" ? 600 : 400, color: p.better === "right" ? "var(--green)" : "var(--text)" }}>
                            {p.rightAcc.toFixed(1)}%
                          </span>{" "}
                          <span className="faint xs">({fmtNum(p.rightMad)} ms)</span>
                        </td>
                        <td className="r mono faint">{p.leftMiss} / {p.rightMiss}</td>
                        <td className="r">
                          <span className={`state-tag ${p.better === "even" ? "" : "good"}`}>
                            {p.better === "left" ? "Left" : p.better === "right" ? "Right" : "Even"}
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </section>
            )}

            {/* Same-Hand LN+Tap Finger Independence summary if measured */}
            {a.co_hold && a.co_hold.co_onset_same_hand.n >= 3 && (
              <section className="band">
                <div className="section-head">
                  <h3>Same-hand finger independence (LN + tap)</h3>
                  <span className="grow" />
                  <KindTag k="measured" />
                </div>
                <p className="muted small" style={{ margin: 0, lineHeight: 1.5 }}>
                  On simultaneous same-hand LN+tap chords, the tap finger stayed co-held{" "}
                  <b className="mono" style={{ color: a.co_hold.co_onset_same_hand.co_hold_rate >= 0.4 ? "var(--pink)" : "var(--green)" }}>
                    {Math.round(a.co_hold.co_onset_same_hand.co_hold_rate * 100)}%
                  </b>{" "}
                  of the time ({a.co_hold.co_onset_same_hand.co_held}/{a.co_hold.co_onset_same_hand.n}, median dwell{" "}
                  <span className="mono">{Math.round(a.co_hold.co_onset_same_hand.median_dwell_ms)} ms</span>)
                  {a.co_hold.co_onset_opp_hand.n >= 3
                    ? ` vs ${Math.round(a.co_hold.co_onset_opp_hand.co_hold_rate * 100)}% on opposite-hand chords (${a.co_hold.co_onset_opp_hand.co_held}/${a.co_hold.co_onset_opp_hand.n}).`
                    : "."}
                </p>
              </section>
            )}
          </div>
        )
      ) : tab === "replay" ? (
        /* ================================================================
           VIEW 2: DAW REPLAY STUDIO
           ================================================================ */
        <ReplayStudio
          events={ev}
          sections={a.sections}
          patternRules={d.pattern_rules}
          game={play.game}
          rate={rate}
          windows={windows}
          keyCount={keyCount || ev.reduce((width, event) => Math.max(width, event.lane), 1)}
          laneKeys={laneKeys}
          playheadMs={playheadMs}
          onPlayheadChange={setPlayheadMs}
          selection={selection}
          onSelectionChange={setSelection}
          selectedIdx={selectedIdx}
          onSelectEvent={setSelectedIdx}
          filter={filter}
          onFilterChange={setFilter}
          onClipSection={play.chart_id && !isOsu(play.game) ? clipSection : undefined}
          clipping={clipping}
          hardestSection={hardestSection}
        />
      ) : (
        /* ================================================================
           VIEW 4: TECHNICAL — Expandable Evidence & Measurement Inspector
           ================================================================ */
        <div className="stack" style={{ gap: 6 }}>
          <div className="row wrap" style={{ justifyContent: "space-between", gap: 10, marginBottom: 4 }}>
            <span className="muted small">Expand any evidence layer to inspect raw estimators, per-lane tables, and replay metadata.</span>
            <span className="faint xs mono">Analysis {d.analysis_version} · {d.plays_on_chart} play(s) of this chart</span>
          </div>

          <DisclosureLayer
            title="Validation & primary measurements"
            meta={a.head_median_ci ? fmtCi(a.head_median_ci) : fmtMs(a.heads.median)}
            defaultOpen
          >
            <div className="stack" style={{ gap: 16 }}>
              {populations && (
                <section className="band">
                  <div className="section-head">
                    <h3>Primary measurements</h3>
                    <span className="grow" />
                    <KindTag k="measured" />
                  </div>
                  <TelemetryStrip
                    items={[
                      { label: "Median error", value: fmtMs(a.heads.median), sub: fmtCi(a.head_median_ci) },
                      { label: "Spread (MAD)", value: `${fmtNum(a.heads.mad)} ms`, sub: urVal != null ? `UR ${fmtNum(urVal, 1)}` : undefined },
                      { label: "Note heads", value: populations.noteHeads.toLocaleString(), sub: `${populations.lnReleases.toLocaleString()} LN releases` },
                      { label: "Misses", value: populations.misses.toLocaleString(), sub: `${populations.recordedTotal.toLocaleString()} total judgements` },
                    ]}
                  />
                  <div style={{ marginTop: 14, paddingTop: 12, borderTop: "1px solid var(--line)" }}>
                    <table className="table metric-table">
                      <thead>
                        <tr>
                          <th>Secondary estimator</th>
                          <th className="r">Value</th>
                          <th>Interpretation</th>
                        </tr>
                      </thead>
                      <tbody>
                        <tr>
                          <td>Sₙ scale (Rousseeuw–Croux)</td>
                          <td className="r mono">{a.heads.sn != null && Number.isFinite(a.heads.sn) ? `${fmtNum(a.heads.sn)} ms` : "—"}</td>
                          <td className="muted small">Robust pairwise dispersion (58% Gaussian efficiency)</td>
                        </tr>
                        <tr>
                          <td>Standard deviation / Mean</td>
                          <td className="r mono">{fmtNum(a.heads.sd)} ms / {fmtMs(a.heads.mean)}</td>
                          <td className="muted small">90% range: {fmtNum(a.heads.p05, 0)} … {fmtNum(a.heads.p95, 0)} ms · Outliers (&gt;3 MAD): {fmtPct(a.heads.outlier_frac * 100, 1)}</td>
                        </tr>
                        <tr>
                          <td>MA ratio (Marvelous : Perfect)</td>
                          <td className="r mono">{maRatioText}</td>
                          <td className="muted small">{marvCount.toLocaleString()} Marv · {perfCount.toLocaleString()} Perf</td>
                        </tr>
                        <tr>
                          <td>Lag-1 autocorrelation</td>
                          <td className="r mono">{fmtNum(a.lag1_autocorr, 2)}</td>
                          <td className="muted small">
                            {Number.isFinite(a.lag1_autocorr)
                              ? a.lag1_autocorr > 0.3 ? "Slow phase correction / drift"
                              : a.lag1_autocorr < -0.15 ? "Over-correcting alternating hits"
                              : "Steady phase lock (Vorberg–Wing)"
                              : "—"}
                          </td>
                        </tr>
                        {a.drift && (
                          <tr>
                            <td>Drift (Newey–West HAC)</td>
                            <td className="r mono">{a.drift.slope_ms_per_min >= 0 ? "+" : ""}{a.drift.slope_ms_per_min.toFixed(1)} ms/min</td>
                            <td className="muted small">|t| = {Math.abs(a.drift.t).toFixed(1)} (Bartlett autocorrelation-consistent SE)</td>
                          </tr>
                        )}
                      </tbody>
                    </table>
                  </div>
                  {v && (
                    <div className="xs mono faint" style={{ marginTop: 12 }}>
                      Recorded {JUDGEMENTS.map((j) => v.validation.recorded[j]).join("/")} · Rebuilt{" "}
                      {JUDGEMENTS.map((j) => v.validation.reconstructed[j]).join("/")}
                      {v.validation.notes.length > 0 && ` · ${v.validation.notes.join(" ")}`}
                    </div>
                  )}
                </section>
              )}

              <section className="open-section">
                <div className="section-head">
                  <h3>Statistically controlled observations</h3>
                  <span className="grow" />
                  <span className="faint xs">Benjamini–Hochberg FDR (q = 0.05) · ≥ 30 hits</span>
                </div>
                {a.insights.length === 0 ? (
                  <div className="muted small">Nothing stood out significantly above your baseline in this play.</div>
                ) : (
                  <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(340px, 1fr))", gap: 16 }}>
                    {a.insights.map((i) => <InsightView key={i.key} i={i} />)}
                  </div>
                )}
              </section>
            </div>
          </DisclosureLayer>

          <DisclosureLayer
            title="Lanes, hands & pattern breakdown"
            meta={`${a.lanes.length} lanes · ${a.patterns.length} patterns`}
          >
            <div className="stack" style={{ gap: 16 }}>
              <div className="grid" style={{ gridTemplateColumns: "minmax(0, 0.85fr) minmax(0, 1.15fr)" }}>
                <div className="band">
                  <div className="section-head">
                    <h3>Lanes &amp; hand balance</h3>
                    <span className="grow" />
                    <span className="faint xs">spread vs other lanes</span>
                  </div>
                  <GroupTable
                    groups={a.lanes.map((g) => {
                      const lid = Number(g.key.split(":")[1]);
                      return Number.isFinite(lid) ? { ...g, label: laneName(lid) } : g;
                    })}
                    showRule={false}
                  />
                  {a.hands && a.hands.length >= 2 && (
                    <>
                      <hr className="soft" />
                      <div className="faint xs" style={{ marginBottom: 6 }}>Hand balance (standard split layout)</div>
                      <GroupTable groups={a.hands} showRule={false} />
                    </>
                  )}
                  <div className="faint xs" style={{ marginTop: 10 }}>
                    {laneKeys.length > 0
                      ? `Keys: ${laneKeys.join(" · ")}`
                      : "Connect Quaver or set key layout in Games & Devices to see your keys here."}
                  </div>
                </div>

                <div className="band">
                  <div className="section-head">
                    <h3>Core patterns</h3>
                    <span className="grow" />
                    <span className="faint xs">click any row to filter Replay Studio</span>
                  </div>
                  <GroupTable
                    groups={corePatterns}
                    showRule
                    onRowClick={(k) => {
                      const meta = ruleByKey.get(k);
                      if (meta) focusPatternInStudio(meta.bit);
                    }}
                  />
                </div>
              </div>

              <div className="band">
                <div className="section-head">
                  <h3>Extended VSRG patterns</h3>
                  <span className="grow" />
                  <span className="faint xs">{advPatterns.length} detected · click to inspect in Replay Studio</span>
                </div>
                {advPatterns.length === 0 ? (
                  <div className="faint small">No extended technical patterns (flams, gallops, running man, anchors, shields) were detected in this play.</div>
                ) : (
                  <GroupTable
                    groups={advPatterns}
                    showRule
                    categoryFor={(k) => ruleByKey.get(k)?.category}
                    onRowClick={(k) => {
                      const meta = ruleByKey.get(k);
                      if (meta) focusPatternInStudio(meta.bit);
                    }}
                  />
                )}
              </div>

              <div className="band">
                <div className="section-head"><h3>By note density</h3></div>
                <GroupTable groups={a.density} showRule={false} compact />
              </div>
            </div>
          </DisclosureLayer>

          <DisclosureLayer
            title="Sections, thirds & long-note releases"
            meta={`${a.sections.length} sections${a.ln_count > 0 ? ` · ${a.ln_count} LNs` : ""}`}
          >
            <div className="stack" style={{ gap: 16 }}>
              <div className="band">
                <div className="section-head">
                  <h3>10-second section breakdown</h3>
                  <span className="grow" />
                  <span className="faint xs">click any bar to focus in Replay Studio</span>
                </div>
                <div style={{ display: "flex", gap: 3, alignItems: "flex-end", height: 84 }}>
                  {a.sections.map((s, i) => {
                    const acc = Number.isFinite(s.accuracy) ? s.accuracy : 0;
                    const hue = Number.isFinite(s.mad) ? Math.max(0, 140 - s.mad * 3) : 0;
                    return (
                      <button
                        key={i}
                        type="button"
                        title={`${fmtTime(s.start_ms, rate)}: ${fmtPct(acc)} acc, spread ${fmtNum(s.mad)} ms, ${s.n_miss} misses, ${fmtNum(s.nps)} nps`}
                        onClick={() => {
                          setSelection({ startMs: s.start_ms, endMs: s.end_ms });
                          setPlayheadMs(s.start_ms);
                          nav.setSessionTab("replay");
                        }}
                        style={{
                          flex: 1,
                          height: `${Math.max(6, acc)}%`,
                          borderRadius: 2,
                          border: 0,
                          padding: 0,
                          cursor: "pointer",
                          background: `hsl(${276 - hue / 2} 44% ${44 + hue / 6}%)`,
                          opacity: s.n_hits + s.n_miss === 0 ? 0.2 : 0.9,
                        }}
                      />
                    );
                  })}
                </div>
              </div>

              <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)" }}>
                <div className="band">
                  <div className="section-head"><h3>Across the song (thirds)</h3></div>
                  <GroupTable groups={a.thirds} showRule={false} compact />
                  {a.chord_spread.n > 0 && (
                    <div className="faint xs" style={{ marginTop: 10 }}>
                      Chord sync: median {fmtNum(a.chord_spread.median)} ms between first and last key ({a.chord_spread.n} chords).
                    </div>
                  )}
                </div>

                <div className="band">
                  <div className="section-head"><h3>Long-note releases</h3></div>
                  {a.ln_count === 0 ? (
                    <div className="muted small">No long notes were judged in this play.</div>
                  ) : (
                    <>
                      <TelemetryStrip
                        compact
                        items={[
                          { label: "Median release", value: fmtMs(a.releases.median), sub: fmtCi(a.release_median_ci) },
                          { label: "Release spread", value: `${fmtNum(a.releases.mad)} ms` },
                          { label: "Early releases", value: `${a.early_releases}/${a.ln_count}` },
                          { label: "Held too long", value: String(a.held_too_long) },
                        ]}
                      />
                      {a.releases.n > 0 && (
                        <div style={{ marginTop: 12 }}>
                          <ErrorHistogram h={a.release_histogram} windows={windows.map((x) => x * 1.5)} median={a.releases.median} height={116} rate={rate} />
                        </div>
                      )}
                    </>
                  )}
                </div>
              </div>

              {a.co_hold &&
                (a.co_hold.co_onset_same_hand.n +
                  a.co_hold.co_onset_opp_hand.n +
                  a.co_hold.mid_hold_same_hand.n +
                  a.co_hold.mid_hold_opp_hand.n >
                  0) && (
                  <div className="band">
                    <div className="section-head">
                      <h3>LN + Tap finger independence (key dwell)</h3>
                      <span className="grow" />
                      <KindTag k="measured" />
                    </div>
                    <div className="faint xs" style={{ marginBottom: 10 }}>
                      Measures how often a regular tap note overlapping an active long note (≥ 220 ms left) stays held down with the LN finger.
                      {a.co_hold.baseline_n > 0 && Number.isFinite(a.co_hold.baseline_tap_dwell_ms) && (
                        <>
                          {" "}Normal isolated tap dwell: <span className="mono">{Math.round(a.co_hold.baseline_tap_dwell_ms)} ms</span> median
                          {Number.isFinite(a.co_hold.baseline_p90_dwell_ms) && <> (p90 <span className="mono">{Math.round(a.co_hold.baseline_p90_dwell_ms)} ms</span>)</>}
                          {" "}across {a.co_hold.baseline_n.toLocaleString()} taps · co-hold threshold <span className="mono">{Math.round(a.co_hold.threshold_ms)} ms</span>.
                        </>
                      )}
                    </div>
                    <table className="table">
                      <thead>
                        <tr>
                          <th>Overlap type</th>
                          <th className="r">Events</th>
                          <th className="r">Co-held</th>
                          <th className="r">Median tap dwell</th>
                          <th className="r">Median LN left</th>
                        </tr>
                      </thead>
                      <tbody>
                        {[
                          { label: "Same-hand co-onset (±25 ms)", b: a.co_hold.co_onset_same_hand },
                          { label: "Opposite-hand co-onset (±25 ms)", b: a.co_hold.co_onset_opp_hand },
                          { label: "Same-hand mid-hold tap", b: a.co_hold.mid_hold_same_hand },
                          { label: "Opposite-hand mid-hold tap", b: a.co_hold.mid_hold_opp_hand },
                        ]
                          .filter((row) => row.b.n > 0)
                          .map(({ label, b }) => {
                            const pct = b.co_hold_rate * 100;
                            const color =
                              pct >= 40 ? "var(--pink)" : pct <= 20 ? "var(--green)" : "var(--text)";
                            return (
                              <tr key={label}>
                                <td>{label}</td>
                                <td className="r mono">{b.n}</td>
                                <td className="r mono" style={{ color, fontWeight: 600 }}>
                                  {pct.toFixed(0)}% <span className="faint" style={{ fontWeight: 400 }}>({b.co_held}/{b.n})</span>
                                </td>
                                <td className="r mono">{Number.isFinite(b.median_dwell_ms) ? `${Math.round(b.median_dwell_ms)} ms` : "—"}</td>
                                <td className="r mono faint">{Number.isFinite(b.median_ln_remaining_ms) ? `${Math.round(b.median_ln_remaining_ms)} ms` : "—"}</td>
                              </tr>
                            );
                          })}
                      </tbody>
                    </table>
                  </div>
                )}
            </div>
          </DisclosureLayer>

          <DisclosureLayer
            title="Session metadata, tags & device profile"
            meta={`Play #${play.id}`}
          >
            <div className="band">
              <div className="section-head">
                <h3>Session metadata</h3>
                <span className="grow" />
                <span className="faint xs mono">Play #{play.id}</span>
              </div>
              <div className="row wrap">
                <span className="muted small">Tags</span>
                <input
                  className="input"
                  style={{ flex: 1, minWidth: 200 }}
                  value={tags}
                  placeholder="e.g. warm-up, tired, new keyboard"
                  onChange={(e) => setTags(e.target.value)}
                />
                <button
                  type="button"
                  className="btn"
                  onClick={async () => {
                    try {
                      await api.updatePlay({ id: play.id, tags });
                      nav.toast("Tags saved");
                      reload();
                    } catch (err) {
                      nav.toast(String(err), "err");
                    }
                  }}
                >
                  Save tags
                </button>
                <span className="muted small">Device</span>
                <select
                  className="input"
                  value={play.device_profile_id ?? ""}
                  onChange={async (e) => {
                    try {
                      await api.updatePlay({ id: play.id, device_profile_id: e.target.value ? Number(e.target.value) : null });
                      reload();
                    } catch (err) {
                      nav.toast(String(err), "err");
                    }
                  }}
                >
                  <option value="">Unknown</option>
                  {devices.map((dv) => <option key={dv.id} value={dv.id!}>{dv.name}</option>)}
                </select>
              </div>
              {chart?.path && <div className="faint xs mono" style={{ marginTop: 10 }}>{chart.path}</div>}
            </div>
          </DisclosureLayer>
        </div>
      )}
    </div>
  );
}

function HandPanelCard({
  hand,
  isWinner,
  game,
  onSelectLane,
}: {
  hand: HandDetail;
  isWinner: boolean;
  game?: GameId | null;
  onSelectLane: (lane: number) => void;
}) {
  return (
    <section
      className="band"
      style={isWinner ? { borderColor: "rgba(143, 209, 166, 0.38)" } : undefined}
      aria-label={hand.label}
    >
      <div className="section-head" style={{ marginBottom: 10 }}>
        <div>
          <h3 style={{ margin: 0 }}>{hand.label}</h3>
          <div className="faint xs mono" style={{ marginTop: 2 }}>
            {hand.laneLabels.join(" · ")}
          </div>
        </div>
        <span className="grow" />
        {isWinner && <span className="state-tag good">Stronger hand</span>}
      </div>

      <TelemetryStrip
        compact
        items={[
          {
            label: "Accuracy",
            value: Number.isFinite(hand.accuracy) ? `${hand.accuracy.toFixed(2)}%` : "—",
            sub: `${hand.nHits.toLocaleString()} hits`,
          },
          {
            label: "Spread (MAD)",
            value: Number.isFinite(hand.mad) ? `${fmtNum(hand.mad)} ms` : "—",
            sub: hand.ur != null ? `UR ${fmtNum(hand.ur, 1)}` : undefined,
          },
          {
            label: "Median bias",
            value: <SignedTimingGauge value={hand.median} span={40} width={92} />,
            sub: `${Math.round(hand.earlyPct)}% early / ${Math.round(hand.latePct)}% late`,
          },
          {
            label: "Misses",
            value: String(hand.nMiss),
            tone: hand.nMiss === 0 ? "good" : hand.missRate >= 0.05 ? "bad" : "default",
            sub: `${(hand.missRate * 100).toFixed(1)}% miss rate`,
          },
        ]}
      />

      {hand.counts.some((c) => c > 0) && (
        <div style={{ marginTop: 12, paddingTop: 10, borderTop: "1px solid var(--line)" }}>
          <JudgementBar counts={hand.counts} game={game} compact />
        </div>
      )}

      {hand.lanes.length > 0 && (
        <div style={{ marginTop: 12, paddingTop: 10, borderTop: "1px solid var(--line)" }}>
          <div className="faint xs" style={{ marginBottom: 6 }}>
            Per-lane breakdown (click to inspect in Replay Studio)
          </div>
          <table className="table">
            <thead>
              <tr>
                <th>Lane</th>
                <th className="r">Acc</th>
                <th className="r">Spread</th>
                <th className="r">Median</th>
                <th className="r">Miss</th>
              </tr>
            </thead>
            <tbody>
              {hand.lanes.map((l) => (
                <tr key={l.lane} className="click" onClick={() => onSelectLane(l.lane)}>
                  <td style={{ fontWeight: 500 }}>{l.label}</td>
                  <td className="r mono">{Number.isFinite(l.accuracy) ? `${l.accuracy.toFixed(1)}%` : "—"}</td>
                  <td className="r mono">{Number.isFinite(l.mad) ? `${fmtNum(l.mad)} ms` : "—"}</td>
                  <td className="r mono">{Number.isFinite(l.median) ? fmtMs(l.median) : "—"}</td>
                  <td className="r mono">{l.nMiss}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

function GroupTable({
  groups,
  showRule,
  compact,
  categoryFor,
  onRowClick,
}: {
  groups: GroupStats[];
  showRule: boolean;
  compact?: boolean;
  categoryFor?: (key: string) => string | undefined;
  onRowClick?: (key: string) => void;
}) {
  if (groups.length === 0) return <div className="muted small">Nothing to show.</div>;
  return (
    <table className="table">
      <thead>
        <tr>
          <th>{compact ? "" : "Group"}</th>
          <th className="r">Hits</th>
          <th className="r">Spread</th>
          {!compact && <th style={{ width: 120 }}>Spread vs rest</th>}
          {!compact && <th className="r">Median</th>}
          <th className="r">Miss</th>
        </tr>
      </thead>
      <tbody>
        {groups.map((g) => {
          const cat = categoryFor?.(g.key);
          return (
            <tr
              key={g.key}
              className={onRowClick ? "click" : undefined}
              title={showRule ? g.rule : undefined}
              onClick={onRowClick ? () => onRowClick(g.key) : undefined}
            >
              <td>
                <div className="row" style={{ gap: 6 }}>
                  <span>{g.label}</span>
                  {cat && <span className="faint xs">{cat}</span>}
                </div>
                {showRule && <div className="faint xs">{g.rule}</div>}
              </td>
              <td className="r mono">{g.n_hits}</td>
              <td className="r mono">{g.n_hits ? `${fmtNum(g.summary.mad)}` : "—"}</td>
              {!compact && <td><CiTrack ci={g.spread_vs_rest} span={15} /></td>}
              {!compact && <td className="r mono">{g.n_hits ? fmtMs(g.summary.median) : "—"}</td>}
              <td className="r mono">{(g.miss_rate * 100).toFixed(0)}%</td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
