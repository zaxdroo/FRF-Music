use crate::models::{ActiveDownload, OfflineFileRecord, Track};
use crate::storage::{now_ms, Store};
use crate::yt_native::YouTubeEngine;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;

const RANGE_CHUNK: u64 = 512 * 1024;

pub struct DownloadManager {
    client: reqwest::Client,
    store: Arc<Store>,
    youtube: Arc<YouTubeEngine>,
    active: Mutex<HashMap<String, ActiveDownload>>,
    cancelled: Mutex<HashSet<String>>,
    failed: Mutex<Vec<(Track, String)>>,
    paused: AtomicBool,
}

impl DownloadManager {
    pub fn new(
        client: reqwest::Client,
        store: Arc<Store>,
        youtube: Arc<YouTubeEngine>,
    ) -> Arc<Self> {
        Arc::new(Self {
            client,
            store,
            youtube,
            active: Mutex::new(HashMap::new()),
            cancelled: Mutex::new(HashSet::new()),
            failed: Mutex::new(Vec::new()),
            paused: AtomicBool::new(false),
        })
    }

    pub fn active_list(&self) -> Vec<ActiveDownload> {
        self.active.lock().unwrap().values().cloned().collect()
    }

    pub fn cancel_download(&self, track_id: &str) {
        self.cancelled.lock().unwrap().insert(track_id.to_string());
        self.active.lock().unwrap().remove(track_id);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn failed_list(&self) -> Vec<(Track, String)> {
        self.failed.lock().unwrap().clone()
    }

    pub fn remove_failed(&self, track_id: &str) {
        self.failed.lock().unwrap().retain(|(t, _)| t.id != track_id);
    }

    pub fn clear_failed(&self) {
        self.failed.lock().unwrap().clear();
    }

    pub async fn download_track<F>(&self, track: Track, on_update: F) -> Result<String, String>
    where
        F: Fn(Option<String>) + Send + Sync + 'static,
    {
        if self.store.local_audio_path(&track).is_some() {
            return Ok("Already offline".into());
        }
        self.cancelled.lock().unwrap().remove(&track.id);
        self.failed.lock().unwrap().retain(|(t, _)| t.id != track.id);
        {
            let mut g = self.active.lock().unwrap();
            if g.contains_key(&track.id) {
                return Ok("Already downloading".into());
            }
            g.insert(
                track.id.clone(),
                ActiveDownload {
                    track_id: track.id.clone(),
                    title: track.title.clone(),
                    cover_url: track.cover_url.clone(),
                    bytes: 0,
                    total: 0,
                    status: "resolving".into(),
                },
            );
        }
        on_update(Some(format!("Downloading {}...", track.title)));

        let mut result = self.run_download(&track, &on_update).await;
        if let Err(ref e) = result {
            if (e.contains("403") || e.contains("401"))
                && !self.cancelled.lock().unwrap().contains(&track.id)
            {
                if let Some(ref yt) = track.youtube_id {
                    self.youtube.invalidate_cache(yt);
                }
                result = self.run_download(&track, &on_update).await;
            }
        }
        let was_cancelled = self.cancelled.lock().unwrap().remove(&track.id);
        self.active.lock().unwrap().remove(&track.id);
        match result {
            Ok(msg) => {
                // Cache cover art & lyrics offline for downloaded songs (matching offlineExtras.ts)
                let extra_client = self.client.clone();
                let data_dir = self.store.data_dir.clone();
                let extra_track = track.clone();
                tokio::spawn(async move {
                    if let Some(ref cov) = extra_track.cover_url {
                        crate::covers::save_offline_cover(&extra_client, &data_dir.join("covers"), cov).await;
                    }
                    if crate::lyrics::load_offline_lyrics(&data_dir, &extra_track.title, &extra_track.artist).is_none() {
                        let dur = if extra_track.duration > 1.0 && (extra_track.duration - 200.0).abs() > 0.1 {
                            extra_track.duration
                        } else {
                            0.0
                        };
                        if let Some(lrc) = crate::lyrics::fetch_lyrics(&extra_client, &extra_track.title, &extra_track.artist, dur).await {
                            crate::lyrics::save_offline_lyrics(&data_dir, &extra_track.title, &extra_track.artist, &lrc);
                        }
                    }
                });
                on_update(Some(format!("Downloaded {}", track.title)));
                Ok(msg)
            }
            Err(e) => {
                if !was_cancelled {
                    let mut fl = self.failed.lock().unwrap();
                    fl.retain(|(t, _)| t.id != track.id);
                    fl.push((track.clone(), e.clone()));
                    on_update(Some(format!("Download failed: {e}")));
                } else {
                    on_update(Some(format!("Cancelled {}", track.title)));
                }
                Err(e)
            }
        }
    }

    async fn run_download<F>(&self, track: &Track, on_update: &F) -> Result<String, String>
    where
        F: Fn(Option<String>),
    {
        let (url, ua) = if let Some(ref yt) = track.youtube_id {
            let resolved = self.youtube.resolve_stream(yt, false).await?;
            (resolved.url, resolved.user_agent)
        } else if track.url.starts_with("http://") || track.url.starts_with("https://") {
            (
                track.url.clone(),
                crate::mirrors::DEFAULT_WEB_UA.to_string(),
            )
        } else {
            return Err("No downloadable remote URL".into());
        };

        let head_resp = self
            .client
            .get(&url)
            .header(reqwest::header::USER_AGENT, &ua)
            .header(reqwest::header::RANGE, format!("bytes=0-{}", RANGE_CHUNK - 1))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !head_resp.status().is_success() {
            return Err(format!("HTTP {}", head_resp.status().as_u16()));
        }

        let ct = head_resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("audio/mp4")
            .to_ascii_lowercase();
        let ext = if ct.contains("mpeg") || ct.contains("mp3") {
            "mp3"
        } else if ct.contains("flac") {
            "flac"
        } else if ct.contains("ogg") || ct.contains("vorbis") {
            "ogg"
        } else if ct.contains("wav") {
            "wav"
        } else {
            "m4a"
        };

        let mut total_bytes = 0u64;
        let is_partial = head_resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if let Some(cr) = head_resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some((_, tot)) = cr.split_once('/') {
                total_bytes = tot.trim().parse::<u64>().unwrap_or(0);
            }
        } else if let Some(len) = head_resp.content_length() {
            total_bytes = len;
        }

        let safe_name: String = track
            .id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let part_path = self.store.downloads_dir.join(format!("{safe_name}.{ext}.part"));
        let final_path = self.store.downloads_dir.join(format!("{safe_name}.{ext}"));

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| e.to_string())?;

        let first_bytes = head_resp.bytes().await.map_err(|e| e.to_string())?;
        file.write_all(&first_bytes)
            .await
            .map_err(|e| e.to_string())?;
        let mut downloaded = first_bytes.len() as u64;

        {
            let mut g = self.active.lock().unwrap();
            if let Some(entry) = g.get_mut(&track.id) {
                entry.status = "downloading".into();
                entry.bytes = downloaded;
                entry.total = total_bytes;
            }
        }
        on_update(None);

        if is_partial && (total_bytes == 0 || downloaded < total_bytes) {
            loop {
                if self.cancelled.lock().unwrap().contains(&track.id) {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err("Cancelled".into());
                }
                while self.paused.load(Ordering::Relaxed) {
                    if self.cancelled.lock().unwrap().contains(&track.id) {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err("Cancelled".into());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
                if total_bytes > 0 && downloaded >= total_bytes {
                    break;
                }
                let end = if total_bytes > 0 {
                    (downloaded + RANGE_CHUNK - 1).min(total_bytes - 1)
                } else {
                    downloaded + RANGE_CHUNK - 1
                };
                let resp = self
                    .client
                    .get(&url)
                    .header(reqwest::header::USER_AGENT, &ua)
                    .header(reqwest::header::RANGE, format!("bytes={downloaded}-{end}"))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;

                if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                    break;
                }
                if !resp.status().is_success() {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(format!("HTTP {}", resp.status().as_u16()));
                }
                let chunk = resp.bytes().await.map_err(|e| e.to_string())?;
                if chunk.is_empty() {
                    break;
                }
                file.write_all(&chunk).await.map_err(|e| e.to_string())?;
                downloaded += chunk.len() as u64;

                {
                    let mut g = self.active.lock().unwrap();
                    if let Some(entry) = g.get_mut(&track.id) {
                        entry.bytes = downloaded;
                        if total_bytes > 0 {
                            entry.total = total_bytes;
                        }
                    }
                }
                on_update(None);
                if (chunk.len() as u64) < RANGE_CHUNK && total_bytes == 0 {
                    break;
                }
            }
        }

        file.flush().await.map_err(|e| e.to_string())?;
        drop(file);
        if final_path.exists() {
            let _ = tokio::fs::remove_file(&final_path).await;
        }
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|e| e.to_string())?;

        let final_str = final_path.to_string_lossy().to_string();
        {
            let mut d = self.store.data.write().unwrap();
            let mut stored_track = track.clone();
            stored_track.is_local = Some(false);
            d.track_store.insert(track.id.clone(), stored_track.clone());
            if !d.tracks.iter().any(|t| t.id == track.id) {
                d.tracks.push(stored_track);
            }
            if !d.downloads.iter().any(|id| id == &track.id) {
                d.downloads.push(track.id.clone());
            }
            d.offline_files.insert(
                track.id.clone(),
                OfflineFileRecord {
                    track_id: track.id.clone(),
                    path: final_str,
                    size: downloaded,
                    downloaded_at: now_ms(),
                    mime_type: Some(ct),
                },
            );
        }
        self.store.save_now();
        Ok(format!("Saved ({downloaded} bytes)"))
    }

    pub fn remove_download(&self, track_id: &str) {
        let removed_path = {
            let mut d = self.store.data.write().unwrap();
            d.downloads.retain(|id| id != track_id);
            d.offline_files.remove(track_id).map(|r| r.path)
        };
        if let Some(p) = removed_path {
            if Path::new(&p).exists() {
                let _ = std::fs::remove_file(p);
            }
        }
        self.store.save_now();
    }
}
