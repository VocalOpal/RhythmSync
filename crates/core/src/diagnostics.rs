//! Prediction discrepancy investigation and long-term progression intelligence.
//!
//! Reuses [`crate::skill_model`] and [`crate::chart_profile`] outputs directly — no parallel
//! player model. Every claim carries one of the four canonical [`EvidenceLevel`]s and refuses
//! to treat single-play correlations as causation.

use crate::chart_profile::{ChartProfile, Skillset, profile_for_mods};
use crate::model::EvidenceLevel;
use crate::skill_model::{
    ChartPrediction, DifficultyZone, PlayObservation, PlayOutcomeKind, PlayerSkillModel,
    PredictionAuditPoint, classify_play_outcome, winkler_score,
};
use crate::stats;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

const SITTING_GAP_MS: i64 = 90 * 60 * 1000;

// ---------------------------------------------------------------------------------------------
// Prediction vs Reality & Discrepancy Investigation
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PredictionSource {
    /// Permanently recorded in SQLite before the play occurred.
    Prospective,
    /// Strictly prequential walk-forward forecast built only from plays strictly before this one.
    PrequentialBacktest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscrepancyVerdict {
    AsPredicted,
    Outperformed,
    Underperformed,
    UnexpectedClear,
    UnexpectedFail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricOutcomeTone {
    AsExpected,
    Better,
    Worse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricComparison {
    pub key: String,
    pub label: String,
    pub predicted_text: String,
    pub actual_text: String,
    pub delta_text: String,
    pub in_interval: Option<bool>,
    pub tone: MetricOutcomeTone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscrepancyHypothesis {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionComparison {
    pub start_ms: i32,
    pub end_ms: i32,
    pub nps: f64,
    pub predicted_raw_acc: f64,
    pub actual_raw_acc: f64,
    pub predicted_mad_ms: f64,
    pub actual_mad_ms: f64,
    pub predicted_misses: f64,
    pub actual_misses: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscrepancyReport {
    pub source: PredictionSource,
    pub verdict: DiscrepancyVerdict,
    pub headline: String,
    pub surprise_z: f64,
    pub is_unfamiliar: bool,
    pub winkler_acc: Option<f64>,
    pub brier_clear: f64,
    pub section_correlation: Option<f64>,
    pub metrics: Vec<MetricComparison>,
    pub hypotheses: Vec<DiscrepancyHypothesis>,
    pub what_system_learned: String,
    pub suggested_experiment_key: Option<String>,
    pub section_comparisons: Vec<SectionComparison>,
}

/// Compare a pre-play prediction against the actual play outcome and investigate discrepancies.
pub fn investigate_discrepancy(
    prediction: &ChartPrediction,
    actual: &PlayObservation,
    model: &PlayerSkillModel,
    is_unfamiliar: bool,
    fatigue_load: f64,
    source: PredictionSource,
) -> DiscrepancyReport {
    let outcome = classify_play_outcome(actual);
    let survived = outcome == PlayOutcomeKind::Cleared;
    let y_surv = if survived { 1.0 } else { 0.0 };
    let brier_clear = (prediction.p_clear - y_surv).powi(2);
    let eff_profile: ChartProfile = profile_for_mods(&actual.profile, actual.mods);

    let raw_err = actual.accuracy - prediction.predicted_acc;
    let unc = prediction.uncertainty_pp.max(1.0);
    let surprise_z = if survived { raw_err / unc } else { -2.0 * prediction.p_clear };
    let raw_in = actual.accuracy >= prediction.interval_lo && actual.accuracy <= prediction.interval_hi;
    let winkler_acc = survived.then(|| winkler_score(prediction.interval_lo, prediction.interval_hi, actual.accuracy, 0.20));

    let verdict = if !survived && prediction.p_clear >= 0.65 {
        DiscrepancyVerdict::UnexpectedFail
    } else if survived && prediction.p_clear <= 0.35 {
        DiscrepancyVerdict::UnexpectedClear
    } else if !survived {
        DiscrepancyVerdict::AsPredicted
    } else if raw_err > 0.0 && (!raw_in || surprise_z >= 1.35) {
        DiscrepancyVerdict::Outperformed
    } else if raw_err < 0.0 && (!raw_in || surprise_z <= -1.35) {
        DiscrepancyVerdict::Underperformed
    } else {
        DiscrepancyVerdict::AsPredicted
    };

    // Build 5-metric comparison table.
    let mut metrics = Vec::with_capacity(5);
    metrics.push(MetricComparison {
        key: "survival".into(),
        label: "Clear / Survival".into(),
        predicted_text: format!("{:.0}% clear chance", prediction.p_clear * 100.0),
        actual_text: match outcome {
            PlayOutcomeKind::Cleared => "Cleared".into(),
            PlayOutcomeKind::StruggleFail => "Failed".into(),
            PlayOutcomeKind::AmbiguousQuit => "Quit early".into(),
        },
        delta_text: format!("Brier {:.3}", brier_clear),
        in_interval: Some((survived && prediction.p_clear >= 0.5) || (!survived && prediction.p_clear < 0.5)),
        tone: match (survived, prediction.p_clear >= 0.5) {
            (true, false) => MetricOutcomeTone::Better,
            (false, true) => MetricOutcomeTone::Worse,
            _ => MetricOutcomeTone::AsExpected,
        },
    });

    metrics.push(MetricComparison {
        key: "raw_accuracy".into(),
        label: "Raw accuracy".into(),
        predicted_text: format!(
            "{:.1}% ({:.0}–{:.0}%)",
            prediction.predicted_acc, prediction.interval_lo, prediction.interval_hi
        ),
        actual_text: format!("{:.2}%", actual.accuracy),
        delta_text: format!("{raw_err:+.1} pp"),
        in_interval: Some(raw_in),
        tone: if raw_in {
            MetricOutcomeTone::AsExpected
        } else if raw_err > 0.0 {
            MetricOutcomeTone::Better
        } else {
            MetricOutcomeTone::Worse
        },
    });

    if let Some(actual_cen) = actual.centered_accuracy.filter(|v| v.is_finite()) {
        let c_err = actual_cen - prediction.centered_predicted_acc;
        let c_in = actual_cen >= prediction.centered_interval_lo && actual_cen <= prediction.centered_interval_hi;
        metrics.push(MetricComparison {
            key: "centered_accuracy".into(),
            label: "Centred accuracy".into(),
            predicted_text: format!(
                "{:.1}% ({:.0}–{:.0}%)",
                prediction.centered_predicted_acc, prediction.centered_interval_lo, prediction.centered_interval_hi
            ),
            actual_text: format!("{:.2}%", actual_cen),
            delta_text: format!("{c_err:+.1} pp"),
            in_interval: Some(c_in),
            tone: if c_in {
                MetricOutcomeTone::AsExpected
            } else if c_err > 0.0 {
                MetricOutcomeTone::Better
            } else {
                MetricOutcomeTone::Worse
            },
        });
    }

    if actual.total_judgements > 0 || actual.miss_count > 0 {
        let m_act = actual.miss_count as f64;
        let m_err = m_act - prediction.predicted_misses;
        let m_in = m_act >= prediction.misses_lo && m_act <= prediction.misses_hi;
        metrics.push(MetricComparison {
            key: "misses".into(),
            label: "Misses".into(),
            predicted_text: format!(
                "{:.0} ({:.0}–{:.0})",
                prediction.predicted_misses, prediction.misses_lo, prediction.misses_hi
            ),
            actual_text: format!("{}", actual.miss_count),
            delta_text: format!("{m_err:+.0}"),
            in_interval: Some(m_in),
            tone: if m_in {
                MetricOutcomeTone::AsExpected
            } else if m_err < 0.0 {
                MetricOutcomeTone::Better
            } else {
                MetricOutcomeTone::Worse
            },
        });
    }

    if actual.head_mad.is_finite() && actual.head_mad > 0.0 {
        let mad_err = actual.head_mad - prediction.predicted_mad_ms;
        let mad_in = actual.head_mad >= prediction.mad_lo && actual.head_mad <= prediction.mad_hi;
        metrics.push(MetricComparison {
            key: "timing_mad".into(),
            label: "Timing spread (MAD)".into(),
            predicted_text: format!(
                "{:.1} ms ({:.0}–{:.0})",
                prediction.predicted_mad_ms, prediction.mad_lo, prediction.mad_hi
            ),
            actual_text: format!("{:.1} ms", actual.head_mad),
            delta_text: format!("{mad_err:+.1} ms"),
            in_interval: Some(mad_in),
            tone: if mad_in {
                MetricOutcomeTone::AsExpected
            } else if mad_err < 0.0 {
                MetricOutcomeTone::Better
            } else {
                MetricOutcomeTone::Worse
            },
        });
    }

    if actual.ended_early {
        for metric in &mut metrics[1..] {
            metric.delta_text = "Partial run (ended early) — not directly comparable to full-chart forecast".into();
            metric.in_interval = None;
            metric.tone = MetricOutcomeTone::AsExpected;
        }
    }

    // Both sets of bounds are in song time, but replay windows start at the first
    // event and are scaled by rate. Compare only the parts that actually overlap.
    let mut section_comparisons = Vec::new();
    let mut pred_sec_accs = Vec::new();
    let mut act_sec_accs = Vec::new();
    for sp in &prediction.section_predictions {
        let duration = f64::from(sp.end_ms) - f64::from(sp.start_ms);
        let (mut covered, mut acc_sum, mut misses) = (0.0, 0.0, 0.0);
        let (mut mad_covered, mut mad_sum) = (0.0, 0.0);
        if duration <= 0.0 {
            continue;
        }
        for sa in &actual.sections {
            let start = sp.start_ms.max(sa.start_ms);
            let end = sp.end_ms.min(sa.end_ms);
            if start >= end || !sa.accuracy.is_finite() || sa.n_hits + sa.n_miss < 5 {
                continue;
            }
            let overlap = f64::from(end) - f64::from(start);
            covered += overlap;
            acc_sum += sa.accuracy * overlap;
            if sa.mad_ms.is_finite() {
                mad_covered += overlap;
                mad_sum += sa.mad_ms * overlap;
            }
            // Misses are counts, so apportion each replay section's total across its overlap.
            misses += sa.n_miss as f64 * overlap / (f64::from(sa.end_ms) - f64::from(sa.start_ms));
        }
        if covered < 0.4 * duration {
            continue;
        }
        let accuracy = acc_sum / covered;
        pred_sec_accs.push(sp.predicted_raw_acc);
        act_sec_accs.push(accuracy);
        section_comparisons.push(SectionComparison {
            start_ms: sp.start_ms,
            end_ms: sp.end_ms,
            nps: sp.nps,
            predicted_raw_acc: sp.predicted_raw_acc,
            actual_raw_acc: accuracy,
            predicted_mad_ms: sp.predicted_mad_ms,
            actual_mad_ms: mad_sum / mad_covered,
            predicted_misses: sp.predicted_misses,
            actual_misses: misses.round() as usize,
        });
    }
    let section_correlation = if pred_sec_accs.len() >= 4 {
        stats::linreg(&pred_sec_accs, &act_sec_accs).and_then(|lr| {
            let sx = stats::sd(&pred_sec_accs);
            let sy = stats::sd(&act_sec_accs);
            if sx > 1e-6 && sy > 1e-6 {
                let r = (lr.slope * sx / sy).clamp(-1.0, 1.0);
                r.is_finite().then_some(r)
            } else {
                None
            }
        })
    } else {
        None
    };

    // Investigate plausible causes of discrepancy (strictly as hypotheses unless directly measured).
    let mut hypotheses = Vec::new();
    let mut suggested_experiment_key = None;
    let dom = prediction.dominant_skill;
    let dom_state = model.skill(dom);
    let better = matches!(verdict, DiscrepancyVerdict::Outperformed | DiscrepancyVerdict::UnexpectedClear);
    let worse = matches!(verdict, DiscrepancyVerdict::Underperformed | DiscrepancyVerdict::UnexpectedFail);

    if better || worse {
        // 1. Offset / timing bias shift vs mechanical skill (require finite measured head median)
        if survived
            && let Some(actual_cen) = actual.centered_accuracy.filter(|v| v.is_finite())
            && actual.head_median.is_finite()
        {
            let c_err = actual_cen - prediction.centered_predicted_acc;
            if raw_err.abs() >= 3.0 && c_err.abs() <= 0.5 * raw_err.abs() {
                hypotheses.push(DiscrepancyHypothesis {
                    key: "timing_bias_shift".into(),
                    title: "Timing bias shifted while mechanical reading matched".into(),
                    detail: format!(
                        "Centred accuracy ({:.1}% vs {:.1}% predicted) was close, while raw accuracy diverged by {:+.1} pp (median timing {:+.1} ms vs {:+.1} ms expected).",
                        actual_cen, prediction.centered_predicted_acc, raw_err, actual.head_median, prediction.predicted_bias_ms
                    ),
                    evidence_level: EvidenceLevel::VerifiedMeasurement,
                });
            }
        }

        // 2. Low-evidence skillset prior
        if dom_state.n_obs < 5 || dom_state.sigma >= 0.35 {
            hypotheses.push(DiscrepancyHypothesis {
                key: format!("sparse_skill_prior:{}", dom.key()),
                title: format!("Limited prior data on {}", dom.label()),
                detail: format!(
                    "The model only had {} completed {} observations (frontier uncertainty ±{:.0}%), so the prior may have been mis-positioned.",
                    dom_state.n_obs,
                    dom.label().to_lowercase(),
                    (dom_state.width.exp() - 1.0) * 100.0
                ),
                evidence_level: EvidenceLevel::InsufficientEvidence,
            });
        }

        // 3. Hand-load distribution match
        if let (Some(wh), Some(gap_ms)) = (&model.hand_profile.weaker_hand, model.hand_profile.hand_gap_ms)
            && gap_ms >= 2.0
        {
            let weak_load = if wh == "left" { eff_profile.left_hand_load } else { eff_profile.right_hand_load };
            if better && weak_load <= 0.47 {
                hypotheses.push(DiscrepancyHypothesis {
                    key: "favorable_hand_distribution".into(),
                    title: "Pattern favoured your steadier hand".into(),
                    detail: format!(
                        "Only {:.0}% of weighted load fell on your looser {wh} hand — this layout may be easier for your hand balance than average.",
                        weak_load * 100.0
                    ),
                    evidence_level: EvidenceLevel::TestableHypothesis,
                });
                suggested_experiment_key.get_or_insert_with(|| "mirror_hand_asymmetry".into());
            } else if worse && weak_load >= 0.53 {
                hypotheses.push(DiscrepancyHypothesis {
                    key: "unfavorable_hand_distribution".into(),
                    title: format!("Heavier load on your looser {wh} hand"),
                    detail: format!(
                        "{:.0}% of weighted load fell on your {wh} hand (+{:.1} ms historical gap). Testing with Mirror can separate hand weakness from chart patterns.",
                        weak_load * 100.0, gap_ms
                    ),
                    evidence_level: EvidenceLevel::TestableHypothesis,
                });
                suggested_experiment_key.get_or_insert_with(|| "mirror_hand_asymmetry".into());
            }
        }

        // 4. Recovery periods vs sustained pressure
        if better && (eff_profile.recovery_ratio >= 0.18 || eff_profile.recovery_breaks_count >= 2) {
            hypotheses.push(DiscrepancyHypothesis {
                key: "recovery_opportunities".into(),
                title: "Recovery breaks buffered peak difficulty".into(),
                detail: format!(
                    "The chart offered {:.0}% interior recovery time ({} break{}), which may have let you reset between hard bursts better than the model assumed.",
                    eff_profile.recovery_ratio * 100.0,
                    eff_profile.recovery_breaks_count,
                    if eff_profile.recovery_breaks_count == 1 { "" } else { "s" }
                ),
                evidence_level: EvidenceLevel::TestableHypothesis,
            });
        } else if worse && eff_profile.max_sustained_run_s / actual.rate.max(0.5) >= 28.0 && eff_profile.recovery_ratio < 0.12 {
            hypotheses.push(DiscrepancyHypothesis {
                key: "sustained_pressure_overload".into(),
                title: "Sustained pressure without recovery".into(),
                detail: format!(
                    "A {:.0}s continuous dense run with {:.0}% recovery may have taxed stamina faster than peak density alone suggested.",
                    eff_profile.max_sustained_run_s / actual.rate.max(0.5),
                    eff_profile.recovery_ratio * 100.0
                ),
                evidence_level: EvidenceLevel::TestableHypothesis,
            });
        }

        // 5. Acute sitting fatigue
        if worse && fatigue_load >= 0.75 {
            hypotheses.push(DiscrepancyHypothesis {
                key: "acute_sitting_fatigue".into(),
                title: "Session fatigue may have masked current skill".into(),
                detail: format!(
                    "This play occurred under elevated sitting fatigue (load {:.2}). A fresh replay is needed before lowering your {} boundary.",
                    fatigue_load, dom.label().to_lowercase()
                ),
                evidence_level: EvidenceLevel::TestableHypothesis,
            });
        }

        // 6. Genuine improvement on an unfamiliar chart vs familiarity on a repeated chart
        if better {
            if is_unfamiliar {
                hypotheses.push(DiscrepancyHypothesis {
                    key: format!("unfamiliar_breakthrough:{}", dom.key()),
                    title: format!("Possible transferable gain in {}", dom.label()),
                    detail: format!(
                        "Outperforming on an unfamiliar {} chart is consistent with genuine skill growth — confirm across 2–3 more unfamiliar charts before raising your frontier permanently.",
                        dom.label().to_lowercase()
                    ),
                    evidence_level: EvidenceLevel::TestableHypothesis,
                });
                suggested_experiment_key.get_or_insert_with(|| format!("transfer_check:{}", dom.key()));
            } else {
                hypotheses.push(DiscrepancyHypothesis {
                    key: "chart_familiarity".into(),
                    title: "Chart familiarity / memorisation advantage".into(),
                    detail: "You have played this chart before; pattern familiarity can lift accuracy above your unfamiliar-chart baseline.".into(),
                    evidence_level: EvidenceLevel::SupportedObservation,
                });
            }
        }
    }

    let headline = match verdict {
        DiscrepancyVerdict::AsPredicted if actual.ended_early => format!(
            "Play ended early ({:.0}% predicted clear probability).",
            prediction.p_clear * 100.0
        ),
        DiscrepancyVerdict::AsPredicted => match section_correlation {
            Some(r) if r >= 0.50 => format!(
                "Matched prediction ({:.1}% vs {:.1}% expected) and tracked section difficulty (r = {:.2}).",
                actual.accuracy, prediction.predicted_acc, r
            ),
            _ => format!(
                "Landed within the forecast ({:.1}% actual vs {:.1}% predicted).",
                actual.accuracy, prediction.predicted_acc
            ),
        },
        DiscrepancyVerdict::Outperformed => format!(
            "Outperformed prediction by {:+.1} pp ({:.1}% vs {:.1}% expected).",
            raw_err, actual.accuracy, prediction.predicted_acc
        ),
        DiscrepancyVerdict::Underperformed => format!(
            "Fell {:+.1} pp below prediction ({:.1}% vs {:.1}% expected).",
            raw_err, actual.accuracy, prediction.predicted_acc
        ),
        DiscrepancyVerdict::UnexpectedClear => format!(
            "Cleared despite {:.0}% predicted clear probability ({:.1}% accuracy).",
            prediction.p_clear * 100.0, actual.accuracy
        ),
        DiscrepancyVerdict::UnexpectedFail => format!(
            "Failed despite {:.0}% predicted clear probability — worth investigating.",
            prediction.p_clear * 100.0
        ),
    };

    let what_system_learned = match verdict {
        DiscrepancyVerdict::AsPredicted => format!(
            "This play was consistent with the {} forecast.",
            dom.label().to_lowercase()
        ),
        DiscrepancyVerdict::Outperformed | DiscrepancyVerdict::UnexpectedClear => {
            if is_unfamiliar {
                format!(
                    "This result supports checking whether the stronger {} performance repeats on other unfamiliar charts.",
                    dom.label().to_lowercase()
                )
            } else {
                format!(
                    "This repeat run beat the {} forecast. Unfamiliar charts can help check whether the result transfers.",
                    dom.label().to_lowercase()
                )
            }
        }
        DiscrepancyVerdict::Underperformed | DiscrepancyVerdict::UnexpectedFail => {
            if fatigue_load >= 0.75 {
                "The forecast miss coincided with elevated sitting fatigue. Compare with fresh sittings to check whether the pattern repeats.".into()
            } else {
                format!(
                    "This play fell short of the {} forecast. Similar charts can help check which explanation fits.",
                    dom.label().to_lowercase()
                )
            }
        }
    };

    DiscrepancyReport {
        source,
        verdict,
        headline,
        surprise_z,
        is_unfamiliar,
        winkler_acc,
        brier_clear,
        section_correlation,
        metrics,
        hypotheses,
        what_system_learned,
        suggested_experiment_key,
        section_comparisons,
    }
}

// ---------------------------------------------------------------------------------------------
// Long-term Progression Intelligence (Section 6)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryStatus {
    Improving,
    Plateau,
    Declining,
    InsufficientData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferAssessment {
    pub unfamiliar_n: usize,
    pub familiar_n: usize,
    pub unfamiliar_recent_residual_pp: Option<f64>,
    pub unfamiliar_trend_pp: Option<f64>,
    pub familiar_vs_unfamiliar_gap_pp: Option<f64>,
    pub verdict: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillTrajectory {
    pub skill: Skillset,
    pub label: String,
    pub n_obs: usize,
    pub recent_30d_obs: usize,
    pub delta_30d_pct: Option<f64>,
    pub recent_unfamiliar_residual_pp: Option<f64>,
    pub status: TrajectoryStatus,
    pub evidence_level: EvidenceLevel,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FatigueAssessment {
    pub fresh_n: usize,
    pub fatigued_n: usize,
    pub fresh_residual_pp: Option<f64>,
    pub fatigued_residual_pp: Option<f64>,
    pub fatigue_cost_pp: Option<f64>,
    pub verdict: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DifficultyDosingAssessment {
    pub sittings_analyzed: usize,
    pub best_zone: Option<DifficultyZone>,
    pub overwhelming_rate: f64,
    pub verdict: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaknessResolutionStatus {
    Resolved,
    Improving,
    Persistent,
    InsufficientEvidence,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaknessResolution {
    pub skill: Skillset,
    pub label: String,
    pub status: WeaknessResolutionStatus,
    pub unfamiliar_plays_recent: usize,
    pub detail: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressionInsight {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressionIntelligence {
    pub headline: String,
    pub transfer: TransferAssessment,
    pub skill_trajectories: Vec<SkillTrajectory>,
    pub fatigue: FatigueAssessment,
    pub difficulty_dosing: DifficultyDosingAssessment,
    pub weakness_resolutions: Vec<WeaknessResolution>,
    pub fastest_responding_skill: Option<Skillset>,
    pub insights: Vec<ProgressionInsight>,
    #[serde(default)]
    pub drift_monitor: Option<CusumDriftReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CusumDriftReport {
    pub n_sittings: usize,
    pub cusum_pos: f64,
    pub cusum_neg: f64,
    pub threshold: f64,
    pub status: String,
    pub summary: String,
    pub evidence_level: EvidenceLevel,
    #[serde(default)]
    pub n_survival_sittings: usize,
    #[serde(default)]
    pub mean_survival_residual: Option<f64>,
}

fn sitting_audits<'a>(
    observations: &[PlayObservation],
    audit_points: &'a [PredictionAuditPoint],
) -> Vec<Vec<&'a PredictionAuditPoint>> {
    // Unaudited plays can bridge a sitting but provide no forecast residual.
    let mut timeline: Vec<_> = observations.iter().map(|p| (p.played_at_ms, p.play_id, None))
        .chain(audit_points.iter().map(|p| (p.played_at_ms, p.play_id, Some(p))))
        .collect();
    timeline.sort_unstable_by_key(|&(at, id, _)| (at, id));
    timeline.chunk_by(|a, b| b.0.saturating_sub(a.0) <= SITTING_GAP_MS)
        .map(|sitting| sitting.iter().filter_map(|&(_, _, point)| point).collect())
        .collect()
}

fn sitting_drift(sittings: &[Vec<&PredictionAuditPoint>]) -> CusumDriftReport {
    const BASELINE_SITTINGS: usize = 6;
    const THRESHOLD: f64 = 4.0;
    let mut accuracy = Vec::new();
    let mut survival = Vec::new();
    for sitting in sittings {
        let unfamiliar = sitting.iter().copied().filter(|p| p.is_unfamiliar);
        if let Some(p) = unfamiliar.clone().find(|p| p.outcome == PlayOutcomeKind::Cleared && p.error_pp.is_finite()) {
            accuracy.push(p.error_pp);
        }
        let (sum, n) = unfamiliar
            .filter(|p| p.outcome != PlayOutcomeKind::AmbiguousQuit && p.p_clear.is_finite())
            .fold((0.0, 0), |(sum, n), p| {
                (sum + f64::from(p.outcome == PlayOutcomeKind::Cleared) - p.p_clear, n + 1)
            });
        if n > 0 {
            survival.push(sum / n as f64);
        }
    }
    let n_sittings = accuracy.len();
    let (mut cusum_pos, mut cusum_neg) = (0.0_f64, 0.0_f64);
    let mut signal = None;
    if n_sittings > BASELINE_SITTINGS {
        let (baseline, monitoring) = accuracy.split_at(BASELINE_SITTINGS);
        let center = stats::median(baseline);
        // `stats::mad` already applies the 1.4826 normal-consistency factor.
        let scale = stats::mad(baseline).max(1.0);
        for &residual in monitoring {
            let z = ((residual - center) / scale).clamp(-2.0, 2.0);
            let next_pos = (cusum_pos + z - 0.5).max(0.0);
            let next_neg = (cusum_neg - z - 0.5).max(0.0);
            if next_pos >= THRESHOLD && cusum_pos < THRESHOLD {
                signal = Some("upward_drift");
            } else if next_neg >= THRESHOLD && cusum_neg < THRESHOLD {
                signal = Some("downward_drift");
            }
            (cusum_pos, cusum_neg) = (next_pos, next_neg);
        }
    }
    let (status, detail, evidence_level) = if n_sittings <= BASELINE_SITTINGS {
        (
            "insufficient_data",
            "Building an accuracy baseline from the first unfamiliar clear in each sitting.",
            EvidenceLevel::InsufficientEvidence,
        )
    } else {
        let (status, detail) = match signal {
            Some("upward_drift") => ("upward_drift", "Unfamiliar clears signaled an upward shift relative to accuracy forecasts."),
            Some(_) => ("downward_drift", "Unfamiliar clears signaled a downward shift relative to accuracy forecasts."),
            None => ("stable", "Unfamiliar clear accuracy stayed within the drift limits."),
        };
        let evidence = if n_sittings >= 12 {
            EvidenceLevel::SupportedObservation
        } else {
            EvidenceLevel::TestableHypothesis
        };
        (status, detail, evidence)
    };
    let mean_survival_residual = (!survival.is_empty()).then(|| stats::mean(&survival));
    let mut summary = detail.to_string();
    if let Some(residual) = mean_survival_residual {
        summary.push_str(&format!(
            " Unfamiliar attempts cleared {:+.0} pp versus forecast across {} sittings, including failures.",
            residual * 100.0, survival.len()
        ));
    }
    CusumDriftReport {
        n_sittings,
        cusum_pos,
        cusum_neg,
        threshold: THRESHOLD,
        status: status.into(),
        summary,
        evidence_level,
        n_survival_sittings: survival.len(),
        mean_survival_residual,
    }
}

/// Analyse *how* the player is learning from prequential audits and history (no future promises).
pub fn analyze_progression(
    observations: &[PlayObservation],
    audit_points: &[PredictionAuditPoint],
    model: &PlayerSkillModel,
    now_ms: i64,
) -> ProgressionIntelligence {
    const DAY_MS: i64 = 86_400_000;

    let completed: Vec<&PredictionAuditPoint> = audit_points
        .iter()
        .filter(|p| p.outcome == PlayOutcomeKind::Cleared)
        .collect();

    // 1. Transfer vs Memorisation (unfamiliar first-time plays vs repeated plays)
    let unfam: Vec<&PredictionAuditPoint> = completed.iter().copied().filter(|p| p.is_unfamiliar).collect();
    let fam: Vec<&PredictionAuditPoint> = completed.iter().copied().filter(|p| !p.is_unfamiliar).collect();
    let unfam_recent_res = if unfam.len() >= 4 {
        let take = unfam.len().min(10);
        Some(stats::mean(&unfam[unfam.len() - take..].iter().map(|p| p.error_pp).collect::<Vec<_>>()))
    } else {
        None
    };
    let unfam_trend = if unfam.len() >= 8 {
        let half = unfam.len() / 2;
        let early = stats::mean(&unfam[..half].iter().map(|p| p.error_pp).collect::<Vec<_>>());
        let late = stats::mean(&unfam[unfam.len() - half..].iter().map(|p| p.error_pp).collect::<Vec<_>>());
        Some(late - early)
    } else {
        None
    };
    let fam_vs_unfam = if unfam.len() >= 5 && fam.len() >= 5 {
        let fm = stats::mean(&fam.iter().map(|p| p.error_pp).collect::<Vec<_>>());
        let um = stats::mean(&unfam.iter().map(|p| p.error_pp).collect::<Vec<_>>());
        Some(fm - um)
    } else {
        None
    };
    let (transfer_verdict, transfer_level) = if unfam.len() < 6 {
        (
            format!("Only {} audited unfamiliar clears so far — play more unfamiliar charts to test transferable growth.", unfam.len()),
            EvidenceLevel::InsufficientEvidence,
        )
    } else if let Some(gap) = fam_vs_unfam
        && gap >= 2.5
        && unfam_recent_res.unwrap_or(0.0) <= 0.3
    {
        (
            format!(
                "Repeated charts outperform unfamiliar charts by {:+.1} pp relative to predictions — recent gains appear partly chart-specific (memorisation).",
                gap
            ),
            EvidenceLevel::SupportedObservation,
        )
    } else if unfam_recent_res.is_some_and(|r| r >= 1.2)
        || (unfam_trend.is_some_and(|t| t >= 1.5) && unfam_recent_res.is_some_and(|r| r >= 0.0))
    {
        let detail = if unfam_recent_res.is_some_and(|r| r >= 1.2) {
            format!(
                "Unfamiliar charts are beating prior expectations ({:+.1} pp mean over last {} of {} unfamiliar clears), supporting genuine transferable improvement.",
                unfam_recent_res.unwrap_or(0.0),
                unfam.len().min(10),
                unfam.len()
            )
        } else {
            format!(
                "Unfamiliar-chart residuals improved by {:+.1} pp from early to late halves (recent mean {:+.1} pp across {} unfamiliar clears), supporting transferable improvement.",
                unfam_trend.unwrap_or(0.0),
                unfam_recent_res.unwrap_or(0.0),
                unfam.len()
            )
        };
        (
            detail,
            if unfam.len() >= 12 { EvidenceLevel::SupportedObservation } else { EvidenceLevel::TestableHypothesis },
        )
    } else if unfam_recent_res.is_some_and(|r| r <= -1.2)
        || (unfam_trend.is_some_and(|t| t <= -1.5) && unfam_recent_res.is_some_and(|r| r <= 0.0))
    {
        let detail = if unfam_recent_res.is_some_and(|r| r <= -1.2) {
            format!(
                "Unfamiliar charts are landing below prior expectations ({:+.1} pp mean over last {} of {} unfamiliar clears) — check fatigue, offset drift, or harder sight-read patterns.",
                unfam_recent_res.unwrap_or(0.0),
                unfam.len().min(10),
                unfam.len()
            )
        } else {
            format!(
                "Unfamiliar-chart residuals trended down by {:+.1} pp from early to late halves (recent mean {:+.1} pp across {} unfamiliar clears) — check fatigue, offset drift, or harder sight-read patterns.",
                unfam_trend.unwrap_or(0.0),
                unfam_recent_res.unwrap_or(0.0),
                unfam.len()
            )
        };
        (
            detail,
            if unfam.len() >= 12 { EvidenceLevel::SupportedObservation } else { EvidenceLevel::TestableHypothesis },
        )
    } else {
        (
            format!(
                "Unfamiliar-chart performance tracks your current model closely ({:+.1} pp residual across {} plays).",
                unfam_recent_res.unwrap_or(0.0),
                unfam.len()
            ),
            EvidenceLevel::SupportedObservation,
        )
    };
    let transfer = TransferAssessment {
        unfamiliar_n: unfam.len(),
        familiar_n: fam.len(),
        unfamiliar_recent_residual_pp: unfam_recent_res,
        unfamiliar_trend_pp: unfam_trend,
        familiar_vs_unfamiliar_gap_pp: fam_vs_unfam,
        verdict: transfer_verdict,
        evidence_level: transfer_level,
    };

    // 2. Per-skillset trajectories, responsiveness & plateau detection
    let mut recent_obs_by_skill: HashMap<usize, usize> = HashMap::new();
    let cutoff_30d = now_ms.saturating_sub(30 * DAY_MS);
    for o in observations.iter().filter(|o| o.key_count == model.key_count && !o.ended_early && o.played_at_ms >= cutoff_30d) {
        *recent_obs_by_skill.entry(o.profile.primary_skill.index()).or_insert(0) += 1;
    }
    let mut skill_trajectories = Vec::new();
    let mut fastest: Option<(Skillset, f64)> = None;
    for st in &model.skills {
        if st.n_obs == 0 {
            continue;
        }
        let recent_30d = *recent_obs_by_skill.get(&st.skill.index()).unwrap_or(&0);
        let sk_unfam: Vec<f64> = unfam
            .iter()
            .filter(|p| p.primary_skill == st.skill)
            .map(|p| p.error_pp)
            .collect();
        let sk_unfam_res = if sk_unfam.len() >= 3 {
            let k = sk_unfam.len().min(6);
            Some(stats::mean(&sk_unfam[sk_unfam.len() - k..]))
        } else {
            None
        };
        let delta_pct = st.delta_30d.map(|d| (d.exp() - 1.0) * 100.0);
        let (status, level, detail) = if st.n_obs < 5 {
            (
                TrajectoryStatus::InsufficientData,
                EvidenceLevel::InsufficientEvidence,
                format!("Only {} observations on {} — needs more variety to estimate trajectory.", st.n_obs, st.label.to_lowercase()),
            )
        } else if let Some(dp) = delta_pct
            && dp >= 4.0
        {
            let rate_per_play = dp / recent_30d.max(1) as f64;
            if fastest.is_none_or(|(_, r)| rate_per_play > r) {
                fastest = Some((st.skill, rate_per_play));
            }
            (
                TrajectoryStatus::Improving,
                if st.n_obs >= 10 { EvidenceLevel::SupportedObservation } else { EvidenceLevel::TestableHypothesis },
                format!("Frontier rose {:+.1}% over 30 days across {} recent plays.", dp, recent_30d),
            )
        } else if let Some(dp) = delta_pct
            && dp <= -4.0
        {
            (
                TrajectoryStatus::Declining,
                EvidenceLevel::TestableHypothesis,
                format!("Frontier dipped {:.1}% over 30 days; check rust, fatigue, or offset drift.", dp),
            )
        } else if st.n_obs >= 8 && recent_30d >= 4 && delta_pct.is_some_and(|d| d.abs() < 3.0) {
            (
                TrajectoryStatus::Plateau,
                if st.n_obs >= 12 { EvidenceLevel::SupportedObservation } else { EvidenceLevel::TestableHypothesis },
                format!(
                    "Frontier stayed flat ({:+.1}%) despite {} plays in 30 days — consider changing pattern mix or rate.",
                    delta_pct.unwrap_or(0.0),
                    recent_30d
                ),
            )
        } else {
            (
                TrajectoryStatus::InsufficientData,
                EvidenceLevel::TestableHypothesis,
                format!("Holding steady around {:.1} NPS frontier ({} plays).", st.frontier_nps, st.n_obs),
            )
        };
        skill_trajectories.push(SkillTrajectory {
            skill: st.skill,
            label: st.label.clone(),
            n_obs: st.n_obs,
            recent_30d_obs: recent_30d,
            delta_30d_pct: delta_pct,
            recent_unfamiliar_residual_pp: sk_unfam_res,
            status,
            evidence_level: level,
            detail,
        });
    }

    // 3. Fatigue vs Skill limitation
    let fresh_res: Vec<f64> = completed.iter().filter(|p| p.fatigue_load < 0.45).map(|p| p.error_pp).collect();
    let tired_res: Vec<f64> = completed.iter().filter(|p| p.fatigue_load >= 0.85).map(|p| p.error_pp).collect();
    let fresh_m = (!fresh_res.is_empty()).then(|| stats::mean(&fresh_res));
    let tired_m = (!tired_res.is_empty()).then(|| stats::mean(&tired_res));
    let fatigue_cost = match (fresh_m, tired_m) {
        (Some(f), Some(t)) => Some(f - t),
        _ => None,
    };
    let (fat_verdict, fat_level) = if fresh_res.len() < 5 || tired_res.len() < 4 {
        (
            "Not enough contrast between fresh and late-sitting plays yet to separate sitting fatigue from skill limits.".into(),
            EvidenceLevel::InsufficientEvidence,
        )
    } else if let Some(cost) = fatigue_cost
        && cost >= 1.8
    {
        (
            format!(
                "Late-sitting plays average {:.1} pp worse relative to predictions than fresh plays ({} vs {} plays) — fatigue is likely masquerading as a skill ceiling late in sittings.",
                cost, tired_res.len(), fresh_res.len()
            ),
            if tired_res.len() >= 8 { EvidenceLevel::SupportedObservation } else { EvidenceLevel::TestableHypothesis },
        )
    } else if let Some(cost) = fatigue_cost
        && cost <= -1.8
    {
        (
            format!(
                "Late-sitting plays averaged {:.1} pp better relative to predictions than fresh plays ({} vs {} plays) — warm-up effects or late-sitting chart selection may explain the contrast.",
                cost.abs(), tired_res.len(), fresh_res.len()
            ),
            EvidenceLevel::TestableHypothesis,
        )
    } else {
        (
            format!(
                "Late-sitting residuals stay within {:.1} pp of fresh plays — misses late in sessions appear mostly chart-driven rather than fatigue.",
                fatigue_cost.unwrap_or(0.0).abs()
            ),
            EvidenceLevel::SupportedObservation,
        )
    };
    let fatigue = FatigueAssessment {
        fresh_n: fresh_res.len(),
        fatigued_n: tired_res.len(),
        fresh_residual_pp: fresh_m,
        fatigued_residual_pp: tired_m,
        fatigue_cost_pp: fatigue_cost,
        verdict: fat_verdict,
        evidence_level: fat_level,
    };

    // 4. Difficulty dosing: group audit_points into sittings and compare next-sitting unfamiliar residuals.
    let sittings = sitting_audits(observations, audit_points);
    let total_pts = audit_points.len().max(1) as f64;
    let overwhelming_rate = audit_points
        .iter()
        .filter(|p| p.zone == DifficultyZone::Overwhelming)
        .count() as f64
        / total_pts;
    let mut next_gain_by_zone: BTreeMap<u8, Vec<f64>> = BTreeMap::new();
    let zone_key = |z: DifficultyZone| match z {
        DifficultyZone::Comfort | DifficultyZone::Reinforce => 0u8,
        DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough => 1u8,
        DifficultyZone::Overwhelming => 2u8,
    };
    for pair in sittings.windows(2) {
        let cur = &pair[0];
        let next = &pair[1];
        if cur.len() < 2 {
            continue;
        }
        let next_unfam: Vec<f64> = next
            .iter()
            .filter(|p| p.is_unfamiliar && p.outcome == PlayOutcomeKind::Cleared)
            .map(|p| p.error_pp)
            .collect();
        if next_unfam.is_empty() {
            continue;
        }
        let mut counts = [0usize; 3];
        for p in cur {
            counts[zone_key(p.zone) as usize] += 1;
        }
        let dom_bucket = (0..3).max_by_key(|&i| counts[i]).unwrap_or(1) as u8;
        next_gain_by_zone.entry(dom_bucket).or_default().push(stats::mean(&next_unfam));
    }
    let (best_zone, dosing_verdict, dosing_level) = if sittings.len() < 6 || next_gain_by_zone.len() < 2 {
        let extra = if overwhelming_rate >= 0.35 && audit_points.len() >= 10 {
            format!(
                " {:.0}% of recent attempts sat in Overwhelming territory, which limits usable feedback.",
                overwhelming_rate * 100.0
            )
        } else {
            String::new()
        };
        (
            None,
            format!("Need at least 6 distinct sittings across different zones to measure difficulty dosing.{extra}"),
            EvidenceLevel::InsufficientEvidence,
        )
    } else {
        let best_bucket = next_gain_by_zone
            .iter()
            .filter(|(_, v)| v.len() >= 2)
            .max_by(|a, b| stats::mean(a.1).total_cmp(&stats::mean(b.1)));
        match best_bucket {
            Some((&b, vals)) => {
                let z = match b {
                    0 => DifficultyZone::Reinforce,
                    1 => DifficultyZone::RazorsEdge,
                    _ => DifficultyZone::Overwhelming,
                };
                let avg = stats::mean(vals);
                (
                    Some(z),
                    format!(
                        "Sittings centred on {} produced the strongest next-sitting unfamiliar residuals ({:+.1} pp across {} transitions).",
                        z.label(),
                        avg,
                        vals.len()
                    ),
                    EvidenceLevel::TestableHypothesis,
                )
            }
            None => (
                None,
                "Difficulty dosing across sittings is still too sparse to distinguish optimal load.".into(),
                EvidenceLevel::InsufficientEvidence,
            ),
        }
    };
    let difficulty_dosing = DifficultyDosingAssessment {
        sittings_analyzed: sittings.len(),
        best_zone,
        overwhelming_rate,
        verdict: dosing_verdict,
        evidence_level: dosing_level,
    };

    // 5. Weakness resolution tracker (check lagging skillsets on unfamiliar charts).
    let mut weakness_resolutions = Vec::new();
    for st in &model.skills {
        if st.n_obs < 4 {
            continue;
        }
        let is_lagging = model.weakest_skill == Some(st.skill)
            || st.relative_strength.is_some_and(|r| r < -0.10);
        if !is_lagging && st.delta_30d.is_none_or(|d| d < 0.05) {
            continue;
        }
        let recent_unfam: Vec<&PredictionAuditPoint> = unfam
            .iter()
            .copied()
            .filter(|p| p.primary_skill == st.skill && p.played_at_ms >= cutoff_30d)
            .collect();
        let (status, level, detail) = if recent_unfam.len() < 3 {
            (
                WeaknessResolutionStatus::InsufficientEvidence,
                EvidenceLevel::InsufficientEvidence,
                format!(
                    "Only {} unfamiliar {} clears in 30 days — play Progress Validation picks to test resolution.",
                    recent_unfam.len(),
                    st.label.to_lowercase()
                ),
            )
        } else {
            let res = stats::mean(&recent_unfam.iter().map(|p| p.error_pp).collect::<Vec<_>>());
            let rel = st.relative_strength.unwrap_or(0.0);
            if rel >= -0.05 && st.delta_30d.is_some_and(|d| d >= 0.05) && res >= 0.0 {
                (
                    WeaknessResolutionStatus::Resolved,
                    EvidenceLevel::SupportedObservation,
                    format!(
                        "{} caught up to your profile average and held {:+.1} pp on {} unfamiliar charts.",
                        st.label, res, recent_unfam.len()
                    ),
                )
            } else if st.delta_30d.is_some_and(|d| d >= 0.03) || res >= 1.0 {
                (
                    WeaknessResolutionStatus::Improving,
                    EvidenceLevel::TestableHypothesis,
                    format!(
                        "{} is trending upward ({:+.1} pp across {} unfamiliar plays) but still lags your strongest skill.",
                        st.label, res, recent_unfam.len()
                    ),
                )
            } else {
                (
                    WeaknessResolutionStatus::Persistent,
                    EvidenceLevel::SupportedObservation,
                    format!(
                        "{} remains a bottleneck ({:+.1} pp across {} unfamiliar plays).",
                        st.label, res, recent_unfam.len()
                    ),
                )
            }
        };
        weakness_resolutions.push(WeaknessResolution {
            skill: st.skill,
            label: st.label.clone(),
            status,
            unfamiliar_plays_recent: recent_unfam.len(),
            detail,
            evidence_level: level,
        });
    }

    // Concise headline & prioritized coaching insights.
    let mut insights = Vec::new();
    let drift_monitor = sitting_drift(&sittings);
    if matches!(drift_monitor.status.as_str(), "upward_drift" | "downward_drift") {
        insights.push(ProgressionInsight {
            key: "sitting_drift".into(),
            title: "Unfamiliar accuracy drift".into(),
            detail: drift_monitor.summary.clone(),
            evidence_level: drift_monitor.evidence_level,
        });
    }
    if drift_monitor.status == "insufficient_data" && drift_monitor.n_survival_sittings > 0 {
        insights.push(ProgressionInsight {
            key: "unfamiliar_survival".into(),
            title: "Clearing unfamiliar charts".into(),
            detail: drift_monitor.summary.clone(),
            evidence_level: drift_monitor.evidence_level,
        });
    }
    insights.push(ProgressionInsight {
        key: "transfer_vs_memorisation".into(),
        title: "Transfer vs memorisation".into(),
        detail: transfer.verdict.clone(),
        evidence_level: transfer.evidence_level,
    });
    if fatigue.evidence_level != EvidenceLevel::InsufficientEvidence {
        insights.push(ProgressionInsight {
            key: "fatigue_vs_skill".into(),
            title: "Session fatigue vs skill boundary".into(),
            detail: fatigue.verdict.clone(),
            evidence_level: fatigue.evidence_level,
        });
    }
    if let Some(plat) = skill_trajectories.iter().find(|t| t.status == TrajectoryStatus::Plateau) {
        insights.push(ProgressionInsight {
            key: format!("plateau:{}", plat.skill.key()),
            title: format!("Possible {} plateau", plat.label.to_lowercase()),
            detail: plat.detail.clone(),
            evidence_level: plat.evidence_level,
        });
    }
    if let Some((sk, _)) = fastest {
        insights.push(ProgressionInsight {
            key: format!("responsive:{}", sk.key()),
            title: format!("{} is responding fastest", sk.label()),
            detail: format!("{} showed the largest frontier gain per recent play over the last 30 days.", sk.label()),
            evidence_level: EvidenceLevel::TestableHypothesis,
        });
    }
    if difficulty_dosing.evidence_level != EvidenceLevel::InsufficientEvidence || difficulty_dosing.overwhelming_rate >= 0.35 {
        insights.push(ProgressionInsight {
            key: "difficulty_dosing".into(),
            title: "Difficulty dosing".into(),
            detail: difficulty_dosing.verdict.clone(),
            evidence_level: difficulty_dosing.evidence_level,
        });
    }

    let headline = if completed.len() < 8 {
        "Building your learning baseline — more unfamiliar plays will unlock transfer and plateau signals.".into()
    } else if let Some(imp) = skill_trajectories.iter().find(|t| t.status == TrajectoryStatus::Improving) {
        format!("{} is climbing cleanly; track unfamiliar clears to confirm transfer.", imp.label)
    } else if let Some(plat) = skill_trajectories.iter().find(|t| t.status == TrajectoryStatus::Plateau) {
        format!("{} looks plateaued recently — switching pattern density or rate may restart growth.", plat.label)
    } else {
        "Skill profile is tracking steadily across unfamiliar and repeated plays.".into()
    };

    ProgressionIntelligence {
        headline,
        transfer,
        skill_trajectories,
        fatigue,
        difficulty_dosing,
        weakness_resolutions,
        fastest_responding_skill: fastest.map(|(s, _)| s),
        insights,
        drift_monitor: Some(drift_monitor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_profile::synthetic_profile;
    use crate::skill_model::{build_skill_model_with_audit, predict_chart, synth};

    #[test]
    fn sitting_drift_requires_sustained_residuals_and_counts_failures() {
        let obs = synth::generate(30, 55, &synth::Player::default());
        let now = obs.last().unwrap().played_at_ms;
        let (model, audit) = build_skill_model_with_audit(&obs, 4, Some(95.0), now);
        let mut points = Vec::new();
        for i in 0..12 {
            let mut p = audit[0].clone();
            p.play_id = i;
            p.played_at_ms = i * 86_400_000;
            p.is_unfamiliar = true;
            p.outcome = PlayOutcomeKind::Cleared;
            p.survived = true;
            p.p_clear = 0.9;
            p.error_pp = if i == 6 { 60.0 } else { 0.0 };
            points.push(p);
        }
        let mut failed = points[6].clone();
        failed.play_id = 20;
        failed.played_at_ms += 1_000;
        failed.outcome = PlayOutcomeKind::StruggleFail;
        failed.survived = false;
        points.push(failed);
        let report = analyze_progression(&[], &points, &model, now).drift_monitor.unwrap();
        assert_eq!(report.status, "stable");
        assert_eq!(report.n_sittings, 12);
        assert_eq!(report.n_survival_sittings, 12);
        assert!((report.mean_survival_residual.unwrap() - (0.1 - 0.5 / 12.0)).abs() < 1e-12);
        for p in &mut points[9..12] {
            p.error_pp = 3.0;
        }
        let report = analyze_progression(&[], &points, &model, now).drift_monitor.unwrap();
        assert_eq!(report.status, "upward_drift");
        assert_eq!(report.evidence_level, EvidenceLevel::SupportedObservation);
    }

    #[test]
    fn discrepancy_investigation_separates_bias_shift_from_skill_and_never_overclaims() {
        let mut pl = synth::Player::default();
        pl.noise_pp = 0.8;
        let obs = synth::generate(60, 33, &pl);
        let now = obs.last().unwrap().played_at_ms;
        let (model, _) = build_skill_model_with_audit(&obs, 4, Some(95.0), now);

        let mut test_obs = obs.last().unwrap().clone();
        test_obs.play_id = 999;
        test_obs.chart_hash = "brand-new-chart".into();
        // Pick a chart above the player's frontier so +8 pp clearly outperforms the forecast interval.
        test_obs.profile = synthetic_profile(Skillset::Stream, 11.5, None, 110.0, 1.2, 1.0);
        test_obs.rate = 1.0;
        test_obs.game_difficulty_at_rate = None;
        let pred = predict_chart(&model, &test_obs.profile, test_obs.rate, test_obs.game_difficulty_at_rate);

        // Case 1: Outperformed unfamiliar chart -> TestableHypothesis, NOT VerifiedMeasurement of causation.
        let mut out_obs = test_obs.clone();
        out_obs.accuracy = (pred.predicted_acc + 10.0).min(99.5);
        out_obs.centered_accuracy = Some((pred.centered_predicted_acc + 10.0).min(99.5));
        let rep = investigate_discrepancy(&pred, &out_obs, &model, true, 0.0, PredictionSource::Prospective);
        assert_eq!(rep.verdict, DiscrepancyVerdict::Outperformed);
        assert!(rep.hypotheses.iter().any(|h| h.evidence_level == EvidenceLevel::TestableHypothesis));
        assert!(rep.what_system_learned.contains("unfamiliar"));

        // Case 2: Raw accuracy dropped because of timing bias while centred accuracy matched.
        let mut bias_obs = test_obs.clone();
        bias_obs.accuracy = (pred.predicted_acc - 9.0).max(40.0);
        bias_obs.centered_accuracy = Some(pred.centered_predicted_acc);
        bias_obs.head_median = -38.0;
        let rep_bias = investigate_discrepancy(&pred, &bias_obs, &model, true, 0.0, PredictionSource::Prospective);
        assert!(rep_bias.hypotheses.iter().any(|h| h.key == "timing_bias_shift"));
    }

    #[test]
    fn progression_intelligence_distinguishes_unfamiliar_transfer_from_memorisation() {
        let pl = synth::Player { improve_per_day: 0.005, ..synth::Player::default() };
        let mut obs = synth::generate(90, 55, &pl);
        let now = obs.last().unwrap().played_at_ms;
        // Make last 15 plays repeated charts with inflated accuracy to test memorisation detection.
        for i in 75..90 {
            obs[i].chart_hash = obs[i - 30].chart_hash.clone();
            obs[i].accuracy = (obs[i].accuracy + 5.0).min(99.5);
            obs[i].centered_accuracy = Some(obs[i].accuracy);
        }
        let (model, audit) = build_skill_model_with_audit(&obs, 4, Some(95.0), now);
        let prog = analyze_progression(&obs, &audit, &model, now);
        assert!(prog.transfer.unfamiliar_n >= 60);
        assert!(prog.transfer.familiar_n >= 10);
        assert!(prog.transfer.familiar_vs_unfamiliar_gap_pp.unwrap_or(0.0) > 1.5);
        assert!(!prog.insights.is_empty());
    }

    #[test]
    fn unexpected_fail_under_fatigue_flags_fatigue_hypothesis() {
        let obs = synth::generate(50, 12, &synth::Player::default());
        let now = obs.last().unwrap().played_at_ms;
        let (model, _) = build_skill_model_with_audit(&obs, 4, Some(95.0), now);
        let easy_prof = synthetic_profile(Skillset::Stream, 5.0, None, 100.0, 1.1, 0.5);
        let mut pred = predict_chart(&model, &easy_prof, 1.0, None);
        pred.p_clear = 0.85;
        let mut fail_obs = obs.last().unwrap().clone();
        fail_obs.profile = easy_prof;
        fail_obs.ended_early = true;
        fail_obs.accuracy = 68.0;
        fail_obs.total_judgements = 200;
        fail_obs.miss_count = 35;
        let rep = investigate_discrepancy(&pred, &fail_obs, &model, true, 1.4, PredictionSource::Prospective);
        assert_eq!(rep.verdict, DiscrepancyVerdict::UnexpectedFail);
        assert!(rep.hypotheses.iter().any(|h| h.key == "acute_sitting_fatigue"));
    }

    #[test]
    fn partial_run_does_not_grade_full_chart_metrics() {
        let obs = synth::generate(1, 12, &synth::Player::default());
        let mut actual = obs[0].clone();
        let (model, _) = build_skill_model_with_audit(&[], 4, None, actual.played_at_ms);
        let mut prediction = predict_chart(&model, &actual.profile, 1.0, None);
        prediction.p_clear = 0.85;
        prediction.predicted_misses = 10.0;
        prediction.misses_lo = 6.0;
        prediction.misses_hi = 15.0;
        actual.ended_early = true;
        actual.total_judgements = 100;
        actual.miss_count = 2;
        actual.centered_accuracy = Some(94.0);
        actual.head_mad = 10.0;

        let report = investigate_discrepancy(&prediction, &actual, &model, true, 0.0, PredictionSource::Prospective);
        assert_eq!(report.verdict, DiscrepancyVerdict::UnexpectedFail);
        assert_eq!(report.metrics.len(), 5);
        for metric in &report.metrics[1..] {
            assert_eq!(metric.tone, MetricOutcomeTone::AsExpected, "{}", metric.key);
            assert_eq!(metric.in_interval, None);
            assert!(metric.delta_text.contains("Partial run (ended early)"));
        }
    }

    #[test]
    fn fast_replay_sections_align_by_song_time_overlap() {
        use crate::skill_model::{SectionOutcome, SectionPrediction};

        let obs = synth::generate(1, 12, &synth::Player::default());
        let mut actual = obs[0].clone();
        let (model, _) = build_skill_model_with_audit(&[], 4, None, actual.played_at_ms);
        actual.profile = synthetic_profile(Skillset::Stream, 5.0, None, 50.0, 1.0, 0.5);
        actual.rate = 1.25;
        actual.ended_early = false;
        let section = |start_ms, accuracy, mad_ms, n_miss| SectionOutcome {
            start_ms, end_ms: start_ms + 12_500, n_hits: 50, n_miss, accuracy,
            mad_ms, median_ms: 0.0, nps: 5.0,
        };
        actual.sections = vec![section(4_000, 90.0, 20.0, 10), section(16_500, 70.0, 40.0, 20)];
        let mut prediction = predict_chart(&model, &actual.profile, actual.rate, None);
        prediction.section_predictions = [0, 10_000, 30_000].map(|start_ms| SectionPrediction {
            start_ms, end_ms: start_ms + 10_000, nps: 6.0, peak_2s_nps: 7.0,
            primary_skill: Skillset::Stream, predicted_raw_acc: 92.0, predicted_centered_acc: 94.0,
            predicted_mad_ms: 20.0, predicted_misses: 5.0, cumulative_strain: 0.0, risk_score: 0.0,
        }).to_vec();

        let report = investigate_discrepancy(&prediction, &actual, &model, true, 0.0, PredictionSource::Prospective);
        assert_eq!(report.section_comparisons.len(), 2);
        assert_eq!(report.section_comparisons[0].actual_raw_acc, 90.0);
        let across_boundary = &report.section_comparisons[1];
        assert!((across_boundary.actual_raw_acc - 83.0).abs() < 1e-9);
        assert!((across_boundary.actual_mad_ms - 27.0).abs() < 1e-9);
        assert_eq!(across_boundary.actual_misses, 11);
    }

    #[test]
    fn negative_unfamiliar_transfer_and_negative_fatigue_cost_are_not_mislabeled_stable() {
        let obs = synth::generate(20, 7, &synth::Player::default());
        let now = obs.last().unwrap().played_at_ms;
        let (model, _) = build_skill_model_with_audit(&obs, 4, Some(95.0), now);
        let mk_pt = |i: i64, err: f64, fatigue: f64| PredictionAuditPoint {
            play_id: i,
            chart_hash: format!("hash-{i}"),
            played_at_ms: now - (30 - i) * 3_600_000 * 4,
            chart_label: format!("c-{i}"),
            primary_skill: Skillset::Stream,
            rate: 1.0,
            is_unfamiliar: true,
            outcome: PlayOutcomeKind::Cleared,
            p_clear: 0.9,
            survived: true,
            predicted_acc: 95.0,
            actual_acc: 95.0 + err,
            centered_predicted_acc: 95.0,
            actual_centered_acc: Some(95.0 + err),
            centered_in_80: Some(err.abs() <= 3.0),
            error_pp: err,
            interval_lo: 92.0,
            interval_hi: 98.0,
            in_80_interval: err.abs() <= 3.0,
            winkler_80: 6.0,
            crps: 1.0,
            predicted_misses: 2.0,
            actual_misses: 2,
            misses_in_80: true,
            predicted_mad_ms: 18.0,
            actual_mad_ms: 18.0,
            mad_in_80: true,
            p_target: 0.5,
            hit_target: true,
            zone: crate::skill_model::DifficultyZone::Reinforce,
            fatigue_load: fatigue,
        };
        let mut pts = Vec::new();
        for i in 0..6 {
            pts.push(mk_pt(i, -4.0, 0.2));
        }
        for i in 6..11 {
            pts.push(mk_pt(i, -0.5, 1.1));
        }
        let prog = analyze_progression(&obs, &pts, &model, now);
        assert!(
            prog.transfer.verdict.contains("below prior expectations"),
            "negative unfamiliar residual must not be called tracking closely: {}",
            prog.transfer.verdict
        );
        assert!(
            prog.fatigue.verdict.contains("better relative to predictions"),
            "large negative fatigue cost must not be called chart-driven within bounds: {}",
            prog.fatigue.verdict
        );
    }

    #[test]
    fn cusum_does_not_double_scale_mad() {
        // Baseline residuals with scaled MAD = 1.4826 * 1.0 = 1.4826.
        // Without double-scaling, a +2.5 shift produces z = 2.5 / 1.4826 ~= 1.686 (vs 1.137 if double-scaled).
        let baseline = [-1.0, -1.0, 0.0, 0.0, 1.0, 1.0];
        let mut sittings_storage = Vec::new();
        for (idx, &err) in baseline.iter().chain([2.5, 2.5, 2.5, 2.5].iter()).enumerate() {
            sittings_storage.push(PredictionAuditPoint {
                play_id: idx as i64,
                chart_hash: format!("sh-{idx}"),
                played_at_ms: idx as i64 * 10_000_000,
                chart_label: format!("s-{idx}"),
                primary_skill: Skillset::Stream,
                rate: 1.0,
                is_unfamiliar: true,
                outcome: PlayOutcomeKind::Cleared,
                p_clear: 0.9,
                survived: true,
                predicted_acc: 95.0,
                actual_acc: 95.0 + err,
                centered_predicted_acc: 95.0,
                actual_centered_acc: Some(95.0 + err),
                centered_in_80: Some(true),
                error_pp: err,
                interval_lo: 92.0,
                interval_hi: 98.0,
                in_80_interval: true,
                winkler_80: 6.0,
                crps: 1.0,
                predicted_misses: 2.0,
                actual_misses: 2,
                misses_in_80: true,
                predicted_mad_ms: 18.0,
                actual_mad_ms: 18.0,
                mad_in_80: true,
                p_target: 0.5,
                hit_target: true,
                zone: crate::skill_model::DifficultyZone::Reinforce,
                fatigue_load: 0.2,
            });
        }
        let sittings: Vec<Vec<&PredictionAuditPoint>> = sittings_storage.iter().map(|p| vec![p]).collect();
        let drift = sitting_drift(&sittings);
        // 4 steps of (2.5 / 1.4826 - 0.5) = 4 * 1.1862 = 4.745 >= 4.0 -> upward_drift
        // (Double-scaled would have been 4 * (2.5 / 2.1981 - 0.5) = 2.549 < 4.0 -> missed!)
        assert_eq!(drift.status, "upward_drift", "cusum_pos={}", drift.cusum_pos);
        assert!(drift.cusum_pos > 4.5, "cusum_pos={}", drift.cusum_pos);
    }
}
