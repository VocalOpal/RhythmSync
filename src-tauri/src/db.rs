//! SQLite storage. Raw inputs (original files, recorded results, user-entered
//! data) are kept apart from derived results, which carry the analysis version
//! and can be recomputed at any time.

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
CREATE TABLE source_files (
    id            INTEGER PRIMARY KEY,
    sha256        TEXT NOT NULL UNIQUE,
    kind          TEXT NOT NULL,            -- 'quaver_replay' | 'quaver_chart'
    original_path TEXT NOT NULL,
    stored_name   TEXT NOT NULL,            -- file under <data>/originals/
    size          INTEGER NOT NULL,
    imported_at   INTEGER NOT NULL
);

CREATE TABLE charts (
    id               INTEGER PRIMARY KEY,
    game             TEXT NOT NULL,
    hash             TEXT NOT NULL,
    title            TEXT NOT NULL,
    artist           TEXT NOT NULL,
    creator          TEXT NOT NULL,
    difficulty_name  TEXT NOT NULL,
    key_count        INTEGER NOT NULL,
    note_count       INTEGER NOT NULL,
    ln_count         INTEGER NOT NULL,
    length_ms        INTEGER NOT NULL,
    dominant_bpm     REAL NOT NULL,
    avg_nps          REAL NOT NULL,
    peak_nps         REAL NOT NULL,
    map_id           INTEGER,
    mapset_id        INTEGER,
    local_offset_ms  INTEGER,                -- from the game's own DB when available
    online_offset_ms INTEGER,
    game_difficulty  REAL,                   -- game's own rating at 1.0x, when available
    source_file_id   INTEGER NOT NULL REFERENCES source_files(id),
    path             TEXT,
    background_path  TEXT,
    parser_version   TEXT NOT NULL,
    UNIQUE(game, hash)
);

CREATE TABLE plays (
    id                 INTEGER PRIMARY KEY,
    game               TEXT NOT NULL,
    source_file_id     INTEGER NOT NULL UNIQUE REFERENCES source_files(id),
    replay_hash        TEXT NOT NULL,
    chart_hash         TEXT NOT NULL,
    chart_id           INTEGER REFERENCES charts(id),
    player_name        TEXT NOT NULL,
    played_at          INTEGER NOT NULL,     -- unix ms
    mods               INTEGER NOT NULL,
    mod_names          TEXT NOT NULL,
    rate               REAL NOT NULL,
    recorded_json      TEXT NOT NULL,        -- the game's own result, verbatim
    status             TEXT NOT NULL,        -- verified|approximate|mismatch|unsupported|chart_missing|error
    status_detail      TEXT NOT NULL DEFAULT '',
    device_profile_id  INTEGER REFERENCES device_profiles(id) ON DELETE SET NULL,
    game_offset_ms     INTEGER,
    game_offset_source TEXT,                 -- 'snapshot' | 'assumed_current' | NULL
    tags               TEXT NOT NULL DEFAULT '',
    parser_version     TEXT NOT NULL,
    imported_at        INTEGER NOT NULL
);
CREATE INDEX plays_played_at ON plays(played_at);
CREATE INDEX plays_chart ON plays(chart_id);

-- Derived: recomputable from source files.
CREATE TABLE play_derived (
    play_id          INTEGER PRIMARY KEY REFERENCES plays(id) ON DELETE CASCADE,
    analysis_version TEXT NOT NULL,
    accuracy         REAL NOT NULL,
    head_median      REAL,
    head_mad         REAL,
    ended_early      INTEGER NOT NULL DEFAULT 0,
    validation_json  TEXT NOT NULL,
    events_json      TEXT NOT NULL,
    analysis_json    TEXT NOT NULL,
    computed_at      INTEGER NOT NULL
);

CREATE TABLE device_profiles (
    id               INTEGER PRIMARY KEY,
    name             TEXT NOT NULL,
    audio_output     TEXT NOT NULL DEFAULT '',
    audio_connection TEXT NOT NULL DEFAULT '',
    audio_settings   TEXT NOT NULL DEFAULT '',
    input_device     TEXT NOT NULL DEFAULT '',
    input_connection TEXT NOT NULL DEFAULT '',
    polling_hz       INTEGER,
    display          TEXT NOT NULL DEFAULT '',
    refresh_hz       INTEGER,
    key_layout       TEXT NOT NULL DEFAULT '',
    notes            TEXT NOT NULL DEFAULT '',
    created_at       INTEGER NOT NULL,
    activated_at     INTEGER
);

CREATE TABLE calibration_runs (
    id                INTEGER PRIMARY KEY,
    device_profile_id INTEGER REFERENCES device_profiles(id) ON DELETE SET NULL,
    kind              TEXT NOT NULL,
    created_at        INTEGER NOT NULL,
    params_json       TEXT NOT NULL,
    raw_json          TEXT NOT NULL,       -- stimuli + taps, verbatim
    result_json       TEXT NOT NULL,
    analysis_version  TEXT NOT NULL,
    note              TEXT NOT NULL DEFAULT ''
);

CREATE TABLE game_settings_snapshots (
    id          INTEGER PRIMARY KEY,
    game        TEXT NOT NULL,
    captured_at INTEGER NOT NULL,
    audio_offset_ms INTEGER,
    visual_offset_ms INTEGER,
    raw_json    TEXT NOT NULL
);

CREATE TABLE exercises (
    id               INTEGER PRIMARY KEY,
    created_at       INTEGER NOT NULL,
    weakness_key     TEXT NOT NULL,
    metric_key       TEXT NOT NULL,
    title            TEXT NOT NULL,
    purpose          TEXT NOT NULL,
    instructions_json TEXT NOT NULL,
    source_chart_id  INTEGER REFERENCES charts(id),
    practice_chart_id INTEGER REFERENCES charts(id),
    section_json     TEXT,
    rate             REAL NOT NULL,
    target_reps      INTEGER NOT NULL,
    rest_seconds     INTEGER NOT NULL,
    target_text      TEXT NOT NULL,
    baseline_json    TEXT NOT NULL,
    status           TEXT NOT NULL DEFAULT 'active',   -- active|completed|abandoned
    completed_at     INTEGER,
    notes            TEXT NOT NULL DEFAULT ''
);

CREATE TABLE exercise_attempts (
    id          INTEGER PRIMARY KEY,
    exercise_id INTEGER NOT NULL REFERENCES exercises(id) ON DELETE CASCADE,
    logged_at   INTEGER NOT NULL,
    play_id     INTEGER REFERENCES plays(id) ON DELETE SET NULL,
    clean       INTEGER NOT NULL,
    note        TEXT NOT NULL DEFAULT ''
);

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE chart_index (
    path  TEXT PRIMARY KEY,
    hash  TEXT NOT NULL,
    mtime INTEGER NOT NULL,
    size  INTEGER NOT NULL
);
CREATE INDEX chart_index_hash ON chart_index(hash);
"#,
    // v2: per-play gameplay settings context & detected input-polling quantization
    r#"
ALTER TABLE plays ADD COLUMN scroll_speed INTEGER;
ALTER TABLE plays ADD COLUMN skin TEXT;
ALTER TABLE plays ADD COLUMN fps_limit INTEGER;
ALTER TABLE plays ADD COLUMN volume_effect INTEGER;
ALTER TABLE plays ADD COLUMN bg_dim INTEGER;
ALTER TABLE plays ADD COLUMN frame_quant_ms REAL;
"#,
    // v3: separate practice-clip charts from normal plays, snapshot per-play map offsets, link clips to exercises
    r#"
ALTER TABLE charts ADD COLUMN is_practice INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plays ADD COLUMN chart_local_offset_ms INTEGER;
ALTER TABLE plays ADD COLUMN chart_online_offset_ms INTEGER;
CREATE TABLE exercise_clips (
    id          INTEGER PRIMARY KEY,
    exercise_id INTEGER NOT NULL REFERENCES exercises(id) ON DELETE CASCADE,
    chart_hash  TEXT NOT NULL,
    pack_path   TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
CREATE INDEX exercise_clips_ex ON exercise_clips(exercise_id);
CREATE INDEX exercise_clips_hash ON exercise_clips(chart_hash);
UPDATE charts SET is_practice = 1
 WHERE creator = 'RhythmSync' AND map_id IS NULL AND title LIKE '%[Drill %';
"#,
    r#"
ALTER TABLE plays ADD COLUMN visual_offset_ms INTEGER;
"#,
    // v5: performance indexes for replay dedupe, chart hash joins, and status/practice filtering
    r#"
CREATE INDEX IF NOT EXISTS plays_replay ON plays(replay_hash, played_at);
CREATE INDEX IF NOT EXISTS charts_hash ON charts(hash);
CREATE INDEX IF NOT EXISTS plays_status ON plays(status);
CREATE INDEX IF NOT EXISTS charts_is_practice ON charts(is_practice);
"#,
    // v6: installed chart catalog (played + unplayed), user chart preferences, managed Quaver playlists,
    // and closed-loop live prediction audit log.
    r#"
CREATE TABLE IF NOT EXISTS chart_catalog (
    md5               TEXT PRIMARY KEY,
    game              TEXT NOT NULL DEFAULT 'quaver',
    key_count         INTEGER NOT NULL,
    map_id            INTEGER,
    mapset_id         INTEGER,
    title             TEXT NOT NULL,
    artist            TEXT NOT NULL,
    difficulty_name   TEXT NOT NULL,
    creator           TEXT NOT NULL,
    qua_path          TEXT NOT NULL,
    background_path   TEXT,
    length_ms         INTEGER NOT NULL,
    bpm               REAL NOT NULL,
    difficulties_json TEXT NOT NULL DEFAULT '[]',
    profile_version   TEXT NOT NULL,
    profile_json      TEXT NOT NULL,
    file_mtime        INTEGER NOT NULL,
    indexed_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS chart_catalog_key ON chart_catalog(key_count);

CREATE TABLE IF NOT EXISTS chart_preferences (
    md5        TEXT PRIMARY KEY,
    pref       INTEGER NOT NULL, -- -1 = not for me, 0 = neutral, 1 = liked
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS managed_quaver_playlists (
    slot_key              TEXT PRIMARY KEY,
    quaver_playlist_id    INTEGER,
    name                  TEXT NOT NULL,
    description           TEXT NOT NULL,
    enabled               INTEGER NOT NULL DEFAULT 1,
    last_synced_at        INTEGER,
    last_synced_md5s_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS plan_predictions (
    id              INTEGER PRIMARY KEY,
    created_at      INTEGER NOT NULL,
    key_count       INTEGER NOT NULL,
    slot_key        TEXT NOT NULL,
    md5             TEXT NOT NULL,
    rate            REAL NOT NULL,
    predicted_acc   REAL NOT NULL,
    interval_lo     REAL NOT NULL,
    interval_hi     REAL NOT NULL,
    p_target        REAL NOT NULL,
    target_acc      REAL NOT NULL,
    matched_play_id INTEGER REFERENCES plays(id) ON DELETE SET NULL,
    actual_acc      REAL,
    error_pp        REAL,
    resolved_at     INTEGER
);
CREATE INDEX IF NOT EXISTS plan_predictions_open ON plan_predictions(md5, matched_play_id);
"#,
    // v7: full 5-metric immutable prospective predictions, proper scoring metrics, discrepancy reports,
    // and SQLite triggers preventing retroactive alteration of recorded predictions.
    r#"
ALTER TABLE plan_predictions ADD COLUMN model_version TEXT NOT NULL DEFAULT 'skill/1';
ALTER TABLE plan_predictions ADD COLUMN p_clear REAL;
ALTER TABLE plan_predictions ADD COLUMN centered_predicted_acc REAL;
ALTER TABLE plan_predictions ADD COLUMN centered_interval_lo REAL;
ALTER TABLE plan_predictions ADD COLUMN centered_interval_hi REAL;
ALTER TABLE plan_predictions ADD COLUMN predicted_misses REAL;
ALTER TABLE plan_predictions ADD COLUMN misses_lo REAL;
ALTER TABLE plan_predictions ADD COLUMN misses_hi REAL;
ALTER TABLE plan_predictions ADD COLUMN predicted_mad_ms REAL;
ALTER TABLE plan_predictions ADD COLUMN mad_lo REAL;
ALTER TABLE plan_predictions ADD COLUMN mad_hi REAL;
ALTER TABLE plan_predictions ADD COLUMN predicted_bias_ms REAL;
ALTER TABLE plan_predictions ADD COLUMN confidence_level TEXT;
ALTER TABLE plan_predictions ADD COLUMN archetype TEXT;
ALTER TABLE plan_predictions ADD COLUMN is_unfamiliar INTEGER;
ALTER TABLE plan_predictions ADD COLUMN prediction_json TEXT;
ALTER TABLE plan_predictions ADD COLUMN actual_survived INTEGER;
ALTER TABLE plan_predictions ADD COLUMN actual_centered_acc REAL;
ALTER TABLE plan_predictions ADD COLUMN actual_misses INTEGER;
ALTER TABLE plan_predictions ADD COLUMN actual_mad_ms REAL;
ALTER TABLE plan_predictions ADD COLUMN actual_bias_ms REAL;
ALTER TABLE plan_predictions ADD COLUMN winkler_acc REAL;
ALTER TABLE plan_predictions ADD COLUMN brier_clear REAL;
ALTER TABLE plan_predictions ADD COLUMN discrepancy_json TEXT;
CREATE INDEX IF NOT EXISTS plan_predictions_play ON plan_predictions(matched_play_id);

CREATE TRIGGER IF NOT EXISTS plan_predictions_immutable_pred
BEFORE UPDATE ON plan_predictions
WHEN NEW.created_at IS NOT OLD.created_at
  OR NEW.key_count IS NOT OLD.key_count
  OR NEW.slot_key IS NOT OLD.slot_key
  OR NEW.md5 IS NOT OLD.md5
  OR NEW.rate IS NOT OLD.rate
  OR NEW.predicted_acc IS NOT OLD.predicted_acc
  OR NEW.interval_lo IS NOT OLD.interval_lo
  OR NEW.interval_hi IS NOT OLD.interval_hi
  OR NEW.p_target IS NOT OLD.p_target
  OR NEW.target_acc IS NOT OLD.target_acc
  OR NEW.model_version IS NOT OLD.model_version
  OR NEW.p_clear IS NOT OLD.p_clear
  OR NEW.centered_predicted_acc IS NOT OLD.centered_predicted_acc
  OR NEW.centered_interval_lo IS NOT OLD.centered_interval_lo
  OR NEW.centered_interval_hi IS NOT OLD.centered_interval_hi
  OR NEW.predicted_misses IS NOT OLD.predicted_misses
  OR NEW.misses_lo IS NOT OLD.misses_lo
  OR NEW.misses_hi IS NOT OLD.misses_hi
  OR NEW.predicted_mad_ms IS NOT OLD.predicted_mad_ms
  OR NEW.mad_lo IS NOT OLD.mad_lo
  OR NEW.mad_hi IS NOT OLD.mad_hi
  OR NEW.predicted_bias_ms IS NOT OLD.predicted_bias_ms
  OR NEW.confidence_level IS NOT OLD.confidence_level
  OR NEW.archetype IS NOT OLD.archetype
  OR NEW.is_unfamiliar IS NOT OLD.is_unfamiliar
  OR NEW.prediction_json IS NOT OLD.prediction_json
BEGIN
    SELECT RAISE(ABORT, 'plan_predictions forecast fields are immutable once recorded');
END;

CREATE TRIGGER IF NOT EXISTS plan_predictions_immutable_resolution
BEFORE UPDATE ON plan_predictions
WHEN OLD.matched_play_id IS NOT NULL
  AND (NEW.matched_play_id IS NOT OLD.matched_play_id
       OR NEW.actual_acc IS NOT OLD.actual_acc
       OR NEW.actual_survived IS NOT OLD.actual_survived
       OR NEW.resolved_at IS NOT OLD.resolved_at)
BEGIN
    SELECT RAISE(ABORT, 'plan_predictions resolution is immutable once matched to a play');
END;
"#,
    // v8: missing hot-path indexes for exercise attempts, replay path/size dedupe, and case-insensitive catalog lookup.
    r#"
CREATE INDEX IF NOT EXISTS exercise_attempts_ex ON exercise_attempts(exercise_id, logged_at);
CREATE INDEX IF NOT EXISTS source_files_kind_path_size ON source_files(kind, original_path, size);
CREATE INDEX IF NOT EXISTS chart_catalog_md5_lower ON chart_catalog(LOWER(md5));
"#,
];

fn apply_common_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "busy_timeout", 5000)?;
    conn.pragma_update(None, "cache_size", -32000)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    let _ = conn.pragma_update(None, "mmap_size", 268_435_456i64);
    Ok(())
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    apply_common_pragmas(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Concurrent read-only SQLite connection for WAL-mode parallel reads that never wait
/// behind long background imports or recomputes.
pub fn open_readonly(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.pragma_update(None, "query_only", "ON")?;
    apply_common_pragmas(&conn)?;
    Ok(conn)
}

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v < 0 || (v as usize) > MIGRATIONS.len() {
        return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Database schema v{v} is newer than this version of RhythmSync supports (v{}). Please update RhythmSync.",
                MIGRATIONS.len()
            ),
        ))));
    }
    for (i, m) in MIGRATIONS.iter().enumerate().skip(v as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(m)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn schema_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap_or(0)
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrations_apply_and_are_idempotent() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        assert_eq!(schema_version(&c), MIGRATIONS.len() as i64);
        set_setting(&c, "a", "1").unwrap();
        set_setting(&c, "a", "2").unwrap();
        assert_eq!(get_setting(&c, "a").as_deref(), Some("2"));
    }

    #[test]
    fn migrate_rejects_newer_schema_version() {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "user_version", (MIGRATIONS.len() + 5) as i64).unwrap();
        let err = migrate(&c).unwrap_err();
        assert!(err.to_string().contains("newer than this version"));
    }
}
