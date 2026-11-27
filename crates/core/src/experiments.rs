//! Evidence and controlled follow-up experiments derived from local play history.

pub use crate::model::EvidenceLevel;
use crate::patterns::TAG_META;
use crate::planner::{CandidateChart, gd_at};
use crate::skill_model::{DifficultyZone, PlayerSkillModel, predict_chart, predict_chart_full};
use crate::stats::{Rng, linreg, median, quantile_sorted, sd, sorted};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceClaim {
    pub key: String,
    pub level: EvidenceLevel,
    pub title: String,
    pub summary: String,
    pub evidence: String,
    pub action_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperimentKind {
    MirrorHandAsymmetry,
    SpeedRushingVsOffset,
    RatePatternIsolation,
    PredictionDiscrepancyProbe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperimentStatus {
    Proposed,
    InProgress,
    Confirmed,
    Refuted,
    Inconclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentPlayInput {
    pub play_id: i64,
    pub chart_hash: String,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub key_count: u8,
    pub rate: f64,
    pub mods: i64,
    pub is_mirror: bool,
    pub accuracy: f64,
    pub centered_accuracy: Option<f64>,
    pub ended_early: bool,
    pub head_median: f64,
    pub head_mad: f64,
    pub left_mad: Option<f64>,
    pub right_mad: Option<f64>,
    pub avg_nps: f64,
    pub game_offset_ms: Option<i64>,
    pub scroll_speed: Option<i64>,
    /// `(pattern_key, mad_ms, rest_mad_ms, n_hits)`.
    pub pattern_mads: Vec<(String, f64, f64, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentTargetChart {
    pub md5: String,
    pub chart_id: Option<i64>,
    pub map_id: Option<i64>,
    pub mapset_id: Option<i64>,
    pub title: String,
    pub difficulty_name: String,
    pub instruction: String,
    pub mod_required: String,
    pub rate: f64,
    pub has_control_play: bool,
    pub has_test_play: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentOutcomeBranch {
    pub condition: String,
    pub interpretation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentReport {
    pub id: String,
    pub kind: ExperimentKind,
    pub status: ExperimentStatus,
    pub evidence_level: EvidenceLevel,
    pub title: String,
    pub observed: String,
    pub hypothesis: String,
    pub protocol: String,
    pub controls_note: String,
    pub branches: Vec<ExperimentOutcomeBranch>,
    pub verdict: String,
    /// Matched chart pairs, or the play count in a controlled density sitting.
    pub pairs_completed: usize,
    pub pairs_target: usize,
    pub effect_estimate: Option<f64>,
    pub effect_unit: Option<String>,
    pub confound_warnings: Vec<String>,
    pub target_charts: Vec<ExperimentTargetChart>,
    #[serde(default)]
    pub e_value: Option<f64>,
    #[serde(default = "evidence_threshold")]
    pub e_threshold: f64,
    #[serde(default)]
    pub exact_paired_p: Option<f64>,
    #[serde(default)]
    pub evidence_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperimentSuite {
    pub claims: Vec<EvidenceClaim>,
    pub experiments: Vec<ExperimentReport>,
    /// The hand whose timing stayed looser in the Mirror crossover ("left" or "right").
    pub confirmed_weaker_hand: Option<String>,
    /// The hand gap followed the chart layout under Mirror.
    pub refuted_hand_weakness: bool,
    /// MD5s for the native RhythmSync Experiments playlist.
    pub playlist_md5s: Vec<String>,
}

// Use the skill model's 30-day recency timescale for experiment triggers.
const RECENT_MS: i64 = 30 * 86_400_000;
const SITTING_GAP_MS: i64 = 90 * 60_000;
const CROSSOVER_TARGET: usize = 3;
const DENSITY_TARGET: usize = 4;

fn evidence_threshold() -> f64 {
    20.0
}

/// Fixed-stake e-process for clipped contrasts with conditional null mean zero
/// (or nonpositive for the directional test).
pub fn sequential_e_value(contrasts: &[f64], clip_scale: f64, two_sided: bool) -> f64 {
    if !clip_scale.is_finite() || clip_scale <= 0.0 {
        return 1.0;
    }
    let (mut positive, mut negative) = (0.0_f64, 0.0_f64);
    for &contrast in contrasts.iter().filter(|d| d.is_finite()) {
        let stake = 0.5 * (contrast / clip_scale).clamp(-1.0, 1.0);
        positive += stake.ln_1p();
        if two_sided {
            negative += (-stake).ln_1p();
        }
    }
    let log_e = if two_sided {
        let peak = positive.max(negative);
        let gap = (positive - negative).abs();
        let correction = if gap < 40.0 { (-gap).exp().ln_1p() } else { 0.0 };
        peak + correction - std::f64::consts::LN_2
    } else {
        positive
    };
    if log_e >= f64::MAX.ln() {
        f64::MAX
    } else if log_e <= f64::MIN_POSITIVE.ln() {
        f64::MIN_POSITIVE
    } else {
        log_e.exp()
    }
}

/// Two-sided sign-flip comparison. Large samples use a seeded Monte Carlo
/// estimate with the observed assignment included in the reference draws.
pub fn exact_paired_sign_flip_p(contrasts: &[f64]) -> Option<f64> {
    let n = contrasts.len();
    if n == 0 || contrasts.iter().any(|d| !d.is_finite()) {
        return None;
    }
    // Rescale only when necessary to keep the sum finite.
    let limit = f64::MAX / (2.0 * n as f64);
    let scale = contrasts.iter().fold(1.0_f64, |s, d| s.max(d.abs() / limit));
    let contrasts: Vec<_> = contrasts.iter().map(|d| d / scale).collect();
    let cutoff = contrasts.iter().sum::<f64>().abs() - 1e-12 / scale;
    if n <= 16 {
        let total = 1 << n;
        let extreme = (0..total).filter(|mask| {
            let sum: f64 = contrasts.iter().enumerate().map(|(i, d)| {
                if mask & (1 << i) == 0 { *d } else { -*d }
            }).sum();
            sum.abs() >= cutoff
        }).count();
        return Some(extreme as f64 / total as f64);
    }
    const DRAWS: usize = 4096;
    let mut rng = Rng::new(0x6a09_e667_f3bc_c909);
    let extreme = (0..DRAWS).filter(|_| {
        let sum: f64 = contrasts.iter().map(|d| {
            if rng.next_u64() & 1 == 0 { *d } else { -*d }
        }).sum();
        sum.abs() >= cutoff
    }).count();
    Some((extreme + 1) as f64 / (DRAWS + 1) as f64)
}

fn observational_evidence(
    contrasts: impl Iterator<Item = f64>,
    clip_scale: f64,
    two_sided: bool,
) -> (Option<f64>, Option<f64>, String) {
    let contrasts: Vec<_> = contrasts.filter(|d| d.is_finite()).collect();
    if contrasts.is_empty() {
        return (None, None, "Waiting for matched observations.".into());
    }
    let e = sequential_e_value(&contrasts, clip_scale, two_sided);
    let note = if e >= evidence_threshold() {
        "The evidence factor reached 20. These observational pairs remain descriptive unless the sequential test assumptions hold."
    } else {
        "These observational pairs are descriptive. The evidence factor is below 20."
    };
    (Some(e), exact_paired_sign_flip_p(&contrasts), note.into())
}

/// Evaluate the selected key mode and recommend the remaining controlled plays.
pub fn evaluate_experiments(
    plays: &[ExperimentPlayInput],
    model: &PlayerSkillModel,
    candidates: &[CandidateChart],
    now_ms: i64,
) -> ExperimentSuite {
    let matching: Vec<_> = plays
        .iter()
        .filter(|p| p.key_count == model.key_count)
        .collect();
    let mut completed: Vec<_> = matching
        .iter()
        .copied()
        .filter(|p| !p.ended_early)
        .collect();
    completed.sort_by_key(|p| (p.played_at_ms, p.play_id));
    let recent: Vec<_> = completed
        .iter()
        .copied()
        .filter(|p| (now_ms.saturating_sub(RECENT_MS)..=now_ms).contains(&p.played_at_ms))
        .collect();
    let mut library = BTreeMap::new();
    for chart in candidates
        .iter()
        .filter(|c| c.profile.key_count == model.key_count && c.user_pref >= 0 && !c.md5.is_empty())
    {
        library
            .entry(chart.md5.to_ascii_lowercase())
            .or_insert(chart);
    }

    let mut claims = vec![EvidenceClaim {
        key: "global_skill_percentile".into(),
        level: EvidenceLevel::InsufficientEvidence,
        title: "Global skill percentile is unknown".into(),
        summary: "RhythmSync is offline and has no Quaver playerbase distribution for estimating your global skill percentile.".into(),
        evidence: "Replays describe your own play history.".into(),
        action_hint: None,
    }];
    claims.extend(hand_measurement(&completed));
    let density_observation = density_observation(&completed);
    let has_density_observation = density_observation.is_some();
    claims.extend(density_observation);
    claims.extend(stretch_completion(&matching, model, &library));

    let mut experiments = Vec::new();
    let mut confirmed_weaker_hand = None;
    let mut refuted_hand_weakness = false;
    let hand_pairs = mirror_pairs(&completed);
    if !hand_pairs.is_empty()
        || model.hand_profile.weaker_hand.is_some()
        || model.hand_profile.hand_gap_ms.is_some_and(|gap| gap >= 1.5)
    {
        let report = mirror_experiment(&completed, &hand_pairs, model, &library);
        let unconfounded = report.confound_warnings.is_empty();
        if unconfounded && report.status == ExperimentStatus::Confirmed {
            confirmed_weaker_hand = report.effect_estimate.map(|gap| {
                if gap > 0.0 {
                    "left".into()
                } else {
                    "right".into()
                }
            });
        }
        refuted_hand_weakness = unconfounded && report.status == ExperimentStatus::Refuted;
        experiments.push(report);
    }
    let recent_bias = median(&recent.iter().map(|p| p.head_median).collect::<Vec<_>>());
    if has_density_observation || recent_bias.abs() >= 12.0 {
        experiments.push(speed_experiment(
            &completed,
            recent_bias,
            has_density_observation,
            model,
            &library,
        ));
    }
    if let Some((pattern, n, excess)) = recurring_pattern(&recent) {
        experiments.push(rate_experiment(&completed, pattern, n, excess, &library));
    }
    if let Some(disc_exp) = discrepancy_probe_experiment(&completed, model, &library) {
        experiments.push(disc_exp);
    }

    let mut seen = HashSet::new();
    let playlist_md5s = experiments
        .iter()
        .filter(|r| active(r.status))
        .flat_map(|r| &r.target_charts)
        .filter(|c| seen.insert(c.md5.to_ascii_lowercase()))
        .map(|c| c.md5.clone())
        .collect();
    claims.extend(experiments.iter().map(|report| EvidenceClaim {
        key: report.id.clone(),
        level: report.evidence_level,
        title: report.title.clone(),
        summary: if active(report.status) {
            report.hypothesis.clone()
        } else {
            report.verdict.clone()
        },
        evidence: report.observed.clone(),
        action_hint: active(report.status).then(|| report.protocol.clone()),
    }));
    ExperimentSuite {
        claims,
        experiments,
        confirmed_weaker_hand,
        refuted_hand_weakness,
        playlist_md5s,
    }
}

type Library<'a> = BTreeMap<String, &'a CandidateChart>;

fn active(status: ExperimentStatus) -> bool {
    matches!(
        status,
        ExperimentStatus::Proposed | ExperimentStatus::InProgress
    )
}

fn evidence_level(status: ExperimentStatus) -> EvidenceLevel {
    match status {
        ExperimentStatus::Proposed | ExperimentStatus::InProgress => {
            EvidenceLevel::TestableHypothesis
        }
        ExperimentStatus::Confirmed | ExperimentStatus::Refuted => {
            EvidenceLevel::SupportedObservation
        }
        ExperimentStatus::Inconclusive => EvidenceLevel::InsufficientEvidence,
    }
}

fn valid_spread(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

fn hand_spreads(play: &ExperimentPlayInput) -> Option<(f64, f64)> {
    let (left, right) = (play.left_mad?, play.right_mad?);
    (valid_spread(left) && valid_spread(right)).then_some((left, right))
}

fn hand_measurement(plays: &[&ExperimentPlayInput]) -> Option<EvidenceClaim> {
    let (left, right): (Vec<_>, Vec<_>) = plays.iter().filter_map(|p| hand_spreads(p)).unzip();
    (left.len() >= 5).then(|| EvidenceClaim {
        key: "hand_timing_spread".into(),
        level: EvidenceLevel::VerifiedMeasurement,
        title: "Timing spread by hand".into(),
        summary: format!(
            "Left-hand spread {:.1} ms vs right-hand {:.1} ms across {} plays.",
            median(&left),
            median(&right),
            left.len()
        ),
        evidence:
            "Median per-play timing MAD for each hand, using plays with measurements on both hands."
                .into(),
        action_hint: None,
    })
}

fn density(play: &ExperimentPlayInput) -> f64 {
    play.avg_nps * play.rate
}

fn timing_at_density(play: &ExperimentPlayInput) -> Option<(f64, f64)> {
    let nps = density(play);
    (play.rate > 0.0 && nps.is_finite() && nps > 0.0 && play.head_median.is_finite())
        .then_some((nps, play.head_median))
}

fn density_observation(plays: &[&ExperimentPlayInput]) -> Option<EvidenceClaim> {
    let (nps, bias): (Vec<_>, Vec<_>) = plays.iter().filter_map(|p| timing_at_density(p)).unzip();
    if nps.len() < 8 {
        return None;
    }
    let slope = linreg(&nps, &bias)?.slope;
    let r = slope * sd(&nps) / sd(&bias);
    if !r.is_finite() || slope.abs() < 2.0 || r.abs() < 0.40 {
        return None;
    }
    let ordered = sorted(&nps);
    let q25 = quantile_sorted(&ordered, 0.25);
    let q75 = quantile_sorted(&ordered, 0.75);
    let group_bias = |include: &dyn Fn(f64) -> bool| {
        median(
            &nps.iter()
                .zip(&bias)
                .filter_map(|(&nps, &bias)| include(nps).then_some(bias))
                .collect::<Vec<_>>(),
        )
    };
    let low = group_bias(&|nps| nps <= q25);
    let high = group_bias(&|nps| nps >= q75);
    ((high - low).abs() >= 6.0).then(|| EvidenceClaim {
        key: "density_timing_shift".into(),
        level: EvidenceLevel::SupportedObservation,
        title: "Timing shifts with chart density".into(),
        summary: format!("Median timing shifts from {low:+.1} ms at lower density to {high:+.1} ms at higher density."),
        evidence: format!("{} completed plays, slope {slope:+.2} ms/NPS, r = {r:.2}. Low density ≤ {q25:.1} NPS and high density ≥ {q75:.1} NPS.", nps.len()),
        action_hint: Some("Compare charts of different densities in one sitting at fixed settings.".into()),
    })
}

fn zone(model: &PlayerSkillModel, chart: &CandidateChart, rate: f64) -> DifficultyZone {
    predict_chart(
        model,
        &chart.profile,
        rate,
        gd_at(chart, rate, model.params.rate_exponent),
    )
    .zone
}

fn stretch_completion(
    plays: &[&ExperimentPlayInput],
    model: &PlayerSkillModel,
    candidates: &Library<'_>,
) -> Option<EvidenceClaim> {
    let frontier = model.overall_frontier_nps;
    if !frontier.is_finite() || frontier <= 0.0 {
        return None;
    }
    let (mut attempts, mut completed) = (0, 0);
    for play in plays.iter().filter(|p| p.rate.is_finite() && p.rate > 0.0) {
        let stretch = candidates
            .get(&play.chart_hash.to_ascii_lowercase())
            .map_or_else(
                || {
                    let nps = density(play);
                    nps.is_finite() && nps > frontier
                },
                |chart| {
                    matches!(
                        zone(model, chart, play.rate),
                        DifficultyZone::Breakthrough | DifficultyZone::Overwhelming
                    )
                },
            );
        if stretch {
            attempts += 1;
            completed += usize::from(!play.ended_early);
        }
    }
    (attempts >= 4 && completed * 2 < attempts).then(|| EvidenceClaim {
        key: "stretch_chart_completion".into(),
        level: EvidenceLevel::InsufficientEvidence,
        title: "Limited evidence from stretch attempts".into(),
        summary: "Quitting stretch charts above your current frontier leaves too little evidence to identify a specific weakness.".into(),
        evidence: format!("{completed} of {attempts} attempts on stretch charts were completed."),
        action_hint: None,
    })
}

fn branch(condition: &str, interpretation: &str) -> ExperimentOutcomeBranch {
    ExperimentOutcomeBranch {
        condition: condition.into(),
        interpretation: interpretation.into(),
    }
}

fn target_chart(
    chart: &CandidateChart,
    instruction: &str,
    mod_required: &str,
    rate: f64,
    (has_control_play, has_test_play): (bool, bool),
) -> ExperimentTargetChart {
    ExperimentTargetChart {
        md5: chart.md5.clone(),
        chart_id: chart.chart_id,
        map_id: chart.map_id,
        mapset_id: chart.mapset_id,
        title: chart.title.clone(),
        difficulty_name: chart.difficulty_name.clone(),
        instruction: instruction.into(),
        mod_required: mod_required.into(),
        rate,
        has_control_play,
        has_test_play,
    }
}

fn rate_bucket(rate: f64) -> i32 {
    (rate * 20.0).round() as i32
}

fn is_standard_rate(rate: f64) -> bool {
    (rate - 1.0).abs() < 0.001
}

struct MirrorPair {
    chart_hash: String,
    hand_effect: f64,
    pattern_effect: f64,
    // Equal timestamps leave the actual play order unknown.
    mirror_after_normal: Option<bool>,
    controls_missing: bool,
    latest_played_at_ms: i64,
}

fn mirror_pairs(plays: &[&ExperimentPlayInput]) -> Vec<MirrorPair> {
    // Group by (chart_hash, rate_bucket, non_mirror_mods, game_offset_ms, scroll_speed) so a
    // later play with different settings cannot overwrite an earlier compatible pair, and then
    // retain at most ONE pair per chart_hash (latest compatible pair) so one chart can never
    // satisfy the three-chart protocol on its own.
    let mut groups = BTreeMap::<_, [Option<&ExperimentPlayInput>; 2]>::new();
    for &play in plays.iter().filter(|p| {
        !p.chart_hash.is_empty() && p.rate.is_finite() && p.rate > 0.0 && hand_spreads(p).is_some()
    }) {
        let other_mods = play.mods & !crate::quaver::mods::MIRROR;
        let key = (
            play.chart_hash.to_ascii_lowercase(),
            rate_bucket(play.rate),
            other_mods,
            play.game_offset_ms,
            play.scroll_speed,
        );
        groups.entry(key).or_default()[usize::from(play.is_mirror)] = Some(play);
    }
    let mut per_chart = BTreeMap::<String, MirrorPair>::new();
    for ((chart_hash, _, _, offset, scroll), [normal, mirror]) in groups {
        let (Some(normal), Some(mirror)) = (normal, mirror) else { continue };
        let Some((normal_left, normal_right)) = hand_spreads(normal) else { continue };
        let Some((mirror_left, mirror_right)) = hand_spreads(mirror) else { continue };
        let d_norm = normal_left - normal_right;
        let d_mirr = mirror_left - mirror_right;
        let latest = normal.played_at_ms.max(mirror.played_at_ms);
        let pair = MirrorPair {
            chart_hash: chart_hash.clone(),
            hand_effect: 0.5 * d_norm + 0.5 * d_mirr,
            pattern_effect: 0.5 * d_norm - 0.5 * d_mirr,
            mirror_after_normal: (mirror.played_at_ms != normal.played_at_ms)
                .then_some(mirror.played_at_ms > normal.played_at_ms),
            controls_missing: offset.is_none() || scroll.is_none(),
            latest_played_at_ms: latest,
        };
        match per_chart.get(&chart_hash) {
            Some(prev) if prev.latest_played_at_ms > latest => {}
            _ => {
                per_chart.insert(chart_hash, pair);
            }
        }
    }
    per_chart.into_values().collect()
}

fn mirror_experiment(
    plays: &[&ExperimentPlayInput],
    pairs: &[MirrorPair],
    model: &PlayerSkillModel,
    candidates: &Library<'_>,
) -> ExperimentReport {
    use ExperimentStatus::*;
    let n = pairs.len();
    let hand = median(&pairs.iter().map(|p| p.hand_effect).collect::<Vec<_>>());
    let pattern = median(&pairs.iter().map(|p| p.pattern_effect).collect::<Vec<_>>());
    let same_hand = pairs
        .iter()
        .filter(|pair| pair.hand_effect * hand > 0.0)
        .count();
    let status = match n {
        0 => Proposed,
        1..CROSSOVER_TARGET => InProgress,
        _ if hand.abs() >= 1.5
            && hand.abs() > pattern.abs()
            && same_hand >= (n * 2).div_ceil(3) =>
        {
            Confirmed
        }
        _ if pattern.abs() >= 1.5 && pattern.abs() >= hand.abs() && hand.abs() < 1.5 => Refuted,
        _ => Inconclusive,
    };
    let observed = if n > 0 {
        format!(
            "{n} matched pairs. Median hand effect {hand:+.1} ms, median chart-layout effect {pattern:+.1} ms."
        )
    } else if let Some(gap) = model.hand_profile.hand_gap_ms.filter(|g| g.is_finite()) {
        format!("The player model estimates a {gap:.1} ms hand timing spread gap.")
    } else {
        "The player model flags a hand timing difference.".into()
    };
    let verdict = match status {
        Confirmed => {
            let hand_label = if hand > 0.0 { "Left" } else { "Right" };
            format!(
                "{hand_label}-hand timing stayed looser after the notes were flipped ({:.1} ms median hand effect).",
                hand.abs()
            )
        }
        Refuted => {
            "The timing gap flipped hands under Mirror, supporting a chart layout effect.".into()
        }
        Inconclusive => {
            "The paired results do not establish a consistent hand or chart layout effect.".into()
        }
        _ => format!(
            "Complete {} more matched charts to test the hand timing gap.",
            CROSSOVER_TARGET - n
        ),
    };
    let mut confound_warnings = Vec::new();
    if n >= 2 {
        let known_orders: Vec<bool> = pairs.iter().filter_map(|p| p.mirror_after_normal).collect();
        if known_orders.is_empty() {
            confound_warnings.push(
                "Play order could not be verified because paired timestamps were equal. Alternate Normal-first and Mirror-first across charts.".into(),
            );
        } else if known_orders.iter().all(|&o| o == known_orders[0]) {
            let condition = if known_orders[0] {
                "Mirror followed Normal"
            } else {
                "Normal followed Mirror"
            };
            confound_warnings.push(format!(
                "{condition} in every known-order pair. Familiarity or play order may influence the result."
            ));
        }
    }
    if pairs.iter().any(|p| p.controls_missing) {
        confound_warnings.push(
            "One or more paired runs lacked recorded offset or scroll-speed metadata, so setup equivalence could not be verified.".into(),
        );
    }
    let (e_value, exact_paired_p, evidence_note) = if status == Refuted {
        let (ev, p, note) =
            observational_evidence(pairs.iter().map(|p| 2.0 * p.pattern_effect), 6.0, true);
        let note = if note.is_empty() { note } else { format!("Chart-layout contrast: {note}") };
        (ev, p, note)
    } else {
        let (ev, p, note) =
            observational_evidence(pairs.iter().map(|p| 2.0 * p.hand_effect), 6.0, true);
        let note = if note.is_empty() { note } else { format!("Hand-asymmetry contrast: {note}") };
        (ev, p, note)
    };
    let level = if !confound_warnings.is_empty() && matches!(status, Confirmed | Refuted) {
        EvidenceLevel::TestableHypothesis
    } else {
        evidence_level(status)
    };
    ExperimentReport {
        id: "mirror_hand_asymmetry".into(),
        kind: ExperimentKind::MirrorHandAsymmetry,
        status,
        evidence_level: level,
        title: "Mirror hand timing crossover".into(),
        observed,
        hypothesis: "If the difference follows the hand, the same hand will have looser timing in Normal and Mirror.".into(),
        protocol: "Complete three charts with Mirror off and on at the same rate on each chart.".into(),
        controls_note: "Keep the rate, offset, scroll speed and other mods fixed. Alternate Normal-first and Mirror-first across charts to reduce order effects.".into(),
        branches: vec![
            branch("The same hand stays looser", "Supports a hand timing asymmetry."),
            branch("The looser hand flips with the notes", "Supports a chart layout effect."),
            branch("Neither effect is consistent", "The comparison is inconclusive."),
        ],
        verdict,
        pairs_completed: n,
        pairs_target: CROSSOVER_TARGET,
        effect_estimate: hand.is_finite().then_some(hand),
        effect_unit: Some("ms".into()),
        confound_warnings,
        target_charts: if active(status) { mirror_targets(plays, pairs, model, candidates) } else { Vec::new() },
        e_value,
        e_threshold: evidence_threshold(),
        exact_paired_p,
        evidence_note,
    }
}

fn mirror_targets(
    plays: &[&ExperimentPlayInput],
    pairs: &[MirrorPair],
    model: &PlayerSkillModel,
    candidates: &Library<'_>,
) -> Vec<ExperimentTargetChart> {
    let completed_charts: HashSet<&str> = pairs.iter().map(|p| p.chart_hash.as_str()).collect();
    let mut history = BTreeMap::<_, [bool; 2]>::new();
    for play in plays
        .iter()
        .filter(|p| is_standard_rate(p.rate) && hand_spreads(p).is_some())
    {
        history
            .entry(play.chart_hash.to_ascii_lowercase())
            .or_default()[usize::from(play.is_mirror)] = true;
    }
    let mut available: Vec<_> = candidates
        .iter()
        .filter_map(|(md5, &chart)| {
            if completed_charts.contains(md5.as_str())
                || !matches!(
                    zone(model, chart, 1.0),
                    DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge
                )
            {
                return None;
            }
            let [normal, mirror] = history.get(md5).copied().unwrap_or_default();
            // If both sides were played previously under incompatible settings (not in completed_charts),
            // keep the chart eligible and mark only the latest side as present so the user can re-pair cleanly.
            let (normal, mirror) = if normal && mirror { (true, false) } else { (normal, mirror) };
            let hand_load = (chart.profile.left_hand_load - chart.profile.right_hand_load).abs();
            Some((chart, normal, mirror, hand_load >= 0.04))
        })
        .collect();
    available.sort_by_key(|&(_, normal, mirror, imbalanced)| (!normal, !mirror, !imbalanced));
    let mut patterns = HashSet::new();
    let mut targets = Vec::new();
    let mut mirror_first = false;
    for (chart, normal, mirror, imbalanced) in available {
        let layout = (
            chart.profile.primary_skill,
            chart.profile.top_patterns.first().map(|(key, _)| key),
        );
        if !patterns.insert(layout) && !imbalanced {
            continue;
        }
        let (instruction, mods) = match (normal, mirror) {
            (true, _) => (
                "Play at 1.0x with Mirror enabled. You already have a Normal run.",
                "Mirror",
            ),
            (_, true) => (
                "Play at 1.0x with Mirror disabled. You already have a Mirror run.",
                "Normal",
            ),
            _ => {
                mirror_first = !mirror_first;
                if mirror_first {
                    (
                        "Play at 1.0x with Mirror enabled, then repeat with Mirror disabled.",
                        "Mirror, then Normal",
                    )
                } else {
                    (
                        "Play at 1.0x with Mirror disabled, then repeat with Mirror enabled.",
                        "Normal, then Mirror",
                    )
                }
            }
        };
        targets.push(target_chart(
            chart,
            instruction,
            mods,
            1.0,
            (normal, mirror),
        ));
        if targets.len() == 4 {
            break;
        }
    }
    targets
}

struct DensitySitting {
    n: usize,
    shift: f64,
    overall_bias: f64,
}

fn controlled_sittings(plays: &[&ExperimentPlayInput]) -> Vec<DensitySitting> {
    plays
        .chunk_by(|a, b| {
            b.played_at_ms.saturating_sub(a.played_at_ms) <= SITTING_GAP_MS
                && (a.game_offset_ms, a.scroll_speed) == (b.game_offset_ms, b.scroll_speed)
        })
        .filter_map(|sitting| {
            let first = sitting.first()?;
            // Unknown settings cannot verify that offset and scroll speed stayed fixed.
            first.game_offset_ms?;
            first.scroll_speed?;
            let mut by_density: Vec<_> = sitting
                .iter()
                .filter_map(|p| timing_at_density(p))
                .collect();
            if by_density.len() < DENSITY_TARGET {
                return None;
            }
            by_density.sort_by(|a, b| a.0.total_cmp(&b.0));
            let n = by_density.len();
            if by_density[n - 1].0 - by_density[0].0 < 2.0 {
                return None;
            }
            let bias: Vec<_> = by_density.into_iter().map(|(_, offset)| offset).collect();
            let half = n / 2;
            Some(DensitySitting {
                n,
                shift: median(&bias[n - half..]) - median(&bias[..half]),
                overall_bias: median(&bias),
            })
        })
        .collect()
}

fn speed_experiment(
    plays: &[&ExperimentPlayInput],
    recent_bias: f64,
    has_density_observation: bool,
    model: &PlayerSkillModel,
    candidates: &Library<'_>,
) -> ExperimentReport {
    use ExperimentStatus::*;
    let sittings = controlled_sittings(plays);
    let largest_sitting = sittings.iter().map(|s| s.n).max().unwrap_or(0);
    let rushing: Vec<_> = sittings.iter().filter(|s| s.shift <= -8.0).collect();
    let flat: Vec<_> = sittings
        .iter()
        .filter(|s| s.shift.abs() <= 4.0 && s.overall_bias.abs() >= 10.0)
        .collect();
    let status = if rushing.len() >= 2 || rushing.iter().any(|s| s.n >= 6) {
        Confirmed
    } else if !flat.is_empty() {
        Refuted
    } else if !rushing.is_empty() {
        InProgress
    } else if sittings.is_empty() {
        Proposed
    } else {
        Inconclusive
    };
    let shifts: Vec<_> = match status {
        Confirmed | InProgress => rushing.iter().map(|s| s.shift).collect(),
        Refuted => flat.iter().map(|s| s.shift).collect(),
        _ => sittings.iter().map(|s| s.shift).collect(),
    };
    let shift = median(&shifts);
    let observed = if !sittings.is_empty() {
        format!(
            "{} controlled sittings. Median timing change from lower to higher density in the assessed sittings was {shift:+.1} ms.",
            sittings.len()
        )
    } else if has_density_observation {
        "Completed plays show a density-dependent timing shift across charts.".into()
    } else {
        format!("Median timing bias across recent completed plays is {recent_bias:+.1} ms.")
    };
    let verdict = match status {
        Confirmed => format!("Timing moved earlier as density rose at fixed settings ({shift:+.1} ms median shift), supporting density-triggered rushing."),
        Refuted => "Timing bias stayed similar across densities at fixed settings, consistent with a constant offset or latency. Calibration Lab can help check it.".into(),
        Inconclusive => "Controlled plays did not show a clear rushing effect or a stable timing bias.".into(),
        InProgress => "One short sitting showed earlier timing at higher density. Repeat the test in another sitting.".into(),
        Proposed => "Complete at least four plays covering a 2.0 NPS range in one sitting at fixed settings.".into(),
    };
    let confound_warnings = if !rushing.is_empty() && !flat.is_empty() {
        vec!["Some controlled sittings show earlier timing at higher density, while others show a stable bias.".into()]
    } else {
        Vec::new()
    };
    let (e_value, exact_paired_p, evidence_note) =
        observational_evidence(sittings.iter().map(|s| -s.shift), 12.0, false);
    ExperimentReport {
        id: "speed_rushing_vs_offset".into(),
        kind: ExperimentKind::SpeedRushingVsOffset,
        status,
        evidence_level: evidence_level(status),
        title: "Density rushing versus constant offset".into(),
        observed,
        hypothesis: "If higher density causes rushing, timing will move earlier as chart density rises at fixed settings.".into(),
        protocol: "Play two lower-density Comfort charts and two higher-density Push charts at 1.0x in one sitting.".into(),
        controls_note: "Keep game offset and scroll speed fixed, span at least 2.0 NPS, and alternate lower and higher density to reduce fatigue and order effects.".into(),
        branches: vec![
            branch("Timing moves at least 8 ms earlier on denser charts", "Repeat in a second sitting or complete at least six plays in one sitting to support a rushing effect."),
            branch("The shift is at most 4 ms with at least 10 ms of overall bias", "A constant offset or latency is consistent with the result. Check it in Calibration Lab."),
            branch("Neither result holds", "The controlled runs leave the cause unresolved."),
        ],
        verdict,
        pairs_completed: largest_sitting,
        pairs_target: DENSITY_TARGET,
        effect_estimate: shift.is_finite().then_some(shift),
        effect_unit: Some("ms".into()),
        confound_warnings,
        target_charts: if active(status) { speed_targets(model, candidates) } else { Vec::new() },
        e_value,
        e_threshold: evidence_threshold(),
        exact_paired_p,
        evidence_note,
    }
}

fn speed_targets(model: &PlayerSkillModel, candidates: &Library<'_>) -> Vec<ExperimentTargetChart> {
    let mut low = Vec::new();
    let mut high = Vec::new();
    for &chart in candidates
        .values()
        .filter(|c| c.profile.avg_nps.is_finite() && c.profile.avg_nps > 0.0)
    {
        match zone(model, chart, 1.0) {
            DifficultyZone::Comfort | DifficultyZone::Reinforce => low.push(chart),
            DifficultyZone::RazorsEdge => high.push(chart),
            _ => {}
        }
    }
    low.sort_by(|a, b| a.profile.avg_nps.total_cmp(&b.profile.avg_nps));
    // Avoid picking trivially easy beginner charts as the low-density anchor when
    // appropriately leveled Comfort/Reinforce charts exist.
    let diff_floor = model.typical_clear_diff.map(|d| d * 0.45);
    let nps_floor = model.typical_clear_nps.max(model.overall_frontier_nps) * 0.52;
    let non_trivial_low: Vec<_> = low
        .iter()
        .copied()
        .filter(|c| {
            let gd_ok = match (diff_floor, gd_at(c, 1.0, model.params.rate_exponent)) {
                (Some(f), Some(g)) => g >= f,
                _ => true,
            };
            gd_ok && c.profile.avg_nps >= nps_floor
        })
        .collect();
    let low = if non_trivial_low.len() >= 2 { non_trivial_low } else { low };
    high.sort_by(|a, b| b.profile.avg_nps.total_cmp(&a.profile.avg_nps));
    let mut targets = Vec::new();
    for i in 0..2 {
        for (chart, density_label) in [
            (low.get(i), "lower-density"),
            (high.get(i), "higher-density"),
        ] {
            if let Some(chart) = chart {
                let instruction = format!(
                    "Play this {density_label} chart at 1.0x in the same sitting, keeping offset and scroll speed fixed."
                );
                targets.push(target_chart(
                    chart,
                    &instruction,
                    "1.0x (same offset)",
                    1.0,
                    (false, false),
                ));
            }
        }
    }
    targets
}

fn pattern_key(key: &str) -> &str {
    key.strip_prefix("pattern:").unwrap_or(key)
}

fn patterns(play: &ExperimentPlayInput) -> impl Iterator<Item = (&str, f64, usize)> {
    play.pattern_mads
        .iter()
        .filter_map(|(key, mad, rest, n_hits)| {
            (!key.is_empty() && *n_hits > 0 && valid_spread(*mad) && valid_spread(*rest))
                .then(|| (pattern_key(key), mad - rest, *n_hits))
        })
}

fn recurring_pattern<'a>(recent: &[&'a ExperimentPlayInput]) -> Option<(&'a str, usize, f64)> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for play in recent {
        let mut seen = HashSet::new();
        for (key, excess, _) in patterns(play) {
            if excess >= 4.0 && seen.insert(key) {
                groups.entry(key).or_default().push(excess);
            }
        }
    }
    groups
        .into_iter()
        .filter(|(_, gaps)| gaps.len() >= 4)
        .map(|(key, gaps)| (key, gaps.len(), median(&gaps)))
        .max_by(|a, b| {
            a.2.total_cmp(&b.2)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| b.0.cmp(a.0))
        })
}

#[derive(Clone, Copy)]
struct PatternRun {
    excess: f64,
    hits: usize,
    at: (i64, i64),
}

// Each chart keeps the latest play for each rate condition and Mirror state.
type PatternHistory = BTreeMap<String, [[Option<PatternRun>; 2]; 2]>;

fn pattern_history(plays: &[&ExperimentPlayInput], pattern: &str) -> PatternHistory {
    let mut history = PatternHistory::new();
    for play in plays.iter().filter(|p| !p.chart_hash.is_empty()) {
        let slow = (0.75..=0.92).contains(&play.rate);
        if !slow && !is_standard_rate(play.rate) {
            continue;
        }
        if let Some((_, excess, hits)) = patterns(play).find(|(key, _, _)| *key == pattern) {
            history
                .entry(play.chart_hash.to_ascii_lowercase())
                .or_default()[usize::from(play.is_mirror)][usize::from(slow)] = Some(PatternRun {
                excess,
                hits,
                at: (play.played_at_ms, play.play_id),
            });
        }
    }
    history
}

fn rate_experiment(
    plays: &[&ExperimentPlayInput],
    key: &str,
    recent_plays: usize,
    recent_excess: f64,
    candidates: &Library<'_>,
) -> ExperimentReport {
    use ExperimentStatus::*;
    let label = TAG_META
        .iter()
        .find(|tag| tag.key == key)
        .map_or(key, |tag| tag.label);
    let history = pattern_history(plays, key);
    let mut standard_excesses = Vec::new();
    let mut slower_excesses = Vec::new();
    for states in history.values() {
        let pair = states
            .iter()
            .filter_map(|&[standard, slow]| Some((standard?, slow?)))
            .max_by_key(|(standard, slow)| standard.at.max(slow.at));
        if let Some((standard, slow)) = pair {
            standard_excesses.push(standard.excess);
            slower_excesses.push(slow.excess);
        }
    }
    let n = standard_excesses.len();
    let standard_excess = median(&standard_excesses);
    let slower_excess = median(&slower_excesses);
    let drop = (standard_excess > 0.0).then(|| (standard_excess - slower_excess) / standard_excess);
    let percent_drop = drop
        .map(|drop| drop * 100.0)
        .filter(|drop| drop.is_finite());
    let status = match n {
        0 => Proposed,
        1..CROSSOVER_TARGET => InProgress,
        _ if percent_drop.is_some_and(|drop| drop >= 40.0) => Confirmed,
        _ if slower_excess >= 3.0 => Refuted,
        _ => Inconclusive,
    };
    let mut observed = format!(
        "{label} had a median {recent_excess:.1} ms of excess timing spread across {recent_plays} recent plays with at least 4.0 ms of excess."
    );
    if n > 0 {
        observed.push_str(&format!(" Across {n} matched charts, median excess at 1.0x was {standard_excess:.1} ms and at the slower rate it was {slower_excess:.1} ms."));
    }
    let verdict = match status {
        Confirmed => format!(
            "Median excess spread on {label} fell from {standard_excess:.1} ms to {slower_excess:.1} ms at slower rates, supporting a speed threshold."
        ),
        Refuted => format!(
            "At slower rates, {label} still had {slower_excess:.1} ms of median excess spread, consistent with difficulty coordinating or reading the pattern."
        ),
        Inconclusive => {
            "The paired rates did not show a strong reduction or a persistent spread gap.".into()
        }
        _ => format!(
            "Complete {} more matched charts to compare spread at 1.0x and the slower rate.",
            CROSSOVER_TARGET - n
        ),
    };
    let (e_value, exact_paired_p, evidence_note) = observational_evidence(
        standard_excesses.iter().zip(&slower_excesses).map(|(fast, slow)| fast - slow),
        8.0,
        false,
    );
    ExperimentReport {
        id: format!("rate_pattern_isolation:{key}"),
        kind: ExperimentKind::RatePatternIsolation,
        status,
        evidence_level: evidence_level(status),
        title: format!("Rate test for {label}"),
        observed,
        hypothesis: format!("If speed drives the timing difficulty on {label}, slowing down should reduce its excess spread relative to the rest of each chart."),
        protocol: "Replay three familiar charts rich in the pattern at 0.85x–0.90x and compare each with its 1.0x run.".into(),
        controls_note: "Keep Mirror state, other mods, game offset and scroll speed fixed between rates.".into(),
        branches: vec![
            branch("Excess spread drops by at least 40% at slower rates", "Supports a speed threshold for this pattern."),
            branch("At least 3 ms of excess spread remains without a 40% drop", "Coordination or reading difficulty is still plausible at the lower speed."),
            branch("Neither threshold is reached", "The matched rates leave the cause unresolved."),
        ],
        verdict,
        pairs_completed: n,
        pairs_target: CROSSOVER_TARGET,
        effect_estimate: percent_drop,
        effect_unit: Some("%".into()),
        confound_warnings: Vec::new(),
        target_charts: if active(status) { rate_targets(&history, key, label, candidates) } else { Vec::new() },
        e_value,
        e_threshold: evidence_threshold(),
        exact_paired_p,
        evidence_note,
    }
}

fn rate_targets(
    history: &PatternHistory,
    key: &str,
    label: &str,
    candidates: &Library<'_>,
) -> Vec<ExperimentTargetChart> {
    let mut options: Vec<_> = history
        .iter()
        .filter_map(|(md5, states)| {
            if states
                .iter()
                .any(|[standard, slow]| standard.is_some() && slow.is_some())
            {
                return None;
            }
            let (orientation, run) = states
                .iter()
                .enumerate()
                .filter_map(|(i, [standard, _])| {
                    standard.filter(|run| run.excess > 0.0).map(|run| (i, run))
                })
                .max_by_key(|(_, run)| (run.hits, run.at))?;
            let chart = *candidates.get(md5)?;
            let share = chart
                .profile
                .top_patterns
                .iter()
                .find(|(tag, _)| pattern_key(tag) == key)
                .map_or(0.0, |(_, share)| *share);
            Some((chart, orientation != 0, share, run.hits))
        })
        .collect();
    options.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| b.3.cmp(&a.3)));
    options.into_iter().take(CROSSOVER_TARGET).map(|(chart, mirror, _, _)| {
        let (mode, mods) = if mirror { ("enabled", "0.85x with Mirror") } else { ("disabled", "0.85x") };
        let instruction = format!("Replay at 0.85x with Mirror {mode} and the same settings as your 1.0x run to compare {label}.");
        target_chart(chart, &instruction, mods, 0.85, (true, false))
    }).collect()
}

/// Trigger a controlled unfamiliar-chart probe when a specific skillset shows systematic
/// prediction discrepancy (e.g. consistently beating or trailing model expectations).
type RecoveryPair<'a> = (&'a CandidateChart, &'a CandidateChart, bool);

fn matched_recovery_pair<'a>(
    model: &PlayerSkillModel,
    candidates: &[&'a CandidateChart],
    max_priority: usize,
    priority: impl Fn(&CandidateChart, &CandidateChart) -> usize,
) -> Option<RecoveryPair<'a>> {
    let mut pool: Vec<_> = candidates.iter().filter_map(|&chart| {
        let prediction = predict_chart(
            model, &chart.profile, 1.0, gd_at(chart, 1.0, model.params.rate_exponent),
        );
        let deficit = crate::chart_profile::skiba_peak_deficit(&chart.profile, 1.0, model.overall_frontier_nps);
        (prediction.centered_predicted_acc.is_finite()
            && prediction.p_clear.is_finite() && deficit.is_finite())
            .then_some((chart, prediction, deficit))
    }).collect();
    pool.sort_by(|a, b| a.1.centered_predicted_acc.total_cmp(&b.1.centered_predicted_acc));
    let mut best_pair = None;
    for tolerance in [1.0, 1.5, 2.0] {
        let mut best = None;
        for (i, (a, pa, da)) in pool.iter().enumerate() {
            for (b, pb, db) in &pool[i + 1..] {
                if pb.centered_predicted_acc - pa.centered_predicted_acc > 2.5 * tolerance {
                    break;
                }
                let within = |a: f64, b: f64, fraction: f64| {
                    (a - b).abs() <= a.min(b) * fraction * tolerance
                };
                if a.profile.primary_skill != b.profile.primary_skill
                    || a.md5.eq_ignore_ascii_case(&b.md5)
                    || (pa.p_clear - pb.p_clear).abs() > 0.12 * tolerance
                    || !within(a.profile.peak_nps, b.profile.peak_nps, 0.25)
                    || !within(a.profile.length_s(), b.profile.length_s(), 0.30)
                {
                    continue;
                }
                let contrast = (da - db).abs();
                if contrast > 0.0 {
                    let (low, high) = if da < db { (*a, *b) } else { (*b, *a) };
                    let rank = (priority(low, high), contrast);
                    if best.as_ref().is_none_or(|&(current, _, _)| rank > current) {
                        best = Some((rank, low, high));
                    }
                }
            }
        }
        if let Some(((progress, _), low, high)) = best
            && best_pair.is_none_or(|(previous, _)| progress > previous)
        {
            best_pair = Some((progress, (low, high, tolerance > 1.0)));
            if progress == max_priority {
                break;
            }
        }
    }
    best_pair.map(|(_, pair)| pair)
}

#[derive(Default)]
struct RecoveryRuns<'a> {
    first: Option<&'a ExperimentPlayInput>,
    by_settings: BTreeMap<(i64, i64, i64), &'a ExperimentPlayInput>,
}

fn recovery_pair_plays<'a>(
    low: Option<&RecoveryRuns<'a>>,
    high: Option<&RecoveryRuns<'a>>,
) -> [Option<&'a ExperimentPlayInput>; 2] {
    let order = |p: &ExperimentPlayInput| (p.played_at_ms, p.play_id);
    if let (Some(low), Some(high)) = (low, high)
        && let Some((a, b)) = low.by_settings.iter()
            .filter_map(|(settings, &a)| Some((a, *high.by_settings.get(settings)?)))
            .min_by_key(|&(a, b)| order(a).max(order(b)))
    {
        return [Some(a), Some(b)];
    }

    let baseline = [low, high].into_iter().enumerate().filter_map(|(side, runs)| {
        let runs = runs?;
        let recorded = runs.by_settings.values().copied().min_by_key(|p| order(p));
        Some((side, recorded.or(runs.first)?, recorded.is_some()))
    }).min_by_key(|&(_, play, recorded)| (!recorded, order(play)));
    let mut matched = [None, None];
    if let Some((side, play, _)) = baseline {
        matched[side] = Some(play);
    }
    matched
}

fn discrepancy_probe_experiment(
    plays: &[&ExperimentPlayInput],
    model: &PlayerSkillModel,
    candidates: &Library<'_>,
) -> Option<ExperimentReport> {
    let worst = model
        .calibration
        .by_archetype
        .iter()
        .filter(|a| a.n_evaluated >= 4 && a.signed_bias_pp.is_finite() && a.signed_bias_pp.abs() >= 2.5)
        .max_by(|a, b| a.signed_bias_pp.abs().total_cmp(&b.signed_bias_pp.abs()))?;

    let mut runs_by_chart = BTreeMap::<&str, RecoveryRuns<'_>>::new();
    for &play in plays.iter().filter(|p| {
        !p.ended_early && is_standard_rate(p.rate) && !p.is_mirror
            && !crate::quaver::mods::has_mirror(p.mods) && p.accuracy.is_finite()
    }) {
        let Some(chart) = candidates.get(&play.chart_hash.to_ascii_lowercase()) else { continue };
        if chart.profile.primary_skill != worst.skill {
            continue;
        }
        let runs = runs_by_chart.entry(&chart.md5).or_default();
        // Completed inputs are chronological. Use the first score at each setting,
        // so additional attempts cannot improve the selected score retroactively.
        runs.first.get_or_insert(play);
        if let (Some(offset), Some(scroll)) = (play.game_offset_ms, play.scroll_speed) {
            runs.by_settings.entry((offset, scroll, play.mods)).or_insert(play);
        }
    }
    let runs = |chart: &CandidateChart| runs_by_chart.get(chart.md5.as_str());
    let pool: Vec<&CandidateChart> = candidates
        .values()
        .filter(|c| {
            c.profile.primary_skill == worst.skill
                && (runs(c).is_some() || (c.times_played == 0 && matches!(
                    zone(model, c, 1.0),
                    DifficultyZone::Reinforce | DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough
                )))
        })
        .copied()
        .collect();
    let matched_plays = |low: &CandidateChart, high: &CandidateChart| recovery_pair_plays(runs(low), runs(high));
    let (low, high, relaxed) = matched_recovery_pair(model, &pool, runs_by_chart.len().min(2), |low, high| {
        matched_plays(low, high).into_iter().flatten().count()
    })?;
    let matched = matched_plays(low, high);
    let residual = |chart: &CandidateChart, play: &ExperimentPlayInput| {
        let predicted = predict_chart_full(
            model, &chart.profile, 1.0, play.mods,
            gd_at(chart, 1.0, model.params.rate_exponent), model.target_acc, model.current_fatigue_load,
        );
        play.accuracy - predicted.predicted_acc
    };
    let residuals = match matched {
        [Some(a), Some(b)] => Some((residual(low, a), residual(high, b))),
        _ => None,
    };
    let effect = residuals.map(|(low, high)| high - low);
    use ExperimentStatus::*;
    let (status, verdict) = match effect {
        Some(d) if d <= -2.5 => (Confirmed, format!("The higher-load chart's accuracy residual was {:.1} pp lower, consistent with sensitivity to sustained load.", -d)),
        Some(d) if d.abs() <= 1.5 => (Refuted, format!("Forecast errors were within {:.1} pp of each other. If the bias persists, check the skillset-wide prior.", d.abs())),
        Some(d) => (Inconclusive, format!("The higher-load residual minus the lower-load residual was {d:+.1} pp. This pair did not resolve the sustained-load hypothesis.")),
        None if matched.iter().any(Option::is_some) => (InProgress, "Complete the other load condition with matching mods, offset and scroll speed.".into()),
        None => (Proposed, "Compare the matched charts to check whether forecast error tracks sustained load.".into()),
    };
    let reference = matched.into_iter().flatten().next();
    let targets: Vec<_> = [
        (low, "First-read control with lower modelled sustained load."),
        (high, "Matched first-read probe with higher modelled sustained load."),
    ]
        .into_iter()
        .zip(matched)
        .filter_map(|((chart, instruction), play)| {
            play.is_none().then(|| {
                let (instruction, mods) = if let Some(reference) = reference {
                    let mods = crate::quaver::mods::mod_names(reference.mods).join(", ");
                    let instruction = match (reference.game_offset_ms, reference.scroll_speed) {
                        (Some(offset), Some(scroll)) => format!("{instruction} Use the completed chart's settings ({offset} ms offset, scroll speed {scroll})."),
                        _ => format!("{instruction} Record offset and scroll speed so the two runs can be matched."),
                    };
                    (instruction, mods)
                } else {
                    (instruction.into(), String::new())
                };
                let mods = if mods.is_empty() { "Normal" } else { &mods };
                target_chart(chart, &instruction, mods, 1.0, (false, false))
            })
        })
        .collect();

    let skill_label = worst.label.to_lowercase();
    let outperformed = worst.signed_bias_pp > 0.0;
    let direction = if outperformed { "outperformed" } else { "underperformed" };
    let mut observed = format!(
        "Across {} evaluated {skill_label} plays, actual accuracy {direction} predictions by {:.1} pp on average (MAE {:.1} pp).",
        worst.n_evaluated, worst.signed_bias_pp.abs(), worst.mae_pp
    );
    if let Some((low, high)) = residuals {
        observed.push_str(&format!(" Matched accuracy residuals were {low:+.1} pp at lower load and {high:+.1} pp at higher load."));
    }
    Some(ExperimentReport {
        id: format!("prediction_discrepancy:{}", worst.skill.key()),
        kind: ExperimentKind::PredictionDiscrepancyProbe,
        status,
        evidence_level: EvidenceLevel::TestableHypothesis,
        title: format!("Prediction calibration probe for {skill_label}"),
        observed,
        hypothesis: if outperformed {
            format!(
                "Either your transferable {skill_label} ability has outgrown the current prior, or recovery structure and familiarity lifted recent scores."
            )
        } else {
            format!(
                "Either {skill_label} demands a stricter personal penalty than average density predicts, or sustained low-recovery sections are driving extra errors."
            )
        },
        protocol: format!(
            "Compare two matched {skill_label} charts at 1.0x with Mirror off and fixed mods, offset and scroll speed. Prefer first reads."
        ),
        controls_note: "Both charts share the primary skill and are matched on forecast accuracy, clear chance, peak NPS and duration.".into(),
        branches: vec![
            branch(
                "Error persists across both sustained-load conditions",
                "Supports recalibrating your personal skillset frontier for this archetype.",
            ),
            branch(
                "Error appears mainly on the higher-load chart",
                "Supports sensitivity to sustained pressure.",
            ),
            branch(
                "Unfamiliar charts match predictions closely",
                "The earlier forecast discrepancy did not recur in this pair.",
            ),
        ],
        verdict,
        pairs_completed: usize::from(effect.is_some()),
        pairs_target: 1,
        effect_estimate: effect,
        effect_unit: Some("pp".into()),
        confound_warnings: if relaxed {
            vec!["The catalog needed wider matching tolerances. Differences between the charts could influence the result.".into()]
        } else {
            Vec::new()
        },
        target_charts: targets,
        e_value: None,
        e_threshold: evidence_threshold(),
        exact_paired_p: None,
        evidence_note: if effect.is_some() {
            "This is a descriptive comparison of one matched pair. Residuals use the current model and may reflect plays used to fit it."
        } else {
            "The historical forecast gap motivates this probe. A matched result is still pending."
        }.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_profile::{Skillset, synthetic_profile};
    use crate::quaver::mods::MIRROR;
    use crate::skill_model::{build_skill_model, synth};

    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn paired_sequential_and_randomization_evidence() {
        assert_eq!(sequential_e_value(&[], 6.0, true), 1.0);
        assert_eq!(sequential_e_value(&[0.0; 8], 6.0, true), 1.0);
        assert_eq!(exact_paired_sign_flip_p(&[0.0; 8]), Some(1.0));
        let strong = [12.0; 8];
        for n in 1..=strong.len() {
            assert!(sequential_e_value(&strong[..n], 6.0, false)
                > sequential_e_value(&strong[..n - 1], 6.0, false));
        }
        assert!(sequential_e_value(&strong, 6.0, false) >= 20.0);
        assert_eq!(exact_paired_sign_flip_p(&strong), Some(2.0 / 256.0));
        assert!(sequential_e_value(&strong, 6.0, true) < 20.0);
        assert!(sequential_e_value(&[12.0; 10], 6.0, true) >= 20.0);
        assert_eq!(sequential_e_value(&[12.0; 2048], 6.0, true), f64::MAX);
        assert_eq!(sequential_e_value(&[-12.0; 2048], 6.0, false), f64::MIN_POSITIVE);
        assert_eq!(exact_paired_sign_flip_p(&[0.0; 17]), Some(1.0));
    }

    #[test]
    fn recovery_probe_prefers_a_matched_skiba_contrast() {
        let model = build_skill_model(&[], 4, None, NOW);
        let mut low = candidate("low", 8.0);
        let mut high = candidate("high", 8.0);
        let mut unmatched = candidate("unmatched", 18.0);
        low.profile.density_bins_2s = vec![8.0];
        high.profile.density_bins_2s = vec![8.0; 5];
        unmatched.profile.density_bins_2s = vec![18.0; 20];
        let pool = [&low, &unmatched, &high];
        let (a, b, relaxed) = matched_recovery_pair(&model, &pool, 0, |_, _| 0).unwrap();
        assert_eq!((a.md5.as_str(), b.md5.as_str()), ("low", "high"));
        assert!(!relaxed);
    }

    #[test]
    fn discrepancy_probe_tracks_matched_plays_and_grades_the_residual_contrast() {
        let mut model = build_skill_model(&[], 4, None, NOW);
        model.calibration.by_archetype = vec![crate::skill_model::ArchetypeCalibration {
            skill: Skillset::Jackspeed,
            label: "Jackspeed".into(),
            n_evaluated: 8,
            mae_pp: 4.0,
            signed_bias_pp: -4.0,
            coverage_80: 0.75,
            winkler_80: 8.0,
            mad_mae_ms: 3.0,
            miss_mae: 4.0,
            clear_rate: 0.9,
        }];
        let frontier = 3.0;
        model.overall_frontier_nps = frontier;
        let mut low = candidate("low", frontier);
        let mut high = candidate("high", frontier);
        low.profile.density_bins_2s = vec![frontier * 1.2];
        high.profile.density_bins_2s = vec![frontier * 1.2; 5];
        assert!(matches!(zone(&model, &low, 1.0), DifficultyZone::Reinforce | DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough), "test chart zone: {:?}", zone(&model, &low, 1.0));
        assert!(matched_recovery_pair(&model, &[&low, &high], 0, |_, _| 0).is_some());
        let proposed = evaluate_experiments(&[], &model, &[low.clone(), high.clone()], NOW);
        let probe = report(&proposed, ExperimentKind::PredictionDiscrepancyProbe);
        assert_eq!(probe.status, ExperimentStatus::Proposed);
        assert_eq!(probe.target_charts.len(), 2);

        let mut low_play = play(1, "LOW");
        low_play.accuracy = predict_chart(&model, &low.profile, 1.0, None).predicted_acc - 3.0;
        low.times_played = 1;
        let mut high_play = play(2, "high");
        let high_prediction = predict_chart(&model, &high.profile, 1.0, None).predicted_acc;
        high_play.accuracy = high_prediction - 7.0;
        high_play.scroll_speed = Some(35);

        for plays in [std::slice::from_ref(&low_play), &[low_play.clone(), high_play.clone()]] {
            let suite = evaluate_experiments(plays, &model, &[low.clone(), high.clone()], NOW);
            let probe = report(&suite, ExperimentKind::PredictionDiscrepancyProbe);
            assert_eq!(probe.status, ExperimentStatus::InProgress);
            assert_eq!(probe.pairs_completed, 0);
            assert_eq!(probe.target_charts.len(), 1);
            assert_eq!(probe.target_charts[0].md5, "high");
        }

        high.times_played = 1;
        high_play.scroll_speed = low_play.scroll_speed;
        for (high_residual, expected) in [
            (-7.0, ExperimentStatus::Confirmed),
            (-3.5, ExperimentStatus::Refuted),
            (-5.0, ExperimentStatus::Inconclusive),
        ] {
            high_play.accuracy = high_prediction + high_residual;
            let suite = evaluate_experiments(
                &[low_play.clone(), high_play.clone()], &model, &[low.clone(), high.clone()], NOW,
            );
            let probe = report(&suite, ExperimentKind::PredictionDiscrepancyProbe);
            assert_eq!(probe.status, expected);
            assert_eq!(probe.pairs_completed, 1);
            assert_eq!(probe.evidence_level, EvidenceLevel::TestableHypothesis);
            assert!((probe.effect_estimate.unwrap() - (high_residual + 3.0)).abs() < 1e-9);
            assert!(probe.target_charts.is_empty());
        }
    }

    fn play(id: i64, chart: &str) -> ExperimentPlayInput {
        ExperimentPlayInput {
            play_id: id,
            chart_hash: chart.into(),
            chart_label: chart.into(),
            played_at_ms: NOW - 60_000_000 + id * 60_000,
            key_count: 4,
            rate: 1.0,
            mods: 0,
            is_mirror: false,
            accuracy: 96.0,
            centered_accuracy: None,
            ended_early: false,
            head_median: 0.0,
            head_mad: 20.0,
            left_mad: Some(24.0),
            right_mad: Some(24.0),
            avg_nps: 6.0,
            game_offset_ms: Some(0),
            scroll_speed: Some(30),
            pattern_mads: Vec::new(),
        }
    }

    fn evaluate(plays: &[ExperimentPlayInput]) -> ExperimentSuite {
        evaluate_experiments(plays, &build_skill_model(&[], 4, None, NOW), &[], NOW)
    }

    fn candidate(md5: &str, nps: f64) -> CandidateChart {
        let mut profile = synthetic_profile(Skillset::Jackspeed, nps, None, 70.0, 1.0, 1.0);
        profile.left_hand_load = 0.55;
        profile.right_hand_load = 0.45;
        profile.top_patterns = vec![("minijack".into(), 0.45)];
        CandidateChart {
            md5: md5.into(),
            chart_id: None,
            map_id: None,
            mapset_id: None,
            title: md5.into(),
            artist: String::new(),
            difficulty_name: "Hard".into(),
            creator: String::new(),
            background_path: None,
            profile,
            difficulties_by_rate: Vec::new(),
            times_played: 0,
            last_played_ms: None,
            best_acc: None,
            clean_clears_at_1x: 0,
            user_pref: 0,
        }
    }

    fn report(suite: &ExperimentSuite, kind: ExperimentKind) -> &ExperimentReport {
        suite
            .experiments
            .iter()
            .find(|r| r.kind == kind)
            .expect("expected experiment")
    }

    fn mirror_plays(flips: bool, balanced_order: bool) -> Vec<ExperimentPlayInput> {
        let mut plays = Vec::new();
        for i in 0..3 {
            let swap = i64::from(balanced_order && i == 1);
            let mut normal = play(2 * i + swap, &format!("Chart-{i}"));
            normal.left_mad = Some(30.0);
            let mut mirror = play(2 * i + 1 - swap, &format!("chart-{i}"));
            mirror.is_mirror = true;
            mirror.mods = MIRROR;
            if flips {
                mirror.right_mad = Some(30.0);
            } else {
                mirror.left_mad = Some(30.0);
            }
            plays.extend([mirror, normal]);
        }
        plays
    }

    #[test]
    fn mirror_experiment_confirms_true_left_hand_weakness() {
        let mut plays = mirror_plays(false, true);
        let mut incomplete = play(30, "Chart-0");
        incomplete.ended_early = true;
        incomplete.left_mad = Some(2.0);
        plays.push(incomplete);
        let mut wrong_keys = play(31, "chart-0");
        wrong_keys.key_count = 7;
        wrong_keys.left_mad = Some(2.0);
        plays.push(wrong_keys);
        let suite = evaluate(&plays);
        let report = report(&suite, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(report.status, ExperimentStatus::Confirmed);
        assert_eq!(report.evidence_level, EvidenceLevel::SupportedObservation);
        assert_eq!(report.pairs_completed, 3);
        assert_eq!(report.effect_estimate, Some(6.0));
        assert_eq!(suite.confirmed_weaker_hand.as_deref(), Some("left"));
        assert!(!suite.refuted_hand_weakness);
        assert!(
            suite
                .claims
                .iter()
                .any(|c| c.level == EvidenceLevel::VerifiedMeasurement
                    && c.summary.contains("30.0")
                    && c.summary.contains("24.0")
                    && c.summary.contains("6 plays"))
        );
        assert!(report.confound_warnings.is_empty());
    }

    #[test]
    fn mirror_experiment_refutes_chart_pattern_bias() {
        let suite = evaluate(&mirror_plays(true, true));
        let report = report(&suite, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(report.status, ExperimentStatus::Refuted);
        assert!(suite.refuted_hand_weakness);
        assert_eq!(suite.confirmed_weaker_hand, None);
        assert!(report.evidence_note.contains("Chart-layout contrast"));
    }

    #[test]
    fn mirror_experiment_rejects_mismatched_settings_and_blocks_confounded_planner_override() {
        // 1. Mismatched offset or scroll speed or non-Mirror mod must not form a valid pair,
        //    and a chart whose sides had mismatched offsets must remain actionable in target_charts.
        let mut mismatched = mirror_plays(false, true);
        mismatched[0].game_offset_ms = Some(15); // mirror of Chart-0 has different offset
        mismatched[2].scroll_speed = Some(25); // mirror of Chart-1 has different scroll speed
        mismatched[4].mods |= crate::quaver::mods::NO_LN; // Chart-2 has NoLN mismatch
        let mut model_with_gap = build_skill_model(&[], 4, None, NOW);
        model_with_gap.hand_profile.hand_gap_ms = Some(3.0);
        let c0 = candidate("chart-0", 2.0);
        let suite_mis = evaluate_experiments(&mismatched, &model_with_gap, &[c0], NOW);
        let rep_mis = report(&suite_mis, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(rep_mis.pairs_completed, 0);
        assert_eq!(suite_mis.confirmed_weaker_hand, None);
        assert!(rep_mis.target_charts.iter().any(|t| t.md5 == "chart-0"));

        // 2. Repeating the SAME chart under 3 different mod combos must count as only 1 chart pair.
        let mut same_chart = Vec::new();
        for (idx, extra_mod) in [0i64, crate::quaver::mods::NO_LN, 1i64 << 45].into_iter().enumerate() {
            let i = idx as i64;
            let swap = i64::from(idx == 1);
            let mut normal = play(2 * i + swap, "same-chart");
            normal.mods = extra_mod;
            normal.left_mad = Some(30.0);
            let mut mirror = play(2 * i + 1 - swap, "same-chart");
            mirror.is_mirror = true;
            mirror.mods = extra_mod | MIRROR;
            mirror.left_mad = Some(30.0);
            same_chart.extend([normal, mirror]);
        }
        let suite_same = evaluate(&same_chart);
        let rep_same = report(&suite_same, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(rep_same.pairs_completed, 1, "one chart must count as at most one Mirror pair");
        assert_eq!(suite_same.confirmed_weaker_hand, None);

        // 3. Equal-timestamp + 2 Normal-first pairs must still trigger an order warning & block override.
        let mut eq_ts = mirror_plays(false, false);
        eq_ts[0].played_at_ms = eq_ts[1].played_at_ms;
        let suite_eq = evaluate(&eq_ts);
        let rep_eq = report(&suite_eq, ExperimentKind::MirrorHandAsymmetry);
        assert!(!rep_eq.confound_warnings.is_empty());
        assert_eq!(suite_eq.confirmed_weaker_hand, None);

        // 4. Three unbalanced-order pairs must NOT activate planner override and must test hand contrast.
        let unbalanced = mirror_plays(false, false);
        let suite_unb = evaluate(&unbalanced);
        let rep_unb = report(&suite_unb, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(rep_unb.pairs_completed, 3);
        assert!(!rep_unb.confound_warnings.is_empty());
        assert_eq!(rep_unb.evidence_level, EvidenceLevel::TestableHypothesis);
        assert_eq!(suite_unb.confirmed_weaker_hand, None);
        assert!(rep_unb.evidence_note.contains("Hand-asymmetry contrast"));
        // Hand effect is +6 ms (2x = +12 ms) on all 3 pairs, so e_value must be > 1.0 (not 1.0 from zero pattern_effect).
        assert!(rep_unb.e_value.unwrap_or(1.0) > 1.2, "e_value={:?}", rep_unb.e_value);
    }

    #[test]
    fn mirror_experiment_flags_order_confound_when_unbalanced() {
        let suite = evaluate(&mirror_plays(false, false)[..4]);
        let in_progress = report(&suite, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(in_progress.status, ExperimentStatus::InProgress);
        assert!(
            in_progress
                .confound_warnings
                .iter()
                .any(|w| w.contains("order"))
        );
        assert!(
            suite
                .claims
                .iter()
                .any(|c| c.level == EvidenceLevel::TestableHypothesis)
        );

        let observations = synth::generate(90, 21, &synth::Player::default());
        let mut model = build_skill_model(&observations, 4, Some(96.0), NOW);
        model.hand_profile.hand_gap_ms = Some(1.5);
        let baseline = play(0, "Z-Familiar");
        let candidates = [candidate("a-new", 2.0), candidate("z-familiar", 2.0)];
        let suite = evaluate_experiments(&[baseline], &model, &candidates, NOW);
        let proposed = report(&suite, ExperimentKind::MirrorHandAsymmetry);
        assert_eq!(proposed.status, ExperimentStatus::Proposed);
        assert_eq!(suite.playlist_md5s, ["z-familiar", "a-new"]);
        let target = &proposed.target_charts[0];
        assert!(target.has_control_play && !target.has_test_play);
        assert_eq!(target.mod_required, "Mirror");
    }

    #[test]
    fn speed_rushing_vs_constant_offset_distinguishes_causes() {
        for (slope, expected) in [
            (-5.0, ExperimentStatus::Confirmed),
            (0.0, ExperimentStatus::Refuted),
        ] {
            let plays: Vec<_> = (0..8)
                .map(|i| {
                    let mut p = play(i, &format!("chart-{i}"));
                    p.avg_nps = 4.0 + i as f64;
                    p.head_median = -16.0 + slope * i as f64;
                    p
                })
                .collect();
            let suite = evaluate(&plays);
            let speed_report = report(&suite, ExperimentKind::SpeedRushingVsOffset);
            assert_eq!(speed_report.status, expected);
            assert_eq!(speed_report.effect_estimate, Some(slope * 4.0));
            assert_eq!(
                suite.claims.iter().any(|c| c.key == "density_timing_shift"),
                slope != 0.0
            );

            if slope < 0.0 {
                let mut separate = plays.clone();
                for (i, p) in separate[4..].iter_mut().enumerate() {
                    p.played_at_ms += SITTING_GAP_MS;
                    p.avg_nps = 4.0 + i as f64;
                    p.head_median = -16.0 + slope * i as f64;
                }
                let suite = evaluate(&separate[..4]);
                assert_eq!(
                    report(&suite, ExperimentKind::SpeedRushingVsOffset).status,
                    ExperimentStatus::InProgress
                );
                let suite = evaluate(&separate);
                assert_eq!(
                    report(&suite, ExperimentKind::SpeedRushingVsOffset).status,
                    ExperimentStatus::Confirmed
                );
            }

            let mut uncontrolled = plays;
            for p in &mut uncontrolled {
                p.game_offset_ms = Some(p.play_id);
            }
            let suite = evaluate(&uncontrolled);
            assert_eq!(
                report(&suite, ExperimentKind::SpeedRushingVsOffset).status,
                ExperimentStatus::Proposed
            );
        }
    }

    #[test]
    fn rate_pattern_isolation_separates_speed_from_coordination() {
        for (slower_excess, expected) in [
            (2.0, ExperimentStatus::Confirmed),
            (7.0, ExperimentStatus::Refuted),
        ] {
            let mut plays = Vec::new();
            for i in 0..4 {
                let mut normal = play(2 * i, &format!("chart-{i}"));
                normal
                    .pattern_mads
                    .push(("pattern:minijack".into(), 28.0, 20.0, 150));
                if i < 3 {
                    let mut slow = play(2 * i + 1, &normal.chart_hash);
                    slow.rate = 0.85;
                    slow.pattern_mads
                        .push(("minijack".into(), 20.0 + slower_excess, 20.0, 100));
                    plays.push(slow);
                }
                plays.push(normal);
            }
            let suite = evaluate(&plays);
            let result = report(&suite, ExperimentKind::RatePatternIsolation);
            assert_eq!(result.status, expected);
            assert_eq!(result.pairs_completed, 3);
            assert_eq!(
                result.effect_estimate,
                Some((8.0 - slower_excess) / 8.0 * 100.0)
            );

            let normal: Vec<_> = plays.into_iter().filter(|p| p.rate == 1.0).collect();
            let mut candidates: Vec<_> = (0..4)
                .map(|i| candidate(&format!("chart-{i}"), 6.0))
                .collect();
            candidates[3].profile.top_patterns[0].1 = 0.1;
            let suite = evaluate_experiments(
                &normal,
                &build_skill_model(&[], 4, None, NOW),
                &candidates,
                NOW,
            );
            let proposed = report(&suite, ExperimentKind::RatePatternIsolation);
            assert_eq!(proposed.status, ExperimentStatus::Proposed);
            assert_eq!(suite.playlist_md5s, ["chart-0", "chart-1", "chart-2"]);
            assert!(
                proposed
                    .target_charts
                    .iter()
                    .all(|chart| chart.has_control_play
                        && !chart.has_test_play
                        && chart.rate == 0.85)
            );
        }
    }

    #[test]
    fn insufficient_evidence_claim_always_discloses_no_population_data() {
        let suite = evaluate(&[]);
        assert!(
            suite
                .claims
                .iter()
                .any(|c| c.level == EvidenceLevel::InsufficientEvidence
                    && c.summary.contains("percentile")
                    && c.summary.contains("offline"))
        );
        let expected = [
            ("measured", crate::analysis::InsightCategory::Measured),
            ("observation", crate::analysis::InsightCategory::Observation),
            ("hypothesis", crate::analysis::InsightCategory::Hypothesis),
        ];
        for (key, category) in expected {
            assert_eq!(serde_json::to_value(category).unwrap(), key);
        }
        assert!(
            serde_json::from_str::<crate::analysis::InsightCategory>("\"insufficient_evidence\"")
                .is_ok()
        );
        let attempts: Vec<_> = (0..4)
            .map(|i| {
                let mut p = play(i, &format!("stretch-{i}"));
                p.avg_nps = 9.0;
                p.ended_early = i != 0;
                p
            })
            .collect();
        let mut model = build_skill_model(&[], 4, None, NOW);
        let unknown = evaluate_experiments(&attempts, &model, &[], NOW);
        assert!(
            unknown
                .claims
                .iter()
                .all(|c| c.key != "stretch_chart_completion")
        );

        model.overall_frontier_nps = 6.0;
        let known = evaluate_experiments(&attempts, &model, &[], NOW);
        assert!(
            known
                .claims
                .iter()
                .any(|c| c.key == "stretch_chart_completion"
                    && c.level == EvidenceLevel::InsufficientEvidence
                    && c.evidence.contains("1 of 4"))
        );
    }
}
