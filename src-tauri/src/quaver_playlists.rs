//! Safe, native Quaver playlist syncer.
//!
//! Two sync paths:
//! * **Direct SQLite** (Quaver closed): edits only `Playlist` rows owned by RhythmSync
//!   (`Creator = 'RhythmSync' AND OnlineMapPoolId = -1`) and their `PlaylistMap` rows, after taking a
//!   rolling backup of `quaver.db`.
//! * **Live `.qpl` metadata-only IPC** (Quaver running): builds a metadata-only `.qpl` (a ZIP holding just
//!   `metadata.json`, zero `.qp` maps) and hands it to the running Quaver, which matches existing local
//!   playlists by exact `(Name, Description, Creator)` and updates them in place.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

/// `Playlist.Creator` value that marks a playlist as managed by RhythmSync.
pub const RHYTHMSYNC_CREATOR: &str = "RhythmSync";

const BACKUP_PREFIX: &str = "quaver-playlists-";
const BACKUP_KEEP: usize = 5;
const BANNER_W: usize = 420;
const BANNER_H: usize = 90;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedPlaylistSpec {
    pub slot_key: String,
    pub name: String,
    pub description: String,
    pub md5s: Vec<String>,
    pub accent_rgb: [u8; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSyncResult {
    pub mode: String,
    pub synced: usize,
    pub removed: usize,
    pub skipped_missing_md5s: usize,
    pub backup_path: Option<String>,
    pub quaver_running: bool,
    pub playlist_ids: Vec<(String, i64)>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExistingQuaverPlaylist {
    pub id: i64,
    pub name: String,
    pub creator: String,
    pub description: String,
    pub map_count: usize,
    pub is_rhythmsync: bool,
}

// ---------------------------------------------------------------------------
// Safety helpers
// ---------------------------------------------------------------------------

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn db_err(ctx: &'static str) -> impl Fn(rusqlite::Error) -> String {
    move |e| format!("{ctx}: {e}")
}

/// Snapshots `<quaver_dir>/quaver.db` to `<backup_dir>/quaver-playlists-<unix_ms>.db` using SQLite's
/// online backup API (capturing committed WAL frames that raw file copies miss), validates the
/// snapshot with `PRAGMA quick_check`, and keeps only the newest [`BACKUP_KEEP`] backups.
pub fn backup_quaver_db(quaver_dir: &Path, backup_dir: &Path) -> Result<PathBuf, String> {
    let src = quaver_dir.join("quaver.db");
    if !src.is_file() {
        return Err(format!("quaver.db not found at {}", src.display()));
    }
    fs::create_dir_all(backup_dir)
        .map_err(|e| format!("Could not create backup folder {}: {e}", backup_dir.display()))?;
    let mut ms = now_ms();
    let dest = loop {
        let candidate = backup_dir.join(format!("{BACKUP_PREFIX}{ms}.db"));
        if !candidate.exists() {
            break candidate;
        }
        ms += 1;
    };
    let backup_res: Result<(), String> = (|| {
        let src_conn = Connection::open_with_flags(&src, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("Could not open quaver.db for backup: {e}"))?;
        src_conn
            .busy_timeout(Duration::from_millis(5000))
            .map_err(|e| format!("Could not set busy timeout on quaver.db: {e}"))?;
        let mut dst_conn = Connection::open(&dest)
            .map_err(|e| format!("Could not create backup database {}: {e}", dest.display()))?;
        {
            let backup = rusqlite::backup::Backup::new(&src_conn, &mut dst_conn)
                .map_err(|e| format!("Could not initialize SQLite backup: {e}"))?;
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                match backup.step(128) {
                    Ok(rusqlite::backup::StepResult::Done) => break,
                    Ok(rusqlite::backup::StepResult::More) => {}
                    Ok(rusqlite::backup::StepResult::Busy | rusqlite::backup::StepResult::Locked) => {
                        if std::time::Instant::now() >= deadline {
                            return Err("Timed out waiting for quaver.db lock during backup.".into());
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Ok(_) => {
                        if std::time::Instant::now() >= deadline {
                            return Err("Timed out during SQLite backup of quaver.db.".into());
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(e) => return Err(format!("SQLite backup of quaver.db failed: {e}")),
                }
            }
        }
        let check: String = dst_conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| format!("Could not validate quaver.db backup: {e}"))?;
        if check != "ok" {
            return Err(format!("quaver.db backup failed integrity check: {check}"));
        }
        Ok(())
    })();
    if let Err(err) = backup_res {
        let _ = fs::remove_file(&dest);
        return Err(err);
    }
    prune_backups(backup_dir, &dest);
    Ok(dest)
}

fn prune_backups(backup_dir: &Path, keep_path: &Path) {
    let Ok(read) = fs::read_dir(backup_dir) else { return };
    let mut backups: Vec<(u128, PathBuf)> = read
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let ms: u128 = name.strip_prefix(BACKUP_PREFIX)?.strip_suffix(".db")?.parse().ok()?;
            Some((ms, entry.path()))
        })
        .collect();
    backups.sort();
    if backups.len() > BACKUP_KEEP {
        let excess = backups.len() - BACKUP_KEEP;
        for (_, path) in &backups[..excess] {
            if path != keep_path {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// `true` if Quaver's IPC port is open or a `Quaver.exe` process is alive (Windows).
pub fn is_quaver_running() -> bool {
    if crate::practice::quaver_ipc_listening() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq Quaver.exe", "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(o) = out {
            let txt = String::from_utf8_lossy(&o.stdout);
            if txt.to_ascii_lowercase().contains("\"quaver.exe\"") {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Zero-dependency PNG banner (RFC 1950 stored zlib blocks)
// ---------------------------------------------------------------------------

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

/// zlib stream made only of uncompressed (stored) deflate blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65_535 * 5 + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let blocks = data.chunks(65_535).count();
        for (i, chunk) in data.chunks(65_535).enumerate() {
            out.push(u8::from(i + 1 == blocks)); // BFINAL, BTYPE = 00 (stored)
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32_ieee(&body).to_be_bytes());
}

/// Procedural 420×90 playlist banner: dark `#16141D` canvas, diagonal lavender/accent glow on the right
/// edge and a crisp 3px accent bar on the left edge. 8-bit indexed PNG with stored zlib blocks (~38 KB).
pub fn generate_playlist_banner_png(accent_rgb: [u8; 3]) -> Vec<u8> {
    const LEVELS: usize = 64;
    const BASE: [f32; 3] = [22.0, 20.0, 29.0]; // #16141D
    const LAVENDER: [f32; 3] = [167.0, 139.0, 250.0];
    const MAX_GLOW: f32 = 0.42;
    const BAR_W: usize = 3;
    let accent = accent_rgb.map(f32::from);
    let glow: [f32; 3] = std::array::from_fn(|i| LAVENDER[i] * 0.5 + accent[i] * 0.5);

    // Palette: [0, LEVELS) glow ramp, LEVELS = accent bar, LEVELS + 1 = faint bottom divider.
    let mut palette: Vec<u8> = Vec::with_capacity((LEVELS + 2) * 3);
    for level in 0..LEVELS {
        let s = level as f32 / (LEVELS - 1) as f32 * MAX_GLOW;
        for c in 0..3 {
            palette.push((BASE[c] + (glow[c] - BASE[c]) * s).round().clamp(0.0, 255.0) as u8);
        }
    }
    palette.extend_from_slice(&accent_rgb);
    palette.extend_from_slice(&[38, 35, 50]);

    let skew = 1.4f32;
    let span = BANNER_W as f32 + BANNER_H as f32 * skew;
    let mut raw = Vec::with_capacity(BANNER_H * (BANNER_W + 1));
    for y in 0..BANNER_H {
        raw.push(0); // PNG filter: None
        for x in 0..BANNER_W {
            let idx = if x < BAR_W {
                LEVELS
            } else if y == BANNER_H - 1 {
                LEVELS + 1
            } else {
                let d = (x as f32 + (BANNER_H - 1 - y) as f32 * skew) / span;
                let t = ((d - 0.5) / 0.5).clamp(0.0, 1.0);
                let t = t * t * (3.0 - 2.0 * t); // smoothstep
                (t * (LEVELS - 1) as f32).round() as usize
            };
            raw.push(idx as u8);
        }
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(BANNER_W as u32).to_be_bytes());
    ihdr.extend_from_slice(&(BANNER_H as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]); // 8-bit, indexed colour, deflate, no filter, no interlace

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"PLTE", &palette);
    png_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut png, b"IEND", &[]);
    png
}

fn banners_dir(quaver_dir: &Path) -> PathBuf {
    quaver_dir.join("Data").join("playlists")
}

fn write_banner(quaver_dir: &Path, playlist_id: i64, accent_rgb: [u8; 3]) -> Result<(), String> {
    let dir = banners_dir(quaver_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let path = dir.join(format!("{playlist_id}.png"));
    fs::write(&path, generate_playlist_banner_png(accent_rgb))
        .map_err(|e| format!("Could not write banner {}: {e}", path.display()))
}

fn remove_banner(quaver_dir: &Path, playlist_id: i64) {
    let _ = fs::remove_file(banners_dir(quaver_dir).join(format!("{playlist_id}.png")));
}

// ---------------------------------------------------------------------------
// SQLite helpers
// ---------------------------------------------------------------------------

fn open_db(db_path: &Path, read_only: bool) -> Result<Connection, String> {
    if !db_path.is_file() {
        return Err(format!("quaver.db not found at {}", db_path.display()));
    }
    let mode = if read_only { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE };
    let conn = Connection::open_with_flags(db_path, mode | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("Could not open {}: {e}", db_path.display()))?;
    conn.busy_timeout(Duration::from_millis(5000)).map_err(db_err("Could not set SQLite busy timeout"))?;
    Ok(conn)
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    matches!(
        conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 COLLATE NOCASE",
            [name],
            |_| Ok(()),
        )
        .optional(),
        Ok(Some(()))
    )
}

/// Creates `Playlist`/`PlaylistMap` exactly as Quaver's `sqlite-net` would, if they don't exist yet.
fn ensure_playlist_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS \"Playlist\"(\
            \"Id\" integer primary key autoincrement not null, \
            \"Name\" varchar, \
            \"Creator\" varchar, \
            \"Description\" varchar, \
            \"OnlineMapPoolId\" integer, \
            \"OnlineMapPoolCreatorId\" integer);\
         CREATE TABLE IF NOT EXISTS \"PlaylistMap\"(\
            \"Id\" integer primary key autoincrement not null, \
            \"PlaylistId\" integer, \
            \"Md5\" varchar);",
    )
}

/// `lowercase md5 -> md5 as stored in Quaver's Map table`. `None` when the `Map` table doesn't exist.
fn load_installed_md5s(conn: &Connection) -> rusqlite::Result<Option<HashMap<String, String>>> {
    if !table_exists(conn, "Map") {
        return Ok(None);
    }
    let mut stmt = conn.prepare("SELECT Md5Checksum FROM Map WHERE Md5Checksum IS NOT NULL")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut installed = HashMap::new();
    for row in rows {
        let md5 = row?;
        installed.insert(md5.trim().to_ascii_lowercase(), md5);
    }
    Ok(Some(installed))
}

/// Deduped (case-insensitive, order-preserving) md5s that are installed; returns `(kept, skipped)`.
fn filter_installed(md5s: &[String], installed: &HashMap<String, String>) -> (Vec<String>, usize) {
    let mut seen = HashSet::new();
    let (mut kept, mut skipped) = (Vec::new(), 0usize);
    for md5 in md5s {
        let key = md5.trim().to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        match installed.get(&key) {
            Some(stored) => kept.push(stored.clone()),
            None => skipped += 1,
        }
    }
    (kept, skipped)
}

/// The ONLY ownership test used before touching a `Playlist` row.
fn is_owned_playlist(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM Playlist WHERE Id = ?1 AND Creator = 'RhythmSync' AND OnlineMapPoolId = -1",
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn delete_owned_playlist(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    if !is_owned_playlist(conn, id)? {
        return Ok(false);
    }
    conn.execute("DELETE FROM PlaylistMap WHERE PlaylistId = ?1", [id])?;
    let deleted = conn.execute(
        "DELETE FROM Playlist WHERE Id = ?1 AND Creator = 'RhythmSync' AND OnlineMapPoolId = -1",
        [id],
    )?;
    Ok(deleted > 0)
}

struct TxOutcome {
    synced: Vec<(String, i64)>,
    removed_ids: Vec<i64>,
    dropped_slots: Vec<String>,
    skipped: usize,
    map_table_missing: bool,
}

fn sync_in_tx(
    tx: &Connection,
    specs: &[ManagedPlaylistSpec],
    owned_map: &HashMap<String, i64>,
) -> rusqlite::Result<TxOutcome> {
    ensure_playlist_schema(tx)?;
    let installed_opt = load_installed_md5s(tx)?;
    let map_table_missing = installed_opt.is_none();
    let installed = installed_opt.unwrap_or_default();

    let slot_set: HashSet<&str> = specs.iter().map(|s| s.slot_key.as_str()).collect();
    // Ids owned by slots that are still enabled must never be claimed by another slot's name fallback.
    let reserved: HashSet<i64> =
        owned_map.iter().filter(|(slot, _)| slot_set.contains(slot.as_str())).map(|(_, &id)| id).collect();

    let mut used: HashSet<i64> = HashSet::new();
    let mut synced = Vec::with_capacity(specs.len());
    let mut skipped = 0usize;

    for spec in specs {
        let mut found: Option<i64> = None;
        if let Some(&candidate) = owned_map.get(&spec.slot_key) {
            if !used.contains(&candidate) && is_owned_playlist(tx, candidate)? {
                found = Some(candidate);
            }
        }
        if found.is_none() {
            let mut stmt = tx.prepare(
                "SELECT Id FROM Playlist WHERE Creator = 'RhythmSync' AND OnlineMapPoolId = -1 AND Name = ?1 \
                 ORDER BY Id",
            )?;
            let ids = stmt.query_map([&spec.name], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
            found = ids.into_iter().find(|id| !used.contains(id) && !reserved.contains(id));
        }

        let playlist_id = match found {
            Some(id) => {
                tx.execute(
                    "UPDATE Playlist SET Name = ?2, Description = ?3 \
                     WHERE Id = ?1 AND Creator = 'RhythmSync' AND OnlineMapPoolId = -1",
                    params![id, spec.name, spec.description],
                )?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO Playlist(Name, Creator, Description, OnlineMapPoolId, OnlineMapPoolCreatorId) \
                     VALUES (?1, 'RhythmSync', ?2, -1, -1)",
                    params![spec.name, spec.description],
                )?;
                tx.last_insert_rowid()
            }
        };
        used.insert(playlist_id);

        // Replace ONLY this playlist's maps.
        tx.execute("DELETE FROM PlaylistMap WHERE PlaylistId = ?1", [playlist_id])?;
        let (kept, skip) = filter_installed(&spec.md5s, &installed);
        skipped += skip;
        {
            let mut ins = tx.prepare("INSERT INTO PlaylistMap(PlaylistId, Md5) VALUES (?1, ?2)")?;
            for md5 in &kept {
                ins.execute(params![playlist_id, md5])?;
            }
        }
        synced.push((spec.slot_key.clone(), playlist_id));
    }

    // Previously owned slots that are no longer requested (disabled by the user).
    let mut removed_ids = Vec::new();
    let mut dropped_slots = Vec::new();
    for (slot, &id) in owned_map {
        if slot_set.contains(slot.as_str()) {
            continue;
        }
        dropped_slots.push(slot.clone());
        if used.contains(&id) {
            continue;
        }
        if delete_owned_playlist(tx, id)? {
            removed_ids.push(id);
        }
    }

    Ok(TxOutcome { synced, removed_ids, dropped_slots, skipped, map_table_missing })
}

// ---------------------------------------------------------------------------
// Direct SQLite sync (Quaver closed)
// ---------------------------------------------------------------------------

/// Syncs managed playlists straight into `quaver.db`. Call only while Quaver is closed.
///
/// `owned_map` (`slot_key -> Playlist.Id`) is read to find previously created playlists and updated
/// in place once the transaction commits.
pub fn sync_playlists_sqlite(
    quaver_dir: &Path,
    data_dir: &Path,
    specs: &[ManagedPlaylistSpec],
    owned_map: &mut HashMap<String, i64>,
) -> Result<PlaylistSyncResult, String> {
    let mut slots = HashSet::new();
    for spec in specs {
        if !slots.insert(spec.slot_key.as_str()) {
            return Err(format!("Duplicate playlist slot_key: {}", spec.slot_key));
        }
    }

    let db_path = quaver_dir.join("quaver.db");
    let backup = backup_quaver_db(quaver_dir, &data_dir.join("quaver_db_backups"))?;

    let mut conn = open_db(&db_path, false)?;
    let outcome = {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err("Could not start SQLite transaction (is Quaver open?)"))?;
        let outcome = sync_in_tx(&tx, specs, owned_map).map_err(db_err("Playlist sync failed (rolled back)"))?;
        tx.commit().map_err(db_err("Could not commit playlist sync"))?;
        outcome
    };
    drop(conn);

    for slot in &outcome.dropped_slots {
        owned_map.remove(slot);
    }
    for (slot, id) in &outcome.synced {
        owned_map.insert(slot.clone(), *id);
    }

    let mut notes = Vec::new();
    if outcome.map_table_missing {
        notes.push("quaver.db has no Map table yet, so no charts could be added to playlists.".to_string());
    }
    if outcome.skipped > 0 {
        notes.push(format!("{} chart(s) are not installed in Quaver and were skipped.", outcome.skipped));
    }

    let accents: HashMap<&str, [u8; 3]> = specs.iter().map(|s| (s.slot_key.as_str(), s.accent_rgb)).collect();
    for (slot, id) in &outcome.synced {
        let accent = accents.get(slot.as_str()).copied().unwrap_or([167, 139, 250]);
        if let Err(e) = write_banner(quaver_dir, *id, accent) {
            notes.push(e);
        }
    }
    for id in &outcome.removed_ids {
        remove_banner(quaver_dir, *id);
    }

    Ok(PlaylistSyncResult {
        mode: "sqlite".into(),
        synced: outcome.synced.len(),
        removed: outcome.removed_ids.len(),
        skipped_missing_md5s: outcome.skipped,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        quaver_running: is_quaver_running(),
        playlist_ids: outcome.synced,
        notes,
    })
}

// ---------------------------------------------------------------------------
// Live `.qpl` metadata-only IPC sync (Quaver running)
// ---------------------------------------------------------------------------

/// Builds a metadata-only `.qpl` (ZIP with just `metadata.json`, zero `.qp` entries) at `out_path`.
pub fn build_metadata_qpl(spec: &ManagedPlaylistSpec, out_path: &Path) -> Result<PathBuf, String> {
    let metadata = serde_json::json!({
        "Name": spec.name,
        "Creator": RHYTHMSYNC_CREATOR,
        "Description": spec.description,
        "OnlineMapPoolId": -1,
        "OnlineMapPoolCreatorId": -1,
        "Maps": spec.md5s,
    });
    let json = serde_json::to_vec_pretty(&metadata).map_err(|e| format!("Could not serialise playlist metadata: {e}"))?;
    let zip = crate::practice::write_stored_zip(&[("metadata.json", json.as_slice())])?;
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    }
    fs::write(out_path, zip).map_err(|e| format!("Could not write {}: {e}", out_path.display()))?;
    Ok(out_path.to_path_buf())
}

fn safe_file_stem(slot_key: &str) -> String {
    let stem: String = slot_key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if stem.is_empty() { "playlist".into() } else { stem }
}

/// Pushes each playlist's metadata to the *running* Quaver as a `.qpl` over its IPC channel. Quaver updates
/// the matching `(Name, Description, Creator)` playlist in place and reloads it live. Disabled playlists
/// cannot be removed this way; use [`remove_all_managed_playlists_sqlite`] with Quaver closed.
pub fn sync_playlists_live_ipc(
    quaver_dir: &Path,
    data_dir: &Path,
    specs: &[ManagedPlaylistSpec],
) -> Result<PlaylistSyncResult, String> {
    if !crate::practice::quaver_ipc_listening() {
        return Err("Quaver is not running (IPC port closed); use the direct database sync instead.".into());
    }

    let installed = {
        let conn = open_db(&quaver_dir.join("quaver.db"), true)?;
        load_installed_md5s(&conn).map_err(db_err("Could not read Quaver's Map table"))?
    };
    let mut notes = Vec::new();
    let installed = match installed {
        Some(map) => map,
        None => {
            notes.push("quaver.db has no Map table yet, so no charts could be added to playlists.".to_string());
            HashMap::new()
        }
    };

    let sync_dir = data_dir.join("playlist_sync");
    let mut used_stems = HashSet::new();
    let (mut synced, mut skipped, mut failures) = (0usize, 0usize, 0usize);
    let mut first_err: Option<String> = None;

    for (i, spec) in specs.iter().enumerate() {
        let (kept, skip) = filter_installed(&spec.md5s, &installed);
        skipped += skip;
        let filtered = ManagedPlaylistSpec { md5s: kept, ..spec.clone() };

        let mut stem = safe_file_stem(&spec.slot_key);
        if !used_stems.insert(stem.clone()) {
            stem = format!("{stem}_{i}");
            used_stems.insert(stem.clone());
        }
        let path = sync_dir.join(format!("{stem}.qpl"));

        let sent = build_metadata_qpl(&filtered, &path)
            .and_then(|p| crate::practice::launch_quaver(quaver_dir, Some(&p.to_string_lossy())));
        match sent {
            Ok(_) => synced += 1,
            Err(e) => {
                failures += 1;
                notes.push(format!("Could not send '{}' to Quaver: {e}", spec.name));
                first_err.get_or_insert(e);
            }
        }
        if i + 1 < specs.len() {
            std::thread::sleep(Duration::from_millis(350));
        }
    }

    if synced == 0 && failures > 0 {
        return Err(first_err.unwrap_or_else(|| "Could not send playlists to Quaver".into()));
    }
    if skipped > 0 {
        notes.push(format!("{skipped} chart(s) are not installed in Quaver and were skipped."));
    }
    notes.push("Disabled playlists are not removed while Quaver is running.".to_string());

    Ok(PlaylistSyncResult {
        mode: "live-ipc".into(),
        synced,
        removed: 0,
        skipped_missing_md5s: skipped,
        backup_path: None,
        quaver_running: true,
        playlist_ids: Vec::new(),
        notes,
    })
}

// ---------------------------------------------------------------------------
// Inspection and full cleanup
// ---------------------------------------------------------------------------

/// Read-only listing of every playlist in `quaver.db`.
pub fn list_quaver_playlists(quaver_dir: &Path) -> Result<Vec<ExistingQuaverPlaylist>, String> {
    let conn = open_db(&quaver_dir.join("quaver.db"), true)?;
    if !table_exists(&conn, "Playlist") {
        return Ok(Vec::new());
    }
    let count_sql = if table_exists(&conn, "PlaylistMap") {
        "(SELECT COUNT(*) FROM PlaylistMap m WHERE m.PlaylistId = p.Id)"
    } else {
        "0"
    };
    let sql = format!(
        "SELECT p.Id, p.Name, p.Creator, p.Description, p.OnlineMapPoolId, {count_sql} \
         FROM Playlist p ORDER BY p.Id"
    );
    let mut stmt = conn.prepare(&sql).map_err(db_err("Could not read playlists"))?;
    let rows = stmt
        .query_map([], |r| {
            let creator = r.get::<_, Option<String>>(2)?.unwrap_or_default();
            let pool = r.get::<_, Option<i64>>(4)?;
            Ok(ExistingQuaverPlaylist {
                id: r.get(0)?,
                name: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                is_rhythmsync: creator == RHYTHMSYNC_CREATOR && pool == Some(-1),
                creator,
                description: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                map_count: r.get::<_, i64>(5)?.max(0) as usize,
            })
        })
        .map_err(db_err("Could not read playlists"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(db_err("Could not read playlists"))
}

/// Deletes every RhythmSync-owned playlist from `quaver.db`. Refuses while Quaver is running.
pub fn remove_all_managed_playlists_sqlite(quaver_dir: &Path, data_dir: &Path) -> Result<PlaylistSyncResult, String> {
    if is_quaver_running() {
        return Err("Quaver is running. Close Quaver before removing RhythmSync playlists so its database \
                    isn't modified underneath it."
            .into());
    }
    remove_all_managed_playlists_sqlite_unchecked(quaver_dir, data_dir)
}

/// Core of [`remove_all_managed_playlists_sqlite`] without the "Quaver is running" guard (used by tests).
/// Only `Creator = 'RhythmSync' AND OnlineMapPoolId = -1` playlists are removed.
pub fn remove_all_managed_playlists_sqlite_unchecked(
    quaver_dir: &Path,
    data_dir: &Path,
) -> Result<PlaylistSyncResult, String> {
    let db_path = quaver_dir.join("quaver.db");
    let backup = backup_quaver_db(quaver_dir, &data_dir.join("quaver_db_backups"))?;

    let mut conn = open_db(&db_path, false)?;
    let removed_ids: Vec<i64> = if table_exists(&conn, "Playlist") {
        let has_maps = table_exists(&conn, "PlaylistMap");
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err("Could not start SQLite transaction (is Quaver open?)"))?;
        let ids = {
            let mut stmt = tx
                .prepare("SELECT Id FROM Playlist WHERE Creator = 'RhythmSync' AND OnlineMapPoolId = -1")
                .map_err(db_err("Could not list managed playlists"))?;
            stmt.query_map([], |r| r.get::<_, i64>(0))
                .map_err(db_err("Could not list managed playlists"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db_err("Could not list managed playlists"))?
        };
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            let deleted = if has_maps {
                delete_owned_playlist(&tx, id)
            } else {
                tx.execute(
                    "DELETE FROM Playlist WHERE Id = ?1 AND Creator = 'RhythmSync' AND OnlineMapPoolId = -1",
                    [id],
                )
                .map(|n| n > 0)
            }
            .map_err(db_err("Could not delete managed playlist (rolled back)"))?;
            if deleted {
                removed.push(id);
            }
        }
        tx.commit().map_err(db_err("Could not commit playlist removal"))?;
        removed
    } else {
        Vec::new()
    };
    drop(conn);

    for id in &removed_ids {
        remove_banner(quaver_dir, *id);
    }

    Ok(PlaylistSyncResult {
        mode: "sqlite-remove".into(),
        synced: 0,
        removed: removed_ids.len(),
        skipped_missing_md5s: 0,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        quaver_running: false,
        playlist_ids: Vec::new(),
        notes: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!("rhythmsync-qpl-{tag}-{}-{}", std::process::id(), now_ms()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const USER_MD5S: [&str; 2] = ["md5-a", "md5-b"];

    /// Builds `<dir>/quaver.db` with 4 installed maps, a user playlist and an online map pool that
    /// (maliciously) is also named "RhythmSync". Returns `(user_id, online_id)`.
    fn make_quaver_db(dir: &Path, with_playlist_tables: bool) -> (i64, i64) {
        let conn = Connection::open(dir.join("quaver.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE Map(Id INTEGER PRIMARY KEY AUTOINCREMENT, Md5Checksum TEXT UNIQUE, Title TEXT);\
             INSERT INTO Map(Md5Checksum, Title) VALUES ('md5-a','A'),('md5-b','B'),('md5-c','C'),('md5-d','D');",
        )
        .unwrap();
        if !with_playlist_tables {
            return (0, 0);
        }
        conn.execute_batch(
            "CREATE TABLE Playlist(Id INTEGER PRIMARY KEY AUTOINCREMENT, Name TEXT, Creator TEXT, \
                Description TEXT, OnlineMapPoolId INTEGER, OnlineMapPoolCreatorId INTEGER);\
             CREATE TABLE PlaylistMap(Id INTEGER PRIMARY KEY AUTOINCREMENT, PlaylistId INTEGER, Md5 TEXT);\
             INSERT INTO Playlist(Name, Creator, Description, OnlineMapPoolId, OnlineMapPoolCreatorId) \
                VALUES ('My Mix','Player','mine',-1,-1);\
             INSERT INTO Playlist(Name, Creator, Description, OnlineMapPoolId, OnlineMapPoolCreatorId) \
                VALUES ('Online Pool','RhythmSync','pool',999,5);",
        )
        .unwrap();
        let user_id: i64 = conn.query_row("SELECT Id FROM Playlist WHERE Name = 'My Mix'", [], |r| r.get(0)).unwrap();
        let online_id: i64 =
            conn.query_row("SELECT Id FROM Playlist WHERE Name = 'Online Pool'", [], |r| r.get(0)).unwrap();
        for md5 in USER_MD5S {
            conn.execute("INSERT INTO PlaylistMap(PlaylistId, Md5) VALUES (?1, ?2)", params![user_id, md5]).unwrap();
        }
        conn.execute("INSERT INTO PlaylistMap(PlaylistId, Md5) VALUES (?1, 'md5-c')", [online_id]).unwrap();
        (user_id, online_id)
    }

    fn spec(slot: &str, name: &str, desc: &str, md5s: &[&str]) -> ManagedPlaylistSpec {
        ManagedPlaylistSpec {
            slot_key: slot.into(),
            name: name.into(),
            description: desc.into(),
            md5s: md5s.iter().map(|s| s.to_string()).collect(),
            accent_rgb: [250, 120, 90],
        }
    }

    fn playlists(dir: &Path) -> Vec<(i64, String, String, i64)> {
        let conn = Connection::open(dir.join("quaver.db")).unwrap();
        let mut stmt =
            conn.prepare("SELECT Id, Name, Creator, OnlineMapPoolId FROM Playlist ORDER BY Id").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn maps_of(dir: &Path, playlist_id: i64) -> Vec<String> {
        let conn = Connection::open(dir.join("quaver.db")).unwrap();
        let mut stmt = conn.prepare("SELECT Md5 FROM PlaylistMap WHERE PlaylistId = ?1 ORDER BY Id").unwrap();
        stmt.query_map([playlist_id], |r| r.get::<_, String>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    }

    fn banner_path(dir: &Path, id: i64) -> PathBuf {
        dir.join("Data").join("playlists").join(format!("{id}.png"))
    }

    fn assert_user_and_online_untouched(dir: &Path, user_id: i64, online_id: i64) {
        let rows = playlists(dir);
        assert!(rows.contains(&(user_id, "My Mix".into(), "Player".into(), -1)));
        assert!(rows.contains(&(online_id, "Online Pool".into(), "RhythmSync".into(), 999)));
        assert_eq!(maps_of(dir, user_id), USER_MD5S);
        assert_eq!(maps_of(dir, online_id), ["md5-c"]);
    }

    /// Minimal PNG reader: verifies signature, every chunk CRC, the zlib/Adler wrapper and the stored
    /// blocks, and returns `(width, height, raw scanline bytes)`.
    fn decode_png_raw(png: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (mut pos, mut idat, mut dims, mut saw_iend) = (8usize, Vec::new(), (0u32, 0u32), false);
        while pos < png.len() {
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = &png[pos + 4..pos + 8];
            let data = &png[pos + 8..pos + 8 + len];
            let crc = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
            assert_eq!(crc, crc32_ieee(&png[pos + 4..pos + 8 + len]), "bad CRC in {kind:?}");
            match kind {
                b"IHDR" => {
                    dims = (
                        u32::from_be_bytes(data[0..4].try_into().unwrap()),
                        u32::from_be_bytes(data[4..8].try_into().unwrap()),
                    )
                }
                b"IDAT" => idat.extend_from_slice(data),
                b"IEND" => saw_iend = true,
                _ => {}
            }
            pos += 12 + len;
        }
        assert!(saw_iend && pos == png.len());
        assert_eq!(&idat[..2], &[0x78, 0x01]);
        let (mut raw, mut p) = (Vec::new(), 2usize);
        loop {
            let header = idat[p];
            let len = u16::from_le_bytes([idat[p + 1], idat[p + 2]]);
            let nlen = u16::from_le_bytes([idat[p + 3], idat[p + 4]]);
            assert_eq!(nlen, !len);
            raw.extend_from_slice(&idat[p + 5..p + 5 + len as usize]);
            p += 5 + len as usize;
            if header & 1 == 1 {
                break;
            }
        }
        assert_eq!(u32::from_be_bytes(idat[p..p + 4].try_into().unwrap()), adler32(&raw));
        assert_eq!(p + 4, idat.len());
        (dims.0, dims.1, raw)
    }

    #[test]
    fn banner_png_is_well_formed() {
        let png = generate_playlist_banner_png([250, 120, 90]);
        let (w, h, raw) = decode_png_raw(&png);
        assert_eq!((w, h), (420, 90));
        assert_eq!(raw.len(), 90 * (420 + 1));
        assert!(png.len() < 64 * 1024);
    }

    #[test]
    fn sync_creates_updates_and_never_touches_foreign_playlists() {
        let tmp = TempDir::new("sync");
        let (q, d) = (tmp.path().join("quaver"), tmp.path().join("data"));
        fs::create_dir_all(&q).unwrap();
        let (user_id, online_id) = make_quaver_db(&q, true);

        // --- Test 1: first sync ---
        let specs = vec![
            spec("push", "RhythmSync — Push Your Limits", "frontier", &["md5-a", "md5-b", "md5-missing", "MD5-A"]),
            spec("warm", "RhythmSync — Warm Up", "easy", &["md5-c", "md5-d"]),
        ];
        let mut owned = HashMap::new();
        let res = sync_playlists_sqlite(&q, &d, &specs, &mut owned).unwrap();
        assert_eq!((res.mode.as_str(), res.synced, res.removed, res.skipped_missing_md5s), ("sqlite", 2, 0, 1));
        let backup = PathBuf::from(res.backup_path.clone().unwrap());
        assert!(backup.is_file());
        assert!(backup.file_name().unwrap().to_string_lossy().starts_with("quaver-playlists-"));

        let push_id = owned["push"];
        let warm_id = owned["warm"];
        assert_ne!(push_id, warm_id);
        assert_eq!(maps_of(&q, push_id), ["md5-a", "md5-b"]);
        assert_eq!(maps_of(&q, warm_id), ["md5-c", "md5-d"]);
        assert_eq!(playlists(&q).len(), 4);
        assert_user_and_online_untouched(&q, user_id, online_id);
        let png = fs::read(banner_path(&q, push_id)).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(banner_path(&q, warm_id).is_file());

        let listed = list_quaver_playlists(&q).unwrap();
        assert_eq!(listed.len(), 4);
        let managed: Vec<_> = listed.iter().filter(|p| p.is_rhythmsync).map(|p| p.id).collect();
        assert_eq!(managed, vec![push_id, warm_id]);
        assert_eq!(listed.iter().find(|p| p.id == push_id).unwrap().map_count, 2);
        assert!(!listed.iter().find(|p| p.id == online_id).unwrap().is_rhythmsync);

        // --- Test 2: update in place, reorder maps, rename, disable "warm" ---
        let specs2 = vec![spec("push", "RhythmSync — Push Higher", "frontier+", &["md5-d", "md5-c"])];
        let res2 = sync_playlists_sqlite(&q, &d, &specs2, &mut owned).unwrap();
        assert_eq!((res2.synced, res2.removed, res2.skipped_missing_md5s), (1, 1, 0));
        assert_eq!(owned.len(), 1);
        assert_eq!(owned["push"], push_id);
        let rows = playlists(&q);
        assert_eq!(rows.len(), 3, "no duplicate Playlist rows");
        assert!(rows.contains(&(push_id, "RhythmSync — Push Higher".into(), "RhythmSync".into(), -1)));
        assert!(!rows.iter().any(|r| r.0 == warm_id));
        assert_eq!(maps_of(&q, push_id), ["md5-d", "md5-c"]);
        assert!(maps_of(&q, warm_id).is_empty());
        assert!(!banner_path(&q, warm_id).exists());
        assert!(banner_path(&q, push_id).is_file());
        assert_user_and_online_untouched(&q, user_id, online_id);

        // Lost mapping: falls back to the exact name instead of duplicating.
        let mut lost = HashMap::new();
        sync_playlists_sqlite(&q, &d, &specs2, &mut lost).unwrap();
        assert_eq!(playlists(&q).len(), 3);
        assert_eq!(lost["push"], push_id);

        // A stale mapping pointing at a user/online playlist is never trusted or modified.
        let mut hostile = HashMap::from([("push".to_string(), user_id), ("gone".to_string(), online_id)]);
        sync_playlists_sqlite(&q, &d, &specs2, &mut hostile).unwrap();
        assert_eq!(hostile["push"], push_id);
        assert!(!hostile.contains_key("gone"));
        assert_eq!(playlists(&q).len(), 3);
        assert_user_and_online_untouched(&q, user_id, online_id);

        // Backups are capped at 5.
        let count = fs::read_dir(d.join("quaver_db_backups")).unwrap().count();
        assert!(count <= BACKUP_KEEP, "{count} backups kept");
    }

    #[test]
    fn sync_creates_missing_playlist_tables() {
        let tmp = TempDir::new("fresh");
        let (q, d) = (tmp.path().join("quaver"), tmp.path().join("data"));
        fs::create_dir_all(&q).unwrap();
        make_quaver_db(&q, false);
        let mut owned = HashMap::new();
        let res = sync_playlists_sqlite(&q, &d, &[spec("push", "P", "d", &["md5-a", "nope"])], &mut owned).unwrap();
        assert_eq!((res.synced, res.skipped_missing_md5s), (1, 1));
        assert_eq!(maps_of(&q, owned["push"]), ["md5-a"]);
    }

    #[test]
    fn remove_all_only_deletes_local_rhythmsync_playlists() {
        let tmp = TempDir::new("remove");
        let (q, d) = (tmp.path().join("quaver"), tmp.path().join("data"));
        fs::create_dir_all(&q).unwrap();
        let (user_id, online_id) = make_quaver_db(&q, true);
        let specs = vec![spec("push", "P1", "d1", &["md5-a"]), spec("warm", "P2", "d2", &["md5-b"])];
        let mut owned = HashMap::new();
        sync_playlists_sqlite(&q, &d, &specs, &mut owned).unwrap();
        let ids: Vec<i64> = owned.values().copied().collect();

        let res = remove_all_managed_playlists_sqlite_unchecked(&q, &d).unwrap();
        assert_eq!(res.removed, 2);
        assert!(PathBuf::from(res.backup_path.unwrap()).is_file());
        assert_eq!(playlists(&q).len(), 2);
        assert_user_and_online_untouched(&q, user_id, online_id);
        for id in ids {
            assert!(maps_of(&q, id).is_empty());
            assert!(!banner_path(&q, id).exists());
        }
    }

    #[test]
    fn metadata_qpl_contains_only_metadata_json() {
        let tmp = TempDir::new("qpl");
        let s = spec("push", "RhythmSync — Push Your Limits", "Managed by RhythmSync", &["md5-a", "md5-b"]);
        let path = build_metadata_qpl(&s, &tmp.path().join("playlist_sync").join("push.qpl")).unwrap();
        let bytes = fs::read(&path).unwrap();

        // Walk local file headers.
        let (mut entries, mut pos) = (Vec::new(), 0usize);
        while pos + 30 <= bytes.len() && bytes[pos..pos + 4] == [0x50, 0x4B, 0x03, 0x04] {
            let size = u32::from_le_bytes(bytes[pos + 22..pos + 26].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes(bytes[pos + 26..pos + 28].try_into().unwrap()) as usize;
            let extra_len = u16::from_le_bytes(bytes[pos + 28..pos + 30].try_into().unwrap()) as usize;
            let name = String::from_utf8(bytes[pos + 30..pos + 30 + name_len].to_vec()).unwrap();
            let start = pos + 30 + name_len + extra_len;
            entries.push((name, bytes[start..start + size].to_vec()));
            pos = start + size;
        }
        assert_eq!(entries.len(), 1);
        assert!(entries.iter().all(|(name, _)| !name.ends_with(".qp")));
        let eocd = &bytes[bytes.len() - 22..];
        assert_eq!(&eocd[..4], &[0x50, 0x4B, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([eocd[10], eocd[11]]), 1);

        assert_eq!(entries[0].0, "metadata.json");
        let json: serde_json::Value = serde_json::from_slice(&entries[0].1).unwrap();
        let obj = json.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["Creator", "Description", "Maps", "Name", "OnlineMapPoolCreatorId", "OnlineMapPoolId"]);
        assert_eq!(json["Name"], "RhythmSync — Push Your Limits");
        assert_eq!(json["Creator"], "RhythmSync");
        assert_eq!(json["Description"], "Managed by RhythmSync");
        assert_eq!(json["OnlineMapPoolId"], -1);
        assert_eq!(json["OnlineMapPoolCreatorId"], -1);
        assert_eq!(json["Maps"], serde_json::json!(["md5-a", "md5-b"]));
    }

    #[test]
    fn backup_quaver_db_preserves_wal_committed_scores() {
        let tmp = TempDir::new("wal_backup");
        let (q, bdir) = (tmp.path().join("quaver"), tmp.path().join("backups"));
        fs::create_dir_all(&q).unwrap();
        let db_path = q.join("quaver.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute_batch("CREATE TABLE Score (Id INTEGER PRIMARY KEY, MapMd5 TEXT NOT NULL, Accuracy REAL NOT NULL);").unwrap();
        // Force a checkpoint so the table exists in the main file, then insert a score that lives ONLY in -wal.
        let _: (i64, i64, i64) = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        conn.execute("INSERT INTO Score(Id, MapMd5, Accuracy) VALUES (1, 'md5-wal-score', 98.75)", []).unwrap();

        let backup_path = backup_quaver_db(&q, &bdir).unwrap();
        let bconn = Connection::open_with_flags(&backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let cnt: i64 = bconn.query_row("SELECT COUNT(*) FROM Score WHERE MapMd5='md5-wal-score'", [], |r| r.get(0)).unwrap();
        assert_eq!(cnt, 1, "SQLite online backup must preserve committed WAL-only Score rows");
    }
}
