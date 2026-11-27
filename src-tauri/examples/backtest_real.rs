//! Read-only temporal backtest & Six Trillion Years [Hard] validation against a real RhythmSync SQLite DB.
//! Usage: cargo run --manifest-path src-tauri/Cargo.toml --example backtest_real -- "<path to rhythmsync.db>"

use rhythm_core::analysis::{AnalysedEvent, SessionAnalysis};
use rhythm_core::chart_profile::{self, ChartProfile};
use rhythm_core::diagnostics::{self, PredictionSource};
use rhythm_core::skill_model::{self, PlayObservation, SectionOutcome};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    let db_path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let appdata = std::env::var("APPDATA").expect("APPDATA env var");
            PathBuf::from(appdata).join("com.rhythmsync.app").join("rhythmsync.db")
        });
    let data_dir = db_path.parent().unwrap().to_path_buf();
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open rhythmsync.db read-only");

    let mut st = conn
        .prepare(
            "SELECT p.id, p.chart_hash, c.title || ' [' || c.difficulty_name || ']', p.played_at,
                    c.key_count, p.rate, p.mods, p.recorded_json, d.ended_early, d.head_mad, d.head_median,
                    d.analysis_json, d.events_json, c.game_difficulty, sf.stored_name, c.path
             FROM plays p
             JOIN charts c ON c.id = p.chart_id
             JOIN play_derived d ON d.play_id = p.id
             JOIN source_files sf ON sf.id = c.source_file_id
             WHERE p.status IN ('verified', 'approximate')
               AND c.is_practice = 0
               AND c.key_count = 4
             ORDER BY p.played_at ASC, p.id ASC",
        )
        .unwrap();

    let mut prof_cache: HashMap<String, ChartProfile> = HashMap::new();
    let mut obs: Vec<PlayObservation> = Vec::new();
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)? as u8,
                r.get::<_, f64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, bool>(8)?,
                r.get::<_, Option<f64>>(9)?,
                r.get::<_, Option<f64>>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, String>(12)?,
                r.get::<_, Option<f64>>(13)?,
                r.get::<_, String>(14)?,
                r.get::<_, Option<String>>(15)?,
            ))
        })
        .unwrap();

    for row in rows.flatten() {
        let (
            play_id, chart_hash, chart_label, played_at_ms, kc, rate, mods, rec_str,
            ended_early, head_mad, head_median, analysis_str, events_str, chart_gd, stored_name, chart_path,
        ) = row;
        let hkey = chart_hash.to_ascii_lowercase();
        let profile = if let Some(p) = prof_cache.get(&hkey) {
            p.clone()
        } else {
            let bytes = std::fs::read(data_dir.join("originals").join(&stored_name))
                .ok()
                .or_else(|| chart_path.as_deref().and_then(|p| std::fs::read(p).ok()));
            let Some(bytes) = bytes else { continue };
            let Ok(chart) = rhythm_core::quaver::parse_chart(&bytes) else { continue };
            let p = chart_profile::extract_chart_profile(&chart, chart_gd);
            prof_cache.insert(hkey, p.clone());
            p
        };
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
        let left_mad = analysis.as_ref().and_then(|a| a.hands.iter().find(|h| h.key == "hand:left" && h.n_hits >= 20).map(|h| h.summary.mad));
        let right_mad = analysis.as_ref().and_then(|a| a.hands.iter().find(|h| h.key == "hand:right" && h.n_hits >= 20).map(|h| h.summary.mad));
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
        let gd = chart_gd.or(profile.game_difficulty_1x).map(|g| g * rate);
        obs.push(PlayObservation {
            play_id,
            chart_hash,
            chart_label,
            played_at_ms,
            key_count: kc,
            rate,
            mods,
            accuracy,
            centered_accuracy,
            ended_early,
            head_mad: head_mad.unwrap_or(f64::NAN),
            head_median: head_median.unwrap_or(0.0),
            miss_count,
            total_judgements,
            judged_fraction,
            profile,
            game_difficulty_at_rate: gd,
            per_skill_acc,
            left_mad,
            right_mad,
            lane_mads: Vec::new(),
            rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
            sections,
        });
    }

    let now = obs.last().map(|o| o.played_at_ms).unwrap_or(0);
    let (model, audit) = skill_model::build_skill_model_with_audit(&obs, 4, None, now);
    let c = &model.calibration;
    println!("=== Real-DB Prequential Backtest ({} eligible plays, {} completed) ===", model.n_total_eligible, model.n_plays);
    println!("Status: {:?} | {}", c.status, c.verdict);
    let survival = &c.survival;
    println!(
        "Survival: n={}, Brier={:.3} (base={:.3}, diff={}), LogLoss={:.3}, beats_base={}",
        survival.n_evaluated, survival.brier_score, survival.baseline_rate_brier,
        optional(survival.baseline_diff_brier, 3), survival.log_loss, survival.beats_base_rate,
    );
    print_gain("base rate", survival.paired_base_n, survival.paired_base_gain, survival.paired_base_ci_lo);
    print_gain("difficulty", survival.paired_diff_n, survival.paired_diff_gain, survival.paired_diff_ci_lo);
    println!(
        "  Murphy (binned): REL={:.4}, RES={:.4}, UNC={:.4}, binned Brier={:.4}",
        survival.reliability, survival.resolution, survival.uncertainty,
        survival.reliability - survival.resolution + survival.uncertainty,
    );
    for bin in &survival.calibration_bins {
        let close = if bin.hi == 1.0 { "]" } else { ")" };
        println!(
            "    [{:.2}, {:.2}{} n={:>3} mean p={} observed={}",
            bin.lo, bin.hi, close, bin.n, optional(bin.mean_probability, 3), optional(bin.clear_rate, 3),
        );
    }
    println!("Centred target Brier conditional on clear: {:.3}", c.brier_score);
    for m in &c.metrics {
        println!(
            "{:<19} n={:>2} MAE={:.2} {} (naive={:.2}, diff={}) Winkler={:.2} (naive={:.2}) CRPS={} cov={:.1}% low={:.1}% high={:.1}%",
            m.label, m.n_evaluated, m.mae, m.unit, m.baseline_mean_mae, optional(m.baseline_diff_mae, 2),
            m.winkler_80, m.baseline_mean_winkler, optional(m.crps, 2), 100.0 * m.coverage_80,
            100.0 * m.below_rate, 100.0 * m.above_rate,
        );
        print_gain("running mean", m.paired_naive_n, m.paired_naive_gain, m.paired_naive_ci_lo);
        print_gain("difficulty", m.paired_diff_n, m.paired_diff_gain, m.paired_diff_ci_lo);
    }
    println!(
        "Unfamiliar (n={}): MAE={:.2} pp, Winkler={:.2}, cov={:.0}% | Familiar (n={}): MAE={:.2} pp",
        c.unfamiliar_audit.n_evaluated, c.unfamiliar_audit.mae_pp, c.unfamiliar_audit.winkler_80, c.unfamiliar_audit.coverage_80 * 100.0,
        c.familiar_audit.n_evaluated, c.familiar_audit.mae_pp
    );

    if let Some(idx) = obs.iter().position(|o| o.chart_label.eq_ignore_ascii_case("Six Trillion Years and Overnight Story [Hard]")) {
        let prior_model = skill_model::build_skill_model(&obs[..idx], 4, None, obs[idx].played_at_ms);
        let st = &obs[idx];
        let pred = skill_model::predict_chart_full(
            &prior_model,
            &st.profile,
            st.rate,
            st.mods,
            st.game_difficulty_at_rate,
            prior_model.target_acc,
            prior_model.current_fatigue_load,
        );
        let rep = diagnostics::investigate_discrepancy(&pred, st, &prior_model, true, prior_model.current_fatigue_load, PredictionSource::PrequentialBacktest);
        println!("\n=== Out-of-sample Prediction for {} (using ONLY {} prior plays) ===", st.chart_label, idx);
        println!("Zone: {:?} | Verdict: {:?} | Section r={}", pred.zone, rep.verdict, optional(rep.section_correlation, 6));
        let survived = skill_model::classify_play_outcome(st) == skill_model::PlayOutcomeKind::Cleared;
        println!(
            "  Survival: p_clear={:.6}, cleared={}, Brier={:.6}, LogLoss={:.6}; centred target={:.4}%, p_target={:.6}",
            pred.p_clear, survived, (pred.p_clear - f64::from(survived)).powi(2),
            skill_model::log_loss(pred.p_clear, survived), prior_model.target_acc, pred.p_target,
        );
        for (label, point, lo, hi, actual) in [
            ("Raw accuracy (%)", pred.predicted_acc, pred.interval_lo, pred.interval_hi, Some(st.accuracy)),
            ("Centred accuracy (%)", pred.centered_predicted_acc, pred.centered_interval_lo, pred.centered_interval_hi, st.centered_accuracy),
            ("Miss count", pred.predicted_misses, pred.misses_lo, pred.misses_hi, Some(st.miss_count as f64)),
            ("Timing MAD (ms)", pred.predicted_mad_ms, pred.mad_lo, pred.mad_hi, Some(st.head_mad)),
        ] {
            let actual = actual.filter(|value| value.is_finite());
            println!(
                "  {:<20} forecast={:.4} [{:.4}, {:.4}], actual={}, error={}, covered={}",
                label, point, lo, hi, optional(actual, 4), optional(actual.map(|v| v - point), 4),
                actual.map_or("n/a", |v| if (lo..=hi).contains(&v) { "yes" } else { "no" }),
            );
        }
        println!("Learned: {}", rep.what_system_learned);
    } else {
        println!("\nNo eligible replay matched Six Trillion Years and Overnight Story [Hard].");
    }
    let prog = diagnostics::analyze_progression(&obs, &audit, &model, now);
    println!("\n=== Progression Intelligence ===");
    println!("Headline: {}", prog.headline);
    for ins in &prog.insights {
        println!("  [{:?}] {}: {}", ins.evidence_level, ins.title, ins.detail);
    }
}

fn optional(value: Option<f64>, precision: usize) -> String {
    value.map_or_else(|| "n/a".to_string(), |v| format!("{v:.precision$}"))
}

fn print_gain(baseline: &str, n: usize, gain: Option<f64>, lower: Option<f64>) {
    println!("  Paired vs {baseline}: n={n}, gain={}, 95% CI lower={}", optional(gain, 4), optional(lower, 4));
}
