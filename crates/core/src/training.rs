//! Diagnosis -> exercise -> evaluation.
//!
//! A weakness must recur across plays before it is acted on. Exercises are
//! evaluated against a baseline taken *before* the exercise started, and
//! practice, retest, retention and transfer are kept strictly separate.

use crate::analysis::{AnalysedEvent, GroupStats, Insight, SessionAnalysis, MIN_GROUP_HITS};
use crate::model::{EventKind, Judgement};
use crate::patterns::{tag, TAGS};
use crate::stats::{self, Interval};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayRecord {
    pub play_id: i64,
    pub chart_id: i64,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub rate: f64,
    pub analysis: SessionAnalysis,
}

/// Per-play value of a metric; lower is always better.
pub fn metric_value(a: &SessionAnalysis, key: &str) -> Option<(f64, usize)> {
    let parts: Vec<&str> = key.split(':').collect();
    let min = MIN_GROUP_HITS / 2; // per-play floor for trend points
    match parts.as_slice() {
        ["bias_abs"] => (a.heads.n >= min).then(|| (a.heads.median.abs(), a.heads.n)),
        ["spread"] => (a.heads.n >= min).then(|| (a.heads.mad, a.heads.n)),
        ["drift_abs"] => a.drift.as_ref().filter(|_| a.heads.n >= 100).map(|d| ((d.end_ms - d.start_ms).abs(), a.heads.n)),
        ["lane", l, "spread"] => a.lanes.iter().find(|g| g.key == format!("lane:{l}")).filter(|g| g.n_hits >= min).map(|g| (g.summary.mad, g.n_hits)),
        ["lane", l, "bias_abs"] => {
            let g = a.lanes.iter().find(|g| g.key == format!("lane:{l}"))?;
            g.bias_vs_rest.map(|i| (i.estimate.abs(), g.n_hits))
        }
        ["pattern", p, "spread"] => group_stats(a, &format!("pattern:{p}")).filter(|g| g.n_hits >= min).map(|g| (g.summary.mad, g.n_hits)),
        ["pattern", p, "miss_rate"] => group_stats(a, &format!("pattern:{p}")).filter(|g| g.n_events >= min).map(|g| (100.0 * g.miss_rate, g.n_events)),
        ["density", "spread"] => spread_between_edges(&a.density, MIN_GROUP_HITS),
        ["stamina", "spread"] => spread_between_thirds(&a.thirds, min),
        ["ln", "release_bias_abs"] => (a.releases.n >= min).then(|| (a.releases.median.abs(), a.releases.n)),
        ["ln", "early_release"] => (a.ln_count >= 10).then(|| (100.0 * a.early_releases as f64 / a.ln_count as f64, a.ln_count)),
        ["ln", "co_hold_same_hand"] => a.co_hold.as_ref().filter(|c| c.co_onset_same_hand.n >= 5).map(|c| (100.0 * c.co_onset_same_hand.co_hold_rate, c.co_onset_same_hand.n)),
        ["ln", "co_hold_opp_hand"] => a.co_hold.as_ref().filter(|c| c.co_onset_opp_hand.n >= 5).map(|c| (100.0 * c.co_onset_opp_hand.co_hold_rate, c.co_onset_opp_hand.n)),
        ["ln", "co_hold_mid_same"] => a.co_hold.as_ref().filter(|c| c.mid_hold_same_hand.n >= 5).map(|c| (100.0 * c.mid_hold_same_hand.co_hold_rate, c.mid_hold_same_hand.n)),
        ["chord", "spread"] => (a.chord_spread.n >= min).then(|| (a.chord_spread.median, a.chord_spread.n)),
        _ => None,
    }
}

fn spread_between_edges(groups: &[GroupStats], min_hits: usize) -> Option<(f64, usize)> {
    let mut eligible = groups.iter().filter(|g| g.n_hits >= min_hits);
    let low = eligible.next()?;
    let high = eligible.next_back()?;
    Some((high.summary.mad - low.summary.mad, high.n_hits))
}

fn spread_between_thirds(groups: &[GroupStats], min_hits: usize) -> Option<(f64, usize)> {
    let (first, last) = (groups.first()?, groups.last()?);
    (groups.len() >= 2 && first.n_hits >= min_hits && last.n_hits >= min_hits)
        .then(|| (last.summary.mad - first.summary.mad, last.n_hits))
}

/// Which metric tracks a given insight key.
pub fn metric_for_insight(key: &str) -> Option<String> {
    let p: Vec<&str> = key.split(':').collect();
    Some(match p.as_slice() {
        ["bias"] => "bias_abs".into(),
        ["drift"] => "drift_abs".into(),
        ["lane", l, "spread"] => format!("lane:{l}:spread"),
        ["lane", l, "bias"] => format!("lane:{l}:bias_abs"),
        ["pattern", x, "spread"] => format!("pattern:{x}:spread"),
        ["pattern", x, "miss"] => format!("pattern:{x}:miss_rate"),
        ["density", "spread"] => "density:spread".into(),
        ["stamina", "spread"] => "stamina:spread".into(),
        ["ln", "release_bias"] => "ln:release_bias_abs".into(),
        ["ln", "early_release"] => "ln:early_release".into(),
        ["ln", "co_hold_same_hand"] => "ln:co_hold_same_hand".into(),
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Focus {
    All,
    Tag(u32),
    Lane(u8),
    Releases,
    Dense,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExerciseTemplate {
    pub title: String,
    pub purpose: String,
    pub instructions: Vec<String>,
    pub suggested_rate: f64,
    pub target: String,
    pub focus: Focus,
    pub metric_key: String,
    /// True when this is better handled in the Calibration lab than by drilling.
    pub calibration_first: bool,
}

pub fn template_for(insight_key: &str) -> Option<ExerciseTemplate> {
    let metric_key = metric_for_insight(insight_key)?;
    let p: Vec<&str> = insight_key.split(':').collect();
    let t = |title: &str, purpose: &str, instr: &[&str], rate: f64, focus: Focus, cal: bool| ExerciseTemplate {
        title: title.into(),
        purpose: purpose.into(),
        instructions: instr.iter().map(|s| s.to_string()).collect(),
        suggested_rate: rate,
        target: clean_threshold(&metric_key, None).1,
        focus,
        metric_key: metric_key.clone(),
        calibration_first: cal,
    };
    Some(match p.as_slice() {
        ["bias"] => t(
            "Beat alignment",
            "Separate a setup offset from your own early/late tendency, then practise centring hits.",
            &["Run the audio and moving-target visual tap tests in the Calibration Lab first (with live dots hidden so feedback does not mask your natural anticipation; Aschersleben 2002).",
              "If the bias persists after calibration, play a low-density chart you know well at 1.0x, locking onto the auditory beat rather than reacting visually.",
              "After 2–3 reps on one chart, interleave with a second familiar chart (contextual interference; Shea & Morgan 1979) and stop before fatigue sets in."],
            1.0, Focus::All, true),
        ["drift"] => t(
            "Steady tempo hold",
            "Keep timing stable from start to finish without rushing or dragging.",
            &["Play the section shown at a comfortable rate (~85–90% clean execution; Wilson et al. 2019; Guadagnoli & Lee 2004), focusing on keeping the same relaxed tempo throughout.",
              "Rest 90–120 seconds between attempts and stop after 4–5 reps so fatigue does not reinforce drift.",
              "Retest after a night of sleep to capture offline motor consolidation (Walker et al. 2002)."],
            0.9, Focus::All, false),
        ["lane", l, kind] => {
            let lane: u8 = l.parse().ok()?;
            let (title, purpose) = if *kind == "bias" {
                (format!("Lane {lane} timing alignment"), format!("Bring lane {lane}'s median timing in line with the other lanes."))
            } else {
                (format!("Lane {lane} timing spread"), format!("Tighten the spread of hits on lane {lane}."))
            };
            t(&title, &purpose,
              &[&format!("Start the lane-{lane} section slowed to a challenge-point rate (~85–90% clean accuracy; Guadagnoli & Lee 2004)."),
                "Aim for every lane to sound equally crisp on the receptor line; raise the rate by 0.05x only after two consecutive clean reps.",
                "After 3 focused reps, interleave with another chart or ±0.05x rate variation to strengthen retention and transfer (Shea & Morgan 1979)."],
              0.85, Focus::Lane(lane), false)
        }
        ["pattern", x, kind] => {
            let (bit, _, label, _) = TAGS.iter().find(|t| t.1 == pattern_tag_key(x)).copied()?;
            let (title, how): (&str, &[&str]) = match bit {
                tag::JACK | tag::MINIJACK | tag::LONGJACK => ("Jack control", &[
                    "Practise the repeated same-lane section below at a challenge-point rate (~85–90% clean; Wilson et al. 2019).",
                    "Keep presses even rather than rushing later hits; step up +0.05x only after two clean attempts.",
                    "Space short 5-rep blocks with 60–90 s rest and interleave with a different pattern chart before finishing (Shea & Morgan 1979).",
                ]),
                tag::CHORDJACK => ("Chordjack control", &[
                    "Slow down the chordjack section so every chord lands cleanly together without mashing.",
                    "Step up +0.05x after two clean reps and rest 90 s between blocks to avoid hand tension.",
                ]),
                tag::CHORD | tag::HAND_CHORD => ("Chord synchronisation", &[
                    "Practise the chord-heavy section below slowed down; aim for a single crisp simultaneous 'click' across fingers.",
                    "Interleave 2–3 reps here with another chord chart so synchronization transfers rather than memorizing one chart (Shea & Morgan 1979).",
                    "Rest 60–90 s between blocks and retest after sleep consolidation (Walker et al. 2002).",
                ]),
                tag::STREAM | tag::JUMPSTREAM | tag::HANDSTREAM | tag::BROKEN_STREAM => ("Progressive stream control", &[
                    "Start at a rate where you stay near the ~85% optimal challenge point (Guadagnoli & Lee 2004; Wilson et al. 2019).",
                    "Raise rate by 0.05x after two clean attempts; drop back 0.05x immediately if tension or mashing appears.",
                    "Finish by alternating two different stream charts at varied rates (±0.05x) to boost transfer (Shea & Morgan 1979).",
                ]),
                tag::TRILL | tag::ONE_HAND_TRILL | tag::SPLIT_TRILL | tag::JUMPTRILL => ("Trill evenness", &[
                    "Practise the trill section slowly so alternating fingers stay evenly spaced without galloping.",
                    "Use short distributed blocks (5 reps, 60–90 s rest; Cepeda et al. 2006) and vary rate slightly (±0.05x) between later reps.",
                ]),
                tag::HOLD_AND_TAP | tag::SAME_HAND_LN => ("Hold + tap finger independence", &[
                    "Hold the long note with just enough light pressure to keep the key down, letting the tail land cleanly on the receptor line while the other key taps lightly.",
                    "Start slowed down (0.80–0.85x) until you stop accidentally lifting the held key early, then raise by 0.05x after two clean reps.",
                    "Interleave with a second LN-hybrid chart before ending so finger independence transfers across patterns (Shea & Morgan 1979).",
                ]),
                tag::SHIELD | tag::REVERSE_SHIELD | tag::LONG_NOTE => ("Long-note shield & entry", &[
                    "Practise the LN section slowly; clearly separate the tap from the hold head or release tail without mashing them together.",
                    "Step up +0.05x after two clean attempts and retest after overnight consolidation (Walker et al. 2002).",
                ]),
                tag::RUNNING_MAN | tag::ANCHOR => ("Anchor & running-man control", &[
                    "Lock the repeating anchor finger onto the beat first, then layer the moving lanes calmly around it.",
                    "Drop rate until the anchor stays dead-steady; step up +0.05x only after two clean reps.",
                ]),
                tag::GALLOP | tag::FLAM => ("Rhythm & grace-note timing", &[
                    "Listen carefully to the uneven gallop or micro-flam rhythm at a reduced rate instead of flattening it into a uniform stream.",
                    "Step up +0.05x once two attempts preserve the exact spacing.",
                ]),
                tag::DENSE_BURST | tag::DENSITY_JUMP => ("Density transitions", &[
                    "Practise the lead-in and density jump at a challenge-point rate; stay relaxed entering the burst.",
                    "Interleave this transition with a contrasting chart so reading and speed-switching transfer (Shea & Morgan 1979).",
                ]),
                _ => ("Pattern control", &[
                    "Practise the section below at a controlled rate (~85–90% clean), then build speed in 0.05x steps.",
                    "Keep sessions short with rest between reps and interleave with a second chart for stronger retention (Cepeda et al. 2006).",
                ]),
            };
            if *kind == "miss" {
                t(&format!("{label} miss control"), &format!("Miss fewer notes on {}.", label.to_lowercase()),
                  &["Slow this section until you can hit every note. Focus on the notes you tend to miss, then raise the rate after two clean reps."],
                  0.85, Focus::Tag(bit), false)
            } else {
                t(title, &format!("Tighten timing on {}.", label.to_lowercase()), how, 0.85, Focus::Tag(bit), false)
            }
        }
        ["density", _] => t(
            "Dense-section control",
            "Hold consistency when note density climbs.",
            &["Practise the densest section below at a rate where you hold ~85–90% clean timing (Guadagnoli & Lee 2004; Wilson et al. 2019).",
              "Increase rate by 0.05x after two clean attempts; take 60–90 s rest between reps.",
              "Interleave with a second dense chart and retest after overnight sleep consolidation (Walker et al. 2002)."],
            0.85, Focus::Dense, false),
        ["stamina", _] => t(
            "Sustained control with rest",
            "Keep consistency late in long charts without over-practising.",
            &["Play a full chart of moderate density staying relaxed in the opening third.",
              "Rest at least 3 minutes between plays; stop after 3 plays to avoid reinforcing fatigued mechanics.",
              "Space stamina sessions across days rather than grinding consecutively (distributed practice; Cepeda et al. 2006)."],
            1.0, Focus::All, false),
        ["ln", "release_bias"] => t(
            "Release timing alignment",
            "Centre the release of long notes on the tail beat.",
            &["Practise the LN-heavy section at a comfortable rate, counting the release beat until each tail meets the receptor.",
              "Check whether your median release is early or late and adjust toward the beat."],
            0.9, Focus::Releases, false),
        ["ln", "early_release"] => t(
            "Prevent early releases",
            "Release long notes on time instead of letting go early.",
            &["Practise the LN-heavy section below slowed down, counting the release beat until the tail meets the receptor.",
              "Interleave with a second LN chart once you hit two clean reps so release timing generalizes (Shea & Morgan 1979).",
              "Rest 60–90 s between reps and retest after a night of sleep (Walker et al. 2002)."],
            0.9, Focus::Releases, false),
        ["ln", "co_hold_same_hand"] => t(
            "LN+Tap finger independence",
            "Release the tap finger cleanly on simultaneous LN+tap chords instead of holding both keys down together.",
            &["On every simultaneous LN+tap chord, intentionally bounce the tap finger straight back up while keeping light, steady weight on the held LN finger.",
              "Start slowed down (0.85×) so you can feel the tap finger lift independently without early-releasing the LN; raise +0.05× after two clean reps.",
              "Interleave with a second LN-hybrid chart before finishing so independent finger release transfers across patterns (Shea & Morgan 1979)."],
            0.85, Focus::Tag(tag::SAME_HAND_LN | tag::HOLD_AND_TAP), false),
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaknessEvidence {
    pub play_id: i64,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub present: bool,
    pub value: f64,
    pub n: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WeaknessStatus {
    /// Seen in >= 3 plays and in >= 40% of plays where it could be measured.
    Verified,
    /// Seen at least twice, not yet consistent enough to act on.
    Emerging,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Weakness {
    pub key: String,
    pub title: String,
    pub status: WeaknessStatus,
    pub plays_present: usize,
    pub plays_eligible: usize,
    pub metric_key: String,
    pub recent_median: f64,
    pub example: Insight,
    pub evidence: Vec<WeaknessEvidence>,
    pub template: Option<ExerciseTemplate>,
}

/// Aggregate per-play insights over the most recent plays.
pub fn detect_weaknesses(plays: &[PlayRecord], recent: usize) -> Vec<Weakness> {
    let mut sorted: Vec<&PlayRecord> = plays.iter().collect();
    sorted.sort_by_key(|p| std::cmp::Reverse(p.played_at_ms));
    sorted.truncate(recent);
    let mut keys: Vec<String> = sorted.iter().flat_map(|p| p.analysis.insights.iter().map(|i| i.key.clone())).collect();
    keys.sort();
    keys.dedup();
    let mut out = Vec::new();
    for key in keys {
        let Some(metric_key) = metric_for_insight(&key) else { continue };
        let mut evidence = Vec::new();
        let mut example: Option<Insight> = None;
        for p in &sorted {
            let present = p.analysis.insights.iter().find(|i| i.key == key);
            if let Some((v, n)) = metric_value(&p.analysis, &metric_key) {
                evidence.push(WeaknessEvidence { play_id: p.play_id, chart_label: p.chart_label.clone(), played_at_ms: p.played_at_ms, present: present.is_some(), value: v, n });
            }
            if example.is_none() {
                example = present.cloned();
            }
        }
        let present = evidence.iter().filter(|e| e.present).count();
        let eligible = evidence.len();
        if present < 2 || eligible == 0 {
            continue;
        }
        let status = if present >= 3 && present as f64 / eligible as f64 >= 0.4 { WeaknessStatus::Verified } else { WeaknessStatus::Emerging };
        let vals: Vec<f64> = evidence.iter().map(|e| e.value).collect();
        let ex = example.unwrap();
        out.push(Weakness {
            title: ex.title.clone(),
            key: key.clone(),
            status,
            plays_present: present,
            plays_eligible: eligible,
            metric_key,
            recent_median: stats::median(&vals),
            example: ex,
            evidence,
            template: template_for(&key),
        });
    }
    out.sort_by(|a, b| {
        (b.status == WeaknessStatus::Verified)
            .cmp(&(a.status == WeaknessStatus::Verified))
            .then((b.plays_present as f64 / b.plays_eligible as f64).total_cmp(&(a.plays_present as f64 / a.plays_eligible as f64)))
    });
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PracticeSection {
    /// Section to practise (song ms).
    pub start_ms: i32,
    pub end_ms: i32,
    /// Where to start playing so the rhythm is established (4 beats earlier).
    pub lead_in_ms: i32,
    pub focus_notes: usize,
    pub focus_misses: usize,
    pub focus_spread: f64,
}

fn matches(a: &AnalysedEvent, f: Focus) -> bool {
    match f {
        Focus::All => a.e.kind == EventKind::Head,
        Focus::Tag(b) => a.e.kind == EventKind::Head && a.tags & b != 0,
        Focus::Lane(l) => a.e.kind == EventKind::Head && a.e.lane == l,
        Focus::Releases => a.e.kind == EventKind::Release,
        Focus::Dense => a.e.kind == EventKind::Head && a.local_nps >= 10.0,
    }
}

/// Find the window (~`len_real_ms` long) where the player struggled most with `focus`.
pub fn find_section(events: &[AnalysedEvent], focus: Focus, rate: f64, bpm: f64, len_real_ms: f64) -> Option<PracticeSection> {
    let f: Vec<&AnalysedEvent> = events.iter().filter(|a| matches(a, focus)).collect();
    if f.len() < 10 {
        return None;
    }
    let len = (len_real_ms * rate) as i32;
    let trouble = |a: &AnalysedEvent| -> f64 {
        if a.e.judgement == Judgement::Miss { 2.0 } else { (a.e.hit_error_ms.unwrap_or(0.0).abs() / 30.0).min(2.0) }
    };
    let (mut best, mut best_score, mut j, mut score) = (None, -1.0, 0usize, 0.0);
    for i in 0..f.len() {
        while j < f.len() && f[j].e.target_ms < f[i].e.target_ms + len {
            score += 1.0 + trouble(f[j]);
            j += 1;
        }
        if j - i >= 10 && score > best_score {
            best_score = score;
            best = Some((i, j));
        }
        score -= 1.0 + trouble(f[i]);
    }
    let (i, j) = best?;
    let sec = &f[i..j];
    let errs: Vec<f64> = sec.iter().filter(|a| a.e.judgement != Judgement::Miss).filter_map(|a| a.e.hit_error_ms).collect();
    let start = sec[0].e.target_ms;
    let beat = if bpm > 0.0 { 60000.0 / bpm } else { 500.0 };
    let lead = (4.0 * beat).max(2000.0 * rate) as i32;
    Some(PracticeSection {
        start_ms: start,
        end_ms: sec[sec.len() - 1].e.target_ms,
        lead_in_ms: (start - lead).max(0),
        focus_notes: sec.len(),
        focus_misses: sec.iter().filter(|a| a.e.judgement == Judgement::Miss).count(),
        focus_spread: stats::mad(&errs),
    })
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricPoint {
    pub play_id: i64,
    pub chart_id: i64,
    pub played_at_ms: i64,
    pub value: f64,
    pub n: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Phase {
    pub label: String,
    pub description: String,
    pub n_plays: usize,
    pub median: Option<f64>,
    /// median(phase) - median(baseline); negative = better (lower is better).
    pub vs_baseline: Option<Interval>,
    pub verdict: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExerciseEvaluation {
    pub metric_key: String,
    pub baseline: Phase,
    pub practice: Phase,
    pub retest: Phase,
    pub retention: Phase,
    pub transfer: Phase,
}

pub const RETENTION_DAYS: i64 = 7;
pub const MIN_PHASE_PLAYS: usize = 5;
const DAY: i64 = 86_400_000;

fn phase(label: &str, desc: &str, pts: &[&MetricPoint], base: &[f64]) -> Phase {
    let vals: Vec<f64> = pts.iter().map(|p| p.value).collect();
    let median = (!vals.is_empty()).then(|| stats::median(&vals));
    let vs = if label == "Baseline" { None } else { stats::bootstrap_diff(&vals, base, stats::median, 31) };
    // Guard small-sample bootstrap comparisons (n < 15) with a Phipson & Smyth (2010) permutation test.
    let perm_ok = if label == "Baseline" || vals.len().min(base.len()) >= 15 {
        true
    } else {
        stats::permutation_p_diff(&vals, base, stats::median, 131).is_some_and(|p| p < 0.05)
    };
    let verdict = if label == "Baseline" {
        if vals.len() < MIN_PHASE_PLAYS { format!("Baseline has {} plays; {MIN_PHASE_PLAYS} are needed for comparisons.", vals.len()) } else { format!("{} plays before the exercise started.", vals.len()) }
    } else if vals.is_empty() {
        "No plays yet.".into()
    } else if vals.len() < MIN_PHASE_PLAYS || base.len() < MIN_PHASE_PLAYS {
        format!("{} play(s) so far; at least {MIN_PHASE_PLAYS} here and in the baseline are needed to judge.", vals.len())
    } else {
        match vs {
            Some(i) if i.hi < 0.0 && perm_ok => format!("Improved by {:.1} (95% CI {:.1} to {:.1}).", -i.estimate, -i.hi, -i.lo),
            Some(i) if i.lo > 0.0 && perm_ok => format!("Worse by {:.1} (95% CI {:.1} to {:.1}).", i.estimate, i.lo, i.hi),
            Some(i) => format!("No clear change ({:+.1}, 95% CI {:+.1} to {:+.1}).", i.estimate, i.lo, i.hi),
            None => "Not enough data.".into(),
        }
    };
    Phase { label: label.into(), description: desc.into(), n_plays: vals.len(), median, vs_baseline: vs, verdict }
}

pub fn evaluate_exercise(
    metric_key: &str,
    points: &[MetricPoint],
    started_at: i64,
    completed_at: Option<i64>,
    practice_chart: Option<i64>,
    source_chart: Option<i64>,
) -> ExerciseEvaluation {
    let pcharts: Vec<i64> = practice_chart.into_iter().collect();
    evaluate_exercise_full(metric_key, points, &[], started_at, completed_at, completed_at.is_some(), &pcharts, source_chart)
}

/// Full exercise evaluation with drill measurements used in Practice and full-song trend
/// measurements used for the other phases.
pub fn evaluate_exercise_full(
    metric_key: &str,
    points: &[MetricPoint],
    practice_points: &[MetricPoint],
    started_at: i64,
    ended_at: Option<i64>,
    is_completed: bool,
    practice_charts: &[i64],
    source_chart: Option<i64>,
) -> ExerciseEvaluation {
    let mut all_base: Vec<&MetricPoint> = points.iter().filter(|p| p.played_at_ms < started_at).collect();
    all_base.sort_by_key(|p| std::cmp::Reverse((p.played_at_ms, p.play_id)));
    all_base.truncate(10);
    let all_base_vals: Vec<f64> = all_base.iter().map(|p| p.value).collect();

    // Prefer a chart-matched baseline for retest/retention when >= MIN_PHASE_PLAYS prior plays
    // exist on the source chart, avoiding cross-chart difficulty confounding.
    let mut chart_base: Vec<&MetricPoint> = match source_chart {
        Some(sc) => points.iter().filter(|p| p.played_at_ms < started_at && p.chart_id == sc).collect(),
        None => Vec::new(),
    };
    chart_base.sort_by_key(|p| std::cmp::Reverse((p.played_at_ms, p.play_id)));
    chart_base.truncate(10);
    let use_chart_base = chart_base.len() >= MIN_PHASE_PLAYS;
    let source_base_vals: Vec<f64> = if use_chart_base {
        chart_base.iter().map(|p| p.value).collect()
    } else {
        all_base_vals.clone()
    };

    let end = ended_at.unwrap_or(i64::MAX);
    let is_practice_chart = |c: i64| practice_charts.contains(&c);
    let in_ex = |c: i64| is_practice_chart(c) || Some(c) == source_chart;
    let mut practice: Vec<&MetricPoint> = points
        .iter()
        .filter(|p| p.played_at_ms >= started_at && p.played_at_ms < end && is_practice_chart(p.chart_id))
        .collect();
    // The grader's measurement takes precedence when both sample floors are satisfied.
    for point in practice_points {
        if point.played_at_ms >= started_at && point.played_at_ms < end {
            if let Some(existing) = practice.iter_mut().find(|p| p.play_id == point.play_id) {
                *existing = point;
            } else {
                practice.push(point);
            }
        }
    }
    let completed_ts = is_completed.then_some(ended_at).flatten();
    let after = completed_ts.unwrap_or(started_at);
    let practice_only_source = practice_charts.len() == 1 && Some(practice_charts[0]) == source_chart;
    let retest: Vec<&MetricPoint> = if !is_completed && ended_at.is_some() {
        Vec::new()
    } else {
        points
            .iter()
            .filter(|p| {
                Some(p.chart_id) == source_chart
                    && p.played_at_ms >= after
                    && p.played_at_ms < after + RETENTION_DAYS * DAY
                    && (completed_ts.is_some() || !practice_only_source)
            })
            .collect()
    };
    let retention: Vec<&MetricPoint> = match completed_ts {
        Some(c) => points.iter().filter(|p| Some(p.chart_id) == source_chart && p.played_at_ms >= c + RETENTION_DAYS * DAY).collect(),
        None => Vec::new(),
    };
    let transfer: Vec<&MetricPoint> = points.iter().filter(|p| p.played_at_ms >= started_at && !in_ex(p.chart_id)).collect();
    let base_note = "Up to 10 measurable plays before this drill, used for phase comparisons.";
    let retest_desc = if use_chart_base {
        "The original chart within 7 days after completing (vs chart-matched baseline)."
    } else {
        "The original chart within 7 days after completing (compared against multi-chart baseline)."
    };
    let retention_desc = if use_chart_base {
        "The original chart 7+ days after completing (vs chart-matched baseline)."
    } else {
        "The original chart 7+ days after completing (compared against multi-chart baseline)."
    };
    ExerciseEvaluation {
        metric_key: metric_key.into(),
        baseline: phase("Baseline", base_note, &all_base, &all_base_vals),
        practice: phase("Practice", "Plays of the drill clip or practice chart while the exercise is active.", &practice, &source_base_vals),
        retest: phase("Retest", retest_desc, &retest, &source_base_vals),
        retention: phase("Retention", retention_desc, &retention, &source_base_vals),
        transfer: phase("Transfer", "Other non-drill charts since the exercise started.", &transfer, &all_base_vals),
    }
}

// ---------------------------------------------------------------------------
// Dynamic Replay-Driven Rep Grader & Adaptive Coach
// ---------------------------------------------------------------------------

/// Input replay record used to automatically grade a practice rep and adapt drill coaching.
#[derive(Debug, Clone)]
pub struct DrillPlayInput {
    pub play_id: i64,
    pub chart_id: i64,
    pub chart_label: String,
    pub played_at_ms: i64,
    pub rate: f64,
    pub accuracy: f64,
    pub ended_early: bool,
    pub is_clip: bool,
    pub analysis: SessionAnalysis,
    /// Optional replay events for a group comparison below the analysis CI sample floor.
    pub events: Vec<AnalysedEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradedRep {
    pub play_id: Option<i64>,
    pub played_at_ms: i64,
    pub chart_label: String,
    pub rate: f64,
    pub accuracy: Option<f64>,
    pub ended_early: bool,
    pub is_clip: bool,
    pub metric_value: Option<f64>,
    pub threshold: Option<f64>,
    pub unit: String,
    pub clean: bool,
    /// Encouraging 3-tier honest verdict: "clean" | "progress" | "building".
    pub tier: String,
    /// Optional real statistical highlight for this rep (e.g., "New drill best!", "32% tighter than baseline").
    pub win: Option<String>,
    /// True for the opening cold-hand rep after a long break (Adams 1961 warm-up decrement);
    /// never triggers a rate step-down on its own.
    #[serde(default)]
    pub is_warmup: bool,
    pub reason: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrillCoaching {
    pub threshold: f64,
    pub threshold_label: String,
    pub unit: String,
    pub recommended_rate: f64,
    pub rate_delta: f64,
    pub rate_reason: String,
    /// "start" | "build" | "step_up" | "step_down" | "retest_ready"
    pub stage: String,
    pub headline: String,
    pub detail: String,
    pub clean_streak: usize,
    pub rough_streak: usize,
    pub auto_reps: usize,
    pub auto_clean: usize,
    pub auto_progress: usize,
    pub latest_metric: Option<f64>,
    pub baseline_median: Option<f64>,
    /// Measurable real wins across this drill (OPTIMAL enhanced-expectancies feedback, never fake praise).
    pub wins: Vec<String>,
    /// Non-null when note heads are consistently >= 18 ms early/late on a non-bias drill.
    pub offset_confound_ms: Option<f64>,
    pub graded_reps: Vec<GradedRep>,
}

pub fn metric_unit(metric_key: &str) -> &'static str {
    if metric_key.ends_with(":miss_rate")
        || metric_key == "ln:early_release"
        || metric_key.starts_with("ln:co_hold")
    {
        "%"
    } else {
        "ms"
    }
}

const RELATIVE_SPREAD_MS: f64 = 2.5;
const RELATIVE_MIN_HITS: usize = 8;
const GROUP_MISS_PCT: f64 = 8.0;
const HEAD_MISS_PCT: f64 = 15.0;
const MIN_ACCURACY: f64 = 65.0;
const EARLY_RELEASE_PCT: f64 = 10.0;
const RELEASE_MIN_NOTES: usize = 5;
const CLIP_DENSITY_MIN_HITS: usize = 8;

// Compare and print the same numbers, including at exact equality.
fn shown(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn spread_group(key: &str) -> Option<&str> {
    let (group, metric) = key.rsplit_once(':')?;
    (metric == "spread" && (group.starts_with("lane:") || group.starts_with("pattern:"))).then_some(group)
}

fn pattern_tag_key(key: &str) -> &str {
    if key == "jacks" { "jack" } else { key }
}

fn group_stats<'a>(a: &'a SessionAnalysis, group: &str) -> Option<&'a GroupStats> {
    a.lanes.iter().chain(&a.patterns).find(|g| g.key == group)
        .or_else(|| (group == "pattern:jacks").then(|| a.patterns.iter().find(|g| g.key == "pattern:jack")).flatten())
}

fn rest_hit_errors(events: &[AnalysedEvent], group: &str) -> Option<Vec<f64>> {
    let (kind, id) = group.split_once(':')?;
    let focus = match kind {
        "lane" => Focus::Lane(id.parse().ok()?),
        "pattern" => Focus::Tag(TAGS.iter().find(|t| t.1 == pattern_tag_key(id))?.0),
        _ => return None,
    };
    Some(events.iter()
        .filter(|ev| ev.e.kind == EventKind::Head && ev.e.judgement != Judgement::Miss && !matches(ev, focus))
        .filter_map(|ev| ev.e.hit_error_ms)
        .filter(|error| error.is_finite())
        .collect())
}

/// Whether a saved analysis needs the raw events to compare this group with the rest.
pub fn drill_needs_events(a: &SessionAnalysis, key: &str) -> bool {
    if let Some(group) = spread_group(key) {
        return group_stats(a, group).is_some_and(|g| g.n_hits >= RELATIVE_MIN_HITS && g.spread_vs_rest.is_none());
    }
    key.strip_suffix(":bias_abs").filter(|group| group.starts_with("lane:"))
        .and_then(|group| group_stats(a, group))
        .is_some_and(|g| g.n_hits >= 5 && g.bias_vs_rest.is_none())
}

/// Compute the clean-rep target and all of its grading conditions.
pub fn clean_threshold(metric_key: &str, baseline_median: Option<f64>) -> (f64, String) {
    let target = |factor: f64, min: f64, max: f64, default: f64| {
        shown(baseline_median.filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| (v * factor).clamp(min, max)).unwrap_or(default))
    };
    let parts: Vec<&str> = metric_key.split(':').collect();
    let (threshold, label) = match parts.as_slice() {
        ["bias_abs"] => (target(0.65, 3.0, 8.0, 4.5), "Absolute median timing error".into()),
        ["drift_abs"] => (target(0.70, 5.0, 10.0, 6.0), "Absolute start-to-end drift".into()),
        ["ln", "release_bias_abs"] => (target(0.70, 5.0, 12.0, 7.0), "Absolute median release error".into()),
        ["ln", "early_release"] => (target(0.60, 5.0, 12.0, 6.0), "Early releases".into()),
        ["ln", "co_hold_same_hand"] => (target(0.65, 15.0, 35.0, 25.0), "Same-hand co-hold rate".into()),
        ["lane", l, "spread"] => (target(0.85, 9.0, 22.0, 14.0), format!("Lane {l} spread")),
        ["lane", l, "bias_abs"] => (target(0.65, 3.0, 7.5, 4.0), format!("Absolute lane {l} bias vs other lanes")),
        ["pattern", p, "spread"] => (target(0.85, 9.0, 22.0, 14.0), format!("{p} spread")),
        ["pattern", p, "miss_rate"] => (target(0.60, 2.5, 8.0, 4.0), format!("{p} miss rate")),
        ["density", "spread"] => (target(0.70, 3.0, 8.0, 4.0), "Spread increase from low to high density".into()),
        ["stamina", "spread"] => (target(0.70, 3.0, 8.0, 4.0), "Spread increase from first to final third".into()),
        ["chord", "spread"] => (target(0.80, 6.0, 14.0, 9.0), "Chord spread".into()),
        _ => (target(0.85, 9.0, 20.0, 14.0), "Timing spread".into()),
    };
    let unit = if metric_unit(metric_key) == "%" { "%" } else { " ms" };
    let mut goal = format!("{label} ≤ {threshold:.1}{unit}");
    if spread_group(metric_key).is_some() {
        goal.push_str(&format!(" or at most {RELATIVE_SPREAD_MS:.1} ms wider than the rest ({RELATIVE_MIN_HITS}+ hits each). Group misses ≤ {GROUP_MISS_PCT:.1}%"));
    }
    if metric_key == "ln:release_bias_abs" {
        goal.push_str(&format!(". Early releases ≤ {EARLY_RELEASE_PCT:.1}% with {RELEASE_MIN_NOTES}+ long notes"));
    }
    goal.push_str(&format!(". Finish with accuracy ≥ {MIN_ACCURACY:.1}% and head misses ≤ {HEAD_MISS_PCT:.1}%."));
    (threshold, goal)
}

/// Per-play metric for grading and Practice evaluation, with smaller sample floors than trends.
pub fn drill_metric_value(play: &DrillPlayInput, key: &str) -> Option<(f64, usize)> {
    let a = &play.analysis;
    metric_value(a, key).or_else(|| {
        let parts: Vec<&str> = key.split(':').collect();
        let min = 5;
        match parts.as_slice() {
            ["bias_abs"] => (a.heads.n >= min).then(|| (a.heads.median.abs(), a.heads.n)),
            ["spread"] => (a.heads.n >= min).then(|| (a.heads.mad, a.heads.n)),
            ["drift_abs"] => a.drift.as_ref().filter(|_| a.heads.n >= 40).map(|d| ((d.end_ms - d.start_ms).abs(), a.heads.n)),
            ["lane", l, "bias_abs"] => {
                let group = format!("lane:{l}");
                let g = group_stats(a, &group).filter(|g| g.n_hits >= min)?;
                let rest = rest_hit_errors(&play.events, &group)?;
                (rest.len() >= min).then(|| ((g.summary.median - stats::median(&rest)).abs(), g.n_hits))
            }
            ["lane" | "pattern", _, "spread"] => group_stats(a, spread_group(key)?)
                .filter(|g| g.n_hits >= min).map(|g| (g.summary.mad, g.n_hits)),
            ["pattern", p, "miss_rate"] => group_stats(a, &format!("pattern:{p}"))
                .filter(|g| g.n_events >= min).map(|g| (100.0 * g.miss_rate, g.n_events)),
            ["density", "spread"] => spread_between_edges(&a.density, CLIP_DENSITY_MIN_HITS),
            ["stamina", "spread"] => spread_between_thirds(&a.thirds, min),
            ["ln", "release_bias_abs"] => (a.releases.n >= min).then(|| (a.releases.median.abs(), a.releases.n)),
            ["ln", "early_release"] => (a.ln_count >= min).then(|| (100.0 * a.early_releases as f64 / a.ln_count as f64, a.ln_count)),
            ["ln", "co_hold_same_hand"] => a.co_hold.as_ref().filter(|c| c.co_onset_same_hand.n >= 3)
                .map(|c| (100.0 * c.co_onset_same_hand.co_hold_rate, c.co_onset_same_hand.n)),
            ["chord", "spread"] => (a.chord_spread.n >= min).then(|| (a.chord_spread.median, a.chord_spread.n)),
            _ => None,
        }
    }).filter(|(value, _)| value.is_finite())
}

fn relative_spread(play: &DrillPlayInput, group: &str, g: &GroupStats) -> Option<f64> {
    if let Some(ci) = g.spread_vs_rest {
        return Some(ci.estimate);
    }
    let rest = rest_hit_errors(&play.events, group)?;
    (g.n_hits >= RELATIVE_MIN_HITS && rest.len() >= RELATIVE_MIN_HITS)
        .then(|| g.summary.mad - stats::mad(&rest))
}

/// Automatically grade a single validated Quaver replay against an exercise's target metric,
/// baseline, and previous rep using an encouraging, statistically honest 3-tier rubric
/// (`clean` / `progress` / `building`).
pub fn grade_drill_play(play: &DrillPlayInput, metric_key: &str, baseline_median: Option<f64>) -> GradedRep {
    grade_drill_play_ctx(play, metric_key, baseline_median, None, None, None)
}

fn grade_drill_play_ctx(
    play: &DrillPlayInput,
    metric_key: &str,
    baseline_median: Option<f64>,
    prev_val: Option<f64>,
    prev_acc: Option<(f64, f64)>, // (acc, rate)
    best_so_far: Option<f64>,
) -> GradedRep {
    let unit = metric_unit(metric_key).to_string();
    let (threshold, _) = clean_threshold(metric_key, baseline_median);
    let mv = drill_metric_value(play, metric_key);
    let val_opt = mv.map(|(v, _)| v);

    let head_misses: usize = play.analysis.lanes.iter().map(|g| g.n_miss).sum();
    let total_heads: usize = play.analysis.lanes.iter().map(|g| g.n_events).sum();
    let miss_pct = if total_heads > 0 { 100.0 * head_misses as f64 / total_heads as f64 } else { 0.0 };

    if play.ended_early {
        return GradedRep {
            play_id: Some(play.play_id),
            played_at_ms: play.played_at_ms,
            chart_label: play.chart_label.clone(),
            rate: play.rate,
            accuracy: Some(play.accuracy),
            ended_early: true,
            is_clip: play.is_clip,
            metric_value: val_opt,
            threshold: Some(threshold),
            unit,
            clean: false,
            tier: "building".into(),
            win: None,
            is_warmup: false,
            reason: format!("Ended early ({:.1}% acc @ {:.2}x) — try −0.05x so you can finish the full section smoothly", play.accuracy, play.rate),
            source: "replay".into(),
        };
    }

    // Only flag genuine mashing / breakdown (high miss rate or collapsed accuracy).
    // Do NOT punish moderate accuracy (~75–84%) when misses are low, since a global offset shift
    // alone can cap accuracy around 80% even on controlled, near-zero-miss reps.
    if shown(miss_pct) > HEAD_MISS_PCT || shown(play.accuracy) < MIN_ACCURACY {
        let gate = if shown(miss_pct) > HEAD_MISS_PCT {
            format!("Head misses {:.1}% > {HEAD_MISS_PCT:.1}%", shown(miss_pct))
        } else {
            format!("Accuracy {:.1}% < {MIN_ACCURACY:.1}%", shown(play.accuracy))
        };
        return GradedRep {
            play_id: Some(play.play_id),
            played_at_ms: play.played_at_ms,
            chart_label: play.chart_label.clone(),
            rate: play.rate,
            accuracy: Some(play.accuracy),
            ended_early: false,
            is_clip: play.is_clip,
            metric_value: val_opt,
            threshold: Some(threshold),
            unit,
            clean: false,
            tier: "building".into(),
            win: None,
            is_warmup: false,
            reason: format!("{gate}. Ease the speed back to regain control."),
            source: "replay".into(),
        };
    }

    let base_valid = baseline_median.filter(|b| b.is_finite() && *b > 0.0);
    let acc_gain = prev_acc.and_then(|(pa, pr)| {
        let diff = play.accuracy - pa;
        (play.rate >= pr - 0.01 && diff >= 2.0).then_some(diff)
    });

    let (clean, tier, win, reason) = match mv {
        Some((val, n)) => {
            let mut extra_fail: Option<String> = None;
            let mut relative = None;
            let mut silver_lining: Option<String> = None;

            if metric_key == "ln:release_bias_abs" && play.analysis.ln_count >= RELEASE_MIN_NOTES {
                let er_pct = shown(100.0 * play.analysis.early_releases as f64 / play.analysis.ln_count as f64);
                if er_pct > EARLY_RELEASE_PCT {
                    extra_fail = Some(format!("early releases {er_pct:.1}% > {EARLY_RELEASE_PCT:.1}%"));
                } else if play.analysis.early_releases == 0 {
                    silver_lining = Some(format!("0 early releases (0/{})", play.analysis.ln_count));
                }
            }
            if let Some(group) = spread_group(metric_key) {
                if let Some(g) = group_stats(&play.analysis, group) {
                    let misses = shown(100.0 * g.miss_rate);
                    if misses > GROUP_MISS_PCT {
                        extra_fail = Some(format!("group misses {misses:.1}% > {GROUP_MISS_PCT:.1}%"));
                    }
                    relative = relative_spread(play, group, g).map(shown);
                }
            }
            let absolute_pass = shown(val) <= threshold;
            let relative_pass = relative.is_some_and(|diff| diff <= RELATIVE_SPREAD_MS);

            let is_new_best = best_so_far.is_some_and(|b| val < b - 0.3);
            let beat_base_pct = base_valid.and_then(|b| {
                let pct = (b - val) / b * 100.0;
                (pct >= 15.0).then_some(pct)
            });
            let beat_prev = prev_val.and_then(|pv| (val <= pv - 1.0).then_some(pv - val));
            let close_to_clean = val <= threshold * 1.25;

            if extra_fail.is_none() && (absolute_pass || relative_pass) {
                let win_tag = if is_new_best {
                    Some(format!("New drill best: {val:.1} {unit}!"))
                } else if let Some(pct) = beat_base_pct {
                    Some(format!("{pct:.0}% tighter than baseline"))
                } else if let Some(ref sl) = silver_lining {
                    Some(sl.clone())
                } else {
                    Some("Hit target cleanly".into())
                };
                let how = match relative.filter(|_| !absolute_pass) {
                    Some(diff) => format!("Spread vs rest {diff:+.1} ms (limit {RELATIVE_SPREAD_MS:.1} ms)"),
                    None => format!("{:.1} {unit} ≤ {threshold:.1} {unit} target", shown(val)),
                };
                (true, "clean".to_string(), win_tag, format!("{how} (n={n}) · {:.1}% @ {:.2}x", play.accuracy, play.rate))
            } else if extra_fail.is_none() && (beat_base_pct.is_some() || beat_prev.is_some() || close_to_clean || acc_gain.is_some()) {
                let gap = shown(shown(val) - threshold);
                let win_tag = if is_new_best {
                    Some(format!("New drill best: {val:.1} {unit}"))
                } else if let Some(pct) = beat_base_pct {
                    Some(format!("{pct:.0}% better than baseline"))
                } else if let Some(dp) = beat_prev {
                    Some(format!("−{dp:.1} {unit} tighter than last rep"))
                } else if let Some(da) = acc_gain {
                    Some(format!("+{da:.1}% acc vs last rep"))
                } else {
                    Some(format!("Only {gap:.1} {unit} from Clean"))
                };
                let extra_note = silver_lining.map(|s| format!(" · {s}")).unwrap_or_default();
                let msg = format!("{:.1} {unit} ({gap:.1} {unit} from Clean target){extra_note} · {:.1}% @ {:.2}x", shown(val), play.accuracy, play.rate);
                (false, "progress".to_string(), win_tag, msg)
            } else {
                let ef_note = extra_fail.map(|ef| format!(" ({ef})")).unwrap_or_default();
                let positive = silver_lining
                    .or_else(|| acc_gain.map(|da| format!("+{da:.1}% acc vs last rep")))
                    .map(|s| format!(" · nice: {s}"))
                    .unwrap_or_default();
                let msg = format!("{:.1} {unit} vs {threshold:.1} {unit} target{ef_note}{positive} · {:.1}% @ {:.2}x", shown(val), play.accuracy, play.rate);
                (false, "building".to_string(), None, msg)
            }
        }
        None => {
            let reason = if metric_key == "density:spread" {
                format!("Need {CLIP_DENSITY_MIN_HITS}+ hits in each of two density bins to grade this rep.")
            } else {
                "Too few relevant hits or notes to measure the drill target.".into()
            };
            (false, "building".into(), None, reason)
        }
    };

    GradedRep {
        play_id: Some(play.play_id),
        played_at_ms: play.played_at_ms,
        chart_label: play.chart_label.clone(),
        rate: play.rate,
        accuracy: Some(play.accuracy),
        ended_early: false,
        is_clip: play.is_clip,
        metric_value: val_opt,
        threshold: Some(threshold),
        unit,
        clean,
        tier,
        win,
        is_warmup: false,
        reason,
        source: "replay".into(),
    }
}

/// Build live adaptive coaching from an exercise's synced replays, baseline, and current target rate.
pub fn coach_exercise(
    metric_key: &str,
    base_rate: f64,
    target_reps: usize,
    baseline_median: Option<f64>,
    plays: &[DrillPlayInput],
) -> DrillCoaching {
    let unit = metric_unit(metric_key).to_string();
    let (threshold, threshold_label) = clean_threshold(metric_key, baseline_median);
    let safe_base = if base_rate.is_finite() && base_rate >= 0.5 && base_rate <= 2.0 { base_rate } else { 1.0 };

    let mut ordered: Vec<&DrillPlayInput> = plays.iter().collect();
    ordered.sort_by_key(|p| (p.played_at_ms, p.play_id));

    const WARMUP_GAP_MS: i64 = 45 * 60 * 1000;
    let mut graded: Vec<GradedRep> = Vec::with_capacity(ordered.len());
    let mut prev_val: Option<f64> = None;
    let mut prev_acc: Option<(f64, f64)> = None;
    let mut best_so_far: Option<f64> = None;
    let mut prev_ts: Option<i64> = None;
    for (idx, p) in ordered.iter().enumerate() {
        let mut g = grade_drill_play_ctx(p, metric_key, baseline_median, prev_val, prev_acc, best_so_far);
        // Adams (1961) warm-up decrement: the very first rep after a >= 45 min break (or first
        // cold-hand building rep of a sitting) is flagged as warm-up and won't trigger step-down.
        let after_long_gap = prev_ts.is_some_and(|t| p.played_at_ms - t >= WARMUP_GAP_MS);
        if after_long_gap || (idx == 0 && g.tier == "building") {
            g.is_warmup = true;
        }
        if let Some(v) = g.metric_value {
            if v.is_finite() {
                prev_val = Some(v);
                best_so_far = Some(best_so_far.map_or(v, |b| b.min(v)));
            }
        }
        prev_acc = Some((p.accuracy, p.rate));
        prev_ts = Some(p.played_at_ms);
        graded.push(g);
    }

    let auto_reps = graded.len();
    let auto_clean = graded.iter().filter(|g| g.clean).count();
    let auto_progress = graded.iter().filter(|g| g.tier == "progress").count();
    let latest_metric = graded.iter().rev().find_map(|g| g.metric_value).map(shown);

    // Detect global offset confound on non-bias drills so we point players to Calibration
    // instead of letting offset-capped accuracy discourage them.
    let offset_confound_ms = if metric_key != "bias_abs" && !ordered.is_empty() {
        let recent_heads: Vec<f64> = ordered
            .iter()
            .rev()
            .take(3)
            .map(|p| p.analysis.heads.median)
            .filter(|v| v.is_finite())
            .collect();
        if !recent_heads.is_empty() {
            let med = stats::median(&recent_heads);
            (med.abs() >= 18.0).then_some(med)
        } else {
            None
        }
    } else {
        None
    };

    // Real, measurable wins across this drill session (OPTIMAL enhanced-expectancies feedback).
    let mut wins: Vec<String> = Vec::new();
    if let (Some(best), Some(base)) = (best_so_far, baseline_median.filter(|b| b.is_finite() && *b > 0.0)) {
        let pct = (base - best) / base * 100.0;
        if pct >= 15.0 {
            wins.push(format!("Best rep: {best:.1} {unit} ({pct:.0}% tighter than your {base:.1} {unit} baseline)"));
        }
    }
    if ordered.len() >= 2 {
        let first_acc = ordered.first().unwrap().accuracy;
        let last_acc = ordered.last().unwrap().accuracy;
        if last_acc - first_acc >= 2.0 {
            wins.push(format!("Accuracy climbed +{:.1}% across this drill ({first_acc:.1}% → {last_acc:.1}%)", last_acc - first_acc));
        }
    }
    if let Some(last_play) = ordered.last() {
        if last_play.analysis.ln_count >= 10 && last_play.analysis.early_releases == 0 {
            wins.push(format!("Zero early LN releases on your latest run (0 / {} LNs)", last_play.analysis.ln_count));
        }
        if metric_key == "ln:co_hold_same_hand" {
            if let Some(ch) = &last_play.analysis.co_hold {
                if ch.co_onset_same_hand.n >= 3 && ch.co_onset_same_hand.co_held == 0 {
                    wins.push(format!("Zero same-hand co-holds on your latest run (0 / {})", ch.co_onset_same_hand.n));
                }
            }
        }
    }

    // Measure consecutive clean streak at latest played rate, and consecutive `building` streak
    // (NOTE: `progress` reps reset rough_streak so improving players are never told to slow down!).
    let anchor_rate = graded
        .last()
        .map(|g| g.rate)
        .filter(|r| r.is_finite() && *r >= 0.5 && *r <= 2.0)
        .unwrap_or(safe_base);

    let mut clean_streak = 0usize;
    for g in graded.iter().rev() {
        if g.clean && (g.rate - anchor_rate).abs() < 0.025 {
            clean_streak += 1;
        } else {
            break;
        }
    }
    let mut rough_streak = 0usize;
    for g in graded.iter().rev() {
        if g.is_warmup {
            continue;
        }
        if g.tier == "building" {
            rough_streak += 1;
        } else {
            break;
        }
    }

    let round_step = |r: f64| (r.clamp(0.5, 2.0) * 20.0).round() / 20.0;
    let (recommended_rate, rate_delta, rate_reason) = if auto_reps == 0 {
        (round_step(safe_base), 0.0, format!("Start at {:.2}x — RhythmSync will auto-grade each replay", round_step(safe_base)))
    } else if clean_streak >= 2 {
        let next = round_step(anchor_rate + 0.05);
        let delta = ((next - anchor_rate) * 100.0).round() / 100.0;
        let msg = if delta > 0.0 {
            format!("{clean_streak} clean replays in a row at {anchor_rate:.2}x — step up to {next:.2}x (+0.05x)")
        } else {
            format!("{clean_streak} clean replays in a row at max rate {anchor_rate:.2}x")
        };
        (next, delta, msg)
    } else if rough_streak >= 2 {
        let next = round_step(anchor_rate - 0.05);
        let delta = ((next - anchor_rate) * 100.0).round() / 100.0;
        let msg = if delta < 0.0 {
            format!("Last {rough_streak} reps were tough at {anchor_rate:.2}x — ease to {next:.2}x (−0.05x) to lock in clean hits")
        } else {
            format!("Stay relaxed at {anchor_rate:.2}x and focus on loose hands")
        };
        (next, delta, msg)
    } else {
        let cur = round_step(anchor_rate);
        let latest_is_progress = graded.last().is_some_and(|g| g.tier == "progress");
        let msg = if clean_streak == 1 {
            format!("Nice! 1 clean rep at {cur:.2}x — one more clean rep unlocks {:.2}x", round_step(cur + 0.05))
        } else if latest_is_progress {
            format!("Trending right at {cur:.2}x — hold this speed; you're closing in on Clean")
        } else {
            format!("Hold {cur:.2}x until 2 clean replays in a row")
        };
        (cur, 0.0, msg)
    };

    let positive_ratio = if auto_reps > 0 { (auto_clean + auto_progress) as f64 / auto_reps as f64 } else { 0.0 };
    let clean_ratio = if auto_reps > 0 { auto_clean as f64 / auto_reps as f64 } else { 0.0 };
    let retest_ready = auto_reps >= target_reps.max(1)
        && (clean_ratio >= 0.5 || (auto_clean >= 2 && positive_ratio >= 0.75))
        && (anchor_rate >= 0.99 || clean_streak >= 2);

    let (stage, headline, detail) = if auto_reps == 0 {
        (
            "start".to_string(),
            format!("Play your first rep at {:.2}x", recommended_rate),
            "Play the drill in Quaver to sync and grade the replay.".into(),
        )
    } else if retest_ready {
        (
            "retest_ready".to_string(),
            format!("Strong block ({auto_clean} clean, {auto_progress} improving) — ready to retest!"),
            "You're showing consistent control. Play the full source chart at 1.00x to verify transfer, or finish this drill and retest after sleep.".to_string(),
        )
    } else if rate_delta > 0.0 {
        (
            "step_up".to_string(),
            format!("Level up to {:.2}x (+0.05x)!", recommended_rate),
            format!("{rate_reason}. Take a short breather, then bump speed in Quaver."),
        )
    } else if rate_delta < 0.0 {
        (
            "step_down".to_string(),
            format!("Ease to {:.2}x (−0.05x) for clean control", recommended_rate),
            rate_reason.clone(),
        )
    } else {
        let rem = target_reps.saturating_sub(auto_reps);
        let interleave = if auto_reps >= 3 {
            " Tip: after 3+ reps on one clip, mix in a second chart or ±0.05x shift for stronger transfer."
        } else {
            ""
        };
        let latest_is_progress = graded.last().is_some_and(|g| g.tier == "progress");
        let hl = if latest_is_progress {
            format!("Good momentum at {:.2}x — keep going!", recommended_rate)
        } else if rem > 0 {
            format!("Hold {:.2}x · {rem} more {} in this block", recommended_rate, if rem == 1 { "rep" } else { "reps" })
        } else {
            format!("Hold {:.2}x — lock in 2 clean reps", recommended_rate)
        };
        ("build".to_string(), hl, format!("{rate_reason}.{interleave}"))
    };

    graded.reverse();

    DrillCoaching {
        threshold,
        threshold_label,
        unit,
        recommended_rate,
        rate_delta,
        rate_reason,
        stage,
        headline,
        detail,
        clean_streak,
        rough_streak,
        auto_reps,
        auto_clean,
        auto_progress,
        latest_metric,
        baseline_median,
        wins,
        offset_confound_ms,
        graded_reps: graded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{analyse, synth::session};
    const W: [f32; 6] = [18.0, 43.0, 76.0, 106.0, 127.0, 164.0];

    const DRILLS: [(&str, &str, &str); 11] = [
        ("bias", "bias_abs", "Absolute median timing error"),
        ("drift", "drift_abs", "Absolute start-to-end drift"),
        ("lane:3:spread", "lane:3:spread", "Lane 3 spread"),
        ("lane:3:bias", "lane:3:bias_abs", "Absolute lane 3 bias vs other lanes"),
        ("pattern:jacks:spread", "pattern:jacks:spread", "jacks spread"),
        ("pattern:jacks:miss", "pattern:jacks:miss_rate", "jacks miss rate"),
        ("density:spread", "density:spread", "Spread increase from low to high density"),
        ("stamina:spread", "stamina:spread", "Spread increase from first to final third"),
        ("ln:early_release", "ln:early_release", "Early releases"),
        ("ln:release_bias", "ln:release_bias_abs", "Absolute median release error"),
        ("ln:co_hold_same_hand", "ln:co_hold_same_hand", "Same-hand co-hold rate"),
    ];

    fn replay(events: Vec<AnalysedEvent>) -> DrillPlayInput {
        DrillPlayInput {
            play_id: 1, chart_id: 1, chart_label: "Clip".into(), played_at_ms: 1,
            rate: 1.0, accuracy: 98.0, ended_early: false, is_clip: true,
            analysis: analyse(&events, 1.0, W), events,
        }
    }

    fn co_hold_bucket(n: usize, rate: f64) -> crate::analysis::CoHoldStats {
        use crate::analysis::{CoHoldBucket, CoHoldStats};
        CoHoldStats {
            baseline_tap_dwell_ms: 50.0,
            baseline_p90_dwell_ms: 60.0,
            baseline_n: 20,
            threshold_ms: 120.0,
            co_onset_same_hand: CoHoldBucket { n, co_hold_rate: rate, ..Default::default() },
            co_onset_opp_hand: CoHoldBucket::default(),
            mid_hold_same_hand: CoHoldBucket::default(),
            mid_hold_opp_hand: CoHoldBucket::default(),
        }
    }

    fn set_drill_value(play: &mut DrillPlayInput, metric: &str, value: f64) {
        let a = &mut play.analysis;
        match metric {
            "bias_abs" => a.heads.median = -value,
            "drift_abs" => a.drift = Some(crate::analysis::Drift {
                slope_ms_per_min: 0.0, t: 0.0, start_ms: 0.0, end_ms: -value,
            }),
            "lane:3:spread" => a.lanes[2].summary.mad = value,
            "lane:3:bias_abs" => a.lanes[2].bias_vs_rest = Some(Interval {
                estimate: -value, lo: -value, hi: -value,
            }),
            "pattern:jacks:spread" => a.patterns[0].summary.mad = value,
            "pattern:jacks:miss_rate" => a.patterns[0].miss_rate = value / 100.0,
            "density:spread" => {
                a.density[0].summary.mad = 0.0;
                a.density[1].summary.mad = value;
            }
            "stamina:spread" => {
                a.thirds[0].summary.mad = 0.0;
                a.thirds.last_mut().unwrap().summary.mad = value;
            }
            "ln:early_release" => {
                a.ln_count = 10_000;
                a.early_releases = (value * 100.0).round() as usize;
            }
            "ln:release_bias_abs" => {
                a.ln_count = 10;
                a.early_releases = 0;
                a.releases.n = 10;
                a.releases.median = -value;
            }
            "ln:co_hold_same_hand" => a.co_hold = Some(co_hold_bucket(4, value / 100.0)),
            _ => panic!("Missing fixture for {metric}"),
        }
    }

    #[test]
    fn every_drill_compares_at_the_displayed_boundary() {
        let mut play = replay(session(160, 4, 1, |_, _, _| (0.0, 0.0)));
        let mut jacks = play.analysis.lanes[2].clone();
        jacks.key = "pattern:jack".into();
        jacks.spread_vs_rest = None;
        play.analysis.patterns = vec![jacks];
        // Disable the relative pass here so the absolute spread boundaries are exercised.
        play.analysis.lanes[2].spread_vs_rest = None;
        play.events.clear();
        for (_, metric, _) in DRILLS {
            let baseline = Some(17.0);
            let (threshold, _) = clean_threshold(metric, baseline);
            for (delta, clean) in [(-0.01, true), (0.0, true), (0.04, true), (0.1, false)] {
                let value = threshold + delta;
                set_drill_value(&mut play, metric, value);
                let grade = grade_drill_play(&play, metric, baseline);
                assert_eq!(grade.threshold, Some(threshold));
                assert!((grade.metric_value.unwrap() - value).abs() < 1e-8, "{metric}");
                assert_eq!(grade.clean, clean, "{metric}: {value} vs {threshold}: {}", grade.reason);
                if clean {
                    assert!(grade.reason.contains("≤"), "{metric}: {}", grade.reason);
                } else {
                    assert_eq!(grade.tier, "progress", "{metric}");
                    assert!(grade.reason.contains("0.1"), "{metric}: {}", grade.reason);
                }
            }
        }
    }

    #[test]
    fn templates_and_coaching_describe_the_same_metric_and_gates() {
        for (insight, metric, label) in DRILLS {
            let template = template_for(insight).unwrap();
            let default_coaching = coach_exercise(metric, 1.0, 5, None, &[]);
            let coaching = coach_exercise(metric, 1.0, 5, Some(17.0), &[]);
            assert_eq!(template.metric_key, metric);
            assert_eq!(template.target, default_coaching.threshold_label);
            let unit = if coaching.unit == "%" { "%" } else { " ms" };
            assert!(coaching.threshold_label.starts_with(&format!("{label} ≤ {:.1}{unit}", coaching.threshold)));
            assert!(coaching.threshold_label.contains("accuracy ≥ 65.0% and head misses ≤ 15.0%"));
        }
        assert_ne!(template_for("lane:3:spread").unwrap().title, template_for("lane:3:bias").unwrap().title);
        assert_ne!(template_for("pattern:jack:spread").unwrap().title, template_for("pattern:jack:miss").unwrap().title);
    }

    #[test]
    fn short_clip_relative_spread_passes_for_lane_and_pattern_with_no_ci() {
        for n in [40, 64, 96] {
            let mut events = session(n, 4, 1, |_, _, _| (0.0, 0.0));
            for (i, ev) in events.iter_mut().enumerate() {
                let spread = if ev.e.lane == 3 {
                    ev.tags |= tag::JACK;
                    20.0
                } else {
                    18.0
                };
                ev.e.hit_error_ms = Some(if (i / 4) % 2 == 0 { spread / 1.4826 } else { -spread / 1.4826 });
            }
            let mut play = replay(events);
            for (metric, group) in [("lane:3:spread", "lane:3"), ("pattern:jacks:spread", "pattern:jack")] {
                let g = group_stats(&play.analysis, group).unwrap();
                assert_eq!(g.n_hits, n / 4);
                assert!(g.spread_vs_rest.is_none());
                assert!(g.summary.mad > clean_threshold(metric, None).0);
                let grade = grade_drill_play(&play, metric, None);
                assert!(grade.clean && grade.reason.contains("Spread vs rest"), "{metric}: {}", grade.reason);
                let no_rest = DrillPlayInput { events: Vec::new(), ..play.clone() };
                assert!(!grade_drill_play(&no_rest, metric, None).clean);
            }
            play.analysis.lanes[2].miss_rate = 0.09;
            play.analysis.patterns.iter_mut().find(|g| g.key == "pattern:jack").unwrap().miss_rate = 0.09;
            for metric in ["lane:3:spread", "pattern:jack:spread"] {
                let grade = grade_drill_play(&play, metric, None);
                let goal = clean_threshold(metric, None).1;
                assert_eq!(grade.tier, "building");
                assert!(grade.reason.contains("group misses 9.0% > 8.0%"));
                assert!(goal.contains("Group misses ≤ 8.0%"));
            }
        }
    }

    #[test]
    fn short_lane_bias_excludes_the_target_lane() {
        let mut events = session(20, 2, 1, |_, _, _| (0.0, 0.0));
        for ev in &mut events {
            if ev.e.lane == 2 {
                ev.e.lane = 3;
                ev.e.hit_error_ms = Some(10.0);
            }
        }
        let play = replay(events);
        assert_eq!(play.analysis.heads.median, 5.0);
        assert!(group_stats(&play.analysis, "lane:3").unwrap().bias_vs_rest.is_none());
        assert_eq!(drill_metric_value(&play, "lane:3:bias_abs"), Some((10.0, 10)));
    }

    #[test]
    fn density_drill_measures_short_bins_and_requires_a_comparison() {
        let mut events = session(24, 4, 1, |_, _, _| (0.0, 0.0));
        for (i, ev) in events.iter_mut().enumerate() {
            let spread = if i < 12 { 4.0 } else { 8.0 };
            ev.e.hit_error_ms = Some(if i % 2 == 0 { spread / 1.4826 } else { -spread / 1.4826 });
        }
        let mut play = replay(events);
        assert!(metric_value(&play.analysis, "density:spread").is_none());
        assert_eq!(drill_metric_value(&play, "density:spread"), Some((4.0, 12)));
        assert!(grade_drill_play(&play, "density:spread", None).clean);
        play.analysis.density.pop();
        let grade = grade_drill_play(&play, "density:spread", None);
        assert!(!grade.clean);
        assert_eq!(grade.metric_value, None);
        assert!(grade.reason.contains("two density bins"));
    }

    #[test]
    fn co_hold_rounding_and_practice_accept_four_onsets() {
        let mut play = replay(Vec::new());
        play.analysis.co_hold = Some(co_hold_bucket(4, 0.2004));
        assert!(metric_value(&play.analysis, "ln:co_hold_same_hand").is_none());
        let (value, n) = drill_metric_value(&play, "ln:co_hold_same_hand").unwrap();
        assert_eq!(n, 4);
        let grade = grade_drill_play(&play, "ln:co_hold_same_hand", Some(30.75));
        assert!(grade.clean, "{}", grade.reason);
        assert!(grade.reason.contains("20.0 % ≤ 20.0 %"));
        let point = MetricPoint { play_id: 1, chart_id: 1, played_at_ms: 1, value, n };
        let evaluation = evaluate_exercise_full("ln:co_hold_same_hand", &[], &[point], 0, None, false, &[1], Some(2));
        assert_eq!(evaluation.practice.n_plays, 1);
        assert_eq!(evaluation.practice.median, Some(value));
        assert_eq!(evaluation.transfer.n_plays, 0);
    }

    #[test]
    fn a_good_metric_cannot_override_completion_accuracy_or_release_gates() {
        let mut play = replay(Vec::new());
        set_drill_value(&mut play, "ln:release_bias_abs", 5.0);
        play.analysis.ln_count = 10;
        play.analysis.early_releases = 1;
        assert!(grade_drill_play(&play, "ln:release_bias_abs", None).clean);
        play.analysis.early_releases = 2;
        let grade = grade_drill_play(&play, "ln:release_bias_abs", None);
        assert!(grade.reason.contains("early releases 20.0% > 10.0%"));
        assert!(!grade.clean);
        play.accuracy = 64.9;
        let grade = grade_drill_play(&play, "ln:release_bias_abs", None);
        assert!(grade.reason.contains("Accuracy 64.9% < 65.0%"));
        assert!(!grade.clean);
        let mut high_miss_play = replay(session(40, 4, 1, |_, _, _| (0.0, 0.0)));
        high_miss_play.analysis.lanes[0].n_miss = 7;
        assert!(grade_drill_play(&high_miss_play, "bias_abs", None).reason.contains("Head misses 17.5% > 15.0%"));
        play.ended_early = true;
        let grade = grade_drill_play(&play, "ln:release_bias_abs", None);
        assert!(grade.reason.starts_with("Ended early"));
        assert!(!grade.clean);
    }

    fn rec(id: i64, t: i64, lane3_sd: f64) -> PlayRecord {
        let a = analyse(&session(1200, 4, id as u64, |_, l, _| (0.0, if l == 3 { lane3_sd } else { 10.0 })), 1.0, W);
        PlayRecord { play_id: id, chart_id: id % 3, chart_label: format!("chart {}", id % 3), played_at_ms: t, rate: 1.0, analysis: a }
    }

    #[test]
    fn recurring_weakness_is_verified_and_maps_to_exercise() {
        let plays: Vec<PlayRecord> = (0..6).map(|i| rec(i, i * DAY, 30.0)).collect();
        let w = detect_weaknesses(&plays, 20);
        let lane = w.iter().find(|w| w.key == "lane:3:spread").expect("lane 3 weakness");
        assert_eq!(lane.status, WeaknessStatus::Verified);
        let t = lane.template.as_ref().unwrap();
        assert_eq!(t.focus, Focus::Lane(3));
        assert_eq!(t.metric_key, "lane:3:spread");
        // One-off is not a weakness
        let mut plays: Vec<PlayRecord> = (0..6).map(|i| rec(i + 10, i * DAY, 10.0)).collect();
        plays.push(rec(99, 7 * DAY, 30.0));
        assert!(detect_weaknesses(&plays, 20).iter().all(|w| w.key != "lane:3:spread"));
    }

    #[test]
    fn section_finder_targets_the_focus() {
        let a = rec(1, 0, 30.0);
        let _ = a;
        let ev = session(400, 4, 3, |i, l, _| (0.0, if l == 2 && i > 200 { 40.0 } else { 8.0 }));
        let s = find_section(&ev, Focus::Lane(2), 1.0, 120.0, 10_000.0).unwrap();
        assert!(s.start_ms > 200 * 150 - 10_000, "section should sit in the troubled half: {s:?}");
        assert!(s.lead_in_ms <= s.start_ms - 2000);
        assert!(find_section(&ev[..20], Focus::Lane(2), 1.0, 120.0, 10_000.0).is_none());
    }

    fn pt(id: i64, chart: i64, day: i64, v: f64) -> MetricPoint {
        MetricPoint { play_id: id, chart_id: chart, played_at_ms: day * DAY, value: v, n: 100 }
    }

    #[test]
    fn evaluation_keeps_phases_separate() {
        let mut pts = Vec::new();
        for i in 0..8 { pts.push(pt(i, 10 + i % 4, i, 30.0 + (i % 3) as f64)); } // baseline days 0-7
        for i in 0..6 { pts.push(pt(100 + i, 1, 10 + i, 22.0 + (i % 2) as f64)); } // practice chart 1, days 10-15
        for i in 0..5 { pts.push(pt(200 + i, 2, 17 + i, 24.0 + (i % 2) as f64)); } // retest on source 2, days 17-21
        for i in 0..5 { pts.push(pt(300 + i, 2, 30 + i, 26.0 + (i % 2) as f64)); } // retention days 30+
        for i in 0..6 { pts.push(pt(400 + i, 50 + i, 12 + i, 30.0 + (i % 3) as f64)); } // transfer: no change
        let e = evaluate_exercise("lane:3:spread", &pts, 9 * DAY, Some(16 * DAY), Some(1), Some(2));
        assert_eq!(e.baseline.n_plays, 8);
        assert_eq!(e.practice.n_plays, 6);
        assert_eq!(e.retest.n_plays, 5);
        assert_eq!(e.retention.n_plays, 5);
        assert_eq!(e.transfer.n_plays, 6);
        assert!(e.practice.verdict.starts_with("Improved"));
        assert!(e.retest.verdict.starts_with("Improved"));
        assert!(e.transfer.verdict.starts_with("No clear change"), "{}", e.transfer.verdict);
        // Baseline must only use plays before the exercise started.
        assert!(e.baseline.median.unwrap() >= 30.0);
        // Without completion there is no retention phase.
        let e2 = evaluate_exercise("x", &pts, 9 * DAY, None, Some(1), Some(2));
        assert_eq!(e2.retention.n_plays, 0);
    }

    #[test]
    fn drill_clips_stay_in_practice_and_abandoned_closes_practice_without_retest() {
        let mut pts = Vec::new();
        for i in 0..6 { pts.push(pt(i, 2, i, 30.0)); } // baseline on source chart 2
        for i in 0..6 { pts.push(pt(200 + i, 50 + i, 12 + i, 29.0)); } // unrelated transfer charts
        let clip_pts: Vec<MetricPoint> = (0..6).map(|i| pt(100 + i, 999, 10 + i, 18.0)).collect(); // drill clip chart 999
        let ev = evaluate_exercise_full("lane:1:spread", &pts, &clip_pts, 9 * DAY, Some(16 * DAY), false, &[999, 2], Some(2));
        assert_eq!(ev.practice.n_plays, 6, "drill clip plays must count in Practice");
        assert_eq!(ev.transfer.n_plays, 6, "drill clip plays must NOT leak into Transfer");
        assert_eq!(ev.retest.n_plays, 0, "abandoned exercise must not evaluate Retest");
        assert_eq!(ev.retention.n_plays, 0, "abandoned exercise must not evaluate Retention");
    }

    #[test]
    fn dynamic_rep_grader_and_adaptive_coach_adjust_rate_from_replays() {
        let make_play = |id: i64, t: i64, rate: f64, lane3_sd: f64, acc: f64, ended_early: bool| DrillPlayInput {
            play_id: id,
            chart_id: 99,
            chart_label: "Drill [Clip]".into(),
            played_at_ms: t,
            rate,
            accuracy: acc,
            ended_early,
            is_clip: true,
            events: Vec::new(),
            analysis: analyse(&session(400, 4, id as u64, |_, l, _| (0.0, if l == 3 { lane3_sd } else { 8.0 })), rate, W),
        };

        // Baseline lane 3 spread = 24 ms -> clean threshold = 24 * 0.85 = 20.4 ms
        // 0 plays -> start stage
        let c0 = coach_exercise("lane:3:spread", 0.90, 5, Some(24.0), &[]);
        assert_eq!(c0.stage, "start");
        assert!((c0.recommended_rate - 0.90).abs() < 1e-6);

        // 2 clean replays at 0.90x -> step up to 0.95x
        let p1 = make_play(1, 1000, 0.90, 9.0, 97.5, false);
        let p2 = make_play(2, 2000, 0.90, 8.5, 98.1, false);
        let c2 = coach_exercise("lane:3:spread", 0.90, 5, Some(24.0), &[p1.clone(), p2.clone()]);
        assert_eq!(c2.auto_reps, 2);
        assert_eq!(c2.auto_clean, 2);
        assert_eq!(c2.stage, "step_up");
        assert!((c2.recommended_rate - 0.95).abs() < 1e-6);

        // 2 rough/building replays at 0.95x (one failed early, one noisy spread) -> step back down to 0.90x
        let p3 = make_play(3, 3000, 0.95, 35.0, 91.0, false);
        let p4 = make_play(4, 4000, 0.95, 9.0, 96.0, true); // failed early MUST be building!
        let c4 = coach_exercise("lane:3:spread", 0.90, 5, Some(24.0), &[p1.clone(), p2.clone(), p3, p4]);
        assert_eq!(c4.auto_clean, 2);
        assert_eq!(c4.rough_streak, 2);
        assert_eq!(c4.stage, "step_down");
        assert!((c4.recommended_rate - 0.90).abs() < 1e-6);
        assert!(!c4.graded_reps[0].clean && c4.graded_reps[0].tier == "building");

        // Progress rep (e.g. improving over previous rep or beating baseline while accuracy is 81% due to global offset)
        // must grade as "progress" (NOT harsh mashing), reset rough_streak, celebrate wins, and detect offset confound!
        let make_offset_play = |id: i64, t: i64, lane3_sd: f64, acc: f64| DrillPlayInput {
            play_id: id,
            chart_id: 99,
            chart_label: "Drill [Clip]".into(),
            played_at_ms: t,
            rate: 0.90,
            accuracy: acc,
            ended_early: false,
            is_clip: true,
            events: Vec::new(),
            analysis: analyse(&session(400, 4, id as u64, |_, l, _| (-35.0, if l == 3 { lane3_sd } else { 8.0 })), 0.90, W),
        };
        let o1 = make_offset_play(20, 1000, 32.0, 77.5);
        let o2 = make_offset_play(21, 2000, 23.0, 82.0); // > 20.4 target, but much tighter than o1 & +4.5% acc!
        let co = coach_exercise("lane:3:spread", 0.90, 5, Some(24.0), &[o1, o2]);
        assert_eq!(co.graded_reps[0].tier, "progress", "improving rep with 82% acc must grade progress, not rough");
        assert_eq!(co.rough_streak, 0, "progress rep must reset rough_streak");
        assert!(co.offset_confound_ms.is_some_and(|m| m <= -25.0), "must surface global offset confound");
        assert!(co.wins.iter().any(|w| w.contains("Accuracy climbed")), "must celebrate real accuracy gain: {:?}", co.wins);

        // 5 reps hitting target at 1.00x with strong clean ratio -> retest_ready
        let clean_block: Vec<DrillPlayInput> = (0..5)
            .map(|i| make_play(10 + i, (i + 1) * 1000, 1.00, 8.0, 98.0, false))
            .collect();
        let c_done = coach_exercise("lane:3:spread", 0.90, 5, Some(24.0), &clean_block);
        assert_eq!(c_done.stage, "retest_ready");
        assert_eq!(c_done.auto_clean, 5);

        // Warm-up guard: opening cold-hand building rep after a 60 min break must NOT trigger step_down!
        let w1 = make_play(30, 1000, 0.95, 38.0, 90.0, false); // cold-hand first rep -> is_warmup = true
        let w2 = make_play(31, 2000, 0.95, 36.0, 90.0, false); // only 1 non-warmup building rep -> hold, NOT step_down!
        let cw = coach_exercise("lane:3:spread", 0.95, 5, Some(24.0), &[w1, w2]);
        assert!(cw.graded_reps.last().unwrap().is_warmup, "first cold-hand building rep must be tagged warm-up");
        assert_eq!(cw.rough_streak, 1, "warm-up rep must not count toward step-down rough streak");
        assert_ne!(cw.stage, "step_down");
    }
}
