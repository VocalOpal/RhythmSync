//! osu!mania judgement reconstruction.
//!
//! Stable ScoreV1 combines hold heads and tails. Stable ScoreV2 and lazer judge them
//! separately. Lazer rules follow ppy/osu's ManiaHitWindows, DrawableHoldNote and
//! OrderedHitPolicy (MIT). Windows are evaluated in song time and reported errors are
//! converted to real milliseconds.

use super::beatmap::{EARLY_VERSION_TIMING_OFFSET, OsuBeatmapMeta};
use super::mods;
use super::osr::OsuReplay;
use crate::model::{
    Chart, ChartNote, EventKind, InputKind, JudgedEvent, Judgement, JudgementCounts, MissKind, Validation, ValidationStatus,
};
use crate::quaver::sim::{APPROX_MAX_ABS, APPROX_TOLERANCE, Reconstruction};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeRules {
    Stable,
    StableV2,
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

/// Max hit error at 1? for MAX, 300, 200, 100, 50 and the miss window.
pub fn hit_windows(rules: JudgeRules, od: f64, mods_bits: u32) -> [f64; 6] {
    song_windows(rules, od, mods_bits, 1.0, false)
}

fn song_windows(rules: JudgeRules, od: f64, bits: u32, rate: f64, classic: bool) -> [f64; 6] {
    let diff = if bits & mods::HARD_ROCK != 0 {
        1.4
    } else if bits & mods::EASY != 0 {
        1.0 / 1.4
    } else {
        1.0
    };
    let inverted_od = 10.0 - od.clamp(0.0, 10.0);
    let classic_windows = [
        16.0,
        34.0 + 3.0 * inverted_od,
        67.0 + 3.0 * inverted_od,
        97.0 + 3.0 * inverted_od,
        121.0 + 3.0 * inverted_od,
        158.0 + 3.0 * inverted_od,
    ];
    if rules == JudgeRules::Stable {
        return classic_windows.map(|w| (w * mods::window_multiplier(bits)).floor() * rate);
    }
    let base = if classic && rules == JudgeRules::Lazer {
        classic_windows
    } else {
        [(22.4, 19.4, 13.9), (64.0, 49.0, 34.0), (97.0, 82.0, 67.0), (127.0, 112.0, 97.0), (151.0, 136.0, 121.0), (188.0, 173.0, 158.0)]
            .map(|(a, b, c)| difficulty_range(od, a, b, c))
    };
    base.map(|w| (w * (rate / diff)).floor() + 0.5)
}

fn grade(error: f64, windows: &[f64; 6]) -> Option<usize> {
    windows.iter().position(|&window| error.abs() <= window)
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

#[derive(Clone, Copy)]
struct Note<'a> {
    chart: &'a ChartNote,
    start: f64,
    end: Option<f64>,
}

struct Hold {
    note: usize,
    head_input: Option<i32>,
    held: bool,
    broken: bool,
}

struct LaneSim<'a> {
    notes: Vec<Note<'a>>,
    rules: JudgeRules,
    w: [f64; 6],
    rate: f64,
    next_head: usize,
    holds: Vec<Hold>,
    out: Vec<(f64, JudgedEvent)>,
}

impl LaneSim<'_> {
    fn next_start(&self, note: usize) -> f64 {
        self.notes.get(note + 1).map_or(f64::INFINITY, |n| n.start)
    }

    fn tail_scale(&self) -> f64 {
        if self.rules == JudgeRules::Stable { 1.0 } else { 1.5 }
    }

    fn head_deadline(&self, n: Note<'_>) -> f64 {
        let tier = if self.rules == JudgeRules::Stable && n.end.is_none() { 3 } else { MEH };
        n.start + self.w[tier]
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(&mut self, at: f64, note: usize, kind: EventKind, input: Option<i32>, j: usize, miss: Option<MissKind>) {
        let n = self.notes[note];
        let (exact, target) = match kind {
            EventKind::Head | EventKind::Mine => (n.start, n.chart.start_ms),
            EventKind::Release => (n.end.unwrap(), n.chart.end_ms.unwrap()),
        };
        let hit_error_ms = input.filter(|_| j < MISS || miss == Some(MissKind::EarlyPress)).map(|i| (i as f64 - exact) / self.rate);
        self.out.push((
            at,
            JudgedEvent {
                note_index: n.chart.index,
                lane: n.chart.lane,
                kind,
                target_ms: target,
                input_ms: input,
                judgement: Judgement::from_index(j),
                game_hit_difference: input.map(|i| i.saturating_sub(target)),
                hit_error_ms,
                miss_kind: miss,
            },
        ));
    }

    fn miss_head(&mut self, note: usize, at: f64, input: Option<i32>, keep_tail: bool) {
        self.emit(at, note, EventKind::Head, input, MISS, Some(if input.is_some() { MissKind::EarlyPress } else { MissKind::NoInput }));
        if self.rules != JudgeRules::Stable && self.notes[note].end.is_some() {
            if keep_tail {
                self.holds.push(Hold { note, head_input: input, held: input.is_some(), broken: true });
            } else {
                self.emit(at, note, EventKind::Release, None, MISS, Some(MissKind::NoInput));
            }
        }
    }

    fn finish_stable_hold(&mut self, at: f64, h: Hold, release: Option<i32>) {
        let n = self.notes[h.note];
        let head = (h.head_input.unwrap() as f64 - n.start).abs() / self.rate;
        let end = n.end.unwrap();
        let tail = release.map_or(0.0, |input| (input as f64 - end).abs() / self.rate);
        let windows = self.w.map(|w| w / self.rate);
        let mut j = stable_hold_grade(head, tail, &windows);
        if h.broken {
            j = j.max(MEH);
        }
        self.emit(at, h.note, EventKind::Head, h.head_input, j, None);
    }

    fn expire(&mut self, t: f64) {
        while let Some(&note) = self.notes.get(self.next_head) {
            let deadline = self.head_deadline(note);
            if t <= deadline {
                break;
            }
            let index = self.next_head;
            self.next_head += 1;
            self.miss_head(index, deadline, None, true);
        }
        let mut i = 0;
        while i < self.holds.len() {
            let h = &self.holds[i];
            let tier = if self.rules == JudgeRules::Stable { 3 } else { MEH };
            let deadline = self.notes[h.note].end.unwrap() + self.w[tier] * self.tail_scale();
            if t <= deadline {
                i += 1;
                continue;
            }
            let h = self.holds.swap_remove(i);
            if self.rules == JudgeRules::Stable && h.held {
                self.finish_stable_hold(deadline, h, None);
            } else {
                self.miss_tail(deadline, h);
            }
        }
    }

    fn miss_tail(&mut self, at: f64, h: Hold) {
        if self.rules == JudgeRules::Stable {
            self.emit(at, h.note, EventKind::Head, h.head_input, MISS, Some(MissKind::EarlyRelease));
        } else {
            let reason = if h.held {
                MissKind::HeldTooLong
            } else if h.head_input.is_some() {
                MissKind::EarlyRelease
            } else {
                MissKind::NoInput
            };
            self.emit(at, h.note, EventKind::Release, None, MISS, Some(reason));
        }
    }

    fn press(&mut self, input: i32) {
        let t = input as f64;
        self.expire(t);
        // A press can resume a dropped hold while its parent is still hittable.
        for h in &mut self.holds {
            let next = self.notes.get(h.note + 1).map_or(f64::INFINITY, |n| n.start);
            if t < next && t <= self.notes[h.note].end.unwrap() + self.w[MEH] {
                h.held = true;
            }
        }

        // A jack locks the previous note at the next start, even if its window is open.
        let latest_started = self.next_head + self.notes[self.next_head..].partition_point(|n| n.start <= t);
        let index = latest_started.saturating_sub(1).max(self.next_head);
        let Some(&note) = self.notes.get(index) else { return };
        if t >= self.next_start(index) {
            return;
        }
        let offset = t - note.start;
        let error = if self.rules == JudgeRules::Stable { (offset / self.rate).round() * self.rate } else { offset };
        let Some(j) = grade(error, &self.w) else { return };
        if note.end.is_some_and(|end| self.rules != JudgeRules::Stable && t > end + self.w[MEH]) {
            return;
        }

        // HandleHit runs only on successful hits and stops at objects overlapping the target.
        let mut force_miss = j != MISS && !self.holds.iter().any(|h| self.notes[h.note].end.unwrap() >= note.start);
        while self.next_head < index {
            let old = self.next_head;
            self.next_head += 1;
            let n = self.notes[old];
            force_miss &= n.end.unwrap_or(n.start) < note.start;
            let at = if force_miss { t } else { self.head_deadline(n) };
            self.miss_head(old, at, None, !force_miss);
        }
        if j != MISS {
            let first_overlap =
                self.holds.iter().map(|h| h.note).filter(|&n| self.notes[n].end.unwrap() >= note.start).min().unwrap_or(index);
            let mut i = 0;
            while i < self.holds.len() {
                if self.holds[i].note < first_overlap {
                    let h = self.holds.swap_remove(i);
                    self.miss_tail(t, h);
                } else {
                    i += 1;
                }
            }
        }
        self.next_head = index + 1;
        if j == MISS {
            self.miss_head(index, t, Some(input), true);
        } else {
            if note.end.is_some() {
                self.holds.push(Hold { note: index, head_input: Some(input), held: true, broken: false });
            }
            if note.end.is_none() || self.rules != JudgeRules::Stable {
                self.emit(t, index, EventKind::Head, Some(input), j, None);
            }
        }
    }

    fn release(&mut self, input: i32) {
        let t = input as f64;
        self.expire(t);
        let scale = self.tail_scale();
        let mut i = 0;
        while i < self.holds.len() {
            let h = &mut self.holds[i];
            if !h.held {
                i += 1;
                continue;
            }
            let offset = (t - self.notes[h.note].end.unwrap()) / scale;
            let release_window = if self.rules == JudgeRules::Lazer { MISS } else { MEH };
            if offset < -self.w[release_window] {
                h.held = false;
                h.broken = true;
                i += 1;
                continue;
            }
            let h = self.holds.swap_remove(i);
            if self.rules == JudgeRules::Stable {
                self.finish_stable_hold(t, h, Some(input));
                continue;
            }
            let mut j = grade(offset, &self.w).unwrap_or(MISS);
            if self.rules == JudgeRules::StableV2 && offset > 0.0 && j == MEH {
                j = MISS;
            }
            if h.broken {
                j = j.max(MEH);
            }
            let miss = (j == MISS).then_some(if offset > 0.0 { MissKind::HeldTooLong } else { MissKind::EarlyRelease });
            self.emit(t, h.note, EventKind::Release, Some(input), j, miss);
        }
    }
}

/// Pick the judgement model from the score's provenance. A re-export of a stable
/// score can have a lazer header, but legacy combo padding and one maximum basic
/// result per object identify the stable score underneath it.
pub fn detect_rules(chart: Option<&Chart>, replay: &OsuReplay) -> JudgeRules {
    if replay.is_lazer() {
        let legacy_export = replay.lazer_score.as_ref().is_some_and(|score| {
            let max = &score.maximum_statistics;
            max.get("legacy_combo_increase").is_some_and(|&n| n > 0)
                && chart.is_none_or(|chart| {
                    let holds = chart.notes.iter().filter(|n| n.is_long()).count();
                    let expected = chart.notes.len() + if replay.mods & mods::SCORE_V2 != 0 { holds } else { 0 };
                    holds > 0 && max.get("perfect") == Some(&(expected as u32))
                })
        });
        if !legacy_export {
            return JudgeRules::Lazer;
        }
    }
    if replay.mods & mods::SCORE_V2 != 0 { JudgeRules::StableV2 } else { JudgeRules::Stable }
}

pub fn accuracy(counts: &JudgementCounts, rules: JudgeRules) -> f64 {
    let c = counts.as_array().map(|v| v as f64);
    let total: f64 = c.iter().sum();
    if total == 0.0 {
        return 0.0;
    }
    let perfect = if rules == JudgeRules::Stable { 300.0 } else { 305.0 };
    100.0 * (perfect * c[0] + 300.0 * c[1] + 200.0 * c[2] + 100.0 * c[3] + 50.0 * c[4]) / (perfect * total)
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
    let rules = detect_rules(Some(chart), replay);
    let od = replay.overall_difficulty_override().unwrap_or(meta.overall_difficulty).clamp(0.0, 10.0);
    let classic = replay.has_lazer_mod("CL") && replay.mods & mods::SCORE_V2 == 0;
    let w = song_windows(rules, od, replay.mods, rate, classic);
    let notes = apply_mirror(chart, replay.mods);
    let mut inputs = replay.input_events();
    if meta.format_version < 5 {
        for event in &mut inputs {
            event.time_ms = event.time_ms.saturating_add(EARLY_VERSION_TIMING_OFFSET);
        }
    }

    let mut judged: Vec<(f64, JudgedEvent)> = Vec::new();
    for lane in 1..=chart.key_count {
        let mut sim = LaneSim {
            notes: notes
                .iter()
                .filter(|n| n.lane == lane)
                .map(|n| {
                    let (start, end) = meta.note_times.get(n.index).copied().unwrap_or((n.start_ms as f64, n.end_ms.map(f64::from)));
                    Note { chart: n, start, end }
                })
                .collect(),
            rules,
            w,
            rate,
            next_head: 0,
            holds: Vec::new(),
            out: Vec::new(),
        };
        for ev in inputs.iter().filter(|e| e.lane == lane) {
            match ev.kind {
                InputKind::Press => sim.press(ev.time_ms),
                InputKind::Release => sim.release(ev.time_ms),
            }
        }
        sim.expire(f64::INFINITY);
        judged.extend(sim.out);
    }
    judged.sort_by(|(a, x), (b, y)| {
        a.total_cmp(b).then_with(|| (x.note_index, x.kind == EventKind::Release).cmp(&(y.note_index, y.kind == EventKind::Release)))
    });

    let recorded = replay.recorded_counts();
    let recorded_total = recorded.total() as usize;
    let mut notes_out = Vec::new();
    let mut ended_early_at_ms = None;
    if recorded_total > 0 && recorded_total < judged.len() {
        ended_early_at_ms = judged.get(recorded_total - 1).map(|(at, _)| at.ceil() as i32);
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
    let unsupported = replay.unsupported_mods();
    notes_out.push(format!(
        "{} rules, OD {:.1}{}; score is not re-simulated.",
        match rules {
            JudgeRules::Stable => "osu!stable (ScoreV1)",
            JudgeRules::StableV2 => "osu!stable (ScoreV2)",
            JudgeRules::Lazer if classic => "osu!lazer (Classic)",
            JudgeRules::Lazer => "osu!lazer",
        },
        od,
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

    let windows_ms = w.map(|x| x as f32);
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
    use crate::osu::osr::{MODE_MANIA, OsuFrame};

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
            if down {
                keys |= 1 << (lane - 1)
            } else {
                keys &= !(1 << (lane - 1))
            }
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
            lazer_score: None,
            frames,
            malformed_frames: 0,
        }
    }

    #[test]
    fn lazer_missed_heads_can_still_score_hold_tails() {
        let map = sample_osu(4, 5.0, &[(1, 1000, Some(2000))]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        for down in [850, 1400] {
            let replay = replay(30000016, 0, &[(1, down, 2000)], [0, 0, 0, 0, 1, 1]);
            let result = reconstruct(&chart, &meta, &replay);
            assert_eq!(result.events[0].judgement, Judgement::from_index(MISS));
            assert_eq!(result.events[1].judgement, Judgement::from_index(MEH));
        }
    }

    #[test]
    fn lazer_tail_uses_scaled_meh_boundary_in_both_directions() {
        let map = sample_osu(4, 5.0, &[(1, 1000, Some(2000))]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        for (release, grade) in [(1796, MEH), (1795, MISS), (2204, MEH), (2205, MISS)] {
            let replay = replay(30000016, 0, &[(1, 1000, release)], [1, 0, 0, 0, 0, 1]);
            assert_eq!(reconstruct(&chart, &meta, &replay).events[1].judgement, Judgement::from_index(grade));
        }
    }

    #[test]
    fn a_press_at_the_next_note_cannot_hit_the_previous_note() {
        let map = sample_osu(4, 5.0, &[(1, 1000, None), (1, 1050, None)]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        let replay = replay(30000016, 0, &[(1, 1050, 1060)], [1, 0, 0, 0, 0, 1]);
        let result = reconstruct(&chart, &meta, &replay);
        assert_eq!(result.events[0].judgement, Judgement::from_index(MISS));
        assert_eq!(result.events[1].judgement, Judgement::from_index(0));
    }

    #[test]
    fn old_beatmap_offsets_shift_the_input_clock_too() {
        let map = sample_osu(4, 5.0, &[(1, 1000, None)]).replace("v14", "v4");
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        let replay = replay(30000016, 0, &[(1, 1000, 1060)], [1, 0, 0, 0, 0, 0]);
        let result = reconstruct(&chart, &meta, &replay);
        assert_eq!(result.events[0].hit_error_ms, Some(0.0));
        assert_eq!(result.inputs[0].time_ms, 1024);
    }

    #[test]
    fn lazer_rate_is_applied_before_the_floor() {
        let map = sample_osu(4, 5.0, &[(1, 1000, None)]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        for (mods, boundary, expected_window) in [(mods::DOUBLE_TIME, 29, 29.5), (mods::HALF_TIME, 14, 14.5)] {
            let replay = replay(30000016, mods, &[(1, 1000 + boundary, 1050)], [1, 0, 0, 0, 0, 0]);
            let result = reconstruct(&chart, &meta, &replay);
            assert_eq!(result.windows_ms[0], expected_window);
            assert_eq!(result.events[0].judgement, Judgement::from_index(0));
        }
    }

    #[test]
    fn stable_v2_keeps_late_meh_as_a_miss() {
        let map = sample_osu(4, 5.0, &[(1, 1000, Some(2000))]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        for (release, grade) in [(1800, MEH), (2200, MISS)] {
            let r = replay(20240101, mods::SCORE_V2, &[(1, 1000, release)], [1, 0, 0, 0, 0, 1]);
            assert_eq!(detect_rules(Some(&chart), &r), JudgeRules::StableV2);
            let result = reconstruct(&chart, &meta, &r);
            assert_eq!(result.events[1].judgement, Judgement::from_index(grade));
            if grade == MEH {
                assert!((result.accuracy - 100.0 * 355.0 / 610.0).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn lazer_classic_uses_adjusted_od_without_combining_holds() {
        let map = sample_osu(4, 5.0, &[(1, 1000, Some(2000))]);
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        let mut r = replay(30000016, 0, &[(1, 1017, 2000)], [1, 1, 0, 0, 0, 0]);
        r.lazer_score = Some(
            serde_json::from_str(
                r#"{
            "mods":[{"acronym":"CL"},{"acronym":"DA","settings":{"overall_difficulty":8}}],
            "statistics":{"perfect":1,"great":1},
            "maximum_statistics":{"perfect":2}
        }"#,
            )
            .unwrap(),
        );
        let result = reconstruct(&chart, &meta, &r);
        assert_eq!(result.windows_ms, [16.5, 40.5, 73.5, 103.5, 127.5, 164.5]);
        assert_eq!(result.events.len(), 2);
        assert_eq!(result.events[0].judgement, Judgement::from_index(1));
        assert_eq!(result.events[1].judgement, Judgement::from_index(0));
    }

    #[test]
    fn maximum_statistics_distinguish_failed_lazer_scores_from_legacy_reexports() {
        let map = sample_osu(4, 5.0, &[(1, 1000, Some(2000)), (2, 2500, None)]);
        let (chart, _) = parse_beatmap(map.as_bytes()).unwrap();
        let mut r = replay(30000016, 0, &[], [2, 0, 0, 0, 0, 0]);
        assert_eq!(detect_rules(Some(&chart), &r), JudgeRules::Lazer);
        r.lazer_score = Some(
            serde_json::from_str(
                r#"{
            "mods":[{"acronym":"CL"}],
            "statistics":{"perfect":2},
            "maximum_statistics":{"perfect":3,"ignore_hit":1}
        }"#,
            )
            .unwrap(),
        );
        assert_eq!(detect_rules(Some(&chart), &r), JudgeRules::Lazer);
        r.lazer_score.as_mut().unwrap().maximum_statistics = serde_json::from_str(r#"{"perfect":2,"legacy_combo_increase":11}"#).unwrap();
        assert_eq!(detect_rules(Some(&chart), &r), JudgeRules::Stable);
    }

    #[test]
    fn fractional_timestamps_affect_lazer_window_boundaries() {
        let map = sample_osu(4, 5.0, &[(1, 1000, None)]).replace(",1000,", ",999.4,");
        let (chart, meta) = parse_beatmap(map.as_bytes()).unwrap();
        let r = replay(30000016, 0, &[(1, 1019, 1050)], [0, 1, 0, 0, 0, 0]);
        let result = reconstruct(&chart, &meta, &r);
        assert_eq!(result.events[0].judgement, Judgement::from_index(1));
        assert!((result.events[0].hit_error_ms.unwrap() - 19.6).abs() < 1e-9);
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
        // The +120 ms tap is beyond stable's late OK window (103 ms).
        let r = replay(20240101, 0, &[(1, 990, 1050), (4, 1030, 1080), (7, 1440, 1480), (6, 2620, 2680)], [1, 1, 1, 0, 0, 2]);
        let rec = reconstruct(&chart, &meta, &r);
        assert_eq!(rec.counts.as_array(), [1, 1, 1, 0, 0, 2]);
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
        assert_eq!(detect_rules(Some(&chart), &r), JudgeRules::Lazer);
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
