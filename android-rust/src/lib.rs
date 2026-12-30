//! FRF Music Pure-Rust Android Core (`libfrf_music_android.so`).
//!
//! Reuses all platform-neutral core modules directly from `pc-rust` and `pc-rust-native` via
//! `#[path = ...]`, paired with native Android AAudio (`libaaudio.so`), `ANativeWindow` software
//! rendering (`egui_software_backend`), and JNI bridge (`RustBridge.java`).

#![allow(dead_code)]

#[path = "../../pc-rust/src/audio.rs"]
pub mod audio;
#[path = "../../pc-rust/src/mirrors.rs"]
pub mod mirrors;
#[path = "../../pc-rust/src/models.rs"]
pub mod models;
#[path = "../../pc-rust/src/storage.rs"]
pub mod storage;
#[path = "../../pc-rust/src/update.rs"]
pub mod update;

#[path = "../../pc-rust-native/src/cast.rs"]
pub mod cast;
#[path = "../../pc-rust-native/src/covers.rs"]
pub mod covers;
#[path = "../../pc-rust-native/src/device_sync.rs"]
pub mod device_sync;
#[path = "../../pc-rust-native/src/effects.rs"]
pub mod effects;
#[path = "../../pc-rust-native/src/i18n.rs"]
pub mod i18n;
#[path = "../../pc-rust-native/src/icons.rs"]
pub mod icons;
pub mod js_decipher;
#[path = "../../pc-rust-native/src/lyric_card.rs"]
pub mod lyric_card;
#[path = "../../pc-rust-native/src/lyrics.rs"]
pub mod lyrics;
#[path = "../../pc-rust-native/src/native_downloads.rs"]
pub mod native_downloads;
#[path = "../../pc-rust-native/src/native_player.rs"]
pub mod native_player;
#[path = "../../pc-rust-native/src/playlist_share.rs"]
pub mod playlist_share;
#[path = "../../pc-rust-native/src/theme.rs"]
pub mod theme;
#[path = "../../pc-rust-native/src/yt_native.rs"]
pub mod yt_native;

pub mod android_audio;
pub mod android_host;
pub mod android_platform;
pub mod android_player;

pub mod ui_lyrics_fs;
pub mod ui_mobile;
pub mod ui_now_playing;
pub mod ui_settings;
pub mod ui_sheets;
pub mod ui_views;
pub mod ui_widgets_mobile;

/// Compatibility bridge so `native_player.rs`'s `crate::ui_widgets::format_time` resolves cleanly.
pub mod ui_widgets {
    pub use crate::android_player::format_time;
}

/// Android shim replacing PC `win_integration` hooks called by `native_player.rs`.
/// Automatically routes `update_now_playing` into Android MediaSession + Notification + Widget!
pub mod win_integration {
    #[derive(Clone, Debug, Default)]
    pub struct NowPlayingUpdate {
        pub title: String,
        pub artist: String,
        pub album: String,
        pub cover_url: Option<String>,
        pub playing: bool,
        pub elapsed_secs: f64,
        pub duration_secs: f64,
    }

    pub fn set_close_to_tray(_enabled: bool) {}
    pub fn set_discord_rpc_enabled(_enabled: bool) {}
    pub fn set_smtc_enabled(_enabled: bool) {}
    pub fn update_tray_tooltip(_tooltip: &str) {}

    pub fn update_now_playing(update: NowPlayingUpdate) {
        crate::android_player::publish_now_playing_from_shim(
            &update.title,
            &update.artist,
            &update.album,
            update.cover_url.as_deref(),
            update.playing,
            update.elapsed_secs,
            update.duration_secs,
        );
    }
}

pub fn create_mobile_app(
    ctx: &egui::Context,
    player: std::sync::Arc<android_player::AndroidPlayer>,
    covers: std::sync::Arc<covers::CoverCache>,
    platform: std::sync::Arc<android_platform::PlatformBridge>,
) -> Box<dyn android_host::MobileUiRoot> {
    Box::new(ui_mobile::MobileApp::new(ctx, player, covers, platform))
}
