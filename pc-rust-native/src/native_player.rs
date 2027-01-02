use crate::audio::{AudioEngine, AudioEvent, AudioSource};
use crate::cast::{self, CastDevice};
use crate::device_sync::{self, SyncSummary};
use crate::models::{
    ActiveDownload, EqualizerSettings, HealthEvent, Playlist, RepeatMode, SettingsState, Track,
};
use crate::native_downloads::DownloadManager;
use crate::storage::{now_ms, Store};
use crate::yt_native::YouTubeEngine;
use egui;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEqPreset {
    pub name: String,
    pub bands: Vec<f32>,
    #[serde(default)]
    pub bass_boost: f32,
    #[serde(default)]
    pub surround: f32,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayHistoryEntry {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub duration: f64,
    pub played_at_secs: u64,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentCollectionEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    pub kind: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    pub opened_at_secs: u64,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAudioProfile {
    #[serde(default = "def_profile_vol")]
    pub volume: f32,
    #[serde(default = "def_profile_preset")]
    pub eq_preset: String,
    #[serde(default = "def_profile_bands")]
    pub eq_bands: Vec<f32>,
    #[serde(default = "def_true")]
    pub eq_enabled: bool,
    #[serde(default)]
    pub eq_bass_boost: f32,
    #[serde(default)]
    pub eq_surround: f32,
    #[serde(default)]
    pub balance: f32,
    #[serde(default)]
    pub mono: bool,
    #[serde(default = "def_true")]
    pub preserve_pitch: bool,
}

fn def_profile_vol() -> f32 {
    0.85
}
fn def_profile_preset() -> String {
    "flat".into()
}
fn def_profile_bands() -> Vec<f32> {
    vec![0.0; 5]
}

impl Default for DeviceAudioProfile {
    fn default() -> Self {
        Self {
            volume: def_profile_vol(),
            eq_preset: def_profile_preset(),
            eq_bands: def_profile_bands(),
            eq_enabled: true,
            eq_bass_boost: 0.0,
            eq_surround: 0.0,
            balance: 0.0,
            mono: false,
            preserve_pitch: true,
        }
    }
}

fn probe_local_metadata(
    path: &std::path::Path,
    track_id: &str,
    covers_dir: &std::path::Path,
) -> (Option<String>, Option<String>, Option<String>, Option<String>, f64, Option<String>) {
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::{MetadataOptions, StandardTagKey};
    use symphonia::core::probe::Hint;

    let Ok(file) = std::fs::File::open(path) else {
        return (None, None, None, None, 0.0, None);
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Ok(mut probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) else {
        return (None, None, None, None, 0.0, None);
    };

    let mut duration = 0.0;
    for tr in probed.format.tracks() {
        if tr.codec_params.codec != CODEC_TYPE_NULL {
            if let (Some(frames), Some(tb)) = (tr.codec_params.n_frames, tr.codec_params.time_base) {
                if tb.denom > 0 {
                    duration = (frames as f64 / tb.denom as f64) * (tb.numer as f64);
                }
            }
            break;
        }
    }

    let mut title = None;
    let mut artist = None;
    let mut album = None;
    let mut genre = None;
    let mut cover_path = None;

    let mut apply_rev = |rev: &symphonia::core::meta::MetadataRevision| {
        for tag in rev.tags() {
            let val = tag.value.to_string().trim().to_string();
            if val.is_empty() {
                continue;
            }
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if title.is_none() => title = Some(val),
                Some(StandardTagKey::Artist) if artist.is_none() => artist = Some(val),
                Some(StandardTagKey::AlbumArtist) if artist.is_none() => artist = Some(val),
                Some(StandardTagKey::Album) if album.is_none() => album = Some(val),
                Some(StandardTagKey::Genre) if genre.is_none() => genre = Some(val),
                _ => {}
            }
        }
        if cover_path.is_none() {
            if let Some(vis) = rev.visuals().first() {
                if !vis.data.is_empty() {
                    let _ = std::fs::create_dir_all(covers_dir);
                    let mt = vis.media_type.to_ascii_lowercase();
                    let ext = if mt.contains("png") {
                        "png"
                    } else if mt.contains("webp") {
                        "webp"
                    } else {
                        "jpg"
                    };
                    let out = covers_dir.join(format!("{track_id}.{ext}"));
                    if std::fs::write(&out, &vis.data).is_ok() {
                        cover_path = Some(out.to_string_lossy().into_owned());
                    }
                }
            }
        }
    };

    if let Some(rev) = probed.format.metadata().current() {
        apply_rev(rev);
    }
    if let Some(meta) = probed.metadata.get() {
        if let Some(rev) = meta.current() {
            apply_rev(rev);
        }
    }

    (title, artist, album, genre, duration, cover_path)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlarmConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "def_alarm_hour")]
    pub hour: u8,
    #[serde(default)]
    pub minute: u8,
    #[serde(default)]
    pub days: Vec<u8>, // 0=Sun .. 6=Sat; empty = once
    #[serde(default = "def_alarm_source")]
    pub source_type: String, // "liked" | "playlist"
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub source_title: Option<String>,
    #[serde(default = "def_alarm_ramp")]
    pub ramp_seconds: u32,
    #[serde(default = "def_alarm_snooze")]
    pub snooze_minutes: u32,
    #[serde(default)]
    pub last_fired_key: Option<String>,
}

fn def_alarm_hour() -> u8 {
    7
}
fn def_alarm_source() -> String {
    "liked".into()
}
fn def_alarm_ramp() -> u32 {
    30
}
fn def_alarm_snooze() -> u32 {
    10
}

impl Default for AlarmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hour: 7,
            minute: 30,
            days: vec![1, 2, 3, 4, 5],
            source_type: "liked".into(),
            source_id: None,
            source_title: None,
            ramp_seconds: 30,
            snooze_minutes: 10,
            last_fired_key: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AlarmRingingState {
    pub label: String,
    pub hour: u8,
    pub minute: u8,
    pub snooze_minutes: u32,
    pub started_ms: u64,
    pub ramp_seconds: u32,
    pub target_volume: f32,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsFsLayout {
    #[serde(default = "def_one_f32")]
    pub cover_scale: f32,
    #[serde(default = "def_one_f32")]
    pub lyrics_scale: f32,
}

fn def_one_f32() -> f32 {
    1.0
}

impl Default for LyricsFsLayout {
    fn default() -> Self {
        Self {
            cover_scale: 1.0,
            lyrics_scale: 1.0,
        }
    }
}

pub const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

#[cfg(windows)]
fn local_clock_now() -> (String, u8, u8, u8) {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTime);
    }
    let mut st = SystemTime::default();
    unsafe {
        GetLocalTime(&mut st);
    }
    let key = format!("{:04}-{:02}-{:02} {:02}:{:02}", st.year, st.month, st.day, st.hour, st.minute);
    (key, st.hour as u8, st.minute as u8, (st.day_of_week % 7) as u8)
}

#[cfg(not(windows))]
static LOCAL_UTC_OFFSET_OVERRIDE: std::sync::atomic::AtomicI64 =
    std::sync::atomic::AtomicI64::new(0);

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn set_local_utc_offset_secs(offset_secs: i64) {
    LOCAL_UTC_OFFSET_OVERRIDE.store(offset_secs.clamp(-14 * 3600, 14 * 3600), Ordering::Relaxed);
}

#[cfg(not(windows))]
fn local_clock_now() -> (String, u8, u8, u8) {
    let offset = local_utc_offset_secs();
    let sec = ((now_ms() / 1000) as i64 + offset).max(0) as u64;
    let tod = sec % 86_400;
    let h = (tod / 3600) as u8;
    let m = ((tod % 3600) / 60) as u8;
    let wd = (((sec / 86_400) + 4) % 7) as u8;
    (format!("{}-{h:02}:{m:02}", day_key_from_unix(sec)), h, m, wd)
}

pub fn local_hour_now() -> u8 {
    local_clock_now().1
}

#[cfg(windows)]
pub fn local_utc_offset_secs() -> i64 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTime);
        fn GetSystemTime(lp_system_time: *mut SystemTime);
    }
    let mut local_st = SystemTime::default();
    let mut utc_st = SystemTime::default();
    unsafe {
        GetLocalTime(&mut local_st);
        GetSystemTime(&mut utc_st);
    }
    let local_secs = civil_days_from_ymd(
        local_st.year as i64,
        local_st.month as i64,
        local_st.day as i64,
    ) * 86_400
        + local_st.hour as i64 * 3600
        + local_st.minute as i64 * 60
        + local_st.second as i64;
    let utc_secs = civil_days_from_ymd(
        utc_st.year as i64,
        utc_st.month as i64,
        utc_st.day as i64,
    ) * 86_400
        + utc_st.hour as i64 * 3600
        + utc_st.minute as i64 * 60
        + utc_st.second as i64;
    let diff = local_secs - utc_secs;
    ((diff + if diff >= 0 { 30 } else { -30 }) / 60) * 60
}

#[cfg(not(windows))]
pub fn local_utc_offset_secs() -> i64 {
    LOCAL_UTC_OFFSET_OVERRIDE.load(Ordering::Relaxed)
}

impl AlarmConfig {
    pub fn describe_next(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let (_, cur_h, cur_m, cur_d) = local_clock_now();
        let cur_total = cur_h as u16 * 60 + cur_m as u16;
        let target_total = self.hour as u16 * 60 + self.minute as u16;
        let hm = format!("{:02}:{:02}", self.hour, self.minute);
        if self.days.is_empty() {
            return Some(if target_total > cur_total {
                format!("Today {hm}")
            } else {
                format!("Tomorrow {hm}")
            });
        }
        for off in 0..7u8 {
            let d = (cur_d + off) % 7;
            if self.days.contains(&d) && (off > 0 || target_total > cur_total) {
                return Some(match off {
                    0 => format!("Today {hm}"),
                    1 => format!("Tomorrow {hm}"),
                    _ => format!("{} {hm}", DAY_NAMES[d as usize]),
                });
            }
        }
        None
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcLayoutPrefs {
    #[serde(default = "def_sidebar_w")]
    pub sidebar_width: f32,
    #[serde(default = "def_true")]
    pub sidebar_open: bool,
    #[serde(default = "def_player_w")]
    pub player_width: f32,
    #[serde(default = "def_true")]
    pub player_open: bool,
}

fn def_sidebar_w() -> f32 { 224.0 }
fn def_player_w() -> f32 { 320.0 }
fn def_true() -> bool { true }

impl Default for PcLayoutPrefs {
    fn default() -> Self {
        Self {
            sidebar_width: 224.0,
            sidebar_open: true,
            player_width: 320.0,
            player_open: true,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentSearchItem {
    pub kind: String, // "track" | "artist"
    #[serde(default)]
    pub track: Option<Track>,
    #[serde(default)]
    pub artist_name: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub at: u64,
}

impl RecentSearchItem {
    pub fn key(&self) -> String {
        if self.kind == "track" {
            format!(
                "t:{}",
                self.track.as_ref().map(|t| t.id.as_str()).unwrap_or("")
            )
        } else {
            format!(
                "a:{}",
                self.artist_name
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            )
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportSongDraft {
    pub path: std::path::PathBuf,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: Option<String>,
    pub duration: f64,
    pub embedded_cover: Option<String>,
    pub custom_cover: Option<String>,
}

#[derive(Clone, Default)]
pub struct ListeningStatsSummary {
    pub today_secs: u64,
    pub week_secs: u64,
    pub month_secs: u64,
    pub total_secs: u64,
    pub streak_days: u32,
    pub longest_streak: u32,
    pub last14: Vec<(String, String, u64)>,
    pub top_artists: Vec<(String, u64)>,
    pub top_songs: Vec<(Track, u32)>,
}

fn civil_days_from_ymd(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_days_from_key(k: &str) -> Option<i64> {
    let mut parts = k.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    Some(civil_days_from_ymd(y, m, d))
}

fn day_key_from_unix(unix_secs: u64) -> String {
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Default)]
struct PlaybackState {
    queue: Vec<Track>,
    queue_index: usize,
    current_track: Option<Track>,
    is_playing: bool,
    is_resolving: bool,
    download_status: Option<String>,
    duration_override: Option<f64>,
    repeat_mode: RepeatMode,
    is_shuffle: bool,
    is_smart_shuffle: bool,
    smart_suggested_ids: HashSet<String>,
    volume: f32,
    retried_track_id: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackBookmark {
    pub time_sec: f64,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FollowedArtist {
    pub name: String,
    #[serde(default)]
    pub photo: Option<String>,
}

#[derive(Clone)]
pub struct UiSnapshot {
    pub current_track: Option<Track>,
    pub queue: Vec<Track>,
    pub queue_index: usize,
    pub is_playing: bool,
    pub is_resolving: bool,
    pub current_time: f64,
    pub duration: f64,
    pub volume: f32,
    pub repeat_mode: RepeatMode,
    pub is_shuffle: bool,
    pub is_smart_shuffle: bool,
    pub smart_suggested_ids: HashSet<String>,
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub favorites: Vec<String>,
    pub downloads: Vec<String>,
    pub recently_played: Vec<Track>,
    pub play_counts: HashMap<String, u32>,
    pub track_store: HashMap<String, Track>,
    pub settings: SettingsState,
    pub download_status: Option<String>,
    pub offline_bytes: u64,
    pub health_events: Vec<HealthEvent>,
    pub hidden_artists: Vec<String>,
    pub pinned_playlists: Vec<String>,
    pub followed_artists: Vec<FollowedArtist>,
    pub current_bookmarks: Vec<TrackBookmark>,
    pub ab_loop: Option<(f64, Option<f64>)>,
    pub sleep_label: Option<String>,
    pub active_cast_name: Option<String>,
}

pub struct NativePlayer {
    pub store: Arc<Store>,
    pub audio: Arc<AudioEngine>,
    pub youtube: Arc<YouTubeEngine>,
    pub downloads: Arc<DownloadManager>,
    pub http: reqwest::Client,
    pub runtime: tokio::runtime::Handle,
    egui_ctx: Mutex<Option<egui::Context>>,
    state: Mutex<PlaybackState>,
    cached_snapshot: Mutex<Arc<UiSnapshot>>,
    generation: AtomicU64,
    last_save_ms: AtomicU64,
    sleep_deadline_ms: AtomicU64,
    sleep_end_of_song: AtomicBool,
    crossfade_in_until_ms: AtomicU64,
    crossfade_triggered_gen: AtomicU64,
    active_cast: Mutex<Option<CastDevice>>,
    pub cast_status: Arc<Mutex<Option<String>>>,
    last_audio_device: Mutex<String>,
    alarm_ringing: Mutex<Option<AlarmRingingState>>,
    alarm_snooze_until_ms: AtomicU64,
    ab_loop: Mutex<Option<(String, f64, Option<f64>)>>,
    preloading_next_id: Mutex<Option<String>>,
    current_stream_source: Mutex<Option<String>>,
    current_stream_expires_ms: AtomicU64,
    preloaded_stream_source: Mutex<Option<(String, String)>>,
    preloaded_stream_expires_ms: Mutex<Option<(String, u64)>>,
    smart_shuffle_gen: AtomicU64,
    network_offline: AtomicBool,
    net_fail_streak: AtomicU64,
    net_probe_notify: Arc<tokio::sync::Notify>,
}

impl NativePlayer {
    pub fn start(
        store: Arc<Store>,
        youtube: Arc<YouTubeEngine>,
        downloads: Arc<DownloadManager>,
        http_client: reqwest::Client,
        runtime: tokio::runtime::Handle,
    ) -> Result<Arc<Self>, String> {
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<AudioEvent>();
        let (
            init_eq,
            init_speed,
            init_crossfade,
            init_preserve_pitch,
            init_balance,
            init_mono,
            init_gapless,
            init_close_to_tray,
            init_discord_rpc,
            init_smtc,
            init_session,
        ) = {
            let d = store.data.read().unwrap();
            let ex = &d.settings.extra;
            (
                d.settings.equalizer.clone(),
                d.settings.playback_speed,
                d.settings.crossfade_seconds.unwrap_or(0.0),
                ex.get("preservePitch")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                ex.get("stereoBalance")
                    .and_then(|v| v.as_f64())
                    .map(|v| (v as f32).clamp(-1.0, 1.0))
                    .unwrap_or(0.0),
                ex.get("monoAudio")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ex.get("gaplessPlayback")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                ex.get("closeToTray")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ex.get("discordRpcEnabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                ex.get("smtcEnabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
                d.last_session.clone(),
            )
        };

        // Clear any stale sleep timer persisted from a previous app session
        // (deadlines are in-memory only, so reopening should never show an old timer active).
        {
            let mut d = store.data.write().unwrap();
            if d.settings.sleep_timer_minutes != 0 {
                d.settings.sleep_timer_minutes = 0;
            }
        }

        let audio = AudioEngine::start(http_client.clone(), runtime.clone(), init_eq, ev_tx)?;
        let mut vol = init_session.volume.clamp(0.0, 1.0);
        if vol <= 0.001 && init_session.track.is_none() {
            vol = 0.85;
        }
        audio.set_volume(vol);
        audio.set_speed(init_speed);
        audio.set_preserve_pitch(init_preserve_pitch);
        audio.set_balance(init_balance);
        audio.set_mono(init_mono);
        audio.set_crossfade_secs(init_crossfade);
        audio.set_gapless(init_gapless);
        let restored_pos = sanitize_restored_position(
            init_session.position,
            init_session.track.as_ref(),
        );
        if restored_pos > 0.0 {
            audio.set_position_sec(restored_pos);
        }
        crate::win_integration::set_close_to_tray(init_close_to_tray);
        crate::win_integration::set_discord_rpc_enabled(init_discord_rpc);
        crate::win_integration::set_smtc_enabled(init_smtc);
        let initial_dev = audio.output_device_info().0;

        let initial_snap = Arc::new(Self::build_snapshot(
            &store,
            &audio,
            &PlaybackState {
                queue: init_session.queue.clone(),
                queue_index: init_session.queue_index,
                current_track: init_session.track.clone(),
                is_playing: false,
                is_resolving: false,
                download_status: None,
                duration_override: None,
                repeat_mode: init_session.repeat_mode,
                is_shuffle: init_session.is_shuffle,
                is_smart_shuffle: false,
                smart_suggested_ids: HashSet::new(),
                volume: vol,
                retried_track_id: None,
            },
        ));

        let ctrl = Arc::new(Self {
            store,
            audio,
            youtube,
            downloads,
            http: http_client,
            runtime: runtime.clone(),
            egui_ctx: Mutex::new(None),
            state: Mutex::new(PlaybackState {
                queue: init_session.queue,
                queue_index: init_session.queue_index,
                current_track: init_session.track,
                is_playing: false,
                is_resolving: false,
                download_status: None,
                duration_override: None,
                repeat_mode: init_session.repeat_mode,
                is_shuffle: init_session.is_shuffle,
                is_smart_shuffle: false,
                smart_suggested_ids: HashSet::new(),
                volume: vol,
                retried_track_id: None,
            }),
            cached_snapshot: Mutex::new(initial_snap),
            generation: AtomicU64::new(1),
            last_save_ms: AtomicU64::new(now_ms()),
            sleep_deadline_ms: AtomicU64::new(0),
            sleep_end_of_song: AtomicBool::new(false),
            crossfade_in_until_ms: AtomicU64::new(0),
            crossfade_triggered_gen: AtomicU64::new(0),
            active_cast: Mutex::new(None),
            cast_status: Arc::new(Mutex::new(None)),
            last_audio_device: Mutex::new(initial_dev),
            alarm_ringing: Mutex::new(None),
            alarm_snooze_until_ms: AtomicU64::new(0),
            ab_loop: Mutex::new(None),
            preloading_next_id: Mutex::new(None),
            current_stream_source: Mutex::new(None),
            current_stream_expires_ms: AtomicU64::new(0),
            preloaded_stream_source: Mutex::new(None),
            preloaded_stream_expires_ms: Mutex::new(None),
            smart_shuffle_gen: AtomicU64::new(1),
            network_offline: AtomicBool::new(false),
            net_fail_streak: AtomicU64::new(0),
            net_probe_notify: Arc::new(tokio::sync::Notify::new()),
        });

        let ev_ctrl = ctrl.clone();
        runtime.spawn(async move {
            while let Some(ev) = ev_rx.recv().await {
                match ev {
                    AudioEvent::Loaded { track_id, duration } => {
                        let mut promoted_tracks: Vec<Track> = Vec::new();
                        while let Some(tr) = ev_ctrl.audio.take_transition() {
                            let promoted = {
                                let mut st = ev_ctrl.state.lock().unwrap();
                                let next_track = if st.repeat_mode == RepeatMode::One
                                    && st.current_track.as_ref().map(|t| t.id.as_str())
                                        == Some(tr.to_track_id.as_str())
                                {
                                    if tr.duration > 0.0 {
                                        st.duration_override = Some(tr.duration);
                                        if let Some(ref mut ct) = st.current_track {
                                            ct.duration = tr.duration;
                                        }
                                    }
                                    st.is_playing = true;
                                    st.is_resolving = false;
                                    st.retried_track_id = None;
                                    st.current_track.clone()
                                } else {
                                    let len = st.queue.len();
                                    let mut found_idx = None;
                                    if len > 0 {
                                        let expected = if st.queue_index + 1 < len {
                                            Some(st.queue_index + 1)
                                        } else if st.repeat_mode == RepeatMode::All {
                                            Some(0)
                                        } else {
                                            None
                                        };
                                        if let Some(ei) = expected {
                                            if st.queue[ei].id == tr.to_track_id {
                                                found_idx = Some(ei);
                                            }
                                        }
                                        if found_idx.is_none() {
                                            // Search forward from current position first
                                            for step in 1..=len {
                                                let cand = (st.queue_index + step) % len;
                                                if st.queue[cand].id == tr.to_track_id {
                                                    found_idx = Some(cand);
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    if let Some(ni) = found_idx {
                                        st.queue_index = ni;
                                        let mut chosen = st.queue[ni].clone();
                                        if tr.duration > 0.0 {
                                            chosen.duration = tr.duration;
                                            st.duration_override = Some(tr.duration);
                                        } else {
                                            st.duration_override = None;
                                        }
                                        st.current_track = Some(chosen.clone());
                                        st.is_playing = true;
                                        st.is_resolving = false;
                                        st.retried_track_id = None;
                                        Some(chosen)
                                    } else {
                                        None
                                    }
                                };
                                next_track
                            };
                            if let Some(t) = promoted {
                                ev_ctrl.generation.fetch_add(1, Ordering::Relaxed);
                                *ev_ctrl.preloading_next_id.lock().unwrap() = None;
                                if let Some((pid, psrc)) =
                                    ev_ctrl.preloaded_stream_source.lock().unwrap().take()
                                {
                                    if pid == t.id {
                                        *ev_ctrl.current_stream_source.lock().unwrap() = Some(psrc);
                                    }
                                }
                                if let Some((pid, pexp)) =
                                    ev_ctrl.preloaded_stream_expires_ms.lock().unwrap().take()
                                {
                                    if pid == t.id {
                                        ev_ctrl
                                            .current_stream_expires_ms
                                            .store(pexp, Ordering::Relaxed);
                                    }
                                } else {
                                    ev_ctrl
                                        .current_stream_expires_ms
                                        .store(0, Ordering::Relaxed);
                                }
                                {
                                    let mut ab = ev_ctrl.ab_loop.lock().unwrap();
                                    if ab.as_ref().is_some_and(|(tid, _, _)| tid != &t.id) {
                                        *ab = None;
                                    }
                                }
                                promoted_tracks.push(t);
                            }
                        }

                        if !promoted_tracks.is_empty() {
                            for t in &promoted_tracks {
                                ev_ctrl.record_play_stats(t);
                            }
                            ev_ctrl.persist_session_async();
                            ev_ctrl.prefetch_next();
                        }

                        {
                            let mut st = ev_ctrl.state.lock().unwrap();
                            if st.current_track.as_ref().map(|t| t.id.as_str())
                                == Some(track_id.as_str())
                            {
                                if duration > 0.0 {
                                    st.duration_override = Some(duration);
                                    if let Some(ref mut ct) = st.current_track {
                                        ct.duration = duration;
                                    }
                                }
                                st.is_resolving = false;
                            }
                        }
                        ev_ctrl.sync_win_integration();
                        ev_ctrl.repaint();
                    }
                    AudioEvent::Ended { track_id } => {
                        let matches = {
                            let st = ev_ctrl.state.lock().unwrap();
                            st.current_track.as_ref().map(|t| t.id.as_str()) == Some(track_id.as_str())
                        };
                        if matches {
                            ev_ctrl.on_track_ended();
                        }
                    }
                    AudioEvent::Error { track_id, message } => {
                        eprintln!("[native-player] audio error for {track_id}: {message}");
                        let active_src = ev_ctrl.current_stream_source();
                        let is_file_err = is_local_file_audio_error(&message, active_src.as_deref());
                        let mut yt_to_invalidate = None;
                        let mut was_playing = false;
                        let matches = {
                            let mut st = ev_ctrl.state.lock().unwrap();
                            if st.current_track.as_ref().map(|t| t.id.as_str()) == Some(track_id.as_str()) {
                                was_playing = st.is_playing;
                                if !is_file_err {
                                    yt_to_invalidate = st.current_track.as_ref().and_then(|t| t.youtube_id.clone());
                                }
                                st.is_playing = false;
                                st.is_resolving = false;
                                true
                            } else {
                                false
                            }
                        };
                        if let Some(yt) = yt_to_invalidate {
                            ev_ctrl.youtube.note_playback_error(&yt, &message);
                        }
                        if !is_file_err && is_network_disconnect_err(&message) {
                            ev_ctrl.notify_network_error();
                        }
                        if matches {
                            ev_ctrl.on_track_error(was_playing, is_file_err);
                        }
                    }
                }
            }
        });

        let tick_ctrl = ctrl.clone();
        runtime.spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(500));
            let mut ticks: u64 = 0;
            let mut smart_started = false;
            loop {
                interval.tick().await;
                ticks += 1;
                if !smart_started && ticks >= 24 {
                    smart_started = true;
                    tick_ctrl.clone().run_smart_downloads();
                }

                let (playing, artist_opt, fallback_dur) = {
                    let st = tick_ctrl.state.lock().unwrap();
                    (
                        st.is_playing,
                        st.current_track.as_ref().map(|t| t.artist.clone()),
                        st.duration_override
                            .or_else(|| st.current_track.as_ref().map(|t| t.duration))
                            .unwrap_or(0.0),
                    )
                };

                let now = now_ms();

                // Gradual alarm volume ramp (0.03 -> target_volume over ramp_seconds)
                if let Some(ring) = tick_ctrl.alarm_ringing.lock().unwrap().clone() {
                    let ramp_ms = (ring.ramp_seconds.max(5) as f32) * 1000.0;
                    let elapsed = now.saturating_sub(ring.started_ms) as f32;
                    let p = (elapsed / ramp_ms).clamp(0.0, 1.0);
                    let vol = (0.03 + (ring.target_volume - 0.03) * p).clamp(0.03, 1.0);
                    tick_ctrl.audio.set_volume(vol);
                    if p < 1.0 {
                        tick_ctrl.repaint();
                    }
                }

                // Re-fire snoozed alarm when snooze deadline elapses
                let snooze_at = tick_ctrl.alarm_snooze_until_ms.load(Ordering::Relaxed);
                if snooze_at > 0 && now >= snooze_at {
                    tick_ctrl.alarm_snooze_until_ms.store(0, Ordering::Relaxed);
                    if now.saturating_sub(snooze_at) < 10 * 60 * 1000 {
                        let cfg = tick_ctrl.alarm_config();
                        tick_ctrl.clone().trigger_alarm_playback(&cfg);
                    }
                }

                let dl = tick_ctrl.sleep_deadline_ms.load(Ordering::Relaxed);
                if dl > 0 && now >= dl {
                    tick_ctrl.sleep_deadline_ms.store(0, Ordering::Relaxed);
                    tick_ctrl.audio.pause();
                    tick_ctrl.audio.set_fade_multiplier(1.0);
                    tick_ctrl.clear_preloaded_next_deck();
                    tick_ctrl.state.lock().unwrap().is_playing = false;
                    {
                        let mut d = tick_ctrl.store.data.write().unwrap();
                        d.settings.sleep_timer_minutes = 0;
                    }
                    tick_ctrl.persist_session();
                    tick_ctrl.sync_win_integration();
                    tick_ctrl.repaint();
                    continue;
                }

                // A-B section loop enforcement when playing
                let mut has_active_ab = false;
                if playing {
                    let loop_target = {
                        let cur_id = tick_ctrl
                            .state
                            .lock()
                            .unwrap()
                            .current_track
                            .as_ref()
                            .map(|t| t.id.clone());
                        let ab = tick_ctrl.ab_loop.lock().unwrap().clone();
                        match (cur_id, ab) {
                            (Some(cid), Some((tid, a, Some(b)))) if cid == tid && b > a + 0.4 => Some((a, b)),
                            _ => None,
                        }
                    };
                    if let Some((a, b)) = loop_target {
                        has_active_ab = true;
                        let pos = tick_ctrl.audio.current_time_sec();
                        if pos >= b {
                            tick_ctrl.seek_to(a);
                        }
                    }
                }

                // Dual-deck crossfade / gapless preloading & fallback single-deck fade
                if playing {
                    let cf = tick_ctrl
                        .store
                        .data
                        .read()
                        .unwrap()
                        .settings
                        .crossfade_seconds
                        .unwrap_or(0.0);
                    let (pos, dur) = tick_ctrl.live_timing(fallback_dur);
                    let want_preload = !has_active_ab
                        && !tick_ctrl.sleep_end_of_song.load(Ordering::Relaxed)
                        && (cf >= 0.05 || tick_ctrl.gapless_playback());
                    if want_preload
                        && tick_ctrl.audio.preloaded_track_id().is_none()
                        && !tick_ctrl.audio.is_crossfading()
                        && dur > 1.5
                        && ((dur - pos) <= (cf.max(12.0) as f64 + 6.0)
                            || (dur <= 20.0 && pos >= 0.5))
                    {
                        tick_ctrl.clone().preload_next_deck();
                    }

                    if tick_ctrl.audio.preloaded_track_id().is_some()
                        || tick_ctrl.audio.is_crossfading()
                    {
                        // Dual-deck equal-power crossfade handles mixing natively inside AudioEngine.
                        tick_ctrl.audio.set_fade_multiplier(1.0);
                    } else if cf >= 1.0 {
                        let fade_in_until = tick_ctrl.crossfade_in_until_ms.load(Ordering::Relaxed);
                        let cur_gen = tick_ctrl.generation.load(Ordering::Relaxed);
                        if fade_in_until > now {
                            let rem_in = (fade_in_until - now) as f32 / 1000.0;
                            let mult = (1.0 - (rem_in / cf).clamp(0.0, 1.0)).clamp(0.08, 1.0);
                            tick_ctrl.audio.set_fade_multiplier(mult);
                        } else if dur > (cf as f64) + 3.0 && pos > 1.0 && pos >= dur - (cf as f64) {
                            let rem = (dur - pos).max(0.0) as f32;
                            tick_ctrl.audio.set_fade_multiplier((rem / cf).clamp(0.05, 1.0));
                            if rem <= 0.35
                                && tick_ctrl.crossfade_triggered_gen.load(Ordering::Relaxed) != cur_gen
                            {
                                tick_ctrl.crossfade_triggered_gen.store(cur_gen, Ordering::Relaxed);
                                tick_ctrl.crossfade_in_until_ms.store(
                                    now + (cf * 1000.0).min(8000.0) as u64,
                                    Ordering::Relaxed,
                                );
                                tick_ctrl.clone().on_track_ended();
                            }
                        } else {
                            tick_ctrl.audio.set_fade_multiplier(1.0);
                        }
                    }

                    // Keep SMTC / Discord timeline synced every 2 seconds while playing
                    if ticks % 4 == 0 {
                        tick_ctrl.sync_win_integration();
                    }
                }

                // Every 5 seconds: save stats + check wake-up alarm
                if ticks % 10 == 0 {
                    if playing {
                        tick_ctrl.last_save_ms.store(now, Ordering::Relaxed);
                        if let Some(artist) = artist_opt {
                            tick_ctrl.record_listening_seconds(5, &artist);
                        }
                        tick_ctrl.persist_session();
                    }
                    let mut al = tick_ctrl.alarm_config();
                    if al.enabled {
                        let (min_key, h, m, wd) = local_clock_now();
                        let day_ok = al.days.is_empty() || al.days.contains(&wd);
                        if day_ok
                            && h == al.hour
                            && m == al.minute
                            && al.last_fired_key.as_deref() != Some(min_key.as_str())
                        {
                            al.last_fired_key = Some(min_key);
                            if al.days.is_empty() {
                                al.enabled = false;
                            }
                            tick_ctrl.save_alarm_config(al.clone());
                            tick_ctrl.clone().trigger_alarm_playback(&al);
                        }
                    }
                    if ticks % 6 == 0
                        && (tick_ctrl.per_device_profiles_enabled()
                            || tick_ctrl.eq_remember_per_device())
                    {
                        let dev = tick_ctrl.audio.output_device_info().0;
                        if !dev.is_empty() {
                            let prev_dev = {
                                let mut prev = tick_ctrl.last_audio_device.lock().unwrap();
                                if *prev != dev {
                                    let old = prev.clone();
                                    *prev = dev.clone();
                                    Some(old)
                                } else {
                                    None
                                }
                            };
                            if let Some(old_dev) = prev_dev {
                                if !old_dev.is_empty() && tick_ctrl.per_device_profiles_enabled() {
                                    tick_ctrl.save_device_profile_for(&old_dev);
                                }
                                tick_ctrl.apply_saved_device_profile(&dev);
                            }
                        }
                    }
                }
            }
        });

        // Background connectivity monitor: detects dropped Wi-Fi / no-internet automatically
        // (15s when online, 6s when offline, or immediately when a network error wakes it).
        let net_ctrl = ctrl.clone();
        runtime.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            loop {
                if !net_ctrl.manual_offline_only() {
                    let probe = tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        net_ctrl
                            .http
                            .get("https://www.youtube.com/generate_204")
                            .send(),
                    )
                    .await;
                    let reachable = matches!(
                        probe,
                        Ok(Ok(resp)) if resp.status().is_success() || resp.status().as_u16() == 204
                    );
                    if reachable {
                        net_ctrl.notify_network_ok();
                    } else {
                        let streak = net_ctrl.net_fail_streak.fetch_add(1, Ordering::Relaxed) + 1;
                        if should_mark_network_offline(streak)
                            && !net_ctrl.network_offline.swap(true, Ordering::Relaxed)
                        {
                            net_ctrl.clone().set_transient_status(
                                "No internet — playing buffered & downloaded songs".into(),
                            );
                        }
                    }
                }
                let wait_secs = if net_ctrl.is_auto_offline() { 6 } else { 15 };
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(wait_secs)) => {}
                    _ = net_ctrl.net_probe_notify.notified() => {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                }
            }
        });

        ctrl.sync_win_integration();

        // Pre-warm restored session track so pressing Play right after startup is instant
        if !ctrl.offline_only() {
            if let Some(ref last_t) = ctrl.state.lock().unwrap().current_track {
                if ctrl.store.local_audio_path(last_t).is_none() {
                    if let Some(ref yt) = last_t.youtube_id {
                        ctrl.youtube
                            .prefetch_in_background(yt.clone(), &ctrl.runtime, 350);
                    }
                }
            }
        }

        Ok(ctrl)
    }

    pub fn bind_egui(&self, ctx: egui::Context) {
        let mut g = self.egui_ctx.lock().unwrap();
        if g.is_none() {
            *g = Some(ctx);
        }
    }

    pub fn repaint(&self) {
        let mut snap = self.snapshot();
        snap.sleep_label = self.sleep_status_label();
        snap.active_cast_name = self.active_cast_device().map(|d| d.name);
        snap.ab_loop = {
            let cur_id = snap.current_track.as_ref().map(|t| t.id.as_str());
            self.ab_loop.lock().unwrap().as_ref().and_then(|(tid, a, b)| {
                if cur_id == Some(tid.as_str()) {
                    Some((*a, *b))
                } else {
                    None
                }
            })
        };
        let fresh = Arc::new(snap);
        *self.cached_snapshot.lock().unwrap() = fresh;
        if let Some(ref ctx) = *self.egui_ctx.lock().unwrap() {
            ctx.request_repaint();
        }
    }

    pub fn cached_snapshot(&self) -> Arc<UiSnapshot> {
        self.cached_snapshot.lock().unwrap().clone()
    }

    pub fn live_timing(&self, fallback_duration: f64) -> (f64, f64) {
        let audio_dur = self.audio.duration_sec();
        let dur = if audio_dur > 0.0 {
            audio_dur
        } else {
            fallback_duration
        };
        (self.audio.current_time_sec(), dur)
    }

    pub fn snapshot(&self) -> UiSnapshot {
        let st = self.state.lock().unwrap();
        Self::build_snapshot(&self.store, &self.audio, &st)
    }

    fn build_snapshot(store: &Store, audio: &AudioEngine, st: &PlaybackState) -> UiSnapshot {
        let d = store.data.read().unwrap();
        let audio_dur = audio.duration_sec();
        let track_dur = st
            .duration_override
            .or_else(|| st.current_track.as_ref().map(|t| t.duration))
            .unwrap_or(0.0);
        UiSnapshot {
            current_track: st.current_track.clone(),
            queue: st.queue.clone(),
            queue_index: st.queue_index,
            is_playing: st.is_playing,
            is_resolving: st.is_resolving,
            current_time: audio.current_time_sec(),
            duration: if audio_dur > 0.0 { audio_dur } else { track_dur },
            volume: st.volume,
            repeat_mode: st.repeat_mode,
            is_shuffle: st.is_shuffle,
            is_smart_shuffle: st.is_smart_shuffle,
            smart_suggested_ids: st.smart_suggested_ids.clone(),
            tracks: d.tracks.clone(),
            playlists: d.playlists.clone(),
            favorites: d.favorites.clone(),
            downloads: d.downloads.clone(),
            recently_played: d.recently_played.clone(),
            play_counts: d.play_counts.clone(),
            track_store: d.track_store.clone(),
            settings: d.settings.clone(),
            download_status: st.download_status.clone(),
            // Summed from the guard already held: locking `data` a second time here
            // freezes the app for good if a writer is waiting in between.
            offline_bytes: d.offline_files.values().map(|r| r.size).sum(),
            health_events: d.health_events.iter().rev().take(40).rev().cloned().collect(),
            hidden_artists: d.hidden_artists.clone(),
            pinned_playlists: d
                .settings
                .extra
                .get("pinnedPlaylists")
                .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                .unwrap_or_default(),
            followed_artists: d
                .settings
                .extra
                .get("followedArtists")
                .and_then(|v| serde_json::from_value::<Vec<FollowedArtist>>(v.clone()).ok())
                .unwrap_or_default(),
            current_bookmarks: st
                .current_track
                .as_ref()
                .and_then(|ct| {
                    d.settings
                        .extra
                        .get("trackBookmarks")
                        .and_then(|v| v.get(&ct.id))
                        .and_then(|v| serde_json::from_value::<Vec<TrackBookmark>>(v.clone()).ok())
                })
                .unwrap_or_default(),
            ab_loop: None,
            sleep_label: None,
            active_cast_name: None,
        }
    }

    pub fn persist_session(&self) {
        self.write_session_to_store();
        self.store.save_now();
    }

    pub fn persist_session_async(&self) {
        self.write_session_to_store();
        self.store.save_async(&self.runtime);
    }

    fn write_session_to_store(&self) {
        let st = self.state.lock().unwrap();
        let mut d = self.store.data.write().unwrap();
        d.last_session.track = st.current_track.clone();
        d.last_session.queue = st.queue.clone();
        d.last_session.queue_index = st.queue_index;
        d.last_session.position = self.audio.current_time_sec();
        d.last_session.volume = st.volume;
        d.last_session.repeat_mode = st.repeat_mode;
        d.last_session.is_shuffle = st.is_shuffle;
    }

    fn set_transient_status(self: &Arc<Self>, msg: String) {
        {
            let mut st = self.state.lock().unwrap();
            st.download_status = Some(msg.clone());
        }
        self.repaint();
        let ctrl = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            let cleared = {
                let mut st = ctrl.state.lock().unwrap();
                if st.download_status.as_deref() == Some(msg.as_str()) {
                    st.download_status = None;
                    true
                } else {
                    false
                }
            };
            if cleared {
                ctrl.repaint();
            }
        });
    }

    pub fn clear_download_status(&self) {
        let cleared = {
            let mut st = self.state.lock().unwrap();
            st.download_status.take().is_some()
        };
        if cleared {
            self.repaint();
        }
    }

    fn clear_preloaded_next_deck(&self) {
        *self.preloading_next_id.lock().unwrap() = None;
        *self.preloaded_stream_source.lock().unwrap() = None;
        self.audio.clear_preloaded_next();
    }

    fn local_source_label(&self, track: &Track) -> &'static str {
        let in_offline = {
            let d = self.store.data.read().unwrap();
            d.offline_files.contains_key(&track.id)
                || track
                    .youtube_id
                    .as_ref()
                    .is_some_and(|yt| d.offline_files.contains_key(&format!("yt-{yt}")))
        };
        if in_offline {
            "Offline Cache"
        } else {
            "Local File"
        }
    }

    pub fn current_stream_info(&self) -> Option<crate::audio::AudioStreamInfo> {
        self.audio.current_stream_info()
    }

    pub fn current_stream_source(&self) -> Option<String> {
        self.current_stream_source.lock().unwrap().clone()
    }

    pub fn output_sample_rate(&self) -> u32 {
        self.audio.output_sample_rate()
    }

    pub fn track_offline_size_bytes(&self, track: &Track) -> Option<u64> {
        let d = self.store.data.read().unwrap();
        if let Some(rec) = d.offline_files.get(&track.id) {
            return Some(rec.size);
        }
        if let Some(ref yt) = track.youtube_id {
            if let Some(rec) = d.offline_files.get(&format!("yt-{yt}")) {
                return Some(rec.size);
            }
        }
        None
    }

    pub fn track_disk_size_bytes(&self, track: &Track) -> Option<u64> {
        if let Some(sz) = self.track_offline_size_bytes(track) {
            return Some(sz);
        }
        if let Some(path) = self.store.local_audio_path(track) {
            return std::fs::metadata(&path).ok().map(|m| m.len());
        }
        None
    }

    pub fn track_disk_path(&self, track: &Track) -> Option<String> {
        self.store.local_audio_path(track)
    }

    pub fn collection_offline_summary(&self, tracks: &[Track]) -> (usize, u64) {
        let d = self.store.data.read().unwrap();
        let mut ready = 0usize;
        let mut dl_bytes = 0u64;
        for t in tracks {
            if let Some(rec) = d.offline_files.get(&t.id).or_else(|| {
                t.youtube_id
                    .as_ref()
                    .and_then(|yt| d.offline_files.get(&format!("yt-{yt}")))
            }) {
                ready += 1;
                dl_bytes = dl_bytes.saturating_add(rec.size);
            } else if t.is_local.unwrap_or(false) && !t.url.trim().is_empty() {
                ready += 1;
            }
        }
        (ready, dl_bytes)
    }

    pub fn next_up_track(&self) -> Option<Track> {
        let offline = self.offline_only();
        let st = self.state.lock().unwrap();
        if st.queue.is_empty() || st.repeat_mode == RepeatMode::One {
            return None;
        }
        let len = st.queue.len();
        if offline {
            let max_steps = if st.repeat_mode == RepeatMode::All && !st.is_shuffle {
                len
            } else {
                len.saturating_sub(st.queue_index + 1)
            };
            for step in 1..=max_steps {
                let cand = (st.queue_index + step) % len;
                if cand != st.queue_index && self.is_song_available_offline(&st.queue[cand]) {
                    return Some(st.queue[cand].clone());
                }
            }
            return None;
        }
        if st.queue_index + 1 < len {
            Some(st.queue[st.queue_index + 1].clone())
        } else if st.repeat_mode == RepeatMode::All && !st.is_shuffle && len > 1 {
            Some(st.queue[0].clone())
        } else {
            None
        }
    }

    fn sync_win_integration(&self) {
        let (track_opt, is_playing, fallback_dur) = {
            let st = self.state.lock().unwrap();
            (
                st.current_track.clone(),
                st.is_playing,
                st.duration_override
                    .or_else(|| st.current_track.as_ref().map(|t| t.duration))
                    .unwrap_or(0.0),
            )
        };
        let (elapsed_secs, duration_secs) = self.live_timing(fallback_dur);
        if let Some(ref t) = track_opt {
            let tooltip = if is_playing {
                format!("{} — {} | FRF Music", t.title, t.artist)
            } else {
                format!("Paused: {} — {} | FRF Music", t.title, t.artist)
            };
            crate::win_integration::update_tray_tooltip(&tooltip);
            crate::win_integration::update_now_playing(crate::win_integration::NowPlayingUpdate {
                title: t.title.clone(),
                artist: t.artist.clone(),
                album: t.album.clone(),
                cover_url: t.cover_url.clone(),
                playing: is_playing,
                elapsed_secs,
                duration_secs,
            });
        } else {
            crate::win_integration::update_tray_tooltip("FRF Music");
            crate::win_integration::update_now_playing(
                crate::win_integration::NowPlayingUpdate::default(),
            );
        }
    }

    fn next_preload_candidate(&self) -> Option<Track> {
        let (auto_next, offline) = {
            let d = self.store.data.read().unwrap();
            let offline = d
                .settings
                .extra
                .get("offlineOnly")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            (d.settings.auto_play_next, offline)
        };
        let st = self.state.lock().unwrap();
        if st.repeat_mode == RepeatMode::One {
            let cur = st.current_track.clone()?;
            if offline && !self.is_song_available_offline(&cur) {
                return None;
            }
            return Some(cur);
        }
        if !auto_next || st.queue.is_empty() {
            return None;
        }
        let len = st.queue.len();
        if offline {
            let max_steps = if st.repeat_mode == RepeatMode::All && !st.is_shuffle {
                len
            } else {
                len.saturating_sub(st.queue_index + 1)
            };
            for step in 1..=max_steps {
                let cand = (st.queue_index + step) % len;
                if self.is_song_available_offline(&st.queue[cand]) {
                    return Some(st.queue[cand].clone());
                }
            }
            return None;
        }
        if st.queue_index + 1 < len {
            Some(st.queue[st.queue_index + 1].clone())
        } else if st.repeat_mode == RepeatMode::All && !st.is_shuffle {
            Some(st.queue[0].clone())
        } else {
            None
        }
    }

    fn preload_next_deck(self: &Arc<Self>) {
        if self.sleep_end_of_song.load(Ordering::Relaxed) {
            return;
        }
        let Some(next) = self.next_preload_candidate() else {
            return;
        };
        if self.audio.preloaded_track_id().as_deref() == Some(next.id.as_str()) {
            return;
        }
        {
            let mut slot = self.preloading_next_id.lock().unwrap();
            if slot.as_deref() == Some(next.id.as_str()) {
                return;
            }
            *slot = Some(next.id.clone());
        }

        if let Some(path) = self.store.local_audio_path(&next) {
            let lbl = self.local_source_label(&next);
            *self.preloaded_stream_source.lock().unwrap() =
                Some((next.id.clone(), lbl.to_string()));
            *self.preloaded_stream_expires_ms.lock().unwrap() = Some((next.id.clone(), 0));
            self.audio.preload_next_file(next.id.clone(), path);
            return;
        }

        if self.offline_only() {
            return;
        }

        if !next.is_you_tube.unwrap_or(false)
            && (next.url.starts_with("http://") || next.url.starts_with("https://"))
        {
            *self.preloaded_stream_source.lock().unwrap() =
                Some((next.id.clone(), String::from("Direct Stream")));
            *self.preloaded_stream_expires_ms.lock().unwrap() = Some((next.id.clone(), 0));
            self.audio.preload_next_url(
                next.id.clone(),
                next.url.clone(),
                crate::mirrors::DEFAULT_WEB_UA.into(),
                None,
                None,
                None,
            );
            return;
        }

        let Some(yt_id) = next.youtube_id.clone() else {
            return;
        };

        let norm_on = self
            .store
            .data
            .read()
            .unwrap()
            .settings
            .normalize_volume
            .unwrap_or(false);

        if let Some(resolved) = self.youtube.get_cached_stream(&yt_id) {
            let exp_ms = extract_url_expire_ms(&resolved.url);
            *self.preloaded_stream_source.lock().unwrap() =
                Some((next.id.clone(), resolved.source.clone()));
            *self.preloaded_stream_expires_ms.lock().unwrap() = Some((next.id.clone(), exp_ms));
            self.audio.preload_next_url(
                next.id.clone(),
                resolved.url,
                resolved.user_agent,
                resolved.initial_chunk,
                resolved.total_len,
                if norm_on { resolved.loudness_db } else { None },
            );
            return;
        }

        let ctrl = self.clone();
        let gen = self.generation.load(Ordering::Relaxed);
        let next_id = next.id.clone();
        self.runtime.spawn(async move {
            let res = ctrl.youtube.resolve_stream(&yt_id, true).await;
            if ctrl.generation.load(Ordering::Relaxed) != gen || ctrl.offline_only() {
                return;
            }
            if let Ok(resolved) = res {
                let still_next = ctrl
                    .next_preload_candidate()
                    .map(|t| t.id == next_id)
                    .unwrap_or(false);
                if still_next {
                    let norm_on = ctrl
                        .store
                        .data
                        .read()
                        .unwrap()
                        .settings
                        .normalize_volume
                        .unwrap_or(false);
                    let exp_ms = extract_url_expire_ms(&resolved.url);
                    *ctrl.preloaded_stream_source.lock().unwrap() =
                        Some((next_id.clone(), resolved.source.clone()));
                    *ctrl.preloaded_stream_expires_ms.lock().unwrap() =
                        Some((next_id.clone(), exp_ms));
                    ctrl.audio.preload_next_url(
                        next_id,
                        resolved.url,
                        resolved.user_agent,
                        resolved.initial_chunk,
                        resolved.total_len,
                        if norm_on { resolved.loudness_db } else { None },
                    );
                }
            }
        });
    }

    fn record_play_stats(&self, track: &Track) {
        let now_secs = now_ms() / 1000;
        {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
            *d.play_counts.entry(track.id.clone()).or_insert(0) += 1;
            d.recently_played.retain(|t| t.id != track.id);
            d.recently_played.insert(0, track.clone());
            if d.recently_played.len() > 60 {
                d.recently_played.truncate(60);
            }
            let mut timeline: Vec<PlayHistoryEntry> = d
                .settings
                .extra
                .get("playHistoryTimeline")
                .and_then(|v| serde_json::from_value::<Vec<PlayHistoryEntry>>(v.clone()).ok())
                .unwrap_or_default();
            push_play_history_entry(
                &mut timeline,
                PlayHistoryEntry {
                    song_id: track.id.clone(),
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    thumbnail: track.cover_url.clone(),
                    duration: track.duration,
                    played_at_secs: now_secs,
                },
            );
            if let Ok(val) = serde_json::to_value(&timeline) {
                d.settings.extra.insert("playHistoryTimeline".into(), val);
            }
        }
        self.store.save_async(&self.runtime);
    }

    /// Plays `track` immediately, then populates Up Next with that artist's
    /// YouTube Music Popular Songs (matching `playWithArtistTop` in AudioContext.tsx).
    /// Falls back to `fallback` if the artist's popular list cannot be loaded.
    pub fn play_with_artist_top(self: &Arc<Self>, track: Track, fallback: Vec<Track>) {
        self.play_queue(vec![track.clone()], 0);
        let p = self.clone();
        let artist = track.artist.clone();
        let tid = track.id.clone();
        self.runtime.spawn(async move {
            // Brief yield so active song's /player + chunk 0 gets uncontested network priority first
            tokio::time::sleep(std::time::Duration::from_millis(160)).await;
            let offline = p.offline_only();
            let mut rest: Vec<Track> =
                if !offline && !artist.trim().is_empty() && artist != "YouTube Artist" {
                    p.youtube
                        .fetch_artist_top_songs(&artist)
                        .await
                        .into_iter()
                        .filter(|t| t.id != tid)
                        .take(25)
                        .collect()
                } else {
                    Vec::new()
                };
            if rest.is_empty() {
                rest = fallback
                    .into_iter()
                    .filter(|t| t.id != tid && (!offline || p.is_song_available_offline(t)))
                    .take(25)
                    .collect();
            }
            if rest.is_empty() {
                return;
            }
            let updated = {
                let mut st = p.state.lock().unwrap();
                if st.current_track.as_ref().map(|c| c.id.as_str()) != Some(tid.as_str()) {
                    false
                } else {
                    let mut d = p.store.data.write().unwrap();
                    for t in &rest {
                        d.track_store.insert(t.id.clone(), t.clone());
                    }
                    drop(d);
                    let mut new_q = Vec::with_capacity(1 + rest.len());
                    new_q.push(track);
                    new_q.extend(rest);
                    st.queue = new_q;
                    st.queue_index = 0;
                    true
                }
            };
            if updated {
                p.persist_session_async();
                p.prefetch_next();
                p.repaint();
            }
        });
    }

    pub fn play_with_radio(self: &Arc<Self>, track: Track, fallback: Vec<Track>) {
        self.play_queue(vec![track.clone()], 0);
        if self.offline_only() {
            let filtered: Vec<Track> = fallback
                .into_iter()
                .filter(|t| t.id != track.id && self.is_song_available_offline(t))
                .take(20)
                .collect();
            self.add_tracks_to_queue(filtered);
            return;
        }
        if let Some(vid) = track.youtube_id.clone() {
            let p = self.clone();
            self.runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(160)).await;
                let mut related = p.youtube.similar_songs(&vid).await;
                if related.is_empty() {
                    related = fallback;
                }
                let filtered: Vec<Track> = related
                    .into_iter()
                    .filter(|t| t.id != track.id)
                    .take(20)
                    .collect();
                p.add_tracks_to_queue(filtered);
            });
        }
    }

    pub fn play_queue(self: &Arc<Self>, list: Vec<Track>, start_index: usize) {
        self.play_queue_inner(list, start_index, true, true);
    }

    pub fn play_queue_index(self: &Arc<Self>, idx: usize) {
        let chosen = {
            let mut st = self.state.lock().unwrap();
            if idx >= st.queue.len() {
                return;
            }
            let chosen = st.queue[idx].clone();
            st.queue_index = idx;
            st.current_track = Some(chosen.clone());
            st.duration_override = None;
            st.is_playing = true;
            st.is_resolving = true;
            st.retried_track_id = None;
            chosen
        };
        let started = self.start_playback_for(chosen.clone(), 0.0, true);
        if started {
            self.record_play_stats(&chosen);
        }
        self.persist_session_async();
        self.repaint();
    }

    pub fn play_shuffled(self: &Arc<Self>, mut list: Vec<Track>) {
        if list.is_empty() {
            return;
        }
        let seed = next_shuffle_seed(list.len());
        shuffle_slice_seeded(&mut list, seed);
        {
            let mut st = self.state.lock().unwrap();
            st.is_shuffle = true;
            st.is_smart_shuffle = false;
            st.smart_suggested_ids.clear();
        }
        self.play_queue_inner(list, 0, false, false);
    }

    fn play_queue_inner(
        self: &Arc<Self>,
        list: Vec<Track>,
        start_index: usize,
        reshuffle_if_on: bool,
        inject_smart: bool,
    ) {
        if list.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            for t in &list {
                d.track_store.insert(t.id.clone(), t.clone());
            }
        }
        let seed = next_shuffle_seed(list.len());
        let (chosen, do_inject_smart) = {
            let mut st = self.state.lock().unwrap();
            let (queue, idx) = if reshuffle_if_on {
                prepare_queue_for_play(list, start_index, st.is_shuffle, seed)
            } else {
                let i = start_index.min(list.len() - 1);
                (list, i)
            };
            let chosen = queue[idx].clone();
            let do_inject =
                inject_smart && st.is_smart_shuffle && (queue.len() > 1 || !reshuffle_if_on);
            st.queue = queue;
            st.queue_index = idx;
            st.current_track = Some(chosen.clone());
            st.duration_override = None;
            st.is_playing = true;
            st.is_resolving = true;
            st.retried_track_id = None;
            st.smart_suggested_ids.clear();
            (chosen, do_inject)
        };
        self.smart_shuffle_gen.fetch_add(1, Ordering::Relaxed);
        // Start playback FIRST (t = 0ms) before stats/session persistence!
        let started = self.start_playback_for(chosen.clone(), 0.0, true);
        if started {
            self.record_play_stats(&chosen);
        }
        self.persist_session_async();
        self.repaint();
        if do_inject_smart {
            self.inject_smart_suggestions_into_queue();
        }
    }

    fn start_playback_for(
        self: &Arc<Self>,
        track: Track,
        start_sec: f64,
        prefer_cache: bool,
    ) -> bool {
        self.start_playback_for_inner(track, start_sec, prefer_cache, true)
    }

    fn start_playback_for_inner(
        self: &Arc<Self>,
        track: Track,
        start_sec: f64,
        prefer_cache: bool,
        allow_local: bool,
    ) -> bool {
        let gen = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.clear_preloaded_next_deck();
        {
            let mut ab = self.ab_loop.lock().unwrap();
            if ab.as_ref().is_some_and(|(tid, _, _)| tid != &track.id) {
                *ab = None;
            }
        }
        let ctrl = self.clone();

        if allow_local {
            if let Some(path) = self.store.local_audio_path(&track) {
                let lbl = self.local_source_label(&track);
                *self.current_stream_source.lock().unwrap() = Some(lbl.to_string());
                self.current_stream_expires_ms.store(0, Ordering::Relaxed);
                {
                    let mut st = self.state.lock().unwrap();
                    st.is_resolving = false;
                    st.is_playing = true;
                }
                self.audio.set_norm_gain_db(None);
                self.audio
                    .load(track.id.clone(), AudioSource::File { path }, start_sec, true);
                self.sync_win_integration();
                self.repaint();
                self.prefetch_next();
                return true;
            }
        }

        if self.offline_only() {
            *self.current_stream_source.lock().unwrap() = None;
            self.audio.stop();
            {
                let mut st = self.state.lock().unwrap();
                st.is_resolving = false;
                st.is_playing = false;
            }
            self.sync_win_integration();
            let offline_msg = if self.is_auto_offline() && !self.manual_offline_only() {
                format!("No internet — '{}' is not downloaded locally", track.title)
            } else {
                format!("Offline Mode: '{}' is not downloaded locally", track.title)
            };
            self.set_transient_status(offline_msg);
            return false;
        }

        if !track.is_you_tube.unwrap_or(false)
            && (track.url.starts_with("http://") || track.url.starts_with("https://"))
        {
            *self.current_stream_source.lock().unwrap() = Some(String::from("Direct Stream"));
            self.current_stream_expires_ms.store(0, Ordering::Relaxed);
            {
                let mut st = self.state.lock().unwrap();
                st.is_resolving = false;
                st.is_playing = true;
            }
            self.audio.load(
                track.id.clone(),
                AudioSource::Http {
                    url: track.url.clone(),
                    user_agent: crate::mirrors::DEFAULT_WEB_UA.into(),
                    initial_chunk: None,
                    total_len: None,
                },
                start_sec,
                true,
            );
            self.sync_win_integration();
            self.repaint();
            self.prefetch_next();
            return true;
        }

        let Some(yt_id) = track.youtube_id.clone() else {
            *self.current_stream_source.lock().unwrap() = None;
            let mut st = self.state.lock().unwrap();
            st.is_resolving = false;
            st.is_playing = false;
            drop(st);
            self.sync_win_integration();
            self.set_transient_status(format!(
                "Could not find audio file for '{}'",
                track.title
            ));
            return false;
        };

        // Instant synchronous fast-path: if already cached (with primed 64 KiB chunk 0),
        // hand straight to AudioEngine in <0.1ms with ZERO async/network wait!
        if prefer_cache {
            if let Some(resolved) = self.youtube.get_cached_stream(&yt_id) {
                *self.current_stream_source.lock().unwrap() = Some(resolved.source.clone());
                self.current_stream_expires_ms
                    .store(extract_url_expire_ms(&resolved.url), Ordering::Relaxed);
                {
                    let mut st = self.state.lock().unwrap();
                    st.is_resolving = false;
                    st.is_playing = true;
                }
                let norm_on = self
                    .store
                    .data
                    .read()
                    .unwrap()
                    .settings
                    .normalize_volume
                    .unwrap_or(false);
                self.audio.set_norm_gain_db(if norm_on {
                    resolved.loudness_db
                } else {
                    None
                });
                self.audio.load(
                    track.id.clone(),
                    AudioSource::Http {
                        url: resolved.url,
                        user_agent: resolved.user_agent,
                        initial_chunk: resolved.initial_chunk,
                        total_len: resolved.total_len,
                    },
                    start_sec,
                    true,
                );
                self.sync_win_integration();
                self.prefetch_next();
                self.repaint();
                return true;
            }
        }

        // Immediately abort any old track's in-flight HTTP chunks to free bandwidth for the new track!
        *self.current_stream_source.lock().unwrap() = None;
        self.current_stream_expires_ms.store(0, Ordering::Relaxed);
        self.audio.stop();
        if start_sec > 0.0 {
            // Preserve restored/seeked position on the seekbar while the fresh stream resolves.
            self.audio.set_position_sec(start_sec);
        }
        self.sync_win_integration();

        self.runtime.spawn(async move {
            let mut res = ctrl.youtube.resolve_stream(&yt_id, prefer_cache).await;
            if res.is_err() && prefer_cache && ctrl.generation.load(Ordering::Relaxed) == gen {
                // Retry once bypassing any stale cached/prefetched entry before giving up.
                res = ctrl.youtube.resolve_stream(&yt_id, false).await;
            }
            if res.is_err()
                && !track.title.trim().is_empty()
                && ctrl.generation.load(Ordering::Relaxed) == gen
            {
                // Primary video ID may be age-restricted (e.g. "Sign in to confirm your age");
                // fall back to a matching playable audio upload automatically.
                if let Some(alt) = ctrl
                    .youtube
                    .resolve_alternate_stream(&yt_id, &track.title, &track.artist, track.duration)
                    .await
                {
                    res = Ok(alt);
                }
            }
            if ctrl.generation.load(Ordering::Relaxed) != gen {
                return;
            }
            match res {
                Ok(resolved) => {
                    ctrl.notify_network_ok();
                    *ctrl.current_stream_source.lock().unwrap() = Some(resolved.source.clone());
                    ctrl.current_stream_expires_ms
                        .store(extract_url_expire_ms(&resolved.url), Ordering::Relaxed);
                    let norm_on = ctrl
                        .store
                        .data
                        .read()
                        .unwrap()
                        .settings
                        .normalize_volume
                        .unwrap_or(false);
                    ctrl.audio.set_norm_gain_db(if norm_on {
                        resolved.loudness_db
                    } else {
                        None
                    });
                    ctrl.audio.load(
                        track.id.clone(),
                        AudioSource::Http {
                            url: resolved.url,
                            user_agent: resolved.user_agent,
                            initial_chunk: resolved.initial_chunk,
                            total_len: resolved.total_len,
                        },
                        start_sec,
                        true,
                    );
                    ctrl.sync_win_integration();
                    ctrl.prefetch_next();
                }
                Err(e) => {
                    eprintln!("[native-player] stream resolve failed for {yt_id}: {e}");
                    if is_network_disconnect_err(&e) {
                        ctrl.notify_network_error();
                    }
                    let show_err = {
                        let mut st = ctrl.state.lock().unwrap();
                        if ctrl.generation.load(Ordering::Relaxed) == gen {
                            st.is_resolving = false;
                            st.is_playing = false;
                            true
                        } else {
                            false
                        }
                    };
                    if show_err {
                        ctrl.set_transient_status(format!("Playback unavailable: {e}"));
                    }
                    ctrl.sync_win_integration();
                    ctrl.repaint();
                }
            }
        });
        true
    }

    pub fn prefetch_next(&self) {
        if self.offline_only() {
            return;
        }
        let upcoming: Vec<Track> = {
            let st = self.state.lock().unwrap();
            if st.queue.is_empty() {
                Vec::new()
            } else {
                let mut out = Vec::with_capacity(2);
                for offset in 1..=2 {
                    let idx = st.queue_index + offset;
                    if idx < st.queue.len() {
                        out.push(st.queue[idx].clone());
                    } else if st.repeat_mode == RepeatMode::All && st.queue.len() > 1 {
                        let wrap = idx % st.queue.len();
                        if wrap != st.queue_index {
                            out.push(st.queue[wrap].clone());
                        }
                    }
                }
                out
            }
        };
        for (i, t) in upcoming.into_iter().enumerate() {
            if self.store.local_audio_path(&t).is_some() {
                continue;
            }
            if let Some(yt) = t.youtube_id {
                let delay = if i == 0 { 0 } else { 250 };
                self.youtube.prefetch_in_background(yt, &self.runtime, delay);
            }
        }
    }

    pub fn prefetch_track(&self, youtube_id: String, delay_ms: u64) {
        if self.offline_only() {
            return;
        }
        self.youtube
            .prefetch_in_background(youtube_id, &self.runtime, delay_ms);
    }

    pub fn play(self: &Arc<Self>) {
        let action = {
            let mut st = self.state.lock().unwrap();
            if st.is_playing {
                return;
            }
            if st.current_track.is_none() {
                if !st.queue.is_empty() {
                    let t = st.queue[st.queue_index.min(st.queue.len() - 1)].clone();
                    st.current_track = Some(t.clone());
                    st.is_playing = true;
                    Some((t, self.audio.current_time_sec(), true, true))
                } else {
                    None
                }
            } else {
                st.is_playing = true;
                let has_dur = self.audio.duration_sec() > 0.0 || st.duration_override.is_some();
                let exp_ms = self.current_stream_expires_ms.load(Ordering::Relaxed);
                let url_expiring = exp_ms > 0 && now_ms().saturating_add(120_000) >= exp_ms;
                let needs_reload = !has_dur || self.audio.primary_needs_reload() || url_expiring;
                if !needs_reload {
                    self.audio.resume();
                    None
                } else {
                    st.is_resolving = true;
                    st.retried_track_id = None;
                    let resume_pos = self.audio.current_time_sec();
                    st.current_track
                        .clone()
                        .map(|t| (t, resume_pos, resume_pos < 1.0, !url_expiring))
                }
            }
        };
        if let Some((t, pos, record, prefer_cache)) = action {
            let started = self.start_playback_for(t.clone(), pos, prefer_cache);
            if started && record {
                self.record_play_stats(&t);
            }
        }
        self.sync_win_integration();
        self.repaint();
    }

    pub fn pause(&self) {
        {
            let mut st = self.state.lock().unwrap();
            if !st.is_playing {
                return;
            }
            st.is_playing = false;
        }
        self.audio.pause();
        self.persist_session_async();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn toggle_play(self: &Arc<Self>) {
        let is_playing = self.state.lock().unwrap().is_playing;
        if is_playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn seek_to(&self, seconds: f64) {
        self.crossfade_in_until_ms.store(0, Ordering::Relaxed);
        self.audio.set_fade_multiplier(1.0);
        self.audio.seek(seconds);
        self.persist_session_async();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn set_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 1.0);
        self.state.lock().unwrap().volume = v;
        self.audio.set_volume(v);
        self.repaint();
    }

    pub fn next_track(self: &Arc<Self>) {
        let offline = self.offline_only();
        let next = {
            let mut st = self.state.lock().unwrap();
            if st.queue.is_empty() {
                return;
            }
            let len = st.queue.len();
            let chosen_idx = if offline {
                let mut found = None;
                let max_steps = if st.repeat_mode == RepeatMode::All {
                    len
                } else {
                    len.saturating_sub(st.queue_index + 1)
                };
                for step in 1..=max_steps {
                    let cand = (st.queue_index + step) % len;
                    if self.is_song_available_offline(&st.queue[cand]) {
                        found = Some(cand);
                        break;
                    }
                }
                found
            } else if st.queue_index + 1 < len {
                Some(st.queue_index + 1)
            } else if st.repeat_mode == RepeatMode::All {
                if st.is_shuffle && len > 1 {
                    let cur_id = st.current_track.as_ref().map(|t| t.id.clone());
                    let seed = next_shuffle_seed(len);
                    shuffle_slice_seeded(&mut st.queue, seed);
                    if let Some(cid) = cur_id {
                        if st.queue[0].id == cid && len > 1 {
                            st.queue.swap(0, 1);
                        }
                    }
                }
                Some(0)
            } else {
                None
            };
            let Some(next_idx) = chosen_idx else {
                st.is_playing = false;
                self.audio.pause();
                drop(st);
                self.sync_win_integration();
                if offline {
                    self.set_transient_status(
                        "Offline Mode: no more downloaded tracks in queue".into(),
                    );
                } else {
                    self.repaint();
                }
                return;
            };
            st.queue_index = next_idx;
            let chosen = st.queue[next_idx].clone();
            st.current_track = Some(chosen.clone());
            st.duration_override = None;
            st.is_playing = true;
            st.is_resolving = true;
            st.retried_track_id = None;
            chosen
        };
        let started = self.start_playback_for(next.clone(), 0.0, true);
        if started {
            self.record_play_stats(&next);
        }
        self.persist_session_async();
        self.repaint();
    }

    pub fn previous_track(self: &Arc<Self>) {
        if self.audio.current_time_sec() > 3.0 {
            self.seek_to(0.0);
            return;
        }
        let offline = self.offline_only();
        let prev = {
            let mut st = self.state.lock().unwrap();
            if st.queue.is_empty() {
                return;
            }
            let len = st.queue.len();
            let chosen_idx = if offline {
                let mut found = None;
                let max_steps = if st.repeat_mode == RepeatMode::All {
                    len
                } else {
                    st.queue_index
                };
                for step in 1..=max_steps {
                    let cand = (st.queue_index + len - step) % len;
                    if self.is_song_available_offline(&st.queue[cand]) {
                        found = Some(cand);
                        break;
                    }
                }
                found.or_else(|| {
                    if self.is_song_available_offline(&st.queue[st.queue_index]) {
                        Some(st.queue_index)
                    } else {
                        None
                    }
                })
            } else if st.queue_index > 0 {
                Some(st.queue_index - 1)
            } else if st.repeat_mode == RepeatMode::All {
                Some(len - 1)
            } else {
                Some(0)
            };
            let Some(prev_idx) = chosen_idx else {
                st.is_playing = false;
                self.audio.pause();
                drop(st);
                self.sync_win_integration();
                self.set_transient_status("Offline Mode: no downloaded previous track".into());
                return;
            };
            st.queue_index = prev_idx;
            let chosen = st.queue[prev_idx].clone();
            st.current_track = Some(chosen.clone());
            st.duration_override = None;
            st.is_playing = true;
            st.is_resolving = true;
            st.retried_track_id = None;
            chosen
        };
        let started = self.start_playback_for(prev.clone(), 0.0, true);
        if started {
            self.record_play_stats(&prev);
        }
        self.persist_session_async();
        self.repaint();
    }

    fn on_track_ended(self: &Arc<Self>) {
        if self.sleep_end_of_song.swap(false, Ordering::Relaxed) {
            self.audio.pause();
            self.clear_preloaded_next_deck();
            self.state.lock().unwrap().is_playing = false;
            {
                let mut d = self.store.data.write().unwrap();
                d.settings.sleep_timer_minutes = 0;
            }
            self.persist_session();
            self.sync_win_integration();
            self.repaint();
            return;
        }
        let repeat_one = {
            let st = self.state.lock().unwrap();
            if st.repeat_mode == RepeatMode::One {
                st.current_track.clone()
            } else {
                None
            }
        };
        if let Some(t) = repeat_one {
            if self.start_playback_for(t.clone(), 0.0, true) {
                self.record_play_stats(&t);
            }
            return;
        }
        if self.store.data.read().unwrap().settings.auto_play_next {
            self.next_track();
        } else {
            self.state.lock().unwrap().is_playing = false;
            self.sync_win_integration();
            self.repaint();
        }
    }

    fn on_track_error(self: &Arc<Self>, was_playing: bool, skip_local: bool) {
        if !was_playing {
            // If the user paused right as an old stream chunk failed (e.g. after a long pause/expiry),
            // never unpause or skip ahead — keep the paused position and let play() re-resolve cleanly.
            let mut st = self.state.lock().unwrap();
            st.is_playing = false;
            st.is_resolving = false;
            st.retried_track_id = None;
            drop(st);
            self.sync_win_integration();
            self.repaint();
            return;
        }
        let resume_pos = self.audio.current_time_sec();
        let retry = {
            let mut st = self.state.lock().unwrap();
            let cur_id = st.current_track.as_ref().map(|t| t.id.clone());
            if cur_id.is_some() && cur_id != st.retried_track_id {
                st.retried_track_id = cur_id;
                st.is_playing = true;
                st.is_resolving = true;
                st.current_track.clone()
            } else {
                None
            }
        };
        if let Some(t) = retry {
            let allow_local = !(skip_local && t.youtube_id.is_some() && !self.offline_only());
            if !allow_local {
                self.set_transient_status(format!(
                    "Offline file unavailable — streaming '{}' online",
                    t.title
                ));
            }
            self.repaint();
            self.start_playback_for_inner(
                t,
                if resume_pos > 1.0 { resume_pos } else { 0.0 },
                false,
                allow_local,
            );
            return;
        }
        self.set_transient_status(
            "Track stream failed — advancing or check Settings > Health".into(),
        );
        if self.store.data.read().unwrap().settings.auto_play_next {
            let has_more = {
                let st = self.state.lock().unwrap();
                st.queue.len() > 1
                    && (st.queue_index + 1 < st.queue.len() || st.repeat_mode == RepeatMode::All)
            };
            if has_more {
                self.next_track();
                return;
            }
        }
        self.sync_win_integration();
        self.repaint();
    }

    pub fn toggle_repeat_mode(&self) {
        {
            let mut st = self.state.lock().unwrap();
            st.repeat_mode = match st.repeat_mode {
                RepeatMode::Off => RepeatMode::All,
                RepeatMode::All => RepeatMode::One,
                RepeatMode::One => RepeatMode::Off,
            };
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.repaint();
    }

    pub fn toggle_shuffle(&self) {
        // One guard: a second lock() on the same line deadlocks.
        {
            let mut st = self.state.lock().unwrap();
            st.is_shuffle = !st.is_shuffle;
            if st.is_shuffle {
                let qi = st.queue_index;
                let len = st.queue.len();
                shuffle_upcoming_queue(&mut st.queue, qi, next_shuffle_seed(len));
            } else {
                st.is_smart_shuffle = false;
                remove_smart_suggested_from_queue(&mut st);
                self.smart_shuffle_gen.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.repaint();
    }

    /// Cycles Shuffle -> Smart Shuffle -> Off (Spotify-style 3-state shuffle button).
    /// Returns a short user-facing status message for toast feedback.
    pub fn cycle_shuffle_mode(self: &Arc<Self>) -> &'static str {
        enum NextAction {
            Off,
            Shuffle,
            Smart,
        }
        let action = {
            let mut st = self.state.lock().unwrap();
            if !st.is_shuffle {
                st.is_shuffle = true;
                st.is_smart_shuffle = false;
                let qi = st.queue_index;
                let len = st.queue.len();
                shuffle_upcoming_queue(&mut st.queue, qi, next_shuffle_seed(len));
                NextAction::Shuffle
            } else if !st.is_smart_shuffle {
                st.is_smart_shuffle = true;
                let qi = st.queue_index;
                let len = st.queue.len();
                shuffle_upcoming_queue(&mut st.queue, qi, next_shuffle_seed(len));
                NextAction::Smart
            } else {
                st.is_shuffle = false;
                st.is_smart_shuffle = false;
                remove_smart_suggested_from_queue(&mut st);
                self.smart_shuffle_gen.fetch_add(1, Ordering::Relaxed);
                NextAction::Off
            }
        };
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.repaint();
        match action {
            NextAction::Off => "Shuffle off",
            NextAction::Shuffle => "Shuffle on",
            NextAction::Smart => {
                self.inject_smart_suggestions_into_queue();
                if self.offline_only() {
                    "Smart Shuffle on (offline — shuffling queue only)"
                } else {
                    "Smart Shuffle on — adding suggested songs"
                }
            }
        }
    }

    /// Shuffles `list` immediately, starts playback, and weaves related suggested tracks into
    /// the upcoming queue in the background (deduplicated against the playlist).
    pub fn play_smart_shuffle(self: &Arc<Self>, mut list: Vec<Track>) {
        if list.is_empty() {
            return;
        }
        let seed = next_shuffle_seed(list.len());
        shuffle_slice_seeded(&mut list, seed);
        {
            let mut st = self.state.lock().unwrap();
            st.is_shuffle = true;
            st.is_smart_shuffle = true;
            st.smart_suggested_ids.clear();
        }
        self.play_queue_inner(list, 0, false, true);
    }

    /// Fetches up to 3 seeds' worth of similar songs from YouTube Music and interleaves them
    /// into the upcoming queue when Smart Shuffle is active.
    pub fn inject_smart_suggestions_into_queue(self: &Arc<Self>) {
        if self.offline_only() {
            return;
        }
        let sgen = self.smart_shuffle_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (seeds, existing_ids, existing_keys) = {
            let st = self.state.lock().unwrap();
            if !st.is_smart_shuffle || st.queue.is_empty() {
                return;
            }
            let yt_tracks: Vec<String> = st
                .queue
                .iter()
                .filter_map(|t| t.youtube_id.clone())
                .collect();
            if yt_tracks.is_empty() {
                return;
            }
            let mut picked: Vec<String> = Vec::new();
            for idx in [0, yt_tracks.len() / 2, yt_tracks.len() - 1] {
                let id = &yt_tracks[idx];
                if !picked.contains(id) {
                    picked.push(id.to_string());
                }
            }
            let ids: HashSet<String> = st.queue.iter().map(|t| t.id.clone()).collect();
            let keys: HashSet<String> = st
                .queue
                .iter()
                .map(|t| format!("{}|{}", t.title.to_ascii_lowercase(), t.artist.to_ascii_lowercase()))
                .collect();
            (picked, ids, keys)
        };

        let p = self.clone();
        self.runtime.spawn(async move {
            let mut set = tokio::task::JoinSet::new();
            for vid in seeds {
                let yt = p.youtube.clone();
                set.spawn(async move { yt.similar_songs(&vid).await });
            }
            let mut candidates = Vec::new();
            while let Some(res) = set.join_next().await {
                if let Ok(list) = res {
                    candidates.extend(list);
                }
            }
            if p.smart_shuffle_gen.load(Ordering::Relaxed) != sgen || candidates.is_empty() {
                return;
            }
            let mut seen_ids = existing_ids;
            let mut seen_keys = existing_keys;
            let mut fresh = Vec::new();
            for t in candidates {
                let key = format!("{}|{}", t.title.to_ascii_lowercase(), t.artist.to_ascii_lowercase());
                if seen_ids.insert(t.id.clone()) && seen_keys.insert(key) {
                    fresh.push(t);
                }
                if fresh.len() >= 14 {
                    break;
                }
            }
            if fresh.is_empty() {
                return;
            }
            {
                let mut d = p.store.data.write().unwrap();
                for t in &fresh {
                    d.track_store.insert(t.id.clone(), t.clone());
                }
            }
            let changed = {
                let mut st = p.state.lock().unwrap();
                if !st.is_smart_shuffle || st.queue.is_empty() {
                    false
                } else {
                    let cur = st.queue_index.min(st.queue.len() - 1);
                    let head = st.queue[..=cur].to_vec();
                    let upcoming = st.queue[cur + 1..].to_vec();
                    let (mixed, added_ids) = interleave_smart_suggestions(&upcoming, &fresh, 2);
                    if added_ids.is_empty() {
                        false
                    } else {
                        for id in added_ids {
                            st.smart_suggested_ids.insert(id);
                        }
                        let mut new_q = Vec::with_capacity(head.len() + mixed.len());
                        new_q.extend(head);
                        new_q.extend(mixed);
                        st.queue = new_q;
                        true
                    }
                }
            };
            if changed {
                p.clear_preloaded_next_deck();
                p.persist_session_async();
                p.prefetch_next();
                p.repaint();
            }
        });
    }

    pub fn add_to_queue(&self, track: Track) {
        {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
        }
        self.state.lock().unwrap().queue.push(track);
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    pub fn add_tracks_to_queue(&self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            for t in &tracks {
                d.track_store.insert(t.id.clone(), t.clone());
            }
        }
        {
            let mut st = self.state.lock().unwrap();
            for t in tracks {
                if !st.queue.iter().any(|q| q.id == t.id) {
                    st.queue.push(t);
                }
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    pub fn remove_from_queue(&self, idx: usize) {
        let mut st = self.state.lock().unwrap();
        if idx < st.queue.len() {
            st.queue.remove(idx);
            if idx < st.queue_index && st.queue_index > 0 {
                st.queue_index -= 1;
            } else if st.queue_index >= st.queue.len() && !st.queue.is_empty() {
                st.queue_index = st.queue.len() - 1;
            }
        }
        drop(st);
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.repaint();
    }

    pub fn toggle_favorite(self: &Arc<Self>, track: &Track) {
        let (added, auto_dl) = {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
            if let Some(pos) = d.favorites.iter().position(|id| id == &track.id) {
                d.favorites.remove(pos);
                (false, false)
            } else {
                d.favorites.push(track.id.clone());
                (true, d.settings.auto_download_likes)
            }
        };
        if added && auto_dl && !track.is_local.unwrap_or(false) && !self.offline_only() {
            self.download_track(track.clone());
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn download_track(self: &Arc<Self>, track: Track) {
        if self.offline_only() {
            self.set_transient_status(
                "Offline Mode is on — disable Offline Mode to download tracks".into(),
            );
            return;
        }
        let ctrl = self.clone();
        self.runtime.spawn(async move {
            let c2 = ctrl.clone();
            let _ = ctrl
                .downloads
                .download_track(track, move |status| {
                    if status.is_some() {
                        c2.state.lock().unwrap().download_status = status;
                    }
                    c2.repaint();
                })
                .await;
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            ctrl.state.lock().unwrap().download_status = None;
            ctrl.repaint();
        });
    }

    pub fn remove_download(&self, track_id: &str) {
        self.downloads.remove_download(track_id);
        {
            let mut d = self.store.data.write().unwrap();
            unmark_smart_download_in_extra(&mut d.settings.extra, track_id);
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn create_playlist(&self, name: &str) {
        if name.trim().is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.playlists.push(Playlist {
                id: format!("pl-{}", now_ms()),
                name: name.trim().to_string(),
                description: None,
                track_ids: Vec::new(),
                created_at: now_ms(),
                cover_url: None,
            });
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn create_playlist_with_track(&self, name: &str, track: &Track) -> Option<String> {
        let clean = name.trim();
        if clean.is_empty() {
            return None;
        }
        let pid = format!("pl-{}", now_ms());
        {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
            d.playlists.push(Playlist {
                id: pid.clone(),
                name: clean.to_string(),
                description: None,
                track_ids: vec![track.id.clone()],
                created_at: now_ms(),
                cover_url: None,
            });
        }
        self.store.save_now();
        self.repaint();
        Some(pid)
    }

    pub fn delete_playlist(&self, pid: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            d.playlists.retain(|p| p.id != pid);
            if let Some(arr) = d
                .settings
                .extra
                .get_mut("pinnedPlaylists")
                .and_then(|v| v.as_array_mut())
            {
                arr.retain(|x| x.as_str() != Some(pid));
            }
        }
        self.store.save_now();
        self.repaint();
    }

    /// Pins or unpins a playlist to the top of the Sidebar and Library. Returns `true` if now pinned.
    pub fn toggle_pin_playlist(&self, pid: &str) -> bool {
        let pinned_now;
        {
            let mut d = self.store.data.write().unwrap();
            let mut list: Vec<String> = d
                .settings
                .extra
                .get("pinnedPlaylists")
                .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                .unwrap_or_default();
            if let Some(pos) = list.iter().position(|x| x == pid) {
                list.remove(pos);
                pinned_now = false;
            } else {
                list.insert(0, pid.to_string());
                pinned_now = true;
            }
            if let Ok(val) = serde_json::to_value(&list) {
                d.settings.extra.insert("pinnedPlaylists".into(), val);
            }
        }
        self.store.save_async(&self.runtime);
        self.repaint();
        pinned_now
    }

    /// 3-step A-B Loop toggle: 1st tap marks A, 2nd tap marks B (auto-swapping if B < A) and loops,
    /// 3rd tap clears loop. Returns a user-facing status message.
    pub fn toggle_ab_loop_point(&self) -> String {
        let (cur_id, fallback_dur) = {
            let st = self.state.lock().unwrap();
            let Some(ref ct) = st.current_track else {
                return "No track playing.".into();
            };
            (ct.id.clone(), st.duration_override.unwrap_or(ct.duration))
        };
        let (pos, dur) = self.live_timing(fallback_dur);
        let t = pos.clamp(0.0, dur.max(pos));
        let mut ab = self.ab_loop.lock().unwrap();
        let next = step_ab_loop(ab.take(), &cur_id, t);
        let msg = match &next {
            Some((_, a, None)) => format!("Loop A set at {}", crate::ui_widgets::format_time(*a)),
            Some((_, a, Some(b))) => format!(
                "Looping {} -> {}",
                crate::ui_widgets::format_time(*a),
                crate::ui_widgets::format_time(*b)
            ),
            None => "A-B loop cleared.".into(),
        };
        let has_b = matches!(&next, Some((_, _, Some(_))));
        *ab = next;
        drop(ab);
        if has_b {
            self.clear_preloaded_next_deck();
        }
        self.repaint();
        msg
    }

    pub fn clear_ab_loop(&self) {
        *self.ab_loop.lock().unwrap() = None;
        self.repaint();
    }

    pub fn add_track_to_playlist(&self, pid: &str, track: &Track) {
        {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                if !p.track_ids.iter().any(|id| id == &track.id) {
                    p.track_ids.push(track.id.clone());
                }
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn add_tracks_to_playlist(&self, pid: &str, tracks: &[Track]) -> usize {
        let mut added = 0usize;
        {
            let mut d = self.store.data.write().unwrap();
            for t in tracks {
                d.track_store.insert(t.id.clone(), t.clone());
            }
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                for t in tracks {
                    if !p.track_ids.iter().any(|id| id == &t.id) {
                        p.track_ids.push(t.id.clone());
                        added += 1;
                    }
                }
            }
        }
        if added > 0 {
            self.store.save_async(&self.runtime);
            self.repaint();
        }
        added
    }

    pub fn add_track_bookmark(
        &self,
        track_id: &str,
        time_sec: f64,
        label: Option<String>,
    ) -> TrackBookmark {
        let t_clean = (time_sec.max(0.0) * 10.0).round() / 10.0;
        let lbl = label
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| crate::ui_widgets::format_time(t_clean));
        let bm = TrackBookmark {
            time_sec: t_clean,
            label: lbl,
        };
        {
            let mut d = self.store.data.write().unwrap();
            let map = d
                .settings
                .extra
                .entry("trackBookmarks".into())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = map.as_object_mut() {
                let mut list: Vec<TrackBookmark> = obj
                    .get(track_id)
                    .and_then(|v| serde_json::from_value::<Vec<TrackBookmark>>(v.clone()).ok())
                    .unwrap_or_default();
                insert_track_bookmark(&mut list, bm.clone());
                if let Ok(val) = serde_json::to_value(&list) {
                    obj.insert(track_id.to_string(), val);
                }
            }
        }
        self.store.save_async(&self.runtime);
        self.repaint();
        bm
    }

    pub fn remove_track_bookmark(&self, track_id: &str, time_sec: f64) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(obj) = d
                .settings
                .extra
                .get_mut("trackBookmarks")
                .and_then(|v| v.as_object_mut())
            {
                let mut list: Vec<TrackBookmark> = obj
                    .get(track_id)
                    .and_then(|v| serde_json::from_value::<Vec<TrackBookmark>>(v.clone()).ok())
                    .unwrap_or_default();
                list.retain(|b| (b.time_sec - time_sec).abs() > 0.25);
                if list.is_empty() {
                    obj.remove(track_id);
                } else if let Ok(val) = serde_json::to_value(&list) {
                    obj.insert(track_id.to_string(), val);
                }
            }
        }
        self.store.save_async(&self.runtime);
        self.repaint();
    }

    /// Follows or unfollows an artist (shown in Home "Followed Artists" & top of Library -> Artists).
    pub fn toggle_follow_artist(&self, name: &str, photo: Option<String>) -> bool {
        let clean = name.trim();
        if clean.is_empty() {
            return false;
        }
        let following_now;
        {
            let mut d = self.store.data.write().unwrap();
            let mut list: Vec<FollowedArtist> = d
                .settings
                .extra
                .get("followedArtists")
                .and_then(|v| serde_json::from_value::<Vec<FollowedArtist>>(v.clone()).ok())
                .unwrap_or_default();
            if let Some(pos) = list.iter().position(|a| a.name.eq_ignore_ascii_case(clean)) {
                list.remove(pos);
                following_now = false;
            } else {
                list.insert(
                    0,
                    FollowedArtist {
                        name: clean.to_string(),
                        photo: photo.filter(|p| !p.trim().is_empty()),
                    },
                );
                following_now = true;
            }
            if let Ok(val) = serde_json::to_value(&list) {
                d.settings.extra.insert("followedArtists".into(), val);
            }
        }
        self.store.save_async(&self.runtime);
        self.repaint();
        following_now
    }

    pub fn remove_track_from_playlist(&self, pid: &str, tid: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                p.track_ids.retain(|id| id != tid);
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn deduplicate_playlist(&self, pid: &str) -> usize {
        let removed = {
            let mut d = self.store.data.write().unwrap();
            let store_snap = d.track_store.clone();
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                let (deduped, count) = dedupe_playlist_track_ids(&p.track_ids, &store_snap);
                if count > 0 {
                    p.track_ids = deduped;
                }
                count
            } else {
                0
            }
        };
        if removed > 0 {
            self.store.save_now();
            self.repaint();
        }
        removed
    }

    pub fn update_eq(&self, eq: EqualizerSettings) {
        let dev_hint = {
            let g = self.last_audio_device.lock().unwrap();
            if g.is_empty() { None } else { Some(g.clone()) }
        };
        let dev_name = dev_hint.unwrap_or_else(|| self.audio.output_device_info().0);
        let cur_vol = self.state.lock().unwrap().volume;
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.equalizer = eq.clone();
            let remember_eq = d
                .settings
                .extra
                .get("eqRememberPerDevice")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let remember_profile = d
                .settings
                .extra
                .get("perDeviceProfilesEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(remember_eq);
            if remember_eq && !dev_name.is_empty() {
                if let Ok(val) = serde_json::to_value(&eq) {
                    let map = d
                        .settings
                        .extra
                        .entry("eqPerDevice".into())
                        .or_insert_with(|| serde_json::json!({}));
                    if let Some(obj) = map.as_object_mut() {
                        obj.insert(dev_name.clone(), val);
                    }
                }
            }
            if remember_profile && !dev_name.is_empty() {
                let prof = build_device_profile_from_settings(&d.settings, cur_vol);
                save_device_profile_in_extra(&mut d.settings.extra, &dev_name, &prof);
            }
        }
        self.audio.set_eq(eq);
        self.store.save_now();
        self.repaint();
    }

    pub fn update_settings_with(&self, f: impl FnOnce(&mut SettingsState)) {
        let (eq, speed, cf, auto_next) = {
            let mut d = self.store.data.write().unwrap();
            f(&mut d.settings);
            (
                d.settings.equalizer.clone(),
                d.settings.playback_speed,
                d.settings.crossfade_seconds.unwrap_or(0.0),
                d.settings.auto_play_next,
            )
        };
        self.audio.set_eq(eq);
        self.audio.set_speed(speed);
        self.audio.set_crossfade_secs(cf);
        if !auto_next {
            self.clear_preloaded_next_deck();
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn spectrum_bars(&self) -> [f32; 32] {
        self.audio.spectrum_bars()
    }

    pub fn waveform_samples(&self) -> [f32; 32] {
        self.audio.waveform_samples()
    }

    pub fn play_next(&self, track: Track) {
        {
            let mut d = self.store.data.write().unwrap();
            d.track_store.insert(track.id.clone(), track.clone());
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.queue.is_empty() {
                st.queue.push(track);
            } else {
                let insert_at = (st.queue_index + 1).min(st.queue.len());
                st.queue.insert(insert_at, track);
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    pub fn start_radio(self: &Arc<Self>, track: Track) {
        self.play_with_radio(track.clone(), vec![track]);
    }

    pub fn rename_playlist(&self, pid: &str, name: &str) {
        let clean = name.trim();
        if clean.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                p.name = clean.to_string();
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn move_playlist_track(&self, pid: &str, from: usize, to: usize) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(p) = d.playlists.iter_mut().find(|p| p.id == pid) {
                let n = p.track_ids.len();
                if from < n && n > 1 {
                    let target = to.min(n - 1);
                    if from != target {
                        let item = p.track_ids.remove(from);
                        p.track_ids.insert(target, item);
                    }
                }
            }
        }
        self.store.save_now();
        self.repaint();
    }

    #[allow(dead_code)]
    pub fn reorder_playlist_track(&self, playlist_id: &str, from: usize, to: usize) {
        self.move_playlist_track(playlist_id, from, to);
    }

    /// Inserts an imported playlist or updates the matching existing imported playlist in place
    /// (matching either an embedded `source_tag` in description or same case-insensitive name on
    /// an earlier `"Imported..."` playlist) so re-importing never creates duplicate playlists.
    /// Returns `true` if an existing playlist was updated.
    pub fn upsert_imported_playlist(
        &self,
        name: &str,
        desc: &str,
        source_tag: Option<&str>,
        tracks: Vec<Track>,
    ) -> bool {
        if tracks.is_empty() {
            return false;
        }
        let updated = {
            let mut d = self.store.data.write().unwrap();
            upsert_imported_playlist_in_data(&mut d, name, desc, source_tag, tracks)
        };
        self.store.save_now();
        self.repaint();
        updated
    }

    pub fn save_mix_as_playlist(&self, name: &str, desc: &str, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            let mut ids = Vec::with_capacity(tracks.len());
            for t in &tracks {
                d.track_store.insert(t.id.clone(), t.clone());
                if !ids.iter().any(|x| x == &t.id) {
                    ids.push(t.id.clone());
                }
            }
            let cover = tracks.first().and_then(|t| t.cover_url.clone());
            d.playlists.push(Playlist {
                id: format!("pl-{}", now_ms()),
                name: name.to_string(),
                description: Some(desc.to_string()),
                track_ids: ids,
                created_at: now_ms(),
                cover_url: cover,
            });
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn download_playlist(self: &Arc<Self>, title: String, tracks: Vec<Track>) {
        if self.offline_only() {
            self.set_transient_status(
                "Offline Mode is on — disable Offline Mode to download playlists".into(),
            );
            return;
        }
        let ctrl = self.clone();
        self.runtime.spawn(async move {
            let total = tracks.len();
            for (i, t) in tracks.into_iter().enumerate() {
                if ctrl.offline_only() {
                    break;
                }
                if t.is_local.unwrap_or(false) {
                    continue;
                }
                {
                    let already = ctrl.store.data.read().unwrap().downloads.contains(&t.id);
                    if already {
                        continue;
                    }
                }
                let status = format!("Downloading {title}: {}/{total}", i + 1);
                ctrl.state.lock().unwrap().download_status = Some(status);
                ctrl.repaint();
                let _ = ctrl.downloads.download_track(t, |_| {}).await;
            }
            ctrl.state.lock().unwrap().download_status = Some(format!("Finished downloading {title}"));
            ctrl.repaint();
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            ctrl.state.lock().unwrap().download_status = None;
            ctrl.repaint();
        });
    }

    pub fn clear_downloads(&self) {
        let ids: Vec<String> = self.store.data.read().unwrap().downloads.clone();
        for id in ids {
            self.downloads.remove_download(&id);
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.extra.remove("smartDownloadedIds");
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn probe_import_drafts(&self, paths: Vec<std::path::PathBuf>) -> Vec<ImportSongDraft> {
        let covers_dir = self.store.data_dir.join("covers");
        let mut drafts = Vec::new();
        for p in paths {
            if !p.exists() {
                continue;
            }
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Local Track")
                .trim()
                .to_string();
            let (fallback_artist, fallback_title) = if let Some((a, t)) = stem.split_once(" - ") {
                (a.trim().to_string(), t.trim().to_string())
            } else {
                ("Local Library".to_string(), stem)
            };
            let path_str = p.to_string_lossy().into_owned();
            let mut h = 2166136261u64;
            for b in path_str.bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(16777619);
            }
            let id = format!("local-{h:016x}");
            let (meta_title, meta_artist, meta_album, meta_genre, duration, cover_url) =
                probe_local_metadata(&p, &id, &covers_dir);
            drafts.push(ImportSongDraft {
                path: p,
                id,
                title: meta_title.unwrap_or(fallback_title),
                artist: meta_artist.unwrap_or(fallback_artist),
                album: meta_album.unwrap_or_else(|| "Local Files".into()),
                genre: meta_genre,
                duration,
                embedded_cover: cover_url,
                custom_cover: None,
            });
        }
        drafts
    }

    pub fn commit_import_drafts(&self, drafts: Vec<ImportSongDraft>) -> Vec<Track> {
        if drafts.is_empty() {
            return Vec::new();
        }
        let mut added = Vec::with_capacity(drafts.len());
        for dr in drafts {
            let title = if dr.title.trim().is_empty() {
                dr.path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Local Track")
                    .to_string()
            } else {
                dr.title.trim().to_string()
            };
            let artist = if dr.artist.trim().is_empty() {
                "Local Library".to_string()
            } else {
                dr.artist.trim().to_string()
            };
            let album = if dr.album.trim().is_empty() {
                "Local Files".to_string()
            } else {
                dr.album.trim().to_string()
            };
            let cover_url = dr.custom_cover.or(dr.embedded_cover);
            added.push(Track {
                id: dr.id,
                title,
                artist,
                album,
                duration: dr.duration,
                url: dr.path.to_string_lossy().into_owned(),
                cover_url,
                is_local: Some(true),
                is_you_tube: Some(false),
                youtube_id: None,
                genre: dr.genre,
                added_at: now_ms(),
            });
        }
        {
            let mut d = self.store.data.write().unwrap();
            for t in &added {
                d.track_store.insert(t.id.clone(), t.clone());
                if let Some(pos) = d.tracks.iter().position(|x| x.id == t.id) {
                    d.tracks[pos] = t.clone();
                } else {
                    d.tracks.insert(0, t.clone());
                }
            }
        }
        self.store.save_now();
        self.repaint();
        added
    }

    #[allow(dead_code)]
    pub fn import_local_tracks(&self, paths: Vec<std::path::PathBuf>) -> usize {
        let drafts = self.probe_import_drafts(paths);
        self.commit_import_drafts(drafts).len()
    }

    pub fn hide_artist(&self, artist: &str) {
        let mut d = self.store.data.write().unwrap();
        if !d.hidden_artists.iter().any(|a| a.eq_ignore_ascii_case(artist)) {
            d.hidden_artists.push(artist.to_string());
        }
        drop(d);
        self.store.save_now();
        self.repaint();
    }

    pub fn restore_hidden_artists(&self) {
        self.store.data.write().unwrap().hidden_artists.clear();
        self.store.save_now();
        self.repaint();
    }

    pub fn set_sleep_timer(&self, minutes: i32) {
        if minutes < 0 {
            self.sleep_deadline_ms.store(0, Ordering::Relaxed);
            self.sleep_end_of_song.store(true, Ordering::Relaxed);
            self.clear_preloaded_next_deck();
        } else if minutes == 0 {
            self.sleep_deadline_ms.store(0, Ordering::Relaxed);
            self.sleep_end_of_song.store(false, Ordering::Relaxed);
        } else {
            self.sleep_end_of_song.store(false, Ordering::Relaxed);
            self.sleep_deadline_ms
                .store(now_ms() + (minutes as u64) * 60_000, Ordering::Relaxed);
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.sleep_timer_minutes = minutes;
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn sleep_status_label(&self) -> Option<String> {
        if self.sleep_end_of_song.load(Ordering::Relaxed) {
            return Some("End of song".into());
        }
        format_sleep_countdown(self.sleep_deadline_ms.load(Ordering::Relaxed), now_ms())
    }

    fn record_listening_seconds(&self, secs: u64, artist: &str) {
        let day = day_key_from_unix(now_ms() / 1000);
        let mut d = self.store.data.write().unwrap();
        let entry = d
            .settings
            .extra
            .entry("listeningStats".into())
            .or_insert_with(|| serde_json::json!({ "days": {}, "artists": {} }));
        if let Some(obj) = entry.as_object_mut() {
            let days = obj.entry("days").or_insert_with(|| serde_json::json!({}));
            if let Some(dm) = days.as_object_mut() {
                let prev = dm.get(&day).and_then(|v| v.as_u64()).unwrap_or(0);
                dm.insert(day, serde_json::json!(prev + secs));
            }
            if !artist.trim().is_empty() && artist != "YouTube Artist" {
                let arts = obj.entry("artists").or_insert_with(|| serde_json::json!({}));
                if let Some(am) = arts.as_object_mut() {
                    let prev = am.get(artist).and_then(|v| v.as_u64()).unwrap_or(0);
                    am.insert(artist.to_string(), serde_json::json!(prev + secs));
                }
            }
        }
    }

    pub fn listening_stats(&self) -> ListeningStatsSummary {
        let now_sec = now_ms() / 1000;
        let today = day_key_from_unix(now_sec);
        let d = self.store.data.read().unwrap();
        let mut days_map: HashMap<String, u64> = HashMap::new();
        let mut artists_map: HashMap<String, u64> = HashMap::new();
        if let Some(val) = d.settings.extra.get("listeningStats") {
            if let Some(dm) = val.get("days").and_then(|v| v.as_object()) {
                for (k, v) in dm {
                    days_map.insert(k.clone(), v.as_u64().unwrap_or(0));
                }
            }
            if let Some(am) = val.get("artists").and_then(|v| v.as_object()) {
                for (k, v) in am {
                    artists_map.insert(k.clone(), v.as_u64().unwrap_or(0));
                }
            }
        }
        let today_secs = days_map.get(&today).copied().unwrap_or(0);
        let total_secs: u64 = days_map.values().sum();
        let mut week_secs = 0u64;
        for off in 0..7 {
            let k = day_key_from_unix(now_sec.saturating_sub(off * 86_400));
            week_secs += days_map.get(&k).copied().unwrap_or(0);
        }
        let mut month_secs = 0u64;
        for off in 0..30 {
            let k = day_key_from_unix(now_sec.saturating_sub(off * 86_400));
            month_secs += days_map.get(&k).copied().unwrap_or(0);
        }
        let mut streak = 0u32;
        for off in 0..365 {
            let k = day_key_from_unix(now_sec.saturating_sub(off * 86_400));
            if days_map.get(&k).copied().unwrap_or(0) > 0 {
                streak += 1;
            } else if off > 0 {
                break;
            }
        }
        let mut longest_streak = streak;
        let mut active_days: Vec<i64> = days_map
            .iter()
            .filter_map(|(k, &v)| if v > 0 { civil_days_from_key(k) } else { None })
            .collect();
        active_days.sort_unstable();
        active_days.dedup();
        let mut run = 0u32;
        let mut prev_day: Option<i64> = None;
        for day in active_days {
            if prev_day.map(|p| day - p == 1).unwrap_or(false) {
                run += 1;
            } else {
                run = 1;
            }
            prev_day = Some(day);
            if run > longest_streak {
                longest_streak = run;
            }
        }
        let mut last14 = Vec::with_capacity(14);
        for off in (0..14).rev() {
            let k = day_key_from_unix(now_sec.saturating_sub(off * 86_400));
            let label = k.get(8..10).unwrap_or("").to_string();
            let s = days_map.get(&k).copied().unwrap_or(0);
            last14.push((k, label, s));
        }
        let mut top_artists: Vec<(String, u64)> = artists_map.into_iter().collect();
        top_artists.sort_by(|a, b| b.1.cmp(&a.1));
        top_artists.truncate(8);
        let mut top_songs: Vec<(Track, u32)> = d
            .play_counts
            .iter()
            .filter_map(|(id, &cnt)| {
                if cnt > 0 {
                    d.track_store.get(id).cloned().map(|t| (t, cnt))
                } else {
                    None
                }
            })
            .collect();
        top_songs.sort_by(|a, b| b.1.cmp(&a.1));
        top_songs.truncate(10);
        ListeningStatsSummary {
            today_secs,
            week_secs,
            month_secs,
            total_secs,
            streak_days: streak,
            longest_streak,
            last14,
            top_artists,
            top_songs,
        }
    }

    pub fn export_backup_json(&self) -> Result<String, String> {
        let d = self.store.data.read().unwrap();
        serde_json::to_string_pretty(&*d).map_err(|e| format!("Serialize error: {e}"))
    }

    pub fn import_backup_json(&self, raw: &str) -> Result<usize, String> {
        let parsed = serde_json::from_str::<crate::storage::PersistedData>(raw)
            .map_err(|e| format!("Invalid backup file: {e}"))?;
        let count = parsed.tracks.len() + parsed.playlists.len();
        {
            let mut d = self.store.data.write().unwrap();
            for t in parsed.tracks {
                d.track_store.insert(t.id.clone(), t.clone());
                if !d.tracks.iter().any(|x| x.id == t.id) {
                    d.tracks.push(t);
                }
            }
            for (k, v) in parsed.track_store {
                d.track_store.entry(k).or_insert(v);
            }
            for pl in parsed.playlists {
                if !d.playlists.iter().any(|p| p.id == pl.id) {
                    d.playlists.push(pl);
                }
            }
            for fid in parsed.favorites {
                if !d.favorites.contains(&fid) {
                    d.favorites.push(fid);
                }
            }
        }
        self.store.save_now();
        self.repaint();
        Ok(count)
    }

    pub fn active_downloads(&self) -> Vec<ActiveDownload> {
        self.downloads.active_list()
    }

    pub fn alarm_config(&self) -> AlarmConfig {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("alarm")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn save_alarm_config(&self, cfg: AlarmConfig) {
        if let Ok(val) = serde_json::to_value(&cfg) {
            let mut d = self.store.data.write().unwrap();
            d.settings.extra.insert("alarm".into(), val);
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn active_alarm_ringing(&self) -> Option<AlarmRingingState> {
        self.alarm_ringing.lock().unwrap().clone()
    }

    pub fn dismiss_alarm(&self, snooze: bool) {
        let prev = self.alarm_ringing.lock().unwrap().take();
        self.audio.pause();
        {
            let mut st = self.state.lock().unwrap();
            st.is_playing = false;
            if let Some(ref r) = prev {
                st.volume = r.target_volume;
                self.audio.set_volume(r.target_volume);
            }
        }
        if snooze {
            let mins = prev
                .as_ref()
                .map(|r| r.snooze_minutes)
                .unwrap_or_else(|| self.alarm_config().snooze_minutes)
                .max(1);
            self.alarm_snooze_until_ms
                .store(now_ms() + mins as u64 * 60_000, Ordering::Relaxed);
        } else {
            self.alarm_snooze_until_ms.store(0, Ordering::Relaxed);
        }
        self.persist_session();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn trigger_alarm_playback(self: &Arc<Self>, cfg: &AlarmConfig) {
        let mut tracks: Vec<Track> = {
            let d = self.store.data.read().unwrap();
            let resolve = |id: &String| -> Option<Track> {
                d.track_store
                    .get(id)
                    .or_else(|| d.tracks.iter().find(|t| t.id == *id))
                    .cloned()
            };
            let mut picked = if cfg.source_type == "playlist" {
                if let Some(ref pid) = cfg.source_id {
                    if let Some(pl) = d.playlists.iter().find(|p| p.id == *pid) {
                        pl.track_ids.iter().filter_map(resolve).collect()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                }
            } else {
                d.favorites.iter().filter_map(resolve).collect()
            };
            if picked.is_empty() {
                picked = d.favorites.iter().filter_map(resolve).collect();
            }
            if picked.is_empty() {
                picked = d.recently_played.clone();
            }
            if picked.is_empty() {
                picked = d.tracks.clone();
            }
            picked
        };

        // Fisher-Yates shuffle matching AlarmHost.tsx (capped to 60 tracks)
        if tracks.len() > 1 {
            let mut seed = now_ms() ^ 0x9E37_79B9_7F4A_7C15;
            for i in (1..tracks.len()).rev() {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let j = ((seed >> 32) as usize) % (i + 1);
                tracks.swap(i, j);
            }
            tracks.truncate(60);
        }

        let target_vol = {
            let v = self.state.lock().unwrap().volume;
            if v > 0.08 { v.clamp(0.08, 1.0) } else { 0.65 }
        };
        let label = if cfg.source_type == "liked" {
            "Liked songs".to_string()
        } else {
            cfg.source_title
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Playlist".to_string())
        };
        let (_, h, m, _) = local_clock_now();
        *self.alarm_ringing.lock().unwrap() = Some(AlarmRingingState {
            label,
            hour: h,
            minute: m,
            snooze_minutes: cfg.snooze_minutes.max(1),
            started_ms: now_ms(),
            ramp_seconds: cfg.ramp_seconds.max(5),
            target_volume: target_vol,
        });
        self.alarm_snooze_until_ms.store(0, Ordering::Relaxed);
        self.audio.set_volume(0.03);

        if !tracks.is_empty() {
            self.play_queue(tracks, 0);
        }
        self.repaint();
    }

    pub fn run_smart_downloads(self: &Arc<Self>) {
        if self.offline_only() {
            return;
        }
        let ctrl = self.clone();
        self.runtime.spawn(async move {
            if ctrl.offline_only() {
                return;
            }
            let (enabled, keep_liked, top_n, smart_limit_mb, auto_limit_mb, auto_pls, queue_candidates) = {
                let d = ctrl.store.data.read().unwrap();
                let s = &d.settings;
                if !s.smart_downloads && s.auto_download_playlists.is_empty() {
                    return;
                }
                let mut candidates: Vec<Track> = Vec::new();
                let mut seen = std::collections::HashSet::new();
                let resolve = |id: &str| -> Option<Track> {
                    d.track_store
                        .get(id)
                        .or_else(|| d.tracks.iter().find(|t| t.id == id))
                        .cloned()
                };
                for pid in &s.auto_download_playlists {
                    if let Some(pl) = d.playlists.iter().find(|p| &p.id == pid) {
                        for tid in &pl.track_ids {
                            if seen.insert(tid.clone()) {
                                if let Some(t) = resolve(tid) {
                                    candidates.push(t);
                                }
                            }
                        }
                    }
                }
                if s.smart_downloads && s.smart_keep_liked {
                    for fid in &d.favorites {
                        if seen.insert(fid.clone()) {
                            if let Some(t) = resolve(fid) {
                                candidates.push(t);
                            }
                        }
                    }
                }
                if s.smart_downloads && s.smart_top_played > 0 {
                    let mut counts: Vec<(&String, &u32)> =
                        d.play_counts.iter().filter(|(_, &c)| c >= 2).collect();
                    counts.sort_by(|a, b| b.1.cmp(a.1));
                    for (tid, _) in counts.into_iter().take(s.smart_top_played as usize) {
                        if seen.insert(tid.clone()) {
                            if let Some(t) = resolve(tid) {
                                candidates.push(t);
                            }
                        }
                    }
                }
                (
                    s.smart_downloads,
                    s.smart_keep_liked,
                    s.smart_top_played,
                    s.smart_limit_mb,
                    s.auto_download_limit_mb,
                    s.auto_download_playlists.clone(),
                    candidates,
                )
            };
            let _ = (enabled, keep_liked, top_n, auto_pls);
            let max_mb = if auto_limit_mb > 0 {
                if smart_limit_mb > 0 { smart_limit_mb.min(auto_limit_mb) } else { auto_limit_mb }
            } else {
                smart_limit_mb
            };
            let max_bytes = max_mb.saturating_mul(1024 * 1024);
            let mut marked_any = false;
            for t in queue_candidates {
                if ctrl.offline_only() {
                    break;
                }
                if t.is_local.unwrap_or(false) {
                    continue;
                }
                if max_bytes > 0 && ctrl.store.offline_usage_bytes() >= max_bytes {
                    break;
                }
                // Separate statement so the read guard is gone before the next lock.
                let listed = ctrl.store.data.read().unwrap().downloads.contains(&t.id);
                if listed || ctrl.is_song_available_offline(&t) {
                    continue;
                }
                let tid = t.id.clone();
                if ctrl.downloads.download_track(t, |_| {}).await.is_ok() {
                    let is_now_downloaded =
                        ctrl.store.data.read().unwrap().downloads.contains(&tid);
                    if is_now_downloaded {
                        let mut d = ctrl.store.data.write().unwrap();
                        mark_smart_download_in_extra(&mut d.settings.extra, &tid);
                        marked_any = true;
                    }
                }
            }
            if marked_any {
                ctrl.store.save_now();
            }
            ctrl.repaint();
        });
    }

    pub fn is_smart_download(&self, song_id: &str) -> bool {
        let d = self.store.data.read().unwrap();
        let is_present =
            d.downloads.iter().any(|id| id == song_id) || d.offline_files.contains_key(song_id);
        is_present
            && smart_download_ids_from_extra(&d.settings.extra)
                .iter()
                .any(|id| id == song_id)
    }

    pub fn smart_download_count(&self) -> usize {
        let d = self.store.data.read().unwrap();
        let ids = smart_download_ids_from_extra(&d.settings.extra);
        ids.iter()
            .filter(|id| {
                d.downloads.iter().any(|x| x == *id) || d.offline_files.contains_key(*id)
            })
            .count()
    }

    pub fn clear_smart_downloads(&self) -> usize {
        let to_remove = {
            let mut d = self.store.data.write().unwrap();
            let downloads = d.downloads.clone();
            let offline_files = d.offline_files.clone();
            take_clearable_smart_downloads(&mut d.settings.extra, &downloads, &offline_files)
        };
        let removed = to_remove.len();
        for id in &to_remove {
            self.downloads.remove_download(id);
        }
        self.store.save_now();
        self.repaint();
        removed
    }

    pub fn set_playlist_cover(&self, pid: &str, src_path_or_url: Option<String>) -> Option<String> {
        let final_cover = match src_path_or_url {
            None => None,
            Some(ref s) if s.starts_with("http://") || s.starts_with("https://") => Some(s.clone()),
            Some(ref path_str) => {
                let src = std::path::Path::new(path_str);
                if !src.exists() {
                    return None;
                }
                let covers_dir = self.store.data_dir.join("covers");
                let _ = std::fs::create_dir_all(&covers_dir);
                let ext = src
                    .extension()
                    .and_then(|e| e.to_str())
                    .filter(|e| !e.is_empty())
                    .unwrap_or("png");
                let dest = covers_dir.join(format!("pl_{pid}.{ext}"));
                let _ = std::fs::copy(src, &dest);
                Some(dest.to_string_lossy().into_owned())
            }
        };
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(pl) = d.playlists.iter_mut().find(|p| p.id == pid) {
                pl.cover_url = final_cover.clone();
            }
        }
        self.store.save_now();
        self.repaint();
        final_cover
    }

    pub fn set_playlist_description(&self, pid: &str, desc: Option<String>) {
        let clean = desc
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(pl) = d.playlists.iter_mut().find(|p| p.id == pid) {
                pl.description = clean;
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn duplicate_playlist(&self, pid: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(orig) = d.playlists.iter().find(|p| p.id == pid).cloned() {
                d.playlists.push(Playlist {
                    id: format!("pl-{}", now_ms()),
                    name: format!("{} (Copy)", orig.name),
                    description: orig.description,
                    track_ids: orig.track_ids,
                    created_at: now_ms(),
                    cover_url: orig.cover_url,
                });
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn clear_all_data(&self) {
        self.audio.pause();
        self.clear_preloaded_next_deck();
        let files_to_rm: Vec<String> = {
            let d = self.store.data.read().unwrap();
            d.offline_files.values().map(|r| r.path.clone()).collect()
        };
        for p in files_to_rm {
            let _ = std::fs::remove_file(p);
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.playlists.clear();
            d.favorites.clear();
            d.tracks.clear();
            d.track_store.clear();
            d.recently_played.clear();
            d.downloads.clear();
            d.offline_files.clear();
            d.play_counts.clear();
            d.hidden_artists.clear();
            d.health_events.clear();
            d.settings.extra.remove("listeningStats");
            d.settings.extra.remove("smartDownloadedIds");
            d.settings.extra.remove("playHistoryTimeline");
            d.settings.extra.remove("recentCollections");
        }
        {
            let mut st = self.state.lock().unwrap();
            st.queue.clear();
            st.queue_index = 0;
            st.current_track = None;
            st.is_playing = false;
            st.is_resolving = false;
            st.duration_override = None;
        }
        self.store.save_now();
        self.store.delete_backups();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn export_sync_code(&self) -> Result<String, String> {
        let d = self.store.data.read().unwrap();
        let sync = device_sync::build_sync_data(&d);
        device_sync::encode_sync_code(&sync)
    }

    pub fn export_sync_json(&self) -> Result<String, String> {
        let d = self.store.data.read().unwrap();
        let sync = device_sync::build_sync_data(&d);
        serde_json::to_string_pretty(&sync).map_err(|e| e.to_string())
    }

    pub fn import_sync_input(&self, raw: &str, apply: bool) -> Result<SyncSummary, String> {
        let parsed = device_sync::parse_sync_input(raw)?;
        let summary = if apply {
            let s = {
                let mut d = self.store.data.write().unwrap();
                device_sync::merge_sync_into_data(&mut d, &parsed)
            };
            self.store.save_now();
            self.repaint();
            s
        } else {
            let mut copy = self.store.data.read().unwrap().clone();
            device_sync::merge_sync_into_data(&mut copy, &parsed)
        };
        Ok(summary)
    }

    pub fn test_playback_health(self: &Arc<Self>, result: Arc<Mutex<Option<String>>>) {
        if self.offline_only() {
            *result.lock().unwrap() = Some(
                "Offline Mode is enabled — disable Offline Mode to test streaming.".into(),
            );
            self.repaint();
            return;
        }
        let p = self.clone();
        self.runtime.spawn(async move {
            let t0 = std::time::Instant::now();
            let res = p.youtube.resolve_stream("dQw4w9WgXcQ", false).await;
            let ms = t0.elapsed().as_millis() as u64;
            let msg = match res {
                Ok(r) => format!(
                    "Playback test passed in {ms} ms (source: {}, loudness: {}).",
                    r.source,
                    r.loudness_db
                        .map(|db| format!("{db:.1} dB"))
                        .unwrap_or_else(|| "n/a".into())
                ),
                Err(e) => format!("Playback test failed after {ms} ms: {e}"),
            };
            *result.lock().unwrap() = Some(msg);
            p.repaint();
        });
    }

    pub fn clear_health_log(&self) {
        self.store.data.write().unwrap().health_events.clear();
        self.store.save_now();
        self.repaint();
    }

    pub fn move_queue_track(&self, from: usize, to: usize) {
        {
            let mut st = self.state.lock().unwrap();
            let n = st.queue.len();
            if from < n && n > 1 {
                let target = to.min(n - 1);
                if from != target {
                    let item = st.queue.remove(from);
                    st.queue.insert(target, item);
                    let qi = st.queue_index;
                    st.queue_index = if qi == from {
                        target
                    } else if from < qi && target >= qi {
                        qi.saturating_sub(1)
                    } else if from > qi && target <= qi {
                        qi + 1
                    } else {
                        qi
                    };
                }
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    #[allow(dead_code)]
    pub fn reorder_queue_item(&self, from: usize, to: usize) {
        self.move_queue_track(from, to);
    }

    pub fn shuffle_queue(&self) {
        {
            let mut st = self.state.lock().unwrap();
            if st.queue.len() > 1 {
                let qi = st.queue_index;
                if let Some(cur) = st.queue.get(qi).cloned() {
                    st.queue.remove(qi);
                    st.queue.insert(0, cur);
                    st.queue_index = 0;
                }
                let start = if st.current_track.is_some() { 1 } else { 0 };
                let mut seed = now_ms() ^ ((st.queue.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                if seed == 0 {
                    seed = 0x1234_5678_9abc_def0;
                }
                for i in (start + 1..st.queue.len()).rev() {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let j = start + (seed as usize % (i - start + 1));
                    st.queue.swap(i, j);
                }
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    pub fn clear_queue(&self) {
        {
            let mut st = self.state.lock().unwrap();
            if st.is_playing {
                if let Some(cur) = st.current_track.clone() {
                    st.queue = vec![cur];
                    st.queue_index = 0;
                } else {
                    st.queue.clear();
                    st.queue_index = 0;
                }
            } else {
                st.queue.clear();
                st.queue_index = 0;
                st.current_track = None;
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn save_queue_as_playlist(&self, name: &str) {
        let tracks = self.state.lock().unwrap().queue.clone();
        if !tracks.is_empty() {
            let clean = if name.trim().is_empty() {
                "Queue Mix".to_string()
            } else {
                name.trim().to_string()
            };
            self.save_mix_as_playlist(&clean, "Saved from Up Next queue", tracks);
        }
    }

    pub fn clear_recently_played(&self) {
        self.store.data.write().unwrap().recently_played.clear();
        self.store.save_now();
        self.repaint();
    }

    pub fn export_playlist_csv(&self, pid: &str) -> String {
        fn csv_esc(s: &str) -> String {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        }
        let d = self.store.data.read().unwrap();
        let mut out = String::from("Title,Artist,Album,DurationSeconds,YouTubeID,URL\n");
        if let Some(pl) = d.playlists.iter().find(|p| p.id == pid) {
            for tid in &pl.track_ids {
                if let Some(t) = d.track_store.get(tid) {
                    let yt = t.youtube_id.as_deref().unwrap_or("");
                    out.push_str(&format!(
                        "{},{},{},{:.0},{},{}\n",
                        csv_esc(&t.title),
                        csv_esc(&t.artist),
                        csv_esc(&t.album),
                        t.duration,
                        csv_esc(yt),
                        csv_esc(&t.url)
                    ));
                }
            }
        }
        out
    }

    pub fn export_playlist_m3u(&self, pid: &str) -> String {
        let d = self.store.data.read().unwrap();
        let tracks: Vec<Track> = d
            .playlists
            .iter()
            .find(|p| p.id == pid)
            .map(|pl| {
                pl.track_ids
                    .iter()
                    .filter_map(|tid| d.track_store.get(tid).cloned())
                    .collect()
            })
            .unwrap_or_default();
        let dl_files: HashMap<String, String> = d
            .offline_files
            .iter()
            .map(|(k, rec)| (k.clone(), rec.path.clone()))
            .collect();
        drop(d);
        format_tracks_as_m3u(&tracks, &dl_files)
    }

    pub fn search_history(&self) -> Vec<String> {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("searchHistory")
            .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn push_search_history(&self, query: &str) {
        let clean = query.trim();
        if clean.len() < 2 {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            let mut hist = d
                .settings
                .extra
                .get("searchHistory")
                .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                .unwrap_or_default();
            hist.retain(|x| !x.eq_ignore_ascii_case(clean));
            hist.insert(0, clean.to_string());
            hist.truncate(12);
            if let Ok(val) = serde_json::to_value(hist) {
                d.settings.extra.insert("searchHistory".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn clear_search_history(&self) {
        self.store
            .data
            .write()
            .unwrap()
            .settings
            .extra
            .remove("searchHistory");
        self.store.save_now();
    }

    pub fn welcome_needed(&self) -> bool {
        let d = self.store.data.read().unwrap();
        let done = d
            .settings
            .extra
            .get("welcomeDone")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        !done && d.tracks.is_empty() && d.playlists.is_empty() && d.recently_played.is_empty()
    }

    pub fn mark_welcome_done(&self) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("welcomeDone".into(), serde_json::Value::Bool(true));
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn output_device_info(&self) -> (String, Vec<String>) {
        let info = self.audio.output_device_info();
        if !info.0.is_empty() {
            *self.last_audio_device.lock().unwrap() = info.0.clone();
        }
        info
    }

    pub fn custom_eq_presets(&self) -> Vec<CustomEqPreset> {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("eqCustomPresets")
            .and_then(|v| serde_json::from_value::<Vec<CustomEqPreset>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn save_custom_eq_preset(&self, name: &str, eq: &EqualizerSettings) {
        let clean = name.trim();
        if clean.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            let mut list = d
                .settings
                .extra
                .get("eqCustomPresets")
                .and_then(|v| serde_json::from_value::<Vec<CustomEqPreset>>(v.clone()).ok())
                .unwrap_or_default();
            list.retain(|p| !p.name.eq_ignore_ascii_case(clean));
            list.push(CustomEqPreset {
                name: clean.to_string(),
                bands: eq.bands.clone(),
                bass_boost: eq.bass_boost,
                surround: eq.surround,
            });
            if let Ok(val) = serde_json::to_value(list) {
                d.settings.extra.insert("eqCustomPresets".into(), val);
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn delete_custom_eq_preset(&self, name: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            let mut list = d
                .settings
                .extra
                .get("eqCustomPresets")
                .and_then(|v| serde_json::from_value::<Vec<CustomEqPreset>>(v.clone()).ok())
                .unwrap_or_default();
            list.retain(|p| !p.name.eq_ignore_ascii_case(name));
            if let Ok(val) = serde_json::to_value(list) {
                d.settings.extra.insert("eqCustomPresets".into(), val);
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn export_custom_eq_presets_json(&self) -> Result<String, String> {
        let presets = self.custom_eq_presets();
        serde_json::to_string_pretty(&presets)
            .map_err(|e| format!("Failed to serialize EQ presets: {e}"))
    }

    pub fn import_custom_eq_presets_json(&self, json: &str) -> Result<usize, String> {
        let incoming = parse_and_validate_eq_presets_json(json)?;
        let count = {
            let mut d = self.store.data.write().unwrap();
            let mut existing = d
                .settings
                .extra
                .get("eqCustomPresets")
                .and_then(|v| serde_json::from_value::<Vec<CustomEqPreset>>(v.clone()).ok())
                .unwrap_or_default();
            let merged = merge_custom_eq_presets(&mut existing, incoming);
            if let Ok(val) = serde_json::to_value(&existing) {
                d.settings.extra.insert("eqCustomPresets".into(), val);
            }
            merged
        };
        self.store.save_now();
        self.repaint();
        Ok(count)
    }

    pub fn eq_remember_per_device(&self) -> bool {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("eqRememberPerDevice")
            .and_then(|v| v.as_bool())
            .or_else(|| {
                d.settings
                    .extra
                    .get("perDeviceProfilesEnabled")
                    .and_then(|v| v.as_bool())
            })
            .unwrap_or(false)
    }

    #[allow(dead_code)]
    pub fn set_eq_remember_per_device(&self, enabled: bool) {
        self.set_per_device_profiles_enabled(enabled);
    }

    pub fn per_device_profiles_enabled(&self) -> bool {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("perDeviceProfilesEnabled")
            .and_then(|v| v.as_bool())
            .or_else(|| {
                d.settings
                    .extra
                    .get("eqRememberPerDevice")
                    .and_then(|v| v.as_bool())
            })
            .unwrap_or(false)
    }

    pub fn set_per_device_profiles_enabled(&self, enabled: bool) {
        let cur_vol = self.state.lock().unwrap().volume;
        let dev = self.audio.output_device_info().0;
        if !dev.is_empty() {
            *self.last_audio_device.lock().unwrap() = dev.clone();
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.extra.insert(
                "perDeviceProfilesEnabled".into(),
                serde_json::Value::Bool(enabled),
            );
            d.settings.extra.insert(
                "eqRememberPerDevice".into(),
                serde_json::Value::Bool(enabled),
            );
            if enabled && !dev.is_empty() {
                let prof = build_device_profile_from_settings(&d.settings, cur_vol);
                save_device_profile_in_extra(&mut d.settings.extra, &dev, &prof);
                if let Ok(val) = serde_json::to_value(&d.settings.equalizer) {
                    let map = d
                        .settings
                        .extra
                        .entry("eqPerDevice".into())
                        .or_insert_with(|| serde_json::json!({}));
                    if let Some(obj) = map.as_object_mut() {
                        obj.insert(dev, val);
                    }
                }
            }
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn save_current_device_profile(&self) {
        let dev = {
            let g = self.last_audio_device.lock().unwrap();
            if g.is_empty() {
                None
            } else {
                Some(g.clone())
            }
        }
        .unwrap_or_else(|| self.audio.output_device_info().0);
        if dev.trim().is_empty() {
            return;
        }
        self.save_device_profile_for(&dev);
        self.store.save_now();
        self.repaint();
    }

    #[allow(dead_code)]
    pub fn device_audio_profile(&self, device_name: &str) -> Option<DeviceAudioProfile> {
        let d = self.store.data.read().unwrap();
        load_device_profile_from_extra(&d.settings.extra, device_name)
    }

    #[allow(dead_code)]
    pub fn set_audio_device(&self, device_name: &str) {
        let clean = device_name.trim();
        if clean.is_empty() {
            return;
        }
        let prev_dev = {
            let mut g = self.last_audio_device.lock().unwrap();
            let prev = g.clone();
            *g = clean.to_string();
            prev
        };
        let profiles_on = self.per_device_profiles_enabled();
        if profiles_on && !prev_dev.is_empty() && prev_dev != clean {
            self.save_device_profile_for(&prev_dev);
        }
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.extra.insert(
                "selectedAudioDevice".into(),
                serde_json::Value::String(clean.to_string()),
            );
        }
        if profiles_on {
            self.apply_saved_device_profile(clean);
        }
        self.store.save_now();
        self.repaint();
    }

    fn save_device_profile_for(&self, dev: &str) {
        if dev.trim().is_empty() {
            return;
        }
        let cur_vol = self.state.lock().unwrap().volume;
        let mut d = self.store.data.write().unwrap();
        let prof = build_device_profile_from_settings(&d.settings, cur_vol);
        save_device_profile_in_extra(&mut d.settings.extra, dev, &prof);
        if let Ok(val) = serde_json::to_value(&d.settings.equalizer) {
            let map = d
                .settings
                .extra
                .entry("eqPerDevice".into())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = map.as_object_mut() {
                obj.insert(dev.to_string(), val);
            }
        }
    }

    fn apply_saved_device_profile(&self, dev: &str) {
        let restored = {
            let mut d = self.store.data.write().unwrap();
            if let Some(prof) = load_device_profile_from_extra(&d.settings.extra, dev) {
                apply_device_profile_to_settings(&mut d.settings, &prof);
                Some((
                    Some(prof.volume.clamp(0.0, 1.0)),
                    d.settings.equalizer.clone(),
                    Some((prof.balance.clamp(-1.0, 1.0), prof.mono, prof.preserve_pitch)),
                ))
            } else {
                let eq = d
                    .settings
                    .extra
                    .get("eqPerDevice")
                    .and_then(|m| m.get(dev))
                    .and_then(|v| serde_json::from_value::<EqualizerSettings>(v.clone()).ok());
                if let Some(ref e) = eq {
                    d.settings.equalizer = e.clone();
                }
                eq.map(|e| (None, e, None))
            }
        };
        if let Some((vol_opt, eq, audio_extra)) = restored {
            if let Some(v) = vol_opt {
                self.state.lock().unwrap().volume = v;
                self.audio.set_volume(v);
            }
            self.audio.set_eq(eq);
            if let Some((balance, mono, preserve_pitch)) = audio_extra {
                self.audio.set_balance(balance);
                self.audio.set_mono(mono);
                self.audio.set_preserve_pitch(preserve_pitch);
            }
            self.store.save_now();
            self.repaint();
        }
    }

    pub fn active_cast_device(&self) -> Option<CastDevice> {
        self.active_cast.lock().unwrap().clone()
    }

    pub fn discover_cast_devices(
        self: &Arc<Self>,
        out: Arc<Mutex<Option<Result<Vec<CastDevice>, String>>>>,
    ) {
        let p = self.clone();
        self.runtime.spawn(async move {
            let devs = cast::discover_devices(&p.http).await;
            *out.lock().unwrap() = Some(Ok(devs));
            p.repaint();
        });
    }

    pub fn cast_track_to_device(self: &Arc<Self>, dev: CastDevice, track: Track) {
        if self.offline_only() {
            *self.cast_status.lock().unwrap() = Some(
                "Offline Mode is enabled — disable Offline Mode to cast streaming tracks.".into(),
            );
            self.repaint();
            return;
        }
        *self.active_cast.lock().unwrap() = Some(dev.clone());
        *self.cast_status.lock().unwrap() = Some(format!("Connecting to {}...", dev.name));
        self.audio.pause();
        self.state.lock().unwrap().is_playing = false;
        self.repaint();

        let p = self.clone();
        self.runtime.spawn(async move {
            let url_res: Result<String, String> = if let Some(ref yt_id) = track.youtube_id {
                p.youtube.resolve_stream(yt_id, false).await.map(|r| r.url)
            } else if track.url.starts_with("http://") || track.url.starts_with("https://") {
                Ok(track.url.clone())
            } else {
                Err("Local files cannot stream directly over UPnP/DLNA — cast a streaming track.".into())
            };
            match url_res {
                Ok(stream_url) => {
                    match cast::cast_audio_url(&p.http, &dev, &stream_url, &track.title, &track.artist).await {
                        Ok(()) => {
                            *p.cast_status.lock().unwrap() =
                                Some(format!("Playing '{}' on {}", track.title, dev.name));
                        }
                        Err(e) => {
                            *p.active_cast.lock().unwrap() = None;
                            *p.cast_status.lock().unwrap() = Some(e);
                        }
                    }
                }
                Err(e) => {
                    *p.active_cast.lock().unwrap() = None;
                    *p.cast_status.lock().unwrap() = Some(e);
                }
            }
            p.repaint();
        });
    }

    pub fn stop_casting(self: &Arc<Self>) {
        let dev = self.active_cast.lock().unwrap().take();
        *self.cast_status.lock().unwrap() = None;
        self.repaint();
        if let Some(dev) = dev {
            let p = self.clone();
            self.runtime.spawn(async move {
                let _ = cast::stop_casting(&p.http, &dev).await;
                p.repaint();
            });
        }
    }

    pub fn stop_playback(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.clear_preloaded_next_deck();
        *self.current_stream_source.lock().unwrap() = None;
        self.audio.pause();
        self.audio.set_fade_multiplier(1.0);
        {
            let mut st = self.state.lock().unwrap();
            st.current_track = None;
            st.is_playing = false;
            st.is_resolving = false;
            st.duration_override = None;
        }
        self.persist_session();
        self.sync_win_integration();
        self.repaint();
    }

    pub fn set_track_cover(&self, track_id: &str, new_cover: Option<String>) -> Option<String> {
        let applied: Option<String>;
        {
            let mut d = self.store.data.write().unwrap();
            let current_cover = d
                .track_store
                .get(track_id)
                .and_then(|t| t.cover_url.clone())
                .or_else(|| d.tracks.iter().find(|t| t.id == track_id).and_then(|t| t.cover_url.clone()));

            if let Some(ref custom) = new_cover {
                let has_orig = d
                    .settings
                    .extra
                    .get("origTrackCovers")
                    .and_then(|v| v.get(track_id))
                    .is_some();
                if !has_orig {
                    let orig_map = d
                        .settings
                        .extra
                        .entry("origTrackCovers".into())
                        .or_insert_with(|| serde_json::json!({}));
                    if let Some(obj) = orig_map.as_object_mut() {
                        obj.insert(
                            track_id.to_string(),
                            current_cover
                                .clone()
                                .map(serde_json::Value::String)
                                .unwrap_or(serde_json::Value::Null),
                        );
                    }
                }
                let custom_map = d
                    .settings
                    .extra
                    .entry("customTrackCovers".into())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(obj) = custom_map.as_object_mut() {
                    obj.insert(track_id.to_string(), serde_json::Value::String(custom.clone()));
                }
                applied = Some(custom.clone());
            } else {
                if let Some(obj) = d.settings.extra.get_mut("customTrackCovers").and_then(|v| v.as_object_mut()) {
                    obj.remove(track_id);
                }
                let orig = d
                    .settings
                    .extra
                    .get_mut("origTrackCovers")
                    .and_then(|v| v.as_object_mut())
                    .and_then(|obj| obj.remove(track_id))
                    .and_then(|v| v.as_str().map(|s| s.to_string()));
                applied = orig;
            }

            if let Some(t) = d.track_store.get_mut(track_id) {
                t.cover_url = applied.clone();
            }
            for t in &mut d.tracks {
                if t.id == track_id {
                    t.cover_url = applied.clone();
                }
            }
            for t in &mut d.recently_played {
                if t.id == track_id {
                    t.cover_url = applied.clone();
                }
            }
        }
        let mut hit_current = false;
        {
            let mut st = self.state.lock().unwrap();
            if let Some(ref mut ct) = st.current_track {
                if ct.id == track_id {
                    ct.cover_url = applied.clone();
                    hit_current = true;
                }
            }
            for t in &mut st.queue {
                if t.id == track_id {
                    t.cover_url = applied.clone();
                }
            }
        }
        self.store.save_now();
        if hit_current {
            self.sync_win_integration();
        }
        self.repaint();
        applied
    }

    pub fn update_track_metadata(
        &self,
        track_id: &str,
        title: &str,
        artist: &str,
        album: &str,
        genre: Option<String>,
    ) -> bool {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return false;
        }
        let clean_artist = {
            let a = artist.trim();
            if a.is_empty() { "Unknown Artist" } else { a }
        };
        let clean_album = album.trim();
        let clean_genre = genre
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty());

        let apply = |t: &mut Track| {
            t.title = clean_title.to_string();
            t.artist = clean_artist.to_string();
            t.album = clean_album.to_string();
            t.genre = clean_genre.clone();
        };

        let mut updated = false;
        {
            let mut d = self.store.data.write().unwrap();
            if let Some(t) = d.track_store.get_mut(track_id) {
                apply(t);
                updated = true;
            }
            for t in &mut d.tracks {
                if t.id == track_id {
                    apply(t);
                    updated = true;
                }
            }
            for t in &mut d.recently_played {
                if t.id == track_id {
                    apply(t);
                    updated = true;
                }
            }
        }
        let mut hit_current = false;
        {
            let mut st = self.state.lock().unwrap();
            if let Some(ref mut ct) = st.current_track {
                if ct.id == track_id {
                    apply(ct);
                    updated = true;
                    hit_current = true;
                }
            }
            for t in &mut st.queue {
                if t.id == track_id {
                    apply(t);
                    updated = true;
                }
            }
        }
        if updated {
            self.store.save_async(&self.runtime);
            if hit_current {
                self.sync_win_integration();
            }
            self.repaint();
        }
        updated
    }

    pub fn has_custom_track_cover(&self, track_id: &str) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("customTrackCovers")
            .and_then(|v| v.get(track_id))
            .is_some()
    }

    pub fn remove_track_from_library(&self, track_id: &str) {
        self.downloads.remove_download(track_id);
        {
            let mut d = self.store.data.write().unwrap();
            d.tracks.retain(|t| t.id != track_id);
            d.favorites.retain(|id| id != track_id);
            for pl in &mut d.playlists {
                pl.track_ids.retain(|id| id != track_id);
            }
            unmark_smart_download_in_extra(&mut d.settings.extra, track_id);
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn lyric_offset(&self, track_id: &str) -> f32 {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("lyricOffsets")
            .and_then(|v| v.get(track_id))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32
    }

    pub fn set_lyric_offset(&self, track_id: &str, offset: f32) {
        {
            let mut d = self.store.data.write().unwrap();
            let map = d
                .settings
                .extra
                .entry("lyricOffsets".into())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = map.as_object_mut() {
                if offset.abs() < 0.01 {
                    obj.remove(track_id);
                } else {
                    obj.insert(track_id.to_string(), serde_json::json!(offset));
                }
            }
        }
        self.store.save_now();
    }

    pub fn youtube_data_api_key(&self) -> String {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("youtubeDataApiKey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }

    pub fn set_youtube_data_api_key(&self, key: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            let clean = key.trim();
            if clean.is_empty() {
                d.settings.extra.remove("youtubeDataApiKey");
            } else {
                d.settings
                    .extra
                    .insert("youtubeDataApiKey".into(), serde_json::Value::String(clean.to_string()));
            }
        }
        self.store.save_now();
    }

    pub fn reset_settings_to_defaults(&self) {
        let (eq, speed) = {
            let mut d = self.store.data.write().unwrap();
            let mut keep_extra = HashMap::new();
            for key in [
                "welcomeDone",
                "listeningStats",
                "lyricOffsets",
                "customTrackCovers",
                "origTrackCovers",
                "searchHistory",
                "alarm",
                "eqCustomPresets",
                "eqPerDevice",
                "deviceAudioProfiles",
                "smartDownloadedIds",
                "playHistoryTimeline",
                "recentCollections",
            ] {
                if let Some(v) = d.settings.extra.remove(key) {
                    keep_extra.insert(key.to_string(), v);
                }
            }
            let mut fresh = SettingsState::default();
            fresh.extra = keep_extra;
            d.settings = fresh;
            (d.settings.equalizer.clone(), d.settings.playback_speed)
        };
        self.audio.set_eq(eq);
        self.audio.set_speed(speed);
        self.audio.set_preserve_pitch(true);
        self.audio.set_balance(0.0);
        self.audio.set_mono(false);
        self.audio.set_crossfade_secs(0.0);
        self.audio.set_gapless(true);
        self.clear_preloaded_next_deck();
        crate::win_integration::set_close_to_tray(false);
        crate::win_integration::set_discord_rpc_enabled(false);
        crate::win_integration::set_smtc_enabled(true);
        self.store.save_now();
        self.repaint();
    }

    #[allow(dead_code)]
    pub fn local_hour(&self) -> u8 {
        local_clock_now().1
    }

    pub fn pc_layout(&self) -> PcLayoutPrefs {
        let d = self.store.data.read().unwrap();
        let mut p = d
            .settings
            .extra
            .get("pcLayout")
            .and_then(|v| serde_json::from_value::<PcLayoutPrefs>(v.clone()).ok())
            .unwrap_or_default();
        p.sidebar_width = p.sidebar_width.clamp(180.0, 380.0);
        p.player_width = p.player_width.clamp(260.0, 560.0);
        p
    }

    pub fn save_pc_layout(&self, layout: PcLayoutPrefs) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Ok(val) = serde_json::to_value(layout) {
                d.settings.extra.insert("pcLayout".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn lyrics_fs_layout(&self) -> LyricsFsLayout {
        let d = self.store.data.read().unwrap();
        let mut l = d
            .settings
            .extra
            .get("lyricsFsLayout")
            .and_then(|v| serde_json::from_value::<LyricsFsLayout>(v.clone()).ok())
            .unwrap_or_default();
        l.cover_scale = l.cover_scale.clamp(0.5, 1.5);
        l.lyrics_scale = l.lyrics_scale.clamp(0.6, 1.7);
        l
    }

    pub fn save_lyrics_fs_layout(&self, layout: LyricsFsLayout) {
        {
            let mut d = self.store.data.write().unwrap();
            if let Ok(val) = serde_json::to_value(layout) {
                d.settings.extra.insert("lyricsFsLayout".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn remove_search_history(&self, query: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            let mut hist = d
                .settings
                .extra
                .get("searchHistory")
                .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                .unwrap_or_default();
            hist.retain(|x| !x.eq_ignore_ascii_case(query));
            if let Ok(val) = serde_json::to_value(hist) {
                d.settings.extra.insert("searchHistory".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn recent_search_items(&self) -> Vec<RecentSearchItem> {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("recentSearchItems")
            .and_then(|v| serde_json::from_value::<Vec<RecentSearchItem>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn push_recent_search_item(&self, item: RecentSearchItem) {
        let k = item.key();
        {
            let mut d = self.store.data.write().unwrap();
            let mut list = d
                .settings
                .extra
                .get("recentSearchItems")
                .and_then(|v| serde_json::from_value::<Vec<RecentSearchItem>>(v.clone()).ok())
                .unwrap_or_default();
            list.retain(|x| x.key() != k);
            list.insert(0, item);
            list.truncate(12);
            if let Ok(val) = serde_json::to_value(list) {
                d.settings.extra.insert("recentSearchItems".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn remove_recent_search_item(&self, key: &str) {
        {
            let mut d = self.store.data.write().unwrap();
            let mut list = d
                .settings
                .extra
                .get("recentSearchItems")
                .and_then(|v| serde_json::from_value::<Vec<RecentSearchItem>>(v.clone()).ok())
                .unwrap_or_default();
            list.retain(|x| x.key() != key);
            if let Ok(val) = serde_json::to_value(list) {
                d.settings.extra.insert("recentSearchItems".into(), val);
            }
        }
        self.store.save_now();
    }

    pub fn clear_recent_search_items(&self) {
        self.store
            .data
            .write()
            .unwrap()
            .settings
            .extra
            .remove("recentSearchItems");
        self.store.save_now();
    }

    pub fn cached_home_picks(&self) -> Vec<Track> {
        let today = day_key_from_unix(now_ms() / 1000);
        let d = self.store.data.read().unwrap();
        let Some(val) = d.settings.extra.get("homeCache") else {
            return Vec::new();
        };
        if val.get("day").and_then(|v| v.as_str()) != Some(today.as_str()) {
            return Vec::new();
        }
        val.get("picks")
            .and_then(|v| serde_json::from_value::<Vec<Track>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn save_cached_home_picks(&self, picks: &[Track]) {
        if picks.is_empty() {
            return;
        }
        let today = day_key_from_unix(now_ms() / 1000);
        {
            let mut d = self.store.data.write().unwrap();
            let val = serde_json::json!({ "day": today, "picks": picks });
            d.settings.extra.insert("homeCache".into(), val);
        }
        self.store.save_async(&self.runtime);
    }

    pub fn cached_home_feed(&self) -> Vec<crate::yt_native::HomeShelfRow> {
        let today = day_key_from_unix(now_ms() / 1000);
        let d = self.store.data.read().unwrap();
        let Some(val) = d.settings.extra.get("homeFeedCache") else {
            return Vec::new();
        };
        if val.get("day").and_then(|v| v.as_str()) != Some(today.as_str()) {
            return Vec::new();
        }
        val.get("rows")
            .and_then(|v| serde_json::from_value::<Vec<crate::yt_native::HomeShelfRow>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn save_cached_home_feed(&self, rows: &[crate::yt_native::HomeShelfRow]) {
        if rows.is_empty() {
            return;
        }
        let today = day_key_from_unix(now_ms() / 1000);
        let slice: Vec<&crate::yt_native::HomeShelfRow> = rows.iter().take(6).collect();
        {
            let mut d = self.store.data.write().unwrap();
            let val = serde_json::json!({ "day": today, "rows": slice });
            d.settings.extra.insert("homeFeedCache".into(), val);
        }
        self.store.save_async(&self.runtime);
    }

    pub fn cached_mix_extras(&self) -> HashMap<String, Vec<Track>> {
        let today = day_key_from_unix(now_ms() / 1000);
        let d = self.store.data.read().unwrap();
        let Some(val) = d.settings.extra.get("mixExtras") else {
            return HashMap::new();
        };
        if val.get("day").and_then(|v| v.as_str()) != Some(today.as_str()) {
            return HashMap::new();
        }
        val.get("byArtist")
            .and_then(|v| serde_json::from_value::<HashMap<String, Vec<Track>>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn save_cached_mix_extras(&self, by_artist: &HashMap<String, Vec<Track>>) {
        if by_artist.is_empty() {
            return;
        }
        let today = day_key_from_unix(now_ms() / 1000);
        {
            let mut d = self.store.data.write().unwrap();
            let val = serde_json::json!({ "day": today, "byArtist": by_artist });
            d.settings.extra.insert("mixExtras".into(), val);
        }
        self.store.save_now();
    }

    pub fn append_tracks_to_queue(&self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        {
            let mut d = self.store.data.write().unwrap();
            for t in &tracks {
                d.track_store.insert(t.id.clone(), t.clone());
            }
        }
        {
            let mut st = self.state.lock().unwrap();
            for t in tracks {
                st.queue.push(t);
            }
        }
        self.clear_preloaded_next_deck();
        self.persist_session();
        self.prefetch_next();
        self.repaint();
    }

    pub fn add_tracks_to_library(&self, tracks: Vec<Track>) -> usize {
        if tracks.is_empty() {
            return 0;
        }
        let mut added = 0;
        {
            let mut d = self.store.data.write().unwrap();
            for t in tracks {
                d.track_store.insert(t.id.clone(), t.clone());
                if !d.tracks.iter().any(|x| x.id == t.id) {
                    d.tracks.insert(0, t);
                    added += 1;
                }
            }
        }
        self.store.save_now();
        self.repaint();
        added
    }

    pub fn cancel_download(&self, track_id: &str) {
        self.downloads.cancel_download(track_id);
        self.repaint();
    }

    pub fn downloads_paused(&self) -> bool {
        self.downloads.is_paused()
    }

    pub fn set_downloads_paused(&self, paused: bool) {
        self.downloads.set_paused(paused);
        self.repaint();
    }

    pub fn failed_downloads(&self) -> Vec<(Track, String)> {
        self.downloads.failed_list()
    }

    pub fn remove_failed_download(&self, track_id: &str) {
        self.downloads.remove_failed(track_id);
        self.repaint();
    }

    pub fn clear_failed_downloads(&self) {
        self.downloads.clear_failed();
        self.repaint();
    }

    pub fn retry_all_failed_downloads(self: &Arc<Self>) {
        if self.offline_only() {
            self.set_transient_status(
                "Offline Mode is on — disable Offline Mode to retry downloads".into(),
            );
            return;
        }
        let failed = self.downloads.failed_list();
        self.downloads.clear_failed();
        for (t, _) in failed {
            self.download_track(t);
        }
    }

    // -----------------------------------------------------------------------
    // Offline-Only Mode
    // -----------------------------------------------------------------------

    pub fn manual_offline_only(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("offlineOnly")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn is_auto_offline(&self) -> bool {
        self.network_offline.load(Ordering::Relaxed)
    }

    pub fn offline_only(&self) -> bool {
        self.manual_offline_only() || self.is_auto_offline()
    }

    pub fn recheck_network_now(&self) {
        self.net_probe_notify.notify_one();
    }

    fn notify_network_ok(self: &Arc<Self>) {
        self.net_fail_streak.store(0, Ordering::Relaxed);
        if self.network_offline.swap(false, Ordering::Relaxed) {
            self.clone()
                .set_transient_status("Back online — streaming restored".into());
        }
    }

    fn notify_network_error(&self) {
        if !self.manual_offline_only() {
            self.net_fail_streak.fetch_add(1, Ordering::Relaxed);
            self.net_probe_notify.notify_one();
        }
    }

    pub fn set_offline_only(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("offlineOnly".into(), serde_json::Value::Bool(enabled));
        }
        self.store.save_now();
        if !enabled {
            self.recheck_network_now();
        }
        self.repaint();
    }

    pub fn is_song_available_offline(&self, song: &Track) -> bool {
        let d = self.store.data.read().unwrap();
        track_available_offline(song, &d.offline_files)
    }

    // -----------------------------------------------------------------------
    // Play-History Timeline & "Jump Back In" Recent Collections
    // -----------------------------------------------------------------------

    pub fn play_history(&self) -> Vec<PlayHistoryEntry> {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("playHistoryTimeline")
            .and_then(|v| serde_json::from_value::<Vec<PlayHistoryEntry>>(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn play_history_grouped(
        &self,
    ) -> (Vec<PlayHistoryEntry>, Vec<PlayHistoryEntry>, Vec<PlayHistoryEntry>) {
        let entries = self.play_history();
        group_play_history_by_local_day(&entries, now_ms() / 1000, local_utc_offset_secs())
    }

    #[allow(dead_code)]
    pub fn clear_play_history(&self) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings.extra.remove("playHistoryTimeline");
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn record_recent_collection(
        &self,
        id: &str,
        title: &str,
        subtitle: &str,
        kind: &str,
        thumbnail: Option<String>,
    ) {
        let clean_id = id.trim();
        let clean_title = title.trim();
        if clean_id.is_empty() || clean_title.is_empty() {
            return;
        }
        let entry = RecentCollectionEntry {
            id: clean_id.to_string(),
            title: clean_title.to_string(),
            subtitle: subtitle.trim().to_string(),
            kind: kind.trim().to_string(),
            thumbnail: thumbnail.filter(|s| !s.trim().is_empty()),
            opened_at_secs: now_ms() / 1000,
        };
        {
            let mut d = self.store.data.write().unwrap();
            let mut list: Vec<RecentCollectionEntry> = d
                .settings
                .extra
                .get("recentCollections")
                .and_then(|v| serde_json::from_value::<Vec<RecentCollectionEntry>>(v.clone()).ok())
                .unwrap_or_default();
            push_recent_collection_entry(&mut list, entry);
            if let Ok(val) = serde_json::to_value(&list) {
                d.settings.extra.insert("recentCollections".into(), val);
            }
        }
        self.store.save_async(&self.runtime);
        self.repaint();
    }

    pub fn recent_collections(&self) -> Vec<RecentCollectionEntry> {
        let d = self.store.data.read().unwrap();
        d.settings
            .extra
            .get("recentCollections")
            .and_then(|v| serde_json::from_value::<Vec<RecentCollectionEntry>>(v.clone()).ok())
            .unwrap_or_default()
    }

    // -----------------------------------------------------------------------
    // Audio Engine & Windows Integration Settings (persisted in settings.extra)
    // -----------------------------------------------------------------------

    pub fn preserve_pitch(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("preservePitch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    pub fn set_preserve_pitch(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("preservePitch".into(), serde_json::Value::Bool(enabled));
        }
        self.audio.set_preserve_pitch(enabled);
        if self.per_device_profiles_enabled() {
            self.save_current_device_profile();
        } else {
            self.store.save_now();
            self.repaint();
        }
    }

    pub fn stereo_balance(&self) -> f32 {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("stereoBalance")
            .and_then(|v| v.as_f64())
            .map(|v| (v as f32).clamp(-1.0, 1.0))
            .unwrap_or(0.0)
    }

    pub fn set_stereo_balance(&self, balance: f32) {
        let clamped = if balance.is_finite() {
            balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("stereoBalance".into(), serde_json::json!(clamped));
        }
        self.audio.set_balance(clamped);
        if self.per_device_profiles_enabled() {
            self.save_current_device_profile();
        } else {
            self.store.save_async(&self.runtime);
            self.repaint();
        }
    }

    pub fn mono_audio(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("monoAudio")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn set_mono_audio(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("monoAudio".into(), serde_json::Value::Bool(enabled));
        }
        self.audio.set_mono(enabled);
        if self.per_device_profiles_enabled() {
            self.save_current_device_profile();
        } else {
            self.store.save_now();
            self.repaint();
        }
    }

    pub fn gapless_playback(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("gaplessPlayback")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    #[allow(dead_code)]
    pub fn set_gapless_playback(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("gaplessPlayback".into(), serde_json::Value::Bool(enabled));
        }
        self.audio.set_gapless(enabled);
        if !enabled
            && self
                .store
                .data
                .read()
                .unwrap()
                .settings
                .crossfade_seconds
                .unwrap_or(0.0)
                < 0.05
        {
            self.clear_preloaded_next_deck();
        }
        self.store.save_now();
        self.repaint();
    }

    pub fn close_to_tray(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("closeToTray")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn set_close_to_tray(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("closeToTray".into(), serde_json::Value::Bool(enabled));
        }
        crate::win_integration::set_close_to_tray(enabled);
        self.store.save_now();
        self.repaint();
    }

    pub fn discord_rpc_enabled(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("discordRpcEnabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub fn set_discord_rpc_enabled(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("discordRpcEnabled".into(), serde_json::Value::Bool(enabled));
        }
        crate::win_integration::set_discord_rpc_enabled(enabled);
        self.store.save_now();
        self.repaint();
    }

    pub fn smtc_enabled(&self) -> bool {
        self.store
            .data
            .read()
            .unwrap()
            .settings
            .extra
            .get("smtcEnabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    pub fn set_smtc_enabled(&self, enabled: bool) {
        {
            let mut d = self.store.data.write().unwrap();
            d.settings
                .extra
                .insert("smtcEnabled".into(), serde_json::Value::Bool(enabled));
        }
        crate::win_integration::set_smtc_enabled(enabled);
        self.store.save_now();
        self.repaint();
    }
}

pub fn dedupe_playlist_track_ids(
    track_ids: &[String],
    track_store: &HashMap<String, Track>,
) -> (Vec<String>, usize) {
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_yt = std::collections::HashSet::new();
    let mut seen_sig = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(track_ids.len());
    let mut removed = 0usize;

    for tid in track_ids {
        if !seen_ids.insert(tid.clone()) {
            removed += 1;
            continue;
        }
        if let Some(t) = track_store.get(tid) {
            if let Some(ref yt) = t.youtube_id {
                if !yt.is_empty() && !seen_yt.insert(yt.clone()) {
                    removed += 1;
                    continue;
                }
            }
            let sig = format!(
                "{}|{}",
                t.title.trim().to_ascii_lowercase(),
                t.artist.trim().to_ascii_lowercase()
            );
            if sig != "|" && !seen_sig.insert(sig) {
                removed += 1;
                continue;
            }
        }
        out.push(tid.clone());
    }
    (out, removed)
}

pub fn sanitize_restored_position(saved_pos: f64, track: Option<&Track>) -> f64 {
    let Some(t) = track else {
        return 0.0;
    };
    if !saved_pos.is_finite() || saved_pos <= 0.5 {
        return 0.0;
    }
    if t.duration.is_finite() && t.duration > 2.0 && saved_pos >= t.duration - 1.5 {
        return 0.0;
    }
    saved_pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_session_position_sanitizes_bounds_and_near_end() {
        let mut t = Track {
            id: "song-1".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            duration: 210.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some("vid1".into()),
            genre: None,
            added_at: 0,
        };

        assert_eq!(sanitize_restored_position(94.5, None), 0.0);
        assert_eq!(sanitize_restored_position(-5.0, Some(&t)), 0.0);
        assert_eq!(sanitize_restored_position(f64::NAN, Some(&t)), 0.0);
        assert_eq!(sanitize_restored_position(0.3, Some(&t)), 0.0);
        assert_eq!(sanitize_restored_position(94.5, Some(&t)), 94.5);
        // Saved right at the end of the track restarts cleanly from 0
        assert_eq!(sanitize_restored_position(209.0, Some(&t)), 0.0);
        // Track with unknown duration still restores positive saved position
        t.duration = 0.0;
        assert_eq!(sanitize_restored_position(48.0, Some(&t)), 48.0);
    }

    #[test]
    fn dedupe_playlist_removes_id_yt_and_title_artist_dupes() {
        let mk = |id: &str, title: &str, artist: &str, yt: Option<&str>| Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: "A".into(),
            duration: 180.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(yt.is_some()),
            youtube_id: yt.map(str::to_string),
            genre: None,
            added_at: 0,
        };
        let mut store = HashMap::new();
        store.insert("t1".into(), mk("t1", "Blinding Lights", "The Weeknd", Some("vid1")));
        store.insert("t2".into(), mk("t2", "Blinding Lights (Dup Vid)", "The Weeknd", Some("vid1")));
        store.insert("t3".into(), mk("t3", "blinding lights ", "the weeknd", Some("vid2")));
        store.insert("t4".into(), mk("t4", "Starboy", "The Weeknd", Some("vid3")));

        let ids = vec![
            "t1".into(),
            "t1".into(),
            "t2".into(),
            "t3".into(),
            "t4".into(),
        ];
        let (out, removed) = dedupe_playlist_track_ids(&ids, &store);
        assert_eq!(out, vec!["t1".to_string(), "t4".to_string()]);
        assert_eq!(removed, 3);
    }

    #[test]
    fn pc_layout_prefs_roundtrip_and_defaults() {
        let def = PcLayoutPrefs::default();
        assert_eq!(def.sidebar_width, 224.0);
        assert_eq!(def.player_width, 320.0);
        assert!(def.sidebar_open);
        assert!(def.player_open);

        let partial: PcLayoutPrefs = serde_json::from_str(r#"{"sidebarWidth":280.0,"playerOpen":false}"#).unwrap();
        assert_eq!(partial.sidebar_width, 280.0);
        assert!(partial.sidebar_open);
        assert_eq!(partial.player_width, 320.0);
        assert!(!partial.player_open);
    }

    #[test]
    fn recent_search_item_keys_distinguish_tracks_and_artists() {
        let track_item = RecentSearchItem {
            kind: "track".into(),
            track: Some(Track {
                id: "yt-abc123".into(),
                title: "Song".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                duration: 180.0,
                url: String::new(),
                cover_url: None,
                is_local: Some(false),
                is_you_tube: Some(true),
                youtube_id: Some("abc123".into()),
                genre: None,
                added_at: 0,
            }),
            artist_name: None,
            thumbnail: None,
            at: 1,
        };
        let art_upper = RecentSearchItem {
            kind: "artist".into(),
            track: None,
            artist_name: Some("Daft Punk".into()),
            thumbnail: None,
            at: 2,
        };
        let art_lower = RecentSearchItem {
            kind: "artist".into(),
            track: None,
            artist_name: Some("daft punk".into()),
            thumbnail: None,
            at: 3,
        };
        assert_eq!(track_item.key(), "t:yt-abc123");
        assert_eq!(art_upper.key(), "a:daft punk");
        assert_eq!(art_upper.key(), art_lower.key());
    }

    #[test]
    fn alarm_config_and_lyrics_fs_layout_defaults() {
        let def = AlarmConfig::default();
        assert_eq!(def.ramp_seconds, 30);
        assert_eq!(def.snooze_minutes, 10);
        let partial: AlarmConfig = serde_json::from_str(r#"{"enabled":true,"hour":6,"minute":45}"#).unwrap();
        assert!(partial.enabled);
        assert_eq!(partial.hour, 6);
        assert_eq!(partial.minute, 45);
        assert_eq!(partial.ramp_seconds, 30);
        assert_eq!(partial.snooze_minutes, 10);

        let ldef = LyricsFsLayout::default();
        assert_eq!(ldef.cover_scale, 1.0);
        assert_eq!(ldef.lyrics_scale, 1.0);
    }

    #[test]
    fn format_m3u_handles_local_downloaded_and_youtube_tracks() {
        let mut dl_map = HashMap::new();
        dl_map.insert("yt-abc".to_string(), "C:\\Music\\abc.m4a".to_string());
        let tracks = vec![
            Track {
                id: "yt-abc".into(),
                title: "Downloaded Song".into(),
                artist: "Artist A".into(),
                album: "Alb".into(),
                duration: 215.4,
                url: String::new(),
                cover_url: None,
                is_local: Some(false),
                is_you_tube: Some(true),
                youtube_id: Some("abc".into()),
                genre: None,
                added_at: 1,
            },
            Track {
                id: "yt-xyz".into(),
                title: "Streamed Song".into(),
                artist: "Artist B".into(),
                album: "Alb".into(),
                duration: 180.0,
                url: String::new(),
                cover_url: None,
                is_local: Some(false),
                is_you_tube: Some(true),
                youtube_id: Some("xyz".into()),
                genre: None,
                added_at: 2,
            },
        ];
        let m3u = format_tracks_as_m3u(&tracks, &dl_map);
        assert!(m3u.starts_with("#EXTM3U\n"));
        assert!(m3u.contains("#EXTINF:215,Artist A - Downloaded Song\nC:\\Music\\abc.m4a\n"));
        assert!(m3u.contains("#EXTINF:180,Artist B - Streamed Song\nhttps://music.youtube.com/watch?v=xyz\n"));
    }

    #[test]
    fn smart_shuffle_interleaves_dedupes_and_shuffles_without_repeats() {
        let mk = |id: &str| Track {
            id: id.into(),
            title: format!("Title {id}"),
            artist: format!("Artist {id}"),
            album: String::new(),
            duration: 180.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        };
        let mut deck: Vec<Track> = (0..8).map(|i| mk(&format!("p{i}"))).collect();
        shuffle_slice_seeded(&mut deck, 42);
        assert_eq!(deck.len(), 8);
        let uniq: HashSet<&str> = deck.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(uniq.len(), 8);

        let upcoming: Vec<Track> = (1..=5).map(|i| mk(&format!("u{i}"))).collect();
        let suggested = vec![mk("u2"), mk("s1"), mk("s2"), mk("s3")];
        let (mixed, added) = interleave_smart_suggestions(&upcoming, &suggested, 2);
        let ids: Vec<&str> = mixed.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["u1", "u2", "s1", "u3", "u4", "s2", "u5"]);
        assert_eq!(added, vec!["s1".to_string(), "s2".to_string()]);
    }

    #[test]
    fn prepare_queue_for_play_respects_shuffle_and_keeps_selected_track_first() {
        let mk = |id: &str| Track {
            id: id.into(),
            title: format!("Title {id}"),
            artist: format!("Artist {id}"),
            album: String::new(),
            duration: 180.0,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        };
        let list: Vec<Track> = (0..10).map(|i| mk(&format!("t{i}"))).collect();

        let (ordered, oi) = prepare_queue_for_play(list.clone(), 9, false, 123);
        assert_eq!(oi, 9);
        assert_eq!(
            ordered.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9"]
        );

        let (shuffled, si) = prepare_queue_for_play(list.clone(), 9, true, 123);
        assert_eq!(si, 0);
        assert_eq!(shuffled[0].id, "t9");
        let uniq: HashSet<&str> = shuffled.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(uniq.len(), 10);
        let tail_ids: Vec<&str> = shuffled[1..].iter().map(|t| t.id.as_str()).collect();
        assert_ne!(
            tail_ids,
            vec!["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8"]
        );
    }

    #[test]
    fn detects_local_file_audio_errors_without_blaming_youtube() {
        assert!(is_local_file_audio_error(
            "File open failed: The system cannot find the file specified. (os error 2)",
            Some("VISIONOS")
        ));
        assert!(is_local_file_audio_error("Audio probe failed: invalid header", Some("Offline Download")));
        assert!(is_local_file_audio_error("Audio probe failed: invalid header", Some("Local File")));
        assert!(!is_local_file_audio_error("Audio probe failed: HTTP 403", Some("VISIONOS")));
    }

    #[test]
    fn format_sleep_countdown_handles_expiry_seconds_and_minutes() {
        assert_eq!(format_sleep_countdown(0, 1000), None);
        assert_eq!(format_sleep_countdown(1000, 1000), None);
        assert_eq!(format_sleep_countdown(1000, 5000), None);
        assert_eq!(format_sleep_countdown(45_100, 1000).as_deref(), Some("45s left"));
        assert_eq!(format_sleep_countdown(126_000, 1000).as_deref(), Some("2m 05s left"));
    }

    #[test]
    fn network_disconnect_detection_avoids_auth_and_file_errors() {
        assert!(is_network_disconnect_err("error sending request for url"));
        assert!(is_network_disconnect_err("dns error: failed to lookup address information"));
        assert!(is_network_disconnect_err("chunk 0 timeout"));
        assert!(is_network_disconnect_err("connection reset by peer"));
        assert!(!is_network_disconnect_err("Audio probe failed: HTTP 403"));
        assert!(!is_network_disconnect_err("LOGIN_REQUIRED: Sign in to confirm your age"));
        assert!(!is_network_disconnect_err("File open failed: not found"));
        assert!(!is_network_disconnect_err("playback aborted"));
        assert!(!should_mark_network_offline(1));
        assert!(should_mark_network_offline(2));
    }

    #[test]
    fn extract_url_expire_and_upsert_imported_playlist_dedupe() {
        assert_eq!(
            extract_url_expire_ms(
                "https://rr1.googlevideo.com/videoplayback?itag=140&expire=1799999999&c=VISIONOS"
            ),
            1_799_999_999_000
        );
        assert_eq!(extract_url_expire_ms("https://example.com/song.mp3"), 0);
        assert_eq!(extract_url_expire_ms("not a url"), 0);

        let mk = |id: &str, title: &str| Track {
            id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: 180.0,
            url: String::new(),
            cover_url: Some("https://example.com/c.jpg".into()),
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        };

        let mut data = crate::storage::PersistedData::default();
        // Manual playlist with the same name must never be overwritten.
        data.playlists.push(Playlist {
            id: "manual-1".into(),
            name: "Road Trip".into(),
            description: None,
            track_ids: vec!["keep-me".into()],
            created_at: 1,
            cover_url: None,
        });

        let updated1 = upsert_imported_playlist_in_data(
            &mut data,
            "Road Trip",
            "Imported from Spotify [spotify:playlist:37i9dQZF1DXcBWIGoYBM5M]",
            Some("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"),
            vec![mk("yt1", "Song 1"), mk("yt1", "Song 1 dup")],
        );
        assert!(!updated1);
        assert_eq!(data.playlists.len(), 2);
        assert_eq!(data.playlists[0].track_ids, vec!["keep-me"]);
        assert_eq!(data.playlists[1].track_ids, vec!["yt1"]);

        // Re-importing the same Spotify playlist (even if renamed) updates in place.
        let updated2 = upsert_imported_playlist_in_data(
            &mut data,
            "Road Trip 2027",
            "Imported from Spotify [spotify:playlist:37i9dQZF1DXcBWIGoYBM5M]",
            Some("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"),
            vec![mk("yt1", "Song 1"), mk("yt2", "Song 2")],
        );
        assert!(updated2);
        assert_eq!(data.playlists.len(), 2);
        assert_eq!(data.playlists[1].name, "Road Trip 2027");
        assert_eq!(data.playlists[1].track_ids, vec!["yt1", "yt2"]);

        // Re-importing an earlier legacy "Imported from Spotify" playlist matches by name.
        data.playlists.push(Playlist {
            id: "legacy-1".into(),
            name: "Chill Mix".into(),
            description: Some("Imported from Spotify".into()),
            track_ids: vec!["old".into()],
            created_at: 2,
            cover_url: None,
        });
        let updated3 = upsert_imported_playlist_in_data(
            &mut data,
            "chill mix",
            "Imported from Spotify [spotify:playlist:abc123]",
            Some("spotify:playlist:abc123"),
            vec![mk("yt3", "Song 3")],
        );
        assert!(updated3);
        assert_eq!(data.playlists.len(), 3);
        assert_eq!(data.playlists[2].track_ids, vec!["yt3"]);
    }

    #[test]
    fn ab_loop_steps_a_b_swap_and_clear() {
        let s1 = step_ab_loop(None, "t1", 15.0);
        assert_eq!(s1, Some(("t1".into(), 15.0, None)));
        let s2 = step_ab_loop(s1, "t1", 32.0);
        assert_eq!(s2, Some(("t1".into(), 15.0, Some(32.0))));
        let s3 = step_ab_loop(s2, "t1", 40.0);
        assert_eq!(s3, None);
        // Setting B earlier than A automatically swaps so A < B
        let sw1 = step_ab_loop(None, "t1", 45.0);
        let sw2 = step_ab_loop(sw1, "t1", 20.0);
        assert_eq!(sw2, Some(("t1".into(), 20.0, Some(45.0))));
    }

    #[test]
    fn bookmarks_dedupe_sort_and_cap() {
        let mut list = Vec::new();
        insert_track_bookmark(&mut list, TrackBookmark { time_sec: 42.0, label: "Drop".into() });
        insert_track_bookmark(&mut list, TrackBookmark { time_sec: 12.5, label: "Intro".into() });
        // Updating within 1.5s replaces the nearby bookmark instead of duplicating
        insert_track_bookmark(&mut list, TrackBookmark { time_sec: 42.8, label: "Chorus".into() });
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].label, "Intro");
        assert_eq!(list[1].label, "Chorus");
    }

    #[test]
    fn play_history_grouping_respects_local_midnight_and_dedupes_replays() {
        // Reference UTC instant: 2026-11-21 02:30:00 UTC
        // With UTC-6 offset (-21600s), local time is 2026-11-20 20:30:00.
        let now_utc: u64 = 1_795_228_200; // 2026-11-21 02:30:00 UTC? exact value doesn't matter; test relative to local day
        let offset: i64 = -6 * 3600;
        let local_now = (now_utc as i64) + offset;
        let local_day_start = local_now - local_now.rem_euclid(86_400);
        let today_midnight_utc = (local_day_start - offset) as u64;

        let mk_entry = |id: &str, ts: u64| PlayHistoryEntry {
            song_id: id.into(),
            title: format!("Title {id}"),
            artist: "Artist".into(),
            thumbnail: None,
            duration: 180.0,
            played_at_secs: ts,
        };

        // Test consecutive replay deduplication within 30s
        let mut timeline = Vec::new();
        push_play_history_entry(&mut timeline, mk_entry("s1", today_midnight_utc + 100));
        push_play_history_entry(&mut timeline, mk_entry("s1", today_midnight_utc + 120));
        assert_eq!(timeline.len(), 1);
        assert_eq!(timeline[0].played_at_secs, today_midnight_utc + 120);

        // Replay >= 30s later creates a distinct entry
        push_play_history_entry(&mut timeline, mk_entry("s1", today_midnight_utc + 150));
        assert_eq!(timeline.len(), 2);

        // Add yesterday (10 seconds before local midnight) and earlier (2 days ago)
        let entries = vec![
            mk_entry("today_1", today_midnight_utc + 600),
            mk_entry("today_edge", today_midnight_utc),
            mk_entry("yesterday_1", today_midnight_utc - 10),
            mk_entry("yesterday_edge", today_midnight_utc - 86_400),
            mk_entry("earlier_1", today_midnight_utc - 86_401),
            mk_entry("earlier_old", today_midnight_utc - 86_400 * 5),
        ];
        let (today, yesterday, earlier) =
            group_play_history_by_local_day(&entries, now_utc, offset);
        assert_eq!(today.len(), 2);
        assert_eq!(yesterday.len(), 2);
        assert_eq!(earlier.len(), 2);
        assert_eq!(today[0].song_id, "today_1");
        assert_eq!(yesterday[0].song_id, "yesterday_1");
        assert_eq!(earlier[0].song_id, "earlier_1");
    }

    #[test]
    fn play_history_and_recent_collections_enforce_caps_and_mru() {
        let mut timeline = Vec::new();
        for i in 0..220u64 {
            push_play_history_entry(
                &mut timeline,
                PlayHistoryEntry {
                    song_id: format!("song-{i}"),
                    title: format!("T{i}"),
                    artist: "A".into(),
                    thumbnail: None,
                    duration: 120.0,
                    played_at_secs: 1000 + i * 60,
                },
            );
        }
        assert_eq!(timeline.len(), 200);
        assert_eq!(timeline[0].song_id, "song-219");

        let mut recents = Vec::new();
        for i in 0..15u64 {
            push_recent_collection_entry(
                &mut recents,
                RecentCollectionEntry {
                    id: format!("pl-{i}"),
                    title: format!("Playlist {i}"),
                    subtitle: "10 songs".into(),
                    kind: "playlist".into(),
                    thumbnail: None,
                    opened_at_secs: 100 + i,
                },
            );
        }
        assert_eq!(recents.len(), 12);
        assert_eq!(recents[0].id, "pl-14");
        // Re-opening an existing collection moves it to index 0 without duplicating
        push_recent_collection_entry(
            &mut recents,
            RecentCollectionEntry {
                id: "pl-10".into(),
                title: "Playlist 10 Updated".into(),
                subtitle: "12 songs".into(),
                kind: "playlist".into(),
                thumbnail: None,
                opened_at_secs: 999,
            },
        );
        assert_eq!(recents.len(), 12);
        assert_eq!(recents[0].id, "pl-10");
        assert_eq!(recents[0].title, "Playlist 10 Updated");
    }

    #[test]
    fn custom_eq_presets_json_validation_clamping_and_merge() {
        let raw = r#"[
            {"name": "Bass Lab", "bands": [20.0, 5.5, 0.0, -3.0, -18.0], "bassBoost": 15.0, "surround": -2.0},
            {"name": "Vocal Air", "bands": [-2.0, 1.0, 4.0, 3.0, 2.0]}
        ]"#;
        let parsed = parse_and_validate_eq_presets_json(raw).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].bands, vec![12.0, 5.5, 0.0, -3.0, -12.0]);
        assert_eq!(parsed[0].bass_boost, 10.0);
        assert_eq!(parsed[0].surround, 0.0);

        let mut existing = vec![
            CustomEqPreset {
                name: "Existing Keep".into(),
                bands: vec![1.0, 1.0, 1.0, 1.0, 1.0],
                bass_boost: 2.0,
                surround: 1.0,
            },
            CustomEqPreset {
                name: "bass lab".into(),
                bands: vec![0.0; 5],
                bass_boost: 0.0,
                surround: 0.0,
            },
        ];
        let count = merge_custom_eq_presets(&mut existing, parsed);
        assert_eq!(count, 2);
        assert_eq!(existing.len(), 3);
        assert!(existing.iter().any(|p| p.name == "Existing Keep"));
        let merged_bass = existing.iter().find(|p| p.name.eq_ignore_ascii_case("Bass Lab")).unwrap();
        assert_eq!(merged_bass.bands[0], 12.0);

        // Wrong band count is rejected cleanly
        let bad_bands = r#"[{"name":"Broken","bands":[1.0, 2.0, 3.0]}]"#;
        assert!(parse_and_validate_eq_presets_json(bad_bands).is_err());

        // Empty name is rejected cleanly
        let bad_name = r#"[{"name":"   ","bands":[0,0,0,0,0]}]"#;
        assert!(parse_and_validate_eq_presets_json(bad_name).is_err());

        // Wrapper object format is accepted
        let wrapped = r#"{"presets":[{"name":"SingleWrap","bands":[1,0,0,0,-1]}]}"#;
        assert_eq!(parse_and_validate_eq_presets_json(wrapped).unwrap().len(), 1);
    }

    #[test]
    fn device_audio_profile_save_restore_roundtrip() {
        let mut settings = SettingsState::default();
        settings.equalizer.preset = "rock".into();
        settings.equalizer.bands = vec![4.0, 2.0, -1.0, 2.5, 4.5];
        settings.equalizer.bass_boost = 3.0;
        settings.equalizer.surround = 2.0;
        settings
            .extra
            .insert("stereoBalance".into(), serde_json::json!(-0.35));
        settings
            .extra
            .insert("monoAudio".into(), serde_json::Value::Bool(true));
        settings
            .extra
            .insert("preservePitch".into(), serde_json::Value::Bool(false));

        let prof = build_device_profile_from_settings(&settings, 0.62);
        save_device_profile_in_extra(&mut settings.extra, "Headphones (USB)", &prof);

        let mut target = SettingsState::default();
        let loaded = load_device_profile_from_extra(&settings.extra, "Headphones (USB)").unwrap();
        assert!((loaded.volume - 0.62).abs() < 1e-4);
        assert_eq!(loaded.eq_preset, "rock");
        assert_eq!(loaded.eq_bands, vec![4.0, 2.0, -1.0, 2.5, 4.5]);
        assert!((loaded.balance - (-0.35)).abs() < 1e-4);
        assert!(loaded.mono);
        assert!(!loaded.preserve_pitch);

        apply_device_profile_to_settings(&mut target, &loaded);
        assert_eq!(target.equalizer.preset, "rock");
        assert_eq!(target.equalizer.bands, vec![4.0, 2.0, -1.0, 2.5, 4.5]);
        assert_eq!(
            target.extra.get("monoAudio").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            target.extra.get("preservePitch").and_then(|v| v.as_bool()),
            Some(false)
        );
    }

    #[test]
    fn smart_download_tracking_and_clear_preserves_manual_downloads() {
        let mut extra = HashMap::new();
        mark_smart_download_in_extra(&mut extra, "smart-1");
        mark_smart_download_in_extra(&mut extra, "smart-2");
        mark_smart_download_in_extra(&mut extra, "smart-1"); // dedupe
        assert_eq!(
            smart_download_ids_from_extra(&extra),
            vec!["smart-1".to_string(), "smart-2".to_string()]
        );

        let downloads = vec![
            "manual-1".to_string(),
            "smart-1".to_string(),
            "smart-2".to_string(),
        ];
        let offline_files = HashMap::new();
        let to_clear = take_clearable_smart_downloads(&mut extra, &downloads, &offline_files);
        assert_eq!(to_clear, vec!["smart-1".to_string(), "smart-2".to_string()]);
        assert!(!to_clear.contains(&"manual-1".to_string()));
        assert!(smart_download_ids_from_extra(&extra).is_empty());
    }

    #[test]
    fn offline_availability_checks_local_and_downloaded_files() {
        let tmp_dir = std::env::temp_dir().join(format!("frf_offline_test_{}", now_ms()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let local_file = tmp_dir.join("local.mp3");
        let dl_file = tmp_dir.join("dl.m4a");
        std::fs::write(&local_file, b"abc").unwrap();
        std::fs::write(&dl_file, b"def").unwrap();

        let mut offline_files = HashMap::new();
        offline_files.insert(
            "yt-dl1".to_string(),
            crate::models::OfflineFileRecord {
                track_id: "yt-dl1".into(),
                path: dl_file.to_string_lossy().into_owned(),
                size: 3,
                downloaded_at: 1,
                mime_type: None,
            },
        );

        let mk = |id: &str, url: &str, is_local: bool, yt: Option<&str>| Track {
            id: id.into(),
            title: id.into(),
            artist: "A".into(),
            album: "Alb".into(),
            duration: 120.0,
            url: url.into(),
            cover_url: None,
            is_local: Some(is_local),
            is_you_tube: Some(yt.is_some()),
            youtube_id: yt.map(str::to_string),
            genre: None,
            added_at: 0,
        };

        let t_local_ok = mk("loc-1", &local_file.to_string_lossy(), true, None);
        let t_local_missing = mk("loc-2", &tmp_dir.join("missing.mp3").to_string_lossy(), true, None);
        let t_dl_ok = mk("yt-dl1", "", false, Some("dl1"));
        let t_dl_by_yt = mk("other-id", "", false, Some("dl1"));
        let t_online_only = mk("yt-net", "https://example.com/a.mp3", false, Some("net"));

        assert!(track_available_offline(&t_local_ok, &offline_files));
        assert!(!track_available_offline(&t_local_missing, &offline_files));
        assert!(track_available_offline(&t_dl_ok, &offline_files));
        assert!(track_available_offline(&t_dl_by_yt, &offline_files));
        assert!(!track_available_offline(&t_online_only, &offline_files));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

pub fn track_available_offline(
    track: &Track,
    offline_files: &HashMap<String, crate::models::OfflineFileRecord>,
) -> bool {
    if let Some(rec) = offline_files.get(&track.id) {
        if std::path::Path::new(&rec.path).exists() {
            return true;
        }
    }
    if let Some(ref yt) = track.youtube_id {
        let yt_key = format!("yt-{yt}");
        if let Some(rec) = offline_files.get(&yt_key) {
            if std::path::Path::new(&rec.path).exists() {
                return true;
            }
        }
    }
    track.is_local.unwrap_or(false)
        && !track.url.is_empty()
        && !track.url.starts_with("http://")
        && !track.url.starts_with("https://")
        && !track.url.starts_with("blob:")
        && std::path::Path::new(&track.url).exists()
}

pub fn push_play_history_entry(list: &mut Vec<PlayHistoryEntry>, entry: PlayHistoryEntry) {
    if let Some(first) = list.first_mut() {
        if first.song_id == entry.song_id
            && entry.played_at_secs.saturating_sub(first.played_at_secs) < 30
        {
            first.played_at_secs = entry.played_at_secs;
            first.title = entry.title;
            first.artist = entry.artist;
            if entry.thumbnail.is_some() {
                first.thumbnail = entry.thumbnail;
            }
            if entry.duration > 0.0 {
                first.duration = entry.duration;
            }
            return;
        }
    }
    list.insert(0, entry);
    if list.len() > 200 {
        list.truncate(200);
    }
}

pub fn group_play_history_by_local_day(
    entries: &[PlayHistoryEntry],
    now_unix_secs: u64,
    local_offset_secs: i64,
) -> (Vec<PlayHistoryEntry>, Vec<PlayHistoryEntry>, Vec<PlayHistoryEntry>) {
    let today_day = ((now_unix_secs as i64) + local_offset_secs).div_euclid(86_400);
    let mut today = Vec::new();
    let mut yesterday = Vec::new();
    let mut earlier = Vec::new();
    for e in entries {
        let entry_day = ((e.played_at_secs as i64) + local_offset_secs).div_euclid(86_400);
        if entry_day >= today_day {
            today.push(e.clone());
        } else if entry_day == today_day - 1 {
            yesterday.push(e.clone());
        } else {
            earlier.push(e.clone());
        }
    }
    (today, yesterday, earlier)
}

pub fn push_recent_collection_entry(
    list: &mut Vec<RecentCollectionEntry>,
    entry: RecentCollectionEntry,
) {
    list.retain(|x| !(x.id == entry.id && x.kind.eq_ignore_ascii_case(&entry.kind)));
    list.insert(0, entry);
    if list.len() > 12 {
        list.truncate(12);
    }
}

pub fn parse_and_validate_eq_presets_json(json: &str) -> Result<Vec<CustomEqPreset>, String> {
    let val: serde_json::Value =
        serde_json::from_str(json.trim()).map_err(|e| format!("Invalid EQ presets JSON: {e}"))?;
    let raw_list: Vec<CustomEqPreset> = if val.is_array() {
        serde_json::from_value(val).map_err(|e| format!("Invalid EQ preset array: {e}"))?
    } else if let Some(inner) = val.get("presets") {
        serde_json::from_value(inner.clone())
            .map_err(|e| format!("Invalid EQ presets field: {e}"))?
    } else if val.is_object() {
        let single: CustomEqPreset =
            serde_json::from_value(val).map_err(|e| format!("Invalid EQ preset object: {e}"))?;
        vec![single]
    } else {
        return Err("Expected a JSON array or preset object".into());
    };

    if raw_list.is_empty() {
        return Err("No EQ presets found in JSON".into());
    }

    let mut validated = Vec::with_capacity(raw_list.len());
    for p in raw_list {
        let clean_name = p.name.trim();
        if clean_name.is_empty() {
            return Err("EQ preset name cannot be empty".into());
        }
        if p.bands.len() != 5 {
            return Err(format!(
                "EQ preset '{}' must have 5 bands (found {})",
                clean_name,
                p.bands.len()
            ));
        }
        let mut bands = Vec::with_capacity(5);
        for b in p.bands {
            if !b.is_finite() {
                return Err(format!("EQ preset '{}' contains a non-numeric band value", clean_name));
            }
            bands.push(b.clamp(-12.0, 12.0));
        }
        let bass_boost = if p.bass_boost.is_finite() {
            p.bass_boost.clamp(0.0, 10.0)
        } else {
            0.0
        };
        let surround = if p.surround.is_finite() {
            p.surround.clamp(0.0, 10.0)
        } else {
            0.0
        };
        validated.push(CustomEqPreset {
            name: clean_name.chars().take(64).collect(),
            bands,
            bass_boost,
            surround,
        });
    }
    Ok(validated)
}

pub fn merge_custom_eq_presets(
    existing: &mut Vec<CustomEqPreset>,
    incoming: Vec<CustomEqPreset>,
) -> usize {
    let count = incoming.len();
    for p in incoming {
        if let Some(slot) = existing
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(&p.name))
        {
            *slot = p;
        } else {
            existing.push(p);
        }
    }
    count
}

pub fn smart_download_ids_from_extra(extra: &HashMap<String, serde_json::Value>) -> Vec<String> {
    extra
        .get("smartDownloadedIds")
        .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
        .unwrap_or_default()
}

pub fn mark_smart_download_in_extra(extra: &mut HashMap<String, serde_json::Value>, song_id: &str) {
    let mut ids = smart_download_ids_from_extra(extra);
    if !ids.iter().any(|x| x == song_id) {
        ids.push(song_id.to_string());
        if let Ok(val) = serde_json::to_value(&ids) {
            extra.insert("smartDownloadedIds".into(), val);
        }
    }
}

pub fn unmark_smart_download_in_extra(
    extra: &mut HashMap<String, serde_json::Value>,
    song_id: &str,
) {
    let mut ids = smart_download_ids_from_extra(extra);
    let before = ids.len();
    ids.retain(|x| x != song_id);
    if ids.len() != before {
        if ids.is_empty() {
            extra.remove("smartDownloadedIds");
        } else if let Ok(val) = serde_json::to_value(&ids) {
            extra.insert("smartDownloadedIds".into(), val);
        }
    }
}

pub fn take_clearable_smart_downloads(
    extra: &mut HashMap<String, serde_json::Value>,
    downloads: &[String],
    offline_files: &HashMap<String, crate::models::OfflineFileRecord>,
) -> Vec<String> {
    let ids = smart_download_ids_from_extra(extra);
    extra.remove("smartDownloadedIds");
    let mut out = Vec::new();
    for id in ids {
        if (downloads.iter().any(|d| d == &id) || offline_files.contains_key(&id))
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

pub fn build_device_profile_from_settings(
    settings: &SettingsState,
    volume: f32,
) -> DeviceAudioProfile {
    let mut bands = settings.equalizer.bands.clone();
    if bands.len() < 5 {
        bands.resize(5, 0.0);
    } else if bands.len() > 5 {
        bands.truncate(5);
    }
    let balance = settings
        .extra
        .get("stereoBalance")
        .and_then(|v| v.as_f64())
        .map(|v| (v as f32).clamp(-1.0, 1.0))
        .unwrap_or(0.0);
    let mono = settings
        .extra
        .get("monoAudio")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let preserve_pitch = settings
        .extra
        .get("preservePitch")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    DeviceAudioProfile {
        volume: volume.clamp(0.0, 1.0),
        eq_preset: settings.equalizer.preset.clone(),
        eq_bands: bands,
        eq_enabled: settings.equalizer.enabled,
        eq_bass_boost: settings.equalizer.bass_boost,
        eq_surround: settings.equalizer.surround,
        balance,
        mono,
        preserve_pitch,
    }
}

pub fn apply_device_profile_to_settings(
    settings: &mut SettingsState,
    profile: &DeviceAudioProfile,
) {
    let mut bands = profile.eq_bands.clone();
    if bands.len() < 5 {
        bands.resize(5, 0.0);
    } else if bands.len() > 5 {
        bands.truncate(5);
    }
    for b in &mut bands {
        *b = if b.is_finite() {
            b.clamp(-12.0, 12.0)
        } else {
            0.0
        };
    }
    settings.equalizer.enabled = profile.eq_enabled;
    settings.equalizer.preset = profile.eq_preset.clone();
    settings.equalizer.bands = bands;
    settings.equalizer.bass_boost = profile.eq_bass_boost.clamp(0.0, 10.0);
    settings.equalizer.surround = profile.eq_surround.clamp(0.0, 10.0);
    settings.extra.insert(
        "stereoBalance".into(),
        serde_json::json!(profile.balance.clamp(-1.0, 1.0)),
    );
    settings
        .extra
        .insert("monoAudio".into(), serde_json::Value::Bool(profile.mono));
    settings.extra.insert(
        "preservePitch".into(),
        serde_json::Value::Bool(profile.preserve_pitch),
    );
}

pub fn save_device_profile_in_extra(
    extra: &mut HashMap<String, serde_json::Value>,
    device_name: &str,
    profile: &DeviceAudioProfile,
) {
    if device_name.trim().is_empty() {
        return;
    }
    if let Ok(val) = serde_json::to_value(profile) {
        let map = extra
            .entry("deviceAudioProfiles".into())
            .or_insert_with(|| serde_json::json!({}));
        if let Some(obj) = map.as_object_mut() {
            obj.insert(device_name.to_string(), val);
        }
    }
}

pub fn load_device_profile_from_extra(
    extra: &HashMap<String, serde_json::Value>,
    device_name: &str,
) -> Option<DeviceAudioProfile> {
    extra
        .get("deviceAudioProfiles")
        .and_then(|m| m.get(device_name))
        .and_then(|v| serde_json::from_value::<DeviceAudioProfile>(v.clone()).ok())
}

pub fn insert_track_bookmark(list: &mut Vec<TrackBookmark>, bm: TrackBookmark) {
    list.retain(|existing| (existing.time_sec - bm.time_sec).abs() > 1.5);
    list.push(bm);
    list.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    if list.len() > 20 {
        list.truncate(20);
    }
}

pub fn step_ab_loop(
    current: Option<(String, f64, Option<f64>)>,
    track_id: &str,
    pos_sec: f64,
) -> Option<(String, f64, Option<f64>)> {
    match current {
        Some((tid, a, None)) if tid == track_id => {
            if (pos_sec - a).abs() < 0.5 {
                None
            } else if pos_sec > a {
                Some((tid, a, Some(pos_sec)))
            } else {
                Some((tid, pos_sec, Some(a)))
            }
        }
        Some((tid, _, Some(_))) if tid == track_id => None,
        _ => Some((track_id.to_string(), pos_sec, None)),
    }
}

fn is_local_file_audio_error(message: &str, active_source: Option<&str>) -> bool {
    message.starts_with("File open failed:")
        || matches!(active_source, Some("Offline Download" | "Local File"))
}

fn should_mark_network_offline(streak: u64) -> bool {
    streak >= 2
}

fn is_network_disconnect_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("http 401")
        || low.contains("http 403")
        || low.contains("http 429")
        || low.contains("login_required")
        || low.contains("unplayable")
        || low.contains("file open failed")
        || low.contains("playback aborted")
        || low.contains("aborted")
    {
        return false;
    }
    low.contains("error sending request")
        || low.contains("failed to lookup")
        || low.contains("no such host")
        || low.contains("dns error")
        || low.contains("tcp connect")
        || low.contains("connection refused")
        || low.contains("connection reset")
        || low.contains("network is unreachable")
        || low.contains("host unreachable")
        || low.contains("timed out")
        || low.contains("timeout")
}

fn next_shuffle_seed(len: usize) -> u64 {
    static SHUFFLE_NONCE: AtomicU64 = AtomicU64::new(1);
    let nonce = SHUFFLE_NONCE.fetch_add(1, Ordering::Relaxed);
    now_ms()
        ^ nonce.wrapping_mul(0x517C_C1B7_2722_0A95)
        ^ (len as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn prepare_queue_for_play(
    mut list: Vec<Track>,
    start_index: usize,
    is_shuffle: bool,
    seed: u64,
) -> (Vec<Track>, usize) {
    let idx = start_index.min(list.len().saturating_sub(1));
    if is_shuffle && list.len() > 1 {
        let chosen = list.remove(idx);
        shuffle_slice_seeded(&mut list, seed);
        list.insert(0, chosen);
        (list, 0)
    } else {
        (list, idx)
    }
}

fn shuffle_slice_seeded<T>(items: &mut [T], seed: u64) {
    if items.len() <= 1 {
        return;
    }
    let mut state = seed ^ 0xA076_1D64_78BD_642F;
    if state == 0 {
        state = 0x9E37_79B9_7F4A_7C15;
    }
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state as usize) % (i + 1);
        items.swap(i, j);
    }
}

fn shuffle_upcoming_queue(queue: &mut [Track], cur_idx: usize, seed: u64) {
    let start = cur_idx.saturating_add(1);
    if start < queue.len() {
        shuffle_slice_seeded(&mut queue[start..], seed);
    }
}

fn remove_smart_suggested_from_queue(st: &mut PlaybackState) {
    if st.smart_suggested_ids.is_empty() {
        return;
    }
    let cur_id = st.current_track.as_ref().map(|t| t.id.clone());
    let injected = std::mem::take(&mut st.smart_suggested_ids);
    let keep_len_before = st.queue.len();
    st.queue.retain(|t| {
        if cur_id.as_deref() == Some(t.id.as_str()) {
            true
        } else {
            !injected.contains(&t.id)
        }
    });
    if st.queue.len() != keep_len_before {
        if let Some(cid) = cur_id {
            if let Some(new_idx) = st.queue.iter().position(|t| t.id == cid) {
                st.queue_index = new_idx;
            }
        }
        if !st.queue.is_empty() {
            st.queue_index = st.queue_index.min(st.queue.len() - 1);
        } else {
            st.queue_index = 0;
        }
    }
}

/// Weaves suggested tracks into `upcoming` (1 suggestion after every `interval` playlist tracks)
/// while deduplicating by track ID and normalized title/artist.
fn interleave_smart_suggestions(
    upcoming: &[Track],
    suggested: &[Track],
    interval: usize,
) -> (Vec<Track>, Vec<String>) {
    let step = interval.max(1);
    let mut out = Vec::with_capacity(upcoming.len() + suggested.len());
    let mut added_ids = Vec::new();
    let mut seen_ids: HashSet<String> = upcoming.iter().map(|t| t.id.clone()).collect();
    let mut sug_iter = suggested.iter().filter(|t| seen_ids.insert(t.id.clone()));

    if upcoming.is_empty() {
        for s in sug_iter {
            added_ids.push(s.id.clone());
            out.push(s.clone());
        }
        return (out, added_ids);
    }

    for (i, track) in upcoming.iter().enumerate() {
        out.push(track.clone());
        if (i + 1) % step == 0 {
            if let Some(s) = sug_iter.next() {
                added_ids.push(s.id.clone());
                out.push(s.clone());
            }
        }
    }
    (out, added_ids)
}

pub fn extract_url_expire_ms(url: &str) -> u64 {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return 0;
    };
    for (k, v) in parsed.query_pairs() {
        if k == "expire" {
            if let Ok(sec) = v.parse::<u64>() {
                return sec.saturating_mul(1000);
            }
        }
    }
    0
}

fn upsert_imported_playlist_in_data(
    d: &mut crate::storage::PersistedData,
    name: &str,
    desc: &str,
    source_tag: Option<&str>,
    tracks: Vec<Track>,
) -> bool {
    let mut ids = Vec::with_capacity(tracks.len());
    for t in &tracks {
        d.track_store.insert(t.id.clone(), t.clone());
        if !ids.iter().any(|x| x == &t.id) {
            ids.push(t.id.clone());
        }
    }
    let cover = tracks.first().and_then(|t| t.cover_url.clone());
    let name_trim = name.trim();
    let tag_needle = source_tag.map(|s| format!("[{s}]"));
    let existing_idx = d.playlists.iter().position(|pl| {
        if let Some(ref needle) = tag_needle {
            if pl.description.as_deref().is_some_and(|pd| pd.contains(needle)) {
                return true;
            }
        }
        pl.name.trim().eq_ignore_ascii_case(name_trim)
            && pl
                .description
                .as_deref()
                .is_some_and(|pd| pd.starts_with("Imported"))
    });
    if let Some(idx) = existing_idx {
        let pl = &mut d.playlists[idx];
        pl.name = name_trim.to_string();
        pl.description = Some(desc.to_string());
        pl.track_ids = ids;
        if cover.is_some() {
            pl.cover_url = cover;
        }
        true
    } else {
        d.playlists.push(Playlist {
            id: format!("pl-{}", now_ms()),
            name: name_trim.to_string(),
            description: Some(desc.to_string()),
            track_ids: ids,
            created_at: now_ms(),
            cover_url: cover,
        });
        false
    }
}

pub fn format_sleep_countdown(deadline_ms: u64, now_ms_val: u64) -> Option<String> {
    if deadline_ms == 0 || now_ms_val >= deadline_ms {
        return None;
    }
    let rem_secs = deadline_ms.saturating_sub(now_ms_val).div_ceil(1000);
    if rem_secs == 0 {
        return None;
    }
    let mins = rem_secs / 60;
    let secs = rem_secs % 60;
    if mins > 0 {
        Some(format!("{mins}m {secs:02}s left"))
    } else {
        Some(format!("{secs}s left"))
    }
}

pub fn format_tracks_as_m3u(tracks: &[Track], download_files: &HashMap<String, String>) -> String {
    let mut out = String::from("#EXTM3U\n");
    for t in tracks {
        let secs = t.duration.max(0.0).round() as u64;
        let loc = if let Some(dl_path) = download_files.get(&t.id) {
            dl_path.clone()
        } else if t.is_local.unwrap_or(false) && !t.url.trim().is_empty() {
            t.url.clone()
        } else if let Some(ref yt) = t.youtube_id {
            format!("https://music.youtube.com/watch?v={yt}")
        } else {
            t.url.clone()
        };
        if loc.trim().is_empty() {
            continue;
        }
        out.push_str(&format!(
            "#EXTINF:{secs},{} - {}\n{loc}\n",
            t.artist.replace(['\r', '\n'], " "),
            t.title.replace(['\r', '\n'], " "),
        ));
    }
    out
}
