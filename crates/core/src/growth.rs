//! Readable "then vs now" view of improvement: early plays against recent plays, the same chart
//! across attempts, play sessions over time and milestones. Every comparison states whether the
//! evidence is clear or could be noise.

use crate::stats::{self, Interval};
use serde::{Deserialize, Serialize};

/// One validated play, reduced to what growth needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrowthPlay {
    pub play_id: i64,
    pub chart_id: i64,
    pub chart_label: String,
    pub played_at_ms: i64,
    /// The game's recorded accuracy (%), over the notes played.
    pub accuracy: f64,
    /// Finished the chart (not failed or quit).
    pub completed: bool,
    pub grade: String,
    /// Robust spread of note-head errors (ms). NaN if unknown.
    pub spread: f64,
    /// Median note-head error (ms, negative = early). NaN if unknown.
    pub bias: f64,
    /// Game difficulty rating at the played rate, if known.
    pub difficulty: Option<f64>,
    pub rate: f64,
    pub background_path: Option<String>,
    /// Marvelous share of judged notes (0..100).
    #[serde(default)]
    pub marv_pct: Option<f64>,
    /// Total judgements recorded (useful to measure survival progress on failed runs).
    #[serde(default)]
    pub notes_judged: usize,
    /// Per-play Quaver scroll speed (e.g. `293` = 29.3).
    #[serde(default)]
    pub scroll_speed: Option<i64>,
    /// Global audio offset active for this play.
    #[serde(default)]
    pub game_offset_ms: Option<i64>,
    /// Jack miss rate (0..1) if >= 15 jacks occurred.
    #[serde(default)]
    pub jack_miss_rate: Option<f64>,
    #[serde(default)]
    pub jack_events: usize,
    /// Early LN release rate (0..1) if >= 15 LNs occurred.
    #[serde(default)]
    pub early_release_rate: Option<f64>,
    /// Detected replay frame quantization step (ms).
    #[serde(default)]
    pub frame_quant_ms: Option<f64>,
    /// Quaver FPS limit active when this play was recorded (`0` = Unlimited, `None` = unknown / VSync).
    #[serde(default)]
    pub fps_limit: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Better,
    Worse,
    Unclear,
    NotEnough,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comparison {
    pub key: String,
    pub label: String,
    pub unit: String,
    /// "higher", "lower" or "closer_to_zero".
    pub better_when: String,
    pub then: Option<f64>,
    pub now: Option<f64>,
    pub then_n: usize,
    pub now_n: usize,
    /// now − then, 95% bootstrap interval.
    pub diff: Option<Interval>,
    pub verdict: Verdict,
    pub sentence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attempt {
    pub play_id: i64,
    pub played_at_ms: i64,
    pub accuracy: f64,
    pub completed: bool,
    pub spread: f64,
    pub bias: f64,
    pub marv_pct: Option<f64>,
    pub scroll_speed: Option<i64>,
    pub notes_judged: usize,
    pub jack_miss_rate: Option<f64>,
    pub jack_events: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartProgress {
    pub chart_id: i64,
    pub label: String,
    pub rate: f64,
    pub background_path: Option<String>,
    pub attempts: Vec<Attempt>,
    pub first: f64,
    pub latest: f64,
    pub best: f64,
    /// latest − first accuracy (points).
    pub change: f64,
    pub bias_first: Option<f64>,
    pub bias_latest: Option<f64>,
    pub spread_first: Option<f64>,
    pub spread_latest: Option<f64>,
    pub marv_first: Option<f64>,
    pub marv_latest: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SittingRun {
    pub play_id: i64,
    pub chart_id: i64,
    pub chart_label: String,
    pub short_label: String,
    pub played_at_ms: i64,
    pub accuracy: f64,
    pub marv_pct: Option<f64>,
    pub bias: Option<f64>,
    pub spread: Option<f64>,
    pub scroll_speed: Option<i64>,
    pub game_offset_ms: Option<i64>,
    pub completed: bool,
    pub is_pb: bool,
    pub notes_judged: usize,
    pub jack_miss_rate: Option<f64>,
    pub jack_events: usize,
    pub frame_quant_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingDivider {
    pub before_index: usize,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbRow {
    pub label: String,
    pub before: String,
    pub after: String,
    pub improved: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbCard {
    pub eyebrow: String,
    pub title: String,
    pub play_id_after: i64,
    pub rows: Vec<AbRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestSitting {
    pub start_ms: i64,
    pub end_ms: i64,
    pub headline: String,
    pub subheadline: String,
    pub runs: Vec<SittingRun>,
    pub dividers: Vec<SettingDivider>,
    pub ab_cards: Vec<AbCard>,
    pub skill_wins: Vec<AbRow>,
    pub fps_warning: Option<String>,
    /// `"fps_cap"` when a low FPS cap explains the replay grid; `"audio_clock"` when FPS is already
    /// high (`Unlimited` or >= 500) and Quaver's BASS audio clock (`SmoothAudioTimingGameplay = False`)
    /// is stepping timestamps instead.
    #[serde(default)]
    pub timing_warning_kind: Option<String>,
    /// Calm, non-medical break nudge surfaced only when a sitting runs long (>= 55 min) or
    /// timing clearly loosens across the last 3 runs.
    #[serde(default)]
    pub fatigue_nudge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub start_ms: i64,
    pub end_ms: i64,
    pub plays: usize,
    pub completed: usize,
    pub accuracy_median: f64,
    pub accuracy_q25: f64,
    pub accuracy_q75: f64,
    pub spread_median: f64,
    pub bias_median: f64,
    pub difficulty_mean: Option<f64>,
    pub best_play_id: i64,
    pub best_label: String,
    pub best_accuracy: f64,
    /// Days since the previous session ended (None for the first).
    pub gap_days: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Milestone {
    pub played_at_ms: i64,
    pub play_id: i64,
    /// "chart_best" | "first_clear" | "grade"
    pub kind: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Growth {
    pub total_plays: usize,
    pub window: usize,
    pub then_range: Option<(i64, i64)>,
    pub now_range: Option<(i64, i64)>,
    pub comparisons: Vec<Comparison>,
    /// Context, not judged: what you were playing then vs now.
    pub difficulty_then: Option<f64>,
    pub difficulty_now: Option<f64>,
    pub charts: Vec<ChartProgress>,
    pub charts_improved: usize,
    pub charts_median_change: Option<f64>,
    pub sessions: Vec<Session>,
    pub milestones: Vec<Milestone>,
    pub latest_sitting: Option<LatestSitting>,
}

/// A new session starts after this much idle time.
const SESSION_GAP_MS: i64 = 90 * 60 * 1000;
const DAY_MS: f64 = 86_400_000.0;

fn finite(v: impl Iterator<Item = f64>) -> Vec<f64> {
    v.filter(|x| x.is_finite()).collect()
}

fn opt_median(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| stats::median(v))
}

fn compare(key: &str, label: &str, unit: &str, better_when: &str, then: &[f64], now: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Comparison {
    let t = (!then.is_empty()).then(|| stat(then));
    let n = (!now.is_empty()).then(|| stat(now));
    // For "closer_to_zero" (timing bias), bootstrap |stat(now)| - |stat(then)| so a sign flip
    // from -15 ms early to +14 ms late is never falsely judged a clear improvement.
    let diff = if better_when == "closer_to_zero" {
        stats::bootstrap_abs_diff(now, then, stat, seed)
    } else {
        stats::bootstrap_diff(now, then, stat, seed)
    };
    let small_n = then.len().min(now.len()) < 15;
    let perm_ok = if small_n {
        let p = if better_when == "closer_to_zero" {
            stats::permutation_p_abs_diff(now, then, stat, seed + 500)
        } else {
            stats::permutation_p_diff(now, then, stat, seed + 500)
        };
        p.is_some_and(|pv| pv < 0.05)
    } else {
        true
    };
    let verdict = match (diff, t, n) {
        (None, ..) | (_, None, _) | (_, _, None) => Verdict::NotEnough,
        (Some(d), Some(t), Some(n)) => {
            let clear = (d.lo > 0.0 || d.hi < 0.0) && perm_ok;
            let improved = match better_when {
                "higher" => n > t,
                "lower" => n < t,
                _ => n.abs() < t.abs(),
            };
            if !clear {
                Verdict::Unclear
            } else if improved {
                Verdict::Better
            } else {
                Verdict::Worse
            }
        }
    };
    let sentence = sentence_for(key, verdict, t, n);
    Comparison { key: key.into(), label: label.into(), unit: unit.into(), better_when: better_when.into(), then: t, now: n, then_n: then.len(), now_n: now.len(), diff, verdict, sentence }
}

fn sentence_for(key: &str, v: Verdict, then: Option<f64>, now: Option<f64>) -> String {
    let (Some(t), Some(n)) = (then, now) else {
        return "Not enough plays to compare yet (needs at least 5 on each side).".into();
    };
    let change = match key {
        "accuracy" => format!("{:+.1} accuracy points", n - t),
        "completed" => format!("{:.0}% → {:.0}% of plays finished", t, n),
        "spread" if t > 0.0 => {
            let pct = (t - n) / t * 100.0;
            if pct >= 0.0 { format!("{pct:.0}% tighter timing") } else { format!("{:.0}% looser timing", -pct) }
        }
        "bias" => {
            let side = |x: f64| if x < 0.0 { "early" } else { "late" };
            format!("from {:.0} ms {} to {:.0} ms {}", t.abs(), side(t), n.abs(), side(n))
        }
        _ => format!("{t:.1} → {n:.1}"),
    };
    match v {
        Verdict::Better => format!("Clear improvement: {change}."),
        Verdict::Worse => format!("Clearly worse: {change}."),
        Verdict::Unclear => format!("{change}, but this could still be normal variation."),
        Verdict::NotEnough => "Not enough plays to compare yet.".into(),
    }
}

fn grade_rank(g: &str) -> u8 {
    match g {
        "X" => 7,
        "SS" => 6,
        "S" => 5,
        "A" => 4,
        "B" => 3,
        "C" => 2,
        "D" => 1,
        _ => 0,
    }
}

pub fn build_growth(plays: &[GrowthPlay], window: usize) -> Growth {
    let mut ps: Vec<&GrowthPlay> = plays.iter().collect();
    ps.sort_by_key(|p| p.played_at_ms);
    let n = ps.len();
    let w = window.max(1).min(n / 2);
    let (then, now): (&[&GrowthPlay], &[&GrowthPlay]) = if w >= 1 { (&ps[..w], &ps[n - w..]) } else { (&[], &[]) };
    let range = |s: &[&GrowthPlay]| s.first().zip(s.last()).map(|(a, b)| (a.played_at_ms, b.played_at_ms));

    let acc = |s: &[&GrowthPlay]| finite(s.iter().map(|p| p.accuracy));
    let spread = |s: &[&GrowthPlay]| finite(s.iter().map(|p| p.spread));
    let bias = |s: &[&GrowthPlay]| finite(s.iter().map(|p| p.bias));
    let done = |s: &[&GrowthPlay]| s.iter().map(|p| if p.completed { 100.0 } else { 0.0 }).collect::<Vec<_>>();
    let diff = |s: &[&GrowthPlay]| s.iter().filter_map(|p| p.difficulty).collect::<Vec<_>>();

    let comparisons = vec![
        compare("accuracy", "Accuracy", "%", "higher", &acc(then), &acc(now), stats::median, 101),
        compare("spread", "Timing spread", "ms", "lower", &spread(then), &spread(now), stats::median, 102),
        compare("bias", "Early / late", "ms", "closer_to_zero", &bias(then), &bias(now), stats::median, 103),
        compare("completed", "Plays finished", "%", "higher", &done(then), &done(now), stats::mean, 104),
    ];

    // Same chart (and rate) across attempts.
    let mut by_chart: Vec<((i64, i64), Vec<&GrowthPlay>)> = Vec::new();
    for p in &ps {
        let k = (p.chart_id, (p.rate * 100.0).round() as i64);
        match by_chart.iter_mut().find(|(kk, _)| *kk == k) {
            Some((_, v)) => v.push(p),
            None => by_chart.push((k, vec![p])),
        }
    }
    let mut charts: Vec<ChartProgress> = by_chart
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .map(|(_, v)| {
            let first = v[0].accuracy;
            let latest = v[v.len() - 1].accuracy;
            let best = v.iter().map(|p| p.accuracy).fold(f64::MIN, f64::max);
            let label = if (v[0].rate - 1.0).abs() > 1e-6 { format!("{} {:.2}x", v[0].chart_label, v[0].rate) } else { v[0].chart_label.clone() };
            ChartProgress {
                chart_id: v[0].chart_id,
                label,
                rate: v[0].rate,
                background_path: v[0].background_path.clone(),
                attempts: v
                    .iter()
                    .map(|p| Attempt {
                        play_id: p.play_id,
                        played_at_ms: p.played_at_ms,
                        accuracy: p.accuracy,
                        completed: p.completed,
                        spread: p.spread,
                        bias: p.bias,
                        marv_pct: p.marv_pct,
                        scroll_speed: p.scroll_speed,
                        notes_judged: p.notes_judged,
                        jack_miss_rate: p.jack_miss_rate,
                        jack_events: p.jack_events,
                    })
                    .collect(),
                first,
                latest,
                best,
                change: latest - first,
                bias_first: v[0].bias.is_finite().then_some(v[0].bias),
                bias_latest: v[v.len() - 1].bias.is_finite().then_some(v[v.len() - 1].bias),
                spread_first: v[0].spread.is_finite().then_some(v[0].spread),
                spread_latest: v[v.len() - 1].spread.is_finite().then_some(v[v.len() - 1].spread),
                marv_first: v[0].marv_pct,
                marv_latest: v[v.len() - 1].marv_pct,
            }
        })
        .collect();
    charts.sort_by(|a, b| b.change.total_cmp(&a.change));
    let changes: Vec<f64> = charts.iter().map(|c| c.change).collect();
    let charts_improved = charts.iter().filter(|c| c.change > 0.0).count();

    // Sessions: consecutive plays with no long break.
    let mut sessions: Vec<Session> = Vec::new();
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && ps[j].played_at_ms - ps[j - 1].played_at_ms <= SESSION_GAP_MS {
            j += 1;
        }
        let s = &ps[i..j];
        let a = stats::sorted(&acc(s));
        let best = s.iter().max_by(|x, y| (x.completed, x.accuracy).partial_cmp(&(y.completed, y.accuracy)).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
        let d = diff(s);
        sessions.push(Session {
            start_ms: s[0].played_at_ms,
            end_ms: s[s.len() - 1].played_at_ms,
            plays: s.len(),
            completed: s.iter().filter(|p| p.completed).count(),
            accuracy_median: stats::quantile_sorted(&a, 0.5),
            accuracy_q25: stats::quantile_sorted(&a, 0.25),
            accuracy_q75: stats::quantile_sorted(&a, 0.75),
            spread_median: opt_median(&spread(s)).unwrap_or(f64::NAN),
            bias_median: opt_median(&bias(s)).unwrap_or(f64::NAN),
            difficulty_mean: (!d.is_empty()).then(|| stats::mean(&d)),
            best_play_id: best.play_id,
            best_label: best.chart_label.clone(),
            best_accuracy: best.accuracy,
            gap_days: sessions.last().map(|prev| (s[0].played_at_ms - prev.end_ms) as f64 / DAY_MS),
        });
        i = j;
    }

    // Milestones, oldest first, then reversed.
    let mut milestones = Vec::new();
    let mut chart_best: Vec<(i64, f64)> = Vec::new();
    let mut tries: Vec<(i64, usize, bool)> = Vec::new(); // chart, attempts, cleared
    let mut best_grade = 0u8;
    for p in &ps {
        let t = match tries.iter_mut().find(|t| t.0 == p.chart_id) {
            Some(t) => t,
            None => {
                tries.push((p.chart_id, 0, false));
                tries.last_mut().unwrap()
            }
        };
        t.1 += 1;
        if p.completed && !t.2 {
            t.2 = true;
            if t.1 > 1 {
                milestones.push(Milestone { played_at_ms: p.played_at_ms, play_id: p.play_id, kind: "first_clear".into(), title: format!("First clear of {}", p.chart_label), detail: format!("Finished it on attempt {} with {:.2}%.", t.1, p.accuracy) });
            }
        }
        if p.completed {
            match chart_best.iter_mut().find(|b| b.0 == p.chart_id) {
                Some(b) if p.accuracy > b.1 + 0.01 => {
                    milestones.push(Milestone { played_at_ms: p.played_at_ms, play_id: p.play_id, kind: "chart_best".into(), title: format!("New best on {}", p.chart_label), detail: format!("{:.2}%, up {:.1} points on your previous best.", p.accuracy, p.accuracy - b.1) });
                    b.1 = p.accuracy;
                }
                Some(_) => {}
                None => chart_best.push((p.chart_id, p.accuracy)),
            }
            let r = grade_rank(&p.grade);
            if r >= grade_rank("A") && r > best_grade {
                milestones.push(Milestone { played_at_ms: p.played_at_ms, play_id: p.play_id, kind: "grade".into(), title: format!("First {} grade", p.grade), detail: format!("{} with {:.2}%.", p.chart_label, p.accuracy) });
            }
            best_grade = best_grade.max(r);
        }
    }
    milestones.reverse();
    milestones.truncate(20);

    let latest_sitting = build_latest_sitting(&ps);

    Growth {
        total_plays: n,
        window: w,
        then_range: range(then),
        now_range: range(now),
        difficulty_then: opt_median(&diff(then)),
        difficulty_now: opt_median(&diff(now)),
        comparisons,
        charts_improved,
        charts_median_change: opt_median(&changes),
        charts,
        sessions,
        milestones,
        latest_sitting,
    }
}

fn short_chart_label(full: &str) -> String {
    let title = full.split(" [").next().unwrap_or(full).trim();
    let diff = full.split(" [").nth(1).and_then(|s| s.strip_suffix(']')).unwrap_or("");
    let short_title: String = if title.chars().count() > 14 {
        let mut s: String = title.chars().take(13).collect();
        s.push('…');
        s
    } else {
        title.to_string()
    };
    let short_diff = if diff.to_ascii_lowercase().contains("hard") {
        " Hard"
    } else if diff.to_ascii_lowercase().contains("norm") {
        " Norm"
    } else if diff.to_ascii_lowercase().contains("adv") {
        " Adv"
    } else {
        ""
    };
    format!("{short_title}{short_diff}")
}

fn fmt_spd(spd: i64) -> String {
    format!("{:.1}", spd as f64 / 10.0)
}

fn fmt_signed_ms(v: f64) -> String {
    if v.abs() < 0.05 {
        "0.0 ms".into()
    } else if v > 0.0 {
        format!("+{v:.1} ms")
    } else {
        format!("-{:.1} ms", v.abs())
    }
}

fn build_latest_sitting(ps: &[&GrowthPlay]) -> Option<LatestSitting> {
    if ps.is_empty() {
        return None;
    }
    let n = ps.len();
    let mut start = n - 1;
    while start > 0 && ps[start].played_at_ms - ps[start - 1].played_at_ms <= SESSION_GAP_MS {
        start -= 1;
    }
    // Keep at most the latest 12 runs in the sitting so the bar chart always breathes cleanly.
    if n - start > 12 {
        start = n - 12;
    }
    let sitting = &ps[start..n];
    let prior = &ps[..start];

    // Historical best accuracy per chart before this sitting (for PB flags).
    let mut prior_best: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
    let mut prior_last: std::collections::HashMap<i64, &GrowthPlay> = std::collections::HashMap::new();
    for p in prior {
        prior_last.insert(p.chart_id, *p);
        if p.completed {
            prior_best
                .entry(p.chart_id)
                .and_modify(|b| *b = b.max(p.accuracy))
                .or_insert(p.accuracy);
        }
    }

    let mut running_best = prior_best.clone();
    let mut runs = Vec::with_capacity(sitting.len());
    let mut dividers: Vec<SettingDivider> = Vec::new();
    let mut pb_count = 0usize;

    for (idx, p) in sitting.iter().enumerate() {
        let is_pb = p.completed
            && running_best.get(&p.chart_id).is_some_and(|&prev| p.accuracy > prev + 0.05);
        if is_pb {
            pb_count += 1;
            running_best.insert(p.chart_id, p.accuracy);
        } else if p.completed {
            running_best.entry(p.chart_id).or_insert(p.accuracy);
        }

        if idx > 0 {
            let prev = sitting[idx - 1];
            let spd_jump = match (prev.scroll_speed, p.scroll_speed) {
                (Some(a), Some(b)) if (b - a).abs() >= 18 => Some((a, b)),
                _ => None,
            };
            let off_jump = match (prev.game_offset_ms, p.game_offset_ms) {
                (Some(a), Some(b)) if (b - a).abs() >= 4 => Some((a, b)),
                _ => None,
            };
            if let Some((_, b)) = spd_jump {
                dividers.push(SettingDivider {
                    before_index: idx,
                    label: format!("Scroll {}", fmt_spd(b)),
                });
            } else if let Some((_, b)) = off_jump {
                dividers.push(SettingDivider {
                    before_index: idx,
                    label: format!("Offset {b:+} ms"),
                });
            }
        }

        runs.push(SittingRun {
            play_id: p.play_id,
            chart_id: p.chart_id,
            chart_label: p.chart_label.clone(),
            short_label: short_chart_label(&p.chart_label),
            played_at_ms: p.played_at_ms,
            accuracy: p.accuracy,
            marv_pct: p.marv_pct,
            bias: p.bias.is_finite().then_some(p.bias),
            spread: p.spread.is_finite().then_some(p.spread),
            scroll_speed: p.scroll_speed,
            game_offset_ms: p.game_offset_ms,
            completed: p.completed,
            is_pb,
            notes_judged: p.notes_judged,
            jack_miss_rate: p.jack_miss_rate,
            jack_events: p.jack_events,
            frame_quant_ms: p.frame_quant_ms,
        });
    }

    // Detect same-chart A/B pairs inside this sitting (prioritising runs where scroll speed or offset changed).
    let mut ab_cards: Vec<AbCard> = Vec::new();
    for j in (1..sitting.len()).rev() {
        let b = sitting[j];
        if let Some(i) = (0..j).rev().find(|&k| sitting[k].chart_id == b.chart_id && (sitting[k].rate - b.rate).abs() < 1e-6) {
            let a = sitting[i];
            let dt_min = ((b.played_at_ms - a.played_at_ms) / 60_000).max(1);
            let title = match (a.scroll_speed, b.scroll_speed) {
                (Some(sa), Some(sb)) if (sb - sa).abs() >= 10 => {
                    format!("{} → {} Scroll Speed", fmt_spd(sa), fmt_spd(sb))
                }
                _ => match (a.game_offset_ms, b.game_offset_ms) {
                    (Some(oa), Some(ob)) if oa != ob => format!("{oa:+} → {ob:+} ms Offset"),
                    _ => format!("Attempt #{} → #{}", i + 1, j + 1),
                },
            };
            let mut rows = vec![AbRow {
                label: "Accuracy".into(),
                before: format!("{:.1}%", a.accuracy),
                after: format!("{:.1}%", b.accuracy),
                improved: Some(b.accuracy > a.accuracy + 0.2),
            }];
            if let (Some(ma), Some(mb)) = (a.marv_pct, b.marv_pct) {
                rows.push(AbRow {
                    label: "Marvelous %".into(),
                    before: format!("{ma:.1}%"),
                    after: format!("{mb:.1}%"),
                    improved: Some(mb > ma + 0.5),
                });
            }
            if a.bias.is_finite() && b.bias.is_finite() {
                rows.push(AbRow {
                    label: "Median Bias".into(),
                    before: fmt_signed_ms(a.bias),
                    after: fmt_signed_ms(b.bias),
                    improved: Some(b.bias.abs() + 1.5 < a.bias.abs()),
                });
            }
            if a.spread.is_finite() && b.spread.is_finite() {
                rows.push(AbRow {
                    label: "Spread (MAD)".into(),
                    before: format!("{:.1} ms", a.spread),
                    after: format!("{:.1} ms", b.spread),
                    improved: Some(b.spread + 0.5 < a.spread),
                });
            }
            ab_cards.push(AbCard {
                eyebrow: format!("{dt_min}-min A/B · {}", short_chart_label(&b.chart_label)),
                title,
                play_id_after: b.play_id,
                rows,
            });
            if ab_cards.len() >= 2 {
                break;
            }
        }
    }

    // Concrete skill wins comparing runs in this sitting against the player's previous attempt on the same chart.
    let mut skill_wins: Vec<AbRow> = Vec::new();
    for p in sitting {
        let Some(prev) = prior_last.get(&p.chart_id) else { continue };
        let short = short_chart_label(&p.chart_label);
        if p.completed && p.accuracy > prev.accuracy + 0.4 {
            skill_wins.push(AbRow {
                label: format!("{short} Acc"),
                before: format!("{:.1}%", prev.accuracy),
                after: format!("{:.1}%{}", p.accuracy, if running_best.get(&p.chart_id).is_some_and(|&b| (b - p.accuracy).abs() < 0.05) { " PB" } else { "" }),
                improved: Some(true),
            });
        }
        if let (Some(j_prev), Some(j_now)) = (prev.jack_miss_rate, p.jack_miss_rate) {
            if p.jack_events >= 30 && j_prev - j_now >= 0.025 {
                skill_wins.push(AbRow {
                    label: format!("{short} Jacks"),
                    before: format!("{:.0}% miss", j_prev * 100.0),
                    after: format!("{:.0}% miss", j_now * 100.0),
                    improved: Some(true),
                });
            }
        }
        if !prev.completed && p.notes_judged >= prev.notes_judged + 80 && prev.notes_judged >= 100 {
            let gain_pct = ((p.notes_judged as f64 - prev.notes_judged as f64) / prev.notes_judged as f64 * 100.0).round();
            skill_wins.push(AbRow {
                label: format!("{short} Survival"),
                before: format!("{} notes", prev.notes_judged),
                after: format!("{} (+{gain_pct:.0}%)", p.notes_judged),
                improved: Some(true),
            });
        }
        if prev.spread.is_finite() && p.spread.is_finite() && prev.spread - p.spread >= 1.5 {
            skill_wins.push(AbRow {
                label: format!("{short} MAD"),
                before: format!("{:.1} ms", prev.spread),
                after: format!("{:.1} ms", p.spread),
                improved: Some(true),
            });
        }
        if let (Some(er_prev), Some(er_now)) = (prev.early_release_rate, p.early_release_rate) {
            if er_prev - er_now >= 0.015 {
                skill_wins.push(AbRow {
                    label: format!("{short} Early LNs"),
                    before: format!("{:.1}%", er_prev * 100.0),
                    after: format!("{:.1}%", er_now * 100.0),
                    improved: Some(true),
                });
            }
        }
    }
    skill_wins.truncate(5);

    // Timing clock quantization check across the most recent runs of this sitting.
    let quant_pairs: Vec<(f64, Option<i64>)> = sitting
        .iter()
        .rev()
        .take(4)
        .filter_map(|p| p.frame_quant_ms.filter(|&q| q >= 4.5).map(|q| (q, p.fps_limit)))
        .collect();
    let quant_runs: Vec<f64> = quant_pairs.iter().map(|(q, _)| *q).collect();
    let (fps_warning, timing_warning_kind) = if quant_runs.len() >= 2 || (runs.len() == 1 && quant_runs.len() == 1) {
        let q = stats::median(&quant_runs);
        let high_fps = quant_pairs
            .iter()
            .any(|(_, fps)| matches!(fps, Some(0) | Some(500..)));
        if high_fps {
            (
                Some(format!(
                    "Your last {} {} snapped to a {:.1} ms clock step even at high FPS (±{:.1} ms jitter). Quaver's default SmoothAudioTimingGameplay = False reads BASS's stepped audio buffer instead of your frame clock — enable Smooth Audio/Frame Timing to timestamp hits every frame.",
                    quant_runs.len(),
                    if quant_runs.len() == 1 { "run" } else { "runs" },
                    q,
                    q / 2.0
                )),
                Some("audio_clock".into()),
            )
        } else {
            let est_fps = (1000.0 / q).round() as i64;
            (
                Some(format!(
                    "Your last {} {} snapped to a {:.1} ms input grid (~{} FPS cap), adding ±{:.1} ms of rounding jitter. Raise Quaver's CustomFpsLimit to 1000 to remove it.",
                    quant_runs.len(),
                    if quant_runs.len() == 1 { "run" } else { "runs" },
                    q,
                    est_fps,
                    q / 2.0
                )),
                Some("fps_cap".into()),
            )
        }
    } else {
        (None, None)
    };

    // Storytelling headline & subheadline.
    let (headline, subheadline) = if let Some(div) = dividers.last() {
        let before_biases: Vec<f64> = runs[..div.before_index].iter().filter_map(|r| r.bias).collect();
        let after_biases: Vec<f64> = runs[div.before_index..].iter().filter_map(|r| r.bias).collect();
        if !before_biases.is_empty() && !after_biases.is_empty() {
            let b_med = stats::median(&before_biases);
            let a_med = stats::median(&after_biases);
            let improvement = b_med.abs() - a_med.abs();
            if improvement >= 6.0 {
                (
                    format!("Switching to {} snapped timing {:.0} ms closer to 0 ms", div.label.to_lowercase(), improvement),
                    format!(
                        "Before the change: {} median across {} {}. After: {} median across {} {}.",
                        fmt_signed_ms(b_med),
                        before_biases.len(),
                        if before_biases.len() == 1 { "play" } else { "plays" },
                        fmt_signed_ms(a_med),
                        after_biases.len(),
                        if after_biases.len() == 1 { "play" } else { "plays" },
                    ),
                )
            } else {
                (
                    format!("{} plays · tested {} mid-sitting", runs.len(), div.label.to_lowercase()),
                    format!("Median timing moved from {} to {}.", fmt_signed_ms(b_med), fmt_signed_ms(a_med)),
                )
            }
        } else {
            (format!("{} plays in your latest sitting", runs.len()), String::new())
        }
    } else {
        let biases: Vec<f64> = runs.iter().filter_map(|r| r.bias).collect();
        let accs: Vec<f64> = runs.iter().map(|r| r.accuracy).collect();
        let med_acc = stats::median(&accs);
        let bias_str = if biases.is_empty() {
            String::new()
        } else {
            let bm = stats::median(&biases);
            if bm.abs() <= 8.0 {
                format!("on-beat ({})", fmt_signed_ms(bm))
            } else {
                format!("{:.0} ms {}", bm.abs(), if bm < 0.0 { "early" } else { "late" })
            }
        };
        let hl = if pb_count > 0 {
            format!("{pb_count} personal {} in {} plays · {med_acc:.1}% median", if pb_count == 1 { "best" } else { "bests" }, runs.len())
        } else {
            format!("{} {} · {med_acc:.1}% median · {bias_str}", runs.len(), if runs.len() == 1 { "play" } else { "plays" })
        };
        let spreads: Vec<f64> = runs.iter().filter_map(|r| r.spread).collect();
        let sub = if !spreads.is_empty() {
            format!("Typical spread: {:.1} ms MAD. Click any bar below to inspect that play.", stats::median(&spreads))
        } else {
            "Click any bar below to inspect that play.".into()
        };
        (hl, sub)
    };

    // Calm, non-medical sitting break nudge: only surfaced when continuous sitting exceeds 55 min
    // with >= 6 plays OR when timing spread widens >= 4.5 ms and accuracy slides >= 2.5% late in the sitting.
    let duration_min = (sitting[sitting.len() - 1].played_at_ms - sitting[0].played_at_ms) / 60_000;
    let fatigue_nudge = if runs.len() >= 6 {
        let early_runs = &runs[..runs.len() - 3];
        let late_runs = &runs[runs.len() - 3..];
        let early_sp: Vec<f64> = early_runs.iter().filter_map(|r| r.spread).collect();
        let late_sp: Vec<f64> = late_runs.iter().filter_map(|r| r.spread).collect();
        let early_acc: Vec<f64> = early_runs.iter().map(|r| r.accuracy).collect();
        let late_acc: Vec<f64> = late_runs.iter().map(|r| r.accuracy).collect();
        let loosened = !early_sp.is_empty()
            && !late_sp.is_empty()
            && stats::median(&late_sp) - stats::median(&early_sp) >= 4.5
            && stats::median(&early_acc) - stats::median(&late_acc) >= 2.5;
        if loosened {
            Some(format!(
                "Your timing loosened over the last 3 runs ({:.1} → {:.1} ms spread). Good moment for a quick break to rest your hands.",
                stats::median(&early_sp),
                stats::median(&late_sp)
            ))
        } else if duration_min >= 55 {
            Some(format!(
                "You’ve been playing for {duration_min} min in this sitting — a short break to shake out your hands usually keeps accuracy sharp."
            ))
        } else {
            None
        }
    } else {
        None
    };

    Some(LatestSitting {
        start_ms: sitting[0].played_at_ms,
        end_ms: sitting[sitting.len() - 1].played_at_ms,
        headline,
        subheadline,
        runs,
        dividers,
        ab_cards,
        skill_wins,
        fps_warning,
        timing_warning_kind,
        fatigue_nudge,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(i: i64, chart: i64, t_min: i64, acc: f64, done: bool, spread: f64) -> GrowthPlay {
        GrowthPlay {
            play_id: i,
            chart_id: chart,
            chart_label: format!("Chart {chart}"),
            played_at_ms: t_min * 60_000,
            accuracy: acc,
            completed: done,
            grade: if !done { "F".into() } else if acc >= 90.0 { "A".into() } else { "B".into() },
            spread,
            bias: -20.0 + i as f64 * 0.5,
            difficulty: Some(5.0),
            rate: 1.0,
            background_path: None,
            marv_pct: Some(35.0),
            notes_judged: 500,
            scroll_speed: Some(250),
            game_offset_ms: Some(41),
            jack_miss_rate: None,
            jack_events: 0,
            early_release_rate: None,
            frame_quant_ms: Some(1.0),
            fps_limit: None,
        }
    }

    #[test]
    fn latest_sitting_detects_scroll_speed_shift_ab_and_fps_quantization() {
        let mut p1 = play(1, 10, 1000, 75.8, false, 34.8);
        p1.bias = -23.5;
        p1.scroll_speed = Some(252);
        p1.marv_pct = Some(30.6);
        p1.frame_quant_ms = Some(5.6);

        let mut p2 = play(2, 10, 1001, 81.6, false, 31.1);
        p2.bias = 1.0;
        p2.scroll_speed = Some(293);
        p2.marv_pct = Some(42.2);
        p2.frame_quant_ms = Some(5.6);

        let g = build_growth(&[p1, p2], 5);
        let s = g.latest_sitting.expect("should build latest sitting");
        assert_eq!(s.dividers.len(), 1);
        assert!(s.dividers[0].label.contains("29.3"));
        assert!(s.headline.contains("closer to 0 ms"), "headline: {}", s.headline);
        assert_eq!(s.ab_cards.len(), 1);
        assert!(s.ab_cards[0].title.contains("25.2 → 29.3"));
        assert!(s.fps_warning.as_deref().unwrap_or("").contains("179 FPS"));
        assert_eq!(s.timing_warning_kind.as_deref(), Some("fps_cap"));

        // When FPS is already 1000, an 8.0 ms step should be diagnosed as Quaver's audio clock, not an FPS cap.
        let mut q1 = play(3, 10, 2000, 90.0, true, 18.0);
        q1.frame_quant_ms = Some(8.0);
        q1.fps_limit = Some(1000);
        let mut q2 = play(4, 10, 2001, 91.0, true, 17.0);
        q2.frame_quant_ms = Some(8.0);
        q2.fps_limit = Some(1000);
        let g2 = build_growth(&[q1, q2], 5);
        let s2 = g2.latest_sitting.expect("should build latest sitting");
        assert_eq!(s2.timing_warning_kind.as_deref(), Some("audio_clock"));
        assert!(s2.fps_warning.as_deref().unwrap_or("").contains("SmoothAudioTimingGameplay"));
    }

    #[test]
    fn clear_improvement_is_reported_as_better_and_noise_as_unclear() {
        // 10 early plays around 70%, 10 recent plays around 85%: clearly better.
        let mut ps: Vec<GrowthPlay> = (0..10).map(|i| play(i, 1, i * 5, 70.0 + (i % 3) as f64, i % 2 == 0, 35.0)).collect();
        ps.extend((10..20).map(|i| play(i, 1, 10_000 + i * 5, 85.0 + (i % 3) as f64, true, 28.0 + (i % 2) as f64)));
        let g = build_growth(&ps, 10);
        let acc = g.comparisons.iter().find(|c| c.key == "accuracy").unwrap();
        assert_eq!(acc.verdict, Verdict::Better);
        assert!(acc.sentence.contains("+15"));
        let spread = g.comparisons.iter().find(|c| c.key == "spread").unwrap();
        assert_eq!(spread.verdict, Verdict::Better);
        // Identical distributions: no verdict either way.
        let same: Vec<GrowthPlay> = (0..20).map(|i| play(i, 1, i * 5, 75.0 + (i % 4) as f64, true, 30.0)).collect();
        let g2 = build_growth(&same, 10);
        assert_eq!(g2.comparisons[0].verdict, Verdict::Unclear);
    }

    #[test]
    fn too_few_plays_give_not_enough() {
        let ps: Vec<GrowthPlay> = (0..6).map(|i| play(i, 1, i, 80.0, true, 30.0)).collect();
        let g = build_growth(&ps, 10);
        assert!(g.comparisons.iter().all(|c| c.verdict == Verdict::NotEnough));
    }

    #[test]
    fn sessions_split_on_long_breaks_and_record_the_gap() {
        let ps = vec![play(1, 1, 0, 70.0, true, 30.0), play(2, 1, 30, 72.0, true, 30.0), play(3, 2, 60 * 24 * 3, 80.0, true, 30.0)];
        let g = build_growth(&ps, 10);
        assert_eq!(g.sessions.len(), 2);
        assert_eq!(g.sessions[0].plays, 2);
        assert!((g.sessions[1].gap_days.unwrap() - (3.0 - 30.0 / 1440.0)).abs() < 1e-6);
    }

    #[test]
    fn same_chart_progress_and_milestones() {
        let ps = vec![
            play(1, 7, 0, 60.0, false, 40.0),
            play(2, 7, 10, 72.0, true, 35.0),
            play(3, 7, 20, 91.0, true, 30.0),
            play(4, 8, 30, 80.0, true, 30.0),
        ];
        let g = build_growth(&ps, 10);
        assert_eq!(g.charts.len(), 1);
        let c = &g.charts[0];
        assert_eq!((c.first, c.latest, c.best), (60.0, 91.0, 91.0));
        assert_eq!(g.charts_improved, 1);
        let kinds: Vec<&str> = g.milestones.iter().map(|m| m.kind.as_str()).collect();
        assert!(kinds.contains(&"first_clear"));
        assert!(kinds.contains(&"chart_best"));
        assert!(kinds.contains(&"grade"));
        assert_eq!(g.milestones[0].play_id, 3, "newest first");
    }

    #[test]
    fn bias_sign_flip_of_similar_magnitude_is_not_called_better() {
        let mut ps: Vec<GrowthPlay> = (0..10)
            .map(|i| {
                let mut p = play(i, 1, i * 5, 90.0, true, 15.0);
                p.bias = -15.0 + (i % 3) as f64 - 1.0;
                p
            })
            .collect();
        ps.extend((10..20).map(|i| {
            let mut p = play(i, 1, 10_000 + i * 5, 90.0, true, 15.0);
            p.bias = 14.0 + (i % 3) as f64 - 1.0;
            p
        }));
        let g = build_growth(&ps, 10);
        let bias = g.comparisons.iter().find(|c| c.key == "bias").unwrap();
        assert_eq!(bias.verdict, Verdict::Unclear, "swinging from -15 ms to +14 ms is not a clear improvement: {bias:?}");
    }
}
