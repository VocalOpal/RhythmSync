//! Long-term skill profile: independent dimensions, no composite score.
//!
//! Each dimension is computed per play. Density-controlled dimensions only use
//! notes inside a fixed notes/second band so easier charts cannot masquerade
//! as improvement.

use crate::training::{metric_value, PlayRecord};
use crate::stats::{self, Interval};
use serde::{Deserialize, Serialize};

pub struct DimDef {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub unit: &'static str,
}

pub const DIMENSIONS: &[DimDef] = &[
    DimDef { key: "spread", label: "Timing consistency", description: "Robust spread (MAD) of note-head errors across the whole play.", unit: "ms" },
    DimDef { key: "spread_nps:1", label: "Consistency at 4–8 notes/s", description: "Spread using only notes in a 4–8 notes/s window — comparable across charts.", unit: "ms" },
    DimDef { key: "spread_nps:2", label: "Consistency at 8–12 notes/s", description: "Spread using only notes in an 8–12 notes/s window.", unit: "ms" },
    DimDef { key: "spread_nps:3", label: "Consistency at 12–16 notes/s", description: "Spread using only notes in a 12–16 notes/s window.", unit: "ms" },
    DimDef { key: "bias_abs", label: "Timing precision", description: "Distance of your median error from zero.", unit: "ms" },
    DimDef { key: "pattern:jack:spread", label: "Jack control", description: "Spread on jack notes.", unit: "ms" },
    DimDef { key: "pattern:stream:spread", label: "Stream control", description: "Spread on stream notes.", unit: "ms" },
    DimDef { key: "pattern:hold_and_tap:spread", label: "Hold + tap control", description: "Spread on taps played while holding a long note.", unit: "ms" },
    DimDef { key: "pattern:same_hand_ln:spread", label: "Same-hand hold + tap", description: "Spread on taps played while holding an LN with the same hand.", unit: "ms" },
    DimDef { key: "chord:spread", label: "Chord synchronisation", description: "Median gap between the first and last key of fully hit chords.", unit: "ms" },
    DimDef { key: "ln:release_bias_abs", label: "Long-note release timing", description: "Distance of the median release error from zero.", unit: "ms" },
    DimDef { key: "ln:early_release", label: "Early releases", description: "Share of long notes released before the window.", unit: "%" },
    DimDef { key: "ln:co_hold_same_hand", label: "Same-hand LN+tap co-hold", description: "Share of simultaneous same-hand LN+tap chords where the tap finger stayed held down with the LN.", unit: "%" },
    DimDef { key: "ln:co_hold_mid_same", label: "Mid-hold same-hand co-hold", description: "Share of same-hand taps played during an already-held LN that stayed held down.", unit: "%" },
    DimDef { key: "stamina:spread", label: "Stamina", description: "Final-third spread minus opening-third spread (positive = worse late).", unit: "ms" },
    DimDef { key: "lane_balance", label: "Lane balance", description: "Spread of your least consistent lane minus your most consistent lane.", unit: "ms" },
];

pub fn dim_value(p: &PlayRecord, key: &str) -> Option<(f64, usize)> {
    let a = &p.analysis;
    if let Some(bin) = key.strip_prefix("spread_nps:") {
        let g = a.density.iter().find(|g| g.key == format!("nps:{bin}"))?;
        return (g.n_hits >= 30).then(|| (g.summary.mad, g.n_hits));
    }
    if key == "lane_balance" {
        let ls: Vec<f64> = a.lanes.iter().filter(|g| g.n_hits >= 30).map(|g| g.summary.mad).collect();
        if ls.len() < 2 {
            return None;
        }
        let mx = ls.iter().cloned().fold(f64::MIN, f64::max);
        let mn = ls.iter().cloned().fold(f64::MAX, f64::min);
        return Some((mx - mn, a.heads.n));
    }
    metric_value(a, key)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub play_id: i64,
    pub played_at_ms: i64,
    pub value: f64,
    pub n: usize,
    pub chart_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DimensionTrend {
    pub key: String,
    pub label: String,
    pub description: String,
    pub unit: String,
    pub points: Vec<Point>,
    /// Theil–Sen slope per week (negative = improving).
    pub slope_per_week: Option<f64>,
    pub recent_median: Option<f64>,
    pub earlier_median: Option<f64>,
    /// recent − earlier (last 30 days vs before), 95% CI over plays.
    pub change: Option<Interval>,
    pub verdict: String,
}

const DAY: f64 = 86_400_000.0;

pub fn build_profile(plays: &[PlayRecord], now_ms: i64) -> Vec<DimensionTrend> {
    let cut = now_ms - 30 * 86_400_000;
    DIMENSIONS
        .iter()
        .map(|d| {
            let mut points: Vec<Point> = plays
                .iter()
                .filter_map(|p| dim_value(p, d.key).map(|(v, n)| Point { play_id: p.play_id, played_at_ms: p.played_at_ms, value: v, n, chart_label: p.chart_label.clone() }))
                .collect();
            points.sort_by_key(|p| p.played_at_ms);
            let xs: Vec<f64> = points.iter().map(|p| p.played_at_ms as f64 / (7.0 * DAY)).collect();
            let ys: Vec<f64> = points.iter().map(|p| p.value).collect();
            let recent: Vec<f64> = points.iter().filter(|p| p.played_at_ms >= cut).map(|p| p.value).collect();
            let earlier: Vec<f64> = points.iter().filter(|p| p.played_at_ms < cut).map(|p| p.value).collect();
            let change = stats::bootstrap_diff(&recent, &earlier, stats::median, 41);
            let perm_ok = if recent.len().min(earlier.len()) < 15 {
                stats::permutation_p_diff(&recent, &earlier, stats::median, 141).is_some_and(|p| p < 0.05)
            } else {
                true
            };
            let verdict = if points.len() < 3 {
                "Not enough plays to measure yet.".to_string()
            } else {
                match change {
                    None => format!("{} plays recorded; a 30-day comparison needs at least 5 plays on each side.", points.len()),
                    Some(c) if c.hi < 0.0 && perm_ok => format!("Improved over the last 30 days by {:.1} {} (95% CI {:.1} to {:.1}).", -c.estimate, d.unit, -c.hi, -c.lo),
                    Some(c) if c.lo > 0.0 && perm_ok => format!("Worse over the last 30 days by {:.1} {} (95% CI {:.1} to {:.1}).", c.estimate, d.unit, c.lo, c.hi),
                    Some(c) => format!("No clear change in the last 30 days ({:+.1} {}, CI includes zero or small-n permutation p ≥ 0.05).", c.estimate, d.unit),
                }
            };
            DimensionTrend {
                key: d.key.into(),
                label: d.label.into(),
                description: d.description.into(),
                unit: d.unit.into(),
                // A weekly trend needs enough plays spread over at least two weeks; otherwise
                // same-day clusters produce meaningless slopes.
                slope_per_week: (points.len() >= 8 && xs.last().zip(xs.first()).is_some_and(|(l, f)| l - f >= 2.0))
                    .then(|| stats::theil_sen(&xs, &ys))
                    .flatten(),
                recent_median: (!recent.is_empty()).then(|| stats::median(&recent)),
                earlier_median: (!earlier.is_empty()).then(|| stats::median(&earlier)),
                change,
                verdict,
                points,
            }
        })
        .collect()
}
