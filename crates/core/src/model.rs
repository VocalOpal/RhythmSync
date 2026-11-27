//! Shared, game-agnostic event model.
//!
//! Timing convention (used everywhere in RhythmSync):
//!   `hit_error_ms = input_time - target_time`, in **real (wall-clock) milliseconds**.
//!   Negative = early, positive = late.
//!
//! Games record times in their own clock domain. Quaver records replay frames
//! and chart times in *song time*, which runs `rate` times faster than real time
//! when a speed mod is active. The game-native value is preserved separately in
//! `game_hit_difference` with its own sign convention, and is never mixed with
//! `hit_error_ms`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Quaver,
    OsuMania,
    OsuStandard,
    Fnf,
}

impl Game {
    pub fn as_str(self) -> &'static str {
        match self {
            Game::Quaver => "quaver",
            Game::OsuMania => "osu_mania",
            Game::OsuStandard => "osu_standard",
            Game::Fnf => "fnf",
        }
    }
}

/// Clock domain a raw timestamp was recorded in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDomain {
    /// Chart/song time in ms. Real time = song time / rate.
    SongTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingPoint {
    pub start_ms: f64,
    pub bpm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChartNote {
    /// Index in the chart's sorted note list (stable identifier within a chart).
    pub index: usize,
    pub start_ms: i32,
    /// `Some` for long notes.
    pub end_ms: Option<i32>,
    /// 1-based lane, as the game numbers them.
    pub lane: u8,
    pub is_mine: bool,
}

impl ChartNote {
    pub fn is_long(&self) -> bool {
        self.end_ms.is_some()
    }
}

/// A parsed chart, normalised. Game-specific metadata lives in `extra`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chart {
    pub game: Game,
    /// Game-native content hash (Quaver: MD5 of the .qua file bytes).
    pub hash: String,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub difficulty_name: String,
    pub key_count: u8,
    pub has_scratch: bool,
    pub audio_file: Option<String>,
    pub background_file: Option<String>,
    pub notes: Vec<ChartNote>,
    pub timing_points: Vec<TimingPoint>,
    pub map_id: Option<i64>,
    pub mapset_id: Option<i64>,
}

impl Chart {
    pub fn length_ms(&self) -> i32 {
        self.notes
            .iter()
            .map(|n| n.end_ms.unwrap_or(n.start_ms))
            .max()
            .unwrap_or(0)
    }

    /// BPM in effect at `t` (song time). Falls back to the first timing point.
    pub fn bpm_at(&self, t: f64) -> f64 {
        let mut bpm = self.timing_points.first().map(|p| p.bpm).unwrap_or(0.0);
        for p in &self.timing_points {
            if p.start_ms <= t {
                bpm = p.bpm;
            } else {
                break;
            }
        }
        bpm
    }

    /// The BPM that covers the most playable time (Quaver's "common BPM" idea).
    pub fn dominant_bpm(&self) -> f64 {
        let end = self.length_ms() as f64;
        let mut best = (0.0f64, 0.0f64); // (duration, bpm)
        let mut acc: Vec<(f64, f64)> = Vec::new();
        for (i, p) in self.timing_points.iter().enumerate() {
            let next = self
                .timing_points
                .get(i + 1)
                .map(|n| n.start_ms)
                .unwrap_or(end);
            let dur = (next - p.start_ms).max(0.0);
            if let Some(e) = acc.iter_mut().find(|(_, b)| (*b - p.bpm).abs() < 0.01) {
                e.0 += dur;
            } else {
                acc.push((dur, p.bpm));
            }
        }
        for e in acc {
            if e.0 > best.0 {
                best = e;
            }
        }
        best.1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    Press,
    Release,
}

/// One reconstructed key transition, in the replay's clock domain (song time).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputEvent {
    pub time_ms: i32,
    /// 1-based lane.
    pub lane: u8,
    pub kind: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Judgement {
    Marv = 0,
    Perf = 1,
    Great = 2,
    Good = 3,
    Okay = 4,
    Miss = 5,
}

impl Judgement {
    pub const ALL: [Judgement; 6] = [
        Judgement::Marv,
        Judgement::Perf,
        Judgement::Great,
        Judgement::Good,
        Judgement::Okay,
        Judgement::Miss,
    ];
    pub fn from_index(i: usize) -> Judgement {
        Judgement::ALL[i.min(5)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Note head (or a regular note).
    Head,
    /// Long-note release.
    Release,
    /// Mine touched.
    Mine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissKind {
    /// No input arrived inside the window.
    NoInput,
    /// Pressed inside the miss window but outside the okay window (early).
    EarlyPress,
    /// Long note released before its release window opened.
    EarlyRelease,
    /// Long note held past its release window (game assigns the LN-miss judgement).
    HeldTooLong,
}

/// A judged event: the core analytical record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JudgedEvent {
    pub note_index: usize,
    pub lane: u8,
    pub kind: EventKind,
    /// Target time, song-time ms.
    pub target_ms: i32,
    /// Input time, song-time ms (None if no input was involved).
    pub input_ms: Option<i32>,
    pub judgement: Judgement,
    /// Game-native difference exactly as the game computes it
    /// (Quaver: `target - input`, song time, positive = early).
    pub game_hit_difference: Option<i32>,
    /// RhythmSync convention: `(input - target) / rate`, real ms, negative = early.
    pub hit_error_ms: Option<f64>,
    pub miss_kind: Option<MissKind>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgementCounts {
    pub marv: u32,
    pub perf: u32,
    pub great: u32,
    pub good: u32,
    pub okay: u32,
    pub miss: u32,
}

impl JudgementCounts {
    pub fn add(&mut self, j: Judgement) {
        match j {
            Judgement::Marv => self.marv += 1,
            Judgement::Perf => self.perf += 1,
            Judgement::Great => self.great += 1,
            Judgement::Good => self.good += 1,
            Judgement::Okay => self.okay += 1,
            Judgement::Miss => self.miss += 1,
        }
    }
    pub fn total(&self) -> u32 {
        self.marv + self.perf + self.great + self.good + self.okay + self.miss
    }
    pub fn as_array(&self) -> [u32; 6] {
        [self.marv, self.perf, self.great, self.good, self.okay, self.miss]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationStatus {
    /// Reconstruction reproduces the game's recorded judgements exactly.
    Verified,
    /// A tiny fraction (<= 0.5%) of judgements differ; usable, but flagged.
    Approximate,
    /// Reconstruction ran but disagrees with the recorded result.
    Mismatch,
    /// The replay uses a feature the reconstruction does not support.
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Validation {
    pub status: ValidationStatus,
    pub recorded: JudgementCounts,
    pub reconstructed: JudgementCounts,
    pub recorded_accuracy: f64,
    pub reconstructed_accuracy: f64,
    pub recorded_max_combo: u32,
    pub reconstructed_max_combo: u32,
    pub recorded_score: i64,
    pub reconstructed_score: i64,
    pub notes: Vec<String>,
}

/// Four canonical evidence levels used across insights, predictions, discrepancy
/// diagnoses, progression intelligence, and controlled experiments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLevel {
    VerifiedMeasurement,
    SupportedObservation,
    TestableHypothesis,
    InsufficientEvidence,
}

/// Version identifiers stored with every derived result so stale results can be recomputed.
pub const PARSER_VERSION: &str = "quaver-parser/1";
pub const ANALYSIS_VERSION: &str = "analysis/6";
