//! Synthetic golden replay fixtures with known recorded results.
use rhythm_core::analysis::{analyse, attach_context};
use rhythm_core::model::*;
use rhythm_core::patterns::classify;
use rhythm_core::quaver::*;

fn load(name: &str) -> (Chart, QuaverReplay) {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/quaver/");
    let c = parse_chart(&std::fs::read(format!("{d}{name}.qua")).unwrap()).unwrap();
    let r = parse_replay(&std::fs::read(format!("{d}{name}.qr")).unwrap()).unwrap();
    (c, r)
}

#[test]
fn passed_play_with_long_notes_reproduces_exactly() {
    let (c, r) = load("pass_ln");
    check_compat(&c, &r).unwrap();
    assert_eq!(r.version, "0.0.3");
    let rec = reconstruct(&c, &r);
    assert_eq!(rec.validation.status, ValidationStatus::Verified);
    assert_eq!(rec.counts.as_array(), [230, 331, 150, 16, 0, 0]);
    assert_eq!(rec.max_combo, 727);
    assert_eq!(rec.score, r.score as i64);
    assert!((rec.accuracy - r.accuracy as f64).abs() < 1e-3);
    assert!(rec.ended_early_at_ms.is_none());
    // One judged event per note head plus one per LN release.
    let lns = c.notes.iter().filter(|n| n.is_long()).count();
    assert_eq!(rec.events.len(), c.notes.len() + lns);
}

#[test]
fn timestamps_follow_the_documented_conventions() {
    let (c, r) = load("pass_ln");
    let rec = reconstruct(&c, &r);
    for e in rec.events.iter().filter(|e| e.judgement != Judgement::Miss) {
        let (Some(i), Some(hd), Some(err)) = (e.input_ms, e.game_hit_difference, e.hit_error_ms) else {
            continue; // held-too-long releases have no release input inside the window
        };
        assert_eq!(hd, e.target_ms - i, "game convention: target - input");
        assert!((err - (i - e.target_ms) as f64 / rec.rate).abs() < 1e-9, "ours: (input - target)/rate");
    }
}

#[test]
fn failed_play_is_cut_at_the_fail_point() {
    let (c, r) = load("failed");
    let rec = reconstruct(&c, &r);
    assert_eq!(rec.validation.reconstructed.total(), rec.validation.recorded.total());
    assert!(rec.ended_early_at_ms.is_some());
    assert!(rec.events.len() < c.notes.len());
    assert!(matches!(rec.validation.status, ValidationStatus::Verified | ValidationStatus::Approximate));
}

#[test]
fn window_edge_flips_are_flagged_not_hidden() {
    let (c, r) = load("edge_flip");
    let rec = reconstruct(&c, &r);
    assert_eq!(rec.validation.status, ValidationStatus::Approximate);
    assert!(rec.validation.notes.iter().any(|n| n.contains("differ")));
}

#[test]
fn noln_mod_is_applied_before_reconstruction() {
    let (c, r) = load("noln_failed");
    assert!(r.mods & (1 << 22) != 0);
    let rec = reconstruct(&c, &r);
    assert!(rec.played_notes.iter().all(|n| !n.is_long()));
    assert!(rec.events.iter().all(|e| e.kind != EventKind::Release));
    assert_eq!(rec.validation.status, ValidationStatus::Verified);
    assert_eq!(rec.score, r.score as i64);
    assert!((rec.accuracy - r.accuracy as f64).abs() < 1e-3);
}

#[test]
fn analysis_runs_on_real_play() {
    let (c, r) = load("pass_ln");
    let rec = reconstruct(&c, &r);
    let ctx = classify(&rec.played_notes, c.key_count, rec.rate);
    let a = analyse(&attach_context(&rec.events, &ctx), rec.rate, rec.windows_ms);
    assert_eq!(a.heads.n as u32 + 0, rec.events.iter().filter(|e| e.kind == EventKind::Head && e.judgement != Judgement::Miss).count() as u32);
    assert_eq!(a.lanes.len(), 4);
    assert!(a.ln_count > 0);
    assert!(a.heads.mad > 0.0 && a.heads.mad < 80.0);
}

#[test]
fn malformed_and_mismatched_inputs_are_rejected() {
    let (c, r) = load("pass_ln");
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/quaver/");
    let bytes = std::fs::read(format!("{d}pass_ln.qr")).unwrap();
    assert!(parse_replay(&bytes[..40]).is_err());
    assert!(parse_replay(&[]).is_err());
    let mut corrupt = bytes.clone();
    let n = corrupt.len();
    for b in &mut corrupt[n - 200..] {
        *b ^= 0x5a;
    }
    // Corrupt LZMA payload must fail or yield (and report) malformed frames, never panic.
    if let Ok(rr) = parse_replay(&corrupt) {
        let _ = reconstruct(&c, &rr);
    }
    let (other, _) = load("failed");
    assert!(check_compat(&other, &r).is_err());
}
