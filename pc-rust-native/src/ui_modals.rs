use crate::cast::CastDevice;
use crate::covers::{fetch_raw_bytes, paint_rounded_cover, paint_vertical_gradient, CoverArt};
use crate::device_sync::SyncSummary;
use crate::effects::{
    collect_audio_files_recursive, run_win_open_folder_dialog, run_win_open_image_dialog,
    run_win_open_import_text_dialog, run_win_open_json_dialog, run_win_open_lyrics_dialog,
    run_win_save_csv_dialog, run_win_save_m3u_dialog, run_win_save_png_dialog,
};
use crate::i18n::{self, LANGUAGES};
use crate::icons::{self, Icon};
use crate::lyric_card::{render_lyric_card_rgba, save_rgba_png, LyricCardInput};
use crate::lyrics::{
    active_line_index, delete_offline_lyrics, parse_lrc, save_offline_lyrics,
    search_lyrics_candidates, serialize_lines_to_lrc, strip_lrc_timestamps, LyricsCandidate,
};
use crate::models::Track;
use crate::native_player::{AlarmConfig, ImportSongDraft, LyricsFsLayout, DAY_NAMES};
use crate::playlist_share::{
    encode_share_code, fetch_spotify_import_with_meta, looks_like_spotify, parse_import_text,
    pick_best_track_match, playlist_share_url, share_message, shared_song_to_direct_track,
    spotify_fallback_query, spotify_search_query, SharedPlaylist, SharedSong,
};
use crate::theme::{install_system_fonts_for_lang, with_alpha, ThemePalette, THEMES};
use crate::ui::FrfNativeApp;
use crate::ui_widgets::{
    format_time, icon_btn, icon_circle_btn, modal_menu_row, pill_btn, setting_switch_row,
    show_modal_dialog,
};
use crate::yt_native::extract_playlist_id;
use egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub struct ExtraModalsState {
    pub alarm_open: bool,
    pub alarm_draft: Option<AlarmConfig>,

    pub sync_open: bool,
    pub sync_tab_receive: bool,
    pub sync_send_code: String,
    pub sync_input: String,
    pub sync_preview: Option<SyncSummary>,
    pub sync_note: String,

    pub lyric_card_input: Option<LyricCardInput>,
    pub lyric_card_rgba: Arc<Mutex<Option<Result<image::RgbaImage, String>>>>,
    pub lyric_card_tex: Option<CoverArt>,
    pub lyric_card_note: String,
    pub lyrics_fullscreen: bool,
    pub lyrics_fs_hide_controls: bool,
    pub lyrics_fs_drag_y: f32,
    pub lyrics_fs_layout: LyricsFsLayout,

    pub playlist_menu_id: Option<String>,
    pub editing_desc_pid: Option<String>,
    pub desc_buf: String,

    pub import_name: String,
    pub import_parsed: Option<SharedPlaylist>,
    pub import_kind: String,
    pub import_notice: String,
    pub import_progress: Arc<Mutex<(usize, usize, usize)>>,
    pub import_running: Arc<AtomicBool>,

    pub clear_confirm_open: bool,
    pub updater: Option<Arc<crate::update::Updater>>,
    pub health_test_result: Arc<Mutex<Option<String>>>,
    pub health_copied_until: f64,

    pub licenses_open: bool,
    pub licenses_query: String,
    pub licenses_text: Option<String>,

    pub pl_suggestions: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    pub pl_suggestions_loading: Arc<Mutex<bool>>,
    pub pl_suggestions_auto_requested: HashSet<String>,
    pub cast_open: bool,
    pub cast_devices: Arc<Mutex<Option<Result<Vec<CastDevice>, String>>>>,
    pub welcome_open: bool,
    /// Welcome page: chosen artists (name, photo), search text, and what has been fetched.
    pub welcome_picks: Vec<(String, Option<String>)>,
    pub welcome_query: String,
    pub welcome_requested: bool,
    pub welcome_photos: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    pub welcome_results: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,

    pub import_songs_open: bool,
    pub import_songs_drafts: Vec<ImportSongDraft>,
    pub import_songs_pending: Arc<Mutex<Option<Vec<ImportSongDraft>>>>,
    pub import_songs_cover_pick: Arc<Mutex<Option<(Option<usize>, String)>>>,

    // Alternate Lyrics Picker + Custom .lrc Editor
    pub lyrics_mgr_track: Option<Track>,
    pub lyrics_mgr_duration: f64,
    pub lyrics_mgr_tab: usize,
    pub lyrics_mgr_query: String,
    pub lyrics_mgr_results: Arc<Mutex<Vec<LyricsCandidate>>>,
    pub lyrics_mgr_loading: Arc<AtomicBool>,
    pub lyrics_mgr_custom_buf: String,
    pub lyrics_mgr_pending_file: Arc<Mutex<Option<String>>>,

    // Edit Track Metadata modal
    pub edit_track_id: Option<String>,
    pub edit_track_title: String,
    pub edit_track_artist: String,
    pub edit_track_album: String,
    pub edit_track_genre: String,

    // Ctrl+K Quick Command Palette / Spotlight Switcher
    pub cmd_palette_open: bool,
    pub cmd_palette_query: String,
    pub cmd_palette_idx: usize,
    pub cmd_palette_just_opened: bool,

    pub toast: Option<(String, f64)>,
}

impl Default for ExtraModalsState {
    fn default() -> Self {
        Self {
            alarm_open: false,
            alarm_draft: None,
            sync_open: false,
            sync_tab_receive: false,
            sync_send_code: String::new(),
            sync_input: String::new(),
            sync_preview: None,
            sync_note: String::new(),
            lyric_card_input: None,
            lyric_card_rgba: Arc::new(Mutex::new(None)),
            lyric_card_tex: None,
            lyric_card_note: String::new(),
            lyrics_fullscreen: false,
            lyrics_fs_hide_controls: false,
            lyrics_fs_drag_y: 0.0,
            lyrics_fs_layout: LyricsFsLayout::default(),
            playlist_menu_id: None,
            editing_desc_pid: None,
            desc_buf: String::new(),
            import_name: String::new(),
            import_parsed: None,
            import_kind: String::new(),
            import_notice: String::new(),
            import_progress: Arc::new(Mutex::new((0, 0, 0))),
            import_running: Arc::new(AtomicBool::new(false)),
            clear_confirm_open: false,
            updater: None,
            health_test_result: Arc::new(Mutex::new(None)),
            health_copied_until: 0.0,
            licenses_open: false,
            licenses_query: String::new(),
            licenses_text: None,
            pl_suggestions: Arc::new(Mutex::new(HashMap::new())),
            pl_suggestions_loading: Arc::new(Mutex::new(false)),
            pl_suggestions_auto_requested: HashSet::new(),
            cast_open: false,
            cast_devices: Arc::new(Mutex::new(None)),
            welcome_open: false,
            welcome_picks: Vec::new(),
            welcome_query: String::new(),
            welcome_requested: false,
            welcome_photos: Default::default(),
            welcome_results: Default::default(),
            import_songs_open: false,
            import_songs_drafts: Vec::new(),
            import_songs_pending: Arc::new(Mutex::new(None)),
            import_songs_cover_pick: Arc::new(Mutex::new(None)),
            lyrics_mgr_track: None,
            lyrics_mgr_duration: 0.0,
            lyrics_mgr_tab: 0,
            lyrics_mgr_query: String::new(),
            lyrics_mgr_results: Arc::new(Mutex::new(Vec::new())),
            lyrics_mgr_loading: Arc::new(AtomicBool::new(false)),
            lyrics_mgr_custom_buf: String::new(),
            lyrics_mgr_pending_file: Arc::new(Mutex::new(None)),
            edit_track_id: None,
            edit_track_title: String::new(),
            edit_track_artist: String::new(),
            edit_track_album: String::new(),
            edit_track_genre: String::new(),
            cmd_palette_open: false,
            cmd_palette_query: String::new(),
            cmd_palette_idx: 0,
            cmd_palette_just_opened: false,
            toast: None,
        }
    }
}

impl FrfNativeApp {
    pub fn open_import_songs_modal(&mut self, paths: Vec<std::path::PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        self.extra.import_songs_open = true;
        self.extra.import_songs_drafts.clear();
        *self.extra.import_songs_pending.lock().unwrap() = None;
        *self.extra.import_songs_cover_pick.lock().unwrap() = None;

        let p = self.player.clone();
        let pending = self.extra.import_songs_pending.clone();
        let egui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let drafts = p.probe_import_drafts(paths);
            *pending.lock().unwrap() = Some(drafts);
            egui_ctx.request_repaint();
        });
    }

    pub fn close_top_extra_modal(&mut self) -> bool {
        if self.extra.cmd_palette_open {
            self.extra.cmd_palette_open = false;
            return true;
        }
        if self.extra.lyrics_mgr_track.is_some() {
            self.extra.lyrics_mgr_track = None;
            return true;
        }
        if self.extra.edit_track_id.is_some() {
            self.extra.edit_track_id = None;
            return true;
        }
        if self.extra.lyric_card_input.is_some() {
            self.extra.lyric_card_input = None;
            self.extra.lyric_card_tex = None;
            *self.extra.lyric_card_rgba.lock().unwrap() = None;
            return true;
        }
        if self.extra.lyrics_fullscreen {
            self.extra.lyrics_fullscreen = false;
            self.extra.lyrics_fs_hide_controls = false;
            return true;
        }
        if self.extra.import_songs_open {
            self.extra.import_songs_open = false;
            return true;
        }
        if self.extra.cast_open {
            self.extra.cast_open = false;
            return true;
        }
        if self.extra.alarm_open {
            self.extra.alarm_open = false;
            return true;
        }
        if self.extra.sync_open {
            self.extra.sync_open = false;
            return true;
        }
        if self.extra.licenses_open {
            self.extra.licenses_open = false;
            return true;
        }
        if self.extra.clear_confirm_open {
            self.extra.clear_confirm_open = false;
            return true;
        }
        if self.extra.playlist_menu_id.is_some() {
            self.extra.playlist_menu_id = None;
            return true;
        }
        if self.extra.welcome_open {
            self.player.mark_welcome_done();
            self.extra.welcome_open = false;
            return true;
        }
        false
    }

    pub fn open_cast_modal(&mut self) {
        self.extra.cast_open = true;
        *self.extra.cast_devices.lock().unwrap() = None;
        self.player
            .discover_cast_devices(self.extra.cast_devices.clone());
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, now_s: f64) {
        self.extra.toast = Some((msg.into(), now_s + 3.2));
    }

    pub fn open_lyric_card(&mut self, ctx: &egui::Context, input: LyricCardInput) {
        self.extra.lyric_card_note.clear();
        self.extra.lyric_card_tex = None;
        *self.extra.lyric_card_rgba.lock().unwrap() = None;
        self.extra.lyric_card_input = Some(input.clone());

        let out_arc = self.extra.lyric_card_rgba.clone();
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
            .unwrap_or_else(|e| Err(format!("Task failed: {e}")));
            *out_arc.lock().unwrap() = Some(rendered);
            egui_ctx.request_repaint();
        });
    }

    pub fn fetch_playlist_suggestions(&mut self, pid: &str, tracks: &[Track], ctx: &egui::Context) {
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
        if *self.extra.pl_suggestions_loading.lock().unwrap() {
            return;
        }
        *self.extra.pl_suggestions_loading.lock().unwrap() = true;
        let existing_ids: std::collections::HashSet<String> =
            tracks.iter().map(|t| t.id.clone()).collect();
        let p = self.player.clone();
        let map_arc = self.extra.pl_suggestions.clone();
        let ld = self.extra.pl_suggestions_loading.clone();
        let pid_c = pid.to_string();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let related = p.youtube.similar_songs(&vid).await;
            let filtered: Vec<Track> = related
                .into_iter()
                .filter(|t| !existing_ids.contains(&t.id))
                .take(8)
                .collect();
            map_arc.lock().unwrap().insert(pid_c, filtered);
            *ld.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    pub fn open_alarm_modal(&mut self) {
        self.extra.alarm_draft = Some(self.player.alarm_config());
        self.extra.alarm_open = true;
    }

    pub fn open_device_sync_modal(&mut self) {
        self.extra.sync_tab_receive = false;
        self.extra.sync_note.clear();
        self.extra.sync_input.clear();
        self.extra.sync_preview = None;
        self.extra.sync_send_code = self.player.export_sync_code().unwrap_or_default();
        self.extra.sync_open = true;
    }

    pub fn open_licenses_modal(&mut self) {
        if self.extra.licenses_text.is_none() {
            let candidates = [
                std::path::PathBuf::from("c:\\FRF\\public\\THIRD_PARTY_NOTICES.txt"),
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|d| d.join("THIRD_PARTY_NOTICES.txt")))
                    .unwrap_or_default(),
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|d| d.join("..\\..\\..\\public\\THIRD_PARTY_NOTICES.txt")))
                    .unwrap_or_default(),
            ];
            let loaded = candidates
                .into_iter()
                .find_map(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_else(|| {
                    "FRF Music Native Desktop Player (GNU GPL v3)\n\n\
                     Core Rust Crates:\n\
                     - egui / emath / epaint (MIT / Apache-2.0)\n\
                     - egui_software_backend (MIT / Apache-2.0)\n\
                     - winit / softbuffer / tray-icon / global-hotkey (Apache-2.0 / MIT)\n\
                     - cpal / symphonia (Apache-2.0 / MPL-2.0)\n\
                     - tokio / reqwest / serde / serde_json / flate2 / base64 / image / ab_glyph (MIT / Apache-2.0)\n\
                     - boa_engine (Unlicense / MIT)\n"
                        .to_string()
                });
            self.extra.licenses_text = Some(loaded);
        }
        self.extra.licenses_open = true;
    }

    pub fn render_extra_modals(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
        now_s: f64,
    ) {
        self.draw_lyrics_fullscreen_modal(ctx, snap, pal, now_s);
        self.draw_lyrics_manager_modal(ctx, pal, now_s);
        self.draw_edit_track_modal(ctx, pal, now_s);
        self.draw_command_palette_modal(ctx, snap, pal, now_s);
        self.draw_lyric_card_modal(ctx, pal);
        self.draw_playlist_menu_modal(ctx, snap, pal, now_s);
        self.draw_alarm_modal(ctx, snap, pal);
        self.draw_device_sync_modal(ctx, pal, now_s);
        self.draw_multi_import_modal(ctx, pal, now_s);
        self.draw_clear_data_modal(ctx, pal, now_s);
        self.draw_licenses_modal(ctx, pal);
        self.draw_update_modal(ctx, pal);
        self.draw_cast_modal(ctx, snap, pal, now_s);
        self.draw_import_songs_modal(ctx, pal, now_s);
        self.draw_alarm_ringing_modal(ctx, pal);

        // Floating confirmation / download / error status banner with smooth slide + fade + timer bar
        let toast_info = if let Some((msg, until)) = self.extra.toast.clone() {
            if now_s < until {
                Some((msg, Some((3.2 - (until - now_s), until - now_s))))
            } else {
                self.extra.toast = None;
                snap.download_status.clone().map(|m| (m, None))
            }
        } else {
            snap.download_status.clone().map(|m| (m, None))
        };
        if let Some((msg, timing)) = toast_info {
            let anim_dur = ctx.global_style().animation_time.max(0.0);
            let (alpha_f, y_offset, progress_opt) = match timing {
                Some((age, rem)) if anim_dur > 0.001 => {
                    let enter = (age as f32 / 0.22).clamp(0.0, 1.0);
                    let enter_e = 1.0 - (1.0 - enter).powi(3);
                    let exit = (rem as f32 / 0.28).clamp(0.0, 1.0);
                    let exit_e = exit * exit * (3.0 - 2.0 * exit);
                    let vis = enter_e.min(exit_e);
                    if enter < 1.0 || rem < 0.30 {
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    }
                    (vis, -54.0 - 22.0 * vis, Some((rem as f32 / 3.2).clamp(0.0, 1.0)))
                }
                Some((_, rem)) => (1.0, -76.0, Some((rem as f32 / 3.2).clamp(0.0, 1.0))),
                None => (1.0, -76.0, None),
            };
            egui::Area::new(egui::Id::new("frf_toast"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, y_offset))
                .show(ctx, |ui| {
                    let a = (alpha_f * 255.0).round() as u8;
                    let resp = egui::Frame::NONE
                        .fill(with_alpha(pal.card, (alpha_f * 246.0).round() as u8))
                        .stroke(Stroke::new(1.0_f32, with_alpha(pal.highlight, (alpha_f * 210.0).round() as u8)))
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(egui::Margin::symmetric(16, 8))
                        .shadow(egui::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: Color32::from_black_alpha((alpha_f * 130.0).round() as u8),
                        })
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(msg)
                                    .strong()
                                    .size(13.0)
                                    .color(with_alpha(pal.text_primary, a)),
                            );
                        });
                    let dismiss = ui
                        .interact(resp.response.rect, egui::Id::new("frf_toast_dismiss"), Sense::click())
                        .on_hover_text("Click to dismiss");
                    if dismiss.clicked() {
                        self.extra.toast = None;
                        self.player.clear_download_status();
                    }
                    if let Some(frac) = progress_opt {
                        let r = resp.response.rect;
                        let pad = 14.0_f32;
                        let bw = (r.width() - pad * 2.0).max(0.0) * frac;
                        if bw > 1.0 {
                            let y = r.bottom() - 2.5;
                            ui.painter().line_segment(
                                [Pos2::new(r.left() + pad, y), Pos2::new(r.left() + pad + bw, y)],
                                Stroke::new(2.0_f32, with_alpha(pal.highlight, (alpha_f * 180.0).round() as u8)),
                            );
                        }
                    }
                });
        }
    }

    fn draw_lyrics_fullscreen_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
        now_s: f64,
    ) {
        if !self.extra.lyrics_fullscreen {
            self.extra.lyrics_fs_drag_y = 0.0;
            return;
        }
        let Some(ref ct) = snap.current_track else {
            self.extra.lyrics_fullscreen = false;
            self.extra.lyrics_fs_hide_controls = false;
            return;
        };
        let state = self.lyrics_state.lock().unwrap().clone_or_extract();
        let offset = *self
            .lyrics_offsets
            .entry(ct.id.clone())
            .or_insert_with(|| self.player.lyric_offset(&ct.id));
        let (live_t, dur) = self.player.live_timing(snap.duration);
        let lyric_time = live_t - offset as f64 + 0.15;
        let word_time = live_t - offset as f64 + 0.05;
        let active_idx = active_line_index(&state.lines, lyric_time);
        let is_synced = crate::lyrics::has_synced_timings(&state.lines);
        let is_word_synced = crate::lyrics::has_word_timings(&state.lines);

        let cover_entry = ct.cover_url.as_deref().and_then(|u| self.covers.get_large(ctx, u));
        let cover_tex = cover_entry.as_ref().map(|(h, _)| h.clone());
        let art_pal = cover_entry.as_ref().map(|(_, a)| *a);

        let screen = ctx.content_rect();
        let wide = screen.width() >= 760.0;
        let mut layout = self.extra.lyrics_fs_layout.clone();
        let mut layout_changed = false;
        let hide_controls = self.extra.lyrics_fs_hide_controls;

        egui::Window::new("Lyrics Fullscreen")
            .order(egui::Order::Middle)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_pos(Pos2::new(screen.min.x, screen.min.y + self.extra.lyrics_fs_drag_y))
            .fixed_size(screen.size())
            .frame(egui::Frame::NONE.fill(pal.primary).inner_margin(0.0))
            .show(ctx, |ui| {
                // Cover-tinted ambient backdrop matching LyricsFullscreen.tsx blurred cover + dark scrim
                let bg_rect = ui.max_rect();
                let backdrop = if pal.is_light() { Color32::from_rgb(12, 12, 14) } else { pal.primary };
                ui.painter().rect_filled(bg_rect, CornerRadius::ZERO, backdrop);
                let bg_drag = ui.interact(bg_rect, Id::new("lfs_bg_drag_down"), Sense::drag());
                if bg_drag.dragged() {
                    self.extra.lyrics_fs_drag_y = (self.extra.lyrics_fs_drag_y + bg_drag.drag_delta().y)
                        .clamp(0.0, screen.height() * 0.75);
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if bg_drag.drag_stopped() {
                    let vy = ctx.input(|i| i.pointer.velocity().y);
                    if self.extra.lyrics_fs_drag_y >= 85.0 || (self.extra.lyrics_fs_drag_y >= 22.0 && vy >= 380.0) {
                        self.extra.lyrics_fullscreen = false;
                        self.extra.lyrics_fs_hide_controls = false;
                        self.extra.lyrics_fs_drag_y = 0.0;
                        return;
                    }
                } else if self.extra.lyrics_fs_drag_y > 0.5 {
                    self.extra.lyrics_fs_drag_y *= 0.72;
                    if self.extra.lyrics_fs_drag_y < 0.8 {
                        self.extra.lyrics_fs_drag_y = 0.0;
                    } else {
                        ctx.request_repaint();
                    }
                }
                if snap.settings.album_art_colors.unwrap_or(true) {
                    if let Some(art) = art_pal {
                        paint_vertical_gradient(
                            ui.painter(),
                            bg_rect,
                            art.dark,
                            pal.primary,
                        );
                    }
                }
                paint_vertical_gradient(
                    ui.painter(),
                    bg_rect,
                    Color32::from_black_alpha(75),
                    Color32::from_black_alpha(155),
                );

                // Top drag-down pill handle
                if !hide_controls || self.extra.lyrics_fs_drag_y > 1.0 {
                    let pill_r = Rect::from_center_size(
                        Pos2::new(bg_rect.center().x, bg_rect.top() + 12.0),
                        Vec2::new(46.0, 4.5),
                    );
                    let pill_alpha = if self.extra.lyrics_fs_drag_y >= 85.0 { 240 } else { 105 };
                    ui.painter().rect_filled(pill_r, CornerRadius::same(3), Color32::from_white_alpha(pill_alpha));
                }

                // Top-right overlay: either subtle hover corner (when controls hidden) or Reset / Hide / Exit buttons
                if hide_controls {
                    let zone = Rect::from_min_size(
                        Pos2::new(bg_rect.right() - 68.0, bg_rect.top()),
                        Vec2::splat(68.0),
                    );
                    let z_resp = ui.interact(zone, Id::new("lfs_unhide_corner"), Sense::click());
                    if z_resp.hovered() {
                        let c = Pos2::new(bg_rect.right() - 32.0, bg_rect.top() + 32.0);
                        ui.painter().circle_filled(c, 18.0, Color32::from_black_alpha(155));
                        icons::paint(ui.painter(), Icon::EyeOff, c, 17.0, Color32::WHITE);
                    }
                    if z_resp.on_hover_text("Show the buttons (H)").clicked() {
                        self.extra.lyrics_fs_hide_controls = false;
                    }
                } else {
                    egui::Area::new(Id::new("lfs_top_right"))
                        .order(egui::Order::Middle)
                        .fixed_pos(Pos2::new(bg_rect.right() - if wide { 142.0 } else { 100.0 }, bg_rect.top() + 18.0))
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                if wide
                                    && icon_circle_btn(
                                        ui,
                                        "lfs_reset_layout",
                                        Icon::Refresh,
                                        36.0,
                                        16.0,
                                        Color32::from_black_alpha(120),
                                        Color32::WHITE,
                                    )
                                    .on_hover_text("Reset the layout")
                                    .clicked()
                                {
                                    layout = LyricsFsLayout::default();
                                    layout_changed = true;
                                }
                                if icon_circle_btn(
                                    ui,
                                    "lfs_hide_btn",
                                    Icon::EyeOff,
                                    36.0,
                                    16.0,
                                    Color32::from_black_alpha(120),
                                    Color32::WHITE,
                                )
                                .on_hover_text("Hide the buttons (H)")
                                .clicked()
                                {
                                    self.extra.lyrics_fs_hide_controls = true;
                                    self.show_toast("Buttons hidden. Press H to show them, Esc to close.", now_s);
                                }
                                if icon_circle_btn(
                                    ui,
                                    "lfs_close",
                                    Icon::Minimize,
                                    36.0,
                                    16.0,
                                    Color32::from_black_alpha(120),
                                    Color32::WHITE,
                                )
                                .on_hover_text("Close fullscreen lyrics (Esc)")
                                .clicked()
                                {
                                    self.extra.lyrics_fullscreen = false;
                                    self.extra.lyrics_fs_hide_controls = false;
                                }
                            });
                        });
                }

                let pad_x = if wide { 44.0 } else { 20.0 };
                let pad_y = if wide { 32.0 } else { 18.0 };
                let inner_rect = bg_rect.shrink2(Vec2::new(pad_x, pad_y));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect));

                if wide {
                    let gap = 44.0;
                    let left_w = ((inner_rect.width() * 0.34).clamp(240.0, 420.0) * layout.cover_scale)
                        .clamp(190.0, (inner_rect.width() * 0.50).max(240.0));
                    let right_w = (inner_rect.width() - left_w - gap).max(260.0);

                    child.horizontal_top(|ui| {
                        // LEFT COLUMN: Cover scale, big album cover, title/artist, seek bar, transport controls
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, inner_rect.height()),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                let cover_sz = left_w.min((inner_rect.height() - 290.0).max(160.0));
                                let est_h = cover_sz + if hide_controls { 110.0 } else { 280.0 };
                                let top_sp = ((inner_rect.height() - est_h) * 0.45).max(8.0);
                                ui.add_space(top_sp);

                                if !hide_controls {
                                    egui::Frame::NONE
                                        .fill(Color32::from_black_alpha(110))
                                        .corner_radius(CornerRadius::same(16))
                                        .inner_margin(egui::Margin::symmetric(10, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Cover").size(11.5).color(Color32::from_white_alpha(190)));
                                                if ui.small_button("-").on_hover_text("Smaller cover").clicked() {
                                                    layout.cover_scale = ((layout.cover_scale - 0.1) * 10.0).round() / 10.0;
                                                    layout.cover_scale = layout.cover_scale.clamp(0.5, 1.5);
                                                    layout_changed = true;
                                                }
                                                ui.label(
                                                    RichText::new(format!("{}%", (layout.cover_scale * 100.0).round() as i32))
                                                        .size(11.5)
                                                        .strong()
                                                        .color(Color32::WHITE),
                                                );
                                                if ui.small_button("+").on_hover_text("Bigger cover").clicked() {
                                                    layout.cover_scale = ((layout.cover_scale + 0.1) * 10.0).round() / 10.0;
                                                    layout.cover_scale = layout.cover_scale.clamp(0.5, 1.5);
                                                    layout_changed = true;
                                                }
                                            });
                                        });
                                    ui.add_space(10.0);
                                }

                                let (ar, _) = ui.allocate_exact_size(Vec2::splat(cover_sz), Sense::hover());
                                // Soft ambient drop shadow behind cover art
                                ui.painter().rect_filled(
                                    ar.translate(Vec2::new(0.0, 10.0)).expand(4.0),
                                    CornerRadius::same(20),
                                    Color32::from_black_alpha(90),
                                );
                                paint_rounded_cover(ui.painter(), ar, 16.0, cover_tex.as_ref(), pal.card, pal.text_secondary);

                                ui.add_space(16.0);
                                let title_sz = (28.0 * layout.cover_scale).clamp(16.0, 38.0);
                                let artist_sz = (17.0 * layout.cover_scale).clamp(12.0, 24.0);
                                ui.set_max_width(left_w);
                                ui.add(
                                    egui::Label::new(RichText::new(&ct.title).strong().size(title_sz).color(Color32::WHITE))
                                        .wrap(),
                                );
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&ct.artist).size(artist_sz).color(Color32::from_white_alpha(190)),
                                    )
                                    .truncate(),
                                );

                                if !hide_controls {
                                    ui.add_space(16.0);
                                    let frac = if dur > 0.0 { (live_t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
                                    let (bar_r, bar_resp) = ui.allocate_exact_size(Vec2::new(left_w, 16.0), Sense::click_and_drag());
                                    let cy = bar_r.center().y;
                                    ui.painter().line_segment(
                                        [Pos2::new(bar_r.left(), cy), Pos2::new(bar_r.right(), cy)],
                                        Stroke::new(4.0_f32, Color32::from_white_alpha(52)),
                                    );
                                    let fill_x = bar_r.left() + bar_r.width() * frac;
                                    ui.painter().line_segment(
                                        [Pos2::new(bar_r.left(), cy), Pos2::new(fill_x, cy)],
                                        Stroke::new(4.0_f32, pal.highlight),
                                    );
                                    ui.painter().circle_filled(Pos2::new(fill_x, cy), 6.0, Color32::WHITE);
                                    if (bar_resp.clicked() || bar_resp.dragged()) && dur > 0.0 {
                                        if let Some(pos) = bar_resp.interact_pointer_pos() {
                                            let f = ((pos.x - bar_r.left()) / bar_r.width()).clamp(0.0, 1.0) as f64;
                                            self.player.seek_to(f * dur);
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format_time(live_t)).size(11.5).color(Color32::from_white_alpha(180)));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(RichText::new(format_time(dur)).size(11.5).color(Color32::from_white_alpha(180)));
                                        });
                                    });
                                    ui.add_space(12.0);
                                    ui.horizontal(|ui| {
                                        let ctrl_w = 36.0 + 22.0 + 52.0 + 22.0 + 36.0;
                                        let pad_l = ((left_w - ctrl_w) * 0.5).max(0.0);
                                        ui.add_space(pad_l);
                                        if icon_btn(ui, "lfs_prev", Icon::SkipBack, 36.0, 22.0, Color32::WHITE, Color32::from_white_alpha(28))
                                            .on_hover_text("Previous")
                                            .clicked()
                                        {
                                            self.player.previous_track();
                                        }
                                        ui.add_space(14.0);
                                        if icon_circle_btn(
                                            ui,
                                            "lfs_play",
                                            if snap.is_playing { Icon::Pause } else { Icon::Play },
                                            52.0,
                                            24.0,
                                            pal.highlight,
                                            pal.text_inverse,
                                        )
                                        .on_hover_text(if snap.is_playing { "Pause" } else { "Play" })
                                        .clicked()
                                        {
                                            self.player.toggle_play();
                                        }
                                        ui.add_space(14.0);
                                        if icon_btn(ui, "lfs_next", Icon::SkipForward, 36.0, 22.0, Color32::WHITE, Color32::from_white_alpha(28))
                                            .on_hover_text("Next")
                                            .clicked()
                                        {
                                            self.player.next_track();
                                        }
                                    });
                                }
                            },
                        );

                        ui.add_space(gap);

                        // RIGHT COLUMN: Lyrics toolbar + large word-by-word karaoke lyrics
                        ui.allocate_ui_with_layout(
                            Vec2::new(right_w, inner_rect.height()),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                if !hide_controls {
                                    let bar_id = Id::new("lfs_toolbar_w");
                                    let bar_w = ui.ctx().data(|d| d.get_temp::<f32>(bar_id)).unwrap_or(right_w);
                                    let row = ui.horizontal(|ui| {
                                        ui.add_space(((right_w - bar_w) * 0.5).max(0.0));
                                        ui.scope(|ui| {
                                        egui::Frame::NONE
                                            .fill(Color32::from_black_alpha(110))
                                            .corner_radius(CornerRadius::same(16))
                                            .inner_margin(egui::Margin::symmetric(10, 4))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Lyrics").size(11.5).color(Color32::from_white_alpha(190)));
                                                    if ui.small_button("-").on_hover_text("Smaller lyrics").clicked() {
                                                        layout.lyrics_scale = ((layout.lyrics_scale - 0.1) * 10.0).round() / 10.0;
                                                        layout.lyrics_scale = layout.lyrics_scale.clamp(0.6, 1.7);
                                                        layout_changed = true;
                                                    }
                                                    ui.label(
                                                        RichText::new(format!("{}%", (layout.lyrics_scale * 100.0).round() as i32))
                                                            .size(11.5)
                                                            .strong()
                                                            .color(Color32::WHITE),
                                                    );
                                                    if ui.small_button("+").on_hover_text("Bigger lyrics").clicked() {
                                                        layout.lyrics_scale = ((layout.lyrics_scale + 0.1) * 10.0).round() / 10.0;
                                                        layout.lyrics_scale = layout.lyrics_scale.clamp(0.6, 1.7);
                                                        layout_changed = true;
                                                    }
                                                });
                                            });
                                        if icon_btn(
                                            ui,
                                            "lfs_follow",
                                            Icon::LocateFixed,
                                            30.0,
                                            15.0,
                                            if self.lyrics_follow { pal.highlight } else { Color32::from_white_alpha(190) },
                                            Color32::from_black_alpha(105),
                                        )
                                        .on_hover_text("Auto-follow active line")
                                        .clicked()
                                        {
                                            self.lyrics_follow = !self.lyrics_follow;
                                            if self.lyrics_follow {
                                                self.lyrics_follow_paused_until = 0.0;
                                                self.lyrics_last_scrolled = (String::new(), None);
                                            }
                                        }
                                        if ui.small_button("-0.5s").on_hover_text("Show lyrics earlier").clicked() {
                                            let next = ((offset - 0.5) * 10.0).round() / 10.0;
                                            self.lyrics_offsets.insert(ct.id.clone(), next);
                                            self.player.set_lyric_offset(&ct.id, next);
                                        }
                                        let timing_lbl = if offset.abs() < 0.05 {
                                            "Timing".to_string()
                                        } else {
                                            format!("{offset:+.1}s")
                                        };
                                        ui.label(RichText::new(timing_lbl).size(12.0).color(Color32::from_white_alpha(200)));
                                        if ui.small_button("+0.5s").on_hover_text("Show lyrics later").clicked() {
                                            let next = ((offset + 0.5) * 10.0).round() / 10.0;
                                            self.lyrics_offsets.insert(ct.id.clone(), next);
                                            self.player.set_lyric_offset(&ct.id, next);
                                        }
                                        if !state.lines.is_empty()
                                            && icon_btn(
                                                ui,
                                                "lfs_copy",
                                                Icon::Copy,
                                                30.0,
                                                14.0,
                                                if now_s < self.lyrics_copied_until { pal.highlight } else { Color32::from_white_alpha(200) },
                                                Color32::from_black_alpha(105),
                                            )
                                            .on_hover_text("Copy lyrics")
                                            .clicked()
                                        {
                                            ctx.copy_text(strip_lrc_timestamps(&state.lines));
                                            self.lyrics_copied_until = now_s + 2.0;
                                        }
                                        if !state.lines.is_empty()
                                            && icon_btn(
                                                ui,
                                                "lfs_share",
                                                Icon::Share,
                                                30.0,
                                                14.0,
                                                Color32::WHITE,
                                                Color32::from_black_alpha(105),
                                            )
                                            .on_hover_text("Share lyric card")
                                            .clicked()
                                        {
                                            let idx = active_idx.unwrap_or(0).min(state.lines.len().saturating_sub(1));
                                            let before = if idx > 0 { vec![state.lines[idx - 1].text.clone()] } else { Vec::new() };
                                            let after = state.lines.get(idx + 1).map(|l| vec![l.text.clone()]).unwrap_or_default();
                                            self.open_lyric_card(
                                                ctx,
                                                LyricCardInput {
                                                    title: ct.title.clone(),
                                                    artist: ct.artist.clone(),
                                                    cover_url: ct.cover_url.clone(),
                                                    before,
                                                    line: state.lines[idx].text.clone(),
                                                    after,
                                                },
                                            );
                                        }
                                        if is_word_synced {
                                            ui.label(RichText::new("WORD-BY-WORD").size(10.5).strong().color(pal.highlight));
                                        }
                                        }).response.rect.width()
                                    });
                                    ui.ctx().data_mut(|d| d.insert_temp(bar_id, row.inner));
                                    ui.add_space(12.0);
                                }

                                let follow_paused = now_s < self.lyrics_follow_paused_until;
                                if is_synced && self.lyrics_follow && follow_paused && !hide_controls {
                                    ui.horizontal(|ui| {
                                        if pill_btn(ui, "Back to current line", true, pal).clicked() {
                                            self.lyrics_follow_paused_until = 0.0;
                                            self.lyrics_last_scrolled = (String::new(), None);
                                        }
                                    });
                                    ui.add_space(6.0);
                                }

                                let need_scroll = is_synced
                                    && self.lyrics_follow
                                    && !follow_paused
                                    && !state.lines.is_empty()
                                    && self.lyrics_last_scrolled != (ct.id.clone(), active_idx);

                                let scroll_h = ui.available_height().max(160.0);
                                ui.spacing_mut().scroll.fade.strength = 0.0;
                                let scroll_out = egui::ScrollArea::vertical()
                                    .id_salt(("lfs_scroll_wide", &ct.id))
                                    .max_height(scroll_h)
                                    .auto_shrink([false, false])
                                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                                    .show(ui, |ui| {
                                      ui.vertical_centered(|ui| {
                                        // Half a view of room, so the first and last lines can sit in the middle.
                                        ui.add_space(if is_synced { scroll_h * 0.45 } else { 24.0 });
                                        if state.loading {
                                            ui.vertical_centered(|ui| {
                                                ui.spinner();
                                                ui.label(RichText::new("Fetching lyrics...").size(18.0).color(Color32::from_white_alpha(200)));
                                            });
                                        } else if state.lines.is_empty() {
                                            ui.label(
                                                RichText::new("No lyrics available for this track.")
                                                    .size(22.0)
                                                    .color(Color32::from_white_alpha(175)),
                                            );
                                        } else {
                                            let sz = (30.0 * layout.lyrics_scale).clamp(17.0, 50.0);
                                            let line_gap = (16.0 * layout.lyrics_scale).clamp(10.0, 28.0);
                                            for (i, line) in state.lines.iter().enumerate() {
                                                let is_active = active_idx == Some(i);
                                                let is_past = active_idx.is_some_and(|a| i < a);
                                                let resp = if is_active && is_synced {
                                                    let job = FrfNativeApp::build_karaoke_job(
                                                        line,
                                                        state.lines.get(i + 1),
                                                        lyric_time,
                                                        word_time,
                                                        sz,
                                                        pal,
                                                    );
                                                    ui.add(egui::Label::new(job).wrap().sense(Sense::click()))
                                                } else {
                                                    let col = if !is_synced {
                                                        Color32::from_white_alpha(235)
                                                    } else if is_past {
                                                        Color32::from_white_alpha(110)
                                                    } else {
                                                        Color32::from_white_alpha(145)
                                                    };
                                                    ui.add(
                                                        egui::Label::new(RichText::new(&line.text).strong().size(sz).color(col))
                                                            .wrap()
                                                            .sense(Sense::click()),
                                                    )
                                                };
                                                if i == active_idx.unwrap_or(0) && need_scroll {
                                                    resp.scroll_to_me(Some(Align::Center));
                                                    self.lyrics_last_scrolled = (ct.id.clone(), active_idx);
                                                }
                                                if resp.clicked() {
                                                    if let Some(t) = line.time_sec {
                                                        self.player.seek_to((t + offset as f64).max(0.0));
                                                        self.lyrics_follow_paused_until = 0.0;
                                                        self.lyrics_last_scrolled = (String::new(), None);
                                                    }
                                                }
                                                if resp.secondary_clicked() {
                                                    let before = if i > 0 { vec![state.lines[i - 1].text.clone()] } else { Vec::new() };
                                                    let after = state.lines.get(i + 1).map(|l| vec![l.text.clone()]).unwrap_or_default();
                                                    self.open_lyric_card(
                                                        ctx,
                                                        LyricCardInput {
                                                            title: ct.title.clone(),
                                                            artist: ct.artist.clone(),
                                                            cover_url: ct.cover_url.clone(),
                                                            before,
                                                            line: line.text.clone(),
                                                            after,
                                                        },
                                                    );
                                                }
                                                ui.add_space(line_gap);
                                            }
                                        }
                                        ui.add_space(if is_synced { scroll_h * 0.55 } else { 72.0 });
                                      });
                                    });
                                if is_synced && self.lyrics_follow && ui.rect_contains_pointer(scroll_out.inner_rect) {
                                    let wheel_y = ctx.input(|i| i.smooth_scroll_delta.y);
                                    if wheel_y.abs() > 1.5 {
                                        self.lyrics_follow_paused_until = now_s + 6.0;
                                    }
                                }
                            },
                        );
                    });
                } else {
                    // Compact narrow-window layout
                    child.horizontal(|ui| {
                        let (ar, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                        paint_rounded_cover(ui.painter(), ar, 8.0, cover_tex.as_ref(), pal.card, pal.text_secondary);
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&ct.title).strong().size(17.0).color(Color32::WHITE));
                            ui.label(RichText::new(&ct.artist).size(13.0).color(Color32::from_white_alpha(190)));
                        });
                    });
                    child.add_space(12.0);
                    let follow_paused = now_s < self.lyrics_follow_paused_until;
                    let need_scroll = is_synced
                        && self.lyrics_follow
                        && !follow_paused
                        && !state.lines.is_empty()
                        && self.lyrics_last_scrolled != (ct.id.clone(), active_idx);
                    let scroll_h = (child.available_height() - if hide_controls { 8.0 } else { 64.0 }).max(140.0);
                    child.spacing_mut().scroll.fade.strength = 0.0;
                    egui::ScrollArea::vertical()
                        .id_salt(("lfs_scroll_narrow", &ct.id))
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(&mut child, |ui| {
                          ui.vertical_centered(|ui| {
                            ui.add_space(scroll_h * 0.45);
                            for (i, line) in state.lines.iter().enumerate() {
                                let is_active = active_idx == Some(i);
                                let sz = 22.0;
                                let resp = if is_active && is_synced {
                                    let job = FrfNativeApp::build_karaoke_job(line, state.lines.get(i + 1), lyric_time, word_time, sz, pal);
                                    ui.add(egui::Label::new(job).wrap().sense(Sense::click()))
                                } else {
                                    ui.add(
                                        egui::Label::new(RichText::new(&line.text).strong().size(sz).color(Color32::from_white_alpha(165)))
                                            .wrap()
                                            .sense(Sense::click()),
                                    )
                                };
                                if i == active_idx.unwrap_or(0) && need_scroll {
                                    resp.scroll_to_me(Some(Align::Center));
                                    self.lyrics_last_scrolled = (ct.id.clone(), active_idx);
                                }
                                if resp.clicked() {
                                    if let Some(t) = line.time_sec {
                                        self.player.seek_to((t + offset as f64).max(0.0));
                                    }
                                }
                                ui.add_space(12.0);
                            }
                            ui.add_space(scroll_h * 0.55);
                          });
                        });
                    if !hide_controls {
                        child.add_space(8.0);
                        child.horizontal(|ui| {
                            if icon_circle_btn(ui, "lfs_play_n", if snap.is_playing { Icon::Pause } else { Icon::Play }, 42.0, 18.0, pal.highlight, pal.text_inverse).clicked() {
                                self.player.toggle_play();
                            }
                            ui.add_space(10.0);
                            let frac = if dur > 0.0 { (live_t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
                            let (bar_r, bar_resp) = ui.allocate_exact_size(Vec2::new((ui.available_width() - 96.0).max(100.0), 14.0), Sense::click_and_drag());
                            let cy = bar_r.center().y;
                            ui.painter().line_segment([Pos2::new(bar_r.left(), cy), Pos2::new(bar_r.right(), cy)], Stroke::new(4.0_f32, Color32::from_white_alpha(52)));
                            let fill_x = bar_r.left() + bar_r.width() * frac;
                            ui.painter().line_segment([Pos2::new(bar_r.left(), cy), Pos2::new(fill_x, cy)], Stroke::new(4.0_f32, pal.highlight));
                            if (bar_resp.clicked() || bar_resp.dragged()) && dur > 0.0 {
                                if let Some(pos) = bar_resp.interact_pointer_pos() {
                                    let f = ((pos.x - bar_r.left()) / bar_r.width()).clamp(0.0, 1.0) as f64;
                                    self.player.seek_to(f * dur);
                                }
                            }
                            ui.label(RichText::new(format!("{} / {}", format_time(live_t), format_time(dur))).size(11.5).color(Color32::from_white_alpha(190)));
                        });
                    }
                }
            });

        if layout_changed {
            self.lyrics_last_scrolled = (String::new(), None);
            self.extra.lyrics_fs_layout = layout.clone();
            self.player.save_lyrics_fs_layout(layout);
        }
    }

    fn draw_lyric_card_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(ref input) = self.extra.lyric_card_input.clone() else {
            return;
        };
        // Upload Lanczos3-sized crisp preview texture once ready (keeping full 720x900 for PNG export)
        if self.extra.lyric_card_tex.is_none() {
            let pending = self.extra.lyric_card_rgba.lock().unwrap().as_ref().map(|r| match r {
                Ok(img) => Ok(img.clone()),
                Err(e) => Err(e.clone()),
            });
            if let Some(Ok(img)) = pending {
                let ppp = ctx.pixels_per_point().max(1.0);
                let tw = ((320.0 * ppp).round() as u32).clamp(320, img.width());
                let th = ((400.0 * ppp).round() as u32).clamp(400, img.height());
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
                let handle = ctx.load_texture("lyric_card_preview", ci, egui::TextureOptions::LINEAR);
                self.extra.lyric_card_tex = Some(CoverArt::from_handle(handle));
            } else if let Some(Err(err)) = pending {
                if self.extra.lyric_card_note.is_empty() {
                    self.extra.lyric_card_note = err;
                }
            }
        }

        let should_close = show_modal_dialog(
            ctx,
            "lyric_card_modal",
            Some(Icon::Share),
            "Share Lyric Card",
            Some(&format!("{} — {}", input.title, input.artist)),
            390.0,
            590.0,
            pal,
            |ui, close| {
                ui.vertical_centered(|ui| {
                    if let Some(ref tex) = self.extra.lyric_card_tex {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(320.0, 400.0), Sense::hover());
                        crate::covers::paint_rounded_cover(ui.painter(), r, 14.0, Some(tex), pal.card, pal.text_secondary);
                    } else {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(320.0, 400.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(14), pal.card);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "Rendering card...", egui::FontId::proportional(14.0), pal.text_secondary);
                    }
                });
                if !self.extra.lyric_card_note.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&self.extra.lyric_card_note).size(12.5).color(pal.highlight));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Save PNG...", true, pal).clicked() {
                        let maybe_img = self.extra.lyric_card_rgba.lock().unwrap().as_ref().and_then(|r| r.as_ref().ok()).cloned();
                        if let Some(img) = maybe_img {
                            let safe: String = input.title.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').take(32).collect();
                            let def_name = format!("{}-lyric.png", if safe.trim().is_empty() { "frf" } else { safe.trim() });
                            if let Some(path) = run_win_save_png_dialog(&def_name) {
                                self.extra.lyric_card_note = match save_rgba_png(&img, &path) {
                                    Ok(_) => format!("Saved to {}", path.display()),
                                    Err(e) => e,
                                };
                            }
                        }
                    }
                    if pill_btn(ui, "Copy Quote", false, pal).clicked() {
                        let txt = format!("\"{}\"\n{} - {}", input.line, input.title, input.artist);
                        ctx.copy_text(txt);
                        self.extra.lyric_card_note = "Lyric copied to clipboard.".into();
                    }
                    if pill_btn(ui, "Close", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
        );
        if should_close {
            self.extra.lyric_card_input = None;
            self.extra.lyric_card_tex = None;
            *self.extra.lyric_card_rgba.lock().unwrap() = None;
        }
    }

    fn draw_playlist_menu_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
        now_s: f64,
    ) {
        let Some(ref pid) = self.extra.playlist_menu_id.clone() else {
            return;
        };
        let Some(pl) = snap.playlists.iter().find(|p| &p.id == pid).cloned() else {
            self.extra.playlist_menu_id = None;
            return;
        };
        let songs: Vec<Track> = pl.track_ids.iter().filter_map(|id| snap.track_store.get(id).cloned()).collect();
        let sub = format!("{} songs", songs.len());
        let should_close = show_modal_dialog(
            ctx,
            "playlist_options_modal",
            Some(Icon::ListMusic),
            &pl.name,
            Some(&sub),
            350.0,
            560.0,
            pal,
            |ui, close| {
                if modal_menu_row(ui, "plm_open", Icon::ListMusic, "Open playlist", false, pal).clicked() {
                    self.open_playlist_collection(&pl.id);
                    *close = true;
                }
                let is_pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);
                if modal_menu_row(
                    ui,
                    "plm_pin",
                    Icon::ArrowUp,
                    if is_pinned { "Unpin from top" } else { "Pin to top" },
                    false,
                    pal,
                )
                .clicked()
                {
                    let pinned = self.player.toggle_pin_playlist(&pl.id);
                    self.show_toast(
                        if pinned { "Pinned playlist to top." } else { "Unpinned playlist." },
                        now_s,
                    );
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_play", Icon::Play, "Play", false, pal).clicked() {
                    self.player.play_queue(songs.clone(), 0);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_shuf", Icon::Shuffle, "Shuffle", snap.is_shuffle && !snap.is_smart_shuffle, pal).clicked() {
                    self.player.play_shuffled(songs.clone());
                    *close = true;
                }
                if modal_menu_row(ui, "plm_ren", Icon::Edit, "Rename playlist", false, pal).clicked() {
                    self.open_playlist_collection(&pl.id);
                    self.renaming_playlist_id = Some(pl.id.clone());
                    self.rename_buf = pl.name.clone();
                    *close = true;
                }
                if modal_menu_row(ui, "plm_desc", Icon::Info, "Edit description", false, pal).clicked() {
                    self.open_playlist_collection(&pl.id);
                    self.extra.editing_desc_pid = Some(pl.id.clone());
                    self.extra.desc_buf = pl.description.clone().unwrap_or_default();
                    *close = true;
                }
                if modal_menu_row(ui, "plm_pic", Icon::ImagePlus, "Change picture...", false, pal).clicked() {
                    let old_cover = pl.cover_url.clone();
                    let p = self.player.clone();
                    let covers = self.covers.clone();
                    let pid_c = pl.id.clone();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        if let Some(img) = run_win_open_image_dialog("Choose Playlist Cover") {
                            if let Some(old) = old_cover {
                                covers.evict(&old);
                            }
                            if let Some(new_c) = p.set_playlist_cover(&pid_c, Some(img.to_string_lossy().into_owned())) {
                                covers.evict(&new_c);
                            }
                            egui_ctx.request_repaint();
                        }
                    });
                    *close = true;
                }
                if pl.cover_url.is_some()
                    && modal_menu_row(ui, "plm_pic_rst", Icon::Trash, "Use original picture", false, pal).clicked()
                {
                    if let Some(ref old) = pl.cover_url {
                        self.covers.evict(old);
                    }
                    self.player.set_playlist_cover(&pl.id, None);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_share_url", Icon::Share, "Copy share link", false, pal).clicked() {
                    ctx.copy_text(playlist_share_url(&pl.name, &songs));
                    self.show_toast("Copied playlist share link!", now_s);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_share", Icon::Share, "Copy FRFPL1 share code", false, pal).clicked() {
                    let code = encode_share_code(&pl.name, &songs);
                    let msg = share_message(&pl.name, songs.len(), &code);
                    ctx.copy_text(msg);
                    self.show_toast("Copied playlist share code (FRFPL1)!", now_s);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_csv", Icon::Download, "Export CSV...", false, pal).clicked() {
                    let csv = self.player.export_playlist_csv(&pl.id);
                    let fname = format!("{}.csv", pl.name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"));
                    std::thread::spawn(move || {
                        if let Some(path) = run_win_save_csv_dialog(&fname) {
                            let _ = std::fs::write(path, csv);
                        }
                    });
                    self.show_toast("Choose location to save playlist CSV.", now_s);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_m3u", Icon::Download, "Export M3U...", false, pal).clicked() {
                    let m3u = self.player.export_playlist_m3u(&pl.id);
                    let fname = format!("{}.m3u", pl.name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"));
                    std::thread::spawn(move || {
                        if let Some(path) = run_win_save_m3u_dialog(&fname) {
                            let _ = std::fs::write(path, m3u);
                        }
                    });
                    self.show_toast("Choose location to save M3U playlist.", now_s);
                    *close = true;
                }
                if !songs.is_empty() && modal_menu_row(ui, "plm_dedupe", Icon::Refresh, "Remove duplicates", false, pal).clicked() {
                    let removed = self.player.deduplicate_playlist(&pl.id);
                    if removed > 0 {
                        self.show_toast(
                            format!("Removed {removed} duplicate {}.", if removed == 1 { "song" } else { "songs" }),
                            now_s,
                        );
                    } else {
                        self.show_toast("No duplicate songs found.", now_s);
                    }
                    *close = true;
                }
                if modal_menu_row(ui, "plm_dup", Icon::Duplicate, "Duplicate playlist", false, pal).clicked() {
                    self.player.duplicate_playlist(&pl.id);
                    self.show_toast("Playlist duplicated.", now_s);
                    *close = true;
                }
                if modal_menu_row(ui, "plm_del", Icon::Trash, "Delete playlist", true, pal).clicked() {
                    self.player.delete_playlist(&pl.id);
                    self.close_if_deleted_playlist(&pl.id);
                    *close = true;
                }
            },
        );
        if should_close {
            self.extra.playlist_menu_id = None;
        }
    }

    fn draw_alarm_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
    ) {
        if !self.extra.alarm_open {
            return;
        }
        let mut cfg = self.extra.alarm_draft.get_or_insert_with(|| self.player.alarm_config()).clone();
        let mut changed = false;
        let sub = cfg
            .describe_next()
            .map(|s| format!("Next alarm: {s}"))
            .unwrap_or_else(|| "Wake up to your music".into());

        let should_close = show_modal_dialog(
            ctx,
            "alarm_config_modal",
            Some(Icon::AlarmClock),
            "Alarm",
            Some(&sub),
            440.0,
            640.0,
            pal,
            |ui, close| {
                if setting_switch_row(ui, "sw_alarm_on", "Alarm on", "Play music automatically at scheduled time", &mut cfg.enabled, pal) {
                    changed = true;
                }
                ui.add_space(10.0);
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(40.0);
                            if ui.small_button("-1h").clicked() {
                                cfg.hour = (cfg.hour + 23) % 24;
                                changed = true;
                            }
                            if ui.small_button("+1h").clicked() {
                                cfg.hour = (cfg.hour + 1) % 24;
                                changed = true;
                            }
                            ui.label(RichText::new(format!("  {:02}:{:02}  ", cfg.hour, cfg.minute)).strong().size(36.0).color(pal.text_primary));
                            if ui.small_button("-5m").clicked() {
                                cfg.minute = (cfg.minute + 55) % 60;
                                changed = true;
                            }
                            if ui.small_button("+5m").clicked() {
                                cfg.minute = (cfg.minute + 5) % 60;
                                changed = true;
                            }
                            if ui.small_button("+1m").clicked() {
                                cfg.minute = (cfg.minute + 1) % 60;
                                changed = true;
                            }
                        });
                    });
                ui.add_space(12.0);
                ui.label(RichText::new("REPEAT").size(11.5).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let is_once = cfg.days.is_empty();
                    let is_every = cfg.days.len() == 7;
                    let is_wkday = cfg.days == vec![1, 2, 3, 4, 5];
                    if pill_btn(ui, "Once", is_once, pal).clicked() {
                        cfg.days.clear();
                        changed = true;
                    }
                    if pill_btn(ui, "Every day", is_every, pal).clicked() {
                        cfg.days = vec![0, 1, 2, 3, 4, 5, 6];
                        changed = true;
                    }
                    if pill_btn(ui, "Weekdays", is_wkday, pal).clicked() {
                        cfg.days = vec![1, 2, 3, 4, 5];
                        changed = true;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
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
                ui.add_space(12.0);
                ui.label(RichText::new("WAKE-UP MUSIC").size(11.5).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, "Favorites", cfg.source_type == "liked", pal).clicked() {
                        cfg.source_type = "liked".into();
                        cfg.source_id = None;
                        cfg.source_title = None;
                        changed = true;
                    }
                    for pl in snap.playlists.iter().take(6) {
                        let act = cfg.source_type == "playlist" && cfg.source_id.as_deref() == Some(pl.id.as_str());
                        if pill_btn(ui, &pl.name, act, pal).clicked() {
                            cfg.source_type = "playlist".into();
                            cfg.source_id = Some(pl.id.clone());
                            cfg.source_title = Some(pl.name.clone());
                            changed = true;
                        }
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new("VOLUME RISES OVER").size(11.5).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for &(secs, lbl) in &[(15u32, "15 sec"), (30, "30 sec"), (60, "1 min"), (120, "2 min"), (300, "5 min")] {
                        if pill_btn(ui, lbl, cfg.ramp_seconds == secs, pal).clicked() {
                            cfg.ramp_seconds = secs;
                            changed = true;
                        }
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new("SNOOZE FOR").size(11.5).strong().color(pal.text_secondary));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for &(mins, lbl) in &[(5u32, "5 min"), (10, "10 min"), (15, "15 min")] {
                        if pill_btn(ui, lbl, cfg.snooze_minutes == mins, pal).clicked() {
                            cfg.snooze_minutes = mins;
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("On this device the alarm only rings while FRF Music is running.")
                        .size(11.5)
                        .color(pal.text_secondary),
                );
                ui.add_space(10.0);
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
        );
        if changed {
            self.extra.alarm_draft = Some(cfg.clone());
            self.player.save_alarm_config(cfg);
        }
        if should_close {
            self.extra.alarm_open = false;
        }
    }

    fn draw_alarm_ringing_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        let Some(ring) = self.player.active_alarm_ringing() else {
            return;
        };
        let screen = ctx.content_rect();
        egui::Area::new(Id::new("frf_alarm_ringing_host"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(230));
                let card_w = 340.0_f32.min(screen.width() - 32.0);
                let card_h = 356.0_f32;
                let card_rect = Rect::from_center_size(screen.center(), Vec2::new(card_w, card_h));
                let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(card_rect));
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(24))
                    .inner_margin(28.0)
                    .show(&mut card_ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let (badge_r, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                            ui.painter().circle_filled(badge_r.center(), 32.0, pal.card);
                            ui.painter().circle_stroke(badge_r.center(), 32.0, Stroke::new(1.0_f32, pal.border));
                            icons::paint(ui.painter(), Icon::AlarmClock, badge_r.center(), 30.0, pal.highlight);

                            ui.add_space(10.0);
                            ui.label(RichText::new("Alarm").size(13.5).color(pal.text_secondary));
                            ui.label(
                                RichText::new(format!("{:02}:{:02}", ring.hour, ring.minute))
                                    .strong()
                                    .size(48.0)
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("Playing {}", ring.label))
                                    .size(13.5)
                                    .color(pal.text_secondary),
                            );

                            ui.add_space(22.0);
                            let btn_w = ui.available_width().max(220.0);
                            let (stop_r, stop_resp) = ui.allocate_exact_size(Vec2::new(btn_w, 48.0), Sense::click());
                            ui.painter().rect_filled(
                                stop_r,
                                CornerRadius::same(24),
                                if stop_resp.hovered() { with_alpha(pal.highlight, 225) } else { pal.highlight },
                            );
                            ui.painter().text(
                                stop_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "Stop",
                                egui::FontId::proportional(17.0),
                                pal.text_inverse,
                            );
                            if stop_resp.clicked() {
                                self.player.dismiss_alarm(false);
                            }

                            ui.add_space(10.0);
                            let (snz_r, snz_resp) = ui.allocate_exact_size(Vec2::new(btn_w, 42.0), Sense::click());
                            ui.painter().rect_filled(
                                snz_r,
                                CornerRadius::same(21),
                                if snz_resp.hovered() { pal.border } else { pal.card },
                            );
                            ui.painter().rect_stroke(
                                snz_r,
                                CornerRadius::same(21),
                                Stroke::new(1.0_f32, pal.border),
                                egui::StrokeKind::Inside,
                            );
                            let lbl = format!("Snooze {} min", ring.snooze_minutes);
                            icons::paint(
                                ui.painter(),
                                Icon::Moon,
                                Pos2::new(snz_r.center().x - 62.0, snz_r.center().y),
                                15.0,
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(snz_r.center().x + 8.0, snz_r.center().y),
                                egui::Align2::CENTER_CENTER,
                                lbl,
                                egui::FontId::proportional(14.5),
                                pal.text_primary,
                            );
                            if snz_resp.clicked() {
                                self.player.dismiss_alarm(true);
                            }
                        });
                    });
            });
    }

    fn draw_device_sync_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        if !self.extra.sync_open {
            return;
        }
        let should_close = show_modal_dialog(
            ctx,
            "device_sync_modal",
            Some(Icon::Smartphone),
            "Device Sync (FRFSYNC1)",
            Some("Share or merge playlists, likes & listening stats across devices"),
            480.0,
            540.0,
            pal,
            |ui, close| {
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Send from this PC", !self.extra.sync_tab_receive, pal).clicked() {
                        self.extra.sync_tab_receive = false;
                    }
                    if pill_btn(ui, "Receive & Merge", self.extra.sync_tab_receive, pal).clicked() {
                        self.extra.sync_tab_receive = true;
                    }
                });
                ui.add_space(10.0);
                if !self.extra.sync_tab_receive {
                    ui.label(
                        RichText::new("Transfer your playlists, likes, history, play counts & listening stats to another phone or PC.")
                            .size(12.5)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "Copy FRFSYNC1 Code", true, pal).clicked() {
                            ctx.copy_text(self.extra.sync_send_code.clone());
                            self.extra.sync_note = "Copied FRFSYNC1 code to clipboard!".into();
                        }
                        if pill_btn(ui, "Save Sync File (.json)...", false, pal).clicked() {
                            if let Some(path) = crate::effects::run_win_save_json_dialog() {
                                self.extra.sync_note = match self.player.export_sync_json() {
                                    Ok(raw) => match std::fs::write(&path, raw) {
                                        Ok(_) => format!("Saved sync file to {}", path.display()),
                                        Err(e) => format!("Save failed: {e}"),
                                    },
                                    Err(e) => e,
                                };
                            }
                        }
                    });
                } else {
                    ui.label(
                        RichText::new("Paste an FRFSYNC1 code or choose a Sync .json file to safely merge:")
                            .size(12.5)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.extra.sync_input)
                            .hint_text("FRFSYNC1z...")
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if pill_btn(ui, "Preview", false, pal).clicked() {
                            match self.player.import_sync_input(&self.extra.sync_input, false) {
                                Ok(sum) => {
                                    self.extra.sync_preview = Some(sum);
                                    self.extra.sync_note.clear();
                                }
                                Err(e) => self.extra.sync_note = e,
                            }
                        }
                        if pill_btn(ui, "Open Sync File...", false, pal).clicked() {
                            if let Some(path) = run_win_open_json_dialog() {
                                match std::fs::read_to_string(&path) {
                                    Ok(raw) => {
                                        self.extra.sync_input = raw;
                                        match self.player.import_sync_input(&self.extra.sync_input, false) {
                                            Ok(sum) => {
                                                self.extra.sync_preview = Some(sum);
                                                self.extra.sync_note = format!("Loaded {}", path.display());
                                            }
                                            Err(e) => self.extra.sync_note = e,
                                        }
                                    }
                                    Err(e) => self.extra.sync_note = e.to_string(),
                                }
                            }
                        }
                        if pill_btn(ui, "Merge into Library", true, pal).clicked() {
                            match self.player.import_sync_input(&self.extra.sync_input, true) {
                                Ok(sum) => {
                                    self.show_toast(
                                        format!("Synced: +{} new playlists, +{} likes", sum.playlists_new, sum.likes_added),
                                        now_s,
                                    );
                                    *close = true;
                                }
                                Err(e) => self.extra.sync_note = e,
                            }
                        }
                    });
                    if let Some(ref s) = self.extra.sync_preview {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!(
                                "Ready to merge: +{} new playlists, {} updated (+{} songs), +{} likes, +{} history",
                                s.playlists_new, s.playlists_updated, s.playlist_songs_added, s.likes_added, s.history_added
                            ))
                            .size(12.5)
                            .color(pal.highlight),
                        );
                    }
                }
                if !self.extra.sync_note.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&self.extra.sync_note).size(12.5).color(pal.highlight));
                }
            },
        );
        if should_close {
            self.extra.sync_open = false;
        }
    }

    fn draw_multi_import_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        if !self.import_playlist_open {
            return;
        }
        let should_close = show_modal_dialog(
            ctx,
            "multi_import_modal",
            Some(Icon::FolderPlus),
            "Import Playlist",
            Some("FRF share link, YouTube Music, Spotify, FRFPL1/FRFSG1 code, CSV or song list"),
            490.0,
            560.0,
            pal,
            |ui, _close| {
                ui.label(
                    RichText::new("Paste an FRF share link, YouTube Music URL, Spotify link, FRFPL1/FRFSG1 code, CSV, or plain song list:")
                        .size(12.5)
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.import_url_input)
                        .hint_text("https://zaxdroo.github.io/FRF-Music/share/#... | https://open.spotify.com/... | FRFPL1:...")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if pill_btn(ui, "Choose CSV / TXT File...", false, pal).clicked() {
                        if let Some(p) = run_win_open_import_text_dialog() {
                            if let Ok(raw) = std::fs::read_to_string(&p) {
                                self.import_url_input = raw;
                                let def = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported Playlist");
                                if let Some((pl, kind)) = parse_import_text(&self.import_url_input, def) {
                                    self.extra.import_name = pl.name.clone();
                                    self.extra.import_kind = kind.into();
                                    self.extra.import_parsed = Some(pl);
                                    self.extra.import_notice.clear();
                                }
                            }
                        }
                    }

                    let is_importing = self.extra.import_running.load(Ordering::Relaxed);
                    let import_label = if is_importing {
                        "Importing..."
                    } else {
                        "Import / Analyse"
                    };
                    if ui
                        .add_enabled_ui(!is_importing, |ui| {
                            pill_btn(ui, import_label, true, pal)
                        })
                        .inner
                        .clicked()
                    {
                        let raw = self.import_url_input.trim().to_string();
                        if looks_like_spotify(&raw) {
                            if self
                                .extra
                                .import_running
                                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                            {
                                *self.import_status.lock().unwrap() =
                                    Some("Reading public Spotify playlist...".into());
                                *self.extra.import_progress.lock().unwrap() = (0, 0, 0);
                                let client = self.player.youtube.client.clone();
                                let p = self.player.clone();
                                let st = self.import_status.clone();
                                let running = self.extra.import_running.clone();
                                let prog = self.extra.import_progress.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    match fetch_spotify_import_with_meta(&client, &raw).await {
                                        Ok((sp, trunc, source_tag)) => {
                                            let (found, missed) = match_songs_concurrently(
                                                &p,
                                                &sp.songs,
                                                &prog,
                                                &st,
                                                &egui_ctx,
                                                "Matching Spotify tracks on YTM",
                                            )
                                            .await;
                                            if found.is_empty() {
                                                *st.lock().unwrap() = Some(
                                                    "No Spotify songs matched on YouTube Music."
                                                        .into(),
                                                );
                                            } else {
                                                let desc = format!(
                                                    "Imported from Spotify [{source_tag}]"
                                                );
                                                let n = found.len();
                                                let updated = p.upsert_imported_playlist(
                                                    &sp.name,
                                                    &desc,
                                                    Some(&source_tag),
                                                    found,
                                                );
                                                let verb = if updated {
                                                    "Updated existing"
                                                } else {
                                                    "Imported"
                                                };
                                                let tail = if trunc {
                                                    " (first 100 from Spotify embed)"
                                                } else {
                                                    ""
                                                };
                                                let miss_txt = if missed > 0 {
                                                    format!(", {missed} missed")
                                                } else {
                                                    String::new()
                                                };
                                                *st.lock().unwrap() = Some(format!(
                                                    "{verb} '{name}' with {n} tracks{miss_txt}{tail}.",
                                                    name = sp.name
                                                ));
                                            }
                                        }
                                        Err(e) => {
                                            *st.lock().unwrap() = Some(e);
                                        }
                                    }
                                    running.store(false, Ordering::Release);
                                    egui_ctx.request_repaint();
                                });
                            }
                        } else if raw.contains("list=")
                            || (!raw.contains(' ')
                                && !raw.contains('\n')
                                && (raw.starts_with("PL")
                                    || raw.starts_with("VL")
                                    || raw.starts_with("OLAK")))
                        {
                            let pid = extract_playlist_id(&raw);
                            if !pid.is_empty()
                                && self
                                    .extra
                                    .import_running
                                    .compare_exchange(
                                        false,
                                        true,
                                        Ordering::AcqRel,
                                        Ordering::Acquire,
                                    )
                                    .is_ok()
                            {
                                *self.import_status.lock().unwrap() =
                                    Some("Fetching YouTube Music playlist...".into());
                                *self.extra.import_progress.lock().unwrap() = (0, 0, 0);
                                let p = self.player.clone();
                                let st = self.import_status.clone();
                                let running = self.extra.import_running.clone();
                                let egui_ctx = ctx.clone();
                                self.player.runtime.spawn(async move {
                                    let tracks = p.youtube.fetch_playlist_tracks(&pid).await;
                                    if tracks.is_empty() {
                                        *st.lock().unwrap() = Some(
                                            "Could not find public tracks for that playlist."
                                                .into(),
                                        );
                                    } else {
                                        let n = tracks.len();
                                        let source_tag = format!("ytm:playlist:{pid}");
                                        let desc = format!(
                                            "Imported from YouTube Music [{source_tag}]"
                                        );
                                        let updated = p.upsert_imported_playlist(
                                            &format!("Imported Playlist ({n})"),
                                            &desc,
                                            Some(&source_tag),
                                            tracks,
                                        );
                                        let verb = if updated { "Updated" } else { "Imported" };
                                        *st.lock().unwrap() = Some(format!(
                                            "{verb} playlist with {n} songs."
                                        ));
                                    }
                                    running.store(false, Ordering::Release);
                                    egui_ctx.request_repaint();
                                });
                            }
                        } else if let Some((pl, kind)) = parse_import_text(&raw, "Imported Playlist")
                        {
                            self.extra.import_name = pl.name.clone();
                            self.extra.import_kind = kind.into();
                            self.extra.import_parsed = Some(pl);
                            self.extra.import_notice.clear();
                        } else {
                            *self.import_status.lock().unwrap() = Some(
                                "Unrecognized link, FRFPL1 code, CSV, or song list.".into(),
                            );
                        }
                    }
                });

                if self.extra.import_running.load(Ordering::Relaxed) {
                    let (done, total, _missed) = *self.extra.import_progress.lock().unwrap();
                    if total > 0 {
                        ui.add_space(8.0);
                        let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(f32::INFINITY)
                                .fill(pal.highlight),
                        );
                    }
                }

                if let Some(pl) = self.extra.import_parsed.clone() {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Playlist name:");
                        ui.add(egui::TextEdit::singleline(&mut self.extra.import_name).desired_width(260.0));
                    });
                    ui.label(RichText::new(format!("{} songs detected ({})", pl.songs.len(), self.extra.import_kind)).size(12.0).color(pal.text_secondary));
                    ui.add_space(6.0);
                    if !self.extra.import_running.load(Ordering::Relaxed)
                        && pill_btn(ui, "Add to Library Now", true, pal).clicked()
                        && self
                            .extra
                            .import_running
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                    {
                        let target_name = if self.extra.import_name.trim().is_empty() {
                            pl.name.clone()
                        } else {
                            self.extra.import_name.trim().to_string()
                        };
                        let p = self.player.clone();
                        let st = self.import_status.clone();
                        let running = self.extra.import_running.clone();
                        let prog = self.extra.import_progress.clone();
                        let egui_ctx = ctx.clone();
                        self.extra.import_parsed = None;
                        self.player.runtime.spawn(async move {
                            let (found, missed) = match_songs_concurrently(
                                &p,
                                &pl.songs,
                                &prog,
                                &st,
                                &egui_ctx,
                                "Importing",
                            )
                            .await;
                            if !found.is_empty() {
                                let n = found.len();
                                let updated = p.upsert_imported_playlist(
                                    &target_name,
                                    "Imported playlist",
                                    None,
                                    found,
                                );
                                let verb = if updated { "Updated" } else { "Created" };
                                let miss_txt = if missed > 0 {
                                    format!(" ({missed} missed)")
                                } else {
                                    String::new()
                                };
                                *st.lock().unwrap() = Some(format!(
                                    "{verb} '{target_name}' with {n} songs{miss_txt}."
                                ));
                            } else {
                                *st.lock().unwrap() = Some("No matching tracks found.".into());
                            }
                            running.store(false, Ordering::Release);
                            egui_ctx.request_repaint();
                        });
                    }
                }

                if let Some(ref st) = *self.import_status.lock().unwrap() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(st).size(12.5).color(pal.highlight));
                }
            },
        );
        if should_close {
            let _ = now_s;
            self.import_playlist_open = false;
            self.extra.import_parsed = None;
            *self.import_status.lock().unwrap() = None;
        }
    }

    /// "Update available": GitHub is checked on start and every 30 minutes.
    fn draw_update_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        use crate::update::{UpdateState, Updater};
        let player = self.player.clone();
        let updater = self
            .extra
            .updater
            .get_or_insert_with(|| {
                let repaint = player.clone();
                Updater::start(
                    &player.runtime,
                    player.http.clone(),
                    "-windows.exe",
                    env!("CARGO_PKG_VERSION"),
                    move || repaint.repaint(),
                )
            })
            .clone();
        if self.extra.welcome_open {
            return;
        }
        let (release, percent, problem) = match updater.state() {
            UpdateState::Idle => return,
            UpdateState::Available(release) => (release, None, None),
            UpdateState::Downloading { release, percent } => (release, Some(percent), None),
            UpdateState::Failed { release, message } => (release, None, Some(message)),
            UpdateState::Ready { release, file } => {
                self.install_update(&updater, release, &file);
                return;
            }
        };

        let mut start = false;
        let subtitle = format!("FRF Music {}", release.version);
        let should_close = show_modal_dialog(
            ctx,
            "update_modal",
            Some(Icon::Download),
            "Update available",
            Some(subtitle.as_str()),
            420.0,
            260.0,
            pal,
            |ui, close| {
                let note = match (&problem, percent) {
                    (Some(message), _) => message.clone(),
                    (None, Some(p)) => format!("Downloading... {p}%. The app restarts when it is done."),
                    (None, None) => format!(
                        "You have {}. Your library and settings are kept. Updates are checked every 30 minutes.",
                        env!("CARGO_PKG_VERSION")
                    ),
                };
                ui.label(RichText::new(note).size(13.0).color(pal.text_secondary));
                ui.add_space(16.0);
                if let Some(p) = percent {
                    ui.add(egui::ProgressBar::new(p as f32 / 100.0).fill(pal.highlight));
                    return;
                }
                ui.horizontal(|ui| {
                    let label = if problem.is_some() { "Try again" } else { "Update now" };
                    if pill_btn(ui, label, true, pal).clicked() {
                        start = true;
                    }
                    if problem.is_some() && pill_btn(ui, "Downloads page", false, pal).clicked() {
                        let _ = std::process::Command::new("explorer")
                            .arg("https://github.com/zaxdroo/FRF-Music/releases")
                            .spawn();
                    }
                    if pill_btn(ui, "Later", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
        );
        if start {
            let repaint = self.player.clone();
            updater.begin_download(
                &self.player.runtime,
                release,
                self.player.store.data_dir.join("updates"),
                "FRF-Music-update.exe",
                move || repaint.repaint(),
            );
        } else if should_close {
            updater.put_off();
        }
    }

    /// Puts the downloaded exe in this one's place and starts it.
    fn install_update(
        &self,
        updater: &crate::update::Updater,
        release: crate::update::Release,
        file: &std::path::Path,
    ) {
        let result = std::env::current_exe().and_then(|exe| {
            self.player.persist_session();
            crate::update::replace_exe(file, &exe)?;
            std::process::Command::new(&exe).arg("--after-update").spawn()?;
            Ok(())
        });
        match result {
            Ok(()) => {
                crate::win_integration::clear_tray_icon();
                std::process::exit(0);
            }
            Err(e) => updater.fail(
                release,
                format!("Could not replace the app ({e}). Get it from the downloads page."),
            ),
        }
    }

    fn draw_clear_data_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        if !self.extra.clear_confirm_open {
            return;
        }
        let should_close = show_modal_dialog(
            ctx,
            "clear_data_modal",
            Some(Icon::Trash),
            "Clear All Data?",
            Some("This action cannot be undone"),
            400.0,
            260.0,
            pal,
            |ui, close| {
                ui.label(
                    RichText::new("This removes all playlists, favorites, listening history, offline downloads, and stats from this PC.")
                        .size(13.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Yes, Clear Everything").strong().color(Color32::WHITE))
                                .fill(Color32::from_rgb(200, 45, 65))
                                .corner_radius(CornerRadius::same(18)),
                        )
                        .clicked()
                    {
                        self.player.clear_all_data();
                        self.clear_collection();
                        self.show_toast("All local data cleared.", now_s);
                        *close = true;
                    }
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                });
            },
        );
        if should_close {
            self.extra.clear_confirm_open = false;
        }
    }

    fn draw_licenses_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette) {
        if !self.extra.licenses_open {
            return;
        }
        let should_close = show_modal_dialog(
            ctx,
            "licenses_modal",
            Some(Icon::Scale),
            "Open-Source Licenses",
            Some("Third-party crates and libraries credited in FRF Music"),
            640.0,
            580.0,
            pal,
            |ui, _close| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.extra.licenses_query)
                        .hint_text("Filter libraries...")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);
                let text = self.extra.licenses_text.as_deref().unwrap_or("");
                let q = self.extra.licenses_query.trim().to_ascii_lowercase();
                if q.is_empty() {
                    let preview = if text.len() > 24000 { &text[..24000] } else { text };
                    ui.label(RichText::new(preview).monospace().size(11.0).color(pal.text_secondary));
                    if text.len() > 24000 {
                        ui.label(RichText::new("(Showing first 24 KB — type above to filter specific packages)").size(11.5).color(pal.highlight));
                    }
                } else {
                    let matches: Vec<&str> = text
                        .split("\n------------------------------------------------------------------------------\n")
                        .filter(|blk| blk.to_ascii_lowercase().contains(&q))
                        .take(25)
                        .collect();
                    if matches.is_empty() {
                        ui.label("No matching libraries.");
                    } else {
                        for m in matches {
                            ui.label(RichText::new(m).monospace().size(11.0).color(pal.text_secondary));
                            ui.separator();
                        }
                    }
                }
            },
        );
        if should_close {
            self.extra.licenses_open = false;
        }
    }

    fn draw_cast_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
        now_s: f64,
    ) {
        if !self.extra.cast_open {
            return;
        }
        let should_close = show_modal_dialog(
            ctx,
            "cast_devices_modal",
            Some(Icon::Cast),
            "Play on TV / UPnP Speaker",
            Some("Stream audio to compatible Smart TVs & DLNA speakers on your LAN"),
            440.0,
            480.0,
            pal,
            |ui, _close| {
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Scan Network", false, pal).clicked() {
                        *self.extra.cast_devices.lock().unwrap() = None;
                        self.player
                            .discover_cast_devices(self.extra.cast_devices.clone());
                    }
                });
                ui.add_space(8.0);

                if let Some(ref cast_name) = snap.active_cast_name {
                    egui::Frame::NONE
                        .fill(with_alpha(pal.highlight, 34))
                        .stroke(Stroke::new(1.0_f32, pal.highlight))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Connected: {cast_name}"))
                                        .strong()
                                        .size(12.5)
                                        .color(pal.highlight),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_btn(ui, "Disconnect", false, pal).clicked() {
                                        self.player.stop_casting();
                                        self.show_toast("Disconnected from TV/speaker.", now_s);
                                    }
                                });
                            });
                        });
                    ui.add_space(8.0);
                }

                if let Some(ref st) = *self.player.cast_status.lock().unwrap() {
                    ui.label(RichText::new(st).size(12.0).color(pal.text_secondary));
                    ui.add_space(6.0);
                }

                let devs_opt = self.extra.cast_devices.lock().unwrap().clone();
                match devs_opt {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new("Scanning local Wi-Fi / LAN (UPnP / DLNA)...")
                                    .size(13.0)
                                    .color(pal.text_secondary),
                            );
                        });
                    }
                    Some(Err(err)) => {
                        ui.label(RichText::new(err).color(Color32::from_rgb(230, 95, 95)).size(12.5));
                    }
                    Some(Ok(devs)) if devs.is_empty() => {
                        ui.label(
                            RichText::new(
                                "No UPnP / DLNA Smart TVs or speakers replied on this LAN.\n\
                                 Ensure TV/speaker is on the same Wi-Fi/subnet with UPnP/DLNA enabled.",
                            )
                            .size(12.5)
                            .color(pal.text_secondary),
                        );
                    }
                    Some(Ok(devs)) => {
                        for dev in devs {
                            egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&dev.name).strong().size(13.5));
                                            ui.label(
                                                RichText::new(format!("{} • {}", dev.kind, dev.location))
                                                    .size(11.0)
                                                    .color(pal.text_secondary),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let has_track = snap.current_track.is_some();
                                            if ui
                                                .add_enabled(
                                                    has_track,
                                                    egui::Button::new(
                                                        RichText::new(if has_track { "Cast" } else { "Play song first" })
                                                            .strong()
                                                            .size(12.0),
                                                    )
                                                    .fill(pal.highlight)
                                                    .corner_radius(CornerRadius::same(14)),
                                                )
                                                .clicked()
                                            {
                                                if let Some(ref ct) = snap.current_track {
                                                    self.player.cast_track_to_device(dev.clone(), ct.clone());
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    }
                }
            },
        );
        if should_close {
            self.extra.cast_open = false;
        }
    }

    /// First-launch page: pick the artists you like (or skip).
    pub(crate) fn draw_welcome_page(&mut self, ui: &mut egui::Ui, pal: &ThemePalette) {
        const POPULAR: [&str; 18] = [
            "The Weeknd", "Taylor Swift", "Drake", "Billie Eilish", "Bad Bunny", "Kendrick Lamar",
            "SZA", "Olivia Rodrigo", "Post Malone", "Dua Lipa", "Arctic Monkeys", "Lana Del Rey",
            "Travis Scott", "Ariana Grande", "Tyler, The Creator", "Fuerza Regida", "BTS", "Juice WRLD",
        ];
        let ctx = ui.ctx().clone();
        if !self.extra.welcome_requested && !self.player.offline_only() {
            self.extra.welcome_requested = true;
            for name in POPULAR {
                let youtube = self.player.youtube.clone();
                let photos = self.extra.welcome_photos.clone();
                let egui_ctx = ctx.clone();
                self.player.runtime.spawn(async move {
                    if let Some(a) = youtube.search_artists(name).await.into_iter().next() {
                        photos.lock().unwrap().insert(name.to_string(), a.thumbnail);
                        egui_ctx.request_repaint();
                    }
                });
            }
        }
        let photos = self.extra.welcome_photos.lock().unwrap().clone();
        let results = self.extra.welcome_results.lock().unwrap().clone();
        let mut done = false;
        let mut skip = false;
        let mut search = false;

        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Welcome to FRF Music").strong().size(30.0).color(pal.text_primary));
            ui.label(RichText::new("Who do you listen to? Pick a few and Home will start with their music.").size(14.0).color(pal.text_secondary));
            ui.add_space(12.0);
            let typed = ui.add(egui::TextEdit::singleline(&mut self.extra.welcome_query).hint_text("Search for any artist, then press Enter").desired_width(360.0));
            search = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(8.0);
            let current = self.player.cached_snapshot().settings.language.clone();
            let shown_lang = LANGUAGES.iter().find(|l| l.code == current).map(|l| l.native_name).unwrap_or("English");
            // A fixed-size slot so the drop-down sits in the middle too.
            ui.allocate_ui(Vec2::new(170.0, 30.0), |ui| {
                egui::ComboBox::from_id_salt("welcome_language").selected_text(format!("Language: {shown_lang}")).show_ui(ui, |ui| {
                    for l in LANGUAGES {
                        if ui.selectable_label(l.code == current, l.native_name).clicked() {
                            let code = l.code.to_string();
                            install_system_fonts_for_lang(&ctx, &code);
                            self.player.update_settings_with(|s| s.language = code);
                        }
                    }
                });
            });
        });
        ui.add_space(14.0);

        // Search results first, then whatever is already picked, then popular names.
        let mut shown: Vec<(String, Option<String>)> = results.iter().map(|(n, p)| (n.clone(), Some(p.clone()))).collect();
        shown.extend(self.extra.welcome_picks.iter().cloned());
        shown.extend(POPULAR.iter().map(|n| (n.to_string(), photos.get(*n).cloned())));
        let mut seen = std::collections::HashSet::new();
        shown.retain(|(n, _)| seen.insert(n.to_lowercase()));

        let grid_h = (ui.available_height() - 108.0).max(150.0);
        egui::ScrollArea::vertical().id_salt("welcome_grid").max_height(grid_h).auto_shrink([false, false]).show(ui, |ui| {
            let cell = Vec2::new(116.0, 128.0);
            let width = ui.available_width().min(920.0);
            let cols = ((width / cell.x).floor() as usize).max(1);
            let pad = ((ui.available_width() - cols as f32 * cell.x) * 0.5).max(0.0);
            for row in shown.chunks(cols) {
                let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), cell.y), Sense::hover());
                if !ui.is_rect_visible(line) {
                    continue;
                }
                for (i, (name, photo)) in row.iter().enumerate() {
                    let r = Rect::from_min_size(line.min + Vec2::new(pad + i as f32 * cell.x, 0.0), cell);
                    let resp = ui.interact(r, Id::new(("welcome_artist", name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let art = Rect::from_center_size(Pos2::new(r.center().x, r.top() + 48.0), Vec2::splat(88.0));
                    let tex = photo.as_deref().and_then(|u| self.covers.get(&ctx, u)).map(|(t, _)| t);
                    paint_rounded_cover(ui.painter(), art, 44.0, tex.as_ref(), pal.card, pal.text_secondary);
                    let picked = self.extra.welcome_picks.iter().position(|(n, _)| n.eq_ignore_ascii_case(name));
                    if picked.is_some() {
                        ui.painter().circle_stroke(art.center(), 46.0, Stroke::new(3.0_f32, pal.highlight));
                        let badge = art.right_bottom() - Vec2::splat(12.0);
                        ui.painter().circle_filled(badge, 12.0, pal.highlight);
                        icons::paint(ui.painter(), Icon::Check, badge, 14.0, pal.text_inverse);
                    } else if resp.hovered() {
                        ui.painter().circle_stroke(art.center(), 45.0, Stroke::new(1.5_f32, pal.text_secondary));
                    }
                    let label = Rect::from_min_max(Pos2::new(r.left() + 4.0, art.bottom() + 8.0), r.right_bottom() - Vec2::new(4.0, 0.0));
                    ui.painter().with_clip_rect(label).text(label.center_top(), egui::Align2::CENTER_TOP, name, egui::FontId::proportional(12.5), pal.text_primary);
                    if resp.clicked() {
                        match picked {
                            Some(at) => {
                                self.extra.welcome_picks.remove(at);
                            }
                            None => self.extra.welcome_picks.push((name.clone(), photo.clone())),
                        }
                    }
                }
            }
        });

        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            let n = self.extra.welcome_picks.len();
            let label = if n == 0 { "Pick at least one".to_string() } else { format!("Start listening ({n} picked)") };
            if pill_btn(ui, &label, n > 0, pal).clicked() && n > 0 {
                done = true;
            }
            ui.add_space(4.0);
            if pill_btn(ui, "Skip", false, pal).clicked() {
                skip = true;
            }
        });

        let query = self.extra.welcome_query.trim().to_string();
        if search && !query.is_empty() {
            let youtube = self.player.youtube.clone();
            let out = self.extra.welcome_results.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let found = youtube.search_artists(&query).await.into_iter().take(6).map(|a| (a.name, a.thumbnail)).collect();
                *out.lock().unwrap() = found;
                egui_ctx.request_repaint();
            });
        }
        if done {
            self.apply_welcome_picks(&ctx);
        }
        if done || skip {
            self.player.mark_welcome_done();
            self.extra.welcome_open = false;
        }
    }

    /// Follows the picked artists and builds Home's Quick Picks from their songs.
    fn apply_welcome_picks(&mut self, ctx: &egui::Context) {
        let picks = std::mem::take(&mut self.extra.welcome_picks);
        let followed = self.player.cached_snapshot().followed_artists.clone();
        for (name, photo) in &picks {
            if !followed.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
                self.player.toggle_follow_artist(name, photo.clone());
            }
        }
        let names: Vec<String> = picks.into_iter().map(|(n, _)| n).collect();
        let saved = serde_json::json!(names);
        self.player.update_settings_with(|s| {
            s.extra.insert("favoriteArtists".into(), saved);
        });
        let player = self.player.clone();
        let home = self.home_picks.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let songs = crate::ui::picks_for_artists(&player.youtube, &names).await;
            if !songs.is_empty() {
                player.save_cached_home_picks(&songs);
                *home.lock().unwrap() = songs;
                egui_ctx.request_repaint();
            }
        });
    }

    fn draw_import_songs_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        if !self.extra.import_songs_open {
            return;
        }
        if let Some(ready) = self.extra.import_songs_pending.lock().unwrap().take() {
            self.extra.import_songs_drafts = ready;
        }
        if let Some((target_idx, cover_path)) = self.extra.import_songs_cover_pick.lock().unwrap().take() {
            self.covers.evict(&cover_path);
            match target_idx {
                None => {
                    for dr in &mut self.extra.import_songs_drafts {
                        dr.custom_cover = Some(cover_path.clone());
                    }
                }
                Some(i) => {
                    if let Some(dr) = self.extra.import_songs_drafts.get_mut(i) {
                        dr.custom_cover = Some(cover_path);
                    }
                }
            }
        }

        let mut commit_play = false;
        let mut commit_only = false;
        let mut remove_idx: Option<usize> = None;
        let n = self.extra.import_songs_drafts.len();
        let sub = if n == 0 {
            "Reading ID3 / Vorbis / MP4 tags...".to_string()
        } else {
            format!("{n} audio file(s) ready — edit title, artist or cover art")
        };

        let mut should_close = show_modal_dialog(
            ctx,
            "import_local_songs_modal",
            Some(Icon::FolderPlus),
            "Import Local Songs",
            Some(&sub),
            560.0,
            580.0,
            pal,
            |ui, close| {
                if n > 1 {
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "One picture for all", false, pal).clicked() {
                            let pick_slot = self.extra.import_songs_cover_pick.clone();
                            let egui_ctx = ctx.clone();
                            std::thread::spawn(move || {
                                if let Some(img) = run_win_open_image_dialog("Choose Cover for All Songs") {
                                    *pick_slot.lock().unwrap() = Some((None, img.to_string_lossy().into_owned()));
                                    egui_ctx.request_repaint();
                                }
                            });
                        }
                    });
                    ui.add_space(8.0);
                }

                if self.extra.import_songs_drafts.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Scanning metadata & embedded artwork...").size(13.0).color(pal.text_secondary));
                    });
                } else {
                    for (i, dr) in self.extra.import_songs_drafts.iter_mut().enumerate() {
                        egui::Frame::NONE
                            .fill(pal.card)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let cover_src = dr.custom_cover.as_deref().or(dr.embedded_cover.as_deref());
                                    let tex = cover_src
                                        .and_then(|u| self.covers.get(ctx, u))
                                        .map(|(h, _)| h);
                                    let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(66.0), Sense::click());
                                    paint_rounded_cover(ui.painter(), cr, 10.0, tex.as_ref(), pal.surface, pal.text_secondary);
                                    if cresp.hovered() {
                                        ui.painter().rect_filled(cr, CornerRadius::same(10), Color32::from_black_alpha(135));
                                        crate::icons::paint(ui.painter(), Icon::ImagePlus, cr.center(), 20.0, Color32::WHITE);
                                    }
                                    if cresp.on_hover_text("Click to choose custom cover").clicked() {
                                        let pick_slot = self.extra.import_songs_cover_pick.clone();
                                        let egui_ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            if let Some(img) = run_win_open_image_dialog("Choose Track Cover") {
                                                *pick_slot.lock().unwrap() = Some((Some(i), img.to_string_lossy().into_owned()));
                                                egui_ctx.request_repaint();
                                            }
                                        });
                                    }

                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(370.0);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut dr.title)
                                                .hint_text("Song title")
                                                .desired_width(360.0),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut dr.artist)
                                                    .hint_text("Artist")
                                                    .desired_width(175.0),
                                            );
                                            ui.add(
                                                egui::TextEdit::singleline(&mut dr.album)
                                                    .hint_text("Album")
                                                    .desired_width(175.0),
                                            );
                                        });
                                        ui.horizontal(|ui| {
                                            let fname = dr.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                            let meta = if dr.duration > 0.0 {
                                                format!("{fname} · {}", format_time(dr.duration))
                                            } else {
                                                fname.to_string()
                                            };
                                            ui.label(RichText::new(meta).size(11.0).color(pal.text_secondary));
                                            if dr.custom_cover.is_some() && ui.small_button("Reset art").clicked() {
                                                dr.custom_cover = None;
                                            }
                                        });
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                        if icon_btn(ui, ("imp_rm", i), Icon::Trash, 28.0, 14.0, pal.text_secondary, pal.surface)
                                            .on_hover_text("Remove from import")
                                            .clicked()
                                        {
                                            remove_idx = Some(i);
                                        }
                                    });
                                });
                            });
                        ui.add_space(6.0);
                    }
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Cancel", false, pal).clicked() {
                        *close = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let count = self.extra.import_songs_drafts.len();
                        if count > 0 {
                            let add_play_lbl = format!("Add & Play ({count})");
                            if pill_btn(ui, &add_play_lbl, true, pal).clicked() {
                                commit_play = true;
                            }
                            let add_lbl = if count == 1 {
                                "Add 1 song".to_string()
                            } else {
                                format!("Add {count} songs")
                            };
                            if pill_btn(ui, &add_lbl, false, pal).clicked() {
                                commit_only = true;
                            }
                        }
                    });
                });
            },
        );

        if let Some(idx) = remove_idx {
            if idx < self.extra.import_songs_drafts.len() {
                self.extra.import_songs_drafts.remove(idx);
                if self.extra.import_songs_drafts.is_empty() {
                    should_close = true;
                }
            }
        }
        if commit_play || commit_only {
            let drafts = std::mem::take(&mut self.extra.import_songs_drafts);
            let added = self.player.commit_import_drafts(drafts);
            let count = added.len();
            if commit_play && !added.is_empty() {
                self.player.play_queue(added, 0);
                self.show_toast(format!("Imported & playing {count} local song(s)"), now_s);
            } else if count > 0 {
                self.show_toast(format!("Added {count} song(s) to Library -> Songs"), now_s);
            }
            should_close = true;
        }
        if should_close {
            self.extra.import_songs_open = false;
            self.extra.import_songs_drafts.clear();
        }
    }

    pub fn open_edit_track_modal(&mut self, track: &Track) {
        self.extra.edit_track_id = Some(track.id.clone());
        self.extra.edit_track_title = track.title.clone();
        self.extra.edit_track_artist = track.artist.clone();
        self.extra.edit_track_album = track.album.clone();
        self.extra.edit_track_genre = track.genre.clone().unwrap_or_default();
    }

    fn draw_edit_track_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        let Some(tid) = self.extra.edit_track_id.clone() else {
            return;
        };
        let mut do_save = false;
        let should_close = show_modal_dialog(
            ctx,
            "edit_track_meta_modal",
            Some(Icon::Edit),
            "Edit Track Info",
            Some("Update title, artist, album or genre across your library"),
            440.0,
            370.0,
            pal,
            |ui, close| {
                for (lbl, buf, hint) in [
                    ("Title", &mut self.extra.edit_track_title, "Track title"),
                    ("Artist", &mut self.extra.edit_track_artist, "Artist name"),
                    ("Album", &mut self.extra.edit_track_album, "Album name"),
                    ("Genre", &mut self.extra.edit_track_genre, "Optional genre"),
                ] {
                    ui.label(RichText::new(lbl).size(12.0).strong().color(pal.text_secondary));
                    ui.add_space(2.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(buf)
                            .hint_text(hint)
                            .desired_width(ui.available_width()),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        do_save = true;
                        *close = true;
                    }
                    ui.add_space(8.0);
                }
                ui.add_space(6.0);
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
        );
        if do_save {
            let genre_opt = if self.extra.edit_track_genre.trim().is_empty() {
                None
            } else {
                Some(self.extra.edit_track_genre.clone())
            };
            if self.player.update_track_metadata(
                &tid,
                &self.extra.edit_track_title,
                &self.extra.edit_track_artist,
                &self.extra.edit_track_album,
                genre_opt,
            ) {
                self.show_toast("Updated track info.", now_s);
            }
        }
        if should_close || do_save {
            self.extra.edit_track_id = None;
        }
    }

    pub fn open_lyrics_manager(&mut self, ctx: &egui::Context, track: &Track, live_duration: f64) {
        let (clean_t, _) = crate::lyrics::clean_song_title(&track.title);
        let default_q = if track.artist.trim().is_empty() || track.artist.eq_ignore_ascii_case("Unknown Artist") {
            clean_t
        } else {
            format!("{} {}", track.artist.trim(), clean_t)
        };
        self.extra.lyrics_mgr_track = Some(track.clone());
        self.extra.lyrics_mgr_duration = live_duration;
        self.extra.lyrics_mgr_tab = 0;
        self.extra.lyrics_mgr_query = default_q.clone();
        // Pre-fill custom editor with current lyrics if loaded
        let current_text = {
            let st = self.lyrics_state.lock().unwrap();
            if st.track_id == track.id && !st.lines.is_empty() {
                serialize_lines_to_lrc(&st.lines)
            } else {
                String::new()
            }
        };
        self.extra.lyrics_mgr_custom_buf = current_text;
        *self.extra.lyrics_mgr_pending_file.lock().unwrap() = None;
        self.trigger_lyrics_candidates_search(ctx, &default_q, live_duration);
    }

    fn trigger_lyrics_candidates_search(&self, ctx: &egui::Context, query: &str, target_dur: f64) {
        let q = query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.extra.lyrics_mgr_loading.store(true, Ordering::Relaxed);
        self.extra.lyrics_mgr_results.lock().unwrap().clear();
        let client = self.covers.client().clone();
        let out = self.extra.lyrics_mgr_results.clone();
        let busy = self.extra.lyrics_mgr_loading.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let cands = search_lyrics_candidates(&client, &q, target_dur).await;
            *out.lock().unwrap() = cands;
            busy.store(false, Ordering::Relaxed);
            egui_ctx.request_repaint();
        });
    }

    fn apply_lyrics_text(&mut self, track: &Track, raw: &str, now_s: f64) {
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
        self.show_toast("Lyrics updated & saved offline!", now_s);
    }

    fn draw_lyrics_manager_modal(&mut self, ctx: &egui::Context, pal: &ThemePalette, now_s: f64) {
        let Some(track) = self.extra.lyrics_mgr_track.clone() else {
            return;
        };
        if let Some(file_txt) = self.extra.lyrics_mgr_pending_file.lock().unwrap().take() {
            self.extra.lyrics_mgr_custom_buf = file_txt;
            self.extra.lyrics_mgr_tab = 1;
        }

        let mut picked_raw: Option<String> = None;
        let mut do_search = false;
        let mut do_reset = false;
        let loading = self.extra.lyrics_mgr_loading.load(Ordering::Relaxed);
        let cands = self.extra.lyrics_mgr_results.lock().unwrap().clone();
        let target_dur = self.extra.lyrics_mgr_duration;

        let should_close = show_modal_dialog(
            ctx,
            "lyrics_manager_modal",
            Some(Icon::Mic),
            "Lyrics Versions & Editor",
            Some(&format!("{} — {}", track.title, track.artist)),
            540.0,
            540.0,
            pal,
            |ui, close| {
                ui.horizontal(|ui| {
                    if pill_btn(ui, "Pick Version", self.extra.lyrics_mgr_tab == 0, pal).clicked() {
                        self.extra.lyrics_mgr_tab = 0;
                    }
                    if pill_btn(ui, "Custom / Paste .lrc", self.extra.lyrics_mgr_tab == 1, pal).clicked() {
                        self.extra.lyrics_mgr_tab = 1;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_btn(ui, "Reset Auto", false, pal)
                            .on_hover_text("Clear saved lyrics and auto-fetch again")
                            .clicked()
                        {
                            do_reset = true;
                            *close = true;
                        }
                    });
                });
                ui.add_space(10.0);

                if self.extra.lyrics_mgr_tab == 0 {
                    ui.horizontal(|ui| {
                        let ew = (ui.available_width() - 88.0).max(160.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.extra.lyrics_mgr_query)
                                .hint_text("Search artist & song title on LRCLIB...")
                                .desired_width(ew),
                        );
                        if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            || pill_btn(ui, "Search", true, pal).clicked()
                        {
                            do_search = true;
                        }
                    });
                    ui.add_space(8.0);
                    if loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("Searching LRCLIB versions...").size(13.0).color(pal.text_secondary));
                        });
                    } else if cands.is_empty() {
                        ui.label(
                            RichText::new("No candidates found. Try editing the query above or switch to Custom / Paste .lrc.")
                                .size(13.0)
                                .color(pal.text_secondary),
                        );
                    } else {
                        for (i, c) in cands.iter().enumerate() {
                            let dur_lbl = c
                                .duration_sec
                                .map(format_time)
                                .unwrap_or_else(|| "--:--".into());
                            let sub = if c.album.is_empty() {
                                format!("{} · {}", c.artist, dur_lbl)
                            } else {
                                format!("{} · {} · {}", c.artist, c.album, dur_lbl)
                            };
                            let badge = if c.synced { "SYNCED" } else { "PLAIN" };
                            let frame = egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(egui::Margin::symmetric(12, 8));
                            frame.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width((ui.available_width() - 120.0).max(140.0));
                                        ui.add(egui::Label::new(RichText::new(&c.title).strong().size(13.5).color(pal.text_primary)).truncate());
                                        ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(pal.text_secondary)).truncate());
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pill_btn(ui, "Use", true, pal).clicked() {
                                            picked_raw = Some(c.raw.clone());
                                            *close = true;
                                        }
                                        ui.label(
                                            RichText::new(badge)
                                                .size(10.5)
                                                .strong()
                                                .color(if c.synced { pal.highlight } else { pal.text_secondary }),
                                        );
                                    });
                                });
                            });
                            if i + 1 < cands.len() {
                                ui.add_space(6.0);
                            }
                        }
                    }
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Paste synced [mm:ss.xx] LRC or plain lyrics below:")
                                .size(12.5)
                                .color(pal.text_secondary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cur_t, _) = self.player.live_timing(target_dur);
                            let mins = (cur_t / 60.0).floor() as u64;
                            let secs = (cur_t - (mins as f64) * 60.0).max(0.0);
                            let stamp = format!("[{:02}:{:05.2}]", mins, secs);
                            if pill_btn(ui, &format!("+ Stamp {stamp}"), false, pal)
                                .on_hover_text("Stamp the next unstamped lyric line with current playback time")
                                .clicked()
                            {
                                stamp_next_unstamped_lrc_line(&mut self.extra.lyrics_mgr_custom_buf, &stamp);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.extra.lyrics_mgr_custom_buf)
                            .desired_width(ui.available_width())
                            .desired_rows(12)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("[00:12.50] Paste synced LRC or plain text lyrics..."),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if pill_btn(ui, "Save Lyrics", true, pal).clicked()
                            && !self.extra.lyrics_mgr_custom_buf.trim().is_empty()
                        {
                            picked_raw = Some(self.extra.lyrics_mgr_custom_buf.clone());
                            *close = true;
                        }
                        if pill_btn(ui, "Load .lrc / .txt...", false, pal).clicked() {
                            let slot = self.extra.lyrics_mgr_pending_file.clone();
                            let egui_ctx = ctx.clone();
                            std::thread::spawn(move || {
                                if let Some(p) = run_win_open_lyrics_dialog() {
                                    if let Ok(txt) = std::fs::read_to_string(p) {
                                        *slot.lock().unwrap() = Some(txt);
                                        egui_ctx.request_repaint();
                                    }
                                }
                            });
                        }
                    });
                }
            },
        );

        if do_search {
            let q = self.extra.lyrics_mgr_query.clone();
            self.trigger_lyrics_candidates_search(ctx, &q, target_dur);
        }
        if let Some(raw) = picked_raw {
            self.apply_lyrics_text(&track, &raw, now_s);
        } else if do_reset {
            delete_offline_lyrics(&self.player.store.data_dir, &track.title, &track.artist);
            {
                let mut st = self.lyrics_state.lock().unwrap();
                st.track_id.clear();
                st.duration_rounded = 0;
                st.loading = false;
                st.lines.clear();
            }
            self.show_toast("Cleared saved lyrics — auto-fetching fresh match.", now_s);
        }
        if should_close {
            self.extra.lyrics_mgr_track = None;
        }
    }

    pub fn open_command_palette(&mut self) {
        self.extra.cmd_palette_open = true;
        self.extra.cmd_palette_query.clear();
        self.extra.cmd_palette_idx = 0;
        self.extra.cmd_palette_just_opened = true;
    }

    fn draw_command_palette_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &crate::native_player::UiSnapshot,
        pal: &ThemePalette,
        now_s: f64,
    ) {
        if !self.extra.cmd_palette_open {
            return;
        }

        enum CmdEntry {
            Action { id: &'static str, title: String, subtitle: String, icon: Icon },
            Playlist { id: String, title: String, subtitle: String },
            Track { track: Track, subtitle: String },
            Artist { name: String, subtitle: String },
        }

        let q = self.extra.cmd_palette_query.trim().to_ascii_lowercase();
        let matches_q = |hay: &str| -> bool {
            if q.is_empty() {
                return true;
            }
            let h = hay.to_ascii_lowercase();
            q.split_whitespace().all(|tok| h.contains(tok))
        };

        let mut items: Vec<CmdEntry> = Vec::new();

        // 1. Playlists (pinned first)
        let mut pls = snap.playlists.clone();
        pls.sort_by_key(|p| {
            snap.pinned_playlists
                .iter()
                .position(|x| x == &p.id)
                .unwrap_or(usize::MAX)
        });
        for pl in pls.iter().filter(|p| matches_q(&format!("playlist {}", p.name))).take(if q.is_empty() { 3 } else { 6 }) {
            let pinned = snap.pinned_playlists.iter().any(|x| x == &pl.id);
            items.push(CmdEntry::Playlist {
                id: pl.id.clone(),
                title: pl.name.clone(),
                subtitle: format!(
                    "{}Playlist · {} songs",
                    if pinned { "Pinned · " } else { "" },
                    pl.track_ids.len()
                ),
            });
        }

        // 2. Tracks from library / recent / favorites (when typing or top 3 recent when empty)
        let mut seen_t = HashSet::new();
        let mut track_hits = 0usize;
        let max_tracks = if q.is_empty() { 3 } else { 8 };
        for t in snap
            .recently_played
            .iter()
            .chain(snap.tracks.iter())
            .chain(snap.track_store.values())
        {
            if track_hits >= max_tracks {
                break;
            }
            if !seen_t.insert(t.id.clone()) {
                continue;
            }
            if matches_q(&format!("{} {} {}", t.title, t.artist, t.album)) {
                items.push(CmdEntry::Track {
                    subtitle: format!("Song · {} · {}", t.artist, format_time(t.duration)),
                    track: t.clone(),
                });
                track_hits += 1;
            }
        }

        // 3. Artists (when typing)
        if !q.is_empty() {
            let mut seen_a = HashSet::new();
            for t in snap.track_store.values() {
                if seen_a.len() >= 4 {
                    break;
                }
                let a = t.artist.trim();
                if a.is_empty() || !matches_q(a) {
                    continue;
                }
                if seen_a.insert(a.to_ascii_lowercase()) {
                    items.push(CmdEntry::Artist {
                        name: a.to_string(),
                        subtitle: "Artist · Open profile".into(),
                    });
                }
            }
        }

        // 4. Quick Commands
        let commands: &[(&'static str, &str, &str, Icon)] = &[
            ("play_pause", "Play / Pause", "Space · Toggle playback", Icon::Play),
            ("next", "Next Track", "Shift+N · Skip forward", Icon::SkipForward),
            ("prev", "Previous Track", "Shift+P · Previous song", Icon::SkipBack),
            ("ab_loop", "Toggle A-B Section Loop", "Mark loop start A, end B, or clear", Icon::Repeat { one: true }),
            ("bookmark", "Drop Timestamp Bookmark", "B · Save current time marker on track", Icon::Save),
            ("eq", "Open Equalizer", "E · 5-band EQ, bass boost & loudness", Icon::Sliders),
            ("lyrics", "Toggle Lyrics Panel", "L · Show or hide synced lyrics", Icon::Mic),
            ("lyrics_fs", "Fullscreen Lyrics", "Immersive karaoke display", Icon::Maximize),
            ("lyrics_mgr", "Switch / Edit Lyrics", "Pick LRCLIB version or paste custom .lrc", Icon::Edit),
            ("expanded", "Toggle Fullscreen Player", "F · Expanded Now Playing view", Icon::Maximize),
            ("mini", "Toggle Mini Player", "Always-on-top floating window", Icon::Pip),
            ("stats", "Listening Stats", "Minutes, streaks & top artists", Icon::BarChart),
            ("health", "Playback Health Diagnostics", "Live RAM, audio stream & mirror latency", Icon::Activity),
            ("shortcuts", "Keyboard Shortcuts Cheat Sheet", "? · All hotkeys & mouse tips", Icon::Info),
            ("alarm", "Music Alarm", "Wake up to your music", Icon::AlarmClock),
            ("sync", "Device Sync (FRFSYNC1)", "Share or merge across devices", Icon::Smartphone),
            ("cast", "Cast to TV / Speaker", "UPnP / DLNA playback", Icon::Cast),
            ("import_folder", "Import Music Folder...", "Recursively scan a local folder", Icon::FolderPlus),
            ("shuffle_q", "Shuffle Up Next Queue", "Randomize remaining queue", Icon::Shuffle),
            ("clear_q", "Clear Up Next Queue", "Remove upcoming queue songs", Icon::Trash),
            ("sleep_15", "Sleep Timer: 15 Minutes", "Pause playback in 15 min", Icon::Timer),
            ("sleep_30", "Sleep Timer: 30 Minutes", "Pause playback in 30 min", Icon::Timer),
            ("sleep_off", "Cancel Sleep Timer", "Turn off active sleep timer", Icon::Timer),
            ("vis_cycle", "Cycle Visualizer Style", "Off -> Ring -> Bars -> Wave", Icon::Activity),
            ("offline_mode", "Toggle Offline Mode", "Play downloaded & local tracks only", Icon::Plane),
            ("nav_history", "Play History Timeline", "Today, Yesterday & Earlier listening log", Icon::History),
            ("nav_home", "Go to Home", "Quick Picks & Daily Mixes", Icon::Home),
            ("nav_search", "Go to Search", "Ctrl+F · Search YouTube & Library", Icon::Search),
            ("nav_library", "Go to Library", "Songs, Playlists, Albums, Artists", Icon::Library),
            ("nav_settings", "Go to Settings", "Themes, Audio, Downloads & Shortcuts", Icon::Settings),
        ];
        for &(id, title, sub, icon) in commands {
            if matches_q(&format!("{title} {sub}")) {
                items.push(CmdEntry::Action {
                    id,
                    title: title.into(),
                    subtitle: sub.into(),
                    icon,
                });
            }
        }

        if items.is_empty() {
            self.extra.cmd_palette_idx = 0;
        } else if self.extra.cmd_palette_idx >= items.len() {
            self.extra.cmd_palette_idx = items.len() - 1;
        }

        let (nav_up, nav_dn, run_enter) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
            )
        });
        if !items.is_empty() {
            if nav_up {
                self.extra.cmd_palette_idx = if self.extra.cmd_palette_idx == 0 {
                    items.len() - 1
                } else {
                    self.extra.cmd_palette_idx - 1
                };
            } else if nav_dn {
                self.extra.cmd_palette_idx = (self.extra.cmd_palette_idx + 1) % items.len();
            }
        }

        let mut chosen: Option<usize> = if run_enter && !items.is_empty() {
            Some(self.extra.cmd_palette_idx)
        } else {
            None
        };

        let lang = snap.settings.language.as_str();
        let should_close = show_modal_dialog(
            ctx,
            "command_palette_modal",
            Some(Icon::Search),
            i18n::tr(lang, "Command Palette"),
            Some("Jump to any song, playlist, artist or action (Ctrl+K)"),
            520.0,
            490.0,
            pal,
            |ui, close| {
                let edit = ui.add_sized(
                    Vec2::new(ui.available_width(), 32.0),
                    egui::TextEdit::singleline(&mut self.extra.cmd_palette_query)
                        .hint_text("Type a song, playlist, artist or command..."),
                );
                if self.extra.cmd_palette_just_opened {
                    edit.request_focus();
                    self.extra.cmd_palette_just_opened = false;
                }
                if edit.changed() {
                    self.extra.cmd_palette_idx = 0;
                }
                ui.add_space(10.0);

                if items.is_empty() {
                    ui.label(
                        RichText::new("No matching songs, playlists or commands.")
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                    return;
                }

                for (idx, item) in items.iter().enumerate() {
                    let selected = idx == self.extra.cmd_palette_idx;
                    let (icon, title, sub) = match item {
                        CmdEntry::Action { icon, title, subtitle, .. } => (*icon, title.as_str(), subtitle.as_str()),
                        CmdEntry::Playlist { title, subtitle, .. } => (Icon::ListMusic, title.as_str(), subtitle.as_str()),
                        CmdEntry::Track { track, subtitle } => (Icon::Play, track.title.as_str(), subtitle.as_str()),
                        CmdEntry::Artist { name, subtitle } => (Icon::User, name.as_str(), subtitle.as_str()),
                    };
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
                    let bg = if selected {
                        with_alpha(pal.highlight, 42)
                    } else if resp.hovered() {
                        pal.card
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(r, CornerRadius::same(10), bg);
                    if selected {
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(10),
                            Stroke::new(1.0_f32, with_alpha(pal.highlight, 160)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let ico_c = Pos2::new(r.left() + 20.0, r.center().y);
                    icons::paint(
                        ui.painter(),
                        icon,
                        ico_c,
                        15.0,
                        if selected { pal.highlight } else { pal.text_secondary },
                    );
                    let tx = r.left() + 40.0;
                    let tw = (r.right() - tx - 10.0).max(80.0);
                    let t_g = ui.painter().layout(title.to_string(), egui::FontId::proportional(13.5), pal.text_primary, tw);
                    let s_g = ui.painter().layout(sub.to_string(), egui::FontId::proportional(11.0), pal.text_secondary, tw);
                    let t_clip = Rect::from_min_size(Pos2::new(tx, r.top() + 5.0), Vec2::new(tw, 18.0));
                    let s_clip = Rect::from_min_size(Pos2::new(tx, r.top() + 23.0), Vec2::new(tw, 16.0));
                    ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), t_g, pal.text_primary);
                    ui.painter().with_clip_rect(s_clip).galley(s_clip.left_top(), s_g, pal.text_secondary);
                    if resp.hovered() {
                        self.extra.cmd_palette_idx = idx;
                    }
                    if resp.clicked() {
                        chosen = Some(idx);
                        *close = true;
                    }
                }
            },
        );

        if let Some(ci) = chosen {
            if let Some(entry) = items.into_iter().nth(ci) {
                match entry {
                    CmdEntry::Playlist { id, .. } => {
                        self.expanded_player = false;
                        self.open_playlist_collection(&id);
                    }
                    CmdEntry::Track { track, .. } => {
                        if track.is_you_tube.unwrap_or(false) {
                            self.player.play_with_radio(track.clone(), vec![track]);
                        } else {
                            self.player.play_queue(vec![track], 0);
                        }
                    }
                    CmdEntry::Artist { name, .. } => {
                        self.expanded_player = false;
                        self.open_artist(&name, ctx);
                    }
                    CmdEntry::Action { id, .. } => match id {
                        "play_pause" => self.player.toggle_play(),
                        "next" => self.player.next_track(),
                        "prev" => self.player.previous_track(),
                        "ab_loop" => {
                            let msg = self.player.toggle_ab_loop_point();
                            self.show_toast(msg, now_s);
                        }
                        "bookmark" => {
                            if let Some(ref ct) = snap.current_track {
                                let (t, _) = self.player.live_timing(snap.duration);
                                let bm = self.player.add_track_bookmark(&ct.id, t, None);
                                self.show_toast(format!("Bookmarked {}", bm.label), now_s);
                            }
                        }
                        "eq" => self.eq_modal_open = !self.eq_modal_open,
                        "lyrics" => self.show_lyrics = !self.show_lyrics,
                        "lyrics_fs" => {
                            if snap.current_track.is_some() {
                                self.extra.lyrics_fullscreen = true;
                            }
                        }
                        "lyrics_mgr" => {
                            if let Some(ref ct) = snap.current_track {
                                let (_, d) = self.player.live_timing(snap.duration);
                                self.open_lyrics_manager(ctx, ct, d);
                            }
                        }
                        "expanded" => {
                            if snap.current_track.is_some() {
                                self.expanded_player = !self.expanded_player;
                            }
                        }
                        "mini" => self.show_mini = !self.show_mini,
                        "stats" => self.stats_modal_open = true,
                        "health" => self.health_modal_open = true,
                        "shortcuts" => self.shortcuts_modal_open = true,
                        "alarm" => self.extra.alarm_open = true,
                        "sync" => self.extra.sync_open = true,
                        "cast" => self.open_cast_modal(),
                        "import_folder" => {
                            let slot = self.pending_local_files.clone();
                            let egui_ctx = ctx.clone();
                            std::thread::spawn(move || {
                                if let Some(dir) = run_win_open_folder_dialog("Select Music Folder to Import") {
                                    let files = collect_audio_files_recursive(&[dir]);
                                    if !files.is_empty() {
                                        *slot.lock().unwrap() = Some(files);
                                        egui_ctx.request_repaint();
                                    }
                                }
                            });
                        }
                        "shuffle_q" => {
                            self.player.shuffle_queue();
                            self.show_toast("Shuffled Up Next queue", now_s);
                        }
                        "clear_q" => {
                            self.player.clear_queue();
                            self.show_toast("Cleared Up Next queue", now_s);
                        }
                        "sleep_15" => {
                            self.player.set_sleep_timer(15);
                            self.show_toast("Sleep timer set: 15 min", now_s);
                        }
                        "sleep_30" => {
                            self.player.set_sleep_timer(30);
                            self.show_toast("Sleep timer set: 30 min", now_s);
                        }
                        "sleep_off" => {
                            self.player.set_sleep_timer(0);
                            self.show_toast("Sleep timer off", now_s);
                        }
                        "vis_cycle" => {
                            let next_v = match snap.settings.visualizer_mode.as_str() {
                                "off" => "ring",
                                "ring" => "bars",
                                "bars" => "wave",
                                _ => "off",
                            };
                            self.player.update_settings_with(|s| s.visualizer_mode = next_v.into());
                            self.show_toast(format!("Visualizer: {next_v}"), now_s);
                        }
                        "offline_mode" => {
                            let next = !self.player.manual_offline_only();
                            self.player.set_offline_only(next);
                            self.show_toast(
                                if next {
                                    "Offline Mode enabled — showing downloaded & local tracks."
                                } else {
                                    "Offline Mode disabled — streaming restored."
                                },
                                now_s,
                            );
                        }
                        "nav_history" => self.open_history_tab(),
                        "nav_home" => self.go_nav_section(crate::ui::NavSection::Home),
                        "nav_search" => {
                            self.go_nav_section(crate::ui::NavSection::Search);
                            self.focus_search_next = true;
                        }
                        "nav_library" => self.go_nav_section(crate::ui::NavSection::Library),
                        "nav_settings" => self.go_nav_section(crate::ui::NavSection::Settings),
                        _ => {}
                    },
                }
            }
            self.extra.cmd_palette_open = false;
        } else if should_close {
            self.extra.cmd_palette_open = false;
        }
    }
}

/// Prepends `[mm:ss.xx] ` to the first non-empty line in `buf` that doesn't already start with `[`
/// so users can sync plain lyrics line-by-line while listening.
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

/// Matches Spotify/CSV/TXT song lists against YouTube Music concurrently (bounded to 6 in-flight
/// requests) while preserving original playlist order, deduplicating repeated queries, and scoring
/// candidates by title, artist, duration, and variant penalties so wrong versions are rejected.
async fn match_songs_concurrently(
    player: &Arc<crate::native_player::NativePlayer>,
    songs: &[SharedSong],
    prog: &Arc<Mutex<(usize, usize, usize)>>,
    status: &Arc<Mutex<Option<String>>>,
    egui_ctx: &egui::Context,
    label: &str,
) -> (Vec<Track>, usize) {
    use std::sync::atomic::AtomicUsize;
    use tokio::sync::Semaphore;
    use tokio::task::JoinSet;

    let total = songs.len();
    *prog.lock().unwrap() = (0, total, 0);
    if total == 0 {
        return (Vec::new(), 0);
    }

    // Resolve direct FRFPL1 video IDs immediately and deduplicate identical search entries.
    let mut results: Vec<Option<Track>> = vec![None; total];
    let mut unique_groups: HashMap<String, (SharedSong, Vec<usize>)> = HashMap::new();
    let done = Arc::new(AtomicUsize::new(0));
    let missed = Arc::new(AtomicUsize::new(0));

    for (i, song) in songs.iter().enumerate() {
        if let Some(direct) = shared_song_to_direct_track(song) {
            results[i] = Some(direct);
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            *prog.lock().unwrap() = (d, total, missed.load(Ordering::Relaxed));
            continue;
        }
        let q = spotify_search_query(song);
        let key = format!("{}|{}", q.to_ascii_lowercase(), song.d.unwrap_or(0));
        unique_groups
            .entry(key)
            .or_insert_with(|| (song.clone(), Vec::new()))
            .1
            .push(i);
    }

    if !unique_groups.is_empty() {
        let sem = Arc::new(Semaphore::new(6));
        let mut set = JoinSet::new();
        for (_key, (song, indices)) in unique_groups {
            let p = player.clone();
            let sem_c = sem.clone();
            let prog_c = prog.clone();
            let st_c = status.clone();
            let done_c = done.clone();
            let missed_c = missed.clone();
            let ctx_c = egui_ctx.clone();
            let lbl = label.to_string();
            set.spawn(async move {
                let _permit = sem_c.acquire().await.ok();
                let q1 = spotify_search_query(&song);
                let hits1 = p.youtube.search_songs_for_match(&q1, false).await;
                let mut best = pick_best_track_match(&song, &hits1);

                // If the Songs shelf missed or scored poorly, try one broader fallback query.
                let need_fallback = best.as_ref().map_or(true, |(_, score)| *score < 35);
                if need_fallback {
                    let q2 = spotify_fallback_query(&song);
                    let hits2 = p.youtube.search_songs_for_match(&q2, true).await;
                    let alt = pick_best_track_match(&song, &hits2);
                    if let Some((alt_t, alt_s)) = alt {
                        if best.as_ref().map_or(true, |(_, bs)| alt_s > *bs) {
                            best = Some((alt_t, alt_s));
                        }
                    }
                }

                // Require a positive score when we have artist/title metadata to avoid wild mismatches.
                let matched = best.and_then(|(t, s)| (s >= 10).then_some(t));
                let count = indices.len();
                let d = done_c.fetch_add(count, Ordering::Relaxed) + count;
                let m = if matched.is_none() {
                    missed_c.fetch_add(count, Ordering::Relaxed) + count
                } else {
                    missed_c.load(Ordering::Relaxed)
                };
                *prog_c.lock().unwrap() = (d, total, m);
                *st_c.lock().unwrap() = Some(format!("{lbl}: {d}/{total} ({m} missed)"));
                ctx_c.request_repaint();
                (indices, matched)
            });
        }
        while let Some(res) = set.join_next().await {
            if let Ok((indices, Some(track))) = res {
                for idx in indices {
                    results[idx] = Some(track.clone());
                }
            }
        }
    }

    let found: Vec<Track> = results.into_iter().flatten().collect();
    let total_missed = total.saturating_sub(found.len());
    *prog.lock().unwrap() = (total, total, total_missed);
    (found, total_missed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_line_stamper_stamps_next_unstamped_lines_in_order() {
        let mut buf = String::from("First line\nSecond line\n");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:10.50]");
        assert_eq!(buf, "[00:10.50] First line\nSecond line");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:15.00]");
        assert_eq!(buf, "[00:10.50] First line\n[00:15.00] Second line");
        stamp_next_unstamped_lrc_line(&mut buf, "[00:20.00]");
        assert_eq!(buf, "[00:10.50] First line\n[00:15.00] Second line\n[00:20.00] ");
    }
}
