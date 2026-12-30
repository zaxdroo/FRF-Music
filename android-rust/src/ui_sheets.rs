//! 1:1 Mobile Bottom Sheet Container & ALL Mobile Sheets/Modals/Overlays for FRF Music Android.
//!
//! Matches `MOBILE_UI_SPEC.md` §6.3 & §6.4:
//! - Mobile bottom sheet container: dimmed backdrop tap-to-dismiss, top drag-pill handle with
//!   swipe-down dismissal (`>= 72 dp`), 24 dp rounded top corners, IME keyboard lift, safe-area
//!   bottom inset padding.
//! - All 18+ mobile sheets/overlays:
//!   `TrackOptionsSheet` (with rich Song Details + Disk Path/Share/Copy ID + Sleep Timer),
//!   `EditTrackSheet`, `AddToPlaylistSheet`, `EqualizerSheet` (interactive Catmull-Rom curve +
//!   mobile horizontal 5-band sliders + 10 presets + custom presets + JSON export/import/paste +
//!   bass/surround/balance/mono/pitch/per-device profiles), `PlaylistMenuSheet`,
//!   `CreatePlaylistSheet` / `RenamePlaylistSheet` / `EditPlaylistDescSheet`,
//!   `ImportPlaylistSheet` (YouTube/Spotify/FRFPL1/CSV 4-phase flow), `ImportSongsSheet`
//!   (Android SAF file/folder/scan picker), `ListeningStatsSheet`, `PlaybackHealthSheet` (live
//!   Android `/proc/self/statm` RAM + AAudio rate/device + active stream + offline cache + Test +
//!   Copy/Share Report), `AlarmSheet` + `AlarmRingingOverlay`, `DeviceSyncSheet` (`FRFSYNC1`),
//!   `LyricCardSheet` (PNG render, save & Android Share), `CastSheet` (UPnP/DLNA),
//!   `WelcomeScreen` (first-launch 14-language + theme onboarding), `LicensesSheet`,
//!   `LyricsManagerSheet` (LRCLIB search + custom `.lrc` stamper/picker), `ClearAllConfirmSheet`,
//!   and long-press `ContextSheet`.

use crate::android_platform::{PlatformEvent, SafeAreaInsets};
use crate::android_player::{
    AlarmConfig, AndroidPlayerExt, ImportSongDraft, LyricsFsLayout, UiSnapshot, DAY_NAMES,
};
use crate::cast::CastDevice;
use crate::covers::{fetch_raw_bytes, paint_rounded_cover, CoverArt};
use crate::device_sync::SyncSummary;
use crate::i18n::{self, LANGUAGES};
use crate::icons::{self, Icon};
use crate::lyric_card::{render_lyric_card_rgba, save_rgba_png, LyricCardInput};
use crate::lyrics::{
    delete_offline_lyrics, parse_lrc, save_offline_lyrics, search_lyrics_candidates,
    serialize_lines_to_lrc, LyricsCandidate,
};
use crate::models::{EqualizerSettings, Track};
use crate::playlist_share::{
    encode_share_code, fetch_spotify_import, looks_like_spotify, parse_import_text, share_message,
    shared_song_to_direct_track, SharedPlaylist,
};
use crate::theme::{
    apply_font_style, blend, install_system_fonts_for_config, with_alpha, ThemePalette, THEMES,
};
use crate::ui_mobile::{ContextTarget, MobileApp, NavTab};
use crate::ui_settings::format_balance_label;
use crate::ui_widgets_mobile::{
    format_duration_words, format_file_size, format_time, icon_btn, icon_circle_btn,
    paint_drag_pill, pill_btn, setting_switch_row, sheet_action_row_right, sheet_menu_row,
    EQ_PRESETS,
};
use crate::yt_native::extract_playlist_id;
use egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SHEET_DISMISS_DRAG_DP: f32 = 72.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BackupPickTarget {
    #[default]
    LibraryBackup,
    EqPresets,
    DeviceSync,
    ImportPlaylist,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ImportPhase {
    #[default]
    Input,
    Preview,
    Importing,
    Done,
}

pub struct SheetsState {
    // Fullscreen lyrics (shared with ui_lyrics_fs.rs)
    pub(crate) lyrics_fullscreen: bool,
    pub(crate) lyrics_fs_hide_controls: bool,
    pub(crate) lyrics_fs_hint_until: f64,
    pub(crate) lyrics_fs_drag_y: f32,
    pub(crate) lyrics_fs_layout: LyricsFsLayout,
    pub(crate) lyrics_fs_long_press: Option<(usize, f64, Pos2, bool)>,

    // Active sheet swipe-down drag state
    sheet_drag_id: Option<String>,
    sheet_drag_y: f32,

    // Track options + Song details + Sleep timer
    options_track: Option<(Track, Option<String>)>,
    options_show_info: bool,
    options_show_sleep: bool,

    // Edit track metadata
    edit_track_id: Option<String>,
    edit_track_title: String,
    edit_track_artist: String,
    edit_track_album: String,
    edit_track_genre: String,

    // Add to playlist
    add_to_playlist_track: Option<Track>,
    picker_show_create: bool,
    picker_new_name: String,

    // Equalizer
    eq_open: bool,
    eq_custom_name: String,
    eq_import_paste_open: bool,
    eq_import_paste_buf: String,

    // Playlist menu + create / rename / edit description
    playlist_menu_id: Option<String>,
    create_playlist_open: bool,
    create_playlist_name: String,
    rename_playlist_id: Option<String>,
    rename_playlist_buf: String,
    edit_desc_playlist_id: Option<String>,
    edit_desc_buf: String,

    // Playlist suggestions cache
    pl_suggestions: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    pl_suggestions_loading: Arc<Mutex<bool>>,
    pl_suggestions_auto_requested: HashSet<String>,

    // Import playlist (YouTube / Spotify / FRFPL1 / CSV / plain list)
    import_playlist_open: bool,
    import_phase: ImportPhase,
    import_text: String,
    import_name: String,
    import_parsed: Option<SharedPlaylist>,
    import_kind: String,
    import_notice: String,
    import_error: String,
    import_progress: Arc<Mutex<(usize, usize, usize)>>,
    import_result: Arc<Mutex<Option<(usize, usize, String)>>>,
    import_running: Arc<AtomicBool>,
    import_cancel: Arc<AtomicBool>,
    import_spotify_pending: Arc<Mutex<Option<Result<(SharedPlaylist, bool), String>>>>,
    import_spotify_busy: Arc<AtomicBool>,

    // Import local songs (Android SAF file/folder/scan)
    import_songs_open: bool,
    import_songs_drafts: Vec<ImportSongDraft>,
    import_songs_pending: Arc<Mutex<Option<Vec<ImportSongDraft>>>>,
    import_songs_probing: bool,

    // Listening stats
    stats_open: bool,
    stats_selected_day: Option<usize>,

    // Playback health
    health_open: bool,
    health_test_result: Arc<Mutex<Option<String>>>,
    health_copied_until: f64,

    // Music alarm
    alarm_open: bool,
    alarm_draft: Option<AlarmConfig>,

    // Device Sync (FRFSYNC1)
    sync_open: bool,
    sync_tab_receive: bool,
    sync_send_code: String,
    sync_input: String,
    sync_preview: Option<SyncSummary>,
    sync_done: Option<SyncSummary>,
    sync_note: String,

    // Lyric Card
    lyric_card_input: Option<LyricCardInput>,
    lyric_card_rgba: Arc<Mutex<Option<Result<image::RgbaImage, String>>>>,
    lyric_card_tex: Option<CoverArt>,
    lyric_card_note: String,

    // UPnP / DLNA Cast
    cast_open: bool,
    cast_devices: Arc<Mutex<Option<Result<Vec<CastDevice>, String>>>>,

    // Onboarding Welcome Screen
    welcome_open: bool,

    // Open-Source Licenses
    licenses_open: bool,
    licenses_query: String,
    licenses_text: Option<String>,

    // Lyrics Manager (LRCLIB + Custom .lrc Editor)
    lyrics_mgr_track: Option<Track>,
    lyrics_mgr_duration: f64,
    lyrics_mgr_tab: usize,
    lyrics_mgr_query: String,
    lyrics_mgr_results: Arc<Mutex<Vec<LyricsCandidate>>>,
    lyrics_mgr_loading: Arc<AtomicBool>,
    lyrics_mgr_custom_buf: String,

    // Clear all data confirm
    clear_confirm_open: bool,
    updater: Option<Arc<crate::update::Updater>>,
    update_install_asked: bool,

    // Long-press context sheet
    context_target: Option<ContextTarget>,

    // Routing for Android SAF JSON picker & backup status
    pub(crate) backup_pick_target: BackupPickTarget,
    pub(crate) backup_status: Option<String>,
}

impl Default for SheetsState {
    fn default() -> Self {
        Self {
            lyrics_fullscreen: false,
            lyrics_fs_hide_controls: false,
            lyrics_fs_hint_until: 0.0,
            lyrics_fs_drag_y: 0.0,
            lyrics_fs_layout: LyricsFsLayout::default(),
            lyrics_fs_long_press: None,
            sheet_drag_id: None,
            sheet_drag_y: 0.0,
            options_track: None,
            options_show_info: false,
            options_show_sleep: false,
            edit_track_id: None,
            edit_track_title: String::new(),
            edit_track_artist: String::new(),
            edit_track_album: String::new(),
            edit_track_genre: String::new(),
            add_to_playlist_track: None,
            picker_show_create: false,
            picker_new_name: String::new(),
            eq_open: false,
            eq_custom_name: String::new(),
            eq_import_paste_open: false,
            eq_import_paste_buf: String::new(),
            playlist_menu_id: None,
            create_playlist_open: false,
            create_playlist_name: String::new(),
            rename_playlist_id: None,
            rename_playlist_buf: String::new(),
            edit_desc_playlist_id: None,
            edit_desc_buf: String::new(),
            pl_suggestions: Arc::new(Mutex::new(HashMap::new())),
            pl_suggestions_loading: Arc::new(Mutex::new(false)),
            pl_suggestions_auto_requested: HashSet::new(),
            import_playlist_open: false,
            import_phase: ImportPhase::Input,
            import_text: String::new(),
            import_name: String::new(),
            import_parsed: None,
            import_kind: String::new(),
            import_notice: String::new(),
            import_error: String::new(),
            import_progress: Arc::new(Mutex::new((0, 0, 0))),
            import_result: Arc::new(Mutex::new(None)),
            import_running: Arc::new(AtomicBool::new(false)),
            import_cancel: Arc::new(AtomicBool::new(false)),
            import_spotify_pending: Arc::new(Mutex::new(None)),
            import_spotify_busy: Arc::new(AtomicBool::new(false)),
            import_songs_open: false,
            import_songs_drafts: Vec::new(),
            import_songs_pending: Arc::new(Mutex::new(None)),
            import_songs_probing: false,
            stats_open: false,
            stats_selected_day: None,
            health_open: false,
            health_test_result: Arc::new(Mutex::new(None)),
            health_copied_until: 0.0,
            alarm_open: false,
            alarm_draft: None,
            sync_open: false,
            sync_tab_receive: false,
            sync_send_code: String::new(),
            sync_input: String::new(),
            sync_preview: None,
            sync_done: None,
            sync_note: String::new(),
            lyric_card_input: None,
            lyric_card_rgba: Arc::new(Mutex::new(None)),
            lyric_card_tex: None,
            lyric_card_note: String::new(),
            cast_open: false,
            cast_devices: Arc::new(Mutex::new(None)),
            welcome_open: false,
            licenses_open: false,
            licenses_query: String::new(),
            licenses_text: None,
            lyrics_mgr_track: None,
            lyrics_mgr_duration: 0.0,
            lyrics_mgr_tab: 0,
            lyrics_mgr_query: String::new(),
            lyrics_mgr_results: Arc::new(Mutex::new(Vec::new())),
            lyrics_mgr_loading: Arc::new(AtomicBool::new(false)),
            lyrics_mgr_custom_buf: String::new(),
            clear_confirm_open: false,
            updater: None,
            update_install_asked: false,
            context_target: None,
            backup_pick_target: BackupPickTarget::LibraryBackup,
            backup_status: None,
        }
    }
}

pub(crate) fn init_sheets_state(
    welcome_needed: bool,
    lyrics_fs_layout: LyricsFsLayout,
) -> SheetsState {
    SheetsState {
        welcome_open: welcome_needed,
        lyrics_fs_layout,
        ..Default::default()
    }
}

/// Mobile bottom sheet container with dimmed backdrop tap-to-dismiss, drag-pill swipe-down
/// dismiss, 24 dp top corners, IME keyboard lift, and safe-area bottom padding.
#[allow(clippy::too_many_arguments)]
fn show_mobile_bottom_sheet(
    ctx: &egui::Context,
    sheet_id: &str,
    icon: Option<Icon>,
    title: &str,
    subtitle: Option<&str>,
    max_height_frac: f32,
    pal: &ThemePalette,
    insets: SafeAreaInsets,
    drag_state: &mut (Option<String>, f32),
    body: impl FnOnce(&mut Ui, &mut bool),
    footer: Option<&mut dyn FnMut(&mut Ui, &mut bool)>,
) -> bool {
    let screen = ctx.content_rect();
    let mut should_close = false;
    let ime_h = if insets.ime_visible() {
        insets.ime_bottom
    } else {
        0.0
    };
    let top_inset = insets.top.max(24.0);
    let bottom_pad = if ime_h > 0.0 {
        10.0
    } else {
        insets.bottom.max(20.0)
    };
    let usable_h = (screen.height() - top_inset - ime_h - 12.0).max(240.0);
    let sheet_w = screen.width().min(540.0);
    let sheet_x = screen.center().x - sheet_w * 0.5;
    let max_sheet_h = (usable_h * max_height_frac.clamp(0.45, 0.94)).max(220.0);

    let active_drag_y = if drag_state.0.as_deref() == Some(sheet_id) {
        drag_state.1
    } else {
        0.0
    };

    // 1. Full-screen dimmed backdrop
    let mut sheet_rect_out = Rect::NOTHING;
    let backdrop_area = egui::Area::new(Id::new(("mob_sheet_backdrop", sheet_id)))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let bresp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(204));
            bresp
        });

    // 2. Anchored rounded-top bottom sheet panel above nav/IME inset
    let sheet_fill = Color32::from_rgba_unmultiplied(
        pal.surface.r(),
        pal.surface.g(),
        pal.surface.b(),
        pal.surface.a().max(244),
    );
    let footer_reserve = if footer.is_some() { 68.0 } else { 0.0 };
    let header_reserve = if title.is_empty() { 32.0 } else { 94.0 };
    let scroll_max_h = (max_sheet_h - header_reserve - footer_reserve - bottom_pad).max(120.0);

    let panel_area = egui::Area::new(Id::new(("mob_sheet_panel", sheet_id)))
        .order(egui::Order::Foreground)
        .anchor(
            egui::Align2::CENTER_BOTTOM,
            Vec2::new(
                sheet_x + sheet_w * 0.5 - screen.center().x,
                -ime_h + active_drag_y,
            ),
        )
        .show(ctx, |ui| {
            let frame = egui::Frame::NONE
                .fill(sheet_fill)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius {
                    nw: 24,
                    ne: 24,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(egui::Margin {
                    left: 18,
                    right: 18,
                    top: 10,
                    bottom: bottom_pad.round() as i8,
                });

            let fresp = frame.show(ui, |ui| {
                ui.set_width((sheet_w - 36.0).max(240.0));

                // Top drag-pill handle + swipe-down gesture zone
                let (pill_r, pill_resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 20.0),
                    Sense::click_and_drag(),
                );
                let pill_alpha = if active_drag_y >= SHEET_DISMISS_DRAG_DP {
                    235
                } else if active_drag_y > 2.0 {
                    180
                } else {
                    105
                };
                paint_drag_pill(ui.painter(), pill_r.center(), pill_alpha);
                if pill_resp.dragged() {
                    drag_state.0 = Some(sheet_id.to_string());
                    drag_state.1 = (drag_state.1 + pill_resp.drag_delta().y).clamp(0.0, 420.0);
                } else if pill_resp.drag_stopped() {
                    let vy = ctx.input(|i| i.pointer.velocity().y);
                    if drag_state.1 >= SHEET_DISMISS_DRAG_DP
                        || (drag_state.1 >= 22.0 && vy >= 380.0)
                    {
                        should_close = true;
                        drag_state.0 = None;
                        drag_state.1 = 0.0;
                    }
                } else if drag_state.0.as_deref() == Some(sheet_id) && drag_state.1 > 0.5 {
                    drag_state.1 *= 0.72;
                    if drag_state.1 < 0.8 {
                        drag_state.0 = None;
                        drag_state.1 = 0.0;
                    } else {
                        ctx.request_repaint();
                    }
                }

                // Header (when title provided)
                if !title.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if let Some(ico) = icon {
                            let (ir, _) =
                                ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            ui.painter()
                                .rect_filled(ir, CornerRadius::same(12), pal.card);
                            ui.painter().rect_stroke(
                                ir,
                                CornerRadius::same(12),
                                Stroke::new(1.0_f32, pal.border),
                                egui::StrokeKind::Inside,
                            );
                            icons::paint(ui.painter(), ico, ir.center(), 20.0, pal.highlight);
                            ui.add_space(8.0);
                        }
                        let meta_w = (ui.available_width() - 48.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(meta_w, 42.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_max_width(meta_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title)
                                            .strong()
                                            .size(18.5)
                                            .color(pal.text_primary),
                                    )
                                    .truncate(),
                                );
                                if let Some(sub) = subtitle {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(sub)
                                                .size(12.0)
                                                .color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                }
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_btn(
                                ui,
                                ("sheet_close", sheet_id),
                                Icon::Close,
                                40.0,
                                18.0,
                                pal.text_secondary,
                                pal.card,
                            )
                            .clicked()
                            {
                                should_close = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                }

                // Scrollable Body
                egui::ScrollArea::vertical()
                    .id_salt(("mob_sheet_scroll", sheet_id))
                    .max_height(scroll_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        body(ui, &mut should_close);
                    });

                // Optional Sticky Footer
                if let Some(footer_fn) = footer {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                    footer_fn(ui, &mut should_close);
                }
            });
            sheet_rect_out = fresp.response.rect;
        });

    // Keep the panel above its own dimmer. egui lifts whichever layer was last
    // tapped, so after one tap outside the dimmer stayed on top of every reopen.
    ctx.move_to_top(backdrop_area.response.layer_id);
    ctx.move_to_top(panel_area.response.layer_id);

    // Backdrop click outside the sheet panel dismisses cleanly.
    if backdrop_area.inner.clicked() {
        let clicked_inside = backdrop_area
            .inner
            .interact_pointer_pos()
            .is_some_and(|p| sheet_rect_out.contains(p));
        if !clicked_inside {
            should_close = true;
        }
    }
    if should_close && drag_state.0.as_deref() == Some(sheet_id) {
        drag_state.0 = None;
        drag_state.1 = 0.0;
    }
    should_close
}

fn default_android_licenses_text() -> String {
    "\
FRF Music — Pure-Rust Native Android Edition (GNU GPL v3)
Copyright © 2026 zaxs
------------------------------------------------------------------------------
egui / emath / epaint
License: MIT OR Apache-2.0
Pure-Rust immediate-mode UI framework.
------------------------------------------------------------------------------
egui_software_backend
License: MIT OR Apache-2.0
Pure-Rust CPU RGBA software rasterizer for egui.
------------------------------------------------------------------------------
symphonia
License: MPL-2.0
Pure-Rust audio decoding (MP3, AAC/M4A, FLAC, ALAC, Ogg Vorbis, WAV).
------------------------------------------------------------------------------
tokio
License: MIT
Asynchronous runtime for Rust networking & background playback tasks.
------------------------------------------------------------------------------
reqwest / rustls / webpki-roots
License: MIT / Apache-2.0 / ISC
Pure-Rust HTTPS client with Mozilla root certificates.
------------------------------------------------------------------------------
serde / serde_json / base64 / flate2
License: MIT OR Apache-2.0
Serialization, backup, FRFPL1 playlist share, and FRFSYNC1 compression.
------------------------------------------------------------------------------
image / ab_glyph
License: MIT OR Apache-2.0
Album cover decoding, animated GIF wallpapers, and 4:5 PNG Lyric Card rendering.
------------------------------------------------------------------------------
boa_engine
License: Unlicense OR MIT
Pure-Rust JavaScript engine for stream URL signature deciphering.
------------------------------------------------------------------------------
jni / libc
License: MIT OR Apache-2.0
Android NDK JNI & AAudio FFI bindings.
------------------------------------------------------------------------------
AndroidX AppCompat / Media / Core SplashScreen
License: Apache-2.0
Android MediaSessionCompat, notification controls, and adaptive splash support.
"
    .to_string()
}

/// Prepends `[mm:ss.xx] ` to the first non-empty unstamped line in `buf` so users can live-sync
/// plain lyrics while listening.
pub(crate) fn stamp_next_unstamped_lrc_line(buf: &mut String, stamp: &str) {
    let mut out = Vec::new();
    let mut stamped = false;
    for line in buf.lines() {
        let trimmed = line.trim_start();
        if !stamped && !trimmed.is_empty() && !trimmed.starts_with('[') {
            out.push(format!("{stamp} {trimmed}"));
            stamped = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !stamped {
        out.push(format!("{stamp} "));
    }
    *buf = out.join("\n");
}

impl MobileApp {
    // -----------------------------------------------------------------------
    // Sheet Openers & State Queries (exact contract from #36)
    // -----------------------------------------------------------------------

    pub(crate) fn has_open_sheet(&self) -> bool {
        self.sheets.welcome_open
            || self.sheets.lyrics_fullscreen
            || self.sheets.lyric_card_input.is_some()
            || self.sheets.lyrics_mgr_track.is_some()
            || self.sheets.edit_track_id.is_some()
            || self.sheets.clear_confirm_open
            || self.update_prompt_showing()
            || self.sheets.licenses_open
            || self.sheets.cast_open
            || self.sheets.alarm_open
            || self.sheets.sync_open
            || self.sheets.health_open
            || self.sheets.stats_open
            || self.sheets.eq_open
            || self.sheets.import_songs_open
            || self.sheets.import_playlist_open
            || self.sheets.create_playlist_open
            || self.sheets.rename_playlist_id.is_some()
            || self.sheets.edit_desc_playlist_id.is_some()
            || self.sheets.playlist_menu_id.is_some()
            || self.sheets.add_to_playlist_track.is_some()
            || self.sheets.options_track.is_some()
            || self.sheets.context_target.is_some()
            || self.player.active_alarm_ringing().is_some()
    }

    pub(crate) fn close_top_sheet(&mut self) -> bool {
        if self.sheets.welcome_open {
            self.player.mark_welcome_done();
            self.sheets.welcome_open = false;
            return true;
        }
        if self.sheets.lyric_card_input.is_some() {
            self.sheets.lyric_card_input = None;
            self.sheets.lyric_card_tex = None;
            *self.sheets.lyric_card_rgba.lock().unwrap() = None;
            return true;
        }
        if self.sheets.lyrics_mgr_track.is_some() {
            self.sheets.lyrics_mgr_track = None;
            return true;
        }
        if self.sheets.edit_track_id.is_some() {
            self.sheets.edit_track_id = None;
            return true;
        }
        if self.update_prompt_showing() {
            if let Some(updater) = &self.sheets.updater {
                updater.put_off();
            }
            return true;
        }
        if self.sheets.clear_confirm_open {
            self.sheets.clear_confirm_open = false;
            return true;
        }
        if self.sheets.licenses_open {
            self.sheets.licenses_open = false;
            return true;
        }
        if self.sheets.cast_open {
            self.sheets.cast_open = false;
            return true;
        }
        if self.sheets.alarm_open {
            self.sheets.alarm_open = false;
            return true;
        }
        if self.sheets.sync_open {
            self.sheets.sync_open = false;
            return true;
        }
        if self.sheets.health_open {
            self.sheets.health_open = false;
            return true;
        }
        if self.sheets.stats_open {
            self.sheets.stats_open = false;
            return true;
        }
        if self.sheets.eq_open {
            self.sheets.eq_open = false;
            return true;
        }
        if self.sheets.import_songs_open {
            self.sheets.import_songs_open = false;
            self.sheets.import_songs_drafts.clear();
            return true;
        }
        if self.sheets.import_playlist_open {
            self.sheets.import_cancel.store(true, Ordering::Relaxed);
            self.sheets.import_playlist_open = false;
            return true;
        }
        if self.sheets.edit_desc_playlist_id.is_some() {
            self.sheets.edit_desc_playlist_id = None;
            return true;
        }
        if self.sheets.rename_playlist_id.is_some() {
            self.sheets.rename_playlist_id = None;
            return true;
        }
        if self.sheets.create_playlist_open {
            self.sheets.create_playlist_open = false;
            return true;
        }
        if self.sheets.playlist_menu_id.is_some() {
            self.sheets.playlist_menu_id = None;
            return true;
        }
        if self.sheets.add_to_playlist_track.is_some() {
            self.sheets.add_to_playlist_track = None;
            self.sheets.picker_show_create = false;
            self.sheets.picker_new_name.clear();
            return true;
        }
        if self.sheets.options_track.is_some() {
            self.sheets.options_track = None;
            self.sheets.options_show_info = false;
            self.sheets.options_show_sleep = false;
            return true;
        }
        if self.sheets.context_target.is_some() {
            self.sheets.context_target = None;
            return true;
        }
        if self.sheets.lyrics_fullscreen {
            self.close_lyrics_fullscreen();
            return true;
        }
        false
    }

    pub(crate) fn open_track_options(
        &mut self,
        track: Track,
        playlist_id: Option<String>,
        show_info: bool,
    ) {
        self.sheets.options_track = Some((track, playlist_id));
        self.sheets.options_show_info = show_info;
        self.sheets.options_show_sleep = false;
        self.platform.haptic("tick");
    }

    pub(crate) fn open_edit_track_sheet(&mut self, track: &Track) {
        self.sheets.edit_track_id = Some(track.id.clone());
        self.sheets.edit_track_title = track.title.clone();
        self.sheets.edit_track_artist = track.artist.clone();
        self.sheets.edit_track_album = track.album.clone();
        self.sheets.edit_track_genre = track.genre.clone().unwrap_or_default();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_add_to_playlist(&mut self, track: Track) {
        self.sheets.add_to_playlist_track = Some(track);
        self.sheets.picker_show_create = false;
        self.sheets.picker_new_name.clear();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_equalizer(&mut self) {
        self.sheets.eq_open = true;
        self.platform.query_output_device();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_playlist_menu(&mut self, playlist_id: String) {
        self.sheets.playlist_menu_id = Some(playlist_id);
        self.platform.haptic("tick");
    }

    pub(crate) fn open_create_playlist_sheet(&mut self) {
        self.sheets.create_playlist_open = true;
        self.sheets.create_playlist_name.clear();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_rename_playlist_sheet(&mut self, playlist_id: String, current_name: String) {
        self.sheets.rename_playlist_id = Some(playlist_id);
        self.sheets.rename_playlist_buf = current_name;
        self.platform.haptic("tick");
    }

    pub(crate) fn open_import_playlist_sheet(&mut self) {
        self.sheets.import_playlist_open = true;
        self.sheets.import_phase = ImportPhase::Input;
        self.sheets.import_text.clear();
        self.sheets.import_name.clear();
        self.sheets.import_parsed = None;
        self.sheets.import_kind.clear();
        self.sheets.import_notice.clear();
        self.sheets.import_error.clear();
        *self.sheets.import_progress.lock().unwrap() = (0, 0, 0);
        *self.sheets.import_result.lock().unwrap() = None;
        *self.sheets.import_spotify_pending.lock().unwrap() = None;
        self.sheets.import_cancel.store(false, Ordering::Relaxed);
        self.sheets.import_running.store(false, Ordering::Relaxed);
        self.sheets.import_spotify_busy.store(false, Ordering::Relaxed);
        self.platform.haptic("tick");
    }

    pub(crate) fn open_import_songs_sheet(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let was_open = self.sheets.import_songs_open;
        self.sheets.import_songs_open = true;
        if !was_open {
            self.sheets.import_songs_drafts.clear();
        }
        *self.sheets.import_songs_pending.lock().unwrap() = None;
        if paths.is_empty() {
            self.sheets.import_songs_probing = false;
            return;
        }
        self.sheets.import_songs_probing = true;
        let p = self.player.clone();
        let pending = self.sheets.import_songs_pending.clone();
        let egui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let expanded = crate::effects::collect_audio_files_recursive(&paths);
            let target = if expanded.is_empty() { paths } else { expanded };
            let drafts = p.probe_import_drafts(target);
            *pending.lock().unwrap() = Some(drafts);
            egui_ctx.request_repaint();
        });
    }

    pub(crate) fn open_cast_sheet(&mut self) {
        self.sheets.cast_open = true;
        *self.sheets.cast_devices.lock().unwrap() = None;
        self.player
            .discover_cast_devices(self.sheets.cast_devices.clone());
        self.platform.haptic("tick");
    }

    pub(crate) fn open_lyric_card_sheet(&mut self, ctx: &egui::Context, input: LyricCardInput) {
        self.sheets.lyric_card_note.clear();
        self.sheets.lyric_card_tex = None;
        *self.sheets.lyric_card_rgba.lock().unwrap() = None;
        self.sheets.lyric_card_input = Some(input.clone());

        let out_arc = self.sheets.lyric_card_rgba.clone();
        let client = self.covers.client().clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let cover_bytes = match input.cover_url.as_deref() {
                Some(u) if !u.is_empty() => fetch_raw_bytes(&client, u).await,
                _ => None,
            };
            let rendered = tokio::task::spawn_blocking(move || {
                render_lyric_card_rgba(&input, cover_bytes.as_deref())
            })
            .await
            .unwrap_or_else(|e| Err(format!("Card render failed: {e}")));
            *out_arc.lock().unwrap() = Some(rendered);
            egui_ctx.request_repaint();
        });
        self.platform.haptic("tick");
    }

    pub(crate) fn open_lyrics_manager_sheet(
        &mut self,
        ctx: &egui::Context,
        track: &Track,
        live_duration: f64,
    ) {
        let (clean_t, _) = crate::lyrics::clean_song_title(&track.title);
        let default_q = if track.artist.trim().is_empty()
            || track.artist.eq_ignore_ascii_case("Unknown Artist")
        {
            clean_t
        } else {
            format!("{} {}", track.artist.trim(), clean_t)
        };
        self.sheets.lyrics_mgr_track = Some(track.clone());
        self.sheets.lyrics_mgr_duration = live_duration;
        self.sheets.lyrics_mgr_tab = 0;
        self.sheets.lyrics_mgr_query = default_q.clone();
        let current_text = {
            let st = self.lyrics_state.lock().unwrap();
            if st.track_id == track.id && !st.lines.is_empty() {
                serialize_lines_to_lrc(&st.lines)
            } else {
                String::new()
            }
        };
        self.sheets.lyrics_mgr_custom_buf = current_text;
        self.trigger_lyrics_candidates_search(ctx, &default_q, live_duration);
        self.platform.haptic("tick");
    }

    pub(crate) fn open_context_sheet(&mut self, target: ContextTarget) {
        self.sheets.context_target = Some(target);
        self.platform.haptic("heavy");
    }

    pub(crate) fn open_alarm_sheet(&mut self) {
        self.sheets.alarm_draft = Some(self.player.alarm_config());
        self.sheets.alarm_open = true;
        self.platform.query_alarm_state();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_stats_sheet(&mut self) {
        self.sheets.stats_open = true;
        self.sheets.stats_selected_day = None;
        self.platform.haptic("tick");
    }

    pub(crate) fn open_health_sheet(&mut self) {
        self.sheets.health_open = true;
        self.platform.query_output_device();
        self.platform.haptic("tick");
    }

    pub(crate) fn open_sync_sheet(&mut self) {
        self.sheets.sync_tab_receive = false;
        self.sheets.sync_note.clear();
        self.sheets.sync_input.clear();
        self.sheets.sync_preview = None;
        self.sheets.sync_done = None;
        self.sheets.sync_send_code = self.player.export_sync_code().unwrap_or_default();
        self.sheets.sync_open = true;
        self.platform.haptic("tick");
    }

    pub(crate) fn open_licenses_sheet(&mut self) {
        if self.sheets.licenses_text.is_none() {
            self.sheets.licenses_text = Some(default_android_licenses_text());
        }
        self.sheets.licenses_open = true;
        self.platform.haptic("tick");
    }

    pub(crate) fn open_welcome_screen(&mut self) {
        self.sheets.welcome_open = true;
    }

    pub(crate) fn open_clear_all_confirm(&mut self) {
        self.sheets.clear_confirm_open = true;
        self.platform.haptic("heavy");
    }

    // -----------------------------------------------------------------------
    // Playlist Suggestions (used by PlaylistDetailView in ui_views.rs)
    // -----------------------------------------------------------------------

    pub(crate) fn fetch_playlist_suggestions(
        &mut self,
        pid: &str,
        tracks: &[Track],
        ctx: &egui::Context,
    ) {
        if self.player.offline_only() {
            return;
        }
        let seed_vid = tracks
            .iter()
            .filter_map(|t| t.youtube_id.clone())
            .next();
        let Some(vid) = seed_vid else {
            return;
        };
        if *self.sheets.pl_suggestions_loading.lock().unwrap() {
            return;
        }
        *self.sheets.pl_suggestions_loading.lock().unwrap() = true;
        let existing_ids: HashSet<String> = tracks.iter().map(|t| t.id.clone()).collect();
        let p = self.player.clone();
        let map_arc = self.sheets.pl_suggestions.clone();
        let ld = self.sheets.pl_suggestions_loading.clone();
        let pid_c = pid.to_string();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let related = p.youtube.similar_songs(&vid).await;
            let filtered: Vec<Track> = related
                .into_iter()
                .filter(|t| !existing_ids.contains(&t.id))
                .take(10)
                .collect();
            map_arc.lock().unwrap().insert(pid_c, filtered);
            *ld.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    pub(crate) fn playlist_suggestions_snapshot(&self, pid: &str) -> (Option<Vec<Track>>, bool) {
        let items = self.sheets.pl_suggestions.lock().unwrap().get(pid).cloned();
        let loading = *self.sheets.pl_suggestions_loading.lock().unwrap();
        (items, loading)
    }

    pub(crate) fn maybe_auto_fetch_playlist_suggestions(
        &mut self,
        pid: &str,
        tracks: &[Track],
        ctx: &egui::Context,
    ) {
        if self.player.offline_only() {
            return;
        }
        if self.sheets.pl_suggestions_auto_requested.insert(pid.to_string()) {
            self.fetch_playlist_suggestions(pid, tracks, ctx);
        }
    }

    // -----------------------------------------------------------------------
    // Android Platform Event Handling for Sheets & Pickers
    // -----------------------------------------------------------------------

    pub(crate) fn handle_sheet_platform_event(
        &mut self,
        ev: &PlatformEvent,
        ctx: &egui::Context,
        now_s: f64,
    ) -> bool {
        match ev {
            PlatformEvent::PickedAudioFiles(files) => {
                if !files.is_empty() {
                    let paths: Vec<PathBuf> =
                        files.iter().map(|f| PathBuf::from(&f.path)).collect();
                    self.open_import_songs_sheet(paths, ctx);
                }
                true
            }
            PlatformEvent::DeviceAudioScanned(files) => {
                if files.is_empty() {
                    self.show_toast("No audio files found on device.", now_s);
                } else {
                    let paths: Vec<PathBuf> =
                        files.iter().map(|f| PathBuf::from(&f.path)).collect();
                    self.open_import_songs_sheet(paths, ctx);
                }
                true
            }
            PlatformEvent::PickedImage {
                purpose,
                target_id,
                path,
            } => {
                if path.is_empty() {
                    return true;
                }
                self.covers.evict(path);
                match purpose.as_str() {
                    "wallpaper" => {
                        let old = self.player.cached_snapshot().settings.background_image.clone();
                        if let Some(o) = old {
                            self.covers.evict(&o);
                        }
                        let p = path.clone();
                        self.player
                            .update_settings_with(|s| s.background_image = Some(p));
                        self.show_toast("Background wallpaper updated.", now_s);
                    }
                    "profile_avatar" => {
                        let old = self.player.cached_snapshot().settings.profile_avatar.clone();
                        if let Some(o) = old {
                            self.covers.evict(&o);
                        }
                        let p = path.clone();
                        self.player
                            .update_settings_with(|s| s.profile_avatar = Some(p));
                        self.show_toast("Profile picture updated.", now_s);
                    }
                    "track_cover" => {
                        if let Some(old) = self
                            .player
                            .set_track_cover(target_id, Some(path.clone()))
                        {
                            self.covers.evict(&old);
                        }
                        self.show_toast("Track artwork updated.", now_s);
                    }
                    "playlist_cover" => {
                        if let Some(old) = self
                            .player
                            .set_playlist_cover(target_id, Some(path.clone()))
                        {
                            self.covers.evict(&old);
                        }
                        self.show_toast("Playlist artwork updated.", now_s);
                    }
                    "import_cover_all" => {
                        for dr in &mut self.sheets.import_songs_drafts {
                            dr.custom_cover = Some(path.clone());
                        }
                        self.show_toast("Applied cover art to all imported songs.", now_s);
                    }
                    "import_cover_idx" => {
                        if let Ok(idx) = target_id.parse::<usize>() {
                            if let Some(dr) = self.sheets.import_songs_drafts.get_mut(idx) {
                                dr.custom_cover = Some(path.clone());
                            }
                        }
                    }
                    _ => {}
                }
                true
            }
            PlatformEvent::PickedBackupJson(raw) => {
                if raw.trim().is_empty() {
                    return true;
                }
                match self.sheets.backup_pick_target {
                    BackupPickTarget::LibraryBackup => match self.player.import_backup_json(raw) {
                        Ok(n) => {
                            let msg = format!("Restored {n} library/playlist entries.");
                            self.sheets.backup_status = Some(msg.clone());
                            self.show_toast(msg, now_s);
                        }
                        Err(e) => {
                            let msg = format!("Restore failed: {e}");
                            self.sheets.backup_status = Some(msg.clone());
                            self.show_toast(msg, now_s);
                        }
                    },
                    BackupPickTarget::EqPresets => {
                        match self.player.import_custom_eq_presets_json(raw) {
                            Ok(n) => {
                                self.show_toast(format!("Imported {n} custom EQ preset(s)."), now_s);
                            }
                            Err(e) => {
                                self.show_toast(format!("EQ import failed: {e}"), now_s);
                            }
                        }
                    }
                    BackupPickTarget::DeviceSync => {
                        self.sheets.sync_tab_receive = true;
                        self.sheets.sync_input = raw.clone();
                        match self.player.import_sync_input(raw, false) {
                            Ok(sum) => {
                                self.sheets.sync_preview = Some(sum);
                                self.sheets.sync_note =
                                    "Sync file loaded. Tap Merge to combine with this device."
                                        .into();
                            }
                            Err(e) => {
                                self.sheets.sync_preview = None;
                                self.sheets.sync_note = e;
                            }
                        }
                    }
                    BackupPickTarget::ImportPlaylist => {
                        self.sheets.import_text = raw.clone();
                        self.analyse_import_playlist_input(ctx);
                    }
                }
                true
            }
            PlatformEvent::BackupSaved { ok, message } => {
                let msg = if message.is_empty() {
                    if *ok {
                        "File saved successfully.".to_string()
                    } else {
                        "Could not save file.".to_string()
                    }
                } else {
                    message.clone()
                };
                self.sheets.backup_status = Some(msg.clone());
                if self.sheets.sync_open {
                    self.sheets.sync_note = msg.clone();
                }
                self.show_toast(msg, now_s);
                true
            }
            PlatformEvent::PickedLrcFile { track_id: _, text } => {
                if !text.trim().is_empty() {
                    self.sheets.lyrics_mgr_custom_buf = text.clone();
                    self.sheets.lyrics_mgr_tab = 1;
                    self.show_toast("Loaded .lrc file into editor.", now_s);
                }
                true
            }
            PlatformEvent::ClipboardText { request_id, text } => {
                match request_id.as_str() {
                    "sync_paste" => {
                        self.sheets.sync_input = text.clone();
                        match self.player.import_sync_input(text, false) {
                            Ok(sum) => {
                                self.sheets.sync_preview = Some(sum);
                                self.sheets.sync_note.clear();
                            }
                            Err(e) => {
                                self.sheets.sync_preview = None;
                                self.sheets.sync_note = e;
                            }
                        }
                    }
                    "import_playlist_paste" => {
                        self.sheets.import_text = text.clone();
                    }
                    "eq_json_paste" => {
                        self.sheets.eq_import_paste_buf = text.clone();
                        self.sheets.eq_import_paste_open = true;
                    }
                    "lyrics_lrc_paste" => {
                        self.sheets.lyrics_mgr_custom_buf = text.clone();
                        self.sheets.lyrics_mgr_tab = 1;
                    }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }

    // -----------------------------------------------------------------------
    // Master Sheet & Overlay Render Pass (exact contract from #36)
    // -----------------------------------------------------------------------

    pub(crate) fn render_all_sheets(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        self.draw_context_sheet(ctx, snap, pal, insets, now_s);
        self.draw_track_options_sheet(ctx, snap, pal, insets, now_s);
        self.draw_add_to_playlist_sheet(ctx, snap, pal, insets, now_s);
        self.draw_playlist_menu_sheet(ctx, snap, pal, insets, now_s);
        self.draw_create_playlist_sheet(ctx, pal, insets, now_s);
        self.draw_rename_playlist_sheet(ctx, pal, insets, now_s);
        self.draw_edit_playlist_desc_sheet(ctx, pal, insets, now_s);
        self.draw_edit_track_sheet(ctx, pal, insets, now_s);
        self.draw_equalizer_sheet(ctx, snap, pal, insets, now_s);
        self.draw_import_playlist_sheet(ctx, pal, insets, now_s);
        self.draw_import_songs_sheet(ctx, pal, insets, now_s);
        self.draw_listening_stats_sheet(ctx, pal, insets, now_s);
        self.draw_playback_health_sheet(ctx, snap, pal, insets, now_s);
        self.draw_alarm_sheet(ctx, snap, pal, insets);
        self.draw_device_sync_sheet(ctx, snap, pal, insets, now_s);
        self.draw_cast_sheet(ctx, snap, pal, insets, now_s);
        self.draw_licenses_sheet(ctx, pal, insets);
        self.draw_clear_all_confirm_sheet(ctx, pal, insets, now_s);
        self.draw_update_sheet(ctx, pal, insets);
        self.draw_lyrics_manager_sheet(ctx, pal, insets, now_s);
        self.draw_lyric_card_sheet(ctx, pal, insets, now_s);
        self.draw_welcome_screen(ctx, snap, pal, insets);
        self.draw_alarm_ringing_overlay(ctx, pal);
    }

    // -----------------------------------------------------------------------
    // 1. Long-Press ContextSheet
    // -----------------------------------------------------------------------

    fn draw_context_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(target) = self.sheets.context_target.clone() else {
            return;
        };
        let (title, sub, ico) = match &target {
            ContextTarget::Track { track, .. } => {
                (track.title.clone(), track.artist.clone(), Icon::Play)
            }
            ContextTarget::Playlist(pid) => {
                let name = snap
                    .playlists
                    .iter()
                    .find(|p| p.id == *pid)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Playlist".into());
                (name, "Playlist actions".into(), Icon::ListMusic)
            }
            ContextTarget::QueueItem { idx, track } => (
                track.title.clone(),
                format!("Queue position #{} · {}", idx + 1, track.artist),
                Icon::ListMusic,
            ),
            ContextTarget::RecentSearchItem(item) => {
                let item_title = item
                    .artist_name
                    .clone()
                    .or_else(|| item.track.as_ref().map(|t| t.title.clone()))
                    .unwrap_or_else(|| "Recent item".into());
                let item_sub = if item.kind == "artist" {
                    "Artist".into()
                } else {
                    item.track
                        .as_ref()
                        .map(|t| t.artist.clone())
                        .unwrap_or_default()
                };
                (item_title, item_sub, Icon::History)
            }
        };

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut next_open_options: Option<(Track, Option<String>)> = None;
        let mut next_open_pl_picker: Option<Track> = None;
        let mut next_edit_track: Option<Track> = None;
        let mut next_open_pl_menu: Option<String> = None;
        let mut next_open_artist: Option<String> = None;

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "context_sheet",
            Some(ico),
            &title,
            Some(&sub),
            0.78,
            pal,
            insets,
            &mut drag,
            |ui, close| match &target {
                ContextTarget::Track {
                    track,
                    list,
                    idx,
                    playlist_id,
                } => {
                    let is_fav = snap.favorites.iter().any(|id| id == &track.id);
                    let is_dl = snap.downloads.iter().any(|id| id == &track.id);
                    if sheet_menu_row(ui, "ctx_play", Icon::Play, "Play now", false, pal).clicked()
                    {
                        if !list.is_empty() && *idx < list.len() {
                            self.player.play_queue(list.clone(), *idx);
                        } else {
                            self.player
                                .play_with_radio(track.clone(), vec![track.clone()]);
                        }
                        *close = true;
                    }
                    if sheet_menu_row(ui, "ctx_next", Icon::SkipForward, "Play next", false, pal)
                        .clicked()
                    {
                        self.player.play_next(track.clone());
                        self.show_toast("Will play next", now_s);
                        *close = true;
                    }
                    if sheet_menu_row(ui, "ctx_q", Icon::Plus, "Add to queue", false, pal).clicked()
                    {
                        self.player.add_to_queue(track.clone());
                        self.show_toast("Added to queue", now_s);
                        *close = true;
                    }
                    if track.youtube_id.is_some()
                        && sheet_menu_row(
                            ui,
                            "ctx_radio",
                            Icon::Radio,
                            "Start song radio",
                            false,
                            pal,
                        )
                        .clicked()
                    {
                        self.player.start_radio(track.clone());
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_fav",
                        Icon::Heart { filled: is_fav },
                        if is_fav {
                            "Remove from Liked"
                        } else {
                            "Like song"
                        },
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        self.player.toggle_favorite(track);
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_pl",
                        Icon::ListPlus,
                        "Add to playlist",
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        next_open_pl_picker = Some(track.clone());
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_dl",
                        if is_dl { Icon::Check } else { Icon::Download },
                        if is_dl {
                            "Remove offline download"
                        } else {
                            "Download for offline"
                        },
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        if is_dl {
                            self.player.remove_download(&track.id);
                        } else {
                            self.player.download_track(track.clone());
                        }
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_art",
                        Icon::User,
                        &format!("View Artist ({})", track.artist),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        next_open_artist = Some(track.artist.clone());
                        *close = true;
                    }
                    if sheet_menu_row(ui, "ctx_edit", Icon::Edit, "Edit track info", false, pal)
                        .clicked()
                    {
                        next_edit_track = Some(track.clone());
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_more",
                        Icon::MoreVertical,
                        "All track options & details",
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        next_open_options = Some((track.clone(), playlist_id.clone()));
                        *close = true;
                    }
                    if let Some(ref pid) = playlist_id {
                        if sheet_menu_row(
                            ui,
                            "ctx_rm_pl",
                            Icon::Trash,
                            "Remove from playlist",
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            self.player.remove_track_from_playlist(pid, &track.id);
                            *close = true;
                        }
                    }
                }
                ContextTarget::Playlist(pid) => {
                    if let Some(pl) = snap.playlists.iter().find(|p| p.id == *pid).cloned() {
                        let songs: Vec<Track> = pl
                            .track_ids
                            .iter()
                            .filter_map(|id| snap.track_store.get(id).cloned())
                            .collect();
                        if sheet_menu_row(
                            ui,
                            "ctx_pl_open",
                            Icon::ListMusic,
                            "Open playlist",
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            self.open_playlist_collection(&pl.id);
                            *close = true;
                        }
                        if !songs.is_empty()
                            && sheet_menu_row(ui, "ctx_pl_play", Icon::Play, "Play", false, pal)
                                .clicked()
                        {
                            self.player.play_queue(songs.clone(), 0);
                            *close = true;
                        }
                        if !songs.is_empty()
                            && sheet_menu_row(
                                ui,
                                "ctx_pl_shuf",
                                Icon::Shuffle,
                                "Shuffle",
                                false,
                                pal,
                            )
                            .clicked()
                        {
                            if !snap.is_shuffle {
                                self.player.toggle_shuffle();
                            }
                            self.player.play_queue(songs.clone(), 0);
                            *close = true;
                        }
                        if sheet_menu_row(
                            ui,
                            "ctx_pl_all",
                            Icon::MoreVertical,
                            "Playlist options & export...",
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            next_open_pl_menu = Some(pl.id.clone());
                            *close = true;
                        }
                    }
                }
                ContextTarget::QueueItem { idx, track } => {
                    if sheet_menu_row(ui, "ctx_q_play", Icon::Play, "Play now", false, pal)
                        .clicked()
                    {
                        self.player.play_queue(snap.queue.clone(), *idx);
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_q_pl",
                        Icon::ListPlus,
                        "Add to playlist",
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        next_open_pl_picker = Some(track.clone());
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_q_opts",
                        Icon::MoreVertical,
                        "Track options & details",
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        next_open_options = Some((track.clone(), None));
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_q_rm",
                        Icon::Trash,
                        "Remove from queue",
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        self.player.remove_from_queue(*idx);
                        *close = true;
                    }
                }
                ContextTarget::RecentSearchItem(item) => {
                    if sheet_menu_row(ui, "ctx_rs_open", Icon::Play, "Open", false, pal).clicked() {
                        self.open_recent_search_item(item, ctx);
                        *close = true;
                    }
                    if sheet_menu_row(
                        ui,
                        "ctx_rs_rm",
                        Icon::Trash,
                        "Remove from recently opened",
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        self.remove_recent_search_item(&item.key());
                        *close = true;
                    }
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.context_target = None;
        }
        if let Some((t, pid)) = next_open_options {
            self.open_track_options(t, pid, false);
        }
        if let Some(t) = next_open_pl_picker {
            self.open_add_to_playlist(t);
        }
        if let Some(t) = next_edit_track {
            self.open_edit_track_sheet(&t);
        }
        if let Some(pid) = next_open_pl_menu {
            self.open_playlist_menu(pid);
        }
        if let Some(artist) = next_open_artist {
            self.expanded_player = false;
            self.open_artist(&artist, ctx);
        }
    }

    // -----------------------------------------------------------------------
    // 2. TrackOptionsSheet (rich Song Details + Disk Path/Share/Copy ID + Sleep Timer)
    // -----------------------------------------------------------------------

    fn draw_track_options_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some((opt_track, opt_pid)) = self.sheets.options_track.clone() else {
            return;
        };
        let is_fav = snap.favorites.iter().any(|id| id == &opt_track.id);
        let is_dl = snap.downloads.iter().any(|id| id == &opt_track.id);

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut next_pl_picker = false;
        let mut next_edit = false;
        let mut next_open_artist = false;
        let mut next_open_album = false;

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "track_options_sheet",
            None,
            "",
            None,
            0.88,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                // Custom Track Header (48dp cover | Title & "Song, Artist" | Info (i) & Download)
                ui.horizontal(|ui| {
                    let tex = opt_track
                        .cover_url
                        .as_deref()
                        .and_then(|u| self.covers.get(ctx, u))
                        .map(|(t, _)| t);
                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                    paint_rounded_cover(
                        ui.painter(),
                        cr,
                        10.0,
                        tex.as_ref(),
                        pal.card,
                        pal.text_secondary,
                    );
                    ui.add_space(10.0);

                    let meta_w = (ui.available_width() - 96.0).max(110.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(meta_w, 48.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.set_max_width(meta_w);
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&opt_track.title)
                                        .strong()
                                        .size(16.0)
                                        .color(pal.text_primary),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Song, {}", opt_track.artist))
                                        .size(13.0)
                                        .color(pal.text_secondary),
                                )
                                .truncate(),
                            );
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_circle_btn(
                            ui,
                            "opt_hdr_dl",
                            if is_dl { Icon::Check } else { Icon::Download },
                            40.0,
                            18.0,
                            pal.card,
                            if is_dl {
                                pal.highlight
                            } else {
                                pal.text_primary
                            },
                        )
                        .clicked()
                        {
                            if is_dl {
                                self.player.remove_download(&opt_track.id);
                                self.show_toast("Removed offline download.", now_s);
                            } else {
                                self.player.download_track(opt_track.clone());
                                self.show_toast("Downloading for offline playback...", now_s);
                            }
                            self.platform.haptic("click");
                        }
                        ui.add_space(6.0);
                        if icon_circle_btn(
                            ui,
                            "opt_hdr_info",
                            Icon::Info,
                            40.0,
                            18.0,
                            if self.sheets.options_show_info {
                                pal.highlight
                            } else {
                                pal.card
                            },
                            if self.sheets.options_show_info {
                                pal.text_inverse
                            } else {
                                pal.text_primary
                            },
                        )
                        .clicked()
                        {
                            self.sheets.options_show_info = !self.sheets.options_show_info;
                            self.platform.haptic("tick");
                        }
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                // Rich Song Details Card (toggled via Info button or row)
                if self.sheets.options_show_info {
                    self.draw_rich_song_details_card(ui, ctx, snap, pal, &opt_track, now_s);
                    ui.add_space(10.0);
                }

                // Menu items (touch-friendly 50 dp rows matching TrackOptionsMenuModal.tsx + PC parity)
                if sheet_menu_row(ui, "opt_play", Icon::Play, "Play now", false, pal).clicked() {
                    self.player
                        .play_with_radio(opt_track.clone(), vec![opt_track.clone()]);
                    *close = true;
                }
                if opt_track.youtube_id.is_some()
                    && sheet_menu_row(ui, "opt_radio", Icon::Radio, "Start radio", false, pal)
                        .clicked()
                {
                    self.player.start_radio(opt_track.clone());
                    *close = true;
                }
                if sheet_menu_row(ui, "opt_pnext", Icon::SkipForward, "Play next", false, pal)
                    .clicked()
                {
                    self.player.play_next(opt_track.clone());
                    self.show_toast("Will play next.", now_s);
                    *close = true;
                }
                if sheet_menu_row(ui, "opt_addq", Icon::Plus, "Add to queue", false, pal).clicked()
                {
                    self.player.add_to_queue(opt_track.clone());
                    self.show_toast("Added to queue.", now_s);
                    *close = true;
                }
                if sheet_menu_row(
                    ui,
                    "opt_pl",
                    Icon::ListPlus,
                    "Add to playlist",
                    false,
                    pal,
                )
                .clicked()
                {
                    next_pl_picker = true;
                    *close = true;
                }
                if sheet_menu_row(
                    ui,
                    "opt_artist",
                    Icon::User,
                    &format!("View Artist ({})", opt_track.artist),
                    false,
                    pal,
                )
                .clicked()
                {
                    next_open_artist = true;
                    *close = true;
                }
                if !opt_track.album.trim().is_empty()
                    && opt_track.album != "YouTube Music"
                    && opt_track.album != "Local Files"
                    && sheet_menu_row(
                        ui,
                        "opt_album",
                        Icon::Disc,
                        &format!("Go to album ({})", opt_track.album),
                        false,
                        pal,
                    )
                    .clicked()
                {
                    next_open_album = true;
                    *close = true;
                }

                let yt_url = if let Some(ref yt) = opt_track.youtube_id {
                    format!("https://www.youtube.com/watch?v={yt}")
                } else {
                    format!(
                        "https://www.youtube.com/results?search_query={}",
                        format!("{} {}", opt_track.artist, opt_track.title).replace(' ', "+")
                    )
                };
                if sheet_action_row_right(
                    ui,
                    "opt_open_yt",
                    Icon::Play,
                    "Open in YouTube / Browser",
                    Some("↗"),
                    false,
                    pal,
                )
                .clicked()
                {
                    self.platform.open_url(&yt_url);
                    *close = true;
                }

                if sheet_action_row_right(ui, "opt_cast", Icon::Cast, "Play on TV / speaker", None, false, pal).clicked() {
                    self.open_cast_sheet();
                    *close = true;
                }

                // Sleep Timer expandable row
                let sleep_hint = snap
                    .sleep_label
                    .clone()
                    .unwrap_or_else(|| "Off".to_string());
                if sheet_action_row_right(
                    ui,
                    "opt_sleep",
                    Icon::Timer,
                    "Sleep Timer",
                    Some(&sleep_hint),
                    false,
                    pal,
                )
                .clicked()
                {
                    self.sheets.options_show_sleep = !self.sheets.options_show_sleep;
                    self.platform.haptic("tick");
                }
                if self.sheets.options_show_sleep {
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                                for (mins, lbl) in [
                                    (0, "Off"),
                                    (15, "15 min"),
                                    (30, "30 min"),
                                    (45, "45 min"),
                                    (60, "60 min"),
                                    (-1, "End of this song"),
                                ] {
                                    let active = snap.settings.sleep_timer_minutes == mins;
                                    if pill_btn(ui, lbl, active, pal).clicked() {
                                        self.player.set_sleep_timer(mins);
                                        self.platform.haptic("click");
                                        self.show_toast(
                                            if mins == 0 {
                                                "Sleep timer off".to_string()
                                            } else if mins == -1 {
                                                "Sleep timer: end of this song".to_string()
                                            } else {
                                                format!("Sleep timer set: {mins} min")
                                            },
                                            now_s,
                                        );
                                        self.sheets.options_show_sleep = false;
                                    }
                                }
                            });
                        });
                    ui.add_space(4.0);
                }

                if sheet_menu_row(
                    ui,
                    "opt_share",
                    Icon::Share,
                    "Share this song",
                    false,
                    pal,
                )
                .clicked()
                {
                    let share_url = opt_track
                        .youtube_id
                        .as_deref()
                        .map(|id| format!("https://www.youtube.com/watch?v={id}"))
                        .unwrap_or_else(|| opt_track.url.clone());
                    let body_txt = format!(
                        "Listen to \"{}\" by {} on FRF Music: {share_url}",
                        opt_track.title, opt_track.artist
                    );
                    self.platform.share_text(&opt_track.title, &body_txt);
                    self.copy_text_android(ctx, &body_txt);
                    *close = true;
                }

                if sheet_menu_row(ui, "opt_edit", Icon::Edit, "Edit track info", false, pal)
                    .clicked()
                {
                    next_edit = true;
                    *close = true;
                }

                if sheet_menu_row(
                    ui,
                    "opt_pic",
                    Icon::ImagePlus,
                    "Change picture",
                    false,
                    pal,
                )
                .clicked()
                {
                    self.platform.pick_image("track_cover", &opt_track.id);
                    *close = true;
                }
                if self.player.has_custom_track_cover(&opt_track.id)
                    && sheet_menu_row(
                        ui,
                        "opt_pic_rst",
                        Icon::Refresh,
                        "Use original picture",
                        false,
                        pal,
                    )
                    .clicked()
                {
                    if let Some(ref old) = opt_track.cover_url {
                        self.covers.evict(old);
                    }
                    self.player.set_track_cover(&opt_track.id, None);
                    self.show_toast("Restored original picture.", now_s);
                    *close = true;
                }

                if sheet_menu_row(
                    ui,
                    "opt_fav",
                    Icon::Heart { filled: is_fav },
                    if is_fav {
                        "Remove from Liked"
                    } else {
                        "Like song"
                    },
                    false,
                    pal,
                )
                .clicked()
                {
                    self.player.toggle_favorite(&opt_track);
                    *close = true;
                }

                if sheet_menu_row(
                    ui,
                    "opt_info_row",
                    Icon::Info,
                    if self.sheets.options_show_info {
                        "Hide song details"
                    } else {
                        "Song details"
                    },
                    false,
                    pal,
                )
                .clicked()
                {
                    self.sheets.options_show_info = !self.sheets.options_show_info;
                    self.platform.haptic("tick");
                }

                if let Some(ref pid) = opt_pid {
                    if sheet_menu_row(
                        ui,
                        "opt_rm_pl",
                        Icon::Trash,
                        "Remove from playlist",
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        self.player.remove_track_from_playlist(pid, &opt_track.id);
                        self.show_toast("Removed from playlist.", now_s);
                        *close = true;
                    }
                }
                if snap.tracks.iter().any(|t| t.id == opt_track.id)
                    && sheet_menu_row(
                        ui,
                        "opt_rm_lib",
                        Icon::Trash,
                        "Remove from library",
                        true,
                        pal,
                    )
                    .clicked()
                {
                    self.player.remove_track_from_library(&opt_track.id);
                    self.show_toast("Removed song from library.", now_s);
                    *close = true;
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.options_track = None;
            self.sheets.options_show_info = false;
            self.sheets.options_show_sleep = false;
        }
        if next_pl_picker {
            self.open_add_to_playlist(opt_track.clone());
        }
        if next_edit {
            self.open_edit_track_sheet(&opt_track);
        }
        if next_open_artist {
            self.expanded_player = false;
            self.open_artist(&opt_track.artist, ctx);
        }
        if next_open_album {
            self.expanded_player = false;
            self.open_album_collection(&opt_track.album, snap);
            self.go_nav_tab(NavTab::Library);
        }
    }

    fn draw_rich_song_details_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        track: &Track,
        now_s: f64,
    ) {
        let is_cur = snap
            .current_track
            .as_ref()
            .is_some_and(|c| c.id == track.id);
        let plays = snap.play_counts.get(&track.id).copied().unwrap_or(0);
        let disk_path = self.player.track_disk_path(track);
        let disk_sz = self.player.track_disk_size_bytes(track);
        let active_info = if is_cur {
            self.player.current_stream_info()
        } else {
            None
        };
        let active_src = if is_cur {
            self.player.current_stream_source()
        } else {
            None
        };
        let src_desc = if let Some(ref s) = active_src {
            match disk_sz {
                Some(sz) => format!("{s} ({})", format_file_size(sz)),
                None => s.clone(),
            }
        } else if track.is_local.unwrap_or(false) {
            match disk_sz {
                Some(sz) => format!("Local File ({})", format_file_size(sz)),
                None => "Local File".into(),
            }
        } else if snap.downloads.iter().any(|id| id == &track.id) {
            match disk_sz {
                Some(sz) => format!("Downloaded Offline ({})", format_file_size(sz)),
                None => "Downloaded Offline".into(),
            }
        } else if track.youtube_id.is_some() {
            "YouTube Stream".into()
        } else {
            "Remote Stream".into()
        };

        egui::Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("SONG DETAILS")
                        .size(11.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Title: {}", track.title))
                        .size(13.0)
                        .color(pal.text_primary),
                );
                ui.label(
                    RichText::new(format!("Artist: {}", track.artist))
                        .size(13.0)
                        .color(pal.text_primary),
                );
                if !track.album.trim().is_empty() {
                    ui.label(
                        RichText::new(format!("Album: {}", track.album))
                            .size(13.0)
                            .color(pal.text_primary),
                    );
                }
                if let Some(ref g) = track.genre {
                    if !g.trim().is_empty() {
                        ui.label(
                            RichText::new(format!("Genre: {g}"))
                                .size(13.0)
                                .color(pal.text_primary),
                        );
                    }
                }
                ui.label(
                    RichText::new(format!(
                        "Duration: {} · Played {plays}×",
                        format_time(track.duration)
                    ))
                    .size(13.0)
                    .color(pal.text_primary),
                );
                ui.label(
                    RichText::new(format!("Source: {src_desc}"))
                        .size(13.0)
                        .strong()
                        .color(pal.highlight),
                );
                if let Some(ref info) = active_info {
                    let detail = info.detail_line();
                    if !detail.is_empty() {
                        ui.label(
                            RichText::new(format!("Audio: {detail}"))
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                    }
                }
                if let Some(ref path_str) = disk_path {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Disk Path: {path_str}"))
                                .size(11.5)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                }
                ui.label(
                    RichText::new(format!("ID: {}", track.id))
                        .monospace()
                        .size(11.5)
                        .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    if pill_btn(ui, "Share", true, pal).clicked() {
                        let url = track
                            .youtube_id
                            .as_deref()
                            .map(|id| format!("https://www.youtube.com/watch?v={id}"))
                            .unwrap_or_else(|| track.url.clone());
                        let txt = format!("{} — {}\n{url}", track.title, track.artist);
                        self.platform.share_text(&track.title, &txt);
                    }
                    if pill_btn(ui, "Copy ID", false, pal).clicked() {
                        self.copy_text_android(ctx, &track.id);
                        self.show_toast("Copied track ID.", now_s);
                    }
                    if let Some(ref path_str) = disk_path {
                        if pill_btn(ui, "Copy Path", false, pal).clicked() {
                            self.copy_text_android(ctx, path_str);
                            self.show_toast("Copied file path.", now_s);
                        }
                    }
                });
            });
    }

    // -----------------------------------------------------------------------
    // 3. EditTrackSheet
    // -----------------------------------------------------------------------

    fn draw_edit_track_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(tid) = self.sheets.edit_track_id.clone() else {
            return;
        };
        let mut do_save = false;
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "edit_track_sheet",
            Some(Icon::Edit),
            "Edit Track Info",
            Some("Update title, artist, album or genre across your library"),
            0.78,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                for (lbl, buf, hint) in [
                    ("Title", &mut self.sheets.edit_track_title, "Track title"),
                    ("Artist", &mut self.sheets.edit_track_artist, "Artist name"),
                    ("Album", &mut self.sheets.edit_track_album, "Album name"),
                    ("Genre", &mut self.sheets.edit_track_genre, "Optional genre"),
                ] {
                    ui.label(
                        RichText::new(lbl)
                            .size(12.5)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
                    let resp = ui.add_sized(
                        Vec2::new(ui.available_width(), 42.0),
                        egui::TextEdit::singleline(buf).id(egui::Id::new(("mob_te", "ui_sheets", 7, hint))).hint_text(hint),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        do_save = true;
                        *close = true;
                    }
                    ui.add_space(10.0);
                }
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Save Changes", true, pal).clicked() {
                        do_save = true;
                        *close = true;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_save {
            let genre_opt = if self.sheets.edit_track_genre.trim().is_empty() {
                None
            } else {
                Some(self.sheets.edit_track_genre.clone())
            };
            if self.player.update_track_metadata(
                &tid,
                &self.sheets.edit_track_title,
                &self.sheets.edit_track_artist,
                &self.sheets.edit_track_album,
                genre_opt,
            ) {
                self.platform.haptic("click");
                self.show_toast("Updated track info.", now_s);
            }
        }
        if should_close || do_save {
            self.sheets.edit_track_id = None;
        }
    }

    // -----------------------------------------------------------------------
    // 4. AddToPlaylistSheet
    // -----------------------------------------------------------------------

    fn draw_add_to_playlist_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(track_to_add) = self.sheets.add_to_playlist_track.clone() else {
            return;
        };
        let sub = format!("{} — {}", track_to_add.title, track_to_add.artist);
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut footer_cb = |ui: &mut Ui, close: &mut bool| {
            let w = ui.available_width();
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::click());
            ui.painter()
                .rect_filled(r, CornerRadius::same(14), pal.highlight);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "Done",
                egui::FontId::proportional(15.0),
                pal.text_inverse,
            );
            if resp.clicked() {
                *close = true;
            }
        };

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "add_to_playlist_sheet",
            Some(Icon::ListPlus),
            "Add to Playlist",
            Some(&sub),
            0.84,
            pal,
            insets,
            &mut drag,
            |ui, _close| {
                if self.sheets.picker_show_create {
                    let resp = ui.add_sized(
                        Vec2::new(ui.available_width(), 44.0),
                        egui::TextEdit::singleline(&mut self.sheets.picker_new_name).id(egui::Id::new(("mob_te", "ui_sheets", 8)))
                            .hint_text("New Playlist Name..."),
                    );
                    ui.add_space(8.0);
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "Create & Save", true, pal).clicked() || enter {
                            let name = self.sheets.picker_new_name.trim().to_string();
                            if !name.is_empty() {
                                self.player
                                    .create_playlist_with_track(&name, &track_to_add);
                                self.sheets.picker_new_name.clear();
                                self.sheets.picker_show_create = false;
                                self.platform.haptic("click");
                                self.show_toast(format!("Added to '{name}'"), now_s);
                            }
                        }
                        if pill_btn(ui, "Cancel", false, pal).clicked() {
                            self.sheets.picker_show_create = false;
                            self.sheets.picker_new_name.clear();
                        }
                    });
                } else {
                    let (cr, cresp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 48.0),
                        Sense::click(),
                    );
                    ui.painter()
                        .rect_filled(cr, CornerRadius::same(14), pal.card);
                    ui.painter().rect_stroke(
                        cr,
                        CornerRadius::same(14),
                        Stroke::new(
                            1.0_f32,
                            if cresp.hovered() {
                                pal.highlight
                            } else {
                                pal.border
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    icons::paint(
                        ui.painter(),
                        Icon::Plus,
                        Pos2::new(cr.center().x - 86.0, cr.center().y),
                        16.0,
                        pal.highlight,
                    );
                    ui.painter().text(
                        Pos2::new(cr.center().x + 10.0, cr.center().y),
                        egui::Align2::CENTER_CENTER,
                        "CREATE NEW PLAYLIST",
                        egui::FontId::proportional(13.0),
                        pal.text_primary,
                    );
                    if cresp.clicked() {
                        self.sheets.picker_show_create = true;
                        self.platform.haptic("tick");
                    }
                }

                ui.add_space(12.0);
                if snap.playlists.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new("No custom playlists created yet.")
                                .size(13.5)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(18.0);
                    });
                } else {
                    for pl in &snap.playlists {
                        let already = pl.track_ids.iter().any(|id| id == &track_to_add.id);
                        let (rr, rresp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 56.0),
                            if already {
                                Sense::hover()
                            } else {
                                Sense::click()
                            },
                        );
                        ui.painter().rect_filled(
                            rr,
                            CornerRadius::same(14),
                            if already { pal.surface } else { pal.card },
                        );
                        ui.painter().rect_stroke(
                            rr,
                            CornerRadius::same(14),
                            Stroke::new(
                                1.0_f32,
                                if already || rresp.hovered() {
                                    pal.highlight
                                } else {
                                    pal.border
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        icons::paint(
                            ui.painter(),
                            Icon::ListMusic,
                            Pos2::new(rr.left() + 24.0, rr.center().y),
                            18.0,
                            if already {
                                pal.highlight
                            } else {
                                pal.text_secondary
                            },
                        );
                        ui.painter().text(
                            Pos2::new(rr.left() + 46.0, rr.center().y - 9.0),
                            egui::Align2::LEFT_CENTER,
                            &pl.name,
                            egui::FontId::proportional(15.0),
                            pal.text_primary,
                        );
                        ui.painter().text(
                            Pos2::new(rr.left() + 46.0, rr.center().y + 10.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{} tracks", pl.track_ids.len()),
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                        );
                        if already {
                            let badge = Rect::from_min_max(
                                Pos2::new(rr.right() - 82.0, rr.center().y - 12.0),
                                Pos2::new(rr.right() - 12.0, rr.center().y + 12.0),
                            );
                            ui.painter()
                                .rect_filled(badge, CornerRadius::same(8), pal.highlight);
                            icons::paint(
                                ui.painter(),
                                Icon::Check,
                                Pos2::new(badge.left() + 13.0, badge.center().y),
                                12.0,
                                pal.text_inverse,
                            );
                            ui.painter().text(
                                Pos2::new(badge.left() + 24.0, badge.center().y),
                                egui::Align2::LEFT_CENTER,
                                "ADDED",
                                egui::FontId::proportional(10.5),
                                pal.text_inverse,
                            );
                        } else {
                            ui.painter().text(
                                Pos2::new(rr.right() - 16.0, rr.center().y),
                                egui::Align2::RIGHT_CENTER,
                                "+ ADD",
                                egui::FontId::proportional(12.5),
                                pal.highlight,
                            );
                            if rresp.clicked() {
                                self.player.add_track_to_playlist(&pl.id, &track_to_add);
                                self.platform.haptic("click");
                                self.show_toast(format!("Added to '{}'", pl.name), now_s);
                            }
                        }
                        ui.add_space(8.0);
                    }
                }
            },
            Some(&mut footer_cb),
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.add_to_playlist_track = None;
            self.sheets.picker_show_create = false;
            self.sheets.picker_new_name.clear();
        }
    }

    // -----------------------------------------------------------------------
    // 5. EqualizerSheet (Mobile Horizontal 5-Band Sliders + Curve + Presets + JSON + FX)
    // -----------------------------------------------------------------------

    fn draw_equalizer_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.eq_open {
            return;
        }
        let lang = snap.settings.language.as_str();
        let mut eq = snap.settings.equalizer.clone();
        if eq.bands.len() < 5 {
            eq.bands.resize(5, 0.0);
        }
        let mut changed = false;

        let tele = self.platform.telemetry(self.player.output_sample_rate());
        let cur_dev = if tele.audio_device_name.is_empty() {
            "Android Audio Output".to_string()
        } else {
            tele.audio_device_name.clone()
        };
        let has_saved_profile = self.player.device_audio_profile(&cur_dev).is_some();

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut footer_cb = |ui: &mut Ui, close: &mut bool| {
            let w = ui.available_width();
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::click());
            ui.painter()
                .rect_filled(r, CornerRadius::same(14), pal.highlight);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "Done",
                egui::FontId::proportional(15.5),
                pal.text_inverse,
            );
            if resp.clicked() {
                *close = true;
            }
        };

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "equalizer_sheet",
            Some(Icon::Sliders),
            "Equalizer & FX",
            Some("5-band parametric EQ, surround, balance & per-device profiles"),
            0.92,
            pal,
            insets,
            &mut drag,
            |ui, _close| {
                // Master Enable + Volume Normalization
                if setting_switch_row(
                    ui,
                    "mob_eq_enabled",
                    "Enable Equalizer",
                    if eq.enabled {
                        "Active — real-time studio audio processing"
                    } else {
                        "Bypassed — flat unmodified output"
                    },
                    &mut eq.enabled,
                    pal,
                ) {
                    changed = true;
                    self.platform.haptic("click");
                }

                let mut norm_vol = snap.settings.normalize_volume.unwrap_or(false);
                if setting_switch_row(
                    ui,
                    "mob_eq_norm",
                    "Volume normalization",
                    "Turns loud songs down for a steady listening level",
                    &mut norm_vol,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.normalize_volume = Some(norm_vol));
                    self.platform.haptic("tick");
                }

                ui.add_space(10.0);

                // Output Device & Per-Device Audio Profiles Card
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Output:")
                                    .size(12.5)
                                    .strong()
                                    .color(pal.text_secondary),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{cur_dev} ({})",
                                    tele.audio_device_kind
                                ))
                                .size(13.0)
                                .strong()
                                .color(pal.highlight),
                            );
                        });
                        let mut per_dev = self.player.per_device_profiles_enabled();
                        if setting_switch_row(
                            ui,
                            "mob_eq_per_dev",
                            i18n::tr(lang, "Per-Device Audio Profiles"),
                            "Remember EQ, balance & mono per headphone/speaker",
                            &mut per_dev,
                            pal,
                        ) {
                            self.player.set_per_device_profiles_enabled(per_dev);
                        }
                        ui.horizontal_wrapped(|ui| {
                            if pill_btn(
                                ui,
                                i18n::tr(lang, "Save Profile for Current Device"),
                                false,
                                pal,
                            )
                            .clicked()
                            {
                                self.player.save_current_device_profile();
                                self.platform.haptic("click");
                                self.show_toast(
                                    format!("Saved audio profile for '{cur_dev}'"),
                                    now_s,
                                );
                            }
                            if has_saved_profile {
                                ui.label(
                                    RichText::new("✓ Saved")
                                        .size(12.0)
                                        .strong()
                                        .color(pal.highlight),
                                );
                            }
                        });
                    });

                ui.add_space(12.0);

                // Interactive Smooth Catmull-Rom Frequency Response Curve (#a855f7 -> #ec4899 -> #3b82f6)
                draw_eq_curve_graph(ui, &mut eq, &mut changed, pal);

                ui.add_space(12.0);

                // Presets header + Reset Flat
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PRESETS")
                            .size(12.0)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, "Reset Flat", false, pal).clicked() {
                            eq.preset = "flat".into();
                            eq.bands = vec![0.0; 5];
                            eq.bass_boost = 0.0;
                            eq.surround = 0.0;
                            changed = true;
                            self.platform.haptic("tick");
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                    for p in EQ_PRESETS {
                        if pill_btn(ui, p.name, eq.preset == p.id, pal).clicked() {
                            eq.preset = p.id.into();
                            eq.bands = p.bands.to_vec();
                            eq.bass_boost = p.bass;
                            eq.surround = p.surround;
                            eq.enabled = true;
                            changed = true;
                            self.platform.haptic("tick");
                        }
                    }
                    for cp in self.player.custom_eq_presets() {
                        let id_key = format!("custom:{}", cp.name);
                        ui.horizontal(|ui| {
                            if pill_btn(ui, &cp.name, eq.preset == id_key, pal).clicked() {
                                eq.preset = id_key;
                                eq.bands = cp.bands.clone();
                                eq.bands.resize(5, 0.0);
                                eq.bass_boost = cp.bass_boost;
                                eq.surround = cp.surround;
                                eq.enabled = true;
                                changed = true;
                                self.platform.haptic("tick");
                            }
                            if icon_btn(
                                ui,
                                ("mob_del_eq", &cp.name),
                                Icon::Close,
                                28.0,
                                12.0,
                                pal.text_secondary,
                                pal.card,
                            )
                            .clicked()
                            {
                                self.player.delete_custom_eq_preset(&cp.name);
                            }
                        });
                    }
                });

                ui.add_space(10.0);

                // Save Custom Preset + JSON Export / Import / Paste
                ui.horizontal(|ui| {
                    let ew = (ui.available_width() - 108.0).max(120.0);
                    ui.add_sized(
                        Vec2::new(ew, 38.0),
                        egui::TextEdit::singleline(&mut self.sheets.eq_custom_name).id(egui::Id::new(("mob_te", "ui_sheets", 9)))
                            .hint_text("Save current curve as preset..."),
                    );
                    if pill_btn(
                        ui,
                        "Save",
                        !self.sheets.eq_custom_name.trim().is_empty(),
                        pal,
                    )
                    .clicked()
                    {
                        let clean = self.sheets.eq_custom_name.trim().to_string();
                        if !clean.is_empty() {
                            self.player.save_custom_eq_preset(&clean, &eq);
                            eq.preset = format!("custom:{clean}");
                            self.sheets.eq_custom_name.clear();
                            changed = true;
                            self.platform.haptic("click");
                            self.show_toast(format!("Saved preset '{clean}'"), now_s);
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    if pill_btn(ui, i18n::tr(lang, "Export Presets"), false, pal).clicked() {
                        match self.player.export_custom_eq_presets_json() {
                            Ok(json) => {
                                self.copy_text_android(ctx, &json);
                                self.platform.save_backup_json("frf-eq-presets.json", &json);
                                self.show_toast(
                                    "Copied EQ presets JSON & saving file...",
                                    now_s,
                                );
                            }
                            Err(e) => self.show_toast(format!("Export failed: {e}"), now_s),
                        }
                    }
                    if pill_btn(ui, i18n::tr(lang, "Import Presets"), false, pal).clicked() {
                        self.sheets.backup_pick_target = BackupPickTarget::EqPresets;
                        self.platform.pick_backup_json();
                    }
                    if pill_btn(ui, "Paste JSON", self.sheets.eq_import_paste_open, pal).clicked() {
                        self.sheets.eq_import_paste_open = !self.sheets.eq_import_paste_open;
                    }
                });
                if self.sheets.eq_import_paste_open {
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.sheets.eq_import_paste_buf).id(egui::Id::new(("mob_te", "ui_sheets", 10)))
                            .desired_rows(3)
                            .desired_width(ui.available_width())
                            .hint_text("Paste exported custom EQ preset JSON..."),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "Paste Clipboard", false, pal).clicked() {
                            self.platform.get_clipboard("eq_json_paste");
                        }
                        if pill_btn(
                            ui,
                            "Apply Import",
                            !self.sheets.eq_import_paste_buf.trim().is_empty(),
                            pal,
                        )
                        .clicked()
                        {
                            match self
                                .player
                                .import_custom_eq_presets_json(&self.sheets.eq_import_paste_buf)
                            {
                                Ok(n) => {
                                    self.show_toast(
                                        format!("Imported {n} custom EQ preset(s)."),
                                        now_s,
                                    );
                                    self.sheets.eq_import_paste_buf.clear();
                                    self.sheets.eq_import_paste_open = false;
                                }
                                Err(e) => self.show_toast(format!("EQ import failed: {e}"), now_s),
                            }
                        }
                    });
                }

                ui.add_space(14.0);

                // 5-Band Graphic EQ — HORIZONTAL MOBILE SLIDERS (never hijacks vertical sheet scroll!)
                ui.label(
                    RichText::new("5-BAND GRAPHIC EQ (TAP dB TO RESET)")
                        .size(11.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                let band_specs: [(&str, &str); 5] = [
                    ("60Hz", "Sub-Bass"),
                    ("230Hz", "Bass"),
                    ("910Hz", "Midrange"),
                    ("3.6kHz", "Upper Mid"),
                    ("14kHz", "Treble"),
                ];
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        for (i, (freq, name)) in band_specs.iter().enumerate() {
                            ui.add_enabled_ui(eq.enabled, |ui| {
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(72.0, 44.0),
                                        Layout::top_down(Align::LEFT),
                                        |ui| {
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new(*freq)
                                                    .strong()
                                                    .size(14.0)
                                                    .color(pal.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(*name)
                                                    .size(10.5)
                                                    .color(pal.text_secondary),
                                            );
                                        },
                                    );
                                    let sw = (ui.available_width() - 68.0).max(90.0);
                                    let mut val = eq.bands[i];
                                    if ui
                                        .add_sized(
                                            Vec2::new(sw, 36.0),
                                            egui::Slider::new(&mut val, -12.0..=12.0)
                                                .step_by(0.5)
                                                .show_value(false),
                                        )
                                        .changed()
                                    {
                                        eq.bands[i] = val;
                                        eq.preset = "custom".into();
                                        changed = true;
                                    }
                                    let db_str = if eq.bands[i] > 0.05 {
                                        format!("+{:.0} dB", eq.bands[i])
                                    } else {
                                        format!("{:.0} dB", eq.bands[i])
                                    };
                                    if ui
                                        .add_sized(
                                            Vec2::new(56.0, 36.0),
                                            egui::Button::new(
                                                RichText::new(db_str)
                                                    .monospace()
                                                    .strong()
                                                    .size(12.0)
                                                    .color(if eq.bands[i].abs() > 0.1 {
                                                        pal.highlight
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                            )
                                            .fill(pal.surface)
                                            .corner_radius(CornerRadius::same(10)),
                                        )
                                        .clicked()
                                    {
                                        eq.bands[i] = 0.0;
                                        eq.preset = "custom".into();
                                        changed = true;
                                        self.platform.haptic("tick");
                                    }
                                });
                            });
                            if i + 1 < 5 {
                                ui.separator();
                            }
                        }
                    });

                ui.add_space(14.0);

                // Sound Enhancers (Bass Boost, 3D Spatial Surround, Stereo Balance, Mono, Preserve Pitch)
                ui.label(
                    RichText::new("SOUND ENHANCERS")
                        .size(11.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(eq.enabled, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Bass Boost")
                                        .strong()
                                        .size(14.0)
                                        .color(pal.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{:.0}%", eq.bass_boost * 10.0))
                                            .strong()
                                            .size(13.0)
                                            .color(pal.highlight),
                                    );
                                });
                            });
                            if ui
                                .add_sized(
                                    Vec2::new(ui.available_width(), 32.0),
                                    egui::Slider::new(&mut eq.bass_boost, 0.0..=10.0)
                                        .step_by(0.5)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                eq.preset = "custom".into();
                                changed = true;
                            }

                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("3D Spatial Surround")
                                        .strong()
                                        .size(14.0)
                                        .color(pal.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{:.0}%", eq.surround * 10.0))
                                            .strong()
                                            .size(13.0)
                                            .color(pal.highlight),
                                    );
                                });
                            });
                            if ui
                                .add_sized(
                                    Vec2::new(ui.available_width(), 32.0),
                                    egui::Slider::new(&mut eq.surround, 0.0..=10.0)
                                        .step_by(0.5)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                eq.preset = "custom".into();
                                changed = true;
                            }
                        });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);

                        // Stereo Balance
                        let mut bal = self.player.stereo_balance();
                        let bal_lbl = format_balance_label(bal);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(i18n::tr(lang, "Stereo Balance"))
                                    .strong()
                                    .size(14.0)
                                    .color(pal.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if bal.abs() >= 0.02 && pill_btn(ui, "Center", false, pal).clicked()
                                {
                                    self.player.set_stereo_balance(0.0);
                                    self.platform.haptic("tick");
                                }
                                ui.label(
                                    RichText::new(&bal_lbl)
                                        .monospace()
                                        .size(12.5)
                                        .color(pal.highlight),
                                );
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("L").strong().color(pal.text_secondary));
                            let sw = (ui.available_width() - 32.0).max(100.0);
                            let resp = ui.add_sized(
                                Vec2::new(sw, 32.0),
                                egui::Slider::new(&mut bal, -1.0..=1.0)
                                    .step_by(0.05)
                                    .show_value(false),
                            );
                            ui.label(RichText::new("R").strong().color(pal.text_secondary));
                            if resp.double_clicked() {
                                self.player.set_stereo_balance(0.0);
                            } else if resp.changed() {
                                let snapped = if bal.abs() < 0.03 { 0.0 } else { bal };
                                self.player.set_stereo_balance(snapped);
                            }
                        });

                        let mut mono = self.player.mono_audio();
                        if setting_switch_row(
                            ui,
                            "mob_eq_mono",
                            i18n::tr(lang, "Mono Audio"),
                            "Combine stereo channels into balanced mono output",
                            &mut mono,
                            pal,
                        ) {
                            self.player.set_mono_audio(mono);
                        }
                        let mut pitch = self.player.preserve_pitch();
                        if setting_switch_row(
                            ui,
                            "mob_eq_pitch",
                            i18n::tr(lang, "Preserve Vocal Pitch"),
                            "Time-stretch playback speed without shifting vocals",
                            &mut pitch,
                            pal,
                        ) {
                            self.player.set_preserve_pitch(pitch);
                        }
                    });
            },
            Some(&mut footer_cb),
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if changed {
            self.player.update_eq(EqualizerSettings {
                enabled: eq.enabled,
                preset: eq.preset,
                bands: eq.bands,
                bass_boost: eq.bass_boost,
                surround: eq.surround,
            });
        }
        if should_close {
            self.sheets.eq_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 6. PlaylistMenuSheet + Create / Rename / Edit Description
    // -----------------------------------------------------------------------

    fn draw_playlist_menu_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(pid) = self.sheets.playlist_menu_id.clone() else {
            return;
        };
        let Some(pl) = snap.playlists.iter().find(|p| p.id == pid).cloned() else {
            self.sheets.playlist_menu_id = None;
            return;
        };
        let songs: Vec<Track> = pl
            .track_ids
            .iter()
            .filter_map(|id| snap.track_store.get(id).cloned())
            .collect();
        let sub = format!("{} songs", songs.len());
        let is_pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut next_rename = false;
        let mut next_edit_desc = false;

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "playlist_menu_sheet",
            Some(Icon::ListMusic),
            &pl.name,
            Some(&sub),
            0.84,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                if sheet_menu_row(ui, "plm_open", Icon::ListMusic, "Open playlist", false, pal)
                    .clicked()
                {
                    self.open_playlist_collection(&pl.id);
                    *close = true;
                }
                if sheet_menu_row(
                    ui,
                    "plm_pin",
                    Icon::ArrowUp,
                    if is_pinned {
                        "Unpin from top"
                    } else {
                        "Pin to top"
                    },
                    false,
                    pal,
                )
                .clicked()
                {
                    let pinned = self.player.toggle_pin_playlist(&pl.id);
                    self.show_toast(
                        if pinned {
                            "Pinned playlist to top."
                        } else {
                            "Unpinned playlist."
                        },
                        now_s,
                    );
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(ui, "plm_play", Icon::Play, "Play", false, pal).clicked()
                {
                    self.player.play_queue(songs.clone(), 0);
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(ui, "plm_shuf", Icon::Shuffle, "Shuffle", false, pal)
                        .clicked()
                {
                    if !snap.is_shuffle {
                        self.player.toggle_shuffle();
                    }
                    self.player.play_queue(songs.clone(), 0);
                    *close = true;
                }
                if sheet_menu_row(ui, "plm_ren", Icon::Edit, "Rename playlist", false, pal)
                    .clicked()
                {
                    next_rename = true;
                    *close = true;
                }
                if sheet_menu_row(ui, "plm_desc", Icon::Info, "Edit description", false, pal)
                    .clicked()
                {
                    next_edit_desc = true;
                    *close = true;
                }
                if sheet_menu_row(
                    ui,
                    "plm_pic",
                    Icon::ImagePlus,
                    "Change picture",
                    false,
                    pal,
                )
                .clicked()
                {
                    self.platform.pick_image("playlist_cover", &pl.id);
                    *close = true;
                }
                if pl.cover_url.is_some()
                    && sheet_menu_row(
                        ui,
                        "plm_pic_rst",
                        Icon::Refresh,
                        "Use original picture",
                        false,
                        pal,
                    )
                    .clicked()
                {
                    if let Some(ref old) = pl.cover_url {
                        self.covers.evict(old);
                    }
                    self.player.set_playlist_cover(&pl.id, None);
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(
                        ui,
                        "plm_share",
                        Icon::Share,
                        "Share FRFPL1 code",
                        false,
                        pal,
                    )
                    .clicked()
                {
                    let code = encode_share_code(&pl.name, &songs);
                    let msg = share_message(&pl.name, songs.len(), &code);
                    self.copy_text_android(ctx, &msg);
                    self.platform.share_text(&pl.name, &msg);
                    self.show_toast("Copied & sharing playlist code (FRFPL1)!", now_s);
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(ui, "plm_csv", Icon::Download, "Export CSV", false, pal)
                        .clicked()
                {
                    let csv = self.player.export_playlist_csv(&pl.id);
                    let safe: String = pl
                        .name
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    self.platform
                        .save_backup_json(&format!("{safe}.csv"), &csv);
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(ui, "plm_m3u", Icon::Download, "Export M3U", false, pal)
                        .clicked()
                {
                    let m3u = self.player.export_playlist_m3u(&pl.id);
                    let safe: String = pl
                        .name
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    self.platform
                        .save_backup_json(&format!("{safe}.m3u"), &m3u);
                    *close = true;
                }
                if !songs.is_empty()
                    && sheet_menu_row(
                        ui,
                        "plm_dedupe",
                        Icon::Refresh,
                        "Remove duplicates",
                        false,
                        pal,
                    )
                    .clicked()
                {
                    let removed = self.player.deduplicate_playlist(&pl.id);
                    self.show_toast(
                        if removed > 0 {
                            format!(
                                "Removed {removed} duplicate {}.",
                                if removed == 1 { "song" } else { "songs" }
                            )
                        } else {
                            "No duplicate songs found.".into()
                        },
                        now_s,
                    );
                    *close = true;
                }
                if sheet_menu_row(
                    ui,
                    "plm_dup",
                    Icon::Duplicate,
                    "Duplicate playlist",
                    false,
                    pal,
                )
                .clicked()
                {
                    self.player.duplicate_playlist(&pl.id);
                    self.show_toast("Playlist duplicated.", now_s);
                    *close = true;
                }
                if sheet_menu_row(ui, "plm_del", Icon::Trash, "Delete playlist", true, pal)
                    .clicked()
                {
                    self.player.delete_playlist(&pl.id);
                    self.close_if_deleted_playlist(&pl.id);
                    self.show_toast("Playlist deleted.", now_s);
                    *close = true;
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.playlist_menu_id = None;
        }
        if next_rename {
            self.open_rename_playlist_sheet(pl.id.clone(), pl.name.clone());
        }
        if next_edit_desc {
            self.sheets.edit_desc_playlist_id = Some(pl.id);
            self.sheets.edit_desc_buf = pl.description.unwrap_or_default();
        }
    }

    fn draw_create_playlist_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.create_playlist_open {
            return;
        }
        let mut do_create = false;
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "create_playlist_sheet",
            Some(Icon::Plus),
            "New Playlist",
            Some("Create a custom playlist in your library"),
            0.55,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                let resp = ui.add_sized(
                    Vec2::new(ui.available_width(), 44.0),
                    egui::TextEdit::singleline(&mut self.sheets.create_playlist_name).id(egui::Id::new(("mob_te", "ui_sheets", 11)))
                        .hint_text("Playlist name..."),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_create = true;
                    *close = true;
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if pill_btn(
                        ui,
                        "Create",
                        !self.sheets.create_playlist_name.trim().is_empty(),
                        pal,
                    )
                    .clicked()
                    {
                        do_create = true;
                        *close = true;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_create {
            let name = self.sheets.create_playlist_name.trim().to_string();
            if !name.is_empty() {
                self.player.create_playlist(&name);
                self.platform.haptic("click");
                self.show_toast(format!("Created playlist '{name}'"), now_s);
            }
        }
        if should_close || do_create {
            self.sheets.create_playlist_open = false;
            self.sheets.create_playlist_name.clear();
        }
    }

    fn draw_rename_playlist_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(pid) = self.sheets.rename_playlist_id.clone() else {
            return;
        };
        let mut do_save = false;
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "rename_playlist_sheet",
            Some(Icon::Edit),
            "Rename Playlist",
            None,
            0.55,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                let resp = ui.add_sized(
                    Vec2::new(ui.available_width(), 44.0),
                    egui::TextEdit::singleline(&mut self.sheets.rename_playlist_buf).id(egui::Id::new(("mob_te", "ui_sheets", 12)))
                        .hint_text("Playlist name..."),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_save = true;
                    *close = true;
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if pill_btn(
                        ui,
                        "Save",
                        !self.sheets.rename_playlist_buf.trim().is_empty(),
                        pal,
                    )
                    .clicked()
                    {
                        do_save = true;
                        *close = true;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_save {
            let name = self.sheets.rename_playlist_buf.trim().to_string();
            if !name.is_empty() {
                self.player.rename_playlist(&pid, &name);
                self.platform.haptic("click");
                self.show_toast("Playlist renamed.", now_s);
            }
        }
        if should_close || do_save {
            self.sheets.rename_playlist_id = None;
        }
    }

    fn draw_edit_playlist_desc_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(pid) = self.sheets.edit_desc_playlist_id.clone() else {
            return;
        };
        let mut do_save = false;
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "edit_pl_desc_sheet",
            Some(Icon::Info),
            "Playlist Description",
            None,
            0.58,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.sheets.edit_desc_buf).id(egui::Id::new(("mob_te", "ui_sheets", 13)))
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .hint_text("Add an optional description..."),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Save", true, pal).clicked() {
                        do_save = true;
                        *close = true;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_save {
            let trimmed = self.sheets.edit_desc_buf.trim().to_string();
            self.player.set_playlist_description(
                &pid,
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                },
            );
            self.show_toast("Updated playlist description.", now_s);
        }
        if should_close || do_save {
            self.sheets.edit_desc_playlist_id = None;
        }
    }

    // -----------------------------------------------------------------------
    // 7. ImportPlaylistSheet (4-phase: Input -> Preview -> Importing -> Done)
    // -----------------------------------------------------------------------

    fn analyse_import_playlist_input(&mut self, ctx: &egui::Context) {
        let raw = self.sheets.import_text.trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.sheets.import_error.clear();
        self.sheets.import_notice.clear();

        if looks_like_spotify(&raw) {
            self.sheets.import_spotify_busy.store(true, Ordering::Relaxed);
            *self.sheets.import_spotify_pending.lock().unwrap() = None;
            let client = self.player.youtube.client.clone();
            let pending = self.sheets.import_spotify_pending.clone();
            let busy = self.sheets.import_spotify_busy.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let res = fetch_spotify_import(&client, &raw).await;
                *pending.lock().unwrap() = Some(res);
                busy.store(false, Ordering::Relaxed);
                egui_ctx.request_repaint();
            });
            return;
        }

        if raw.contains("list=")
            || (!raw.contains(' ')
                && !raw.contains('\n')
                && (raw.starts_with("PL") || raw.starts_with("VL") || raw.starts_with("OLAK")))
        {
            let pid = extract_playlist_id(&raw);
            if !pid.is_empty() {
                self.sheets.import_phase = ImportPhase::Importing;
                self.sheets.import_running.store(true, Ordering::Relaxed);
                self.sheets.import_cancel.store(false, Ordering::Relaxed);
                *self.sheets.import_progress.lock().unwrap() = (0, 1, 0);
                *self.sheets.import_result.lock().unwrap() = None;
                let p = self.player.clone();
                let res_arc = self.sheets.import_result.clone();
                let running = self.sheets.import_running.clone();
                let egui_ctx = ctx.clone();
                self.player.runtime.spawn(async move {
                    let tracks = p.youtube.fetch_playlist_tracks(&pid).await;
                    if tracks.is_empty() {
                        *res_arc.lock().unwrap() = Some((
                            0,
                            0,
                            "Could not find public tracks for that YouTube playlist.".into(),
                        ));
                    } else {
                        let n = tracks.len();
                        p.save_mix_as_playlist(
                            &format!("Imported Playlist ({n})"),
                            "Imported from YouTube Music",
                            tracks,
                        );
                        *res_arc.lock().unwrap() =
                            Some((n, 0, format!("Added {n} songs from YouTube Music.")));
                    }
                    running.store(false, Ordering::Relaxed);
                    egui_ctx.request_repaint();
                });
                return;
            }
        }

        if let Some((pl, kind)) = parse_import_text(&raw, "Imported Playlist") {
            self.sheets.import_name = pl.name.clone();
            self.sheets.import_kind = kind.to_string();
            self.sheets.import_parsed = Some(pl);
            self.sheets.import_phase = ImportPhase::Preview;
        } else {
            self.sheets.import_error =
                "Unrecognized playlist. Paste a YouTube/Spotify link, FRFPL1 code, CSV, or song list."
                    .into();
        }
    }

    fn start_parsed_playlist_import(&mut self, ctx: &egui::Context) {
        let Some(pl) = self.sheets.import_parsed.clone() else {
            return;
        };
        let target_name = if self.sheets.import_name.trim().is_empty() {
            pl.name.clone()
        } else {
            self.sheets.import_name.trim().to_string()
        };
        self.sheets.import_phase = ImportPhase::Importing;
        self.sheets.import_running.store(true, Ordering::Relaxed);
        self.sheets.import_cancel.store(false, Ordering::Relaxed);
        *self.sheets.import_progress.lock().unwrap() = (0, pl.songs.len(), 0);
        *self.sheets.import_result.lock().unwrap() = None;

        let p = self.player.clone();
        let prog = self.sheets.import_progress.clone();
        let res_arc = self.sheets.import_result.clone();
        let running = self.sheets.import_running.clone();
        let cancel = self.sheets.import_cancel.clone();
        let egui_ctx = ctx.clone();

        self.player.runtime.spawn(async move {
            let total = pl.songs.len();
            let mut found = Vec::new();
            let mut seen = HashSet::new();
            let mut missed = 0usize;
            for (i, song) in pl.songs.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    running.store(false, Ordering::Relaxed);
                    egui_ctx.request_repaint();
                    return;
                }
                let matched = if let Some(direct) = shared_song_to_direct_track(song) {
                    Some(direct)
                } else {
                    let q = format!("{} {}", song.t, song.a).trim().to_string();
                    p.youtube.search_songs(&q).await.into_iter().next()
                };
                if let Some(t) = matched {
                    if seen.insert(t.id.clone()) {
                        found.push(t);
                    }
                } else {
                    missed += 1;
                }
                *prog.lock().unwrap() = (i + 1, total, missed);
                egui_ctx.request_repaint();
            }
            if found.is_empty() {
                *res_arc.lock().unwrap() =
                    Some((0, missed, "None of those songs could be found.".into()));
            } else {
                let n = found.len();
                p.save_mix_as_playlist(&target_name, &format!("Imported playlist ({n} songs)"), found);
                *res_arc.lock().unwrap() =
                    Some((n, missed, format!("Created '{target_name}' with {n} songs.")));
            }
            running.store(false, Ordering::Relaxed);
            egui_ctx.request_repaint();
        });
    }

    fn draw_import_playlist_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        _now_s: f64,
    ) {
        if !self.sheets.import_playlist_open {
            return;
        }
        // Poll async Spotify embed parse result
        if let Some(sp_res) = self.sheets.import_spotify_pending.lock().unwrap().take() {
            match sp_res {
                Ok((pl, trunc)) => {
                    self.sheets.import_name = pl.name.clone();
                    self.sheets.import_kind = "spotify".into();
                    self.sheets.import_parsed = Some(pl);
                    self.sheets.import_notice = if trunc {
                        "Spotify embeds expose the first 100 songs. For larger playlists, export a CSV with exportify.net and choose that file."
                            .into()
                    } else {
                        String::new()
                    };
                    self.sheets.import_phase = ImportPhase::Preview;
                }
                Err(e) => {
                    self.sheets.import_error = e;
                }
            }
        }
        // Poll async import completion
        let done_res = self.sheets.import_result.lock().unwrap().clone();
        if self.sheets.import_phase == ImportPhase::Importing
            && !self.sheets.import_running.load(Ordering::Relaxed)
            && done_res.is_some()
        {
            self.sheets.import_phase = ImportPhase::Done;
        }

        let sp_busy = self.sheets.import_spotify_busy.load(Ordering::Relaxed);
        let phase = self.sheets.import_phase;
        let mut do_analyse = false;
        let mut do_run_import = false;
        let mut do_reset = false;
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );

        let should_close = show_mobile_bottom_sheet(
            ctx,
            "import_playlist_sheet",
            Some(Icon::FolderPlus),
            "Import Playlist",
            Some("YouTube Music, Spotify, FRFPL1 share code, CSV or song list"),
            0.88,
            pal,
            insets,
            &mut drag,
            |ui, close| match phase {
                ImportPhase::Input => {
                    ui.label(
                        RichText::new(
                            "Paste a YouTube Music or Spotify playlist link, an FRFPL1 share code, a song list (one per line), or choose a CSV/TXT file:",
                        )
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.sheets.import_text).id(egui::Id::new(("mob_te", "ui_sheets", 14)))
                            .desired_rows(5)
                            .desired_width(ui.available_width())
                            .hint_text("https://open.spotify.com/playlist/... | FRFPL1:... | Song - Artist"),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        if pill_btn(ui, "Paste Clipboard", false, pal).clicked() {
                            self.platform.get_clipboard("import_playlist_paste");
                        }
                        if pill_btn(ui, "Choose CSV / TXT File", false, pal).clicked() {
                            self.sheets.backup_pick_target = BackupPickTarget::ImportPlaylist;
                            self.platform.pick_backup_json();
                        }
                    });
                    if !self.sheets.import_error.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(&self.sheets.import_error)
                                .size(13.0)
                                .color(Color32::from_rgb(248, 113, 113)),
                        );
                    }
                    ui.add_space(12.0);
                    let can_go = !self.sheets.import_text.trim().is_empty() && !sp_busy;
                    if ui
                        .add_enabled(
                            can_go,
                            egui::Button::new(
                                RichText::new(if sp_busy {
                                    "Reading Spotify playlist..."
                                } else {
                                    "Continue"
                                })
                                .strong()
                                .size(15.0)
                                .color(pal.text_inverse),
                            )
                            .fill(pal.highlight)
                            .min_size(Vec2::new(ui.available_width(), 46.0))
                            .corner_radius(CornerRadius::same(14)),
                        )
                        .clicked()
                    {
                        do_analyse = true;
                    }
                }
                ImportPhase::Preview => {
                    if let Some(ref pl) = self.sheets.import_parsed {
                        ui.label(
                            RichText::new(format!(
                                "Found {} songs ({})",
                                pl.songs.len(),
                                self.sheets.import_kind
                            ))
                            .strong()
                            .size(15.0)
                            .color(pal.text_primary),
                        );
                        if !self.sheets.import_notice.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(&self.sheets.import_notice)
                                    .size(12.0)
                                    .color(Color32::from_rgb(252, 211, 77)),
                            );
                        }
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("PLAYLIST NAME")
                                .size(11.5)
                                .strong()
                                .color(pal.text_secondary),
                        );
                        ui.add_space(4.0);
                        ui.add_sized(
                            Vec2::new(ui.available_width(), 42.0),
                            egui::TextEdit::singleline(&mut self.sheets.import_name).id(egui::Id::new(("mob_te", "ui_sheets", 15))),
                        );
                        ui.add_space(10.0);
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                for s in pl.songs.iter().take(30) {
                                    ui.label(
                                        RichText::new(&s.t)
                                            .size(13.5)
                                            .color(pal.text_primary),
                                    );
                                    if !s.a.is_empty() {
                                        ui.label(
                                            RichText::new(&s.a)
                                                .size(11.5)
                                                .color(pal.text_secondary),
                                        );
                                    }
                                    ui.add_space(4.0);
                                }
                                if pl.songs.len() > 30 {
                                    ui.label(
                                        RichText::new(format!(
                                            "and {} more...",
                                            pl.songs.len() - 30
                                        ))
                                        .size(12.0)
                                        .color(pal.text_secondary),
                                    );
                                }
                            });
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if pill_btn(ui, "Back", false, pal).clicked() {
                                do_reset = true;
                            }
                            if pill_btn(
                                ui,
                                &format!("Import {} songs", pl.songs.len()),
                                true,
                                pal,
                            )
                            .clicked()
                            {
                                do_run_import = true;
                            }
                        });
                    }
                }
                ImportPhase::Importing => {
                    let (done, total, missed) = *self.sheets.import_progress.lock().unwrap();
                    let frac = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!("Adding songs... {done} of {total}"))
                                .strong()
                                .size(15.5)
                                .color(pal.text_primary),
                        );
                        ui.add_space(10.0);
                        let (pr, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 8.0),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(pr, CornerRadius::same(4), pal.card);
                        ui.painter().rect_filled(
                            Rect::from_min_size(pr.min, Vec2::new(pr.width() * frac, pr.height())),
                            CornerRadius::same(4),
                            pal.highlight,
                        );
                        if missed > 0 {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("{missed} not found so far"))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                        }
                        ui.add_space(14.0);
                        if pill_btn(ui, "Cancel", false, pal).clicked() {
                            self.sheets.import_cancel.store(true, Ordering::Relaxed);
                            do_reset = true;
                        }
                    });
                }
                ImportPhase::Done => {
                    let (added, missed, msg) = done_res.clone().unwrap_or((0, 0, String::new()));
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        let (cr, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                        ui.painter().circle_filled(cr.center(), 28.0, pal.highlight);
                        icons::paint(ui.painter(), Icon::Check, cr.center(), 26.0, pal.text_inverse);
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(if added > 0 {
                                format!(
                                    "Added {added} song{}",
                                    if added == 1 { "" } else { "s" }
                                )
                            } else {
                                msg
                            })
                            .strong()
                            .size(17.0)
                            .color(pal.text_primary),
                        );
                        if missed > 0 {
                            ui.label(
                                RichText::new(format!("{missed} could not be matched and were skipped."))
                                    .size(13.0)
                                    .color(pal.text_secondary),
                            );
                        }
                        if added > 0 {
                            ui.label(
                                RichText::new("Find it in Library → Playlists.")
                                    .size(13.0)
                                    .color(pal.text_secondary),
                            );
                        }
                        ui.add_space(16.0);
                        if pill_btn(ui, "Done", true, pal).clicked() {
                            *close = true;
                        }
                    });
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_analyse {
            self.analyse_import_playlist_input(ctx);
        }
        if do_run_import {
            self.start_parsed_playlist_import(ctx);
        }
        if do_reset {
            self.sheets.import_phase = ImportPhase::Input;
            self.sheets.import_parsed = None;
            self.sheets.import_error.clear();
        }
        if should_close {
            self.sheets.import_cancel.store(true, Ordering::Relaxed);
            self.sheets.import_playlist_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 8. ImportSongsSheet (Android File/Folder/MediaStore Audio Picker)
    // -----------------------------------------------------------------------

    fn draw_import_songs_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.import_songs_open {
            return;
        }
        if let Some(ready) = self.sheets.import_songs_pending.lock().unwrap().take() {
            for draft in ready {
                if !self
                    .sheets
                    .import_songs_drafts
                    .iter()
                    .any(|d| d.path == draft.path)
                {
                    self.sheets.import_songs_drafts.push(draft);
                }
            }
            self.sheets.import_songs_probing = false;
        }

        let mut commit_play = false;
        let mut commit_only = false;
        let mut remove_idx: Option<usize> = None;
        let n = self.sheets.import_songs_drafts.len();
        let sub = if self.sheets.import_songs_probing {
            "Reading ID3 / Vorbis / MP4 tags...".to_string()
        } else if n == 0 {
            "Pick audio files or scan a folder on your device".to_string()
        } else {
            format!("{n} song{} ready — edit tags or cover art", if n == 1 { "" } else { "s" })
        };

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let mut should_close = show_mobile_bottom_sheet(
            ctx,
            "import_songs_sheet",
            Some(Icon::FolderPlus),
            "Import Local Songs",
            Some(&sub),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if pill_btn(ui, "Pick Audio Files", n == 0, pal).clicked() {
                        self.platform.pick_audio_files(true);
                    }
                    if pill_btn(ui, "Pick Folder", false, pal).clicked() {
                        self.platform.pick_audio_folder();
                    }
                    if pill_btn(ui, "Scan Device", false, pal).clicked() {
                        self.platform.request_storage_permission();
                        self.platform.scan_device_audio();
                    }
                    if n > 1 && pill_btn(ui, "One Picture for All", false, pal).clicked() {
                        self.platform.pick_image("import_cover_all", "");
                    }
                });
                ui.add_space(10.0);

                if self.sheets.import_songs_probing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new("Reading metadata & embedded artwork...")
                                .size(13.5)
                                .color(pal.text_secondary),
                        );
                    });
                } else if self.sheets.import_songs_drafts.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(20.0);
                        ui.label(
                            RichText::new("Tap Pick Audio Files, Pick Folder, or Scan Device above to select MP3, FLAC, M4A, OGG, or WAV files.")
                                .size(13.0)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(20.0);
                    });
                } else {
                    for (i, dr) in self.sheets.import_songs_drafts.iter_mut().enumerate() {
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let cover_src = dr
                                        .custom_cover
                                        .as_deref()
                                        .or(dr.embedded_cover.as_deref());
                                    let tex = cover_src
                                        .and_then(|u| self.covers.get(ctx, u))
                                        .map(|(h, _)| h);
                                    let (cr, cresp) = ui.allocate_exact_size(
                                        Vec2::splat(72.0),
                                        Sense::click(),
                                    );
                                    paint_rounded_cover(
                                        ui.painter(),
                                        cr,
                                        12.0,
                                        tex.as_ref(),
                                        pal.surface,
                                        pal.text_secondary,
                                    );
                                    let badge = Pos2::new(cr.right() - 11.0, cr.bottom() - 11.0);
                                    ui.painter().circle_filled(
                                        badge,
                                        10.0,
                                        Color32::from_black_alpha(175),
                                    );
                                    icons::paint(
                                        ui.painter(),
                                        Icon::ImagePlus,
                                        badge,
                                        11.0,
                                        Color32::WHITE,
                                    );
                                    if cresp.clicked() {
                                        self.platform
                                            .pick_image("import_cover_idx", &i.to_string());
                                    }

                                    ui.add_space(8.0);
                                    let fw = (ui.available_width() - 40.0).max(120.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(fw);
                                        ui.add_sized(
                                            Vec2::new(fw, 32.0),
                                            egui::TextEdit::singleline(&mut dr.title).id(egui::Id::new(("mob_te", "ui_sheets", 16, i)))
                                                .hint_text("Song title"),
                                        );
                                        ui.add_space(4.0);
                                        ui.add_sized(
                                            Vec2::new(fw, 32.0),
                                            egui::TextEdit::singleline(&mut dr.artist).id(egui::Id::new(("mob_te", "ui_sheets", 17, i)))
                                                .hint_text("Artist"),
                                        );
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            let fname = dr
                                                .path
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("");
                                            let meta = if dr.duration > 0.0 {
                                                format!("{fname} · {}", format_time(dr.duration))
                                            } else {
                                                fname.to_string()
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(meta)
                                                        .size(11.0)
                                                        .color(pal.text_secondary),
                                                )
                                                .truncate(),
                                            );
                                            if dr.custom_cover.is_some()
                                                && ui.small_button("Reset art").clicked()
                                            {
                                                dr.custom_cover = None;
                                            }
                                        });
                                    });

                                    if icon_btn(
                                        ui,
                                        ("mob_imp_rm", i),
                                        Icon::Trash,
                                        34.0,
                                        16.0,
                                        pal.text_secondary,
                                        pal.surface,
                                    )
                                    .clicked()
                                    {
                                        remove_idx = Some(i);
                                    }
                                });
                            });
                        ui.add_space(8.0);
                    }
                }

                if n > 0 {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if pill_btn(ui, &format!("Add & Play ({n})"), true, pal).clicked() {
                            commit_play = true;
                        }
                        let add_lbl = if n == 1 {
                            "Add 1 song".to_string()
                        } else {
                            format!("Add {n} songs")
                        };
                        if pill_btn(ui, &add_lbl, false, pal).clicked() {
                            commit_only = true;
                        }
                        if pill_btn(ui, "Cancel", false, pal).clicked() {
                            *close = true;
                        }
                    });
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if let Some(idx) = remove_idx {
            if idx < self.sheets.import_songs_drafts.len() {
                self.sheets.import_songs_drafts.remove(idx);
            }
        }
        if commit_play || commit_only {
            let drafts = std::mem::take(&mut self.sheets.import_songs_drafts);
            let added = self.player.commit_import_drafts(drafts);
            let count = added.len();
            if commit_play && !added.is_empty() {
                self.player.play_queue(added, 0);
                self.show_toast(format!("Imported & playing {count} local song(s)."), now_s);
            } else if count > 0 {
                self.show_toast(format!("Added {count} song(s) to Library → Songs."), now_s);
            }
            self.platform.haptic("click");
            should_close = true;
        }
        if should_close {
            self.sheets.import_songs_open = false;
            self.sheets.import_songs_drafts.clear();
            self.sheets.import_songs_probing = false;
        }
    }

    // -----------------------------------------------------------------------
    // 9. ListeningStatsSheet
    // -----------------------------------------------------------------------

    fn draw_listening_stats_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.stats_open {
            return;
        }
        let stats = self.player.listening_stats();
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "listening_stats_sheet",
            Some(Icon::BarChart),
            "Listening Stats",
            Some("Kept privately on this device"),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                if stats.total_secs == 0 && stats.top_songs.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.0);
                        ui.label(
                            RichText::new("Nothing here yet. Play some music and your minutes, top artists, and streaks will appear here.")
                                .size(14.0)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(28.0);
                    });
                    return;
                }

                // 2x2 Stat Grid
                let grid_w = ui.available_width();
                let cell_w = ((grid_w - 10.0) * 0.5).max(110.0);
                let items = [
                    ("Today", format_duration_words(stats.today_secs)),
                    ("This week", format_duration_words(stats.week_secs)),
                    ("Last 30 days", format_duration_words(stats.month_secs)),
                    ("All time", format_duration_words(stats.total_secs)),
                ];
                for pair in items.chunks(2) {
                    ui.horizontal(|ui| {
                        for (i, (lbl, val)) in pair.iter().enumerate() {
                            egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(12.0)
                                .show(ui, |ui| {
                                    ui.set_width((cell_w - 24.0).max(80.0));
                                    ui.label(
                                        RichText::new(*lbl)
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    );
                                    ui.label(
                                        RichText::new(val)
                                            .strong()
                                            .size(18.5)
                                            .color(pal.text_primary),
                                    );
                                });
                            if i == 0 {
                                ui.add_space(10.0);
                            }
                        }
                    });
                    ui.add_space(8.0);
                }

                // Streak + Copy Summary
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} day{} in a row",
                                        stats.streak_days,
                                        if stats.streak_days == 1 { "" } else { "s" }
                                    ))
                                    .strong()
                                    .size(17.0)
                                    .color(Color32::from_rgb(251, 146, 60)),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "Longest streak: {} day(s)",
                                        stats.longest_streak
                                    ))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if pill_btn(ui, "Copy", false, pal).clicked() {
                                    let txt = build_stats_summary_text(&stats);
                                    self.copy_text_android(ctx, &txt);
                                    self.show_toast("Copied listening stats summary!", now_s);
                                }
                                if pill_btn(ui, "Share", true, pal).clicked() {
                                    let txt = build_stats_summary_text(&stats);
                                    self.platform.share_text("FRF Music Listening Stats", &txt);
                                }
                            });
                        });
                    });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("LAST 14 DAYS")
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                let max_s = stats
                    .last14
                    .iter()
                    .map(|(_, _, s)| *s)
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let chart_w = ui.available_width().max(220.0);
                let (cr, _) = ui.allocate_exact_size(Vec2::new(chart_w, 118.0), Sense::hover());
                ui.painter().rect_filled(cr, CornerRadius::same(14), pal.card);
                ui.painter().rect_stroke(
                    cr,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, pal.border),
                    egui::StrokeKind::Inside,
                );
                let n_days = stats.last14.len().max(1);
                let bw = (chart_w - 20.0) / n_days as f32;
                for (i, (_day_k, lbl, secs)) in stats.last14.iter().enumerate() {
                    let frac = (*secs as f32 / max_s as f32).max(0.04);
                    let h = (frac * 74.0).max(3.0);
                    let x = cr.left() + 10.0 + i as f32 * bw;
                    let bar_r = Rect::from_min_max(
                        Pos2::new(x + 2.5, cr.bottom() - 24.0 - h),
                        Pos2::new(x + bw - 2.5, cr.bottom() - 24.0),
                    );
                    let col = if self.sheets.stats_selected_day == Some(i) {
                        Color32::from_rgb(251, 146, 60)
                    } else if *secs > 0 {
                        pal.highlight
                    } else {
                        with_alpha(pal.border, 130)
                    };
                    ui.painter().rect_filled(bar_r, CornerRadius::same(3), col);
                    ui.painter().text(
                        Pos2::new(bar_r.center().x, cr.bottom() - 12.0),
                        egui::Align2::CENTER_CENTER,
                        lbl,
                        egui::FontId::proportional(9.5),
                        pal.text_secondary,
                    );
                    let col_r = Rect::from_min_max(
                        Pos2::new(x, cr.top()),
                        Pos2::new(x + bw, cr.bottom()),
                    );
                    if ui
                        .interact(col_r, Id::new(("mob_stat_day", i)), Sense::click())
                        .clicked()
                    {
                        self.sheets.stats_selected_day = Some(i);
                    }
                }
                if let Some(di) = self.sheets.stats_selected_day {
                    if let Some((day_k, _, secs)) = stats.last14.get(di) {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "{day_k}: {}",
                                format_duration_words(*secs)
                            ))
                            .size(12.0)
                            .color(pal.highlight),
                        );
                    }
                }

                if !stats.top_artists.is_empty() {
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("TOP ARTISTS")
                            .size(12.0)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.add_space(6.0);
                    let max_a = stats
                        .top_artists
                        .first()
                        .map(|(_, s)| *s)
                        .unwrap_or(1)
                        .max(1) as f32;
                    for (i, (name, secs)) in stats.top_artists.iter().enumerate() {
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{}", i + 1))
                                            .strong()
                                            .color(pal.text_secondary),
                                    );
                                    ui.label(
                                        RichText::new(name)
                                            .strong()
                                            .size(14.0)
                                            .color(pal.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format_duration_words(*secs))
                                                .size(12.0)
                                                .color(pal.highlight),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                let frac = (*secs as f32 / max_a).clamp(0.04, 1.0);
                                let (pr, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width().max(80.0), 6.0),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(pr, CornerRadius::same(3), pal.surface);
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        pr.min,
                                        Vec2::new(pr.width() * frac, pr.height()),
                                    ),
                                    CornerRadius::same(3),
                                    pal.highlight,
                                );
                            });
                        ui.add_space(6.0);
                    }
                }

                if !stats.top_songs.is_empty() {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("TOP SONGS")
                            .size(12.0)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.add_space(6.0);
                    let songs_only: Vec<Track> =
                        stats.top_songs.iter().map(|(t, _)| t.clone()).collect();
                    for (i, (t, cnt)) in stats.top_songs.iter().take(8).enumerate() {
                        let tex = t
                            .cover_url
                            .as_deref()
                            .and_then(|u| self.covers.get(ctx, u))
                            .map(|(h, _)| h);
                        let (rr, rresp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 54.0),
                            Sense::click(),
                        );
                        ui.painter().rect_filled(
                            rr,
                            CornerRadius::same(12),
                            if rresp.hovered() {
                                blend(pal.card, Color32::WHITE, 0.05)
                            } else {
                                pal.card
                            },
                        );
                        ui.painter().text(
                            Pos2::new(rr.left() + 14.0, rr.center().y),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", i + 1),
                            egui::FontId::proportional(13.0),
                            pal.text_secondary,
                        );
                        let ar = Rect::from_min_size(
                            Pos2::new(rr.left() + 28.0, rr.center().y - 18.0),
                            Vec2::splat(36.0),
                        );
                        paint_rounded_cover(
                            ui.painter(),
                            ar,
                            8.0,
                            tex.as_ref(),
                            pal.surface,
                            pal.text_secondary,
                        );
                        let tx = ar.right() + 10.0;
                        let tw = (rr.right() - tx - 44.0).max(80.0);
                        let tg = ui.painter().layout(
                            t.title.clone(),
                            egui::FontId::proportional(14.0),
                            pal.text_primary,
                            tw,
                        );
                        let ag = ui.painter().layout(
                            t.artist.clone(),
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                            tw,
                        );
                        let tclip = Rect::from_min_size(
                            Pos2::new(tx, rr.center().y - 17.0),
                            Vec2::new(tw, 19.0),
                        );
                        let aclip = Rect::from_min_size(
                            Pos2::new(tx, rr.center().y + 3.0),
                            Vec2::new(tw, 16.0),
                        );
                        ui.painter()
                            .with_clip_rect(tclip)
                            .galley(tclip.left_top(), tg, pal.text_primary);
                        ui.painter()
                            .with_clip_rect(aclip)
                            .galley(aclip.left_top(), ag, pal.text_secondary);
                        ui.painter().text(
                            Pos2::new(rr.right() - 12.0, rr.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("{cnt}×"),
                            egui::FontId::proportional(12.5),
                            pal.highlight,
                        );
                        if rresp.clicked() {
                            self.player.play_queue(songs_only.clone(), i);
                            self.platform.haptic("click");
                            *close = true;
                        }
                        ui.add_space(6.0);
                    }
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.stats_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 10. PlaybackHealthSheet (Live Android RAM + AAudio + Active Stream + Test + Copy)
    // -----------------------------------------------------------------------

    fn draw_playback_health_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.health_open {
            return;
        }
        let tele = self.platform.telemetry(self.player.output_sample_rate());
        let rate_str = if tele.audio_output_rate > 0 {
            crate::audio::AudioStreamInfo::sample_rate_label(tele.audio_output_rate)
        } else {
            "48.0 kHz".to_string()
        };
        let stream_info = self.player.current_stream_info();
        let stream_src = self.player.current_stream_source();
        let active_stream_str = match (stream_info.as_ref(), stream_src.as_deref()) {
            (Some(info), Some(src)) => {
                let d = info.detail_line();
                if d.is_empty() {
                    src.to_string()
                } else {
                    format!("{d} ({src})")
                }
            }
            (Some(info), None) => info.detail_line(),
            (None, Some(src)) => src.to_string(),
            (None, None) => "Idle".to_string(),
        };
        let ram_str = if tele.rss_mb > 0.05 {
            format!(
                "{:.0} MB resident\n{} (MB)",
                tele.rss_mb,
                crate::android_platform::memory_breakdown()
            )
        } else {
            "Android /proc/self/statm".to_string()
        };
        let out_str = format!(
            "{} · {} ({})",
            tele.audio_device_name, rate_str, tele.audio_backend
        );
        let net_str = if !tele.network_online {
            "Offline".to_string()
        } else if tele.network_wifi {
            "Online · Wi-Fi".to_string()
        } else if tele.network_metered {
            "Online · Mobile data (metered)".to_string()
        } else {
            "Online".to_string()
        };
        let offline_str = format!(
            "{} tracks · {}",
            snap.downloads.len(),
            format_file_size(snap.offline_bytes)
        );

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "playback_health_sheet",
            Some(Icon::Activity),
            "Playback Health",
            Some("Live Android RAM, audio output & stream diagnostics"),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, _close| {
                // Live System Telemetry Card
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("LIVE ANDROID TELEMETRY")
                                .size(11.0)
                                .strong()
                                .color(pal.text_secondary),
                        );
                        ui.add_space(6.0);
                        for (k, v, hi) in [
                            ("Memory", ram_str.as_str(), true),
                            ("Audio Output", out_str.as_str(), false),
                            ("Active Stream", active_stream_str.as_str(), stream_info.is_some()),
                            ("Network", net_str.as_str(), !tele.network_online),
                            ("Offline Cache", offline_str.as_str(), false),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{k}:"))
                                        .strong()
                                        .size(12.5)
                                        .color(pal.text_secondary),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(v).size(12.5).color(if hi {
                                            pal.highlight
                                        } else {
                                            pal.text_primary
                                        }),
                                    )
                                    .wrap(),
                                );
                            });
                            ui.add_space(2.0);
                        }
                    });

                ui.add_space(12.0);

                // Full-width Test Playback CTA
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Test Playback & Stream Resolution")
                                .strong()
                                .size(14.5)
                                .color(pal.text_inverse),
                        )
                        .fill(pal.highlight)
                        .min_size(Vec2::new(ui.available_width(), 46.0))
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    *self.sheets.health_test_result.lock().unwrap() =
                        Some("Testing stream resolution...".into());
                    self.player
                        .test_playback_health(self.sheets.health_test_result.clone());
                    self.platform.haptic("click");
                }
                if let Some(ref res) = *self.sheets.health_test_result.lock().unwrap() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(res).size(13.0).color(pal.highlight));
                }

                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    let copy_lbl = if now_s < self.sheets.health_copied_until {
                        "Copied ✓"
                    } else {
                        "Copy Report"
                    };
                    if pill_btn(ui, copy_lbl, false, pal).clicked() {
                        let rep = self.player.build_health_report_android(&self.platform);
                        self.copy_text_android(ctx, &rep);
                        self.sheets.health_copied_until = now_s + 2.5;
                        self.show_toast("Copied diagnostic report.", now_s);
                    }
                    if pill_btn(ui, "Share Report", false, pal).clicked() {
                        let rep = self.player.build_health_report_android(&self.platform);
                        self.platform
                            .share_text("FRF Music Playback Health Report", &rep);
                    }
                    if !snap.health_events.is_empty()
                        && pill_btn(ui, "Clear Log", false, pal).clicked()
                    {
                        self.player.clear_health_log();
                        self.platform.haptic("tick");
                    }
                });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("STREAM RESOLUTION LOG")
                        .size(11.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                if snap.health_events.is_empty() {
                    ui.label(
                        RichText::new(
                            "No stream events recorded yet. Play a track or tap Test Playback above.",
                        )
                        .size(13.0)
                        .color(pal.text_secondary),
                    );
                } else {
                    for ev in snap.health_events.iter().rev().take(25) {
                        let dot_col = if ev.ok {
                            Color32::from_rgb(52, 211, 153)
                        } else {
                            Color32::from_rgb(239, 68, 68)
                        };
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (dr, _) =
                                        ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                    ui.painter().circle_filled(dr.center(), 4.5, dot_col);
                                    ui.label(
                                        RichText::new(&ev.source)
                                            .strong()
                                            .size(13.5)
                                            .color(pal.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} ms",
                                                if ev.ok { "Working" } else { "Failed" },
                                                ev.ms
                                            ))
                                            .size(12.0)
                                            .color(if ev.ok {
                                                pal.text_secondary
                                            } else {
                                                dot_col
                                            }),
                                        );
                                    });
                                });
                                if let Some(ref err) = ev.error {
                                    if !err.is_empty() {
                                        ui.label(
                                            RichText::new(err)
                                                .size(11.5)
                                                .color(Color32::from_rgb(252, 165, 165)),
                                        );
                                    }
                                }
                            });
                        ui.add_space(6.0);
                    }
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.health_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 11. AlarmSheet + AlarmRingingOverlay
    // -----------------------------------------------------------------------

    fn draw_alarm_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
    ) {
        if !self.sheets.alarm_open {
            return;
        }
        let mut cfg = self
            .sheets
            .alarm_draft
            .get_or_insert_with(|| self.player.alarm_config())
            .clone();
        let mut changed = false;
        let tele = self.platform.telemetry(0);
        let sub = cfg
            .describe_next()
            .map(|s| format!("Next alarm: {s}"))
            .unwrap_or_else(|| "Wake up to your music".into());

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "alarm_sheet",
            Some(Icon::AlarmClock),
            "Music Alarm",
            Some(&sub),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                let was_enabled = cfg.enabled;
                if setting_switch_row(
                    ui,
                    "mob_sw_alarm_on",
                    "Alarm on",
                    "Rings even when the app is closed on Android",
                    &mut cfg.enabled,
                    pal,
                ) {
                    if !was_enabled && cfg.enabled {
                        self.platform.request_notification_permission();
                    }
                    changed = true;
                    self.platform.haptic("click");
                }

                ui.add_space(10.0);

                // Large touch-friendly HH:MM Clock + Steppers
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(16.0)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!("{:02}:{:02}", cfg.hour, cfg.minute))
                                    .strong()
                                    .size(46.0)
                                    .color(pal.text_primary),
                            );
                            ui.add_space(10.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                                if pill_btn(ui, "-1h", false, pal).clicked() {
                                    cfg.hour = (cfg.hour + 23) % 24;
                                    changed = true;
                                }
                                if pill_btn(ui, "+1h", false, pal).clicked() {
                                    cfg.hour = (cfg.hour + 1) % 24;
                                    changed = true;
                                }
                                if pill_btn(ui, "-5m", false, pal).clicked() {
                                    cfg.minute = (cfg.minute + 55) % 60;
                                    changed = true;
                                }
                                if pill_btn(ui, "+5m", false, pal).clicked() {
                                    cfg.minute = (cfg.minute + 5) % 60;
                                    changed = true;
                                }
                                if pill_btn(ui, "+1m", false, pal).clicked() {
                                    cfg.minute = (cfg.minute + 1) % 60;
                                    changed = true;
                                }
                            });
                        });
                    });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("REPEAT")
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if pill_btn(ui, "Once", cfg.days.is_empty(), pal).clicked() {
                        cfg.days.clear();
                        changed = true;
                    }
                    if pill_btn(ui, "Every day", cfg.days.len() == 7, pal).clicked() {
                        cfg.days = vec![0, 1, 2, 3, 4, 5, 6];
                        changed = true;
                    }
                    if pill_btn(ui, "Weekdays", cfg.days == vec![1, 2, 3, 4, 5], pal).clicked() {
                        cfg.days = vec![1, 2, 3, 4, 5];
                        changed = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    for (d, lbl) in DAY_NAMES.iter().enumerate() {
                        let day = d as u8;
                        let active = cfg.days.contains(&day);
                        if pill_btn(ui, lbl, active, pal).clicked() {
                            if active {
                                cfg.days.retain(|x| *x != day);
                            } else {
                                cfg.days.push(day);
                                cfg.days.sort_unstable();
                            }
                            changed = true;
                        }
                    }
                });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("WAKE-UP MUSIC")
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if pill_btn(ui, "Liked songs", cfg.source_type == "liked", pal).clicked() {
                        cfg.source_type = "liked".into();
                        cfg.source_id = None;
                        cfg.source_title = None;
                        changed = true;
                    }
                    for pl in snap.playlists.iter().take(8) {
                        let act = cfg.source_type == "playlist"
                            && cfg.source_id.as_deref() == Some(pl.id.as_str());
                        if pill_btn(ui, &pl.name, act, pal).clicked() {
                            cfg.source_type = "playlist".into();
                            cfg.source_id = Some(pl.id.clone());
                            cfg.source_title = Some(pl.name.clone());
                            changed = true;
                        }
                    }
                });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("VOLUME RISES OVER")
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(secs, lbl) in &[
                        (15_u32, "15 sec"),
                        (30, "30 sec"),
                        (60, "1 min"),
                        (120, "2 min"),
                        (300, "5 min"),
                    ] {
                        if pill_btn(ui, lbl, cfg.ramp_seconds == secs, pal).clicked() {
                            cfg.ramp_seconds = secs;
                            changed = true;
                        }
                    }
                });

                ui.add_space(14.0);
                ui.label(
                    RichText::new("SNOOZE FOR")
                        .size(12.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(mins, lbl) in &[(5_u32, "5 min"), (10, "10 min"), (15, "15 min")] {
                        if pill_btn(ui, lbl, cfg.snooze_minutes == mins, pal).clicked() {
                            cfg.snooze_minutes = mins;
                            changed = true;
                        }
                    }
                });

                if cfg.enabled && !tele.can_schedule_exact_alarm {
                    ui.add_space(12.0);
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(251, 191, 36)))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "Android is restricting exact alarms, so it may ring slightly late.",
                                )
                                .size(12.5)
                                .color(pal.text_primary),
                            );
                            ui.add_space(6.0);
                            if pill_btn(ui, "Allow exact alarms", true, pal).clicked() {
                                self.platform.open_exact_alarm_settings();
                            }
                        });
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new(
                        "Keep notifications enabled for FRF Music so the alarm can wake the app over the lock screen.",
                    )
                    .size(12.0)
                    .color(pal.text_secondary),
                );

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Test Now", false, pal).clicked() {
                        self.player.trigger_alarm_playback(&cfg);
                        *close = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, "Done", true, pal).clicked() {
                            *close = true;
                        }
                    });
                });
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if changed {
            self.sheets.alarm_draft = Some(cfg.clone());
            self.player.save_alarm_and_sync(cfg, &self.platform);
            self.platform.haptic("tick");
        }
        if should_close {
            self.sheets.alarm_open = false;
        }
    }

    fn draw_alarm_ringing_overlay(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(ring) = self.player.active_alarm_ringing() else {
            return;
        };
        let screen = ctx.content_rect();
        egui::Area::new(Id::new("frf_mob_alarm_ringing_overlay"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, Sense::click());
                ui.painter()
                    .rect_filled(screen, 0.0, Color32::from_black_alpha(232));
                let card_w = 340.0_f32.min(screen.width() - 36.0);
                let card_h = 372.0_f32;
                let card_rect =
                    Rect::from_center_size(screen.center(), Vec2::new(card_w, card_h));
                let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(card_rect));
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(24))
                    .inner_margin(28.0)
                    .show(&mut card_ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let (badge_r, _) =
                                ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                            ui.painter().circle_filled(badge_r.center(), 32.0, pal.card);
                            ui.painter().circle_stroke(
                                badge_r.center(),
                                32.0,
                                Stroke::new(1.0_f32, pal.border),
                            );
                            icons::paint(
                                ui.painter(),
                                Icon::AlarmClock,
                                badge_r.center(),
                                30.0,
                                pal.highlight,
                            );

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Alarm")
                                    .size(14.0)
                                    .color(pal.text_secondary),
                            );
                            ui.label(
                                RichText::new(format!("{:02}:{:02}", ring.hour, ring.minute))
                                    .strong()
                                    .size(48.0)
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("Playing {}", ring.label))
                                    .size(14.0)
                                    .color(pal.text_secondary),
                            );

                            ui.add_space(24.0);
                            let btn_w = ui.available_width().max(200.0);
                            let (stop_r, stop_resp) =
                                ui.allocate_exact_size(Vec2::new(btn_w, 52.0), Sense::click());
                            ui.painter().rect_filled(
                                stop_r,
                                CornerRadius::same(26),
                                pal.highlight,
                            );
                            ui.painter().text(
                                stop_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "Stop",
                                egui::FontId::proportional(18.0),
                                pal.text_inverse,
                            );
                            if stop_resp.clicked() {
                                self.player.dismiss_alarm_and_sync(&self.platform);
                                self.platform.haptic("heavy");
                            }

                            ui.add_space(12.0);
                            let (snz_r, snz_resp) =
                                ui.allocate_exact_size(Vec2::new(btn_w, 46.0), Sense::click());
                            ui.painter()
                                .rect_filled(snz_r, CornerRadius::same(23), pal.card);
                            ui.painter().rect_stroke(
                                snz_r,
                                CornerRadius::same(23),
                                Stroke::new(1.0_f32, pal.border),
                                egui::StrokeKind::Inside,
                            );
                            icons::paint(
                                ui.painter(),
                                Icon::Moon,
                                Pos2::new(snz_r.center().x - 66.0, snz_r.center().y),
                                16.0,
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(snz_r.center().x + 8.0, snz_r.center().y),
                                egui::Align2::CENTER_CENTER,
                                format!("Snooze {} min", ring.snooze_minutes),
                                egui::FontId::proportional(15.0),
                                pal.text_primary,
                            );
                            if snz_resp.clicked() {
                                self.player.snooze_alarm_and_sync(&self.platform);
                                self.platform.haptic("click");
                            }
                        });
                    });
            });
    }

    // -----------------------------------------------------------------------
    // 12. DeviceSyncSheet (FRFSYNC1)
    // -----------------------------------------------------------------------

    fn draw_device_sync_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.sync_open {
            return;
        }
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "device_sync_sheet",
            Some(Icon::Smartphone),
            "Device Sync (FRFSYNC1)",
            Some("Move playlists, likes, history & stats across devices"),
            0.88,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                // 2-tab pill bar
                let half_w = ((ui.available_width() - 8.0) * 0.5).max(110.0);
                ui.horizontal(|ui| {
                    for (is_recv, lbl) in [
                        (false, "Send from this device"),
                        (true, "Receive here"),
                    ] {
                        let active = self.sheets.sync_tab_receive == is_recv;
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(half_w, 42.0), Sense::click());
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(14),
                            if active { pal.highlight } else { pal.card },
                        );
                        if !active {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(14),
                                Stroke::new(1.0_f32, pal.border),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            lbl,
                            egui::FontId::proportional(13.0),
                            if active {
                                pal.text_inverse
                            } else {
                                pal.text_secondary
                            },
                        );
                        if resp.clicked() {
                            self.sheets.sync_tab_receive = is_recv;
                            self.sheets.sync_note.clear();
                            self.platform.haptic("tick");
                        }
                        if !is_recv {
                            ui.add_space(8.0);
                        }
                    }
                });

                ui.add_space(12.0);
                if !self.sheets.sync_tab_receive {
                    // Send counts 2x2
                    let cell_w = ((ui.available_width() - 10.0) * 0.5).max(100.0);
                    let stats = [
                        ("Playlists", snap.playlists.len().to_string()),
                        ("Liked songs", snap.favorites.len().to_string()),
                        ("History", snap.recently_played.len().to_string()),
                        ("Library tracks", snap.tracks.len().to_string()),
                    ];
                    for pair in stats.chunks(2) {
                        ui.horizontal(|ui| {
                            for (i, (k, v)) in pair.iter().enumerate() {
                                egui::Frame::NONE
                                    .fill(pal.card)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(12.0)
                                    .show(ui, |ui| {
                                        ui.set_width((cell_w - 24.0).max(80.0));
                                        ui.label(
                                            RichText::new(*k)
                                                .size(12.0)
                                                .color(pal.text_secondary),
                                        );
                                        ui.label(
                                            RichText::new(v)
                                                .strong()
                                                .size(18.0)
                                                .color(pal.text_primary),
                                        );
                                    });
                                if i == 0 {
                                    ui.add_space(10.0);
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Copy or share your compressed FRFSYNC1 code, or export a sync JSON file and open it under Receive on your other device.",
                        )
                        .size(12.5)
                        .color(pal.text_secondary),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        if pill_btn(ui, "Copy FRFSYNC1 Code", true, pal).clicked() {
                            self.copy_text_android(ctx, &self.sheets.sync_send_code);
                            self.sheets.sync_note =
                                "Code copied! Paste it under Receive on your other device.".into();
                            self.platform.haptic("click");
                        }
                        if pill_btn(ui, "Share Code", false, pal).clicked() {
                            self.platform
                                .share_text("FRF Music Sync Code", &self.sheets.sync_send_code);
                        }
                        if pill_btn(ui, "Save Sync File (.json)", false, pal).clicked() {
                            match self.player.export_sync_json() {
                                Ok(raw) => {
                                    self.platform
                                        .save_backup_json("frf-music-sync.json", &raw);
                                    self.sheets.sync_note =
                                        "Choose where to save sync JSON file...".into();
                                }
                                Err(e) => self.sheets.sync_note = e,
                            }
                        }
                    });
                } else {
                    ui.label(
                        RichText::new(
                            "Paste an FRFSYNC1 code or choose a Sync .json file. Data is safely merged — nothing on this device is removed.",
                        )
                        .size(12.5)
                        .color(pal.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.sheets.sync_input).id(egui::Id::new(("mob_te", "ui_sheets", 18)))
                            .hint_text("FRFSYNC1:...")
                            .desired_rows(4)
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        if pill_btn(ui, "Paste Clipboard", false, pal).clicked() {
                            self.platform.get_clipboard("sync_paste");
                        }
                        if pill_btn(ui, "Choose Sync File", false, pal).clicked() {
                            self.sheets.backup_pick_target = BackupPickTarget::DeviceSync;
                            self.platform.pick_backup_json();
                        }
                        if pill_btn(ui, "Preview", false, pal).clicked() {
                            match self
                                .player
                                .import_sync_input(&self.sheets.sync_input, false)
                            {
                                Ok(sum) => {
                                    self.sheets.sync_preview = Some(sum);
                                    self.sheets.sync_note.clear();
                                }
                                Err(e) => {
                                    self.sheets.sync_preview = None;
                                    self.sheets.sync_note = e;
                                }
                            }
                        }
                    });

                    if let Some(ref s) = self.sheets.sync_preview.clone() {
                        ui.add_space(10.0);
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.highlight))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Ready to merge")
                                        .strong()
                                        .size(14.0)
                                        .color(pal.text_primary),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "+{} new playlists, {} updated (+{} songs), +{} likes, +{} history entries",
                                        s.playlists_new,
                                        s.playlists_updated,
                                        s.playlist_songs_added,
                                        s.likes_added,
                                        s.history_added
                                    ))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                                );
                                ui.add_space(8.0);
                                if pill_btn(ui, "Merge into this device", true, pal).clicked() {
                                    match self
                                        .player
                                        .import_sync_input(&self.sheets.sync_input, true)
                                    {
                                        Ok(res) => {
                                            self.sheets.sync_done = Some(res.clone());
                                            self.sheets.sync_preview = None;
                                            self.sheets.sync_input.clear();
                                            self.platform.haptic("click");
                                            self.show_toast(
                                                format!(
                                                    "Synced: +{} playlists, +{} likes",
                                                    res.playlists_new, res.likes_added
                                                ),
                                                now_s,
                                            );
                                            *close = true;
                                        }
                                        Err(e) => self.sheets.sync_note = e,
                                    }
                                }
                            });
                    }
                    if let Some(ref res) = self.sheets.sync_done {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!(
                                "Merged +{} playlists, +{} likes, +{} history entries.",
                                res.playlists_new, res.likes_added, res.history_added
                            ))
                            .size(13.0)
                            .color(pal.highlight),
                        );
                    }
                }

                if !self.sheets.sync_note.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(&self.sheets.sync_note)
                            .size(12.5)
                            .color(pal.highlight),
                    );
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.sync_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 13. LyricCardSheet (4:5 PNG Export & Android Share)
    // -----------------------------------------------------------------------

    fn draw_lyric_card_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(input) = self.sheets.lyric_card_input.clone() else {
            return;
        };

        // Upload preview texture once background RGBA render finishes
        if self.sheets.lyric_card_tex.is_none() {
            let pending = self
                .sheets
                .lyric_card_rgba
                .lock()
                .unwrap()
                .as_ref()
                .map(|r| match r {
                    Ok(img) => Ok(img.clone()),
                    Err(e) => Err(e.clone()),
                });
            if let Some(Ok(img)) = pending {
                let ppp = ctx.pixels_per_point().max(1.0);
                let tw = ((300.0 * ppp).round() as u32).clamp(240, img.width());
                let th = ((375.0 * ppp).round() as u32).clamp(300, img.height());
                let preview = if tw < img.width() || th < img.height() {
                    image::imageops::resize(&img, tw, th, image::imageops::FilterType::Lanczos3)
                } else {
                    img
                };
                let (pw, ph) = preview.dimensions();
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [pw as usize, ph as usize],
                    preview.as_raw(),
                );
                let handle =
                    ctx.load_texture("mob_lyric_card_preview", ci, egui::TextureOptions::LINEAR);
                self.sheets.lyric_card_tex = Some(CoverArt::from_handle(handle));
            } else if let Some(Err(err)) = pending {
                if self.sheets.lyric_card_note.is_empty() {
                    self.sheets.lyric_card_note = err;
                }
            }
        }

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let sub = format!("{} — {}", input.title, input.artist);
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "lyric_card_sheet",
            Some(Icon::Share),
            "Share Lyric Card",
            Some(&sub),
            0.92,
            pal,
            insets,
            &mut drag,
            |ui, _close| {
                let card_w = ui.available_width().min(290.0);
                let card_h = card_w * 1.25;
                ui.vertical_centered(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
                    if let Some(ref tex) = self.sheets.lyric_card_tex {
                        paint_rounded_cover(
                            ui.painter(),
                            r,
                            16.0,
                            Some(tex),
                            pal.card,
                            pal.text_secondary,
                        );
                    } else {
                        ui.painter().rect_filled(r, CornerRadius::same(16), pal.card);
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            "Rendering lyric card...",
                            egui::FontId::proportional(14.0),
                            pal.text_secondary,
                        );
                    }
                });

                if !self.sheets.lyric_card_note.is_empty() {
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(&self.sheets.lyric_card_note)
                                .size(12.5)
                                .color(pal.highlight),
                        );
                    });
                }

                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if pill_btn(ui, "Share PNG", true, pal).clicked() {
                        let maybe_img = self
                            .sheets
                            .lyric_card_rgba
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|r| r.as_ref().ok())
                            .cloned();
                        if let Some(img) = maybe_img {
                            let dir = self.platform.cache_dir().join("lyric_cards");
                            let _ = std::fs::create_dir_all(&dir);
                            let safe: String = input
                                .title
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric())
                                .take(32)
                                .collect();
                            let fname = format!(
                                "{}-lyric.png",
                                if safe.is_empty() { "frf" } else { &safe }
                            );
                            let out = dir.join(fname);
                            match save_rgba_png(&img, &out) {
                                Ok(_) => {
                                    self.platform.share_image(
                                        &out.to_string_lossy(),
                                        &format!("{} — {}", input.title, input.artist),
                                    );
                                    self.sheets.lyric_card_note = "Opening Android Share...".into();
                                }
                                Err(e) => self.sheets.lyric_card_note = e,
                            }
                        } else {
                            let txt = format!("\"{}\"\n{} - {}", input.line, input.title, input.artist);
                            self.platform.share_text(&input.title, &txt);
                        }
                        self.platform.haptic("click");
                    }
                    if pill_btn(ui, "Save PNG", false, pal).clicked() {
                        let maybe_img = self
                            .sheets
                            .lyric_card_rgba
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|r| r.as_ref().ok())
                            .cloned();
                        if let Some(img) = maybe_img {
                            let dir = self.platform.files_dir().join("lyric_cards");
                            let _ = std::fs::create_dir_all(&dir);
                            let safe: String = input
                                .title
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric())
                                .take(32)
                                .collect();
                            let fname = format!(
                                "{}-lyric.png",
                                if safe.is_empty() { "frf" } else { &safe }
                            );
                            let out = dir.join(fname);
                            match save_rgba_png(&img, &out) {
                                Ok(_) => {
                                    self.sheets.lyric_card_note =
                                        format!("Saved PNG to {}", out.display());
                                    self.show_toast("Lyric card PNG saved!", now_s);
                                }
                                Err(e) => self.sheets.lyric_card_note = e,
                            }
                        }
                        self.platform.haptic("click");
                    }
                    if pill_btn(ui, "Copy Quote", false, pal).clicked() {
                        let txt = format!("\"{}\"\n{} - {}", input.line, input.title, input.artist);
                        self.copy_text_android(ctx, &txt);
                        self.sheets.lyric_card_note = "Lyric copied to clipboard.".into();
                        self.show_toast("Lyric quote copied!", now_s);
                    }
                });
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.lyric_card_input = None;
            self.sheets.lyric_card_tex = None;
            *self.sheets.lyric_card_rgba.lock().unwrap() = None;
        }
    }

    // -----------------------------------------------------------------------
    // 14. CastSheet (UPnP / DLNA Smart TV & Speaker Discovery)
    // -----------------------------------------------------------------------

    fn draw_cast_sheet(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.cast_open {
            return;
        }
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "cast_sheet",
            Some(Icon::Cast),
            "Play on TV",
            Some("UPnP / DLNA TVs & speakers on your Wi-Fi"),
            0.80,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Scan Network", false, pal).clicked() {
                        *self.sheets.cast_devices.lock().unwrap() = None;
                        self.player
                            .discover_cast_devices(self.sheets.cast_devices.clone());
                        self.platform.haptic("tick");
                    }
                });
                ui.add_space(10.0);

                if let Some(ref cast_name) = snap.active_cast_name {
                    egui::Frame::NONE
                        .fill(with_alpha(pal.highlight, 34))
                        .stroke(Stroke::new(1.0_f32, pal.highlight))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Connected: {cast_name}"))
                                        .strong()
                                        .size(14.0)
                                        .color(pal.highlight),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_btn(ui, "Stop casting", false, pal).clicked() {
                                        self.player.stop_casting();
                                        self.show_toast("Stopped casting.", now_s);
                                        *close = true;
                                    }
                                });
                            });
                        });
                    ui.add_space(10.0);
                }

                if let Some(ref st) = *self.player.cast_status.lock().unwrap() {
                    ui.label(RichText::new(st).size(12.5).color(pal.text_secondary));
                    ui.add_space(8.0);
                }

                let devs_opt = self.sheets.cast_devices.lock().unwrap().clone();
                match devs_opt {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Looking for TVs & DLNA speakers on Wi-Fi...")
                                    .size(13.5)
                                    .color(pal.text_secondary),
                            );
                        });
                    }
                    Some(Err(err)) => {
                        ui.label(
                            RichText::new(err)
                                .size(13.0)
                                .color(Color32::from_rgb(248, 113, 113)),
                        );
                    }
                    Some(Ok(devs)) if devs.is_empty() => {
                        ui.vertical_centered(|ui| {
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new("No TVs or speakers found")
                                    .strong()
                                    .size(15.0)
                                    .color(pal.text_primary),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Turn the TV on and connect it to the same Wi-Fi as your phone. Most Samsung, LG, Sony, and DLNA speakers work.",
                                )
                                .size(12.5)
                                .color(pal.text_secondary),
                            );
                            ui.add_space(14.0);
                        });
                    }
                    Some(Ok(devs)) => {
                        for dev in devs {
                            egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(12.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(&dev.name)
                                                    .strong()
                                                    .size(14.5)
                                                    .color(pal.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(&dev.kind)
                                                    .size(12.0)
                                                    .color(pal.text_secondary),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let has_track = snap.current_track.is_some();
                                                if pill_btn(
                                                    ui,
                                                    if has_track {
                                                        "Cast"
                                                    } else {
                                                        "Play song first"
                                                    },
                                                    has_track,
                                                    pal,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(ref ct) = snap.current_track {
                                                        self.player.cast_track_to_device(
                                                            dev.clone(),
                                                            ct.clone(),
                                                        );
                                                        self.platform.haptic("click");
                                                        *close = true;
                                                    }
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(8.0);
                        }
                    }
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.cast_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 15. WelcomeScreen (Full-screen Onboarding)
    // -----------------------------------------------------------------------

    fn draw_welcome_screen(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
    ) {
        if !self.sheets.welcome_open {
            return;
        }
        let screen = ctx.content_rect();
        let top_pad = insets.top.max(28.0);
        let bot_pad = insets.bottom.max(20.0);
        let lang = snap.settings.language.as_str();
        let mut finish = false;

        egui::Area::new(Id::new("frf_mob_welcome_screen"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, 0.0, pal.primary);
                let content_rect = Rect::from_min_max(
                    Pos2::new(screen.left() + 20.0, screen.top() + top_pad),
                    Pos2::new(screen.right() - 20.0, screen.bottom() - bot_pad - 66.0),
                );
                let mut scroll_ui =
                    ui.new_child(egui::UiBuilder::new().max_rect(content_rect));

                egui::ScrollArea::vertical()
                    .id_salt("mob_welcome_scroll")
                    .auto_shrink([false, false])
                    .show(&mut scroll_ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            let (logo_r, _) =
                                ui.allocate_exact_size(Vec2::splat(78.0), Sense::hover());
                            ui.painter()
                                .circle_filled(logo_r.center(), 39.0, Color32::BLACK);
                            ui.painter().circle_stroke(
                                logo_r.center(),
                                39.0,
                                Stroke::new(1.0_f32, Color32::from_white_alpha(45)),
                            );
                            icons::paint(
                                ui.painter(),
                                Icon::ListMusic,
                                logo_r.center(),
                                36.0,
                                Color32::WHITE,
                            );
                            ui.add_space(16.0);
                            ui.label(
                                RichText::new("Welcome to FRF Music")
                                    .strong()
                                    .size(28.0)
                                    .color(pal.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(
                                    "Your music, lyrics and downloads in one place.",
                                )
                                .size(14.5)
                                .color(pal.text_secondary),
                            );
                        });

                        ui.add_space(20.0);
                        for (ico, ftitle, fdesc) in [
                            (
                                Icon::Search,
                                "Find any song",
                                "Search songs, artists, albums and community playlists.",
                            ),
                            (
                                Icon::Mic,
                                "Lyrics that follow along",
                                "Sing along with word-by-word karaoke lyrics & lyric cards.",
                            ),
                            (
                                Icon::Download,
                                "Listen offline",
                                "Download songs & playlists for background playback anywhere.",
                            ),
                        ] {
                            egui::Frame::NONE
                                .fill(pal.surface)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(16))
                                .inner_margin(12.0)
                                .show(ui, |ui| {
                                    // Every card as wide as the screen, not as wide as its text.
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (ir, _) = ui.allocate_exact_size(
                                            Vec2::splat(40.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            ir,
                                            CornerRadius::same(12),
                                            pal.card,
                                        );
                                        icons::paint(
                                            ui.painter(),
                                            ico,
                                            ir.center(),
                                            20.0,
                                            pal.highlight,
                                        );
                                        ui.add_space(10.0);
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(ftitle)
                                                    .strong()
                                                    .size(15.0)
                                                    .color(pal.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(fdesc)
                                                    .size(12.5)
                                                    .color(pal.text_secondary),
                                            );
                                        });
                                    });
                                });
                            ui.add_space(8.0);
                        }

                        ui.add_space(14.0);
                        ui.label(
                            RichText::new("THEME")
                                .size(12.0)
                                .strong()
                                .color(pal.text_secondary),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                            for th in THEMES.iter().take(6) {
                                if pill_btn(ui, th.label, snap.settings.theme == th.id, pal)
                                    .clicked()
                                {
                                    let id = th.id.to_string();
                                    self.player.update_settings_with(|s| {
                                        s.theme = id;
                                        s.use_custom_colors = false;
                                    });
                                    self.platform.haptic("tick");
                                }
                            }
                        });

                        ui.add_space(18.0);
                        ui.label(
                            RichText::new("CHOOSE YOUR LANGUAGE")
                                .size(12.0)
                                .strong()
                                .color(pal.text_secondary),
                        );
                        ui.add_space(8.0);
                        let col_w = ((ui.available_width() - 8.0) * 0.5).max(120.0);
                        for pair in LANGUAGES.chunks(2) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (i, l) in pair.iter().enumerate() {
                                    let selected = lang == l.code;
                                    let (lr, lresp) = ui.allocate_exact_size(
                                        Vec2::new(col_w, 50.0),
                                        Sense::click(),
                                    );
                                    let bg = if selected {
                                        pal.text_primary
                                    } else {
                                        pal.surface
                                    };
                                    let fg = if selected {
                                        pal.primary
                                    } else {
                                        pal.text_primary
                                    };
                                    let sub_fg = if selected {
                                        with_alpha(pal.primary, 185)
                                    } else {
                                        pal.text_secondary
                                    };
                                    ui.painter().rect_filled(lr, CornerRadius::same(12), bg);
                                    if !selected {
                                        ui.painter().rect_stroke(
                                            lr,
                                            CornerRadius::same(12),
                                            Stroke::new(1.0_f32, pal.border),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if l.native_name != l.english_name {
                                        ui.painter().text(
                                            Pos2::new(lr.left() + 12.0, lr.center().y - 8.0),
                                            egui::Align2::LEFT_CENTER,
                                            l.native_name,
                                            egui::FontId::proportional(14.0),
                                            fg,
                                        );
                                        ui.painter().text(
                                            Pos2::new(lr.left() + 12.0, lr.center().y + 10.0),
                                            egui::Align2::LEFT_CENTER,
                                            l.english_name,
                                            egui::FontId::proportional(11.0),
                                            sub_fg,
                                        );
                                    } else {
                                        ui.painter().text(
                                            Pos2::new(lr.left() + 12.0, lr.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            l.native_name,
                                            egui::FontId::proportional(14.0),
                                            fg,
                                        );
                                    }
                                    if selected {
                                        icons::paint(
                                            ui.painter(),
                                            Icon::Check,
                                            Pos2::new(lr.right() - 16.0, lr.center().y),
                                            15.0,
                                            fg,
                                        );
                                    }
                                    if lresp.clicked() {
                                        let code = l.code.to_string();
                                        let fs = snap.settings.font_style.clone();
                                        self.last_lang = code.clone();
                                        install_system_fonts_for_config(
                                            ctx,
                                            &code,
                                            &fs,
                                            self.loaded_script_fonts,
                                        );
                                        apply_font_style(ctx, &fs);
                                        self.player
                                            .update_settings_with(|s| s.language = code);
                                        self.platform.haptic("tick");
                                    }
                                    if i == 0 {
                                        ui.add_space(8.0);
                                    }
                                }
                            });
                            ui.add_space(8.0);
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("You can change this any time in Settings.")
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                        ui.add_space(16.0);
                    });

                // Sticky Bottom Get Started CTA
                let btn_rect = Rect::from_min_max(
                    Pos2::new(screen.left() + 20.0, screen.bottom() - bot_pad - 54.0),
                    Pos2::new(screen.right() - 20.0, screen.bottom() - bot_pad),
                );
                let btn_resp = ui.interact(
                    btn_rect,
                    Id::new("mob_welcome_get_started"),
                    Sense::click(),
                );
                ui.painter()
                    .rect_filled(btn_rect, CornerRadius::same(27), pal.text_primary);
                ui.painter().text(
                    btn_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Get started →",
                    egui::FontId::proportional(16.5),
                    pal.primary,
                );
                if btn_resp.clicked() {
                    finish = true;
                }
            });

        if finish {
            self.player.mark_welcome_done();
            self.sheets.welcome_open = false;
            self.platform.haptic("click");
        }
    }

    // -----------------------------------------------------------------------
    // 16. LicensesSheet
    // -----------------------------------------------------------------------

    fn draw_licenses_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
    ) {
        if !self.sheets.licenses_open {
            return;
        }
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "licenses_sheet",
            Some(Icon::Scale),
            "Open-Source Licenses",
            Some("Credits for crates and libraries in FRF Music"),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, _close| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 42.0),
                    egui::TextEdit::singleline(&mut self.sheets.licenses_query).id(egui::Id::new(("mob_te", "ui_sheets", 19)))
                        .hint_text("Find a library..."),
                );
                ui.add_space(10.0);
                let text = self.sheets.licenses_text.as_deref().unwrap_or("");
                let q = self.sheets.licenses_query.trim().to_ascii_lowercase();
                if q.is_empty() {
                    let preview = if text.len() > 24000 {
                        &text[..24000]
                    } else {
                        text
                    };
                    ui.label(
                        RichText::new(preview)
                            .monospace()
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                } else {
                    let matches: Vec<&str> = text
                        .split(
                            "\n------------------------------------------------------------------------------\n",
                        )
                        .filter(|blk| blk.to_ascii_lowercase().contains(&q))
                        .take(30)
                        .collect();
                    if matches.is_empty() {
                        ui.label(
                            RichText::new("No library matches that search.")
                                .size(13.0)
                                .color(pal.text_secondary),
                        );
                    } else {
                        for m in matches {
                            ui.label(
                                RichText::new(m)
                                    .monospace()
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                            ui.separator();
                        }
                    }
                }
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.licenses_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 17. ClearAllConfirmSheet
    // -----------------------------------------------------------------------

    fn draw_clear_all_confirm_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.clear_confirm_open {
            return;
        }
        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "clear_all_confirm_sheet",
            Some(Icon::Trash),
            "Clear All Data?",
            Some("This action cannot be undone"),
            0.52,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                ui.label(
                    RichText::new(
                        "This removes all playlists, favorites, listening history, offline downloads, and stats from this device.",
                    )
                    .size(13.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(16.0);
                let w = ui.available_width();
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Yes, Clear Everything")
                                .strong()
                                .size(15.0)
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(200, 45, 65))
                        .min_size(Vec2::new(w, 48.0))
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    self.player.clear_all_data();
                    self.collection = None;
                    self.active_artist = None;
                    self.settings_section = None;
                    self.expanded_player = false;
                    self.platform.haptic("heavy");
                    self.show_toast("All local data cleared.", now_s);
                    *close = true;
                }
                ui.add_space(8.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Cancel")
                                .strong()
                                .size(15.0)
                                .color(pal.text_primary),
                        )
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .min_size(Vec2::new(w, 46.0))
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    *close = true;
                }
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if should_close {
            self.sheets.clear_confirm_open = false;
        }
    }

    // -----------------------------------------------------------------------
    // 17b. Update available
    // -----------------------------------------------------------------------

    fn update_prompt_showing(&self) -> bool {
        !self.sheets.welcome_open
            && self
                .sheets
                .updater
                .as_ref()
                .is_some_and(|u| !matches!(u.state(), crate::update::UpdateState::Idle))
    }

    /// GitHub is asked once per start.
    fn draw_update_sheet(&mut self, ctx: &egui::Context, pal: &ThemePalette, insets: SafeAreaInsets) {
        use crate::update::{UpdateState, Updater};
        let player = self.player.clone();
        let updater = self
            .sheets
            .updater
            .get_or_insert_with(|| {
                let repaint = player.clone();
                Updater::start(
                    &player.runtime,
                    player.http.clone(),
                    "-android.apk",
                    env!("CARGO_PKG_VERSION"),
                    move || repaint.repaint(),
                )
            })
            .clone();
        if self.sheets.welcome_open {
            return;
        }
        let (release, percent, problem, file) = match updater.state() {
            UpdateState::Idle => return,
            UpdateState::Available(release) => (release, None, None, None),
            UpdateState::Downloading { release, percent } => (release, Some(percent), None, None),
            UpdateState::Failed { release, message } => (release, None, Some(message), None),
            UpdateState::Ready { release, file } => {
                (release, None, None, Some(file.to_string_lossy().into_owned()))
            }
        };
        // Open the installer by itself once; the button asks again if it was closed.
        if let Some(path) = &file {
            if !self.sheets.update_install_asked {
                self.sheets.update_install_asked = true;
                self.platform.install_apk(path);
            }
        }

        let mut start = false;
        let mut install = false;
        let subtitle = format!("FRF Music {}", release.version);
        let mut drag = (self.sheets.sheet_drag_id.take(), self.sheets.sheet_drag_y);
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "update_sheet",
            Some(Icon::Download),
            "Update available",
            Some(subtitle.as_str()),
            0.46,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                let note = match (&problem, percent, &file) {
                    (Some(message), _, _) => message.clone(),
                    (None, Some(p), _) => format!("Downloading... {p}%"),
                    (None, None, Some(_)) => {
                        "Downloaded. Android may ask you to allow installs from FRF Music.".to_string()
                    }
                    (None, None, None) => format!(
                        "You have {}. Your library and settings are kept.",
                        env!("CARGO_PKG_VERSION")
                    ),
                };
                ui.label(RichText::new(note).size(13.5).color(pal.text_secondary));
                ui.add_space(16.0);
                if let Some(p) = percent {
                    ui.add(egui::ProgressBar::new(p as f32 / 100.0).fill(pal.highlight));
                    return;
                }
                let w = ui.available_width();
                let label = if file.is_some() {
                    "Install"
                } else if problem.is_some() {
                    "Try again"
                } else {
                    "Update now"
                };
                let main = egui::Button::new(
                    RichText::new(label).strong().size(15.0).color(pal.text_inverse),
                )
                .fill(pal.highlight)
                .min_size(Vec2::new(w, 48.0))
                .corner_radius(CornerRadius::same(14));
                if ui.add(main).clicked() {
                    if file.is_some() {
                        install = true;
                    } else {
                        start = true;
                    }
                }
                ui.add_space(8.0);
                let later = egui::Button::new(
                    RichText::new("Later").strong().size(15.0).color(pal.text_primary),
                )
                .fill(pal.card)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .min_size(Vec2::new(w, 46.0))
                .corner_radius(CornerRadius::same(14));
                if ui.add(later).clicked() {
                    *close = true;
                }
            },
            None,
        );
        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if install {
            if let Some(path) = &file {
                self.platform.install_apk(path);
            }
        }
        if start {
            self.sheets.update_install_asked = false;
            let repaint = self.player.clone();
            updater.begin_download(
                &self.player.runtime,
                release,
                self.player.store.data_dir.join("updates"),
                "FRF-Music-update.apk",
                move || repaint.repaint(),
            );
        } else if should_close {
            updater.put_off();
        }
    }

    // -----------------------------------------------------------------------
    // 18. LyricsManagerSheet (LRCLIB Picker + Custom .lrc Stamper/Editor)
    // -----------------------------------------------------------------------

    fn trigger_lyrics_candidates_search(
        &self,
        ctx: &egui::Context,
        query: &str,
        target_dur: f64,
    ) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.sheets.lyrics_mgr_loading.store(true, Ordering::Relaxed);
        self.sheets.lyrics_mgr_results.lock().unwrap().clear();
        let client = self.covers.client().clone();
        let out = self.sheets.lyrics_mgr_results.clone();
        let busy = self.sheets.lyrics_mgr_loading.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let cands = search_lyrics_candidates(&client, &q, target_dur).await;
            *out.lock().unwrap() = cands;
            busy.store(false, Ordering::Relaxed);
            egui_ctx.request_repaint();
        });
    }

    fn apply_custom_lyrics_text(&mut self, track: &Track, raw: &str, now_s: f64) {
        let parsed = parse_lrc(raw);
        if parsed.is_empty() {
            self.show_toast("Lyrics text was empty.", now_s);
            return;
        }
        save_offline_lyrics(&self.player.store.data_dir, &track.title, &track.artist, raw);
        {
            let mut st = self.lyrics_state.lock().unwrap();
            st.track_id = track.id.clone();
            st.loading = false;
            st.lines = parsed;
        }
        self.lyrics_last_scrolled = (String::new(), None);
        self.lyrics_follow_paused_until = 0.0;
        self.platform.haptic("click");
        self.show_toast("Lyrics saved offline!", now_s);
    }

    fn draw_lyrics_manager_sheet(
        &mut self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let Some(track) = self.sheets.lyrics_mgr_track.clone() else {
            return;
        };
        let mut picked_raw: Option<String> = None;
        let mut do_search = false;
        let mut do_reset = false;
        let loading = self.sheets.lyrics_mgr_loading.load(Ordering::Relaxed);
        let cands = self.sheets.lyrics_mgr_results.lock().unwrap().clone();
        let target_dur = self.sheets.lyrics_mgr_duration;
        let sub = format!("{} — {}", track.title, track.artist);

        let mut drag = (
            self.sheets.sheet_drag_id.take(),
            self.sheets.sheet_drag_y,
        );
        let should_close = show_mobile_bottom_sheet(
            ctx,
            "lyrics_manager_sheet",
            Some(Icon::Mic),
            "Lyrics Versions & Editor",
            Some(&sub),
            0.90,
            pal,
            insets,
            &mut drag,
            |ui, close| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    if pill_btn(ui, "Pick Version", self.sheets.lyrics_mgr_tab == 0, pal).clicked()
                    {
                        self.sheets.lyrics_mgr_tab = 0;
                    }
                    if pill_btn(
                        ui,
                        "Custom / .lrc",
                        self.sheets.lyrics_mgr_tab == 1,
                        pal,
                    )
                    .clicked()
                    {
                        self.sheets.lyrics_mgr_tab = 1;
                    }
                    if pill_btn(ui, "Reset Auto", false, pal).clicked() {
                        do_reset = true;
                        *close = true;
                    }
                });
                ui.add_space(10.0);

                if self.sheets.lyrics_mgr_tab == 0 {
                    ui.horizontal(|ui| {
                        let ew = (ui.available_width() - 84.0).max(120.0);
                        let resp = ui.add_sized(
                            Vec2::new(ew, 42.0),
                            egui::TextEdit::singleline(&mut self.sheets.lyrics_mgr_query).id(egui::Id::new(("mob_te", "ui_sheets", 20)))
                                .hint_text("Search LRCLIB..."),
                        );
                        if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || pill_btn(ui, "Search", true, pal).clicked()
                        {
                            do_search = true;
                        }
                    });
                    ui.add_space(10.0);
                    if loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new("Searching LRCLIB versions...")
                                    .size(13.5)
                                    .color(pal.text_secondary),
                            );
                        });
                    } else if cands.is_empty() {
                        ui.label(
                            RichText::new(
                                "No candidates found. Edit the query above or switch to Custom / .lrc.",
                            )
                            .size(13.0)
                            .color(pal.text_secondary),
                        );
                    } else {
                        for c in &cands {
                            let dur_lbl = c
                                .duration_sec
                                .map(format_time)
                                .unwrap_or_else(|| "--:--".into());
                            let csub = if c.album.is_empty() {
                                format!("{} · {}", c.artist, dur_lbl)
                            } else {
                                format!("{} · {} · {}", c.artist, c.album, dur_lbl)
                            };
                            egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(10.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_max_width(
                                                (ui.available_width() - 110.0).max(100.0),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&c.title)
                                                        .strong()
                                                        .size(14.0)
                                                        .color(pal.text_primary),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(csub)
                                                        .size(12.0)
                                                        .color(pal.text_secondary),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if pill_btn(ui, "Use", true, pal).clicked() {
                                                    picked_raw = Some(c.raw.clone());
                                                    *close = true;
                                                }
                                                ui.label(
                                                    RichText::new(if c.synced {
                                                        "SYNCED"
                                                    } else {
                                                        "PLAIN"
                                                    })
                                                    .size(10.5)
                                                    .strong()
                                                    .color(if c.synced {
                                                        pal.highlight
                                                    } else {
                                                        pal.text_secondary
                                                    }),
                                                );
                                            },
                                        );
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    }
                } else {
                    let (cur_t, _) = self.player.live_timing(target_dur);
                    let mins = (cur_t / 60.0).floor() as u64;
                    let secs = (cur_t - (mins as f64) * 60.0).max(0.0);
                    let stamp = format!("[{:02}:{:05.2}]", mins, secs);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        if pill_btn(ui, &format!("+ Stamp {stamp}"), true, pal).clicked() {
                            stamp_next_unstamped_lrc_line(
                                &mut self.sheets.lyrics_mgr_custom_buf,
                                &stamp,
                            );
                            self.platform.haptic("tick");
                        }
                        if pill_btn(ui, "Load .lrc / .txt", false, pal).clicked() {
                            self.platform.pick_lrc_file(&track.id);
                        }
                        if pill_btn(ui, "Paste Clipboard", false, pal).clicked() {
                            self.platform.get_clipboard("lyrics_lrc_paste");
                        }
                    });
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.sheets.lyrics_mgr_custom_buf).id(egui::Id::new(("mob_te", "ui_sheets", 21)))
                            .desired_width(ui.available_width())
                            .desired_rows(10)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("[00:12.50] Paste synced LRC or plain lyrics..."),
                    );
                    ui.add_space(10.0);
                    if ui
                        .add_enabled(
                            !self.sheets.lyrics_mgr_custom_buf.trim().is_empty(),
                            egui::Button::new(
                                RichText::new("Save Lyrics")
                                    .strong()
                                    .size(15.0)
                                    .color(pal.text_inverse),
                            )
                            .fill(pal.highlight)
                            .min_size(Vec2::new(ui.available_width(), 46.0))
                            .corner_radius(CornerRadius::same(14)),
                        )
                        .clicked()
                    {
                        picked_raw = Some(self.sheets.lyrics_mgr_custom_buf.clone());
                        *close = true;
                    }
                }
            },
            None,
        );

        self.sheets.sheet_drag_id = drag.0;
        self.sheets.sheet_drag_y = drag.1;
        if do_search {
            let q = self.sheets.lyrics_mgr_query.clone();
            self.trigger_lyrics_candidates_search(ctx, &q, target_dur);
        }
        if let Some(raw) = picked_raw {
            self.apply_custom_lyrics_text(&track, &raw, now_s);
        } else if do_reset {
            delete_offline_lyrics(&self.player.store.data_dir, &track.title, &track.artist);
            self.reset_lyrics_cache();
            self.show_toast("Cleared saved lyrics — auto-fetching fresh match.", now_s);
        }
        if should_close {
            self.sheets.lyrics_mgr_track = None;
        }
    }
}

// ---------------------------------------------------------------------------
// Private Rendering & Formatting Helpers
// ---------------------------------------------------------------------------

fn build_stats_summary_text(stats: &crate::android_player::ListeningStatsSummary) -> String {
    let mut lines = vec![
        "FRF Music — Listening Stats".to_string(),
        format!(
            "Today: {} | Week: {} | 30d: {} | All Time: {}",
            format_duration_words(stats.today_secs),
            format_duration_words(stats.week_secs),
            format_duration_words(stats.month_secs),
            format_duration_words(stats.total_secs),
        ),
        format!(
            "Streak: {} day(s) (Longest: {} day(s))",
            stats.streak_days, stats.longest_streak
        ),
    ];
    if !stats.top_artists.is_empty() {
        lines.push("\nTop Artists:".into());
        for (i, (a, s)) in stats.top_artists.iter().take(5).enumerate() {
            lines.push(format!(
                "{}. {} ({})",
                i + 1,
                a,
                format_duration_words(*s)
            ));
        }
    }
    if !stats.top_songs.is_empty() {
        lines.push("\nTop Songs:".into());
        for (i, (t, c)) in stats.top_songs.iter().take(5).enumerate() {
            lines.push(format!("{}. {} — {} ({c}×)", i + 1, t.title, t.artist));
        }
    }
    lines.join("\n")
}

/// Interactive Catmull-Rom 5-band frequency response graph matching `EqualizerModal.tsx` & PC parity.
fn draw_eq_curve_graph(
    ui: &mut Ui,
    eq: &mut EqualizerSettings,
    changed: &mut bool,
    pal: &ThemePalette,
) {
    let graph_w = ui.available_width().max(220.0);
    let (gr, gr_resp) = ui.allocate_exact_size(Vec2::new(graph_w, 114.0), Sense::click_and_drag());
    ui.painter().rect_filled(gr, CornerRadius::same(14), pal.card);
    ui.painter().rect_stroke(
        gr,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let pad_x = 22.0_f32;
    let pad_y = 16.0_f32;
    let inner = gr.shrink2(Vec2::new(pad_x, pad_y));
    let mid_y = inner.center().y;
    let knot_xs = [0.08_f32, 0.28, 0.50, 0.72, 0.92];
    let freq_lbls = ["60Hz", "230Hz", "910Hz", "3.6kHz", "14kHz"];

    if gr_resp.clicked() || gr_resp.dragged() {
        if let Some(pos) = gr_resp.interact_pointer_pos() {
            let nx = ((pos.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
            let mut best_i = 0usize;
            let mut best_d = f32::MAX;
            for (i, &kx) in knot_xs.iter().enumerate() {
                let d = (nx - kx).abs();
                if d < best_d {
                    best_d = d;
                    best_i = i;
                }
            }
            let raw_db = ((mid_y - pos.y) / (inner.height() * 0.44).max(1.0)) * 12.0;
            let snapped = (raw_db.clamp(-12.0, 12.0) * 2.0).round() * 0.5;
            if (eq.bands[best_i] - snapped).abs() > 0.01 || !eq.enabled {
                eq.bands[best_i] = snapped;
                eq.preset = "custom".into();
                eq.enabled = true;
                *changed = true;
            }
        }
    }

    for (frac, lbl) in [(0.0_f32, "+12"), (0.5, "0"), (1.0, "-12")] {
        let y = inner.top() + inner.height() * frac;
        let col = if (frac - 0.5).abs() < 0.01 {
            with_alpha(pal.text_secondary, 95)
        } else {
            with_alpha(pal.border, 120)
        };
        ui.painter()
            .line_segment([Pos2::new(inner.left(), y), Pos2::new(inner.right(), y)], Stroke::new(1.0_f32, col));
        ui.painter().text(
            Pos2::new(gr.left() + 4.0, y),
            egui::Align2::LEFT_CENTER,
            lbl,
            egui::FontId::monospace(8.5),
            with_alpha(pal.text_secondary, 130),
        );
    }

    let knot_db: Vec<f32> = if eq.enabled {
        (0..5)
            .map(|i| {
                let lift = if i == 0 {
                    eq.bass_boost * 0.45
                } else if i == 1 {
                    eq.bass_boost * 0.2
                } else {
                    0.0
                };
                (eq.bands[i] + lift).clamp(-12.0, 12.0)
            })
            .collect()
    } else {
        vec![0.0; 5]
    };

    let catmull = |p0: f32, p1: f32, p2: f32, p3: f32, t: f32| -> f32 {
        let t2 = t * t;
        let t3 = t2 * t;
        0.5 * ((2.0 * p1)
            + (-p0 + p2) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
    };
    let eval_db = |x_norm: f32| -> f32 {
        let c = x_norm.clamp(0.0, 1.0);
        if c <= knot_xs[0] {
            return knot_db[0];
        }
        if c >= knot_xs[4] {
            return knot_db[4];
        }
        for seg in 0..4 {
            if c >= knot_xs[seg] && c <= knot_xs[seg + 1] {
                let t = (c - knot_xs[seg]) / (knot_xs[seg + 1] - knot_xs[seg]);
                return catmull(
                    knot_db[seg.saturating_sub(1)],
                    knot_db[seg],
                    knot_db[seg + 1],
                    knot_db[(seg + 2).min(4)],
                    t,
                )
                .clamp(-12.0, 12.0);
            }
        }
        0.0
    };
    let grad_color = |t: f32| -> Color32 {
        if !eq.enabled {
            return pal.text_secondary;
        }
        let c_purple = Color32::from_rgb(168, 85, 247);
        let c_pink = Color32::from_rgb(236, 72, 153);
        let c_blue = Color32::from_rgb(59, 130, 246);
        if t < 0.5 {
            blend(c_purple, c_pink, t * 2.0)
        } else {
            blend(c_pink, c_blue, (t - 0.5) * 2.0)
        }
    };

    let samples = 48usize;
    let mut curve_pts = Vec::with_capacity(samples + 1);
    for s in 0..=samples {
        let nx = s as f32 / samples as f32;
        let db = eval_db(nx);
        let px = inner.left() + inner.width() * nx;
        let py = mid_y - (db / 12.0) * (inner.height() * 0.44);
        curve_pts.push((nx, Pos2::new(px, py)));
    }
    let mut fill_mesh = egui::Mesh::default();
    for (i, &(nx, p)) in curve_pts.iter().enumerate() {
        let fc = with_alpha(grad_color(nx), 46);
        fill_mesh.colored_vertex(p, fc);
        fill_mesh.colored_vertex(Pos2::new(p.x, mid_y), Color32::TRANSPARENT);
        if i > 0 {
            let base = (i as u32 - 1) * 2;
            fill_mesh.add_triangle(base, base + 1, base + 2);
            fill_mesh.add_triangle(base + 1, base + 2, base + 3);
        }
    }
    ui.painter().add(fill_mesh);
    for w in curve_pts.windows(2) {
        let mid_t = (w[0].0 + w[1].0) * 0.5;
        let col = grad_color(mid_t);
        ui.painter()
            .line_segment([w[0].1, w[1].1], Stroke::new(5.0_f32, with_alpha(col, 48)));
        ui.painter()
            .line_segment([w[0].1, w[1].1], Stroke::new(2.5_f32, col));
    }
    for (i, &nx) in knot_xs.iter().enumerate() {
        let px = inner.left() + inner.width() * nx;
        let py = mid_y - (knot_db[i] / 12.0) * (inner.height() * 0.44);
        let pt = Pos2::new(px, py);
        let kc = grad_color(nx);
        ui.painter().circle_filled(pt, 5.0, Color32::WHITE);
        ui.painter()
            .circle_stroke(pt, 5.0, Stroke::new(2.2_f32, kc));
        ui.painter().text(
            Pos2::new(px, gr.bottom() - 7.0),
            egui::Align2::CENTER_CENTER,
            freq_lbls[i],
            egui::FontId::proportional(9.5),
            with_alpha(pal.text_secondary, 170),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_state_is_send_and_defaults_cleanly() {
        fn assert_send<T: Send>() {}
        assert_send::<SheetsState>();

        let st = init_sheets_state(true, LyricsFsLayout::default());
        assert!(st.welcome_open);
        assert!(!st.lyrics_fullscreen);
        assert_eq!(st.backup_pick_target, BackupPickTarget::LibraryBackup);
    }

    #[test]
    fn lrc_line_stamper_stamps_unstamped_lines_sequentially() {
        let mut buf = String::from("Line one\nLine two\n");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:05.00]");
        assert_eq!(buf, "[00:05.00] Line one\nLine two");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:10.25]");
        assert_eq!(buf, "[00:05.00] Line one\n[00:10.25] Line two");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:15.50]");
        assert_eq!(buf, "[00:05.00] Line one\n[00:10.25] Line two\n[00:15.50] ");
    }

    #[test]
    fn bundled_licenses_contain_gpl_and_separators() {
        let txt = default_android_licenses_text();
        assert!(txt.contains("GPL v3"));
        assert!(txt.contains("egui"));
        assert!(txt.contains("symphonia"));
    }
}
