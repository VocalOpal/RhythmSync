//! Integration & regression tests for RhythmSync's personalised predictive performance model,
//! multidimensional dynamic boundaries, discrepancy learning, progression intelligence, and
//! dynamic Quaver training collections.

use rhythm_core::chart_profile::{ChartProfile, extract_chart_profile};
use rhythm_core::diagnostics::{
    DiscrepancyVerdict, PredictionSource, analyze_progression, investigate_discrepancy,
};
use rhythm_core::model::{Chart, ChartNote, Game, TimingPoint};
use rhythm_core::planner::{CandidateChart, PlannerConfig, PlaylistSlot, plan_all_playlists};
use rhythm_core::skill_model::{
    PlayObservation, SectionOutcome, build_skill_model, build_skill_model_with_audit, predict_chart_full,
};

const DAY_MS: i64 = 86_400_000;

/// Build a deterministic chart matching the structural profile of
/// Six Trillion Years and Overnight Story [Hard] (4K, ~817 notes, ~96s, avg ~8.5 NPS,
/// peak ~13.0 NPS, back-loaded sustained pressure with brief 20-30s recovery).
fn six_trillion_hard_chart() -> Chart {
    // Target per-10s density profile: [2.8, 8.8, 6.2, 9.9, 8.3, 9.2, 9.8, 10.3, 9.9, 10.6]
    let sec_nps = [2.8, 8.8, 6.2, 9.9, 8.3, 9.2, 9.8, 10.3, 9.9, 10.6];
    let mut notes = Vec::new();
    let mut idx = 0usize;
    for (si, &nps) in sec_nps.iter().enumerate() {
        let start_ms = (si as i32) * 10_000;
        let dur_ms = if si == 9 { 6_000 } else { 10_000 };
        let count = ((nps * dur_ms as f64) / 1000.0).round() as usize;
        let step = (dur_ms as f64 / count.max(1) as f64).max(40.0);
        for k in 0..count {
            let t = start_ms + (k as f64 * step) as i32;
            let lane = [1u8, 2, 3, 4, 2, 3, 1, 4][(idx + si) % 8];
            notes.push(ChartNote {
                index: idx,
                start_ms: t,
                end_ms: None,
                lane,
                is_mine: false,
            });
            idx += 1;
            // Add occasional jumps in the high-density sections (>= 9 NPS) to reflect jumpstream/chord density
            if nps >= 9.0 && k % 5 == 0 {
                let other_lane = if lane <= 2 { lane + 2 } else { lane - 2 };
                notes.push(ChartNote {
                    index: idx,
                    start_ms: t,
                    end_ms: None,
                    lane: other_lane,
                    is_mine: false,
                });
                idx += 1;
            }
        }
    }
    notes.sort_by_key(|n| (n.start_ms, n.lane));
    for (i, n) in notes.iter_mut().enumerate() {
        n.index = i;
    }
    Chart {
        game: Game::Quaver,
        hash: "six-trillion-hard-fixture".into(),
        title: "Six Trillion Years and Overnight Story".into(),
        artist: "kemu".into(),
        creator: "fixture".into(),
        difficulty_name: "Hard".into(),
        key_count: 4,
        has_scratch: false,
        audio_file: None,
        background_file: None,
        notes,
        timing_points: vec![TimingPoint { start_ms: 0.0, bpm: 186.0 }],
        map_id: None,
        mapset_id: None,
    }
}

fn make_training_chart(nps: f64, length_s: f64, jump_every: Option<usize>) -> ChartProfile {
    let mut notes = Vec::new();
    let count = (nps * length_s).round() as usize;
    let step = (length_s * 1000.0 / count.max(1) as f64).max(35.0);
    let mut idx = 0usize;
    for k in 0..count {
        let t = (k as f64 * step) as i32;
        let lane = [1u8, 2, 3, 4, 3, 2][k % 6];
        notes.push(ChartNote { index: idx, start_ms: t, end_ms: None, lane, is_mine: false });
        idx += 1;
        if let Some(je) = jump_every
            && k % je == 0
        {
            notes.push(ChartNote {
                index: idx,
                start_ms: t,
                end_ms: None,
                lane: if lane <= 2 { lane + 2 } else { lane - 2 },
                is_mine: false,
            });
            idx += 1;
        }
    }
    notes.sort_by_key(|n| (n.start_ms, n.lane));
    for (i, n) in notes.iter_mut().enumerate() {
        n.index = i;
    }
    let ch = Chart {
        game: Game::Quaver,
        hash: format!("train-{nps:.1}-{length_s:.0}"),
        title: "Training".into(),
        artist: "A".into(),
        creator: "C".into(),
        difficulty_name: "D".into(),
        key_count: 4,
        has_scratch: false,
        audio_file: None,
        background_file: None,
        notes,
        timing_points: vec![TimingPoint { start_ms: 0.0, bpm: 180.0 }],
        map_id: None,
        mapset_id: None,
    };
    extract_chart_profile(&ch, Some(nps * 1.45))
}

#[test]
fn six_trillion_hard_regression_fixture_predicts_all_five_metrics_and_deterioration() {
    // Build a realistic 36-play historical trajectory reflecting a 4K player clearing 5.5–8.5 NPS
    // charts with a ~-26 ms early bias (rushing slightly faster on dense charts), struggling/failing
    // above ~11 NPS, and never having played Six Trillion Years [Hard] before.
    let t0: i64 = 1_795_000_000_000;
    let mut history: Vec<PlayObservation> = Vec::new();
    let densities = [5.5, 6.2, 7.0, 7.8, 8.2, 12.5, 6.5, 7.4, 8.0, 14.0, 6.8, 8.4];
    for i in 0..36 {
        let nps = densities[i % densities.len()];
        let fail = nps >= 12.0;
        let prof = make_training_chart(nps, 95.0, if i % 2 == 0 { Some(4) } else { None });
        let jitter = ((i % 5) as f64 - 2.0) * 1.1; // realistic play-to-play variance
        let centered_acc = (94.0 - 16.5 * (nps / 5.9).ln() + jitter).clamp(60.0, 99.0);
        let bias_ms = -20.0 - 2.3 * (nps - 4.5).max(0.0); // density-dependent early rushing
        let offset_pen = (bias_ms.abs() - 14.0).max(0.0) * 0.65;
        let raw_acc = (centered_acc - offset_pen).clamp(45.0, centered_acc);
        let mad_ms = (15.5 + 1.55 * nps).clamp(12.0, 50.0);
        let miss_rate = if fail { 0.14 } else { (0.002 + 0.006 * (nps - 5.5).max(0.0)).clamp(0.001, 0.05) };
        let total_j = if fail { 180 } else { prof.note_count };
        let misses = (miss_rate * total_j as f64).round() as usize;

        history.push(PlayObservation {
            play_id: (i + 1) as i64,
            chart_hash: format!("hist-chart-{i}"),
            chart_label: format!("Hist {i}"),
            played_at_ms: t0 + (i as i64) * (DAY_MS / 3),
            key_count: 4,
            rate: 1.0,
            mods: 0,
            accuracy: raw_acc,
            centered_accuracy: Some(centered_acc),
            ended_early: fail,
            head_mad: mad_ms,
            head_median: bias_ms,
            miss_count: misses,
            total_judgements: total_j,
            judged_fraction: if fail { 0.22 } else { 1.0 },
            profile: prof,
            game_difficulty_at_rate: Some(nps * 1.45),
            per_skill_acc: [None; 8],
            left_mad: Some(mad_ms + 1.0),
            right_mad: Some(mad_ms - 1.0),
            lane_mads: vec![(1, mad_ms, 80), (2, mad_ms, 80), (3, mad_ms, 80), (4, mad_ms, 80)],
            rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
            sections: Vec::new(),
        });
    }

    let play_time = t0 + 13 * DAY_MS;
    let model = build_skill_model(&history, 4, None, play_time);

    let st_chart = six_trillion_hard_chart();
    let st_profile = extract_chart_profile(&st_chart, Some(12.21));
    assert!(st_profile.sections.len() >= 9, "expected 10s sections");
    assert!(st_profile.difficulty_front_back_ratio > 1.2, "Six Trillion is back-loaded");

    // Strictly pre-play prediction (zero knowledge of Play 129!)
    let pred = predict_chart_full(&model, &st_profile, 1.0, 0, Some(12.21), model.target_acc, 0.0);

    // 1. Survival: predicted survivable (> 45% clear probability)
    assert!(pred.p_clear > 0.45, "expected survivable p_clear, got {:.2}", pred.p_clear);
    // 2. Raw & centred accuracy: centred clearly higher than raw due to early rushing bias
    assert!(
        pred.centered_predicted_acc > pred.predicted_acc + 3.0,
        "expected raw ({:.1}%) < centred ({:.1}%)",
        pred.predicted_acc,
        pred.centered_predicted_acc
    );
    assert!(
        (70.0..=89.0).contains(&pred.predicted_acc),
        "raw acc prediction out of realistic band: {:.1}%",
        pred.predicted_acc
    );
    assert!(
        (81.0..=95.0).contains(&pred.centered_predicted_acc),
        "centred acc prediction out of realistic band: {:.1}%",
        pred.centered_predicted_acc
    );
    // 3. Miss count: non-trivial misses predicted (actual was 19)
    assert!(
        pred.predicted_misses >= 4.0 && pred.misses_hi >= 15.0,
        "expected realistic miss forecast, got {:.1} ({:.1}-{:.1})",
        pred.predicted_misses,
        pred.misses_lo,
        pred.misses_hi
    );
    // 4. Timing dispersion (MAD): realistic ~22-36 ms (actual was 29.65 ms)
    assert!(
        (20.0..=38.0).contains(&pred.predicted_mad_ms),
        "MAD prediction out of realistic band: {:.1} ms",
        pred.predicted_mad_ms
    );
    // 5. Section-by-section deterioration: late dense sections predicted worse than opening 0-10s
    let opening = pred.section_predictions.first().unwrap();
    let climax = pred.section_predictions.last().unwrap();
    assert!(
        climax.predicted_raw_acc < opening.predicted_raw_acc - 6.0,
        "expected late-chart deterioration: opening {:.1}% vs climax {:.1}%",
        opening.predicted_raw_acc,
        climax.predicted_raw_acc
    );
    assert!(!pred.struggle_sections.is_empty());
    assert!(!pred.deterioration_hypotheses.is_empty());

    // Actual Six Trillion Years [Hard] outcome (Play 129 measured numbers)
    let actual_six_trillion = PlayObservation {
        play_id: 129,
        chart_hash: st_chart.hash.clone(),
        chart_label: "Six Trillion Years and Overnight Story [Hard]".into(),
        played_at_ms: play_time,
        key_count: 4,
        rate: 1.0,
        mods: 0,
        accuracy: 78.01,
        centered_accuracy: Some(87.73),
        ended_early: false,
        head_mad: 29.65,
        head_median: -31.0,
        miss_count: 19,
        total_judgements: 822,
        judged_fraction: 1.0,
        profile: st_profile,
        game_difficulty_at_rate: Some(12.21),
        per_skill_acc: [None; 8],
        left_mad: Some(28.2),
        right_mad: Some(28.2),
        lane_mads: vec![],
        rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
        sections: vec![
            SectionOutcome { start_ms: 0, end_ms: 10_000, n_hits: 28, n_miss: 0, accuracy: 95.5, mad_ms: 20.8, median_ms: -19.0, nps: 2.8 },
            SectionOutcome { start_ms: 10_000, end_ms: 20_000, n_hits: 86, n_miss: 2, accuracy: 75.3, mad_ms: 25.2, median_ms: -40.0, nps: 8.8 },
            SectionOutcome { start_ms: 20_000, end_ms: 30_000, n_hits: 62, n_miss: 0, accuracy: 89.0, mad_ms: 24.5, median_ms: -25.5, nps: 6.2 },
            SectionOutcome { start_ms: 30_000, end_ms: 40_000, n_hits: 99, n_miss: 0, accuracy: 82.6, mad_ms: 23.7, median_ms: -31.0, nps: 9.9 },
            SectionOutcome { start_ms: 40_000, end_ms: 50_000, n_hits: 82, n_miss: 1, accuracy: 81.4, mad_ms: 27.4, median_ms: -30.5, nps: 8.3 },
            SectionOutcome { start_ms: 50_000, end_ms: 60_000, n_hits: 89, n_miss: 3, accuracy: 73.4, mad_ms: 32.6, median_ms: -29.0, nps: 9.2 },
            SectionOutcome { start_ms: 60_000, end_ms: 70_000, n_hits: 92, n_miss: 6, accuracy: 68.7, mad_ms: 32.6, median_ms: -32.5, nps: 9.8 },
            SectionOutcome { start_ms: 70_000, end_ms: 80_000, n_hits: 101, n_miss: 2, accuracy: 74.4, mad_ms: 22.2, median_ms: -42.0, nps: 10.3 },
            SectionOutcome { start_ms: 80_000, end_ms: 90_000, n_hits: 99, n_miss: 0, accuracy: 85.5, mad_ms: 28.2, median_ms: -26.0, nps: 9.9 },
            SectionOutcome { start_ms: 90_000, end_ms: 100_000, n_hits: 60, n_miss: 5, accuracy: 65.8, mad_ms: 36.3, median_ms: -18.5, nps: 10.6 },
        ],
    };

    let comparison = investigate_discrepancy(
        &pred,
        &actual_six_trillion,
        &model,
        true,
        0.0,
        PredictionSource::Prospective,
    );
    assert_eq!(comparison.metrics.len(), 5, "all 5 metrics must be compared");
    // Predicted section trajectory must correlate positively with actual deterioration!
    assert!(
        comparison.section_correlation.is_some_and(|r| r > 0.55),
        "expected strong positive section deterioration correlation, got {:?}",
        comparison.section_correlation
    );
    assert_eq!(comparison.verdict, DiscrepancyVerdict::AsPredicted);
}

#[test]
fn dynamic_quaver_collections_cover_all_six_coaching_libraries_and_prioritise_unfamiliar() {
    let t0: i64 = 1_795_000_000_000;
    let mut history = Vec::new();
    for i in 0..25 {
        let nps = 5.0 + (i % 5) as f64 * 0.7;
        let prof = make_training_chart(nps, 100.0, if i % 3 == 0 { Some(3) } else { None });
        let acc = (96.0 - 14.0 * (nps / 6.0).ln()).clamp(70.0, 99.0);
        history.push(PlayObservation {
            play_id: i as i64 + 1,
            chart_hash: format!("h-{i}"),
            chart_label: format!("H {i}"),
            played_at_ms: t0 + i as i64 * (DAY_MS / 2),
            key_count: 4,
            rate: 1.0,
            mods: 0,
            accuracy: acc,
            centered_accuracy: Some(acc),
            ended_early: false,
            head_mad: 18.0 + nps,
            head_median: -5.0,
            miss_count: 3,
            total_judgements: prof.note_count,
            judged_fraction: 1.0,
            profile: prof,
            game_difficulty_at_rate: Some(nps * 1.5),
            per_skill_acc: [None; 8],
            left_mad: Some(23.0),
            right_mad: Some(18.0),
            lane_mads: vec![],
            rolling_clean_nps: [(5, 0.0), (15, 0.0), (30, 0.0), (60, 0.0), (120, 0.0), (240, 0.0)],
            sections: Vec::new(),
        });
    }
    let now = t0 + 15 * DAY_MS;
    let (model, audit) = build_skill_model_with_audit(&history, 4, Some(95.0), now);
    let prog = analyze_progression(&history, &audit, &model, now);
    assert!(!prog.headline.is_empty());

    let mut cands = Vec::new();
    for i in 0..24 {
        let nps = 4.2 + (i % 12) as f64 * 0.55;
        let prof = make_training_chart(nps, 110.0, if i % 2 == 0 { Some(3) } else { None });
        cands.push(CandidateChart {
            md5: format!("cand-{i}"),
            chart_id: None,
            map_id: Some(100 + i as i64),
            mapset_id: Some(500 + i as i64),
            title: format!("Unfamiliar Chart {i}"),
            artist: "Artist".into(),
            difficulty_name: "Hard".into(),
            creator: "Mapper".into(),
            background_path: None,
            profile: prof,
            difficulties_by_rate: vec![(1.0, nps * 1.5)],
            times_played: if i % 4 == 0 { 3 } else { 0 },
            last_played_ms: if i % 4 == 0 { Some(now - 5 * DAY_MS) } else { None },
            best_acc: if i % 4 == 0 { Some(95.5) } else { None },
            clean_clears_at_1x: if i % 4 == 0 { 2 } else { 0 },
            user_pref: 0,
        });
    }

    let plan = plan_all_playlists(&model, &cands, &[], &PlannerConfig { now_ms: now, ..Default::default() });
    // Progress Validation must ONLY select unfamiliar charts (times_played == 0)!
    let pv = plan.playlist(PlaylistSlot::ProgressValidation).expect("progress_validation slot");
    assert!(pv.items.iter().all(|item| item.is_unfamiliar));
    assert_eq!(plan.playlist(PlaylistSlot::WarmUp).unwrap().name, "RhythmSync — Comfort Zone");
    assert_eq!(plan.playlist(PlaylistSlot::PushLimits).unwrap().name, "RhythmSync — The Razor's Edge");
    assert_eq!(plan.playlist(PlaylistSlot::Breakthrough).unwrap().name, "RhythmSync — Breakthrough Candidates");
    assert_eq!(plan.playlist(PlaylistSlot::WeaknessTraining).unwrap().name, "RhythmSync — Targeted Training");
    assert_eq!(plan.playlist(PlaylistSlot::ProgressValidation).unwrap().name, "RhythmSync — Progress Validation");
}
