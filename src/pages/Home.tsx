import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { IAnalysis, IArrow, IFolder, IPlay, IProgress, ISync, ITarget, ITraining } from "../components/Icons";
import {
  Cover,
  Empty,
  ErrorNote,
  Grade,
  Loading,
  OverflowMenu,
  SignedTimingGauge,
  Status,
  TelemetryStrip,
  useLoad,
  useNav,
  type Page,
} from "../components/ui";
import { api } from "../lib/api";
import { fmtDateTime, fmtNum } from "../lib/format";
import { describeReport, pickAndImport, syncAllGames } from "../lib/importing";

export function Home() {
  const nav = useNav();
  const { data, error } = useLoad(() => Promise.all([api.getHome(), api.appInfo(), api.getGrowth(10)]), [nav.version]);
  const [busy, setBusy] = useState(false);
  const [choosingFolder, setChoosingFolder] = useState(false);

  const run = async (fn: () => Promise<any>) => {
    setBusy(true);
    try {
      const r = await fn();
      if (r) nav.toast(describeReport(r));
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

  if (error) return <div className="page-inner"><ErrorNote error={error} /></div>;
  if (!data) return <Loading />;

  const [home, info, growth] = data;
  const liveWatchOn = nav.settings.auto_sync_quaver !== "0" && (Boolean(info.quaver_dir) || Boolean(info.games?.includes("osu_mania")));
  const latestPlay = home.recent[0] ?? null;

  const onboardingSteps: { done: boolean; label: string; act: () => void }[] = [
    { done: Boolean(info.quaver_dir), label: "Connect Quaver folder", act: () => nav.go("devices", undefined, "quaver") },
    { done: home.total_plays > 0, label: "Import your replays", act: () => void run(syncAllGames) },
    { done: !home.calibration_tasks.some((t) => t.key === "audio_tap" || t.key === "visual_tap"), label: "Run a tap calibration test", act: () => nav.go("calibration", undefined, "taps") },
    { done: home.active_exercises.length > 0 || home.validated_plays >= 5, label: "Start a focused weakness drill", act: () => nav.go("training", undefined, "drills") },
  ];
  const pendingSteps = onboardingSteps.filter((s) => !s.done);
  const accCmp = growth.comparisons.find((c) => c.key === "accuracy") ?? null;
  const spreadCmp = growth.comparisons.find((c) => c.key === "spread") ?? null;

  return (
    <div className="page-inner">
      {home.hero_image && (
        <div className="home-hero-strip" aria-hidden="true">
          <img src={home.hero_image} alt="" />
        </div>
      )}

      {/* Studio Header: Latest play focal identity or intake */}
      <header className="page-header">
        <div className="page-header-copy">
          <div className="meta-line" style={{ marginBottom: 6 }}>
            <span className={`live-dot-label ${liveWatchOn ? "on" : ""}`}>
              <i aria-hidden="true" />
              {liveWatchOn ? "Live sync active" : info.quaver_dir ? "Manual sync" : "Quaver not connected"}
            </span>
            <span className="sep">·</span>
            <span className="mono">{home.validated_plays}/{home.total_plays} validated plays</span>
            {growth.latest_sitting && (
              <>
                <span className="sep">·</span>
                <span>Latest sitting: {growth.latest_sitting.runs.length} plays</span>
              </>
            )}
          </div>
          {latestPlay ? (
            <>
              <h1 className="page-title">{latestPlay.title}</h1>
              <p className="page-sub">
                {latestPlay.artist} · {latestPlay.key_count ?? "?"}K {latestPlay.difficulty_name}
                {latestPlay.rate !== 1 ? ` · ${latestPlay.rate}×` : ""} · {fmtDateTime(latestPlay.played_at)}
              </p>
            </>
          ) : (
            <>
              <h1 className="page-title">RhythmSync</h1>
              <p className="page-sub">Local-first replay verification, timing calibration, and adaptive Quaver practice.</p>
            </>
          )}
        </div>
        <div className="page-header-actions">
          {latestPlay && (
            <>
              <button type="button" className="btn primary" onClick={() => nav.go("session", latestPlay.id, "review")}>
                <IAnalysis /> Review play
              </button>
              <button type="button" className="btn" onClick={() => nav.go("session", latestPlay.id, "replay")}>
                <IPlay /> Replay Studio
              </button>
            </>
          )}
          {!info.quaver_dir && (
            <button type="button" className={`btn ${latestPlay ? "" : "primary"}`} disabled={busy || choosingFolder} onClick={() => void chooseQuaver()}>
              <IFolder /> Choose Quaver folder
            </button>
          )}
          {(!latestPlay || !info.quaver_dir) && (
            <button type="button" className={`btn ${info.quaver_dir ? "primary" : ""}`} disabled={busy || choosingFolder} onClick={() => void run(syncAllGames)}>
              <ISync /> {busy ? "Syncing…" : "Sync Quaver"}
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
      </header>

      {/* Four-reading telemetry strip for the latest play */}
      {latestPlay ? (
        <section className="band" aria-label="Latest play measurements" style={{ marginBottom: 20 }}>
          <div className="row" style={{ justifyContent: "space-between", marginBottom: 10 }}>
            <div className="row" style={{ gap: 8 }}>
              <Grade g={latestPlay.grade} />
              <Status s={latestPlay.status} />
            </div>
            <button type="button" className="btn ghost small" onClick={() => nav.go("session", latestPlay.id, "technical")}>
              Technical details <IArrow />
            </button>
          </div>
          <TelemetryStrip
            items={[
              {
                label: "Accuracy",
                value: `${latestPlay.accuracy.toFixed(2)}%`,
                sub: accCmp && accCmp.now != null ? `Recent median ${accCmp.now.toFixed(1)}%` : `${latestPlay.max_combo}× max combo`,
              },
              {
                label: "Timing bias",
                value: <SignedTimingGauge value={latestPlay.bias} span={40} width={116} />,
                sub: latestPlay.game_offset_ms != null ? `Quaver offset ${latestPlay.game_offset_ms} ms` : "Note-head median",
              },
              {
                label: "Spread (MAD)",
                value: latestPlay.spread != null ? `${fmtNum(latestPlay.spread)} ms` : "—",
                sub: spreadCmp && spreadCmp.now != null ? `Recent median ${spreadCmp.now.toFixed(1)} ms` : "Lower is tighter",
              },
              {
                label: "Misses",
                value: String(latestPlay.counts[5] ?? 0),
                tone: (latestPlay.counts[5] ?? 0) === 0 ? "good" : (latestPlay.counts[5] ?? 0) > 10 ? "bad" : "default",
                sub: `${latestPlay.counts.reduce((a, b) => a + b, 0).toLocaleString()} judged`,
              },
            ]}
          />
        </section>
      ) : (
        <section className="card" style={{ marginBottom: 20 }}>
          <Empty title="No plays imported yet">
            <p className="small muted" style={{ margin: "0 0 14px" }}>
              Connect your Quaver or osu! folder, or import local replays and charts (.qr/.qua, .osr/.osu). Everything stays offline on this computer.
            </p>
            <div className="row" style={{ justifyContent: "center", gap: 8 }}>
              <button type="button" className="btn" disabled={busy} onClick={() => void run(pickAndImport)}>
                <IFolder /> Import files
              </button>
            </div>
          </Empty>
        </section>
      )}

      {/* Single Actionable Recommendation Row */}
      <section className="action-strip" aria-label="Recommended next step">
        <div className="action-strip-copy">
          <div className="meta-line" style={{ marginBottom: 4 }}>
            <span className="eyebrow">Next step</span>
            {home.active_exercises.length > 0 && home.active_exercises[0].auto_reps != null && (
              <>
                <span className="sep">·</span>
                <span className="mono">{home.active_exercises[0].auto_reps}/{home.active_exercises[0].target_reps} drill reps</span>
              </>
            )}
          </div>
          <h2>{home.next.title}</h2>
          <p>{home.next.detail}</p>
        </div>
        <button
          type="button"
          className="btn primary"
          disabled={busy}
          onClick={() => (home.next.action === "scan" ? void run(syncAllGames) : nav.go(home.next.action as Page))}
        >
          Open <IArrow />
        </button>
      </section>

      {/* Compact Setup Checklist (only while steps remain) */}
      {pendingSteps.length > 0 && (
        <section className="open-section">
          <div className="row wrap" style={{ gap: 10, justifyContent: "space-between" }}>
            <div>
              <strong style={{ fontSize: 13.5, fontWeight: 550 }}>Setup remaining ({pendingSteps.length})</strong>
              <span className="faint small" style={{ marginLeft: 8 }}>Next: {pendingSteps[0].label}</span>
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

      {/* Linked Sitting Summary Row (single owner lives in Progress › Latest sitting) */}
      {growth.latest_sitting && growth.latest_sitting.runs.length >= 2 && (
        <section className="open-section">
          <div className="row wrap" style={{ justifyContent: "space-between", gap: 12 }}>
            <div>
              <div className="faint xs">Latest sitting · {growth.latest_sitting.runs.length} plays</div>
              <div style={{ fontSize: 15, fontWeight: 550, marginTop: 2 }}>{growth.latest_sitting.headline}</div>
              {growth.latest_sitting.fatigue_nudge && (
                <div className="muted xs" style={{ marginTop: 3 }}>{growth.latest_sitting.fatigue_nudge}</div>
              )}
            </div>
            <button type="button" className="btn small" onClick={() => nav.go("progress", undefined, "sitting")}>
              Open sitting breakdown <IArrow />
            </button>
          </div>
        </section>
      )}

      {/* Split: Recent Plays + Quick Sub-Area Directory */}
      <div className="home-split open-section">
        <section>
          <div className="section-head">
            <h2>Recent plays</h2>
            <span className="grow" />
            <button type="button" className="btn ghost small" onClick={() => nav.go("library")}>
              All {home.total_plays} plays <IArrow />
            </button>
          </div>
          {home.recent.length === 0 ? (
            <p className="faint small">Imported replays will appear here.</p>
          ) : (
            <div className="clean-list">
              {home.recent.slice(0, 5).map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className="play-row btn ghost"
                  style={{ width: "100%", color: "inherit", justifyContent: "flex-start", textAlign: "left" }}
                  onClick={() => nav.go("session", p.id, "review")}
                >
                  <Cover play={p} size={36} />
                  <span style={{ minWidth: 0, flex: 1 }}>
                    <span className="t" style={{ display: "block" }}>{p.title}</span>
                    <span className="s" style={{ display: "block" }}>
                      {p.key_count ?? "?"}K {p.difficulty_name}
                      {p.rate !== 1 ? ` · ${p.rate}×` : ""}
                      {p.spread != null ? ` · ${p.spread.toFixed(1)} ms MAD` : ""}
                    </span>
                  </span>
                  <span className="r mono xs muted" style={{ minWidth: 74 }}>
                    {p.bias != null ? `${p.bias >= 0 ? "+" : "−"}${Math.abs(p.bias).toFixed(0)} ms` : "—"}
                  </span>
                  <span className="acc">{p.accuracy.toFixed(2)}%</span>
                  <Grade g={p.grade} />
                </button>
              ))}
            </div>
          )}
        </section>

        <section>
          <div className="section-head">
            <h2>Explore workspaces</h2>
          </div>
          <div className="explore-grid">
            <button type="button" className="explore-row" onClick={() => nav.go("training", undefined, "today")}>
              <ITraining />
              <div>
                <strong>Today's practice</strong>
                <span>{home.active_exercises.length > 0 ? `${home.active_exercises.length} active drill` : "Adaptive session & playlists"}</span>
              </div>
              <IArrow className="explore-arrow" />
            </button>
            <button type="button" className="explore-row" onClick={() => nav.go("progress", undefined, "skills")}>
              <IProgress />
              <div>
                <strong>Skill profile</strong>
                <span>8-skillset frontier, stamina &amp; spread curves</span>
              </div>
              <IArrow className="explore-arrow" />
            </button>
            <button type="button" className="explore-row" onClick={() => nav.go("calibration", undefined, "offset")}>
              <ITarget />
              <div>
                <strong>Calibration Lab</strong>
                <span>{home.calibration_tasks[0]?.title ?? "Offset coach, tap tests & loopback"}</span>
              </div>
              <IArrow className="explore-arrow" />
            </button>
            <button type="button" className="explore-row" onClick={() => nav.go("progress", undefined, "validation")}>
              <IAnalysis />
              <div>
                <strong>Model validation</strong>
                <span>Out-of-sample forecast calibration audit</span>
              </div>
              <IArrow className="explore-arrow" />
            </button>
          </div>
        </section>
      </div>
    </div>
  );
}
