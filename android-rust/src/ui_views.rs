//! 1:1 Mobile Core Views for FRF Music Android (Pure-Rust):
//! - `HomeView` (pull-to-refresh, profile header + greeting + resume pill, swipeable 2x4 Quick Picks,
//!   Jump Back In, Followed Artists, Made for you Daily/Discover/Rediscover 2x2 collage mixes,
//!   More like <artist>, Your favorites, Your offline mixes, Recently/Most Played, Dynamic Home Feed)
//! - `SearchView` (48dp rounded-full pill + IME + debounced autocomplete, Recently Opened,
//!   Recent Searches, Trending chips, 7 mode chips, Top Result, In Your Library, 2-col Albums,
//!   Community Playlists with Add/Adding/Added/Retry + pagination)
//! - `LibraryView` (Overview summary strip, 6 scrollable tabs: Songs/Playlists/Albums/Artists/History/Discover,
//!   4 built-in cards, pinned 2x2 collage playlists, Play History Timeline grouped Today/Yesterday/Earlier)
//! - `PlaylistDetailView` / `LikedMusicView` / `DownloadsView` / `Album` / `Recent` / `Mix` / `Remote`
//!   (`PlaylistHero` & Cover Hero, 5-button playback bar, CollSort, Offline Readiness badge, Multi-Select
//!   Batch Bar, drag-and-drop reorder, Active/Failed Downloads & Smart Downloads, Add & Suggested Songs)
//! - `ArtistDetailView` (sticky collapsing header, parallax hero, About/Wikipedia, Liked, Popular,
//!   16:9 Videos, Albums 2-col toggle, Singles & EPs, More Songs pagination)
//! - `draw_mobile_track_row` (density-scaled touch rows with Local/Smart pills, offline size, EQ, long-press)

use crate::ui_widgets_mobile::SidewaysRow;
use crate::android_platform::SafeAreaInsets;
use crate::android_player::{
    local_utc_offset_secs, PlayHistoryEntry, RecentCollectionEntry, UiSnapshot,
};
use crate::covers::{paint_rounded_cover, paint_vertical_gradient, CoverArt};
use crate::i18n;
use crate::icons::{self, Icon};
use crate::models::Track;
use crate::playlist_share::{encode_share_code, share_message};
use crate::theme::{blend, bold_font, bold_text, with_alpha, ThemePalette};
use crate::ui_mobile::{
    CollSort, CollectionKind, ContextTarget, LibrarySort, LibraryTab, MobileApp, NavTab, SearchMode,
};
use crate::ui_widgets_mobile::{
    accent_circle_btn, collection_list_row, compute_reorder_target,
    draw_pull_to_refresh, format_duration_words, format_file_size, format_history_timestamp,
    format_time, icon_btn, icon_circle_btn, micro_chip, paint_collage_2x2,
    paint_dnd_floating_badge, paint_dnd_insertion_line, paint_drag_grip, paint_eq_bars,
    paint_single_line_ellipsis, paint_small_pill, pill_btn,
};
use crate::yt_native::ArtistRelease;
use egui::{
    Align, Color32, CornerRadius, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const TRENDING_QUERIES: &[&str] = &[
    "Drake",
    "Travis Scott",
    "Future",
    "King Von",
    "Lil Baby",
    "Kendrick Lamar",
    "Metro Boomin",
    "Hip Hop Hits",
];

pub const DISCOVER_GENRES: &[(&str, &str)] = &[
    ("Top Hits", "top hits music"),
    ("New Music", "new music releases"),
    ("Hip Hop", "hip hop hits"),
    ("Pop", "pop music hits"),
    ("Lo-Fi", "lofi chill beats"),
    ("R&B", "r&b soul hits"),
];

// ---------------------------------------------------------------------------
// Pure mobile layout / sort / filter / formatting helpers (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityScale {
    pub avatar_sz: f32,
    pub avatar_font: f32,
    pub qp_cover: f32,
    pub qp_radius: f32,
    pub qp_title_sp: f32,
    pub qp_artist_sp: f32,
    pub shelf_w: f32,
    pub shelf_cover_h: f32,
    pub shelf_radius: f32,
    pub shelf_hdr_sp: f32,
    pub qp_hdr_sp: f32,
    pub row_h: f32,
    pub row_art: f32,
}

impl DensityScale {
    /// Exact density metrics from `MOBILE_UI_SPEC.md` §3.1.
    pub fn from_settings(icon_size: &str, compact_view: bool) -> Self {
        if compact_view || icon_size.eq_ignore_ascii_case("compact") {
            Self {
                avatar_sz: 36.0,
                avatar_font: 14.0,
                qp_cover: 48.0,
                qp_radius: 8.0,
                qp_title_sp: 12.0,
                qp_artist_sp: 11.0,
                shelf_w: 128.0,
                shelf_cover_h: 144.0,
                shelf_radius: 8.0,
                shelf_hdr_sp: 18.0,
                qp_hdr_sp: 20.0,
                row_h: 48.0,
                row_art: 40.0,
            }
        } else if icon_size.eq_ignore_ascii_case("large") {
            Self {
                avatar_sz: 56.0,
                avatar_font: 20.0,
                qp_cover: 80.0,
                qp_radius: 16.0,
                qp_title_sp: 17.0,
                qp_artist_sp: 15.0,
                shelf_w: 208.0,
                shelf_cover_h: 224.0,
                shelf_radius: 16.0,
                shelf_hdr_sp: 28.0,
                qp_hdr_sp: 34.0,
                row_h: 72.0,
                row_art: 64.0,
            }
        } else {
            Self {
                avatar_sz: 44.0,
                avatar_font: 18.0,
                qp_cover: 64.0,
                qp_radius: 12.0,
                qp_title_sp: 15.0,
                qp_artist_sp: 13.0,
                shelf_w: 160.0,
                shelf_cover_h: 176.0,
                shelf_radius: 12.0,
                shelf_hdr_sp: 23.0,
                qp_hdr_sp: 28.0,
                row_h: 60.0,
                row_art: 52.0,
            }
        }
    }
}

pub fn greeting_for_hour(hour: u8) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Late night listening",
    }
}

pub fn filter_tracks_by_query(tracks: &[Track], query: &str) -> Vec<Track> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return tracks.to_vec();
    }
    tracks
        .iter()
        .filter(|t| {
            t.title.to_ascii_lowercase().contains(&q)
                || t.artist.to_ascii_lowercase().contains(&q)
                || t.album.to_ascii_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

pub fn sort_library_tracks(
    tracks: &mut [Track],
    sort: LibrarySort,
    play_counts: &HashMap<String, u32>,
) {
    match sort {
        LibrarySort::Default => {
            tracks.sort_by(|a, b| b.added_at.cmp(&a.added_at));
        }
        LibrarySort::TitleAZ => {
            tracks.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
        }
        LibrarySort::ArtistAZ => {
            tracks.sort_by(|a, b| {
                a.artist
                    .to_ascii_lowercase()
                    .cmp(&b.artist.to_ascii_lowercase())
                    .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
            });
        }
        LibrarySort::DurationDesc => {
            tracks.sort_by(|a, b| b.duration.total_cmp(&a.duration));
        }
        LibrarySort::MostPlayed => {
            tracks.sort_by(|a, b| {
                let pa = play_counts.get(&a.id).copied().unwrap_or(0);
                let pb = play_counts.get(&b.id).copied().unwrap_or(0);
                pb.cmp(&pa)
                    .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
            });
        }
    }
}

pub fn format_library_overview(
    songs: usize,
    playlists: usize,
    liked: usize,
    offline_cnt: usize,
    offline_bytes: u64,
    local_cnt: usize,
    total_dur_secs: u64,
) -> String {
    let mut parts = Vec::with_capacity(6);
    parts.push(format!(
        "{songs} {}",
        if songs == 1 { "song" } else { "songs" }
    ));
    if playlists > 0 {
        parts.push(format!(
            "{playlists} {}",
            if playlists == 1 { "playlist" } else { "playlists" }
        ));
    }
    if liked > 0 {
        parts.push(format!("{liked} liked"));
    }
    if offline_cnt > 0 {
        if offline_bytes > 0 {
            parts.push(format!(
                "{offline_cnt} offline ({})",
                format_file_size(offline_bytes)
            ));
        } else {
            parts.push(format!("{offline_cnt} offline"));
        }
    }
    if local_cnt > 0 {
        parts.push(format!("{local_cnt} local"));
    }
    if total_dur_secs > 0 {
        parts.push(format_duration_words(total_dur_secs));
    }
    parts.join(" · ")
}

/// Returns `(badge_text, is_all_offline)` for Collection Offline Readiness (§3.5).
pub fn format_collection_offline_badge(
    ready: usize,
    total: usize,
    bytes: u64,
) -> Option<(String, bool)> {
    if total == 0 || ready == 0 {
        return None;
    }
    let size_part = if bytes > 0 {
        format!(" ({})", format_file_size(bytes))
    } else {
        String::new()
    };
    if ready >= total {
        Some((format!("All offline ✓{size_part}"), true))
    } else {
        Some((format!("{ready}/{total} offline{size_part}"), false))
    }
}

pub fn format_playlist_csv(tracks: &[Track]) -> String {
    fn esc(s: &str) -> String {
        if s.contains(',') || s.contains('"') || s.contains('\n') {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    }
    let mut out = String::from("Title,Artist,Album,Duration,YouTubeId\n");
    for t in tracks {
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            esc(&t.title),
            esc(&t.artist),
            esc(&t.album),
            format_time(t.duration),
            t.youtube_id.as_deref().unwrap_or("")
        ));
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn paint_dashed_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke_col: Color32,
) {
    let seg = 8.0_f32;
    let gap = 6.0_f32;
    let stroke = Stroke::new(1.5_f32, stroke_col);
    // Top & bottom
    let mut x = rect.left() + radius;
    while x < rect.right() - radius {
        let x2 = (x + seg).min(rect.right() - radius);
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x2, rect.top())], stroke);
        painter.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x2, rect.bottom())],
            stroke,
        );
        x += seg + gap;
    }
    // Left & right
    let mut y = rect.top() + radius;
    while y < rect.bottom() - radius {
        let y2 = (y + seg).min(rect.bottom() - radius);
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.left(), y2)], stroke);
        painter.line_segment(
            [Pos2::new(rect.right(), y), Pos2::new(rect.right(), y2)],
            stroke,
        );
        y += seg + gap;
    }
}

/// Centered beamed eighth-note vector silhouette for `PlaylistHero` (`PlaylistHero.tsx` & spec §3.5).
fn paint_hero_eighth_note(painter: &egui::Painter, center: Pos2, size: f32) {
    let s = size;
    let shadow = Color32::from_black_alpha(95);
    let fg = Color32::from_white_alpha(242);

    for (offset, col) in [(Vec2::new(0.0, 5.0), shadow), (Vec2::ZERO, fg)] {
        let c = center + offset;
        // Left & right noteheads (tilted ellipses approximated cleanly with circles)
        let left_head = Pos2::new(c.x - s * 0.24, c.y + s * 0.26);
        let right_head = Pos2::new(c.x + s * 0.20, c.y + s * 0.18);
        let r = s * 0.125;
        for head in [left_head, right_head] {
            let (sin, cos) = (-0.35_f32).sin_cos();
            let oval: Vec<Pos2> = (0..28)
                .map(|i| {
                    let a = i as f32 / 28.0 * std::f32::consts::TAU;
                    let (x, y) = (a.cos() * r * 1.22, a.sin() * r * 0.92);
                    head + Vec2::new(x * cos - y * sin, x * sin + y * cos)
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(oval, col, Stroke::NONE));
        }
        // Stems
        let stem_w = (s * 0.068).max(4.0);
        let left_top = Pos2::new(left_head.x + r * 1.15 - stem_w * 0.5, c.y - s * 0.24);
        let right_top = Pos2::new(right_head.x + r * 1.15 - stem_w * 0.5, c.y - s * 0.34);
        painter.line_segment(
            [Pos2::new(left_head.x + r * 1.15 - stem_w * 0.5, left_head.y), left_top],
            Stroke::new(stem_w, col),
        );
        painter.line_segment(
            [Pos2::new(right_head.x + r * 1.15 - stem_w * 0.5, right_head.y), right_top],
            Stroke::new(stem_w, col),
        );
        // Thick angled top beam
        let beam_h = (s * 0.135).max(8.0);
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(left_top.x - stem_w * 0.5, left_top.y),
                Pos2::new(right_top.x + stem_w * 0.5, right_top.y),
                Pos2::new(right_top.x + stem_w * 0.5, right_top.y + beam_h),
                Pos2::new(left_top.x - stem_w * 0.5, left_top.y + beam_h),
            ],
            col,
            Stroke::NONE,
        ));
    }
}

fn collect_library_songs(snap: &UiSnapshot, offline_only: bool, player: &crate::android_player::AndroidPlayer) -> Vec<Track> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Track> = Vec::new();
    for t in snap.tracks.iter().chain(snap.track_store.values()) {
        if seen.insert(t.id.clone()) {
            if !offline_only || player.is_song_available_offline(t) {
                out.push(t.clone());
            }
        }
    }
    out
}

impl MobileApp {
    // -----------------------------------------------------------------------
    // 1. HOME VIEW (`HomeView.tsx` + `MOBILE_UI_SPEC.md` §3.2)
    // -----------------------------------------------------------------------

    pub(crate) fn draw_home(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f32,
    ) {
        let lang = snap.settings.language.as_str();
        let offline_only = self.player.offline_only();
        let dens = DensityScale::from_settings(
            snap.settings.icon_size.as_str(),
            snap.settings.compact_view,
        );
        let refreshing = *self.home_refreshing.lock().unwrap();
        let view_rect = ui.max_rect();

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt("mobile_home_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(insets.top + 8.0);
                draw_pull_to_refresh(ui, self.home_pull_dp, refreshing, pal);

                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 0))
                    .show(ui, |ui| {
                        // 1) Profile Header + Greeting + Resume Pill + OFFLINE badge
                        self.draw_home_header(ui, ctx, snap, pal, lang, offline_only, dens, now_s);
                        ui.add_space(16.0);

                        // 2) Quick Picks (2x4 swipeable pages)
                        let raw_picks = self.home_picks.lock().unwrap().clone();
                        let quick_picks: Vec<Track> = if offline_only {
                            let mut off: Vec<Track> = snap
                                .downloads
                                .iter()
                                .filter_map(|id| snap.track_store.get(id).cloned())
                                .filter(|t| self.player.is_song_available_offline(t))
                                .collect();
                            for t in &snap.tracks {
                                if t.is_local.unwrap_or(false)
                                    && !off.iter().any(|x| x.id == t.id)
                                {
                                    off.push(t.clone());
                                }
                            }
                            off
                        } else if !raw_picks.is_empty() {
                            raw_picks
                        } else if !snap.recently_played.is_empty() {
                            snap.recently_played.clone()
                        } else {
                            snap.tracks.clone()
                        };

                        self.draw_home_quick_picks(
                            ui,
                            ctx,
                            snap,
                            pal,
                            lang,
                            offline_only,
                            dens,
                            &quick_picks,
                            now_s,
                        );

                        // 3) Jump Back In (recent_collections)
                        let rec_colls = self.player.recent_collections();
                        if !rec_colls.is_empty() {
                            ui.add_space(24.0);
                            self.draw_home_jump_back_in(ui, ctx, snap, pal, lang, &rec_colls);
                        }

                        // 4) Followed Artists
                        if !snap.followed_artists.is_empty() {
                            ui.add_space(24.0);
                            ui.label(bold_text(
                                i18n::tr(lang, "Followed Artists"),
                                dens.shelf_hdr_sp,
                                pal.text_primary,
                            ));
                            ui.add_space(10.0);
                            egui::ScrollArea::horizontal()
                                .id_salt("home_followed_artists")
                                .show_row(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for (i, fa) in snap.followed_artists.iter().enumerate() {
                                            self.draw_artist_circle_card(
                                                ui,
                                                ctx,
                                                pal,
                                                ("home_fa", i, &fa.name),
                                                &fa.name,
                                                fa.photo.as_deref(),
                                                96.0,
                                            );
                                            ui.add_space(12.0);
                                        }
                                    });
                                });
                        }

                        // 5) Made for you (Daily Mixes 1-3 + Discover Mix + Rediscover Mix)
                        self.draw_home_made_for_you(
                            ui,
                            ctx,
                            snap,
                            pal,
                            lang,
                            offline_only,
                            dens,
                            &quick_picks,
                            now_s,
                        );

                        // 6) More like <artist>
                        if !offline_only {
                            let ml = self.more_like.lock().unwrap().clone();
                            if let Some((_, m_artist, m_tracks)) = ml {
                                if !m_tracks.is_empty() {
                                    ui.add_space(24.0);
                                    self.draw_home_track_shelf(
                                        ui,
                                        ctx,
                                        snap,
                                        pal,
                                        dens,
                                        "home_more_like",
                                        None,
                                        &format!("More like {m_artist}"),
                                        None,
                                        &m_tracks,
                                        now_s,
                                    );
                                }
                            }
                        }

                        // 7) Your favorites
                        let mut fav_tracks: Vec<Track> = snap
                            .favorites
                            .iter()
                            .filter_map(|id| snap.track_store.get(id).cloned())
                            .collect();
                        if offline_only {
                            fav_tracks.retain(|t| self.player.is_song_available_offline(t));
                        }
                        if !fav_tracks.is_empty() {
                            ui.add_space(24.0);
                            let open_fav = self.draw_home_track_shelf(
                                ui,
                                ctx,
                                snap,
                                pal,
                                dens,
                                "home_favorites",
                                None,
                                i18n::tr(lang, "Your favorites"),
                                Some("View all"),
                                &fav_tracks[..fav_tracks.len().min(14)],
                                now_s,
                            );
                            if open_fav {
                                self.open_collection(CollectionKind::Favorites);
                            }
                        }

                        // 8) Your offline mixes (when >= 4 offline tracks)
                        let offline_pool: Vec<Track> = collect_library_songs(snap, true, &self.player);
                        if offline_pool.len() >= 4 {
                            ui.add_space(24.0);
                            self.draw_home_offline_mixes(
                                ui,
                                ctx,
                                pal,
                                lang,
                                dens,
                                &offline_pool,
                                now_s,
                            );
                        }

                        // 9) Recently Played
                        let mut rec_tracks = snap.recently_played.clone();
                        if offline_only {
                            rec_tracks.retain(|t| self.player.is_song_available_offline(t));
                        }
                        if !rec_tracks.is_empty() {
                            ui.add_space(24.0);
                            let open_rec = self.draw_home_track_shelf(
                                ui,
                                ctx,
                                snap,
                                pal,
                                dens,
                                "home_recently_played",
                                None,
                                i18n::tr(lang, "Recently Played"),
                                Some("View all"),
                                &rec_tracks[..rec_tracks.len().min(14)],
                                now_s,
                            );
                            if open_rec {
                                self.open_collection(CollectionKind::Recent);
                            }
                        }

                        // 10) Most Played
                        let mut most_played: Vec<(u32, Track)> = snap
                            .play_counts
                            .iter()
                            .filter(|(_, &c)| c > 0)
                            .filter_map(|(id, &c)| snap.track_store.get(id).map(|t| (c, t.clone())))
                            .filter(|(_, t)| !offline_only || self.player.is_song_available_offline(t))
                            .collect();
                        most_played.sort_by(|a, b| b.0.cmp(&a.0));
                        let most_tracks: Vec<Track> =
                            most_played.into_iter().take(12).map(|(_, t)| t).collect();
                        if !most_tracks.is_empty() {
                            ui.add_space(24.0);
                            self.draw_home_track_shelf(
                                ui,
                                ctx,
                                snap,
                                pal,
                                dens,
                                "home_most_played",
                                None,
                                i18n::tr(lang, "Most Played"),
                                None,
                                &most_tracks,
                                now_s,
                            );
                        }

                        // 11) Dynamic Home Feed Shelves + Infinite Scroll / Load More
                        if !offline_only {
                            let feed_rows = self.home_feed.lock().unwrap().clone();
                            for row in &feed_rows {
                                if row.tracks.is_empty() {
                                    continue;
                                }
                                ui.add_space(24.0);
                                let sub_opt = if row.subtitle.trim().is_empty() {
                                    None
                                } else {
                                    Some(row.subtitle.as_str())
                                };
                                self.draw_home_track_shelf(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    dens,
                                    &format!("home_feed_{}", row.key),
                                    sub_opt,
                                    &row.title,
                                    None,
                                    &row.tracks,
                                    now_s,
                                );
                            }

                            ui.add_space(20.0);
                            let loading_more = *self.home_feed_loading_more.lock().unwrap();
                            let exhausted = *self.home_feed_exhausted.lock().unwrap();
                            ui.vertical_centered(|ui| {
                                if loading_more {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Discovering more music...")
                                                .size(13.0)
                                                .color(pal.text_secondary),
                                        );
                                    });
                                } else if !exhausted {
                                    if pill_btn(ui, "Load more recommendations", false, pal)
                                        .clicked()
                                    {
                                        self.load_more_home_feed(ctx);
                                    }
                                }
                            });
                        }

                        ui.add_space(28.0);
                    });
            });

        // Pull-to-refresh gesture detection when scrolled to very top
        if !offline_only && scroll_out.state.offset.y <= 1.0 {
            let (down, delta_y, released) = ctx.input(|i| {
                let pos_in_view = i
                    .pointer
                    .interact_pos()
                    .is_some_and(|p| view_rect.contains(p));
                (
                    i.pointer.primary_down() && pos_in_view,
                    i.pointer.delta().y,
                    i.pointer.primary_released(),
                )
            });
            if down && delta_y > 0.0 {
                self.home_pull_dp = (self.home_pull_dp + delta_y * 0.7).clamp(0.0, 96.0);
            } else if released {
                if self.home_pull_dp >= 64.0 && !refreshing {
                    self.platform.haptic("tick");
                    self.trigger_home_refresh(ctx);
                }
                self.home_pull_dp = 0.0;
            } else if !down && self.home_pull_dp > 0.0 {
                self.home_pull_dp *= 0.65;
                if self.home_pull_dp < 1.0 {
                    self.home_pull_dp = 0.0;
                }
            }
        } else {
            self.home_pull_dp = 0.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home_header(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        offline_only: bool,
        dens: DensityScale,
        now_s: f32,
    ) {
        let name = if snap.settings.profile_name.trim().is_empty() {
            "Listener"
        } else {
            snap.settings.profile_name.trim()
        };

        ui.horizontal(|ui| {
            // Left: Circular Profile Avatar + Bold Name + "Profile & settings" (matches React 1:1)
            let av_sz = dens.avatar_sz;
            let (av_rect, av_resp) =
                ui.allocate_exact_size(Vec2::splat(av_sz), Sense::click());
            let avatar_tex = snap
                .settings
                .profile_avatar
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .and_then(|u| self.cover_if_visible(ui, ctx, av_rect, u));
            if let Some((ref tex, _)) = avatar_tex {
                paint_rounded_cover(
                    ui.painter(),
                    av_rect,
                    av_sz * 0.5,
                    Some(tex),
                    pal.card,
                    pal.text_secondary,
                );
            } else {
                ui.painter()
                    .circle_filled(av_rect.center(), av_sz * 0.5, pal.card);
                let initial = name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "L".into());
                ui.painter().text(
                    av_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    initial,
                    bold_font(dens.avatar_font),
                    pal.highlight,
                );
            }
            ui.painter().circle_stroke(
                av_rect.center(),
                av_sz * 0.5,
                Stroke::new(1.0_f32, pal.border),
            );
            if av_resp.clicked() {
                self.go_nav_tab(NavTab::Settings);
            }

            ui.add_space(8.0);
            let txt_resp = ui
                .vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text(truncate_chars(name, 20), 17.0, pal.text_primary));
                    ui.label(
                        RichText::new("Profile & settings")
                            .size(12.0)
                            .color(with_alpha(pal.text_secondary, 195)),
                    );
                })
                .response
                .interact(Sense::click());
            if txt_resp.clicked() {
                self.go_nav_tab(NavTab::Settings);
            }

            // Right: OFFLINE clickable pill (clean React 1:1 header; MiniPlayer handles resume)
            if offline_only {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if micro_chip(ui, i18n::tr(lang, "OFFLINE"), true, pal).clicked() {
                        self.player.set_offline_only(false);
                        self.show_toast("Offline Mode turned off", now_s as f64);
                        self.trigger_home_refresh(ctx);
                    }
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home_quick_picks(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        offline_only: bool,
        dens: DensityScale,
        quick_picks: &[Track],
        now_s: f32,
    ) {
        ui.label(bold_text(
            i18n::tr(lang, "Quick Picks"),
            dens.qp_hdr_sp,
            pal.text_primary,
        ));
        ui.add_space(12.0);

        if quick_picks.is_empty() {
            egui::Frame::NONE
                .fill(pal.card)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let msg = if offline_only {
                        "No offline songs available yet. Download songs or turn off Offline Mode."
                    } else {
                        "Loading Quick Picks..."
                    };
                    ui.label(RichText::new(msg).size(13.5).color(pal.text_secondary));
                    if offline_only {
                        ui.add_space(10.0);
                        if pill_btn(ui, "Go Online", true, pal).clicked() {
                            self.player.set_offline_only(false);
                            self.trigger_home_refresh(ctx);
                            self.show_toast("Back online", now_s as f64);
                        }
                    }
                });
            return;
        }

        // Exact React 1:1 horizontal 4-row scrollable columns (`Sense::click()` only so tiles
        // never fight vertical/horizontal scroll and taps register 100% reliably!).
        let avail_w = ui.available_width().max(260.0);
        let col_gap = 12.0_f32;
        let col_w = ((avail_w - col_gap) * 0.5).clamp(155.0, 210.0);
        let tile_h = dens.qp_cover + 8.0;
        let cur_id = snap.current_track.as_ref().map(|t| t.id.as_str());
        let num_cols = (quick_picks.len() + 3) / 4;

        egui::ScrollArea::horizontal()
            .id_salt("home_quick_picks_hscroll")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    for col in 0..num_cols {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            for row in 0..4 {
                                let global_idx = col * 4 + row;
                                let Some(track) = quick_picks.get(global_idx) else {
                                    ui.allocate_exact_size(Vec2::new(col_w, tile_h), Sense::hover());
                                    continue;
                                };
                                let is_cur = cur_id == Some(track.id.as_str());
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::new(col_w, tile_h), Sense::hover());
                                if !ui.is_rect_visible(rect.expand(180.0)) {
                                    continue;
                                }
                                let id = Id::new(("qp_tile", global_idx, &track.id));
                                let resp = ui.interact(rect, id, Sense::click());
                                if resp.is_pointer_button_down_on() {
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(12),
                                        with_alpha(pal.card, 190),
                                    );
                                }

                                let lp = self.long_press.check(ctx, id, &resp, now_s as f64);
                                if lp {
                                    self.platform.haptic("heavy");
                                    self.open_track_options(track.clone(), None, false);
                                } else if resp.clicked() && !self.long_press.just_fired(id) {
                                    self.platform.request_audio_focus();
                                    self.player.play_queue(quick_picks.to_vec(), global_idx);
                                }

                                let cover_r = Rect::from_min_size(
                                    Pos2::new(rect.left() + 2.0, rect.center().y - dens.qp_cover * 0.5),
                                    Vec2::splat(dens.qp_cover),
                                );
                                let tex = track
                                    .cover_url
                                    .as_deref()
                                    .and_then(|u| self.cover_if_visible(ui, ctx, cover_r, u));
                                paint_rounded_cover(
                                    ui.painter(),
                                    cover_r,
                                    dens.qp_radius,
                                    tex.as_ref().map(|(c, _)| c),
                                    pal.card,
                                    pal.text_secondary,
                                );
                                if is_cur && snap.is_playing {
                                    ui.painter().rect_filled(
                                        cover_r,
                                        CornerRadius::same(dens.qp_radius as u8),
                                        Color32::from_black_alpha(120),
                                    );
                                    paint_eq_bars(ui.painter(), cover_r.center(), pal.highlight, now_s);
                                }

                                let tx = cover_r.right() + 9.0;
                                let tw = (rect.right() - tx - 2.0).max(40.0);
                                let t_col = if is_cur {
                                    pal.highlight
                                } else {
                                    pal.text_primary
                                };
                                paint_single_line_ellipsis(
                                    ui.painter(),
                                    Pos2::new(tx, rect.center().y - dens.qp_title_sp - 2.0),
                                    tw,
                                    &track.title,
                                    bold_font(dens.qp_title_sp),
                                    t_col,
                                );
                                paint_single_line_ellipsis(
                                    ui.painter(),
                                    Pos2::new(tx, rect.center().y + 3.0),
                                    tw,
                                    &track.artist,
                                    egui::FontId::proportional(dens.qp_artist_sp),
                                    pal.text_secondary,
                                );
                            }
                        });
                    }
                });
            });
    }

    fn draw_home_jump_back_in(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        entries: &[RecentCollectionEntry],
    ) {
        ui.horizontal(|ui| {
            ui.label(bold_text(i18n::tr(lang, "Jump Back In"), 22.0, pal.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if micro_chip(ui, i18n::tr(lang, "History"), false, pal).clicked() {
                    self.open_history_tab();
                }
            });
        });
        ui.add_space(10.0);

        egui::ScrollArea::horizontal()
            .id_salt("home_jump_back_in")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, entry) in entries.iter().take(12).enumerate() {
                        let card_w = 146.0_f32;
                        let card_h = 146.0 + 44.0;
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
                        if !ui.is_rect_visible(rect.expand(180.0)) {
                            ui.add_space(12.0);
                            continue;
                        }
                        let resp =
                            ui.interact(rect, Id::new(("jbi", i, &entry.id)), Sense::click());
                        let art_r = Rect::from_min_size(rect.left_top(), Vec2::splat(146.0));
                        let tex = entry
                            .thumbnail
                            .as_deref()
                            .and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
                        paint_rounded_cover(
                            ui.painter(),
                            art_r,
                            14.0,
                            tex.as_ref().map(|(c, _)| c),
                            pal.card,
                            pal.text_secondary,
                        );
                        // Top-left kind pill
                        let kind_lbl = match entry.kind.as_str() {
                            "album" => "ALBUM",
                            "playlist" => "PLAYLIST",
                            "remote" => "ONLINE",
                            "favorites" => "LIKED",
                            "downloads" => "OFFLINE",
                            _ => "MIX",
                        };
                        let badge_r = Rect::from_min_size(
                            art_r.left_top() + Vec2::new(8.0, 8.0),
                            Vec2::new((kind_lbl.len() as f32 * 6.5 + 14.0).max(46.0), 20.0),
                        );
                        ui.painter().rect_filled(
                            badge_r,
                            CornerRadius::same(10),
                            Color32::from_black_alpha(175),
                        );
                        ui.painter().text(
                            badge_r.center(),
                            egui::Align2::CENTER_CENTER,
                            kind_lbl,
                            bold_font(9.5),
                            Color32::WHITE,
                        );

                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(rect.left(), art_r.bottom() + 6.0),
                            card_w,
                            &entry.title,
                            bold_font(13.5),
                            pal.text_primary,
                        );
                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(rect.left(), art_r.bottom() + 25.0),
                            card_w,
                            &entry.subtitle,
                            egui::FontId::proportional(11.5),
                            pal.text_secondary,
                        );

                        if resp.clicked() {
                            self.open_recent_collection(entry, snap, ctx);
                        }
                        ui.add_space(12.0);
                    }
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home_made_for_you(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        offline_only: bool,
        dens: DensityScale,
        quick_picks: &[Track],
        now_s: f32,
    ) {
        let mut mix_pool: Vec<Track> = if !snap.recently_played.is_empty() {
            snap.recently_played.clone()
        } else {
            quick_picks.to_vec()
        };
        if offline_only {
            mix_pool.retain(|t| self.player.is_song_available_offline(t));
        }
        if mix_pool.len() < 4 {
            return;
        }

        ui.add_space(24.0);
        ui.label(bold_text(
            i18n::tr(lang, "Made for you"),
            dens.shelf_hdr_sp,
            pal.text_primary,
        ));
        ui.add_space(10.0);

        let mut artist_buckets: BTreeMap<String, Vec<Track>> = BTreeMap::new();
        for t in &mix_pool {
            let a = t.artist.trim();
            if !a.is_empty() && a != "YouTube Artist" && a != "Unknown Artist" {
                artist_buckets
                    .entry(a.to_string())
                    .or_default()
                    .push(t.clone());
            }
        }
        let mut sorted_artists: Vec<(String, Vec<Track>)> = artist_buckets.into_iter().collect();
        sorted_artists.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

        let top_leads: Vec<(String, Option<String>)> = sorted_artists
            .iter()
            .take(3)
            .map(|(a, trks)| (a.clone(), trks.iter().find_map(|t| t.youtube_id.clone())))
            .collect();
        let seed_key: String = top_leads
            .iter()
            .map(|(a, _)| a.as_str())
            .collect::<Vec<_>>()
            .join("|");
        let cached_extras_snap = self.mix_extras.lock().unwrap().clone();
        if !offline_only && !seed_key.is_empty() && self.mix_extras_seeded_key != seed_key {
            self.mix_extras_seeded_key = seed_key;
            let missing: Vec<(String, Option<String>)> = top_leads
                .iter()
                .filter(|(a, _)| !cached_extras_snap.contains_key(a))
                .cloned()
                .collect();
            if !missing.is_empty() {
                let p = self.player.clone();
                let arc_map = self.mix_extras.clone();
                let egui_ctx = ctx.clone();
                self.player.runtime.spawn(async move {
                    let fetched = p.youtube.fetch_daily_mix_extras(&missing).await;
                    if !fetched.is_empty() {
                        let merged = {
                            let mut g = arc_map.lock().unwrap();
                            for (art, list) in fetched {
                                g.insert(art, list);
                            }
                            g.clone()
                        };
                        p.save_cached_mix_extras(&merged);
                        egui_ctx.request_repaint();
                    }
                });
            }
        }

        let mut mixes: Vec<(String, String, Vec<Track>)> = Vec::new();
        for (mi, (lead, own_tracks)) in sorted_artists.iter().take(3).enumerate() {
            let mut trks: Vec<Track> = Vec::new();
            let mut seen_ids: HashSet<String> = HashSet::new();
            let mut push_uniq = |t: &Track, dst: &mut Vec<Track>| {
                let k = t.youtube_id.clone().unwrap_or_else(|| t.id.clone());
                if seen_ids.insert(k) {
                    dst.push(t.clone());
                }
            };
            let extra = cached_extras_snap.get(lead).cloned().unwrap_or_default();
            for i in 0..own_tracks.len().max(extra.len()) {
                if let Some(t) = own_tracks.get(i) {
                    push_uniq(t, &mut trks);
                }
                if let Some(t) = extra.get(i) {
                    push_uniq(t, &mut trks);
                }
                if trks.len() >= 20 {
                    break;
                }
            }
            for t in &mix_pool {
                if trks.len() >= 14 {
                    break;
                }
                push_uniq(t, &mut trks);
            }
            let mut co_artists: Vec<String> = Vec::new();
            for t in &trks {
                let ta = t.artist.trim();
                if !ta.is_empty()
                    && !ta.eq_ignore_ascii_case(lead)
                    && !co_artists.iter().any(|x| x.eq_ignore_ascii_case(ta))
                {
                    co_artists.push(ta.to_string());
                    if co_artists.len() >= 2 {
                        break;
                    }
                }
            }
            let sub = if co_artists.is_empty() {
                format!("{lead} & more")
            } else {
                format!("{lead}, {} & more", co_artists.join(", "))
            };
            mixes.push((format!("Daily Mix {}", mi + 1), sub, trks));
        }
        if mixes.is_empty() {
            mixes.push((
                "Daily Mix 1".into(),
                "Your recent rotation".into(),
                mix_pool.iter().take(16).cloned().collect(),
            ));
        }

        // Discover Mix
        let lead_set: HashSet<String> = sorted_artists
            .iter()
            .take(3)
            .map(|(a, _)| a.to_ascii_lowercase())
            .collect();
        let mut discover_trks: Vec<Track> = Vec::new();
        let mut disc_seen: HashSet<String> = HashSet::new();
        for list in cached_extras_snap.values() {
            for t in list {
                if !lead_set.contains(&t.artist.trim().to_ascii_lowercase()) {
                    let k = t.youtube_id.clone().unwrap_or_else(|| t.id.clone());
                    if disc_seen.insert(k) {
                        discover_trks.push(t.clone());
                    }
                }
                if discover_trks.len() >= 18 {
                    break;
                }
            }
            if discover_trks.len() >= 18 {
                break;
            }
        }
        for t in quick_picks.iter().rev() {
            if discover_trks.len() >= 16 {
                break;
            }
            let k = t.youtube_id.clone().unwrap_or_else(|| t.id.clone());
            if disc_seen.insert(k) {
                discover_trks.push(t.clone());
            }
        }
        if discover_trks.len() >= 4 {
            mixes.push((
                "Discover Mix".into(),
                "Fresh songs & similar artists".into(),
                discover_trks,
            ));
        }

        // Rediscover Mix
        let fav_tracks: Vec<Track> = snap
            .favorites
            .iter()
            .filter_map(|id| snap.track_store.get(id).cloned())
            .filter(|t| !offline_only || self.player.is_song_available_offline(t))
            .collect();
        if fav_tracks.len() >= 4 {
            mixes.push((
                "Rediscover Mix".into(),
                "Favorites on repeat".into(),
                fav_tracks.into_iter().take(20).collect(),
            ));
        }

        egui::ScrollArea::horizontal()
            .id_salt("home_made_for_you")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    for (m_title, m_sub, m_tracks) in &mixes {
                        self.draw_mix_collage_card(
                            ui,
                            ctx,
                            pal,
                            dens,
                            "mfy",
                            m_title,
                            m_sub,
                            m_tracks,
                            now_s,
                        );
                        ui.add_space(12.0);
                    }
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home_offline_mixes(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        lang: &str,
        dens: DensityScale,
        offline_pool: &[Track],
        now_s: f32,
    ) {
        ui.label(bold_text(
            i18n::tr(lang, "Your offline mixes"),
            dens.shelf_hdr_sp,
            pal.text_primary,
        ));
        ui.add_space(10.0);

        let mut mixes: Vec<(String, String, Vec<Track>)> = vec![(
            "Offline Mix".into(),
            format!("{} songs ready without Wi-Fi", offline_pool.len()),
            offline_pool.iter().take(25).cloned().collect(),
        )];
        let mut by_artist: BTreeMap<String, Vec<Track>> = BTreeMap::new();
        for t in offline_pool {
            let a = t.artist.trim();
            if !a.is_empty() && a != "Unknown Artist" {
                by_artist.entry(a.to_string()).or_default().push(t.clone());
            }
        }
        let mut top_off: Vec<(String, Vec<Track>)> = by_artist
            .into_iter()
            .filter(|(_, v)| v.len() >= 2)
            .collect();
        top_off.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        for (artist, list) in top_off.into_iter().take(3) {
            mixes.push((
                format!("{artist} Offline"),
                format!("{} saved songs", list.len()),
                list,
            ));
        }

        egui::ScrollArea::horizontal()
            .id_salt("home_offline_mixes")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    for (m_title, m_sub, m_tracks) in &mixes {
                        self.draw_mix_collage_card(
                            ui,
                            ctx,
                            pal,
                            dens,
                            "offmix",
                            m_title,
                            m_sub,
                            m_tracks,
                            now_s,
                        );
                        ui.add_space(12.0);
                    }
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mix_collage_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        dens: DensityScale,
        scope: &str,
        title: &str,
        subtitle: &str,
        tracks: &[Track],
        now_s: f32,
    ) {
        let w = dens.shelf_w;
        let ch = dens.shelf_cover_h;
        let total_h = ch + 38.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, total_h), Sense::hover());
        if !ui.is_rect_visible(rect.expand(180.0)) {
            return;
        }
        let cover_r = Rect::from_min_size(rect.left_top(), Vec2::new(w, ch));

        // Floating top-right 32dp Save-as-Playlist button
        let save_r = Rect::from_center_size(
            Pos2::new(cover_r.right() - 22.0, cover_r.top() + 22.0),
            Vec2::splat(32.0),
        );
        let save_resp = ui.interact(
            save_r.expand(6.0),
            Id::new((scope, "save_mix", title)),
            Sense::click(),
        );
        let card_resp = ui.interact(rect, Id::new((scope, "open_mix", title)), Sense::click());

        let loaded: Vec<Option<CoverArt>> = tracks
            .iter()
            .take(4)
            .map(|t| {
                t.cover_url
                    .as_deref()
                    .and_then(|u| self.cover_if_visible(ui, ctx, cover_r, u))
                    .map(|(c, _)| c)
            })
            .collect();
        let refs: Vec<Option<&CoverArt>> = loaded.iter().map(|c| c.as_ref()).collect();
        paint_collage_2x2(ui.painter(), cover_r, dens.shelf_radius, &refs, pal);

        // Bottom dark gradient scrim + white Bold title overlay
        let scrim_r = Rect::from_min_max(
            Pos2::new(cover_r.left(), cover_r.bottom() - 56.0),
            cover_r.right_bottom(),
        );
        paint_vertical_gradient(
            ui.painter(),
            scrim_r,
            Color32::TRANSPARENT,
            Color32::from_black_alpha(215),
        );
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(cover_r.left() + 8.0, cover_r.bottom() - 26.0),
            w - 16.0,
            title,
            bold_font(15.0),
            Color32::WHITE,
        );

        // Save button paint
        let saved = self.saved_mix_names.contains(title);
        ui.painter()
            .circle_filled(save_r.center(), 16.0, Color32::from_black_alpha(160));
        icons::paint(
            ui.painter(),
            if saved { Icon::Check } else { Icon::ListPlus },
            save_r.center(),
            15.0,
            if saved { pal.highlight } else { Color32::WHITE },
        );

        // Subtitle below card
        let sg = ui.painter().layout(
            subtitle.to_string(),
            egui::FontId::proportional(12.0),
            pal.text_secondary,
            w,
        );
        let sc = Rect::from_min_size(
            Pos2::new(rect.left() + 2.0, cover_r.bottom() + 6.0),
            Vec2::new(w - 4.0, 30.0),
        );
        ui.painter()
            .with_clip_rect(sc)
            .galley(sc.left_top(), sg, pal.text_secondary);

        if save_resp.clicked() {
            if !saved {
                self.player
                    .save_mix_as_playlist(title, subtitle, tracks.to_vec());
                self.saved_mix_names.insert(title.to_string());
                self.platform.haptic("tick");
                self.show_toast(format!("Saved \"{title}\" to Playlists"), now_s as f64);
            }
        } else if card_resp.clicked() {
            self.open_collection(CollectionKind::Mix {
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                tracks: tracks.to_vec(),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_home_track_shelf(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        dens: DensityScale,
        salt: &str,
        eyebrow: Option<&str>,
        title: &str,
        right_link: Option<&str>,
        tracks: &[Track],
        now_s: f32,
    ) -> bool {
        let mut right_clicked = false;
        if let Some(eb) = eyebrow {
            ui.label(
                RichText::new(eb.to_uppercase())
                    .size(11.5)
                    .color(pal.text_secondary),
            );
        }
        ui.horizontal(|ui| {
            ui.label(bold_text(title, dens.shelf_hdr_sp, pal.text_primary));
            if let Some(rl) = right_link {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(rl).size(13.0).color(pal.highlight))
                                .frame(false),
                        )
                        .clicked()
                    {
                        right_clicked = true;
                    }
                });
            }
        });
        ui.add_space(10.0);

        let cur_id = snap.current_track.as_ref().map(|t| t.id.as_str());
        egui::ScrollArea::horizontal()
            .id_salt(salt)
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    for (idx, trk) in tracks.iter().enumerate() {
                        let w = dens.shelf_w;
                        let ch = dens.shelf_cover_h;
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(w, ch + 44.0), Sense::hover());
                        if !ui.is_rect_visible(rect.expand(180.0)) {
                            ui.add_space(12.0);
                            continue;
                        }
                        let id = Id::new((salt, idx, &trk.id));
                        let resp = ui.interact(rect, id, Sense::click());
                        let is_cur = cur_id == Some(trk.id.as_str());
                        let cover_r = Rect::from_min_size(rect.left_top(), Vec2::new(w, ch));
                        let tex = trk
                            .cover_url
                            .as_deref()
                            .and_then(|u| self.cover_if_visible(ui, ctx, cover_r, u));
                        paint_rounded_cover(
                            ui.painter(),
                            cover_r,
                            dens.shelf_radius,
                            tex.as_ref().map(|(c, _)| c),
                            pal.card,
                            pal.text_secondary,
                        );
                        // Top-left play badge
                        let play_c = Pos2::new(cover_r.left() + 18.0, cover_r.top() + 18.0);
                        ui.painter()
                            .circle_filled(play_c, 12.0, Color32::from_black_alpha(130));
                        icons::paint(ui.painter(), Icon::Play, play_c, 11.0, Color32::WHITE);

                        // Bottom-right live EQ pill when playing
                        if is_cur && snap.is_playing {
                            let eq_r = Rect::from_min_size(
                                Pos2::new(cover_r.right() - 34.0, cover_r.bottom() - 26.0),
                                Vec2::new(26.0, 20.0),
                            );
                            ui.painter().rect_filled(
                                eq_r,
                                CornerRadius::same(10),
                                Color32::from_black_alpha(165),
                            );
                            paint_eq_bars(ui.painter(), eq_r.center(), pal.highlight, now_s);
                        }

                        let t_col = if is_cur {
                            pal.highlight
                        } else {
                            pal.text_primary
                        };
                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(rect.left(), cover_r.bottom() + 6.0),
                            w,
                            &trk.title,
                            bold_font(14.0),
                            t_col,
                        );
                        paint_single_line_ellipsis(
                            ui.painter(),
                            Pos2::new(rect.left(), cover_r.bottom() + 25.0),
                            w,
                            &trk.artist,
                            egui::FontId::proportional(12.0),
                            pal.text_secondary,
                        );

                        let lp = self.long_press.check(ctx, id, &resp, now_s as f64);
                        if lp {
                            self.platform.haptic("heavy");
                            self.open_track_options(trk.clone(), None, false);
                        } else if resp.clicked() && !self.long_press.just_fired(id) {
                            self.platform.request_audio_focus();
                            self.player.play_queue(tracks.to_vec(), idx);
                        }
                        ui.add_space(12.0);
                    }
                });
            });
        right_clicked
    }

    fn draw_artist_circle_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        id_salt: impl std::hash::Hash,
        name: &str,
        photo: Option<&str>,
        diam: f32,
    ) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(diam + 8.0, diam + 28.0), Sense::hover());
        if !ui.is_rect_visible(rect.expand(180.0)) {
            return;
        }
        let resp = ui.interact(rect, Id::new(id_salt), Sense::click());
        let art_r = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + diam * 0.5),
            Vec2::splat(diam),
        );
        let tex = photo.and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
        paint_rounded_cover(
            ui.painter(),
            art_r,
            diam * 0.5,
            tex.as_ref().map(|(c, _)| c),
            pal.card,
            pal.text_secondary,
        );
        ui.painter().text(
            Pos2::new(rect.center().x, art_r.bottom() + 13.0),
            egui::Align2::CENTER_CENTER,
            truncate_chars(name, 14),
            egui::FontId::proportional(13.0),
            pal.text_primary,
        );
        if resp.clicked() {
            self.open_artist(name, ctx);
        }
    }

    fn load_more_home_feed(&mut self, ctx: &egui::Context) {
        if *self.home_feed_loading_more.lock().unwrap() {
            return;
        }
        *self.home_feed_loading_more.lock().unwrap() = true;
        let existing_keys: Vec<String> = self
            .home_feed
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.key.clone())
            .collect();
        let p = self.player.clone();
        let hf = self.home_feed.clone();
        let loading = self.home_feed_loading_more.clone();
        let exhausted = self.home_feed_exhausted.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let more = p.youtube.fetch_extra_home_rows(&existing_keys).await;
            if more.is_empty() {
                *exhausted.lock().unwrap() = true;
            } else {
                let updated = {
                    let mut g = hf.lock().unwrap();
                    g.extend(more);
                    g.clone()
                };
                p.save_cached_home_feed(&updated);
            }
            *loading.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    // -----------------------------------------------------------------------
    // 2. SEARCH VIEW (`SearchView.tsx` + `MOBILE_UI_SPEC.md` §3.3)
    // -----------------------------------------------------------------------

    pub(crate) fn draw_search(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f32,
    ) {
        let lang = snap.settings.language.as_str();
        let offline_only = self.player.offline_only();
        let is_searching = *self.searching.lock().unwrap();

        egui::ScrollArea::vertical()
            .id_salt("mobile_search_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(insets.top + 8.0);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 0))
                    .show(ui, |ui| {
                        // 1) Header (matches React 1:1: always show `<` back chevron + bold Search heading)
                        ui.horizontal(|ui| {
                            if icon_btn(
                                ui,
                                "search_back",
                                Icon::ChevronLeft,
                                38.0,
                                22.0,
                                pal.text_primary,
                                pal.card,
                            )
                            .clicked()
                            {
                                if !self.submitted_query.is_empty() || !self.search_input.is_empty() {
                                    self.submitted_query.clear();
                                    self.search_input.clear();
                                    self.platform.hide_ime();
                                } else {
                                    self.go_nav_tab(NavTab::Home);
                                }
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                let heading = if self.submitted_query.is_empty() {
                                    i18n::tr(lang, "Search")
                                } else {
                                    "Search results"
                                };
                                ui.label(bold_text(heading, 28.0, pal.text_primary));
                                if !self.submitted_query.is_empty() {
                                    ui.label(
                                        RichText::new(format!("for \"{}\"", self.submitted_query))
                                            .size(14.0)
                                            .color(pal.text_secondary),
                                    );
                                }
                            });
                            if offline_only {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if micro_chip(ui, i18n::tr(lang, "OFFLINE"), true, pal)
                                        .clicked()
                                    {
                                        self.player.set_offline_only(false);
                                        self.show_toast("Offline Mode turned off", now_s as f64);
                                        if !self.submitted_query.is_empty() {
                                            let q = self.submitted_query.clone();
                                            self.trigger_search(&q, ctx);
                                        }
                                    }
                                });
                            }
                        });
                        ui.add_space(12.0);

                        // Offline Mode banner
                        if offline_only {
                            egui::Frame::NONE
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0_f32, with_alpha(pal.highlight, 130)))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(egui::Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(
                                                "Offline Mode — searching downloaded & local music",
                                            )
                                            .size(12.5)
                                            .color(pal.text_secondary),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if micro_chip(ui, "Go Online", true, pal).clicked() {
                                                self.player.set_offline_only(false);
                                                if !self.submitted_query.is_empty() {
                                                    let q = self.submitted_query.clone();
                                                    self.trigger_search(&q, ctx);
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.add_space(10.0);
                        }

                        // 2) Full-width symmetric 48dp rounded-full Search Pill
                        let mut submit_now = false;
                        let pill_full_w = ui.available_width();
                        egui::Frame::NONE
                            .fill(pal.surface)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(24))
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.set_width((pill_full_w - 28.0).max(160.0));
                                ui.set_min_height(32.0);
                                ui.horizontal(|ui| {
                                    let (ic_r, _) =
                                        ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                    icons::paint(
                                        ui.painter(),
                                        Icon::Search,
                                        ic_r.center(),
                                        18.0,
                                        pal.text_secondary,
                                    );
                                    let trailing_w = if is_searching || !self.search_input.is_empty() {
                                        34.0
                                    } else {
                                        4.0
                                    };
                                    let edit_w = (ui.available_width() - trailing_w).max(120.0);
                                    let resp = ui.add_sized(
                                        Vec2::new(edit_w, 30.0),
                                        egui::TextEdit::singleline(&mut self.search_input).id(egui::Id::new(("mob_te", "ui_views", 22)))
                                            .frame(egui::Frame::NONE)
                                            .hint_text("Songs, artists, albums, playlists...")
                                            .font(egui::FontId::proportional(15.0)),
                                    );
                                    if self.focus_search_next {
                                        self.focus_search_next = false;
                                        resp.request_focus();
                                        self.platform.show_ime("search");
                                    }
                                    if resp.gained_focus() {
                                        self.platform.show_ime("search");
                                    }
                                    if resp.changed() {
                                        self.last_suggest_at = Some(now_s as f64);
                                        if self.search_input.trim().is_empty() {
                                            self.submitted_query.clear();
                                        }
                                    }
                                    if (resp.lost_focus() || resp.has_focus())
                                        && ctx.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        submit_now = true;
                                    }

                                    if is_searching {
                                        ui.spinner();
                                    } else if !self.search_input.is_empty() {
                                        if icon_btn(
                                            ui,
                                            "search_clear_btn",
                                            Icon::Close,
                                            28.0,
                                            16.0,
                                            pal.text_secondary,
                                            pal.card,
                                        )
                                        .clicked()
                                        {
                                            self.search_input.clear();
                                            self.submitted_query.clear();
                                            self.platform.hide_ime();
                                        }
                                    }
                                });
                            });

                        if submit_now && !self.search_input.trim().is_empty() {
                            let q = self.search_input.clone();
                            self.trigger_search(&q, ctx);
                        }

                        // Autocomplete Dropdown (up to 3 history + up to 8 remote suggestions)
                        let typed = self.search_input.trim().to_string();
                        if !typed.is_empty() && !typed.eq_ignore_ascii_case(&self.submitted_query) {
                            let typed_lo = typed.to_ascii_lowercase();
                            let hist_matches: Vec<String> = self
                                .search_history
                                .iter()
                                .filter(|h| h.to_ascii_lowercase().contains(&typed_lo))
                                .take(3)
                                .cloned()
                                .collect();
                            let remote_sugs: Vec<String> = if offline_only {
                                Vec::new()
                            } else {
                                let (sq, slist) = self.suggestions.lock().unwrap().clone();
                                if sq.eq_ignore_ascii_case(&typed) {
                                    slist
                                        .into_iter()
                                        .filter(|s| {
                                            !hist_matches
                                                .iter()
                                                .any(|h| h.eq_ignore_ascii_case(s))
                                        })
                                        .take(8)
                                        .collect()
                                } else {
                                    Vec::new()
                                }
                            };
                            if !hist_matches.is_empty() || !remote_sugs.is_empty() {
                                ui.add_space(6.0);
                                let mut picked_q: Option<String> = None;
                                egui::Frame::NONE
                                    .fill(pal.surface)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(16))
                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        for (i, h) in hist_matches.iter().enumerate() {
                                            if self.draw_suggest_row(
                                                ui,
                                                ("sug_h", i, h),
                                                Icon::History,
                                                h,
                                                pal,
                                            ) {
                                                picked_q = Some(h.clone());
                                            }
                                        }
                                        for (i, s) in remote_sugs.iter().enumerate() {
                                            if self.draw_suggest_row(
                                                ui,
                                                ("sug_r", i, s),
                                                Icon::Search,
                                                s,
                                                pal,
                                            ) {
                                                picked_q = Some(s.clone());
                                            }
                                        }
                                    });
                                if let Some(q) = picked_q {
                                    self.trigger_search(&q, ctx);
                                }
                            }
                        }

                        ui.add_space(14.0);

                        // 3) Empty Query State vs Active Query Results
                        if self.submitted_query.is_empty() {
                            self.draw_search_empty_state(ui, ctx, pal, now_s);
                        } else {
                            self.draw_search_results(
                                ui,
                                ctx,
                                snap,
                                pal,
                                lang,
                                offline_only,
                                is_searching,
                                now_s,
                            );
                        }

                        ui.add_space(28.0);
                    });
            });
    }

    fn draw_suggest_row(
        &self,
        ui: &mut Ui,
        id: impl std::hash::Hash,
        ico: Icon,
        text: &str,
        pal: &ThemePalette,
    ) -> bool {
        let w = ui.available_width().max(180.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());
        let resp = ui.interact(rect, Id::new(id), Sense::click());
        if resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 210));
        }
        icons::paint(
            ui.painter(),
            ico,
            Pos2::new(rect.left() + 18.0, rect.center().y),
            16.0,
            pal.text_secondary,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 42.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            truncate_chars(text, 44),
            egui::FontId::proportional(14.5),
            pal.text_primary,
        );
        resp.clicked()
    }

    fn draw_search_empty_state(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        now_s: f32,
    ) {
        // RECENTLY OPENED horizontal strip
        if !self.recent_search_items.is_empty() {
            ui.label(
                RichText::new("RECENTLY OPENED")
                    .strong()
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(8.0);
            let items = self.recent_search_items.clone();
            egui::ScrollArea::horizontal()
                .id_salt("search_recently_opened")
                .show_row(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, item) in items.iter().enumerate() {
                            let is_artist = item.kind == "artist";
                            let w = 96.0_f32;
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(w, w + 38.0), Sense::hover());
                            let id = Id::new(("rec_open", i, item.key()));
                            let resp = ui.interact(rect, id, Sense::click());
                            let art_r = Rect::from_min_size(rect.left_top(), Vec2::splat(w));
                            let thumb_url = item.thumbnail.as_deref().or_else(|| {
                                item.track.as_ref().and_then(|t| t.cover_url.as_deref())
                            });
                            let tex = thumb_url.and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
                            paint_rounded_cover(
                                ui.painter(),
                                art_r,
                                if is_artist { w * 0.5 } else { 12.0 },
                                tex.as_ref().map(|(c, _)| c),
                                pal.card,
                                pal.text_secondary,
                            );
                            let title = if is_artist {
                                item.artist_name.as_deref().unwrap_or("Artist")
                            } else {
                                item.track.as_ref().map(|t| t.title.as_str()).unwrap_or("")
                            };
                            let sub = if is_artist {
                                "Artist"
                            } else {
                                item.track.as_ref().map(|t| t.artist.as_str()).unwrap_or("")
                            };
                            ui.painter().text(
                                Pos2::new(rect.center().x, art_r.bottom() + 12.0),
                                egui::Align2::CENTER_CENTER,
                                truncate_chars(title, 13),
                                egui::FontId::proportional(12.5),
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(rect.center().x, art_r.bottom() + 28.0),
                                egui::Align2::CENTER_CENTER,
                                truncate_chars(sub, 14),
                                egui::FontId::proportional(11.0),
                                pal.text_secondary,
                            );
                            let lp = self.long_press.check(ctx, id, &resp, now_s as f64);
                            if lp {
                                self.platform.haptic("heavy");
                                self.open_context_sheet(ContextTarget::RecentSearchItem(
                                    item.clone(),
                                ));
                            } else if resp.clicked() && !self.long_press.just_fired(id) {
                                self.open_recent_search_item(item, ctx);
                            }
                            ui.add_space(12.0);
                        }
                    });
                });
            ui.add_space(18.0);
        }

        // RECENT SEARCHES
        if !self.search_history.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("RECENT SEARCHES")
                        .strong()
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Clear all").size(12.5).color(pal.highlight),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.search_history.clear();
                        self.player.clear_search_history();
                    }
                });
            });
            ui.add_space(6.0);
            let hist = self.search_history.clone();
            let mut remove_q: Option<String> = None;
            let mut run_q: Option<String> = None;
            for (i, q) in hist.iter().enumerate() {
                let w = ui.available_width().max(200.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::hover());
                let x_r = Rect::from_center_size(
                    Pos2::new(rect.right() - 20.0, rect.center().y),
                    Vec2::splat(36.0),
                );
                let x_resp = ui.interact(x_r, Id::new(("sh_rm", i, q)), Sense::click());
                let row_r =
                    Rect::from_min_max(rect.left_top(), Pos2::new(x_r.left() - 4.0, rect.bottom()));
                let row_resp = ui.interact(row_r, Id::new(("sh_go", i, q)), Sense::click());
                if row_resp.is_pointer_button_down_on() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 180));
                }
                icons::paint(
                    ui.painter(),
                    Icon::Search,
                    Pos2::new(rect.left() + 16.0, rect.center().y),
                    16.0,
                    pal.text_secondary,
                );
                ui.painter().text(
                    Pos2::new(rect.left() + 40.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    truncate_chars(q, 38),
                    egui::FontId::proportional(14.5),
                    pal.text_primary,
                );
                icons::paint(ui.painter(), Icon::Close, x_r.center(), 15.0, pal.text_secondary);
                if x_resp.clicked() {
                    remove_q = Some(q.clone());
                } else if row_resp.clicked() {
                    run_q = Some(q.clone());
                }
            }
            if let Some(rq) = remove_q {
                self.search_history.retain(|x| !x.eq_ignore_ascii_case(&rq));
                self.player.remove_search_history(&rq);
            }
            if let Some(gq) = run_q {
                self.trigger_search(&gq, ctx);
            }
            ui.add_space(18.0);
        }

        // TRENDING ARTISTS & GENRES
        ui.label(bold_text("TRENDING ARTISTS & GENRES", 12.0, pal.text_secondary));
        ui.add_space(10.0);
        let mut pick_trend: Option<&'static str> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            for &q in TRENDING_QUERIES {
                let btn = egui::Button::new(bold_text(q, 13.5, pal.text_primary))
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(18))
                    .min_size(Vec2::new(48.0, 36.0));
                if ui.add(btn).clicked() {
                    pick_trend = Some(q);
                }
            }
        });
        if let Some(tq) = pick_trend {
            self.trigger_search(tq, ctx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_search_results(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        offline_only: bool,
        is_searching: bool,
        now_s: f32,
    ) {
        // 7 Horizontal Scrollable Mode Chips (§3.3)
        let modes: [(SearchMode, &str); 7] = [
            (SearchMode::All, "Results"),
            (SearchMode::InLibrary, "Your library"),
            (SearchMode::Songs, i18n::tr(lang, "Songs")),
            (SearchMode::Artists, i18n::tr(lang, "Artists")),
            (SearchMode::Albums, i18n::tr(lang, "Albums")),
            (SearchMode::Videos, "Videos"),
            (
                SearchMode::Playlists,
                i18n::tr(lang, "Community Playlists"),
            ),
        ];
        egui::ScrollArea::horizontal()
            .id_salt("search_mode_chips")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (mode, lbl) in modes {
                        let active = self.search_mode == mode;
                        let bg = if active { pal.highlight } else { pal.card };
                        let fg = if active {
                            pal.text_inverse
                        } else {
                            pal.text_primary
                        };
                        let btn = egui::Button::new(RichText::new(lbl).strong().size(14.0).color(fg))
                            .fill(bg)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(56.0, 36.0));
                        if ui.add(btn).clicked() {
                            self.search_mode = mode;
                        }
                    }
                });
            });
        ui.add_space(14.0);

        if is_searching && self.search_mode != SearchMode::InLibrary {
            ui.vertical_centered(|ui| {
                ui.add_space(28.0);
                ui.spinner();
                ui.add_space(8.0);
                ui.label(RichText::new("Searching...").color(pal.text_secondary));
            });
            return;
        }

        let res = self.search_results.lock().unwrap().clone();
        let q_lo = self.submitted_query.to_ascii_lowercase();
        let lib_songs = filter_tracks_by_query(
            &collect_library_songs(snap, offline_only, &self.player),
            &self.submitted_query,
        );
        let lib_playlists: Vec<_> = snap
            .playlists
            .iter()
            .filter(|p| p.name.to_ascii_lowercase().contains(&q_lo))
            .cloned()
            .collect();

        match self.search_mode {
            SearchMode::All => {
                // Top Result hero card (first Artist or first Song)
                if !offline_only {
                    if let Some(a) = res.artists.first() {
                        ui.label(
                            RichText::new("Top result")
                                .strong()
                                .size(19.0)
                                .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        let resp = collection_list_row(
                            ui,
                            ("sr_top_art", &a.id),
                            &a.name,
                            if a.subtitle.is_empty() {
                                "Artist"
                            } else {
                                &a.subtitle
                            },
                            self.covers.get(ctx, &a.thumbnail).as_ref().map(|(c, _)| c),
                            true,
                            pal,
                        );
                        if resp.clicked() {
                            self.record_recent_artist(&a.name, Some(a.thumbnail.clone()));
                            let bid = if a.id.is_empty() {
                                None
                            } else {
                                Some(a.id.clone())
                            };
                            self.open_artist_with_id(&a.name, bid, ctx);
                        }
                        ui.add_space(14.0);
                    } else if let Some(s) = res.songs.first() {
                        ui.label(
                            RichText::new("Top result")
                                .strong()
                                .size(19.0)
                                .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        self.draw_mobile_track_row(
                            ui,
                            ctx,
                            snap,
                            pal,
                            now_s,
                            "search",
                            s,
                            &res.songs,
                            0,
                            None,
                        );
                        ui.add_space(14.0);
                    }
                }

                // In your library (2 playlists + 3 songs)
                if !lib_playlists.is_empty() || !lib_songs.is_empty() {
                    if self.draw_section_header_with_link(ui, "In your library", Some("View all"), pal) {
                        self.search_mode = SearchMode::InLibrary;
                    }
                    ui.add_space(6.0);
                    for pl in lib_playlists.iter().take(2) {
                        let thumb = pl.cover_url.as_deref().or_else(|| {
                            pl.track_ids
                                .first()
                                .and_then(|id| snap.track_store.get(id))
                                .and_then(|t| t.cover_url.as_deref())
                        });
                        if collection_list_row(
                            ui,
                            ("sr_lib_pl", &pl.id),
                            &pl.name,
                            &format!("Playlist · {} songs", pl.track_ids.len()),
                            thumb.and_then(|u| self.covers.get(ctx, u)).as_ref().map(|(c, _)| c),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            self.open_playlist_collection(&pl.id);
                        }
                    }
                    for (idx, trk) in lib_songs.iter().take(3).enumerate() {
                        self.draw_mobile_track_row(
                            ui,
                            ctx,
                            snap,
                            pal,
                            now_s,
                            "search_lib",
                            trk,
                            &lib_songs,
                            idx,
                            None,
                        );
                    }
                    ui.add_space(16.0);
                }

                if offline_only {
                    if lib_playlists.is_empty() && lib_songs.is_empty() {
                        ui.label(
                            RichText::new("No offline matches found in your library.")
                                .color(pal.text_secondary),
                        );
                    }
                    return;
                }

                // Artists (3 rows)
                if !res.artists.is_empty() {
                    if self.draw_section_header_with_link(ui, "Artists", Some("View all"), pal) {
                        self.search_mode = SearchMode::Artists;
                    }
                    ui.add_space(6.0);
                    for (i, a) in res.artists.iter().take(3).enumerate() {
                        let tex = self.covers.get(ctx, &a.thumbnail);
                        if collection_list_row(
                            ui,
                            ("sr_art", i, &a.id),
                            &a.name,
                            if a.subtitle.is_empty() { "Artist" } else { &a.subtitle },
                            tex.as_ref().map(|(c, _)| c),
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            self.record_recent_artist(&a.name, Some(a.thumbnail.clone()));
                            let bid = if a.id.is_empty() { None } else { Some(a.id.clone()) };
                            self.open_artist_with_id(&a.name, bid, ctx);
                        }
                    }
                    ui.add_space(16.0);
                }

                // Songs (5 rows)
                if !res.songs.is_empty() {
                    if self.draw_section_header_with_link(ui, "Songs", Some("View all"), pal) {
                        self.search_mode = SearchMode::Songs;
                    }
                    ui.add_space(6.0);
                    for (idx, trk) in res.songs.iter().take(5).enumerate() {
                        self.draw_mobile_track_row(
                            ui,
                            ctx,
                            snap,
                            pal,
                            now_s,
                            "search",
                            trk,
                            &res.songs,
                            idx,
                            None,
                        );
                    }
                    ui.add_space(16.0);
                }

                // Community Playlists (horizontal strip 144x144)
                if !res.playlists.is_empty() {
                    if self.draw_section_header_with_link(
                        ui,
                        i18n::tr(lang, "Community Playlists"),
                        Some("View all"),
                        pal,
                    ) {
                        self.search_mode = SearchMode::Playlists;
                    }
                    ui.add_space(8.0);
                    egui::ScrollArea::horizontal()
                        .id_salt("sr_pl_strip")
                        .show_row(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (i, cp) in res.playlists.iter().take(10).enumerate() {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(144.0, 186.0),
                                        Sense::hover(),
                                    );
                                    let resp = ui.interact(
                                        rect,
                                        Id::new(("sr_cp_card", i, &cp.id)),
                                        Sense::click(),
                                    );
                                    let ar =
                                        Rect::from_min_size(rect.left_top(), Vec2::splat(144.0));
                                    let tex = self.cover_if_visible(ui, ctx, ar, &cp.cover_url);
                                    paint_rounded_cover(
                                        ui.painter(),
                                        ar,
                                        12.0,
                                        tex.as_ref().map(|(c, _)| c),
                                        pal.card,
                                        pal.text_secondary,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.left(), ar.bottom() + 13.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_chars(&cp.title, 18),
                                        egui::FontId::proportional(13.5),
                                        pal.text_primary,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.left(), ar.bottom() + 30.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_chars(&cp.author, 20),
                                        egui::FontId::proportional(11.5),
                                        pal.text_secondary,
                                    );
                                    if resp.clicked() {
                                        self.open_remote_collection_with_thumb(
                                            cp.title.clone(),
                                            format!("{} · {}", cp.author, cp.song_count),
                                            cp.browse_id.clone(),
                                            Some(cp.cover_url.clone()),
                                            ctx,
                                        );
                                    }
                                    ui.add_space(12.0);
                                }
                            });
                        });
                    ui.add_space(16.0);
                }

                // Albums (horizontal strip 144x144)
                if !res.albums.is_empty() {
                    if self.draw_section_header_with_link(ui, "Albums", Some("View all"), pal) {
                        self.search_mode = SearchMode::Albums;
                    }
                    ui.add_space(8.0);
                    egui::ScrollArea::horizontal()
                        .id_salt("sr_alb_strip")
                        .show_row(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (i, alb) in res.albums.iter().take(10).enumerate() {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(144.0, 186.0),
                                        Sense::hover(),
                                    );
                                    let resp = ui.interact(
                                        rect,
                                        Id::new(("sr_alb_card", i, &alb.id)),
                                        Sense::click(),
                                    );
                                    let ar =
                                        Rect::from_min_size(rect.left_top(), Vec2::splat(144.0));
                                    let tex = self.cover_if_visible(ui, ctx, ar, &alb.cover_url);
                                    paint_rounded_cover(
                                        ui.painter(),
                                        ar,
                                        12.0,
                                        tex.as_ref().map(|(c, _)| c),
                                        pal.card,
                                        pal.text_secondary,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.left(), ar.bottom() + 13.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_chars(&alb.title, 18),
                                        egui::FontId::proportional(13.5),
                                        pal.text_primary,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.left(), ar.bottom() + 30.0),
                                        egui::Align2::LEFT_CENTER,
                                        truncate_chars(&alb.artist, 20),
                                        egui::FontId::proportional(11.5),
                                        pal.text_secondary,
                                    );
                                    if resp.clicked() {
                                        self.open_remote_collection_with_thumb(
                                            alb.title.clone(),
                                            format!("Album · {}", alb.artist),
                                            alb.id.clone(),
                                            Some(alb.cover_url.clone()),
                                            ctx,
                                        );
                                    }
                                    ui.add_space(12.0);
                                }
                            });
                        });
                }

                if res.songs.is_empty()
                    && res.artists.is_empty()
                    && res.albums.is_empty()
                    && res.playlists.is_empty()
                    && lib_songs.is_empty()
                {
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new("No results found. Try another search.")
                                .color(pal.text_secondary),
                        );
                    });
                }
            }

            SearchMode::InLibrary => {
                if !lib_playlists.is_empty() {
                    ui.label(
                        RichText::new("Playlists")
                            .strong()
                            .size(18.0)
                            .color(pal.text_primary),
                    );
                    ui.add_space(6.0);
                    for pl in &lib_playlists {
                        let thumb = pl.cover_url.as_deref().or_else(|| {
                            pl.track_ids
                                .first()
                                .and_then(|id| snap.track_store.get(id))
                                .and_then(|t| t.cover_url.as_deref())
                        });
                        if collection_list_row(
                            ui,
                            ("sr_inlib_pl", &pl.id),
                            &pl.name,
                            &format!("Playlist · {} songs", pl.track_ids.len()),
                            thumb.and_then(|u| self.covers.get(ctx, u)).as_ref().map(|(c, _)| c),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            self.open_playlist_collection(&pl.id);
                        }
                    }
                    ui.add_space(14.0);
                }
                if !lib_songs.is_empty() {
                    ui.label(
                        RichText::new("Songs")
                            .strong()
                            .size(18.0)
                            .color(pal.text_primary),
                    );
                    ui.add_space(6.0);
                    for (idx, trk) in lib_songs.iter().enumerate() {
                        self.draw_mobile_track_row(
                            ui,
                            ctx,
                            snap,
                            pal,
                            now_s,
                            "search_lib",
                            trk,
                            &lib_songs,
                            idx,
                            None,
                        );
                    }
                } else if lib_playlists.is_empty() {
                    ui.label(
                        RichText::new("No matches in your library.").color(pal.text_secondary),
                    );
                }
            }

            SearchMode::Songs => {
                for (idx, trk) in res.songs.iter().enumerate() {
                    self.draw_mobile_track_row(
                        ui,
                        ctx,
                        snap,
                        pal,
                        now_s,
                        "search",
                        trk,
                        &res.songs,
                        idx,
                        None,
                    );
                }
                ui.add_space(12.0);
                let loading_more = *self.search_loading_more.lock().unwrap();
                ui.vertical_centered(|ui| {
                    if loading_more {
                        ui.spinner();
                    } else if let Some(tok) = res.songs_continuation.clone() {
                        if pill_btn(ui, i18n::tr(lang, "Load more songs"), false, pal).clicked() {
                            self.load_more_search_tracks(tok, false, ctx);
                        }
                    } else if !res.songs.is_empty() {
                        ui.label(
                            RichText::new("No more results")
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                    }
                });
            }

            SearchMode::Videos => {
                for (idx, trk) in res.videos.iter().enumerate() {
                    self.draw_mobile_track_row(
                        ui,
                        ctx,
                        snap,
                        pal,
                        now_s,
                        "search",
                        trk,
                        &res.videos,
                        idx,
                        None,
                    );
                }
                ui.add_space(12.0);
                let loading_more = *self.search_loading_more.lock().unwrap();
                ui.vertical_centered(|ui| {
                    if loading_more {
                        ui.spinner();
                    } else if let Some(tok) = res.videos_continuation.clone() {
                        if pill_btn(ui, "Load more videos", false, pal).clicked() {
                            self.load_more_search_tracks(tok, true, ctx);
                        }
                    }
                });
            }

            SearchMode::Artists => {
                for (i, a) in res.artists.iter().enumerate() {
                    let tex = self.covers.get(ctx, &a.thumbnail);
                    if collection_list_row(
                        ui,
                        ("sr_full_art", i, &a.id),
                        &a.name,
                        if a.subtitle.is_empty() { "Artist" } else { &a.subtitle },
                        tex.as_ref().map(|(c, _)| c),
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        self.record_recent_artist(&a.name, Some(a.thumbnail.clone()));
                        let bid = if a.id.is_empty() { None } else { Some(a.id.clone()) };
                        self.open_artist_with_id(&a.name, bid, ctx);
                    }
                }
            }

            SearchMode::Albums => {
                // 2-column grid (spec §3.3)
                let avail_w = ui.available_width().max(240.0);
                let gap = 14.0_f32;
                let col_w = ((avail_w - gap) * 0.5).max(110.0);
                for chunk in res.albums.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for alb in chunk {
                            let (rect, _) = ui.allocate_exact_size(
                                Vec2::new(col_w, col_w + 46.0),
                                Sense::hover(),
                            );
                            let resp = ui.interact(
                                rect,
                                Id::new(("sr_alb_grid", &alb.id)),
                                Sense::click(),
                            );
                            let ar = Rect::from_min_size(rect.left_top(), Vec2::splat(col_w));
                            let tex = self.cover_if_visible(ui, ctx, ar, &alb.cover_url);
                            paint_rounded_cover(
                                ui.painter(),
                                ar,
                                12.0,
                                tex.as_ref().map(|(c, _)| c),
                                pal.card,
                                pal.text_secondary,
                            );
                            ui.painter().text(
                                Pos2::new(rect.left(), ar.bottom() + 14.0),
                                egui::Align2::LEFT_CENTER,
                                truncate_chars(&alb.title, 20),
                                egui::FontId::proportional(14.5),
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(rect.left(), ar.bottom() + 33.0),
                                egui::Align2::LEFT_CENTER,
                                truncate_chars(&alb.artist, 22),
                                egui::FontId::proportional(12.5),
                                pal.text_secondary,
                            );
                            if resp.clicked() {
                                self.open_remote_collection_with_thumb(
                                    alb.title.clone(),
                                    format!("Album · {}", alb.artist),
                                    alb.id.clone(),
                                    Some(alb.cover_url.clone()),
                                    ctx,
                                );
                            }
                        }
                    });
                    ui.add_space(14.0);
                }
            }

            SearchMode::Playlists => {
                // Vertical Community Playlists with Add / Adding... / Added / Retry + Load more
                let states = self.community_add_state.lock().unwrap().clone();
                for (i, cp) in res.playlists.iter().enumerate() {
                    let w = ui.available_width().max(240.0);
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 88.0), Sense::hover());
                    let btn_r = Rect::from_center_size(
                        Pos2::new(rect.right() - 44.0, rect.center().y),
                        Vec2::new(82.0, 34.0),
                    );
                    let row_r = Rect::from_min_max(
                        rect.left_top(),
                        Pos2::new(btn_r.left() - 8.0, rect.bottom()),
                    );
                    let row_resp =
                        ui.interact(row_r, Id::new(("cp_row", i, &cp.id)), Sense::click());
                    let btn_resp =
                        ui.interact(btn_r, Id::new(("cp_add", i, &cp.id)), Sense::click());

                    let ar = Rect::from_min_size(
                        Pos2::new(rect.left(), rect.center().y - 36.0),
                        Vec2::splat(72.0),
                    );
                    let tex = self.cover_if_visible(ui, ctx, ar, &cp.cover_url);
                    paint_rounded_cover(
                        ui.painter(),
                        ar,
                        12.0,
                        tex.as_ref().map(|(c, _)| c),
                        pal.card,
                        pal.text_secondary,
                    );
                    let tx = ar.right() + 12.0;
                    let tw = (btn_r.left() - tx - 8.0).max(60.0);
                    let tg = ui.painter().layout(
                        cp.title.clone(),
                        egui::FontId::proportional(15.0),
                        pal.text_primary,
                        tw,
                    );
                    let sub_txt = if cp.song_count.is_empty() {
                        cp.author.clone()
                    } else {
                        format!("{} • {}", cp.author, cp.song_count)
                    };
                    let sg = ui.painter().layout(
                        sub_txt.clone(),
                        egui::FontId::proportional(12.5),
                        pal.text_secondary,
                        tw,
                    );
                    ui.painter()
                        .with_clip_rect(Rect::from_min_size(
                            Pos2::new(tx, rect.center().y - 20.0),
                            Vec2::new(tw, 21.0),
                        ))
                        .galley(Pos2::new(tx, rect.center().y - 20.0), tg, pal.text_primary);
                    ui.painter()
                        .with_clip_rect(Rect::from_min_size(
                            Pos2::new(tx, rect.center().y + 3.0),
                            Vec2::new(tw, 19.0),
                        ))
                        .galley(Pos2::new(tx, rect.center().y + 3.0), sg, pal.text_secondary);

                    let st = states.get(&cp.browse_id).map(|s| s.as_str()).unwrap_or("");
                    let (b_lbl, b_bg, b_fg) = match st {
                        "adding" => ("Adding...", pal.card, pal.text_secondary),
                        "added" => ("Added", pal.highlight, pal.text_inverse),
                        "error" => (
                            "Retry",
                            Color32::from_rgba_unmultiplied(239, 68, 68, 45),
                            Color32::from_rgb(248, 113, 113),
                        ),
                        _ => ("Add", pal.card, pal.text_primary),
                    };
                    ui.painter()
                        .rect_filled(btn_r, CornerRadius::same(17), b_bg);
                    ui.painter().rect_stroke(
                        btn_r,
                        CornerRadius::same(17),
                        Stroke::new(
                            1.0_f32,
                            if st == "added" {
                                Color32::TRANSPARENT
                            } else {
                                pal.border
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        btn_r.center(),
                        egui::Align2::CENTER_CENTER,
                        b_lbl,
                        egui::FontId::proportional(12.5),
                        b_fg,
                    );

                    if btn_resp.clicked() && st != "adding" && st != "added" {
                        self.save_community_playlist(
                            cp.browse_id.clone(),
                            cp.title.clone(),
                            sub_txt.clone(),
                            ctx,
                        );
                    } else if row_resp.clicked() {
                        self.open_remote_collection_with_thumb(
                            cp.title.clone(),
                            sub_txt,
                            cp.browse_id.clone(),
                            Some(cp.cover_url.clone()),
                            ctx,
                        );
                    }
                }

                ui.add_space(12.0);
                let loading_pl = *self.search_playlists_loading_more.lock().unwrap();
                ui.vertical_centered(|ui| {
                    if loading_pl {
                        ui.spinner();
                    } else if let Some(tok) = res.playlists_continuation.clone() {
                        if pill_btn(ui, i18n::tr(lang, "Load more playlists"), false, pal)
                            .clicked()
                        {
                            self.load_more_community_playlists(tok, ctx);
                        }
                    }
                });
            }
        }
    }

    fn draw_section_header_with_link(
        &self,
        ui: &mut Ui,
        title: &str,
        link: Option<&str>,
        pal: &ThemePalette,
    ) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(19.0)
                    .color(pal.text_primary),
            );
            if let Some(l) = link {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(l).size(13.0).color(pal.highlight))
                                .frame(false),
                        )
                        .clicked()
                    {
                        clicked = true;
                    }
                });
            }
        });
        clicked
    }

    fn save_community_playlist(
        &mut self,
        browse_id: String,
        title: String,
        subtitle: String,
        ctx: &egui::Context,
    ) {
        self.community_add_state
            .lock()
            .unwrap()
            .insert(browse_id.clone(), "adding".into());
        let p = self.player.clone();
        let st = self.community_add_state.clone();
        let toast_arc = self.pending_async_toast.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let tracks = p.youtube.fetch_playlist_tracks(&browse_id).await;
            if tracks.is_empty() {
                st.lock().unwrap().insert(browse_id, "error".into());
                *toast_arc.lock().unwrap() =
                    Some(format!("Could not load tracks for \"{title}\""));
            } else {
                let n = tracks.len();
                p.save_mix_as_playlist(&title, &subtitle, tracks);
                st.lock().unwrap().insert(browse_id, "added".into());
                *toast_arc.lock().unwrap() = Some(format!("Added \"{title}\" ({n} songs)"));
            }
            egui_ctx.request_repaint();
        });
    }

    fn load_more_search_tracks(&mut self, token: String, videos: bool, ctx: &egui::Context) {
        if *self.search_loading_more.lock().unwrap() {
            return;
        }
        *self.search_loading_more.lock().unwrap() = true;
        let p = self.player.clone();
        let out = self.search_results.clone();
        let flag = self.search_loading_more.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let (more, next_tok) = p.youtube.search_more_tracks(&token).await;
            {
                let mut g = out.lock().unwrap();
                if videos {
                    for t in more {
                        if !g.videos.iter().any(|x| x.id == t.id) {
                            g.videos.push(t);
                        }
                    }
                    g.videos_continuation = next_tok;
                } else {
                    for t in more {
                        if !g.songs.iter().any(|x| x.id == t.id) {
                            g.songs.push(t);
                        }
                    }
                    g.songs_continuation = next_tok;
                }
            }
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    fn load_more_community_playlists(&mut self, token: String, ctx: &egui::Context) {
        if *self.search_playlists_loading_more.lock().unwrap() {
            return;
        }
        *self.search_playlists_loading_more.lock().unwrap() = true;
        let q = self.submitted_query.clone();
        let p = self.player.clone();
        let out = self.search_results.clone();
        let flag = self.search_playlists_loading_more.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            if let Ok((more, next_tok)) = p
                .youtube
                .search_community_playlists_page(&q, Some(&token))
                .await
            {
                let mut g = out.lock().unwrap();
                for cp in more {
                    if !g.playlists.iter().any(|x| x.browse_id == cp.browse_id) {
                        g.playlists.push(cp);
                    }
                }
                g.playlists_continuation = next_tok;
            }
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    // -----------------------------------------------------------------------
    // 3. LIBRARY VIEW (`LibraryView.tsx` + `MOBILE_UI_SPEC.md` §3.4)
    // -----------------------------------------------------------------------

    pub(crate) fn draw_library(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f32,
    ) {
        let lang = snap.settings.language.as_str();
        let offline_only = self.player.offline_only();
        let all_songs = collect_library_songs(snap, offline_only, &self.player);
        let local_cnt = all_songs
            .iter()
            .filter(|t| t.is_local.unwrap_or(false))
            .count();
        let total_dur_secs: u64 = all_songs
            .iter()
            .map(|t| t.duration.max(0.0) as u64)
            .sum();

        egui::ScrollArea::vertical()
            .id_salt("mobile_library_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(insets.top + 8.0);
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 0))
                    .show(ui, |ui| {
                        // 1) Header + 3 clean right circular action buttons (matching React 1:1)
                        ui.horizontal(|ui| {
                            ui.label(bold_text(i18n::tr(lang, "Library"), 28.0, pal.text_primary));
                            if offline_only
                                && micro_chip(ui, i18n::tr(lang, "OFFLINE"), true, pal).clicked()
                            {
                                self.player.set_offline_only(false);
                                self.show_toast("Offline Mode turned off", now_s as f64);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if icon_circle_btn(
                                    ui,
                                    "lib_new_pl",
                                    Icon::Plus,
                                    38.0,
                                    18.0,
                                    pal.card,
                                    pal.text_primary,
                                )
                                .clicked()
                                {
                                    self.open_create_playlist_sheet();
                                }
                                if icon_circle_btn(
                                    ui,
                                    "lib_import_audio",
                                    Icon::FolderPlus,
                                    38.0,
                                    18.0,
                                    pal.card,
                                    pal.text_primary,
                                )
                                .clicked()
                                {
                                    self.platform.pick_audio_files(true);
                                }
                                if icon_circle_btn(
                                    ui,
                                    "lib_import_pl",
                                    Icon::Upload,
                                    38.0,
                                    18.0,
                                    pal.card,
                                    pal.text_primary,
                                )
                                .clicked()
                                {
                                    self.open_import_playlist_sheet();
                                }
                            });
                        });
                        ui.add_space(12.0);

                        // 2) Crisp 6 Sub-Tabs fitting cleanly inside 376dp with ZERO horizontal clipping!
                        let tabs: [(LibraryTab, &str); 6] = [
                            (LibraryTab::Songs, i18n::tr(lang, "Songs")),
                            (LibraryTab::Playlists, i18n::tr(lang, "Playlists")),
                            (LibraryTab::Albums, i18n::tr(lang, "Albums")),
                            (LibraryTab::Artists, i18n::tr(lang, "Artists")),
                            (LibraryTab::History, i18n::tr(lang, "History")),
                            (LibraryTab::Discover, i18n::tr(lang, "Discover")),
                        ];
                        egui::ScrollArea::horizontal()
                            .id_salt("lib_tabs_strip")
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .show_row(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    for (tb, lbl) in tabs {
                                        let active = self.lib_tab == tb;
                                        let col = if active {
                                            pal.text_primary
                                        } else {
                                            pal.text_secondary
                                        };
                                        let txt = if active {
                                            bold_text(lbl, 14.0, col)
                                        } else {
                                            RichText::new(lbl).size(14.0).color(col)
                                        };
                                        let resp = ui.add(
                                            egui::Button::new(txt)
                                                .frame(false)
                                                .min_size(Vec2::new(0.0, 34.0)),
                                        );
                                        if active {
                                            let r = resp.rect;
                                            ui.painter().rect_filled(
                                                Rect::from_min_max(
                                                    Pos2::new(r.left() + 2.0, r.bottom() - 2.5),
                                                    Pos2::new(r.right() - 2.0, r.bottom()),
                                                ),
                                                CornerRadius::same(1),
                                                pal.highlight,
                                            );
                                        }
                                        if resp.clicked() {
                                            self.lib_tab = tb;
                                        }
                                    }
                                });
                            });
                        let sep_r =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover()).0;
                        ui.painter().rect_filled(sep_r, CornerRadius::ZERO, with_alpha(pal.border, 150));
                        ui.add_space(10.0);

                        // 3) Clean React-exact Meta & Action Toolbar ("4 items  ↓Z" on left, Download + Search toggle on right)
                        if self.lib_tab != LibraryTab::Discover {
                            let item_count = match self.lib_tab {
                                LibraryTab::Playlists => 4 + snap.playlists.len(),
                                LibraryTab::Songs => all_songs.len(),
                                LibraryTab::Albums => all_songs
                                    .iter()
                                    .map(|t| t.album.trim())
                                    .filter(|a| !a.is_empty() && *a != "Unknown Album" && *a != "YouTube Music")
                                    .collect::<HashSet<_>>()
                                    .len(),
                                LibraryTab::Artists => all_songs
                                    .iter()
                                    .map(|t| t.artist.trim())
                                    .filter(|a| !a.is_empty() && *a != "Unknown Artist")
                                    .collect::<HashSet<_>>()
                                    .len(),
                                LibraryTab::History => snap.recently_played.len(),
                                LibraryTab::Discover => 0,
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{item_count} {}",
                                        if item_count == 1 { "item" } else { "items" }
                                    ))
                                    .size(13.0)
                                    .color(pal.text_secondary),
                                );
                                if icon_btn(
                                    ui,
                                    "lib_sort_btn",
                                    Icon::SortAZ,
                                    32.0,
                                    16.0,
                                    if self.library_sort != LibrarySort::Default {
                                        pal.highlight
                                    } else {
                                        pal.text_secondary
                                    },
                                    pal.card,
                                )
                                .clicked()
                                {
                                    self.library_sort = match self.library_sort {
                                        LibrarySort::Default => LibrarySort::TitleAZ,
                                        LibrarySort::TitleAZ => LibrarySort::ArtistAZ,
                                        LibrarySort::ArtistAZ => LibrarySort::DurationDesc,
                                        LibrarySort::DurationDesc => LibrarySort::MostPlayed,
                                        LibrarySort::MostPlayed => LibrarySort::Default,
                                    };
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_btn(
                                        ui,
                                        "lib_search_toggle",
                                        Icon::Search,
                                        34.0,
                                        17.0,
                                        if self.lib_search_open || !self.lib_filter.is_empty() {
                                            pal.highlight
                                        } else {
                                            pal.text_secondary
                                        },
                                        pal.card,
                                    )
                                    .clicked()
                                    {
                                        self.lib_search_open = !self.lib_search_open;
                                        if !self.lib_search_open {
                                            self.lib_filter.clear();
                                            self.platform.hide_ime();
                                        }
                                    }
                                    if icon_btn(
                                        ui,
                                        "lib_dl_short",
                                        Icon::Download,
                                        34.0,
                                        17.0,
                                        pal.text_secondary,
                                        pal.card,
                                    )
                                    .clicked()
                                    {
                                        self.open_collection(CollectionKind::Downloads);
                                    }
                                });
                            });
                            if self.lib_search_open {
                                ui.add_space(6.0);
                                let fw = ui.available_width();
                                egui::Frame::NONE
                                    .fill(pal.surface)
                                    .stroke(Stroke::new(1.0_f32, pal.border))
                                    .corner_radius(CornerRadius::same(18))
                                    .inner_margin(egui::Margin::symmetric(12, 6))
                                    .show(ui, |ui| {
                                        ui.set_width((fw - 24.0).max(160.0));
                                        let r = ui.add_sized(
                                            Vec2::new(ui.available_width(), 24.0),
                                            egui::TextEdit::singleline(&mut self.lib_filter).id(egui::Id::new(("mob_te", "ui_views", 23)))
                                                .frame(egui::Frame::NONE)
                                                .hint_text("Filter library...")
                                                .font(egui::FontId::proportional(14.0)),
                                        );
                                        if r.gained_focus() {
                                            self.platform.show_ime("search");
                                        }
                                    });
                            }
                            ui.add_space(12.0);
                        }
                        let _ = (local_cnt, total_dur_secs);

                        // 5) Active Tab Content
                        match self.lib_tab {
                            LibraryTab::Playlists => {
                                self.draw_library_playlists_tab(ui, ctx, snap, pal, lang, now_s);
                            }
                            LibraryTab::Songs => {
                                self.draw_library_songs_tab(
                                    ui, ctx, snap, pal, lang, &all_songs, now_s,
                                );
                            }
                            LibraryTab::Albums => {
                                self.draw_library_albums_tab(ui, ctx, snap, pal, &all_songs);
                            }
                            LibraryTab::Artists => {
                                self.draw_library_artists_tab(ui, ctx, snap, pal, &all_songs, now_s);
                            }
                            LibraryTab::History => {
                                self.draw_library_history_tab(ui, ctx, snap, pal, lang, now_s);
                            }
                            LibraryTab::Discover => {
                                self.draw_library_discover_tab(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    lang,
                                    offline_only,
                                    now_s,
                                );
                            }
                        }

                        // 6) Footer Count Hint
                        ui.add_space(22.0);
                        ui.label(
                            RichText::new(format!(
                                "{} songs saved offline • {} favorites",
                                snap.downloads.len(),
                                snap.favorites.len()
                            ))
                            .size(12.0)
                            .color(pal.text_secondary),
                        );
                        ui.add_space(26.0);
                    });
            });
    }

    fn draw_library_playlists_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        now_s: f32,
    ) {
        let avail_w = ui.available_width().max(240.0);
        let gap = 14.0_f32;
        let col_w = ((avail_w - gap) * 0.5).max(115.0);

        // 4 Built-in 2x2 square cards (proper singular/plural + crisp bold card titles)
        let rec_n = snap.recently_played.len();
        let fav_n = snap.favorites.len();
        let dl_n = snap.downloads.len();
        let built_ins: [(&str, String, Icon, Color32, CollectionKind); 4] = [
            (
                i18n::tr(lang, "Recently Played"),
                format!("{rec_n} {}", if rec_n == 1 { "song" } else { "songs" }),
                Icon::History,
                pal.text_primary,
                CollectionKind::Recent,
            ),
            (
                i18n::tr(lang, "Favorites"),
                format!("{fav_n} {}", if fav_n == 1 { "song" } else { "songs" }),
                Icon::Heart { filled: true },
                pal.highlight,
                CollectionKind::Favorites,
            ),
            (
                "Cached / Offline",
                if snap.offline_bytes > 0 {
                    format!("{dl_n} offline ({})", format_file_size(snap.offline_bytes))
                } else {
                    format!("{dl_n} offline")
                },
                Icon::Plane,
                pal.text_primary,
                CollectionKind::Downloads,
            ),
            (
                i18n::tr(lang, "Downloads"),
                format!("{dl_n} saved"),
                Icon::Download,
                pal.text_primary,
                CollectionKind::Downloads,
            ),
        ];

        for pair in built_ins.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (i, (title, sub, ico, col, kind)) in pair.iter().enumerate() {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(col_w, col_w + 42.0), Sense::hover());
                    let resp = ui.interact(rect, Id::new(("lib_bi", title, i)), Sense::click());
                    let box_r = Rect::from_min_size(rect.left_top(), Vec2::splat(col_w));
                    ui.painter()
                        .rect_filled(box_r, CornerRadius::same(16), pal.card);
                    ui.painter().rect_stroke(
                        box_r,
                        CornerRadius::same(16),
                        Stroke::new(1.0_f32, pal.border),
                        egui::StrokeKind::Inside,
                    );
                    icons::paint(ui.painter(), *ico, box_r.center(), 52.0, *col);
                    paint_single_line_ellipsis(
                        ui.painter(),
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 6.0),
                        col_w - 4.0,
                        title,
                        bold_font(14.5),
                        pal.text_primary,
                    );
                    paint_single_line_ellipsis(
                        ui.painter(),
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 25.0),
                        col_w - 4.0,
                        sub,
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                    if resp.clicked() {
                        self.open_collection(kind.clone());
                    }
                }
            });
            ui.add_space(16.0);
        }

        // YOUR PLAYLISTS (pinned first)
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(bold_text(i18n::tr(lang, "YOUR PLAYLISTS"), 12.5, pal.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if micro_chip(ui, "+ New Playlist", false, pal).clicked() {
                    self.open_create_playlist_sheet();
                }
            });
        });
        ui.add_space(10.0);

        let filt_lo = self.lib_filter.trim().to_ascii_lowercase();
        let mut pls: Vec<_> = snap
            .playlists
            .iter()
            .filter(|p| filt_lo.is_empty() || p.name.to_ascii_lowercase().contains(&filt_lo))
            .cloned()
            .collect();
        pls.sort_by(|a, b| {
            let pa = snap.pinned_playlists.contains(&a.id);
            let pb = snap.pinned_playlists.contains(&b.id);
            pb.cmp(&pa)
                .then_with(|| match self.library_sort {
                    LibrarySort::TitleAZ | LibrarySort::ArtistAZ => {
                        a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())
                    }
                    _ => b.created_at.cmp(&a.created_at),
                })
        });

        if pls.is_empty() {
            ui.label(
                RichText::new("No playlists yet — tap + New Playlist to create one.")
                    .size(13.0)
                    .color(pal.text_secondary),
            );
            return;
        }

        for pair in pls.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for pl in pair {
                    let is_pin = snap.pinned_playlists.contains(&pl.id);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(col_w, col_w + 44.0), Sense::hover());
                    let id = Id::new(("lib_pl_card", &pl.id));
                    let resp = ui.interact(rect, id, Sense::click());
                    let box_r = Rect::from_min_size(rect.left_top(), Vec2::splat(col_w));

                    if let Some(ref custom) = pl.cover_url {
                        let tex = self.cover_if_visible(ui, ctx, box_r, custom);
                        paint_rounded_cover(
                            ui.painter(),
                            box_r,
                            16.0,
                            tex.as_ref().map(|(c, _)| c),
                            pal.card,
                            pal.text_secondary,
                        );
                    } else {
                        let loaded: Vec<Option<CoverArt>> = pl
                            .track_ids
                            .iter()
                            .take(4)
                            .filter_map(|tid| snap.track_store.get(tid))
                            .map(|t| {
                                t.cover_url
                                    .as_deref()
                                    .and_then(|u| self.cover_if_visible(ui, ctx, box_r, u))
                                    .map(|(c, _)| c)
                            })
                            .collect();
                        let refs: Vec<Option<&CoverArt>> =
                            loaded.iter().map(|c| c.as_ref()).collect();
                        paint_collage_2x2(ui.painter(), box_r, 16.0, &refs, pal);
                    }

                    if is_pin {
                        let badge = Rect::from_min_size(
                            box_r.left_top() + Vec2::new(8.0, 8.0),
                            Vec2::new(50.0, 22.0),
                        );
                        ui.painter().rect_filled(
                            badge,
                            CornerRadius::same(11),
                            Color32::from_black_alpha(180),
                        );
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            "★ Pin",
                            egui::FontId::proportional(10.5),
                            pal.highlight,
                        );
                    }

                    ui.painter().text(
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 14.0),
                        egui::Align2::LEFT_CENTER,
                        truncate_chars(&pl.name, 20),
                        egui::FontId::proportional(14.5),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 32.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{} songs", pl.track_ids.len()),
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );

                    let lp = self.long_press.check(ctx, id, &resp, now_s as f64);
                    if lp {
                        self.platform.haptic("heavy");
                        self.open_playlist_menu(pl.id.clone());
                    } else if resp.clicked() && !self.long_press.just_fired(id) {
                        self.open_playlist_collection(&pl.id);
                    }
                }
            });
            ui.add_space(16.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_library_songs_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        all_songs: &[Track],
        now_s: f32,
    ) {
        let mut list = filter_tracks_by_query(all_songs, &self.lib_filter);
        sort_library_tracks(&mut list, self.library_sort, &snap.play_counts);

        ui.horizontal(|ui| {
            if accent_circle_btn(ui, "lib_songs_play", Icon::Play, 44.0, pal).clicked()
                && !list.is_empty()
            {
                self.platform.request_audio_focus();
                self.player.play_queue(list.clone(), 0);
            }
            if pill_btn(ui, i18n::tr(lang, "Shuffle"), snap.is_shuffle, pal).clicked()
                && !list.is_empty()
            {
                if !snap.is_shuffle {
                    self.player.toggle_shuffle();
                }
                self.platform.request_audio_focus();
                self.player.play_queue(list.clone(), 0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} items", list.len()))
                        .size(12.5)
                        .color(pal.text_secondary),
                );
            });
        });
        ui.add_space(10.0);

        // 5 Sort pills: Added / Title / Artist / Length / Plays
        egui::ScrollArea::horizontal()
            .id_salt("lib_songs_sort_pills")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    let sorts = [
                        (LibrarySort::Default, "Added"),
                        (LibrarySort::TitleAZ, "Title"),
                        (LibrarySort::ArtistAZ, "Artist"),
                        (LibrarySort::DurationDesc, "Length"),
                        (LibrarySort::MostPlayed, "Plays"),
                    ];
                    for (s, lbl) in sorts {
                        if micro_chip(ui, lbl, self.library_sort == s, pal).clicked() {
                            self.library_sort = s;
                        }
                    }
                });
            });
        ui.add_space(8.0);

        if list.is_empty() {
            ui.label(
                RichText::new("No songs match your filter.").color(pal.text_secondary),
            );
            return;
        }
        for (idx, trk) in list.iter().enumerate() {
            self.draw_mobile_track_row(
                ui,
                ctx,
                snap,
                pal,
                now_s,
                "library_songs",
                trk,
                &list,
                idx,
                None,
            );
        }
    }

    fn draw_library_albums_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        all_songs: &[Track],
    ) {
        let filt_lo = self.lib_filter.trim().to_ascii_lowercase();
        let mut by_alb: BTreeMap<String, (String, Option<String>, usize)> = BTreeMap::new();
        for t in all_songs {
            let alb = t.album.trim();
            if alb.is_empty() || alb == "Unknown Album" || alb == "YouTube Music" {
                continue;
            }
            if !filt_lo.is_empty()
                && !alb.to_ascii_lowercase().contains(&filt_lo)
                && !t.artist.to_ascii_lowercase().contains(&filt_lo)
            {
                continue;
            }
            let e = by_alb
                .entry(alb.to_string())
                .or_insert_with(|| (t.artist.clone(), t.cover_url.clone(), 0));
            if e.1.is_none() {
                e.1 = t.cover_url.clone();
            }
            e.2 += 1;
        }
        let albums: Vec<_> = by_alb.into_iter().collect();
        if albums.is_empty() {
            ui.label(RichText::new("No albums in your library yet.").color(pal.text_secondary));
            return;
        }

        let avail_w = ui.available_width().max(240.0);
        let gap = 14.0_f32;
        let col_w = ((avail_w - gap) * 0.5).max(115.0);
        for pair in albums.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (alb, (artist, cover, cnt)) in pair {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(col_w, col_w + 44.0), Sense::hover());
                    let resp = ui.interact(rect, Id::new(("lib_alb", alb)), Sense::click());
                    let box_r = Rect::from_min_size(rect.left_top(), Vec2::splat(col_w));
                    let tex = cover
                        .as_deref()
                        .and_then(|u| self.cover_if_visible(ui, ctx, box_r, u));
                    paint_rounded_cover(
                        ui.painter(),
                        box_r,
                        16.0,
                        tex.as_ref().map(|(c, _)| c),
                        pal.card,
                        pal.text_secondary,
                    );
                    ui.painter().text(
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 14.0),
                        egui::Align2::LEFT_CENTER,
                        truncate_chars(alb, 20),
                        egui::FontId::proportional(14.0),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(rect.left() + 2.0, box_r.bottom() + 32.0),
                        egui::Align2::LEFT_CENTER,
                        truncate_chars(&format!("{artist} · {cnt} songs"), 24),
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                    if resp.clicked() {
                        self.open_album_collection(alb, snap);
                    }
                }
            });
            ui.add_space(16.0);
        }
    }

    fn draw_library_artists_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        all_songs: &[Track],
        now_s: f32,
    ) {
        let filt_lo = self.lib_filter.trim().to_ascii_lowercase();
        let hidden: HashSet<String> = snap
            .hidden_artists
            .iter()
            .map(|h| h.to_ascii_lowercase())
            .collect();
        let followed: HashSet<String> = snap
            .followed_artists
            .iter()
            .map(|f| f.name.to_ascii_lowercase())
            .collect();

        let mut by_art: BTreeMap<String, (Option<String>, usize)> = BTreeMap::new();
        for t in all_songs {
            let a = t.artist.trim();
            if a.is_empty() || a == "Unknown Artist" || hidden.contains(&a.to_ascii_lowercase()) {
                continue;
            }
            if !filt_lo.is_empty() && !a.to_ascii_lowercase().contains(&filt_lo) {
                continue;
            }
            let e = by_art
                .entry(a.to_string())
                .or_insert_with(|| (t.cover_url.clone(), 0));
            if e.0.is_none() {
                e.0 = t.cover_url.clone();
            }
            e.1 += 1;
        }
        let mut artists: Vec<_> = by_art.into_iter().collect();
        artists.sort_by(|a, b| {
            let fa = followed.contains(&a.0.to_ascii_lowercase());
            let fb = followed.contains(&b.0.to_ascii_lowercase());
            fb.cmp(&fa).then_with(|| b.1 .1.cmp(&a.1 .1))
        });

        if artists.is_empty() {
            ui.label(RichText::new("No artists in your library yet.").color(pal.text_secondary));
            return;
        }

        let avail_w = ui.available_width().max(240.0);
        let gap = 14.0_f32;
        let col_w = ((avail_w - gap) * 0.5).max(120.0);
        let diam = (col_w - 18.0).clamp(96.0, 128.0);
        for pair in artists.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (name, (cover, cnt)) in pair {
                    let is_fol = followed.contains(&name.to_ascii_lowercase());
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(col_w, diam + 46.0), Sense::hover());
                    let art_r = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.top() + diam * 0.5),
                        Vec2::splat(diam),
                    );
                    let hide_r = Rect::from_center_size(
                        Pos2::new(art_r.right() - 10.0, art_r.top() + 12.0),
                        Vec2::splat(28.0),
                    );
                    let hide_resp = ui.interact(
                        hide_r.expand(6.0),
                        Id::new(("lib_art_hide", name)),
                        Sense::click(),
                    );
                    let card_resp =
                        ui.interact(rect, Id::new(("lib_art_open", name)), Sense::click());

                    let tex = cover
                        .as_deref()
                        .and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
                    paint_rounded_cover(
                        ui.painter(),
                        art_r,
                        diam * 0.5,
                        tex.as_ref().map(|(c, _)| c),
                        pal.card,
                        pal.text_secondary,
                    );
                    if is_fol {
                        let star_c = Pos2::new(art_r.left() + 12.0, art_r.top() + 12.0);
                        ui.painter()
                            .circle_filled(star_c, 11.0, Color32::from_black_alpha(180));
                        ui.painter().text(
                            star_c,
                            egui::Align2::CENTER_CENTER,
                            "★",
                            egui::FontId::proportional(11.0),
                            pal.highlight,
                        );
                    }
                    // Hide artist button
                    ui.painter().circle_filled(hide_r.center(), 14.0, pal.card);
                    ui.painter().circle_stroke(
                        hide_r.center(),
                        14.0,
                        Stroke::new(1.0_f32, pal.border),
                    );
                    icons::paint(
                        ui.painter(),
                        Icon::Close,
                        hide_r.center(),
                        12.0,
                        pal.text_secondary,
                    );

                    ui.painter().text(
                        Pos2::new(rect.center().x, art_r.bottom() + 15.0),
                        egui::Align2::CENTER_CENTER,
                        truncate_chars(name, 18),
                        egui::FontId::proportional(14.0),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(rect.center().x, art_r.bottom() + 33.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{cnt} songs"),
                        egui::FontId::proportional(12.0),
                        pal.text_secondary,
                    );

                    if hide_resp.clicked() {
                        self.player.hide_artist(name);
                        self.show_toast(
                            format!("Hidden {name} (restore in Settings > Content)"),
                            now_s as f64,
                        );
                    } else if card_resp.clicked() {
                        self.open_artist(name, ctx);
                    }
                }
            });
            ui.add_space(16.0);
        }
    }

    fn draw_library_history_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        now_s: f32,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Play History Timeline")
                    .strong()
                    .size(18.0)
                    .color(pal.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if micro_chip(ui, "Clear History", false, pal).clicked() {
                    self.player.clear_play_history();
                    self.show_toast("Play history cleared", now_s as f64);
                }
            });
        });
        ui.add_space(10.0);

        let (today, yesterday, earlier) = self.player.play_history_grouped();
        let filt_lo = self.lib_filter.trim().to_ascii_lowercase();
        let filter_entries = |v: Vec<PlayHistoryEntry>| -> Vec<PlayHistoryEntry> {
            if filt_lo.is_empty() {
                v
            } else {
                v.into_iter()
                    .filter(|e| {
                        e.title.to_ascii_lowercase().contains(&filt_lo)
                            || e.artist.to_ascii_lowercase().contains(&filt_lo)
                    })
                    .collect()
            }
        };
        let resolve_entry_track = |e: &PlayHistoryEntry| -> Track {
            if let Some(t) = snap.track_store.get(&e.song_id) {
                return t.clone();
            }
            let yt_id = e.song_id.strip_prefix("yt-").map(str::to_string);
            Track {
                id: e.song_id.clone(),
                title: e.title.clone(),
                artist: e.artist.clone(),
                album: "YouTube Music".into(),
                duration: e.duration,
                url: String::new(),
                cover_url: e.thumbnail.clone(),
                is_local: Some(yt_id.is_none()),
                is_you_tube: Some(yt_id.is_some()),
                youtube_id: yt_id,
                genre: None,
                added_at: e.played_at_secs.saturating_mul(1000),
            }
        };
        let buckets: [(&str, u8, Vec<PlayHistoryEntry>); 3] = [
            (i18n::tr(lang, "Today"), 0, filter_entries(today)),
            (i18n::tr(lang, "Yesterday"), 1, filter_entries(yesterday)),
            (i18n::tr(lang, "Earlier"), 2, filter_entries(earlier)),
        ];

        if buckets.iter().all(|(_, _, v)| v.is_empty()) {
            ui.label(
                RichText::new("No play history yet. Songs you listen to will appear here.")
                    .color(pal.text_secondary),
            );
            return;
        }

        let now_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let utc_off = local_utc_offset_secs();
        let cur_id = snap.current_track.as_ref().map(|t| t.id.as_str());

        for (title, bucket_idx, entries) in &buckets {
            if entries.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_r.center(), 3.5, pal.highlight);
                ui.label(
                    RichText::new(*title)
                        .strong()
                        .size(15.0)
                        .color(pal.text_primary),
                );
                ui.label(
                    RichText::new(format!("· {}", entries.len()))
                        .size(12.5)
                        .color(pal.text_secondary),
                );
            });
            ui.add_space(6.0);

            let tracks: Vec<Track> = entries.iter().map(resolve_entry_track).collect();
            for (idx, entry) in entries.iter().enumerate() {
                let trk = &tracks[idx];
                let ts_str =
                    format_history_timestamp(entry.played_at_secs, now_epoch, utc_off, *bucket_idx);
                let w = ui.available_width().max(220.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
                let more_r = Rect::from_center_size(
                    Pos2::new(rect.right() - 18.0, rect.center().y),
                    Vec2::splat(36.0),
                );
                let more_resp = ui.interact(
                    more_r,
                    Id::new(("hist_more", bucket_idx, idx, &entry.song_id)),
                    Sense::click(),
                );
                let row_r = Rect::from_min_max(
                    rect.left_top(),
                    Pos2::new(more_r.left() - 2.0, rect.bottom()),
                );
                let row_id = Id::new(("hist_row", bucket_idx, idx, &entry.song_id));
                let row_resp = ui.interact(row_r, row_id, Sense::click());
                if row_resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(10),
                        with_alpha(pal.card, 180),
                    );
                }

                let art_r = Rect::from_min_size(
                    Pos2::new(rect.left() + 2.0, rect.center().y - 22.0),
                    Vec2::splat(44.0),
                );
                let tex = trk
                    .cover_url
                    .as_deref()
                    .or(entry.thumbnail.as_deref())
                    .and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
                paint_rounded_cover(
                    ui.painter(),
                    art_r,
                    8.0,
                    tex.as_ref().map(|(c, _)| c),
                    pal.card,
                    pal.text_secondary,
                );
                let pill_w = paint_small_pill(
                    ui.painter(),
                    Pos2::new(more_r.left() - 6.0, rect.center().y),
                    &ts_str,
                    with_alpha(pal.card, 210),
                    with_alpha(pal.border, 150),
                    pal.text_secondary,
                );
                let tx = art_r.right() + 10.0;
                let tw = (more_r.left() - pill_w - 14.0 - tx).max(50.0);
                let is_cur = cur_id == Some(entry.song_id.as_str());
                let t_col = if is_cur {
                    pal.highlight
                } else {
                    pal.text_primary
                };
                let tg = ui.painter().layout(
                    entry.title.clone(),
                    egui::FontId::proportional(14.5),
                    t_col,
                    tw,
                );
                let ag = ui.painter().layout(
                    entry.artist.clone(),
                    egui::FontId::proportional(12.0),
                    pal.text_secondary,
                    tw,
                );
                ui.painter()
                    .with_clip_rect(Rect::from_min_size(
                        Pos2::new(tx, rect.center().y - 18.0),
                        Vec2::new(tw, 19.0),
                    ))
                    .galley(Pos2::new(tx, rect.center().y - 18.0), tg, t_col);
                ui.painter()
                    .with_clip_rect(Rect::from_min_size(
                        Pos2::new(tx, rect.center().y + 2.0),
                        Vec2::new(tw, 17.0),
                    ))
                    .galley(Pos2::new(tx, rect.center().y + 2.0), ag, pal.text_secondary);
                icons::paint(
                    ui.painter(),
                    Icon::MoreVertical,
                    more_r.center(),
                    17.0,
                    pal.text_secondary,
                );

                let lp = self.long_press.check(ctx, row_id, &row_resp, now_s as f64);
                if more_resp.clicked() {
                    self.open_track_options(trk.clone(), None, false);
                } else if lp {
                    self.platform.haptic("heavy");
                    self.open_context_sheet(ContextTarget::Track {
                        track: trk.clone(),
                        list: tracks.clone(),
                        idx,
                        playlist_id: None,
                    });
                } else if row_resp.clicked() && !self.long_press.just_fired(row_id) {
                    self.platform.request_audio_focus();
                    self.player.play_queue(tracks.clone(), idx);
                }
            }
            ui.add_space(16.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_library_discover_tab(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        lang: &str,
        offline_only: bool,
        now_s: f32,
    ) {
        if offline_only {
            egui::Frame::NONE
                .fill(pal.card)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Discover needs an internet connection.")
                            .size(14.0)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(10.0);
                    if pill_btn(ui, "Go Online", true, pal).clicked() {
                        self.player.set_offline_only(false);
                        self.load_discover_genre(self.discover_query_idx, false, ctx);
                    }
                });
            return;
        }

        // Genre chips
        let mut pick_genre: Option<usize> = None;
        egui::ScrollArea::horizontal()
            .id_salt("lib_discover_genres")
            .show_row(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, (label, _)) in DISCOVER_GENRES.iter().enumerate() {
                        if pill_btn(ui, label, self.discover_query_idx == i, pal).clicked() {
                            pick_genre = Some(i);
                        }
                    }
                });
            });
        if let Some(gi) = pick_genre {
            self.discover_query_idx = gi;
            self.load_discover_genre(gi, false, ctx);
        }
        ui.add_space(12.0);

        let tracks = self.discover_tracks.lock().unwrap().clone();
        let loading = *self.discover_loading.lock().unwrap();
        if tracks.is_empty() && !loading {
            self.load_discover_genre(self.discover_query_idx, false, ctx);
        }

        if loading && tracks.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.spinner();
            });
            return;
        }

        for (idx, trk) in tracks.iter().enumerate() {
            self.draw_mobile_track_row(
                ui,
                ctx,
                snap,
                pal,
                now_s,
                "discover",
                trk,
                &tracks,
                idx,
                None,
            );
        }
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            if loading {
                ui.spinner();
            } else if pill_btn(ui, i18n::tr(lang, "Load more songs"), false, pal).clicked() {
                let next_i = (self.discover_query_idx + 1) % DISCOVER_GENRES.len();
                self.discover_query_idx = next_i;
                self.load_discover_genre(next_i, true, ctx);
            }
        });
    }

    fn load_discover_genre(&mut self, genre_idx: usize, append: bool, ctx: &egui::Context) {
        if *self.discover_loading.lock().unwrap() {
            return;
        }
        *self.discover_loading.lock().unwrap() = true;
        let query = DISCOVER_GENRES
            .get(genre_idx)
            .map(|(_, q)| *q)
            .unwrap_or("top hits music")
            .to_string();
        let p = self.player.clone();
        let out = self.discover_tracks.clone();
        let flag = self.discover_loading.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let list = p.youtube.search_songs(&query).await;
            {
                let mut g = out.lock().unwrap();
                if append {
                    for t in list {
                        if !g.iter().any(|x| x.id == t.id) {
                            g.push(t);
                        }
                    }
                } else {
                    *g = list;
                }
            }
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    // -----------------------------------------------------------------------
    // 4. COLLECTION VIEW: PlaylistDetailView / LikedMusicView / DownloadsView
    //    / Album / Recent / Mix / Remote (`MOBILE_UI_SPEC.md` §3.5 & §3.7)
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_collection_view(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f32,
        kind: &CollectionKind,
    ) {
        let lang = snap.settings.language.as_str();
        let offline_only = self.player.offline_only();

        // Resolve title, subtitle, description, raw tracks, hero cover, custom playlist id
        let (title, subtitle, description, raw_list, custom_pid, hero_cover_url, is_playlist_hero): (
            String,
            String,
            Option<String>,
            Vec<Track>,
            Option<String>,
            Option<String>,
            bool,
        ) = match kind {
            CollectionKind::Favorites => {
                let list: Vec<Track> = snap
                    .favorites
                    .iter()
                    .filter_map(|id| snap.track_store.get(id).cloned())
                    .collect();
                (
                    "Liked Music".into(),
                    "PLAYLIST".into(),
                    None,
                    list,
                    None,
                    None,
                    true,
                )
            }
            CollectionKind::Downloads => {
                let list: Vec<Track> = snap
                    .downloads
                    .iter()
                    .filter_map(|id| snap.track_store.get(id).cloned())
                    .collect();
                (
                    i18n::tr(lang, "Downloads").into(),
                    "PLAYLIST".into(),
                    None,
                    list,
                    None,
                    None,
                    true,
                )
            }
            CollectionKind::Recent => (
                i18n::tr(lang, "Recently Played").into(),
                "HISTORY".into(),
                None,
                snap.recently_played.clone(),
                None,
                snap.recently_played.first().and_then(|t| t.cover_url.clone()),
                false,
            ),
            CollectionKind::Playlist(pid) => {
                if let Some(pl) = snap.playlists.iter().find(|p| &p.id == pid) {
                    let list: Vec<Track> = pl
                        .track_ids
                        .iter()
                        .filter_map(|id| snap.track_store.get(id).cloned())
                        .collect();
                    let cov = pl
                        .cover_url
                        .clone()
                        .or_else(|| list.first().and_then(|t| t.cover_url.clone()));
                    (
                        pl.name.clone(),
                        "PLAYLIST".into(),
                        pl.description.clone(),
                        list,
                        Some(pid.clone()),
                        cov,
                        false,
                    )
                } else {
                    self.pop_detail_route();
                    return;
                }
            }
            CollectionKind::Album(alb) => {
                let list: Vec<Track> = collect_library_songs(snap, false, &self.player)
                    .into_iter()
                    .filter(|t| t.album == *alb)
                    .collect();
                let artist = list
                    .first()
                    .map(|t| t.artist.clone())
                    .unwrap_or_else(|| "Album".into());
                let cov = list.first().and_then(|t| t.cover_url.clone());
                (alb.clone(), format!("ALBUM · {artist}"), None, list, None, cov, false)
            }
            CollectionKind::ArtistLocal(artist) => {
                let list: Vec<Track> = collect_library_songs(snap, false, &self.player)
                    .into_iter()
                    .filter(|t| t.artist.eq_ignore_ascii_case(artist))
                    .collect();
                let cov = list.first().and_then(|t| t.cover_url.clone());
                (
                    artist.clone(),
                    "LIBRARY SONGS".into(),
                    None,
                    list,
                    None,
                    cov,
                    false,
                )
            }
            CollectionKind::Remote {
                title,
                subtitle,
                browse_id,
            } => {
                let list = self
                    .remote_tracks
                    .lock()
                    .unwrap()
                    .get(browse_id)
                    .cloned()
                    .unwrap_or_default();
                let cov = list.first().and_then(|t| t.cover_url.clone());
                (
                    title.clone(),
                    subtitle.to_uppercase(),
                    None,
                    list,
                    None,
                    cov,
                    false,
                )
            }
            CollectionKind::Mix {
                title,
                subtitle,
                tracks,
            } => {
                let cov = tracks.first().and_then(|t| t.cover_url.clone());
                (
                    title.clone(),
                    subtitle.clone(),
                    None,
                    tracks.clone(),
                    None,
                    cov,
                    false,
                )
            }
        };

        // Trigger auto-fetch suggestions for custom/remote playlists
        if let Some(ref pid) = custom_pid {
            self.maybe_auto_fetch_playlist_suggestions(pid, &raw_list, ctx);
        } else if let CollectionKind::Remote { browse_id, .. } = kind {
            if !raw_list.is_empty() {
                self.maybe_auto_fetch_playlist_suggestions(browse_id, &raw_list, ctx);
            }
        }

        let scope_name = match kind {
            CollectionKind::Favorites => "favorites",
            CollectionKind::Downloads => "downloads",
            CollectionKind::Playlist(_) => "playlist",
            _ => "collection",
        };

        let mut list = filter_tracks_by_query(&raw_list, &self.coll_filter);
        self.coll_sort.apply(&mut list);

        let all_in_lib = !raw_list.is_empty()
            && raw_list
                .iter()
                .all(|t| snap.track_store.contains_key(&t.id));
        let (ready_offline, offline_bytes) = self.player.collection_offline_summary(&raw_list);
        let all_downloaded = !raw_list.is_empty() && ready_offline >= raw_list.len();
        let total_dur_secs: u64 = raw_list.iter().map(|t| t.duration.max(0.0) as u64).sum();

        egui::ScrollArea::vertical()
            .id_salt(("mobile_coll_scroll", &title))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width().max(260.0);

                // 1) HERO (Variant A: PlaylistHero vs Variant B: Cover Hero)
                let hero_h = if is_playlist_hero {
                    246.0 + insets.top
                } else {
                    268.0 + insets.top
                };
                let (hero_r, _) =
                    ui.allocate_exact_size(Vec2::new(full_w, hero_h), Sense::hover());

                let hero_art = hero_cover_url
                    .as_deref()
                    .and_then(|u| self.covers.get_large(ctx, u));

                if is_playlist_hero {
                    let mut fade = egui::Mesh::default();
                    for (pos, color) in [
                        (hero_r.left_top(), Color32::from_rgb(106, 60, 196)),
                        (hero_r.right_top(), Color32::from_rgb(186, 48, 152)),
                        (hero_r.right_bottom(), pal.primary),
                        (hero_r.left_bottom(), pal.primary),
                    ] {
                        fade.colored_vertex(pos, color);
                    }
                    fade.add_triangle(0, 1, 2);
                    fade.add_triangle(0, 2, 3);
                    ui.painter().add(fade);
                    paint_hero_eighth_note(
                        ui.painter(),
                        Pos2::new(hero_r.center().x, hero_r.top() + insets.top + 124.0),
                        116.0,
                    );
                } else {
                    let top_col = hero_art
                        .as_ref()
                        .map(|(_, a)| blend(a.dark, a.rgb, 0.22))
                        .unwrap_or_else(|| blend(pal.card, pal.highlight, 0.16));
                    paint_vertical_gradient(ui.painter(), hero_r, top_col, pal.primary);
                    if let Some((ref tex, _)) = hero_art {
                        let clipped = ui.painter().with_clip_rect(hero_r);
                        let bg_img = Rect::from_center_size(hero_r.center(), hero_r.size() * 1.25);
                        clipped.image(
                            tex.small.id(),
                            bg_img,
                            crate::ui_widgets_mobile::cover_uv(tex.small.size_vec2(), bg_img.size(), 0.5),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 58),
                        );
                        paint_vertical_gradient(
                            &clipped,
                            hero_r,
                            Color32::from_black_alpha(65),
                            pal.primary,
                        );
                    }

                    // Centered 144x144 rounded-16 cover card
                    let art_box = Rect::from_center_size(
                        Pos2::new(hero_r.center().x, hero_r.top() + insets.top + 148.0),
                        Vec2::splat(144.0),
                    );
                    ui.painter().rect_filled(
                        art_box.translate(Vec2::new(0.0, 8.0)),
                        CornerRadius::same(16),
                        Color32::from_black_alpha(120),
                    );
                    let custom_has_url = custom_pid.as_ref().is_some_and(|pid| {
                        snap.playlists
                            .iter()
                            .find(|p| &p.id == pid)
                            .and_then(|p| p.cover_url.as_ref())
                            .is_some()
                    });
                    if !custom_has_url && raw_list.len() >= 4 {
                        let loaded: Vec<Option<CoverArt>> = raw_list
                            .iter()
                            .take(4)
                            .map(|t| {
                                t.cover_url
                                    .as_deref()
                                    .and_then(|u| self.covers.get(ctx, u))
                                    .map(|(c, _)| c)
                            })
                            .collect();
                        let refs: Vec<Option<&CoverArt>> =
                            loaded.iter().map(|c| c.as_ref()).collect();
                        paint_collage_2x2(ui.painter(), art_box, 16.0, &refs, pal);
                    } else {
                        paint_rounded_cover(
                            ui.painter(),
                            art_box,
                            16.0,
                            hero_art.as_ref().map(|(c, _)| c),
                            pal.card,
                            pal.text_secondary,
                        );
                    }
                    ui.painter().rect_stroke(
                        art_box,
                        CornerRadius::same(16),
                        Stroke::new(1.0_f32, Color32::from_white_alpha(28)),
                        egui::StrokeKind::Inside,
                    );
                    if let Some(ref pid) = custom_pid {
                        let art_resp =
                            ui.interact(art_box, Id::new(("pl_pick_cov", pid)), Sense::click());
                        if art_resp.clicked() {
                            self.platform.pick_image("playlist_cover", pid);
                        }
                    }
                }

                // Floating Top Bar over Hero (Back + right cluster)
                let top_y = hero_r.top() + insets.top + 28.0;
                let back_c = Pos2::new(hero_r.left() + 34.0, top_y);
                let back_r = Rect::from_center_size(back_c, Vec2::splat(44.0));
                let back_resp = ui.interact(back_r, Id::new("coll_back_btn"), Sense::click());
                ui.painter()
                    .circle_filled(back_c, 20.0, Color32::from_black_alpha(125));
                icons::paint(ui.painter(), Icon::ChevronLeft, back_c, 20.0, Color32::WHITE);
                if back_resp.clicked() {
                    self.pop_detail_route();
                }

                // Right cluster buttons on Hero
                let mut rx = hero_r.right() - 34.0;
                if let Some(ref pid) = custom_pid {
                    // MoreVertical
                    let r_more = Rect::from_center_size(Pos2::new(rx, top_y), Vec2::splat(42.0));
                    ui.painter()
                        .circle_filled(r_more.center(), 19.0, Color32::from_black_alpha(125));
                    icons::paint(
                        ui.painter(),
                        Icon::MoreVertical,
                        r_more.center(),
                        18.0,
                        Color32::WHITE,
                    );
                    if ui
                        .interact(r_more, Id::new(("pl_hero_more", pid)), Sense::click())
                        .clicked()
                    {
                        self.open_playlist_menu(pid.clone());
                    }
                    rx -= 46.0;

                    // Delete
                    let r_del = Rect::from_center_size(Pos2::new(rx, top_y), Vec2::splat(42.0));
                    ui.painter()
                        .circle_filled(r_del.center(), 19.0, Color32::from_black_alpha(125));
                    icons::paint(
                        ui.painter(),
                        Icon::Trash,
                        r_del.center(),
                        17.0,
                        Color32::from_rgb(248, 113, 113),
                    );
                    if ui
                        .interact(r_del, Id::new(("pl_hero_del", pid)), Sense::click())
                        .clicked()
                    {
                        self.player.delete_playlist(pid);
                        self.close_if_deleted_playlist(pid);
                        self.show_toast(format!("Deleted \"{title}\""), now_s as f64);
                        return;
                    }
                    rx -= 46.0;

                    // Rename
                    let r_ed = Rect::from_center_size(Pos2::new(rx, top_y), Vec2::splat(42.0));
                    ui.painter()
                        .circle_filled(r_ed.center(), 19.0, Color32::from_black_alpha(125));
                    icons::paint(
                        ui.painter(),
                        Icon::Edit,
                        r_ed.center(),
                        17.0,
                        Color32::WHITE,
                    );
                    if ui
                        .interact(r_ed, Id::new(("pl_hero_edit", pid)), Sense::click())
                        .clicked()
                    {
                        self.open_rename_playlist_sheet(pid.clone(), title.clone());
                    }
                } else if matches!(kind, CollectionKind::Mix { .. } | CollectionKind::Remote { .. })
                    && !raw_list.is_empty()
                {
                    let save_r = Rect::from_min_max(
                        Pos2::new(hero_r.right() - 134.0, top_y - 17.0),
                        Pos2::new(hero_r.right() - 16.0, top_y + 17.0),
                    );
                    ui.painter().rect_filled(
                        save_r,
                        CornerRadius::same(17),
                        Color32::from_black_alpha(150),
                    );
                    ui.painter().text(
                        save_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "+ Save Playlist",
                        egui::FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                    if ui
                        .interact(save_r, Id::new(("coll_save_mix", &title)), Sense::click())
                        .clicked()
                    {
                        self.player
                            .save_mix_as_playlist(&title, &subtitle, raw_list.clone());
                        self.show_toast(format!("Saved \"{title}\" to Playlists"), now_s as f64);
                    }
                } else if matches!(kind, CollectionKind::Recent) && !raw_list.is_empty() {
                    let clr_r = Rect::from_min_max(
                        Pos2::new(hero_r.right() - 120.0, top_y - 17.0),
                        Pos2::new(hero_r.right() - 16.0, top_y + 17.0),
                    );
                    ui.painter().rect_filled(
                        clr_r,
                        CornerRadius::same(17),
                        Color32::from_black_alpha(150),
                    );
                    ui.painter().text(
                        clr_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Clear History",
                        egui::FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                    if ui
                        .interact(clr_r, Id::new("coll_clear_recent"), Sense::click())
                        .clicked()
                    {
                        self.player.clear_recently_played();
                        self.show_toast("Cleared recently played", now_s as f64);
                    }
                }

                // Body content with 18dp horizontal padding
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 0))
                    .show(ui, |ui| {
                        // 2) 5-Button Playback Action Bar (spec §3.5)
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let spacing = ((ui.available_width() - 48.0 - 4.0 * 44.0) / 4.0)
                                .clamp(6.0, 28.0);
                            ui.spacing_mut().item_spacing.x = spacing;

                            if accent_circle_btn(ui, "coll_play_all", Icon::Play, 48.0, pal)
                                .clicked()
                                && !list.is_empty()
                            {
                                self.platform.request_audio_focus();
                                self.player.play_queue(list.clone(), 0);
                            }
                            if icon_btn(
                                ui,
                                "coll_shuffle",
                                Icon::Shuffle,
                                44.0,
                                22.0,
                                if snap.is_shuffle {
                                    pal.highlight
                                } else {
                                    pal.text_primary
                                },
                                pal.card,
                            )
                            .clicked()
                                && !list.is_empty()
                            {
                                if !snap.is_shuffle {
                                    self.player.toggle_shuffle();
                                }
                                self.platform.request_audio_focus();
                                self.player.play_queue(list.clone(), 0);
                            }
                            if icon_btn(
                                ui,
                                "coll_queue_all",
                                Icon::ListPlus,
                                44.0,
                                22.0,
                                pal.text_primary,
                                pal.card,
                            )
                            .clicked()
                                && !list.is_empty()
                            {
                                self.player.append_tracks_to_queue(list.clone());
                                self.show_toast(
                                    format!("Queued {} songs", list.len()),
                                    now_s as f64,
                                );
                            }
                            if icon_btn(
                                ui,
                                "coll_save_lib",
                                Icon::Check,
                                44.0,
                                22.0,
                                if all_in_lib {
                                    pal.highlight
                                } else {
                                    pal.text_primary
                                },
                                pal.card,
                            )
                            .clicked()
                                && !raw_list.is_empty()
                            {
                                let added = self.player.add_tracks_to_library(raw_list.clone());
                                self.show_toast(
                                    if added > 0 {
                                        format!("Saved {added} songs to Library")
                                    } else {
                                        "All songs already in Library".into()
                                    },
                                    now_s as f64,
                                );
                            }
                            if icon_btn(
                                ui,
                                "coll_share",
                                Icon::Share,
                                44.0,
                                21.0,
                                pal.text_primary,
                                pal.card,
                            )
                            .clicked()
                                && !raw_list.is_empty()
                            {
                                let code = encode_share_code(&title, &raw_list);
                                let msg = share_message(&title, raw_list.len(), &code);
                                self.copy_text_android(ctx, &code);
                                self.platform.share_text(&title, &msg);
                                self.show_toast(
                                    "Copied & shared FRFPL1 playlist code!",
                                    now_s as f64,
                                );
                            }
                        });

                        // 3) Title, Subtitle & Optional Description
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(&title)
                                .strong()
                                .size(28.0)
                                .color(pal.text_primary),
                        );
                        ui.label(
                            RichText::new(&subtitle)
                                .strong()
                                .size(12.5)
                                .color(pal.text_secondary),
                        );
                        if let Some(ref desc) = description {
                            if !desc.trim().is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(desc).size(13.0).color(pal.text_secondary),
                                );
                            }
                        }

                        // 4) Utility & Sort Bar + Offline Readiness Badge
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            ui.label(
                                RichText::new(format!("{} songs", raw_list.len()))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                            if total_dur_secs > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "· {}",
                                        format_duration_words(total_dur_secs)
                                    ))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                                );
                            }
                            if let Some((badge, all_off)) = format_collection_offline_badge(
                                ready_offline,
                                raw_list.len(),
                                offline_bytes,
                            ) {
                                ui.label(
                                    RichText::new(format!("· {badge}"))
                                        .size(12.0)
                                        .color(if all_off {
                                            pal.highlight
                                        } else {
                                            pal.text_secondary
                                        }),
                                );
                            }
                        });
                        ui.add_space(8.0);

                        egui::ScrollArea::horizontal()
                            .id_salt("coll_util_chips")
                            .show_row(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if micro_chip(
                                        ui,
                                        &format!("Sort: {}", self.coll_sort.label()),
                                        self.coll_sort != CollSort::Default,
                                        pal,
                                    )
                                    .clicked()
                                    {
                                        self.coll_sort = self.coll_sort.next();
                                    }
                                    if !raw_list.is_empty()
                                        && micro_chip(ui, "Select", self.coll_select_mode, pal)
                                            .clicked()
                                    {
                                        self.coll_select_mode = !self.coll_select_mode;
                                        if !self.coll_select_mode {
                                            self.coll_selected_ids.clear();
                                            self.coll_batch_pl_picker = false;
                                        }
                                    }
                                    if !matches!(kind, CollectionKind::Downloads)
                                        && !raw_list.is_empty()
                                    {
                                        let dl_lbl = if all_downloaded {
                                            "✓ Already downloaded"
                                        } else {
                                            "Download All"
                                        };
                                        if micro_chip(ui, dl_lbl, all_downloaded, pal).clicked()
                                            && !all_downloaded
                                        {
                                            self.player
                                                .download_playlist(title.clone(), raw_list.clone());
                                            self.show_toast(
                                                format!("Downloading \"{title}\"..."),
                                                now_s as f64,
                                            );
                                        }
                                    }
                                    if micro_chip(ui, "Filter", self.coll_search_open, pal)
                                        .clicked()
                                    {
                                        self.coll_search_open = !self.coll_search_open;
                                        if !self.coll_search_open {
                                            self.coll_filter.clear();
                                        }
                                    }
                                    if !raw_list.is_empty()
                                        && micro_chip(ui, "Export CSV", false, pal).clicked()
                                    {
                                        let csv = format_playlist_csv(&raw_list);
                                        self.copy_text_android(ctx, &csv);
                                        self.platform
                                            .share_text(&format!("{title}.csv"), &csv);
                                        self.show_toast("CSV copied & shared", now_s as f64);
                                    }
                                    // DownloadsView quick controls: Offline Mode + Clear Smart Downloads
                                    if matches!(kind, CollectionKind::Downloads) {
                                        if micro_chip(
                                            ui,
                                            if offline_only {
                                                "Offline Mode: ON"
                                            } else {
                                                "Offline Mode: OFF"
                                            },
                                            offline_only,
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            self.player.set_offline_only(!offline_only);
                                        }
                                        let smart_cnt = self.player.smart_download_count();
                                        if smart_cnt > 0
                                            && micro_chip(
                                                ui,
                                                &format!(
                                                    "{} ({smart_cnt})",
                                                    i18n::tr(lang, "Clear Smart Downloads")
                                                ),
                                                false,
                                                pal,
                                            )
                                            .clicked()
                                        {
                                            let removed = self.player.clear_smart_downloads();
                                            self.show_toast(
                                                format!("Cleared {removed} smart downloads"),
                                                now_s as f64,
                                            );
                                        }
                                    }
                                });
                            });

                        // Inline filter bar when toggled
                        if self.coll_search_open {
                            ui.add_space(8.0);
                            egui::Frame::NONE
                                .fill(pal.surface)
                                .stroke(Stroke::new(1.0_f32, pal.border))
                                .corner_radius(CornerRadius::same(16))
                                .inner_margin(egui::Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    let r = ui.add_sized(
                                        Vec2::new(ui.available_width(), 24.0),
                                        egui::TextEdit::singleline(&mut self.coll_filter).id(egui::Id::new(("mob_te", "ui_views", 24)))
                                            .frame(egui::Frame::NONE)
                                            .hint_text("Search inside this list...")
                                            .font(egui::FontId::proportional(14.0)),
                                    );
                                    if r.gained_focus() {
                                        self.platform.show_ime("search");
                                    }
                                });
                        }

                        // 5) Multi-Select Batch Action Bar
                        if self.coll_select_mode {
                            ui.add_space(10.0);
                            self.draw_collection_batch_bar(
                                ui,
                                snap,
                                pal,
                                &list,
                                kind,
                                custom_pid.as_deref(),
                                now_s,
                            );
                        }

                        // 6) DownloadsView Active Downloads & Failed Queue Sections (§3.7)
                        if matches!(kind, CollectionKind::Downloads) {
                            self.draw_downloads_status_sections(ui, ctx, pal, now_s);
                        }

                        ui.add_space(10.0);
                        let sep_r = ui
                            .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover())
                            .0;
                        ui.painter()
                            .rect_filled(sep_r, CornerRadius::ZERO, Color32::from_white_alpha(22));
                        ui.add_space(8.0);

                        // Loading remote tracks spinner
                        if matches!(kind, CollectionKind::Remote { .. })
                            && raw_list.is_empty()
                            && *self.remote_loading.lock().unwrap()
                        {
                            ui.vertical_centered(|ui| {
                                ui.add_space(24.0);
                                ui.spinner();
                                ui.label(
                                    RichText::new("Loading tracks...").color(pal.text_secondary),
                                );
                            });
                        } else if list.is_empty() {
                            // Empty dashed state card (§3.7)
                            let (empty_r, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 156.0),
                                Sense::hover(),
                            );
                            paint_dashed_rect(ui.painter(), empty_r, 18.0, pal.border);
                            let (ico, headline, sub) = match kind {
                                CollectionKind::Downloads => (
                                    Icon::Download,
                                    "NO DOWNLOADED SONGS",
                                    "Download songs or playlists to listen offline anytime.",
                                ),
                                CollectionKind::Favorites => (
                                    Icon::Heart { filled: false },
                                    "NO LIKED SONGS YET",
                                    "Tap the heart on any song to save it here.",
                                ),
                                _ => (
                                    Icon::Disc,
                                    "NO SONGS HERE YET",
                                    "Add songs to build this collection.",
                                ),
                            };
                            icons::paint(
                                ui.painter(),
                                ico,
                                Pos2::new(empty_r.center().x, empty_r.top() + 48.0),
                                36.0,
                                pal.text_secondary,
                            );
                            ui.painter().text(
                                Pos2::new(empty_r.center().x, empty_r.top() + 92.0),
                                egui::Align2::CENTER_CENTER,
                                headline,
                                egui::FontId::proportional(14.5),
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(empty_r.center().x, empty_r.top() + 118.0),
                                egui::Align2::CENTER_CENTER,
                                sub,
                                egui::FontId::proportional(12.0),
                                pal.text_secondary,
                            );
                        } else {
                            // 7) Track List + Custom Playlist Touch Drag-and-Drop Reorder
                            let allow_dnd = custom_pid.is_some()
                                && self.coll_sort == CollSort::Default
                                && self.coll_filter.trim().is_empty()
                                && !self.coll_select_mode;
                            let mut row_rects: Vec<Rect> = Vec::with_capacity(list.len());
                            for (idx, trk) in list.iter().enumerate() {
                                let before_y = ui.cursor().min.y;
                                let started = self.draw_mobile_track_row(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    now_s,
                                    scope_name,
                                    trk,
                                    &list,
                                    idx,
                                    if allow_dnd {
                                        custom_pid.as_deref()
                                    } else {
                                        None
                                    },
                                );
                                let after_y = ui.cursor().min.y;
                                row_rects.push(Rect::from_min_max(
                                    Pos2::new(ui.max_rect().left(), before_y),
                                    Pos2::new(ui.max_rect().right(), after_y),
                                ));
                                if started {
                                    if let Some(ref pid) = custom_pid {
                                        self.playlist_drag = Some((pid.clone(), idx));
                                        self.platform.haptic("tick");
                                    }
                                }
                            }

                            // Active drag-and-drop insertion indicator + drop commit
                            if let Some((drag_pid, from_idx)) = self.playlist_drag.clone() {
                                if custom_pid.as_deref() == Some(drag_pid.as_str())
                                    && from_idx < list.len()
                                {
                                    let pointer = ctx.input(|i| i.pointer.interact_pos());
                                    let primary_down = ctx.input(|i| i.pointer.primary_down());
                                    if let Some(pos) = pointer {
                                        let mut raw_slot = list.len();
                                        let mut line_y = row_rects
                                            .last()
                                            .map(|r| r.bottom())
                                            .unwrap_or(pos.y);
                                        for (i, rr) in row_rects.iter().enumerate() {
                                            if pos.y < rr.center().y {
                                                raw_slot = i;
                                                line_y = rr.top();
                                                break;
                                            }
                                        }
                                        if let Some(first_r) = row_rects.first() {
                                            paint_dnd_insertion_line(
                                                ui.painter(),
                                                first_r.left(),
                                                first_r.right(),
                                                line_y,
                                                pal.highlight,
                                            );
                                        }
                                        paint_dnd_floating_badge(
                                            ctx,
                                            pos,
                                            &list[from_idx].title,
                                            &list[from_idx].artist,
                                            pal,
                                        );
                                        if !primary_down {
                                            if let Some(to) = compute_reorder_target(
                                                from_idx,
                                                raw_slot,
                                                list.len(),
                                            ) {
                                                self.player
                                                    .reorder_playlist_track(&drag_pid, from_idx, to);
                                                self.platform.haptic("tick");
                                            }
                                            self.playlist_drag = None;
                                        }
                                    } else if !primary_down {
                                        self.playlist_drag = None;
                                    }
                                } else {
                                    self.playlist_drag = None;
                                }
                            }
                        }

                        // 8) Custom Playlist: Inline Add Songs + Suggested Songs (§3.5)
                        if let Some(ref pid) = custom_pid {
                            ui.add_space(22.0);
                            self.draw_playlist_add_songs_box(ui, ctx, pal, pid, offline_only, now_s);
                            ui.add_space(18.0);
                            self.draw_playlist_suggestions_section(
                                ui,
                                ctx,
                                pal,
                                pid,
                                &raw_list,
                                Some(pid.as_str()),
                                now_s,
                            );
                        } else if let CollectionKind::Remote { browse_id, .. } = kind {
                            if !raw_list.is_empty() {
                                ui.add_space(22.0);
                                self.draw_playlist_suggestions_section(
                                    ui,
                                    ctx,
                                    pal,
                                    browse_id,
                                    &raw_list,
                                    None,
                                    now_s,
                                );
                            }
                        }

                        ui.add_space(28.0);
                    });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_collection_batch_bar(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        list: &[Track],
        kind: &CollectionKind,
        custom_pid: Option<&str>,
        now_s: f32,
    ) {
        let selected_tracks: Vec<Track> = list
            .iter()
            .filter(|t| self.coll_selected_ids.contains(&t.id))
            .cloned()
            .collect();
        let n = selected_tracks.len();

        egui::Frame::NONE
            .fill(pal.card)
            .stroke(Stroke::new(1.2_f32, pal.highlight))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{n} selected"))
                            .strong()
                            .size(13.5)
                            .color(pal.highlight),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if micro_chip(ui, "Clear", false, pal).clicked() {
                            self.coll_selected_ids.clear();
                        }
                        if micro_chip(ui, "Select All", false, pal).clicked() {
                            for t in list {
                                self.coll_selected_ids.insert(t.id.clone());
                            }
                        }
                    });
                });
                if n > 0 {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        if micro_chip(ui, &format!("Queue ({n})"), false, pal).clicked() {
                            self.player.append_tracks_to_queue(selected_tracks.clone());
                            self.show_toast(format!("Queued {n} songs"), now_s as f64);
                        }
                        if micro_chip(ui, "+ Playlist", self.coll_batch_pl_picker, pal).clicked() {
                            self.coll_batch_pl_picker = !self.coll_batch_pl_picker;
                        }
                        if micro_chip(ui, "Download", false, pal).clicked() {
                            self.player
                                .download_playlist(format!("{n} selected"), selected_tracks.clone());
                            self.show_toast(format!("Downloading {n} songs..."), now_s as f64);
                        }
                        let can_remove = custom_pid.is_some()
                            || matches!(kind, CollectionKind::Favorites | CollectionKind::Downloads);
                        if can_remove && micro_chip(ui, "Remove", false, pal).clicked() {
                            for t in &selected_tracks {
                                if let Some(pid) = custom_pid {
                                    self.player.remove_track_from_playlist(pid, &t.id);
                                } else if matches!(kind, CollectionKind::Favorites) {
                                    self.player.toggle_favorite(t);
                                } else if matches!(kind, CollectionKind::Downloads) {
                                    self.player.remove_download(&t.id);
                                }
                            }
                            self.coll_selected_ids.clear();
                            self.show_toast(format!("Removed {n} songs"), now_s as f64);
                        }
                    });
                    if self.coll_batch_pl_picker {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            for pl in &snap.playlists {
                                if micro_chip(ui, &pl.name, false, pal).clicked() {
                                    let added = self
                                        .player
                                        .add_tracks_to_playlist(&pl.id, &selected_tracks);
                                    self.coll_batch_pl_picker = false;
                                    self.show_toast(
                                        format!("Added {added} songs to \"{}\"", pl.name),
                                        now_s as f64,
                                    );
                                }
                            }
                        });
                    }
                }
            });
    }

    fn draw_downloads_status_sections(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        now_s: f32,
    ) {
        let active = self.player.active_downloads();
        if !active.is_empty() {
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("ACTIVE DOWNLOADS · {}", active.len()))
                    .strong()
                    .size(12.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(6.0);
            for dl in &active {
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (cr, _) =
                                ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                            let tex = dl
                                .cover_url
                                .as_deref()
                                .and_then(|u| self.cover_if_visible(ui, ctx, cr, u));
                            paint_rounded_cover(
                                ui.painter(),
                                cr,
                                8.0,
                                tex.as_ref().map(|(c, _)| c),
                                pal.card,
                                pal.text_secondary,
                            );
                            ui.vertical(|ui| {
                                let pct = if dl.total > 0 {
                                    ((dl.bytes as f64 / dl.total as f64) * 100.0).clamp(0.0, 100.0)
                                } else {
                                    0.0
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(truncate_chars(&dl.title, 26))
                                            .strong()
                                            .size(14.0)
                                            .color(pal.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let pct_lbl = if dl.status == "resolving" {
                                            "...".into()
                                        } else {
                                            format!("{:.0}%", pct)
                                        };
                                        ui.label(
                                            RichText::new(pct_lbl)
                                                .size(12.0)
                                                .color(pal.highlight),
                                        );
                                    });
                                });
                                let (bar_r, _) = ui.allocate_exact_size(
                                    Vec2::new((ui.available_width() - 42.0).max(80.0), 4.0),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(bar_r, CornerRadius::same(2), pal.card);
                                let fill_w = bar_r.width() * (pct as f32 / 100.0);
                                ui.painter().rect_filled(
                                    Rect::from_min_size(bar_r.left_top(), Vec2::new(fill_w, 4.0)),
                                    CornerRadius::same(2),
                                    pal.highlight,
                                );
                                let sub = if dl.status == "resolving" {
                                    "Finding audio stream...".into()
                                } else {
                                    format!(
                                        "Downloading {} / {}",
                                        format_file_size(dl.bytes),
                                        format_file_size(dl.total)
                                    )
                                };
                                ui.label(
                                    RichText::new(sub).size(11.5).color(pal.text_secondary),
                                );
                            });
                            if icon_btn(
                                ui,
                                ("dl_cancel", &dl.track_id),
                                Icon::Trash,
                                36.0,
                                16.0,
                                Color32::from_rgb(248, 113, 113),
                                pal.card,
                            )
                            .clicked()
                            {
                                self.player.cancel_download(&dl.track_id);
                                self.show_toast("Cancelled download", now_s as f64);
                            }
                        });
                    });
                ui.add_space(6.0);
            }
        }

        let failed = self.player.failed_downloads();
        let paused = self.player.downloads_paused();
        if !failed.is_empty() || paused {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("DOWNLOAD QUEUE · {}", failed.len()))
                        .strong()
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                if !failed.is_empty() && micro_chip(ui, "Retry failed", true, pal).clicked() {
                    self.player.retry_all_failed_downloads();
                    self.show_toast("Retrying failed downloads...", now_s as f64);
                }
                if micro_chip(ui, if paused { "Resume" } else { "Pause" }, paused, pal).clicked() {
                    self.player.set_downloads_paused(!paused);
                }
                if !failed.is_empty() && micro_chip(ui, "Clear", false, pal).clicked() {
                    self.player.clear_failed_downloads();
                }
            });
            ui.add_space(6.0);
            for (trk, err) in &failed {
                egui::Frame::NONE
                    .fill(pal.surface)
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(239, 68, 68, 110),
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(truncate_chars(&trk.title, 26))
                                        .strong()
                                        .size(13.5)
                                        .color(pal.text_primary),
                                );
                                ui.label(
                                    RichText::new(truncate_chars(err, 42))
                                        .size(11.5)
                                        .color(Color32::from_rgb(248, 113, 113)),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_btn(
                                    ui,
                                    ("dl_fail_rm", &trk.id),
                                    Icon::Trash,
                                    34.0,
                                    15.0,
                                    pal.text_secondary,
                                    pal.card,
                                )
                                .clicked()
                                {
                                    self.player.remove_failed_download(&trk.id);
                                }
                                if micro_chip(ui, "Retry", true, pal).clicked() {
                                    self.player.download_track(trk.clone());
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
        }
    }

    fn draw_playlist_add_songs_box(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        pid: &str,
        offline_only: bool,
        now_s: f32,
    ) {
        ui.label(
            RichText::new("ADD SONGS TO PLAYLIST")
                .strong()
                .size(12.0)
                .color(pal.text_secondary),
        );
        ui.add_space(6.0);
        let mut do_search = false;
        egui::Frame::NONE
            .fill(pal.surface)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let r = ui.add_sized(
                        Vec2::new((ui.available_width() - 56.0).max(120.0), 26.0),
                        egui::TextEdit::singleline(&mut self.pl_add_query).id(egui::Id::new(("mob_te", "ui_views", 25)))
                            .frame(egui::Frame::NONE)
                            .hint_text("Search songs to add...")
                            .font(egui::FontId::proportional(14.0)),
                    );
                    if r.gained_focus() {
                        self.platform.show_ime("search");
                    }
                    if (r.lost_focus() || r.has_focus())
                        && ctx.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        do_search = true;
                    }
                    if micro_chip(ui, "Find", true, pal).clicked() {
                        do_search = true;
                    }
                });
            });
        if do_search && !self.pl_add_query.trim().is_empty() && !offline_only {
            self.platform.hide_ime();
            *self.pl_add_searching.lock().unwrap() = true;
            let q = self.pl_add_query.trim().to_string();
            let p = self.player.clone();
            let out = self.pl_add_results.clone();
            let flag = self.pl_add_searching.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let res = p.youtube.search_songs(&q).await;
                *out.lock().unwrap() = res.into_iter().take(6).collect();
                *flag.lock().unwrap() = false;
                egui_ctx.request_repaint();
            });
        }
        if *self.pl_add_searching.lock().unwrap() {
            ui.add_space(6.0);
            ui.spinner();
        } else {
            let results = self.pl_add_results.lock().unwrap().clone();
            for (i, trk) in results.iter().enumerate() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    let tex = trk
                        .cover_url
                        .as_deref()
                        .and_then(|u| self.cover_if_visible(ui, ctx, cr, u));
                    paint_rounded_cover(
                        ui.painter(),
                        cr,
                        8.0,
                        tex.as_ref().map(|(c, _)| c),
                        pal.card,
                        pal.text_secondary,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(truncate_chars(&trk.title, 26))
                                .size(13.5)
                                .color(pal.text_primary),
                        );
                        ui.label(
                            RichText::new(truncate_chars(&trk.artist, 26))
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if micro_chip(ui, "+ Add", true, pal).clicked() {
                            self.player.add_track_to_playlist(pid, trk);
                            self.platform.haptic("tick");
                            self.show_toast(format!("Added \"{}\"", trk.title), now_s as f64);
                        }
                        let _ = i;
                    });
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_playlist_suggestions_section(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        key: &str,
        playlist_tracks: &[Track],
        target_pid: Option<&str>,
        now_s: f32,
    ) {
        let sep_r = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover())
            .0;
        ui.painter()
            .rect_filled(sep_r, CornerRadius::ZERO, Color32::from_white_alpha(22));
        ui.add_space(12.0);

        let (sugs_opt, loading) = self.playlist_suggestions_snapshot(key);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("SUGGESTED SONGS")
                        .strong()
                        .size(12.5)
                        .color(pal.text_secondary),
                );
                ui.label(
                    RichText::new("Recommended tracks matching this playlist")
                        .size(11.5)
                        .color(with_alpha(pal.text_secondary, 180)),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if loading {
                    ui.spinner();
                } else if micro_chip(ui, "Refresh", false, pal).clicked() {
                    self.fetch_playlist_suggestions(key, playlist_tracks, ctx);
                }
            });
        });
        ui.add_space(8.0);

        if let Some(sugs) = sugs_opt {
            let existing: HashSet<String> = playlist_tracks.iter().map(|t| t.id.clone()).collect();
            for (i, trk) in sugs.iter().take(10).enumerate() {
                let already = existing.contains(&trk.id);
                let w = ui.available_width().max(220.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
                let cr = Rect::from_min_size(
                    Pos2::new(rect.left(), rect.center().y - 22.0),
                    Vec2::splat(44.0),
                );
                let tex = trk
                    .cover_url
                    .as_deref()
                    .and_then(|u| self.cover_if_visible(ui, ctx, cr, u));
                paint_rounded_cover(
                    ui.painter(),
                    cr,
                    8.0,
                    tex.as_ref().map(|(c, _)| c),
                    pal.card,
                    pal.text_secondary,
                );
                let more_r = Rect::from_center_size(
                    Pos2::new(rect.right() - 16.0, rect.center().y),
                    Vec2::splat(34.0),
                );
                let add_r = Rect::from_center_size(
                    Pos2::new(more_r.left() - 38.0, rect.center().y),
                    Vec2::new(66.0, 28.0),
                );
                let row_r =
                    Rect::from_min_max(rect.left_top(), Pos2::new(add_r.left() - 6.0, rect.bottom()));

                let tx = cr.right() + 10.0;
                let tw = (add_r.left() - tx - 8.0).max(60.0);
                let tg = ui.painter().layout(
                    trk.title.clone(),
                    egui::FontId::proportional(14.0),
                    pal.text_primary,
                    tw,
                );
                let ag = ui.painter().layout(
                    trk.artist.clone(),
                    egui::FontId::proportional(12.0),
                    pal.text_secondary,
                    tw,
                );
                ui.painter()
                    .with_clip_rect(Rect::from_min_size(
                        Pos2::new(tx, rect.center().y - 18.0),
                        Vec2::new(tw, 19.0),
                    ))
                    .galley(Pos2::new(tx, rect.center().y - 18.0), tg, pal.text_primary);
                ui.painter()
                    .with_clip_rect(Rect::from_min_size(
                        Pos2::new(tx, rect.center().y + 2.0),
                        Vec2::new(tw, 17.0),
                    ))
                    .galley(Pos2::new(tx, rect.center().y + 2.0), ag, pal.text_secondary);

                ui.painter().rect_filled(
                    add_r,
                    CornerRadius::same(14),
                    if already { pal.card } else { pal.highlight },
                );
                ui.painter().text(
                    add_r.center(),
                    egui::Align2::CENTER_CENTER,
                    if already { "✓ Added" } else { "+ Add" },
                    egui::FontId::proportional(11.5),
                    if already {
                        pal.highlight
                    } else {
                        pal.text_inverse
                    },
                );
                icons::paint(
                    ui.painter(),
                    Icon::MoreVertical,
                    more_r.center(),
                    16.0,
                    pal.text_secondary,
                );

                if ui
                    .interact(more_r, Id::new(("sug_m", key, i, &trk.id)), Sense::click())
                    .clicked()
                {
                    self.open_track_options(trk.clone(), None, false);
                } else if ui
                    .interact(add_r, Id::new(("sug_a", key, i, &trk.id)), Sense::click())
                    .clicked()
                    && !already
                {
                    if let Some(pid) = target_pid {
                        self.player.add_track_to_playlist(pid, trk);
                        self.platform.haptic("tick");
                        self.show_toast(format!("Added \"{}\"", trk.title), now_s as f64);
                    } else {
                        self.open_add_to_playlist(trk.clone());
                    }
                } else if ui
                    .interact(row_r, Id::new(("sug_p", key, i, &trk.id)), Sense::click())
                    .clicked()
                {
                    self.platform.request_audio_focus();
                    self.player.play_queue(sugs.clone(), i);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // 5. ARTIST DETAIL VIEW (`ArtistDetailView.tsx` + `MOBILE_UI_SPEC.md` §3.6)
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_artist_detail(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        now_s: f32,
        artist_name: &str,
    ) {
        let lang = snap.settings.language.as_str();
        let detail = self.artist_cache.lock().unwrap().get(artist_name).cloned();
        let loading = *self.artist_loading.lock().unwrap();

        let local_songs: Vec<Track> = collect_library_songs(snap, false, &self.player)
            .into_iter()
            .filter(|t| t.artist.eq_ignore_ascii_case(artist_name))
            .collect();
        let liked_by_artist: Vec<Track> = snap
            .favorites
            .iter()
            .filter_map(|id| snap.track_store.get(id).cloned())
            .filter(|t| t.artist.eq_ignore_ascii_case(artist_name))
            .collect();

        let top_songs: Vec<Track> = detail
            .as_ref()
            .map(|d| d.top_songs.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| local_songs.clone());
        let extra_tuple = self
            .artist_extra_songs
            .lock()
            .unwrap()
            .get(artist_name)
            .cloned();
        let (extra_songs, next_tok, exhausted) = extra_tuple.unwrap_or((Vec::new(), None, false));

        let photo_url = detail
            .as_ref()
            .map(|d| d.photo.clone())
            .filter(|p| !p.is_empty())
            .or_else(|| local_songs.first().and_then(|t| t.cover_url.clone()));
        let is_followed = snap
            .followed_artists
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(artist_name));

        let outer_rect = ui.max_rect();
        let scroll_id = Id::new(("mobile_artist_scroll", artist_name));
        let scroll_y = ui
            .data(|d| d.get_temp::<f32>(scroll_id))
            .unwrap_or(0.0);

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt(("artist_scroll", artist_name))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width().max(260.0);

                // 1) Parallax Hero Banner (300dp + inset_top)
                let hero_h = 290.0 + insets.top;
                let (hero_r, _) =
                    ui.allocate_exact_size(Vec2::new(full_w, hero_h), Sense::hover());
                let hero_clipped = ui.painter().with_clip_rect(hero_r);
                let photo_tex = photo_url
                    .as_deref()
                    .and_then(|u| self.covers.get_large(ctx, u));
                if let Some((ref tex, _)) = photo_tex {
                    let scale = 1.0 + (scroll_y.clamp(0.0, 300.0) / 1500.0);
                    let img_sz = hero_r.size() * scale;
                    let img_c = hero_r.center() + Vec2::new(0.0, scroll_y * 0.35);
                    let alpha = ((1.0 - scroll_y / 380.0).clamp(0.15, 1.0) * 255.0) as u8;
                    let ir = Rect::from_center_size(img_c, img_sz);
                    let picture = tex.for_extent(img_sz.x.max(img_sz.y));
                    hero_clipped.image(
                        picture.id(),
                        ir,
                        crate::ui_widgets_mobile::cover_uv(picture.size_vec2(), img_sz, 0.25),
                        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                    );
                } else {
                    paint_vertical_gradient(
                        &hero_clipped,
                        hero_r,
                        blend(pal.card, pal.highlight, 0.25),
                        pal.primary,
                    );
                }
                paint_vertical_gradient(
                    &hero_clipped,
                    hero_r,
                    Color32::from_black_alpha(45),
                    pal.primary,
                );
                // Bottom-left Artist Name & stats
                hero_clipped.text(
                    Pos2::new(hero_r.left() + 18.0, hero_r.bottom() - 42.0),
                    egui::Align2::LEFT_CENTER,
                    truncate_chars(artist_name, 26),
                    egui::FontId::proportional(32.0),
                    Color32::WHITE,
                );
                hero_clipped.text(
                    Pos2::new(hero_r.left() + 18.0, hero_r.bottom() - 16.0),
                    egui::Align2::LEFT_CENTER,
                    format!(
                        "{} songs • {} liked",
                        top_songs.len() + extra_songs.len(),
                        liked_by_artist.len()
                    ),
                    egui::FontId::proportional(13.0),
                    pal.text_secondary,
                );

                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(18, 0))
                    .show(ui, |ui| {
                        // 2) Action Row (Play All, Shuffle, Radio, Follow, Hide)
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                            if accent_circle_btn(ui, "art_play_all", Icon::Play, 48.0, pal)
                                .clicked()
                                && !top_songs.is_empty()
                            {
                                self.platform.request_audio_focus();
                                self.player.play_queue(top_songs.clone(), 0);
                            }
                            if icon_btn(
                                ui,
                                "art_shuffle",
                                Icon::Shuffle,
                                44.0,
                                22.0,
                                if snap.is_shuffle {
                                    pal.highlight
                                } else {
                                    pal.text_primary
                                },
                                pal.card,
                            )
                            .clicked()
                                && !top_songs.is_empty()
                            {
                                if !snap.is_shuffle {
                                    self.player.toggle_shuffle();
                                }
                                self.platform.request_audio_focus();
                                self.player.play_queue(top_songs.clone(), 0);
                            }
                            if icon_btn(
                                ui,
                                "art_radio",
                                Icon::Radio,
                                44.0,
                                21.0,
                                pal.text_primary,
                                pal.card,
                            )
                            .clicked()
                            {
                                if let Some(first) = top_songs.first() {
                                    self.platform.request_audio_focus();
                                    self.player.start_radio(first.clone());
                                    self.show_toast(
                                        format!("Started {artist_name} Radio"),
                                        now_s as f64,
                                    );
                                }
                            }
                            if pill_btn(
                                ui,
                                if is_followed { "Following" } else { "Follow" },
                                is_followed,
                                pal,
                            )
                            .clicked()
                            {
                                let now_fol = self
                                    .player
                                    .toggle_follow_artist(artist_name, photo_url.clone());
                                self.platform.haptic("tick");
                                self.show_toast(
                                    if now_fol {
                                        format!("Following {artist_name}")
                                    } else {
                                        format!("Unfollowed {artist_name}")
                                    },
                                    now_s as f64,
                                );
                            }
                            if icon_btn(
                                ui,
                                "art_hide",
                                Icon::EyeOff,
                                40.0,
                                18.0,
                                pal.text_secondary,
                                pal.card,
                            )
                            .clicked()
                            {
                                self.player.hide_artist(artist_name);
                                self.pop_detail_route();
                                self.show_toast(format!("Hidden {artist_name}"), now_s as f64);
                            }
                        });

                        if loading && detail.is_none() {
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Loading artist info...").color(pal.text_secondary),
                                );
                            });
                        }

                        // 3) About Section (stats + expandable bio + Wikipedia)
                        if let Some(ref d) = detail {
                            let has_stats =
                                !d.monthly_audience.is_empty() || !d.subscribers.is_empty();
                            if has_stats || !d.description.trim().is_empty() {
                                ui.add_space(18.0);
                                ui.label(
                                    RichText::new("About")
                                        .strong()
                                        .size(20.0)
                                        .color(pal.text_primary),
                                );
                                if has_stats {
                                    let mut parts = Vec::new();
                                    if !d.monthly_audience.is_empty() {
                                        parts.push(d.monthly_audience.as_str());
                                    }
                                    if !d.subscribers.is_empty() {
                                        parts.push(d.subscribers.as_str());
                                    }
                                    ui.label(
                                        RichText::new(parts.join(" • "))
                                            .size(12.5)
                                            .color(pal.highlight),
                                    );
                                }
                                if !d.description.trim().is_empty() {
                                    ui.add_space(4.0);
                                    let full_bio = d.description.trim();
                                    let shown_bio = if self.artist_bio_expanded
                                        || full_bio.chars().count() <= 210
                                    {
                                        full_bio.to_string()
                                    } else {
                                        truncate_chars(full_bio, 210)
                                    };
                                    ui.label(
                                        RichText::new(shown_bio)
                                            .size(13.5)
                                            .color(pal.text_secondary),
                                    );
                                    ui.horizontal(|ui| {
                                        if full_bio.chars().count() > 210
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(if self.artist_bio_expanded {
                                                            "Show less"
                                                        } else {
                                                            "Show more"
                                                        })
                                                        .size(12.5)
                                                        .color(pal.highlight),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                        {
                                            self.artist_bio_expanded = !self.artist_bio_expanded;
                                        }
                                        if let Some(ref url) = d.bio_url {
                                            if !url.is_empty()
                                                && ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("From Wikipedia ↗")
                                                                .size(12.5)
                                                                .color(pal.text_secondary),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .clicked()
                                            {
                                                self.platform.open_url(url);
                                            }
                                        }
                                    });
                                }
                            }
                        }

                        // 4) Liked Songs by Artist
                        if !liked_by_artist.is_empty() {
                            ui.add_space(20.0);
                            ui.horizontal(|ui| {
                                let (hr, _) =
                                    ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                icons::paint(
                                    ui.painter(),
                                    Icon::Heart { filled: true },
                                    hr.center(),
                                    17.0,
                                    pal.highlight,
                                );
                                ui.label(
                                    RichText::new(format!("Liked songs by {artist_name}"))
                                        .strong()
                                        .size(18.0)
                                        .color(pal.text_primary),
                                );
                            });
                            ui.add_space(6.0);
                            for (idx, trk) in liked_by_artist.iter().enumerate() {
                                self.draw_mobile_track_row(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    now_s,
                                    "favorites",
                                    trk,
                                    &liked_by_artist,
                                    idx,
                                    None,
                                );
                            }
                        }

                        // 5) Most Popular (Top 5 + Show all toggle)
                        if !top_songs.is_empty() {
                            ui.add_space(22.0);
                            let cap = if self.artist_show_all_popular {
                                top_songs.len()
                            } else {
                                top_songs.len().min(5)
                            };
                            let link = if top_songs.len() > 5 {
                                Some(if self.artist_show_all_popular {
                                    "Show less".to_string()
                                } else {
                                    format!("Show all {}", top_songs.len())
                                })
                            } else {
                                None
                            };
                            if self.draw_section_header_with_link(
                                ui,
                                "Most popular",
                                link.as_deref(),
                                pal,
                            ) {
                                self.artist_show_all_popular = !self.artist_show_all_popular;
                            }
                            ui.add_space(6.0);
                            for (idx, trk) in top_songs.iter().take(cap).enumerate() {
                                self.draw_mobile_track_row(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    now_s,
                                    "artist_top",
                                    trk,
                                    &top_songs,
                                    idx,
                                    None,
                                );
                            }
                        }

                        // 6) Videos (16:9 horizontal strip 224x128)
                        if let Some(ref d) = detail {
                            if !d.videos.is_empty() {
                                ui.add_space(22.0);
                                ui.label(
                                    RichText::new("Videos")
                                        .strong()
                                        .size(20.0)
                                        .color(pal.text_primary),
                                );
                                ui.add_space(8.0);
                                egui::ScrollArea::horizontal()
                                    .id_salt(("art_vids", artist_name))
                                    .show_row(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            for (idx, vid) in d.videos.iter().enumerate() {
                                                let (rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(220.0, 166.0),
                                                    Sense::hover(),
                                                );
                                                let resp = ui.interact(
                                                    rect,
                                                    Id::new(("art_vid", idx, &vid.id)),
                                                    Sense::click(),
                                                );
                                                let vr = Rect::from_min_size(
                                                    rect.left_top(),
                                                    Vec2::new(220.0, 124.0),
                                                );
                                                let tex = vid
                                                    .cover_url
                                                    .as_deref()
                                                    .and_then(|u| self.cover_if_visible(ui, ctx, vr, u));
                                                paint_rounded_cover(
                                                    ui.painter(),
                                                    vr,
                                                    12.0,
                                                    tex.as_ref().map(|(c, _)| c),
                                                    pal.card,
                                                    pal.text_secondary,
                                                );
                                                ui.painter().circle_filled(
                                                    vr.center(),
                                                    20.0,
                                                    Color32::from_black_alpha(155),
                                                );
                                                icons::paint(
                                                    ui.painter(),
                                                    Icon::Play,
                                                    vr.center() + Vec2::new(1.5, 0.0),
                                                    18.0,
                                                    Color32::WHITE,
                                                );
                                                ui.painter().text(
                                                    Pos2::new(rect.left(), vr.bottom() + 14.0),
                                                    egui::Align2::LEFT_CENTER,
                                                    truncate_chars(&vid.title, 28),
                                                    egui::FontId::proportional(13.5),
                                                    pal.text_primary,
                                                );
                                                ui.painter().text(
                                                    Pos2::new(rect.left(), vr.bottom() + 32.0),
                                                    egui::Align2::LEFT_CENTER,
                                                    truncate_chars(&vid.artist, 28),
                                                    egui::FontId::proportional(11.5),
                                                    pal.text_secondary,
                                                );
                                                if resp.clicked() {
                                                    self.platform.request_audio_focus();
                                                    self.player.play_queue(d.videos.clone(), idx);
                                                }
                                                ui.add_space(12.0);
                                            }
                                        });
                                    });
                            }

                            // 7) Albums (with "Show all" 2-col grid toggle) & Singles & EPs
                            if !d.albums.is_empty() {
                                ui.add_space(22.0);
                                let lbl = if d.albums.len() > 2 {
                                    Some(if self.artist_show_all_albums {
                                        "Show less".to_string()
                                    } else {
                                        format!("Show all {}", d.albums.len())
                                    })
                                } else {
                                    None
                                };
                                if self.draw_section_header_with_link(
                                    ui,
                                    "Albums",
                                    lbl.as_deref(),
                                    pal,
                                ) {
                                    self.artist_show_all_albums = !self.artist_show_all_albums;
                                }
                                ui.add_space(8.0);
                                self.draw_artist_releases(
                                    ui,
                                    ctx,
                                    pal,
                                    "art_alb",
                                    &d.albums,
                                    self.artist_show_all_albums,
                                );
                            }
                            if !d.singles.is_empty() {
                                ui.add_space(22.0);
                                ui.label(
                                    RichText::new("Singles & EPs")
                                        .strong()
                                        .size(20.0)
                                        .color(pal.text_primary),
                                );
                                ui.add_space(8.0);
                                self.draw_artist_releases(
                                    ui,
                                    ctx,
                                    pal,
                                    "art_sng",
                                    &d.singles,
                                    false,
                                );
                            }
                        }

                        // 8) Extra Songs + "Load more songs" pagination
                        if !extra_songs.is_empty() {
                            ui.add_space(22.0);
                            ui.label(
                                RichText::new("More songs")
                                    .strong()
                                    .size(20.0)
                                    .color(pal.text_primary),
                            );
                            ui.add_space(6.0);
                            for (idx, trk) in extra_songs.iter().enumerate() {
                                self.draw_mobile_track_row(
                                    ui,
                                    ctx,
                                    snap,
                                    pal,
                                    now_s,
                                    "artist_more",
                                    trk,
                                    &extra_songs,
                                    idx,
                                    None,
                                );
                            }
                        }

                        if !self.player.offline_only() && !exhausted {
                            ui.add_space(16.0);
                            let loading_more = *self.artist_loading_more.lock().unwrap();
                            ui.vertical_centered(|ui| {
                                if loading_more {
                                    ui.spinner();
                                } else if pill_btn(
                                    ui,
                                    i18n::tr(lang, "Load more songs"),
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    self.load_more_artist_songs(
                                        artist_name.to_string(),
                                        next_tok,
                                        ctx,
                                    );
                                }
                            });
                        }

                        ui.add_space(28.0);
                    });
            });

        ui.data_mut(|d| d.insert_temp(scroll_id, scroll_out.state.offset.y));

        // Sticky Collapsing Header painted on top (spec §3.6)
        let hdr_h = insets.top + 52.0;
        let hdr_r = Rect::from_min_size(outer_rect.left_top(), Vec2::new(outer_rect.width(), hdr_h));
        let bg_alpha = (((scroll_y - 140.0) / 120.0).clamp(0.0, 0.92) * 255.0) as u8;
        let fg_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            Id::new(("artist_sticky_hdr", artist_name)),
        ));
        if bg_alpha > 4 {
            fg_painter.rect_filled(
                hdr_r,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(10, 10, 10, bg_alpha),
            );
        }
        let btn_c = Pos2::new(hdr_r.left() + 34.0, hdr_r.top() + insets.top + 26.0);
        let back_r = Rect::from_center_size(btn_c, Vec2::splat(44.0));
        fg_painter.circle_filled(btn_c, 20.0, Color32::from_black_alpha(125));
        icons::paint(&fg_painter, Icon::ChevronLeft, btn_c, 20.0, Color32::WHITE);
        if ui
            .interact(back_r, Id::new(("artist_back_btn", artist_name)), Sense::click())
            .clicked()
        {
            self.pop_detail_route();
        }
        if scroll_y > 230.0 {
            let title_a = (((scroll_y - 230.0) / 50.0).clamp(0.0, 1.0) * 255.0) as u8;
            fg_painter.text(
                Pos2::new(btn_c.x + 32.0, btn_c.y),
                egui::Align2::LEFT_CENTER,
                truncate_chars(artist_name, 26),
                egui::FontId::proportional(17.5),
                Color32::from_white_alpha(title_a),
            );
        }
    }

    fn draw_artist_releases(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        salt: &str,
        releases: &[ArtistRelease],
        grid_mode: bool,
    ) {
        if grid_mode {
            let avail_w = ui.available_width().max(240.0);
            let gap = 14.0_f32;
            let col_w = ((avail_w - gap) * 0.5).max(115.0);
            for chunk in releases.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for rel in chunk {
                        self.draw_release_card(ui, ctx, pal, salt, rel, col_w);
                    }
                });
                ui.add_space(14.0);
            }
        } else {
            egui::ScrollArea::horizontal()
                .id_salt(salt)
                .show_row(ui, |ui| {
                    ui.horizontal(|ui| {
                        for rel in releases {
                            self.draw_release_card(ui, ctx, pal, salt, rel, 144.0);
                            ui.add_space(12.0);
                        }
                    });
                });
        }
    }

    fn draw_release_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &ThemePalette,
        salt: &str,
        rel: &ArtistRelease,
        side: f32,
    ) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(side, side + 44.0), Sense::hover());
        let resp = ui.interact(rect, Id::new((salt, &rel.id, &rel.title)), Sense::click());
        let ar = Rect::from_min_size(rect.left_top(), Vec2::splat(side));
        let tex = self.cover_if_visible(ui, ctx, ar, &rel.thumbnail);
        paint_rounded_cover(
            ui.painter(),
            ar,
            12.0,
            tex.as_ref().map(|(c, _)| c),
            pal.card,
            pal.text_secondary,
        );
        ui.painter().text(
            Pos2::new(rect.left(), ar.bottom() + 14.0),
            egui::Align2::LEFT_CENTER,
            truncate_chars(&rel.title, 19),
            egui::FontId::proportional(13.5),
            pal.text_primary,
        );
        let sub = if rel.year.is_empty() {
            rel.kind.clone()
        } else {
            format!("{} • {}", rel.year, rel.kind)
        };
        ui.painter().text(
            Pos2::new(rect.left(), ar.bottom() + 32.0),
            egui::Align2::LEFT_CENTER,
            truncate_chars(&sub, 20),
            egui::FontId::proportional(11.5),
            pal.text_secondary,
        );
        if resp.clicked() {
            self.open_remote_collection_with_thumb(
                rel.title.clone(),
                sub,
                rel.id.clone(),
                Some(rel.thumbnail.clone()),
                ctx,
            );
        }
    }

    fn load_more_artist_songs(
        &mut self,
        artist: String,
        token: Option<String>,
        ctx: &egui::Context,
    ) {
        if *self.artist_loading_more.lock().unwrap() {
            return;
        }
        *self.artist_loading_more.lock().unwrap() = true;
        let p = self.player.clone();
        let store_map = self.artist_extra_songs.clone();
        let flag = self.artist_loading_more.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let (more, next_tok) = p
                .youtube
                .search_artist_more_songs(&artist, token.as_deref())
                .await;
            {
                let mut g = store_map.lock().unwrap();
                let entry = g
                    .entry(artist)
                    .or_insert_with(|| (Vec::new(), None, false));
                let prev_len = entry.0.len();
                for t in more {
                    if !entry.0.iter().any(|x| x.id == t.id) {
                        entry.0.push(t);
                    }
                }
                entry.2 = next_tok.is_none() && entry.0.len() == prev_len;
                entry.1 = next_tok;
            }
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    // -----------------------------------------------------------------------
    // 6. SHARED MOBILE TOUCH TRACK ROW (called by ui_views.rs & ui_now_playing.rs)
    // -----------------------------------------------------------------------

    /// Renders a density-scaled, touch-friendly mobile track row (`>=48dp`, up to `72dp`).
    /// Returns `true` if a custom-playlist drag-reorder gesture started on this row's grip.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_mobile_track_row(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        pal: &ThemePalette,
        now_s: f32,
        scope: &str,
        track: &Track,
        list: &[Track],
        idx: usize,
        playlist_id: Option<&str>,
    ) -> bool {
        let dens = DensityScale::from_settings(
            snap.settings.icon_size.as_str(),
            snap.settings.compact_view,
        );
        let row_h = dens.row_h;
        let art_sz = dens.row_art;
        let w = ui.available_width().max(220.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());

        let is_cur = snap.current_track.as_ref().map(|t| t.id.as_str()) == Some(track.id.as_str());
        let is_fav = snap.favorites.iter().any(|id| id == &track.id);
        let is_dl = snap.downloads.iter().any(|id| id == &track.id);
        let is_local = track.is_local.unwrap_or(false);
        let is_smart = scope == "downloads" && self.player.is_smart_download(&track.id);
        let select_active = self.coll_select_mode
            && matches!(scope, "favorites" | "downloads" | "playlist" | "collection");
        let is_selected = select_active && self.coll_selected_ids.contains(&track.id);

        // 1) Optional left handle: multi-select checkbox OR custom-playlist drag grip
        let mut content_left = rect.left() + 2.0;
        let mut drag_started = false;
        if select_active {
            let cb_r = Rect::from_center_size(
                Pos2::new(content_left + 15.0, rect.center().y),
                Vec2::splat(22.0),
            );
            ui.painter().circle_filled(
                cb_r.center(),
                10.0,
                if is_selected { pal.highlight } else { pal.card },
            );
            ui.painter().circle_stroke(
                cb_r.center(),
                10.0,
                Stroke::new(1.2_f32, if is_selected { pal.highlight } else { pal.border }),
            );
            if is_selected {
                icons::paint(
                    ui.painter(),
                    Icon::Check,
                    cb_r.center(),
                    12.0,
                    pal.text_inverse,
                );
            }
            content_left += 32.0;
        } else if let Some(pid) = playlist_id {
            let grip_r = Rect::from_min_size(
                Pos2::new(content_left, rect.top()),
                Vec2::new(26.0, row_h),
            );
            let grip_resp = ui.interact(
                grip_r,
                Id::new(("pl_dnd_grip", pid, idx, &track.id)),
                Sense::drag(),
            );
            paint_drag_grip(
                ui.painter(),
                grip_r.center(),
                if grip_resp.dragged() {
                    pal.highlight
                } else {
                    with_alpha(pal.text_secondary, 165)
                },
            );
            if grip_resp.drag_started() {
                drag_started = true;
            }
            content_left += 26.0;
        }

        // 2) Right action buttons: `⋮` More + context-specific quick button (Heart in Favorites / Trash in Downloads)
        let more_r = Rect::from_center_size(
            Pos2::new(rect.right() - 18.0, rect.center().y),
            Vec2::splat(36.0),
        );
        let more_resp = ui.interact(
            more_r.expand(4.0),
            Id::new(("trk_more", scope, idx, &track.id)),
            Sense::click(),
        );
        let mut right_edge = more_r.left() - 2.0;

        let mut quick_heart_resp = None;
        let mut quick_trash_resp = None;
        if scope == "favorites" && !select_active {
            let hr = Rect::from_center_size(
                Pos2::new(right_edge - 16.0, rect.center().y),
                Vec2::splat(34.0),
            );
            quick_heart_resp = Some(ui.interact(
                hr.expand(4.0),
                Id::new(("trk_fav", scope, idx, &track.id)),
                Sense::click(),
            ));
            icons::paint(
                ui.painter(),
                Icon::Heart { filled: is_fav },
                hr.center(),
                17.0,
                if is_fav {
                    pal.highlight
                } else {
                    pal.text_secondary
                },
            );
            right_edge = hr.left() - 4.0;
        } else if scope == "downloads" && !select_active {
            let tr = Rect::from_center_size(
                Pos2::new(right_edge - 16.0, rect.center().y),
                Vec2::splat(34.0),
            );
            quick_trash_resp = Some(ui.interact(
                tr.expand(4.0),
                Id::new(("trk_rm_dl", scope, idx, &track.id)),
                Sense::click(),
            ));
            icons::paint(
                ui.painter(),
                Icon::Trash,
                tr.center(),
                16.0,
                pal.text_secondary,
            );
            right_edge = tr.left() - 4.0;
        }

        // Main row interaction region
        let row_r = Rect::from_min_max(
            Pos2::new(content_left, rect.top()),
            Pos2::new(right_edge, rect.bottom()),
        );
        let row_id = Id::new(("trk_row", scope, idx, &track.id));
        let row_resp = ui.interact(row_r, row_id, Sense::click());
        if row_resp.is_pointer_button_down_on() || is_selected {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(10),
                if is_selected {
                    with_alpha(pal.highlight, 32)
                } else {
                    with_alpha(pal.card, 185)
                },
            );
        }

        // 3) Cover Art + live EQ bars when playing
        let art_r = Rect::from_min_size(
            Pos2::new(content_left, rect.center().y - art_sz * 0.5),
            Vec2::splat(art_sz),
        );
        let tex = track
            .cover_url
            .as_deref()
            .and_then(|u| self.cover_if_visible(ui, ctx, art_r, u));
        paint_rounded_cover(
            ui.painter(),
            art_r,
            8.0,
            tex.as_ref().map(|(c, _)| c),
            pal.card,
            pal.text_secondary,
        );
        if is_cur && snap.is_playing {
            ui.painter()
                .rect_filled(art_r, CornerRadius::same(8), Color32::from_black_alpha(125));
            paint_eq_bars(ui.painter(), art_r.center(), pal.highlight, now_s);
        }

        // 4) Right metadata: duration + offline size + Smart/Local pill + offline ✓
        let mut meta_right = right_edge - 4.0;
        if track.duration > 0.5 {
            let dur_txt = format_time(track.duration);
            let dur_g = ui.painter().layout_no_wrap(
                dur_txt,
                egui::FontId::monospace(11.5),
                pal.text_secondary,
            );
            let dw = dur_g.size().x;
            ui.painter().galley(
                Pos2::new(meta_right - dw, rect.center().y - dur_g.size().y * 0.5),
                dur_g,
                pal.text_secondary,
            );
            meta_right -= dw + 8.0;
        }
        if is_dl || (is_local && scope == "downloads") {
            if scope == "downloads" {
                if let Some(bytes) = self.player.track_offline_size_bytes(track) {
                    let sz = format_file_size(bytes);
                    let pw = paint_small_pill(
                        ui.painter(),
                        Pos2::new(meta_right, rect.center().y),
                        &sz,
                        with_alpha(pal.card, 210),
                        with_alpha(pal.border, 150),
                        pal.text_secondary,
                    );
                    meta_right -= pw + 5.0;
                }
            } else {
                icons::paint(
                    ui.painter(),
                    Icon::Check,
                    Pos2::new(meta_right - 7.0, rect.center().y),
                    13.0,
                    pal.highlight,
                );
                meta_right -= 18.0;
            }
        }
        if is_smart {
            let pw = paint_small_pill(
                ui.painter(),
                Pos2::new(meta_right, rect.center().y),
                "Smart",
                with_alpha(pal.highlight, 38),
                with_alpha(pal.highlight, 150),
                pal.highlight,
            );
            meta_right -= pw + 5.0;
        } else if is_local {
            let pw = paint_small_pill(
                ui.painter(),
                Pos2::new(meta_right, rect.center().y),
                "Local",
                with_alpha(pal.highlight, 32),
                with_alpha(pal.highlight, 130),
                pal.highlight,
            );
            meta_right -= pw + 5.0;
        }
        if scope == "search_lib" && is_fav {
            icons::paint(
                ui.painter(),
                Icon::Heart { filled: true },
                Pos2::new(meta_right - 7.0, rect.center().y),
                12.0,
                pal.highlight,
            );
            meta_right -= 18.0;
        }

        // 5) Title & Artist (+ optional play count `×N`)
        let tx = art_r.right() + 10.0;
        let tw = (meta_right - tx - 4.0).max(50.0);
        let t_col = if is_cur {
            pal.highlight
        } else {
            pal.text_primary
        };
        let sub_text = if snap.settings.show_play_counts {
            let plays = snap.play_counts.get(&track.id).copied().unwrap_or(0);
            if plays > 0 {
                format!("{} · ×{plays}", track.artist)
            } else {
                track.artist.clone()
            }
        } else {
            track.artist.clone()
        };
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(tx, rect.center().y - 18.0),
            tw,
            &track.title,
            bold_font(14.5),
            t_col,
        );
        paint_single_line_ellipsis(
            ui.painter(),
            Pos2::new(tx, rect.center().y + 2.0),
            tw,
            &sub_text,
            egui::FontId::proportional(12.0),
            pal.text_secondary,
        );

        icons::paint(
            ui.painter(),
            Icon::MoreVertical,
            more_r.center(),
            17.0,
            pal.text_secondary,
        );

        // 6) Handle tap / quick button / 420ms long-press
        if more_resp.clicked() {
            self.open_track_options(track.clone(), playlist_id.map(str::to_string), false);
        } else if quick_heart_resp.is_some_and(|r| r.clicked()) {
            self.player.toggle_favorite(track);
            self.platform.haptic("tick");
        } else if quick_trash_resp.is_some_and(|r| r.clicked()) {
            self.player.remove_download(&track.id);
            self.show_toast(format!("Removed \"{}\" from Downloads", track.title), now_s as f64);
        } else {
            let lp = self.long_press.check(ctx, row_id, &row_resp, now_s as f64);
            if lp && !select_active {
                self.platform.haptic("heavy");
                self.open_context_sheet(ContextTarget::Track {
                    track: track.clone(),
                    list: list.to_vec(),
                    idx,
                    playlist_id: playlist_id.map(str::to_string),
                });
            } else if row_resp.clicked() && !self.long_press.just_fired(row_id) {
                if select_active {
                    if !self.coll_selected_ids.remove(&track.id) {
                        self.coll_selected_ids.insert(track.id.clone());
                    }
                    self.platform.haptic("tick");
                } else {
                    self.platform.request_audio_focus();
                    if scope == "search" {
                        self.record_recent_track(track);
                        if track.is_you_tube.unwrap_or(false) {
                            self.player
                                .play_with_artist_top(track.clone(), list.to_vec());
                        } else {
                            self.player.play_queue(list.to_vec(), idx);
                        }
                    } else {
                        self.player.play_queue(list.to_vec(), idx);
                    }
                }
            }
        }

        drag_started
    }
}

// ---------------------------------------------------------------------------
// Unit tests for pure mobile view helpers (density, sort, filter, overview, CSV)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, title: &str, artist: &str, album: &str, dur: f64, added: u64) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration: dur,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: added,
        }
    }

    #[test]
    fn density_scale_matches_spec_tiers() {
        let c = DensityScale::from_settings("compact", false);
        let c2 = DensityScale::from_settings("standard", true);
        assert_eq!(c, c2);
        assert_eq!(c.avatar_sz, 36.0);
        assert_eq!(c.qp_cover, 48.0);
        assert_eq!(c.row_h, 48.0);

        let s = DensityScale::from_settings("standard", false);
        assert_eq!(s.avatar_sz, 44.0);
        assert_eq!(s.qp_cover, 64.0);
        assert_eq!(s.shelf_w, 160.0);
        assert_eq!(s.row_h, 60.0);

        let l = DensityScale::from_settings("large", false);
        assert_eq!(l.avatar_sz, 56.0);
        assert_eq!(l.qp_cover, 80.0);
        assert_eq!(l.shelf_w, 208.0);
        assert_eq!(l.row_h, 72.0);
    }

    #[test]
    fn greeting_covers_all_hours() {
        assert_eq!(greeting_for_hour(6), "Good morning");
        assert_eq!(greeting_for_hour(14), "Good afternoon");
        assert_eq!(greeting_for_hour(20), "Good evening");
        assert_eq!(greeting_for_hour(2), "Late night listening");
        assert_eq!(greeting_for_hour(23), "Late night listening");
    }

    #[test]
    fn filter_and_sort_library_tracks() {
        let tracks = vec![
            mk_track("1", "Zebra", "Beta", "One", 120.0, 100),
            mk_track("2", "Alpha", "Gamma", "Star Album", 240.0, 300),
            mk_track("3", "Middle", "Alpha Artist", "Two", 180.0, 200),
        ];

        assert_eq!(filter_tracks_by_query(&tracks, "").len(), 3);
        assert_eq!(filter_tracks_by_query(&tracks, "star")[0].id, "2");
        assert_eq!(filter_tracks_by_query(&tracks, "alpha").len(), 2);

        let mut plays = HashMap::new();
        plays.insert("1".to_string(), 9);
        plays.insert("3".to_string(), 25);

        let mut by_title = tracks.clone();
        sort_library_tracks(&mut by_title, LibrarySort::TitleAZ, &plays);
        assert_eq!(by_title[0].id, "2");

        let mut by_artist = tracks.clone();
        sort_library_tracks(&mut by_artist, LibrarySort::ArtistAZ, &plays);
        assert_eq!(by_artist[0].id, "3");

        let mut by_dur = tracks.clone();
        sort_library_tracks(&mut by_dur, LibrarySort::DurationDesc, &plays);
        assert_eq!(by_dur[0].id, "2");

        let mut by_plays = tracks.clone();
        sort_library_tracks(&mut by_plays, LibrarySort::MostPlayed, &plays);
        assert_eq!(by_plays[0].id, "3");
        assert_eq!(by_plays[1].id, "1");
    }

    #[test]
    fn library_overview_and_collection_offline_badges() {
        let ov = format_library_overview(12, 3, 5, 4, 10 * 1024 * 1024, 2, 3660);
        assert!(ov.contains("12 songs"));
        assert!(ov.contains("3 playlists"));
        assert!(ov.contains("5 liked"));
        assert!(ov.contains("4 offline (10.0 MB)"));
        assert!(ov.contains("2 local"));
        assert!(ov.contains("1h 1m"));

        let ov_min = format_library_overview(1, 0, 0, 0, 0, 0, 0);
        assert_eq!(ov_min, "1 song");

        assert_eq!(format_collection_offline_badge(0, 5, 0), None);
        assert_eq!(
            format_collection_offline_badge(5, 5, 5 * 1024 * 1024),
            Some(("All offline ✓ (5.0 MB)".into(), true))
        );
        assert_eq!(
            format_collection_offline_badge(2, 5, 2 * 1024 * 1024),
            Some(("2/5 offline (2.0 MB)".into(), false))
        );
    }

    #[test]
    fn playlist_csv_escapes_commas_and_quotes() {
        let tracks = vec![mk_track("abc", "Hello, \"World\"", "Artist", "Alb", 125.0, 0)];
        let csv = format_playlist_csv(&tracks);
        assert!(csv.starts_with("Title,Artist,Album,Duration,YouTubeId\n"));
        assert!(csv.contains("\"Hello, \"\"World\"\"\",Artist,Alb,2:05,abc"));
    }
}
