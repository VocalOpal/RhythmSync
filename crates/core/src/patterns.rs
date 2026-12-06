//! Deterministic VSRG pattern classification for key-based (4K/7K/mania-style) charts.
//!
//! Covers standard VSRG glossary patterns (Streams, Jumpstreams, Handstreams, Broken Streams,
//! Minijacks, Longjacks, Chordjacks, One-Hand & Split Trills, Jumptrills, Staircases, Rolls,
//! Running Man, Anchors, Gallops, Flams/Grace Notes, LN Hold+Tap, Same-Hand Hold+Tap,
//! LN Shields, Reverse Shields, Dense Bursts, and Density Jumps).
//!
//! Every rule is explicit and documented so every tag can be explained in the UI.
//! All gaps are in *real* milliseconds (song time / rate), so a chart played
//! at 1.2x is classified by what the player actually experienced.

use crate::model::ChartNote;
use serde::{Deserialize, Serialize};

pub mod tag {
    pub const CHORD: u32 = 1 << 0;
    pub const JACK: u32 = 1 << 1;
    pub const STREAM: u32 = 1 << 2;
    pub const JUMPSTREAM: u32 = 1 << 3;
    pub const TRILL: u32 = 1 << 4;
    pub const JUMPTRILL: u32 = 1 << 5;
    pub const STAIRCASE: u32 = 1 << 6;
    pub const CROSS_LANE: u32 = 1 << 7;
    pub const LONG_NOTE: u32 = 1 << 8;
    pub const DENSE_BURST: u32 = 1 << 9;
    pub const DENSITY_JUMP: u32 = 1 << 10;
    // Extended VSRG glossary tags (analysis/3)
    pub const HANDSTREAM: u32 = 1 << 11;
    pub const HOLD_AND_TAP: u32 = 1 << 12;
    pub const SAME_HAND_LN: u32 = 1 << 13;
    pub const HAND_CHORD: u32 = 1 << 14;
    pub const MINIJACK: u32 = 1 << 15;
    pub const LONGJACK: u32 = 1 << 16;
    pub const CHORDJACK: u32 = 1 << 17;
    pub const ONE_HAND_TRILL: u32 = 1 << 18;
    pub const SPLIT_TRILL: u32 = 1 << 19;
    pub const ROLL: u32 = 1 << 20;
    pub const RUNNING_MAN: u32 = 1 << 21;
    pub const ANCHOR: u32 = 1 << 22;
    pub const GALLOP: u32 = 1 << 23;
    pub const FLAM: u32 = 1 << 24;
    pub const BROKEN_STREAM: u32 = 1 << 25;
    pub const SHIELD: u32 = 1 << 26;
    pub const REVERSE_SHIELD: u32 = 1 << 27;
    // osu!mania wiki refinements (analysis/4)
    pub const INVERSE_LN: u32 = 1 << 28;
    pub const SPLIT_CHORDTRILL: u32 = 1 << 29;
}

#[derive(Debug, Clone, Copy)]
pub struct TagMeta {
    pub bit: u32,
    pub key: &'static str,
    pub label: &'static str,
    pub rule: &'static str,
    pub tier: &'static str,     // "core" | "advanced"
    pub category: &'static str, // "Streams" | "Jacks" | "Long Notes" | "Tech" | "Density"
}

pub const TAG_META: [TagMeta; 30] = [
    // ---- Core patterns (shown at a glance) ----
    TagMeta { bit: tag::CHORD, key: "chord", label: "Chords", rule: "2+ notes pressed at the same time (jumps, hands, quads)", tier: "core", category: "Density" },
    TagMeta { bit: tag::JACK, key: "jack", label: "Jacks", rule: "Same lane repeated from the previous row, gap <= 300 ms", tier: "core", category: "Jacks" },
    TagMeta { bit: tag::STREAM, key: "stream", label: "Single streams", rule: "8+ consecutive single notes, gaps <= 180 ms, no jacks", tier: "core", category: "Streams" },
    TagMeta { bit: tag::JUMPSTREAM, key: "jumpstream", label: "Jumpstreams", rule: "Fast stream (8+ rows, <= 180 ms) with regular 2-note jumps (>= 2 rows & >= 15%)", tier: "core", category: "Streams" },
    TagMeta { bit: tag::HANDSTREAM, key: "handstream", label: "Handstreams", rule: "Fast stream (8+ rows, <= 180 ms) with regular wide chords (>= 2 rows & >= 12%)", tier: "core", category: "Streams" },
    TagMeta { bit: tag::TRILL, key: "trill", label: "Trills", rule: "4+ single notes alternating between two lanes, gaps <= 200 ms", tier: "core", category: "Tech" },
    TagMeta { bit: tag::STAIRCASE, key: "staircase", label: "Staircases", rule: "4+ single notes stepping one lane at a time in one direction, gaps <= 200 ms", tier: "core", category: "Tech" },
    TagMeta { bit: tag::LONG_NOTE, key: "long_note", label: "Long-note heads", rule: "Head of a long note (noodle)", tier: "core", category: "Long Notes" },
    TagMeta { bit: tag::HOLD_AND_TAP, key: "hold_and_tap", label: "Hold + tap", rule: "Tap note played while holding a long note on another lane", tier: "core", category: "Long Notes" },
    TagMeta { bit: tag::SAME_HAND_LN, key: "same_hand_ln", label: "Same-hand hold + tap", rule: "Tap note played while holding an LN on the same hand (finger independence)", tier: "core", category: "Long Notes" },
    // ---- Advanced VSRG glossary sub-patterns (pop-down) ----
    TagMeta { bit: tag::MINIJACK, key: "minijack", label: "Minijacks", rule: "Short 2–3 note same-lane burst, gaps <= 250 ms", tier: "advanced", category: "Jacks" },
    TagMeta { bit: tag::LONGJACK, key: "longjack", label: "Longjacks / vibro", rule: "Sustained 4+ note same-lane jack run, gaps <= 250 ms", tier: "advanced", category: "Jacks" },
    TagMeta { bit: tag::CHORDJACK, key: "chordjack", label: "Chordjacks / jumpjacks", rule: "3+ consecutive chords (<= 260 ms) sharing repeating lanes", tier: "advanced", category: "Jacks" },
    TagMeta { bit: tag::HAND_CHORD, key: "hand_chord", label: "Hands & quads", rule: "Simultaneous notes at least as wide as a hand (minimum 3)", tier: "advanced", category: "Density" },
    TagMeta { bit: tag::ONE_HAND_TRILL, key: "one_hand_trill", label: "One-handed trills", rule: "Single-note trill confined to one hand (e.g. lanes 1–2 or 3–4)", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::SPLIT_TRILL, key: "split_trill", label: "Two-handed trills", rule: "Single-note trill alternating between left and right hands", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::JUMPTRILL, key: "jumptrill", label: "Jumptrills", rule: "4+ rows alternating between two one-handed 2-note jumps (e.g. 12↔34), gaps <= 200 ms", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::SPLIT_CHORDTRILL, key: "split_chordtrill", label: "Split trills (chordtrills)", rule: "4+ rows alternating between two split-hand 2-note chords (e.g. 13↔24), gaps <= 200 ms", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::ROLL, key: "roll", label: "Rolls", rule: "5+ single notes rolling across adjacent lanes and reversing direction (<= 200 ms)", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::RUNNING_MAN, key: "running_man", label: "Running man", rule: "6+ alternating single notes where one anchor lane repeats every other row while other lanes vary", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::ANCHOR, key: "anchor", label: "Anchors", rule: "One lane repeats 4+ times at steady intervals (<= 320 ms) while other lanes play around it", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::GALLOP, key: "gallop", label: "Gallops", rule: "4+ rows with uneven short–long rhythmic spacing (short <= 140 ms, long >= 1.65x short)", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::FLAM, key: "flam", label: "Flams / grace notes", rule: "Near-simultaneous notes on different lanes separated by a 15–65 ms grace gap", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::BROKEN_STREAM, key: "broken_stream", label: "Broken streams", rule: "Fast stream interrupted by a short syncopated pause (1.5x–2.8x step) before resuming", tier: "advanced", category: "Streams" },
    TagMeta { bit: tag::SHIELD, key: "shield", label: "LN shields", rule: "Same-lane tap immediately leading into an LN head (gap <= 200 ms)", tier: "advanced", category: "Long Notes" },
    TagMeta { bit: tag::REVERSE_SHIELD, key: "reverse_shield", label: "LN reverse shields", rule: "Same-lane tap landing <= 200 ms after an LN tail release", tier: "advanced", category: "Long Notes" },
    TagMeta { bit: tag::INVERSE_LN, key: "inverse_ln", label: "Inverse LNs", rule: "Long note extending right up to the next note in the same lane (tail gap <= 180 ms)", tier: "advanced", category: "Long Notes" },
    TagMeta { bit: tag::CROSS_LANE, key: "cross_lane", label: "Wide jumps", rule: "Single note jumping across the playfield from the previous single note, gap <= 200 ms", tier: "advanced", category: "Tech" },
    TagMeta { bit: tag::DENSE_BURST, key: "dense_burst", label: "Dense bursts", rule: "Local density >= 1.5x the chart's median and >= 6 notes/s", tier: "advanced", category: "Density" },
    TagMeta { bit: tag::DENSITY_JUMP, key: "density_jump", label: "Sudden density jumps", rule: "Next 2 s is at least twice as dense as the previous 2 s (>= 4 notes/s)", tier: "advanced", category: "Density" },
];

/// Backwards-compatible tuple view `(bit, key, label, rule)`.
pub const TAGS: [(u32, &str, &str, &str); 30] = {
    let mut out = [(0u32, "", "", ""); 30];
    let mut i = 0;
    while i < 30 {
        let t = TAG_META[i];
        out[i] = (t.bit, t.key, t.label, t.rule);
        i += 1;
    }
    out
};

/// Map a 1-based lane to hand: 0 = left, 1 = right, 2 = center lane on odd key modes.
pub fn hand_of(lane: u8, key_count: u8) -> u8 {
    let k = key_count;
    if k % 2 == 1 && lane == (k / 2) + 1 {
        2
    } else if lane <= k / 2 {
        0
    } else {
        1
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteContext {
    pub note_index: usize,
    pub tags: u32,
    pub row_size: u8,
    /// Notes per real second in a ±1 s window.
    pub local_nps: f64,
    /// Real ms since the previous row (None for the first row).
    pub gap_prev_row_ms: Option<f64>,
    /// Real ms since the previous note in the same lane.
    pub gap_same_lane_ms: Option<f64>,
    /// 0..1 position within the chart.
    pub position: f64,
    /// Long-note hold duration in real ms.
    pub ln_duration_ms: Option<f64>,
}

const JACK_GAP: f64 = 300.0;
const FAST_JACK_GAP: f64 = 250.0;
const CHORDJACK_GAP: f64 = 260.0;
const STREAM_GAP: f64 = 180.0;
const FAST_GAP: f64 = 200.0;

/// Classify playable notes. `notes` must be sorted by start time (as charts are).
/// Returns contexts indexed by `note.index` (mines get an empty context).
pub fn classify(notes: &[ChartNote], key_count: u8, rate: f64) -> Vec<NoteContext> {
    let hand_width = usize::from(key_count / 2).max(3);
    let bridge_width = usize::from(key_count).clamp(2, 4);
    let rate = if rate > 0.0 { rate } else { 1.0 };
    let n_total = notes.iter().map(|n| n.index + 1).max().unwrap_or(0);
    let playable: Vec<&ChartNote> = notes.iter().filter(|n| !n.is_mine).collect();
    let first = playable.first().map(|n| n.start_ms).unwrap_or(0) as f64;
    let last = playable.last().map(|n| n.start_ms).unwrap_or(0) as f64;
    let span = (last - first).max(1.0);

    let mut ctx: Vec<NoteContext> = (0..n_total)
        .map(|i| NoteContext {
            note_index: i,
            tags: 0,
            row_size: 0,
            local_nps: 0.0,
            gap_prev_row_ms: None,
            gap_same_lane_ms: None,
            position: 0.0,
            ln_duration_ms: None,
        })
        .collect();

    // Rows: notes sharing a start time.
    let mut rows: Vec<Vec<&ChartNote>> = Vec::new();
    for n in &playable {
        match rows.last_mut() {
            Some(r) if r[0].start_ms == n.start_ms => r.push(n),
            _ => rows.push(vec![n]),
        }
    }
    let times: Vec<f64> = playable.iter().map(|n| n.start_ms as f64).collect();
    let win = 1000.0 * rate; // ±1 real second, in song ms
    let count_in = |a: f64, b: f64| -> usize {
        let lo = times.partition_point(|t| *t < a);
        let hi = times.partition_point(|t| *t < b);
        hi - lo
    };

    // Active long-note spans (lane, start_ms, end_ms) for Hold+Tap, Same-Hand LN, Shield, Reverse Shield.
    let lns: Vec<(u8, i32, i32, usize)> = playable
        .iter()
        .filter_map(|n| n.end_ms.map(|e| (n.lane, n.start_ms, e, n.index)))
        .collect();

    let mut last_in_lane: Vec<Option<(f64, Option<i32>, usize)>> = vec![None; key_count as usize + 2];
    for (ri, row) in rows.iter().enumerate() {
        let t = row[0].start_ms as f64;
        let t_i32 = row[0].start_ms;
        let gap = (ri > 0).then(|| (t - rows[ri - 1][0].start_ms as f64) / rate);
        let nps = count_in(t - win, t + win) as f64 / 2.0;

        // Flam / grace note: tiny gap (15–65 ms) between consecutive rows on different lanes.
        if let Some(g) = gap {
            if (15.0..=65.0).contains(&g) {
                let prev_lanes: Vec<u8> = rows[ri - 1].iter().map(|n| n.lane).collect();
                let cur_lanes: Vec<u8> = row.iter().map(|n| n.lane).collect();
                if cur_lanes.iter().all(|l| !prev_lanes.contains(l)) {
                    for n in row {
                        ctx[n.index].tags |= tag::FLAM;
                    }
                    for n in &rows[ri - 1] {
                        ctx[n.index].tags |= tag::FLAM;
                    }
                }
            }
        }

        for n in row {
            let c = &mut ctx[n.index];
            c.row_size = row.len() as u8;
            c.local_nps = nps;
            c.gap_prev_row_ms = gap;
            c.position = (t - first) / span;
            let li = n.lane as usize;
            if li < last_in_lane.len() {
                if let Some((prev_t, prev_end, prev_idx)) = last_in_lane[li] {
                    let g_same = (t - prev_t) / rate;
                    c.gap_same_lane_ms = Some(g_same);
                    // LN Shield: tap note shortly before an LN head in the same lane.
                    if n.end_ms.is_some() && prev_end.is_none() && g_same <= FAST_GAP {
                        c.tags |= tag::SHIELD;
                        ctx[prev_idx].tags |= tag::SHIELD;
                    }
                    // LN Reverse Shield: tap note landing shortly after an LN release in the same lane.
                    // Inverse LN: previous LN extends right up to the next note in the same lane (<= 180 ms).
                    if let Some(pe) = prev_end {
                        let tail_gap = (t_i32 - pe) as f64 / rate;
                        if (0.0..=FAST_GAP).contains(&tail_gap) {
                            if n.end_ms.is_none() {
                                ctx[n.index].tags |= tag::REVERSE_SHIELD;
                            }
                            if tail_gap <= STREAM_GAP {
                                ctx[prev_idx].tags |= tag::INVERSE_LN;
                                if n.end_ms.is_some() {
                                    ctx[n.index].tags |= tag::INVERSE_LN;
                                }
                            }
                        }
                    }
                }
                last_in_lane[li] = Some((t, n.end_ms, n.index));
            }
            let c = &mut ctx[n.index];
            if row.len() >= 2 {
                c.tags |= tag::CHORD;
            }
            if row.len() >= hand_width {
                c.tags |= tag::HAND_CHORD;
            }
            if let Some(e) = n.end_ms {
                c.tags |= tag::LONG_NOTE;
                c.ln_duration_ms = Some((e - n.start_ms) as f64 / rate);
            }
            if ri > 0
                && gap.is_some_and(|g| g <= JACK_GAP)
                && rows[ri - 1].iter().any(|p| p.lane == n.lane)
            {
                c.tags |= tag::JACK;
            }
            // Hold + tap & same-hand hold + tap (active LN strictly covering this note's start time).
            let mut any_hold = false;
            let mut same_hand_hold = false;
            let my_hand = hand_of(n.lane, key_count);
            for &(ln_lane, ln_s, ln_e, _) in &lns {
                if ln_lane != n.lane && ln_s < t_i32 && t_i32 < ln_e {
                    any_hold = true;
                    if hand_of(ln_lane, key_count) == my_hand && my_hand != 2 {
                        same_hand_hold = true;
                    }
                }
            }
            if any_hold {
                c.tags |= tag::HOLD_AND_TAP;
            }
            if same_hand_hold {
                c.tags |= tag::SAME_HAND_LN;
            }
            // Density jump: following 2 s at least twice the preceding 2 s (skip song intro / dead breaks).
            if t - first >= 2.0 * win {
                let before = count_in(t - 2.0 * win, t) as f64 / 2.0;
                let after = count_in(t, t + 2.0 * win) as f64 / 2.0;
                if before >= 1.5 && after >= 4.0 && after >= 2.0 * before {
                    c.tags |= tag::DENSITY_JUMP;
                }
            }
        }
    }

    // Dense bursts relative to this chart.
    let mut np: Vec<f64> = playable.iter().map(|n| ctx[n.index].local_nps).collect();
    np.sort_by(|a, b| a.total_cmp(b));
    let med = if np.is_empty() { 0.0 } else { np[np.len() / 2] };
    for n in &playable {
        let c = &mut ctx[n.index];
        if c.local_nps >= 6.0 && c.local_nps >= 1.5 * med {
            c.tags |= tag::DENSE_BURST;
        }
    }

    let row_gap = |ri: usize| -> f64 {
        if ri == 0 { f64::INFINITY } else { (rows[ri][0].start_ms - rows[ri - 1][0].start_ms) as f64 / rate }
    };
    let row_has_jack = |ri: usize, ctx: &Vec<NoteContext>| rows[ri].iter().any(|n| ctx[n.index].tags & tag::JACK != 0);
    let mark = |ctx: &mut Vec<NoteContext>, from: usize, to: usize, bit: u32| {
        for r in &rows[from..=to] {
            for n in r {
                ctx[n.index].tags |= bit;
            }
        }
    };

    let row_starts: Vec<i32> = rows.iter().map(|r| r[0].start_ms).collect();
    let has_row_strictly_between = |s0: i32, s1: i32| -> bool {
        let idx = row_starts.partition_point(|&t| t <= s0);
        idx < row_starts.len() && row_starts[idx] < s1
    };

    // ---- Minijacks (2–3 consecutive same-lane hits) vs Longjacks (4+ consecutive) ----
    for lane in 1..=key_count {
        let lane_notes: Vec<&ChartNote> = playable.iter().copied().filter(|n| n.lane == lane).collect();
        let mut i = 0;
        while i < lane_notes.len() {
            let mut j = i;
            while j + 1 < lane_notes.len()
                && ((lane_notes[j + 1].start_ms - lane_notes[j].start_ms) as f64 / rate) <= FAST_JACK_GAP
            {
                // Ensure no non-jack gap: consecutive notes in this lane must be adjacent rows or rapid anchor.
                // Check if there are rows strictly between them; if NOT, it's a true jack (mini/longjack).
                let s0 = lane_notes[j].start_ms;
                let s1 = lane_notes[j + 1].start_ms;
                if has_row_strictly_between(s0, s1) {
                    break;
                }
                j += 1;
            }
            let len = j - i + 1;
            if len >= 4 {
                for n in &lane_notes[i..=j] {
                    ctx[n.index].tags |= tag::LONGJACK;
                }
            } else if len >= 2 {
                for n in &lane_notes[i..=j] {
                    ctx[n.index].tags |= tag::MINIJACK;
                }
            }
            i = j + 1;
        }
    }

    // ---- Anchors: one lane repeated 4+ times at steady intervals while other lanes play between them ----
    for lane in 1..=key_count {
        let lane_notes: Vec<&ChartNote> = playable.iter().copied().filter(|n| n.lane == lane).collect();
        let mut i = 0;
        while i + 3 < lane_notes.len() {
            let mut j = i;
            let mut gaps = Vec::new();
            let mut other_between_count = 0usize;
            while j + 1 < lane_notes.len() {
                let g = (lane_notes[j + 1].start_ms - lane_notes[j].start_ms) as f64 / rate;
                if g > 320.0 {
                    break;
                }
                if !gaps.is_empty() {
                    let g_min = gaps.iter().copied().fold(g, f64::min);
                    let g_max = gaps.iter().copied().fold(g, f64::max);
                    if g_max > g_min * 1.55 {
                        break;
                    }
                }
                let s0 = lane_notes[j].start_ms;
                let s1 = lane_notes[j + 1].start_ms;
                if has_row_strictly_between(s0, s1) {
                    other_between_count += 1;
                }
                gaps.push(g);
                j += 1;
            }
            if j - i + 1 >= 4 && other_between_count >= 2 {
                for n in &lane_notes[i..=j] {
                    ctx[n.index].tags |= tag::ANCHOR;
                }
                i = j + 1;
            } else {
                i += 1;
            }
        }
    }

    // ---- Chordjacks / Jumpjacks: 3+ consecutive chord rows (<= 260 ms) sharing repeating lanes ----
    let mut ri = 0;
    while ri < rows.len() {
        let mut end = ri;
        while end + 1 < rows.len()
            && rows[end].len() >= 2
            && rows[end + 1].len() >= 2
            && row_gap(end + 1) <= CHORDJACK_GAP
            && rows[end].iter().any(|a| rows[end + 1].iter().any(|b| b.lane == a.lane))
        {
            end += 1;
        }
        if end - ri + 1 >= 3 {
            mark(&mut ctx, ri, end, tag::CHORDJACK);
            ri = end + 1;
        } else {
            ri += 1;
        }
    }

    // ---- Streams / Jumpstreams / Handstreams (incl. Quadstreams) + Broken Streams ----
    let mut stream_runs: Vec<(usize, usize, f64)> = Vec::new();
    let mut ri = 0;
    while ri < rows.len() {
        let start = ri;
        let mut end = ri;
        let mut gap_sum = 0.0;
        while end + 1 < rows.len() && row_gap(end + 1) <= STREAM_GAP {
            // Dense rows can overlap the next chord in a stream. Identical rows are chordjacks.
            let before = &rows[end];
            let after = &rows[end + 1];
            let quad_bridge = before.len().max(after.len()) >= bridge_width
                && (before.len() != after.len()
                    || before.iter().any(|a| !after.iter().any(|b| b.lane == a.lane)));
            if row_has_jack(end + 1, &ctx) && !quad_bridge {
                break;
            }
            gap_sum += row_gap(end + 1);
            end += 1;
        }
        let len = end - start + 1;
        if len >= 4 {
            stream_runs.push((start, end, gap_sum / (len - 1) as f64));
        }
        if len >= 8 {
            let hand_rows = rows[start..=end].iter().filter(|r| r.len() >= hand_width).count();
            let chord_rows = rows[start..=end].iter().filter(|r| r.len() >= 2).count();
            let bit = if hand_rows >= 2 && (hand_rows as f64 / len as f64 >= 0.12 || hand_rows >= 3) {
                tag::HANDSTREAM
            } else if chord_rows >= 2 && (chord_rows as f64 / len as f64 >= 0.15 || chord_rows >= 3) {
                tag::JUMPSTREAM
            } else {
                tag::STREAM
            };
            mark(&mut ctx, start, end, bit);
        }
        ri = end + 1;
    }
    // Broken stream: two adjacent fast stream runs separated by a short syncopated pause (1.5x–2.8x step).
    for w in stream_runs.windows(2) {
        let (s0, e0, step0) = w[0];
        let (s1, e1, step1) = w[1];
        if s1 == e0 + 1 {
            let brk = row_gap(s1);
            let avg_step = 0.5 * (step0 + step1);
            if brk >= avg_step * 1.5 && brk <= (avg_step * 2.8).min(400.0) {
                mark(&mut ctx, s0, e0, tag::BROKEN_STREAM);
                mark(&mut ctx, s1, e1, tag::BROKEN_STREAM);
            }
        }
    }

    // ---- Gallops: 4+ rows with alternating short-long rhythmic gaps ----
    let mut ri = 0;
    while ri + 3 < rows.len() {
        let g1 = row_gap(ri + 1);
        let g2 = row_gap(ri + 2);
        let g3 = row_gap(ri + 3);
        let short_first = g1 <= 140.0 && g2 >= g1 * 1.65 && g2 <= 350.0 && g3 <= 140.0 && g2 >= g3 * 1.65;
        let long_first = g2 <= 140.0 && g1 >= g2 * 1.65 && g1 <= 350.0 && g3 >= g2 * 1.65 && g3 <= 350.0;
        if short_first || long_first {
            let mut end = ri + 3;
            while end + 2 < rows.len() {
                let ga = row_gap(end + 1);
                let gb = row_gap(end + 2);
                let ok = if short_first {
                    ga >= 1.65 * g1 && ga <= 350.0 && gb <= 140.0 && ga >= 1.65 * gb
                } else {
                    ga <= 140.0 && gb >= 1.65 * ga && gb <= 350.0
                };
                if !ok {
                    break;
                }
                end += 2;
            }
            mark(&mut ctx, ri, end, tag::GALLOP);
            ri = end + 1;
        } else {
            ri += 1;
        }
    }

    // ---- Trills (One-Hand vs Split), Staircases, Rolls, Running Man, Wide Jumps ----
    let single = |ri: usize| rows[ri].len() == 1;
    let lane = |ri: usize| rows[ri][0].lane as i32;
    let mut ri = 0;
    while ri < rows.len() {
        // Trill + One-Hand vs Split classification
        let mut end = ri;
        while end + 1 < rows.len()
            && single(end + 1)
            && single(end)
            && row_gap(end + 1) <= FAST_GAP
            && lane(end + 1) != lane(end)
            && (end == ri || lane(end + 1) == lane(end - 1))
        {
            end += 1;
        }
        if end - ri + 1 >= 4 {
            mark(&mut ctx, ri, end, tag::TRILL);
            let h0 = hand_of(rows[ri][0].lane, key_count);
            let h1 = hand_of(rows[ri + 1][0].lane, key_count);
            if h0 == h1 && h0 != 2 {
                mark(&mut ctx, ri, end, tag::ONE_HAND_TRILL);
            } else {
                mark(&mut ctx, ri, end, tag::SPLIT_TRILL);
            }
        }
        // Staircase (monotonic 1-lane step)
        let mut end2 = ri;
        let mut dir = 0;
        while end2 + 1 < rows.len() && single(end2) && single(end2 + 1) && row_gap(end2 + 1) <= FAST_GAP {
            let d = lane(end2 + 1) - lane(end2);
            if d.abs() != 1 || (dir != 0 && d != dir) {
                break;
            }
            dir = d;
            end2 += 1;
        }
        if end2 - ri + 1 >= 4 {
            mark(&mut ctx, ri, end2, tag::STAIRCASE);
        }
        // Roll (stepwise adjacent movement that reverses direction at least once, e.g. 1-2-3-4-3-2-1)
        let mut end_roll = ri;
        let mut prev_dir = 0;
        let mut reversals = 0;
        while end_roll + 1 < rows.len() && single(end_roll) && single(end_roll + 1) && row_gap(end_roll + 1) <= FAST_GAP {
            let d = lane(end_roll + 1) - lane(end_roll);
            if d.abs() != 1 {
                break;
            }
            if prev_dir != 0 && d != prev_dir {
                reversals += 1;
            }
            prev_dir = d;
            end_roll += 1;
        }
        if end_roll - ri + 1 >= 5 && reversals >= 1 {
            // Exclude pure 2-lane trills (must visit >= 3 distinct lanes)
            let mut distinct: Vec<i32> = (ri..=end_roll).map(lane).collect();
            distinct.sort();
            distinct.dedup();
            if distinct.len() >= 3 {
                mark(&mut ctx, ri, end_roll, tag::ROLL);
            }
        }
        // Running Man: 6+ single notes where every other row stays on one anchor lane while off-rows vary
        if ri + 5 < rows.len() && single(ri) {
            let anchor_l = lane(ri);
            let mut end_rm = ri;
            let mut off_lanes = Vec::new();
            while end_rm + 1 < rows.len() && single(end_rm + 1) && row_gap(end_rm + 1) <= FAST_GAP {
                let next_l = lane(end_rm + 1);
                let step = end_rm + 1 - ri;
                if step % 2 == 0 {
                    if next_l != anchor_l {
                        break;
                    }
                } else {
                    if next_l == anchor_l {
                        break;
                    }
                    off_lanes.push(next_l);
                }
                end_rm += 1;
            }
            if end_rm - ri + 1 >= 6 {
                off_lanes.sort();
                off_lanes.dedup();
                if off_lanes.len() >= 2 {
                    mark(&mut ctx, ri, end_rm, tag::RUNNING_MAN);
                }
            }
        }
        // Wide jumps
        if ri > 0 && single(ri) && single(ri - 1) && row_gap(ri) <= FAST_GAP && key_count >= 3 {
            if (lane(ri) - lane(ri - 1)).unsigned_abs() as u8 >= key_count - 1 {
                ctx[rows[ri][0].index].tags |= tag::CROSS_LANE;
            }
        }
        ri += 1;
    }

    // ---- Chordtrills: Jumptrills (one-handed jumps e.g. 12↔34) vs Split trills (two-handed e.g. 13↔24) ----
    let lanes_of = |ri: usize| -> Vec<u8> {
        let mut v: Vec<u8> = rows[ri].iter().map(|n| n.lane).collect();
        v.sort();
        v
    };
    let mut ri = 0;
    while ri < rows.len() {
        let mut end = ri;
        while end + 1 < rows.len()
            && rows[end].len() >= 2
            && rows[end + 1].len() >= 2
            && row_gap(end + 1) <= FAST_GAP
            && lanes_of(end).iter().all(|l| !lanes_of(end + 1).contains(l))
            && (end == ri || lanes_of(end + 1) == lanes_of(end - 1))
        {
            end += 1;
        }
        if end - ri + 1 >= 4 {
            let l0 = lanes_of(ri);
            let l1 = lanes_of(ri + 1);
            let one_hand = |lanes: &[u8]| {
                let hand = hand_of(lanes[0], key_count);
                hand != 2 && lanes.iter().all(|&lane| hand_of(lane, key_count) == hand)
            };
            if one_hand(&l0) && one_hand(&l1) {
                mark(&mut ctx, ri, end, tag::JUMPTRILL);
            } else {
                mark(&mut ctx, ri, end, tag::SPLIT_CHORDTRILL);
            }
        }
        ri = end.max(ri) + 1;
    }

    ctx
}

pub fn tag_names(bits: u32) -> Vec<&'static str> {
    TAG_META.iter().filter(|t| bits & t.bit != 0).map(|t| t.key).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(spec: &[(i32, u8)]) -> Vec<ChartNote> {
        spec.iter()
            .enumerate()
            .map(|(i, &(t, l))| ChartNote { index: i, start_ms: t, end_ms: None, lane: l, is_mine: false })
            .collect()
    }

    #[test]
    fn detects_alternating_chords_and_scaled_handstreams_across_modes() {
        for (keys, left, right) in [
            (5, &[1, 2][..], &[4, 5][..]),
            (6, &[1, 2, 3][..], &[4, 5, 6][..]),
            (8, &[1, 2, 3, 4][..], &[5, 6, 7, 8][..]),
            (9, &[1, 2, 3, 4][..], &[6, 7, 8, 9][..]),
            (10, &[1, 2, 3, 4, 5][..], &[6, 7, 8, 9, 10][..]),
        ] {
            let spec: Vec<_> = (0..8).flat_map(|row| {
                let lanes = if row % 2 == 0 { left } else { right };
                lanes.iter().map(move |&lane| (row * 100, lane))
            }).collect();
            let ctx = classify(&notes(&spec), keys, 1.0);
            assert!(ctx.iter().all(|n| n.tags & tag::JUMPTRILL != 0), "{keys}K chord trill");
            let stream = if keys == 5 { tag::JUMPSTREAM } else { tag::HANDSTREAM };
            assert!(ctx.iter().all(|n| n.tags & stream != 0), "{keys}K stream");
        }
    }

    #[test]
    fn quads_bridge_overlapping_rows_but_repeated_quads_are_chordjacks() {
        let alternating: Vec<_> = (0..8).flat_map(|row| {
            let lanes: &[u8] = if row % 2 == 0 { &[1, 2, 3, 4] } else { &[1, 5] };
            lanes.iter().map(move |&lane| (row * 100, lane))
        }).collect();
        let ctx = classify(&notes(&alternating), 10, 1.0);
        assert!(ctx.iter().all(|n| n.tags & tag::JUMPSTREAM != 0));

        let repeated: Vec<_> = (0..8).flat_map(|row| (1..=4).map(move |lane| (row * 100, lane))).collect();
        let ctx = classify(&notes(&repeated), 10, 1.0);
        assert!(ctx.iter().all(|n| n.tags & tag::CHORDJACK != 0 && n.tags & tag::JUMPSTREAM == 0));
    }

    #[test]
    fn narrow_cross_hand_chords_stay_jumpstreams_in_wider_modes() {
        let spec: Vec<_> = (0..8).flat_map(|row| {
            let lanes = if row % 2 == 0 { [1, 2, 7] } else { [3, 8, 9] };
            lanes.into_iter().map(move |lane| (row * 100, lane))
        }).collect();
        let ctx = classify(&notes(&spec), 10, 1.0);
        assert!(ctx.iter().all(|n| n.tags & tag::HAND_CHORD == 0 && n.tags & tag::JUMPSTREAM != 0));
    }

    #[test]
    fn detects_jacks_chords_trills_staircases() {
        // jack: lane 1 repeated every 150 ms (3 notes -> minijack + jack)
        let c = classify(&notes(&[(0, 1), (150, 1), (300, 1)]), 4, 1.0);
        assert!(c[1].tags & tag::JACK != 0 && c[2].tags & tag::JACK != 0);
        assert!(c[0].tags & tag::JACK == 0);
        assert!(c[1].tags & tag::MINIJACK != 0 && c[1].tags & tag::LONGJACK == 0);
        // 4-note longjack
        let c = classify(&notes(&[(0, 1), (150, 1), (300, 1), (450, 1)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::LONGJACK != 0));
        // slow repeats are not jacks
        let c = classify(&notes(&[(0, 1), (1000, 1)]), 4, 1.0);
        assert!(c[1].tags & tag::JACK == 0);
        // chord & hand
        let c = classify(&notes(&[(0, 1), (0, 3)]), 4, 1.0);
        assert!(c[0].tags & tag::CHORD != 0 && c[0].row_size == 2 && c[0].tags & tag::HAND_CHORD == 0);
        let c = classify(&notes(&[(0, 1), (0, 2), (0, 4)]), 4, 1.0);
        assert!(c[0].tags & tag::HAND_CHORD != 0);
        // one-hand trill 1-2-1-2-1 vs split trill 1-3-1-3-1
        let c = classify(&notes(&[(0, 1), (100, 2), (200, 1), (300, 2), (400, 1)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::TRILL != 0 && x.tags & tag::ONE_HAND_TRILL != 0));
        let c = classify(&notes(&[(0, 1), (100, 3), (200, 1), (300, 3), (400, 1)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::TRILL != 0 && x.tags & tag::SPLIT_TRILL != 0));
        // staircase 1-2-3-4 & roll 1-2-3-4-3-2-1
        let c = classify(&notes(&[(0, 1), (100, 2), (200, 3), (300, 4)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::STAIRCASE != 0));
        let c = classify(&notes(&[(0, 1), (100, 2), (200, 3), (300, 4), (400, 3), (500, 2), (600, 1)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::ROLL != 0));
    }

    #[test]
    fn detects_vsrg_tech_and_ln_coordination_patterns() {
        // Running man: 1-2-1-3-1-4
        let c = classify(&notes(&[(0, 1), (100, 2), (200, 1), (300, 3), (400, 1), (500, 4)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::RUNNING_MAN != 0));
        // Flam / grace note (40 ms gap)
        let c = classify(&notes(&[(0, 1), (40, 2), (500, 3)]), 4, 1.0);
        assert!(c[0].tags & tag::FLAM != 0 && c[1].tags & tag::FLAM != 0 && c[2].tags & tag::FLAM == 0);
        // Gallop: 80ms, 220ms, 80ms, 220ms
        let c = classify(&notes(&[(0, 1), (80, 2), (300, 3), (380, 4), (600, 1)]), 4, 1.0);
        assert!(c[0].tags & tag::GALLOP != 0 && c[3].tags & tag::GALLOP != 0);
        // Chordjack: 3 consecutive chords sharing lane 1
        let c = classify(&notes(&[(0, 1), (0, 2), (180, 1), (180, 3), (360, 1), (360, 4)]), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::CHORDJACK != 0));
        // Hold + tap (same-hand & opposite-hand) + LN shield & reverse shield
        let ln_notes = vec![
            ChartNote { index: 0, start_ms: 0, end_ms: None, lane: 2, is_mine: false },        // shield tap before LN
            ChartNote { index: 1, start_ms: 150, end_ms: Some(900), lane: 2, is_mine: false }, // LN on lane 2 (left hand)
            ChartNote { index: 2, start_ms: 350, end_ms: None, lane: 1, is_mine: false },      // same-hand hold + tap!
            ChartNote { index: 3, start_ms: 550, end_ms: None, lane: 3, is_mine: false },      // opp-hand hold + tap!
            ChartNote { index: 4, start_ms: 1020, end_ms: None, lane: 2, is_mine: false },     // reverse shield after LN tail!
        ];
        let c = classify(&ln_notes, 4, 1.0);
        assert!(c[0].tags & tag::SHIELD != 0 && c[1].tags & tag::SHIELD != 0);
        assert!(c[2].tags & tag::HOLD_AND_TAP != 0 && c[2].tags & tag::SAME_HAND_LN != 0);
        assert!(c[3].tags & tag::HOLD_AND_TAP != 0 && c[3].tags & tag::SAME_HAND_LN == 0);
        assert!(c[4].tags & tag::REVERSE_SHIELD != 0);
    }

    #[test]
    fn stream_requires_length_and_speed_and_rate_matters() {
        let spec: Vec<(i32, u8)> = (0..10).map(|i| (i * 150, [1, 3, 2, 4][i as usize % 4])).collect();
        let c = classify(&notes(&spec), 4, 1.0);
        assert!(c.iter().all(|x| x.tags & tag::STREAM != 0));
        // At 0.5x the real gaps are 300 ms: no longer a stream.
        let c = classify(&notes(&spec), 4, 0.5);
        assert!(c.iter().all(|x| x.tags & tag::STREAM == 0));
        let short: Vec<(i32, u8)> = spec[..5].to_vec();
        assert!(classify(&notes(&short), 4, 1.0).iter().all(|x| x.tags & tag::STREAM == 0));
    }

    #[test]
    fn single_stray_chord_does_not_mislabel_pure_stream_and_intro_is_not_density_jump() {
        // 12-row fast stream with only 1 stray jump at the very end -> should stay STREAM, not JUMPSTREAM.
        let mut spec: Vec<(i32, u8)> = (0..12).map(|i| (i * 120, [1, 3, 2, 4][i as usize % 4])).collect();
        spec.push((11 * 120, 1)); // make the 12th row a 2-note jump (lane 4 + lane 1)
        let c = classify(&notes(&spec), 4, 1.0);
        assert!(c[0].tags & tag::STREAM != 0, "pure stream with 1 stray jump should stay STREAM");
        assert!(c[0].tags & tag::JUMPSTREAM == 0, "1 stray jump should not label whole run JUMPSTREAM");
        assert!(c[0].tags & tag::DENSITY_JUMP == 0, "song intro must not be tagged as a sudden density jump");

        // 10-row fast non-jack stream with 4 hand chords (40% hands) -> HANDSTREAM.
        let hs = vec![
            (0, 1), (0, 2), (0, 3),
            (120, 4),
            (240, 2),
            (360, 1), (360, 3), (360, 4),
            (480, 2),
            (600, 4),
            (720, 1), (720, 2), (720, 3),
            (840, 4),
            (960, 2),
            (1080, 1), (1080, 3), (1080, 4),
        ];
        let c_hs = classify(&notes(&hs), 4, 1.0);
        assert!(c_hs.iter().all(|x| x.tags & tag::HANDSTREAM != 0), "regular hands in stream should be HANDSTREAM");

        // osu!mania wiki: Jumptrill (12<->34 one-hand jumps) vs Split trill chordtrill (13<->24 split-hand jumps).
        let jt = vec![(0, 1), (0, 2), (120, 3), (120, 4), (240, 1), (240, 2), (360, 3), (360, 4)];
        let c_jt = classify(&notes(&jt), 4, 1.0);
        assert!(c_jt.iter().all(|x| x.tags & tag::JUMPTRILL != 0 && x.tags & tag::SPLIT_CHORDTRILL == 0));

        let st = vec![(0, 1), (0, 3), (120, 2), (120, 4), (240, 1), (240, 3), (360, 2), (360, 4)];
        let c_st = classify(&notes(&st), 4, 1.0);
        assert!(c_st.iter().all(|x| x.tags & tag::SPLIT_CHORDTRILL != 0 && x.tags & tag::JUMPTRILL == 0));

        // osu!mania wiki: Inverse LN (LN extends right up to the next LN in the same lane).
        let inv = vec![
            ChartNote { index: 0, start_ms: 0, end_ms: Some(400), lane: 1, is_mine: false },
            ChartNote { index: 1, start_ms: 480, end_ms: Some(900), lane: 1, is_mine: false },
        ];
        let c_inv = classify(&inv, 4, 1.0);
        assert!(c_inv[0].tags & tag::INVERSE_LN != 0 && c_inv[1].tags & tag::INVERSE_LN != 0);
    }
}
