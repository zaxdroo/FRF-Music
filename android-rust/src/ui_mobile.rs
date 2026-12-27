//! Root Pure-Rust Android UI (`MobileApp`), navigation stack & Android Back handling,
//! theme/Liquid Glass/font/safe-area orchestration, IME keyboard awareness, platform event
//! routing, docked MiniPlayer + BottomNav chrome, and floating toast host.

use crate::android_host::MobileUiRoot;
use crate::android_platform::{LifecycleState, PlatformBridge, PlatformEvent, SafeAreaInsets};
use crate::android_player::{
    refresh_android_utc_offset, AndroidPlayer, AndroidPlayerExt, LyricsFsLayout, RecentCollectionEntry,
    RecentSearchItem, UiSnapshot,
};
use crate::covers::{ArtPalette, CoverArt, CoverCache};
use crate::lyrics::{
    fetch_lyrics, load_offline_lyrics, parse_lrc, save_offline_lyrics, LyricLine,
};
use crate::models::Track;
use crate::theme::{
    apply_egui_visuals, apply_font_style, install_system_fonts_for_config, resolve_palette,
    with_alpha, ScriptFontNeeds, ThemePalette,
};
use crate::ui_sheets::{init_sheets_state, SheetsState};
use crate::ui_widgets_mobile::{
    draw_bottom_nav, draw_mini_player, is_light_color, paint_mobile_backdrop, LongPressTracker,
    MiniPlayerAction,
};
use crate::yt_native::{ArtistDetailData, FullSearchResults, HomeShelfRow};
use egui::{Color32, CornerRadius, Id, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavTab {
    Home,
    Search,
    Library,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Language,
    Personalisation,
    Content,
    Playback,
    Downloads,
    Backup,
    Misc,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTab {
    Songs,
    Playlists,
    Albums,
    Artists,
    History,
    Discover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibrarySort {
    Default,
    TitleAZ,
    ArtistAZ,
    DurationDesc,
    MostPlayed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollSort {
    Default,
    TitleAZ,
    ArtistAZ,
    Shortest,
    Longest,
}

impl CollSort {
    pub fn next(self) -> Self {
        match self {
            Self::Default => Self::TitleAZ,
            Self::TitleAZ => Self::ArtistAZ,
            Self::ArtistAZ => Self::Shortest,
            Self::Shortest => Self::Longest,
            Self::Longest => Self::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::TitleAZ => "Title A–Z",
            Self::ArtistAZ => "Artist A–Z",
            Self::Shortest => "Shortest",
            Self::Longest => "Longest",
        }
    }

    pub fn apply(self, list: &mut [Track]) {
        match self {
            Self::Default => {}
            Self::TitleAZ => {
                list.sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
            }
            Self::ArtistAZ => list.sort_by(|a, b| {
                a.artist
                    .to_ascii_lowercase()
                    .cmp(&b.artist.to_ascii_lowercase())
                    .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
            }),
            Self::Shortest => list.sort_by(|a, b| a.duration.total_cmp(&b.duration)),
            Self::Longest => list.sort_by(|a, b| b.duration.total_cmp(&a.duration)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchMode {
    All,
    InLibrary,
    Songs,
    Artists,
    Albums,
    Videos,
    Playlists,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NowPlayingTab {
    Artwork,
    Lyrics,
    Queue,
    Related,
    Info,
}

impl NowPlayingTab {
    /// The swipeable pages of the player (the real app has three).
    pub const ALL: [NowPlayingTab; 3] = [
        NowPlayingTab::Artwork,
        NowPlayingTab::Lyrics,
        NowPlayingTab::Queue,
    ];

    pub fn step(self, delta: i32) -> Self {
        let idx = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as i32;
        let next = (idx + delta).clamp(0, (Self::ALL.len() - 1) as i32) as usize;
        Self::ALL[next]
    }
}

#[derive(Clone, Debug)]
pub enum CollectionKind {
    Favorites,
    Downloads,
    Recent,
    Playlist(String),
    Album(String),
    ArtistLocal(String),
    Remote {
        title: String,
        subtitle: String,
        browse_id: String,
    },
    Mix {
        title: String,
        subtitle: String,
        tracks: Vec<Track>,
    },
}

impl PartialEq for CollectionKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Favorites, Self::Favorites)
            | (Self::Downloads, Self::Downloads)
            | (Self::Recent, Self::Recent) => true,
            (Self::Playlist(a), Self::Playlist(b))
            | (Self::Album(a), Self::Album(b))
            | (Self::ArtistLocal(a), Self::ArtistLocal(b)) => a == b,
            (
                Self::Remote { browse_id: a, .. },
                Self::Remote { browse_id: b, .. },
            ) => a == b,
            (
                Self::Mix {
                    title: ta,
                    tracks: la,
                    ..
                },
                Self::Mix {
                    title: tb,
                    tracks: lb,
                    ..
                },
            ) => {
                ta == tb
                    && la.len() == lb.len()
                    && la.iter().zip(lb.iter()).all(|(x, y)| x.id == y.id)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ContextTarget {
    Track {
        track: Track,
        list: Vec<Track>,
        idx: usize,
        playlist_id: Option<String>,
    },
    Playlist(String),
    QueueItem {
        idx: usize,
        track: Track,
    },
    RecentSearchItem(RecentSearchItem),
}

pub struct LyricsState {
    pub track_id: String,
    pub duration_rounded: u64,
    pub loading: bool,
    pub lines: Vec<LyricLine>,
}

pub struct LyricsSnapshot {
    pub loading: bool,
    pub lines: Vec<LyricLine>,
}

impl LyricsState {
    pub(crate) fn clone_or_extract(&self) -> LyricsSnapshot {
        LyricsSnapshot {
            loading: self.loading,
            lines: self.lines.clone(),
        }
    }
}

/// Pure navigation stack entry for Android Back button unwind.
#[derive(Clone, Debug, PartialEq)]
pub enum DetailRoute {
    Artist(String),
    Collection(CollectionKind),
}

/// Pure mobile navigation model tested directly by unit tests.
#[derive(Clone, Debug)]
pub struct MobileNavStack {
    pub tab: NavTab,
    pub routes: Vec<DetailRoute>,
    pub settings_section: Option<SettingsSection>,
    pub expanded_player: bool,
    pub has_search_query: bool,
}

impl Default for MobileNavStack {
    fn default() -> Self {
        Self {
            tab: NavTab::Home,
            routes: Vec::new(),
            settings_section: None,
            expanded_player: false,
            has_search_query: false,
        }
    }
}

impl MobileNavStack {
    pub fn push_route(&mut self, route: DetailRoute) {
        if self.routes.last() != Some(&route) {
            self.routes.push(route);
            if self.routes.len() > 16 {
                self.routes.remove(0);
            }
        }
    }

    /// Pop one level for Android Back button. Returns `true` if handled internally,
    /// `false` when already at root Home (so Android can move task to background).
    pub fn pop_back(&mut self, had_sheet: bool) -> bool {
        if had_sheet {
            return true;
        }
        if self.expanded_player {
            self.expanded_player = false;
            return true;
        }
        if self.routes.pop().is_some() {
            return true;
        }
        if self.tab == NavTab::Settings && self.settings_section.is_some() {
            self.settings_section = None;
            return true;
        }
        if self.tab == NavTab::Search && self.has_search_query {
            self.has_search_query = false;
            return true;
        }
        if self.tab != NavTab::Home {
            self.tab = NavTab::Home;
            return true;
        }
        false
    }
}

pub struct MobileApp {
    pub(crate) player: Arc<AndroidPlayer>,
    pub(crate) covers: Arc<CoverCache>,
    pub(crate) platform: Arc<PlatformBridge>,
    pub(crate) sheets: SheetsState,

    // Navigation & Shell State
    pub(crate) active_tab: NavTab,
    pub(crate) nav_routes: Vec<DetailRoute>,
    pub(crate) settings_section: Option<SettingsSection>,
    pub(crate) expanded_player: bool,
    pub(crate) expanded_drag_y: f32,
    pub(crate) now_playing_tab: NowPlayingTab,
    pub(crate) np_swipe_accum: Vec2,
    /// Player page: how far it is scrolled down to the song's details, and the limit.
    pub(crate) np_scroll: f32,
    pub(crate) np_scroll_max: f32,
    pub(crate) np_scroll_speed: f32,
    /// Set while a finger is down once the swipe's direction is known: true = up/down.
    pub(crate) np_swipe_vertical: Option<bool>,
    pub(crate) np_scroll_track: String,
    /// Where the artwork is, and whether the current swipe began on it.
    pub(crate) np_cover_rect: egui::Rect,
    pub(crate) np_swipe_from_cover: bool,
    pub(crate) np_info_requested: std::collections::HashSet<String>,
    pub(crate) mini_drag_offset: Vec2,
    pub(crate) lib_tab: LibraryTab,
    pub(crate) library_sort: LibrarySort,
    pub(crate) lib_filter: String,
    pub(crate) lib_search_open: bool,
    pub(crate) collection: Option<CollectionKind>,
    pub(crate) active_artist: Option<String>,
    pub(crate) pending_platform_events: VecDeque<PlatformEvent>,

    // Home discovery
    pub(crate) home_picks: Arc<Mutex<Vec<Track>>>,
    pub(crate) home_feed: Arc<Mutex<Vec<HomeShelfRow>>>,
    pub(crate) home_feed_loading_more: Arc<Mutex<bool>>,
    pub(crate) home_feed_exhausted: Arc<Mutex<bool>>,
    pub(crate) home_refreshing: Arc<Mutex<bool>>,
    pub(crate) home_pull_dp: f32,
    pub(crate) mix_extras: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    pub(crate) mix_extras_seeded_key: String,
    pub(crate) more_like: Arc<Mutex<Option<(String, String, Vec<Track>)>>>,
    pub(crate) more_like_seed: Option<String>,
    pub(crate) quick_picks_page: usize,
    pub(crate) qp_swipe_accum: Vec2,
    pub(crate) saved_mix_names: HashSet<String>,

    // Search
    pub(crate) search_input: String,
    pub(crate) submitted_query: String,
    pub(crate) focus_search_next: bool,
    pub(crate) search_mode: SearchMode,
    pub(crate) search_results: Arc<Mutex<FullSearchResults>>,
    pub(crate) searching: Arc<Mutex<bool>>,
    pub(crate) search_loading_more: Arc<Mutex<bool>>,
    pub(crate) search_playlists_loading_more: Arc<Mutex<bool>>,
    pub(crate) suggestions: Arc<Mutex<(String, Vec<String>)>>,
    pub(crate) last_suggest_at: Option<f64>,
    pub(crate) suggest_query_sent: String,
    pub(crate) search_history: Vec<String>,
    pub(crate) recent_search_items: Vec<RecentSearchItem>,
    pub(crate) community_add_state: Arc<Mutex<HashMap<String, String>>>,

    // Artist & Collection views
    pub(crate) artist_cache: Arc<Mutex<HashMap<String, ArtistDetailData>>>,
    pub(crate) artist_loading: Arc<Mutex<bool>>,
    pub(crate) artist_show_all_popular: bool,
    pub(crate) artist_show_all_albums: bool,
    pub(crate) artist_bio_expanded: bool,
    pub(crate) artist_extra_songs: Arc<Mutex<HashMap<String, (Vec<Track>, Option<String>, bool)>>>,
    pub(crate) artist_loading_more: Arc<Mutex<bool>>,
    pub(crate) remote_tracks: Arc<Mutex<HashMap<String, Vec<Track>>>>,
    pub(crate) remote_loading: Arc<Mutex<bool>>,
    pub(crate) coll_filter: String,
    pub(crate) coll_search_open: bool,
    pub(crate) coll_sort: CollSort,
    pub(crate) coll_select_mode: bool,
    pub(crate) coll_selected_ids: HashSet<String>,
    pub(crate) coll_batch_pl_picker: bool,
    pub(crate) playlist_drag: Option<(String, usize)>,
    pub(crate) pl_add_query: String,
    pub(crate) pl_add_results: Arc<Mutex<Vec<Track>>>,
    pub(crate) pl_add_searching: Arc<Mutex<bool>>,
    pub(crate) discover_tracks: Arc<Mutex<Vec<Track>>>,
    pub(crate) discover_loading: Arc<Mutex<bool>>,
    pub(crate) discover_query_idx: usize,

    // Now Playing & Queue state
    pub(crate) square_cover_art: bool,
    pub(crate) show_remaining_time: bool,
    pub(crate) expanded_show_sleep: bool,
    pub(crate) full_title_track_id: Option<String>,
    pub(crate) last_art_tap_at: f64,
    pub(crate) heart_pop_until: f64,
    pub(crate) play_bounce_until: f64,
    pub(crate) queue_filter_open: bool,
    pub(crate) queue_filter: String,
    pub(crate) queue_drag_idx: Option<usize>,
    pub(crate) saving_queue_open: bool,
    pub(crate) saving_queue_name: String,
    pub(crate) scrubbing_time: Option<f64>,
    pub(crate) last_nonzero_volume: f32,

    // Lyrics state (shared with ui_now_playing.rs & ui_lyrics_fs.rs)
    pub(crate) lyrics_follow: bool,
    pub(crate) lyrics_panel_scale: f32,
    pub(crate) lyrics_state: Arc<Mutex<LyricsState>>,
    pub(crate) lyrics_offsets: HashMap<String, f32>,
    pub(crate) lyrics_copied_until: f64,
    pub(crate) lyrics_last_scrolled: (String, Option<usize>),
    pub(crate) lyrics_follow_paused_until: f64,

    // Settings / Typography / Toast / Animation
    pub(crate) yt_api_key_buf: String,
    pub(crate) last_font_style: String,
    pub(crate) last_lang: String,
    pub(crate) loaded_script_fonts: ScriptFontNeeds,
    pub(crate) last_visual_key: Option<(Color32, Color32, Color32, Color32, bool)>,
    pub(crate) vinyl_angle: f32,
    pub(crate) last_frame_time: f64,
    pub(crate) last_now_s: f64,
    pub(crate) pending_async_toast: Arc<Mutex<Option<String>>>,
    pub(crate) toast: Option<(String, f64)>,
    pub(crate) long_press: LongPressTracker,
}

// Compile-time check that MobileApp satisfies Send required by MobileUiRoot.
fn _assert_mobile_app_send() {
    fn assert_send<T: Send>() {}
    assert_send::<MobileApp>();
}

impl MobileApp {
    pub fn new(
        ctx: &egui::Context,
        player: Arc<AndroidPlayer>,
        covers: Arc<CoverCache>,
        platform: Arc<PlatformBridge>,
    ) -> Self {
        let init_snap = player.cached_snapshot();
        let mut init_scripts = ScriptFontNeeds::default();
        if let Some(ref ct) = init_snap.current_track {
            init_scripts.scan_str(&ct.title);
            init_scripts.scan_str(&ct.artist);
        }
        let init_lang = if init_snap.settings.language.is_empty() {
            "en"
        } else {
            init_snap.settings.language.as_str()
        };
        install_system_fonts_for_config(
            ctx,
            init_lang,
            &init_snap.settings.font_style,
            init_scripts,
        );
        apply_font_style(ctx, &init_snap.settings.font_style);
        player.bind_egui(ctx.clone());

        let mut style = (*ctx.global_style()).clone();
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 9.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        // Touch: a drag scrolls, it never selects the text under the finger.
        style.interaction.selectable_labels = false;
        style.interaction.multi_widget_text_select = false;
        ctx.set_global_style(style);

        let persisted_search_history = player.search_history();
        let persisted_recent_items = player.recent_search_items();
        let lyrics_fs_layout: LyricsFsLayout = player.lyrics_fs_layout();
        let welcome_needed = player.welcome_needed();
        let yt_api_key_buf = player.youtube_data_api_key();

        let home_picks = Arc::new(Mutex::new(player.cached_home_picks()));
        let home_feed = Arc::new(Mutex::new(player.cached_home_feed()));
        let mix_extras = Arc::new(Mutex::new(player.cached_mix_extras()));

        let start_offline = player.offline_only();
        if !start_offline {
            let p_home = player.clone();
            let hp_arc = home_picks.clone();
            let ctx_home = ctx.clone();
            player.runtime.spawn(async move {
                let picks = p_home.youtube.home_quick_picks().await;
                if !picks.is_empty() {
                    p_home.save_cached_home_picks(&picks);
                    for (i, t) in picks.iter().take(2).enumerate() {
                        if let Some(ref yt) = t.youtube_id {
                            p_home.prefetch_track(yt.clone(), 400 + (i as u64) * 500);
                        }
                    }
                    *hp_arc.lock().unwrap() = picks;
                    ctx_home.request_repaint();
                }
            });

            let p_feed = player.clone();
            let hf_arc = home_feed.clone();
            let ctx_feed = ctx.clone();
            player.runtime.spawn(async move {
                let rows = p_feed.youtube.fetch_home_feed_rows().await;
                if !rows.is_empty() {
                    p_feed.save_cached_home_feed(&rows);
                    *hf_arc.lock().unwrap() = rows;
                    ctx_feed.request_repaint();
                }
            });
        }

        Self {
            player,
            covers,
            platform,
            sheets: init_sheets_state(welcome_needed, lyrics_fs_layout),
            active_tab: NavTab::Home,
            nav_routes: Vec::new(),
            settings_section: None,
            expanded_player: false,
            expanded_drag_y: 0.0,
            now_playing_tab: NowPlayingTab::Artwork,
            np_swipe_accum: Vec2::ZERO,
            np_scroll: 0.0,
            np_scroll_max: 0.0,
            np_scroll_speed: 0.0,
            np_swipe_vertical: None,
            np_scroll_track: String::new(),
            np_cover_rect: egui::Rect::NOTHING,
            np_swipe_from_cover: false,
            np_info_requested: Default::default(),
            mini_drag_offset: Vec2::ZERO,
            lib_tab: LibraryTab::Playlists,
            library_sort: LibrarySort::Default,
            lib_filter: String::new(),
            lib_search_open: false,
            collection: None,
            active_artist: None,
            pending_platform_events: VecDeque::new(),
            home_picks,
            home_feed,
            home_feed_loading_more: Arc::new(Mutex::new(false)),
            home_feed_exhausted: Arc::new(Mutex::new(false)),
            home_refreshing: Arc::new(Mutex::new(false)),
            home_pull_dp: 0.0,
            mix_extras,
            mix_extras_seeded_key: String::new(),
            more_like: Arc::new(Mutex::new(None)),
            more_like_seed: None,
            quick_picks_page: 0,
            qp_swipe_accum: Vec2::ZERO,
            saved_mix_names: HashSet::new(),
            search_input: String::new(),
            submitted_query: String::new(),
            focus_search_next: false,
            search_mode: SearchMode::All,
            search_results: Arc::new(Mutex::new(FullSearchResults::default())),
            searching: Arc::new(Mutex::new(false)),
            search_loading_more: Arc::new(Mutex::new(false)),
            search_playlists_loading_more: Arc::new(Mutex::new(false)),
            suggestions: Arc::new(Mutex::new((String::new(), Vec::new()))),
            last_suggest_at: None,
            suggest_query_sent: String::new(),
            search_history: persisted_search_history,
            recent_search_items: persisted_recent_items,
            community_add_state: Arc::new(Mutex::new(HashMap::new())),
            artist_cache: Arc::new(Mutex::new(HashMap::new())),
            artist_loading: Arc::new(Mutex::new(false)),
            artist_show_all_popular: false,
            artist_show_all_albums: false,
            artist_bio_expanded: false,
            artist_extra_songs: Arc::new(Mutex::new(HashMap::new())),
            artist_loading_more: Arc::new(Mutex::new(false)),
            remote_tracks: Arc::new(Mutex::new(HashMap::new())),
            remote_loading: Arc::new(Mutex::new(false)),
            coll_filter: String::new(),
            coll_search_open: false,
            coll_sort: CollSort::Default,
            coll_select_mode: false,
            coll_selected_ids: HashSet::new(),
            coll_batch_pl_picker: false,
            playlist_drag: None,
            pl_add_query: String::new(),
            pl_add_results: Arc::new(Mutex::new(Vec::new())),
            pl_add_searching: Arc::new(Mutex::new(false)),
            discover_tracks: Arc::new(Mutex::new(Vec::new())),
            discover_loading: Arc::new(Mutex::new(false)),
            discover_query_idx: 0,
            square_cover_art: true,
            show_remaining_time: false,
            expanded_show_sleep: false,
            full_title_track_id: None,
            last_art_tap_at: -10.0,
            heart_pop_until: 0.0,
            play_bounce_until: 0.0,
            queue_filter_open: false,
            queue_filter: String::new(),
            queue_drag_idx: None,
            saving_queue_open: false,
            saving_queue_name: String::new(),
            scrubbing_time: None,
            last_nonzero_volume: init_snap.volume.max(0.5),
            lyrics_follow: true,
            lyrics_panel_scale: 1.0,
            lyrics_state: Arc::new(Mutex::new(LyricsState {
                track_id: String::new(),
                duration_rounded: 0,
                loading: false,
                lines: Vec::new(),
            })),
            lyrics_offsets: HashMap::new(),
            lyrics_copied_until: 0.0,
            lyrics_last_scrolled: (String::new(), None),
            lyrics_follow_paused_until: 0.0,
            yt_api_key_buf,
            last_font_style: init_snap.settings.font_style.clone(),
            last_lang: init_snap.settings.language.clone(),
            loaded_script_fonts: init_scripts,
            last_visual_key: None,
            vinyl_angle: 0.0,
            last_frame_time: 0.0,
            last_now_s: 0.0,
            pending_async_toast: Arc::new(Mutex::new(None)),
            toast: None,
            long_press: LongPressTracker::default(),
        }
    }

    // -----------------------------------------------------------------------
    // Shared pub(crate) navigation & helper API (used by all UI modules)
    // -----------------------------------------------------------------------

    pub(crate) fn show_toast(&mut self, msg: impl Into<String>, now_s: f64) {
        self.toast = Some((msg.into(), now_s + 3.2));
    }

    /// Viewport-culled cover lookup: returns `None` for off-screen widgets (>180dp outside the
    /// visible clip rect) so scrolling lists & Home feed shelves NEVER decode or evict visible covers.
    #[inline]
    pub(crate) fn cover_if_visible(
        &self,
        ui: &egui::Ui,
        ctx: &egui::Context,
        rect: Rect,
        url: &str,
    ) -> Option<(CoverArt, ArtPalette)> {
        if url.is_empty() || !ui.is_rect_visible(rect.expand(180.0)) {
            return None;
        }
        self.covers.get(ctx, url)
    }

    pub(crate) fn copy_text_android(&self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_string());
        self.platform.set_clipboard(text);
    }

    pub(crate) fn go_nav_tab(&mut self, tab: NavTab) {
        self.platform.haptic("tick");
        self.active_tab = tab;
        self.active_artist = None;
        self.collection = None;
        self.nav_routes.clear();
        self.settings_section = None;
        self.expanded_player = false;
        self.coll_select_mode = false;
        self.coll_selected_ids.clear();
    }

    pub(crate) fn push_current_route_before(&mut self) {
        if let Some(ref a) = self.active_artist {
            self.nav_routes.push(DetailRoute::Artist(a.clone()));
        } else if let Some(ref c) = self.collection {
            self.nav_routes.push(DetailRoute::Collection(c.clone()));
        }
        if self.nav_routes.len() > 16 {
            self.nav_routes.remove(0);
        }
    }

    pub(crate) fn pop_detail_route(&mut self) -> bool {
        if self.active_artist.is_some() || self.collection.is_some() {
            self.active_artist = None;
            self.collection = None;
            self.coll_select_mode = false;
            self.coll_selected_ids.clear();
            self.coll_batch_pl_picker = false;
            if let Some(prev) = self.nav_routes.pop() {
                match prev {
                    DetailRoute::Artist(a) => self.active_artist = Some(a),
                    DetailRoute::Collection(c) => self.collection = Some(c),
                }
            }
            return true;
        }
        false
    }

    pub(crate) fn open_collection(&mut self, kind: CollectionKind) {
        self.push_current_route_before();
        self.collection = Some(kind);
        self.active_artist = None;
        self.coll_filter.clear();
        self.coll_search_open = false;
        self.coll_select_mode = false;
        self.coll_selected_ids.clear();
        self.coll_batch_pl_picker = false;
    }

    pub(crate) fn open_playlist_collection(&mut self, pid: &str) {
        let snap = self.player.cached_snapshot();
        if let Some(pl) = snap.playlists.iter().find(|p| p.id == pid) {
            let thumb = pl.cover_url.clone().or_else(|| {
                pl.track_ids
                    .first()
                    .and_then(|id| snap.track_store.get(id))
                    .and_then(|t| t.cover_url.clone())
            });
            self.player.record_recent_collection(
                pid,
                &pl.name,
                &format!("Playlist · {} songs", pl.track_ids.len()),
                "playlist",
                thumb,
            );
        }
        self.open_collection(CollectionKind::Playlist(pid.to_string()));
        self.active_tab = NavTab::Library;
    }

    pub(crate) fn open_album_collection(&mut self, album: &str, snap: &UiSnapshot) {
        let songs: Vec<&Track> = snap
            .track_store
            .values()
            .filter(|t| t.album == album)
            .collect();
        let artist = songs.first().map(|t| t.artist.as_str()).unwrap_or("Album");
        let thumb = songs.first().and_then(|t| t.cover_url.clone());
        self.player.record_recent_collection(
            album,
            album,
            &format!("{artist} · {} songs", songs.len()),
            "album",
            thumb,
        );
        self.open_collection(CollectionKind::Album(album.to_string()));
    }

    pub(crate) fn open_history_tab(&mut self) {
        self.active_tab = NavTab::Library;
        self.lib_tab = LibraryTab::History;
        self.collection = None;
        self.active_artist = None;
        self.nav_routes.clear();
        self.settings_section = None;
        self.expanded_player = false;
    }

    pub(crate) fn close_if_deleted_playlist(&mut self, pid: &str) {
        if matches!(&self.collection, Some(CollectionKind::Playlist(c)) if c == pid) {
            self.pop_detail_route();
        }
        self.nav_routes
            .retain(|r| !matches!(r, DetailRoute::Collection(CollectionKind::Playlist(c)) if c == pid));
    }

    pub(crate) fn open_artist(&mut self, name: &str, ctx: &egui::Context) {
        self.open_artist_with_id(name, None, ctx);
    }

    pub(crate) fn open_artist_with_id(
        &mut self,
        name: &str,
        browse_id: Option<String>,
        ctx: &egui::Context,
    ) {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return;
        }
        self.expanded_player = false;
        self.push_current_route_before();
        self.active_artist = Some(clean.clone());
        self.collection = None;
        self.artist_show_all_popular = false;
        self.artist_show_all_albums = false;
        self.artist_bio_expanded = false;

        let has_populated = self
            .artist_cache
            .lock()
            .unwrap()
            .get(&clean)
            .is_some_and(|d| !d.top_songs.is_empty());
        if !has_populated && !self.player.offline_only() {
            *self.artist_loading.lock().unwrap() = true;
            let p = self.player.clone();
            let cache = self.artist_cache.clone();
            let flag = self.artist_loading.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let detail = p
                    .youtube
                    .fetch_artist_detail_with_id(&clean, browse_id.as_deref())
                    .await;
                cache.lock().unwrap().insert(clean, detail);
                *flag.lock().unwrap() = false;
                egui_ctx.request_repaint();
            });
        }
    }

    pub(crate) fn open_remote_collection_with_thumb(
        &mut self,
        title: String,
        subtitle: String,
        browse_id: String,
        thumbnail: Option<String>,
        ctx: &egui::Context,
    ) {
        self.player
            .record_recent_collection(&browse_id, &title, &subtitle, "remote", thumbnail);
        self.open_collection(CollectionKind::Remote {
            title,
            subtitle,
            browse_id: browse_id.clone(),
        });
        let has = self.remote_tracks.lock().unwrap().contains_key(&browse_id);
        if !has && !self.player.offline_only() {
            *self.remote_loading.lock().unwrap() = true;
            let p = self.player.clone();
            let cache = self.remote_tracks.clone();
            let flag = self.remote_loading.clone();
            let egui_ctx = ctx.clone();
            self.player.runtime.spawn(async move {
                let tracks = p.youtube.fetch_playlist_tracks(&browse_id).await;
                cache.lock().unwrap().insert(browse_id, tracks);
                *flag.lock().unwrap() = false;
                egui_ctx.request_repaint();
            });
        }
    }

    pub(crate) fn open_recent_collection(
        &mut self,
        entry: &RecentCollectionEntry,
        snap: &UiSnapshot,
        ctx: &egui::Context,
    ) {
        match entry.kind.as_str() {
            "playlist" => {
                if snap.playlists.iter().any(|p| p.id == entry.id) {
                    self.open_playlist_collection(&entry.id);
                }
            }
            "album" => self.open_album_collection(&entry.id, snap),
            "favorites" => self.open_collection(CollectionKind::Favorites),
            "downloads" => self.open_collection(CollectionKind::Downloads),
            "remote" => self.open_remote_collection_with_thumb(
                entry.title.clone(),
                entry.subtitle.clone(),
                entry.id.clone(),
                entry.thumbnail.clone(),
                ctx,
            ),
            _ => {
                if snap.playlists.iter().any(|p| p.id == entry.id) {
                    self.open_playlist_collection(&entry.id);
                } else {
                    self.open_album_collection(&entry.id, snap);
                }
            }
        }
    }

    pub(crate) fn record_recent_track(&mut self, track: &Track) {
        let item = RecentSearchItem {
            kind: "track".into(),
            track: Some(track.clone()),
            artist_name: None,
            thumbnail: track.cover_url.clone(),
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        };
        let k = item.key();
        self.recent_search_items.retain(|x| x.key() != k);
        self.recent_search_items.insert(0, item.clone());
        self.recent_search_items.truncate(12);
        self.player.push_recent_search_item(item);
    }

    pub(crate) fn record_recent_artist(&mut self, name: &str, thumb: Option<String>) {
        let clean = name.trim();
        if clean.is_empty() {
            return;
        }
        let item = RecentSearchItem {
            kind: "artist".into(),
            track: None,
            artist_name: Some(clean.to_string()),
            thumbnail: thumb,
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        };
        let k = item.key();
        self.recent_search_items.retain(|x| x.key() != k);
        self.recent_search_items.insert(0, item.clone());
        self.recent_search_items.truncate(12);
        self.player.push_recent_search_item(item);
    }

    pub(crate) fn remove_recent_search_item(&mut self, key: &str) {
        self.recent_search_items.retain(|x| x.key() != key);
        self.player.remove_recent_search_item(key);
    }

    pub(crate) fn open_recent_search_item(&mut self, item: &RecentSearchItem, ctx: &egui::Context) {
        if item.kind == "artist" {
            if let Some(ref name) = item.artist_name {
                let n = name.clone();
                let th = item.thumbnail.clone();
                self.record_recent_artist(&n, th);
                self.open_artist(&n, ctx);
            }
        } else if let Some(ref trk) = item.track {
            let t = trk.clone();
            self.record_recent_track(&t);
            if t.is_you_tube.unwrap_or(false) {
                self.player.play_with_artist_top(t.clone(), vec![t]);
            } else {
                self.player.play_queue(vec![t], 0);
            }
        }
    }

    pub(crate) fn trigger_search(&mut self, query: &str, ctx: &egui::Context) {
        let clean = query.trim().to_string();
        if clean.is_empty() {
            return;
        }
        self.platform.hide_ime();
        self.active_tab = NavTab::Search;
        self.collection = None;
        self.active_artist = None;
        self.nav_routes.clear();
        self.search_input = clean.clone();
        self.submitted_query = clean.clone();
        self.search_history.retain(|q| !q.eq_ignore_ascii_case(&clean));
        self.search_history.insert(0, clean.clone());
        if self.search_history.len() > 10 {
            self.search_history.truncate(10);
        }
        self.player.push_search_history(&clean);

        *self.search_loading_more.lock().unwrap() = false;
        *self.search_playlists_loading_more.lock().unwrap() = false;
        if self.player.offline_only() {
            *self.searching.lock().unwrap() = false;
            *self.search_results.lock().unwrap() = FullSearchResults::default();
            self.search_mode = SearchMode::InLibrary;
            return;
        }
        *self.searching.lock().unwrap() = true;
        let p = self.player.clone();
        let out = self.search_results.clone();
        let flag = self.searching.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let res = p.youtube.search_all(&clean).await;
            *out.lock().unwrap() = res;
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    pub(crate) fn trigger_home_refresh(&mut self, ctx: &egui::Context) {
        if self.player.offline_only() || *self.home_refreshing.lock().unwrap() {
            return;
        }
        *self.home_refreshing.lock().unwrap() = true;
        let p = self.player.clone();
        let hp = self.home_picks.clone();
        let hf = self.home_feed.clone();
        let flag = self.home_refreshing.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let (picks, rows) = tokio::join!(
                p.youtube.home_quick_picks(),
                p.youtube.fetch_home_feed_rows()
            );
            if !picks.is_empty() {
                p.save_cached_home_picks(&picks);
                *hp.lock().unwrap() = picks;
            }
            if !rows.is_empty() {
                p.save_cached_home_feed(&rows);
                *hf.lock().unwrap() = rows;
            }
            *flag.lock().unwrap() = false;
            egui_ctx.request_repaint();
        });
    }

    pub(crate) fn reset_lyrics_cache(&self) {
        let mut g = self.lyrics_state.lock().unwrap();
        g.track_id.clear();
        g.duration_rounded = 0;
    }

    pub(crate) fn ensure_lyrics_loaded(&self, track: &Track, live_dur_sec: f64, ctx: &egui::Context) {
        let song_len: u64 = if live_dur_sec > 1.0 && (live_dur_sec - 200.0).abs() > 0.1 {
            live_dur_sec.round() as u64
        } else if track.duration > 1.0 && (track.duration - 200.0).abs() > 0.1 {
            track.duration.round() as u64
        } else {
            0
        };

        let offline = self.player.offline_only();
        let data_dir = self.player.store.data_dir.clone();
        let same_track;
        {
            let mut st = self.lyrics_state.lock().unwrap();
            same_track = st.track_id == track.id;
            if same_track && (song_len == 0 || st.duration_rounded == song_len) {
                return;
            }
            st.track_id = track.id.clone();
            st.duration_rounded = song_len;
            if !same_track {
                if let Some(cached) = load_offline_lyrics(&data_dir, &track.title, &track.artist) {
                    st.lines = parse_lrc(&cached);
                    st.loading = false;
                } else {
                    st.loading = !offline;
                    st.lines.clear();
                }
            } else if offline {
                st.loading = false;
            }
        }
        if offline {
            return;
        }

        let client = self.player.youtube.client.clone();
        let state = self.lyrics_state.clone();
        let store = self.player.store.clone();
        let tid = track.id.clone();
        let title = track.title.clone();
        let artist = track.artist.clone();
        let egui_ctx = ctx.clone();
        self.player.runtime.spawn(async move {
            let raw = fetch_lyrics(&client, &title, &artist, song_len as f64).await;
            if let Some(ref txt) = raw {
                let is_dl = store.data.read().unwrap().downloads.contains(&tid);
                if is_dl {
                    save_offline_lyrics(&data_dir, &title, &artist, txt);
                }
            }
            let mut g = state.lock().unwrap();
            if g.track_id == tid && g.duration_rounded == song_len {
                if let Some(txt) = raw {
                    g.lines = parse_lrc(&txt);
                } else if !same_track && g.lines.is_empty() {
                    if let Some(cached) = load_offline_lyrics(&data_dir, &title, &artist) {
                        g.lines = parse_lrc(&cached);
                    }
                }
                g.loading = false;
            }
            egui_ctx.request_repaint();
        });
    }

    pub(crate) fn open_now_playing(&mut self) {
        self.expanded_player = true;
        self.expanded_drag_y = 0.0;
        self.now_playing_tab = NowPlayingTab::Artwork;
        self.platform.haptic("tick");
    }

    fn process_pending_platform_events(&mut self, ctx: &egui::Context, now_s: f64) {
        for ev in self.platform.drain_ui_events() {
            self.pending_platform_events.push_back(ev);
        }
        while let Some(ev) = self.pending_platform_events.pop_front() {
            match &ev {
                PlatformEvent::PickedAudioFiles(files) => {
                    let paths: Vec<PathBuf> = files.iter().map(|f| PathBuf::from(&f.path)).collect();
                    if !paths.is_empty() {
                        self.open_import_songs_sheet(paths, ctx);
                    }
                    continue;
                }
                PlatformEvent::IncomingAudioFiles(files) => {
                    if !files.is_empty() {
                        self.active_tab = NavTab::Library;
                        self.lib_tab = LibraryTab::Songs;
                        self.collection = None;
                        self.active_artist = None;
                        self.show_toast(
                            format!("Added {} audio file(s) to Library", files.len()),
                            now_s,
                        );
                    }
                    continue;
                }
                PlatformEvent::DeviceAudioScanned(files) => {
                    let paths: Vec<PathBuf> = files.iter().map(|f| PathBuf::from(&f.path)).collect();
                    if paths.is_empty() {
                        self.show_toast("No audio files found on device.", now_s);
                    } else {
                        self.open_import_songs_sheet(paths, ctx);
                    }
                    continue;
                }
                PlatformEvent::PickedImage {
                    purpose,
                    target_id,
                    path,
                } if !path.is_empty() => {
                    match purpose.as_str() {
                        "wallpaper" => {
                            let old = self.player.cached_snapshot().settings.background_image.clone();
                            if let Some(o) = old {
                                self.covers.evict(&o);
                            }
                            self.covers.evict(path);
                            let p_owned = path.clone();
                            self.player.update_settings_with(|s| {
                                s.background_image = Some(p_owned);
                            });
                            self.show_toast("Background wallpaper updated", now_s);
                            continue;
                        }
                        "profile_avatar" => {
                            let old = self.player.cached_snapshot().settings.profile_avatar.clone();
                            if let Some(o) = old {
                                self.covers.evict(&o);
                            }
                            self.covers.evict(path);
                            let p_owned = path.clone();
                            self.player.update_settings_with(|s| {
                                s.profile_avatar = Some(p_owned);
                            });
                            self.show_toast("Profile photo updated", now_s);
                            continue;
                        }
                        "playlist_cover" if !target_id.is_empty() => {
                            if let Some(n) = self
                                .player
                                .set_playlist_cover(target_id, Some(path.clone()))
                            {
                                self.covers.evict(&n);
                            }
                            self.covers.evict(path);
                            self.show_toast("Playlist cover updated", now_s);
                            continue;
                        }
                        "track_cover" if !target_id.is_empty() => {
                            if let Some(n) = self
                                .player
                                .set_track_cover(target_id, Some(path.clone()))
                            {
                                self.covers.evict(&n);
                            }
                            self.covers.evict(path);
                            self.show_toast("Track artwork updated", now_s);
                            continue;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }

            // Forward sheet/settings events (`PickedBackupJson`, `BackupSaved`, `PickedLrcFile`,
            // `ClipboardText`, `PermissionResult`, `AlarmState`, `PickedImage` for import drafts)
            let _ = self.handle_sheet_platform_event(&ev, ctx, now_s);
        }
    }

    fn draw_toast_host(
        &self,
        ctx: &egui::Context,
        pal: &ThemePalette,
        insets: SafeAreaInsets,
        bottom_chrome_h: f32,
        now_s: f64,
        status_fallback: Option<&str>,
    ) {
        let active_toast = self
            .toast
            .as_ref()
            .filter(|(m, until)| now_s < *until && !m.is_empty())
            .map(|(m, _)| (m.as_str(), true));
        let Some((msg, is_timed_toast)) =
            active_toast.or_else(|| status_fallback.filter(|s| !s.is_empty()).map(|s| (s, false)))
        else {
            return;
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::new("mobile_toast_host"),
        ));
        let screen = ctx.content_rect();
        let max_w = (screen.width() - 36.0).max(160.0);
        let galley = painter.layout(
            msg.to_string(),
            egui::FontId::proportional(13.0),
            pal.text_primary,
            max_w - 32.0,
        );
        let pw = (galley.size().x + 32.0).min(max_w);
        let ph = (galley.size().y + 18.0).max(38.0);
        let lift = if insets.ime_visible() {
            insets.ime_bottom + 14.0
        } else {
            bottom_chrome_h + 14.0
        };
        let cy = (screen.bottom() - lift - ph * 0.5).max(screen.top() + insets.top + 36.0);
        let rect = Rect::from_center_size(Pos2::new(screen.center().x, cy), Vec2::new(pw, ph));
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 4.0)),
            CornerRadius::same(20),
            Color32::from_black_alpha(130),
        );
        painter.rect_filled(rect, CornerRadius::same(20), with_alpha(pal.card, 248));
        painter.rect_stroke(
            rect,
            CornerRadius::same(20),
            Stroke::new(1.2_f32, pal.highlight),
            egui::StrokeKind::Inside,
        );
        let tx = rect.center().x - galley.size().x * 0.5;
        let ty = rect.center().y - galley.size().y * 0.5;
        painter.galley(Pos2::new(tx, ty), galley, pal.text_primary);
        if is_timed_toast {
            ctx.request_repaint_after(std::time::Duration::from_millis(180));
        }
    }
}

impl MobileUiRoot for MobileApp {
    fn update(&mut self, root_ui: &mut egui::Ui, insets: SafeAreaInsets) {
        let ctx = &root_ui.ctx().clone();
        let snap = self.player.cached_snapshot();
        let now = ctx.input(|i| i.time);
        self.last_now_s = now;

        if snap.volume > 0.01 {
            self.last_nonzero_volume = snap.volume;
        }

        // Dynamic typography & lazy script font loading (5 font styles + Indic/CJK/Korean)
        let mut desired_scripts = self.loaded_script_fonts;
        if let Some(ref ct) = snap.current_track {
            desired_scripts.scan_str(&ct.title);
            desired_scripts.scan_str(&ct.artist);
        }
        if !(desired_scripts.cjk && desired_scripts.korean && desired_scripts.indic) {
            if let Ok(picks) = self.home_picks.try_lock() {
                for t in picks.iter().take(12) {
                    desired_scripts.scan_str(&t.title);
                    desired_scripts.scan_str(&t.artist);
                }
            }
        }
        if self.last_font_style != snap.settings.font_style
            || self.last_lang != snap.settings.language
            || desired_scripts != self.loaded_script_fonts
        {
            self.last_font_style = snap.settings.font_style.clone();
            self.last_lang = snap.settings.language.clone();
            self.loaded_script_fonts = desired_scripts;
            install_system_fonts_for_config(
                ctx,
                &self.last_lang,
                &self.last_font_style,
                self.loaded_script_fonts,
            );
            apply_font_style(ctx, &self.last_font_style);
        }

        // Drain async toasts & Android Java->Rust platform events
        let pending_toast = self.pending_async_toast.lock().unwrap().take();
        if let Some(msg) = pending_toast {
            self.show_toast(msg, now);
        }
        self.process_pending_platform_events(ctx, now);

        // Lazy "More like [Artist]" radio fetch when current/recent track changes
        if !self.player.offline_only() {
            let seed_track = snap
                .current_track
                .as_ref()
                .filter(|t| t.youtube_id.is_some())
                .or_else(|| snap.recently_played.iter().find(|t| t.youtube_id.is_some()));
            if let Some(st) = seed_track {
                if let Some(ref vid) = st.youtube_id {
                    if self.more_like_seed.as_deref() != Some(vid.as_str()) {
                        self.more_like_seed = Some(vid.clone());
                        let vid_c = vid.clone();
                        let art_c = st.artist.clone();
                        let p = self.player.clone();
                        let ml = self.more_like.clone();
                        let egui_ctx = ctx.clone();
                        self.player.runtime.spawn(async move {
                            let list = p.youtube.fetch_more_like(&vid_c, &art_c).await;
                            if !list.is_empty() {
                                *ml.lock().unwrap() = Some((vid_c, art_c, list));
                                egui_ctx.request_repaint();
                            }
                        });
                    }
                }
            }
        }

        // Live search autocomplete debounce (250ms per MOBILE_UI_SPEC §3.3)
        if let Some(t) = self.last_suggest_at {
            if self.player.offline_only() {
                self.last_suggest_at = None;
            } else if now - t >= 0.25 {
                self.last_suggest_at = None;
                let q = self.search_input.trim().to_string();
                if !q.is_empty() && self.suggest_query_sent != q {
                    self.suggest_query_sent = q.clone();
                    let p = self.player.clone();
                    let sug = self.suggestions.clone();
                    let egui_ctx = ctx.clone();
                    self.player.runtime.spawn(async move {
                        let list = p.youtube.search_suggestions(&q).await;
                        *sug.lock().unwrap() = (q, list);
                        egui_ctx.request_repaint();
                    });
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        // Frame timing, vinyl rotation & battery-aware repaint cadence
        let dt = if self.last_frame_time > 0.0 {
            (now - self.last_frame_time).clamp(0.0, 0.1) as f32
        } else {
            0.033
        };
        self.last_frame_time = now;
        let bg_anim = snap.settings.background_animation.as_str();
        let is_fg = self.platform.is_foreground();
        let lyrics_fs_open = self.is_lyrics_fullscreen_open();
        self.platform.keep_screen_on(lyrics_fs_open);

        if is_fg {
            let np_animated = self.expanded_player
                && (self.now_playing_tab == NowPlayingTab::Lyrics
                    || !self.square_cover_art
                    || snap.settings.visualizer_mode != "off");
            let high_motion = np_animated || lyrics_fs_open || bg_anim != "off";
            if snap.is_playing {
                if !self.square_cover_art && self.expanded_player {
                    // ~20s per full revolution matching MOBILE_UI_SPEC §4.4
                    self.vinyl_angle = (self.vinyl_angle + dt * 0.314) % std::f32::consts::TAU;
                }
                let ms = if high_motion {
                    33
                } else if self.expanded_player {
                    100
                } else {
                    200
                };
                ctx.request_repaint_after(std::time::Duration::from_millis(ms));
            } else if bg_anim != "off" {
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            } else if snap.is_resolving {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
        }

        // Resolve 13-theme palette + album art accent + Liquid Glass overrides
        let cur_cover = snap
            .current_track
            .as_ref()
            .and_then(|t| t.cover_url.as_deref())
            .and_then(|u| self.covers.get_large(ctx, u));
        let art_palette = cur_cover.as_ref().map(|(_, p)| *p);
        let mut palette = resolve_palette(&snap.settings, art_palette.map(|a| a.accent));
        let liquid_glass = snap.settings.liquid_glass.unwrap_or(false);
        if liquid_glass {
            palette.surface = Color32::from_rgba_unmultiplied(18, 18, 22, 165);
            palette.card = Color32::from_rgba_unmultiplied(36, 36, 44, 175);
            palette.border = Color32::from_rgba_unmultiplied(255, 255, 255, 41);
            palette.text_primary = Color32::WHITE;
            palette.text_secondary = Color32::from_rgba_unmultiplied(255, 255, 255, 174);
        }
        let vis_key = (
            palette.primary,
            palette.surface,
            palette.card,
            palette.highlight,
            liquid_glass,
        );
        if self.last_visual_key != Some(vis_key) {
            self.last_visual_key = Some(vis_key);
            apply_egui_visuals(ctx, &palette);
            self.platform.set_status_bar_style(!is_light_color(palette.primary));
        }

        // Ensure lyrics are loaded whenever Lyrics tab or Fullscreen Lyrics is open
        if lyrics_fs_open || (self.expanded_player && self.now_playing_tab == NowPlayingTab::Lyrics) {
            if let Some(ref ct) = snap.current_track {
                let (_, live_d) = self.player.live_timing(snap.duration);
                self.ensure_lyrics_loaded(ct, live_d, ctx);
            }
        }

        let mut bottom_chrome_h = insets.bottom.max(12.0);
        let ime_open = insets.ime_visible();

        // Full-screen Now Playing overlay (z-40)
        if self.expanded_player && snap.current_track.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(palette.primary))
                .show_inside(root_ui, |ui| {
                    let full_r = ui.max_rect();
                    paint_mobile_backdrop(
                        ui.painter(),
                        ctx,
                        full_r,
                        None,
                        snap.settings.overlay_transparency,
                        bg_anim,
                        liquid_glass,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        &palette,
                        &self.covers,
                        now as f32,
                    );
                    self.draw_now_playing_screen(
                        ui,
                        ctx,
                        &snap,
                        &palette,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        insets,
                        now as f32,
                    );
                });
        } else {
            self.expanded_drag_y = 0.0;

            // BottomNav + Floating Docked MiniPlayer (hidden while soft keyboard is open)
            if !ime_open {
                let nav_h = 68.0 + insets.bottom.max(12.0);
                bottom_chrome_h = nav_h;
                let lang = snap.settings.language.as_str();
                egui::Panel::bottom("mobile_bottom_nav")
                    .resizable(false)
                    .exact_size(nav_h)
                    .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
                    .show_inside(root_ui, |ui| {
                        if let Some(picked) = draw_bottom_nav(
                            ui,
                            self.active_tab,
                            lang,
                            insets.bottom,
                            liquid_glass,
                            &palette,
                        ) {
                            self.go_nav_tab(picked);
                        }
                    });

                if let Some(ref ct) = snap.current_track {
                    let mini_h = 62.5;
                    bottom_chrome_h += mini_h;
                    let (live_t, live_d) = self.player.live_timing(snap.duration);
                    egui::Panel::bottom("mobile_mini_player")
                        .resizable(false)
                        .exact_size(mini_h)
                        .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
                        .show_inside(root_ui, |ui| {
                            let act = draw_mini_player(
                                ui,
                                ct,
                                snap.is_playing,
                                snap.is_resolving,
                                live_t,
                                live_d,
                                cur_cover.as_ref().map(|(t, _)| t),
                                art_palette,
                                snap.settings.album_art_colors.unwrap_or(true),
                                liquid_glass,
                                &palette,
                                now as f32,
                                &mut self.mini_drag_offset,
                            );
                            match act {
                                MiniPlayerAction::OpenNowPlaying => self.open_now_playing(),
                                MiniPlayerAction::TogglePlay => {
                                    self.platform.haptic("click");
                                    self.player.toggle_play();
                                }
                                MiniPlayerAction::Next => {
                                    self.platform.haptic("click");
                                    self.player.next_track();
                                }
                                MiniPlayerAction::Prev => {
                                    self.platform.haptic("click");
                                    self.player.previous_track();
                                }
                                MiniPlayerAction::Stop => {
                                    self.platform.haptic("tick");
                                    self.player.stop_playback();
                                    self.platform.stop_media_service();
                                }
                                MiniPlayerAction::None => {}
                            }
                        });
                }
            }

            // Fade behind the status bar, so scrolled content does not collide with the clock.
            if insets.top > 0.0 && self.active_artist.is_none() && self.collection.is_none() {
                let screen = ctx.content_rect();
                let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::new("status_scrim")));
                let mut fade = egui::Mesh::default();
                let (top, mid, end) = (screen.top(), screen.top() + insets.top, screen.top() + insets.top + 14.0);
                let solid = palette.primary;
                for (y, c) in [(top, solid), (mid, with_alpha(solid, 215)), (end, with_alpha(solid, 0))] {
                    fade.colored_vertex(Pos2::new(screen.left(), y), c);
                    fade.colored_vertex(Pos2::new(screen.right(), y), c);
                }
                for i in [0u32, 2] {
                    fade.add_triangle(i, i + 1, i + 3);
                    fade.add_triangle(i, i + 3, i + 2);
                }
                p.add(fade);
            }

            // Main Scrollable Workspace (Home / Search / Library / Settings + Detail Overlays)
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(palette.primary))
                .show_inside(root_ui, |ui| {
                    let bg_r = ui.max_rect();
                    paint_mobile_backdrop(
                        ui.painter(),
                        ctx,
                        bg_r,
                        snap.settings.background_image.as_deref(),
                        snap.settings.overlay_transparency,
                        bg_anim,
                        liquid_glass,
                        cur_cover.as_ref().map(|(t, _)| t),
                        art_palette,
                        &palette,
                        &self.covers,
                        now as f32,
                    );

                    // Respect left/right cutout insets & IME bottom padding when keyboard is visible
                    let bottom_pad = if ime_open {
                        insets.ime_bottom
                    } else {
                        0.0
                    };
                    let inner_r = Rect::from_min_max(
                        Pos2::new(bg_r.left() + insets.left, bg_r.top()),
                        Pos2::new(
                            (bg_r.right() - insets.right).max(bg_r.left() + 200.0),
                            (bg_r.bottom() - bottom_pad).max(bg_r.top() + 120.0),
                        ),
                    );
                    let mut work_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner_r));
                    if let Some(artist) = self.active_artist.clone() {
                        self.draw_artist_detail(
                            &mut work_ui,
                            ctx,
                            &snap,
                            &palette,
                            insets,
                            now as f32,
                            &artist,
                        );
                    } else if let Some(kind) = self.collection.clone() {
                        self.draw_collection_view(
                            &mut work_ui,
                            ctx,
                            &snap,
                            &palette,
                            insets,
                            now as f32,
                            &kind,
                        );
                    } else {
                        match self.active_tab {
                            NavTab::Home => {
                                self.draw_home(&mut work_ui, ctx, &snap, &palette, insets, now as f32);
                            }
                            NavTab::Search => {
                                self.draw_search(&mut work_ui, ctx, &snap, &palette, insets, now as f32);
                            }
                            NavTab::Library => {
                                self.draw_library(&mut work_ui, ctx, &snap, &palette, insets, now as f32);
                            }
                            NavTab::Settings => {
                                self.draw_settings_view(&mut work_ui, ctx, &snap, &palette, insets, now);
                            }
                        }
                    }
                });
        }

        // Fullscreen Karaoke Lyrics Overlay (z-150)
        if self.is_lyrics_fullscreen_open() {
            self.draw_lyrics_fullscreen(
                ctx,
                &snap,
                &palette,
                cur_cover.as_ref().map(|(t, _)| t),
                art_palette,
                insets,
                now,
            );
        }

        // All Bottom Sheets, Modals, ContextSheet, WelcomeScreen, AlarmRingingOverlay (z-50..z-300)
        self.render_all_sheets(ctx, &snap, &palette, insets, now);

        // Floating Toast Host above MiniPlayer + BottomNav (also surfaces playback/download errors)
        self.draw_toast_host(
            ctx,
            &palette,
            insets,
            bottom_chrome_h,
            now,
            snap.download_status.as_deref(),
        );
    }

    fn on_back_pressed(&mut self) -> bool {
        if self.close_top_sheet() {
            return true;
        }
        if self.is_lyrics_fullscreen_open() {
            self.close_lyrics_fullscreen();
            return true;
        }
        if self.expanded_player {
            self.expanded_player = false;
            self.expanded_drag_y = 0.0;
            return true;
        }
        if self.pop_detail_route() {
            return true;
        }
        if self.active_tab == NavTab::Settings && self.settings_section.is_some() {
            self.settings_section = None;
            return true;
        }
        if self.active_tab == NavTab::Search && !self.submitted_query.is_empty() {
            self.search_input.clear();
            self.submitted_query.clear();
            *self.search_results.lock().unwrap() = FullSearchResults::default();
            return true;
        }
        if self.active_tab != NavTab::Home {
            self.active_tab = NavTab::Home;
            return true;
        }
        false
    }

    fn on_platform_event(&mut self, ev: PlatformEvent) {
        self.pending_platform_events.push_back(ev);
    }

    fn on_lifecycle(&mut self, state: LifecycleState) {
        match state {
            LifecycleState::Resume => {
                self.platform.set_foreground(true);
                refresh_android_utc_offset();
            }
            LifecycleState::Pause => {
                self.platform.set_foreground(false);
                self.player.persist_session_async();
                self.player.sync_media_session_now(&self.platform);
            }
            LifecycleState::LowMemory => {
                self.trim_memory_for_background();
            }
            LifecycleState::Destroy => {
                self.platform.set_foreground(false);
                self.player.persist_session();
            }
        }
    }

    fn trim_memory_for_background(&mut self) {
        crate::android_platform::release_free_memory();
        let keep = self
            .player
            .cached_snapshot()
            .current_track
            .as_ref()
            .and_then(|t| t.cover_url.clone());
        self.covers.trim_for_background(keep.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, title: &str, artist: &str, dur: f64) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration: dur,
            url: String::new(),
            cover_url: None,
            is_local: Some(false),
            is_you_tube: Some(true),
            youtube_id: Some(id.into()),
            genre: None,
            added_at: 0,
        }
    }

    #[test]
    fn android_back_button_unwinds_in_exact_priority_order() {
        let mut nav = MobileNavStack {
            tab: NavTab::Library,
            routes: vec![
                DetailRoute::Collection(CollectionKind::Favorites),
                DetailRoute::Artist("Daft Punk".into()),
            ],
            settings_section: None,
            expanded_player: true,
            has_search_query: false,
        };

        // 1. Open sheet consumes back first
        assert!(nav.pop_back(true));
        assert!(nav.expanded_player);

        // 2. Expanded Now Playing closes next
        assert!(nav.pop_back(false));
        assert!(!nav.expanded_player);

        // 3. Nested routes pop LIFO (Artist -> Collection)
        assert!(nav.pop_back(false));
        assert_eq!(nav.routes.len(), 1);
        assert!(nav.pop_back(false));
        assert!(nav.routes.is_empty());

        // 4. Non-Home tab returns to Home
        assert!(nav.pop_back(false));
        assert_eq!(nav.tab, NavTab::Home);

        // 5. At root Home, returns false so Android moves app to background
        assert!(!nav.pop_back(false));
    }

    #[test]
    fn android_back_pops_settings_subsection_and_search_query() {
        let mut nav = MobileNavStack {
            tab: NavTab::Settings,
            routes: Vec::new(),
            settings_section: Some(SettingsSection::Playback),
            expanded_player: false,
            has_search_query: false,
        };
        assert!(nav.pop_back(false));
        assert_eq!(nav.settings_section, None);
        assert_eq!(nav.tab, NavTab::Settings);
        assert!(nav.pop_back(false));
        assert_eq!(nav.tab, NavTab::Home);

        nav.tab = NavTab::Search;
        nav.has_search_query = true;
        assert!(nav.pop_back(false));
        assert!(!nav.has_search_query);
        assert_eq!(nav.tab, NavTab::Search);
    }

    #[test]
    fn coll_sort_orders_tracks_cleanly() {
        let mut list = vec![
            mk_track("1", "Zebra", "Beta", 240.0),
            mk_track("2", "Alpha", "Charlie", 120.0),
            mk_track("3", "Middle", "Alpha", 300.0),
        ];
        CollSort::TitleAZ.apply(&mut list);
        assert_eq!(list[0].title, "Alpha");
        assert_eq!(list[2].title, "Zebra");

        CollSort::ArtistAZ.apply(&mut list);
        assert_eq!(list[0].artist, "Alpha");
        assert_eq!(list[2].artist, "Charlie");

        CollSort::Shortest.apply(&mut list);
        assert_eq!(list[0].duration, 120.0);

        CollSort::Longest.apply(&mut list);
        assert_eq!(list[0].duration, 300.0);

        assert_eq!(CollSort::Default.next().next().next().next().next(), CollSort::Default);
    }

    #[test]
    fn now_playing_tab_steps_and_clamps() {
        assert_eq!(NowPlayingTab::Artwork.step(1), NowPlayingTab::Lyrics);
        assert_eq!(NowPlayingTab::Artwork.step(-1), NowPlayingTab::Artwork);
        assert_eq!(NowPlayingTab::Queue.step(1), NowPlayingTab::Queue);
        assert_eq!(NowPlayingTab::Queue.step(-1), NowPlayingTab::Lyrics);
    }
}
