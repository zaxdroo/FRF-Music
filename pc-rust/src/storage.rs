use crate::models::{
    HealthEvent, LastSession, OfflineFileRecord, Playlist, SettingsState, Track,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PersistedData {
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub track_store: HashMap<String, Track>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub favorites: Vec<String>,
    #[serde(default)]
    pub hidden_artists: Vec<String>,
    #[serde(default)]
    pub downloads: Vec<String>,
    #[serde(default)]
    pub offline_files: HashMap<String, OfflineFileRecord>,
    #[serde(default)]
    pub recently_played: Vec<Track>,
    #[serde(default)]
    pub play_counts: HashMap<String, u32>,
    #[serde(default)]
    pub settings: SettingsState,
    #[serde(default)]
    pub last_session: LastSession,
    #[serde(default)]
    pub mirrors_down: HashMap<String, u64>,
    #[serde(default)]
    pub health_events: Vec<HealthEvent>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static APP_DATA_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[allow(dead_code)]
pub fn set_app_data_dir_override(dir: PathBuf) {
    let _ = APP_DATA_DIR_OVERRIDE.set(dir);
}

pub fn app_data_dir() -> PathBuf {
    let dir = if let Some(ov) = APP_DATA_DIR_OVERRIDE.get() {
        ov.clone()
    } else {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir());
        base.join("FRFMusic-Rust")
    };
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("downloads"));
    dir
}

// The library file is the only copy of someone's songs, playlists and history.
// It was written without being flushed to disk, so a crash or power cut could
// leave it damaged, and a file that could not be read was treated as "no library
// yet": the app started empty and saved that over it. Now every save is flushed
// and keeps the previous one, each day's first good library is kept for a week,
// and a file that cannot be read is set aside (never overwritten) and the newest
// good copy is loaded instead.
const PREV_NAME: &str = "library_state.prev.json";
const BACKUP_DIR: &str = "backups";
const DAILY_BACKUPS_KEPT: usize = 5;

fn parse_library(raw: &[u8]) -> Option<PersistedData> {
    let trimmed = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    serde_json::from_slice::<PersistedData>(trimmed).ok()
}

fn is_empty_library(data: &PersistedData) -> bool {
    data.track_store.is_empty() && data.tracks.is_empty() && data.playlists.is_empty()
}

/// Atomically renames with brief retries for transient Windows AV / indexer locks.
fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..6 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 5 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
    Err(last_err.unwrap())
}

/// Daily copies, newest first.
fn daily_backups(data_dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(data_dir.join(BACKUP_DIR))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let path = e.ok()?.path();
            let day = path
                .file_name()?
                .to_str()?
                .strip_prefix("library-")?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            Some((day, path))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

fn newest_good_copy(data_dir: &Path) -> Option<PersistedData> {
    std::iter::once(data_dir.join(PREV_NAME))
        .chain(daily_backups(data_dir))
        .find_map(|p| parse_library(&std::fs::read(p).ok()?))
}

/// Writes and flushes to the disk itself, so the data is there after a power cut.
fn write_flushed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Keeps today's first good library. An empty one never pushes a full one out.
fn keep_daily_backup(data_dir: &Path, raw: &[u8], data: &PersistedData) {
    if is_empty_library(data) {
        return;
    }
    let dir = data_dir.join(BACKUP_DIR);
    let today = dir.join(format!("library-{}.json", now_ms() / 86_400_000));
    if today.exists() || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = today.with_extension("tmp");
    if write_flushed(&tmp, raw).is_ok() && std::fs::rename(&tmp, &today).is_ok() {
        for old in daily_backups(data_dir).into_iter().skip(DAILY_BACKUPS_KEPT) {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// The library, and whether it is safe to save over the file.
fn load_library(data_dir: &Path, path: &Path) -> (PersistedData, bool) {
    // A virus scanner or another program can hold the file for a moment.
    let mut read = std::fs::read(path);
    for _ in 0..5 {
        match &read {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(200));
                read = std::fs::read(path);
            }
            _ => break,
        }
    }
    match read {
        Ok(raw) => {
            if let Some(data) = parse_library(&raw) {
                keep_daily_backup(data_dir, &raw, &data);
                return (data, true);
            }
            let aside = data_dir.join(format!("library_state.unreadable-{}.json", now_ms()));
            let moved = std::fs::rename(path, aside).is_ok();
            (newest_good_copy(data_dir).unwrap_or_default(), moved)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (newest_good_copy(data_dir).unwrap_or_default(), true)
        }
        // Still there but unreadable: leave it alone.
        Err(_) => (newest_good_copy(data_dir).unwrap_or_default(), false),
    }
}

pub struct Store {
    path: PathBuf,
    pub downloads_dir: PathBuf,
    pub data_dir: PathBuf,
    pub data: RwLock<PersistedData>,
    save_lock: Mutex<()>,
    save_pending: AtomicBool,
    /// False when the file exists but could not be read: never write over it.
    writable: bool,
    /// Set by `delete_backups()` ("Clear all data") so an intentional wipe is allowed to persist.
    allow_empty_overwrite: AtomicBool,
}

impl Store {
    pub fn load_default() -> Arc<Self> {
        let data_dir = app_data_dir();
        let downloads_dir = data_dir.join("downloads");
        let _ = std::fs::create_dir_all(&downloads_dir);
        let path = data_dir.join("library_state.json");

        let (mut data, writable) = load_library(&data_dir, &path);

        // Prune offline records whose local file no longer exists on disk.
        let before = data.offline_files.len();
        data.offline_files
            .retain(|_, rec| Path::new(&rec.path).exists());
        if data.offline_files.len() != before {
            let valid_ids: std::collections::HashSet<String> =
                data.offline_files.keys().cloned().collect();
            data.downloads.retain(|id| valid_ids.contains(id));
        }

        // Ensure every track in tracks/playlists/favorites exists in track_store.
        for t in &data.tracks {
            data.track_store.entry(t.id.clone()).or_insert_with(|| t.clone());
        }

        let store = Arc::new(Self {
            path,
            downloads_dir,
            data_dir,
            data: RwLock::new(data),
            save_lock: Mutex::new(()),
            save_pending: AtomicBool::new(false),
            writable,
            allow_empty_overwrite: AtomicBool::new(false),
        });
        store
    }

    pub fn save_now(&self) {
        let _io_guard = self.save_lock.lock().unwrap();
        if !self.writable {
            return;
        }
        let (is_empty, snapshot) = {
            let guard = self.data.read().unwrap();
            (is_empty_library(&guard), serde_json::to_vec(&*guard))
        };
        if let Ok(bytes) = snapshot {
            // Never accidentally overwrite an existing non-empty library with an empty state
            // (unless "Clear all data" explicitly flipped `allow_empty_overwrite`).
            if is_empty && !self.allow_empty_overwrite.load(Ordering::Relaxed) {
                if let Ok(existing_raw) = std::fs::read(&self.path) {
                    if parse_library(&existing_raw).is_some_and(|d| !is_empty_library(&d)) {
                        return;
                    }
                }
            }
            let tmp = self.path.with_extension("json.tmp");
            if write_flushed(&tmp, &bytes).is_ok() {
                // Keep `self.path` intact while copying it to PREV_NAME so a mid-save failure
                // or crash never leaves `library_state.json` missing.
                if let Ok(existing_raw) = std::fs::read(&self.path) {
                    if parse_library(&existing_raw).is_some_and(|d| !is_empty_library(&d)) {
                        let prev_tmp = self.data_dir.join("library_state.prev.tmp");
                        if write_flushed(&prev_tmp, &existing_raw).is_ok() {
                            let _ = rename_with_retry(&prev_tmp, &self.data_dir.join(PREV_NAME));
                        }
                    }
                }
                let _ = rename_with_retry(&tmp, &self.path);
                if !is_empty {
                    self.allow_empty_overwrite.store(false, Ordering::Relaxed);
                }
            }
        }
    }

    /// "Clear all data" removes the kept copies too.
    #[allow(dead_code)]
    pub fn delete_backups(&self) {
        let _io_guard = self.save_lock.lock().unwrap();
        self.allow_empty_overwrite.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(self.data_dir.join(PREV_NAME));
        let _ = std::fs::remove_dir_all(self.data_dir.join(BACKUP_DIR));
    }

    /// Coalesced non-blocking background save so track clicks & UI actions never stall on disk I/O.
    #[allow(dead_code)]
    pub fn save_async(self: &Arc<Self>, runtime: &tokio::runtime::Handle) {
        if self.save_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let st = self.clone();
        runtime.spawn_blocking(move || {
            // Brief coalesce window so bursty updates (e.g. stats + session) collapse into 1 write.
            std::thread::sleep(std::time::Duration::from_millis(60));
            loop {
                st.save_pending.store(false, Ordering::Release);
                st.save_now();
                if !st.save_pending.load(Ordering::Acquire) {
                    break;
                }
            }
        });
    }

    pub fn record_health(&self, source: &str, ok: bool, ms: u64, error: Option<String>) {
        let mut d = self.data.write().unwrap();
        let cleaned = error.map(|e| clean_health_err(&e));
        d.health_events.push(HealthEvent {
            source: source.to_string(),
            ok,
            ms,
            error: cleaned,
            at: now_ms(),
        });
        if d.health_events.len() > 300 {
            let drop_n = d.health_events.len() - 300;
            d.health_events.drain(0..drop_n);
        }
    }

    pub fn offline_usage_bytes(&self) -> u64 {
        let d = self.data.read().unwrap();
        d.offline_files.values().map(|r| r.size).sum()
    }

    pub fn local_audio_path(&self, track: &Track) -> Option<String> {
        let is_valid_file = |p: &str| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0)
        };
        let d = self.data.read().unwrap();
        if let Some(rec) = d.offline_files.get(&track.id) {
            if is_valid_file(&rec.path) {
                return Some(rec.path.clone());
            }
        }
        if let Some(yt) = track.youtube_id.as_ref() {
            let yt_key = format!("yt-{yt}");
            if let Some(rec) = d.offline_files.get(&yt_key) {
                if is_valid_file(&rec.path) {
                    return Some(rec.path.clone());
                }
            }
        }
        if track.is_local.unwrap_or(false)
            && !track.url.is_empty()
            && !track.url.starts_with("http://")
            && !track.url.starts_with("https://")
            && !track.url.starts_with("blob:")
            && is_valid_file(&track.url)
        {
            return Some(track.url.clone());
        }
        None
    }
}

fn clean_health_err(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        if part.starts_with("http://") || part.starts_with("https://") {
            out.push_str("<url>");
        } else {
            out.push_str(part);
        }
    }
    let s = out.strip_prefix("Error: ").unwrap_or(&out);
    s.chars().take(140).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("frf-storage-{name}-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library_state.json");
        (dir, path)
    }

    const GOOD: &str = r#"{"playlists":[{"id":"p1","name":"Mine"}]}"#;

    #[test]
    fn a_damaged_file_is_set_aside_and_the_previous_save_is_loaded() {
        let (dir, path) = folder("damaged");
        std::fs::write(&path, [0u8; 512]).unwrap(); // what a power cut leaves
        std::fs::write(dir.join(PREV_NAME), GOOD).unwrap();
        let (data, writable) = load_library(&dir, &path);
        assert_eq!(data.playlists.len(), 1);
        assert!(writable);
        assert!(!path.exists());
        let kept = std::fs::read_dir(&dir).unwrap().any(|e| {
            e.unwrap().file_name().to_string_lossy().starts_with("library_state.unreadable-")
        });
        assert!(kept);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_daily_copy_is_kept_and_used_when_the_file_is_gone() {
        let (dir, path) = folder("daily");
        std::fs::write(&path, GOOD).unwrap();
        load_library(&dir, &path);
        std::fs::remove_file(&path).unwrap();
        let (data, writable) = load_library(&dir, &path);
        assert_eq!(data.playlists.len(), 1);
        assert!(writable);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_first_run_starts_empty_and_keeps_no_empty_backup() {
        let (dir, path) = folder("first");
        let (data, writable) = load_library(&dir, &path);
        assert!(data.playlists.is_empty() && writable);
        std::fs::write(&path, "{}").unwrap();
        load_library(&dir, &path);
        assert!(daily_backups(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bom_parses_and_empty_save_never_clobbers_existing_library() {
        let (dir, path) = folder("bom_guard");
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(GOOD.as_bytes());
        std::fs::write(&path, &with_bom).unwrap();
        let (data, writable) = load_library(&dir, &path);
        assert_eq!(data.playlists.len(), 1);
        assert!(writable);

        // Saving an empty state without `delete_backups()` leaves the non-empty library intact.
        let store = Store {
            path: path.clone(),
            downloads_dir: dir.join("downloads"),
            data_dir: dir.clone(),
            data: RwLock::new(PersistedData::default()),
            save_lock: Mutex::new(()),
            save_pending: AtomicBool::new(false),
            writable: true,
            allow_empty_overwrite: AtomicBool::new(false),
        };
        store.save_now();
        let (after, _) = load_library(&dir, &path);
        assert_eq!(after.playlists.len(), 1);

        // Explicit clear (`delete_backups`) allows the empty write.
        store.delete_backups();
        store.save_now();
        let (cleared, _) = load_library(&dir, &path);
        assert!(cleared.playlists.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn local_audio_path_ignores_empty_files_and_directories() {
        let (dir, path) = folder("local-valid");
        let empty = dir.join("empty.m4a");
        let good = dir.join("good.m4a");
        let sub = dir.join("subdir");
        std::fs::write(&empty, b"").unwrap();
        std::fs::write(&good, b"audio-bytes").unwrap();
        std::fs::create_dir_all(&sub).unwrap();

        let store = Store {
            path,
            downloads_dir: dir.join("downloads"),
            data_dir: dir.clone(),
            data: RwLock::new(PersistedData::default()),
            save_lock: Mutex::new(()),
            save_pending: AtomicBool::new(false),
            writable: true,
            allow_empty_overwrite: AtomicBool::new(false),
        };
        let mk = |id: &str, url: &str, is_local: bool| Track {
            id: id.into(),
            title: id.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: 0.0,
            url: url.into(),
            cover_url: None,
            is_local: Some(is_local),
            is_you_tube: Some(!is_local),
            youtube_id: None,
            genre: None,
            added_at: 0,
        };
        assert!(store.local_audio_path(&mk("l1", &empty.to_string_lossy(), true)).is_none());
        assert!(store.local_audio_path(&mk("l2", &sub.to_string_lossy(), true)).is_none());
        assert_eq!(
            store.local_audio_path(&mk("l3", &good.to_string_lossy(), true)),
            Some(good.to_string_lossy().into_owned())
        );
        {
            let mut d = store.data.write().unwrap();
            d.offline_files.insert(
                "yt-empty".into(),
                crate::models::OfflineFileRecord {
                    track_id: "yt-empty".into(),
                    path: empty.to_string_lossy().into_owned(),
                    size: 0,
                    downloaded_at: 0,
                    mime_type: None,
                },
            );
        }
        assert!(store.local_audio_path(&mk("yt-empty", "", false)).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
