//! Training planner: turns a [`PlayerSkillModel`] and a chart library into managed playlists.
//!
//! Every recommendation carries the model's prediction (accuracy, 80% interval, chance of
//! hitting the target, zone) so it can later be checked against what actually happened.
//! Playlist identity is stable — creator is always [`PLAYLIST_CREATOR`] and each slot has an
//! immutable description — so the game-side writer can update playlists in place.

use crate::chart_profile::{ALL_SKILLSETS, ChartProfile, Skillset};
use crate::model::EvidenceLevel;
use crate::patterns::TAG_META;
use crate::skill_model::{
    ChartPrediction, DeteriorationHypothesis, DifficultyZone, PlayerSkillModel, PredictedSectionRisk, predict_chart_with_target,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const PLANNER_VERSION: &str = "planner/2";
pub const PLAYLIST_CREATOR: &str = "RhythmSync";

const DAY_MS: i64 = 86_400_000;
const RECENT_PLAY_MS: i64 = DAY_MS;
const STALE_MS: i64 = 60 * DAY_MS;
const JITTER: f64 = 0.06;
const REUSE_PENALTY: f64 = 0.12;
/// Score lost per recent plan that showed a chart the player then skipped (capped), so playlists rotate.
const SKIPPED_PENALTY: f64 = 0.15;
const SKIPPED_CAP: u32 = 4;
const RATE_PUSH_RATES: [f64; 8] = [1.05, 1.1, 1.15, 1.2, 1.25, 1.3, 1.35, 1.4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistSlot {
    TodaysSession,
    WarmUp,
    PushLimits,
    Breakthrough,
    WeaknessTraining,
    ProgressValidation,
    Stamina,
    SightReading,
    AccuracyTraining,
    SkillsetExploration,
    RatePush,
    Experiments,
}

pub const CORE_SLOTS: [PlaylistSlot; 10] = [
    PlaylistSlot::TodaysSession,
    PlaylistSlot::WarmUp,
    PlaylistSlot::WeaknessTraining,
    PlaylistSlot::PushLimits,
    PlaylistSlot::Breakthrough,
    PlaylistSlot::ProgressValidation,
    PlaylistSlot::Stamina,
    PlaylistSlot::SightReading,
    PlaylistSlot::AccuracyTraining,
    PlaylistSlot::SkillsetExploration,
];

impl PlaylistSlot {
    pub fn slot_key(self) -> &'static str {
        match self {
            PlaylistSlot::TodaysSession => "todays_session",
            PlaylistSlot::WarmUp => "warm_up",
            PlaylistSlot::PushLimits => "push_limits",
            PlaylistSlot::Breakthrough => "breakthrough",
            PlaylistSlot::WeaknessTraining => "weakness_training",
            PlaylistSlot::ProgressValidation => "progress_validation",
            PlaylistSlot::Stamina => "stamina",
            PlaylistSlot::SightReading => "sight_reading",
            PlaylistSlot::AccuracyTraining => "accuracy_training",
            PlaylistSlot::SkillsetExploration => "skillset_exploration",
            PlaylistSlot::RatePush => "rate_push",
            PlaylistSlot::Experiments => "experiments",
        }
    }

    pub fn default_name(self) -> &'static str {
        match self {
            PlaylistSlot::TodaysSession => "RhythmSync — Today's Recommendations",
            PlaylistSlot::WarmUp => "RhythmSync — Comfort Zone",
            PlaylistSlot::PushLimits => "RhythmSync — The Razor's Edge",
            PlaylistSlot::Breakthrough => "RhythmSync — Breakthrough Candidates",
            PlaylistSlot::WeaknessTraining => "RhythmSync — Targeted Training",
            PlaylistSlot::ProgressValidation => "RhythmSync — Progress Validation",
            PlaylistSlot::Stamina => "RhythmSync — Stamina",
            PlaylistSlot::SightReading => "RhythmSync — Sight-reading",
            PlaylistSlot::AccuracyTraining => "RhythmSync — Accuracy Training",
            PlaylistSlot::SkillsetExploration => "RhythmSync — Skillset Exploration",
            PlaylistSlot::RatePush => "RhythmSync — Rate Push",
            PlaylistSlot::Experiments => "RhythmSync — Experimental Charts",
        }
    }

    /// Never changes between rebuilds: the in-game playlist matcher keys on it.
    pub fn immutable_description(self) -> &'static str {
        match self {
            PlaylistSlot::TodaysSession => {
                "Managed by RhythmSync [todays_session]. A balanced daily session built from your replays: comfort, targeted weakness, razor's edge, and unfamiliar sight-reading picks."
            }
            PlaylistSlot::WarmUp => {
                "Managed by RhythmSync [warm_up]. Comfort Zone: charts comfortably within your current ability for warming up and reinforcing existing skills."
            }
            PlaylistSlot::PushLimits => {
                "Managed by RhythmSync [push_limits]. The Razor's Edge: charts predicted to sit directly at your multidimensional performance ceiling."
            }
            PlaylistSlot::Breakthrough => {
                "Managed by RhythmSync [breakthrough]. Breakthrough Candidates: unfamiliar charts slightly beyond your demonstrated ability but realistically clearable."
            }
            PlaylistSlot::WeaknessTraining => {
                "Managed by RhythmSync [weakness_training]. Targeted Training: charts addressing specific demonstrated skillset, pattern, or hand weaknesses."
            }
            PlaylistSlot::ProgressValidation => {
                "Managed by RhythmSync [progress_validation]. Progress Validation: unfamiliar held-out charts matched to targeted weaknesses to verify genuine transferable improvement."
            }
            PlaylistSlot::Stamina => {
                "Managed by RhythmSync [stamina]. Longer charts with sustained density to extend how long you can hold your level."
            }
            PlaylistSlot::SightReading => {
                "Managed by RhythmSync [sight_reading]. Charts you have never played (or not for 60+ days) at a readable difficulty."
            }
            PlaylistSlot::AccuracyTraining => {
                "Managed by RhythmSync [accuracy_training]. Smooth, comfortable charts for chasing clean, precise timing."
            }
            PlaylistSlot::SkillsetExploration => {
                "Managed by RhythmSync [skillset_exploration]. Charts in skillsets RhythmSync knows least about, to sharpen its picture of you."
            }
            PlaylistSlot::RatePush => {
                "Managed by RhythmSync [rate_push]. Charts you already clear cleanly at 1.0x, to play at the listed rate."
            }
            PlaylistSlot::Experiments => {
                "Managed by RhythmSync [experiments]. Experimental Charts: controlled diagnostic charts selected to test open coaching and prediction hypotheses."
            }
        }
    }

    /// Display name; Rate Push carries the chosen rate (e.g. `"RhythmSync — Rate Push (1.05x)"`).
    pub fn playlist_name(self, rate: Option<f64>) -> String {
        match (self, rate) {
            (PlaylistSlot::RatePush, Some(r)) => format!("{} ({})", self.default_name(), rate_label(r)),
            _ => self.default_name().to_string(),
        }
    }
}

fn rate_label(r: f64) -> String {
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0');
    let s = if s.ends_with('.') { format!("{s}0") } else { s.to_string() };
    format!("{s}x")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemRole {
    WarmUp,
    Push,
    Reach,
    Weakness,
    Validation,
    SightRead,
    Stamina,
    Accuracy,
    Exploration,
    RatePush,
    Experiment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaknessSignal {
    pub key: String,
    pub label: String,
    pub skill: Option<Skillset>,
    pub pattern_key: Option<String>,
    pub lane: Option<u8>,
    /// Relative importance, roughly `0..1`.
    pub severity: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateChart {
    pub md5: String,
    pub chart_id: Option<i64>,
    pub map_id: Option<i64>,
    pub mapset_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub creator: String,
    pub background_path: Option<String>,
    pub profile: ChartProfile,
    /// `(rate, game difficulty at that rate)`.
    pub difficulties_by_rate: Vec<(f64, f64)>,
    pub times_played: usize,
    pub last_played_ms: Option<i64>,
    pub best_acc: Option<f64>,
    pub clean_clears_at_1x: usize,
    /// `-1` = "Not for me" (never recommended), `0` = neutral, `1` = liked.
    pub user_pref: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannerConfig {
    pub target_acc: Option<f64>,
    /// `-1` (gentler) .. `1` (harder) shift of how far Push picks reach.
    pub push_bias: f64,
    pub playlist_size: usize,
    pub include_rate_push: bool,
    pub seed: u64,
    pub now_ms: i64,
    pub in_session_fatigue: bool,
    pub enabled_slots: Option<Vec<PlaylistSlot>>,
    /// `(chart MD5, experiment instruction, playback rate)`.
    #[serde(default)]
    pub experiment_md5s: Vec<(String, String, f64)>,
    #[serde(default)]
    pub suppressed_weakness_keys: Vec<String>,
    /// Lower-case chart MD5 -> how many recent plans showed it without it being played.
    #[serde(default)]
    pub recently_skipped: HashMap<String, u32>,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        PlannerConfig {
            target_acc: None,
            push_bias: 0.0,
            playlist_size: 10,
            include_rate_push: true,
            seed: 1,
            now_ms: 0,
            in_session_fatigue: false,
            enabled_slots: None,
            experiment_md5s: Vec::new(),
            suppressed_weakness_keys: Vec::new(),
            recently_skipped: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedItem {
    pub md5: String,
    pub chart_id: Option<i64>,
    pub map_id: Option<i64>,
    pub mapset_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub creator: String,
    pub background_path: Option<String>,
    pub rate: f64,
    /// Quaver difficulty rating at `rate`, when available from the chart catalog.
    #[serde(default)]
    pub game_difficulty: Option<f64>,
    /// Effective average notes per second at `rate`.
    #[serde(default)]
    pub avg_nps: f64,
    #[serde(default)]
    pub p_clear: f64,
    pub predicted_acc: f64,
    #[serde(default)]
    pub centered_predicted_acc: f64,
    pub interval_lo: f64,
    pub interval_hi: f64,
    #[serde(default)]
    pub centered_interval_lo: f64,
    #[serde(default)]
    pub centered_interval_hi: f64,
    #[serde(default)]
    pub predicted_misses: f64,
    #[serde(default)]
    pub misses_lo: f64,
    #[serde(default)]
    pub misses_hi: f64,
    #[serde(default)]
    pub predicted_mad_ms: f64,
    #[serde(default)]
    pub mad_lo: f64,
    #[serde(default)]
    pub mad_hi: f64,
    #[serde(default)]
    pub predicted_bias_ms: f64,
    pub p_target: f64,
    pub target_acc: f64,
    pub zone: DifficultyZone,
    pub role: ItemRole,
    pub primary_skill: Skillset,
    pub reason: String,
    #[serde(default)]
    pub what_it_challenges: String,
    #[serde(default)]
    pub confidence_level: Option<EvidenceLevel>,
    #[serde(default)]
    pub confidence_score: f64,
    #[serde(default)]
    pub confidence_note: String,
    #[serde(default)]
    pub is_unfamiliar: bool,
    #[serde(default)]
    pub struggle_sections: Vec<PredictedSectionRisk>,
    #[serde(default)]
    pub deterioration_hypotheses: Vec<DeteriorationHypothesis>,
    pub pattern_summary: String,
    #[serde(default)]
    pub pattern_tags: Vec<String>,
    pub length_ms: i32,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedPlaylist {
    pub slot: PlaylistSlot,
    pub slot_key: String,
    pub name: String,
    pub creator: String,
    pub description: String,
    /// Single playback rate for the whole playlist (Rate Push only).
    pub rate: Option<f64>,
    pub items: Vec<PlannedItem>,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullTrainingPlan {
    pub planner_version: String,
    pub model_version: String,
    pub generated_at_ms: i64,
    pub target_acc: f64,
    /// Role counts used for Today's Recommendations.
    pub session_mix: Vec<(ItemRole, usize)>,
    pub playlists: Vec<PlannedPlaylist>,
    pub notes: Vec<String>,
}

impl FullTrainingPlan {
    pub fn playlist(&self, slot: PlaylistSlot) -> Option<&PlannedPlaylist> {
        self.playlists.iter().find(|p| p.slot == slot)
    }
}

// ---------------------------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------------------------

/// xorshift64 — tiny deterministic PRNG for tie-breaking variety.
struct XorShift64(u64);
impl XorShift64 {
    fn new(seed: u64) -> Self {
        XorShift64(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

struct Evaluated<'a> {
    idx: usize,
    c: &'a CandidateChart,
    rate: f64,
    pred: crate::skill_model::ChartPrediction,
}

#[derive(Clone)]
struct Scored {
    idx: usize,
    rate: f64,
    score: f64,
    role: ItemRole,
    preferred: bool,
    information_gain: Option<InformationGain>,
    reason: String,
}

#[derive(Clone, Copy)]
struct InformationGain {
    skill: Skillset,
    prior_variance: f64,
    observation_noise: f64,
    p_clear: f64,
}

impl InformationGain {
    fn new(model: &PlayerSkillModel, profile: &ChartProfile, prediction: &ChartPrediction) -> Self {
        let skill = profile.primary_skill;
        let share = profile.skill_share[skill.index()];
        let skill_notes = share * profile.note_count as f64;
        let weight = share.max(0.05).sqrt() * (skill_notes / 200.0).clamp(0.3, 1.0);
        let noise = model.params.residual_sd_pp.clamp(1.0, 12.0) / model.params.acc_slope;
        Self {
            skill,
            prior_variance: model.skill(skill).sigma.powi(2),
            observation_noise: noise.powi(2) / weight,
            p_clear: prediction.p_clear.clamp(0.0, 1.0),
        }
    }

    fn reduction(self, variance: f64) -> f64 {
        if variance <= 0.0 {
            return 0.0;
        }
        self.p_clear * variance.powi(2) / (variance + self.observation_noise)
    }
}

/// Expected reduction in the primary skill's log-frontier variance after one chart.
pub fn expected_skill_variance_reduction(
    model: &PlayerSkillModel,
    profile: &ChartProfile,
    prediction: &ChartPrediction,
) -> f64 {
    let gain = InformationGain::new(model, profile, prediction);
    gain.reduction(gain.prior_variance)
}

fn preferred_probe(chart: &CandidateChart, prediction: &ChartPrediction) -> bool {
    chart.times_played == 0
        && (0.75..=0.95).contains(&prediction.p_clear)
        && prediction.centered_predicted_acc < 98.6
}

struct Ctx<'a> {
    model: &'a PlayerSkillModel,
    cfg: &'a PlannerConfig,
    target: f64,
    u: f64,
    push_p: f64,
    tired: bool,
    focus: Vec<WeaknessSignal>,
}

pub(crate) fn gd_at(c: &CandidateChart, rate: f64, rate_exponent: f64) -> Option<f64> {
    if !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    if let Some(&(_, g)) = c.difficulties_by_rate.iter().find(|(r, _)| (r - rate).abs() <= 0.011) {
        return Some(g);
    }
    // Linear interpolation between surrounding known rates (matching catalog::difficulty_at_rate)
    // so planned forecasts and logged/audited forecasts always resolve the same game difficulty.
    let mut below: Option<(f64, f64)> = None;
    let mut above: Option<(f64, f64)> = None;
    for &(r, d) in &c.difficulties_by_rate {
        if !r.is_finite() || !d.is_finite() || d <= 0.0 {
            continue;
        }
        if r < rate && below.is_none_or(|(br, _)| r > br) {
            below = Some((r, d));
        } else if r > rate && above.is_none_or(|(ar, _)| r < ar) {
            above = Some((r, d));
        }
    }
    if let (Some((r0, d0)), Some((r1, d1))) = (below, above)
        && (r1 - r0).abs() > 1e-9
    {
        let t = (rate - r0) / (r1 - r0);
        return Some(d0 + t * (d1 - d0));
    }
    c.profile.game_difficulty_1x.map(|g| g * rate.powf(rate_exponent))
}

fn evaluate<'a>(ctx: &Ctx, idx: usize, c: &'a CandidateChart, rate: f64) -> Evaluated<'a> {
    let pred = predict_chart_with_target(
        ctx.model,
        &c.profile,
        rate,
        gd_at(c, rate, ctx.model.params.rate_exponent),
        ctx.target,
    );
    Evaluated { idx, c, rate, pred }
}

fn group_key(c: &CandidateChart) -> String {
    match c.mapset_id {
        Some(id) => format!("set:{id}"),
        None => format!("title:{}|{}", c.title.trim().to_lowercase(), c.artist.trim().to_lowercase()),
    }
}

fn recently_played(c: &CandidateChart, now: i64) -> bool {
    c.last_played_ms.is_some_and(|t| now - t < RECENT_PLAY_MS && now >= t)
}

fn is_fresh_read(c: &CandidateChart, now: i64) -> bool {
    c.times_played == 0 || c.last_played_ms.is_none_or(|t| now - t >= STALE_MS)
}

fn base_adjust(ctx: &Ctx, c: &CandidateChart, rate_push_exempt: bool) -> f64 {
    let mut s = 0.08 * c.user_pref.clamp(0, 1) as f64;
    if recently_played(c, ctx.cfg.now_ms) && !(rate_push_exempt && c.clean_clears_at_1x >= 2) {
        s -= 0.6;
    }
    if let Some(&n) = ctx.cfg.recently_skipped.get(&c.md5.to_ascii_lowercase()) {
        s -= SKIPPED_PENALTY * n.min(SKIPPED_CAP) as f64;
    }
    s
}

fn pct(x: f64) -> String {
    format!("{x:.1}%")
}

fn weakness_focus(ctx: &Ctx, p: &ChartProfile) -> (f64, String) {
    let mut best = (0.0f64, String::new());
    for w in &ctx.focus {
        let sev = w.severity.clamp(0.05, 1.0);
        let mut f = 0.0;
        if let Some(s) = w.skill {
            f += p.skill_share[s.index()];
        }
        if let Some(k) = &w.pattern_key {
            let key = k.strip_prefix("pattern:").unwrap_or(k);
            f += p.top_patterns.iter().find(|(pk, _)| pk == key).map(|x| x.1).unwrap_or(0.0);
        }
        if let Some(l) = w.lane {
            let load = p.lane_load.get(l.saturating_sub(1) as usize).copied().unwrap_or(0.0);
            let even = 1.0 / p.lane_load.len().max(1) as f64;
            f += ((load - even) * 3.0).max(0.0);
        }
        match w.key.as_str() {
            "hand:left" => f += ((p.left_hand_load - 0.5) * 3.0).max(0.0),
            "hand:right" => f += ((p.right_hand_load - 0.5) * 3.0).max(0.0),
            "hand:center" if p.key_count % 2 == 1 => {
                let width = usize::from(p.key_count);
                if let Some(&load) = p.lane_load.get(width / 2) {
                    f += ((load - 1.0 / width as f64) * 3.0).max(0.0);
                }
            }
            _ => {}
        }
        let f = f * (0.5 + 0.5 * sev);
        if f > best.0 {
            best = (f, w.label.clone());
        }
    }
    best
}

fn derive_focus(
    model: &PlayerSkillModel,
    given: &[WeaknessSignal],
    suppressed_keys: &[String],
) -> Vec<WeaknessSignal> {
    let mut v: Vec<WeaknessSignal> = given.to_vec();
    if let Some(s) = model.weakest_skill
        && !v.iter().any(|w| w.skill == Some(s))
    {
        v.push(WeaknessSignal {
            key: format!("skill:{}", s.key()),
            label: s.label().to_string(),
            skill: Some(s),
            pattern_key: None,
            lane: None,
            severity: (model.skill_imbalance / 0.5).clamp(0.2, 1.0),
        });
    }
    if let (Some(h), Some(gap)) = (&model.hand_profile.weaker_hand, model.hand_profile.hand_gap_ms) {
        let key = format!("hand:{h}");
        if !v.iter().any(|w| w.key == key) {
            v.push(WeaknessSignal {
                key,
                label: format!("{h} hand timing"),
                skill: None,
                pattern_key: None,
                lane: None,
                severity: (gap / 6.0).clamp(0.1, 1.0),
            });
        }
    }
    v.retain(|w| !suppressed_keys.contains(&w.key));
    v
}

fn pattern_summary(p: &ChartProfile) -> String {
    let parts: Vec<String> = p
        .top_patterns
        .iter()
        .take(3)
        .map(|(k, sh)| {
            let label = TAG_META.iter().find(|m| m.key == k).map(|m| m.label).unwrap_or(k.as_str());
            format!("{label} {:.0}%", sh * 100.0)
        })
        .collect();
    let lead = format!("{} · {:.0}s", p.primary_skill.label(), p.length_s());
    if parts.is_empty() { lead } else { format!("{lead} · {}", parts.join(" · ")) }
}

fn pattern_tags(p: &ChartProfile) -> Vec<String> {
    let primary = match p.primary_skill {
        Skillset::Stream => "Streams",
        Skillset::Jackspeed => "Jacks",
        Skillset::Technical => "Tech",
        s => s.label(),
    };
    let mut tags = vec![primary.to_string()];
    for (key, _) in &p.top_patterns {
        let label = match key.as_str() {
            "stream" => "Streams",
            "jumpstream" => "Jumpstream",
            "handstream" => "Handstream",
            "long_note" => "Long notes",
            key => match TAG_META.iter().find(|m| m.key == key) {
                Some(meta) => meta.label,
                None => continue,
            },
        };
        if !tags.iter().any(|tag| tag == label) {
            tags.push(label.to_string());
        }
        if tags.len() == 3 {
            break;
        }
    }
    tags
}

fn zone_name(z: DifficultyZone) -> &'static str {
    z.label()
}

fn what_it_challenges(p: &ChartProfile, pred: &crate::skill_model::ChartPrediction, rate: f64) -> String {
    let mut parts = vec![format!("{} (~{:.1} NPS)", pred.dominant_skill.label(), pred.effective_nps)];
    if p.max_sustained_run_s / rate.max(0.5) >= 28.0 && p.recovery_ratio < 0.15 {
        parts.push(format!("sustained {:.0}s pressure with limited recovery", p.max_sustained_run_s / rate.max(0.5)));
    } else if p.spikeiness >= 2.2 {
        parts.push(format!("peak bursts ({:.1} NPS)", p.peak_nps * rate));
    }
    if p.transition_complexity >= 1.8 {
        parts.push("frequent pattern transitions".into());
    }
    parts.join(" · ")
}

/// Role-specific difficulty & density floor relative to the player's demonstrated clears.
/// Returns `(meets_floor, penalty)` where `penalty == 0.0` at or above the floor and grows
/// steeply for trivially easy charts, preventing high-level players from being served beginner maps
/// while still falling back gracefully on sparse libraries.
fn role_floor_penalty(ctx: &Ctx, role: ItemRole, e: &Evaluated) -> (bool, f64) {
    let bias = ctx.cfg.push_bias.clamp(-1.0, 1.0);
    let bias_scale = (1.0 + 0.14 * bias).clamp(0.82, 1.18);
    let (diff_ratio, nps_ratio) = match role {
        ItemRole::WarmUp | ItemRole::Accuracy => (0.48, 0.48),
        ItemRole::Weakness
        | ItemRole::Stamina
        | ItemRole::SightRead
        | ItemRole::Exploration
        | ItemRole::Validation => (0.58, 0.54),
        ItemRole::Push | ItemRole::RatePush => (0.74, 0.62),
        ItemRole::Reach => (0.92, 0.74),
        ItemRole::Experiment => return (true, 0.0),
    };

    if let (Some(typ_diff), Some(gd)) = (
        ctx.model.typical_clear_diff.filter(|&d| d >= 2.0),
        gd_at(e.c, e.rate, ctx.model.params.rate_exponent).filter(|&g| g.is_finite() && g > 0.0),
    ) {
        let floor = typ_diff * diff_ratio * bias_scale;
        if gd < floor {
            let shortfall = (floor - gd) / floor.max(0.5);
            return (false, 4.5 * shortfall);
        }
        return (true, 0.0);
    }

    let skill_ref = ctx.model.skill(e.c.profile.primary_skill).frontier_nps;
    let nps_anchor = if skill_ref > 2.5 {
        skill_ref.min(ctx.model.typical_clear_nps.max(ctx.model.overall_frontier_nps))
    } else {
        ctx.model.typical_clear_nps.max(ctx.model.overall_frontier_nps)
    };
    if nps_anchor > 2.5 {
        let eff_nps = e.c.profile.avg_nps * e.rate;
        let floor = nps_anchor * nps_ratio * bias_scale;
        if eff_nps < floor {
            let shortfall = (floor - eff_nps) / floor.max(0.5);
            return (false, 3.2 * shortfall);
        }
    }

    (true, 0.0)
}

/// Hard floor excluding objectively trivial beginner charts for established players
/// (e.g., < 3★ maps for a 10★ player) so playlists never backfill empty slots with insulting picks.
fn is_trivially_below_level(ctx: &Ctx, e: &Evaluated) -> bool {
    if let (Some(typ_diff), Some(gd)) = (
        ctx.model.typical_clear_diff.filter(|&d| d >= 4.0),
        gd_at(e.c, e.rate, ctx.model.params.rate_exponent).filter(|&g| g.is_finite() && g > 0.0),
    ) {
        return gd < typ_diff * 0.30;
    }
    false
}

/// Comfort picks must be near-certain clears.
const COMFORT_MIN_P_CLEAR: f64 = 0.85;

/// Comfort and accuracy picks never sit above the difficulty the player typically clears.
fn above_comfort_ceiling(ctx: &Ctx, e: &Evaluated) -> bool {
    match (
        ctx.model.typical_clear_diff.filter(|&d| d >= 2.0),
        gd_at(e.c, e.rate, ctx.model.params.rate_exponent).filter(|&g| g.is_finite() && g > 0.0),
    ) {
        (Some(typ), Some(gd)) => gd > typ * 0.95,
        _ => false,
    }
}

/// Today's session as a ramp: warm-ups first (easiest first), then everything else from the
/// most to the least likely to hit the target, so the session does not jump straight from
/// comfort to the hardest chart.
fn ramp_order(items: &mut [PlannedItem]) {
    items.sort_by(|a, b| {
        let wa = a.role != ItemRole::WarmUp;
        let wb = b.role != ItemRole::WarmUp;
        wa.cmp(&wb)
            .then(b.p_target.total_cmp(&a.p_target))
            .then(b.predicted_acc.total_cmp(&a.predicted_acc))
    });
}

/// Score one evaluated chart for a role. `None` = not eligible.
fn score_role(ctx: &Ctx, role: ItemRole, e: &Evaluated) -> Option<(f64, String, bool)> {
    if role != ItemRole::Experiment && is_trivially_below_level(ctx, e) {
        return None;
    }
    let p = &e.c.profile;
    let pr = &e.pred;
    let z = pr.zone;
    let t = ctx.target;
    let u = ctx.u;
    let now = ctx.cfg.now_ms;
    let len_s = p.length_s();
    let (meets_floor, floor_penalty) = role_floor_penalty(ctx, role, e);
    let unfamiliar_bonus = if e.c.times_played == 0 { 0.28 } else { 0.0 };
    let out = match role {
        ItemRole::Experiment => return None,
        ItemRole::WarmUp => {
            if !matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce)
                || pr.p_clear < COMFORT_MIN_P_CLEAR
                || above_comfort_ceiling(ctx, e)
            {
                return None;
            }
            let desired = (t + 0.45 * u).min(98.5);
            let zone_bonus = match z {
                DifficultyZone::Reinforce => 0.18,
                DifficultyZone::Comfort => 0.10,
                _ => 0.0,
            };
            let s = 1.0 - 0.65 * (pr.centered_predicted_acc - desired).abs() / u - 0.08 * p.transition_complexity
                - ((len_s - 120.0).abs() / 240.0).min(0.6)
                + zone_bonus
                - floor_penalty
                + if e.c.times_played > 0 { 0.1 } else { 0.0 };
            (s, "Comfortable rhythm to warm up and reinforce clean timing.".to_string())
        }
        ItemRole::Push => {
            let allow_near_breakthrough = !ctx.tired
                && z == DifficultyZone::Breakthrough
                && (ctx.cfg.push_bias > 0.3 || (ctx.cfg.push_bias >= 0.0 && pr.p_clear >= 0.45));
            let ok = z == DifficultyZone::RazorsEdge
                || allow_near_breakthrough
                || (z == DifficultyZone::Reinforce && ctx.cfg.push_bias < -0.3);
            if !ok {
                return None;
            }
            let zone_bonus = if z == DifficultyZone::RazorsEdge { 0.18 } else { 0.0 };
            let s = 1.0 - 1.5 * (pr.p_target - ctx.push_p).abs()
                + zone_bonus
                + unfamiliar_bonus
                - floor_penalty;
            (s, format!("Sits right at your {} performance ceiling.", pr.dominant_skill.label()))
        }
        ItemRole::Reach => {
            if z != DifficultyZone::Breakthrough || pr.p_clear < 0.22 {
                return None;
            }
            let s = 1.0 - 1.6 * (pr.p_clear - 0.42).abs()
                + 0.45 * if e.c.times_played == 0 { 1.0 } else { 0.0 }
                - floor_penalty;
            (s, format!("Breakthrough candidate slightly beyond your {} frontier ({:.0}% clear chance).", pr.dominant_skill.label(), pr.p_clear * 100.0))
        }
        ItemRole::Weakness => {
            let ok = matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge)
                || (z == DifficultyZone::Breakthrough && !ctx.tired && pr.p_clear >= 0.40);
            if !ok {
                return None;
            }
            let (f, label) = weakness_focus(ctx, p);
            if f < 0.15 {
                return None;
            }
            let zb = match z {
                DifficultyZone::RazorsEdge => 0.28,
                DifficultyZone::Reinforce => 0.22,
                DifficultyZone::Breakthrough => 0.12,
                DifficultyZone::Comfort => 0.0,
                _ => 0.0,
            };
            (
                1.5 * f + zb + 0.15 * if e.c.times_played == 0 { 1.0 } else { 0.0 } - floor_penalty,
                format!("Targets {label}."),
            )
        }
        ItemRole::Validation => {
            // Unfamiliar held-out charts matched to targeted weaknesses or recent focus to test genuine transfer.
            if e.c.times_played > 0 || !matches!(z, DifficultyZone::Reinforce | DifficultyZone::RazorsEdge) {
                return None;
            }
            let (f, label) = weakness_focus(ctx, p);
            let s = 0.12 * f - floor_penalty;
            let why = if !label.is_empty() && f >= 0.12 {
                format!("Unfamiliar validation chart to test transferable improvement in {label}.")
            } else {
                format!("Unfamiliar {} chart to validate transferable skill outside memorised songs.", p.primary_skill.label())
            };
            (s, why)
        }
        ItemRole::Stamina => {
            if !matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge) || len_s < 120.0 {
                return None;
            }
            let sustain = p.stamina_windows_nps[3].1 / p.peak_nps.max(0.1);
            let zb = match z {
                DifficultyZone::RazorsEdge => 0.25,
                DifficultyZone::Reinforce => 0.18,
                _ => 0.0,
            };
            let s = 0.8 * p.skill_share[Skillset::Stamina.index()]
                + 0.6 * (len_s.min(360.0) / 360.0)
                + 0.4 * sustain.min(1.0)
                + zb
                - 0.35 * (p.spikeiness - 1.0)
                - floor_penalty;
            (s, format!("Sustained patterns over a {len_s:.0}-second chart."))
        }
        ItemRole::SightRead => {
            if !matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge) || !is_fresh_read(e.c, now) {
                return None;
            }
            let fresh = if e.c.times_played == 0 { 2.0 } else { 0.8 };
            let zb = match z {
                DifficultyZone::RazorsEdge => 0.22,
                DifficultyZone::Reinforce => 0.18,
                _ => 0.0,
            };
            let s = fresh
                + zb
                + 0.35 * (1.0 - (pr.p_target - 0.52).abs() * 2.0).max(0.0)
                - floor_penalty;
            let why = if e.c.times_played == 0 { "Chart you have never played." } else { "Last played at least 60 days ago." };
            (s, why.to_string())
        }
        ItemRole::Accuracy => {
            if !matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge)
                || above_comfort_ceiling(ctx, e)
            {
                return None;
            }
            let room = match e.c.best_acc {
                Some(b) if b < t + 0.5 * u - ctx.model.params.ew_offset_penalty_pp => 0.2,
                _ => 0.0,
            };
            let zb = match z {
                DifficultyZone::Reinforce => 0.18,
                DifficultyZone::Comfort => 0.10,
                _ => 0.0,
            };
            let s = 1.0 - (pr.centered_predicted_acc - (t + 0.18 * u)).abs() / u - 0.06 * (p.spikeiness - 1.0)
                - 0.1 * p.transition_complexity
                + zb
                - floor_penalty
                + room;
            (s, "Smooth patterns for practising precise timing.".to_string())
        }
        ItemRole::Exploration => {
            if !matches!(z, DifficultyZone::Comfort | DifficultyZone::Reinforce | DifficultyZone::RazorsEdge) {
                return None;
            }
            let zb = match z {
                DifficultyZone::RazorsEdge | DifficultyZone::Reinforce => 0.18,
                _ => 0.0,
            };
            let s = 0.15 * unfamiliar_bonus + zb - floor_penalty;
            (
                s,
                format!("Builds a clearer picture of your {} skill.", p.primary_skill.label()),
            )
        }
        ItemRole::RatePush => {
            if !matches!(z, DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough) {
                return None;
            }
            let s = 1.0 - 2.0 * (pr.p_target - ctx.push_p).abs() - 0.5 * floor_penalty;
            (
                s,
                format!(
                    "{} clean {} at 1.0x. Try {}.",
                    e.c.clean_clears_at_1x,
                    if e.c.clean_clears_at_1x == 1 { "clear" } else { "clears" },
                    rate_label(e.rate)
                ),
            )
        }
    };
    let exempt = role == ItemRole::RatePush;
    Some((out.0 + base_adjust(ctx, e.c, exempt), out.1, meets_floor))
}

fn score_all(ctx: &Ctx, role: ItemRole, evals: &[Evaluated]) -> Vec<Scored> {
    evals
        .iter()
        .filter_map(|e| {
            score_role(ctx, role, e).map(|(score, reason, meets_floor)| Scored {
                idx: e.idx,
                rate: e.rate,
                score,
                role,
                preferred: match role {
                    ItemRole::WarmUp | ItemRole::Accuracy => {
                        meets_floor && matches!(e.pred.zone, DifficultyZone::Comfort | DifficultyZone::Reinforce)
                    }
                    ItemRole::RatePush => e.c.clean_clears_at_1x >= 2 && meets_floor,
                    ItemRole::Reach => e.c.times_played == 0 && meets_floor,
                    ItemRole::Push => meets_floor && e.pred.zone == DifficultyZone::RazorsEdge,
                    ItemRole::Weakness | ItemRole::Stamina => meets_floor,
                    // Unplayed charts always rank ahead of stale ones; score handles the floor.
                    ItemRole::SightRead => e.c.times_played == 0,
                    ItemRole::Exploration | ItemRole::Validation => preferred_probe(e.c, &e.pred) && meets_floor,
                    _ => false,
                },
                information_gain: matches!(role, ItemRole::Exploration | ItemRole::Validation)
                    .then(|| InformationGain::new(ctx.model, &e.c.profile, &e.pred)),
                reason,
            })
        })
        .collect()
}

fn best_rate_push<'a>(
    ctx: &Ctx,
    evals: &[Evaluated<'a>],
    min_clears: usize,
    min_groups: usize,
) -> Option<(f64, Vec<Evaluated<'a>>)> {
    let mut best = None;
    let mut best_counts = (0, 0);
    for rate in RATE_PUSH_RATES {
        let at_rate: Vec<_> = evals.iter()
            .filter(|e| e.c.clean_clears_at_1x >= min_clears)
            .map(|e| evaluate(ctx, e.idx, e.c, rate))
            .filter(|e| matches!(e.pred.zone, DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough))
            .collect();
        let groups: HashSet<_> = at_rate.iter().map(|e| group_key(e.c)).collect();
        if groups.len() < min_groups {
            continue;
        }
        let push_groups: HashSet<_> = at_rate.iter()
            .filter(|e| e.pred.zone == DifficultyZone::RazorsEdge)
            .map(|e| group_key(e.c))
            .collect();
        let counts = (push_groups.len(), groups.len());
        if counts > best_counts {
            best = Some((rate, at_rate));
            best_counts = counts;
        }
    }
    best
}

/// Greedy pick with jitter, cross-playlist reuse penalty, mapset de-duplication and an
/// optional per-skillset cap for variety.
fn select(
    mut pool: Vec<Scored>,
    n: usize,
    rng: &mut XorShift64,
    usage: &HashMap<usize, usize>,
    taken_groups: &mut HashSet<String>,
    taken_idx: &mut HashSet<usize>,
    cands: &[CandidateChart],
    skill_cap: Option<usize>,
) -> Vec<Scored> {
    if pool.first().is_some_and(|s| s.information_gain.is_some()) {
        return select_information_probes(pool, n, usage, taken_groups, taken_idx, cands, skill_cap);
    }
    for s in &mut pool {
        s.score += rng.next_f64() * JITTER - REUSE_PENALTY * *usage.get(&s.idx).unwrap_or(&0) as f64;
    }
    pool.sort_by(|a, b| b.preferred.cmp(&a.preferred).then(b.score.total_cmp(&a.score)).then(a.idx.cmp(&b.idx)));
    let mut per_skill: HashMap<Skillset, usize> = HashMap::new();
    let mut out = Vec::new();
    for s in pool {
        if out.len() >= n {
            break;
        }
        let c = &cands[s.idx];
        let g = group_key(c);
        if taken_idx.contains(&s.idx) || taken_groups.contains(&g) {
            continue;
        }
        if let Some(cap) = skill_cap {
            let cnt = per_skill.entry(c.profile.primary_skill).or_insert(0);
            if *cnt >= cap {
                continue;
            }
            *cnt += 1;
        }
        taken_groups.insert(g);
        taken_idx.insert(s.idx);
        out.push(s);
    }
    out
}

fn select_information_probes(
    mut pool: Vec<Scored>,
    n: usize,
    usage: &HashMap<usize, usize>,
    taken_groups: &mut HashSet<String>,
    taken_idx: &mut HashSet<usize>,
    cands: &[CandidateChart],
    skill_cap: Option<usize>,
) -> Vec<Scored> {
    let mut variances = [0.0; ALL_SKILLSETS.len()];
    let mut counts = [0; ALL_SKILLSETS.len()];
    for pick in &pool {
        let gain = pick.information_gain.expect("information probe");
        variances[gain.skill.index()] = gain.prior_variance;
    }
    let mut selected = Vec::new();
    while selected.len() < n {
        let best = pool.iter().enumerate().filter_map(|(i, pick)| {
            let gain = pick.information_gain?;
            let skill = gain.skill.index();
            if taken_idx.contains(&pick.idx) || taken_groups.contains(&group_key(&cands[pick.idx]))
                || skill_cap.is_some_and(|cap| counts[skill] >= cap)
            {
                return None;
            }
            let reduction = gain.reduction(variances[skill]);
            let preference = pick.score - REUSE_PENALTY * *usage.get(&pick.idx).unwrap_or(&0) as f64;
            Some((i, pick.preferred, reduction, (gain.p_clear - 0.85).abs(), preference, pick.idx))
        }).max_by(|a, b| {
            a.1.cmp(&b.1)
                .then(a.2.total_cmp(&b.2))
                .then(b.3.total_cmp(&a.3))
                .then(a.4.total_cmp(&b.4))
                .then(b.5.cmp(&a.5))
        });
        let Some((i, _, reduction, _, _, _)) = best else { break };
        let mut pick = pool.swap_remove(i);
        let skill = cands[pick.idx].profile.primary_skill.index();
        variances[skill] = (variances[skill] - reduction).max(0.001);
        counts[skill] += 1;
        taken_groups.insert(group_key(&cands[pick.idx]));
        taken_idx.insert(pick.idx);
        pick.score = reduction;
        selected.push(pick);
    }
    selected
}

fn to_item(ctx: &Ctx, cands: &[CandidateChart], s: &Scored) -> PlannedItem {
    let c = &cands[s.idx];
    let e = evaluate(ctx, s.idx, c, s.rate);
    PlannedItem {
        md5: c.md5.clone(),
        chart_id: c.chart_id,
        map_id: c.map_id,
        mapset_id: c.mapset_id,
        title: c.title.clone(),
        artist: c.artist.clone(),
        difficulty_name: c.difficulty_name.clone(),
        creator: c.creator.clone(),
        background_path: c.background_path.clone(),
        rate: s.rate,
        game_difficulty: gd_at(c, s.rate, ctx.model.params.rate_exponent),
        avg_nps: c.profile.avg_nps * s.rate,
        p_clear: e.pred.p_clear,
        predicted_acc: e.pred.predicted_acc,
        centered_predicted_acc: e.pred.centered_predicted_acc,
        interval_lo: e.pred.interval_lo,
        interval_hi: e.pred.interval_hi,
        centered_interval_lo: e.pred.centered_interval_lo,
        centered_interval_hi: e.pred.centered_interval_hi,
        predicted_misses: e.pred.predicted_misses,
        misses_lo: e.pred.misses_lo,
        misses_hi: e.pred.misses_hi,
        predicted_mad_ms: e.pred.predicted_mad_ms,
        mad_lo: e.pred.mad_lo,
        mad_hi: e.pred.mad_hi,
        predicted_bias_ms: e.pred.predicted_bias_ms,
        p_target: e.pred.p_target,
        target_acc: ctx.target,
        zone: e.pred.zone,
        role: s.role,
        primary_skill: c.profile.primary_skill,
        reason: s.reason.clone(),
        what_it_challenges: what_it_challenges(&c.profile, &e.pred, s.rate),
        confidence_level: Some(e.pred.confidence_level),
        confidence_score: e.pred.confidence_score,
        confidence_note: e.pred.confidence_note.clone(),
        is_unfamiliar: c.times_played == 0,
        struggle_sections: e.pred.struggle_sections.clone(),
        deterioration_hypotheses: e.pred.deterioration_hypotheses.clone(),
        pattern_summary: pattern_summary(&c.profile),
        pattern_tags: pattern_tags(&c.profile),
        length_ms: c.profile.length_ms,
        score: s.score,
    }
}

/// Role counts for Today's Recommendations, adapted to the player's state.
pub fn session_mix(model: &PlayerSkillModel, cfg: &PlannerConfig, n: usize) -> Vec<(ItemRole, usize)> {
    use ItemRole::*;
    let mut f: Vec<(ItemRole, f64)> = vec![
        (WarmUp, 0.2),
        (Accuracy, 0.05),
        (SightRead, 0.1),
        (Push, 0.3),
        (Weakness, 0.15),
        (Reach, 0.1),
        (Stamina, 0.1),
    ];
    let set = |f: &mut Vec<(ItemRole, f64)>, r: ItemRole, d: f64| {
        if let Some(x) = f.iter_mut().find(|x| x.0 == r) {
            x.1 = (x.1 + d).max(0.0);
        }
    };
    let beginner = model.n_plays < 30 || model.mean_observed_sigma() > 0.3;
    let imbalanced = model.skill_imbalance >= 0.25 || model.hand_profile.hand_gap_ms.is_some_and(|g| g >= 3.0);
    let tired = model.is_rusty || cfg.in_session_fatigue;
    if beginner {
        set(&mut f, SightRead, 0.15);
        set(&mut f, Push, -0.05);
        set(&mut f, Reach, -0.05);
        set(&mut f, Weakness, -0.05);
    }
    if imbalanced {
        set(&mut f, Weakness, 0.15);
        set(&mut f, Push, -0.1);
        set(&mut f, Accuracy, -0.05);
    }
    if tired {
        set(&mut f, Reach, -1.0);
        set(&mut f, Stamina, -1.0);
        set(&mut f, WarmUp, 0.15);
        set(&mut f, Accuracy, 0.1);
        set(&mut f, Push, -0.1);
    }
    let total: f64 = f.iter().map(|x| x.1).sum();
    let mut alloc: Vec<(ItemRole, usize, f64)> = f
        .iter()
        .map(|&(r, w)| {
            let q = w / total * n as f64;
            (r, q.floor() as usize, q - q.floor())
        })
        .collect();
    let mut assigned: usize = alloc.iter().map(|x| x.1).sum();
    while assigned < n {
        let Some(best) = (0..alloc.len())
            .filter(|&i| f[i].1 > 0.0)
            .max_by(|&a, &b| alloc[a].2.total_cmp(&alloc[b].2).then(b.cmp(&a)))
        else {
            break;
        };
        alloc[best].1 += 1;
        alloc[best].2 = -1.0;
        assigned += 1;
    }
    if n >= 3 && alloc[0].1 == 0 {
        // Always start with at least one warm-up chart.
        if let Some(i) = (1..alloc.len()).max_by_key(|&i| alloc[i].1) {
            alloc[i].1 -= 1;
            alloc[0].1 += 1;
        }
    }
    alloc.into_iter().filter(|x| x.1 > 0).map(|x| (x.0, x.1)).collect()
}

fn slot_role(slot: PlaylistSlot) -> ItemRole {
    match slot {
        PlaylistSlot::TodaysSession | PlaylistSlot::PushLimits => ItemRole::Push,
        PlaylistSlot::Breakthrough => ItemRole::Reach,
        PlaylistSlot::WarmUp => ItemRole::WarmUp,
        PlaylistSlot::WeaknessTraining => ItemRole::Weakness,
        PlaylistSlot::ProgressValidation => ItemRole::Validation,
        PlaylistSlot::Stamina => ItemRole::Stamina,
        PlaylistSlot::SightReading => ItemRole::SightRead,
        PlaylistSlot::AccuracyTraining => ItemRole::Accuracy,
        PlaylistSlot::SkillsetExploration => ItemRole::Exploration,
        PlaylistSlot::RatePush => ItemRole::RatePush,
        PlaylistSlot::Experiments => ItemRole::Experiment,
    }
}

fn slot_rationale(slot: PlaylistSlot, ctx: &Ctx) -> String {
    let m = ctx.model;
    match slot {
        PlaylistSlot::TodaysSession => {
            let mut why = Vec::new();
            if m.is_rusty {
                why.push(format!("{:.0} days since your last play, so it eases in", m.rust_days));
            }
            if ctx.cfg.in_session_fatigue {
                why.push("you seem fatigued, so breakthrough picks are paused".to_string());
            }
            if let Some(s) = m.weakest_skill
                && m.skill_imbalance >= 0.25
            {
                why.push(format!("extra {} work", s.label()));
            }
            if why.is_empty() {
                "Balanced session around your current multidimensional frontier.".to_string()
            } else {
                format!("Balanced session: {}.", why.join("; "))
            }
        }
        PlaylistSlot::PushLimits => format!(
            "The Razor's Edge: unfamiliar-prioritised charts sitting directly at your multidimensional ceiling (~{:.0}% chance of reaching {}).",
            ctx.push_p * 100.0,
            pct(ctx.target)
        ),
        PlaylistSlot::Breakthrough => {
            if ctx.tired {
                "Slightly beyond your demonstrated ability, yet realistically clearable — paused from Today's session while fatigue or rust is active, but available here whenever you want to push.".to_string()
            } else {
                "Slightly beyond your demonstrated ability, yet realistically clearable — prioritised for unfamiliar charts.".to_string()
            }
        }
        PlaylistSlot::WeaknessTraining => {
            let mut focus: Vec<_> = ctx.focus.iter().collect();
            focus.sort_by(|a, b| b.severity.total_cmp(&a.severity));
            let labels: Vec<_> = focus.iter().take(3).map(|w| w.label.as_str()).collect();
            if labels.is_empty() {
                "More plays will help identify which skills to practise.".to_string()
            } else {
                format!("Targeted training for {}.", labels.join(", "))
            }
        }
        PlaylistSlot::ProgressValidation => {
            "Unfamiliar held-out charts matched to your focus areas to verify genuine transferable gains instead of memorisation.".to_string()
        }
        PlaylistSlot::Stamina => format!(
            "You currently hold ~75% of burst density for about {:.0}s; these charts extend that.",
            m.stamina.comfortable_length_s
        ),
        PlaylistSlot::SightReading => "Only charts you have never played or not touched for 60+ days.".to_string(),
        PlaylistSlot::AccuracyTraining => "Smooth charts for precise timing, with comfort picks first.".to_string(),
        PlaylistSlot::SkillsetExploration => {
            "Skillsets with the fewest observations, so predictions there become trustworthy.".to_string()
        }
        PlaylistSlot::RatePush => "Charts you clear cleanly at 1.0x, played faster.".to_string(),
        PlaylistSlot::Experiments => "Follow each chart’s instructions to collect controlled comparisons.".to_string(),
        PlaylistSlot::WarmUp => "Comfort Zone: comfortable & reinforcing picks to settle your timing.".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------

pub fn plan_all_playlists(
    model: &PlayerSkillModel,
    candidates: &[CandidateChart],
    weaknesses: &[WeaknessSignal],
    cfg: &PlannerConfig,
) -> FullTrainingPlan {
    let bias = cfg.push_bias.clamp(-1.0, 1.0);
    let target = cfg
        .target_acc
        .unwrap_or_else(|| model.target_acc - 2.0 * bias)
        .clamp(80.0, 99.5);
    let ctx = Ctx {
        model,
        cfg,
        target,
        u: (100.0 - target).max(1.0),
        push_p: (0.40 - 0.15 * bias).clamp(0.15, 0.65),
        tired: model.is_rusty || cfg.in_session_fatigue,
        focus: derive_focus(model, weaknesses, &cfg.suppressed_weakness_keys),
    };
    let n = cfg.playlist_size.max(1);
    let mut rng = XorShift64::new(cfg.seed);
    let mut notes = Vec::new();

    let eligible: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.user_pref >= 0 && c.profile.key_count == model.key_count)
        .map(|(i, _)| i)
        .collect();
    let excluded = candidates.len() - eligible.len();
    if excluded > 0 {
        notes.push(format!("{excluded} charts excluded (marked \"Not for me\" or a different key count)."));
    }
    let evals: Vec<Evaluated> = eligible.iter().map(|&i| evaluate(&ctx, i, &candidates[i], 1.0)).collect();

    let enabled = |s: PlaylistSlot| cfg.enabled_slots.as_ref().is_none_or(|v| v.contains(&s));
    let mut order: Vec<PlaylistSlot> = CORE_SLOTS[1..].to_vec();
    if cfg.include_rate_push {
        order.push(PlaylistSlot::RatePush);
    }
    // Today's session is built last so it can draw from everything without starving others.
    order.push(PlaylistSlot::TodaysSession);
    if !cfg.experiment_md5s.is_empty() {
        order.push(PlaylistSlot::Experiments);
    }

    let mut usage: HashMap<usize, usize> = HashMap::new();
    let mut playlists: Vec<PlannedPlaylist> = Vec::new();
    let mut mix_used = Vec::new();
    for slot in order {
        if !enabled(slot) {
            continue;
        }
        let mut groups = HashSet::new();
        let mut taken = HashSet::new();
        let mut rate = None;
        let picks: Vec<Scored> = match slot {
            PlaylistSlot::Experiments => {
                let by_md5: HashMap<_, _> = eligible
                    .iter()
                    .rev()
                    .map(|&idx| (candidates[idx].md5.to_ascii_lowercase(), idx))
                    .collect();
                cfg.experiment_md5s
                    .iter()
                    .filter_map(|(md5, instruction, rate)| {
                        let idx = *by_md5.get(&md5.to_ascii_lowercase())?;
                        if !rate.is_finite() || *rate <= 0.0 {
                            return None;
                        }
                        let evaluated = evaluate(&ctx, idx, &candidates[idx], *rate);
                        Some(Scored {
                            idx,
                            rate: *rate,
                            score: expected_skill_variance_reduction(model, &evaluated.c.profile, &evaluated.pred),
                            role: ItemRole::Experiment,
                            preferred: false,
                            information_gain: None,
                            reason: instruction.clone(),
                        })
                    })
                    .collect()
            }
            PlaylistSlot::TodaysSession => {
                let mix = session_mix(model, cfg, n);
                mix_used = mix.clone();
                // Tester feedback: one comfort pick followed by five ceiling charts "just kills you".
                // Unless the player asks to push, only Push/Reach picks sit at the ceiling; the other
                // roles use solid, reinforcing charts so the session ramps instead of jumping.
                let gentle_by_idx: HashMap<(usize, u64), bool> = evals
                    .iter()
                    .map(|e| ((e.idx, e.rate.to_bits()), matches!(e.pred.zone, DifficultyZone::Comfort | DifficultyZone::Reinforce)))
                    .collect();
                let mut all = Vec::new();
                for &(role, k) in &mix {
                    let mut pool = score_all(&ctx, role, &evals);
                    if cfg.push_bias <= 0.3 && !matches!(role, ItemRole::Push | ItemRole::Reach | ItemRole::WarmUp) {
                        let gentle: Vec<Scored> =
                            pool.iter().filter(|s| gentle_by_idx.get(&(s.idx, s.rate.to_bits())).copied().unwrap_or(false)).cloned().collect();
                        if gentle.len() >= k {
                            pool = gentle;
                        }
                    }
                    all.extend(select(pool, k, &mut rng, &usage, &mut groups, &mut taken, candidates, None));
                }
                // Backfill with push / comfort picks if some role had no eligible charts.
                if all.len() < n {
                    let fill_role = if ctx.tired { ItemRole::WarmUp } else { ItemRole::Push };
                    let pool = score_all(&ctx, fill_role, &evals);
                    let more = n - all.len();
                    all.extend(select(pool, more, &mut rng, &usage, &mut groups, &mut taken, candidates, None));
                }
                all
            }
            PlaylistSlot::RatePush => {
                let best = best_rate_push(&ctx, &evals, 2, 4)
                    .or_else(|| best_rate_push(&ctx, &evals, 1, 1));
                match best {
                    Some((r, ev)) => {
                        rate = Some(r);
                        let pool = score_all(&ctx, ItemRole::RatePush, &ev);
                        select(pool, n, &mut rng, &usage, &mut groups, &mut taken, candidates, None)
                    }
                    None => {
                        notes.push("Rate Push needs a clean 1.0x clear on a chart suited to a faster rate.".to_string());
                        Vec::new()
                    }
                }
            }
            _ => {
                let role = slot_role(slot);
                let pool = score_all(&ctx, role, &evals);
                let cap = matches!(slot, PlaylistSlot::PushLimits | PlaylistSlot::SkillsetExploration)
                    .then(|| n.div_ceil(3).max(2));
                select(pool, n, &mut rng, &usage, &mut groups, &mut taken, candidates, cap)
            }
        };
        for p in &picks {
            *usage.entry(p.idx).or_insert(0) += 1;
        }
        let mut items: Vec<PlannedItem> = picks.iter().map(|s| to_item(&ctx, candidates, s)).collect();
        if slot == PlaylistSlot::TodaysSession {
            ramp_order(&mut items);
        } else if slot == PlaylistSlot::WarmUp {
            items.sort_by(|a, b| b.p_target.total_cmp(&a.p_target));
        }
        if slot != PlaylistSlot::Experiments && items.len() < n {
            notes.push(format!(
                "{}: only {} of {} slots could be filled with charts in the right zone.",
                slot.default_name(),
                items.len(),
                n
            ));
        }
        playlists.push(PlannedPlaylist {
            slot,
            slot_key: slot.slot_key().to_string(),
            name: slot.playlist_name(rate),
            creator: PLAYLIST_CREATOR.to_string(),
            description: slot.immutable_description().to_string(),
            rate,
            rationale: slot_rationale(slot, &ctx),
            items,
        });
    }
    // Present Today's session first.
    playlists.sort_by_key(|p| if p.slot == PlaylistSlot::TodaysSession { 0 } else { 1 });
    if model.calibration.status != crate::skill_model::CalibrationStatus::Calibrated {
        notes.push(format!("Model status: {}", model.calibration.verdict));
    }

    FullTrainingPlan {
        planner_version: PLANNER_VERSION.to_string(),
        model_version: model.model_version.clone(),
        generated_at_ms: cfg.now_ms,
        target_acc: target,
        session_mix: mix_used,
        playlists,
        notes,
    }
}

/// Human-readable zone label for UIs.
pub fn zone_label(z: DifficultyZone) -> &'static str {
    zone_name(z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_profile::synthetic_profile;
    use crate::skill_model::synth::{self, Player};
    use crate::skill_model::{PlayObservation, PlayerSkillModel, build_skill_model};
    use crate::stats::Rng;

    const NOW: i64 = 1_700_000_000_000 + 120 * DAY_MS;

    #[test]
    fn information_gain_is_reduced_after_selecting_a_skill() {
        let mut model = model();
        for state in &mut model.skills {
            state.sigma = if state.skill == Skillset::Stream { 0.60 } else { 0.59 };
        }
        model.params.acc_slope = 20.0;
        model.params.residual_sd_pp = 2.0;
        let charts = [
            cand(0, synthetic_profile(Skillset::Stream, 8.0, None, 120.0, 1.2, 0.4)),
            cand(1, synthetic_profile(Skillset::Stream, 8.0, None, 120.0, 1.2, 0.4)),
            cand(2, synthetic_profile(Skillset::Technical, 8.0, None, 120.0, 1.2, 0.4)),
        ];
        let cfg = cfg();
        let ctx = Ctx {
            model: &model, cfg: &cfg, target: 95.0, u: 5.0, push_p: 0.4,
            tired: false, focus: Vec::new(),
        };
        let evals: Vec<_> = charts.iter().enumerate().map(|(i, chart)| {
            let mut evaluated = evaluate(&ctx, i, chart, 1.0);
            evaluated.pred.p_clear = 0.85;
            evaluated.pred.centered_predicted_acc = 95.0;
            evaluated.pred.zone = DifficultyZone::Reinforce;
            evaluated
        }).collect();
        let gain = expected_skill_variance_reduction(&model, &charts[0].profile, &evals[0].pred);
        let noise = (2.0_f64 / 20.0).powi(2) / (0.6_f64.sqrt() * (0.6 * charts[0].profile.note_count as f64 / 200.0).clamp(0.3, 1.0));
        assert!((gain - 0.85 * 0.36_f64.powi(2) / (0.36 + noise)).abs() < 1e-12);
        for role in [ItemRole::Exploration, ItemRole::Validation] {
            let picks = select(
                score_all(&ctx, role, &evals), 2, &mut XorShift64::new(1),
                &HashMap::new(), &mut HashSet::new(), &mut HashSet::new(), &charts, None,
            );
            assert_eq!(picks.iter().map(|pick| pick.idx).collect::<Vec<_>>(), [0, 2]);
        }
    }

    fn model() -> PlayerSkillModel {
        let pl = Player { start_ms: NOW - 80 * DAY_MS, ..Player::default() };
        let obs = synth::generate(150, 21, &pl);
        build_skill_model(&obs, 4, Some(96.0), NOW)
    }

    fn cand(i: usize, profile: ChartProfile) -> CandidateChart {
        CandidateChart {
            md5: format!("md5-{i}"),
            chart_id: Some(i as i64),
            map_id: Some(1000 + i as i64),
            mapset_id: Some(500 + i as i64),
            title: format!("Song {i}"),
            artist: format!("Artist {}", i % 7),
            difficulty_name: "Hard".into(),
            creator: "mapper".into(),
            background_path: None,
            difficulties_by_rate: vec![],
            profile,
            times_played: 0,
            last_played_ms: None,
            best_acc: None,
            clean_clears_at_1x: 0,
            user_pref: 0,
        }
    }

    /// Realistic 60-chart library spread around the model's frontier in every skillset.
    fn library(m: &PlayerSkillModel) -> Vec<CandidateChart> {
        let mut rng = Rng::new(99);
        let offsets = [-0.45, -0.3, -0.18, -0.08, 0.0, 0.06, 0.12, 0.2, 0.3];
        let mut v = Vec::new();
        for i in 0..60 {
            let primary = synth::PATTERN_SKILLS[i % 7];
            let secondary = synth::PATTERN_SKILLS[(i + 3) % 7];
            let off = offsets[i % offsets.len()];
            let mu_p = m.skill(primary).mu;
            let mu_s = m.skill(secondary).mu;
            let long = i % 5 == 0;
            let len = if long { 210.0 + 40.0 * rng.next_f64() } else { 70.0 + 90.0 * rng.next_f64() };
            let spik = if i % 6 == 1 { 3.5 } else { 1.1 + 0.5 * rng.next_f64() };
            let prof = synthetic_profile(
                primary,
                (mu_p + off).exp(),
                Some((secondary, (mu_s + off - 0.2).exp(), 0.25)),
                len,
                spik,
                1.0 + rng.next_f64(),
            );
            let mut c = cand(i, prof);
            match i % 4 {
                0 => {}
                1 => {
                    c.times_played = 3;
                    c.last_played_ms = Some(NOW - 10 * DAY_MS);
                    c.best_acc = Some(96.5);
                    c.clean_clears_at_1x = 2;
                }
                2 => {
                    c.times_played = 1;
                    c.last_played_ms = Some(NOW - 90 * DAY_MS);
                    c.best_acc = Some(94.0);
                }
                _ => {
                    c.times_played = 5;
                    c.last_played_ms = Some(NOW - 3 * DAY_MS);
                    c.best_acc = Some(97.2);
                    c.clean_clears_at_1x = 4;
                }
            }
            v.push(c);
        }
        // Two difficulties of one mapset: must never share a playlist.
        v[8].mapset_id = v[9].mapset_id;
        v
    }

    fn cfg() -> PlannerConfig {
        PlannerConfig { now_ms: NOW, seed: 7, ..PlannerConfig::default() }
    }

    #[test]
    fn refuted_hand_weakness_is_suppressed_and_experiments_playlist_is_built() {
        let mut model = model();
        model.weakest_skill = None;
        model.hand_profile.weaker_hand = Some("left".into());
        model.hand_profile.hand_gap_ms = Some(6.0);
        let mut candidates = library(&model);
        candidates[0].profile.right_hand_load = 0.8;
        candidates[0].difficulties_by_rate = vec![(0.85, 8.0), (1.0, 18.0)];
        let weaknesses = [WeaknessSignal {
            key: "hand:right".into(),
            label: "right hand timing".into(),
            skill: None,
            pattern_key: None,
            lane: None,
            severity: 1.0,
        }];
        let mut config = serde_json::to_value(cfg()).unwrap();
        config["suppressed_weakness_keys"] = serde_json::json!(["hand:left", "hand:right"]);
        config["experiment_md5s"] = serde_json::json!([["MD5-0", "Repeat at 0.85x", 0.85]]);
        let config: PlannerConfig = serde_json::from_value(config).unwrap();
        let plan = plan_all_playlists(&model, &candidates, &weaknesses, &config);
        let weakness = plan.playlist(PlaylistSlot::WeaknessTraining).unwrap();
        assert!(!weakness.rationale.contains("hand timing"));
        assert!(weakness.items.is_empty());
        let experiment = plan.playlist(PlaylistSlot::Experiments).unwrap();
        assert_eq!(experiment.slot_key, "experiments");
        assert_eq!(experiment.name, "RhythmSync — Experimental Charts");
        assert_eq!(experiment.items.len(), 1);
        let item = &experiment.items[0];
        assert_eq!(item.md5, "md5-0");
        assert_eq!(item.rate, 0.85);
        assert_eq!(item.reason, "Repeat at 0.85x");
        assert_eq!(item.role, ItemRole::Experiment);
        let prediction = predict_chart_with_target(&model, &candidates[0].profile, 0.85, Some(8.0), plan.target_acc);
        assert_eq!(item.predicted_acc, prediction.predicted_acc);

        let disabled = PlannerConfig { enabled_slots: Some(vec![PlaylistSlot::WeaknessTraining]), ..config };
        let plan = plan_all_playlists(&model, &candidates, &weaknesses, &disabled);
        assert!(plan.playlist(PlaylistSlot::Experiments).is_none());
    }

    fn allowed(slot: PlaylistSlot, z: DifficultyZone) -> bool {
        use DifficultyZone::*;
        match slot {
            PlaylistSlot::WarmUp => matches!(z, Comfort | Reinforce),
            PlaylistSlot::AccuracyTraining => matches!(z, Comfort | Reinforce | RazorsEdge),
            PlaylistSlot::PushLimits => matches!(z, Reinforce | RazorsEdge | Breakthrough),
            PlaylistSlot::Breakthrough => z == Breakthrough,
            PlaylistSlot::ProgressValidation => matches!(z, Reinforce | RazorsEdge),
            PlaylistSlot::RatePush => matches!(z, RazorsEdge | Breakthrough),
            PlaylistSlot::Stamina | PlaylistSlot::SightReading | PlaylistSlot::SkillsetExploration => {
                matches!(z, Comfort | Reinforce | RazorsEdge)
            }
            PlaylistSlot::WeaknessTraining | PlaylistSlot::TodaysSession => z != Overwhelming,
            PlaylistSlot::Experiments => true,
        }
    }

    #[test]
    fn all_playlists_are_valid_distinct_and_zoned() {
        let m = model();
        let lib = library(&m);
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        assert_eq!(plan.playlists.len(), 11);
        assert_eq!(plan.playlists[0].slot, PlaylistSlot::TodaysSession);
        let names: HashSet<&str> = plan.playlists.iter().map(|p| p.name.as_str()).collect();
        let descs: HashSet<&str> = plan.playlists.iter().map(|p| p.description.as_str()).collect();
        assert_eq!(names.len(), 11);
        assert_eq!(descs.len(), 11);
        for pl in &plan.playlists {
            assert_eq!(pl.creator, "RhythmSync");
            assert_eq!(pl.description, pl.slot.immutable_description());
            if !matches!(pl.slot, PlaylistSlot::Breakthrough | PlaylistSlot::ProgressValidation) {
                assert!(pl.items.len() >= 4, "{} has {} items", pl.name, pl.items.len());
            }
            assert!(pl.items.len() <= 10);
            let md5s: HashSet<&str> = pl.items.iter().map(|i| i.md5.as_str()).collect();
            assert_eq!(md5s.len(), pl.items.len(), "duplicate chart in {}", pl.name);
            let sets: HashSet<i64> = pl.items.iter().filter_map(|i| i.mapset_id).collect();
            assert_eq!(sets.len(), pl.items.len(), "same mapset twice in {}", pl.name);
            for it in &pl.items {
                assert!(allowed(pl.slot, it.zone), "{}: {:?} item in {}", it.title, it.zone, pl.name);
                assert!(it.interval_lo <= it.predicted_acc && it.predicted_acc <= it.interval_hi);
                assert!((0.0..=1.0).contains(&it.p_target));
                assert!((0.0..=1.0).contains(&it.p_clear));
                assert_eq!(it.target_acc, 96.0);
                assert!(!it.reason.is_empty() && !it.pattern_summary.is_empty());
                assert!((1..=3).contains(&it.pattern_tags.len()));
                assert!(it.length_ms > 0);
            }
        }
        let rp = plan.playlist(PlaylistSlot::RatePush).unwrap();
        let r = rp.rate.unwrap();
        assert!(r > 1.0);
        assert!(rp.name.starts_with("RhythmSync — Rate Push ("));
        for it in &rp.items {
            assert_eq!(it.rate, r);
            let c = lib.iter().find(|c| c.md5 == it.md5).unwrap();
            assert!(c.clean_clears_at_1x >= 2);
        }
        let again = plan_all_playlists(&m, &lib, &[], &cfg());
        assert_eq!(serde_json::to_string(&plan).unwrap(), serde_json::to_string(&again).unwrap());
    }

    #[test]
    fn not_for_me_charts_are_excluded() {
        let m = model();
        let mut lib = library(&m);
        let banned: Vec<String> = lib.iter().step_by(3).map(|c| c.md5.clone()).collect();
        for c in lib.iter_mut().step_by(3) {
            c.user_pref = -1;
        }
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        for pl in &plan.playlists {
            for it in &pl.items {
                assert!(!banned.contains(&it.md5), "{} recommended a Not-for-me chart", pl.name);
            }
        }
        // Wrong key count is excluded too.
        let mut seven = lib.clone();
        for c in &mut seven {
            c.profile.key_count = 7;
        }
        let plan = plan_all_playlists(&m, &seven, &[], &cfg());
        assert!(plan.playlists.iter().all(|p| p.items.is_empty()));
    }

    #[test]
    fn fatigue_and_rust_suppress_reach_in_todays_session() {
        let m = model();
        let lib = library(&m);
        let normal = plan_all_playlists(&m, &lib, &[], &cfg());
        let today = normal.playlist(PlaylistSlot::TodaysSession).unwrap();
        assert!(today.items.iter().any(|i| i.role == ItemRole::Reach), "baseline session should include a reach pick");

        let tired_cfg = PlannerConfig { in_session_fatigue: true, ..cfg() };
        let mut rusty_model = m.clone();
        rusty_model.is_rusty = true;
        rusty_model.rust_days = 30.0;
        for plan in [plan_all_playlists(&m, &lib, &[], &tired_cfg), plan_all_playlists(&rusty_model, &lib, &[], &cfg())] {
            let today = plan.playlist(PlaylistSlot::TodaysSession).unwrap();
            assert!(!today.items.is_empty());
            assert!(today.items.iter().all(|i| i.role != ItemRole::Reach && i.zone != DifficultyZone::Breakthrough));
            assert!(!plan.session_mix.iter().any(|(r, _)| *r == ItemRole::Reach));
            let warm = today.items.iter().filter(|i| i.role == ItemRole::WarmUp).count();
            let warm_normal =
                normal.playlist(PlaylistSlot::TodaysSession).unwrap().items.iter().filter(|i| i.role == ItemRole::WarmUp).count();
            assert!(warm > warm_normal);
        }
    }

    #[test]
    fn sight_reading_only_uses_unplayed_or_stale_charts() {
        let m = model();
        let lib = library(&m);
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let sr = plan.playlist(PlaylistSlot::SightReading).unwrap();
        assert!(!sr.items.is_empty());
        let mut seen_stale = false;
        for it in &sr.items {
            let c = lib.iter().find(|c| c.md5 == it.md5).unwrap();
            assert!(
                c.times_played == 0 || c.last_played_ms.is_some_and(|t| NOW - t >= 60 * DAY_MS),
                "{} was played recently",
                c.title
            );
            // Unplayed charts always rank ahead of stale ones.
            if c.times_played > 0 {
                seen_stale = true;
            } else {
                assert!(!seen_stale, "unplayed chart ranked after a stale one");
            }
        }
    }

    #[test]
    fn stamina_prefers_long_sustained_over_short_bursts() {
        let m = model();
        let mut lib = library(&m);
        let mu = m.skill(Skillset::Stream).mu;
        // Same difficulty: 4 long smooth charts vs 4 short spiky burst charts.
        for k in 0..4 {
            let mut long = cand(100 + k, synthetic_profile(Skillset::Stream, (mu - 0.2).exp(), None, 240.0, 1.1, 1.0));
            long.title = format!("Marathon {k}");
            let mut burst = cand(200 + k, synthetic_profile(Skillset::Stream, (mu - 0.2).exp(), None, 75.0, 4.0, 1.0));
            burst.title = format!("Burst {k}");
            lib.push(long);
            lib.push(burst);
        }
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let st = plan.playlist(PlaylistSlot::Stamina).unwrap();
        assert!(st.items.iter().all(|i| !i.title.starts_with("Burst")));
        assert!(st.items.iter().all(|i| i.length_ms >= 120_000));
        let marathons = st.items.iter().filter(|i| i.title.starts_with("Marathon")).count();
        assert!(marathons >= 3, "expected the marathons to be picked, got {marathons}");
        let avg_spik = |items: &[PlannedItem]| {
            items.iter().map(|i| lib.iter().find(|c| c.md5 == i.md5).unwrap().profile.spikeiness).sum::<f64>()
                / items.len() as f64
        };
        let lib_avg = lib.iter().map(|c| c.profile.spikeiness).sum::<f64>() / lib.len() as f64;
        assert!(avg_spik(&st.items) < lib_avg);
    }

    #[test]
    fn weakness_training_targets_lagging_skill_and_hand() {
        let mut m = model();
        m.weakest_skill = Some(Skillset::Jackspeed);
        m.skill_imbalance = 0.4;
        m.hand_profile.weaker_hand = None;
        let lib = library(&m);
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let wt = plan.playlist(PlaylistSlot::WeaknessTraining).unwrap();
        assert!(!wt.items.is_empty());
        let rich = wt
            .items
            .iter()
            .filter(|i| lib.iter().find(|c| c.md5 == i.md5).unwrap().profile.skill_share[Skillset::Jackspeed.index()] >= 0.2)
            .count();
        assert!(rich * 10 >= wt.items.len() * 8, "{rich}/{} jack-rich", wt.items.len());
        // Imbalance raises the weakness share of today's session.
        assert!(plan.session_mix.iter().any(|&(r, k)| r == ItemRole::Weakness && k >= 3), "{:?}", plan.session_mix);

        // Weak left hand: left-heavy charts win.
        let mut m2 = model();
        m2.weakest_skill = None;
        m2.hand_profile.weaker_hand = None;
        let mut lib2 = library(&m2);
        for (k, c) in lib2.iter_mut().enumerate() {
            if k % 3 == 0 {
                c.profile.left_hand_load = 0.75;
                c.profile.right_hand_load = 0.25;
            }
        }
        let sig = WeaknessSignal {
            key: "hand:left".into(),
            label: "left hand timing".into(),
            skill: None,
            pattern_key: None,
            lane: None,
            severity: 0.8,
        };
        let plan = plan_all_playlists(&m2, &lib2, &[sig], &cfg());
        let wt = plan.playlist(PlaylistSlot::WeaknessTraining).unwrap();
        assert!(!wt.items.is_empty());
        for it in &wt.items {
            let c = lib2.iter().find(|c| c.md5 == it.md5).unwrap();
            assert!(c.profile.left_hand_load > 0.6, "{} is not left-heavy", c.title);
        }
    }

    #[test]
    fn center_lane_weakness_prefers_center_heavy_odd_mode_charts() {
        let m = model();
        let cfg = cfg();
        let ctx = Ctx {
            model: &m, cfg: &cfg, target: 96.0, u: 4.0, push_p: 0.4, tired: false,
            focus: vec![WeaknessSignal {
                key: "hand:center".into(), label: "Center lane timing".into(),
                skill: None, pattern_key: None, lane: None, severity: 1.0,
            }],
        };
        let mut p = library(&m).remove(0).profile;
        for keys in [5, 7, 9] {
            p.key_count = keys;
            p.lane_load = vec![1.0 / f64::from(keys); usize::from(keys)];
            assert_eq!(weakness_focus(&ctx, &p).0, 0.0);
            p.lane_load.fill(0.0);
            p.lane_load[usize::from(keys / 2)] = 1.0;
            let (score, label) = weakness_focus(&ctx, &p);
            assert!(score > 2.0);
            assert_eq!(label, "Center lane timing");
        }
        p.key_count = 8;
        assert_eq!(weakness_focus(&ctx, &p).0, 0.0);
    }

    #[test]
    fn rate_push_respects_recent_play_exemption_and_naming() {
        assert_eq!(rate_label(1.05), "1.05x");
        assert_eq!(rate_label(1.1), "1.1x");
        assert_eq!(rate_label(1.0), "1.0x");
        assert_eq!(PlaylistSlot::RatePush.playlist_name(Some(1.05)), "RhythmSync — Rate Push (1.05x)");
        assert_eq!(PlaylistSlot::WarmUp.playlist_name(Some(1.2)), "RhythmSync — Comfort Zone");
        let m = model();
        let mut lib = library(&m);
        // Everything was played an hour ago; only multi-clear charts stay unpenalised for Rate Push.
        for c in &mut lib {
            c.last_played_ms = Some(NOW - 3_600_000);
            c.times_played = c.times_played.max(1);
        }
        let ctx_cfg = cfg();
        let plan = plan_all_playlists(&m, &lib, &[], &ctx_cfg);
        let rp = plan.playlist(PlaylistSlot::RatePush).unwrap();
        assert!(!rp.items.is_empty());
        assert!(rp.items.iter().all(|i| i.score > 0.0));
        let wu = plan.playlist(PlaylistSlot::WarmUp).unwrap();
        assert!(wu.items.iter().all(|i| i.score < 0.6));
    }

    #[test]
    fn rate_push_accepts_single_clean_clear_with_low_recorded_accuracy() {
        let m = model();
        let mut lib = library(&m);
        for c in &mut lib {
            c.clean_clears_at_1x = 1;
            c.best_acc = Some(80.0);
        }
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let rp = plan.playlist(PlaylistSlot::RatePush).unwrap();
        assert!(!rp.items.is_empty());
        assert!(rp.items.iter().all(|i| allowed(rp.slot, i.zone)));
    }

    #[test]
    fn offset_affected_mid_level_library_populates_core_slots() {
        let profile = |nps, len| {
            let mut p = synthetic_profile(Skillset::Stream, nps, None, len, 1.2, 1.0);
            p.avg_nps = nps;
            p.skill_share[Skillset::Stamina.index()] = 0.0;
            p
        };
        let player = Player { start_ms: NOW - DAY_MS, play_every_ms: 60_000, ..Player::default() };
        let mut plays = synth::generate(60, 84, &player);
        for (i, o) in plays.iter_mut().enumerate() {
            let nps = 5.0 + (i % 12) as f64 / 4.0;
            let centered = (94.0 - 15.0 * (nps / 6.5).ln()).min(99.0);
            o.profile = profile(nps, 150.0);
            o.rate = 1.0;
            o.accuracy = centered - 12.0;
            o.centered_accuracy = Some(centered);
            o.per_skill_acc = [None; 8];
            o.game_difficulty_at_rate = o.profile.game_difficulty_1x;
        }
        let m = build_skill_model(&plays, 4, Some(94.0), NOW);
        // Only the first chart is comfortably below the player's frontier.
        let lib: Vec<_> = [5.0, 6.25, 6.4, 6.5, 6.6, 6.7, 7.0, 7.5, 8.0]
            .into_iter()
            .enumerate()
            .map(|(i, nps)| {
                let mut c = cand(i, profile(nps, if i % 2 == 0 { 180.0 } else { 100.0 }));
                if matches!(i, 1..=3) {
                    c.times_played = 1;
                    c.best_acc = Some(82.0);
                    c.clean_clears_at_1x = 1;
                    c.last_played_ms = Some(NOW - DAY_MS);
                }
                c
            })
            .collect();
        let focus = [WeaknessSignal {
            key: "skill:stream".into(),
            label: "Streams".into(),
            skill: Some(Skillset::Stream),
            pattern_key: None,
            lane: None,
            severity: 0.8,
        }];
        let plan = plan_all_playlists(&m, &lib, &focus, &PlannerConfig { playlist_size: 4, ..cfg() });
        for slot in CORE_SLOTS.into_iter().chain([PlaylistSlot::RatePush]) {
            let list = plan.playlist(slot).unwrap();
            if !matches!(slot, PlaylistSlot::Breakthrough | PlaylistSlot::ProgressValidation) {
                assert!(!list.items.is_empty(), "empty {slot:?}: {:?}", plan.notes);
            }
            for item in &list.items {
                assert!(item.centered_predicted_acc - item.predicted_acc > 10.0);
                assert!(allowed(slot, item.zone), "{slot:?} picked {:?}", item.zone);
            }
        }
        for slot in [PlaylistSlot::WarmUp, PlaylistSlot::AccuracyTraining] {
            let items = &plan.playlist(slot).unwrap().items;
            assert!(matches!(items[0].zone, DifficultyZone::Comfort | DifficultyZone::Reinforce));
            assert!(items[1..].iter().all(|i| allowed(slot, i.zone)));
        }
    }

    #[test]
    fn intermediate_player_with_mixed_library_never_gets_trivial_beginner_picks() {
        // Reproduces a real 10-14★ 4K player (clearing 5-14★ with ~82-93% raw / ~88-96% centered
        // accuracy and a -25ms timing bias) whose catalog contains plenty of <2★ Beginner/Easy maps
        // alongside 4-16★ maps. No playlist should serve insulting <2★ charts.
        let make_prof = |skill: Skillset, nps: f64, gd: f64, len_s: f64| {
            let mut p = synthetic_profile(skill, nps, None, len_s, 1.25, 1.1);
            p.avg_nps = nps;
            p.game_difficulty_1x = Some(gd);
            p
        };
        let mut plays = Vec::new();
        let cleared_specs = [
            (Skillset::Stream, 6.4, 10.0, 93.3),
            (Skillset::Jumpstream, 6.9, 10.4, 92.6),
            (Skillset::Technical, 7.2, 12.4, 87.1),
            (Skillset::Stream, 8.5, 14.0, 92.7),
            (Skillset::LongNotes, 5.4, 11.1, 86.0),
            (Skillset::Technical, 6.3, 10.3, 94.1),
            (Skillset::Stream, 5.8, 5.5, 96.5),
            (Skillset::Stamina, 5.0, 4.7, 95.8),
            (Skillset::Stream, 8.5, 12.2, 87.7),
            (Skillset::Technical, 4.8, 8.1, 96.6),
            (Skillset::Stream, 3.5, 1.0, 98.0), // occasional easy play must not collapse frontier
            (Skillset::Jumpstream, 7.5, 9.4, 90.2),
        ];
        for i in 0..48 {
            let (sk, nps, gd, cent) = cleared_specs[i % cleared_specs.len()];
            let prof = make_prof(sk, nps, gd, 110.0);
            plays.push(PlayObservation {
                play_id: i as i64 + 1,
                chart_hash: format!("hist-{i}"),
                chart_label: format!("Hist {i}"),
                played_at_ms: NOW - (48 - i as i64) * 3_600_000,
                key_count: 4,
                rate: 1.0,
                mods: 0,
                accuracy: cent - 6.0,
                centered_accuracy: Some(cent),
                ended_early: false,
                head_mad: 24.0,
                head_median: -25.0,
                miss_count: 8,
                total_judgements: prof.note_count,
                judged_fraction: 1.0,
                profile: prof,
                game_difficulty_at_rate: Some(gd),
                per_skill_acc: [None; 8],
                left_mad: Some(25.0),
                right_mad: Some(22.0),
                lane_mads: vec![],
                rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
                sections: Vec::new(),
            });
        }
        // Add realistic fails on 15-22★ maps so survival curve is realistic.
        for i in 0..16 {
            let gd = 15.5 + (i % 6) as f64;
            let nps = 9.5 + (i % 6) as f64 * 0.8;
            let prof = make_prof(Skillset::Jumpstream, nps, gd, 110.0);
            plays.push(PlayObservation {
                play_id: 100 + i as i64,
                chart_hash: format!("fail-{i}"),
                chart_label: format!("Fail {i}"),
                played_at_ms: NOW - (20 - i as i64) * 3_600_000,
                key_count: 4,
                rate: 1.0,
                mods: 0,
                accuracy: 66.0,
                centered_accuracy: Some(71.0),
                ended_early: true,
                head_mad: 35.0,
                head_median: -25.0,
                miss_count: 45,
                total_judgements: 200,
                judged_fraction: 0.25,
                profile: prof,
                game_difficulty_at_rate: Some(gd),
                per_skill_acc: [None; 8],
                left_mad: Some(36.0),
                right_mad: Some(33.0),
                lane_mads: vec![],
                rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
                sections: Vec::new(),
            });
        }

        let m = build_skill_model(&plays, 4, None, NOW);
        assert!(m.typical_clear_diff.is_some_and(|d| d >= 8.0), "typical_clear_diff={:?}", m.typical_clear_diff);

        // Build a mixed catalog: 30 trivial <2★ charts + 60 appropriate 5-15★ charts across all skills.
        let mut lib = Vec::new();
        for i in 0..30 {
            let gd = 0.6 + (i % 12) as f64 * 0.11; // 0.6..1.8★
            let nps = 1.8 + (i % 6) as f64 * 0.35;
            let sk = synth::PATTERN_SKILLS[i % 7];
            let mut c = cand(i, make_prof(sk, nps, gd, 180.0));
            c.difficulties_by_rate = vec![(1.0, gd)];
            c.title = format!("Trivial Beginner {i}");
            lib.push(c);
        }
        for i in 0..60 {
            let gd = 5.0 + (i % 20) as f64 * 0.5; // 5.0..14.5★
            let nps = 4.6 + (i % 20) as f64 * 0.25;
            let sk = synth::PATTERN_SKILLS[i % 7];
            let mut c = cand(100 + i, make_prof(sk, nps, gd, if i % 2 == 0 { 165.0 } else { 105.0 }));
            c.difficulties_by_rate = vec![(1.0, gd)];
            c.title = format!("Real Chart {i}");
            lib.push(c);
        }

        let plan = plan_all_playlists(&m, &lib, &[], &PlannerConfig { playlist_size: 8, ..cfg() });
        for slot in CORE_SLOTS {
            let pl = plan.playlist(slot).unwrap();
            assert!(!pl.items.is_empty(), "{slot:?} should not be empty");
            for it in &pl.items {
                let gd = it.game_difficulty.expect("game_difficulty must be exposed on PlannedItem");
                assert!(
                    gd >= 4.0,
                    "{slot:?} picked insulting low-difficulty chart '{}' at diff {:.2} (typical clear {:?})",
                    it.title,
                    gd,
                    m.typical_clear_diff
                );
                assert!(it.avg_nps > 0.0);
            }
        }

        // Intensity bias should meaningfully shift average recommended difficulty upward.
        let gentle = plan_all_playlists(&m, &lib, &[], &PlannerConfig { push_bias: -0.5, playlist_size: 8, ..cfg() });
        let stretch = plan_all_playlists(&m, &lib, &[], &PlannerConfig { push_bias: 1.0, playlist_size: 8, ..cfg() });
        let avg_gd = |p: &FullTrainingPlan, s: PlaylistSlot| {
            let items = &p.playlist(s).unwrap().items;
            items.iter().filter_map(|i| i.game_difficulty).sum::<f64>() / items.len().max(1) as f64
        };
        assert!(
            avg_gd(&stretch, PlaylistSlot::TodaysSession) > avg_gd(&gentle, PlaylistSlot::TodaysSession),
            "Stretch ({:.2}) should be harder than Gentle ({:.2})",
            avg_gd(&stretch, PlaylistSlot::TodaysSession),
            avg_gd(&gentle, PlaylistSlot::TodaysSession),
        );
    }

    #[test]
    fn comfort_zone_only_holds_near_certain_clears_at_or_below_typical_level() {
        let m = model();
        let lib = library(&m);
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let comfort = plan.playlist(PlaylistSlot::WarmUp).unwrap();
        assert!(!comfort.items.is_empty());
        for it in &comfort.items {
            assert!(matches!(it.zone, DifficultyZone::Comfort | DifficultyZone::Reinforce), "{:?}", it.zone);
            assert!(it.p_clear >= COMFORT_MIN_P_CLEAR, "comfort pick with {:.2} clear chance", it.p_clear);
        }
    }

    #[test]
    fn todays_session_ramps_from_warm_up_to_hardest() {
        let m = model();
        let lib = library(&m);
        let plan = plan_all_playlists(&m, &lib, &[], &cfg());
        let today = plan.playlist(PlaylistSlot::TodaysSession).unwrap();
        let first_non_warm = today.items.iter().position(|i| i.role != ItemRole::WarmUp).unwrap_or(today.items.len());
        assert!(today.items[first_non_warm..].iter().all(|i| i.role != ItemRole::WarmUp));
        for w in today.items[first_non_warm..].windows(2) {
            assert!(w[0].p_target >= w[1].p_target, "ramp broke: {} then {}", w[0].p_target, w[1].p_target);
        }
    }

    #[test]
    fn balanced_session_is_not_mostly_ceiling_charts() {
        let m = model();
        let lib = library(&m);
        let hard = |p: &FullTrainingPlan| {
            let items = &p.playlist(PlaylistSlot::TodaysSession).unwrap().items;
            let n = items
                .iter()
                .filter(|i| matches!(i.zone, DifficultyZone::RazorsEdge | DifficultyZone::Breakthrough | DifficultyZone::Overwhelming))
                .count();
            (n, items.len())
        };
        let (n_hard, total) = hard(&plan_all_playlists(&m, &lib, &[], &PlannerConfig { playlist_size: 10, ..cfg() }));
        assert!(total >= 6);
        assert!(n_hard * 2 <= total, "balanced session had {n_hard}/{total} ceiling charts");
        // Asking to push still allows a ceiling-heavy session.
        let (push_hard, _) = hard(&plan_all_playlists(&m, &lib, &[], &PlannerConfig { push_bias: 1.0, playlist_size: 10, ..cfg() }));
        assert!(push_hard >= n_hard);
    }

    #[test]
    fn charts_shown_but_skipped_rotate_out_of_playlists() {
        let m = model();
        let lib = library(&m);
        let first = plan_all_playlists(&m, &lib, &[], &cfg());
        let shown: Vec<String> = first.playlist(PlaylistSlot::WarmUp).unwrap().items.iter().map(|i| i.md5.to_ascii_lowercase()).collect();
        assert!(!shown.is_empty());
        let skipped: HashMap<String, u32> = shown.iter().map(|m| (m.clone(), 3)).collect();
        let next = plan_all_playlists(&m, &lib, &[], &PlannerConfig { recently_skipped: skipped, ..cfg() });
        let again: Vec<String> = next.playlist(PlaylistSlot::WarmUp).unwrap().items.iter().map(|i| i.md5.to_ascii_lowercase()).collect();
        let repeats = again.iter().filter(|m| shown.contains(m)).count();
        assert!(repeats < shown.len(), "every skipped chart came back ({repeats}/{})", shown.len());
    }
}
