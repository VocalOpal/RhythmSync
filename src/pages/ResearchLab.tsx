// Research Lab — Dedicated scientific workspace for controlled coaching experiments
// and out-of-sample walk-forward model validation. Unrestricted analytical depth on demand.
import { useState } from "react";
import { CalibrationProofCard } from "../components/CalibrationProofCard";
import { ExperimentsCard } from "../components/ExperimentsCard";
import { IArrow } from "../components/Icons";
import { Empty, ErrorNote, Loading, SubNav, useLoad, useNav, type ResearchView } from "../components/ui";
import { api, type ExperimentTargetChart } from "../lib/api";

export function ResearchLab() {
  const nav = useNav();
  const view = nav.views.research;
  const setView = (v: ResearchView) => nav.setView("research", v);
  const [keyCount, setKeyCount] = useState<number | undefined>(undefined);

  const coachLoad = useLoad(
    () => api.getTrainingCoach({ key_count: keyCount, read_only: true }).catch(() => null),
    [nav.version, keyCount],
  );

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

  if (coachLoad.error) return <div className="page-inner"><ErrorNote error={coachLoad.error} /></div>;
  if (coachLoad.loading && !coachLoad.data) return <Loading />;

  const coach = coachLoad.data;
  const hasExperimentsPlaylist = Boolean(coach && coach.catalog_count > 0 && coach.plan.playlists.some((p) => p.slot === "experiments"));
  const subItems: { id: ResearchView; label: string; count?: number | null }[] = [
    { id: "experiments", label: "Experiments", count: coach?.experiments?.experiments.length ?? null },
    { id: "validation", label: "Model validation" },
  ];

  return (
    <div className="page-inner">
      <header className="page-header">
        <div className="page-header-copy">
          <div className="meta-line" style={{ marginBottom: 4 }}>
            <span className="eyebrow">Research Lab</span>
            {coach && (
              <>
                <span className="sep">·</span>
                <span className="mono">{coach.key_count}K</span>
                <span className="sep">·</span>
                <span className="faint">Unrestricted statistical detail</span>
              </>
            )}
          </div>
          <h1 className="page-title">
            {view === "experiments" ? "Controlled experiments" : "Model validation"}
          </h1>
          <p className="page-sub">
            {view === "experiments"
              ? "Hypotheses, protocols, confounding checks, and the evidence ledger behind your coaching."
              : "Walk-forward out-of-sample forecast accuracy and calibration audit across your verified plays."}
          </p>
        </div>
        <div className="page-header-actions">
          {coach && coach.available_key_counts.length > 1 && (
            <div className="seg" role="group" aria-label="Key mode">
              {coach.available_key_counts.map((kc) => (
                <button key={kc} type="button" className={coach.key_count === kc ? "on" : ""} onClick={() => setKeyCount(kc)}>
                  {kc}K
                </button>
              ))}
            </div>
          )}
          {hasExperimentsPlaylist && view === "experiments" && (
            <button type="button" className="btn small" onClick={() => nav.go("training", undefined, "playlists")}>
              Open playlists <IArrow />
            </button>
          )}
        </div>
      </header>

      <SubNav items={subItems} active={view} onSelect={setView} label="Research Lab sections" />

      {view === "experiments" && (
        coach?.experiments ? (
          <ExperimentsCard
            suite={coach.experiments}
            onOpenExperimentsPlaylist={hasExperimentsPlaylist ? () => nav.go("training", undefined, "playlists") : undefined}
            onPlayChart={playChart}
          />
        ) : (
          <div className="band">
            <Empty title="No experiments generated yet" compact>
              Play a few more validated charts to generate targeted coaching hypotheses and controlled A/B protocols.
            </Empty>
          </div>
        )
      )}

      {view === "validation" && (
        coach ? (
          <CalibrationProofCard
            report={coach.model.calibration}
            liveSummary={coach.live_predictions}
            onOpenPlay={(id) => nav.go("session", id, "review")}
          />
        ) : (
          <div className="band">
            <Empty title="Model validation unavailable" compact>
              Play a few validated charts to run walk-forward out-of-sample calibration checks.
            </Empty>
          </div>
        )
      )}
    </div>
  );
}
