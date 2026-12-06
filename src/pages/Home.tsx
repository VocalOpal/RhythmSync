// Today — Personal Coaching Overview (Concept A: Personal Coach + Concept D: Rhythm Companion).
// Enforces the Today information budget: one dominant priority, three honest supporting metrics,
// a data-derived recent timing cadence strip, and recent activity journal.
import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { IAnalysis, IArrow, IFolder, IPlay } from "../components/Icons";
import {
  Cover,
  Empty,
  ErrorNote,
  Grade,
  Loading,
  OverflowMenu,
  TimingCadenceStrip,
  useLoad,
  useNav,
  type Page,
} from "../components/ui";
import { api } from "../lib/api";
import { fmtDateTime, fmtMs, fmtNum } from "../lib/format";
import { describeReport, pickAndImport, syncAllGames } from "../lib/importing";

export function Home() {
  const nav = useNav();
  const { data, error } = useLoad(() => Promise.all([api.getHome(), api.appInfo(), api.getGrowth(10)]), [nav.version]);
  const [busy, setBusy] = useState(false);
  const [choosingFolder, setChoosingFolder] = useState(false);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      const r = await fn();
      if (r && typeof r === "object" && "imported" in r) nav.toast(describeReport(r as never));
      nav.bump();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setBusy(false);
    }
  };

  const chooseQuaver = async () => {
    setChoosingFolder(true);
    try {
      const path = await open({ directory: true, title: "Select your Quaver folder" });
      if (typeof path !== "string") return;
      await api.setQuaverDir(path);
      nav.toast("Quaver folder saved");
      nav.bump();
    } catch (e) {
      nav.toast(String(e), "err");
    } finally {
      setChoosingFolder(false);
    }
  };

  if (error) return <div className="page-calm"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;

  const [home, info, growth] = data;
  const displayName = nav.settings.display_name?.trim();
  const liveWatchOn = nav.settings.auto_sync_quaver !== "0" && (Boolean(info.quaver_dir) || Boolean(info.games?.includes("osu_mania")));
  const latestPlay = home.recent[0] ?? null;

  const onboardingSteps: { done: boolean; label: string; act: () => void }[] = [
    { done: Boolean(info.quaver_dir) || Boolean(info.games?.includes("osu_mania")), label: "Connect game folder", act: () => nav.goGames("quaver") },
    { done: home.total_plays > 0, label: "Import replays", act: () => void run(syncAllGames) },
    { done: !home.calibration_tasks.some((t) => t.key === "audio_tap" || t.key === "visual_tap"), label: "Run a tap test", act: () => nav.go("calibration", undefined, "taps") },
    { done: home.active_exercises.length > 0 || home.validated_plays >= 5, label: "Start a focused drill", act: () => nav.go("training", undefined, "drills") },
  ];
  const pendingSteps = onboardingSteps.filter((s) => !s.done);

  // Real supporting metrics (never conflate a single play with an aggregate window).
  const accCmp = growth.comparisons.find((c) => c.key === "accuracy") ?? null;
  const biasCmp = growth.comparisons.find((c) => c.key === "bias") ?? null;
  const spreadCmp = growth.comparisons.find((c) => c.key === "spread") ?? null;

  const measurableRecent = home.recent.filter((p) => p.bias != null && Number.isFinite(p.bias));
  const earlyRecentCount = measurableRecent.filter((p) => p.bias! < -6).length;
  const lateRecentCount = measurableRecent.filter((p) => p.bias! > 6).length;
  const timingPatternNote =
    measurableRecent.length >= 2
      ? earlyRecentCount === measurableRecent.length
        ? `Early in all ${measurableRecent.length} recent measurable plays`
        : lateRecentCount === measurableRecent.length
          ? `Late in all ${measurableRecent.length} recent measurable plays`
          : earlyRecentCount > measurableRecent.length / 2
            ? `Early in ${earlyRecentCount} of last ${measurableRecent.length} plays`
            : lateRecentCount > measurableRecent.length / 2
              ? `Late in ${lateRecentCount} of last ${measurableRecent.length} plays`
              : `Mixed direction across last ${measurableRecent.length} plays`
      : latestPlay?.game_offset_ms != null
        ? `Game offset ${latestPlay.game_offset_ms} ms`
        : "Note-head median";

  const activeDrill = home.active_exercises[0] ?? null;
  const topWeakness = home.weaknesses[0] ?? null;

  const runPrimaryAction = () => {
    const action = home.next.action;
    if (action === "scan") {
      void run(syncAllGames);
    } else if (action === "devices") {
      nav.goGames("profiles");
    } else if (action === "training") {
      nav.go("training", undefined, activeDrill ? "drills" : "today");
    } else if (action === "calibration") {
      nav.go("calibration", undefined, "offset");
    } else {
      nav.go(action as Page);
    }
  };

  const primaryCtaLabel =
    home.next.action === "scan"
      ? busy ? "Syncing…" : "Sync replays"
      : activeDrill
        ? "Continue drill"
        : home.next.action === "training"
          ? "Start today's practice"
          : home.next.action === "calibration"
            ? "Open Calibration Lab"
            : home.next.action === "devices"
              ? "Set up hardware profile"
              : "Browse plays";

  const heroEyebrow = activeDrill
    ? `Active drill · ${activeDrill.auto_reps ?? 0}/${activeDrill.target_reps} reps`
    : topWeakness
      ? `Primary focus · ${home.key_count ? `${home.key_count}K · ` : ""}${topWeakness.plays_present}/${topWeakness.plays_eligible} recent plays`
      : home.total_plays === 0
        ? "Getting started"
        : "Today's focus";

  // Metric 1: Accuracy (aggregate window if available, else explicitly labelled latest play)
  const hasAccWindow = accCmp?.now != null && Number.isFinite(accCmp.now);
  const accVal = hasAccWindow
    ? `${accCmp!.now!.toFixed(1)}%`
    : latestPlay
      ? `${latestPlay.accuracy.toFixed(2)}%`
      : "—";
  const accLabel = hasAccWindow ? `Recent median (${growth.window} plays)` : "Latest play accuracy";
  const accDiff = accCmp?.diff?.estimate;
  const accSub =
    hasAccWindow && accDiff != null && Number.isFinite(accDiff)
      ? `${accDiff >= 0 ? "+" : "−"}${Math.abs(accDiff).toFixed(1)} pp vs earlier ${growth.window} plays`
      : hasAccWindow && accCmp?.sentence
        ? accCmp.sentence
        : latestPlay
          ? `${latestPlay.title} · ${latestPlay.grade}`
          : "Sync replays to measure";

  // Metric 2: Timing bias (aggregate window if available, else latest play)
  const hasBiasWindow = biasCmp?.now != null && Number.isFinite(biasCmp.now);
  const biasRaw = hasBiasWindow ? biasCmp!.now! : latestPlay?.bias ?? null;
  const biasVal = biasRaw != null ? fmtMs(biasRaw) : "—";
  const biasTone =
    biasRaw == null
      ? undefined
      : Math.abs(biasRaw) <= 6
        ? "good"
        : Math.abs(biasRaw) > 15
          ? "warn"
          : "accent";
  const biasLabel = hasBiasWindow ? `Timing centre (${growth.window} plays)` : "Latest timing centre";

  // Metric 3: Spread (MAD)
  const hasSpreadWindow = spreadCmp?.now != null && Number.isFinite(spreadCmp.now);
  const spreadVal = hasSpreadWindow
    ? `${fmtNum(spreadCmp!.now!)} ms`
    : latestPlay?.spread != null
      ? `${fmtNum(latestPlay.spread)} ms`
      : "—";
  const spreadLabel = hasSpreadWindow ? `Consistency · MAD (${growth.window} plays)` : "Latest spread (MAD)";
  const spreadDiff = spreadCmp?.diff?.estimate;
  const spreadSub =
    hasSpreadWindow && spreadDiff != null && Number.isFinite(spreadDiff)
      ? `${spreadDiff <= 0 ? "Tighter by" : "Wider by"} ${Math.abs(spreadDiff).toFixed(1)} ms vs earlier`
      : hasSpreadWindow && spreadCmp?.sentence
        ? spreadCmp.sentence
        : "Lower is tighter";

  return (
    <div className="page-calm">
      {home.hero_image && (
        <div className="home-hero-strip" aria-hidden="true">
          <img src={home.hero_image} alt="" />
        </div>
      )}

      {/* Quiet status line — Linear restraint, zero redundant title header */}
      <div className="today-top">
        <div className="today-greeting">
          {displayName && <span style={{ color: "var(--text)", fontWeight: 550 }}>{displayName}</span>}
          {displayName && <span className="sep">·</span>}
          <span className={`live-dot-label ${liveWatchOn ? "on" : ""}`}>
            <i aria-hidden="true" />
            {liveWatchOn ? "Live sync active" : info.quaver_dir ? "Manual sync" : "No game folder connected"}
          </span>
          <span className="sep">·</span>
          <span className="mono">{home.validated_plays.toLocaleString()} validated {home.key_count ? `${home.key_count}K ` : ""}plays</span>
        </div>
        <div className="row" style={{ gap: 6 }}>
          {!info.quaver_dir && !info.games?.includes("osu_mania") && (
            <button type="button" className="btn small" disabled={busy || choosingFolder} onClick={() => void chooseQuaver()}>
              <IFolder /> Connect Quaver
            </button>
          )}
          <OverflowMenu
            label="Actions"
            items={[
              { id: "sync", label: "Sync replays (Quaver, osu!)", disabled: busy, onSelect: () => void run(syncAllGames) },
              { id: "import", label: "Import replay / chart files…", disabled: busy, onSelect: () => void run(pickAndImport) },
              { id: "palette", label: "Command palette", hint: "Ctrl+K", onSelect: nav.openCommandPalette },
            ]}
          />
        </div>
      </div>

      {/* LEVEL 1 & 2: Single Dominant Coaching Priority */}
      <section className="coach-hero" aria-label="Today's primary coaching priority">
        <div className="coach-hero-eyebrow">
          <span>{heroEyebrow}</span>
        </div>
        <h1 className="coach-hero-title">{home.next.title}</h1>
        <p className="coach-hero-detail">{home.next.detail}</p>
        <div className="coach-hero-actions">
          <button type="button" className="btn primary" disabled={busy} onClick={runPrimaryAction}>
            {primaryCtaLabel} <IArrow />
          </button>
          {latestPlay && (
            <>
              <button type="button" className="btn" onClick={() => nav.go("session", latestPlay.id, "review")}>
                <IAnalysis /> Review latest play
              </button>
              <button type="button" className="btn ghost" onClick={() => nav.go("session", latestPlay.id, "replay")}>
                <IPlay /> Replay Studio
              </button>
            </>
          )}
        </div>
      </section>

      {/* Budget: Three Supporting Metrics (real measurements only) */}
      {home.total_plays > 0 ? (
        <section className="coach-metrics" aria-label="Supporting performance metrics">
          <div className="coach-metric">
            <span className="coach-metric-label">{accLabel}</span>
            <span className="coach-metric-val">{accVal}</span>
            <span className="coach-metric-sub">{accSub}</span>
          </div>
          <div className="coach-metric">
            <span className="coach-metric-label">{biasLabel}</span>
            <span className={`coach-metric-val ${biasTone ?? ""}`}>{biasVal}</span>
            <span className="coach-metric-sub">{timingPatternNote}</span>
          </div>
          <div className="coach-metric">
            <span className="coach-metric-label">{spreadLabel}</span>
            <span className="coach-metric-val">{spreadVal}</span>
            <span className="coach-metric-sub">{spreadSub}</span>
          </div>
        </section>
      ) : (
        <section className="card" style={{ marginBottom: 22 }}>
          <Empty title="No plays imported yet">
            <p className="small muted" style={{ margin: "0 0 14px" }}>
              Connect your Quaver or osu! folder, or import local replays and charts (.qr/.qua, .osr/.osu). Everything stays offline on this computer.
            </p>
            <div className="row" style={{ justifyContent: "center", gap: 8 }}>
              <button type="button" className="btn primary" disabled={busy || choosingFolder} onClick={() => void chooseQuaver()}>
                <IFolder /> Connect Quaver folder
              </button>
              <button type="button" className="btn" disabled={busy} onClick={() => void run(pickAndImport)}>
                Import files
              </button>
            </div>
          </Empty>
        </section>
      )}

      {/* Data-Derived Rhythm Motif: Recent Timing Cadence across real plays */}
      {measurableRecent.length >= 2 && (
        <section className="band" style={{ marginBottom: 20 }} aria-label="Recent timing pattern">
          <div className="section-head" style={{ marginBottom: 10 }}>
            <h3>Recent timing cadence</h3>
            <span className="faint xs">Each tick is a recent play · rose marks latest</span>
            <span className="grow" />
            <button type="button" className="btn ghost small" onClick={() => nav.go("calibration", undefined, "offset")}>
              Offset lab <IArrow />
            </button>
          </div>
          <TimingCadenceStrip
            plays={home.recent}
            onSelectPlay={(id) => nav.go("session", id, "review")}
          />
        </section>
      )}

      {/* Chronological Activity Journal (Latest sitting + Recent plays) */}
      {home.recent.length > 0 && (
        <section className="today-activity-card" aria-label="Recent activity">
          <div className="section-head" style={{ marginBottom: 8 }}>
            <h2>Recent activity</h2>
            {growth.latest_sitting && growth.latest_sitting.runs.length >= 2 && (
              <button
                type="button"
                className="btn ghost small"
                style={{ color: "var(--violet)" }}
                onClick={() => nav.go("progress", undefined, "sitting")}
              >
                Latest sitting ({growth.latest_sitting.runs.length} plays) · {growth.latest_sitting.headline}
              </button>
            )}
            <span className="grow" />
            <button type="button" className="btn ghost small" onClick={() => nav.go("library")}>
              All {home.total_plays.toLocaleString()} plays <IArrow />
            </button>
          </div>

          <div className="stack" style={{ gap: 2 }}>
            {home.recent.slice(0, 5).map((p) => (
              <button
                key={p.id}
                type="button"
                className="journal-row"
                onClick={() => nav.go("session", p.id, "review")}
              >
                <Cover play={p} size={36} />
                <div style={{ minWidth: 0 }}>
                  <div className="journal-row-title">{p.title}</div>
                  <div className="journal-row-sub">
                    {p.key_count ? <span className="kind-tag mono">{p.key_count}K</span> : null} {p.difficulty_name}
                    {p.rate !== 1 ? ` · ${p.rate}×` : ""}
                    {p.spread != null ? ` · ${p.spread.toFixed(1)} ms MAD` : ""}
                    {" · "}
                    {fmtDateTime(p.played_at)}
                  </div>
                </div>
                <span className="mono xs faint" style={{ minWidth: 68, textAlign: "right" }}>
                  {p.bias != null ? fmtMs(p.bias) : "—"}
                </span>
                <span className="mono" style={{ fontWeight: 550, minWidth: 62, textAlign: "right" }}>
                  {p.accuracy.toFixed(2)}%
                </span>
                <Grade g={p.grade} />
              </button>
            ))}
          </div>
        </section>
      )}

      {/* Quiet Remaining Setup Strip (only shown while steps remain) */}
      {pendingSteps.length > 0 && (
        <section className="open-section" style={{ marginTop: 18 }}>
          <div className="row wrap" style={{ gap: 10, justifyContent: "space-between" }}>
            <div>
              <strong style={{ fontSize: 13, fontWeight: 550 }}>Finish setup ({pendingSteps.length} left)</strong>
              <span className="faint xs" style={{ marginLeft: 8 }}>Next: {pendingSteps[0].label}</span>
            </div>
            <div className="row wrap" style={{ gap: 6 }}>
              {onboardingSteps.map((s) => (
                <button
                  key={s.label}
                  type="button"
                  className={`btn small ${s.done ? "ghost" : ""}`}
                  disabled={busy}
                  onClick={s.act}
                >
                  {s.done ? "✓" : "○"} {s.label}
                </button>
              ))}
            </div>
          </div>
        </section>
      )}
    </div>
  );
}
