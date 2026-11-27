//! Deterministic replay reconstruction.
//!
//! A faithful port of `Quaver.API/Replays/Virtual/VirtualReplayPlayer.cs` and the
//! judgement/score/accuracy parts of `ScoreProcessorKeys.cs` (MPL-2.0, Quaver Team).
//! The quirks of the original (deferred removals, LN-miss rounding, mine timing)
//! are kept on purpose: the goal is to reproduce the game's own result exactly.
//! Health/failing is not simulated (noted in validation when it could matter).

use super::mods;
use super::qr::QuaverReplay;
use crate::model::*;

pub const STANDARD_WINDOWS: [f32; 6] = [18.0, 43.0, 76.0, 106.0, 127.0, 164.0];
const RELEASE_MULT: f32 = 1.5;
/// Standard* windows: holding an LN past its release window gives Good.
const LN_MISS_JUDGEMENT: usize = 3;
const SCORE_WEIGHT: [i64; 6] = [100, 50, 25, 10, 5, 0];
const ACC_WEIGHT: [f32; 6] = [100.0, 98.25, 65.0, 25.0, -100.0, -50.0];
const GHOST: usize = 6;
/// Max fraction of differing judgements for an `Approximate` (still usable, flagged) result.
pub const APPROX_TOLERANCE: f64 = 0.005;
/// Replay frames store integer ms while the game judges with sub-ms audio time,
/// so an input within ~1 ms of a window edge can flip. Allow up to this many flips.
pub const APPROX_MAX_ABS: u32 = 2;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Reconstruction {
    pub rate: f64,
    pub windows_ms: [f32; 6],
    pub events: Vec<JudgedEvent>,
    pub inputs: Vec<InputEvent>,
    pub counts: JudgementCounts,
    pub accuracy: f64,
    pub max_combo: u32,
    pub score: i64,
    pub validation: Validation,
    /// The chart after replay mods were applied (lanes/LNs as played).
    pub played_notes: Vec<ChartNote>,
    /// Song time at which a failed/quit play stopped being judged.
    pub ended_early_at_ms: Option<i32>,
}

struct Proc {
    w: [f32; 6],
    counts: [u32; 6],
    combo: u32,
    max_combo: u32,
    mult_count: i64,
    score_count: i64,
    summed_score: i64,
    /// (max_combo, score_count) after each counted judgement.
    history: Vec<(u32, i64)>,
}

impl Proc {
    fn judge(&self, hit_difference: i32, release: bool) -> usize {
        let abs = hit_difference.unsigned_abs() as f32;
        for i in 0..6 {
            if release && i == 5 {
                break;
            }
            let window = if release { self.w[i] * RELEASE_MULT } else { self.w[i] };
            if abs > window {
                continue;
            }
            if release && hit_difference < 0 && i > LN_MISS_JUDGEMENT {
                return LN_MISS_JUDGEMENT;
            }
            if release && i == 4 && LN_MISS_JUDGEMENT < 4 {
                return 3;
            }
            return i;
        }
        GHOST
    }

    fn count(&mut self, j: usize, is_mine: bool) {
        self.counts[j] += 1;
        if j < 5 {
            if j == 3 {
                self.mult_count -= 10;
            } else {
                self.mult_count += 1;
            }
            if !is_mine {
                self.combo += 1;
            }
            self.max_combo = self.max_combo.max(self.combo);
        } else {
            self.mult_count -= 20;
            self.combo = 0;
        }
        self.mult_count = self.mult_count.clamp(0, 150);
        let idx = self.mult_count / 10;
        self.score_count += SCORE_WEIGHT[j] + idx * 10;
        self.history.push((self.max_combo, self.score_count));
    }

    fn accuracy(&self) -> f32 {
        let total: u32 = self.counts.iter().sum();
        if total == 0 {
            return 0.0;
        }
        let mut acc = 0f32;
        for i in 0..6 {
            acc += self.counts[i] as f32 * ACC_WEIGHT[i];
        }
        (acc / (total as f32 * 100.0)).max(0.0) * 100.0
    }

    fn score(&self) -> i64 {
        if self.summed_score == 0 {
            return 0;
        }
        (1_000_000f64 * (self.score_count as f64 / self.summed_score as f64)) as i64
    }
}

fn summed_score(total_judgements: i64, mine_count: i64) -> i64 {
    let max_mult = 150;
    let mut s = 0i64;
    let mut i = 1;
    while i <= total_judgements - mine_count && i < max_mult {
        s += 100 + 10 * (i / 10);
        i += 1;
    }
    if total_judgements >= max_mult {
        s += (total_judgements - (max_mult - 1)) * (100 + max_mult);
    }
    s
}

fn lanes_of(keys: u32) -> Vec<usize> {
    (0..12).filter(|i| keys & (1 << i) != 0).collect()
}

fn ev(
    n: &ChartNote,
    kind: EventKind,
    target: i32,
    input: Option<i32>,
    j: usize,
    hd: Option<i32>,
    rate: f64,
    miss: Option<MissKind>,
) -> JudgedEvent {
    JudgedEvent {
        note_index: n.index,
        lane: n.lane,
        kind,
        target_ms: target,
        input_ms: input,
        judgement: Judgement::from_index(j),
        game_hit_difference: hd,
        hit_error_ms: hd.map(|d| if d == 0 { 0.0 } else { -(d as f64) / rate }),
        miss_kind: miss,
    }
}

pub fn reconstruct(chart: &Chart, replay: &QuaverReplay) -> Reconstruction {
    let rate = mods::rate_from_mods(replay.mods);
    let unsupported = mods::unsupported_mods(replay.mods, replay.randomize_seed);
    let notes = mods::apply_mods(chart, replay.mods);
    let rate32 = rate as f32;
    let w = STANDARD_WINDOWS.map(|x| x * rate32);
    let total_judgements: i64 = notes
        .iter()
        .map(|n| if n.is_long() && !n.is_mine { 2 } else { 1 })
        .sum();
    let mine_count = notes.iter().filter(|n| n.is_mine).count() as i64;
    let mut p = Proc {
        w,
        counts: [0; 6],
        combo: 0,
        max_combo: 0,
        mult_count: 0,
        score_count: 0,
        summed_score: summed_score(total_judgements, mine_count),
        history: Vec::new(),
    };

    let mut active: Vec<usize> = notes.iter().filter(|n| !n.is_mine).map(|n| n.index).collect();
    let mut mines: Vec<usize> = notes.iter().filter(|n| n.is_mine).map(|n| n.index).collect();
    let mut held: Vec<usize> = Vec::new();
    let mut events: Vec<JudgedEvent> = Vec::new();
    let base_keys = chart.key_count - u8::from(chart.has_scratch);
    let frames = &replay.frames;
    let okay = w[4];
    let marv = w[0];

    for fi in 0..frames.len() {
        let time = frames[fi].time;
        let cur = lanes_of(frames[fi].keys);
        let prev = if fi > 0 { lanes_of(frames[fi - 1].keys) } else { Vec::new() };
        let prev_time = if fi > 0 { frames[fi - 1].time } else { time };

        // ---- HandleKeyPressesInFrame ----
        let mut rm_active: Vec<usize> = Vec::new();
        let mut rm_held: Vec<usize> = Vec::new();
        let mut rm_mines: Vec<usize> = Vec::new();

        for &lane in &prev {
            for &mi in &mines {
                let m = &notes[mi];
                let end = m.end_ms.unwrap_or(m.start_ms);
                if m.lane as usize == lane + 1
                    && (end as f32 + marv) > prev_time as f32
                    && time as f32 >= m.start_ms as f32 - marv
                {
                    let hd = if m.start_ms as f32 - marv > prev_time as f32 {
                        marv as i32
                    } else {
                        m.start_ms - prev_time
                    };
                    p.count(5, true);
                    events.push(ev(m, EventKind::Mine, m.start_ms, Some(time), 5, Some(hd), rate, None));
                    rm_mines.push(mi);
                }
            }
        }

        let mut diffs: Vec<usize> = cur.iter().filter(|k| !prev.contains(k)).copied().collect();
        diffs.extend(prev.iter().filter(|k| !cur.contains(k)).copied());

        for key in diffs {
            let mut input_lane = key;
            if chart.has_scratch && key + 1 == base_keys as usize + 2 {
                input_lane -= 1;
            }
            let lane1 = (input_lane + 1) as u8;
            if cur.contains(&key) {
                let Some(pos) = active.iter().position(|&ni| {
                    notes[ni].lane == lane1 && (notes[ni].start_ms - time) as f32 > -okay
                }) else {
                    continue;
                };
                let ni = active[pos];
                let n = &notes[ni];
                let hd = n.start_ms - time;
                let j = p.judge(hd, false);
                if j == GHOST {
                    continue;
                }
                p.count(j, false);
                if j == 5 {
                    events.push(ev(n, EventKind::Head, n.start_ms, Some(time), 5, Some(hd), rate, Some(MissKind::EarlyPress)));
                    if let Some(end) = n.end_ms {
                        p.count(5, false);
                        events.push(ev(n, EventKind::Release, end, None, 5, None, rate, Some(MissKind::EarlyPress)));
                    }
                } else {
                    events.push(ev(n, EventKind::Head, n.start_ms, Some(time), j, Some(hd), rate, None));
                    if n.is_long() {
                        held.push(ni);
                    }
                }
                rm_active.push(ni);
            } else if prev.contains(&key) {
                for &hi in &held {
                    let n = &notes[hi];
                    if n.lane != lane1 {
                        continue;
                    }
                    let end = n.end_ms.unwrap_or(n.start_ms);
                    let hd = end - time;
                    let j = p.judge(hd, true);
                    if j != GHOST && j != 5 {
                        p.count(j, false);
                        events.push(ev(n, EventKind::Release, end, Some(time), j, Some(hd), rate, None));
                    } else {
                        p.count(5, false);
                        let mk = if hd > 0 { MissKind::EarlyRelease } else { MissKind::HeldTooLong };
                        events.push(ev(n, EventKind::Release, end, Some(time), 5, Some(hd), rate, Some(mk)));
                    }
                    rm_held.push(hi);
                }
            }
        }
        remove_all(&mut active, &rm_active);
        remove_all(&mut held, &rm_held);
        remove_all(&mut mines, &rm_mines);

        // ---- HandleMissedLongNoteReleases ----
        let mut rm_held: Vec<usize> = Vec::new();
        for &hi in &held {
            let n = &notes[hi];
            let end = n.end_ms.unwrap_or(n.start_ms);
            if !(time as f32 > end as f32 + okay * RELEASE_MULT) {
                continue;
            }
            p.count(LN_MISS_JUDGEMENT, false);
            events.push(ev(n, EventKind::Release, end, None, LN_MISS_JUDGEMENT, None, rate, Some(MissKind::HeldTooLong)));
            rm_held.push(hi);
        }
        remove_all(&mut held, &rm_held);

        // ---- HandleMissedHitObjects ----
        let mut rm_active: Vec<usize> = Vec::new();
        for &ni in &active {
            let n = &notes[ni];
            if time as f32 > n.start_ms as f32 + okay {
                p.count(5, false);
                events.push(ev(n, EventKind::Head, n.start_ms, None, 5, None, rate, Some(MissKind::NoInput)));
                if let Some(end) = n.end_ms {
                    p.count(5, false);
                    events.push(ev(n, EventKind::Release, end, None, 5, None, rate, Some(MissKind::NoInput)));
                }
                rm_active.push(ni);
            } else {
                break;
            }
        }
        let mut rm_mines: Vec<usize> = Vec::new();
        for &mi in &mines {
            let m = &notes[mi];
            let end = m.end_ms.unwrap_or(m.start_ms);
            if time as f32 > end as f32 + marv {
                rm_mines.push(mi);
            } else if (time as f32) < m.start_ms as f32 - marv {
                break;
            }
        }
        remove_all(&mut active, &rm_active);
        remove_all(&mut mines, &rm_mines);
    }

    // ---- ExtendWithRemainingHitObjects ----
    let mut held_sorted = held.clone();
    held_sorted.sort_by_key(|&i| notes[i].end_ms.unwrap_or(0));
    for hi in held_sorted {
        let n = &notes[hi];
        p.count(LN_MISS_JUDGEMENT, false);
        events.push(ev(n, EventKind::Release, n.end_ms.unwrap_or(n.start_ms), None, LN_MISS_JUDGEMENT, None, rate, Some(MissKind::HeldTooLong)));
    }
    for ni in active {
        let n = &notes[ni];
        p.count(5, false);
        events.push(ev(n, EventKind::Head, n.start_ms, None, 5, None, rate, Some(MissKind::NoInput)));
        if let Some(end) = n.end_ms {
            p.count(5, false);
            events.push(ev(n, EventKind::Release, end, None, 5, None, rate, Some(MissKind::NoInput)));
        }
    }

    // Events were pushed in exactly the order judgements were counted.
    // A failed/quit play stops counting early: keep only the judged prefix.
    let recorded_total = [replay.count_marv, replay.count_perf, replay.count_great, replay.count_good, replay.count_okay, replay.count_miss]
        .iter().map(|c| (*c).max(0) as usize).sum::<usize>();
    let mut ended_early_at_ms: Option<i32> = None;
    let recorded_exceeds_rebuilt = recorded_total > events.len();
    if recorded_total == 0 && !events.is_empty() {
        ended_early_at_ms = Some(0);
        events.clear();
        p.counts = [0u32; 6];
        p.max_combo = 0;
        p.score_count = 0;
    } else if recorded_total < events.len() && recorded_total > 0 {
        let last = &events[recorded_total - 1];
        ended_early_at_ms = Some(last.input_ms.unwrap_or(last.target_ms));
        events.truncate(recorded_total);
        let mut c = [0u32; 6];
        for e in &events { c[e.judgement as usize] += 1; }
        p.counts = c;
        let (mc, sc) = p.history[recorded_total - 1];
        p.max_combo = mc;
        p.score_count = sc;
    }
    events.sort_by_key(|e| (e.target_ms, e.lane, e.kind as u8));

    let mut counts = JudgementCounts::default();
    for (i, c) in p.counts.iter().enumerate() {
        for _ in 0..*c {
            counts.add(Judgement::from_index(i));
        }
    }
    let recorded = JudgementCounts {
        marv: replay.count_marv.max(0) as u32,
        perf: replay.count_perf.max(0) as u32,
        great: replay.count_great.max(0) as u32,
        good: replay.count_good.max(0) as u32,
        okay: replay.count_okay.max(0) as u32,
        miss: replay.count_miss.max(0) as u32,
    };
    let accuracy = p.accuracy() as f64;
    let score = p.score();
    let mut notes_out: Vec<String> = Vec::new();
    let differing: u32 = recorded
        .as_array()
        .iter()
        .zip(counts.as_array())
        .map(|(a, b)| a.abs_diff(b))
        .sum::<u32>()
        .div_ceil(2);
    let total = recorded.total().max(1);
    if recorded_total == 0 {
        notes_out.push("Play ended before any object was judged (0 judgements recorded).".into());
    } else if let Some(t) = ended_early_at_ms {
        notes_out.push(format!(
            "Play ended early (failed or quit) at {:.1}s; only the {} judged objects are analysed.",
            t as f64 / 1000.0,
            recorded.total()
        ));
    }
    if recorded_exceeds_rebuilt {
        notes_out.push(format!(
            "Replay recorded {} judgements, more than the {} objects in the chart.",
            recorded_total,
            events.len()
        ));
    }
    let score_matches = score == replay.score as i64;
    let acc_matches = (accuracy - replay.accuracy as f64).abs() <= 0.02;
    let status = if !unsupported.is_empty() {
        notes_out.push(format!("Unsupported mods for reconstruction: {}", unsupported.join(", ")));
        ValidationStatus::Unsupported
    } else if recorded_total == 0 || recorded_exceeds_rebuilt {
        ValidationStatus::Mismatch
    } else if differing == 0 && p.max_combo == replay.max_combo.max(0) as u32 && score_matches && acc_matches {
        ValidationStatus::Verified
    } else if differing <= APPROX_MAX_ABS || differing as f64 / total as f64 <= APPROX_TOLERANCE {
        if differing == 0 {
            notes_out.push(format!(
                "Judgement counts match, but combo/score/accuracy differ slightly (combo {}/{}, score {}/{}, acc {:.2}/{:.2}).",
                p.max_combo, replay.max_combo.max(0), score, replay.score, accuracy, replay.accuracy
            ));
        } else {
            notes_out.push(format!(
                "{differing} of {total} judgements differ from the game's record ({:.2}%).",
                100.0 * differing as f64 / total as f64
            ));
        }
        ValidationStatus::Approximate
    } else {
        notes_out.push(format!("{differing} of {total} judgements differ from the game's record."));
        ValidationStatus::Mismatch
    };
    if replay.malformed_frames > 0 {
        notes_out.push(format!("{} malformed replay frames were skipped", replay.malformed_frames));
    }
    if replay.pause_count > 0 {
        notes_out.push(format!("Play was paused {} time(s); timing around pauses may be atypical", replay.pause_count));
    }

    Reconstruction {
        rate,
        windows_ms: w,
        inputs: replay.input_events(),
        validation: Validation {
            status,
            recorded,
            reconstructed: counts.clone(),
            recorded_accuracy: replay.accuracy as f64,
            reconstructed_accuracy: accuracy,
            recorded_max_combo: replay.max_combo.max(0) as u32,
            reconstructed_max_combo: p.max_combo,
            recorded_score: replay.score as i64,
            reconstructed_score: score,
            notes: notes_out,
        },
        events,
        counts,
        accuracy,
        max_combo: p.max_combo,
        score,
        played_notes: notes,
        ended_early_at_ms,
    }
}

fn remove_all(list: &mut Vec<usize>, rm: &[usize]) {
    for r in rm {
        if let Some(pos) = list.iter().position(|x| x == r) {
            list.remove(pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quaver::qr::ReplayFrame;

    fn mk_chart(keys: u8, has_scratch: bool, notes: Vec<ChartNote>) -> Chart {
        Chart {
            game: Game::Quaver,
            hash: "h".into(),
            title: "T".into(),
            artist: "A".into(),
            creator: "C".into(),
            difficulty_name: "D".into(),
            key_count: keys,
            has_scratch,
            audio_file: None,
            background_file: None,
            notes,
            timing_points: vec![TimingPoint { start_ms: 0.0, bpm: 120.0 }],
            map_id: None,
            mapset_id: None,
        }
    }

    fn mk_replay(mods: i64, seed: i32, frames: Vec<ReplayFrame>, counts: [i32; 6], max_combo: i32, score: i32, accuracy: f32) -> QuaverReplay {
        QuaverReplay {
            version: "0.0.3".into(),
            map_md5: "h".into(),
            replay_md5: "r".into(),
            player_name: "p".into(),
            time_played: 0,
            mode: 1,
            mods,
            score,
            accuracy,
            max_combo,
            count_marv: counts[0],
            count_perf: counts[1],
            count_great: counts[2],
            count_good: counts[3],
            count_okay: counts[4],
            count_miss: counts[5],
            count_mine_hit: 0,
            pause_count: 0,
            randomize_seed: seed,
            frames,
            malformed_frames: 0,
        }
    }

    #[test]
    fn zero_recorded_judgements_truncates_and_marks_mismatch() {
        let c = mk_chart(4, false, vec![
            ChartNote { index: 0, start_ms: 1000, end_ms: None, lane: 1, is_mine: false },
            ChartNote { index: 1, start_ms: 1500, end_ms: None, lane: 2, is_mine: false },
        ]);
        let r = mk_replay(0, -1, vec![], [0, 0, 0, 0, 0, 0], 0, 0, 0.0);
        let rec = reconstruct(&c, &r);
        assert!(rec.events.is_empty());
        assert_eq!(rec.validation.status, ValidationStatus::Mismatch);
        assert!(rec.validation.notes.iter().any(|n| n.contains("0 judgements")));
    }

    #[test]
    fn exact_zero_hit_difference_produces_positive_zero_not_neg_zero() {
        let c = mk_chart(4, false, vec![
            ChartNote { index: 0, start_ms: 1000, end_ms: None, lane: 1, is_mine: false },
        ]);
        let r = mk_replay(0, -1, vec![ReplayFrame { time: 1000, keys: 1 }, ReplayFrame { time: 1050, keys: 0 }], [1, 0, 0, 0, 0, 0], 1, 1_000_000, 100.0);
        let rec = reconstruct(&c, &r);
        let err = rec.events[0].hit_error_ms.unwrap();
        assert_eq!(err, 0.0);
        assert!(!err.is_sign_negative(), "must not emit -0.0");
        assert_eq!(rec.validation.status, ValidationStatus::Verified);
    }

    #[test]
    fn score_mismatch_downgrades_verified_to_approximate() {
        let c = mk_chart(4, false, vec![
            ChartNote { index: 0, start_ms: 1000, end_ms: None, lane: 1, is_mine: false },
        ]);
        let r = mk_replay(0, -1, vec![ReplayFrame { time: 1000, keys: 1 }], [1, 0, 0, 0, 0, 0], 1, 500_000, 100.0);
        let rec = reconstruct(&c, &r);
        assert_eq!(rec.validation.status, ValidationStatus::Approximate);
    }

    #[test]
    fn seven_k_mirror_rate_mines_and_randomize_handling() {
        let c = mk_chart(7, false, vec![
            ChartNote { index: 0, start_ms: 1000, end_ms: None, lane: 1, is_mine: false }, // mirrors to lane 7
            ChartNote { index: 1, start_ms: 2000, end_ms: None, lane: 2, is_mine: true },  // removed by NoMines
        ]);
        // Mirror (1<<31) | NoMines (1<<45) | 1.5x (1<<10)
        let mods = (1i64 << 31) | (1i64 << 45) | (1i64 << 10);
        let r = mk_replay(mods, -1, vec![ReplayFrame { time: 1015, keys: 1 << 6 }], [1, 0, 0, 0, 0, 0], 1, 1_000_000, 100.0);
        let rec = reconstruct(&c, &r);
        assert_eq!(rec.rate, 1.5);
        assert_eq!(rec.played_notes.len(), 1);
        assert_eq!(rec.played_notes[0].lane, 7);
        assert_eq!(rec.validation.status, ValidationStatus::Verified);
        // Real error = (1015 - 1000) / 1.5 = +10.0 ms
        assert!((rec.events[0].hit_error_ms.unwrap() - 10.0).abs() < 1e-6);

        // Randomize with seed >= 0 is Unsupported; seed == -1 is ignored (matches Quaver.API).
        let r_unsup = mk_replay(1i64 << 23, 42, vec![ReplayFrame { time: 1000, keys: 1 }], [1, 0, 0, 0, 0, 0], 1, 1_000_000, 100.0);
        assert_eq!(reconstruct(&c, &r_unsup).validation.status, ValidationStatus::Unsupported);
    }
}
