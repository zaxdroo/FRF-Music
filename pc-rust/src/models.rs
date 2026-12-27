use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default = "default_album")]
    pub album: String,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub is_local: Option<bool>,
    #[serde(default)]
    pub is_you_tube: Option<bool>,
    #[serde(default)]
    pub youtube_id: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub added_at: u64,
}

fn default_album() -> String {
    "Unknown Album".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqualizerSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_flat")]
    pub preset: String,
    #[serde(default = "default_bands")]
    pub bands: Vec<f32>,
    #[serde(default)]
    pub bass_boost: f32,
    #[serde(default)]
    pub surround: f32,
}

fn default_true() -> bool {
    true
}
fn default_flat() -> String {
    "flat".to_string()
}
fn default_bands() -> Vec<f32> {
    vec![0.0, 0.0, 0.0, 0.0, 0.0]
}

impl Default for EqualizerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: "flat".into(),
            bands: vec![0.0, 0.0, 0.0, 0.0, 0.0],
            bass_boost: 0.0,
            surround: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiProviderConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub custom_endpoint: Option<String>,
}

/// Complete settings payload compatible with src/types/music.ts SettingsState.
/// Uses #[serde(default)] + flatten extra fields so every existing UI setting
/// (custom themes, glass, eqCustomPresets, alarms, etc.) survives roundtrips.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "default_font_style")]
    pub font_style: String,
    #[serde(default = "default_off")]
    pub visualizer_mode: String,
    #[serde(default = "default_off")]
    pub background_animation: String,
    #[serde(default = "default_anim_speed")]
    pub animation_speed: String,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default = "default_art_style")]
    pub now_playing_art_style: String,
    #[serde(default = "default_startup_tab")]
    pub startup_tab: String,
    #[serde(default = "default_speed")]
    pub playback_speed: f32,
    #[serde(default)]
    pub compact_view: bool,
    #[serde(default = "default_icon_size")]
    pub icon_size: String,
    #[serde(default = "default_true")]
    pub auto_play_next: bool,
    #[serde(default = "default_true")]
    pub gapless_playback: bool,
    #[serde(default = "default_true")]
    pub preserve_pitch: bool,
    #[serde(default)]
    pub mono_audio: bool,
    #[serde(default)]
    pub close_to_tray: bool,
    #[serde(default)]
    pub normalize_volume: Option<bool>,
    #[serde(default)]
    pub album_art_colors: Option<bool>,
    #[serde(default)]
    pub album_art_accent: Option<bool>,
    #[serde(default)]
    pub liquid_glass: Option<bool>,
    #[serde(default)]
    pub crossfade_seconds: Option<f32>,
    #[serde(default = "default_sort")]
    pub sort_by: String,
    #[serde(default = "default_high")]
    pub download_quality: String,
    #[serde(default)]
    pub sleep_timer_minutes: i32,
    #[serde(default)]
    pub youtube_mini_player: bool,
    #[serde(default = "default_true")]
    pub keep_music_copy: bool,
    #[serde(default)]
    pub auto_download_likes: bool,
    #[serde(default)]
    pub auto_download_playlists: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_download_wifi_only: bool,
    #[serde(default = "default_auto_dl_limit")]
    pub auto_download_limit_mb: u64,
    #[serde(default)]
    pub smart_downloads: bool,
    #[serde(default = "default_true")]
    pub smart_keep_liked: bool,
    #[serde(default = "default_smart_top")]
    pub smart_top_played: u32,
    #[serde(default = "default_smart_limit")]
    pub smart_limit_mb: u64,
    #[serde(default = "default_true")]
    pub show_play_counts: bool,
    #[serde(default = "default_profile")]
    pub profile_name: String,
    #[serde(default)]
    pub profile_avatar: Option<String>,
    #[serde(default)]
    pub use_custom_colors: bool,
    #[serde(default = "default_accent")]
    pub custom_accent: String,
    #[serde(default = "default_bg")]
    pub custom_background: String,
    #[serde(default)]
    pub background_image: Option<String>,
    #[serde(default)]
    pub overlay_transparency: f32,
    #[serde(default = "default_providers")]
    pub providers: Vec<ApiProviderConfig>,
    #[serde(default)]
    pub equalizer: EqualizerSettings,
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

fn default_theme() -> String { "black-white".into() }
fn default_lang() -> String { "en".into() }
fn default_font_style() -> String { "sans".into() }
fn default_off() -> String { "off".into() }
fn default_anim_speed() -> String { "normal".into() }
fn default_art_style() -> String { "rounded".into() }
fn default_startup_tab() -> String { "home".into() }
fn default_speed() -> f32 { 1.0 }
fn default_icon_size() -> String { "standard".into() }
fn default_sort() -> String { "title".into() }
fn default_high() -> String { "high".into() }
fn default_auto_dl_limit() -> u64 { 2048 }
fn default_smart_top() -> u32 { 50 }
fn default_smart_limit() -> u64 { 1024 }
fn default_profile() -> String { "Music Lover".into() }
fn default_accent() -> String { "#8b5cf6".into() }
fn default_bg() -> String { "#0a0a0a".into() }
fn default_providers() -> Vec<ApiProviderConfig> {
    vec![
        ApiProviderConfig {
            id: "ytmusic".into(),
            name: "YouTube Music API Engine".into(),
            enabled: true,
            api_key: None,
            custom_endpoint: None,
        },
        ApiProviderConfig {
            id: "piped".into(),
            name: "Piped Privacy Proxy API".into(),
            enabled: true,
            api_key: None,
            custom_endpoint: None,
        },
        ApiProviderConfig {
            id: "freesound".into(),
            name: "FreeSound Audio API".into(),
            enabled: false,
            api_key: None,
            custom_endpoint: None,
        },
        ApiProviderConfig {
            id: "custom".into(),
            name: "Custom Stream API Endpoint".into(),
            enabled: false,
            api_key: None,
            custom_endpoint: None,
        },
    ]
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            language: default_lang(),
            font_style: default_font_style(),
            visualizer_mode: default_off(),
            background_animation: default_off(),
            animation_speed: default_anim_speed(),
            reduced_motion: false,
            now_playing_art_style: default_art_style(),
            startup_tab: default_startup_tab(),
            playback_speed: 1.0,
            compact_view: false,
            icon_size: default_icon_size(),
            auto_play_next: true,
            gapless_playback: true,
            preserve_pitch: true,
            mono_audio: false,
            close_to_tray: false,
            normalize_volume: Some(false),
            album_art_colors: Some(true),
            album_art_accent: Some(false),
            liquid_glass: Some(false),
            crossfade_seconds: Some(0.0),
            sort_by: default_sort(),
            download_quality: default_high(),
            sleep_timer_minutes: 0,
            youtube_mini_player: false,
            keep_music_copy: true,
            auto_download_likes: false,
            auto_download_playlists: Vec::new(),
            auto_download_wifi_only: true,
            auto_download_limit_mb: 2048,
            smart_downloads: false,
            smart_keep_liked: true,
            smart_top_played: 50,
            smart_limit_mb: 1024,
            show_play_counts: true,
            profile_name: default_profile(),
            profile_avatar: None,
            use_custom_colors: false,
            custom_accent: default_accent(),
            custom_background: default_bg(),
            background_image: None,
            overlay_transparency: 0.0,
            providers: default_providers(),
            equalizer: EqualizerSettings::default(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineFileRecord {
    pub track_id: String,
    pub path: String,
    pub size: u64,
    pub downloaded_at: u64,
    #[serde(default)]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveDownload {
    pub track_id: String,
    pub title: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub bytes: u64,
    pub total: u64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthEvent {
    pub source: String,
    pub ok: bool,
    pub ms: u64,
    #[serde(default)]
    pub error: Option<String>,
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastSession {
    pub track: Option<Track>,
    #[serde(default)]
    pub queue: Vec<Track>,
    #[serde(default)]
    pub queue_index: usize,
    #[serde(default)]
    pub position: f64,
    #[serde(default = "default_vol")]
    pub volume: f32,
    #[serde(default)]
    pub repeat_mode: RepeatMode,
    #[serde(default)]
    pub is_shuffle: bool,
}

impl Default for LastSession {
    fn default() -> Self {
        Self {
            track: None,
            queue: Vec::new(),
            queue_index: 0,
            position: 0.0,
            volume: default_vol(),
            repeat_mode: RepeatMode::Off,
            is_shuffle: false,
        }
    }
}

fn default_vol() -> f32 {
    0.85
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniState {
    pub title: String,
    pub artist: String,
    pub cover: String,
    pub is_playing: bool,
    pub current_time: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerTick {
    pub current_time: f64,
    pub duration: f64,
    pub is_playing: bool,
    pub is_resolving_stream: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSnapshot {
    pub tracks: Vec<Track>,
    pub queue: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub current_track: Option<Track>,
    pub is_playing: bool,
    pub current_time: f64,
    pub duration: f64,
    pub volume: f32,
    pub repeat_mode: RepeatMode,
    pub is_shuffle: bool,
    pub favorites: Vec<String>,
    pub favorite_tracks: Vec<Track>,
    pub hidden_artists: Vec<String>,
    pub downloads: Vec<String>,
    pub downloaded_tracks: Vec<Track>,
    pub recently_played: Vec<Track>,
    pub play_counts: HashMap<String, u32>,
    pub settings: SettingsState,
    pub track_store: HashMap<String, Track>,
    pub is_resolving_stream: bool,
    pub download_status: Option<String>,
    pub offline_usage_bytes: u64,
    pub active_downloads: Vec<ActiveDownload>,
    pub health_events: Vec<HealthEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAudio {
    pub url: String,
    pub user_agent: String,
    pub source: String,
    #[serde(default)]
    pub loudness_db: Option<f32>,
    #[serde(skip)]
    pub initial_chunk: Option<Vec<u8>>,
    #[serde(skip)]
    pub total_len: Option<u64>,
}
