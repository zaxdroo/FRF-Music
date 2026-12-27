//! 1:1 Mobile `NowPlayingScreen` full-screen vertical sheet and embedded `LyricsPanel`
//! with word-by-word karaoke sweep, drag-down-to-dismiss physics, dynamic multi-stop album-art
//! gradients, spinning vinyl / square cover toggle, double-tap heart burst, Ring/Bars/Wave
//! visualizers, audio quality/source & modifier micro-chips, seekbar with live scrub timestamp
//! preview pill + A-B loop + cyan bookmarks, Next Up peek strip, and Lyrics/Queue/Related/Info tabs.

use crate::ui_widgets_mobile::SidewaysRow;
use crate::android_platform::SafeAreaInsets;
use crate::android_player::UiSnapshot;
use crate::covers::{paint_rounded_cover, paint_vertical_gradient, ArtPalette, CoverArt};
use crate::icons::{self, Icon};
use crate::lyric_card::LyricCardInput;
use crate::lyrics::{
    active_line_index, has_synced_timings, has_word_timings, line_progress, strip_lrc_timestamps,
    word_progress, LyricLine,
};
use crate::models::{RepeatMode, Track};
use crate::theme::{blend, bold_text, with_alpha, ThemePalette};
use crate::ui_mobile::{ContextTarget, MobileApp, NowPlayingTab};
use crate::ui_widgets_mobile::{
    classify_horizontal_swipe, compute_reorder_target, format_duration_words,
    format_file_size, format_time, icon_btn, micro_chip, paint_dnd_floating_badge,
    paint_dnd_insertion_line, paint_drag_grip, paint_drag_pill, paint_eq_bars, paint_ring_viz,
    paint_strip_viz, paint_vinyl_or_cover, pill_btn, should_dismiss_now_playing, DOUBLE_TAP_SECS,
    EQ_PRESETS, NP_DISMISS_DRAG_Y, NP_SWIPE_TAB_DX,
};
use egui::{Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

impl MobileApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_now_playing_screen(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        insets: SafeAreaInsets,
        now_s: f32,
    ) {
        let Some(ct) = snap.current_track.clone() else {
            self.expanded_player = false;
            self.expanded_drag_y = 0.0;
            return;
        };
        let outer_rect = ui.max_rect();
        let top_inset = insets.top.max(14.0);
        let bottom_inset = insets.bottom.max(12.0);

        // Background vertical drag-down-to-minimize + horizontal swipe-to-switch-tab gesture.
        // Strictly excludes the top header button strip so tapping `v` minimize / EQ / Queue / X
        // is NEVER intercepted by the background gesture recognizer!
        let gesture_rect = Rect::from_min_max(
            Pos2::new(outer_rect.left(), (outer_rect.top() + top_inset + 52.0).min(outer_rect.bottom())),
            outer_rect.right_bottom(),
        );
        let bg_drag = ui.interact(gesture_rect, Id::new("mobile_np_bg_gesture"), Sense::drag());
        if self.np_scroll_track != ct.id {
            self.np_scroll_track = ct.id.clone();
            self.np_scroll = 0.0;
        }
        let on_art_page = self.now_playing_tab == NowPlayingTab::Artwork;
        // Glides on after a flick.
        if on_art_page && !ctx.input(|i| i.pointer.primary_down()) && self.np_scroll_speed.abs() > 20.0 {
            let dt = ctx.input(|i| i.stable_dt.min(0.05));
            self.np_scroll = (self.np_scroll + self.np_scroll_speed * dt).clamp(0.0, self.np_scroll_max);
            self.np_scroll_speed *= (-4.0 * dt).exp();
            ctx.request_repaint();
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.np_scroll_speed = 0.0;
        }
        if on_art_page {
            let (down, origin, pos, step, vy) = ctx.input(|i| {
                (i.pointer.primary_down(), i.pointer.press_origin(), i.pointer.interact_pos(), i.pointer.delta().y, i.pointer.velocity().y)
            });
            // The verdict is kept through the lift-off frame (so the seek bar can see it)
            // and forgotten when the next touch starts.
            if ctx.input(|i| i.pointer.any_pressed()) {
                self.np_swipe_vertical = None;
            }
            if down {
                // Not while a menu is open over the player.
                let ours = origin.is_some_and(|o| gesture_rect.contains(o) && ctx.layer_id_at(o) == Some(ui.layer_id()));
                if let (true, Some(origin), Some(pos)) = (ours, origin, pos) {
                    let moved = pos - origin;
                    let mut step = step;
                    if self.np_swipe_vertical.is_none() && moved.length() > 8.0 {
                        self.np_swipe_vertical = Some(moved.y.abs() > moved.x.abs());
                        step = moved.y;
                    }
                    if self.np_swipe_vertical == Some(true) {
                        if self.expanded_drag_y <= 0.5 && (self.np_scroll > 0.0 || step < 0.0) {
                            self.np_scroll = (self.np_scroll - step).clamp(0.0, self.np_scroll_max);
                        } else {
                            // Already at the top: pulling down closes the player.
                            self.expanded_drag_y = (self.expanded_drag_y + step).clamp(0.0, outer_rect.height() * 0.75);
                        }
                        self.np_scroll_speed = -vy;
                    }
                }
            } else if ctx.input(|i| i.pointer.any_released()) && self.np_swipe_vertical == Some(true) {
                if should_dismiss_now_playing(self.expanded_drag_y, vy) {
                    self.expanded_player = false;
                    self.expanded_drag_y = 0.0;
                    self.np_swipe_accum = Vec2::ZERO;
                    self.platform.haptic("tick");
                    return;
                }
                if self.np_scroll <= 0.0 {
                    self.np_scroll_speed = 0.0;
                }
            }
        } else {
            self.np_swipe_vertical = None;
        }
        if bg_drag.drag_started() {
            self.np_swipe_from_cover = ctx
                .input(|i| i.pointer.press_origin())
                .is_some_and(|p| self.np_cover_rect.contains(p));
        }
        if bg_drag.dragged() {
            let d = bg_drag.drag_delta();
            self.np_swipe_accum += d;
            let vertical = self.np_swipe_accum.y.abs() > self.np_swipe_accum.x.abs() * 1.1;
            if vertical && !on_art_page && self.np_swipe_accum.y > 0.0 {
                self.expanded_drag_y =
                    (self.expanded_drag_y + d.y).clamp(0.0, outer_rect.height() * 0.75);
            }
        } else if bg_drag.drag_stopped() {
            let vy = ctx.input(|i| i.pointer.velocity().y);
            if should_dismiss_now_playing(self.expanded_drag_y, vy) {
                self.expanded_player = false;
                self.expanded_drag_y = 0.0;
                self.np_swipe_accum = Vec2::ZERO;
                self.platform.haptic("tick");
                return;
            }
            let tab_dir =
                classify_horizontal_swipe(self.np_swipe_accum.x, self.np_swipe_accum.y, NP_SWIPE_TAB_DX);
            if tab_dir != 0 && self.expanded_drag_y < 24.0 {
                if on_art_page && self.np_swipe_from_cover {
                    // Swiping the artwork changes song; elsewhere it changes page.
                    if tab_dir > 0 {
                        self.player.next_track();
                    } else {
                        self.player.previous_track();
                    }
                } else {
                    self.now_playing_tab = self.now_playing_tab.step(tab_dir);
                }
                self.platform.haptic("tick");
            }
            self.np_swipe_accum = Vec2::ZERO;
        } else if self.expanded_drag_y > 0.5 && !ctx.input(|i| i.pointer.primary_down()) {
            self.expanded_drag_y *= 0.72;
            if self.expanded_drag_y < 0.8 {
                self.expanded_drag_y = 0.0;
            } else {
                ctx.request_repaint();
            }
        }

        let drag_off = self.expanded_drag_y;
        let rect = outer_rect.translate(Vec2::new(0.0, drag_off));
        let mut sheet_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let ui = &mut sheet_ui;

        // Multi-stop dynamic album-art gradient + soft blurred cover glow + dark contrast scrim (spec §1.4)
        if snap.settings.album_art_colors.unwrap_or(true) {
            if let Some(ap) = art_pal {
                if let Some(tex) = cover_tex {
                    let scaled = Rect::from_center_size(rect.center(), rect.size() * 1.45);
                    ui.painter().with_clip_rect(rect).image(
                        tex.small.id(),
                        scaled,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 110),
                    );
                }
                let mid_y = rect.top() + rect.height() * 0.36;
                let top_r = Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_y));
                let bot_r = Rect::from_min_max(Pos2::new(rect.left(), mid_y), rect.right_bottom());
                let mid_col = blend(ap.dark, pal.primary, 0.22);
                paint_vertical_gradient(ui.painter(), top_r, with_alpha(ap.dark, 225), with_alpha(mid_col, 220));
                paint_vertical_gradient(ui.painter(), bot_r, with_alpha(mid_col, 220), with_alpha(pal.primary, 245));
                paint_vertical_gradient(
                    ui.painter(),
                    rect,
                    Color32::from_black_alpha(85),
                    Color32::from_black_alpha(220),
                );
            }
        }

        if drag_off >= NP_DISMISS_DRAG_Y {
            let pill_center = Pos2::new(rect.center().x, rect.top() + top_inset + 4.0);
            paint_drag_pill(ui.painter(), pill_center, 235);
            ui.painter().text(
                Pos2::new(rect.center().x, pill_center.y + 10.0),
                egui::Align2::CENTER_TOP,
                "Release to minimize",
                egui::FontId::proportional(11.0),
                pal.text_secondary,
            );
        }

        // Main inner padded frame (matches React NowPlayingScreen exact spacing)
        let h_pad = 20.0_f32;
        let inner = Rect::from_min_max(
            Pos2::new(rect.left() + insets.left + h_pad, rect.top() + top_inset + 4.0),
            Pos2::new(
                (rect.right() - insets.right - h_pad).max(rect.left() + 200.0),
                (rect.bottom() - bottom_inset - 4.0).max(rect.top() + 240.0),
            ),
        );
        let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let ui = &mut content_ui;

        // 1. Top Navigation Header (ChevronDown | AddPlaylist, EQ, Queue, More | Stop X)
        ui.horizontal(|ui| {
            // Left: Minimize ChevronDown (44dp target)
            let (min_r, min_resp) = ui.allocate_exact_size(Vec2::splat(42.0), Sense::click());
            if min_resp.is_pointer_button_down_on() {
                ui.painter().circle_filled(min_r.center(), 20.0, with_alpha(pal.card, 200));
            }
            let c = min_r.center();
            let sw = Stroke::new(2.2_f32, pal.text_primary);
            ui.painter().line_segment([Pos2::new(c.x - 7.5, c.y - 3.5), Pos2::new(c.x, c.y + 4.5)], sw);
            ui.painter().line_segment([Pos2::new(c.x, c.y + 4.5), Pos2::new(c.x + 7.5, c.y - 3.5)], sw);
            if min_resp.clicked() {
                self.expanded_player = false;
                self.expanded_drag_y = 0.0;
                self.platform.haptic("tick");
            }

            // Center 4-button action cluster (matching React 1:1; Cast also inside More + EQ/Queue direct)
            let center_w = (ui.available_width() - 48.0).max(160.0);
            ui.allocate_ui_with_layout(
                Vec2::new(center_w, 42.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let group_w = 4.0 * 38.0 + 3.0 * 4.0;
                    let lead = ((center_w - group_w) * 0.5).max(0.0);
                    ui.add_space(lead);
                    if icon_btn(ui, "np_top_addpl", Icon::ListPlus, 38.0, 19.0, pal.text_secondary, pal.card)
                        .clicked()
                    {
                        self.open_add_to_playlist(ct.clone());
                    }
                    let eq_col = if snap.settings.equalizer.enabled {
                        pal.highlight
                    } else {
                        pal.text_secondary
                    };
                    if icon_btn(ui, "np_top_eq", Icon::Sliders, 38.0, 19.0, eq_col, pal.card)
                        .clicked()
                    {
                        self.open_equalizer();
                    }
                    let q_col = if self.now_playing_tab == NowPlayingTab::Queue {
                        pal.highlight
                    } else {
                        pal.text_secondary
                    };
                    if icon_btn(ui, "np_top_queue", Icon::ListMusic, 38.0, 19.0, q_col, pal.card)
                        .clicked()
                    {
                        self.now_playing_tab = if self.now_playing_tab == NowPlayingTab::Queue {
                            NowPlayingTab::Artwork
                        } else {
                            NowPlayingTab::Queue
                        };
                    }
                    if icon_btn(ui, "np_top_more", Icon::MoreVertical, 38.0, 19.0, pal.text_secondary, pal.card)
                        .clicked()
                    {
                        self.open_track_options(ct.clone(), None, false);
                    }
                },
            );

            // Right: Stop & Close X
            if icon_btn(
                ui,
                "np_top_stop",
                Icon::Close,
                42.0,
                21.0,
                pal.text_secondary,
                Color32::from_rgba_unmultiplied(248, 113, 113, 50),
            )
            .clicked()
            {
                self.expanded_player = false;
                self.expanded_drag_y = 0.0;
                self.player.stop_playback();
                self.platform.stop_media_service();
                return;
            }
        });

        // Active sleep timer pill beneath top bar
        if let Some(ref sl) = snap.sleep_label {
            ui.vertical_centered(|ui| {
                if micro_chip(ui, &format!("⏱ {sl} ×"), true, pal).clicked() {
                    self.player.set_sleep_timer(0);
                    self.show_toast("Sleep timer cancelled", now_s as f64);
                }
            });
            ui.add_space(2.0);
        }

        let art_page = self.now_playing_tab == NowPlayingTab::Artwork;
        let scrolled = if art_page { self.np_scroll } else { 0.0 };
        let view = Rect::from_min_max(
            Pos2::new(inner.left(), ui.cursor().top()),
            Pos2::new(inner.right(), rect.bottom() - bottom_inset),
        );
        let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(view.translate(Vec2::new(0.0, -scrolled))));
        body_ui.set_clip_rect(view.expand2(Vec2::new(h_pad, 0.0)).intersect(body_ui.clip_rect()));
        let ui = &mut body_ui;

        // 2. Clean Clickable Mode Dots Indicator matching React 1:1 (zero overflowing pill bar!)
        ui.add_space(4.0);
        ui.vertical_centered(|ui| {
            let dot_tabs = NowPlayingTab::ALL;
            let dot_h = 34.0;
            let total_w = 28.0 + 2.0 * 10.0 + 2.0 * 14.0;
            let (dots_r, _) = ui.allocate_exact_size(Vec2::new(total_w, dot_h), Sense::hover());
            let mut x = dots_r.left();
            for (di, tab) in dot_tabs.iter().enumerate() {
                let active = self.now_playing_tab == *tab;
                let w = if active { 28.0 } else { 10.0 };
                let dr = Rect::from_min_size(Pos2::new(x, dots_r.center().y - 5.0), Vec2::new(w, 10.0));
                let hit = dr.expand2(Vec2::new(7.0, 14.0));
                let resp = ui.interact(hit, Id::new(("np_mode_dot", di)), Sense::click());
                let col = if active {
                    pal.highlight
                } else {
                    Color32::from_white_alpha(64)
                };
                ui.painter().rect_filled(dr, CornerRadius::same(5), col);
                if resp.clicked() {
                    self.now_playing_tab = *tab;
                    self.platform.haptic("tick");
                }
                x += w + 14.0;
            }
        });

        ui.add_space(6.0);

        // Compute exact height to reserve for bottom controls so NOTHING ever clips vertically!
        let has_bookmarks = !snap.current_bookmarks.is_empty();
        let bottom_reserve = if self.now_playing_tab == NowPlayingTab::Artwork {
            let mut h = 292.0;
            if self.expanded_show_sleep {
                h += 42.0;
            }
            if has_bookmarks {
                h += 30.0;
            }
            h
        } else {
            let mut h = 152.0;
            if self.expanded_show_sleep {
                h += 42.0;
            }
            h
        };

        // Tall phones give the extra height to the artwork so the controls sit at the bottom.
        let center_h = (ui.available_height() - bottom_reserve).clamp(160.0, 560.0);
        let avail_w = ui.available_width();

        // 3. Center Stage Panel (Artwork / Lyrics / Queue / Related / Track Info)
        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, center_h),
            Layout::top_down(Align::LEFT),
            |ui| match self.now_playing_tab {
                NowPlayingTab::Artwork => {
                    self.draw_np_artwork_stage(ui, ctx, snap, pal, &ct, cover_tex, art_pal, now_s);
                }
                NowPlayingTab::Lyrics => {
                    self.draw_lyrics_panel(ui, ctx, snap, pal, &ct, now_s as f64);
                }
                NowPlayingTab::Queue => {
                    self.draw_np_queue_section(ui, ctx, snap, pal, &ct, now_s);
                }
                NowPlayingTab::Related => {
                    self.draw_np_related_section(ui, ctx, snap, pal, &ct, now_s);
                }
                NowPlayingTab::Info => {
                    self.draw_np_track_info(ui, ctx, snap, pal, &ct, now_s);
                }
            },
        );

        // 4. Title + Artist + Favorite + Compact Audio Micro-Chips (in Artwork mode)
        if self.now_playing_tab == NowPlayingTab::Artwork {
            ui.add_space(8.0);
            let is_fav = snap.favorites.iter().any(|id| id == &ct.id);
            ui.horizontal(|ui| {
                let text_w = (ui.available_width() - 50.0).max(120.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    let title_sz = if ct.title.chars().count() > 26 { 20.0 } else { 23.0 };
                    let full_open = self.full_title_track_id.as_deref() == Some(ct.id.as_str());
                    let lbl = egui::Label::new(bold_text(&ct.title, title_sz, pal.text_primary))
                        .sense(Sense::click());
                    let title_resp = if full_open {
                        ui.add(lbl.wrap())
                    } else {
                        ui.add(lbl.truncate())
                    };
                    if title_resp.clicked() {
                        self.full_title_track_id = if full_open { None } else { Some(ct.id.clone()) };
                    }

                    let art_resp = ui.add(
                        egui::Label::new(
                            RichText::new(&ct.artist)
                                .size(15.0)
                                .color(pal.text_secondary),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    );
                    if art_resp.clicked() {
                        let a = ct.artist.clone();
                        self.open_artist(&a, ctx);
                    }
                    if let Some(ref cast_dev) = snap.active_cast_name {
                        ui.label(bold_text(format!("Casting to {cast_dev}"), 11.5, pal.highlight));
                    }
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_btn(
                        ui,
                        "np_like_btn",
                        Icon::Heart { filled: is_fav },
                        44.0,
                        25.0,
                        if is_fav { pal.highlight } else { pal.text_secondary },
                        pal.card,
                    )
                    .clicked()
                    {
                        self.platform.haptic("click");
                        if !is_fav {
                            self.heart_pop_until = now_s as f64 + 0.85;
                        }
                        self.player.toggle_favorite(&ct);
                    }
                });
            });
        }

        // 5. Seekbar + Scrub Preview Pill + A-B Loop + Bookmarks + Transport Controls
        ui.add_space(6.0);
        self.draw_seekbar_and_transport(ui, snap, pal, &ct, now_s);

        // 6. Optional inline Sleep Timer strip
        if self.expanded_show_sleep {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(bold_text("Sleep:", 12.0, pal.text_secondary));
                for (mins, lbl) in [
                    (0, "Off"),
                    (15, "15m"),
                    (30, "30m"),
                    (60, "60m"),
                    (-1, "End"),
                ] {
                    let act = snap.settings.sleep_timer_minutes == mins;
                    if micro_chip(ui, lbl, act, pal).clicked() {
                        self.player.set_sleep_timer(mins);
                        self.show_toast(
                            if mins == 0 {
                                "Sleep timer off".to_string()
                            } else {
                                format!("Sleep timer: {lbl}")
                            },
                            now_s as f64,
                        );
                    }
                }
            });
        }

        // 7. Compact Non-Overflowing Tool Strip + Volume Row (in Artwork mode)
        if self.now_playing_tab == NowPlayingTab::Artwork {
            if !snap.current_bookmarks.is_empty() {
                ui.add_space(4.0);
                egui::ScrollArea::horizontal()
                    .id_salt("mobile_np_bookmarks_row")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show_row(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold_text("Markers:", 11.0, pal.text_secondary));
                            for (bi, bm) in snap.current_bookmarks.iter().enumerate() {
                                let bm_id = Id::new(("np_bm_chip", &ct.id, bi));
                                let resp = micro_chip(ui, &format!("{} ×", bm.label), false, pal);
                                let long = self.long_press.check(ctx, bm_id, &resp, now_s as f64);
                                if long || resp.secondary_clicked() {
                                    self.platform.haptic("heavy");
                                    self.player.remove_track_bookmark(&ct.id, bm.time_sec);
                                    self.show_toast("Removed bookmark", now_s as f64);
                                } else if resp.clicked() {
                                    self.player.seek_to(bm.time_sec);
                                }
                            }
                        });
                    });
            }

            // Volume row matching React 1:1 (Volume icon + sleek slider + XX%)
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let mut vol = snap.volume;
                if icon_btn(
                    ui,
                    "np_vol_mute",
                    Icon::Volume { muted: vol <= 0.01 },
                    34.0,
                    18.0,
                    if vol <= 0.01 {
                        Color32::from_rgb(248, 113, 113)
                    } else {
                        pal.text_secondary
                    },
                    pal.card,
                )
                .clicked()
                {
                    if vol <= 0.01 {
                        self.player.set_volume(self.last_nonzero_volume.max(0.5));
                    } else {
                        self.last_nonzero_volume = vol;
                        self.player.set_volume(0.0);
                    }
                }
                let slider_w = (ui.available_width() - 48.0).max(120.0);
                ui.spacing_mut().slider_width = slider_w;
                let slider = ui.add_sized(
                    Vec2::new(slider_w, 24.0),
                    egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false),
                );
                if slider.clicked() {
                    if let Some(p) = slider.interact_pointer_pos() {
                        let knob = 8.0;
                        let at = (p.x - slider.rect.left() - knob) / (slider.rect.width() - 2.0 * knob).max(1.0);
                        self.player.set_volume(at.clamp(0.0, 1.0));
                    }
                } else if slider.changed()
                    && self.np_swipe_vertical != Some(true)
                    && (self.np_swipe_vertical == Some(false) || !ui.input(|i| i.pointer.primary_down()))
                {
                    self.player.set_volume(vol);
                }
                ui.label(
                    RichText::new(format!("{:.0}%", snap.volume * 100.0))
                        .monospace()
                        .size(11.5)
                        .color(pal.text_secondary),
                );
            });
        }

        if art_page {
            ui.add_space(28.0);
            self.draw_np_about(ui, ctx, snap, pal, &ct, now_s);
            ui.add_space(24.0);
            self.np_scroll_max = (ui.min_rect().bottom() + scrolled - view.bottom()).max(0.0);
        }
    }

    /// Below the player, like Spotify: the artist, the song and songs like it.
    fn draw_np_about(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f32,
    ) {
        let artist = ct.artist.split(", ").next().unwrap_or("").trim().to_string();
        let info = self.artist_cache.lock().unwrap().get(&artist).cloned();
        // Fetched once, when the page is first scrolled.
        if info.is_none() && self.np_scroll > 4.0 && !artist.is_empty() && !self.player.offline_only() && self.np_info_requested.insert(artist.clone()) {
            let player = self.player.clone();
            let cache = self.artist_cache.clone();
            let egui_ctx = ctx.clone();
            let name = artist.clone();
            self.player.runtime.spawn(async move {
                let detail = player.youtube.fetch_artist_detail(&name).await;
                cache.lock().unwrap().insert(name, detail);
                egui_ctx.request_repaint();
            });
        }
        let card = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            egui::Frame::NONE
                .fill(with_alpha(pal.card, 235))
                .corner_radius(CornerRadius::same(18))
                .inner_margin(16.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add(ui);
                });
        };

        let mut open = false;
        card(ui, &mut |ui| {
            ui.label(bold_text("About the artist", 15.0, pal.text_primary));
            ui.add_space(10.0);
            if let Some(tex) = info
                .as_ref()
                .filter(|d| !d.photo.is_empty())
                .and_then(|d| self.covers.get_large(ctx, &d.photo))
            {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 190.0), Sense::hover());
                if ui.is_rect_visible(r) {
                    let picture = tex.0.for_extent(r.width());
                    ui.painter().add(
                        egui::epaint::RectShape::filled(r, CornerRadius::same(12), Color32::WHITE)
                            .with_texture(picture.id(), crate::ui_widgets_mobile::cover_uv(picture.size_vec2(), r.size(), 0.25)),
                    );
                }
                ui.add_space(10.0);
            }
            ui.label(bold_text(&artist, 20.0, pal.text_primary));
            match info.as_ref() {
                Some(d) => {
                    if !d.monthly_audience.is_empty() {
                        ui.label(RichText::new(&d.monthly_audience).size(12.5).color(pal.text_secondary));
                    }
                    if !d.description.is_empty() {
                        ui.add_space(8.0);
                        let short: String = d.description.chars().take(320).collect();
                        let dots = if d.description.chars().count() > 320 { "…" } else { "" };
                        ui.add(egui::Label::new(RichText::new(format!("{short}{dots}")).size(13.5).color(pal.text_secondary)).wrap());
                    }
                }
                None => {
                    ui.add_space(8.0);
                    ui.spinner();
                }
            }
            ui.add_space(12.0);
            open |= pill_btn(ui, "Open artist page", false, pal).clicked();
        });

        ui.add_space(14.0);
        card(ui, &mut |ui| {
            ui.label(bold_text("About this song", 15.0, pal.text_primary));
            ui.add_space(10.0);
            let mut rows = vec![("Title", ct.title.clone()), ("Artist", ct.artist.clone())];
            if !ct.album.trim().is_empty() && ct.album != "YouTube Music" {
                rows.push(("Album", ct.album.clone()));
            }
            rows.push(("Length", format_time(ct.duration)));
            for (name, value) in rows {
                ui.label(RichText::new(name).size(11.5).color(pal.text_secondary));
                ui.add(egui::Label::new(RichText::new(value).size(14.5).color(pal.text_primary)).wrap());
                ui.add_space(6.0);
            }
        });

        let similar: Vec<Track> = self
            .more_like
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, _, list)| list.iter().take(6).cloned().collect())
            .unwrap_or_default();
        if !similar.is_empty() {
            ui.add_space(18.0);
            ui.label(bold_text("Similar songs", 15.0, pal.text_primary));
            ui.add_space(8.0);
            for (idx, track) in similar.iter().enumerate() {
                self.draw_mobile_track_row(ui, ctx, snap, pal, now_s, "np_similar", track, &similar, idx, None);
            }
        }
        if open {
            self.open_artist(&artist, ctx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_np_artwork_stage(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        cover_tex: Option<&CoverArt>,
        art_pal: Option<ArtPalette>,
        now_s: f32,
    ) {
        let vis = snap.settings.visualizer_mode.as_str();
        let has_strip = (vis == "bars" || vis == "wave") && snap.is_playing;
        let avail_w = ui.available_width();
        let avail_h = ui.available_height();
        let strip_h = if has_strip { 44.0 } else { 0.0 };
        let art_area_h = (avail_h - strip_h - 6.0).max(140.0);
        let vr = (avail_w * 0.41).min(art_area_h * 0.45).clamp(76.0, 152.0);
        let halo = art_pal.map(|a| a.accent).unwrap_or(pal.highlight);

        let (stage_r, stage_resp) =
            ui.allocate_exact_size(Vec2::new(avail_w, art_area_h), Sense::click());
        self.np_cover_rect = stage_r;
        let center = stage_r.center();

        if vis == "ring" && snap.is_playing {
            paint_ring_viz(ui.painter(), center, vr, &self.player.spectrum_bars(), halo);
        }
        paint_vinyl_or_cover(
            ui.painter(),
            center,
            vr,
            self.square_cover_art,
            self.vinyl_angle,
            cover_tex,
            halo,
            pal,
            snap.is_playing,
            now_s,
        );

        // Double-tap artwork (<300ms) -> like & heart burst animation (spec §4.4)
        if stage_resp.clicked() {
            let t = now_s as f64;
            if t - self.last_art_tap_at < DOUBLE_TAP_SECS {
                self.last_art_tap_at = -10.0;
                let was_fav = snap.favorites.iter().any(|id| id == &ct.id);
                if !was_fav {
                    self.player.toggle_favorite(ct);
                }
                self.heart_pop_until = t + 0.85;
                self.platform.haptic("click");
                self.show_toast("Added to Favorites", t);
            } else {
                self.last_art_tap_at = t;
            }
        }

        if (now_s as f64) < self.heart_pop_until {
            let rem = ((self.heart_pop_until - now_s as f64) / 0.85).clamp(0.0, 1.0) as f32;
            let sz = 54.0 + (1.0 - rem) * 32.0;
            icons::paint(
                ui.painter(),
                Icon::Heart { filled: true },
                center,
                sz,
                with_alpha(pal.highlight, (rem * 245.0) as u8),
            );
            ctx.request_repaint();
        }

        if has_strip {
            ui.add_space(4.0);
            let strip_w = avail_w.min(320.0);
            ui.vertical_centered(|ui| {
                let (sv, _) = ui.allocate_exact_size(Vec2::new(strip_w, 40.0), Sense::hover());
                paint_strip_viz(
                    ui.painter(),
                    sv,
                    vis,
                    &self.player.spectrum_bars(),
                    &self.player.waveform_samples(),
                    halo,
                );
            });
        }
    }

    fn draw_track_status_chips(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f64,
    ) {
        let info = self.player.current_stream_info();
        let src = self.player.current_stream_source();
        let plays = if snap.settings.show_play_counts {
            snap.play_counts.get(&ct.id).copied().unwrap_or(0)
        } else {
            0
        };
        let sp = snap.settings.playback_speed;
        let has_speed = (sp - 1.0).abs() > 0.02;
        let eq = &snap.settings.equalizer;
        let has_eq = eq.enabled
            && (eq.preset != "flat"
                || eq.bands.iter().any(|b| b.abs() > 0.2)
                || eq.bass_boost.abs() > 0.2
                || eq.surround.abs() > 0.2);
        let mono = self.player.mono_audio();
        let bal = self.player.stereo_balance();
        let has_bal = !mono && bal.abs() >= 0.04;
        let cf = snap.settings.crossfade_seconds.unwrap_or(0.0);
        let has_cf = cf >= 0.5;
        let has_ab = snap.ab_loop.is_some();
        let badge = info
            .as_ref()
            .map(|i| i.compact_badge())
            .filter(|s| !s.is_empty());
        let src_tag: Option<String> = src.as_deref().map(|s| match s {
            "Local File" => "LOCAL".to_string(),
            "Offline Cache" => "OFFLINE".to_string(),
            "Direct Stream" => "STREAM".to_string(),
            other => other.to_ascii_uppercase(),
        });

        if badge.is_none()
            && src_tag.is_none()
            && plays == 0
            && !has_speed
            && !has_eq
            && !mono
            && !has_bal
            && !has_cf
            && !has_ab
        {
            return;
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);

            if let Some(ref b) = badge {
                let is_hi = info
                    .as_ref()
                    .is_some_and(|i| i.codec == "FLAC" || i.codec == "ALAC" || i.codec == "WAV");
                if micro_chip(ui, b, is_hi, pal).clicked() {
                    self.open_track_options(ct.clone(), None, true);
                }
            }

            if let Some(ref tag) = src_tag {
                let is_offline = tag == "OFFLINE" || tag == "LOCAL";
                if micro_chip(ui, tag, is_offline, pal).clicked() {
                    self.open_track_options(ct.clone(), None, true);
                }
            }

            if plays > 0 {
                let _ = micro_chip(ui, &format!("×{plays}"), false, pal);
            }

            if has_speed {
                let sp_lbl = format!("{sp:.2}×").replace("0×", "×").replace(".×", "×");
                if micro_chip(ui, &sp_lbl, true, pal).clicked() {
                    self.player.update_settings_with(|s| s.playback_speed = 1.0);
                    self.show_toast("Playback speed reset to 1.0×", now_s);
                }
            }

            if has_eq {
                let preset_name = EQ_PRESETS
                    .iter()
                    .find(|p| p.id == eq.preset)
                    .map(|p| p.name)
                    .unwrap_or(if eq.preset.is_empty() {
                        "Custom"
                    } else {
                        eq.preset.as_str()
                    });
                if micro_chip(ui, &format!("EQ: {preset_name}"), true, pal).clicked() {
                    self.open_equalizer();
                }
            }

            if mono {
                if micro_chip(ui, "MONO", true, pal).clicked() {
                    self.open_equalizer();
                }
            } else if has_bal {
                let bal_lbl = if bal < 0.0 {
                    format!("BAL L{:.0}%", (-bal) * 100.0)
                } else {
                    format!("BAL R{:.0}%", bal * 100.0)
                };
                if micro_chip(ui, &bal_lbl, true, pal).clicked() {
                    self.open_equalizer();
                }
            }

            if has_cf {
                let _ = micro_chip(ui, &format!("XF {cf:.0}s"), false, pal);
            }

            if let Some((a, b_opt)) = snap.ab_loop {
                let lbl = match b_opt {
                    Some(b) => format!("A-B {}–{} ×", format_time(a), format_time(b)),
                    None => format!("Loop A {} ×", format_time(a)),
                };
                if micro_chip(ui, &lbl, true, pal).clicked() {
                    self.player.clear_ab_loop();
                    self.show_toast("A-B loop cleared", now_s);
                }
            }
        });
    }

    fn draw_next_up_peek(&mut self, ui: &mut Ui, pal: &ThemePalette) {
        let Some(next) = self.player.next_up_track() else {
            return;
        };
        ui.add_space(6.0);
        let w = ui.available_width().max(120.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
        let bg = if resp.is_pointer_button_down_on() {
            with_alpha(pal.card, 235)
        } else {
            with_alpha(pal.card, 165)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, with_alpha(pal.border, 140)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "NEXT",
            egui::FontId::proportional(9.5),
            pal.highlight,
        );
        let txt_left = rect.left() + 46.0;
        let txt_w = (rect.right() - txt_left - 28.0).max(40.0);
        let line = format!("{} — {}", next.title, next.artist);
        let galley = ui.painter().layout(
            line,
            egui::FontId::proportional(12.0),
            pal.text_secondary,
            txt_w,
        );
        let clip = Rect::from_min_size(
            Pos2::new(txt_left, rect.center().y - 8.0),
            Vec2::new(txt_w, 16.0),
        );
        ui.painter()
            .with_clip_rect(clip)
            .galley(clip.left_top(), galley, pal.text_secondary);
        icons::paint(
            ui.painter(),
            Icon::SkipForward,
            Pos2::new(rect.right() - 14.0, rect.center().y),
            12.0,
            pal.text_secondary,
        );
        if resp.clicked() {
            self.platform.haptic("click");
            self.player.next_track();
        }
    }

    fn draw_seekbar_and_transport(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f32,
    ) {
        let (live_t, live_d) = self.player.live_timing(snap.duration);
        let display_time = self.scrubbing_time.unwrap_or(live_t);
        let pct = if live_d > 0.0 {
            (display_time / live_d).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        // Generous 36dp touch-friendly seekbar area (spec §4.6)
        let (bar_rect, bar_resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click_and_drag());
        let cy = bar_rect.center().y;
        ui.painter().rect_filled(
            Rect::from_min_max(Pos2::new(bar_rect.left(), cy - 2.2), Pos2::new(bar_rect.right(), cy + 2.2)),
            CornerRadius::same(2),
            Color32::from_white_alpha(40),
        );
        let fill_x = bar_rect.left() + bar_rect.width() * pct;
        ui.painter().rect_filled(
            Rect::from_min_max(Pos2::new(bar_rect.left(), cy - 2.2), Pos2::new(fill_x, cy + 2.2)),
            CornerRadius::same(2),
            pal.highlight,
        );

        // Yellow A-B section loop overlay (#FACC15)
        if let Some((a_sec, b_opt)) = snap.ab_loop {
            if live_d > 0.0 {
                let ax = bar_rect.left() + bar_rect.width() * (a_sec / live_d).clamp(0.0, 1.0) as f32;
                let loop_col = Color32::from_rgb(250, 204, 21);
                if let Some(b_sec) = b_opt {
                    let bx = bar_rect.left() + bar_rect.width() * (b_sec / live_d).clamp(0.0, 1.0) as f32;
                    ui.painter().rect_filled(
                        Rect::from_min_max(Pos2::new(ax.min(bx), cy - 3.2), Pos2::new(ax.max(bx), cy + 3.2)),
                        CornerRadius::same(2),
                        with_alpha(loop_col, 175),
                    );
                    ui.painter().line_segment(
                        [Pos2::new(bx, cy - 7.0), Pos2::new(bx, cy + 7.0)],
                        Stroke::new(2.2_f32, loop_col),
                    );
                }
                ui.painter().line_segment(
                    [Pos2::new(ax, cy - 7.0), Pos2::new(ax, cy + 7.0)],
                    Stroke::new(2.2_f32, loop_col),
                );
            }
        }

        // Cyan Bookmark pins (#38BDF8)
        let mut clicked_bookmark: Option<f64> = None;
        if live_d > 0.0 && !snap.current_bookmarks.is_empty() {
            let pin_col = Color32::from_rgb(56, 189, 248);
            for (bi, bm) in snap.current_bookmarks.iter().enumerate() {
                let bx =
                    bar_rect.left() + bar_rect.width() * (bm.time_sec / live_d).clamp(0.0, 1.0) as f32;
                let pin_r = Rect::from_center_size(Pos2::new(bx, cy), Vec2::new(16.0, 24.0));
                let pin_resp = ui.interact(pin_r, Id::new(("mobile_bm_pin", &ct.id, bi)), Sense::click());
                ui.painter().line_segment(
                    [Pos2::new(bx, cy - 6.0), Pos2::new(bx, cy + 6.0)],
                    Stroke::new(2.0_f32, pin_col),
                );
                ui.painter().circle_filled(Pos2::new(bx, cy - 6.0), 2.8, pin_col);
                if pin_resp.clicked() {
                    clicked_bookmark = Some(bm.time_sec);
                }
            }
        }
        if let Some(bm_t) = clicked_bookmark {
            self.platform.haptic("tick");
            self.player.seek_to(bm_t);
        }

        // Thumb + live scrub timestamp preview pill
        let thumb_r = if bar_resp.dragged() { 7.5 } else { 5.5 };
        ui.painter()
            .circle_filled(Pos2::new(fill_x, cy), thumb_r, pal.highlight);

        if (bar_resp.dragged() || bar_resp.hovered()) && live_d > 0.0 && bar_rect.width() > 24.0 {
            if let Some(ptr) = bar_resp
                .interact_pointer_pos()
                .or_else(|| bar_resp.hover_pos())
            {
                let hx = ptr.x.clamp(bar_rect.left(), bar_rect.right());
                let hover_t = (((hx - bar_rect.left()) / bar_rect.width()).clamp(0.0, 1.0) as f64)
                    * live_d;
                let near_bm = snap.current_bookmarks.iter().find(|bm| {
                    let bx = bar_rect.left()
                        + bar_rect.width() * (bm.time_sec / live_d).clamp(0.0, 1.0) as f32;
                    (bx - hx).abs() <= 10.0
                });
                let tip_txt = match near_bm {
                    Some(bm) if !bm.label.is_empty() && bm.label != format_time(bm.time_sec) => {
                        format!("{} · {}", format_time(hover_t), bm.label)
                    }
                    _ => format_time(hover_t),
                };
                let tip_painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    Id::new(("mobile_seek_tip", &ct.id)),
                ));
                let galley = tip_painter.layout_no_wrap(
                    tip_txt,
                    egui::FontId::monospace(11.0),
                    pal.text_primary,
                );
                let pw = galley.size().x + 14.0;
                let ph = 22.0_f32;
                let cx = hx.clamp(
                    bar_rect.left() + pw * 0.5,
                    (bar_rect.right() - pw * 0.5).max(bar_rect.left() + pw * 0.5),
                );
                let pill_r = Rect::from_center_size(
                    Pos2::new(cx, bar_rect.top() - ph * 0.5 - 6.0),
                    Vec2::new(pw, ph),
                );
                tip_painter.rect_filled(pill_r, CornerRadius::same(6), with_alpha(pal.surface, 244));
                tip_painter.rect_stroke(
                    pill_r,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, with_alpha(pal.highlight, 165)),
                    egui::StrokeKind::Inside,
                );
                tip_painter.galley(
                    Pos2::new(
                        pill_r.center().x - galley.size().x * 0.5,
                        pill_r.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    pal.text_primary,
                );
            }
        }

        if self.np_swipe_vertical == Some(true) {
            self.scrubbing_time = None;
        } else if live_d > 0.0 && clicked_bookmark.is_none() {
            if let Some(pos) = bar_resp.interact_pointer_pos() {
                let ratio = ((pos.x - bar_rect.left()) / bar_rect.width()).clamp(0.0, 1.0) as f64;
                if bar_resp.dragged() {
                    self.scrubbing_time = Some(ratio * live_d);
                } else if bar_resp.drag_stopped() || bar_resp.clicked() {
                    self.scrubbing_time = None;
                    self.player.seek_to(ratio * live_d);
                }
            } else if bar_resp.drag_stopped() {
                if let Some(t) = self.scrubbing_time.take() {
                    self.player.seek_to(t);
                }
            }
        }

        // Timestamps row: elapsed | remaining/total toggle
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format_time(display_time))
                    .monospace()
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dur_txt = if self.show_remaining_time && live_d > 0.0 {
                    format!("-{}", format_time((live_d - display_time).max(0.0)))
                } else {
                    format_time(live_d)
                };
                if ui
                    .add(
                        egui::Label::new(
                            RichText::new(dur_txt)
                                .monospace()
                                .size(12.0)
                                .color(pal.text_secondary),
                        )
                        .sense(Sense::click()),
                    )
                    .clicked()
                {
                    self.show_remaining_time = !self.show_remaining_time;
                }
            });
        });

        // Main 5-Button Transport Bar (Repeat | Prev | 64dp Play/Pause | Next | Shuffle)
        ui.add_space(6.0);
        let row_w = ui.available_width();
        let (tr_r, _) = ui.allocate_exact_size(Vec2::new(row_w, 66.0), Sense::hover());
        let cy = tr_r.center().y;
        let xs = [
            tr_r.left() + 22.0,
            tr_r.left() + row_w * 0.27,
            tr_r.center().x,
            tr_r.right() - row_w * 0.27,
            tr_r.right() - 22.0,
        ];

        // Repeat
        let rep_r = Rect::from_center_size(Pos2::new(xs[0], cy), Vec2::splat(44.0));
        let rep_resp = ui.interact(rep_r, Id::new("np_tr_rep"), Sense::click());
        if snap.repeat_mode != RepeatMode::Off {
            ui.painter().circle_filled(rep_r.center(), 20.0, pal.card);
        }
        icons::paint(
            ui.painter(),
            Icon::Repeat {
                one: snap.repeat_mode == RepeatMode::One,
            },
            rep_r.center(),
            22.0,
            if snap.repeat_mode != RepeatMode::Off {
                pal.highlight
            } else {
                pal.text_secondary
            },
        );
        if rep_resp.clicked() {
            self.platform.haptic("tick");
            self.player.toggle_repeat_mode();
        }

        // Previous
        let prev_r = Rect::from_center_size(Pos2::new(xs[1], cy), Vec2::splat(48.0));
        let prev_resp = ui.interact(prev_r, Id::new("np_tr_prev"), Sense::click());
        if prev_resp.is_pointer_button_down_on() {
            ui.painter().circle_filled(prev_r.center(), 23.0, with_alpha(pal.card, 180));
        }
        icons::paint(ui.painter(), Icon::SkipBack, prev_r.center(), 28.0, pal.text_primary);
        if prev_resp.clicked() {
            self.platform.haptic("click");
            self.player.previous_track();
        }

        // Primary 64dp Play/Pause Circle with bounce
        let bounce_scale = if (now_s as f64) < self.play_bounce_until {
            let p = ((self.play_bounce_until - now_s as f64) / 0.25).clamp(0.0, 1.0) as f32;
            1.0 - 0.10 * (p * std::f32::consts::PI).sin()
        } else {
            1.0
        };
        let play_r = Rect::from_center_size(Pos2::new(xs[2], cy), Vec2::splat(64.0));
        let play_resp = ui.interact(play_r, Id::new("np_tr_pp"), Sense::click());
        let rad = 31.0 * bounce_scale * if play_resp.is_pointer_button_down_on() { 0.94 } else { 1.0 };
        ui.painter().circle_filled(play_r.center(), rad, pal.highlight);
        if snap.is_resolving && !snap.is_playing {
            let ang = now_s * 5.0;
            let sr = 13.0;
            ui.painter().circle_stroke(
                play_r.center(),
                sr,
                Stroke::new(2.5_f32, with_alpha(pal.text_inverse, 90)),
            );
            ui.painter().line_segment(
                [
                    play_r.center() + Vec2::new(ang.cos() * sr, ang.sin() * sr),
                    play_r.center() + Vec2::new((ang + 2.1).cos() * sr, (ang + 2.1).sin() * sr),
                ],
                Stroke::new(3.0_f32, pal.text_inverse),
            );
        } else if snap.is_playing {
            icons::paint(ui.painter(), Icon::Pause, play_r.center(), 28.0, pal.text_inverse);
        } else {
            icons::paint(
                ui.painter(),
                Icon::Play,
                play_r.center() + Vec2::new(2.0, 0.0),
                28.0,
                pal.text_inverse,
            );
        }
        if play_resp.clicked() {
            self.play_bounce_until = now_s as f64 + 0.25;
            self.platform.haptic("click");
            self.player.toggle_play();
        }

        // Next
        let next_r = Rect::from_center_size(Pos2::new(xs[3], cy), Vec2::splat(48.0));
        let next_resp = ui.interact(next_r, Id::new("np_tr_next"), Sense::click());
        if next_resp.is_pointer_button_down_on() {
            ui.painter().circle_filled(next_r.center(), 23.0, with_alpha(pal.card, 180));
        }
        icons::paint(ui.painter(), Icon::SkipForward, next_r.center(), 28.0, pal.text_primary);
        if next_resp.clicked() {
            self.platform.haptic("click");
            self.player.next_track();
        }

        // Shuffle
        let shuf_r = Rect::from_center_size(Pos2::new(xs[4], cy), Vec2::splat(44.0));
        let shuf_resp = ui.interact(shuf_r, Id::new("np_tr_shuf"), Sense::click());
        if snap.is_shuffle {
            ui.painter().circle_filled(shuf_r.center(), 20.0, pal.card);
        }
        icons::paint(
            ui.painter(),
            Icon::Shuffle,
            shuf_r.center(),
            22.0,
            if snap.is_shuffle {
                pal.highlight
            } else {
                pal.text_secondary
            },
        );
        if shuf_resp.clicked() {
            self.platform.haptic("tick");
            self.player.toggle_shuffle();
        }
    }

    // -----------------------------------------------------------------------
    // Word-by-word & Line-timed Karaoke Sweep + Embedded LyricsPanel (§5.1)
    // -----------------------------------------------------------------------

    pub(crate) fn build_karaoke_job(
        line: &LyricLine,
        next_line: Option<&LyricLine>,
        lyric_time: f64,
        word_time: f64,
        font_size: f32,
        pal: &ThemePalette,
    ) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let font = egui::FontId::proportional(font_size);
        let unsung_col = with_alpha(pal.text_primary, 115);
        let sung_col = pal.highlight;

        if !line.words.is_empty() {
            for (wi, w) in line.words.iter().enumerate() {
                let prog = word_progress(line, wi, next_line, word_time);
                if prog >= 0.98 {
                    job.append(&w.text, 0.0, egui::TextFormat::simple(font.clone(), sung_col));
                } else if prog <= 0.02 {
                    job.append(&w.text, 0.0, egui::TextFormat::simple(font.clone(), unsung_col));
                } else {
                    let chars: Vec<char> = w.text.chars().collect();
                    let split = ((chars.len() as f32) * prog).round() as usize;
                    let split = split.clamp(0, chars.len());
                    if split > 0 {
                        let s1: String = chars[..split].iter().collect();
                        job.append(&s1, 0.0, egui::TextFormat::simple(font.clone(), sung_col));
                    }
                    if split < chars.len() {
                        let s2: String = chars[split..].iter().collect();
                        let mid = blend(unsung_col, sung_col, prog * 0.45);
                        job.append(&s2, 0.0, egui::TextFormat::simple(font.clone(), mid));
                    }
                }
            }
            return job;
        }

        // Line-timed sweep fallback
        let fill = line_progress(line, next_line, lyric_time + 0.25);
        let chars: Vec<char> = line.text.chars().collect();
        let split = ((chars.len() as f32) * fill).round() as usize;
        let split = split.clamp(0, chars.len());
        if split > 0 {
            let s1: String = chars[..split].iter().collect();
            job.append(&s1, 0.0, egui::TextFormat::simple(font.clone(), sung_col));
        }
        if split < chars.len() {
            let s2: String = chars[split..].iter().collect();
            job.append(&s2, 0.0, egui::TextFormat::simple(font, unsung_col));
        }
        job
    }

    fn draw_lyrics_panel(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f64,
    ) {
        let state = self.lyrics_state.lock().unwrap().clone_or_extract();
        let offset = *self
            .lyrics_offsets
            .entry(ct.id.clone())
            .or_insert_with(|| self.player.lyric_offset(&ct.id));
        let (live_t, live_d) = self.player.live_timing(snap.duration);

        let lyric_time = live_t - offset as f64 + 0.15;
        let word_time = live_t - offset as f64 + 0.05;
        let active_idx = active_line_index(&state.lines, lyric_time);
        let is_word_synced = has_word_timings(&state.lines);
        let is_synced = has_synced_timings(&state.lines);

        // The real app's controls only, in two centred rows.
        let width = ui.available_width();
        let centred = |ui: &mut Ui, key: &str, row: &mut dyn FnMut(&mut Ui)| {
            let id = Id::new(("lyrics_row_w", key));
            let last = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_space(((width - last) * 0.5).max(0.0));
                let drawn = ui.scope(|ui| {
                    ui.horizontal(|ui| row(ui));
                });
                let w = drawn.response.rect.width();
                if (w - last).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(id, w));
                    ui.ctx().request_repaint();
                }
            });
        };
        let mut open_full = false;
        let mut toggle_follow = false;
        let mut nudge = 0.0_f32;
        let mut copy = false;
        let mut share = false;
        centred(ui, "main", &mut |ui| {
            open_full |= micro_chip(ui, "Fullscreen", false, pal).clicked();
            if is_synced {
                toggle_follow |= micro_chip(ui, "Follow", self.lyrics_follow, pal).clicked();
            }
            if !state.lines.is_empty() {
                let copied = now_s < self.lyrics_copied_until;
                copy |= micro_chip(ui, if copied { "Copied ✓" } else { "Copy" }, copied, pal).clicked();
                share |= micro_chip(ui, "Share", false, pal).clicked();
            }
        });
        if is_synced {
            ui.add_space(6.0);
            centred(ui, "timing", &mut |ui| {
                if micro_chip(ui, "−", false, pal).clicked() {
                    nudge = -0.5;
                }
                let label = if offset.abs() < 0.05 { "Timing".to_string() } else { format!("{offset:+.1}s") };
                ui.label(RichText::new(label).size(11.0).color(pal.text_secondary));
                if micro_chip(ui, "+", false, pal).clicked() {
                    nudge = 0.5;
                }
            });
        }
        if open_full {
            self.open_lyrics_fullscreen();
        }
        if toggle_follow {
            self.lyrics_follow = !self.lyrics_follow;
            if self.lyrics_follow {
                self.lyrics_follow_paused_until = 0.0;
                self.lyrics_last_scrolled = (String::new(), None);
            }
        }
        if nudge != 0.0 {
            let next = ((offset + nudge) * 10.0).round() / 10.0;
            self.lyrics_offsets.insert(ct.id.clone(), next);
            self.player.set_lyric_offset(&ct.id, next);
        }
        if copy {
            let txt = strip_lrc_timestamps(&state.lines);
            self.copy_text_android(ctx, &txt);
            self.lyrics_copied_until = now_s + 2.0;
            self.show_toast("Lyrics copied", now_s);
        }
        if share {
            let idx = active_idx.unwrap_or(0).min(state.lines.len().saturating_sub(1));
            let before = if idx > 0 { vec![state.lines[idx - 1].text.clone()] } else { Vec::new() };
            let after = state.lines.get(idx + 1).map(|l| vec![l.text.clone()]).unwrap_or_default();
            self.open_lyric_card_sheet(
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

        ui.add_space(6.0);
        if state.loading {
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.spinner();
                ui.add_space(10.0);
                ui.label(RichText::new("Fetching lyrics...").size(13.5).color(pal.text_secondary));
            });
            return;
        }
        if state.lines.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new("No lyrics found for this song")
                        .size(14.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(10.0);
                if pill_btn(ui, "Search / Paste Custom Lyrics", false, pal).clicked() {
                    self.open_lyrics_manager_sheet(ctx, ct, live_d);
                }
            });
            return;
        }

        let follow_paused = now_s < self.lyrics_follow_paused_until;
        if is_synced && self.lyrics_follow && follow_paused {
            ui.vertical_centered(|ui| {
                if pill_btn(ui, "Back to current line", true, pal).clicked() {
                    self.lyrics_follow_paused_until = 0.0;
                    self.lyrics_last_scrolled = (String::new(), None);
                }
            });
            ui.add_space(4.0);
        }

        let need_scroll = is_synced
            && self.lyrics_follow
            && !follow_paused
            && active_idx.is_some()
            && self.lyrics_last_scrolled != (ct.id.clone(), active_idx);

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt(("mobile_lyrics_scroll", &ct.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.add_space(8.0);
                    for (i, line) in state.lines.iter().enumerate() {
                        let is_active = active_idx == Some(i);
                        let is_past = active_idx.is_some_and(|a| i < a);
                        let base_sz = 19.0;
                        let sz = (base_sz * self.lyrics_panel_scale).clamp(12.0, 34.0);

                        let resp = if is_active && is_synced {
                            let job = Self::build_karaoke_job(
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
                                pal.text_primary
                            } else if is_past {
                                with_alpha(pal.text_primary, 128)
                            } else {
                                with_alpha(pal.text_secondary, 115)
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&line.text).strong().size(sz).color(col),
                                )
                                .wrap()
                                .sense(Sense::click()),
                            )
                        };

                        if is_active && need_scroll {
                            resp.scroll_to_me(Some(Align::Center));
                            self.lyrics_last_scrolled = (ct.id.clone(), active_idx);
                        }

                        let lp_id = Id::new(("mobile_lyric_lp", &ct.id, i));
                        let long_pressed = self.long_press.check(ctx, lp_id, &resp, now_s);
                        if long_pressed || resp.secondary_clicked() {
                            self.platform.haptic("heavy");
                            let before = if i > 0 {
                                vec![state.lines[i - 1].text.clone()]
                            } else {
                                Vec::new()
                            };
                            let after = state
                                .lines
                                .get(i + 1)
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
                        } else if resp.clicked() {
                            if let Some(t) = line.time_sec {
                                self.platform.haptic("tick");
                                self.player.seek_to((t + offset as f64).max(0.0));
                                self.lyrics_follow_paused_until = 0.0;
                                self.lyrics_last_scrolled = (String::new(), None);
                            }
                        }
                        ui.add_space(12.0);
                    }
                    ui.add_space(28.0);
                });
            });

        // Pause auto-follow for 6s when user manually touch-scrolls the lyrics list
        if is_synced && self.lyrics_follow && ui.rect_contains_pointer(scroll_out.inner_rect) {
            let scroll_dy = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll_dy.abs() > 2.0 {
                self.lyrics_follow_paused_until = now_s + 6.0;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Up Next Queue Tab (pos/total + drag-and-drop reorder + filter + save)
    // -----------------------------------------------------------------------

    fn draw_np_queue_section(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f32,
    ) {
        if snap.queue.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Queue is empty.")
                        .size(14.0)
                        .color(pal.text_secondary),
                );
            });
            return;
        }
        let rem_secs: u64 = snap
            .queue
            .iter()
            .skip(snap.queue_index)
            .map(|t| t.duration.max(0.0) as u64)
            .sum();
        let pos_1 = (snap.queue_index + 1).min(snap.queue.len());
        let q_hdr = if rem_secs > 0 {
            format!(
                "UP NEXT · {}/{} · {} left",
                pos_1,
                snap.queue.len(),
                format_duration_words(rem_secs)
            )
        } else {
            format!("UP NEXT · {}/{}", pos_1, snap.queue.len())
        };

        ui.horizontal(|ui| {
            ui.label(RichText::new(q_hdr).size(11.5).strong().color(pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, "mq_clr", Icon::Trash, 34.0, 16.0, pal.text_secondary, pal.card)
                    .clicked()
                {
                    self.player.clear_queue();
                }
                if icon_btn(ui, "mq_shuf", Icon::Shuffle, 34.0, 16.0, pal.text_secondary, pal.card)
                    .clicked()
                {
                    self.player.shuffle_queue();
                }
                if icon_btn(
                    ui,
                    "mq_save",
                    Icon::ListPlus,
                    34.0,
                    16.0,
                    if self.saving_queue_open {
                        pal.highlight
                    } else {
                        pal.text_secondary
                    },
                    pal.card,
                )
                .clicked()
                {
                    self.saving_queue_open = !self.saving_queue_open;
                    if self.saving_queue_open && self.saving_queue_name.is_empty() {
                        self.saving_queue_name = "Up Next Mix".into();
                    }
                }
                if icon_btn(
                    ui,
                    "mq_flt",
                    Icon::Search,
                    34.0,
                    16.0,
                    if self.queue_filter_open || !self.queue_filter.is_empty() {
                        pal.highlight
                    } else {
                        pal.text_secondary
                    },
                    pal.card,
                )
                .clicked()
                {
                    self.queue_filter_open = !self.queue_filter_open;
                    if !self.queue_filter_open {
                        self.queue_filter.clear();
                    }
                }
            });
        });

        if self.queue_filter_open || !self.queue_filter.is_empty() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.queue_filter).id(egui::Id::new(("mob_te", "ui_now_playing", 1)))
                        .hint_text("Filter queue...")
                        .desired_width((ui.available_width() - 40.0).max(120.0)),
                );
                if !self.queue_filter.is_empty()
                    && icon_btn(ui, "mq_flt_x", Icon::Close, 32.0, 14.0, pal.text_secondary, pal.card)
                        .clicked()
                {
                    self.queue_filter.clear();
                }
            });
        }
        if self.saving_queue_open {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.saving_queue_name).id(egui::Id::new(("mob_te", "ui_now_playing", 2)))
                        .hint_text("Playlist name...")
                        .desired_width((ui.available_width() - 78.0).max(120.0)),
                );
                if pill_btn(ui, "Save", true, pal).clicked() {
                    let name = self.saving_queue_name.clone();
                    self.player.save_queue_as_playlist(&name);
                    self.saving_queue_name.clear();
                    self.saving_queue_open = false;
                    self.show_toast("Saved queue as playlist", now_s as f64);
                }
            });
        }

        ui.add_space(6.0);
        let q_flt = self.queue_filter.trim().to_ascii_lowercase();
        let offline_only = self.player.offline_only();
        let all_visible = !offline_only
            || snap
                .queue
                .iter()
                .all(|t| self.player.is_song_available_offline(t));
        let allow_drag = q_flt.is_empty() && all_visible && snap.queue.len() > 1;
        if !allow_drag || self.queue_drag_idx.is_some_and(|i| i >= snap.queue.len()) {
            self.queue_drag_idx = None;
        }
        let pointer_pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
        let primary_down = ctx.input(|i| i.pointer.primary_down());
        let mut drop_slot: Option<(usize, f32, f32, f32)> = None;

        egui::ScrollArea::vertical()
            .id_salt("mobile_up_next_queue")
            .show(ui, |ui| {
                for (idx, q_track) in snap.queue.iter().enumerate() {
                    if offline_only && !self.player.is_song_available_offline(q_track) {
                        continue;
                    }
                    if !q_flt.is_empty()
                        && !q_track.title.to_ascii_lowercase().contains(&q_flt)
                        && !q_track.artist.to_ascii_lowercase().contains(&q_flt)
                    {
                        continue;
                    }
                    let is_cur = idx == snap.queue_index && ct.id == q_track.id;
                    let is_dragged = self.queue_drag_idx == Some(idx);

                    ui.push_id(("mq_row", idx, &q_track.id), |ui| {
                        let rw = ui.available_width().max(200.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 56.0), Sense::hover());
                        if !ui.is_rect_visible(r.expand(220.0)) {
                            return;
                        }
                        if is_dragged {
                            ui.painter().rect_filled(r, CornerRadius::same(10), with_alpha(pal.highlight, 36));
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(10),
                                Stroke::new(1.0_f32, pal.highlight),
                                egui::StrokeKind::Inside,
                            );
                        } else if is_cur {
                            ui.painter().rect_filled(r, CornerRadius::same(10), with_alpha(pal.highlight, 22));
                        }

                        // Left drag handle (`⋮⋮`, 28dp touch strip)
                        let left_pad = if allow_drag {
                            let grip_r = Rect::from_min_max(r.left_top(), Pos2::new(r.left() + 28.0, r.bottom()));
                            let grip_resp = ui.interact(
                                grip_r,
                                Id::new(("mq_grip", idx, &q_track.id)),
                                Sense::click_and_drag(),
                            );
                            paint_drag_grip(
                                ui.painter(),
                                grip_r.center(),
                                if is_dragged { pal.highlight } else { pal.text_secondary },
                            );
                            if grip_resp.drag_started() && self.queue_drag_idx.is_none() {
                                self.queue_drag_idx = Some(idx);
                                self.platform.haptic("tick");
                            }
                            28.0
                        } else {
                            4.0
                        };

                        let art_r = Rect::from_min_size(
                            Pos2::new(r.left() + left_pad, r.top() + 6.0),
                            Vec2::splat(44.0),
                        );
                        let q_tex = q_track
                            .cover_url
                            .as_deref()
                            .and_then(|u| self.cover_if_visible(ui, ctx, art_r, u))
                            .map(|(t, _)| t);
                        paint_rounded_cover(
                            ui.painter(),
                            art_r,
                            8.0,
                            q_tex.as_ref(),
                            pal.card,
                            pal.text_secondary,
                        );
                        if is_cur && snap.is_playing {
                            ui.painter()
                                .rect_filled(art_r, CornerRadius::same(8), Color32::from_black_alpha(140));
                            paint_eq_bars(ui.painter(), art_r.center(), pal.highlight, now_s);
                        }

                        // Right actions: Up / Down / Remove
                        let rm_c = Pos2::new(r.right() - 20.0, r.center().y);
                        let rm_resp = ui.interact(
                            Rect::from_center_size(rm_c, Vec2::splat(36.0)),
                            Id::new(("mq_rm", idx)),
                            Sense::click(),
                        );
                        icons::paint(ui.painter(), Icon::Close, rm_c, 16.0, pal.text_secondary);
                        if rm_resp.clicked() {
                            self.player.remove_from_queue(idx);
                        }

                        let click_rect = Rect::from_min_max(
                            Pos2::new(r.left() + left_pad, r.top()),
                            Pos2::new(r.right() - 42.0, r.bottom()),
                        );
                        let click_resp =
                            ui.interact(click_rect, Id::new(("mq_tap", idx, &q_track.id)), Sense::click());

                        let t_left = art_r.right() + 10.0;
                        let t_w = (click_rect.right() - t_left - 6.0).max(60.0);
                        let t_col = if is_cur { pal.highlight } else { pal.text_primary };
                        let tg = ui.painter().layout(
                            q_track.title.clone(),
                            egui::FontId::proportional(14.5),
                            t_col,
                            t_w,
                        );
                        let ag = ui.painter().layout(
                            q_track.artist.clone(),
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                            t_w,
                        );
                        let t_clip = Rect::from_min_size(Pos2::new(t_left, r.top() + 9.0), Vec2::new(t_w, 19.0));
                        let a_clip = Rect::from_min_size(Pos2::new(t_left, r.top() + 30.0), Vec2::new(t_w, 17.0));
                        ui.painter().with_clip_rect(t_clip).galley(t_clip.left_top(), tg, t_col);
                        ui.painter().with_clip_rect(a_clip).galley(a_clip.left_top(), ag, pal.text_secondary);

                        if self.queue_drag_idx.is_some() {
                            if let Some(pp) = pointer_pos {
                                if pp.y >= r.top() - 3.0 && pp.y <= r.bottom() + 3.0 {
                                    let after = pp.y > r.center().y;
                                    let raw_slot = if after { idx + 1 } else { idx };
                                    let line_y = if after { r.bottom() + 1.0 } else { r.top() - 1.0 };
                                    drop_slot = Some((raw_slot, line_y, r.left(), r.right()));
                                }
                            }
                        } else {
                            let lp_id = Id::new(("mq_lp", idx, &q_track.id));
                            if self.long_press.check(ctx, lp_id, &click_resp, now_s as f64)
                                || click_resp.secondary_clicked()
                            {
                                self.platform.haptic("heavy");
                                self.open_context_sheet(ContextTarget::QueueItem {
                                    idx,
                                    track: q_track.clone(),
                                });
                            } else if click_resp.clicked() {
                                self.player.play_queue(snap.queue.clone(), idx);
                            }
                        }
                    });
                    ui.add_space(2.0);
                }

                if let Some(from_idx) = self.queue_drag_idx {
                    if let Some((raw_slot, line_y, l, r)) = drop_slot {
                        if compute_reorder_target(from_idx, raw_slot, snap.queue.len()).is_some() {
                            paint_dnd_insertion_line(ui.painter(), l, r, line_y, pal.highlight);
                        }
                    }
                }
            });

        if let Some(from_idx) = self.queue_drag_idx {
            if let (Some(pp), Some(trk)) = (pointer_pos, snap.queue.get(from_idx)) {
                paint_dnd_floating_badge(ctx, pp, &trk.title, &trk.artist, pal);
            }
            if !primary_down {
                if let Some((raw_slot, _, _, _)) = drop_slot {
                    if let Some(to_idx) = compute_reorder_target(from_idx, raw_slot, snap.queue.len()) {
                        self.player.reorder_queue_item(from_idx, to_idx);
                        self.platform.haptic("click");
                    }
                }
                self.queue_drag_idx = None;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Related Tab
    // -----------------------------------------------------------------------

    fn draw_np_related_section(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f32,
    ) {
        let rel_tracks: Vec<Track> = self
            .more_like
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, _, list)| list.clone())
            .unwrap_or_default();

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("SIMILAR TO {}", ct.artist.to_ascii_uppercase()))
                    .size(11.5)
                    .strong()
                    .color(pal.text_secondary),
            );
            if ct.youtube_id.is_some() && pill_btn(ui, "Start Radio", false, pal).clicked() {
                self.player.start_radio(ct.clone());
                self.show_toast("Started song radio", now_s as f64);
            }
            if !rel_tracks.is_empty() && pill_btn(ui, "Play All", true, pal).clicked() {
                self.player.play_queue(rel_tracks.clone(), 0);
            }
        });
        ui.add_space(8.0);
        if rel_tracks.is_empty() {
            ui.centered_and_justified(|ui| {
                if ct.youtube_id.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new("Finding related songs...")
                                .size(13.5)
                                .color(pal.text_secondary),
                        );
                    });
                } else {
                    ui.label(
                        RichText::new("Related songs are available for streamed tracks.")
                            .size(13.5)
                            .color(pal.text_secondary),
                    );
                }
            });
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("mobile_np_related_scroll")
            .show(ui, |ui| {
                for (ri, rt) in rel_tracks.iter().enumerate() {
                    self.draw_mobile_track_row(ui, ctx, snap, pal, now_s, "np_rel", rt, &rel_tracks, ri, None);
                }
            });
    }

    // -----------------------------------------------------------------------
    // Track Info Tab (Codec/Bitrate/Source/Output Rate/Size/Share/Copy)
    // -----------------------------------------------------------------------

    fn draw_np_track_info(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        ct: &Track,
        now_s: f32,
    ) {
        let is_offline = snap.downloads.iter().any(|id| id == &ct.id);
        let plays = snap.play_counts.get(&ct.id).copied().unwrap_or(0);
        let stream_info = self.player.current_stream_info();
        let active_src = self.player.current_stream_source();
        let disk_path = self.player.track_disk_path(ct);
        let disk_sz = self
            .player
            .track_disk_size_bytes(ct)
            .or_else(|| stream_info.as_ref().and_then(|i| i.byte_len));
        let out_rate =
            crate::audio::AudioStreamInfo::sample_rate_label(self.player.output_sample_rate());
        let src = active_src.unwrap_or_else(|| {
            if ct.is_local.unwrap_or(false) {
                "Local Audio File".into()
            } else if is_offline {
                "Offline Cache".into()
            } else if ct.youtube_id.is_some() {
                "YouTube Music Stream".into()
            } else {
                "Remote Audio URL".into()
            }
        });
        let fmt_line = stream_info
            .as_ref()
            .map(|i| i.detail_line())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Decoding...".into());
        let cache_str = if is_offline {
            match disk_sz {
                Some(sz) => format!("Saved locally ({})", format_file_size(sz)),
                None => "Saved locally".into(),
            }
        } else if ct.is_local.unwrap_or(false) {
            match disk_sz {
                Some(sz) => format!("Local file ({})", format_file_size(sz)),
                None => "Local file".into(),
            }
        } else {
            match disk_sz {
                Some(sz) => format!("Streamed ({})", format_file_size(sz)),
                None => "Streamed".into(),
            }
        };

        egui::ScrollArea::vertical()
            .id_salt("mobile_np_info_scroll")
            .show(ui, |ui| {
                egui::Frame::NONE
                    .fill(with_alpha(pal.surface, 215))
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        let mut rows = vec![
                            ("Title", ct.title.clone()),
                            ("Artist", ct.artist.clone()),
                            ("Album", if ct.album.is_empty() { "—".into() } else { ct.album.clone() }),
                            ("Genre", ct.genre.clone().unwrap_or_else(|| "Unspecified".into())),
                            ("Duration", format_time(ct.duration)),
                            ("Audio Format", fmt_line),
                            ("Stream Source", src),
                        ];
                        if !out_rate.is_empty() {
                            rows.push(("Output Rate", out_rate));
                        }
                        rows.push(("Plays", plays.to_string()));
                        rows.push(("Availability", cache_str));
                        for (k, v) in rows {
                            ui.horizontal(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(k)
                                        .strong()
                                        .size(12.5)
                                        .color(pal.text_secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(v)
                                                .size(13.0)
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                            ui.add_space(4.0);
                        }
                        if let Some(ref p) = disk_path {
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Path: {p}"))
                                        .size(11.0)
                                        .color(pal.text_secondary),
                                )
                                .truncate(),
                            );
                        }
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            if pill_btn(ui, "Share Song", true, pal).clicked() {
                                let text = if let Some(ref yt) = ct.youtube_id {
                                    format!("{} — {}\nhttps://music.youtube.com/watch?v={yt}", ct.title, ct.artist)
                                } else {
                                    format!("{} — {}", ct.title, ct.artist)
                                };
                                self.platform.share_text(&ct.title, &text);
                            }
                            if let Some(ref yt) = ct.youtube_id {
                                if pill_btn(ui, "Copy Link", false, pal).clicked() {
                                    self.copy_text_android(
                                        ctx,
                                        &format!("https://music.youtube.com/watch?v={yt}"),
                                    );
                                    self.show_toast("Copied track link", now_s as f64);
                                }
                            }
                            if pill_btn(ui, "Copy ID", false, pal).clicked() {
                                self.copy_text_android(ctx, &ct.id);
                                self.show_toast("Copied track ID", now_s as f64);
                            }
                        });
                    });
            });
    }
}
