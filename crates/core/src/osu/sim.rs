//! osu!mania judgement reconstruction.
//!
//! Two rule sets, picked from the replay:
//! - **Stable (ScoreV1)**: windows `16 / 64-3OD / 97-3OD / 127-3OD / 151-3OD / 188-3OD` ms
//!   (HR ÷1.4, EZ ×1.4), hit error rounded. A hold note is one judgement combining head and
//!   release error (osu! wiki, "Judgement/osu!mania").
//! - **Lazer**: `ManiaHitWindows` difficulty ranges (OD 0/5/10 anchors), head and tail judged
//!   separately, tail windows 1.5× wider, late MEH releases count as misses, and releasing
//!   mid-body caps the tail at MEH.
//!
//! In osu!mania the windows stay constant in real time under rate mods, so errors are
//! compared in real ms (`song ms / rate`). Columns are judged independently: a press goes to
//! the earliest unjudged object in its column.

use super::beatmap::OsuBeatmapMeta;
use super::mods;
use super::osr::OsuReplay;
use crate::model::{Chart, ChartNote, EventKind, InputKind, JudgedEvent, Judgement, JudgementCounts, MissKind, Validation, ValidationStatus};
use crate::quaver::sim::{APPROX_MAX_ABS, APPROX_TOLERANCE, Reconstruction};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeRules {
    Stable,
    Lazer,
}

const MISS: usize = 5;
const MEH: usize = 4;

fn difficulty_range(od: f64, min: f64, mid: f64, max: f64) -> f64 {
    if od > 5.0 {
        mid + (max - mid) * (od - 5.0) / 5.0
    } else if od < 5.0 {
        mid + (mid - min) * (od - 5.0) / 5.0
    } else {
        mid
    }
}

/// Max hit error (real ms) for MAX, 300, 200, 100, 50 and the miss window.
pub fn hit_windows(rules: JudgeRules, od: f64, mods_bits: u32) -> [f64; 6] {
    let mult = mods::window_multiplier(mods_bits);
    match rules {
        JudgeRules::Stable => {
            let base = [16.0, 64.0 - 3.0 * od, 97.0 - 3.0 * od, 127.0 - 3.0 * od, 151.0 - 3.0 * od, 188.0 - 3.0 * od];
            base.map(|w| (w * mult).floor())
        }
        JudgeRules::Lazer => {
            let ranges = [
                (22.4, 19.4, 13.9),
                (64.0, 49.0, 34.0),
                (97.0, 82.0, 67.0),
                (127.0, 112.0, 97.0),
                (151.0, 136.0, 121.0),
                (188.0, 173.0, 158.0),
            ];
            ranges.map(|(a, b, c)| (difficulty_range(od, a, b, c) * mult).floor() + 0.5)
        }
    }
}

fn grade(err_abs: f64, w: &[f64; 6], rules: JudgeRules) -> Option<usize> {
    let e = if rules == JudgeRules::Stable { err_abs.round() } else { err_abs };
    (0..6).find(|&i| e <= w[i])
}

/// Stable hold note: one judgement from head error and combined head + release error.
fn stable_hold_grade(head: f64, release: f64, w: &[f64; 6]) -> usize {
    let (h, c) = (head.round(), (head + release).round());
    if h <= w[0] * 1.2 && c <= w[0] * 2.4 {
        0
    } else if h <= w[1] * 1.1 && c <= w[1] * 2.2 {
        1
    } else if h <= w[2] && c <= w[2] * 2.0 {
        2
    } else if h <= w[3] && c <= w[3] * 2.0 {
        3
    } else {
        MEH
    }
}

struct Hold {
    head_err: f64,
    head_input: i32,
    held: bool,
    broken: bool,
}

struct LaneSim<'a> {
    notes: Vec<&'a ChartNote>,
    rules: JudgeRules,
    w: [f64; 6],
    rate: f64,
    ni: usize,
    hold: Option<Hold>,
    out: Vec<(i32, JudgedEvent)>,
}

impl<'a> LaneSim<'a> {
    fn song(&self, real_ms: f64) -> f64 {
        real_ms * self.rate
    }

    fn tail_scale(&self) -> f64 {
        if self.rules == JudgeRules::Lazer { 1.5 } else { 1.0 }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(&mut self, at: i32, n: &ChartNote, kind: EventKind, target: i32, input: Option<i32>, j: usize, miss: Option<MissKind>) {
        let hit_error_ms = input.filter(|_| j < MISS || miss == Some(MissKind::EarlyPress)).map(|i| (i - target) as f64 / self.rate);
        self.out.push((
            at,
            JudgedEvent {
                note_index: n.index,
                lane: n.lane,
                kind,
                target_ms: target,
                input_ms: input,
                judgement: Judgement::from_index(j),
                game_hit_difference: input.map(|i| i - target),
                hit_error_ms,
                miss_kind: miss,
            },
        ));
    }

    /// Resolve everything whose window closed before `t`.
    fn expire(&mut self, t: i64) {
        loop {
            let Some(&n) = self.notes.get(self.ni) else { return };
            if let Some(h) = &self.hold {
                let end = n.end_ms.unwrap_or(n.start_ms);
                let deadline = end as f64 + self.song(self.w[3] * self.tail_scale());
                if (t as f64) <= deadline {
                    return;
                }
                let (held, broken, head_err, head_input) = (h.held, h.broken, h.head_err, h.head_input);
                self.hold = None;
                self.ni += 1;
                let at = deadline.ceil() as i32;
                match (self.rules, held) {
                    // Stable is lenient about holding past the end: judge on the head alone.
                    (JudgeRules::Stable, true) => {
                        let j = stable_hold_grade(head_err, 0.0, &self.w);
                        let j = if broken { j.max(MEH) } else { j };
                        self.emit(at, n, EventKind::Head, n.start_ms, Some(head_input), j, None);
                    }
                    (JudgeRules::Stable, false) => self.emit(at, n, EventKind::Head, n.start_ms, Some(head_input), MISS, Some(MissKind::EarlyRelease)),
                    (JudgeRules::Lazer, true) => self.emit(at, n, EventKind::Release, end, None, MISS, Some(MissKind::HeldTooLong)),
                    (JudgeRules::Lazer, false) => self.emit(at, n, EventKind::Release, end, None, MISS, Some(MissKind::EarlyRelease)),
                }
                continue;
            }
            let late = n.start_ms as f64 + self.song(self.w[MEH]);
            if (t as f64) <= late {
                return;
            }
            self.ni += 1;
            let at = late.ceil() as i32;
            self.emit(at, n, EventKind::Head, n.start_ms, None, MISS, Some(MissKind::NoInput));
            if let (JudgeRules::Lazer, Some(end)) = (self.rules, n.end_ms) {
                self.emit(end, n, EventKind::Release, end, None, MISS, Some(MissKind::NoInput));
            }
        }
    }

    fn press(&mut self, t: i32) {
        self.expire(t as i64);
        if let Some(h) = &mut self.hold {
            if h.broken && !h.held {
                h.held = true;
            }
            return;
        }
        let Some(&n) = self.notes.get(self.ni) else { return };
        let d = (t - n.start_ms) as f64;
        if d < -self.song(self.w[MISS]) {
            return; // too early to touch this note
        }
        let err = d.abs() / self.rate;
        let j = grade(err, &self.w, self.rules).unwrap_or(MISS);
        if j == MISS {
            self.ni += 1;
            self.emit(t, n, EventKind::Head, n.start_ms, Some(t), MISS, Some(MissKind::EarlyPress));
            if let (JudgeRules::Lazer, Some(end)) = (self.rules, n.end_ms) {
                self.emit(end, n, EventKind::Release, end, None, MISS, Some(MissKind::NoInput));
            }
            return;
        }
        if n.end_ms.is_some() {
            if self.rules == JudgeRules::Lazer {
                self.emit(t, n, EventKind::Head, n.start_ms, Some(t), j, None);
            }
            self.hold = Some(Hold { head_err: err, head_input: t, held: true, broken: false });
        } else {
            self.ni += 1;
            self.emit(t, n, EventKind::Head, n.start_ms, Some(t), j, None);
        }
    }

    fn release(&mut self, t: i32) {
        self.expire(t as i64);
        let Some(&n) = self.notes.get(self.ni) else { return };
        let Some(h) = &mut self.hold else { return };
        if !h.held {
            return;
        }
        let end = n.end_ms.unwrap_or(n.start_ms);
        let scale = if self.rules == JudgeRules::Lazer { 1.5 } else { 1.0 };
        let tail_open = end as f64 - self.w[MEH] * scale * self.rate;
        if (t as f64) < tail_open {
            h.held = false;
            h.broken = true;
            return;
        }
        let (head_err, head_input, broken) = (h.head_err, h.head_input, h.broken);
        self.hold = None;
        self.ni += 1;
        let r = (t - end) as f64 / self.rate;
        match self.rules {
            JudgeRules::Stable => {
                let j = stable_hold_grade(head_err, r.abs(), &self.w);
                let j = if broken { j.max(MEH) } else { j };
                self.emit(t, n, EventKind::Head, n.start_ms, Some(head_input), j, None);
            }
            JudgeRules::Lazer => {
                let mut j = grade(r.abs() / 1.5, &self.w, self.rules).unwrap_or(MISS);
                if r > 0.0 && j == MEH {
                    j = MISS;
                }
                if broken && j < MEH {
                    j = MEH;
                }
                let miss = (j == MISS).then_some(if r > 0.0 { MissKind::HeldTooLong } else { MissKind::EarlyRelease });
                self.emit(t, n, EventKind::Release, end, Some(t), j, miss);
            }
        }
    }
}

/// Pick the rule set: lazer replays use lazer rules unless the counts only fit stable's one
/// judgement per hold note (scores set with the Classic mod); ScoreV2 behaves like lazer.
pub fn detect_rules(chart: &Chart, replay: &OsuReplay) -> JudgeRules {
    let holds = chart.notes.iter().filter(|n| n.is_long()).count() as u32;
    let objects = chart.notes.len() as u32;
    let recorded = replay.recorded_counts().total();
    if replay.is_lazer() {
        if holds > 0 && recorded == objects && recorded != objects + holds {
            JudgeRules::Stable
        } else {
            JudgeRules::Lazer
        }
    } else if replay.mods & mods::SCORE_V2 != 0 {
        JudgeRules::Lazer
    } else {
        JudgeRules::Stable
    }
}

pub fn accuracy(counts: &JudgementCounts, rules: JudgeRules) -> f64 {
    let c = counts.as_array().map(|v| v as f64);
    let total: f64 = c.iter().sum();
    if total == 0.0 {
        return 0.0;
    }
    let (perfect, max) = if rules == JudgeRules::Lazer { (305.0, 305.0) } else { (300.0, 300.0) };
    100.0 * (perfect * c[0] + 300.0 * c[1] + 200.0 * c[2] + 100.0 * c[3] + 50.0 * c[4]) / (max * total)
}

fn apply_mirror(chart: &Chart, mods_bits: u32) -> Vec<ChartNote> {
    let k = chart.key_count;
    chart
        .notes
        .iter()
        .map(|n| ChartNote { lane: if mods_bits & mods::MIRROR != 0 { k + 1 - n.lane } else { n.lane }, ..n.clone() })
        .collect()
}

pub fn reconstruct(chart: &Chart, meta: &OsuBeatmapMeta, replay: &OsuReplay) -> Reconstruction {
    let rate = replay.rate();
    let rules = detect_rules(chart, replay);
    let w = hit_windows(rules, meta.overall_difficulty, replay.mods);
    let notes = apply_mirror(chart, replay.mods);
    let inputs = replay.input_events();

    let mut judged: Vec<(i32, JudgedEvent)> = Vec::new();
    for lane in 1..=chart.key_count {
        let mut sim = LaneSim {
            notes: notes.iter().filter(|n| n.lane == lane).collect(),
            rules,
            w,
            rate,
            ni: 0,
            hold: None,
            out: Vec::new(),
        };
        for ev in inputs.iter().filter(|e| e.lane == lane) {
            match ev.kind {
                InputKind::Press => sim.press(ev.time_ms),
                InputKind::Release => sim.release(ev.time_ms),
            }
        }
        sim.expire(i64::MAX);
        judged.extend(sim.out);
    }
    judged.sort_by_key(|(at, e)| (*at, e.note_index, e.kind == EventKind::Release));

    let recorded = replay.recorded_counts();
    let recorded_total = recorded.total() as usize;
    let mut notes_out = Vec::new();
    let mut ended_early_at_ms = None;
    if recorded_total > 0 && recorded_total < judged.len() {
        ended_early_at_ms = judged.get(recorded_total - 1).map(|(at, _)| *at);
        judged.truncate(recorded_total);
        notes_out.push(format!(
            "Play ended early (failed or quit) at {:.1}s; only the {recorded_total} judged objects are analysed.",
            ended_early_at_ms.unwrap_or(0) as f64 / 1000.0
        ));
    }
    let mut events: Vec<JudgedEvent> = judged.into_iter().map(|(_, e)| e).collect();
    let mut counts = JudgementCounts::default();
    let (mut combo, mut max_combo) = (0u32, 0u32);
    for e in &events {
        counts.add(e.judgement);
        if e.judgement == Judgement::Miss {
            combo = 0;
        } else {
            combo += 1;
            max_combo = max_combo.max(combo);
        }
    }
    events.sort_by_key(|e| (e.target_ms, e.lane, e.kind == EventKind::Release));

    let acc = accuracy(&counts, rules);
    let recorded_acc = accuracy(&recorded, rules);
    let rec_a = recorded.as_array();
    let new_a = counts.as_array();
    let differing: u32 = (0..6).map(|i| rec_a[i].saturating_sub(new_a[i])).sum();
    let total = recorded_total.max(1);
    let unsupported = mods::unsupported_mods(replay.mods);
    notes_out.push(format!(
        "{} rules, OD {:.1}{}; score is not re-simulated.",
        if rules == JudgeRules::Lazer { "osu!lazer" } else { "osu!stable (ScoreV1)" },
        meta.overall_difficulty,
        if (rate - 1.0).abs() > 1e-9 { format!(", {rate:.2}x") } else { String::new() }
    ));
    if rules == JudgeRules::Stable && notes.iter().any(|n| n.is_long()) {
        notes_out.push("Stable hold notes are one combined judgement; combo ticks on hold bodies are not modelled.".into());
    }
    let status = if !unsupported.is_empty() {
        notes_out.push(format!("Unsupported mods for reconstruction: {}", unsupported.join(", ")));
        ValidationStatus::Unsupported
    } else if replay.frames.is_empty() || recorded_total == 0 {
        notes_out.push("Replay has no input frames or no recorded judgements.".into());
        ValidationStatus::Mismatch
    } else if recorded_total > events.len() {
        notes_out.push(format!("Replay recorded {recorded_total} judgements, more than the {} objects rebuilt.", events.len()));
        ValidationStatus::Mismatch
    } else if differing == 0 && (acc - recorded_acc).abs() <= 0.02 {
        ValidationStatus::Verified
    } else if differing <= APPROX_MAX_ABS || differing as f64 / total as f64 <= APPROX_TOLERANCE {
        notes_out.push(format!("{differing} of {total} judgements differ from the game's record."));
        ValidationStatus::Approximate
    } else {
        notes_out.push(format!("{differing} of {total} judgements differ from the game's record."));
        ValidationStatus::Mismatch
    };
    if replay.malformed_frames > 0 {
        notes_out.push(format!("{} malformed replay frames were skipped", replay.malformed_frames));
    }

    let windows_ms = w.map(|x| (x * rate) as f32);
    Reconstruction {
        rate,
        windows_ms,
        inputs,
        validation: Validation {
            status,
            recorded,
            reconstructed: counts.clone(),
            recorded_accuracy: recorded_acc,
            reconstructed_accuracy: acc,
            recorded_max_combo: replay.max_combo as u32,
            reconstructed_max_combo: max_combo,
            recorded_score: replay.score,
            reconstructed_score: replay.score,
            notes: notes_out,
        },
        events,
        counts,
        accuracy: acc,
        max_combo,
        score: replay.score,
        played_notes: notes,
        ended_early_at_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osu::beatmap::{parse_beatmap, sample_osu};
    use crate::osu::osr::{OsuFrame, MODE_MANIA};

    fn replay(version: i32, mods_bits: u32, presses: &[(u8, i32, i32)], counts: [u16; 6]) -> OsuReplay {
        // presses: (lane, down, up) -> frames
        let mut edges: Vec<(i32, u8, bool)> = Vec::new();
        for &(lane, down, up) in presses {
            edges.push((down, lane, true));
            edges.push((up, lane, false));
        }
        edges.sort_by_key(|e| (e.0, !e.2));
        let mut keys = 0u32;
        let mut frames = Vec::new();
        for (t, lane, down) in edges {
            if down { keys |= 1 << (lane - 1) } else { keys &= !(1 << (lane - 1)) }
            frames.push(OsuFrame { time: t, keys });
        }
        OsuReplay {
            mode: MODE_MANIA,
            version,
            beatmap_md5: String::new(),
            player_name: "p".into(),
            replay_md5: String::new(),
            count_geki: counts[0],
            count_300: counts[1],
            count_katu: counts[2],
            count_100: counts[3],
            count_50: counts[4],
            count_miss: counts[5],
            score: 0,
            max_combo: 0,
            perfect: false,
            mods: mods_bits,
            played_at_ms: 0,
            online_score_id: 0,
            lazer_rate: None,
            frames,
            malformed_frames: 0,
        }
    }

    #[test]
    fn stable_windows_follow_od_and_hard_rock() {
        assert_eq!(hit_windows(JudgeRules::Stable, 8.0, 0), [16.0, 40.0, 73.0, 103.0, 127.0, 164.0]);
        assert_eq!(hit_windows(JudgeRules::Stable, 8.0, mods::HARD_ROCK)[1], (40.0f64 / 1.4).floor());
        let lazer = hit_windows(JudgeRules::Lazer, 5.0, 0);
        assert_eq!(lazer, [19.5, 49.5, 82.5, 112.5, 136.5, 173.5]);
    }

    #[test]
    fn judges_7k_notes_by_column_with_early_late_and_misses() {
        let osu = sample_osu(7, 8.0, &[(1, 1000, None), (4, 1000, None), (7, 1500, None), (2, 2000, None), (6, 2500, None)]);
        let (chart, meta) = parse_beatmap(osu.as_bytes()).unwrap();
        // col1 -10ms (MAX), col4 +30 (300), col7 -60 (200), col2 never pressed (miss), col6 +120 (50).
        let r = replay(20240101, 0, &[(1, 990, 1050), (4, 1030, 1080), (7, 1440, 1480), (6, 2620, 2680)], [1, 1, 1, 0, 1, 1]);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.as_array(), [1, 1, 1, 0, 1, 1]);
        assert_eq!(rec.validation.status, ValidationStatus::Verified, "{:?}", rec.validation.notes);
        let first = rec.events.iter().find(|e| e.lane == 1).unwrap();
        assert_eq!(first.hit_error_ms, Some(-10.0));
        let missed = rec.events.iter().find(|e| e.lane == 2).unwrap();
        assert_eq!(missed.miss_kind, Some(MissKind::NoInput));
    }

    #[test]
    fn rate_mods_keep_windows_constant_in_real_time() {
        let osu = sample_osu(4, 8.0, &[(1, 1000, None)]);
        let (chart, meta) = parse_beatmap(osu.as_bytes()).unwrap();
        // +60 song ms at 1.5x = +40 real ms -> 300 (window 40), not 200.
        let r = replay(20240101, mods::DOUBLE_TIME, &[(1, 1060, 1100)], [0, 1, 0, 0, 0, 0]);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.perf, 1);
        assert_eq!(rec.events[0].hit_error_ms, Some(40.0));
        assert!((rec.windows_ms[1] - 60.0).abs() < 1e-6);
    }

    #[test]
    fn stable_holds_are_one_combined_judgement() {
        let osu = sample_osu(4, 8.0, &[(2, 1000, Some(2000)), (3, 1000, Some(2000)), (4, 3000, Some(3500))]);
        let (chart, meta) = parse_beatmap(osu.as_bytes()).unwrap();
        // OD8 windows 16/40/73/103/127. col2: head +2, release +5 -> MAX.
        // col3: head +5, release -80 -> combined 85 <= 2.2*40 -> 300.
        // col4: released mid-body and never re-pressed -> miss.
        let r = replay(20240101, 0, &[(2, 1002, 2005), (3, 1005, 1920), (4, 3000, 3100)], [1, 1, 0, 0, 0, 1]);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.as_array(), [1, 1, 0, 0, 0, 1], "{:?}", rec.events);
        assert_eq!(rec.events.len(), 3);
        assert!(rec.events.iter().all(|e| e.kind == EventKind::Head));
    }

    #[test]
    fn lazer_judges_head_and_tail_separately_with_wider_tail() {
        let osu = sample_osu(4, 5.0, &[(1, 1000, Some(2000))]);
        let (chart, meta) = parse_beatmap(osu.as_bytes()).unwrap();
        // Head -10 (Perfect, window 19.5); release +60 -> 60/1.5 = 40 -> Great (49.5).
        let r = replay(30000016, 0, &[(1, 990, 2060)], [1, 1, 0, 0, 0, 0]);
        assert_eq!(detect_rules(&chart, &r), JudgeRules::Lazer);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.as_array(), [1, 1, 0, 0, 0, 0]);
        assert_eq!(rec.events.iter().filter(|e| e.kind == EventKind::Release).count(), 1);
        assert_eq!(rec.validation.status, ValidationStatus::Verified, "{:?}", rec.validation.notes);
        // Lazer accuracy weights Perfect 305.
        assert!((rec.accuracy - 100.0 * 605.0 / 610.0).abs() < 1e-9);
    }

    #[test]
    fn mirror_flips_columns_and_failed_plays_are_cut() {
        let osu = sample_osu(4, 8.0, &[(1, 1000, None), (2, 2000, None), (3, 3000, None)]);
        let (chart, meta) = parse_beatmap(osu.as_bytes()).unwrap();
        // Mirror: col1 is played on col4, col2 on col3. Only 2 judgements recorded (quit).
        let r = replay(20240101, mods::MIRROR, &[(4, 1000, 1050), (3, 2000, 2050)], [2, 0, 0, 0, 0, 0]);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.as_array(), [2, 0, 0, 0, 0, 0]);
        assert!(rec.ended_early_at_ms.is_some());
        assert_eq!(rec.validation.status, ValidationStatus::Verified, "{:?}", rec.validation.notes);
    }
}
