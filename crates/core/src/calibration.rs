//! Calibration statistics: tap tests, loopback, device comparison and
//! evidence-gated offset recommendations.
//!
//! What each measurement can and cannot tell you is part of the result,
//! because tap tests always include the player's own anticipation.

use crate::stats::{self, Interval, Summary};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestKind {
    AudioTap,
    VisualTap,
    AudioVisualTap,
    Loopback,
}

impl TestKind {
    pub fn components(self) -> &'static str {
        match self {
            TestKind::AudioTap => "your auditory anticipation + audio output latency not reported by the OS + keyboard/input latency",
            TestKind::VisualTap => "your visual anticipation + display/compositor latency after the frame was submitted + keyboard/input latency",
            TestKind::AudioVisualTap => "your combined audio-visual timing + the faster of the audio/display paths (roughly) + input latency",
            TestKind::Loopback => "audio output latency + sound travel + microphone/input path latency (round trip)",
        }
    }
    pub fn limitations(self) -> &'static [&'static str] {
        match self {
            TestKind::AudioTap | TestKind::VisualTap | TestKind::AudioVisualTap => &[
                "People typically tap tens of milliseconds ahead of a regular beat (negative mean asynchrony, Repp 2005; Repp & Su 2013), and the amount differs between sound, moving visual targets, and static flashes (Hove et al. 2010, 2013), so a tap test cannot isolate absolute hardware latency.",
                "Live visual error feedback alters natural anticipation mid-run (Aschersleben 2002), so blind runs are preferred when comparing setups.",
                "Software timestamps start when the OS delivers the key event; switch actuation and USB polling happen before that and are invisible here.",
                "Use the result to compare setups under the same conditions (A/B), not as an absolute latency figure.",
            ],
            TestKind::Loopback => &[
                "Measures output and input together using chirp matched-filter cross-correlation. Without a known input latency it is only an upper bound on output latency.",
                "Acoustic measurement includes the microphone and its driver; digital loopback would skip the headphones' own processing.",
                "Bluetooth latency can vary between connections; repeat after reconnecting.",
            ],
        }
    }
}

/// One tap-test run. All times are in the same clock (ms).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapRun {
    pub kind: TestKind,
    pub interval_ms: f64,
    pub stimuli_ms: Vec<f64>,
    pub taps_ms: Vec<f64>,
    /// Leading stimuli ignored while the player locks on to the beat.
    pub warmup: usize,
    /// Latency the platform reported and that is already subtracted from `stimuli_ms` (informational).
    pub reported_latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapResult {
    pub kind: TestKind,
    pub n_stimuli: usize,
    pub n_matched: usize,
    pub n_extra_taps: usize,
    pub offsets_ms: Vec<f64>,
    pub summary: Summary,
    pub median_ci: Option<Interval>,
    pub drift_ms_per_min: Option<f64>,
    pub sufficient: bool,
    pub components: String,
    pub limitations: Vec<String>,
    pub notes: Vec<String>,
}

pub const MIN_MATCHED: usize = 20;
pub const MAX_CI_WIDTH_MS: f64 = 16.0;

/// Match each stimulus to at most one tap within ±interval/2 and summarise `tap - stimulus`.
pub fn analyse_taps(run: &TapRun) -> TapResult {
    let half = run.interval_ms / 2.0;
    let mut taps = run.taps_ms.clone();
    taps.sort_by(|a, b| a.total_cmp(b));
    let mut used = vec![false; taps.len()];
    let mut offsets = Vec::new();
    let mut times = Vec::new();
    for (k, &s) in run.stimuli_ms.iter().enumerate() {
        let mut best: Option<(usize, f64)> = None;
        for (i, &t) in taps.iter().enumerate() {
            let d = t - s;
            if used[i] || d.abs() > half {
                continue;
            }
            if best.is_none_or(|(_, bd)| d.abs() < bd.abs()) {
                best = Some((i, d));
            }
        }
        if let Some((i, d)) = best {
            used[i] = true;
            if k >= run.warmup {
                offsets.push(d);
                times.push(s / 60000.0);
            }
        }
    }
    let n_matched = offsets.len();
    // Stationary block bootstrap (Politis & Romano 1994) accounts for serial autocorrelation in tap asynchronies.
    let ci = stats::stationary_bootstrap_ci(&offsets, stats::median, 7);
    // Newey–West HAC standard error (1987) prevents autocorrelation from inflating drift |t|.
    let drift = stats::linreg_hac(&times, &offsets).filter(|r| r.t().abs() > 2.5).map(|r| r.slope);
    let sufficient = n_matched >= MIN_MATCHED && ci.is_some_and(|c| c.hi - c.lo <= MAX_CI_WIDTH_MS);
    let mut notes = Vec::new();
    if n_matched < MIN_MATCHED {
        notes.push(format!("Only {n_matched} usable taps; at least {MIN_MATCHED} are needed."));
    }
    if let Some(c) = ci {
        if c.hi - c.lo > MAX_CI_WIDTH_MS {
            notes.push(format!("Too variable for a reliable estimate (95% CI is {:.1} ms wide; need <= {MAX_CI_WIDTH_MS} ms). Try a longer run.", c.hi - c.lo));
        }
    }
    let extra = used.iter().filter(|u| !**u).count();
    if extra > run.stimuli_ms.len() / 10 {
        notes.push(format!("{extra} taps did not match any beat."));
    }
    if let Some(d) = drift {
        notes.push(format!("Your taps drifted {d:+.1} ms/min during the run."));
    }
    TapResult {
        kind: run.kind,
        n_stimuli: run.stimuli_ms.len(),
        n_matched,
        n_extra_taps: extra,
        summary: stats::summarize(&offsets),
        offsets_ms: offsets,
        median_ci: ci,
        drift_ms_per_min: drift,
        sufficient,
        components: run.kind.components().into(),
        limitations: run.kind.limitations().iter().map(|s| s.to_string()).collect(),
        notes,
    }
}

/// Loopback: per-click delay from scheduled output to detected onset at the input (same clock).
pub fn analyse_loopback(scheduled_ms: &[f64], onsets_ms: &[f64], interval_ms: f64) -> TapResult {
    // Onsets can only come after the click: match forward within one interval (sorted defensively).
    let mut sched = scheduled_ms.to_vec();
    sched.sort_by(|a, b| a.total_cmp(b));
    let mut onsets = onsets_ms.to_vec();
    onsets.sort_by(|a, b| a.total_cmp(b));
    let mut delays = Vec::new();
    let mut j = 0;
    for &s in &sched {
        while j < onsets.len() && onsets[j] < s {
            j += 1;
        }
        if j < onsets.len() && onsets[j] - s < interval_ms * 0.85 {
            delays.push(onsets[j] - s);
            j += 1;
        }
    }
    let ci = stats::bootstrap_ci(&delays, stats::median, 9);
    let mut notes = Vec::new();
    if delays.len() < scheduled_ms.len() * 8 / 10 {
        notes.push(format!(
            "Only {} of {} clicks were detected; raise the volume or move the microphone closer.",
            delays.len(),
            scheduled_ms.len()
        ));
    }
    TapResult {
        kind: TestKind::Loopback,
        n_stimuli: scheduled_ms.len(),
        n_matched: delays.len(),
        n_extra_taps: onsets_ms.len().saturating_sub(delays.len()),
        summary: stats::summarize(&delays),
        sufficient: delays.len() >= 10 && ci.is_some_and(|c| c.hi - c.lo <= 5.0),
        median_ci: ci,
        offsets_ms: delays,
        drift_ms_per_min: None,
        components: TestKind::Loopback.components().into(),
        limitations: TestKind::Loopback.limitations().iter().map(|s| s.to_string()).collect(),
        notes,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comparison {
    pub label_a: String,
    pub label_b: String,
    /// median(A) - median(B) with 95% CI.
    pub difference: Option<Interval>,
    pub conclusive: bool,
    pub explanation: String,
}

/// Compare two sets of offsets (e.g. two devices, or before/after an offset change).
pub fn compare(label_a: &str, a: &[f64], label_b: &str, b: &[f64]) -> Comparison {
    let d = stats::bootstrap_diff(a, b, stats::median, 13);
    let conclusive = d.is_some_and(|i| i.excludes_zero());
    let explanation = match d {
        None => "Not enough taps in one of the runs to compare.".into(),
        Some(i) if conclusive => format!(
            "{label_a} measured {:+.1} ms relative to {label_b} (95% CI {:+.1} to {:+.1}). Because your own anticipation is present in both runs, this difference is attributable to the setup change only if you tested both under the same conditions.",
            i.estimate, i.lo, i.hi
        ),
        Some(i) => format!("No reliable difference ({:+.1} ms, 95% CI {:+.1} to {:+.1} includes zero).", i.estimate, i.lo, i.hi),
    };
    Comparison { label_a: label_a.into(), label_b: label_b.into(), difference: d, conclusive, explanation }
}

/// Repeatability across runs: spread of per-run medians.
pub fn repeatability(run_medians: &[f64]) -> Option<f64> {
    (run_medians.len() >= 2).then(|| stats::sd(run_medians))
}

// ---------------------------------------------------------------------------
// Offset recommendation from gameplay
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartTiming {
    pub chart_id: i64,
    pub label: String,
    /// Real-ms hit errors of note heads from validated plays on this chart.
    pub errors: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartMedian {
    pub chart_id: i64,
    pub label: String,
    pub n: usize,
    pub median: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffsetRecommendation {
    pub n_charts: usize,
    pub n_hits: usize,
    /// Median of per-chart medians (each chart weighs the same), with chart-level bootstrap CI.
    pub estimate: Option<Interval>,
    pub per_chart: Vec<ChartMedian>,
    /// Mean |held-out chart median| without and with the correction (leave-one-chart-out).
    pub held_out_before: Option<f64>,
    pub held_out_after: Option<f64>,
    pub sign_agreement: Option<f64>,
    pub recommended_change_ms: Option<i32>,
    pub current_offset_ms: Option<i32>,
    pub recommended_offset_ms: Option<i32>,
    pub reasons: Vec<String>,
    pub caveats: Vec<String>,
    /// Robust spread (MAD) of per-chart medians: how much map timing varies between charts.
    #[serde(default)]
    pub map_spread_ms: Option<f64>,
    /// Charts whose median sits far from the others; most likely mapped early/late. The median
    /// already ignores them, but they are listed so they are not mistaken for an offset problem.
    #[serde(default)]
    pub off_mapped_charts: Vec<ChartMedian>,
}

pub const MIN_CHARTS: usize = 3;
pub const MIN_HITS: usize = 300;
pub const MIN_CHART_HITS: usize = 50;

/// Quaver: `new = current + mean(target - input)` (see Quaver's own offset
/// calibration), i.e. `change = -median(input - target)` in real ms.
pub fn recommend_offset(charts: &[ChartTiming], current_offset_ms: Option<i32>) -> OffsetRecommendation {
    let per_chart: Vec<ChartMedian> = charts
        .iter()
        .filter(|c| c.errors.len() >= MIN_CHART_HITS)
        .map(|c| ChartMedian { chart_id: c.chart_id, label: c.label.clone(), n: c.errors.len(), median: stats::median(&c.errors) })
        .collect();
    let n_hits: usize = per_chart.iter().map(|c| c.n).sum();
    let mut reasons = Vec::new();
    let caveats = vec![
        "This corrects your combined timing (your tendency + current offset + hardware). It cannot say which part is hardware.".to_string(),
        "Every chart counts equally, so one heavily replayed song cannot dominate.".to_string(),
        "RhythmSync only writes to quaver.cfg when you click Apply (saving a timestamped backup first); otherwise adjust it manually in Quaver's options.".to_string(),
    ];
    let mut rec = OffsetRecommendation {
        n_charts: per_chart.len(),
        n_hits,
        estimate: None,
        per_chart: per_chart.clone(),
        held_out_before: None,
        held_out_after: None,
        sign_agreement: None,
        recommended_change_ms: None,
        current_offset_ms,
        recommended_offset_ms: None,
        reasons: Vec::new(),
        caveats,
        map_spread_ms: None,
        off_mapped_charts: Vec::new(),
    };
    if per_chart.len() < MIN_CHARTS || n_hits < MIN_HITS {
        reasons.push(format!(
            "Not enough evidence yet: need at least {MIN_CHARTS} charts with {MIN_CHART_HITS}+ hits and {MIN_HITS} hits in total (have {} charts, {n_hits} hits).",
            per_chart.len()
        ));
        rec.reasons = reasons;
        return rec;
    }
    let meds: Vec<f64> = per_chart.iter().map(|c| c.median).collect();
    let est = stats::bootstrap_ci(&meds, stats::median, 17).or_else(|| {
        // Fewer than 5 charts: bootstrap over charts is unreliable; use the range of chart medians.
        let s = stats::sorted(&meds);
        Some(Interval { estimate: stats::median(&meds), lo: s[0], hi: s[s.len() - 1] })
    });
    rec.estimate = est;
    let centre = stats::median(&meds);
    let spread = stats::mad(&meds);
    rec.map_spread_ms = Some(spread);
    let limit = (3.0 * spread).max(2.0 * MAP_DEVIATION_MS);
    rec.off_mapped_charts = per_chart.iter().filter(|c| (c.median - centre).abs() >= limit).cloned().collect();
    if spread >= 6.0 {
        rec.caveats.push(format!(
            "Map timing varies: your chart medians spread about ±{spread:.0} ms. That is normal mapping variation, so a single map that feels early or late needs a per-map local offset, not a global change."
        ));
    }
    // Leave-one-chart-out validation.
    let (mut before, mut after) = (0.0, 0.0);
    for i in 0..meds.len() {
        let others: Vec<f64> = meds.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, m)| *m).collect();
        let corr = stats::median(&others);
        before += meds[i].abs();
        after += (meds[i] - corr).abs();
    }
    let k = meds.len() as f64;
    rec.held_out_before = Some(before / k);
    rec.held_out_after = Some(after / k);
    let e = est.unwrap();
    // Exact zeros do not agree with either an early (< 0) or late (> 0) global bias.
    let agree = meds
        .iter()
        .filter(|&&m| (m > 0.0 && e.estimate > 0.0) || (m < 0.0 && e.estimate < 0.0))
        .count() as f64
        / k;
    rec.sign_agreement = Some(agree);

    if e.estimate.abs() < 3.0 {
        reasons.push(format!("Your typical error ({:+.1} ms) is within ±3 ms; no change recommended.", e.estimate));
    } else if !e.excludes_zero() {
        reasons.push(format!("Charts disagree (interval {:+.1} to {:+.1} ms includes zero); no change recommended.", e.lo, e.hi));
    } else if agree < 0.7 {
        reasons.push(format!("Only {:.0}% of charts lean the same way; no change recommended.", agree * 100.0));
    } else if after >= before {
        reasons.push("Correcting did not improve charts it was not fitted on; no change recommended.".into());
    } else {
        let change = -(e.estimate.round() as i32);
        rec.recommended_change_ms = Some(change);
        rec.recommended_offset_ms = current_offset_ms.map(|c| c + change);
        reasons.push(format!(
            "Across {} charts your hits land {:+.1} ms (interval {:+.1} to {:+.1}); {:.0}% of charts agree, and the correction reduced held-out error from {:.1} to {:.1} ms.",
            meds.len(), e.estimate, e.lo, e.hi, agree * 100.0, before / k, after / k
        ));
    }
    rec.reasons = reasons;
    rec
}

// ---------------------------------------------------------------------------
// Offset Sweet-Spot Tracker, Ear-vs-Eye Beat-Lock Diagnostic & Anti-Chasing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct OffsetPlay {
    pub play_id: i64,
    pub chart_id: i64,
    pub played_at_ms: i64,
    pub global_offset_ms: i32,
    pub visual_offset_ms: i32,
    pub local_offset_ms: i32,
    pub online_offset_ms: i32,
    pub rate: f64,
    pub scroll_speed: Option<i64>,
    pub head_median: f64,
    pub head_mad: f64,
    pub n_hits: usize,
    pub accuracy: f64,
    pub is_snapshot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffsetChangeEvent {
    pub changed_at_ms: i64,
    pub setting: String,
    pub from_value: i32,
    pub to_value: i32,
    pub hits_since_prev: usize,
    pub charts_since_prev: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffsetBucket {
    pub offset_ms: i32,
    pub verified: bool,
    pub n_plays: usize,
    pub n_charts: usize,
    pub n_hits: usize,
    pub median_bias_ms: f64,
    pub median_mad_ms: Option<f64>,
    pub avg_accuracy: f64,
    pub centered_bias_ms: Option<f64>,
    pub is_current: bool,
    pub is_sweet_spot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeatLockDiagnostic {
    /// "sound_locked" | "note_watching" | "mixed" | "insufficient"
    pub mode: String,
    pub label: String,
    pub detail: String,
    /// Estimated slope k = Δerror / Δeff_audio (≈ 1.0 when following sound, ≈ 0.0 when watching notes).
    pub slope_k: Option<f64>,
    pub slope_ci: Option<Interval>,
    pub paired_charts: usize,
    pub preliminary: bool,
    pub from_offset_ms: Option<i32>,
    pub to_offset_ms: Option<i32>,
    pub expected_shift_ms: Option<f64>,
    pub observed_shift_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffsetChasingStatus {
    pub active: bool,
    pub reasons: Vec<String>,
    pub changes_7d: usize,
    pub reversals_14d: usize,
    pub hits_at_current: usize,
    pub charts_at_current: usize,
    pub hits_needed: usize,
    pub charts_needed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffsetProfile {
    pub buckets: Vec<OffsetBucket>,
    pub sweet_spot_offset_ms: Option<i32>,
    pub beat_lock: BeatLockDiagnostic,
    pub chasing: OffsetChasingStatus,
    /// "global_offset" | "visual_offset" | "cooldown" | "keep"
    pub recommended_lever: String,
    pub visual_offset_current_ms: Option<i32>,
    pub visual_offset_suggested_ms: Option<i32>,
    pub visual_offset_change_ms: Option<i32>,
    pub visual_offset_reason: Option<String>,
    pub recent_changes: Vec<OffsetChangeEvent>,
}

/// Analyse a player's full history across offsets to separate audio beat-locking from visual
/// note-watching, rank empirical offset sweet spots without difficulty/sample bias, and detect
/// offset-chasing loops.
///
/// Verified against Quaver's `HitObjectManagerKeys.UpdateCurrentTrackPosition()`:
/// - `CurrentAudioOffset = Timing.Time + GlobalAudioOffset*rate - LocalOffset - OnlineOffset`
/// - `CurrentVisualAudioOffset = CurrentAudioOffset + VisualOffset*rate`
/// Therefore raising `GlobalAudioOffset` moves notes and judgement together (+Δ for sound-followers,
/// ≈ 0 for note-watchers), while lowering `VisualOffset` delays visual notes relative to judgement
/// (pulling early note-watchers' hits later without shifting audio).
pub fn analyse_offset_profile(
    plays: &[OffsetPlay],
    changes: &[OffsetChangeEvent],
    current_global: Option<i32>,
    current_visual: Option<i32>,
    now_ms: i64,
) -> OffsetProfile {
    use std::collections::{BTreeMap, HashMap, HashSet};

    // Group clean plays (zero map Local/Online offset) into (global_offset_ms, is_snapshot) buckets
    // so per-map local offsets never pollute global offset buckets, sweet-spot ranking, or beat-lock.
    let mut by_key: BTreeMap<(i32, bool), Vec<&OffsetPlay>> = BTreeMap::new();
    let mut snap_by_chart: HashMap<i64, Vec<&OffsetPlay>> = HashMap::new();
    for p in plays {
        if !p.head_median.is_finite() || p.n_hits < 10 {
            continue;
        }
        if p.local_offset_ms != 0 || p.online_offset_ms != 0 {
            continue;
        }
        by_key.entry((p.global_offset_ms, p.is_snapshot)).or_default().push(p);
        if p.is_snapshot {
            snap_by_chart.entry(p.chart_id).or_default().push(p);
        }
    }

    // Chart-centred residuals across charts played under >= 2 distinct snapshot offsets (|Δ| >= 8 ms).
    let mut chart_slopes: Vec<f64> = Vec::new();
    let mut centered_by_offset: HashMap<i32, Vec<f64>> = HashMap::new();
    let mut paired_charts = 0usize;
    let mut sum_xr = 0.0f64;
    let mut sum_xx = 0.0f64;

    for cplays in snap_by_chart.values() {
        let mut offs: Vec<i32> = cplays.iter().map(|p| p.global_offset_ms).collect();
        offs.sort();
        offs.dedup();
        if offs.len() < 2 || (offs[offs.len() - 1] - offs[0]).abs() < 8 {
            continue;
        }
        paired_charts += 1;
        let mean_x = cplays.iter().map(|p| p.global_offset_ms as f64).sum::<f64>() / cplays.len() as f64;
        let meds: Vec<f64> = cplays.iter().map(|p| p.head_median).collect();
        let chart_med = stats::median(&meds);
        let (mut cxr, mut cxx) = (0.0, 0.0);
        for p in cplays {
            let x = p.global_offset_ms as f64 - mean_x;
            let r = p.head_median - chart_med;
            cxr += x * r;
            cxx += x * x;
            centered_by_offset.entry(p.global_offset_ms).or_default().push(r);
        }
        if cxx > 1e-6 {
            chart_slopes.push(cxr / cxx);
            sum_xr += cxr;
            sum_xx += cxx;
        }
    }

    // Build OffsetBuckets.
    let mut buckets: Vec<OffsetBucket> = Vec::new();
    for ((off, verified), group) in &by_key {
        let meds: Vec<f64> = group.iter().map(|p| p.head_median).collect();
        let mads: Vec<f64> = group.iter().map(|p| p.head_mad).filter(|v| v.is_finite()).collect();
        let accs: Vec<f64> = group.iter().map(|p| p.accuracy).filter(|v| v.is_finite()).collect();
        let charts: HashSet<i64> = group.iter().map(|p| p.chart_id).collect();
        let n_hits: usize = group.iter().map(|p| p.n_hits).sum();
        let centered = if *verified {
            centered_by_offset.get(off).filter(|v| !v.is_empty()).map(|v| stats::median(v))
        } else {
            None
        };
        buckets.push(OffsetBucket {
            offset_ms: *off,
            verified: *verified,
            n_plays: group.len(),
            n_charts: charts.len(),
            n_hits,
            median_bias_ms: stats::median(&meds),
            median_mad_ms: (!mads.is_empty()).then(|| stats::median(&mads)),
            avg_accuracy: if accs.is_empty() { 0.0 } else { stats::mean(&accs) },
            centered_bias_ms: centered,
            is_current: *verified && current_global == Some(*off),
            is_sweet_spot: false,
        });
    }
    // Sort verified first, then most plays descending.
    buckets.sort_by(|a, b| b.verified.cmp(&a.verified).then(b.n_hits.cmp(&a.n_hits)));

    // Empirical sweet spot among verified offsets with >= 3 plays and >= 150 hits.
    // Score lower = better: |bias| + 0.35 * MAD, with a 4 ms tie preference for current offset to avoid churn.
    let score_bucket = |b: &OffsetBucket| -> f64 {
        b.median_bias_ms.abs() + 0.35 * b.median_mad_ms.unwrap_or(25.0)
    };
    let eligible_indices: Vec<usize> = buckets
        .iter()
        .enumerate()
        .filter(|(_, b)| b.verified && b.n_plays >= 3 && b.n_hits >= 150)
        .map(|(i, _)| i)
        .collect();
    // Only call an offset a "sweet spot" when >= 2 verified offsets were compared,
    // OR the single verified offset is already reasonably centred (<= 8 ms).
    let sweet_spot_offset_ms = if eligible_indices.len() >= 2
        || (eligible_indices.len() == 1 && buckets[eligible_indices[0]].median_bias_ms.abs() <= 8.0)
    {
        let best_idx = *eligible_indices
            .iter()
            .min_by(|&&a, &&b| score_bucket(&buckets[a]).total_cmp(&score_bucket(&buckets[b])))
            .unwrap();
        let best_score = score_bucket(&buckets[best_idx]);
        let chosen_idx = eligible_indices
            .iter()
            .copied()
            .find(|&i| buckets[i].is_current && score_bucket(&buckets[i]) <= best_score + 4.0)
            .unwrap_or(best_idx);
        buckets[chosen_idx].is_sweet_spot = true;
        Some(buckets[chosen_idx].offset_ms)
    } else {
        None
    };

    // Ear-vs-Eye Beat-Lock diagnostic (primary: chart-paired slope k; fallback: two-offset snapshot diff).
    let verified_buckets: Vec<&OffsetBucket> = buckets.iter().filter(|b| b.verified && b.n_hits >= 150).collect();
    let pair_offsets = current_global.and_then(|cur| {
        let cur_b = verified_buckets.iter().find(|b| b.offset_ms == cur)?;
        let other_b = verified_buckets
            .iter()
            .filter(|b| b.offset_ms != cur && (b.offset_ms - cur).abs() >= 8)
            .max_by_key(|b| b.n_hits)?;
        Some((other_b.offset_ms, cur_b.offset_ms, (cur_b.offset_ms - other_b.offset_ms) as f64, cur_b.median_bias_ms - other_b.median_bias_ms))
    });

    let beat_lock = if paired_charts >= 3 && sum_xx > 1e-6 {
        let k = sum_xr / sum_xx;
        let ci = stats::bootstrap_ci(&chart_slopes, stats::median, 71).or_else(|| {
            let s = stats::sorted(&chart_slopes);
            Some(Interval { estimate: k, lo: s[0], hi: s[s.len() - 1] })
        });
        let (mode, label, detail) = match ci {
            Some(c) if c.lo > 0.7 => (
                "sound_locked",
                "Hits followed the sound",
                format!("Across {paired_charts} charts played at multiple offsets, your hits shifted {:.0}% as much as the audio offset (slope k = {:.2}). Global Audio Offset works cleanly for you.", k * 100.0, k),
            ),
            Some(c) if c.hi < 0.3 => (
                "note_watching",
                "Hits followed the approaching notes",
                format!("Across {paired_charts} charts played at multiple offsets, changing Global Audio Offset barely moved your hits (slope k = {:.2}). Global offset shifts notes and judgements together — try VisualOffset or lock one offset and practise timing to the beat.", k),
            ),
            _ => (
                "mixed",
                "Mixed sound + visual timing",
                format!("Across {paired_charts} shared charts, offset response is mixed (slope k = {:.2}). Keep one offset steady across more charts to separate ear vs. eye timing.", k),
            ),
        };
        BeatLockDiagnostic {
            mode: mode.into(),
            label: label.into(),
            detail,
            slope_k: Some(k),
            slope_ci: ci,
            paired_charts,
            preliminary: false,
            from_offset_ms: pair_offsets.map(|p| p.0),
            to_offset_ms: pair_offsets.map(|p| p.1),
            expected_shift_ms: pair_offsets.map(|p| p.2),
            observed_shift_ms: pair_offsets.map(|p| p.3),
        }
    } else if let Some((from_o, to_o, expected, observed)) = pair_offsets {
        let k = observed / expected;
        let (mode, label, detail) = if k > 0.65 {
            (
                "sound_locked",
                "Hits followed the sound (preliminary)",
                format!("Moving offset {from_o:+} → {to_o:+} ms shifted your median error by {observed:+.1} ms (expected {expected:+.0} ms; preliminary across different charts — replay a couple of shared charts to confirm)."),
            )
        } else if k < 0.35 {
            (
                "note_watching",
                "Hits followed the approaching notes",
                format!("Moving offset {from_o:+} → {to_o:+} ms should have shifted hits {expected:+.0} ms, but your median moved {observed:+.1} ms. Because GlobalAudioOffset moves notes and judgements together, chasing it won't centre visual tapping — try VisualOffset or lock one offset and focus on the beat."),
            )
        } else {
            (
                "mixed",
                "Mixed response (preliminary)",
                format!("Moving offset {from_o:+} → {to_o:+} ms shifted your median by {observed:+.1} ms vs {expected:+.0} ms expected. Play a few shared charts at this offset for a clearer read."),
            )
        };
        BeatLockDiagnostic {
            mode: mode.into(),
            label: label.into(),
            detail,
            slope_k: Some(k),
            slope_ci: None,
            paired_charts,
            preliminary: true,
            from_offset_ms: Some(from_o),
            to_offset_ms: Some(to_o),
            expected_shift_ms: Some(expected),
            observed_shift_ms: Some(observed),
        }
    } else {
        BeatLockDiagnostic {
            mode: "insufficient".into(),
            label: "Not enough offset comparisons yet".into(),
            detail: "Play 150+ hits at two different offsets (≥ 8 ms apart) and RhythmSync will measure whether your hits follow the music or the approaching notes.".into(),
            slope_k: None,
            slope_ci: None,
            paired_charts,
            preliminary: true,
            from_offset_ms: None,
            to_offset_ms: None,
            expected_shift_ms: None,
            observed_shift_ms: None,
        }
    };

    // Anti-offset-chasing detector (rolling 7d / 14d history).
    const DAY_MS: i64 = 86_400_000;
    let c7d: Vec<&OffsetChangeEvent> = changes.iter().filter(|c| now_ms - c.changed_at_ms <= 7 * DAY_MS).collect();
    let c14d: Vec<&OffsetChangeEvent> = changes.iter().filter(|c| now_ms - c.changed_at_ms <= 14 * DAY_MS).collect();
    let mut reversals_14d = 0usize;
    let mut prev_dir: i32 = 0;
    let mut total_dist = 0i32;
    let mut net_delta = 0i32;
    for c in &c14d {
        let d = c.to_value - c.from_value;
        if d == 0 {
            continue;
        }
        total_dist += d.abs();
        net_delta += d;
        let dir = d.signum();
        if prev_dir != 0 && dir != prev_dir {
            reversals_14d += 1;
        }
        prev_dir = dir;
    }

    let cur_bucket = current_global.and_then(|cur| verified_buckets.iter().find(|b| b.offset_ms == cur).copied())
        .or_else(|| current_global.and_then(|cur| buckets.iter().find(|b| b.verified && b.offset_ms == cur)));
    let hits_at_current = cur_bucket.map(|b| b.n_hits).unwrap_or(0);
    let charts_at_current = cur_bucket.map(|b| b.n_charts).unwrap_or(0);

    let mut chase_reasons: Vec<String> = Vec::new();
    if c7d.len() >= 3 {
        chase_reasons.push(format!("Offset changed {} times in the last 7 days — give your ears time to settle on one value.", c7d.len()));
    }
    if reversals_14d >= 2 {
        chase_reasons.push(format!("Offset reversed direction {} times in 14 days (oscillating back and forth).", reversals_14d));
    } else if c14d.len() >= 2 && total_dist >= 2 * net_delta.abs() + 10 {
        chase_reasons.push(format!("Moved {total_dist} ms total for only {:+} ms net change over 14 days.", net_delta));
    }
    if let Some(last_c) = c7d.last() {
        if last_c.hits_since_prev > 0 && (last_c.hits_since_prev < 150 || last_c.charts_since_prev < 3) {
            chase_reasons.push(format!("Previous offset was changed after only {} hits across {} chart(s).", last_c.hits_since_prev, last_c.charts_since_prev));
        }
    }
    let global_changes_14d = c14d.iter().filter(|c| c.setting == "GlobalAudioOffset").count();
    if beat_lock.mode == "note_watching" && global_changes_14d >= 2 {
        chase_reasons.push("GlobalAudioOffset changed multiple times while hits followed visual notes rather than audio.".into());
    }

    let hits_needed = MIN_HITS.saturating_sub(hits_at_current);
    let charts_needed = MIN_CHARTS.saturating_sub(charts_at_current);
    // Cooldown clears once the player has settled at the current offset: either >= 300 hits across
    // >= 3 charts with > 24h since the last change, OR overwhelming multi-chart evidence
    // (>= 1,500 hits across >= 8 charts) at the current offset.
    let strong_current_sample = hits_at_current >= 1_500 && charts_at_current >= 8;
    let settled = strong_current_sample
        || (hits_needed == 0 && charts_needed == 0 && c7d.last().is_none_or(|c| now_ms - c.changed_at_ms > DAY_MS));
    let chasing_active = !chase_reasons.is_empty() && !settled;

    let chasing = OffsetChasingStatus {
        active: chasing_active,
        reasons: chase_reasons,
        changes_7d: c7d.len(),
        reversals_14d,
        hits_at_current,
        charts_at_current,
        hits_needed,
        charts_needed,
    };

    // Only a confirmed chart-paired note-watching diagnosis (not a confounded unpaired comparison
    // across different songs) should override GlobalAudioOffset in favour of VisualOffset.
    let confirmed_note_watching = beat_lock.mode == "note_watching" && !beat_lock.preliminary;

    // VisualOffset suggestion when note-watching with a clear bias (capped at ±15 ms per step).
    let (visual_offset_suggested_ms, visual_offset_change_ms, visual_offset_reason) =
        if confirmed_note_watching {
            if let Some(cb) = cur_bucket.filter(|b| b.n_hits >= 150 && b.median_bias_ms.abs() >= 8.0) {
                let k_est = beat_lock.slope_k.unwrap_or(0.0).clamp(0.0, 0.45);
                let raw_dv = cb.median_bias_ms / (1.0 - k_est);
                let step = (raw_dv.round() as i32).clamp(-15, 15);
                let cur_v = current_visual.unwrap_or(0);
                let target_v = (cur_v + step).clamp(-500, 500);
                let dir_word = if step < 0 { "Lower" } else { "Raise" };
                let effect_word = if step < 0 { "later" } else { "earlier" };
                (
                    Some(target_v),
                    Some(step),
                    Some(format!(
                        "{dir_word} VisualOffset by {} ms (to {target_v} ms) to shift visual note position {effect_word} without moving the music, OR keep VisualOffset at 0 and practise locking onto the beat.",
                        step.abs()
                    )),
                )
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

    let recommended_lever = if chasing.active {
        "cooldown"
    } else if confirmed_note_watching && visual_offset_suggested_ms.is_some() {
        "visual_offset"
    } else if confirmed_note_watching {
        "keep"
    } else {
        "global_offset"
    }
    .to_string();

    let mut recent_changes = changes.to_vec();
    recent_changes.sort_by_key(|c| std::cmp::Reverse(c.changed_at_ms));
    recent_changes.truncate(8);

    OffsetProfile {
        buckets,
        sweet_spot_offset_ms,
        beat_lock,
        chasing,
        recommended_lever,
        visual_offset_current_ms: current_visual,
        visual_offset_suggested_ms,
        visual_offset_change_ms,
        visual_offset_reason,
        recent_changes,
    }
}

// ---------------------------------------------------------------------------
// Map timing vs player timing (per-play offset sanity check)
// ---------------------------------------------------------------------------

/// Charts are often mapped a few ms (sometimes 15+ ms) early or late. A single play's bias
/// therefore cannot tell "your offset is wrong" apart from "this map is timed off".
/// This compares a chart against the player's usual timing on *other* charts at the same offset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingBaseline {
    /// Median of per-chart median errors on other charts (real ms, negative = early).
    pub player_median_ms: f64,
    pub n_charts: usize,
    /// Median of this chart's per-play medians at the same settings (includes the current play).
    pub chart_median_ms: f64,
    pub chart_plays: usize,
    /// `chart_median_ms - player_median_ms`: how far this map sits from your usual timing.
    pub chart_vs_player_ms: f64,
    /// `"map"` (this chart is off vs your usual), `"player"` (you are off everywhere), or `"neutral"`.
    pub verdict: String,
    /// Quaver `LocalOffset` that would centre this map, once it repeated over 2+ plays.
    pub suggested_local_offset_ms: Option<i64>,
}

pub const BASELINE_MIN_CHARTS: usize = 3;
/// Map timing differences smaller than this are ignored (normal play-to-play noise).
pub const MAP_DEVIATION_MS: f64 = 8.0;

/// `other_plays`: `(chart_id, head median)` for plays on other charts at the same offset.
/// `chart_play_medians`: head medians of this chart's plays (including the current one).
/// `rate` and `current_local_offset_ms` convert the deviation into Quaver's song-time `LocalOffset`.
pub fn timing_baseline(
    other_plays: &[(i64, f64)],
    chart_play_medians: &[f64],
    rate: f64,
    current_local_offset_ms: i64,
) -> Option<TimingBaseline> {
    let mut by_chart: std::collections::BTreeMap<i64, Vec<f64>> = std::collections::BTreeMap::new();
    for &(chart, m) in other_plays {
        if m.is_finite() {
            by_chart.entry(chart).or_default().push(m);
        }
    }
    if by_chart.len() < BASELINE_MIN_CHARTS {
        return None;
    }
    let chart_meds: Vec<f64> = by_chart.values().map(|v| stats::median(v)).collect();
    let player = stats::median(&chart_meds);
    let own: Vec<f64> = chart_play_medians.iter().copied().filter(|m| m.is_finite()).collect();
    if own.is_empty() {
        return None;
    }
    let chart = stats::median(&own);
    let rel = chart - player;
    let verdict = if rel.abs() >= MAP_DEVIATION_MS {
        "map"
    } else if player.abs() >= MAP_DEVIATION_MS {
        "player"
    } else {
        "neutral"
    };
    let rate = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
    let suggested_local_offset_ms =
        (verdict == "map" && own.len() >= 2).then(|| current_local_offset_ms + (rel * rate).round() as i64);
    Some(TimingBaseline {
        player_median_ms: player,
        n_charts: by_chart.len(),
        chart_median_ms: chart,
        chart_plays: own.len(),
        chart_vs_player_ms: rel,
        verdict: verdict.to_string(),
        suggested_local_offset_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_blames_the_map_when_other_charts_are_centred() {
        let others = [(1, -2.0), (1, 1.0), (2, 0.5), (3, -1.0), (4, 2.0)];
        let b = timing_baseline(&others, &[15.0, 13.0], 1.0, 0).unwrap();
        assert_eq!(b.verdict, "map");
        assert_eq!(b.n_charts, 4);
        assert!((b.chart_vs_player_ms - 14.0).abs() < 1.5);
        // Hits land late on this map, so LocalOffset rises (Quaver's opposite-sign convention).
        assert!(b.suggested_local_offset_ms.unwrap() > 10);
    }

    #[test]
    fn baseline_blames_the_player_when_every_chart_is_early() {
        let others = [(1, -14.0), (2, -12.0), (3, -15.0)];
        let b = timing_baseline(&others, &[-13.0], 1.0, 0).unwrap();
        assert_eq!(b.verdict, "player");
        assert_eq!(b.suggested_local_offset_ms, None);
    }

    #[test]
    fn baseline_needs_repeats_before_suggesting_a_local_offset_and_scales_by_rate() {
        let others = [(1, 0.0), (2, 0.0), (3, 0.0)];
        let once = timing_baseline(&others, &[-12.0], 1.2, 5).unwrap();
        assert_eq!(once.verdict, "map");
        assert_eq!(once.suggested_local_offset_ms, None);
        let twice = timing_baseline(&others, &[-12.0, -12.0], 1.2, 5).unwrap();
        assert_eq!(twice.suggested_local_offset_ms, Some(5 - 14));
        assert!(timing_baseline(&others[..2], &[-12.0], 1.0, 0).is_none());
    }

    #[test]
    fn offset_recommendation_reports_map_spread_and_ignores_off_mapped_charts() {
        let mk = |id: i64, m: f64| ChartTiming { chart_id: id, label: format!("c{id}"), errors: vec![m; 80] };
        let charts = vec![mk(1, -1.0), mk(2, 1.0), mk(3, 0.0), mk(4, 2.0), mk(5, 18.0)];
        let rec = recommend_offset(&charts, Some(0));
        assert_eq!(rec.recommended_change_ms, None);
        assert_eq!(rec.off_mapped_charts.len(), 1);
        assert_eq!(rec.off_mapped_charts[0].chart_id, 5);
        assert!(rec.map_spread_ms.unwrap() > 0.0);
    }
    use crate::analysis::synth::normal;
    use crate::stats::Rng;

    fn simulate(kind: TestKind, true_offset: f64, sd: f64, n: usize, seed: u64) -> TapRun {
        let mut rng = Rng::new(seed);
        let interval = 500.0;
        let stimuli: Vec<f64> = (0..n).map(|i| 1000.0 + i as f64 * interval).collect();
        let taps = stimuli.iter().map(|s| s + true_offset + sd * normal(&mut rng)).collect();
        TapRun { kind, interval_ms: interval, stimuli_ms: stimuli, taps_ms: taps, warmup: 4, reported_latency_ms: None }
    }

    #[test]
    fn recovers_known_simulated_delay() {
        for (delay, seed) in [(0.0, 1), (35.0, 2), (-22.0, 3), (120.0, 4)] {
            let r = analyse_taps(&simulate(TestKind::AudioTap, delay, 12.0, 80, seed));
            let ci = r.median_ci.unwrap();
            assert!(ci.lo <= delay + 1.0 && ci.hi >= delay - 1.0, "delay {delay} ci {ci:?}");
            assert!((r.summary.median - delay).abs() < 5.0);
            assert!(r.sufficient);
        }
    }

    #[test]
    fn insufficient_and_noisy_runs_are_flagged() {
        let few = analyse_taps(&simulate(TestKind::VisualTap, 10.0, 10.0, 12, 5));
        assert!(!few.sufficient && few.notes.iter().any(|n| n.contains("usable taps")));
        let noisy = analyse_taps(&simulate(TestKind::VisualTap, 10.0, 60.0, 40, 6));
        assert!(!noisy.sufficient);
        assert!(!few.limitations.is_empty());
    }

    #[test]
    fn missed_and_extra_taps_do_not_bias() {
        let mut run = simulate(TestKind::AudioTap, 20.0, 5.0, 60, 7);
        run.taps_ms.retain(|t| (*t as i64 / 500) % 7 != 0); // drop some
        run.taps_ms.push(1250.0); // stray tap between beats
        let r = analyse_taps(&run);
        assert!((r.summary.median - 20.0).abs() < 3.0);
    }

    #[test]
    fn loopback_recovers_round_trip() {
        let sched: Vec<f64> = (0..30).map(|i| i as f64 * 400.0).collect();
        let onsets: Vec<f64> = sched.iter().enumerate().map(|(i, s)| s + 47.0 + (i % 3) as f64 * 0.5).collect();
        let r = analyse_loopback(&sched, &onsets, 400.0);
        assert!((r.summary.median - 47.5).abs() < 1.0 && r.sufficient);
    }

    #[test]
    fn device_comparison_detects_real_difference_only() {
        let a = analyse_taps(&simulate(TestKind::AudioTap, 60.0, 10.0, 80, 8)).offsets_ms;
        let b = analyse_taps(&simulate(TestKind::AudioTap, 20.0, 10.0, 80, 9)).offsets_ms;
        let c = analyse_taps(&simulate(TestKind::AudioTap, 21.0, 10.0, 80, 10)).offsets_ms;
        assert!(compare("BT", &a, "Wired", &b).conclusive);
        assert!(!compare("Wired", &b, "Wired again", &c).conclusive);
    }

    fn chart(id: i64, bias: f64, n: usize, seed: u64) -> ChartTiming {
        let mut rng = Rng::new(seed);
        ChartTiming { chart_id: id, label: format!("c{id}"), errors: (0..n).map(|_| bias + 15.0 * normal(&mut rng)).collect() }
    }

    #[test]
    fn offset_recommendation_requires_consistent_evidence() {
        // consistently late by ~9 ms across 6 charts -> recommend -9 with Quaver's sign
        let charts: Vec<ChartTiming> = (0..6).map(|i| chart(i, 9.0 + (i as f64 - 3.0), 200, i as u64)).collect();
        let r = recommend_offset(&charts, Some(14));
        assert_eq!(r.recommended_change_ms.map(|c| (-11..=-7).contains(&c)), Some(true), "{:?}", r.reasons);
        assert_eq!(r.recommended_offset_ms, r.recommended_change_ms.map(|c| 14 + c));
        // one song only -> refuse
        let r = recommend_offset(&[chart(1, 20.0, 2000, 1)], Some(0));
        assert!(r.recommended_change_ms.is_none());
        // centred -> no change
        let charts: Vec<ChartTiming> = (0..6).map(|i| chart(i, 0.5, 200, 10 + i as u64)).collect();
        assert!(recommend_offset(&charts, Some(0)).recommended_change_ms.is_none());
        // charts disagree -> no change
        let charts: Vec<ChartTiming> = [-15.0, 14.0, -12.0, 16.0, 13.0, -14.0].iter().enumerate().map(|(i, b)| chart(i as i64, *b, 200, 20 + i as u64)).collect();
        assert!(recommend_offset(&charts, Some(0)).recommended_change_ms.is_none());
    }

    #[test]
    fn exact_zero_chart_medians_do_not_inflate_sign_agreement() {
        let mk = |id: i64, val: f64| ChartTiming { chart_id: id, label: format!("c{id}"), errors: vec![val; 80] };
        // 2 charts at +10 ms, 2 charts at 0.0 ms -> only 50% strictly agree (< 70%), so refuse.
        let charts = vec![mk(1, 10.0), mk(2, 10.0), mk(3, 0.0), mk(4, -0.0)];
        let r = recommend_offset(&charts, Some(0));
        assert!((r.sign_agreement.unwrap() - 0.5).abs() < 1e-9, "got {:?}", r.sign_agreement);
        assert!(r.recommended_change_ms.is_none());
    }

    #[test]
    fn loopback_handles_unsorted_onsets_and_bluetooth_latency() {
        let sched: Vec<f64> = (0..20).map(|i| i as f64 * 600.0).collect();
        let mut onsets: Vec<f64> = sched.iter().map(|s| s + 310.0).collect();
        onsets.reverse();
        let r = analyse_loopback(&sched, &onsets, 600.0);
        assert_eq!(r.n_matched, 20);
        assert!((r.summary.median - 310.0).abs() < 1e-6);
    }

    #[test]
    fn offset_profile_detects_note_watching_visual_offset_sweet_spot_and_chasing() {
        let day = 86_400_000i64;
        let now = 10 * day;
        let mk = |id: i64, cid: i64, off: i32, med: f64, mad: f64| OffsetPlay {
            play_id: id,
            chart_id: cid,
            played_at_ms: now - day,
            global_offset_ms: off,
            visual_offset_ms: 0,
            local_offset_ms: 0,
            online_offset_ms: 0,
            rate: 1.0,
            scroll_speed: Some(250),
            head_median: med,
            head_mad: mad,
            n_hits: 200,
            accuracy: 92.0,
            is_snapshot: true,
        };

        // Case 1: Sound-locked player across 4 shared charts (+10 ms -> +30 ms moves error +20 ms).
        let mut sound_plays = Vec::new();
        for c in 1..=4 {
            sound_plays.push(mk(c * 10, c, 10, -22.0 + c as f64, 15.0));
            sound_plays.push(mk(c * 10 + 1, c, 30, -2.0 + c as f64, 14.0));
        }
        let sp = analyse_offset_profile(&sound_plays, &[], Some(30), Some(0), now);
        assert_eq!(sp.beat_lock.mode, "sound_locked");
        assert_eq!(sp.sweet_spot_offset_ms, Some(30));
        assert_eq!(sp.recommended_lever, "global_offset");
        assert!(!sp.chasing.active);

        // Case 2: Note-watching player (+41 -> +62 ms fails to move error later; +41 was cleaner) + offset chasing.
        let mut vis_plays = Vec::new();
        for c in 1..=4 {
            vis_plays.push(mk(100 + c * 2, c, 41, -20.0, 26.0));
            vis_plays.push(mk(100 + c * 2 + 1, c, 62, -24.0, 31.0));
        }
        let vp_no_chase = analyse_offset_profile(&vis_plays, &[], Some(62), Some(0), now);
        assert_eq!(vp_no_chase.beat_lock.mode, "note_watching");
        assert_eq!(vp_no_chase.sweet_spot_offset_ms, Some(41));
        assert_eq!(vp_no_chase.recommended_lever, "visual_offset");
        // Early note-watcher (-24 ms) must be advised to LOWER VisualOffset (negative step, capped at -15 ms).
        assert_eq!(vp_no_chase.visual_offset_change_ms, Some(-15));
        assert_eq!(vp_no_chase.visual_offset_suggested_ms, Some(-15));

        // Chasing: 3 changes in 7 days + direction reversal triggers cooldown.
        let changes = vec![
            OffsetChangeEvent { changed_at_ms: now - 3 * day, setting: "GlobalAudioOffset".into(), from_value: 14, to_value: 41, hits_since_prev: 80, charts_since_prev: 1 },
            OffsetChangeEvent { changed_at_ms: now - 2 * day, setting: "GlobalAudioOffset".into(), from_value: 41, to_value: 62, hits_since_prev: 100, charts_since_prev: 2 },
            OffsetChangeEvent { changed_at_ms: now - day / 2, setting: "GlobalAudioOffset".into(), from_value: 62, to_value: 35, hits_since_prev: 90, charts_since_prev: 1 },
        ];
        let vp_chase = analyse_offset_profile(&vis_plays, &changes, Some(62), Some(0), now);
        assert!(vp_chase.chasing.active, "3 recent changes + short intervals must trigger anti-chasing cooldown");
        assert_eq!(vp_chase.recommended_lever, "cooldown");

        // Case 3: Local-offset plays must never pollute global buckets or trigger false note_watching,
        // and overwhelming clean evidence (>= 1,500 hits across >= 8 charts) clears cooldown.
        let mut clean_41_plays: Vec<OffsetPlay> = (1..=12)
            .map(|c| OffsetPlay {
                play_id: 300 + c,
                chart_id: 200 + c,
                played_at_ms: now - (day / 6),
                global_offset_ms: 41,
                visual_offset_ms: -1,
                local_offset_ms: 0,
                online_offset_ms: 0,
                rate: 1.0,
                scroll_speed: Some(249),
                head_median: -25.0,
                head_mad: 22.0,
                n_hits: 300,
                accuracy: 87.0,
                is_snapshot: true,
            })
            .collect();
        // Polluted 62 ms plays with non-zero local_offset_ms must be ignored.
        for c in 1..=5 {
            clean_41_plays.push(OffsetPlay {
                play_id: 400 + c,
                chart_id: 300 + c,
                played_at_ms: now - day,
                global_offset_ms: 62,
                visual_offset_ms: 0,
                local_offset_ms: -38,
                online_offset_ms: 0,
                rate: 1.0,
                scroll_speed: Some(249),
                head_median: -40.0,
                head_mad: 30.0,
                n_hits: 300,
                accuracy: 82.0,
                is_snapshot: true,
            });
        }
        let settled_prof = analyse_offset_profile(&clean_41_plays, &changes, Some(41), Some(-1), now);
        assert!(!settled_prof.chasing.active, "12 charts / 3600 hits at current offset must clear cooldown");
        assert_eq!(settled_prof.recommended_lever, "global_offset");
        assert_eq!(settled_prof.sweet_spot_offset_ms, None, "single biased offset (-25 ms) must not be called sweet spot");
        assert!(settled_prof.buckets.iter().all(|b| b.offset_ms != 62), "local-offset plays must not enter global buckets");
    }
}
