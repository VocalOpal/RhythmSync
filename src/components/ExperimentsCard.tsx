import { useId, useState } from "react";
import type { ExperimentKind, ExperimentReport, ExperimentStatus, ExperimentSuite, ExperimentTargetChart } from "../lib/api";
import { IArrow, IPlay } from "./Icons";
import { KindTag } from "./ui";

const STATUS_LABEL: Record<ExperimentStatus, string> = {
  proposed: "Proposed",
  in_progress: "In progress",
  confirmed: "Confirmed",
  refuted: "Refuted",
  inconclusive: "Inconclusive",
};

type PlayChart = (target: ExperimentTargetChart) => void | Promise<void>;

export function ExperimentSetup({ mod, rate }: { mod?: string; rate: number }) {
  const rateLabel = `${rate.toFixed(2).replace(/0$/, "")}×`;
  const modLabel = mod?.replace(/(\d)x\b/gi, "$1×");
  const label = modLabel?.includes("×") ? modLabel : [modLabel, rateLabel].filter(Boolean).join(" · ");
  return <span className="experiment-setup mono">{label}</span>;
}

export function ExperimentsCard({ suite, compact = false, onOpenExperimentsPlaylist, onPlayChart, onOpenTraining }: {
  suite: ExperimentSuite;
  compact?: boolean;
  onOpenExperimentsPlaylist?: () => void;
  onPlayChart?: PlayChart;
  onOpenTraining?: () => void;
}) {
  const titleId = useId();
  const [pane, setPane] = useState<"experiments" | "ledger">("experiments");
  const [selectedId, setSelectedId] = useState<string | null>(() => suite.experiments[0]?.id ?? null);
  const selected = suite.experiments.find((e) => e.id === selectedId) ?? suite.experiments[0] ?? null;

  return (
    <section className={`open-section experiments-card${compact ? " experiments-compact" : ""}`} aria-labelledby={titleId}>
      <header className="experiments-header">
        <div>
          <h2 id={titleId}>Controlled experiments &amp; evidence</h2>
          <p>Observe, test a single variable on matched charts, and verify before changing habits.</p>
        </div>
        <div className="row wrap" style={{ gap: 8 }}>
          {!compact && (
            <div className="seg" role="tablist" aria-label="Experiment views">
              <button type="button" role="tab" aria-selected={pane === "experiments"} className={pane === "experiments" ? "on" : ""} onClick={() => setPane("experiments")}>
                Experiments ({suite.experiments.length})
              </button>
              <button type="button" role="tab" aria-selected={pane === "ledger"} className={pane === "ledger" ? "on" : ""} onClick={() => setPane("ledger")}>
                Evidence ledger ({suite.claims.length})
              </button>
            </div>
          )}
          {compact && onOpenTraining && (
            <button className="btn ghost small" type="button" onClick={onOpenTraining}>Open Training <IArrow aria-hidden="true" /></button>
          )}
          {!compact && onOpenExperimentsPlaylist && suite.playlist_md5s.length > 0 && (
            <button className="btn small" type="button" onClick={onOpenExperimentsPlaylist}>Open Experiments playlist <IArrow aria-hidden="true" /></button>
          )}
        </div>
      </header>

      {(compact || pane === "experiments") && (
        <div className="experiments-section">
          {suite.experiments.length === 0 ? (
            <p className="experiments-empty">No controlled experiments are active for this key mode yet.</p>
          ) : compact ? (
            <ul className="experiments-reports">
              {suite.experiments.map((exp) => (
                <li key={exp.id} className="experiment-report">
                  <div className="experiment-report-head">
                    <h4>{exp.title}</h4>
                    <div className="experiment-labels">
                      <span className={`experiment-status ${exp.status}`}>{STATUS_LABEL[exp.status]}</span>
                      <span className="experiment-progress mono">
                        {exp.pairs_completed}/{exp.pairs_target} {exp.kind === "speed_rushing_vs_offset" ? "plays" : exp.pairs_target === 1 ? "pair" : "pairs"}
                      </span>
                    </div>
                  </div>
                  {exp.evidence_note && <div className="faint xs">{exp.evidence_note}</div>}
                </li>
              ))}
            </ul>
          ) : (
            <div className="master-detail">
              <ul className="master-list" role="listbox" aria-label="Experiments">
                {suite.experiments.map((exp) => {
                  const isSel = selected?.id === exp.id;
                  return (
                    <li key={exp.id}>
                      <button
                        type="button"
                        role="option"
                        aria-selected={isSel}
                        className={`master-row ${isSel ? "active" : ""}`}
                        onClick={() => setSelectedId(exp.id)}
                      >
                        <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                          <strong style={{ fontSize: 13.5, fontWeight: 550 }}>{exp.title}</strong>
                          <span className={`experiment-status ${exp.status}`}>{STATUS_LABEL[exp.status]}</span>
                        </div>
                        <div className="row xs faint" style={{ gap: 8, marginTop: 4 }}>
                          <span className="mono">
                            {exp.pairs_completed}/{exp.pairs_target} {exp.kind === "speed_rushing_vs_offset" ? "plays" : exp.pairs_target === 1 ? "pair" : "pairs"}
                          </span>
                          {exp.e_value != null && (
                            <span className="mono">
                              e = {exp.e_value >= 1e4 ? exp.e_value.toExponential(1) : exp.e_value.toFixed(1)}/{exp.e_threshold ?? 20}
                            </span>
                          )}
                          {exp.exact_paired_p != null && (
                            <span className="mono">
                              {exp.exact_paired_p < 0.001 ? "p < 0.001" : `p = ${exp.exact_paired_p.toFixed(3)}`}
                            </span>
                          )}
                        </div>
                      </button>
                    </li>
                  );
                })}
              </ul>
              {selected && (
                <div className="detail-pane">
                  <div className="experiment-report-head">
                    <h4>{selected.title}</h4>
                    <div className="experiment-labels">
                      <KindTag k={selected.evidence_level} />
                      <span className={`experiment-status ${selected.status}`}>{STATUS_LABEL[selected.status]}</span>
                    </div>
                  </div>
                  {selected.evidence_note && <div className="faint xs" style={{ marginTop: 4 }}>{selected.evidence_note}</div>}
                  <ExperimentDetails exp={selected} onPlayChart={onPlayChart} />
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {!compact && pane === "ledger" && (
        <div className="experiments-section">
          {suite.claims.length > 0 ? (
            <ul className="experiments-claims">
              {suite.claims.map((claim) => (
                <li key={claim.key} className="experiment-claim">
                  <KindTag k={claim.level} />
                  <h4>{claim.title}</h4>
                  <p>{claim.summary}</p>
                  <p className="experiment-evidence mono">{claim.evidence}</p>
                  {claim.action_hint && <p className="experiment-action-hint">{claim.action_hint}</p>}
                </li>
              ))}
            </ul>
          ) : (
            <p className="experiments-empty">Evidence entries will appear here as your replay history grows.</p>
          )}
        </div>
      )}
    </section>
  );
}

function ExperimentDetails({ exp, onPlayChart }: { exp: ExperimentReport; onPlayChart?: PlayChart }) {
  return (
    <>
      <dl className="experiment-readout">
        <div><dt>Observed</dt><dd>{exp.observed}</dd></div>
        <div><dt>Hypothesis</dt><dd>{exp.hypothesis}</dd></div>
        <div>
          <dt>Protocol</dt>
          <dd>
            {exp.protocol}
            {exp.controls_note && <span className="experiment-controls">{exp.controls_note}</span>}
          </dd>
        </div>
      </dl>

      {exp.branches.length > 0 && (
        <div className="experiment-detail">
          <h5>Outcome key</h5>
          <dl className="experiment-branches">
            {exp.branches.map((branch) => (
              <div key={branch.condition}>
                <dt>{branch.condition}</dt>
                <dd><span aria-hidden="true">→</span> {branch.interpretation}</dd>
              </div>
            ))}
          </dl>
        </div>
      )}

      <div className={`experiment-verdict ${exp.status}`}>
        <h5>Verdict</h5>
        <p>{exp.verdict}</p>
      </div>
      {exp.confound_warnings.length > 0 && (
        <div className="experiment-confounds">
          <h5>Confounds</h5>
          <ul>{exp.confound_warnings.map((warning) => <li key={warning}>{warning}</li>)}</ul>
        </div>
      )}

      {exp.target_charts.length > 0 && (
        <div className="experiment-detail">
          <h5>Diagnostic test charts</h5>
          <ul className="experiment-targets">
            {exp.target_charts.map((target) => (
              <ExperimentChart key={target.md5} target={target} kind={exp.kind} onPlayChart={onPlayChart} />
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

function ExperimentChart({ target, kind, onPlayChart }: {
  target: ExperimentTargetChart;
  kind: ExperimentKind;
  onPlayChart?: PlayChart;
}) {
  const [launching, setLaunching] = useState(false);
  const isMirror = kind === "mirror_hand_asymmetry";
  const play = async () => {
    if (!onPlayChart) return;
    setLaunching(true);
    try {
      await onPlayChart(target);
    } finally {
      setLaunching(false);
    }
  };

  return (
    <li className="experiment-target">
      <div>
        <div className="experiment-target-title">
          <strong>{target.title} <span>[{target.difficulty_name}]</span></strong>
          <ExperimentSetup mod={target.mod_required} rate={target.rate} />
        </div>
        <p>{target.instruction}</p>
        <div className="experiment-labels">
          {kind === "speed_rushing_vs_offset" || kind === "prediction_discrepancy_probe" ? (
            <Completion label="Play" done={target.has_control_play || target.has_test_play} />
          ) : (
            <>
              <Completion label={isMirror ? "Normal" : "Standard rate"} done={target.has_control_play} />
              <Completion label={isMirror ? "Mirror" : "Slower rate"} done={target.has_test_play} />
            </>
          )}
        </div>
      </div>
      {onPlayChart && (
        <button className="btn small" type="button" disabled={launching} aria-label={`Play ${target.title} [${target.difficulty_name}] in Quaver`} onClick={() => void play()}>
          <IPlay aria-hidden="true" /> {launching ? "Opening…" : "Play"}
        </button>
      )}
    </li>
  );
}

function Completion({ label, done }: { label: string; done: boolean }) {
  return <span className={`experiment-completion${done ? " done" : ""}`}>{label} {done ? "✓" : "pending"}</span>;
}
