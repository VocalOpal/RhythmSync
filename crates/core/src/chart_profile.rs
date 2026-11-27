//! Chart skill profiles: a continuous, rate-aware description of what a chart demands.
//!
//! Every number here is derived deterministically from the chart's notes via
//! [`patterns::classify`], so a profile can always be recomputed and audited.
//! Skill difficulty lives on a **log-density axis** (`ln(notes/s)`): playing at
//! rate `r` shifts every axis by `rate_exponent * ln(r)`, which the skill model
//! learns per player instead of assuming.
//!
//! Units: all densities are notes per second of *song time at 1.0x*.

use crate::analysis::{AnalysedEvent, accuracy_of};
use crate::model::{Chart, ChartNote, EventKind, Judgement};
use crate::patterns::{self, TAG_META, tag};
use serde::{Deserialize, Serialize};

pub const CHART_PROFILE_VERSION: &str = "profile/3";

/// Rolling windows (seconds) used for the stamina fingerprint.
pub const STAMINA_WINDOW_SECS: [u32; 6] = [5, 15, 30, 60, 120, 240];

/// Floor for the log-density axis: a skillset that is absent sits at `ln(0.25)`.
pub const MIN_SKILL_NPS: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skillset {
    Stream,
    Jumpstream,
    Handstream,
    Jackspeed,
    Chordjack,
    Technical,
    LongNotes,
    Stamina,
}

pub const ALL_SKILLSETS: [Skillset; 8] = [
    Skillset::Stream,
    Skillset::Jumpstream,
    Skillset::Handstream,
    Skillset::Jackspeed,
    Skillset::Chordjack,
    Skillset::Technical,
    Skillset::LongNotes,
    Skillset::Stamina,
];

impl Skillset {
    pub fn index(self) -> usize {
        match self {
            Skillset::Stream => 0,
            Skillset::Jumpstream => 1,
            Skillset::Handstream => 2,
            Skillset::Jackspeed => 3,
            Skillset::Chordjack => 4,
            Skillset::Technical => 5,
            Skillset::LongNotes => 6,
            Skillset::Stamina => 7,
        }
    }

    pub fn from_index(i: usize) -> Option<Skillset> {
        ALL_SKILLSETS.get(i).copied()
    }

    pub fn key(self) -> &'static str {
        match self {
            Skillset::Stream => "stream",
            Skillset::Jumpstream => "jumpstream",
            Skillset::Handstream => "handstream",
            Skillset::Jackspeed => "jackspeed",
            Skillset::Chordjack => "chordjack",
            Skillset::Technical => "technical",
            Skillset::LongNotes => "long_notes",
            Skillset::Stamina => "stamina",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Skillset::Stream => "Stream",
            Skillset::Jumpstream => "Jumpstream",
            Skillset::Handstream => "Handstream",
            Skillset::Jackspeed => "Jackspeed",
            Skillset::Chordjack => "Chordjack",
            Skillset::Technical => "Technical",
            Skillset::LongNotes => "Long notes",
            Skillset::Stamina => "Stamina",
        }
    }
}

/// 10-second structural section aligned with [`crate::analysis::SectionStats`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartSectionProfile {
    pub start_ms: i32,
    pub end_ms: i32,
    pub note_count: usize,
    pub ln_count: usize,
    #[serde(default)]
    pub judgement_count: usize,
    pub nps: f64,
    pub peak_2s_nps: f64,
    pub primary_skill: Skillset,
    pub skill_shares: [f64; 7],
    pub transition_density: f64,
    pub left_hand_load: f64,
    pub right_hand_load: f64,
    /// Seconds of low-density recovery immediately before this section.
    pub recovery_before_s: f64,
    /// Exponentially accumulated density strain entering this section (higher = more stamina load).
    pub cumulative_strain: f64,
}

impl ChartSectionProfile {
    pub fn effective_judgement_count(&self) -> usize {
        judgement_exposure(self.judgement_count, self.note_count, self.ln_count)
    }
}

fn judgement_exposure(judgements: usize, notes: usize, long_notes: usize) -> usize {
    if judgements == 0 { notes + long_notes } else { judgements }
}

fn default_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartProfile {
    pub version: String,
    pub key_count: u8,
    pub note_count: usize,
    pub ln_count: usize,
    #[serde(default)]
    pub judgement_count: usize,
    pub length_ms: i32,
    pub dominant_bpm: f64,
    pub avg_nps: f64,
    /// Highest density over any rolling 2 s window.
    pub peak_nps: f64,
    /// `ln(effective sustained nps)` per skillset at 1.0x, indexed by [`Skillset::index`].
    pub skill_log_density: [f64; 8],
    /// Fraction `[0, 1]` of playable notes engaging each skillset.
    pub skill_share: [f64; 8],
    pub primary_skill: Skillset,
    pub secondary_skill: Option<Skillset>,
    /// `(window_secs, max notes/s over any rolling window of that length)`. A window longer
    /// than the chart divides the whole note count by the full window, so short songs never
    /// masquerade as long stamina charts.
    pub stamina_windows_nps: [(u32, f64); 6],
    /// `peak_5s / sustained_60s` (or chart average for charts under 60 s), clamped to `[1, 6]`.
    pub spikeiness: f64,
    /// Mechanical/transition complexity index (tech events per minute + density variability).
    pub transition_complexity: f64,
    pub left_hand_load: f64,
    pub right_hand_load: f64,
    /// Fraction of playable notes per lane (index 0 = lane 1).
    pub lane_load: Vec<f64>,
    /// Top 6 pattern keys (see [`patterns::TAG_META`]) with their share of playable notes.
    pub top_patterns: Vec<(String, f64)>,
    pub game_difficulty_1x: Option<f64>,
    /// Fraction `[0, 1]` of active interior chart time in low-density recovery windows.
    #[serde(default)]
    pub recovery_ratio: f64,
    /// Count of distinct >= 2 s recovery breaks between high-density passages.
    #[serde(default)]
    pub recovery_breaks_count: usize,
    /// Longest continuous run (seconds at 1.0x) of sustained density >= 80% of chart average.
    #[serde(default)]
    pub max_sustained_run_s: f64,
    /// Final-third density divided by opening-third density (`> 1` = back-loaded climax).
    #[serde(default = "default_one")]
    pub difficulty_front_back_ratio: f64,
    /// Pattern-family transitions per minute between consecutive 2 s windows.
    #[serde(default)]
    pub pattern_switch_rate: f64,
    /// 10-second structural sections aligned with session section stats.
    #[serde(default)]
    pub sections: Vec<ChartSectionProfile>,
    /// 1x notes per second in consecutive 2-second bins starting at the first note.
    #[serde(default)]
    pub density_bins_2s: Vec<f64>,
}

impl ChartProfile {
    pub fn effective_judgement_count(&self) -> usize {
        judgement_exposure(self.judgement_count, self.note_count, self.ln_count)
    }

    pub fn length_s(&self) -> f64 {
        self.length_ms.max(0) as f64 / 1000.0
    }

    pub fn skill_nps(&self, skill: Skillset) -> f64 {
        self.skill_log_density[skill.index()].exp()
    }
}

/// Peak accumulated overload above critical density with exponential recovery below it.
pub fn skiba_peak_deficit(profile: &ChartProfile, rate: f64, critical_nps: f64) -> f64 {
    if profile.density_bins_2s.is_empty() {
        return profile.max_sustained_run_s * (1.0 - profile.recovery_ratio);
    }
    let rate = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
    let dt = 2.0 / rate;
    let critical = (0.8 * critical_nps).max(0.5);
    let mut deficit = 0.0_f64;
    let mut peak = 0.0_f64;
    for &density in &profile.density_bins_2s {
        let relative_load = density * rate / critical - 1.0;
        if relative_load > 0.0 {
            deficit += relative_load * dt;
            peak = peak.max(deficit);
        } else {
            deficit *= (relative_load * dt / 20.0).exp();
        }
    }
    peak
}

// ---------------------------------------------------------------------------------------------
// Pattern → skillset membership
// ---------------------------------------------------------------------------------------------

const STREAM_MASK: u32 = tag::STREAM | tag::BROKEN_STREAM | tag::TRILL | tag::STAIRCASE | tag::ROLL;
const JUMPSTREAM_MASK: u32 = tag::JUMPSTREAM | tag::JUMPTRILL | tag::SPLIT_CHORDTRILL;
const HANDSTREAM_MASK: u32 = tag::HANDSTREAM;
const JACK_MASK: u32 = tag::JACK | tag::MINIJACK | tag::LONGJACK;
const CHORDJACK_MASK: u32 = tag::CHORDJACK;
const TECH_MASK: u32 = tag::GALLOP
    | tag::FLAM
    | tag::RUNNING_MAN
    | tag::ANCHOR
    | tag::ROLL
    | tag::BROKEN_STREAM
    | tag::CROSS_LANE
    | tag::ONE_HAND_TRILL
    | tag::SPLIT_CHORDTRILL
    | tag::DENSITY_JUMP;
const LN_MASK: u32 = tag::LONG_NOTE
    | tag::HOLD_AND_TAP
    | tag::SAME_HAND_LN
    | tag::SHIELD
    | tag::REVERSE_SHIELD
    | tag::INVERSE_LN;

/// Which of the seven *pattern* skillsets (all but `Stamina`) a note's tags engage.
/// Stamina is a whole-chart property and is handled separately.
pub fn pattern_skills(tags: u32) -> [bool; 7] {
    [
        tags & STREAM_MASK != 0 && tags & (tag::JUMPSTREAM | tag::HANDSTREAM) == 0,
        tags & JUMPSTREAM_MASK != 0,
        tags & HANDSTREAM_MASK != 0,
        tags & JACK_MASK != 0 && tags & CHORDJACK_MASK == 0,
        tags & CHORDJACK_MASK != 0,
        tags & TECH_MASK != 0,
        tags & LN_MASK != 0,
    ]
}

// ---------------------------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------------------------

/// Max notes/s over any rolling window `[t, t + w_ms)` starting at a note.
fn max_window_rate(times: &[f64], w_ms: f64) -> f64 {
    if times.is_empty() || w_ms <= 0.0 {
        return 0.0;
    }
    let mut best = 0usize;
    let mut hi = 0usize;
    for lo in 0..times.len() {
        if hi < lo {
            hi = lo;
        }
        while hi < times.len() && times[hi] < times[lo] + w_ms {
            hi += 1;
        }
        best = best.max(hi - lo);
    }
    best as f64 / (w_ms / 1000.0)
}

/// Per-element density of `times` inside a centred `±half_ms` window.
fn centred_densities(times: &[f64], half_ms: f64) -> Vec<f64> {
    let secs = 2.0 * half_ms / 1000.0;
    times
        .iter()
        .map(|&t| {
            let lo = times.partition_point(|x| *x < t - half_ms);
            let hi = times.partition_point(|x| *x <= t + half_ms);
            (hi - lo) as f64 / secs
        })
        .collect()
}

fn quantile(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    crate::stats::quantile_sorted(&s, q)
}

pub fn extract_chart_profile(chart: &Chart, game_difficulty_1x: Option<f64>) -> ChartProfile {
    let ctx = patterns::classify(&chart.notes, chart.key_count, 1.0);
    let mut playable: Vec<&ChartNote> = chart.notes.iter().filter(|n| !n.is_mine).collect();
    playable.sort_by_key(|n| (n.start_ms, n.lane));
    let n = playable.len();
    let kc = chart.key_count.max(1);
    let length_ms = chart.length_ms();
    let times: Vec<f64> = playable.iter().map(|n| n.start_ms as f64).collect();
    let first = times.first().copied().unwrap_or(0.0);
    let last = times.last().copied().unwrap_or(0.0);
    let span_s = ((last - first) / 1000.0).max(1.0);
    let length_s = (length_ms.max(0) as f64 / 1000.0).max(span_s);
    let avg_nps = if n == 0 { 0.0 } else { n as f64 / span_s };
    let peak_nps = max_window_rate(&times, 2000.0);
    let ctx_of = |note: &ChartNote| ctx.get(note.index);
    let tags_of = |note: &ChartNote| ctx_of(note).map(|c| c.tags).unwrap_or(0);

    let mut stamina_windows_nps = [(0u32, 0.0f64); 6];
    for (i, w) in STAMINA_WINDOW_SECS.iter().enumerate() {
        stamina_windows_nps[i] = (*w, max_window_rate(&times, *w as f64 * 1000.0));
    }
    let w5 = stamina_windows_nps[0].1;
    let w60 = stamina_windows_nps[3].1;
    let w120 = stamina_windows_nps[4].1;
    let sustained_ref = if span_s >= 60.0 { w60 } else { avg_nps };
    let spikeiness = if n == 0 { 1.0 } else { (w5 / sustained_ref.max(0.1)).clamp(1.0, 6.0) };

    // ---- Pattern skillsets ----
    let mut skill_log_density = [MIN_SKILL_NPS.ln(); 8];
    let mut skill_share = [0.0f64; 8];
    for s in 0..7 {
        let members: Vec<&ChartNote> = playable.iter().copied().filter(|nt| pattern_skills(tags_of(nt))[s]).collect();
        if members.is_empty() || n == 0 {
            continue;
        }
        skill_share[s] = members.len() as f64 / n as f64;
        let mtimes: Vec<f64> = members.iter().map(|m| m.start_ms as f64).collect();
        let mut samples = centred_densities(&mtimes, 2000.0);
        if s == Skillset::Jackspeed.index() {
            // Jackspeed is limited by the same-lane repetition rate, not by how many jack notes
            // happen to share a 4 s window: sample 1000/gap for jack notes where known.
            for (k, m) in members.iter().enumerate() {
                if let Some(g) = ctx_of(m).and_then(|c| c.gap_same_lane_ms)
                    && g > 0.0
                {
                    samples[k] = samples[k].max((1000.0 / g).min(30.0));
                }
            }
        }
        let p85 = quantile(&samples, 0.85);
        let peak = samples.iter().copied().fold(0.0, f64::max);
        let overall = members.len() as f64 / span_s;
        let eff = 0.6 * p85 + 0.25 * peak + 0.15 * overall;
        skill_log_density[s] = eff.max(MIN_SKILL_NPS).ln();
    }

    // ---- Stamina ----
    let dur_factor = (length_s / 180.0).clamp(0.2, 1.0);
    let stamina_eff = (0.55 * w60 + 0.45 * w120) * (0.6 + 0.4 * dur_factor);
    skill_log_density[7] = stamina_eff.max(MIN_SKILL_NPS).ln();
    if n > 0 {
        let local10 = centred_densities(&times, 5000.0);
        let sustained = local10.iter().filter(|d| **d >= 0.7 * avg_nps).count() as f64 / n as f64;
        let length_gate = ((length_s - 45.0) / 135.0).clamp(0.0, 1.0);
        skill_share[7] = (sustained * length_gate).clamp(0.0, 1.0);
    }

    // ---- Primary / secondary ----
    let score = |s: usize| skill_share[s].sqrt() * skill_log_density[s].exp();
    let mut ranked: Vec<usize> = (0..8).filter(|&s| skill_share[s] >= 0.05).collect();
    ranked.sort_by(|&a, &b| score(b).total_cmp(&score(a)).then(a.cmp(&b)));
    let primary_skill = ranked.first().and_then(|&i| Skillset::from_index(i)).unwrap_or(Skillset::Stream);
    let secondary_skill = ranked
        .get(1)
        .filter(|&&i| skill_share[i] >= 0.08 && score(i) >= 0.45 * score(ranked[0]))
        .and_then(|&i| Skillset::from_index(i));

    // ---- Transition complexity ----
    const TECH_WEIGHTS: [(u32, f64); 11] = [
        (tag::DENSITY_JUMP, 1.5),
        (tag::BROKEN_STREAM, 0.6),
        (tag::SHIELD, 1.0),
        (tag::REVERSE_SHIELD, 1.0),
        (tag::INVERSE_LN, 0.8),
        (tag::ANCHOR, 0.5),
        (tag::RUNNING_MAN, 0.7),
        (tag::CROSS_LANE, 0.8),
        (tag::FLAM, 1.0),
        (tag::GALLOP, 0.6),
        (tag::SAME_HAND_LN, 0.8),
    ];
    let mut weighted_events = 0.0;
    for nt in &playable {
        let t = tags_of(nt);
        for (bit, w) in TECH_WEIGHTS {
            if t & bit != 0 {
                weighted_events += w;
            }
        }
    }
    let minutes = (span_s / 60.0).max(0.25);
    let density_cv = if n >= 4 {
        let bins = ((last - first) / 2000.0).floor() as usize + 1;
        let mut counts = vec![0.0f64; bins.max(1)];
        for t in &times {
            let b = (((t - first) / 2000.0).floor() as usize).min(counts.len() - 1);
            counts[b] += 1.0;
        }
        let m = crate::stats::mean(&counts);
        if m > 0.0 { crate::stats::sd(&counts) / m } else { 0.0 }
    } else {
        0.0
    };
    let density_cv = if density_cv.is_finite() { density_cv } else { 0.0 };
    let transition_complexity = (weighted_events / minutes / 25.0 + 0.5 * density_cv).clamp(0.0, 6.0);

    // ---- Hands & lanes ----
    let mut lane_counts = vec![0usize; kc as usize];
    let (mut left, mut right) = (0.0f64, 0.0f64);
    for nt in &playable {
        if let Some(c) = lane_counts.get_mut(nt.lane.saturating_sub(1) as usize) {
            *c += 1;
        }
        let t = tags_of(nt);
        let mut w = 1.0;
        if t & JACK_MASK != 0 {
            w += 0.5;
        }
        if let Some(e) = nt.end_ms {
            w += 0.5 * ((e - nt.start_ms) as f64 / 500.0).clamp(0.0, 2.0);
        }
        match patterns::hand_of(nt.lane, kc) {
            0 => left += w,
            1 => right += w,
            _ => {
                left += 0.5 * w;
                right += 0.5 * w;
            }
        }
    }
    let hand_total = left + right;
    let (left_hand_load, right_hand_load) =
        if hand_total > 0.0 { (left / hand_total, right / hand_total) } else { (0.5, 0.5) };
    let lane_load: Vec<f64> =
        lane_counts.iter().map(|&c| if n == 0 { 0.0 } else { c as f64 / n as f64 }).collect();

    // ---- Top patterns ----
    let mut pats: Vec<(String, f64)> = TAG_META
        .iter()
        .map(|m| {
            let c = playable.iter().filter(|nt| tags_of(nt) & m.bit != 0).count();
            (m.key.to_string(), if n == 0 { 0.0 } else { c as f64 / n as f64 })
        })
        .filter(|(_, s)| *s > 0.0)
        .collect();
    pats.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pats.truncate(6);

    // ---- Recovery opportunities, sustained runs, pattern switching & front/back balance ----
    const BIN_MS: f64 = 2000.0;
    let n_bins = if n > 0 {
        (((length_ms as f64).max(last) - first) / BIN_MS).floor() as usize + 1
    } else {
        0
    };
    let mut density_bins_2s = vec![0.0; n_bins];
    let mut bin_skills = vec![[0usize; 7]; n_bins];
    for nt in &playable {
        let b = ((nt.start_ms as f64 - first) / BIN_MS).floor() as usize;
        density_bins_2s[b] += 0.5;
        for (count, engages) in bin_skills[b].iter_mut().zip(pattern_skills(tags_of(nt))) {
            *count += usize::from(engages);
        }
    }
    let (recovery_ratio, recovery_breaks_count, max_sustained_run_s, pattern_switch_rate) = if n >= 4 && span_s >= 4.0 {
        let bin_nps = &density_bins_2s;
        let low_thresh = (0.60 * avg_nps).min(4.5).max(1.5);
        let high_thresh = (0.80 * avg_nps).max(3.5);

        // Interior recovery: count low-density 2s bins occurring between the first and last high bin.
        let first_high = bin_nps.iter().position(|&d| d >= high_thresh);
        let last_high = bin_nps.iter().rposition(|&d| d >= high_thresh);
        let (rec_ratio, rec_breaks) = match (first_high, last_high) {
            (Some(lo), Some(hi)) if hi > lo => {
                let interior = &bin_nps[lo..=hi];
                let low_bins = interior.iter().filter(|&&d| d < low_thresh).count();
                let mut breaks = 0usize;
                let mut in_break = false;
                for &d in interior {
                    if d < low_thresh {
                        if !in_break {
                            breaks += 1;
                            in_break = true;
                        }
                    } else {
                        in_break = false;
                    }
                }
                (low_bins as f64 / interior.len() as f64, breaks)
            }
            _ => (0.0, 0),
        };

        // Longest contiguous sustained-pressure run (in seconds).
        let mut cur_run = 0usize;
        let mut max_run = 0usize;
        for &d in bin_nps {
            if d >= high_thresh {
                cur_run += 1;
                max_run = max_run.max(cur_run);
            } else {
                cur_run = 0;
            }
        }

        // Pattern-family switching rate across consecutive non-empty 2s windows.
        let mut prev_dom: Option<usize> = None;
        let mut switches = 0usize;
        for b in 0..n_bins {
            if bin_nps[b] == 0.0 {
                continue;
            }
            let dom = (0..7)
                .filter(|&s| bin_skills[b][s] > 0)
                .max_by_key(|&s| bin_skills[b][s]);
            if let (Some(p), Some(cur)) = (prev_dom, dom) {
                if p != cur {
                    switches += 1;
                }
            }
            if dom.is_some() {
                prev_dom = dom;
            }
        }
        (rec_ratio, rec_breaks, max_run as f64 * 2.0, switches as f64 / minutes)
    } else {
        (0.0, 0, 0.0, 0.0)
    };

    let difficulty_front_back_ratio = if n >= 6 && last > first {
        let third_ms = (last - first) / 3.0;
        let open_n = playable.iter().filter(|nt| (nt.start_ms as f64) < first + third_ms).count() as f64;
        let final_n = playable.iter().filter(|nt| (nt.start_ms as f64) >= last - third_ms).count() as f64;
        ((final_n + 1.0) / (open_n + 1.0)).clamp(0.4, 2.5)
    } else {
        1.0
    };

    // ---- 10-second structural sections (aligned with analysis::SectionStats) ----
    let sections = if n > 0 {
        let max_t = playable.last().map(|nt| nt.start_ms).unwrap_or(0).max(0);
        let n_secs = ((max_t / 10_000) as usize) + 1;
        let mut buckets: Vec<Vec<&ChartNote>> = vec![Vec::new(); n_secs];
        for nt in &playable {
            let idx = (nt.start_ms.max(0) / 10_000) as usize;
            if let Some(b) = buckets.get_mut(idx) {
                b.push(nt);
            }
        }
        let low_nps_thresh = (0.60 * avg_nps).min(4.5).max(1.5);
        let mut strain = 0.0f64;
        let mut recovery_accum_s = 0.0f64;
        let mut out_secs = Vec::with_capacity(n_secs);
        for (i, b) in buckets.into_iter().enumerate() {
            let start_ms = (i as i32) * 10_000;
            let end_ms = start_ms + 10_000;
            let bn = b.len();
            let b_times: Vec<f64> = b.iter().map(|nt| nt.start_ms as f64).collect();
            let dur_s = if i + 1 == n_secs {
                (((max_t - start_ms).max(1000) as f64) / 1000.0).min(10.0)
            } else {
                10.0
            };
            let sec_nps = bn as f64 / dur_s;
            let peak_2s = max_window_rate(&b_times, 2000.0);
            let mut shares = [0.0f64; 7];
            let mut tech_w = 0.0;
            let (mut sl, mut sr) = (0.0, 0.0);
            let mut ln_c = 0usize;
            for nt in &b {
                if nt.is_long() {
                    ln_c += 1;
                }
                let t = tags_of(nt);
                let ps = pattern_skills(t);
                for s in 0..7 {
                    if ps[s] {
                        shares[s] += 1.0;
                    }
                }
                for (bit, w) in TECH_WEIGHTS {
                    if t & bit != 0 {
                        tech_w += w;
                    }
                }
                let mut hw = 1.0;
                if t & JACK_MASK != 0 {
                    hw += 0.5;
                }
                match patterns::hand_of(nt.lane, kc) {
                    0 => sl += hw,
                    1 => sr += hw,
                    _ => {
                        sl += 0.5 * hw;
                        sr += 0.5 * hw;
                    }
                }
            }
            if bn > 0 {
                for sh in &mut shares {
                    *sh /= bn as f64;
                }
            }
            let sec_primary = (0..7)
                .filter(|&s| shares[s] >= 0.05)
                .max_by(|&a, &b| shares[a].total_cmp(&shares[b]).then(b.cmp(&a)))
                .and_then(Skillset::from_index)
                .unwrap_or(primary_skill);
            let htot = sl + sr;
            let (lh, rh) = if htot > 0.0 { (sl / htot, sr / htot) } else { (0.5, 0.5) };
            let cumulative_strain = strain;
            let recovery_before_s = recovery_accum_s;
            out_secs.push(ChartSectionProfile {
                start_ms,
                end_ms,
                note_count: bn,
                ln_count: ln_c,
                judgement_count: bn + ln_c,
                nps: sec_nps,
                peak_2s_nps: peak_2s,
                primary_skill: sec_primary,
                skill_shares: shares,
                transition_density: tech_w / dur_s,
                left_hand_load: lh,
                right_hand_load: rh,
                recovery_before_s,
                cumulative_strain,
            });
            // Update cumulative stamina strain: builds during sustained high-density sections
            // and decays substantially during low-density recovery sections.
            if sec_nps < low_nps_thresh {
                recovery_accum_s = (recovery_accum_s + dur_s).min(30.0);
                strain *= 0.45;
            } else {
                recovery_accum_s = 0.0;
                let intensity = (sec_nps / avg_nps.max(1.0)).clamp(0.5, 2.0);
                strain = strain * 0.78 + intensity * (dur_s / 10.0);
            }
        }
        out_secs
    } else {
        Vec::new()
    };

    let ln_count = playable.iter().filter(|nt| nt.is_long()).count();
    ChartProfile {
        version: CHART_PROFILE_VERSION.to_string(),
        key_count: chart.key_count,
        note_count: n,
        ln_count,
        judgement_count: n + ln_count,
        length_ms,
        dominant_bpm: chart.dominant_bpm(),
        avg_nps,
        peak_nps,
        skill_log_density,
        skill_share,
        primary_skill,
        secondary_skill,
        stamina_windows_nps,
        spikeiness,
        transition_complexity,
        left_hand_load,
        right_hand_load,
        lane_load,
        top_patterns: pats,
        game_difficulty_1x,
        recovery_ratio,
        recovery_breaks_count,
        max_sustained_run_s,
        difficulty_front_back_ratio,
        pattern_switch_rate,
        sections,
        density_bins_2s,
    }
}

/// Return a modifier-adjusted copy of `profile` for active Quaver mods (e.g. Mirror, NoLN).
pub fn profile_for_mods(profile: &ChartProfile, mods: i64) -> ChartProfile {
    let mirror = crate::quaver::mods::has_mirror(mods);
    let no_ln = crate::quaver::mods::has_no_ln(mods);
    if !mirror && !no_ln {
        return profile.clone();
    }
    let mut p = profile.clone();
    if mirror {
        std::mem::swap(&mut p.left_hand_load, &mut p.right_hand_load);
        p.lane_load.reverse();
        for s in &mut p.sections {
            std::mem::swap(&mut s.left_hand_load, &mut s.right_hand_load);
        }
    }
    if no_ln {
        let ln_i = Skillset::LongNotes.index();
        p.ln_count = 0;
        p.judgement_count = p.note_count;
        p.skill_share[ln_i] = 0.0;
        p.skill_log_density[ln_i] = MIN_SKILL_NPS.ln();
        for s in &mut p.sections {
            s.ln_count = 0;
            s.judgement_count = s.note_count;
            s.skill_shares[ln_i] = 0.0;
        }
        if p.primary_skill == Skillset::LongNotes {
            let best = (0..8)
                .filter(|&i| i != ln_i && p.skill_share[i] >= 0.05)
                .max_by(|&a, &b| {
                    (p.skill_share[a].sqrt() * p.skill_log_density[a].exp())
                        .total_cmp(&(p.skill_share[b].sqrt() * p.skill_log_density[b].exp()))
                })
                .and_then(Skillset::from_index)
                .unwrap_or(Skillset::Stream);
            p.primary_skill = best;
        }
        if p.secondary_skill == Some(Skillset::LongNotes) {
            p.secondary_skill = None;
        }
    }
    p
}

/// Skill-axis difficulty at `rate`: `log_density + rate_exponent * ln(rate)`.
pub fn effective_skill_density(profile: &ChartProfile, skill: Skillset, rate: f64, rate_exponent: f64) -> f64 {
    profile.skill_log_density[skill.index()] + rate_exponent * rate.max(0.5).ln()
}

/// Real (wall-clock) length of the chart at `rate`.
pub fn effective_length_ms(profile: &ChartProfile, rate: f64) -> f64 {
    profile.length_ms as f64 / rate.max(0.5)
}

/// Maximum head NPS in each full real-time window with at least eight heads and 93% accuracy.
/// Events are in target-time order, as returned by replay reconstruction. The observed event
/// span determines which window lengths fit, including time covered by LN releases.
pub fn compute_rolling_clean_nps(events: &[AnalysedEvent], rate: f64) -> [(u32, f64); 6] {
    let empty = STAMINA_WINDOW_SECS.map(|seconds| (seconds, 0.0));
    let (Some(first), Some(last)) = (events.first(), events.last()) else { return empty };
    if !rate.is_finite() || rate <= 0.0 {
        return empty;
    }
    let start = f64::from(first.e.target_ms);
    let end = f64::from(last.e.target_ms);
    // A Marvellous keeps the two-judgement average at or above the zero clamp in accuracy_of.
    // Recover each signed weight once and accumulate in exact quarter points.
    let weights = Judgement::ALL.map(|j| {
        let average = accuracy_of([Judgement::Marv, j].iter());
        ((2.0 * average - 100.0) * 4.0).round() as i64
    });
    let heads: Vec<_> = events.iter()
        .filter(|event| event.e.kind == EventKind::Head)
        .map(|event| (f64::from(event.e.target_ms), weights[event.e.judgement as usize]))
        .collect();

    STAMINA_WINDOW_SECS.map(|seconds| {
        let width = f64::from(seconds) * 1000.0 * rate;
        let last_start = end - width;
        if last_start < start || heads.len() < 8 {
            return (seconds, 0.0);
        }
        let (mut left, mut right, mut score, mut best) = (0, 0, 0_i64, 0);
        let enters = |i: usize| heads.get(i).map_or(f64::INFINITY, |&(time, _)| time - width);
        while enters(right) < start {
            score += heads[right].1;
            right += 1;
        }
        loop {
            let count = right - left;
            if count >= 8 && score >= 93 * 4 * count as i64 {
                best = best.max(count);
            }
            // A half-open window changes just after a head crosses either edge.
            // Visit both kinds of boundary so a clean window can start between heads.
            let leaves = if left < right { heads[left].0 } else { f64::INFINITY };
            let edge = leaves.min(enters(right));
            if edge >= last_start {
                break;
            }
            while left < right && heads[left].0 <= edge {
                score -= heads[left].1;
                left += 1;
            }
            while enters(right) <= edge {
                score += heads[right].1;
                right += 1;
            }
        }
        (seconds, best as f64 / f64::from(seconds))
    })
}

/// Quaver-weighted accuracy and judgement count restricted to the notes engaging each
/// skillset. Releases count toward `LongNotes`; `Stamina` is the second half of the chart
/// (`position >= 0.5`), i.e. accuracy once fatigue has had a chance to build. Mines are ignored.
pub fn extract_per_skill_accuracy(events: &[AnalysedEvent]) -> [Option<(f64, usize)>; 8] {
    let mut buckets: [Vec<Judgement>; 8] = Default::default();
    for ev in events {
        if ev.e.kind == EventKind::Mine {
            continue;
        }
        let m = pattern_skills(ev.tags);
        for (s, hit) in m.iter().enumerate() {
            if *hit {
                buckets[s].push(ev.e.judgement);
            }
        }
        if ev.position.is_finite() && ev.position >= 0.5 {
            buckets[7].push(ev.e.judgement);
        }
    }
    let mut out = [None; 8];
    for (s, b) in buckets.iter().enumerate() {
        if !b.is_empty() {
            out[s] = Some((accuracy_of(b.iter()), b.len()));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Test helpers shared with the skill model & planner tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
pub(crate) fn synthetic_profile(
    primary: Skillset,
    primary_nps: f64,
    secondary: Option<(Skillset, f64, f64)>,
    length_s: f64,
    spikeiness: f64,
    transition_complexity: f64,
) -> ChartProfile {
    let mut dens = [MIN_SKILL_NPS.ln(); 8];
    let mut share = [0.0; 8];
    let p = primary.index();
    dens[p] = primary_nps.ln();
    share[p] = 0.6;
    if let Some((s, nps, sh)) = secondary {
        dens[s.index()] = nps.ln();
        share[s.index()] = sh;
    }
    let avg = primary_nps * 0.8 / spikeiness.sqrt();
    let note_count = (avg * length_s) as usize;
    let mut windows = [(0u32, 0.0); 6];
    for (i, w) in STAMINA_WINDOW_SECS.iter().enumerate() {
        let wf = *w as f64;
        let rate = if wf <= length_s {
            // Spiky charts lose density fast as the window grows; smooth ones barely do.
            avg * (spikeiness).powf(1.0 - (wf / length_s).min(1.0))
        } else {
            note_count as f64 / wf
        };
        windows[i] = (*w, rate);
    }
    let dur_factor = (length_s / 180.0).clamp(0.2, 1.0);
    let stam = (0.55 * windows[3].1 + 0.45 * windows[4].1) * (0.6 + 0.4 * dur_factor);
    dens[7] = stam.max(MIN_SKILL_NPS).ln();
    share[7] = (((length_s - 45.0) / 135.0).clamp(0.0, 1.0) * (1.6 - 0.3 * spikeiness).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let ln_count = if primary == Skillset::LongNotes { note_count / 3 } else { 0 };
    ChartProfile {
        version: CHART_PROFILE_VERSION.to_string(),
        key_count: 4,
        note_count,
        ln_count,
        judgement_count: note_count + ln_count,
        density_bins_2s: Vec::new(),
        length_ms: (length_s * 1000.0) as i32,
        dominant_bpm: 180.0,
        avg_nps: avg,
        peak_nps: avg * spikeiness,
        skill_log_density: dens,
        skill_share: share,
        primary_skill: primary,
        secondary_skill: secondary.map(|s| s.0),
        stamina_windows_nps: windows,
        spikeiness,
        transition_complexity,
        left_hand_load: 0.5,
        right_hand_load: 0.5,
        lane_load: vec![0.25; 4],
        top_patterns: vec![(primary.key().to_string(), 0.6)],
        game_difficulty_1x: Some(primary_nps * 2.2),
        recovery_ratio: ((spikeiness - 1.0) * 0.15).clamp(0.0, 0.5),
        recovery_breaks_count: if spikeiness > 2.0 { 2 } else { 0 },
        max_sustained_run_s: (length_s * (1.2 - 0.2 * spikeiness).clamp(0.15, 0.9)).max(4.0),
        difficulty_front_back_ratio: 1.0,
        pattern_switch_rate: transition_complexity * 4.0,
        sections: {
            let n_secs = ((length_s / 10.0).ceil() as usize).max(1);
            let mut shares = [0.0; 7];
            if p < 7 {
                shares[p] = 0.6;
            }
            if let Some((s, _, sh)) = secondary
                && s.index() < 7
            {
                shares[s.index()] = sh;
            }
            (0..n_secs)
                .map(|i| {
                    let frac = i as f64 / n_secs.max(1) as f64;
                    let nps = avg * (0.85 + 0.3 * frac);
                    ChartSectionProfile {
                        start_ms: (i as i32) * 10_000,
                        end_ms: ((i + 1) as i32) * 10_000,
                        note_count: (nps * 10.0) as usize,
                        ln_count: 0,
                        judgement_count: (nps * 10.0) as usize,
                        nps,
                        peak_2s_nps: nps * spikeiness.sqrt(),
                        primary_skill: primary,
                        skill_shares: shares,
                        transition_density: transition_complexity * 0.2,
                        left_hand_load: 0.5,
                        right_hand_load: 0.5,
                        recovery_before_s: 0.0,
                        cumulative_strain: (i as f64 * 0.45).min(4.0),
                    }
                })
                .collect()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Game, JudgedEvent, TimingPoint};

    fn chart(notes: Vec<(i32, Option<i32>, u8)>) -> Chart {
        Chart {
            game: Game::Quaver,
            hash: "h".into(),
            title: "t".into(),
            artist: "a".into(),
            creator: "c".into(),
            difficulty_name: "d".into(),
            key_count: 4,
            has_scratch: false,
            audio_file: None,
            background_file: None,
            notes: notes
                .into_iter()
                .enumerate()
                .map(|(i, (s, e, l))| ChartNote { index: i, start_ms: s, end_ms: e, lane: l, is_mine: false })
                .collect(),
            timing_points: vec![TimingPoint { start_ms: 0.0, bpm: 180.0 }],
            map_id: None,
            mapset_id: None,
        }
    }

    #[test]
    fn judgement_exposure_includes_releases_unless_no_ln_is_active() {
        let profile = extract_chart_profile(&chart(vec![(0, Some(300), 1), (500, None, 2)]), None);
        assert_eq!(profile.effective_judgement_count(), 3);
        assert_eq!(profile.sections[0].effective_judgement_count(), 3);
        let adjusted = profile_for_mods(&profile, crate::quaver::mods::NO_LN);
        assert_eq!(adjusted.effective_judgement_count(), 2);
        assert_eq!(adjusted.sections[0].effective_judgement_count(), 2);
        let mut legacy = serde_json::to_value(&profile).unwrap();
        legacy.as_object_mut().unwrap().remove("judgement_count");
        legacy.as_object_mut().unwrap().remove("density_bins_2s");
        let decoded: ChartProfile = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.effective_judgement_count(), 3);
    }

    #[test]
    fn ordered_strain_recovers_more_when_the_break_follows_more_depletion() {
        let mut profile = extract_chart_profile(&chart(vec![(0, None, 1)]), None);
        profile.recovery_ratio = 0.25;
        profile.density_bins_2s = vec![8.0, 0.0, 8.0, 8.0];
        let early_break = skiba_peak_deficit(&profile, 1.0, 5.0);
        profile.density_bins_2s = vec![8.0, 8.0, 0.0, 8.0];
        let late_break = skiba_peak_deficit(&profile, 1.0, 5.0);
        assert!((late_break - (4.0 * (-0.1_f64).exp() + 2.0)).abs() < 1e-12);
        assert!(early_break > late_break);
    }

    /// Single-note stream cycling 1-2-3-4 every `gap` ms for `secs` seconds.
    fn stream_chart(gap: i32, secs: i32) -> Chart {
        let mut v = Vec::new();
        let mut t = 0;
        let mut i = 0u8;
        while t < secs * 1000 {
            v.push((t, None, [1u8, 2, 3, 4, 3, 2][(i % 6) as usize]));
            t += gap;
            i = i.wrapping_add(1);
        }
        chart(v)
    }

    #[test]
    fn skillset_indexing_roundtrips() {
        for (i, s) in ALL_SKILLSETS.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Skillset::from_index(i), Some(*s));
            assert!(!s.key().is_empty() && !s.label().is_empty());
        }
        let json = serde_json::to_string(&Skillset::LongNotes).unwrap();
        assert_eq!(json, "\"long_notes\"");
    }

    #[test]
    fn stream_chart_profiles_as_stream_with_sane_numbers() {
        let p = extract_chart_profile(&stream_chart(100, 150), Some(20.0));
        assert_eq!(p.version, CHART_PROFILE_VERSION);
        assert!((p.avg_nps - 10.0).abs() < 0.2, "avg {}", p.avg_nps);
        assert!(p.skill_share[Skillset::Stream.index()] > 0.9);
        assert!(matches!(p.primary_skill, Skillset::Stream | Skillset::Stamina));
        let stream_nps = p.skill_nps(Skillset::Stream);
        assert!((8.0..=11.0).contains(&stream_nps), "stream nps {stream_nps}");
        // Steady rhythm: not spiky.
        assert!(p.spikeiness < 1.3, "spikeiness {}", p.spikeiness);
        // Lane loads sum to 1 and hands are balanced-ish.
        assert!((p.lane_load.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!((p.left_hand_load - 0.5).abs() < 0.1);
        assert_eq!(p.game_difficulty_1x, Some(20.0));
        assert!(p.top_patterns.len() <= 6 && !p.top_patterns.is_empty());
    }

    #[test]
    fn short_songs_do_not_look_like_long_stamina_charts() {
        let short = extract_chart_profile(&stream_chart(100, 40), None);
        let long = extract_chart_profile(&stream_chart(100, 260), None);
        // 240 s window on a 40 s chart: all notes / 240 s, far below the real density.
        assert!(short.stamina_windows_nps[5].1 < 2.0, "{:?}", short.stamina_windows_nps);
        assert!(long.stamina_windows_nps[5].1 > 9.5);
        assert!(short.skill_share[7] < 0.01);
        assert!(long.skill_share[7] > 0.8);
        assert!(long.skill_log_density[7] > short.skill_log_density[7] + 0.5);
    }

    #[test]
    fn rate_scaling_is_log_linear() {
        let p = extract_chart_profile(&stream_chart(100, 60), None);
        let base = effective_skill_density(&p, Skillset::Stream, 1.0, 1.0);
        let fast = effective_skill_density(&p, Skillset::Stream, 1.2, 1.0);
        assert!((fast - base - 1.2f64.ln()).abs() < 1e-12);
        assert!((effective_length_ms(&p, 2.0) - p.length_ms as f64 / 2.0).abs() < 1e-9);
    }

    #[test]
    fn spiky_burst_chart_is_spiky() {
        // 60 s of sparse notes (1/s) with a 5 s 16 nps burst in the middle.
        let mut v = Vec::new();
        for s in 0..90 {
            v.push((s * 1000, None, (s % 4 + 1) as u8));
        }
        let mut t = 40_000 + 31;
        let mut i = 0u8;
        while t < 45_000 {
            v.push((t, None, [1u8, 3, 2, 4][(i % 4) as usize]));
            t += 62;
            i = i.wrapping_add(1);
        }
        v.sort_by_key(|x| x.0);
        let p = extract_chart_profile(&chart(v), None);
        assert!(p.spikeiness > 2.0, "spikeiness {}", p.spikeiness);
    }

    #[test]
    fn jacks_and_lns_are_classified() {
        // Longjack on lane 1 at 120 ms gaps.
        let jack: Vec<_> = (0..200).map(|i| (i * 120, None, 1u8)).collect();
        let p = extract_chart_profile(&chart(jack), None);
        assert_eq!(p.primary_skill, Skillset::Jackspeed);
        assert!(p.skill_nps(Skillset::Jackspeed) > 7.0);
        assert!(p.left_hand_load > 0.99);
        // Long notes alternating hands.
        let lns: Vec<_> = (0..120).map(|i| (i * 400, Some(i * 400 + 300), [1u8, 4][(i % 2) as usize])).collect();
        let p = extract_chart_profile(&chart(lns), None);
        assert_eq!(p.ln_count, 120);
        assert!(p.skill_share[Skillset::LongNotes.index()] > 0.99);
    }

    #[test]
    fn rolling_clean_nps_uses_real_time_and_requires_clean_full_windows() {
        let event = |target_ms, judgement, kind| AnalysedEvent {
            e: JudgedEvent {
                note_index: 0,
                lane: 1,
                kind,
                target_ms,
                input_ms: Some(target_ms),
                judgement,
                game_hit_difference: Some(0),
                hit_error_ms: Some(0.0),
                miss_kind: None,
            },
            tags: 0,
            local_nps: 0.0,
            position: 0.0,
        };
        let mut events = Vec::new();
        for i in 0..=350 {
            let time = 4_000 + 125 * i;
            events.push(event(time, Judgement::Perf, EventKind::Head));
            events.push(event(time, Judgement::Miss, EventKind::Release));
            if i < 50 {
                events.push(event(time, Judgement::Okay, EventKind::Head));
            } else if i < 100 {
                events.push(event(time, Judgement::Perf, EventKind::Head));
            }
        }
        let windows = compute_rolling_clean_nps(&events, 1.25);
        assert_eq!(windows.map(|(seconds, _)| seconds), STAMINA_WINDOW_SECS);
        assert_eq!(windows[0], (5, 20.0));
        assert_eq!(compute_rolling_clean_nps(&events[..151], 1.25)[0], (5, 0.0));
        assert!(windows.windows(2).all(|pair| pair[0].1 >= pair[1].1));
        assert!(windows[2].1 >= 10.0);
        assert_eq!(&windows[3..], &[(60, 0.0), (120, 0.0), (240, 0.0)]);
    }

    #[test]
    fn per_skill_accuracy_restricts_to_matching_notes() {
        let mk = |i: usize, j: Judgement, tags: u32, pos: f64| AnalysedEvent {
            e: JudgedEvent {
                note_index: i,
                lane: 1,
                kind: EventKind::Head,
                target_ms: 0,
                input_ms: Some(0),
                judgement: j,
                game_hit_difference: Some(0),
                hit_error_ms: Some(0.0),
                miss_kind: None,
            },
            tags,
            local_nps: 5.0,
            position: pos,
        };
        let evs = vec![
            mk(0, Judgement::Marv, tag::STREAM, 0.1),
            mk(1, Judgement::Marv, tag::STREAM, 0.2),
            mk(2, Judgement::Miss, tag::CHORDJACK | tag::JACK, 0.7),
            mk(3, Judgement::Great, tag::LONGJACK | tag::JACK, 0.9),
        ];
        let acc = extract_per_skill_accuracy(&evs);
        assert_eq!(acc[Skillset::Stream.index()], Some((100.0, 2)));
        // Chordjack bucket gets the miss; the jack inside a chordjack is not jackspeed.
        assert_eq!(acc[Skillset::Chordjack.index()].map(|x| x.1), Some(1));
        assert_eq!(acc[Skillset::Jackspeed.index()], Some((65.0, 1)));
        assert_eq!(acc[Skillset::Stamina.index()].map(|x| x.1), Some(2));
        assert!(acc[Skillset::LongNotes.index()].is_none());
    }
}
