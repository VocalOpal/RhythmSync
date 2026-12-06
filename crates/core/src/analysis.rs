//! Single-session analysis: distributions, lanes, patterns, density, long notes,
//! timeline and evidence-backed insights.
//!
//! Only judged *hits* (not misses) contribute to timing statistics; misses are
//! counted separately as rates. Every insight carries its sample size, effect
//! estimate and a bootstrap 95% interval, and is only emitted when the interval
//! excludes "no difference" and the sample meets a minimum size.

use crate::model::*;
use crate::patterns::{NoteContext, TAG_META};
use crate::stats::{self, Interval, Summary};
use serde::{Deserialize, Serialize};

pub const MIN_GROUP_HITS: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysedEvent {
    #[serde(flatten)]
    pub e: JudgedEvent,
    pub tags: u32,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub local_nps: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub position: f64,
}

pub fn attach_context(events: &[JudgedEvent], ctx: &[NoteContext]) -> Vec<AnalysedEvent> {
    events
        .iter()
        .map(|e| {
            let c = ctx.get(e.note_index);
            AnalysedEvent {
                e: e.clone(),
                // Pattern tags describe the note head; releases carry only the LN tag.
                tags: match (e.kind, c) {
                    (EventKind::Head, Some(c)) => c.tags,
                    (EventKind::Release, Some(c)) => c.tags & crate::patterns::tag::LONG_NOTE,
                    _ => 0,
                },
                local_nps: c.map(|c| c.local_nps).unwrap_or(0.0),
                position: c.map(|c| c.position).unwrap_or(0.0),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InsightCategory {
    /// Directly measured from the replay.
    Measured,
    /// A statistically supported pattern in the data.
    Observation,
    /// A possible explanation that the data cannot confirm on its own.
    Hypothesis,
    /// A question the available data cannot answer.
    InsufficientEvidence,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Moderate,
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub label: String,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub value: f64,
    pub unit: String,
    pub ci: Option<Interval>,
    pub n: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Insight {
    /// Stable key, e.g. "bias", "lane:3:spread", "pattern:jack:spread".
    pub key: String,
    pub category: InsightCategory,
    pub confidence: Confidence,
    pub title: String,
    pub detail: String,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupStats {
    pub key: String,
    pub label: String,
    pub rule: String,
    pub n_events: usize,
    pub n_hits: usize,
    pub n_miss: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub miss_rate: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub accuracy: f64,
    pub summary: Summary,
    /// Robust spread (MAD) of this group minus the rest, with 95% CI.
    pub spread_vs_rest: Option<Interval>,
    /// Median error of this group minus the rest, with 95% CI.
    pub bias_vs_rest: Option<Interval>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionStats {
    pub start_ms: i32,
    pub end_ms: i32,
    pub n_hits: usize,
    pub n_miss: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub median: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub mad: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub accuracy: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub nps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Histogram {
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub start_ms: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub bin_ms: f64,
    pub counts: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Drift {
    /// Change of timing error per minute of real time (ms/min).
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub slope_ms_per_min: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub t: f64,
    /// Fitted error at the first and last hit (ms).
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub start_ms: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub end_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsetShare {
    pub key: String,
    pub label: String,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub pct: f64,
    pub count: usize,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapDna {
    pub primary_style: String,
    pub secondary_style: Option<String>,
    pub summary: String,
    pub note_count: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub peak_nps: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub median_nps: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub chord_pct: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub hand_quad_pct: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub ln_pct: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub jack_pct: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub stream_pct: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub tech_pct: f64,
    pub skillset_bars: Vec<SkillsetShare>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternImpact {
    pub key: String,
    pub tag_bit: u32,
    pub label: String,
    pub category: String,
    pub n_events: usize,
    pub n_miss: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub accuracy: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub centered_accuracy: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub mad: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub median: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub miss_rate: f64,
    /// Exact percentage points of overall session accuracy lost on notes in this pattern.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub acc_loss_pts: f64,
    /// Song-time ms of the densest cluster of mistakes/misses for this pattern (for 1-click clipping).
    pub worst_section_ms: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccuracyBreakdown {
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub actual_accuracy: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub centered_accuracy: f64,
    pub actual_grade: String,
    pub centered_grade: String,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub center_shift_ms: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub loss_from_bias: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub loss_from_spread: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub loss_from_misses: f64,
    pub counts: [usize; 6],
    pub centered_counts: [usize; 6],
    pub loss_by_judgement: [f64; 6],
    pub total_events: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub hit_rate_pct: f64,
    pub takeaway: String,
    pub strongest_patterns: Vec<PatternImpact>,
    pub costliest_patterns: Vec<PatternImpact>,
}

/// Key-dwell breakdown for regular tap notes that overlap an active long note on another lane.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CoHoldBucket {
    pub n: usize,
    pub co_held: usize,
    /// Fraction of taps in this bucket sympathetically held with the LN (0.0..=1.0).
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub co_hold_rate: f64,
    /// Median real-time key hold duration (ms) of taps in this bucket.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub median_dwell_ms: f64,
    /// Median remaining real-time duration (ms) of the overlapping LN at tap onset.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub median_ln_remaining_ms: f64,
}

/// Measured LN+Tap sympathetic co-hold statistics from physical key press/release timestamps.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoHoldStats {
    /// Median real-time dwell (ms) of regular taps when no LN is active on another lane.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub baseline_tap_dwell_ms: f64,
    /// 90th-percentile real-time dwell (ms) of baseline taps.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub baseline_p90_dwell_ms: f64,
    pub baseline_n: usize,
    /// Dwell threshold (real ms) above which an overlapping tap can be flagged as co-held.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")]
    pub threshold_ms: f64,
    /// Tap starts within ±25 ms of an LN head (remaining LN >= 220 ms) on the same hand.
    pub co_onset_same_hand: CoHoldBucket,
    /// Tap starts within ±25 ms of an LN head (remaining LN >= 220 ms) on the opposite hand.
    pub co_onset_opp_hand: CoHoldBucket,
    /// Tap lands > 25 ms into an already-held LN (remaining LN >= 220 ms) on the same hand.
    pub mid_hold_same_hand: CoHoldBucket,
    /// Tap lands > 25 ms into an already-held LN (remaining LN >= 220 ms) on the opposite hand.
    pub mid_hold_opp_hand: CoHoldBucket,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAnalysis {
    pub version: String,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub rate: f64,
    pub heads: Summary,
    pub head_median_ci: Option<Interval>,
    pub releases: Summary,
    pub release_median_ci: Option<Interval>,
    pub ln_count: usize,
    pub early_releases: usize,
    pub held_too_long: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub lag1_autocorr: f64,
    pub drift: Option<Drift>,
    pub head_histogram: Histogram,
    pub release_histogram: Histogram,
    pub lanes: Vec<GroupStats>,
    /// Left-hand vs right-hand (and the center lane on odd key modes) timing breakdown.
    #[serde(default)]
    pub hands: Vec<GroupStats>,
    pub patterns: Vec<GroupStats>,
    pub density: Vec<GroupStats>,
    pub thirds: Vec<GroupStats>,
    pub sections: Vec<SectionStats>,
    /// Spread (max - min input time, real ms) within fully-hit chords.
    pub chord_spread: Summary,
    /// Deterministic VSRG chart skillset fingerprint (analysis/4).
    #[serde(default)]
    pub map_dna: Option<MapDna>,
    /// Exact Quaver accuracy-loss decomposition & centered counterfactual (analysis/4).
    #[serde(default)]
    pub accuracy_breakdown: Option<AccuracyBreakdown>,
    /// Measured LN+Tap sympathetic co-hold rates from raw key-release timestamps (analysis/5).
    #[serde(default)]
    pub co_hold: Option<CoHoldStats>,
    pub insights: Vec<Insight>,
}

const ACC_WEIGHT: [f64; 6] = [100.0, 98.25, 65.0, 25.0, -100.0, -50.0];

/// Quaver-weighted accuracy of a subset of judgements (0..100).
pub fn accuracy_of<'a>(js: impl Iterator<Item = &'a Judgement>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for j in js {
        sum += ACC_WEIGHT[*j as usize];
        n += 1;
    }
    if n == 0 { f64::NAN } else { (sum / (n as f64 * 100.0)).max(0.0) * 100.0 }
}

fn hit_errors<'a>(it: impl Iterator<Item = &'a AnalysedEvent>) -> Vec<f64> {
    it.filter(|a| a.e.judgement != Judgement::Miss).filter_map(|a| a.e.hit_error_ms).collect()
}

fn histogram(x: &[f64], half_width: f64, bin: f64) -> Histogram {
    let nb = ((2.0 * half_width) / bin).ceil() as usize;
    let mut counts = vec![0u32; nb.max(1)];
    for v in x {
        let i = ((v + half_width) / bin).floor();
        if i >= 0.0 && (i as usize) < counts.len() {
            counts[i as usize] += 1;
        }
    }
    Histogram { start_ms: -half_width, bin_ms: bin, counts }
}

fn group(
    key: String,
    label: String,
    rule: String,
    members: &[&AnalysedEvent],
    rest: &[&AnalysedEvent],
    seed: u64,
) -> GroupStats {
    let errs = hit_errors(members.iter().copied());
    let rest_errs = hit_errors(rest.iter().copied());
    let n_miss = members.iter().filter(|a| a.e.judgement == Judgement::Miss).count();
    let big = errs.len() >= MIN_GROUP_HITS && rest_errs.len() >= MIN_GROUP_HITS;
    GroupStats {
        key,
        label,
        rule,
        n_events: members.len(),
        n_hits: errs.len(),
        n_miss,
        miss_rate: if members.is_empty() { 0.0 } else { n_miss as f64 / members.len() as f64 },
        accuracy: accuracy_of(members.iter().map(|a| &a.e.judgement)),
        summary: stats::summarize(&errs),
        spread_vs_rest: if big { stats::bootstrap_diff(&errs, &rest_errs, stats::mad, seed) } else { None },
        bias_vs_rest: if big { stats::bootstrap_diff(&errs, &rest_errs, stats::median, seed + 1) } else { None },
    }
}

fn confidence(n: usize, ci: &Interval, min_effect: f64) -> Option<Confidence> {
    if !ci.excludes_zero() || ci.estimate.abs() < min_effect || n < MIN_GROUP_HITS {
        return None;
    }
    let margin = ci.lo.abs().min(ci.hi.abs());
    Some(if n >= 100 && margin >= min_effect / 2.0 { Confidence::High } else { Confidence::Moderate })
}

/// Two-proportion z statistic (pooled).
fn prop_z(x1: usize, n1: usize, x2: usize, n2: usize) -> f64 {
    if n1 == 0 || n2 == 0 {
        return 0.0;
    }
    let p1 = x1 as f64 / n1 as f64;
    let p2 = x2 as f64 / n2 as f64;
    let p = (x1 + x2) as f64 / (n1 + n2) as f64;
    let se = (p * (1.0 - p) * (1.0 / n1 as f64 + 1.0 / n2 as f64)).sqrt();
    if se == 0.0 { 0.0 } else { (p1 - p2) / se }
}

fn ev(label: &str, value: f64, unit: &str, ci: Option<Interval>, n: usize) -> Evidence {
    Evidence { label: label.into(), value, unit: unit.into(), ci, n }
}

pub fn analyse(events: &[AnalysedEvent], rate: f64, windows_ms: [f32; 6]) -> SessionAnalysis {
    analyse_with_inputs(events, &[], 0, rate, windows_ms)
}

pub fn analyse_with_inputs(
    events: &[AnalysedEvent],
    inputs: &[InputEvent],
    key_count: u8,
    rate: f64,
    windows_ms: [f32; 6],
) -> SessionAnalysis {
    let rate = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
    let heads: Vec<&AnalysedEvent> = events.iter().filter(|a| a.e.kind == EventKind::Head).collect();
    let rels: Vec<&AnalysedEvent> = events.iter().filter(|a| a.e.kind == EventKind::Release).collect();
    let head_err = hit_errors(heads.iter().copied());
    let rel_err = hit_errors(rels.iter().copied());
    let okay_real = (windows_ms[4] as f64 / rate).clamp(20.0, 2000.0);
    let mut insights = Vec::new();

    // ---- bias (stationary block bootstrap for autocorrelated timing errors; Politis & Romano 1994) ----
    let head_median_ci = stats::stationary_bootstrap_ci(&head_err, stats::median, 11);
    if let Some(ci) = head_median_ci {
        if let Some(conf) = confidence(head_err.len(), &ci, 3.0) {
            let dir = if ci.estimate > 0.0 { "late" } else { "early" };
            insights.push(Insight {
                key: "bias".into(),
                category: InsightCategory::Observation,
                confidence: conf,
                title: format!("Hits landed {:.1} ms {dir} on average", ci.estimate.abs()),
                detail: format!(
                    "Median timing error across {} hits was {:+.1} ms (95% stationary-bootstrap CI {:+.1} to {:+.1}). This combines your own timing tendency, the offset you were playing with, and any audio/display/input latency; a single play cannot separate them. Use the Calibration lab to investigate.",
                    head_err.len(), ci.estimate, ci.lo, ci.hi
                ),
                evidence: vec![ev("Median error", ci.estimate, "ms", Some(ci), head_err.len())],
            });
        }
    }

    // ---- drift (Newey & West 1987 HAC standard errors for autocorrelated errors) ----
    let hits_t: Vec<(f64, f64)> = heads
        .iter()
        .filter(|a| a.e.judgement != Judgement::Miss)
        .filter_map(|a| a.e.hit_error_ms.map(|err| (a.e.target_ms as f64 / rate / 60000.0, err)))
        .collect();
    let drift = stats::linreg_hac(
        &hits_t.iter().map(|p| p.0).collect::<Vec<_>>(),
        &hits_t.iter().map(|p| p.1).collect::<Vec<_>>(),
    )
    .map(|r| {
        let t0 = hits_t.first().map(|p| p.0).unwrap_or(0.0);
        let t1 = hits_t.last().map(|p| p.0).unwrap_or(0.0);
        Drift {
            slope_ms_per_min: r.slope,
            t: r.t(),
            start_ms: r.intercept + r.slope * t0,
            end_ms: r.intercept + r.slope * t1,
        }
    });
    if let Some(d) = &drift {
        let change = d.end_ms - d.start_ms;
        if d.t.abs() > 2.5 && change.abs() >= 5.0 && head_err.len() >= 100 {
            insights.push(Insight {
                key: "drift".into(),
                category: InsightCategory::Observation,
                confidence: if d.t.abs() > 4.0 { Confidence::High } else { Confidence::Moderate },
                title: format!("Timing drifted {} by ~{:.0} ms during the song", if change > 0.0 { "later" } else { "earlier" }, change.abs()),
                detail: format!(
                    "A linear fit of error against time moves from {:+.1} ms to {:+.1} ms ({:+.1} ms/min, Newey–West HAC |t| = {:.1}). Drift can come from fatigue, tempo changes, or settling in.",
                    d.start_ms, d.end_ms, d.slope_ms_per_min, d.t.abs()
                ),
                evidence: vec![ev("Fitted change", change, "ms", None, head_err.len())],
            });
        }
    }

    // Exploratory family of lane & pattern tests controlled via Benjamini–Hochberg FDR (q = 0.05).
    let mut fdr_candidates: Vec<(Option<Insight>, f64)> = Vec::new();

    // ---- lanes, hands, patterns, density, thirds (computed in parallel across cores, deterministic seeds & order) ----
    let mut lane_ids: Vec<u8> = heads.iter().map(|a| a.e.lane).collect();
    lane_ids.sort();
    lane_ids.dedup();
    let hand_lanes = if key_count > 0 { key_count } else { lane_ids.last().copied().unwrap_or(0) };
    let total_heads = heads.len();
    let total_miss = heads.iter().filter(|a| a.e.judgement == Judgement::Miss).count();
    let bins: [(f64, f64, &str); 5] = [(0.0, 4.0, "< 4"), (4.0, 8.0, "4–8"), (8.0, 12.0, "8–12"), (12.0, 16.0, "12–16"), (16.0, f64::INFINITY, "16+")];

    let active_tags: Vec<&crate::patterns::TagMeta> = TAG_META
        .iter()
        .filter(|tm| heads.iter().any(|a| a.tags & tm.bit != 0))
        .collect();

    let (lane_out, hands, pattern_out, density, thirds) = std::thread::scope(|s| {
        let heads_ref = &heads;
        let lane_ids_ref = &lane_ids;
        let active_tags_ref = &active_tags;

        // 1. Lanes (with permutation tests)
        let h_lanes = s.spawn(move || {
            let mut out = Vec::with_capacity(lane_ids_ref.len());
            for &l in lane_ids_ref {
                let (m, r): (Vec<&AnalysedEvent>, Vec<&AnalysedEvent>) = heads_ref.iter().partition(|a| a.e.lane == l);
                let g = group(format!("lane:{l}"), format!("Lane {l}"), String::new(), &m, &r, 100 + l as u64);
                let mut fdr = Vec::new();
                let need_perm = g.spread_vs_rest.and_then(|ci| confidence(g.n_hits, &ci, 2.0).filter(|_| ci.estimate > 0.0)).is_some()
                    || g.bias_vs_rest.and_then(|ci| confidence(g.n_hits, &ci, 4.0)).is_some();
                let (m_err, r_err) = if need_perm {
                    (hit_errors(m.iter().copied()), hit_errors(r.iter().copied()))
                } else {
                    (Vec::new(), Vec::new())
                };
                if let Some(ci) = g.spread_vs_rest {
                    if let Some(conf) = confidence(g.n_hits, &ci, 2.0).filter(|_| ci.estimate > 0.0) {
                        let p = stats::permutation_p_diff_iters(&m_err, &r_err, stats::mad, 1100 + l as u64, 4999).unwrap_or(1.0);
                        fdr.push((
                            Some(Insight {
                                key: format!("{}:spread", g.key),
                                category: InsightCategory::Observation,
                                confidence: conf,
                                title: format!("{} is less consistent than your other lanes", g.label),
                                detail: format!("Robust spread {:.1} ms vs the other lanes: {:+.1} ms (95% CI {:+.1} to {:+.1}, perm p = {:.4}), {} hits.", g.summary.mad, ci.estimate, ci.lo, ci.hi, p, g.n_hits),
                                evidence: vec![ev("Spread difference", ci.estimate, "ms", Some(ci), g.n_hits)],
                            }),
                            p,
                        ));
                    } else {
                        fdr.push((None, 1.0));
                    }
                }
                if let Some(ci) = g.bias_vs_rest {
                    if let Some(conf) = confidence(g.n_hits, &ci, 4.0) {
                        let p = stats::permutation_p_diff_iters(&m_err, &r_err, stats::median, 1200 + l as u64, 4999).unwrap_or(1.0);
                        fdr.push((
                            Some(Insight {
                                key: format!("{}:bias", g.key),
                                category: InsightCategory::Observation,
                                confidence: conf,
                                title: format!("{} is hit {:.0} ms {} than the other lanes", g.label, ci.estimate.abs(), if ci.estimate > 0.0 { "later" } else { "earlier" }),
                                detail: format!("Median difference {:+.1} ms (95% CI {:+.1} to {:+.1}, p = {:.4}). Which finger is responsible is unknown unless you configure your key layout.", ci.estimate, ci.lo, ci.hi, p),
                                evidence: vec![ev("Median difference", ci.estimate, "ms", Some(ci), g.n_hits)],
                            }),
                            p,
                        ));
                    } else {
                        fdr.push((None, 1.0));
                    }
                }
                out.push((g, fdr));
            }
            out
        });

        // 2. Hands + Density + Thirds
        let h_misc = s.spawn(move || {
            let mut hands_v: Vec<GroupStats> = Vec::new();
            for (hid, key, label, rule) in [
                (0u8, "hand:left", "Left hand", "Left-side lanes (standard split layout)"),
                (1u8, "hand:right", "Right hand", "Right-side lanes (standard split layout)"),
                (2u8, "hand:center", "Center (thumb)", "Center lane on odd key modes"),
            ] {
                let (m, r): (Vec<&AnalysedEvent>, Vec<&AnalysedEvent>) =
                    heads_ref.iter().partition(|a| crate::patterns::hand_of(a.e.lane, hand_lanes) == hid);
                if !m.is_empty() {
                    hands_v.push(group(key.into(), label.into(), rule.into(), &m, &r, 150 + hid as u64));
                }
            }
            let density_v: Vec<GroupStats> = bins
                .iter()
                .enumerate()
                .filter_map(|(i, &(lo, hi, name))| {
                    let (m, r): (Vec<&AnalysedEvent>, Vec<&AnalysedEvent>) = heads_ref.iter().partition(|a| a.local_nps >= lo && a.local_nps < hi);
                    (!m.is_empty()).then(|| group(format!("nps:{i}"), format!("{name} notes/s"), "Local density in a ±1 s window".into(), &m, &r, 300 + i as u64))
                })
                .collect();
            let thirds_v: Vec<GroupStats> = (0..3)
                .map(|i| {
                    let lo = i as f64 / 3.0;
                    let hi = (i + 1) as f64 / 3.0 + if i == 2 { 1e-9 } else { 0.0 };
                    let (m, r): (Vec<&AnalysedEvent>, Vec<&AnalysedEvent>) = heads_ref.iter().partition(|a| a.position >= lo && a.position < hi);
                    group(format!("third:{i}"), ["Opening third", "Middle third", "Final third"][i].into(), String::new(), &m, &r, 500 + i as u64)
                })
                .collect();
            (hands_v, density_v, thirds_v)
        });

        // 3. Patterns split across up to 4 worker threads preserving exact TAG_META order.
        let n_workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4).min(active_tags_ref.len().max(1));
        let chunk_sz = active_tags_ref.len().div_ceil(n_workers).max(1);
        let mut pat_handles = Vec::new();
        for chunk in active_tags_ref.chunks(chunk_sz) {
            pat_handles.push(s.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for tm in chunk {
                    let (bit, key, label, rule) = (tm.bit, tm.key, tm.label, tm.rule);
                    let (m, r): (Vec<&AnalysedEvent>, Vec<&AnalysedEvent>) = heads_ref.iter().partition(|a| a.tags & bit != 0);
                    let g = group(format!("pattern:{key}"), label.into(), rule.into(), &m, &r, 200 + bit as u64);
                    let mut cands = Vec::new();
                    if let Some(ci) = g.spread_vs_rest {
                        if let Some(conf) = confidence(g.n_hits, &ci, 2.0).filter(|_| ci.estimate > 0.0) {
                            let m_err = hit_errors(m.iter().copied());
                            let r_err = hit_errors(r.iter().copied());
                            let p = stats::permutation_p_diff_iters(&m_err, &r_err, stats::mad, 2100 + bit as u64, 4999).unwrap_or(1.0);
                            cands.push((
                                Some(Insight {
                                    key: format!("{}:spread", g.key),
                                    category: InsightCategory::Observation,
                                    confidence: conf,
                                    title: format!("Timing is looser on {}", g.label.to_lowercase()),
                                    detail: format!("Robust spread {:.1} ms, {:+.1} ms wider than other notes (95% CI {:+.1} to {:+.1}, p = {:.4}); {} hits. Rule: {}.", g.summary.mad, ci.estimate, ci.lo, ci.hi, p, g.n_hits, g.rule),
                                    evidence: vec![ev("Spread difference", ci.estimate, "ms", Some(ci), g.n_hits)],
                                }),
                                p,
                            ));
                        } else {
                            cands.push((None, 1.0));
                        }
                    }
                    if g.n_events >= MIN_GROUP_HITS && total_heads - g.n_events >= MIN_GROUP_HITS {
                        let z = prop_z(g.n_miss, g.n_events, total_miss - g.n_miss, total_heads - g.n_events);
                        let p = stats::normal_two_sided_p(z);
                        if z > 2.5 && g.n_miss >= 5 {
                            let rest_rate = (total_miss - g.n_miss) as f64 / (total_heads - g.n_events).max(1) as f64;
                            cands.push((
                                Some(Insight {
                                    key: format!("{}:miss", g.key),
                                    category: InsightCategory::Observation,
                                    confidence: if z > 4.0 && g.n_events >= 100 { Confidence::High } else { Confidence::Moderate },
                                    title: format!("More misses on {}", g.label.to_lowercase()),
                                    detail: format!("{} of {} ({:.1}%) missed vs {:.1}% elsewhere (z = {:.1}, p = {:.3}).", g.n_miss, g.n_events, 100.0 * g.miss_rate, 100.0 * rest_rate, z, p),
                                    evidence: vec![ev("Miss rate", 100.0 * g.miss_rate, "%", None, g.n_events)],
                                }),
                                p,
                            ));
                        } else {
                            cands.push((None, 1.0));
                        }
                    }
                    local.push((tm.tier == "core", g, cands));
                }
                local
            }));
        }

        let lane_out = h_lanes.join().unwrap();
        let (hands, density, thirds) = h_misc.join().unwrap();
        let mut pat_out = Vec::with_capacity(active_tags_ref.len());
        for h in pat_handles {
            pat_out.extend(h.join().unwrap());
        }
        (lane_out, hands, pat_out, density, thirds)
    });

    let mut lanes = Vec::with_capacity(lane_out.len());
    for (g, fdr) in lane_out {
        fdr_candidates.extend(fdr);
        lanes.push(g);
    }
    let mut patterns = Vec::with_capacity(pattern_out.len());
    let mut adv_fdr_candidates: Vec<(Option<Insight>, f64)> = Vec::new();
    for (is_core, g, cands) in pattern_out {
        if is_core {
            fdr_candidates.extend(cands);
        } else {
            adv_fdr_candidates.extend(cands);
        }
        patterns.push(g);
    }

    // Apply Benjamini–Hochberg FDR control (q = 0.05) separately to Core (lanes + core patterns)
    // and Advanced VSRG sub-patterns so rare technical tags don't dilute core power.
    for family in [fdr_candidates, adv_fdr_candidates] {
        let fdr_p: Vec<f64> = family.iter().map(|(_, p)| *p).collect();
        let fdr_q = stats::benjamini_hochberg_q(&fdr_p);
        for ((ins, _), q_val) in family.into_iter().zip(fdr_q) {
            if q_val <= 0.05 {
                if let Some(mut i) = ins {
                    i.detail.push_str(&format!(" (BH-FDR q = {:.3})", q_val));
                    insights.push(i);
                }
            }
        }
    }

    let big: Vec<&GroupStats> = density.iter().filter(|g| g.n_hits >= MIN_GROUP_HITS).collect();
    if big.len() >= 2 {
        let lo = big.first().unwrap();
        let hi = big.last().unwrap();
        let lo_bin: usize = lo.key.strip_prefix("nps:").and_then(|s| s.parse().ok()).unwrap_or(0);
        let hi_bin: usize = hi.key.strip_prefix("nps:").and_then(|s| s.parse().ok()).unwrap_or(0);
        let lo_e = hit_errors(heads.iter().copied().filter(|a| density_bin(a.local_nps) == lo_bin));
        let hi_e = hit_errors(heads.iter().copied().filter(|a| density_bin(a.local_nps) == hi_bin));
        if let Some(ci) = stats::bootstrap_diff(&hi_e, &lo_e, stats::mad, 400) {
            if let Some(conf) = confidence(hi_e.len().min(lo_e.len()), &ci, 2.0) {
                if ci.estimate > 0.0 {
                    insights.push(Insight {
                        key: "density:spread".into(),
                        category: InsightCategory::Observation,
                        confidence: conf,
                        title: format!("Consistency drops in dense sections ({})", hi.label),
                        detail: format!("Spread at {} is {:+.1} ms wider than at {} (95% CI {:+.1} to {:+.1}).", hi.label, ci.estimate, lo.label, ci.lo, ci.hi),
                        evidence: vec![ev("Spread difference", ci.estimate, "ms", Some(ci), hi_e.len())],
                    });
                }
            }
        }
    }

    {
        let first = hit_errors(heads.iter().copied().filter(|a| a.position < 1.0 / 3.0));
        let last = hit_errors(heads.iter().copied().filter(|a| a.position >= 2.0 / 3.0));
        if let Some(ci) = stats::bootstrap_diff(&last, &first, stats::mad, 600) {
            if let Some(conf) = confidence(first.len().min(last.len()), &ci, 2.0) {
                if ci.estimate > 0.0 {
                    insights.push(Insight {
                        key: "stamina:spread".into(),
                        category: InsightCategory::Observation,
                        confidence: conf,
                        title: "Consistency fell in the final third".into(),
                        detail: format!("Spread in the final third was {:+.1} ms wider than the opening third (95% CI {:+.1} to {:+.1}). The chart's own difficulty may also change across the song; compare against the density breakdown before reading this as fatigue.", ci.estimate, ci.lo, ci.hi),
                        evidence: vec![ev("Spread difference", ci.estimate, "ms", Some(ci), last.len())],
                    });
                }
            }
        }
    }

    // ---- long-note releases ----
    let ln_count = rels.len();
    let early_releases = rels.iter().filter(|a| a.e.miss_kind == Some(MissKind::EarlyRelease)).count();
    let held_too_long = rels.iter().filter(|a| a.e.miss_kind == Some(MissKind::HeldTooLong)).count();
    let release_median_ci = stats::stationary_bootstrap_ci(&rel_err, stats::median, 21);
    if let Some(ci) = release_median_ci {
        if let Some(conf) = confidence(rel_err.len(), &ci, 5.0) {
            insights.push(Insight {
                key: "ln:release_bias".into(),
                category: InsightCategory::Observation,
                confidence: conf,
                title: format!("Long notes released {:.0} ms {} on average", ci.estimate.abs(), if ci.estimate > 0.0 { "late" } else { "early" }),
                detail: format!("Median release error {:+.1} ms (95% CI {:+.1} to {:+.1}) over {} judged releases, analysed separately from note heads.", ci.estimate, ci.lo, ci.hi, rel_err.len()),
                evidence: vec![ev("Median release error", ci.estimate, "ms", Some(ci), rel_err.len())],
            });
        }
    }
    if ln_count >= 10 && early_releases as f64 / ln_count as f64 >= 0.1 && early_releases >= 3 {
        insights.push(Insight {
            key: "ln:early_release".into(),
            category: InsightCategory::Measured,
            confidence: if ln_count >= 50 { Confidence::High } else { Confidence::Moderate },
            title: format!("{early_releases} long notes were let go too early"),
            detail: format!("{early_releases} of {ln_count} releases ({:.0}%) came before the release window opened and counted as misses.", 100.0 * early_releases as f64 / ln_count as f64),
            evidence: vec![ev("Early releases", early_releases as f64, "", None, ln_count)],
        });
    }

    // ---- chord synchronisation ----
    let mut chord_spread = Vec::new();
    {
        let mut i = 0;
        while i < heads.len() {
            let mut j = i;
            while j + 1 < heads.len() && heads[j + 1].e.target_ms == heads[i].e.target_ms {
                j += 1;
            }
            if j > i {
                let ins: Vec<i32> = heads[i..=j].iter().filter_map(|a| (a.e.judgement != Judgement::Miss).then_some(a.e.input_ms).flatten()).collect();
                if ins.len() == j - i + 1 {
                    let (mn, mx) = (ins.iter().min().unwrap(), ins.iter().max().unwrap());
                    chord_spread.push((mx - mn) as f64 / rate);
                }
            }
            i = j + 1;
        }
    }

    // ---- 10 s sections ----
    let mut sections = Vec::new();
    if let (Some(first), Some(last)) = (events.iter().map(|a| a.e.target_ms).min(), events.iter().map(|a| a.e.target_ms).max()) {
        let step = ((10_000.0 * rate).round() as i32).max(1);
        let mut s = first;
        while s <= last {
            let e = s.saturating_add(step);
            let m: Vec<&AnalysedEvent> = heads.iter().copied().filter(|a| a.e.target_ms >= s && a.e.target_ms < e).collect();
            let errs = hit_errors(m.iter().copied());
            let sec_end = e.min(last.saturating_add(1));
            let dur_real_s = ((sec_end - s).max(1) as f64 / rate / 1000.0).clamp(1.0, 10.0);
            sections.push(SectionStats {
                start_ms: s,
                end_ms: e,
                n_hits: errs.len(),
                n_miss: m.iter().filter(|a| a.e.judgement == Judgement::Miss).count(),
                median: stats::median(&errs),
                mad: stats::mad(&errs),
                accuracy: accuracy_of(m.iter().map(|a| &a.e.judgement)),
                nps: m.len() as f64 / dur_real_s,
            });
            if e <= s {
                break;
            }
            s = e;
        }
    }

    let co_hold = compute_co_hold(events, inputs, hand_lanes, rate);
    if let Some(ref ch) = co_hold {
        let same = &ch.co_onset_same_hand;
        let dwell_elevated = !ch.baseline_tap_dwell_ms.is_finite()
            || same.median_dwell_ms >= ch.baseline_tap_dwell_ms + 45.0;
        if same.n >= 5 && same.co_hold_rate >= 0.40 && dwell_elevated {
            let pct = same.co_hold_rate * 100.0;
            let base_txt = if ch.baseline_tap_dwell_ms.is_finite() && ch.baseline_n > 0 {
                format!("{:.0} ms normal tap dwell (n={})", ch.baseline_tap_dwell_ms, ch.baseline_n)
            } else {
                format!("{:.0} ms threshold", ch.threshold_ms)
            };
            let opp_txt = if ch.co_onset_opp_hand.n >= 5 {
                format!(
                    " Opposite-hand LN+tap chords were co-held {:.0}% ({}/{}, median {:.0} ms).",
                    ch.co_onset_opp_hand.co_hold_rate * 100.0,
                    ch.co_onset_opp_hand.co_held,
                    ch.co_onset_opp_hand.n,
                    ch.co_onset_opp_hand.median_dwell_ms
                )
            } else {
                String::new()
            };
            insights.push(Insight {
                key: "ln:co_hold_same_hand".into(),
                category: InsightCategory::Measured,
                confidence: if same.n >= 15 && same.co_hold_rate >= 0.55 {
                    Confidence::High
                } else {
                    Confidence::Moderate
                },
                title: format!("Same-hand LN+tap chords co-held {:.0}% of the time", pct),
                detail: format!(
                    "On {} of {} simultaneous same-hand LN+tap chords, the tap key stayed held past {:.0} ms (median tap dwell {:.0} ms vs {}).{} Directly measured from raw replay key-release timestamps.",
                    same.co_held, same.n, ch.threshold_ms, same.median_dwell_ms, base_txt, opp_txt
                ),
                evidence: vec![
                    ev("Same-hand co-hold rate", pct, "%", None, same.n),
                    ev("Co-onset tap dwell", same.median_dwell_ms, "ms", None, same.n),
                ],
            });
        }
    }

    insights.sort_by(|a, b| b.confidence.cmp(&a.confidence));

    let heads_summary = stats::summarize(&head_err);
    let map_dna = compute_map_dna(&heads);
    let accuracy_breakdown = compute_accuracy_breakdown(events, &heads, &heads_summary, rate, windows_ms);

    SessionAnalysis {
        version: ANALYSIS_VERSION.into(),
        rate,
        heads: heads_summary,
        head_median_ci,
        releases: stats::summarize(&rel_err),
        release_median_ci,
        ln_count,
        early_releases,
        held_too_long,
        lag1_autocorr: stats::lag1_autocorr(&head_err),
        drift,
        head_histogram: histogram(&head_err, okay_real.ceil(), 2.0),
        release_histogram: histogram(&rel_err, (okay_real * 1.5).ceil(), 4.0),
        lanes,
        hands,
        patterns,
        density,
        thirds,
        sections,
        chord_spread: stats::summarize(&chord_spread),
        map_dna,
        accuracy_breakdown,
        co_hold,
        insights,
    }
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let idx = ((sorted.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn compute_co_hold(events: &[AnalysedEvent], inputs: &[InputEvent], key_count: u8, rate: f64) -> Option<CoHoldStats> {
    if inputs.is_empty() {
        return None;
    }
    use std::collections::HashMap;

    // 1. Extract physical (press_ms, release_ms) intervals per lane.
    let mut active_press: HashMap<u8, i32> = HashMap::new();
    let mut intervals_by_lane: HashMap<u8, Vec<(i32, i32)>> = HashMap::new();
    for ev in inputs {
        match ev.kind {
            InputKind::Press => {
                active_press.insert(ev.lane, ev.time_ms);
            }
            InputKind::Release => {
                if let Some(p_ms) = active_press.remove(&ev.lane) {
                    let dur = ev.time_ms - p_ms;
                    if (0..=10_000).contains(&dur) {
                        intervals_by_lane.entry(ev.lane).or_default().push((p_ms, ev.time_ms));
                    }
                }
            }
        }
    }
    for v in intervals_by_lane.values_mut() {
        v.sort_by_key(|&(p, _)| p);
    }

    // 2. Identify LNs (notes having both Head and Release events).
    struct LnSpan {
        lane: u8,
        start_ms: i32,
        end_ms: i32,
        actual_rel_ms: i32,
    }
    let mut ln_heads: HashMap<usize, (u8, i32)> = HashMap::new();
    let mut ln_rels: HashMap<usize, (i32, i32)> = HashMap::new();
    for a in events {
        match a.e.kind {
            EventKind::Head => {
                ln_heads.insert(a.e.note_index, (a.e.lane, a.e.target_ms));
            }
            EventKind::Release => {
                ln_rels.insert(a.e.note_index, (a.e.target_ms, a.e.input_ms.unwrap_or(a.e.target_ms)));
            }
            EventKind::Mine => {}
        }
    }
    if ln_rels.is_empty() {
        return None;
    }
    let mut lns: Vec<LnSpan> = Vec::with_capacity(ln_rels.len());
    for (&idx, &(end_ms, actual_rel_ms)) in &ln_rels {
        if let Some(&(lane, start_ms)) = ln_heads.get(&idx) {
            if end_ms > start_ms {
                lns.push(LnSpan { lane, start_ms, end_ms, actual_rel_ms });
            }
        }
    }
    if lns.is_empty() {
        return None;
    }
    lns.sort_by_key(|l| l.start_ms);

    // 3. Match regular hit taps to their physical key-press/release interval.
    struct ObsTap {
        dwell_real: f64,
        tap_rel_ms: i32,
        ln_act_rel_ms: i32,
        rem_ln_real: f64,
    }
    let mut base_dwells: Vec<f64> = Vec::new();
    let mut buckets: [Vec<ObsTap>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let kc = key_count;

    for a in events {
        if a.e.kind != EventKind::Head || ln_rels.contains_key(&a.e.note_index) || a.e.judgement == Judgement::Miss {
            continue;
        }
        let Some(in_ms) = a.e.input_ms else { continue };
        let Some(lane_iv) = intervals_by_lane.get(&a.e.lane) else { continue };
        if lane_iv.is_empty() {
            continue;
        }
        // Binary search closest physical press within ±25 ms.
        let pos = lane_iv.partition_point(|&(p, _)| p < in_ms);
        let mut best_iv: Option<(i32, i32)> = None;
        let mut best_diff = 26i32;
        for cand_idx in [pos.saturating_sub(1), pos] {
            if let Some(&(p, r)) = lane_iv.get(cand_idx) {
                let d = (p - in_ms).abs();
                if d < best_diff {
                    best_diff = d;
                    best_iv = Some((p, r));
                }
            }
        }
        let Some((p_ms, r_ms)) = best_iv else { continue };
        let dwell_real = (r_ms - p_ms) as f64 / rate;
        let t = a.e.target_ms;

        let mut any_near_ln = false;
        // Priority: 0 = co-onset same hand, 1 = mid-hold same hand, 2 = co-onset opp, 3 = mid-hold opp.
        let mut best_match: Option<(usize, &LnSpan, f64)> = None;
        let tap_hand = crate::patterns::hand_of(a.e.lane, kc);
        for ln in &lns {
            if ln.start_ms > t + 50 {
                break;
            }
            if ln.lane == a.e.lane {
                continue;
            }
            if t >= ln.start_ms - 50 && t <= ln.end_ms + 50 {
                any_near_ln = true;
            }
            if t >= ln.start_ms - 25 && t <= ln.end_ms - 120 {
                let rem_ln_real = (ln.end_ms - t) as f64 / rate;
                if rem_ln_real < 220.0 {
                    continue;
                }
                let ln_hand = crate::patterns::hand_of(ln.lane, kc);
                let same_hand = tap_hand == ln_hand && tap_hand != 2;
                let co_onset = (t - ln.start_ms).abs() <= 25;
                let b_idx = match (co_onset, same_hand) {
                    (true, true) => 0,
                    (true, false) => 1,
                    (false, true) => 2,
                    (false, false) => 3,
                };
                // Prefer same-hand co-onset > same-hand mid-hold > opp-hand co-onset > opp-hand mid-hold.
                let prio = match b_idx {
                    0 => 0usize,
                    2 => 1,
                    1 => 2,
                    _ => 3,
                };
                let replace = match best_match {
                    None => true,
                    Some((prev_b, _, prev_rem)) => {
                        let prev_prio = match prev_b { 0 => 0, 2 => 1, 1 => 2, _ => 3 };
                        prio < prev_prio || (prio == prev_prio && rem_ln_real > prev_rem)
                    }
                };
                if replace {
                    best_match = Some((b_idx, ln, rem_ln_real));
                }
            }
        }

        if let Some((b_idx, ln, rem_ln_real)) = best_match {
            buckets[b_idx].push(ObsTap {
                dwell_real,
                tap_rel_ms: r_ms,
                ln_act_rel_ms: ln.actual_rel_ms,
                rem_ln_real,
            });
        } else if !any_near_ln {
            base_dwells.push(dwell_real);
        }
    }

    if buckets.iter().all(|b| b.is_empty()) {
        return None;
    }

    base_dwells.sort_by(|a, b| a.total_cmp(b));
    let baseline_n = base_dwells.len();
    let baseline_tap_dwell_ms = if baseline_n > 0 { stats::median(&base_dwells) } else { f64::NAN };
    let baseline_p90_dwell_ms = if baseline_n >= 5 { percentile_sorted(&base_dwells, 0.90) } else { f64::NAN };
    let threshold_ms = if baseline_p90_dwell_ms.is_finite() {
        baseline_p90_dwell_ms.max(180.0).clamp(180.0, 260.0)
    } else {
        180.0
    };

    let build_bucket = |obs: &[ObsTap]| -> CoHoldBucket {
        if obs.is_empty() {
            return CoHoldBucket {
                n: 0,
                co_held: 0,
                co_hold_rate: f64::NAN,
                median_dwell_ms: f64::NAN,
                median_ln_remaining_ms: f64::NAN,
            };
        }
        let co_held = obs
            .iter()
            .filter(|o| {
                o.dwell_real >= threshold_ms
                    && ((o.tap_rel_ms - o.ln_act_rel_ms).abs() as f64 / rate <= 120.0
                        || o.dwell_real >= 0.65 * o.rem_ln_real)
            })
            .count();
        let dwells: Vec<f64> = obs.iter().map(|o| o.dwell_real).collect();
        let rems: Vec<f64> = obs.iter().map(|o| o.rem_ln_real).collect();
        CoHoldBucket {
            n: obs.len(),
            co_held,
            co_hold_rate: co_held as f64 / obs.len() as f64,
            median_dwell_ms: stats::median(&dwells),
            median_ln_remaining_ms: stats::median(&rems),
        }
    };

    Some(CoHoldStats {
        baseline_tap_dwell_ms,
        baseline_p90_dwell_ms,
        baseline_n,
        threshold_ms,
        co_onset_same_hand: build_bucket(&buckets[0]),
        co_onset_opp_hand: build_bucket(&buckets[1]),
        mid_hold_same_hand: build_bucket(&buckets[2]),
        mid_hold_opp_hand: build_bucket(&buckets[3]),
    })
}

fn quaver_grade(acc: f64) -> &'static str {
    match acc {
        a if a >= 100.0 => "X",
        a if a >= 99.0 => "SS",
        a if a >= 95.0 => "S",
        a if a >= 90.0 => "A",
        a if a >= 80.0 => "B",
        a if a >= 70.0 => "C",
        _ => "D",
    }
}

/// Re-judge a single hit after shifting its real-ms timing error by `-shift_ms`,
/// using Quaver's exact rate-scaled windows and 1.5× LN release rules (matches `quaver/sim.rs`).
/// Misses and mines are kept as their original judgement so counterfactuals stay strictly conservative.
fn rejudge_shifted(a: &AnalysedEvent, shift_ms: f64, real_w: [f64; 6]) -> Judgement {
    if a.e.judgement == Judgement::Miss || a.e.kind == EventKind::Mine {
        return a.e.judgement;
    }
    let Some(err) = a.e.hit_error_ms else {
        return a.e.judgement;
    };
    let shifted = err - shift_ms;
    let abs = shifted.abs();
    let release = a.e.kind == EventKind::Release;
    for i in 0..5 {
        let win = if release { real_w[i] * 1.5 } else { real_w[i] };
        if abs <= win {
            if release && i == 4 {
                return Judgement::Good;
            }
            return Judgement::from_index(i);
        }
    }
    Judgement::Miss
}

fn compute_map_dna(heads: &[&AnalysedEvent]) -> Option<MapDna> {
    let n = heads.len();
    if n == 0 {
        return None;
    }
    use crate::patterns::tag;
    let nf = n as f64;
    let pct = |c: usize| 100.0 * c as f64 / nf;
    let count_mask = |mask: u32| heads.iter().filter(|a| a.tags & mask != 0).count();

    let chord_n = count_mask(tag::CHORD);
    let hand_n = count_mask(tag::HAND_CHORD);
    let ln_n = count_mask(tag::LONG_NOTE);
    let inverse_ln_n = count_mask(tag::INVERSE_LN);
    let hold_tap_n = count_mask(tag::HOLD_AND_TAP);
    let ln_any_n = count_mask(tag::LONG_NOTE | tag::HOLD_AND_TAP | tag::SHIELD | tag::REVERSE_SHIELD | tag::INVERSE_LN);
    let single_stream_n = count_mask(tag::STREAM);
    let js_n = count_mask(tag::JUMPSTREAM);
    let hs_n = count_mask(tag::HANDSTREAM);
    let any_stream_n = count_mask(tag::STREAM | tag::JUMPSTREAM | tag::HANDSTREAM | tag::BROKEN_STREAM);
    let fast_jack_n = count_mask(tag::MINIJACK | tag::LONGJACK | tag::CHORDJACK);
    let longjack_n = count_mask(tag::LONGJACK);
    let chordjack_n = count_mask(tag::CHORDJACK);
    let tech_mask = tag::TRILL
        | tag::JUMPTRILL
        | tag::SPLIT_CHORDTRILL
        | tag::STAIRCASE
        | tag::ROLL
        | tag::RUNNING_MAN
        | tag::ANCHOR
        | tag::GALLOP
        | tag::FLAM
        | tag::SHIELD
        | tag::REVERSE_SHIELD;
    let tech_n = count_mask(tech_mask);

    let chord_pct = pct(chord_n);
    let hand_quad_pct = pct(hand_n);
    let ln_pct = pct(ln_n);
    let inverse_ln_pct = pct(inverse_ln_n);
    let hold_tap_pct = pct(hold_tap_n);
    let single_stream_pct = pct(single_stream_n);
    let js_pct = pct(js_n);
    let hs_pct = pct(hs_n);
    let stream_pct = pct(any_stream_n);
    let jack_pct = pct(fast_jack_n);
    let longjack_pct = pct(longjack_n);
    let chordjack_pct = pct(chordjack_n);
    let tech_pct = pct(tech_n);

    let mut nps_vals: Vec<f64> = heads.iter().map(|a| a.local_nps).filter(|v| v.is_finite()).collect();
    nps_vals.sort_by(|a, b| a.total_cmp(b));
    let peak_nps = nps_vals.last().copied().unwrap_or(0.0);
    let median_nps = if nps_vals.is_empty() { 0.0 } else { nps_vals[nps_vals.len() / 2] };

    // Rank VSRG skillset archetypes (Etterna MinaCalc / osu!mania / Quaver styles) strictly from exact note shares.
    let mut candidates: Vec<(&'static str, f64, &'static str)> = Vec::new(); // (label, score, family)
    if inverse_ln_pct >= 28.0 && ln_pct >= 42.0 {
        candidates.push(("Inverse LN", ln_pct + inverse_ln_pct * 0.25, "ln"));
    } else if ln_pct >= 42.0 {
        candidates.push(("Long Notes", ln_pct, "ln"));
    } else if ln_pct >= 22.0 && (hold_tap_pct >= 10.0 || ln_pct >= 28.0) {
        candidates.push(("LN Hybrid", ln_pct + hold_tap_pct * 0.5, "ln"));
    }
    if hs_pct >= 14.0 || (hs_pct >= 10.0 && hand_quad_pct >= 8.0) {
        candidates.push(("Handstream", hs_pct + hand_quad_pct * 0.25, "stream"));
    } else if js_pct >= 14.0 {
        candidates.push(("Jumpstream", js_pct, "stream"));
    } else if single_stream_pct >= 16.0 || stream_pct >= 22.0 {
        candidates.push(("Stream", stream_pct, "stream"));
    }
    if chordjack_pct >= 12.0 || (chord_pct >= 40.0 && jack_pct >= 18.0) {
        candidates.push(("Chordjack", chordjack_pct.max(jack_pct * 0.85), "jack"));
    } else if longjack_pct >= 8.0 || jack_pct >= 22.0 {
        candidates.push(("Jackspeed", jack_pct.max(longjack_pct * 1.5), "jack"));
    }
    let standalone_chord_n = heads
        .iter()
        .filter(|a| a.tags & tag::CHORD != 0 && a.tags & (tag::HANDSTREAM | tag::JUMPSTREAM | tag::CHORDJACK) == 0)
        .count();
    let standalone_chord_pct = pct(standalone_chord_n);
    if tech_pct >= 24.0 {
        candidates.push(("Technical", tech_pct, "tech"));
    }
    if standalone_chord_pct >= 25.0 {
        candidates.push(("Chords", standalone_chord_pct * 0.9, "chord"));
    }
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));

    let (primary_style, primary_family) = candidates
        .first()
        .map(|&(name, _, fam)| (name.to_string(), fam))
        .unwrap_or_else(|| {
            if peak_nps < 6.0 {
                ("Light Rice".to_string(), "rice")
            } else {
                ("Rice / Balanced".to_string(), "rice")
            }
        });
    let secondary_style = candidates
        .iter()
        .skip(1)
        .find(|&&(_, score, fam)| fam != primary_family && score >= 14.0)
        .map(|&(name, _, _)| name.to_string());

    let stream_label = if hs_n >= js_n && hs_n >= single_stream_n && hs_n > 0 {
        "Handstreams"
    } else if js_n >= single_stream_n && js_n > 0 {
        "Jumpstreams"
    } else {
        "Streams"
    };
    let stream_detail = {
        let mut parts = Vec::new();
        if hs_pct >= 5.0 { parts.push(format!("{:.0}% HS", hs_pct)); }
        if js_pct >= 5.0 { parts.push(format!("{:.0}% JS", js_pct)); }
        if single_stream_pct >= 5.0 { parts.push(format!("{:.0}% single", single_stream_pct)); }
        parts.join(" · ")
    };
    let chord_detail = if hand_quad_pct >= 3.0 {
        format!("{:.0}% hands/quads", hand_quad_pct)
    } else {
        String::new()
    };
    let jack_detail = if chordjack_pct >= 5.0 {
        format!("{:.0}% chordjacks", chordjack_pct)
    } else if longjack_pct >= 4.0 {
        format!("{:.0}% longjacks", longjack_pct)
    } else {
        String::new()
    };
    let ln_detail = if inverse_ln_pct >= 18.0 {
        format!("{:.0}% LNs · {:.0}% inverse", ln_pct, inverse_ln_pct)
    } else if hold_tap_pct >= 4.0 {
        format!("{:.0}% LNs · {:.0}% hold+tap", ln_pct, hold_tap_pct)
    } else if ln_pct >= 2.0 {
        format!("{:.0}% LN heads", ln_pct)
    } else {
        String::new()
    };
    let tech_detail = {
        let mut parts = Vec::new();
        let trill_p = pct(count_mask(tag::TRILL | tag::JUMPTRILL | tag::SPLIT_CHORDTRILL));
        let stair_p = pct(count_mask(tag::STAIRCASE | tag::ROLL));
        let gallop_flam_p = pct(count_mask(tag::GALLOP | tag::FLAM));
        let anchor_rm_p = pct(count_mask(tag::ANCHOR | tag::RUNNING_MAN));
        if trill_p >= 6.0 { parts.push(format!("{:.0}% trills", trill_p)); }
        if stair_p >= 6.0 { parts.push(format!("{:.0}% rolls/stairs", stair_p)); }
        if anchor_rm_p >= 5.0 { parts.push(format!("{:.0}% anchors", anchor_rm_p)); }
        if gallop_flam_p >= 4.0 { parts.push(format!("{:.0}% gallops/flams", gallop_flam_p)); }
        parts.join(" · ")
    };

    let mut skillset_bars = vec![
        SkillsetShare { key: "streams".into(), label: stream_label.into(), pct: stream_pct, count: any_stream_n, detail: stream_detail },
        SkillsetShare { key: "chords".into(), label: "Chords & hands".into(), pct: chord_pct, count: chord_n, detail: chord_detail },
        SkillsetShare { key: "jacks".into(), label: "Jacks & CJ".into(), pct: jack_pct, count: fast_jack_n, detail: jack_detail },
        SkillsetShare { key: "ln".into(), label: "Long notes".into(), pct: pct(ln_any_n), count: ln_any_n, detail: ln_detail },
        SkillsetShare { key: "tech".into(), label: "Technical".into(), pct: tech_pct, count: tech_n, detail: tech_detail },
    ];
    skillset_bars.sort_by(|a, b| b.pct.total_cmp(&a.pct));

    let style_pair = match &secondary_style {
        Some(sec) => format!("{primary_style} · {sec}"),
        None => primary_style.clone(),
    };
    let mut traits = Vec::new();
    if chord_pct >= 25.0 {
        if hand_quad_pct >= 10.0 {
            traits.push(format!("{:.0}% chords ({:.0}% hands)", chord_pct, hand_quad_pct));
        } else {
            traits.push(format!("{:.0}% chords", chord_pct));
        }
    }
    if ln_pct >= 15.0 {
        traits.push(format!("{:.0}% long notes", ln_pct));
    }
    if jack_pct >= 15.0 {
        traits.push(format!("{:.0}% jacks", jack_pct));
    }
    traits.push(format!("peak {:.1} nps", peak_nps));
    let summary = format!("{style_pair} — {}", traits.join(", "));

    Some(MapDna {
        primary_style,
        secondary_style,
        summary,
        note_count: n,
        peak_nps,
        median_nps,
        chord_pct,
        hand_quad_pct,
        ln_pct,
        jack_pct,
        stream_pct,
        tech_pct,
        skillset_bars,
    })
}

fn worst_mistake_cluster_ms(members: &[&AnalysedEvent], rate: f64, great_real_ms: f64) -> Option<i32> {
    let win_song = (12_000.0 * rate).round() as i32;
    let bad: Vec<(i32, f64)> = members
        .iter()
        .filter_map(|a| {
            let weight = if a.e.judgement == Judgement::Miss {
                3.0
            } else if a.e.judgement as usize >= Judgement::Great as usize {
                1.5
            } else if a.e.hit_error_ms.is_some_and(|e| e.abs() > great_real_ms) {
                1.0
            } else {
                return None;
            };
            Some((a.e.target_ms, weight))
        })
        .collect();
    if bad.is_empty() {
        return None;
    }
    let mut best_score = -1.0f64;
    let mut best_t = bad[0].0;
    let mut j = 0usize;
    let mut score = 0.0f64;
    for i in 0..bad.len() {
        while j < bad.len() && bad[j].0 - bad[i].0 <= win_song {
            score += bad[j].1;
            j += 1;
        }
        if score > best_score {
            best_score = score;
            best_t = bad[i].0 + ((bad[j - 1].0 - bad[i].0) / 2);
        }
        score -= bad[i].1;
    }
    Some(best_t)
}

fn compute_accuracy_breakdown(
    events: &[AnalysedEvent],
    heads: &[&AnalysedEvent],
    heads_summary: &Summary,
    rate: f64,
    windows_ms: [f32; 6],
) -> Option<AccuracyBreakdown> {
    let total_events = events.len();
    if total_events == 0 {
        return None;
    }
    let real_w = windows_ms.map(|w| w as f64 / rate);
    let actual_accuracy = accuracy_of(events.iter().map(|a| &a.e.judgement));
    let shift = if heads_summary.median.is_finite() { heads_summary.median } else { 0.0 };

    let mut counts = [0usize; 6];
    let mut centered_counts = [0usize; 6];
    let mut centered_js = Vec::with_capacity(total_events);
    for a in events {
        counts[a.e.judgement as usize] += 1;
        let cj = rejudge_shifted(a, shift, real_w);
        centered_counts[cj as usize] += 1;
        centered_js.push(cj);
    }
    let centered_accuracy = accuracy_of(centered_js.iter());
    let nf = total_events as f64;

    let mut loss_by_judgement = [0.0f64; 6];
    for i in 0..6 {
        loss_by_judgement[i] = counts[i] as f64 * (100.0 - ACC_WEIGHT[i]) / nf;
    }

    let total_loss = (100.0 - actual_accuracy).max(0.0);
    let loss_from_misses = loss_by_judgement[5].min(total_loss);
    let non_miss_loss = (total_loss - loss_from_misses).max(0.0);
    let loss_from_bias = (centered_accuracy - actual_accuracy).max(0.0).min(non_miss_loss);
    let loss_from_spread = (non_miss_loss - loss_from_bias).max(0.0);
    let hit_rate_pct = 100.0 * (total_events - counts[5]) as f64 / nf;

    let actual_grade = quaver_grade(actual_accuracy).to_string();
    let centered_grade = quaver_grade(centered_accuracy).to_string();

    // Plain-English 1-sentence diagnosis of why the accuracy landed where it did.
    let takeaway = if total_loss < 1.5 {
        format!("Dialed in — you hit {:.1}% of notes with minimal timing loss.", hit_rate_pct)
    } else if loss_from_bias >= 3.0 && loss_from_bias >= loss_from_spread * 1.15 && loss_from_bias >= loss_from_misses * 1.15 {
        let dir = if shift < 0.0 { "early" } else { "late" };
        format!(
            "You hit {:.1}% of the notes — {:.1}% of your missing accuracy came from landing {:.0} ms {dir}. With these exact hands centered at 0 ms, this play would be {:.1}% ({centered_grade}).",
            hit_rate_pct, loss_from_bias, shift.abs(), centered_accuracy
        )
    } else if loss_from_misses >= loss_from_spread && loss_from_misses >= loss_from_bias && loss_from_misses >= 2.0 {
        format!(
            "Misses cost {:.1}% ({} missed notes), while timing spread cost {:.1}% and bias cost {:.1}%.",
            loss_from_misses, counts[5], loss_from_spread, loss_from_bias
        )
    } else if loss_from_bias >= 2.0 {
        let dir = if shift < 0.0 { "early" } else { "late" };
        format!(
            "Split between timing spread (−{:.1}%) and landing {:.0} ms {dir} (−{:.1}%); centering alone would raise this play to {:.1}% ({centered_grade}).",
            loss_from_spread, shift.abs(), loss_from_bias, centered_accuracy
        )
    } else {
        format!(
            "Your timing was well-centered ({:+.1} ms) — {:.1}% of lost accuracy came from hit-to-hit spread and {:.1}% from misses.",
            shift, loss_from_spread, loss_from_misses
        )
    };

    // Strongest vs. costliest concrete patterns (skip meta-density tags so every chip is a concrete pattern).
    let overall_head_acc = accuracy_of(heads.iter().map(|a| &a.e.judgement));
    let overall_head_miss = if heads.is_empty() {
        0.0
    } else {
        heads.iter().filter(|a| a.e.judgement == Judgement::Miss).count() as f64 / heads.len() as f64
    };
    let mut impacts: Vec<PatternImpact> = Vec::new();
    for tm in &TAG_META {
        if tm.bit == crate::patterns::tag::DENSE_BURST || tm.bit == crate::patterns::tag::DENSITY_JUMP {
            continue;
        }
        let members: Vec<&AnalysedEvent> = heads.iter().copied().filter(|a| a.tags & tm.bit != 0).collect();
        if members.len() < 15 {
            continue;
        }
        let n_miss = members.iter().filter(|a| a.e.judgement == Judgement::Miss).count();
        let errs = hit_errors(members.iter().copied());
        let sum = stats::summarize(&errs);
        let acc = accuracy_of(members.iter().map(|a| &a.e.judgement));
        let c_js: Vec<Judgement> = members.iter().map(|a| rejudge_shifted(a, shift, real_w)).collect();
        let c_acc = accuracy_of(c_js.iter());
        let loss_pts: f64 = members.iter().map(|a| (100.0 - ACC_WEIGHT[a.e.judgement as usize]) / nf).sum();
        let worst_ms = worst_mistake_cluster_ms(&members, rate, real_w[2]);
        impacts.push(PatternImpact {
            key: format!("pattern:{}", tm.key),
            tag_bit: tm.bit,
            label: tm.label.into(),
            category: tm.category.into(),
            n_events: members.len(),
            n_miss,
            accuracy: acc,
            centered_accuracy: c_acc,
            mad: sum.mad,
            median: sum.median,
            miss_rate: n_miss as f64 / members.len() as f64,
            acc_loss_pts: loss_pts,
            worst_section_ms: worst_ms,
        });
    }

    let mut strongest: Vec<PatternImpact> = impacts
        .iter()
        .filter(|p| p.n_events >= 20 && p.accuracy.is_finite() && p.accuracy >= overall_head_acc - 0.5 && p.miss_rate <= 0.05)
        .cloned()
        .collect();
    strongest.sort_by(|a, b| {
        b.accuracy
            .total_cmp(&a.accuracy)
            .then_with(|| a.mad.total_cmp(&b.mad))
    });
    strongest.truncate(2);

    let mut costliest: Vec<PatternImpact> = impacts
        .iter()
        .filter(|p| {
            p.accuracy.is_finite()
                && (p.accuracy < overall_head_acc - 1.5
                    || p.miss_rate > overall_head_miss + 0.015
                    || (p.acc_loss_pts >= 2.0 && p.accuracy < 96.0))
        })
        .cloned()
        .collect();
    // Sort by centered accuracy gap + total accuracy points lost so truly tough patterns rise to the top.
    costliest.sort_by(|a, b| {
        b.acc_loss_pts
            .total_cmp(&a.acc_loss_pts)
            .then_with(|| a.accuracy.total_cmp(&b.accuracy))
    });
    // Avoid duplicating a pattern in both strongest and costliest.
    let strong_keys: Vec<String> = strongest.iter().map(|s| s.key.clone()).collect();
    costliest.retain(|c| !strong_keys.contains(&c.key));
    costliest.truncate(3);

    Some(AccuracyBreakdown {
        actual_accuracy,
        centered_accuracy,
        actual_grade,
        centered_grade,
        center_shift_ms: shift,
        loss_from_bias,
        loss_from_spread,
        loss_from_misses,
        counts,
        centered_counts,
        loss_by_judgement,
        total_events,
        hit_rate_pct,
        takeaway,
        strongest_patterns: strongest,
        costliest_patterns: costliest,
    })
}

pub fn density_bin(nps: f64) -> usize {
    match nps {
        x if x < 4.0 => 0,
        x if x < 8.0 => 1,
        x if x < 12.0 => 2,
        x if x < 16.0 => 3,
        _ => 4,
    }
}

#[cfg(test)]
pub(crate) mod synth {
    //! Synthetic sessions with known properties.
    use super::*;
    use crate::stats::Rng;

    pub fn normal(rng: &mut Rng) -> f64 {
        let u1 = ((rng.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        let u2 = (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    fn judge(err: f64) -> Judgement {
        let a = err.abs();
        let w = [18.0, 43.0, 76.0, 106.0, 127.0];
        for (i, x) in w.iter().enumerate() {
            if a <= *x {
                return Judgement::from_index(i);
            }
        }
        Judgement::Miss
    }

    /// `f(index, lane, nps) -> (bias, sd)` describes the generating process.
    pub fn session(n: usize, keys: u8, seed: u64, f: impl Fn(usize, u8, f64) -> (f64, f64)) -> Vec<AnalysedEvent> {
        let mut rng = Rng::new(seed);
        (0..n)
            .map(|i| {
                let lane = (i % keys as usize) as u8 + 1;
                let nps = if i < n / 2 { 3.0 } else { 14.0 };
                let (b, s) = f(i, lane, nps);
                let err = b + s * normal(&mut rng);
                let j = judge(err);
                let t = (i as i32) * 150;
                AnalysedEvent {
                    e: JudgedEvent {
                        note_index: i,
                        lane,
                        kind: EventKind::Head,
                        target_ms: t,
                        input_ms: (j != Judgement::Miss).then(|| t + err.round() as i32),
                        judgement: j,
                        game_hit_difference: (j != Judgement::Miss).then(|| -(err.round() as i32)),
                        hit_error_ms: (j != Judgement::Miss).then_some(err),
                        miss_kind: (j == Judgement::Miss).then_some(MissKind::NoInput),
                    },
                    tags: 0,
                    local_nps: nps,
                    position: i as f64 / n as f64,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::synth::session;
    use super::*;
    const W: [f32; 6] = [18.0, 43.0, 76.0, 106.0, 127.0, 164.0];

    fn has(a: &SessionAnalysis, key: &str) -> bool {
        a.insights.iter().any(|i| i.key == key)
    }

    #[test]
    fn analysis_with_nan_fields_round_trips_through_json() {
        // Real imports produce NaN here (e.g. accuracy of a group with no judged notes, SD of one hit);
        // JSON stores NaN as null, which must load back as NaN.
        let mut a = analyse(&session(300, 4, 11, |_, _, _| (0.0, 15.0)), 1.0, W);
        a.thirds[0].accuracy = f64::NAN;
        a.lanes[0].summary.sd = f64::NAN;
        a.sections[0].median = f64::NAN;
        let json = serde_json::to_string(&a).unwrap();
        assert!(json.contains("null"));
        let back: SessionAnalysis = serde_json::from_str(&json).expect("stored analysis must load again");
        assert!(back.thirds[0].accuracy.is_nan() && back.lanes[0].summary.sd.is_nan() && back.sections[0].median.is_nan());
        assert_eq!(back.heads.n, a.heads.n);
        assert!((back.heads.median - a.heads.median).abs() < 1e-9);
    }

    #[test]
    fn early_and_late_bias_are_detected_with_correct_sign() {
        let early = analyse(&session(600, 4, 1, |_, _, _| (-12.0, 15.0)), 1.0, W);
        let i = early.insights.iter().find(|i| i.key == "bias").expect("bias insight");
        assert!(i.title.contains("early"));
        assert!((early.heads.median + 12.0).abs() < 3.0);
        let late = analyse(&session(600, 4, 2, |_, _, _| (9.0, 15.0)), 1.0, W);
        assert!(late.insights.iter().any(|i| i.key == "bias" && i.title.contains("late")));
    }

    #[test]
    fn variability_without_bias_is_not_reported_as_bias() {
        let a = analyse(&session(800, 4, 3, |_, _, _| (0.0, 35.0)), 1.0, W);
        assert!(!has(&a, "bias"));
        assert!(a.heads.mad > 25.0);
    }

    #[test]
    fn lane_specific_weakness_is_found() {
        let a = analyse(&session(1200, 4, 4, |_, l, _| (0.0, if l == 3 { 30.0 } else { 10.0 })), 1.0, W);
        assert!(has(&a, "lane:3:spread"));
        assert!(!has(&a, "lane:1:spread") && !has(&a, "lane:2:spread"));
        let b = analyse(&session(1200, 4, 5, |_, l, _| (if l == 2 { 15.0 } else { 0.0 }, 10.0)), 1.0, W);
        assert!(b.insights.iter().any(|i| i.key == "lane:2:bias" && i.title.contains("later")));
    }

    #[test]
    fn density_dependent_deterioration_is_detected() {
        let a = analyse(&session(1000, 4, 6, |_, _, nps| (0.0, if nps > 10.0 { 28.0 } else { 10.0 })), 1.0, W);
        assert!(has(&a, "density:spread"));
        let calm = analyse(&session(1000, 4, 7, |_, _, _| (0.0, 12.0)), 1.0, W);
        assert!(!has(&calm, "density:spread"));
    }

    #[test]
    fn small_samples_produce_no_insights() {
        let a = analyse(&session(20, 4, 8, |_, l, _| (25.0, if l == 1 { 40.0 } else { 5.0 })), 1.0, W);
        assert!(a.insights.iter().all(|i| !i.key.starts_with("lane")));
    }

    #[test]
    fn releases_are_analysed_independently_of_heads() {
        let mut ev = session(400, 4, 9, |_, _, _| (0.0, 10.0));
        let mut rels = session(200, 4, 10, |_, _, _| (-30.0, 12.0));
        for r in &mut rels {
            r.e.kind = EventKind::Release;
        }
        ev.extend(rels);
        let a = analyse(&ev, 1.0, W);
        assert!(!has(&a, "bias"), "heads are unbiased");
        assert!(a.insights.iter().any(|i| i.key == "ln:release_bias" && i.title.contains("early")));
        assert!(a.heads.median.abs() < 3.0 && a.releases.median < -20.0);
    }

    #[test]
    fn drift_is_detected() {
        let a = analyse(&session(1500, 4, 11, |i, _, _| (-15.0 + 30.0 * i as f64 / 1500.0, 8.0)), 1.0, W);
        assert!(a.insights.iter().any(|i| i.key == "drift" && i.title.contains("later")));
    }

    #[test]
    fn invalid_rate_does_not_hang_and_hands_and_partial_final_section_are_valid() {
        let ev = session(200, 4, 12, |_, l, _| (if l <= 2 { -5.0 } else { 5.0 }, 10.0));
        let a_zero = analyse(&ev, 0.0, W);
        assert_eq!(a_zero.rate, 1.0);
        assert_eq!(a_zero.hands.len(), 2);
        assert!(a_zero.hands[0].summary.median < 0.0 && a_zero.hands[1].summary.median > 0.0);
        let a_nan = analyse(&ev, f64::NAN, W);
        assert_eq!(a_nan.rate, 1.0);
        // Final partial section should not artificially collapse NPS by dividing by 10s.
        let last_sec = a_zero.sections.last().unwrap();
        assert!(last_sec.nps.is_finite() && last_sec.nps > 0.0);
    }

    #[test]
    fn accuracy_breakdown_partitions_loss_exactly_and_isolates_bias_vs_spread() {
        // Pure -42 ms early bias with tight 10 ms hands: actual accuracy looks rough (~80-85%),
        // but centering reveals S/SS hands and attributes the loss to bias, not misses.
        let early = analyse(&session(600, 4, 21, |_, _, _| (-42.0, 10.0)), 1.0, W);
        let ab = early.accuracy_breakdown.as_ref().expect("accuracy breakdown");
        let sum = ab.actual_accuracy + ab.loss_from_bias + ab.loss_from_spread + ab.loss_from_misses;
        assert!((sum - 100.0).abs() < 1e-6, "exact partition must sum to 100, got {sum}");
        assert!(ab.centered_accuracy > ab.actual_accuracy + 10.0, "centering should recover >10% accuracy");
        assert!(ab.loss_from_bias > ab.loss_from_spread * 2.0, "bias loss should dominate");
        assert!(ab.loss_from_misses < 1.0, "tight early run should have minimal miss loss");
        assert!(ab.takeaway.contains("early"), "takeaway should name early bias: {}", ab.takeaway);

        // Centered wide-spread play: bias loss should be near 0, spread/miss loss should dominate.
        let noisy = analyse(&session(600, 4, 22, |_, _, _| (0.0, 38.0)), 1.0, W);
        let ab_n = noisy.accuracy_breakdown.as_ref().expect("accuracy breakdown");
        let sum_n = ab_n.actual_accuracy + ab_n.loss_from_bias + ab_n.loss_from_spread + ab_n.loss_from_misses;
        assert!((sum_n - 100.0).abs() < 1e-6, "noisy partition must sum to 100, got {sum_n}");
        assert!(ab_n.loss_from_bias < 1.5, "centered run should have tiny bias loss, got {}", ab_n.loss_from_bias);
        assert!(ab_n.loss_from_spread > 5.0, "wide spread should produce spread loss");
    }

    #[test]
    fn map_dna_classifies_handstream_and_ln_charts_and_ranks_patterns() {
        use crate::patterns::tag;
        // Handstream + Chord chart where chordjacks are rough and single streams are clean.
        let mut ev = session(400, 4, 31, |i, _, _| {
            if i < 200 { (0.0, 9.0) } else { (0.0, 36.0) }
        });
        for (i, a) in ev.iter_mut().enumerate() {
            if i < 200 {
                a.tags = tag::HANDSTREAM | tag::CHORD | tag::HAND_CHORD;
            } else {
                a.tags = tag::CHORDJACK | tag::CHORD | tag::JACK;
            }
        }
        let a = analyse(&ev, 1.0, W);
        let dna = a.map_dna.as_ref().expect("map dna");
        assert_eq!(dna.primary_style, "Handstream");
        assert_eq!(dna.secondary_style.as_deref(), Some("Chordjack"));
        assert!((dna.chord_pct - 100.0).abs() < 0.1);
        let ab = a.accuracy_breakdown.as_ref().expect("accuracy breakdown");
        assert!(ab.strongest_patterns.iter().any(|p| p.key == "pattern:handstream"));
        assert!(ab.costliest_patterns.iter().any(|p| p.key == "pattern:chordjack"));
        assert!(ab.costliest_patterns[0].worst_section_ms.is_some());

        // Heavy LN chart -> primary style Long Notes.
        let mut ln_ev = session(200, 4, 32, |_, _, _| (0.0, 12.0));
        for a in &mut ln_ev {
            a.tags = tag::LONG_NOTE | tag::HOLD_AND_TAP;
        }
        let a_ln = analyse(&ln_ev, 1.0, W);
        assert_eq!(a_ln.map_dna.as_ref().unwrap().primary_style, "Long Notes");
    }

    #[test]
    fn co_hold_detects_same_hand_co_onset_and_separates_mid_hold_and_baseline() {
        let mut events = Vec::new();
        let mut inputs = Vec::new();
        let mut note_idx = 0usize;

        let push_tap = |events: &mut Vec<AnalysedEvent>,
                        inputs: &mut Vec<InputEvent>,
                        idx: &mut usize,
                        lane: u8,
                        t_ms: i32,
                        dwell_ms: i32| {
            let ni = *idx;
            *idx += 1;
            events.push(AnalysedEvent {
                e: JudgedEvent {
                    note_index: ni,
                    lane,
                    kind: EventKind::Head,
                    target_ms: t_ms,
                    input_ms: Some(t_ms),
                    judgement: Judgement::Marv,
                    game_hit_difference: Some(0),
                    hit_error_ms: Some(0.0),
                    miss_kind: None,
                },
                tags: 0,
                local_nps: 4.0,
                position: 0.2,
            });
            inputs.push(InputEvent { time_ms: t_ms, lane, kind: InputKind::Press });
            inputs.push(InputEvent { time_ms: t_ms + dwell_ms, lane, kind: InputKind::Release });
        };

        let push_ln = |events: &mut Vec<AnalysedEvent>,
                       inputs: &mut Vec<InputEvent>,
                       idx: &mut usize,
                       lane: u8,
                       start_ms: i32,
                       end_ms: i32| {
            let ni = *idx;
            *idx += 1;
            events.push(AnalysedEvent {
                e: JudgedEvent {
                    note_index: ni,
                    lane,
                    kind: EventKind::Head,
                    target_ms: start_ms,
                    input_ms: Some(start_ms),
                    judgement: Judgement::Marv,
                    game_hit_difference: Some(0),
                    hit_error_ms: Some(0.0),
                    miss_kind: None,
                },
                tags: crate::patterns::tag::LONG_NOTE,
                local_nps: 4.0,
                position: 0.5,
            });
            events.push(AnalysedEvent {
                e: JudgedEvent {
                    note_index: ni,
                    lane,
                    kind: EventKind::Release,
                    target_ms: end_ms,
                    input_ms: Some(end_ms),
                    judgement: Judgement::Marv,
                    game_hit_difference: Some(0),
                    hit_error_ms: Some(0.0),
                    miss_kind: None,
                },
                tags: crate::patterns::tag::LONG_NOTE,
                local_nps: 4.0,
                position: 0.5,
            });
            inputs.push(InputEvent { time_ms: start_ms, lane, kind: InputKind::Press });
            inputs.push(InputEvent { time_ms: end_ms, lane, kind: InputKind::Release });
        };

        // 20 baseline isolated taps with ~110 ms normal dwell.
        for i in 0..20 {
            let t = 1_000 + i * 300;
            push_tap(&mut events, &mut inputs, &mut note_idx, ((i % 4) + 1) as u8, t, 110);
        }

        // 8 same-hand LN+Tap co-onsets (lane 1 LN 400 ms + lane 2 tap held 380 ms -> 7/8 co-held, 1 clean 100 ms).
        for i in 0..8 {
            let t = 10_000 + i * 1_000;
            push_ln(&mut events, &mut inputs, &mut note_idx, 1, t, t + 400);
            let dwell = if i < 7 { 380 } else { 100 };
            push_tap(&mut events, &mut inputs, &mut note_idx, 2, t, dwell);
        }

        // 6 opposite-hand LN+Tap co-onsets (lane 1 LN 400 ms + lane 3 tap clean 110 ms -> 0% co-held).
        for i in 0..6 {
            let t = 20_000 + i * 1_000;
            push_ln(&mut events, &mut inputs, &mut note_idx, 1, t, t + 400);
            push_tap(&mut events, &mut inputs, &mut note_idx, 3, t, 110);
        }

        // 5 same-hand mid-hold taps (lane 1 LN 600 ms, lane 2 tap at +150 ms, held 110 ms -> 0% co-held).
        for i in 0..5 {
            let t = 30_000 + i * 1_000;
            push_ln(&mut events, &mut inputs, &mut note_idx, 1, t, t + 600);
            push_tap(&mut events, &mut inputs, &mut note_idx, 2, t + 150, 110);
        }

        inputs.sort_by_key(|ev| ev.time_ms);
        let a = analyse_with_inputs(&events, &inputs, 4, 1.0, W);
        let ch = a.co_hold.as_ref().expect("co_hold stats should populate");

        assert_eq!(ch.baseline_n, 20);
        assert!((ch.baseline_tap_dwell_ms - 110.0).abs() < 1.0);
        assert!((ch.threshold_ms - 180.0).abs() < 1.0);

        assert_eq!(ch.co_onset_same_hand.n, 8);
        assert_eq!(ch.co_onset_same_hand.co_held, 7);
        assert!((ch.co_onset_same_hand.co_hold_rate - 0.875).abs() < 1e-6);
        assert!((ch.co_onset_same_hand.median_dwell_ms - 380.0).abs() < 1.0);

        assert_eq!(ch.co_onset_opp_hand.n, 6);
        assert_eq!(ch.co_onset_opp_hand.co_held, 0);

        assert_eq!(ch.mid_hold_same_hand.n, 5);
        assert_eq!(ch.mid_hold_same_hand.co_held, 0);

        // VerifiedMeasurement insight emitted for same-hand co-hold.
        let ins = a.insights.iter().find(|i| i.key == "ln:co_hold_same_hand").expect("co_hold insight");
        assert_eq!(ins.category, InsightCategory::Measured);

        // Training metric_value & template_for integrate cleanly.
        let (mv, mn) = crate::training::metric_value(&a, "ln:co_hold_same_hand").expect("metric_value");
        assert_eq!(mn, 8);
        assert!((mv - 87.5).abs() < 1e-6);
        let tpl = crate::training::template_for("ln:co_hold_same_hand").expect("template");
        assert_eq!(tpl.metric_key, "ln:co_hold_same_hand");
        assert_eq!(crate::training::metric_unit(&tpl.metric_key), "%");
    }

    #[test]
    fn sparse_replays_use_authoritative_key_counts_for_hand_splits() {
        // Early-ended 7K replay that only contains notes in lanes 1..5 must still classify
        // lane 4 as center thumb and lane 5 as right hand (not lane 3 as center of a 5K chart).
        let mut events = Vec::new();
        for i in 0..50 {
            let lane = (i % 5) as u8 + 1;
            let t = 1_000 + i * 200;
            events.push(AnalysedEvent {
                e: JudgedEvent {
                    note_index: i as usize,
                    lane,
                    kind: EventKind::Head,
                    target_ms: t,
                    input_ms: Some(t + 5),
                    judgement: Judgement::Marv,
                    game_hit_difference: Some(-5),
                    hit_error_ms: Some(5.0),
                    miss_kind: None,
                },
                tags: 0,
                local_nps: 5.0,
                position: i as f64 / 50.0,
            });
        }
        let a = analyse_with_inputs(&events, &[], 7, 1.0, W);
        let left = a.hands.iter().find(|h| h.key == "hand:left").expect("left hand");
        let center = a.hands.iter().find(|h| h.key == "hand:center").expect("center thumb");
        let right = a.hands.iter().find(|h| h.key == "hand:right").expect("right hand");
        // Lanes 1, 2, 3 -> 30 hits; lane 4 -> 10 hits; lane 5 -> 10 hits.
        assert_eq!(left.n_hits, 30);
        assert_eq!(center.n_hits, 10);
        assert_eq!(right.n_hits, 10);

        for (keys, expected) in [
            (1, [0, 10, 0]),
            (5, [20, 10, 20]),
            (6, [30, 0, 20]),
            (8, [40, 0, 10]),
            (9, [40, 10, 0]),
            (10, [50, 0, 0]),
        ] {
            let source = if keys == 1 { events.chunks_exact(5).map(|chunk| chunk[0].clone()).collect() }
                         else { events.clone() };
            let a = analyse_with_inputs(&source, &[], keys, 1.0, W);
            let hits = ["hand:left", "hand:center", "hand:right"]
                .map(|key| a.hands.iter().find(|h| h.key == key).map_or(0, |h| h.n_hits));
            assert_eq!(hits, expected, "{keys}K");
        }
    }
}
