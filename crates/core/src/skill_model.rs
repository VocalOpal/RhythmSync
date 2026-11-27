//! Personalised predictive performance model: a self-auditing, walk-forward estimator of
//! what a player can clear, hit, and sustain on unfamiliar charts.
//!
//! Design rules (enforced by unit and regression tests):
//!
//! * **Strictly prequential (zero leakage).** Every play is predicted using only the state built
//!   from strictly *earlier* plays, scored against what actually happened (using proper scoring
//!   rules), and only then used to update the state.
//! * **Humble across all 5 metrics.** Survival (`p_clear`), raw accuracy, centred accuracy,
//!   miss count, and timing dispersion (`head_mad`) each compete against simple statistical
//!   baselines (running player average/base-rate and Quaver's own difficulty rating). Complex
//!   chart features only earn blend weight by beating simpler baselines out-of-sample.
//! * **Sharp AND honest intervals.** Adaptive Conformal Inference (Gibbs & Candès 2021) calibrates
//!   80% prediction intervals online, evaluated via the strictly proper Winkler Interval Score and
//!   native-unit empirical CRPS so overly broad intervals are penalised rather than rewarded.
//! * **Multidimensional & robust.** Five dynamic skill boundaries (`Comfort`, `Reinforce`,
//!   `RazorsEdge`, `Breakthrough`, `Overwhelming`) depend on the chart's bottleneck skillset,
//!   survival probability, stamina/recovery demand, and hand-load asymmetry — with Huber-damped
//!   Kalman updates so one unusually good or bad play never distorts boundaries.

use crate::chart_profile::{
    ALL_SKILLSETS, ChartProfile, STAMINA_WINDOW_SECS, Skillset, effective_skill_density, profile_for_mods, skiba_peak_deficit,
};
use crate::model::EvidenceLevel;
use crate::stats;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const SKILL_MODEL_VERSION: &str = "skill/4";

const DAY_MS: f64 = 86_400_000.0;
const SITTING_GAP_MS: i64 = 90 * 60 * 1000;
const FATIGUE_TAU_MS: f64 = 25.0 * 60.0 * 1000.0;
/// Two-sided 80% normal quantile ($\alpha = 0.20$).
const Z80: f64 = 1.281_551_565_544_600_5;
const TARGET_ALPHA: f64 = 0.20;
const ACI_GAMMA: f64 = 0.045;
const ACI_WINDOW: usize = 100;
const INITIAL_SIGMA: f64 = 0.55;
const MAX_SIGMA: f64 = 0.8;
/// Skill variance added per idle day (rust) and per play (skills drift as players improve).
const Q_PER_DAY: f64 = 0.0045;
const Q_PER_PLAY: f64 = 0.0025;
const HUBER_PED_CAP: f64 = 0.45;
const DEFAULT_TARGET: f64 = 95.0;
const BASELINE_LOSS_PRIOR: f64 = 36.0;
const RECENCY_DAYS: f64 = 30.0;
pub const RUST_DAYS: f64 = 14.0;
const MIN_ACTIVE_SHARE: f64 = 0.04;
/// Completed plays needed before accuracy predictions are audited.
const WARMUP_PLAYS: usize = 3;
pub const RATE_EXPONENT_RANGE: (f64, f64) = (0.65, 1.45);
pub const ACC_SLOPE_RANGE: (f64, f64) = (9.5, 40.0);
const EW_LOSS_ALPHA: f64 = 0.1;
const RECENT_POINTS: usize = 50;
/// A skill model must beat the naive mean by at least this much MAE to claim it does.
const BEATS_MARGIN_PP: f64 = 0.1;
const MISS_RATE_EPS: f64 = 0.002;

// ---------------------------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayOutcomeKind {
    Cleared,
    StruggleFail,
    AmbiguousQuit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionOutcome {
    pub start_ms: i32,
    pub end_ms: i32,
    pub n_hits: usize,
    pub n_miss: usize,
    pub accuracy: f64,
    pub mad_ms: f64,
    pub median_ms: f64,
    pub nps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayObservation {
    pub play_id: i64,
    pub chart_hash: String,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub key_count: u8,
    pub rate: f64,
    #[serde(default)]
    pub mods: i64,
    /// Quaver accuracy, 0..100.
    pub accuracy: f64,
    /// Accuracy after removing the play's global timing offset.
    #[serde(default)]
    pub centered_accuracy: Option<f64>,
    pub ended_early: bool,
    pub head_mad: f64,
    pub head_median: f64,
    #[serde(default)]
    pub miss_count: usize,
    #[serde(default)]
    pub total_judgements: usize,
    #[serde(default)]
    pub judged_fraction: f64,
    pub profile: ChartProfile,
    pub game_difficulty_at_rate: Option<f64>,
    pub per_skill_acc: [Option<(f64, usize)>; 8],
    pub left_mad: Option<f64>,
    pub right_mad: Option<f64>,
    /// `(lane, mad_ms, n_hits)`.
    pub lane_mads: Vec<(u8, f64, usize)>,
    /// Highest NPS sustained cleanly over each stamina window. All zeros = unknown; the model
    /// then derives a conservative estimate from the chart profile for clean, completed plays.
    pub rolling_clean_nps: [(u32, f64); 6],
    /// Actual 10s section outcomes from the replay, when available.
    #[serde(default)]
    pub sections: Vec<SectionOutcome>,
}

/// Five multidimensional dynamic skill boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifficultyZone {
    /// Comfortably within current ability (warm-up / high-confidence clear & accuracy).
    Comfort,
    /// Appropriate for reinforcing skills and building consistency.
    Reinforce,
    /// Sitting directly at current performance ceiling (formerly `push`).
    #[serde(alias = "push")]
    RazorsEdge,
    /// Slightly beyond demonstrated ability, realistically achievable (formerly `reach`).
    #[serde(alias = "reach")]
    Breakthrough,
    /// Presently counterproductive or overwhelmingly difficult (formerly `out_of_range`).
    #[serde(alias = "out_of_range")]
    Overwhelming,
}

impl DifficultyZone {
    pub fn label(self) -> &'static str {
        match self {
            DifficultyZone::Comfort => "Comfort",
            DifficultyZone::Reinforce => "Reinforce",
            DifficultyZone::RazorsEdge => "Razor's Edge",
            DifficultyZone::Breakthrough => "Breakthrough",
            DifficultyZone::Overwhelming => "Overwhelming",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationStatus {
    InsufficientData,
    Learning,
    Calibrated,
    Uncertain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillState {
    pub skill: Skillset,
    pub label: String,
    /// Frontier on the log-density axis: density at which `target_acc` is expected.
    pub mu: f64,
    pub sigma: f64,
    /// 80% credible half-width of the frontier (`Z80 * sigma`).
    pub width: f64,
    pub n_obs: usize,
    pub total_notes: usize,
    pub last_played_ms: Option<i64>,
    /// Recency-weighted soft top-k of performance-equivalent difficulties (Etterna-style).
    pub ceiling: f64,
    pub frontier_nps: f64,
    pub ceiling_nps: f64,
    pub delta_30d: Option<f64>,
    /// `mu` minus how dense this skillset typically is relative to chart average in the
    /// player's own history. Comparable across skillsets (raw `mu` is not: chordjack nps
    /// is naturally higher than stream nps).
    pub relative_strength: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaminaPoint {
    pub window_secs: u32,
    pub sustained_nps: f64,
    pub n_supporting: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaminaCurve {
    pub points: Vec<StaminaPoint>,
    pub burst_nps: f64,
    /// Power-law decay `sustained(W) = burst * (W / 5 s)^-k`.
    pub decay_slope_k: f64,
    /// Duration the player holds >= 75% of burst density.
    pub comfortable_length_s: f64,
    pub n_plays: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpreadCurvePoint {
    pub nps: f64,
    pub mad_ms: f64,
    pub n: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpreadCurve {
    /// Equal-count quantile groups (no fixed NPS bins).
    pub points: Vec<SpreadCurvePoint>,
    /// `mad_ms = coeff_a * nps^exp_b`.
    pub coeff_a: f64,
    pub exp_b: f64,
    pub nps_at_20ms: Option<f64>,
    pub nps_at_30ms: Option<f64>,
    pub spread_at_frontier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionPrediction {
    pub start_ms: i32,
    pub end_ms: i32,
    pub nps: f64,
    pub peak_2s_nps: f64,
    pub primary_skill: Skillset,
    pub predicted_raw_acc: f64,
    pub predicted_centered_acc: f64,
    pub predicted_mad_ms: f64,
    pub predicted_misses: f64,
    pub cumulative_strain: f64,
    pub risk_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PredictedSectionRisk {
    pub start_ms: i32,
    pub end_ms: i32,
    pub nps: f64,
    pub primary_skill: Skillset,
    pub predicted_raw_acc: f64,
    pub predicted_mad_ms: f64,
    pub predicted_misses: f64,
    pub risk_score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeteriorationHypothesis {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub evidence_level: EvidenceLevel,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartPrediction {
    /// Probability `[0, 1]` of clearing/surviving the chart without failing.
    #[serde(default = "default_clear_prob")]
    pub p_clear: f64,
    pub predicted_acc: f64,
    #[serde(default)]
    pub centered_predicted_acc: f64,
    pub interval_lo: f64,
    pub interval_hi: f64,
    #[serde(default)]
    pub centered_interval_lo: f64,
    #[serde(default)]
    pub centered_interval_hi: f64,
    #[serde(default)]
    pub predicted_misses: f64,
    #[serde(default)]
    pub misses_lo: f64,
    #[serde(default)]
    pub misses_hi: f64,
    #[serde(default)]
    pub predicted_miss_rate: f64,
    #[serde(default)]
    pub predicted_mad_ms: f64,
    #[serde(default)]
    pub mad_lo: f64,
    #[serde(default)]
    pub mad_hi: f64,
    #[serde(default)]
    pub predicted_bias_ms: f64,
    /// Probability of reaching the target on centred accuracy, conditional on clearing.
    pub p_target: f64,
    pub zone: DifficultyZone,
    pub dominant_skill: Skillset,
    pub effective_nps: f64,
    pub uncertainty_pp: f64,
    #[serde(default)]
    pub max_skill_gap: f64,
    #[serde(default = "default_evidence_level")]
    pub confidence_level: EvidenceLevel,
    #[serde(default)]
    pub confidence_score: f64,
    #[serde(default)]
    pub confidence_note: String,
    #[serde(default)]
    pub archetype: String,
    #[serde(default)]
    pub struggle_sections: Vec<PredictedSectionRisk>,
    #[serde(default)]
    pub section_predictions: Vec<SectionPrediction>,
    #[serde(default)]
    pub deterioration_hypotheses: Vec<DeteriorationHypothesis>,
}

fn default_clear_prob() -> f64 {
    0.5
}

fn default_evidence_level() -> EvidenceLevel {
    EvidenceLevel::InsufficientEvidence
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PredictionAuditPoint {
    pub play_id: i64,
    pub chart_hash: String,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub is_unfamiliar: bool,
    pub outcome: PlayOutcomeKind,
    pub p_clear: f64,
    pub survived: bool,
    pub predicted_acc: f64,
    pub actual_acc: f64,
    pub error_pp: f64,
    pub interval_lo: f64,
    pub interval_hi: f64,
    pub in_80_interval: bool,
    pub winkler_80: f64,
    pub crps: f64,
    pub centered_predicted_acc: f64,
    pub actual_centered_acc: Option<f64>,
    pub centered_in_80: Option<bool>,
    pub predicted_misses: f64,
    pub actual_misses: usize,
    pub misses_in_80: bool,
    pub predicted_mad_ms: f64,
    pub actual_mad_ms: f64,
    pub mad_in_80: bool,
    /// Probability of reaching the target on centred accuracy, conditional on clearing.
    pub p_target: f64,
    /// True when a clear's measured centred accuracy reached the forecast target.
    pub hit_target: bool,
    pub rate: f64,
    pub primary_skill: Skillset,
    pub zone: DifficultyZone,
    pub fatigue_load: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricCalibration {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub n_evaluated: usize,
    pub mae: f64,
    pub signed_bias: f64,
    pub coverage_80: f64,
    pub winkler_80: f64,
    pub crps: Option<f64>,
    pub baseline_mean_mae: f64,
    pub baseline_mean_winkler: f64,
    pub baseline_diff_mae: Option<f64>,
    pub beats_naive: bool,
    pub beats_game_diff: bool,
    #[serde(default)]
    pub below_rate: f64,
    #[serde(default)]
    pub above_rate: f64,
    #[serde(default)]
    pub paired_naive_n: usize,
    #[serde(default)]
    pub paired_naive_gain: Option<f64>,
    #[serde(default)]
    pub paired_naive_ci_lo: Option<f64>,
    #[serde(default)]
    pub paired_diff_n: usize,
    #[serde(default)]
    pub paired_diff_gain: Option<f64>,
    #[serde(default)]
    pub paired_diff_ci_lo: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationBin {
    pub lo: f64,
    pub hi: f64,
    pub n: usize,
    pub mean_probability: Option<f64>,
    pub clear_rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurvivalCalibration {
    pub n_evaluated: usize,
    pub clear_rate: f64,
    pub brier_score: f64,
    pub log_loss: f64,
    pub baseline_rate_brier: f64,
    pub baseline_diff_brier: Option<f64>,
    pub beats_base_rate: bool,
    pub beats_game_diff: bool,
    #[serde(default)]
    pub reliability: f64,
    #[serde(default)]
    pub resolution: f64,
    #[serde(default)]
    pub uncertainty: f64,
    #[serde(default)]
    pub calibration_bins: Vec<CalibrationBin>,
    #[serde(default)]
    pub paired_base_n: usize,
    #[serde(default)]
    pub paired_base_gain: Option<f64>,
    #[serde(default)]
    pub paired_base_ci_lo: Option<f64>,
    #[serde(default)]
    pub paired_diff_n: usize,
    #[serde(default)]
    pub paired_diff_gain: Option<f64>,
    #[serde(default)]
    pub paired_diff_ci_lo: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubsetAuditSummary {
    pub n_evaluated: usize,
    pub mae_pp: f64,
    pub signed_bias_pp: f64,
    pub coverage_80: f64,
    pub winkler_80: f64,
    pub survival_brier: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchetypeCalibration {
    pub skill: Skillset,
    pub label: String,
    pub n_evaluated: usize,
    pub mae_pp: f64,
    pub signed_bias_pp: f64,
    pub coverage_80: f64,
    pub winkler_80: f64,
    pub mad_mae_ms: f64,
    pub miss_mae: f64,
    pub clear_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationReport {
    pub n_evaluated: usize,
    pub mae_pp: f64,
    pub rmse_pp: f64,
    /// Mean of `actual - predicted` (positive = model too pessimistic).
    pub signed_bias_pp: f64,
    pub brier_score: f64,
    pub interval_80_coverage: f64,
    /// Strictly proper 80% Winkler Interval Score (lower = sharper & better calibrated).
    pub winkler_80_pp: f64,
    /// Strictly proper native-unit empirical CRPS (lower = better).
    pub crps_pp: f64,
    pub baseline_mean_mae_pp: f64,
    pub baseline_mean_winkler_pp: f64,
    pub baseline_diff_mae_pp: Option<f64>,
    pub skill_vs_naive_gain_pp: f64,
    pub beats_naive: bool,
    /// `false` when there is no game-difficulty baseline to compare against.
    pub beats_game_diff: bool,
    pub weight_skill: f64,
    pub weight_game_diff: f64,
    pub weight_mean: f64,
    pub learned_rate_exponent: f64,
    pub learned_acc_slope: f64,
    pub residual_sd_pp: f64,
    /// MAE of the skill predictor alone on the audited plays it could predict.
    pub skill_only_mae_pp: Option<f64>,
    /// MAE over the last third of audits minus the first third (negative = improving).
    pub mae_trend_pp: Option<f64>,
    pub survival: SurvivalCalibration,
    pub metrics: Vec<MetricCalibration>,
    pub unfamiliar_audit: SubsetAuditSummary,
    pub familiar_audit: SubsetAuditSummary,
    pub by_archetype: Vec<ArchetypeCalibration>,
    pub status: CalibrationStatus,
    pub verdict: String,
    pub recent_points: Vec<PredictionAuditPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandLaneProfile {
    pub weaker_hand: Option<String>,
    pub hand_gap_ms: Option<f64>,
    /// Signed `left_mad - right_mad` (positive = left looser/weaker).
    #[serde(default)]
    pub signed_hand_diff_ms: Option<f64>,
    pub weakest_lane: Option<u8>,
    pub lane_gap_ms: Option<f64>,
}

/// Online Adaptive Conformal Inference (Gibbs & Candès 2021) state for one continuous metric.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AciState {
    pub target_alpha: f64,
    pub alpha_t: f64,
    pub gamma: f64,
    // Legacy unsigned residuals cannot calibrate the two tails.
    #[serde(default)]
    pub signed_residuals: Vec<f64>,
}

impl Default for AciState {
    fn default() -> Self {
        AciState {
            target_alpha: TARGET_ALPHA,
            alpha_t: TARGET_ALPHA,
            gamma: ACI_GAMMA,
            signed_residuals: Vec::new(),
        }
    }
}

impl AciState {
    /// Half the calibrated interval width in standardized units.
    pub fn quantile_multiplier(&self) -> f64 {
        let (lo, hi) = self.distribution(0.0, 1.0, |x| x).interval;
        (hi - lo) / 2.0
    }

    fn distribution(&self, location: f64, scale: f64, native: impl Fn(f64) -> f64) -> EmpiricalForecast {
        static PRIOR: std::sync::OnceLock<[f64; 41]> = std::sync::OnceLock::new();
        let prior = PRIOR.get_or_init(|| std::array::from_fn(|k| {
            let p = (k as f64 + 0.5) / 41.0;
            let (mut lo, mut hi) = (-4.0, 4.0);
            for _ in 0..32 {
                let mid = (lo + hi) / 2.0;
                if normal_cdf(mid) < p {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            (lo + hi) / 2.0
        }));
        let atoms = prior.iter().map(|&r| (native(location + scale * r), 8.0 / 41.0))
            .chain(self.signed_residuals.iter().rev().take(ACI_WINDOW).enumerate().map(|(age, &r)| {
                (native(location + scale * r), 2.0_f64.powf(-(age as f64) / 40.0))
            })).collect();
        EmpiricalForecast::new(atoms, self.alpha_t)
    }

    pub fn update(&mut self, error: f64, scale: f64, covered: bool) {
        if error.is_finite() && scale.is_finite() && scale > 1e-6 {
            let norm = error / scale;
            if self.signed_residuals.len() >= ACI_WINDOW {
                self.signed_residuals.drain(..=self.signed_residuals.len() - ACI_WINDOW);
            }
            self.signed_residuals.push(norm);
        }
        let err = if covered { 0.0 } else { 1.0 };
        self.alpha_t = (self.alpha_t + self.gamma * (self.target_alpha - err)).clamp(0.02, 0.55);
    }
}

struct EmpiricalForecast {
    atoms: Vec<(f64, f64)>,
    interval: (f64, f64),
}

impl EmpiricalForecast {
    fn new(mut atoms: Vec<(f64, f64)>, alpha: f64) -> Self {
        let mass: f64 = atoms.iter().map(|&(_, w)| w).sum();
        atoms.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (_, weight) in &mut atoms {
            *weight /= mass;
        }
        let interval = (Self::quantile(&atoms, alpha / 2.0), Self::quantile(&atoms, 1.0 - alpha / 2.0));
        Self { atoms, interval }
    }

    fn quantile(atoms: &[(f64, f64)], q: f64) -> f64 {
        let mut cumulative = 0.0;
        for &(value, weight) in atoms {
            cumulative += weight;
            if cumulative >= q {
                return value;
            }
        }
        atoms.last().unwrap().0
    }

    fn crps(&self, actual: f64) -> f64 {
        let (mut cumulative_mass, mut cumulative_moment, mut score) = (0.0, 0.0, 0.0);
        // Sorted prefix sums evaluate the pairwise term exactly in one pass.
        for &(value, weight) in &self.atoms {
            score += weight * ((value - actual).abs() - (value * cumulative_mass - cumulative_moment));
            cumulative_mass += weight;
            cumulative_moment += weight * value;
        }
        score.max(0.0)
    }

    fn probability_at_least(&self, target: f64) -> f64 {
        self.atoms.iter().filter(|(value, _)| *value >= target).map(|(_, w)| w).sum::<f64>().clamp(0.0, 1.0)
    }
}

/// Exponential weights with fixed share restricted to the active specialists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecialistEnsemble {
    weights: [f64; 3],
}

impl Default for SpecialistEnsemble {
    fn default() -> Self {
        Self { weights: [1.0 / 3.0; 3] }
    }
}

impl SpecialistEnsemble {
    fn active_weights(&self, active: [bool; 3]) -> [f64; 3] {
        let weights = std::array::from_fn(|i| if active[i] { self.weights[i] } else { 0.0 });
        let mass: f64 = weights.iter().sum();
        if mass > 0.0 { weights.map(|w| w / mass) } else { weights }
    }

    fn forecast(&self, values: [Option<f64>; 3]) -> Option<f64> {
        let active = values.map(|value| value.is_some());
        active.iter().any(|&on| on).then(|| dot(&self.active_weights(active), &values.map(|v| v.unwrap_or(0.0))))
    }

    fn update(&mut self, losses: [Option<f64>; 3], eta: f64, share: f64) {
        let mut active_mass = 0.0;
        let mut n = 0;
        let attenuated: [f64; 3] = std::array::from_fn(|i| {
            if let Some(loss) = losses[i] {
                active_mass += self.weights[i];
                n += 1;
                self.weights[i] * (-eta * loss).exp()
            } else {
                0.0
            }
        });
        if n < 2 {
            return;
        }
        let total: f64 = attenuated.iter().sum();
        for (i, weight) in self.weights.iter_mut().enumerate() {
            if losses[i].is_some() {
                *weight = active_mass * ((1.0 - share) * attenuated[i] / total + share / n as f64);
            }
        }
    }

    fn observe_absolute(&mut self, forecasts: [Option<f64>; 3], actual: f64, cap: f64) {
        let losses = forecasts.map(|prediction| {
            prediction.map(|value| ((value - actual).abs() / cap).min(1.0))
        });
        self.update(losses, 3.5, 0.015);
    }
}

fn dot<const N: usize>(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn identity<const N: usize>() -> [[f64; N]; N] {
    diagonal_precision(&[1.0; N])
}

const SURVIVAL_PRIOR_PRECISION: [f64; 5] = [0.4; 5];
const MISS_PRIOR_PRECISION: [f64; 5] = [0.5, 1.0, 2.5, 4.0, 4.0];

fn diagonal_precision<const N: usize>(diagonal: &[f64; N]) -> [[f64; N]; N] {
    std::array::from_fn(|i| std::array::from_fn(|j| diagonal[i] * f64::from(i == j)))
}

fn default_surv_precision() -> [[f64; 5]; 5] {
    diagonal_precision(&SURVIVAL_PRIOR_PRECISION)
}

fn default_miss_precision() -> [[f64; 5]; 5] {
    diagonal_precision(&MISS_PRIOR_PRECISION)
}

fn cholesky_solve<const N: usize>(precision: &[[f64; N]; N], rhs: &[f64; N]) -> [f64; N] {
    let mut lower = [[0.0; N]; N];
    for i in 0..N {
        for j in 0..=i {
            let known: f64 = (0..j).map(|k| lower[i][k] * lower[j][k]).sum();
            let value = precision[i][j] - known;
            lower[i][j] = if i == j { value.sqrt() } else { value / lower[j][j] };
        }
    }
    let mut solution = [0.0; N];
    for i in 0..N {
        let known: f64 = (0..i).map(|j| lower[i][j] * solution[j]).sum();
        solution[i] = (rhs[i] - known) / lower[i][i];
    }
    for i in (0..N).rev() {
        let known: f64 = ((i + 1)..N).map(|j| lower[j][i] * solution[j]).sum();
        solution[i] = (solution[i] - known) / lower[i][i];
    }
    solution
}

fn moderated_logistic<const N: usize>(
    weights: &[f64; N], precision: &[[f64; N]; N], x: &[f64; N], extra_variance: f64,
) -> f64 {
    let variance = dot(x, &cholesky_solve(precision, x)).max(0.0) + extra_variance;
    sigmoid(dot(x, weights) / (1.0 + std::f64::consts::PI / 8.0 * variance).sqrt())
}

const PRECISION_RETENTION: f64 = 0.992;

fn forgotten_precision<const N: usize>(
    precision: &[[f64; N]; N], prior_precision: &[f64; N],
) -> [[f64; N]; N] {
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            PRECISION_RETENTION * precision[i][j]
                + (1.0 - PRECISION_RETENTION) * prior_precision[i] * f64::from(i == j)
        })
    })
}

fn add_information<const N: usize>(precision: &[[f64; N]; N], x: &[f64; N], information: f64) -> [[f64; N]; N] {
    std::array::from_fn(|i| std::array::from_fn(|j| precision[i][j] + information * x[i] * x[j]))
}

fn update_survival<const N: usize>(
    weights: &mut [f64; N], precision: &mut [[f64; N]; N], prior: [f64; N],
    prior_precision: &[f64; N], x: [f64; N], outcome: f64,
) {
    let previous = *weights;
    let reg = forgotten_precision(precision, prior_precision);
    // Discount the previous Gaussian approximation while retaining the original prior.
    let prior_pull: [f64; N] = std::array::from_fn(|i| {
        (1.0 - PRECISION_RETENTION) * prior_precision[i] * (prior[i] - previous[i])
    });
    for _ in 0..5 {
        let p = sigmoid(dot(weights, &x));
        let shift = std::array::from_fn(|i| weights[i] - previous[i]);
        let gradient = std::array::from_fn(|i| x[i] * (outcome - p) + prior_pull[i] - dot(&reg[i], &shift));
        let hessian = add_information(&reg, &x, p * (1.0 - p));
        let step = cholesky_solve(&hessian, &gradient);
        for i in 0..N {
            weights[i] += 0.8 * step[i];
        }
    }
    let p = sigmoid(dot(weights, &x));
    *precision = add_information(&reg, &x, p * (1.0 - p));
}

fn update_miss_counts(
    weights: &mut [f64; 5], precision: &mut [[f64; 5]; 5], x: [f64; 5], misses: f64, exposure: f64,
) {
    const RHO: f64 = 0.015;
    let p = sigmoid(dot(weights, &x));
    let dispersion = 1.0 + (exposure - 1.0) * RHO;
    let information = exposure * p * (1.0 - p) / dispersion;
    *precision = add_information(&forgotten_precision(precision, &MISS_PRIOR_PRECISION), &x, information);
    let prior = default_miss_w();
    let gradient = std::array::from_fn(|i| {
        x[i] * (misses - exposure * p) / dispersion
            + (1.0 - PRECISION_RETENTION) * MISS_PRIOR_PRECISION[i] * (prior[i] - weights[i])
    });
    let step = cholesky_solve(precision, &gradient);
    let scale = (0.5 / dot(&step, &step).sqrt()).min(1.0);
    for i in 0..5 {
        weights[i] += scale * step[i];
    }
}

/// Recursive least squares 1D linear regression `y = intercept + slope * x`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnlineRls {
    pub intercept: f64,
    pub slope: f64,
    pub cov: [f64; 4],
    pub n: usize,
}

impl Default for OnlineRls {
    fn default() -> Self {
        OnlineRls {
            intercept: 0.0,
            slope: 0.0,
            cov: [400.0, 0.0, 0.0, 400.0],
            n: 0,
        }
    }
}

impl OnlineRls {
    pub fn predict(&self, x: f64) -> Option<f64> {
        if self.n < 5 || !x.is_finite() {
            return None;
        }
        let y = self.intercept + self.slope * x;
        y.is_finite().then_some(y)
    }

    pub fn update(&mut self, x: f64, y: f64, fallback_intercept: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        const LAMBDA: f64 = 0.985;
        if self.n == 0 {
            self.intercept = fallback_intercept;
            self.slope = 0.0;
        }
        let c = self.cov;
        let px = [c[0] + c[1] * x, c[2] + c[3] * x];
        let denom = LAMBDA + px[0] + x * px[1];
        if denom.abs() < 1e-12 {
            return;
        }
        let k = [px[0] / denom, px[1] / denom];
        let err = y - (self.intercept + self.slope * x);
        self.intercept += k[0] * err;
        self.slope += k[1] * err;
        let mut next = [
            (c[0] - k[0] * px[0]) / LAMBDA,
            (c[1] - k[0] * px[1]) / LAMBDA,
            (c[2] - k[1] * px[0]) / LAMBDA,
            (c[3] - k[1] * px[1]) / LAMBDA,
        ];
        scale_diff_cov(&mut next, 1.0);
        self.cov = next;
        self.n += 1;
    }

    pub fn inflate(&mut self, factor: f64) {
        scale_diff_cov(&mut self.cov, factor);
    }
}

/// Every learned parameter needed to make a pure, deterministic prediction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearnedParams {
    pub rate_exponent: f64,
    pub acc_slope: f64,
    pub bias_correction_pp: f64,
    pub transition_coef: f64,
    /// Running mean transition complexity: the penalty is applied relative to a typical chart
    /// so it never shifts the meaning of `mu`.
    pub transition_center: f64,
    /// Sensitivity to sustained strain without recovery.
    #[serde(default)]
    pub stamina_strain_coef: f64,
    #[serde(default)]
    pub stamina_strain_center: f64,
    /// Sensitivity to weak-hand load excess (pp per ms*load).
    #[serde(default)]
    pub hand_acc_coef: f64,
    /// Sensitivity to acute within-sitting fatigue (pp per fatigue unit).
    #[serde(default)]
    pub fatigue_acc_coef: f64,
    pub diff_reg_intercept: f64,
    pub diff_reg_slope: f64,
    /// RLS covariance `[p00, p01, p10, p11]` for the difficulty regression.
    pub diff_reg_cov: [f64; 4],
    pub diff_n: usize,
    pub running_mean_acc: Option<f64>,
    pub running_mean_centered_acc: Option<f64>,
    pub ew_loss_skill: f64,
    pub ew_loss_mean: f64,
    pub ew_loss_combined: f64,
    pub ew_loss_centered_combined: f64,
    /// Expected loss in recorded accuracy from the global timing offset.
    #[serde(default)]
    pub ew_offset_penalty_pp: f64,
    /// Online density-dependent timing bias model (`bias_ms = intercept + slope * (nps - center)`).
    #[serde(default)]
    pub bias_intercept_ms: f64,
    #[serde(default)]
    pub bias_density_slope: f64,
    #[serde(default)]
    pub bias_nps_center: f64,
    #[serde(default)]
    pub ew_abs_bias_ms: f64,
    #[serde(default)]
    pub bias_n: usize,
    pub residual_sd_pp: f64,
    pub centered_residual_sd_pp: f64,
    /// Pooled frontier used as the prior for skillsets never observed.
    pub overall_mu: Option<f64>,
    /// Running EW variance of `ln(rate)` and of the skill gap, for normalised updates.
    pub ew_rate_x2: f64,
    pub ew_gap2: f64,
    /// Online survival logistic regression weights `[intercept, gap, peak_overload, strain, fatigue]`.
    #[serde(default = "default_surv_weights")]
    pub surv_w: [f64; 5],
    #[serde(default)]
    pub surv_n: usize,
    #[serde(default = "default_clear_prob")]
    pub surv_base_rate: f64,
    #[serde(default = "default_surv_diff_w")]
    pub surv_diff_w: [f64; 2],
    #[serde(default)]
    pub surv_diff_n: usize,
    /// Online timing dispersion (ln MAD) model `[intercept, ln_nps, gap, tech, fatigue, hand]`.
    #[serde(default = "default_mad_w")]
    pub mad_w: [f64; 6],
    #[serde(default)]
    pub mad_ln_nps_center: f64,
    #[serde(default)]
    pub mad_running_mean: Option<f64>,
    #[serde(default)]
    pub mad_diff_rls: OnlineRls,
    #[serde(default = "default_mad_loss_prior")]
    pub ew_loss_mad_mean: f64,
    #[serde(default)]
    pub mad_n: usize,
    /// Online quasi-binomial model `[intercept, gap, max_gap, strain, fatigue]`.
    #[serde(default = "default_miss_w")]
    pub miss_w: [f64; 5],
    #[serde(default)]
    pub miss_running_mean_log: Option<f64>,
    #[serde(default)]
    pub miss_diff_rls: OnlineRls,
    #[serde(default = "default_miss_loss_prior")]
    pub ew_loss_miss_mean: f64,
    #[serde(default = "default_miss_loss_prior")]
    pub ew_loss_miss_combined: f64,
    #[serde(default)]
    pub miss_n: usize,
    /// Running burst-NPS reference for peak overload calculations.
    #[serde(default = "default_burst_ref")]
    pub ew_burst_nps: f64,
    /// Signed online EW `left_mad - right_mad` (ms) used prequentially for hand-load interaction.
    #[serde(default)]
    pub ew_signed_hand_diff_ms: f64,
    #[serde(default)]
    pub hand_obs_n: usize,
    /// Adaptive Conformal Inference states for each continuous metric.
    #[serde(default)]
    pub aci_raw_acc: AciState,
    #[serde(default)]
    pub aci_centered_acc: AciState,
    #[serde(default)]
    pub aci_mad: AciState,
    #[serde(default)]
    pub aci_miss_log: AciState,
    #[serde(default)]
    pub raw_ensemble: SpecialistEnsemble,
    #[serde(default)]
    pub centered_ensemble: SpecialistEnsemble,
    #[serde(default)]
    pub survival_ensemble: SpecialistEnsemble,
    #[serde(default)]
    pub mad_ensemble: SpecialistEnsemble,
    #[serde(default)]
    pub miss_ensemble: SpecialistEnsemble,
    #[serde(default = "default_surv_precision")]
    pub surv_precision: [[f64; 5]; 5],
    #[serde(default = "identity")]
    pub surv_diff_precision: [[f64; 2]; 2],
    #[serde(default = "default_miss_precision")]
    pub miss_precision: [[f64; 5]; 5],
    /// Display frontier shift from the coordinate system used for fitting.
    #[serde(default)]
    pub frontier_display_shift: f64,
    #[serde(default = "default_mad_log_variance")]
    pub mad_log_variance: f64,
}

fn default_surv_weights() -> [f64; 5] {
    [1.15, -2.8, -1.1, -0.35, -0.20]
}
fn default_surv_diff_w() -> [f64; 2] {
    [3.5, -1.5]
}
fn default_mad_w() -> [f64; 6] {
    [3.0, 0.35, 0.25, 0.04, 0.04, 0.03]
}
fn default_mad_log_variance() -> f64 {
    0.05
}
fn default_mad_loss_prior() -> f64 {
    25.0
}
fn default_miss_w() -> [f64; 5] {
    [-4.8, 1.8, 0.0, 0.0, 0.0]
}
fn default_miss_loss_prior() -> f64 {
    1.2
}
fn default_burst_ref() -> f64 {
    8.0
}

impl Default for LearnedParams {
    fn default() -> Self {
        LearnedParams {
            rate_exponent: 1.0,
            acc_slope: 15.0,
            bias_correction_pp: 0.0,
            transition_coef: 0.5,
            transition_center: 1.0,
            stamina_strain_coef: 0.35,
            stamina_strain_center: 0.5,
            hand_acc_coef: 0.12,
            fatigue_acc_coef: 0.35,
            diff_reg_intercept: 0.0,
            diff_reg_slope: 0.0,
            diff_reg_cov: [400.0, 0.0, 0.0, 400.0],
            diff_n: 0,
            running_mean_acc: None,
            running_mean_centered_acc: None,
            ew_loss_skill: BASELINE_LOSS_PRIOR,
            ew_loss_mean: BASELINE_LOSS_PRIOR,
            ew_loss_combined: 25.0,
            ew_loss_centered_combined: 20.0,
            ew_offset_penalty_pp: 0.0,
            bias_intercept_ms: 0.0,
            bias_density_slope: 0.0,
            bias_nps_center: 6.0,
            ew_abs_bias_ms: 0.0,
            bias_n: 0,
            residual_sd_pp: 5.0,
            centered_residual_sd_pp: 4.5,
            overall_mu: None,
            ew_rate_x2: 0.01,
            ew_gap2: 0.05,
            surv_w: default_surv_weights(),
            surv_n: 0,
            surv_base_rate: 0.65,
            surv_diff_w: default_surv_diff_w(),
            surv_diff_n: 0,
            mad_w: default_mad_w(),
            mad_ln_nps_center: 6.0f64.ln(),
            mad_running_mean: None,
            mad_diff_rls: OnlineRls::default(),
            ew_loss_mad_mean: default_mad_loss_prior(),
            mad_n: 0,
            miss_w: default_miss_w(),
            miss_running_mean_log: None,
            miss_diff_rls: OnlineRls::default(),
            ew_loss_miss_mean: default_miss_loss_prior(),
            ew_loss_miss_combined: default_miss_loss_prior(),
            miss_n: 0,
            ew_burst_nps: default_burst_ref(),
            ew_signed_hand_diff_ms: 0.0,
            hand_obs_n: 0,
            aci_raw_acc: AciState::default(),
            aci_centered_acc: AciState::default(),
            aci_mad: AciState::default(),
            aci_miss_log: AciState::default(),
            raw_ensemble: SpecialistEnsemble::default(),
            centered_ensemble: SpecialistEnsemble::default(),
            survival_ensemble: SpecialistEnsemble::default(),
            mad_ensemble: SpecialistEnsemble::default(),
            miss_ensemble: SpecialistEnsemble::default(),
            surv_precision: default_surv_precision(),
            surv_diff_precision: identity(),
            miss_precision: default_miss_precision(),
            frontier_display_shift: 0.0,
            mad_log_variance: default_mad_log_variance(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSkillModel {
    pub model_version: String,
    pub key_count: u8,
    pub n_plays: usize,
    #[serde(default)]
    pub n_total_eligible: usize,
    pub target_acc: f64,
    pub overall_frontier_nps: f64,
    pub overall_ceiling_nps: f64,
    /// Recency-weighted 65th percentile of `game_difficulty_at_rate` across cleared plays.
    #[serde(default)]
    pub typical_clear_diff: Option<f64>,
    /// Recency-weighted 90th percentile of `game_difficulty_at_rate` across cleared plays.
    #[serde(default)]
    pub ceiling_clear_diff: Option<f64>,
    /// Recency-weighted 65th percentile of effective NPS (`avg_nps * rate`) across cleared plays.
    #[serde(default)]
    pub typical_clear_nps: f64,
    pub skills: Vec<SkillState>,
    pub weakest_skill: Option<Skillset>,
    pub strongest_skill: Option<Skillset>,
    /// Spread (log units) between strongest and weakest `relative_strength`.
    pub skill_imbalance: f64,
    pub rust_days: f64,
    pub is_rusty: bool,
    /// Acute Banister-inspired within-sitting fatigue load at `now_ms`.
    #[serde(default)]
    pub current_fatigue_load: f64,
    pub stamina: StaminaCurve,
    pub spread_curve: SpreadCurve,
    pub hand_profile: HandLaneProfile,
    pub calibration: CalibrationReport,
    pub params: LearnedParams,
    pub built_at_ms: i64,
}

impl PlayerSkillModel {
    pub fn skill(&self, s: Skillset) -> &SkillState {
        &self.skills[s.index()]
    }

    /// Mean sigma over observed skillsets (INITIAL_SIGMA when nothing is observed).
    pub fn mean_observed_sigma(&self) -> f64 {
        let obs: Vec<f64> = self.skills.iter().filter(|s| s.n_obs > 0).map(|s| s.sigma).collect();
        if obs.is_empty() { INITIAL_SIGMA } else { stats::mean(&obs) }
    }
}

// ---------------------------------------------------------------------------------------------
// Proper scoring rules & maths helpers
// ---------------------------------------------------------------------------------------------

/// Standard normal PDF $\phi(z)$.
pub fn normal_pdf(z: f64) -> f64 {
    const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;
    if !z.is_finite() {
        return 0.0;
    }
    INV_SQRT_2PI * (-0.5 * z * z).exp()
}

/// Standard normal CDF (Abramowitz & Stegun 7.1.26, |err| < 1.5e-7).
pub fn normal_cdf(z: f64) -> f64 {
    if !z.is_finite() {
        return if z > 0.0 { 1.0 } else { 0.0 };
    }
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let erf = 1.0 - poly * (-x * x).exp();
    if z >= 0.0 { 0.5 * (1.0 + erf) } else { 0.5 * (1.0 - erf) }
}

pub fn sigmoid(x: f64) -> f64 {
    if !x.is_finite() {
        return if x.is_sign_positive() { 1.0 } else { 0.0 };
    }
    let c = x.clamp(-20.0, 20.0);
    1.0 / (1.0 + (-c).exp())
}

/// Strictly proper Winkler Interval Score at miscoverage `alpha` (e.g. `0.20` for 80% interval).
/// Rewards sharpness (`hi - lo`) and penalises misses by `(2/alpha) * miss_distance`. Lower is better.
pub fn winkler_score(lo: f64, hi: f64, actual: f64, alpha: f64) -> f64 {
    let width = (hi - lo).max(0.0);
    let pen = 2.0 / alpha.max(1e-6);
    let under = (lo - actual).max(0.0);
    let over = (actual - hi).max(0.0);
    width + pen * (under + over)
}

/// Strictly proper closed-form Gaussian Continuous Ranked Probability Score (CRPS). Lower is better.
pub fn gaussian_crps(mean: f64, sd: f64, actual: f64) -> f64 {
    const INV_SQRT_PI: f64 = 0.564_189_583_547_756_3;
    let s = sd.max(1e-4);
    let z = (actual - mean) / s;
    (s * (z * (2.0 * normal_cdf(z) - 1.0) + 2.0 * normal_pdf(z) - INV_SQRT_PI)).max(0.0)
}

/// Strictly proper binary log-loss (cross-entropy), clipped to prevent infinite penalties.
pub fn log_loss(p: f64, outcome: bool) -> f64 {
    let pc = p.clamp(0.005, 0.995);
    if outcome { -pc.ln() } else { -(1.0 - pc).ln() }
}

fn ew(prev: f64, x: f64, alpha: f64) -> f64 {
    prev + alpha * (x - prev)
}

fn huber(err: f64, delta: f64) -> f64 {
    if err.abs() <= delta { err } else { delta * err.signum() }
}

/// Distinguish cleared plays, genuine struggle fails, and ambiguous instant restarts / AFK quits.
pub fn classify_play_outcome(o: &PlayObservation) -> PlayOutcomeKind {
    if !o.ended_early {
        return PlayOutcomeKind::Cleared;
    }
    let judged = if o.total_judgements > 0 {
        o.total_judgements
    } else if o.judged_fraction > 0.0 {
        (o.judged_fraction * o.profile.note_count as f64).round() as usize
    } else {
        // When judgement count wasn't populated (e.g. synthetic test), infer from accuracy.
        if o.accuracy < 25.0 || o.accuracy >= 92.0 { 20 } else { 100 }
    };
    let miss_rate = if judged > 0 { o.miss_count as f64 / judged as f64 } else { 0.0 };
    // Hands-off / AFK start: very few notes judged with near-zero accuracy.
    if judged < 50 && o.accuracy < 25.0 {
        return PlayOutcomeKind::AmbiguousQuit;
    }
    // Voluntary instant restart: quit early while playing cleanly with almost no misses.
    if judged < 60 && o.accuracy >= 90.0 && o.miss_count <= 3 {
        return PlayOutcomeKind::AmbiguousQuit;
    }
    if judged >= 30 || o.accuracy < 88.0 || miss_rate >= 0.08 {
        PlayOutcomeKind::StruggleFail
    } else {
        PlayOutcomeKind::AmbiguousQuit
    }
}

/// Multidimensional dynamic skill boundary classification.
/// Considers accuracy margin, survival probability, AND hardest active skillset bottleneck.
pub fn classify_difficulty_zone(
    centered_acc: f64,
    target_acc: f64,
    p_clear: f64,
    max_skill_gap: f64,
) -> DifficultyZone {
    let u = (100.0 - target_acc).max(1.0);
    let gap = centered_acc - target_acc;
    if p_clear < 0.25 || (p_clear <= 0.50 && gap < -2.0 * u)
        || (max_skill_gap > 0.80 && p_clear < 0.45)
    {
        DifficultyZone::Overwhelming
    } else if p_clear < 0.50
        || gap < -0.75 * u
        || (max_skill_gap > 0.32 && (gap < 0.0 || p_clear < 0.72))
    {
        DifficultyZone::Breakthrough
    } else if p_clear < 0.74
        || gap < -0.18 * u
        || (max_skill_gap > 0.14 && (gap < 0.15 * u || p_clear < 0.85))
    {
        DifficultyZone::RazorsEdge
    } else if gap < 0.28 * u || p_clear < 0.88 {
        DifficultyZone::Reinforce
    } else {
        DifficultyZone::Comfort
    }
}

/// Legacy convenience helper for scalar accuracy-only zone mapping.
pub fn zone_for(predicted_acc: f64, target_acc: f64) -> DifficultyZone {
    if predicted_acc - target_acc < -2.0 * (100.0 - target_acc).max(1.0) {
        return DifficultyZone::Overwhelming;
    }
    classify_difficulty_zone(predicted_acc, target_acc, 0.95, -0.1)
}

fn mechanical_accuracy(o: &PlayObservation) -> f64 {
    o.centered_accuracy.filter(|v| v.is_finite()).unwrap_or(o.accuracy).clamp(0.0, 100.0)
}

fn days_between(later: i64, earlier: i64) -> f64 {
    later.saturating_sub(earlier).max(0) as f64 / DAY_MS
}

fn recency_weight(at_ms: i64, ref_ms: i64) -> f64 {
    (-days_between(ref_ms, at_ms) / RECENCY_DAYS).exp()
}

fn decay_fatigue(prev_load: f64, prev_ms: Option<i64>, cur_ms: i64) -> f64 {
    let Some(t0) = prev_ms else { return 0.0 };
    let dt = cur_ms.saturating_sub(t0);
    if dt <= 0 {
        return prev_load;
    }
    if dt > SITTING_GAP_MS {
        return 0.0;
    }
    prev_load * (-(dt as f64) / FATIGUE_TAU_MS).exp()
}

fn chart_strain_feature(profile: &ChartProfile, rate: f64, critical_nps: f64) -> f64 {
    (skiba_peak_deficit(profile, rate, critical_nps) / 60.0).clamp(0.0, 3.0)
}

fn hand_overload_feature(profile: &ChartProfile, signed_hand_diff_ms: f64) -> f64 {
    // signed_hand_diff_ms > 0 => left hand is looser (higher MAD).
    // If left_hand_load > 0.5, the weaker hand is overloaded => positive overload.
    let load_imb = profile.left_hand_load - profile.right_hand_load;
    ((signed_hand_diff_ms * load_imb) / 4.0).clamp(-3.0, 3.0)
}

#[derive(Default)]
struct AdaptiveTarget {
    weighted_acc: f64,
    weight: f64,
    latest_ms: Option<i64>,
}

impl AdaptiveTarget {
    fn observe(&mut self, o: &PlayObservation) {
        let acc = mechanical_accuracy(o);
        if o.ended_early || !o.accuracy.is_finite() || acc < 60.0 {
            return;
        }
        let at = o.played_at_ms;
        let latest = self.latest_ms.unwrap_or(at);
        let ref_ms = latest.max(at);
        let prior_weight = (-days_between(ref_ms, latest) / RECENCY_DAYS).exp2();
        let play_weight = (-days_between(ref_ms, at) / RECENCY_DAYS).exp2();
        self.weighted_acc = self.weighted_acc * prior_weight + play_weight * acc;
        self.weight = self.weight * prior_weight + play_weight;
        self.latest_ms = Some(ref_ms);
    }

    fn target(&self) -> f64 {
        if self.weight == 0.0 {
            return DEFAULT_TARGET;
        }
        let acc = self.weighted_acc / self.weight;
        if acc <= 84.0 {
            88.0
        } else if acc <= 92.0 {
            88.0 + (acc - 84.0) * 0.75
        } else if acc <= 97.0 {
            94.0 + (acc - 92.0) * 0.6
        } else {
            97.0 + (acc - 97.0) * 0.5
        }
    }
}

/// Target from completed plays' mechanical accuracy, with a 30-day half-life.
pub fn adaptive_target(observations: &[PlayObservation]) -> f64 {
    let mut history = AdaptiveTarget::default();
    for o in observations {
        history.observe(o);
    }
    history.target()
}

// ---------------------------------------------------------------------------------------------
// Predictors (all 5 metrics + section deterioration)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct SkillComponent {
    acc: f64,
    gap: f64,
    max_gap: f64,
    max_gap_sigma: f64,
    sigma: f64,
    dominant: Skillset,
    eff_nps: f64,
    dominant_obs: usize,
}

fn active_skills(profile: &ChartProfile) -> Vec<(Skillset, f64)> {
    let v: Vec<(Skillset, f64)> = ALL_SKILLSETS
        .iter()
        .map(|&s| (s, profile.skill_share[s.index()]))
        .filter(|&(_, sh)| sh.is_finite() && sh >= MIN_ACTIVE_SHARE)
        .collect();
    if v.is_empty() { vec![(profile.primary_skill, 1.0)] } else { v }
}

fn skill_prior(skills: &[SkillState], params: &LearnedParams, s: Skillset) -> Option<(f64, f64, usize)> {
    let st = &skills[s.index()];
    if st.n_obs > 0 {
        Some((st.mu, st.sigma, st.n_obs))
    } else {
        params.overall_mu.map(|m| (m - 0.05, st.sigma.max(0.45), 0))
    }
}

fn predict_skill(
    skills: &[SkillState],
    params: &LearnedParams,
    target: f64,
    profile: &ChartProfile,
    rate: f64,
    fatigue_load: f64,
    strain: f64,
) -> Option<SkillComponent> {
    params.overall_mu?;
    let (mut wsum, mut gsum, mut ssum) = (0.0, 0.0, 0.0);
    let mut best = (f64::NEG_INFINITY, profile.primary_skill, 0.0, 0usize);
    let mut bottleneck = (false, f64::NEG_INFINITY, 0.0);
    for (s, share) in active_skills(profile) {
        let (mu, sigma, n_obs) = skill_prior(skills, params, s)?;
        let d = effective_skill_density(profile, s, rate, params.rate_exponent);
        let gap = d - mu + params.frontier_display_shift;
        let candidate = (share >= 0.12, gap);
        if candidate > (bottleneck.0, bottleneck.1) {
            bottleneck = (candidate.0, gap, sigma);
        }
        // The hardest active skillset dominates: a chart is as hard as its worst section.
        let w = share.sqrt() * (1.5 * gap.clamp(-1.5, 1.5)).exp();
        wsum += w;
        gsum += w * gap;
        ssum += w * sigma;
        if w > best.0 {
            best = (w, s, d, n_obs);
        }
    }
    if wsum <= 0.0 {
        return None;
    }
    let gap = gsum / wsum;
    let strain = strain - params.stamina_strain_center;
    let hand_ov = if params.hand_obs_n >= 5 {
        hand_overload_feature(profile, params.ew_signed_hand_diff_ms)
    } else {
        0.0
    };
    let reference_target = target + params.frontier_display_shift * params.acc_slope;
    let acc = reference_target - params.acc_slope * gap
        - params.transition_coef * (profile.transition_complexity - params.transition_center)
        - params.stamina_strain_coef * strain
        - params.hand_acc_coef * hand_ov
        - params.fatigue_acc_coef * fatigue_load
        + params.bias_correction_pp;
    Some(SkillComponent {
        acc: acc.clamp(0.0, 99.8),
        gap,
        max_gap: bottleneck.1,
        max_gap_sigma: bottleneck.2,
        sigma: ssum / wsum,
        dominant: best.1,
        eff_nps: best.2.exp(),
        dominant_obs: best.3,
    })
}

fn predict_diff(params: &LearnedParams, gd: Option<f64>) -> Option<f64> {
    let g = gd?;
    if params.diff_n < 5 || !g.is_finite() || g <= 0.0 {
        return None;
    }
    Some((params.diff_reg_intercept + params.diff_reg_slope * g.ln()).clamp(0.0, 100.0))
}

fn predict_bias_ms(params: &LearnedParams, profile: &ChartProfile, rate: f64) -> f64 {
    if params.bias_n == 0 {
        return 0.0;
    }
    let nps = profile.avg_nps * rate;
    (params.bias_intercept_ms + params.bias_density_slope * (nps - params.bias_nps_center)).clamp(-80.0, 80.0)
}

fn predicted_offset_penalty_pp(params: &LearnedParams, profile: &ChartProfile, rate: f64) -> f64 {
    let base = params.ew_offset_penalty_pp.max(0.0);
    if base <= 0.05 || params.bias_n < 5 || params.ew_abs_bias_ms < 5.0 {
        return base;
    }
    let pred_bias = predict_bias_ms(params, profile, rate).abs();
    let ratio = (pred_bias / params.ew_abs_bias_ms.max(5.0)).clamp(0.55, 1.75);
    (base * ratio).clamp(0.0, 25.0)
}

fn survival_features(
    params: &LearnedParams,
    skill: Option<SkillComponent>,
    profile: &ChartProfile,
    rate: f64,
    fatigue_load: f64,
    strain: f64,
) -> [f64; 5] {
    let gap = skill.map(|s| s.max_gap.clamp(-1.5, 2.5)).unwrap_or(0.0);
    let peak_ref = params.ew_burst_nps.max(4.0);
    let peak_ov = ((profile.peak_nps * rate - peak_ref) / peak_ref).clamp(-1.0, 2.5);
    [1.0, gap, peak_ov, strain, fatigue_load.clamp(0.0, 3.0)]
}

fn difficulty_features(gd: Option<f64>) -> Option<[f64; 2]> {
    gd.filter(|g| g.is_finite() && *g > 0.0).map(|g| [1.0, g.ln()])
}

fn predict_survival(
    params: &LearnedParams,
    skill: Option<SkillComponent>,
    features: &[f64; 5],
    difficulty: Option<[f64; 2]>,
) -> [Option<f64>; 3] {
    [
        skill.map(|s| {
            let gap_variance = (params.surv_w[1] * s.max_gap_sigma).powi(2);
            moderated_logistic(&params.surv_w, &params.surv_precision, features, gap_variance)
        }),
        difficulty.filter(|_| params.surv_diff_n >= 5)
            .map(|x| moderated_logistic(&params.surv_diff_w, &params.surv_diff_precision, &x, 0.0)),
        Some(params.surv_base_rate.clamp(0.05, 0.95)),
    ]
}

fn mad_features(
    params: &LearnedParams,
    skill: Option<SkillComponent>,
    profile: &ChartProfile,
    rate: f64,
    fatigue_load: f64,
) -> [f64; 6] {
    let ln_nps = (profile.avg_nps * rate).max(0.5).ln() - params.mad_ln_nps_center;
    let gap = skill.map(|s| s.gap.clamp(-1.5, 2.0)).unwrap_or(0.0);
    let tech = (profile.transition_complexity - params.transition_center).clamp(-2.0, 4.0);
    let hand_ov = if params.hand_obs_n >= 5 {
        hand_overload_feature(profile, params.ew_signed_hand_diff_ms)
    } else {
        0.0
    };
    [1.0, ln_nps.clamp(-2.0, 2.0), gap, tech, fatigue_load.clamp(0.0, 3.0), hand_ov]
}

fn miss_features(skill: Option<SkillComponent>, strain: f64, fatigue_load: f64) -> [f64; 5] {
    let gap = skill.map(|s| s.gap.clamp(-1.5, 2.0)).unwrap_or(0.0);
    let max_gap = skill.map(|s| s.max_gap.clamp(-1.5, 2.5)).unwrap_or(0.0);
    [1.0, gap, max_gap, strain, fatigue_load.clamp(0.0, 3.0)]
}

fn log_rate_to_misses(log_rate: f64, exposure: usize) -> f64 {
    (log_rate.exp() - MISS_RATE_EPS).clamp(0.0, 1.0) * exposure as f64
}

fn miss_log(count: f64, exposure: usize) -> f64 {
    (count / exposure.max(1) as f64 + MISS_RATE_EPS).ln()
}

struct MetricForecast {
    point: f64,
    experts: [Option<f64>; 3],
    location: f64,
    scale: f64,
    distribution: EmpiricalForecast,
}

impl MetricForecast {
    fn new(
        point: f64, experts: [Option<f64>; 3], location: f64, scale: f64,
        aci: &AciState, native: impl Fn(f64) -> f64,
    ) -> Self {
        Self { point, experts, location, scale, distribution: aci.distribution(location, scale, native) }
    }

    fn covers(&self, actual: f64) -> bool {
        let (lo, hi) = self.distribution.interval;
        (lo..=hi).contains(&actual)
    }

    fn calibrate(&self, aci: &mut AciState, actual: f64, transformed: f64) {
        aci.update(transformed - self.location, self.scale, self.covers(actual));
    }
}

struct Forecast {
    skill: Option<SkillComponent>,
    survival_features: [f64; 5],
    difficulty_features: Option<[f64; 2]>,
    survival_experts: [Option<f64>; 3],
    p_clear: f64,
    p_target: f64,
    target_gap: f64,
    zone: DifficultyZone,
    raw: MetricForecast,
    centered: MetricForecast,
    mad: MetricForecast,
    mad_features: [f64; 6],
    misses: MetricForecast,
    miss_features: [f64; 5],
}

/// Produce forecast-time features, expert predictions and predictive distributions from a frozen state.
fn forecast_chart(
    skills: &[SkillState], params: &LearnedParams, fitted_target: f64, target: f64,
    profile: &ChartProfile, rate: f64, gd: Option<f64>, fatigue: f64,
) -> Forecast {
    let strain = chart_strain_feature(profile, rate, params.ew_burst_nps);
    let skill = predict_skill(skills, params, fitted_target, profile, rate, fatigue, strain);
    let difficulty_features = difficulty_features(gd);
    let survival_features = survival_features(params, skill, profile, rate, fatigue, strain);
    let survival_experts = predict_survival(params, skill, &survival_features, difficulty_features);
    let p_clear = params.survival_ensemble.forecast(survival_experts).unwrap().clamp(0.02, 0.98);

    let offset = predicted_offset_penalty_pp(params, profile, rate);
    let diff = predict_diff(params, gd);
    let raw_experts = [
        skill.map(|s| (s.acc - offset).clamp(0.0, 100.0)),
        diff,
        params.running_mean_acc,
    ];
    let raw_point = params.raw_ensemble.forecast(raw_experts).unwrap_or((target - 2.0).max(0.0));
    let raw_weights = params.raw_ensemble.active_weights(raw_experts.map(|v| v.is_some()));
    let frontier_sd = skill.map_or(0.0, |s| params.acc_slope * s.sigma);
    let raw_scale = if raw_experts.iter().any(Option::is_some) {
        (params.residual_sd_pp.powi(2) + 0.3 * raw_weights[0] * frontier_sd.powi(2)).sqrt().max(0.5)
    } else { 8.0 };
    let raw = MetricForecast::new(raw_point, raw_experts, raw_point, raw_scale, &params.aci_raw_acc, |x| x.clamp(0.0, 100.0));

    let centered_experts = [
        skill.map(|s| s.acc),
        diff.map(|d| (d + offset).clamp(0.0, 100.0)),
        params.running_mean_centered_acc,
    ];
    let centered_point = params.centered_ensemble.forecast(centered_experts).unwrap_or(raw.point + offset)
        .max(raw.point).clamp(0.0, 100.0);
    let centered_scale = if centered_experts.iter().any(Option::is_some) {
        (params.centered_residual_sd_pp.powi(2) + 0.25 * frontier_sd.powi(2)).sqrt().max(0.5)
    } else { raw_scale };
    let centered = MetricForecast::new(centered_point, centered_experts, centered_point, centered_scale,
        &params.aci_centered_acc, |x| x.clamp(0.0, 100.0));
    let p_target = centered.distribution.probability_at_least(target);
    // Zones compare against the requested accuracy frontier. Survival and miss
    // heads keep the original fitted coordinates regardless of the target.
    let reference_target = fitted_target + params.frontier_display_shift * params.acc_slope;
    let target_gap = skill.map_or(0.0, |s| s.max_gap - (reference_target - target) / params.acc_slope);
    let zone = classify_difficulty_zone(centered.point, target, p_clear, target_gap);

    let mad_features = mad_features(params, skill, profile, rate, fatigue);
    let mad_experts = [
        (params.mad_n >= 3).then(|| dot(&params.mad_w, &mad_features).exp().clamp(4.0, 90.0)),
        difficulty_features.and_then(|x| params.mad_diff_rls.predict(x[1])).map(|v| v.exp().clamp(4.0, 90.0)),
        params.mad_running_mean,
    ];
    let mad_point = params.mad_ensemble.forecast(mad_experts).unwrap_or(22.0);
    let mad_scale = params.mad_log_variance.sqrt().clamp(0.04, 0.9);
    let mad = MetricForecast::new(mad_point, mad_experts, mad_point.ln_1p(), mad_scale, &params.aci_mad,
        |x| x.exp_m1().max(0.0));

    let miss_features = miss_features(skill, strain, fatigue);
    let exposure = profile.effective_judgement_count();
    let miss_experts = [
        (params.miss_n >= 3).then(|| exposure as f64 * sigmoid(dot(&params.miss_w, &miss_features))),
        difficulty_features.and_then(|x| params.miss_diff_rls.predict(x[1]))
            .map(|l| log_rate_to_misses(l.clamp(-6.5, -0.3), exposure)),
        params.miss_running_mean_log.map(|l| log_rate_to_misses(l, exposure)),
    ];
    let miss_point = params.miss_ensemble.forecast(miss_experts)
        .unwrap_or_else(|| log_rate_to_misses(-4.5, exposure));
    let miss_scale = params.ew_loss_miss_combined.sqrt().clamp(0.25, 2.2);
    let mut misses = MetricForecast::new(miss_point, miss_experts, miss_log(miss_point, exposure), miss_scale,
        &params.aci_miss_log, |x| log_rate_to_misses(x, exposure).round());
    // The native median minimizes absolute count error. Residuals keep the fitted log-rate location.
    misses.point = EmpiricalForecast::quantile(&misses.distribution.atoms, 0.5);

    Forecast { skill, survival_features, difficulty_features, survival_experts, p_clear, p_target, target_gap, zone,
        raw, centered, mad, mad_features, misses, miss_features }
}

fn confidence_assessment(
    model: &PlayerSkillModel,
    skill: Option<SkillComponent>,
    profile: &ChartProfile,
) -> (EvidenceLevel, f64, String) {
    let n_eval = model.calibration.n_evaluated;
    let dom = skill.map(|s| s.dominant).unwrap_or(profile.primary_skill);
    let st = model.skill(dom);
    if n_eval < 5 || st.n_obs < 2 {
        return (
            EvidenceLevel::InsufficientEvidence,
            0.25,
            format!("Limited history on {} ({} plays); treat forecast as preliminary.", dom.label(), st.n_obs),
        );
    }
    let sigma_term = (1.0 - (st.sigma / MAX_SIGMA).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let n_term = (st.n_obs as f64 / 15.0).min(1.0);
    let cal_term = match model.calibration.status {
        CalibrationStatus::Calibrated => 1.0,
        CalibrationStatus::Learning => 0.7,
        CalibrationStatus::Uncertain => 0.45,
        CalibrationStatus::InsufficientData => 0.25,
    };
    let rust_pen = if model.is_rusty { 0.85 } else { 1.0 };
    let score = (0.4 * sigma_term + 0.3 * n_term + 0.3 * cal_term) * rust_pen;
    let (level, note) = if score >= 0.68 && st.n_obs >= 5 && model.calibration.status == CalibrationStatus::Calibrated {
        (
            EvidenceLevel::SupportedObservation,
            format!(
                "Well-supported on {} ({} plays, out-of-sample MAE {:.1} pp).",
                dom.label(),
                st.n_obs,
                model.calibration.mae_pp
            ),
        )
    } else if score >= 0.40 && st.n_obs >= 3 {
        (
            EvidenceLevel::TestableHypothesis,
            format!(
                "Moderate confidence on {} ({} plays, frontier uncertainty ±{:.0}%).",
                dom.label(),
                st.n_obs,
                (st.width.exp() - 1.0) * 100.0
            ),
        )
    } else {
        (
            EvidenceLevel::InsufficientEvidence,
            format!("Sparse evidence on {} ({} plays); wider intervals applied.", dom.label(), st.n_obs),
        )
    };
    (level, score.clamp(0.0, 1.0), note)
}

fn predict_sections_and_hypotheses(
    model: &PlayerSkillModel,
    profile: &ChartProfile,
    rate: f64,
    whole_raw_acc: f64,
    whole_centered_acc: f64,
    whole_mad_ms: f64,
    whole_misses: f64,
    whole_bias_ms: f64,
    skill: Option<SkillComponent>,
) -> (Vec<SectionPrediction>, Vec<PredictedSectionRisk>, Vec<DeteriorationHypothesis>) {
    let p = &model.params;
    let mut raw_secs: Vec<SectionPrediction> = Vec::with_capacity(profile.sections.len());
    let mut total_notes = 0usize;
    let mut sum_raw_num = 0.0;
    let mut sum_cen_num = 0.0;
    let mut sum_miss_w = 0.0;
    let mut sec_miss_weights: Vec<f64> = Vec::with_capacity(profile.sections.len());

    let avg_nps_at_rate = (profile.avg_nps * rate).max(0.5);
    for s in &profile.sections {
        if s.note_count == 0 {
            continue;
        }
        let sec_nps = s.nps * rate;
        let sec_peak = s.peak_2s_nps * rate;
        let density_ratio = (sec_nps / avg_nps_at_rate).clamp(0.25, 2.5);
        let density_gap = density_ratio.ln();
        // Cumulative stamina load penalises late sustained sections without recovery.
        let strain_drop = (0.85 * p.stamina_strain_coef.max(0.25) + 0.55) * s.cumulative_strain;
        let recovery_relief = (s.recovery_before_s / 10.0).min(1.0) * 1.2;
        let tech_drop = p.transition_coef * (s.transition_density * 2.0 - 0.6).max(0.0);
        let hand_drop = if p.hand_obs_n >= 5 {
            let imb = s.left_hand_load - s.right_hand_load;
            ((p.ew_signed_hand_diff_ms * imb) / 4.0 * p.hand_acc_coef.max(0.1)).max(0.0)
        } else {
            0.0
        };
        let mut local_gap = density_gap;
        if let Some((mu, _, _)) = skill_prior(&model.skills, p, s.primary_skill) {
            let d = (sec_nps.max(0.25)).ln();
            local_gap = 0.55 * density_gap + 0.45 * (d - mu + p.frontier_display_shift);
        }
        let cen_acc = (whole_centered_acc - p.acc_slope * 0.55 * local_gap - strain_drop - tech_drop - hand_drop + recovery_relief)
            .clamp(35.0, 99.8);
        let sec_bias = if p.bias_n >= 5 {
            (p.bias_intercept_ms + p.bias_density_slope * (sec_nps - p.bias_nps_center)).abs()
        } else {
            whole_bias_ms.abs()
        };
        let bias_ratio = if whole_bias_ms.abs() >= 5.0 {
            (sec_bias / whole_bias_ms.abs()).clamp(0.5, 1.8)
        } else {
            1.0
        };
        let offset_pen = (whole_centered_acc - whole_raw_acc).max(0.0) * bias_ratio;
        let raw_acc = (cen_acc - offset_pen).clamp(25.0, cen_acc);
        let sec_mad = (whole_mad_ms * density_ratio.powf(0.32) * (1.0 + 0.08 * s.cumulative_strain)).clamp(4.0, 95.0);

        let mw = (s.effective_judgement_count() as f64)
            * ((1.0 + (sec_peak / avg_nps_at_rate - 1.0).max(0.0)) * (1.0 + 0.45 * s.cumulative_strain) * (1.0 + local_gap.max(0.0) * 1.4))
                .max(0.1);
        sec_miss_weights.push(mw);
        sum_miss_w += mw;
        total_notes += s.note_count;
        sum_raw_num += raw_acc * s.note_count as f64;
        sum_cen_num += cen_acc * s.note_count as f64;

        raw_secs.push(SectionPrediction {
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            nps: sec_nps,
            peak_2s_nps: sec_peak,
            primary_skill: s.primary_skill,
            predicted_raw_acc: raw_acc,
            predicted_centered_acc: cen_acc,
            predicted_mad_ms: sec_mad,
            predicted_misses: 0.0,
            cumulative_strain: s.cumulative_strain,
            risk_score: 0.0,
        });
    }

    // Re-center section accuracies and distribute misses coherently with whole-chart totals.
    if total_notes > 0 && !raw_secs.is_empty() {
        let raw_shift = whole_raw_acc - (sum_raw_num / total_notes as f64);
        let cen_shift = whole_centered_acc - (sum_cen_num / total_notes as f64);
        for (i, sec) in raw_secs.iter_mut().enumerate() {
            sec.predicted_centered_acc = (sec.predicted_centered_acc + cen_shift).clamp(20.0, 99.8);
            sec.predicted_raw_acc = (sec.predicted_raw_acc + raw_shift).clamp(15.0, sec.predicted_centered_acc);
            sec.predicted_misses = if sum_miss_w > 0.0 {
                whole_misses * (sec_miss_weights[i] / sum_miss_w)
            } else {
                0.0
            };
            sec.risk_score = ((100.0 - sec.predicted_raw_acc) * 0.45
                + sec.predicted_misses * 3.0
                + sec.cumulative_strain * 3.5
                + (sec.predicted_mad_ms - whole_mad_ms).max(0.0) * 0.6)
                .max(0.0);
        }
    }

    let mut ranked: Vec<&SectionPrediction> = raw_secs.iter().collect();
    ranked.sort_by(|a, b| b.risk_score.total_cmp(&a.risk_score));
    let struggle_sections: Vec<PredictedSectionRisk> = ranked
        .into_iter()
        .take(3)
        .map(|s| {
            let mut causes = Vec::new();
            if s.nps >= avg_nps_at_rate * 1.12 {
                causes.push(format!("density spike ({:.1} NPS)", s.nps));
            }
            if s.cumulative_strain >= 1.8 {
                causes.push("cumulative sustained pressure".to_string());
            }
            if causes.is_empty() {
                causes.push(format!("sustained {} load", s.primary_skill.label().to_lowercase()));
            }
            PredictedSectionRisk {
                start_ms: s.start_ms,
                end_ms: s.end_ms,
                nps: s.nps,
                primary_skill: s.primary_skill,
                predicted_raw_acc: s.predicted_raw_acc,
                predicted_mad_ms: s.predicted_mad_ms,
                predicted_misses: s.predicted_misses,
                risk_score: s.risk_score,
                reason: format!("Likely pressure point from {}.", causes.join(" + ")),
            }
        })
        .collect();

    // Generate concise, falsifiable deterioration hypotheses.
    let mut hyps = Vec::new();
    if profile.max_sustained_run_s / rate.max(0.5) >= 28.0 && profile.recovery_ratio < 0.15 {
        let supported = model.stamina.n_plays >= 5 && model.stamina.comfortable_length_s < profile.length_s() / rate.max(0.5);
        hyps.push(DeteriorationHypothesis {
            key: "sustained_no_recovery".into(),
            title: "Sustained pressure with limited recovery".into(),
            detail: format!(
                "{:.0}s continuous dense run with only {:.0}% low-density recovery — timing spread and misses are expected to climb in the second half.",
                profile.max_sustained_run_s / rate.max(0.5),
                profile.recovery_ratio * 100.0
            ),
            evidence_level: if supported {
                EvidenceLevel::SupportedObservation
            } else {
                EvidenceLevel::TestableHypothesis
            },
        });
    }
    if whole_centered_acc - whole_raw_acc >= 3.0 {
        let rushing = p.bias_density_slope <= -1.2 && p.bias_n >= 8;
        hyps.push(DeteriorationHypothesis {
            key: if rushing { "density_rushing_bias" } else { "timing_offset_penalty" }.into(),
            title: if rushing {
                "Density-driven early rushing".into()
            } else {
                "Systematic timing bias cost".into()
            },
            detail: format!(
                "Expected timing bias around {:+.0} ms costs roughly {:.1} pp between centred ({:.1}%) and raw ({:.1}%) accuracy.",
                whole_bias_ms,
                whole_centered_acc - whole_raw_acc,
                whole_centered_acc,
                whole_raw_acc
            ),
            evidence_level: if p.bias_n >= 8 {
                EvidenceLevel::SupportedObservation
            } else {
                EvidenceLevel::TestableHypothesis
            },
        });
    }
    if let Some(sk) = skill
        && sk.max_gap > 0.08
    {
        hyps.push(DeteriorationHypothesis {
            key: format!("skill_bottleneck:{}", sk.dominant.key()),
            title: format!("{} demand sits above your current frontier", sk.dominant.label()),
            detail: format!(
                "Effective {} density ({:.1} NPS) exceeds your current frontier ({:.1} NPS).",
                sk.dominant.label().to_lowercase(),
                sk.eff_nps,
                model.skill(sk.dominant).frontier_nps
            ),
            evidence_level: if sk.dominant_obs >= 5 {
                EvidenceLevel::SupportedObservation
            } else {
                EvidenceLevel::TestableHypothesis
            },
        });
    }
    if let (Some(wh), Some(gap_ms)) = (&model.hand_profile.weaker_hand, model.hand_profile.hand_gap_ms) {
        let weak_load = if wh == "left" { profile.left_hand_load } else { profile.right_hand_load };
        if gap_ms >= 2.0 && weak_load >= 0.54 {
            hyps.push(DeteriorationHypothesis {
                key: format!("hand_asymmetry:{wh}"),
                title: format!("Heavier load on your looser {wh} hand"),
                detail: format!(
                    "Chart places {:.0}% of weighted load on your {wh} hand (historically +{:.1} ms wider spread).",
                    weak_load * 100.0,
                    gap_ms
                ),
                evidence_level: EvidenceLevel::TestableHypothesis,
            });
        }
    }
    if profile.difficulty_front_back_ratio >= 1.25 {
        hyps.push(DeteriorationHypothesis {
            key: "back_loaded_climax".into(),
            title: "Back-loaded difficulty curve".into(),
            detail: format!(
                "Final third is {:.0}% denser than the opening third, amplifying late-chart fatigue.",
                (profile.difficulty_front_back_ratio - 1.0) * 100.0
            ),
            evidence_level: EvidenceLevel::TestableHypothesis,
        });
    }

    (raw_secs, struggle_sections, hyps)
}

/// Predict all 5 metrics + struggle sections on `profile` at `rate` with no extra mods/fatigue.
pub fn predict_chart(
    model: &PlayerSkillModel,
    profile: &ChartProfile,
    rate: f64,
    game_difficulty_at_rate: Option<f64>,
) -> ChartPrediction {
    predict_chart_full(
        model,
        profile,
        rate,
        0,
        game_difficulty_at_rate,
        model.target_acc,
        model.current_fatigue_load,
    )
}

/// As [`predict_chart`] but with zones/`p_target` judged against an explicit target.
pub fn predict_chart_with_target(
    model: &PlayerSkillModel,
    profile: &ChartProfile,
    rate: f64,
    game_difficulty_at_rate: Option<f64>,
    target_acc: f64,
) -> ChartPrediction {
    predict_chart_full(
        model,
        profile,
        rate,
        0,
        game_difficulty_at_rate,
        target_acc,
        model.current_fatigue_load,
    )
}

/// Full modifier- and fatigue-aware 5-metric chart prediction. Pure and deterministic.
pub fn predict_chart_full(
    model: &PlayerSkillModel,
    profile: &ChartProfile,
    rate: f64,
    mods: i64,
    game_difficulty_at_rate: Option<f64>,
    target_acc: f64,
    fatigue_load: f64,
) -> ChartPrediction {
    let eff_profile = profile_for_mods(profile, mods);
    let p = &model.params;
    let forecast = forecast_chart(&model.skills, p, model.target_acc, target_acc,
        &eff_profile, rate, game_difficulty_at_rate, fatigue_load);
    let skill = forecast.skill;
    let dominant = skill.map(|s| s.dominant).unwrap_or(eff_profile.primary_skill);
    let eff_nps = skill
        .map(|s| s.eff_nps)
        .unwrap_or_else(|| effective_skill_density(&eff_profile, eff_profile.primary_skill, rate, p.rate_exponent).exp());
    let pred_bias_ms = predict_bias_ms(p, &eff_profile, rate);
    let (confidence_level, confidence_score, confidence_note) = confidence_assessment(model, skill, &eff_profile);
    let (section_predictions, struggle_sections, deterioration_hypotheses) = predict_sections_and_hypotheses(
        model,
        &eff_profile,
        rate,
        forecast.raw.point,
        forecast.centered.point,
        forecast.mad.point,
        forecast.misses.point,
        pred_bias_ms,
        skill,
    );

    let archetype = match eff_profile.secondary_skill {
        Some(sec) => format!("{} / {}", eff_profile.primary_skill.label(), sec.label()),
        None => eff_profile.primary_skill.label().to_string(),
    };

    let exposure = eff_profile.effective_judgement_count();
    ChartPrediction {
        p_clear: forecast.p_clear,
        predicted_acc: forecast.raw.point,
        centered_predicted_acc: forecast.centered.point,
        interval_lo: forecast.raw.distribution.interval.0,
        interval_hi: forecast.raw.distribution.interval.1,
        centered_interval_lo: forecast.centered.distribution.interval.0,
        centered_interval_hi: forecast.centered.distribution.interval.1,
        predicted_misses: forecast.misses.point,
        misses_lo: forecast.misses.distribution.interval.0,
        misses_hi: forecast.misses.distribution.interval.1,
        predicted_miss_rate: forecast.misses.point / exposure.max(1) as f64,
        predicted_mad_ms: forecast.mad.point,
        mad_lo: forecast.mad.distribution.interval.0,
        mad_hi: forecast.mad.distribution.interval.1,
        predicted_bias_ms: pred_bias_ms,
        p_target: forecast.p_target,
        zone: forecast.zone,
        dominant_skill: dominant,
        effective_nps: eff_nps,
        uncertainty_pp: forecast.raw.scale,
        max_skill_gap: forecast.target_gap,
        confidence_level,
        confidence_score,
        confidence_note,
        archetype,
        struggle_sections,
        section_predictions,
        deterioration_hypotheses,
    }
}

// ---------------------------------------------------------------------------------------------
// Walk-forward build (prequential, zero leakage)
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct MetricAudit {
    n: usize,
    abs: f64,
    signed: f64,
    below: usize,
    above: usize,
    winkler: f64,
    crps: f64,
    base_mean_abs: f64,
    base_mean_winkler: f64,
    base_diff_abs: f64,
    paired_naive_diffs: Vec<f64>,
    paired_diff_diffs: Vec<f64>,
}

impl MetricAudit {
    fn observe(&mut self, forecast: &MetricForecast, actual: f64, naive_interval: Option<(f64, f64)>) {
        let error = actual - forecast.point;
        let (lo, hi) = forecast.distribution.interval;
        self.n += 1;
        self.abs += error.abs();
        self.signed += error;
        self.below += usize::from(actual < lo);
        self.above += usize::from(actual > hi);
        self.winkler += winkler_score(lo, hi, actual, TARGET_ALPHA);
        self.crps += forecast.distribution.crps(actual);
        if let (Some(naive), Some((base_lo, base_hi))) = (forecast.experts[2], naive_interval) {
            let baseline_error = (actual - naive).abs();
            self.base_mean_abs += baseline_error;
            self.base_mean_winkler += winkler_score(base_lo, base_hi, actual, TARGET_ALPHA);
            self.paired_naive_diffs.push(baseline_error - error.abs());
        }
        if let Some(diff) = forecast.experts[1] {
            let baseline_error = (actual - diff).abs();
            self.base_diff_abs += baseline_error;
            self.paired_diff_diffs.push(baseline_error - error.abs());
        }
    }
}

fn gaussian_interval(point: Option<f64>, sd: f64, lower: f64, upper: f64) -> Option<(f64, f64)> {
    point.map(|mean| ((mean - Z80 * sd).max(lower), (mean + Z80 * sd).min(upper)))
}

#[derive(Default)]
struct Audit {
    raw: MetricAudit,
    sq: f64,
    brier: f64,
    target_n: usize,
    skill_abs: f64,
    skill_n: usize,
    survival: Vec<(f64, bool)>,
    surv_brier: f64,
    surv_logloss: f64,
    surv_base_brier: f64,
    surv_diff_brier: f64,
    surv_paired_base_diffs: Vec<f64>,
    surv_paired_diff_diffs: Vec<f64>,
    centered: MetricAudit,
    mad: MetricAudit,
    misses: MetricAudit,
}

fn age_frontiers(skills: &mut [SkillState], days: f64) {
    for skill in skills.iter_mut().filter(|s| s.n_obs > 0) {
        skill.sigma = (skill.sigma.powi(2) + Q_PER_DAY * days).sqrt().min(MAX_SIGMA);
    }
}

fn audit_point(
    o: &PlayObservation, profile: &ChartProfile, forecast: &Forecast, outcome: PlayOutcomeKind,
    is_unfamiliar: bool, fatigue_load: f64, target: f64, score_mad: bool, score_misses: bool,
) -> PredictionAuditPoint {
    let survived = outcome == PlayOutcomeKind::Cleared;
    let actual_acc = o.accuracy.clamp(0.0, 100.0);
    let actual_centered_acc = o.centered_accuracy.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));
    let centered_in_80 = actual_centered_acc.filter(|_| survived).map(|v| forecast.centered.covers(v));
    let (interval_lo, interval_hi) = forecast.raw.distribution.interval;
    PredictionAuditPoint {
        play_id: o.play_id,
        chart_hash: o.chart_hash.clone(),
        chart_label: o.chart_label.clone(),
        played_at_ms: o.played_at_ms,
        is_unfamiliar,
        outcome,
        p_clear: forecast.p_clear,
        survived,
        predicted_acc: forecast.raw.point,
        actual_acc,
        error_pp: actual_acc - forecast.raw.point,
        interval_lo,
        interval_hi,
        in_80_interval: survived && forecast.raw.covers(actual_acc),
        winkler_80: if survived { winkler_score(interval_lo, interval_hi, actual_acc, TARGET_ALPHA) } else { 0.0 },
        crps: if survived { forecast.raw.distribution.crps(actual_acc) } else { 0.0 },
        centered_predicted_acc: forecast.centered.point,
        actual_centered_acc,
        centered_in_80,
        predicted_misses: forecast.misses.point,
        actual_misses: o.miss_count,
        misses_in_80: score_misses && forecast.misses.covers(o.miss_count as f64),
        predicted_mad_ms: forecast.mad.point,
        actual_mad_ms: o.head_mad,
        mad_in_80: score_mad && forecast.mad.covers(o.head_mad),
        p_target: forecast.p_target,
        hit_target: survived && actual_centered_acc.is_some_and(|actual| actual >= target),
        rate: o.rate,
        primary_skill: profile.primary_skill,
        zone: forecast.zone,
        fatigue_load,
    }
}

fn new_skill_state(s: Skillset) -> SkillState {
    SkillState {
        skill: s,
        label: s.label().to_string(),
        mu: 0.0,
        sigma: INITIAL_SIGMA,
        width: Z80 * INITIAL_SIGMA,
        n_obs: 0,
        total_notes: 0,
        last_played_ms: None,
        ceiling: 0.0,
        frontier_nps: 0.0,
        ceiling_nps: 0.0,
        delta_30d: None,
        relative_strength: None,
    }
}

/// Smallest `x` with `sum_i w_i * max(0, ped_i - x) <= budget` (binary search by halving).
fn soft_top_ceiling(peds: &[(f64, i64, f64)], ref_ms: i64) -> Option<f64> {
    if peds.is_empty() {
        return None;
    }
    let weighted: Vec<(f64, f64)> = peds
        .iter()
        .map(|&(p, t, w)| (p, w * recency_weight(t, ref_ms)))
        .collect();
    let mut hi = weighted.iter().map(|x| x.0).fold(f64::NEG_INFINITY, f64::max);
    let mut lo = weighted.iter().map(|x| x.0).fold(f64::INFINITY, f64::min) - 1.0;
    const BUDGET: f64 = 0.35;
    for _ in 0..50 {
        let mid = 0.5 * (lo + hi);
        let excess: f64 = weighted.iter().map(|&(p, w)| w * (p - mid).max(0.0)).sum();
        if excess <= BUDGET {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// Build the model from a play history (any order). See [`build_skill_model_with_audit`].
pub fn build_skill_model(
    observations: &[PlayObservation],
    key_count: u8,
    target_acc: Option<f64>,
    now_ms: i64,
) -> PlayerSkillModel {
    build_skill_model_with_audit(observations, key_count, target_acc, now_ms).0
}

/// Walk forward through the history, predicting each play strictly before learning from it.
/// Returns the model and the full prequential audit trail.
pub fn build_skill_model_with_audit(
    observations: &[PlayObservation],
    key_count: u8,
    target_acc: Option<f64>,
    now_ms: i64,
) -> (PlayerSkillModel, Vec<PredictionAuditPoint>) {
    let mut obs: Vec<&PlayObservation> = observations
        .iter()
        .filter(|o| o.key_count == key_count && o.rate.is_finite() && o.rate > 0.0)
        .collect();
    obs.sort_by_key(|o| (o.played_at_ms, o.play_id));
    let fixed_target = target_acc.map(|t| t.clamp(85.0, 98.5));
    let reference_target = fixed_target.unwrap_or(DEFAULT_TARGET);
    let mut target_history = AdaptiveTarget::default();

    let mut skills: Vec<SkillState> = ALL_SKILLSETS.iter().map(|&s| new_skill_state(s)).collect();
    let mut params = LearnedParams::default();
    let mut history: Vec<Vec<(i64, f64)>> = vec![Vec::new(); 8];
    let mut peds: Vec<Vec<(f64, i64, f64)>> = vec![Vec::new(); 8];
    let mut offset_sum = [0.0f64; 8];
    let mut offset_n = [0usize; 8];
    let mut audit = Audit::default();
    let mut points: Vec<PredictionAuditPoint> = Vec::new();
    let mut seen_charts: HashSet<String> = HashSet::new();
    let mut last_completed_ms: Option<i64> = None;
    let mut last_any_ms: Option<i64> = None;
    let mut fatigue_load = 0.0f64;
    let mut completed: Vec<&PlayObservation> = Vec::new();
    let mut n_total_eligible = 0usize;

    for o in &obs {
        let outcome = classify_play_outcome(o);
        let eff_profile = profile_for_mods(&o.profile, o.mods);
        let chart_key = o.chart_hash.to_ascii_lowercase();
        let is_unfamiliar = !chart_key.is_empty() && !seen_charts.contains(&chart_key);

        // Update acute Banister-style sitting fatigue before predicting this play.
        fatigue_load = decay_fatigue(fatigue_load, last_any_ms, o.played_at_ms);
        let play_fatigue = fatigue_load;
        last_any_ms = Some(o.played_at_ms);

        // Skip ambiguous restarts/AFK completely so they pollute neither survival nor accuracy.
        if outcome == PlayOutcomeKind::AmbiguousQuit || !o.accuracy.is_finite() {
            if !chart_key.is_empty() {
                seen_charts.insert(chart_key);
            }
            continue;
        }
        n_total_eligible += 1;

        let survived = outcome == PlayOutcomeKind::Cleared;
        let y_surv = f64::from(survived);
        let target = fixed_target.unwrap_or_else(|| target_history.target());
        let dt_days = last_completed_ms.map_or(0.0, |t| days_between(o.played_at_ms, t));
        let mut forecast_skills = skills.clone();
        age_frontiers(&mut forecast_skills, dt_days);
        let forecast = forecast_chart(&forecast_skills, &params, reference_target, target,
            &eff_profile, o.rate, o.game_difficulty_at_rate, play_fatigue);
        let p_clear = forecast.p_clear;
        if params.surv_n >= WARMUP_PLAYS {
            let brier_losses = forecast.survival_experts.map(|p| p.map(|p| (p - y_surv).powi(2)));
            let brier = (p_clear - y_surv).powi(2);
            audit.survival.push((p_clear, survived));
            audit.surv_brier += brier;
            audit.surv_logloss += log_loss(p_clear, survived);
            let base_loss = brier_losses[2].unwrap();
            audit.surv_base_brier += base_loss;
            audit.surv_paired_base_diffs.push(base_loss - brier);
            if let Some(diff_loss) = brier_losses[1] {
                audit.surv_diff_brier += diff_loss;
                audit.surv_paired_diff_diffs.push(diff_loss - brier);
            }
        }
        // With eta = 1, exponentiating log loss multiplies the active weight by the outcome likelihood.
        let log_losses = forecast.survival_experts.map(|p| p.map(|p| log_loss(p, survived)));
        params.survival_ensemble.update(log_losses, 1.0, 0.01);
        if forecast.survival_experts[0].is_some() {
            update_survival(&mut params.surv_w, &mut params.surv_precision, default_surv_weights(),
                &SURVIVAL_PRIOR_PRECISION, forecast.survival_features, y_surv);
        }
        if let Some(x) = forecast.difficulty_features {
            update_survival(&mut params.surv_diff_w, &mut params.surv_diff_precision,
                default_surv_diff_w(), &[1.0; 2], x, y_surv);
            params.surv_diff_n += 1;
        }
        params.surv_base_rate = ew(params.surv_base_rate, y_surv, 0.08);
        params.surv_n += 1;

        let effort = ((eff_profile.avg_nps * o.rate) / params.ew_burst_nps.max(5.0)).clamp(0.3, 1.8)
            * o.judged_fraction.clamp(0.2, 1.0);
        if params.surv_n > WARMUP_PLAYS && !survived {
            points.push(audit_point(o, &eff_profile, &forecast, outcome, is_unfamiliar, play_fatigue, target, false, false));
        }
        if !survived {
            fatigue_load = (fatigue_load + 0.25 * effort).min(3.5);
            if !chart_key.is_empty() {
                seen_charts.insert(chart_key);
            }
            continue;
        }

        // Commit elapsed frontier variance only on a clear, so intervening fails
        // can use age-adjusted forecasts without repeatedly accumulating the same gap.
        skills = forecast_skills;
        if dt_days > 1.0 {
            let inflation = (1.0 + 0.04 * dt_days).min(8.0);
            scale_diff_cov(&mut params.diff_reg_cov, inflation);
            params.mad_diff_rls.inflate(inflation);
            params.miss_diff_rls.inflate(inflation);
            let gap_forget = 1.0 - (-dt_days / 45.0).exp();
            for loss in [&mut params.ew_loss_skill, &mut params.ew_loss_mean] {
                *loss = ew(*loss, BASELINE_LOSS_PRIOR, gap_forget);
            }
        }
        let gap_alpha = 0.12 + 0.35 * (1.0 - (-dt_days / RECENCY_DAYS).exp());
        last_completed_ms = Some(o.played_at_ms);

        let acc = o.accuracy.clamp(0.0, 100.0);
        let mech_acc = mechanical_accuracy(o);
        let obs_offset_penalty = (mech_acc - acc).clamp(0.0, 25.0);

        let skill_p = forecast.skill;
        let skill_raw = forecast.raw.experts[0];
        let mean_p = forecast.raw.experts[2];
        let centered_actual = o.centered_accuracy.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));
        let mad_actual = (o.head_mad.is_finite() && o.head_mad >= 0.0).then_some(o.head_mad);
        let exposure = eff_profile.effective_judgement_count();
        let training_exposure = if exposure > 0 { exposure } else { o.total_judgements };
        let actual_misses = o.miss_count as f64;
        let score_mad = mad_actual.is_some() && params.mad_n >= WARMUP_PLAYS;
        let score_misses = exposure > 0 && params.miss_n >= WARMUP_PLAYS;

        if completed.len() >= WARMUP_PLAYS {
            let raw_sd = params.ew_loss_mean.sqrt().clamp(1.0, 25.0);
            audit.raw.observe(&forecast.raw, acc, gaussian_interval(mean_p, raw_sd, 0.0, 100.0));
            audit.sq += (acc - forecast.raw.point).powi(2);
            if let Some(s) = skill_raw {
                audit.skill_abs += (acc - s).abs();
                audit.skill_n += 1;
            }
            forecast.raw.calibrate(&mut params.aci_raw_acc, acc, acc);
            if let Some(actual) = centered_actual {
                audit.target_n += 1;
                audit.brier += (forecast.p_target - f64::from(actual >= target)).powi(2);
                audit.centered.observe(&forecast.centered, actual,
                    gaussian_interval(forecast.centered.experts[2], raw_sd, 0.0, 100.0));
                forecast.centered.calibrate(&mut params.aci_centered_acc, actual, actual);
            }
            if let Some(actual) = mad_actual.filter(|_| score_mad) {
                let sd = params.ew_loss_mad_mean.sqrt().clamp(1.5, 25.0);
                audit.mad.observe(&forecast.mad, actual,
                    gaussian_interval(forecast.mad.experts[2], sd, 0.0, f64::INFINITY));
                forecast.mad.calibrate(&mut params.aci_mad, actual, actual.ln_1p());
            }
            if score_misses {
                let naive_interval = params.miss_running_mean_log.map(|mean| {
                    let half = Z80 * params.ew_loss_miss_mean.sqrt().clamp(0.3, 2.2);
                    let lo = log_rate_to_misses(mean - half, exposure);
                    let hi = log_rate_to_misses(mean + half, exposure);
                    (lo, hi)
                });
                audit.misses.observe(&forecast.misses, actual_misses, naive_interval);
                forecast.misses.calibrate(&mut params.aci_miss_log, actual_misses, miss_log(actual_misses, exposure));
            }
            points.push(audit_point(o, &eff_profile, &forecast, outcome, is_unfamiliar, play_fatigue, target, score_mad, score_misses));
        }

        params.raw_ensemble.observe_absolute(forecast.raw.experts, acc, 12.0);
        if let Some(actual) = centered_actual {
            params.centered_ensemble.observe_absolute(forecast.centered.experts, actual, 12.0);
            params.ew_loss_centered_combined = ew(params.ew_loss_centered_combined, (actual - forecast.centered.point).powi(2), 0.08);
        }
        if let Some(s) = skill_raw {
            params.ew_loss_skill = ew(params.ew_loss_skill, (acc - s).powi(2), EW_LOSS_ALPHA);
        }
        if let Some(m) = mean_p {
            params.ew_loss_mean = ew(params.ew_loss_mean, (acc - m).powi(2), EW_LOSS_ALPHA);
            params.ew_loss_combined = ew(params.ew_loss_combined, (acc - forecast.raw.point).powi(2), 0.08);
        }
        params.residual_sd_pp = params.ew_loss_combined.sqrt().clamp(0.75, 25.0);
        params.centered_residual_sd_pp = params.ew_loss_centered_combined.sqrt().clamp(0.75, 22.0);
        params.ew_offset_penalty_pp = ew(params.ew_offset_penalty_pp, obs_offset_penalty, gap_alpha);
        target_history.observe(o);

        // Online timing bias vs density update
        if o.head_median.is_finite() {
            let nps = eff_profile.avg_nps * o.rate;
            if params.bias_n == 0 {
                params.bias_intercept_ms = o.head_median;
                params.bias_nps_center = nps;
                params.ew_abs_bias_ms = o.head_median.abs();
            } else {
                let pred_b = predict_bias_ms(&params, &eff_profile, o.rate);
                let eb = (o.head_median - pred_b).clamp(-35.0, 35.0);
                let dx = (nps - params.bias_nps_center).clamp(-8.0, 8.0);
                params.bias_intercept_ms = (params.bias_intercept_ms + 0.10 * eb).clamp(-70.0, 70.0);
                params.bias_density_slope =
                    (params.bias_density_slope + 0.04 * eb * dx / (dx * dx + 4.0)).clamp(-6.0, 6.0);
                params.bias_nps_center = ew(params.bias_nps_center, nps, 0.05);
                params.ew_abs_bias_ms = ew(params.ew_abs_bias_ms, o.head_median.abs(), 0.12);
            }
            params.bias_n += 1;
        }

        // Timing dispersion updates reuse the forecast-time hand feature.
        if let Some(actual) = mad_actual {
            let y_mad = actual.clamp(2.0, 120.0);
            params.mad_ensemble.observe_absolute(forecast.mad.experts, actual, 10.0);
            if let Some(mm) = forecast.mad.experts[2] {
                params.ew_loss_mad_mean = ew(params.ew_loss_mad_mean, (actual - mm).powi(2), EW_LOSS_ALPHA);
            }
            if score_mad {
                let log_error = actual.ln_1p() - forecast.mad.location;
                params.mad_log_variance = ew(params.mad_log_variance, log_error.powi(2), 0.08);
            }
            let x = forecast.mad_features;
            let y_log = y_mad.ln();
            if params.mad_n == 0 {
                params.mad_w[0] = y_log;
                params.mad_ln_nps_center = (eff_profile.avg_nps * o.rate).max(0.5).ln();
            } else {
                let pred_log: f64 = (0..6).map(|i| params.mad_w[i] * x[i]).sum();
                let e_log = huber(y_log - pred_log, 0.45);
                let prior = default_mad_w();
                let lr = 0.09;
                params.mad_w[0] = (params.mad_w[0] + lr * e_log).clamp(1.2, 4.5);
                for i in 1..6 {
                    params.mad_w[i] += lr * (e_log * x[i] - 0.04 * (params.mad_w[i] - prior[i]));
                }
                params.mad_w[1] = params.mad_w[1].clamp(0.0, 1.2);
                params.mad_w[2] = params.mad_w[2].clamp(-0.2, 1.0);
                params.mad_w[3] = params.mad_w[3].clamp(-0.1, 0.3);
                params.mad_w[4] = params.mad_w[4].clamp(-0.1, 0.3);
                params.mad_w[5] = params.mad_w[5].clamp(-0.1, 0.3);
                params.mad_ln_nps_center = ew(params.mad_ln_nps_center, (eff_profile.avg_nps * o.rate).max(0.5).ln(), 0.05);
            }
            params.mad_running_mean = Some(match params.mad_running_mean {
                Some(m) => ew(m, y_mad, gap_alpha),
                None => y_mad,
            });
            if let Some(g) = o.game_difficulty_at_rate
                && g.is_finite()
                && g > 0.0
            {
                params.mad_diff_rls.update(g.ln(), y_log, y_log);
            }
            params.mad_n += 1;
        }

        // Match count forecasts and their training exposures, falling back to the
        // observed total only when an older profile has no recoverable exposure.
        if training_exposure > 0 {
            let count = o.miss_count.min(training_exposure) as f64;
            let y_log = miss_log(count, training_exposure);
            if exposure > 0 {
                params.miss_ensemble.observe_absolute(forecast.misses.experts, actual_misses, 20.0);
                if let Some(mean) = forecast.misses.experts[2] {
                    params.ew_loss_miss_mean = ew(params.ew_loss_miss_mean,
                        (y_log - miss_log(mean, exposure)).powi(2), EW_LOSS_ALPHA);
                }
                if score_misses {
                    params.ew_loss_miss_combined = ew(params.ew_loss_miss_combined,
                        (y_log - forecast.misses.location).powi(2), 0.08);
                }
            }
            update_miss_counts(&mut params.miss_w, &mut params.miss_precision,
                forecast.miss_features, count, training_exposure as f64);
            params.miss_running_mean_log = Some(match params.miss_running_mean_log {
                Some(m) => ew(m, y_log, gap_alpha),
                None => y_log,
            });
            if let Some([_, log_difficulty]) = forecast.difficulty_features {
                params.miss_diff_rls.update(log_difficulty, y_log, y_log);
            }
            params.miss_n += 1;
        }

        // 5. Self-correct bias, slope, transition, stamina strain, hand asymmetry, fatigue & rate exponent.
        if let Some(s) = skill_p {
            let e = huber(mech_acc - s.acc, 10.0);
            params.bias_correction_pp = (0.995 * params.bias_correction_pp + 0.03 * e).clamp(-4.0, 4.0);
            params.ew_gap2 = ew(params.ew_gap2, s.gap * s.gap, 0.05);
            let ds = 0.08 * e * s.gap / (params.ew_gap2 + 0.02);
            params.acc_slope = (params.acc_slope - ds.clamp(-1.0, 1.0)).clamp(ACC_SLOPE_RANGE.0, ACC_SLOPE_RANGE.1);
            let tc = eff_profile.transition_complexity - params.transition_center;
            params.transition_coef = (params.transition_coef - 0.02 * e * tc / (tc * tc + 1.0)).clamp(0.0, 4.0);
            let st_x = forecast.survival_features[3] - params.stamina_strain_center;
            params.stamina_strain_coef =
                (params.stamina_strain_coef - 0.02 * e * st_x / (st_x * st_x + 1.0)).clamp(0.0, 3.5);
            let hx = forecast.mad_features[5];
            params.hand_acc_coef = (params.hand_acc_coef - 0.02 * e * hx / (hx * hx + 1.0)).clamp(0.0, 2.5);
            if play_fatigue > 0.05 {
                params.fatigue_acc_coef =
                    (params.fatigue_acc_coef - 0.02 * e * play_fatigue / (play_fatigue * play_fatigue + 1.0)).clamp(0.0, 2.5);
            }
            if (o.rate - 1.0).abs() >= 0.04 {
                let lnr = o.rate.ln();
                params.ew_rate_x2 = ew(params.ew_rate_x2, lnr * lnr, 0.05);
                let x = params.acc_slope * lnr;
                let x_scale = params.acc_slope * params.acc_slope * params.ew_rate_x2;
                let dr = 0.06 * e * x / (x_scale + 1.0);
                params.rate_exponent =
                    (params.rate_exponent - dr.clamp(-0.1, 0.1)).clamp(RATE_EXPONENT_RANGE.0, RATE_EXPONENT_RANGE.1);
            }
        }

        // Online hand asymmetry update
        if let (Some(lm), Some(rm)) = (o.left_mad.filter(|v| v.is_finite()), o.right_mad.filter(|v| v.is_finite())) {
            let diff = (lm - rm).clamp(-20.0, 20.0);
            params.ew_signed_hand_diff_ms = if params.hand_obs_n == 0 {
                diff
            } else {
                ew(params.ew_signed_hand_diff_ms, diff, 0.12)
            };
            params.hand_obs_n += 1;
        }

        // 6. Huber-damped Kalman update of every active skillset from its performance-equivalent difficulty.
        let strain_adj = params.stamina_strain_coef
            * (forecast.survival_features[3] - params.stamina_strain_center);
        let fatigue_adj = params.fatigue_acc_coef * play_fatigue;
        for (s, share) in active_skills(&eff_profile) {
            let i = s.index();
            let d = effective_skill_density(&eff_profile, s, o.rate, params.rate_exponent);
            let (acc_s, notes_s) = match o.per_skill_acc[i] {
                Some((a, n)) if a.is_finite() => {
                    let nf = n as f64;
                    let centered = (a + obs_offset_penalty).clamp(0.0, 100.0);
                    ((nf * centered + 25.0 * mech_acc) / (nf + 25.0), n)
                }
                _ => (mech_acc, (share * eff_profile.note_count as f64).round() as usize),
            };
            let acc_adj = acc_s
                + params.transition_coef * (eff_profile.transition_complexity - params.transition_center)
                + strain_adj
                + fatigue_adj;
            let shortfall = ((reference_target - acc_adj) / params.acc_slope).clamp(-0.55, 0.75);
            let ped = d - shortfall;
            let st = &mut skills[i];
            if st.n_obs == 0 {
                match params.overall_mu {
                    Some(om) => {
                        st.mu = om - 0.05;
                        st.sigma = INITIAL_SIGMA;
                    }
                    None => {
                        st.mu = ped;
                        st.sigma = INITIAL_SIGMA;
                    }
                }
            }
            st.n_obs += 1;
            st.total_notes += notes_s;
            st.last_played_ms = Some(o.played_at_ms);
            offset_sum[i] += eff_profile.skill_log_density[i] - eff_profile.avg_nps.max(0.25).ln();
            offset_n[i] += 1;
            // Near-perfect accuracy is censored: it proves "at least", never "at most".
            if acc_adj >= 98.6 && ped < st.mu {
                history[i].push((o.played_at_ms, st.mu));
                continue;
            }
            let weight = share.max(0.05).sqrt() * (notes_s as f64 / 200.0).clamp(0.3, 1.0);
            let resid = params.ew_loss_skill.sqrt().clamp(1.0, 12.0) / params.acc_slope;
            let r = resid * resid / weight;
            let p_var = st.sigma * st.sigma + Q_PER_PLAY;
            let k = p_var / (p_var + r);
            // Uncertainty-scaled Huber damping prevents single-play outliers from distorting
            // well-known boundaries while allowing rapid catch-up after long idle gaps.
            let cap = HUBER_PED_CAP.max(2.4 * st.sigma);
            let innov = if st.n_obs <= 3 { ped - st.mu } else { huber(ped - st.mu, cap) };
            st.mu += k * innov;
            st.sigma = ((1.0 - k) * p_var).sqrt().min(MAX_SIGMA);
            peds[i].push((ped, o.played_at_ms, weight));
            history[i].push((o.played_at_ms, st.mu));
        }
        let (mut num, mut den) = (0.0, 0.0);
        for st in skills.iter().filter(|s| s.n_obs > 0) {
            let w = st.n_obs.min(30) as f64;
            num += w * st.mu;
            den += w;
        }
        if den > 0.0 {
            params.overall_mu = Some(num / den);
        }

        // Baselines learn too.
        params.running_mean_acc = Some(match params.running_mean_acc {
            Some(m) => ew(m, acc, gap_alpha),
            None => acc,
        });
        if let Some(ac) = o.centered_accuracy.filter(|v| v.is_finite()) {
            params.running_mean_centered_acc = Some(match params.running_mean_centered_acc {
                Some(m) => ew(m, ac, gap_alpha),
                None => ac,
            });
        }
        if let Some(g) = o.game_difficulty_at_rate
            && g.is_finite()
            && g > 0.0
        {
            rls_update(&mut params, g.ln(), acc);
        }
        params.transition_center = ew(params.transition_center, eff_profile.transition_complexity, 0.05);
        params.stamina_strain_center = ew(params.stamina_strain_center, forecast.survival_features[3], 0.05);

        // Update the critical-density reference only after using all frozen features.
        if mech_acc >= 85.0 && eff_profile.peak_nps > 0.0 {
            let p_nps = eff_profile.peak_nps * o.rate;
            params.ew_burst_nps = if completed.is_empty() { p_nps } else { ew(params.ew_burst_nps, p_nps, 0.08) };
        }

        fatigue_load = (fatigue_load + 0.35 * effort).min(3.5);
        if !chart_key.is_empty() {
            seen_charts.insert(chart_key);
        }
        completed.push(o);
    }

    // ---- Final assembly ----
    let target = fixed_target.unwrap_or_else(|| target_history.target());
    let target_shift = (reference_target - target) / params.acc_slope;
    params.frontier_display_shift = target_shift;
    params.overall_mu = params.overall_mu.map(|mu| mu + target_shift);
    let last_activity_ms = obs.last().map(|o| o.played_at_ms);
    let rust_days = last_activity_ms.map_or(0.0, |t| days_between(now_ms, t));
    let current_fatigue_load = decay_fatigue(fatigue_load, last_any_ms, now_ms);
    let ref_ms = last_completed_ms.unwrap_or(now_ms);
    age_frontiers(&mut skills, days_between(now_ms, ref_ms));
    for (i, st) in skills.iter_mut().enumerate() {
        if st.n_obs > 0 {
            st.ceiling = soft_top_ceiling(&peds[i], ref_ms).unwrap_or(st.mu).max(st.mu);
            st.delta_30d = history[i]
                .iter()
                .rev()
                .find(|(t, _)| *t <= ref_ms - 30 * DAY_MS as i64)
                .map(|(_, m)| st.mu - m);
            st.mu += target_shift;
            st.ceiling += target_shift;
            if offset_n[i] > 0 {
                st.relative_strength = Some(st.mu - offset_sum[i] / offset_n[i] as f64);
            }
        } else {
            st.mu = params.overall_mu.unwrap_or(3.0f64.ln()) - 0.05;
            st.sigma = INITIAL_SIGMA;
            st.ceiling = st.mu;
        }
        st.width = Z80 * st.sigma;
        st.frontier_nps = st.mu.exp();
        st.ceiling_nps = st.ceiling.exp();
    }

    let observed: Vec<&SkillState> = skills.iter().filter(|s| s.n_obs > 0).collect();
    let wavg = |f: &dyn Fn(&SkillState) -> f64| -> f64 {
        let (mut n, mut d) = (0.0, 0.0);
        for s in &observed {
            let w = s.n_obs.min(30) as f64;
            n += w * f(s);
            d += w;
        }
        if d > 0.0 { (n / d).exp() } else { 0.0 }
    };
    let overall_frontier_nps = wavg(&|s| s.mu);
    let overall_ceiling_nps = wavg(&|s| s.ceiling);

    // Purely descriptive recency-weighted difficulty & density anchors from cleared plays.
    let mut clear_diffs: Vec<(f64, f64)> = completed
        .iter()
        .filter_map(|o| {
            let g = o.game_difficulty_at_rate.filter(|v| v.is_finite() && *v > 0.0)?;
            Some((g, recency_weight(o.played_at_ms, ref_ms)))
        })
        .collect();
    let (typical_clear_diff, ceiling_clear_diff) = if clear_diffs.len() >= 3 {
        let typ = weighted_quantile(&mut clear_diffs, 0.65);
        let ceil = weighted_quantile(&mut clear_diffs, 0.90);
        (
            typ.is_finite().then_some(typ),
            ceil.is_finite().then_some(ceil.max(typ)),
        )
    } else {
        (None, None)
    };
    let mut clear_nps: Vec<(f64, f64)> = completed
        .iter()
        .filter_map(|o| {
            let nps = o.profile.avg_nps * o.rate;
            (nps.is_finite() && nps > 0.0).then(|| (nps, recency_weight(o.played_at_ms, ref_ms)))
        })
        .collect();
    let typical_clear_nps = if clear_nps.is_empty() {
        0.0
    } else {
        let q = weighted_quantile(&mut clear_nps, 0.65);
        if q.is_finite() { q } else { 0.0 }
    };

    let qualified: Vec<(Skillset, f64)> = skills
        .iter()
        .filter(|s| s.n_obs >= 3)
        .filter_map(|s| s.relative_strength.map(|r| (s.skill, r)))
        .collect();
    let (weakest_skill, strongest_skill, skill_imbalance) = if qualified.len() >= 2 {
        let lo = qualified.iter().min_by(|a, b| a.1.total_cmp(&b.1)).copied();
        let hi = qualified.iter().max_by(|a, b| a.1.total_cmp(&b.1)).copied();
        match (lo, hi) {
            (Some(l), Some(h)) => (Some(l.0), Some(h.0), h.1 - l.1),
            _ => (None, None, 0.0),
        }
    } else {
        (None, None, 0.0)
    };

    let calibration = calibration_report(&audit, &points, &params);
    let stamina = stamina_curve(&completed, ref_ms);
    let spread_curve = spread_curve(&completed, overall_frontier_nps, ref_ms);
    let hand_profile = hand_profile(&completed, ref_ms);

    let model = PlayerSkillModel {
        model_version: SKILL_MODEL_VERSION.to_string(),
        key_count,
        n_plays: completed.len(),
        n_total_eligible,
        target_acc: target,
        overall_frontier_nps,
        overall_ceiling_nps,
        typical_clear_diff,
        ceiling_clear_diff,
        typical_clear_nps,
        skills,
        weakest_skill,
        strongest_skill,
        skill_imbalance,
        rust_days,
        is_rusty: last_activity_ms.is_some() && rust_days >= RUST_DAYS,
        current_fatigue_load,
        stamina,
        spread_curve,
        hand_profile,
        calibration,
        params,
        built_at_ms: now_ms,
    };
    (model, points)
}

/// Recursive least squares (forgetting 0.985) for `acc = a + b * ln(game_difficulty)`.
fn rls_update(p: &mut LearnedParams, x: f64, y: f64) {
    const LAMBDA: f64 = 0.985;
    if p.diff_n == 0 {
        p.diff_reg_intercept = p.running_mean_acc.unwrap_or(y);
        p.diff_reg_slope = 0.0;
    }
    let c = p.diff_reg_cov;
    let px = [c[0] + c[1] * x, c[2] + c[3] * x];
    let denom = LAMBDA + px[0] + x * px[1];
    let k = [px[0] / denom, px[1] / denom];
    let err = y - (p.diff_reg_intercept + p.diff_reg_slope * x);
    p.diff_reg_intercept += k[0] * err;
    p.diff_reg_slope += k[1] * err;
    let mut n = [
        (c[0] - k[0] * px[0]) / LAMBDA,
        (c[1] - k[0] * px[1]) / LAMBDA,
        (c[2] - k[1] * px[0]) / LAMBDA,
        (c[3] - k[1] * px[1]) / LAMBDA,
    ];
    scale_diff_cov(&mut n, 1.0);
    p.diff_reg_cov = n;
    p.diff_n += 1;
}

fn scale_diff_cov(cov: &mut [f64; 4], scale: f64) {
    let trace = (cov[0] + cov[3]).max(1e-9);
    let scale = scale.min(1e4 / trace);
    for v in cov {
        *v *= scale;
    }
}

fn paired_gain(diffs: &[f64]) -> Option<f64> {
    (!diffs.is_empty()).then(|| stats::mean(diffs))
}

/// 95% percentile CI on paired gains, with stationary circular blocks averaging four plays.
fn paired_ci_lo(diffs: &[f64]) -> Option<f64> {
    let n = diffs.len();
    if n < 5 {
        return None;
    }
    let mut rng = stats::Rng::new(0x5248_5954_484d_5359);
    let mut means: Vec<f64> = (0..2_000).map(|_| {
        let mut row = rng.below(n);
        let mut sum = 0.0;
        for _ in 0..n {
            sum += diffs[row];
            row = if rng.next_f64() < 0.25 { rng.below(n) } else { (row + 1) % n };
        }
        sum / n as f64
    }).collect();
    means.sort_unstable_by(f64::total_cmp);
    Some(stats::quantile_sorted(&means, 0.025))
}

fn build_metric_calibration(
    key: &str, label: &str, unit: &str, m: &MetricAudit, margin: f64,
) -> MetricCalibration {
    let n = m.n as f64;
    let paired_naive_n = m.paired_naive_diffs.len();
    let paired_diff_n = m.paired_diff_diffs.len();
    let paired_naive_gain = paired_gain(&m.paired_naive_diffs);
    let paired_diff_gain = paired_gain(&m.paired_diff_diffs);
    let paired_naive_ci_lo = paired_ci_lo(&m.paired_naive_diffs);
    MetricCalibration {
        key: key.to_string(),
        label: label.to_string(),
        unit: unit.to_string(),
        n_evaluated: m.n,
        mae: m.abs / n,
        signed_bias: m.signed / n,
        coverage_80: (m.n - m.below - m.above) as f64 / n,
        winkler_80: m.winkler / n,
        crps: (m.n > 0).then(|| m.crps / n),
        baseline_mean_mae: m.base_mean_abs / paired_naive_n as f64,
        baseline_mean_winkler: m.base_mean_winkler / paired_naive_n as f64,
        baseline_diff_mae: (paired_diff_n >= 5).then(|| m.base_diff_abs / paired_diff_n as f64),
        beats_naive: paired_naive_gain.is_some_and(|gain| gain > margin)
            && paired_naive_ci_lo.is_some_and(|lower| lower > 0.0),
        beats_game_diff: paired_diff_n >= 5 && paired_diff_gain.is_some_and(|gain| gain > 0.0),
        below_rate: if m.n > 0 { m.below as f64 / n } else { 0.0 },
        above_rate: if m.n > 0 { m.above as f64 / n } else { 0.0 },
        paired_naive_n,
        paired_naive_gain,
        paired_naive_ci_lo,
        paired_diff_n,
        paired_diff_gain,
        paired_diff_ci_lo: paired_ci_lo(&m.paired_diff_diffs),
    }
}

fn build_survival_calibration(audit: &Audit) -> SurvivalCalibration {
    let n = audit.survival.len();
    let clear_rate = audit.survival.iter().filter(|(_, clear)| *clear).count() as f64 / n as f64;
    let mut bins = Vec::with_capacity(3);
    let (mut reliability, mut resolution) = (0.0, 0.0);
    // The three-term decomposition is for the probability forecasts grouped by bin.
    for (lo, hi) in [(0.0, 0.33), (0.33, 0.67), (0.67, 1.0)] {
        let (mut count, mut probability, mut clears) = (0, 0.0, 0.0);
        for &(p, clear) in &audit.survival {
            if p >= lo && (p < hi || hi == 1.0) {
                count += 1;
                probability += p;
                clears += f64::from(clear);
            }
        }
        let mut bin = CalibrationBin { lo, hi, n: count, mean_probability: None, clear_rate: None };
        if count > 0 {
            let mean = probability / count as f64;
            let observed = clears / count as f64;
            let weight = count as f64 / n as f64;
            reliability += weight * (mean - observed).powi(2);
            resolution += weight * (observed - clear_rate).powi(2);
            bin.mean_probability = Some(mean);
            bin.clear_rate = Some(observed);
        }
        bins.push(bin);
    }
    let paired_base_gain = paired_gain(&audit.surv_paired_base_diffs);
    let paired_diff_gain = paired_gain(&audit.surv_paired_diff_diffs);
    let paired_diff_n = audit.surv_paired_diff_diffs.len();
    SurvivalCalibration {
        n_evaluated: n,
        clear_rate,
        brier_score: audit.surv_brier / n as f64,
        log_loss: audit.surv_logloss / n as f64,
        baseline_rate_brier: audit.surv_base_brier / n as f64,
        baseline_diff_brier: (paired_diff_n >= 5).then(|| audit.surv_diff_brier / paired_diff_n as f64),
        beats_base_rate: n >= 5 && paired_base_gain.is_some_and(|gain| gain > 0.005),
        beats_game_diff: paired_diff_n >= 5 && paired_diff_gain.is_some_and(|gain| gain > 0.0),
        reliability,
        resolution,
        uncertainty: if n > 0 { clear_rate * (1.0 - clear_rate) } else { 0.0 },
        calibration_bins: bins,
        paired_base_n: audit.surv_paired_base_diffs.len(),
        paired_base_gain,
        paired_base_ci_lo: paired_ci_lo(&audit.surv_paired_base_diffs),
        paired_diff_n,
        paired_diff_gain,
        paired_diff_ci_lo: paired_ci_lo(&audit.surv_paired_diff_diffs),
    }
}

fn summarize_subset(pts: &[&PredictionAuditPoint]) -> SubsetAuditSummary {
    let completed: Vec<&&PredictionAuditPoint> = pts.iter().filter(|p| p.outcome == PlayOutcomeKind::Cleared).collect();
    let surv_brier = (!pts.is_empty()).then(|| {
        pts.iter()
            .map(|p| (p.p_clear - if p.survived { 1.0 } else { 0.0 }).powi(2))
            .sum::<f64>()
            / pts.len() as f64
    });
    if completed.is_empty() {
        return SubsetAuditSummary {
            n_evaluated: 0,
            mae_pp: f64::NAN,
            signed_bias_pp: f64::NAN,
            coverage_80: f64::NAN,
            winkler_80: f64::NAN,
            survival_brier: surv_brier,
        };
    }
    let n = completed.len() as f64;
    SubsetAuditSummary {
        n_evaluated: completed.len(),
        mae_pp: completed.iter().map(|p| p.error_pp.abs()).sum::<f64>() / n,
        signed_bias_pp: completed.iter().map(|p| p.error_pp).sum::<f64>() / n,
        coverage_80: completed.iter().filter(|p| p.in_80_interval).count() as f64 / n,
        winkler_80: completed.iter().map(|p| p.winkler_80).sum::<f64>() / n,
        survival_brier: surv_brier,
    }
}

fn calibration_report(a: &Audit, points: &[PredictionAuditPoint], p: &LearnedParams) -> CalibrationReport {
    let raw_metric = build_metric_calibration("raw_accuracy", "Raw accuracy", "pp", &a.raw, BEATS_MARGIN_PP);
    let n = raw_metric.n_evaluated;
    let mae = raw_metric.mae;
    let winkler = raw_metric.winkler_80;
    let crps = raw_metric.crps.unwrap_or(f64::NAN);
    let baseline_mean = raw_metric.baseline_mean_mae;
    let baseline_mean_w = raw_metric.baseline_mean_winkler;
    let baseline_diff = raw_metric.baseline_diff_mae;
    let gain = raw_metric.paired_naive_gain.unwrap_or(0.0);
    let beats_naive = raw_metric.beats_naive;
    let beats_game_diff = raw_metric.beats_game_diff;
    let w = p.raw_ensemble.active_weights([p.overall_mu.is_some(), p.diff_n >= 5, p.running_mean_acc.is_some()]);
    let coverage = raw_metric.coverage_80;

    let completed_pts: Vec<&PredictionAuditPoint> =
        points.iter().filter(|pt| pt.outcome == PlayOutcomeKind::Cleared).collect();
    let mae_trend_pp = if completed_pts.len() >= 15 {
        let third = completed_pts.len() / 3;
        let m = |s: &[&PredictionAuditPoint]| s.iter().map(|x| x.error_pp.abs()).sum::<f64>() / s.len() as f64;
        Some(m(&completed_pts[completed_pts.len() - third..]) - m(&completed_pts[..third]))
    } else {
        None
    };

    let survival = build_survival_calibration(a);
    let surv_brier = survival.brier_score;
    let signed_bias_pp = raw_metric.signed_bias;
    let mut metrics = vec![raw_metric];
    if a.centered.n > 0 {
        metrics.push(build_metric_calibration("centered_accuracy", "Centred accuracy", "pp", &a.centered, 0.1));
    }
    if a.mad.n > 0 {
        metrics.push(build_metric_calibration("timing_mad", "Timing spread (MAD)", "ms", &a.mad, 0.15));
    }
    if a.misses.n > 0 {
        metrics.push(build_metric_calibration("misses", "Miss count", "misses", &a.misses, 0.2));
    }

    let unfam_pts: Vec<&PredictionAuditPoint> = points.iter().filter(|pt| pt.is_unfamiliar).collect();
    let fam_pts: Vec<&PredictionAuditPoint> = points.iter().filter(|pt| !pt.is_unfamiliar).collect();
    let unfamiliar_audit = summarize_subset(&unfam_pts);
    let familiar_audit = summarize_subset(&fam_pts);

    // Per-archetype calibration breakdown.
    let mut by_skill: BTreeMap<usize, Vec<&PredictionAuditPoint>> = BTreeMap::new();
    for pt in points {
        by_skill.entry(pt.primary_skill.index()).or_default().push(pt);
    }
    let mut by_archetype = Vec::new();
    for (idx, group) in by_skill {
        let Some(sk) = Skillset::from_index(idx) else { continue };
        let comp: Vec<&&PredictionAuditPoint> = group.iter().filter(|pt| pt.outcome == PlayOutcomeKind::Cleared).collect();
        if comp.is_empty() {
            continue;
        }
        let cn = comp.len() as f64;
        let mad_pts: Vec<f64> = comp
            .iter()
            .filter(|pt| pt.actual_mad_ms.is_finite() && pt.predicted_mad_ms > 0.0)
            .map(|pt| (pt.actual_mad_ms - pt.predicted_mad_ms).abs())
            .collect();
        let miss_pts: Vec<f64> = comp.iter().map(|pt| (pt.actual_misses as f64 - pt.predicted_misses).abs()).collect();
        by_archetype.push(ArchetypeCalibration {
            skill: sk,
            label: sk.label().to_string(),
            n_evaluated: comp.len(),
            mae_pp: comp.iter().map(|pt| pt.error_pp.abs()).sum::<f64>() / cn,
            signed_bias_pp: comp.iter().map(|pt| pt.error_pp).sum::<f64>() / cn,
            coverage_80: comp.iter().filter(|pt| pt.in_80_interval).count() as f64 / cn,
            winkler_80: comp.iter().map(|pt| pt.winkler_80).sum::<f64>() / cn,
            mad_mae_ms: if mad_pts.is_empty() { f64::NAN } else { stats::mean(&mad_pts) },
            miss_mae: if miss_pts.is_empty() { f64::NAN } else { stats::mean(&miss_pts) },
            clear_rate: group.iter().filter(|pt| pt.survived).count() as f64 / group.len() as f64,
        });
    }

    let status = if n < 5 {
        CalibrationStatus::InsufficientData
    } else if n < 20 {
        CalibrationStatus::Learning
    } else if !beats_naive || w[0] < 0.25 || !(0.6..=0.95).contains(&coverage) {
        CalibrationStatus::Uncertain
    } else {
        CalibrationStatus::Calibrated
    };
    let verdict = match status {
        CalibrationStatus::InsufficientData => {
            format!("Only {} predictions audited so far; play a few more charts before trusting estimates.", n)
        }
        CalibrationStatus::Learning => format!(
            "Learning: {} audited plays, MAE {:.2} pp vs {:.2} pp naive (Winkler {:.1} pp, survival Brier {:.3}).",
            n,
            mae,
            baseline_mean,
            winkler,
            if surv_brier.is_finite() { surv_brier } else { 0.0 }
        ),
        CalibrationStatus::Calibrated => format!(
            "Walk-forward mean absolute accuracy error was {:.2} pp across {} audited clears ({:.2} pp better than the running average). The 80% intervals covered {:.0}% of clears (Winkler {:.1} pp vs {:.1} pp naive).",
            mae,
            n,
            gain,
            coverage * 100.0,
            winkler,
            baseline_mean_w
        ),
        CalibrationStatus::Uncertain => format!(
            "Uncertain: the skill model is not reliably beating simpler predictors (MAE {:.2} pp vs {:.2} pp naive, \
             skill weight {:.0}%).",
            mae,
            baseline_mean,
            w[0] * 100.0,
        ),
    };
    let skip = completed_pts.len().saturating_sub(RECENT_POINTS);
    let recent_points: Vec<PredictionAuditPoint> = completed_pts[skip..].iter().map(|p| (*p).clone()).collect();
    CalibrationReport {
        n_evaluated: n,
        mae_pp: mae,
        rmse_pp: (a.sq / n as f64).sqrt(),
        signed_bias_pp,
        brier_score: a.brier / a.target_n as f64,
        interval_80_coverage: coverage,
        winkler_80_pp: winkler,
        crps_pp: crps,
        baseline_mean_mae_pp: baseline_mean,
        baseline_mean_winkler_pp: baseline_mean_w,
        baseline_diff_mae_pp: baseline_diff,
        skill_vs_naive_gain_pp: gain,
        beats_naive,
        beats_game_diff,
        weight_skill: w[0],
        weight_game_diff: w[1],
        weight_mean: w[2],
        learned_rate_exponent: p.rate_exponent,
        learned_acc_slope: p.acc_slope,
        residual_sd_pp: p.residual_sd_pp,
        skill_only_mae_pp: (a.skill_n > 0).then(|| a.skill_abs / a.skill_n as f64),
        mae_trend_pp,
        survival,
        metrics,
        unfamiliar_audit,
        familiar_audit,
        by_archetype,
        status,
        verdict,
        recent_points,
    }
}

/// Interpolate between the centers of the samples' weighted quantile intervals.
fn weighted_quantile(samples: &mut [(f64, f64)], q: f64) -> f64 {
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = samples.iter().map(|&(_, w)| w).sum();
    if total == 0.0 {
        return stats::quantile_sorted(&samples.iter().map(|&(v, _)| v).collect::<Vec<_>>(), q);
    }
    let threshold = q * total;
    let mut cumulative = 0.0;
    let mut prev: Option<(f64, f64)> = None;
    for &(value, weight) in samples.iter().filter(|&&(_, w)| w > 0.0) {
        let center = cumulative + 0.5 * weight;
        if threshold <= center {
            return prev.map_or(value, |(last_value, last_center)| {
                ew(last_value, value, (threshold - last_center) / (center - last_center))
            });
        }
        cumulative += weight;
        prev = Some((value, center));
    }
    prev.map_or(f64::NAN, |(value, _)| value)
}

fn stamina_curve(plays: &[&PlayObservation], ref_ms: i64) -> StaminaCurve {
    let mut per_window: [Vec<(f64, f64)>; 6] = std::array::from_fn(|_| Vec::new());
    let mut n_plays = 0usize;
    for o in plays {
        let explicit = o.rolling_clean_nps.iter().any(|(_, v)| *v > 0.0);
        let acc = mechanical_accuracy(o);
        let values: Option<[f64; 6]> = if explicit {
            Some(std::array::from_fn(|k| o.rolling_clean_nps[k].1))
        } else if acc >= 90.0 {
            let factor = ((acc - 88.0) / 9.0).clamp(0.3, 1.0) * o.rate;
            Some(std::array::from_fn(|k| o.profile.stamina_windows_nps[k].1 * factor))
        } else {
            None
        };
        if let Some(v) = values {
            let w = recency_weight(o.played_at_ms, ref_ms);
            n_plays += 1;
            for k in 0..6 {
                if v[k].is_finite() && v[k] > 0.0 {
                    per_window[k].push((v[k], w));
                }
            }
        }
    }
    let points: Vec<StaminaPoint> = STAMINA_WINDOW_SECS
        .iter()
        .zip(&mut per_window)
        .filter(|(_, samples)| !samples.is_empty())
        .map(|(&window_secs, samples)| StaminaPoint {
            window_secs,
            sustained_nps: weighted_quantile(samples, 0.8),
            n_supporting: samples.len(),
        })
        .collect();
    let burst_nps = points.iter().map(|p| p.sustained_nps).fold(0.0, f64::max);
    let xs: Vec<f64> = points.iter().map(|p| (p.window_secs as f64 / 5.0).ln()).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.sustained_nps.ln()).collect();
    let decay_slope_k = if points.len() >= 2 {
        stats::linreg(&xs, &ys).map(|r| (-r.slope).clamp(0.0, 2.0)).unwrap_or(0.0)
    } else {
        0.0
    };
    let comfortable_length_s = if points.is_empty() {
        0.0
    } else if decay_slope_k < 1e-3 {
        600.0
    } else {
        (5.0 * 0.75f64.powf(-1.0 / decay_slope_k)).clamp(5.0, 600.0)
    };
    StaminaCurve { points, burst_nps, decay_slope_k, comfortable_length_s, n_plays }
}

fn spread_curve(plays: &[&PlayObservation], frontier_nps: f64, ref_ms: i64) -> SpreadCurve {
    let mut pts: Vec<(f64, f64, f64)> = plays
        .iter()
        .map(|o| (o.profile.avg_nps * o.rate, o.head_mad, recency_weight(o.played_at_ms, ref_ms)))
        .filter(|(x, y, _)| x.is_finite() && y.is_finite() && *x > 0.0 && *y > 0.0)
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let empty = SpreadCurve {
        points: Vec::new(),
        coeff_a: weighted_quantile(&mut pts.iter().map(|&(_, y, w)| (y, w)).collect::<Vec<_>>(), 0.5),
        exp_b: 0.0,
        nps_at_20ms: None,
        nps_at_30ms: None,
        spread_at_frontier: None,
    };
    if pts.len() < 3 {
        return empty;
    }
    let groups = (pts.len() / 3).clamp(1, 8);
    let mut points = Vec::with_capacity(groups);
    for g in 0..groups {
        let lo = g * pts.len() / groups;
        let hi = (g + 1) * pts.len() / groups;
        let chunk = &pts[lo..hi];
        if chunk.is_empty() {
            continue;
        }
        let mut xs: Vec<_> = chunk.iter().map(|&(x, _, w)| (x, w)).collect();
        let mut ys: Vec<_> = chunk.iter().map(|&(_, y, w)| (y, w)).collect();
        points.push(SpreadCurvePoint {
            nps: weighted_quantile(&mut xs, 0.5),
            mad_ms: weighted_quantile(&mut ys, 0.5),
            n: chunk.len(),
        });
    }
    let total: f64 = pts.iter().map(|p| p.2).sum();
    if total == 0.0 {
        return SpreadCurve { points, ..empty };
    }
    let mx = pts.iter().map(|&(x, _, w)| w * x.ln()).sum::<f64>() / total;
    let my = pts.iter().map(|&(_, y, w)| w * y.ln()).sum::<f64>() / total;
    let var = pts.iter().map(|&(x, _, w)| w * (x.ln() - mx).powi(2)).sum::<f64>() / total;
    if var <= 1e-12 {
        return SpreadCurve { points, ..empty };
    }
    let cov = pts.iter().map(|&(x, y, w)| w * (x.ln() - mx) * (y.ln() - my)).sum::<f64>() / total;
    let b = cov / var;
    let a = (my - b * mx).exp();
    let at = |m: f64| -> Option<f64> {
        if b > 0.02 {
            let v = (m / a).powf(1.0 / b);
            (v.is_finite() && v > 0.0 && v < 100.0).then_some(v)
        } else {
            None
        }
    };
    SpreadCurve {
        points,
        coeff_a: a,
        exp_b: b,
        nps_at_20ms: at(20.0),
        nps_at_30ms: at(30.0),
        spread_at_frontier: (frontier_nps > 0.0).then(|| a * frontier_nps.powf(b)),
    }
}

fn hand_profile(plays: &[&PlayObservation], ref_ms: i64) -> HandLaneProfile {
    let hand_samples = |get_mad: fn(&PlayObservation) -> Option<f64>| -> Vec<(f64, f64)> {
        plays
            .iter()
            .filter_map(|o| {
                let v = get_mad(o).filter(|v| v.is_finite())?;
                Some((v, recency_weight(o.played_at_ms, ref_ms)))
            })
            .collect()
    };
    let mut l = hand_samples(|o| o.left_mad);
    let mut r = hand_samples(|o| o.right_mad);
    let (weaker_hand, hand_gap_ms, signed_hand_diff_ms) = if l.len() >= 5 && r.len() >= 5 {
        let (ml, mr) = (weighted_quantile(&mut l, 0.5), weighted_quantile(&mut r, 0.5));
        let signed = ml - mr;
        let gap = signed.abs();
        let weaker = (gap >= 1.0).then(|| if signed > 0.0 { "left" } else { "right" }.to_string());
        (weaker, Some(gap), Some(signed))
    } else {
        (None, None, None)
    };
    #[derive(Default)]
    struct LaneTotals {
        weighted_mad: f64,
        weight: f64,
        hits: usize,
    }
    let mut lanes = BTreeMap::<u8, LaneTotals>::new();
    for o in plays {
        let play_weight = recency_weight(o.played_at_ms, ref_ms);
        for &(lane, mad, n) in &o.lane_mads {
            if !mad.is_finite() || n == 0 {
                continue;
            }
            let weight = play_weight * n as f64;
            let totals = lanes.entry(lane).or_default();
            totals.weighted_mad += mad * weight;
            totals.weight += weight;
            totals.hits += n;
        }
    }
    let lane_means: Vec<(u8, f64)> = lanes
        .iter()
        .filter(|(_, totals)| totals.hits >= 50 && totals.weight > 0.0)
        .map(|(&lane, totals)| (lane, totals.weighted_mad / totals.weight))
        .collect();
    let (weakest_lane, lane_gap_ms) = if lane_means.len() >= 2 {
        let worst = lane_means.iter().max_by(|a, b| a.1.total_cmp(&b.1)).copied();
        let med = stats::median(&lane_means.iter().map(|x| x.1).collect::<Vec<_>>());
        match worst {
            Some(w) => (Some(w.0), Some(w.1 - med)),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    HandLaneProfile { weaker_hand, hand_gap_ms, signed_hand_diff_ms, weakest_lane, lane_gap_ms }
}

// ---------------------------------------------------------------------------------------------
// Synthetic players (tests only; shared with planner & diagnostics tests)
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod synth {
    use super::*;
    use crate::chart_profile::synthetic_profile;
    use crate::stats::Rng;

    pub(crate) fn normal(rng: &mut Rng) -> f64 {
        let u1 = rng.next_f64().max(1e-12);
        let u2 = rng.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    #[derive(Clone)]
    pub(crate) struct Player {
        /// True frontier per skillset (ln nps) at day 0.
        pub base: [f64; 8],
        pub improve_per_day: f64,
        pub rate_exp: f64,
        pub slope: f64,
        pub noise_pp: f64,
        /// When true, accuracy is pure noise unrelated to the chart.
        pub pure_noise: bool,
        pub start_ms: i64,
        pub play_every_ms: i64,
        pub rates: Vec<f64>,
        pub long_charts: bool,
        pub burst_charts: bool,
    }

    impl Default for Player {
        fn default() -> Self {
            Player {
                base: [
                    7.0f64.ln(),
                    8.5f64.ln(),
                    9.5f64.ln(),
                    6.0f64.ln(),
                    10.0f64.ln(),
                    6.5f64.ln(),
                    5.5f64.ln(),
                    5.0f64.ln(),
                ],
                improve_per_day: 0.002,
                rate_exp: 1.0,
                slope: 14.0,
                noise_pp: 1.2,
                pure_noise: false,
                start_ms: 1_700_000_000_000,
                play_every_ms: (DAY_MS as i64) / 2,
                rates: vec![0.9, 0.95, 1.0, 1.0, 1.05, 1.1, 1.15, 1.2],
                long_charts: false,
                burst_charts: false,
            }
        }
    }

    pub(crate) const PATTERN_SKILLS: [Skillset; 7] = [
        Skillset::Stream,
        Skillset::Jumpstream,
        Skillset::Handstream,
        Skillset::Jackspeed,
        Skillset::Chordjack,
        Skillset::Technical,
        Skillset::LongNotes,
    ];

    pub(crate) fn generate(n: usize, seed: u64, pl: &Player) -> Vec<PlayObservation> {
        let mut rng = Rng::new(seed);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let t = pl.start_ms + i as i64 * pl.play_every_ms;
            let day = (t - pl.start_ms) as f64 / DAY_MS;
            let truth = |s: Skillset| pl.base[s.index()] + pl.improve_per_day * day;
            let primary = PATTERN_SKILLS[rng.below(7)];
            let secondary = loop {
                let s = PATTERN_SKILLS[rng.below(7)];
                if s != primary {
                    break s;
                }
            };
            let rate = pl.rates[rng.below(pl.rates.len())];
            let rel = 0.28 * normal(&mut rng);
            let p_nps = (truth(primary) + rel - pl.rate_exp * rate.ln()).exp();
            let s_nps = (truth(secondary) + rel - 0.15 - pl.rate_exp * rate.ln()).exp();
            let length_s = if pl.long_charts {
                200.0 + 60.0 * rng.next_f64()
            } else if pl.burst_charts {
                45.0 + 20.0 * rng.next_f64()
            } else {
                80.0 + 140.0 * rng.next_f64()
            };
            let spik = if pl.burst_charts { 3.0 + rng.next_f64() } else { 1.1 + 0.6 * rng.next_f64() };
            let tc = 2.0 * rng.next_f64();
            let profile = synthetic_profile(primary, p_nps, Some((secondary, s_nps, 0.25)), length_s, spik, tc);
            let mut per_skill = [None; 8];
            let (mut num, mut den) = (0.0, 0.0);
            for s in ALL_SKILLSETS {
                let sh = profile.skill_share[s.index()];
                if sh < MIN_ACTIVE_SHARE {
                    continue;
                }
                let d = profile.skill_log_density[s.index()] + pl.rate_exp * rate.ln();
                let a = (96.0 - pl.slope * (d - truth(s)) - 0.8 * tc + 0.6 * normal(&mut rng)).clamp(40.0, 100.0);
                let cnt = (sh * profile.note_count as f64) as usize;
                per_skill[s.index()] = Some((a, cnt.max(1)));
                num += sh * a;
                den += sh;
            }
            let mut acc = (num / den + pl.noise_pp * normal(&mut rng)).clamp(40.0, 100.0);
            if pl.pure_noise {
                acc = 70.0 + 29.0 * rng.next_f64();
                per_skill = [None; 8];
            }
            let real_nps = profile.avg_nps * rate;
            let gd = profile.game_difficulty_1x.map(|g| g * rate.powf(pl.rate_exp) * (0.15 * normal(&mut rng)).exp());
            let total_judgements = profile.note_count.max(1);
            let miss_rate = ((100.0 - acc) / 450.0).clamp(0.0, 0.25);
            let miss_count = (miss_rate * total_judgements as f64).round() as usize;
            out.push(PlayObservation {
                play_id: i as i64 + 1,
                chart_hash: format!("chart-{seed}-{i}"),
                chart_label: format!("Synthetic {i} ({})", primary.label()),
                played_at_ms: t,
                key_count: 4,
                rate,
                mods: 0,
                accuracy: acc,
                centered_accuracy: Some(acc),
                ended_early: false,
                head_mad: 10.0 + 1.6 * real_nps + 1.5 * normal(&mut rng).abs(),
                head_median: 0.0,
                miss_count,
                total_judgements,
                judged_fraction: 1.0,
                profile,
                game_difficulty_at_rate: gd,
                per_skill_acc: per_skill,
                left_mad: Some(18.0 + normal(&mut rng)),
                right_mad: Some(21.0 + normal(&mut rng)),
                lane_mads: vec![(1, 17.0, 100), (2, 19.0, 100), (3, 20.0, 100), (4, 25.0, 100)],
                rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
                sections: Vec::new(),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::synth::*;
    use super::*;

    fn last_ms(obs: &[PlayObservation]) -> i64 {
        obs.iter().map(|o| o.played_at_ms).max().unwrap()
    }

    #[test]
    fn specialist_rewards_accuracy_and_preserves_inactive_mass() {
        let mut ensemble = SpecialistEnsemble::default();
        let prior = ensemble.weights;
        ensemble.update([Some(0.0), None, Some(1.0)], 1.0, 0.01);
        assert_eq!(ensemble.weights[1], prior[1]);
        assert!(ensemble.weights[0] > prior[0]);
        assert!(ensemble.weights[2] < prior[2]);
        assert!((ensemble.weights.iter().sum::<f64>() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn continuous_ensemble_concentrates_after_twenty_consistent_forecasts() {
        let mut ensemble = SpecialistEnsemble::default();
        for _ in 0..20 {
            ensemble.observe_absolute([Some(90.0), Some(91.0), Some(92.0)], 90.0, 12.0);
        }
        let prediction = ensemble.forecast([Some(90.0), Some(91.0), Some(92.0)]).unwrap();
        assert!(prediction < 90.2, "forecast remained too diffuse: {prediction}");
    }

    #[test]
    fn miss_point_is_the_calibrated_integer_median() {
        use crate::chart_profile::synthetic_profile;

        let profile = synthetic_profile(Skillset::Stream, 7.0, None, 120.0, 1.2, 0.5);
        let mut model = build_skill_model(&[], 4, None, 0);
        model.params.aci_miss_log.signed_residuals = vec![-0.4; 24];
        let forecast = forecast_chart(&model.skills, &model.params, 94.0, 94.0, &profile, 1.0, None, 0.0);
        let misses = forecast.misses;

        assert_eq!(misses.point, misses.point.round());
        assert!(misses.point < log_rate_to_misses(misses.location, profile.effective_judgement_count()));
        let mass_below: f64 = misses.distribution.atoms.iter().filter(|(x, _)| *x < misses.point)
            .map(|(_, w)| *w).sum();
        let mass_above: f64 = misses.distribution.atoms.iter().filter(|(x, _)| *x > misses.point)
            .map(|(_, w)| *w).sum();
        assert!(mass_below <= 0.5 && mass_above <= 0.5);
    }

    #[test]
    fn likely_clears_with_large_gaps_are_breakthroughs() {
        assert_eq!(classify_difficulty_zone(90.0, 94.0, 0.54, 0.9), DifficultyZone::Breakthrough);
        assert_eq!(classify_difficulty_zone(80.0, 94.0, 0.54, 0.9), DifficultyZone::Breakthrough);
        assert_eq!(classify_difficulty_zone(90.0, 94.0, 0.44, 0.9), DifficultyZone::Overwhelming);
        assert_eq!(zone_for(80.0, 94.0), DifficultyZone::Overwhelming);
    }

    #[test]
    fn laplace_uncertainty_moderates_survival() {
        let x = [1.0, -1.0];
        let w = [0.0, -4.0];
        let prior = identity();
        let strong = [[100.0, 0.0], [0.0, 100.0]];
        let confident = moderated_logistic(&w, &strong, &x, 0.0);
        let uncertain = moderated_logistic(&w, &prior, &x, 0.0);
        let uncertain_gap = moderated_logistic(&w, &prior, &x, 4.0);
        assert!(0.5 < uncertain_gap && uncertain_gap < uncertain && uncertain < confident);
    }

    #[test]
    fn signed_residuals_produce_asymmetric_intervals_and_native_crps() {
        let calibration = AciState {
            signed_residuals: (0..100).map(|i| if i < 75 { -0.25 } else { 3.0 }).collect(),
            ..AciState::default()
        };
        let distribution = calibration.distribution(50.0, 2.0, |y| y);
        let (lo, hi) = distribution.interval;
        assert!(lo < 50.0 && hi - 50.0 > 3.0 * (50.0 - lo));
        let two_atoms = EmpiricalForecast::new(vec![(0.0, 0.25), (4.0, 0.75)], 0.2);
        assert!((two_atoms.crps(1.0) - 1.75).abs() < 1e-12);
    }

    #[test]
    fn audit_forecasts_match_live_replay_of_identical_prefix() {
        let obs = generate(36, 77, &Player::default());
        let (_, audit) = build_skill_model_with_audit(&obs, 4, None, last_ms(&obs));
        assert!(audit.iter().any(|p| p.survived));
        for point in audit {
            let idx = obs.iter().position(|o| o.play_id == point.play_id).unwrap();
            let play = &obs[idx];
            let model = build_skill_model(&obs[..idx], 4, None, play.played_at_ms);
            let forecast = predict_chart_full(&model, &play.profile, play.rate, play.mods,
                play.game_difficulty_at_rate, model.target_acc, model.current_fatigue_load);
            for (historical, live) in [
                (point.p_clear, forecast.p_clear),
                (point.p_target, forecast.p_target),
                (point.predicted_acc, forecast.predicted_acc),
                (point.centered_predicted_acc, forecast.centered_predicted_acc),
                (point.interval_lo, forecast.interval_lo),
                (point.interval_hi, forecast.interval_hi),
                (point.predicted_misses, forecast.predicted_misses),
                (point.predicted_mad_ms, forecast.predicted_mad_ms),
            ] {
                assert!((historical - live).abs() < 1e-10, "play {idx}: {historical} != {live}");
            }
            assert_eq!(point.zone, forecast.zone);
        }
    }

    #[test]
    fn proper_scoring_penalizes_overly_wide_intervals() {
        // Both intervals cover y = 90.0, but the excessively wide one MUST have a worse (higher) Winkler score.
        let sharp = winkler_score(87.0, 93.0, 90.0, 0.20);
        let wide = winkler_score(60.0, 100.0, 90.0, 0.20);
        assert!(sharp < wide, "sharp {sharp} should beat wide {wide}");
        // Missing the interval by 5 pp gets penalised by (2/0.2)*5 = 50 on top of width.
        let miss = winkler_score(87.0, 93.0, 82.0, 0.20);
        assert!((miss - (6.0 + 50.0)).abs() < 1e-9);
        // Gaussian CRPS is minimized when predicted mean equals actual.
        assert!(gaussian_crps(90.0, 2.0, 90.0) < gaussian_crps(85.0, 2.0, 90.0));
        assert!(gaussian_crps(90.0, 2.0, 90.0) < gaussian_crps(90.0, 10.0, 90.0));
    }

    #[test]
    fn multidimensional_boundaries_separate_strong_stream_from_weak_chordjack() {
        let mut pl = Player::default();
        // Strong at Stream (11 NPS), weak at Chordjack (4.5 NPS).
        pl.base[Skillset::Stream.index()] = 11.0f64.ln();
        pl.base[Skillset::Chordjack.index()] = 4.5f64.ln();
        let obs = generate(140, 77, &pl);
        let model = build_skill_model(&obs, 4, Some(95.0), last_ms(&obs));

        // Same moderate density (7.5 NPS): easy on Stream, overwhelming/breakthrough on Chordjack!
        let stream_chart = crate::chart_profile::synthetic_profile(Skillset::Stream, 7.5, None, 110.0, 1.15, 0.6);
        let cj_chart = crate::chart_profile::synthetic_profile(Skillset::Chordjack, 7.5, None, 110.0, 1.3, 1.2);
        let p_stream = predict_chart(&model, &stream_chart, 1.0, Some(15.0));
        let p_cj = predict_chart(&model, &cj_chart, 1.0, Some(15.0));
        assert!(
            matches!(p_stream.zone, DifficultyZone::Comfort | DifficultyZone::Reinforce),
            "stream should be comfortable, got {:?}",
            p_stream.zone
        );
        assert!(
            matches!(p_cj.zone, DifficultyZone::Breakthrough | DifficultyZone::Overwhelming),
            "chordjack at same rating should be breakthrough/overwhelming, got {:?}",
            p_cj.zone
        );
        assert!(p_stream.centered_predicted_acc > p_cj.centered_predicted_acc + 4.0);
    }

    #[test]
    fn single_outlier_play_does_not_distort_skill_boundaries() {
        let obs = generate(60, 88, &Player::default());
        let base_model = build_skill_model(&obs, 4, Some(95.0), last_ms(&obs));
        let mut with_outlier = obs.clone();
        let mut fluke = with_outlier.last().unwrap().clone();
        fluke.play_id = 999;
        fluke.played_at_ms += 60_000;
        fluke.accuracy = 42.0;
        fluke.centered_accuracy = Some(42.0);
        fluke.per_skill_acc = [None; 8];
        with_outlier.push(fluke);
        let outlier_model = build_skill_model(&with_outlier, 4, Some(95.0), last_ms(&with_outlier));
        let shift = (outlier_model.overall_frontier_nps - base_model.overall_frontier_nps).abs();
        assert!(
            shift < 0.7,
            "one bad play shifted frontier too much: {:.2} -> {:.2}",
            base_model.overall_frontier_nps,
            outlier_model.overall_frontier_nps
        );
    }

    #[test]
    fn survival_model_learns_clear_vs_fail_and_ignores_afk() {
        let mut obs = generate(80, 91, &Player::default());
        for (i, o) in obs.iter_mut().enumerate() {
            if i % 3 == 0 {
                // Hard chart that fails genuinely
                o.profile = crate::chart_profile::synthetic_profile(Skillset::Stream, 16.0, None, 120.0, 1.8, 1.5);
                o.ended_early = true;
                o.accuracy = 62.0;
                o.centered_accuracy = Some(62.0);
                o.total_judgements = 250;
                o.miss_count = 45;
                o.judged_fraction = 0.25;
            } else {
                o.profile = crate::chart_profile::synthetic_profile(Skillset::Stream, 6.0, None, 110.0, 1.15, 0.5);
                o.ended_early = false;
                o.accuracy = 95.5;
                o.centered_accuracy = Some(95.5);
            }
        }
        // Add an AFK quit on an easy chart — must be classified AmbiguousQuit!
        let mut afk = obs[1].clone();
        afk.play_id = 500;
        afk.ended_early = true;
        afk.total_judgements = 30;
        afk.accuracy = 5.0;
        assert_eq!(classify_play_outcome(&afk), PlayOutcomeKind::AmbiguousQuit);
        obs.push(afk);

        let model = build_skill_model(&obs, 4, Some(95.0), last_ms(&obs));
        let easy = crate::chart_profile::synthetic_profile(Skillset::Stream, 6.0, None, 110.0, 1.15, 0.5);
        let hard = crate::chart_profile::synthetic_profile(Skillset::Stream, 16.0, None, 120.0, 1.8, 1.5);
        let pe = predict_chart(&model, &easy, 1.0, None);
        let ph = predict_chart(&model, &hard, 1.0, None);
        assert!(pe.p_clear > 0.75, "easy p_clear={}", pe.p_clear);
        assert!(ph.p_clear < 0.35, "hard p_clear={}", ph.p_clear);
        assert!(model.calibration.survival.beats_base_rate);
    }

    #[test]
    fn recent_improvement_after_long_gap_is_not_anchored_to_old_plays() {
        let now = Player::default().start_ms;
        let old = now - 65 * DAY_MS as i64;
        let mut obs = generate(42, 81, &Player::default());
        for (i, o) in obs.iter_mut().enumerate() {
            let (at, nps, acc) = if i < 30 { (old, 2.5, 90.0) } else { (now, 6.5, 95.0) };
            o.played_at_ms = at;
            o.rate = 1.0;
            o.profile = crate::chart_profile::synthetic_profile(Skillset::Stream, nps, None, 120.0, 1.2, 1.0);
            o.profile.skill_share[Skillset::Stamina.index()] = 0.0;
            o.accuracy = acc;
            o.centered_accuracy = Some(acc);
            o.per_skill_acc = [None; 8];
            o.game_difficulty_at_rate = None;
        }
        let model = build_skill_model(&obs, 4, Some(94.0), now);
        assert!(model.overall_frontier_nps > 5.0, "frontier: {}", model.overall_frontier_nps);
        assert!(adaptive_target(&obs) > 94.5);
    }

    #[test]
    fn constant_timing_offset_does_not_crush_mechanical_frontier() {
        let mut obs = generate(25, 82, &Player::default());
        for o in &mut obs {
            o.rate = 1.0;
            o.profile = crate::chart_profile::synthetic_profile(Skillset::Stream, 6.5, None, 120.0, 1.2, 1.0);
            o.profile.skill_share[Skillset::Stamina.index()] = 0.0;
            o.accuracy = 80.0;
            o.centered_accuracy = Some(94.0);
            o.head_median = -35.0;
            o.per_skill_acc = [None; 8];
            o.per_skill_acc[Skillset::Stream.index()] = Some((80.0, 600));
            o.game_difficulty_at_rate = None;
        }
        let model = build_skill_model(&obs, 4, None, last_ms(&obs));
        let pred = predict_chart(&model, &obs[0].profile, 1.0, None);
        assert!((5.8..=7.0).contains(&model.overall_frontier_nps), "frontier: {}", model.overall_frontier_nps);
        assert!((pred.predicted_acc - 80.0).abs() < 2.0, "{pred:?}");
        assert!(pred.interval_lo <= 80.0 && pred.interval_hi >= 80.0, "{pred:?}");
        assert!((pred.centered_predicted_acc - 94.0).abs() < 2.0, "{pred:?}");
        assert!(matches!(pred.zone, DifficultyZone::RazorsEdge | DifficultyZone::Reinforce | DifficultyZone::Comfort), "{pred:?}");
    }

    #[test]
    fn adaptive_audit_uses_only_prior_plays() {
        let mut obs = generate(20, 83, &Player::default());
        for o in &mut obs {
            o.centered_accuracy = Some((o.accuracy + 8.0).min(100.0));
        }
        let (_, prefix) = build_skill_model_with_audit(&obs[..10], 4, None, obs[9].played_at_ms);
        obs[9].centered_accuracy = Some(70.0);
        for o in &mut obs[10..] {
            o.accuracy = 99.0;
            o.centered_accuracy = Some(99.0);
        }
        let (_, full) = build_skill_model_with_audit(&obs, 4, None, last_ms(&obs));
        for (a, b) in prefix.iter().zip(full.iter()) {
            assert_eq!(a.play_id, b.play_id);
            assert_eq!(a.predicted_acc, b.predicted_acc);
            assert_eq!(a.centered_predicted_acc, b.centered_predicted_acc);
            assert_eq!(a.interval_lo, b.interval_lo);
            assert_eq!(a.interval_hi, b.interval_hi);
            assert_eq!(a.p_clear, b.p_clear);
            assert_eq!(a.predicted_mad_ms, b.predicted_mad_ms);
            assert_eq!(a.predicted_misses, b.predicted_misses);
            assert_eq!(a.p_target, b.p_target);
        }
    }

    fn mae(points: &[PredictionAuditPoint]) -> f64 {
        points.iter().map(|p| p.error_pp.abs()).sum::<f64>() / points.len() as f64
    }

    #[test]
    fn normal_cdf_is_accurate() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-7);
        assert!((normal_cdf(Z80) - 0.9).abs() < 1e-5);
        assert!((normal_cdf(-1.959964) - 0.025).abs() < 1e-5);
    }

    #[test]
    fn adaptive_target_scales_with_level() {
        let mut obs = generate(30, 1, &Player::default());
        for o in &mut obs {
            o.accuracy = 85.0;
            o.centered_accuracy = Some(85.0);
        }
        assert!((adaptive_target(&obs) - 88.75).abs() < 1e-9);
        for o in &mut obs {
            o.accuracy = 94.0;
            o.centered_accuracy = Some(94.0);
        }
        assert!((adaptive_target(&obs) - 95.2).abs() < 1e-9);
        for o in &mut obs {
            o.accuracy = 99.5;
            o.centered_accuracy = Some(99.5);
        }
        let t = adaptive_target(&obs);
        assert!((97.5..=98.5).contains(&t));
    }

    #[test]
    fn empty_history_gives_honest_defaults() {
        let m = build_skill_model(&[], 4, None, 0);
        assert_eq!(m.n_plays, 0);
        assert_eq!(m.calibration.status, CalibrationStatus::InsufficientData);
        assert!(!m.is_rusty);
        let prof = crate::chart_profile::synthetic_profile(Skillset::Stream, 7.0, None, 120.0, 1.2, 0.5);
        let p = predict_chart(&m, &prof, 1.0, None);
        assert!(p.uncertainty_pp >= 8.0);
        assert!(p.interval_lo < p.predicted_acc && p.predicted_acc < p.interval_hi);
        assert_eq!(p.confidence_level, EvidenceLevel::InsufficientEvidence);
    }

    #[test]
    fn synthetic_improving_player_is_learned_and_audited() {
        let pl = Player { improve_per_day: 0.005, ..Player::default() };
        let obs = generate(160, 42, &pl);
        let (m, audit) = build_skill_model_with_audit(&obs, 4, Some(96.0), last_ms(&obs) + 3_600_000);
        let c = &m.calibration;
        assert_eq!(audit.len(), c.n_evaluated);
        assert!(c.n_evaluated >= 150);
        let early = mae(&audit[..20]);
        let late = mae(&audit[audit.len() - 50..]);
        assert!(late < early, "late {late:.2} should beat early {early:.2}");
        assert!(c.mae_trend_pp.unwrap() < 0.0);
        assert!(c.beats_naive, "{}", c.verdict);
        assert!(c.skill_vs_naive_gain_pp > 1.0);
        assert!(c.weight_skill > 0.5);
        assert!(c.beats_game_diff);
        assert!((0.68..=0.92).contains(&c.interval_80_coverage), "coverage {}", c.interval_80_coverage);
        assert!(c.winkler_80_pp < c.baseline_mean_winkler_pp, "winkler {} vs naive {}", c.winkler_80_pp, c.baseline_mean_winkler_pp);
        assert_eq!(c.status, CalibrationStatus::Calibrated);
        assert!(c.brier_score < 0.25);
        assert!(c.recent_points.len() <= RECENT_POINTS);
        assert!(c.unfamiliar_audit.n_evaluated >= 150);
    }

    #[test]
    fn pure_noise_player_is_flagged_uncertain_not_overfitted() {
        let pl = Player { pure_noise: true, ..Player::default() };
        let obs = generate(90, 17, &pl);
        let m = build_skill_model(&obs, 4, Some(95.0), last_ms(&obs));
        assert!(!m.calibration.beats_naive, "pure-noise paired gain {:?}, CI lower {:?}",
            m.calibration.metrics[0].paired_naive_gain, m.calibration.metrics[0].paired_naive_ci_lo);
        assert_eq!(m.calibration.status, CalibrationStatus::Uncertain);
    }
}
