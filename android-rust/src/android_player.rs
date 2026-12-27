//! Android playback controller facade & extensions over the shared pure-Rust `NativePlayer`.
//!
//! Reuses 100% of `pc-rust-native`'s battle-tested `NativePlayer` (library, playlists, favorites,
//! downloads, smart downloads, offline-only mode, play history, Jump Back In, listening stats,
//! bookmarks, A-B loop, sleep timer, alarm, 5-band EQ + custom presets + per-device profiles,
//! WSOLA pitch-preserving speed, dual-deck overlapping crossfade, zero-gap gapless, balance, mono,
//! UPnP/DLNA Cast, FRFSYNC1 device sync, JSON backup, local audio probing) and adds Android-native
//! integration (AudioFocus ducking/resume, becoming noisy pause, Bluetooth/USB output profile
//! switching, MediaSession/Notification/Widget sync, exact AlarmManager sync, Lyric Card share,
//! live Android RAM/audio diagnostics).

use crate::android_platform::{MediaSessionState, PlatformBridge, PlatformEvent};
use crate::covers::CoverCache;
use crate::lyric_card::{self, LyricCardInput};
use crate::mirrors::DEFAULT_WEB_UA;
use crate::models::Track;
use crate::native_downloads::DownloadManager;
use crate::storage::{self, Store};
use crate::yt_native::YouTubeEngine;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub type AndroidPlayer = crate::native_player::NativePlayer;

pub use crate::native_player::{
    local_hour_now, local_utc_offset_secs, AlarmConfig, AlarmRingingState, CustomEqPreset,
    DeviceAudioProfile, FollowedArtist, ImportSongDraft, ListeningStatsSummary, LyricsFsLayout,
    PlayHistoryEntry, RecentCollectionEntry, RecentSearchItem, TrackBookmark, UiSnapshot,
    DAY_NAMES,
};

pub fn format_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00".into();
    }
    let total = sec.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Tracks transient Android audio focus state (ducking during navigation prompts, auto-resume
/// after phone calls / transient focus loss).
pub struct AudioFocusState {
    ducked: AtomicBool,
    paused_by_transient_loss: AtomicBool,
    pre_duck_fade_bits: AtomicU32,
}

impl AudioFocusState {
    const fn new() -> Self {
        Self {
            ducked: AtomicBool::new(false),
            paused_by_transient_loss: AtomicBool::new(false),
            pre_duck_fade_bits: AtomicU32::new(1.0f32.to_bits()),
        }
    }
}

static AUDIO_FOCUS: AudioFocusState = AudioFocusState::new();
static GLOBAL_PLAYER: OnceLock<Mutex<Weak<AndroidPlayer>>> = OnceLock::new();

pub fn register_global_player(player: &Arc<AndroidPlayer>) {
    let cell = GLOBAL_PLAYER.get_or_init(|| Mutex::new(Weak::new()));
    *cell.lock().unwrap() = Arc::downgrade(player);
}

pub fn global_player() -> Option<Arc<AndroidPlayer>> {
    GLOBAL_PLAYER.get()?.lock().ok()?.upgrade()
}

/// Build the full 12-field `MediaSessionState` for Android `PlaybackService` & `PlayerWidgetProvider`.
pub fn build_media_session_state(
    player: &AndroidPlayer,
    platform: &PlatformBridge,
) -> Option<MediaSessionState> {
    let snap = player.cached_snapshot();
    let track = snap.current_track.as_ref()?;
    let (pos, dur) = player.live_timing(snap.duration);
    let cover_url = track.cover_url.clone().unwrap_or_default();
    let cover_path = resolve_cached_cover_path(&cover_url, &platform.cache_dir(), &platform.files_dir());
    let has_next = !snap.queue.is_empty()
        && (snap.queue_index + 1 < snap.queue.len()
            || snap.repeat_mode != crate::models::RepeatMode::Off);
    let has_prev = !snap.queue.is_empty();
    Some(MediaSessionState {
        track_id: track.id.clone(),
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        cover_url,
        cover_path,
        playing: snap.is_playing,
        position_sec: pos,
        duration_sec: dur.max(0.0),
        speed: snap.settings.playback_speed.clamp(0.5, 2.0),
        has_next,
        has_prev,
    })
}

fn resolve_cached_cover_path(
    cover_url: &str,
    cache_dir: &std::path::Path,
    files_dir: &std::path::Path,
) -> String {
    if cover_url.is_empty() {
        return String::new();
    }
    if !cover_url.starts_with("http://") && !cover_url.starts_with("https://") {
        if std::path::Path::new(cover_url).exists() {
            return cover_url.to_string();
        }
        return String::new();
    }
    // Check CoverCache disk locations if artwork was already fetched.
    if let Some(key) = crate::covers::offline_cover_filename(cover_url) {
        for root in [cache_dir.join("covers"), files_dir.join("covers")] {
            let p = root.join(&key);
            if p.exists() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    String::new()
}

/// Sync Android local timezone offset into `native_player` so Music Alarm, Home greeting, and
/// History day grouping match the phone's wall-clock timezone.
pub fn refresh_android_utc_offset() {
    #[cfg(target_os = "android")]
    {
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut local_tm: libc::tm = std::mem::zeroed();
            if !libc::localtime_r(&now, &mut local_tm).is_null() {
                crate::native_player::set_local_utc_offset_secs(local_tm.tm_gmtoff as i64);
            }
        }
    }
}

/// Initialize Tokio runtime, HTTP client (rustls + WebPKI roots), Store (using Android `filesDir`),
/// YouTubeEngine, DownloadManager, AndroidPlayer, and CoverCache (using Android `cacheDir`).
pub fn start_android_runtime_and_player(
    platform: Arc<PlatformBridge>,
) -> Result<(tokio::runtime::Runtime, Arc<AndroidPlayer>, Arc<CoverCache>), String> {
    refresh_android_utc_offset();
    storage::set_app_data_dir_override(platform.files_dir());
    PlatformBridge::install_global(platform.clone());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        // Picture decoding runs here; fewer at once keeps the memory peak down.
        .max_blocking_threads(6)
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime init failed: {e}"))?;
    // Return freed memory to Android now and then (decoding pictures leaves a lot behind).
    rt.spawn(async {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            crate::android_platform::release_free_memory();
        }
    });
    let handle = rt.handle().clone();

    let http_client = reqwest::Client::builder()
        .user_agent(DEFAULT_WEB_UA)
        .tcp_nodelay(true)
        .connect_timeout(std::time::Duration::from_secs(8))
        .pool_max_idle_per_host(6)
        .pool_idle_timeout(std::time::Duration::from_secs(45))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("reqwest client init failed: {e}"))?;

    let store = Store::load_default();
    let youtube = YouTubeEngine::new(http_client.clone(), store.clone());
    youtube.warmup(&handle);
    let downloads = DownloadManager::new(http_client.clone(), store.clone(), youtube.clone());
    let player = AndroidPlayer::start(
        store,
        youtube,
        downloads,
        http_client.clone(),
        handle.clone(),
    )?;
    // Android uses hardware media volume for muting; never start stuck at 0% from a legacy session.
    if player.cached_snapshot().volume <= 0.001 {
        player.set_volume(0.85);
    }

    register_global_player(&player);
    // Use Android cacheDir for cover art so Android Storage Settings can purge image cache safely.
    let covers = CoverCache::new_with_dir(
        http_client,
        handle,
        Some(platform.cache_dir().join("covers")),
    );

    // Sync persisted alarm & request initial audio route + alarm state from Android Java shell.
    let alarm_cfg = player.alarm_config();
    if alarm_cfg.enabled {
        platform.schedule_alarm(&alarm_cfg);
    }
    platform.query_output_device();
    platform.query_alarm_state();

    Ok((rt, player, covers))
}

/// Android-specific convenience extensions implemented directly on `Arc<AndroidPlayer>`.
pub trait AndroidPlayerExt {
    fn handle_platform_event(&self, platform: &PlatformBridge, ev: &PlatformEvent);
    fn sync_media_session_now(&self, platform: &PlatformBridge);
    fn sync_alarm_to_android(&self, platform: &PlatformBridge);
    fn save_alarm_and_sync(&self, cfg: AlarmConfig, platform: &PlatformBridge);
    fn dismiss_alarm_and_sync(&self, platform: &PlatformBridge);
    fn snooze_alarm_and_sync(&self, platform: &PlatformBridge);
    fn tick_background(&self, platform: &PlatformBridge);
    fn build_health_report_android(&self, platform: &PlatformBridge) -> String;
    fn render_and_share_lyric_card(
        &self,
        input: LyricCardInput,
        covers: &CoverCache,
        platform: &PlatformBridge,
    ) -> Result<String, String>;
    fn is_wifi_only_blocked(&self, platform: &PlatformBridge) -> bool;
    fn import_local_audio_files(&self, paths: Vec<PathBuf>) -> Vec<Track>;
}

impl AndroidPlayerExt for Arc<AndroidPlayer> {
    fn handle_platform_event(&self, platform: &PlatformBridge, ev: &PlatformEvent) {
        match ev {
            PlatformEvent::MediaAction(action) => match action.as_str() {
                "play" => {
                    platform.request_audio_focus();
                    self.play();
                }
                "pause" => {
                    self.pause();
                }
                "toggle" => {
                    if !self.cached_snapshot().is_playing {
                        platform.request_audio_focus();
                    }
                    self.toggle_play();
                }
                "next" => self.next_track(),
                "prev" => self.previous_track(),
                "stop" => {
                    self.stop_playback();
                    platform.stop_media_service();
                }
                _ => {}
            },
            PlatformEvent::MediaSeek(pos) => {
                self.seek_to(*pos);
                self.sync_media_session_now(platform);
            }
            PlatformEvent::AudioFocus(state) => match state.as_str() {
                "loss" => {
                    AUDIO_FOCUS.paused_by_transient_loss.store(false, Ordering::Relaxed);
                    AUDIO_FOCUS.ducked.store(false, Ordering::Relaxed);
                    self.audio.set_fade_multiplier(1.0);
                    if self.cached_snapshot().is_playing {
                        self.pause();
                    }
                }
                "loss_transient" => {
                    if self.cached_snapshot().is_playing {
                        AUDIO_FOCUS.paused_by_transient_loss.store(true, Ordering::Relaxed);
                        self.pause();
                    }
                }
                "loss_transient_can_duck" => {
                    if !AUDIO_FOCUS.ducked.swap(true, Ordering::Relaxed) {
                        AUDIO_FOCUS
                            .pre_duck_fade_bits
                            .store(1.0f32.to_bits(), Ordering::Relaxed);
                        self.audio.set_fade_multiplier(0.25);
                    }
                }
                "gain" => {
                    if AUDIO_FOCUS.ducked.swap(false, Ordering::Relaxed) {
                        let restore = f32::from_bits(
                            AUDIO_FOCUS.pre_duck_fade_bits.load(Ordering::Relaxed),
                        )
                        .clamp(0.2, 1.0);
                        self.audio.set_fade_multiplier(restore);
                    }
                    if AUDIO_FOCUS.paused_by_transient_loss.swap(false, Ordering::Relaxed) {
                        self.play();
                    }
                }
                _ => {}
            },
            PlatformEvent::BecomingNoisy => {
                // Pause immediately when wired headphones / Bluetooth detach so audio never blasts speakers.
                AUDIO_FOCUS.paused_by_transient_loss.store(false, Ordering::Relaxed);
                if self.cached_snapshot().is_playing {
                    self.pause();
                }
            }
            PlatformEvent::OutputDeviceChanged { key: _, name, kind } => {
                crate::android_audio::set_reported_output_device(name, kind);
                if self.per_device_profiles_enabled() {
                    self.set_audio_device(name);
                }
            }
            PlatformEvent::NetworkState {
                online,
                metered,
                wifi,
            } => {
                platform.update_network_state(*online, *metered, *wifi);
            }
            PlatformEvent::PermissionResult {
                permission,
                granted,
            } => {
                platform.update_permission(permission, *granted);
            }
            PlatformEvent::AlarmState {
                enabled,
                can_schedule_exact,
                next_at_ms,
            } => {
                platform.update_alarm_state(*enabled, *can_schedule_exact, *next_at_ms);
            }
            PlatformEvent::AlarmFired { snooze: _ } => {
                let cfg = self.alarm_config();
                platform.request_audio_focus();
                self.trigger_alarm_playback(&cfg);
                self.sync_media_session_now(platform);
            }
            PlatformEvent::AlarmAction(action) => match action.as_str() {
                "snooze" => self.snooze_alarm_and_sync(platform),
                _ => self.dismiss_alarm_and_sync(platform),
            },
            PlatformEvent::IncomingAudioFiles(files) => {
                let paths: Vec<PathBuf> = files.iter().map(|f| PathBuf::from(&f.path)).collect();
                let imported = self.import_local_audio_files(paths);
                if !imported.is_empty() {
                    platform.request_audio_focus();
                    self.play_queue(imported, 0);
                }
            }
            // UI-driven modal/sheet events are forwarded to MobileApp via platform.push_ui_event.
            PlatformEvent::PickedAudioFiles(_)
            | PlatformEvent::PickedImage { .. }
            | PlatformEvent::PickedBackupJson(_)
            | PlatformEvent::BackupSaved { .. }
            | PlatformEvent::PickedLrcFile { .. }
            | PlatformEvent::DeviceAudioScanned(_)
            | PlatformEvent::ClipboardText { .. } => {}
        }
    }

    fn sync_media_session_now(&self, platform: &PlatformBridge) {
        if let Some(state) = build_media_session_state(self, platform) {
            platform.update_media_state(state);
        }
    }

    fn sync_alarm_to_android(&self, platform: &PlatformBridge) {
        let cfg = self.alarm_config();
        platform.schedule_alarm(&cfg);
    }

    fn save_alarm_and_sync(&self, cfg: AlarmConfig, platform: &PlatformBridge) {
        let copy = cfg.clone();
        self.save_alarm_config(cfg);
        platform.schedule_alarm(&copy);
    }

    fn dismiss_alarm_and_sync(&self, platform: &PlatformBridge) {
        self.dismiss_alarm(false);
        platform.stop_alarm_ringing();
    }

    fn snooze_alarm_and_sync(&self, platform: &PlatformBridge) {
        let mins = self
            .active_alarm_ringing()
            .map(|r| r.snooze_minutes)
            .unwrap_or_else(|| self.alarm_config().snooze_minutes);
        self.dismiss_alarm(true);
        platform.snooze_alarm(mins);
    }

    fn tick_background(&self, platform: &PlatformBridge) {
        self.sync_media_session_now(platform);
    }

    fn build_health_report_android(&self, platform: &PlatformBridge) -> String {
        let snap = self.cached_snapshot();
        let tele = platform.telemetry(self.output_sample_rate());
        let stream_info = self
            .current_stream_info()
            .map(|i| i.detail_line())
            .unwrap_or_else(|| "Idle".to_string());
        let stream_src = self
            .current_stream_source()
            .unwrap_or_else(|| "None".to_string());
        let ok_count = snap.health_events.iter().filter(|e| e.ok).count();
        let fail_count = snap.health_events.len().saturating_sub(ok_count);

        let mut lines = vec![
            "FRF Music Android (Pure-Rust v7.0.0) Playback Health Report".to_string(),
            format!("RAM: {:.1} MB RSS / {:.1} MB VSS", tele.rss_mb, tele.vss_mb),
            format!(
                "Audio Backend: {} @ {} Hz ({} / {})",
                tele.audio_backend,
                tele.audio_output_rate,
                tele.audio_device_name,
                tele.audio_device_kind
            ),
            format!("Active Stream: {} [Source: {}]", stream_info, stream_src),
            format!(
                "Network: {} (Wi-Fi: {}, Metered: {})",
                if tele.network_online { "Online" } else { "Offline" },
                tele.network_wifi,
                tele.network_metered
            ),
            format!(
                "Offline Cache: {} tracks ({})",
                snap.downloads.len(),
                format_bytes(snap.offline_bytes)
            ),
            format!(
                "Library: {} tracks, {} playlists, {} favorites",
                snap.tracks.len(),
                snap.playlists.len(),
                snap.favorites.len()
            ),
            format!(
                "Health Events: {} ok / {} errors (recent {})",
                ok_count,
                fail_count,
                snap.health_events.len()
            ),
        ];

        for ev in snap.health_events.iter().rev().take(12) {
            let status = if ev.ok { "OK" } else { "ERR" };
            let err = ev.error.as_deref().unwrap_or("");
            lines.push(format!("  [{status}] {} ({} ms) {err}", ev.source, ev.ms));
        }
        lines.join("\n")
    }

    fn render_and_share_lyric_card(
        &self,
        input: LyricCardInput,
        _covers: &CoverCache,
        platform: &PlatformBridge,
    ) -> Result<String, String> {
        let dir = platform.cache_dir().join("lyric_cards");
        let _ = std::fs::create_dir_all(&dir);
        let safe_name: String = input
            .title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(36)
            .collect();
        let file_name = if safe_name.is_empty() {
            "lyric_card.png".to_string()
        } else {
            format!("{safe_name}.png")
        };
        let out_path = dir.join(file_name);
        let cover_bytes = input.cover_url.as_deref().and_then(|u| {
            let p = resolve_cached_cover_path(u, &platform.cache_dir(), &platform.files_dir());
            if !p.is_empty() {
                std::fs::read(p).ok()
            } else {
                None
            }
        });
        let img = lyric_card::render_lyric_card_rgba(&input, cover_bytes.as_deref())?;
        img.save(&out_path)
            .map_err(|e| format!("Failed to save lyric card PNG: {e}"))?;
        let abs = out_path.to_string_lossy().into_owned();
        platform.share_image(&abs, &format!("{} — {}", input.title, input.artist));
        Ok(abs)
    }

    fn is_wifi_only_blocked(&self, platform: &PlatformBridge) -> bool {
        let wifi_only = self.cached_snapshot().settings.auto_download_wifi_only;
        wifi_only && !platform.is_wifi()
    }

    fn import_local_audio_files(&self, paths: Vec<PathBuf>) -> Vec<Track> {
        let audio_paths = crate::effects::collect_audio_files_recursive(&paths);
        if audio_paths.is_empty() {
            return Vec::new();
        }
        let drafts = self.probe_import_drafts(audio_paths);
        self.commit_import_drafts(drafts)
    }
}

/// Called by the `win_integration` compatibility shim in `lib.rs` whenever `NativePlayer`
/// updates playback/track metadata, automatically keeping Android MediaSession + Notification +
/// Home Screen Widget synced with zero duplicate logic.
pub fn publish_now_playing_from_shim(
    title: &str,
    artist: &str,
    album: &str,
    cover_url: Option<&str>,
    playing: bool,
    elapsed_secs: f64,
    duration_secs: f64,
) {
    let Some(platform) = PlatformBridge::global() else {
        return;
    };
    if title.is_empty() && !playing {
        return;
    }
    if let Some(player) = global_player() {
        if let Some(full) = build_media_session_state(&player, &platform) {
            platform.update_media_state(full);
            return;
        }
    }
    platform.update_media_state(MediaSessionState {
        track_id: String::new(),
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        cover_url: cover_url.unwrap_or("").to_string(),
        cover_path: String::new(),
        playing,
        position_sec: elapsed_secs,
        duration_sec: duration_secs,
        speed: 1.0,
        has_next: true,
        has_prev: true,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_time_and_bytes_work_cleanly() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(65.9), "1:05");
        assert_eq!(format_time(3661.0), "1:01:01");
        assert_eq!(format_time(f64::NAN), "0:00");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }
}
