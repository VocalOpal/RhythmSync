//! Validate the Quaver adapter against a real Quaver install.
//! Usage: cargo run -p rhythm-core --example validate_quaver -- "<Quaver dir>"

use rhythm_core::model::ValidationStatus;
use rhythm_core::quaver::{md5_hex, parse_chart, parse_replay, reconstruct};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, ext, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
                out.push(p);
            }
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("pass the Quaver directory"));
    let mut quas = Vec::new();
    walk(&root.join("Songs"), "qua", &mut quas);
    let mut by_md5: HashMap<String, PathBuf> = HashMap::new();
    for q in &quas {
        if let Ok(b) = std::fs::read(q) {
            by_md5.insert(md5_hex(&b), q.clone());
        }
    }
    let mut qrs = Vec::new();
    walk(&root.join("Data").join("r"), "qr", &mut qrs);
    walk(&root.join("Replays"), "qr", &mut qrs);
    let mut approx = 0;
    let (mut ok, mut mismatch, mut unsup, mut nochart, mut err) = (0, 0, 0, 0, 0);
    for path in &qrs {
        let name = path.strip_prefix(&root).unwrap_or(path).display().to_string();
        let replay = match std::fs::read(path).map_err(|e| e.to_string()).and_then(|b| parse_replay(&b).map_err(|e| e.to_string())) {
            Ok(r) => r,
            Err(e) => {
                err += 1;
                println!("ERR   {name}: {e}");
                continue;
            }
        };
        let Some(qp) = by_md5.get(&replay.map_md5) else {
            nochart += 1;
            println!("NOMAP {name} (v{} md5 {})", replay.version, replay.map_md5);
            continue;
        };
        let chart = match parse_chart(&std::fs::read(qp).unwrap()) {
            Ok(c) => c,
            Err(e) => {
                err += 1;
                println!("ERR   chart {}: {e}", qp.display());
                continue;
            }
        };
        let rec = reconstruct(&chart, &replay);
        let v = &rec.validation;
        let tag = match v.status {
            ValidationStatus::Verified => { ok += 1; "OK   " }
            ValidationStatus::Mismatch => { mismatch += 1; "DIFF " }
            ValidationStatus::Approximate => { approx += 1; "APPRX" }
            ValidationStatus::Unsupported => { unsup += 1; "UNSUP" }
        };
        let heads: Vec<f64> = rec.events.iter().filter(|e| e.kind == rhythm_core::model::EventKind::Head).filter_map(|e| e.hit_error_ms).collect();
        let med = if heads.is_empty() { f64::NAN } else { rhythm_core::stats::median(&heads) };
        println!(
            "{tag} {name} median_err={med:.1}ms v{} mods={} rate={} rec={:?} sim={:?} combo {}/{} acc {:.4}/{:.4} score {}/{} {}",
            replay.version, replay.mods, rec.rate, v.recorded.as_array(), v.reconstructed.as_array(),
            v.recorded_max_combo, v.reconstructed_max_combo, v.recorded_accuracy, v.reconstructed_accuracy,
            v.recorded_score, v.reconstructed_score, v.notes.join("; ")
        );
    }
    println!("\n{} replays: {ok} verified, {approx} approximate, {mismatch} mismatch, {unsup} unsupported, {nochart} chart missing, {err} errors", qrs.len());
}
