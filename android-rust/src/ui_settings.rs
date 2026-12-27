//! 1:1 Mobile `SettingsView` with main category list & drill-down sub-screens.
//!
//! Matches `MOBILE_UI_SPEC.md` §6.1 & §6.2:
//! - Main menu: Profile card, quick Offline Mode toggle, 8 grouped category rows (>= 60 dp height)
//! - Drill-down sub-pages with sticky Back header (`draw_android_header_bar`), rounded-16 surface cards,
//!   and touch-friendly >= 48 dp rows/switches/chips/sliders:
//!   1. Language (14 languages + on-demand Android font loading)
//!   2. Personalisation (12 built-in themes + Custom Colors #13, 9 animated backgrounds, 5 font styles,
//!      icon/list density, compact lists, profile avatar/name, album-art colors/accent, Liquid Glass,
//!      visualizer style, custom wallpaper/GIF + overlay transparency)
//!   3. Content (default sorting, icon size, play counts, explicit filter, engine status badges,
//!      YouTube Data API key, hidden artists restore, clear listening history)
//!   4. Music & Playback (auto-play next, normalize volume, crossfade, gapless, playback speed +
//!      fine slider, preserve vocal pitch, stereo balance + recenter, mono audio, visualizer,
//!      sleep timer, and tool cards for Alarm, Stats, Device Sync, Playback Health, Equalizer)
//!   5. Download (Offline Mode, audio quality, saved songs count, Android Music folder copy/restore,
//!      auto-download likes/Wi-Fi only/storage limit, Smart Downloads + Clear Smart Downloads,
//!      playlists to keep offline, clear cover cache & offline downloads)
//!   6. Backup & Restore (Device Sync FRFSYNC1, Export/Import JSON Backup, Reset Settings, Clear All Data)
//!   7. Misc (Music Alarm, Listening Stats, Playback Health, Home Screen Widget guide, Touch Gestures & Tips)
//!   8. App Info (Version 7.0 Pure-Rust Android, GPL v3, Source code link, Licenses, Welcome Guide, Health)

use crate::android_platform::SafeAreaInsets;
use crate::android_player::UiSnapshot;
use crate::covers::paint_rounded_cover;
use crate::i18n::{self, LANGUAGES};
use crate::icons::{self, Icon};
use crate::theme::{
    apply_font_style, bold_font, bold_text, hex_color, install_system_fonts_for_config, with_alpha,
    ThemePalette, THEMES,
};
use crate::ui_mobile::{MobileApp, SettingsSection};
use crate::ui_sheets::BackupPickTarget;
use crate::ui_widgets_mobile::{
    draw_android_header_bar, format_file_size, micro_chip, paint_single_line_ellipsis, pill_btn,
    setting_switch_row, settings_tool_card,
};
use egui::{self, Align, Color32, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

const CUSTOM_ACCENT_SWATCHES: [&str; 6] = [
    "#8b5cf6", "#38bdf8", "#fb7185", "#34d399", "#fbbf24", "#ffffff",
];

const CUSTOM_BG_SWATCHES: [&str; 5] = ["#000000", "#0a0a0a", "#0b1020", "#14091e", "#18080c"];

pub(crate) fn format_balance_label(bal: f32) -> String {
    if bal.abs() < 0.02 {
        "Center".to_string()
    } else if bal < 0.0 {
        format!("L {:.0}%", (-bal) * 100.0)
    } else {
        format!("R {:.0}%", bal * 100.0)
    }
}

pub(crate) fn format_limit_mb(mb: u64) -> String {
    if mb == 0 {
        "No limit".to_string()
    } else if mb < 1024 {
        format!("{mb} MB")
    } else {
        format!("{} GB", mb / 1024)
    }
}

pub(crate) fn settings_hide_explicit(snap: &UiSnapshot) -> bool {
    snap.settings
        .extra
        .get("hideExplicit")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn section_meta(sec: SettingsSection, cur_lang_name: &str) -> (Icon, &'static str, String) {
    match sec {
        SettingsSection::Language => (Icon::Languages, "Language", cur_lang_name.to_string()),
        SettingsSection::Personalisation => (
            Icon::Palette,
            "Personalisation",
            "Theme, colours, album art, background".into(),
        ),
        SettingsSection::Content => (Icon::Library, "Content", "Sorting and what you see".into()),
        SettingsSection::Playback => (
            Icon::Music,
            "Music & Playback",
            "Crossfade, equalizer, alarm, sync, stats".into(),
        ),
        SettingsSection::Downloads => (
            Icon::Download,
            "Download",
            "Quality, auto and smart downloads".into(),
        ),
        SettingsSection::Backup => (
            Icon::History,
            "Backup & Restore",
            "Keep your library safe".into(),
        ),
        SettingsSection::Misc => (
            Icon::Sliders,
            "Misc",
            "Alarm, stats, widget & touch tips".into(),
        ),
        SettingsSection::Info => (Icon::Info, "App Info", "Version and build".into()),
    }
}

fn section_heading(ui: &mut Ui, label: &str, pal: &ThemePalette) {
    ui.label(
        RichText::new(label)
            .size(12.0)
            .strong()
            .color(pal.text_secondary),
    );
    ui.add_space(6.0);
}

fn surface_card(ui: &mut Ui, pal: &ThemePalette, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(pal.surface)
        .stroke(Stroke::new(1.0_f32, with_alpha(pal.border, 150)))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

impl MobileApp {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_settings_view(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f64,
    ) {
        let lang = snap.settings.language.as_str();
        let cur_lang_name = LANGUAGES
            .iter()
            .find(|l| l.code == lang)
            .map(|l| l.native_name)
            .unwrap_or("English");

        if let Some(sec) = self.settings_section {
            let (_ico, label, hint) = section_meta(sec, cur_lang_name);
            let title = i18n::tr(lang, label);
            if draw_android_header_bar(ui, title, Some(&hint), insets.top, true, pal) {
                self.settings_section = None;
                self.platform.haptic("tick");
                return;
            }

            egui::ScrollArea::vertical()
                .id_salt(("mobile_settings_sub", label))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            surface_card(ui, pal, |ui| {
                                self.draw_settings_section_body(ui, ctx, snap, pal, sec, now_s);
                            });
                            ui.add_space(28.0);
                        });
                });
            return;
        }

        // Main mobile Settings category menu
        egui::ScrollArea::vertical()
            .id_salt("mobile_settings_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(insets.top.max(20.0) + 8.0);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(20, 0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold_text(i18n::tr(lang, "Settings"), 30.0, pal.text_primary));
                            if self.player.offline_only() {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if micro_chip(ui, i18n::tr(lang, "OFFLINE"), true, pal)
                                        .clicked()
                                    {
                                        self.player.set_offline_only(false);
                                        self.show_toast(
                                            "Offline Mode disabled — streaming restored.",
                                            now_s,
                                        );
                                    }
                                });
                            }
                        });
                        ui.add_space(16.0);

                        // Profile Card -> Personalisation
                        let pw = ui.available_width().max(240.0);
                        let (pr, presp) =
                            ui.allocate_exact_size(Vec2::new(pw, 80.0), Sense::click());
                        ui.painter().rect_filled(
                            pr,
                            CornerRadius::same(16),
                            if presp.hovered() { pal.card } else { pal.surface },
                        );
                        ui.painter().rect_stroke(
                            pr,
                            CornerRadius::same(16),
                            Stroke::new(
                                1.0_f32,
                                if presp.hovered() {
                                    pal.highlight
                                } else {
                                    with_alpha(pal.border, 140)
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        let av_c = Pos2::new(pr.left() + 44.0, pr.center().y);
                        let av_r = Rect::from_center_size(av_c, Vec2::splat(54.0));
                        let av_tex = snap
                            .settings
                            .profile_avatar
                            .as_deref()
                            .and_then(|u| self.cover_if_visible(ui, ctx, av_r, u))
                            .map(|(t, _)| t);
                        if let Some(tex) = av_tex {
                            paint_rounded_cover(
                                ui.painter(),
                                av_r,
                                27.0,
                                Some(&tex),
                                pal.card,
                                pal.text_secondary,
                            );
                        } else {
                            ui.painter().circle_filled(av_c, 27.0, pal.card);
                            ui.painter().circle_stroke(
                                av_c,
                                27.0,
                                Stroke::new(1.0_f32, pal.border),
                            );
                            let initial = snap
                                .settings
                                .profile_name
                                .chars()
                                .next()
                                .unwrap_or('M')
                                .to_ascii_uppercase()
                                .to_string();
                            ui.painter().text(
                                av_c,
                                egui::Align2::CENTER_CENTER,
                                initial,
                                bold_font(20.0),
                                pal.text_primary,
                            );
                        }
                        let text_x = pr.left() + 84.0;
                        let text_w = (pr.right() - text_x - 32.0).max(80.0);
                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(text_x, pr.center().y - 19.0),
                            text_w,
                            &snap.settings.profile_name,
                            bold_font(17.5),
                            pal.text_primary,
                        );
                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(text_x, pr.center().y + 4.0),
                            text_w,
                            "Profile, theme and colours",
                            egui::FontId::proportional(13.0),
                            pal.text_secondary,
                        );
                        icons::paint(
                            ui.painter(),
                            Icon::ChevronRight,
                            Pos2::new(pr.right() - 20.0, pr.center().y),
                            18.0,
                            pal.text_secondary,
                        );
                        if presp.clicked() {
                            self.settings_section = Some(SettingsSection::Personalisation);
                            self.platform.haptic("tick");
                        }

                        ui.add_space(16.0);

                        // 8-Section Grouped List Card (matches React 1:1 — all 8 rows fit cleanly above MiniPlayer!)
                        let all_sections = [
                            SettingsSection::Language,
                            SettingsSection::Personalisation,
                            SettingsSection::Content,
                            SettingsSection::Playback,
                            SettingsSection::Downloads,
                            SettingsSection::Backup,
                            SettingsSection::Misc,
                            SettingsSection::Info,
                        ];

                        egui::Frame::NONE
                            .fill(pal.surface)
                            .stroke(Stroke::new(1.0_f32, with_alpha(pal.border, 140)))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(egui::Margin::same(0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for (idx, sec) in all_sections.iter().enumerate() {
                                    let (ico, label, hint) = section_meta(*sec, cur_lang_name);
                                    let rw = ui.available_width().max(240.0);
                                    let (rr, rresp) = ui.allocate_exact_size(
                                        Vec2::new(rw, 62.0),
                                        Sense::click(),
                                    );
                                    if rresp.hovered() {
                                        ui.painter().rect_filled(
                                            rr,
                                            CornerRadius::same(if idx == 0 || idx + 1 == all_sections.len() { 14 } else { 0 }),
                                            with_alpha(pal.card, 180),
                                        );
                                    }
                                    if idx > 0 {
                                        ui.painter().line_segment(
                                            [
                                                Pos2::new(rr.left() + 16.0, rr.top()),
                                                Pos2::new(rr.right() - 16.0, rr.top()),
                                            ],
                                            Stroke::new(1.0_f32, with_alpha(pal.border, 115)),
                                        );
                                    }
                                    let icon_box = Rect::from_center_size(
                                        Pos2::new(rr.left() + 34.0, rr.center().y),
                                        Vec2::splat(38.0),
                                    );
                                    ui.painter().rect_filled(
                                        icon_box,
                                        CornerRadius::same(11),
                                        pal.card,
                                    );
                                    icons::paint(
                                        ui.painter(),
                                        ico,
                                        icon_box.center(),
                                        19.0,
                                        pal.highlight,
                                    );

                                    let tx = icon_box.right() + 14.0;
                                    let tw = (rr.right() - tx - 34.0).max(80.0);
                                    let lbl_tr = i18n::tr(lang, label);
                                    paint_single_line_ellipsis(
                                        ui.painter(),
                                        Pos2::new(tx, rr.center().y - 18.0),
                                        tw,
                                        lbl_tr,
                                        bold_font(15.5),
                                        pal.text_primary,
                                    );
                                    paint_single_line_ellipsis(
                                        ui.painter(),
                                        Pos2::new(tx, rr.center().y + 3.0),
                                        tw,
                                        &hint,
                                        egui::FontId::proportional(12.5),
                                        pal.text_secondary,
                                    );
                                    icons::paint(
                                        ui.painter(),
                                        Icon::ChevronRight,
                                        Pos2::new(rr.right() - 20.0, rr.center().y),
                                        17.0,
                                        pal.text_secondary,
                                    );
                                    if rresp.clicked() {
                                        self.settings_section = Some(*sec);
                                        self.platform.haptic("tick");
                                    }
                                }
                            });

                        ui.add_space(28.0);
                    });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_section_body(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        sec: SettingsSection,
        now_s: f64,
    ) {
        let lang = snap.settings.language.as_str();
        match sec {
            SettingsSection::Language => {
                section_heading(ui, "APP LANGUAGE", pal);
                for l in LANGUAGES {
                    let selected = snap.settings.language == l.code;
                    let rw = ui.available_width().max(220.0);
                    let row_h = if l.native_name != l.english_name { 56.0 } else { 50.0 };
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, row_h), Sense::click());
                    if resp.hovered() || selected {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(10),
                            with_alpha(pal.card, if selected { 165 } else { 110 }),
                        );
                    }
                    if l.native_name != l.english_name {
                        ui.painter().text(
                            Pos2::new(r.left() + 10.0, r.center().y - 9.0),
                            egui::Align2::LEFT_CENTER,
                            l.native_name,
                            egui::FontId::proportional(15.5),
                            pal.text_primary,
                        );
                        ui.painter().text(
                            Pos2::new(r.left() + 10.0, r.center().y + 11.0),
                            egui::Align2::LEFT_CENTER,
                            l.english_name,
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                        );
                    } else {
                        ui.painter().text(
                            Pos2::new(r.left() + 10.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            l.native_name,
                            egui::FontId::proportional(15.5),
                            pal.text_primary,
                        );
                    }
                    if selected {
                        icons::paint(
                            ui.painter(),
                            Icon::Check,
                            Pos2::new(r.right() - 18.0, r.center().y),
                            18.0,
                            pal.highlight,
                        );
                    }
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 6.0, r.bottom()),
                            Pos2::new(r.right() - 6.0, r.bottom()),
                        ],
                        Stroke::new(1.0_f32, with_alpha(pal.border, 95)),
                    );
                    if resp.clicked() {
                        let code = l.code.to_string();
                        let font_style = snap.settings.font_style.clone();
                        self.last_lang = code.clone();
                        install_system_fonts_for_config(
                            ctx,
                            &code,
                            &font_style,
                            self.loaded_script_fonts,
                        );
                        apply_font_style(ctx, &font_style);
                        self.player.update_settings_with(|s| s.language = code);
                        self.platform.haptic("tick");
                    }
                }
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Song titles, artists and lyrics stay in their own language.")
                        .size(12.5)
                        .color(pal.text_secondary),
                );
            }

            SettingsSection::Personalisation => {
                section_heading(ui, "THEME", pal);
                for th in THEMES {
                    let selected = snap.settings.theme == th.id && !snap.settings.use_custom_colors;
                    let rw = ui.available_width().max(220.0);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 50.0), Sense::click());
                    if resp.hovered() || selected {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(10),
                            with_alpha(pal.card, if selected { 165 } else { 110 }),
                        );
                    }
                    ui.painter()
                        .circle_filled(Pos2::new(r.left() + 18.0, r.center().y), 8.5, th.highlight);
                    ui.painter().text(
                        Pos2::new(r.left() + 40.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        th.label,
                        egui::FontId::proportional(15.5),
                        pal.text_primary,
                    );
                    if selected {
                        icons::paint(
                            ui.painter(),
                            Icon::Check,
                            Pos2::new(r.right() - 18.0, r.center().y),
                            18.0,
                            pal.highlight,
                        );
                    }
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 6.0, r.bottom()),
                            Pos2::new(r.right() - 6.0, r.bottom()),
                        ],
                        Stroke::new(1.0_f32, with_alpha(pal.border, 90)),
                    );
                    if resp.clicked() {
                        self.player.update_settings_with(|s| {
                            s.theme = th.id.to_string();
                            s.use_custom_colors = false;
                        });
                        self.platform.haptic("tick");
                    }
                }

                ui.add_space(16.0);
                section_heading(
                    ui,
                    &i18n::tr(lang, "Background Animation").to_uppercase(),
                    pal,
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("off", "Off"),
                        ("meteors", "Meteor Shower"),
                        ("particles", "Cosmic Dust"),
                        ("matrix", "Matrix Rain"),
                        ("rain", "Rain Drops"),
                        ("aurora", "Aurora Waves"),
                        ("gradient", "Gradient Flow"),
                        ("orbs", "Floating Orbs"),
                        ("stars", "Starfield"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.background_animation == id, pal).clicked()
                        {
                            self.player
                                .update_settings_with(|s| s.background_animation = id.into());
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(16.0);
                section_heading(ui, "FONT STYLE", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("sans", "Sans"),
                        ("mono", "Mono"),
                        ("serif", "Serif"),
                        ("rounded", "Rounded"),
                        ("display", "Display"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.font_style == id, pal).clicked() {
                            let lang_code = snap.settings.language.clone();
                            self.last_font_style = id.to_string();
                            install_system_fonts_for_config(
                                ctx,
                                &lang_code,
                                id,
                                self.loaded_script_fonts,
                            );
                            apply_font_style(ctx, id);
                            self.player
                                .update_settings_with(|s| s.font_style = id.into());
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(16.0);
                section_heading(ui, "ICON & LIST SIZE", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("compact", "Compact (Small Icons)"),
                        ("standard", "Standard"),
                        ("large", "Large"),
                    ] {
                        let cur = if snap.settings.compact_view {
                            "compact"
                        } else {
                            snap.settings.icon_size.as_str()
                        };
                        if pill_btn(ui, lbl, cur == id, pal).clicked() {
                            self.player.update_settings_with(|s| {
                                s.icon_size = id.into();
                                s.compact_view = id == "compact";
                            });
                            self.platform.haptic("tick");
                        }
                    }
                });
                ui.add_space(6.0);
                let mut compact_on =
                    snap.settings.compact_view || snap.settings.icon_size == "compact";
                if setting_switch_row(
                    ui,
                    "mob_sw_compact",
                    "Compact track lists",
                    "Higher density layout",
                    &mut compact_on,
                    pal,
                ) {
                    self.player.update_settings_with(|s| {
                        s.compact_view = compact_on;
                        s.icon_size = if compact_on {
                            "compact".into()
                        } else {
                            "standard".into()
                        };
                    });
                    self.platform.haptic("tick");
                }

                ui.add_space(16.0);
                section_heading(ui, "PROFILE", pal);
                let mut pname = snap.settings.profile_name.clone();
                ui.horizontal(|ui| {
                    let av_tex = snap
                        .settings
                        .profile_avatar
                        .as_deref()
                        .and_then(|u| self.covers.get(ctx, u))
                        .map(|(t, _)| t);
                    let (av_r, av_resp) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::click());
                    if let Some(tex) = av_tex {
                        paint_rounded_cover(
                            ui.painter(),
                            av_r,
                            32.0,
                            Some(&tex),
                            pal.card,
                            pal.text_secondary,
                        );
                    } else {
                        ui.painter().circle_filled(av_r.center(), 32.0, pal.card);
                        ui.painter().circle_stroke(
                            av_r.center(),
                            32.0,
                            Stroke::new(1.0_f32, pal.border),
                        );
                        let initial = snap
                            .settings
                            .profile_name
                            .chars()
                            .next()
                            .unwrap_or('M')
                            .to_ascii_uppercase()
                            .to_string();
                        ui.painter().text(
                            av_r.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            egui::FontId::proportional(22.0),
                            pal.text_primary,
                        );
                    }
                    // Subtle camera/image corner badge
                    let badge_c = Pos2::new(av_r.right() - 9.0, av_r.bottom() - 9.0);
                    ui.painter().circle_filled(badge_c, 11.0, pal.highlight);
                    icons::paint(ui.painter(), Icon::ImagePlus, badge_c, 12.0, pal.text_inverse);
                    if av_resp.clicked() {
                        self.platform.pick_image("profile_avatar", "");
                        self.platform.haptic("tick");
                    }

                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        let ew = ui.available_width().max(120.0);
                        if ui
                            .add_sized(
                                Vec2::new(ew, 40.0),
                                egui::TextEdit::singleline(&mut pname).id(egui::Id::new(("mob_te", "ui_settings", 3))).hint_text("Your name"),
                            )
                            .changed()
                        {
                            self.player.update_settings_with(|s| s.profile_name = pname);
                        }
                        if snap.settings.profile_avatar.is_some() {
                            ui.add_space(6.0);
                            if pill_btn(ui, "Remove Avatar", false, pal).clicked() {
                                if let Some(ref old) = snap.settings.profile_avatar {
                                    self.covers.evict(old);
                                }
                                self.player
                                    .update_settings_with(|s| s.profile_avatar = None);
                                self.show_toast("Profile avatar reset.", now_s);
                            }
                        }
                    });
                });

                ui.add_space(16.0);
                section_heading(ui, "ALBUM ART & LIQUID GLASS", pal);
                let mut art_colors = snap.settings.album_art_colors.unwrap_or(true);
                if setting_switch_row(
                    ui,
                    "mob_sw_art_colors",
                    "Colors from album art",
                    "Now Playing & MiniPlayer take the cover's colors",
                    &mut art_colors,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.album_art_colors = Some(art_colors));
                    self.platform.haptic("tick");
                }
                let mut art_accent = snap.settings.album_art_accent.unwrap_or(false);
                if setting_switch_row(
                    ui,
                    "mob_sw_art_accent",
                    "Album art as accent",
                    "Buttons and highlights follow the playing song",
                    &mut art_accent,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.album_art_accent = Some(art_accent));
                    self.platform.haptic("tick");
                }
                let mut glass = snap.settings.liquid_glass.unwrap_or(false);
                if setting_switch_row(
                    ui,
                    "mob_sw_liquid_glass",
                    "Liquid Glass",
                    "See-through frosted glass over the song's cover",
                    &mut glass,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.liquid_glass = Some(glass));
                    self.platform.haptic("tick");
                }

                ui.add_space(12.0);
                section_heading(ui, "VISUALIZER STYLE", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("off", "Off"),
                        ("ring", "Ring around the cover"),
                        ("bars", "Glowing bars"),
                        ("wave", "Smooth wave"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.visualizer_mode == id, pal).clicked() {
                            self.player
                                .update_settings_with(|s| s.visualizer_mode = id.into());
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(16.0);
                section_heading(ui, "CUSTOM COLORS", pal);
                let mut custom_cols = snap.settings.use_custom_colors;
                if setting_switch_row(
                    ui,
                    "mob_sw_custom_cols",
                    "Use custom colors",
                    "Pick your own accent & background colors",
                    &mut custom_cols,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.use_custom_colors = custom_cols);
                    self.platform.haptic("tick");
                }
                if custom_cols {
                    let mut acc = snap.settings.custom_accent.clone();
                    let mut bg = snap.settings.custom_background.clone();
                    ui.add_space(6.0);
                    ui.label(RichText::new("Accent color").size(13.0).color(pal.text_secondary));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_sized(Vec2::new(104.0, 36.0), egui::TextEdit::singleline(&mut acc).id(egui::Id::new(("mob_te", "ui_settings", 4))))
                            .changed()
                        {
                            self.player.update_settings_with(|s| s.custom_accent = acc);
                        }
                        for &hex in &CUSTOM_ACCENT_SWATCHES {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                            let col = hex_color(hex);
                            ui.painter().circle_filled(r.center(), 13.0, col);
                            if snap.settings.custom_accent.eq_ignore_ascii_case(hex) {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    15.5,
                                    Stroke::new(2.0_f32, pal.text_primary),
                                );
                            }
                            if resp.clicked() {
                                self.player
                                    .update_settings_with(|s| s.custom_accent = hex.into());
                                self.platform.haptic("tick");
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Background color")
                            .size(13.0)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_sized(Vec2::new(104.0, 36.0), egui::TextEdit::singleline(&mut bg).id(egui::Id::new(("mob_te", "ui_settings", 5))))
                            .changed()
                        {
                            self.player
                                .update_settings_with(|s| s.custom_background = bg);
                        }
                        for &hex in &CUSTOM_BG_SWATCHES {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                            let col = hex_color(hex);
                            ui.painter().circle_filled(r.center(), 13.0, col);
                            ui.painter().circle_stroke(
                                r.center(),
                                13.0,
                                Stroke::new(1.0_f32, pal.border),
                            );
                            if snap.settings.custom_background.eq_ignore_ascii_case(hex) {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    15.5,
                                    Stroke::new(2.0_f32, pal.highlight),
                                );
                            }
                            if resp.clicked() {
                                self.player
                                    .update_settings_with(|s| s.custom_background = hex.into());
                                self.platform.haptic("tick");
                            }
                        }
                    });
                }

                ui.add_space(16.0);
                section_heading(ui, "BACKGROUND & TRANSPARENCY", pal);
                ui.label(
                    RichText::new(if snap.settings.background_image.is_some() {
                        "Custom wallpaper / GIF active"
                    } else {
                        "Supports static PNG/JPG/WebP and animated .gif wallpapers"
                    })
                    .size(12.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if pill_btn(ui, "Upload Wallpaper / GIF", true, pal).clicked() {
                        self.platform.pick_image("wallpaper", "");
                        self.platform.haptic("tick");
                    }
                    if snap.settings.background_image.is_some()
                        && pill_btn(ui, "Remove", false, pal).clicked()
                    {
                        if let Some(ref old) = snap.settings.background_image {
                            self.covers.evict(old);
                        }
                        self.player
                            .update_settings_with(|s| s.background_image = None);
                        self.show_toast("Background removed.", now_s);
                    }
                });
                ui.add_space(10.0);
                let mut op = snap.settings.overlay_transparency.clamp(0.0, 0.90);
                ui.label(
                    RichText::new(format!(
                        "Overlay transparency • {:.0}%",
                        op * 100.0
                    ))
                    .size(14.0)
                    .color(pal.text_primary),
                );
                ui.add_space(4.0);
                if ui
                    .add_sized(
                        Vec2::new(ui.available_width(), 30.0),
                        egui::Slider::new(&mut op, 0.0..=0.90)
                            .step_by(0.05)
                            .show_value(false),
                    )
                    .changed()
                {
                    self.player
                        .update_settings_with(|s| s.overlay_transparency = op);
                }
            }

            SettingsSection::Content => {
                section_heading(ui, "DEFAULT LIBRARY SORTING", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("title", "Title"),
                        ("artist", "Artist"),
                        ("addedAt", "Date Added"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.sort_by == id, pal).clicked() {
                            self.player.update_settings_with(|s| s.sort_by = id.into());
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(16.0);
                section_heading(ui, "LIBRARY ICON & LIST SIZE", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("compact", "Small Icons (40px)"),
                        ("standard", "Standard Icons (56px)"),
                        ("large", "Large Icons (64px)"),
                    ] {
                        let cur = if snap.settings.compact_view {
                            "compact"
                        } else {
                            snap.settings.icon_size.as_str()
                        };
                        if pill_btn(ui, lbl, cur == id, pal).clicked() {
                            self.player.update_settings_with(|s| {
                                s.icon_size = id.into();
                                s.compact_view = id == "compact";
                            });
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(12.0);
                let mut spc = snap.settings.show_play_counts;
                if setting_switch_row(
                    ui,
                    "mob_sw_play_counts",
                    "Show play counts",
                    "Display play badges next to tracks in your library",
                    &mut spc,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.show_play_counts = spc);
                    self.platform.haptic("tick");
                }

                let mut hide_explicit = settings_hide_explicit(snap);
                if setting_switch_row(
                    ui,
                    "mob_sw_hide_explicit",
                    "Filter explicit content",
                    "Prefer clean/non-explicit search matches when available",
                    &mut hide_explicit,
                    pal,
                ) {
                    self.player.update_settings_with(|s| {
                        s.extra.insert(
                            "hideExplicit".to_string(),
                            serde_json::Value::Bool(hide_explicit),
                        );
                    });
                    self.platform.haptic("tick");
                }

                ui.add_space(12.0);
                section_heading(ui, "STREAMING ENGINES", pal);
                for (title, sub) in [
                    ("YouTube Music engine", "Search, streams & downloads"),
                    ("Invidious mirrors", "Backup stream sources"),
                ] {
                    let rw = ui.available_width().max(220.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 54.0), Sense::hover());
                    ui.painter().text(
                        Pos2::new(r.left() + 4.0, r.center().y - 9.0),
                        egui::Align2::LEFT_CENTER,
                        title,
                        egui::FontId::proportional(15.0),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(r.left() + 4.0, r.center().y + 10.0),
                        egui::Align2::LEFT_CENTER,
                        sub,
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                    let badge = Rect::from_min_max(
                        Pos2::new(r.right() - 94.0, r.center().y - 12.0),
                        Pos2::new(r.right() - 4.0, r.center().y + 12.0),
                    );
                    ui.painter()
                        .rect_filled(badge, CornerRadius::same(8), pal.highlight);
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        "CONNECTED",
                        egui::FontId::proportional(10.5),
                        pal.text_inverse,
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 4.0, r.bottom()),
                            Pos2::new(r.right() - 4.0, r.bottom()),
                        ],
                        Stroke::new(1.0_f32, with_alpha(pal.border, 90)),
                    );
                }

                ui.add_space(14.0);
                section_heading(ui, "YOUTUBE DATA API KEY", pal);
                ui.label(
                    RichText::new(
                        "Optional: verifies alternate uploads are embeddable. Stored only on this device.",
                    )
                    .size(12.0)
                    .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                if ui
                    .add_sized(
                        Vec2::new(ui.available_width(), 42.0),
                        egui::TextEdit::singleline(&mut self.yt_api_key_buf).id(egui::Id::new(("mob_te", "ui_settings", 6)))
                            .password(true)
                            .hint_text("Paste an API key (optional)"),
                    )
                    .changed()
                {
                    self.player.set_youtube_data_api_key(&self.yt_api_key_buf);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Restrict the key to YouTube Data API v3. This never bypasses age restrictions.",
                    )
                    .size(11.0)
                    .color(pal.text_secondary),
                );

                if !snap.hidden_artists.is_empty() {
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Hidden artists")
                                    .size(15.0)
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} removed from your Artists tab",
                                    snap.hidden_artists.len()
                                ))
                                .size(12.5)
                                .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if pill_btn(ui, "Restore", true, pal).clicked() {
                                self.player.restore_hidden_artists();
                                self.platform.haptic("click");
                                self.show_toast("Restored hidden artists.", now_s);
                            }
                        });
                    });
                }

                ui.add_space(16.0);
                if settings_tool_card(
                    ui,
                    "mob_set_clear_hist",
                    Icon::History,
                    "Clear listening history",
                    "Remove recent play timeline entries (keeps library & playlists)",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.player.clear_play_history();
                    self.platform.haptic("click");
                    self.show_toast("Listening history cleared.", now_s);
                }
            }

            SettingsSection::Playback => {
                let mut auto_next = snap.settings.auto_play_next;
                if setting_switch_row(
                    ui,
                    "mob_sw_auto_next",
                    "Auto-play next",
                    "Continue to the next song automatically",
                    &mut auto_next,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.auto_play_next = auto_next);
                    self.platform.haptic("tick");
                }

                let mut norm = snap.settings.normalize_volume.unwrap_or(false);
                if setting_switch_row(
                    ui,
                    "mob_sw_norm",
                    "Normalize volume",
                    "Keep loudness consistent between songs",
                    &mut norm,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.normalize_volume = Some(norm));
                    self.platform.haptic("tick");
                }

                ui.add_space(10.0);
                let mut cf = snap.settings.crossfade_seconds.unwrap_or(0.0);
                ui.label(
                    RichText::new(format!(
                        "{} • {}",
                        i18n::tr(lang, "Crossfade"),
                        if cf >= 1.0 {
                            format!("{cf:.0} s")
                        } else {
                            "Off".into()
                        }
                    ))
                    .size(15.0)
                    .color(pal.text_primary),
                );
                ui.label(
                    RichText::new("Blend each song seamlessly into the next")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                if ui
                    .add_sized(
                        Vec2::new(ui.available_width(), 30.0),
                        egui::Slider::new(&mut cf, 0.0..=12.0)
                            .step_by(1.0)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    self.player
                        .update_settings_with(|s| s.crossfade_seconds = Some(cf));
                }

                let mut gapless = self.player.gapless_playback();
                if setting_switch_row(
                    ui,
                    "mob_sw_gapless",
                    i18n::tr(lang, "Gapless Playback"),
                    "Zero silence between consecutive tracks when Crossfade is Off",
                    &mut gapless,
                    pal,
                ) {
                    self.player.set_gapless_playback(gapless);
                    self.platform.haptic("tick");
                }

                ui.add_space(14.0);
                let mut cur_speed = snap.settings.playback_speed;
                section_heading(
                    ui,
                    &format!(
                        "{} • {cur_speed:.2}×",
                        i18n::tr(lang, "Playback Speed").to_uppercase()
                    ),
                    pal,
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(sp, lbl) in &[
                        (0.5_f32, "0.5×"),
                        (0.75, "0.75×"),
                        (1.0, "1.0×"),
                        (1.25, "1.25×"),
                        (1.5, "1.5×"),
                        (2.0, "2.0×"),
                    ] {
                        if pill_btn(ui, lbl, (cur_speed - sp).abs() < 0.02, pal).clicked() {
                            self.player
                                .update_settings_with(|s| s.playback_speed = sp);
                            self.platform.haptic("tick");
                        }
                    }
                });
                ui.add_space(6.0);
                if ui
                    .add_sized(
                        Vec2::new(ui.available_width(), 30.0),
                        egui::Slider::new(&mut cur_speed, 0.5..=2.0)
                            .step_by(0.05)
                            .suffix("×"),
                    )
                    .changed()
                {
                    let snapped = (cur_speed * 20.0).round() / 20.0;
                    self.player
                        .update_settings_with(|s| s.playback_speed = snapped);
                }

                let mut keep_pitch = self.player.preserve_pitch();
                if setting_switch_row(
                    ui,
                    "mob_sw_preserve_pitch",
                    i18n::tr(lang, "Preserve Vocal Pitch"),
                    "Keep natural voice pitch at any playback speed",
                    &mut keep_pitch,
                    pal,
                ) {
                    self.player.set_preserve_pitch(keep_pitch);
                    self.platform.haptic("tick");
                }

                ui.add_space(12.0);
                let mut bal = self.player.stereo_balance();
                let bal_lbl = format_balance_label(bal);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::tr(lang, "Stereo Balance").to_uppercase())
                            .size(12.0)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if bal.abs() >= 0.02 && pill_btn(ui, "Center", false, pal).clicked() {
                            self.player.set_stereo_balance(0.0);
                            self.platform.haptic("tick");
                        }
                        ui.label(
                            RichText::new(&bal_lbl)
                                .monospace()
                                .size(12.5)
                                .strong()
                                .color(pal.highlight),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("L").strong().size(13.0).color(pal.text_secondary));
                    let sw = (ui.available_width() - 32.0).max(120.0);
                    let resp = ui.add_sized(
                        Vec2::new(sw, 30.0),
                        egui::Slider::new(&mut bal, -1.0..=1.0)
                            .step_by(0.05)
                            .show_value(false),
                    );
                    ui.label(RichText::new("R").strong().size(13.0).color(pal.text_secondary));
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
                    "mob_sw_mono",
                    i18n::tr(lang, "Mono Audio"),
                    "Downmix left and right channels equally to both ears",
                    &mut mono,
                    pal,
                ) {
                    self.player.set_mono_audio(mono);
                    self.platform.haptic("tick");
                }

                ui.add_space(12.0);
                section_heading(ui, "AUDIO VISUALIZER", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &(id, lbl) in &[
                        ("off", "Off"),
                        ("ring", "Ring"),
                        ("bars", "Bars"),
                        ("wave", "Wave"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.visualizer_mode == id, pal).clicked() {
                            self.player
                                .update_settings_with(|s| s.visualizer_mode = id.into());
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(14.0);
                section_heading(ui, "SLEEP TIMER", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for (mins, lbl) in [
                        (0, "Off"),
                        (15, "15 min"),
                        (30, "30 min"),
                        (60, "60 min"),
                        (-1, "End of song"),
                    ] {
                        if pill_btn(ui, lbl, snap.settings.sleep_timer_minutes == mins, pal)
                            .clicked()
                        {
                            self.player.set_sleep_timer(mins);
                            self.platform.haptic("tick");
                        }
                    }
                });
                if let Some(ref sl) = snap.sleep_label {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Active: {sl}"))
                            .size(12.5)
                            .color(pal.highlight),
                    );
                }

                ui.add_space(16.0);
                let al_cfg = self.player.alarm_config();
                let al_sub = al_cfg
                    .describe_next()
                    .map(|s| format!("Next alarm: {s}"))
                    .unwrap_or_else(|| "Wake up to your music".into());
                if settings_tool_card(
                    ui,
                    "mob_set_alarm_pb",
                    Icon::AlarmClock,
                    "Alarm",
                    &al_sub,
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_alarm_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_set_stats_pb",
                    Icon::BarChart,
                    "Listening stats",
                    "Minutes, top artists and streaks",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_stats_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_set_sync_pb",
                    Icon::Smartphone,
                    "Sync with another device",
                    "Move playlists, likes and history by code or file",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_sync_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_set_health_pb",
                    Icon::Activity,
                    "Playback health",
                    "Live Android RAM, AAudio rate & stream diagnostics",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_health_sheet();
                }
                ui.add_space(8.0);
                let eq_sub = if snap.settings.equalizer.enabled {
                    format!(
                        "Enabled • {}",
                        snap.settings.equalizer.preset.to_ascii_uppercase()
                    )
                } else {
                    "Bypassed".into()
                };
                if settings_tool_card(
                    ui,
                    "mob_set_eq_pb",
                    Icon::Sliders,
                    "Equalizer & Sound FX",
                    &eq_sub,
                    Some("Tune"),
                    pal,
                )
                .clicked()
                {
                    self.open_equalizer();
                }
            }

            SettingsSection::Downloads => {
                let mut offline_dl = self.player.offline_only();
                if setting_switch_row(
                    ui,
                    "mob_sw_offline_dl",
                    i18n::tr(lang, "Offline Mode"),
                    "Show only downloaded & local songs; pause network streaming",
                    &mut offline_dl,
                    pal,
                ) {
                    self.player.set_offline_only(offline_dl);
                    self.platform.haptic("click");
                    self.show_toast(
                        if offline_dl {
                            "Offline Mode enabled."
                        } else {
                            "Offline Mode disabled."
                        },
                        now_s,
                    );
                }

                ui.add_space(14.0);
                section_heading(ui, "AUDIO QUALITY", pal);
                for &(id, title, sub) in &[
                    ("high", "Original", "Best available source"),
                    ("medium", "Balanced", "Standard audio bitrate"),
                    ("low", "Data saver", "~50 kbps • ~1 MB/song"),
                ] {
                    let selected = snap.settings.download_quality == id;
                    let rw = ui.available_width().max(220.0);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 56.0), Sense::click());
                    if resp.hovered() || selected {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(10),
                            with_alpha(pal.card, if selected { 160 } else { 100 }),
                        );
                    }
                    ui.painter().text(
                        Pos2::new(r.left() + 10.0, r.center().y - 9.0),
                        egui::Align2::LEFT_CENTER,
                        title,
                        egui::FontId::proportional(15.5),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(r.left() + 10.0, r.center().y + 11.0),
                        egui::Align2::LEFT_CENTER,
                        sub,
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                    if selected {
                        icons::paint(
                            ui.painter(),
                            Icon::Check,
                            Pos2::new(r.right() - 18.0, r.center().y),
                            18.0,
                            pal.highlight,
                        );
                    }
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 6.0, r.bottom()),
                            Pos2::new(r.right() - 6.0, r.bottom()),
                        ],
                        Stroke::new(1.0_f32, with_alpha(pal.border, 95)),
                    );
                    if resp.clicked() {
                        self.player
                            .update_settings_with(|s| s.download_quality = id.into());
                        self.platform.haptic("tick");
                    }
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new("Saved songs")
                        .size(15.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "{} songs on this device • {}",
                        snap.downloads.len(),
                        format_file_size(snap.offline_bytes)
                    ))
                    .size(12.5)
                    .color(pal.text_secondary),
                );

                ui.add_space(10.0);
                let mut keep_copy = snap.settings.keep_music_copy;
                if setting_switch_row(
                    ui,
                    "mob_sw_keep_music_copy",
                    "Keep a copy in the Music folder",
                    "Downloads stay accessible in Android Music storage",
                    &mut keep_copy,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.keep_music_copy = keep_copy);
                    self.platform.haptic("tick");
                }
                ui.add_space(6.0);
                if settings_tool_card(
                    ui,
                    "mob_scan_device_music",
                    Icon::FolderPlus,
                    "Scan / Restore Device Music",
                    "Import local audio files from Android Music storage",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.platform.request_storage_permission();
                    self.platform.scan_device_audio();
                    self.show_toast("Scanning device audio files...", now_s);
                }

                ui.add_space(16.0);
                section_heading(ui, "AUTO-DOWNLOAD", pal);
                let mut auto_likes = snap.settings.auto_download_likes;
                if setting_switch_row(
                    ui,
                    "mob_sw_autodl_likes",
                    "Auto-download liked songs",
                    "Download songs automatically when you like them",
                    &mut auto_likes,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.auto_download_likes = auto_likes);
                    self.platform.haptic("tick");
                }
                let mut wifi_only = snap.settings.auto_download_wifi_only;
                if setting_switch_row(
                    ui,
                    "mob_sw_autodl_wifi",
                    "Wi-Fi only",
                    "Don't use mobile data for automatic downloads",
                    &mut wifi_only,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.auto_download_wifi_only = wifi_only);
                    self.platform.haptic("tick");
                }

                ui.add_space(10.0);
                section_heading(ui, "STORAGE LIMIT", pal);
                ui.label(
                    RichText::new(format!(
                        "Using {}; auto-downloads pause at the limit",
                        format_file_size(snap.offline_bytes)
                    ))
                    .size(12.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for &mb_lim in &[1024_u64, 2048, 5120, 10240, 0] {
                        let lbl = format_limit_mb(mb_lim);
                        if pill_btn(ui, &lbl, snap.settings.auto_download_limit_mb == mb_lim, pal)
                            .clicked()
                        {
                            self.player
                                .update_settings_with(|s| s.auto_download_limit_mb = mb_lim);
                            self.platform.haptic("tick");
                        }
                    }
                });

                ui.add_space(16.0);
                section_heading(
                    ui,
                    &i18n::tr(lang, "Smart Downloads").to_uppercase(),
                    pal,
                );
                let mut smart_on = snap.settings.smart_downloads;
                if setting_switch_row(
                    ui,
                    "mob_sw_smart_dl",
                    i18n::tr(lang, "Smart Downloads"),
                    "Keep liked and most-played songs offline automatically",
                    &mut smart_on,
                    pal,
                ) {
                    self.player
                        .update_settings_with(|s| s.smart_downloads = smart_on);
                    if smart_on {
                        self.player.run_smart_downloads();
                    }
                    self.platform.haptic("tick");
                }
                if smart_on {
                    let mut smart_liked = snap.settings.smart_keep_liked;
                    if setting_switch_row(
                        ui,
                        "mob_sw_smart_liked",
                        "Prioritize liked songs",
                        "Keep favorites first in the smart queue",
                        &mut smart_liked,
                        pal,
                    ) {
                        self.player
                            .update_settings_with(|s| s.smart_keep_liked = smart_liked);
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("MOST PLAYED TO KEEP OFFLINE")
                            .size(11.5)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        for &(top_n, lbl) in &[
                            (0_u32, "Off"),
                            (25, "Top 25"),
                            (50, "Top 50"),
                            (100, "Top 100"),
                            (200, "Top 200"),
                        ] {
                            if pill_btn(ui, lbl, snap.settings.smart_top_played == top_n, pal)
                                .clicked()
                            {
                                self.player
                                    .update_settings_with(|s| s.smart_top_played = top_n);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("SMART STORAGE LIMIT")
                            .size(11.5)
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        for &smb in &[500_u64, 1024, 2048, 5120] {
                            let lbl = format_limit_mb(smb);
                            if pill_btn(ui, &lbl, snap.settings.smart_limit_mb == smb, pal)
                                .clicked()
                            {
                                self.player
                                    .update_settings_with(|s| s.smart_limit_mb = smb);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Songs you download manually are never removed. Follows Wi-Fi only rule above.",
                        )
                        .size(12.0)
                        .color(pal.text_secondary),
                    );
                    ui.add_space(8.0);
                    if pill_btn(ui, "Run Smart Download Sync Now", true, pal).clicked() {
                        self.player.run_smart_downloads();
                        self.platform.haptic("click");
                        self.show_toast("Started Smart Downloads sync.", now_s);
                    }
                }
                let smart_cnt = self.player.smart_download_count();
                if smart_cnt > 0 {
                    ui.add_space(8.0);
                    let clr_lbl = format!(
                        "{} ({smart_cnt})",
                        i18n::tr(lang, "Clear Smart Downloads")
                    );
                    if pill_btn(ui, &clr_lbl, false, pal).clicked() {
                        let removed = self.player.clear_smart_downloads();
                        self.platform.haptic("click");
                        self.show_toast(
                            format!("Cleared {removed} smart-downloaded track(s)."),
                            now_s,
                        );
                    }
                }

                if !snap.playlists.is_empty() {
                    ui.add_space(16.0);
                    section_heading(ui, "PLAYLISTS TO KEEP OFFLINE", pal);
                    for (pi, pl) in snap.playlists.iter().enumerate() {
                        let mut chosen = snap
                            .settings
                            .auto_download_playlists
                            .iter()
                            .any(|x| x == &pl.id);
                        if setting_switch_row(
                            ui,
                            ("mob_auto_pl", pi, &pl.id),
                            &pl.name,
                            &format!("{} songs", pl.track_ids.len()),
                            &mut chosen,
                            pal,
                        ) {
                            let pid = pl.id.clone();
                            self.player.update_settings_with(|s| {
                                if chosen {
                                    if !s.auto_download_playlists.contains(&pid) {
                                        s.auto_download_playlists.push(pid);
                                    }
                                } else {
                                    s.auto_download_playlists.retain(|x| x != &pid);
                                }
                            });
                            if chosen {
                                self.player.run_smart_downloads();
                            }
                            self.platform.haptic("tick");
                        }
                    }
                }

                ui.add_space(16.0);
                section_heading(ui, "CACHE & STORAGE", pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    if pill_btn(ui, "Clear Cover Art Cache", false, pal).clicked() {
                        self.covers.clear_cache();
                        self.platform.haptic("click");
                        self.show_toast("Cleared cover art cache.", now_s);
                    }
                    if !snap.downloads.is_empty()
                        && pill_btn(ui, "Clear All Offline Downloads", false, pal).clicked()
                    {
                        self.player.clear_downloads();
                        self.platform.haptic("heavy");
                        self.show_toast("Cleared all offline downloads.", now_s);
                    }
                });
            }

            SettingsSection::Backup => {
                ui.label(
                    RichText::new("Permanent Library Protection")
                        .size(16.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "{} songs • {} downloads • Auto-saved locally",
                        snap.tracks.len(),
                        snap.downloads.len()
                    ))
                    .size(12.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(14.0);

                if settings_tool_card(
                    ui,
                    "mob_bk_sync",
                    Icon::Smartphone,
                    "Device Sync (FRFSYNC1)",
                    "Share or merge playlists, likes & stats across devices",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_sync_sheet();
                }
                ui.add_space(8.0);

                if settings_tool_card(
                    ui,
                    "mob_bk_export",
                    Icon::Download,
                    "Export Library Backup",
                    "Save all playlists, songs & settings to a JSON file",
                    None,
                    pal,
                )
                .clicked()
                {
                    match self.player.export_backup_json() {
                        Ok(json) => {
                            self.platform
                                .save_backup_json("frf-music-backup.json", &json);
                            self.sheets.backup_status =
                                Some("Choose where to save your JSON backup...".into());
                            self.platform.haptic("click");
                        }
                        Err(e) => {
                            self.sheets.backup_status = Some(format!("Export failed: {e}"));
                        }
                    }
                }
                ui.add_space(8.0);

                if settings_tool_card(
                    ui,
                    "mob_bk_import",
                    Icon::Upload,
                    "Import / Restore Backup",
                    "Restore all your songs & playlists from a JSON backup",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.sheets.backup_pick_target = BackupPickTarget::LibraryBackup;
                    self.platform.pick_backup_json();
                    self.platform.haptic("tick");
                }

                if let Some(ref msg) = self.sheets.backup_status {
                    ui.add_space(10.0);
                    ui.label(RichText::new(msg).size(13.0).color(pal.highlight));
                }

                ui.add_space(16.0);
                if pill_btn(ui, "Reset Settings to Defaults", false, pal).clicked() {
                    self.player.reset_settings_to_defaults();
                    self.platform.haptic("click");
                    self.show_toast("Settings reset to defaults (library preserved).", now_s);
                }

                ui.add_space(14.0);
                let rw = ui.available_width().max(220.0);
                let (clr_r, clr_resp) = ui.allocate_exact_size(Vec2::new(rw, 50.0), Sense::click());
                ui.painter().rect_filled(
                    clr_r,
                    CornerRadius::same(14),
                    if clr_resp.hovered() {
                        Color32::from_rgba_unmultiplied(180, 45, 70, 56)
                    } else {
                        pal.card
                    },
                );
                ui.painter().rect_stroke(
                    clr_r,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, Color32::from_rgb(200, 55, 80)),
                    egui::StrokeKind::Inside,
                );
                icons::paint(
                    ui.painter(),
                    Icon::Trash,
                    Pos2::new(clr_r.center().x - 66.0, clr_r.center().y),
                    17.0,
                    Color32::from_rgb(251, 113, 133),
                );
                ui.painter().text(
                    Pos2::new(clr_r.center().x + 8.0, clr_r.center().y),
                    egui::Align2::CENTER_CENTER,
                    "Clear all data",
                    egui::FontId::proportional(15.0),
                    Color32::from_rgb(251, 113, 133),
                );
                if clr_resp.clicked() {
                    self.open_clear_all_confirm();
                }

                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Your library is automatically preserved locally across app updates.",
                    )
                    .size(12.0)
                    .color(pal.text_secondary),
                );
            }

            SettingsSection::Misc => {
                let al_cfg = self.player.alarm_config();
                let al_sub = al_cfg
                    .describe_next()
                    .map(|s| format!("Next alarm: {s}"))
                    .unwrap_or_else(|| "Wake up to your favorite music".into());
                if settings_tool_card(
                    ui,
                    "mob_misc_alarm",
                    Icon::AlarmClock,
                    "Music Alarm",
                    &al_sub,
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_alarm_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_misc_stats",
                    Icon::BarChart,
                    "Listening Stats",
                    "Time listened, 14-day chart, streaks & top artists",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_stats_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_misc_health",
                    Icon::Activity,
                    "Playback Health",
                    "Live RAM, audio output rate & source diagnostics",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_health_sheet();
                }

                ui.add_space(16.0);
                section_heading(ui, "HOME SCREEN WIDGET", pal);
                egui::Frame::NONE
                    .fill(pal.card)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("4×1 FRF Music Player Widget")
                                .strong()
                                .size(14.5)
                                .color(pal.text_primary),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Long-press an empty space on your Android home screen → tap Widgets → find FRF Music → drag the 4×1 player widget onto your home screen for instant Play/Pause, Next, Previous & album artwork controls.",
                            )
                            .size(12.5)
                            .color(pal.text_secondary),
                        );
                    });

                ui.add_space(16.0);
                section_heading(ui, "TOUCH GESTURES & TIPS", pal);
                for (gesture, desc) in [
                    ("MiniPlayer swipe L / R", "Skip to next or previous track"),
                    ("MiniPlayer swipe up", "Expand full-screen Now Playing"),
                    ("MiniPlayer swipe down", "Stop playback & dismiss mini bar"),
                    ("Now Playing drag down", "Minimize smoothly to MiniPlayer"),
                    ("Now Playing swipe L / R", "Switch Artwork / Lyrics / Queue / Related / Info"),
                    ("Double-tap cover art", "Quick-like current song with heart burst"),
                    ("Tap lyric line", "Jump playback straight to that lyric"),
                    ("Long-press lyric line", "Create & share a 4:5 PNG Lyric Card"),
                    ("Pinch fullscreen lyrics", "Resize karaoke lyrics text size"),
                    ("Drag ⋮⋮ handle", "Reorder tracks in Queue & custom playlists"),
                    ("Long-press track/playlist", "Open quick-action bottom sheet"),
                ] {
                    let rw = ui.available_width().max(220.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 52.0), Sense::hover());
                    ui.painter().text(
                        Pos2::new(r.left() + 4.0, r.center().y - 9.0),
                        egui::Align2::LEFT_CENTER,
                        gesture,
                        egui::FontId::proportional(14.0),
                        pal.highlight,
                    );
                    ui.painter().text(
                        Pos2::new(r.left() + 4.0, r.center().y + 10.0),
                        egui::Align2::LEFT_CENTER,
                        desc,
                        egui::FontId::proportional(12.5),
                        pal.text_secondary,
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(r.left() + 4.0, r.bottom()),
                            Pos2::new(r.right() - 4.0, r.bottom()),
                        ],
                        Stroke::new(1.0_f32, with_alpha(pal.border, 85)),
                    );
                }
            }

            SettingsSection::Info => {
                ui.label(
                    RichText::new("FRF Music")
                        .size(20.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    RichText::new("Version 7.0 • Pure-Rust Native Android Edition")
                        .size(13.5)
                        .color(pal.highlight),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Pure-Rust audio engine (AAudio + Symphonia + WSOLA pitch-preserving DSP + 5-band parametric EQ) with zero WebView overhead. Streams resolve via YouTube Music and public Invidious instances, and downloaded songs play completely offline in the background.",
                    )
                    .size(13.0)
                    .color(pal.text_secondary),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Copyright © 2026 zaxs. FRF Music is free software under the GNU GPL v3.",
                    )
                    .size(12.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                if pill_btn(ui, "Source code (GitHub)", false, pal).clicked() {
                    self.platform
                        .open_url("https://github.com/zaxslikesu456-ship-it/FRF-Music");
                    self.platform.haptic("tick");
                }

                ui.add_space(16.0);
                if settings_tool_card(
                    ui,
                    "mob_info_licenses",
                    Icon::Scale,
                    "Open-source licenses",
                    "Credits for the crates and libraries in this app",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_licenses_sheet();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_info_welcome",
                    Icon::Info,
                    "Welcome guide",
                    "Quick setup for language, theme & features",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_welcome_screen();
                }
                ui.add_space(8.0);
                if settings_tool_card(
                    ui,
                    "mob_info_health",
                    Icon::Activity,
                    "Playback health",
                    "Live Android RAM, audio output & stream diagnostics",
                    None,
                    pal,
                )
                .clicked()
                {
                    self.open_health_sheet();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_and_limit_labels_format_cleanly() {
        assert_eq!(format_balance_label(0.0), "Center");
        assert_eq!(format_balance_label(0.01), "Center");
        assert_eq!(format_balance_label(-0.5), "L 50%");
        assert_eq!(format_balance_label(0.75), "R 75%");

        assert_eq!(format_limit_mb(0), "No limit");
        assert_eq!(format_limit_mb(500), "500 MB");
        assert_eq!(format_limit_mb(2048), "2 GB");
    }

    #[test]
    fn all_eight_sections_have_non_empty_metadata() {
        let all = [
            SettingsSection::Language,
            SettingsSection::Personalisation,
            SettingsSection::Content,
            SettingsSection::Playback,
            SettingsSection::Downloads,
            SettingsSection::Backup,
            SettingsSection::Misc,
            SettingsSection::Info,
        ];
        for sec in all {
            let (_ico, label, hint) = section_meta(sec, "English");
            assert!(!label.is_empty());
            assert!(!hint.is_empty());
        }
    }
}
