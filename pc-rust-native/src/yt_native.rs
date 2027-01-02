use crate::js_decipher::JsDecipherWorker;
use crate::mirrors::{resolve_from_mirrors, DEFAULT_WEB_UA};
use crate::models::{ResolvedAudio, Track};
use crate::storage::{now_ms, Store};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

const YTM_API_KEY: &str = "AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
const COOLDOWN_MINS: [u64; 3] = [5, 15, 30];
const SEARCH_CACHE_TTL_MS: u64 = 15 * 60 * 1000;
const FULL_SEARCH_CACHE_MAX: usize = 32;
const SUGGEST_CACHE_TTL_MS: u64 = 5 * 60 * 1000;
const SUGGEST_CACHE_MAX: usize = 48;
const PROBE_CHUNK_BYTES: usize = 64 * 1024;
const STREAM_CACHE_MAX: usize = 12; // ~768 KiB max RAM with 64 KiB primed initial chunks
const ARTIST_BIO_CACHE_TTL_SECS: u64 = 7 * 86_400; // 7 days
const ARTIST_BIO_CACHE_MAX_ENTRIES: usize = 30;

#[derive(Clone, Debug)]
pub struct SearchPreviewItem {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: String,
    pub video_id: Option<String>,
    pub browse_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ArtistResult {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub thumbnail: String,
}

#[derive(Clone, Debug)]
pub struct AlbumResult {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover_url: String,
}

#[derive(Clone, Debug)]
pub struct CommunityPlaylist {
    pub id: String,
    pub title: String,
    pub author: String,
    pub song_count: String,
    pub cover_url: String,
    pub browse_id: String,
}

#[derive(Clone, Debug)]
pub enum TopResultCard {
    Song(Track),
    Artist(ArtistResult),
    Album(AlbumResult),
    Playlist(CommunityPlaylist),
}

#[derive(Clone, Debug, Default)]
pub struct FullSearchResults {
    pub top_result: Option<TopResultCard>,
    pub did_you_mean: Option<String>,
    pub showing_results_for: Option<String>,
    pub songs: Vec<Track>,
    pub songs_continuation: Option<String>,
    pub artists: Vec<ArtistResult>,
    pub artists_continuation: Option<String>,
    pub albums: Vec<AlbumResult>,
    pub albums_continuation: Option<String>,
    pub playlists: Vec<CommunityPlaylist>,
    pub playlists_continuation: Option<String>,
    pub videos: Vec<Track>,
    pub videos_continuation: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ArtistRelease {
    pub id: String,
    pub title: String,
    pub year: String,
    pub kind: String,
    pub thumbnail: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ArtistDetailData {
    pub name: String,
    pub photo: String,
    pub description: String,
    pub bio_url: Option<String>,
    pub monthly_audience: String,
    pub subscribers: String,
    pub top_songs: Vec<Track>,
    pub albums: Vec<ArtistRelease>,
    pub singles: Vec<ArtistRelease>,
    pub videos: Vec<Track>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HomeShelfRow {
    pub key: String,
    pub title: String,
    pub subtitle: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Copy)]
struct ClientCfg {
    name: &'static str,
    version: &'static str,
    id: &'static str,
    ua: &'static str,
    device_make: Option<&'static str>,
    device_model: Option<&'static str>,
    os_name: Option<&'static str>,
    os_version: Option<&'static str>,
    platform: Option<&'static str>,
}

const CLIENTS: &[ClientCfg] = &[
    ClientCfg {
        name: "VISIONOS",
        version: "1.02",
        id: "101",
        ua: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        device_make: Some("Apple"),
        device_model: Some("RealityDevice17,1"),
        os_name: Some("visionOS"),
        os_version: Some("26.5.23O471"),
        platform: Some("MOBILE"),
    },
    ClientCfg {
        name: "IOS",
        version: "20.10.4",
        id: "5",
        ua: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_5 like Mac OS X; en_US)",
        device_make: Some("Apple"),
        device_model: Some("iPhone16,2"),
        os_name: Some("iOS"),
        os_version: Some("18.5.22F77"),
        platform: None,
    },
    ClientCfg {
        name: "ANDROID_VR",
        version: "1.65.10",
        id: "28",
        ua: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        os_name: Some("Android"),
        os_version: Some("12L"),
        platform: None,
    },
    ClientCfg {
        name: "ANDROID",
        version: "20.10.38",
        id: "3",
        ua: "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip",
        device_make: None,
        device_model: None,
        os_name: Some("Android"),
        os_version: Some("14"),
        platform: None,
    },
    ClientCfg {
        name: "TVHTML5",
        version: "7.20260311.12.00",
        id: "7",
        ua: "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version",
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        platform: None,
    },
];

struct CachedStream {
    audio: ResolvedAudio,
    expires_ms: u64,
    last_used_ms: u64,
}

#[derive(Default)]
struct YtCooldown {
    until_ms: u64,
    step: usize,
}

type InflightMap = HashMap<String, tokio::sync::watch::Receiver<Option<Result<ResolvedAudio, String>>>>;

struct InflightGuard {
    map: Arc<Mutex<InflightMap>>,
    key: String,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.map.lock().unwrap().remove(&self.key);
    }
}

#[derive(Clone, Copy, Debug)]
struct ClientHealth {
    consecutive_fails: u32,
    cooldown_until_ms: u64,
    ewma_ms: f32,
}

const CLIENT_FAIL_COOLDOWN_MS: u64 = 15 * 60 * 1000;

fn default_client_health() -> [ClientHealth; 5] {
    // Seed initial latency order with VISIONOS (0) first (immune to 1 MiB gvs 403 cliffs),
    // followed by IOS (1) and backups.
    [
        ClientHealth { consecutive_fails: 0, cooldown_until_ms: 0, ewma_ms: 150.0 }, // 0: VISIONOS
        ClientHealth { consecutive_fails: 0, cooldown_until_ms: 0, ewma_ms: 220.0 }, // 1: IOS
        ClientHealth { consecutive_fails: 0, cooldown_until_ms: 0, ewma_ms: 340.0 }, // 2: ANDROID_VR
        ClientHealth { consecutive_fails: 0, cooldown_until_ms: 0, ewma_ms: 380.0 }, // 3: ANDROID
        ClientHealth { consecutive_fails: 0, cooldown_until_ms: 0, ewma_ms: 420.0 }, // 4: TVHTML5
    ]
}

fn rank_healthy_clients(health: &[ClientHealth], now: u64) -> Vec<usize> {
    let mut active: Vec<usize> = (0..health.len())
        .filter(|&i| health[i].cooldown_until_ms <= now)
        .collect();
    if active.is_empty() {
        active = (0..health.len()).collect();
    }
    active.sort_by(|&a, &b| {
        health[a]
            .consecutive_fails
            .cmp(&health[b].consecutive_fails)
            .then_with(|| health[a].ewma_ms.total_cmp(&health[b].ewma_ms))
    });
    active
}

const VISITOR_DATA_TTL_MS: u64 = 25 * 60 * 1000;
const AUTH_CACHE_FLUSH_WINDOW_MS: u64 = 60 * 1000;

fn extract_host(url: &str) -> &str {
    let rest = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

fn is_auth_status_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("401") || low.contains("403") || low.contains("unauthorized")
}

fn is_session_refresh_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    is_auth_status_err(&low)
        || low.contains("login_required")
        || low.contains("unplayable")
        || low.contains("sign in")
}

fn should_flush_stream_cache_on_auth(
    prev: &mut Option<(String, u64)>,
    youtube_id: &str,
    now: u64,
) -> bool {
    let flush = prev
        .as_ref()
        .is_some_and(|(id, at)| id != youtube_id && now.saturating_sub(*at) <= AUTH_CACHE_FLUSH_WINDOW_MS);
    if flush {
        *prev = None;
    } else {
        *prev = Some((youtube_id.to_string(), now));
    }
    flush
}

fn should_cooldown_client_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("login_required")
        || low.contains("unplayable")
        || low.contains("sign in")
        || low.contains("reloaded")
        || low.contains("http 401")
        || low.contains("unauthorized")
        || low.contains("http 403")
        || low.contains("http 429")
}

fn is_immediate_cooldown_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("past 1 mib boundary")
        || low.contains("tail range probe")
        || (low.contains("playback error") && low.contains("403"))
        || low.contains("audio probe failed: http 403")
}

/// Computes a full 64 KiB byte-range well past YouTube's ~1 minute (~1.06 MiB) GVS 403 cliff.
/// Note: 1-byte probes like `1048576-1048576` falsely return HTTP 206 even on 403-cliffed URLs,
/// so we must probe a full 64 KiB chunk near EOF (when contentLength is known) or at 1.5 MiB.
const CLIFF_VERIFY_MIN_LEN: u64 = 1_114_112; // 1.0625 MiB
const FALLBACK_TAIL_START: u64 = 1_572_864; // 1.5 MiB
const TAIL_PROBE_BYTES: u64 = 65_536; // 64 KiB (matches AudioEngine CHUNK_SIZE)

fn tail_probe_range(expected_len: Option<u64>) -> Option<(String, u64)> {
    match expected_len {
        Some(len) if len <= CLIFF_VERIFY_MIN_LEN => None,
        Some(len) => {
            let end = len - 1;
            let start = len.saturating_sub(TAIL_PROBE_BYTES).max(CLIFF_VERIFY_MIN_LEN);
            Some((format!("bytes={start}-{end}"), len))
        }
        None => {
            let end = FALLBACK_TAIL_START + TAIL_PROBE_BYTES - 1;
            Some((format!("bytes={FALLBACK_TAIL_START}-{end}"), end + 1))
        }
    }
}

fn is_playable_mp4_audio_mime(mime: &str) -> bool {
    let low = mime.to_ascii_lowercase();
    if !low.starts_with("audio/") || !low.contains("mp4") {
        return false;
    }
    // Reject Dolby/IAMF/Opus-in-MP4 codecs that Symphonia's AAC/ALAC decoder cannot decode.
    if low.contains("ac-3") || low.contains("ec-3") || low.contains("iamf") || low.contains("opus") {
        return false;
    }
    true
}

fn collect_yt_video_renderers(
    val: &Value,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<(String, String, String, f64)>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    match val {
        Value::Object(map) => {
            if let Some(vr) = map.get("videoRenderer") {
                if let Some(vid) = vr.get("videoId").and_then(|v| v.as_str()) {
                    if vid.len() == 11 && seen.insert(vid.to_string()) {
                        let title = runs_text(vr.get("title"));
                        let channel = runs_text(vr.get("ownerText"));
                        let dur_s = vr
                            .pointer("/lengthText/simpleText")
                            .and_then(|v| v.as_str())
                            .and_then(parse_mm_ss)
                            .unwrap_or(0.0);
                        if !title.is_empty() {
                            out.push((vid.to_string(), title, channel, dur_s));
                        }
                    }
                }
            }
            for child in map.values() {
                if out.len() >= limit {
                    break;
                }
                collect_yt_video_renderers(child, seen, out, limit);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                if out.len() >= limit {
                    break;
                }
                collect_yt_video_renderers(child, seen, out, limit);
            }
        }
        _ => {}
    }
}

fn score_alt_audio_candidate(
    orig_title: &str,
    orig_artist: &str,
    orig_dur: f64,
    cand_title: &str,
    cand_channel: &str,
    cand_dur: f64,
) -> i32 {
    let t_low = orig_title.trim().to_ascii_lowercase();
    let ct_low = cand_title.to_ascii_lowercase();
    let ch_low = cand_channel.to_ascii_lowercase();
    let combined = format!("{ct_low} {ch_low}");

    let title_words: Vec<&str> = t_low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let ct_words: Vec<&str> = ct_low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if title_words.is_empty() || !title_words.iter().all(|w| ct_words.contains(w)) {
        return -100;
    }

    let mut score = 30i32;
    if ct_low.contains(&t_low) {
        score += 10;
    }
    let artists: Vec<String> = orig_artist
        .split([',', '&'])
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect();
    let comb_norm = combined.replace('$', "s");
    if let Some(lead) = artists.first() {
        let lead_norm = lead.replace('$', "s");
        if !combined.contains(lead.as_str()) && !comb_norm.contains(&lead_norm) {
            return -100;
        }
    }
    let mut artist_hits = 0i32;
    for a in &artists {
        let a_norm = a.replace('$', "s");
        if combined.contains(a.as_str()) || comb_norm.contains(&a_norm) {
            artist_hits += 1;
        }
    }
    score += artist_hits * 22;

    // Penalize unrelated words in candidate title (e.g. "Doja Cat - URRRGE") so another song
    // by a featured artist never masquerades as the requested track.
    let mut allowed_words: std::collections::HashSet<String> = title_words
        .iter()
        .map(|w| (*w).to_string())
        .collect();
    for a in &artists {
        for w in a.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
            allowed_words.insert(w.replace('$', "s"));
            allowed_words.insert(w.to_string());
        }
    }
    for filler in [
        "official", "audio", "lyric", "lyrics", "video", "music", "visualizer",
        "ft", "feat", "featuring", "with", "prod", "by", "hq", "hd", "explicit",
        "clean", "full", "song", "version", "album", "the", "x",
    ] {
        allowed_words.insert(filler.to_string());
    }
    let extra_words = ct_words
        .iter()
        .filter(|w| !allowed_words.contains(**w) && !allowed_words.contains(&w.replace('$', "s")))
        .count();
    if extra_words > 0 {
        score -= (extra_words as i32) * 35;
    }

    if ct_low.contains("official audio") || ct_low.contains("(audio)") || ct_low.contains("[audio]") {
        score += 18;
    } else if ct_low.contains("audio") || ct_low.contains("lyrics") {
        score += 10;
    }
    if ct_low.contains("official video") || ct_low.contains("music video") {
        score -= 8;
    }

    for bad in [
        "slowed",
        "reverb",
        "sped up",
        "nightcore",
        "karaoke",
        "instrumental",
        "cover",
        "remix",
        "reaction",
        "type beat",
        "8d",
        "live",
    ] {
        let hit = if bad.contains(' ') {
            ct_low.contains(bad)
        } else {
            ct_words.contains(&bad)
        };
        if !t_low.contains(bad) && hit {
            score -= 60;
        }
    }

    if orig_dur > 10.0 && cand_dur > 10.0 {
        let diff = (cand_dur - orig_dur).abs();
        if diff <= 3.0 {
            score += 28;
        } else if diff <= 8.0 {
            score += 16;
        } else if diff <= 20.0 {
            score += 4;
        } else if diff > 35.0 {
            score -= 22;
        }
    }
    score
}

fn now_secs() -> u64 {
    now_ms() / 1000
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct ArtistBioDiskEntry {
    detail: ArtistDetailData,
    fetched_at_secs: u64,
}

struct ArtistBioDiskCache {
    path: std::path::PathBuf,
    loaded: bool,
    entries: HashMap<String, ArtistBioDiskEntry>,
}

impl ArtistBioDiskCache {
    fn new(path: std::path::PathBuf) -> Self {
        Self {
            path,
            loaded: false,
            entries: HashMap::new(),
        }
    }

    fn load_from_json_str(&mut self, raw: Option<&str>, now_s: u64) {
        self.loaded = true;
        if let Some(txt) = raw {
            if let Ok(map) = serde_json::from_str::<HashMap<String, ArtistBioDiskEntry>>(txt) {
                self.entries = map;
                self.prune(now_s, ARTIST_BIO_CACHE_MAX_ENTRIES);
            }
        }
    }

    fn get(&mut self, key: &str, now_s: u64) -> Option<ArtistDetailData> {
        let is_expired = self
            .entries
            .get(key)
            .map(|e| now_s.saturating_sub(e.fetched_at_secs) >= ARTIST_BIO_CACHE_TTL_SECS)?;
        if is_expired {
            self.entries.remove(key);
            return None;
        }
        self.entries
            .get(key)
            .filter(|e| !e.detail.top_songs.is_empty() || !e.detail.description.is_empty())
            .map(|e| e.detail.clone())
    }

    fn put_and_serialize(
        &mut self,
        keys: &[String],
        detail: ArtistDetailData,
        now_s: u64,
        max_entries: usize,
    ) -> Option<(std::path::PathBuf, Vec<u8>)> {
        let mut inserted = false;
        for k in keys {
            if k.is_empty() {
                continue;
            }
            self.entries.insert(
                k.clone(),
                ArtistBioDiskEntry {
                    detail: detail.clone(),
                    fetched_at_secs: now_s,
                },
            );
            inserted = true;
        }
        if !inserted {
            return None;
        }
        self.prune(now_s, max_entries);
        let bytes = serde_json::to_vec(&self.entries).ok()?;
        Some((self.path.clone(), bytes))
    }

    fn prune(&mut self, now_s: u64, max_entries: usize) {
        self.entries
            .retain(|_, e| now_s.saturating_sub(e.fetched_at_secs) < ARTIST_BIO_CACHE_TTL_SECS);
        if self.entries.len() > max_entries {
            let mut by_age: Vec<(u64, String)> = self
                .entries
                .iter()
                .map(|(k, v)| (v.fetched_at_secs, k.clone()))
                .collect();
            by_age.sort();
            let to_drop = self.entries.len() - max_entries;
            for (_, k) in by_age.into_iter().take(to_drop) {
                self.entries.remove(&k);
            }
        }
    }
}

fn write_artist_bio_cache_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let gz_path = path.with_extension("json.gz");
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(bytes)?;
    let gz_bytes = enc.finish()?;
    let tmp = path.with_extension("json.gz.tmp");
    std::fs::write(&tmp, gz_bytes)?;
    if std::fs::rename(&tmp, &gz_path).is_err() {
        std::fs::copy(&tmp, &gz_path)?;
        let _ = std::fs::remove_file(&tmp);
    }
    // Remove legacy uncompressed file once the compressed copy is safely on disk.
    if path != gz_path && path.exists() {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

fn read_artist_bio_cache_str(path: &std::path::Path) -> Option<String> {
    use flate2::read::GzDecoder;
    use std::io::Read;
    let gz_path = path.with_extension("json.gz");
    if let Ok(gz_bytes) = std::fs::read(&gz_path) {
        let mut dec = GzDecoder::new(&gz_bytes[..]);
        let mut out = String::new();
        if dec.read_to_string(&mut out).is_ok() {
            return Some(out);
        }
    }
    std::fs::read_to_string(path).ok()
}

pub struct YouTubeEngine {
    pub client: reqwest::Client,
    store: Arc<Store>,
    decipher: Arc<JsDecipherWorker>,
    stream_cache: Mutex<HashMap<String, CachedStream>>,
    search_cache: Mutex<HashMap<String, (Vec<Track>, u64)>>,
    full_search_cache: Mutex<HashMap<String, (FullSearchResults, u64)>>,
    suggest_cache: Mutex<HashMap<String, ((Vec<String>, Vec<SearchPreviewItem>), u64)>>,
    artist_cache: Mutex<HashMap<String, (ArtistDetailData, u64)>>,
    artist_disk_cache: Mutex<ArtistBioDiskCache>,
    artist_disk_write_lock: Arc<Mutex<()>>,
    visitor_data: tokio::sync::Mutex<Option<(String, u64, u64)>>,
    visitor_gen: AtomicU64,
    last_auth_fail: Mutex<Option<(String, u64)>>,
    cooldown: Mutex<YtCooldown>,
    inflight: Arc<Mutex<InflightMap>>,
    client_health: Mutex<[ClientHealth; 5]>,
    last_resolved_client: Mutex<HashMap<String, usize>>,
}

impl YouTubeEngine {
    pub fn new(client: reqwest::Client, store: Arc<Store>) -> Arc<Self> {
        let decipher = JsDecipherWorker::spawn(client.clone(), store.clone());
        let bio_cache_path = store.data_dir.join("cache").join("artist_bios.json");
        Arc::new(Self {
            client,
            store,
            decipher,
            stream_cache: Mutex::new(HashMap::new()),
            search_cache: Mutex::new(HashMap::new()),
            full_search_cache: Mutex::new(HashMap::new()),
            suggest_cache: Mutex::new(HashMap::new()),
            artist_cache: Mutex::new(HashMap::new()),
            artist_disk_cache: Mutex::new(ArtistBioDiskCache::new(bio_cache_path)),
            artist_disk_write_lock: Arc::new(Mutex::new(())),
            visitor_data: tokio::sync::Mutex::new(None),
            visitor_gen: AtomicU64::new(1),
            last_auth_fail: Mutex::new(None),
            cooldown: Mutex::new(YtCooldown::default()),
            inflight: Arc::new(Mutex::new(HashMap::new())),
            client_health: Mutex::new(default_client_health()),
            last_resolved_client: Mutex::new(HashMap::new()),
        })
    }

    fn note_client_ok(&self, idx: usize, elapsed_ms: u64) {
        let mut g = self.client_health.lock().unwrap();
        if let Some(h) = g.get_mut(idx) {
            h.consecutive_fails = 0;
            h.cooldown_until_ms = 0;
            let sample = (elapsed_ms as f32).clamp(40.0, 2500.0);
            h.ewma_ms = h.ewma_ms * 0.65 + sample * 0.35;
        }
    }

    fn note_client_fail(&self, idx: usize, err: &str) {
        let mut g = self.client_health.lock().unwrap();
        if let Some(h) = g.get_mut(idx) {
            h.consecutive_fails = h.consecutive_fails.saturating_add(1);
            let threshold = if is_immediate_cooldown_err(err) { 1 } else { 2 };
            if h.consecutive_fails >= threshold && should_cooldown_client_err(err) {
                h.cooldown_until_ms = now_ms() + CLIENT_FAIL_COOLDOWN_MS;
            }
        }
    }

    fn bump_visitor_data(&self) {
        self.visitor_gen.fetch_add(1, Ordering::Relaxed);
    }

    /// Called when AudioEngine fails to probe/decode a resolved stream (e.g. HTTP 401/403):
    /// invalidates the cached stream, rotates visitorData on auth errors (escaping poisoned
    /// session/experiment buckets like 52227522), flushes sibling cached streams if two distinct
    /// tracks hit 401/403 within 60s, and records client health for the failing InnerTube client.
    pub fn note_playback_error(&self, youtube_id: &str, err: &str) {
        self.invalidate_cache(youtube_id);
        if is_auth_status_err(err) {
            self.bump_visitor_data();
            let flush_all = {
                let mut prev = self.last_auth_fail.lock().unwrap();
                should_flush_stream_cache_on_auth(&mut prev, youtube_id, now_ms())
            };
            if flush_all {
                self.stream_cache.lock().unwrap().clear();
            }
        }
        let client_idx = self.last_resolved_client.lock().unwrap().remove(youtube_id);
        if let Some(idx) = client_idx {
            let reason = format!("playback error: {err}");
            self.note_client_fail(idx, &reason);
            if let Some(cfg) = CLIENTS.get(idx) {
                self.store.record_health(cfg.name, false, 0, Some(reason));
            }
        }
    }

    /// Pre-warms YouTube TLS/HTTP2 pool & visitorData on startup so VISIONOS resolves
    /// the very first track with zero extra RTT (Boa/base.js stay 100% lazy until needed).
    pub fn warmup(self: &Arc<Self>, runtime: &tokio::runtime::Handle) {
        let yt1 = self.clone();
        runtime.spawn(async move {
            let _ = yt1.get_visitor_data().await;
        });
    }

    /// Synchronous zero-allocation-free cache lookup including the primed 64 KiB chunk 0.
    pub fn get_cached_stream(&self, youtube_id: &str) -> Option<ResolvedAudio> {
        let now = now_ms();
        let mut g = self.stream_cache.lock().unwrap();
        if let Some(c) = g.get_mut(youtube_id) {
            if now + 60_000 < c.expires_ms {
                c.last_used_ms = now;
                return Some(c.audio.clone());
            }
        }
        None
    }

    pub fn is_cached_or_inflight(&self, youtube_id: &str) -> bool {
        let now = now_ms();
        {
            let g = self.stream_cache.lock().unwrap();
            if let Some(c) = g.get(youtube_id) {
                if now + 120_000 < c.expires_ms {
                    return true;
                }
            }
        }
        self.inflight.lock().unwrap().contains_key(youtube_id)
    }

    async fn get_visitor_data(&self) -> Option<String> {
        let mut guard = self.visitor_data.lock().await;
        let cur_gen = self.visitor_gen.load(Ordering::Relaxed);
        let now = now_ms();
        if let Some((ref vd, gen, fetched_at)) = *guard {
            if gen == cur_gen && now.saturating_sub(fetched_at) < VISITOR_DATA_TTL_MS {
                return Some(vd.clone());
            }
        }
        let url = format!("https://www.youtube.com/youtubei/v1/visitor_id?key={YTM_API_KEY}");
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                }
            }
        });
        if let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_secs(4),
            self.client.post(&url).json(&body).send(),
        )
        .await
        {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(vd) = val
                    .pointer("/responseContext/visitorData")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    let s = vd.to_string();
                    *guard = Some((s.clone(), cur_gen, now_ms()));
                    return Some(s);
                }
            }
        }
        None
    }

    pub fn invalidate_cache(&self, youtube_id: &str) {
        self.stream_cache.lock().unwrap().remove(youtube_id);
    }

    fn is_yt_cooling_down(&self) -> Option<u64> {
        let g = self.cooldown.lock().unwrap();
        let now = now_ms();
        if now < g.until_ms {
            Some(((g.until_ms - now) / 60000).max(1))
        } else {
            None
        }
    }

    fn note_rate_limit(&self, reason: &str) {
        if reason.to_ascii_lowercase().contains("try again later") {
            let mut g = self.cooldown.lock().unwrap();
            let mins = COOLDOWN_MINS[g.step.min(COOLDOWN_MINS.len() - 1)];
            g.until_ms = now_ms() + mins * 60 * 1000;
            g.step = (g.step + 1).min(COOLDOWN_MINS.len() - 1);
        }
    }

    fn clear_rate_limit(&self) {
        let mut g = self.cooldown.lock().unwrap();
        g.until_ms = 0;
        g.step = 0;
    }

    pub async fn resolve_stream(
        self: &Arc<Self>,
        youtube_id: &str,
        prefer_cached: bool,
    ) -> Result<ResolvedAudio, String> {
        if prefer_cached {
            if let Some(hit) = self.get_cached_stream(youtube_id) {
                return Ok(hit);
            }
            // Coalesce with any already-running prefetch/resolve for this exact video ID;
            // if that background task failed, fall through and resolve fresh instead of failing playback.
            let existing_rx = self.inflight.lock().unwrap().get(youtube_id).cloned();
            if let Some(mut rx) = existing_rx {
                if let Ok(val) = rx.wait_for(|v| v.is_some()).await {
                    if let Some(Ok(audio)) = val.clone() {
                        return Ok(audio);
                    }
                }
            }
        }

        let (tx, rx) = tokio::sync::watch::channel::<Option<Result<ResolvedAudio, String>>>(None);
        let existing_other = {
            let mut inf = self.inflight.lock().unwrap();
            if prefer_cached {
                if let Some(other_rx) = inf.get(youtube_id).cloned() {
                    Some(other_rx)
                } else {
                    inf.insert(youtube_id.to_string(), rx);
                    None
                }
            } else {
                inf.insert(youtube_id.to_string(), rx);
                None
            }
        };
        if let Some(mut other_rx) = existing_other {
            if let Ok(val) = other_rx.wait_for(|v| v.is_some()).await {
                if let Some(res) = val.clone() {
                    return res;
                }
            }
            // Previous in-flight task was cancelled without sending; register ours cleanly
            let (tx2, rx2) = tokio::sync::watch::channel::<Option<Result<ResolvedAudio, String>>>(None);
            self.inflight.lock().unwrap().insert(youtube_id.to_string(), rx2);
            let _guard = InflightGuard {
                map: self.inflight.clone(),
                key: youtube_id.to_string(),
            };
            let result = self.resolve_stream_fresh(youtube_id).await;
            let _ = tx2.send(Some(result.clone()));
            return result;
        }
        let _guard = InflightGuard {
            map: self.inflight.clone(),
            key: youtube_id.to_string(),
        };

        let result = self.resolve_stream_fresh(youtube_id).await;
        let _ = tx.send(Some(result.clone()));
        result
    }

    async fn resolve_stream_fresh(self: &Arc<Self>, youtube_id: &str) -> Result<ResolvedAudio, String> {
        if self.is_yt_cooling_down().is_none() {
            let ordered = {
                let g = self.client_health.lock().unwrap();
                rank_healthy_clients(&*g, now_ms())
            };
            let mut set: JoinSet<(bool, Option<(Option<usize>, ResolvedAudio)>, Option<String>)> =
                JoinSet::new();
            let mut direct_remaining = ordered.len();
            let mut best_err: Option<String> = None;

            // Adaptive race: fire the top 2 healthiest/fastest clients (VISIONOS + backup)
            // immediately at t = 0ms; stagger remaining backups to 260ms so dead/cliffed clients aren't spammed.
            for (rank, idx) in ordered.into_iter().enumerate() {
                let cfg = CLIENTS[idx];
                let yt = self.clone();
                let vid = youtube_id.to_string();
                let delay_ms = if rank < 2 { 0 } else { 260 };
                set.spawn(async move {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    let t0 = Instant::now();
                    // VISIONOS draws ~25-30% of fresh visitorData tokens into cliffed experiment
                    // buckets (e.g. fexp=52227522). On auth/session failure, rotate visitorData and
                    // retry once in-place so playback self-heals without falling back to dead clients.
                    let max_tries = if cfg.name == "VISIONOS" { 2 } else { 1 };
                    let mut last_err = String::new();
                    for try_idx in 0..max_tries {
                        match yt.resolve_client(&vid, &cfg).await {
                            Ok(mut audio) => {
                                match yt
                                    .probe_and_prime(&audio.url, &audio.user_agent, audio.total_len)
                                    .await
                                {
                                    Ok((chunk0, total_len)) => {
                                        let ms = t0.elapsed().as_millis() as u64;
                                        yt.clear_rate_limit();
                                        yt.note_client_ok(idx, ms);
                                        yt.store.record_health(cfg.name, true, ms, None);
                                        audio.initial_chunk = Some(chunk0);
                                        audio.total_len = total_len.or(audio.total_len);
                                        return (true, Some((Some(idx), audio)), None);
                                    }
                                    Err(e) => {
                                        if is_auth_status_err(&e) {
                                            yt.bump_visitor_data();
                                        }
                                        last_err = e;
                                        if try_idx + 1 < max_tries && is_session_refresh_err(&last_err) {
                                            continue;
                                        }
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                yt.note_rate_limit(&e);
                                last_err = e;
                                if try_idx + 1 < max_tries && is_session_refresh_err(&last_err) {
                                    continue;
                                }
                                break;
                            }
                        }
                    }
                    yt.note_client_fail(idx, &last_err);
                    yt.store.record_health(
                        cfg.name,
                        false,
                        t0.elapsed().as_millis() as u64,
                        Some(last_err.clone()),
                    );
                    (true, None, (!last_err.is_empty()).then_some(last_err))
                });
            }

            // Stagger mirror race behind direct InnerTube clients (only fires if direct stalls >950ms)
            {
                let yt = self.clone();
                let vid = youtube_id.to_string();
                set.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(950)).await;
                    if let Some(mut mirror) = resolve_from_mirrors(&yt.client, &yt.store, &vid).await {
                        if let Ok((chunk0, total_len)) =
                            yt.probe_and_prime(&mirror.url, &mirror.user_agent, mirror.total_len).await
                        {
                            mirror.initial_chunk = Some(chunk0);
                            mirror.total_len = total_len.or(mirror.total_len);
                            return (false, Some((None, mirror)), None);
                        }
                    }
                    (false, None, None)
                });
            }

            while let Some(res) = set.join_next().await {
                if let Ok((is_direct, maybe_audio, err_opt)) = res {
                    if let Some((client_idx, audio)) = maybe_audio {
                        set.abort_all();
                        if let Some(idx) = client_idx {
                            let mut last = self.last_resolved_client.lock().unwrap();
                            if last.len() > 256 {
                                last.clear();
                            }
                            last.insert(youtube_id.to_string(), idx);
                        }
                        self.cache_audio(youtube_id, audio.clone());
                        return Ok(audio);
                    }
                    if let Some(e) = err_opt {
                        let e_low = e.to_ascii_lowercase();
                        let better = best_err.as_deref().is_none_or(|prev| {
                            let prev_low = prev.to_ascii_lowercase();
                            e_low.contains("age") && !prev_low.contains("age")
                        });
                        if better {
                            best_err = Some(e);
                        }
                    }
                    if is_direct {
                        direct_remaining = direct_remaining.saturating_sub(1);
                        if direct_remaining == 0 {
                            // All direct clients finished & failed: skip mirror sleep and fall through now
                            set.abort_all();
                            break;
                        }
                    }
                }
            }

            if let Some(mut mirror) = resolve_from_mirrors(&self.client, &self.store, youtube_id).await {
                if let Ok((chunk0, total_len)) =
                    self.probe_and_prime(&mirror.url, &mirror.user_agent, mirror.total_len).await
                {
                    mirror.initial_chunk = Some(chunk0);
                    mirror.total_len = total_len.or(mirror.total_len);
                    self.cache_audio(youtube_id, mirror.clone());
                    return Ok(mirror);
                }
            }

            if let Some(m) = self.is_yt_cooling_down() {
                return Err(format!("YouTube rate-limited ({m} min cooldown); mirrors unavailable"));
            }
            return Err(match best_err {
                Some(reason) => format!("No playable M4A/audio stream found ({reason})"),
                None => "No playable M4A/audio stream found".into(),
            });
        }

        if let Some(mut mirror) = resolve_from_mirrors(&self.client, &self.store, youtube_id).await {
            if let Ok((chunk0, total_len)) =
                self.probe_and_prime(&mirror.url, &mirror.user_agent, mirror.total_len).await
            {
                mirror.initial_chunk = Some(chunk0);
                mirror.total_len = total_len.or(mirror.total_len);
                self.cache_audio(youtube_id, mirror.clone());
                return Ok(mirror);
            }
        }

        if let Some(m) = self.is_yt_cooling_down() {
            Err(format!("YouTube rate-limited ({m} min cooldown); mirrors unavailable"))
        } else {
            Err("No playable M4A/audio stream found".into())
        }
    }

    /// Fallback for age-restricted or unplayable primary video IDs: searches regular YouTube
    /// for a matching audio/lyrics upload with the same title, artist, and duration, probes
    /// the top matches, caches the winner under `failed_id`, and returns it.
    pub async fn resolve_alternate_stream(
        self: &Arc<Self>,
        failed_id: &str,
        title: &str,
        artist: &str,
        target_dur: f64,
    ) -> Option<ResolvedAudio> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return None;
        }
        let clean_artist = artist.replace(',', " ");
        let query = format!("{clean_title} {} audio", clean_artist.trim())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let url = format!("https://www.youtube.com/youtubei/v1/search?key={YTM_API_KEY}");
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                }
            },
            "query": query
        });
        let resp = tokio::time::timeout(
            Duration::from_secs(5),
            self.client.post(&url).json(&body).send(),
        )
        .await
        .ok()?
        .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let data: Value = resp.json().await.ok()?;
        let mut raw_cands: Vec<(String, String, String, f64)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        collect_yt_video_renderers(&data, &mut seen, &mut raw_cands, 14);

        let mut scored: Vec<(i32, String)> = raw_cands
            .into_iter()
            .filter(|(vid, _, _, _)| vid != failed_id)
            .filter_map(|(vid, c_title, c_channel, c_dur)| {
                let s = score_alt_audio_candidate(
                    clean_title,
                    artist,
                    target_dur,
                    &c_title,
                    &c_channel,
                    c_dur,
                );
                (s >= 25).then_some((s, vid))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));

        for (_, cand_id) in scored.into_iter().take(4) {
            if let Ok(mut audio) = self.resolve_stream_fresh(&cand_id).await {
                audio.source = format!("{} (alt audio)", audio.source);
                self.cache_audio(failed_id, audio.clone());
                return Some(audio);
            }
        }
        None
    }

    pub fn prefetch_in_background(
        self: &Arc<Self>,
        youtube_id: String,
        runtime: &tokio::runtime::Handle,
        delay_ms: u64,
    ) {
        if self.is_cached_or_inflight(&youtube_id) {
            return;
        }
        // Keep at most 3 concurrent background prefetches so active streams never lose bandwidth
        if self.inflight.lock().unwrap().len() >= 3 {
            return;
        }
        let yt = self.clone();
        runtime.spawn(async move {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            if yt.is_cached_or_inflight(&youtube_id) {
                return;
            }
            let _ = yt.resolve_stream(&youtube_id, true).await;
        });
    }

    fn cache_audio(&self, youtube_id: &str, audio: ResolvedAudio) {
        // Keep the primed 64 KiB initial_chunk in LRU cache so prefetched/next/recent songs start in <10ms!
        let now = now_ms();
        let mut expires_ms = now + 4 * 3600 * 1000;
        if let Ok(u) = reqwest::Url::parse(&audio.url) {
            for (k, v) in u.query_pairs() {
                if k == "expire" {
                    if let Ok(sec) = v.parse::<u64>() {
                        expires_ms = sec * 1000;
                    }
                }
            }
        }
        let mut g = self.stream_cache.lock().unwrap();
        insert_stream_lru(&mut g, youtube_id, audio, expires_ms, now, STREAM_CACHE_MAX);
    }

    async fn probe_and_prime(
        &self,
        url: &str,
        ua: &str,
        expected_len: Option<u64>,
    ) -> Result<(Vec<u8>, Option<u64>), String> {
        let range_hdr = format!("bytes=0-{}", PROBE_CHUNK_BYTES - 1);
        let host = extract_host(url).to_string();

        // Always verify chunk 1 (when >64 KiB) AND a full 64 KiB range near EOF (or at 1.5 MiB)
        // IN PARALLEL with chunk 0 for every client so GVS 401/403-cliffed streams are rejected
        // immediately before reaching Symphonia, with zero extra RTT on working clients.
        // Chunk 1 bytes are appended to initial_chunk when contiguous 206, eliminating a network
        // round trip when AudioEngine opens the stream.
        struct AbortOnDrop<T>(Option<tokio::task::JoinHandle<T>>);
        impl<T> Drop for AbortOnDrop<T> {
            fn drop(&mut self) {
                if let Some(h) = self.0.take() {
                    h.abort();
                }
            }
        }
        let need_chunk1 = expected_len.map_or(true, |len| len > PROBE_CHUNK_BYTES as u64);
        let mut chunk1_guard = if need_chunk1 {
            let c1_client = self.client.clone();
            let c1_url = url.to_string();
            let c1_ua = ua.to_string();
            let c1_host = host.clone();
            let c1_hdr = format!("bytes={PROBE_CHUNK_BYTES}-{}", PROBE_CHUNK_BYTES * 2 - 1);
            AbortOnDrop(Some(tokio::spawn(async move {
                let resp = tokio::time::timeout(
                    Duration::from_secs(5),
                    c1_client
                        .get(&c1_url)
                        .header(reqwest::header::USER_AGENT, &c1_ua)
                        .header(reqwest::header::RANGE, &c1_hdr)
                        .send(),
                )
                .await
                .map_err(|_| "chunk 1 timeout".to_string())?
                .map_err(|e| format!("chunk 1 err: {e}"))?;

                let status = resp.status();
                if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                    return Ok(None);
                }
                if !status.is_success() {
                    return Err(format!("chunk 1 HTTP {} (host {c1_host})", status.as_u16()));
                }
                let ct = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ct.contains("text/html") {
                    return Err("HTML response on chunk 1".into());
                }
                if status != reqwest::StatusCode::PARTIAL_CONTENT {
                    return Ok(None);
                }
                let body = tokio::time::timeout(Duration::from_secs(5), resp.bytes())
                    .await
                    .map_err(|_| "chunk 1 body timeout".to_string())?
                    .map_err(|e| format!("chunk 1 body err: {e}"))?;
                if body.is_empty() || body.len() > PROBE_CHUNK_BYTES {
                    return Ok(None);
                }
                Ok(Some(body.to_vec()))
            })))
        } else {
            AbortOnDrop(None)
        };
        let tail_spec = tail_probe_range(expected_len);
        let mut tail_guard = if let Some((ref tail_hdr, _)) = tail_spec {
            let tail_client = self.client.clone();
            let tail_url = url.to_string();
            let tail_ua = ua.to_string();
            let tail_host = host.clone();
            let tail_hdr = tail_hdr.clone();
            AbortOnDrop(Some(tokio::spawn(async move {
                let resp = tokio::time::timeout(
                    Duration::from_secs(5),
                    tail_client
                        .get(&tail_url)
                        .header(reqwest::header::USER_AGENT, &tail_ua)
                        .header(reqwest::header::RANGE, &tail_hdr)
                        .send(),
                )
                .await
                .map_err(|_| "tail range probe timeout".to_string())?
                .map_err(|e| format!("tail range probe err: {e}"))?;

                let status = resp.status();
                if !status.is_success() {
                    return Err(format!(
                        "HTTP {} past 1 MiB boundary (host {tail_host})",
                        status.as_u16()
                    ));
                }
                let ct = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ct.contains("text/html") {
                    return Err("HTML response past 1 MiB boundary".into());
                }
                let body = tokio::time::timeout(Duration::from_secs(5), resp.bytes())
                    .await
                    .map_err(|_| "tail range probe body timeout".to_string())?
                    .map_err(|e| format!("tail range probe body err: {e}"))?;
                if body.is_empty() {
                    return Err("empty response past 1 MiB boundary".into());
                }
                Ok(())
            })))
        } else {
            AbortOnDrop(None)
        };

        let resp_res = tokio::time::timeout(
            Duration::from_secs(5),
            self.client
                .get(url)
                .header(reqwest::header::USER_AGENT, ua)
                .header(reqwest::header::RANGE, &range_hdr)
                .send(),
        )
        .await;

        let mut resp = match resp_res {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => return Err(format!("chunk 0 err: {e}")),
            Err(_) => return Err("chunk 0 timeout".to_string()),
        };

        if !resp.status().is_success() {
            return Err(format!(
                "chunk 0 HTTP {} (host {host})",
                resp.status().as_u16()
            ));
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ct.contains("text/html") {
            return Err("HTML response on stream URL".into());
        }
        let mut total_len = None;
        if let Some(cr) = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some((_, tot)) = cr.split_once('/') {
                total_len = tot.trim().parse::<u64>().ok();
            }
        } else if resp.status() == reqwest::StatusCode::OK {
            total_len = resp.content_length();
        }

        // Stream chunk 0 incrementally and cap at PROBE_CHUNK_BYTES if server returned 200 OK full body
        let mut bytes = Vec::with_capacity(PROBE_CHUNK_BYTES);
        let is_full_ok = resp.status() == reqwest::StatusCode::OK;
        while let Some(piece) = resp.chunk().await.map_err(|e| e.to_string())? {
            bytes.extend_from_slice(&piece);
            if is_full_ok && bytes.len() >= PROBE_CHUNK_BYTES {
                bytes.truncate(PROBE_CHUNK_BYTES);
                break;
            }
        }
        if bytes.is_empty() {
            return Err("empty chunk 0".into());
        }

        let effective_len = total_len.or(expected_len).unwrap_or(0);
        if bytes.len() == PROBE_CHUNK_BYTES && (effective_len == 0 || effective_len > PROBE_CHUNK_BYTES as u64) {
            if let Some(c1_task) = chunk1_guard.0.take() {
                match c1_task.await {
                    Ok(Ok(Some(c1_bytes))) => {
                        bytes.extend_from_slice(&c1_bytes);
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Err("chunk 1 probe cancelled".to_string()),
                }
            }
        } else {
            drop(chunk1_guard);
        }
        let tail_required_min = tail_spec.as_ref().map(|(_, min_len)| *min_len).unwrap_or(u64::MAX);
        if effective_len >= tail_required_min {
            if let Some(tail_task) = tail_guard.0.take() {
                match tail_task.await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => return Err(e),
                    Err(_) => return Err("tail range probe cancelled".to_string()),
                }
            }
        } else if expected_len.is_none() && effective_len > CLIFF_VERIFY_MIN_LEN {
            // Track length wasn't known up front and is between 1.06 MiB and 1.56 MiB:
            // verify the actual last 64 KiB of the stream cleanly before accepting it.
            drop(tail_guard);
            if let Some((fb_hdr, _)) = tail_probe_range(Some(effective_len)) {
                let fb_resp = tokio::time::timeout(
                    Duration::from_secs(5),
                    self.client
                        .get(url)
                        .header(reqwest::header::USER_AGENT, ua)
                        .header(reqwest::header::RANGE, &fb_hdr)
                        .send(),
                )
                .await
                .map_err(|_| "tail range probe timeout".to_string())?
                .map_err(|e| format!("tail range probe err: {e}"))?;
                if !fb_resp.status().is_success() {
                    return Err(format!(
                        "HTTP {} past 1 MiB boundary (host {host})",
                        fb_resp.status().as_u16()
                    ));
                }
            }
        }

        Ok((bytes, total_len.or(expected_len)))
    }

    async fn resolve_client(
        &self,
        youtube_id: &str,
        cfg: &ClientCfg,
    ) -> Result<ResolvedAudio, String> {
        let vd = if cfg.name == "VISIONOS" || cfg.name == "TVHTML5" {
            self.get_visitor_data().await
        } else {
            None
        };
        let mut client_obj = json!({
            "clientName": cfg.name,
            "clientVersion": cfg.version,
            "hl": "en",
            "gl": "US"
        });
        if let Some(ref visitor) = vd {
            client_obj["visitorData"] = json!(visitor);
        }
        if let Some(m) = cfg.device_make {
            client_obj["deviceMake"] = json!(m);
        }
        if let Some(m) = cfg.device_model {
            client_obj["deviceModel"] = json!(m);
        }
        if let Some(o) = cfg.os_name {
            client_obj["osName"] = json!(o);
        }
        if let Some(o) = cfg.os_version {
            client_obj["osVersion"] = json!(o);
        }
        if let Some(plat) = cfg.platform {
            client_obj["platform"] = json!(plat);
        }

        let body = json!({
            "context": { "client": client_obj },
            "videoId": youtube_id,
            "contentCheckOk": true,
            "racyCheckOk": true
        });
        let base_js_cache: Option<String> = None;

        let url = format!("https://www.youtube.com/youtubei/v1/player?key={YTM_API_KEY}&prettyPrint=false");
        let mut req = self
            .client
            .post(&url)
            .header(reqwest::header::USER_AGENT, cfg.ua)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("X-YouTube-Client-Name", cfg.id)
            .header("X-YouTube-Client-Version", cfg.version);
        if let Some(ref visitor) = vd {
            req = req.header("X-Goog-Visitor-Id", visitor);
        }
        let resp = tokio::time::timeout(Duration::from_secs(5), req.json(&body).send())
            .await
            .map_err(|_| "timeout".to_string())?
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let data: Value = resp.json().await.map_err(|e| e.to_string())?;

        let status = data
            .pointer("/playabilityStatus/status")
            .and_then(|v| v.as_str())
            .unwrap_or("UNKNOWN");
        if status != "OK" {
            let reason = data
                .pointer("/playabilityStatus/reason")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if cfg.name == "VISIONOS"
                && (status == "LOGIN_REQUIRED" || status == "UNPLAYABLE")
            {
                // Rotate visitorData on next attempt in case the cached session token expired.
                self.bump_visitor_data();
            }
            return Err(format!("{status}: {reason}"));
        }

        let formats = data
            .pointer("/streamingData/adaptiveFormats")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "no adaptiveFormats".to_string())?;

        let mut best_direct: Option<(u64, String, Option<u64>)> = None;
        let mut best_cipher: Option<(u64, String, Option<u64>)> = None;
        for f in formats {
            let mime = f.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
            if !is_playable_mp4_audio_mime(mime) {
                continue;
            }
            let bitrate = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
            let content_len = f.get("contentLength").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            });
            if let Some(u) = f.get("url").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                if best_direct.as_ref().map_or(true, |(b, _, _)| bitrate > *b) {
                    best_direct = Some((bitrate, u.to_string(), content_len));
                }
            } else if let Some(sc) = f
                .get("signatureCipher")
                .or_else(|| f.get("cipher"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                if best_cipher.as_ref().map_or(true, |(b, _, _)| bitrate > *b) {
                    best_cipher = Some((bitrate, sc.to_string(), content_len));
                }
            }
        }

        let (chosen_url, expected_len) = if let Some((_, u, clen)) = best_direct {
            (u, clen)
        } else if let Some((_, sc, clen)) = best_cipher {
            let mut raw_url = String::new();
            let mut s_val = None;
            let mut sp_val = "signature".to_string();
            for (k, v) in url_parse_pairs(&sc) {
                match k.as_str() {
                    "url" => raw_url = v,
                    "s" => s_val = Some(v),
                    "sp" => sp_val = v,
                    _ => {}
                }
            }
            if raw_url.is_empty() {
                return Err("missing cipher url".into());
            }
            let resolved_url = if let Some(s) = s_val {
                let js = if let Some(cached) = base_js_cache {
                    cached
                } else {
                    self.decipher.fetch_player_js().await?.0
                };
                let (dec_sig, _) = self.decipher.decipher_params(js, Some(s), None).await?;
                let sig = dec_sig.ok_or_else(|| "signature decipher failed".to_string())?;
                let sep = if raw_url.contains('?') { '&' } else { '?' };
                format!("{raw_url}{sep}{sp_val}={}", encode_query_val(&sig))
            } else {
                raw_url
            };
            (resolved_url, clen)
        } else {
            return Err("no direct mp4a audio stream".to_string());
        };

        let loudness_db = data
            .pointer("/playerConfig/audioConfig/loudnessDb")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        Ok(ResolvedAudio {
            url: chosen_url,
            user_agent: cfg.ua.to_string(),
            source: cfg.name.to_string(),
            loudness_db,
            initial_chunk: None,
            total_len: expected_len,
        })
    }

    pub async fn search_songs(self: &Arc<Self>, query: &str) -> Vec<Track> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        {
            let g = self.search_cache.lock().unwrap();
            if let Some((cached, at)) = g.get(&q) {
                if now_ms().saturating_sub(*at) < SEARCH_CACHE_TTL_MS && !cached.is_empty() {
                    return cached.clone();
                }
            }
        }

        let query_song = {
            let yt = self.clone();
            let q_clone = q.clone();
            async move {
                yt.run_ytm_search(&q_clone, Some("EgWKAQIIAWoKEAkQBRAKEAMQBA==")).await
            }
        };
        let query_any = {
            let yt = self.clone();
            let q_clone = q.clone();
            async move {
                yt.run_ytm_search(&q_clone, None).await
            }
        };
        let (songs, any) = tokio::join!(query_song, query_any);
        let tracks = if !songs.is_empty() { songs } else { any };
        if !tracks.is_empty() {
            let mut g = self.search_cache.lock().unwrap();
            let now = now_ms();
            g.retain(|_, (_, at)| now.saturating_sub(*at) < SEARCH_CACHE_TTL_MS);
            if g.len() >= 8 {
                if let Some(oldest) = g.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) {
                    g.remove(&oldest);
                }
            }
            g.insert(q, (tracks.clone(), now));
            return tracks;
        }
        Vec::new()
    }

    /// Lightweight search tailored for bulk playlist imports (Spotify/CSV/TXT):
    /// hits the YTM Songs shelf first and only fires the unfiltered fallback when requested and empty.
    pub async fn search_songs_for_match(
        self: &Arc<Self>,
        query: &str,
        allow_any_fallback: bool,
    ) -> Vec<Track> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        {
            let g = self.search_cache.lock().unwrap();
            if let Some((cached, at)) = g.get(&q) {
                if now_ms().saturating_sub(*at) < SEARCH_CACHE_TTL_MS && !cached.is_empty() {
                    return cached.clone();
                }
            }
        }
        let mut tracks = self
            .run_ytm_search(&q, Some("EgWKAQIIAWoKEAkQBRAKEAMQBA=="))
            .await;
        if tracks.is_empty() && allow_any_fallback {
            tracks = self.run_ytm_search(&q, None).await;
        }
        if !tracks.is_empty() {
            let mut g = self.search_cache.lock().unwrap();
            let now = now_ms();
            g.retain(|_, (_, at)| now.saturating_sub(*at) < SEARCH_CACHE_TTL_MS);
            if g.len() >= 8 {
                if let Some(oldest) = g.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) {
                    g.remove(&oldest);
                }
            }
            g.insert(q, (tracks.clone(), now));
        }
        tracks
    }

    async fn run_ytm_search(&self, q: &str, params: Option<&str>) -> Vec<Track> {
        self.run_ytm_search_with_token(q, params).await.0
    }

    async fn run_ytm_search_raw(&self, q: &str, params: Option<&str>) -> Option<Value> {
        let mut body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            },
            "query": q,
        });
        if let Some(p) = params {
            body["params"] = json!(p);
        }
        let url = format!(
            "https://music.youtube.com/youtubei/v1/search?alt=json&key={YTM_API_KEY}"
        );
        let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_millis(3200),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        else {
            return None;
        };
        resp.json::<Value>().await.ok()
    }

    async fn run_ytm_search_with_token(&self, q: &str, params: Option<&str>) -> (Vec<Track>, Option<String>) {
        let Some(data) = self.run_ytm_search_raw(q, params).await else {
            return (Vec::new(), None);
        };
        (parse_ytm_search(&data), extract_search_continuation(&data))
    }

    async fn fetch_search_continuation_raw(&self, token: &str) -> Option<Value> {
        let tok = token.trim();
        if tok.is_empty() {
            return None;
        }
        let enc = encode_query_val(tok);
        let url = format!(
            "https://music.youtube.com/youtubei/v1/search?alt=json&key={YTM_API_KEY}&ctoken={enc}&continuation={enc}&type=next"
        );
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            },
            "continuation": tok
        });
        let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_millis(3500),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        else {
            return None;
        };
        resp.json::<Value>().await.ok()
    }

    pub async fn search_more_tracks(&self, token: &str) -> (Vec<Track>, Option<String>) {
        let tok = token.trim();
        if tok.is_empty() {
            return (Vec::new(), None);
        }
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            },
            "continuation": tok
        });
        let enc = encode_query_val(tok);
        let url = format!(
            "https://music.youtube.com/youtubei/v1/search?alt=json&key={YTM_API_KEY}&ctoken={enc}&continuation={enc}&type=next"
        );
        let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_millis(4000),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        else {
            return (Vec::new(), None);
        };
        let Ok(data) = resp.json::<Value>().await else {
            return (Vec::new(), None);
        };
        parse_ytm_continuation(&data)
    }

    pub async fn search_artist_more_songs(&self, artist: &str, token: Option<&str>) -> (Vec<Track>, Option<String>) {
        let (raw, next_tok) = if let Some(tok) = token {
            self.search_more_tracks(tok).await
        } else {
            self.run_ytm_search_with_token(artist, Some("EgWKAQIIAWoKEAkQBRAKEAMQBA==")).await
        };
        let filtered: Vec<Track> = raw
            .into_iter()
            .filter(|t| is_by_artist(t, artist))
            .collect();
        (filtered, next_tok)
    }

    pub async fn home_quick_picks(self: &Arc<Self>) -> Vec<Track> {
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            },
            "browseId": "FEmusic_home"
        });
        let url = format!("https://music.youtube.com/youtubei/v1/browse?alt=json&key={YTM_API_KEY}");
        if let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_secs(4),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        {
            if let Ok(data) = resp.json::<Value>().await {
                let sections = data
                    .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                for s in &sections {
                    if let Some(contents) = s
                        .pointer("/musicCarouselShelfRenderer/contents")
                        .and_then(|v| v.as_array())
                    {
                        let song_items: Vec<Value> = contents
                            .iter()
                            .filter(|x| x.get("musicResponsiveListItemRenderer").is_some())
                            .cloned()
                            .collect();
                        if song_items.len() >= 4 {
                            let parsed: Vec<Track> = parse_shelf_items(&song_items)
                                .into_iter()
                                .filter(|t| t.duration > 30.0 && t.duration <= 600.0)
                                .collect();
                            if !parsed.is_empty() {
                                return parsed;
                            }
                        }
                    }
                }
            }
        }
        // Strictly use YouTube Music's Songs filter so Quick Picks shows real tracks, not multi-hour compilations
        let mut tracks = self
            .run_ytm_search("trending music", Some("EgWKAQIIAWoKEAkQBRAKEAMQBA=="))
            .await;
        tracks.retain(|t| t.duration > 30.0 && t.duration <= 600.0);
        if tracks.is_empty() {
            tracks = self
                .run_ytm_search("popular songs", Some("EgWKAQIIAWoKEAkQBRAKEAMQBA=="))
                .await;
            tracks.retain(|t| t.duration > 30.0 && t.duration <= 600.0);
        }
        tracks
    }

    pub async fn similar_songs(&self, video_id: &str) -> Vec<Track> {
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20260617.01.00",
                    "hl": "en",
                    "gl": "US"
                },
                "user": {}
            },
            "videoId": video_id,
            "playlistId": format!("RDAMVM{video_id}"),
            "isAudioOnly": true
        });
        let url = format!("https://music.youtube.com/youtubei/v1/next?alt=json&key={YTM_API_KEY}");
        let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_secs(5),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        else {
            return Vec::new();
        };
        let Ok(data) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let items = data
            .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer/contents")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut tracks = Vec::new();
        let mut seen = HashSet::new();
        for it in items {
            let Some(v) = it.get("playlistPanelVideoRenderer") else {
                continue;
            };
            let vid = v.get("videoId").and_then(|s| s.as_str()).unwrap_or("");
            if vid.is_empty() || !seen.insert(vid.to_string()) {
                continue;
            }
            let title = v
                .pointer("/title/runs/0/text")
                .and_then(|s| s.as_str())
                .unwrap_or("Unknown Song")
                .to_string();
            let artist = v
                .pointer("/longBylineText/runs/0/text")
                .or_else(|| v.pointer("/shortBylineText/runs/0/text"))
                .and_then(|s| s.as_str())
                .unwrap_or("YouTube Artist")
                .to_string();
            let dur_txt = v
                .pointer("/lengthText/runs/0/text")
                .and_then(|s| s.as_str())
                .unwrap_or("");
            let duration = parse_mm_ss(dur_txt).unwrap_or(200.0);
            let thumb = v
                .pointer("/thumbnail/thumbnails")
                .and_then(|a| a.as_array())
                .and_then(|a| a.last())
                .and_then(|t| t.get("url"))
                .and_then(|u| u.as_str())
                .map(|s| crate::covers::upgrade_cover_url(s, 300))
                .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"));
            tracks.push(Track {
                id: format!("yt-{vid}"),
                title,
                artist,
                album: "YouTube Music".into(),
                duration,
                url: String::new(),
                cover_url: Some(thumb),
                is_local: Some(false),
                is_you_tube: Some(true),
                youtube_id: Some(vid.to_string()),
                genre: None,
                added_at: now_ms(),
            });
            if tracks.len() >= 25 {
                break;
            }
        }
        tracks
    }

    async fn ytm_post(&self, endpoint: &str, mut payload: Value, timeout_ms: u64) -> Option<Value> {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "context".to_string(),
                json!({
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": "1.20260617.01.00",
                        "hl": "en",
                        "gl": "US"
                    },
                    "user": {}
                }),
            );
        }
        let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?alt=json&key={YTM_API_KEY}");
        let resp = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&payload)
                .send(),
        )
        .await
        .ok()?
        .ok()?;
        resp.json::<Value>().await.ok()
    }

    pub async fn search_suggestions(self: &Arc<Self>, query: &str) -> Vec<String> {
        self.search_suggestions_rich(query).await.0
    }

    pub async fn search_suggestions_rich(
        self: &Arc<Self>,
        query: &str,
    ) -> (Vec<String>, Vec<SearchPreviewItem>) {
        let q = query.trim();
        if q.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let cache_key = q.to_ascii_lowercase();
        let now = now_ms();
        {
            let g = self.suggest_cache.lock().unwrap();
            if let Some((cached, at)) = g.get(&cache_key) {
                if now.saturating_sub(*at) < SUGGEST_CACHE_TTL_MS {
                    return cached.clone();
                }
            }
        }
        let Some(data) = self
            .ytm_post("music/get_search_suggestions", json!({ "input": q }), 2500)
            .await
        else {
            return (Vec::new(), Vec::new());
        };
        let parsed = parse_search_suggestions_rich(&data);
        if !parsed.0.is_empty() || !parsed.1.is_empty() {
            let mut g = self.suggest_cache.lock().unwrap();
            insert_ttl_lru(
                &mut g,
                cache_key,
                parsed.clone(),
                now,
                SUGGEST_CACHE_TTL_MS,
                SUGGEST_CACHE_MAX,
            );
        }
        parsed
    }

    pub async fn search_all(self: &Arc<Self>, query: &str) -> FullSearchResults {
        let q = query.trim().to_string();
        if q.is_empty() {
            return FullSearchResults::default();
        }
        let cache_key = q.to_ascii_lowercase();
        let now = now_ms();
        {
            let g = self.full_search_cache.lock().unwrap();
            if let Some((cached, at)) = g.get(&cache_key) {
                if now.saturating_sub(*at) < SEARCH_CACHE_TTL_MS {
                    return cached.clone();
                }
            }
        }
        let f_songs = self.run_ytm_search_with_token(&q, Some("EgWKAQIIAWoKEAkQBRAKEAMQBA=="));
        let f_unfiltered = self.run_ytm_search_raw(&q, None);
        let f_artists = self.search_artists_page(&q, None);
        let f_albums = self.search_albums_page(&q, None);
        let f_playlists = self.search_community_playlists_page(&q, None);
        let f_videos = self.run_ytm_search_with_token(&q, Some("EgWKAQIQAWoKEAkQBRAKEAMQBA=="));
        let (
            (songs_raw, songs_continuation),
            unfiltered_opt,
            (artists, artists_continuation),
            (albums, albums_continuation),
            playlists_res,
            (videos_raw, videos_continuation),
        ) = tokio::join!(f_songs, f_unfiltered, f_artists, f_albums, f_playlists, f_videos);
        let (top_result, did_you_mean, showing_results_for, fallback_songs, fallback_cont) =
            if let Some(ref data) = unfiltered_opt {
                let top = parse_top_result_card(data);
                let (dym, srf) = parse_spelling_suggestion(data);
                let fb_songs = parse_ytm_search(data);
                let fb_cont = extract_search_continuation(data);
                (top, dym, srf, fb_songs, fb_cont)
            } else {
                (None, None, None, Vec::new(), None)
            };
        let (songs_in, final_songs_cont) = if songs_raw.is_empty() {
            (fallback_songs, fallback_cont)
        } else {
            (songs_raw, songs_continuation)
        };
        let songs = dedupe_and_rank_search_tracks(&q, songs_in);
        let videos = dedupe_and_rank_search_tracks(&q, videos_raw);
        let (playlists, playlists_continuation) = playlists_res.unwrap_or_default();
        let res = FullSearchResults {
            top_result,
            did_you_mean,
            showing_results_for,
            songs,
            songs_continuation: final_songs_cont,
            artists,
            artists_continuation,
            albums,
            albums_continuation,
            playlists,
            playlists_continuation,
            videos,
            videos_continuation,
        };
        let has_any = res.top_result.is_some()
            || !res.songs.is_empty()
            || !res.artists.is_empty()
            || !res.albums.is_empty()
            || !res.playlists.is_empty()
            || !res.videos.is_empty();
        if has_any {
            let mut g = self.full_search_cache.lock().unwrap();
            insert_ttl_lru(
                &mut g,
                cache_key,
                res.clone(),
                now_ms(),
                SEARCH_CACHE_TTL_MS,
                FULL_SEARCH_CACHE_MAX,
            );
        }
        res
    }

    pub async fn search_artists(&self, query: &str) -> Vec<ArtistResult> {
        self.search_artists_page(query, None).await.0
    }

    pub async fn search_artists_page(
        &self,
        query: &str,
        continuation: Option<&str>,
    ) -> (Vec<ArtistResult>, Option<String>) {
        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            let Some(data) = self.fetch_search_continuation_raw(tok).await else {
                return (Vec::new(), None);
            };
            let (entries, next_tok) = extract_continuation_entries_and_token(&data);
            return (parse_artists_from_entries(&entries), next_tok);
        }
        let Some(data) = self
            .ytm_post(
                "search",
                json!({ "query": query.trim(), "params": "EgWKAQIgAWoKEAkQBRAKEAMQBA==" }),
                3200,
            )
            .await
        else {
            return (Vec::new(), None);
        };
        let entries = collect_search_entries(&data);
        let next_tok = extract_search_continuation(&data);
        (parse_artists_from_entries(&entries), next_tok)
    }

    pub async fn search_albums(&self, query: &str) -> Vec<AlbumResult> {
        self.search_albums_page(query, None).await.0
    }

    pub async fn search_albums_page(
        &self,
        query: &str,
        continuation: Option<&str>,
    ) -> (Vec<AlbumResult>, Option<String>) {
        if let Some(tok) = continuation.map(str::trim).filter(|s| !s.is_empty()) {
            let Some(data) = self.fetch_search_continuation_raw(tok).await else {
                return (Vec::new(), None);
            };
            let (entries, next_tok) = extract_continuation_entries_and_token(&data);
            return (parse_albums_from_entries(&entries), next_tok);
        }
        let Some(data) = self
            .ytm_post(
                "search",
                json!({ "query": query.trim(), "params": "EgWKAQIYAWoKEAkQBRAKEAMQBA==" }),
                3200,
            )
            .await
        else {
            return (Vec::new(), None);
        };
        let entries = collect_search_entries(&data);
        let next_tok = extract_search_continuation(&data);
        (parse_albums_from_entries(&entries), next_tok)
    }

    #[allow(dead_code)]
    pub async fn search_playlists(&self, query: &str) -> Vec<CommunityPlaylist> {
        self.search_community_playlists_page(query, None)
            .await
            .map(|(v, _)| v)
            .unwrap_or_default()
    }

    /// Searches YouTube Music community playlists with pagination support.
    /// Pass `continuation: None` for the first page, or `Some(token)` for subsequent pages.
    /// Returns `(playlists, next_continuation_token)`.
    pub async fn search_community_playlists_page(
        &self,
        query: &str,
        continuation: Option<&str>,
    ) -> Result<(Vec<CommunityPlaylist>, Option<String>), String> {
        let cont_tok = continuation.map(str::trim).filter(|s| !s.is_empty());
        let (url, body, is_cont) = if let Some(tok) = cont_tok {
            let enc = encode_query_val(tok);
            let url = format!(
                "https://music.youtube.com/youtubei/v1/search?alt=json&key={YTM_API_KEY}&ctoken={enc}&continuation={enc}&type=next"
            );
            let body = json!({
                "context": {
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": "1.20260617.01.00",
                        "hl": "en",
                        "gl": "US"
                    },
                    "user": {}
                },
                "continuation": tok
            });
            (url, body, true)
        } else {
            let q = query.trim();
            if q.is_empty() {
                return Ok((Vec::new(), None));
            }
            let url = format!(
                "https://music.youtube.com/youtubei/v1/search?alt=json&key={YTM_API_KEY}"
            );
            let body = json!({
                "context": {
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": "1.20260617.01.00",
                        "hl": "en",
                        "gl": "US"
                    },
                    "user": {}
                },
                "query": q,
                "params": "EgWKAQIoAWoKEAkQBRAKEAMQBA=="
            });
            (url, body, false)
        };

        let resp = tokio::time::timeout(
            Duration::from_millis(4000),
            self.client
                .post(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/")
                .json(&body)
                .send(),
        )
        .await
        .map_err(|_| "Community playlist search timed out".to_string())?
        .map_err(|e| format!("Community playlist search failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Community playlist search HTTP {}",
                resp.status().as_u16()
            ));
        }
        let data = resp
            .json::<Value>()
            .await
            .map_err(|e| format!("Invalid community playlist search JSON: {e}"))?;
        Ok(parse_community_playlists_page_response(&data, is_cont))
    }

    pub async fn fetch_playlist_tracks(&self, id_or_url: &str) -> Vec<Track> {
        let clean = extract_playlist_id(id_or_url);
        if clean.is_empty() {
            return Vec::new();
        }
        let browse_id = if clean.starts_with("VL") || clean.starts_with("MP") || clean.starts_with("FE") {
            clean
        } else {
            format!("VL{clean}")
        };
        let Some(data) = self
            .ytm_post("browse", json!({ "browseId": browse_id }), 4500)
            .await
        else {
            return Vec::new();
        };
        let mut items = Vec::new();
        let sections = data
            .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents")
            .or_else(|| {
                data.pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
            })
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for s in sections {
            if let Some(arr) = s
                .pointer("/musicPlaylistShelfRenderer/contents")
                .or_else(|| s.pointer("/musicShelfRenderer/contents"))
                .and_then(|v| v.as_array())
            {
                items.extend(arr.iter().cloned());
            }
        }
        parse_shelf_items(&items)
    }

    pub async fn fetch_artist_top_songs(self: &Arc<Self>, artist_name: &str) -> Vec<Track> {
        self.fetch_artist_detail_with_id(artist_name, None)
            .await
            .top_songs
    }

    #[allow(dead_code)]
    pub async fn fetch_artist_detail(self: &Arc<Self>, artist_name: &str) -> ArtistDetailData {
        self.fetch_artist_detail_with_id(artist_name, None).await
    }

    async fn ensure_artist_disk_cache_loaded(&self) {
        let path_opt = {
            let guard = self.artist_disk_cache.lock().unwrap();
            if guard.loaded {
                None
            } else {
                Some(guard.path.clone())
            }
        };
        let Some(path) = path_opt else {
            return;
        };
        let raw = tokio::task::spawn_blocking(move || read_artist_bio_cache_str(&path))
            .await
            .ok()
            .flatten();
        let mut guard = self.artist_disk_cache.lock().unwrap();
        if !guard.loaded {
            guard.load_from_json_str(raw.as_deref(), now_secs());
        }
    }

    pub async fn fetch_artist_detail_with_id(
        self: &Arc<Self>,
        artist_name: &str,
        browse_id: Option<&str>,
    ) -> ArtistDetailData {
        let clean_name = primary_artist_name(artist_name);
        let cache_key = browse_id
            .filter(|id| id.starts_with("UC"))
            .map(|id| format!("id:{id}"))
            .unwrap_or_else(|| format!("name:{}", norm_artist_name(&clean_name)));

        {
            let guard = self.artist_cache.lock().unwrap();
            if let Some((cached, at)) = guard.get(&cache_key) {
                if now_ms().saturating_sub(*at) < 30 * 60 * 1000
                    && (!cached.top_songs.is_empty() || !cached.description.is_empty())
                {
                    return cached.clone();
                }
            }
        }

        self.ensure_artist_disk_cache_loaded().await;
        if let Some(disk_hit) = self
            .artist_disk_cache
            .lock()
            .unwrap()
            .get(&cache_key, now_secs())
        {
            self.artist_cache
                .lock()
                .unwrap()
                .insert(cache_key, (disk_hit.clone(), now_ms()));
            return disk_hit;
        }

        let mut detail = ArtistDetailData {
            name: clean_name.clone(),
            ..Default::default()
        };

        let resolved_hit: Option<(String, String, String)> =
            if let Some(bid) = browse_id.filter(|id| id.starts_with("UC")) {
                Some((bid.to_string(), clean_name.clone(), String::new()))
            } else {
                let artists = self.search_artists(&clean_name).await;
                let nk = norm_artist_name(&clean_name);
                let hit = artists
                    .iter()
                    .find(|a| a.id.starts_with("UC") && norm_artist_name(&a.name) == nk)
                    .or_else(|| {
                        artists.iter().find(|a| {
                            let n = norm_artist_name(&a.name);
                            a.id.starts_with("UC") && !nk.is_empty() && (n.starts_with(&nk) || nk.starts_with(&n))
                        })
                    })
                    .or_else(|| artists.iter().find(|a| a.id.starts_with("UC")))
                    .or_else(|| artists.first());
                hit.map(|h| (h.id.clone(), h.name.clone(), h.thumbnail.clone()))
            };

        let Some((hit_id, hit_name, hit_thumb)) = resolved_hit else {
            let mut fallback = self.search_songs(&clean_name).await;
            let filtered: Vec<Track> = fallback
                .iter()
                .filter(|t| is_by_artist(t, &clean_name))
                .cloned()
                .collect();
            if !filtered.is_empty() {
                fallback = filtered;
            }
            detail.top_songs = fallback;
            return detail;
        };

        detail.name = hit_name.clone();
        if !hit_thumb.is_empty() {
            detail.photo = crate::covers::upgrade_cover_url(&hit_thumb, 1000);
        }

        if let Some(page) = self
            .ytm_post("browse", json!({ "browseId": hit_id }), 4500)
            .await
        {
            let header = page
                .pointer("/header/musicImmersiveHeaderRenderer")
                .or_else(|| page.pointer("/header/musicVisualHeaderRenderer"))
                .cloned()
                .unwrap_or(Value::Null);
            let header_title = runs_text(header.get("title"));
            if !header_title.is_empty() {
                detail.name = header_title;
            }
            detail.monthly_audience = runs_text(header.get("monthlyListenerCount"));
            detail.subscribers = runs_text(
                header.pointer("/subscriptionButton/subscribeButtonRenderer/subscriberCountText"),
            );
            let big_thumb = extract_thumb(&header);
            if big_thumb.starts_with("https://") {
                detail.photo = crate::covers::upgrade_cover_url(&big_thumb, 1000);
            }

            let sections = page
                .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let mut songs_more_ep: Option<(String, Option<String>)> = None;
            let mut videos_more_ep: Option<(String, Option<String>)> = None;

            for s in &sections {
                if let Some(desc) = s.pointer("/musicDescriptionShelfRenderer/description") {
                    detail.description = runs_text(Some(desc));
                }
                if detail.top_songs.is_empty() {
                    if let Some(shelf) = s.get("musicShelfRenderer") {
                        if let Some(arr) = shelf.get("contents").and_then(|v| v.as_array()) {
                            if !arr.is_empty() {
                                if let Some(more_bid) = shelf
                                    .pointer("/bottomEndpoint/browseEndpoint/browseId")
                                    .and_then(|v| v.as_str())
                                {
                                    let more_params = shelf
                                        .pointer("/bottomEndpoint/browseEndpoint/params")
                                        .and_then(|v| v.as_str())
                                        .map(|x| x.to_string());
                                    songs_more_ep = Some((more_bid.to_string(), more_params));
                                }
                                detail.top_songs = credit_artist_tracks(parse_shelf_items(arr), &detail.name);
                            }
                        }
                    }
                }
                if let Some(c) = s.get("musicCarouselShelfRenderer") {
                    let title = runs_text(c.pointer("/header/musicCarouselShelfBasicHeaderRenderer/title"))
                        .to_ascii_lowercase();
                    let contents = c.get("contents").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                    if title == "videos" {
                        if let Some(v_bid) = c
                            .pointer("/header/musicCarouselShelfBasicHeaderRenderer/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                        {
                            let v_params = c
                                .pointer("/header/musicCarouselShelfBasicHeaderRenderer/moreContentButton/buttonRenderer/navigationEndpoint/browseEndpoint/params")
                                .and_then(|v| v.as_str())
                                .map(|x| x.to_string());
                            videos_more_ep = Some((v_bid.to_string(), v_params));
                        }
                        detail.videos = credit_artist_tracks(parse_shelf_items(&contents), &detail.name);
                    } else if title == "albums" {
                        detail.albums = parse_release_items(&contents, "Album");
                    } else if title.starts_with("singles") {
                        detail.singles = parse_release_items(&contents, "Single");
                    }
                }
            }
            if detail.description.is_empty() {
                detail.description = runs_text(header.get("description"));
            }

            // Fetch full Popular Songs shelf ("Show all" endpoint), full Videos, and full Discography in parallel
            let songs_fut = async {
                let (bid, params) = songs_more_ep?;
                let mut body = json!({ "browseId": bid });
                if let Some(p) = params {
                    body["params"] = json!(p);
                }
                let full = self.ytm_post("browse", body, 4200).await?;
                let full_secs = full
                    .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                    .or_else(|| full.pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents"))
                    .and_then(|v| v.as_array())?;
                for fs in full_secs {
                    if let Some(arr) = fs
                        .pointer("/musicPlaylistShelfRenderer/contents")
                        .or_else(|| fs.pointer("/musicShelfRenderer/contents"))
                        .and_then(|v| v.as_array())
                    {
                        if !arr.is_empty() {
                            return Some(parse_shelf_items(arr));
                        }
                    }
                }
                None
            };

            let videos_fut = async {
                let (bid, params) = videos_more_ep?;
                let mut body = json!({ "browseId": bid });
                if let Some(p) = params {
                    body["params"] = json!(p);
                }
                let full = self.ytm_post("browse", body, 4000).await?;
                let full_secs = full
                    .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                    .and_then(|v| v.as_array())?;
                for fs in full_secs {
                    if let Some(arr) = fs
                        .pointer("/musicPlaylistShelfRenderer/contents")
                        .or_else(|| fs.pointer("/musicShelfRenderer/contents"))
                        .and_then(|v| v.as_array())
                    {
                        if !arr.is_empty() {
                            return Some(parse_shelf_items(arr));
                        }
                    }
                }
                None
            };

            let disco_fut = async {
                if !hit_id.starts_with("UC") {
                    return Vec::new();
                }
                let Some(disco) = self
                    .ytm_post("browse", json!({ "browseId": format!("MPAD{hit_id}") }), 3800)
                    .await
                else {
                    return Vec::new();
                };
                let d_secs = disco
                    .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let mut all_items = Vec::new();
                for ds in d_secs {
                    if let Some(items) = ds.pointer("/gridRenderer/items").and_then(|v| v.as_array()) {
                        all_items.extend(items.iter().cloned());
                    }
                }
                parse_release_items(&all_items, "Album")
            };

            let (full_songs, full_videos, disco_releases) =
                tokio::join!(songs_fut, videos_fut, disco_fut);

            if let Some(fs) = full_songs {
                if fs.len() > detail.top_songs.len() {
                    detail.top_songs = credit_artist_tracks(fs, &detail.name)
                        .into_iter()
                        .take(30)
                        .collect();
                }
            }
            if let Some(fv) = full_videos {
                if fv.len() > detail.videos.len() {
                    detail.videos = credit_artist_tracks(fv, &detail.name)
                        .into_iter()
                        .take(30)
                        .collect();
                }
            }
            if !disco_releases.is_empty() {
                let albs: Vec<ArtistRelease> = disco_releases
                    .iter()
                    .filter(|r| r.kind.eq_ignore_ascii_case("Album"))
                    .cloned()
                    .collect();
                let sgls: Vec<ArtistRelease> = disco_releases
                    .into_iter()
                    .filter(|r| !r.kind.eq_ignore_ascii_case("Album"))
                    .collect();
                if albs.len() > detail.albums.len() {
                    detail.albums = albs;
                }
                if sgls.len() > detail.singles.len() {
                    detail.singles = sgls;
                }
            }
        }

        let non_link_len: usize = detail
            .description
            .split_whitespace()
            .filter(|w| !w.starts_with("http://") && !w.starts_with("https://") && !w.starts_with("www."))
            .map(|w| w.len())
            .sum();
        if non_link_len < 70 {
            if let Some((bio, wiki_url)) = self.fetch_wikipedia_bio(&detail.name).await {
                detail.description = bio;
                detail.bio_url = Some(wiki_url);
            }
        }
        if detail.top_songs.is_empty() {
            let raw_search = self.search_songs(&detail.name).await;
            let filtered: Vec<Track> = raw_search
                .iter()
                .filter(|t| is_by_artist(t, &detail.name))
                .cloned()
                .collect();
            detail.top_songs = if !filtered.is_empty() {
                filtered
            } else {
                raw_search
            };
        }

        if !detail.top_songs.is_empty() || !detail.description.is_empty() {
            let mut keys = vec![cache_key];
            let name_key = format!("name:{}", norm_artist_name(&detail.name));
            if !keys.contains(&name_key) && name_key != "name:" {
                keys.push(name_key);
            }
            if hit_id.starts_with("UC") {
                let id_key = format!("id:{hit_id}");
                if !keys.contains(&id_key) {
                    keys.push(id_key);
                }
            }

            {
                let mut guard = self.artist_cache.lock().unwrap();
                let ts = now_ms();
                while guard.len() >= 8 {
                    if let Some(oldest) = guard.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) {
                        guard.remove(&oldest);
                    } else {
                        break;
                    }
                }
                for k in &keys {
                    guard.insert(k.clone(), (detail.clone(), ts));
                }
            }

            let pending_write = self.artist_disk_cache.lock().unwrap().put_and_serialize(
                &keys,
                detail.clone(),
                now_secs(),
                ARTIST_BIO_CACHE_MAX_ENTRIES,
            );
            if let Some((path, bytes)) = pending_write {
                let write_lock = self.artist_disk_write_lock.clone();
                tokio::task::spawn_blocking(move || {
                    let _guard = write_lock.lock().unwrap();
                    let _ = write_artist_bio_cache_atomic(&path, &bytes);
                });
            }
        }
        detail
    }

    async fn fetch_wikipedia_bio(&self, name: &str) -> Option<(String, String)> {
        let titles = format!("{name}|{name} (musician)|{name} (rapper)|{name} (singer)|{name} (band)");
        let encoded = encode_query_val(&titles);
        let url = format!(
            "https://en.wikipedia.org/w/api.php?action=query&prop=extracts|description&exintro=1&explaintext=1&redirects=1&titles={encoded}&format=json&formatversion=2&origin=*"
        );
        let resp = self
            .client
            .get(&url)
            .header(reqwest::header::USER_AGENT, DEFAULT_WEB_UA)
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .ok()?;
        let data = resp.json::<Value>().await.ok()?;
        let pages = data.pointer("/query/pages")?.as_array()?;
        let mut best: Option<(bool, String, String)> = None;
        for p in pages {
            if p.get("missing").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let Some(extract) = p.get("extract").and_then(|v| v.as_str()) else {
                continue;
            };
            if extract.len() < 60 {
                continue;
            }
            let desc = p.get("description").and_then(|v| v.as_str()).unwrap_or("");
            let lower = format!("{desc} {}", &extract[..extract.len().min(300)]).to_ascii_lowercase();
            let is_music = ["singer", "rapper", "band", "musician", "songwriter", "producer", "dj", "music", "record"]
                .iter()
                .any(|kw| lower.contains(kw));
            if !is_music || lower.contains("may refer to") {
                continue;
            }
            let title = p.get("title").and_then(|v| v.as_str()).unwrap_or(name);
            let paren = title.contains('(');
            let wiki_url = format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_"));
            if best.is_none() || (paren && !best.as_ref().unwrap().0) {
                best = Some((paren, extract.trim().to_string(), wiki_url));
            }
        }
        best.map(|(_, bio, u)| (bio, u))
    }

    pub async fn fetch_more_like(self: &Arc<Self>, video_id: &str, artist: &str) -> Vec<Track> {
        let f_sim = self.similar_songs(video_id);
        let f_art = self.fetch_artist_top_songs(artist);
        let (sim, art) = tokio::join!(f_sim, f_art);
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(video_id.to_string());
        for i in 0..sim.len().max(art.len()) {
            for t in [art.get(i), sim.get(i)].into_iter().flatten() {
                if let Some(ref vid) = t.youtube_id {
                    if seen.insert(vid.clone()) {
                        out.push(t.clone());
                    }
                }
            }
            if out.len() >= 18 {
                break;
            }
        }
        out
    }

    pub async fn fetch_daily_mix_extras(
        self: &Arc<Self>,
        lead_artists: &[(String, Option<String>)],
    ) -> Vec<(String, Vec<Track>)> {
        let mut set = JoinSet::new();
        for (artist, seed_vid) in lead_artists.iter().take(3).cloned() {
            let yt = self.clone();
            set.spawn(async move {
                let f_top = yt.fetch_artist_top_songs(&artist);
                let sim = if let Some(ref vid) = seed_vid {
                    yt.similar_songs(vid).await
                } else {
                    Vec::new()
                };
                let top = f_top.await;
                let mut merged = Vec::new();
                let mut seen = HashSet::new();
                for i in 0..top.len().max(sim.len()) {
                    for t in [top.get(i), sim.get(i)].into_iter().flatten() {
                        let key = t.youtube_id.clone().unwrap_or_else(|| t.id.clone());
                        if seen.insert(key) {
                            merged.push(t.clone());
                        }
                    }
                    if merged.len() >= 18 {
                        break;
                    }
                }
                (artist, merged)
            });
        }
        let mut out = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok((artist, tracks)) = res {
                if !tracks.is_empty() {
                    out.push((artist, tracks));
                }
            }
        }
        out
    }

    pub async fn fetch_extra_home_rows(
        self: &Arc<Self>,
        existing_keys: &[String],
    ) -> Vec<HomeShelfRow> {
        let seen_keys: HashSet<String> = existing_keys.iter().cloned().collect();
        let Some(moods) = self
            .ytm_post("browse", json!({ "browseId": "FEmusic_moods_and_genres" }), 4500)
            .await
        else {
            return Vec::new();
        };
        let secs = moods
            .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut mood_btns = Vec::new();
        for s in secs {
            if let Some(items) = s.pointer("/gridRenderer/items").and_then(|v| v.as_array()) {
                for it in items {
                    let b = it.get("musicNavigationButtonRenderer").unwrap_or(&Value::Null);
                    let bid = b.pointer("/clickCommand/browseEndpoint/browseId").and_then(|v| v.as_str());
                    let params = b.pointer("/clickCommand/browseEndpoint/params").and_then(|v| v.as_str());
                    let title = runs_text(b.get("buttonText"));
                    if let (Some(bid), Some(params)) = (bid, params) {
                        if !title.is_empty() {
                            mood_btns.push((title, bid.to_string(), params.to_string()));
                        }
                    }
                }
            }
        }
        // Skip the first 2 buttons (used on initial home load) and pick fresh playlists not in seen_keys
        let mut playlist_targets: Vec<(String, String, String)> = Vec::new();
        let mut target_ids: HashSet<String> = seen_keys;
        for (title, bid, params) in mood_btns.into_iter().skip(2).take(10) {
            if playlist_targets.len() >= 4 {
                break;
            }
            if let Some(cat) = self
                .ytm_post("browse", json!({ "browseId": bid, "params": params }), 3500)
                .await
            {
                let csecs = cat
                    .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                'cat_loop: for cs in csecs {
                    if let Some(arr) = cs
                        .pointer("/musicCarouselShelfRenderer/contents")
                        .or_else(|| cs.pointer("/gridRenderer/items"))
                        .and_then(|v| v.as_array())
                    {
                        for it in arr {
                            if let Some(r) = it.get("musicTwoRowItemRenderer") {
                                let pid = r
                                    .pointer("/navigationEndpoint/browseEndpoint/browseId")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let ptitle = runs_text(r.get("title"));
                                if pid.starts_with("VL")
                                    && !ptitle.is_empty()
                                    && target_ids.insert(pid.to_string())
                                {
                                    playlist_targets.push((pid.to_string(), ptitle, title.clone()));
                                    break 'cat_loop;
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut set = JoinSet::new();
        for (pid, title, sub) in playlist_targets.into_iter().take(4) {
            let yt = self.clone();
            set.spawn(async move {
                let tracks = yt.fetch_playlist_tracks(&pid).await;
                if tracks.len() >= 5 {
                    Some(HomeShelfRow {
                        key: pid,
                        title,
                        subtitle: sub,
                        tracks: tracks.into_iter().take(20).collect(),
                    })
                } else {
                    None
                }
            });
        }
        let mut rows = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(Some(row)) = res {
                rows.push(row);
            }
        }
        rows
    }

    pub async fn fetch_home_feed_rows(self: &Arc<Self>) -> Vec<HomeShelfRow> {
        let f_charts = self.ytm_post("browse", json!({ "browseId": "FEmusic_charts" }), 4500);
        let f_moods = self.ytm_post("browse", json!({ "browseId": "FEmusic_moods_and_genres" }), 4500);
        let (charts_opt, moods_opt) = tokio::join!(f_charts, f_moods);

        let mut playlist_targets: Vec<(String, String, String)> = Vec::new();
        if let Some(charts) = charts_opt {
            let secs = charts
                .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for s in secs {
                if let Some(items) = s.pointer("/musicCarouselShelfRenderer/contents").and_then(|v| v.as_array()) {
                    for it in items {
                        if let Some(r) = it.get("musicTwoRowItemRenderer") {
                            let bid = r
                                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let title = runs_text(r.get("title"));
                            if bid.starts_with("VL") && !title.to_ascii_lowercase().contains("live") {
                                playlist_targets.push((bid.to_string(), title, "Charts".into()));
                                if playlist_targets.len() >= 2 {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(moods) = moods_opt {
            let secs = moods
                .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut mood_btns = Vec::new();
            for s in secs {
                if let Some(items) = s.pointer("/gridRenderer/items").and_then(|v| v.as_array()) {
                    for it in items {
                        let b = it.get("musicNavigationButtonRenderer").unwrap_or(&Value::Null);
                        let bid = b.pointer("/clickCommand/browseEndpoint/browseId").and_then(|v| v.as_str());
                        let params = b.pointer("/clickCommand/browseEndpoint/params").and_then(|v| v.as_str());
                        let title = runs_text(b.get("buttonText"));
                        if let (Some(bid), Some(params)) = (bid, params) {
                            if !title.is_empty() {
                                mood_btns.push((title, bid.to_string(), params.to_string()));
                            }
                        }
                    }
                }
            }
            for (title, bid, params) in mood_btns.into_iter().take(2) {
                if let Some(cat) = self
                    .ytm_post("browse", json!({ "browseId": bid, "params": params }), 3500)
                    .await
                {
                    let csecs = cat
                        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for cs in csecs {
                        if let Some(arr) = cs
                            .pointer("/musicCarouselShelfRenderer/contents")
                            .or_else(|| cs.pointer("/gridRenderer/items"))
                            .and_then(|v| v.as_array())
                        {
                            for it in arr {
                                if let Some(r) = it.get("musicTwoRowItemRenderer") {
                                    let pid = r
                                        .pointer("/navigationEndpoint/browseEndpoint/browseId")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("");
                                    let ptitle = runs_text(r.get("title"));
                                    if pid.starts_with("VL") && !ptitle.is_empty() {
                                        playlist_targets.push((pid.to_string(), ptitle, title.clone()));
                                        break;
                                    }
                                }
                            }
                            if playlist_targets.len() >= 4 {
                                break;
                            }
                        }
                    }
                }
            }
        }

        let mut set = JoinSet::new();
        for (pid, title, sub) in playlist_targets.into_iter().take(4) {
            let yt = self.clone();
            set.spawn(async move {
                let tracks = yt.fetch_playlist_tracks(&pid).await;
                if tracks.len() >= 5 {
                    Some(HomeShelfRow {
                        key: pid,
                        title,
                        subtitle: sub,
                        tracks: tracks.into_iter().take(20).collect(),
                    })
                } else {
                    None
                }
            });
        }
        let mut rows = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(Some(row)) = res {
                rows.push(row);
            }
        }
        rows
    }
}

fn collect_search_entries(data: &Value) -> Vec<Value> {
    let sections = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut entries = Vec::new();
    for sec in sections {
        if let Some(c) = sec.pointer("/musicShelfRenderer/contents").and_then(|v| v.as_array()) {
            entries.extend(c.iter().cloned());
        } else if let Some(c) = sec.pointer("/musicCardShelfRenderer/contents").and_then(|v| v.as_array()) {
            entries.extend(c.iter().cloned());
        }
    }
    entries
}

fn runs_text(val: Option<&Value>) -> String {
    let Some(v) = val else {
        return String::new();
    };
    v.get("runs")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .or_else(|| v.get("simpleText").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn extract_thumb(r: &Value) -> String {
    let raw = r
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| r.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"))
        .or_else(|| r.pointer("/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if raw.is_empty() {
        String::new()
    } else {
        crate::covers::upgrade_cover_url(raw, 300)
    }
}

fn parse_release_items(items: &[Value], default_kind: &str) -> Vec<ArtistRelease> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for it in items {
        let Some(r) = it.get("musicTwoRowItemRenderer") else {
            continue;
        };
        let id = r
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = runs_text(r.get("title"));
        if id.is_empty() || title.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let sub = runs_text(r.get("subtitle"));
        let low_sub = sub.to_ascii_lowercase();
        let kind = if low_sub.contains("single") || low_sub.contains("ep") {
            "Single"
        } else if low_sub.contains("album") {
            "Album"
        } else {
            default_kind
        };
        out.push(ArtistRelease {
            id,
            title,
            year: sub,
            kind: kind.to_string(),
            thumbnail: extract_thumb(r),
        });
    }
    out
}

fn primary_artist_name(artist: &str) -> String {
    let mut first = artist.trim().to_string();
    for sep in [",", "&", " feat. ", " ft. ", " Feat. ", " Ft. ", " featuring "] {
        if let Some(idx) = first.find(sep) {
            first.truncate(idx);
        }
    }
    first.trim().to_string()
}

fn norm_artist_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_by_artist(track: &Track, artist_name: &str) -> bool {
    let want = norm_artist_name(&primary_artist_name(artist_name));
    if want.is_empty() {
        return false;
    }
    let lowered = track
        .artist
        .replace(" feat. ", ",")
        .replace(" ft. ", ",")
        .replace(" x ", ",");
    if norm_artist_name(&track.artist) == want {
        return true;
    }
    lowered
        .split([',', '&'])
        .map(norm_artist_name)
        .any(|c| c == want)
}

fn looks_like_play_count(txt: &str) -> bool {
    let low = txt.trim().to_ascii_lowercase();
    low.ends_with(" plays")
        || low.ends_with(" views")
        || low.ends_with(" play")
        || low.ends_with(" view")
        || low == "song"
        || low == "video"
        || low == "single"
        || low == "album"
        || low == "ep"
}

fn credit_artist_tracks(mut tracks: Vec<Track>, artist_name: &str) -> Vec<Track> {
    for t in &mut tracks {
        if t.artist.trim().is_empty()
            || t.artist == "YouTube Artist"
            || t.artist.eq_ignore_ascii_case(&t.title)
            || looks_like_play_count(&t.artist)
        {
            t.artist = artist_name.to_string();
        }
    }
    tracks
}

pub fn extract_playlist_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(pos) = trimmed.find("list=") {
        let after = &trimmed[pos + 5..];
        let id: String = after
            .chars()
            .take_while(|&c| c != '&' && c != '#' && !c.is_whitespace())
            .collect();
        if !id.is_empty() {
            return id;
        }
    }
    trimmed.to_string()
}

fn url_parse_pairs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in raw.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            out.push((percent_decode(k), percent_decode(v)));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode_query_val(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn parse_mm_ss(txt: &str) -> Option<f64> {
    let (mm, ss) = txt.trim().split_once(':')?;
    let m: u64 = mm.parse().ok()?;
    let s: u64 = ss.parse().ok()?;
    Some((m * 60 + s) as f64)
}

fn parse_ytm_search(data: &Value) -> Vec<Track> {
    let sections = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut entries = Vec::new();
    for sec in sections {
        if let Some(c) = sec.pointer("/musicShelfRenderer/contents").and_then(|v| v.as_array()) {
            entries.extend(c.iter().cloned());
        }
        if let Some(c) = sec.pointer("/musicCardRenderer/contents").and_then(|v| v.as_array()) {
            entries.extend(c.iter().cloned());
        }
    }
    parse_shelf_items(&entries)
}

fn extract_continuation_item_token(entry: &Value) -> Option<String> {
    entry
        .pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")
        .or_else(|| {
            entry.pointer(
                "/continuationItemRenderer/continuationEndpoint/commandExecutorCommand/commands/0/continuationCommand/token",
            )
        })
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn extract_continuations_array_token(container: &Value) -> Option<String> {
    let arr = container.get("continuations")?.as_array()?;
    for c in arr {
        if let Some(tok) = c
            .pointer("/nextContinuationData/continuation")
            .or_else(|| c.pointer("/reloadContinuationData/continuation"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(tok.to_string());
        }
    }
    None
}

fn extract_search_continuation(data: &Value) -> Option<String> {
    let section_list = data.pointer(
        "/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer",
    )?;
    if let Some(sections) = section_list.get("contents").and_then(|v| v.as_array()) {
        for sec in sections {
            if let Some(shelf) = sec.get("musicShelfRenderer") {
                if let Some(tok) = extract_continuations_array_token(shelf) {
                    return Some(tok);
                }
                if let Some(items) = shelf.get("contents").and_then(|v| v.as_array()) {
                    for it in items {
                        if let Some(tok) = extract_continuation_item_token(it) {
                            return Some(tok);
                        }
                    }
                }
            }
            if let Some(card) = sec.get("musicCardShelfRenderer") {
                if let Some(tok) = extract_continuations_array_token(card) {
                    return Some(tok);
                }
            }
            if let Some(tok) = extract_continuation_item_token(sec) {
                return Some(tok);
            }
        }
    }
    extract_continuations_array_token(section_list)
}

fn parse_ytm_continuation(data: &Value) -> (Vec<Track>, Option<String>) {
    let shelf = data.pointer("/continuationContents/musicShelfContinuation");
    let entries = shelf
        .and_then(|s| s.get("contents"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let next_tok = shelf
        .and_then(extract_continuations_array_token)
        .or_else(|| entries.iter().find_map(extract_continuation_item_token));
    (parse_shelf_items(&entries), next_tok)
}

fn parse_community_playlists_from_entries(entries: &[Value]) -> Vec<CommunityPlaylist> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        if let Some(r) = entry.get("musicResponsiveListItemRenderer") {
            let raw_id = r
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .or_else(|| r.pointer("/navigationEndpoint/watchEndpoint/playlistId"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let title = runs_text(
                r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text"),
            );
            if raw_id.is_empty() || title.is_empty() || !seen.insert(raw_id.clone()) {
                continue;
            }
            let browse_id = if raw_id.starts_with("VL") || raw_id.starts_with("MP") {
                raw_id.clone()
            } else {
                format!("VL{raw_id}")
            };
            let sub = runs_text(
                r.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text"),
            );
            let (author, song_count) = sub
                .split_once(" • ")
                .or_else(|| sub.split_once(" · "))
                .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                .unwrap_or((sub, String::new()));
            out.push(CommunityPlaylist {
                id: raw_id,
                title,
                author,
                song_count,
                cover_url: extract_thumb(r),
                browse_id,
            });
        } else if let Some(r) = entry.get("musicTwoRowItemRenderer") {
            let raw_id = r
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .or_else(|| r.pointer("/navigationEndpoint/watchEndpoint/playlistId"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let title = runs_text(r.get("title"));
            if raw_id.is_empty() || title.is_empty() || !seen.insert(raw_id.clone()) {
                continue;
            }
            let browse_id = if raw_id.starts_with("VL") || raw_id.starts_with("MP") {
                raw_id.clone()
            } else {
                format!("VL{raw_id}")
            };
            let sub = runs_text(r.get("subtitle"));
            let (author, song_count) = sub
                .split_once(" • ")
                .or_else(|| sub.split_once(" · "))
                .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                .unwrap_or((sub, String::new()));
            out.push(CommunityPlaylist {
                id: raw_id,
                title,
                author,
                song_count,
                cover_url: extract_thumb(r),
                browse_id,
            });
        }
    }
    out
}

fn parse_community_playlists_page_response(
    data: &Value,
    is_continuation: bool,
) -> (Vec<CommunityPlaylist>, Option<String>) {
    if !is_continuation {
        let entries = collect_search_entries(data);
        let next_tok = extract_search_continuation(data);
        return (parse_community_playlists_from_entries(&entries), next_tok);
    }
    let (entries, next_tok) = extract_continuation_entries_and_token(data);
    (parse_community_playlists_from_entries(&entries), next_tok)
}

fn extract_continuation_entries_and_token(data: &Value) -> (Vec<Value>, Option<String>) {
    let mut entries = Vec::new();
    let mut next_tok: Option<String> = None;

    if let Some(shelf) = data.pointer("/continuationContents/musicShelfContinuation") {
        if let Some(arr) = shelf.get("contents").and_then(|v| v.as_array()) {
            entries.extend(arr.iter().cloned());
        }
        next_tok = extract_continuations_array_token(shelf);
    }
    if let Some(sec_list) = data.pointer("/continuationContents/sectionListContinuation") {
        if let Some(sections) = sec_list.get("contents").and_then(|v| v.as_array()) {
            for sec in sections {
                if let Some(shelf) = sec.get("musicShelfRenderer") {
                    if let Some(arr) = shelf.get("contents").and_then(|v| v.as_array()) {
                        entries.extend(arr.iter().cloned());
                    }
                    if next_tok.is_none() {
                        next_tok = extract_continuations_array_token(shelf);
                    }
                }
                if next_tok.is_none() {
                    next_tok = extract_continuation_item_token(sec);
                }
            }
        }
        if next_tok.is_none() {
            next_tok = extract_continuations_array_token(sec_list);
        }
    }
    for action_key in ["/onResponseReceivedCommands", "/onResponseReceivedActions"] {
        if let Some(actions) = data.pointer(action_key).and_then(|v| v.as_array()) {
            for act in actions {
                if let Some(items) = act
                    .pointer("/appendContinuationItemsAction/continuationItems")
                    .and_then(|v| v.as_array())
                {
                    entries.extend(items.iter().cloned());
                }
            }
        }
    }
    if next_tok.is_none() {
        next_tok = entries.iter().find_map(extract_continuation_item_token);
    }
    (entries, next_tok)
}

fn parse_artists_from_entries(entries: &[Value]) -> Vec<ArtistResult> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let Some(r) = entry.get("musicResponsiveListItemRenderer") else {
            continue;
        };
        let id = r
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let name = runs_text(r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text"));
        if id.is_empty() || name.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let subtitle = runs_text(r.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text"));
        out.push(ArtistResult {
            id,
            name,
            subtitle,
            thumbnail: extract_thumb(r),
        });
    }
    out
}

fn parse_albums_from_entries(entries: &[Value]) -> Vec<AlbumResult> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let Some(r) = entry.get("musicResponsiveListItemRenderer") else {
            continue;
        };
        let id = r
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = runs_text(r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text"));
        if id.is_empty() || title.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let artist = runs_text(r.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text"));
        out.push(AlbumResult {
            id,
            title,
            artist,
            cover_url: extract_thumb(r),
        });
    }
    out
}

fn parse_spelling_suggestion(data: &Value) -> (Option<String>, Option<String>) {
    let mut did_you_mean = None;
    let mut showing_results_for = None;
    let sections = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array());
    let Some(sections) = sections else {
        return (None, None);
    };
    for sec in sections {
        let Some(items) = sec.pointer("/itemSectionRenderer/contents").and_then(|v| v.as_array()) else {
            continue;
        };
        for it in items {
            if did_you_mean.is_none() {
                if let Some(dym) = it.get("didYouMeanRenderer") {
                    let q = runs_text(dym.get("correctedQuery"));
                    if !q.is_empty() {
                        did_you_mean = Some(q);
                    }
                }
            }
            if showing_results_for.is_none() {
                if let Some(srf) = it.get("showingResultsForRenderer") {
                    let q = runs_text(srf.get("correctedQuery"));
                    if !q.is_empty() {
                        showing_results_for = Some(q);
                    }
                }
            }
        }
    }
    (did_you_mean, showing_results_for)
}

fn parse_top_result_card(data: &Value) -> Option<TopResultCard> {
    let sections = data
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(|v| v.as_array())?;
    let card = sections.iter().find_map(|s| s.get("musicCardShelfRenderer"))?;
    let title = runs_text(card.get("title"));
    if title.is_empty() {
        return None;
    }
    let subtitle = runs_text(card.get("subtitle"));
    let thumb = extract_thumb(card);
    let nav = card
        .pointer("/title/runs/0/navigationEndpoint")
        .or_else(|| card.get("onTap"));
    let browse_id = nav
        .and_then(|n| n.pointer("/browseEndpoint/browseId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let video_id = nav
        .and_then(|n| n.pointer("/watchEndpoint/videoId"))
        .or_else(|| {
            card.pointer("/buttons/0/buttonRenderer/command/watchEndpoint/videoId")
        })
        .or_else(|| {
            card.pointer("/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
        })
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let sub_parts: Vec<&str> = subtitle
        .split(|c| c == '•' || c == '·')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let first_low = sub_parts.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();

    if browse_id.starts_with("UC") || first_low == "artist" {
        if !browse_id.is_empty() {
            return Some(TopResultCard::Artist(ArtistResult {
                id: browse_id,
                name: title,
                subtitle,
                thumbnail: thumb,
            }));
        }
    }
    if browse_id.starts_with("MPRE")
        || matches!(first_low.as_str(), "album" | "ep" | "single")
    {
        if !browse_id.is_empty() {
            let artist_part = if sub_parts.len() > 1 {
                sub_parts[1..].join(" · ")
            } else {
                subtitle.clone()
            };
            return Some(TopResultCard::Album(AlbumResult {
                id: browse_id,
                title,
                artist: artist_part,
                cover_url: thumb,
            }));
        }
    }
    if browse_id.starts_with("VL") || browse_id.starts_with("PL") || first_low == "playlist" {
        if !browse_id.is_empty() {
            let author = sub_parts
                .get(1)
                .map(|s| (*s).to_string())
                .unwrap_or_else(|| subtitle.clone());
            let song_count = sub_parts
                .get(2)
                .map(|s| (*s).to_string())
                .unwrap_or_default();
            return Some(TopResultCard::Playlist(CommunityPlaylist {
                id: browse_id.clone(),
                title,
                author,
                song_count,
                cover_url: thumb,
                browse_id,
            }));
        }
    }
    if !video_id.is_empty() {
        let mut artist = String::new();
        let mut album = String::new();
        let mut duration = 0.0;
        let filtered_parts: Vec<&str> = sub_parts
            .iter()
            .copied()
            .filter(|p| {
                let low = p.to_ascii_lowercase();
                !matches!(low.as_str(), "song" | "video" | "podcast" | "episode")
                    && !low.contains("view")
                    && !low.contains("play")
            })
            .collect();
        for p in filtered_parts {
            if duration == 0.0 {
                if let Some(d) = parse_mm_ss(p) {
                    duration = d;
                    continue;
                }
            }
            if artist.is_empty() {
                artist = p.to_string();
            } else if album.is_empty() {
                album = p.to_string();
            }
        }
        return Some(TopResultCard::Song(Track {
            id: format!("yt-{video_id}"),
            title,
            artist: if artist.is_empty() {
                "YouTube Music".to_string()
            } else {
                artist
            },
            album: if album.is_empty() {
                "Unknown Album".to_string()
            } else {
                album
            },
            duration,
            url: String::new(),
            cover_url: if thumb.is_empty() { None } else { Some(thumb) },
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(video_id),
            genre: None,
            added_at: 0,
        }));
    }
    None
}

fn tokenize_search_norm(s: &str) -> Vec<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = haystack[from..].find(needle) {
        let abs = from + pos;
        let end = abs + needle.len();
        let left_ok = abs == 0
            || !haystack.as_bytes()[abs - 1].is_ascii_alphanumeric();
        let right_ok = end == haystack.len()
            || !haystack.as_bytes()[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        from = abs + 1;
    }
    false
}

/// Deduplicates duplicate uploads and softly re-ranks tracks for relevance while preserving
/// YouTube Music's natural popularity order on ties.
fn dedupe_and_rank_search_tracks(query: &str, tracks: Vec<Track>) -> Vec<Track> {
    if tracks.is_empty() {
        return tracks;
    }
    let q_low = query.trim().to_ascii_lowercase();
    let (hint_artist, hint_title) = q_low
        .split_once(" - ")
        .or_else(|| q_low.split_once(" – "))
        .or_else(|| q_low.split_once(" — "))
        .map(|(a, t)| (Some(a.trim()), t.trim()))
        .unwrap_or((None, q_low.as_str()));
    let q_tokens = tokenize_search_norm(&q_low);
    let penalty_terms = [
        "karaoke",
        "nightcore",
        "slowed",
        "reverb",
        "8d",
        "instrumental",
        "sped up",
        "tribute",
        "cover",
        "mashup",
        "bass boosted",
    ];
    let active_penalties: Vec<&str> = penalty_terms
        .iter()
        .copied()
        .filter(|term| !contains_word(&q_low, term))
        .collect();

    let mut scored: Vec<(i32, usize, Track)> = tracks
        .into_iter()
        .enumerate()
        .map(|(idx, t)| {
            let title_low = t.title.to_ascii_lowercase();
            let artist_low = t.artist.to_ascii_lowercase();
            let combined = format!("{title_low} {artist_low}");
            let title_norm = tokenize_search_norm(&title_low).join(" ");
            let hint_norm = tokenize_search_norm(hint_title).join(" ");
            let mut score: i32 = 0;

            if !hint_norm.is_empty() {
                if title_norm == hint_norm {
                    score += 90;
                } else if title_norm.starts_with(&hint_norm) {
                    score += 45;
                } else if title_norm.contains(&hint_norm) {
                    score += 20;
                }
            }
            if let Some(ha) = hint_artist {
                let ha_norm = tokenize_search_norm(ha).join(" ");
                let art_norm = tokenize_search_norm(&artist_low).join(" ");
                if !ha_norm.is_empty() && (art_norm == ha_norm || art_norm.contains(&ha_norm)) {
                    score += 40;
                }
            }
            if !q_tokens.is_empty() {
                let hits = q_tokens
                    .iter()
                    .filter(|tok| combined.contains(tok.as_str()))
                    .count();
                score += ((hits as i32) * 36) / (q_tokens.len() as i32);
                if hits == q_tokens.len() {
                    score += 24;
                }
                if tokenize_search_norm(&artist_low).join(" ") == q_tokens.join(" ") {
                    score += 30;
                }
            }
            for term in &active_penalties {
                if contains_word(&title_low, term) {
                    score -= 45;
                }
            }
            if title_low.contains("lyric video") || title_low.contains("official music video") {
                score -= 6;
            }
            // Gently preserve YTM's original order when scores are close.
            score -= (idx.min(30) as i32) / 3;
            (score, idx, t)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut seen_ids = HashSet::new();
    let mut seen_sig = HashSet::new();
    let mut out = Vec::with_capacity(scored.len());
    for (_, _, t) in scored {
        let id_key = t
            .youtube_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t.id.clone());
        if !seen_ids.insert(id_key) {
            continue;
        }
        let norm_t = tokenize_search_norm(&t.title).join(" ");
        let lead_art = t
            .artist
            .split(|c| c == ',' || c == '&')
            .next()
            .unwrap_or("")
            .trim();
        let norm_a = tokenize_search_norm(lead_art).join(" ");
        let dur_bucket = if t.duration > 1.0 {
            (t.duration / 3.0).round() as i64
        } else {
            -1
        };
        if !norm_t.is_empty() && !norm_a.is_empty() && dur_bucket >= 0 {
            let sig = (norm_t, norm_a, dur_bucket);
            if !seen_sig.insert(sig) {
                continue;
            }
        }
        out.push(t);
    }
    out
}

fn insert_ttl_lru<V>(
    map: &mut HashMap<String, (V, u64)>,
    key: String,
    val: V,
    now: u64,
    ttl_ms: u64,
    max_entries: usize,
) {
    map.retain(|_, (_, at)| now.saturating_sub(*at) < ttl_ms);
    if !map.contains_key(&key) && map.len() >= max_entries {
        if let Some(oldest_k) = map
            .iter()
            .min_by_key(|(_, (_, at))| *at)
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_k);
        }
    }
    map.insert(key, (val, now));
}

fn parse_shelf_items(entries: &[Value]) -> Vec<Track> {
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let Some(r) = entry
            .get("musicResponsiveListItemRenderer")
            .or_else(|| entry.get("musicTwoRowItemRenderer"))
        else {
            continue;
        };
        let video_id = r
            .pointer("/playlistItemData/videoId")
            .or_else(|| r.pointer("/navigationEndpoint/watchEndpoint/videoId"))
            .or_else(|| {
                r.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
            })
            .or_else(|| {
                r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId")
            })
            .or_else(|| {
                r.pointer("/menu/menuRenderer/items/0/menuNavigationItemRenderer/navigationEndpoint/watchEndpoint/videoId")
            })
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if video_id.is_empty() || !seen.insert(video_id.clone()) {
            continue;
        }
        let title = r
            .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text")
            .or_else(|| r.pointer("/title/runs/0/text"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Song")
            .to_string();
        let info_runs = r
            .pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs")
            .or_else(|| r.pointer("/subtitle/runs"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut artist_parts = Vec::new();
        let mut album = "YouTube Music".to_string();
        let mut duration = 200.0;
        for (i, run) in info_runs.iter().enumerate() {
            let Some(txt) = run.get("text").and_then(|v| v.as_str()) else {
                continue;
            };
            if txt == " · " || txt == " • " || txt.trim().is_empty() {
                continue;
            }
            if let Some(sec) = parse_mm_ss(txt) {
                duration = sec;
                continue;
            }
            let page_type = run
                .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            // Videos are credited to the uploader's channel, not to a music artist page.
            if page_type == "MUSIC_PAGE_TYPE_ARTIST" || page_type == "MUSIC_PAGE_TYPE_USER_CHANNEL" {
                artist_parts.push(txt.to_string());
            } else if page_type == "MUSIC_PAGE_TYPE_ALBUM" {
                album = txt.to_string();
            } else if i <= 2
                && run.get("navigationEndpoint").is_none()
                && artist_parts.is_empty()
                && !looks_like_play_count(txt)
            {
                artist_parts.push(txt.to_string());
            }
        }
        // Check fixedColumns for duration if artist-page shelf put duration there
        if (duration - 200.0).abs() < 0.1 {
            if let Some(fc) = r
                .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text/runs/0/text")
                .and_then(|v| v.as_str())
            {
                if let Some(sec) = parse_mm_ss(fc) {
                    duration = sec;
                }
            }
        }
        let artist = if artist_parts.is_empty() {
            "YouTube Artist".to_string()
        } else {
            artist_parts.join(", ")
        };
        let thumb = r
            .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
            .or_else(|| r.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"))
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(|v| v.as_str())
            .map(|s| crate::covers::upgrade_cover_url(s, 300))
            .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

        tracks.push(Track {
            id: format!("yt-{video_id}"),
            title,
            artist,
            album,
            duration,
            url: String::new(),
            cover_url: Some(thumb),
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(video_id),
            genre: None,
            added_at: now_ms(),
        });
        if tracks.len() >= 40 {
            return tracks;
        }
    }
    tracks
}

fn parse_search_suggestions_rich(data: &Value) -> (Vec<String>, Vec<SearchPreviewItem>) {
    let mut texts: Vec<String> = Vec::new();
    let mut previews: Vec<SearchPreviewItem> = Vec::new();
    let contents = data
        .get("contents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for c in contents {
        let group = c
            .pointer("/searchSuggestionsSectionRenderer/contents")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_else(|| vec![c]);
        for item in group {
            if texts.len() < 6 {
                let text = item
                    .pointer("/searchSuggestionRenderer/navigationEndpoint/searchEndpoint/query")
                    .or_else(|| item.pointer("/searchSuggestionRenderer/suggestion/runs/0/text"))
                    .and_then(|v| v.as_str());
                if let Some(s) = text {
                    let s = s.trim();
                    if !s.is_empty() && !texts.iter().any(|e| e.eq_ignore_ascii_case(s)) {
                        texts.push(s.to_string());
                    }
                }
            }
            if previews.len() < 5 {
                if let Some(r) = item.get("musicResponsiveListItemRenderer") {
                    let title = runs_text(
                        r.pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text"),
                    );
                    if title.is_empty() {
                        continue;
                    }
                    let subtitle = runs_text(
                        r.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text"),
                    );
                    let thumbnail = extract_thumb(r);
                    let video_id = r
                        .pointer("/navigationEndpoint/watchEndpoint/videoId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let browse_id = r
                        .pointer("/navigationEndpoint/browseEndpoint/browseId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    if video_id.is_some() || browse_id.is_some() || !thumbnail.is_empty() {
                        previews.push(SearchPreviewItem {
                            title,
                            subtitle,
                            thumbnail,
                            video_id,
                            browse_id,
                        });
                    }
                }
            }
        }
    }
    (texts, previews)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations_and_cipher_pairs() {
        assert_eq!(parse_mm_ss("3:45"), Some(225.0));
        assert_eq!(parse_mm_ss("bad"), None);
        let pairs = url_parse_pairs("s=abc%20d&sp=sig&url=https%3A%2F%2Fexample.com");
        assert_eq!(pairs[0], ("s".into(), "abc d".into()));
        assert_eq!(pairs[1], ("sp".into(), "sig".into()));
        assert_eq!(pairs[2], ("url".into(), "https://example.com".into()));
    }

    #[test]
    fn artist_shelf_skips_play_counts_and_credits_artist() {
        assert!(looks_like_play_count("245M plays"));
        assert!(looks_like_play_count("1.2B views"));
        assert!(!looks_like_play_count("Travis Scott"));

        let item = json!({
            "musicResponsiveListItemRenderer": {
                "flexColumns": [
                    {
                        "musicResponsiveListItemFlexColumnRenderer": {
                            "text": {
                                "runs": [{
                                    "text": "SICKO MODE",
                                    "navigationEndpoint": { "watchEndpoint": { "videoId": "6ONRf7h3Mdk" } }
                                }]
                            }
                        }
                    },
                    {
                        "musicResponsiveListItemFlexColumnRenderer": {
                            "text": { "runs": [{ "text": "980M plays" }] }
                        }
                    }
                ],
                "fixedColumns": [
                    {
                        "musicResponsiveListItemFixedColumnRenderer": {
                            "text": { "runs": [{ "text": "5:12" }] }
                        }
                    }
                ]
            }
        });
        let parsed = credit_artist_tracks(parse_shelf_items(&[item]), "Travis Scott");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].title, "SICKO MODE");
        assert_eq!(parsed[0].artist, "Travis Scott");
        assert_eq!(parsed[0].duration, 312.0);
        assert!(is_by_artist(&parsed[0], "Travis Scott"));
    }

    #[test]
    fn extracts_and_parses_search_continuation_tokens() {
        let initial = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "continuations": [{
                                                "nextContinuationData": { "continuation": "tok_page_2" }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        assert_eq!(extract_search_continuation(&initial).as_deref(), Some("tok_page_2"));

        let cont = json!({
            "continuationContents": {
                "musicShelfContinuation": {
                    "contents": [{
                        "musicResponsiveListItemRenderer": {
                            "flexColumns": [
                                {
                                    "musicResponsiveListItemFlexColumnRenderer": {
                                        "text": {
                                            "runs": [{
                                                "text": "Next Page Track",
                                                "navigationEndpoint": { "watchEndpoint": { "videoId": "vidPage2" } }
                                            }]
                                        }
                                    }
                                },
                                {
                                    "musicResponsiveListItemFlexColumnRenderer": {
                                        "text": { "runs": [{ "text": "Artist Name" }, { "text": " • " }, { "text": "3:10" }] }
                                    }
                                }
                            ]
                        }
                    }],
                    "continuations": [{
                        "nextContinuationData": { "continuation": "tok_page_3" }
                    }]
                }
            }
        });
        let (tracks, next) = parse_ytm_continuation(&cont);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Next Page Track");
        assert_eq!(next.as_deref(), Some("tok_page_3"));
    }

    #[test]
    fn parse_search_suggestions_rich_extracts_text_and_cover_previews() {
        let data = json!({
            "contents": [{
                "searchSuggestionsSectionRenderer": {
                    "contents": [
                        {
                            "searchSuggestionRenderer": {
                                "suggestion": { "runs": [{ "text": "blinding lights" }] },
                                "navigationEndpoint": { "searchEndpoint": { "query": "blinding lights" } }
                            }
                        },
                        {
                            "musicResponsiveListItemRenderer": {
                                "thumbnail": {
                                    "musicThumbnailRenderer": {
                                        "thumbnail": {
                                            "thumbnails": [
                                                { "url": "https://example.com/60.jpg", "width": 60, "height": 60 },
                                                { "url": "https://example.com/120.jpg", "width": 120, "height": 120 }
                                            ]
                                        }
                                    }
                                },
                                "navigationEndpoint": { "watchEndpoint": { "videoId": "J7p4bzqLvCw" } },
                                "flexColumns": [
                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Blinding Lights" }] } } },
                                    { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song • The Weeknd • 3.7B plays" }] } } }
                                ]
                            }
                        }
                    ]
                }
            }]
        });
        let (texts, previews) = parse_search_suggestions_rich(&data);
        assert_eq!(texts, vec!["blinding lights"]);
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].title, "Blinding Lights");
        assert_eq!(previews[0].video_id.as_deref(), Some("J7p4bzqLvCw"));
        assert!(!previews[0].thumbnail.is_empty());
    }

    #[test]
    fn alt_audio_candidate_scorer_prefers_matching_audio_and_rejects_wrong_songs() {
        let s_audio = score_alt_audio_candidate(
            "Doja",
            "$NOT, A$AP Rocky",
            172.0,
            "$NOT & A$AP Rocky - Doja (AUDIO)",
            "DatPiff",
            172.0,
        );
        let s_video = score_alt_audio_candidate(
            "Doja",
            "$NOT, A$AP Rocky",
            172.0,
            "$NOT & A$AP Rocky - Doja [Official Video]",
            "SNOT",
            220.0,
        );
        let s_wrong = score_alt_audio_candidate(
            "Doja",
            "$NOT, A$AP Rocky",
            172.0,
            "Doja Cat - URRRGE!!!!!!!!!! (Audio) ft. A$AP Rocky",
            "Doja Cat",
            157.0,
        );
        let s_slowed = score_alt_audio_candidate(
            "Doja",
            "$NOT, A$AP Rocky",
            172.0,
            "$NOT & A$AP Rocky - Doja (Slowed + Reverb)",
            "Random",
            210.0,
        );
        assert!(s_audio > s_video);
        assert!(s_audio >= 80);
        assert!(s_wrong < 25);
        assert!(s_slowed < 25);
    }

    #[test]
    fn stream_lru_preserves_initial_chunk_and_evicts_oldest_only() {
        let mk = |tag: u8| ResolvedAudio {
            url: format!("https://example.invalid/{tag}"),
            user_agent: "ua".into(),
            source: "ANDROID_VR".into(),
            loudness_db: None,
            initial_chunk: Some(vec![tag; 1024]),
            total_len: Some(2_000_000),
        };
        let mut cache = HashMap::new();
        insert_stream_lru(&mut cache, "v1", mk(1), 999_999, 100, 2);
        insert_stream_lru(&mut cache, "v2", mk(2), 999_999, 200, 2);
        // Touch v1 so v2 becomes oldest
        cache.get_mut("v1").unwrap().last_used_ms = 300;
        insert_stream_lru(&mut cache, "v3", mk(3), 999_999, 400, 2);

        assert!(cache.contains_key("v1"));
        assert!(!cache.contains_key("v2"));
        assert!(cache.contains_key("v3"));
        assert_eq!(cache["v1"].audio.initial_chunk.as_ref().map(|b| b.len()), Some(1024));
        assert_eq!(cache["v3"].audio.initial_chunk.as_ref().map(|b| b.len()), Some(1024));
    }

    #[test]
    fn adaptive_client_ranking_prefers_visionos_and_ios_and_cools_broken_clients() {
        let mut health = default_client_health();
        // Cold launch: VISIONOS (0) is #1 (immune to 1 MiB 403 cliff), IOS (1) is #2
        let initial = rank_healthy_clients(&health, 1_000);
        assert_eq!(&initial[..2], &[0, 1]);

        // Simulate ANDROID_VR (2) and TVHTML5 (4) failing twice with hard errors
        assert!(should_cooldown_client_err("LOGIN_REQUIRED: Sign in to confirm you're not a bot"));
        assert!(should_cooldown_client_err("UNPLAYABLE: The page needs to be reloaded."));
        assert!(is_immediate_cooldown_err("HTTP 403 past 1 MiB boundary"));
        assert!(is_immediate_cooldown_err("playback error: Audio probe failed: HTTP 403"));
        health[2].consecutive_fails = 2;
        health[2].cooldown_until_ms = 1_000 + CLIENT_FAIL_COOLDOWN_MS;
        health[4].consecutive_fails = 2;
        health[4].cooldown_until_ms = 1_000 + CLIENT_FAIL_COOLDOWN_MS;

        let ranked = rank_healthy_clients(&health, 2_000);
        assert!(!ranked.contains(&2));
        assert!(!ranked.contains(&4));
        assert_eq!(&ranked[..2], &[0, 1]);

        // If every client is cooled down, fallback still returns all clients sorted by speed
        for h in &mut health {
            h.cooldown_until_ms = 999_999_999;
        }
        let fallback = rank_healthy_clients(&health, 2_000);
        assert_eq!(fallback.len(), 5);
    }

    #[test]
    fn tail_probe_range_and_playable_mp4_mime_guards() {
        // Short tracks <= 1.0625 MiB need no tail probe
        assert_eq!(tail_probe_range(Some(900_000)), None);
        assert_eq!(tail_probe_range(Some(CLIFF_VERIFY_MIN_LEN)), None);

        // Normal tracks probe the last 64 KiB (well past 1 MiB / 1 min cliff)
        let (hdr, min_len) = tail_probe_range(Some(4_469_635)).expect("tail probe for 4.4MB track");
        assert_eq!(hdr, "bytes=4404099-4469634");
        assert_eq!(min_len, 4_469_635);

        // Unknown length probes a full 64 KiB chunk at 1.5 MiB
        let (hdr_unk, min_unk) = tail_probe_range(None).expect("fallback tail probe");
        assert_eq!(hdr_unk, "bytes=1572864-1638399");
        assert_eq!(min_unk, 1_638_400);

        // Symphonia-playable audio/mp4 codec guard
        assert!(is_playable_mp4_audio_mime("audio/mp4; codecs=\"mp4a.40.2\""));
        assert!(is_playable_mp4_audio_mime("audio/mp4; codecs=\"mp4a.40.5\""));
        assert!(!is_playable_mp4_audio_mime("audio/mp4; codecs=\"ac-3\""));
        assert!(!is_playable_mp4_audio_mime("audio/mp4; codecs=\"ec-3\""));
        assert!(!is_playable_mp4_audio_mime("audio/mp4; codecs=\"iamf\""));
        assert!(!is_playable_mp4_audio_mime("audio/webm; codecs=\"opus\""));
    }

    #[test]
    fn http_401_auth_error_triggers_session_refresh_and_cache_flush_guard() {
        assert!(should_cooldown_client_err("playback error: Audio probe failed: HTTP 401"));
        assert!(should_cooldown_client_err("chunk 1 HTTP 401 (host rr1.googlevideo.com)"));
        assert!(is_auth_status_err("Audio probe failed: HTTP 401 (chunk 1, host rr1)"));
        assert!(is_auth_status_err("HTTP 403 past 1 MiB boundary"));
        assert!(!is_auth_status_err("chunk 0 timeout"));
        assert!(is_session_refresh_err("HTTP 401"));
        assert!(is_session_refresh_err("LOGIN_REQUIRED: Sign in"));
        assert!(!is_session_refresh_err("chunk 0 timeout"));

        let mut prev: Option<(String, u64)> = None;
        // First failure on track A does not flush sibling cached streams.
        assert!(!should_flush_stream_cache_on_auth(&mut prev, "vidA", 10_000));
        // Repeated failure on the same track A does not flush siblings.
        assert!(!should_flush_stream_cache_on_auth(&mut prev, "vidA", 15_000));
        // Failure on a different track B outside the 60s window resets instead of flushing.
        assert!(!should_flush_stream_cache_on_auth(&mut prev, "vidB", 90_000));
        // Failure on a different track C inside the 60s window flushes all cached streams.
        assert!(should_flush_stream_cache_on_auth(&mut prev, "vidC", 110_000));
        assert!(prev.is_none());
    }

    #[test]
    fn community_playlists_pagination_extracts_continuations_and_continuation_items() {
        let mk_pl_item = |id: &str, title: &str, sub: &str| {
            json!({
                "musicResponsiveListItemRenderer": {
                    "navigationEndpoint": { "browseEndpoint": { "browseId": id } },
                    "flexColumns": [
                        {
                            "musicResponsiveListItemFlexColumnRenderer": {
                                "text": { "runs": [{ "text": title }] }
                            }
                        },
                        {
                            "musicResponsiveListItemFlexColumnRenderer": {
                                "text": { "runs": [{ "text": sub }] }
                            }
                        }
                    ]
                }
            })
        };

        // 1. Initial page with classic `continuations` array
        let page1 = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "contents": [
                                                mk_pl_item("VLPL111", "Late Night Synth", "DJ Nova • 42 songs"),
                                                mk_pl_item("VLPL111", "Late Night Synth Dup", "DJ Nova • 42 songs"),
                                                mk_pl_item("PL222", "Coding Beats", "LoFi Lab • 80 songs")
                                            ],
                                            "continuations": [{
                                                "nextContinuationData": { "continuation": "pl_tok_page2" }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let (p1_items, p1_tok) = parse_community_playlists_page_response(&page1, false);
        assert_eq!(p1_items.len(), 2);
        assert_eq!(p1_items[0].id, "VLPL111");
        assert_eq!(p1_items[0].browse_id, "VLPL111");
        assert_eq!(p1_items[0].author, "DJ Nova");
        assert_eq!(p1_items[0].song_count, "42 songs");
        assert_eq!(p1_items[1].browse_id, "VLPL222");
        assert_eq!(p1_tok.as_deref(), Some("pl_tok_page2"));

        // 2. Initial page with `continuationItemRenderer`
        let page1_cir = json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "contents": [
                                                mk_pl_item("VLPL333", "Chill Vibes", "Alice • 25 songs"),
                                                {
                                                    "continuationItemRenderer": {
                                                        "continuationEndpoint": {
                                                            "continuationCommand": { "token": "cir_tok_2" }
                                                        }
                                                    }
                                                }
                                            ]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let (cir_items, cir_tok) = parse_community_playlists_page_response(&page1_cir, false);
        assert_eq!(cir_items.len(), 1);
        assert_eq!(cir_tok.as_deref(), Some("cir_tok_2"));

        // 3. Continuation page via `musicShelfContinuation`
        let page2 = json!({
            "continuationContents": {
                "musicShelfContinuation": {
                    "contents": [
                        mk_pl_item("VLPL444", "Deep Focus", "Study Hub • 60 songs")
                    ],
                    "continuations": [{
                        "nextContinuationData": { "continuation": "pl_tok_page3" }
                    }]
                }
            }
        });
        let (p2_items, p2_tok) = parse_community_playlists_page_response(&page2, true);
        assert_eq!(p2_items.len(), 1);
        assert_eq!(p2_items[0].title, "Deep Focus");
        assert_eq!(p2_tok.as_deref(), Some("pl_tok_page3"));

        // 4. Continuation page via `appendContinuationItemsAction` + nested `continuationItemRenderer`
        let page3 = json!({
            "onResponseReceivedCommands": [{
                "appendContinuationItemsAction": {
                    "continuationItems": [
                        mk_pl_item("VLPL555", "Final Page Mix", "Curator • 15 songs"),
                        {
                            "continuationItemRenderer": {
                                "continuationEndpoint": {
                                    "continuationCommand": { "token": "pl_tok_page4" }
                                }
                            }
                        }
                    ]
                }
            }]
        });
        let (p3_items, p3_tok) = parse_community_playlists_page_response(&page3, true);
        assert_eq!(p3_items.len(), 1);
        assert_eq!(p3_items[0].id, "VLPL555");
        assert_eq!(p3_tok.as_deref(), Some("pl_tok_page4"));
    }

    #[test]
    fn artist_bio_disk_cache_hits_expires_prunes_and_roundtrips_atomically() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "frf_artist_bio_cache_test_{}_{}",
            std::process::id(),
            now_ms()
        ));
        let cache_path = tmp_dir.join("cache").join("artist_bios.json");

        let mk_detail = |name: &str, bio: &str| ArtistDetailData {
            name: name.to_string(),
            description: bio.to_string(),
            bio_url: Some(format!("https://en.wikipedia.org/wiki/{name}")),
            ..Default::default()
        };

        let t0: u64 = 1_700_000_000;
        let mut cache = ArtistBioDiskCache::new(cache_path.clone());
        cache.load_from_json_str(None, t0);

        // Insert 3 artists with cap = 2 -> oldest (t0) must be pruned, keeping t0+10 and t0+20
        let _ = cache.put_and_serialize(&["name:alpha".into()], mk_detail("Alpha", "Alpha bio text"), t0, 2);
        let _ = cache.put_and_serialize(&["name:beta".into()], mk_detail("Beta", "Beta bio text"), t0 + 10, 2);
        let (path, bytes) = cache
            .put_and_serialize(&["name:gamma".into()], mk_detail("Gamma", "Gamma bio text"), t0 + 20, 2)
            .expect("serialized cache bytes");
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.get("name:alpha", t0 + 20).is_none());
        assert_eq!(
            cache.get("name:beta", t0 + 20).map(|d| d.description),
            Some("Beta bio text".to_string())
        );
        assert_eq!(
            cache.get("name:gamma", t0 + 20).map(|d| d.description),
            Some("Gamma bio text".to_string())
        );

        // Atomic gzip write & reload from disk
        write_artist_bio_cache_atomic(&path, &bytes).expect("atomic disk write");
        assert!(cache_path.with_extension("json.gz").exists());
        let raw = read_artist_bio_cache_str(&cache_path).expect("read persisted gzip cache");

        // Hit just before 7-day boundary (6d 23h 59m 59s after Beta's fetched_at_secs)
        let just_before = t0 + 10 + ARTIST_BIO_CACHE_TTL_SECS - 1;
        let mut reloaded = ArtistBioDiskCache::new(cache_path.clone());
        reloaded.load_from_json_str(Some(&raw), just_before);
        assert_eq!(
            reloaded.get("name:beta", just_before).map(|d| d.name),
            Some("Beta".to_string())
        );
        assert_eq!(
            reloaded.get("name:gamma", just_before).map(|d| d.name),
            Some("Gamma".to_string())
        );

        // Exact 7-day expiry boundary for Beta (t0 + 10 + 7d): Beta expires, Gamma (t0 + 20) still valid
        let beta_expired = t0 + 10 + ARTIST_BIO_CACHE_TTL_SECS;
        assert!(reloaded.get("name:beta", beta_expired).is_none());
        assert!(reloaded.get("name:gamma", beta_expired).is_some());

        // Past 7 days for both -> loading auto-prunes all expired entries
        let all_expired = t0 + 20 + ARTIST_BIO_CACHE_TTL_SECS;
        let mut reloaded_expired = ArtistBioDiskCache::new(cache_path.clone());
        reloaded_expired.load_from_json_str(Some(&raw), all_expired);
        assert!(reloaded_expired.entries.is_empty());

        // Corrupt JSON never panics
        let mut corrupt = ArtistBioDiskCache::new(cache_path.clone());
        corrupt.load_from_json_str(Some("{corrupt json"), t0);
        assert!(corrupt.entries.is_empty());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn parse_top_result_card_handles_artist_song_album_and_playlist() {
        let artist_json = json!({
            "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
                "sectionListRenderer": { "contents": [{
                    "musicCardShelfRenderer": {
                        "title": { "runs": [{ "text": "Kendrick Lamar", "navigationEndpoint": { "browseEndpoint": { "browseId": "UC3lBXFDKsaE4ok7_kG9K4_g" } } }] },
                        "subtitle": { "runs": [{ "text": "Artist • 65M monthly listeners" }] }
                    }
                }]}
            }}}]}}
        });
        assert!(matches!(
            parse_top_result_card(&artist_json),
            Some(TopResultCard::Artist(ref a)) if a.name == "Kendrick Lamar" && a.id.starts_with("UC")
        ));

        let song_json = json!({
            "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
                "sectionListRenderer": { "contents": [{
                    "musicCardShelfRenderer": {
                        "title": { "runs": [{ "text": "Doja", "navigationEndpoint": { "watchEndpoint": { "videoId": "NAIApQK9FrI" } } }] },
                        "subtitle": { "runs": [{ "text": "Song • $NOT & A$AP Rocky • 2:52" }] }
                    }
                }]}
            }}}]}}
        });
        assert!(matches!(
            parse_top_result_card(&song_json),
            Some(TopResultCard::Song(ref t)) if t.title == "Doja" && t.youtube_id.as_deref() == Some("NAIApQK9FrI") && (t.duration - 172.0).abs() < 0.1
        ));

        let album_json = json!({
            "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
                "sectionListRenderer": { "contents": [{
                    "musicCardShelfRenderer": {
                        "title": { "runs": [{ "text": "DAMN.", "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_abc123" } } }] },
                        "subtitle": { "runs": [{ "text": "Album • Kendrick Lamar • 2017" }] }
                    }
                }]}
            }}}]}}
        });
        assert!(matches!(
            parse_top_result_card(&album_json),
            Some(TopResultCard::Album(ref al)) if al.title == "DAMN." && al.id == "MPREb_abc123"
        ));
    }

    #[test]
    fn parse_spelling_suggestion_extracts_did_you_mean_and_showing_for() {
        let data = json!({
            "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "tabRenderer": { "content": {
                "sectionListRenderer": { "contents": [{
                    "itemSectionRenderer": { "contents": [
                        { "didYouMeanRenderer": { "correctedQuery": { "runs": [{ "text": "kendrick lamar" }] } } },
                        { "showingResultsForRenderer": { "correctedQuery": { "runs": [{ "text": "Kendrick Lamar" }] } } }
                    ]}
                }]}
            }}}]}}
        });
        let (dym, srf) = parse_spelling_suggestion(&data);
        assert_eq!(dym.as_deref(), Some("kendrick lamar"));
        assert_eq!(srf.as_deref(), Some("Kendrick Lamar"));
    }

    #[test]
    fn dedupe_and_rank_search_tracks_prefers_official_and_drops_duplicates() {
        let mk = |id: &str, title: &str, artist: &str, dur: f64| Track {
            id: format!("yt-{id}"),
            title: title.into(),
            artist: artist.into(),
            album: "Unknown Album".into(),
            duration: dur,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        };
        let input = vec![
            mk("k1", "HUMBLE. (Karaoke Version)", "Karaoke Channel", 177.0),
            mk("s1", "HUMBLE. (Slowed + Reverb)", "Slowed Edits", 210.0),
            mk("o2", "HUMBLE.", "Kendrick Lamar", 177.5),
            mk("o1", "HUMBLE.", "Kendrick Lamar", 177.0),
        ];
        let ranked = dedupe_and_rank_search_tracks("Kendrick Lamar - HUMBLE.", input);
        assert_eq!(ranked[0].title, "HUMBLE.");
        // o1 and o2 collapse as same normalized title + lead artist + duration bucket
        assert_eq!(ranked.iter().filter(|t| t.title == "HUMBLE.").count(), 1);
        assert!(ranked.iter().position(|t| t.id == "yt-k1").unwrap() > 0);
    }

    #[test]
    fn insert_ttl_lru_prunes_expired_and_evicts_oldest() {
        let mut cache: HashMap<String, (i32, u64)> = HashMap::new();
        insert_ttl_lru(&mut cache, "old".into(), 1, 100, 1000, 2);
        insert_ttl_lru(&mut cache, "mid".into(), 2, 500, 1000, 2);
        insert_ttl_lru(&mut cache, "new".into(), 3, 900, 1000, 2);
        assert!(!cache.contains_key("old"));
        assert_eq!(cache.len(), 2);
        // After TTL passes for "mid", inserting "fresh" prunes "mid" automatically.
        insert_ttl_lru(&mut cache, "fresh".into(), 4, 1600, 1000, 2);
        assert!(!cache.contains_key("mid"));
        assert!(cache.contains_key("new"));
        assert!(cache.contains_key("fresh"));
    }

    #[test]
    fn artist_bio_cache_writes_gzip_and_migrates_legacy_json() {
        let dir = std::env::temp_dir().join(format!("frf_bio_gz_{}", now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("artist_bios.json");
        let gz = dir.join("artist_bios.json.gz");
        let payload = "{\"a\":\"value\"}".repeat(80);
        std::fs::write(&legacy, payload.as_bytes()).unwrap();
        assert_eq!(read_artist_bio_cache_str(&legacy).as_deref(), Some(payload.as_str()));

        write_artist_bio_cache_atomic(&legacy, payload.as_bytes()).unwrap();
        assert!(gz.exists());
        assert!(!legacy.exists(), "legacy uncompressed file should be removed after migration");
        assert!(std::fs::metadata(&gz).unwrap().len() < payload.len() as u64 / 3);
        assert_eq!(read_artist_bio_cache_str(&legacy).as_deref(), Some(payload.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn insert_stream_lru(
    cache: &mut HashMap<String, CachedStream>,
    youtube_id: &str,
    audio: ResolvedAudio,
    expires_ms: u64,
    now: u64,
    max_entries: usize,
) {
    if !cache.contains_key(youtube_id) && cache.len() >= max_entries {
        if let Some(oldest_k) = cache
            .iter()
            .min_by_key(|(_, v)| v.last_used_ms)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest_k);
        }
    }
    cache.insert(
        youtube_id.to_string(),
        CachedStream {
            audio,
            expires_ms,
            last_used_ms: now,
        },
    );
}
