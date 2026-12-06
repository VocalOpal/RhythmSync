import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useId, useRef, useState, type ReactNode, type Ref } from "react";
import { Sparkline } from "../charts/charts";
import { ExperimentSetup } from "../components/ExperimentsCard";
import { IArrow, ICheck, IClose, ILoop, IPlay, IProgress, ISync, ITarget } from "../components/Icons";
import {
  CiTrack,
  Cover,
  Empty,
  ErrorNote,
  InsightView,
  KindTag,
  Loading,
  OverflowMenu,
  SubNav,
  TelemetryStrip,
  useLoad,
  useNav,
  type TrainingView,
} from "../components/ui";
import {
  api,
  type DifficultyZone,
  type ExperimentTargetChart,
  type Exercise,
  type Phase,
  type PlannedItem,
  type PlannedPlaylist,
  type PlaylistSlotKey,
  type Suggestion,
  type TrainingCoachResponse,
  type Weakness,
  type WeaknessItem,
} from "../lib/api";
import { fmtCi, fmtDate, fmtDateTime, fmtNum, fmtTime, suggestNextRate } from "../lib/format";
import { guidesForDrill, HAND_SAFETY_NOTE, VIDEO_GUIDES, type GuideCategory, type VideoGuide } from "../lib/guides";
import { describeReport } from "../lib/importing";
import { arrangePicks, loadPickSort, PICK_SORTS, patternOptions, savePickSort, type PickSort } from "../lib/picks";

/** Play a soft, non-startling chime when a rest timer finishes. */
function playRestDoneChime() {
  try {
    const ctx = new AudioContext();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(587.33, ctx.currentTime);
    osc.frequency.setValueAtTime(880, ctx.currentTime + 0.11);
    gain.gain.setValueAtTime(0.08, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 0.35);
    osc.connect(gain).connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.36);
    setTimeout(() => ctx.close().catch(() => {}), 500);
  } catch {
    // Ignore if audio is blocked
  }
}

const SLOT_DISPLAY = {
  todays_session: { label: "Today's picks", path: "M3 5h14v12H3zM3 8h14M7 3v4m6-4v4m-6 5h2m2 0h2" },
  warm_up: { label: "Comfort Zone", path: "M10 2c1 4 5 5 5 10a5 5 0 0 1-10 0c0-2 1-4 3-6 0 2 1 3 2 3 1-2 1-5 0-7Z" },
  weakness_training: { label: "Targeted Training", path: "M16 10a6 6 0 1 1-6-6m3 6a3 3 0 1 1-3-3m0 3 6-6m-3 0h3v3" },
  push_limits: { label: "The Razor's Edge", path: "m3 15 5-5 3 3 6-8m-5 0h5v5" },
  breakthrough: { label: "Breakthrough", path: "M10 3v14m0-14-4 4m4-4 4 4M4 17h12" },
  progress_validation: { label: "Progress Validation", path: "M4 10.5 8 14.5 16 6.5M3 5h14" },
  stamina: { label: "Stamina", path: "m11 2-7 9h5l-1 7 8-10h-6z" },
  sight_reading: { label: "Sight-reading", path: "M2 10s3-5 8-5 8 5 8 5-3 5-8 5-8-5-8-5Zm10 0a2 2 0 1 0-4 0 2 2 0 0 0 4 0Z" },
  accuracy_training: { label: "Accuracy", path: "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-10 0 2 2 4-4" },
  skillset_exploration: { label: "Exploration", path: "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM13 7l-2 4-4 2 2-4z" },
  rate_push: { label: "Rate push", path: "m3 5 6 5-6 5zM10 5l6 5-6 5z" },
  experiments: { label: "Experimental", path: "M7 3h6M8 3v4.5L4.5 14a2 2 0 0 0 1.7 3h7.6a2 2 0 0 0 1.7-3L12 7.5V3M6.5 12h7" },
} satisfies Record<PlaylistSlotKey, { label: string; path: string }>;

const SESSION_PHASES = [
  { label: "Comfort Zone", slot: "warm_up", roles: ["warm_up"], cue: "Ease in and reinforce clean timing." },
  { label: "Targeted Training", slot: "weakness_training", roles: ["weakness"], cue: "Address demonstrated weaknesses." },
  { label: "The Razor's Edge", slot: "push_limits", roles: ["push"], cue: "Challenge your multidimensional ceiling." },
  { label: "Breakthrough", slot: "breakthrough", roles: ["reach"], cue: "Unfamiliar stretch candidates slightly past frontier." },
  { label: "Sight-reading", slot: "sight_reading", roles: ["sight_read"], cue: "Read charts you haven't played recently." },
  { label: "Stamina", slot: "stamina", roles: ["stamina"], cue: "Hold your timing through longer sections." },
  { label: "Accuracy", slot: "accuracy_training", roles: ["accuracy"], cue: "Settle into clean, consistent timing." },
] satisfies { label: string; slot: PlaylistSlotKey; roles: string[]; cue: string }[];

const PUSH_OPTIONS = [
  { label: "Gentle", value: -0.5 },
  { label: "Balanced", value: 0 },
  { label: "Push", value: 0.5 },
  { label: "Stretch", value: 1 },
];

const TARGET_ACC_OPTIONS: { label: string; value: number | null }[] = [
  { label: "Auto target", value: null },
  { label: "88% acc", value: 88 },
  { label: "90% acc", value: 90 },
  { label: "92% acc", value: 92 },
  { label: "94% acc", value: 94 },
  { label: "96% acc", value: 96 },
];

function fmtDiff(gd?: number | null) {
  if (gd == null || !Number.isFinite(gd) || gd <= 0) return null;
  return gd >= 10 ? gd.toFixed(1) : gd.toFixed(2);
}

function diffRangeText(items: PlannedItem[]) {
  const diffs = items
    .map((item) => item.game_difficulty)
    .filter((d): d is number => d != null && Number.isFinite(d) && d > 0);
  if (!diffs.length) return null;
  const lo = Math.min(...diffs);
  const hi = Math.max(...diffs);
  const f = (v: number) => (v >= 10 ? v.toFixed(1) : v.toFixed(1));
  return lo.toFixed(1) === hi.toFixed(1) ? `Diff ${f(lo)}` : `Diff ${f(lo)}–${f(hi)}`;
}

const ZONE_TEXT: Record<DifficultyZone, string> = {
  comfort: "Comfort",
  reinforce: "Reinforce",
  razors_edge: "Razor's Edge",
  breakthrough: "Breakthrough",
  overwhelming: "Overwhelming",
};

function playlistMinutes(items: PlannedItem[]) {
  const duration = items.reduce((total, item) => total + item.length_ms / item.rate, 0);
  return duration > 0 ? Math.max(1, Math.round(duration / 60_000)) : 0;
}

function SlotIcon({ slot }: { slot: PlaylistSlotKey }) {
  return (
    <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={SLOT_DISPLAY[slot].path} />
    </svg>
  );
}

export function Training() {
  const nav = useNav();
  const view = nav.views.training;
  const setView = (v: TrainingView) => nav.setView("training", v);

  const [keyCount, setKeyCount] = useState<number | undefined>(undefined);
  const [pushBias, setPushBias] = useState<number>(0);
  const [targetAccOverride, setTargetAccOverride] = useState<number | null>(null);
  // undefined = the backend's daily seed, so picks rotate day to day; "Swap picks" re-rolls.
  const [seed, setSeed] = useState<number | undefined>(undefined);
  const [activeSlot, setActiveSlot] = useState<PlaylistSlotKey>("todays_session");
  const [pickSort, setPickSortState] = useState<PickSort>(loadPickSort);
  const [pickPattern, setPickPattern] = useState<string | null>(null);
  const setPickSort = (sort: PickSort) => {
    setPickSortState(sort);
    savePickSort(sort);
  };
  const [drillTab, setDrillTab] = useState<"active" | "suggested" | "history">("active");
  const playlistBanner = useRef<HTMLElement>(null);

  const coachLoad = useLoad(
    async () => ({
      requestedKeyCount: keyCount,
      coach: await api.getTrainingCoach({
        key_count: keyCount,
        push_bias: pushBias,
        target_acc: targetAccOverride,
        include_rate_push: true,
        seed,
      }),
    }),
    [nav.version, keyCount, pushBias, targetAccOverride, seed],
  );
  const coach = coachLoad.data?.requestedKeyCount === keyCount ? coachLoad.data?.coach ?? null : null;
  const shownKeyCount = coach ? coach.key_count || undefined : keyCount;
  const drillsLoad = useLoad(
    () => Promise.all([api.getWeaknesses(shownKeyCount), api.listExercises(), api.listQuaverClips()]),
    [nav.version, shownKeyCount],
  );
  const [busy, setBusy] = useState(false);

  if (drillsLoad.error) return <div className="page-inner"><ErrorNote error={drillsLoad.error} /></div>;
  if (!drillsLoad.data) return <Loading />;

  const [w, exercises, clips] = drillsLoad.data;
  const activeKeyCount = shownKeyCount ?? w.key_count ?? undefined;
  const drillsMatchMode = activeKeyCount === (w.key_count ?? undefined);
  const modeExercises = exercises.filter((e) => e.key_count == null || e.key_count === activeKeyCount);
  const active = modeExercises.filter((e) => e.status === "active");
  const currentDrill = active.find((e) => e.key_count === activeKeyCount);
  const done = modeExercises.filter((e) => e.status !== "active");

  const reloadAll = () => {
    drillsLoad.reload();
    coachLoad.reload();
  };

  const playChart = async (chart: Pick<ExperimentTargetChart, "chart_id" | "map_id" | "mapset_id" | "title">) => {
    try {
      const res = await api.launchInQuaver({
        chartId: chart.chart_id ?? undefined,
        mapId: chart.map_id ?? undefined,
        mapsetId: chart.mapset_id ?? undefined,
      });
      nav.toast(res.mode === "app_only" ? `Opened Quaver — search "${chart.title}"` : `Opening ${chart.title} in Quaver…`);
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const syncQuaver = async () => {
    setBusy(true);
    try {
      const r = await api.scanQuaver();
      nav.toast(describeReport(r));
      nav.bump();
      reloadAll();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const cleanAllClips = async () => {
    setBusy(true);
    try {
      const r = await api.cleanupQuaverClips({ syncFirst: true });
      const parts = [
        r.synced_plays > 0 ? `synced ${r.synced_plays} new ${r.synced_plays === 1 ? "play" : "plays"}` : null,
        `removed ${r.removed_folders} ${r.removed_folders === 1 ? "clip" : "clips"} from Quaver`,
        r.skipped_in_use.length > 0 ? `${r.skipped_in_use.length} currently open in Quaver` : null,
      ].filter(Boolean);
      nav.toast(parts.join(" · "));
      nav.bump();
      reloadAll();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const quickStart = async (
    wk: Weakness,
    opts?: { rate?: number | null; reps?: number; rest?: number; notes?: string; chartId?: number | null },
  ) => {
    setBusy(true);
    try {
      await api.createExercise({
        weakness_key: wk.key,
        rate: opts?.rate ?? null,
        target_reps: opts?.reps ?? 5,
        rest_seconds: opts?.rest ?? 60,
        notes: opts?.notes ?? "",
        chart_id: opts?.chartId ?? null,
      }, activeKeyCount ?? w.key_count ?? undefined);
      nav.toast(`Started drill: ${wk.template?.title ?? wk.title}`);
      setDrillTab("active");
      setView("drills");
      drillsLoad.reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const topCandidate =
    w.weaknesses.find(
      (item) =>
        item.weakness.template &&
        !item.needs_retest &&
        !active.some((a) => a.key_count === w.key_count && a.weakness_key === item.weakness.key),
    ) ?? null;
  const allDrillsRecentlyDone =
    topCandidate == null &&
    active.length === 0 &&
    w.weaknesses.some((item) => item.weakness.template && item.needs_retest);
  const otherWeaknesses = w.weaknesses.filter((item) => item !== topCandidate || active.length > 0);
  const weakSkill = coach?.model.skills.find((s) => s.skill === coach.model.weakest_skill);
  const weakestLabel = weakSkill?.label ?? coach?.model.weakest_skill ?? null;

  const subItems: { id: TrainingView; label: string; count?: number | null }[] = [
    { id: "today", label: "Today's session" },
    { id: "playlists", label: "Playlists", count: coach?.plan.playlists.length ?? null },
    { id: "drills", label: "Drills", count: active.length || (drillsMatchMode ? w.weaknesses.length : 0) || null },
    { id: "guides", label: "Guides", count: VIDEO_GUIDES.length },
  ];

  return (
    <div className="page-inner">
      <header className="page-header">
        <div className="page-header-copy">
          <div className="meta-line" style={{ marginBottom: 4 }}>
            {nav.settings.auto_sync_quaver !== "0" && (
              <span className="live-dot-label on"><i aria-hidden="true" />Live sync connected</span>
            )}
            {coach && (
              <>
                {nav.settings.auto_sync_quaver !== "0" && <span className="sep">·</span>}
                <span className="mono">{coach.catalog_count.toLocaleString()} indexed charts</span>

              </>
            )}
          </div>
          <h1 className="page-title">Practice</h1>
          {(activeKeyCount ?? w.key_count) ? <span className="kind-tag mono" aria-label="Active key mode">{activeKeyCount ?? w.key_count}K</span> : null}
          <p className="page-sub">Structured daily sessions, adaptive Quaver playlists, surgical section drills, and technique guides.</p>
        </div>
        <div className="page-header-actions">
          {coachLoad.data && coachLoad.data.coach.available_key_counts.length > 1 && (
            <select className="input" aria-label="Key mode" value={activeKeyCount ?? ""} onChange={(e) => setKeyCount(Number(e.target.value))}>
              {coachLoad.data.coach.available_key_counts.map((kc) => <option key={kc} value={kc}>{kc}K</option>)}
            </select>
          )}
          <button type="button" className="btn" disabled={busy} onClick={() => void syncQuaver()}>
            <ISync /> Sync replays
          </button>
          <OverflowMenu
            label="More"
            items={[
              ...(clips.length > 0
                ? [{ id: "clean", label: `Clean ${clips.length} drill clip${clips.length === 1 ? "" : "s"}`, disabled: busy, onSelect: () => void cleanAllClips() }]
                : []),
              { id: "experiments", label: "Experiments (Research Lab)", onSelect: () => nav.go("research", undefined, "experiments") },
              { id: "validation", label: "Model validation (Research Lab)", onSelect: () => nav.go("research", undefined, "validation") },
              { id: "skills", label: "Open Skill profile", onSelect: () => nav.go("progress", undefined, "skills") },
            ]}
          />
        </div>
      </header>

      <SubNav items={subItems} active={view} onSelect={setView} label="Training views" />

      {/* ============================================================
          SUB-VIEW 1: TODAY (Focused daily action plan)
          ============================================================ */}
      {view === "today" && (
        <div className="stack" style={{ gap: 20 }}>
          {coach && (
            <section className="band" aria-label="Training profile summary">
              <TelemetryStrip
                items={[
                  coach.model.typical_clear_diff != null
                    ? {
                        label: "Cleared level",
                        value: `${coach.model.typical_clear_diff.toFixed(1)} diff`,
                        sub: coach.model.ceiling_clear_diff != null
                          ? `Ceiling ${coach.model.ceiling_clear_diff.toFixed(1)} · ${(coach.model.typical_clear_nps ?? coach.model.overall_frontier_nps).toFixed(1)} nps`
                          : `${coach.key_count}K · ${coach.model.n_plays} cleared plays`,
                      }
                    : {
                        label: "Skill frontier",
                        value: `${coach.model.overall_frontier_nps.toFixed(1)} nps`,
                        sub: `${coach.key_count}K · ${coach.model.n_plays} modelled plays`,
                      },
                  {
                    label: "Skill frontier",
                    value: `${coach.model.overall_frontier_nps.toFixed(1)} nps`,
                    sub: coach.model.is_rusty
                      ? `${Math.round(coach.model.rust_days)}d break (rust)`
                      : coach.in_session_fatigue
                        ? "Session fatigue detected"
                        : `Ceiling ${coach.model.overall_ceiling_nps.toFixed(1)} nps · ${coach.model.n_plays} clears`,
                  },
                  {
                    label: "Target accuracy",
                    value: `${coach.plan.target_acc.toFixed(1)}%`,
                    sub: targetAccOverride != null
                      ? "Custom target override"
                      : pushBias !== 0
                        ? `${PUSH_OPTIONS.find((o) => o.value === pushBias)?.label ?? "Adjusted"} intensity`
                        : "Challenge-Point window",
                  },
                  {
                    label: "Current focus",
                    value: weakestLabel ?? "Balanced",
                    tone: weakestLabel ? "accent" : "good",
                    sub: (
                      <button type="button" className="link-inline" onClick={() => nav.go("progress", undefined, "skills")}>
                        View all 8 skillsets →
                      </button>
                    ),
                  },
                ]}
              />
            </section>
          )}

          {/* Active drill shortcut if one is currently running */}
          {currentDrill && (
            <section className="action-strip">
              <div className="action-strip-copy">
                <div className="meta-line" style={{ marginBottom: 4 }}>
                  <span className="eyebrow">Active section drill</span>
                  <span className="sep">·</span>
                  <span className="mono">{(currentDrill.coaching?.auto_reps ?? currentDrill.imported_attempts) + currentDrill.manual_attempts}/{currentDrill.target_reps} reps</span>
                  <span className="sep">·</span>
                  <span className="mono">{(currentDrill.coaching?.recommended_rate ?? currentDrill.rate).toFixed(2)}×</span>
                </div>
                <h2>{currentDrill.title}</h2>
                <p>{currentDrill.coaching?.headline ?? currentDrill.purpose}</p>
              </div>
              <button
                type="button"
                className="btn primary"
                onClick={() => {
                  setDrillTab("active");
                  setView("drills");
                }}
              >
                Resume drill <IArrow />
              </button>
            </section>
          )}

          {coach ? (
            <div className="today-grid">
              <section className="band">
                <div className="section-head" style={{ flexWrap: "wrap", gap: 8 }}>
                  <h2>Today's session picks</h2>
                  <span className="grow" />
                  <div className="seg" role="group" aria-label="Session intensity">
                    {PUSH_OPTIONS.map(({ label, value }) => (
                      <button
                        key={label}
                        type="button"
                        className={pushBias === value ? "on" : ""}
                        disabled={coachLoad.loading}
                        onClick={() => setPushBias(value)}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                  <button
                    type="button"
                    className="btn ghost small"
                    onClick={() => {
                      setActiveSlot("todays_session");
                      setView("playlists");
                    }}
                  >
                    Open Playlists <IArrow />
                  </button>
                </div>
                {(() => {
                  const todayPl = coach.plan.playlists.find((p) => p.slot === "todays_session");
                  const allItems = todayPl?.items ?? [];
                  const patterns = patternOptions(allItems);
                  const pattern = pickPattern && patterns.includes(pickPattern) ? pickPattern : null;
                  const items = arrangePicks(allItems, pickSort, pattern);
                  const controls = allItems.length > 1 && (
                    <PickControls sort={pickSort} onSort={setPickSort} patterns={patterns} pattern={pattern} onPattern={setPickPattern} />
                  );
                  if (coach.catalog_count === 0) {
                    return (
                      <Empty title="Song catalog not indexed yet" compact>
                        <p className="small muted">Index your installed Quaver songs in Playlists once Quaver is connected.</p>
                        <button type="button" className="btn small" style={{ marginTop: 10 }} onClick={() => setView("playlists")}>
                          Go to Playlists
                        </button>
                      </Empty>
                    );
                  }
                  if (allItems.length === 0) {
                    return <p className="muted small">No matching charts for Today's picks right now. Try adjusting intensity in Playlists.</p>;
                  }
                  return (
                    <>
                    {controls}
                    <div className="clean-list">
                      {items.slice(0, pattern ? items.length : 6).map((item) => {
                        const diffText = fmtDiff(item.game_difficulty);
                        return (
                          <div key={item.md5} className="today-track-row">
                            <Cover play={{ background_path: item.background_path, title: item.title, key_count: coach.key_count }} size={38} />
                            <div style={{ minWidth: 0, flex: 1 }}>
                              <div className="row" style={{ gap: 6 }}>
                                <span className="ellipsis" style={{ fontWeight: 550, fontSize: 13.5 }}>
                                  {item.title} <span className="muted" style={{ fontWeight: 400 }}>[{item.difficulty_name}]</span>
                                </span>
                                {diffText && <span className="diff-badge mono" title="Quaver difficulty rating">{diffText}</span>}
                              </div>
                              <div className="faint xs ellipsis" style={{ marginTop: 2 }}>
                                {item.artist} · {fmtTime(item.length_ms, item.rate)}
                                {item.avg_nps != null && item.avg_nps > 0 ? ` · ${item.avg_nps.toFixed(1)} nps` : ""}
                                {item.rate !== 1 ? ` · ${item.rate.toFixed(2).replace(/0$/, "")}×` : ""}
                                {" · "}{ZONE_TEXT[item.zone]}
                              </div>
                            </div>
                            <div className="r mono xs" style={{ minWidth: 88 }}>
                              <div style={{ fontWeight: 600 }}>{item.predicted_acc.toFixed(1)}%</div>
                              <div className="faint">
                                {item.p_clear != null ? `${Math.round(item.p_clear * 100)}% clr` : `${item.interval_lo.toFixed(0)}–${item.interval_hi.toFixed(0)}%`}
                              </div>
                            </div>
                            <button type="button" className="btn small" onClick={() => void playChart(item)}>
                              <IPlay width={13} height={13} /> Play
                            </button>
                          </div>
                        );
                      })}
                    </div>
                    </>
                  );
                })()}
              </section>

              <aside className="stack" style={{ gap: 16 }}>
                <SessionTimeline
                  coach={coach}
                  onSelect={(slot) => {
                    setActiveSlot(slot);
                    setView("playlists");
                  }}
                />
                <TrainingGoals coach={coach} weakSkill={weakSkill} />
              </aside>
            </div>
          ) : (
            <div className="callout small row wrap">
              <span>
                {coachLoad.loading ? "Building your playlists…" : "Adaptive playlists are currently unavailable."}
                {coachLoad.error && <span className="faint"> ({String(coachLoad.error)})</span>}
              </span>
              <button type="button" className="btn ghost small" disabled={coachLoad.loading} onClick={coachLoad.reload}>Try again</button>
            </div>
          )}
        </div>
      )}

      {/* ============================================================
          SUB-VIEW 2: PLAYLISTS (Master list + Selected song inspector)
          ============================================================ */}
      {view === "playlists" && (
        coachLoad.loading && !coach ? <Loading /> :
        coach ? (
          <PlaylistsWorkspace
            coach={coach}
            activeSlot={activeSlot}
            setActiveSlot={setActiveSlot}
            pushBias={pushBias}
            setPushBias={setPushBias}
            targetAccOverride={targetAccOverride}
            setTargetAccOverride={setTargetAccOverride}
            onShuffle={() => setSeed((s) => (s ?? Math.floor(Date.now() / 86_400_000)) + 1)}
            pickSort={pickSort}
            setPickSort={setPickSort}
            pickPattern={pickPattern}
            setPickPattern={setPickPattern}
            seed={seed}
            loading={coachLoad.loading}
            reload={coachLoad.reload}
            bannerRef={playlistBanner}
            onPlayChart={playChart}
          />
        ) : (
          <div className="callout small row wrap">
            <span>Training playlists are temporarily unavailable.</span>
            <button type="button" className="btn ghost small" onClick={coachLoad.reload}>Try again</button>
          </div>
        )
      )}

      {/* ============================================================
          SUB-VIEW 3: DRILLS (Active / Suggested / History filter)
          ============================================================ */}
      {view === "drills" && !drillsMatchMode && <Loading />}
      {view === "drills" && drillsMatchMode && (
        <div className="stack" style={{ gap: 16 }}>
          <div className="row wrap" style={{ justifyContent: "space-between", gap: 10 }}>
            <div className="seg" role="tablist" aria-label="Drill status filter">
              <button type="button" role="tab" aria-selected={drillTab === "active"} className={drillTab === "active" ? "on" : ""} onClick={() => setDrillTab("active")}>
                Active ({active.length})
              </button>
              <button type="button" role="tab" aria-selected={drillTab === "suggested"} className={drillTab === "suggested" ? "on" : ""} onClick={() => setDrillTab("suggested")}>
                Suggested ({w.weaknesses.length})
              </button>
              <button type="button" role="tab" aria-selected={drillTab === "history"} className={drillTab === "history" ? "on" : ""} onClick={() => setDrillTab("history")}>
                History ({done.length})
              </button>
            </div>
            <span className="faint xs">Clipped 20 s section drills with auto-graded Quaver reps</span>
          </div>

          {drillTab === "active" && (
            active.length > 0 ? (
              <div className="stack" style={{ gap: 16 }}>
                {active.map((ex) => <ActiveDrillCard key={ex.id} e={ex} reload={drillsLoad.reload} />)}
              </div>
            ) : topCandidate ? (
              <RecommendedDrillHero
                item={topCandidate}
                busy={busy}
                onStart={(chartId) => void quickStart(topCandidate.weakness, { chartId })}
              />
            ) : allDrillsRecentlyDone ? (
              <div className="band">
                <Empty title="Top drills completed" compact>
                  Check the full-song retest status under Completed. New drill suggestions can appear when the weakness recurs.
                  <div className="row" style={{ justifyContent: "center", gap: 8, marginTop: 10 }}>
                    <button type="button" className="btn small" onClick={() => setDrillTab("suggested")}>
                      Browse Suggested
                    </button>
                    <button type="button" className="btn ghost small" onClick={() => setView("playlists")}>
                      Open Playlists
                    </button>
                  </div>
                </Empty>
              </div>
            ) : (
              <div className="band">
                <Empty title={w.validated_plays < 5 ? "Import a few plays first" : "No active or recurring weakness drills"} compact>
                  {w.validated_plays < 5
                    ? `You have ${w.validated_plays} validated plays. Sync Quaver once you've played 5+ charts to generate section drills.`
                    : "Nothing recurred strongly across your last 20 plays. Check Suggested or play normally and sync after your next session."}
                </Empty>
              </div>
            )
          )}

          {drillTab === "suggested" && (
            w.weaknesses.length === 0 ? (
              <div className="band">
                <Empty title="No recurring weak spots detected" compact>
                  Weaknesses appear once a pattern recurs across ≥ 3 of your last 20 validated plays.
                </Empty>
              </div>
            ) : (
              <div className="stack" style={{ gap: 12 }}>
                {topCandidate && active.length === 0 && (
                  <RecommendedDrillHero
                    item={topCandidate}
                    busy={busy}
                    onStart={(chartId) => void quickStart(topCandidate.weakness, { chartId })}
                  />
                )}
                {otherWeaknesses.map((item) => (
                  <WeaknessRow
                    key={item.weakness.key}
                    item={item}
                    isActive={active.some((e) => e.key_count === w.key_count && e.weakness_key === item.weakness.key)}
                    busy={busy}
                    onStart={(opts) => void quickStart(item.weakness, opts)}
                  />
                ))}
              </div>
            )
          )}

          {drillTab === "history" && (
            done.length === 0 ? (
              <div className="band">
                <Empty title="No completed drills yet" compact>Finished and dropped drills with 5-phase retention tracking appear here.</Empty>
              </div>
            ) : (
              <div className="stack" style={{ gap: 12 }}>
                {done.map((e) => <ActiveDrillCard key={e.id} e={e} reload={drillsLoad.reload} compact />)}
              </div>
            )
          )}
        </div>
      )}

      {/* ============================================================
          SUB-VIEW 4: GUIDES (Dedicated technique & hand safety view)
          ============================================================ */}
      {view === "guides" && <HandGuidesLibrary />}
    </div>
  );
}

/* ============================================================================
   PLAYLISTS WORKSPACE (Slot picker + Master song list + 288px Song Inspector)
   ============================================================================ */

function PlaylistsWorkspace({
  coach,
  activeSlot,
  setActiveSlot,
  pushBias,
  setPushBias,
  targetAccOverride,
  setTargetAccOverride,
  onShuffle,
  seed,
  pickSort,
  setPickSort,
  pickPattern,
  setPickPattern,
  loading,
  reload,
  bannerRef,
  onPlayChart,
}: {
  coach: TrainingCoachResponse;
  activeSlot: PlaylistSlotKey;
  setActiveSlot: (s: PlaylistSlotKey) => void;
  pushBias: number;
  setPushBias: (b: number) => void;
  targetAccOverride: number | null;
  setTargetAccOverride: (t: number | null) => void;
  onShuffle: () => void;
  seed: number | undefined;
  pickSort: PickSort;
  setPickSort: (sort: PickSort) => void;
  pickPattern: string | null;
  setPickPattern: (pattern: string | null) => void;
  loading: boolean;
  reload: () => void;
  bannerRef: Ref<HTMLElement>;
  onPlayChart: (item: PlannedItem) => Promise<void>;
}) {
  const nav = useNav();
  const [syncingPl, setSyncingPl] = useState(false);
  const [indexing, setIndexing] = useState(false);
  const [updatingSlot, setUpdatingSlot] = useState(false);
  const [showManager, setShowManager] = useState(false);
  const [selectedMd5, setSelectedMd5] = useState<string | null>(null);

  const playlists = coach.plan.playlists;
  const currentPl = playlists.find((p) => p.slot === activeSlot) ?? playlists[0] ?? null;
  const allItems = currentPl?.items ?? [];
  const patterns = patternOptions(allItems);
  const pattern = pickPattern && patterns.includes(pickPattern) ? pickPattern : null;
  const items = arrangePicks(allItems, pickSort, pattern);
  const selectedItem = items.find((i) => i.md5 === selectedMd5) ?? items[0] ?? null;
  const isExperiment = currentPl?.slot === "experiments";
  const experimentTargets = isExperiment
    ? coach.experiments?.experiments.flatMap((e) => e.target_charts) ?? []
    : undefined;
  const selectedTarget = selectedItem
    ? experimentTargets?.find((t) => t.md5.toLowerCase() === selectedItem.md5.toLowerCase())
    : undefined;

  const coachReq = {
    key_count: coach.key_count,
    push_bias: pushBias,
    target_acc: targetAccOverride,
    include_rate_push: true,
    seed,
  };

  const refreshCatalog = async () => {
    setIndexing(true);
    try {
      const rep = await api.syncChartCatalog();
      nav.toast(`Catalog indexed: ${rep.total} charts (+${rep.newly_indexed} new, ${rep.updated} updated, ${rep.removed} removed)`);
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setIndexing(false);
    }
  };

  const syncPlaylists = async (mode: "auto" | "live" | "queue") => {
    setSyncingPl(true);
    try {
      const res = await api.syncQuaverPlaylists({ mode, req: coachReq });
      if (res.mode === "queued") {
        nav.toast(res.notes[0] ?? "Queued RhythmSync playlists to sync automatically when Quaver closes.");
      } else if (res.mode === "live-ipc") {
        nav.toast(`Sent ${res.synced} live playlist update${res.synced === 1 ? "" : "s"} to running Quaver via IPC.`);
      } else {
        nav.toast(
          `Synced ${res.synced} RhythmSync playlist${res.synced === 1 ? "" : "s"} to quaver.db${res.removed > 0 ? ` · removed ${res.removed}` : ""} (backup saved).`,
        );
      }
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setSyncingPl(false);
    }
  };

  const removePlaylists = async () => {
    if (!confirm("Remove all RhythmSync-managed playlists from Quaver? Your own manually created playlists will never be touched.")) return;
    setSyncingPl(true);
    try {
      const res = await api.removeQuaverPlaylists();
      nav.toast(`Removed ${res.removed} RhythmSync playlist${res.removed === 1 ? "" : "s"} from quaver.db (backup saved).`);
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setSyncingPl(false);
    }
  };

  const toggleSlot = async (slotKey: string, enabled: boolean) => {
    setUpdatingSlot(true);
    try {
      await api.setPlaylistSlotEnabled(slotKey, enabled);
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setUpdatingSlot(false);
    }
  };

  const dismissChart = async (item: PlannedItem) => {
    try {
      await api.setChartPreference(item.md5, -1);
      nav.toast(`Hidden "${item.title}" from future recommendations.`);
      reload();
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  const playlistLocked = loading || syncingPl || indexing || updatingSlot;
  const primaryMode = coach.quaver_running ? "live" : "auto";
  const canSync = !playlistLocked && playlists.some((p) => p.items.length > 0);

  return (
    <div className="stack" style={{ gap: 14 }}>
      {/* Clean Single-Row Playlist Controls */}
      <div className="toolbar-strip">
        <label className="field-inline">
          <span>Playlist</span>
          <select
            className="input"
            value={currentPl?.slot ?? ""}
            disabled={playlistLocked || playlists.length === 0}
            onChange={(e) => setActiveSlot(e.target.value as PlaylistSlotKey)}
            aria-label="Choose playlist"
          >
            {playlists.map((p) => (
              <option key={p.slot} value={p.slot}>
                {SLOT_DISPLAY[p.slot].label} ({p.items.length})
              </option>
            ))}
          </select>
        </label>

        <div className="seg" role="group" aria-label="Training intensity">
          {PUSH_OPTIONS.map(({ label, value }) => (
            <button key={label} type="button" className={pushBias === value ? "on" : ""} disabled={playlistLocked} onClick={() => setPushBias(value)}>
              {label}
            </button>
          ))}
        </div>

        <select
          className="input"
          value={targetAccOverride == null ? "auto" : String(targetAccOverride)}
          disabled={playlistLocked}
          onChange={(e) => setTargetAccOverride(e.target.value === "auto" ? null : Number(e.target.value))}
          aria-label="Target accuracy"
          title="Lower target accuracy shifts recommendations to harder charts"
        >
          {TARGET_ACC_OPTIONS.map((opt) => (
            <option key={opt.label} value={opt.value == null ? "auto" : String(opt.value)}>
              {opt.value == null ? `Auto (${coach.model.target_acc.toFixed(0)}%)` : opt.label}
            </option>
          ))}
        </select>

        <button type="button" className="btn ghost small" disabled={playlistLocked || !items.length} onClick={onShuffle} title="Re-roll near-tie picks">
          <ILoop /> Swap picks
        </button>

        <span className="spacer" />

        <button
          type="button"
          className="btn small"
          disabled={!canSync}
          onClick={() => void syncPlaylists(primaryMode)}
        >
          <ISync /> {syncingPl ? "Syncing…" : coach.quaver_running ? "Live update Quaver" : "Sync playlists"}
        </button>

        <OverflowMenu
          label="Playlist menu"
          items={[
            ...(coach.quaver_running
              ? [{ id: "queue", label: "Queue sync for Quaver exit", disabled: !canSync, onSelect: () => void syncPlaylists("queue") }]
              : []),
            { id: "catalog", label: indexing ? "Indexing catalog…" : "Refresh song catalog", disabled: playlistLocked, onSelect: () => void refreshCatalog() },
            { id: "slots", label: showManager ? "Hide playlist slot manager" : "Manage enabled slots", onSelect: () => setShowManager((v) => !v) },
            { id: "remove", label: "Remove RhythmSync playlists from Quaver", danger: true, disabled: playlistLocked || coach.quaver_running, onSelect: () => void removePlaylists() },
          ]}
        />
      </div>

      {showManager && (
        <section className="band">
          <div className="section-head">
            <h3>Managed Quaver playlists</h3>
            <span className="grow" />
            <span className="faint xs">
              {coach.pending_playlist_sync
                ? "Queued for Quaver exit"
                : `${coach.managed_playlists.filter((p) => p.last_synced_at != null).length} synced · ${coach.managed_playlists.filter((p) => p.enabled).length} enabled`}
            </span>
          </div>
          <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(220px, 1fr))", gap: 8 }}>
            {coach.managed_playlists.map((pl) => (
              <label key={pl.slot_key} className="tr-manager-row">
                <input
                  type="checkbox"
                  checked={pl.enabled}
                  disabled={playlistLocked}
                  onChange={(ev) => void toggleSlot(pl.slot_key, ev.target.checked)}
                />
                <span>
                  <strong>{pl.name}</strong>
                  <small>{pl.last_synced_at ? `Synced ${fmtDate(pl.last_synced_at)} · ${pl.synced_count}` : "Not synced yet"}</small>
                </span>
              </label>
            ))}
          </div>
          <p className="faint xs" style={{ margin: "10px 0 0" }}>
            Only affects playlists with <code>Creator = 'RhythmSync'</code>. Your own playlists are never modified.
          </p>
        </section>
      )}

      {coach.catalog_count === 0 ? (
        <div className="band">
          <Empty title={`No installed ${coach.key_count}K songs indexed`} compact>
            <p className="small muted">Refresh your catalog once your Quaver folder is linked in Games &amp; Devices.</p>
            <button type="button" className="btn small" style={{ marginTop: 10 }} disabled={playlistLocked} onClick={() => void refreshCatalog()}>
              <ISync /> {indexing ? "Indexing…" : "Refresh catalog"}
            </button>
          </Empty>
        </div>
      ) : currentPl ? (
        <>
          <PlaylistBanner playlist={currentPl} bannerRef={bannerRef} />
          {allItems.length > 1 && (
            <PickControls sort={pickSort} onSort={setPickSort} patterns={patterns} pattern={pattern} onPattern={setPickPattern} />
          )}

          <div className="master-detail">
            {/* Master Song List */}
            <div className="table-frame">
              {items.length === 0 ? (
                <p className="tr-song-empty">
                  {isExperiment
                    ? "No diagnostic charts are available in your installed library right now."
                    : "No charts in your installed library matched this playlist's zone right now."}
                </p>
              ) : (
                <ul className="playlist-master-list" aria-label="Playlist songs">
                  {items.map((item) => {
                    const isSel = selectedItem?.md5 === item.md5;
                    const target = experimentTargets?.find((t) => t.md5.toLowerCase() === item.md5.toLowerCase());
                    const diffText = fmtDiff(item.game_difficulty);
                    return (
                      <li key={item.md5} className={`pl-song-row ${isSel ? "active" : ""}`}>
                        <button
                          type="button"
                          aria-pressed={isSel}
                          onClick={() => setSelectedMd5(item.md5)}
                          style={{
                            display: "flex",
                            alignItems: "center",
                            gap: 10,
                            flex: 1,
                            minWidth: 0,
                            border: 0,
                            background: "transparent",
                            color: "inherit",
                            textAlign: "left",
                            padding: 0,
                            cursor: "pointer",
                          }}
                        >
                          <Cover play={{ background_path: item.background_path, title: item.title, key_count: coach.key_count }} size={38} />
                          <div style={{ minWidth: 0, flex: 1 }}>
                            <div className="row" style={{ gap: 6 }}>
                              <strong className="ellipsis" style={{ fontSize: 13.5, fontWeight: 550 }}>{item.title}</strong>
                              <span className="muted xs ellipsis">[{item.difficulty_name}]</span>
                              {diffText && <span className="diff-badge mono" title="Quaver difficulty rating">{diffText}</span>}
                            </div>
                            <div className="faint xs ellipsis" style={{ marginTop: 2 }}>
                              {item.artist} · {fmtTime(item.length_ms, item.rate)}
                              {item.avg_nps != null && item.avg_nps > 0 ? ` · ${item.avg_nps.toFixed(1)} nps` : ""}
                              {isExperiment ? <> · <ExperimentSetup mod={target?.mod_required} rate={target?.rate ?? item.rate} /></> : item.rate !== 1 ? ` · ${item.rate.toFixed(2).replace(/0$/, "")}×` : ""}
                              {" · "}{ZONE_TEXT[item.zone]}
                            </div>
                          </div>
                          <div className="r mono xs" style={{ minWidth: 78 }}>
                            <div style={{ fontWeight: 600 }}>{item.predicted_acc.toFixed(1)}%</div>
                            <div className="faint">
                              {item.p_clear != null ? `${Math.round(item.p_clear * 100)}% clr` : `${item.interval_lo.toFixed(0)}–${item.interval_hi.toFixed(0)}%`}
                            </div>
                          </div>
                        </button>
                        <button
                          type="button"
                          className="btn ghost small"
                          aria-label={`Play ${item.title} in Quaver`}
                          title="Play in Quaver"
                          onClick={() => void onPlayChart(item)}
                        >
                          <IPlay width={14} height={14} />
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>

            {/* 288px Song Forecast & Rationale Inspector */}
            <aside className="inspector-pane" aria-label="Selected chart details">
              {selectedItem ? (
                <SongInspector
                  item={selectedItem}
                  isExperiment={isExperiment}
                  target={selectedTarget}
                  onPlay={() => void onPlayChart(selectedItem)}
                  onDismiss={() => void dismissChart(selectedItem)}
                />
              ) : (
                <div className="faint small">Select a chart to view its forecast interval, struggle sections, and rationale.</div>
              )}
            </aside>
          </div>
        </>
      ) : (
        <div className="callout small">Enable a playlist slot in the playlist menu to view recommendations.</div>
      )}
    </div>
  );
}

function PickControls({
  sort,
  onSort,
  patterns,
  pattern,
  onPattern,
}: {
  sort: PickSort;
  onSort: (sort: PickSort) => void;
  patterns: string[];
  pattern: string | null;
  onPattern: (pattern: string | null) => void;
}) {
  return (
    <div className="pick-controls" role="group" aria-label="Sort and filter picks">
      <div className="seg" role="group" aria-label="Sort picks">
        {PICK_SORTS.map((opt) => (
          <button key={opt.value} type="button" className={sort === opt.value ? "on" : ""} title={opt.title} aria-pressed={sort === opt.value} onClick={() => onSort(opt.value)}>
            {opt.label}
          </button>
        ))}
      </div>
      {patterns.length > 1 && (
        <select
          className="input"
          value={pattern ?? ""}
          onChange={(e) => onPattern(e.target.value || null)}
          aria-label="Show only one pattern type"
        >
          <option value="">All patterns</option>
          {patterns.map((p) => (
            <option key={p} value={p}>{p}</option>
          ))}
        </select>
      )}
    </div>
  );
}

function PlaylistBanner({ playlist, bannerRef, children }: { playlist: PlannedPlaylist; bannerRef: Ref<HTMLElement>; children?: ReactNode }) {
  const { items, rate, rationale } = playlist;
  const titleId = useId();
  const isExperiment = playlist.slot === "experiments";
  const firstCover = items[0]?.background_path;
  const accuracy = items.map((item) => item.predicted_acc);
  const minPred = accuracy.length ? Math.min(...accuracy).toFixed(0) : "—";
  const maxPred = accuracy.length ? Math.max(...accuracy).toFixed(0) : "—";
  const diffSpan = diffRangeText(items);
  const rateLabel = rate?.toFixed(2).replace(/0$/, "");

  return (
    <>
      <section className="band pl-header-band" ref={bannerRef} tabIndex={-1} aria-labelledby={titleId}>
        <div className="row wrap" style={{ gap: 14, alignItems: "center" }}>
          <div className="pl-thumb" aria-hidden="true">
            <SlotIcon slot={playlist.slot} />
            {firstCover && (
              <img key={firstCover} src={convertFileSrc(firstCover)} alt="" onError={(ev) => { ev.currentTarget.hidden = true; }} />
            )}
          </div>
          <div style={{ flex: 1, minWidth: 220 }}>
            <div className="row wrap" style={{ gap: 8 }}>
              <h2 id={titleId} style={{ margin: 0, fontSize: 16, fontWeight: 600 }}>{playlist.name}</h2>
              <span className="faint xs mono">
                {items.length} {items.length === 1 ? "song" : "songs"}
                {diffSpan && ` · ${diffSpan}`}
                {items.length > 0 && ` · ~${playlistMinutes(items)} min · Pred ${minPred === maxPred ? minPred : `${minPred}–${maxPred}`}%`}
                {rate != null && ` · ${rateLabel}×`}
              </span>
            </div>
            <p className="muted xs" style={{ margin: "4px 0 0", lineHeight: 1.45 }}>
              {isExperiment
                ? "Test coaching hypotheses with controlled plays. Follow each chart's mod and rate instructions in Quaver."
                : rationale}
            </p>
          </div>
          {children}
        </div>
      </section>
      {!isExperiment && rate != null && (
        <div className="callout info small">
          Set Quaver rate mod to <b className="mono">{rateLabel}×</b> once — it stays active across this playlist.
        </div>
      )}
    </>
  );
}

function SongInspector({
  item,
  isExperiment,
  target,
  onPlay,
  onDismiss,
}: {
  item: PlannedItem;
  isExperiment: boolean;
  target?: ExperimentTargetChart;
  onPlay: () => void;
  onDismiss: () => void;
}) {
  const cleanedSummary = item.pattern_summary.split("·").map((tag) => tag.trim());
  const patternParts = cleanedSummary[1]?.match(/^\d+(?:\.\d+)?\s*s$/i) ? cleanedSummary.slice(2) : cleanedSummary;
  const tags = [...new Set((item.pattern_tags?.length ? item.pattern_tags : patternParts)
    .map((tag) => tag.replace(/\s*\(?\d+(?:\.\d+)?%\)?\s*$/, "").trim()).filter(Boolean))].slice(0, 4);
  const reason = item.reason
    .replace(/\s+[—–-]\s+predicted\b.*$/i, "")
    .replace(/^(?:Warm-up|Push|Reach|Weakness|Stamina|Sight-read|Accuracy|Exploration|Rate push):\s+/i, "")
    .replace(/\s+\(spikeiness [\d.]+\)/i, "")
    .trim();
  const readableReason = reason ? reason.charAt(0).toUpperCase() + reason.slice(1) : "";

  return (
    <div className="stack" style={{ gap: 12 }}>
      <div>
        <div className="row" style={{ justifyContent: "space-between", gap: 6, marginBottom: 4 }}>
          <span className={`zone-pill ${item.zone}`}>{ZONE_TEXT[item.zone]}</span>
          {item.is_unfamiliar && <span className="faint xs">Unfamiliar</span>}
        </div>
        <h3 style={{ margin: 0, fontSize: 15, fontWeight: 600, lineHeight: 1.25 }}>{item.title}</h3>
        <div className="faint xs" style={{ marginTop: 2 }}>
          {item.artist} · [{item.difficulty_name}] · mapped by {item.creator}
        </div>
      </div>

      <div className="row" style={{ gap: 8 }}>
        <button type="button" className="btn primary small" style={{ flex: 1 }} onClick={onPlay}>
          <IPlay width={13} height={13} /> Play in Quaver
        </button>
        <button type="button" className="btn ghost small" title="Hide from future recommendations" onClick={onDismiss}>
          <IClose width={13} height={13} /> Hide
        </button>
      </div>

      <div className="inspector-metrics">
        <div>
          <span className="faint xs">Difficulty</span>
          <strong className="mono">{fmtDiff(item.game_difficulty) ?? "—"}</strong>
          <span className="faint xs mono">
            {item.avg_nps != null && item.avg_nps > 0 ? `${item.avg_nps.toFixed(1)} nps` : fmtTime(item.length_ms, item.rate)}
            {item.rate !== 1 ? ` · ${item.rate.toFixed(2).replace(/0$/, "")}×` : ""}
          </span>
        </div>
        <div>
          <span className="faint xs">Predicted acc</span>
          <strong className="mono">{item.predicted_acc.toFixed(1)}%</strong>
          <span className="faint xs mono">80%: {item.interval_lo.toFixed(0)}–{item.interval_hi.toFixed(0)}%</span>
        </div>
        <div>
          <span className="faint xs">Clear chance</span>
          <strong className="mono">
            {item.p_clear != null ? `${Math.round(item.p_clear * 100)}%` : "—"}
          </strong>
          <span className="faint xs mono">Target {item.target_acc.toFixed(0)}%</span>
        </div>
        <div>
          <span className="faint xs">Expected output</span>
          <strong className="mono">
            {item.predicted_misses != null ? `~${Math.round(item.predicted_misses)} miss` : "—"}
          </strong>
          <span className="faint xs mono">
            {item.predicted_mad_ms != null && item.predicted_mad_ms > 0 ? `${item.predicted_mad_ms.toFixed(0)} ms spread` : fmtTime(item.length_ms, item.rate)}
          </span>
        </div>
      </div>

      {item.centered_predicted_acc != null && item.centered_predicted_acc - item.predicted_acc >= 2 && (
        <div className="xs" style={{ color: "var(--pink)" }}>
          Simulated centred accuracy: <span className="mono">~{item.centered_predicted_acc.toFixed(0)}%</span> (if timing bias is removed)
        </div>
      )}

      {tags.length > 0 && (
        <div className="faint xs">
          Patterns: <span className="muted">{tags.join(" · ")}</span>
        </div>
      )}

      <div className="open-section" style={{ padding: "10px 0 0" }}>
        <div className="faint xs" style={{ marginBottom: 3, fontWeight: 600 }}>
          {isExperiment ? "Protocol instruction" : "Why this chart"}
        </div>
        <p className="small muted" style={{ margin: 0, lineHeight: 1.45 }}>
          {isExperiment ? target?.instruction ?? item.reason : readableReason}
        </p>
        {item.what_it_challenges && (
          <p className="faint xs" style={{ margin: "6px 0 0" }}>Challenges: {item.what_it_challenges}</p>
        )}
      </div>

      {item.struggle_sections && item.struggle_sections.length > 0 && (
        <details className="adv-pop">
          <summary>Predicted struggle sections ({item.struggle_sections.length})</summary>
          <ul className="stack xs muted" style={{ margin: "8px 0 0", paddingLeft: 16, gap: 6 }}>
            {item.struggle_sections.map((sec) => (
              <li key={sec.start_ms} style={{ lineHeight: 1.4 }}>
                <strong className="mono">{fmtTime(sec.start_ms, item.rate)}–{fmtTime(sec.end_ms, item.rate)}</strong>{" "}
                ({sec.nps.toFixed(1)} NPS · ~{sec.predicted_raw_acc.toFixed(0)}%) — {sec.reason}
              </li>
            ))}
          </ul>
        </details>
      )}

      {item.deterioration_hypotheses && item.deterioration_hypotheses.length > 0 && (
        <details className="adv-pop">
          <summary>Deterioration factors ({item.deterioration_hypotheses.length})</summary>
          <ul className="stack xs muted" style={{ margin: "8px 0 0", paddingLeft: 16, gap: 6 }}>
            {item.deterioration_hypotheses.map((h) => (
              <li key={h.key} style={{ lineHeight: 1.4 }}>
                <strong>{h.title}</strong> — {h.detail}
              </li>
            ))}
          </ul>
        </details>
      )}

      {item.confidence_note && (
        <div className="faint xs" style={{ lineHeight: 1.4 }}>
          {item.confidence_level && <KindTag k={item.confidence_level} />}{" "}
          {item.confidence_note}
        </div>
      )}
    </div>
  );
}

/* ============================================================================
   TODAY RAIL HELPERS
   ============================================================================ */

function SessionTimeline({ coach, onSelect }: { coach: TrainingCoachResponse; onSelect: (slot: PlaylistSlotKey) => void }) {
  const { playlists, session_mix: mix } = coach.plan;
  const today = playlists.find((p) => p.slot === "todays_session");
  const items = coach.catalog_count > 0 ? today?.items ?? [] : [];
  const minutes = playlistMinutes(items);
  const phases = SESSION_PHASES.flatMap((phase) => {
    const plannedCount = mix.reduce((total, [role, count]) => total + (phase.roles.includes(role) ? count : 0), 0);
    const phaseItems = items.filter((item) => phase.roles.includes(item.role));
    if (plannedCount === 0 && phaseItems.length === 0) return [];
    return [{ ...phase, time: playlistMinutes(phaseItems), count: phaseItems.length, available: playlists.some((p) => p.slot === phase.slot) }];
  });

  return (
    <section className="band">
      <div className="section-head">
        <h3>Session structure</h3>
        <span className="grow" />
        {minutes > 0 && <span className="faint xs mono">~{minutes} min</span>}
      </div>
      {items.length > 0 && phases.length > 0 ? (
        <ol className="tr-timeline">
          {phases.map((phase) => {
            const details = (
              <>
                <strong>{phase.label}</strong>
                {phase.time > 0 && <span className="tr-phase-time tnum">~{phase.time} min</span>}
                <small>{phase.count > 0 ? phase.cue : "No matching songs today."}</small>
              </>
            );
            return (
              <li key={phase.slot}>
                {phase.available
                  ? <button type="button" onClick={() => onSelect(phase.slot)}>{details}</button>
                  : <div>{details}</div>}
              </li>
            );
          })}
        </ol>
      ) : (
        <p className="faint small" style={{ margin: 0 }}>Session phases appear once eligible charts are indexed.</p>
      )}
    </section>
  );
}

function TrainingGoals({ coach, weakSkill }: { coach: TrainingCoachResponse; weakSkill?: TrainingCoachResponse["model"]["skills"][number] }) {
  const nav = useNav();
  const { model, plan } = coach;
  const spread = model.spread_curve.spread_at_frontier;
  const lowerSpread = model.spread_curve.points
    .filter((pt) => spread != null && pt.n > 0 && pt.mad_ms < spread)
    .sort((a, b) => Math.abs(a.nps - model.overall_frontier_nps) - Math.abs(b.nps - model.overall_frontier_nps))[0];
  const targetMad = lowerSpread?.mad_ms ?? (spread != null ? Math.floor(spread * 10) / 10 : null);
  const offsetGain = Math.max(0, ...plan.playlists.flatMap((p) =>
    p.items.map((item) => (item.centered_predicted_acc ?? item.predicted_acc) - item.predicted_acc)));
  const handGap = model.hand_profile.hand_gap_ms;
  const lastPlay = model.calibration.recent_points.at(-1);

  return (
    <section className="band">
      <div className="section-head">
        <h3>Targets</h3>
        <span className="grow" />
        <ITarget width={15} height={15} style={{ color: "var(--violet)" }} />
      </div>
      <ul className="tr-goals">
        {offsetGain >= 3 ? (
          <li>
            <button type="button" className="tr-goal-action" onClick={() => nav.go("calibration", undefined, "offset")}>
              <strong>Centre timing offset (+{offsetGain.toFixed(1)} pp est.)</strong>
              <small>Simulated gain on the most offset-sensitive pick.</small>
            </button>
          </li>
        ) : handGap != null && handGap >= 3 && (
          <li>
            <strong>Compare left- and right-hand timing</strong>
            <small>{handGap.toFixed(1)} ms spread gap between hands.</small>
          </li>
        )}
        <li>
          <strong>Reach {plan.target_acc.toFixed(1)}% target accuracy</strong>
          {lastPlay && <small>Latest evaluated play · {lastPlay.actual_acc.toFixed(1)}%</small>}
        </li>
        {spread != null && targetMad != null && (
          <li>
            <strong>{targetMad < spread ? "Tighten timing spread toward" : "Keep timing spread at"} ≤ {targetMad.toFixed(1).replace(/\.0$/, "")} ms</strong>
            <small>Current spread at frontier · {spread.toFixed(1)} ms</small>
          </li>
        )}
        {weakSkill && (
          <li>
            <strong>Build {weakSkill.label} frontier</strong>
            <small>Current frontier · {weakSkill.frontier_nps.toFixed(1)} nps</small>
          </li>
        )}
      </ul>
      <button type="button" className="btn small" style={{ width: "100%", marginTop: 10, justifyContent: "space-between" }} onClick={() => nav.go("progress", undefined, "skills")}>
        <span className="row" style={{ gap: 6 }}><IProgress width={14} height={14} /> Skill curves &amp; validation</span>
        <IArrow width={14} height={14} />
      </button>
    </section>
  );
}

/* ============================================================================
   SURGICAL DRILLS & WEAKNESSES
   ============================================================================ */

function RecommendedDrillHero({
  item,
  busy,
  onStart,
}: {
  item: WeaknessItem;
  busy: boolean;
  onStart: (chartId?: number | null) => void;
}) {
  const nav = useNav();
  const [clipping, setClipping] = useState(false);
  const [loops, setLoops] = useState(1);
  const [pickIdx, setPickIdx] = useState(0);
  const { weakness: w } = item;
  const choices: Suggestion[] = [
    ...(item.suggestion ? [item.suggestion] : []),
    ...(item.alternatives ?? []),
  ];
  const s = choices[pickIdx % Math.max(1, choices.length)] ?? null;
  const t = w.template!;

  useEffect(() => {
    setPickIdx(0);
  }, [w.key, item.suggestion?.chart_id]);

  const clipAndPlay = async () => {
    if (!s) return;
    setClipping(true);
    try {
      const res = await api.createPracticeClip({
        chart_id: s.chart_id,
        start_ms: Math.round(s.section.start_ms),
        end_ms: Math.round(s.section.end_ms),
        lead_in_ms: Math.round(s.section.lead_in_ms),
        loops,
        focus_label: t.title,
        launch: true,
      });
      nav.toast(`${res.launched ? "Launched in Quaver" : "Saved .qp"}: ${res.title} (${res.note_count} notes · ${res.audio_note})`);
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setClipping(false);
    }
  };

  const openFull = async () => {
    if (!s) return;
    try {
      const res = await api.launchInQuaver({ chartId: s.chart_id });
      nav.toast(res.mode === "app_only" ? `Opened Quaver — search for "${res.title}"` : `Opening ${res.title} in Quaver…`);
    } catch (e) {
      nav.toast(String(e), "err");
    }
  };

  return (
    <div className="band">
      <div className="row wrap" style={{ alignItems: "flex-start", gap: 16 }}>
        <div style={{ flex: 1, minWidth: 240 }}>
          <div className="meta-line" style={{ marginBottom: 4 }}>
            <KindTag k="suggestion" />
            <span>{w.status === "verified" ? "Top priority" : "Emerging"}</span>
            <span className="sep">·</span>
            <span className="mono">{w.plays_present}/{w.plays_eligible} recent plays</span>
          </div>
          <h2 style={{ margin: "4px 0", fontSize: 20, fontWeight: 600 }}>{t.title}</h2>
          <p className="muted small" style={{ margin: 0 }}>{w.title}. {t.purpose}</p>
        </div>
        <div className="row wrap" style={{ gap: 8 }}>
          {s && (
            <>
              {choices.length > 1 && (
                <button
                  type="button"
                  className="btn ghost small"
                  title="Pick a different song for this drill"
                  onClick={() => setPickIdx((i) => (i + 1) % choices.length)}
                >
                  <ILoop /> Swap song ({(pickIdx % choices.length) + 1}/{choices.length})
                </button>
              )}
              <select className="input" value={loops} onChange={(e) => setLoops(Number(e.target.value))} title="Back-to-back clip repeats">
                <option value={1}>1× clip</option>
                <option value={2}>2× loop</option>
                <option value={3}>3× loop</option>
              </select>
              <button type="button" className="btn small" disabled={clipping} onClick={() => void clipAndPlay()}>
                {clipping ? "Clipping…" : "Clip & Launch"}
              </button>
              <button type="button" className="btn ghost small" onClick={() => void openFull()}>Full song</button>
            </>
          )}
          {t.calibration_first ? (
            <button type="button" className="btn primary small" onClick={() => nav.go("calibration", undefined, "offset")}>Open Calibration <IArrow /></button>
          ) : (
            <button type="button" className="btn primary small" disabled={busy} onClick={() => onStart(s?.chart_id ?? null)}>Start 5-rep drill <IArrow /></button>
          )}
        </div>
      </div>

      <div className="drill-steps">
        <div className="drill-step">
          <span className="step-num">1</span>
          <div>
            <div className="faint xs">Chart &amp; speed</div>
            <div style={{ fontWeight: 500 }}>{s ? s.chart_label : "Pick a chart with this pattern"}</div>
            <div className="faint xs mono">Rate {t.suggested_rate}×</div>
          </div>
        </div>
        <div className="drill-step">
          <span className="step-num">2</span>
          <div>
            <div className="faint xs">Practice section</div>
            <div className="mono" style={{ fontWeight: 500 }}>
              {s ? `${fmtTime(s.section.start_ms, s.rate)} – ${fmtTime(s.section.end_ms, s.rate)}` : "Full chart or tough chorus"}
            </div>
            <div className="faint xs">{s ? `Lead-in from ${fmtTime(s.section.lead_in_ms, s.rate)}` : "Stay relaxed"}</div>
          </div>
        </div>
        <div className="drill-step">
          <span className="step-num">3</span>
          <div>
            <div className="faint xs">Session plan</div>
            <div style={{ fontWeight: 500 }}>5 reps · 60 s rest</div>
            <div className="faint xs">{t.target}</div>
          </div>
        </div>
      </div>

      {t.calibration_first && (
        <div className="callout small" style={{ marginTop: 12 }}>
          Check your audio/visual offset in Calibration Lab first — or{" "}
          <button type="button" className="link-inline" disabled={busy} onClick={() => onStart(s?.chart_id ?? null)}>start the alignment drill anyway</button>.
        </div>
      )}
    </div>
  );
}

function ActiveDrillCard({ e, reload, compact }: { e: Exercise; reload: () => void; compact?: boolean }) {
  const nav = useNav();
  const [note, setNote] = useState("");
  const [loops, setLoops] = useState(1);
  const [clipping, setClipping] = useState(false);
  const [logging, setLogging] = useState(false);
  const [restLeft, setRestLeft] = useState<number>(0);
  const [showCustomRange, setShowCustomRange] = useState(false);
  const [customStartSec, setCustomStartSec] = useState<string>(e.section ? String(Math.round(e.section.start_ms / 1000)) : "");
  const [customEndSec, setCustomEndSec] = useState<string>(e.section ? String(Math.round(e.section.end_ms / 1000)) : "");
  const c = e.coaching;
  const unit = c?.unit ?? (e.metric_key.includes("early_release") || e.metric_key.startsWith("ln:co_hold") || e.metric_key.endsWith(":miss_rate") ? "%" : "ms");
  const fallbackHint = suggestNextRate(e.rate, e.attempts);
  const liveRate = c ? c.recommended_rate : fallbackHint.nextRate;
  const rateDelta = c ? c.rate_delta : fallbackHint.delta;
  const rateReason = c ? c.rate_reason : fallbackHint.reason;
  const autoReps = c ? c.auto_reps : e.imported_attempts;
  const autoClean = c ? c.auto_clean : 0;
  const autoProgress = c ? c.auto_progress : 0;
  const totalReps = autoReps + e.manual_attempts;
  const totalClean = autoClean + e.clean_attempts;
  const gradedReps = c?.graded_reps ?? [];
  const drillGuides = guidesForDrill(e.metric_key, e.weakness_key);

  useEffect(() => {
    if (restLeft <= 0) return;
    const t = window.setInterval(() => {
      setRestLeft((cur) => {
        if (cur <= 1) {
          playRestDoneChime();
          return 0;
        }
        return cur - 1;
      });
    }, 1000);
    return () => window.clearInterval(t);
  }, [restLeft > 0]);

  useEffect(() => {
    const onNewRep = (ev: Event) => {
      const detail = (ev as CustomEvent<{ exercise_id: number; rest_seconds: number }>).detail;
      if (detail && detail.exercise_id === e.id && e.rest_seconds > 0) {
        setRestLeft(e.rest_seconds);
      }
    };
    window.addEventListener("rhythmsync:new-rep", onNewRep);
    return () => window.removeEventListener("rhythmsync:new-rep", onNewRep);
  }, [e.id, e.rest_seconds]);

  const act = async (fn: () => Promise<unknown>, msg: string) => {
    try { await fn(); nav.toast(msg); reload(); } catch (x) { nav.toast(String(x), "err"); }
  };

  const logRep = async (clean: boolean) => {
    if (logging) return;
    setLogging(true);
    try {
      await api.logAttempt(e.id, clean, note);
      setNote("");
      if (e.rest_seconds > 0) setRestLeft(e.rest_seconds);
      nav.toast(clean ? "Clean rep logged (+1)" : "Rough rep logged (+1)");
      reload();
    } catch (x) {
      nav.toast(String(x), "err");
    } finally {
      setLogging(false);
    }
  };

  const clipAndLaunch = async () => {
    if (!e.source_chart_id) return;
    const parsedStart = customStartSec.trim() !== "" ? Number(customStartSec) : NaN;
    const parsedEnd = customEndSec.trim() !== "" ? Number(customEndSec) : NaN;
    const maxSec = e.chart_length_ms != null ? Math.ceil(e.chart_length_ms / 1000) : Infinity;
    const startSec = Number.isFinite(parsedStart) ? Math.max(0, parsedStart) : (e.section ? e.section.start_ms / 1000 : 0);
    const endSec = Math.min(maxSec, Number.isFinite(parsedEnd) ? parsedEnd : (e.section ? e.section.end_ms / 1000 : 25));
    if (endSec <= startSec + 1) {
      nav.toast("End time must be at least 2 seconds after start time.", "err");
      return;
    }
    const startMs = Math.round(startSec * 1000);
    const endMs = Math.round(endSec * 1000);
    setClipping(true);
    try {
      const res = await api.createPracticeClip({
        chart_id: e.source_chart_id,
        start_ms: startMs,
        end_ms: endMs,
        lead_in_ms: Math.max(0, startMs - 1500),
        loops,
        focus_label: e.title,
        launch: true,
        exercise_id: e.id,
      });
      nav.toast(`${res.launched ? "Launched in Quaver" : "Saved .qp"}: ${res.title} (${res.note_count} notes · ${res.audio_note})`);
    } catch (x) {
      nav.toast(String(x), "err");
    } finally {
      setClipping(false);
    }
  };

  const openFull = async () => {
    if (!e.source_chart_id) return;
    try {
      const res = await api.launchInQuaver({ chartId: e.source_chart_id });
      nav.toast(res.mode === "app_only" ? `Opened Quaver — search for "${res.title}"` : `Opening ${res.title} in Quaver…`);
    } catch (x) {
      nav.toast(String(x), "err");
    }
  };

  const ev = e.evaluation;
  const retestGoalMetAt = "retest_goal_met_at" in e && typeof e.retest_goal_met_at === "number"
    ? e.retest_goal_met_at
    : null;
  const pct = Math.min(100, Math.round((totalReps / Math.max(1, e.target_reps)) * 100));
  const readyToFinish = totalReps >= e.target_reps || c?.stage === "retest_ready";

  const applyRecommendedRate = async () => {
    try {
      await api.updateExerciseRate(e.id, liveRate);
      nav.toast(`Updated drill speed target to ${liveRate.toFixed(2)}×`);
      reload();
    } catch (x) {
      nav.toast(String(x), "err");
    }
  };

  return (
    <div className="band">
      <div className="row wrap" style={{ alignItems: "flex-start", gap: 16 }}>
        <div style={{ flex: 1, minWidth: 220 }}>
          <div className="meta-line" style={{ marginBottom: 4 }}>
            <span className={`state-tag ${e.status === "active" ? "good" : ""}`}>{e.status === "active" ? "Active drill" : e.status}</span>
            {e.status === "active" && c && <span className="muted">{c.headline}</span>}
            <span className="sep">·</span>
            <span>started {fmtDate(e.created_at)}{e.completed_at ? ` · finished ${fmtDate(e.completed_at)}` : ""}</span>
          </div>
          <h2 style={{ margin: "4px 0", fontSize: compact ? 17 : 20, fontWeight: 600 }}>{e.title}</h2>
          {e.key_count == null && <span className="kind-tag">Key mode unknown</span>}
          <p className="muted small" style={{ margin: 0 }}>{e.purpose}</p>
          {e.status === "completed" && (
            <p className="small muted" style={{ margin: "4px 0 0" }}>
              {retestGoalMetAt != null
                ? <>Full-song goal met on {fmtDate(retestGoalMetAt)}. <span className="faint">{e.target}</span></>
                : ev.retest.n_plays + ev.retention.n_plays > 0
                  ? "Full-song goal still to reach."
                  : e.source_chart_id != null ? "Awaiting a measurable full-song retest." : "No source chart for a retest."}
            </p>
          )}
        </div>
        <div style={{ textAlign: "right", minWidth: 150 }}>
          <div className="mono" style={{ fontSize: 22, fontWeight: 600 }}>{totalReps}<span className="faint"> / {e.target_reps}</span></div>
          <div className="faint xs">
            {totalClean} clean{autoProgress > 0 ? ` · ${autoProgress} progress` : ""} · {autoReps} auto
          </div>
          <div className="progress-line" style={{ marginTop: 6 }}><i style={{ width: `${pct}%` }} /></div>
        </div>
      </div>

      {e.status === "active" && (
        <>
          <div className="drill-steps">
            <div className="drill-step">
              <span className="step-num">1</span>
              <div>
                <div className="faint xs">Chart &amp; speed</div>
                <div style={{ fontWeight: 500 }}>{e.chart_label ?? "Any chart with this pattern"}</div>
                <div className="faint xs mono">
                  Play at {liveRate.toFixed(2)}×{Math.abs(liveRate - e.rate) >= 0.025 ? ` (from ${e.rate.toFixed(2)}×)` : ""}
                </div>
              </div>
            </div>
            <div className="drill-step">
              <span className="step-num">2</span>
              <div>
                <div className="faint xs">Loop section</div>
                <div className="mono" style={{ fontWeight: 500 }}>
                  {e.section ? `${fmtTime(e.section.start_ms, liveRate)} – ${fmtTime(e.section.end_ms, liveRate)}` : "Full chart"}
                </div>
                <div className="faint xs">{e.section ? `Lead-in from ${fmtTime(e.section.lead_in_ms, liveRate)}` : "Stay relaxed"}</div>
              </div>
            </div>
            <div className="drill-step">
              <span className="step-num">3</span>
              <div>
                <div className="faint xs">Clean rep goal</div>
                <div style={{ fontWeight: 500 }}>{c ? c.threshold_label : e.target}</div>
                <div className="faint xs">
                  {c?.baseline_median != null
                    ? `Saved grading baseline ${fmtNum(c.baseline_median, 1)} ${unit}${c.latest_metric != null ? ` · Latest measured ${fmtNum(c.latest_metric, 1)} ${unit}` : ""}`
                    : rateReason}
                </div>
              </div>
            </div>
          </div>

          {c && (
            <div
              className={`callout small ${c.stage === "step_up" || c.stage === "retest_ready" ? "info" : c.stage === "step_down" || c.offset_confound_ms != null ? "warn" : ""}`}
              style={{ marginTop: 12 }}
            >
              <div className="row wrap" style={{ gap: 10 }}>
                <div style={{ flex: 1, minWidth: 220 }}>
                  <b style={{ fontWeight: 600 }}>Live coach: {c.headline}.</b>{" "}
                  <span className="muted">{c.detail}</span>
                </div>
                {rateDelta !== 0 && Math.abs(liveRate - e.rate) >= 0.025 && (
                  <button type="button" className="btn primary small" onClick={() => void applyRecommendedRate()}>
                    Set speed → {liveRate.toFixed(2)}×
                  </button>
                )}
              </div>
              {c.wins.length > 0 && (
                <div className="row wrap" style={{ gap: 8, marginTop: 8 }}>
                  {c.wins.map((winText, idx) => (
                    <span key={idx} className="state-tag good">{winText}</span>
                  ))}
                </div>
              )}
              {c.offset_confound_ms != null && (
                <div className="row wrap" style={{ gap: 8, marginTop: 8, paddingTop: 8, borderTop: "1px solid var(--line)" }}>
                  <span className="muted" style={{ flex: 1 }}>
                    <b>Offset note:</b> Heads averaged <span className="mono">{Math.abs(c.offset_confound_ms).toFixed(0)} ms {c.offset_confound_ms < 0 ? "early" : "late"}</span> here.
                  </span>
                  <button type="button" className="btn ghost small" onClick={() => nav.go("calibration", undefined, "offset")}>Open Calibration →</button>
                </div>
              )}
            </div>
          )}

          {e.instructions.length > 0 && (
            <div className="faint small" style={{ marginTop: 10 }}>
              <b style={{ color: "var(--text-2)", fontWeight: 550 }}>Focus cue:</b> {e.instructions[0]}
            </div>
          )}

          {restLeft > 0 && (
            <div className="callout info small row wrap" role="status" aria-live="polite" style={{ marginTop: 10, gap: 10 }}>
              <span className="mono" style={{ fontSize: 15, fontWeight: 600 }}>
                Rest {Math.floor(restLeft / 60)}:{String(restLeft % 60).padStart(2, "0")}
              </span>
              <span className="muted" style={{ flex: 1 }}>Shake out your hands and relax your forearms before the next rep.</span>
              <button type="button" className="btn ghost small" onClick={() => setRestLeft(0)}>Skip rest</button>
            </div>
          )}

          {e.source_chart_id && (
            <div className="row wrap" style={{ marginTop: 12, gap: 8 }}>
              <button type="button" className="btn primary small" disabled={clipping} onClick={() => void clipAndLaunch()}>
                {clipping ? "Building clip…" : "Clip & Launch Section"}
              </button>
              <button type="button" className="btn small" onClick={() => void openFull()}>
                {c?.stage === "retest_ready" ? "Retest full song (1.00×)" : "Open full song"}
              </button>
              <select className="input" value={loops} onChange={(x) => setLoops(Number(x.target.value))}>
                <option value={1}>1× clip</option>
                <option value={2}>2× loop</option>
                <option value={3}>3× loop</option>
              </select>
              <button type="button" className="btn ghost small" onClick={() => setShowCustomRange((v) => !v)}>
                {showCustomRange ? "Hide range" : "Custom range"}
              </button>
              {showCustomRange && (
                <>
                  <input className="input mono" type="number" min={0} style={{ width: 68 }} value={customStartSec} onChange={(x) => setCustomStartSec(x.target.value)} placeholder="start s" />
                  <span className="faint small">–</span>
                  <input className="input mono" type="number" min={1} style={{ width: 68 }} value={customEndSec} onChange={(x) => setCustomEndSec(x.target.value)} placeholder="end s" />
                </>
              )}
            </div>
          )}

          {gradedReps.length > 0 && (
            <div style={{ marginTop: 14 }}>
              <div className="xs faint" style={{ marginBottom: 6 }}>
                Auto-graded reps ({autoClean} clean{autoProgress > 0 ? `, ${autoProgress} improving` : ""} of {autoReps})
              </div>
              <div className="clean-list">
                {gradedReps.slice(0, 6).map((g, i) => {
                  const tier = g.tier;
                  const tierLabel = tier === "clean" ? "Clean" : tier === "progress" ? "Progress" : "Building";
                  const tierCls = tier === "clean" ? "good" : tier === "progress" ? "accent" : "warn";
                  return (
                    <div key={g.play_id ?? i} className="row wrap small" style={{ padding: "7px 4px", borderTop: i ? "1px solid var(--line)" : undefined, gap: 8 }}>
                      <span className={`state-tag ${tierCls}`}>{tierLabel}</span>
                      <span className="mono" style={{ fontWeight: 500 }}>{g.rate.toFixed(2)}×</span>
                      {g.is_warmup && <span className="faint xs">warm-up</span>}
                      {g.win && <span className="xs muted">{g.win}</span>}
                      <span className="muted" style={{ flex: 1, minWidth: 160 }}>{g.reason}</span>
                      <span className="faint xs">{fmtDateTime(g.played_at_ms)}</span>
                      {g.play_id != null && (
                        <button type="button" className="btn ghost small" onClick={() => nav.go("session", g.play_id!, "review")}>
                          Inspect <IArrow />
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {drillGuides.length > 0 && (
            <div style={{ marginTop: 12 }}>
              <div className="faint xs" style={{ marginBottom: 6 }}>Technique guides for this drill</div>
              <div className="row wrap" style={{ gap: 6 }}>
                {drillGuides.map((g) => (
                  <button
                    key={g.id}
                    type="button"
                    className="btn ghost small"
                    title={`${g.summary} (${g.creator})`}
                    onClick={() => api.openExternalUrl(g.url).catch((err) => nav.toast(String(err), "err"))}
                  >
                    ▶ {g.title} <span className="faint">· {g.creator}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          <div className="row wrap" style={{ marginTop: 12, paddingTop: 10, borderTop: "1px solid var(--line)", gap: 8 }}>
            <span className="faint xs" style={{ flex: 1 }}>
              Finished Quaver replays auto-sync and grade every ~3 s.
            </span>
            <button
              type="button"
              className={`btn small ${readyToFinish ? "primary" : ""}`}
              onClick={async () => {
                if (!readyToFinish && !confirm(`You have ${totalReps} of ${e.target_reps} target reps. Mark this drill finished anyway?`)) return;
                try {
                  const res = await api.setExerciseStatus(e.id, "completed");
                  const extra = [
                    res.synced_plays > 0 ? `synced ${res.synced_plays} plays` : null,
                    res.cleanup && res.cleanup.removed_folders > 0 ? `cleaned ${res.cleanup.removed_folders} clip${res.cleanup.removed_folders === 1 ? "" : "s"}` : null,
                  ].filter(Boolean).join(" · ");
                  nav.toast(`Drill finished${extra ? ` (${extra})` : ""}. Replay the full chart over the next few days to verify retention.`);
                  nav.bump();
                } catch (x) {
                  nav.toast(String(x), "err");
                }
              }}
            >
              Finish drill
            </button>
            <button
              type="button"
              className="btn ghost small"
              onClick={async () => {
                if (!confirm("Drop this drill? Synced and logged reps are kept under History.")) return;
                try {
                  const res = await api.setExerciseStatus(e.id, "abandoned");
                  const cleaned = res.cleanup?.removed_folders ?? 0;
                  nav.toast(cleaned > 0 ? `Drill dropped · cleaned ${cleaned} clip${cleaned === 1 ? "" : "s"}` : "Drill dropped");
                  nav.bump();
                } catch (x) {
                  nav.toast(String(x), "err");
                }
              }}
            >
              Drop
            </button>
          </div>

          <details className="adv-pop" style={{ marginTop: 10 }}>
            <summary>Manual rep log (optional fallback)</summary>
            <div className="adv-body">
              <div className="row wrap" style={{ gap: 8 }}>
                <button type="button" className="btn small" disabled={logging} onClick={() => void logRep(true)}>
                  <ICheck /> +1 Clean rep
                </button>
                <button type="button" className="btn small" disabled={logging} onClick={() => void logRep(false)}>
                  +1 Rough rep
                </button>
                <input className="input" style={{ flex: 1, minWidth: 160 }} placeholder="Optional note" value={note} onChange={(x) => setNote(x.target.value)} />
              </div>
            </div>
          </details>
        </>
      )}

      <details className="adv-pop" style={{ marginTop: 12 }}>
        <summary>Practice cues, 5-phase evaluation &amp; rep log ({e.attempts.length})</summary>
        <div className="adv-body">
          <div className="xs faint" style={{ marginBottom: 6 }}>How to practice</div>
          <ol className="small muted" style={{ margin: "0 0 14px", paddingLeft: 18, lineHeight: 1.6 }}>{e.instructions.map((x, i) => <li key={i}>{x}</li>)}</ol>

          <div className="xs faint" style={{ marginBottom: 8 }}>5-phase measurement ({e.metric_key}, lower is better)</div>
          <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))", gap: 10 }}>
            {[ev.baseline, ev.practice, ev.retest, ev.retention, ev.transfer].map((p) => <PhaseCell key={p.label} p={p} unit={unit} />)}
          </div>

          {e.attempts.length > 0 && (
            <div style={{ marginTop: 14 }}>
              <div className="xs faint" style={{ marginBottom: 6 }}>Logged reps</div>
              {e.attempts.slice(0, 12).map((a, i) => (
                <div key={i} className="xs faint">{fmtDateTime(a.logged_at)} · <b style={{ color: a.clean ? "var(--green)" : "var(--amber)", fontWeight: 500 }}>{a.clean ? "clean" : "rough"}</b>{a.note ? ` · ${a.note}` : ""}</div>
              ))}
            </div>
          )}

          {e.status !== "active" && (
            <div className="row" style={{ marginTop: 12 }}>
              <span className="spacer" />
              <button type="button" className="btn ghost danger small" onClick={() => { if (confirm("Delete this drill and its logged reps?")) void act(() => api.deleteExercise(e.id), "Drill deleted"); }}>
                Delete drill
              </button>
            </div>
          )}
        </div>
      </details>
    </div>
  );
}

function WeaknessRow({
  item, isActive, busy, onStart,
}: {
  item: WeaknessItem; isActive: boolean; busy: boolean;
  onStart: (opts?: { rate?: number | null; reps?: number; rest?: number; notes?: string; chartId?: number | null }) => void;
}) {
  const nav = useNav();
  const [reps, setReps] = useState(5);
  const [rest, setRest] = useState(60);
  const [rate, setRate] = useState<string>("");
  const [notes, setNotes] = useState("");
  const [pickIdx, setPickIdx] = useState(0);
  const { weakness: w, needs_retest, recently_completed_at } = item;
  const retestGoalMetAt = "retest_goal_met_at" in item && typeof item.retest_goal_met_at === "number"
    ? item.retest_goal_met_at
    : null;
  const choices: Suggestion[] = [
    ...(item.suggestion ? [item.suggestion] : []),
    ...(item.alternatives ?? []),
  ];
  const s = choices[pickIdx % Math.max(1, choices.length)] ?? null;
  const t = w.template;
  const present = w.evidence.filter((e) => e.present);
  const wUnit = w.metric_key.includes("early_release") || w.metric_key.startsWith("ln:co_hold") || w.metric_key.endsWith(":miss_rate") ? "%" : " ms";

  useEffect(() => {
    setPickIdx(0);
  }, [w.key, item.suggestion?.chart_id]);

  return (
    <div className="band">
      <div className="row wrap" style={{ gap: 12 }}>
        <div style={{ flex: 1, minWidth: 240 }}>
          <div className="row wrap" style={{ gap: 8 }}>
            <b style={{ fontWeight: 550, fontSize: 15 }}>{t ? t.title : w.title}</b>
            <span className={`state-tag ${w.status === "verified" ? "good" : ""}`}>
              {w.status === "verified" ? "Verified" : "Emerging"} · {w.plays_present}/{w.plays_eligible}
            </span>
            {retestGoalMetAt != null && (
              <span className="state-tag good" title={fmtDate(retestGoalMetAt)}>Full-song goal met</span>
            )}
            {retestGoalMetAt != null && !needs_retest && (
              <span className="state-tag warn">Weakness recurred</span>
            )}
            {needs_retest && retestGoalMetAt == null && (
              <span className="state-tag accent" title={recently_completed_at ? fmtDate(recently_completed_at) : undefined}>
                Completed · goal pending on full song
              </span>
            )}
          </div>
          <div className="small muted" style={{ marginTop: 3 }}>
            {w.title}
            {s && <> · <span className="faint">{s.chart_label} ({fmtTime(s.section.start_ms, s.rate)}–{fmtTime(s.section.end_ms, s.rate)})</span></>}
          </div>
        </div>
        <Sparkline values={[...w.evidence].reverse().map((e) => e.value)} width={104} height={26} />
        {choices.length > 1 && !isActive && (
          <button
            type="button"
            className="btn ghost small"
            title="Switch to another song containing this pattern"
            onClick={() => setPickIdx((i) => (i + 1) % choices.length)}
          >
            <ILoop /> Swap song ({(pickIdx % choices.length) + 1}/{choices.length})
          </button>
        )}
        {isActive ? (
          <span className="state-tag good">Active</span>
        ) : t ? (
          <button type="button" className="btn small" disabled={busy} onClick={() => onStart({ chartId: s?.chart_id ?? null })}>
            {needs_retest ? "Drill new song" : "Start drill"}
          </button>
        ) : null}
      </div>

      <details className="adv-pop" style={{ marginTop: 10 }}>
        <summary>Evidence &amp; custom drill settings</summary>
        <div className="adv-body">
          <div className="grid" style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)", gap: 16 }}>
            <InsightView i={w.example} />
            <div>
              <div className="faint xs" style={{ marginBottom: 6 }}>Recent plays where it appeared</div>
              <div className="stack" style={{ gap: 4 }}>
                {present.slice(0, 5).map((e) => (
                  <div key={e.play_id} className="row small click" onClick={() => nav.go("session", e.play_id, "review")}>
                    <span className="mono" style={{ width: 64 }}>{fmtNum(e.value)}{wUnit}</span>
                    <span className="muted ellipsis" style={{ flex: 1 }}>{e.chart_label}</span>
                    <span className="faint xs">{fmtDate(e.played_at_ms)}</span>
                  </div>
                ))}
              </div>
            </div>
          </div>
          {t && !isActive && (
            <div className="row wrap" style={{ marginTop: 12, paddingTop: 12, borderTop: "1px solid var(--line)" }}>
              <label className="small muted">Reps <input className="input" type="number" min={1} max={50} value={reps} onChange={(e) => setReps(Number(e.target.value))} style={{ width: 66 }} /></label>
              <label className="small muted">Rest (s) <input className="input" type="number" min={0} max={1800} value={rest} onChange={(e) => setRest(Number(e.target.value))} style={{ width: 74 }} /></label>
              <label className="small muted">Rate <input className="input" type="number" step={0.05} min={0.5} max={2} placeholder={String(t.suggested_rate)} value={rate} onChange={(e) => setRate(e.target.value)} style={{ width: 74 }} /></label>
              <input className="input" style={{ flex: 1, minWidth: 160 }} placeholder="Notes (optional)" value={notes} onChange={(e) => setNotes(e.target.value)} />
              <button
                type="button"
                className="btn primary small"
                disabled={busy}
                onClick={() => {
                  const safeReps = Math.min(50, Math.max(1, Number.isFinite(reps) ? Math.round(reps) : 5));
                  const safeRest = Math.min(1800, Math.max(0, Number.isFinite(rest) ? Math.round(rest) : 60));
                  const parsedRate = rate.trim() !== "" ? Number(rate) : null;
                  const safeRate = parsedRate != null && Number.isFinite(parsedRate) ? Math.min(2.0, Math.max(0.5, parsedRate)) : null;
                  onStart({ rate: safeRate, reps: safeReps, rest: safeRest, notes, chartId: s?.chart_id ?? null });
                }}
              >
                Start custom drill
              </button>
            </div>
          )}
        </div>
      </details>
    </div>
  );
}

function PhaseCell({ p, unit }: { p: Phase; unit: string }) {
  return (
    <div className="compare-tile">
      <div className="row" title={p.description}><b style={{ fontWeight: 550 }}>{p.label === "Baseline" ? "Comparison baseline" : p.label}</b><span className="grow" /><span className="faint xs mono">{p.n_plays}</span></div>
      <div className="mono" style={{ fontSize: 17, margin: "4px 0" }}>{p.median != null ? `${fmtNum(p.median)} ${unit}` : "—"}</div>
      {p.vs_baseline && <><CiTrack ci={p.vs_baseline} span={10} /><div className="faint xs">{fmtCi(p.vs_baseline, unit)}</div></>}
      <div className="xs muted" style={{ marginTop: 4 }}>{p.verdict}</div>
    </div>
  );
}

const GUIDE_TABS: { k: "all" | GuideCategory; label: string }[] = [
  { k: "warmup", label: "Before You Play" },
  { k: "hands", label: "Finger Control" },
  { k: "ln", label: "Long Notes" },
  { k: "jacks", label: "Jacks & Chords" },
  { k: "streams", label: "Streams & Trills" },
  { k: "timing", label: "Timing & Reading" },
  { k: "pain", label: "If Your Hands Hurt" },
  { k: "all", label: "All guides" },
];

function HandGuidesLibrary() {
  const nav = useNav();
  const [tab, setTab] = useState<"all" | GuideCategory>("warmup");
  const list: VideoGuide[] = tab === "all"
    ? VIDEO_GUIDES.filter((g) => g.category !== "pain")
    : VIDEO_GUIDES.filter((g) => g.category === tab);

  const openGuide = (g: VideoGuide) => {
    api.openExternalUrl(g.url).catch((err) => nav.toast(String(err), "err"));
  };

  return (
    <div className="stack" style={{ gap: 16 }}>
      <div className="callout warn small" role="alert">
        <b style={{ fontWeight: 600 }}>Hand safety:</b> {HAND_SAFETY_NOTE}
      </div>
      <div className="row wrap" style={{ gap: 6 }}>
        {GUIDE_TABS.map((t) => (
          <button key={t.k} type="button" className={`btn small ${tab === t.k ? "on-outline" : "ghost"}`} onClick={() => setTab(t.k)}>
            {t.label}
          </button>
        ))}
      </div>
      <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(280px, 1fr))", gap: 12 }}>
        {list.map((g) => (
          <button
            key={g.id}
            type="button"
            className="guide-tile"
            onClick={() => openGuide(g)}
          >
            <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
              <span className="xs" style={{ color: "var(--violet)", fontWeight: 600 }}>▶ YouTube</span>
              <span className="faint xs">{g.creator}</span>
            </div>
            <div style={{ fontWeight: 600, fontSize: 14, color: "var(--text)" }}>{g.title}</div>
            <div className="muted xs" style={{ lineHeight: 1.48 }}>{g.summary}</div>
          </button>
        ))}
      </div>
    </div>
  );
}
