//! Tauri command surface. Every argument is typed (serde rejects malformed
//! input) and additionally range/length-checked here before touching storage.

use crate::db::{self, now_ms};
use crate::import::{self, ChartCache, ImportReport, Store};
use rhythm_core::analysis::{AnalysedEvent, SessionAnalysis};
use rhythm_core::calibration::{self, ChartTiming, OffsetChangeEvent, OffsetPlay, TapRun, TestKind};
use rhythm_core::model::{ANALYSIS_VERSION, PARSER_VERSION};
use rhythm_core::{growth, profile};
use rhythm_core::training::{self, DrillPlayInput, MetricPoint, PlayRecord};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{Emitter, Manager, State};

pub(super) static LAST_QR_FINGERPRINT: OnceLock<Mutex<Option<(usize, u128, u64)>>> = OnceLock::new();
pub(super) static PENDING_QUAVER_SETTINGS: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
pub(super) static PENDING_PLAYLIST_SYNC: OnceLock<Mutex<Option<Vec<crate::quaver_playlists::ManagedPlaylistSpec>>>> = OnceLock::new();
pub(super) static PENDING_WATCHER_RUNNING: AtomicBool = AtomicBool::new(false);

pub struct AppState {
    pub writer: Arc<Mutex<Store>>,
    pub reader: Arc<Mutex<Store>>,
}
pub(super) type R<T> = Result<T, String>;

/// SQL expression for the game the coach is looking at: the `active_game` setting, else the game
/// of the most recent play. Coaching never mixes games: hit windows, offsets and map pools differ.
macro_rules! active_game_sql {
    () => {
        "COALESCE((SELECT value FROM settings WHERE key = 'active_game'), (SELECT game FROM plays ORDER BY played_at DESC LIMIT 1), 'quaver')"
    };
}

pub(super) const GAMES: &[&str] = &["quaver", "osu_mania"];

pub(super) fn active_game(conn: &rusqlite::Connection) -> String {
    conn.query_row(concat!("SELECT ", active_game_sql!()), [], |r| r.get(0)).unwrap_or_else(|_| "quaver".to_string())
}

pub(super) fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

pub(super) fn check_len(name: &str, s: &str, max: usize) -> R<()> {
    if s.len() > max { Err(format!("{name} is too long (max {max} characters)")) } else { Ok(()) }
}

/// Let the webview load chart background images, and nothing else from disk.
pub(super) fn allow_backgrounds(app: &tauri::AppHandle, s: &Store) {
    for sql in [
        "SELECT DISTINCT background_path FROM charts WHERE background_path IS NOT NULL",
        "SELECT DISTINCT background_path FROM chart_catalog WHERE background_path IS NOT NULL",
    ] {
        if let Ok(mut st) = s.conn.prepare(sql) {
            let paths: Vec<String> = st.query_map([], |r| r.get(0)).map(|r| r.flatten().collect()).unwrap_or_default();
            for p in paths {
                let _ = app.asset_protocol_scope().allow_file(p);
            }
        }
    }
}

pub(super) fn quaver_dir(store: &Store) -> Option<PathBuf> {
    db::get_setting(&store.conn, "quaver_dir").map(PathBuf::from).filter(|p| p.is_dir()).or_else(import::detect_quaver_dir)
}

/// osu!mania's accuracy grades (F for a failed play).
pub(super) fn osu_grade(acc: f64, ended_early: bool) -> &'static str {
    match acc {
        _ if ended_early => "F",
        a if a >= 100.0 => "SS",
        a if a >= 95.0 => "S",
        a if a >= 90.0 => "A",
        a if a >= 80.0 => "B",
        a if a >= 70.0 => "C",
        _ => "D",
    }
}

/// Quaver's grade thresholds (F for a failed/quit play).
pub(super) fn grade(acc: f64, ended_early: bool) -> &'static str {
    if ended_early {
        return "F";
    }
    match acc {
        a if a >= 100.0 => "X",
        a if a >= 99.0 => "SS",
        a if a >= 95.0 => "S",
        a if a >= 90.0 => "A",
        a if a >= 80.0 => "B",
        a if a >= 70.0 => "C",
        _ => "D",
    }
}


#[path = "calibration.rs"]
pub mod calibration_cmd;
pub mod coach;
pub mod plays;
pub mod quaver;
pub mod settings;
#[path = "training.rs"]
pub mod training_cmd;

pub use calibration_cmd::*;
pub use coach::*;
pub use plays::*;
pub use quaver::*;
pub use settings::*;
pub use training_cmd::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_offset_suggestion_matches_quaver_sign_and_rate_scaling() {
        // Quaver: CurrentAudioOffset = Timing.Time + GlobalAudioOffset * rate - LocalOffset - OnlineOffset
        // If a player lands +10 ms LATE (hit_error = +10 ms) at rate 1.0x with cur_local = 0:
        // raising LocalOffset to +10 ms reduces CurrentAudioOffset by 10 ms, bringing hit_error to 0 ms.
        let (med, rel, sug) = compute_suggested_local_offset(0, &vec![(10.0, 1.0); 80], 0.0);
        assert!((med - 10.0).abs() < 1e-9);
        assert!((rel - 10.0).abs() < 1e-9);
        assert_eq!(sug, 10, "late hits must raise LocalOffset, not lower it");

        // Round-trip at 1.5x rate: +10 ms real late = +15 ms song time -> LocalOffset changes by +15 ms.
        let (_, _, sug_fast) = compute_suggested_local_offset(-5, &vec![(10.0, 1.5); 80], 0.0);
        assert_eq!(sug_fast, 10, "cur_local (-5) + 10 * 1.5 = +10");

        // Early hits (-12 ms relative to +2 ms global -> -14 ms rel at 1.0x) -> lower LocalOffset by 14 ms.
        let (_, _, sug_early) = compute_suggested_local_offset(20, &vec![(-12.0, 1.0); 80], 2.0);
        assert_eq!(sug_early, 6);
    }

    #[test]
    fn restore_backup_rejects_outside_path_and_preserves_live_db() {
        let dir = std::env::temp_dir().join(format!("rhythmsync-restore-test-{}", now_ms()));
        std::fs::create_dir_all(dir.join("backups")).unwrap();
        let live = dir.join("rhythmsync.db");
        let mut store = Store::new(db::open(&live).unwrap(), dir.clone());
        db::set_setting(&store.conn, "display_name", "KeepMe").unwrap();

        // Reject file outside backups/
        let outside = dir.join("evil.db");
        std::fs::write(&outside, b"not a db").unwrap();
        assert!(restore_backup_into(&mut store, &outside).is_err());
        assert_eq!(db::get_setting(&store.conn, "display_name").as_deref(), Some("KeepMe"));

        // Reject corrupt file inside backups/
        let bad = dir.join("backups").join("bad.db");
        std::fs::write(&bad, b"corrupt").unwrap();
        assert!(restore_backup_into(&mut store, &bad).is_err());
        assert_eq!(db::get_setting(&store.conn, "display_name").as_deref(), Some("KeepMe"));

        // Valid backup restores cleanly and creates a pre-restore safety copy.
        let valid = dir.join("backups").join("good.db");
        store.conn.execute("VACUUM INTO ?1", [valid.to_string_lossy()]).unwrap();
        db::set_setting(&store.conn, "display_name", "Modified").unwrap();
        restore_backup_into(&mut store, &valid).unwrap();
        assert_eq!(db::get_setting(&store.conn, "display_name").as_deref(), Some("KeepMe"));

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_quaver_settings_persist_in_sqlite_across_restarts() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let mut m = HashMap::new();
        m.insert("GlobalAudioOffset".into(), 41);
        m.insert("VisualOffset".into(), -10);
        save_pending_to_db(&conn, &m);

        let loaded = load_pending_from_db(&conn);
        assert_eq!(loaded.get("GlobalAudioOffset"), Some(&41));
        assert_eq!(loaded.get("VisualOffset"), Some(&-10));

        // Clearing removes the settings row cleanly.
        save_pending_to_db(&conn, &HashMap::new());
        assert!(load_pending_from_db(&conn).is_empty());
    }
}

