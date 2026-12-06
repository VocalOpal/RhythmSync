//! Native OS filesystem watcher (`notify`) for Quaver's replay folders (`Data/r`, `Replays`)
//! and installed song library (`Songs`).
//!
//! - Emits `"quaver-replay-detected"` (debounced ~450 ms) when new `.qr` replays land.
//! - Emits `"quaver-songs-changed"` (debounced ~1.5 s) when new `.qua` charts are installed
//!   so RhythmSync incrementally indexes newly downloaded songs into its recommendation catalog.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::Emitter;

static ACTIVE_WATCHER: OnceLock<Mutex<Option<(PathBuf, RecommendedWatcher)>>> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn trigger_debounced(app: &tauri::AppHandle, pending: &Arc<AtomicU64>, event_name: &'static str, delay_ms: u64) {
    let stamp = now_ms();
    let prev = pending.swap(stamp, Ordering::SeqCst);
    if prev == 0 {
        let app_emit = app.clone();
        let pending_wait = pending.clone();
        std::thread::spawn(move || {
            let settle = delay_ms.saturating_sub(50).max(150);
            loop {
                std::thread::sleep(Duration::from_millis(delay_ms.min(500)));
                let latest = pending_wait.load(Ordering::SeqCst);
                if now_ms().saturating_sub(latest) >= settle {
                    pending_wait.store(0, Ordering::SeqCst);
                    let _ = app_emit.emit(event_name, ());
                    return;
                }
            }
        });
    }
}

/// Start (or re-target) the native OS watcher on `<quaver_dir>/Data/r`, `Replays`, and `Songs`.
pub fn watch_quaver_dir(app: &tauri::AppHandle, quaver_dir: &Path) {
    let slot = ACTIVE_WATCHER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|(p, _)| p == quaver_dir) {
        return;
    }

    let app_handle = app.clone();
    let pending_qr = Arc::new(AtomicU64::new(0));
    let pending_qua = Arc::new(AtomicU64::new(0));
    let pending_qr_cb = pending_qr.clone();
    let pending_qua_cb = pending_qua.clone();

    let Ok(mut watcher) = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        let Ok(ev) = res else { return };
        match ev.kind {
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any => {}
            _ => return,
        }
        let has_qr = ev
            .paths
            .iter()
            .any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qr")));
        let has_qua = ev
            .paths
            .iter()
            .any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("qua")));
        if has_qr {
            trigger_debounced(&app_handle, &pending_qr_cb, "quaver-replay-detected", 450);
        }
        if has_qua {
            trigger_debounced(&app_handle, &pending_qua_cb, "quaver-songs-changed", 1500);
        }
    }) else {
        return;
    };

    let mut watched_any = false;
    for sub in [quaver_dir.join("Data").join("r"), quaver_dir.join("Replays")] {
        if sub.is_dir() && watcher.watch(&sub, RecursiveMode::NonRecursive).is_ok() {
            watched_any = true;
        }
    }
    let songs_dir = quaver_dir.join("Songs");
    if songs_dir.is_dir() && watcher.watch(&songs_dir, RecursiveMode::Recursive).is_ok() {
        watched_any = true;
    }
    if watched_any {
        *guard = Some((quaver_dir.to_path_buf(), watcher));
    }
}

// ---------------------------------------------------------------------------
// osu! (lazer file store + stable folders)
// ---------------------------------------------------------------------------

static OSU_WATCHER: OnceLock<Mutex<Option<(Vec<PathBuf>, RecommendedWatcher)>>> = OnceLock::new();
static OSU_PENDING_PATHS: OnceLock<Mutex<OsuQueue>> = OnceLock::new();
/// Cap on queued paths between polls (a skin or beatmap-pack import can touch thousands of files).
const MAX_PENDING_OSU_PATHS: usize = 20_000;

#[derive(Default)]
struct OsuQueue {
    paths: std::collections::HashSet<PathBuf>,
    needs_full_sync: bool,
}

impl OsuQueue {
    fn push(&mut self, path: PathBuf) {
        if self.needs_full_sync {
            return;
        }
        if self.paths.len() == MAX_PENDING_OSU_PATHS && !self.paths.contains(&path) {
            self.paths.clear();
            self.needs_full_sync = true;
        } else {
            self.paths.insert(path);
        }
    }

    fn take(&mut self) -> OsuPending {
        let queue = std::mem::take(self);
        if queue.needs_full_sync {
            OsuPending::FullSync
        } else {
            OsuPending::Paths(queue.paths.into_iter().collect())
        }
    }
}

pub enum OsuPending {
    Paths(Vec<PathBuf>),
    FullSync,
}

/// Take the changed paths or request a full sync if the queue overflowed.
pub fn take_osu_pending() -> OsuPending {
    let slot = OSU_PENDING_PATHS.get_or_init(|| Mutex::new(Default::default()));
    let mut g = slot.lock().unwrap_or_else(|p| p.into_inner());
    g.take()
}

/// Watch osu!lazer's `files/` store and osu!stable's `Data/r`, `Replays` and `Songs` folders.
/// Changed paths are queued for `take_osu_pending` and `"osu-files-changed"` is emitted
/// (debounced ~1.2 s, so lazer finishes writing a score before it is read).
pub fn watch_osu_dirs(app: &tauri::AppHandle, lazer: Option<&Path>, stable: Option<&Path>) {
    let mut targets: Vec<(PathBuf, RecursiveMode)> = Vec::new();
    if let Some(l) = lazer {
        targets.push((l.join("files"), RecursiveMode::Recursive));
        targets.push((l.join("exports"), RecursiveMode::NonRecursive));
    }
    if let Some(s) = stable {
        targets.push((s.join("Data").join("r"), RecursiveMode::NonRecursive));
        targets.push((s.join("Replays"), RecursiveMode::NonRecursive));
        targets.push((s.join("Songs"), RecursiveMode::Recursive));
    }
    targets.retain(|(p, _)| p.is_dir());
    let key: Vec<PathBuf> = targets.iter().map(|(p, _)| p.clone()).collect();
    let slot = OSU_WATCHER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|(k, _)| *k == key) {
        return;
    }
    *guard = None;
    if targets.is_empty() {
        return;
    }
    let app_handle = app.clone();
    let pending = Arc::new(AtomicU64::new(0));
    let Ok(mut watcher) = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        let Ok(ev) = res else { return };
        if !matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any) {
            return;
        }
        let relevant: Vec<PathBuf> = ev
            .paths
            .into_iter()
            .filter(|p| match p.extension().and_then(|e| e.to_str()) {
                // Lazer store files have no extension; stable uses .osr / .osu.
                None => true,
                Some(e) => e.eq_ignore_ascii_case("osr") || e.eq_ignore_ascii_case("osu"),
            })
            .collect();
        if relevant.is_empty() {
            return;
        }
        {
            let slot = OSU_PENDING_PATHS.get_or_init(|| Mutex::new(Default::default()));
            let mut g = slot.lock().unwrap_or_else(|p| p.into_inner());
            for p in relevant {
                g.push(p);
            }
        }
        trigger_debounced(&app_handle, &pending, "osu-files-changed", 1200);
    }) else {
        return;
    };
    let mut watched_any = false;
    for (p, mode) in &targets {
        if watcher.watch(p, *mode).is_ok() {
            watched_any = true;
        }
    }
    if watched_any {
        *guard = Some((key, watcher));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osu_queue_requests_one_full_sync_after_overflow() {
        let mut queue = OsuQueue::default();
        for i in 0..MAX_PENDING_OSU_PATHS {
            queue.push(PathBuf::from(i.to_string()));
        }
        queue.push(PathBuf::from("0"));
        assert!(!queue.needs_full_sync);
        queue.push(PathBuf::from("overflow.osr"));
        assert!(matches!(queue.take(), OsuPending::FullSync));
        assert!(matches!(queue.take(), OsuPending::Paths(paths) if paths.is_empty()));
    }
}
