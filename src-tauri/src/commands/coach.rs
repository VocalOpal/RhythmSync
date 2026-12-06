use super::*;
use crate::catalog::{self, CatalogSyncReport};
use crate::quaver_playlists::{self, ExistingQuaverPlaylist, ManagedPlaylistSpec, PlaylistSyncResult};
use rhythm_core::chart_profile::{self, ChartProfile, Skillset};
use rhythm_core::diagnostics::{self, DiscrepancyReport, PredictionSource, ProgressionIntelligence};
use rhythm_core::experiments::{self, ExperimentPlayInput, ExperimentStatus, ExperimentSuite};
use rhythm_core::planner::{
    self, CandidateChart, FullTrainingPlan, PlannerConfig, PlaylistSlot, WeaknessSignal, CORE_SLOTS,
};
#[cfg(test)]
use rhythm_core::model::EventKind;
use rhythm_core::quaver::mods;
use rhythm_core::skill_model::{
    self, ChartPrediction, PlayObservation, PlayOutcomeKind, PlayerSkillModel, SectionOutcome,
};

const PENDING_PLAYLISTS_KEY: &str = "pending_quaver_playlists";

#[derive(Debug, Default, Deserialize)]
pub struct TrainingCoachRequest {
    pub key_count: Option<u8>,
    pub push_bias: Option<f64>,
    pub target_acc: Option<f64>,
    pub playlist_size: Option<usize>,
    pub include_rate_push: Option<bool>,
    pub seed: Option<u64>,
    /// When true (e.g. passive Progress inspection), skip writing new prospective predictions.
    pub read_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManagedPlaylistState {
    pub slot_key: String,
    pub quaver_playlist_id: Option<i64>,
    pub name: String,
    pub enabled: bool,
    pub last_synced_at: Option<i64>,
    pub synced_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayPredictionComparison {
    pub prediction_id: Option<i64>,
    pub recorded_at_ms: Option<i64>,
    pub slot_key: Option<String>,
    pub prediction: ChartPrediction,
    pub report: DiscrepancyReport,
}

#[derive(Debug, Clone, Serialize)]
pub struct LivePredictionSummary {
    pub n_resolved: usize,
    pub n_pending: usize,
    pub n_unfamiliar_resolved: usize,
    pub mae_pp: Option<f64>,
    pub signed_bias_pp: Option<f64>,
    pub coverage_80: Option<f64>,
    pub winkler_80_pp: Option<f64>,
    pub survival_brier: Option<f64>,
    pub version_note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrainingCoachResponse {
    pub key_count: u8,
    pub available_key_counts: Vec<u8>,
    #[serde(default)]
    pub distinct_players: Vec<String>,
    pub catalog_count: usize,
    pub in_session_fatigue: bool,
    pub quaver_running: bool,
    pub pending_playlist_sync: bool,
    pub auto_sync_playlists: bool,
    pub model: PlayerSkillModel,
    pub plan: FullTrainingPlan,
    pub experiments: ExperimentSuite,
    pub progression: ProgressionIntelligence,
    pub live_predictions: LivePredictionSummary,
    pub managed_playlists: Vec<ManagedPlaylistState>,
}

pub(crate) fn save_pending_playlists_to_db(conn: &rusqlite::Connection, specs: Option<&[ManagedPlaylistSpec]>) {
    match specs {
        Some(s) if !s.is_empty() => {
            if let Ok(raw) = serde_json::to_string(s) {
                let _ = db::set_setting(conn, PENDING_PLAYLISTS_KEY, &raw);
            }
        }
        _ => {
            let _ = conn.execute("DELETE FROM settings WHERE key=?1", [PENDING_PLAYLISTS_KEY]);
        }
    }
}

pub(crate) fn load_pending_playlists_from_db(conn: &rusqlite::Connection) -> Option<Vec<ManagedPlaylistSpec>> {
    db::get_setting(conn, PENDING_PLAYLISTS_KEY)
        .and_then(|raw| serde_json::from_str::<Vec<ManagedPlaylistSpec>>(&raw).ok())
        .filter(|v| !v.is_empty())
}

fn slot_accent_rgb(slot: PlaylistSlot) -> [u8; 3] {
    match slot {
        PlaylistSlot::TodaysSession => [222, 166, 189],      // Sakura pink
        PlaylistSlot::WarmUp => [143, 209, 166],             // Calm mint
        PlaylistSlot::PushLimits => [167, 139, 250],         // Lavender violet
        PlaylistSlot::Breakthrough => [244, 162, 97],        // Warm coral amber
        PlaylistSlot::WeaknessTraining => [240, 140, 152],   // Rose coral
        PlaylistSlot::ProgressValidation => [110, 214, 180], // Emerald mint
        PlaylistSlot::Stamina => [230, 188, 122],            // Warm amber
        PlaylistSlot::SightReading => [124, 198, 226],       // Sky cyan
        PlaylistSlot::AccuracyTraining => [156, 214, 194],   // Mint teal
        PlaylistSlot::SkillsetExploration => [196, 156, 245], // Soft purple
        PlaylistSlot::RatePush => [236, 154, 198],           // Bright sakura
        PlaylistSlot::Experiments => [118, 212, 206],        // Diagnostic teal
    }
}

fn slot_from_key(k: &str) -> Option<PlaylistSlot> {
    match k {
        "todays_session" => Some(PlaylistSlot::TodaysSession),
        "warm_up" => Some(PlaylistSlot::WarmUp),
        "push_limits" => Some(PlaylistSlot::PushLimits),
        "breakthrough" => Some(PlaylistSlot::Breakthrough),
        "weakness_training" => Some(PlaylistSlot::WeaknessTraining),
        "progress_validation" => Some(PlaylistSlot::ProgressValidation),
        "stamina" => Some(PlaylistSlot::Stamina),
        "sight_reading" => Some(PlaylistSlot::SightReading),
        "accuracy_training" => Some(PlaylistSlot::AccuracyTraining),
        "skillset_exploration" => Some(PlaylistSlot::SkillsetExploration),
        "rate_push" => Some(PlaylistSlot::RatePush),
        "experiments" => Some(PlaylistSlot::Experiments),
        _ => None,
    }
}

/// Resolve any open `plan_predictions` rows against newly imported validated plays
/// (both completed clears and genuine struggle fails, skipping ambiguous AFK/restarts).
/// Prediction columns are structurally immutable in SQLite; only resolution columns are filled once.
pub(crate) fn resolve_live_predictions(conn: &rusqlite::Connection) -> usize {
    let open: Vec<(i64, i64, String, f64, f64, f64, f64, Option<f64>, Option<i64>, Option<String>)> = {
        let Ok(mut st) = conn.prepare(
            "SELECT id, created_at, LOWER(md5), rate, predicted_acc, interval_lo, interval_hi,
                    p_clear, is_unfamiliar, prediction_json
             FROM plan_predictions
             WHERE matched_play_id IS NULL
             ORDER BY created_at ASC, id ASC",
        ) else {
            return 0;
        };
        st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })
        .map(|it| it.flatten().collect())
        .unwrap_or_default()
    };
    if open.is_empty() {
        return 0;
    }
    let mut resolved = 0usize;
    let now = now_ms();
    for (pred_id, created_at, md5, rate, pred_acc, lo, hi, p_clear_opt, is_unfam_opt, pred_json) in open {
        // Inspect candidate plays in [created_at, created_at + 7d] ordered chronologically;
        // skip ambiguous instant restarts / AFK quits so the first real attempt resolves it.
        let candidates: Vec<(i64, String, bool, Option<f64>, Option<f64>, String, i64, i64, i64)> = conn
            .prepare(
                "SELECT p.id, p.recorded_json, d.ended_early, d.head_mad, d.head_median,
                        d.analysis_json, p.mods, c.note_count, p.played_at
                 FROM plays p
                 JOIN charts c ON c.id = p.chart_id
                 JOIN play_derived d ON d.play_id = p.id
                 WHERE LOWER(p.chart_hash) = ?1
                   AND p.status IN ('verified', 'approximate')
                   AND c.is_practice = 0
                   AND p.played_at >= ?2
                   AND p.played_at <= ?3
                   AND ABS(p.rate - ?4) <= 0.025
                   AND (p.mods & ?5) = 0
                   AND NOT EXISTS (SELECT 1 FROM plan_predictions WHERE matched_play_id = p.id)
                 ORDER BY p.played_at ASC, p.id ASC",
            )
            .ok()
            .map(|mut st| {
                st.query_map(params![md5, created_at, created_at.saturating_add(7 * 86_400_000), rate, mods::MIRROR | mods::NO_LN], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                })
                .ok()
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
            })
            .unwrap_or_default();

        for (play_id, rec_str, ended_early, head_mad, head_median, analysis_str, play_mods, note_count, played_at) in candidates {
            let rec: Value = serde_json::from_str(&rec_str).unwrap_or(Value::Null);
            let Some(actual_acc) = rec["accuracy"].as_f64().filter(|v| v.is_finite()) else {
                continue;
            };
            let counts: Vec<usize> = rec["counts"]
                .as_array()
                .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect())
                .unwrap_or_default();
            let actual_misses = counts.get(5).copied().unwrap_or(0);
            let total_judgements: usize = counts.iter().sum();
            if ended_early {
                // Same judgement-based rules as classify_play_outcome. A legacy
                // partial replay with missing counts cannot establish a struggle fail.
                let j = total_judgements;
                let miss_rate = actual_misses as f64 / j.max(1) as f64;
                if j == 0
                    || (j < 50 && actual_acc < 25.0)
                    || (j < 60 && actual_acc >= 90.0 && actual_misses <= 3)
                    || (j < 30 && actual_acc >= 88.0 && miss_rate < 0.08)
                {
                    continue;
                }
            }
            let judged_fraction = if note_count > 0 && total_judgements > 0 {
                (total_judgements as f64 / note_count as f64).clamp(0.0, 1.5)
            } else if !ended_early {
                1.0
            } else {
                0.0
            };

            // Determine whether this play is a genuine clear/fail or an ambiguous instant quit/AFK.
            let analysis = serde_json::from_str::<SessionAnalysis>(&analysis_str).ok();
            let actual_centered = analysis
                .as_ref()
                .and_then(|a| a.accuracy_breakdown.as_ref())
                .map(|b| b.centered_accuracy)
                .filter(|v| v.is_finite());
            let sections: Vec<SectionOutcome> = analysis
                .as_ref()
                .map(|a| {
                    a.sections
                        .iter()
                        .map(|s| SectionOutcome {
                            start_ms: s.start_ms,
                            end_ms: s.end_ms,
                            n_hits: s.n_hits,
                            n_miss: s.n_miss,
                            accuracy: s.accuracy,
                            mad_ms: s.mad,
                            median_ms: s.median,
                            nps: s.nps,
                        })
                        .collect()
                })
                .unwrap_or_default();

            let profile_opt: Option<ChartProfile> = conn
                .query_row(
                    "SELECT profile_json FROM chart_catalog WHERE LOWER(md5)=LOWER(?1)",
                    [&md5],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .ok()
                .flatten()
                .and_then(|j| serde_json::from_str(&j).ok());

            let survived = !ended_early;
            let err_pp = actual_acc - pred_acc;
            let winkler = survived.then(|| skill_model::winkler_score(lo, hi, actual_acc, 0.20));
            let brier_clear = p_clear_opt.map(|pc| (pc - if survived { 1.0 } else { 0.0 }).powi(2));

            let discrepancy_json = match (pred_json.as_deref().and_then(|j| serde_json::from_str::<ChartPrediction>(j).ok()), profile_opt) {
                (Some(frozen_pred), Some(profile)) => {
                    let obs = PlayObservation {
                        play_id,
                        chart_hash: md5.clone(),
                        chart_label: String::new(),
                        played_at_ms: played_at,
                        key_count: profile.key_count,
                        rate,
                        mods: play_mods,
                        accuracy: actual_acc,
                        centered_accuracy: actual_centered,
                        ended_early,
                        head_mad: head_mad.unwrap_or(f64::NAN),
                        head_median: head_median.unwrap_or(f64::NAN),
                        miss_count: actual_misses,
                        total_judgements,
                        judged_fraction,
                        profile,
                        game_difficulty_at_rate: None,
                        per_skill_acc: [None; 8],
                        left_mad: None,
                        right_mad: None,
                        lane_mads: Vec::new(),
                        rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
                        sections,
                    };
                    let empty_model = skill_model::build_skill_model(&[], obs.key_count, None, played_at);
                    let rep = diagnostics::investigate_discrepancy(
                        &frozen_pred,
                        &obs,
                        &empty_model,
                        is_unfam_opt.unwrap_or(1) != 0,
                        0.0,
                        PredictionSource::Prospective,
                    );
                    serde_json::to_string(&rep).ok()
                }
                _ => None,
            };

            if conn
                .execute(
                    "UPDATE plan_predictions
                     SET matched_play_id=?2, actual_acc=?3, error_pp=?4, resolved_at=?5,
                         actual_survived=?6, actual_centered_acc=?7, actual_misses=?8,
                         actual_mad_ms=?9, actual_bias_ms=?10, winkler_acc=?11,
                         brier_clear=?12, discrepancy_json=?13
                     WHERE id=?1 AND matched_play_id IS NULL
                       AND NOT EXISTS (SELECT 1 FROM plan_predictions WHERE matched_play_id=?2)",
                    params![
                        pred_id,
                        play_id,
                        actual_acc,
                        err_pp,
                        now,
                        if survived { 1i64 } else { 0i64 },
                        actual_centered,
                        if total_judgements > 0 { Some(actual_misses as i64) } else { None },
                        head_mad,
                        head_median,
                        winkler,
                        brier_clear,
                        discrepancy_json,
                    ],
                )
                .is_ok_and(|changed| changed == 1)
            {
                resolved += 1;
                break;
            }
        }
    }
    resolved
}

fn live_prediction_summary(conn: &rusqlite::Connection, key_count: u8) -> LivePredictionSummary {
    let pending: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM plan_predictions WHERE key_count=?1 AND matched_play_id IS NULL",
            [key_count as i64],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let rows: Vec<(f64, f64, f64, f64, Option<i64>, Option<f64>, Option<f64>, Option<i64>, bool)> = conn
        .prepare(
            "WITH eligible AS (
                 SELECT * FROM plan_predictions
                 WHERE key_count=?1 AND matched_play_id IS NOT NULL AND actual_acc IS NOT NULL
             )
             SELECT predicted_acc, actual_acc, interval_lo, interval_hi,
                    actual_survived, winkler_acc, brier_clear, is_unfamiliar, model_version=?2
             FROM eligible
             WHERE model_version=?2 OR NOT EXISTS (SELECT 1 FROM eligible WHERE model_version=?2)
             ORDER BY resolved_at DESC, id DESC LIMIT 200",
        )
        .ok()
        .map(|mut st| {
            st.query_map(params![key_count as i64, skill_model::SKILL_MODEL_VERSION], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))
            })
            .ok()
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
        })
        .unwrap_or_default();
    if rows.is_empty() {
        return LivePredictionSummary {
            n_resolved: 0,
            n_pending: pending.max(0) as usize,
            n_unfamiliar_resolved: 0,
            mae_pp: None,
            signed_bias_pp: None,
            coverage_80: None,
            winkler_80_pp: None,
            survival_brier: None,
            version_note: None,
        };
    }
    let completed: Vec<_> = rows.iter().filter(|r| r.4.unwrap_or(1) != 0).collect();
    let n_comp = completed.len() as f64;
    let mae = (!completed.is_empty()).then(|| completed.iter().map(|r| (r.1 - r.0).abs()).sum::<f64>() / n_comp);
    let bias = (!completed.is_empty()).then(|| completed.iter().map(|r| r.1 - r.0).sum::<f64>() / n_comp);
    let cov = (!completed.is_empty())
        .then(|| completed.iter().filter(|r| r.1 >= r.2 && r.1 <= r.3).count() as f64 / n_comp);
    let winklers: Vec<f64> = completed
        .iter()
        .map(|r| r.5.unwrap_or_else(|| skill_model::winkler_score(r.2, r.3, r.1, 0.20)))
        .collect();
    let briers: Vec<f64> = rows.iter().filter_map(|r| r.6).collect();
    let unfam = rows.iter().filter(|r| r.7 == Some(1)).count();
    LivePredictionSummary {
        n_resolved: rows.len(),
        n_pending: pending.max(0) as usize,
        n_unfamiliar_resolved: unfam,
        mae_pp: mae,
        signed_bias_pp: bias,
        coverage_80: cov,
        winkler_80_pp: (!winklers.is_empty()).then(|| winklers.iter().sum::<f64>() / winklers.len() as f64),
        survival_brier: (!briers.is_empty()).then(|| briers.iter().sum::<f64>() / briers.len() as f64),
        version_note: (!rows[0].8).then(|| format!(
            "Showing earlier model versions while {} awaits its first matched play.",
            skill_model::SKILL_MODEL_VERSION
        )),
    }
}

fn log_plan_predictions(
    conn: &rusqlite::Connection,
    key_count: u8,
    model: &PlayerSkillModel,
    candidates: &[CandidateChart],
    plan: &FullTrainingPlan,
    now: i64,
) {
    let cutoff = now - 12 * 3_600_000;
    let by_md5: HashMap<String, &CandidateChart> = candidates
        .iter()
        .map(|c| (c.md5.to_ascii_lowercase(), c))
        .collect();
    let Ok(tx) = conn.unchecked_transaction() else { return };
    for pl in &plan.playlists {
        let take = match pl.slot {
            PlaylistSlot::TodaysSession => 10,
            PlaylistSlot::PushLimits
            | PlaylistSlot::Breakthrough
            | PlaylistSlot::WeaknessTraining
            | PlaylistSlot::ProgressValidation
            | PlaylistSlot::Experiments
            | PlaylistSlot::RatePush => 6,
            _ => continue,
        };
        for item in pl.items.iter().take(take) {
            let exists: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM plan_predictions
                     WHERE LOWER(md5)=LOWER(?1) AND ABS(rate - ?2) <= 0.025
                       AND matched_play_id IS NULL AND created_at >= ?3",
                    params![item.md5, item.rate, cutoff],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists > 0 {
                continue;
            }
            let full_pred = by_md5.get(&item.md5.to_ascii_lowercase()).map(|cand| {
                let gd = catalog::difficulty_at_rate(&cand.difficulties_by_rate, item.rate)
                    .or_else(|| cand.profile.game_difficulty_1x.map(|g| g * item.rate.powf(model.params.rate_exponent)));
                skill_model::predict_chart_with_target(model, &cand.profile, item.rate, gd, item.target_acc)
            });
            let pred_json = full_pred.as_ref().and_then(|p| serde_json::to_string(p).ok());
            // Keep scalar columns strictly consistent with `prediction_json` when the candidate was resolved.
            let (
                pred_acc,
                int_lo,
                int_hi,
                p_target,
                p_clear,
                c_pred_acc,
                c_lo,
                c_hi,
                pred_misses,
                m_lo,
                m_hi,
                pred_mad,
                mad_lo,
                mad_hi,
                pred_bias,
                conf_level,
                arch,
            ) = if let Some(ref p) = full_pred {
                (
                    p.predicted_acc,
                    p.interval_lo,
                    p.interval_hi,
                    p.p_target,
                    p.p_clear,
                    p.centered_predicted_acc,
                    p.centered_interval_lo,
                    p.centered_interval_hi,
                    p.predicted_misses,
                    p.misses_lo,
                    p.misses_hi,
                    p.predicted_mad_ms,
                    p.mad_lo,
                    p.mad_hi,
                    p.predicted_bias_ms,
                    Some(p.confidence_level),
                    p.archetype.clone(),
                )
            } else {
                (
                    item.predicted_acc,
                    item.interval_lo,
                    item.interval_hi,
                    item.p_target,
                    item.p_clear,
                    item.centered_predicted_acc,
                    item.centered_interval_lo,
                    item.centered_interval_hi,
                    item.predicted_misses,
                    item.misses_lo,
                    item.misses_hi,
                    item.predicted_mad_ms,
                    item.mad_lo,
                    item.mad_hi,
                    item.predicted_bias_ms,
                    item.confidence_level,
                    item.primary_skill.label().to_string(),
                )
            };
            let conf_str = conf_level
                .and_then(|c| serde_json::to_value(c).ok())
                .and_then(|v| v.as_str().map(str::to_string));
            let _ = tx.execute(
                "INSERT INTO plan_predictions(
                    created_at, key_count, slot_key, md5, rate,
                    predicted_acc, interval_lo, interval_hi, p_target, target_acc,
                    model_version, p_clear, centered_predicted_acc, centered_interval_lo, centered_interval_hi,
                    predicted_misses, misses_lo, misses_hi, predicted_mad_ms, mad_lo, mad_hi,
                    predicted_bias_ms, confidence_level, archetype, is_unfamiliar, prediction_json
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
                params![
                    now,
                    key_count as i64,
                    pl.slot_key,
                    item.md5,
                    item.rate,
                    pred_acc,
                    int_lo,
                    int_hi,
                    p_target,
                    item.target_acc,
                    model.model_version,
                    p_clear,
                    c_pred_acc,
                    c_lo,
                    c_hi,
                    pred_misses,
                    m_lo,
                    m_hi,
                    pred_mad,
                    mad_lo,
                    mad_hi,
                    pred_bias,
                    conf_str,
                    arch,
                    if item.is_unfamiliar { 1i64 } else { 0i64 },
                    pred_json,
                ],
            );
        }
    }
    let _ = tx.commit();
}

fn available_key_counts(conn: &rusqlite::Connection) -> (Vec<u8>, u8) {
    let mut counts: HashMap<u8, i64> = HashMap::new();
    if let Ok(mut st) = conn.prepare(concat!(
        r#"SELECT c.key_count, COUNT(*) FROM plays p JOIN charts c ON c.id = p.chart_id
         WHERE p.status IN ('verified','approximate') AND c.is_practice = 0 AND c.key_count > 0
           AND p.game = "#, active_game_sql!(), r#"
         GROUP BY c.key_count ORDER BY c.key_count"#),
    ) {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, u8>(0)?, r.get::<_, i64>(1)?))) {
            for (k, n) in rows.flatten() {
                *counts.entry(k).or_insert(0) += n;
            }
        }
    }
    if let Ok(mut st) = conn.prepare(concat!("SELECT DISTINCT key_count FROM chart_catalog WHERE key_count > 0 AND game = ", active_game_sql!(), " ORDER BY key_count")) {
        if let Ok(rows) = st.query_map([], |r| r.get::<_, u8>(0)) {
            for k in rows.flatten() {
                counts.entry(k).or_insert(0);
            }
        }
    }
    let mut keys: Vec<u8> = counts.keys().copied().collect();
    keys.sort();
    let best = counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(&k, _)| k)
        .unwrap_or(0);
    (keys, best)
}

fn compute_rolling_clean_nps(events: &[AnalysedEvent], rate: f64) -> [(u32, f64); 6] {
    chart_profile::compute_rolling_clean_nps(events, rate)
}

struct PlayObservations {
    obs: Vec<PlayObservation>,
    exp_plays: Vec<ExperimentPlayInput>,
    distinct_players: Vec<String>,
}

/// `game: None` means the active game.
fn load_play_observations(s: &Store, key_count: u8, game: Option<&str>) -> R<PlayObservations> {
    let mut st = s
        .conn
        .prepare(concat!(
            r#"SELECT p.id, p.chart_hash, c.title || ' [' || c.difficulty_name || ']', p.played_at,
                    c.key_count, p.rate, p.recorded_json, d.ended_early, d.head_mad, d.head_median,
                    d.analysis_json, d.events_json, c.game_difficulty, c.path, c.source_file_id,
                    cc.profile_json, cc.difficulties_json,
                    p.mods, p.game_offset_ms, p.scroll_speed, p.player_name
             FROM plays p
             JOIN charts c ON c.id = p.chart_id
             JOIN play_derived d ON d.play_id = p.id
             LEFT JOIN chart_catalog cc ON LOWER(cc.md5) = LOWER(p.chart_hash)
             WHERE p.status IN ('verified', 'approximate')
               AND c.is_practice = 0
               AND c.key_count = ?1
               AND p.game = COALESCE(?2, "#, active_game_sql!(), r#")
             ORDER BY p.played_at ASC, p.id ASC"#,
        ))
        .map_err(e)?;

    let mut profile_cache: HashMap<String, ChartProfile> = HashMap::new();
    let mut diffs_cache: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    let mut out = Vec::new();
    let mut exp_out = Vec::new();
    let mut players = std::collections::BTreeSet::new();

    let rows = st
        .query_map(params![key_count as i64, game], |r| {
            Ok((
                (
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)? as u8,
                    r.get::<_, f64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, bool>(7)?,
                    r.get::<_, Option<f64>>(8)?,
                    r.get::<_, Option<f64>>(9)?,
                ),
                (
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, Option<f64>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, i64>(14)?,
                    r.get::<_, Option<String>>(15)?,
                    r.get::<_, Option<String>>(16)?,
                    r.get::<_, i64>(17)?,
                    r.get::<_, Option<i64>>(18)?,
                    r.get::<_, Option<i64>>(19)?,
                    r.get::<_, String>(20)?,
                ),
            ))
        })
        .map_err(e)?;

    for (a_part, b_part) in rows.flatten() {
        let (play_id, chart_hash, chart_label, played_at_ms, kc, rate, rec_str, ended_early, head_mad, head_median) = a_part;
        let (
            analysis_str,
            events_str,
            chart_gd,
            chart_path,
            source_file_id,
            cat_prof_json,
            cat_diffs_json,
            play_mods,
            game_offset_ms,
            scroll_speed,
            player_name,
        ) = b_part;
        if !player_name.trim().is_empty() {
            players.insert(player_name);
        }

        let hash_key = chart_hash.to_ascii_lowercase();
        let profile = if let Some(p) = profile_cache.get(&hash_key) {
            p.clone()
        } else {
            let parsed = cat_prof_json
                .as_deref()
                .and_then(|j| serde_json::from_str::<ChartProfile>(j).ok())
                .or_else(|| {
                    let bytes = import::read_source(s, source_file_id)
                        .or_else(|| chart_path.as_deref().and_then(|p| std::fs::read(p).ok()))?;
                    let chart = rhythm_core::quaver::parse_chart(&bytes).ok()?;
                    Some(chart_profile::extract_chart_profile(&chart, chart_gd))
                });
            let Some(p) = parsed else { continue };
            profile_cache.insert(hash_key.clone(), p.clone());
            p
        };

        let diffs = diffs_cache.entry(hash_key.clone()).or_insert_with(|| {
            cat_diffs_json
                .as_deref()
                .map(catalog::parse_difficulties_json)
                .unwrap_or_default()
        });
        let game_difficulty_at_rate = catalog::difficulty_at_rate(diffs, rate).or_else(|| {
            if (rate - 1.0).abs() < 0.011 {
                chart_gd.or(profile.game_difficulty_1x)
            } else {
                None
            }
        });

        let rec: Value = serde_json::from_str(&rec_str).unwrap_or(Value::Null);
        let accuracy = rec["accuracy"].as_f64().unwrap_or(f64::NAN);
        let counts: Vec<usize> = rec["counts"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as usize).collect())
            .unwrap_or_default();
        let miss_count = counts.get(5).copied().unwrap_or(0);
        let total_judgements: usize = counts.iter().sum();
        let judged_fraction = if profile.note_count > 0 && total_judgements > 0 {
            (total_judgements as f64 / profile.note_count as f64).clamp(0.0, 1.5)
        } else if !ended_early {
            1.0
        } else {
            0.0
        };
        let events: Vec<AnalysedEvent> = serde_json::from_str(&events_str).unwrap_or_default();
        let per_skill_acc = chart_profile::extract_per_skill_accuracy(&events);

        let analysis = serde_json::from_str::<SessionAnalysis>(&analysis_str).ok();
        let centered_accuracy = analysis
            .as_ref()
            .and_then(|a| a.accuracy_breakdown.as_ref())
            .map(|b| b.centered_accuracy)
            .filter(|v| v.is_finite());
        let head_mad_v = head_mad.unwrap_or(f64::NAN);
        let head_med_v = head_median.unwrap_or(f64::NAN);
        let (left_mad, right_mad, lane_mads, pattern_mads, sections) = if let Some(a) = analysis {
            let lm = a
                .hands
                .iter()
                .find(|h| h.key == "hand:left" && h.n_hits >= 20)
                .map(|h| h.summary.mad)
                .filter(|v| v.is_finite());
            let rm = a
                .hands
                .iter()
                .find(|h| h.key == "hand:right" && h.n_hits >= 20)
                .map(|h| h.summary.mad)
                .filter(|v| v.is_finite());
            let lms: Vec<(u8, f64, usize)> = a
                .lanes
                .iter()
                .filter_map(|l| {
                    let lane_num: u8 = l.key.strip_prefix("lane:")?.parse().ok()?;
                    (l.n_hits >= 15 && l.summary.mad.is_finite()).then_some((lane_num, l.summary.mad, l.n_hits))
                })
                .collect();
            let pmads: Vec<(String, f64, f64, usize)> = a
                .patterns
                .iter()
                .filter(|p| p.n_hits >= 15 && p.summary.mad.is_finite())
                .map(|p| {
                    let rest = p
                        .spread_vs_rest
                        .as_ref()
                        .map(|ci| (p.summary.mad - ci.estimate).max(0.0))
                        .unwrap_or_else(|| if head_mad_v.is_finite() { head_mad_v } else { p.summary.mad });
                    (p.key.clone(), p.summary.mad, rest, p.n_hits)
                })
                .collect();
            let secs: Vec<SectionOutcome> = a
                .sections
                .iter()
                .map(|sec| SectionOutcome {
                    start_ms: sec.start_ms,
                    end_ms: sec.end_ms,
                    n_hits: sec.n_hits,
                    n_miss: sec.n_miss,
                    accuracy: sec.accuracy,
                    mad_ms: sec.mad,
                    median_ms: sec.median,
                    nps: sec.nps,
                })
                .collect();
            (lm, rm, lms, pmads, secs)
        } else {
            (None, None, Vec::new(), Vec::new(), Vec::new())
        };

        let avg_nps = profile.avg_nps;
        exp_out.push(ExperimentPlayInput {
            play_id,
            chart_hash: chart_hash.clone(),
            chart_label: chart_label.clone(),
            played_at_ms,
            key_count: kc,
            rate,
            mods: play_mods,
            is_mirror: mods::has_mirror(play_mods),
            accuracy,
            centered_accuracy,
            ended_early,
            head_median: head_med_v,
            head_mad: head_mad_v,
            left_mad,
            right_mad,
            avg_nps,
            game_offset_ms,
            scroll_speed,
            pattern_mads,
        });

        out.push(PlayObservation {
            play_id,
            chart_hash,
            chart_label,
            played_at_ms,
            key_count: kc,
            rate,
            mods: play_mods,
            accuracy,
            centered_accuracy,
            ended_early,
            head_mad: head_mad_v,
            head_median: head_med_v,
            miss_count,
            total_judgements,
            judged_fraction,
            profile,
            game_difficulty_at_rate,
            per_skill_acc,
            left_mad,
            right_mad,
            lane_mads,
            rolling_clean_nps: compute_rolling_clean_nps(&events, rate),
            sections,
        });
    }
    Ok(PlayObservations {
        obs: out,
        exp_plays: exp_out,
        distinct_players: players.into_iter().collect(),
    })
}

fn detect_in_session_fatigue(
    obs: &[PlayObservation],
    audit: &[skill_model::PredictionAuditPoint],
    now: i64,
) -> bool {
    const GAP_MS: i64 = 90 * 60 * 1000;
    let Some(last) = obs.last() else { return false };
    if now - last.played_at_ms > GAP_MS {
        return false;
    }
    let mut sitting: Vec<&PlayObservation> = Vec::new();
    let mut prev_t = last.played_at_ms;
    for o in obs.iter().rev() {
        if prev_t - o.played_at_ms > GAP_MS {
            break;
        }
        prev_t = o.played_at_ms;
        if !o.ended_early && o.accuracy.is_finite() {
            sitting.push(o);
        }
    }
    sitting.reverse();
    if sitting.len() >= 18 {
        return true;
    }
    if sitting.len() < 6 {
        return false;
    }
    // Compare difficulty-adjusted prediction residuals across the sitting so warming up
    // on easier charts before playing harder ones never falsely trips fatigue.
    let audit_by_id: HashMap<i64, &skill_model::PredictionAuditPoint> =
        audit.iter().filter(|a| a.survived).map(|a| (a.play_id, a)).collect();
    let sitting_audit: Vec<&skill_model::PredictionAuditPoint> = sitting
        .iter()
        .filter_map(|o| audit_by_id.get(&o.play_id).copied())
        .collect();
    if sitting_audit.len() >= 6 {
        let early_acc_res: Vec<f64> = sitting_audit.iter().take(3).map(|a| a.error_pp).collect();
        let late_acc_res: Vec<f64> = sitting_audit.iter().rev().take(3).map(|a| a.error_pp).collect();
        let early_med = rhythm_core::stats::median(&early_acc_res);
        let late_med = rhythm_core::stats::median(&late_acc_res);
        if late_med <= -2.5 && early_med - late_med >= 3.5 {
            return true;
        }
        let early_mad_res: Vec<f64> = sitting_audit
            .iter()
            .take(3)
            .filter(|a| a.actual_mad_ms.is_finite() && a.predicted_mad_ms.is_finite())
            .map(|a| a.actual_mad_ms - a.predicted_mad_ms)
            .collect();
        let late_mad_res: Vec<f64> = sitting_audit
            .iter()
            .rev()
            .take(3)
            .filter(|a| a.actual_mad_ms.is_finite() && a.predicted_mad_ms.is_finite())
            .map(|a| a.actual_mad_ms - a.predicted_mad_ms)
            .collect();
        if early_mad_res.len() >= 2 && late_mad_res.len() >= 2 {
            let early_m = rhythm_core::stats::median(&early_mad_res);
            let late_m = rhythm_core::stats::median(&late_mad_res);
            if late_m >= 3.0 && late_m - early_m >= 4.5 {
                return true;
            }
        }
        return false;
    }
    let early_mads: Vec<f64> = sitting.iter().take(3).map(|o| o.head_mad).filter(|v| v.is_finite()).collect();
    let late_mads: Vec<f64> = sitting.iter().rev().take(3).map(|o| o.head_mad).filter(|v| v.is_finite()).collect();
    if early_mads.len() >= 2 && late_mads.len() >= 2 {
        let d_mad = rhythm_core::stats::median(&late_mads) - rhythm_core::stats::median(&early_mads);
        if d_mad >= 4.0 {
            return true;
        }
    }
    let early_acc = rhythm_core::stats::median(&sitting.iter().take(3).map(|o| o.accuracy).collect::<Vec<_>>());
    let late_acc = rhythm_core::stats::median(&sitting.iter().rev().take(3).map(|o| o.accuracy).collect::<Vec<_>>());
    early_acc - late_acc >= 2.5
}

fn load_weakness_plays(s: &Store, key_count: u8) -> Vec<PlayRecord> {
    play_records(&s.conn, Some(i64::from(key_count))).unwrap_or_default()
}

fn weakness_signals_from_plays(plays: &[PlayRecord], key_count: u8) -> Vec<WeaknessSignal> {
    let mut signals: Vec<_> = training::detect_weaknesses(plays, 20).into_iter().filter_map(|w| {
        let mut parts = w.key.split(':');
        let (key, label, skill, pattern_key, lane) = match (parts.next()?, parts.next()?) {
            ("pattern", "chordjack") => ("pattern:chordjack".into(), "Chordjacks".into(), Some(Skillset::Chordjack), Some("chordjack"), None),
            ("pattern", p) if p.contains("jack") => ("pattern:jack".into(), "Jacks".into(), Some(Skillset::Jackspeed), Some("jack"), None),
            ("pattern", p) if p.contains("chord") => ("pattern:chord".into(), "Chords".into(), Some(Skillset::Chordjack), Some("chord"), None),
            ("ln", _) | ("pattern", "long_note" | "hold_and_tap" | "same_hand_ln" | "inverse_ln" | "shield" | "reverse_shield") => {
                ("pattern:long_note".into(), "Long notes".into(), Some(Skillset::LongNotes), Some("long_note"), None)
            }
            ("pattern", "jumpstream") => ("pattern:jumpstream".into(), "Jumpstreams".into(), Some(Skillset::Jumpstream), Some("jumpstream"), None),
            ("pattern", "handstream") => ("pattern:handstream".into(), "Handstreams".into(), Some(Skillset::Handstream), Some("handstream"), None),
            ("pattern", p) if p.contains("stream") => ("pattern:stream".into(), "Streams".into(), Some(Skillset::Stream), Some("stream"), None),
            ("hand", "center") => ("hand:center".into(), "Center lane timing".into(), None, None, None),
            ("hand", hand @ ("left" | "right")) => (format!("hand:{hand}"), format!("{hand} hand timing"), None, None, None),
            ("lane", lane) => {
                let lane = lane.parse::<u8>().ok()?;
                if key_count % 2 == 1 && lane == key_count / 2 + 1 {
                    ("hand:center".into(), "Center lane timing".into(), None, None, None)
                } else {
                    (format!("lane:{lane}"), format!("lane {lane} timing"), None, None, Some(lane))
                }
            }
            _ => return None,
        };
        Some(WeaknessSignal {
            key,
            label,
            skill,
            pattern_key: pattern_key.map(str::to_owned),
            lane,
            severity: (w.plays_present as f64 / w.plays_eligible.max(1) as f64).clamp(0.2, 1.0),
        })
    }).collect();
    signals.sort_by(|a, b| b.severity.total_cmp(&a.severity).then(a.key.cmp(&b.key)));
    let mut seen = HashSet::new();
    signals.into_iter().filter(|w| seen.insert(w.key.clone())).take(6).collect()
}

struct CandidateSnapshot {
    chart: CandidateChart,
    best_clear_accuracies_at_1x: Vec<f64>,
}

fn load_candidates(s: &Store, key_count: u8) -> R<Vec<CandidateSnapshot>> {
    // Aggregate player history per chart md5 (lowercase).
    struct PlayAgg {
        chart_id: i64,
        times_played: usize,
        last_played_ms: Option<i64>,
        best_acc: Option<f64>,
        best_clear_accuracies_at_1x: Vec<f64>,
    }
    let mut agg: HashMap<String, PlayAgg> = HashMap::new();
    {
        let mut st = s
            .conn
            .prepare(concat!(
                r#"SELECT LOWER(p.chart_hash), p.chart_id, p.played_at, p.rate, p.recorded_json, d.ended_early, d.analysis_json
                 FROM plays p
                 JOIN charts c ON c.id = p.chart_id
                 JOIN play_derived d ON d.play_id = p.id
                 WHERE p.status IN ('verified','approximate') AND c.is_practice = 0 AND c.key_count = ?1
                   AND p.game = "#, active_game_sql!(),
            ))
            .map_err(e)?;
        let rows = st
            .query_map([key_count as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, bool>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .map_err(e)?;
        for (md5, cid, at, rate, rec_str, ended, analysis_str) in rows.flatten() {
            let acc = serde_json::from_str::<Value>(&rec_str)
                .ok()
                .and_then(|v| v["accuracy"].as_f64())
                .filter(|v| v.is_finite());
            let entry = agg.entry(md5).or_insert(PlayAgg {
                chart_id: cid,
                times_played: 0,
                last_played_ms: None,
                best_acc: None,
                best_clear_accuracies_at_1x: Vec::new(),
            });
            entry.times_played += 1;
            entry.last_played_ms = Some(entry.last_played_ms.map_or(at, |m| m.max(at)));
            if ended {
                continue;
            }
            if let Some(a) = acc {
                entry.best_acc = Some(entry.best_acc.map_or(a, |b| b.max(a)));
            }
            if (rate - 1.0).abs() < 0.015 {
                let centered = serde_json::from_str::<Value>(&analysis_str)
                    .ok()
                    .and_then(|v| v["accuracy_breakdown"]["centered_accuracy"].as_f64())
                    .filter(|v| v.is_finite());
                if let Some(best) = centered.into_iter().chain(acc).reduce(f64::max) {
                    entry.best_clear_accuracies_at_1x.push(best);
                }
            }
        }
    }

    // Treat recently drilled source charts as recently played so playlists rotate away from
    // songs the player just completed a drill on.
    if let Ok(mut ex_st) = s.conn.prepare(
        "SELECT LOWER(c.hash), MAX(COALESCE(e.completed_at, e.created_at))
         FROM exercises e JOIN charts c ON c.id = e.source_chart_id
         WHERE e.status IN ('active', 'completed')
         GROUP BY LOWER(c.hash)",
    ) {
        if let Ok(rows) = ex_st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for (md5, drilled_at) in rows.flatten() {
                if let Some(entry) = agg.get_mut(&md5) {
                    entry.last_played_ms = Some(entry.last_played_ms.map_or(drilled_at, |m| m.max(drilled_at)));
                }
            }
        }
    }

    // Load user preferences (-1 / 0 / 1).
    let prefs: HashMap<String, i8> = s
        .conn
        .prepare("SELECT LOWER(md5), pref FROM chart_preferences")
        .ok()
        .map(|mut st| {
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.clamp(-1, 1) as i8)))
                .ok()
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();

    // Load installed catalog charts for this key_count.
    let mut st = s
        .conn
        .prepare(
            concat!(r#"SELECT md5, map_id, mapset_id, title, artist, difficulty_name, creator,
                    background_path, difficulties_json, profile_json
             FROM chart_catalog
             WHERE key_count = ?1 AND game = "#, active_game_sql!()),
        )
        .map_err(e)?;
    let rows = st
        .query_map([key_count as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
            ))
        })
        .map_err(e)?;

    let mut out = Vec::new();
    for (md5, map_id, mapset_id, title, artist, diff_name, creator, bg, diffs_json, prof_json) in rows.flatten() {
        let Ok(profile) = serde_json::from_str::<ChartProfile>(&prof_json) else { continue };
        let key = md5.to_ascii_lowercase();
        let a = agg.get(&key);
        let pref = prefs.get(&key).copied().unwrap_or(0);
        out.push(CandidateSnapshot {
            chart: CandidateChart {
                md5,
                chart_id: a.map(|x| x.chart_id),
                map_id,
                mapset_id,
                title,
                artist,
                difficulty_name: diff_name,
                creator,
                background_path: bg,
                profile,
                difficulties_by_rate: catalog::parse_difficulties_json(&diffs_json),
                times_played: a.map(|x| x.times_played).unwrap_or(0),
                last_played_ms: a.and_then(|x| x.last_played_ms),
                best_acc: a.and_then(|x| x.best_acc),
                clean_clears_at_1x: 0,
                user_pref: pref,
            },
            best_clear_accuracies_at_1x: a.map(|x| x.best_clear_accuracies_at_1x.clone()).unwrap_or_default(),
        });
    }
    Ok(out)
}

fn load_managed_playlists(conn: &rusqlite::Connection) -> Vec<ManagedPlaylistState> {
    let mut existing: HashMap<String, (Option<i64>, String, bool, Option<i64>, usize)> = HashMap::new();
    if let Ok(mut st) = conn.prepare(
        "SELECT slot_key, quaver_playlist_id, name, enabled, last_synced_at, last_synced_md5s_json
         FROM managed_quaver_playlists",
    ) {
        if let Ok(rows) = st.query_map([], |r| {
            let md5s_raw: String = r.get(5)?;
            let cnt = serde_json::from_str::<Vec<String>>(&md5s_raw).map(|v| v.len()).unwrap_or(0);
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? != 0,
                    r.get::<_, Option<i64>>(4)?,
                    cnt,
                ),
            ))
        }) {
            existing.extend(rows.flatten());
        }
    }

    let mut slots: Vec<PlaylistSlot> = CORE_SLOTS.to_vec();
    slots.push(PlaylistSlot::RatePush);
    slots.push(PlaylistSlot::Experiments);
    slots
        .into_iter()
        .map(|slot| {
            let key = slot.slot_key().to_string();
            if let Some((qid, name, enabled, synced_at, cnt)) = existing.get(&key) {
                ManagedPlaylistState {
                    slot_key: key,
                    quaver_playlist_id: *qid,
                    name: name.clone(),
                    enabled: *enabled,
                    last_synced_at: *synced_at,
                    synced_count: *cnt,
                }
            } else {
                ManagedPlaylistState {
                    slot_key: key,
                    quaver_playlist_id: None,
                    name: slot.default_name().to_string(),
                    enabled: true,
                    last_synced_at: None,
                    synced_count: 0,
                }
            }
        })
        .collect()
}

struct CoachSnapshot {
    key_count: u8,
    available_key_counts: Vec<u8>,
    observations: PlayObservations,
    raw_candidates: Vec<CandidateSnapshot>,
    weakness_plays: Vec<PlayRecord>,
    managed_playlists: Vec<ManagedPlaylistState>,
    auto_sync_playlists: bool,
    recently_skipped: HashMap<String, u32>,
}

struct ComputedCoachPlan {
    key_count: u8,
    available_key_counts: Vec<u8>,
    distinct_players: Vec<String>,
    fatigue: bool,
    model: PlayerSkillModel,
    plan: FullTrainingPlan,
    experiments: ExperimentSuite,
    progression: ProgressionIntelligence,
    candidates: Vec<CandidateChart>,
    managed_playlists: Vec<ManagedPlaylistState>,
    auto_sync_playlists: bool,
}

fn load_coach_snapshot(s: &Store, req: &TrainingCoachRequest) -> R<CoachSnapshot> {
    let (available_key_counts, default_kc) = available_key_counts(&s.conn);
    let key_count = req.key_count.filter(|k| available_key_counts.contains(k)).unwrap_or(default_kc);
    Ok(CoachSnapshot {
        key_count,
        available_key_counts,
        observations: load_play_observations(s, key_count, None)?,
        raw_candidates: load_candidates(s, key_count)?,
        weakness_plays: load_weakness_plays(s, key_count),
        managed_playlists: load_managed_playlists(&s.conn),
        auto_sync_playlists: db::get_setting(&s.conn, "auto_sync_playlists").as_deref() == Some("1"),
        recently_skipped: load_recently_skipped(&s.conn, key_count, now_ms()),
    })
}

/// Charts recommended in the last few days that were never played (one row per ~12 h plan),
/// so the planner can rotate them out instead of serving the same list every day.
fn load_recently_skipped(conn: &rusqlite::Connection, key_count: u8, now: i64) -> HashMap<String, u32> {
    const WINDOW_MS: i64 = 4 * 86_400_000;
    let Ok(mut st) = conn.prepare(
        "SELECT LOWER(md5), COUNT(*) FROM plan_predictions
         WHERE key_count = ?1 AND matched_play_id IS NULL AND created_at >= ?2
         GROUP BY LOWER(md5)",
    ) else {
        return HashMap::new();
    };
    st.query_map(params![key_count, now - WINDOW_MS], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map(|rows| rows.flatten().map(|(m, n)| (m, n.clamp(0, u32::MAX as i64) as u32)).collect())
        .unwrap_or_default()
}

fn compute_coach_plan(snapshot: CoachSnapshot, req: &TrainingCoachRequest, now: i64) -> ComputedCoachPlan {
    let CoachSnapshot {
        key_count,
        available_key_counts,
        observations: PlayObservations { obs, exp_plays, distinct_players },
        raw_candidates,
        weakness_plays,
        managed_playlists,
        auto_sync_playlists,
        recently_skipped,
    } = snapshot;
    let (model, audit_points) = skill_model::build_skill_model_with_audit(&obs, key_count, req.target_acc, now);
    let fatigue = detect_in_session_fatigue(&obs, &audit_points, now);
    let progression = diagnostics::analyze_progression(&obs, &audit_points, &model, now);
    let target = req.target_acc.unwrap_or(model.target_acc);
    let candidates: Vec<_> = raw_candidates
        .into_iter()
        .map(|CandidateSnapshot { mut chart, best_clear_accuracies_at_1x }| {
            chart.clean_clears_at_1x = best_clear_accuracies_at_1x
                .into_iter()
                .filter(|&accuracy| accuracy >= target - 2.0)
                .count();
            chart
        })
        .collect();
    let mut weaknesses = weakness_signals_from_plays(&weakness_plays, key_count);
    let experiments = experiments::evaluate_experiments(&exp_plays, &model, &candidates, now);

    // Closed-loop adaptation: suppress refuted hand-weakness hypotheses; promote confirmed ones.
    let mut suppressed_weakness_keys = Vec::new();
    if experiments.refuted_hand_weakness {
        suppressed_weakness_keys.push("hand:left".to_string());
        suppressed_weakness_keys.push("hand:right".to_string());
    } else if let Some(ref hand) = experiments.confirmed_weaker_hand {
        let key = format!("hand:{hand}");
        if let Some(existing) = weaknesses.iter_mut().find(|w| w.key == key) {
            existing.severity = existing.severity.max(0.9);
        } else {
            weaknesses.push(WeaknessSignal {
                key,
                label: format!("{hand} hand timing (Mirror-confirmed)"),
                skill: None,
                pattern_key: None,
                lane: None,
                severity: 0.9,
            });
        }
    }

    // Collect open diagnostic charts for the native `RhythmSync — Experiments` Quaver playlist.
    let mut seen_exp_md5 = HashSet::new();
    let mut experiment_md5s = Vec::new();
    for exp in &experiments.experiments {
        if matches!(exp.status, ExperimentStatus::Proposed | ExperimentStatus::InProgress) {
            for target_chart in &exp.target_charts {
                if seen_exp_md5.insert(target_chart.md5.to_ascii_lowercase()) {
                    experiment_md5s.push((
                        target_chart.md5.clone(),
                        target_chart.instruction.clone(),
                        target_chart.rate,
                    ));
                }
            }
        }
    }

    let cfg = PlannerConfig {
        target_acc: req.target_acc,
        push_bias: req.push_bias.unwrap_or(0.0).clamp(-1.0, 1.0),
        playlist_size: req.playlist_size.unwrap_or(10).clamp(4, 25),
        include_rate_push: req.include_rate_push.unwrap_or(true),
        // A fresh seed each day so near-ties rotate; "Swap picks" passes its own.
        seed: req.seed.unwrap_or((now / 86_400_000) as u64),
        now_ms: now,
        in_session_fatigue: fatigue,
        enabled_slots: None,
        experiment_md5s,
        suppressed_weakness_keys,
        recently_skipped,
    };
    let plan = planner::plan_all_playlists(&model, &candidates, &weaknesses, &cfg);
    ComputedCoachPlan {
        key_count,
        available_key_counts,
        distinct_players,
        fatigue,
        model,
        plan,
        experiments,
        progression,
        candidates,
        managed_playlists,
        auto_sync_playlists,
    }
}

type ProspectivePredictionRow = (i64, i64, String, Option<i64>, String);

pub(super) struct PlayComparisonSnapshot {
    key_count: u8,
    obs: Vec<PlayObservation>,
    target_idx: usize,
    prospective: Option<ProspectivePredictionRow>,
}

pub(super) fn load_play_comparison_snapshot(s: &Store, play_id: i64) -> Option<PlayComparisonSnapshot> {
    let (key_count, game): (u8, String) = s
        .conn
        .query_row(
            "SELECT c.key_count, p.game FROM plays p JOIN charts c ON c.id = p.chart_id
             WHERE p.id = ?1 AND p.status IN ('verified','approximate') AND c.is_practice = 0",
            [play_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
        .filter(|&(k, _)| k > 0)?;

    let PlayObservations { obs, .. } = load_play_observations(s, key_count, Some(&game)).ok()?;
    let target_idx = obs.iter().position(|o| o.play_id == play_id)?;

    // Check if an immutable prospective prediction was recorded BEFORE this play.
    let prospective = s
        .conn
        .query_row(
            "SELECT id, created_at, slot_key, is_unfamiliar, prediction_json
             FROM plan_predictions
             WHERE matched_play_id = ?1 AND prediction_json IS NOT NULL
             ORDER BY created_at DESC LIMIT 1",
            [play_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .ok()
        .flatten();
    Some(PlayComparisonSnapshot { key_count, obs, target_idx, prospective })
}

/// Use a frozen prospective prediction if available. Otherwise forecast from
/// the replay history strictly before the target play.
pub(super) fn prediction_comparison_for_play(snapshot: PlayComparisonSnapshot) -> Option<PlayPredictionComparison> {
    let PlayComparisonSnapshot { key_count, obs, target_idx, prospective } = snapshot;
    let target_obs = &obs[target_idx];
    if skill_model::classify_play_outcome(target_obs) == PlayOutcomeKind::AmbiguousQuit {
        return None;
    }
    let prior_obs = &obs[..target_idx];
    let is_unfamiliar = !prior_obs
        .iter()
        .any(|o| o.chart_hash.eq_ignore_ascii_case(&target_obs.chart_hash));
    let prior_model = skill_model::build_skill_model(prior_obs, key_count, None, target_obs.played_at_ms);

    if let Some((pred_id, created_at, slot_key, unfam_flag, pred_str)) = prospective
        && let Ok(frozen_pred) = serde_json::from_str::<ChartPrediction>(&pred_str)
    {
        let report = diagnostics::investigate_discrepancy(
            &frozen_pred,
            target_obs,
            &prior_model,
            unfam_flag.map_or(is_unfamiliar, |v| v != 0),
            prior_model.current_fatigue_load,
            PredictionSource::Prospective,
        );
        return Some(PlayPredictionComparison {
            prediction_id: Some(pred_id),
            recorded_at_ms: Some(created_at),
            slot_key: Some(slot_key),
            prediction: frozen_pred,
            report,
        });
    }

    if prior_model.n_plays < 3 {
        return None;
    }
    let preq_pred = skill_model::predict_chart_full(
        &prior_model,
        &target_obs.profile,
        target_obs.rate,
        target_obs.mods,
        target_obs.game_difficulty_at_rate,
        prior_model.target_acc,
        prior_model.current_fatigue_load,
    );
    let report = diagnostics::investigate_discrepancy(
        &preq_pred,
        target_obs,
        &prior_model,
        is_unfamiliar,
        prior_model.current_fatigue_load,
        PredictionSource::PrequentialBacktest,
    );
    Some(PlayPredictionComparison {
        prediction_id: None,
        recorded_at_ms: None,
        slot_key: None,
        prediction: preq_pred,
        report,
    })
}

#[tauri::command]
pub async fn predict_chart_preview(
    state: State<'_, AppState>,
    md5: String,
    rate: Option<f64>,
    mods: Option<i64>,
) -> R<ChartPrediction> {
    check_len("md5", &md5, 64)?;
    let rate = rate.unwrap_or(1.0).clamp(0.5, 2.0);
    let mods = mods.unwrap_or(0);
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = rd.lock().unwrap_or_else(|p| p.into_inner());
        let (key_count, prof_json, diffs_json): (i64, String, String) = s
            .conn
            .query_row(
                "SELECT key_count, profile_json, difficulties_json FROM chart_catalog WHERE LOWER(md5)=LOWER(?1)",
                [&md5],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| "Chart not found in catalog.".to_string())?;
        let profile: ChartProfile = serde_json::from_str(&prof_json).map_err(e)?;
        let diffs = catalog::parse_difficulties_json(&diffs_json);
        let PlayObservations { obs, .. } = load_play_observations(&s, key_count as u8, None)?;
        drop(s);
        let model = skill_model::build_skill_model(&obs, key_count as u8, None, now_ms());
        let gd = catalog::difficulty_at_rate(&diffs, rate)
            .or_else(|| profile.game_difficulty_1x.map(|g| g * rate.powf(model.params.rate_exponent)));
        Ok(skill_model::predict_chart_full(
            &model,
            &profile,
            rate,
            mods,
            gd,
            model.target_acc,
            model.current_fatigue_load,
        ))
    })
    .await
    .map_err(e)?
}

pub(crate) fn persist_synced_playlist_rows(
    conn: &rusqlite::Connection,
    specs: &[ManagedPlaylistSpec],
    res: &PlaylistSyncResult,
) {
    let now = now_ms();
    let id_by_slot: HashMap<&str, i64> = res.playlist_ids.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let Ok(tx) = conn.unchecked_transaction() else { return };
    for spec in specs {
        let qid = id_by_slot.get(spec.slot_key.as_str()).copied();
        let md5s_json = serde_json::to_string(&spec.md5s).unwrap_or_else(|_| "[]".into());
        let _ = tx.execute(
            "INSERT INTO managed_quaver_playlists(slot_key, quaver_playlist_id, name, description, enabled, last_synced_at, last_synced_md5s_json)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)
             ON CONFLICT(slot_key) DO UPDATE SET
               quaver_playlist_id = COALESCE(excluded.quaver_playlist_id, managed_quaver_playlists.quaver_playlist_id),
               name = excluded.name,
               description = excluded.description,
               last_synced_at = excluded.last_synced_at,
               last_synced_md5s_json = excluded.last_synced_md5s_json",
            params![spec.slot_key, qid, spec.name, spec.description, now, md5s_json],
        );
    }
    let _ = tx.commit();
}

pub(crate) fn load_owned_playlist_map(conn: &rusqlite::Connection) -> HashMap<String, i64> {
    conn.prepare(
        "SELECT slot_key, quaver_playlist_id FROM managed_quaver_playlists WHERE quaver_playlist_id IS NOT NULL",
    )
    .ok()
    .map(|mut st| {
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .ok()
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

#[tauri::command]
pub async fn sync_chart_catalog(app: tauri::AppHandle, state: State<'_, AppState>) -> R<CatalogSyncReport> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?
        };
        let app_ev = app.clone();
        let rep = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let rep = catalog::sync_catalog(&s.conn, &dir, move |done, total| {
                let _ = app_ev.emit("catalog-progress", json!({ "done": done, "total": total }));
            })?;
            allow_backgrounds(&app, &s);
            rep
        };
        let _ = app.emit("catalog-progress", json!({ "done": rep.total, "total": rep.total, "stage": "done" }));
        Ok(rep)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn get_training_coach(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    req: Option<TrainingCoachRequest>,
) -> R<TrainingCoachResponse> {
    let req = req.unwrap_or_default();
    let wr = state.writer.clone();
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Lazily populate chart_catalog once if empty and Quaver is installed (skip in read_only mode).
        if req.read_only != Some(true) {
            let (catalog_empty, qdir) = {
                let s = rd.lock().unwrap_or_else(|p| p.into_inner());
                let cnt: i64 = s.conn.query_row("SELECT COUNT(*) FROM chart_catalog", [], |r| r.get(0)).unwrap_or(0);
                (cnt == 0, quaver_dir(&s))
            };
            if catalog_empty {
                if let Some(ref dir) = qdir {
                    let s = wr.lock().unwrap_or_else(|p| p.into_inner());
                    let app_ev = app.clone();
                    let _ = catalog::sync_catalog(&s.conn, dir, move |done, total| {
                        let _ = app_ev.emit("catalog-progress", json!({ "done": done, "total": total }));
                    });
                    allow_backgrounds(&app, &s);
                }
            }
        }

        let snapshot = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            load_coach_snapshot(&s, &req)?
        };
        let ComputedCoachPlan {
            key_count,
            available_key_counts,
            distinct_players,
            fatigue,
            model,
            plan,
            experiments,
            progression,
            candidates,
            managed_playlists,
            auto_sync_playlists,
        } = compute_coach_plan(snapshot, &req, now_ms());

        // Log fresh immutable recommendations for live out-of-sample auditing & resolve any pending ones,
        // unless the caller requested a passive read-only snapshot (e.g. Progress view).
        let live_predictions = if req.read_only == Some(true) {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            live_prediction_summary(&s.conn, key_count)
        } else {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            resolve_live_predictions(&s.conn);
            log_plan_predictions(&s.conn, key_count, &model, &candidates, &plan, now_ms());
            live_prediction_summary(&s.conn, key_count)
        };

        let pending_playlist_sync = PENDING_PLAYLIST_SYNC
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(|v| !v.is_empty());

        Ok(TrainingCoachResponse {
            key_count,
            available_key_counts,
            distinct_players,
            catalog_count: candidates.len(),
            in_session_fatigue: fatigue,
            quaver_running: quaver_playlists::is_quaver_running(),
            pending_playlist_sync,
            auto_sync_playlists,
            model,
            plan,
            experiments,
            progression,
            live_predictions,
            managed_playlists,
        })
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn set_chart_preference(state: State<'_, AppState>, md5: String, pref: i8) -> R<()> {
    check_len("md5", &md5, 64)?;
    if !(-1..=1).contains(&pref) {
        return Err("Preference must be -1, 0, or 1.".into());
    }
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        if pref == 0 {
            s.conn.execute("DELETE FROM chart_preferences WHERE LOWER(md5)=LOWER(?1)", [&md5]).map_err(e)?;
        } else {
            s.conn
                .execute(
                    "INSERT INTO chart_preferences(md5, pref, updated_at) VALUES (LOWER(?1), ?2, ?3)
                     ON CONFLICT(md5) DO UPDATE SET pref=excluded.pref, updated_at=excluded.updated_at",
                    params![md5, pref as i64, now_ms()],
                )
                .map_err(e)?;
        }
        Ok(())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn set_playlist_slot_enabled(state: State<'_, AppState>, slot_key: String, enabled: bool) -> R<()> {
    let slot = slot_from_key(&slot_key).ok_or("Unknown playlist slot.")?;
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = wr.lock().unwrap_or_else(|p| p.into_inner());
        s.conn
            .execute(
                "INSERT INTO managed_quaver_playlists(slot_key, name, description, enabled)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(slot_key) DO UPDATE SET enabled=excluded.enabled",
                params![slot_key, slot.default_name(), slot.immutable_description(), enabled as i64],
            )
            .map_err(e)?;
        Ok(())
    })
    .await
    .map_err(e)?
}

fn enabled_playlist_specs(plan: FullTrainingPlan, managed: &[ManagedPlaylistState]) -> Vec<ManagedPlaylistSpec> {
    let enabled: HashSet<&str> = managed.iter().filter(|m| m.enabled).map(|m| m.slot_key.as_str()).collect();
    plan.playlists
        .into_iter()
        .filter(|p| enabled.contains(p.slot_key.as_str()) && !p.items.is_empty())
        .map(|p| ManagedPlaylistSpec {
            slot_key: p.slot_key,
            name: p.name,
            description: p.description,
            md5s: p.items.into_iter().map(|i| i.md5).collect(),
            accent_rgb: slot_accent_rgb(p.slot),
        })
        .collect()
}

#[tauri::command]
pub async fn sync_quaver_playlists(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    mode: Option<String>,
    req: Option<TrainingCoachRequest>,
) -> R<PlaylistSyncResult> {
    let mode_str = mode.unwrap_or_else(|| "auto".into());
    if !["auto", "live", "queue"].contains(&mode_str.as_str()) {
        return Err("Invalid playlist sync mode.".into());
    }
    let req = req.unwrap_or_default();
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, data_dir, snapshot) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?;
            (dir, s.data_dir.clone(), load_coach_snapshot(&s, &req)?)
        };
        let ComputedCoachPlan { plan, managed_playlists, .. } = compute_coach_plan(snapshot, &req, now_ms());
        let specs = enabled_playlist_specs(plan, &managed_playlists);

        let running = quaver_playlists::is_quaver_running();
        if !running {
            let mut owned_map = {
                let s = wr.lock().unwrap_or_else(|p| p.into_inner());
                load_owned_playlist_map(&s.conn)
            };
            let res = quaver_playlists::sync_playlists_sqlite(&dir, &data_dir, &specs, &mut owned_map)?;
            {
                let s = wr.lock().unwrap_or_else(|p| p.into_inner());
                persist_synced_playlist_rows(&s.conn, &specs, &res);
                *PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|p| p.into_inner()) = None;
                save_pending_playlists_to_db(&s.conn, None);
            }
            return Ok(res);
        }

        if mode_str == "live" {
            let res = quaver_playlists::sync_playlists_live_ipc(&dir, &data_dir, &specs)?;
            {
                let s = wr.lock().unwrap_or_else(|p| p.into_inner());
                persist_synced_playlist_rows(&s.conn, &specs, &res);
            }
            return Ok(res);
        }

        // Quaver is open and mode is "auto" or "queue": queue safe SQLite sync for the moment Quaver exits.
        {
            let mut g = PENDING_PLAYLIST_SYNC
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *g = Some(specs.clone());
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            save_pending_playlists_to_db(&s.conn, Some(&specs));
        }
        quaver::ensure_pending_quaver_watcher(app, wr, dir);
        Ok(PlaylistSyncResult {
            mode: "queued".into(),
            synced: 0,
            removed: 0,
            skipped_missing_md5s: 0,
            backup_path: None,
            quaver_running: true,
            playlist_ids: Vec::new(),
            notes: vec![format!(
                "Quaver is open — queued {} RhythmSync playlist(s) to sync safely to quaver.db as soon as Quaver closes (or click Live update to refresh via IPC now).",
                specs.len()
            )],
        })
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn list_quaver_playlists(state: State<'_, AppState>) -> R<Vec<ExistingQuaverPlaylist>> {
    let rd = state.reader.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = {
            let s = rd.lock().unwrap_or_else(|p| p.into_inner());
            quaver_dir(&s)
        };
        let Some(dir) = dir else { return Ok(Vec::new()) };
        quaver_playlists::list_quaver_playlists(&dir)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
pub async fn remove_quaver_playlists(state: State<'_, AppState>) -> R<PlaylistSyncResult> {
    let wr = state.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, data_dir) = {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let dir = quaver_dir(&s).ok_or("Quaver install not found. Choose its folder in Games & devices.")?;
            (dir, s.data_dir.clone())
        };
        let res = quaver_playlists::remove_all_managed_playlists_sqlite(&dir, &data_dir)?;
        {
            let s = wr.lock().unwrap_or_else(|p| p.into_inner());
            let _ = s.conn.execute(
                "UPDATE managed_quaver_playlists SET quaver_playlist_id=NULL, last_synced_at=NULL, last_synced_md5s_json='[]'",
                [],
            );
            *PENDING_PLAYLIST_SYNC.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|p| p.into_inner()) = None;
            save_pending_playlists_to_db(&s.conn, None);
        }
        Ok(res)
    })
    .await
    .map_err(e)?
}

/// If the user opted in to `auto_sync_playlists`, regenerate enabled RhythmSync playlists
/// after new replays arrive: write directly when Quaver is closed, or queue for Quaver exit.
pub(crate) fn maybe_auto_sync_playlists(app: &tauri::AppHandle, writer: &Arc<Mutex<Store>>, dir: &Path) {
    let req = TrainingCoachRequest::default();
    let (data_dir, snapshot) = {
        let s = writer.lock().unwrap_or_else(|p| p.into_inner());
        if db::get_setting(&s.conn, "auto_sync_playlists").as_deref() != Some("1") {
            return;
        }
        let Ok(snapshot) = load_coach_snapshot(&s, &req) else {
            return;
        };
        (s.data_dir.clone(), snapshot)
    };
    let ComputedCoachPlan { plan, managed_playlists, .. } = compute_coach_plan(snapshot, &req, now_ms());
    let specs = enabled_playlist_specs(plan, &managed_playlists);
    if specs.is_empty() {
        return;
    }
    if !quaver_playlists::is_quaver_running() {
        let mut owned_map = {
            let s = writer.lock().unwrap_or_else(|p| p.into_inner());
            load_owned_playlist_map(&s.conn)
        };
        if let Ok(res) = quaver_playlists::sync_playlists_sqlite(dir, &data_dir, &specs, &mut owned_map) {
            let s = writer.lock().unwrap_or_else(|p| p.into_inner());
            persist_synced_playlist_rows(&s.conn, &specs, &res);
            let _ = app.emit("quaver-playlists-synced", &res);
        }
    } else {
        {
            let mut g = PENDING_PLAYLIST_SYNC
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *g = Some(specs.clone());
            let s = writer.lock().unwrap_or_else(|p| p.into_inner());
            save_pending_playlists_to_db(&s.conn, Some(&specs));
        }
        quaver::ensure_pending_quaver_watcher(app.clone(), writer.clone(), dir.to_path_buf());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rhythm_core::model::{JudgedEvent, Judgement};

    /// Manual check against a snapshot of the local app database (read-only copy).
    #[test]
    #[ignore]
    fn real_db_coach_snapshot() {
        let src = std::path::PathBuf::from(std::env::var("APPDATA").unwrap()).join("com.rhythmsync.app").join("rhythmsync.db");
        let tmp = std::env::temp_dir().join(format!("rs-real-coach-{}", now_ms()));
        std::fs::create_dir_all(&tmp).unwrap();
        let copy = tmp.join("rhythmsync.db");
        let ro = rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        ro.execute("VACUUM INTO ?1", [copy.to_string_lossy().as_ref()]).unwrap();
        drop(ro);
        let store = Store::new(crate::db::open(&copy).unwrap(), tmp.clone());
        match load_coach_snapshot(&store, &TrainingCoachRequest::default()) {
            Ok(snap) => {
                let plan = compute_coach_plan(snap, &TrainingCoachRequest::default(), now_ms());
                println!("OK key_count={} available={:?} candidates={}", plan.key_count, plan.available_key_counts, plan.candidates.len());
                if let Some(today) = plan.plan.playlist(rhythm_core::planner::PlaylistSlot::TodaysSession) {
                    for it in &today.items {
                        println!("  {:?} {:?} acc={:.1} gd={:?} {}", it.role, it.zone, it.predicted_acc, it.game_difficulty, it.title);
                    }
                }
            }
            Err(err) => panic!("coach snapshot failed: {err}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn stamina_event(target_ms: i32, kind: EventKind, judgement: Judgement) -> AnalysedEvent {
        AnalysedEvent {
            e: JudgedEvent {
                note_index: 0,
                lane: 1,
                kind,
                target_ms,
                input_ms: None,
                judgement,
                game_hit_difference: None,
                hit_error_ms: None,
                miss_kind: None,
            },
            tags: 0,
            local_nps: 0.0,
            position: 0.0,
        }
    }

    #[test]
    fn rolling_clean_nps_uses_real_time_and_skips_windows_longer_than_the_play() {
        let mut events: Vec<_> = (0..=160)
            .map(|i| stamina_event(200 * i, EventKind::Head, Judgement::Perf))
            .collect();
        events.insert(16, stamina_event(3_100, EventKind::Release, Judgement::Miss));
        assert_eq!(
            compute_rolling_clean_nps(&events, 2.0),
            [(5, 10.0), (15, 10.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)]
        );
    }

    #[test]
    fn rolling_clean_nps_requires_weighted_head_accuracy_and_enough_heads() {
        let mut events: Vec<_> = (0..=10)
            .map(|i| stamina_event(500 * i, EventKind::Head, Judgement::Great))
            .collect();
        assert_eq!(compute_rolling_clean_nps(&events, 1.0)[0], (5, 0.0));
        events.remove(0);
        events.truncate(7);
        for event in &mut events {
            event.e.judgement = Judgement::Marv;
        }
        events.insert(0, stamina_event(0, EventKind::Release, Judgement::Marv));
        events.push(stamina_event(5_000, EventKind::Release, Judgement::Marv));
        assert_eq!(compute_rolling_clean_nps(&events, 1.0)[0], (5, 0.0));
    }

    #[test]
    fn rolling_clean_nps_finds_windows_that_become_clean_between_head_events() {
        let events: Vec<_> = (0..=8)
            .map(|i| stamina_event(100 * i, EventKind::Head, Judgement::Miss))
            .chain((0..8).map(|i| stamina_event(1_000 + 500 * i, EventKind::Head, Judgement::Marv)))
            .chain([stamina_event(8_000, EventKind::Release, Judgement::Marv)])
            .collect();
        assert_eq!(compute_rolling_clean_nps(&events, 1.0)[0], (5, 1.6));
    }

    #[test]
    fn coach_accepts_available_modes_and_defaults_to_the_most_played() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        assert_eq!(available_key_counts(&conn), (Vec::new(), 0));
        conn.execute_batch(
            "INSERT INTO chart_catalog(md5, game, key_count, title, artist, difficulty_name,
                creator, qua_path, length_ms, bpm, profile_version, profile_json, file_mtime, indexed_at)
             SELECT 'catalog-' || mode, 'quaver', mode, '', '', '', '', '', 0, 0, 'v1', '{}', 0, 0
             FROM (SELECT 0 AS mode UNION ALL SELECT 1 UNION ALL SELECT 4 UNION ALL SELECT 5
                   UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9
                   UNION ALL SELECT 10 UNION ALL SELECT 18);
             INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
             VALUES (1, 'source-nine', 'test', '', '', 0, 0), (2, 'replay-nine', 'test', '', '', 0, 0);
             INSERT INTO charts(id, game, hash, title, artist, creator, difficulty_name, key_count,
                 note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, source_file_id, parser_version, is_practice)
             VALUES (1, 'quaver', 'nine', '', '', '', '', 9, 0, 0, 0, 0, 0, 0, 1, 'v1', 0);
             INSERT INTO plays(game, source_file_id, replay_hash, chart_hash, chart_id, player_name,
                 played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
             VALUES ('quaver', 2, 'replay-nine', 'nine', 1, 'Player', 1, 0, '', 1, '{}', 'verified', 'v1', 1);"
        ).unwrap();
        let store = Store::new(conn, PathBuf::new());
        assert_eq!(available_key_counts(&store.conn), (vec![1, 4, 5, 6, 7, 8, 9, 10, 18], 9));
        for (requested, expected) in [(None, 9), (Some(0), 9), (Some(12), 9), (Some(5), 5),
            (Some(6), 6), (Some(8), 8), (Some(10), 10), (Some(18), 18)] {
            let req = TrainingCoachRequest { key_count: requested, ..Default::default() };
            assert_eq!(load_coach_snapshot(&store, &req).unwrap().key_count, expected);
        }
    }

    #[test]
    fn coach_snapshot_reports_distinct_nonblank_players_from_eligible_replays() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        conn.execute_batch(
            "WITH RECURSIVE ids(i) AS (VALUES (1) UNION ALL SELECT i + 1 FROM ids WHERE i < 10)
             INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
             SELECT i, 'source-' || i, 'test', '', '', 0, 0 FROM ids;
             INSERT INTO charts(id, game, hash, title, artist, creator, difficulty_name, key_count,
                                note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps,
                                source_file_id, parser_version, is_practice)
             VALUES (1, 'quaver', 'four', 'Four', '', '', 'Hard', 4, 0, 0, 0, 0, 0, 0, 1, 'v1', 0),
                    (2, 'quaver', 'seven', 'Seven', '', '', 'Hard', 7, 0, 0, 0, 0, 0, 0, 2, 'v1', 0),
                    (3, 'quaver', 'drill', 'Drill', '', '', 'Hard', 4, 0, 0, 0, 0, 0, 0, 3, 'v1', 1);
             INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id,
                               player_name, played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
             VALUES (4, 'quaver', 4, 'rh4', 'four', 1, 'Zed', 4, 0, '', 1, '{}', 'verified', 'v1', 0),
                    (5, 'quaver', 5, 'rh5', 'four', 1, 'Alpha', 5, 0, '', 1, '{}', 'approximate', 'v1', 0),
                    (6, 'quaver', 6, 'rh6', 'four', 1, 'Zed', 6, 0, '', 1, '{}', 'verified', 'v1', 0),
                    (7, 'quaver', 7, 'rh7', 'four', 1, '  ', 7, 0, '', 1, '{}', 'verified', 'v1', 0),
                    (8, 'quaver', 8, 'rh8', 'four', 1, 'Mismatch', 8, 0, '', 1, '{}', 'mismatch', 'v1', 0),
                    (9, 'quaver', 9, 'rh9', 'seven', 2, 'Seven', 9, 0, '', 1, '{}', 'verified', 'v1', 0),
                    (10, 'quaver', 10, 'rh10', 'drill', 3, 'Drill', 10, 0, '', 1, '{}', 'verified', 'v1', 0);
             INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early,
                                      validation_json, events_json, analysis_json, computed_at)
             SELECT id, 'v1', 0, 0, '{}', '[]', '{}', 0 FROM plays;",
        )
        .unwrap();
        let store = Store::new(conn, PathBuf::new());
        let req = TrainingCoachRequest { key_count: Some(4), ..Default::default() };
        let snapshot = load_coach_snapshot(&store, &req).unwrap();
        assert_eq!(snapshot.observations.distinct_players, ["Alpha", "Zed"]);
    }

    #[test]
    fn live_prediction_resolution_matches_completed_plays_and_enforces_immutability() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();

        let t0: i64 = 1_750_000_000_000;
        // Seed a source file, chart, and an open prediction logged at t0.
        conn.execute(
            "INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
             VALUES (1, 'sha-c', 'quaver_chart', 'a.qua', 'a.qua', 100, ?1),
                    (2, 'sha-r1', 'quaver_replay', 'r1.qr', 'r1.qr', 100, ?1),
                    (3, 'sha-r2', 'quaver_replay', 'r2.qr', 'r2.qr', 100, ?1)",
            [t0],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO charts(id, game, hash, title, artist, creator, difficulty_name, key_count, note_count, ln_count, length_ms, dominant_bpm, avg_nps, peak_nps, source_file_id, parser_version, is_practice)
             VALUES (10, 'quaver', 'ABCDEF1234', 'Test Song', 'Artist', 'Mapper', 'Hard', 4, 500, 10, 90000, 180.0, 5.5, 9.0, 1, 'v1', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO plan_predictions(created_at, key_count, slot_key, md5, rate, predicted_acc, interval_lo, interval_hi, p_target, target_acc, p_clear, is_unfamiliar)
             VALUES (?1, 4, 'todays_session', 'abcdef1234', 1.0, 95.5, 93.0, 98.0, 0.45, 96.0, 0.90, 1)",
            [t0],
        )
        .unwrap();

        // Immutability guard: attempting to retroactively alter predicted_acc MUST fail!
        let tamper = conn.execute(
            "UPDATE plan_predictions SET predicted_acc = 99.0 WHERE id = 1",
            [],
        );
        assert!(tamper.is_err(), "SQLite immutability trigger must reject forecast tampering");

        // An ambiguous quit with no judgement counts (ended_early = 1) must NOT resolve the prediction.
        conn.execute(
            "INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id, player_name, played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
             VALUES (100, 'quaver', 2, 'rh1', 'abcdef1234', 10, 'P', ?1, 0, '', 1.0, '{\"accuracy\":72.0}', 'verified', 'v1', ?1)",
            [t0 + 60_000],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early, validation_json, events_json, analysis_json, computed_at)
             VALUES (100, 'v1', 72.0, 1, '{}', '[]', '{}', ?1)",
            [t0 + 60_000],
        )
        .unwrap();
        assert_eq!(resolve_live_predictions(&conn), 0);

        // Earlier clears, incompatible mods and a run of ambiguous quits must be skipped.
        for (i, (played_at, mods, ended_early)) in [
            (t0 - 1, 0, false),
            (t0, mods::MIRROR, false),
            (t0, mods::NO_LN, false),
        ].into_iter().chain((0..7).map(|i| (t0 + 61_000 + i, 0, true))).enumerate() {
            let id = 200 + i as i64;
            conn.execute(
                "INSERT INTO source_files(id, sha256, kind, original_path, stored_name, size, imported_at)
                 VALUES (?1, 'sha-extra-' || ?1, 'quaver_replay', 'a.qr', 'extra-' || ?1, 100, ?2)",
                params![id, t0],
            ).unwrap();
            conn.execute(
                "INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id,
                                   player_name, played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
                 VALUES (?1, 'quaver', ?1, 'rh-extra-' || ?1, 'abcdef1234', 10, 'P', ?2,
                         ?3, '', 1.0, ?4, 'verified', 'v1', ?2)",
                params![id, played_at, mods, if ended_early { r#"{"accuracy":96.0,"counts":[15]}"# } else { r#"{"accuracy":96.0,"counts":[500]}"# }],
            ).unwrap();
            conn.execute(
                "INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early, validation_json, events_json, analysis_json, computed_at)
                 VALUES (?1, 'v1', 96.0, ?2, '{}', '[]', '{}', ?3)",
                params![id, ended_early, t0],
            ).unwrap();
        }
        assert_eq!(resolve_live_predictions(&conn), 0);
        conn.execute(
            "INSERT INTO plan_predictions(created_at, key_count, slot_key, md5, rate, predicted_acc, interval_lo, interval_hi, p_target, target_acc, p_clear, is_unfamiliar, model_version)
             VALUES (?1, 4, 'progress_validation', 'abcdef1234', 1.0, 92.5, 91.0, 94.0, 0.45, 96.0, 0.90, 1, ?2)",
            params![t0, skill_model::SKILL_MODEL_VERSION],
        ).unwrap();

        // A completed validated play at matching rate resolves the prediction accurately.
        conn.execute(
            "INSERT INTO plays(id, game, source_file_id, replay_hash, chart_hash, chart_id, player_name, played_at, mods, mod_names, rate, recorded_json, status, parser_version, imported_at)
             VALUES (101, 'quaver', 3, 'rh2', 'ABCDEF1234', 10, 'P', ?1, 0, '', 1.0, '{\"accuracy\":96.5,\"counts\":[300,150,40,5,2,3]}', 'verified', 'v1', ?1)",
            [t0 + 180_000],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO play_derived(play_id, analysis_version, accuracy, ended_early, validation_json, events_json, analysis_json, computed_at)
             VALUES (101, 'v1', 96.5, 0, '{}', '[]', '{}', ?1)",
            [t0 + 180_000],
        )
        .unwrap();
        assert_eq!(resolve_live_predictions(&conn), 1);
        assert_eq!(resolve_live_predictions(&conn), 0);

        // Once resolved, attempting to overwrite matched_play_id or actual_acc MUST fail!
        let retamper = conn.execute(
            "UPDATE plan_predictions SET actual_acc = 95.5 WHERE id = 1",
            [],
        );
        assert!(retamper.is_err(), "SQLite trigger must reject retroactive resolution edits");

        let sum = live_prediction_summary(&conn, 4);
        assert_eq!(sum.n_resolved, 1);
        assert_eq!(sum.n_pending, 1);
        assert_eq!(sum.n_unfamiliar_resolved, 1);
        assert!((sum.mae_pp.unwrap() - 1.0).abs() < 1e-9);
        assert!((sum.signed_bias_pp.unwrap() - 1.0).abs() < 1e-9);
        assert!((sum.coverage_80.unwrap() - 1.0).abs() < 1e-9);
        assert!((sum.winkler_80_pp.unwrap() - 5.0).abs() < 1e-9);
        assert!((sum.survival_brier.unwrap() - 0.01).abs() < 1e-9);
        assert!(sum.version_note.unwrap().contains(skill_model::SKILL_MODEL_VERSION));

        // Exact issuance-time equality is eligible once the replay has the correct mods.
        conn.execute("UPDATE plays SET mods = 0 WHERE id = 201", []).unwrap();
        assert_eq!(resolve_live_predictions(&conn), 1);
        let current = live_prediction_summary(&conn, 4);
        assert_eq!(current.n_resolved, 1);
        assert_eq!(current.n_pending, 0);
        assert_eq!(current.mae_pp, Some(3.5));
        assert!(current.version_note.is_none());
    }
}


