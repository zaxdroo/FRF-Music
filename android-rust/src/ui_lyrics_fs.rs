//! 1:1 Mobile Fullscreen Lyrics (`LyricsFullscreen`) immersive karaoke screen.
//!
//! Matches `MOBILE_UI_SPEC.md` §5.2:
//! - Blurred/tinted album-art backdrop + dual ambient glow orbs + dark contrast scrim
//! - Android `keep_screen_on` signal while open, automatically cleared on close
//! - Drag-down handle to close (`>= 85 dp` or flick `>= 22 dp && vy >= 380 dp/s`)
//! - Two-finger pinch zoom AND `-/+` pills for text scale (`0.4..=1.8`) & cover scale (`0.6..=1.4`)
//! - Tap empty area / `EyeOff` button to hide/show controls with 3s hint pill
//! - Word-by-word `<mm:ss.xx>` and line-timed glowing karaoke sweep
//! - Timing `±0.5s`, auto-follow with 6s manual scroll pause + "Back to current line" pill
//! - Tap synced line to seek; long-press (`>= 420ms`) any line to open `LyricCardSheet`
//! - Mini seekbar & Play/Pause/Prev/Next bottom transport bar above system nav bar inset

use crate::android_platform::SafeAreaInsets;
use crate::android_player::{LyricsFsLayout, UiSnapshot};
use crate::covers::{paint_rounded_cover, paint_vertical_gradient, ArtPalette, CoverArt};
use crate::icons::Icon;
use crate::lyric_card::LyricCardInput;
use crate::lyrics::{active_line_index, has_synced_timings, has_word_timings, strip_lrc_timestamps};
use crate::theme::{with_alpha, ThemePalette};
use crate::ui_mobile::MobileApp;
use crate::ui_widgets_mobile::{format_time, icon_btn, icon_circle_btn, paint_drag_pill, pill_btn};
use egui::{
    self, Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

pub(crate) const LYRICS_SCALE_MIN: f32 = 0.4;
pub(crate) const LYRICS_SCALE_MAX: f32 = 1.8;
pub(crate) const COVER_SCALE_MIN: f32 = 0.6;
pub(crate) const COVER_SCALE_MAX: f32 = 1.4;
const DISMISS_DRAG_DP: f32 = 85.0;
const DISMISS_FLICK_DP: f32 = 22.0;
const DISMISS_FLICK_VY: f32 = 380.0;
const LONG_PRESS_SECS: f64 = 0.42;
const LONG_PRESS_SLOP_DP: f32 = 14.0;

pub(crate) fn clamp_lyrics_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return 1.0;
    }
    ((scale.clamp(LYRICS_SCALE_MIN, LYRICS_SCALE_MAX) * 100.0).round()) / 100.0
}

pub(crate) fn clamp_cover_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return 1.0;
    }
    ((scale.clamp(COVER_SCALE_MIN, COVER_SCALE_MAX) * 100.0).round()) / 100.0
}

pub(crate) fn should_dismiss_lyrics_drag(drag_y: f32, velocity_y: f32) -> bool {
    drag_y >= DISMISS_DRAG_DP || (drag_y >= DISMISS_FLICK_DP && velocity_y >= DISMISS_FLICK_VY)
}

pub(crate) fn is_long_press_ready(
    start_s: f64,
    now_s: f64,
    start_pos: Pos2,
    cur_pos: Pos2,
) -> bool {
    (now_s - start_s) >= LONG_PRESS_SECS && start_pos.distance(cur_pos) <= LONG_PRESS_SLOP_DP
}

impl MobileApp {
    pub(crate) fn is_lyrics_fullscreen_open(&self) -> bool {
        self.sheets.lyrics_fullscreen
    }

    pub(crate) fn open_lyrics_fullscreen(&mut self) {
        self.sheets.lyrics_fullscreen = true;
        self.sheets.lyrics_fs_hide_controls = false;
        self.sheets.lyrics_fs_drag_y = 0.0;
        self.sheets.lyrics_fs_hint_until = 0.0;
        self.sheets.lyrics_fs_long_press = None;
        self.platform.keep_screen_on(true);
        self.platform.haptic("tick");
    }

    pub(crate) fn close_lyrics_fullscreen(&mut self) {
        if self.sheets.lyrics_fullscreen {
            self.sheets.lyrics_fullscreen = false;
            self.sheets.lyrics_fs_hide_controls = false;
            self.sheets.lyrics_fs_drag_y = 0.0;
            self.sheets.lyrics_fs_hint_until = 0.0;
            self.sheets.lyrics_fs_long_press = None;
            self.platform.keep_screen_on(false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_lyrics_fullscreen(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        if !self.sheets.lyrics_fullscreen {
            self.sheets.lyrics_fs_drag_y = 0.0;
            return;
        }
        let Some(ref ct) = snap.current_track else {
            self.close_lyrics_fullscreen();
            return;
        };

        // Ensure Android screen stays awake throughout fullscreen karaoke mode.
        self.platform.keep_screen_on(true);

        let (live_t, dur) = self.player.live_timing(snap.duration);
        self.ensure_lyrics_loaded(ct, dur, ctx);

        let state = self.lyrics_state.lock().unwrap().clone_or_extract();
        let offset = *self
            .lyrics_offsets
            .entry(ct.id.clone())
            .or_insert_with(|| self.player.lyric_offset(&ct.id));
        let lyric_time = live_t - offset as f64 + 0.15;
        let word_time = live_t - offset as f64 + 0.05;
        let active_idx = active_line_index(&state.lines, lyric_time);
        let is_synced = has_synced_timings(&state.lines);
        let is_word_synced = has_word_timings(&state.lines);

        // Support two-finger pinch zoom from TouchEngine (egui::Event::Zoom).
        let mut layout = self.sheets.lyrics_fs_layout.clone();
        let mut layout_changed = false;
        let pinch_delta = ctx.input(|i| i.zoom_delta());
        if (pinch_delta - 1.0).abs() > 0.005 {
            let next = clamp_lyrics_scale(layout.lyrics_scale * pinch_delta);
            if (next - layout.lyrics_scale).abs() > 0.005 {
                layout.lyrics_scale = next;
                layout_changed = true;
            }
        }

        let screen = ctx.content_rect();
        let inset_top = insets.top.max(24.0);
        let inset_bottom = insets.bottom.max(14.0);
        let hide_controls = self.sheets.lyrics_fs_hide_controls;
        let mut should_close = false;
        let mut open_card_for: Option<usize> = None;
        let mut open_lyrics_mgr = false;
        let mut toggle_controls_tap = false;

        egui::Area::new(Id::new("frf_mobile_lyrics_fullscreen"))
            .order(egui::Order::Middle)
            .fixed_pos(Pos2::new(screen.min.x, screen.min.y + self.sheets.lyrics_fs_drag_y))
            .show(ctx, |ui| {
                let bg_rect = Rect::from_min_size(
                    Pos2::new(screen.min.x, screen.min.y + self.sheets.lyrics_fs_drag_y),
                    screen.size(),
                );
                ui.set_clip_rect(screen);
                let _ = ui.allocate_rect(bg_rect, Sense::hover());

                // 1. Dynamic Album-Art Backdrop + Dual Ambient Orbs + Dark Scrim
                ui.painter().rect_filled(bg_rect, 0.0, pal.primary);
                if let Some(tex) = cover_tex {
                    // Scaled cover bleed behind dark translucent veil for atmospheric karaoke look
                    let cover_rect = bg_rect.expand2(bg_rect.size() * 0.14);
                    let handle = tex.for_extent(cover_rect.width().max(cover_rect.height()));
                    ui.painter().image(
                        handle.id(),
                        cover_rect,
                        crate::ui_widgets_mobile::cover_uv(handle.size_vec2(), cover_rect.size(), 0.5),
                        Color32::from_white_alpha(88),
                    );
                }
                if snap.settings.album_art_colors.unwrap_or(true) {
                    if let Some(art) = art_pal {
                        paint_vertical_gradient(
                            ui.painter(),
                            bg_rect,
                            with_alpha(art.dark, 210),
                            with_alpha(pal.primary, 235),
                        );
                    }
                }
                paint_vertical_gradient(
                    ui.painter(),
                    bg_rect,
                    Color32::from_black_alpha(82),
                    Color32::from_black_alpha(168),
                );

                // 2. Top Drag-Down Pill Handle + Dismiss Gesture Zone
                let handle_zone = Rect::from_min_size(
                    Pos2::new(bg_rect.left(), bg_rect.top()),
                    Vec2::new(bg_rect.width(), inset_top + 24.0),
                );
                let handle_resp = ui.interact(
                    handle_zone,
                    Id::new("lfs_mobile_drag_handle"),
                    Sense::click_and_drag(),
                );
                if handle_resp.dragged() {
                    let dy = handle_resp.drag_delta().y;
                    self.sheets.lyrics_fs_drag_y = (self.sheets.lyrics_fs_drag_y + dy)
                        .clamp(0.0, screen.height() * 0.75);
                } else if handle_resp.drag_stopped() {
                    let vy = ctx.input(|i| i.pointer.velocity().y);
                    if should_dismiss_lyrics_drag(self.sheets.lyrics_fs_drag_y, vy) {
                        should_close = true;
                    }
                } else if self.sheets.lyrics_fs_drag_y > 0.5 {
                    self.sheets.lyrics_fs_drag_y *= 0.72;
                    if self.sheets.lyrics_fs_drag_y < 0.8 {
                        self.sheets.lyrics_fs_drag_y = 0.0;
                    } else {
                        ctx.request_repaint();
                    }
                }

                if !hide_controls || self.sheets.lyrics_fs_drag_y > 1.0 {
                    let pill_alpha = if self.sheets.lyrics_fs_drag_y >= DISMISS_DRAG_DP {
                        240
                    } else if self.sheets.lyrics_fs_drag_y > 2.0 {
                        185
                    } else {
                        105
                    };
                    paint_drag_pill(
                        ui.painter(),
                        Pos2::new(bg_rect.center().x, bg_rect.top() + inset_top + 6.0),
                        pill_alpha,
                    );
                    if self.sheets.lyrics_fs_drag_y >= DISMISS_DRAG_DP {
                        ui.painter().text(
                            Pos2::new(bg_rect.center().x, bg_rect.top() + inset_top + 20.0),
                            egui::Align2::CENTER_CENTER,
                            "Release to close",
                            egui::FontId::proportional(11.0),
                            Color32::from_white_alpha(200),
                        );
                    }
                }

                // Inner content area respecting top & bottom safe areas
                let pad_x = 20.0_f32;
                let inner_rect = Rect::from_min_max(
                    Pos2::new(bg_rect.left() + pad_x, bg_rect.top() + inset_top + 16.0),
                    Pos2::new(bg_rect.right() - pad_x, bg_rect.bottom() - inset_bottom - 8.0),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(Layout::top_down(Align::LEFT)),
                );

                // 3. Top Header (Hidden when controls_hidden == true)
                if !hide_controls {
                    let cover_sz = (52.0 * layout.cover_scale).clamp(36.0, 74.0);
                    child.horizontal(|ui| {
                        let (ar, _) = ui.allocate_exact_size(Vec2::splat(cover_sz), Sense::hover());
                        paint_rounded_cover(
                            ui.painter(),
                            ar,
                            10.0,
                            cover_tex,
                            pal.card,
                            pal.text_secondary,
                        );
                        ui.add_space(10.0);

                        let right_btns_w = 46.0;
                        let meta_w = (ui.available_width() - right_btns_w).max(90.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(meta_w, cover_sz.max(44.0)),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_max_width(meta_w);
                                ui.add_space(((cover_sz - 38.0) * 0.5).max(0.0));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&ct.title)
                                            .strong()
                                            .size(17.0)
                                            .color(Color32::WHITE),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&ct.artist)
                                            .size(13.0)
                                            .color(Color32::from_white_alpha(195)),
                                    )
                                    .truncate(),
                                );
                            },
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_circle_btn(
                                ui,
                                "lfs_mobile_close",
                                Icon::Minimize,
                                40.0,
                                18.0,
                                Color32::from_black_alpha(120),
                                Color32::WHITE,
                            )
                            .clicked()
                            {
                                should_close = true;
                            }
                        });
                    });

                    child.add_space(8.0);
                }

                // 5. Scrollable Karaoke Lyrics Region
                let bottom_bar_h = if hide_controls { 8.0 } else { 112.0 };
                let follow_paused = now_s < self.lyrics_follow_paused_until;
                let back_pill_h = if is_synced && self.lyrics_follow && follow_paused && !hide_controls {
                    36.0
                } else {
                    0.0
                };
                let scroll_h = (child.available_height() - bottom_bar_h - back_pill_h).max(160.0);

                // For a moment after opening, keep centring: the first frames are still being laid out.
                if self.sheets.lyrics_fs_hint_until == 0.0 {
                    self.sheets.lyrics_fs_hint_until = now_s + 0.7;
                }
                let settling = now_s < self.sheets.lyrics_fs_hint_until;
                if settling {
                    ctx.request_repaint();
                }
                let need_scroll = is_synced
                    && self.lyrics_follow
                    && !follow_paused
                    && active_idx.is_some()
                    && (settling || self.lyrics_last_scrolled != (ct.id.clone(), active_idx));

                let v_pad = (scroll_h * 0.22).clamp(32.0, 140.0);
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("lfs_mobile_scroll", &ct.id))
                    .max_height(scroll_h)
                    .auto_shrink([false, false])
                    .show(&mut child, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(v_pad);
                        ui.with_layout(Layout::top_down(Align::Center), |ui| {

                        if state.loading {
                            ui.vertical_centered(|ui| {
                                ui.spinner();
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Fetching lyrics...")
                                        .size(18.0)
                                        .color(Color32::from_white_alpha(205)),
                                );
                            });
                        } else if state.lines.is_empty() {
                            ui.vertical_centered(|ui| {
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new("No lyrics found for this track.")
                                        .size(20.0)
                                        .strong()
                                        .color(Color32::from_white_alpha(200)),
                                );
                                ui.add_space(12.0);
                                if pill_btn(ui, "Search / Paste Custom Lyrics", true, pal).clicked() {
                                    open_lyrics_mgr = true;
                                }
                            });
                        } else {
                            let line_sz = (25.0 * layout.lyrics_scale).clamp(16.0, 46.0);
                            let line_gap = (16.0 * layout.lyrics_scale).clamp(10.0, 28.0);
                            let pointer_down = ctx.input(|i| i.pointer.primary_down());
                            let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

                            for (i, line) in state.lines.iter().enumerate() {
                                let is_active = active_idx == Some(i);
                                let is_past = active_idx.is_some_and(|a| i < a);
                                let sz = line_sz;

                                let resp = if is_active && is_synced {
                                    let job = MobileApp::build_karaoke_job(
                                        line,
                                        state.lines.get(i + 1),
                                        lyric_time,
                                        word_time,
                                        sz,
                                        pal,
                                    );
                                    let r = ui.add(
                                        egui::Label::new(job).wrap().sense(Sense::click()),
                                    );
                                    r
                                } else {
                                    let col = if !is_synced {
                                        Color32::from_white_alpha(235)
                                    } else if is_past {
                                        Color32::from_white_alpha(115)
                                    } else {
                                        Color32::from_white_alpha(150)
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&line.text)
                                                .strong()
                                                .size(sz)
                                                .color(col),
                                        )
                                        .wrap()
                                        .sense(Sense::click()),
                                    )
                                };

                                if is_active && need_scroll {
                                    resp.scroll_to_me(Some(Align::Center));
                                    self.lyrics_last_scrolled = (ct.id.clone(), active_idx);
                                }

                                // Touch long-press detection (>= 420ms hold -> open Lyric Card)
                                if resp.is_pointer_button_down_on() && pointer_down {
                                    if let Some(pos) = pointer_pos {
                                        match self.sheets.lyrics_fs_long_press {
                                            Some((li, start_t, start_p, fired)) if li == i => {
                                                if !fired
                                                    && is_long_press_ready(start_t, now_s, start_p, pos)
                                                {
                                                    self.sheets.lyrics_fs_long_press =
                                                        Some((i, start_t, start_p, true));
                                                    self.platform.haptic("heavy");
                                                    open_card_for = Some(i);
                                                } else if !fired {
                                                    ctx.request_repaint();
                                                }
                                            }
                                            _ => {
                                                self.sheets.lyrics_fs_long_press =
                                                    Some((i, now_s, pos, false));
                                                ctx.request_repaint();
                                            }
                                        }
                                    }
                                }

                                if resp.secondary_clicked() {
                                    open_card_for = Some(i);
                                } else if resp.clicked() {
                                    let was_long = matches!(
                                        self.sheets.lyrics_fs_long_press,
                                        Some((li, _, _, true)) if li == i
                                    );
                                    if !was_long {
                                        if hide_controls {
                                            toggle_controls_tap = true;
                                        } else if let Some(t) = line.time_sec {
                                            self.player.seek_to((t + offset as f64).max(0.0));
                                            self.lyrics_follow_paused_until = 0.0;
                                            self.lyrics_last_scrolled = (String::new(), None);
                                            self.platform.haptic("tick");
                                        } else {
                                            toggle_controls_tap = true;
                                        }
                                    }
                                }
                                ui.add_space(line_gap);
                            }

                            if !pointer_down {
                                self.sheets.lyrics_fs_long_press = None;
                            }
                        }

                        });

                        // Tappable bottom spacer toggles hide/show controls cleanly
                        let (_, sp_resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), v_pad),
                            Sense::click(),
                        );
                        if sp_resp.clicked() {
                            toggle_controls_tap = true;
                        }
                    });

                // Detect manual scroll in lyrics area -> pause auto-follow for 6s
                let scroll_rect = scroll_out.inner_rect;
                if is_synced && self.lyrics_follow && child.rect_contains_pointer(scroll_rect) {
                    let wheel_y = ctx.input(|i| i.smooth_scroll_delta.y);
                    let drag_y = ctx.input(|i| {
                        if i.pointer.primary_down() {
                            i.pointer.delta().y
                        } else {
                            0.0
                        }
                    });
                    if wheel_y.abs() > 1.5 || drag_y.abs() > 2.5 {
                        self.lyrics_follow_paused_until = now_s + 6.0;
                    }
                }

                // When controls are hidden, tapping the background restores them immediately.
                if hide_controls {
                    let tap_overlay = child.interact(
                        scroll_rect,
                        Id::new("lfs_hidden_tap_restore"),
                        Sense::click(),
                    );
                    if tap_overlay.clicked() {
                        toggle_controls_tap = true;
                    }
                }

                // Floating "Back to current line" button when follow is paused
                if is_synced && self.lyrics_follow && follow_paused && !hide_controls {
                    child.add_space(4.0);
                    child.horizontal(|ui| {
                        let w = ui.available_width();
                        ui.add_space(((w - 170.0) * 0.5).max(0.0));
                        if pill_btn(ui, "Back to current line", true, pal).clicked() {
                            self.lyrics_follow_paused_until = 0.0;
                            self.lyrics_last_scrolled = (String::new(), None);
                            self.platform.haptic("tick");
                        }
                    });
                }

                // 6. Bottom Mini Seekbar + Transport Bar (hidden when controls_hidden)
                if !hide_controls {
                    child.add_space(6.0);
                    let frac = if dur > 0.0 {
                        (live_t / dur).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    let bar_w = child.available_width().max(120.0);
                    let (bar_r, bar_resp) =
                        child.allocate_exact_size(Vec2::new(bar_w, 28.0), Sense::click_and_drag());
                    let cy = bar_r.center().y;
                    child.painter().line_segment(
                        [Pos2::new(bar_r.left(), cy), Pos2::new(bar_r.right(), cy)],
                        Stroke::new(4.0_f32, Color32::from_white_alpha(55)),
                    );
                    let fill_x = bar_r.left() + bar_r.width() * frac;
                    child.painter().line_segment(
                        [Pos2::new(bar_r.left(), cy), Pos2::new(fill_x, cy)],
                        Stroke::new(4.0_f32, pal.highlight),
                    );
                    let thumb_r = if bar_resp.dragged() { 8.0 } else { 6.0 };
                    child
                        .painter()
                        .circle_filled(Pos2::new(fill_x, cy), thumb_r, Color32::WHITE);
                    if (bar_resp.clicked() || bar_resp.dragged()) && dur > 0.0 {
                        if let Some(pos) = bar_resp.interact_pointer_pos() {
                            let f =
                                ((pos.x - bar_r.left()) / bar_r.width().max(1.0)).clamp(0.0, 1.0)
                                    as f64;
                            self.player.seek_to(f * dur);
                        }
                    }

                    child.horizontal(|ui| {
                        ui.label(
                            RichText::new(format_time(live_t))
                                .monospace()
                                .size(11.5)
                                .color(Color32::from_white_alpha(195)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format_time(dur))
                                    .monospace()
                                    .size(11.5)
                                    .color(Color32::from_white_alpha(195)),
                            );
                        });
                    });

                    child.add_space(4.0);
                    child.horizontal(|ui| {
                        let ctrl_w = 44.0 + 26.0 + 52.0 + 26.0 + 44.0;
                        let pad_l = ((ui.available_width() - ctrl_w) * 0.5).max(0.0);
                        ui.add_space(pad_l);
                        if icon_btn(
                            ui,
                            "lfs_mob_prev",
                            Icon::SkipBack,
                            44.0,
                            24.0,
                            Color32::WHITE,
                            Color32::from_white_alpha(30),
                        )
                        .clicked()
                        {
                            self.player.previous_track();
                            self.platform.haptic("click");
                        }
                        ui.add_space(26.0);
                        if icon_circle_btn(
                            ui,
                            "lfs_mob_play",
                            if snap.is_playing {
                                Icon::Pause
                            } else {
                                Icon::Play
                            },
                            52.0,
                            24.0,
                            pal.highlight,
                            pal.text_inverse,
                        )
                        .clicked()
                        {
                            self.player.toggle_play();
                            self.platform.haptic("click");
                        }
                        ui.add_space(26.0);
                        if icon_btn(
                            ui,
                            "lfs_mob_next",
                            Icon::SkipForward,
                            44.0,
                            24.0,
                            Color32::WHITE,
                            Color32::from_white_alpha(30),
                        )
                        .clicked()
                        {
                            self.player.next_track();
                            self.platform.haptic("click");
                        }
                    });
                } else if now_s < self.sheets.lyrics_fs_hint_until {
                    // 3s floating hint pill after hiding controls
                    let pill_r = Rect::from_center_size(
                        Pos2::new(bg_rect.center().x, bg_rect.bottom() - inset_bottom - 30.0),
                        Vec2::new(236.0, 32.0),
                    );
                    ui.painter()
                        .rect_filled(pill_r, CornerRadius::same(16), Color32::from_black_alpha(165));
                    ui.painter().text(
                        pill_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Tap anywhere to show controls",
                        egui::FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                    ctx.request_repaint();
                }
            });

        if toggle_controls_tap {
            let next_hidden = !self.sheets.lyrics_fs_hide_controls;
            self.sheets.lyrics_fs_hide_controls = next_hidden;
            if next_hidden {
                self.sheets.lyrics_fs_hint_until = now_s + 3.0;
            }
            self.platform.haptic("tick");
        }
        if layout_changed {
            self.sheets.lyrics_fs_layout = layout.clone();
            self.player.save_lyrics_fs_layout(layout);
        }
        if let Some(idx) = open_card_for {
            if let Some(line) = state.lines.get(idx) {
                let before = if idx > 0 {
                    vec![state.lines[idx - 1].text.clone()]
                } else {
                    Vec::new()
                };
                let after = state
                    .lines
                    .get(idx + 1)
                    .map(|l| vec![l.text.clone()])
                    .unwrap_or_default();
                self.open_lyric_card_sheet(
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
        }
        if open_lyrics_mgr {
            self.open_lyrics_manager_sheet(ctx, ct, dur);
        }
        if should_close {
            self.close_lyrics_fullscreen();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_and_cover_scales_clamp_cleanly() {
        assert_eq!(clamp_lyrics_scale(0.1), LYRICS_SCALE_MIN);
        assert_eq!(clamp_lyrics_scale(2.5), LYRICS_SCALE_MAX);
        assert_eq!(clamp_lyrics_scale(f32::NAN), 1.0);
        assert_eq!(clamp_lyrics_scale(1.234), 1.23);

        assert_eq!(clamp_cover_scale(0.2), COVER_SCALE_MIN);
        assert_eq!(clamp_cover_scale(3.0), COVER_SCALE_MAX);
        assert_eq!(clamp_cover_scale(1.1), 1.1);
    }

    #[test]
    fn drag_dismiss_threshold_and_long_press_work() {
        assert!(!should_dismiss_lyrics_drag(40.0, 50.0));
        assert!(should_dismiss_lyrics_drag(90.0, 0.0));
        assert!(should_dismiss_lyrics_drag(26.0, 420.0));
        assert!(!should_dismiss_lyrics_drag(10.0, 500.0));

        let p0 = Pos2::new(100.0, 200.0);
        assert!(!is_long_press_ready(1.0, 1.2, p0, p0));
        assert!(is_long_press_ready(1.0, 1.5, p0, Pos2::new(105.0, 204.0)));
        assert!(!is_long_press_ready(1.0, 1.6, p0, Pos2::new(140.0, 200.0)));
    }
}
