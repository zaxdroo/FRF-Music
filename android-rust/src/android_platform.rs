//! Android platform bridge: app directories, safe-area insets, `/proc/self/statm` RAM telemetry,
//! Rust -> Java command queue (`nativePollPlatformCommands`), and Java -> Rust event ingestion
//! (`nativeDeliverPlatformEvent`).

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SafeAreaInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    pub ime_bottom: f32,
    pub density: f32,
    pub screen_width_dp: f32,
    pub screen_height_dp: f32,
}

impl Default for SafeAreaInsets {
    fn default() -> Self {
        Self {
            top: 0.0,
            bottom: 0.0,
            left: 0.0,
            right: 0.0,
            ime_bottom: 0.0,
            density: 2.75,
            screen_width_dp: 412.0,
            screen_height_dp: 915.0,
        }
    }
}

impl SafeAreaInsets {
    /// Effective bottom inset including the soft keyboard if currently open.
    pub fn effective_bottom(&self) -> f32 {
        self.bottom.max(self.ime_bottom)
    }

    pub fn ime_visible(&self) -> bool {
        self.ime_bottom > 40.0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AndroidTelemetry {
    pub rss_mb: f32,
    pub vss_mb: f32,
    pub audio_backend: String,
    pub audio_output_rate: u32,
    pub audio_device_name: String,
    pub audio_device_kind: String,
    pub network_online: bool,
    pub network_wifi: bool,
    pub network_metered: bool,
    pub has_audio_permission: bool,
    pub has_notification_permission: bool,
    pub can_schedule_exact_alarm: bool,
    pub alarm_enabled_native: bool,
    pub next_alarm_at_ms: u64,
    pub density: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaSessionState {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub cover_path: String,
    pub playing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub speed: f32,
    pub has_next: bool,
    pub has_prev: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedAudioFile {
    pub path: String,
    pub name: String,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScannedAudioFile {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEvent {
    MediaAction(String),
    MediaSeek(f64),
    AudioFocus(String),
    BecomingNoisy,
    OutputDeviceChanged {
        key: String,
        name: String,
        kind: String,
    },
    NetworkState {
        online: bool,
        metered: bool,
        wifi: bool,
    },
    IncomingAudioFiles(Vec<PickedAudioFile>),
    PickedAudioFiles(Vec<PickedAudioFile>),
    PickedImage {
        purpose: String,
        target_id: String,
        path: String,
    },
    PickedBackupJson(String),
    BackupSaved {
        ok: bool,
        message: String,
    },
    PickedLrcFile {
        track_id: String,
        text: String,
    },
    DeviceAudioScanned(Vec<ScannedAudioFile>),
    ClipboardText {
        request_id: String,
        text: String,
    },
    PermissionResult {
        permission: String,
        granted: bool,
    },
    AlarmFired {
        snooze: bool,
    },
    AlarmAction(String),
    AlarmState {
        enabled: bool,
        can_schedule_exact: bool,
        next_at_ms: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleState {
    Resume = 0,
    Pause = 1,
    LowMemory = 2,
    Destroy = 3,
}

impl LifecycleState {
    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Resume,
            1 => Self::Pause,
            2 => Self::LowMemory,
            _ => Self::Destroy,
        }
    }
}

/// Convert `AlarmConfig::days` (`0=Sun .. 6=Sat`, empty = once) to Android bitmask (`0 = once`).
pub fn alarm_days_to_mask(days: &[u8]) -> u32 {
    let mut mask = 0u32;
    for &d in days {
        if d < 7 {
            mask |= 1u32 << d;
        }
    }
    mask
}

/// Parse Linux `/proc/self/statm` (`size resident shared text lib data dt` in pages) into `(vss_mb, rss_mb)`.
pub fn parse_proc_statm(contents: &str, page_size_bytes: u64) -> (f32, f32) {
    let mut parts = contents.split_whitespace();
    let vss_pages = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let rss_pages = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let scale = (page_size_bytes.max(4096) as f64) / (1024.0 * 1024.0);
    ((vss_pages as f64 * scale) as f32, (rss_pages as f64 * scale) as f32)
}

/// Where the app's memory is, by kind, from `/proc/self/smaps` (PSS, what Android
/// charges the app). Parsed at most every two seconds.
pub fn memory_breakdown() -> String {
    static CACHE: std::sync::Mutex<Option<(Instant, String)>> = std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap();
    if let Some((at, text)) = cache.as_ref() {
        if at.elapsed() < Duration::from_secs(2) {
            return text.clone();
        }
    }
    const NAMES: [&str; 7] = ["Graphics", "App data", "Code", "Java", "Fonts", "Stacks", "Other"];
    let mut kb = [0u64; 7];
    let mut kind = 6;
    for line in std::fs::read_to_string("/proc/self/smaps").unwrap_or_default().lines() {
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else { continue };
        if first == "Pss:" {
            kb[kind] += parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        } else if !first.ends_with(':') {
            // A new mapping: "range perms offset dev inode [name]".
            let name = parts.nth(4).unwrap_or("");
            kind = if ["mali", "kgsl", "dmabuf", "/dev/ion", "gralloc", "nvmap", "/dev/dri"].iter().any(|k| name.contains(k)) {
                0
            } else if name.contains("scudo") || name.contains("malloc") || name == "[heap]" || name.is_empty() {
                1
            } else if name.contains("dalvik") {
                3
            } else if name.contains("/fonts/") {
                4
            } else if name.contains("stack") {
                5
            } else if [".so", ".apk", ".oat", ".art", ".jar", ".odex", ".vdex", ".dex"].iter().any(|k| name.contains(k)) {
                2
            } else {
                6
            };
        }
    }
    let text = NAMES
        .iter()
        .zip(kb)
        .filter(|(_, v)| *v >= 512)
        .map(|(n, v)| format!("{n} {:.0}", v as f64 / 1024.0))
        .collect::<Vec<_>>()
        .join(" · ");
    *cache = Some((Instant::now(), text.clone()));
    text
}

/// Hands memory the app has freed back to Android instead of keeping it for later.
pub fn release_free_memory() {
    #[cfg(target_os = "android")]
    {
        extern "C" {
            fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        // M_PURGE, from <malloc.h> (Android 9+; ignored on older versions).
        unsafe { mallopt(-101, 0) };
    }
}

/// Read live process virtual & resident RAM in MiB from `/proc/self/statm`.
pub fn read_process_memory_mb() -> (f32, f32) {
    #[cfg(target_os = "android")]
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
    #[cfg(not(target_os = "android"))]
    let page_size = 4096u64;

    if let Ok(raw) = std::fs::read_to_string("/proc/self/statm") {
        parse_proc_statm(&raw, page_size)
    } else {
        (0.0, 0.0)
    }
}

/// Parse an inbound JSON event payload from Java (`nativeDeliverPlatformEvent`).
pub fn parse_platform_event_json(raw: &str) -> Option<PlatformEvent> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let ev = val.get("event")?.as_str()?;
    match ev {
        "media_action" => {
            let action = val.get("action")?.as_str()?.to_string();
            Some(PlatformEvent::MediaAction(action))
        }
        "media_seek" => {
            let pos = val.get("position_sec")?.as_f64()?;
            Some(PlatformEvent::MediaSeek(pos.max(0.0)))
        }
        "audio_focus" => {
            let state = val.get("state")?.as_str()?.to_string();
            Some(PlatformEvent::AudioFocus(state))
        }
        "becoming_noisy" => Some(PlatformEvent::BecomingNoisy),
        "output_device_changed" => Some(PlatformEvent::OutputDeviceChanged {
            key: val
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: val
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Android Audio Output")
                .to_string(),
            kind: val
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("speaker")
                .to_string(),
        }),
        "network_state" => Some(PlatformEvent::NetworkState {
            online: val.get("online").and_then(|v| v.as_bool()).unwrap_or(true),
            metered: val.get("metered").and_then(|v| v.as_bool()).unwrap_or(false),
            wifi: val.get("wifi").and_then(|v| v.as_bool()).unwrap_or(true),
        }),
        "incoming_audio_files" => Some(PlatformEvent::IncomingAudioFiles(parse_picked_files(&val))),
        "picked_audio_files" => Some(PlatformEvent::PickedAudioFiles(parse_picked_files(&val))),
        "picked_image" => Some(PlatformEvent::PickedImage {
            purpose: val
                .get("purpose")
                .and_then(|v| v.as_str())
                .unwrap_or("wallpaper")
                .to_string(),
            target_id: val
                .get("target_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            path: val
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }),
        "picked_backup_json" => Some(PlatformEvent::PickedBackupJson(
            val.get("json")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        )),
        "backup_saved" => Some(PlatformEvent::BackupSaved {
            ok: val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
            message: val
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }),
        "picked_lrc_file" => Some(PlatformEvent::PickedLrcFile {
            track_id: val
                .get("track_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            text: val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }),
        "device_audio_scanned" => {
            let files = val
                .get("files")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            let path = item.get("path")?.as_str()?.to_string();
                            if path.is_empty() {
                                return None;
                            }
                            Some(ScannedAudioFile {
                                path,
                                title: item
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                artist: item
                                    .get("artist")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                album: item
                                    .get("album")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                duration_sec: item
                                    .get("duration_sec")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(PlatformEvent::DeviceAudioScanned(files))
        }
        "clipboard_text" => Some(PlatformEvent::ClipboardText {
            request_id: val
                .get("request_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            text: val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }),
        "permission_result" => Some(PlatformEvent::PermissionResult {
            permission: val
                .get("permission")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            granted: val.get("granted").and_then(|v| v.as_bool()).unwrap_or(false),
        }),
        "alarm_fired" => Some(PlatformEvent::AlarmFired {
            snooze: val.get("snooze").and_then(|v| v.as_bool()).unwrap_or(false),
        }),
        "alarm_action" => Some(PlatformEvent::AlarmAction(
            val.get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("stop")
                .to_string(),
        )),
        "alarm_state" => Some(PlatformEvent::AlarmState {
            enabled: val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
            can_schedule_exact: val
                .get("can_schedule_exact")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            next_at_ms: val
                .get("next_at_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        }),
        _ => None,
    }
}

fn parse_picked_files(val: &Value) -> Vec<PickedAudioFile> {
    val.get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let path = item.get("path")?.as_str()?.to_string();
                    if path.is_empty() {
                        return None;
                    }
                    Some(PickedAudioFile {
                        path,
                        name: item
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        mime: item
                            .get("mime")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

struct DynamicState {
    insets: SafeAreaInsets,
    network_online: bool,
    network_wifi: bool,
    network_metered: bool,
    has_audio_permission: bool,
    has_notification_permission: bool,
    can_schedule_exact_alarm: bool,
    alarm_enabled_native: bool,
    next_alarm_at_ms: u64,
    last_keep_screen_on: Option<bool>,
    last_light_status_icons: Option<bool>,
    last_ime_open: bool,
    last_media_state: Option<MediaSessionState>,
    last_media_push: Option<Instant>,
    has_audio_focus: bool,
}

impl Default for DynamicState {
    fn default() -> Self {
        Self {
            insets: SafeAreaInsets::default(),
            network_online: true,
            network_wifi: true,
            network_metered: false,
            has_audio_permission: false,
            has_notification_permission: false,
            can_schedule_exact_alarm: true,
            alarm_enabled_native: false,
            next_alarm_at_ms: 0,
            last_keep_screen_on: None,
            last_light_status_icons: None,
            last_ime_open: false,
            last_media_state: None,
            last_media_push: None,
            has_audio_focus: false,
        }
    }
}

pub struct PlatformBridge {
    data_dir: PathBuf,
    cache_dir: PathBuf,
    files_dir: PathBuf,
    commands: Mutex<VecDeque<Value>>,
    ui_events: Mutex<VecDeque<PlatformEvent>>,
    dyn_state: Mutex<DynamicState>,
    foreground: AtomicBool,
}

static GLOBAL_PLATFORM: OnceLock<Arc<PlatformBridge>> = OnceLock::new();

impl PlatformBridge {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf, files_dir: PathBuf, density: f32) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&files_dir);
        let _ = std::fs::create_dir_all(&cache_dir);
        let safe_density = if density.is_finite() && density >= 0.75 && density <= 6.0 {
            density
        } else {
            2.75
        };
        let mut ds = DynamicState::default();
        ds.insets.density = safe_density;
        Arc::new(Self {
            data_dir,
            cache_dir,
            files_dir,
            commands: Mutex::new(VecDeque::with_capacity(32)),
            ui_events: Mutex::new(VecDeque::with_capacity(16)),
            dyn_state: Mutex::new(ds),
            foreground: AtomicBool::new(true),
        })
    }

    pub fn install_global(platform: Arc<Self>) {
        let _ = GLOBAL_PLATFORM.set(platform);
    }

    pub fn global() -> Option<Arc<Self>> {
        GLOBAL_PLATFORM.get().cloned()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.cache_dir.clone()
    }

    pub fn files_dir(&self) -> PathBuf {
        self.files_dir.clone()
    }

    pub fn is_foreground(&self) -> bool {
        self.foreground.load(Ordering::Relaxed)
    }

    pub fn set_foreground(&self, fg: bool) {
        self.foreground.store(fg, Ordering::Relaxed);
    }

    pub fn set_surface_size_px(&self, width_px: i32, height_px: i32) {
        let mut ds = self.dyn_state.lock().unwrap();
        let d = ds.insets.density.max(1.0);
        if width_px > 0 {
            ds.insets.screen_width_dp = width_px as f32 / d;
        }
        if height_px > 0 {
            ds.insets.screen_height_dp = height_px as f32 / d;
        }
    }

    pub fn set_insets_px(
        &self,
        top_px: i32,
        bottom_px: i32,
        left_px: i32,
        right_px: i32,
        ime_bottom_px: i32,
    ) {
        let mut ds = self.dyn_state.lock().unwrap();
        let d = ds.insets.density.max(1.0);
        ds.insets.top = (top_px.max(0) as f32) / d;
        ds.insets.bottom = (bottom_px.max(0) as f32) / d;
        ds.insets.left = (left_px.max(0) as f32) / d;
        ds.insets.right = (right_px.max(0) as f32) / d;
        ds.insets.ime_bottom = (ime_bottom_px.max(0) as f32) / d;
        if ime_bottom_px <= 0 {
            ds.last_ime_open = false;
        }
    }

    pub fn insets(&self) -> SafeAreaInsets {
        self.dyn_state.lock().unwrap().insets
    }

    pub fn density(&self) -> f32 {
        self.dyn_state.lock().unwrap().insets.density
    }

    pub fn update_network_state(&self, online: bool, metered: bool, wifi: bool) {
        let mut ds = self.dyn_state.lock().unwrap();
        ds.network_online = online;
        ds.network_metered = metered;
        ds.network_wifi = wifi;
    }

    pub fn update_permission(&self, permission: &str, granted: bool) {
        let mut ds = self.dyn_state.lock().unwrap();
        match permission {
            "audio" => ds.has_audio_permission = granted,
            "notifications" => ds.has_notification_permission = granted,
            _ => {}
        }
    }

    pub fn update_alarm_state(&self, enabled: bool, can_schedule_exact: bool, next_at_ms: u64) {
        let mut ds = self.dyn_state.lock().unwrap();
        ds.alarm_enabled_native = enabled;
        ds.can_schedule_exact_alarm = can_schedule_exact;
        ds.next_alarm_at_ms = next_at_ms;
    }

    pub fn is_online(&self) -> bool {
        self.dyn_state.lock().unwrap().network_online
    }

    pub fn is_wifi(&self) -> bool {
        self.dyn_state.lock().unwrap().network_wifi
    }

    pub fn telemetry(&self, audio_output_rate: u32) -> AndroidTelemetry {
        let (vss_mb, rss_mb) = read_process_memory_mb();
        let (dev_name, _) = crate::android_audio::output_device_info();
        let ds = self.dyn_state.lock().unwrap();
        AndroidTelemetry {
            rss_mb,
            vss_mb,
            audio_backend: crate::android_audio::active_backend_label(),
            audio_output_rate: if audio_output_rate > 0 {
                audio_output_rate
            } else {
                crate::android_audio::active_sample_rate()
            },
            audio_device_name: dev_name,
            audio_device_kind: crate::android_audio::active_device_kind(),
            network_online: ds.network_online,
            network_wifi: ds.network_wifi,
            network_metered: ds.network_metered,
            has_audio_permission: ds.has_audio_permission,
            has_notification_permission: ds.has_notification_permission,
            can_schedule_exact_alarm: ds.can_schedule_exact_alarm,
            alarm_enabled_native: ds.alarm_enabled_native,
            next_alarm_at_ms: ds.next_alarm_at_ms,
            density: ds.insets.density,
        }
    }

    fn push_cmd(&self, cmd: Value) {
        let mut q = self.commands.lock().unwrap();
        if q.len() >= 128 {
            q.pop_front();
        }
        q.push_back(cmd);
    }

    pub fn push_ui_event(&self, ev: PlatformEvent) {
        let mut q = self.ui_events.lock().unwrap();
        if q.len() >= 64 {
            q.pop_front();
        }
        q.push_back(ev);
    }

    pub fn drain_ui_events(&self) -> Vec<PlatformEvent> {
        let mut q = self.ui_events.lock().unwrap();
        q.drain(..).collect()
    }

    pub fn drain_commands_json(&self) -> String {
        let drained: Vec<Value> = {
            let mut q = self.commands.lock().unwrap();
            if q.is_empty() {
                return String::new();
            }
            q.drain(..).collect()
        };
        serde_json::to_string(&drained).unwrap_or_default()
    }

    // -----------------------------------------------------------------------
    // Outbound Rust -> Java commands (1:1 with RustBridge.java contract)
    // -----------------------------------------------------------------------

    pub fn show_ime(&self, input_type: &str) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if ds.last_ime_open {
                return;
            }
            ds.last_ime_open = true;
        }
        self.push_cmd(json!({
            "cmd": "show_ime",
            "input_type": input_type,
        }));
    }

    pub fn hide_ime(&self) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if !ds.last_ime_open && ds.insets.ime_bottom <= 1.0 {
                return;
            }
            ds.last_ime_open = false;
        }
        self.push_cmd(json!({ "cmd": "hide_ime" }));
    }

    pub fn set_clipboard(&self, text: &str) {
        self.push_cmd(json!({
            "cmd": "set_clipboard",
            "text": text,
        }));
    }

    pub fn get_clipboard(&self, request_id: &str) {
        self.push_cmd(json!({
            "cmd": "get_clipboard",
            "request_id": request_id,
        }));
    }

    pub fn share_text(&self, title: &str, text: &str) {
        self.push_cmd(json!({
            "cmd": "share_text",
            "title": title,
            "text": text,
        }));
    }

    pub fn share_image(&self, path: &str, title: &str) {
        self.push_cmd(json!({
            "cmd": "share_image",
            "path": path,
            "title": title,
        }));
    }

    pub fn share_file(&self, path: &str, mime: &str, title: &str) {
        self.push_cmd(json!({
            "cmd": "share_file",
            "path": path,
            "mime": mime,
            "title": title,
        }));
    }

    pub fn save_image_to_gallery(&self, path: &str, filename: &str) {
        self.push_cmd(json!({
            "cmd": "save_image_to_gallery",
            "path": path,
            "filename": filename,
        }));
    }

    /// Hands a downloaded update to Android's installer.
    pub fn install_apk(&self, path: &str) {
        self.push_cmd(json!({
            "cmd": "install_apk",
            "path": path,
        }));
    }

    pub fn open_url(&self, url: &str) {
        self.push_cmd(json!({
            "cmd": "open_url",
            "url": url,
        }));
    }

    pub fn pick_audio_files(&self, multiple: bool) {
        self.push_cmd(json!({
            "cmd": "pick_audio_files",
            "multiple": multiple,
        }));
    }

    pub fn pick_audio_folder(&self) {
        self.push_cmd(json!({ "cmd": "pick_audio_folder" }));
    }

    pub fn pick_image(&self, purpose: &str, target_id: &str) {
        self.push_cmd(json!({
            "cmd": "pick_image",
            "purpose": purpose,
            "target_id": target_id,
        }));
    }

    pub fn pick_backup_json(&self) {
        self.push_cmd(json!({ "cmd": "pick_backup_json" }));
    }

    pub fn save_backup_json(&self, filename: &str, json_body: &str) {
        self.push_cmd(json!({
            "cmd": "save_backup_json",
            "filename": filename,
            "json": json_body,
        }));
    }

    pub fn pick_lrc_file(&self, track_id: &str) {
        self.push_cmd(json!({
            "cmd": "pick_lrc_file",
            "track_id": track_id,
        }));
    }

    pub fn scan_device_audio(&self) {
        self.push_cmd(json!({ "cmd": "scan_device_audio" }));
    }

    /// Push MediaSession + Notification + Home Widget update (deduped & throttled so playback
    /// progress ticks ~1/sec while metadata/play-state/seek changes apply immediately).
    pub fn update_media_state(&self, state: MediaSessionState) {
        let should_send = {
            let mut ds = self.dyn_state.lock().unwrap();
            let now = Instant::now();
            let emit = match (&ds.last_media_state, ds.last_media_push) {
                (None, _) => true,
                (Some(prev), last_t) => {
                    let meta_changed = prev.track_id != state.track_id
                        || prev.title != state.title
                        || prev.artist != state.artist
                        || prev.album != state.album
                        || prev.cover_url != state.cover_url
                        || prev.cover_path != state.cover_path
                        || prev.playing != state.playing
                        || (prev.speed - state.speed).abs() > 0.01
                        || (prev.duration_sec - state.duration_sec).abs() > 0.5
                        || prev.has_next != state.has_next
                        || prev.has_prev != state.has_prev;
                    let seek_jump = (prev.position_sec - state.position_sec).abs() > 2.2;
                    let periodic = state.playing
                        && last_t
                            .map(|t| now.duration_since(t) >= Duration::from_secs(1))
                            .unwrap_or(true);
                    meta_changed || seek_jump || periodic
                }
            };
            if emit {
                ds.last_media_state = Some(state.clone());
                ds.last_media_push = Some(now);
            }
            emit
        };
        if !should_send {
            return;
        }

        if state.playing {
            self.request_audio_focus();
        }
        self.push_cmd(json!({
            "cmd": "update_media_state",
            "track_id": state.track_id,
            "title": state.title,
            "artist": state.artist,
            "album": state.album,
            "cover_url": state.cover_url,
            "cover_path": state.cover_path,
            "playing": state.playing,
            "position_sec": state.position_sec,
            "duration_sec": state.duration_sec,
            "speed": state.speed,
            "has_next": state.has_next,
            "has_prev": state.has_prev,
        }));
    }

    pub fn stop_media_service(&self) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            ds.last_media_state = None;
            ds.last_media_push = None;
        }
        self.abandon_audio_focus();
        self.push_cmd(json!({ "cmd": "stop_media_service" }));
    }

    pub fn schedule_alarm(&self, cfg: &crate::native_player::AlarmConfig) {
        if !cfg.enabled {
            self.cancel_alarm();
            return;
        }
        self.push_cmd(json!({
            "cmd": "schedule_alarm",
            "enabled": true,
            "hour": cfg.hour,
            "minute": cfg.minute,
            "days_mask": alarm_days_to_mask(&cfg.days),
            "snooze_minutes": cfg.snooze_minutes,
        }));
    }

    pub fn cancel_alarm(&self) {
        self.push_cmd(json!({ "cmd": "cancel_alarm" }));
    }

    pub fn snooze_alarm(&self, minutes: u32) {
        self.push_cmd(json!({
            "cmd": "snooze_alarm",
            "minutes": minutes.max(1),
        }));
    }

    pub fn stop_alarm_ringing(&self) {
        self.push_cmd(json!({ "cmd": "stop_alarm_ringing" }));
    }

    pub fn open_exact_alarm_settings(&self) {
        self.push_cmd(json!({ "cmd": "open_exact_alarm_settings" }));
    }

    pub fn query_alarm_state(&self) {
        self.push_cmd(json!({ "cmd": "query_alarm_state" }));
    }

    pub fn keep_screen_on(&self, enabled: bool) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if ds.last_keep_screen_on == Some(enabled) {
                return;
            }
            ds.last_keep_screen_on = Some(enabled);
        }
        self.push_cmd(json!({
            "cmd": "keep_screen_on",
            "enabled": enabled,
        }));
    }

    pub fn haptic(&self, kind: &str) {
        let clean = match kind {
            "click" => "click",
            "heavy" => "heavy",
            _ => "tick",
        };
        self.push_cmd(json!({
            "cmd": "haptic",
            "kind": clean,
        }));
    }

    pub fn request_storage_permission(&self) {
        self.push_cmd(json!({ "cmd": "request_storage_permission" }));
    }

    pub fn request_notification_permission(&self) {
        self.push_cmd(json!({ "cmd": "request_notification_permission" }));
    }

    pub fn set_status_bar_style(&self, light_icons: bool) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if ds.last_light_status_icons == Some(light_icons) {
                return;
            }
            ds.last_light_status_icons = Some(light_icons);
        }
        self.push_cmd(json!({
            "cmd": "set_status_bar_style",
            "light_icons": light_icons,
        }));
    }

    pub fn query_output_device(&self) {
        self.push_cmd(json!({ "cmd": "query_output_device" }));
    }

    pub fn minimize_app(&self) {
        self.push_cmd(json!({ "cmd": "minimize_app" }));
    }

    pub fn request_audio_focus(&self) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if ds.has_audio_focus {
                return;
            }
            ds.has_audio_focus = true;
        }
        self.push_cmd(json!({ "cmd": "request_audio_focus" }));
    }

    pub fn abandon_audio_focus(&self) {
        {
            let mut ds = self.dyn_state.lock().unwrap();
            if !ds.has_audio_focus {
                return;
            }
            ds.has_audio_focus = false;
        }
        self.push_cmd(json!({ "cmd": "abandon_audio_focus" }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_statm_parses_vss_and_rss_in_mb() {
        // 10240 pages * 4096 bytes = 40.0 MiB RSS; 25600 pages = 100.0 MiB VSS
        let (vss, rss) = parse_proc_statm("25600 10240 2048 512 0 4096 0\n", 4096);
        assert!((vss - 100.0).abs() < 0.01);
        assert!((rss - 40.0).abs() < 0.01);
    }

    #[test]
    fn alarm_days_mask_maps_sun_through_sat() {
        assert_eq!(alarm_days_to_mask(&[]), 0);
        assert_eq!(alarm_days_to_mask(&[0]), 0b0000_0001);
        assert_eq!(alarm_days_to_mask(&[1, 2, 3, 4, 5]), 0b0011_1110);
        assert_eq!(alarm_days_to_mask(&[0, 6]), 0b0100_0001);
    }

    #[test]
    fn parses_all_java_platform_events() {
        assert_eq!(
            parse_platform_event_json(r#"{"event":"media_action","action":"toggle"}"#),
            Some(PlatformEvent::MediaAction("toggle".into()))
        );
        assert_eq!(
            parse_platform_event_json(r#"{"event":"media_seek","position_sec":42.5}"#),
            Some(PlatformEvent::MediaSeek(42.5))
        );
        assert_eq!(
            parse_platform_event_json(r#"{"event":"audio_focus","state":"loss_transient_can_duck"}"#),
            Some(PlatformEvent::AudioFocus("loss_transient_can_duck".into()))
        );
        assert_eq!(
            parse_platform_event_json(r#"{"event":"becoming_noisy"}"#),
            Some(PlatformEvent::BecomingNoisy)
        );
        assert_eq!(
            parse_platform_event_json(
                r#"{"event":"output_device_changed","key":"bt1","name":"Sony WH-1000XM5","kind":"bluetooth"}"#
            ),
            Some(PlatformEvent::OutputDeviceChanged {
                key: "bt1".into(),
                name: "Sony WH-1000XM5".into(),
                kind: "bluetooth".into(),
            })
        );
        assert_eq!(
            parse_platform_event_json(
                r#"{"event":"network_state","online":true,"metered":true,"wifi":false}"#
            ),
            Some(PlatformEvent::NetworkState {
                online: true,
                metered: true,
                wifi: false,
            })
        );
        assert_eq!(
            parse_platform_event_json(
                r#"{"event":"picked_image","purpose":"wallpaper","target_id":"","path":"/data/wp.gif"}"#
            ),
            Some(PlatformEvent::PickedImage {
                purpose: "wallpaper".into(),
                target_id: "".into(),
                path: "/data/wp.gif".into(),
            })
        );
        assert_eq!(
            parse_platform_event_json(r#"{"event":"alarm_fired","snooze":false}"#),
            Some(PlatformEvent::AlarmFired { snooze: false })
        );
    }

    #[test]
    fn outbound_commands_match_rust_bridge_schema() {
        let tmp = std::env::temp_dir().join("frf_android_platform_test");
        let bridge = PlatformBridge::new(tmp.clone(), tmp.join("cache"), tmp.join("files"), 3.0);
        bridge.show_ime("search");
        bridge.set_clipboard("hello");
        bridge.haptic("click");
        bridge.keep_screen_on(true);
        bridge.keep_screen_on(true); // deduped!

        let json = bridge.drain_commands_json();
        let arr: Vec<Value> = serde_json::from_str(&json).unwrap();
        assert_eq!(arr.len(), 4);
        assert_eq!(arr[0]["cmd"], "show_ime");
        assert_eq!(arr[0]["input_type"], "search");
        assert_eq!(arr[1]["cmd"], "set_clipboard");
        assert_eq!(arr[2]["cmd"], "haptic");
        assert_eq!(arr[2]["kind"], "click");
        assert_eq!(arr[3]["cmd"], "keep_screen_on");
        assert_eq!(arr[3]["enabled"], true);
        assert!(bridge.drain_commands_json().is_empty());
    }
}
