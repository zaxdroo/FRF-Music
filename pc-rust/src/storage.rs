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

pub struct Store {
    path: PathBuf,
    pub downloads_dir: PathBuf,
    pub data_dir: PathBuf,
    pub data: RwLock<PersistedData>,
    save_lock: Mutex<()>,
    save_pending: AtomicBool,
}

impl Store {
    pub fn load_default() -> Arc<Self> {
        let data_dir = app_data_dir();
        let downloads_dir = data_dir.join("downloads");
        let _ = std::fs::create_dir_all(&downloads_dir);
        let path = data_dir.join("library_state.json");

        let mut data = if let Ok(raw) = std::fs::read_to_string(&path) {
            serde_json::from_str::<PersistedData>(&raw).unwrap_or_default()
        } else {
            PersistedData::default()
        };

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
        });
        store
    }

    pub fn save_now(&self) {
        let _io_guard = self.save_lock.lock().unwrap();
        let snapshot = {
            let guard = self.data.read().unwrap();
            serde_json::to_vec_pretty(&*guard)
        };
        if let Ok(bytes) = snapshot {
            let tmp = self.path.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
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
        let d = self.data.read().unwrap();
        if let Some(rec) = d.offline_files.get(&track.id) {
            if Path::new(&rec.path).exists() {
                return Some(rec.path.clone());
            }
        }
        if let Some(yt) = track.youtube_id.as_ref() {
            let yt_key = format!("yt-{yt}");
            if let Some(rec) = d.offline_files.get(&yt_key) {
                if Path::new(&rec.path).exists() {
                    return Some(rec.path.clone());
                }
            }
        }
        if track.is_local.unwrap_or(false)
            && !track.url.is_empty()
            && !track.url.starts_with("http://")
            && !track.url.starts_with("https://")
            && !track.url.starts_with("blob:")
            && Path::new(&track.url).exists()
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
